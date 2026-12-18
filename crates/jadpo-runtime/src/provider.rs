//! Provider calls (area 11, "Calling" and "Decoding"; chunk 7.2c): a
//! provider package's operation called through its connection, on the
//! one outside-call path ([`crate::outside`]), so it is refused inside an
//! open transaction, logged without its values, and recorded and replayed
//! with the other effects.
//!
//! [`call`] is what both executors run at the call's site. It writes the
//! operation's input as the package's JSON, a provider package's
//! `wire_name:` spellings included, and makes the request the package
//! driver sends ([`Request`]): its address from the connection's `hosts:`
//! and environment, or its `host:`, held to HTTPS but on this machine; its
//! path with each placeholder filled from the input's member of that
//! spelling; the rest of the input as the query of a `GET` or `DELETE`
//! and as the JSON body of anything else; its credential as the package's
//! scheme sends it; and, for an operation that takes its package's key, a
//! key derived from the application, the environment, the connection, the
//! caller's scope, the action's key, the call's step and the key's
//! generation ([`key`]), so two callers who send one `Idempotency-Key`
//! never meet at a provider that keys by account.
//!
//! The driver ([`classify`]) reads what the provider answered: a `2xx`
//! as sent, unless `failed_when:` says it is a failure; a refusal as the
//! operation's failure its status and its text at `error_code:` match,
//! the most specific first (area 11, "A provider's failures"; decided 2026-11-07), which the call's site raises, or a fault
//! where none does; a rejected credential as `misconfigured`; a
//! refusal that did nothing (`408`, `429`, the key still in use) as
//! `unavailable`; a server's error as an answer that may have acted. The
//! site decodes an answer from `output_at:` into the operation's output
//! with its codec; one that doesn't decode is a fault naming the
//! operation, the field and the rule, never the value.
//!
//! Since chunk 7.2c2 the input and the answer go through the codecs on the
//! provider's wire ([`jadpo_value::json::Coder`]): a field in a built-in
//! encoding, `wire: Wire.unix_seconds`, is written and read as the
//! provider sends it, and one with its package's own `decode:` and
//! `encode:` by those functions, which the executor runs at the call's
//! site ([`Functions`]); an operation's `wire_output:` is read whole and
//! turned into its output by its `decode:`. Only the fields of the answer
//! its site reads are decoded ([`CallSite`]). A call that may be sent again
//! is retried as its connection's `retry:` allows ([`retry_wait`]), by the
//! one retrying send every outside call takes ([`crate::outside::send`]),
//! under its connection's `max_concurrent:`; and one safe to repeat that
//! gets no answer in time is its site's `timed_out` failure where its
//! `attempt` maps it.

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use std::cell::{Cell, RefCell};

use jadpo_std::HttpMethod;
use jadpo_std::provider::{
    Address, CallSite, ConnectionPlan, CredentialScheme, CredentialSource, FailureMatch, HostValue,
    OperationPlan, PathPart, Protocol, ProviderPlan, RETRY_BASE_MS, matched_failure,
};
use jadpo_std::subscriber::Repeat;
use jadpo_std::types::FailurePlan;
use jadpo_value::Value;

use crate::capability::{Answer, Call};
use crate::effects::{Given, Unanswered};
use crate::{Ctx, Failure, FaultKind, JsonCodecs};

/// The most bytes of an answer read: past it, the answer is refused as one
/// that may have acted.
pub const MOST_ANSWER: usize = 10 << 20;

/// What a provider's answer is read for (the driver's part of decoding,
/// area 11): a `200` that is really a failure, where its code is, and the
/// provider's codes for a key in use or reused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// The place, dotted, and the JSON value that marks a failure.
    pub failed_when: Option<(String, String)>,
    /// Where a failed answer's code is, dotted.
    pub error_code: Option<String>,
    /// How the operation's failures are read from a refusal: each one's
    /// code, the status it is refused with and the provider's own text for
    /// it.
    pub failures: Vec<FailureMatch>,
    pub in_use: Option<String>,
    pub reused: Option<String>,
    /// Whether the code is AWS's error type, `com.amazonaws.sqs#QueueDoesNotExist`,
    /// read as the failure's code it names, `queue_does_not_exist` (chunk
    /// 7.7c).
    pub aws: bool,
    /// What a `401` or `403` means, decided by where the request's
    /// credential came from (chunk 10.3f).
    pub rejected: Rejected,
    /// The header the provider's answers carry a request ID in, as its
    /// package's `request_id_header:` names it, in lowercase (chunk O2).
    pub request_id: Option<String>,
    /// Whether a success is read whole as `Bytes` (area 11, "Decoding";
    /// chunk C6c): its body, whatever it holds, carried as the JSON text
    /// of its Base64, as Jadpo's contract writes `Bytes`.
    pub whole: bool,
}

/// What a provider rejecting a call's credential, a `401` or `403`, means
/// (chunk 10.3f): decided by the credential's source
/// ([`Credential::rejected`]), since a setting's credential the provider
/// refuses is the connection's configuration, where a grant's is its
/// owner's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rejected {
    /// The connection's settings are wrong: `misconfigured`. A setting's
    /// credential's meaning, and a call's that sends none.
    #[default]
    Misconfigured,
    /// An OAuth grant's access token was refused (area 11, "Calling with
    /// a grant"; chunk K12b): a `401` is the grant's, read as
    /// `grant_revoked`, which the call renews the grant for and sends
    /// again, once, before it ends the grant; a `403` is the connection's
    /// still.
    Grant,
}

/// An AWS error type as the failure code it names: what follows its
/// namespace's `#`, in lower_snake_case.
pub fn aws_code(written: &str) -> String {
    let name = written.rsplit('#').next().unwrap_or(written);
    let name = name.split(':').next().unwrap_or(name);
    let mut out = String::new();
    for (at, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if at > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else if ch == '.' || ch == '-' {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    out
}

/// A provider operation's request, as the package driver sends it.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: HttpMethod,
    /// The whole address: scheme, host, path and query.
    pub url: String,
    /// Each header's name and value: the credential among them.
    pub headers: Vec<(String, String)>,
    /// The JSON body, for an operation that isn't a `GET` or `DELETE`.
    pub body: Option<String>,
    /// A body of bytes as sent, when it isn't JSON: what the S3 driver
    /// puts. Sent in place of `body`.
    pub raw_body: Option<Vec<u8>>,
    /// How long it waits for its answer.
    pub timeout_ms: u64,
    pub reading: Reading,
    /// Whether it may be sent again once it has left: its operation
    /// changes nothing, or is sent under its package's key (area 11,
    /// "What is sent again"). Set from its call's [`Repeat`] when the call
    /// takes it ([`crate::capability::Call::with_request`]); a host's HTTP
    /// sends only such a request again when a kept connection is dropped
    /// under it before any answer.
    ///
    /// [`Repeat`]: crate::capability::Repeat
    pub repeatable: bool,
    /// The request ID the provider answered with, as the package driver
    /// read it from the header `reading` names, kept for the call's span
    /// (chunk O2). Shared by its clones, since the driver reads the one it
    /// was handed.
    pub answered: Answered,
}

/// A provider's request ID, kept by the package driver as it reads the
/// answer; any two compare equal, so it never changes what a request is.
#[derive(Clone, Default)]
pub struct Answered(Rc<std::cell::RefCell<Option<String>>>);

impl Answered {
    /// Keeps the ID header `name` of an answer's `headers` carries, when it
    /// is one ([`crate::telemetry::incoming::opaque`]): a value past its
    /// bounds, or a header given twice, is refused, never kept.
    pub fn keep(&self, name: Option<&str>, headers: &[(String, String)]) {
        let Some(name) = name else {
            return;
        };
        let mut lines = headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name));
        let (Some((_, value)), None) = (lines.next(), lines.next()) else {
            return;
        };
        if value.len() > crate::telemetry::incoming::MOST_HEADER {
            return;
        }
        if let Some(id) = crate::telemetry::incoming::opaque(value) {
            *self.0.borrow_mut() = Some(id.to_string());
        }
    }

    /// Takes the ID kept, leaving none.
    pub fn take(&self) -> Option<String> {
        self.0.borrow_mut().take()
    }
}

impl PartialEq for Answered {
    fn eq(&self, _: &Answered) -> bool {
        true
    }
}

impl Eq for Answered {}

impl fmt::Debug for Answered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Answered")
    }
}

impl Request {
    /// The value of header `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Debug for Request {
    /// Its method and path only: never its query, headers or body, which
    /// hold the credential and the values sent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.url.split('?').next().unwrap_or_default();
        f.debug_struct("Request")
            .field("method", &self.method.word())
            .field("url", &path)
            .finish_non_exhaustive()
    }
}

/// What a provider answered.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The value of header `name`, in lowercase as headers are kept.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Debug for Response {
    /// Never its body.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// What a provider's answer is to the call ([`Answer`]), as the package
/// driver classifies it.
pub fn classify(request: &Request, response: &Response) -> Answer {
    if response.body.len() > MOST_ANSWER {
        return if request.reading.whole {
            Answer::TooLong
        } else {
            Answer::Unknown
        };
    }
    // An answer read whole (chunk C6c): a success's body is the value,
    // whatever it holds, carried as its Base64's JSON text.
    if request.reading.whole && (200..=299).contains(&response.status) {
        return Answer::Wire(Rc::from(whole_answer(&response.body)));
    }
    let text = String::from_utf8_lossy(&response.body);
    let json = if text.trim().is_empty() {
        Some(serde_json::Value::Null)
    } else {
        serde_json::from_str::<serde_json::Value>(&text).ok()
    };
    let reading = &request.reading;
    // The provider's text at `error_code:`, as it wrote it.
    let raw = || {
        let json = json.as_ref()?;
        match at_path(json, reading.error_code.as_deref()?)? {
            serde_json::Value::String(code) => Some(code.clone()),
            serde_json::Value::Number(code) => Some(code.to_string()),
            _ => None,
        }
    };
    // The same text as a failure's code reads it.
    let code = || {
        let raw = raw()?;
        Some(if reading.aws { aws_code(&raw) } else { raw })
    };
    // The operation's failure a refusal with `status` is, by its Jadpo
    // code; else the provider's code, which the call's site faults on.
    let failed = |status: u16| {
        let raw = raw();
        let code = code();
        match matched_failure(&reading.failures, status, raw.as_deref(), code.as_deref()) {
            Some(found) => Answer::Failed(found.to_string()),
            None => Answer::Failed(code.unwrap_or_default()),
        }
    };
    match response.status {
        200..=299 => {
            if let Some((path, equals)) = &reading.failed_when {
                let marked = serde_json::from_str::<serde_json::Value>(equals).ok();
                let found = json.as_ref().and_then(|json| at_path(json, path));
                if marked.is_some() && found == marked.as_ref() {
                    return failed(response.status);
                }
            }
            if json.is_none() {
                // Not JSON: decoding names it.
                return Answer::Wire(Rc::from(text.as_ref()));
            }
            Answer::Wire(Rc::from(if text.trim().is_empty() {
                "null"
            } else {
                text.as_ref()
            }))
        }
        // A redirect, which is never followed (area 11, question 9): the
        // connection's settings are wrong.
        300..=399 => Answer::Misconfigured,
        // A rejected credential, as its source says (chunk 10.3f).
        401 | 403 => match reading.rejected {
            Rejected::Grant if response.status == 401 => {
                Answer::Failed(jadpo_std::http::GRANT_REVOKED_CONDITION.to_string())
            }
            Rejected::Misconfigured | Rejected::Grant => Answer::Misconfigured,
        },
        // It did nothing: sending it again is safe, after the wait it
        // asks for, if any (chunk 7.2c2).
        408 | 429 => match retry_after(response) {
            Some(millis) => Answer::RetryAfter(millis),
            None => Answer::Unavailable,
        },
        400..=499 => match code() {
            Some(code) if reading.in_use.as_deref() == Some(code.as_str()) => Answer::Unavailable,
            // The key came with a different request: kept as the
            // provider's code, which the step reads (chunk 7.5b).
            Some(code) if reading.reused.as_deref() == Some(code.as_str()) => Answer::Failed(code),
            _ => failed(response.status),
        },
        // A server's error may come after it acted.
        _ => Answer::Unknown,
    }
}

