//! Operations with effects (docs/compiler-runtime.md §2.5, chunk 7.0b):
//! the one entry point both executors call for an operation that reads
//! the invocation rather than only its values. `clock.now` reads its
//! clock; `random` its random bytes, recorded for a replay; `crypto` the
//! key its `key:` names, its random bytes (secret for a nonce) and, to
//! check a token's times, its clock; `json.read`, `json.write` and a
//! token's claims the codec the plan numbers for their site; and `emit`
//! the running action's outbox. The interpreter runs them here and keeps
//! no copy, and compiled code calls the same function, so the two can't
//! differ in what an effect does, only in how they reach it.
//!
//! Each is an [`Effect`], never source text: `clock.now` is the graph's
//! own node (`Expr::Now`), and the rest the standard operation [`is_effect`]
//! names or the `emit` statement. What an effect needs of the program is
//! handed over as [`Effects`]: the interpreter builds it from its plan,
//! compiled code from its statics.
//!
//! Since chunk 7.0c a call that leaves the process with no `retry:` of
//! its own (a store's file, an email, a capability's delivery) runs here
//! too, through [`call`], on the capability seam ([`crate::capability`]):
//! refused inside an open transaction, logged on its invocation through
//! the context's capabilities ([`Ctx::capabilities`]), its answer kept by
//! a recording and given back by a replay, and answered by the driver the
//! host gives, or a fake a test gives in its place. Since chunk 7.9d it
//! goes out the one way every outside call does
//! ([`crate::outside`]), which a provider's operation and the `ai` calls
//! take with their own retries. It is asynchronous, since a call waits on
//! the outside, where [`run`] never waits.

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use jadpo_std::config::ConfigPlan;
use jadpo_std::http::EventJson;
use jadpo_std::subscriber::EventsPlan;
use jadpo_std::{Kind, Op, RuleKey};
use jadpo_value::Value;
use jadpo_value::crypto::{Key, KeyRing};
use jadpo_value::json::{Problem, Unread};

use crate::capability::{Answer, Call, Repeat};
use crate::{Ctx, EmitRefused, Event, Failure, FaultKind, JsonCodecs, SqlValue};

/// An operation with effects, as its site names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect<'s> {
    /// `clock.now`: the time the invocation's clock reads (area 10), a
    /// test's fixed clock in a test (area 13).
    Now,
    /// A standard operation [`is_effect`] names, given its values in its
    /// parameters' order: `random`'s, `crypto`'s, `json.read` and
    /// `json.write`. `json` is the number the plan gives the type its site
    /// reads or writes: `json.read`'s and `json.write`'s, and
    /// `crypto.verify_jwt`'s with `as:`.
    Std { op: Op, json: Option<u32> },
    /// `emit` of an event of the type whose identity key is `event`
    /// (area 12), given the event's value.
    Emit { event: &'s str },
    /// `<Channel>.send` to the channel whose type's identity key is
    /// `channel` (area 12, "Sending to a channel"; chunk WS2), given its
    /// key, for a channel with one, then the message.
    Send { channel: &'s str },
    /// `later.run` of the action whose runs are kept under event key
    /// `event`, or `later.cancel` with none (area 12, "Running an action
    /// later"; chunk SC1): given the delay, the key when `key` numbers its
    /// type in the JSON table, then the action's arguments; `later.cancel`
    /// its key.
    Later {
        event: Option<&'s str>,
        key: Option<u32>,
    },
    /// `assert sent <Channel>(key)` in a test (area 12, "Channels in
    /// tests"; chunk WS2): whether a committed step sent to the channel
    /// whose type's identity key is `channel` at that key, given the key,
    /// for a channel with one, then the message compared, when it is.
    Sent { channel: &'s str },
    /// `.received` on a route test's socket (area 7, "Sockets in a route
    /// test"): every message of its channel it heard, given the socket.
    Received,
    /// `email.sent` in a test (area 16; chunk 7.3c): every email the test
    /// sent, as the email connection's fake caught it.
    SentEmails,
    /// A value a data builder makes for a field it leaves out (area 13,
    /// "Data builders"): of the type the plan's JSON table numbers `json`,
    /// keeping its rules, made as a fake's generated default is at the
    /// invocation's clock; `distinct` for a field a unique rule holds.
    Made { json: Option<u32>, distinct: bool },
}

/// What an effect runs with besides its values: the program's tables.
#[derive(Clone, Copy, Debug)]
pub struct Effects<'a> {
    /// The plan's JSON table with the program's validators and shapes:
    /// what `json.read`, `json.write` and a token's claims are read and
    /// written with (area 19), and an event's payload (area 12).
    pub json: JsonCodecs<'a>,
    /// Each event type's number in the JSON table, by identity key.
    pub event_numbers: &'a [EventJson],
    /// The program's subscribers, which an event is delivered to.
    pub events: &'a EventsPlan,
    /// The settings, which name a key setting in a defect.
    pub config: &'a ConfigPlan,
}

/// The key settings' keys, by the setting's number: what a `crypto` call's
/// `key: config.<name>` gives it (area 19), held apart from the values code
/// reads, since code never reads a key.
#[derive(Clone, Debug, Default)]
pub struct Keys(Vec<Option<KeyRing>>);

impl Keys {
    /// The keys the key settings of `plan` hold in `values`.
    pub fn read(plan: &ConfigPlan, values: &crate::config::ConfigValues) -> Keys {
        Keys(
            (0..plan.fields.len())
                .map(|at| crate::config::key_ring(plan, values, at as u32))
                .collect(),
        )
    }

    /// The keys `rings` hold, by setting number, for a test.
    #[cfg(test)]
    pub(crate) fn of(rings: Vec<Option<KeyRing>>) -> Keys {
        Keys(rings)
    }

    /// The key setting number `at` holds; `None` for one that isn't a key
    /// or has no value in this run.
    pub fn get(&self, at: u32) -> Option<&KeyRing> {
        self.0.get(at as usize)?.as_ref()
    }
}

/// Why an effect gave no value.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// A condition its call's `attempt` maps (area 10, "Time library and formatting"): its
    /// rule; how a report names it; and, for `mismatch`, the
    /// `DecodeProblem` a failure mapped from it receives, its first
    /// problem's field and rule, never the value (area 19, "Data
    /// formats").
    Broke {
        rule: RuleKey,
        written: String,
        problem: Option<Value>,
    },
    /// The operation's own fault, which the executor raises at its site.
    Fault(jadpo_value::Fault),
    /// What the checker or the plan rules out, named, for the executor to
    /// raise as a defect at its site.
    Defect(String),
    /// An inline function more than [`crate::MAX_INLINE_DEPTH`] deep, for
    /// the executor to raise as the `recursion_limit` fault at its site.
    TooDeep,
    /// The store failed as [`aside`] closed what the action had read: what
    /// a read there would raise, already raised at its site.
    Store(Stopped),
}

