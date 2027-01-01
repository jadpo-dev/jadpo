//! Signing in (area 8; docs/compiler-runtime.md §2.6, "Identity"): who is
//! calling, decided before a route's input is read or anything it runs
//! starts, the same for every host and executor.
//!
//! - A request carries exactly one credential: the browser session's
//!   cookie, when the route's API accepts browser sessions, or an
//!   `Authorization` header. None is 401 `authentication_required`; two
//!   (a cookie and a bearer, or either twice) are 401
//!   `ambiguous_credentials`, never picked from.
//! - A bearer credential is an API token (`jadpo_token_…`) or a service
//!   key (`jadpo_key_…`), accepted where the route's API accepts its
//!   method; anything else is 401 `invalid_credentials`.
//! - A session or token is found by its verifier with its user's record,
//!   and a key with its service's, in one statement (the plan's
//!   [`PrincipalPlan::lookup`]): none, or one past its end, is 401
//!   `invalid_credentials`, which also clears a session's cookies; a
//!   record whose `active:` doesn't hold is 403 `user_disabled` or
//!   `service_disabled`; a store that can't answer is 503
//!   `authentication_unavailable`.
//! - A write that comes with the cookie needs an `Origin` naming this
//!   server and the session's CSRF token in `X-Jadpo-CSRF`, or it is 403
//!   `csrf_rejected`. A bearer credential needs neither: a browser never
//!   sends one by itself.
//! - `sessions.start(user_id)` keeps a new session in the action's own
//!   transaction, and the route's response sets its cookies once the
//!   action commits; `sessions.end()` deletes the request's session or
//!   API token and the response clears the cookies.
//! - `sessions.issue_token`, `.tokens` and `.revoke_token`, and the service
//!   entity's `issue_key`, `keys` and `revoke_key`, keep, list and delete
//!   tokens and keys in the action's transaction; a response carrying a
//!   new one is never kept for an idempotent repeat.
//!
//! Only verifiers are kept: a session's token and its CSRF token, an API
//! token and a service key are 32 random bytes each, sent once, and stored
//! as their BLAKE3 digests, so a copy of the database signs no one in.

use jadpo_std::AuthenticationMethod;
use jadpo_std::http::{
    API_TOKEN_PREFIX, CSRF_HEADER, ISSUED_KEY, ISSUED_TOKEN, IdentityPlan, PrincipalKind,
    PrincipalPlan, RoutePlan, RouteTable, Run, SERVICE_KEY_PREFIX, SERVICE_TOKEN_PREFIX,
    SESSION_LIFETIME_MS,
};
use jadpo_std::read::SqlType;
use jadpo_value::Value;

use super::signed::{self, AuthSettings, Claims, SigningKey};
use super::{Request, Response};
use crate::Database as _;
use crate::ctx::{Caller, SessionEffect};
use crate::read::Interrupt;
use crate::{
    ActionBody, Ctx, Fault, FaultKind, Isolation, LocalFuture, Outcome, SqlValue, StoreError,
    Stored, action,
};

/// The runtime's own failures for signing in (area 8, "Failures").
pub(crate) const AUTHENTICATION_REQUIRED: (u16, &str, &str) =
    (401, "authentication_required", "Sign in first.");
pub(crate) const INVALID_CREDENTIALS: (u16, &str, &str) = (
    401,
    "invalid_credentials",
    "The credentials are invalid or have expired.",
);
pub(crate) const AMBIGUOUS_CREDENTIALS: (u16, &str, &str) = (
    401,
    "ambiguous_credentials",
    "The request carries more than one credential.",
);
pub(crate) const CSRF_REJECTED: (u16, &str, &str) = (
    403,
    "csrf_rejected",
    "The request's origin or CSRF token is missing or wrong.",
);
pub(crate) const USER_DISABLED: (u16, &str, &str) =
    (403, "user_disabled", "This account is disabled.");
pub(crate) const SERVICE_DISABLED: (u16, &str, &str) =
    (403, "service_disabled", "This service is disabled.");
pub(crate) const NOT_PERMITTED: (u16, &str, &str) = (403, "not_permitted", "Not permitted.");
pub(crate) const AUTHENTICATION_UNAVAILABLE: (u16, &str, &str) = (
    503,
    "authentication_unavailable",
    "Signing in is temporarily unavailable.",
);
pub(crate) const AUTHENTICATION_MISCONFIGURED: (u16, &str, &str) = (
    500,
    "authentication_misconfigured",
    "Signing in isn't configured correctly.",
);

/// Keeps a new session, or with a `NULL` CSRF verifier an API token,
/// with the `SignInMethod` it was started through by name, `$7`, and
/// `$8` `multi_factor` when that proved a second factor; both `NULL` for
/// one `sessions.start` or `sessions.issue_token` started (chunk A10).
pub(crate) const START: &str = "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\", \"sign_in_method\", \"strength\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";

/// An API token's scopes as `jadpo_sessions` keeps them (chunk 10.13b):
/// its scope-tokens, separated by spaces, as a token's `scope` claim
/// writes them (RFC 9068), none of which holds a space.
pub(crate) fn scope_tokens(held: &str) -> Vec<String> {
    held.split(' ')
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// Keeps an API token issued narrowed to some scopes (chunk 10.13b): as
/// [`START`] keeps one, with `$9` its scope-tokens.
pub(crate) const ISSUE_SCOPED: &str = "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\", \"sign_in_method\", \"strength\", \"scopes\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// How a session or token was started (area 8, "How a session started";
/// chunk A10): the `SignInMethod` by name and whether it proved a second
/// factor, as `jadpo_sessions` keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignedInBy {
    pub method: Option<String>,
    pub multi_factor: bool,
    /// The scope-tokens an API token was issued narrowed to (chunk
    /// 10.13b); `None` for one that may do whatever its person may.
    pub scopes: Option<Vec<String>>,
}

impl SignedInBy {
    /// Signed in through `method`, with a second factor when
    /// `multi_factor`.
    pub fn through(method: &str, multi_factor: bool) -> SignedInBy {
        SignedInBy {
            method: Some(method.to_string()),
            multi_factor,
            scopes: None,
        }
    }

    /// `$7` and `$8` of [`START`].
    pub(crate) fn params(&self) -> [SqlValue; 2] {
        [
            match &self.method {
                Some(method) => SqlValue::Text(method.clone()),
                None => SqlValue::Null(SqlType::Text),
            },
            if self.multi_factor {
                SqlValue::Text(
                    jadpo_std::AuthenticationStrength::MultiFactor
                        .name()
                        .to_string(),
                )
            } else {
                SqlValue::Null(SqlType::Text)
            },
        ]
    }

    /// As a session's row holds them.
    fn of_row(
        method: Option<&SqlValue>,
        strength: Option<&SqlValue>,
        scopes: Option<&SqlValue>,
    ) -> SignedInBy {
        SignedInBy {
            scopes: match scopes {
                Some(SqlValue::Text(held)) => Some(scope_tokens(held)),
                _ => None,
            },
            method: match method {
                Some(SqlValue::Text(method)) => Some(method.clone()),
                _ => None,
            },
            multi_factor: matches!(
                strength,
                Some(SqlValue::Text(strength))
                    if strength == jadpo_std::AuthenticationStrength::MultiFactor.name()
            ),
        }
    }
}

/// Ends one.
pub(crate) const END: &str = "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1";

/// A user's API tokens that haven't ended, oldest first.
pub(crate) const TOKENS: &str = "SELECT \"id\", \"started_at\", \"ends_at\", \"scopes\" FROM \"jadpo_sessions\" WHERE \"principal_id\" = $1 AND \"csrf_verifier\" IS NULL AND \"ends_at\" > $2 ORDER BY \"started_at\", \"id\"";

/// Ends one API token, never a browser session.
pub(crate) const REVOKE_TOKEN: &str =
    "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"csrf_verifier\" IS NULL";

/// [`TOKENS`] where the app acts as an OAuth provider: never a client's
/// access token (area 8, "Acting as an OAuth provider").
pub(crate) const TOKENS_NO_CLIENT: &str = "SELECT \"id\", \"started_at\", \"ends_at\", \"scopes\" FROM \"jadpo_sessions\" WHERE \"principal_id\" = $1 AND \"csrf_verifier\" IS NULL AND \"client_id\" IS NULL AND \"ends_at\" > $2 ORDER BY \"started_at\", \"id\"";

/// [`REVOKE_TOKEN`] where the app acts as an OAuth provider: never a
/// client's access token.
pub(crate) const REVOKE_TOKEN_NO_CLIENT: &str = "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"csrf_verifier\" IS NULL AND \"client_id\" IS NULL";

/// A user's browser sessions that haven't ended, oldest first (chunk
/// 10.13).
pub(crate) const BROWSER_SESSIONS: &str = "SELECT \"id\", \"started_at\", \"ends_at\", \"scopes\" FROM \"jadpo_sessions\" WHERE \"principal_id\" = $1 AND \"csrf_verifier\" IS NOT NULL AND \"ends_at\" > $2 ORDER BY \"started_at\", \"id\"";

/// Ends one browser session, never an API token.
pub(crate) const REVOKE_BROWSER_SESSION: &str =
    "DELETE FROM \"jadpo_sessions\" WHERE \"id\" = $1 AND \"csrf_verifier\" IS NOT NULL";

/// Which credentials a listing or a revocation is of (chunk 10.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// A user's API tokens.
    Tokens,
    /// A user's browser sessions.
    Sessions,
    /// A service's keys.
    Keys,
}

impl Held {
    /// What `op` lists or revokes.
    pub fn of(op: jadpo_std::http::SessionOp) -> Held {
        use jadpo_std::http::SessionOp;
        match op {
            SessionOp::Keys | SessionOp::RevokeKey | SessionOp::IssueKey => Held::Keys,
            SessionOp::BrowserSessions | SessionOp::RevokeBrowserSession => Held::Sessions,
            _ => Held::Tokens,
        }
    }

    /// What a `GET` route's listing lists.
    pub fn listed(keys: bool, browser: bool) -> Held {
        match (keys, browser) {
            (true, _) => Held::Keys,
            (false, true) => Held::Sessions,
            (false, false) => Held::Tokens,
        }
    }
}

/// Keeps a new service key.
pub(crate) const ISSUE_KEY: &str = "INSERT INTO \"jadpo_service_keys\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES ($1, $2, $3, $4, $5)";