/// `body`, an answer read whole, as the JSON text it is carried, recorded
/// and faked as (chunk C6c): its Base64 in a string, as Jadpo's contract
/// writes `Bytes`.
pub fn whole_answer(body: &[u8]) -> String {
    format!("\"{}\"", jadpo_value::encoding::to_base64(body))
}

/// What a fault says of `name`, a call whose answer read whole was longer
/// than [`MOST_ANSWER`] (chunk C6c).
pub fn too_long(name: &str) -> String {
    format!(
        "{name} answered more than the {} MB an answer read whole may hold, so it wasn't read",
        MOST_ANSWER >> 20
    )
}

/// The wait a refusal's `Retry-After` asks for, in milliseconds: a whole
/// number of seconds (RFC 9110 §10.2.3); a date, which says when rather
/// than how long, is read as no wait given.
fn retry_after(response: &Response) -> Option<u64> {
    let (_, value) = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))?;
    let seconds: u64 = value.trim().parse().ok()?;
    seconds.checked_mul(1000)
}

/// How long to wait before sending a call again after attempt `attempt`
/// (1 for the first), with `left` milliseconds left of its `retry:` and of
/// its invocation's time, whichever ends sooner (chunk 7.9d): the
/// provider's `Retry-After` when it gave one, otherwise [`RETRY_BASE_MS`]
/// doubled for each attempt before, drawn evenly from zero to that ceiling
/// with `random`'s eight bytes (full jitter), or the ceiling itself without
/// them. `None` when the wait would outlast what is left.
pub fn retry_wait(
    attempt: u32,
    asked: Option<u64>,
    left: u64,
    random: Option<[u8; 8]>,
) -> Option<u64> {
    let wait = match asked {
        Some(asked) => asked,
        None => {
            let ceiling = RETRY_BASE_MS.saturating_mul(1 << attempt.saturating_sub(1).min(20));
            match random {
                Some(bytes) => u64::from_be_bytes(bytes) % (ceiling + 1),
                None => ceiling,
            }
        }
    };
    (wait < left).then_some(wait)
}

/// The value at `path`, dotted from the root of `json`: object members by
/// name, list items by number.
pub fn at_path<'j>(json: &'j serde_json::Value, path: &str) -> Option<&'j serde_json::Value> {
    path.split('.').try_fold(json, |at, step| match at {
        serde_json::Value::Object(members) => members.get(step),
        serde_json::Value::Array(items) => items.get(step.parse::<usize>().ok()?),
        _ => None,
    })
}

// --- the key ------------------------------------------------------------------

/// The idempotency key a keyed call sends (area 11, "Calling"; area 12,
/// "Keys"): `jd1_` and 32 base32 characters of a SHA-256 over the
/// application, the environment, the connection, the caller's scope, the
/// action's key, the step and the key's generation, each given by its
/// length so no two sets of parts run together; cut to `max_length` where
/// the provider takes fewer than its 36 characters.
pub fn key(parts: &KeyParts<'_>, max_length: Option<u32>) -> String {
    let mut hashed = Vec::new();
    for part in [
        parts.application,
        parts.environment,
        parts.connection,
        parts.scope,
        parts.action,
    ] {
        hashed.extend_from_slice(&(part.len() as u64).to_be_bytes());
        hashed.extend_from_slice(part.as_bytes());
    }
    hashed.extend_from_slice(&u64::from(parts.step).to_be_bytes());
    hashed.extend_from_slice(&u64::from(parts.generation).to_be_bytes());
    let digest = jadpo_value::hash::sha256(&hashed);
    let mut key = String::from("jd1_");
    key.push_str(&base32(digest.get(..20).unwrap_or(&digest)));
    if let Some(most) = max_length.and_then(|most| usize::try_from(most).ok())
        && key.len() > most
    {
        key.truncate(most);
    }
    key
}

/// What a key is derived from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyParts<'a> {
    pub application: &'a str,
    /// The provider's environment, `live` or `sandbox`, or the address a
    /// connection's `host:` gives.
    pub environment: &'a str,
    pub connection: &'a str,
    pub scope: &'a str,
    pub action: &'a str,
    /// The call's place among the action's keyed calls, from 1.
    pub step: u32,
    /// How many times its key was replaced (a provider's `new_key_on:`,
    /// with multi-step calls): 0.
    pub generation: u32,
}

/// RFC 4648's base32 in lower case, without padding.
fn base32(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut held: u32 = 0;
    let mut bits = 0;
    for byte in bytes {
        held = (held << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let at = ((held >> bits) & 31) as usize;
            out.push(char::from(*LETTERS.get(at).unwrap_or(&b'a')));
        }
    }
    if bits > 0 {
        let at = ((held << (5 - bits)) & 31) as usize;
        out.push(char::from(*LETTERS.get(at).unwrap_or(&b'a')));
    }
    out
}

// --- credentials --------------------------------------------------------------

/// Each connection's credential, by its place in the provider plan: the
/// secret setting's text, held apart from the values code reads, since
/// code never reads a credential (area 10, "Secrets"). Beside them, each
/// webhook's secret, by its place in the plan's webhooks, with the value
/// it replaced while a deployment rotates it (chunk 7.7).
#[derive(Clone, Default)]
pub struct Credentials {
    held: Vec<Option<String>>,
    /// Each AWS connection's access key id, beside its secret (chunk 7.7c).
    key_ids: Vec<Option<String>>,
    webhooks: Vec<Option<(String, Option<String>)>>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field(
                "held",
                &self.held.iter().filter(|held| held.is_some()).count(),
            )
            .field(
                "webhooks",
                &self.webhooks.iter().filter(|held| held.is_some()).count(),
            )
            .finish()
    }
}

impl Credentials {
    /// The credentials `values` hold for the package connections in
    /// `table`, the plan's connections table, by their numbers there, and
    /// the secrets for `plan`'s webhooks.
    pub fn read(
        table: &[jadpo_std::connections::Connection],
        plan: Option<&ProviderPlan>,
        values: &crate::config::ConfigValues,
    ) -> Credentials {
        let package = |at: usize| {
            jadpo_std::connections::package(table, u32::try_from(at).unwrap_or(u32::MAX))
        };
        // A setting's credential, the connection's for every call.
        let setting = |at: usize| match package(at)?.credential?.source {
            CredentialSource::Setting { secret, key_id } => Some((secret, key_id)),
            // A grant's token is read for each call, from its owner's store.
            CredentialSource::Grant { .. } => None,
        };
        Credentials {
            held: (0..table.len())
                .map(|at| {
                    let (secret, _) = setting(at)?;
                    values.text_at(secret).map(str::to_string)
                })
                .collect(),
            key_ids: (0..table.len())
                .map(|at| {
                    let (_, key_id) = setting(at)?;
                    values.text_at(key_id?).map(str::to_string)
                })
                .collect(),
            webhooks: plan
                .map(|plan| plan.webhooks.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|webhook| {
                    let current = values.text_at(webhook.secret)?.to_string();
                    let previous = values.previous_at(webhook.secret).map(str::to_string);
                    Some((current, previous))
                })
                .collect(),
        }
    }

    /// The credential of the connection at `at` in the plan.
    pub fn get(&self, at: u32) -> Option<&str> {
        self.held.get(at as usize)?.as_deref()
    }

    /// The access key id of the AWS connection at `at` in the plan.
    pub fn key_id(&self, at: u32) -> Option<&str> {
        self.key_ids.get(at as usize)?.as_deref()
    }

    /// The secrets the webhook at `at` in the plan is checked with: its
    /// current one, then the one it replaced while that is still given.
    pub fn webhook(&self, at: usize) -> Vec<&str> {
        match self.webhooks.get(at) {
            Some(Some((current, previous))) => std::iter::once(current.as_str())
                .chain(previous.as_deref())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Credentials given as they are, by the connection's place: for a
    /// test.
    pub fn given(held: Vec<Option<String>>) -> Credentials {
        Credentials {
            held,
            key_ids: Vec::new(),
            webhooks: Vec::new(),
        }
    }

    /// Access key ids given as they are, by the connection's place: for a
    /// test.
    pub fn with_key_ids(mut self, key_ids: Vec<Option<String>>) -> Credentials {
        self.key_ids = key_ids;
        self
    }

    /// Webhook secrets given as they are, by the webhook's place: for a
    /// test.
    pub fn with_webhooks(mut self, secrets: Vec<Option<String>>) -> Credentials {
        self.webhooks = secrets
            .into_iter()
            .map(|secret| secret.map(|secret| (secret, None)))
            .collect();
        self
    }
}

/// A connection's credential as one call sends it (chunk 10.3f): resolved
/// from its source by the call's asynchronous caller ([`credential`]) and
/// handed to the request, which only sends it as its scheme says.
pub struct Credential<'a> {
    /// The secret: a bearer token, `user:password`, an API key, an AWS
    /// secret access key.
    pub(crate) secret: Cow<'a, str>,
    /// An AWS access key id, beside its secret.
    pub(crate) key_id: Option<Cow<'a, str>>,
    /// What the provider rejecting it means.
    pub(crate) rejected: Rejected,
}

impl fmt::Debug for Credential<'_> {
    /// Never its secret or key id.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credential")
            .field("rejected", &self.rejected)
            .finish_non_exhaustive()
    }
}

/// The credential a call through the connection at `at`, made as `plan`
/// says, sends (chunk 10.3f): none when its package sends none, and
/// `misconfigured` when its source holds nothing. A setting's is the one
/// the program started with, `credentials`; the caller resolves it before
/// the request is made, so a source that has to be read and renewed, a
/// grant, is resolved there too.
pub(crate) fn credential<'a>(
    credentials: &'a Credentials,
    plan: &ConnectionPlan,
    at: u32,
) -> Result<Option<Credential<'a>>, Unready> {
    let Some(credential) = &plan.credential else {
        return Ok(None);
    };
    match credential.source {
        CredentialSource::Setting { key_id, .. } => {
            let secret = credentials.get(at).ok_or(Unready::Misconfigured)?;
            let key_id = match key_id {
                Some(_) => Some(Cow::Borrowed(
                    credentials.key_id(at).ok_or(Unready::Misconfigured)?,
                )),
                None => None,
            };
            Ok(Some(Credential {
                secret: Cow::Borrowed(secret),
                key_id,
                rejected: Rejected::Misconfigured,
            }))
        }
        // Read for each call by [`made`], from the grant it names; nothing
        // else calls through a grant.
        CredentialSource::Grant { .. } => Err(Unready::Misconfigured),
    }
}

// --- the call -----------------------------------------------------------------

/// What runs a package's own functions at a call's site (area 11,
/// "Decoding"; chunk 7.2c2): a field's `decode:` and `encode:`, and an
/// operation's whole-answer `decode:`, each pure. The executor, which runs
/// every other function: each finds the function by its key through its
/// plan and runs it ([`crate::Executor::function`], chunk 8.1e).
pub trait Functions {
    /// Runs the package's function with identity key `function` on `args`,
    /// from the site numbered `at` in the frame on top of `ctx`: what it
    /// gives, or a description of how it ended instead, its failure's code
    /// or its fault, never a value.
    fn function(
        &self,
        ctx: &mut Ctx<'_>,
        function: &str,
        args: Vec<Value>,
        at: u32,
    ) -> Result<Value, String>;
}

impl<E: crate::Executor + ?Sized> Functions for E {
    fn function(
        &self,
        ctx: &mut Ctx<'_>,
        function: &str,
        args: Vec<Value>,
        at: u32,
    ) -> Result<Value, String> {
        match self.plan().callable(function) {
            Some(callable) => crate::Executor::function(self, ctx, callable, args, at),
            None => Err(format!("`{function}`, which the plan doesn't have")),
        }
    }
}

