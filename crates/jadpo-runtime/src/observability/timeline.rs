//! What an invocation did, kept whole enough to read back on the
//! developer's machine (area 17, "The request timeline in `jadpo dev`";
//! chunk E0): beside its spans ([`crate::spans`]), each statement its
//! stores ran, under the span it ran in, with its SQL and its parameters,
//! each transaction's end, each event it emitted, and the failure that
//! ended it with where it was raised.
//!
//! Only a host that keeps timelines asks for one
//! ([`crate::Host::keeps_timelines`]: `jadpo dev`'s), and a test that
//! keeps its trace for `--keep-failed` ([`crate::Ctx::keep_timeline`]), so
//! a deployable pays nothing for it. Its transactions are wrapped as they
//! begin ([`Watch::watched`]), so neither executor adds anything.
//!
//! It also keeps what `jadpo why` explains from it (chunk E0b): whether
//! policy concealed the record the failure that ended it was raised for,
//! each event's outbox id, and each display read a cache was asked for,
//! served or not and why.
//!
//! And, for `jadpo test new --from` alone (chunk E0c), what replaying it
//! needs, whole ([`Captured`]): the route's placeholders and input as they
//! were read, each record a read gave, and each provider call's answer. It
//! holds values in full, so only `jadpo dev`'s host hands it on, to a file
//! on the developer's machine; a `Password` or other secret is never kept,
//! and its `Debug` shows no value.
//!
//! And, for `jadpo watch` alone (chunk E6), each action's, read's, write's
//! and outside call's input and output, as code writes them
//! ([`Shown`]): only a host that keeps timelines keeps them, `jadpo dev`'s,
//! which writes them to a file only its owner can read; a secret is
//! shown only as `<redacted …>`, as a value's text always shows one.
//!
//! A parameter is shown by area 4's rule for a failure's internal fields
//! in logs: an identifier, a number, a boolean, a time or an enum's
//! variant as its value, text as its keyed hash, so two values can be told
//! apart without either being seen. A statement's parameters carry no type
//! of their own, so the store that runs it says which hold a variant
//! ([`crate::Transaction::variants`]; chunk E2), as the name its column
//! stores; every other text is hashed.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::{Value as Json, json};

use crate::logging::Hasher;
use crate::spans::{Ended, Kind, Spans};
use crate::{Frame, Places};
use crate::{LocalFuture, Row, SqlValue, StoreError, Transaction};

/// The version of the timeline document ([`document`]).
pub const SCHEMA_VERSION: u32 = 1;

/// The most records a request's reads keep for `jadpo test new --from`.
pub const MOST_RECORDS: usize = 200;

/// What `jadpo test new --from` replays a request with (area 17,
/// "Capturing a failing request as a test"; chunk E0c), kept whole.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Captured {
    /// The invocation's clock as the route started, in milliseconds since
    /// 1970-01-01T00:00:00Z; `None` until a route read its values.
    pub started: Option<i64>,
    /// Each placeholder's value, in the path's order.
    pub params: Vec<Option<jadpo_value::Value>>,
    /// The route's input, as it was read.
    pub input: Option<jadpo_value::Value>,
    /// Each record a read gave, with the table it was read from, at most
    /// [`MOST_RECORDS`].
    pub records: Vec<(String, jadpo_value::Value)>,
    /// Whether a read gave more records than are kept, or one that was
    /// changed without being read couldn't be read after.
    pub records_dropped: bool,
    /// Each provider call, in order: the operation as `fakes:` names it
    /// (`couriers.bookings.create`), and what it answered: its value, or
    /// the code of the failure it gave.
    pub calls: Vec<(String, Result<jadpo_value::Value, String>)>,
}

impl std::fmt::Debug for Captured {
    /// Never its values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Captured")
            .field("started", &self.started)
            .field("params", &self.params.len())
            .field("records", &self.records.len())
            .field("calls", &self.calls.len())
            .finish_non_exhaustive()
    }
}

/// One thing a timeline keeps, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// A statement a store ran, inside span `span` (by its place in the
    /// invocation's list), or `None` outside every span: the runtime's own
    /// bookkeeping, such as an idempotency key.
    Statement {
        span: Option<u32>,
        sql: String,
        /// Each parameter as shown: `0192f0c4-…`, `7`, `true`, a text's
        /// keyed hash.
        params: Vec<String>,
        /// The rows it gave or changed; `None` when the store refused it.
        rows: Option<u64>,
    },
    /// A transaction ended: committed or rolled back, and whether it had
    /// written anything.
    Ended { committed: bool, wrote: bool },
    /// An event written to the outbox, by its type's identity key, with
    /// its outbox row's id when the statement gave one.
    Emitted { event: String, id: Option<String> },
    /// A route's display read a cache was asked for (area 6, "Where a read
    /// comes from"; chunk E0b).
    Cache(Cached),
    /// A write made from an old copy refused inside span `span`: the
    /// version it expected and the one its record holds (chunk E2).
    Version {
        span: Option<u32>,
        expected: i64,
        found: i64,
    },
}

