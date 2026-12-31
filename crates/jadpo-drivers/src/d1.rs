//! The D1 driver (area 5, "Actions on D1"; chunks Q20 and Q20b): a store on
//! Cloudflare's D1, SQLite, through a [`Client`] the host gives. On
//! Workers that is the D1 binding the Wrangler file names; off Cloudflare,
//! on a developer's machine and in tests, workerd's own local D1, reached
//! over HTTP ([`Http`]), so the same SQL runs on the same SQLite.
//!
//! Each statement the runtime sends is PostgreSQL's text as Jadpo writes
//! it, translated once for SQLite ([`jadpo_std::sqlite::translate`]); its
//! parameters are written as a D1 column holds them and each column it
//! gives back read as the type the statement's table, parameter or
//! expression says ([`jadpo_std::sqlite::value`]).
//!
//! D1 has no interactive transaction, so a transaction here sends each
//! read as it comes and holds each write for its commit, which sends them
//! all, Jadpo's own bookkeeping among them, as one batch: D1 runs a batch
//! as one transaction (chunk Q20b; see [`D1Transaction`]). A migration's
//! SQL, written for SQLite, goes as one batch with its record, so it
//! commits whole.
//!
//! A refusal names the constraint as PostgreSQL would: SQLite's
//! `UNIQUE constraint failed: user.authentication_subject` is the unique
//! constraint on those columns, a `CHECK` constraint is named by SQLite
//! itself, and a foreign key, which SQLite doesn't name, is the one the
//! write could have broken when there is only one.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jadpo_runtime::{Database, LocalFuture, Row, SqlValue, StoreError, Transaction, Unwritten};
use jadpo_std::sqlite::value::{self, Stored};
use jadpo_std::sqlite::{Preview, Source, Statement, Tables};
use jadpo_std::{Isolation, SqlType};

/// One statement, its parameters written as D1 holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub sql: String,
    pub params: Vec<Stored>,
    /// Whether it gives back rows, read as arrays in its columns' order;
    /// otherwise only how many rows it changed is read.
    pub rows: bool,
}

/// What a statement gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ran {
    pub rows: Vec<Vec<Stored>>,
    /// How many rows it changed.
    pub changes: u64,
}

/// Why D1 didn't run a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum D1Error {
    /// D1 ran it and SQLite refused it, with SQLite's message.
    Refused(String),
    /// D1 couldn't be reached, or was too busy to run it.
    Unavailable(String),
}

/// How a host reaches one D1 database.
pub trait Client {
    /// Runs one statement on its own.
    fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>>;

    /// Runs `queries` as one batch: in order, as one transaction, rolled
    /// back whole when any is refused.
    fn batch<'a>(&'a self, queries: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>>;
}

/// A D1 database, the store of one connection with `driver: Driver.d1`.
#[derive(Clone)]
pub struct D1 {
    inner: Rc<Inner>,
}

struct Inner {
    client: Rc<dyn Client>,
    tables: Tables,
    /// Each statement's translation, by its PostgreSQL text.
    translated: RefCell<HashMap<String, Rc<Statement>>>,
}

impl std::fmt::Debug for D1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("D1")
            .field("tables", &self.inner.tables.tables.len())
            .finish()
    }
}

impl D1 {
    /// The database `client` reaches, holding `tables` (the store's, from
    /// the plan) and the runtime's own bookkeeping.
    pub fn new(client: Rc<dyn Client>, tables: Tables) -> D1 {
        D1 {
            inner: Rc::new(Inner {
                client,
                tables: tables.with_runtime(),
                translated: RefCell::new(HashMap::new()),
            }),
        }
    }
}

impl Database for D1 {
    fn begin_at(
        &self,
        _isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let inner = self.inner.clone();
        Box::pin(
            async move { Ok(Box::new(D1Transaction::new(inner, true)) as Box<dyn Transaction>) },
        )
    }

    /// A transaction that only reads holds no row versions.
    fn begin_read_only(
        &self,
        _isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let inner = self.inner.clone();
        Box::pin(
            async move { Ok(Box::new(D1Transaction::new(inner, false)) as Box<dyn Transaction>) },
        )
    }

    /// A fixture's writes are sent as they come, each committed on its
    /// own: it sets up a test's database, and nothing runs beside it.
    fn begin_each_alone(
        &self,
        _isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let mut transaction = D1Transaction::new(inner, true);
            transaction.alone = true;
            Ok(Box::new(transaction) as Box<dyn Transaction>)
        })
    }

    fn speaks_sqlite(&self) -> bool {
        true
    }

    /// One batch, which D1 keeps whole or not at all.
    fn write_all<'a>(
        &'a self,
        writes: &'a [(&'a str, Vec<SqlValue>)],
    ) -> LocalFuture<'a, Result<(), Unwritten>> {
        Box::pin(async move {
            let nothing = |error| Unwritten {
                error,
                perhaps: false,
            };
            let mut batch = Vec::with_capacity(writes.len());
            for (sql, params) in writes {
                batch.push(Query {
                    sql: self.inner.statement(sql).map_err(nothing)?.sql.clone(),
                    params: bind(params).map_err(nothing)?,
                    rows: false,
                });
            }
            let sent = self.inner.client.batch(&batch).await;
            sent.map_err(|error| match error {
                D1Error::Refused(message) => nothing(StoreError::Statement(message)),
                D1Error::Unavailable(_) => Unwritten {
                    error: StoreError::Unavailable,
                    perhaps: true,
                },
            })
        })
    }

    /// One statement on its own commits on its own, as D1 runs it: sent
    /// now, read or write, with nothing held for a batch.
    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let statement = self.inner.statement(sql)?;
            if statement.sql.is_empty() {
                return Ok(Vec::new());
            }
            let bound = bind(params)?;
            Ok(self.inner.send(&statement, &bound, params).await?.0)
        })
    }
}