/// An executor reached through a reference, as the package's functions'
/// runner (chunk 8.1e).
#[cfg(feature = "testing")]
pub(crate) struct Through<'e>(pub(crate) &'e dyn crate::Executor);

#[cfg(feature = "testing")]
impl Functions for Through<'_> {
    fn function(
        &self,
        ctx: &mut Ctx<'_>,
        function: &str,
        args: Vec<Value>,
        at: u32,
    ) -> Result<Value, String> {
        Functions::function(self.0, ctx, function, args, at)
    }
}

/// The site a call is made from: what it reads of the answer, whether it
/// maps `timed_out:`, and what runs the package's functions there.
#[derive(Clone, Copy)]
pub struct Site<'a> {
    pub call: &'a CallSite,
    pub functions: &'a dyn Functions,
    /// The site's number in the frame on top of the context.
    pub at: u32,
}

impl fmt::Debug for Site<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Site")
            .field("call", self.call)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// The package's field decoders and encoders run at a call's site, for
/// the codecs on the provider's wire ([`jadpo_value::json::Coder`]),
/// keeping how the first that ended without a value ended.
pub(crate) struct SiteCoder<'c, 'x> {
    pub(crate) ctx: RefCell<&'c mut Ctx<'x>>,
    pub(crate) functions: &'c dyn Functions,
    pub(crate) at: u32,
    pub(crate) ended: RefCell<Option<String>>,
    /// Whether a secret value goes out as itself: true only for the one
    /// request sent to a provider.
    pub(crate) sends_secrets: bool,
    /// Set when a secret value is written, so what is shown of a call
    /// needs writing again.
    pub(crate) wrote_secret: Cell<bool>,
}

impl fmt::Debug for SiteCoder<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiteCoder")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

impl SiteCoder<'_, '_> {
    pub(crate) fn run(&self, function: &str, value: Value) -> Option<Value> {
        let mut ctx = self.ctx.borrow_mut();
        match self
            .functions
            .function(&mut ctx, function, vec![value], self.at)
        {
            Ok(value) => Some(value),
            Err(how) => {
                self.ended.borrow_mut().get_or_insert(how);
                None
            }
        }
    }
}

impl jadpo_value::json::Coder for SiteCoder<'_, '_> {
    fn decode(&self, function: &str, wire: Value) -> Option<Value> {
        self.run(function, wire)
    }

    fn encode(&self, function: &str, value: Value) -> Option<Value> {
        self.run(function, value)
    }

    fn unwritten(&self, rule: &str) {
        self.ended
            .borrow_mut()
            .get_or_insert_with(|| format!("`{rule}`"));
    }

    fn writes_secrets(&self) -> bool {
        self.wrote_secret.set(true);
        self.sends_secrets
    }
}

/// What a provider call runs with besides its input: the program's
/// provider plan, the codecs its operations' types are written and read
/// with, and its failures.
#[derive(Clone, Copy)]
pub struct Providers<'a> {
    pub plan: &'a ProviderPlan,
    /// The plan's connections table, whose package connections the
    /// operations are called through (chunk 8.1d).
    pub connections: &'a [jadpo_std::connections::Connection],
    pub json: JsonCodecs<'a>,
    pub failures: &'a [FailurePlan],
    pub credentials: &'a Credentials,
    /// The application's name, which every key is derived from.
    pub application: &'a str,
    /// Each operation's recording's text, by its number, from the plan's
    /// dev and test section (chunk 8.1e): what `jadpo dev`'s fake answers
    /// from.
    #[cfg(feature = "testing")]
    pub recordings: &'a std::collections::BTreeMap<u32, String>,
}

impl<'a> Providers<'a> {
    /// The number of connection `connection` in the plan's connections
    /// table; `u32::MAX` for one it doesn't have.
    pub fn number(&self, connection: &str) -> u32 {
        jadpo_std::connections::named(self.connections, connection).map_or(u32::MAX, |(at, _)| at)
    }

    /// The operation numbered `number`, with how calls through its
    /// connection are made and the connection's name.
    pub fn numbered(
        &self,
        number: u32,
    ) -> Option<(&'a ConnectionPlan, &'a OperationPlan, &'a str)> {
        let (plan, op) = self.plan.numbered(self.connections, number)?;
        let connection = self.connections.get(op.connection as usize)?;
        Some((plan, op, connection.name.as_str()))
    }

    /// Operation `operation` (`bookings.create`) of connection
    /// `connection`, with how calls through the connection are made.
    pub fn operation(
        &self,
        connection: &str,
        operation: &str,
    ) -> Option<(&'a ConnectionPlan, &'a OperationPlan)> {
        self.plan.operation(self.connections, connection, operation)
    }
}

impl fmt::Debug for Providers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Providers")
            .field("operations", &self.plan.operations.len())
            .finish_non_exhaustive()
    }
}

/// What a provider call gives the site that made it.
#[derive(Debug)]
pub enum Done {
    Value(Value),
    /// The operation's own failure, which the call's `attempt` maps, or
    /// what the runtime raises in its place: `unavailable`,
    /// `misconfigured`, `outcome_unknown`.
    Failed(Box<Failure>),
    Fault(FaultKind),
}

/// The settings a call through `connection` reads, by number: its
/// environment's, or its `host:`'s, whose values [`call`] reads at the
/// call's context.
pub fn settings_read(connection: &ConnectionPlan) -> Vec<u32> {
    connection.address_settings()
}

/// A provider call's site in a program, as an executor hands it to
/// [`call`] (chunk 7.9e): the plan it is made in and its site, which names
/// the operation it calls by number (chunk 8.1d2).
#[derive(Clone, Copy)]
pub struct Calling<'a> {
    pub plan: crate::Plan<'a>,
    pub site: Site<'a>,
}

impl fmt::Debug for Calling<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Calling")
            .field("site", &self.site)
            .finish_non_exhaustive()
    }
}

/// A call's site that reads the whole answer of the operation numbered
/// `number`: the runtime's own calls' (an email through a mail package, a
/// queue's receive and acknowledgement, a poll) and `jadpo package
/// record`'s.
pub fn whole_site(number: u32) -> CallSite {
    CallSite {
        called: jadpo_std::provider::Called::Operation(number),
        ..CallSite::default()
    }
}

/// Calls the operation `calling.site` names with `input`, from `ctx` at
/// that site: what both executors run at a call's site, and the runtime's
/// own calls too (an email through a mail package, a queue's, a poll's).
/// A package action's own operation goes through the connection the
/// action was called through (`Ctx::package_connection`). The program's
/// connections come from `calling.plan`, their credentials and the values
/// of the settings its address reads from what `ctx` reaches: a test's
/// own, else the ones the program started with (chunk 7.9e).
pub async fn call(ctx: &mut Ctx<'_>, calling: Calling<'_>, input: Option<Value>) -> Done {
    call_for(ctx, calling, input, None).await
}

/// [`call`] through a connection whose credential is an OAuth grant, with
/// the grant of `owner`, the record its `on_behalf_of:` names (area 11,
/// "Calling with a grant"; chunk K12b); a package action's own operation
/// uses the grant its action was called with.
pub async fn call_for(
    ctx: &mut Ctx<'_>,
    calling: Calling<'_>,
    input: Option<Value>,
    owner: Option<[u8; 16]>,
) -> Done {
    let started = ctx.started();
    let Some(providers) = calling.plan.providers(&started) else {
        return Done::Fault(FaultKind::Defect(
            "a provider called in a program with no provider plan".into(),
        ));
    };
    let through = ctx
        .package_connection()
        .and_then(|connection| jadpo_std::connections::named(providers.connections, connection))
        .map(|(at, _)| at);
    let Some(number) = providers.plan.called(calling.site.call.called, through) else {
        return Done::Fault(FaultKind::Defect(
            "a provider's operation the plan doesn't have".into(),
        ));
    };
    let settings = match providers.numbered(number) {
        Some((plan, _, _)) => ctx.settings_of(settings_read(plan)),
        None => Vec::new(),
    };
    // A `File` the input holds is sent as its bytes, read from its store
    // before the request is made (area 11, "Types"; chunk B14).
    let input = match input {
        Some(value) if crate::files::holds_stored(&value) => {
            match Box::pin(crate::files::with_bytes(ctx, &value)).await {
                crate::files::Done::Value(sent) => Some(sent),
                crate::files::Done::Failed(failure) => return Done::Failed(failure),
                crate::files::Done::Fault(kind) => return Done::Fault(kind),
                crate::files::Done::Broke(_) => {
                    return Done::Fault(FaultKind::Defect(
                        "a store of files refused to read a file sent to a provider".into(),
                    ));
                }
            }
        }
        other => other,
    };
    let grants = calling
        .plan
        .routes
        .and_then(|routes| routes.identity.as_ref())
        .and_then(|identity| identity.grants.as_ref());
    let owner = owner.or_else(|| ctx.package_owner());
    let done = made(
        ctx,
        &providers,
        number,
        input,
        &settings,
        calling.site,
        (grants, owner),
    )
    .await;
    // What it answered, for `jadpo test new --from` (chunk E0c).
    if ctx.watching()
        && let Some((_, op, connection)) = providers.numbered(number)
    {
        let answer = match &done {
            Done::Value(value) => Some(Ok(value.clone())),
            Done::Failed(failure) => Some(Err(failure.code.clone())),
            Done::Fault(_) => None,
        };
        if let Some(answer) = answer {
            ctx.timeline_called(format!("{connection}.{}", op.name), answer);
        }
    }
    done
}

