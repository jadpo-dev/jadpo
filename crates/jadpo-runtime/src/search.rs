//! Search in an engine (area 16, "An engine instead of PostgreSQL"; chunk
//! C4): what both executors run for an entity whose words an engine's
//! package keeps.
//!
//! - **Asking.** A query's `matches` asks the engine, through its
//!   package's mapping, for the ids of the records that match, best first,
//!   with the query's equality filters ([`ask`]); the query's statement
//!   then reads those records by `id`, under its policy and lifecycle, as
//!   any read is ([`crate::read`]). In `jadpo dev` and tests the engine's
//!   place is taken by PostgreSQL's own search of the same records
//!   ([`PostgresSearch`]), so nothing leaves the machine.
//! - **Keeping it up to date.** A trigger on the entity's table notes each
//!   record whose kept columns change in `jadpo_search_pending`; the
//!   commit's end ([`take`]) and the tick's sweep ([`sweep`]) turn each
//!   into a `jadpo.SearchChanged` event in the outbox, and its delivery
//!   ([`deliver`]) reads the record as it now is and sends the mapping's
//!   upsert, or its remove once the record is gone, erasure included.

use std::collections::BTreeMap;
use std::rc::Rc;

use jadpo_std::search::{
    CHANGED, EngineCall, EngineInput, EnginePlan, EngineRead, EnginesPlan, FilterValue,
};
use jadpo_value::Value;

use crate::capability::{Answer, Call, Capability, Source};
use crate::outbox::{Delivery, Sealed};
use crate::provider::{Calling, Done, Functions, Site};
use crate::{
    Ctx, Event, Failure, FaultKind, Isolation, LocalFuture, SqlType, SqlValue, StoreError,
};

// --- the engine's place in `jadpo dev` and tests -----------------------------

/// A search connection in `jadpo dev` and tests: its package's own
/// operations answered by `inner`, the package's fake, and the capability
/// answered by PostgreSQL's search of the same records, as area 13's "One
/// fake per capability" says, so no engine is needed to run a test.
pub struct PostgresSearch {
    inner: Rc<dyn Capability>,
}

impl std::fmt::Debug for PostgresSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresSearch").finish_non_exhaustive()
    }
}

impl PostgresSearch {
    pub fn new(inner: Rc<dyn Capability>) -> PostgresSearch {
        PostgresSearch { inner }
    }
}

impl Capability for PostgresSearch {
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        self.inner.call(call)
    }

    fn source(&self) -> Source {
        self.inner.source()
    }

    fn source_of(&self, call: &Call) -> Source {
        self.inner.source_of(call)
    }

    fn script(
        &self,
        connection: &str,
        operation: &str,
        answer: Answer,
        from: crate::Frame,
    ) -> bool {
        self.inner.script(connection, operation, answer, from)
    }

    fn requests(&self, connection: &str, operation: &str) -> Vec<Value> {
        self.inner.requests(connection, operation)
    }

    fn undecodable(&self, call: &Call, answer: &Rc<str>) {
        self.inner.undecodable(call, answer);
    }

    fn searches_on_postgres(&self) -> bool {
        true
    }
}

/// Whether `ctx`'s host searches `connection`'s records on PostgreSQL in
/// the engine's place.
fn on_postgres(ctx: &Ctx<'_>, connection: &str) -> bool {
    ctx.host()
        .capability(connection)
        .is_some_and(Capability::searches_on_postgres)
}

// --- asking ------------------------------------------------------------------

/// Why an engine gave no ids.
#[derive(Debug)]
pub enum Unasked {
    /// What the runtime raises in the query's place: `unavailable`, or
    /// `misconfigured`.
    Failed(Box<Failure>),
    Fault(FaultKind),
}

