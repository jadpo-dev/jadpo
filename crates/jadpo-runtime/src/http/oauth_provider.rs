//! Acting as an OAuth provider (area 8, "Acting as an OAuth provider"):
//! the endpoints `oauth_provider:` generates, which the runtime answers
//! itself, and the operations the app's own consent page and client
//! registration call.
//!
//! - **`GET /oauth/authorize`** checks the client and its redirect URI
//!   exactly, answering 400 and never redirecting until both hold; then
//!   `response_type=code`, PKCE `S256` and the scopes, each declared or
//!   `openid`, any refusal sent back to the redirect URI as `?error=`. It
//!   keeps the request ten minutes in `jadpo_oauth_requests`, bound to a
//!   cookie of 32 random bytes kept as their digest (`<cookie>_oauth`,
//!   `SameSite=Lax` so it arrives on the client's cross-site redirect), and
//!   sends the browser to the consent page with `?request=<id>`.
//! - **`oauth.request`, `oauth.approve` and `oauth.deny`** run in the
//!   consent route's action, in its transaction: each finds the request
//!   only from the browser its cookie binds it to, unexpired and unused,
//!   else `oauth_request_expired`. Approving needs the signed-in person's
//!   own browser session, and keeps a code's digest, the person and how
//!   their session started.
//! - **`POST /oauth/token`** takes a form-encoded `authorization_code`
//!   grant: the client (and a confidential client's secret, by Basic or
//!   in the form), then the code, once, its client, redirect URI, expiry
//!   and PKCE verifier. It keeps an access token, `jadpo_oauth_` and 64
//!   hexadecimal digits, as a `jadpo_sessions` row with the client's id,
//!   narrowed to the scopes approved, for an hour; with `openid`, an ID
//!   token signed ES256. Its refusals are RFC 6749 §5.2's.
//! - **`GET /oauth/jwks`** and the two discovery documents describe the
//!   rest. The ID tokens' key is 32 random bytes made once and kept sealed
//!   in `jadpo_oauth_keys` with `field_encryption_key:`.

use std::collections::BTreeMap;
use std::rc::Rc;

use jadpo_std::http::IdentityPlan;
use jadpo_std::oauth::{
    ACCESS_TOKEN_MS, ACCESS_TOKEN_PREFIX, CLIENT_SECRET_PREFIX, ISSUED_CLIENT, OAUTH_REDIRECT,
    OAUTH_REQUEST, OAUTH_REQUESTED_SCOPE, OAuthProviderPlan, OAuthStep, OPENID, REGISTERED_CLIENT,
    REQUEST_MS,
};
use jadpo_std::read::SqlType;
use jadpo_value::Value;

use super::identity::{
    AUTHENTICATION_MISCONFIGURED, AUTHENTICATION_UNAVAILABLE, NOT_PERMITTED, constant_eq, execute,
    new_token, stopped, verifier,
};
use super::magic_links::{format_uuid, parse_uuid, raised};
use super::{App, Request, Response, runtime_failure};
use crate::{Ctx, SqlValue, Stored};

/// A request for access that expired, was used, or came from another
/// browser than the one it was made in.
pub(crate) const REQUEST_EXPIRED: (u16, &str, &str) = (
    401,
    jadpo_std::oauth::REQUEST_EXPIRED,
    "That request for access has expired. Go back to the app and start again.",
);

/// A client registered with no name, or no redirect URI, or one that
/// isn't `https` or `http` on a loopback address.
pub(crate) const CLIENT_INVALID: (u16, &str, &str) = (
    422,
    jadpo_std::oauth::CLIENT_INVALID,
    "That app can't be registered. Give it a name and https:// addresses to return to.",
);

/// An authorization request whose client or redirect URI doesn't check:
/// answered here, never sent back to an address that isn't the client's.
const AUTHORIZE_INVALID: (u16, &str, &str) = (
    400,
    "invalid_request",
    "The request for access names no client this app knows, or an address the client didn't register.",
);

/// What the ID tokens' key is derived for from the field encryption key.
const OAUTH_KEY: &str = "jadpo oauth key v1";

/// The ID tokens' key's row.
const ID_TOKEN: &str = "id_token";

/// The longest `state` or `nonce` kept: what a client sends back is its
/// own, held to a size a row can keep.
const LONGEST_VALUE: usize = 512;

/// The most a token request's body may hold.
const TOKEN_BODY_BYTES: usize = 8_192;

/// A client, by `$1` its `id`: its name, its redirect URIs separated by
/// spaces, and its secret's verifier for a confidential client.
pub(crate) const CLIENT: &str = "SELECT \"name\", \"redirect_uris\", \"secret_verifier\" FROM \"jadpo_oauth_clients\" WHERE \"id\" = $1";

/// Keeps a new client: `$1` to `$5` its `id`, name, redirect URIs,
/// secret's verifier and when it was registered.
pub(crate) const REGISTER: &str = "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\") VALUES ($1, $2, $3, $4, $5)";

/// Every client, oldest first.
pub(crate) const CLIENTS: &str = "SELECT \"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\" FROM \"jadpo_oauth_clients\" ORDER BY \"registered_at\", \"id\"";

/// Removes a client, `$1`.
pub(crate) const REVOKE: &str = "DELETE FROM \"jadpo_oauth_clients\" WHERE \"id\" = $1";

/// Ends every access token given to a client, `$1`.
pub(crate) const REVOKE_TOKENS: &str = "DELETE FROM \"jadpo_sessions\" WHERE \"client_id\" = $1";

/// Drops every request a client, `$1`, has under way.
pub(crate) const REVOKE_REQUESTS: &str =
    "DELETE FROM \"jadpo_oauth_requests\" WHERE \"client_id\" = $1";

/// Drops the requests that expired before `$1`.
pub(crate) const SWEEP: &str = "DELETE FROM \"jadpo_oauth_requests\" WHERE \"expires_at\" <= $1";