/// [`call`] of the operation numbered `number`, with `providers` and the
/// values `settings` gives the settings [`settings_read`] names.
#[allow(clippy::too_many_arguments)]
async fn made(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    number: u32,
    input: Option<Value>,
    settings: &[(u32, Value)],
    site: Site<'_>,
    (grants, owner): (Option<&jadpo_std::http::GrantsPlan>, Option<[u8; 16]>),
) -> Done {
    let Some((plan, op, connection)) = providers.numbered(number) else {
        return Done::Fault(FaultKind::Defect(
            "a provider's operation the plan doesn't have".into(),
        ));
    };
    // A published event's call is safe to send again whatever its
    // operation says, since its message carries the event's id (chunk
    // J5b): no answer is tried again, never parked.
    let again;
    let op = if site.call.again && op.repeat == Repeat::Unkeyed {
        again = OperationPlan {
            repeat: Repeat::Safe,
            ..op.clone()
        };
        &again
    } else {
        op
    };
    let operation = op.name.as_str();
    let name = format!("{connection}.{operation}");
    let at = op.connection;
    let made = Call::new(
        connection,
        operation,
        input.clone().unwrap_or(Value::Unit),
        op.repeat,
    );
    // A grant's access token, read from its owner's store and renewed
    // there before the request is made (area 11, "Calling with a grant";
    // chunk K12b).
    let grant = match plan.credential.map(|credential| credential.source) {
        Some(CredentialSource::Grant { grant }) => {
            let Some(owner) = owner else {
                return Done::Fault(FaultKind::Defect(format!(
                    "`{connection}.{operation}` was called through a grant naming no owner"
                )));
            };
            let Some(found) =
                grants.and_then(|grants| crate::grant_calls::Grant::of(grants, grant, owner))
            else {
                return Done::Fault(FaultKind::Defect(
                    "a grant connection the plan doesn't have".into(),
                ));
            };
            Some(found)
        }
        _ => None,
    };
    let mut held = None;
    if let Some(grant) = grant {
        match crate::boxed(|| crate::grant_calls::token(ctx, grant, None)).await {
            Ok(token) => held = Some(token),
            Err(unready) => {
                let now = ctx.now();
                ctx.capabilities_mut().refused(&made, now);
                return ungranted(unready, site, &name);
            }
        }
    }
    // Resolved here, before the request is made, so a source read from a
    // store resolves the same way (chunk 10.3f).
    let resolved = match &held {
        Some(token) => Ok(Some(Credential {
            secret: Cow::Borrowed(token.access.as_str()),
            key_id: None,
            rejected: Rejected::Grant,
        })),
        None => credential(providers.credentials, plan, at),
    };
    let made_request = resolved.and_then(|credential| {
        request(
            ctx,
            providers,
            (connection, plan, op, at),
            input.as_ref(),
            settings,
            credential.as_ref(),
            site,
            None,
        )
    });
    let Made {
        mut request,
        fields,
        keying,
        shown,
    } = match made_request {
        Ok(made) => made,
        Err(Unready::Misconfigured) => {
            let now = ctx.now();
            ctx.capabilities_mut().refused(&made, now);
            return Done::Failed(Box::new(crate::misconfigured()));
        }
        Err(Unready::Fault(kind)) => return Done::Fault(kind),
    };
    // What a `GET` runs was proved to make no changing call (chunk G2).
    if op.changes && ctx.running_read_only() {
        return Done::Fault(FaultKind::Defect(crate::boundary::READ_ONLY_CHANGE.into()));
    }
    // A step of an action with several changing calls (area 12; chunk
    // 7.5b): given its recorded answer back, or sent at its place.
    let did_nothing = did_nothing(providers, op);
    let comes = crate::outside::comes_from(
        ctx,
        crate::outside::Asking {
            step: Some(crate::steps::Proposed {
                operation: &name,
                fields,
                repeat: op.repeat,
                changes: op.changes,
                window_ms: plan
                    .idempotency
                    .as_ref()
                    .and_then(|idempotency| idempotency.window_ms),
                did_nothing: &did_nothing,
            }),
            rerun: None,
        },
    )
    .await;
    let step = match comes {
        Ok(crate::outside::Comes::Send(place)) => place.step,
        Ok(crate::outside::Comes::Recorded { answered, at }) => {
            // Logged as the step it is (chunk 7.5f).
            let mut made = made;
            made.step = at;
            return replayed(ctx, providers, op, &name, made, answered, site);
        }
        Ok(crate::outside::Comes::Reused(_) | crate::outside::Comes::Opened(_)) => {
            return Done::Fault(FaultKind::Defect(
                "a provider's call given back a model's answer".into(),
            ));
        }
        Err(Unanswered::Failed(code)) => return failed(providers, op, &name, &code),
        Err(Unanswered::Failure(failure)) => return Done::Failed(failure),
        Err(Unanswered::Fault(kind)) => return Done::Fault(kind),
    };
    // The key it goes under, which a fake keeps its answer under as the
    // provider would (chunk 7.5d).
    let mut sent_key = None;
    if let Some(keying) = &keying
        && let Some(header) = keying.header(providers, plan, step.map_or(0, |at| at.key_generation))
    {
        sent_key = Some(crate::capability::SentKey {
            key: header.1.clone(),
            reused: plan
                .idempotency
                .as_ref()
                .and_then(|idempotency| idempotency.reused.clone()),
            did_nothing: did_nothing.clone(),
        });
        request.headers.push(header);
    }
    // What the development call log shows of the request (chunk 7.2d).
    let shown = ctx.host().call_log().map(|_| {
        let (url, body) = match shown {
            Some(shown) => (shown.url, shown.body),
            None => (request.url.clone(), request.body.clone()),
        };
        (request.method.word(), url, body)
    });
    let mut made = made.with_request(request);
    made.step = step;
    made.key = sent_key;
    let mut step = step;
    let sending = crate::outside::Sending::provider(plan, ctx.host());
    let mut answer = match crate::outside::send(ctx, &made, sending).await {
        Ok(sent) => sent.whole(),
        Err(Unanswered::Failed(code)) => return failed(providers, op, &name, &code),
        Err(Unanswered::Failure(failure)) => return Done::Failed(failure),
        Err(Unanswered::Fault(kind)) => return Done::Fault(kind),
    };
    // The provider's "use a new key" (its package's `new_key_on:`): the
    // key can't be used again, so the call goes again, once, under the
    // next key generation, which a step's record keeps first so a rerun
    // sends under it too (area 11, "Keys and windows"; chunk 7.5c).
    let new_key_on = plan
        .idempotency
        .as_ref()
        .and_then(|idempotency| idempotency.new_key_on.as_deref());
    if let (Answer::Failed(code), Some(keying), Some(marker)) = (&answer, &keying, new_key_on)
        && code == marker
    {
        let next = match step {
            Some(at) => match crate::steps::new_key(ctx, at).await {
                Ok(next) => Some(next),
                Err(Unanswered::Failed(code)) => return failed(providers, op, &name, &code),
                Err(Unanswered::Failure(failure)) => return Done::Failed(failure),
                Err(Unanswered::Fault(kind)) => return Done::Fault(kind),
            },
            None => None,
        };
        let generation = next.map_or(1, |at| at.key_generation);
        if let Some((header, key)) = keying.header(providers, plan, generation)
            && let Some(request) = made.request.as_mut()
        {
            request
                .headers
                .retain(|(name, _)| !name.eq_ignore_ascii_case(&header));
            if let Some(sent) = made.key.as_mut() {
                sent.key.clone_from(&key);
            }
            request.headers.push((header, key));
        }
        step = next;
        made.step = next;
        let sending = crate::outside::Sending::provider(plan, ctx.host());
        answer = match crate::outside::send(ctx, &made, sending).await {
            Ok(sent) => sent.whole(),
            Err(Unanswered::Failed(code)) => return failed(providers, op, &name, &code),
            Err(Unanswered::Failure(failure)) => return Done::Failed(failure),
            Err(Unanswered::Fault(kind)) => return Done::Fault(kind),
        };
    }
    // A grant's token refused: renewed, unless another call renewed it
    // since, and sent again, once; refused again, or not renewable, the
    // grant is ended and the call fails `grant_revoked` (chunk K12b). A
    // `401` acts on nothing, so sending it again is safe.
    if let (Some(grant), Some(refused)) = (grant, held.as_ref())
        && matches!(&answer, Answer::Failed(code) if code == jadpo_std::http::GRANT_REVOKED_CONDITION)
    {
        let newer = crate::boxed(|| crate::grant_calls::token(ctx, grant, Some(refused))).await;
        let newer = match newer {
            Ok(newer) => newer,
            Err(unready) => return ungranted(unready, site, &name),
        };
        if let Some(request) = made.request.as_mut() {
            request
                .headers
                .retain(|(header, _)| !header.eq_ignore_ascii_case("authorization"));
            request.headers.push((
                "authorization".to_string(),
                format!("Bearer {}", newer.access),
            ));
        }
        let sending = crate::outside::Sending::provider(plan, ctx.host());
        answer = match crate::boxed(|| crate::outside::send(ctx, &made, sending)).await {
            Ok(sent) => sent.whole(),
            Err(Unanswered::Failed(code)) => return failed(providers, op, &name, &code),
            Err(Unanswered::Failure(failure)) => return Done::Failed(failure),
            Err(Unanswered::Fault(kind)) => return Done::Fault(kind),
        };
        if matches!(&answer, Answer::Failed(code) if code == jadpo_std::http::GRANT_REVOKED_CONDITION)
        {
            let ended = crate::boxed(|| crate::grant_calls::end_refused(ctx, grant, &newer)).await;
            return ungranted(ended, site, &name);
        }
    }
    // A fake's generated default or recording, made as the provider
    // would send it, is an answer as sent from here: a step keeps it as it
    // keeps any other.
    #[cfg(feature = "testing")]
    let answer = match answer {
        Answer::Generated => Answer::Wire(crate::fakes::default_answer(ctx, providers, op)),
        Answer::Recorded => Answer::Wire(recorded_answer(ctx, providers, op, number)),
        other => other,
    };
    if let Some(at) = step
        && let Err(unanswered) = keep(ctx, plan, op, at, &answer, &did_nothing).await
    {
        return match unanswered {
            Unanswered::Failed(code) => failed(providers, op, &name, &code),
            Unanswered::Failure(failure) => Done::Failed(failure),
            Unanswered::Fault(kind) => Done::Fault(kind),
        };
    }
    let mut sent: Option<Rc<str>> = None;
    // No answer in time from a call safe to send again is the site's
    // `timed_out`, which its `attempt` maps (chunk 7.2c2).
    let done = if answer == Answer::TimedOut && site.call.timed_out && op.repeat != Repeat::Unkeyed
    {
        Done::Failed(Box::new(timed_out()))
    } else if answer == Answer::TooLong {
        // An answer read whole past the limit (chunk C6c): reading it
        // again gives the same, so it is never tried again.
        Done::Fault(FaultKind::Provider(too_long(&format!("`{name}`"))))
    } else {
        match crate::effects::answered(op.repeat, answer) {
            Ok(Given::Value(value)) => Done::Value(value),
            Ok(Given::Wire(text)) => {
                let done = decode(ctx, providers, op, &name, &text, site);
                // An answer it couldn't read is told to the driver that
                // answered, which a contract run's sandbox keeps (chunk
                // R10b).
                if matches!(done, Done::Fault(FaultKind::Provider(_)))
                    && let Some(driver) = ctx.host().capability(connection)
                {
                    driver.undecodable(&made, &text);
                }
                sent = Some(text);
                done
            }
            // A package's fake answering with the operation's generated
            // default, made as the provider would send it and read back as
            // any answer is (area 11, "Tests and fakes"; chunk 7.2d).
            #[cfg(feature = "testing")]
            Ok(Given::Generated) => {
                let text = crate::fakes::default_answer(ctx, providers, op);
                let done = decode(ctx, providers, op, &name, &text, site);
                sent = Some(text);
                done
            }
            // A package's fake answering from the operation's recording,
            // its placeholders filled with generated values of their types
            // (area 11, "Provider calls in development"; chunk 7.2d2).
            #[cfg(feature = "testing")]
            Ok(Given::Recorded) => {
                let text = recorded_answer(ctx, providers, op, number);
                let done = decode(ctx, providers, op, &name, &text, site);
                sent = Some(text);
                done
            }
            Err(Unanswered::Failed(code)) => failed(providers, op, &name, &code),
            Err(Unanswered::Failure(failure)) => Done::Failed(failure),
            Err(Unanswered::Fault(kind)) => Done::Fault(kind),
        }
    };
    if let (Some((method, url, body)), Some(log)) = (shown, ctx.host().call_log())
        && let Some(logged) = ctx.capabilities().calls().last()
    {
        log.seen(&crate::call_log::Seen {
            connection,
            operation,
            request_id: ctx.request_id(),
            at: logged.at,
            source: logged.source,
            took_ms: logged.took_ms,
            method,
            url: &url,
            body: body.as_deref(),
            answer: sent.as_deref(),
            ended: &logged.ended,
            values: None,
        });
    }
    done
}

/// The codes of `op`'s own failures whose kind says it did nothing,
/// `unavailable` or `rate_limited`: one answered so is sent again under its
/// key, never kept as its answer (area 12, "A step in doubt"; chunk 7.9a).
fn did_nothing(providers: &Providers<'_>, op: &OperationPlan) -> Vec<String> {
    op.failures
        .iter()
        .filter_map(|key| providers.failures.iter().find(|plan| plan.key == *key))
        .filter(|plan| matches!(plan.kind.as_deref(), Some("unavailable" | "rate_limited")))
        .map(|plan| plan.code.clone())
        .collect()
}

/// Keeps what step `at`, a call of `op` through `plan`, was answered
/// (chunk 7.5b): an answer as sent, or one of its own failures, which a
/// rerun gives back; nothing for an answer that may not be the last, or a
/// failure whose code is among `did_nothing` (chunk 7.9a), so the step
/// stays in doubt and is sent again under its key. A provider that says
/// the key came with a different request stops the action as `diverged`;
/// one that replays a failed answer under its key parks a server's error
/// as `outcome_unknown`, since sending it again only repeats it.
async fn keep(
    ctx: &mut Ctx<'_>,
    plan: &ConnectionPlan,
    op: &OperationPlan,
    at: crate::steps::StepAt,
    answer: &Answer,
    did_nothing: &[String],
) -> Result<(), Unanswered> {
    use crate::steps::Answered;
    let idempotency = plan.idempotency.as_ref();
    match answer {
        Answer::Wire(text) => crate::steps::answered(ctx, at, Answered::Wire(text.clone())).await,
        Answer::Failed(code)
            if idempotency.and_then(|idempotency| idempotency.reused.as_deref())
                == Some(code.as_str()) =>
        {
            Err(crate::steps::reused(ctx, at).await)
        }
        Answer::Failed(code) if did_nothing.contains(code) => Ok(()),
        Answer::Failed(code) => {
            crate::steps::answered(ctx, at, Answered::Failed(code.clone())).await
        }
        Answer::Unknown
            if op.repeat == Repeat::Keyed
                && idempotency.is_some_and(|idempotency| idempotency.replays_failures) =>
        {
            Err(Unanswered::Failure(Box::new(crate::outcome_unknown())))
        }
        _ => Ok(()),
    }
}

