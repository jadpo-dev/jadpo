//! Signing in through a provider (area 8, "Providers"; chunk A7b): the
//! two routes each `Driver.oidc` connection `sign_in: { providers: }`
//! names generates, which the runtime answers itself.
//!
//! - **`POST /auth/<name>/start`** needs an `Origin` naming the browser
//!   session's origin, takes `{ "return_to": "/path" }` or nothing, and
//!   answers with the provider's sign-in address. It keeps the sign-in in
//!   `jadpo_provider_sign_ins` by its `state`'s digest, bound to a cookie
//!   of 32 random bytes kept as their digest (`<cookie>_provider`,
//!   `SameSite=Lax` so it comes back on the provider's redirect, ten
//!   minutes). The PKCE verifier and the nonce are keyed BLAKE3 of that
//!   cookie and the `state`, so the table holds neither.
//! - **`GET /auth/<name>/callback`** takes the sign-in once by its `state`,
//!   checks the cookie and the time, exchanges the code at the provider's
//!   token endpoint with the verifier and the client secret, and checks
//!   the ID token: the provider's keys (fetched and cached as an external
//!   token's are), its exact issuer, the client ID as its audience (and
//!   `azp` when it names several), its times and the nonce. Only `sub`,
//!   `email`, `email_verified` and `name` are read, into `FirstSignIn`;
//!   none becomes an identity or a grant. The account finds its user only
//!   through its link, else `on_first_sign_in:` decides; the user must be
//!   active, and a browser session starts, answering `303` to `return_to`.
//! - **Every refusal of the callback** answers `303` to `return_to`, or
//!   `/` when the sign-in is unknown, with `?error=<code>` after it.
//!
//! - **A GitHub connection** (`Driver.github`, chunk N1) signs people in
//!   with OAuth 2.0 at GitHub's own fixed addresses: the start asks for
//!   `read:user user:email` with the same `state` and PKCE challenge and
//!   no nonce, since GitHub signs no ID token. The callback exchanges the
//!   code at `github.com` with the client secret and the verifier, then
//!   asks `api.github.com` for `/user` and `/user/emails` with the access
//!   token, once each. The subject is the account's numeric `id`, which
//!   never changes (its login can); the address is its primary one,
//!   verified only when GitHub says so; the name is its `name`. The access
//!   token is held only while the callback runs: never stored, logged or
//!   sent anywhere else. GitHub never says how the person signed in, so
//!   its sessions are `primary`.
//!
//! - **An app of its own** (area 22, "Signing in from an app"; chunk PG25)
//!   starts one too, and the provider's page opens in the phone's browser,
//!   which holds none of its cookies. The binding is given to the app in the
//!   cookie's place, and the `state` begins with [`APP`]. The browser that
//!   comes back with such a `state` is only led to the app, with what the
//!   provider said. The app then calls the callback itself with the binding,
//!   and is answered with an API token. So nothing read on the way, or kept
//!   in the browser's history, signs anyone in.
//!
//! In tests and `jadpo dev` the local issuer stands in for the provider:
//! its authorization and token endpoints are its own, answered in
//! process, and nothing is fetched.

use jadpo_std::http::{IdentityPlan, ProviderDriver, ProviderPlan, ProviderStep, ProvidersPlan};
use jadpo_value::Value;

use super::external_token::Endpoints;
use super::identity::{
    AUTHENTICATION_MISCONFIGURED, AUTHENTICATION_UNAVAILABLE, CSRF_REJECTED, Refused, START,
    USER_DISABLED, constant_eq, cookie_values, new_token, set_cookies_for, verifier,
};
use super::magic_links::{RETURN_INVALID, site_path};
use super::sign_in_events::{self, SignInEvent, Way};
use super::sign_in_links::{self, Arrival};
use super::signed::ProviderSettings;
use super::{App, Request, Response, runtime_failure};
use crate::Database as _;
use crate::ctx::SessionEffect;
use crate::{Ctx, Executor, SqlValue};

/// A sign-in through a provider that expired, was used, came back to
/// another browser, or that the provider refused or answered with an ID
/// token that doesn't check.
pub(crate) const PROVIDER_FAILED: (u16, &str, &str) = (
    401,
    jadpo_std::http::PROVIDER_FAILED,
    "The sign-in through the provider didn't work. Start again.",
);

/// How long a sign-in under way lasts: ten minutes, in milliseconds.
const SIGN_IN_MS: i64 = 600_000;

/// What the provider is asked for: the person's subject, address and
/// name, and nothing that acts for them.
const SCOPE: &str = "openid email profile";

/// What GitHub is asked for (chunk N1): the account's profile, to read
/// its ID and name, and its addresses, to read its primary one; neither
/// writes anything or reaches a repository.
const GITHUB_SCOPE: &str = "read:user user:email";

/// The version of GitHub's REST API its account and addresses are read
/// with.
const GITHUB_API_VERSION: &str = "2022-11-28";

/// The OpenID Connect `claims` parameter asking for the ID token's `amr`
/// (chunk A10): Google gives it to verified apps that ask, Microsoft
/// always.
const AMR_CLAIMS: &str = r#"{"id_token":{"amr":{"essential":true}}}"#;

/// Which claim of a provider's ID token names the company an account
/// belongs to (area 8, "Company accounts"; chunk A10), known from the
/// provider's exact issuer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Organisation {
    /// Google's `hd`, a Workspace account's domain, for
    /// `https://accounts.google.com`.
    HostedDomain,
    /// Microsoft's `tid`, the account's tenant, for
    /// `https://login.microsoftonline.com/<tenant>/v2.0`.
    Tenant,
}

impl Organisation {
    /// The claim `issuer`'s ID tokens name the company by; `None` for a
    /// provider whose tokens name none.
    pub(crate) fn of(issuer: &str) -> Option<Organisation> {
        match jadpo_std::http::organisation_claim(issuer)? {
            "hd" => Some(Organisation::HostedDomain),
            _ => Some(Organisation::Tenant),
        }
    }
}

