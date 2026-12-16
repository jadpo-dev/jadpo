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
//!   narrowed to the scopes approved, for an hour; a refresh token,
//!   `jadpo_refresh_` and 64, as its verifier in
//!   `jadpo_oauth_refresh_tokens`, for 30 days; with `openid`, an ID token
//!   signed ES256. A `refresh_token` grant uses its token once, for its
//!   own client, and gives the next access and refresh tokens with the
//!   scopes approved, or fewer asked for; a token used already ends
//!   every token of its approval (RFC 9700 §4.14.2). Its refusals are RFC
//!   6749 §5.2's.
//!   A `client_credentials` grant (RFC 6749 §4.4) from a confidential
//!   client tied to a service record gives an access token that acts as
//!   that service for an hour, kept in `jadpo_oauth_service_tokens`,
//!   narrowed to the scopes asked for, with no refresh token.
//! - **`POST /oauth/revoke`** ends a client's own access token, or its
//!   refresh token with every token of that approval (RFC 7009).
//! - **A client named by a metadata document** (area 8, "Clients named by
//!   a metadata document"), while the app serves tools, gives the
//!   document's `https` address as its `client_id`. `/oauth/authorize`
//!   reads it through the host's guarded [`crate::Outbound`]
//!   ([`super::client_metadata`]), counted as a registration from the
//!   asking address, and keeps it as a public client by that address,
//!   fresh for what its headers say; the token and revocation endpoints
//!   find it by the address and never read it.
//! - **`GET /oauth/jwks`** and the two discovery documents describe the
//!   rest. The ID tokens' key is 32 random bytes made once and kept sealed
//!   in `jadpo_oauth_keys` with `field_encryption_key:`.

use std::collections::BTreeMap;
use std::rc::Rc;

use jadpo_std::http::IdentityPlan;
use jadpo_std::oauth::{
    ACCESS_TOKEN_MS, ACCESS_TOKEN_PREFIX, CLIENT_CREDENTIALS, CLIENT_SECRET_PREFIX, ISSUED_CLIENT,
    MCP_TOKEN_PREFIX, OAUTH_REDIRECT, OAUTH_REQUEST, OAUTH_REQUESTED_SCOPE, OAuthProviderPlan,
    OAuthStep, OPENID, REFRESH_TOKEN_MS, REFRESH_TOKEN_PREFIX, REGISTERED_CLIENT, REQUEST_MS,
};
use jadpo_std::read::SqlType;
use jadpo_value::Value;

use super::client_metadata;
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
/// spaces, its secret's verifier for a confidential client, and the
/// service it acts as when it is tied to one.
pub(crate) const CLIENT: &str = "SELECT \"name\", \"redirect_uris\", \"secret_verifier\", \"service_id\" FROM \"jadpo_oauth_clients\" WHERE \"id\" = $1";

/// A client registered, not named by a metadata document, by `$1` its
/// `id`, as [`CLIENT`] gives it: what a client asking by its `Uuid` is, so
/// one named by a document is found only by its address and read again
/// when that is due.
pub(crate) const REGISTERED: &str = "SELECT \"name\", \"redirect_uris\", \"secret_verifier\", \"service_id\" FROM \"jadpo_oauth_clients\" WHERE \"id\" = $1 AND \"metadata_address\" IS NULL";

/// A client named by a metadata document, by `$1` its address: its `id`,
/// name, redirect URIs separated by spaces, and until when what was read
/// of its document is kept (area 8, "Clients named by a metadata
/// document").
pub(crate) const CLIENT_AT: &str = "SELECT \"id\", \"name\", \"redirect_uris\", \"fresh_until\" FROM \"jadpo_oauth_clients\" WHERE \"metadata_address\" = $1";

/// Keeps what a client's metadata document says, the first time as a new
/// public client and after that over what was kept, whichever instance
/// reads it first: `$1` a new `id`, `$2` its name, `$3` its redirect URIs,
/// `$4` the time now, `$5` the document's address and `$6` until when it
/// is kept. The client's `id`.
pub(crate) const KEEP_DOCUMENT: &str = "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\", \"metadata_address\", \"fresh_until\") VALUES ($1, $2, $3, NULL, $4, $5, $6) ON CONFLICT (\"metadata_address\") DO UPDATE SET \"name\" = EXCLUDED.\"name\", \"redirect_uris\" = EXCLUDED.\"redirect_uris\", \"fresh_until\" = EXCLUDED.\"fresh_until\" RETURNING \"id\"";

/// Keeps a new client: `$1` to `$5` its `id`, name, redirect URIs,
/// secret's verifier and when it was registered.
pub(crate) const REGISTER: &str = "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\") VALUES ($1, $2, $3, $4, $5)";

/// Keeps a new client tied to a service, `$6`, for a call a test makes
/// without a caller: [`jadpo_std::oauth::OAuthServicePlan::register`]
/// otherwise, which asks that the caller may update the service.
pub(crate) const REGISTER_SERVICE: &str = "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\", \"service_id\") VALUES ($1, $2, $3, $4, $5, $6)";

/// Every client, oldest first.
pub(crate) const CLIENTS: &str = "SELECT \"id\", \"name\", \"redirect_uris\", \"secret_verifier\", \"registered_at\", \"service_id\" FROM \"jadpo_oauth_clients\" ORDER BY \"registered_at\", \"id\"";

/// Removes a client, `$1`.
pub(crate) const REVOKE: &str = "DELETE FROM \"jadpo_oauth_clients\" WHERE \"id\" = $1";

/// Ends every access token given to a client, `$1`.
pub(crate) const REVOKE_TOKENS: &str = "DELETE FROM \"jadpo_sessions\" WHERE \"client_id\" = $1";

/// Ends every refresh token given to a client, `$1`.
pub(crate) const REVOKE_REFRESH: &str =
    "DELETE FROM \"jadpo_oauth_refresh_tokens\" WHERE \"client_id\" = $1";

/// Ends every token a client, `$1`, holds as its service.
pub(crate) const REVOKE_SERVICE_TOKENS: &str =
    "DELETE FROM \"jadpo_oauth_service_tokens\" WHERE \"client_id\" = $1";

/// Keeps a `client_credentials` token: `$1` to `$7` its `id`, the service
/// it acts as, its client, verifier and scope-tokens, and when it starts
/// and ends.
pub(crate) const PUT_SERVICE_TOKEN: &str = "INSERT INTO \"jadpo_oauth_service_tokens\" (\"id\", \"principal_id\", \"client_id\", \"verifier\", \"scopes\", \"started_at\", \"ends_at\") VALUES ($1, $2, $3, $4, $5, $6, $7)";