/// What step `answered`, a call of `op` its record answered before, gives
/// its site without being sent (chunk 7.5b): logged as replayed, then
/// decoded with the current package as any answer is, or raised as the
/// failure it was.
fn replayed(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    op: &OperationPlan,
    name: &str,
    made: Call,
    answered: crate::steps::Answered,
    site: Site<'_>,
) -> Done {
    use crate::steps::Answered;
    let answer = match &answered {
        Answered::Wire(text) => Answer::Wire(text.clone()),
        Answered::Failed(code) => Answer::Failed(code.clone()),
        Answered::Done => Answer::Value(Value::Unit),
    };
    crate::outside::given_back(ctx, &made, &answer);
    match answered {
        Answered::Wire(text) => decode(ctx, providers, op, name, &text, site),
        Answered::Failed(code) => failed(providers, op, name, &code),
        Answered::Done => Done::Value(Value::Unit),
    }
}

/// Operation `op`'s recording with its placeholders filled, as its
/// provider would send it; its generated default when it keeps none, or
/// one that isn't JSON.
#[cfg(feature = "testing")]
fn recorded_answer(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    op: &OperationPlan,
    number: u32,
) -> Rc<str> {
    let now = ctx.now();
    let filled = providers.recordings.get(&number).and_then(|text| {
        let mut uuid = || crate::fakes::uuid_text(ctx.new_id().unwrap_or_default());
        let mut making = crate::fakes::Making {
            now,
            uuid: &mut uuid,
        };
        crate::recorded::filled(&providers.json, op, text, &mut making)
    });
    match filled {
        Some(text) => Rc::from(text),
        None => crate::fakes::default_answer(ctx, providers, op),
    }
}

/// What a call through a grant that gave no token ends in: a missing or
/// ended grant is the call's `grant_missing` or `grant_revoked`, which its
/// `attempt` maps, or a fault naming the call where it maps neither (area
/// 11, "Calling with a grant"; chunk K12b).
fn ungranted(unready: crate::grant_calls::Unready, site: Site<'_>, name: &str) -> Done {
    use crate::grant_calls::Unready;
    let (failure, said) = match unready {
        Unready::Missing => (grant_missing(), "found no grant for its owner"),
        Unready::Revoked => (grant_revoked(), "found its owner's grant revoked"),
        Unready::Unavailable => return Done::Failed(Box::new(crate::unavailable())),
        Unready::Misconfigured => return Done::Failed(Box::new(crate::misconfigured())),
    };
    if site.call.grant {
        Done::Failed(Box::new(failure))
    } else {
        Done::Fault(FaultKind::Provider(format!(
            "`{name}` {said}, which its call maps to nothing"
        )))
    }
}

/// What the runtime raises when the owner a call names has no grant on
/// its connection (chunk K12b), for its site to map.
pub fn grant_missing() -> Failure {
    Failure::new(
        "runtime grant_missing",
        "GrantMissing",
        jadpo_std::http::GRANT_MISSING,
    )
}

/// What the runtime raises when the grant a call names can act no longer
/// and was ended (chunk K12b), for its site to map.
pub fn grant_revoked() -> Failure {
    Failure::new(
        "runtime grant_revoked",
        "GrantRevoked",
        jadpo_std::http::GRANT_REVOKED_CONDITION,
    )
}

/// What the runtime raises when a call safe to send again gets no answer
/// within its timeout, for its site to map (area 4: `timed_out`, 504, "a
/// dependency or deadline ran out of time"; chunk 7.2c2).
pub fn timed_out() -> Failure {
    let mut failure = Failure::new("runtime timed_out", "TimedOut", "timed_out");
    failure.kind = Some("timed_out".to_string());
    failure.status = Some(504);
    failure
}

/// Why a request couldn't be made.
pub(crate) enum Unready {
    /// The connection's address or credential isn't usable.
    Misconfigured,
    Fault(FaultKind),
}

/// `value` written at `place`, dotted, in `members`, each object on the
/// way made where it isn't there; an object's members written beside
/// those of an object already there (chunk L2h: Gemini's envelope in the
/// `generationConfig` its mapping writes).
fn add_at(
    members: &mut serde_json::Map<String, serde_json::Value>,
    place: &str,
    value: serde_json::Value,
) {
    let mut steps: Vec<&str> = place.split('.').collect();
    let Some(last) = steps.pop() else {
        return;
    };
    let mut at = members;
    for step in steps {
        let next = at
            .entry(step.to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !next.is_object() {
            *next = serde_json::Value::Object(serde_json::Map::new());
        }
        let serde_json::Value::Object(inner) = next else {
            return;
        };
        at = inner;
    }
    match (at.get_mut(last), value) {
        (Some(serde_json::Value::Object(there)), serde_json::Value::Object(added)) => {
            there.extend(added);
        }
        (_, value) => {
            at.insert(last.to_string(), value);
        }
    }
}

/// The request the operation numbered `number` sends with `input`,
/// `added`'s value written at its place beside it (area 21,
/// "How a provider fills it"; chunk 5.5v3b): what a package filling `ai`
/// is sent, through the capability seam by the `ai` call's own site.
#[allow(clippy::too_many_arguments)]
pub(crate) fn request_adding(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    number: u32,
    input: Option<&Value>,
    settings: &[(u32, Value)],
    credential: Option<&Credential<'_>>,
    site: Site<'_>,
    added: Option<(&str, serde_json::Value)>,
) -> Result<Request, Unready> {
    let Some((plan, op, connection)) = providers.numbered(number) else {
        return Err(Unready::Fault(FaultKind::Defect(
            "a provider's operation the plan doesn't have".into(),
        )));
    };
    let at = op.connection;
    request(
        ctx,
        providers,
        (connection, plan, op, at),
        input,
        settings,
        credential,
        site,
        added,
    )
    .map(|made| made.request)
}

/// The credential a call of the operation numbered `number` sends, from
/// its connection's source ([`credential`]): what an `ai` call's
/// asynchronous caller resolves before its package's request is made.
pub(crate) fn credential_of<'a>(
    providers: &Providers<'a>,
    number: u32,
) -> Result<Option<Credential<'a>>, Unready> {
    let Some((plan, op, _)) = providers.numbered(number) else {
        return Err(Unready::Fault(FaultKind::Defect(
            "a provider's operation the plan doesn't have".into(),
        )));
    };
    credential(providers.credentials, plan, op.connection)
}