/// A service's keys that haven't expired, oldest first.
pub(crate) const KEYS: &str = "SELECT \"id\", \"started_at\", \"ends_at\" FROM \"jadpo_service_keys\" WHERE \"principal_id\" = $1 AND \"ends_at\" > $2 ORDER BY \"started_at\", \"id\"";

/// Deletes one service key.
pub(crate) const REVOKE_KEY: &str = "DELETE FROM \"jadpo_service_keys\" WHERE \"id\" = $1";

/// How long a route test's service key lasts: as long as a session.
const TEST_KEY_LIFETIME_MS: i64 = SESSION_LIFETIME_MS;

/// Why a request isn't signed in, as the response that says so.
pub(crate) struct Refused {
    pub failure: (u16, &'static str, &'static str),
    /// Whether the response clears the session's cookies: the one it came
    /// with is no good.
    pub clear: bool,
    /// Whether the request carried a credential, so the refusal counts
    /// against its address's rate limit.
    pub credential: bool,
    /// The fault behind a 500, for the host's log: `on_first_sign_in:`'s
    /// action's (chunk A7).
    pub fault: Option<Box<Fault>>,
}

impl Refused {
    pub(crate) fn new(failure: (u16, &'static str, &'static str)) -> Refused {
        Refused {
            failure,
            clear: false,
            credential: true,
            fault: None,
        }
    }

    /// A 500 `internal_fault` for `fault`, which the host logs.
    pub(crate) fn fault(fault: Box<Fault>) -> Refused {
        Refused {
            fault: Some(fault),
            ..Refused::new(super::INTERNAL_FAULT)
        }
    }
}

/// The credentials a request carries, as the route's API accepts them.
struct Credentials<'r> {
    /// The session cookie's values, one per time it is sent.
    cookies: Vec<&'r str>,
    /// Each `Authorization` header.
    authorizations: usize,
}

fn credentials<'r>(table: &RouteTable, route: &RoutePlan, request: &'r Request) -> Credentials<'r> {
    let accepts_cookie = table
        .apis
        .get(route.api as usize)
        .is_some_and(|api| api.methods.contains(&AuthenticationMethod::BrowserSession));
    let name = table
        .identity
        .as_ref()
        .and_then(|identity| identity.cookie.as_deref())
        .filter(|_| accepts_cookie);
    let cookies = match name {
        Some(name) => cookie_values(request, name),
        None => Vec::new(),
    };
    let authorizations = request
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case("authorization"))
        .count();
    Credentials {
        cookies,
        authorizations,
    }
}

/// Whether a request carries anything that could be a credential, before
/// it is routed: the session's cookie or an `Authorization` header. Such a
/// request counts against its caller's rate limit once signed in, rather
/// than its address's.
pub(crate) fn carries_credential(table: &RouteTable, request: &Request) -> bool {
    let cookie = table
        .identity
        .as_ref()
        .and_then(|identity| identity.cookie.as_deref())
        .is_some_and(|name| !cookie_values(request, name).is_empty());
    cookie || request.header("authorization").is_some()
}

/// Every value cookie `name` has in the request's `Cookie` headers.
pub(crate) fn cookie_values<'r>(request: &'r Request, name: &str) -> Vec<&'r str> {
    request
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case("cookie"))
        .flat_map(|(_, value)| value.split(';'))
        .filter_map(|pair| {
            let (key, value) = pair.trim().split_once('=')?;
            (key.trim() == name).then(|| value.trim())
        })
        .collect()
}

/// A request signed in: its caller, and the credential to send back when
/// signing in reissued its signed part.
pub(crate) struct Admitted {
    pub caller: Caller,
    /// Whether it came with the browser session's cookie, which adding
    /// and managing passkeys need (area 8, "Passkeys"): an API token is
    /// kept as a session's row too, so `caller.session` doesn't tell.
    pub browser: bool,
    pub reissued: Option<Reissued>,
    /// On `POST /auth/exchange`, the token the key is traded for and when
    /// it expires.
    pub exchanged: Option<(String, i64)>,
}

impl Admitted {
    fn new(caller: Caller) -> Admitted {
        Admitted {
            caller,
            browser: false,
            reissued: None,
            exchanged: None,
        }
    }
}

/// A credential whose signed part the record was read to renew (area 8,
/// chosen in chunk 5.1b), sent back on the response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reissued {
    /// The browser session's cookie's new value, and how many seconds the
    /// session has left.
    Cookie { value: String, max_age: i64 },
    /// The API token to send from now on, in `X-Jadpo-Token`.
    Token(String),
}

/// Who is calling `route`: the signed-in caller, or why the request is
/// refused.
pub(crate) async fn authenticate(
    app: &super::App<'_>,
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    route: &RoutePlan,
) -> Result<Admitted, Refused> {
    let table = app.table;
    let found = credentials(table, route, request);
    let count = found.cookies.len() + found.authorizations;
    if count == 0 {
        return Err(Refused {
            credential: false,
            ..Refused::new(AUTHENTICATION_REQUIRED)
        });
    }
    if count > 1 {
        return Err(Refused::new(AMBIGUOUS_CREDENTIALS));
    }
    let Some(identity) = &table.identity else {
        return Err(Refused::new(INVALID_CREDENTIALS));
    };
    // What signing in reads, as the program started with it.
    let started = ctx.started();
    let signing = Signing {
        identity,
        settings: started.auth(),
        route,
        json: app.json,
        listed: started.origins().of_api(route.api),
    };
    if let Some(token) = found.cookies.first().copied() {
        let invalid = Refused {
            clear: true,
            ..Refused::new(INVALID_CREDENTIALS)
        };
        if identity.cookie.is_none() {
            return Err(invalid);
        }
        // `jadpo pages check --as` signs someone in with no session kept.
        #[cfg(feature = "testing")]
        if let Some(caller) = ctx
            .host()
            .looking()
            .and_then(|looking| looking.admits(token))
        {
            return Ok(Admitted {
                browser: true,
                ..Admitted::new(caller.clone())
            });
        }
        let Some((secret, signed)) = secret_and_signed(token) else {
            return Err(invalid);
        };
        return user_credential(
            &signing,
            ctx,
            request,
            AuthenticationMethod::BrowserSession,
            secret,
            signed,
        )
        .await;
    }
    let accepts = |method: AuthenticationMethod| {
        table
            .apis
            .get(route.api as usize)
            .is_some_and(|api| api.methods.contains(&method))
    };
    let credential = request.header("authorization").and_then(bearer);
    let Some(credential) = credential else {
        return Err(Refused::new(INVALID_CREDENTIALS));
    };
    if let Some(rest) = credential.strip_prefix(API_TOKEN_PREFIX)
        && identity.api_tokens
        && accepts(AuthenticationMethod::ApiToken)
        && let Some((secret, signed)) = secret_and_signed(rest)
    {
        return user_credential(
            &signing,
            ctx,
            request,
            AuthenticationMethod::ApiToken,
            secret,
            signed,
        )
        .await;
    }
    // An OAuth client's access token, which only an API that takes
    // `oauth_token` accepts (area 8, "Acting as an OAuth provider").
    if let Some(rest) = credential.strip_prefix(jadpo_std::oauth::ACCESS_TOKEN_PREFIX)
        && identity.oauth.is_some()
        && accepts(AuthenticationMethod::OauthToken)
        && let Some((secret, signed)) = secret_and_signed(rest)
    {
        let person = user_credential(
            &signing,
            ctx,
            request,
            AuthenticationMethod::OauthToken,
            secret,
            signed,
        )
        .await;
        // A token no person's session holds may be one a client tied to a
        // service got with `client_credentials`, which carries no signed
        // part (area 8, "Client credentials").
        return match person {
            Err(refused) if refused.failure == INVALID_CREDENTIALS && signed.is_none() => {
                match service_token(&signing, ctx, credential).await? {
                    Some(admitted) => Ok(admitted),
                    None => Err(refused),
                }
            }
            answered => answered,
        };
    }
    if let Some(signed) = credential.strip_prefix(SERVICE_TOKEN_PREFIX)
        && accepts(AuthenticationMethod::ServiceKey)
        && !matches!(route.run, Run::Exchange)
    {
        return exchanged(&signing, ctx, signed).await;
    }
    if credential.starts_with(SERVICE_KEY_PREFIX)
        && accepts(AuthenticationMethod::ServiceKey)
        && is_token(&credential[SERVICE_KEY_PREFIX.len()..])
    {
        let service = identity
            .service
            .as_ref()
            .filter(|service| service.lookup.is_some());
        let Some(service) = service else {
            return Err(Refused::new(INVALID_CREDENTIALS));
        };
        let key = verifier(credential);
        let row = look_up(ctx, service, &key).await?;
        let Some((
            [
                SqlValue::Uuid(_),
                id,
                SqlValue::Bool(active),
                SqlValue::Timestamp(ends),
            ],
            subject,
        )) = row.as_deref().and_then(|row| split_row::<4>(row, service))
        else {
            return Err(Refused::new(INVALID_CREDENTIALS));
        };
        if !*active {
            return Err(Refused::new(SERVICE_DISABLED));
        }
        let caller = caller_of(
            &signing,
            service,
            PrincipalKind::Service,
            id,
            subject,
            None,
            SignedInBy::default(),
        )?;
        let mut admitted = Admitted::new(caller);
        // The exchange signs what the key's read found (area 8, "Ways to
        // sign in").
        if matches!(route.run, Run::Exchange) {
            let (Some(delay), Some(signer), SqlValue::Uuid(principal)) = (
                identity.revocation_delay_ms,
                started.auth().key(AuthenticationMethod::ServiceKey),
                id,
            ) else {
                return Err(Refused::new(AUTHENTICATION_MISCONFIGURED));
            };
            let expires = ctx.now().saturating_add(delay).min(ends / 1000);
            let claims = Claims {
                method: AuthenticationMethod::ServiceKey,
                row: None,
                verifier: key,
                principal: *principal,
                subject: subject.to_vec(),
                expires,
                csrf: None,
                by: SignedInBy::default(),
            };
            let Some(payload) = claims.to_json() else {
                return Err(Refused::new(AUTHENTICATION_MISCONFIGURED));
            };
            admitted.exchanged = Some((
                format!("{SERVICE_TOKEN_PREFIX}{}", signer.sign(&payload)),
                expires,
            ));
        }
        return Ok(admitted);
    }
    if let Some(external) = &identity.external_token
        && accepts(AuthenticationMethod::ExternalToken)
        && !matches!(route.run, Run::Exchange)
    {
        let settings = started
            .auth()
            .external()
            .ok_or_else(|| Refused::new(AUTHENTICATION_MISCONFIGURED))?;
        // With `scopes:`, the token is narrowed to the declared scopes its
        // `scope` claim carries (chunk N2).
        let declared: Option<Vec<String>> = external
            .scopes
            .as_ref()
            .map(|scopes| scopes.iter().map(|(_, token)| token.clone()).collect());
        let super::external_token::Checked {
            subject,
            multi_factor,
            scopes,
        } = settings
            .signed_in(ctx.host(), credential, ctx.now(), declared.as_deref())
            .await
            .map_err(Refused::new)?;
        // A provider's token signs in through `external_token` each time
        // (chunk A10).
        let by = SignedInBy::through(jadpo_std::SignInMethod::ExternalToken.name(), multi_factor);
        let user = identity
            .user
            .as_ref()
            .ok_or_else(|| Refused::new(AUTHENTICATION_MISCONFIGURED))?;
        let database = ctx
            .beside(&user.store)
            .ok_or_else(|| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
        let codec = app
            .json
            .codec_of(external.subject_type)
            .ok_or_else(|| Refused::new(AUTHENTICATION_MISCONFIGURED))?;
        // The subject as the field's type reads text, laid out as its
        // columns keep it (chunk N1b).
        let typed = app
            .json
            .codecs
            .read_text(
                codec,
                &subject,
                &jadpo_value::json::Path::default(),
                &mut Vec::new(),
            )
            .and_then(|value| subject_parts(user, &value, app.json));
        let now = SqlValue::Timestamp(ctx.now().saturating_mul(1000));
        // With `on_first_sign_in:`, a subject no user's field holds, or one
        // that isn't of its type, is found through the link a first
        // sign-in made, or decided by the action (chunk A7).
        if let Some(first) = &external.first_sign_in {
            let params = subject_params(
                user,
                typed.as_deref(),
                [
                    now,
                    SqlValue::Text(jadpo_std::SignInMethod::ExternalToken.name().to_string()),
                    SqlValue::Text(subject.clone()),
                ],
            );
            let rows = database
                .query_once(&first.lookup, &params)
                .await
                .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
            let row = match rows.into_iter().next() {
                Some(row) => row,
                None => {
                    super::sign_in_links::external(
                        ctx,
                        executor,
                        &user.store,
                        first,
                        &params,
                        &subject,
                    )
                    .await?
                }
            };
            let Some(([id @ SqlValue::Uuid(_), SqlValue::Bool(active)], subject)) =
                split_row::<2>(&row, user)
            else {
                return Err(Refused::new(AUTHENTICATION_UNAVAILABLE));
            };
            if !active {
                return Err(Refused::new(USER_DISABLED));
            }
            let mut caller = caller_of(&signing, user, PrincipalKind::User, id, subject, None, by)?;
            caller.scopes = scopes;
            return Ok(Admitted::new(caller));
        }
        let subject = typed.ok_or_else(|| Refused::new(INVALID_CREDENTIALS))?;
        let rows = database
            .query_once(
                &external.lookup,
                &subject_params(user, Some(&subject), [now]),
            )
            .await
            .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
        let Some(row) = rows.first() else {
            return Err(Refused::new(super::magic_links::REFUSED));
        };
        let [id @ SqlValue::Uuid(_), SqlValue::Bool(active)] = row.as_slice() else {
            return Err(Refused::new(AUTHENTICATION_UNAVAILABLE));
        };
        if !active {
            return Err(Refused::new(USER_DISABLED));
        }
        let mut caller = caller_of(&signing, user, PrincipalKind::User, id, &subject, None, by)?;
        caller.scopes = scopes;
        return Ok(Admitted::new(caller));
    }
    Err(Refused::new(INVALID_CREDENTIALS))
}

/// What signing in with a signed part needs: the plan, the keys and the
/// route, which says whether its caller's record must be read now.
struct Signing<'a> {
    identity: &'a IdentityPlan,
    settings: &'a AuthSettings,
    route: &'a RoutePlan,
    /// The codecs a subject kept whole as its JSON is read with.
    json: crate::JsonCodecs<'a>,
    /// The origins the route's API lists (`allowed_origins:`, area 7), a
    /// cookie write may come from beside the browser session's own.
    listed: &'a [String],
}