/// Whether the request's host holds the local issuer (tests and `jadpo
/// dev`).
fn local_issuer(ctx: &mut Ctx<'_>) -> bool {
    #[cfg(feature = "testing")]
    {
        ctx.host().local_issuer().is_some()
    }
    #[cfg(not(feature = "testing"))]
    {
        let _ = ctx;
        false
    }
}

/// The most a token endpoint's answer may hold, and how long it may take.
const ANSWER_BYTES: usize = 65_536;
const EXCHANGE_MS: u64 = 3_000;

/// Keeps a sign-in under way: `$1` its `id`, `$2` the provider, `$3` the
/// `state`'s digest, `$4` the binding cookie's, `$5` where to go next and
/// `$6` when it expires.
pub(crate) const PUT: &str = "INSERT INTO \"jadpo_provider_sign_ins\" (\"id\", \"provider\", \"state\", \"binding\", \"return_to\", \"expires_at\") VALUES ($1, $2, $3, $4, $5, $6)";

/// Drops the sign-ins that expired before `$1`.
pub(crate) const SWEEP: &str = "DELETE FROM \"jadpo_provider_sign_ins\" WHERE \"expires_at\" <= $1";

/// Takes a sign-in once, by `$1` its `state`'s digest and `$2` its
/// provider: its binding cookie's digest, where to go next and when it
/// expires.
pub(crate) const TAKE: &str = "DELETE FROM \"jadpo_provider_sign_ins\" WHERE \"state\" = $1 AND \"provider\" = $2 RETURNING \"binding\", \"return_to\", \"expires_at\"";

/// What the `state` of a sign-in an app started begins with.
pub(crate) const APP: &str = "app-";

/// The cookie binding a sign-in to the browser that started it.
pub(crate) fn binding_cookie(plan: &IdentityPlan) -> Option<String> {
    plan.cookie
        .as_ref()
        .map(|cookie| format!("{cookie}_provider"))
}

/// The provider route `step` of the provider at `at`, answered.
pub(crate) async fn answer(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    at: u32,
    step: ProviderStep,
) -> Response {
    if step == ProviderStep::Callback
        && let Some(response) = super::sign_in_page::back_in_app(app, executor, request)
    {
        return response;
    }
    let mut response = match Site::of(app, executor, ctx, request, at) {
        Some(site) => match step {
            ProviderStep::Start => site.start(ctx, request).await,
            ProviderStep::Callback => site.callback(ctx, request).await,
        },
        None => Err(Stop::Fail(AUTHENTICATION_MISCONFIGURED)),
    }
    .unwrap_or_else(|stop| match stop {
        Stop::Fail(failure) => runtime_failure(failure, request_id, None),
        Stop::Redirect(response) => *response,
    });
    response
        .headers
        .push(("cache-control".to_string(), "no-store".to_string()));
    response
}

/// Why a route stops: a JSON failure (the start's), or the callback's
/// redirect saying why.
enum Stop {
    Fail((u16, &'static str, &'static str)),
    Redirect(Box<Response>),
}

/// What answering a provider's routes reads, as the program started.
struct Site<'a> {
    plan: &'a IdentityPlan,
    providers: &'a ProvidersPlan,
    provider: &'a ProviderPlan,
    settings: ProviderSettings,
    origin: String,
    cookie: String,
    executor: &'a dyn Executor,
    /// Whether an app asks, which keeps the binding and then a token.
    to_app: bool,
}

