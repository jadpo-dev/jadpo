//! Reads (area 6; docs/compiler-runtime.md §2.5: `Ctx` `read` with a plan
//! and parameters), run the same way for both executors from the plans
//! `jadpo-plan` decides ([`jadpo_std::read`]).
//!
//! A read runs inside the action's transaction, begun at the first store
//! operation, so it is current (area 6, "Where a read comes from"); its
//! includes are one statement each, whatever the number of records; and a
//! page continues after an opaque cursor that names the query that made
//! it. A driver's refusal becomes what the runtime raises: `unavailable`,
//! a rerun of the action after a concurrent change, or a fault.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use jadpo_std::policy::CallerPart;
use jadpo_std::read::{
    Cardinality, Check, Column, Decided, Field, FieldRules, IncludeShape, Laying, Operand,
    ReadPlan, Recheck, Record, RowVersions, Select, Size, Source,
};
use jadpo_value::Value;

use crate::{
    Ctx, Failure, Fault, FaultKind, JSON_KEPT_DEPTH, JSON_KEPT_LIMIT, Reading, Row, SqlType,
    SqlValue, StoreError, Transaction,
};

/// What a read found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Value(Value),
    /// A read for exactly one record found none: [`crate::store`] raises
    /// the read's not-found failure, which its plan names. With `true`,
    /// the record is there and policy hid it from the caller, which the
    /// failure's log says (area 4, "Concealing records").
    Missing(bool),
}

/// The failure policy refusing a caller raises (area 9, "When policy says
/// no"): 403 `not_permitted`, never listed in `fails`.
pub fn not_permitted() -> Failure {
    let mut failure = Failure::new("runtime not_permitted", "NotPermitted", "not_permitted");
    failure.kind = Some("not_permitted".to_string());
    failure.status = Some(403);
    failure.message = Some("Not permitted.".to_string());
    failure
}

/// The caller's parts a statement's policy reads, in [`CallerPart`]'s
/// order.
pub(crate) fn callers(ctx: &Ctx<'_>) -> [SqlValue; 8] {
    [
        ctx.caller_param(CallerPart::User),
        ctx.caller_param(CallerPart::Service),
        ctx.caller_param(CallerPart::Signed),
        ctx.caller_param(CallerPart::System),
        ctx.caller_param(CallerPart::SystemTenant),
        ctx.caller_param(CallerPart::SignInMethod),
        ctx.caller_param(CallerPart::MultiFactor),
        ctx.caller_param(CallerPart::Scopes),
    ]
}

/// The value of caller part `part` among `callers`.
pub(crate) fn caller_of(callers: &[SqlValue; 8], part: CallerPart) -> SqlValue {
    match part {
        CallerPart::User => callers[0].clone(),
        CallerPart::Service => callers[1].clone(),
        CallerPart::Signed => callers[2].clone(),
        CallerPart::System => callers[3].clone(),
        CallerPart::SystemTenant => callers[4].clone(),
        CallerPart::SignInMethod => callers[5].clone(),
        CallerPart::MultiFactor => callers[6].clone(),
        CallerPart::Scopes => callers[7].clone(),
    }
}

/// What stops a read or a write before it gives a value.
#[derive(Debug)]
pub(crate) enum Interrupt {
    Failed(Box<Failure>),
    Fault(Box<Fault>),
}

/// What a page holds: its records, and the cursor for the next.
pub const PAGE: &str = "Page";

/// Runs `plan` with `args`, called from site `site` of the frame on top of
/// `ctx`.
pub(crate) async fn read(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
) -> Result<Found, Interrupt> {
    read_as(ctx, plan, json, args, site, PageCursor::Next).await
}

/// Whether [`read`] runs one statement for `plan`, whatever it finds, and
/// asks nothing of its transaction after: every field that could make it
/// read again is named, so one added to a plan is decided here too.
pub(crate) fn one_statement(plan: &ReadPlan) -> bool {
    let ReadPlan {
        settings,
        select,
        recheck,
        decided,
        redis,
        engine,
        writes,
        // Each is its one statement's: how many rows it asks for, and what
        // they become.
        store: _,
        cardinality: _,
        page: _,
        missing: _,
        layer: _,
        every: _,
        // Asked before the statement, not after.
        gate: _,
    } = plan;
    settings.is_empty()
        && select.includes.is_empty()
        && recheck.is_none()
        && decided.is_none()
        && redis.is_none()
        && engine.is_none()
        && !writes
}

/// The cursor a page gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageCursor {
    /// The next page's, when more follow: what a program reads.
    Next,
    /// Its last item's own, whether or not more follow: where a run whose
    /// items are each a batch of their own is once an item is done, and
    /// what that item's calls are keyed by (chunk 7.4b).
    Last,
}

/// [`read`], its page giving the cursor `gives` says.
pub(crate) async fn read_as(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
    gives: PageCursor,
) -> Result<Found, Interrupt> {
    // A search whose words an engine keeps (area 16; chunk C4).
    if let Some(engine) = &plan.engine {
        return engine_read(ctx, plan, engine, json, args, site, gives).await;
    }
    let now = ctx.now();
    let loaded = RefCell::new(Vec::new());
    let started = ctx.started();
    let mut env = Env {
        args,
        json,
        ring: started.field_ring(),
        now,
        size: 0,
        cursor: Vec::new(),
        keys: None,
        kept: None,
        callers: callers(ctx),
        unpoliced: ctx.unpoliced(),
        fetch: Cell::new(0),
        loaded: Some(&loaded),
        accessed: Rc::default(),
    };
    if let Some(page) = &plan.page {
        env.size = match &page.size {
            Size::Fixed(n) => i64::try_from(*n).unwrap_or(i64::MAX),
            Size::From(source) => match value_at(source, args) {
                Some(Value::Int(n)) => n,
                _ => return Err(defect(ctx, "a page size that isn't a whole number", site)),
            },
        };
        match value_at(&page.after, args) {
            Some(Value::None) | None => {}
            Some(Value::Text(text)) => match cursor::decode(&text, page.tag, &page.cursor) {
                Some(values) => env.cursor = values,
                None => return Err(Interrupt::Failed(ctx.fail(invalid_cursor(), site))),
            },
            Some(_) => return Err(defect(ctx, "a page cursor that isn't text", site)),
        }
    }
    let result = {
        // A statement that changes what it reads (chunk F3) runs in the
        // action's transaction as a write.
        let last = ctx
            .boundary()
            .is_some_and(crate::boundary::Boundary::one_read);
        let transaction = if plan.writes {
            ctx.transaction(&plan.store).await
        } else {
            ctx.read_transaction(&plan.store).await
        };
        let transaction = match transaction {
            Ok(transaction) => transaction,
            Err(error) => return Err(refused(ctx, error, site)),
        };
        if last {
            transaction.last();
        }
        run_read(transaction, plan, &env).await
    };
    crate::logging::read(ctx, env.accessed.take());
    // The rows it loaded, whose versions an outside call reads before it
    // closes the snapshot they were read in (chunk 7.4).
    for (versions, ids) in loaded.take() {
        ctx.loaded(&plan.store, &versions, ids);
    }
    let (rows, values, hidden) = match result {
        Ok(found) => found,
        Err(Problem::Store(error)) => return Err(refused(ctx, error, site)),
        Err(Problem::Defect(what)) => return Err(defect(ctx, &what, site)),
        Err(Problem::Refused) => {
            return Err(Interrupt::Failed(ctx.fail(not_permitted(), site)));
        }
    };
    Ok(match plan.cardinality {
        Cardinality::One => match values.into_iter().next() {
            Some(value) => Found::Value(value),
            // Whether policy hid it: the statement selected the grant of
            // every record it found.
            None => Found::Missing(hidden),
        },
        Cardinality::Optional => Found::Value(values.into_iter().next().unwrap_or(Value::None)),
        // `limit: every` asked for one more than the most: finding it is
        // more records than it reads (area 6, "Every record that matches").
        Cardinality::List if plan.every.is_some_and(|most| too_many(values.len(), most)) => {
            return Err(too_many_records(ctx, plan, site));
        }
        // A map layer's features, as one collection (chunk 5.5u8).
        Cardinality::List if plan.layer => Found::Value(Value::record(
            jadpo_std::standard::geo::FEATURE_COLLECTION,
            vec![(
                Rc::from(jadpo_std::standard::geo::FEATURE_COLLECTION_FIELDS[0]),
                Value::list(values),
            )],
        )),
        Cardinality::List => Found::Value(Value::list(values)),
        Cardinality::Page => {
            let size = usize::try_from(env.size).unwrap_or(0);
            let more = values.len() > size;
            let items: Vec<Value> = values.into_iter().take(size).collect();
            let given = more || gives == PageCursor::Last;
            let next = match (
                &plan.page,
                given,
                size.checked_sub(1).and_then(|last| rows.get(last)),
            ) {
                (Some(page), true, Some(last)) => {
                    let parts: Vec<SqlValue> = page
                        .cursor
                        .iter()
                        .map(|(at, _)| {
                            widen(
                                last.get(*at as usize)
                                    .cloned()
                                    .unwrap_or(SqlValue::Null(SqlType::Text)),
                            )
                        })
                        .collect();
                    match cursor::encode(page.tag, &parts) {
                        Some(text) => Value::text(&text),
                        None => return Err(defect(ctx, "a page cursor it couldn't write", site)),
                    }
                }
                _ => Value::None,
            };
            Found::Value(Value::record(
                PAGE,
                vec![
                    (Rc::from("items"), Value::list(items)),
                    (Rc::from("next"), next),
                ],
            ))
        }
    })
}

/// Whether a list of `found` records is more than `most`, the most
/// `limit: every` reads.
pub(crate) fn too_many(found: usize, most: u64) -> bool {
    u64::try_from(found).map_or(true, |found| found > most)
}

/// The fault a list with `limit: every` raises when more records match
/// than it reads: never a list cut short.
pub(crate) fn too_many_records(ctx: &mut Ctx<'_>, plan: &ReadPlan, site: u32) -> Interrupt {
    let most = plan.every.unwrap_or(jadpo_std::read::EVERY_MOST);
    Interrupt::Fault(ctx.fault(FaultKind::TooManyRecords { most }, site))
}

