//! OAuth grants (area 11, "Connecting", "Where grants are kept", "Who may
//! connect", "Disconnecting" and "Whether an owner is connected"; chunks
//! K12 and K12c): the five routes each connection whose credential is an
//! OAuth grant generates, which the runtime answers itself, and the
//! revocations it sends once a grant is deleted.
//!
//! A grant completes only for the caller who started it, so a consent
//! link one person starts and another follows connects no one's account
//! to the first person's owner:
//!
//! - **`POST /connections/<name>/start`** takes `{ "owner": "<id>" }` from a
//!   signed-in user who may `update` that record (the plan's
//!   [`GrantPlan::may_update`], run as the caller), and answers with the
//!   provider's consent address: `response_type=code`, the client's id, the
//!   callback as `redirect_uri`, the connection's scopes, a `state` of 32
//!   random bytes and an S256 PKCE challenge (RFC 6749 §4.1.1, RFC 7636
//!   §4.3). It keeps the start in `jadpo_grant_starts` by the `state`'s
//!   digest, for ten minutes, with the owner, the browser session or API
//!   token the caller came with, the caller's key and the PKCE verifier
//!   sealed with the grants' key, so the table holds nothing that can be
//!   exchanged. A caller who came with the browser session's cookie is
//!   also given a binding cookie (`__Host-<cookie>_grant`, `HttpOnly`,
//!   `Secure`, `SameSite=Lax` so it comes back on the provider's redirect,
//!   ten minutes) of 32 random bytes, kept only as their digest; one the
//!   browser already holds is kept, so two connections started at once
//!   both complete.
//! - **`GET /connections/<name>/callback`** needs none of the app's
//!   credentials. It takes the start once by its `state`'s digest and
//!   connection; refuses it once expired or once the session or token
//!   that started it has ended; and refuses a browser's start, with
//!   `?error=grant_other_browser`, unless the binding cookie comes back
//!   with it. A browser's start is then completed: the code exchanged at
//!   the provider's token address with the verifier, the client
//!   authenticating with HTTP Basic (RFC 6749 §2.3.1, §4.1.3), sent once;
//!   the grant kept sealed in `jadpo_grants`, one for each connection and
//!   owner; and a redirect to the connection's `return_to`, or to it with
//!   `?error=grant_declined` or `?error=grant_failed`. A provider that
//!   gives no refresh token on connecting again leaves the one it gave
//!   before. Any other start exchanges nothing yet: the provider's code
//!   and the verifier are sealed in `jadpo_grant_completions` under a
//!   completion code of 32 random bytes, kept as its digest for five
//!   minutes, and the redirect is to `return_to?completion=<code>`.
//! - **`POST /connections/<name>/complete`** takes `{ "completion":
//!   "<code>" }` from a signed-in caller, takes the completion once by the
//!   code's digest and connection, and completes it as the callback
//!   completes a browser's, answering `204`, only for the caller who
//!   started it and with the same browser session or API token; anything
//!   else is `403 grant_failed`, and stores nothing.
//! - **`POST /connections/<name>/disconnect`** takes `{ "owner": "<id>" }`
//!   as the start does, deletes the owner's grant and, where the package
//!   declares `revoke:`, moves it to `jadpo_grant_revocations` in the same
//!   transaction, then revokes it at once (RFC 7009); it answers `204`
//!   whether or not there was one. An erasure moves the grants of what it
//!   deletes the same way ([`jadpo_sql::statement::erase`]), and so does
//!   any other deletion of an owner's record, in its own statement
//!   ([`jadpo_sql::statement::with_removed_granted`]; chunk K12c).
//! - **`GET /connections/<name>/status?owner=<id>`** answers a signed-in
//!   user who may `read` that record (the plan's [`GrantPlan::may_read`])
//!   with whether the owner is connected, the scopes granted and when it
//!   last connected, read from columns that hold no token, so nothing a
//!   token gives reaches the answer; not connected is `connected: false`.
//! - **Revocations** ([`revoke_due`]) are sent by the tick until the
//!   provider takes them: the refresh token where there is one, else the
//!   access token, a revoked or unknown token being the provider's `200`
//!   either way; a refusal or no answer waits longer each time, and after
//!   [`MOST_ATTEMPTS`] the row is deleted, its tokens with it.
//!
//! A token is never logged, never put in a trace, a URL or an error, and
//! never given to code: it is held unsealed only while the runtime sends
//! it. Each sealed value is bound to its connection, its owner and its
//! column, so a value moved to another row opens for no one.

use jadpo_std::http::{
    COMPLETION, GRANT_DECLINED, GRANT_FAILED, GRANT_OTHER_BROWSER, GrantPlan, GrantStep, GrantsPlan,
};

use super::identity::{
    AUTHENTICATION_MISCONFIGURED, AUTHENTICATION_UNAVAILABLE, NOT_PERMITTED, constant_eq,
    cookie_values, new_token, verifier,
};
use super::signed::GrantSettings;
use super::{App, Request, Response, runtime_failure};
use crate::ctx::Caller;
use crate::{Ctx, Host, SqlValue};

/// How long a start lasts: ten minutes, in milliseconds, the most RFC 6749
/// §4.1.2 recommends a code live.
const START_MS: i64 = 600_000;

/// How long a completion code lasts once the callback gives it: five
/// minutes, in milliseconds.
const COMPLETION_MS: i64 = 300_000;

/// A completion that is unknown, used, expired or another caller's, or
/// whose code the provider refused or couldn't be asked about: one answer
/// for each, so it tells a caller nothing of a connection that isn't
/// theirs.
pub(crate) const COMPLETION_FAILED: (u16, &str, &str) = (
    403,
    GRANT_FAILED,
    "That connection didn't complete. Start connecting again.",
);

/// The cookie binding a start to the browser that made it, of the browser
/// session's cookie `cookie`.
pub(crate) fn binding_cookie(cookie: &str) -> String {
    format!("__Host-{cookie}_grant")
}

/// The most a token or revocation address's answer may hold, and how long
/// it may take.
pub(crate) const ANSWER_BYTES: usize = 65_536;
pub(crate) const EXCHANGE_MS: u64 = 5_000;

/// The label the grants' key is derived under: the setting's key never
/// serves two uses as itself.
pub(crate) const GRANT_KEY: &str = "jadpo grant encryption key v1";

/// How many times a revocation is sent before its row is given up, and
/// how long a claimed one is held while it is sent.
pub const MOST_ATTEMPTS: i32 = 20;
const CLAIM_MS: i64 = 300_000;

/// How many revocations one tick sends from each store.
const PER_TICK: i64 = 20;

/// Drops the starts that expired before `$1`.
pub(crate) const SWEEP_STARTS: &str =
    "DELETE FROM \"jadpo_grant_starts\" WHERE \"expires_at\" <= $1";