/// A transaction on D1 (area 5, "Actions on D1"; chunk Q20b). D1 has no
/// interactive transaction, so a read is sent as it comes, and each write
/// is held for the commit, which sends them all as one batch: D1 runs a
/// batch in order as one transaction, rolled back whole when a statement
/// in it fails.
///
/// What a held write gives back, and how many rows it changes, is read
/// first, by its preview ([`jadpo_std::sqlite::preview`]): the rows it
/// would change with what its `RETURNING` would give, and what it would
/// break, a refusal given back now as PostgreSQL would give it. In the
/// batch each write follows a guard that reads its preview again and fails
/// the batch unless the database is as it was read, so a write whose rows,
/// values or refusals changed in between never commits: that is a
/// concurrent change, and the action runs again.
///
/// A row an action loads is read with its version
/// ([`Transaction::query_loading`]), and a write to it holds it to that
/// version: one that has moved since is a concurrent change at once.
struct D1Transaction {
    inner: Rc<Inner>,
    /// Whether it may write, and so keeps the versions of what it loads.
    writes: bool,
    /// Whether each write is sent as it comes, a fixture's.
    alone: bool,
    /// The writes held for the commit, each with its guard.
    queued: Vec<Queued>,
    /// What `queued` and `written` held at each savepoint.
    savepoints: Vec<(usize, HashSet<(String, String)>)>,
    /// The version each row of an entity's table was first loaded at, by
    /// table and `id`.
    read: HashMap<(String, String), i64>,
    /// The rows a held write changes, by table and `id`.
    written: HashSet<(String, String)>,
    /// The number the next held write's guard names.
    marker: usize,
}

/// A write held for the commit.
struct Queued {
    marker: usize,
    /// The table it changes, if it changes a row.
    table: Option<String>,
    /// Its guard, the preview read again, and the write itself, if it
    /// changes a row, with the steps taken apart from it after it
    /// ([`jadpo_std::sqlite::Apart`]).
    guard: Query,
    write: Vec<Query>,
    /// Its preview with its fingerprint, to read again when its guard
    /// fails, and the fingerprint it gave.
    preview: Query,
    fingerprint: String,
    /// The ids of the rows it adds, an insert's.
    inserted: Vec<String>,
}

impl D1Transaction {
    fn new(inner: Rc<Inner>, writes: bool) -> D1Transaction {
        D1Transaction {
            inner,
            writes,
            alone: false,
            queued: Vec::new(),
            savepoints: Vec::new(),
            read: HashMap::new(),
            written: HashSet::new(),
            marker: 0,
        }
    }

    /// The ids of the rows its held inserts add, by table, as JSON: what
    /// a later write's preview counts as there ([`Preview::held`]).
    fn held(&self) -> Stored {
        let mut held = serde_json::Map::new();
        for queued in &self.queued {
            if let (Some(table), false) = (&queued.table, queued.inserted.is_empty()) {
                let ids = held
                    .entry(table.clone())
                    .or_insert_with(|| serde_json::Value::Array(Vec::new()));
                if let serde_json::Value::Array(ids) = ids {
                    ids.extend(
                        queued
                            .inserted
                            .iter()
                            .cloned()
                            .map(serde_json::Value::String),
                    );
                }
            }
        }
        Stored::Text(serde_json::Value::Object(held).to_string())
    }

    /// The tables its held writes change.
    fn tables_written(&self) -> HashSet<&str> {
        self.queued
            .iter()
            .filter_map(|q| q.table.as_deref())
            .collect()
    }

    /// Runs `sql`: a read now, a write held for the commit.
    async fn run(&mut self, sql: &str, params: &[SqlValue]) -> Result<(Vec<Row>, u64), StoreError> {
        let statement = self.inner.statement(sql)?;
        if statement.sql.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let bound = bind(params)?;
        let Some(table) = statement.writes.clone() else {
            self.reads_before_writes(&statement)?;
            return self.inner.send(&statement, &bound, params).await;
        };
        if self.alone {
            return self.inner.send(&statement, &bound, params).await;
        }
        self.hold(&statement, &table, bound, params).await
    }

    /// A read after a write of the same table would read what the batch
    /// hasn't written yet (area 5: an action's reads come first).
    fn reads_before_writes(&self, statement: &Statement) -> Result<(), StoreError> {
        for table in self.tables_written() {
            if statement.sql.contains(&jadpo_std::sqlite::quoted(table)) {
                return Err(StoreError::Fault(format!(
                    "an action on D1 read `{table}` after writing it: its writes are sent at its end, so its reads come first"
                )));
            }
        }
        Ok(())
    }