impl Signing<'_> {
    /// The revocation delay and `method`'s key, when signed parts are
    /// made and accepted for it.
    fn key(&self, method: AuthenticationMethod) -> Option<(i64, &SigningKey)> {
        Some((
            self.identity.revocation_delay_ms?,
            self.settings.key(method)?,
        ))
    }

    /// What `signed` says, when `method`'s key signed it and it hasn't
    /// expired.
    fn open(&self, method: AuthenticationMethod, signed: &str, now: i64) -> Option<Claims> {
        let (_, key) = self.key(method)?;
        let claims = Claims::from_json(&key.open(signed)?)?;
        (claims.method == method && claims.expires > now).then_some(claims)
    }

    /// Whether the route reads the caller's record whatever the delay.
    fn fresh(&self) -> bool {
        self.route.authentication == jadpo_std::http::Authentication::Fresh
    }
}

/// A session's or an API token's secret, 64 hexadecimal digits, and the
/// signed part after it, when there is one.
fn secret_and_signed(text: &str) -> Option<(&str, Option<&str>)> {
    let (secret, signed) = match text.split_once('.') {
        Some((secret, signed)) => (secret, Some(signed)),
        None => (text, None),
    };
    is_token(secret).then_some((secret, signed))
}

/// A user signing in with a browser session's cookie or an API token: by
/// its signed part without a read while that lasts and the route isn't
/// `fresh`, and otherwise by its secret's row, read with the user's record,
/// which renews the signed part when there is a delay to sign it with.
async fn user_credential(
    signing: &Signing<'_>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    method: AuthenticationMethod,
    secret: &str,
    signed: Option<&str>,
) -> Result<Admitted, Refused> {
    let cookie = method == AuthenticationMethod::BrowserSession;
    let invalid = Refused {
        clear: cookie,
        ..Refused::new(INVALID_CREDENTIALS)
    };
    let user = signing
        .identity
        .user
        .as_ref()
        .filter(|user| user.lookup.is_some());
    let Some(user) = user else {
        return Err(invalid);
    };
    let route = signing.route;
    let writes = route.method != jadpo_std::HttpMethod::Get;
    // A browser can't set a header on a socket, so a socket opened with
    // the session's cookie, and each of its messages, is held to its
    // `Origin` alone, as a write is, so another site can't open one in
    // the person's name (area 8, "A WebSocket stays signed in").
    let socket = route.socket;
    // What is kept of the credential as issued: an API token's verifier
    // is of its whole text, prefix and all.
    let prefix = bearer_prefix(method);
    let kept = if cookie {
        verifier(secret)
    } else {
        verifier(&format!("{prefix}{secret}"))
    };
    let now = ctx.now();
    let claims = signed
        .and_then(|signed| signing.open(method, signed, now))
        .filter(|claims| constant_eq(claims.verifier.as_bytes(), kept.as_bytes()));
    if let Some(claims) = &claims
        && !signing.fresh()
    {
        if cookie
            && writes
            && !csrf_holds(
                request,
                claims.csrf.as_deref(),
                signing.settings,
                signing.listed,
            )
        {
            return Err(Refused::new(CSRF_REJECTED));
        }
        if cookie && socket && !origin_holds(request, signing.settings, signing.listed) {
            return Err(Refused::new(CSRF_REJECTED));
        }
        let caller = caller_of(
            signing,
            user,
            PrincipalKind::User,
            &SqlValue::Uuid(claims.principal),
            &claims.subject,
            claims.row,
            claims.by.clone(),
        )?;
        return Ok(Admitted {
            browser: cookie,
            ..Admitted::new(caller)
        });
    }
    let row = look_up(ctx, user, &kept).await?;
    // An API token has no CSRF token, and never comes as the cookie; a
    // session never comes as a bearer.
    let Some((
        [
            SqlValue::Uuid(session),
            csrf,
            id,
            SqlValue::Bool(active),
            SqlValue::Timestamp(ends),
            way,
            strength,
            scopes,
        ],
        subject,
    )) = row.as_deref().and_then(|row| split_row::<8>(row, user))
    else {
        return Err(invalid);
    };
    let by = SignedInBy::of_row(Some(way), Some(strength), Some(scopes));
    let csrf = match (cookie, csrf) {
        (true, SqlValue::Text(csrf)) => Some(csrf.clone()),
        (false, SqlValue::Null(_)) => None,
        _ => return Err(invalid),
    };
    if !*active {
        return Err(Refused::new(USER_DISABLED));
    }
    if cookie && writes && !csrf_holds(request, csrf.as_deref(), signing.settings, signing.listed) {
        return Err(Refused::new(CSRF_REJECTED));
    }
    if cookie && socket && !origin_holds(request, signing.settings, signing.listed) {
        return Err(Refused::new(CSRF_REJECTED));
    }
    let caller = caller_of(
        signing,
        user,
        PrincipalKind::User,
        id,
        subject,
        Some(*session),
        by.clone(),
    )?;
    let mut admitted = Admitted {
        browser: cookie,
        ..Admitted::new(caller)
    };
    // A part still good needs no renewing on a `fresh` route.
    if claims.is_none()
        && let (Some((delay, key)), SqlValue::Uuid(principal)) = (signing.key(method), id)
    {
        let ends_ms = ends / 1000;
        let claims = Claims {
            method,
            row: Some(*session),
            verifier: kept,
            principal: *principal,
            subject: subject.to_vec(),
            expires: now.saturating_add(delay).min(ends_ms),
            csrf,
            by,
        };
        if let Some(payload) = claims.to_json() {
            let signed = key.sign(&payload);
            let value = format!("{secret}.{signed}");
            // A browser drops a cookie longer than it keeps, which would
            // sign the person out; a part that long, made by a large
            // subject kept as JSON, isn't given, so each request reads the
            // record instead (chunk N1b).
            admitted.reissued = if !cookie {
                Some(Reissued::Token(format!("{prefix}{value}")))
            } else if value.len() <= LONGEST_COOKIE_VALUE {
                Some(Reissued::Cookie {
                    value,
                    max_age: (ends_ms.saturating_sub(now) / 1000).max(0),
                })
            } else {
                None
            };
        }
    }
    Ok(admitted)
}