/// Keeps a start: `$1` its `id`, `$2` the connection, `$3` the owner, `$4`
/// the `state`'s digest, `$5` the sealed PKCE verifier, `$6` the session
/// or API token that started it, `$7` when it expires, `$8` the binding
/// cookie's digest for a start made in a browser and `$9` the key of the
/// caller who started it.
pub(crate) const PUT_START: &str = "INSERT INTO \"jadpo_grant_starts\" (\"id\", \"connection\", \"owner\", \"state\", \"verifier\", \"session\", \"expires_at\", \"binding\", \"caller\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// Takes a start once, by `$1` its `state`'s digest and `$2` its
/// connection.
pub(crate) const TAKE_START: &str = "DELETE FROM \"jadpo_grant_starts\" WHERE \"state\" = $1 AND \"connection\" = $2 RETURNING \"owner\", \"verifier\", \"session\", \"expires_at\", \"binding\", \"caller\"";

/// Drops the completions that expired before `$1`.
pub(crate) const SWEEP_COMPLETIONS: &str =
    "DELETE FROM \"jadpo_grant_completions\" WHERE \"expires_at\" <= $1";

/// Keeps a completion: `$1` its `id`, `$2` the connection, `$3` the owner,
/// `$4` the completion code's digest, `$5` the sealed PKCE verifier, `$6`
/// the provider's code sealed, `$7` the session or API token that started
/// it, `$8` the key of the caller who started it and `$9` when it expires.
pub(crate) const PUT_COMPLETION: &str = "INSERT INTO \"jadpo_grant_completions\" (\"id\", \"connection\", \"owner\", \"completion\", \"verifier\", \"code\", \"session\", \"caller\", \"expires_at\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// Takes a completion once, by `$1` its code's digest and `$2` its
/// connection.
pub(crate) const TAKE_COMPLETION: &str = "DELETE FROM \"jadpo_grant_completions\" WHERE \"completion\" = $1 AND \"connection\" = $2 RETURNING \"owner\", \"verifier\", \"code\", \"session\", \"caller\", \"expires_at\"";

/// Whether the session or API token `$1` is still going at `$2`.
pub(crate) const SESSION_LIVE: &str =
    "SELECT 1 FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"ends_at\" > $2";

/// Keeps an owner's grant, `$1` to `$8`, in place of the one it had: a
/// provider that gave no refresh token this time leaves the last one.
pub(crate) const KEEP: &str = "INSERT INTO \"jadpo_grants\" (\"id\", \"connection\", \"owner\", \"scopes\", \"access_token\", \"refresh_token\", \"expires_at\", \"connected_at\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (\"connection\", \"owner\") DO UPDATE SET \"scopes\" = EXCLUDED.\"scopes\", \"access_token\" = EXCLUDED.\"access_token\", \"refresh_token\" = COALESCE(EXCLUDED.\"refresh_token\", \"jadpo_grants\".\"refresh_token\"), \"expires_at\" = EXCLUDED.\"expires_at\", \"connected_at\" = EXCLUDED.\"connected_at\"";

/// Deletes the grant of `$1` the connection and `$2` the owner.
pub(crate) const END: &str =
    "DELETE FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2";

/// Deletes the grant of `$1` the connection and `$2` the owner and keeps it
/// to be revoked from `$3`, giving its `id`.
pub(crate) const END_REVOKING: &str = "WITH \"ended\" AS (DELETE FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2 RETURNING \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\") INSERT INTO \"jadpo_grant_revocations\" (\"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\", \"since\", \"attempts\", \"next_at\") SELECT \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\", $3, 0, $3 FROM \"ended\" RETURNING \"id\"";

/// [`END_REVOKING`] on a store that runs no write inside a `WITH` (D1;
/// chunk Q20d), in one transaction: the grant deleted, giving back what
/// its revocation keeps ...
pub(crate) const ENDED_ALONE: &str = "DELETE FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2 RETURNING \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\"";

/// ... and its revocation kept, from `$6`, giving its `id`.
pub(crate) const KEEP_REVOKING: &str = "INSERT INTO \"jadpo_grant_revocations\" (\"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\", \"since\", \"attempts\", \"next_at\") VALUES ($1, $2, $3, $4, $5, $6, 0, $6) RETURNING \"id\"";

/// [`END_REVOKING`]'s rows on D1 (chunk Q20d).
async fn end_revoking_apart(
    database: &dyn crate::Database,
    params: [SqlValue; 3],
) -> Result<Vec<crate::Row>, crate::StoreError> {
    let [name, owner, since] = params;
    let kept = crate::apart::in_one(database, move |tx| {
        Box::pin(async move {
            let mut kept = Vec::new();
            for mut row in tx.query(ENDED_ALONE, &[name, owner]).await? {
                row.push(since.clone());
                kept.extend(tx.query(KEEP_REVOKING, &row).await?);
            }
            Ok(Some(kept))
        })
    })
    .await?;
    Ok(kept.unwrap_or_default())
}

/// Claims the revocations due at `$1` until `$2`, at most `$3`, skipping
/// those another instance holds.
pub(crate) const CLAIM: &str = "WITH \"due\" AS (SELECT \"id\" FROM \"jadpo_grant_revocations\" WHERE \"next_at\" <= $1 ORDER BY \"next_at\", \"id\" LIMIT $3 FOR UPDATE SKIP LOCKED) UPDATE \"jadpo_grant_revocations\" SET \"next_at\" = $2 WHERE \"id\" IN (SELECT \"id\" FROM \"due\") RETURNING \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\", \"attempts\"";

/// Claims one revocation, `$1`, until `$2`: a disconnection's, sent at once.
pub(crate) const CLAIM_ONE: &str = "UPDATE \"jadpo_grant_revocations\" SET \"next_at\" = $2 WHERE \"id\" = $1 RETURNING \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\", \"attempts\"";

/// A revocation the provider took, `$1`, deleted with its tokens.
pub(crate) const REVOKED: &str = "DELETE FROM \"jadpo_grant_revocations\" WHERE \"id\" = $1";

/// The grant of `$1` the connection and `$2` the owner, as its status
/// gives it: the scopes granted and when it connected, never a token
/// column (chunk K12c).
pub(crate) const STATUS: &str = "SELECT \"scopes\", \"connected_at\" FROM \"jadpo_grants\" WHERE \"connection\" = $1 AND \"owner\" = $2";

/// A revocation, `$1`, sent `$2` times, sent again at `$3`.
pub(crate) const RETRY: &str =
    "UPDATE \"jadpo_grant_revocations\" SET \"attempts\" = $2, \"next_at\" = $3 WHERE \"id\" = $1";