impl<'a> Site<'a> {
    fn of(
        app: &'a App<'_>,
        executor: &'a dyn Executor,
        ctx: &mut Ctx<'_>,
        request: &Request,
        at: u32,
    ) -> Option<Site<'a>> {
        let plan = app.table.identity.as_ref()?;
        let providers = plan.providers.as_ref()?;
        let provider = providers.providers.get(at as usize)?;
        let started = ctx.started();
        Some(Site {
            plan,
            providers,
            provider,
            settings: started.auth().provider(at)?.clone(),
            origin: started.auth().origin()?.to_string(),
            cookie: binding_cookie(plan)?,
            executor,
            to_app: plan.api_tokens && super::sign_in_page::by_app(request),
        })
    }

    /// The address the provider sends the browser back to.
    fn redirect_uri(&self) -> String {
        format!("{}/auth/{}/callback", self.origin, self.provider.name)
    }

    fn way(&self) -> Way {
        Way {
            name: self.provider.name.clone(),
            ordinal: self.provider.ordinal,
        }
    }

    async fn start(&self, ctx: &mut Ctx<'_>, request: &Request) -> Result<Response, Stop> {
        let from_here = if self.to_app {
            super::identity::sent_from_here(request, ctx.started().auth())
        } else {
            request.header("origin") == Some(self.origin.as_str())
        };
        if !from_here {
            return Err(Stop::Fail(CSRF_REJECTED));
        }
        let return_to = return_to(request)?;
        let now = ctx.now();
        let authorization = match &self.settings.keys {
            // GitHub's own address (chunk N1).
            None => jadpo_std::http::GITHUB_AUTHORIZE.to_string(),
            Some(keys) => {
                let endpoints = keys.endpoints(ctx.host(), now).await.map_err(Stop::Fail)?;
                let Endpoints {
                    authorization: Some(authorization),
                    ..
                } = endpoints
                else {
                    return Err(Stop::Fail(AUTHENTICATION_MISCONFIGURED));
                };
                authorization
            }
        };
        // `jadpo dev`'s local issuer sends the browser to its
        // account-chooser page for this provider (chunk A7c).
        #[cfg(feature = "testing")]
        let authorization = match ctx.host().local_issuer() {
            Some(local) => local.authorization(&self.provider.name),
            None => authorization,
        };
        let (Some(binding), Some(state), Some(id)) = (new_token(ctx), new_token(ctx), ctx.new_id())
        else {
            return Err(Stop::Fail(AUTHENTICATION_MISCONFIGURED));
        };
        let state = if self.to_app {
            format!("{APP}{state}")
        } else {
            state
        };
        let (pkce, nonce) = derived(&binding, &state);
        let challenge =
            jadpo_value::encoding::to_base64url(&jadpo_value::hash::sha256(pkce.as_bytes()));
        let unavailable = || Stop::Fail(AUTHENTICATION_UNAVAILABLE);
        let database = ctx.beside(&self.plan.store).ok_or_else(unavailable)?;
        let at = SqlValue::Timestamp(now.saturating_mul(1000));
        let mut transaction = database.begin().await.map_err(|_| unavailable())?;
        let kept = match transaction.execute(SWEEP, &[at]).await {
            Ok(_) => {
                transaction
                    .execute(
                        PUT,
                        &[
                            SqlValue::Uuid(id),
                            SqlValue::Text(self.provider.name.clone()),
                            SqlValue::Text(verifier(&state)),
                            SqlValue::Text(verifier(&binding)),
                            SqlValue::Text(return_to),
                            SqlValue::Timestamp(
                                now.saturating_add(SIGN_IN_MS).saturating_mul(1000),
                            ),
                        ],
                    )
                    .await
            }
            Err(error) => Err(error),
        };
        if kept.is_err() {
            let _ = transaction.rollback().await;
            return Err(unavailable());
        }
        transaction.commit().await.map_err(|_| unavailable())?;
        let redirect_uri = self.redirect_uri();
        let github = self.provider.driver == ProviderDriver::Github;
        let mut query = vec![
            ("response_type", "code"),
            ("client_id", self.settings.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("scope", if github { GITHUB_SCOPE } else { SCOPE }),
            ("state", state.as_str()),
        ];
        // GitHub signs no ID token, so has no nonce to carry (chunk N1).
        if !github {
            query.push(("nonce", nonce.as_str()));
        }
        query.extend([
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ]);
        // A role's requirement this provider can meet needs a second
        // factor, so the ID token is asked to say how the person signed
        // in, as RFC 8176's `amr` (chunk A10).
        if self.provider.asks_amr {
            query.push(("claims", AMR_CLAIMS));
        }
        // Google's account chooser offers only the company's accounts; the
        // ID token's `hd` is checked all the same.
        if let (Some(organisation), Some(Organisation::HostedDomain)) = (
            self.settings.organisation.as_deref(),
            self.settings
                .keys
                .as_ref()
                .and_then(|keys| Organisation::of(keys.issuer())),
        ) {
            query.push(("hd", organisation));
        }
        let separator = if authorization.contains('?') {
            '&'
        } else {
            '?'
        };
        let address = format!("{authorization}{separator}{}", form(&query));
        let mut body = String::from("{\"address\":");
        jadpo_value::json::write_string(&address, &mut body);
        let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
        if self.to_app {
            body.push_str(",\"binding\":");
            jadpo_value::json::write_string(&binding, &mut body);
        } else {
            headers.push((
                "set-cookie".to_string(),
                format!(
                    "{}={binding}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
                    self.cookie,
                    SIGN_IN_MS / 1000
                ),
            ));
        }
        body.push('}');
        Ok(Response {
            status: 200,
            headers,
            body: body.into_bytes(),
            ..Response::default()
        })
    }

    async fn callback(&self, ctx: &mut Ctx<'_>, request: &Request) -> Result<Response, Stop> {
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
            return Err(self.redirect("/", PROVIDER_FAILED));
        };
        // What an app started only it ends, and a browser only its own.
        if state.starts_with(APP) != self.to_app {
            return Err(self.redirect("/", PROVIDER_FAILED));
        }
        let now = ctx.now();
        let unavailable = |site: &Site<'_>, to: &str| site.redirect(to, AUTHENTICATION_UNAVAILABLE);
        let database = ctx
            .beside(&self.plan.store)
            .ok_or_else(|| unavailable(self, "/"))?;
        // Taken once, whatever comes of it.
        let rows = database
            .query_once(
                TAKE,
                &[
                    SqlValue::Text(verifier(&state)),
                    SqlValue::Text(self.provider.name.clone()),
                ],
            )
            .await
            .map_err(|_| unavailable(self, "/"))?;
        let Some(
            [
                SqlValue::Text(bound),
                SqlValue::Text(return_to),
                SqlValue::Timestamp(ends),
            ],
        ) = rows.first().map(Vec::as_slice)
        else {
            return Err(self.redirect("/", PROVIDER_FAILED));
        };
        let return_to = return_to.clone();
        let cookies = cookie_values(request, &self.cookie);
        let binding = match cookies.as_slice() {
            [binding] => *binding,
            _ => return Err(self.redirect(&return_to, PROVIDER_FAILED)),
        };
        if !constant_eq(verifier(binding).as_bytes(), bound.as_bytes())
            || *ends <= now.saturating_mul(1000)
            || one("error").is_some()
        {
            return Err(self.redirect(&return_to, PROVIDER_FAILED));
        }
        let Some(code) = one("code") else {
            return Err(self.redirect(&return_to, PROVIDER_FAILED));
        };
        let (pkce, nonce) = derived(binding, &state);
        let Some(keys) = &self.settings.keys else {
            // GitHub: the account from its API (chunk N1).
            let claims = self
                .github(ctx, &code, &pkce, now)
                .await
                .map_err(|failure| self.redirect(&return_to, failure))?;
            let user = self
                .user(ctx, &claims)
                .await
                .map_err(|refused| self.redirect(&return_to, refused.failure))?;
            return self.session(ctx, user, false, &return_to).await;
        };
        let token = self
            .exchange(ctx, keys, &code, &pkce, now)
            .await
            .map_err(|failure| self.redirect(&return_to, failure))?;
        let issuer = keys.issuer().to_string();
        let client_id = keys.audience().to_string();
        let claims = keys
            .verified(ctx.host(), now, &|keys: &[Value]| {
                id_token(&token, keys, &issuer, &client_id, &nonce, now)
            })
            .await
            .map_err(|failure| {
                let failure = if failure.1 == super::identity::INVALID_CREDENTIALS.1 {
                    PROVIDER_FAILED
                } else {
                    failure
                };
                self.redirect(&return_to, failure)
            })?;
        // A connection with `organisation:` signs in only that company's
        // accounts, and links no other (chunk A10).
        if let Some(wanted) = &self.settings.organisation {
            let local = cfg!(feature = "testing") && local_issuer(ctx);
            let held = match Organisation::of(&issuer) {
                Some(Organisation::HostedDomain) => claims.hosted_domain.as_deref(),
                Some(Organisation::Tenant) => claims.tenant.as_deref(),
                // The local issuer stands in for a provider whose issuer
                // nothing gave; it writes the account's company as both.
                None if local => claims.hosted_domain.as_deref(),
                None => return Err(self.redirect(&return_to, AUTHENTICATION_MISCONFIGURED)),
            };
            if held != Some(wanted.as_str()) {
                return Err(self.redirect(&return_to, super::magic_links::REFUSED));
            }
        }
        let user = self
            .user(ctx, &claims)
            .await
            .map_err(|refused| self.redirect(&return_to, refused.failure))?;
        self.session(ctx, user, claims.multi_factor, &return_to)
            .await
    }

    /// The ID token the provider gives for `code`: from the local
    /// issuer in process, else from its token endpoint, sent once.
    async fn exchange(
        &self,
        ctx: &mut Ctx<'_>,
        keys: &super::external_token::Settings,
        code: &str,
        pkce: &str,
        now: i64,
    ) -> Result<String, (u16, &'static str, &'static str)> {
        let redirect = self.redirect_uri();
        #[cfg(feature = "testing")]
        if let Some(local) = ctx.host().local_issuer() {
            return local
                .redeem(code, pkce, keys.audience(), &redirect, keys.issuer(), now)
                .ok_or(PROVIDER_FAILED);
        }
        let endpoints = keys.endpoints(ctx.host(), now).await?;
        let token_endpoint = endpoints.token.ok_or(AUTHENTICATION_MISCONFIGURED)?;
        let outbound = ctx.host().outbound().ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let body = form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect),
            ("client_id", keys.audience()),
            ("client_secret", &self.settings.secret),
            ("code_verifier", pkce),
        ]);
        let (status, bytes) = outbound
            .post_form(&token_endpoint, &body, ANSWER_BYTES, EXCHANGE_MS)
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        if status != 200 {
            return Err(PROVIDER_FAILED);
        }
        let document = jadpo_value::jwt::strict_document(&bytes).ok_or(PROVIDER_FAILED)?;
        document
            .get("id_token")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or(PROVIDER_FAILED)
    }

    /// What GitHub says of the account `code` signs in (chunk N1): the
    /// code exchanged at GitHub's token endpoint, sent once, with the
    /// client secret and the PKCE verifier, then the account's `/user` and
    /// `/user/emails` read with the access token it gives. The token is
    /// dropped when this returns. From the local issuer in process in a
    /// test or `jadpo dev`.
    async fn github(
        &self,
        ctx: &mut Ctx<'_>,
        code: &str,
        pkce: &str,
        now: i64,
    ) -> Result<IdClaims, (u16, &'static str, &'static str)> {
        let redirect = self.redirect_uri();
        #[cfg(feature = "testing")]
        if let Some(local) = ctx.host().local_issuer() {
            let account = local
                .redeem_account(code, pkce, &self.settings.client_id, &redirect, now)
                .ok_or(PROVIDER_FAILED)?;
            let address = account.email.filter(|address| jadpo_std::is_email(address));
            return Ok(IdClaims {
                subject: account.subject,
                address_verified: address.is_some() && account.email_verified,
                address,
                name: account.name.filter(|name| !name.trim().is_empty()),
                hosted_domain: None,
                tenant: None,
                multi_factor: false,
            });
        }
        #[cfg(not(feature = "testing"))]
        let _ = now;
        let outbound = ctx.host().outbound().ok_or(AUTHENTICATION_UNAVAILABLE)?;
        let body = form(&[
            ("client_id", self.settings.client_id.as_str()),
            ("client_secret", &self.settings.secret),
            ("code", code),
            ("redirect_uri", &redirect),
            ("code_verifier", pkce),
        ]);
        let (status, bytes) = outbound
            .post_form(
                jadpo_std::http::GITHUB_TOKEN,
                &body,
                ANSWER_BYTES,
                EXCHANGE_MS,
            )
            .await
            .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
        if status != 200 {
            return Err(github_refusal(status));
        }
        let access = github_access_token(&bytes).ok_or(PROVIDER_FAILED)?;
        let headers = [
            ("authorization", format!("Bearer {access}")),
            ("accept", "application/vnd.github+json".to_string()),
            ("user-agent", "Jadpo".to_string()),
            ("x-github-api-version", GITHUB_API_VERSION.to_string()),
        ];
        let ask = |url: &'static str| {
            let headers = &headers;
            async move {
                let (status, bytes) = outbound
                    .get_with(url, headers, ANSWER_BYTES, EXCHANGE_MS)
                    .await
                    .map_err(|_| AUTHENTICATION_UNAVAILABLE)?;
                if status != 200 {
                    return Err(github_refusal(status));
                }
                Ok(bytes)
            }
        };
        let user = ask(jadpo_std::http::GITHUB_USER).await?;
        let emails = ask(jadpo_std::http::GITHUB_EMAILS).await?;
        github_account(&user, &emails).ok_or(PROVIDER_FAILED)
    }

    /// The user the account signs in: through its link, else the one
    /// `on_first_sign_in:` gives; refused unless active.
    async fn user(
        &self,
        ctx: &mut Ctx<'_>,
        claims: &IdClaims,
    ) -> Result<([u8; 16], bool), Refused> {
        let first = &self.providers.first_sign_in;
        let user = self
            .plan
            .user
            .as_ref()
            .ok_or_else(|| Refused::new(AUTHENTICATION_MISCONFIGURED))?;
        // No subject field matches: each of its parts is `NULL`.
        let params = super::identity::subject_params(
            user,
            None,
            [
                SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
                SqlValue::Text(self.provider.name.clone()),
                SqlValue::Text(claims.subject.clone()),
            ],
        );
        let database = ctx
            .beside(&self.plan.store)
            .ok_or_else(|| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
        let rows = database
            .query_once(&first.lookup, &params)
            .await
            .map_err(|_| Refused::new(AUTHENTICATION_UNAVAILABLE))?;
        let (row, first_time) = match rows.into_iter().next() {
            Some(row) => (row, false),
            None => {
                let arrival = Arrival {
                    way: self.way(),
                    subject: &claims.subject,
                    address: claims.address.as_deref(),
                    address_verified: claims.address_verified,
                    name: claims.name.as_deref(),
                };
                sign_in_links::first(
                    ctx,
                    self.executor,
                    &self.plan.store,
                    first,
                    &params,
                    &arrival,
                    false,
                )
                .await?
            }
        };
        let [SqlValue::Uuid(user), SqlValue::Bool(active), ..] = row.as_slice() else {
            return Err(Refused::new(AUTHENTICATION_UNAVAILABLE));
        };
        if !active {
            return Err(Refused::new(USER_DISABLED));
        }
        Ok((*user, first_time))
    }

    /// Starts `user`'s browser session, with `SignedIn`, and sends the
    /// browser on to `return_to`.
    async fn session(
        &self,
        ctx: &mut Ctx<'_>,
        (user, first_time): ([u8; 16], bool),
        multi_factor: bool,
        return_to: &str,
    ) -> Result<Response, Stop> {
        let now = ctx.now();
        let (Some(token), Some(csrf), Some(session)) =
            (new_token(ctx), new_token(ctx), ctx.new_id())
        else {
            return Err(self.redirect(return_to, AUTHENTICATION_MISCONFIGURED));
        };
        let token = if self.to_app {
            format!("{}{token}", jadpo_std::http::API_TOKEN_PREFIX)
        } else {
            token
        };
        let unavailable = || self.redirect(return_to, AUTHENTICATION_UNAVAILABLE);
        let database = ctx.beside(&self.plan.store).ok_or_else(unavailable)?;
        let mut transaction = database.begin().await.map_err(|_| unavailable())?;
        let started = transaction
            .execute(
                START,
                &[
                    SqlValue::Uuid(session),
                    SqlValue::Uuid(user),
                    SqlValue::Text(verifier(&token)),
                    if self.to_app {
                        SqlValue::Null(jadpo_std::read::SqlType::Text)
                    } else {
                        SqlValue::Text(verifier(&csrf))
                    },
                    SqlValue::Timestamp(now.saturating_mul(1000)),
                    SqlValue::Timestamp(
                        now.saturating_add(self.provider.session_ms)
                            .saturating_mul(1000),
                    ),
                    SqlValue::Text(self.provider.name.clone()),
                    if multi_factor {
                        SqlValue::Text(
                            jadpo_std::AuthenticationStrength::MultiFactor
                                .name()
                                .to_string(),
                        )
                    } else {
                        SqlValue::Null(jadpo_std::read::SqlType::Text)
                    },
                ],
            )
            .await;
        if started.is_err() {
            let _ = transaction.rollback().await;
            return Err(unavailable());
        }
        let event = SignInEvent::SignedIn {
            user,
            method: self.way(),
            first_time,
        };
        sign_in_events::commit_with(ctx, self.executor, &self.plan.store, transaction, &[event])
            .await
            .map_err(|_| unavailable())?;
        if self.to_app {
            let body = serde_json::json!({ "token": token, "return_to": return_to });
            return Ok(Response {
                status: 200,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                body: body.to_string().into_bytes(),
                ..Response::default()
            });
        }
        let mut response = self.going(return_to, None);
        response.headers.extend(set_cookies_for(
            self.plan,
            &SessionEffect::Start { token, csrf },
            self.provider.session_ms,
        ));
        Ok(response)
    }

    /// A `303` to `to`, with the binding cookie cleared, and `failure`'s
    /// code after it as `?error=`.
    fn going(&self, to: &str, failure: Option<&str>) -> Response {
        let location = match failure {
            Some(code) => {
                let separator = if to.contains('?') { '&' } else { '?' };
                format!("{to}{separator}error={code}")
            }
            None => to.to_string(),
        };
        Response {
            status: 303,
            headers: vec![
                ("location".to_string(), location),
                (
                    "set-cookie".to_string(),
                    format!(
                        "{}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax",
                        self.cookie
                    ),
                ),
            ],
            code: failure.map(str::to_string),
            ..Response::default()
        }
    }

    fn redirect(&self, to: &str, failure: (u16, &'static str, &'static str)) -> Stop {
        Stop::Redirect(Box::new(self.going(to, Some(failure.1))))
    }
}

