//! What a request brings from outside about its trace (area 16, "Trace
//! context and request IDs from outside"; chunk O2): every header here is
//! the caller's word, so each is read only when it is one line, no longer
//! than [`MOST_HEADER`], in its own format; anything else is refused, never
//! stored.
//!
//! - [`traceparent`]: the W3C trace context a request names. Jadpo's own
//!   trace stays primary: only a caller [`trusted`] by `telemetry: {
//!   trusted_apps: }` has it continued, and every other request starts a
//!   trace of its own with a span link to it.
//! - [`external_ids`]: the IDs other tracing and request-ID schemes carry
//!   (B3, Jaeger, AWS X-Ray, Google Cloud, `X-Request-Id`,
//!   `X-Correlation-Id`, Cloudflare's ray), each kept on the request's root
//!   span as `jadpo.external_id.<source>` and never merged with Jadpo's own,
//!   so an ID a caller reuses finds every request it came with.
//! - [`opaque`]: a request ID with no format of its own, as a provider's
//!   answer or webhook carries one in the header its package names.

use jadpo_std::telemetry::TelemetryPlan;

use crate::Caller;
use crate::http::Request;
use crate::outbox::Trace;

/// The longest header value read, in bytes: past it the header is refused.
pub const MOST_HEADER: usize = 256;

/// The longest ID kept, in bytes.
pub const MOST_ID: usize = 128;

/// The prefix each external ID's attribute is named with.
pub const EXTERNAL_ID: &str = "jadpo.external_id.";

/// The attribute a provider's request ID is kept under, on its call's
/// span or on its webhook's request.
pub const PROVIDER_REQUEST_ID: &str = "jadpo.provider.request_id";

/// What a request brought from outside about its trace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outside {
    /// The trace context its `traceparent` named, when it named a valid
    /// one.
    pub named: Option<Trace>,
    /// The span of it the request's trace became, once its caller was
    /// trusted: `None` while it keeps a trace of its own, linked to the
    /// one named.
    pub continued: Option<Trace>,
    /// What its root span keeps besides its own: each external ID, and a
    /// provider's request ID on a webhook, by attribute name.
    pub attributes: Vec<(String, String)>,
}

impl Outside {
    /// What `request` brings, before its caller is known: the trace context
    /// it names and its external IDs.
    pub fn of(request: &Request) -> Outside {
        Outside {
            named: traceparent(request),
            continued: None,
            attributes: external_ids(request),
        }
    }

    /// Whether it brought nothing: no trace context and no attribute.
    pub fn is_empty(&self) -> bool {
        self.named.is_none() && self.continued.is_none() && self.attributes.is_empty()
    }

    /// What the response's root span keeps of it, `None` when nothing.
    pub fn outward(self) -> Option<Box<Outward>> {
        let outward = Outward {
            parent: self.parent(),
            link: self.link(),
            attributes: self.attributes,
            path: None,
            page: None,
        };
        (outward.parent.is_some() || outward.link.is_some() || !outward.attributes.is_empty())
            .then(|| Box::new(outward))
    }

    /// The trace context its root span links to: the one named, unless it
    /// was continued.
    pub fn link(&self) -> Option<Trace> {
        self.named.filter(|_| self.continued.is_none())
    }

    /// The caller's span its root span is a child of, when it was
    /// continued.
    pub fn parent(&self) -> Option<[u8; 8]> {
        self.continued.and(self.named).map(|named| named.span_id)
    }
}

/// What a response's root span keeps from outside, boxed on the response
/// and made only when there is something, so a request's futures are no
/// larger than they were before any of it: the trusted caller's span it is
/// a child of, the trace context its caller named and didn't have
/// continued, which it links to, and its attributes from outside; and the
/// path the request took (area 16, "Path IDs"; chunk E1), which its root
/// span carries beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outward {
    pub parent: Option<[u8; 8]>,
    pub link: Option<Trace>,
    pub attributes: Vec<(String, String)>,
    pub path: Option<crate::path_ids::PathId>,
    /// What went wrong on a page, for the fault's event (area 17, "A
    /// page's report"; chunk PG12).
    pub page: Option<Box<PageFault>>,
}