/// The ids of at most `limit` records matching `read`'s search with
/// `args`, best first, after passing over the `offset` best, from site
/// `site`: the engine's answer, or PostgreSQL's in its place.
pub(crate) async fn ask(
    ctx: &mut Ctx<'_>,
    read: &EngineRead,
    args: &[Value],
    (limit, offset): (i64, i64),
    site: u32,
) -> Result<Vec<[u8; 16]>, Unasked> {
    let started = ctx.started();
    let Some(engine) = started.search().of(&read.entity) else {
        return Err(Unasked::Fault(FaultKind::Defect(
            "a search in an engine the plan doesn't have".into(),
        )));
    };
    let phrase = match crate::read::value_at(
        &jadpo_std::read::Source::Arg {
            index: read.phrase.0,
            path: read.phrase.1.clone(),
        },
        args,
    ) {
        Some(Value::Text(text)) => text.to_string(),
        _ => {
            return Err(Unasked::Fault(FaultKind::Defect(
                "a search phrase that isn't text".into(),
            )));
        }
    };
    let filters: Vec<(String, Option<String>)> = read
        .filters
        .iter()
        .map(|(name, value)| {
            let text = match value {
                FilterValue::Text(text) => Some(text.clone()),
                FilterValue::Param(index, path) => crate::read::value_at(
                    &jadpo_std::read::Source::Arg {
                        index: *index,
                        path: path.clone(),
                    },
                    args,
                )
                .as_ref()
                .and_then(filter_text),
            };
            (name.clone(), text)
        })
        .collect();
    if on_postgres(ctx, &engine.connection) {
        return postgres_ids(ctx, engine, read, &phrase, &filters, (limit, offset)).await;
    }
    let Some(executor) = ctx.executor() else {
        return Err(Unasked::Fault(FaultKind::Defect(
            "a search in an engine with no program to call it from".into(),
        )));
    };
    let given = Given {
        phrase: Some(phrase),
        filters: filters
            .into_iter()
            .filter_map(|(name, text)| Some((name, text?)))
            .collect(),
        limit,
        offset,
        ..Given::default()
    };
    match call(ctx, executor, &engine.query, &given, site).await {
        Done::Value(answer) => Ok(hit_ids(engine, &answer)),
        // The engine refused or couldn't be reached: the search is
        // unavailable, as a store that can't be reached is.
        Done::Failed(failure) if failure.code == crate::misconfigured().code => {
            Err(Unasked::Failed(failure))
        }
        Done::Failed(_) => Err(Unasked::Failed(Box::new(crate::unavailable()))),
        Done::Fault(kind) => Err(Unasked::Fault(kind)),
    }
}

/// A filter's value as the engine is given it: its canonical text, as
/// `text.from` writes it; `None` for `none`, which leaves the filter out.
fn filter_text(value: &Value) -> Option<String> {
    match jadpo_value::standard::from(value) {
        Ok(Value::Text(text)) => Some(text.to_string()),
        _ => None,
    }
}

/// PostgreSQL's search in the engine's place.
async fn postgres_ids(
    ctx: &mut Ctx<'_>,
    engine: &EnginePlan,
    read: &EngineRead,
    phrase: &str,
    filters: &[(String, Option<String>)],
    (limit, offset): (i64, i64),
) -> Result<Vec<[u8; 16]>, Unasked> {
    let mut params = vec![
        SqlValue::Text(jadpo_std::search::phrase(phrase)),
        SqlValue::Int8(limit),
        SqlValue::Int8(offset),
    ];
    for (_, text) in filters {
        params.push(match text {
            Some(text) => SqlValue::Text(text.clone()),
            None => SqlValue::Null(SqlType::Text),
        });
    }
    let rows = match ctx.read_transaction(&engine.store).await {
        Ok(transaction) => transaction.query(&read.on_postgres, &params).await,
        Err(error) => Err(error),
    };
    match rows {
        Ok(rows) => Ok(rows
            .iter()
            .filter_map(|row| match row.first() {
                Some(SqlValue::Text(id)) => crate::http::magic_links::parse_uuid(id),
                _ => None,
            })
            .collect()),
        Err(StoreError::Fault(why)) => Err(Unasked::Fault(FaultKind::Defect(why))),
        Err(_) => Err(Unasked::Failed(Box::new(crate::unavailable()))),
    }
}