/// What a cache did for a display read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cached {
    /// The query's identity key (`query planning.todos_for_owner`), or for
    /// an entity's record cache, `<Entity> records`.
    pub key: String,
    /// The connection the cache is kept in.
    pub store: String,
    /// Its `keep:`, in milliseconds.
    pub keep_ms: u64,
    /// The write revision the request carried, when it carried one.
    pub revision: Option<i64>,
    pub how: CacheHow,
}

/// Whether a cache served a display read, and why not when it didn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheHow {
    /// Served from a copy read `age_ms` before.
    Served { age_ms: i64 },
    /// No copy was kept for it.
    NoCopy,
    /// A change committed since the copy was read, so it was cleared.
    Cleared,
    /// The request's revision is newer than the copy: the client's own
    /// write came after it.
    Newer { age_ms: i64 },
    /// An argument holds a secret, which is never hashed into a key.
    Secret,
    /// The cache couldn't be asked: it didn't answer, or owes a clear.
    Unanswered,
}

impl CacheHow {
    /// As the document writes it.
    pub fn word(self) -> &'static str {
        match self {
            CacheHow::Served { .. } => "served",
            CacheHow::NoCopy => "no_copy",
            CacheHow::Cleared => "cleared",
            CacheHow::Newer { .. } => "newer_revision",
            CacheHow::Secret => "secret_argument",
            CacheHow::Unanswered => "unanswered",
        }
    }
}

/// The failure that ended the invocation, and where it was raised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raised {
    pub name: String,
    pub code: String,
    pub at: Option<Frame>,
    /// Policy hid the record it was raised for, answering as if it didn't
    /// exist (area 4, "Concealing records").
    pub concealed: bool,
}

/// A timeline as it was kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    pub seen: Vec<Seen>,
    /// What each read or write span is of, by its place in the list:
    /// `Todo.get`, `Todo.update`.
    pub names: BTreeMap<u32, String>,
    /// Who it ran as: `user 0192…`, `service …`.
    pub caller: Option<String>,
    /// How the caller signed in (area 8, "How a session started"; chunk
    /// E3): the `SignInMethod` its session recorded, by name, `None` for
    /// one that recorded none; and whether a second factor was proved. A
    /// role's `requires:` is judged against these, so `jadpo why` says
    /// whether it counted.
    pub sign_in: Option<String>,
    pub multi_factor: bool,
    pub raised: Option<Raised>,
    /// The path the request took (area 16, "Path IDs"; chunk E1).
    pub path: Option<crate::path_ids::PathId>,
    /// What replaying it needs, for `jadpo test new --from` (chunk E0c).
    pub captured: Captured,
    /// What a request for a page did, when it was one (area 22; chunk
    /// PG12), as its report says it.
    pub page: Option<Box<Json>>,
    /// Each span's input and output as code writes them, by its place in
    /// the list, for `jadpo watch` (chunk E6); kept only on a host that
    /// keeps timelines.
    pub values: BTreeMap<u32, Shown>,
}

/// A span's values as `jadpo watch` shows them (area 17, "Values in full,
/// in development only"; chunk E6): each argument, and what it gave, as
/// code writes a value (area 17, "Values in reports").
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub input: Vec<String>,
    pub output: Option<String>,
}

impl std::fmt::Debug for Shown {
    /// Never its values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shown")
            .field("input", &self.input.len())
            .field("output", &self.output.is_some())
            .finish()
    }
}

/// The most of one value [`Shown`] keeps, in bytes: past it, what is kept
/// ends `…`.
pub const MOST_SHOWN: usize = 64 * 1024;