/// The route a page's request went wrong in, and what its report and its
/// fault's event are matched by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageFault {
    /// `POST /api/orders`; `None` when no route the page called did.
    pub called: Option<String>,
    /// `fp_3df0b27971c13a61`: the same for the same fault.
    pub fingerprint: String,
}

/// Each header an external ID is read from, the source it is kept under,
/// and how its ID is found in it, in the order they are kept.
/// How an ID is found in its header's value.
type Read = fn(&str) -> Option<String>;

const SOURCES: [(&str, &str, Read); 8] = [
    ("b3", "b3", b3),
    ("x-b3-traceid", "b3", b3_trace_id),
    ("uber-trace-id", "uber_trace_id", jaeger),
    ("x-amzn-trace-id", "amzn_trace_id", amzn),
    ("x-cloud-trace-context", "cloud_trace_context", cloud),
    ("x-request-id", "request_id", owned_opaque),
    ("x-correlation-id", "correlation_id", owned_opaque),
    ("cf-ray", "cf_ray", cf_ray),
];

/// The one line of header `name` in `request`, when there is exactly one
/// and it is within [`MOST_HEADER`]: two lines could each name another
/// trace, so neither is believed.
pub fn one_line<'r>(request: &'r Request, name: &str) -> Option<&'r str> {
    let mut lines = request
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case(name));
    let (_, value) = lines.next()?;
    if lines.next().is_some() || value.len() > MOST_HEADER {
        return None;
    }
    Some(value.trim())
}

/// The trace context `request`'s `traceparent` names, when it is one valid
/// line.
pub fn traceparent(request: &Request) -> Option<Trace> {
    one_line(request, "traceparent").and_then(Trace::parse)
}

/// Whether `caller` is one `plan`'s `trusted_apps:` lists: a service
/// signed in with its key whose text subject is written there. A person, or a
/// service the list doesn't name, never is.
pub fn trusted(plan: Option<&TelemetryPlan>, caller: &Caller) -> bool {
    let Some(plan) = plan.filter(|plan| !plan.trusted_apps.is_empty()) else {
        return false;
    };
    if !caller.key.starts_with("service ") {
        return false;
    }
    let jadpo_value::Value::Record(record) = &caller.value else {
        return false;
    };
    // A subject is listed as text, so only a text subject can match.
    let Some(jadpo_value::Value::Text(subject)) = record.get("subject") else {
        return false;
    };
    plan.trusted_apps
        .iter()
        .any(|listed| listed.as_str() == &**subject)
}

/// Each external ID `request` carries, as its attribute's name and the ID:
/// one per source, B3's single header before its several.
pub fn external_ids(request: &Request) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (header, source, read) in SOURCES {
        let name = format!("{EXTERNAL_ID}{source}");
        if out.iter().any(|(kept, _)| *kept == name) {
            continue;
        }
        if let Some(id) = one_line(request, header).and_then(read) {
            out.push((name, id));
        }
    }
    out
}

/// An ID with no format of its own: 1 to [`MOST_ID`] visible ASCII
/// characters, no spaces, as `X-Request-Id`, `X-Correlation-Id` and a
/// provider's request ID are.
pub fn opaque(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= MOST_ID && text.bytes().all(|byte| byte.is_ascii_graphic()))
        .then_some(text)
}

fn owned_opaque(text: &str) -> Option<String> {
    opaque(text).map(str::to_string)
}

fn hex_of(text: &str, lengths: &[usize]) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// B3's single header, `{trace}-{span}[-{sampled}[-{parent}]]`: its trace
/// id, 16 or 32 hex digits. A header that only says whether to sample
/// carries none.
fn b3(text: &str) -> Option<String> {
    let mut parts = text.split('-');
    let trace = parts.next()?;
    let span = parts.next()?;
    let sampled = parts.next();
    let parent = parts.next();
    if parts.next().is_some() || !hex_of(trace, &[16, 32]) || !hex_of(span, &[16]) {
        return None;
    }
    if sampled.is_some_and(|sampled| !["0", "1", "d"].contains(&sampled))
        || parent.is_some_and(|parent| !hex_of(parent, &[16]))
    {
        return None;
    }
    Some(trace.to_ascii_lowercase())
}