/// Where the person goes once signed in: the start's `return_to`, a path
/// on the site, or `/`. An empty body asks for `/`.
fn return_to(request: &Request) -> Result<String, Stop> {
    if request.body.iter().all(u8::is_ascii_whitespace) {
        return Ok("/".to_string());
    }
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
        return Err(Stop::Fail(super::BODY_NOT_JSON));
    }
    let Some(serde_json::Value::Object(document)) =
        jadpo_value::jwt::strict_document(&request.body)
    else {
        return Err(Stop::Fail(super::INVALID_REQUEST));
    };
    if document.keys().any(|key| key != "return_to") {
        return Err(Stop::Fail(super::INVALID_REQUEST));
    }
    match document.get("return_to") {
        None | Some(serde_json::Value::Null) => Ok("/".to_string()),
        Some(serde_json::Value::String(path)) if site_path(path) => Ok(path.clone()),
        Some(_) => Err(Stop::Fail(RETURN_INVALID)),
    }
}

/// The PKCE verifier and the nonce of the sign-in bound to `binding` with
/// `state`: keyed BLAKE3 of both, as unpadded Base64url, so a table that
/// holds only their digests can exchange nothing.
fn derived(binding: &str, state: &str) -> (String, String) {
    let key = blake3::derive_key("jadpo provider sign-in", binding.as_bytes());
    let part = |purpose: &str| {
        let mut hasher = blake3::Hasher::new_keyed(&key);
        hasher.update(purpose.as_bytes());
        hasher.update(&[0]);
        hasher.update(state.as_bytes());
        jadpo_value::encoding::to_base64url(hasher.finalize().as_bytes())
    };
    (part("pkce"), part("nonce"))
}

