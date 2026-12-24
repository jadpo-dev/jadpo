//! Clients named by a metadata document (area 8, "Clients named by a
//! metadata document"; MCP's 2026-07-28 revision and the IETF's OAuth
//! Client ID Metadata Document draft): a client whose `client_id` is an
//! `https` address, whose JSON document names it and its redirect URIs.
//!
//! The address is the client's to choose, so reading it is bounded and
//! guarded against server-side request forgery:
//!
//! - **The address** is `https`, with a path other than `/`, no
//!   userinfo, query, fragment or dot segment, at most 512 characters, and
//!   not at the issuer's own origin, its scheme, host and port compared
//!   as a browser reaches them ([`same_origin`]). The address itself is
//!   compared exactly, never normalised.
//! - **The fetch** goes through the host's [`crate::Outbound`]: `https`
//!   only, connected only to a public address the name gives as each
//!   connection opens (natively) or never to one written as private (on
//!   Workers, whose network routes to the public internet only), no
//!   redirect followed, [`FETCH_MS`] at most and [`MOST_BYTES`] read. It
//!   sends no cookie and nothing of the person.
//! - **The document** is a JSON object whose `client_id` is the address
//!   exactly; it lists `redirect_uris` as `OAuthClient.register` allows
//!   them; it is a public client, with no secret and `none` among its
//!   token endpoint methods; its `grant_types` and `response_types`, when
//!   given, include `authorization_code` and `code`.
//! - **What was read is kept** as the client's row in
//!   `jadpo_oauth_clients`, by its address, fresh for what its
//!   `Cache-Control` says, at least [`LEAST_FRESH_MS`] and at most
//!   [`MOST_FRESH_MS`]. A failed fetch is never kept.

use jadpo_std::oauth::redirect_allowed;

/// The longest a fetch is waited for, as a provider's discovery is.
pub(crate) const FETCH_MS: u64 = 3_000;

/// The most of a document read: the draft's recommended 5 kilobytes. A
/// longer one is refused.
pub(crate) const MOST_BYTES: usize = 5 * 1024;

/// The shortest a document is kept before it is read again, whatever its
/// headers say: five minutes.
pub(crate) const LEAST_FRESH_MS: i64 = 5 * 60_000;

/// The longest a document is kept before it is read again: a day.
pub(crate) const MOST_FRESH_MS: i64 = 24 * 3_600_000;

/// The longest address taken.
const LONGEST_ADDRESS: usize = 512;

/// The longest `client_name` taken, as `OAuthClient.register`'s.
const LONGEST_NAME: usize = 200;

/// Whether `text` names a client by its metadata document: an `https`
/// address with a path other than `/`, no userinfo, query, fragment or
/// dot segment (the draft's §3).
pub(crate) fn is_address(text: &str) -> bool {
    if text.len() > LONGEST_ADDRESS
        || text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '#' | '?' | '\\'))
    {
        return false;
    }
    let Some(rest) = text.strip_prefix("https://") else {
        return false;
    };
    let Some((authority, path)) = rest.split_once('/') else {
        return false;
    };
    if authority.is_empty() || authority.contains('@') || path.is_empty() {
        return false;
    }
    path.split('/').all(|segment| {
        let lowered = segment.to_ascii_lowercase().replace("%2e", ".");
        lowered != "." && lowered != ".."
    })
}

/// Whether `address` is at `origin`'s origin, as a browser reaches it:
/// the same scheme, the same host (lower-cased, percent-decoded, each
/// label beyond ASCII as its A-label, a trailing dot dropped) and the same
/// port, a scheme's default port the same as none written. So
/// `https://app.example:443/c` and `https://App.Example./c` are both at
/// `https://app.example`.
pub(crate) fn same_origin(address: &str, origin: &str) -> bool {
    match (parsed_origin(address), parsed_origin(origin)) {
        (Some(one), Some(other)) => one == other,
        // What can't be read is never taken as another origin.
        _ => true,
    }
}