/// A grant connection's route `step`, of the connection at `at`, answered
/// for `caller`, who came with the browser session's cookie when
/// `browser`.
pub(crate) async fn answer(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (at, step): (u32, GrantStep),
    (caller, browser): (Option<&Caller>, bool),
) -> Response {
    let mut response = match Site::of(app, ctx, at) {
        Some(site) => match step {
            GrantStep::Start => site.start(ctx, request, caller, browser).await,
            GrantStep::Callback => Ok(site.callback(ctx, request).await),
            GrantStep::Complete => site.complete(ctx, request, caller).await,
            GrantStep::Disconnect => site.disconnect(ctx, request, caller).await,
            GrantStep::Status => site.status(ctx, request, caller).await,
        },
        None => Err(AUTHENTICATION_MISCONFIGURED),
    }
    .unwrap_or_else(|failure| runtime_failure(failure, request_id, None));
    response
        .headers
        .push(("cache-control".to_string(), "no-store".to_string()));
    response
}

/// What answering a connection's routes reads, as the program started.
struct Site<'a> {
    grants: &'a GrantsPlan,
    connection: &'a GrantPlan,
    client: GrantSettings,
    origin: String,
    /// The store sessions and API tokens are kept in.
    sessions: &'a str,
    /// The binding cookie's name, when the app has a browser session.
    binding: Option<String>,
}