    /// Reads what the write `statement` would do and holds it for the
    /// commit, giving back what it would give.
    async fn hold(
        &mut self,
        statement: &Statement,
        table: &str,
        bound: Vec<Stored>,
        params: &[SqlValue],
    ) -> Result<(Vec<Row>, u64), StoreError> {
        let preview = match &statement.preview {
            Some(Ok(preview)) => preview,
            Some(Err(why)) => {
                return Err(StoreError::Fault(format!(
                    "D1 can't send this write with an action's others: {why}"
                )));
            }
            None => return Err(StoreError::Fault("a write with no preview".into())),
        };
        let mut previewed = bound.clone();
        if preview.held {
            previewed.push(self.held());
        }
        let read = Query {
            sql: preview.sql(),
            params: previewed.clone(),
            rows: true,
        };
        let ran = self
            .inner
            .client
            .run(&read)
            .await
            .map_err(|error| classify(error, statement, &self.inner.tables))?;
        let fingerprint = ran
            .rows
            .first()
            .and_then(|row| row.last())
            .and_then(|last| match last {
                Stored::Text(text) => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_else(|| Preview::NONE.to_string());
        let flags_at = preview.returning + usize::from(preview.id) + usize::from(preview.version);
        let truthy =
            |row: &[Stored], at: usize| matches!(row.get(at), Some(Stored::Integer(n)) if *n != 0);
        // What it would break, as PostgreSQL would refuse it.
        for (place, constraint) in preview.refusals.iter().enumerate() {
            if ran.rows.iter().any(|row| {
                truthy(row, flags_at + place)
                    && !(preview.skips && truthy(row, flags_at + preview.refusals.len()))
            }) {
                return Err(StoreError::Conflict {
                    constraint: constraint.clone(),
                });
            }
        }
        let mut rows = Vec::new();
        let mut written = Vec::new();
        for row in &ran.rows {
            if preview.skips && truthy(row, flags_at + preview.refusals.len()) {
                continue;
            }
            if preview.id {
                let id = match row.get(preview.returning) {
                    Some(Stored::Text(id)) => id.clone(),
                    _ => return Err(StoreError::Fault("a preview's row with no id".into())),
                };
                let key = (table.to_string(), id);
                if self.written.contains(&key) || written.contains(&key) {
                    return Err(StoreError::Fault(format!(
                        "an action on D1 wrote a row of `{table}` twice: its writes are sent at its end, so each reads the database as it was before any of them"
                    )));
                }
                if preview.version {
                    let found = match row.get(preview.returning + 1) {
                        Some(Stored::Integer(version)) => *version,
                        _ => {
                            return Err(StoreError::Fault(
                                "a preview's row with no version".into(),
                            ));
                        }
                    };
                    if self.read.get(&key).is_some_and(|loaded| *loaded != found) {
                        return Err(StoreError::ConcurrentChange);
                    }
                }
                written.push(key);
            }
            rows.push(read_row(
                row.iter().take(preview.returning).cloned().collect(),
                &statement.columns,
                params,
            )?);
        }
        let changes = u64::try_from(rows.len()).unwrap_or(u64::MAX);
        let mut steps = Vec::new();
        if changes > 0 {
            steps.push(Query {
                sql: statement.sql.clone(),
                params: bound.clone(),
                rows: false,
            });
            if let Some(apart) = &statement.apart {
                let ids: Vec<String> = written.iter().map(|(_, id)| id.clone()).collect();
                steps.extend(self.apart(apart, &bound, ids).await?);
            }
        }
        let marker = self.marker;
        self.marker += 1;
        let mut guarded = previewed;
        guarded.push(Stored::Text(fingerprint.clone()));
        let inserted = if preview.inserts {
            written.iter().map(|(_, id)| id.clone()).collect()
        } else {
            Vec::new()
        };
        self.queued.push(Queued {
            marker,
            // A write that changes nothing is held only by its guard, and
            // its table may still be read.
            table: (changes > 0).then(|| table.to_string()),
            guard: Query {
                sql: preview.guard(marker),
                params: guarded,
                rows: false,
            },
            write: steps,
            preview: read,
            fingerprint,
            inserted,
        });
        self.written.extend(written);
        Ok((rows, changes))
    }

    /// The steps after a delete that goes with what it removes, each
    /// reading the `id`s of the records it deletes, `deleted`, and of
    /// those it reaches through their references, found now from them
    /// (chunk Q20e).
    async fn apart(
        &self,
        apart: &jadpo_std::sqlite::Apart,
        bound: &[Stored],
        deleted: Vec<String>,
    ) -> Result<Vec<Query>, StoreError> {
        let mut params: Vec<Stored> = bound.to_vec();
        params.resize(apart.first - 1, Stored::Null);
        let mut sets = vec![Vec::new(); apart.entities];
        if let Some(first) = sets.first_mut() {
            *first = deleted.clone();
        }
        if let Some(reached) = &apart.reached {
            let mut read = params.clone();
            read.push(Stored::Text(serde_json::json!(deleted).to_string()));
            let ran = self
                .inner
                .client
                .run(&Query {
                    sql: reached.clone(),
                    params: read,
                    rows: true,
                })
                .await
                .map_err(|error| match error {
                    D1Error::Unavailable(_) => StoreError::Unavailable,
                    D1Error::Refused(why) => StoreError::Fault(why),
                })?;
            for row in ran.rows {
                if let [Stored::Integer(entity), Stored::Text(id)] = row.as_slice()
                    && let Some(set) = usize::try_from(*entity).ok().and_then(|e| sets.get_mut(e))
                    && *entity > 0
                    && !set.contains(id)
                {
                    set.push(id.clone());
                }
            }
        }
        params.extend(
            sets.iter()
                .map(|ids| Stored::Text(serde_json::json!(ids).to_string())),
        );
        Ok(apart
            .then
            .iter()
            .map(|sql| Query {
                sql: sql.clone(),
                params: params.clone(),
                rows: false,
            })
            .collect())
    }

    /// A read that loads rows of `table`, their `id` its column `id`, each
    /// row's version read in the same statement and kept, the first time
    /// it is loaded, for the writes after it.
    async fn load(
        &mut self,
        sql: &str,
        params: &[SqlValue],
        table: &str,
        id: u32,
    ) -> Result<Vec<Row>, StoreError> {
        let statement = self.inner.statement(sql)?;
        let versioned = self.inner.tables.table(table).is_some_and(|t| t.versioned);
        if !self.writes
            || self.alone
            || !versioned
            || statement.sql.is_empty()
            || statement.writes.is_some()
        {
            return Ok(self.run(sql, params).await?.0);
        }
        self.reads_before_writes(&statement)?;
        let width = statement.columns.len();
        let names: Vec<String> = (1..=width).map(|n| format!("\"jadpo_{n}\"")).collect();
        let loading = Statement {
            sql: format!(
                "WITH \"jadpo_loaded\"({}) AS ({}) SELECT {}, (SELECT {} FROM {} WHERE \"id\" = \"jadpo_loaded\".\"jadpo_{}\") FROM \"jadpo_loaded\"",
                names.join(", "),
                statement.sql,
                names.join(", "),
                jadpo_std::sqlite::quoted(jadpo_std::sqlite::VERSION),
                jadpo_std::sqlite::quoted(table),
                id + 1
            ),
            columns: {
                let mut columns = statement.columns.clone();
                columns.push(Source::Type(SqlType::Int8));
                columns
            },
            writes: None,
            preview: None,
            apart: None,
        };
        let bound = bind(params)?;
        let (mut rows, _) = self.inner.send(&loading, &bound, params).await?;
        for row in &mut rows {
            let version = row.pop();
            let id = row.get(id as usize);
            if let (Some(SqlValue::Int8(version)), Some(id)) = (version, id) {
                let id = match id {
                    SqlValue::Uuid(bytes) => jadpo_std::sqlite::value::uuid_text(bytes),
                    SqlValue::Text(text) => text.clone(),
                    _ => continue,
                };
                self.read.entry((table.to_string(), id)).or_insert(version);
            }
        }
        Ok(rows)
    }
}

/// `params` as D1 holds them.
fn bind(params: &[SqlValue]) -> Result<Vec<Stored>, StoreError> {
    let mut bound = Vec::with_capacity(params.len());
    for param in params {
        bound.push(
            value::bind(param)
                .map_err(|what| StoreError::Fault(format!("D1 holds no form of {what} yet")))?,
        );
    }
    Ok(bound)
}

/// A row D1 gave back, each column read as the type `columns` says.
fn read_row(
    stored: Vec<Stored>,
    columns: &[Source],
    params: &[SqlValue],
) -> Result<Row, StoreError> {
    let mut row = Vec::with_capacity(stored.len());
    for (at, stored) in stored.into_iter().enumerate() {
        let ty = match columns.get(at) {
            Some(Source::Type(ty)) => Some(*ty),
            Some(Source::Param(n)) => n
                .checked_sub(1)
                .and_then(|at| params.get(at))
                .map(SqlValue::ty),
            Some(Source::Element(n)) => {
                n.checked_sub(1)
                    .and_then(|at| params.get(at))
                    .and_then(|param| match param.ty() {
                        SqlType::Array(inner) => Some(*inner),
                        _ => None,
                    })
            }
            Some(Source::Unknown) | None => None,
        };
        row.push(
            value::read(stored, ty)
                .map_err(|why| StoreError::Fault(format!("D1 gave back {why}")))?,
        );
    }
    Ok(row)
}

impl Inner {
    fn statement(&self, sql: &str) -> Result<Rc<Statement>, StoreError> {
        if let Some(found) = self.translated.borrow().get(sql) {
            return Ok(found.clone());
        }
        let statement = jadpo_std::sqlite::translate(sql, &self.tables)
            .map(Rc::new)
            .map_err(|why| StoreError::Fault(format!("D1 can't run this statement yet: {why}")))?;
        self.translated
            .borrow_mut()
            .insert(sql.to_string(), statement.clone());
        Ok(statement)
    }

    /// Sends `statement` now: its rows, read as their columns' types, and
    /// how many rows it changed.
    async fn send(
        &self,
        statement: &Statement,
        bound: &[Stored],
        params: &[SqlValue],
    ) -> Result<(Vec<Row>, u64), StoreError> {
        if statement.apart.is_some() {
            return Err(StoreError::Fault(
                "D1 deletes a record that signs in, with what goes with it, only in an action's batch".into(),
            ));
        }
        let query = Query {
            sql: statement.sql.clone(),
            params: bound.to_vec(),
            rows: !statement.columns.is_empty(),
        };
        let ran = self
            .client
            .run(&query)
            .await
            .map_err(|error| classify(error, statement, &self.tables))?;
        let mut rows = Vec::with_capacity(ran.rows.len());
        for stored in ran.rows {
            rows.push(read_row(stored, &statement.columns, params)?);
        }
        Ok((rows, ran.changes))
    }
}

/// Said of a batch whose guard failed because of a write before it in the
/// same batch, rather than another request's.
pub const DEPENDENT_WRITES: &str = "an action on D1 made a write that depends on one before it: its writes are sent at its end, so each reads the database as it was before any of them";

impl Transaction for D1Transaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move { Ok(self.run(sql, params).await?.0) })
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async move {
            let (rows, changes) = self.run(sql, params).await?;
            // A statement with rows changes as many as it gives back.
            Ok(changes.max(u64::try_from(rows.len()).unwrap_or(u64::MAX)))
        })
    }

    fn query_loading<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
        table: &'a str,
        id: u32,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move { self.load(sql, params, table, id).await })
    }

    /// A read of what is committed, sent now even of a table a held
    /// write changes: its caller accounts for its own held writes.
    fn query_beside_held<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let statement = self.inner.statement(sql)?;
            if statement.writes.is_some() {
                return Err(StoreError::Fault(
                    "a write sent as a read beside an action's held writes".into(),
                ));
            }
            if statement.sql.is_empty() {
                return Ok(Vec::new());
            }
            let bound = bind(params)?;
            Ok(self.inner.send(&statement, &bound, params).await?.0)
        })
    }

    fn version_read(&self, table: &str, id: &SqlValue) -> Option<String> {
        let id = match id {
            SqlValue::Uuid(bytes) => jadpo_std::sqlite::value::uuid_text(bytes),
            SqlValue::Text(text) => text.clone(),
            _ => return None,
        };
        self.read
            .get(&(table.to_string(), id))
            .map(|version| version.to_string())
    }

    /// SQL written for SQLite, a migration's, as one batch: it commits
    /// whole or not at all.
    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let queries: Vec<Query> = jadpo_std::sqlite::split(sql)
                .into_iter()
                .map(|sql| Query {
                    sql,
                    params: Vec::new(),
                    rows: false,
                })
                .collect();
            if queries.is_empty() {
                return Ok(());
            }
            if !self.queued.is_empty() {
                return Err(StoreError::Fault(
                    "a migration's SQL in a transaction that holds writes".into(),
                ));
            }
            self.inner
                .client
                .batch(&queries)
                .await
                .map_err(|error| match error {
                    D1Error::Refused(message) => StoreError::Statement(message),
                    D1Error::Unavailable(_) => StoreError::Unavailable,
                })
        })
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.savepoints
            .push((self.queued.len(), self.written.clone()));
        Box::pin(async { Ok(()) })
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.savepoints.pop();
        Box::pin(async { Ok(()) })
    }

    /// Nothing held since the savepoint has been sent, so it is let go.
    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        if let Some((held, written)) = self.savepoints.pop() {
            self.queued.truncate(held);
            self.written = written;
        }
        Box::pin(async { Ok(()) })
    }

    /// Sends every held write as one batch, each after its guard.
    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async move {
            if self.queued.is_empty() {
                return Ok(());
            }
            let mut batch = Vec::with_capacity(self.queued.len() * 2);
            for queued in &self.queued {
                batch.push(queued.guard.clone());
                batch.extend(queued.write.clone());
            }
            let message = match self.inner.client.batch(&batch).await {
                Ok(()) => return Ok(()),
                Err(D1Error::Unavailable(_)) => return Err(StoreError::Unavailable),
                Err(D1Error::Refused(message)) => message,
            };
            let Some(failed) = jadpo_std::sqlite::preview::guard_failed(&message)
                .and_then(|marker| self.queued.iter().find(|q| q.marker == marker))
            else {
                return Err(refused_with_others(message, &self.inner.tables));
            };
            // Read on its own, the database is as the write's preview read
            // it: what changed was a write before it in the same batch.
            let now = self.inner.client.run(&failed.preview).await;
            match now {
                Ok(ran)
                    if ran.rows.first().and_then(|row| row.last()).map_or(
                        Preview::NONE.to_string(),
                        |last| match last {
                            Stored::Text(text) => text.clone(),
                            _ => String::new(),
                        },
                    ) == failed.fingerprint =>
                {
                    Err(StoreError::Fault(DEPENDENT_WRITES.into()))
                }
                _ => Err(StoreError::ConcurrentChange),
            }
        })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }
}