/// `pairs` as `application/x-www-form-urlencoded`.
fn form(pairs: &[(&str, &str)]) -> String {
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

/// Why GitHub's answer of `status` refuses a sign-in: GitHub couldn't
/// answer (a 5xx), or it refused what it was asked.
fn github_refusal(status: u16) -> (u16, &'static str, &'static str) {
    if status >= 500 {
        AUTHENTICATION_UNAVAILABLE
    } else {
        PROVIDER_FAILED
    }
}

/// The access token GitHub's token endpoint answers with, asked for JSON:
/// a bearer token of printable characters, at most 255 of them. Its
/// refusals (`bad_verification_code`, `incorrect_client_credentials`)
/// come as `error` with `200`, and give none.
fn github_access_token(bytes: &[u8]) -> Option<String> {
    let document = jadpo_value::jwt::strict_document(bytes)?;
    let document = document.as_object()?;
    if document.contains_key("error") {
        return None;
    }
    let token_type = document.get("token_type")?.as_str()?;
    if !token_type.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = document.get("access_token")?.as_str()?;
    (!token.is_empty() && token.len() <= 255 && token.bytes().all(|b| b.is_ascii_graphic()))
        .then(|| token.to_string())
}

/// What GitHub's `/user` and `/user/emails` say about the account (chunk
/// N1): its numeric `id` as the subject, its `name`, and its primary
/// address, verified only when GitHub says `verified: true`. Nothing else
/// is read: not its login, which can change, nor its organisations.
fn github_account(user: &[u8], emails: &[u8]) -> Option<IdClaims> {
    let user = jadpo_value::jwt::strict_document(user)?;
    let id = user.get("id")?.as_u64().filter(|id| *id > 0)?;
    let name = user
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string);
    let emails = jadpo_value::jwt::strict_document(emails)?;
    let primary = emails
        .as_array()?
        .iter()
        .find(|entry| entry.get("primary") == Some(&serde_json::Value::Bool(true)));
    let address = primary
        .and_then(|entry| entry.get("email"))
        .and_then(serde_json::Value::as_str)
        .filter(|address| jadpo_std::is_email(address))
        .map(str::to_string);
    let address_verified = address.is_some()
        && primary.and_then(|entry| entry.get("verified")) == Some(&serde_json::Value::Bool(true));
    Some(IdClaims {
        subject: id.to_string(),
        address,
        address_verified,
        name,
        hosted_domain: None,
        tenant: None,
        multi_factor: false,
    })
}