/// What a store's refusal stops a body with.
#[derive(Clone, Debug, PartialEq)]
pub enum Stopped {
    Failed(Box<Failure>),
    Fault(Box<crate::Fault>),
}

/// Whether standard operation `op` is an effect, run by [`run`] rather
/// than by `jadpo_value::run`, which refuses it: `json.read` and
/// `json.write`, which take the plan's codec for their call; `crypto`'s
/// operations, but `read_certificate`, which needs no key; and `random`'s,
/// which read the generator.
pub fn is_effect(op: Op) -> bool {
    matches!(op, Op::JsonRead | Op::JsonWrite)
        || jadpo_value::crypto::is_crypto(op)
        || op.reads_generator()
}

/// A standard-library operation, `op` with `values` in its parameters'
/// order, at a call's site: the one entry point both executors run every
/// standard operation through (chunk 8.1g). One with effects runs as
/// [`run`] runs it, `json` being its site's number in the plan's JSON
/// table; any other through `jadpo_value::run`, given the application's
/// `locales` and, for a collection operation, `each`, its inline function
/// run per item, which gives `None` once its body stopped (its caller
/// keeps why, and raises that instead of what this gives). An inline
/// function's values are per item, so an assertion keeps none of them. A
/// temporal condition or two currencies is a condition its call's
/// `attempt` maps; anything else the operation's fault.
pub fn standard(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    locales: Option<&jadpo_std::LocalePlan>,
    call: Standard,
    values: &[Value],
    each: Option<&mut Each<'_>>,
) -> Result<Value, Refused> {
    let Standard { op, json } = call;
    if is_effect(op) {
        return run(ctx, effects, Effect::Std { op, json }, values);
    }
    let result = match each {
        // An inline function runs inside the operation, a few frames
        // deeper on the thread's stack than its caller, so how many run at
        // once is counted, the same in both executors (chunk 8.4a).
        Some(each) => {
            if !ctx.inline_begin() {
                return Err(Refused::TooDeep);
            }
            ctx.pause_recording();
            let result = jadpo_value::run(op, values, locales, &mut |given| each(ctx, given));
            ctx.resume_recording();
            ctx.inline_end();
            result
        }
        None => jadpo_value::run(op, values, locales, &mut |_| None),
    };
    result.map_err(|fault| match fault {
        jadpo_value::Fault::Broke(rule) => broke(rule),
        fault => Refused::Fault(fault),
    })
}