/// The service a `client_credentials` token acts as (area 8, "Client
/// credentials"), read with its record on every request, since the token
/// carries no signed part: none when no live token has it, or the app
/// ties no client to a service.
async fn service_token(
    signing: &Signing<'_>,
    ctx: &mut Ctx<'_>,
    token: &str,
) -> Result<Option<Admitted>, Refused> {
    let identity = signing.identity;
    let (Some(plan), Some(service)) = (
        identity
            .oauth
            .as_ref()
            .and_then(|oauth| oauth.service.as_ref()),
        identity.service.as_ref(),
    ) else {
        return Ok(None);
    };
    let database = ctx
        .beside(&identity.store)
        .ok_or_else(|| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    let rows = database
        .query_once(
            &plan.lookup,
            &[
                SqlValue::Text(verifier(token)),
                SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
            ],
        )
        .await
        .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let Some((
        [
            SqlValue::Uuid(_),
            id,
            SqlValue::Bool(active),
            SqlValue::Timestamp(_),
            SqlValue::Text(scopes),
        ],
        subject,
    )) = split_row::<5>(row, service)
    else {
        return Err(Refused::new(AUTHENTICATION_UNAVAILABLE));
    };
    if !*active {
        return Err(Refused::new(SERVICE_DISABLED));
    }
    // Narrowed to the scopes it asked for, as a person's token is to
    // those they approved.
    let by = SignedInBy {
        scopes: Some(scope_tokens(scopes)),
        ..SignedInBy::default()
    };
    let caller = caller_of(
        signing,
        service,
        PrincipalKind::Service,
        id,
        subject,
        None,
        by,
    )?;
    Ok(Some(Admitted::new(caller)))
}

/// Which client and endpoint a live MCP access token was issued to (area
/// 7, "Actions as tools for agents"), by its verifier: none for any other
/// session or token, which carries no resource.
pub(crate) const MCP_TOKEN: &str = "SELECT \"client_id\", \"resource\" FROM \"jadpo_sessions\" WHERE \"verifier\" = $1 AND \"resource\" IS NOT NULL AND \"ends_at\" > $2";

/// The person an MCP access token signs in at the endpoint `resource`
/// names, and the client it was issued to (area 7, "Actions as tools for
/// agents"), to call `route`, one of the endpoint's tools. The token
/// carries no signed part, so each call reads its row: a token issued for
/// another endpoint, or for the app's routes, is refused, as a token for
/// this one is everywhere else, since what is kept of a token is the
/// digest of its whole text, prefix and all.
pub(crate) async fn mcp_caller(
    app: &super::App<'_>,
    ctx: &mut Ctx<'_>,
    route: &RoutePlan,
    token: &str,
    resource: &str,
) -> Result<(Caller, [u8; 16]), Refused> {
    let invalid = || Refused::new(INVALID_CREDENTIALS);
    let rest = token
        .strip_prefix(jadpo_std::oauth::MCP_TOKEN_PREFIX)
        .ok_or_else(invalid)?;
    let identity = app.table.identity.as_ref().ok_or_else(invalid)?;
    let user = identity
        .user
        .as_ref()
        .filter(|user| user.lookup.is_some() && identity.oauth.is_some())
        .ok_or_else(invalid)?;
    if !is_token(rest) {
        return Err(invalid());
    }
    let kept = verifier(token);
    let database = ctx
        .beside(&user.store)
        .ok_or_else(|| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    let rows = database
        .query_once(
            MCP_TOKEN,
            &[
                SqlValue::Text(kept.clone()),
                SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
            ],
        )
        .await
        .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    let Some([SqlValue::Uuid(client), SqlValue::Text(issued_for)]) =
        rows.first().map(Vec::as_slice)
    else {
        return Err(invalid());
    };
    let client = *client;
    if !constant_eq(issued_for.as_bytes(), resource.as_bytes()) {
        return Err(invalid());
    }
    let row = look_up(ctx, user, &kept).await?;
    let Some((
        [
            SqlValue::Uuid(session),
            SqlValue::Null(_),
            id,
            SqlValue::Bool(active),
            _,
            way,
            strength,
            scopes,
        ],
        subject,
    )) = row.as_deref().and_then(|row| split_row::<8>(row, user))
    else {
        return Err(invalid());
    };
    if !*active {
        return Err(Refused::new(USER_DISABLED));
    }
    let by = SignedInBy::of_row(Some(way), Some(strength), Some(scopes));
    let started = ctx.started();
    let signing = Signing {
        identity,
        settings: started.auth(),
        route,
        json: app.json,
        listed: started.origins().of_api(route.api),
    };
    let caller = caller_of(
        &signing,
        user,
        PrincipalKind::User,
        id,
        subject,
        Some(*session),
        by,
    )?;
    Ok((caller, client))
}

/// What a user's bearer credential of `method` starts with: an API
/// token's `jadpo_token_`, or an OAuth access token's `jadpo_oauth_`.
fn bearer_prefix(method: AuthenticationMethod) -> &'static str {
    match method {
        AuthenticationMethod::OauthToken => jadpo_std::oauth::ACCESS_TOKEN_PREFIX,
        _ => API_TOKEN_PREFIX,
    }
}

/// A service signing in with a token `POST /auth/exchange` gave: by its
/// signed part, and on a `fresh` route by its key's row read with the
/// service's record. It can't be reissued: once it expires, the service
/// exchanges its key again.
async fn exchanged(
    signing: &Signing<'_>,
    ctx: &mut Ctx<'_>,
    signed: &str,
) -> Result<Admitted, Refused> {
    let method = AuthenticationMethod::ServiceKey;
    let service = signing
        .identity
        .service
        .as_ref()
        .filter(|service| service.lookup.is_some());
    let (Some(service), Some(claims)) = (service, signing.open(method, signed, ctx.now())) else {
        return Err(Refused::new(INVALID_CREDENTIALS));
    };
    if !signing.fresh() {
        let caller = caller_of(
            signing,
            service,
            PrincipalKind::Service,
            &SqlValue::Uuid(claims.principal),
            &claims.subject,
            None,
            SignedInBy::default(),
        )?;
        return Ok(Admitted::new(caller));
    }
    let row = look_up(ctx, service, &claims.verifier).await?;
    let Some(([SqlValue::Uuid(_), id, SqlValue::Bool(active), _], subject)) =
        row.as_deref().and_then(|row| split_row::<4>(row, service))
    else {
        return Err(Refused::new(INVALID_CREDENTIALS));
    };
    if !*active {
        return Err(Refused::new(SERVICE_DISABLED));
    }
    let caller = caller_of(
        signing,
        service,
        PrincipalKind::Service,
        id,
        subject,
        None,
        SignedInBy::default(),
    )?;
    Ok(Admitted::new(caller))
}

/// The row a credential's verifier finds, with its caller's record, in
/// one statement of its own: none when nothing live has it.
async fn look_up(
    ctx: &mut Ctx<'_>,
    plan: &PrincipalPlan,
    kept: &str,
) -> Result<Option<Vec<SqlValue>>, Refused> {
    let Some(lookup) = plan.lookup.as_deref() else {
        return Ok(None);
    };
    let Some(database) = ctx.beside(&plan.store) else {
        return Err(Refused::new(AUTHENTICATION_UNAVAILABLE));
    };
    // One statement of its own: nothing else reads with it.
    let rows = database
        .query_once(
            lookup,
            &[
                SqlValue::Text(kept.to_string()),
                SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
            ],
        )
        .await
        .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    Ok(rows.into_iter().next())
}

/// The caller a credential signed in, once the route accepts its kind,
/// signed in as `by` says: its subject read whole from its columns'
/// values, `subject` (chunk N1b).
fn caller_of(
    signing: &Signing<'_>,
    plan: &PrincipalPlan,
    kind: PrincipalKind,
    id: &SqlValue,
    subject: &[SqlValue],
    session: Option<[u8; 16]>,
    by: SignedInBy,
) -> Result<Caller, Refused> {
    if signing.route.caller.is_some_and(|wanted| wanted != kind) {
        return Err(Refused::new(NOT_PERMITTED));
    }
    let id = crate::from_sql(id, &jadpo_std::read::Column::Uuid)
        .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    let subject = subject_value(plan, subject, signing.json)
        .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
    Ok(Caller {
        key: format!("{} {id}", kind.name()),
        value: principal_of(kind, id, subject, by.multi_factor),
        session,
        sign_in: by.method,
        multi_factor: by.multi_factor,
        // An API token issued narrowed to some scopes (chunk 10.13b).
        scopes: by.scopes,
    })
}

/// A caller's row as a statement gives it: its `N` fixed columns, then its
/// subject's, exactly as many as `plan` keeps it in (chunk N1b); `None`
/// for a row of any other length.
fn split_row<'r, const N: usize>(
    row: &'r [SqlValue],
    plan: &PrincipalPlan,
) -> Option<(&'r [SqlValue; N], &'r [SqlValue])> {
    if row.len() != N + plan.subject_sql.len() {
        return None;
    }
    let (fixed, subject) = row.split_at(N);
    Some((fixed.try_into().ok()?, subject))
}

/// The subject its columns' values, `parts`, hold (area 8, "`subject:`";
/// chunk N1b): one column's value, a standard type made from its several,
/// or a value read from its JSON.
pub(crate) fn subject_value(
    plan: &PrincipalPlan,
    parts: &[SqlValue],
    json: crate::JsonCodecs<'_>,
) -> Result<Value, String> {
    if parts.len() != plan.subject_sql.len() {
        return Err("a subject without each of its columns".into());
    }
    crate::read::field_value(parts, std::slice::from_ref(&plan.column), 0, json)
}

/// `subject` laid out as its columns keep it, each sent as its type, as a
/// write keeps the field (chunk N1b); `None` for a value that isn't one.
pub(crate) fn subject_parts(
    plan: &PrincipalPlan,
    subject: &Value,
    json: crate::JsonCodecs<'_>,
) -> Option<Vec<SqlValue>> {
    if matches!(subject, Value::None) {
        return None;
    }
    let parts = match &plan.column {
        jadpo_std::read::Column::Json(number) => vec![json.write(*number, subject).ok()?],
        jadpo_std::read::Column::Compound { .. } => {
            let values = jadpo_value::standard::to_parts(subject)?;
            if values.len() != plan.subject_sql.len() {
                return None;
            }
            values
                .iter()
                .zip(&plan.subject_sql)
                .map(|(part, ty)| match part {
                    Value::None => Some(SqlValue::Null(*ty)),
                    part => crate::to_sql(part, *ty).ok(),
                })
                .collect::<Option<Vec<_>>>()?
        }
        _ => vec![crate::to_sql(subject, *plan.subject_sql.first()?).ok()?],
    };
    Some(parts)
}