/// The ids the query's answer holds, in its order: each hit's at
/// `hit_id`, those that aren't a record's id left out.
fn hit_ids(engine: &EnginePlan, answer: &Value) -> Vec<[u8; 16]> {
    let hits = match at(answer, &engine.hits) {
        Some(Value::List(items)) => items.to_vec(),
        _ => Vec::new(),
    };
    hits.iter()
        .filter_map(|hit| match at(hit, &engine.hit_id) {
            Some(Value::Text(id)) => crate::http::magic_links::parse_uuid(id),
            _ => None,
        })
        .collect()
}

/// The value at `path`, by field names, in `value`.
fn at<'v>(value: &'v Value, path: &[String]) -> Option<&'v Value> {
    path.iter().try_fold(value, |at, name| match at {
        Value::Record(record) => record.get(name),
        _ => None,
    })
}

// --- calling the engine ------------------------------------------------------

/// What the capability gives a mapping's input.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub id: Option<String>,
    /// Each field's text by its name, `None` for one that is `none`.
    pub document: Vec<(String, Option<String>)>,
    pub phrase: Option<String>,
    pub filters: Vec<(String, String)>,
    pub limit: i64,
    pub offset: i64,
}

/// Calls the operation `call` maps with `given`, from site `site`, the
/// package's encoders run by `executor`.
pub(crate) async fn call(
    ctx: &mut Ctx<'_>,
    executor: &dyn crate::Executor,
    call: &EngineCall,
    given: &Given,
    site: u32,
) -> Done {
    let input = match members(ctx, &call.input, given) {
        Ok(members) => Value::record(&call.ty, members),
        Err(failure) => return Done::Failed(failure),
    };
    let whole = crate::provider::whole_site(call.called);
    let calling = Calling {
        plan: executor.plan(),
        site: Site {
            call: &whole,
            functions: &Running(executor),
            at: site,
        },
    };
    crate::provider::call(ctx, calling, Some(input)).await
}

/// The package's functions, run by the executor the search runs in.
struct Running<'e>(&'e dyn crate::Executor);

impl Functions for Running<'_> {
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

/// An input's members from its mapping.
fn members(
    ctx: &Ctx<'_>,
    mapped: &[(String, EngineInput)],
    given: &Given,
) -> Result<Vec<(Rc<str>, Value)>, Box<Failure>> {
    let mut out = Vec::with_capacity(mapped.len());
    for (name, input) in mapped {
        let value = match input {
            EngineInput::Text(text) => Value::text(text),
            EngineInput::Int(n) => Value::Int(*n),
            EngineInput::Bool(flag) => Value::Bool(*flag),
            EngineInput::Setting(at) => match ctx.setting(*at) {
                Some(value) => value.clone(),
                // A setting nothing gives: the connection is misconfigured.
                None => return Err(Box::new(crate::misconfigured())),
            },
            EngineInput::Id => Value::text(given.id.as_deref().unwrap_or_default()),
            EngineInput::Document => Value::map(
                given
                    .document
                    .iter()
                    .map(|(field, text)| {
                        (
                            Value::text(field),
                            text.as_deref().map_or(Value::None, Value::text),
                        )
                    })
                    .collect(),
            ),
            EngineInput::Phrase => Value::text(given.phrase.as_deref().unwrap_or_default()),
            EngineInput::Filters => Value::map(
                given
                    .filters
                    .iter()
                    .map(|(field, text)| (Value::text(field), Value::text(text)))
                    .collect(),
            ),
            EngineInput::Limit => Value::Int(given.limit),
            EngineInput::Offset => Value::Int(given.offset),
            EngineInput::Object { ty, members: inner } => {
                Value::record(ty, members(ctx, inner, given)?)
            }
        };
        out.push((Rc::from(name.as_str()), value));
    }
    Ok(out)
}

// --- keeping the engine up to date -------------------------------------------