/// [`standard`] for an operation that [runs aside](Op::runs_aside), waiting while the
/// host runs it, off the worker's thread on a native host
/// ([`crate::Host::aside`]; chunk 9.2). It gives what [`standard`] gives,
/// having read the same random bytes. A function and an inline function,
/// which never wait, run it through [`standard`].
///
/// What the running action has only read is a snapshot, closed first as
/// [`call`] closes it, so no database connection is held while the work
/// waits its turn (area 6, "Passwords hold no snapshot"; chunk 9.2b). A
/// transaction that has written stays open, and the work still runs.
pub async fn aside(ctx: &mut Ctx<'_>, op: Op, values: &[Value], at: u32) -> Result<Value, Refused> {
    if let Err(error) = ctx.close_snapshot().await {
        return Err(Refused::Store(match crate::read::refused(ctx, error, at) {
            crate::read::Interrupt::Failed(failure) => Stopped::Failed(failure),
            crate::read::Interrupt::Fault(fault) => Stopped::Fault(fault),
        }));
    }
    let work = jadpo_value::crypto::password_work(op, values, &mut |bytes| ctx.random_bytes(bytes))
        .map_err(Refused::Fault)?;
    let done = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&done);
    let run = move || {
        let ran = work.run();
        *kept.lock().unwrap_or_else(PoisonError::into_inner) = Some(ran);
    };
    ctx.host().aside(Box::new(run)).await;
    let done = done.lock().unwrap_or_else(PoisonError::into_inner).take();
    match done {
        Some(done) => done.value().map_err(Refused::Fault),
        None => Err(defect("a password's work that never finished")),
    }
}

/// A collection operation's inline function, given each item's values:
/// its value, or `None` once its body stopped.
pub type Each<'f> = dyn FnMut(&mut Ctx<'_>, &[Value]) -> Option<Value> + 'f;

/// A standard operation as its site names it: the operation, and the
/// number of the type its site reads or writes in the plan's JSON table
/// (`json.read`'s, `json.write`'s, `crypto.verify_jwt`'s with `as:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standard {
    pub op: Op,
    pub json: Option<u32>,
}

/// Runs `effect` with `values` in `ctx`, with what `effects` holds of the
/// program: its value (`Unit` for `emit`), or why it gave none.
pub fn run(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    effect: Effect<'_>,
    values: &[Value],
) -> Result<Value, Refused> {
    match effect {
        Effect::Now => Ok(Value::Instant(ctx.now())),
        Effect::SentEmails => {
            let caught = effects
                .events
                .emails
                .connection
                .as_deref()
                .and_then(|connection| ctx.host().capability(connection))
                .map(crate::capability::Capability::caught)
                .unwrap_or_default();
            Ok(Value::List(
                caught
                    .iter()
                    .map(crate::email::sent_email)
                    .collect::<Vec<_>>()
                    .into(),
            ))
        }
        Effect::Made { json, distinct } => made(ctx, effects, json, distinct),
        Effect::Emit { event } => {
            let [value] = values else {
                return Err(defect("an `emit` without its event"));
            };
            emit(ctx, effects, event, value.clone()).map(|()| Value::Unit)
        }
        Effect::Send { channel } => send(ctx, effects, channel, values).map(|()| Value::Unit),
        Effect::Later { event, key } => {
            let later = match (event, key) {
                (Some(event), key) => {
                    crate::later::run(&effects.json, effects.events, event, key, values)
                }
                (None, Some(key)) => crate::later::cancel(&effects.json, key, values),
                (None, None) => Err("a later cancel the plan gave no key".to_string()),
            }
            .map_err(Refused::Defect)?;
            ctx.later(later)
                .map_err(|_| defect("a later run outside an action"))?;
            Ok(Value::Unit)
        }
        Effect::Sent { channel } => {
            let Some(plan) = effects.events.channels.keyed(channel) else {
                return Err(defect("a channel the plan didn't number"));
            };
            let (key, compared) = match (plan.keyed, values) {
                (true, [key]) => (crate::channel::key_text(key), None),
                (true, [key, compared]) => (crate::channel::key_text(key), Some(compared)),
                (false, []) => (Some(String::new()), None),
                (false, [compared]) => (Some(String::new()), Some(compared)),
                _ => return Err(defect("an `assert sent` without its key")),
            };
            Ok(Value::Bool(ctx.sent().iter().any(|sent| {
                sent.key == plan.key
                    && key.as_deref() == Some(sent.to.as_str())
                    && compared.is_none_or(|compared| *compared == sent.value)
            })))
        }
        Effect::Received => {
            let id = match values {
                [Value::Record(socket)] => match socket.get("id") {
                    Some(Value::Text(id)) => id.to_string(),
                    _ => String::new(),
                },
                _ => String::new(),
            };
            Ok(Value::list(ctx.test_heard(&id)))
        }
        // JSON in memory runs with the codec the plan numbers for its call
        // (area 19, "Data formats").
        Effect::Std {
            op: op @ (Op::JsonRead | Op::JsonWrite),
            json,
        } => self::json(effects, op, json, values),
        // `crypto` runs with the key its `key:` names and the invocation's
        // random bytes (area 19, "Hashing and cryptography").
        Effect::Std { op, json } if jadpo_value::crypto::is_crypto(op) => {
            crypto(ctx, effects, op, json, values)
        }
        // `random` reads the invocation's random bytes: the host's
        // generator, a test's seed or a recorded run's (area 19, "Randomness").
        Effect::Std { op, .. } if op.reads_generator() => {
            jadpo_value::random::run(op, values, &mut |bytes: &mut [u8]| ctx.random_bytes(bytes))
                .map_err(Refused::Fault)
        }
        Effect::Std { .. } => Err(defect("an operation without effects run as one")),
    }
}

