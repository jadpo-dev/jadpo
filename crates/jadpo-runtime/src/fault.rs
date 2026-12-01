//! Faults: what the runtime raises by itself (area 4, "Faults"). They are
//! never declared, listed in `fails`, rejected or matched; they go straight
//! to the boundary, which answers `internal_fault`, and carry the frames of
//! where they happened.

use crate::{Frame, Places};

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// An `Int` result past the 64-bit range (area 2, question 8).
    IntOverflow,
    /// A `Decimal` result past 38 digits.
    DecimalOverflow,
    /// An `Instant` or `CalendarDate` result outside the years 0000 to
    /// 9999 (area 10).
    TimeRange,
    /// A test moved its clock backwards, which only moves forward (area
    /// 13, "Controlling time").
    ClockBackward,
    /// A call past [`crate::MAX_DEPTH`] frames (area 3, question 14).
    RecursionLimit,
    /// The route's deadline passed while the body ran without waiting:
    /// the executor stopped it (area 7, "Time limits"), and the route
    /// answers 504 `deadline_exceeded` with nothing kept.
    DeadlineExceeded,
    /// Something the language declares that a later chunk builds, as
    /// written: `Todo.get`, `emit`, `clock.now`.
    NotBuiltYet(String),
    /// A defect the checker should have ruled out, in a few words.
    Defect(String),
    /// A store refused in a way no driver classifies, with its reason
    /// (docs/compiler-runtime.md §2.6): a database a test couldn't get, or
    /// an error the server gave.
    Store(String),
    /// A provider's answer the call can't read (area 11, "Decoding";
    /// chunk 7.2c): one that doesn't decode as its operation's output,
    /// named by the operation, the field and the rule, never the value, or
    /// a refusal with a code the operation doesn't declare; or a call
    /// refused before it is sent, because a path placeholder's value
    /// would leave its segment (area 11, "How the input is sent"); or a
    /// webhook's reply that can't be written as the XML its provider takes,
    /// by the rule it broke (area 11, "Replies in XML"; chunk L2d).
    Provider(String),
    /// An outside call, named (`mail.send`), made while the action's
    /// transaction was open, which the runtime refuses before it goes out
    /// (area 6, "Outside calls hold no transaction"; chunk 7.0c).
    CallInTransaction(String),
    /// A rerun of an action with several changing calls that no longer
    /// matches its record, named by the step, its operation and the fields
    /// that differ, never a value (area 12, "A rerun replays"; chunk
    /// 7.5b): stopped before anything more is sent, and held for an
    /// operator rather than failed.
    Diverged(String),
    /// A `File` written to a field it doesn't fit (area 16, "What a
    /// write checks"; chunk B1): kept in another store, of a type the
    /// field's `types:` doesn't list, or larger than its `max_size:`.
    /// `why` names the field and what didn't fit, never the file's bytes,
    /// and `next` what to change. The program's own mistake, since only
    /// the runtime makes a `File`, from what the action gave `put`.
    FileRefused { why: String, next: String },
    /// More records matched a query's `limit: every` than it reads, the
    /// most (area 6, "Every record that matches"): the read gives none
    /// back rather than a list cut short, and the operation ends as a
    /// defect does, its writes undone.
    TooManyRecords { most: u64 },
    /// A crash `jadpo test` made at a step of an action with several
    /// changing calls (area 13; chunk 7.5d): the run stops as a process
    /// that died would, nothing it wrote kept, and what ran it starts it
    /// again.
    Crashed,
}

/// The form a bug in Jadpo is reported on. It is public text: no
/// request, header or setting value is ever put in a link to it.
pub const BUG_REPORT_URL: &str = "https://github.com/jadpo-dev/jadpo/issues/new?template=bug.yml";

impl FaultKind {
    /// Whether the fault is a bug in Jadpo rather than in the app: a
    /// defect the checker should have ruled out. The client still gets
    /// `500 internal_fault`; only the operator's log says more.
    pub fn is_jadpo_bug(&self) -> bool {
        matches!(self, FaultKind::Defect(_))
    }