/// A search of records whose words an engine keeps (area 16, "An engine
/// instead of PostgreSQL"; chunk C4): the engine is asked for ids, best
/// first, from where the page's cursor says; the plan's statement reads
/// those records by `id`, under its policy and lifecycle; and the engine is
/// asked for more while what policy let through leaves the page short and
/// the engine has more, up to [`jadpo_std::search::MOST_HITS`]. A page's
/// cursor is how many of the engine's best it has passed over, so a record
/// the caller can't read never moves one they can.
async fn engine_read(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    engine: &jadpo_std::search::EngineRead,
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
    gives: PageCursor,
) -> Result<Found, Interrupt> {
    use jadpo_std::search::{ASK_AT_LEAST, MOST_HITS};
    let size_of = |ctx: &mut Ctx<'_>, size: &Size| match size {
        Size::Fixed(n) => Ok(i64::try_from(*n).unwrap_or(i64::MAX)),
        Size::From(source) => match value_at(source, args) {
            Some(Value::Int(n)) => Ok(n),
            _ => Err(defect(ctx, "a page size that isn't a whole number", site)),
        },
    };
    let (want, mut offset) = match (&plan.page, plan.cardinality) {
        (Some(page), _) => {
            let want = size_of(ctx, &page.size)?;
            let offset = match value_at(&page.after, args) {
                Some(Value::None) | None => 0,
                Some(Value::Text(text)) => {
                    match cursor::decode(&text, page.tag, &[(0, SqlType::Int8)]) {
                        Some(values) => match values.first() {
                            Some(SqlValue::Int8(n)) if *n >= 0 => *n,
                            _ => {
                                return Err(Interrupt::Failed(ctx.fail(invalid_cursor(), site)));
                            }
                        },
                        None => return Err(Interrupt::Failed(ctx.fail(invalid_cursor(), site))),
                    }
                }
                Some(_) => return Err(defect(ctx, "a page cursor that isn't text", site)),
            };
            (want, offset)
        }
        (None, Cardinality::List) => match &engine.limit {
            Some(size) => (size_of(ctx, size)?, 0),
            None => (MOST_HITS, 0),
        },
        (None, _) => (1, 0),
    };
    // A page asks for one more, to know whether another follows.
    let wanted = if plan.page.is_some() { want + 1 } else { want };
    let now = ctx.now();
    let started = ctx.started();
    // Each record found, with its place among the engine's answers.
    let mut found: Vec<(i64, Value)> = Vec::new();
    while i64::try_from(found.len()).unwrap_or(i64::MAX) < wanted && offset < MOST_HITS {
        let need = wanted - i64::try_from(found.len()).unwrap_or(0);
        let ask = need.max(ASK_AT_LEAST).min(MOST_HITS - offset);
        let ids = match crate::search::ask(ctx, engine, args, (ask, offset), site).await {
            Ok(ids) => ids,
            Err(crate::search::Unasked::Failed(failure)) => {
                return Err(Interrupt::Failed(ctx.fail(*failure, site)));
            }
            Err(crate::search::Unasked::Fault(kind)) => {
                return Err(Interrupt::Fault(ctx.fault(kind, site)));
            }
        };
        let asked = ids.len();
        if asked == 0 {
            break;
        }
        let loaded = RefCell::new(Vec::new());
        let env = Env {
            args,
            json,
            ring: started.field_ring(),
            now,
            size: 0,
            cursor: Vec::new(),
            keys: None,
            kept: Some(SqlValue::Array(
                SqlType::Uuid,
                ids.iter().map(|id| SqlValue::Uuid(*id)).collect(),
            )),
            callers: callers(ctx),
            unpoliced: ctx.unpoliced(),
            fetch: Cell::new(0),
            loaded: Some(&loaded),
            accessed: Rc::default(),
        };
        let result = {
            let transaction = match ctx.read_transaction(&plan.store).await {
                Ok(transaction) => transaction,
                Err(error) => return Err(refused(ctx, error, site)),
            };
            run_read(transaction, plan, &env).await
        };
        crate::logging::read(ctx, env.accessed.take());
        for (versions, loaded_ids) in loaded.take() {
            ctx.loaded(&plan.store, &versions, loaded_ids);
        }
        let (rows, values, _) = match result {
            Ok(read) => read,
            Err(Problem::Store(error)) => return Err(refused(ctx, error, site)),
            Err(Problem::Defect(what)) => return Err(defect(ctx, &what, site)),
            Err(Problem::Refused) => {
                return Err(Interrupt::Failed(ctx.fail(not_permitted(), site)));
            }
        };
        let mut placed: Vec<(i64, Value)> = rows
            .iter()
            .zip(values)
            .filter_map(|(row, value)| {
                let SqlValue::Uuid(id) = row.get(engine.id_column as usize)? else {
                    return None;
                };
                let at = ids.iter().position(|found| found == id)?;
                Some((offset + i64::try_from(at).ok()?, value))
            })
            .collect();
        placed.sort_by_key(|(at, _)| *at);
        found.extend(placed);
        offset += i64::try_from(asked).unwrap_or(0);
        if i64::try_from(asked).unwrap_or(0) < ask {
            break;
        }
    }
    let size = usize::try_from(want).unwrap_or(0);
    Ok(match plan.cardinality {
        Cardinality::Page => {
            let more = found.len() > size;
            found.truncate(size);
            let next = match (&plan.page, more || gives == PageCursor::Last, found.last()) {
                (Some(page), true, Some((at, _))) => {
                    match cursor::encode(page.tag, &[SqlValue::Int8(at + 1)]) {
                        Some(text) => Value::text(&text),
                        None => return Err(defect(ctx, "a page cursor it couldn't write", site)),
                    }
                }
                _ => Value::None,
            };
            Found::Value(Value::record(
                PAGE,
                vec![
                    (
                        Rc::from("items"),
                        Value::list(found.into_iter().map(|(_, value)| value).collect()),
                    ),
                    (Rc::from("next"), next),
                ],
            ))
        }
        Cardinality::List => {
            found.truncate(size);
            Found::Value(Value::list(
                found.into_iter().map(|(_, value)| value).collect(),
            ))
        }
        Cardinality::One => match found.into_iter().next() {
            Some((_, value)) => Found::Value(value),
            None => Found::Missing(false),
        },
        Cardinality::Optional => Found::Value(
            found
                .into_iter()
                .next()
                .map_or(Value::None, |(_, value)| value),
        ),
    })
}

/// A read that isn't part of the running action's transaction: one
/// read-only transaction of its own on `plan`'s store, as a person's export
/// reads every store they hold records in (area 15, "Export").
pub(crate) async fn read_detached(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
) -> Result<Found, Interrupt> {
    let now = ctx.now();
    let loaded = RefCell::new(Vec::new());
    let started = ctx.started();
    let env = Env {
        args,
        json,
        ring: started.field_ring(),
        now,
        size: 0,
        cursor: Vec::new(),
        keys: None,
        kept: None,
        callers: callers(ctx),
        unpoliced: ctx.unpoliced(),
        fetch: Cell::new(0),
        loaded: Some(&loaded),
        accessed: Rc::default(),
    };
    let host = ctx.host();
    let Some(database) = host.database(&plan.store) else {
        return Err(refused(ctx, StoreError::Unavailable, site));
    };
    let mut transaction = match database
        .begin_read_only(crate::Isolation::RepeatableRead)
        .await
    {
        Ok(transaction) => transaction,
        Err(error) => return Err(refused(ctx, error, site)),
    };
    let result = run_read(&mut *transaction, plan, &env).await;
    let _ = transaction.rollback().await;
    crate::logging::read(ctx, env.accessed.take());
    let (_, values, hidden) = match result {
        Ok(found) => found,
        Err(Problem::Store(error)) => return Err(refused(ctx, error, site)),
        Err(Problem::Defect(what)) => return Err(defect(ctx, &what, site)),
        Err(Problem::Refused) => {
            return Err(Interrupt::Failed(ctx.fail(not_permitted(), site)));
        }
    };
    Ok(match plan.cardinality {
        Cardinality::One => match values.into_iter().next() {
            Some(value) => Found::Value(value),
            None => Found::Missing(hidden),
        },
        Cardinality::Optional => Found::Value(values.into_iter().next().unwrap_or(Value::None)),
        _ => Found::Value(Value::list(values)),
    })
}

/// How many records the page-giving read `plan` finds given `args`, past
/// any page's limit and from its start (chunk 6.4b3): its statement, as
/// its first page runs it, counted, its limit given as `NULL`, which
/// PostgreSQL takes as none. What a batch's run estimates its total from.
/// `None` for a read whose rows Jadpo holds to its conditions again after
/// the statement (area 20), which the statement alone doesn't count.
pub(crate) async fn count(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    json: JsonCodecs<'_>,
    args: &[Value],
) -> Result<Option<i64>, StoreError> {
    if plan.recheck.is_some() || plan.page.is_none() {
        return Ok(None);
    }
    let env = Env {
        args,
        json,
        ring: None,
        now: ctx.now(),
        size: 0,
        cursor: Vec::new(),
        keys: None,
        kept: None,
        callers: callers(ctx),
        unpoliced: ctx.unpoliced(),
        fetch: Cell::new(0),
        loaded: None,
        accessed: Rc::default(),
    };
    let select = &plan.select;
    let mut params = Vec::with_capacity(select.params.len());
    for param in &select.params {
        params.push(match &param.source {
            Source::SizePlusOne | Source::Fetch => SqlValue::Null(SqlType::Int8),
            _ => match bind(param, &env) {
                Ok(value) => value,
                Err(Problem::Store(error)) => return Err(error),
                Err(Problem::Defect(what)) => return Err(StoreError::Fault(what)),
                Err(Problem::Refused) => return Ok(None),
            },
        });
    }
    let sql = match (&select.unpoliced, env.unpoliced) {
        (Some(unpoliced), true) => unpoliced,
        _ => &select.sql,
    };
    let counted = format!("SELECT count(*) FROM ({sql}) AS \"jadpo_counted\"");
    let transaction = ctx.transaction(&plan.store).await?;
    // Behind a savepoint: a count the store refuses leaves the run
    // without an estimate, never stopped by one.
    transaction.savepoint().await?;
    match transaction.query(&counted, &params).await {
        Ok(rows) => {
            transaction.release_savepoint().await?;
            Ok(match rows.first().and_then(|row| row.first()) {
                Some(SqlValue::Int8(n)) => Some(*n),
                _ => None,
            })
        }
        Err(error @ (StoreError::ConcurrentChange | StoreError::Unavailable)) => Err(error),
        Err(_) => {
            transaction.rollback_to_savepoint().await?;
            Ok(None)
        }
    }
}

/// The identity key of [`invalid_cursor`]'s failure, which the HTTP
/// component looks for without making one (chunk 8.1k).
pub(crate) const INVALID_CURSOR: &str = "runtime invalid_input";

/// What the runtime raises when a page's cursor was made by another query,
/// or isn't a cursor at all (area 6: "rejected as invalid input"; area 7:
/// 422 `invalid_input`).
pub fn invalid_cursor() -> Failure {
    let mut failure = Failure::new(INVALID_CURSOR, "InvalidInput", "invalid_input");
    failure.kind = Some("invalid_value".to_string());
    failure.status = Some(422);
    failure.internal.push((
        "reason".to_string(),
        Value::text("the page cursor wasn't made by this query"),
    ));
    failure
}

/// A store's refusal as what the runtime raises.
pub(crate) fn refused(ctx: &mut Ctx<'_>, error: StoreError, site: u32) -> Interrupt {
    match error {
        StoreError::Unavailable => Interrupt::Failed(ctx.fail(crate::unavailable(), site)),
        StoreError::ConcurrentChange => {
            // The boundary runs the whole action again; what this run
            // gives is thrown away.
            ctx.concurrent_change();
            Interrupt::Fault(ctx.fault(FaultKind::Defect("a concurrent change".into()), site))
        }
        // A rule nothing maps: the write's plan maps every rule the
        // checker knows it can break.
        StoreError::Conflict { constraint } => Interrupt::Fault(ctx.fault(
            FaultKind::Store(format!(
                "the store refused a write that broke `{constraint}`, which nothing maps"
            )),
            site,
        )),
        StoreError::Statement(what) => Interrupt::Fault(ctx.fault(
            FaultKind::Defect(format!(
                "a statement Jadpo wrote that the store refused ({what})"
            )),
            site,
        )),
        StoreError::Fault(what) => Interrupt::Fault(ctx.fault(FaultKind::Store(what), site)),
    }
}

pub(crate) fn defect(ctx: &mut Ctx<'_>, what: &str, site: u32) -> Interrupt {
    Interrupt::Fault(ctx.fault(FaultKind::Defect(what.to_string()), site))
}

// --- running statements --------------------------------------------------------

/// Where a read's parameters come from while it runs.
struct Env<'a> {
    args: &'a [Value],
    /// The codecs a JSON-held column is read with.
    json: JsonCodecs<'a>,
    /// The key a sealed column is opened with (area 15; chunk P9).
    ring: Option<&'a jadpo_value::crypto::KeyRing>,
    now: i64,
    size: i64,
    /// The values of the cursor a page continues after.
    cursor: Vec<SqlValue>,
    /// An include's keys.
    keys: Option<SqlValue>,
    /// The ids of the records an aggregate's `geo.` conditions kept
    /// ([`Source::Kept`], chunk Q4).
    kept: Option<SqlValue>,
    /// The caller's parts its policy reads.
    callers: [SqlValue; 8],
    /// Whether it runs its statements without their policy.
    unpoliced: bool,
    /// How many rows a rechecked read's statement asks for this time
    /// ([`Source::Fetch`]).
    fetch: Cell<i64>,
    /// The ids of the rows each statement naming its rows loaded, with
    /// how their versions are read (chunk 7.4).
    loaded: Option<&'a RefCell<Vec<Loaded>>>,
    /// What it has read of sensitive fields, for its access records.
    accessed: Rc<RefCell<Vec<crate::logging::Accessed>>>,
}

