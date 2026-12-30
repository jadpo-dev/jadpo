//! Acting as an OAuth provider (area 8, "Acting as an OAuth provider"):
//! what `authentication { oauth_provider: }` declares, the routes the
//! runtime answers for it, and the names of what its operations give.
//! OAuth 2.1's authorization-code flow with PKCE, refresh tokens that
//! rotate, the `client_credentials` grant for a confidential client tied
//! to a service, RFC 7009's revocation, and OpenID Connect's ID tokens,
//! discovery document and key set; no implicit or password grants.

use crate::http::Authentication;

/// What an access token starts with, before its 64 hexadecimal digits.
pub const ACCESS_TOKEN_PREFIX: &str = "jadpo_oauth_";

/// What an access token for an MCP endpoint starts with, before its 64
/// hexadecimal digits (area 7, "Actions as tools for agents"): only the
/// endpoint it was issued for accepts it, and no route does.
pub const MCP_TOKEN_PREFIX: &str = "jadpo_mcp_";

/// What a refresh token starts with, before its 64 hexadecimal digits.
pub const REFRESH_TOKEN_PREFIX: &str = "jadpo_refresh_";

/// What a confidential client's secret starts with, before its 64
/// hexadecimal digits.
pub const CLIENT_SECRET_PREFIX: &str = "jadpo_client_secret_";

/// How long an access token lasts: an hour, in milliseconds.
pub const ACCESS_TOKEN_MS: i64 = 3_600_000;

/// How long a refresh token lasts: 30 days, in milliseconds. Each use
/// replaces it with a new one that lasts as long.
pub const REFRESH_TOKEN_MS: i64 = 30 * 24 * 3_600_000;

/// The grant a confidential client tied to a service record asks with, to
/// act as that service (RFC 6749 §4.4).
pub const CLIENT_CREDENTIALS: &str = "client_credentials";

/// How many clients one address may register a minute (area 8, "Clients
/// that register themselves").
pub const REGISTER_LIMIT: crate::http::RateLimit = crate::http::RateLimit {
    requests: 10,
    window_ms: 60_000,
};

/// How long an authorization request lasts, its code with it: ten
/// minutes, in milliseconds.
pub const REQUEST_MS: i64 = 600_000;

/// The scope-token that asks for an ID token (OpenID Connect Core §3.1.2.1),
/// which the runtime answers itself: no scope may be declared with it.
pub const OPENID: &str = "openid";

/// The failure a consent operation gives for a request that expired, was
/// used, or came from another browser.
pub const REQUEST_EXPIRED: &str = "oauth_request_expired";

/// The failure `OAuthClient.register` gives for an empty name, no
/// redirect URI, or one that isn't `https` or `http` on a loopback
/// address.
pub const CLIENT_INVALID: &str = "oauth_client_invalid";

/// What `oauth.request` gives: who asks, and for what.
pub const OAUTH_REQUEST: &str = "OAuthRequest";

/// One scope an `OAuthRequest` asks for: its scope-token and the
/// description the person is shown.
pub const OAUTH_REQUESTED_SCOPE: &str = "OAuthRequestedScope";

/// What `oauth.approve` and `oauth.deny` give: the address the browser
/// goes back to the client at.
pub const OAUTH_REDIRECT: &str = "OAuthRedirect";

/// What `OAuthClient.register` gives: the client's `client_id`, and a
/// confidential client's secret, shown once.
pub const REGISTERED_CLIENT: &str = "RegisteredClient";

/// What `OAuthClient.list` lists, never a secret.
pub const ISSUED_CLIENT: &str = "IssuedClient";

/// The cookie binding an authorization request to the browser that
/// started it, after the browser session's own.
pub const BINDING_SUFFIX: &str = "_oauth";

/// The routes the runtime answers in the first API that takes browser
/// sessions, each at an absolute path.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum OAuthStep {
    /// `GET /oauth/authorize`: checks the client's request, keeps it ten
    /// minutes and sends the browser to the app's consent page.
    Authorize,
    /// `POST /oauth/token`: the code traded for an access token, a refresh
    /// token and, when `openid` was asked for, an ID token; or a refresh
    /// token traded for the next two (RFC 6749 §§4.1.3, 6), form-encoded.
    Token,
    /// `POST /oauth/revoke`: an access or refresh token ended by the client
    /// it was given to (RFC 7009), form-encoded.
    Revoke,
    /// `GET /oauth/jwks`: the public key ID tokens are signed with.
    Jwks,
    /// `GET /.well-known/openid-configuration` (OpenID Connect Discovery).
    OpenIdConfiguration,
    /// `GET /.well-known/oauth-authorization-server` (RFC 8414), which MCP
    /// clients read.
    ServerMetadata,
    /// `POST /oauth/register`: a public client registering itself (RFC
    /// 7591), answered only while the app serves tools (area 8, "Clients
    /// that register themselves").
    Register,
}