    /// What it says went wrong, for the operator's log: a reason the
    /// runtime or a driver wrote, which names a setting, a field or a
    /// statement's problem and never a value. A fault with no more to say
    /// than its classification has none.
    pub fn cause(&self) -> Option<&str> {
        match self {
            FaultKind::NotBuiltYet(why)
            | FaultKind::Defect(why)
            | FaultKind::Store(why)
            | FaultKind::Provider(why)
            | FaultKind::CallInTransaction(why)
            | FaultKind::Diverged(why)
            | FaultKind::FileRefused { why, .. } => Some(why),
            FaultKind::IntOverflow
            | FaultKind::DecimalOverflow
            | FaultKind::TimeRange
            | FaultKind::ClockBackward
            | FaultKind::RecursionLimit
            | FaultKind::DeadlineExceeded
            | FaultKind::TooManyRecords { .. }
            | FaultKind::Crashed => None,
        }
    }

    /// The part of the runtime it happened in, when it happened in the
    /// runtime's own work rather than at an operator or a call in the
    /// app's code (area 17, "Errors point at the `.jadpo` line"): its
    /// frame reads `runtime: <component>`, innermost, above the app's line
    /// that reached it. A store that refused is `store`, a provider's
    /// answer the call couldn't read `provider calls`, a rerun that no
    /// longer matches its record `steps`. Every other fault happened at
    /// the app's line, which its frames name.
    pub fn component(&self) -> Option<&'static str> {
        match self {
            FaultKind::Store(_) => Some("store"),
            FaultKind::Provider(_) => Some("provider calls"),
            FaultKind::Diverged(_) => Some("steps"),
            _ => None,
        }
    }

    /// The classification its log event names (area 4, question 9; area
    /// 17): `int_overflow`, `recursion_limit`, and `internal_fault` for any
    /// other defect.
    pub fn classification(&self) -> &'static str {
        match self {
            FaultKind::IntOverflow => "int_overflow",
            FaultKind::DecimalOverflow => "decimal_overflow",
            FaultKind::TimeRange => "time_out_of_range",
            FaultKind::ClockBackward => "clock_backward",
            FaultKind::RecursionLimit => "recursion_limit",
            FaultKind::DeadlineExceeded => "deadline_exceeded",
            FaultKind::NotBuiltYet(_) => "not_built_yet",
            FaultKind::CallInTransaction(_) => "call_in_transaction",
            FaultKind::Diverged(_) => "diverged",
            FaultKind::Crashed => "crashed",
            FaultKind::FileRefused { .. } => "file_refused",
            FaultKind::TooManyRecords { .. } => "too_many_records",
            FaultKind::Defect(_) | FaultKind::Store(_) | FaultKind::Provider(_) => "internal_fault",
        }
    }
}

impl From<jadpo_value::Fault> for FaultKind {
    /// What an operator's or operation's fault is to the runtime: overflow
    /// is the program's, the rest are defects the checker rules out.
    fn from(fault: jadpo_value::Fault) -> FaultKind {
        match fault {
            jadpo_value::Fault::IntOverflow => FaultKind::IntOverflow,
            jadpo_value::Fault::DecimalOverflow => FaultKind::DecimalOverflow,
            jadpo_value::Fault::TimeRange => FaultKind::TimeRange,
            // The interpreter turns a condition into the failure its
            // `attempt` maps; one that reaches here had no `attempt`.
            jadpo_value::Fault::Broke(_) => {
                FaultKind::Defect("a temporal condition no `attempt` maps".into())
            }
            jadpo_value::Fault::DivisionByZero => {
                FaultKind::Defect("a division by zero, which the checker rules out".into())
            }
            jadpo_value::Fault::NoRandomness => {
                FaultKind::Defect("randomness on a host with no generator and no seed".into())
            }
            jadpo_value::Fault::EmptyRange => {
                FaultKind::Defect("`random.integer` given a `min` above its `max`".into())
            }
            jadpo_value::Fault::DateOnlyRule => FaultKind::Defect(
                "a recurrence on dates asked for instants; its days come from a date `from:`"
                    .into(),
            ),
            jadpo_value::Fault::NoCentre => FaultKind::Defect(
                "`geo.centroid` of a shape whose weights cancel, such as two opposite points"
                    .into(),
            ),
            jadpo_value::Fault::ZeroVector => FaultKind::Defect(
                "a cosine distance from a vector of zeros, which has no direction".into(),
            ),
            jadpo_value::Fault::Shape | jadpo_value::Fault::Stopped => {
                FaultKind::Defect("a value of a kind the checker would have refused".into())
            }
        }
    }
}

