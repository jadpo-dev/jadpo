//! What Jadpo draws, sent gzipped to a browser that reads it so (area 22,
//! "How big a page is"): its pages, as HTML and as data, and its scripts. A
//! page is mostly words it repeats, so it is sent in about a fifth of the
//! bytes. Cloudflare does the same for a Worker, so one never does it itself.
//!
//! How long a compressed page is depends on what it holds. So that nobody
//! who can count its bytes learns anything of a page drawn for someone
//! signed in, one whose address carries anything to search by, or that
//! answers what was sent, is sent as it is; and every page's length has a
//! random part.

use super::{Request, Response, RouteTable, identity};
use crate::Ctx;
use crate::data::rows::gzip::crc32;

/// Below this many bytes, what it saves is lost in the packets.
const WORTH: usize = 1_024;

/// How hard it tries, of 10: past this, more time saves almost nothing.
const EFFORT: u8 = 6;

/// `response`, gzipped when it is one to and `request`'s browser reads it.
pub(super) fn sent(
    ctx: &mut Ctx<'_>,
    table: &RouteTable,
    request: &Request,
    response: &mut Response,
) {
    let has = |name: &str| {
        let mut headers = response.headers.iter();
        headers
            .find(|(held, _)| held.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let page = has("content-type").is_some_and(|kind| kind.starts_with("text/html"));
    let data = has("content-type").is_some_and(|kind| kind == super::data::TYPE);
    let script = has("content-type").is_some_and(|kind| kind.starts_with("text/javascript"));
    // Only Jadpo's own pages and scripts say what may run in them, or that
    // they never change.
    let own = data
        || (page && has("content-security-policy").is_some())
        || (script && has("cache-control").is_some_and(|held| held.contains("immutable")));
    if !own
        || response.body.len() < WORTH
        || response.stream.is_some()
        || has("content-encoding").is_some()
    {
        return;
    }
    let by_address = request.method != "POST" && request.query.is_none();
    let signed_in =
        identity::csrf_token(table, request).is_some() || request.header("authorization").is_some();
    if !script && !by_address && signed_in {
        return;
    }
    response
        .headers
        .push(("vary".to_string(), "accept-encoding".to_string()));
    if !request.header("accept-encoding").is_some_and(reads_gzip) {
        return;
    }
    let mut random = [0; 100];
    let length = match !script {
        true if !ctx.secret_random_bytes(&mut random) => return,
        true => usize::from(random[0]) % random.len(),
        false => 0,
    };
    response.body = gzip(&response.body, random.get(..length).unwrap_or_default());
    response
        .headers
        .push(("content-encoding".to_string(), "gzip".to_string()));
}

/// Whether an `accept-encoding` of `value` takes gzip.
pub(super) fn reads_gzip(value: &str) -> bool {
    value.split(',').any(|one| {
        let (name, weight) = one.split_once(';').unwrap_or((one, ""));
        let refused = weight
            .trim()
            .strip_prefix("q=")
            .and_then(|held| held.trim().parse::<f32>().ok())
            .is_some_and(|held| held <= 0.0);
        name.trim().eq_ignore_ascii_case("gzip") && !refused
    })
}

/// `body` as one gzip member (RFC 1952), its file name as long as
/// `padding`.
pub(super) fn gzip(body: &[u8], padding: &[u8]) -> Vec<u8> {
    const NAMED: u8 = 8;
    let deflated = miniz_oxide::deflate::compress_to_vec(body, EFFORT);
    let mut out = Vec::with_capacity(deflated.len() + padding.len() + 19);
    out.extend([0x1f, 0x8b, 8, NAMED, 0, 0, 0, 0, 0, 255]);
    // A name is Latin-1, and ends at its first zero.
    out.extend(padding.iter().map(|byte| b'a' + byte % 26));
    out.push(0);
    out.extend(deflated);
    out.extend(crc32(0, body).to_le_bytes());
    let size = u32::try_from(body.len() & 0xffff_ffff).unwrap_or_default();
    out.extend(size.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_unpacks_to_what_went_in() {
        let body = "<p>Again and again.</p>".repeat(200);
        for padding in [&[][..], &[0, 7, 255]] {
            let made = gzip(body.as_bytes(), padding);
            assert!(made.len() < body.len() / 5);
            let (head, rest) = made.split_at(10);
            assert_eq!(head[..4], [0x1f, 0x8b, 8, 8]);
            let name = rest.iter().position(|byte| *byte == 0).expect("its name");
            assert_eq!(name, padding.len());
            let deflated = &rest[name + 1..rest.len() - 8];
            let read = miniz_oxide::inflate::decompress_to_vec(deflated).expect("deflate");
            assert_eq!(read, body.as_bytes());
            let end = &rest[rest.len() - 8..];
            assert_eq!(end[..4], crc32(0, body.as_bytes()).to_le_bytes());
            assert_eq!(end[4..], 4_600_u32.to_le_bytes());
        }
    }

    #[test]
    fn a_browser_says_whether_it_reads_gzip() {
        for yes in ["gzip", "br, GZIP;q=0.5", "gzip, deflate, br, zstd"] {
            assert!(reads_gzip(yes), "{yes}");
        }
        for no in ["", "br", "gzip;q=0", "gzip; q=0.0, br", "x-gzipped"] {
            assert!(!reads_gzip(no), "{no}");
        }
    }
}