impl<'a> Env<'a> {
    /// This read's values for a statement of its own: an include's, with
    /// its keys, or an aggregate's totals, with the ids the code kept. It
    /// starts from no cursor and fetches as its own statement asks.
    fn with(&self, keys: Option<SqlValue>, kept: Option<SqlValue>) -> Env<'a> {
        Env {
            args: self.args,
            json: self.json,
            ring: self.ring,
            now: self.now,
            size: self.size,
            cursor: Vec::new(),
            keys,
            kept,
            callers: self.callers.clone(),
            unpoliced: self.unpoliced,
            fetch: Cell::new(0),
            loaded: self.loaded,
            accessed: self.accessed.clone(),
        }
    }
}

/// The ids of rows one statement loaded, with how their versions are read
/// (chunk 7.4).
type Loaded = (RowVersions, Vec<SqlValue>);

enum Problem {
    Store(StoreError),
    Defect(String),
    /// A required reference's record that policy hides from the caller.
    Refused,
}

/// Which of `params`, from 0, hold an enum's variant: a variant the plan
/// wrote, one laid out by the name its column stores, or an argument that
/// is one, or a list of them.
pub(crate) fn variants(params: &[jadpo_std::read::Param], args: &[Value]) -> Vec<u32> {
    params
        .iter()
        .enumerate()
        .filter(|(_, param)| match &param.source {
            Source::StoredVariant(_)
            | Source::Laid {
                laying: Laying::Variant(_),
                ..
            } => true,
            source @ Source::Arg { .. } => {
                value_at(source, args).is_some_and(|value| is_variant(&value))
            }
            _ => false,
        })
        .map(|(at, _)| at as u32)
        .collect()
}

/// Whether `value` is a variant of an enum without data, or a list or a
/// set of them.
pub(crate) fn is_variant(value: &Value) -> bool {
    match value {
        Value::Variant(variant) => variant.fields.is_empty(),
        Value::List(items) | Value::Set(items) => !items.is_empty() && items.iter().all(is_variant),
        _ => false,
    }
}

/// One parameter's value.
fn bind(param: &jadpo_std::read::Param, env: &Env<'_>) -> Result<SqlValue, Problem> {
    Ok(match &param.source {
        Source::Arg { .. } => {
            let value = value_at(&param.source, env.args)
                .ok_or_else(|| Problem::Defect("a parameter the read wasn't given".into()))?;
            to_sql(&value, param.ty).map_err(Problem::Defect)?
        }
        Source::Now => SqlValue::Timestamp(env.now.saturating_mul(1000)),
        Source::Keys => env
            .keys
            .clone()
            .ok_or_else(|| Problem::Defect("an include without keys".into()))?,
        Source::Cursor(i) => env
            .cursor
            .get(*i as usize)
            .cloned()
            .unwrap_or(SqlValue::Null(param.ty)),
        Source::SizePlusOne => SqlValue::Int8(env.size.saturating_add(1)),
        Source::Caller(part) => caller_of(&env.callers, *part),
        // A literal or an enum value, as the storage codec bound it when
        // the plan was made (chunk 5.5w3b).
        Source::Stored(value) | Source::StoredVariant(value) => value.clone(),
        Source::Fetch => SqlValue::Int8(env.fetch.get()),
        Source::Kept => env
            .kept
            .clone()
            .ok_or_else(|| Problem::Defect("totals without the records they count".into()))?,
        // The ids an engine found, best first (area 16; chunk C4).
        Source::SearchIds => env
            .kept
            .clone()
            .ok_or_else(|| Problem::Defect("a search without the ids its engine found".into()))?,
        // A side of a box filter's envelopes (area 20, chunk 5.5u5).
        Source::Envelope { index, path, part } => {
            let bounds = value_at(
                &Source::Arg {
                    index: *index,
                    path: path.clone(),
                },
                env.args,
            );
            let side = |name: &str| match &bounds {
                Some(Value::Record(record)) => match record.get(name) {
                    Some(Value::Decimal(value)) => Some(jadpo_std::Num {
                        mantissa: value.mantissa,
                        scale: value.scale,
                    }),
                    _ => None,
                },
                _ => None,
            };
            let (Some(west), Some(east)) = (side("west"), side("east")) else {
                return Err(Problem::Defect("a box without its sides".into()));
            };
            SqlValue::Numeric(part.of(&west, &east).to_string())
        }
        // The double a distance is compared with (chunk 5.8c).
        Source::DistanceBound {
            index,
            path,
            strict,
        } => {
            let bound = value_at(
                &Source::Arg {
                    index: *index,
                    path: path.clone(),
                },
                env.args,
            );
            let written = match &bound {
                Some(Value::Decimal(decimal)) => decimal.to_string(),
                Some(Value::Int(n)) => n.to_string(),
                _ => {
                    return Err(Problem::Defect(
                        "a distance bound that isn't a number".into(),
                    ));
                }
            };
            let found = jadpo_std::standard::ai::distance_bound(&written, *strict)
                .ok_or_else(|| Problem::Defect("a distance bound that isn't a number".into()))?;
            SqlValue::Float8(found.to_bits())
        }
        // What a search looks for, its `or` a word (area 16, chunk B12).
        Source::SearchPhrase { index, path } => {
            let typed = value_at(
                &Source::Arg {
                    index: *index,
                    path: path.clone(),
                },
                env.args,
            );
            match &typed {
                Some(Value::Text(text)) => SqlValue::Text(jadpo_std::search::phrase(text)),
                _ => {
                    return Err(Problem::Defect("a search phrase that isn't text".into()));
                }
            }
        }
        // What a search inside text looks for, as a pattern; absent on a
        // `where_present:` line that doesn't apply (chunk 10.3).
        Source::Substring { index, path } => {
            let typed = value_at(
                &Source::Arg {
                    index: *index,
                    path: path.clone(),
                },
                env.args,
            );
            match &typed {
                Some(Value::Text(text)) => SqlValue::Text(jadpo_std::search::substring(text)),
                Some(Value::None) | None => SqlValue::Null(SqlType::Text),
                _ => {
                    return Err(Problem::Defect("a search's text that isn't text".into()));
                }
            }
        }
        // Only ever laid out, below.
        Source::Constant(_) => {
            return Err(Problem::Defect(
                "a constant sent without being laid out".into(),
            ));
        }
        // A value laid out as the field it is compared with keeps it
        // (chunk Q1): each item of a list for an array.
        Source::Laid { of, laying } => {
            let value = match of.as_ref() {
                Source::Constant(constant) => Value::constant(constant),
                Source::Now => Value::Instant(env.now),
                source => value_at(source, env.args)
                    .ok_or_else(|| Problem::Defect("a parameter the read wasn't given".into()))?,
            };
            match param.ty {
                SqlType::Array(inner) => {
                    let items: Vec<Value> = match &value {
                        Value::List(items) | Value::Set(items) => items.to_vec(),
                        _ => return Err(Problem::Defect("a list that isn't one".into())),
                    };
                    let laid = items
                        .iter()
                        .map(|item| lay(item, laying, *inner, env))
                        .collect::<Result<Vec<SqlValue>, Problem>>()?;
                    SqlValue::Array(*inner, laid)
                }
                ty => lay(&value, laying, ty, env)?,
            }
        }
    })
}

/// `value` laid out as `laying` says, sent as `ty` (chunk Q1): one of its
/// columns, as a write keeps it ([`jadpo_value::standard::to_parts`]), its
/// JSON, written by the codec a write keeps it with, or whether it is
/// there. `none` is `NULL`.
fn lay(value: &Value, laying: &Laying, ty: SqlType, env: &Env<'_>) -> Result<SqlValue, Problem> {
    if matches!(value, Value::None) {
        return Ok(SqlValue::Null(ty));
    }
    Ok(match laying {
        Laying::Part(at) => {
            let part = jadpo_value::standard::to_parts(value)
                .and_then(|parts| parts.get(*at as usize).cloned())
                .ok_or_else(|| {
                    Problem::Defect("a value without the part it is compared by".into())
                })?;
            to_sql(&part, ty).map_err(Problem::Defect)?
        }
        Laying::Json(codec) => env.json.write(*codec, value).map_err(Problem::Defect)?,
        Laying::Given => SqlValue::Bool(true),
        Laying::Variant(stored) => born_variant(value, stored, ty).map_err(Problem::Defect)?,
    })
}

/// The main statement's rows, the values they become, and whether it found
/// a record the caller may not read, which is left out before anything
/// else reads it.
/// Keeps an access record for each row of `select`, a read of a sensitive
/// field (area 15, "Access records").
fn note_sensitive(select: &Select, rows: &[Row], env: &Env<'_>) {
    let Some(sensitive) = &select.sensitive else {
        return;
    };
    let mut accessed = env.accessed.borrow_mut();
    for row in rows {
        accessed.push(crate::logging::Accessed {
            entity: sensitive.entity.clone(),
            fields: sensitive.fields.clone(),
            record_id: crate::logging::id_of(row, sensitive.id),
            person_id: match sensitive.person {
                Some(at) => crate::logging::id_of(row, at),
                None => serde_json::Value::Null,
            },
        });
    }
}

async fn run_read(
    transaction: &mut dyn Transaction,
    plan: &ReadPlan,
    env: &Env<'_>,
) -> Result<(Vec<Row>, Vec<Value>, bool), Problem> {
    // A `nearest` query's search settings, for the rest of the
    // transaction (area 21, chunk 5.5v1b).
    for setting in &plan.settings {
        transaction.batch(setting).await.map_err(Problem::Store)?;
    }
    // An aggregate with `geo.` conditions: its records decided first, and
    // its totals of those kept (chunk Q4).
    let counted;
    let env = match &plan.decided {
        Some(decided) => {
            let kept = self::decided(&mut *transaction, decided, env).await?;
            counted = env.with(None, Some(kept));
            &counted
        }
        None => env,
    };
    let mut rows = match &plan.recheck {
        Some(recheck) => rechecked(transaction, plan, recheck, env).await?,
        None => run(transaction, &plan.select, env).await?,
    };
    let mut hidden = false;
    if let Some(at) = plan.select.permitted
        && !env.unpoliced
    {
        let found = rows.len();
        rows.retain(|row| matches!(row.get(at as usize), Some(SqlValue::Bool(true))));
        hidden = rows.len() < found;
    }
    let values = records(transaction, &plan.select, &rows, env).await?;
    Ok((rows, values, hidden))
}

/// The rows of a read whose conditions search an index (chunk 6.3b; area
/// 20, "Queries", chunk 5.5u5): those its statement finds that pass each
/// check as Jadpo's own code works it out, sorted by the code's result when
/// the read is ordered by an operation's, as many as the read keeps. The
/// statement searches a margin wider than the conditions, so it never
/// leaves out a row the code keeps; it asks for as many rows as the read
/// keeps, and again for four times as many while the checks leave the read
/// short, or while a row past those fetched could, by the database's
/// measure less the margin, still come before the last kept.
async fn rechecked(
    transaction: &mut dyn Transaction,
    plan: &ReadPlan,
    recheck: &Recheck,
    env: &Env<'_>,
) -> Result<Vec<Row>, Problem> {
    let keep = match (plan.cardinality, &recheck.limit) {
        (Cardinality::Page, _) => Some(env.size.saturating_add(1)),
        (_, Some(Size::Fixed(n))) => Some(i64::try_from(*n).unwrap_or(i64::MAX)),
        (_, Some(Size::From(source))) => match value_at(source, env.args) {
            Some(Value::Int(n)) => Some(n),
            _ => return Err(Problem::Defect("a limit that isn't a whole number".into())),
        },
        (_, None) => None,
    };
    let keep = keep.map(|n| usize::try_from(n.max(0)).unwrap_or(usize::MAX));
    let mut fetch = keep.unwrap_or(0).max(1);
    loop {
        env.fetch.set(i64::try_from(fetch).unwrap_or(i64::MAX));
        let rows = run(&mut *transaction, &plan.select, env).await?;
        let found = rows.len();
        let last_measured = recheck.order.as_ref().and_then(|order| {
            match rows.last().and_then(|row| row.get(order.measured as usize)) {
                Some(SqlValue::Float8(bits)) => Some(f64::from_bits(*bits)),
                _ => None,
            }
        });
        let mut kept = Vec::new();
        for row in rows {
            if let Some(key) = passes(recheck, &plan.select, &row, env)? {
                kept.push((key, row));
            }
        }
        if let Some(order) = &recheck.order {
            let id = order.id as usize;
            kept.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.get(id).cmp(&y.get(id))));
        }
        let Some(keep) = keep else {
            return Ok(kept.into_iter().map(|(_, row)| row).collect());
        };
        let exhausted = found < fetch;
        let enough = kept.len() >= keep
            && match (&recheck.order, last_measured) {
                // The last row kept by the code's result is nearer than
                // any row not fetched could be.
                (Some(_), Some(measured)) => kept
                    .get(keep.saturating_sub(1))
                    .and_then(|(key, _)| *key)
                    .is_some_and(|(amount, scale)| {
                        (amount as f64) / 10f64.powi(scale as i32)
                            < measured - jadpo_std::read::GEO_MARGIN_METRES
                    }),
                (Some(_), None) => false,
                (None, _) => true,
            };
        if exhausted || enough {
            kept.truncate(keep);
            return Ok(kept.into_iter().map(|(_, row)| row).collect());
        }
        fetch = fetch.saturating_mul(4);
    }
}