/// What an ID token says about the person, once it checks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct IdClaims {
    pub subject: String,
    /// Its `email`, when it is an address.
    pub address: Option<String>,
    /// Whether the provider says it verified that address.
    pub address_verified: bool,
    pub name: Option<String>,
    /// Its `hd` and `tid`: the company an account belongs to, by Google's
    /// claim and Microsoft's (chunk A10).
    pub hosted_domain: Option<String>,
    pub tenant: Option<String>,
    /// Whether its `amr` names a second factor.
    pub multi_factor: bool,
}

/// The claims of `token` once it checks against `keys`: signed by one,
/// from exactly `issuer`, for `client_id` (and `azp` naming it when it
/// names more than one audience, or names one at all), within its times,
/// and carrying `nonce`.
pub(crate) fn id_token(
    token: &str,
    keys: &[Value],
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now: i64,
) -> Result<IdClaims, jadpo_value::Fault> {
    let refused = || jadpo_value::Fault::Broke(jadpo_std::RuleKey::Malformed);
    if token.len() > jadpo_std::standard::security::JWT_MAX_LENGTH {
        return Err(refused());
    }
    let (_, members) =
        jadpo_value::jwt::verify_jwt_members(token, keys, Some(issuer), Some(client_id), now)?;
    let text = |name: &str| members.get(name).and_then(serde_json::Value::as_str);
    let audiences = match members.get("aud") {
        Some(serde_json::Value::Array(items)) => items.len(),
        _ => 1,
    };
    match text("azp") {
        Some(azp) if azp != client_id => return Err(refused()),
        None if audiences > 1 => return Err(refused()),
        _ => {}
    }
    match text("nonce") {
        Some(given) if constant_eq(given.as_bytes(), nonce.as_bytes()) => {}
        _ => return Err(refused()),
    }
    let subject = text("sub")
        .filter(|subject| !subject.is_empty() && subject.len() <= 255)
        .ok_or_else(refused)?
        .to_string();
    let address = text("email")
        .filter(|address| jadpo_std::is_email(address))
        .map(str::to_string);
    let address_verified =
        address.is_some() && members.get("email_verified") == Some(&serde_json::Value::Bool(true));
    let name = text("name")
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string);
    Ok(IdClaims {
        subject,
        address,
        address_verified,
        name,
        hosted_domain: text("hd").map(str::to_string),
        tenant: text("tid").map(str::to_string),
        multi_factor: super::external_token::second_factor(&super::external_token::amr(&members)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_value::crypto::{KeyRing, public_key, sign};
    use jadpo_value::encoding::to_base64url;

    const NOW: i64 = 1_800_000_000_000;
    const ISSUER: &str = "https://accounts.google.com";
    const CLIENT: &str = "desk.apps.googleusercontent.com";

    /// The nonce these tests' ID tokens carry: one a sign-in would make,
    /// from a binding cookie and a `state` of fresh random bytes.
    fn nonce() -> &'static str {
        static NONCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        NONCE.get_or_init(|| derived(&fresh_token(), &fresh_token()).1)
    }

    fn signer() -> KeyRing {
        KeyRing::from_signing_text("0123456789abcdef0123456789abcdef", None)
    }

    fn keys() -> Vec<Value> {
        vec![
            jadpo_value::jwt::read_jwk(&serde_json::json!({
                "kty":"OKP", "crv":"Ed25519", "kid":"current",
                "x":public_key(&signer()).expect("public key")
            }))
            .expect("a public JWK"),
        ]
    }

    fn token(claims: serde_json::Value) -> String {
        let header = r#"{"alg":"EdDSA","kid":"current"}"#;
        let body = format!(
            "{}.{}",
            to_base64url(header.as_bytes()),
            to_base64url(claims.to_string().as_bytes())
        );
        let signature = sign(body.as_bytes(), &signer()).expect("signed");
        format!("{body}.{}", to_base64url(&signature))
    }

    fn claims() -> serde_json::Value {
        serde_json::json!({
            "iss": ISSUER, "aud": CLIENT, "sub": "1098", "nonce": nonce(),
            "exp": NOW / 1000 + 300, "iat": NOW / 1000,
            "email": "ann@desk.example", "email_verified": true, "name": "Ann",
            "role": "administrator", "groups": ["staff-admins"],
        })
    }

    fn checked(claims: serde_json::Value) -> Option<IdClaims> {
        id_token(&token(claims), &keys(), ISSUER, CLIENT, nonce(), NOW).ok()
    }

    #[test]
    fn only_the_subject_address_and_name_cross_into_sign_in() {
        assert_eq!(
            checked(claims()),
            Some(IdClaims {
                subject: "1098".into(),
                address: Some("ann@desk.example".into()),
                address_verified: true,
                name: Some("Ann".into()),
                hosted_domain: None,
                tenant: None,
                multi_factor: false,
            })
        );
        // An address the provider doesn't say it verified is unverified,
        // as is one it says so of as text.
        let mut unverified = claims();
        unverified["email_verified"] = "true".into();
        assert!(checked(unverified).is_some_and(|claims| !claims.address_verified));
        let mut absent = claims();
        absent
            .as_object_mut()
            .expect("claims")
            .remove("email_verified");
        assert!(checked(absent).is_some_and(|claims| !claims.address_verified));
        // Something that isn't an address is no address at all.
        let mut odd = claims();
        odd["email"] = "not an address".into();
        assert!(checked(odd).is_some_and(|claims| claims.address.is_none()));
    }

    #[test]
    fn a_token_from_elsewhere_for_another_client_or_another_sign_in_is_refused() {
        let mut cases = Vec::new();
        let mut other_issuer = claims();
        other_issuer["iss"] = "https://accounts.google.com/".into();
        cases.push(other_issuer);
        let mut other_client = claims();
        other_client["aud"] = "someone-else".into();
        cases.push(other_client);
        let mut shared = claims();
        shared["aud"] = serde_json::json!([CLIENT, "someone-else"]);
        cases.push(shared);
        let mut wrong_party = claims();
        wrong_party["azp"] = "someone-else".into();
        cases.push(wrong_party);
        let mut replayed = claims();
        replayed["nonce"] = "another-sign-in".into();
        cases.push(replayed);
        let mut no_nonce = claims();
        no_nonce.as_object_mut().expect("claims").remove("nonce");
        cases.push(no_nonce);
        let mut expired = claims();
        expired["exp"] = (NOW / 1000 - 60).into();
        cases.push(expired);
        let mut no_subject = claims();
        no_subject["sub"] = "".into();
        cases.push(no_subject);
        for case in cases {
            assert!(checked(case.clone()).is_none(), "{case}");
        }
        // Several audiences hold when `azp` names this client.
        let mut named = claims();
        named["aud"] = serde_json::json!([CLIENT, "someone-else"]);
        named["azp"] = CLIENT.into();
        assert!(checked(named).is_some());
        // A token no key signed is refused.
        assert!(id_token(&token(claims()), &[], ISSUER, CLIENT, nonce(), NOW).is_err());
    }

    /// The company an account belongs to is read from Google's `hd` and
    /// Microsoft's `tid`, and a second factor from `amr` (chunk A10).
    #[test]
    fn the_company_and_a_second_factor_are_read_from_the_token() {
        let mut company = claims();
        company["hd"] = "desk.example".into();
        company["tid"] = "7f1d3a5e-8c2b-4f6a-9d0e-2b4c6a8e0f13".into();
        company["amr"] = serde_json::json!(["pwd", "mfa"]);
        let read = checked(company).expect("checks");
        assert_eq!(read.hosted_domain.as_deref(), Some("desk.example"));
        assert_eq!(
            read.tenant.as_deref(),
            Some("7f1d3a5e-8c2b-4f6a-9d0e-2b4c6a8e0f13")
        );
        assert!(read.multi_factor);
        for (amr, two) in [
            (serde_json::json!(["pwd"]), false),
            (serde_json::json!(["hwk"]), false),
            (serde_json::json!(["pwd", "otp"]), true),
            (serde_json::json!(["pin", "hwk"]), true),
            (serde_json::json!("mfa"), false),
        ] {
            let mut given = claims();
            given["amr"] = amr.clone();
            assert_eq!(checked(given).map(|c| c.multi_factor), Some(two), "{amr}");
        }
        assert_eq!(
            Organisation::of("https://accounts.google.com"),
            Some(Organisation::HostedDomain)
        );
        assert_eq!(
            Organisation::of(
                "https://login.microsoftonline.com/7f1d3a5e-8c2b-4f6a-9d0e-2b4c6a8e0f13/v2.0"
            ),
            Some(Organisation::Tenant)
        );
        assert_eq!(Organisation::of("https://accounts.google.com/"), None);
        assert_eq!(Organisation::of("https://id.example.com"), None);
    }

    /// GitHub's account (chunk N1): its numeric ID, never its login, its
    /// name, and its primary address, verified only when GitHub says so.
    #[test]
    fn a_github_account_is_its_id_name_and_primary_address() {
        let user = br#"{"login":"octocat","id":583231,"name":"The Octocat","email":"public@octo.example","site_admin":true}"#;
        let emails = br#"[{"email":"old@octo.example","primary":false,"verified":true,"visibility":null},{"email":"octocat@octo.example","primary":true,"verified":true,"visibility":"public"}]"#;
        assert_eq!(
            github_account(user, emails),
            Some(IdClaims {
                subject: "583231".into(),
                address: Some("octocat@octo.example".into()),
                address_verified: true,
                name: Some("The Octocat".into()),
                hosted_domain: None,
                tenant: None,
                multi_factor: false,
            })
        );
        // An address GitHub hasn't verified is unverified.
        let unverified = br#"[{"email":"octocat@octo.example","primary":true,"verified":false}]"#;
        assert!(github_account(user, unverified).is_some_and(|claims| !claims.address_verified));
        let as_text = br#"[{"email":"octocat@octo.example","primary":true,"verified":"true"}]"#;
        assert!(github_account(user, as_text).is_some_and(|claims| !claims.address_verified));
        // No primary address, or none at all, is no address.
        let none = br#"[{"email":"old@octo.example","primary":false,"verified":true}]"#;
        let read = github_account(user, none).expect("an account");
        assert_eq!((read.address, read.address_verified), (None, false));
        assert!(github_account(user, b"[]").is_some_and(|claims| claims.address.is_none()));
        // A blank or missing name is none.
        let unnamed = br#"{"login":"octocat","id":583231,"name":null}"#;
        assert!(github_account(unnamed, emails).is_some_and(|claims| claims.name.is_none()));
        // No ID, one that isn't a positive whole number, or a document that
        // isn't one, is no account.
        for user in [
            &br#"{"login":"octocat"}"#[..],
            br#"{"id":"583231"}"#,
            br#"{"id":0}"#,
            br#"{"id":-4}"#,
            br#"{"id":5.5}"#,
            br#"{"id":1,"id":2}"#,
            b"not JSON",
        ] {
            assert!(
                github_account(user, emails).is_none(),
                "{}",
                String::from_utf8_lossy(user)
            );
        }
        assert!(github_account(user, br#"{"email":"a@b.example"}"#).is_none());
    }

    /// GitHub's token endpoint, asked for JSON (chunk N1).
    #[test]
    fn githubs_access_token_is_a_bearer_token_or_nothing() {
        assert_eq!(
            github_access_token(
                br#"{"access_token":"gho_16C7e42F292c6912E7710c838347Ae178B4a","token_type":"bearer","scope":"read:user,user:email"}"#
            )
            .as_deref(),
            Some("gho_16C7e42F292c6912E7710c838347Ae178B4a")
        );
        for refused in [
            &br#"{"error":"bad_verification_code","error_description":"The code passed is incorrect or expired."}"#[..],
            br#"{"access_token":"gho_1","token_type":"bearer","error":"x"}"#,
            br#"{"access_token":"gho_1","token_type":"mac"}"#,
            br#"{"access_token":"gho_1"}"#,
            br#"{"access_token":"","token_type":"bearer"}"#,
            br#"{"access_token":"gho 1\r\nx-evil: 1","token_type":"bearer"}"#,
            br#"{"access_token":1,"token_type":"bearer"}"#,
            b"access_token=gho_1&token_type=bearer",
        ] {
            assert!(
                github_access_token(refused).is_none(),
                "{}",
                String::from_utf8_lossy(refused)
            );
        }
        assert_eq!(github_refusal(502), AUTHENTICATION_UNAVAILABLE);
        assert_eq!(github_refusal(401), PROVIDER_FAILED);
    }

    /// A binding cookie or a `state` as a sign-in makes one: 32 bytes from
    /// the platform's secure random source, the native host's, as text.
    fn fresh_token() -> String {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the platform's random source");
        super::super::identity::token_text(&bytes)
    }

    #[test]
    fn the_verifier_and_the_nonce_come_from_the_cookie_and_the_state() {
        let (binding, state) = (fresh_token(), fresh_token());
        let (pkce, nonce) = derived(&binding, &state);
        assert_eq!((pkce.clone(), nonce.clone()), derived(&binding, &state));
        assert_ne!(pkce, nonce);
        assert_ne!(derived(&fresh_token(), &state).0, pkce);
        assert_ne!(derived(&binding, &fresh_token()).1, nonce);
        // PKCE's verifier is 43 to 128 unreserved characters.
        assert_eq!(pkce.len(), 43);
        assert!(
            pkce.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
    }
}