/// A fault and where it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub kind: FaultKind,
    /// The shadow stack when it happened, innermost first: the first
    /// frame's site is where.
    pub frames: Vec<Frame>,
}

impl Fault {
    /// The frame it happened in.
    pub fn site(&self) -> Option<Frame> {
        self.frames.first().copied()
    }

    /// Its frames as area 17 logs them, innermost first:
    /// `domains/ordering/actions/price_line.jadpo:4  action price_line`,
    /// under `runtime: <component>` when it happened in the runtime's own
    /// work ([`FaultKind::component`]). A run of frames naming one place,
    /// as a recursion makes, is one frame with how many it stands for, and
    /// past [`LOGGED_FRAMES`] frames the middle is counted rather than
    /// listed, so an event stays one short line. Places and names only,
    /// never a value.
    pub fn stack(&self, places: &Places) -> Vec<String> {
        cut_stack(self.frames_logged(places))
    }

    /// [`Fault::stack`], every frame listed.
    pub fn frames_logged(&self, places: &Places) -> Vec<String> {
        let mut stack: Vec<String> = self
            .kind
            .component()
            .map(|component| format!("{RUNTIME_FRAME}{component}"))
            .into_iter()
            .collect();
        stack.extend(
            places
                .collapse(&self.frames)
                .into_iter()
                .map(|run| match run.repeats {
                    1 => run.place.to_string(),
                    n => format!("{} ({n} times)", run.place),
                }),
        );
        stack
    }
}

/// How a frame inside the runtime's own code starts: `runtime: store`.
pub const RUNTIME_FRAME: &str = "runtime: ";

/// The most frames a logged stack lists: half from each end, the rest
/// counted between them.
pub const LOGGED_FRAMES: usize = 40;

/// `stack`, past [`LOGGED_FRAMES`] its innermost and outermost halves with
/// a count of the frames between them.
pub fn cut_stack(mut stack: Vec<String>) -> Vec<String> {
    if stack.len() <= LOGGED_FRAMES {
        return stack;
    }
    let half = LOGGED_FRAMES / 2;
    let outer = stack.split_off(stack.len() - half);
    let left = stack.len() - half;
    stack.truncate(half);
    stack.push(format!("… {left} more frames"));
    stack.extend(outer);
    stack
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{CallablePlace, SitePlace};
    use crate::{Frame, Places};

    fn places() -> Places {
        let mut places = Places::new();
        places.push(CallablePlace {
            label: "action price_line".into(),
            file: "domains/ordering/actions/price_line.jadpo".into(),
            line: 3,
            sites: vec![SitePlace::line(4)],
        });
        places.push(CallablePlace {
            label: "function down".into(),
            file: "main.jadpo".into(),
            line: 1,
            sites: vec![SitePlace::line(5)],
        });
        places
    }

    #[test]
    fn a_store_that_refused_is_a_frame_of_the_runtime_above_the_apps_line() {
        let fault = Fault {
            kind: FaultKind::Store("PostgreSQL refused (26000)".into()),
            frames: vec![Frame {
                callable: 0,
                site: 0,
            }],
        };
        assert_eq!(
            fault.stack(&places()),
            [
                "runtime: store",
                "domains/ordering/actions/price_line.jadpo:4  action price_line"
            ]
        );
        let overflow = Fault {
            kind: FaultKind::IntOverflow,
            frames: fault.frames.clone(),
        };
        assert_eq!(
            overflow.stack(&places()),
            ["domains/ordering/actions/price_line.jadpo:4  action price_line"]
        );
    }

    #[test]
    fn a_recursion_is_logged_once_with_its_count() {
        let fault = Fault {
            kind: FaultKind::RecursionLimit,
            frames: vec![
                Frame {
                    callable: 1,
                    site: 0
                };
                1000
            ],
        };
        assert_eq!(
            fault.stack(&places()),
            ["main.jadpo:5  function down (1000 times)"]
        );
    }

    #[test]
    fn a_long_stack_keeps_both_ends_and_counts_the_middle() {
        let stack: Vec<String> = (0..100).map(|n| n.to_string()).collect();
        let cut = cut_stack(stack);
        assert_eq!(cut.len(), LOGGED_FRAMES + 1);
        assert_eq!(cut[0], "0");
        assert_eq!(cut[20], "… 60 more frames");
        assert_eq!(cut[21], "80");
        assert_eq!(cut[40], "99");
    }
}