/// Why an outside call gave no value ([`call`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Unanswered {
    /// One of its operation's own failures, by its code: the condition
    /// its call's `attempt` maps, or a fault where it maps none (area 11,
    /// "Calling").
    Failed(String),
    /// What the runtime raises in its place (area 4): `unavailable` when it
    /// surely did nothing, or may have acted but sending it again is safe;
    /// `outcome_unknown` when it may have acted and, with no key, sending
    /// it again could act twice; `misconfigured` when no driver fills its
    /// connection or its credential was refused.
    Failure(Box<Failure>),
    /// Refused before it went out, for the executor to raise at its site:
    /// inside an open transaction, or in a replay that no longer matches
    /// its recording.
    Fault(FaultKind),
}

/// Sends `call` from `ctx`, a call with no `retry:` of its own (a store's
/// file, an email, a capability's delivery), through the one outside-call
/// path ([`crate::outside::send`], chunk 7.9d), once: its value, or why it
/// gave none. What the running action has only read is a snapshot, closed
/// before the call goes out once the versions of the rows it loaded are
/// read (chunk 7.4); refused while a transaction that has written is open
/// (area 6, "Outside calls hold no transaction"); in a replayed run,
/// answered from the recording without going out (area 17); otherwise
/// sent through the driver the host gives for its connection, logged on
/// the invocation as it goes out and again as it is answered
/// ([`crate::capability::Logged`]), and its answer kept while recording.
/// The log never holds its input or its answer.
pub async fn call(ctx: &mut Ctx<'_>, call: Call) -> Result<Value, Unanswered> {
    let sent = crate::outside::send(ctx, &call, crate::outside::Sending::once()).await?;
    match answered(call.repeat, sent.whole())? {
        Given::Value(value) => Ok(value),
        // Only a provider's operation is answered as it was sent, or with
        // its generated default.
        Given::Wire(_) => Err(Unanswered::Fault(FaultKind::Defect(
            "an answer as sent where a capability's value was expected".into(),
        ))),
        #[cfg(feature = "testing")]
        Given::Generated | Given::Recorded => Err(Unanswered::Fault(FaultKind::Defect(
            "an answer as sent where a capability's value was expected".into(),
        ))),
    }
}

/// What a call that was answered gives ([`answered`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Given {
    /// Its value: a capability's, or a fake's in a provider's place.
    Value(Value),
    /// A provider's answer as it was sent, for its site to decode (area
    /// 11, "Decoding"; chunk 7.2c).
    Wire(std::rc::Rc<str>),
    /// A provider operation's generated default, for its site to make
    /// from the operation's output type (chunk 7.2d).
    #[cfg(feature = "testing")]
    Generated,
    /// A provider operation's recording, for its site to fill (chunk
    /// 7.2d2).
    #[cfg(feature = "testing")]
    Recorded,
}

/// What `answer` gives a call that may be sent again as `repeat` says.
pub(crate) fn answered(repeat: Repeat, answer: Answer) -> Result<Given, Unanswered> {
    let raised = |failure: Failure| Err(Unanswered::Failure(Box::new(failure)));
    match answer {
        Answer::Value(value) => Ok(Given::Value(value)),
        Answer::Wire(text) => Ok(Given::Wire(text)),
        #[cfg(feature = "testing")]
        Answer::Generated => Ok(Given::Generated),
        #[cfg(feature = "testing")]
        Answer::Recorded => Ok(Given::Recorded),
        Answer::Failed(code) => Err(Unanswered::Failed(code)),
        Answer::Unavailable => raised(crate::unavailable()),
        Answer::RetryAfter(millis) => raised(crate::refused(Some(millis))),
        // Sent again under its key, or a call that changes nothing, it
        // acts once: a retry is safe.
        Answer::Unknown | Answer::TimedOut if repeat != Repeat::Unkeyed => {
            raised(crate::unavailable())
        }
        Answer::Unknown | Answer::TimedOut => raised(crate::outcome_unknown()),
        Answer::Misconfigured => raised(crate::misconfigured()),
        // Reading it again gives the same (chunk C6c).
        Answer::TooLong => Err(Unanswered::Fault(FaultKind::Provider(
            crate::provider::too_long("the call"),
        ))),
    }
}

fn defect(what: &str) -> Refused {
    Refused::Defect(what.to_string())
}

/// A condition its `attempt` maps, named as a construction's broken rule
/// is: `max:`.
fn broke(rule: RuleKey) -> Refused {
    Refused::Broke {
        rule,
        written: format!("{}:", rule.word()),
        problem: None,
    }
}

/// `json.read`'s `mismatch`, naming its first problem.
fn mismatch(problem: &Problem) -> Refused {
    Refused::Broke {
        rule: RuleKey::Mismatch,
        written: mismatch_written(problem),
        problem: Some(decode_problem(problem)),
    }
}