/// A subject statement's parameters: the subject's first part as `$1`,
/// then `fixed`, then its other parts, as [`jadpo_sql::identity::subject_is`]
/// numbers them; each part `NULL` when there is no subject, so none is
/// found by it (chunk N1b).
pub(crate) fn subject_params<const N: usize>(
    plan: &PrincipalPlan,
    subject: Option<&[SqlValue]>,
    fixed: [SqlValue; N],
) -> Vec<SqlValue> {
    let parts: Vec<SqlValue> = match subject {
        Some(parts) => parts.to_vec(),
        None => plan
            .subject_sql
            .iter()
            .map(|ty| SqlValue::Null(*ty))
            .collect(),
    };
    let mut parts = parts.into_iter();
    let mut params = Vec::with_capacity(N + plan.subject_sql.len());
    params.extend(parts.next());
    params.extend(fixed);
    params.extend(parts);
    params
}

/// The longest session cookie's value a signed part is given in: well
/// within the 4,096 bytes of name, value and attributes every browser
/// keeps of a cookie (RFC 6265 §6.1).
const LONGEST_COOKIE_VALUE: usize = 3_584;

/// The credential an `Authorization` header carries: `Bearer <value>`,
/// the scheme in any case.
fn bearer(header: &str) -> Option<&str> {
    let (scheme, value) = header.trim().split_once(' ')?;
    let value = value.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !value.is_empty()).then_some(value)
}

/// The caller value code receives (area 8, question 2), with one factor.
pub fn principal(kind: PrincipalKind, id: Value, subject: Value) -> Value {
    principal_of(kind, id, subject, false)
}

/// The caller value code receives, its `strength` `multi_factor` when its
/// sign-in proved a second factor (chunk A10).
pub fn principal_of(kind: PrincipalKind, id: Value, subject: Value, multi_factor: bool) -> Value {
    let strength = if multi_factor {
        jadpo_std::AuthenticationStrength::MultiFactor
    } else {
        jadpo_std::AuthenticationStrength::Primary
    };
    Value::record(
        kind.type_name(),
        vec![
            ("id".into(), id),
            ("subject".into(), subject),
            (
                "strength".into(),
                Value::variant(
                    jadpo_std::AuthenticationStrength::NAME,
                    strength as u32,
                    strength.name(),
                    Vec::new(),
                ),
            ),
        ],
    )
}

/// A caller made from its record in a test, fixture or seed
/// (`Principal.user(user)`, area 8, question 10).
pub fn caller_from_record(
    plan: &PrincipalPlan,
    kind: PrincipalKind,
    record: &Value,
) -> Option<Value> {
    let Value::Record(fields) = record else {
        return None;
    };
    let id = fields.get("id")?.clone();
    let subject = fields.get(&plan.subject)?.clone();
    Some(principal(kind, id, subject))
}

/// Whether a write that came with the session's cookie may go ahead: its
/// `Origin` is the application's, and its `X-Jadpo-CSRF` is the session's
/// token, whose verifier is `csrf`. The application's origin is the one
/// a browser session's `origin:` configures, exactly (area 8, chosen in
/// chunk 5.1b); without one, the server's own, the one its `Host` header
/// names; or one the route's API lists, `listed` (area 7, "Calls from
/// another origin"; chunk F1).
fn csrf_holds(
    request: &Request,
    csrf: Option<&str>,
    settings: &AuthSettings,
    listed: &[String],
) -> bool {
    if !origin_holds(request, settings, listed) {
        return false;
    }
    let (Some(sent), Some(kept)) = (request.header(CSRF_HEADER), csrf) else {
        return false;
    };
    is_token(sent) && constant_eq(verifier(sent).as_bytes(), kept.as_bytes())
}

/// Whether `request`'s `Origin` is this site's: one its API lists in
/// `allowed_origins:`, the configured `origin:`, or, with none
/// configured, the server its `Host` names.
fn origin_holds(request: &Request, settings: &AuthSettings, listed: &[String]) -> bool {
    let Some(origin) = request.header("origin") else {
        return false;
    };
    super::cors::Origins::holds(listed, origin)
        || match settings.origin() {
            Some(configured) => signed::origin_of(origin).is_some_and(|sent| sent == configured),
            None => {
                let Some(host) = request.header("host") else {
                    return false;
                };
                origin
                    .split_once("://")
                    .is_some_and(|(_, authority)| authority.eq_ignore_ascii_case(host.trim()))
            }
        }
}

/// Whether a form came from a page of this site, which a browser says in
/// its `Origin`: what another site's page posts is refused (area 22,
/// "Buttons"). An app of its own has no site, and says nothing of one; every
/// browser does whenever it posts, so what says nothing came from none
/// (area 22, "Sending from an app").
pub(super) fn sent_from_here(request: &Request, settings: &AuthSettings) -> bool {
    let says = |name: &str| request.header(name).is_some();
    let by_app = super::data::asked(request).is_ok_and(|asks| asks.is_some())
        && !says("origin")
        && !says("sec-fetch-site");
    by_app || origin_holds(request, settings, &[])
}

/// `headers` without what has a browser keep a session or let go of one,
/// and whether any let go: an app keeps a token in place of the cookies.
pub(super) fn without_session(
    plan: Option<&IdentityPlan>,
    headers: &mut Vec<(String, String)>,
) -> bool {
    let Some(plan) = plan else {
        return false;
    };
    let (Some(cookie), Some(csrf)) = (plan.cookie.as_deref(), plan.csrf_cookie()) else {
        return false;
    };
    let mut ended = false;
    headers.retain(|(name, value)| {
        if !name.eq_ignore_ascii_case("set-cookie") {
            return true;
        }
        let (held, rest) = value.split_once('=').unwrap_or((value, ""));
        ended |= held == cookie && rest.starts_with(';');
        held != cookie && held != csrf
    });
    ended
}

/// The session's CSRF token as the browser keeps it, for a page to send
/// back with its forms.
pub(super) fn csrf_token<'r>(table: &RouteTable, request: &'r Request) -> Option<&'r str> {
    let cookie = table.identity.as_ref()?.csrf_cookie()?;
    match cookie_values(request, &cookie).as_slice() {
        [token] if is_token(token) => Some(token),
        _ => None,
    }
}