/// What a refusal of the batch at a write, rather than its guard, means:
/// a constraint its preview doesn't read, such as a check.
fn refused_with_others(message: String, tables: &Tables) -> StoreError {
    if let Some(name) = after(&message, "CHECK constraint failed: ") {
        return StoreError::Conflict {
            constraint: name.trim().to_string(),
        };
    }
    if [
        "database is locked",
        "SQLITE_BUSY",
        "overloaded",
        "Network connection lost",
    ]
    .iter()
    .any(|busy| message.contains(busy))
    {
        return StoreError::Unavailable;
    }
    let _ = tables;
    StoreError::Statement(message)
}

/// What SQLite's refusal of `statement` means to the runtime.
fn classify(error: D1Error, statement: &Statement, tables: &Tables) -> StoreError {
    let message = match error {
        D1Error::Unavailable(_) => return StoreError::Unavailable,
        D1Error::Refused(message) => message,
    };
    if let Some(columns) = after(&message, "UNIQUE constraint failed: ") {
        // `user.authentication_subject`, or `t.a, t.b`.
        let mut table = None;
        let mut named: Vec<&str> = Vec::new();
        for part in columns.split(", ") {
            if let Some((t, column)) = part.trim().split_once('.') {
                table = Some(t);
                named.push(column);
            }
        }
        let found = table
            .and_then(|table| tables.table(table))
            .and_then(|table| {
                table.unique.iter().find(|constraint| {
                    constraint.columns.len() == named.len()
                        && constraint
                            .columns
                            .iter()
                            .all(|c| named.contains(&c.as_str()))
                })
            });
        return match found {
            Some(constraint) => StoreError::Conflict {
                constraint: constraint.name.clone(),
            },
            None => StoreError::Statement(message),
        };
    }
    if let Some(name) = after(&message, "CHECK constraint failed: ") {
        return StoreError::Conflict {
            constraint: name.trim().to_string(),
        };
    }
    if message.contains("FOREIGN KEY constraint failed") {
        let Some(written) = statement.writes.as_deref() else {
            return StoreError::Statement(message);
        };
        let deletes = statement.sql.trim_start().starts_with("DELETE");
        // A row written that refers to none, or a row removed that others
        // refer to.
        let candidates: Vec<&str> = tables
            .tables
            .iter()
            .flat_map(|table| {
                table
                    .references
                    .iter()
                    .filter(move |reference| {
                        if deletes {
                            reference.table.as_deref() == Some(written)
                        } else {
                            table.name == written
                        }
                    })
                    .map(|reference| reference.name.as_str())
            })
            .collect();
        return match candidates.as_slice() {
            [only] => StoreError::Conflict {
                constraint: (*only).to_string(),
            },
            _ => StoreError::Fault(format!(
                "D1 refused a foreign key without naming it, and `{written}` has {} it could be",
                candidates.len()
            )),
        };
    }
    if [
        "database is locked",
        "SQLITE_BUSY",
        "overloaded",
        "Network connection lost",
    ]
    .iter()
    .any(|busy| message.contains(busy))
    {
        return StoreError::Unavailable;
    }
    StoreError::Statement(message)
}