/// An address's scheme, host and port, as [`same_origin`] compares them.
fn parsed_origin(address: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let port = match authority.strip_prefix('[') {
        Some(inner) => inner.split_once(']')?.1,
        None => authority.split_once(':').map_or("", |(_, port)| port),
    };
    let port = port.strip_prefix(':').unwrap_or(port);
    let port = if port.is_empty() {
        match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        }
    } else {
        port.parse::<u16>().ok()?
    };
    let host = jadpo_std::oauth::redirect_host(address);
    let host = host.trim_end_matches('.').to_string();
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, port))
}

/// The host of an `https` address, without its port.
pub(crate) fn host_of(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default().to_string(),
        None => authority.split(':').next().unwrap_or_default().to_string(),
    }
    .to_ascii_lowercase()
}

/// A client as its document describes it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Described {
    /// What the consent page shows: the document's `client_name` and the
    /// address's host after it, or the host alone when it gives none.
    pub(crate) name: String,
    pub(crate) redirect_uris: Vec<String>,
}

/// Why a document isn't taken, for no one but the test reading it: the
/// browser and the client are told only that the request doesn't check.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It couldn't be read: no answer, one too slow or too long, a
    /// redirect, an address that isn't public, or the server's error.
    /// What was kept stays kept.
    Unread,
    /// It was read and doesn't describe the client, or is gone: what was
    /// kept of the client ends with it (the draft's §6.1).
    Invalid,
}

/// What `body`, read from `address`, describes, or why not.
pub(crate) fn described(address: &str, body: &[u8]) -> Result<Described, Refused> {
    let Ok(serde_json::Value::Object(document)) = serde_json::from_slice(body) else {
        return Err(Refused::Invalid);
    };
    let text = |name: &str| document.get(name).and_then(serde_json::Value::as_str);
    let words = |name: &str| -> Option<Vec<&str>> {
        match document.get(name)? {
            serde_json::Value::Array(given) => {
                Some(given.iter().filter_map(serde_json::Value::as_str).collect())
            }
            _ => Some(Vec::new()),
        }
    };
    // Exactly the address it was read from.
    if text("client_id") != Some(address) {
        return Err(Refused::Invalid);
    }
    // A public client: no secret, and `none` among its methods when it
    // names any (the draft's §§4.1, 5).
    if document.contains_key("client_secret") || document.contains_key("client_secret_expires_at") {
        return Err(Refused::Invalid);
    }
    let method = document.get("token_endpoint_auth_method");
    let methods = words("token_endpoint_auth_methods_supported");
    let public = match (method, &methods) {
        (None, None) => true,
        (Some(serde_json::Value::String(method)), None) => method == "none",
        (None, Some(methods)) => methods.contains(&"none"),
        (Some(serde_json::Value::String(method)), Some(methods)) => {
            method == "none" && methods.contains(&"none")
        }
        (Some(_), _) => false,
    };
    if !public {
        return Err(Refused::Invalid);
    }
    // What it asks with must include the code flow (the draft's §6).
    if words("grant_types").is_some_and(|grants| !grants.contains(&"authorization_code"))
        || words("response_types").is_some_and(|types| !types.contains(&"code"))
    {
        return Err(Refused::Invalid);
    }
    let Some(serde_json::Value::Array(given)) = document.get("redirect_uris") else {
        return Err(Refused::Invalid);
    };
    let mut redirect_uris: Vec<String> = Vec::new();
    for uri in given {
        let Some(uri) = uri.as_str() else {
            return Err(Refused::Invalid);
        };
        if uri.len() > LONGEST_ADDRESS || !redirect_allowed(uri) {
            return Err(Refused::Invalid);
        }
        if !redirect_uris.iter().any(|held| held == uri) {
            redirect_uris.push(uri.to_string());
        }
    }
    if redirect_uris.is_empty() {
        return Err(Refused::Invalid);
    }
    let host = host_of(address);
    let name = match document.get("client_name") {
        None => host,
        Some(serde_json::Value::String(name)) => {
            let name = name.trim();
            if name.is_empty()
                || name.chars().any(char::is_control)
                || name.chars().count() > LONGEST_NAME
            {
                return Err(Refused::Invalid);
            }
            format!("{name} ({host})")
        }
        Some(_) => return Err(Refused::Invalid),
    };
    Ok(Described {
        name,
        redirect_uris,
    })
}

