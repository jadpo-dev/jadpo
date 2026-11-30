//! What waits while the collector can't be reached (area 16, "When the
//! collector can't be reached"; chunk O6).
//!
//! A payload the collector didn't answer, or answered with one of the
//! statuses OTLP says to send again after (429, 502, 503 and 504), is kept
//! here and sent again later, oldest first. What is kept is bounded:
//! keeping a payload past the bound drops the oldest first, and each one
//! dropped is counted, by its signal, until the collector is told in
//! `jadpo.telemetry.dropped`. Only a payload's signal and its body are
//! kept, the body exactly as it would have been sent, so nothing is held
//! that the telemetry rules wouldn't send: never a header, so never the
//! credential.
//!
//! Natively the payloads are kept on disk, by the native host; on Workers,
//! and wherever a host has no disk of its own, in memory ([`InMemory`]).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Signal;

/// How much [`InMemory`] keeps: a Worker's isolate has 128 MB, and this
/// is a few hundred requests' telemetry.
pub const MEMORY_BOUND: usize = 4 << 20;

/// The most kept payloads one send takes, oldest first: a Worker's
/// invocation is allowed 50 requests out on Cloudflare's free plan, and
/// the app's own calls need the rest.
pub const MOST_A_SEND: usize = 20;

/// How long a program waits after the collector couldn't be reached
/// before it tries again, doubling each time it still can't, up to
/// [`LONGEST_WAIT_MS`]; payloads made meanwhile are kept.
pub const FIRST_WAIT_MS: u64 = 1_000;

/// The longest wait between tries.
pub const LONGEST_WAIT_MS: u64 = 60_000;

/// The statuses OTLP/HTTP says a payload may be sent again after.
pub const RETRYABLE: [u16; 4] = [429, 502, 503, 504];

/// How many payloads of each signal were dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    pub traces: u64,
    pub metrics: u64,
    pub logs: u64,
}

impl Dropped {
    pub fn is_empty(&self) -> bool {
        self.traces == 0 && self.metrics == 0 && self.logs == 0
    }

    pub fn total(&self) -> u64 {
        self.traces
            .saturating_add(self.metrics)
            .saturating_add(self.logs)
    }

    /// One more of `signal`.
    pub fn count(&mut self, signal: Signal) {
        let slot = self.slot(signal);
        *slot = slot.saturating_add(1);
    }

    /// Each signal's count, in [`Signal::ALL`]'s order.
    pub fn each(&self) -> [(Signal, u64); 3] {
        [
            (Signal::Traces, self.traces),
            (Signal::Metrics, self.metrics),
            (Signal::Logs, self.logs),
        ]
    }

    /// These counts less `reported`, never below none.
    pub fn less(&self, reported: Dropped) -> Dropped {
        Dropped {
            traces: self.traces.saturating_sub(reported.traces),
            metrics: self.metrics.saturating_sub(reported.metrics),
            logs: self.logs.saturating_sub(reported.logs),
        }
    }

    fn slot(&mut self, signal: Signal) -> &mut u64 {
        match signal {
            Signal::Traces => &mut self.traces,
            Signal::Metrics => &mut self.metrics,
            Signal::Logs => &mut self.logs,
        }
    }
}

/// One kept payload: what a buffer calls it, its signal and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: String,
    pub signal: Signal,
    pub body: Vec<u8>,
}

/// Held while one sender takes kept payloads: dropped, the next may.
pub type Claim = Box<dyn std::any::Any>;

/// Where a program keeps what it couldn't send: see the module.
pub trait Unsent {
    /// Keeps `body`, a payload of `signal`, dropping the oldest kept ones,
    /// counted, until it fits; a payload larger than the whole bound is
    /// dropped itself.
    fn keep(&self, signal: Signal, body: Vec<u8>);

    /// The `most` oldest payloads kept, oldest first.
    fn oldest(&self, most: usize) -> Vec<Kept>;

    /// Lets go of the payload `id`: sent, or refused.
    fn remove(&self, id: &str);

    /// How many payloads are kept.
    fn waiting(&self) -> usize;

    /// What was dropped and not yet reported.
    fn dropped(&self) -> Dropped;

    /// That `reported` of what was dropped reached the collector.
    fn reported(&self, reported: Dropped);

    /// Whether this sender may take kept payloads now: `None` while
    /// another does.
    fn claim(&self) -> Option<Claim>;
}

impl<T: Unsent + ?Sized> Unsent for std::sync::Arc<T> {
    fn keep(&self, signal: Signal, body: Vec<u8>) {
        (**self).keep(signal, body);
    }

    fn oldest(&self, most: usize) -> Vec<Kept> {
        (**self).oldest(most)
    }