/// What follows `prefix` in `message`, up to SQLite's code (`: SQLITE_…`).
fn after<'m>(message: &'m str, prefix: &str) -> Option<&'m str> {
    let (_, rest) = message.split_once(prefix)?;
    Some(rest.split(": SQLITE_").next().unwrap_or(rest))
}

/// A D1 database reached over HTTP, as workerd's local D1 serves one off
/// Cloudflare: each statement posted to
/// `<url>/query?resultsFormat=ROWS_AND_COLUMNS` as D1's own binding posts
/// it for `raw()`, `{ "sql", "params" }`, or a list of them for a batch, and the
/// answer each one's `{ "success", "results": { "columns", "rows" },
/// "meta": { "changes" } }`.
#[derive(Clone)]
pub struct Http {
    fetch: Rc<dyn crate::package::Fetch>,
    url: String,
}

impl std::fmt::Debug for Http {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Http").field("url", &self.url).finish()
    }
}

/// How long a statement on the local D1 waits for its answer.
const TIMEOUT_MS: u64 = 30_000;

impl Http {
    /// The database at `url`, `http://127.0.0.1:<port>/<database>`.
    pub fn new(fetch: Rc<dyn crate::package::Fetch>, url: impl Into<String>) -> Http {
        Http {
            fetch,
            url: url.into(),
        }
    }

    async fn post(&self, body: serde_json::Value) -> Result<Vec<serde_json::Value>, D1Error> {
        let request = jadpo_runtime::provider::Request {
            method: jadpo_std::HttpMethod::Post,
            url: format!(
                "{}/query?resultsFormat=ROWS_AND_COLUMNS",
                self.url.trim_end_matches('/')
            ),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(body.to_string()),
            raw_body: None,
            timeout_ms: TIMEOUT_MS,
            reading: Default::default(),
            repeatable: false,
            answered: Default::default(),
        };
        let response = self
            .fetch
            .fetch(&request)
            .await
            .map_err(|error| D1Error::Unavailable(format!("{error:?}")))?;
        let answer: serde_json::Value = serde_json::from_slice(&response.body).map_err(|_| {
            D1Error::Unavailable(format!("D1 answered {} with no JSON", response.status))
        })?;
        if let Some(error) = answer.get("error").and_then(|e| e.as_str()) {
            return Err(D1Error::Refused(error.to_string()));
        }
        match answer {
            serde_json::Value::Array(results) => Ok(results),
            _ => Err(D1Error::Unavailable(format!(
                "D1 answered {} with no results",
                response.status
            ))),
        }
    }
}