/// Drops the `client_credentials` tokens that ended before `$1`.
pub(crate) const SWEEP_SERVICE_TOKENS: &str =
    "DELETE FROM \"jadpo_oauth_service_tokens\" WHERE \"ends_at\" <= $1";

/// The client a `client_credentials` token was given to, by `$1` its
/// verifier.
pub(crate) const SERVICE_ACCESS_OF: &str =
    "SELECT \"client_id\" FROM \"jadpo_oauth_service_tokens\" WHERE \"verifier\" = $1";

/// Ends a `client_credentials` token, by `$1` its verifier, given to `$2`.
pub(crate) const REVOKE_SERVICE_ACCESS: &str =
    "DELETE FROM \"jadpo_oauth_service_tokens\" WHERE \"verifier\" = $1 AND \"client_id\" = $2";

/// Drops every request a client, `$1`, has under way.
pub(crate) const REVOKE_REQUESTS: &str =
    "DELETE FROM \"jadpo_oauth_requests\" WHERE \"client_id\" = $1";

/// Drops the requests that expired before `$1`.
pub(crate) const SWEEP: &str = "DELETE FROM \"jadpo_oauth_requests\" WHERE \"expires_at\" <= $1";

/// Keeps a request under way: `$1` to `$9` its `id`, client, redirect URI,
/// scope-tokens, `state`, PKCE challenge, `nonce`, binding cookie's
/// verifier and when it expires.
pub(crate) const PUT: &str = "INSERT INTO \"jadpo_oauth_requests\" (\"id\", \"client_id\", \"redirect_uri\", \"scopes\", \"state\", \"code_challenge\", \"nonce\", \"binding\", \"expires_at\", \"resource\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)";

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
pub(crate) const TAKE: &str = "DELETE FROM \"jadpo_oauth_requests\" WHERE \"code\" = $1 RETURNING \"client_id\", \"redirect_uri\", \"scopes\", \"code_challenge\", \"nonce\", \"user_id\", \"sign_in_method\", \"strength\", \"auth_time\", \"expires_at\", \"resource\"";

/// The person's browser session the consent page came with: `$1` the
/// session, `$2` the person, `$3` the time now. When it started and how.
pub(crate) const CONSENTING: &str = "SELECT \"started_at\", \"sign_in_method\", \"strength\" FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"principal_id\" = $2 AND \"csrf_verifier\" IS NOT NULL AND \"ends_at\" > $3";

/// Keeps an access token: `$1` to `$9` its `id`, person, verifier, when
/// it starts and ends, how the person's session started, its
/// scope-tokens and its client.
pub(crate) const ISSUE: &str = "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\", \"sign_in_method\", \"strength\", \"scopes\", \"client_id\", \"resource\") VALUES ($1, $2, $3, NULL, $4, $5, $6, $7, $8, $9, $10)";

/// Keeps a refresh token: `$1` to `$11` its `id`, the approval it
/// continues, its client, person, verifier and scope-tokens, how the
/// person's session started, the access token issued with it, and when it
/// starts and ends.
pub(crate) const PUT_REFRESH: &str = "INSERT INTO \"jadpo_oauth_refresh_tokens\" (\"id\", \"grant_id\", \"client_id\", \"principal_id\", \"verifier\", \"scopes\", \"sign_in_method\", \"strength\", \"access_id\", \"started_at\", \"ends_at\", \"resource\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)";

/// Uses a refresh token once, by `$1` its verifier, for `$2` its own
/// client, at `$3` the time now, when it is neither used nor ended: the
/// approval it continues, its person, scope-tokens and how their session
/// started.
pub(crate) const USE_REFRESH: &str = "UPDATE \"jadpo_oauth_refresh_tokens\" SET \"replaced_at\" = $3 WHERE \"verifier\" = $1 AND \"client_id\" = $2 AND \"replaced_at\" IS NULL AND \"ends_at\" > $3 RETURNING \"grant_id\", \"principal_id\", \"scopes\", \"sign_in_method\", \"strength\", \"resource\"";

/// A refresh token used already, by `$1` its verifier: the approval it
/// continued.
pub(crate) const REPLACED_REFRESH: &str = "SELECT \"grant_id\" FROM \"jadpo_oauth_refresh_tokens\" WHERE \"verifier\" = $1 AND \"replaced_at\" IS NOT NULL";

/// A refresh token, used or not, by `$1` its verifier: the approval it
/// continues and its client.
pub(crate) const REFRESH_OF: &str = "SELECT \"grant_id\", \"client_id\" FROM \"jadpo_oauth_refresh_tokens\" WHERE \"verifier\" = $1";

/// Ends every access token issued with a refresh token of the approval
/// `$1`.
pub(crate) const END_GRANT_TOKENS: &str = "DELETE FROM \"jadpo_sessions\" WHERE \"id\" IN (SELECT \"access_id\" FROM \"jadpo_oauth_refresh_tokens\" WHERE \"grant_id\" = $1)";

/// Ends every refresh token of the approval `$1`.
pub(crate) const END_GRANT: &str =
    "DELETE FROM \"jadpo_oauth_refresh_tokens\" WHERE \"grant_id\" = $1";

/// Drops the refresh tokens that ended before `$1`, used or not.
pub(crate) const SWEEP_REFRESH: &str =
    "DELETE FROM \"jadpo_oauth_refresh_tokens\" WHERE \"ends_at\" <= $1";

/// The client an access token was given to, by `$1` its verifier.
pub(crate) const ACCESS_OF: &str = "SELECT \"client_id\" FROM \"jadpo_sessions\" WHERE \"verifier\" = $1 AND \"client_id\" IS NOT NULL";

/// Ends an access token, by `$1` its verifier, given to `$2`.
pub(crate) const REVOKE_ACCESS: &str =
    "DELETE FROM \"jadpo_sessions\" WHERE \"verifier\" = $1 AND \"client_id\" = $2";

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
        OAuthStep::Revoke => site.revoke(ctx, request).await,
        OAuthStep::Jwks => site.jwks(ctx, request_id).await,
        OAuthStep::OpenIdConfiguration | OAuthStep::ServerMetadata => site.metadata(),
        OAuthStep::Register => site.register(ctx, request).await,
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
    /// Each MCP endpoint's address, which a token may be asked for with
    /// `resource` (RFC 8707): none when the app serves no tools, which
    /// leaves registration out too.
    resources: Vec<String>,
}