    fn remove(&self, id: &str) {
        (**self).remove(id);
    }

    fn waiting(&self) -> usize {
        (**self).waiting()
    }

    fn dropped(&self) -> Dropped {
        (**self).dropped()
    }

    fn reported(&self, reported: Dropped) {
        (**self).reported(reported);
    }

    fn claim(&self) -> Option<Claim> {
        (**self).claim()
    }
}

#[derive(Default)]
struct Held {
    kept: VecDeque<Kept>,
    bytes: usize,
    next: u64,
    dropped: Dropped,
}

/// Payloads kept in memory, at most `bound` bytes of bodies: a Worker's,
/// and a native program's when its folder can't be used.
pub struct InMemory {
    bound: usize,
    held: Mutex<Held>,
    taking: std::sync::Arc<AtomicBool>,
}

impl std::fmt::Debug for InMemory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InMemory")
            .field("bound", &self.bound)
            .field("waiting", &self.waiting())
            .finish_non_exhaustive()
    }
}

impl InMemory {
    pub fn new(bound: usize) -> InMemory {
        InMemory {
            bound,
            held: Mutex::default(),
            taking: std::sync::Arc::default(),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Default for InMemory {
    fn default() -> InMemory {
        InMemory::new(MEMORY_BOUND)
    }
}

/// Lets the next sender take kept payloads when dropped.
struct Taking(std::sync::Arc<AtomicBool>);

impl Drop for Taking {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Unsent for InMemory {
    fn keep(&self, signal: Signal, body: Vec<u8>) {
        let mut held = self.held();
        if body.len() > self.bound {
            held.dropped.count(signal);
            return;
        }
        while held.bytes + body.len() > self.bound {
            let Some(oldest) = held.kept.pop_front() else {
                break;
            };
            held.bytes -= oldest.body.len();
            held.dropped.count(oldest.signal);
        }
        held.next += 1;
        let id = held.next.to_string();
        held.bytes += body.len();
        held.kept.push_back(Kept { id, signal, body });
    }

    fn oldest(&self, most: usize) -> Vec<Kept> {
        self.held().kept.iter().take(most).cloned().collect()
    }

    fn remove(&self, id: &str) {
        let mut held = self.held();
        if let Some(at) = held.kept.iter().position(|kept| kept.id == id)
            && let Some(kept) = held.kept.remove(at)
        {
            held.bytes -= kept.body.len();
        }
    }

    fn waiting(&self) -> usize {
        self.held().kept.len()
    }

    fn dropped(&self) -> Dropped {
        self.held().dropped
    }

    fn reported(&self, reported: Dropped) {
        let mut held = self.held();
        held.dropped = held.dropped.less(reported);
    }

    fn claim(&self) -> Option<Claim> {
        self.taking
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        Some(Box::new(Taking(std::sync::Arc::clone(&self.taking))))
    }
}

/// When a program tries the collector again: after a wait that doubles
/// from [`FIRST_WAIT_MS`] to [`LONGEST_WAIT_MS`] each time it still
/// can't be reached, and at once after it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retry {
    /// When it may try again, in milliseconds since 1970; none while the
    /// collector answers.
    pub at_ms: Option<i64>,
    /// How long it waited last.
    pub waited_ms: u64,
}

impl Retry {
    /// Whether it waits still at `now_ms`.
    pub fn waiting(&self, now_ms: i64) -> bool {
        self.at_ms.is_some_and(|at| now_ms < at)
    }

    /// The collector couldn't be reached at `now_ms`.
    pub fn unreachable(&mut self, now_ms: i64) {
        let wait = if self.waited_ms == 0 {
            FIRST_WAIT_MS
        } else {
            self.waited_ms.saturating_mul(2).min(LONGEST_WAIT_MS)
        };
        self.waited_ms = wait;
        self.at_ms = Some(now_ms.saturating_add(wait as i64));
    }

    /// The collector was reached.
    pub fn reached(&mut self) {
        *self = Retry::default();
    }
}

/// What came of one send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The collector took it.
    Sent,
    /// The collector refused it: sending it again wouldn't change that.
    Refused,
    /// It didn't reach the collector, or the collector said to try again.
    Unreachable,
}

impl Delivery {
    /// What a send's answer, or why there was none, means.
    pub fn of(answer: &Result<u16, String>) -> Delivery {
        match answer {
            Ok(status) if (200..300).contains(status) => Delivery::Sent,
            Ok(status) if RETRYABLE.contains(status) => Delivery::Unreachable,
            Ok(_) => Delivery::Refused,
            Err(_) => Delivery::Unreachable,
        }
    }
}