fn json_query(query: &Query) -> serde_json::Value {
    let params: Vec<serde_json::Value> = query
        .params
        .iter()
        .map(|param| match param {
            Stored::Null => serde_json::Value::Null,
            // A JavaScript number holds a whole number exactly only up to
            // 2^53; a larger one goes as text, which an `INTEGER` column
            // takes as the number it writes.
            Stored::Integer(n) if n.unsigned_abs() > (1 << 53) => {
                serde_json::Value::String(n.to_string())
            }
            Stored::Integer(n) => serde_json::Value::from(*n),
            Stored::Real(f) => serde_json::Value::from(*f),
            Stored::Text(text) => serde_json::Value::String(text.clone()),
            Stored::Blob(bytes) => serde_json::Value::Array(
                bytes.iter().map(|b| serde_json::Value::from(*b)).collect(),
            ),
        })
        .collect();
    serde_json::json!({ "sql": query.sql, "params": params })
}

/// A value of a row D1 gave back as JSON.
pub fn stored_from_json(value: &serde_json::Value) -> Stored {
    match value {
        serde_json::Value::Null => Stored::Null,
        serde_json::Value::Bool(b) => Stored::Integer(i64::from(*b)),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(n) => Stored::Integer(n),
            None => Stored::Real(n.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(text) => Stored::Text(text.clone()),
        serde_json::Value::Array(bytes) => Stored::Blob(
            bytes
                .iter()
                .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()).unwrap_or(0))
                .collect(),
        ),
        serde_json::Value::Object(_) => Stored::Text(value.to_string()),
    }
}

fn ran_from_json(result: &serde_json::Value) -> Ran {
    let rows = result
        .pointer("/results/rows")
        .and_then(|rows| rows.as_array())
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    row.as_array()
                        .map(|row| row.iter().map(stored_from_json).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let changes = result
        .pointer("/meta/changes")
        .and_then(|changes| changes.as_u64())
        .unwrap_or(0);
    Ran { rows, changes }
}

impl Client for Http {
    fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>> {
        Box::pin(async move {
            let results = self.post(json_query(query)).await?;
            results
                .first()
                .map(ran_from_json)
                .ok_or_else(|| D1Error::Unavailable("D1 gave back no result".into()))
        })
    }

    fn batch<'a>(&'a self, queries: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>> {
        Box::pin(async move {
            let body = serde_json::Value::Array(queries.iter().map(json_query).collect());
            self.post(body).await.map(|_| ())
        })
    }
}

/// A D1 database on Cloudflare, through Cloudflare's HTTP API (area 14,
/// `jadpo migrate`; chunk Q20b): what `jadpo migrate apply --remote` and
/// `status --remote` reach. Each statement is posted to the database's
/// `raw` endpoint with the account's API token; a batch, a migration's
/// statements and its record, goes as one text, the statements joined,
/// which D1 runs as one batch, as Wrangler applies its own migrations.
/// The token is never written out, by `Debug` or in a refusal.
pub struct Cloudflare {
    fetch: Rc<dyn crate::package::Fetch>,
    /// `https://api.cloudflare.com/client/v4/accounts/<account>/d1/database/<id>`.
    database: String,
    token: String,
}

impl std::fmt::Debug for Cloudflare {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cloudflare")
            .field("database", &self.database)
            .finish_non_exhaustive()
    }
}

/// How long a statement on Cloudflare's D1 waits for its answer: a batch
/// has 30 seconds there, and the request a little more.
const CLOUDFLARE_TIMEOUT_MS: u64 = 60_000;

impl Cloudflare {
    /// Database `database` of account `account`, at the API `base`
    /// (`https://api.cloudflare.com/client/v4`), reached with `token`.
    pub fn new(
        fetch: Rc<dyn crate::package::Fetch>,
        base: &str,
        account: &str,
        database: &str,
        token: String,
    ) -> Cloudflare {
        Cloudflare {
            fetch,
            database: format!(
                "{}/accounts/{account}/d1/database/{database}",
                base.trim_end_matches('/')
            ),
            token,
        }
    }