/// The value a [`CHANGED`] event holds: the entity's born name and the
/// record's `id`.
fn changed_value(born: &str, id: &str) -> Value {
    Value::record(
        CHANGED,
        vec![
            (Rc::from("entity"), Value::text(born)),
            (Rc::from("id"), Value::text(id)),
        ],
    )
}

/// The value a [`CHANGED`] event's payload, the runtime's own JSON, holds.
pub(crate) fn read_payload(payload: &str) -> Result<Value, String> {
    let Ok(serde_json::Value::Object(object)) = serde_json::from_str::<serde_json::Value>(payload)
    else {
        return Err("not a searched record's payload".to_string());
    };
    let field = |name: &str| object.get(name).and_then(serde_json::Value::as_str);
    match (field("entity"), field("id")) {
        (Some(born), Some(id)) if crate::http::magic_links::parse_uuid(id).is_some() => {
            Ok(changed_value(born, id))
        }
        _ => Err("not a searched record's payload".to_string()),
    }
}

/// The events for the records `rows` names, each `(born, id)` as text, in
/// order: each handed to its entity's subscriber.
fn events(engines: &EnginesPlan, rows: Vec<crate::Row>) -> Vec<Event> {
    let mut named: Vec<(String, String)> = rows
        .into_iter()
        .filter_map(|row| match (row.first(), row.get(1)) {
            (Some(SqlValue::Text(born)), Some(SqlValue::Text(id))) => {
                Some((born.clone(), id.clone()))
            }
            _ => None,
        })
        .collect();
    named.sort();
    named
        .into_iter()
        .filter_map(|(born, id)| {
            let engine = engines.born(&born)?;
            Some(Event {
                key: CHANGED.to_string(),
                value: changed_value(&born, &id),
                payload: serde_json::json!({ "entity": born, "id": id }).to_string(),
                subscribers: vec![jadpo_std::search::subscriber(&engine.entity)],
            })
        })
        .collect()
}

/// The records a commit's writes noted for an engine in `transaction`, and
/// any an earlier statement left, each made an event for the outbox in the
/// same commit.
pub(crate) async fn take(
    transaction: &mut dyn crate::Transaction,
    engines: &EnginesPlan,
) -> Result<Vec<Event>, StoreError> {
    let rows = transaction
        .query(jadpo_std::search::TAKE_PENDING, &[])
        .await?;
    Ok(events(engines, rows))
}

/// What the tick's sweep did.
#[derive(Default)]
pub struct Sweep {
    /// The deliveries of the events it kept, to make within the tick.
    pub deferred: Vec<crate::runner::Deferred>,
    pub problems: Vec<(String, StoreError)>,
    /// How many records it set out to keep in their engines.
    pub due: u64,
}

impl std::fmt::Debug for Sweep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sweep")
            .field("due", &self.due)
            .finish_non_exhaustive()
    }
}

/// The tick's sweep of each store keeping records searched in an engine,
/// at `now`: the records a statement outside an action noted (a purge, a
/// person's erasure in another store), at most [`jadpo_std::search::SWEEP`]
/// a store, each made an event in one transaction.
pub async fn sweep(
    executor: &dyn crate::Executor,
    budget: &crate::budget::Budget<'_>,
    now: i64,
) -> Sweep {
    let mut out = Sweep::default();
    let Some(events) = executor.plan().events() else {
        return out;
    };
    let host = budget.host();
    for store in events.plan.search.stores() {
        if budget.spent() {
            break;
        }
        let mut ctx = crate::receiving::system_ctx(executor, host, now);
        match sweeping(&mut ctx, &events.plan.search, store, now).await {
            Ok(deliveries) => {
                out.due += deliveries.len() as u64;
                if !deliveries.is_empty() {
                    out.deferred
                        .push(crate::runner::Deferred::Deliveries(deliveries));
                }
            }
            Err(error) => out.problems.push((store.to_string(), error)),
        }
    }
    out
}