/// `emit`: `value`, an event of type `event`, kept in the running action's
/// outbox with its payload, its type's contract JSON, and the subscribers
/// it is delivered to once the action commits (area 12; chunk 6.1b).
fn emit(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    event: &str,
    value: Value,
) -> Result<(), Refused> {
    let Some(number) = effects
        .event_numbers
        .iter()
        .find(|known| known.key == event)
        .map(|known| known.number)
    else {
        return Err(defect("an event type the plan didn't number"));
    };
    let payload = match effects.json.write(number, &value) {
        Ok(SqlValue::Json(text)) => text,
        Ok(_) => return Err(defect("an event with no payload")),
        Err(why) => return Err(Refused::Defect(why)),
    };
    let subscribers = effects
        .events
        .hearing(event, None)
        .map(|subscriber| subscriber.key.clone())
        .collect();
    let event = Event {
        key: event.to_string(),
        value,
        payload,
        subscribers,
    };
    ctx.emit(event).map_err(|refused| match refused {
        EmitRefused::OutsideAction => defect("an `emit` outside an action"),
        EmitRefused::TooMany => defect("more than 1,000 events emitted by one action"),
        EmitRefused::TooLarge => defect("an event past 64 KB"),
    })
}

/// `<Channel>.send(key, message)` (area 12, "Sending to a channel"; chunk
/// WS2): the message written as its type's JSON, in its frame with an id
/// of its own, kept in the running action's boundary to go once it
/// commits; refused outside an action, and past one action's limits.
fn send(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    channel: &str,
    values: &[Value],
) -> Result<(), Refused> {
    let Some(plan) = effects.events.channels.keyed(channel) else {
        return Err(defect("a channel the plan didn't number"));
    };
    let (to, message) = match (plan.keyed, values) {
        (true, [key, message]) => match crate::channel::key_text(key) {
            Some(to) => (to, message),
            None => return Err(defect("a channel's key that isn't an `id`")),
        },
        (false, [message]) => (String::new(), message),
        _ => return Err(defect("a send without its key or its message")),
    };
    let data = match effects.json.write(plan.message, message) {
        Ok(SqlValue::Json(text)) => text,
        Ok(_) => return Err(defect("a channel's message with no JSON")),
        Err(why) => return Err(Refused::Defect(why)),
    };
    let Some(id) = ctx.new_id() else {
        return Err(defect("no random bytes for a channel message's id"));
    };
    let frame = crate::channel::frame(plan, &crate::uuid_text(&id), &data);
    if frame.len() > crate::channel::MAX_FRAME_BYTES {
        return Err(defect("a channel's message past 64 KiB"));
    }
    let sent = crate::channel::Sent {
        key: plan.key.clone(),
        channel: plan.name.clone(),
        to,
        frame,
        value: message.clone(),
    };
    ctx.send(sent).map_err(|refused| match refused {
        EmitRefused::OutsideAction => defect("a channel's send outside an action"),
        EmitRefused::TooMany => defect("more than 1,000 messages sent by one action"),
        EmitRefused::TooLarge => defect("a channel's message past 64 KiB"),
    })
}

/// `json.read` or `json.write` (area 19, "Data formats"), through the
/// wire's codec for the type its site names. A document that isn't JSON
/// is `malformed`, and one that isn't the type `mismatch`, each for the
/// call's `attempt` to map; the report names the first problem's field
/// and rule, never the value.
fn json(
    effects: &Effects<'_>,
    op: Op,
    number: Option<u32>,
    values: &[Value],
) -> Result<Value, Refused> {
    let Some(codec) = number.and_then(|number| effects.json.types.get(number as usize).copied())
    else {
        return Err(defect("a JSON call the plan gave no codec"));
    };
    let codecs = effects.json.codecs;
    match (op, values) {
        (Op::JsonWrite, [value]) => Ok(Value::text(&codecs.write_value(codec, value))),
        (Op::JsonRead, [text, _]) => codecs
            .read_sent(codec, text)
            .map_err(|unread| match unread {
                Unread::Malformed => Refused::Broke {
                    rule: RuleKey::Malformed,
                    written: format!("`{}`", RuleKey::Malformed.word()),
                    problem: None,
                },
                Unread::Mismatch(problem) => mismatch(&problem),
            }),
        _ => Err(defect("a JSON call without its values")),
    }
}

/// Only a test makes values for a data builder, so a program built
/// without testing has none to make.
#[cfg(not(feature = "testing"))]
fn made(_: &mut Ctx<'_>, _: &Effects<'_>, _: Option<u32>, _: bool) -> Result<Value, Refused> {
    Err(defect("a data builder outside a test"))
}

/// A value a data builder makes (area 13, "Data builders"): what a fake
/// would answer for the type `number` names, read as that type. With
/// `distinct`, its text carries part of a new identity, so two records a
/// unique rule holds apart can both be made.
#[cfg(feature = "testing")]
fn made(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    number: Option<u32>,
    distinct: bool,
) -> Result<Value, Refused> {
    let Some(number) = number else {
        return Err(defect("a made value the plan gave no codec"));
    };
    made_value(ctx, effects.json, number, distinct).map_err(defect)
}