/// Keeps a request under way: `$1` to `$9` its `id`, client, redirect URI,
/// scope-tokens, `state`, PKCE challenge, `nonce`, binding cookie's
/// verifier and when it expires.
pub(crate) const PUT: &str = "INSERT INTO \"jadpo_oauth_requests\" (\"id\", \"client_id\", \"redirect_uri\", \"scopes\", \"state\", \"code_challenge\", \"nonce\", \"binding\", \"expires_at\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// A request not yet decided, by `$1` its `id`: its client, redirect URI,
/// scope-tokens, `state`, binding cookie's verifier and when it expires.
pub(crate) const PENDING: &str = "SELECT \"client_id\", \"redirect_uri\", \"scopes\", \"state\", \"binding\", \"expires_at\" FROM \"jadpo_oauth_requests\" WHERE \"id\" = $1 AND \"code\" IS NULL";

/// Approves a request not yet decided, `$1`: `$2` its code's verifier,
/// `$3` the person, `$4` and `$5` how their session started, and `$6`
/// when.
pub(crate) const APPROVE: &str = "UPDATE \"jadpo_oauth_requests\" SET \"code\" = $2, \"user_id\" = $3, \"sign_in_method\" = $4, \"strength\" = $5, \"auth_time\" = $6 WHERE \"id\" = $1 AND \"code\" IS NULL";

/// Refuses a request not yet decided, `$1`.
pub(crate) const DENY: &str =
    "DELETE FROM \"jadpo_oauth_requests\" WHERE \"id\" = $1 AND \"code\" IS NULL";

/// Takes an approved request once, by `$1` its code's verifier.
pub(crate) const TAKE: &str = "DELETE FROM \"jadpo_oauth_requests\" WHERE \"code\" = $1 RETURNING \"client_id\", \"redirect_uri\", \"scopes\", \"code_challenge\", \"nonce\", \"user_id\", \"sign_in_method\", \"strength\", \"auth_time\", \"expires_at\"";

/// The person's browser session the consent page came with: `$1` the
/// session, `$2` the person, `$3` the time now. When it started and how.
pub(crate) const CONSENTING: &str = "SELECT \"started_at\", \"sign_in_method\", \"strength\" FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"principal_id\" = $2 AND \"csrf_verifier\" IS NOT NULL AND \"ends_at\" > $3";

/// Keeps an access token: `$1` to `$9` its `id`, person, verifier, when
/// it starts and ends, how the person's session started, its
/// scope-tokens and its client.
pub(crate) const ISSUE: &str = "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\", \"sign_in_method\", \"strength\", \"scopes\", \"client_id\") VALUES ($1, $2, $3, NULL, $4, $5, $6, $7, $8, $9)";

/// The ID tokens' key, by `$1` what it is for.
pub(crate) const KEY: &str =
    "SELECT \"kid\", \"sealed\" FROM \"jadpo_oauth_keys\" WHERE \"purpose\" = $1";

/// Keeps a new key unless another instance kept one first: `$1` to `$4`
/// what it is for, its `kid`, its sealed bytes and when it was made.
pub(crate) const PUT_KEY: &str = "INSERT INTO \"jadpo_oauth_keys\" (\"purpose\", \"kid\", \"sealed\", \"made_at\") VALUES ($1, $2, $3, $4) ON CONFLICT (\"purpose\") DO NOTHING";

/// The cookie binding an authorization request to the browser that made
/// it.
pub(crate) fn binding_cookie(plan: &IdentityPlan) -> Option<String> {
    plan.oauth.as_ref()?;
    plan.cookie
        .as_ref()
        .map(|cookie| format!("{cookie}{}", jadpo_std::oauth::BINDING_SUFFIX))
}

/// What a microsecond timestamp column holds for `ms`.
fn micros(ms: i64) -> SqlValue {
    SqlValue::Timestamp(ms.saturating_mul(1000))
}

/// The endpoint `step` answered.
pub(crate) async fn answer(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    step: OAuthStep,
) -> Response {
    let Some(site) = Site::of(app, ctx) else {
        return runtime_failure(AUTHENTICATION_MISCONFIGURED, request_id, None);
    };
    let mut response = match step {
        OAuthStep::Authorize => site.authorize(ctx, request, request_id).await,
        OAuthStep::Token => site.token(ctx, request).await,
        OAuthStep::Jwks => site.jwks(ctx, request_id).await,
        OAuthStep::OpenIdConfiguration | OAuthStep::ServerMetadata => site.metadata(),
    };
    if !response
        .headers
        .iter()
        .any(|(name, _)| name == "cache-control")
    {
        response
            .headers
            .push(("cache-control".to_string(), "no-store".to_string()));
    }
    response
}

/// What answering the endpoints reads, as the program started.
struct Site<'a> {
    plan: &'a IdentityPlan,
    oauth: &'a OAuthProviderPlan,
    /// The issuer as configured: what ID tokens name and the discovery
    /// document says.
    issuer: String,
    /// The browser session's origin, where the consent page is.
    origin: String,
    cookie: String,
}

