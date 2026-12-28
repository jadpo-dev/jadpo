//! Calls from another origin (area 7, "Calls from another origin"; chunk
//! F1): the CORS headers an API that lists origins in `allowed_origins:`
//! sends, natively and on Workers alike, since both answer through this
//! component.
//!
//! - A request whose `Origin` an API lists gets `Access-Control-Allow-Origin`
//!   naming it, never `*`, `Access-Control-Allow-Credentials: true` when
//!   the API accepts browser sessions, and the headers a page reads
//!   exposed. Its preflight, the 204 any `OPTIONS` gets, adds the methods
//!   its `Allow` names, the headers asked for and how long to keep it.
//! - Any other origin gets no CORS headers, and the answer it would have
//!   had: the check is the browser's.
//! - Every response of an API that lists origins carries `Vary: Origin`.
//! - A page on another origin can't read the API's CSRF cookie, so a
//!   response to a listed origin on an API that accepts browser sessions
//!   carries the session's CSRF token in `X-Jadpo-CSRF` (area 8,
//!   "`browser_session`").
//!
//! A request's API is its route's, else the one whose prefix is the
//! longest its path starts with; a store of files' signed addresses answer
//! to an origin any API lists; health, webhooks and the erasure log send
//! none.

use jadpo_std::AuthenticationMethod;
use jadpo_std::http::{AllowedOrigin, ApiPlan, CSRF_HEADER};

use super::trie::Found;
use super::{App, Request, Response};
use crate::config::ConfigValues;

/// What a page on a listed origin may read of a response, beyond what
/// CORS always lets it: the headers Jadpo itself sends.
pub const EXPOSED: &str = "x-request-id, x-jadpo-token, x-jadpo-csrf, jadpo-revision, retry-after, ratelimit, ratelimit-policy, location";

/// How long a browser keeps a preflight's answer, in seconds.
pub const MAX_AGE: &str = "600";

/// Each API's origins, as the program started with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origins {
    /// By API number: each origin as a browser's `Origin` header writes
    /// it. A setting with no value lists nothing.
    apis: Vec<Vec<String>>,
}

impl Origins {
    /// What `apis` list, their settings given `values`.
    pub fn read(apis: &[ApiPlan], values: &ConfigValues) -> Origins {
        Origins {
            apis: apis
                .iter()
                .map(|api| {
                    let mut listed: Vec<String> = Vec::new();
                    for origin in &api.origins {
                        let origin = match origin {
                            AllowedOrigin::Setting(name) => {
                                values.text(name).and_then(super::signed::origin_of)
                            }
                            AllowedOrigin::Fixed(origin) => Some(origin.clone()),
                        };
                        if let Some(origin) = origin
                            && !listed.contains(&origin)
                        {
                            listed.push(origin);
                        }
                    }
                    listed
                })
                .collect(),
        }
    }

    /// Whether no API lists an origin, so no response carries a CORS
    /// header.
    pub fn is_empty(&self) -> bool {
        self.apis.iter().all(Vec::is_empty)
    }

    /// The origins API `api` lists.
    pub fn of_api(&self, api: u32) -> &[String] {
        self.apis.get(api as usize).map_or(&[], Vec::as_slice)
    }

    /// Whether `origin` is one any API lists.
    fn any(&self, origin: &str) -> bool {
        self.apis.iter().flatten().any(|listed| listed == origin)
    }

    /// Whether `sent`, a request's `Origin`, is one `listed` holds: as a
    /// browser writes an origin, in lower case and without a default port.
    pub fn holds(listed: &[String], sent: &str) -> bool {
        super::signed::origin_of(sent).is_some_and(|sent| listed.contains(&sent))
    }
}

/// Which origins a request's answer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// None: no API lists an origin, or the path is the runtime's own.
    None,
    /// The API by number.
    Api(u32),
    /// A store of files' signed address, which answers to any API's.
    Files,
}