/// What [`made`] makes, for a builder the runner calls too (area 13,
/// "Tests generated for each route"; chunk W2b): a value of the type the
/// JSON table numbers `number`, or what stopped one being made.
#[cfg(feature = "testing")]
pub(crate) fn made_value(
    ctx: &mut Ctx<'_>,
    json: JsonCodecs<'_>,
    number: u32,
    distinct: bool,
) -> Result<Value, &'static str> {
    let Some(codec) = json.types.get(number as usize).copied() else {
        return Err("a made value the plan gave no codec");
    };
    let now = ctx.now();
    let mark = if distinct {
        let Some(bytes) = ctx.new_id() else {
            return Err("no random bytes for a made value");
        };
        Some(jadpo_value::encoding::to_hex(&bytes[12..16]))
    } else {
        None
    };
    let mut uuid = || crate::fakes::uuid_text(ctx.new_id().unwrap_or_default());
    let mut making = crate::fakes::Making {
        now,
        uuid: &mut uuid,
    };
    let codecs = json.codecs;
    let made = crate::fakes::generated_marked(&codecs, codec, &mut making, mark.as_deref());
    codecs
        .read_value(codec, &Value::text(&made.to_string()))
        .map_err(|_| "a made value that doesn't keep its type's rules")
}

/// A `crypto` operation (area 19, "Hashing and cryptography"), in
/// `jadpo-value`'s `crypto` module: given the key ring the [`Key`] its
/// `key:` holds stands for (chunk 10.3d), a key setting's as the program
/// started with it or a key held as data, never the key as a value code
/// reads, and the invocation's random bytes for a nonce or a salt.
/// `decrypt`'s `unreadable` is for its `attempt` to map.
fn crypto(
    ctx: &mut Ctx<'_>,
    effects: &Effects<'_>,
    op: Op,
    json: Option<u32>,
    values: &[Value],
) -> Result<Value, Refused> {
    let key_at = op
        .operation()
        .params
        .iter()
        .position(|param| matches!(param.kind, Kind::Builtin(builtin) if builtin.is_key()));
    // The key settings' keys, as the program started with them (chunk
    // 7.9e).
    let started = ctx.started();
    let keys = match key_at.map(|place| values.get(place)) {
        None => None,
        Some(Some(Value::Key(Key::Setting(setting)))) => match started.keys().get(*setting) {
            Some(keys) => Some(keys),
            None => {
                let name = effects
                    .config
                    .fields
                    .get(*setting as usize)
                    .map(|field| field.name.as_str())
                    .unwrap_or_default();
                return Err(Refused::Defect(format!(
                    "the key `config.{name}` has no value in this run"
                )));
            }
        },
        Some(Some(Value::Key(Key::Held(keys)))) => Some(keys.as_ref()),
        Some(_) => return Err(defect("a key that isn't a key")),
    };
    // `verify_jwt` checks a token's times against the invocation's clock,
    // as `clock.now` reads it (area 19, chunk 5.5r), and `verify_totp`
    // takes its step from it (chunk P10).
    let now = if op.reads_clock() { ctx.now() } else { 0 };
    // With `as:`, its claims of the application's own type are read with
    // the codec the plan numbers for the call (chunk 5.5r4).
    if op == Op::CryptoVerifyJwt
        && let Some(number) = json
    {
        return claims(effects, values, number, now);
    }
    // An encryption's nonce is secret randomness, never kept on a
    // recording's tape nor taken from a replayed one, so a replay never
    // seals with a nonce production used under the same key (chunk 5.8a);
    // a password's salt is the invocation's random bytes, as `random`'s
    // are.
    // A new key's bytes are secret too, so no recording's tape ever holds a
    // key unsealed (chunk P9).
    let secret = matches!(op, Op::CryptoEncrypt | Op::CryptoNewKey);
    let made = jadpo_value::crypto::run(
        op,
        values,
        keys,
        &mut |bytes: &mut [u8]| {
            if secret {
                ctx.secret_random_bytes(bytes)
            } else {
                ctx.random_bytes(bytes)
            }
        },
        now,
    );
    made.map_err(|fault| match fault {
        jadpo_value::Fault::Broke(rule) => broke(rule),
        fault => Refused::Fault(fault),
    })
}

/// `crypto.verify_jwt(..., as:)` (chunk 5.5r4): the token checked as
/// without `as:`, then its own claims read through the codec for the type
/// `as:` names, `mismatch` naming the first problem's field and rule,
/// never the value, as `json.read`'s does.
fn claims(
    effects: &Effects<'_>,
    values: &[Value],
    number: u32,
    now: i64,
) -> Result<Value, Refused> {
    let codec = effects.json.types.get(number as usize).copied();
    let (Some(codec), [token, keys, issuer, audience, rest @ ..]) = (codec, values) else {
        return Err(defect("a token's claims the plan gave no codec"));
    };
    // Its `keys:` or its `secret:` (chunk P10).
    let Ok(trusted) = jadpo_value::crypto::trusted(keys, rest.get(1).unwrap_or(&Value::None))
    else {
        return Err(defect("a token checked against neither keys nor a secret"));
    };
    let token = match token {
        Value::Secret(secret) => secret.expose().to_string(),
        Value::Text(text) => text.to_string(),
        _ => return Err(defect("a token that isn't a `Jwt`")),
    };
    let option = |value: &Value| match value {
        Value::Text(text) => Some(text.to_string()),
        _ => None,
    };
    let read = jadpo_value::jwt::verify_jwt_as(
        &token,
        trusted,
        option(issuer).as_deref(),
        option(audience).as_deref(),
        now,
        &effects.json.codecs,
        codec,
    );
    read.map_err(|refusal| match refusal {
        jadpo_value::jwt::Refusal::Token(jadpo_value::Fault::Broke(rule)) => broke(rule),
        jadpo_value::jwt::Refusal::Token(fault) => Refused::Fault(fault),
        jadpo_value::jwt::Refusal::Mismatch(problem) => mismatch(&problem),
    })
}