/// `value` as code writes it, at most [`MOST_SHOWN`] bytes.
fn written(value: &jadpo_value::Value) -> String {
    let mut text = value.to_string();
    if text.len() > MOST_SHOWN {
        let mut end = MOST_SHOWN;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

/// A timeline being kept, shared with the transactions it watches.
#[derive(Clone)]
pub struct Watch(Rc<Kept>);

struct Kept {
    /// The innermost span open now, which a statement is kept under.
    current: Cell<Option<u32>>,
    timeline: RefCell<Timeline>,
    hasher: Hasher,
    /// Whether it keeps values for `jadpo watch`: only on a host that
    /// keeps timelines (chunk E6).
    values: bool,
    /// Whether it keeps only what replaying it needs, and none of its
    /// statements: a page's report's (chunk PG12).
    lean: bool,
}

/// What one route of several an invocation ran read and ended in (chunk
/// PG12).
#[derive(Debug, Default)]
pub(crate) struct Part {
    pub params: Vec<Option<jadpo_value::Value>>,
    pub input: Option<jadpo_value::Value>,
    pub raised: Option<Raised>,
    /// How many records and provider calls were kept by its end.
    pub records: usize,
    pub calls: usize,
}

/// The key a timeline's hashes are made with when the host's log has
/// none to give: the process's own, so two values compare across its
/// requests.
static KEY: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();

fn key(host: &dyn crate::Host) -> Vec<u8> {
    KEY.get_or_init(|| {
        let mut key = [0u8; 32];
        if !host.random(&mut key) {
            use std::hash::{BuildHasher, Hasher as _};
            for chunk in key.chunks_mut(8) {
                let mut state = std::collections::hash_map::RandomState::new().build_hasher();
                state.write_usize(chunk.as_ptr() as usize);
                for (byte, drawn) in chunk.iter_mut().zip(state.finish().to_le_bytes()) {
                    *byte = drawn;
                }
            }
        }
        key
    })
    .to_vec()
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch").finish_non_exhaustive()
    }
}

impl Watch {
    #[inline(never)]
    pub(crate) fn new(host: &dyn crate::Host) -> Watch {
        Watch(Rc::new(Kept {
            current: Cell::new(None),
            timeline: RefCell::new(Timeline::default()),
            hasher: Hasher::of(host).or_key(|| key(host)),
            values: host.keeps_timelines(),
            lean: false,
        }))
    }

    /// One that keeps what replaying a request needs alone.
    #[inline(never)]
    pub(crate) fn lean(host: &dyn crate::Host) -> Watch {
        Watch(Rc::new(Kept {
            current: Cell::new(None),
            timeline: RefCell::new(Timeline::default()),
            hasher: Hasher::of(host).or_key(|| key(host)),
            values: false,
            lean: true,
        }))
    }

    /// What was read and raised since this was last asked, taken, so the
    /// next route's is told from it.
    pub(crate) fn part(&self) -> Part {
        let mut timeline = self.0.timeline.borrow_mut();
        Part {
            params: std::mem::take(&mut timeline.captured.params),
            input: timeline.captured.input.take(),
            raised: timeline.raised.take(),
            records: timeline.captured.records.len(),
            calls: timeline.captured.calls.len(),
        }
    }

    /// Puts back what the route its request is replayed by read, and the
    /// failure that ended it.
    pub(crate) fn put_back(
        &self,
        params: &[Option<jadpo_value::Value>],
        input: Option<&jadpo_value::Value>,
        raised: Option<&Raised>,
    ) {
        let mut timeline = self.0.timeline.borrow_mut();
        timeline.captured.params = params.to_vec();
        timeline.captured.input = input.cloned();
        timeline.raised = raised.cloned();
    }

    /// Whether a record with `id` has been read.
    pub(crate) fn has_read(&self, id: &jadpo_value::Value) -> bool {
        let timeline = self.0.timeline.borrow();
        timeline.captured.records.iter().any(|(_, record)| {
            matches!(record, jadpo_value::Value::Record(record) if record.get("id") == Some(id))
        })
    }

    /// Keeps `records`, as they were before the request changed them, ahead
    /// of those it read, which may be of the same records changed; and
    /// whether any was `missed`.
    pub(crate) fn records_before(&self, records: Vec<(String, jadpo_value::Value)>, missed: bool) {
        let mut timeline = self.0.timeline.borrow_mut();
        timeline.captured.records.splice(0..0, records);
        timeline.captured.records_dropped |= missed;
    }

    /// Whether a transaction that wrote has committed since `seen` things
    /// were kept ([`Watch::seen_len`]).
    pub(crate) fn committed_since(&self, seen: usize) -> bool {
        let timeline = self.0.timeline.borrow();
        timeline.seen.iter().skip(seen).any(|seen| {
            matches!(
                seen,
                Seen::Ended {
                    committed: true,
                    wrote: true
                }
            )
        })
    }

    /// Keeps the input of the span at `span`, when values are kept.
    #[cold]
    #[inline(never)]
    pub(crate) fn input(&self, span: u32, args: &[jadpo_value::Value]) {
        if self.0.values {
            let input = args.iter().map(written).collect();
            self.0
                .timeline
                .borrow_mut()
                .values
                .entry(span)
                .or_default()
                .input = input;
        }
    }

    /// Keeps what the span at `span` gave, when values are kept.
    #[cold]
    #[inline(never)]
    pub(crate) fn output(&self, span: u32, value: &jadpo_value::Value) {
        if self.0.values {
            let output = written(value);
            self.0
                .timeline
                .borrow_mut()
                .values
                .entry(span)
                .or_default()
                .output = Some(output);
        }
    }

    /// Keeps `text`, what the span at `span` gave as a provider sent it,
    /// when values are kept.
    #[cold]
    #[inline(never)]
    pub(crate) fn output_text(&self, span: u32, text: &str) {
        if self.0.values {
            let mut text = text.to_string();
            if text.len() > MOST_SHOWN {
                let mut end = MOST_SHOWN;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                text.push('…');
            }
            self.0
                .timeline
                .borrow_mut()
                .values
                .entry(span)
                .or_default()
                .output = Some(text);
        }
    }

    /// How many things it has kept in order so far: where a part of the
    /// invocation that starts now begins ([`run_document`]).
    pub fn seen_len(&self) -> usize {
        self.0.timeline.borrow().seen.len()
    }

    /// Statements from now on are kept under span `span`.
    pub(crate) fn set_current(&self, span: Option<u32>) {
        self.0.current.set(span);
    }

    pub(crate) fn name(&self, span: u32, name: String) {
        self.0.timeline.borrow_mut().names.insert(span, name);
    }

    pub(crate) fn set_caller(&self, caller: Option<&crate::Caller>) {
        let mut timeline = self.0.timeline.borrow_mut();
        timeline.caller = caller.map(|caller| caller.key.clone());
        timeline.sign_in = caller.and_then(|caller| caller.sign_in.clone());
        timeline.multi_factor = caller.is_some_and(|caller| caller.multi_factor);
    }

    /// Keeps the failure that ended it, unless one already did: the
    /// innermost is the one raised.
    pub(crate) fn raised(&self, failure: &crate::Failure) {
        let mut timeline = self.0.timeline.borrow_mut();
        if timeline.raised.is_none() {
            timeline.raised = Some(Raised {
                name: failure.name.clone(),
                code: failure.code.clone(),
                at: failure.frames.first().copied(),
                concealed: failure
                    .internal
                    .iter()
                    .any(|(name, _)| name == "concealed_by"),
            });
        }
    }

    /// Keeps a route's values as it read them, with its clock (chunk E0c).
    pub(crate) fn route_read(
        &self,
        started: i64,
        params: &[Option<jadpo_value::Value>],
        input: Option<&jadpo_value::Value>,
    ) {
        let mut timeline = self.0.timeline.borrow_mut();
        timeline.captured.started = Some(started);
        timeline.captured.params = params.to_vec();
        timeline.captured.input = input.cloned();
    }

    /// Keeps each record `value`, what `plan` read, gave (chunk E0c).
    pub(crate) fn records_read(
        &self,
        plan: &jadpo_std::read::ReadPlan,
        value: &jadpo_value::Value,
    ) {
        use jadpo_std::read::Cardinality;
        use jadpo_value::Value;
        if plan.layer || plan.redis.is_some() {
            return;
        }
        let Some(table) = main_table(&plan.select.sql) else {
            return;
        };
        let items: Vec<&Value> = match (plan.cardinality, value) {
            (Cardinality::One | Cardinality::Optional, Value::Record(_)) => vec![value],
            (Cardinality::List, Value::List(items)) => items.iter().collect(),
            (Cardinality::Page, Value::Record(page)) => match page.get("items") {
                Some(Value::List(items)) => items.iter().collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let mut timeline = self.0.timeline.borrow_mut();
        for item in items {
            if !matches!(item, Value::Record(_)) {
                continue;
            }
            if timeline.captured.records.len() >= MOST_RECORDS {
                timeline.captured.records_dropped = true;
                return;
            }
            timeline
                .captured
                .records
                .push((table.clone(), item.clone()));
        }
    }

    /// Keeps what a provider call answered (chunk E0c).
    pub(crate) fn called(&self, operation: String, answer: Result<jadpo_value::Value, String>) {
        self.0
            .timeline
            .borrow_mut()
            .captured
            .calls
            .push((operation, answer));
    }

    /// Keeps the versions a write made from an old copy was refused for,
    /// under the span running now.
    pub(crate) fn version(&self, expected: i64, found: i64) {
        let span = self.0.current.get();
        self.0.timeline.borrow_mut().seen.push(Seen::Version {
            span,
            expected,
            found,
        });
    }

    /// Keeps what a cache did for a display read.
    pub(crate) fn cached(&self, cached: Cached) {
        self.0.timeline.borrow_mut().seen.push(Seen::Cache(cached));
    }

    /// What it has kept so far.
    pub fn taken(&self) -> Timeline {
        self.0.timeline.borrow().clone()
    }

    /// `transaction`, its statements kept in this timeline.
    pub(crate) fn watched(&self, transaction: Box<dyn Transaction>) -> Box<dyn Transaction> {
        Box::new(Watched {
            inner: transaction,
            watch: self.clone(),
            wrote: false,
            variants: Vec::new(),
        })
    }

    fn statement(&self, sql: &str, params: &[SqlValue], rows: Option<u64>, variants: &[u32]) {
        if self.0.lean {
            return;
        }
        let mut timeline = self.0.timeline.borrow_mut();
        if sql == crate::outbox::INSERT_OUTBOX {
            if let Some(SqlValue::Array(_, keys)) = params.get(1) {
                let ids: Vec<Option<String>> = match params.first() {
                    Some(SqlValue::Array(_, ids)) => ids
                        .iter()
                        .map(|id| match id {
                            SqlValue::Uuid(bytes) => Some(crate::read::uuid_text(bytes)),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                for (at, key) in keys.iter().enumerate() {
                    if let SqlValue::Text(event) = key {
                        timeline.seen.push(Seen::Emitted {
                            event: event.clone(),
                            id: ids.get(at).cloned().flatten(),
                        });
                    }
                }
            }
            return;
        }
        let params = params
            .iter()
            .enumerate()
            .map(|(at, param)| {
                if variants.contains(&(at as u32)) {
                    variant(param, &self.0.hasher)
                } else {
                    shown(param, &self.0.hasher)
                }
            })
            .collect();
        timeline.seen.push(Seen::Statement {
            span: self.0.current.get(),
            sql: sql.to_string(),
            params,
            rows,
        });
    }

    fn ended(&self, committed: bool, wrote: bool) {
        self.0
            .timeline
            .borrow_mut()
            .seen
            .push(Seen::Ended { committed, wrote });
    }
}

/// A parameter as a timeline shows it.
fn shown(param: &SqlValue, hasher: &Hasher) -> String {
    let hash = |bytes: &[u8]| hasher.hash(bytes).unwrap_or_else(|| "hidden".to_string());
    match param {
        SqlValue::Null(_) => "none".to_string(),
        SqlValue::Bool(bool) => bool.to_string(),
        SqlValue::Int2(int) => int.to_string(),
        SqlValue::Int4(int) => int.to_string(),
        SqlValue::Int8(int) => int.to_string(),
        SqlValue::Numeric(number) => number.clone(),
        SqlValue::Float8(bits) => f64::from_bits(*bits).to_string(),
        SqlValue::Uuid(bytes) => crate::read::uuid_text(bytes),
        SqlValue::Timestamp(micros) => jadpo_std::format_instant(micros.div_euclid(1000)),
        SqlValue::LocalTimestamp(micros) => {
            let instant = jadpo_std::format_instant(micros.div_euclid(1000));
            instant.trim_end_matches('Z').to_string()
        }
        SqlValue::Date(days) => jadpo_std::format_date(*days),
        SqlValue::Time(micros) => {
            let seconds = micros.div_euclid(1_000_000);
            format!(
                "{:02}:{:02}:{:02}",
                seconds / 3600,
                (seconds / 60) % 60,
                seconds % 60
            )
        }
        SqlValue::Text(text) => hash(text.as_bytes()),
        SqlValue::Json(text) => hash(text.as_bytes()),
        SqlValue::Bytes(bytes) => hash(bytes),
        SqlValue::Array(_, items) => {
            let items: Vec<String> = items.iter().map(|item| shown(item, hasher)).collect();
            format!("[{}]", items.join(", "))
        }
        SqlValue::Range { .. } | SqlValue::Vector(_) | SqlValue::Geography(_) => {
            hash(format!("{param:?}").as_bytes())
        }
    }
}

/// A parameter that holds an enum's variant, as a timeline shows it: the
/// name its column stores, or each of a list's; anything else as
/// [`shown`] shows it.
fn variant(param: &SqlValue, hasher: &Hasher) -> String {
    match param {
        SqlValue::Text(name) => name.clone(),
        SqlValue::Array(_, items) => {
            let items: Vec<String> = items.iter().map(|item| variant(item, hasher)).collect();
            format!("[{}]", items.join(", "))
        }
        other => shown(other, hasher),
    }
}

/// A transaction whose statements a timeline keeps.
struct Watched {
    inner: Box<dyn Transaction>,
    watch: Watch,
    wrote: bool,
    /// The parameters of the next statement that hold a variant.
    variants: Vec<u32>,
}

/// Whether `sql` changes something.
fn writes(sql: &str) -> bool {
    let start = sql.trim_start();
    ["INSERT", "UPDATE", "DELETE"]
        .iter()
        .any(|word| start.starts_with(word))
        || start.starts_with("WITH")
            && [" INSERT ", " UPDATE ", " DELETE "]
                .iter()
                .any(|word| start.contains(word))
}

impl Transaction for Watched {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let variants = std::mem::take(&mut self.variants);
            let rows = self.inner.query(sql, params).await;
            self.wrote |= writes(sql) && sql != crate::outbox::INSERT_OUTBOX;
            let count = rows.as_ref().ok().map(|rows| rows.len() as u64);
            self.watch.statement(sql, params, count, &variants);
            rows
        })
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async move {
            let variants = std::mem::take(&mut self.variants);
            let changed = self.inner.execute(sql, params).await;
            self.wrote |= writes(sql) && sql != crate::outbox::INSERT_OUTBOX;
            self.watch
                .statement(sql, params, changed.as_ref().ok().copied(), &variants);
            changed
        })
    }

    fn query_loading<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
        table: &'a str,
        id: u32,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let variants = std::mem::take(&mut self.variants);
            let rows = self.inner.query_loading(sql, params, table, id).await;
            let count = rows.as_ref().ok().map(|rows| rows.len() as u64);
            self.watch.statement(sql, params, count, &variants);
            rows
        })
    }

    fn query_beside_held<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let variants = std::mem::take(&mut self.variants);
            let rows = self.inner.query_beside_held(sql, params).await;
            let count = rows.as_ref().ok().map(|rows| rows.len() as u64);
            self.watch.statement(sql, params, count, &variants);
            rows
        })
    }

    fn query_each<'a>(
        &'a mut self,
        reads: &'a [crate::Reading<'a>],
    ) -> LocalFuture<'a, crate::Readings> {
        Box::pin(async move {
            let read = self.inner.query_each(reads).await;
            for (reading, rows) in reads.iter().zip(&read) {
                let count = rows.as_ref().ok().map(|rows| rows.len() as u64);
                self.wrote |= reading.loads.is_none() && writes(reading.sql);
                self.watch
                    .statement(reading.sql, &reading.params, count, &reading.variants);
            }
            read
        })
    }

    fn version_read(&self, table: &str, id: &SqlValue) -> Option<String> {
        self.inner.version_read(table, id)
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.inner.batch(sql)
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.savepoint()
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.release_savepoint()
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.rollback_to_savepoint()
    }

    fn watched(&self) -> bool {
        true
    }

    fn variants(&mut self, at: &[u32]) {
        self.variants = at.to_vec();
    }

    fn last(&mut self) {
        self.inner.last();
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        let Watched {
            inner,
            watch,
            wrote,
            ..
        } = *self;
        Box::pin(async move {
            let committed = inner.commit().await;
            watch.ended(committed.is_ok(), wrote);
            committed
        })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        let Watched {
            inner,
            watch,
            wrote,
            ..
        } = *self;
        Box::pin(async move {
            watch.ended(false, wrote);
            inner.rollback().await
        })
    }
}