/// The ids of the records an aggregate query with `geo.` conditions
/// counts (chunk Q4; area 20, "In an include or an aggregate"): those its
/// first statement finds through the index that pass each check as
/// Jadpo's own code works it out, as a `uuid[]` for its totals.
async fn decided(
    transaction: &mut dyn Transaction,
    decided: &Decided,
    env: &Env<'_>,
) -> Result<SqlValue, Problem> {
    let rows = run(transaction, &decided.select, env).await?;
    note_sensitive(&decided.select, &rows, env);
    let mut kept = Vec::new();
    for row in &rows {
        if passes(&decided.recheck, &decided.select, row, env)?.is_some() {
            match row.get(decided.id as usize) {
                Some(id @ SqlValue::Uuid(_)) => kept.push(id.clone()),
                _ => return Err(Problem::Defect("a record without its id".into())),
            }
        }
    }
    Ok(SqlValue::Array(SqlType::Uuid, kept))
}

/// The rows of an include whose conditions search an index (chunk Q4):
/// those its statement finds that pass each check as Jadpo's own code
/// works it out, in the order the statement gives each record's, and at
/// most as many for each record as its `limit:` keeps. Its statement asks
/// for as many rows for each record as it keeps, and again for four times
/// as many while one record's rows came out short of that and the
/// statement gave all it was asked for, so more could still pass.
async fn included(
    transaction: &mut dyn Transaction,
    select: &Select,
    recheck: &Recheck,
    env: &Env<'_>,
) -> Result<Vec<Row>, Problem> {
    let keep = match &recheck.limit {
        Some(Size::Fixed(n)) => Some(i64::try_from(*n).unwrap_or(i64::MAX)),
        Some(Size::From(source)) => match value_at(source, env.args) {
            Some(Value::Int(n)) => Some(n),
            _ => return Err(Problem::Defect("a limit that isn't a whole number".into())),
        },
        None => None,
    };
    let keep = keep.map(|n| usize::try_from(n.max(0)).unwrap_or(usize::MAX));
    let mut fetch = keep.unwrap_or(0).max(1);
    loop {
        env.fetch.set(i64::try_from(fetch).unwrap_or(i64::MAX));
        let rows = run(&mut *transaction, select, env).await?;
        // Each record's rows found and kept, by the key each row matches.
        let mut found: BTreeMap<SqlValue, usize> = BTreeMap::new();
        let mut kept: BTreeMap<SqlValue, usize> = BTreeMap::new();
        let mut out = Vec::new();
        for row in rows {
            let key = row
                .first()
                .cloned()
                .unwrap_or(SqlValue::Null(SqlType::Text));
            *found.entry(key.clone()).or_default() += 1;
            if passes(recheck, select, &row, env)?.is_none() {
                continue;
            }
            let held = kept.entry(key).or_default();
            if keep.is_none_or(|keep| *held < keep) {
                *held += 1;
                out.push(row);
            }
        }
        let Some(keep) = keep else {
            return Ok(out);
        };
        let short = found
            .iter()
            .any(|(key, n)| *n >= fetch && kept.get(key).copied().unwrap_or(0) < keep);
        if !short {
            return Ok(out);
        }
        fetch = fetch.saturating_mul(4);
    }
}

/// Whether `row` passes each of the read's checks as Jadpo's code works
/// them out: `None` when it doesn't, and when it does, the code's result
/// for a read ordered by one, a physical quantity's amount and its kind's
/// scale.
fn passes(
    recheck: &Recheck,
    select: &Select,
    row: &Row,
    env: &Env<'_>,
) -> Result<Option<Option<(i128, u32)>>, Problem> {
    let mut key = None;
    if let Some(order) = &recheck.order {
        let Some(found) = checked(&order.key, select, row, env)? else {
            return Ok(None);
        };
        match found {
            Value::Quantity(quantity) => key = Some((quantity.amount, quantity.kind.scale())),
            _ => return Err(Problem::Defect("an order that isn't a quantity".into())),
        }
    }
    for check in &recheck.checks {
        if checked(check, select, row, env)? != Some(Value::Bool(true)) {
            return Ok(None);
        }
    }
    Ok(Some(key))
}

/// What `check` gives on `row`, run by the code a function body's call of
/// its operation runs; `None` when a column it reads is `none`, which no
/// condition on an operation of a field meets.
fn checked(
    check: &Check,
    select: &Select,
    row: &Row,
    env: &Env<'_>,
) -> Result<Option<Value>, Problem> {
    let mut args = Vec::with_capacity(check.args.len());
    for operand in &check.args {
        args.push(match operand {
            Operand::Column(at) => {
                let value =
                    stored_value(row, &select.columns, &select.held, *at, env.json, env.ring)
                        .map_err(Problem::Defect)?;
                if value == Value::None {
                    return Ok(None);
                }
                value
            }
            Operand::Value(source) => {
                let value = value_at(source, env.args)
                    .ok_or_else(|| Problem::Defect("a value the read wasn't given".into()))?;
                // Only a `where_present:` line's value may be absent, and
                // the line doesn't apply then (area 6, "Searching inside
                // text"): the row passes it.
                if value == Value::None {
                    return Ok(Some(Value::Bool(true)));
                }
                value
            }
            Operand::Constant(constant) => Value::constant(constant),
            Operand::Absent => Value::None,
        });
    }
    jadpo_value::run(check.op, &args, None, &mut |_| None)
        .map(Some)
        .map_err(|fault| Problem::Defect(format!("{fault:?}")))
}

/// `select`'s statement and its parameters' values from `env`, as
/// `transaction` runs it.
fn reading<'s>(
    transaction: &dyn Transaction,
    select: &'s Select,
    env: &Env<'_>,
) -> Result<Reading<'s>, Problem> {
    let mut params = Vec::with_capacity(select.params.len());
    for param in &select.params {
        params.push(bind(param, env)?);
    }
    Ok(Reading {
        sql: match (&select.unpoliced, env.unpoliced) {
            (Some(unpoliced), true) => unpoliced,
            _ => &select.sql,
        },
        params,
        // Rows an action may write after: a store with no snapshot reads
        // their versions now (area 5, "Actions on D1").
        loads: match (&select.versions, env.loaded) {
            (Some(versions), Some(_)) => Some((&versions.table, versions.id)),
            _ => None,
        },
        // A development timeline shows an enum's variant as it is (chunk
        // E2).
        variants: if transaction.watched() {
            variants(&select.params, env.args)
        } else {
            Vec::new()
        },
    })
}

async fn run(
    transaction: &mut dyn Transaction,
    select: &Select,
    env: &Env<'_>,
) -> Result<Vec<Row>, Problem> {
    let reading = reading(transaction, select, env)?;
    if !reading.variants.is_empty() {
        transaction.variants(&reading.variants);
    }
    match reading.loads {
        Some((table, id)) => {
            transaction
                .query_loading(reading.sql, &reading.params, table, id)
                .await
        }
        None => transaction.query(reading.sql, &reading.params).await,
    }
    .map_err(Problem::Store)
}

/// A statement's rows, and those of each of its includes.
struct Read<'a> {
    select: &'a Select,
    rows: Cow<'a, [Row]>,
    includes: Vec<Included>,
}

/// An include's rows, once they are read.
#[derive(Clone, Copy)]
enum Included {
    Unread,
    /// No record has a key to include by, so there is nothing to ask.
    Nothing,
    /// At this place among everything found.
    At(usize),
}

/// The records `rows` of `select` become, with their includes: one more
/// statement for each include, matching all the rows' keys at once. The
/// includes of one level need nothing of each other, so they are read
/// together, in one round trip where the store can, and then those of the
/// next level.
///
/// The records are then made one include after another, each with all below
/// it, stopping where reading did. So what is noted as read, and which of
/// two problems is reported, is as if each include had been read when its
/// turn came.
async fn records(
    transaction: &mut dyn Transaction,
    select: &Select,
    rows: &[Row],
    env: &Env<'_>,
) -> Result<Vec<Value>, Problem> {
    let mut found = vec![Read {
        select,
        rows: Cow::Borrowed(rows),
        includes: vec![Included::Unread; select.includes.len()],
    }];
    let mut stopped = read_includes(transaction, &mut found, env).await.err();
    made(&found, 0, env, &mut stopped)
}

/// Reads the includes of `found`'s one statement, and theirs, a level at a
/// time, adding what each finds; it stops at the first problem, leaving
/// what it hadn't come to [`Included::Unread`].
async fn read_includes<'a>(
    transaction: &mut dyn Transaction,
    found: &mut Vec<Read<'a>>,
    env: &Env<'_>,
) -> Result<(), Problem> {
    let mut level = 0..found.len();
    while !level.is_empty() {
        let below = found.len();
        // The statements to send together, and whose include each is.
        let mut group: Vec<Reading<'a>> = Vec::new();
        let mut whose: Vec<(usize, usize)> = Vec::new();
        for parent in level {
            let Some(select) = found.get(parent).map(|parent| parent.select) else {
                continue;
            };
            for (place, include) in select.includes.iter().enumerate() {
                let keys = match found.get(parent) {
                    Some(parent) => keys_of(&parent.rows, include.key as usize),
                    None => Vec::new(),
                };
                let Some(first) = keys.first() else {
                    note(found, (parent, place), Included::Nothing);
                    continue;
                };
                let inner = env.with(Some(SqlValue::Array(first.ty(), keys)), None);
                let Some(recheck) = &include.recheck else {
                    match reading(transaction, &include.select, &inner) {
                        Ok(reading) => group.push(reading),
                        Err(problem) => {
                            read_group(transaction, found, &mut group, &mut whose).await?;
                            return Err(problem);
                        }
                    }
                    whose.push((parent, place));
                    continue;
                };
                // Its own code decides how often it asks, so it runs by
                // itself, in its turn.
                read_group(transaction, found, &mut group, &mut whose).await?;
                let rows = included(transaction, &include.select, recheck, &inner).await?;
                add(found, (parent, place), &include.select, rows);
            }
        }
        read_group(transaction, found, &mut group, &mut whose).await?;
        level = below..found.len();
    }
    Ok(())
}

/// Sends `group`, each the include `whose` says, and adds what they
/// find, leaving both empty.
async fn read_group<'a>(
    transaction: &mut dyn Transaction,
    found: &mut Vec<Read<'a>>,
    group: &mut Vec<Reading<'a>>,
    whose: &mut Vec<(usize, usize)>,
) -> Result<(), Problem> {
    let group = std::mem::take(group);
    let whose = std::mem::take(whose);
    if group.is_empty() {
        return Ok(());
    }
    let read = transaction.query_each(&group).await;
    for ((parent, place), rows) in whose.into_iter().zip(read) {
        let rows = rows.map_err(Problem::Store)?;
        let select = found
            .get(parent)
            .and_then(|parent| parent.select.includes.get(place));
        if let Some(include) = select {
            add(found, (parent, place), &include.select, rows);
        }
    }
    Ok(())
}

/// Adds the rows an include found, the one at `place` of `parent`'s.
fn add<'a>(found: &mut Vec<Read<'a>>, whose: (usize, usize), select: &'a Select, rows: Vec<Row>) {
    let at = Included::At(found.len());
    note(found, whose, at);
    found.push(Read {
        select,
        rows: Cow::Owned(rows),
        includes: vec![Included::Unread; select.includes.len()],
    });
}