impl OAuthStep {
    pub const ALL: [OAuthStep; 6] = [
        OAuthStep::Authorize,
        OAuthStep::Token,
        OAuthStep::Revoke,
        OAuthStep::Jwks,
        OAuthStep::OpenIdConfiguration,
        OAuthStep::ServerMetadata,
    ];

    /// The steps an app answers: [`OAuthStep::ALL`], and the registration
    /// endpoint while it serves tools.
    pub fn served(register: bool) -> Vec<OAuthStep> {
        let mut out = OAuthStep::ALL.to_vec();
        if register {
            out.push(OAuthStep::Register);
        }
        out
    }

    pub fn method(self) -> crate::HttpMethod {
        match self {
            OAuthStep::Token | OAuthStep::Revoke | OAuthStep::Register => crate::HttpMethod::Post,
            _ => crate::HttpMethod::Get,
        }
    }

    /// Its full path's segments.
    pub fn segments(self) -> Vec<String> {
        let (first, second) = match self {
            OAuthStep::Authorize => ("oauth", "authorize"),
            OAuthStep::Token => ("oauth", "token"),
            OAuthStep::Revoke => ("oauth", "revoke"),
            OAuthStep::Jwks => ("oauth", "jwks"),
            OAuthStep::OpenIdConfiguration => (".well-known", "openid-configuration"),
            OAuthStep::ServerMetadata => (".well-known", "oauth-authorization-server"),
            OAuthStep::Register => ("oauth", "register"),
        };
        vec![first.to_string(), second.to_string()]
    }

    /// `/oauth/authorize`.
    pub fn path(self) -> String {
        self.segments()
            .iter()
            .map(|segment| format!("/{segment}"))
            .collect()
    }

    /// Each is open to anyone: a client is no caller the app signs in, and
    /// the authorization request is bound to its browser by a cookie.
    pub fn authentication(self) -> Authentication {
        Authentication::Public
    }

    /// The status a route plan records; the authorization answers `303`
    /// ([`OAuthStep::code`]), which no route of the app's can.
    pub fn status(self) -> crate::SuccessStatus {
        crate::SuccessStatus::Ok
    }

    /// The status it answers with when it succeeds.
    pub fn code(self) -> u16 {
        match self {
            OAuthStep::Authorize => 303,
            OAuthStep::Register => 201,
            _ => 200,
        }
    }

    /// What `jadpo routes` and the API record say it runs.
    pub fn label(self) -> &'static str {
        match self {
            OAuthStep::Authorize => "OAuth authorization",
            OAuthStep::Token => "OAuth token endpoint",
            OAuthStep::Revoke => "OAuth revocation endpoint",
            OAuthStep::Jwks => "OAuth key set",
            OAuthStep::OpenIdConfiguration => "OpenID Connect discovery document",
            OAuthStep::ServerMetadata => "OAuth server metadata",
            OAuthStep::Register => "OAuth client registration",
        }
    }
}

/// `authentication { oauth_provider: }`, as the runtime answers it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct OAuthProviderPlan {
    /// The `Url` setting `issuer:` reads: what ID tokens name as `iss`,
    /// and where the discovery document says each endpoint is.
    pub issuer: String,
    /// The consent page's path on the browser session's origin.
    pub consent: String,
    /// Each declared scope, in the order written.
    pub scopes: Vec<OAuthScopePlan>,
    /// How a client tied to a service record acts as it (area 8, "Client
    /// credentials"): only when the app declares a service, kept in the
    /// user entity's store.
    #[serde(default)]
    pub service: Option<OAuthServicePlan>,
}

/// What the `client_credentials` grant reads and writes, built from the
/// principal's service entity.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct OAuthServicePlan {
    /// How a client-credentials token finds its service, `$1` the token's
    /// verifier and `$2` the time now: one row of the token's `id`, the
    /// service's `id`, whether its `active:` holds, when the token ends,
    /// its scope-tokens, and the subject's columns; none when no live
    /// token or visible record has it.
    pub lookup: String,
    /// The service record a client is tied to, `$1` its `id` and `$2` the
    /// time now: its `id` and whether its `active:` holds, as the grant
    /// checks before it gives a token.
    pub check: String,
    /// `OAuthClient.register(..., service:)` for a service the caller may
    /// update, `$1` to `$6` the client's `id`, name, redirect URIs,
    /// secret's verifier, when it was registered and the service, as
    /// issuing the service a key is; `None` when nothing declares what it
    /// needs.
    #[serde(default)]
    pub register: Option<crate::policy::Gated>,
}