/// The request `op` sends with `input`, its fields written as the
/// provider takes them, each field's own encoder run at `site`, with
/// `credential`, resolved from its connection's source by the caller.
#[allow(clippy::too_many_arguments)]
fn request(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    (name, plan, op, _): (&str, &ConnectionPlan, &OperationPlan, u32),
    input: Option<&Value>,
    settings: &[(u32, Value)],
    credential: Option<&Credential<'_>>,
    site: Site<'_>,
    added: Option<(&str, serde_json::Value)>,
) -> Result<Made, Unready> {
    let setting = |number: u32| {
        settings
            .iter()
            .find(|(at, _)| *at == number)
            .map(|(_, value)| value)
    };
    let (base, environment) = match &plan.address {
        Address::Hosts {
            live,
            sandbox,
            environment,
        } => {
            let chosen = match setting(*environment) {
                Some(Value::Variant(variant)) => variant.name.to_string(),
                _ => return Err(Unready::Misconfigured),
            };
            let host = match chosen.as_str() {
                "live" => live.clone(),
                "sandbox" => sandbox.clone(),
                _ => None,
            };
            (host.ok_or(Unready::Misconfigured)?, chosen)
        }
        Address::Setting(number) => match setting(*number) {
            Some(Value::Text(text)) => (text.to_string(), text.to_string()),
            _ => return Err(Unready::Misconfigured),
        },
        // A service Jadpo runs (chunk K11): the address the host that
        // started it hands over, which no setting chose; with none, an
        // address that never answers, so the call is the provider down,
        // and a fake answers it in a test.
        Address::Service => {
            let base = ctx
                .service_address(name)
                .unwrap_or_else(|| format!("http://{name}.service.invalid"));
            (base.clone(), base)
        }
        Address::Unknown => return Err(Unready::Misconfigured),
    };
    let handed = matches!(plan.address, Address::Service);
    // A host's placeholder takes its setting's value only as one DNS label
    // (chunk K2), so no value moves the call elsewhere.
    let mut base = base;
    for fill in &plan.host_fills {
        if !base.contains(&format!("{{{}}}", fill.name)) {
            continue;
        }
        let value = match &fill.value {
            HostValue::Setting(at) => match setting(*at) {
                Some(Value::Text(text)) => text.to_string(),
                _ => return Err(Unready::Misconfigured),
            },
            HostValue::Written(text) => text.clone(),
        };
        base = jadpo_std::provider::filled_host(&base, &fill.name, &value)
            .ok_or(Unready::Misconfigured)?;
    }
    // A placeholder nothing filled is no address.
    if base.contains(['{', '}']) {
        return Err(Unready::Misconfigured);
    }
    // An address the host handed a service over is plain HTTP on this
    // machine or the app's own network, which no setting can move.
    let base = if handed {
        base
    } else {
        sendable(&base).ok_or(Unready::Misconfigured)?
    };
    // The input as the package's JSON, each secret as its kind alone: what
    // a step's fingerprint and the development call log are made from
    // (area 19, "Where a secret can go").
    let (mut shown_members, shown_numbers, wrote_secret) =
        written_input(ctx, providers, (name, op), input, site, false)?;
    // What the call's site writes beside its input, at its place: a
    // model's structured-output setting (area 21; chunk 5.5v3b).
    if let Some((place, value)) = added.clone() {
        add_at(&mut shown_members, place, value);
    }
    // Each top-level field as written, for the fingerprint a step of an
    // action with several changing calls keeps (chunk 7.5b).
    let fields: Vec<(String, Vec<u8>)> = shown_members
        .iter()
        .map(|(name, value)| {
            let text = json_text(value, &shown_numbers, &mut vec![name.clone()]);
            (name.clone(), text.into_bytes())
        })
        .collect();
    // An input that holds a secret is written again, secrets as themselves,
    // for the one request that goes out; what shows of it stays as it was.
    let (url, body, shown) = if wrote_secret {
        let (mut sent, numbers, _) = written_input(ctx, providers, (name, op), input, site, true)?;
        if let Some((place, value)) = added {
            add_at(&mut sent, place, value);
        }
        let (url, body) = address_and_body(plan.protocol, op, &base, sent, &numbers)?;
        let (shown_url, shown_body) =
            address_and_body(plan.protocol, op, &base, shown_members, &shown_numbers)?;
        (
            url,
            body,
            Some(Shown {
                url: shown_url,
                body: shown_body.text(),
            }),
        )
    } else {
        let (url, body) =
            address_and_body(plan.protocol, op, &base, shown_members, &shown_numbers)?;
        (url, body, None)
    };
    // A credential sent as a field of the body (chunk C5b): added to the
    // body that goes out, last, and never to what shows of it, which the
    // call log, a recording and a step's fingerprint are made from, as no
    // header's credential shows.
    let form_field = match (plan.credential, credential) {
        (Some(sent), Some(credential)) if sent.scheme == CredentialScheme::FormField => {
            Some(credential)
        }
        _ => None,
    };
    let (body, shown) = match form_field {
        None => (body, shown),
        Some(credential) => {
            let Some(name) = plan.credential_field.as_ref() else {
                return Err(Unready::Misconfigured);
            };
            let text = match body {
                Body::Form(text) => text,
                Body::None if !op.method.reads_query() => String::new(),
                // A body that isn't a form, or none for a `GET`: the
                // credential has nowhere to go, and nothing is sent.
                _ => return Err(Unready::Misconfigured),
            };
            let shown = shown.or_else(|| {
                Some(Shown {
                    url: url.clone(),
                    body: (!text.is_empty()).then(|| text.clone()),
                })
            });
            let field = format!(
                "{}={}",
                jadpo_value::encoding::to_url_component(name),
                jadpo_value::encoding::to_url_component(credential.secret.as_ref())
            );
            let sent = if text.is_empty() {
                field
            } else {
                format!("{text}&{field}")
            };
            (Body::Form(sent), shown)
        }
    };
    let (content_type, body, raw_body) = match body {
        Body::None => (None, None, None),
        Body::Json(text) => (Some("application/json".to_string()), Some(text), None),
        Body::Form(text) => (
            Some("application/x-www-form-urlencoded".to_string()),
            Some(text),
            None,
        ),
        Body::Parts { boundary, bytes } => (
            Some(format!("multipart/form-data; boundary={boundary}")),
            None,
            Some(bytes),
        ),
    };
    let aws_json = plan.protocol == Protocol::AwsJson;
    // An answer read whole may be any type, a PDF or an image (chunk C6c).
    let accept = if op.whole { "*/*" } else { "application/json" };
    let mut headers = vec![
        ("Accept".to_string(), accept.to_string()),
        ("user-agent".to_string(), "jadpo".to_string()),
    ];
    // The package's own fixed headers (chunk 5.5v7), as its API's version.
    headers.extend(plan.headers.iter().cloned());
    if aws_json {
        // AWS's JSON protocol names the operation in a header, its body
        // always sent (chunk 7.7c).
        let target = plan
            .aws
            .as_ref()
            .and_then(|aws| aws.target.as_deref())
            .unwrap_or_default();
        let operation = op.name.rsplit('.').next().unwrap_or(&op.name);
        headers.push((
            "Content-Type".to_string(),
            "application/x-amz-json-1.0".to_string(),
        ));
        headers.push((
            "X-Amz-Target".to_string(),
            format!("{target}.{}", pascal(operation)),
        ));
    } else if let Some(content_type) = content_type {
        headers.push(("Content-Type".to_string(), content_type));
    }
    let body = if aws_json && body.is_none() {
        Some("{}".to_string())
    } else {
        body
    };
    if let Some(sent) = plan.credential {
        let Some(credential) = credential else {
            return Err(Unready::Misconfigured);
        };
        let secret = credential.secret.as_ref();
        match sent.scheme {
            CredentialScheme::Bearer => {
                headers.push(("Authorization".to_string(), format!("Bearer {secret}")));
            }
            CredentialScheme::Header => {
                let Some(name) = plan.credential_header.as_ref() else {
                    return Err(Unready::Misconfigured);
                };
                headers.push((name.clone(), secret.to_string()));
            }
            // In the body already, above.
            CredentialScheme::FormField => {}
            CredentialScheme::Basic => headers.push((
                "Authorization".to_string(),
                format!(
                    "Basic {}",
                    jadpo_value::encoding::to_base64(secret.as_bytes())
                ),
            )),
            CredentialScheme::AwsSigV4 => {
                let (Some(key_id), Some(aws)) = (credential.key_id.as_deref(), &plan.aws) else {
                    return Err(Unready::Misconfigured);
                };
                let region = crate::sigv4::region_of(&base);
                let signer = crate::sigv4::Signer {
                    key_id,
                    secret,
                    region: &region,
                    service: &aws.service,
                };
                // Signed with every header but its client's name, which
                // something on the way may change.
                let signed: Vec<(String, String)> = headers
                    .iter()
                    .filter(|(name, _)| !name.eq_ignore_ascii_case("user-agent"))
                    .cloned()
                    .collect();
                let unsigned = crate::sigv4::Unsigned {
                    method: op.method.word(),
                    url: &url,
                    headers: &signed,
                    body: raw_body
                        .as_deref()
                        .unwrap_or_else(|| body.as_deref().unwrap_or_default().as_bytes()),
                    payload: None,
                };
                // Signed at the host's time, which AWS checks, never a
                // record's fixed `clock.now` (chunk 7.9a).
                let now = crate::steps::wall(ctx);
                let Some(added) = crate::sigv4::sign(&unsigned, &signer, now) else {
                    return Err(Unready::Misconfigured);
                };
                headers.extend(added);
            }
        }
    }
    let mut reading = Reading {
        failed_when: op.failed_when.clone(),
        error_code: plan.error_code.clone(),
        failures: op
            .failures
            .iter()
            .filter_map(|key| providers.failures.iter().find(|plan| plan.key == *key))
            .map(|plan| FailureMatch {
                code: plan.code.clone(),
                status: plan.wire_status,
                text: plan.wire_name.clone(),
            })
            .collect(),
        in_use: None,
        reused: None,
        aws: aws_json,
        rejected: credential.map_or_else(Rejected::default, |credential| credential.rejected),
        request_id: plan.request_id_header.clone(),
        whole: op.whole,
    };
    let mut keying = None;
    if let Some(idempotency) = &plan.idempotency {
        reading.in_use = idempotency.in_use.clone();
        reading.reused = idempotency.reused.clone();
        if op.repeat == Repeat::Keyed && !idempotency.header.is_empty() {
            let (Some(step), Some(call_key)) = (ctx.next_step(), ctx.call_key()) else {
                return Err(Unready::Fault(FaultKind::Defect(
                    "a keyed provider call outside an action, or with no randomness for its key"
                        .into(),
                )));
            };
            keying = Some(Keying {
                connection: name.to_string(),
                environment,
                scope: call_key.scope,
                action: call_key.key,
                step,
            });
        }
    }
    Ok(Made {
        request: Request {
            method: op.method,
            url,
            headers,
            body,
            raw_body,
            timeout_ms: plan.timeout_ms,
            reading,
            // Set when the call takes it.
            repeatable: false,
            answered: Default::default(),
        },
        fields,
        keying,
        shown,
    })
}

/// The input as the package's JSON, its members by their spellings on the
/// wire, each number as written so no place is lost (chunk 7.2c2): with
/// each secret value as itself when `sends_secrets`, as its kind alone
/// otherwise; and whether it held one.
fn written_input(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    (name, op): (&str, &OperationPlan),
    input: Option<&Value>,
    site: Site<'_>,
    sends_secrets: bool,
) -> Result<
    (
        serde_json::Map<String, serde_json::Value>,
        jadpo_value::json::Numbers,
        bool,
    ),
    Unready,
> {
    let mut numbers = jadpo_value::json::Numbers::default();
    let (Some(number), Some(value)) = (op.input, input) else {
        return Ok((serde_json::Map::new(), numbers, false));
    };
    let Some(codec) = providers.json.codec_of(number) else {
        return Err(Unready::Fault(FaultKind::Defect(
            "a provider's input the plan gave no codec".into(),
        )));
    };
    let coder = SiteCoder {
        ctx: RefCell::new(&mut *ctx),
        functions: site.functions,
        at: site.at,
        ended: RefCell::new(None),
        sends_secrets,
        wrote_secret: Cell::new(false),
    };
    let codecs = jadpo_value::json::Codecs {
        coder: Some(&coder),
        ..providers.json.codecs
    };
    let written = codecs.write_value(codec, value);
    let wrote_secret = coder.wrote_secret.get();
    if let Some(how) = coder.ended.into_inner() {
        return Err(Unready::Fault(FaultKind::Provider(format!(
            "`{}.{}`'s input doesn't encode: {how}",
            name, op.name
        ))));
    }
    match jadpo_value::json::parse(written.as_bytes()) {
        Some((serde_json::Value::Object(members), written)) => {
            numbers = written;
            Ok((members, numbers, wrote_secret))
        }
        _ => Err(Unready::Fault(FaultKind::Defect(
            "a provider's input that isn't an object".into(),
        ))),
    }
}

/// A request's body as made: none, the input's JSON, its members
/// form-encoded, or its parts (chunk K2).
enum Body {
    None,
    Json(String),
    Form(String),
    Parts { boundary: String, bytes: Vec<u8> },
}

impl Body {
    /// What the development call log shows of it: its text, and nothing of
    /// a body of parts, which may hold a file's bytes.
    fn text(self) -> Option<String> {
        match self {
            Body::Json(text) | Body::Form(text) => Some(text),
            Body::None | Body::Parts { .. } => None,
        }
    }
}