impl<'a> Site<'a> {
    fn of(app: &'a App<'_>, ctx: &mut Ctx<'_>) -> Option<Site<'a>> {
        let plan = app.table.identity.as_ref()?;
        let oauth = plan.oauth.as_ref()?;
        let started = ctx.started();
        Some(Site {
            plan,
            oauth,
            issuer: started.auth().oauth_issuer()?.to_string(),
            origin: started.auth().origin()?.to_string(),
            cookie: binding_cookie(plan)?,
        })
    }

    /// Where the endpoints are served: the issuer's origin.
    fn base(&self) -> String {
        super::signed::origin_of(&self.issuer).unwrap_or_else(|| self.issuer.clone())
    }

    /// `GET /oauth/authorize`.
    async fn authorize(&self, ctx: &mut Ctx<'_>, request: &Request, request_id: &str) -> Response {
        let refused = || runtime_failure(AUTHORIZE_INVALID, request_id, None);
        let Some(query) = request
            .query
            .as_deref()
            .map_or_else(|| Some(BTreeMap::new()), super::query_values)
        else {
            return refused();
        };
        // Each parameter at most once (RFC 6749 §3.1).
        if query.values().any(|values| values.len() > 1) {
            return refused();
        }
        let one = |name: &str| query.get(name).and_then(|values| values.first()).cloned();
        let Some(client_id) = one("client_id").as_deref().and_then(parse_uuid) else {
            return refused();
        };
        let Some(database) = ctx.host().database(&self.plan.store) else {
            return runtime_failure(AUTHENTICATION_UNAVAILABLE, request_id, None);
        };
        let rows = match database
            .query_once(CLIENT, &[SqlValue::Uuid(client_id)])
            .await
        {
            Ok(rows) => rows,
            Err(_) => return runtime_failure(AUTHENTICATION_UNAVAILABLE, request_id, None),
        };
        let Some([_, SqlValue::Text(registered), _]) = rows.first().map(Vec::as_slice) else {
            return refused();
        };
        let registered: Vec<&str> = registered
            .split(' ')
            .filter(|uri| !uri.is_empty())
            .collect();
        // The redirect URI exactly as registered; left out only by a
        // client that registered one.
        let redirect_uri = match (one("redirect_uri"), registered.as_slice()) {
            (Some(given), _) if registered.contains(&given.as_str()) => given,
            (None, [only]) => (*only).to_string(),
            _ => return refused(),
        };
        let state = one("state");
        // From here a refusal goes back to the client.
        let back =
            |error: &str| self.redirect(&redirect_uri, &[("error", error)], state.as_deref());
        if one("response_type").as_deref() != Some("code") {
            return back("unsupported_response_type");
        }
        let challenge = one("code_challenge");
        let challenge = match (challenge, one("code_challenge_method").as_deref()) {
            (Some(challenge), Some("S256")) if is_challenge(&challenge) => challenge,
            _ => return back("invalid_request"),
        };
        let nonce = one("nonce");
        if [&state, &nonce].iter().any(|value| {
            value
                .as_ref()
                .is_some_and(|value| value.len() > LONGEST_VALUE)
        }) {
            return back("invalid_request");
        }
        let Some(scopes) = one("scope")
            .as_deref()
            .and_then(|scope| self.requested(scope))
        else {
            return back("invalid_scope");
        };
        let (Some(binding), Some(id)) = (new_token(ctx), ctx.new_id()) else {
            return back("server_error");
        };
        let now = ctx.now();
        let Some(database) = ctx.host().database(&self.plan.store) else {
            return back("temporarily_unavailable");
        };
        let Ok(mut transaction) = database.begin().await else {
            return back("temporarily_unavailable");
        };
        let text =
            |value: Option<String>| value.map_or(SqlValue::Null(SqlType::Text), SqlValue::Text);
        let kept = match transaction.execute(SWEEP, &[micros(now)]).await {
            Ok(_) => {
                transaction
                    .execute(
                        PUT,
                        &[
                            SqlValue::Uuid(id),
                            SqlValue::Uuid(client_id),
                            SqlValue::Text(redirect_uri.clone()),
                            SqlValue::Text(scopes.join(" ")),
                            text(state.clone()),
                            SqlValue::Text(challenge),
                            text(nonce),
                            SqlValue::Text(verifier(&binding)),
                            micros(now.saturating_add(REQUEST_MS)),
                        ],
                    )
                    .await
            }
            Err(error) => Err(error),
        };
        if kept.is_err() {
            let _ = transaction.rollback().await;
            return back("temporarily_unavailable");
        }
        if transaction.commit().await.is_err() {
            return back("temporarily_unavailable");
        }
        let consent = format!(
            "{}{}?request={}",
            self.origin,
            self.oauth.consent,
            format_uuid(&id)
        );
        Response {
            status: OAuthStep::Authorize.code(),
            headers: vec![
                ("location".to_string(), consent),
                (
                    "set-cookie".to_string(),
                    format!(
                        "{}={binding}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
                        self.cookie,
                        REQUEST_MS / 1000
                    ),
                ),
            ],
            ..Response::default()
        }
    }

    /// The scope-tokens `scope` asks for, each once and in the order
    /// asked, when each is declared or `openid` and there is one.
    fn requested(&self, scope: &str) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for token in scope.split(' ').filter(|token| !token.is_empty()) {
            let known = token == OPENID
                || self
                    .oauth
                    .scopes
                    .iter()
                    .any(|declared| declared.token == token);
            if !known {
                return None;
            }
            if !out.iter().any(|held| held == token) {
                out.push(token.to_string());
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// A redirect to the client's `redirect_uri` with `params`, its
    /// `state` and the issuer (RFC 9207) after them.
    fn redirect(
        &self,
        redirect_uri: &str,
        params: &[(&str, &str)],
        state: Option<&str>,
    ) -> Response {
        Response {
            status: 303,
            headers: vec![(
                "location".to_string(),
                returned(redirect_uri, params, state, &self.issuer),
            )],
            ..Response::default()
        }
    }

    /// `POST /oauth/token`.
    async fn token(&self, ctx: &mut Ctx<'_>, request: &Request) -> Response {
        match self.exchange(ctx, request).await {
            Ok(response) => response,
            Err(refusal) => refusal.response(),
        }
    }

    async fn exchange(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
    ) -> Result<Response, TokenRefusal> {
        if request.body.len() > TOKEN_BODY_BYTES {
            return Err(TokenRefusal::Request("The request is too large."));
        }
        let form = std::str::from_utf8(&request.body)
            .ok()
            .and_then(super::query_values)
            .ok_or(TokenRefusal::Request("The request isn't form-encoded."))?;
        if form.values().any(|values| values.len() > 1) {
            return Err(TokenRefusal::Request(
                "A parameter is given more than once.",
            ));
        }
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
        match one("grant_type").as_deref() {
            Some("authorization_code") => {}
            Some(_) => return Err(TokenRefusal::UnsupportedGrant),
            None => return Err(TokenRefusal::Request("`grant_type` is required.")),
        }
        // The client: by Basic (RFC 6749 §2.3.1), else in the form.
        let basic = match request.header("authorization") {
            Some(header) => Some(basic_credentials(header).ok_or(TokenRefusal::Client(true))?),
            None => None,
        };
        let (client_text, secret) = match (basic, one("client_secret")) {
            (Some(_), Some(_)) => {
                return Err(TokenRefusal::Request("The client is authenticated twice."));
            }
            (Some((id, secret)), None) => {
                if one("client_id").is_some_and(|given| given != id) {
                    return Err(TokenRefusal::Client(true));
                }
                (Some(id), Some(secret))
            }
            (None, secret) => (one("client_id"), secret),
        };
        let used_basic = request.header("authorization").is_some();
        let client_id = client_text
            .as_deref()
            .and_then(parse_uuid)
            .ok_or(TokenRefusal::Client(used_basic))?;
        let unavailable = TokenRefusal::Unavailable;
        let database = ctx.host().database(&self.plan.store).ok_or(unavailable)?;
        let rows = database
            .query_once(CLIENT, &[SqlValue::Uuid(client_id)])
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        let Some([_, _, kept_secret]) = rows.first().map(Vec::as_slice) else {
            return Err(TokenRefusal::Client(used_basic));
        };
        match (kept_secret, secret.as_deref()) {
            (SqlValue::Text(kept), Some(given))
                if constant_eq(verifier(given).as_bytes(), kept.as_bytes()) => {}
            (SqlValue::Null(_), None) => {}
            _ => return Err(TokenRefusal::Client(used_basic)),
        }
        let code = one("code").ok_or(TokenRefusal::Request("`code` is required."))?;
        let code_verifier =
            one("code_verifier").ok_or(TokenRefusal::Request("`code_verifier` is required."))?;
        // Taken once, whatever comes of it.
        let rows = database
            .query_once(TAKE, &[SqlValue::Text(verifier(&code))])
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        let Some(
            [
                SqlValue::Uuid(granted_to),
                SqlValue::Text(redirect_uri),
                SqlValue::Text(scopes),
                SqlValue::Text(challenge),
                nonce,
                SqlValue::Uuid(user),
                method,
                strength,
                SqlValue::Timestamp(auth_time),
                SqlValue::Timestamp(expires),
            ],
        ) = rows.first().map(Vec::as_slice)
        else {
            return Err(TokenRefusal::Grant);
        };
        let now = ctx.now();
        let proved = jadpo_value::encoding::to_base64url(&jadpo_value::hash::sha256(
            code_verifier.as_bytes(),
        ));
        if *granted_to != client_id
            || *expires <= now.saturating_mul(1000)
            || one("redirect_uri").is_some_and(|given| given != *redirect_uri)
            || !is_verifier(&code_verifier)
            || !constant_eq(proved.as_bytes(), challenge.as_bytes())
        {
            return Err(TokenRefusal::Grant);
        }
        let asked = super::identity::scope_tokens(scopes);
        let openid = asked.iter().any(|token| token == OPENID);
        let narrowed: Vec<&str> = asked
            .iter()
            .map(String::as_str)
            .filter(|token| *token != OPENID)
            .collect();
        let (Some(secret), Some(id)) = (new_token(ctx), ctx.new_id()) else {
            return Err(TokenRefusal::Server);
        };
        let token = format!("{ACCESS_TOKEN_PREFIX}{secret}");
        database
            .query_once(
                ISSUE,
                &[
                    SqlValue::Uuid(id),
                    SqlValue::Uuid(*user),
                    SqlValue::Text(verifier(&token)),
                    micros(now),
                    micros(now.saturating_add(ACCESS_TOKEN_MS)),
                    method.clone(),
                    strength.clone(),
                    SqlValue::Text(narrowed.join(" ")),
                    SqlValue::Uuid(client_id),
                ],
            )
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        let mut body = String::from("{\"access_token\":");
        jadpo_value::json::write_string(&token, &mut body);
        body.push_str(",\"token_type\":\"Bearer\",\"expires_in\":");
        body.push_str(&(ACCESS_TOKEN_MS / 1000).to_string());
        body.push_str(",\"scope\":");
        jadpo_value::json::write_string(&asked.join(" "), &mut body);
        if openid {
            let (kid, key) = self.key(ctx).await.map_err(|_| TokenRefusal::Server)?;
            let client = format_uuid(&client_id);
            let mut claims = String::from("{\"iss\":");
            jadpo_value::json::write_string(&self.issuer, &mut claims);
            claims.push_str(",\"sub\":");
            jadpo_value::json::write_string(&format_uuid(user), &mut claims);
            claims.push_str(",\"aud\":");
            jadpo_value::json::write_string(&client, &mut claims);
            let seconds = now / 1000;
            claims.push_str(&format!(
                ",\"iat\":{seconds},\"exp\":{},\"auth_time\":{}",
                seconds + ACCESS_TOKEN_MS / 1000,
                auth_time / 1_000_000
            ));
            if let SqlValue::Text(nonce) = nonce {
                claims.push_str(",\"nonce\":");
                jadpo_value::json::write_string(nonce, &mut claims);
            }
            claims.push('}');
            let signed = key.sign(&kid, &claims).ok_or(TokenRefusal::Server)?;
            body.push_str(",\"id_token\":");
            jadpo_value::json::write_string(&signed, &mut body);
        }
        body.push('}');
        Ok(Response {
            status: 200,
            headers: vec![
                ("content-type".to_string(), "application/json".to_string()),
                ("cache-control".to_string(), "no-store".to_string()),
                ("pragma".to_string(), "no-cache".to_string()),
            ],
            body: body.into_bytes(),
            ..Response::default()
        })
    }

    /// The ID tokens' key and its `kid`, made and kept once.
    async fn key(
        &self,
        ctx: &mut Ctx<'_>,
    ) -> Result<(String, jadpo_value::jwt::Es256Key), (u16, &'static str, &'static str)> {
        let ring = ctx
            .started()
            .field_ring()
            .and_then(|ring| ring.derived(OAUTH_KEY).ok())
            .ok_or(AUTHENTICATION_MISCONFIGURED)?;
        let context = jadpo_std::read::sealed_context(
            &format!("{}.sealed", jadpo_std::system::OAUTH_KEYS.table),
            ID_TOKEN,
        );
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let kept = database
            .query_once(KEY, &[SqlValue::Text(ID_TOKEN.to_string())])
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        if kept.is_empty() {
            let mut secret = [0u8; 32];
            if !ctx.secret_random_bytes(&mut secret) {
                return Err(AUTHENTICATION_MISCONFIGURED);
            }
            let key = jadpo_value::jwt::Es256Key::from_secret(&secret);
            let (x, y) = key.public().ok_or(AUTHENTICATION_MISCONFIGURED)?;
            // Named by its public point, so a `kid` says nothing of the key.
            let kid = jadpo_value::encoding::to_base64url(
                &jadpo_value::hash::sha256(format!("{x}.{y}").as_bytes())[..12],
            );
            let sealed = jadpo_value::crypto::encrypt(
                &secret,
                &ring,
                &context,
                &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
            )
            .map_err(|_| AUTHENTICATION_MISCONFIGURED)?;
            let database = ctx
                .host()
                .database(&self.plan.store)
                .ok_or(AUTHENTICATION_UNAVAILABLE)?;
            database
                .query_once(
                    PUT_KEY,
                    &[
                        SqlValue::Text(ID_TOKEN.to_string()),
                        SqlValue::Text(kid),
                        SqlValue::Bytes(sealed),
                        micros(ctx.now()),
                    ],
                )
                .await
                .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        }
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let rows = database
            .query_once(KEY, &[SqlValue::Text(ID_TOKEN.to_string())])
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        let Some([SqlValue::Text(kid), SqlValue::Bytes(sealed)]) = rows.first().map(Vec::as_slice)
        else {
            return Err(AUTHENTICATION_UNAVAILABLE);
        };
        let opened = jadpo_value::crypto::decrypt(sealed, &ring, &context)
            .map_err(|_| AUTHENTICATION_MISCONFIGURED)?;
        let secret: [u8; 32] = opened
            .as_slice()
            .try_into()
            .map_err(|_| AUTHENTICATION_MISCONFIGURED)?;
        Ok((
            kid.clone(),
            jadpo_value::jwt::Es256Key::from_secret(&secret),
        ))
    }

    /// `GET /oauth/jwks`.
    async fn jwks(&self, ctx: &mut Ctx<'_>, request_id: &str) -> Response {
        let (kid, key) = match self.key(ctx).await {
            Ok(found) => found,
            Err(failure) => return runtime_failure(failure, request_id, None),
        };
        let Some((x, y)) = key.public() else {
            return runtime_failure(AUTHENTICATION_MISCONFIGURED, request_id, None);
        };
        let mut body = String::from(
            "{\"keys\":[{\"kty\":\"EC\",\"crv\":\"P-256\",\"use\":\"sig\",\"alg\":\"ES256\",\"kid\":",
        );
        jadpo_value::json::write_string(&kid, &mut body);
        body.push_str(",\"x\":");
        jadpo_value::json::write_string(&x, &mut body);
        body.push_str(",\"y\":");
        jadpo_value::json::write_string(&y, &mut body);
        body.push_str("}]}");
        json(body, "public, max-age=300")
    }

    /// The OpenID Connect discovery document, which is also the OAuth
    /// authorization server's metadata.
    fn metadata(&self) -> Response {
        let base = self.base();
        let mut document = serde_json::Map::new();
        let mut put = |name: &str, value: serde_json::Value| {
            document.insert(name.to_string(), value);
        };
        let words = |words: &[&str]| -> serde_json::Value {
            words
                .iter()
                .map(|word| serde_json::Value::from(*word))
                .collect()
        };
        put("issuer", self.issuer.clone().into());
        for (name, step) in [
            ("authorization_endpoint", OAuthStep::Authorize),
            ("token_endpoint", OAuthStep::Token),
            ("jwks_uri", OAuthStep::Jwks),
        ] {
            put(name, format!("{base}{}", step.path()).into());
        }
        let mut scopes = vec![OPENID];
        scopes.extend(self.oauth.scopes.iter().map(|scope| scope.token.as_str()));
        put("scopes_supported", words(&scopes));
        put("response_types_supported", words(&["code"]));
        put("response_modes_supported", words(&["query"]));
        put("grant_types_supported", words(&["authorization_code"]));
        put("code_challenge_methods_supported", words(&["S256"]));
        put(
            "token_endpoint_auth_methods_supported",
            words(&["none", "client_secret_basic", "client_secret_post"]),
        );
        put("subject_types_supported", words(&["public"]));
        put("id_token_signing_alg_values_supported", words(&["ES256"]));
        put(
            "claims_supported",
            words(&["iss", "sub", "aud", "iat", "exp", "auth_time", "nonce"]),
        );
        put(
            "authorization_response_iss_parameter_supported",
            true.into(),
        );
        json(
            serde_json::Value::Object(document).to_string(),
            "public, max-age=300",
        )
    }
}

/// A JSON response that may be kept for `cache`.
fn json(body: String, cache: &str) -> Response {
    Response {
        status: 200,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), cache.to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
    }
}

/// `redirect_uri` with `params`, the `state` and the issuer added to its
/// query.
fn returned(
    redirect_uri: &str,
    params: &[(&str, &str)],
    state: Option<&str>,
    issuer: &str,
) -> String {
    let mut pairs: Vec<(&str, &str)> = params.to_vec();
    if let Some(state) = state {
        pairs.push(("state", state));
    }
    pairs.push(("iss", issuer));
    let separator = if redirect_uri.contains('?') { '&' } else { '?' };
    format!("{redirect_uri}{separator}{}", super::grants::form(&pairs))
}

/// Whether `text` is an S256 challenge: a SHA-256 digest as 43 unpadded
/// Base64url characters.
fn is_challenge(text: &str) -> bool {
    text.len() == 43
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether `text` is a PKCE verifier: 43 to 128 unreserved characters
/// (RFC 7636 §4.1).
fn is_verifier(text: &str) -> bool {
    (43..=128).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// A Basic `Authorization` header's client id and secret, each
/// form-decoded (RFC 6749 §2.3.1).
fn basic_credentials(header: &str) -> Option<(String, String)> {
    let (scheme, encoded) = header.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = jadpo_value::encoding::from_base64(encoded.trim())?;
    let text = String::from_utf8(decoded).ok()?;
    let (id, secret) = text.split_once(':')?;
    let pairs = super::query_values(&format!("id={id}&secret={secret}"))?;
    let take = |name: &str| pairs.get(name)?.first().cloned();
    Some((take("id")?, take("secret")?))
}

/// Why the token endpoint refuses, as RFC 6749 §5.2 says it.
#[derive(Clone, Copy, Debug)]
enum TokenRefusal {
    /// `invalid_request`, and why.
    Request(&'static str),
    /// `invalid_client`, 401; with a Basic challenge when the client sent
    /// one.
    Client(bool),
    /// `invalid_grant`: the code unknown, used, expired, another client's
    /// or another redirect URI's, or the verifier not its challenge's.
    Grant,
    /// `unsupported_grant_type`: only `authorization_code` is taken.
    UnsupportedGrant,
    /// `temporarily_unavailable`, 503.
    Unavailable,
    /// `server_error`, 500.
    Server,
}

impl TokenRefusal {
    fn response(self) -> Response {
        let (status, error, description) = match self {
            TokenRefusal::Request(why) => (400, "invalid_request", why),
            TokenRefusal::Client(_) => (
                401,
                "invalid_client",
                "The client isn't known, or its secret is wrong.",
            ),
            TokenRefusal::Grant => (
                400,
                "invalid_grant",
                "The code is unknown, used, expired, or doesn't match the client, the redirect URI or the verifier.",
            ),
            TokenRefusal::UnsupportedGrant => (
                400,
                "unsupported_grant_type",
                "Only the authorization_code grant is taken.",
            ),
            TokenRefusal::Unavailable => (
                503,
                "temporarily_unavailable",
                "Signing in is temporarily unavailable.",
            ),
            TokenRefusal::Server => (
                500,
                "server_error",
                "Signing in isn't configured correctly.",
            ),
        };
        let mut body = String::from("{\"error\":");
        jadpo_value::json::write_string(error, &mut body);
        body.push_str(",\"error_description\":");
        jadpo_value::json::write_string(description, &mut body);
        body.push('}');
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ];
        if let TokenRefusal::Client(true) = self {
            headers.push((
                "www-authenticate".to_string(),
                "Basic realm=\"oauth\"".to_string(),
            ));
        }
        Response {
            status,
            headers,
            body: body.into_bytes(),
            ..Response::default()
        }
    }
}

// --- the operations code calls ----------------------------------------------------

/// The identity plan's OAuth provider, and the plan.
fn provider<'p>(
    plan: Option<&'p IdentityPlan>,
) -> Option<(&'p IdentityPlan, &'p OAuthProviderPlan)> {
    let plan = plan?;
    Some((plan, plan.oauth.as_ref()?))
}

fn defect(ctx: &mut Ctx<'_>, what: &str, site: u32) -> Stored {
    Stored::Fault(ctx.fault(crate::FaultKind::Defect(what.to_string()), site))
}

/// The refusal `failure` raises at `site`.
fn failed(ctx: &mut Ctx<'_>, failure: (u16, &'static str, &'static str), site: u32) -> Stored {
    raised(
        ctx,
        super::magic_links::Refused::Failure(failure, None),
        site,
    )
}

/// The request `id` names, not yet decided, from the browser the request
/// being answered came from, unexpired: its client, redirect URI,
/// scope-tokens and `state`. `Err` with what to raise otherwise.
async fn pending(
    ctx: &mut Ctx<'_>,
    plan: &IdentityPlan,
    id: [u8; 16],
    site: u32,
) -> Result<([u8; 16], String, String, Option<String>), Stored> {
    let given = ctx.oauth_cookie().map(str::to_string);
    let rows = match ctx.transaction(&plan.store).await {
        Ok(transaction) => transaction.query(PENDING, &[SqlValue::Uuid(id)]).await,
        Err(error) => Err(error),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return Err(stopped(ctx, error, site)),
    };
    let now = ctx.now();
    match rows.first().map(Vec::as_slice) {
        Some(
            [
                SqlValue::Uuid(client),
                SqlValue::Text(redirect_uri),
                SqlValue::Text(scopes),
                state,
                SqlValue::Text(binding),
                SqlValue::Timestamp(expires),
            ],
        ) if given
            .as_deref()
            .is_some_and(|given| constant_eq(verifier(given).as_bytes(), binding.as_bytes()))
            && *expires > now.saturating_mul(1000) =>
        {
            let state = match state {
                SqlValue::Text(state) => Some(state.clone()),
                _ => None,
            };
            Ok((*client, redirect_uri.clone(), scopes.clone(), state))
        }
        _ => Err(failed(ctx, REQUEST_EXPIRED, site)),
    }
}

/// A request's id as code passes it.
fn request_id(ctx: &mut Ctx<'_>, value: &Value, site: u32) -> Result<[u8; 16], Stored> {
    match value {
        Value::Uuid(text) => parse_uuid(text).ok_or_else(|| failed(ctx, REQUEST_EXPIRED, site)),
        _ => Err(defect(ctx, "an OAuth request's id that isn't a Uuid", site)),
    }
}

/// `oauth.request(request_id)` at site `site`: the client's request, as
/// the consent page shows it.
pub async fn request_op(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    args: &[Value],
    site: u32,
) -> Stored {
    let Some((plan, oauth)) = provider(plan) else {
        return defect(ctx, "`oauth.request` with no `oauth_provider:`", site);
    };
    let [id] = args else {
        return defect(ctx, "`oauth.request` called with the wrong arguments", site);
    };
    let id = match request_id(ctx, id, site) {
        Ok(id) => id,
        Err(stored) => return stored,
    };
    let (client, _, scopes, _) = match pending(ctx, plan, id, site).await {
        Ok(found) => found,
        Err(stored) => return stored,
    };
    let rows = match ctx.transaction(&plan.store).await {
        Ok(transaction) => transaction.query(CLIENT, &[SqlValue::Uuid(client)]).await,
        Err(error) => Err(error),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return stopped(ctx, error, site),
    };
    // A client revoked while its request waited.
    let Some([SqlValue::Text(name), ..]) = rows.first().map(Vec::as_slice) else {
        return failed(ctx, REQUEST_EXPIRED, site);
    };
    let name = name.clone();
    let asked = super::identity::scope_tokens(&scopes);
    let listed: Vec<Value> = asked
        .iter()
        .filter_map(|token| oauth.scopes.iter().find(|scope| scope.token == *token))
        .map(|scope| {
            Value::record(
                OAUTH_REQUESTED_SCOPE,
                vec![
                    (Rc::from("token"), Value::text(&scope.token)),
                    (Rc::from("description"), Value::text(&scope.description)),
                ],
            )
        })
        .collect();
    Stored::Value(Value::record(
        OAUTH_REQUEST,
        vec![
            (Rc::from("request_id"), uuid_value(&id)),
            (Rc::from("client_id"), uuid_value(&client)),
            (Rc::from("client_name"), Value::text(&name)),
            (Rc::from("scopes"), Value::list(listed)),
            (
                Rc::from("openid"),
                Value::Bool(asked.iter().any(|token| token == OPENID)),
            ),
        ],
    ))
}

fn uuid_value(id: &[u8; 16]) -> Value {
    Value::Uuid(Rc::from(format_uuid(id)))
}

/// `oauth.approve(request_id, user)` at site `site`: the request approved
/// for the signed-in person, from their own browser session, and the
/// address the browser goes back to with its code.
pub async fn approve(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    args: &[Value],
    site: u32,
) -> Stored {
    let Some((plan, _)) = provider(plan) else {
        return defect(ctx, "`oauth.approve` with no `oauth_provider:`", site);
    };
    let [id, user] = args else {
        return defect(ctx, "`oauth.approve` called with the wrong arguments", site);
    };
    let id = match request_id(ctx, id, site) {
        Ok(id) => id,
        Err(stored) => return stored,
    };
    let person = match user {
        Value::Record(fields) => fields.get("id").and_then(|id| match id {
            Value::Uuid(text) => parse_uuid(text),
            _ => None,
        }),
        _ => None,
    };
    let Some(person) = person else {
        return defect(ctx, "`oauth.approve` for a value that isn't a user", site);
    };
    // The person approving is the one signed in, with a browser session.
    let caller = ctx.caller().and_then(|caller| {
        let Value::Record(fields) = &caller.value else {
            return None;
        };
        let Some(Value::Uuid(text)) = fields.get("id") else {
            return None;
        };
        (parse_uuid(text)? == person).then_some(caller.session?)
    });
    let Some(session) = caller else {
        return failed(ctx, NOT_PERMITTED, site);
    };
    let now = ctx.now();
    let rows = match ctx.transaction(&plan.store).await {
        Ok(transaction) => {
            transaction
                .query(
                    CONSENTING,
                    &[SqlValue::Uuid(session), SqlValue::Uuid(person), micros(now)],
                )
                .await
        }
        Err(error) => Err(error),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return stopped(ctx, error, site),
    };
    let Some([SqlValue::Timestamp(started), method, strength]) = rows.first().map(Vec::as_slice)
    else {
        return failed(ctx, NOT_PERMITTED, site);
    };
    let (started, method, strength) = (*started, method.clone(), strength.clone());
    let (_, redirect_uri, _, state) = match pending(ctx, plan, id, site).await {
        Ok(found) => found,
        Err(stored) => return stored,
    };
    let Some(code) = new_token(ctx) else {
        return defect(ctx, "an OAuth request approved with no randomness", site);
    };
    let approved = execute(
        ctx,
        &plan.store,
        APPROVE,
        &[
            SqlValue::Uuid(id),
            SqlValue::Text(verifier(&code)),
            SqlValue::Uuid(person),
            method,
            strength,
            SqlValue::Timestamp(started),
        ],
    )
    .await;
    match approved {
        Ok(1) => {}
        Ok(_) => return failed(ctx, REQUEST_EXPIRED, site),
        Err(error) => return stopped(ctx, error, site),
    }
    // The code is shown once, in this route's answer.
    ctx.issued();
    let issuer = ctx
        .started()
        .auth()
        .oauth_issuer()
        .unwrap_or_default()
        .to_string();
    Stored::Value(redirect_value(&returned(
        &redirect_uri,
        &[("code", &code)],
        state.as_deref(),
        &issuer,
    )))
}

/// `oauth.deny(request_id)` at site `site`: the request refused, and the
/// address the browser goes back to saying so.
pub async fn deny(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    args: &[Value],
    site: u32,
) -> Stored {
    let Some((plan, _)) = provider(plan) else {
        return defect(ctx, "`oauth.deny` with no `oauth_provider:`", site);
    };
    let [id] = args else {
        return defect(ctx, "`oauth.deny` called with the wrong arguments", site);
    };
    let id = match request_id(ctx, id, site) {
        Ok(id) => id,
        Err(stored) => return stored,
    };
    let (_, redirect_uri, _, state) = match pending(ctx, plan, id, site).await {
        Ok(found) => found,
        Err(stored) => return stored,
    };
    match execute(ctx, &plan.store, DENY, &[SqlValue::Uuid(id)]).await {
        Ok(1) => {}
        Ok(_) => return failed(ctx, REQUEST_EXPIRED, site),
        Err(error) => return stopped(ctx, error, site),
    }
    let issuer = ctx
        .started()
        .auth()
        .oauth_issuer()
        .unwrap_or_default()
        .to_string();
    Stored::Value(redirect_value(&returned(
        &redirect_uri,
        &[("error", "access_denied")],
        state.as_deref(),
        &issuer,
    )))
}

fn redirect_value(address: &str) -> Value {
    Value::record(
        OAUTH_REDIRECT,
        vec![(Rc::from("address"), Value::text(address))],
    )
}

/// `OAuthClient.register(name, redirect_uris, confidential:)` at site
/// `site`: keeps a client, and gives a confidential one its secret, the
/// one time anyone sees it.
pub async fn register(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    args: &[Value],
    site: u32,
) -> Stored {
    let Some((plan, _)) = provider(plan) else {
        return defect(
            ctx,
            "`OAuthClient.register` with no `oauth_provider:`",
            site,
        );
    };
    let [
        Value::Text(name),
        Value::List(uris),
        Value::Bool(confidential),
    ] = args
    else {
        return defect(
            ctx,
            "`OAuthClient.register` called with the wrong arguments",
            site,
        );
    };
    let name = name.trim();
    let mut kept: Vec<String> = Vec::new();
    for uri in uris.iter() {
        let Value::Text(uri) = uri else {
            return failed(ctx, CLIENT_INVALID, site);
        };
        if !jadpo_std::oauth::redirect_allowed(uri) {
            return failed(ctx, CLIENT_INVALID, site);
        }
        if !kept.iter().any(|held| held.as_str() == uri.as_ref()) {
            kept.push(uri.to_string());
        }
    }
    if name.is_empty()
        || name.chars().any(char::is_control)
        || name.chars().count() > 200
        || kept.is_empty()
    {
        return failed(ctx, CLIENT_INVALID, site);
    }
    let Some(id) = ctx.new_id() else {
        return defect(ctx, "a client registered with no randomness", site);
    };
    let secret = if *confidential {
        let Some(token) = new_token(ctx) else {
            return defect(ctx, "a client registered with no randomness", site);
        };
        Some(format!("{CLIENT_SECRET_PREFIX}{token}"))
    } else {
        None
    };
    let params = [
        SqlValue::Uuid(id),
        SqlValue::Text(name.to_string()),
        SqlValue::Text(kept.join(" ")),
        secret
            .as_deref()
            .map_or(SqlValue::Null(SqlType::Text), |secret| {
                SqlValue::Text(verifier(secret))
            }),
        micros(ctx.now()),
    ];
    if let Err(error) = execute(ctx, &plan.store, REGISTER, &params).await {
        return stopped(ctx, error, site);
    }
    if secret.is_some() {
        ctx.issued();
    }
    Stored::Value(Value::record(
        REGISTERED_CLIENT,
        vec![
            (Rc::from("client_id"), uuid_value(&id)),
            (
                Rc::from("client_secret"),
                secret.as_deref().map_or(Value::None, Value::text),
            ),
        ],
    ))
}

/// `OAuthClient.list()` at site `site`: every client, oldest first, never
/// a secret.
pub async fn clients(ctx: &mut Ctx<'_>, plan: Option<&IdentityPlan>, site: u32) -> Stored {
    let Some((plan, _)) = provider(plan) else {
        return defect(ctx, "`OAuthClient.list` with no `oauth_provider:`", site);
    };
    let rows = match ctx.read_transaction(&plan.store).await {
        Ok(transaction) => transaction.query(CLIENTS, &[]).await,
        Err(error) => Err(error),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return stopped(ctx, error, site),
    };
    let mut listed = Vec::with_capacity(rows.len());
    for row in &rows {
        let [
            SqlValue::Uuid(id),
            SqlValue::Text(name),
            SqlValue::Text(uris),
            secret,
            SqlValue::Timestamp(registered),
        ] = row.as_slice()
        else {
            return defect(ctx, "a client's row that isn't one", site);
        };
        listed.push(Value::record(
            ISSUED_CLIENT,
            vec![
                (Rc::from("client_id"), uuid_value(id)),
                (Rc::from("name"), Value::text(name)),
                (
                    Rc::from("redirect_uris"),
                    Value::list(
                        uris.split(' ')
                            .filter(|uri| !uri.is_empty())
                            .map(Value::text)
                            .collect(),
                    ),
                ),
                (
                    Rc::from("confidential"),
                    Value::Bool(matches!(secret, SqlValue::Text(_))),
                ),
                (Rc::from("registered_at"), Value::Instant(registered / 1000)),
            ],
        ));
    }
    Stored::Value(Value::list(listed))
}

/// `OAuthClient.revoke(client_id)` at site `site`: the client removed,
/// with its requests under way and every access token given to it.
pub async fn revoke(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    args: &[Value],
    site: u32,
) -> Stored {
    let Some((plan, _)) = provider(plan) else {
        return defect(ctx, "`OAuthClient.revoke` with no `oauth_provider:`", site);
    };
    let [Value::Uuid(id)] = args else {
        return defect(
            ctx,
            "`OAuthClient.revoke` called with the wrong arguments",
            site,
        );
    };
    let Some(id) = parse_uuid(id) else {
        return defect(
            ctx,
            "`OAuthClient.revoke` called with the wrong arguments",
            site,
        );
    };
    for statement in [REVOKE_TOKENS, REVOKE_REQUESTS, REVOKE] {
        if let Err(error) = execute(ctx, &plan.store, statement, &[SqlValue::Uuid(id)]).await {
            return stopped(ctx, error, site);
        }
    }
    Stored::Value(Value::Unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_carries_its_parameters_state_and_issuer() {
        assert_eq!(
            returned(
                "https://client.example/cb",
                &[("code", "abc")],
                Some("s 1"),
                "https://app.example"
            ),
            "https://client.example/cb?code=abc&state=s%201&iss=https%3A%2F%2Fapp.example"
        );
        assert_eq!(
            returned(
                "http://127.0.0.1:4000/cb?x=1",
                &[("error", "access_denied")],
                None,
                "i"
            ),
            "http://127.0.0.1:4000/cb?x=1&error=access_denied&iss=i"
        );
    }

    #[test]
    fn a_challenge_and_a_verifier_are_held_to_rfc_7636() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge =
            jadpo_value::encoding::to_base64url(&jadpo_value::hash::sha256(verifier.as_bytes()));
        // RFC 7636 §B's example.
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert!(is_challenge(&challenge) && is_verifier(verifier));
        assert!(!is_challenge("short") && !is_verifier("short"));
        assert!(!is_verifier(&"a".repeat(129)));
        assert!(!is_verifier(&format!("{}!", "a".repeat(43))));
    }

    #[test]
    fn basic_credentials_are_form_decoded() {
        let header = format!(
            "Basic {}",
            jadpo_value::encoding::to_base64(b"client%3Aone:s%20ecret")
        );
        assert_eq!(
            basic_credentials(&header),
            Some(("client:one".to_string(), "s ecret".to_string()))
        );
        assert_eq!(basic_credentials("Bearer x"), None);
    }
}