/// B3's `X-B3-TraceId`, 16 or 32 hex digits.
fn b3_trace_id(text: &str) -> Option<String> {
    hex_of(text, &[16, 32]).then(|| text.to_ascii_lowercase())
}

/// Jaeger's `uber-trace-id`, `{trace}:{span}:{parent}:{flags}`, its colons
/// as they come or percent-encoded: its trace id, 1 to 32 hex digits.
fn jaeger(text: &str) -> Option<String> {
    let text = text.replace("%3A", ":").replace("%3a", ":");
    let parts: Vec<&str> = text.split(':').collect();
    let [trace, span, parent, flags] = parts.as_slice() else {
        return None;
    };
    let hex = |part: &str| {
        (1..=32).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    if !hex(trace) || !hex(span) || !hex(parent) || !hex(flags) || flags.len() > 2 {
        return None;
    }
    Some(trace.to_ascii_lowercase())
}

/// AWS X-Ray's `X-Amzn-Trace-Id`, `Root=1-{8 hex}-{24 hex};...`: its
/// root, as AWS writes it.
fn amzn(text: &str) -> Option<String> {
    let mut root = None;
    for field in text
        .split(';')
        .map(str::trim)
        .filter(|field| !field.is_empty())
    {
        let (key, value) = field.split_once('=')?;
        if key == "Root" {
            if root.is_some() {
                return None;
            }
            root = Some(value);
        }
    }
    let root = root?;
    let parts: Vec<&str> = root.split('-').collect();
    match parts.as_slice() {
        ["1", time, id] if hex_of(time, &[8]) && hex_of(id, &[24]) => {
            Some(root.to_ascii_lowercase())
        }
        _ => None,
    }
}

/// Google Cloud's `X-Cloud-Trace-Context`, `{32 hex}/{span}[;o={0|1}]`: its
/// trace id.
fn cloud(text: &str) -> Option<String> {
    let (ids, options) = match text.split_once(';') {
        Some((ids, options)) => (ids, Some(options)),
        None => (text, None),
    };
    let (trace, span) = match ids.split_once('/') {
        Some((trace, span)) => (trace, Some(span)),
        None => (ids, None),
    };
    if !hex_of(trace, &[32])
        || span.is_some_and(|span| span.is_empty() || !span.bytes().all(|b| b.is_ascii_digit()))
        || options.is_some_and(|options| !["o=0", "o=1"].contains(&options))
    {
        return None;
    }
    Some(trace.to_ascii_lowercase())
}

/// Cloudflare's `cf-ray`, `{16 hex}-{data centre}`: the whole ray.
fn cf_ray(text: &str) -> Option<String> {
    let (ray, place) = text.split_once('-')?;
    (hex_of(ray, &[16])
        && (3..=4).contains(&place.len())
        && place.bytes().all(|byte| byte.is_ascii_uppercase()))
    .then(|| format!("{}-{place}", ray.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".into(),
            path: "/".into(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Request::default()
        }
    }

    const PARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

    /// One valid line is read; two lines, or one past the limit, aren't.
    #[test]
    fn a_traceparent_is_read_only_from_one_valid_line() {
        let trace = traceparent(&with(&[("traceparent", PARENT)])).expect("read");
        assert_eq!(trace.header(), PARENT);
        assert!(traceparent(&with(&[("traceparent", PARENT), ("Traceparent", PARENT)])).is_none());
        let long = format!(
            "01-{}-{}-01-{}",
            "a".repeat(32),
            "b".repeat(16),
            "c".repeat(300)
        );
        assert!(traceparent(&with(&[("traceparent", &long)])).is_none());
        assert!(traceparent(&with(&[("traceparent", "00-nope")])).is_none());
    }

    /// Each scheme's ID is kept under its source, and a malformed or
    /// oversized one isn't kept at all.
    #[test]
    fn each_external_id_is_kept_under_its_source_and_a_malformed_one_is_refused() {
        let request = with(&[
            (
                "b3",
                "80f198ee56343ba864fe8b2a57d3eff7-e457b5a2e4d86bd1-1-05e3ac9a4f6e3b90",
            ),
            ("X-B3-TraceId", "463ac35c9f6413ad48485a3953bb6124"),
            ("uber-trace-id", "5f2c1b8e4a3d9e01%3A6b8a2c1d%3A0%3A1"),
            (
                "X-Amzn-Trace-Id",
                "Self=1-67891234-12456789abcdef012345678;Root=1-5759e988-bd862e3fe1be46a994272793;Sampled=1",
            ),
            (
                "X-Cloud-Trace-Context",
                "105445aa7843bc8bf206b12000100000/1;o=1",
            ),
            ("X-Request-Id", "req-7f3a"),
            ("X-Correlation-Id", &"x".repeat(MOST_ID + 1)),
            ("cf-ray", "8a1b2c3d4e5f6a7b-LHR"),
        ]);
        assert_eq!(
            external_ids(&request),
            [
                ("jadpo.external_id.b3", "80f198ee56343ba864fe8b2a57d3eff7"),
                ("jadpo.external_id.uber_trace_id", "5f2c1b8e4a3d9e01"),
                (
                    "jadpo.external_id.amzn_trace_id",
                    "1-5759e988-bd862e3fe1be46a994272793"
                ),
                (
                    "jadpo.external_id.cloud_trace_context",
                    "105445aa7843bc8bf206b12000100000"
                ),
                ("jadpo.external_id.request_id", "req-7f3a"),
                ("jadpo.external_id.cf_ray", "8a1b2c3d4e5f6a7b-LHR"),
            ]
            .map(|(name, id)| (name.to_string(), id.to_string()))
        );
        // B3's several headers stand in when the single one is missing.
        assert_eq!(
            external_ids(&with(&[("X-B3-TraceId", "463ac35c9f6413ad")])),
            [(
                "jadpo.external_id.b3".to_string(),
                "463ac35c9f6413ad".to_string()
            )]
        );
        for (header, value) in [
            ("b3", "1"),
            ("b3", "zz-e457b5a2e4d86bd1"),
            ("uber-trace-id", "abc:def"),
            (
                "x-amzn-trace-id",
                "Root=2-5759e988-bd862e3fe1be46a994272793",
            ),
            ("x-amzn-trace-id", "Sampled=1"),
            ("x-cloud-trace-context", "105445aa/1;o=1"),
            ("x-request-id", "two words"),
            ("x-request-id", ""),
            ("cf-ray", "8a1b2c3d4e5f6a7b"),
        ] {
            assert_eq!(
                external_ids(&with(&[(header, value)])),
                [],
                "{header}: {value}"
            );
        }
        // Two lines of one header are refused, as a traceparent's are.
        assert_eq!(
            external_ids(&with(&[("x-request-id", "a"), ("x-request-id", "b")])),
            []
        );
    }

    /// Only a service whose subject the list names is trusted.
    #[test]
    fn only_a_listed_service_is_trusted() {
        use jadpo_std::http::PrincipalKind;
        let plan = TelemetryPlan {
            trusted_apps: vec!["orders".into()],
            ..TelemetryPlan::default()
        };
        let caller = |kind: PrincipalKind, subject: &str| Caller {
            value: crate::http::identity::principal(
                kind,
                jadpo_value::Value::uuid("0192f3a4-0000-7000-8000-000000000001"),
                jadpo_value::Value::text(subject),
            ),
            key: format!("{} 0192f3a4-0000-7000-8000-000000000001", kind.name()),
            session: None,
            sign_in: None,
            multi_factor: false,
            scopes: None,
        };
        assert!(trusted(
            Some(&plan),
            &caller(PrincipalKind::Service, "orders")
        ));
        assert!(!trusted(
            Some(&plan),
            &caller(PrincipalKind::Service, "partner")
        ));
        assert!(!trusted(
            Some(&plan),
            &caller(PrincipalKind::User, "orders")
        ));
        assert!(!trusted(None, &caller(PrincipalKind::Service, "orders")));
    }
}