impl<'a> Site<'a> {
    fn of(app: &'a App<'_>, ctx: &mut Ctx<'_>) -> Option<Site<'a>> {
        let plan = app.table.identity.as_ref()?;
        let oauth = plan.oauth.as_ref()?;
        let started = ctx.started();
        let issuer = started.auth().oauth_issuer()?.to_string();
        let resources = app
            .table
            .mcp
            .iter()
            .map(|mcp| super::mcp::resource(&issuer, mcp))
            .collect();
        Some(Site {
            plan,
            oauth,
            issuer,
            origin: started.auth().origin()?.to_string(),
            cookie: binding_cookie(plan)?,
            resources,
        })
    }

    /// The MCP endpoint `resource` names, when it names one; `Err` when
    /// it names something else.
    fn resource(&self, resource: Option<String>) -> Result<Option<String>, ()> {
        match resource {
            None => Ok(None),
            Some(given) if self.resources.contains(&given) => Ok(Some(given)),
            Some(_) => Err(()),
        }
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
        let Some(client_text) = one("client_id") else {
            return refused();
        };
        let (client_id, registered) = match self.asking(ctx, &client_text, request_id).await {
            Ok(found) => found,
            Err(refusal) => return *refusal,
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
        // A token for an MCP endpoint is asked for by its address (RFC
        // 8707), and serves nowhere else.
        let Ok(resource) = self.resource(one("resource")) else {
            return back("invalid_target");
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
                            text(resource),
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

    /// The client an authorization request names, and its redirect URIs
    /// separated by spaces: one registered, by its `Uuid`, or while the
    /// app serves tools one named by its metadata document's address. The
    /// answer to give otherwise, which sends the browser nowhere.
    async fn asking(
        &self,
        ctx: &mut Ctx<'_>,
        client_text: &str,
        request_id: &str,
    ) -> Result<([u8; 16], String), Box<Response>> {
        let refused = || Box::new(runtime_failure(AUTHORIZE_INVALID, request_id, None));
        let unavailable = || {
            Box::new(runtime_failure(
                AUTHENTICATION_UNAVAILABLE,
                request_id,
                None,
            ))
        };
        if let Some(client_id) = parse_uuid(client_text) {
            let database = ctx
                .host()
                .database(&self.plan.store)
                .ok_or_else(unavailable)?;
            let rows = database
                .query_once(REGISTERED, &[SqlValue::Uuid(client_id)])
                .await
                .map_err(|_| unavailable())?;
            return match rows.first().map(Vec::as_slice) {
                Some([_, SqlValue::Text(registered), _, _]) => Ok((client_id, registered.clone())),
                _ => Err(refused()),
            };
        }
        if !self.documents(client_text) {
            return Err(refused());
        }
        self.document(ctx, client_text, request_id).await
    }

    /// Whether `client_text` names a client by a metadata document this
    /// app reads: only while it serves tools, never one at its own origin
    /// (the draft's §3).
    fn documents(&self, client_text: &str) -> bool {
        !self.resources.is_empty()
            && client_metadata::is_address(client_text)
            && client_metadata::origin_of(client_text) != self.base().to_ascii_lowercase()
    }

    /// The client named by the metadata document at `address`: as kept
    /// while it is fresh, else read again, each read counted against the
    /// asking address as a registration is. A document that can't be
    /// read leaves what was kept; one read that no longer describes the
    /// client, or is gone, ends it and its tokens (the draft's §6.1).
    async fn document(
        &self,
        ctx: &mut Ctx<'_>,
        address: &str,
        request_id: &str,
    ) -> Result<([u8; 16], String), Box<Response>> {
        let refused = || Box::new(runtime_failure(AUTHORIZE_INVALID, request_id, None));
        let unavailable = || {
            Box::new(runtime_failure(
                AUTHENTICATION_UNAVAILABLE,
                request_id,
                None,
            ))
        };
        let now = ctx.now();
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or_else(unavailable)?;
        let rows = database
            .query_once(CLIENT_AT, &[SqlValue::Text(address.to_string())])
            .await
            .map_err(|_| unavailable())?;
        let kept = match rows.first().map(Vec::as_slice) {
            Some([SqlValue::Uuid(id), _, SqlValue::Text(uris), fresh]) => {
                if matches!(fresh, SqlValue::Timestamp(until) if *until > now.saturating_mul(1000))
                {
                    return Ok((*id, uris.clone()));
                }
                Some(*id)
            }
            _ => None,
        };
        let key = format!(
            "route POST {} address {}",
            OAuthStep::Register.path(),
            ctx.client()
                .map_or_else(|| "unknown".to_string(), super::address::counted_as)
        );
        if let Some(limited) =
            super::counted(ctx, &key, jadpo_std::oauth::REGISTER_LIMIT, request_id).await
        {
            return Err(Box::new(limited));
        }
        let Some(new_id) = ctx.new_id() else {
            return Err(unavailable());
        };
        let outbound = ctx.host().outbound().ok_or_else(refused)?;
        let read = client_metadata::fetch(outbound, address).await;
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or_else(unavailable)?;
        match read {
            Ok((described, fresh_ms)) => {
                let uris = described.redirect_uris.join(" ");
                let rows = database
                    .query_once(
                        KEEP_DOCUMENT,
                        &[
                            SqlValue::Uuid(new_id),
                            SqlValue::Text(described.name),
                            SqlValue::Text(uris.clone()),
                            micros(now),
                            SqlValue::Text(address.to_string()),
                            micros(now.saturating_add(fresh_ms)),
                        ],
                    )
                    .await
                    .map_err(|_| unavailable())?;
                match rows.first().map(Vec::as_slice) {
                    Some([SqlValue::Uuid(id)]) => Ok((*id, uris)),
                    _ => Err(unavailable()),
                }
            }
            Err(client_metadata::Refused::Invalid) => {
                if let Some(id) = kept {
                    forget(database, id, self.oauth.service.is_some())
                        .await
                        .map_err(|_| unavailable())?;
                }
                Err(refused())
            }
            Err(client_metadata::Refused::Unread) => Err(refused()),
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
        let form = form_of(request)?;
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
        let grant = match one("grant_type").as_deref() {
            Some("authorization_code") => Grant::Code,
            Some("refresh_token") => Grant::Refresh,
            // Offered only where a client may be tied to a service.
            Some(CLIENT_CREDENTIALS) if self.oauth.service.is_some() => Grant::Service,
            Some(_) => return Err(TokenRefusal::UnsupportedGrant),
            None => return Err(TokenRefusal::Request("`grant_type` is required.")),
        };
        let client = self.client(ctx, request, &form).await?;
        match grant {
            Grant::Code => self.code(ctx, &form, &client).await,
            Grant::Refresh => self.refresh(ctx, &form, client.id).await,
            Grant::Service => self.client_credentials(ctx, &form, &client).await,
        }
    }

    /// The client a token or revocation request comes from: by Basic (RFC
    /// 6749 §2.3.1), else in the form; a confidential client with its
    /// secret, a public one with none.
    async fn client(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
        form: &Form,
    ) -> Result<Client, TokenRefusal> {
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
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
        let client_text = client_text.ok_or(TokenRefusal::Client(used_basic))?;
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        // By its `Uuid`, or by the address of the metadata document it is
        // named by, as its authorization request was: a public client,
        // never read again here.
        let (client_id, named, rows) = match parse_uuid(&client_text) {
            Some(client_id) => (
                client_id,
                format_uuid(&client_id),
                database
                    .query_once(REGISTERED, &[SqlValue::Uuid(client_id)])
                    .await
                    .map_err(|_| TokenRefusal::Unavailable)?,
            ),
            None if self.documents(&client_text) => {
                let rows = database
                    .query_once(CLIENT_AT, &[SqlValue::Text(client_text.clone())])
                    .await
                    .map_err(|_| TokenRefusal::Unavailable)?;
                let Some([SqlValue::Uuid(client_id), name, uris, _]) =
                    rows.first().map(Vec::as_slice)
                else {
                    return Err(TokenRefusal::Client(used_basic));
                };
                let row = vec![
                    name.clone(),
                    uris.clone(),
                    SqlValue::Null(SqlType::Text),
                    SqlValue::Null(SqlType::Uuid),
                ];
                (*client_id, client_text, vec![row])
            }
            None => return Err(TokenRefusal::Client(used_basic)),
        };
        let Some([_, _, kept_secret, service]) = rows.first().map(Vec::as_slice) else {
            return Err(TokenRefusal::Client(used_basic));
        };
        let confidential = match (kept_secret, secret.as_deref()) {
            (SqlValue::Text(kept), Some(given))
                if constant_eq(verifier(given).as_bytes(), kept.as_bytes()) =>
            {
                true
            }
            (SqlValue::Null(_), None) => false,
            _ => return Err(TokenRefusal::Client(used_basic)),
        };
        Ok(Client {
            id: client_id,
            named,
            confidential,
            service: match service {
                SqlValue::Uuid(service) => Some(*service),
                _ => None,
            },
        })
    }

    /// The `client_credentials` grant (RFC 6749 §4.4; area 8, "Client
    /// credentials"): a confidential client tied to a service gets an
    /// access token that acts as that service for an hour, narrowed to
    /// the declared scopes `scope` asks for, and no refresh token (§4.4.3).
    /// A public client, or one tied to no service, or to one gone or not
    /// active, is refused with `unauthorized_client`.
    async fn client_credentials(
        &self,
        ctx: &mut Ctx<'_>,
        form: &Form,
        client: &Client,
    ) -> Result<Response, TokenRefusal> {
        let plan = self
            .oauth
            .service
            .as_ref()
            .ok_or(TokenRefusal::UnsupportedGrant)?;
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
        let service = match (client.confidential, client.service) {
            (true, Some(service)) => service,
            _ => return Err(TokenRefusal::Unauthorized),
        };
        // The tools' endpoint takes tokens people approved, never these.
        if one("resource").is_some() {
            return Err(TokenRefusal::Target);
        }
        // Each a declared scope, once; `openid` names a person, and there
        // is none (RFC 6749 §3.3: no default is assumed).
        let asked = one("scope")
            .as_deref()
            .and_then(|scope| self.requested(scope))
            .filter(|asked| asked.iter().all(|token| token != OPENID))
            .ok_or(TokenRefusal::Scope)?;
        let now = ctx.now();
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        let rows = database
            .query_once(&plan.check, &[SqlValue::Uuid(service), micros(now)])
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        match rows.first().map(Vec::as_slice) {
            Some([SqlValue::Uuid(_), SqlValue::Bool(true)]) => {}
            _ => return Err(TokenRefusal::Unauthorized),
        }
        let (Some(token), Some(id)) = (new_token(ctx), ctx.new_id()) else {
            return Err(TokenRefusal::Server);
        };
        let access = format!("{ACCESS_TOKEN_PREFIX}{token}");
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        database
            .query_once(
                PUT_SERVICE_TOKEN,
                &[
                    SqlValue::Uuid(id),
                    SqlValue::Uuid(service),
                    SqlValue::Uuid(client.id),
                    SqlValue::Text(verifier(&access)),
                    SqlValue::Text(asked.join(" ")),
                    micros(now),
                    micros(now.saturating_add(ACCESS_TOKEN_MS)),
                ],
            )
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        // Those ended drop on their own, so two requests sweeping at once
        // never refuse a token.
        let _ = database
            .query_once(SWEEP_SERVICE_TOKENS, &[micros(now)])
            .await;
        let mut body = String::from("{\"access_token\":");
        jadpo_value::json::write_string(&access, &mut body);
        body.push_str(",\"token_type\":\"Bearer\",\"expires_in\":");
        body.push_str(&(ACCESS_TOKEN_MS / 1000).to_string());
        body.push_str(",\"scope\":");
        jadpo_value::json::write_string(&asked.join(" "), &mut body);
        body.push('}');
        Ok(token_response(body))
    }

    /// The `authorization_code` grant: the code taken once, then checked
    /// against its client, redirect URI, expiry and PKCE verifier.
    async fn code(
        &self,
        ctx: &mut Ctx<'_>,
        form: &Form,
        client: &Client,
    ) -> Result<Response, TokenRefusal> {
        let client_id = client.id;
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
        let code = one("code").ok_or(TokenRefusal::Request("`code` is required."))?;
        let code_verifier =
            one("code_verifier").ok_or(TokenRefusal::Request("`code_verifier` is required."))?;
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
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
                resource,
            ],
        ) = rows.first().map(Vec::as_slice)
        else {
            return Err(TokenRefusal::Grant);
        };
        let resource = kept_resource(resource);
        // The token is for the endpoint the request named, if any; a
        // token request naming another is refused (RFC 8707 §2.2).
        if one("resource").is_some_and(|given| Some(&given) != resource.as_ref()) {
            return Err(TokenRefusal::Target);
        }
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
        let Some(grant) = ctx.new_id() else {
            return Err(TokenRefusal::Server);
        };
        let issuing = Issuing {
            grant,
            client: client_id,
            user: *user,
            method: method.clone(),
            strength: strength.clone(),
            granted: asked.clone(),
            resource,
        };
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        let mut transaction = database
            .begin()
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        let issued = issuing.issue(ctx, transaction.as_mut(), &asked).await;
        let (access, refresh) = finish(ctx, &self.plan.store, transaction, issued).await?;
        let mut body = token_body(&access, &refresh, &asked);
        if asked.iter().any(|token| token == OPENID) {
            let (kid, key) = self.key(ctx).await.map_err(|_| TokenRefusal::Server)?;
            let mut claims = String::from("{\"iss\":");
            jadpo_value::json::write_string(&self.issuer, &mut claims);
            claims.push_str(",\"sub\":");
            jadpo_value::json::write_string(&format_uuid(user), &mut claims);
            claims.push_str(",\"aud\":");
            jadpo_value::json::write_string(&client.named, &mut claims);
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
        Ok(token_response(body))
    }

    /// The `refresh_token` grant (RFC 6749 §6): the token used once, for
    /// its own client, replaced by the next with the same approval; the
    /// access token with the scopes approved, or those of them `scope`
    /// asks for. A token used already is a stolen one's or a replayed
    /// one's, so every token of its approval ends (RFC 9700 §4.14.2).
    async fn refresh(
        &self,
        ctx: &mut Ctx<'_>,
        form: &Form,
        client_id: [u8; 16],
    ) -> Result<Response, TokenRefusal> {
        let one = |name: &str| form.get(name).and_then(|values| values.first()).cloned();
        let token =
            one("refresh_token").ok_or(TokenRefusal::Request("`refresh_token` is required."))?;
        let kept = verifier(&token);
        let now = ctx.now();
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        let mut transaction = database
            .begin()
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        let used = transaction
            .query(
                USE_REFRESH,
                &[
                    SqlValue::Text(kept.clone()),
                    SqlValue::Uuid(client_id),
                    micros(now),
                ],
            )
            .await;
        let row = match used {
            Ok(rows) => rows.into_iter().next(),
            Err(_) => {
                let _ = transaction.rollback().await;
                return Err(TokenRefusal::Unavailable);
            }
        };
        let Some(
            [
                SqlValue::Uuid(grant),
                SqlValue::Uuid(user),
                SqlValue::Text(scopes),
                method,
                strength,
                resource,
            ],
        ) = row.as_deref()
        else {
            let _ = transaction.rollback().await;
            self.replayed(ctx, &kept).await?;
            return Err(TokenRefusal::Grant);
        };
        // A refresh gives the next token for the same endpoint.
        let resource = kept_resource(resource);
        if one("resource").is_some_and(|given| Some(&given) != resource.as_ref()) {
            let _ = transaction.rollback().await;
            return Err(TokenRefusal::Target);
        }
        let granted = super::identity::scope_tokens(scopes);
        // Fewer scopes may be asked for, never another (RFC 6749 §6).
        let asked = match one("scope") {
            None => granted.clone(),
            Some(scope) => {
                let asked: Vec<String> = super::identity::scope_tokens(&scope);
                if asked.is_empty() || asked.iter().any(|token| !granted.contains(token)) {
                    let _ = transaction.rollback().await;
                    return Err(TokenRefusal::Scope);
                }
                granted
                    .iter()
                    .filter(|token| asked.contains(token))
                    .cloned()
                    .collect()
            }
        };
        let issuing = Issuing {
            grant: *grant,
            client: client_id,
            user: *user,
            method: method.clone(),
            strength: strength.clone(),
            granted,
            resource,
        };
        let issued = issuing.issue(ctx, transaction.as_mut(), &asked).await;
        let (access, refresh) = finish(ctx, &self.plan.store, transaction, issued).await?;
        let mut body = token_body(&access, &refresh, &asked);
        body.push('}');
        Ok(token_response(body))
    }

    /// Ends every token of the approval a refresh token that was used
    /// already continued, when `kept` is one's verifier.
    async fn replayed(&self, ctx: &mut Ctx<'_>, kept: &str) -> Result<(), TokenRefusal> {
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        let rows = database
            .query_once(REPLACED_REFRESH, &[SqlValue::Text(kept.to_string())])
            .await
            .map_err(|_| TokenRefusal::Unavailable)?;
        if let Some([SqlValue::Uuid(grant)]) = rows.first().map(Vec::as_slice) {
            end_grant(database, *grant).await?;
        }
        Ok(())
    }

    /// `POST /oauth/revoke` (RFC 7009): the client's own access token
    /// ended, or its refresh token with every token of that approval. A
    /// token that isn't one, or has ended, is answered as revoked; one
    /// given to another client is refused.
    async fn revoke(&self, ctx: &mut Ctx<'_>, request: &Request) -> Response {
        match self.revoking(ctx, request).await {
            Ok(()) => Response {
                status: 200,
                headers: vec![("cache-control".to_string(), "no-store".to_string())],
                ..Response::default()
            },
            Err(refusal) => refusal.response(),
        }
    }

    async fn revoking(&self, ctx: &mut Ctx<'_>, request: &Request) -> Result<(), TokenRefusal> {
        let form = form_of(request)?;
        let client_id = self.client(ctx, request, &form).await?.id;
        let token = form
            .get("token")
            .and_then(|values| values.first())
            .cloned()
            .ok_or(TokenRefusal::Request("`token` is required."))?;
        // `token_type_hint` is ignored: the prefix says which kind it is.
        // An access token may carry its signed part.
        let database = ctx
            .host()
            .database(&self.plan.store)
            .ok_or(TokenRefusal::Unavailable)?;
        let another = || Err(TokenRefusal::OtherClient);
        if token.starts_with(ACCESS_TOKEN_PREFIX) || token.starts_with(MCP_TOKEN_PREFIX) {
            let whole = token.split('.').next().unwrap_or_default();
            let kept = SqlValue::Text(verifier(whole));
            let rows = database
                .query_once(ACCESS_OF, std::slice::from_ref(&kept))
                .await
                .map_err(|_| TokenRefusal::Unavailable)?;
            // A `client_credentials` token is kept apart, beside its
            // service.
            let (rows, revoking) = if rows.is_empty() && self.oauth.service.is_some() {
                (
                    database
                        .query_once(SERVICE_ACCESS_OF, std::slice::from_ref(&kept))
                        .await
                        .map_err(|_| TokenRefusal::Unavailable)?,
                    REVOKE_SERVICE_ACCESS,
                )
            } else {
                (rows, REVOKE_ACCESS)
            };
            match rows.first().map(Vec::as_slice) {
                None => Ok(()),
                Some([SqlValue::Uuid(given_to)]) if *given_to == client_id => {
                    database
                        .query_once(revoking, &[kept, SqlValue::Uuid(client_id)])
                        .await
                        .map_err(|_| TokenRefusal::Unavailable)?;
                    Ok(())
                }
                Some(_) => another(),
            }
        } else if token.starts_with(REFRESH_TOKEN_PREFIX) {
            let rows = database
                .query_once(REFRESH_OF, &[SqlValue::Text(verifier(&token))])
                .await
                .map_err(|_| TokenRefusal::Unavailable)?;
            match rows.first().map(Vec::as_slice) {
                None => Ok(()),
                Some([SqlValue::Uuid(grant), SqlValue::Uuid(given_to)])
                    if *given_to == client_id =>
                {
                    end_grant(database, *grant).await
                }
                Some(_) => another(),
            }
        } else {
            Ok(())
        }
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

    /// `POST /oauth/register` (RFC 7591), served while the app serves
    /// tools (area 8, "Clients that register themselves"): a public
    /// client, with no secret, since one a client gave itself would prove
    /// nothing. Its redirect URIs are held to what `OAuthClient.register`
    /// allows; it is named by `client_name`, else its first redirect
    /// URI's host.
    async fn register(&self, ctx: &mut Ctx<'_>, request: &Request) -> Response {
        if self.resources.is_empty() {
            return registration_refused("invalid_client_metadata", "Registration isn't served.");
        }
        let metadata = match registration(request) {
            Ok(metadata) => metadata,
            Err((error, why)) => return registration_refused(error, why),
        };
        let Some(id) = ctx.new_id() else {
            return TokenRefusal::Server.response();
        };
        let now = ctx.now();
        let params = [
            SqlValue::Uuid(id),
            SqlValue::Text(metadata.name.clone()),
            SqlValue::Text(metadata.redirect_uris.join(" ")),
            SqlValue::Null(SqlType::Text),
            micros(now),
        ];
        let Some(database) = ctx.host().database(&self.plan.store) else {
            return TokenRefusal::Unavailable.response();
        };
        if database.query_once(REGISTER, &params).await.is_err() {
            return TokenRefusal::Unavailable.response();
        }
        let body = serde_json::json!({
            "client_id": format_uuid(&id),
            "client_id_issued_at": now / 1000,
            "client_name": metadata.name,
            "redirect_uris": metadata.redirect_uris,
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        });
        Response {
            status: OAuthStep::Register.code(),
            headers: vec![
                ("content-type".to_string(), "application/json".to_string()),
                ("cache-control".to_string(), "no-store".to_string()),
            ],
            body: body.to_string().into_bytes(),
            ..Response::default()
        }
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
            ("revocation_endpoint", OAuthStep::Revoke),
            ("jwks_uri", OAuthStep::Jwks),
        ] {
            put(name, format!("{base}{}", step.path()).into());
        }
        // A client registers itself while the app serves tools (area 8,
        // "Clients that register themselves").
        if !self.resources.is_empty() {
            put(
                "registration_endpoint",
                format!("{base}{}", OAuthStep::Register.path()).into(),
            );
            // Or names itself by a metadata document, which MCP's
            // 2026-07-28 revision prefers (area 8, "Clients named by a
            // metadata document").
            put("client_id_metadata_document_supported", true.into());
        }
        let mut scopes = vec![OPENID];
        scopes.extend(self.oauth.scopes.iter().map(|scope| scope.token.as_str()));
        put("scopes_supported", words(&scopes));
        put("response_types_supported", words(&["code"]));
        put("response_modes_supported", words(&["query"]));
        // `client_credentials` where a client may be tied to a service
        // (area 8, "Client credentials").
        let mut grants = vec!["authorization_code", "refresh_token"];
        if self.oauth.service.is_some() {
            grants.push(CLIENT_CREDENTIALS);
        }
        put("grant_types_supported", words(&grants));
        put("code_challenge_methods_supported", words(&["S256"]));
        let methods = ["none", "client_secret_basic", "client_secret_post"];
        put("token_endpoint_auth_methods_supported", words(&methods));
        put(
            "revocation_endpoint_auth_methods_supported",
            words(&methods),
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

/// What a client registering itself is kept with.
struct Registration {
    name: String,
    redirect_uris: Vec<String>,
}

/// A registration request's metadata (RFC 7591 §2), or the error and why:
/// its redirect URIs, each allowed and kept once; its name; and nothing
/// a public client of the code grant can't be. Other metadata is ignored.
fn registration(request: &Request) -> Result<Registration, (&'static str, &'static str)> {
    let invalid = |why| ("invalid_client_metadata", why);
    if request.body.len() > TOKEN_BODY_BYTES {
        return Err(invalid("The request is too large."));
    }
    let Ok(serde_json::Value::Object(metadata)) =
        serde_json::from_slice::<serde_json::Value>(&request.body)
    else {
        return Err(invalid("The metadata must be a JSON object."));
    };
    let words = |name: &str, allowed: &[&str]| -> Result<(), (&'static str, &'static str)> {
        match metadata.get(name) {
            None => Ok(()),
            Some(serde_json::Value::Array(given))
                if given
                    .iter()
                    .all(|word| word.as_str().is_some_and(|word| allowed.contains(&word))) =>
            {
                Ok(())
            }
            Some(_) => Err(invalid(
                "Only the authorization_code and refresh_token grants and the code response type are taken.",
            )),
        }
    };
    words("grant_types", &["authorization_code", "refresh_token"])?;
    words("response_types", &["code"])?;
    match metadata.get("token_endpoint_auth_method") {
        None => {}
        Some(serde_json::Value::String(method)) if method == "none" => {}
        Some(_) => {
            return Err(invalid(
                "A client registering itself is public: its token_endpoint_auth_method is none.",
            ));
        }
    }
    let bad_uri = (
        "invalid_redirect_uri",
        "Each redirect URI must be https, or http on a loopback address, with no fragment.",
    );
    let Some(serde_json::Value::Array(given)) = metadata.get("redirect_uris") else {
        return Err(bad_uri);
    };
    let mut redirect_uris: Vec<String> = Vec::new();
    for uri in given {
        let Some(uri) = uri.as_str() else {
            return Err(bad_uri);
        };
        if uri.len() > LONGEST_VALUE || !jadpo_std::oauth::redirect_allowed(uri) {
            return Err(bad_uri);
        }
        if !redirect_uris.iter().any(|held| held == uri) {
            redirect_uris.push(uri.to_string());
        }
    }
    let Some(first) = redirect_uris.first() else {
        return Err(bad_uri);
    };
    let name = match metadata.get("client_name") {
        None => host_of(first),
        Some(serde_json::Value::String(name)) => name.trim().to_string(),
        Some(_) => return Err(invalid("client_name must be text.")),
    };
    if name.is_empty() || name.chars().any(char::is_control) || name.chars().count() > 200 {
        return Err(invalid(
            "client_name must be 1 to 200 characters, with no control characters.",
        ));
    }
    Ok(Registration {
        name,
        redirect_uris,
    })
}

/// A redirect URI's host, which names a client that gave no name.
fn host_of(uri: &str) -> String {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default().to_string(),
        None => authority.split(':').next().unwrap_or_default().to_string(),
    }
}

/// A registration refused, as RFC 7591 §3.2.2 says it.
fn registration_refused(error: &str, why: &str) -> Response {
    let body = serde_json::json!({ "error": error, "error_description": why });
    Response {
        status: 400,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        body: body.to_string().into_bytes(),
        ..Response::default()
    }
}

/// A token or revocation request's form.
type Form = BTreeMap<String, Vec<String>>;

/// The grant a token request asks with.
#[derive(Clone, Copy)]
enum Grant {
    Code,
    Refresh,
    /// `client_credentials`, as the service a client is tied to.
    Service,
}

/// A client that proved itself at the token or revocation endpoint.
struct Client {
    id: [u8; 16],
    /// Its `client_id` as OAuth names it: its `Uuid`, or the address of
    /// the metadata document it is named by. What an ID token's `aud` is.
    named: String,
    /// It proved itself with its secret.
    confidential: bool,
    /// The service its `client_credentials` tokens act as, when it is
    /// tied to one.
    service: Option<[u8; 16]>,
}

/// A token or revocation request's form-encoded body, each parameter at
/// most once.
fn form_of(request: &Request) -> Result<Form, TokenRefusal> {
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
    Ok(form)
}

/// What an access token and the refresh token beside it are issued for.
struct Issuing {
    /// The approval they continue: one for each code exchanged, shared by
    /// every refresh token rotated from it.
    grant: [u8; 16],
    client: [u8; 16],
    user: [u8; 16],
    method: SqlValue,
    strength: SqlValue,
    /// Every scope-token the person approved, `openid` among them when
    /// asked for: what each refresh token keeps.
    granted: Vec<String>,
    /// The MCP endpoint the tokens are for, when they were asked for one
    /// (area 7, "Actions as tools for agents"): its access token is then
    /// `jadpo_mcp_`, which only the endpoint accepts.
    resource: Option<String>,
}

impl Issuing {
    /// Keeps, in `transaction`, an access token for `asked`, which policy
    /// narrows to all but `openid`, and a refresh token for the whole
    /// approval.
    async fn issue(
        &self,
        ctx: &mut Ctx<'_>,
        transaction: &mut dyn crate::Transaction,
        asked: &[String],
    ) -> Result<(String, String), TokenRefusal> {
        let (Some(access), Some(refresh), Some(access_id), Some(refresh_id)) =
            (new_token(ctx), new_token(ctx), ctx.new_id(), ctx.new_id())
        else {
            return Err(TokenRefusal::Server);
        };
        let access = match self.resource {
            Some(_) => format!("{MCP_TOKEN_PREFIX}{access}"),
            None => format!("{ACCESS_TOKEN_PREFIX}{access}"),
        };
        let resource = self
            .resource
            .clone()
            .map_or(SqlValue::Null(SqlType::Text), SqlValue::Text);
        let refresh = format!("{REFRESH_TOKEN_PREFIX}{refresh}");
        let now = ctx.now();
        let narrowed: Vec<&str> = asked
            .iter()
            .map(String::as_str)
            .filter(|token| *token != OPENID)
            .collect();
        let steps: [(&str, Vec<SqlValue>); 2] = [
            (
                ISSUE,
                vec![
                    SqlValue::Uuid(access_id),
                    SqlValue::Uuid(self.user),
                    SqlValue::Text(verifier(&access)),
                    micros(now),
                    micros(now.saturating_add(ACCESS_TOKEN_MS)),
                    self.method.clone(),
                    self.strength.clone(),
                    SqlValue::Text(narrowed.join(" ")),
                    SqlValue::Uuid(self.client),
                    resource.clone(),
                ],
            ),
            (
                PUT_REFRESH,
                vec![
                    SqlValue::Uuid(refresh_id),
                    SqlValue::Uuid(self.grant),
                    SqlValue::Uuid(self.client),
                    SqlValue::Uuid(self.user),
                    SqlValue::Text(verifier(&refresh)),
                    SqlValue::Text(self.granted.join(" ")),
                    self.method.clone(),
                    self.strength.clone(),
                    SqlValue::Uuid(access_id),
                    micros(now),
                    micros(now.saturating_add(REFRESH_TOKEN_MS)),
                    resource,
                ],
            ),
        ];
        for (statement, params) in &steps {
            transaction
                .execute(statement, params)
                .await
                .map_err(|_| TokenRefusal::Unavailable)?;
        }
        Ok((access, refresh))
    }
}

/// Commits `transaction` when `issued` holds, else rolls it back; then
/// drops the refresh tokens that have ended, on its own, so two requests
/// sweeping at once never refuse a token.
async fn finish(
    ctx: &mut Ctx<'_>,
    store: &str,
    transaction: Box<dyn crate::Transaction>,
    issued: Result<(String, String), TokenRefusal>,
) -> Result<(String, String), TokenRefusal> {
    match issued {
        Ok(tokens) => {
            transaction
                .commit()
                .await
                .map_err(|_| TokenRefusal::Unavailable)?;
            let now = ctx.now();
            if let Some(database) = ctx.host().database(store) {
                let _ = database.query_once(SWEEP_REFRESH, &[micros(now)]).await;
            }
            Ok(tokens)
        }
        Err(refusal) => {
            let _ = transaction.rollback().await;
            Err(refusal)
        }
    }
}

/// Ends every refresh token of the approval `grant`, and every access
/// token issued with one.
async fn end_grant(database: &dyn crate::Database, grant: [u8; 16]) -> Result<(), TokenRefusal> {
    let mut transaction = database
        .begin()
        .await
        .map_err(|_| TokenRefusal::Unavailable)?;
    for statement in [END_GRANT_TOKENS, END_GRANT] {
        if transaction
            .execute(statement, &[SqlValue::Uuid(grant)])
            .await
            .is_err()
        {
            let _ = transaction.rollback().await;
            return Err(TokenRefusal::Unavailable);
        }
    }
    transaction
        .commit()
        .await
        .map_err(|_| TokenRefusal::Unavailable)
}

/// Ends the client `id` as `OAuthClient.revoke` does: its tokens, its
/// requests under way and its row, and with `service` the tokens it holds
/// as a service.
async fn forget(database: &dyn crate::Database, id: [u8; 16], service: bool) -> Result<(), ()> {
    let mut transaction = database.begin().await.map_err(|_| ())?;
    let statements = service.then_some(REVOKE_SERVICE_TOKENS).into_iter().chain([
        REVOKE_TOKENS,
        REVOKE_REFRESH,
        REVOKE_REQUESTS,
        REVOKE,
    ]);
    for statement in statements {
        if transaction
            .execute(statement, &[SqlValue::Uuid(id)])
            .await
            .is_err()
        {
            let _ = transaction.rollback().await;
            return Err(());
        }
    }
    transaction.commit().await.map_err(|_| ())
}

/// The endpoint a request or refresh token's row keeps.
fn kept_resource(value: &SqlValue) -> Option<String> {
    match value {
        SqlValue::Text(resource) => Some(resource.clone()),
        _ => None,
    }
}

/// A token response's members up to the ID token, left open for it.
fn token_body(access: &str, refresh: &str, asked: &[String]) -> String {
    let mut body = String::from("{\"access_token\":");
    jadpo_value::json::write_string(access, &mut body);
    body.push_str(",\"token_type\":\"Bearer\",\"expires_in\":");
    body.push_str(&(ACCESS_TOKEN_MS / 1000).to_string());
    body.push_str(",\"refresh_token\":");
    jadpo_value::json::write_string(refresh, &mut body);
    body.push_str(",\"scope\":");
    jadpo_value::json::write_string(&asked.join(" "), &mut body);
    body
}

/// A token response, never kept (RFC 6749 §5.1).
fn token_response(body: String) -> Response {
    Response {
        status: 200,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
            ("pragma".to_string(), "no-cache".to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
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
    /// or another redirect URI's, or the verifier not its challenge's; or
    /// the refresh token unknown, used, ended or another client's.
    Grant,
    /// `invalid_scope`: a refresh asking for a scope its approval
    /// doesn't hold.
    Scope,
    /// `unauthorized_client`: a token revoked by a client it wasn't given
    /// to (RFC 7009 §2.1).
    OtherClient,
    /// `unauthorized_client`: the `client_credentials` grant asked for by
    /// a public client, or by one tied to no service, or to one gone or
    /// not active (RFC 6749 §5.2).
    Unauthorized,
    /// `unsupported_grant_type`: only `authorization_code` and
    /// `refresh_token` are taken, and `client_credentials` where a client
    /// may be tied to a service.
    UnsupportedGrant,
    /// `invalid_target`: a `resource` other than the one the token was
    /// asked for (RFC 8707 §2.2).
    Target,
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
                "The code or refresh token is unknown, used or expired, or doesn't match the client, the redirect URI or the verifier.",
            ),
            TokenRefusal::Scope => (
                400,
                "invalid_scope",
                "A refresh can ask only for scopes the person allowed, and client credentials only for declared scopes.",
            ),
            TokenRefusal::OtherClient => (
                400,
                "unauthorized_client",
                "That token was given to another client.",
            ),
            TokenRefusal::Unauthorized => (
                400,
                "unauthorized_client",
                "Only a confidential client tied to an active service may use the client_credentials grant.",
            ),
            TokenRefusal::UnsupportedGrant => (
                400,
                "unsupported_grant_type",
                "That grant isn't taken here.",
            ),
            TokenRefusal::Target => (
                400,
                "invalid_target",
                "That resource isn't the one the person allowed.",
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
fn provider(plan: Option<&IdentityPlan>) -> Option<(&IdentityPlan, &OAuthProviderPlan)> {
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
    let (client, redirect_uri, scopes, _) = match pending(ctx, plan, id, site).await {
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
            (
                Rc::from("redirect_host"),
                Value::text(&jadpo_std::oauth::redirect_host(&redirect_uri)),
            ),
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
        return defect(ctx, "an OAuth code made with no randomness", site);
    };
    let marked = execute(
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
    match marked {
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
    let (name, uris, confidential, service) = match args {
        [
            Value::Text(name),
            Value::List(uris),
            Value::Bool(confidential),
        ] => (name, uris, confidential, None),
        // Tied to a service, which its `client_credentials` tokens act as
        // (area 8, "Client credentials").
        [
            Value::Text(name),
            Value::List(uris),
            Value::Bool(confidential),
            service,
        ] => match crate::to_sql(service, SqlType::Uuid) {
            Ok(service) => (name, uris, confidential, Some(service)),
            Err(_) => {
                return defect(
                    ctx,
                    "`OAuthClient.register` for a service that isn't an id",
                    site,
                );
            }
        },
        _ => {
            return defect(
                ctx,
                "`OAuthClient.register` called with the wrong arguments",
                site,
            );
        }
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
    // A client tied to a service may have no redirect URI: it may use
    // only the `client_credentials` grant, which redirects nowhere. Only a
    // confidential one may be tied, since it alone proves who it is.
    if name.is_empty()
        || name.chars().any(char::is_control)
        || name.chars().count() > 200
        || (kept.is_empty() && service.is_none())
        || (service.is_some() && !*confidential)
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
    let mut params = vec![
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
    match service {
        None => {
            if let Err(error) = execute(ctx, &plan.store, REGISTER, &params).await {
                return stopped(ctx, error, site);
            }
        }
        // For a service the caller may update, as issuing it a key is.
        Some(service) => {
            params.push(service);
            let gated = plan
                .oauth
                .as_ref()
                .and_then(|oauth| oauth.service.as_ref())
                .and_then(|service| service.register.as_ref());
            let Some((statement, params)) =
                super::identity::policed(ctx, REGISTER_SERVICE, gated, params)
            else {
                return Stored::Fault(super::identity::unpoliced(ctx, site));
            };
            match execute(ctx, &plan.store, &statement, &params).await {
                Ok(0) if !ctx.unpoliced() => {
                    return Stored::Failed(ctx.fail(crate::read::not_permitted(), site));
                }
                Ok(_) => {}
                Err(error) => return stopped(ctx, error, site),
            }
        }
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
            service,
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
                (
                    Rc::from("service_id"),
                    match service {
                        SqlValue::Uuid(service) => uuid_value(service),
                        _ => Value::None,
                    },
                ),
            ],
        ));
    }
    Stored::Value(Value::list(listed))
}

/// `OAuthClient.revoke(client_id)` at site `site`: the client removed,
/// with its requests under way and every access and refresh token given
/// to it.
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
    // The tokens it holds as a service, where a client may be tied to one.
    let service = plan
        .oauth
        .as_ref()
        .is_some_and(|oauth| oauth.service.is_some())
        .then_some(REVOKE_SERVICE_TOKENS);
    let statements =
        service
            .into_iter()
            .chain([REVOKE_TOKENS, REVOKE_REFRESH, REVOKE_REQUESTS, REVOKE]);
    for statement in statements {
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
