//! The erasure log, served to a backup service's own key (area 15, "What a
//! backup service reads"; chunk O5): `GET /privacy/erasure-log`, under
//! `privacy: { path: }`, answered by the runtime itself, outside every API,
//! its OpenAPI document and its record, once `erasure_log: { reader: }`
//! names the key.
//!
//! - The key is the value of the `SigningKey` setting `reader:` reads, or its
//!   `_PREVIOUS`, sent as `Authorization: Bearer <key>`, compared in
//!   constant time against both; anything else is 401
//!   `authentication_required`. The address is counted before it is read,
//!   as a webhook's credential is.
//! - A page is at most [`READER_PAGE`] entries after `?after=`, in the log's
//!   own order, by entity and then `id`, each the log's three fields and
//!   nothing else: `{"entries":[{"entity":…,"erased_at":…,"id":…}],"next":…}`,
//!   `next` being the last entry's `<entity>/<id>`, `null` on the last page.
//!   An `after` that is no page's `next`, or anything else in the query, is
//!   422 `invalid_input`; a log that can't be read just now is 503
//!   `unavailable`.

use jadpo_std::erasure::READER_PAGE;
use jadpo_value::json::{Problem, write_string};

use super::identity::AUTHENTICATION_REQUIRED;
use super::{METHOD_NOT_ALLOWED, Request, Response, UNAVAILABLE, invalid_input, runtime_failure};
use crate::Ctx;
use crate::read::uuid_text;

const ALLOW: &str = "GET, HEAD, OPTIONS";

/// What the key is checked under: the HMAC of this under the key sent
/// against its HMAC under each of the reader's, so the comparison takes the
/// same time whatever it finds.
const LABEL: &[u8] = b"jadpo erasure log reader";

/// The answer to `request` at the log's path.
pub(crate) async fn answer(ctx: &Ctx<'_>, request: &Request, request_id: &str) -> Response {
    match request.method.as_str() {
        "GET" | "HEAD" => {}
        "OPTIONS" => {
            return Response {
                status: 204,
                headers: vec![("allow".to_string(), ALLOW.to_string())],
                ..Response::default()
            };
        }
        _ => {
            let mut response = runtime_failure(METHOD_NOT_ALLOWED, request_id, None);
            response
                .headers
                .push(("allow".to_string(), ALLOW.to_string()));
            return response;
        }
    }
    let started = ctx.started();
    let plan = started.erasure();
    let (Some(reader), Some(log)) = (&plan.reader, &plan.log) else {
        return runtime_failure(AUTHENTICATION_REQUIRED, request_id, None);
    };
    if !signed_in(request, started.keys().get(reader.key)) {
        let mut response = runtime_failure(AUTHENTICATION_REQUIRED, request_id, None);
        response
            .headers
            .push(("www-authenticate".to_string(), "Bearer".to_string()));
        return response;
    }
    let after = match after(request) {
        Ok(after) => after,
        Err(problem) => return invalid_input(request_id, &[problem]),
    };
    let after = after.as_ref().map(|(entity, id)| (entity.as_str(), *id));
    match crate::erasure::log_page(ctx.host(), log, after, READER_PAGE).await {
        Ok((entries, more)) => page(&entries, more),
        Err(_) => runtime_failure(UNAVAILABLE, request_id, None),
    }
}

/// Whether `request` carries the reader's key, its current value or its
/// previous one.
fn signed_in(request: &Request, ring: Option<&jadpo_value::crypto::KeyRing>) -> bool {
    let (Some(ring), Some(sent)) = (
        ring,
        request
            .header("authorization")
            .and_then(|value| value.strip_prefix("Bearer ")),
    ) else {
        return false;
    };
    let mac = jadpo_value::crypto::mac(sent.as_bytes(), &[LABEL]);
    jadpo_value::crypto::verify_hmac(LABEL, &mac, ring)
}

/// The entry `?after=` names, when the query names one; anything else in
/// the query, or an `after` that is no page's `next`, is a problem.
fn after(request: &Request) -> Result<Option<(String, [u8; 16])>, Problem> {
    let unread = |field: &str| Problem {
        field: field.to_string(),
        rule: "unknown".to_string(),
    };
    let Some(query) = request.query.as_deref().filter(|query| !query.is_empty()) else {
        return Ok(None);
    };
    let values = super::query_values(query).ok_or_else(|| unread("after"))?;
    if let Some(other) = values.keys().find(|key| *key != "after") {
        return Err(unread(other));
    }
    let not_a_page = || Problem {
        field: "after".to_string(),
        rule: "page".to_string(),
    };
    let [written] = values.get("after").map(Vec::as_slice).unwrap_or_default() else {
        return Err(not_a_page());
    };
    let (entity, id) = written.split_once('/').ok_or_else(not_a_page)?;
    let named = !entity.is_empty()
        && entity
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    let id = crate::http::magic_links::parse_uuid(id).filter(|_| named);
    id.map(|id| Some((entity.to_string(), id)))
        .ok_or_else(not_a_page)
}

