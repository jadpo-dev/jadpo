//! The development call log (area 17, "Provider calls in development";
//! area 11; chunk 7.2d): each provider call `jadpo dev` makes, faked or
//! let through to the sandbox, with what was sent and what came back in
//! full, which `jadpo calls` lists.
//!
//! The capability seam logs every call on its invocation without its
//! values ([`crate::capability::Logged`]), which is all production keeps.
//! A host that keeps a development log gives a [`CallLog`]
//! ([`crate::Host::call_log`]), and a provider call's site hands it each
//! call as it ends ([`Seen`]): its request as sent, but never its headers,
//! which hold the credential, and its answer as the provider sent it, or
//! as the fake generated it.

use crate::capability::{Ended, Source};

/// One provider call, as the development log keeps it.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub connection: &'a str,
    /// `pickups.create`.
    pub operation: &'a str,
    /// The request it was made for, when it was made for one.
    pub request_id: Option<&'a str>,
    /// When it went out, in milliseconds since 1970-01-01T00:00:00Z.
    pub at: i64,
    pub source: Source,
    pub took_ms: Option<u64>,
    /// The request as sent: its method, address and body, never its
    /// headers.
    pub method: &'a str,
    pub url: &'a str,
    pub body: Option<&'a str>,
    /// The answer as the provider sent it, or as the fake generated it;
    /// `None` when none came.
    pub answer: Option<&'a str>,
    pub ended: &'a Ended,
    /// For a model asked a prompt, the prompt's values as the code gave
    /// them, each field as its type's JSON (area 21; chunk 5.5v4b): what
    /// `jadpo ai record` asks the model with again.
    pub values: Option<&'a str>,
}

impl std::fmt::Debug for Seen<'_> {
    /// Never its values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seen")
            .field("connection", &self.connection)
            .field("operation", &self.operation)
            .field("source", &self.source)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

/// An attempt at a delivery, as it ended (chunk 7.5f; every attempt since
/// chunk E0): its subscriber, its state and, when the subscriber's action
/// kept a record of several changing calls, what became of each step it
/// reached, never a request, an answer or a key.
#[derive(Clone, Copy, Debug)]
pub struct DeliveryAttempt<'a> {
    pub delivery: [u8; 16],
    /// The subscriber, as a log names it.
    pub subscriber: &'a str,
    /// The state the attempt left it in: `succeeded`, `pending` (to be
    /// tried again), `failed`, `outcome_unknown` or `diverged`.
    pub state: &'a str,
    /// The steps its action reached under a record; empty for one that
    /// keeps none.
    pub steps: &'a [crate::steps::RunSteps],
    /// The event it delivers, by name (chunk E0).
    pub event: &'a str,
    /// The trace of the action that emitted the event: the request whose
    /// timeline lists the attempt (area 17; chunk E0).
    pub trace: Option<[u8; 16]>,
    /// How long the attempt took on the host's monotonic clock.
    pub ms: Option<u64>,
    /// Its event's outbox row, which `jadpo why <event id>` finds it by
    /// (chunk E0b).
    pub outbox: [u8; 16],
    /// The code its failure or fault ended it with, when it didn't
    /// succeed.
    pub code: Option<&'a str>,
    /// What its run did, when its context kept a timeline: the spans
    /// [`crate::timeline::attempt_spans`] gives (chunk E2).
    pub spans: Option<&'a serde_json::Value>,
}

/// A part of an invocation `jadpo watch` shows (area 17, "Watching code
/// run: `jadpo watch`"; chunk E6): a delivery's attempt or a schedule's
/// run, as [`crate::timeline::document_of`] writes it with each span's
/// values ([`crate::timeline::with_values`]) and what it was, and the
/// steps its action reached.
pub struct Watched<'a> {
    pub document: serde_json::Value,
    pub steps: &'a [crate::steps::RunSteps],
}

impl std::fmt::Debug for Watched<'_> {
    /// Never its values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watched").finish_non_exhaustive()
    }
}

/// Where a host keeps its development call log.
pub trait CallLog {
    /// Keeps `seen`.
    fn seen(&self, seen: &Seen<'_>);

    /// Hears each attempt at a delivery as it ends: `jadpo dev` keeps it
    /// for its request's timeline (chunk E0), and prints a line for one
    /// whose action reached steps under a record (chunk 7.5f).
    fn attempt_ended(&self, attempt: &DeliveryAttempt<'_>) {
        let _ = attempt;
    }

    /// Hears each delivery's attempt and schedule's run whole, with its
    /// values, for `jadpo watch` (chunk E6): only a host that keeps
    /// timelines hands one on.
    fn watched(&self, watched: &Watched<'_>) {
        let _ = watched;
    }
}