/// The scope of `request`, found before it is answered.
pub(crate) fn scope(app: &App<'_>, origins: &Origins, request: &Request) -> Scope {
    if origins.is_empty() {
        return Scope::None;
    }
    if super::downloads::path(request).is_some() || super::uploads::path(request).is_some() {
        return Scope::Files;
    }
    match app.routes.find(&request.method, &request.path) {
        // No other site's script reads a page (area 22), which shows what
        // its reader's session may see.
        Found::Health { .. }
        | Found::Webhook(_)
        | Found::ErasureLog
        | Found::Page(_)
        | Found::Form(_)
        | Found::SignIn { .. }
        | Found::Unreadable => Scope::None,
        Found::Route {
            route: Some(number),
            ..
        } => app
            .table
            .routes
            .get(number as usize)
            .map_or(Scope::None, |route| Scope::Api(route.api)),
        Found::Route { route: None, .. } | Found::NotFound => {
            api_by_prefix(&app.table.apis, &request.path).map_or(Scope::None, Scope::Api)
        }
    }
}

/// The API whose prefix is the longest `path` starts with.
fn api_by_prefix(apis: &[ApiPlan], path: &str) -> Option<u32> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    apis.iter()
        .enumerate()
        .filter(|(_, api)| {
            api.prefix.len() <= segments.len()
                && api
                    .prefix
                    .iter()
                    .zip(&segments)
                    .all(|(prefix, segment)| prefix == segment)
        })
        .max_by_key(|(_, api)| api.prefix.len())
        .and_then(|(at, _)| u32::try_from(at).ok())
}

/// Adds to `response` the CORS headers its request's `Origin` and
/// `scope` give it.
pub(crate) fn finish(
    app: &App<'_>,
    origins: &Origins,
    request: &Request,
    scope: Scope,
    response: &mut Response,
) {
    let cookie = app
        .table
        .identity
        .as_ref()
        .and_then(|identity| identity.csrf_cookie());
    let (listed, credentials) = match scope {
        Scope::None => return,
        Scope::Api(api) => {
            let listed = origins.of_api(api);
            if listed.is_empty() {
                return;
            }
            let sessions = app
                .table
                .apis
                .get(api as usize)
                .is_some_and(|api| api.methods.contains(&AuthenticationMethod::BrowserSession));
            let sent = request.header("origin");
            let held = sent.is_some_and(|sent| Origins::holds(listed, sent));
            (held, sessions && cookie.is_some())
        }
        Scope::Files => {
            let held = request
                .header("origin")
                .and_then(super::signed::origin_of)
                .is_some_and(|sent| origins.any(&sent));
            (held, cookie.is_some())
        }
    };
    vary(response, "origin");
    if !listed {
        return;
    }
    let Some(origin) = request.header("origin").and_then(super::signed::origin_of) else {
        return;
    };
    let preflight =
        request.method == "OPTIONS" && request.header("access-control-request-method").is_some();
    if preflight {
        let asked = request
            .header("access-control-request-method")
            .unwrap_or_default()
            .trim();
        let allow = response.header("allow").unwrap_or_default().to_string();
        let answers =
            response.status == 204 && allow.split(',').any(|method| method.trim() == asked);
        vary(
            response,
            "access-control-request-method, access-control-request-headers",
        );
        if !answers {
            return;
        }
        allowed(response, origin, credentials);
        response
            .headers
            .push(("access-control-allow-methods".to_string(), allow));
        if let Some(asked) = request
            .header("access-control-request-headers")
            .map(str::trim)
            .filter(|asked| !asked.is_empty())
        {
            response.headers.push((
                "access-control-allow-headers".to_string(),
                asked.to_ascii_lowercase(),
            ));
        }
        response
            .headers
            .push(("access-control-max-age".to_string(), MAX_AGE.to_string()));
        return;
    }
    allowed(response, origin, credentials);
    response.headers.push((
        "access-control-expose-headers".to_string(),
        EXPOSED.to_string(),
    ));
    if credentials
        && matches!(scope, Scope::Api(_))
        && let Some(cookie) = cookie
        && let Some(token) = csrf_token(request, response, &cookie)
    {
        response.headers.push((CSRF_HEADER.to_string(), token));
    }
}