/// One store's sweep.
async fn sweeping(
    ctx: &mut Ctx<'_>,
    engines: &EnginesPlan,
    store: &str,
    now: i64,
) -> Result<Vec<Delivery>, StoreError> {
    let database = ctx
        .capabilities()
        .database(store)
        .ok_or_else(|| StoreError::Fault(format!("no store called `{store}`")))?;
    let mut transaction = database.begin_at(Isolation::ReadCommitted).await?;
    let found = match take(transaction.as_mut(), engines).await {
        Ok(found) => found,
        Err(error) => {
            let _ = transaction.rollback().await;
            return Err(error);
        }
    };
    if found.is_empty() {
        transaction.rollback().await?;
        return Ok(Vec::new());
    }
    let mut sealed = Sealed {
        outbox: Vec::with_capacity(found.len()),
        deliveries: Vec::with_capacity(found.len()),
    };
    for event in found {
        let (Some(outbox), Some(delivery)) = (ctx.new_id(), ctx.new_id()) else {
            let _ = transaction.rollback().await;
            return Err(StoreError::Fault(
                "no random bytes for an event's identity".into(),
            ));
        };
        for subscriber in &event.subscribers {
            sealed.deliveries.push(Delivery {
                store: store.to_string(),
                id: delivery,
                outbox,
                subscriber: subscriber.clone(),
                event: event.key.clone(),
                value: event.value.clone(),
                emitted_at: now,
                trace: None,
                depth: 0,
            });
        }
        sealed.outbox.push((outbox, event.key, event.payload));
    }
    if let Err(error) = crate::outbox::write(transaction.as_mut(), &sealed, now, None, 0).await {
        let _ = transaction.rollback().await;
        return Err(error);
    }
    transaction.commit().await?;
    Ok(sealed.deliveries)
}

/// How a delivery to keep a record in its engine ended.
#[derive(Debug)]
pub enum Kept {
    /// The engine holds the record as it is, or no longer holds it.
    Done,
    /// What the runtime raises in its place.
    Failed(Box<Failure>),
    Fault(FaultKind),
}

/// Keeps the record `value` names, of entity `entity`, in its engine as it
/// now is, or takes it out once it is gone: a repeat sends the same again.
pub async fn deliver(
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    entity: &str,
    value: &Value,
) -> Kept {
    let started = ctx.started();
    let Some(engine) = started.search().of(entity) else {
        return Kept::Fault(FaultKind::Defect(
            "a searched record of an entity the plan doesn't search in an engine".into(),
        ));
    };
    let id = match value {
        Value::Record(record) => match record.get("id") {
            Some(Value::Text(id)) => crate::http::magic_links::parse_uuid(id),
            _ => None,
        },
        _ => None,
    };
    let Some(id) = id else {
        return Kept::Fault(FaultKind::Defect(
            "a searched record's event that names no record".into(),
        ));
    };
    // PostgreSQL's search reads the record's own row: nothing to send.
    if on_postgres(ctx, &engine.connection) {
        return Kept::Done;
    }
    match keep(executor, ctx, engine, id).await {
        Ok(_) => Kept::Done,
        Err(kept) => kept,
    }
}

/// What keeping a record in its engine sent last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// Its document, as the record now is.
    Kept,
    /// Its removal: the record is gone, or went while its document was
    /// out.
    TakenOut,
}

/// How many times a record's document is sent before the engine is left
/// to the delivery its next change makes: each send after the first is
/// for a change, an erasure among them, that committed while the one
/// before was out.
pub const KEEP_ROUNDS: usize = 3;

/// The document of record `id` as `engine` is given it, each field's text
/// by name; `None` once the record is gone.
async fn document(
    database: &dyn crate::Database,
    engine: &EnginePlan,
    id: [u8; 16],
) -> Result<Option<Vec<(String, Option<String>)>>, Kept> {
    let rows = database
        .query_once(&engine.read, &[SqlValue::Uuid(id)])
        .await
        .map_err(|_| Kept::Failed(Box::new(crate::unavailable())))?;
    Ok(rows.first().map(|row| {
        engine
            .fields
            .iter()
            .enumerate()
            .map(|(at, (name, _))| {
                let text = match row.get(at) {
                    Some(SqlValue::Text(text)) => Some(text.clone()),
                    _ => None,
                };
                (name.clone(), text)
            })
            .collect()
    }))
}