/// How long a document answered with `headers` stays fresh, in
/// milliseconds: its `max-age` less its `Age` (RFC 9111 §4.2), the least
/// for `no-store`, `no-cache` or none, held between [`LEAST_FRESH_MS`]
/// and [`MOST_FRESH_MS`].
pub(crate) fn fresh_for(headers: &[(String, String)]) -> i64 {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(given, _)| given.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.to_ascii_lowercase())
    };
    let mut max_age: Option<i64> = None;
    if let Some(control) = header("cache-control") {
        for directive in control.split(',').map(str::trim) {
            if directive == "no-store" || directive == "no-cache" {
                return LEAST_FRESH_MS;
            }
            if let Some(seconds) = directive.strip_prefix("max-age=") {
                max_age = seconds.trim_matches('"').parse::<i64>().ok();
            }
        }
    }
    let age = header("age")
        .and_then(|age| age.trim().parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    max_age.map_or(LEAST_FRESH_MS, |seconds| {
        seconds
            .saturating_sub(age)
            .saturating_mul(1000)
            .clamp(LEAST_FRESH_MS, MOST_FRESH_MS)
    })
}

/// The document at `address`, read through `outbound`: what it describes
/// and how long that stays fresh, or why not.
pub(crate) async fn fetch(
    outbound: &dyn crate::Outbound,
    address: &str,
) -> Result<(Described, i64), Refused> {
    let (status, headers, body) = outbound
        .get_document(address, MOST_BYTES, FETCH_MS)
        .await
        .map_err(|_| Refused::Unread)?;
    match status {
        200 => {}
        // Gone: what was kept of it ends.
        404 | 410 => return Err(Refused::Invalid),
        _ => return Err(Refused::Unread),
    }
    let described = described(address, &body)?;
    Ok((described, fresh_for(&headers)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "https://agent.example/oauth/client.json";

    #[test]
    fn an_address_is_https_with_a_path_and_nothing_to_normalise() {
        for good in [
            ADDRESS,
            "https://agent.example:8443/c",
            "https://[2001:db8::1]/client",
        ] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "http://agent.example/client.json",
            "https://agent.example",
            "https://agent.example/",
            "https://agent.example/a/../client.json",
            "https://agent.example/a/%2E%2e/client.json",
            "https://agent.example/./client.json",
            "https://agent.example/client.json?x=1",
            "https://agent.example/client.json#x",
            "https://user@agent.example/client.json",
            "https:///client.json",
            "00000000-0000-4000-8000-0000000000a1",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
        assert!(!is_address(&format!(
            "https://a.example/{}",
            "x".repeat(512)
        )));
        assert_eq!(host_of("https://Agent.Example:8443/c"), "agent.example");
    }

    /// An address at the issuer's own origin is one however its origin is
    /// written: its default port, a trailing dot, another case, or its
    /// name beyond ASCII written either way.
    #[test]
    fn an_address_at_the_issuers_own_origin_is_found_however_it_is_written() {
        let issuer = "https://app.example";
        for own in [
            "https://app.example/c",
            "https://APP.example/c",
            "https://app.example:443/c",
            "https://app.example:0443/c",
            "https://app.example./c",
            "https://App.Example.:443/c",
            "https://app.example:/c",
        ] {
            assert!(same_origin(own, issuer), "{own}");
        }
        for other in [
            "https://app.example:8443/c",
            "https://agent.example/c",
            "https://sub.app.example/c",
            "https://app.example.evil/c",
        ] {
            assert!(!same_origin(other, issuer), "{other}");
        }
        assert!(same_origin(
            "https://app.example:8443/c",
            "https://app.example:8443"
        ));
        assert!(same_origin(
            "https://b\u{fc}cher.example/c",
            "https://xn--bcher-kva.example"
        ));
        assert!(same_origin(
            "https://[2001:db8::1]:443/c",
            "https://[2001:db8::1]"
        ));
        assert!(!same_origin(
            "https://[2001:db8::1]:444/c",
            "https://[2001:db8::1]"
        ));
    }

    fn document(extra: serde_json::Value) -> Vec<u8> {
        let mut document = serde_json::json!({
            "client_id": ADDRESS,
            "client_name": "Todo desktop",
            "redirect_uris": ["http://127.0.0.1:8765/callback"],
        });
        for (name, value) in extra.as_object().expect("an object") {
            if value.is_null() {
                document.as_object_mut().expect("an object").remove(name);
            } else {
                document[name] = value.clone();
            }
        }
        document.to_string().into_bytes()
    }

    #[test]
    fn a_document_names_its_client_by_its_name_and_its_host() {
        assert_eq!(
            described(ADDRESS, &document(serde_json::json!({}))),
            Ok(Described {
                name: "Todo desktop (agent.example)".to_string(),
                redirect_uris: vec!["http://127.0.0.1:8765/callback".to_string()],
            })
        );
        let unnamed = described(
            ADDRESS,
            &document(serde_json::json!({ "client_name": null })),
        );
        assert_eq!(unnamed.map(|got| got.name), Ok("agent.example".to_string()));
        let public = document(serde_json::json!({
            "token_endpoint_auth_methods_supported": ["private_key_jwt", "none"],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "logo_uri": "https://agent.example/logo.png",
        }));
        assert!(described(ADDRESS, &public).is_ok());
    }

    #[test]
    fn a_document_that_doesnt_describe_a_public_client_of_the_address_is_refused() {
        for extra in [
            serde_json::json!({ "client_id": "https://agent.example/other.json" }),
            serde_json::json!({ "client_id": "https://AGENT.example/oauth/client.json" }),
            serde_json::json!({ "client_secret": "s" }),
            serde_json::json!({ "token_endpoint_auth_method": "client_secret_basic" }),
            serde_json::json!({ "token_endpoint_auth_method": "private_key_jwt" }),
            serde_json::json!({ "token_endpoint_auth_methods_supported": ["client_secret_post"] }),
            serde_json::json!({ "grant_types": ["client_credentials"] }),
            serde_json::json!({ "response_types": ["token"] }),
            serde_json::json!({ "redirect_uris": [] }),
            serde_json::json!({ "redirect_uris": null }),
            serde_json::json!({ "redirect_uris": ["http://agent.example/back"] }),
            serde_json::json!({ "client_name": "" }),
            serde_json::json!({ "client_name": 7 }),
        ] {
            assert_eq!(
                described(ADDRESS, &document(extra.clone())),
                Err(Refused::Invalid),
                "{extra}"
            );
        }
        assert_eq!(described(ADDRESS, b"[]"), Err(Refused::Invalid));
        assert_eq!(described(ADDRESS, b"not json"), Err(Refused::Invalid));
    }

    #[test]
    fn a_document_stays_fresh_as_its_headers_say_within_bounds() {
        let headed = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect()
        };
        assert_eq!(fresh_for(&[]), LEAST_FRESH_MS);
        assert_eq!(
            fresh_for(&headed(&[("cache-control", "public, max-age=3600")])),
            3_600_000
        );
        assert_eq!(
            fresh_for(&headed(&[
                ("Cache-Control", "max-age=3600"),
                ("Age", "600")
            ])),
            3_000_000
        );
        assert_eq!(
            fresh_for(&headed(&[("cache-control", "max-age=10")])),
            LEAST_FRESH_MS
        );
        assert_eq!(
            fresh_for(&headed(&[("cache-control", "max-age=99999999")])),
            MOST_FRESH_MS
        );
        assert_eq!(
            fresh_for(&headed(&[("cache-control", "no-store, max-age=3600")])),
            LEAST_FRESH_MS
        );
    }
}
