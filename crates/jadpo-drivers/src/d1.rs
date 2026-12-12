//! The D1 driver (area 5, "Actions on D1"; chunk Q20): a store on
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
//! statement as it comes, a read on its own: a read sees what is committed
//! when it runs. A transaction writes at most once, its one write
//! committed as it is sent; an action that writes more than once, which
//! needs all its writes sent together as one batch, is roadmap Q20b, and
//! until then its second write is refused before it is sent. Jadpo's own
//! bookkeeping beside that write, such as the response kept for the
//! request's idempotency key, is sent on its own after it, so a crash
//! between the two can run a retried request's action again. A
//! migration's SQL, written for SQLite, goes as one batch with its
//! record, so it commits whole.
//!
//! A refusal names the constraint as PostgreSQL would: SQLite's
//! `UNIQUE constraint failed: user.authentication_subject` is the unique
//! constraint on those columns, a `CHECK` constraint is named by SQLite
//! itself, and a foreign key, which SQLite doesn't name, is the one the
//! write could have broken when there is only one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use jadpo_runtime::{Database, LocalFuture, Row, SqlValue, StoreError, Transaction};
use jadpo_std::sqlite::value::{self, Stored};
use jadpo_std::sqlite::{Source, Statement, Tables};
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
        Box::pin(async move {
            Ok(Box::new(D1Transaction {
                inner,
                wrote: false,
                savepoints: Vec::new(),
            }) as Box<dyn Transaction>)
        })
    }

    fn speaks_sqlite(&self) -> bool {
        true
    }
}

/// A transaction on D1: each statement sent as it comes, at most one of
/// them a write.
struct D1Transaction {
    inner: Rc<Inner>,
    wrote: bool,
    /// Whether it had written when each savepoint was made.
    savepoints: Vec<bool>,
}

/// What every one of Jadpo's own tables' names starts with (area 5,
/// "System tables").
const SYSTEM: &str = "jadpo_";

/// Said of a second write in one transaction.
pub const SECOND_WRITE: &str = "an action on D1 that writes more than once is not built yet: its writes go together as one batch (roadmap Q20b)";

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

    /// Runs `sql` with `params`: its rows, read as their columns' types,
    /// and how many rows it changed.
    async fn run(
        &self,
        sql: &str,
        params: &[SqlValue],
        wrote: &mut bool,
    ) -> Result<(Vec<Row>, u64), StoreError> {
        let statement = self.statement(sql)?;
        if statement.sql.is_empty() {
            return Ok((Vec::new(), 0));
        }
        // Jadpo's own bookkeeping beside the write, such as the response
        // kept for its idempotency key, goes on its own until Q20b.
        if statement
            .writes
            .as_deref()
            .is_some_and(|table| !table.starts_with(SYSTEM))
        {
            if *wrote {
                return Err(StoreError::Fault(SECOND_WRITE.into()));
            }
            *wrote = true;
        }
        let mut bound = Vec::with_capacity(params.len());
        for param in params {
            bound
                .push(value::bind(param).map_err(|what| {
                    StoreError::Fault(format!("D1 holds no form of {what} yet"))
                })?);
        }
        let query = Query {
            sql: statement.sql.clone(),
            params: bound,
            rows: !statement.columns.is_empty(),
        };
        let ran = self
            .client
            .run(&query)
            .await
            .map_err(|error| classify(error, &statement, &self.tables))?;
        let mut rows = Vec::with_capacity(ran.rows.len());
        for stored in ran.rows {
            let mut row = Vec::with_capacity(stored.len());
            for (at, stored) in stored.into_iter().enumerate() {
                let ty = match statement.columns.get(at) {
                    Some(Source::Type(ty)) => Some(*ty),
                    Some(Source::Param(n)) => n
                        .checked_sub(1)
                        .and_then(|at| params.get(at))
                        .map(SqlValue::ty),
                    Some(Source::Element(n)) => n
                        .checked_sub(1)
                        .and_then(|at| params.get(at))
                        .and_then(|param| match param.ty() {
                            SqlType::Array(inner) => Some(*inner),
                            _ => None,
                        }),
                    Some(Source::Unknown) | None => None,
                };
                row.push(
                    value::read(stored, ty)
                        .map_err(|why| StoreError::Fault(format!("D1 gave back {why}")))?,
                );
            }
            rows.push(row);
        }
        Ok((rows, ran.changes))
    }
}

