//! Only looking at an app's pages (area 22, "Checking your own pages"; chunk
//! PG19): what `jadpo pages check` gives [`crate::capability::Faked`], so
//! opening a page signs someone in with no session kept, writes nothing in a
//! database and reaches no address outside this machine.
//!
//! It is built only with the `testing` feature, which no deployable has, so
//! a deployed app holds no way to sign anyone in like this:
//! `tools/checks/deployable.py` reads a deployable's symbols for it.

use crate::{
    Caller, Database, HeldLock, Holding, Isolation, LocalFuture, Reading, Readings, Row, SqlValue,
    StoreError, Transaction,
};

/// Whom the pages are opened for, and the databases they are drawn from.
pub struct Looking {
    /// What the session's cookie holds in place of a session's own value,
    /// made anew for each run.
    token: String,
    /// Whom a request with that cookie is from; `None` for nobody.
    caller: Option<Caller>,
    stores: Vec<(String, Undone)>,
}

impl std::fmt::Debug for Looking {
    /// Never the token or whose it is.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Looking").finish_non_exhaustive()
    }
}

impl Looking {
    /// Opens the pages for `caller`, whose requests hold `token`.
    pub fn new(token: String, caller: Option<Caller>) -> Looking {
        Looking {
            token,
            caller,
            stores: Vec::new(),
        }
    }

    /// Draws them from `database` as store `name`, in which nothing is kept.
    /// A store given none has none.
    pub fn with_store(mut self, name: &str, database: Box<dyn Database>) -> Looking {
        self.stores.push((name.to_string(), Undone(database)));
        self
    }

    /// Whom a request with the cookie `token` is from.
    pub(crate) fn admits(&self, token: &str) -> Option<&Caller> {
        self.caller.as_ref().filter(|_| self.token == token)
    }

    pub(crate) fn store(&self, name: &str) -> Option<&dyn Database> {
        self.stores
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, database)| database as &dyn Database)
    }
}

/// A database whose every transaction is rolled back where it would commit,
/// so whatever a page runs, the app's own code or the runtime's, nothing it
/// writes is kept.
struct Undone(Box<dyn Database>);

fn undone(
    begun: LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>>,
) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
    Box::pin(async move { Ok(Box::new(UndoneTransaction(begun.await?)) as Box<dyn Transaction>) })
}

/// What needs one statement or several alone (`query_once`, `write_all`)
/// begins a transaction here, as [`Database`] has it, and so is undone too.
impl Database for Undone {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        undone(self.0.begin_at(isolation))
    }

    fn begin_read_only(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        undone(self.0.begin_read_only(isolation))
    }

    fn begin_holding(
        &self,
        isolation: Isolation,
        read_only: bool,
        held: &Holding,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let begun = self.0.begin_holding(isolation, read_only, held);
        Box::pin(async move { undone(begun).await })
    }

    fn speaks_sqlite(&self) -> bool {
        self.0.speaks_sqlite()
    }

    fn hold(&self, key: i64) -> LocalFuture<'_, Result<Option<Box<dyn HeldLock>>, StoreError>> {
        self.0.hold(key)
    }
}

struct UndoneTransaction(Box<dyn Transaction>);

impl Transaction for UndoneTransaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.0.query(sql, params)
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        self.0.execute(sql, params)
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.0.batch(sql)
    }

    fn query_loading<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
        table: &'a str,
        id: u32,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.0.query_loading(sql, params, table, id)
    }

    fn query_beside_held<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.0.query_beside_held(sql, params)
    }

    fn query_each<'a>(&'a mut self, reads: &'a [Reading<'a>]) -> LocalFuture<'a, Readings> {
        self.0.query_each(reads)
    }

    fn version_read(&self, table: &str, id: &SqlValue) -> Option<String> {
        self.0.version_read(table, id)
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.savepoint()
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.release_savepoint()
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.rollback_to_savepoint()
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.0.rollback()
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.0.rollback()
    }

    fn watched(&self) -> bool {
        self.0.watched()
    }

    fn variants(&mut self, at: &[u32]) {
        self.0.variants(at);
    }

    // `last` isn't passed on: a store may send its `COMMIT` with the
    // statement after it, and here nothing commits.
}