/// What a read or a write is of, for its span: a query's reads are named
/// after the query, from its place, so this names the rest.
#[inline(never)]
pub(crate) fn store_name(op: crate::store::StoreOp<'_>) -> String {
    use crate::store::StoreOp;
    match op {
        StoreOp::Read(plan) => {
            let ty = &plan.select.record.ty;
            match plan.cardinality {
                jadpo_std::read::Cardinality::One | jadpo_std::read::Cardinality::Optional => {
                    format!("{ty}.get")
                }
                _ => ty.clone(),
            }
        }
        StoreOp::Write(plan) => {
            let entity = plan.returns.as_ref().map_or_else(
                || table_of(&plan.sql).unwrap_or_else(|| "record".to_string()),
                |returned| returned.record.ty.clone(),
            );
            format!("{entity}.{}", plan.op.word())
        }
        StoreOp::History(_) => "history".to_string(),
        StoreOp::Export(_) => "export".to_string(),
    }
}

/// The table a statement reads its rows from: the first `FROM "…"` outside
/// every parenthesis, so a subquery in its select list, such as a grant's,
/// isn't taken for it, and outside every quoted name or text.
fn main_table(sql: &str) -> Option<String> {
    let bytes = sql.as_bytes();
    let (mut depth, mut at) = (0usize, 0usize);
    let mut quote: Option<u8> = None;
    while let Some(&byte) = bytes.get(at) {
        match quote {
            Some(open) => {
                if byte == open {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b'F' if depth == 0 && sql.get(at..)?.starts_with("FROM \"") => {
                    let rest = sql.get(at + 6..)?;
                    return Some(rest.split('"').next()?.to_string());
                }
                _ => {}
            },
        }
        at += 1;
    }
    None
}

/// The table a `DELETE FROM "todos" …` names.
fn table_of(sql: &str) -> Option<String> {
    let rest = sql.split_once("FROM \"")?.1;
    Some(rest.split('"').next()?.to_string())
}

/// The label of `callable`'s place: `query list_todos`, `action add_todo`.
fn label(places: &Places, callable: Option<u32>) -> Option<&str> {
    callable.map(|callable| places.label(callable))
}

/// A label's name: `list_todos` from `query list_todos`.
fn bare(label: &str) -> &str {
    label.split_once(' ').map_or(label, |(_, name)| name)
}

/// The document a timeline is kept and read as (area 17, "Everything as
/// JSON"): each span with what it is, where, how long, how many rows and
/// how it ended, and under each read and write the statements it ran; the
/// statements no span holds; each transaction's end; the events emitted;
/// and the failure that ended it, with its place. What the invocation was,
/// a request or a test, its host adds.
#[inline(never)]
pub fn document(spans: &Spans, timeline: &Timeline, places: &Places) -> Json {
    document_of(spans.as_slice(), 0, spans.dropped(), timeline, 0, places)
}

/// [`document`] for a part of an invocation: the spans from `from` in the
/// list, numbered from it, and what it kept in order from `seen_from`, as
/// a delivery's attempt or a schedule's run that `jadpo watch` shows
/// (chunk E6).
#[inline(never)]
pub fn document_of(
    all: &[crate::spans::Span],
    from: usize,
    dropped: u32,
    timeline: &Timeline,
    seen_from: usize,
    places: &Places,
) -> Json {
    let spans = all.get(from..).unwrap_or_default();
    let offset = from as u32;
    let place = |frame: Option<Frame>| {
        frame
            .and_then(|frame| places.place(frame))
            .map_or(Json::Null, |place| {
                Json::from(format!("{}:{}", place.file, place.line))
            })
    };
    let statement = |sql: &str, params: &[String], rows: Option<u64>| json!({ "sql": sql, "params": params, "rows": rows });
    let mut kept: BTreeMap<u32, Vec<Json>> = BTreeMap::new();
    let mut outside = Vec::new();
    let mut transactions = Vec::new();
    let mut emitted = Vec::new();
    let mut events = Vec::new();
    let mut caches = Vec::new();
    let mut versions: BTreeMap<u32, Json> = BTreeMap::new();
    for seen in timeline.seen.get(seen_from..).unwrap_or_default() {
        match seen {
            Seen::Statement {
                span,
                sql,
                params,
                rows,
            } => {
                let one = statement(sql, params, *rows);
                match span {
                    Some(span) => kept.entry(*span).or_default().push(one),
                    None => outside.push(one),
                }
            }
            Seen::Ended { committed, wrote } => {
                transactions.push(json!({ "committed": committed, "wrote": wrote }));
            }
            Seen::Emitted { event, id } => {
                emitted.push(Json::from(bare(event)));
                events.push(json!({ "id": id, "event": bare(event) }));
            }
            Seen::Version {
                span,
                expected,
                found,
            } => {
                if let Some(span) = span {
                    versions.insert(*span, json!({ "expected": expected, "found": found }));
                }
            }
            Seen::Cache(cached) => {
                let age = match cached.how {
                    CacheHow::Served { age_ms } | CacheHow::Newer { age_ms } => Some(age_ms),
                    _ => None,
                };
                caches.push(json!({
                    "key": cached.key,
                    "store": cached.store,
                    "keepMs": cached.keep_ms,
                    "revision": cached.revision,
                    "how": cached.how.word(),
                    "ageMs": age,
                }));
            }
        }
    }
    // Each step's start is told from the first's, so a reader can draw
    // them along one line.
    let first = spans.iter().filter_map(|span| span.start_ms).min();
    let list: Vec<Json> = spans
        .iter()
        .enumerate()
        .map(|(at, span)| {
            let at = at as u32 + offset;
            let label = label(places, span.callable);
            let (kind, name) = match &span.kind {
                Kind::Action => ("action", label.map_or("action", bare).to_string()),
                Kind::Read => (
                    "read",
                    match label {
                        Some(label) if label.starts_with("query ") => bare(label).to_string(),
                        _ => timeline
                            .names
                            .get(&at)
                            .cloned()
                            .unwrap_or_else(|| "read".to_string()),
                    },
                ),
                Kind::Write => (
                    "write",
                    timeline
                        .names
                        .get(&at)
                        .cloned()
                        .unwrap_or_else(|| "write".to_string()),
                ),
                Kind::Call {
                    connection,
                    operation,
                } => ("call", format!("{connection}.{operation}")),
            };
            let (ended, code) = match &span.ended {
                Ended::Open => ("open", None),
                Ended::Value => ("value", None),
                Ended::Failed(code) => ("failed", Some(code.clone())),
                Ended::Fault(classification) => ("fault", Some(classification.to_string())),
            };
            // Where in its file the operation is written, so a reader with
            // the source names a read as the code calls it.
            let site = span
                .frame()
                .and_then(|frame| places.site(frame))
                .map(|(file, site)| json!({ "file": file, "start": site.start, "end": site.end }));
            let mut one = json!({
                "kind": kind,
                "name": name,
                "place": place(span.frame()),
                "site": site,
                "parent": span.parent.and_then(|parent| parent.checked_sub(offset)),
                "startMs": span.start_ms.zip(first).map(|(start, first)| start - first),
                "ms": span.ms(),
                "rows": span.rows,
                "ended": ended,
                "code": code,
                "statements": kept.remove(&at).unwrap_or_default(),
            });
            // Both versions of a write refused for a changed one.
            if let (Some(version), Some(object)) = (versions.remove(&at), one.as_object_mut()) {
                object.insert("version".to_string(), version);
            }
            one
        })
        .collect();
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "caller": timeline.caller,
        "signIn": timeline.sign_in,
        "strength": timeline.caller.as_ref().map(|_| {
            if timeline.multi_factor { "multi_factor" } else { "primary" }
        }),
        "spans": list,
        "spansDropped": dropped,
        "runtimeStatements": outside,
        "transactions": transactions,
        "emitted": emitted,
        "events": events,
        "caches": caches,
        "failure": timeline.raised.as_ref().map(|raised| json!({
            "name": raised.name,
            "code": raised.code,
            "place": place(raised.at),
            "concealed": raised.concealed,
        })),
        "pathId": timeline.path.as_ref().map(|id| id.path.clone()),
        "pathKey": timeline.path.as_ref().map(|id| id.key.clone()),
    })
}