/// `json.read`'s first problem as a `DecodeProblem` (area 19, "Data
/// formats"): its field's path and its rule, never the value.
pub(crate) fn decode_problem(problem: &Problem) -> Value {
    let [(field, _), (rule, _)] = jadpo_std::http::DECODE_PROBLEM_FIELDS;
    Value::record(
        jadpo_std::http::DECODE_PROBLEM,
        vec![
            (Rc::from(field), Value::text(&problem.field)),
            (Rc::from(rule), Value::text(&problem.rule)),
        ],
    )
}

/// How a report names `json.read`'s first problem: "`mismatch` (`max` on
/// `lines.2.quantity`)", or, for the document itself, "`mismatch`
/// (`type`)".
fn mismatch_written(problem: &Problem) -> String {
    let word = RuleKey::Mismatch.word();
    if problem.field.is_empty() {
        format!("`{word}` (`{}`)", problem.rule)
    } else {
        format!("`{word}` (`{}` on `{}`)", problem.rule, problem.field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The draft-irtf-cfrg-xchacha key, 80 81 ... 9f, as a setting holds
    /// it and as its bytes.
    const KEY_TEXT: &str = "gIGCg4SFhoeIiYqLjI2Oj5CRkpOUlZaXmJmam5ydnp8";

    fn key_bytes() -> Vec<u8> {
        (0x80u8..=0x9f).collect()
    }

    /// `op` run on `values` in a context whose program started with
    /// `KEY_TEXT` as key setting number 1, and none at 0.
    fn crypto_run(op: Op, values: &[Value]) -> Result<Value, Refused> {
        crypto_run_at(op, values, crate::Clock::TEST)
    }

    /// [`crypto_run`] with the invocation's clock at `clock`.
    fn crypto_run_at(op: Op, values: &[Value], clock: crate::Clock) -> Result<Value, Refused> {
        let places = crate::Places::new();
        let host = crate::MemoryHost::new();
        let mut ctx = Ctx::new(
            &places,
            &host,
            crate::Env {
                seed: Some(7),
                clock,
            },
        );
        let ring = KeyRing::from_key_text(KEY_TEXT, None).expect("a key");
        ctx.start(Rc::new(crate::Started::with_keys(Keys::of(vec![
            None,
            Some(ring),
        ]))));
        let config = ConfigPlan::default();
        let effects = Effects {
            json: crate::JsonCodecs::NONE,
            event_numbers: &[],
            events: &EventsPlan::default(),
            config: &config,
        };
        run(&mut ctx, &effects, Effect::Std { op, json: None }, values)
    }

    fn seal(key: Key) -> Value {
        crypto_run(
            Op::CryptoEncrypt,
            &[
                Value::text("a note"),
                Value::Key(key),
                Value::text("note-1"),
            ],
        )
        .expect("sealed")
    }

    fn open(sealed: Value, key: Key) -> Result<Value, Refused> {
        crypto_run(
            Op::CryptoDecrypt,
            &[sealed, Value::Key(key), Value::text("note-1")],
        )
    }

    #[test]
    fn a_key_held_as_data_and_a_setting_s_key_seal_alike() {
        let opened = Value::Bytes(Rc::from(&b"a note"[..]));
        let by_setting = seal(Key::Setting(1));
        let held = seal(Key::held(&key_bytes()));
        assert_eq!(open(held, Key::Setting(1)), Ok(opened.clone()));
        assert_eq!(
            open(by_setting.clone(), Key::held(&key_bytes())),
            Ok(opened)
        );
        assert!(matches!(
            open(by_setting, Key::held(&[0u8; 32])),
            Err(Refused::Broke {
                rule: RuleKey::Unreadable,
                ..
            })
        ));
    }

    fn hex(text: &str) -> Vec<u8> {
        jadpo_value::encoding::from_hex(text).expect("hexadecimal")
    }

    fn secret(kind: &'static str, text: &str) -> Value {
        Value::Secret(jadpo_value::secret::Secret::new(kind, text))
    }

    /// A key per device signs, gives its public key and MACs with its
    /// standard's known answers through the entry point both executors run
    /// (chunk P10): RFC 8032's second test key, and RFC 4231's second case
    /// under a `SigningKey` held as data.
    #[test]
    fn a_key_held_as_data_gives_its_standard_s_known_answers() {
        let device = Key::held(&hex(
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        ));
        let signature = hex(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        );
        assert_eq!(
            crypto_run(
                Op::CryptoSign,
                &[Value::text("r"), Value::Key(device.clone())]
            ),
            Ok(Value::Bytes(Rc::from(signature.as_slice())))
        );
        assert_eq!(
            crypto_run(Op::CryptoPublicKey, &[Value::Key(device)]),
            Ok(Value::text("PUAXw-hDiVqStwqnTRt-vJyYLM8uxJaMwM1V8Sr0Zgw"))
        );
        let shared = Key::held(b"Jefe");
        let mac = hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        let body = Value::text("what do ya want for nothing?");
        assert_eq!(
            crypto_run(Op::CryptoHmac, &[body.clone(), Value::Key(shared.clone())]),
            Ok(Value::Bytes(Rc::from(mac.as_slice())))
        );
        assert_eq!(
            crypto_run(
                Op::CryptoVerifyHmac,
                &[
                    body,
                    Value::Bytes(Rc::from(mac.as_slice())),
                    Value::Key(shared)
                ]
            ),
            Ok(Value::Bool(true))
        );
    }

    /// `verify_totp` takes its step from the invocation's clock: RFC 6238's
    /// SHA-1 code at 1111111111 seconds, and the step either side (chunk
    /// P10).
    #[test]
    fn a_one_time_code_is_checked_against_the_invocation_s_clock() {
        let check = |code: &str, seconds: i64| {
            crypto_run_at(
                Op::CryptoVerifyTotp,
                &[
                    secret("OneTimeCode", code),
                    secret("TotpSecret", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
                    Value::None,
                    Value::Int(8),
                ],
                crate::Clock::fixed(seconds * 1000),
            )
        };
        assert_eq!(check("14050471", 1_111_111_111), Ok(Value::Bool(true)));
        assert_eq!(check("14050471", 1_111_111_141), Ok(Value::Bool(true)));
        assert_eq!(check("14050471", 1_111_111_171), Ok(Value::Bool(false)));
        assert_eq!(check("14050471", 59), Ok(Value::Bool(false)));
    }

    /// `verify_jwt`'s `secret:`, a `SecretText`, checks an HS256 token,
    /// and a token with neither keys nor a secret is a defect (chunk P10).
    #[test]
    fn a_shared_secret_checks_a_token_through_the_runtime() {
        let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL3BhcnRuZXIuZXhhbXBsZS5jb20iLCJzdWIiOiJtZW1iZXItNDIiLCJhdWQiOiJjbGluaWMiLCJleHAiOjE3OTIzMTc2MDAsImlhdCI6MTc5MjMxMzk0MH0.hQgXwdqilL7b7BMq-GBfhIqitrZS75ZoKmdreJS0ZV8";
        let at = crate::Clock::fixed(1_792_314_000_000);
        let checked = |shared: Value, keys: Value| {
            crypto_run_at(
                Op::CryptoVerifyJwt,
                &[
                    secret("Jwt", token),
                    keys,
                    Value::None,
                    Value::text("clinic"),
                    Value::None,
                    shared,
                ],
                at,
            )
        };
        let Ok(Value::Record(claims)) = checked(
            secret("SecretText", "partner-shared-secret-0123456789abcdef"),
            Value::None,
        ) else {
            panic!("the partner's token");
        };
        assert_eq!(claims.get("sub"), Some(&Value::text("member-42")));
        assert!(matches!(
            checked(
                secret("SecretText", "another-partner-secret-0123456789abcdef"),
                Value::None
            ),
            Err(Refused::Broke {
                rule: RuleKey::InvalidSignature,
                ..
            })
        ));
        assert!(matches!(
            checked(Value::None, Value::None),
            Err(Refused::Fault(jadpo_value::Fault::Shape))
        ));
    }

    #[test]
    fn no_number_stands_for_a_key() {
        for key in [Value::Int(1), Value::text(KEY_TEXT)] {
            assert_eq!(
                crypto_run(Op::CryptoHmac, &[Value::text("body"), key]),
                Err(Refused::Defect("a key that isn't a key".to_string()))
            );
        }
        assert_eq!(
            crypto_run(
                Op::CryptoHmac,
                &[Value::text("body"), Value::Key(Key::Setting(0))]
            ),
            Err(Refused::Defect(
                "the key `config.` has no value in this run".to_string()
            ))
        );
    }

    #[test]
    fn a_key_prints_as_nothing_of_itself() {
        for key in [Key::Setting(1), Key::held(&key_bytes())] {
            assert_eq!(Value::Key(key.clone()).to_string(), "<key>");
            assert_eq!(Value::Key(key).described(), "a key");
        }
    }

    #[test]
    fn the_effects_are_json_crypto_with_a_key_and_random() {
        for operation in jadpo_std::OPERATIONS {
            let op = operation.op;
            let expected = operation.namespace == "random"
                || operation.namespace == "json"
                || (operation.namespace == "crypto" && op != Op::CryptoReadCertificate);
            assert_eq!(is_effect(op), expected, "{}", operation.qualified());
        }
    }
}
