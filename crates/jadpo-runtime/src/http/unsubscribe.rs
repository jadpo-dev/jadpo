//! A bulk email's one-click unsubscribe (area 16, "Bulk mail"; chunk L2e),
//! answered by the runtime for every host and executor, and the link each
//! bulk email carries.
//!
//! - **The token** names the address it was sent to by the digest of its
//!   lower-cased text, never the address, with an HMAC of that digest
//!   under the `SigningKey` `bulk: { signing_key: }` reads, so a link can't
//!   be made for another address. Its `_PREVIOUS` value still checks a
//!   link while the key is rotated. A link never expires.
//! - **`POST /email/unsubscribe`** takes the token from the query, as a
//!   mail reader's one-click unsubscribe posts it (RFC 8058: the body is
//!   `List-Unsubscribe=One-Click`, which says nothing more), or from a
//!   JSON body, as the frontend's page posts it. It keeps the digest in
//!   `jadpo_unsubscribes` and answers `204`, as often as it is asked. It
//!   needs no cookie and checks no `Origin`, since a mail provider's
//!   server posts it.
//! - **Each bulk email** is checked against `jadpo_unsubscribes` as it is
//!   sent ([`unsubscribed`]): one to an address there is sent to nobody.

use jadpo_value::crypto::KeyRing;

use super::magic_links::{Stop, json_body, text};
use super::{Request, Response, runtime_failure};
use crate::Database as _;
use crate::{Ctx, SqlValue};

/// What the token's MAC is taken over, before the address's digest: keeps
/// it apart from any other use of the same key.
const CONTEXT: &[u8] = b"jadpo 2026-12-01 unsubscribe link";

/// A token that isn't one this application's bulk mail carries.
pub(crate) const LINK_INVALID: (u16, &str, &str) = (
    404,
    "unsubscribe_link_invalid",
    "This unsubscribe link isn't one this application sent.",
);

/// An address that unsubscribed, kept once.
pub(crate) const KEEP: &str = "INSERT INTO \"jadpo_unsubscribes\" (\"address\", \"unsubscribed_at\") VALUES ($1, $2) ON CONFLICT (\"address\") DO NOTHING";

/// Whether an address unsubscribed.
pub(crate) const FIND: &str =
    "SELECT \"unsubscribed_at\" FROM \"jadpo_unsubscribes\" WHERE \"address\" = $1";

/// The digest an address is kept by: as a data request's address check
/// keeps it, BLAKE3 of its lower-cased text, in hexadecimal.
pub(crate) fn digest(address: &str) -> String {
    super::magic_links::address_digest(address)
}

/// The token of the link a bulk email to `address` carries: the address's
/// digest and its HMAC under `ring`'s current key, in base64url.
pub(crate) fn token(ring: &KeyRing, address: &str) -> Option<String> {
    let digest = jadpo_value::encoding::from_hex(&digest(address))?;
    let mac = jadpo_value::crypto::hmac(&[CONTEXT, &digest].concat(), ring).ok()?;
    Some(jadpo_value::encoding::to_base64url(
        &[digest.as_slice(), mac.as_slice()].concat(),
    ))
}

/// The digest a link's `token` names, when it was signed with `ring`'s
/// current or previous key.
pub(crate) fn named(ring: &KeyRing, token: &str) -> Option<String> {
    let bytes = jadpo_value::encoding::from_base64url(token)?;
    if bytes.len() != 64 {
        return None;
    }
    let (digest, mac) = bytes.split_at(32);
    jadpo_value::crypto::verify_hmac(&[CONTEXT, digest].concat(), mac, ring)
        .then(|| jadpo_value::encoding::to_hex(digest))
}

/// Whether `address` unsubscribed from bulk mail, in `store`: `Err` when
/// the store can't be asked.
pub(crate) async fn unsubscribed(
    ctx: &mut Ctx<'_>,
    store: &str,
    address: &str,
) -> Result<bool, &'static str> {
    let Some(database) = ctx.beside(store) else {
        return Err("a bulk email with no store for its unsubscribes");
    };
    let rows = database
        .query_once(FIND, &[SqlValue::Text(digest(address))])
        .await
        .map_err(|_| "unavailable")?;
    Ok(!rows.is_empty())
}

/// `POST /email/unsubscribe`: the address the token names gets no more
/// bulk mail.
pub(crate) async fn answer(
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    store: &str,
    key: Option<u32>,
) -> Response {
    let mut response = match run(ctx, request, request_id, store, key).await {
        Ok(response) => response,
        Err(stopped) => *stopped,
    };
    response
        .headers
        .push(("cache-control".to_string(), "no-store".to_string()));
    response
}

async fn run(
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    store: &str,
    key: Option<u32>,
) -> Result<Response, Stop> {
    let fail = |failure| -> Stop { Box::new(runtime_failure(failure, request_id, None)) };
    // The query's token, as the one-click header gives it; or the body's,
    // as the frontend's page posts it.
    let from_query = request.query.as_deref().and_then(|query| {
        query.split('&').find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name == "token").then(|| value.to_string())
        })
    });
    let token = match from_query {
        Some(token) => token,
        None => {
            let body = json_body(request, request_id, &["token"])?;
            match text(&body, "token") {
                Some(token) => token,
                None => {
                    return Err(Box::new(super::magic_links::problem(
                        request_id, "token", "required",
                    )));
                }
            }
        }
    };
    let ring = key.and_then(|at| ctx.started().keys().get(at).cloned());
    let Some(ring) = ring else {
        return Err(fail(super::identity::AUTHENTICATION_MISCONFIGURED));
    };
    let Some(address) = named(&ring, &token) else {
        return Err(fail(LINK_INVALID));
    };
    let Some(database) = ctx.beside(store) else {
        return Err(fail(super::UNAVAILABLE));
    };
    let now = ctx.now();
    let kept = database
        .query_once(
            KEEP,
            &[SqlValue::Text(address), super::magic_links::micros(now)],
        )
        .await;
    match kept {
        Ok(_) => Ok(Response {
            status: 204,
            ..Response::default()
        }),
        Err(_) => Err(fail(super::UNAVAILABLE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_names_its_address_under_its_key_alone() {
        let ring = KeyRing::from_signing_text("a key for unsubscribe links", None);
        let other = KeyRing::from_signing_text("another key", None);
        let made = token(&ring, "Ada@Notes.example").expect("a token");
        assert_eq!(named(&ring, &made), Some(digest("ada@notes.example")));
        assert_eq!(named(&other, &made), None);
        // A rotated key still checks a link the old one signed.
        let rotated =
            KeyRing::from_signing_text("another key", Some("a key for unsubscribe links"));
        assert_eq!(named(&rotated, &made), Some(digest("ada@notes.example")));
        // A digest with another's MAC is no link.
        let forged = token(&ring, "bob@notes.example").expect("a token");
        let mut bytes = jadpo_value::encoding::from_base64url(&made).expect("bytes");
        let theirs = jadpo_value::encoding::from_base64url(&forged).expect("bytes");
        bytes[32..].copy_from_slice(&theirs[32..]);
        assert_eq!(
            named(&ring, &jadpo_value::encoding::to_base64url(&bytes)),
            None
        );
        assert_eq!(named(&ring, "not-a-token"), None);
    }
}