/// `Access-Control-Allow-Origin` naming `origin`, and the credentials
/// header when the page may send the session's cookie.
fn allowed(response: &mut Response, origin: String, credentials: bool) {
    response
        .headers
        .push(("access-control-allow-origin".to_string(), origin));
    if credentials {
        response.headers.push((
            "access-control-allow-credentials".to_string(),
            "true".to_string(),
        ));
    }
}

/// Adds `names` to the response's `Vary`.
fn vary(response: &mut Response, names: &str) {
    match response
        .headers
        .iter_mut()
        .find(|(header, _)| header.eq_ignore_ascii_case("vary"))
    {
        Some((_, value)) => {
            value.push_str(", ");
            value.push_str(names);
        }
        None => response
            .headers
            .push(("vary".to_string(), names.to_string())),
    }
}

/// The session's CSRF token a page on a listed origin sends back: the new
/// one when `response` starts a session, none when it clears it, else the
/// one the request's cookie holds.
fn csrf_token(request: &Request, response: &Response, cookie: &str) -> Option<String> {
    let set = response
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case("set-cookie"))
        .find_map(|(_, value)| {
            value
                .strip_prefix(cookie)?
                .strip_prefix('=')
                .map(|rest| rest.split(';').next().unwrap_or_default().to_string())
        });
    let token = match set {
        Some(token) => token,
        None => super::magic_links::cookie_value(request, cookie)?.to_string(),
    };
    (token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.to_string(),
            path: "/notes".to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Request::default()
        }
    }

    #[test]
    fn an_origin_compares_as_a_browser_writes_it() {
        let listed = vec![
            "https://app.example".to_string(),
            "tauri://localhost".to_string(),
        ];
        assert!(Origins::holds(&listed, "https://app.example"));
        assert!(Origins::holds(&listed, "https://APP.example:443"));
        assert!(Origins::holds(&listed, "tauri://localhost"));
        assert!(!Origins::holds(&listed, "https://app.example:8443"));
        assert!(!Origins::holds(&listed, "http://app.example"));
        assert!(!Origins::holds(&listed, "https://evil.example"));
        assert!(!Origins::holds(&listed, "null"));
    }

    #[test]
    fn the_longest_prefix_names_the_api() {
        let api = |name: &str, prefix: &[&str]| ApiPlan {
            name: name.to_string(),
            prefix: prefix.iter().map(|part| part.to_string()).collect(),
            idempotency: jadpo_std::Idempotency::Optional,
            methods: Vec::new(),
            origins: Vec::new(),
        };
        let apis = [api("main", &[]), api("admin", &["admin"])];
        assert_eq!(api_by_prefix(&apis, "/notes"), Some(0));
        assert_eq!(api_by_prefix(&apis, "/admin/users"), Some(1));
        assert_eq!(api_by_prefix(&apis, "/administer"), Some(0));
        assert_eq!(api_by_prefix(&apis[1..], "/notes"), None);
    }

    #[test]
    fn a_new_session_s_token_is_sent_and_a_cleared_one_is_not() {
        let token = "a".repeat(64);
        let cookie = "notes_session_csrf";
        let asked = request(
            "GET",
            &[("cookie", &format!("{cookie}={}", "b".repeat(64)))],
        );
        let mut started = Response::default();
        started.headers.push((
            "set-cookie".into(),
            format!("{cookie}={token}; Path=/; Max-Age=60; Secure; SameSite=Strict"),
        ));
        assert_eq!(csrf_token(&asked, &started, cookie), Some(token));
        let mut ended = Response::default();
        ended.headers.push((
            "set-cookie".into(),
            format!("{cookie}=; Path=/; Max-Age=0; Secure; SameSite=Strict"),
        ));
        assert_eq!(csrf_token(&asked, &ended, cookie), None);
        assert_eq!(
            csrf_token(&asked, &Response::default(), cookie),
            Some("b".repeat(64))
        );
        assert_eq!(
            csrf_token(&request("GET", &[]), &Response::default(), cookie),
            None
        );
    }
}
