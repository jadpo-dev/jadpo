//! What PostgreSQL does in one statement that writes inside a `WITH`,
//! taken apart for a store that runs no such statement (area 5, "Actions
//! on D1"; chunks Q20c and Q20d): D1, whose transaction sends its reads as
//! they come and commits its writes as one batch, each write held to what
//! its preview read, so the steps commit together or not at all, each as
//! conditional as the one statement.

use crate::{Database, LocalFuture, StoreError, Transaction};

/// Runs `work` in a transaction of its own and commits what it holds when
/// it gives something back; nothing is written when it gives `None`. A
/// write another request changed what it read for before the commit is
/// `None` too: the same as the one statement finding nothing to change.
pub(crate) async fn in_one<T>(
    database: &dyn Database,
    work: impl for<'t> FnOnce(&'t mut dyn Transaction) -> LocalFuture<'t, Result<Option<T>, StoreError>>,
) -> Result<Option<T>, StoreError> {
    let mut tx = database.begin().await?;
    match work(&mut *tx).await {
        Ok(Some(done)) => match tx.commit().await {
            Ok(()) => Ok(Some(done)),
            Err(StoreError::ConcurrentChange) => Ok(None),
            Err(error) => Err(error),
        },
        Ok(None) => {
            let _ = tx.rollback().await;
            Ok(None)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}

/// The first row `sql` gives in `tx`, if any.
pub(crate) async fn first(
    tx: &mut dyn Transaction,
    sql: &str,
    params: &[crate::SqlValue],
) -> Result<Option<crate::Row>, StoreError> {
    Ok(tx.query(sql, params).await?.into_iter().next())
}