/// The address `op` is sent to and its body, from the members of its
/// input: a placeholder's member goes into the path, and the rest into the
/// query string or the body, as the method says, the body written as
/// `protocol` sends it.
fn address_and_body(
    protocol: Protocol,
    op: &OperationPlan,
    base: &str,
    mut members: serde_json::Map<String, serde_json::Value>,
    numbers: &jadpo_value::json::Numbers,
) -> Result<(String, Body), Unready> {
    let mut url = base.trim_end_matches('/').to_string();
    for part in &op.path {
        match part {
            PathPart::Fixed(text) => url.push_str(text),
            PathPart::Field(name) => match members.remove(name) {
                Some(value) => match plain(&value, numbers, name) {
                    // A dot segment, or none at all, would leave the
                    // placeholder's segment: every URL parser on the way
                    // resolves `/accounts/../statement` to `/statement`,
                    // another operation, sent with the connection's
                    // credential (area 11, "How the input is sent").
                    Some(text) if matches!(text.as_str(), "" | "." | "..") => {
                        return Err(Unready::Fault(FaultKind::Provider(format!(
                            "`{}`'s placeholder `{{{name}}}` given a value that would leave its path segment (empty, `.` or `..`), so nothing was sent",
                            op.name
                        ))));
                    }
                    Some(text) => url.push_str(&jadpo_value::encoding::to_url_component(&text)),
                    None => {
                        return Err(Unready::Fault(FaultKind::Defect(format!(
                            "`{}`'s placeholder `{{{name}}}` given a value that isn't text or a number",
                            op.name
                        ))));
                    }
                },
                None => {
                    return Err(Unready::Fault(FaultKind::Defect(format!(
                        "`{}`'s placeholder `{{{name}}}` given no value",
                        op.name
                    ))));
                }
            },
        }
    }
    let body = if op.method.reads_query() {
        let mut query = Vec::new();
        for (member, value) in &members {
            let name = jadpo_value::encoding::to_url_component(member);
            let mut at = vec![member.clone()];
            match value {
                serde_json::Value::Null => {}
                serde_json::Value::Array(items) => {
                    for (place, item) in items.iter().enumerate() {
                        at.push(place.to_string());
                        let text = plain_at(item, numbers, &at)
                            .unwrap_or_else(|| json_text(item, numbers, &mut at));
                        at.pop();
                        query.push(format!(
                            "{name}={}",
                            jadpo_value::encoding::to_url_component(&text)
                        ));
                    }
                }
                other => {
                    let text = plain_at(other, numbers, &at)
                        .unwrap_or_else(|| json_text(other, numbers, &mut at));
                    query.push(format!(
                        "{name}={}",
                        jadpo_value::encoding::to_url_component(&text)
                    ));
                }
            }
        }
        if !query.is_empty() {
            // After a path's own fixed query, as `&` (chunk L2h).
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&query.join("&"));
        }
        Body::None
    } else {
        let number = |at: &[String], number: &serde_json::Number| {
            numbers
                .get(at)
                .map_or_else(|| number.to_string(), str::to_string)
        };
        match protocol {
            Protocol::JsonHttp | Protocol::AwsJson => Body::Json(json_text(
                &serde_json::Value::Object(members),
                numbers,
                &mut Vec::new(),
            )),
            Protocol::FormHttp => Body::Form(
                jadpo_std::provider::form_pairs(&members, &number)
                    .iter()
                    .map(|(name, value)| {
                        format!(
                            "{}={}",
                            jadpo_value::encoding::to_url_component(name),
                            jadpo_value::encoding::to_url_component(value)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("&"),
            ),
            Protocol::MultipartHttp => parts(op, members, &number)?,
        }
    };
    Ok((url, body))
}

/// `members` as a body of parts (`multipart/form-data`, RFC 7578; chunk
/// K2): each member `op` sends as a file a part holding its bytes, under
/// its spelling, `application/octet-stream`; every other member text
/// parts, as a form's members are written. The boundary is drawn from what
/// the parts hold, so the same request is the same bytes.
fn parts(
    op: &OperationPlan,
    members: serde_json::Map<String, serde_json::Value>,
    number: &dyn Fn(&[String], &serde_json::Number) -> String,
) -> Result<Body, Unready> {
    // A part's name in its header, `"` and line breaks escaped as the
    // HTML standard writes a form's names.
    let quoted = |name: &str| {
        name.replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    let mut written: Vec<(String, Vec<u8>)> = Vec::new();
    let mut text = serde_json::Map::new();
    for (member, value) in members {
        if !op.files.contains(&member) {
            text.insert(member, value);
            continue;
        }
        let bytes = match &value {
            serde_json::Value::Null => continue,
            serde_json::Value::String(base64) => jadpo_value::encoding::from_base64(base64),
            _ => None,
        };
        let Some(bytes) = bytes else {
            return Err(Unready::Fault(FaultKind::Defect(format!(
                "`{}`'s file `{member}` that isn't Base64",
                op.name
            ))));
        };
        let name = quoted(&member);
        let head = format!(
            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        written.push((head, bytes));
    }
    let mut out: Vec<(String, Vec<u8>)> = jadpo_std::provider::form_pairs(&text, number)
        .into_iter()
        .map(|(name, value)| {
            (
                format!(
                    "Content-Disposition: form-data; name=\"{}\"\r\n\r\n",
                    quoted(&name)
                ),
                value.into_bytes(),
            )
        })
        .collect();
    out.extend(written);
    let mut held = Vec::new();
    for (head, bytes) in &out {
        held.extend_from_slice(head.as_bytes());
        held.extend_from_slice(bytes);
    }
    let boundary = format!(
        "jadpo-{}",
        &jadpo_value::encoding::to_hex(&jadpo_value::hash::sha256(&held))[..32]
    );
    let mut bytes = Vec::new();
    for (head, part) in &out {
        bytes.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        bytes.extend_from_slice(head.as_bytes());
        bytes.extend_from_slice(part);
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok(Body::Parts { boundary, bytes })
}

/// `receive_message` as AWS names an operation, `ReceiveMessage`.
fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

/// A request as made, before its key: what its fingerprint is made of and
/// what its key is derived from.
struct Made {
    request: Request,
    fields: Vec<(String, Vec<u8>)>,
    keying: Option<Keying>,
    /// What shows of a request that holds a secret value: the address and
    /// body with each secret as its kind alone; `None` when it holds
    /// none, and shows as it was sent (area 19, "Where a secret can go").
    shown: Option<Shown>,
}

/// A request's address and body as the development call log shows them.
struct Shown {
    url: String,
    body: Option<String>,
}

/// What a keyed call's key is derived from besides the application, the
/// connection and the generation ([`key`]).
struct Keying {
    /// The connection's name, which the key is derived from.
    connection: String,
    environment: String,
    scope: String,
    action: String,
    step: u32,
}

impl Keying {
    /// The header the key goes in and the key, at key generation
    /// `generation`.
    fn header(
        &self,
        providers: &Providers<'_>,
        plan: &ConnectionPlan,
        generation: u32,
    ) -> Option<(String, String)> {
        let idempotency = plan.idempotency.as_ref()?;
        let derived = key(
            &KeyParts {
                application: providers.application,
                environment: &self.environment,
                connection: &self.connection,
                scope: &self.scope,
                action: &self.action,
                step: self.step,
                generation,
            },
            idempotency.max_length,
        );
        Some((idempotency.header.clone(), derived))
    }
}

/// The input's member `name` as text in a path: a string as it is, a
/// number as written, a flag as JSON writes it.
fn plain(
    value: &serde_json::Value,
    numbers: &jadpo_value::json::Numbers,
    name: &str,
) -> Option<String> {
    plain_at(value, numbers, &[name.to_string()])
}

/// A JSON value at `at` as text in a path or a query: a string as it is, a
/// number as the input wrote it, a flag as JSON writes it.
fn plain_at(
    value: &serde_json::Value,
    numbers: &jadpo_value::json::Numbers,
    at: &[String],
) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(
            numbers
                .get(at)
                .map_or_else(|| number.to_string(), str::to_string),
        ),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// `value`, standing at `at` in the input, as compact JSON, each number as
/// the input wrote it (`2.50`, never `2.5`), members in the order held.
fn json_text(
    value: &serde_json::Value,
    numbers: &jadpo_value::json::Numbers,
    at: &mut Vec<String>,
) -> String {
    let mut out = String::new();
    write_json(value, numbers, at, &mut out);
    out
}

fn write_json(
    value: &serde_json::Value,
    numbers: &jadpo_value::json::Numbers,
    at: &mut Vec<String>,
    out: &mut String,
) {
    match value {
        serde_json::Value::Number(number) => match numbers.get(at) {
            Some(written) => out.push_str(written),
            None => out.push_str(&number.to_string()),
        },
        serde_json::Value::Array(items) => {
            out.push('[');
            for (place, item) in items.iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                at.push(place.to_string());
                write_json(item, numbers, at, out);
                at.pop();
            }
            out.push(']');
        }
        serde_json::Value::Object(members) => {
            out.push('{');
            for (place, (name, member)) in members.iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                jadpo_value::json::write_string(name, out);
                out.push(':');
                at.push(name.clone());
                write_json(member, numbers, at, out);
                at.pop();
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// `address` when a call may be sent to it (area 11, question 9): HTTPS,
/// or plain HTTP to this machine, which is how a test reaches its server;
/// a host and an optional port and path, with no credentials, query or
/// fragment of its own.
pub fn sendable(address: &str) -> Option<String> {
    jadpo_std::provider::sendable(address)
}

/// The value `text`, an answer as sent, holds as `op`'s output, read at
/// `site`: only the fields it reads, or, for an operation with
/// `wire_output:`, the whole answer as sent, given to its `decode:`.
pub(crate) fn decode(
    ctx: &mut Ctx<'_>,
    providers: &Providers<'_>,
    op: &OperationPlan,
    name: &str,
    text: &str,
    site: Site<'_>,
) -> Done {
    let Some(number) = op.output else {
        return Done::Value(Value::Unit);
    };
    let unreadable =
        |why: String| Done::Fault(FaultKind::Provider(format!("`{name}`'s answer {why}")));
    // Each number as the provider wrote it, so a decimal sent as a number
    // loses no place (chunk 7.2c2).
    let Some((json, numbers)) = jadpo_value::json::parse(text.as_bytes()) else {
        return unreadable("isn't JSON".to_string());
    };
    let (at, numbers) = match &op.output_at {
        Some(path) => match at_path(&json, path) {
            Some(at) => {
                let prefix: Vec<String> = path.split('.').map(str::to_string).collect();
                (at, numbers.within(&prefix))
            }
            None => return unreadable(format!("has nothing at `{path}`")),
        },
        None => (&json, numbers),
    };
    // The answer as sent, read as `wire_output:`, then given whole to the
    // package's `decode:` (chunk 7.2c2).
    let read_as = op.decode.as_ref().map_or(number, |(wire, _)| *wire);
    let Some(codec) = providers.json.codec_of(read_as) else {
        return Done::Fault(FaultKind::Defect(
            "a provider's output the plan gave no codec".into(),
        ));
    };
    let mut problems = Vec::new();
    let coder = SiteCoder {
        ctx: RefCell::new(&mut *ctx),
        functions: site.functions,
        at: site.at,
        ended: RefCell::new(None),
        sends_secrets: false,
        wrote_secret: std::cell::Cell::new(false),
    };
    let codecs = jadpo_value::json::Codecs {
        coder: Some(&coder),
        ..providers.json.codecs
    };
    let path = jadpo_value::json::Path::default().numbered(&numbers);
    let read = match (&site.call.reads, &op.decode) {
        (Some(reads), None) => codecs.read_fields(codec, at, &path, &mut problems, reads),
        _ => codecs.read(codec, at, &path, &mut problems),
    };
    let value = match (read, problems.first()) {
        (Some(value), None) => value,
        (_, Some(problem)) if problem.field.is_empty() => {
            return unreadable(format!("doesn't decode: `{}`", problem.rule));
        }
        (_, Some(problem)) => {
            return unreadable(format!(
                "doesn't decode: `{}` on `{}`",
                problem.rule, problem.field
            ));
        }
        (None, None) => return unreadable("doesn't decode".to_string()),
    };
    let Some((_, function)) = &op.decode else {
        return Done::Value(value);
    };
    match coder.run(function, value) {
        Some(value) => Done::Value(value),
        None => unreadable(format!(
            "doesn't decode: {}",
            coder.ended.into_inner().unwrap_or_default()
        )),
    }
}

/// The failure a provider's refusal with `code` is: one of `op`'s, which
/// the call's `attempt` maps; a fault for any other.
fn failed(providers: &Providers<'_>, op: &OperationPlan, name: &str, code: &str) -> Done {
    let found = op.failures.iter().find_map(|key| {
        providers
            .failures
            .iter()
            .find(|plan| plan.key == *key && plan.code == code)
    });
    match found {
        Some(plan) => {
            let mut failure =
                Failure::new(plan.key.as_str(), plan.name.as_str(), plan.code.as_str());
            failure.kind = plan.kind.clone();
            failure.status = plan.status;
            failure.message = plan.message.clone();
            Done::Failed(Box::new(failure))
        }
        None if code.is_empty() => Done::Fault(FaultKind::Provider(format!(
            "`{name}` was refused without an error code"
        ))),
        None => Done::Fault(FaultKind::Provider(format!(
            "`{name}` was refused with `{code}`, which it doesn't declare in `failures:`"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::provider::CredentialPlan;

    fn parts(scope: &str, action: &str, step: u32) -> KeyParts<'static> {
        KeyParts {
            application: "shop",
            environment: "sandbox",
            connection: "couriers",
            scope: Box::leak(scope.to_string().into_boxed_str()),
            action: Box::leak(action.to_string().into_boxed_str()),
            step,
            generation: 0,
        }
    }

    /// A derived key is `jd1_` and 32 base32 characters, the same for the
    /// same parts and different for any other: two callers who send one
    /// `Idempotency-Key`, or two steps of one action, never share a key.
    #[test]
    fn a_key_is_derived_from_every_part_and_cut_to_the_providers_length() {
        let first = key(&parts("user:ada", "k1", 1), None);
        assert_eq!(first.len(), 36, "{first}");
        assert!(first.starts_with("jd1_"), "{first}");
        assert!(
            first[4..]
                .bytes()
                .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)),
            "{first}"
        );
        assert_eq!(first, key(&parts("user:ada", "k1", 1), None));
        assert_ne!(first, key(&parts("user:bob", "k1", 1), None));
        assert_ne!(first, key(&parts("user:ada", "k1", 2), None));
        assert_ne!(first, key(&parts("user:ada", "k2", 1), None));
        // Parts never run together: `ab` + `c` isn't `a` + `bc`.
        assert_ne!(
            key(&parts("ab", "c", 1), None),
            key(&parts("a", "bc", 1), None)
        );
        assert_eq!(key(&parts("user:ada", "k1", 1), Some(20)).len(), 20);
        assert_eq!(base32(b"f"), "my");
        assert_eq!(base32(b"foobar"), "mzxw6ytboi");
    }

    fn request(reading: Reading) -> Request {
        Request {
            method: HttpMethod::Post,
            url: "https://api.example/v1/bookings?q=secret".into(),
            headers: vec![("Authorization".into(), "Bearer sk_live".into())],
            body: Some("{\"postcode\":\"N1\"}".into()),
            raw_body: None,
            timeout_ms: 1000,
            reading,
            repeatable: false,
            answered: Default::default(),
        }
    }

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    /// An answer read whole (chunk C6c): a success's body, whatever bytes
    /// it holds, is carried as its Base64's JSON text; a refusal is read
    /// as any is; and one longer than the most an answer may be is
    /// `TooLong`, where an answer read as JSON is one that may have acted.
    #[test]
    fn an_answer_read_whole_is_its_base64() {
        let whole = request(Reading {
            whole: true,
            error_code: Some("error.code".into()),
            ..Reading::default()
        });
        let pdf = Response {
            status: 200,
            headers: vec![("content-type".into(), "application/pdf".into())],
            body: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
        };
        assert_eq!(
            classify(&whole, &pdf),
            Answer::Wire(Rc::from("\"JVBERi0xLjcKJeLjz9MK\""))
        );
        assert_eq!(
            classify(&whole, &answer(200, "")),
            Answer::Wire(Rc::from("\"\""))
        );
        assert_eq!(
            classify(&whole, &answer(400, r#"{"error": {"code": "bad_page"}}"#)),
            Answer::Failed("bad_page".into())
        );
        assert_eq!(classify(&whole, &answer(503, "busy")), Answer::Unknown);
        let long = Response {
            status: 200,
            headers: Vec::new(),
            body: vec![b'%'; MOST_ANSWER + 1],
        };
        assert_eq!(classify(&whole, &long), Answer::TooLong);
        assert_eq!(
            classify(&request(Reading::default()), &long),
            Answer::Unknown
        );
        assert_eq!(
            too_long("`pdfs.chromium.convert_html`"),
            "`pdfs.chromium.convert_html` answered more than the 10 MB an answer read whole may hold, so it wasn't read"
        );
    }

    /// The driver reads a provider's answer: a success as sent, unless
    /// `failed_when:` marks it a failure, whose code `error_code:` gives; a
    /// refusal's code; a rejected credential; a refusal that did nothing;
    /// and a server's error, which may have acted.
    #[test]
    fn a_providers_answer_is_classified_by_its_status_and_its_reading() {
        let reading = Reading {
            failed_when: Some(("ok".into(), "false".into())),
            error_code: Some("error.code".into()),
            failures: Vec::new(),
            in_use: Some("key_in_use".into()),
            reused: Some("key_reused".into()),
            aws: false,
            rejected: Rejected::Misconfigured,
            request_id: None,
            whole: false,
        };
        let sent = request(reading);
        assert_eq!(
            classify(&sent, &answer(200, r#"{"ok": true, "data": {"id": "b1"}}"#)),
            Answer::Wire(Rc::from(r#"{"ok": true, "data": {"id": "b1"}}"#))
        );
        assert_eq!(
            classify(
                &sent,
                &answer(200, r#"{"ok": false, "error": {"code": "slot_taken"}}"#)
            ),
            Answer::Failed("slot_taken".into())
        );
        assert_eq!(
            classify(&sent, &answer(409, r#"{"error": {"code": "slot_taken"}}"#)),
            Answer::Failed("slot_taken".into())
        );
        assert_eq!(
            classify(&sent, &answer(409, r#"{"error": {"code": "key_in_use"}}"#)),
            Answer::Unavailable
        );
        assert_eq!(
            classify(&sent, &answer(400, "not json")),
            Answer::Failed(String::new())
        );
        // A setting's credential rejected: the connection's settings are
        // wrong, as its source says.
        assert_eq!(classify(&sent, &answer(401, "")), Answer::Misconfigured);
        assert_eq!(classify(&sent, &answer(403, "")), Answer::Misconfigured);
        assert_eq!(classify(&sent, &answer(302, "")), Answer::Misconfigured);
        assert_eq!(classify(&sent, &answer(429, "")), Answer::Unavailable);
        assert_eq!(classify(&sent, &answer(502, "")), Answer::Unknown);
        assert_eq!(
            classify(&sent, &answer(204, "")),
            Answer::Wire(Rc::from("null"))
        );
        // Its debug output never shows its query, headers or body.
        let shown = format!("{sent:?}");
        assert!(
            !shown.contains("secret") && !shown.contains("sk_live"),
            "{shown}"
        );
    }

    /// A refusal is read as the operation's failure its status and its
    /// text at `error_code:` match, the most specific first: status and
    /// text, then text, then status (area 11, "A provider's failures"; decided 2026-11-07).
    #[test]
    fn a_refusal_is_its_most_specific_failure() {
        let failure = |code: &str, status: Option<u16>, text: Option<&str>| FailureMatch {
            code: code.into(),
            status,
            text: text.map(str::to_string),
        };
        let reading = Reading {
            error_code: Some("error".into()),
            failures: vec![
                failure("not_found", Some(404), None),
                failure("postcode_not_found", Some(404), Some("Postcode not found")),
                failure("invalid_postcode", None, Some("Invalid postcode")),
                failure("limit_refused", None, None),
            ],
            ..Reading::default()
        };
        let sent = request(reading);
        let refused = |status: u16, body: &str| classify(&sent, &answer(status, body));
        // Its status and its text.
        assert_eq!(
            refused(404, r#"{"status": 404, "error": "Postcode not found"}"#),
            Answer::Failed("postcode_not_found".into())
        );
        // Its text, at any status.
        assert_eq!(
            refused(404, r#"{"status": 404, "error": "Invalid postcode"}"#),
            Answer::Failed("invalid_postcode".into())
        );
        assert_eq!(
            refused(400, r#"{"status": 400, "error": "Invalid postcode"}"#),
            Answer::Failed("invalid_postcode".into())
        );
        // A failure with neither is read by its code.
        assert_eq!(
            refused(400, r#"{"error": "limit_refused"}"#),
            Answer::Failed("limit_refused".into())
        );
        // Its status alone: any other text, or none.
        assert_eq!(
            refused(404, r#"{"status": 404, "error": "Outcode not found"}"#),
            Answer::Failed("not_found".into())
        );
        assert_eq!(refused(404, ""), Answer::Failed("not_found".into()));
        // The text of a failure that also names a status is read only at
        // that status; nothing else matches, so the provider's text is
        // kept for the fault.
        assert_eq!(
            refused(400, r#"{"error": "Postcode not found"}"#),
            Answer::Failed("Postcode not found".into())
        );
        assert_eq!(refused(400, "not json"), Answer::Failed(String::new()));
    }

    fn connection(credential: Option<CredentialPlan>) -> ConnectionPlan {
        ConnectionPlan {
            package: "AcmeCouriers.v1".into(),
            address: Address::Setting(0),
            credential,
            credential_header: None,
            credential_field: None,
            request_id_header: None,
            trace_context: false,
            headers: Vec::new(),
            protocol: Protocol::JsonHttp,
            aws: None,
            host_fills: Vec::new(),
            timeout_ms: 1000,
            retry: jadpo_std::provider::RetryPlan::default(),
            idempotency: None,
            error_code: None,
            sandbox: Vec::new(),
            max_concurrent: None,
            service: None,
        }
    }

    /// A call's credential comes from its connection's source, resolved
    /// before its request is made (chunk 10.3f): a setting's is the one
    /// the program started with, the same for every call, with an AWS
    /// key's id beside it; one whose setting holds nothing is
    /// `misconfigured`; and the source decides what a `401` means.
    #[test]
    fn a_calls_credential_comes_from_its_connections_source() {
        let setting = |scheme, key_id| {
            connection(Some(CredentialPlan {
                scheme,
                source: CredentialSource::Setting { secret: 4, key_id },
            }))
        };
        let held = Credentials::given(vec![None, Some("sk_test".into())])
            .with_key_ids(vec![None, Some("AKID".into())]);
        let bearer = setting(CredentialScheme::Bearer, None);
        let sent = credential(&held, &bearer, 1)
            .ok()
            .flatten()
            .expect("the setting's credential");
        assert_eq!(sent.secret, "sk_test");
        assert_eq!(sent.key_id, None);
        assert_eq!(sent.rejected, Rejected::Misconfigured);
        // Never its secret in a log.
        assert!(!format!("{sent:?}").contains("sk_test"));
        assert!(matches!(
            credential(&held, &bearer, 0),
            Err(Unready::Misconfigured)
        ));
        let aws = setting(CredentialScheme::AwsSigV4, Some(5));
        let signed = credential(&held, &aws, 1).ok().flatten().expect("held");
        assert_eq!(signed.key_id.as_deref(), Some("AKID"));
        let unkeyed = Credentials::given(vec![None, Some("sk_test".into())]);
        assert!(matches!(
            credential(&unkeyed, &aws, 1),
            Err(Unready::Misconfigured)
        ));
        // A package that sends none sends none, whatever is held.
        assert!(matches!(credential(&held, &connection(None), 1), Ok(None)));
    }

    /// A retry waits twice as long each time, drawn up to that ceiling,
    /// or as long as the provider's `Retry-After` asks, and never past
    /// the end of its `within:` (chunk 7.2c2).
    #[test]
    fn a_retry_waits_longer_each_time_and_never_past_its_window() {
        assert_eq!(retry_wait(1, None, 30_000, None), Some(200));
        assert_eq!(retry_wait(2, None, 30_000, None), Some(400));
        assert_eq!(retry_wait(3, None, 30_000, None), Some(800));
        let drawn = retry_wait(3, None, 30_000, Some([0xff; 8])).expect("a wait");
        assert!(drawn <= 800, "{drawn}");
        assert_eq!(retry_wait(1, Some(5_000), 30_000, None), Some(5_000));
        assert_eq!(retry_wait(1, Some(40_000), 30_000, None), None);
        assert_eq!(retry_wait(5, None, 1_000, None), None);
        let mut refused = answer(429, "");
        refused.headers = vec![("Retry-After".into(), "2".into())];
        assert_eq!(
            classify(&request(Reading::default()), &refused),
            Answer::RetryAfter(2_000)
        );
    }

    /// A call goes to HTTPS, or to plain HTTP only on this machine.
    #[test]
    fn a_call_goes_to_https_or_to_this_machine() {
        assert!(sendable("https://api.example").is_some());
        assert!(sendable("https://api.example:8443/v2").is_some());
        assert!(sendable("http://127.0.0.1:4000").is_some());
        assert!(sendable("http://localhost:4000/").is_some());
        assert!(sendable("http://[::1]:4000").is_some());
        assert!(sendable("http://api.example").is_none());
        assert!(sendable("http://127.example.com").is_none());
        assert!(sendable("https://user:pass@api.example").is_none());
        assert!(sendable("https://api.example/?debug=1").is_none());
        assert!(sendable("ftp://api.example").is_none());
    }

    #[test]
    fn a_path_reads_members_and_items() {
        let json: serde_json::Value =
            serde_json::from_str(r#"{"data": {"items": [{"id": "a"}]}}"#).unwrap();
        assert_eq!(
            at_path(&json, "data.items.0.id"),
            Some(&serde_json::Value::String("a".into()))
        );
        assert_eq!(at_path(&json, "data.missing"), None);
    }

    /// AWS's error types are read as the codes of the failures they name.
    #[test]
    fn an_aws_error_type_is_read_as_its_failures_code() {
        assert_eq!(
            aws_code("com.amazonaws.sqs#QueueDoesNotExist"),
            "queue_does_not_exist"
        );
        assert_eq!(
            aws_code("ReceiptHandleIsInvalid"),
            "receipt_handle_is_invalid"
        );
        assert_eq!(pascal("receive_message"), "ReceiveMessage");
        let reading = Reading {
            error_code: Some("__type".into()),
            aws: true,
            ..Reading::default()
        };
        assert_eq!(
            classify(
                &request(reading),
                &answer(
                    400,
                    r#"{"__type": "com.amazonaws.sqs#QueueDoesNotExist", "message": "no"}"#
                )
            ),
            Answer::Failed("queue_does_not_exist".into())
        );
    }
}