/// Compares in time that doesn't depend on where they differ.
pub(crate) fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Whether `text` could be a token the runtime made: 64 hexadecimal digits.
fn is_token(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What is kept of a token: its BLAKE3 digest, in hexadecimal.
pub fn verifier(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

/// 32 random bytes as 64 hexadecimal digits, never kept on a recording's
/// tape (chunk 5.5r2), so a recorded request holds no credential.
pub(crate) fn new_token(ctx: &mut Ctx<'_>) -> Option<String> {
    let mut bytes = [0u8; 32];
    if !ctx.secret_random_bytes(&mut bytes) {
        return None;
    }
    Some(token_text(&bytes))
}

/// A token's 32 random bytes as its text, in hexadecimal.
pub(crate) fn token_text(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn defect(ctx: &mut Ctx<'_>, what: &str, site: u32) -> Box<Fault> {
    ctx.fault(FaultKind::Defect(what.to_string()), site)
}

/// `sessions.start(user_id)` at site `site`: keeps a new session for the
/// user in the running action's transaction, for its route's response to
/// set the cookies once the action commits.
pub async fn start(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    user: &Value,
    site: u32,
) -> Stored {
    let Some(plan) = plan else {
        return Stored::Fault(defect(
            ctx,
            "a session started with nothing to sign in",
            site,
        ));
    };
    let (Some(token), Some(csrf), Some(id)) = (new_token(ctx), new_token(ctx), ctx.new_id()) else {
        return Stored::Fault(defect(ctx, "a session started with no randomness", site));
    };
    let Ok(user) = crate::to_sql(user, SqlType::Uuid) else {
        return Stored::Fault(defect(
            ctx,
            "a session started for a value that isn't an id",
            site,
        ));
    };
    let now = ctx.now();
    let params = [
        SqlValue::Uuid(id),
        user,
        SqlValue::Text(verifier(&token)),
        SqlValue::Text(verifier(&csrf)),
        SqlValue::Timestamp(now.saturating_mul(1000)),
        SqlValue::Timestamp(now.saturating_add(SESSION_LIFETIME_MS).saturating_mul(1000)),
        // Started by the app's own code, through no way Jadpo checked, so
        // no role that needs one counts for it (chunk A10).
        SqlValue::Null(SqlType::Text),
        SqlValue::Null(SqlType::Text),
    ];
    let store = plan.store.clone();
    let written = match ctx.transaction(&store).await {
        Ok(transaction) => transaction.execute(START, &params).await,
        Err(error) => Err(error),
    };
    if let Err(error) = written {
        return stopped(ctx, error, site);
    }
    ctx.session(SessionEffect::Start { token, csrf });
    Stored::Value(Value::Unit)
}

/// `sessions.end()` at site `site`: deletes the session the request came
/// with, in the running action's transaction, for its route's response to
/// clear the cookies. A request with no session ends none.
pub async fn end(ctx: &mut Ctx<'_>, plan: Option<&IdentityPlan>, site: u32) -> Stored {
    let Some(plan) = plan else {
        return Stored::Fault(defect(ctx, "a session ended with nothing to sign in", site));
    };
    if let Some(session) = ctx.caller().and_then(|caller| caller.session) {
        let store = plan.store.clone();
        let deleted = match ctx.transaction(&store).await {
            Ok(transaction) => transaction.execute(END, &[SqlValue::Uuid(session)]).await,
            Err(error) => Err(error),
        };
        if let Err(error) = deleted {
            return stopped(ctx, error, site);
        }
    }
    ctx.session(SessionEffect::End);
    Stored::Value(Value::Unit)
}

/// `sessions.issue_token(user_id)` at site `site`: keeps a new API token
/// for the user in the running action's transaction and gives it, the one
/// time anyone sees it. With `scopes:` (chunk 10.13b), `scopes` is the
/// list of scope-tokens it is narrowed to.
pub async fn issue_token(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    user: &Value,
    scopes: Option<&Value>,
    site: u32,
) -> Stored {
    let Some(plan) = plan else {
        return Stored::Fault(defect(ctx, "a token issued with nothing to sign in", site));
    };
    let (Some(token), Some(id)) = (new_token(ctx), ctx.new_id()) else {
        return Stored::Fault(defect(ctx, "a token issued with no randomness", site));
    };
    let Ok(user) = crate::to_sql(user, SqlType::Uuid) else {
        return Stored::Fault(defect(
            ctx,
            "a token issued for a value that isn't an id",
            site,
        ));
    };
    // The scope-tokens it is narrowed to, each once, as the check
    // allowed them.
    let scoped = match scopes {
        None => None,
        Some(Value::List(items)) => {
            let mut tokens: Vec<String> = Vec::new();
            for item in items.iter() {
                let Value::Text(token) = item else {
                    return Stored::Fault(defect(ctx, "a token's scope that isn't text", site));
                };
                if token.is_empty() || token.contains(' ') {
                    return Stored::Fault(defect(
                        ctx,
                        "a token's scope that isn't a scope-token",
                        site,
                    ));
                }
                if !tokens.iter().any(|held| held.as_str() == token.as_ref()) {
                    tokens.push(token.to_string());
                }
            }
            if tokens.is_empty() {
                return Stored::Fault(defect(ctx, "a token issued narrowed to no scope", site));
            }
            Some(tokens.join(" "))
        }
        Some(_) => {
            return Stored::Fault(defect(ctx, "a token's scopes that aren't a list", site));
        }
    };
    let token = format!("{API_TOKEN_PREFIX}{token}");
    let now = ctx.now();
    let mut params = vec![
        SqlValue::Uuid(id),
        user,
        SqlValue::Text(verifier(&token)),
        SqlValue::Null(SqlType::Text),
        SqlValue::Timestamp(now.saturating_mul(1000)),
        SqlValue::Timestamp(now.saturating_add(SESSION_LIFETIME_MS).saturating_mul(1000)),
        SqlValue::Null(SqlType::Text),
        SqlValue::Null(SqlType::Text),
    ];
    let statement = match scoped {
        Some(held) => {
            params.push(SqlValue::Text(held));
            ISSUE_SCOPED
        }
        None => START,
    };
    let store = plan.store.clone();
    if let Err(error) = execute(ctx, &store, statement, &params).await {
        return stopped(ctx, error, site);
    }
    ctx.issued();
    Stored::Value(Value::text(&token))
}

/// `Service.issue_key(service_id, expires_at)` at site `site`: keeps a new
/// key for the service in the running action's transaction and gives it,
/// the one time anyone sees it.
pub async fn issue_key(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    service: &Value,
    expires_at: &Value,
    site: u32,
) -> Stored {
    let Some(store) = plan.and_then(IdentityPlan::keys_store).map(str::to_string) else {
        return Stored::Fault(defect(ctx, "a key issued with no service keys", site));
    };
    let (Some(key), Some(id)) = (new_token(ctx), ctx.new_id()) else {
        return Stored::Fault(defect(ctx, "a key issued with no randomness", site));
    };
    let (Ok(service), Value::Instant(expires_at)) =
        (crate::to_sql(service, SqlType::Uuid), expires_at)
    else {
        return Stored::Fault(defect(
            ctx,
            "a key issued for values that aren't an id and a time",
            site,
        ));
    };
    let key = format!("{SERVICE_KEY_PREFIX}{key}");
    let params = vec![
        SqlValue::Uuid(id),
        service,
        SqlValue::Text(verifier(&key)),
        SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
        SqlValue::Timestamp(expires_at.saturating_mul(1000)),
    ];
    let gated = plan.and_then(|plan| plan.gated.issue_key.as_ref());
    let Some((statement, params)) = policed(ctx, ISSUE_KEY, gated, params) else {
        return Stored::Fault(unpoliced(ctx, site));
    };
    match execute(ctx, &store, &statement, &params).await {
        Ok(0) if gated.is_some() && !ctx.unpoliced() => {
            return Stored::Failed(ctx.fail(crate::read::not_permitted(), site));
        }
        Ok(_) => {}
        Err(error) => return stopped(ctx, error, site),
    }
    ctx.issued();
    Stored::Value(Value::text(&key))
}

/// `sessions.tokens(user_id)`, `sessions.browser_sessions(user_id)` or
/// `Service.keys(service_id)` at site `site`: the caller's tokens,
/// browser sessions or keys that haven't ended, oldest first, as
/// `IssuedToken`s (a browser session's too) or `IssuedKey`s.
pub async fn issued(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    held: Held,
    holder: &Value,
    site: u32,
) -> Stored {
    let keys = held == Held::Keys;
    let store = match (plan, keys) {
        (Some(plan), false) => Some(plan.store.clone()),
        (Some(plan), true) => plan.keys_store().map(str::to_string),
        (None, _) => None,
    };
    let Some(store) = store else {
        return Stored::Fault(defect(
            ctx,
            "tokens or keys listed with nothing to sign in",
            site,
        ));
    };
    let Ok(holder) = crate::to_sql(holder, SqlType::Uuid) else {
        return Stored::Fault(defect(
            ctx,
            "tokens or keys listed for a value that isn't an id",
            site,
        ));
    };
    let params = vec![holder, SqlValue::Timestamp(ctx.now().saturating_mul(1000))];
    let (statement, gated) = match held {
        Held::Keys => (KEYS, plan.and_then(|plan| plan.gated.keys.as_ref())),
        Held::Tokens => (
            if plan.is_some_and(|plan| plan.oauth.is_some()) {
                TOKENS_NO_CLIENT
            } else {
                TOKENS
            },
            plan.and_then(|plan| plan.gated.tokens.as_ref()),
        ),
        Held::Sessions => (
            BROWSER_SESSIONS,
            plan.and_then(|plan| plan.gated.browser_sessions.as_ref()),
        ),
    };
    let Some((statement, params)) = policed(ctx, statement, gated, params) else {
        return Stored::Fault(unpoliced(ctx, site));
    };
    let rows = match ctx.read_transaction(&store).await {
        Ok(transaction) => transaction.query(&statement, &params).await,
        Err(error) => Err(error),
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return stopped(ctx, error, site),
    };
    let ty = if keys { ISSUED_KEY } else { ISSUED_TOKEN };
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let mut fields = Vec::with_capacity(jadpo_std::http::ISSUED_TOKEN_FIELDS.len());
        for ((name, builtin), column) in jadpo_std::http::ISSUED_FIELDS.iter().zip(&row) {
            let read = if *builtin == jadpo_std::Builtin::Uuid {
                jadpo_std::read::Column::Uuid
            } else {
                jadpo_std::read::Column::Instant
            };
            match crate::from_sql(column, &read) {
                Ok(value) => fields.push(((*name).into(), value)),
                Err(error) => return Stored::Fault(defect(ctx, &error, site)),
            }
        }
        // A token's scopes, `none` when it isn't narrowed (chunk 10.13b).
        if !keys {
            let scopes = match row.get(jadpo_std::http::ISSUED_FIELDS.len()) {
                Some(SqlValue::Text(held)) => Value::list(
                    scope_tokens(held)
                        .into_iter()
                        .map(|token| Value::text(&token))
                        .collect(),
                ),
                _ => Value::None,
            };
            fields.push((jadpo_std::http::ISSUED_SCOPES.into(), scopes));
        }
        items.push(Value::record(ty, fields));
    }
    Stored::Value(Value::list(items))
}

/// A `GET` route that lists tokens or keys itself (area 8, "Listing from a
/// `GET` route"): `holder`'s, as `sessions.tokens` and
/// `Service.keys` list them in an action, in a boundary of its own as a
/// one-statement read at repeatable read, limited by the holder's record's
/// `read` grants like any query.
pub async fn list(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    held: Held,
    holder: &Value,
) -> Stored {
    let mut alone = Listing { plan, held, holder };
    match action(ctx, &mut alone).await {
        Outcome::Value(value) => Stored::Value(value),
        Outcome::Failed(failure) => Stored::Failed(failure),
        Outcome::Fault(fault) => Stored::Fault(fault),
        Outcome::Assertion(_) => Stored::Fault(ctx.fault(
            FaultKind::Defect("an assertion from a listing".into()),
            crate::Frame::ENTRY,
        )),
    }
}

/// The listing as its boundary's body.
struct Listing<'o> {
    plan: Option<&'o IdentityPlan>,
    held: Held,
    holder: &'o Value,
}

impl<'p> ActionBody<'p> for Listing<'_> {
    fn isolation(&self) -> Isolation {
        Isolation::RepeatableRead
    }

    fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
        Box::pin(async move {
            match issued(ctx, self.plan, self.held, self.holder, crate::Frame::ENTRY).await {
                Stored::Value(value) => Outcome::Value(value),
                Stored::Failed(failure) => Outcome::Failed(failure),
                Stored::Conflict { cause, .. } => Outcome::Failed(cause),
                Stored::Fault(fault) => Outcome::Fault(fault),
            }
        })
    }
}

/// `sessions.revoke_token(token_id)`,
/// `sessions.revoke_browser_session(session_id)` or
/// `Service.revoke_key(key_id)` at site `site`: deletes it in the running
/// action's transaction; an `id` nothing of that kind has deletes nothing.
pub async fn revoke(
    ctx: &mut Ctx<'_>,
    plan: Option<&IdentityPlan>,
    held: Held,
    id: &Value,
    site: u32,
) -> Stored {
    let keys = held == Held::Keys;
    let store = match (plan, keys) {
        (Some(plan), false) => Some(plan.store.clone()),
        (Some(plan), true) => plan.keys_store().map(str::to_string),
        (None, _) => None,
    };
    let Some(store) = store else {
        return Stored::Fault(defect(
            ctx,
            "a token or key revoked with nothing to sign in",
            site,
        ));
    };
    let Ok(id) = crate::to_sql(id, SqlType::Uuid) else {
        return Stored::Fault(defect(
            ctx,
            "a token or key revoked by a value that isn't an id",
            site,
        ));
    };
    let (statement, gated) = match held {
        Held::Keys => (
            REVOKE_KEY,
            plan.and_then(|plan| plan.gated.revoke_key.as_ref()),
        ),
        Held::Tokens => (
            if plan.is_some_and(|plan| plan.oauth.is_some()) {
                REVOKE_TOKEN_NO_CLIENT
            } else {
                REVOKE_TOKEN
            },
            plan.and_then(|plan| plan.gated.revoke_token.as_ref()),
        ),
        Held::Sessions => (
            REVOKE_BROWSER_SESSION,
            plan.and_then(|plan| plan.gated.revoke_browser_session.as_ref()),
        ),
    };
    let Some((statement, params)) = policed(ctx, statement, gated, vec![id]) else {
        return Stored::Fault(unpoliced(ctx, site));
    };
    if let Err(error) = execute(ctx, &store, &statement, &params).await {
        return stopped(ctx, error, site);
    }
    Stored::Value(Value::Unit)
}