/// `{"entries":[…],"next":…}`, 200.
fn page(entries: &[crate::erasure::Logged], more: bool) -> Response {
    let mut body = String::from("{\"entries\":[");
    for (at, entry) in entries.iter().enumerate() {
        if at > 0 {
            body.push(',');
        }
        body.push_str("{\"entity\":");
        write_string(&entry.entity, &mut body);
        body.push_str(",\"erased_at\":");
        // As the contract sends an `Instant` (area 19, "How a standard
        // value is sent, stored and shown").
        let at = jadpo_value::Value::Instant(entry.erased_at);
        match jadpo_value::standard::entry_of(&at) {
            Some(standard) => jadpo_value::standard::json::write(standard, &at, &mut body),
            None => body.push_str("null"),
        }
        body.push_str(",\"id\":");
        write_string(&uuid_text(&entry.id), &mut body);
        body.push('}');
    }
    body.push_str("],\"next\":");
    match entries.last().filter(|_| more) {
        Some(last) => write_string(
            &format!("{}/{}", last.entity, uuid_text(&last.id)),
            &mut body,
        ),
        None => body.push_str("null"),
    }
    body.push('}');
    Response {
        status: 200,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(query: Option<&str>, authorization: Option<&str>) -> Request {
        Request {
            method: "GET".to_string(),
            path: "/privacy/erasure-log".to_string(),
            query: query.map(str::to_string),
            headers: authorization
                .map(|value| vec![("Authorization".to_string(), value.to_string())])
                .unwrap_or_default(),
            ..Request::default()
        }
    }

    const KEY: &str = "the-backup-services-own-key-0123456789abcdef";
    const OLD: &str = "the-key-it-replaced-0123456789abcdefghijkl";

    #[test]
    fn only_the_readers_key_or_the_one_it_replaced_reads_the_log() {
        let ring = jadpo_value::crypto::KeyRing::from_signing_text(KEY, Some(OLD));
        let bearer = |key: &str| format!("Bearer {key}");
        assert!(signed_in(&asked(None, Some(&bearer(KEY))), Some(&ring)));
        assert!(signed_in(&asked(None, Some(&bearer(OLD))), Some(&ring)));
        for refused in [
            Some(bearer("the-backup-services-own-key-0123456789abcdeg")),
            Some(bearer(&KEY[..KEY.len() - 1])),
            Some(format!("Basic {KEY}")),
            Some(KEY.to_string()),
            None,
        ] {
            assert!(
                !signed_in(&asked(None, refused.as_deref()), Some(&ring)),
                "{refused:?}"
            );
        }
        // A run with no key opens nothing.
        assert!(!signed_in(&asked(None, Some(&bearer(KEY))), None));
    }

    #[test]
    fn a_page_is_after_an_entry_a_page_named() {
        assert_eq!(after(&asked(None, None)), Ok(None));
        assert_eq!(after(&asked(Some(""), None)), Ok(None));
        let id = "0190f4c2-6a8b-7c3d-9e1f-2a4b6c8d0e1f";
        let named = after(&asked(Some(&format!("after=Member/{id}")), None))
            .expect("a page's `next`")
            .expect("an entry");
        assert_eq!(named.0, "Member");
        assert_eq!(uuid_text(&named.1), id);
        let encoded = after(&asked(Some(&format!("after=Member%2F{id}")), None));
        assert!(matches!(encoded, Ok(Some(_))), "{encoded:?}");
        for query in [
            "after=Member".to_string(),
            "after=/0190f4c2-6a8b-7c3d-9e1f-2a4b6c8d0e1f".to_string(),
            format!("after=Mem ber/{id}"),
            "after=Member/0190".to_string(),
            format!("after=Member/{id}&after=Member/{id}"),
        ] {
            let found = after(&asked(Some(&query), None));
            assert_eq!(
                found,
                Err(Problem {
                    field: "after".to_string(),
                    rule: "page".to_string()
                }),
                "{query}"
            );
        }
        let other = after(&asked(Some("from=Member"), None));
        assert_eq!(
            other.map_err(|problem| problem.field),
            Err("from".to_string())
        );
    }

    #[test]
    fn a_page_holds_each_entrys_three_fields_and_names_the_next() {
        let entry = |id: u8| crate::erasure::Logged {
            entity: "Member".to_string(),
            id: [id; 16],
            erased_at: 1_795_947_300_000,
        };
        let one = page(&[entry(1)], false);
        assert_eq!(one.status, 200);
        assert_eq!(
            String::from_utf8(one.body).expect("text"),
            "{\"entries\":[{\"entity\":\"Member\",\"erased_at\":\"2026-11-29T10:15:00Z\",\"id\":\"01010101-0101-0101-0101-010101010101\"}],\"next\":null}"
        );
        let more = page(&[entry(1), entry(2)], true);
        let body = String::from_utf8(more.body).expect("text");
        assert!(
            body.ends_with("\"next\":\"Member/02020202-0202-0202-0202-020202020202\"}"),
            "{body}"
        );
        let none = page(&[], false);
        assert_eq!(
            String::from_utf8(none.body).expect("text"),
            "{\"entries\":[],\"next\":null}"
        );
    }
}