fn note(found: &mut [Read<'_>], (parent, place): (usize, usize), included: Included) {
    if let Some(of) = found
        .get_mut(parent)
        .and_then(|parent| parent.includes.get_mut(place))
    {
        *of = included;
    }
}

/// The keys in column `key` of `rows`, each once, in the order they come.
fn keys_of(rows: &[Row], key: usize) -> Vec<SqlValue> {
    let mut seen = HashSet::with_capacity(rows.len());
    rows.iter()
        .filter_map(|row| row.get(key))
        .filter(|key| !matches!(key, SqlValue::Null(_)) && seen.insert(*key))
        .cloned()
        .collect()
}

/// The records the rows at `at` of `found` become, each include's before
/// the next one's; `stopped` is why an include is unread.
fn made(
    found: &[Read<'_>],
    at: usize,
    env: &Env<'_>,
    stopped: &mut Option<Problem>,
) -> Result<Vec<Value>, Problem> {
    let unread = || Problem::Defect("an include that wasn't read".into());
    let Some(Read {
        select,
        rows,
        includes,
    }) = found.get(at)
    else {
        return Err(unread());
    };
    note_sensitive(select, rows, env);
    let mut matched: Vec<HashMap<&SqlValue, Vec<Value>>> = Vec::with_capacity(includes.len());
    for include in includes {
        let mut by_key: HashMap<&SqlValue, Vec<Value>> = HashMap::new();
        match include {
            Included::Unread => return Err(stopped.take().unwrap_or_else(unread)),
            Included::Nothing => {}
            Included::At(at) => {
                let values = made(found, *at, env, stopped)?;
                let rows = found.get(*at).map_or(&[][..], |found| &found.rows);
                for (row, value) in rows.iter().zip(values) {
                    if let Some(key) = row.first() {
                        by_key.entry(key).or_default().push(value);
                    }
                }
            }
        }
        matched.push(by_key);
    }
    if let (Some(versions), Some(loaded)) = (&select.versions, env.loaded) {
        let ids = rows
            .iter()
            .filter_map(|row| row.get(versions.id as usize))
            .filter(|id| !matches!(id, SqlValue::Null(_)))
            .cloned()
            .collect();
        loaded.borrow_mut().push((versions.clone(), ids));
    }
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let names = Names::of(&select.record);
    let mut out = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        rules_held(
            row,
            &select.columns,
            &select.held,
            &select.rules,
            env.json,
            env.ring,
        )
        .map_err(Problem::Defect)?;
        out.push(record(&select.record, &names, row, select, &matched, env)?);
    }
    Ok(out)
}

/// The names a record's values carry, its type's and its fields', made once
/// for all the rows that become one.
struct Names {
    ty: Rc<str>,
    fields: Vec<(Rc<str>, Option<Names>)>,
}

impl Names {
    fn of(shape: &Record) -> Names {
        Names {
            ty: Rc::from(shape.ty.as_str()),
            fields: shape
                .fields
                .iter()
                .map(|(name, field)| {
                    let inner = match field {
                        Field::Record(inner) => Some(Names::of(inner)),
                        Field::Column(_) | Field::Include(_) => None,
                    };
                    (Rc::from(name.as_str()), inner)
                })
                .collect(),
        }
    }
}

/// The value `row` of `select` becomes as `shape`: each field from its
/// column, its include's records, or a record of its own from the same
/// row (a `Nearest<T>`'s `item`, chunk 5.5v1b).
fn record(
    shape: &Record,
    names: &Names,
    row: &Row,
    select: &Select,
    found: &[HashMap<&SqlValue, Vec<Value>>],
    env: &Env<'_>,
) -> Result<Value, Problem> {
    let mut fields = Vec::with_capacity(shape.fields.len());
    for ((_, field), (name, inner_names)) in shape.fields.iter().zip(&names.fields) {
        let value = match (field, inner_names) {
            (Field::Column(at), _) => {
                stored_value(row, &select.columns, &select.held, *at, env.json, env.ring)
                    .map_err(Problem::Defect)?
            }
            (Field::Record(inner), Some(names)) => record(inner, names, row, select, found, env)?,
            (Field::Record(_), None) => {
                return Err(Problem::Defect("a record without its names".into()));
            }
            (Field::Include(at), _) => {
                let (Some(include), Some(matched)) =
                    (select.includes.get(*at as usize), found.get(*at as usize))
                else {
                    return Err(Problem::Defect("an include the plan doesn't have".into()));
                };
                let records = row
                    .get(include.key as usize)
                    .and_then(|key| matched.get(key))
                    .map_or(&[][..], Vec::as_slice);
                match include.shape {
                    IncludeShape::List => Value::list(records.to_vec()),
                    IncludeShape::Optional => records.first().cloned().unwrap_or(Value::None),
                    IncludeShape::One => match records.first() {
                        Some(value) => value.clone(),
                        // The reference holds, so policy hid its record
                        // from the caller (area 9).
                        None if include.select.unpoliced.is_some() && !env.unpoliced => {
                            return Err(Problem::Refused);
                        }
                        None => {
                            return Err(Problem::Defect(
                                "a required reference whose record isn't there".into(),
                            ));
                        }
                    },
                }
            }
        };
        fields.push((Rc::clone(name), value));
    }
    Ok(Value::Record(Rc::new(jadpo_value::Record {
        ty: Rc::clone(&names.ty),
        fields,
        omitted: None,
    })))
}

/// The value a source names among a read's arguments.
pub(crate) fn value_at(source: &Source, args: &[Value]) -> Option<Value> {
    let Source::Arg { index, path } = source else {
        return None;
    };
    let mut value = args.get(*index as usize)?.clone();
    for name in path {
        value = match &value {
            Value::Record(record) => record.get(name)?.clone(),
            Value::None => return Some(Value::None),
            _ => return None,
        };
    }
    Some(value)
}

// --- values and columns ------------------------------------------------------------

/// The codecs a JSON-held standard value is written to its `jsonb` column
/// and read back with (area 19, chunk 5.5w2b): the plan's JSON table,
/// numbered as `json.read`'s sites number theirs, with the program's
/// validators and shapes, as `json.read` is given them, so a stored value
/// is written and read exactly as a response's and a request's body are.
#[derive(Clone, Copy, Debug)]
pub struct JsonCodecs<'a> {
    pub codecs: jadpo_value::json::Codecs<'a>,
    /// Each numbered type's codec in `codecs`.
    pub types: &'a [jadpo_std::http::CodecId],
}

impl JsonCodecs<'static> {
    /// No codecs, for a program that holds no JSON-held value.
    pub const NONE: JsonCodecs<'static> = JsonCodecs {
        codecs: jadpo_value::json::Codecs {
            codecs: &[],
            validators: &[],
            shapes: &[],
            coder: None,
        },
        types: &[],
    };
}

impl JsonCodecs<'_> {
    /// The codec of the type numbered `number` in the plan's JSON table.
    pub fn codec_of(&self, number: u32) -> Option<jadpo_std::http::CodecId> {
        self.types.get(number as usize).copied()
    }

    fn codec(&self, number: u32) -> Result<jadpo_std::http::CodecId, String> {
        self.types
            .get(number as usize)
            .copied()
            .ok_or_else(|| "a JSON-held column the plan gave no codec".to_string())
    }

    /// `value` as the JSON its column keeps; `NULL` for no value. A value
    /// past [`JSON_KEPT_LIMIT`] bytes or [`JSON_KEPT_DEPTH`] levels, which
    /// couldn't be read back as a request's body is, is never kept (chunk
    /// 5.9b).
    pub fn write(&self, number: u32, value: &Value) -> Result<SqlValue, String> {
        if matches!(value, Value::None) {
            return Ok(SqlValue::Null(SqlType::Json));
        }
        let text = self.codecs.write_value(self.codec(number)?, value);
        kept_within_limits(&text)?;
        Ok(SqlValue::Json(text))
    }

    /// The value the JSON `stored` holds, read as a request's body is.
    /// What doesn't read back is named by its field's path and the rule,
    /// never the value (chunk 5.5w2); so is JSON past the limits a value
    /// is kept within, which only a write outside Jadpo leaves (chunk
    /// 5.9b).
    pub fn read(&self, number: u32, stored: &str) -> Result<Value, String> {
        kept_within_limits(stored)?;
        let codec = self.codec(number)?;
        self.codecs
            .read_value(codec, &Value::text(stored))
            .map_err(|unread| match unread {
                jadpo_value::json::Unread::Malformed => {
                    "a JSON-held column that isn't one JSON document".to_string()
                }
                jadpo_value::json::Unread::Mismatch(problem) if problem.field.is_empty() => {
                    format!(
                        "a JSON-held column that isn't its type (`{}`)",
                        problem.rule
                    )
                }
                jadpo_value::json::Unread::Mismatch(problem) => format!(
                    "a JSON-held column that isn't its type (`{}` on `{}`)",
                    problem.rule, problem.field
                ),
            })
    }
}

impl JsonCodecs<'_> {
    /// Why the JSON `stored` doesn't read as type `number`, as a
    /// migration's check of stored values names it (chunk 5.9c): the rule
    /// and where it broke (`` `max_length` on `line` ``), never the value;
    /// `None` when it reads.
    pub fn unread(&self, number: u32, stored: &str) -> Option<String> {
        if stored.trim() == "null" {
            return Some("JSON's `null`, which is never kept for `none`".into());
        }
        if let Err(why) = kept_within_limits(stored) {
            return Some(why);
        }
        let codec = match self.codec(number) {
            Ok(codec) => codec,
            Err(why) => return Some(why),
        };
        match self.codecs.read_value(codec, &Value::text(stored)) {
            Ok(_) => None,
            Err(jadpo_value::json::Unread::Malformed) => Some("not one JSON document".into()),
            Err(jadpo_value::json::Unread::Mismatch(problem)) if problem.field.is_empty() => {
                Some(format!("`{}`", problem.rule))
            }
            Err(jadpo_value::json::Unread::Mismatch(problem)) => {
                Some(format!("`{}` on `{}`", problem.rule, problem.field))
            }
        }
    }
}

impl JsonCodecs<'_> {
    /// The values a JSON array `stored` keeps, each of type `numbers`' in
    /// order, read with the standard JSON reader as a request's body is
    /// (chunk 6.8): JSON's `null` for `none`. Why not, by the value's
    /// place, its field's path and the rule, never the value.
    pub fn read_list(&self, numbers: &[u32], stored: &str) -> Result<Vec<Value>, String> {
        let most = JSON_KEPT_LIMIT.saturating_mul(numbers.len().max(1));
        if stored.len() > most {
            return Err(format!("values kept as JSON of more than {most} bytes"));
        }
        let (json, written) = jadpo_value::json::parse(stored.as_bytes())
            .ok_or_else(|| "values that aren't one JSON document".to_string())?;
        let serde_json::Value::Array(items) = json else {
            return Err("values that aren't a JSON array".into());
        };
        if items.len() != numbers.len() {
            return Err(format!(
                "{} values kept, where {} are read",
                items.len(),
                numbers.len()
            ));
        }
        items
            .iter()
            .zip(numbers)
            .enumerate()
            .map(|(place, (item, number))| {
                if item.is_null() {
                    return Ok(Value::None);
                }
                let codec = self.codec(*number)?;
                let at = jadpo_value::json::Path::field(&place.to_string()).numbered(&written);
                let mut problems = Vec::new();
                let read = self.codecs.read(codec, item, &at, &mut problems);
                match (read, problems.first()) {
                    (Some(value), None) => Ok(value),
                    (_, problem) => {
                        let shown = place + 1;
                        let (rule, field) = problem.map_or(("type", ""), |problem| {
                            let field = problem.field.split_once('.').map_or("", |(_, rest)| rest);
                            (problem.rule.as_str(), field)
                        });
                        Err(if field.is_empty() {
                            format!("value {shown} isn't its type (`{rule}`)")
                        } else {
                            format!("value {shown} isn't its type (`{rule}` on `{field}`)")
                        })
                    }
                }
            })
            .collect()
    }
}