impl<'a> Site<'a> {
    fn of(app: &'a App<'_>, ctx: &Ctx<'_>, at: u32) -> Option<Site<'a>> {
        let identity = app.table.identity.as_ref()?;
        let grants = identity.grants.as_ref()?;
        let connection = grants.connections.get(at as usize)?;
        let started = ctx.started();
        Some(Site {
            grants,
            connection,
            client: started.auth().grant(at)?.clone(),
            origin: started.auth().origin()?.to_string(),
            sessions: identity.store.as_str(),
            binding: identity.cookie.as_deref().map(binding_cookie),
        })
    }

    /// The address the provider sends the person back to.
    fn redirect_uri(&self) -> String {
        format!(
            "{}/{}/{}/callback",
            self.origin,
            jadpo_std::http::GRANTS_PATH,
            self.connection.name
        )
    }

    /// The keys every token is sealed with; `None` when the setting has no
    /// value in this run.
    fn ring(&self, ctx: &Ctx<'_>) -> Option<jadpo_value::crypto::KeyRing> {
        ring(ctx.started().as_ref(), self.grants)
    }

    async fn start(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
        caller: Option<&Caller>,
        browser: bool,
    ) -> Result<Response, (u16, &'static str, &'static str)> {
        let owner = owner(request)?;
        self.permitted(ctx, caller, owner, self.connection.may_update.as_ref())
            .await?;
        let Some(caller) = caller else {
            return Err(NOT_PERMITTED);
        };
        let ring = self.ring(ctx).ok_or(AUTHENTICATION_MISCONFIGURED)?;
        let now = ctx.now();
        // A start made in a browser is bound to it by a cookie of 32
        // random bytes; one it already holds is kept, so a second start
        // doesn't strand the first.
        let binding = match (browser, &self.binding) {
            (true, Some(name)) => match cookie_values(request, name).as_slice() {
                [held] if is_token(held) => Some((name, held.to_string())),
                _ => Some((name, new_token(ctx).ok_or(AUTHENTICATION_MISCONFIGURED)?)),
            },
            _ => None,
        };
        // A `state` and a PKCE verifier of 32 random bytes each, which no
        // recording keeps (RFC 7636 §4.1, §7.1).
        let (Some(state), Some(id)) = (new_token(ctx), ctx.new_id()) else {
            return Err(AUTHENTICATION_MISCONFIGURED);
        };
        let mut bytes = [0u8; 32];
        if !ctx.secret_random_bytes(&mut bytes) {
            return Err(AUTHENTICATION_MISCONFIGURED);
        }
        let pkce = jadpo_value::encoding::to_base64url(&bytes);
        let challenge =
            jadpo_value::encoding::to_base64url(&jadpo_value::hash::sha256(pkce.as_bytes()));
        let digest = verifier(&state);
        let sealed = jadpo_value::crypto::encrypt(
            pkce.as_bytes(),
            &ring,
            &start_context(&self.connection.name, &digest),
            &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
        )
        .map_err(|_| AUTHENTICATION_MISCONFIGURED)?;
        let database = ctx
            .host()
            .database(&self.connection.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let at = SqlValue::Timestamp(now.saturating_mul(1000));
        let session = match caller.session {
            Some(session) => SqlValue::Uuid(session),
            None => SqlValue::Null(jadpo_std::SqlType::Uuid),
        };
        let bound = match &binding {
            Some((_, value)) => SqlValue::Text(verifier(value)),
            None => SqlValue::Null(jadpo_std::SqlType::Text),
        };
        let mut transaction = database
            .begin()
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        let mut kept = transaction
            .execute(SWEEP_STARTS, std::slice::from_ref(&at))
            .await;
        if kept.is_ok() {
            kept = transaction.execute(SWEEP_COMPLETIONS, &[at]).await;
        }
        if kept.is_ok() {
            kept = transaction
                .execute(
                    PUT_START,
                    &[
                        SqlValue::Uuid(id),
                        SqlValue::Text(self.connection.name.clone()),
                        SqlValue::Uuid(owner),
                        SqlValue::Text(digest),
                        SqlValue::Bytes(sealed),
                        session,
                        SqlValue::Timestamp(now.saturating_add(START_MS).saturating_mul(1000)),
                        bound,
                        SqlValue::Text(caller.key.clone()),
                    ],
                )
                .await;
        }
        if kept.is_err() {
            let _ = transaction.rollback().await;
            return Err(AUTHENTICATION_UNAVAILABLE);
        }
        transaction
            .commit()
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        let redirect_uri = self.redirect_uri();
        let scope = self.connection.scopes.join(" ");
        let query = form(&[
            ("response_type", "code"),
            ("client_id", self.client.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("scope", scope.as_str()),
            ("state", state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ]);
        // An address that already asks something of the provider, such as
        // Google's `access_type=offline`, keeps it.
        let separator = if self.connection.authorize.contains('?') {
            '&'
        } else {
            '?'
        };
        let address = format!("{}{separator}{query}", self.connection.authorize);
        let mut body = String::from("{\"address\":");
        jadpo_value::json::write_string(&address, &mut body);
        body.push('}');
        let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
        if let Some((name, value)) = binding {
            headers.push((
                "set-cookie".to_string(),
                format!(
                    "{name}={value}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
                    START_MS / 1000
                ),
            ));
        }
        Ok(Response {
            status: 200,
            headers,
            body: body.into_bytes(),
            ..Response::default()
        })
    }

    /// Whether `caller` may `update` the record `owner` of the
    /// connection's owner entity, which connecting and disconnecting need
    /// (area 11, "Who may connect"): `not_permitted` when it may not, or
    /// when there is no such record.
    /// Whether `caller` may do what `gate` asks of the owner's record:
    /// `403 not_permitted` when it may not, or there is no such record.
    async fn permitted(
        &self,
        ctx: &mut Ctx<'_>,
        caller: Option<&Caller>,
        owner: [u8; 16],
        gate: Option<&jadpo_std::policy::Gated>,
    ) -> Result<(), (u16, &'static str, &'static str)> {
        let Some(caller) = caller else {
            return Err(NOT_PERMITTED);
        };
        ctx.set_caller(Some(caller.clone()));
        let Some((sql, params)) = super::identity::policed(
            ctx,
            "SELECT 1 WHERE FALSE",
            gate,
            vec![SqlValue::Uuid(owner)],
        ) else {
            return Err(NOT_PERMITTED);
        };
        let database = ctx
            .host()
            .database(&self.connection.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let rows = database
            .query_once(&sql, &params)
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        if rows.is_empty() {
            return Err(NOT_PERMITTED);
        }
        Ok(())
    }

    async fn callback(&self, ctx: &mut Ctx<'_>, request: &Request) -> Response {
        let failed = |code: &str| self.going(Some(code));
        let query = request
            .query
            .as_deref()
            .and_then(super::query_values)
            .unwrap_or_default();
        let one = |name: &str| match query.get(name).map(Vec::as_slice) {
            Some([value]) => Some(value.clone()),
            _ => None,
        };
        let Some(state) = one("state") else {
            return failed(GRANT_FAILED);
        };
        let now = ctx.now();
        let Some(database) = ctx.host().database(&self.connection.store) else {
            return failed(GRANT_FAILED);
        };
        let digest = verifier(&state);
        // Taken once, whatever comes of it.
        let Ok(rows) = database
            .query_once(
                TAKE_START,
                &[
                    SqlValue::Text(digest.clone()),
                    SqlValue::Text(self.connection.name.clone()),
                ],
            )
            .await
        else {
            return failed(GRANT_FAILED);
        };
        let Some(
            [
                SqlValue::Uuid(owner),
                SqlValue::Bytes(sealed),
                session,
                SqlValue::Timestamp(ends),
                binding,
                started_by,
            ],
        ) = rows.first().map(Vec::as_slice)
        else {
            return failed(GRANT_FAILED);
        };
        let owner = *owner;
        if *ends <= now.saturating_mul(1000) {
            return failed(GRANT_FAILED);
        }
        // A start made in a browser completes only in that browser: the
        // one holding the cookie the start set.
        let in_browser = match binding {
            SqlValue::Text(bound) => {
                let held = match &self.binding {
                    Some(name) => cookie_values(request, name),
                    None => Vec::new(),
                };
                let same = match held.as_slice() {
                    [held] => constant_eq(verifier(held).as_bytes(), bound.as_bytes()),
                    _ => false,
                };
                if !same {
                    return failed(GRANT_OTHER_BROWSER);
                }
                true
            }
            _ => false,
        };
        // The session or API token that started it is still going.
        if let SqlValue::Uuid(session) = session
            && !self.live(ctx, session, now).await
        {
            return failed(GRANT_FAILED);
        }
        // The owner said no at the provider (RFC 6749 §4.1.2.1).
        if let Some(error) = query.get("error") {
            return failed(if error.iter().any(|said| said == "access_denied") {
                GRANT_DECLINED
            } else {
                GRANT_FAILED
            });
        }
        let Some(code) = one("code").filter(|code| !code.is_empty()) else {
            return failed(GRANT_FAILED);
        };
        let Some(ring) = self.ring(ctx) else {
            return failed(GRANT_FAILED);
        };
        let Ok(pkce) = jadpo_value::crypto::decrypt(
            sealed,
            &ring,
            &start_context(&self.connection.name, &digest),
        ) else {
            return failed(GRANT_FAILED);
        };
        let Ok(pkce) = String::from_utf8(pkce) else {
            return failed(GRANT_FAILED);
        };
        if in_browser {
            return match self.keep(ctx, database, &ring, owner, &code, &pkce).await {
                Some(()) => self.going(None),
                None => failed(GRANT_FAILED),
            };
        }
        // Started with any other credential: nothing is exchanged until
        // the same credential posts the completion code, which only the
        // browser that came back here is given.
        let SqlValue::Text(started_by) = started_by else {
            return failed(GRANT_FAILED);
        };
        let session = match session {
            SqlValue::Uuid(session) => SqlValue::Uuid(*session),
            _ => SqlValue::Null(jadpo_std::SqlType::Uuid),
        };
        let waiting = Waiting {
            owner,
            session,
            started_by: started_by.clone(),
        };
        match self
            .awaiting(ctx, database, &ring, waiting, &code, &pkce)
            .await
        {
            Some(completion) => self.completing(&completion),
            None => failed(GRANT_FAILED),
        }
    }

    /// Whether the session or API token `session` is still going at `now`.
    async fn live(&self, ctx: &Ctx<'_>, session: &[u8; 16], now: i64) -> bool {
        match ctx.host().database(self.sessions) {
            Some(sessions) => sessions
                .query_once(
                    SESSION_LIVE,
                    &[
                        SqlValue::Uuid(*session),
                        SqlValue::Timestamp(now.saturating_mul(1000)),
                    ],
                )
                .await
                .is_ok_and(|rows| !rows.is_empty()),
            None => false,
        }
    }

    /// Keeps a consent that awaits its completion: the provider's `code`
    /// and the `pkce` verifier, sealed and bound to the connection and the
    /// completion code's digest, for five minutes. Gives the completion
    /// code, which is kept only as its digest; `None` when it couldn't be
    /// kept.
    async fn awaiting(
        &self,
        ctx: &mut Ctx<'_>,
        database: &dyn crate::Database,
        ring: &jadpo_value::crypto::KeyRing,
        waiting: Waiting,
        code: &str,
        pkce: &str,
    ) -> Option<String> {
        let now = ctx.now();
        let completion = new_token(ctx)?;
        let id = ctx.new_id()?;
        let digest = verifier(&completion);
        let mut seal = |column: &str, text: &str| {
            jadpo_value::crypto::encrypt(
                text.as_bytes(),
                ring,
                &completion_context(column, &self.connection.name, &digest),
                &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
            )
            .ok()
        };
        let sealed_pkce = seal("verifier", pkce)?;
        let sealed_code = seal("code", code)?;
        let at = SqlValue::Timestamp(now.saturating_mul(1000));
        let mut transaction = database.begin().await.ok()?;
        let mut kept = transaction.execute(SWEEP_COMPLETIONS, &[at]).await;
        if kept.is_ok() {
            kept = transaction
                .execute(
                    PUT_COMPLETION,
                    &[
                        SqlValue::Uuid(id),
                        SqlValue::Text(self.connection.name.clone()),
                        SqlValue::Uuid(waiting.owner),
                        SqlValue::Text(digest),
                        SqlValue::Bytes(sealed_pkce),
                        SqlValue::Bytes(sealed_code),
                        waiting.session,
                        SqlValue::Text(waiting.started_by),
                        SqlValue::Timestamp(now.saturating_add(COMPLETION_MS).saturating_mul(1000)),
                    ],
                )
                .await;
        }
        if kept.is_err() {
            let _ = transaction.rollback().await;
            return None;
        }
        transaction.commit().await.ok()?;
        Some(completion)
    }

    /// `POST /connections/<name>/complete`: a consent started with an API
    /// token, or any credential but the browser session's, completed by
    /// the same credential posting the code the callback gave.
    async fn complete(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
        caller: Option<&Caller>,
    ) -> Result<Response, (u16, &'static str, &'static str)> {
        let completion = completion(request)?;
        let Some(caller) = caller else {
            return Err(NOT_PERMITTED);
        };
        let now = ctx.now();
        let database = ctx
            .host()
            .database(&self.connection.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let digest = verifier(&completion);
        // Taken once, whatever comes of it, so a code another caller
        // posted is used up too.
        let rows = database
            .query_once(
                TAKE_COMPLETION,
                &[
                    SqlValue::Text(digest.clone()),
                    SqlValue::Text(self.connection.name.clone()),
                ],
            )
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        let Some(
            [
                SqlValue::Uuid(owner),
                SqlValue::Bytes(sealed_pkce),
                SqlValue::Bytes(sealed_code),
                session,
                SqlValue::Text(started_by),
                SqlValue::Timestamp(ends),
            ],
        ) = rows.first().map(Vec::as_slice)
        else {
            return Err(COMPLETION_FAILED);
        };
        if *ends <= now.saturating_mul(1000) {
            return Err(COMPLETION_FAILED);
        }
        // Only the caller who started it, with the same browser session
        // or API token.
        let started_with = match session {
            SqlValue::Uuid(session) => Some(*session),
            _ => None,
        };
        if caller.key != *started_by || caller.session != started_with {
            return Err(COMPLETION_FAILED);
        }
        let ring = self.ring(ctx).ok_or(COMPLETION_FAILED)?;
        let opened = |sealed: &[u8], column: &str| {
            jadpo_value::crypto::decrypt(
                sealed,
                &ring,
                &completion_context(column, &self.connection.name, &digest),
            )
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        };
        let pkce = opened(sealed_pkce, "verifier").ok_or(COMPLETION_FAILED)?;
        let code = opened(sealed_code, "code").ok_or(COMPLETION_FAILED)?;
        let owner = *owner;
        self.keep(ctx, database, &ring, owner, &code, &pkce)
            .await
            .ok_or(COMPLETION_FAILED)?;
        Ok(Response {
            status: 204,
            ..Response::default()
        })
    }

    /// Exchanges the provider's `code`, with the `pkce` verifier, and
    /// keeps the grant it gives for `owner`, sealed, in place of the one
    /// it had; `None` when the provider refused it, couldn't be reached or
    /// the grant couldn't be kept.
    async fn keep(
        &self,
        ctx: &mut Ctx<'_>,
        database: &dyn crate::Database,
        ring: &jadpo_value::crypto::KeyRing,
        owner: [u8; 16],
        code: &str,
        pkce: &str,
    ) -> Option<()> {
        let now = ctx.now();
        let tokens = self.exchange(ctx.host(), code, pkce).await?;
        let id = ctx.new_id()?;
        let bound = owner_text(&self.connection.name, &owner);
        let mut seal = |column: &str, token: &str| {
            jadpo_value::crypto::encrypt(
                token.as_bytes(),
                ring,
                &token_context(column, &bound),
                &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
            )
            .ok()
        };
        let access = seal("access_token", &tokens.access)?;
        let refresh = match &tokens.refresh {
            Some(refresh) => SqlValue::Bytes(seal("refresh_token", refresh)?),
            None => SqlValue::Null(jadpo_std::SqlType::Bytes),
        };
        // The scopes the provider granted, which it says when they differ
        // from those asked for (RFC 6749 §5.1).
        let scopes = tokens
            .scope
            .clone()
            .unwrap_or_else(|| self.connection.scopes.join(" "));
        let expires = match tokens.expires_in {
            Some(seconds) => SqlValue::Timestamp(
                now.saturating_add(seconds.saturating_mul(1000))
                    .saturating_mul(1000),
            ),
            None => SqlValue::Null(jadpo_std::SqlType::Timestamp),
        };
        drop(tokens);
        database
            .query_once(
                KEEP,
                &[
                    SqlValue::Uuid(id),
                    SqlValue::Text(self.connection.name.clone()),
                    SqlValue::Uuid(owner),
                    SqlValue::Text(scopes),
                    SqlValue::Bytes(access),
                    refresh,
                    expires,
                    SqlValue::Timestamp(now.saturating_mul(1000)),
                ],
            )
            .await
            .ok()?;
        Some(())
    }

    /// The tokens the provider gives for `code`, from its token address,
    /// sent once, the client authenticating with HTTP Basic and proving
    /// the start with `pkce` (RFC 6749 §4.1.3, RFC 7636 §4.5). `None` for
    /// anything but a `200` holding a bearer access token.
    async fn exchange(&self, host: &dyn Host, code: &str, pkce: &str) -> Option<Tokens> {
        let outbound = host.outbound()?;
        let redirect_uri = self.redirect_uri();
        let body = form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", pkce),
        ]);
        let headers = [("authorization", basic(&self.client))];
        let (status, bytes) = outbound
            .post_form_with(
                &self.connection.token,
                &body,
                &headers,
                ANSWER_BYTES,
                EXCHANGE_MS,
            )
            .await
            .ok()?;
        if status != 200 {
            return None;
        }
        tokens(&bytes)
    }

    async fn disconnect(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
        caller: Option<&Caller>,
    ) -> Result<Response, (u16, &'static str, &'static str)> {
        let owner = owner(request)?;
        self.permitted(ctx, caller, owner, self.connection.may_update.as_ref())
            .await?;
        let now = ctx.now();
        let database = ctx
            .host()
            .database(&self.connection.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let name = SqlValue::Text(self.connection.name.clone());
        let ended = if self.connection.revoke.is_some() {
            let params = [
                name,
                SqlValue::Uuid(owner),
                SqlValue::Timestamp(now.saturating_mul(1000)),
            ];
            if database.speaks_sqlite() {
                end_revoking_apart(database, params).await
            } else {
                database.query_once(END_REVOKING, &params).await
            }
        } else {
            database
                .query_once(END, &[name, SqlValue::Uuid(owner)])
                .await
        }
        .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        // Revoked at once; one the provider doesn't take yet is the tick's
        // to send again.
        for row in &ended {
            if let Some(SqlValue::Uuid(id)) = row.first()
                && let Some(ring) = self.ring(ctx)
            {
                let claimed = database
                    .query_once(
                        CLAIM_ONE,
                        &[
                            SqlValue::Uuid(*id),
                            SqlValue::Timestamp(now.saturating_add(CLAIM_MS).saturating_mul(1000)),
                        ],
                    )
                    .await;
                if let Ok(claimed) = claimed {
                    for row in &claimed {
                        settle(
                            ctx.host(),
                            database,
                            self.grants,
                            row,
                            &ring,
                            ctx.started().as_ref(),
                            now,
                        )
                        .await;
                    }
                }
            }
        }
        Ok(Response {
            status: 204,
            ..Response::default()
        })
    }

    /// The callback's redirect to `return_to`, with `?error=<code>` when it
    /// failed. The person's browser goes on without the callback's address,
    /// which holds the code, in its `Referer`.
    /// Whether the owner the query names is connected, for a caller who
    /// may read its record (chunk K12c). Only the scopes and when it
    /// connected are read, so no token is unsealed or even selected.
    async fn status(
        &self,
        ctx: &mut Ctx<'_>,
        request: &Request,
        caller: Option<&Caller>,
    ) -> Result<Response, (u16, &'static str, &'static str)> {
        let owner = queried_owner(request)?;
        self.permitted(ctx, caller, owner, self.connection.may_read.as_ref())
            .await?;
        let database = ctx
            .host()
            .database(&self.connection.store)
            .ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let rows = database
            .query_once(
                STATUS,
                &[
                    SqlValue::Text(self.connection.name.clone()),
                    SqlValue::Uuid(owner),
                ],
            )
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        // `{"connected":..,"scopes":[..],"connected_at":..}`, its time as
        // the contract sends an `Instant` (area 19, "How a standard value
        // is sent, stored and shown").
        let mut answer = String::from("{\"connected\":");
        match rows.first().map(Vec::as_slice) {
            Some([SqlValue::Text(scopes), SqlValue::Timestamp(at)]) => {
                answer.push_str("true,\"scopes\":[");
                for (i, scope) in scopes
                    .split(' ')
                    .filter(|scope| !scope.is_empty())
                    .enumerate()
                {
                    if i > 0 {
                        answer.push(',');
                    }
                    jadpo_value::json::write_string(scope, &mut answer);
                }
                answer.push_str("],\"connected_at\":");
                let at = jadpo_value::Value::Instant(at.div_euclid(1000));
                match jadpo_value::standard::entry_of(&at) {
                    Some(standard) => {
                        jadpo_value::standard::json::write(standard, &at, &mut answer)
                    }
                    None => answer.push_str("null"),
                }
            }
            _ => answer.push_str("false,\"scopes\":[],\"connected_at\":null"),
        }
        answer.push('}');
        Ok(Response {
            status: 200,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: answer.into_bytes(),
            ..Response::default()
        })
    }

    /// The callback's redirect to `return_to` with `?completion=<code>`,
    /// for the credential that started the connection to post.
    fn completing(&self, completion: &str) -> Response {
        let to = &self.connection.return_to;
        let separator = if to.contains('?') { '&' } else { '?' };
        Response {
            status: 303,
            headers: vec![
                (
                    "location".to_string(),
                    format!("{to}{separator}{COMPLETION}={completion}"),
                ),
                ("referrer-policy".to_string(), "no-referrer".to_string()),
            ],
            ..Response::default()
        }
    }

    fn going(&self, failure: Option<&str>) -> Response {
        let to = &self.connection.return_to;
        let location = match failure {
            Some(code) => {
                let separator = if to.contains('?') { '&' } else { '?' };
                format!("{to}{separator}error={code}")
            }
            None => to.clone(),
        };
        Response {
            status: 303,
            headers: vec![
                ("location".to_string(), location),
                ("referrer-policy".to_string(), "no-referrer".to_string()),
            ],
            code: failure.map(str::to_string),
            ..Response::default()
        }
    }
}

/// Whose a consent awaiting its completion is: the owner it was started
/// for, the session or API token that started it, and that caller's key.
struct Waiting {
    owner: [u8; 16],
    session: SqlValue,
    started_by: String,
}

/// What the token address answers with, held only while the callback
/// seals it. `Debug` is never derived, so nothing prints a token.
pub(crate) struct Tokens {
    pub(crate) access: String,
    pub(crate) refresh: Option<String>,
    pub(crate) expires_in: Option<i64>,
    pub(crate) scope: Option<String>,
}

/// The tokens in a token address's answer (RFC 6749 §5.1): a bearer access
/// token, required, of printable characters; a refresh token where it
/// gives one; how many seconds the access token lasts; and the scopes it
/// granted, each a scope-token, when it says.
pub(crate) fn tokens(bytes: &[u8]) -> Option<Tokens> {
    let document = jadpo_value::jwt::strict_document(bytes)?;
    let document = document.as_object()?;
    let token_type = document.get("token_type")?.as_str()?;
    if !token_type.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let printable = |token: &str| {
        !token.is_empty() && token.len() <= 8192 && token.bytes().all(|b| b.is_ascii_graphic())
    };
    let access = document
        .get("access_token")?
        .as_str()
        .filter(|token| printable(token))?
        .to_string();
    let refresh = match document.get("refresh_token") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(value.as_str().filter(|token| printable(token))?.to_string()),
    };
    let expires_in = match document.get("expires_in") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(value.as_i64().filter(|seconds| *seconds > 0)?),
    };
    let scope = match document.get("scope") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => {
            let scopes: Vec<&str> = value
                .as_str()?
                .split(' ')
                .filter(|scope| !scope.is_empty())
                .collect();
            if !scopes
                .iter()
                .all(|scope| jadpo_std::http::scope_token(scope))
            {
                return None;
            }
            Some(scopes.join(" "))
        }
    };
    Some(Tokens {
        access,
        refresh,
        expires_in,
        scope,
    })
}

/// `{ "owner": "<id>" }`, the record whose grant a start or a
/// disconnection is for.
fn owner(request: &Request) -> Result<[u8; 16], (u16, &'static str, &'static str)> {
    let json = request
        .header("content-type")
        .map(|kind| {
            kind.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|kind| kind == "application/json" || kind.ends_with("+json"));
    if !json {
        return Err(super::BODY_NOT_JSON);
    }
    let Some(serde_json::Value::Object(document)) =
        jadpo_value::jwt::strict_document(&request.body)
    else {
        return Err(super::INVALID_REQUEST);
    };
    if document.keys().any(|key| key != "owner") {
        return Err(super::INVALID_REQUEST);
    }
    document
        .get("owner")
        .and_then(serde_json::Value::as_str)
        .and_then(super::magic_links::parse_uuid)
        .ok_or(super::INVALID_REQUEST)
}

/// `{ "completion": "<code>" }`, the code a completion is posted with.
fn completion(request: &Request) -> Result<String, (u16, &'static str, &'static str)> {
    let json = request
        .header("content-type")
        .map(|kind| {
            kind.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|kind| kind == "application/json" || kind.ends_with("+json"));
    if !json {
        return Err(super::BODY_NOT_JSON);
    }
    let Some(serde_json::Value::Object(document)) =
        jadpo_value::jwt::strict_document(&request.body)
    else {
        return Err(super::INVALID_REQUEST);
    };
    if document.keys().any(|key| key != COMPLETION) {
        return Err(super::INVALID_REQUEST);
    }
    document
        .get(COMPLETION)
        .and_then(serde_json::Value::as_str)
        .filter(|code| !code.is_empty())
        .map(str::to_string)
        .ok_or(super::INVALID_REQUEST)
}

/// Whether `text` could be a value the runtime made: 64 hexadecimal
/// digits.
fn is_token(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The owner `GET .../status?owner=<id>` names: its one query value, an
/// `id`, and nothing else, no body included.
fn queried_owner(request: &Request) -> Result<[u8; 16], (u16, &'static str, &'static str)> {
    if !request.body.is_empty() {
        return Err(super::INVALID_REQUEST);
    }
    let values = super::query_values(request.query.as_deref().unwrap_or(""))
        .ok_or(super::INVALID_REQUEST)?;
    if values.keys().any(|key| key != "owner") {
        return Err(super::INVALID_REQUEST);
    }
    match values.get("owner").map(Vec::as_slice) {
        Some([one]) => super::magic_links::parse_uuid(one).ok_or(super::INVALID_REQUEST),
        _ => Err(super::INVALID_REQUEST),
    }
}

/// The keys every token is sealed with, derived from the setting `grants:
/// { encryption_key: }` reads and its `_PREVIOUS`.
pub(crate) fn ring(
    started: &crate::Started,
    grants: &GrantsPlan,
) -> Option<jadpo_value::crypto::KeyRing> {
    started
        .keys()
        .get(grants.encryption_key?)?
        .derived(GRANT_KEY)
        .ok()
}

/// What a start's sealed PKCE verifier is bound to: its connection and its
/// `state`'s digest.
fn start_context(connection: &str, digest: &str) -> String {
    jadpo_std::read::sealed_context(
        &format!("{}.verifier", jadpo_std::system::GRANT_STARTS.table),
        &format!("{connection} {digest}"),
    )
}

/// What a completion's sealed `column`, its PKCE verifier or the
/// provider's code, is bound to: its connection and its code's digest.
fn completion_context(column: &str, connection: &str, digest: &str) -> String {
    jadpo_std::read::sealed_context(
        &format!("{}.{column}", jadpo_std::system::GRANT_COMPLETIONS.table),
        &format!("{connection} {digest}"),
    )
}

/// What a grant's token in `column` is bound to: its connection and owner,
/// `bound` ([`owner_text`]), so it opens in `jadpo_grants` and, once
/// deleted, in `jadpo_grant_revocations`, and in no other row.
pub(crate) fn token_context(column: &str, bound: &str) -> String {
    jadpo_std::read::sealed_context(
        &format!("{}.{column}", jadpo_std::system::GRANTS.table),
        bound,
    )
}

/// A grant's connection and owner, as its tokens are bound to them.
pub(crate) fn owner_text(connection: &str, owner: &[u8; 16]) -> String {
    format!("{connection} {}", crate::read::uuid_text(owner))
}

/// `Authorization: Basic` for the client (RFC 6749 §2.3.1): its id and
/// secret, each form-encoded, then joined by `:` and written in Base64.
pub(crate) fn basic(client: &GrantSettings) -> String {
    let pair = format!(
        "{}:{}",
        super::percent_encode(&client.client_id),
        super::percent_encode(&client.secret)
    );
    format!(
        "Basic {}",
        jadpo_value::encoding::to_base64(pair.as_bytes())
    )
}

pub(crate) fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| {
            format!(
                "{}={}",
                super::percent_encode(name),
                super::percent_encode(value)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// How long a revocation the provider didn't take waits before it is sent
/// again: a minute, doubling with each attempt, at most six hours.
fn backoff_ms(attempts: i32) -> i64 {
    let minutes = 1_i64 << attempts.clamp(0, 9);
    (minutes * 60_000).min(6 * 3_600_000)
}

/// What became of the revocations a tick sent from one store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revoked {
    /// Taken by the provider, and deleted.
    pub revoked: u64,
    /// Not taken yet, waiting to be sent again.
    pub waiting: u64,
    /// Sent [`MOST_ATTEMPTS`] times and given up, deleted.
    pub given_up: u64,
}

/// Sends every revocation due at `now`, in each store grants are kept in
/// (chunk K12): what the tick runs.
pub async fn revoke_due(
    host: &dyn Host,
    grants: &GrantsPlan,
    started: &crate::Started,
    now: i64,
) -> Result<Revoked, crate::StoreError> {
    let mut out = Revoked::default();
    let Some(ring) = ring(started, grants) else {
        // With no key in this run nothing can be opened, so the rows wait
        // for a run that has it.
        return Ok(out);
    };
    for store in grants.stores() {
        let Some(database) = host.database(store) else {
            continue;
        };
        let claimed = database
            .query_once(
                CLAIM,
                &[
                    SqlValue::Timestamp(now.saturating_mul(1000)),
                    SqlValue::Timestamp(now.saturating_add(CLAIM_MS).saturating_mul(1000)),
                    SqlValue::Int8(PER_TICK),
                ],
            )
            .await?;
        for row in &claimed {
            match settle(host, database, grants, row, &ring, started, now).await {
                Settled::Revoked => out.revoked += 1,
                Settled::Waiting => out.waiting += 1,
                Settled::GivenUp => out.given_up += 1,
            }
        }
    }
    Ok(out)
}

/// What became of one revocation.
enum Settled {
    Revoked,
    Waiting,
    GivenUp,
}

/// Sends the claimed revocation `row` to its provider and deletes it once
/// taken, or waits to send it again.
async fn settle(
    host: &dyn Host,
    database: &dyn crate::Database,
    grants: &GrantsPlan,
    row: &[SqlValue],
    ring: &jadpo_value::crypto::KeyRing,
    started: &crate::Started,
    now: i64,
) -> Settled {
    let [
        SqlValue::Uuid(id),
        SqlValue::Text(connection),
        SqlValue::Uuid(owner),
        SqlValue::Bytes(access),
        refresh,
        SqlValue::Int4(attempts),
    ] = row
    else {
        return Settled::Waiting;
    };
    let id = SqlValue::Uuid(*id);
    let found = grants
        .connections
        .iter()
        .position(|plan| plan.name == *connection);
    let plan = found.and_then(|at| grants.connections.get(at));
    let client = found.and_then(|at| started.auth().grant(at as u32));
    let (Some(plan), Some(client)) = (plan, client) else {
        // A connection the app no longer has, or whose client has no
        // settings in this run: nothing to send it to yet.
        return wait(host, database, &id, connection, *attempts, now).await;
    };
    let Some(address) = &plan.revoke else {
        let _ = database.query_once(REVOKED, &[id]).await;
        return Settled::Revoked;
    };
    let bound = owner_text(connection, owner);
    // The refresh token where there is one, which revokes the grant's
    // access tokens with it (RFC 7009 §2.1); else the access token.
    let (sealed, column, hint) = match refresh {
        SqlValue::Bytes(refresh) => (refresh.as_slice(), "refresh_token", "refresh_token"),
        _ => (access.as_slice(), "access_token", "access_token"),
    };
    let Ok(token) = jadpo_value::crypto::decrypt(sealed, ring, &token_context(column, &bound))
    else {
        // Sealed under a key this run doesn't hold: no one can revoke it,
        // and holding it serves no one.
        let _ = database.query_once(REVOKED, &[id]).await;
        log(host, "grant.revocation_unreadable", connection, *attempts);
        return Settled::GivenUp;
    };
    let Ok(token) = String::from_utf8(token) else {
        let _ = database.query_once(REVOKED, &[id]).await;
        return Settled::GivenUp;
    };
    let body = form(&[("token", token.as_str()), ("token_type_hint", hint)]);
    drop(token);
    let headers = [("authorization", basic(client))];
    let sent = match host.outbound() {
        Some(outbound) => outbound
            .post_form_with(address, &body, &headers, ANSWER_BYTES, EXCHANGE_MS)
            .await
            .ok(),
        None => None,
    };
    drop(body);
    let taken = match &sent {
        // A revoked token, or one the provider no longer knows, is `200`
        // either way (RFC 7009 §2.2).
        Some((200, _)) => true,
        // A provider that can't revoke this kind of token never will.
        Some((400, answer)) => jadpo_value::jwt::strict_document(answer)
            .and_then(|document| {
                document
                    .get("error")
                    .and_then(serde_json::Value::as_str)
                    .map(|error| error == "unsupported_token_type")
            })
            .unwrap_or(false),
        _ => false,
    };
    if taken {
        let _ = database.query_once(REVOKED, &[id]).await;
        return Settled::Revoked;
    }
    wait(host, database, &id, connection, *attempts, now).await
}

/// A revocation the provider didn't take, sent again later, or given up
/// after [`MOST_ATTEMPTS`].
async fn wait(
    host: &dyn Host,
    database: &dyn crate::Database,
    id: &SqlValue,
    connection: &str,
    attempts: i32,
    now: i64,
) -> Settled {
    let attempts = attempts.saturating_add(1);
    if attempts >= MOST_ATTEMPTS {
        let _ = database.query_once(REVOKED, std::slice::from_ref(id)).await;
        log(host, "grant.revocation_given_up", connection, attempts);
        return Settled::GivenUp;
    }
    let next = now.saturating_add(backoff_ms(attempts));
    let _ = database
        .query_once(
            RETRY,
            &[
                id.clone(),
                SqlValue::Int4(attempts),
                SqlValue::Timestamp(next.saturating_mul(1000)),
            ],
        )
        .await;
    log(host, "grant.revocation_failed", connection, attempts);
    Settled::Waiting
}

/// A revocation's event for the log: its connection and how many times it
/// was sent, never a token or whose grant it was.
fn log(host: &dyn Host, event: &str, connection: &str, attempts: i32) {
    let mut fields = serde_json::Map::new();
    fields.insert("connection".into(), connection.into());
    fields.insert("attempts".into(), attempts.into());
    host.log(event, fields);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_answer_gives_a_bearer_token_and_nothing_else() {
        let read = tokens(
            br#"{"access_token":"ya29.a0","token_type":"Bearer","expires_in":3599,"refresh_token":"1//0g","scope":"calendar.events  openid"}"#,
        )
        .expect("tokens");
        assert_eq!(read.access, "ya29.a0");
        assert_eq!(read.refresh.as_deref(), Some("1//0g"));
        assert_eq!(read.expires_in, Some(3599));
        assert_eq!(read.scope.as_deref(), Some("calendar.events openid"));
        for refused in [
            &br#"{"access_token":"x","token_type":"mac"}"#[..],
            br#"{"token_type":"bearer"}"#,
            br#"{"access_token":"has space","token_type":"bearer"}"#,
            br#"{"access_token":"x","token_type":"bearer","expires_in":-1}"#,
            br#"{"access_token":"x","token_type":"bearer","scope":"a "b"}"#,
            br#"{"error":"invalid_grant"}"#,
            b"not json",
        ] {
            assert!(
                tokens(refused).is_none(),
                "{}",
                String::from_utf8_lossy(refused)
            );
        }
    }

    #[test]
    fn the_client_is_sent_as_rfc_6749_basic() {
        let client = GrantSettings {
            client_id: "app id".to_string(),
            secret: "s:cr%t".to_string(),
        };
        // Each part form-encoded first, so a `:` in the secret can't move
        // where the id ends.
        assert_eq!(
            basic(&client),
            format!(
                "Basic {}",
                jadpo_value::encoding::to_base64(b"app%20id:s%3Acr%25t")
            )
        );
    }

    #[test]
    fn a_revocation_waits_longer_each_time_up_to_six_hours() {
        assert_eq!(backoff_ms(1), 120_000);
        assert_eq!(backoff_ms(3), 480_000);
        assert_eq!(backoff_ms(19), 6 * 3_600_000);
    }

    #[test]
    fn a_sealed_token_is_bound_to_its_connection_owner_and_column() {
        let owner = [7u8; 16];
        let access = token_context("access_token", &owner_text("calendar", &owner));
        assert_ne!(
            access,
            token_context("refresh_token", &owner_text("calendar", &owner))
        );
        assert_ne!(
            access,
            token_context("access_token", &owner_text("calendar", &[8u8; 16]))
        );
        assert_ne!(
            access,
            token_context("access_token", &owner_text("drive", &owner))
        );
    }
}