impl Transaction for D1Transaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let inner = self.inner.clone();
            Ok(inner.run(sql, params, &mut self.wrote).await?.0)
        })
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async move {
            let inner = self.inner.clone();
            let (rows, changes) = inner.run(sql, params, &mut self.wrote).await?;
            // A statement with rows changes as many as it gives back.
            Ok(changes.max(u64::try_from(rows.len()).unwrap_or(u64::MAX)))
        })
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
            if self.wrote {
                return Err(StoreError::Fault(SECOND_WRITE.into()));
            }
            self.wrote = true;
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
        self.savepoints.push(self.wrote);
        Box::pin(async { Ok(()) })
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.savepoints.pop();
        Box::pin(async { Ok(()) })
    }

    /// Nothing written since the savepoint has nothing to undo; a write
    /// since, already committed, can't be undone until Q20b sends an
    /// action's writes together.
    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        let had = self.savepoints.pop().unwrap_or(false);
        let wrote = self.wrote;
        Box::pin(async move {
            if wrote && !had {
                return Err(StoreError::Fault(SECOND_WRITE.into()));
            }
            Ok(())
        })
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }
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
                        },
                        Column {
                            name: "authentication_subject".into(),
                            ty: SqlType::Text,
                        },
                    ],
                    versioned: true,
                    unique: vec![Constraint {
                        name: "user_authentication_subject_key".into(),
                        columns: vec!["authentication_subject".into()],
                        table: None,
                    }],
                    references: Vec::new(),
                },
                Table {
                    name: "todo".into(),
                    columns: vec![Column {
                        name: "owner_id".into(),
                        ty: SqlType::Uuid,
                    }],
                    versioned: true,
                    unique: Vec::new(),
                    references: vec![Constraint {
                        name: "todo_owner_id_fkey".into(),
                        columns: vec!["owner_id".into()],
                        table: Some("user".into()),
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

    /// A client that answers every statement with nothing, keeping what
    /// it was sent.
    #[derive(Default)]
    struct Sent(RefCell<Vec<String>>);

    impl Client for Sent {
        fn run<'a>(&'a self, query: &'a Query) -> LocalFuture<'a, Result<Ran, D1Error>> {
            self.0.borrow_mut().push(query.sql.clone());
            Box::pin(async { Ok(Ran::default()) })
        }

        fn batch<'a>(&'a self, _: &'a [Query]) -> LocalFuture<'a, Result<(), D1Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[test]
    fn an_action_writes_once_beside_jadpo_s_own_bookkeeping() {
        let mut tables = tables();
        tables.tables.push(Table {
            name: "jadpo_idempotency_keys".into(),
            columns: vec![Column {
                name: "scope".into(),
                ty: SqlType::Text,
            }],
            versioned: false,
            unique: Vec::new(),
            references: Vec::new(),
        });
        let sent = Rc::new(Sent::default());
        let d1 = D1::new(sent.clone(), tables);
        let owner = [SqlValue::Uuid([1; 16])];
        let faults = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(async {
                let mut transaction = d1.begin_at(Isolation::ReadCommitted).await.unwrap();
                transaction
                    .execute("INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)", &owner)
                    .await
                    .unwrap();
                // The response kept for its idempotency key goes too.
                transaction
                    .execute(
                        "UPDATE \"jadpo_idempotency_keys\" SET \"scope\" = $1",
                        &[SqlValue::Text("user".into())],
                    )
                    .await
                    .unwrap();
                transaction
                    .execute("INSERT INTO \"todo\" (\"owner_id\") VALUES ($1)", &owner)
                    .await
            });
        assert_eq!(faults, Err(StoreError::Fault(SECOND_WRITE.into())));
        assert_eq!(sent.0.borrow().len(), 2, "the second write isn't sent");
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