/// Keeps record `id` of `engine`'s entity in its engine as it now is, or
/// takes it out once it is gone (area 16, "Kept up to date after commit";
/// chunks C4 and C4b), and reads it again once the engine has answered:
/// a record that changed while its document was out, or went, an erasure
/// among them, is sent again, so the engine never keeps a document the
/// record no longer has. What it sent last; a failure or a fault as `Err`,
/// never [`Kept::Done`].
pub async fn keep(
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    engine: &EnginePlan,
    id: [u8; 16],
) -> Result<Sent, Kept> {
    let Some(database) = ctx.capabilities().database(&engine.store) else {
        return Err(Kept::Failed(Box::new(crate::unavailable())));
    };
    let text = crate::read::uuid_text(&id);
    let mut now = document(database, engine, id).await?;
    let mut sent = Sent::Kept;
    for _ in 0..KEEP_ROUNDS {
        let (operation, given) = match &now {
            Some(document) => (
                &engine.upsert,
                Given {
                    id: Some(text.clone()),
                    document: document.clone(),
                    ..Given::default()
                },
            ),
            None => (
                &engine.remove,
                Given {
                    id: Some(text.clone()),
                    ..Given::default()
                },
            ),
        };
        let removing = now.is_none();
        match call(ctx, executor, operation, &given, 0).await {
            Done::Value(_) => {}
            // The engine held no such record: it is removed already.
            Done::Failed(failure) if removing && engine.gone.contains(&failure.code) => {}
            Done::Failed(failure) => return Err(Kept::Failed(failure)),
            Done::Fault(kind) => return Err(Kept::Fault(kind)),
        }
        sent = if removing { Sent::TakenOut } else { Sent::Kept };
        let Some(database) = ctx.capabilities().database(&engine.store) else {
            return Err(Kept::Failed(Box::new(crate::unavailable())));
        };
        let after = document(database, engine, id).await?;
        if after == now {
            return Ok(sent);
        }
        now = after;
    }
    Ok(sent)
}

/// The document of record `id` of `engine`'s entity as its engine is
/// given it, and the call that keeps it: what `jadpo package conform
/// <package> search` asks (chunk C4).
pub async fn upsert(
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    engine: &EnginePlan,
    id: &str,
    document: &BTreeMap<String, Option<String>>,
) -> Done {
    let given = Given {
        id: Some(id.to_string()),
        document: document
            .iter()
            .map(|(name, text)| (name.clone(), text.clone()))
            .collect(),
        ..Given::default()
    };
    call(ctx, executor, &engine.upsert, &given, 0).await
}

/// Takes record `id` out of `engine`: whether it did, or the engine held no
/// such record; what `jadpo package conform <package> search` asks.
pub async fn remove(
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    engine: &EnginePlan,
    id: &str,
) -> Done {
    let given = Given {
        id: Some(id.to_string()),
        ..Given::default()
    };
    call(ctx, executor, &engine.remove, &given, 0).await
}

/// The ids `engine`'s query answers `phrase` with, with `filters`, best
/// first, as text: what `jadpo package conform <package> search` asks.
pub async fn query(
    executor: &dyn crate::Executor,
    ctx: &mut Ctx<'_>,
    engine: &EnginePlan,
    phrase: &str,
    filters: &[(String, String)],
    (limit, offset): (i64, i64),
) -> Result<Vec<String>, Done> {
    let given = Given {
        phrase: Some(phrase.to_string()),
        filters: filters.to_vec(),
        limit,
        offset,
        ..Given::default()
    };
    match call(ctx, executor, &engine.query, &given, 0).await {
        Done::Value(answer) => Ok(hit_ids(engine, &answer)
            .iter()
            .map(crate::read::uuid_text)
            .collect()),
        other => Err(other),
    }
}