    /// The account the token reaches, when it reaches exactly one: the
    /// account ids `GET <base>/accounts` lists.
    pub async fn accounts(
        fetch: &dyn crate::package::Fetch,
        base: &str,
        token: &str,
    ) -> Result<Vec<String>, D1Error> {
        let answer = send(
            fetch,
            jadpo_std::HttpMethod::Get,
            format!("{}/accounts", base.trim_end_matches('/')),
            token,
            None,
        )
        .await?;
        Ok(answer
            .as_array()
            .map(|accounts| {
                accounts
                    .iter()
                    .filter_map(|account| account.get("id")?.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn post(&self, body: serde_json::Value) -> Result<Vec<serde_json::Value>, D1Error> {
        let answer = send(
            &*self.fetch,
            jadpo_std::HttpMethod::Post,
            format!("{}/raw", self.database),
            &self.token,
            Some(body.to_string()),
        )
        .await?;
        match answer {
            serde_json::Value::Array(results) => Ok(results),
            _ => Err(D1Error::Unavailable(
                "D1 on Cloudflare answered with no results".into(),
            )),
        }
    }
}

/// Sends one request to Cloudflare's API with `token`: its `result`, or
/// what its `errors` say.
async fn send(
    fetch: &dyn crate::package::Fetch,
    method: jadpo_std::HttpMethod,
    url: String,
    token: &str,
    body: Option<String>,
) -> Result<serde_json::Value, D1Error> {
    let request = jadpo_runtime::provider::Request {
        method,
        url,
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("authorization".into(), format!("Bearer {token}")),
        ],
        body,
        raw_body: None,
        timeout_ms: CLOUDFLARE_TIMEOUT_MS,
        reading: Default::default(),
        repeatable: false,
        answered: Default::default(),
    };
    let response = fetch
        .fetch(&request)
        .await
        .map_err(|error| D1Error::Unavailable(format!("{error:?}")))?;
    let answer: serde_json::Value = serde_json::from_slice(&response.body).map_err(|_| {
        D1Error::Unavailable(format!(
            "Cloudflare answered {} with no JSON",
            response.status
        ))
    })?;
    let said: Vec<String> = answer
        .get("errors")
        .and_then(|errors| errors.as_array())
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error.get("message")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let succeeded = answer.get("success").and_then(|s| s.as_bool()) == Some(true);
    if !succeeded || !(200..300).contains(&response.status) {
        let said = if said.is_empty() {
            format!("Cloudflare answered {}", response.status)
        } else {
            said.join("; ")
        };
        // The token or the account refused is no statement's fault.
        return Err(
            if matches!(response.status, 401 | 403 | 404) || response.status >= 500 {
                D1Error::Unavailable(said)
            } else {
                D1Error::Refused(said)
            },
        );
    }
    Ok(answer
        .get("result")
        .cloned()
        .unwrap_or(serde_json::Value::Null))
}

impl Client for Cloudflare {
    fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>> {
        Box::pin(async move {
            let results = self.post(json_query(query)).await?;
            results
                .first()
                .map(ran_from_json)
                .ok_or_else(|| D1Error::Unavailable("D1 gave back no result".into()))
        })
    }

    /// The batch as one `sql` text, which D1 runs as one transaction, each
    /// statement's parameters written into it as SQLite literals, since
    /// the text takes none of its own (chunk Q20e): what an operator's
    /// command on a D1 store on Cloudflare commits.
    fn batch<'a>(&'a self, queries: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>> {
        Box::pin(async move {
            let sql: Vec<String> = queries
                .iter()
                .map(|query| inlined(query.sql.trim().trim_end_matches(';'), &query.params))
                .collect();
            self.post(serde_json::json!({ "sql": format!("{};", sql.join(";\n")) }))
                .await
                .map(|_| ())
        })
    }
}

/// `sql` with each parameter `?n` outside a quoted text or name written as
/// `params[n - 1]`'s SQLite literal; one with no such parameter is left
/// as it is.
fn inlined(sql: &str, params: &[Stored]) -> String {
    if params.is_empty() {
        return sql.to_string();
    }
    let mut out = String::with_capacity(sql.len());
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            // A doubled quote inside a quoted text is the quote itself,
            // and closes and opens it again as it is copied.
            Some(open) => {
                if c == open {
                    quote = None;
                }
                out.push(c);
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                out.push(c);
            }
            None if c == '?' => {
                let mut digits = String::new();
                while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                    digits.push(*d);
                    chars.next();
                }
                match digits
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|at| params.get(at))
                {
                    Some(param) => out.push_str(&value::literal(param)),
                    None => {
                        out.push('?');
                        out.push_str(&digits);
                    }
                }
            }
            None => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::sqlite::{Column, Constraint, Table};

    fn tables() -> Tables {
        Tables {
            tables: vec![
                Table {
                    name: "user".into(),
                    columns: vec![
                        Column {
                            name: "id".into(),
                            ty: SqlType::Uuid,
                            default: None,
                        },
                        Column {
                            name: "authentication_subject".into(),
                            ty: SqlType::Text,
                            default: None,
                        },
                    ],
                    versioned: true,
                    unique: vec![Constraint {
                        name: "user_authentication_subject_key".into(),
                        columns: vec!["authentication_subject".into()],
                        table: None,
                        restricts: false,
                    }],
                    references: Vec::new(),
                },
                Table {
                    name: "todo".into(),
                    columns: vec![Column {
                        name: "owner_id".into(),
                        ty: SqlType::Uuid,
                        default: None,
                    }],
                    versioned: true,
                    unique: Vec::new(),
                    references: vec![Constraint {
                        name: "todo_owner_id_fkey".into(),
                        columns: vec!["owner_id".into()],
                        table: Some("user".into()),
                        restricts: false,
                    }],
                },
            ],
        }
    }

    fn statement(sql: &str) -> Statement {
        jadpo_std::sqlite::translate(sql, &tables()).unwrap()
    }

    #[test]
    fn a_refusal_names_the_constraint_as_postgresql_would() {
        let insert =
            statement("INSERT INTO \"user\" (\"id\", \"authentication_subject\") VALUES ($1, $2)");
        assert_eq!(
            classify(
                D1Error::Refused("D1_ERROR: UNIQUE constraint failed: user.authentication_subject: SQLITE_CONSTRAINT".into()),
                &insert,
                &tables()
            ),
            StoreError::Conflict {
                constraint: "user_authentication_subject_key".into()
            }
        );
        let todo = statement("INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)");
        assert_eq!(
            classify(
                D1Error::Refused("FOREIGN KEY constraint failed: SQLITE_CONSTRAINT".into()),
                &todo,
                &tables()
            ),
            StoreError::Conflict {
                constraint: "todo_owner_id_fkey".into()
            }
        );
        // Removing a user others refer to.
        let delete = statement("DELETE FROM \"user\" WHERE \"id\" = $1");
        assert_eq!(
            classify(
                D1Error::Refused("FOREIGN KEY constraint failed".into()),
                &delete,
                &tables()
            ),
            StoreError::Conflict {
                constraint: "todo_owner_id_fkey".into()
            }
        );
        assert_eq!(
            classify(D1Error::Unavailable("gone".into()), &delete, &tables()),
            StoreError::Unavailable
        );
    }

    /// A client that answers each preview with one row whose fingerprint
    /// it is told, and anything else with nothing, keeping what it was
    /// sent, and refuses a batch as it is told.
    #[derive(Default)]
    struct Sent {
        run: RefCell<Vec<String>>,
        batches: RefCell<Vec<Vec<String>>>,
        fingerprint: RefCell<String>,
        refuse: RefCell<Option<String>>,
    }

    impl Client for Sent {
        fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>> {
            self.run.borrow_mut().push(query.sql.clone());
            let rows = if query.sql.contains("json_group_array") {
                vec![vec![
                    Stored::Integer(0),
                    Stored::Text(self.fingerprint.borrow().clone()),
                ]]
            } else {
                Vec::new()
            };
            Box::pin(async move { Ok(Ran { rows, changes: 0 }) })
        }

        fn batch<'a>(&'a self, queries: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>> {
            self.batches
                .borrow_mut()
                .push(queries.iter().map(|q| q.sql.clone()).collect());
            let refused = self.refuse.borrow().clone();
            Box::pin(async move { refused.map_or(Ok(()), |m| Err(D1Error::Refused(m))) })
        }
    }

    fn with_bookkeeping() -> Tables {
        let mut tables = tables();
        tables.tables.push(Table {
            name: "jadpo_idempotency_keys".into(),
            columns: vec![Column {
                name: "scope".into(),
                ty: SqlType::Text,
                default: None,
            }],
            versioned: false,
            unique: Vec::new(),
            references: Vec::new(),
        });
        tables
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    #[test]
    fn an_action_s_writes_and_its_bookkeeping_go_as_one_batch_at_its_end() {
        let sent = Rc::new(Sent::default());
        *sent.fingerprint.borrow_mut() = "[[0]]".into();
        let d1 = D1::new(sent.clone(), with_bookkeeping());
        let owner = [SqlValue::Uuid([1; 16])];
        let committed = block_on(async {
            let mut transaction = d1.begin_at(Isolation::ReadCommitted).await.unwrap();
            for _ in 0..2 {
                let changed = transaction
                    .execute("INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)", &owner)
                    .await;
                assert_eq!(changed, Ok(1));
            }
            // The response kept for its idempotency key goes too.
            transaction
                .execute(
                    "UPDATE \"jadpo_idempotency_keys\" SET \"scope\" = $1",
                    &[SqlValue::Text("user".into())],
                )
                .await
                .unwrap();
            assert!(
                sent.run
                    .borrow()
                    .iter()
                    .all(|sql| sql.contains("json_group_array")),
                "only previews are sent before the commit"
            );
            transaction.commit().await
        });
        assert_eq!(committed, Ok(()));
        let batches = sent.batches.borrow();
        let [batch] = batches.as_slice() else {
            panic!("one batch: {batches:?}");
        };
        assert_eq!(batch.len(), 6, "each write after its guard");
        assert!(batch[0].contains("'jadpo_concurrent_change_0'"));
        assert!(batch[1].starts_with("INSERT INTO \"todo\""));
        assert!(batch[5].starts_with("UPDATE \"jadpo_idempotency_keys\""));
    }

    #[test]
    fn a_rolled_back_action_sends_no_write() {
        let sent = Rc::new(Sent::default());
        *sent.fingerprint.borrow_mut() = "[[0]]".into();
        let d1 = D1::new(sent.clone(), tables());
        block_on(async {
            let mut transaction = d1.begin_at(Isolation::ReadCommitted).await.unwrap();
            transaction
                .execute(
                    "INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)",
                    &[SqlValue::Uuid([1; 16])],
                )
                .await
                .unwrap();
            transaction.rollback().await.unwrap();
        });
        assert!(sent.batches.borrow().is_empty());
    }

    #[test]
    fn a_failed_guard_is_a_concurrent_change_unless_the_action_s_own_write_moved_it() {
        for (now, expected) in [
            ("[[1]]", StoreError::ConcurrentChange),
            ("[[0]]", StoreError::Fault(DEPENDENT_WRITES.into())),
        ] {
            let sent = Rc::new(Sent::default());
            *sent.fingerprint.borrow_mut() = "[[0]]".into();
            *sent.refuse.borrow_mut() =
                Some("D1_ERROR: bad JSON path: 'jadpo_concurrent_change_0': SQLITE_ERROR".into());
            let d1 = D1::new(sent.clone(), tables());
            let committed = block_on(async {
                let mut transaction = d1.begin_at(Isolation::ReadCommitted).await.unwrap();
                transaction
                    .execute(
                        "INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)",
                        &[SqlValue::Uuid([1; 16])],
                    )
                    .await
                    .unwrap();
                *sent.fingerprint.borrow_mut() = now.into();
                transaction.commit().await
            });
            assert_eq!(committed, Err(expected));
        }
    }

    #[test]
    fn a_read_of_a_table_the_action_has_written_is_refused() {
        let sent = Rc::new(Sent::default());
        *sent.fingerprint.borrow_mut() = "[[0]]".into();
        let d1 = D1::new(sent.clone(), tables());
        let read = block_on(async {
            let mut transaction = d1.begin_at(Isolation::ReadCommitted).await.unwrap();
            transaction
                .execute(
                    "INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)",
                    &[SqlValue::Uuid([1; 16])],
                )
                .await
                .unwrap();
            transaction
                .query("SELECT \"owner_id\" FROM \"todo\"", &[])
                .await
        });
        assert!(
            matches!(read, Err(StoreError::Fault(why)) if why.contains("read `todo` after writing it"))
        );
    }

    #[test]
    fn a_batch_s_parameters_are_written_into_its_text_outside_quotes() {
        assert_eq!(
            inlined(
                "UPDATE \"t?1\" SET \"a\" = ?2, \"b\" = '?1 it''s' WHERE \"id\" = ?1 AND ?12 IS NULL",
                &[
                    Stored::Text("o'k".into()),
                    Stored::Integer(3),
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Null,
                    Stored::Blob(vec![1, 255]),
                ],
            ),
            "UPDATE \"t?1\" SET \"a\" = 3, \"b\" = '?1 it''s' WHERE \"id\" = 'o''k' AND X'01ff' IS NULL"
        );
        assert_eq!(inlined("SELECT ?1", &[]), "SELECT ?1");
    }

    #[test]
    fn a_row_s_json_is_read_as_sqlite_held_it() {
        assert_eq!(stored_from_json(&serde_json::json!(3)), Stored::Integer(3));
        assert_eq!(stored_from_json(&serde_json::json!(1.5)), Stored::Real(1.5));
        assert_eq!(
            stored_from_json(&serde_json::json!([0, 255])),
            Stored::Blob(vec![0, 255])
        );
        assert_eq!(
            json_query(&Query {
                sql: "SELECT ?1".into(),
                params: vec![Stored::Integer(1 << 60), Stored::Blob(vec![1])],
                rows: true
            }),
            serde_json::json!({ "sql": "SELECT ?1", "params": [(1i64 << 60).to_string(), [1]] })
        );
    }
}