/// A credential statement with the policy its holder's grants add (area
/// 9, question 8), and its parameters with the caller's after `own`; the
/// statement without policy only for a call a test makes without a
/// caller. A policed call whose plan has no policed statement runs
/// nothing: `None`, never the statement without policy.
pub(crate) fn policed(
    ctx: &Ctx<'_>,
    plain: &str,
    gated: Option<&jadpo_std::policy::Gated>,
    mut own: Vec<SqlValue>,
) -> Option<(String, Vec<SqlValue>)> {
    if ctx.unpoliced() {
        return Some((plain.to_string(), own));
    }
    let gated = gated?;
    for param in &gated.extra {
        own.push(match &param.source {
            jadpo_std::read::Source::Caller(part) => ctx.caller_param(*part),
            // A literal or a role, as the storage codec bound it (chunk
            // 5.5w3b).
            jadpo_std::read::Source::Stored(value)
            | jadpo_std::read::Source::StoredVariant(value) => value.clone(),
            _ => SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
        });
    }
    Some((gated.sql.clone(), own))
}

/// The fault a policed credential statement the plan has no policy for
/// is: a mistake in the plan, which refuses rather than runs unpoliced.
pub(crate) fn unpoliced(ctx: &mut Ctx<'_>, site: u32) -> Box<Fault> {
    defect(
        ctx,
        "a credential statement with no policy for a caller",
        site,
    )
}

/// Runs `statement` in the running action's transaction in `store`.
pub(crate) async fn execute(
    ctx: &mut Ctx<'_>,
    store: &str,
    statement: &str,
    params: &[SqlValue],
) -> Result<u64, StoreError> {
    ctx.transaction(store)
        .await?
        .execute(statement, params)
        .await
}

/// A store's refusal of a session's statement, as what the runtime raises.
pub(crate) fn stopped(ctx: &mut Ctx<'_>, error: StoreError, site: u32) -> Stored {
    match crate::read::refused(ctx, error, site) {
        Interrupt::Failed(failure) => Stored::Failed(failure),
        Interrupt::Fault(fault) => Stored::Fault(fault),
    }
}

/// The `Set-Cookie` headers a session effect's response carries: the
/// session's token, which scripts can't read, and its CSRF token, which
/// the application's own pages read to send back in `X-Jadpo-CSRF`.
pub(crate) fn set_cookies(plan: &IdentityPlan, effect: &SessionEffect) -> Vec<(String, String)> {
    set_cookies_for(plan, effect, SESSION_LIFETIME_MS)
}

/// [`set_cookies`] for a session lasting `lifetime_ms`: a provider's
/// that a role's requirement names lasts a day (chunk A10).
pub(crate) fn set_cookies_for(
    plan: &IdentityPlan,
    effect: &SessionEffect,
    lifetime_ms: i64,
) -> Vec<(String, String)> {
    let (Some(cookie), Some(csrf_cookie)) = (plan.cookie.as_deref(), plan.csrf_cookie()) else {
        return Vec::new();
    };
    let lifetime = lifetime_ms / 1000;
    let (token, csrf, age) = match effect {
        SessionEffect::Start { token, csrf } => (token.as_str(), csrf.as_str(), lifetime),
        SessionEffect::End => ("", "", 0),
    };
    vec![
        (
            "set-cookie".to_string(),
            format!("{cookie}={token}; Path=/; Max-Age={age}; HttpOnly; Secure; SameSite=Strict"),
        ),
        (
            "set-cookie".to_string(),
            format!("{csrf_cookie}={csrf}; Path=/; Max-Age={age}; Secure; SameSite=Strict"),
        ),
    ]
}

/// The headers a reissued credential goes back in: the session's cookie
/// with its new signed part, or `X-Jadpo-Token` with the API token to send
/// from now on.
pub(crate) fn renewal(plan: &IdentityPlan, reissued: &Reissued) -> Vec<(String, String)> {
    match reissued {
        Reissued::Cookie { value, max_age } => match plan.cookie.as_deref() {
            Some(cookie) => vec![(
                "set-cookie".to_string(),
                format!(
                    "{cookie}={value}; Path=/; Max-Age={max_age}; HttpOnly; Secure; SameSite=Strict"
                ),
            )],
            None => Vec::new(),
        },
        Reissued::Token(token) => vec![(jadpo_std::http::TOKEN_HEADER.to_string(), token.clone())],
    }
}

/// The response a refusal gives.
pub(crate) fn refusal(table: &RouteTable, refused: &Refused, request_id: &str) -> Response {
    let mut response = super::runtime_failure(refused.failure, request_id, None);
    if refused.clear
        && let Some(plan) = &table.identity
    {
        response
            .headers
            .extend(set_cookies(plan, &SessionEffect::End));
    }
    response
}

/// The headers a route test's request to route number `route` signs in
/// with as `caller` (area 13, `as:`): a real credential, kept in one
/// statement of its own and sent as a client sends it. A user signs in with a
/// browser session, its CSRF token and an `Origin` naming the server (the
/// configured origin when `origin:` gives one), when the route's API
/// accepts browser sessions; else, when it accepts external tokens, with
/// a token for the user's subject from the test's local issuer (area 8,
/// "External tokens in tests and `jadpo dev`"), which the request's
/// checks hold to the user's record as a provider's token is; and
/// otherwise with an API token; a service with a key, as
/// `Service.issue_key` issues one. Each is sent as a client first sends
/// it, without a signed part, so its first request reads the record as a
/// sign-in's does.
///
/// A user's session or token is kept as signed in through `by`'s way in
/// and strength (area 13, `sign_in:` and `strength:`; chunk A10): by
/// magic link with one factor unless the request says otherwise, lasting
/// as one started that way does.
///
/// A caller signs in once (chunk A11): the same caller's later requests in
/// the test, signed in the same way, send the credential its first one
/// did, as a browser keeps its cookie and a service its key, so a session
/// that has since ended is refused. An external token is the exception:
/// no session keeps it, so each request has a fresh one, as a client
/// refreshes its provider's token.
pub async fn test_credentials(
    ctx: &mut Ctx<'_>,
    app: &super::App<'_>,
    settings: &AuthSettings,
    route: u32,
    caller: &Value,
    by: &SignedInBy,
) -> Result<Vec<(String, String)>, Box<Fault>> {
    test_credentials_scoped(ctx, app, settings, route, caller, by, None).await
}

/// [`test_credentials`], with `scopes` (`scopes:`, area 9, "Scopes";
/// chunk N2): given, the user signs in with an external token from the
/// local issuer whose `scope` claim carries exactly those scope-tokens,
/// on a route whose API takes external tokens, whatever else it takes.
pub async fn test_credentials_scoped(
    ctx: &mut Ctx<'_>,
    app: &super::App<'_>,
    settings: &AuthSettings,
    route: u32,
    caller: &Value,
    by: &SignedInBy,
    scopes: Option<&[String]>,
) -> Result<Vec<(String, String)>, Box<Fault>> {
    let table = app.table;
    let site = 0;
    let Some(plan) = &table.identity else {
        return Err(defect(
            ctx,
            "a request signed in with nothing to sign in",
            site,
        ));
    };
    let (kind, id) = match caller {
        Value::Record(record) => (
            [PrincipalKind::User, PrincipalKind::Service]
                .into_iter()
                .find(|kind| *record.ty == *kind.type_name()),
            record.get("id").cloned(),
        ),
        _ => (None, None),
    };
    let (Some(kind), Some(id)) = (kind, id) else {
        return Err(defect(
            ctx,
            "a request signed in as a value that isn't a caller",
            site,
        ));
    };
    let Ok(id) = crate::to_sql(&id, SqlType::Uuid) else {
        return Err(defect(ctx, "a caller whose id isn't one", site));
    };
    let accepts = |method: AuthenticationMethod| {
        table
            .routes
            .get(route as usize)
            .and_then(|route| table.apis.get(route.api as usize))
            .is_some_and(|api| api.methods.contains(&method))
    };
    // A token narrowed to `scopes:` is an external token, which the
    // route's API must take (chunk N2).
    if let Some(scopes) = scopes {
        let external = plan
            .external_token
            .as_ref()
            .filter(|_| kind == PrincipalKind::User)
            .filter(|_| accepts(AuthenticationMethod::ExternalToken));
        let Some(external) = external else {
            return Err(defect(
                ctx,
                "a request with `scopes:` to a route whose API takes no external tokens",
                site,
            ));
        };
        return external_test_token(
            ctx,
            app,
            settings,
            external,
            caller,
            by.multi_factor,
            Some(scopes),
        );
    }
    // An API that takes external tokens and not browser sessions: a token
    // from the local issuer, and nothing kept. Narrowed by a way in that
    // declares scopes, it carries none unless the request gives
    // `scopes:`, so a test says what its token may do.
    if kind == PrincipalKind::User
        && !accepts(AuthenticationMethod::BrowserSession)
        && accepts(AuthenticationMethod::ExternalToken)
        && let Some(external) = &plan.external_token
    {
        return external_test_token(ctx, app, settings, external, caller, by.multi_factor, None);
    }
    let session = plan.cookie.clone().zip(plan.csrf_cookie()).filter(|_| {
        kind == PrincipalKind::User
            && (accepts(AuthenticationMethod::BrowserSession) || !plan.api_tokens)
    });
    // The credential this caller's earlier request signed in with, sent
    // again (chunk A11).
    let who = SignedInAs {
        kind,
        id: id.clone(),
        browser: session.is_some(),
        by: (kind == PrincipalKind::User).then(|| by.clone()),
    };
    if let Some(headers) = ctx.signed_in(&who) {
        return Ok(headers);
    }
    let (Some(token), Some(csrf), Some(row)) = (new_token(ctx), new_token(ctx), ctx.new_id())
    else {
        return Err(defect(ctx, "a request signed in with no randomness", site));
    };
    let now = ctx.now();
    let ends =
        |lifetime: i64| SqlValue::Timestamp(now.saturating_add(lifetime).saturating_mul(1000));
    let started = SqlValue::Timestamp(now.saturating_mul(1000));
    // A provider's session lasts as the provider's own sign-in makes it.
    let lifetime = plan
        .providers
        .as_ref()
        .and_then(|providers| {
            providers
                .providers
                .iter()
                .find(|provider| Some(&provider.name) == by.method.as_ref())
        })
        .map_or(SESSION_LIFETIME_MS, |provider| provider.session_ms);
    let [method, strength] = by.params();
    let (store, statement, params, headers) = match (kind, session) {
        (PrincipalKind::User, Some((cookie, csrf_cookie))) => (
            plan.store.clone(),
            START,
            vec![
                SqlValue::Uuid(row),
                id,
                SqlValue::Text(verifier(&token)),
                SqlValue::Text(verifier(&csrf)),
                started,
                ends(lifetime),
                method,
                strength,
            ],
            vec![
                (
                    "cookie".to_string(),
                    format!("{cookie}={token}; {csrf_cookie}={csrf}"),
                ),
                (CSRF_HEADER.to_string(), csrf),
                ("host".to_string(), TEST_HOST.to_string()),
                (
                    "origin".to_string(),
                    settings
                        .origin()
                        .map_or_else(|| format!("http://{TEST_HOST}"), str::to_string),
                ),
            ],
        ),
        (PrincipalKind::User, None) if plan.api_tokens => {
            let token = format!("{API_TOKEN_PREFIX}{token}");
            (
                plan.store.clone(),
                START,
                vec![
                    SqlValue::Uuid(row),
                    id,
                    SqlValue::Text(verifier(&token)),
                    SqlValue::Null(SqlType::Text),
                    started,
                    ends(lifetime),
                    method,
                    strength,
                ],
                vec![("authorization".to_string(), format!("Bearer {token}"))],
            )
        }
        (PrincipalKind::Service, _) if plan.keys_store().is_some() => {
            let key = format!("{SERVICE_KEY_PREFIX}{token}");
            (
                plan.keys_store().unwrap_or_default().to_string(),
                ISSUE_KEY,
                vec![
                    SqlValue::Uuid(row),
                    id,
                    SqlValue::Text(verifier(&key)),
                    started,
                    ends(TEST_KEY_LIFETIME_MS),
                ],
                vec![("authorization".to_string(), format!("Bearer {key}"))],
            )
        }
        _ => {
            return Err(defect(
                ctx,
                "a request signed in with nothing that signs this caller in",
                site,
            ));
        }
    };
    let unavailable = |ctx: &mut Ctx<'_>| {
        ctx.fault(
            FaultKind::Store("the store credentials are kept in couldn't be reached".into()),
            0,
        )
    };
    let Some(database) = ctx.beside(&store) else {
        return Err(unavailable(ctx));
    };
    if database.query_once(statement, &params).await.is_err() {
        return Err(unavailable(ctx));
    }
    ctx.keep_signed_in(who, headers.clone());
    Ok(headers)
}