/// Whether this release reads what was kept in encoding `kept`, as an
/// outbox row or a batch run records it (area 19, "Changing a standard
/// type's encoding"; chunk 6.8): this release's or an earlier one's, or
/// none, kept before encodings were recorded, whose forms are encoding
/// 1's. A later release's is never guessed at.
pub(crate) fn kept_encoding(kept: &SqlValue) -> Result<(), String> {
    match kept {
        SqlValue::Null(_) => Ok(()),
        SqlValue::Int2(n) if u64::try_from(*n).is_ok_and(jadpo_std::standard::reads_encoding) => {
            Ok(())
        }
        SqlValue::Int2(n) => Err(format!(
            "written in encoding {n}, which this release doesn't read"
        )),
        _ => Err("an encoding the runtime didn't write".into()),
    }
}

/// This release's encoding, as a row records it.
pub(crate) fn encoding_value() -> SqlValue {
    SqlValue::Int2(i16::try_from(jadpo_std::standard::ENCODING).unwrap_or(i16::MAX))
}

/// Whether `json` is within the limits a value kept as JSON is held to
/// (chunk 5.9b): at most [`JSON_KEPT_LIMIT`] bytes, and arrays and objects
/// nested at most [`JSON_KEPT_DEPTH`] deep, counted outside strings.
fn kept_within_limits(json: &str) -> Result<(), String> {
    if json.len() > JSON_KEPT_LIMIT {
        return Err(format!(
            "a value kept as JSON of more than {JSON_KEPT_LIMIT} bytes"
        ));
    }
    let (mut depth, mut deepest, mut quoted, mut escaped) = (0usize, 0usize, false, false);
    for byte in json.bytes() {
        if quoted {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if deepest > JSON_KEPT_DEPTH {
        return Err(format!(
            "a value kept as JSON nested deeper than {JSON_KEPT_DEPTH} levels"
        ));
    }
    Ok(())
}

/// A value as a parameter of type `ty`, through the contract's storage
/// codec (`jadpo_std::standard::storage::bind`), which the compiler writes
/// every literal in a statement with too (chunk 5.5w3b). A fault names what
/// the value is, never the value itself, which may be personal or secret
/// and would reach a log through it (chunk 5.5w2).
pub fn to_sql(value: &Value, ty: SqlType) -> Result<SqlValue, String> {
    match value.stored() {
        Some(stored) => jadpo_std::standard::storage::bind(&stored, ty),
        None => Err(format!(
            "{} that a `{ty:?}` column can't hold",
            value.described()
        )),
    }
}

/// A variant of an enum without data as a parameter of type `ty`, by the
/// name at its place in `stored`, the one it was born with (area 5, "What a
/// rename keeps"): `NULL` for `none`, each item of a list so.
pub fn born_variant(value: &Value, stored: &[String], ty: SqlType) -> Result<SqlValue, String> {
    match (value, ty) {
        (Value::None, ty) => Ok(SqlValue::Null(ty)),
        (Value::Variant(variant), SqlType::Text) if variant.fields.is_empty() => stored
            .get(variant.ordinal as usize)
            .map(|name| SqlValue::Text(name.clone()))
            .ok_or_else(|| format!("a `{}` with no stored name", variant.ty)),
        (Value::List(items) | Value::Set(items), SqlType::Array(inner)) => Ok(SqlValue::Array(
            *inner,
            items
                .iter()
                .map(|item| born_variant(item, stored, *inner))
                .collect::<Result<Vec<_>, _>>()?,
        )),
        (value, ty) => Err(format!(
            "{} that a `{ty:?}` column can't hold",
            value.described()
        )),
    }
}

/// A column's value as the runtime holds it.
pub fn from_sql(sql: &SqlValue, column: &Column) -> Result<Value, String> {
    Ok(match (sql, column) {
        (SqlValue::Null(_), _) => Value::None,
        (SqlValue::Bool(b), Column::Bool) => Value::Bool(*b),
        (SqlValue::Int2(n), Column::Int) => Value::Int(i64::from(*n)),
        (SqlValue::Int4(n), Column::Int) => Value::Int(i64::from(*n)),
        (SqlValue::Int8(n), Column::Int) => Value::Int(*n),
        (SqlValue::Int8(n), Column::Duration) => Value::Duration(*n),
        (SqlValue::Numeric(text), Column::Decimal) => {
            Value::decimal(text).ok_or("a decimal with more than 38 digits")?
        }
        // Held in its kind's base unit at its scale, which the column's
        // type keeps (area 19).
        (SqlValue::Numeric(text), Column::Quantity(kind)) => {
            let number = jadpo_std::Num::parse(text).ok_or("a quantity that isn't a number")?;
            let amount = number
                .at_scale(kind.scale())
                .ok_or("a quantity with more than 38 digits")?
                .mantissa;
            Value::Quantity(jadpo_value::Quantity {
                kind: *kind,
                amount,
            })
        }
        // The fraction it is: 20% is 0.20 (area 19).
        (SqlValue::Numeric(text), Column::Percentage) => match Value::decimal(text) {
            Some(Value::Decimal(fraction)) => Value::Percentage(fraction),
            _ => return Err("a percentage with more than 38 digits".to_string()),
        },
        (SqlValue::Text(text), Column::Text) => Value::text(text),
        (SqlValue::Bytes(bytes), Column::Bytes) => Value::Bytes(Rc::from(bytes.as_slice())),
        (SqlValue::Uuid(bytes), Column::Uuid) => uuid_value(bytes),
        (SqlValue::Timestamp(micros), Column::Instant) => Value::Instant(micros.div_euclid(1000)),
        (SqlValue::Date(day), Column::Date) => Value::Date(*day),
        // By the name each variant was born with, where any differs from
        // its own (area 5, "What a rename keeps").
        (
            SqlValue::Text(text),
            Column::Enum {
                ty,
                variants,
                stored,
            },
        ) if !stored.is_empty() => {
            let ordinal = stored
                .iter()
                .position(|name| name == text)
                .ok_or_else(|| format!("a stored name that isn't a variant of `{ty}`"))?;
            let name = variants
                .get(ordinal)
                .ok_or_else(|| format!("a stored name that isn't a variant of `{ty}`"))?;
            Value::variant(ty, ordinal as u32, name, Vec::new())
        }
        (SqlValue::Text(stored), Column::Enum { ty, variants, .. }) => {
            let name = &jadpo_std::standard::variant_stored(ty, stored).to_string();
            let ordinal = variants
                .iter()
                .position(|variant| variant == name)
                .ok_or_else(|| format!("a stored code that isn't a variant of `{ty}`"))?;
            Value::variant(ty, ordinal as u32, name, Vec::new())
        }
        // Each item the decimal its float is (area 21, chunk 5.5v1).
        (SqlValue::Vector(bits), Column::Vector) => vector_value(bits)?,
        // The geometry its type holds, its rings as they were stored (area
        // 20, chunk 5.5u4).
        (SqlValue::Geography(shape), Column::Geography(ty)) => {
            jadpo_value::geo::from_shape(ty, shape)?
        }
        // As `ai.distance` gives it (area 21, chunk 5.5v1b).
        (SqlValue::Float8(bits), Column::Distance) => distance_value(f64::from_bits(*bits))?,
        (sql, column) => {
            return Err(format!("a `{:?}` column read as {column:?}", sql.ty()));
        }
    })
}

/// A stored UUID's value: its text as [`uuid_text`] writes it, which is
/// already the lowercase a value keeps ([`Value::uuid`]).
fn uuid_value(bytes: &[u8; 16]) -> Value {
    Value::Uuid(Rc::from(uuid_text(bytes)))
}

/// The value of the field whose column is at `at` of `row`: the column's
/// own, for a compound standard type (`Money`, area 19) its value made from
/// that column and the parts after it, and for a JSON-held one its JSON
/// read by `json`'s codec (chunk 5.5w2b).
pub fn field_value(
    row: &[SqlValue],
    columns: &[Column],
    at: u32,
    json: JsonCodecs<'_>,
) -> Result<Value, String> {
    opened_value(row, columns, at, json, None)
}

/// [`field_value`], with `ring` the key a sealed column is opened with
/// (area 15, "Encrypted fields"; chunk P9).
pub(crate) fn opened_value(
    row: &[SqlValue],
    columns: &[Column],
    at: u32,
    json: JsonCodecs<'_>,
    ring: Option<&jadpo_value::crypto::KeyRing>,
) -> Result<Value, String> {
    let at = at as usize;
    let (Some(sql), Some(column)) = (row.get(at), columns.get(at)) else {
        return Err("a row without a column it needs".into());
    };
    if let Column::Sealed { form, bound, id } = column {
        let id = row.get(*id as usize);
        return crate::sealed::open(sql, form, (bound, id), ring, json);
    }
    if let Column::Json(number) = column {
        return match sql {
            // `none` is the column's `NULL`; JSON's own `null` is never
            // written there, so one is a row written outside Jadpo (chunk
            // 5.9b).
            SqlValue::Null(_) => Ok(Value::None),
            SqlValue::Json(stored) if stored.trim() == "null" => Err(
                "a JSON-held column holding JSON's `null`, which is never kept for `none`".into(),
            ),
            SqlValue::Json(stored) => json.read(*number, stored),
            other => Err(format!("a `{:?}` column read as JSON", other.ty())),
        };
    }
    let Column::Compound { ty, may_be_none } = column else {
        return from_sql(sql, column);
    };
    // A range's type names its item, `Range<Duration>` (chunk 5.5w).
    let name = ty.split('<').next().unwrap_or(ty);
    let entry =
        jadpo_std::standard_type(name).ok_or_else(|| format!("`{ty}` isn't a standard type"))?;
    let count = entry.columns().len();
    let parts = row
        .get(at..at + count)
        .ok_or_else(|| format!("a `{ty}` without its {count} columns"))?;
    if *may_be_none && parts.iter().all(|part| matches!(part, SqlValue::Null(_))) {
        return Ok(Value::None);
    }
    fn part_value(part: &SqlValue, ty: &str) -> Result<Value, String> {
        match part {
            SqlValue::Null(_) => Ok(Value::None),
            SqlValue::Bool(flag) => Ok(Value::Bool(*flag)),
            SqlValue::Bytes(bytes) => Ok(Value::Bytes(Rc::from(bytes.as_slice()))),
            SqlValue::Uuid(bytes) => Ok(uuid_value(bytes)),
            SqlValue::Timestamp(micros) => Ok(Value::Instant(micros.div_euclid(1000))),
            // A `LocalTime` and a `LocalDateTime`, as microseconds, and a
            // range as its ends and whether it holds its upper one (chunk
            // 5.5w).
            SqlValue::Time(micros) | SqlValue::LocalTimestamp(micros) => Ok(Value::Int(*micros)),
            SqlValue::Range {
                lower,
                upper,
                upper_held,
                ..
            } => {
                let end = |end: &Option<Box<SqlValue>>| match end {
                    Some(end) => part_value(end, ty),
                    None => Ok(Value::None),
                };
                Ok(Value::list(vec![
                    end(lower)?,
                    end(upper)?,
                    Value::Bool(*upper_held),
                ]))
            }
            SqlValue::Int2(n) => Ok(Value::Int(i64::from(*n))),
            SqlValue::Int4(n) => Ok(Value::Int(i64::from(*n))),
            SqlValue::Int8(n) => Ok(Value::Int(*n)),
            SqlValue::Text(text) => Ok(Value::text(text)),
            // Projected coordinates' easting and northing (chunk 5.5s).
            SqlValue::Numeric(text) => Value::decimal(text)
                .ok_or_else(|| format!("a part of a `{ty}` that isn't a decimal")),
            // An identity document's expiry (chunk 5.5i2) and an event's
            // days (chunk 5.5k3).
            SqlValue::Date(day) => Ok(Value::Date(*day)),
            // An address's lines (chunk 5.5l).
            SqlValue::Array(_, items) => items
                .iter()
                .map(|item| part_value(item, ty))
                .collect::<Result<Vec<Value>, String>>()
                .map(Value::list),
            // An embedding's vector (chunk 5.5v1).
            SqlValue::Vector(bits) => vector_value(bits),
            // A circle's centre, the point it holds (area 20, chunk 5.5u4).
            SqlValue::Geography(shape) => {
                jadpo_value::geo::from_shape(shape.standard_type(), shape)
            }
            other => Err(format!("a `{:?}` column of a `{ty}`", other.ty())),
        }
    }
    let values = parts
        .iter()
        .map(|part| part_value(part, ty))
        .collect::<Result<Vec<Value>, String>>()?;
    let value = jadpo_value::standard::from_parts_of(ty, &values)
        .map_err(|_| format!("columns that don't make a `{ty}`"))?;
    // A value read from the store is made like any other, so its rules
    // across its parts hold (area 2, "Rules across fields"; chunk 5.8c):
    // Jadpo writes none that breaks one, so a row that does was written
    // around it, and reading it is a defect, named by the rule alone.
    if let Some(rule) = jadpo_value::across::broken_standard(&value) {
        return Err(format!("a stored `{ty}` that breaks its rule `{rule}`"));
    }
    Ok(value)
}

/// The value of the field whose column is at `at` of `row`, as
/// [`field_value`] reads it, held to the rules `held` names for that column
/// (area 5, "A field's rules on read"; chunk 5.9d).
pub fn stored_value(
    row: &[SqlValue],
    columns: &[Column],
    held: &[Option<FieldRules>],
    at: u32,
    json: JsonCodecs<'_>,
    ring: Option<&jadpo_value::crypto::KeyRing>,
) -> Result<Value, String> {
    let value = opened_value(row, columns, at, json, ring)?;
    held_to(&value, held.get(at as usize).and_then(Option::as_ref), json)?;
    Ok(value)
}

/// Whether `row`, read from the store, keeps each rule across an entity's
/// fields `checks` holds it to (area 5, "Rules across an entity's
/// fields"; chunk Q14): Jadpo writes no record that breaks one, so a row
/// that does was written around it, and reading it is a defect naming the
/// rule, never a value.
pub fn rules_held(
    row: &[SqlValue],
    columns: &[Column],
    held: &[Option<FieldRules>],
    checks: &[jadpo_std::read::ReadCheck],
    json: JsonCodecs<'_>,
    ring: Option<&jadpo_value::crypto::KeyRing>,
) -> Result<(), String> {
    for check in checks {
        let mut fields = Vec::with_capacity(check.columns.len());
        for column in &check.columns {
            fields.push(match column {
                Some(at) => stored_value(row, columns, held, *at, json, ring)?,
                None => Value::None,
            });
        }
        if !jadpo_value::across::holds(&check.rule, &fields) {
            return Err(format!(
                "a stored `{}` that breaks its rule `{}`",
                check.entity, check.rule.name
            ));
        }
    }
    Ok(())
}

/// Whether `value`, read from the store, keeps every rule of the field
/// `held` names: checked by the field's own validator, the one a write
/// checks it by, so a stored value is refused on read for exactly what a
/// write refuses (chunk 5.9d). Jadpo writes none that breaks one, so a row
/// that does was written around it, and reading it is a defect naming the
/// field and the rule, never the value.
pub fn held_to(
    value: &Value,
    held: Option<&FieldRules>,
    json: JsonCodecs<'_>,
) -> Result<(), String> {
    let Some(held) = held else {
        return Ok(());
    };
    if matches!(value, Value::None) {
        return Ok(());
    }
    let validator = json
        .codecs
        .validators
        .get(held.validator.0 as usize)
        .ok_or_else(|| format!("`{}`'s rules, which the plan doesn't have", held.field))?;
    kept_by(&held.field, validator, value)
}

/// Whether `value`, stored for `field`, keeps `validator`'s rules: a
/// defect naming the field and the rule broken when it doesn't.
pub fn kept_by(
    field: &str,
    validator: &jadpo_value::Validator,
    value: &Value,
) -> Result<(), String> {
    if matches!(value, Value::None) {
        return Ok(());
    }
    validator
        .check(value)
        .map_err(|invalid| format!("a stored `{field}` that breaks {}", invalid.broken(None)))
}

/// A vector read back from pgvector: each float as the decimal a vector
/// keeps it as (chunk 5.5s2), so what was written reads back unchanged.
fn vector_value(bits: &[u32]) -> Result<Value, String> {
    let floats: Vec<f32> = bits.iter().copied().map(f32::from_bits).collect();
    jadpo_value::vector::from_floats(&floats)
        .ok_or_else(|| "a vector with an item past a decimal's 38 digits".to_string())
}

/// A distance pgvector worked out, as `ai.distance` gives the same double:
/// the decimal PostgreSQL writes it as. A cosine from a vector of zeros,
/// which pgvector answers with `NaN`, has no direction, and is a fault as
/// it is in code.
fn distance_value(found: f64) -> Result<Value, String> {
    if found.is_nan() {
        return Err("a cosine distance from a vector of zeros, which has no direction".into());
    }
    if !found.is_finite() {
        return Err("a distance past a decimal's range".into());
    }
    Value::decimal(&jadpo_std::standard::ai::distance_text(found))
        .ok_or_else(|| "a distance past a decimal's range".to_string())
}

/// A whole number of any width as a cursor holds it.
fn widen(value: SqlValue) -> SqlValue {
    match value {
        SqlValue::Int2(n) => SqlValue::Int8(i64::from(n)),
        SqlValue::Int4(n) => SqlValue::Int8(i64::from(n)),
        other => other,
    }
}

/// A UUID as text: lowercase hexadecimal in groups of 8-4-4-4-12. A list
/// makes one for each row's id, so each digit is written straight into the
/// one text, never formatted into a text of its own (chunk 9.4b).
pub fn uuid_text(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        for digit in [byte >> 4, byte & 0x0f] {
            out.push(char::from_digit(u32::from(digit), 16).unwrap_or('0'));
        }
    }
    out
}

/// The opaque page cursor: the query's tag and the last record's values of
/// the order's fields, as URL-safe base64. It names the query that made
/// it, so another query refuses it.
pub mod cursor {
    use crate::{SqlType, SqlValue};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

    pub fn encode(tag: u64, values: &[SqlValue]) -> Option<String> {
        let mut bytes = tag.to_be_bytes().to_vec();
        for value in values {
            match value {
                // An optional order field's `none` (area 6, "Pages").
                SqlValue::Null(_) => bytes.push(0),
                SqlValue::Int8(n) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&n.to_be_bytes());
                }
                SqlValue::Text(text) => {
                    bytes.push(2);
                    let length = u32::try_from(text.len()).ok()?;
                    bytes.extend_from_slice(&length.to_be_bytes());
                    bytes.extend_from_slice(text.as_bytes());
                }
                SqlValue::Uuid(uuid) => {
                    bytes.push(3);
                    bytes.extend_from_slice(uuid);
                }
                SqlValue::Timestamp(micros) => {
                    bytes.push(4);
                    bytes.extend_from_slice(&micros.to_be_bytes());
                }
                SqlValue::Date(day) => {
                    bytes.push(5);
                    bytes.extend_from_slice(&day.to_be_bytes());
                }
                SqlValue::Time(micros) => {
                    bytes.push(6);
                    bytes.extend_from_slice(&micros.to_be_bytes());
                }
                SqlValue::Numeric(text) => {
                    bytes.push(7);
                    let length = u32::try_from(text.len()).ok()?;
                    bytes.extend_from_slice(&length.to_be_bytes());
                    bytes.extend_from_slice(text.as_bytes());
                }
                // A search's rank, by its bits, so the next page starts
                // exactly after it (area 16, "Search"; chunk B12).
                SqlValue::Float8(bits) => {
                    bytes.push(8);
                    bytes.extend_from_slice(&bits.to_be_bytes());
                }
                _ => return None,
            }
        }
        Some(base64(&bytes))
    }

    /// The values of a cursor made with `tag` for an order of `types`;
    /// `None` when it isn't one.
    pub fn decode(text: &str, tag: u64, types: &[(u32, SqlType)]) -> Option<Vec<SqlValue>> {
        let bytes = unbase64(text)?;
        let (head, mut rest) = bytes.split_at_checked(8)?;
        if u64::from_be_bytes(head.try_into().ok()?) != tag {
            return None;
        }
        let mut take = |n: usize| -> Option<Vec<u8>> {
            let (piece, after) = rest.split_at_checked(n)?;
            rest = after;
            Some(piece.to_vec())
        };
        let mut out = Vec::with_capacity(types.len());
        for (_, ty) in types {
            let kind = *take(1)?.first()?;
            let value = match (kind, ty) {
                (0, ty) => SqlValue::Null(*ty),
                (1, SqlType::Int8) => SqlValue::Int8(i64::from_be_bytes(take(8)?.try_into().ok()?)),
                (2, SqlType::Text) => {
                    let length = u32::from_be_bytes(take(4)?.try_into().ok()?);
                    SqlValue::Text(String::from_utf8(take(usize::try_from(length).ok()?)?).ok()?)
                }
                (3, SqlType::Uuid) => SqlValue::Uuid(take(16)?.try_into().ok()?),
                (4, SqlType::Timestamp) => {
                    SqlValue::Timestamp(i64::from_be_bytes(take(8)?.try_into().ok()?))
                }
                (5, SqlType::Date) => SqlValue::Date(i32::from_be_bytes(take(4)?.try_into().ok()?)),
                (6, SqlType::Time) => SqlValue::Time(i64::from_be_bytes(take(8)?.try_into().ok()?)),
                (7, SqlType::Numeric) => {
                    let length = u32::from_be_bytes(take(4)?.try_into().ok()?);
                    SqlValue::Numeric(String::from_utf8(take(usize::try_from(length).ok()?)?).ok()?)
                }
                // A rank is never `NaN` or infinite, and never below 0.
                (8, SqlType::Float8) => {
                    let value = f64::from_bits(u64::from_be_bytes(take(8)?.try_into().ok()?));
                    if !value.is_finite() || value < 0.0 {
                        return None;
                    }
                    SqlValue::Float8(value.to_bits())
                }
                _ => return None,
            };
            out.push(value);
        }
        rest.is_empty().then_some(out)
    }

    fn base64(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..=chunk.len() {
                if let Some(digit) = ALPHABET.get(((n >> (18 - 6 * i)) & 63) as usize) {
                    out.push(*digit as char);
                }
            }
        }
        out
    }

    fn unbase64(text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let digits: Vec<u32> = text
            .bytes()
            .map(|c| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32))
            .collect::<Option<_>>()?;
        for chunk in digits.chunks(4) {
            if chunk.len() == 1 {
                return None;
            }
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |acc, (i, d)| acc | (d << (18 - 6 * i)));
            for i in 0..chunk.len() - 1 {
                out.push(((n >> (16 - 8 * i)) & 255) as u8);
            }
        }
        Some(out)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_cursor_holds_an_optional_fields_none() {
            let values = vec![SqlValue::Null(SqlType::Date), SqlValue::Uuid([7; 16])];
            let types = [(0, SqlType::Date), (1, SqlType::Uuid)];
            let text = encode(42, &values).expect("encoded");
            assert_eq!(decode(&text, 42, &types), Some(values));
        }

        #[test]
        fn a_cursor_reads_back_only_for_its_own_query() {
            let values = vec![
                SqlValue::Timestamp(1_760_000_000_000_000),
                SqlValue::Uuid([7; 16]),
                SqlValue::Text("naïve".into()),
                SqlValue::Int8(-3),
            ];
            let types = [
                (0, SqlType::Timestamp),
                (1, SqlType::Uuid),
                (2, SqlType::Text),
                (3, SqlType::Int8),
            ];
            let text = encode(42, &values).unwrap();
            assert!(text.bytes().all(|b| ALPHABET.contains(&b)), "{text}");
            assert_eq!(decode(&text, 42, &types), Some(values));
            assert_eq!(decode(&text, 43, &types), None, "another query's cursor");
            assert_eq!(decode("not a cursor!", 42, &types), None);
            assert_eq!(decode(&text[..text.len() - 2], 42, &types), None);
            for n in 0..10 {
                let bytes: Vec<u8> = (0..n).collect();
                assert_eq!(unbase64(&base64(&bytes)), Some(bytes));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a read that can't read again ends its transaction with its
    /// statement: each thing that makes one read more keeps it open.
    #[test]
    fn a_read_that_may_read_again_is_not_one_statement() {
        let select = Select {
            sql: "SELECT 1".into(),
            unpoliced: None,
            permitted: Some(0),
            params: Vec::new(),
            columns: Vec::new(),
            held: Vec::new(),
            record: Record {
                ty: "Note".into(),
                fields: Vec::new(),
            },
            includes: Vec::new(),
            versions: None,
            sensitive: None,
            rules: Vec::new(),
        };
        let recheck = Recheck {
            checks: Vec::new(),
            order: None,
            limit: None,
        };
        let plan = ReadPlan {
            store: "main".into(),
            settings: Vec::new(),
            cardinality: Cardinality::Page,
            select: select.clone(),
            page: None,
            missing: None,
            recheck: None,
            layer: false,
            decided: None,
            gate: None,
            redis: None,
            every: Some(jadpo_std::read::EVERY_MOST),
            engine: None,
            writes: false,
        };
        assert!(one_statement(&plan));
        let again: [fn(&mut ReadPlan, &Select, &Recheck); 6] = [
            |plan, _, _| plan.settings.push("SET LOCAL hnsw.ef_search = 100".into()),
            |plan, select, _| {
                plan.select.includes.push(jadpo_std::read::IncludeRead {
                    shape: jadpo_std::read::IncludeShape::List,
                    key: 0,
                    select: select.clone(),
                    recheck: None,
                });
            },
            |plan, _, recheck| plan.recheck = Some(recheck.clone()),
            |plan, select, recheck| {
                plan.decided = Some(jadpo_std::read::Decided {
                    select: select.clone(),
                    recheck: recheck.clone(),
                    id: 0,
                });
            },
            |plan, _, _| {
                plan.engine = Some(Box::new(jadpo_std::search::EngineRead {
                    entity: "Note".into(),
                    phrase: (0, Vec::new()),
                    filters: Vec::new(),
                    id_column: 0,
                    limit: None,
                    on_postgres: String::new(),
                }));
            },
            |plan, _, _| plan.writes = true,
        ];
        for (at, change) in again.into_iter().enumerate() {
            let mut plan = plan.clone();
            change(&mut plan, &select, &recheck);
            assert!(!one_statement(&plan), "change {at}");
        }
    }

    #[test]
    fn a_statement_the_store_refused_is_jadpos_mistake() {
        let places = crate::Places::new();
        let host = crate::MemoryHost::new();
        let mut ctx = Ctx::new(&places, &host, crate::Env::default());
        let stopped = refused(
            &mut ctx,
            StoreError::Statement("42883: operator does not exist: text + text".into()),
            0,
        );
        let Interrupt::Fault(fault) = stopped else {
            panic!("a fault");
        };
        assert_eq!(
            fault.kind,
            FaultKind::Defect(
                "a statement Jadpo wrote that the store refused (42883: operator does not exist: text + text)"
                    .into()
            )
        );
    }

    /// A value a column can't hold, or a stored value that isn't one of
    /// its column's, is a fault named by what it is and the rule, never
    /// the value, which may be personal or secret and would reach a log
    /// (chunk 5.5w2), as a `DecodeProblem` names the field and the rule.
    #[test]
    fn a_fault_never_carries_the_value() {
        let secret = "hunter2-correct-horse";
        for (value, ty) in [
            (Value::text(secret), SqlType::Int8),
            (Value::text(secret), SqlType::Uuid),
            (Value::Int(9_876_543_210), SqlType::Int4),
            (Value::Int(9_876_543_210), SqlType::Text),
            (
                Value::record("Card", vec![("number".into(), Value::text(secret))]),
                SqlType::Text,
            ),
            (
                Value::list(vec![Value::text(secret)]),
                SqlType::Int8.array(),
            ),
        ] {
            let why = to_sql(&value, ty).expect_err("refused");
            assert!(
                !why.contains(secret) && !why.contains("9876543210"),
                "{why}"
            );
        }
        let column = Column::Enum {
            ty: "TodoStatus".into(),
            variants: vec!["open".into(), "done".into()],
            stored: Vec::new(),
        };
        let why = from_sql(&SqlValue::Text(secret.into()), &column).expect_err("not a variant");
        assert!(!why.contains(secret), "{why}");
    }

    #[test]
    fn values_and_columns_round_trip() {
        let uuid = Value::uuid("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e");
        let sql = to_sql(&uuid, SqlType::Uuid).unwrap();
        assert_eq!(from_sql(&sql, &Column::Uuid).unwrap(), uuid);
        // Every byte as its two lowercase digits, in its place.
        for n in 0..=u8::MAX {
            let bytes: [u8; 16] = std::array::from_fn(|at| n.wrapping_add(17 * at as u8));
            let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            let groups = [0..4, 4..6, 6..8, 8..10, 10..16].map(|group| hex[group].concat());
            let text = groups.join("-");
            assert_eq!(uuid_text(&bytes), text);
            let Value::Uuid(read) = from_sql(&SqlValue::Uuid(bytes), &Column::Uuid).unwrap() else {
                panic!("a UUID");
            };
            assert_eq!(*read, *text);
        }
        let instant = Value::Instant(1_760_000_000_123);
        let sql = to_sql(&instant, SqlType::Timestamp).unwrap();
        assert_eq!(from_sql(&sql, &Column::Instant).unwrap(), instant);
        let open = Value::variant("TodoStatus", 0, "open", Vec::new());
        let sql = to_sql(&open, SqlType::Text).unwrap();
        let column = Column::Enum {
            ty: "TodoStatus".into(),
            variants: vec!["open".into(), "done".into()],
            stored: Vec::new(),
        };
        assert_eq!(from_sql(&sql, &column).unwrap(), open);
        // A variant renamed `active` is still stored as `open`, the name it
        // was born with (area 5, "What a rename keeps").
        let active = Value::variant("TodoStatus", 0, "active", Vec::new());
        let stored = vec!["open".to_string(), "done".to_string()];
        let sql = born_variant(&active, &stored, SqlType::Text).unwrap();
        assert_eq!(sql, SqlValue::Text("open".into()));
        let renamed = Column::Enum {
            ty: "TodoStatus".into(),
            variants: vec!["active".into(), "done".into()],
            stored,
        };
        assert_eq!(from_sql(&sql, &renamed).unwrap(), active);
        assert!(from_sql(&SqlValue::Text("active".into()), &renamed).is_err());
        assert_eq!(
            to_sql(&Value::list(vec![Value::Int(1)]), SqlType::Int8.array()).unwrap(),
            SqlValue::Array(SqlType::Int8, vec![SqlValue::Int8(1)])
        );
        assert_eq!(
            to_sql(&Value::None, SqlType::Text).unwrap(),
            SqlValue::Null(SqlType::Text)
        );
        assert!(from_sql(&SqlValue::Text("gone".into()), &column).is_err());
    }

    /// A value kept as JSON is as large and as deep as a request's body
    /// may be, and no more, so every kept value reads back (chunk 5.9b):
    /// nested exactly [`JSON_KEPT_DEPTH`] deep it is kept, and read as a
    /// request's body is; one level deeper it is refused, as is one past
    /// [`JSON_KEPT_LIMIT`] bytes, by what it is and never its value.
    #[test]
    fn a_value_kept_as_json_reads_back_within_the_limits() {
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        let deepest = nested(JSON_KEPT_DEPTH);
        assert_eq!(kept_within_limits(&deepest), Ok(()));
        assert!(
            jadpo_value::json::parse(deepest.as_bytes()).is_some(),
            "read back as a request's body is"
        );
        assert_eq!(
            kept_within_limits(&nested(JSON_KEPT_DEPTH + 1)),
            Err(format!(
                "a value kept as JSON nested deeper than {JSON_KEPT_DEPTH} levels"
            ))
        );
        assert!(
            jadpo_value::json::parse(nested(JSON_KEPT_DEPTH + 1).as_bytes()).is_none(),
            "deeper than a request's body is read"
        );
        // Brackets inside text, escaped quotes among them, aren't nesting.
        let text = format!("[\"{}\\\"{}\"]", "[".repeat(200), "{".repeat(200));
        assert!(jadpo_value::json::parse(text.as_bytes()).is_some());
        assert_eq!(kept_within_limits(&text), Ok(()));
        let secret = "hunter2-correct-horse";
        let large = format!("[\"{secret}{}\"]", "x".repeat(JSON_KEPT_LIMIT));
        let why = kept_within_limits(&large).expect_err("too large");
        assert!(!why.contains(secret), "{why}");
        assert_eq!(
            kept_within_limits(&format!("\"{}\"", "x".repeat(JSON_KEPT_LIMIT - 2))),
            Ok(())
        );
    }

    /// `none` is a JSON column's `NULL`, and JSON's own `null` there is a
    /// row written outside Jadpo (chunk 5.9b).
    #[test]
    fn a_json_columns_none_is_its_null() {
        let columns = [Column::Json(0)];
        assert_eq!(
            field_value(
                &[SqlValue::Null(SqlType::Json)],
                &columns,
                0,
                JsonCodecs::NONE
            ),
            Ok(Value::None)
        );
        let why = field_value(
            &[SqlValue::Json("null".into())],
            &columns,
            0,
            JsonCodecs::NONE,
        )
        .expect_err("never written");
        assert!(why.contains("`null`"), "{why}");
    }

    /// What a row kept is read by the encoding it records (chunk 6.8):
    /// this release's, or none, kept before encodings were recorded; a
    /// later release's is never guessed at.
    #[test]
    fn a_row_is_read_by_the_encoding_it_records() {
        assert_eq!(kept_encoding(&encoding_value()), Ok(()));
        assert_eq!(kept_encoding(&SqlValue::Null(SqlType::Int2)), Ok(()));
        assert_eq!(
            kept_encoding(&SqlValue::Int2(1)),
            Ok(()),
            "an earlier one's"
        );
        let later = i16::try_from(jadpo_std::standard::ENCODING + 1).expect("an encoding");
        assert_eq!(
            kept_encoding(&SqlValue::Int2(later)),
            Err(format!(
                "written in encoding {later}, which this release doesn't read"
            ))
        );
        assert!(kept_encoding(&SqlValue::Int2(0)).is_err());
        assert!(kept_encoding(&SqlValue::Text("1".into())).is_err());
    }

    /// A stored value is held to every rule its field has when it is read
    /// (chunk 5.9d), by the field's own validator: one that breaks a rule
    /// is a defect naming the field and the rule, never the value; `none`
    /// and a column with no rules of its own read as they are.
    #[test]
    fn a_stored_value_is_held_to_its_fields_rules() {
        use jadpo_std::types::ValidatorId;
        let stars = jadpo_value::Validator::new(
            Some(jadpo_std::Builtin::Int),
            vec![jadpo_std::Rules {
                min: jadpo_std::Num::parse("1"),
                max: jadpo_std::Num::parse("5"),
                ..jadpo_std::Rules::default()
            }],
        );
        let validators = [stars];
        let json = JsonCodecs {
            codecs: jadpo_value::json::Codecs {
                codecs: &[],
                validators: &validators,
                shapes: &[],
                coder: None,
            },
            types: &[],
        };
        let columns = [Column::Int, Column::Int];
        let held = [
            Some(FieldRules {
                field: "Tool.stars".into(),
                validator: ValidatorId(0),
            }),
            None,
        ];
        let read = |n: i64, at: u32| {
            stored_value(
                &[SqlValue::Int8(n), SqlValue::Int8(n)],
                &columns,
                &held,
                at,
                json,
                None,
            )
        };
        assert_eq!(read(4, 0), Ok(Value::Int(4)));
        let why = read(77, 0).expect_err("past its max");
        assert_eq!(why, "a stored `Tool.stars` that breaks `max: 5`");
        assert!(!why.contains("77"), "{why}");
        assert_eq!(read(77, 1), Ok(Value::Int(77)), "no rules of its own");
        assert_eq!(
            stored_value(
                &[SqlValue::Null(SqlType::Int8)],
                &columns,
                &held,
                0,
                json,
                None
            ),
            Ok(Value::None)
        );
        // A plan's rules always come with its validators.
        let missing = stored_value(
            &[SqlValue::Int8(4)],
            &columns,
            &held,
            0,
            JsonCodecs::NONE,
            None,
        );
        assert!(missing.is_err(), "{missing:?}");
    }
}