/// Puts each span's values in `document`'s spans, numbered from `from` in
/// the invocation's list, as `jadpo watch` reads them (chunk E6): its
/// `input`, each argument as code writes it, and its `output`.
pub fn with_values(document: &mut Json, timeline: &Timeline, from: usize) {
    let Some(spans) = document.get_mut("spans").and_then(Json::as_array_mut) else {
        return;
    };
    for (at, span) in spans.iter_mut().enumerate() {
        let Some(shown) = timeline.values.get(&((at + from) as u32)) else {
            continue;
        };
        if let Some(span) = span.as_object_mut() {
            span.insert("input".to_string(), json!(shown.input));
            span.insert("output".to_string(), json!(shown.output));
        }
    }
}

/// What one attempt at a delivery did, its spans from `from` on as
/// [`document`] gives them (area 17, "The request timeline in `jadpo
/// dev`"; chunk E2): the subscriber's action, its queries and writes with
/// their statements, and its calls, each parent counted from `from`, so a
/// request's timeline can list it under the subscriber's `then` line.
#[inline(never)]
pub fn attempt_spans(spans: &Spans, timeline: &Timeline, places: &Places, from: usize) -> Json {
    let whole = document(spans, timeline, places);
    let list: Vec<Json> = whole
        .get("spans")
        .and_then(Json::as_array)
        .map(|list| list.get(from..).unwrap_or(&[]).to_vec())
        .unwrap_or_default()
        .into_iter()
        .map(|mut span| {
            if let Some(object) = span.as_object_mut() {
                let parent = object
                    .get("parent")
                    .and_then(Json::as_u64)
                    .and_then(|parent| parent.checked_sub(from as u64));
                object.insert("parent".to_string(), json!(parent));
            }
            span
        })
        .collect();
    Json::Array(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ctx, Env, MemoryHost};

    /// Only a commit that wrote, and since then, changed what a record was.
    #[test]
    fn a_commit_that_wrote_is_told_from_one_that_read() {
        let watch = Watch::lean(&MemoryHost::new());
        watch.ended(true, true);
        let since = watch.seen_len();
        watch.ended(true, false);
        watch.ended(false, true);
        assert!(!watch.committed_since(since));
        watch.ended(true, true);
        assert!(watch.committed_since(since));
    }

    /// The timeline keeps how its caller signed in, for a role's
    /// `requires:` (area 9, "Roles that need a way in"; chunk E3).
    #[test]
    fn a_timeline_keeps_how_its_caller_signed_in() {
        let places = Places::new();
        let host = MemoryHost::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.keep_timeline();
        ctx.set_caller(Some(crate::Caller {
            value: jadpo_value::Value::Unit,
            key: "user 0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1da7".to_string(),
            session: None,
            sign_in: Some("google".to_string()),
            multi_factor: true,
            scopes: None,
        }));
        let timeline = ctx.timeline().expect("kept");
        let kept = document(ctx.spans(), &timeline, &places);
        assert_eq!(kept["caller"], "user 0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1da7");
        assert_eq!(kept["signIn"], "google");
        assert_eq!(kept["strength"], "multi_factor");
        // A session that recorded no way in, with one factor.
        ctx.set_caller(Some(crate::Caller {
            value: jadpo_value::Value::Unit,
            key: "user 0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1da7".to_string(),
            session: None,
            sign_in: None,
            multi_factor: false,
            scopes: None,
        }));
        let timeline = ctx.timeline().expect("kept");
        let kept = document(ctx.spans(), &timeline, &places);
        assert_eq!(kept["signIn"], Json::Null);
        assert_eq!(kept["strength"], "primary");
    }
}