/// Who a route test's request signed in, and how (chunk A11): a caller
/// by kind and id, on a browser session or by token or key, and for a
/// user, the way in and strength its request gave. A request matching
/// an earlier one sends that one's credential again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedInAs {
    kind: PrincipalKind,
    id: SqlValue,
    browser: bool,
    by: Option<SignedInBy>,
}

/// The `Authorization` header a route test's request signs `caller` in
/// with on an API that takes external tokens: a token for the subject its
/// record holds, written as a provider sends it, from the test host's
/// local issuer with the configured issuer and audience.
fn external_test_token(
    ctx: &mut Ctx<'_>,
    app: &super::App<'_>,
    settings: &AuthSettings,
    external: &jadpo_std::http::ExternalTokenPlan,
    caller: &Value,
    multi_factor: bool,
    scopes: Option<&[String]>,
) -> Result<Vec<(String, String)>, Box<Fault>> {
    let site = 0;
    let Some(configured) = settings.external() else {
        return Err(defect(
            ctx,
            "a request signed in with an external token, with no issuer or audience set",
            site,
        ));
    };
    let subject = match caller {
        Value::Record(record) => record.get("subject").cloned(),
        _ => None,
    };
    let subject = subject
        .and_then(|subject| super::external_token::subject_text(&app.json, external, &subject));
    let Some(subject) = subject else {
        return Err(defect(ctx, "a caller whose subject isn't one", site));
    };
    #[cfg(feature = "testing")]
    let token = {
        let now = ctx.now();
        ctx.host().local_issuer().and_then(|issuer| {
            issuer.token_scoped(
                configured.issuer(),
                configured.audience(),
                &subject,
                now,
                multi_factor,
                scopes,
            )
        })
    };
    // A deployable holds no local issuer, so signs no test in this way.
    #[cfg(not(feature = "testing"))]
    let token: Option<String> = {
        let _ = (configured, &subject, multi_factor, scopes);
        None
    };
    let Some(token) = token else {
        return Err(defect(
            ctx,
            "a request signed in with an external token outside a test: only a test's host has a local issuer",
            site,
        ));
    };
    Ok(vec![(
        "authorization".to_string(),
        format!("Bearer {token}"),
    )])
}

/// The server a route test's requests are sent to.
const TEST_HOST: &str = "route-test";

#[cfg(test)]
mod tests {
    use super::*;

    fn request(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "POST".into(),
            path: "/".into(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Request::default()
        }
    }

    #[test]
    fn a_bearer_credential_is_read_from_its_scheme_in_any_case() {
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer  abc "), Some("abc"));
        assert_eq!(bearer("Basic abc"), None);
        assert_eq!(bearer("Bearer"), None);
        assert_eq!(bearer("Bearer "), None);
    }

    #[test]
    fn a_cookie_is_read_by_name_each_time_it_is_sent() {
        let sent = request(&[
            ("Cookie", "theme=dark; todo_session=abc"),
            ("cookie", "todo_session=def"),
        ]);
        assert_eq!(cookie_values(&sent, "todo_session"), ["abc", "def"]);
        assert!(cookie_values(&sent, "todo").is_empty());
    }

    #[test]
    fn a_write_needs_the_servers_origin_and_the_sessions_csrf_token() {
        let token = "a".repeat(64);
        let kept = verifier(&token);
        let kept = Some(kept.as_str());
        let none = &AuthSettings::NONE;
        let good = request(&[
            ("host", "app.test"),
            ("origin", "https://app.test"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(csrf_holds(&good, kept, none, &[]));
        let elsewhere = request(&[
            ("host", "app.test"),
            ("origin", "https://evil.test"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(!csrf_holds(&elsewhere, kept, none, &[]));
        let no_token = request(&[("host", "app.test"), ("origin", "https://app.test")]);
        assert!(!csrf_holds(&no_token, kept, none, &[]));
        let wrong = request(&[
            ("host", "app.test"),
            ("origin", "https://app.test"),
            ("x-jadpo-csrf", &"b".repeat(64)),
        ]);
        assert!(!csrf_holds(&wrong, kept, none, &[]));
    }

    #[test]
    fn a_configured_origin_is_the_only_one_a_write_may_come_from() {
        let token = "a".repeat(64);
        let kept = verifier(&token);
        let kept = Some(kept.as_str());
        let plan = IdentityPlan {
            origin: Some("browser_origin".into()),
            passkeys: None,
            ..plan()
        };
        let values =
            crate::config::ConfigValues::for_test(&[("browser_origin", "https://app.example/")]);
        let settings = AuthSettings::read(Some(&plan), &values);
        // Behind a proxy, `Host` names the server inside; the origin is
        // the one configured.
        let configured = request(&[
            ("host", "10.0.0.5:8080"),
            ("origin", "https://app.example"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(csrf_holds(&configured, kept, &settings, &[]));
        let host_only = request(&[
            ("host", "10.0.0.5:8080"),
            ("origin", "http://10.0.0.5:8080"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(!csrf_holds(&host_only, kept, &settings, &[]));
        let foreign = request(&[
            ("host", "app.example"),
            ("origin", "https://evil.example"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(!csrf_holds(&foreign, kept, &settings, &[]));
        // An origin the route's API lists may write too (area 7, "Calls
        // from another origin"), with the session's token as ever.
        let listed = ["https://admin.app.example".to_string()];
        let sibling = request(&[
            ("host", "api.app.example"),
            ("origin", "https://admin.app.example"),
            ("x-jadpo-csrf", &token),
        ]);
        assert!(csrf_holds(&sibling, kept, &settings, &listed));
        assert!(!csrf_holds(&sibling, kept, &settings, &[]));
        assert!(!csrf_holds(&foreign, kept, &settings, &listed));
        let tokenless = request(&[
            ("host", "api.app.example"),
            ("origin", "https://admin.app.example"),
        ]);
        assert!(!csrf_holds(&tokenless, kept, &settings, &listed));
    }

    fn plan() -> IdentityPlan {
        IdentityPlan {
            store: "main".into(),
            signs_in: true,
            cookie: Some("todo_session".into()),
            api_tokens: false,
            external_token: None,
            user: None,
            service: None,
            gated: Default::default(),
            revocation_delay_ms: None,
            signing_keys: Vec::new(),
            origin: None,
            passkeys: None,
            magic_links: None,
            privacy: None,
            providers: None,
            grants: None,
            oauth: None,
        }
    }

    #[test]
    fn a_renewed_session_sets_its_cookie_and_a_renewed_token_its_header() {
        let plan = plan();
        let cookie = renewal(
            &plan,
            &Reissued::Cookie {
                value: "t.s".into(),
                max_age: 60,
            },
        );
        assert_eq!(
            cookie,
            [(
                "set-cookie".to_string(),
                "todo_session=t.s; Path=/; Max-Age=60; HttpOnly; Secure; SameSite=Strict"
                    .to_string()
            )]
        );
        let token = renewal(&plan, &Reissued::Token("jadpo_token_t.s".into()));
        assert_eq!(
            token,
            [("x-jadpo-token".to_string(), "jadpo_token_t.s".to_string())]
        );
    }

    #[test]
    fn a_secret_comes_with_or_without_its_signed_part() {
        let secret = "ab".repeat(32);
        assert_eq!(secret_and_signed(&secret), Some((secret.as_str(), None)));
        let both = format!("{secret}.x.y");
        assert_eq!(
            secret_and_signed(&both),
            Some((secret.as_str(), Some("x.y")))
        );
        assert_eq!(secret_and_signed("ab.x.y"), None);
    }

    #[test]
    fn a_session_sets_both_cookies_and_ending_it_clears_them() {
        let plan = plan();
        let set = set_cookies(
            &plan,
            &SessionEffect::Start {
                token: "t".into(),
                csrf: "c".into(),
            },
        );
        assert_eq!(
            set[0].1,
            "todo_session=t; Path=/; Max-Age=2592000; HttpOnly; Secure; SameSite=Strict"
        );
        assert_eq!(
            set[1].1,
            "todo_session_csrf=c; Path=/; Max-Age=2592000; Secure; SameSite=Strict"
        );
        let cleared = set_cookies(&plan, &SessionEffect::End);
        assert!(cleared.iter().all(|(_, value)| value.contains("Max-Age=0")));
    }
}