/// One scope `oauth_provider: { scopes: }` declares.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct OAuthScopePlan {
    /// The name policy gives it: `todos_read`.
    pub name: String,
    /// Its scope-token: `todos:read`.
    pub token: String,
    /// What the person is shown on the consent page.
    pub description: String,
}

/// Whether `uri` may be a client's redirect URI: an absolute `https`
/// address, or `http` on a loopback address with any port (RFC 8252
/// §7.3), with no fragment.
pub fn redirect_allowed(uri: &str) -> bool {
    if uri.contains('#') || uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = uri.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    match scheme {
        "https" => true,
        "http" => {
            let host = match authority.strip_prefix('[') {
                Some(inner) => inner.split(']').next().unwrap_or_default(),
                None => authority.split(':').next().unwrap_or_default(),
            };
            host == "127.0.0.1" || host == "::1" || host == "localhost"
        }
        _ => false,
    }
}

/// The host a browser sent to `uri`, a redirect URI
/// [`redirect_allowed`] took, reaches: what `OAuthRequest.redirect_host`
/// shows the person, so a lookalike stands out. Without its port, and an
/// IPv6 address without its brackets; a name percent-decoded, in lower
/// case and with each label beyond ASCII as its A-label
/// (`xn--ggle-55da.example`), as UTS 46 gives it and a browser looks it up.
/// A `\` ends the authority, as it does in a browser.
pub fn redirect_host(uri: &str) -> String {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '\\']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(inner) => {
            return inner
                .split(']')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
        }
        None => authority.split(':').next().unwrap_or_default(),
    };
    let decoded = percent_decoded(host).unwrap_or_else(|| host.to_string());
    idna::domain_to_ascii(&decoded).unwrap_or_else(|_| decoded.to_ascii_lowercase())
}

/// `text` with each `%` and two hexadecimal digits as the byte they name;
/// `None` when the bytes aren't UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let named = (byte == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match named {
            Some(named) => {
                out.push(named);
                at += 3;
            }
            None => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_host_is_the_host_a_browser_reaches() {
        for (uri, host) in [
            ("http://127.0.0.1:8765/callback", "127.0.0.1"),
            ("http://[::1]:8080/cb", "::1"),
            ("http://localhost:3000/cb", "localhost"),
            ("https://client.example/callback", "client.example"),
            (
                "https://Desktop.Client.Example:8443/cb?x=1",
                "desktop.client.example",
            ),
            ("https://client.example?x=1", "client.example"),
            // A lookalike shows as the A-label it is looked up by.
            (
                "https://g\u{043e}\u{043e}gle.example/cb",
                "xn--ggle-55da.example",
            ),
            (
                "https://g%D0%BE%D0%BEgle.example/cb",
                "xn--ggle-55da.example",
            ),
            (
                "https://client.example\\.attacker.example/cb",
                "client.example",
            ),
        ] {
            assert!(redirect_allowed(uri), "{uri}");
            assert_eq!(redirect_host(uri), host, "{uri}");
        }
    }

    #[test]
    fn a_redirect_is_https_or_http_on_a_loopback_address() {
        for good in [
            "https://client.example/callback",
            "https://client.example:8443/cb?x=1",
            "http://127.0.0.1:53123/callback",
            "http://[::1]:8080/cb",
            "http://localhost:3000/cb",
        ] {
            assert!(redirect_allowed(good), "{good}");
        }
        for bad in [
            "http://client.example/callback",
            "https://client.example/cb#fragment",
            "ftp://client.example/",
            "https://",
            "client.example/callback",
            "https://user@client.example/",
            "http://127.0.0.1.example/cb",
        ] {
            assert!(!redirect_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn each_step_has_its_own_path() {
        let served = OAuthStep::served(true);
        let mut paths: Vec<String> = served.iter().map(|step| step.path()).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), served.len());
        assert_eq!(OAuthStep::Register.path(), "/oauth/register");
        assert!(!OAuthStep::served(false).contains(&OAuthStep::Register));
        assert_eq!(OAuthStep::Token.path(), "/oauth/token");
        assert_eq!(OAuthStep::Revoke.path(), "/oauth/revoke");
        assert_eq!(OAuthStep::Revoke.method(), crate::HttpMethod::Post);
    }
}
