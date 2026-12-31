//! Applying a store's migrations (area 5, "Migrations"): what `jadpo
//! migrate apply` runs as a deploy step and what `jadpo test` runs to build
//! its template database, so both apply the same SQL the same way.
//!
//! Each store records the migrations it has applied in `jadpo_migrations`,
//! by folder name and digest. Applying runs every pending migration in
//! order, each in its own transaction with its record, after taking the
//! table's lock, so two deploys at once apply each migration once (a row
//! lock, never an advisory lock, §2.6). A store that holds a migration the
//! project doesn't, or one whose digest differs from the project's, has
//! diverged, and nothing is applied: the application refuses to start
//! against a database that does not match (area 5).
//!
//! A migration that fills a backfill in batches (area 5, "Computed
//! backfills"; chunk 5.6b) runs as steps instead: the statements before
//! the backfill in one transaction, each batch in a transaction of its
//! own, and the statements after it in a last one, which records the
//! migration. Every step takes the table's lock first and records how far
//! the migration got in `jadpo_migration_steps`, in the transaction that
//! does the step, so a run stopped anywhere leaves every column
//! consistent and the next run carries on from the step after the last
//! one committed. Its steps run at read committed, so each batch fills
//! the rows as they are when it runs and the last step, which locks the
//! table against writes before it fills what servers still on the old
//! build wrote meanwhile, sees every row they committed.
//!
//! A backfill with an operation that has no SQL form (chunk 5.6b2) runs in
//! the same steps, but each batch reads its rows, locked as an `UPDATE`
//! would lock them, has [`Backfills`] work their values out in Jadpo, and
//! writes them back in one statement; its last step does the same for the
//! rows written meanwhile, with the table locked against writes. Since
//! chunk 6.1a the runtime works them out itself, on the runner's per-item
//! mode with the program's executor ([`crate::runner::InJadpo`]), each
//! value kept and checked by its field's rules.
//!
//! A structured field whose type may no longer read the values stored as
//! its JSON (chunk 5.9c) has them checked first, in batches, each read in
//! a transaction of its own and changing nothing: [`Backfills`] reads each
//! with the field's type now, and while any doesn't read the migration is
//! refused, naming how many and the first rule broken, never a value, with
//! nothing of it applied. A run stopped during a check starts it again,
//! since a check records nothing. With a backfill, those values are
//! rewritten instead, in batches recorded as a backfill's are.
//!
//! A check holding a field's rules added to a table with rows (area 5, "A
//! field's rules in the database"; chunk Q3c) is added `NOT VALID` and
//! proved in a step of its own, so the migration runs in steps too: the
//! step first counts the stored values the check refuses and, while there
//! are any, refuses the migration naming how many, never a value. The
//! check already holds every row written since it was added, and the next
//! run carries on from that step.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use jadpo_std::migration::{Part, SearchPiece};
use jadpo_std::{Isolation, SqlType, Step, Work};

use crate::{Database, Row, SqlValue, StoreError, Transaction};

/// The table that records what a store has applied. It is the runtime's
/// own bookkeeping, created here before the first migration runs, so it is
/// in no migration itself.
pub const MIGRATIONS_TABLE: &str = "jadpo_migrations";

const CREATE: &str = "CREATE TABLE IF NOT EXISTS jadpo_migrations (\n    name text PRIMARY KEY,\n    digest text NOT NULL,\n    applied_at timestamptz NOT NULL DEFAULT now(),\n    older_builds boolean NOT NULL DEFAULT false\n)";

/// Added to a table made before it: whether a build made before the
/// migration can start once it is applied ([`mark_older_builds`]).
const ADD_OLDER_BUILDS: &str = "ALTER TABLE jadpo_migrations ADD COLUMN IF NOT EXISTS older_builds boolean NOT NULL DEFAULT false";

/// The table that records how far a migration filled in batches got: its
/// next step and the key the last batch ended at (chunk 5.6b). Created
/// the first time such a migration runs; a migration's row goes when it
/// is recorded as applied.
pub const STEPS_TABLE: &str = "jadpo_migration_steps";

const CREATE_STEPS: &str = "CREATE TABLE IF NOT EXISTS jadpo_migration_steps (\n    name text PRIMARY KEY,\n    digest text NOT NULL,\n    step integer NOT NULL,\n    after uuid\n)";

/// Works out in Jadpo the values of a backfill with an operation that has
/// no SQL form (area 5, "Computed backfills"; chunk 5.6b2): what `jadpo
/// migrate apply` hands the runtime, from the project's interpreter.
pub trait Backfills {
    /// The value of `field`'s backfill in `migration` for each of `rows`,
    /// in order, bound for its columns through the storage codec, one or a
    /// compound type's several (chunk Q3b): each row the columns the
    /// backfill reads, as its SQL selects them.
    fn work_out(
        &self,
        migration: &str,
        field: &str,
        rows: &[&[SqlValue]],
    ) -> Result<Vec<Vec<SqlValue>>, Unworked>;

    /// For each of `values`, a value of the structured field `field` as
    /// its JSON column holds it, `None` when the field's type as of
    /// `migration` reads it, and otherwise the first rule it breaks and
    /// where, never the value (chunk 5.9c).
    fn unreadable(
        &self,
        _migration: &str,
        _field: &str,
        _values: &[&SqlValue],
    ) -> Result<Vec<Option<String>>, Unworked> {
        Err(Unworked::Unavailable)
    }
}

/// Why [`Backfills`] gave no values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unworked {
    /// Nothing here can work it out: no program, or one that doesn't hold
    /// this backfill, since only the latest migration's are checked
    /// against the project's code.
    Unavailable,
    /// Working out row `at` stopped: why, never the row's values.
    Stopped { at: usize, reason: String },
}

/// No program: a backfill worked out in Jadpo stops at its first row.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoBackfills;

impl Backfills for NoBackfills {
    fn work_out(
        &self,
        _migration: &str,
        _field: &str,
        _rows: &[&[SqlValue]],
    ) -> Result<Vec<Vec<SqlValue>>, Unworked> {
        Err(Unworked::Unavailable)
    }
}

/// What applying migrations reports as it goes (chunk 5.6b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress<'a> {
    /// A backfill's batches begin, or carry on from an earlier run; or a
    /// structured field's check or rewrite of its stored values (chunk
    /// 5.9c).
    Filling {
        migration: &'a str,
        field: &'a str,
        /// What each batch does with its rows.
        work: Work,
        /// How each batch is worked out: `by UPDATE`, or `in Jadpo`.
        how: &'a str,
        /// The rows left to fill.
        left: u64,
        /// Whether an earlier run filled some of it already.
        resumed: bool,
    },
    /// A batch committed.
    Filled {
        migration: &'a str,
        field: &'a str,
        /// The rows this batch filled, checked or rewrote.
        rows: u64,
    },
    /// A migration was applied and recorded.
    Applied { migration: &'a str },
}

/// One migration of one store, as its folder holds it and `jadpo-check`
/// reads it.
pub use jadpo_std::Migration;

/// Where a store stands against the project's migrations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// Applied, in order.
    pub applied: Vec<String>,
    /// Not applied yet, in order.
    pub pending: Vec<String>,
}

/// `name` proves the check holding `field`'s rules, `rules` as written
/// (`` `max: 5` ``), and `rows` stored values break them, never a value
/// (area 5, "A field's rules in the database"; chunk Q3c). The check holds
/// every row written since it was added; the step that counted them
/// rolled back, and the next run carries on from it. `find` is the query
/// giving their `id`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breaks {
    pub name: String,
    pub field: String,
    pub rules: String,
    pub rows: u64,
    pub find: String,
}

/// Why migrations could not be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MigrateError {
    Store(StoreError),
    /// The store applied `name`, which the project doesn't have.
    Unknown {
        name: String,
    },
    /// The store applied `name` with another digest: the migration was
    /// changed after it ran.
    Changed {
        name: String,
    },
    /// The store applied `name` but not `missing`, which comes before it.
    OutOfOrder {
        name: String,
        missing: String,
    },
    /// A migration creates `extension` (pgvector's `vector`, area 21),
    /// which the database doesn't offer, or which the store doesn't have
    /// though a migration it applied created it.
    ExtensionMissing {
        extension: String,
    },
    /// A migration creates `extension`, which the database server offers
    /// but the role applying migrations can't create: PostGIS isn't a
    /// trusted extension, so a superuser or the provider's own admin role
    /// creates it (area 20, "A store with no PostGIS"; chunk 5.5u4).
    ExtensionNotCreatable {
        extension: String,
    },
    /// A migration creates `extension`, which the database server offers
    /// but doesn't load when it starts: TimescaleDB must be in the
    /// server's `shared_preload_libraries`, which only whoever runs the
    /// server can set (area 5, "Time-series entities on TimescaleDB";
    /// chunk TS1).
    ExtensionNotPreloaded {
        extension: String,
    },
    /// `name` needs a table that other work on the database held locked, or
    /// met changing, every time it was tried ([`LOCK_ATTEMPTS`]).
    Busy {
        name: String,
    },
    /// Applying stopped between two steps of `name`, as the run was asked
    /// to: what committed stays, and the next run carries on (chunk 5.6b).
    Stopped {
        name: String,
    },
    /// `name`'s backfill of `field` is worked out in Jadpo and rows need it,
    /// but nothing given can work it out (chunk 5.6b2).
    Unworked {
        name: String,
        field: String,
    },
    /// `name` reads the stored values of the structured field `field` with
    /// its type as the project's code declares it, rows need it, and
    /// nothing given can read them (chunk 5.9c).
    Unchecked {
        name: String,
        field: String,
    },
    /// Working out `name`'s backfill of `field` in Jadpo stopped at the
    /// row whose key is `record`, for `reason` (chunk 5.6b2): its batch
    /// rolled back.
    BackfillStopped {
        name: String,
        field: String,
        record: String,
        reason: String,
    },
    /// `name` changes the type of the structured field `field`, which reads
    /// less than it did, and `rows` of its stored values don't read with
    /// it, the first breaking `first` (`` `max_length` on `line` ``), never
    /// a value (chunk 5.9c): nothing of `name` was applied.
    Unreadable {
        name: String,
        field: String,
        rows: u64,
        first: String,
    },
    /// `name` makes the unique rule `rule`, and stored records hold the
    /// same value under it: `sets` sets of them were found (at most ten),
    /// the first `records`, the `id`s of its first few, of `of` in all,
    /// never a value. The step rolled back (area 5, "Unique rules").
    Duplicates {
        name: String,
        rule: String,
        sets: u64,
        records: Vec<String>,
        of: u64,
    },
    /// Stored values break the rules of a check a migration proves (area
    /// 5, "A field's rules in the database"; chunk Q3c), boxed so every
    /// result carrying the error stays small.
    Breaks(Box<Breaks>),
    /// A migration needs `extension` at version `least` or later, and the
    /// database server offers `found`: pgvector 0.8.0 for an HNSW index,
    /// whose `nearest` queries run with its iterative scans (area 21,
    /// chunk 5.5v1b).
    ExtensionOutdated {
        extension: String,
        found: String,
        least: String,
    },
}

impl From<StoreError> for MigrateError {
    fn from(error: StoreError) -> MigrateError {
        MigrateError::Store(error)
    }
}

/// Where `database` stands against `migrations`, which must be in order.
pub async fn standing(
    database: &dyn Database,
    migrations: &[Migration],
) -> Result<Standing, MigrateError> {
    if database.speaks_sqlite() {
        return compare(&sqlite_recorded(database).await?, migrations);
    }
    let mut transaction = database.begin().await?;
    let found = recorded(transaction.as_mut(), false).await;
    let _ = transaction.rollback().await;
    compare(&found?, migrations)
}

/// What a build that is starting found in its database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starting {
    pub standing: Standing,
    /// The migrations applied that the build doesn't have.
    pub later: Vec<String>,
    /// Whether the erasure log this database holds was found empty. `false`
    /// when it wasn't looked at.
    pub nobody_erased: bool,
}

/// Where `database` stands for a build that is starting, which holds
/// `migrations`, and the migrations it applied that the build doesn't have.
/// There are some only when each comes after every one the build has and is
/// recorded as one an older build can start after ([`mark_older_builds`]);
/// with any other it is [`MigrateError::Unknown`] (area 5, "Going back to
/// the build before").
///
/// One statement answers the start almost every build makes, on a database
/// holding exactly its migrations: a round trip rather than the three a
/// transaction takes, each of them the way to the database and back for a
/// Worker. Whatever else it finds, or is refused (a database never migrated
/// has no such table), is looked at again in a transaction, so what is
/// reported is read from one snapshot; only a database it can't reach isn't
/// asked twice, which would wait for it twice.
///
/// With `erasures`, that statement also says whether the erasure log this
/// database holds is empty, so that a start with nobody to erase again
/// makes no round trip to find it out (chunk 9.4d). A database with no such
/// log refuses it, and is looked at again as above.
pub async fn starting(
    database: &dyn Database,
    migrations: &[Migration],
    erasures: bool,
) -> Result<Starting, MigrateError> {
    let found = |standing, later| Starting {
        standing,
        later,
        nobody_erased: false,
    };
    if database.speaks_sqlite() {
        return Ok(found(standing(database, migrations).await?, Vec::new()));
    }
    // A build with no migrations finds no table where nothing else made one.
    if !migrations.is_empty() {
        let asked = if erasures {
            RECORDED_AND_ERASED
        } else {
            RECORDED
        };
        match database.query_once(asked, &[]).await {
            Ok(rows) => {
                // Every row says the same of the log, as one snapshot does.
                let nobody_erased = erasures
                    && matches!(
                        rows.first().and_then(|row| row.get(2)),
                        Some(SqlValue::Bool(true))
                    );
                if let Ok(names) = named(rows)
                    && let Ok(standing) = compare(&names, migrations)
                    && standing.pending.is_empty()
                {
                    return Ok(Starting {
                        nobody_erased,
                        ..found(standing, Vec::new())
                    });
                }
            }
            Err(StoreError::Unavailable) => return Err(StoreError::Unavailable.into()),
            Err(_) => {}
        }
    }
    let mut transaction = database.begin().await?;
    let read = async {
        let applied = recorded(transaction.as_mut(), false).await?;
        let last = migrations.last().map(|migration| migration.name.as_str());
        let (known, later): (Vec<_>, Vec<_>) = applied
            .into_iter()
            .partition(|(name, _)| migrations.iter().any(|m| &m.name == name));
        let standing = compare(&known, migrations)?;
        if later.is_empty() {
            return Ok(found(standing, Vec::new()));
        }
        let allowed = started_after(transaction.as_mut()).await?;
        for (name, _) in &later {
            if !standing.pending.is_empty()
                || last.is_none_or(|last| name.as_str() <= last)
                || !allowed.contains(name)
            {
                return Err(MigrateError::Unknown { name: name.clone() });
            }
        }
        let later = later.into_iter().map(|(name, _)| name).collect();
        Ok(found(standing, later))
    }
    .await;
    let _ = transaction.rollback().await;
    read
}

/// The migrations recorded as ones an older build can start after: none in
/// a table that doesn't say.
async fn started_after(transaction: &mut dyn Transaction) -> Result<Vec<String>, StoreError> {
    let says = transaction.query(HAS_OLDER_BUILDS, &[]).await?;
    if !matches!(
        says.first().and_then(|row| row.first()),
        Some(SqlValue::Bool(true))
    ) {
        return Ok(Vec::new());
    }
    let rows = transaction
        .query(
            "SELECT name FROM jadpo_migrations WHERE older_builds ORDER BY name",
            &[],
        )
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| match row.into_iter().next() {
            Some(SqlValue::Text(name)) => Some(name),
            _ => None,
        })
        .collect())
}

const HAS_OLDER_BUILDS: &str = "SELECT EXISTS (SELECT 1 FROM pg_attribute WHERE attrelid = to_regclass('jadpo_migrations') AND attname = 'older_builds' AND NOT attisdropped)";

/// Records which of `migrations`, all applied, a build made before them can
/// start after: those `safe` names, and no other. It runs once they are
/// applied, so a run stopped before it leaves an older build refused.
pub async fn mark_older_builds(
    database: &dyn Database,
    migrations: &[Migration],
    safe: &BTreeSet<String>,
) -> Result<(), StoreError> {
    if database.speaks_sqlite() {
        return Ok(());
    }
    let mut transaction = database.begin().await?;
    let marked = async {
        let says = transaction.query(HAS_OLDER_BUILDS, &[]).await?;
        if !matches!(
            says.first().and_then(|row| row.first()),
            Some(SqlValue::Bool(true))
        ) {
            transaction.batch(ADD_OLDER_BUILDS).await?;
        }
        for migration in migrations {
            transaction
                .execute(
                    "UPDATE jadpo_migrations SET older_builds = $3 WHERE name = $1 AND digest = $2 AND older_builds <> $3",
                    &[
                        SqlValue::Text(migration.name.clone()),
                        SqlValue::Text(migration.digest.clone()),
                        SqlValue::Bool(safe.contains(&migration.name)),
                    ],
                )
                .await?;
        }
        Ok(())
    }
    .await;
    match marked {
        Ok(()) => transaction.commit().await,
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
}

/// Applies every pending migration in `migrations` (in order) to
/// `database`: the names it ran.
pub async fn migrate(
    database: &dyn Database,
    migrations: &[Migration],
) -> Result<Vec<String>, MigrateError> {
    migrate_reporting(database, migrations, &mut |_| ControlFlow::Continue(())).await
}

/// [`migrate`], telling `report` what it does as it goes: each backfill's
/// batches as they commit. When `report` breaks, applying stops before the
/// next step with [`MigrateError::Stopped`]; what committed stays.
pub async fn migrate_reporting(
    database: &dyn Database,
    migrations: &[Migration],
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Vec<String>, MigrateError> {
    migrate_with(database, migrations, &NoBackfills, report).await
}

/// [`migrate_reporting`], with `backfills` working out in Jadpo the
/// backfills that have no SQL form (chunk 5.6b2). Without it, such a
/// backfill stops at the first row it has to fill, with
/// [`MigrateError::Unworked`]; on an empty table it has none.
pub async fn migrate_with(
    database: &dyn Database,
    migrations: &[Migration],
    backfills: &dyn Backfills,
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Vec<String>, MigrateError> {
    if database.speaks_sqlite() {
        return migrate_sqlite(database, migrations, backfills, report).await;
    }
    // Every extension a pending migration creates is one the database
    // offers, checked before anything runs (area 21, "Without pgvector").
    let mut transaction = database.begin().await?;
    let offered = offers_every_extension(transaction.as_mut(), migrations).await;
    let offered = match offered {
        Ok(standing) => new_enough(transaction.as_mut(), migrations, &standing.pending).await,
        Err(error) => Err(error),
    };
    let _ = transaction.rollback().await;
    offered?;
    let mut transaction = database.begin().await?;
    transaction.batch(CREATE).await?;
    transaction.commit().await?;
    let mut ran = Vec::new();
    // The backfills whose rows left have been counted in this run.
    let mut counted: Vec<(String, usize)> = Vec::new();
    // How far each check of stored values got in this run (chunk 5.9c).
    let mut checking: Vec<Checking> = Vec::new();
    // How many times the next migration found what it needs locked.
    let mut attempt = 0;
    loop {
        let mut transaction = database.begin().await?;
        let step = next(transaction.as_mut(), migrations).await;
        let migration = match step {
            Ok(Some(migration)) => migration,
            Ok(None) => {
                transaction.rollback().await?;
                return Ok(ran);
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                return Err(error);
            }
        };
        if migration.has_steps() {
            transaction.rollback().await?;
            match in_steps(
                database,
                migration,
                migrations,
                backfills,
                &mut Tally {
                    counted: &mut counted,
                    checking: &mut checking,
                },
                report,
            )
            .await?
            {
                Stepped::Applied => {
                    ran.push(migration.name.clone());
                    if report(&Progress::Applied {
                        migration: &migration.name,
                    })
                    .is_break()
                    {
                        return Err(MigrateError::Stopped {
                            name: migration.name.clone(),
                        });
                    }
                }
                Stepped::Again => {}
            }
            continue;
        }
        let applied = async {
            transaction.batch(WAIT_BRIEFLY).await?;
            batch_checking_keys(transaction.as_mut(), &migration.name, &migration.sql).await?;
            record(transaction.as_mut(), migration)
                .await
                .map_err(MigrateError::from)
        }
        .await;
        match applied {
            Ok(()) => transaction.commit().await?,
            Err(MigrateError::Store(StoreError::ConcurrentChange)) => {
                let _ = transaction.rollback().await;
                attempt += 1;
                again(database, migration, attempt).await?;
                continue;
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                return Err(error);
            }
        }
        attempt = 0;
        ran.push(migration.name.clone());
        if report(&Progress::Applied {
            migration: &migration.name,
        })
        .is_break()
        {
            return Err(MigrateError::Stopped {
                name: migration.name.clone(),
            });
        }
    }
}

/// The bookkeeping table on SQLite, a D1 store (chunk Q20).
const CREATE_SQLITE: &str = "CREATE TABLE IF NOT EXISTS \"jadpo_migrations\" (\"name\" TEXT PRIMARY KEY, \"digest\" TEXT NOT NULL, \"applied_at\" TEXT NOT NULL)";

/// The migrations a SQLite store records, in order.
async fn sqlite_recorded(database: &dyn Database) -> Result<Vec<(String, String)>, MigrateError> {
    let mut transaction = database.begin().await?;
    let found = recorded(transaction.as_mut(), false).await;
    let _ = transaction.rollback().await;
    found
}

/// [`migrate_with`] on a D1 store (area 5, "Actions on D1"; chunk Q20):
/// each pending migration's SQL, written for SQLite, and its record go to
/// D1 as one batch, which commits whole or not at all, so nothing needs a
/// lock. A backfill worked out in Jadpo reads its rows first, and the
/// batch writes their values, after guards that fail it unless every row
/// read is still as it was read and no other has come (chunk Q20d); a
/// batch a guard failed is sent again from its reads, a few times. A
/// migration that fills a backfill in steps is PostgreSQL's alone.
async fn migrate_sqlite(
    database: &dyn Database,
    migrations: &[Migration],
    backfills: &dyn Backfills,
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Vec<String>, MigrateError> {
    let mut ran = Vec::new();
    loop {
        let standing = compare(&sqlite_recorded(database).await?, migrations)?;
        let Some(migration) = standing
            .pending
            .first()
            .and_then(|name| migrations.iter().find(|m| &m.name == name))
        else {
            return Ok(ran);
        };
        if migration.has_steps() {
            return Err(MigrateError::Store(StoreError::Fault(format!(
                "`{}` fills a backfill in steps, which a D1 store doesn't",
                migration.name
            ))));
        }
        let mut tries = 0;
        loop {
            match apply_sqlite(database, migration, backfills).await {
                Err(MigrateError::Store(StoreError::ConcurrentChange)) if tries < SQLITE_TRIES => {
                    tries += 1;
                }
                applied => break applied?,
            }
        }
        ran.push(migration.name.clone());
        if report(&Progress::Applied {
            migration: &migration.name,
        })
        .is_break()
        {
            return Err(MigrateError::Stopped {
                name: migration.name.clone(),
            });
        }
    }
}

/// How many times a D1 migration's batch is sent again after a guard
/// failed it, since another request changed rows its backfill read.
const SQLITE_TRIES: usize = 3;

/// How many rows one guard of a D1 backfill holds to their versions.
const GUARDED_ROWS: usize = 200;

/// Sends `migration` to a D1 store as one batch, with its record, each
/// backfill worked out in Jadpo read and worked out first.
async fn apply_sqlite(
    database: &dyn Database,
    migration: &Migration,
    backfills: &dyn Backfills,
) -> Result<(), MigrateError> {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let mut guards: Vec<String> = Vec::new();
    let mut body: Vec<String> = Vec::new();
    for step in migration.steps() {
        let parts = match step {
            Step::Once(sql) => vec![Part::Sql(sql)],
            Step::Mixed(parts) => parts,
            Step::Batches(_) => Vec::new(),
        };
        for part in parts {
            match part {
                Part::Sql(sql) => body.push(sql),
                Part::Fill(fill) => {
                    let (held, writes) =
                        fill_sqlite(database, backfills, &migration.name, &fill).await?;
                    guards.extend(held);
                    body.extend(writes);
                }
            }
        }
    }
    let mut sql = vec![CREATE_SQLITE.to_string()];
    sql.extend(guards);
    sql.extend(body);
    sql.push(format!(
        "INSERT INTO \"jadpo_migrations\" (\"name\", \"digest\", \"applied_at\") VALUES ({}, {}, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        quote(&migration.name),
        quote(&migration.digest)
    ));
    let mut transaction = database.begin().await?;
    match transaction.batch(&sql.join(";\n")).await {
        Err(StoreError::Statement(message))
            if jadpo_std::sqlite::preview::guard_failed(&message).is_some() =>
        {
            return Err(MigrateError::Store(StoreError::ConcurrentChange));
        }
        sent => sent?,
    }
    transaction.commit().await?;
    Ok(())
}

/// A D1 backfill worked out in Jadpo: its rows read now, each its key,
/// its version and the columns the backfill reads; the guards that fail
/// the batch unless the same rows, at the same versions, are there when
/// it runs; and the write of each row's values, `fill.write` taking the
/// key as `?1` and the values from `?2`. A row whose values are all
/// `none` is left as it is (chunk Q3b).
///
/// A field's stored values checked or rewritten (chunk Q20e) are read
/// with the value after the version: a check refuses the migration while
/// one doesn't read with the field's type now, writing nothing, and a
/// rewrite, a refit's among them, works out and writes only the rows whose
/// value the field's type or rules now refuse.
async fn fill_sqlite(
    database: &dyn Database,
    backfills: &dyn Backfills,
    migration: &str,
    fill: &jadpo_std::migration::Fill,
) -> Result<(Vec<String>, Vec<String>), MigrateError> {
    let fault = |what: String| MigrateError::Store(StoreError::Fault(what));
    let field = fill.field.as_str();
    let mut transaction = database.begin_read_only(Isolation::ReadCommitted).await?;
    let rows = transaction.query(&fill.read, &[]).await;
    let _ = transaction.rollback().await;
    let rows = rows?;
    let mut held: Vec<(String, i64)> = Vec::with_capacity(rows.len());
    let mut reads: Vec<&[SqlValue]> = Vec::with_capacity(rows.len());
    let mut values: Vec<&SqlValue> = Vec::new();
    for row in &rows {
        let [SqlValue::Uuid(key), SqlValue::Int8(version), rest @ ..] = row.as_slice() else {
            return Err(fault(format!(
                "`{field}`'s backfill read a row that doesn't start with its key and version"
            )));
        };
        held.push((jadpo_std::sqlite::value::uuid_text(key), *version));
        match fill.work {
            Work::Fill => reads.push(rest),
            Work::Check | Work::Rewrite => {
                let [value, rest @ ..] = rest else {
                    return Err(fault(format!(
                        "a check of `{field}` gave a row without its value"
                    )));
                };
                values.push(value);
                reads.push(rest);
            }
        }
    }
    let read = fill.read.trim();
    let guard = |condition: String| {
        format!(
            "SELECT json_extract('{{}}', CASE WHEN {condition} THEN '$' ELSE '{}0' END)",
            jadpo_std::sqlite::preview::GUARD
        )
    };
    let mut guards = vec![guard(format!(
        "(SELECT count(*) FROM ({read})) = {}",
        rows.len()
    ))];
    for chunk in held.chunks(GUARDED_ROWS) {
        let pairs: Vec<String> = chunk
            .iter()
            .map(|(key, version)| format!("('{key}', {version})"))
            .collect();
        guards.push(guard(format!(
            "(SELECT count(*) FROM ({read}) WHERE (\"id\", \"{}\") IN (VALUES {})) = {}",
            jadpo_std::sqlite::VERSION,
            pairs.join(", "),
            chunk.len()
        )));
    }
    if rows.is_empty() {
        return Ok((guards, Vec::new()));
    }
    // The rows to work out: every one a fill reads, and those whose value
    // the field's type or rules now refuse for a rewrite.
    let chosen: Vec<usize> = match fill.work {
        Work::Fill => (0..rows.len()).collect(),
        Work::Check | Work::Rewrite => {
            let refused = unread(backfills, migration, field, &values)?;
            if fill.work == Work::Check {
                let mut problems = refused.into_iter().flatten();
                if let Some(first) = problems.next() {
                    return Err(MigrateError::Unreadable {
                        name: migration.to_string(),
                        field: field.to_string(),
                        rows: 1 + problems.count() as u64,
                        first,
                    });
                }
                return Ok((guards, Vec::new()));
            }
            refused
                .iter()
                .enumerate()
                .filter(|(_, problem)| problem.is_some())
                .map(|(at, _)| at)
                .collect()
        }
    };
    if chosen.is_empty() {
        return Ok((guards, Vec::new()));
    }
    let worked: Vec<&[SqlValue]> = chosen
        .iter()
        .filter_map(|at| reads.get(*at).copied())
        .collect();
    let keys: Vec<&String> = chosen
        .iter()
        .filter_map(|at| held.get(*at).map(|(key, ..)| key))
        .collect();
    let values =
        backfills
            .work_out(migration, field, &worked)
            .map_err(|unworked| match unworked {
                Unworked::Unavailable => MigrateError::Unworked {
                    name: migration.to_string(),
                    field: field.to_string(),
                },
                Unworked::Stopped { at, reason } => MigrateError::BackfillStopped {
                    name: migration.to_string(),
                    field: field.to_string(),
                    record: keys.get(at).map(|key| (*key).clone()).unwrap_or_default(),
                    reason,
                },
            })?;
    if values.len() != keys.len() {
        return Err(fault(format!(
            "`{field}`'s backfill gave {} values for {} rows",
            values.len(),
            keys.len()
        )));
    }
    let mut writes = Vec::with_capacity(values.len());
    for (key, row) in keys.iter().zip(&values) {
        if row.iter().all(|value| matches!(value, SqlValue::Null(_))) {
            continue;
        }
        let mut literals = vec![jadpo_std::sqlite::value::literal(
            &jadpo_std::sqlite::value::Stored::Text((*key).clone()),
        )];
        for value in row {
            let stored = jadpo_std::sqlite::value::bind(value)
                .map_err(|what| fault(format!("D1 holds no form of {what} yet")))?;
            literals.push(jadpo_std::sqlite::value::literal(&stored));
        }
        writes.push(with_literals(&fill.write, &literals));
    }
    Ok((guards, writes))
}

/// `sql`, a statement of a migration's own with no text in quotes, with
/// each parameter `?n` replaced by `literals[n - 1]`.
fn with_literals(sql: &str, literals: &[String]) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '?' {
            out.push(c);
            continue;
        }
        let mut digits = String::new();
        while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
            digits.push(*d);
            chars.next();
        }
        match digits
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|at| literals.get(at))
        {
            Some(literal) => out.push_str(literal),
            None => {
                out.push('?');
                out.push_str(&digits);
            }
        }
    }
    out
}

/// Runs `sql`, statements of migration `name`, as one batch, but for
/// each search for the stored records a new unique rule would refuse,
/// which it runs where it stands: while one finds any, the migration is
/// refused, naming them (area 5, "Unique rules").
async fn batch_checking_keys(
    transaction: &mut dyn Transaction,
    name: &str,
    sql: &str,
) -> Result<(), MigrateError> {
    if !sql.contains(jadpo_std::migration::DUPLICATES_MARKER)
        && !sql.contains(jadpo_std::migration::BREAKS_MARKER)
    {
        return Ok(transaction.batch(sql).await?);
    }
    for piece in jadpo_std::migration::split_at_searches(sql) {
        match piece {
            SearchPiece::Sql(sql) => transaction.batch(&sql).await?,
            // Stored values a field's rules refuse, before the check
            // holding them is proved (chunk Q3c).
            SearchPiece::Breaks {
                field,
                rules,
                query,
            } => {
                let rows = transaction.query(&query, &[]).await?;
                let count = match rows.first().and_then(|row| row.first()) {
                    Some(SqlValue::Int8(n)) => u64::try_from(*n).unwrap_or(0),
                    _ => 0,
                };
                if count > 0 {
                    return Err(MigrateError::Breaks(Box::new(Breaks {
                        name: name.to_string(),
                        field,
                        rules,
                        rows: count,
                        find: query.replacen("SELECT count(*)", "SELECT \"id\"", 1),
                    })));
                }
            }
            SearchPiece::Duplicates { rule, query } => {
                let rows = transaction.query(&query, &[]).await?;
                let Some(first) = rows.first() else {
                    continue;
                };
                let (records, of) = match first.as_slice() {
                    [SqlValue::Text(ids), SqlValue::Int8(of)] => (
                        ids.split(' ').map(String::from).collect(),
                        u64::try_from(*of).unwrap_or(0),
                    ),
                    _ => (Vec::new(), 0),
                };
                return Err(MigrateError::Duplicates {
                    name: name.to_string(),
                    rule,
                    sets: u64::try_from(rows.len()).unwrap_or(u64::MAX),
                    records,
                    of,
                });
            }
        }
    }
    Ok(())
}

/// Records `migration` as applied.
async fn record(
    transaction: &mut dyn Transaction,
    migration: &Migration,
) -> Result<(), StoreError> {
    transaction
        .execute(
            "INSERT INTO jadpo_migrations (name, digest) VALUES ($1, $2)",
            &[
                SqlValue::Text(migration.name.clone()),
                SqlValue::Text(migration.digest.clone()),
            ],
        )
        .await?;
    Ok(())
}

/// How far a check of a structured field's stored values got in this
/// run (chunk 5.9c): it records nothing in the store, so a run stopped
/// during it checks every value again.
struct Checking {
    migration: String,
    step: usize,
    /// The key the last batch ended at.
    after: Option<[u8; 16]>,
    /// The values that didn't read, and the first one's problem.
    unread: u64,
    first: Option<String>,
}

/// What a run keeps between a migration's steps.
struct Tally<'t> {
    /// The steps in batches whose rows left have been counted.
    counted: &'t mut Vec<(String, usize)>,
    checking: &'t mut Vec<Checking>,
}

/// What one step of a migration filled in batches left to do.
enum Stepped {
    /// The migration is applied and recorded.
    Applied,
    /// It has steps left, or another deploy moved it on: look again.
    Again,
}

/// How long a step waits for a lock on a table before it lets go and tries
/// again. PostgreSQL makes every later read of the table wait behind a step
/// that waits to change it, so one long query elsewhere would otherwise
/// stop the running application for as long as it lasts. Said once a step
/// holds `jadpo_migrations`' lock, whose wait is for another deploy.
const WAIT_BRIEFLY: &str = "SET LOCAL lock_timeout = '2s'";

/// How many times a step is tried when other work holds what it needs, or
/// it meets a concurrent change (a deadlock with a request writing the same
/// rows), before applying stops.
const LOCK_ATTEMPTS: u32 = 10;

/// After attempt `attempt` at a step of `migration` let go of its locks:
/// waits for the requests held up behind it to run, or gives up.
async fn again(
    database: &dyn Database,
    migration: &Migration,
    attempt: u32,
) -> Result<(), MigrateError> {
    if attempt >= LOCK_ATTEMPTS {
        return Err(MigrateError::Busy {
            name: migration.name.clone(),
        });
    }
    database
        .query_once("SELECT pg_sleep(1) IS NULL", &[])
        .await?;
    Ok(())
}

/// Runs the next step of `migration`, which fills a backfill in batches,
/// in a transaction of its own at read committed: the table's lock
/// first, then the step and the record of how far it got.
async fn in_steps(
    database: &dyn Database,
    migration: &Migration,
    migrations: &[Migration],
    backfills: &dyn Backfills,
    tally: &mut Tally<'_>,
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Stepped, MigrateError> {
    let steps = migration.steps();
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut transaction = database.begin_at(Isolation::ReadCommitted).await?;
        let stepped = one_step(
            transaction.as_mut(),
            migration,
            migrations,
            &steps,
            backfills,
            tally,
            report,
        )
        .await;
        match stepped {
            Ok(Some(stepped)) => {
                transaction.commit().await?;
                if let Some(rows) = stepped.filled
                    && let Some(field) = stepped.field
                    && report(&Progress::Filled {
                        migration: &migration.name,
                        field,
                        rows,
                    })
                    .is_break()
                {
                    return Err(MigrateError::Stopped {
                        name: migration.name.clone(),
                    });
                }
                return Ok(if stepped.applied {
                    Stepped::Applied
                } else {
                    Stepped::Again
                });
            }
            Ok(None) => {
                transaction.rollback().await?;
                return Ok(Stepped::Again);
            }
            Err(MigrateError::Store(StoreError::ConcurrentChange)) => {
                let _ = transaction.rollback().await;
                again(database, migration, attempt).await?;
            }
            // Refused for a stored value its type no longer reads (chunk
            // 5.9c): every step before is a check, which changed nothing,
            // so the migration starts again from its first, and the next
            // run checks every value again.
            Err(error @ MigrateError::Unreadable { .. }) => {
                let _ = transaction.rollback().await;
                let mut transaction = database.begin_at(Isolation::ReadCommitted).await?;
                transaction
                    .batch("LOCK TABLE jadpo_migrations IN EXCLUSIVE MODE")
                    .await?;
                transaction
                    .execute(
                        "DELETE FROM jadpo_migration_steps WHERE name = $1",
                        &[SqlValue::Text(migration.name.clone())],
                    )
                    .await?;
                transaction.commit().await?;
                return Err(error);
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                return Err(error);
            }
        }
    }
}

/// What one step did.
struct OneStep<'s> {
    /// The migration is now applied.
    applied: bool,
    /// The field a batch filled, and how many rows it filled.
    field: Option<&'s str>,
    filled: Option<u64>,
}

/// One step of `migration`, under the table's lock: `None` when it is no
/// longer the next migration to apply.
async fn one_step<'s>(
    transaction: &mut dyn Transaction,
    migration: &Migration,
    migrations: &[Migration],
    steps: &'s [Step],
    backfills: &dyn Backfills,
    tally: &mut Tally<'_>,
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Option<OneStep<'s>>, MigrateError> {
    // The lock is the transaction's first statement, so nothing it reads
    // was decided before another deploy's step committed.
    transaction
        .batch("LOCK TABLE jadpo_migrations IN EXCLUSIVE MODE")
        .await?;
    let still = next(transaction, migrations).await?;
    if still.map(|m| &m.name) != Some(&migration.name) {
        return Ok(None);
    }
    transaction.batch(WAIT_BRIEFLY).await?;
    transaction.batch(CREATE_STEPS).await?;
    let rows = transaction
        .query(
            "SELECT digest, step, after FROM jadpo_migration_steps WHERE name = $1",
            &[SqlValue::Text(migration.name.clone())],
        )
        .await?;
    let (at, after) = match rows.first().map(Vec::as_slice) {
        None => (0usize, None),
        Some([SqlValue::Text(digest), SqlValue::Int4(step), after]) => {
            if digest != &migration.digest {
                return Err(MigrateError::Changed {
                    name: migration.name.clone(),
                });
            }
            let after = match after {
                SqlValue::Uuid(bytes) => Some(*bytes),
                _ => None,
            };
            (usize::try_from(*step).unwrap_or(0), after)
        }
        Some(_) => {
            return Err(MigrateError::Store(StoreError::Fault(
                "jadpo_migration_steps holds a row that isn't a digest, a step and a key".into(),
            )));
        }
    };
    let Some(step) = steps.get(at) else {
        return Err(MigrateError::Store(StoreError::Fault(format!(
            "jadpo_migration_steps says `{}` is at step {at}, past its last",
            migration.name
        ))));
    };
    let last = at + 1 == steps.len();
    match step {
        Step::Once(_) | Step::Mixed(_) => {
            let parts = match step {
                Step::Mixed(parts) => parts.clone(),
                Step::Once(sql) => vec![Part::Sql(sql.clone())],
                Step::Batches(_) => Vec::new(),
            };
            for part in &parts {
                match part {
                    Part::Sql(sql) => {
                        batch_checking_keys(transaction, &migration.name, sql).await?
                    }
                    // The rows written meanwhile, worked out in Jadpo
                    // with the table locked against writes (chunk 5.6b2).
                    Part::Fill(fill) => {
                        let rows = transaction.query(&fill.read, &[]).await?;
                        in_jadpo(
                            transaction,
                            backfills,
                            &migration.name,
                            &fill.field,
                            &rows,
                            &fill.write,
                        )
                        .await?;
                    }
                }
            }
            if last {
                finish(transaction, migration).await?;
            } else {
                progress(transaction, migration, at + 1, None).await?;
            }
            Ok(Some(OneStep {
                applied: last,
                field: None,
                filled: None,
            }))
        }
        Step::Batches(batches) if batches.work == Work::Check => {
            check_batch(
                transaction,
                migration,
                at,
                last,
                batches,
                backfills,
                tally,
                report,
            )
            .await
        }
        Step::Batches(batches) => {
            let counted = &mut *tally.counted;
            let key = (migration.name.clone(), at);
            if !counted.contains(&key) {
                let rows = transaction.query(&batches.count, &[]).await?;
                let left = match rows.first().and_then(|row| row.first()) {
                    Some(SqlValue::Int8(n)) => u64::try_from(*n).unwrap_or(0),
                    _ => 0,
                };
                counted.push(key);
                if report(&Progress::Filling {
                    migration: &migration.name,
                    field: &batches.field,
                    work: batches.work,
                    how: &batches.how,
                    left,
                    resumed: after.is_some(),
                })
                .is_break()
                {
                    return Err(MigrateError::Stopped {
                        name: migration.name.clone(),
                    });
                }
            }
            let rows = transaction
                .query(&batches.batch, &[SqlValue::Uuid(after.unwrap_or([0; 16]))])
                .await?;
            // In Jadpo (chunk 5.6b2): the batch's rows read, their values
            // worked out and written back.
            let rows = match &batches.write {
                None => rows,
                Some(write) => {
                    let ended = match rows.last().and_then(|row| row.first()) {
                        Some(SqlValue::Uuid(key)) => SqlValue::Uuid(*key),
                        _ => SqlValue::Null(SqlType::Uuid),
                    };
                    let filled = match batches.work {
                        Work::Rewrite => {
                            rewrite(
                                transaction,
                                backfills,
                                &migration.name,
                                &batches.field,
                                &rows,
                                write,
                            )
                            .await?
                        }
                        Work::Fill | Work::Check => {
                            in_jadpo(
                                transaction,
                                backfills,
                                &migration.name,
                                &batches.field,
                                &rows,
                                write,
                            )
                            .await?
                        }
                    };
                    vec![vec![ended, SqlValue::Int8(filled as i64)]]
                }
            };
            let (ended, filled) = match rows.first().map(Vec::as_slice) {
                Some([ended, SqlValue::Int8(filled)]) => (
                    match ended {
                        SqlValue::Uuid(bytes) => Some(*bytes),
                        _ => None,
                    },
                    u64::try_from(*filled).unwrap_or(0),
                ),
                _ => {
                    return Err(MigrateError::Store(StoreError::Fault(format!(
                        "a batch of `{}` gave {rows:?}, not the key it ended at and the rows it filled",
                        batches.field
                    ))));
                }
            };
            match ended {
                // No row left past the last batch: the next step.
                None => {
                    if last {
                        finish(transaction, migration).await?;
                    } else {
                        progress(transaction, migration, at + 1, None).await?;
                    }
                    Ok(Some(OneStep {
                        applied: last,
                        field: None,
                        filled: None,
                    }))
                }
                Some(ended) => {
                    progress(transaction, migration, at, Some(ended)).await?;
                    Ok(Some(OneStep {
                        applied: false,
                        field: Some(&batches.field),
                        filled: Some(filled),
                    }))
                }
            }
        }
    }
}

/// One batch of the check of a structured field's stored values (chunk
/// 5.9c): the next rows past where this run's last batch ended, each its
/// key and its value, read with the field's type now. Once no row is left
/// the step is done, or, when a value didn't read, the migration is
/// refused, with nothing of it applied, since its check is its first step.
#[allow(clippy::too_many_arguments)]
async fn check_batch<'s>(
    transaction: &mut dyn Transaction,
    migration: &Migration,
    at: usize,
    last: bool,
    batches: &'s jadpo_std::Batches,
    backfills: &dyn Backfills,
    tally: &mut Tally<'_>,
    report: &mut dyn FnMut(&Progress<'_>) -> ControlFlow<()>,
) -> Result<Option<OneStep<'s>>, MigrateError> {
    let found = tally
        .checking
        .iter()
        .position(|c| c.migration == migration.name && c.step == at);
    let index = match found {
        Some(index) => index,
        None => {
            let rows = transaction.query(&batches.count, &[]).await?;
            let left = match rows.first().and_then(|row| row.first()) {
                Some(SqlValue::Int8(n)) => u64::try_from(*n).unwrap_or(0),
                _ => 0,
            };
            if report(&Progress::Filling {
                migration: &migration.name,
                field: &batches.field,
                work: Work::Check,
                how: &batches.how,
                left,
                resumed: false,
            })
            .is_break()
            {
                return Err(MigrateError::Stopped {
                    name: migration.name.clone(),
                });
            }
            tally.checking.push(Checking {
                migration: migration.name.clone(),
                step: at,
                after: None,
                unread: 0,
                first: None,
            });
            tally.checking.len() - 1
        }
    };
    let after = tally.checking.get(index).and_then(|c| c.after);
    let rows = transaction
        .query(&batches.batch, &[SqlValue::Uuid(after.unwrap_or([0; 16]))])
        .await?;
    let Some(ended) = rows.last().and_then(|row| match row.first() {
        Some(SqlValue::Uuid(key)) => Some(*key),
        _ => None,
    }) else {
        // Every value is read: refused while one didn't read.
        let done = tally.checking.remove(index);
        if done.unread > 0 {
            return Err(MigrateError::Unreadable {
                name: migration.name.clone(),
                field: batches.field.clone(),
                rows: done.unread,
                first: done.first.unwrap_or_default(),
            });
        }
        if last {
            finish(transaction, migration).await?;
        } else {
            progress(transaction, migration, at + 1, None).await?;
        }
        return Ok(Some(OneStep {
            applied: last,
            field: None,
            filled: None,
        }));
    };
    let mut values: Vec<&SqlValue> = Vec::with_capacity(rows.len());
    for row in &rows {
        match row.get(1) {
            Some(value) => values.push(value),
            None => {
                return Err(MigrateError::Store(StoreError::Fault(format!(
                    "a check of `{}` gave a row without its value",
                    batches.field
                ))));
            }
        }
    }
    let unread = unread(backfills, &migration.name, &batches.field, &values)?;
    if let Some(checking) = tally.checking.get_mut(index) {
        for problem in unread.into_iter().flatten() {
            checking.unread += 1;
            checking.first.get_or_insert(problem);
        }
        checking.after = Some(ended);
    }
    Ok(Some(OneStep {
        applied: false,
        field: Some(&batches.field),
        filled: Some(rows.len() as u64),
    }))
}

/// Which of `values`, a structured field's stored JSON, its type as of
/// `migration` doesn't read, each with its problem (chunk 5.9c).
fn unread(
    backfills: &dyn Backfills,
    migration: &str,
    field: &str,
    values: &[&SqlValue],
) -> Result<Vec<Option<String>>, MigrateError> {
    let unread =
        backfills
            .unreadable(migration, field, values)
            .map_err(|unworked| match unworked {
                Unworked::Unavailable => MigrateError::Unchecked {
                    name: migration.to_string(),
                    field: field.to_string(),
                },
                Unworked::Stopped { reason, .. } => MigrateError::Store(StoreError::Fault(reason)),
            })?;
    if unread.len() != values.len() {
        return Err(MigrateError::Store(StoreError::Fault(format!(
            "`{field}`'s check gave {} answers for {} values",
            unread.len(),
            values.len()
        ))));
    }
    Ok(unread)
}

/// Rewrites, with `migration`'s backfill of `field` worked out in Jadpo,
/// the values among `rows` that the field's type doesn't read (chunk
/// 5.9c): each row its key, its value and then the columns the backfill
/// reads. How many it rewrote.
async fn rewrite(
    transaction: &mut dyn Transaction,
    backfills: &dyn Backfills,
    migration: &str,
    field: &str,
    rows: &[crate::Row],
    write: &str,
) -> Result<u64, MigrateError> {
    let mut values: Vec<&SqlValue> = Vec::with_capacity(rows.len());
    for row in rows {
        match row.get(1) {
            Some(value) => values.push(value),
            None => {
                return Err(MigrateError::Store(StoreError::Fault(format!(
                    "a rewrite of `{field}` gave a row without its value"
                ))));
            }
        }
    }
    let unread = unread(backfills, migration, field, &values)?;
    // The rows to rewrite, each its key and then the columns it reads.
    let chosen: Vec<crate::Row> = rows
        .iter()
        .zip(&unread)
        .filter(|(_, problem)| problem.is_some())
        .map(|(row, _)| {
            let mut kept = row.clone();
            kept.remove(1);
            kept
        })
        .collect();
    in_jadpo(transaction, backfills, migration, field, &chosen, write).await
}

/// Works out in Jadpo the values of `migration`'s backfill of `field` for
/// `rows`, each its key and then the columns the backfill reads, and
/// writes them back with `write`: how many rows it filled.
async fn in_jadpo(
    transaction: &mut dyn Transaction,
    backfills: &dyn Backfills,
    migration: &str,
    field: &str,
    rows: &[crate::Row],
    write: &str,
) -> Result<u64, MigrateError> {
    if rows.is_empty() {
        return Ok(0);
    }
    let fault = |what: String| MigrateError::Store(StoreError::Fault(what));
    let mut keys = Vec::with_capacity(rows.len());
    let mut reads: Vec<&[SqlValue]> = Vec::with_capacity(rows.len());
    for row in rows {
        match row.split_first() {
            Some((SqlValue::Uuid(key), rest)) => {
                keys.push(SqlValue::Uuid(*key));
                reads.push(rest);
            }
            _ => {
                return Err(fault(format!(
                    "a batch of `{field}` gave a row that doesn't start with its key"
                )));
            }
        }
    }
    let values =
        backfills
            .work_out(migration, field, &reads)
            .map_err(|unworked| match unworked {
                Unworked::Unavailable => MigrateError::Unworked {
                    name: migration.to_string(),
                    field: field.to_string(),
                },
                Unworked::Stopped { at, reason } => MigrateError::BackfillStopped {
                    name: migration.to_string(),
                    field: field.to_string(),
                    record: match keys.get(at) {
                        Some(SqlValue::Uuid(key)) => crate::read::uuid_text(key),
                        _ => String::new(),
                    },
                    reason,
                },
            })?;
    if values.len() != keys.len() {
        return Err(fault(format!(
            "`{field}`'s backfill gave {} values for {} rows",
            values.len(),
            keys.len()
        )));
    }
    // A converted field that may be `none` keeps `none` where its value
    // is, a row left as it is (chunk Q3b).
    let mut kept_keys = Vec::with_capacity(keys.len());
    let mut kept: Vec<Vec<SqlValue>> = Vec::with_capacity(values.len());
    for (key, row) in keys.into_iter().zip(values) {
        if row.iter().all(|value| matches!(value, SqlValue::Null(_))) {
            continue;
        }
        kept_keys.push(key);
        kept.push(row);
    }
    let Some(width) = kept.first().map(Vec::len) else {
        return Ok(0);
    };
    if kept.iter().any(|row| row.len() != width) {
        return Err(fault(format!(
            "`{field}`'s backfill gave rows of different widths"
        )));
    }
    let mut params = vec![SqlValue::Array(SqlType::Uuid, kept_keys)];
    for at in 0..width {
        let column: Vec<SqlValue> = kept.iter().filter_map(|row| row.get(at).cloned()).collect();
        let ty = column
            .iter()
            .find(|value| !matches!(value, SqlValue::Null(_)))
            .or(column.first())
            .map_or(SqlType::Text, SqlValue::ty);
        params.push(SqlValue::Array(ty, column));
    }
    let filled = transaction.execute(write, &params).await?;
    Ok(filled)
}

/// Records `migration`, filled in batches, as applied, and forgets how
/// far it got.
async fn finish(
    transaction: &mut dyn Transaction,
    migration: &Migration,
) -> Result<(), StoreError> {
    record(transaction, migration).await?;
    transaction
        .execute(
            "DELETE FROM jadpo_migration_steps WHERE name = $1",
            &[SqlValue::Text(migration.name.clone())],
        )
        .await?;
    Ok(())
}

/// Records that `migration` is at step `step`, its batches past `after`.
async fn progress(
    transaction: &mut dyn Transaction,
    migration: &Migration,
    step: usize,
    after: Option<[u8; 16]>,
) -> Result<(), StoreError> {
    transaction
        .execute(
            "INSERT INTO jadpo_migration_steps (name, digest, step, after) VALUES ($1, $2, $3, $4) ON CONFLICT (name) DO UPDATE SET step = EXCLUDED.step, after = EXCLUDED.after",
            &[
                SqlValue::Text(migration.name.clone()),
                SqlValue::Text(migration.digest.clone()),
                SqlValue::Int4(i32::try_from(step).unwrap_or(i32::MAX)),
                after.map_or(SqlValue::Null(jadpo_std::SqlType::Uuid), SqlValue::Uuid),
            ],
        )
        .await?;
    Ok(())
}

/// The start-up check for extensions (area 21, "Without pgvector"): the
/// store has every extension the migrations it applied created, so an
/// application whose vectors need pgvector refuses a database without it
/// rather than failing on its first search.
pub async fn has_extensions(
    database: &dyn Database,
    migrations: &[Migration],
) -> Result<(), MigrateError> {
    let mut transaction = database.begin().await?;
    let found = async {
        let standing = compare(&recorded(transaction.as_mut(), false).await?, migrations)?;
        for name in &standing.applied {
            let Some(migration) = migrations.iter().find(|m| &m.name == name) else {
                continue;
            };
            for extension in migration.extensions() {
                let rows = transaction
                    .query(
                        "SELECT 1 FROM pg_extension WHERE extname = $1",
                        &[SqlValue::Text(extension.clone())],
                    )
                    .await?;
                if rows.is_empty() {
                    return Err(MigrateError::ExtensionMissing { extension });
                }
            }
        }
        new_enough(transaction.as_mut(), migrations, &standing.applied).await
    }
    .await;
    let _ = transaction.rollback().await;
    found
}

/// Whether the database server offers each extension the migrations
/// `names` need at the version they need it (pgvector 0.8.0 once one
/// builds an HNSW index, chunk 5.5v1b): the version its server would load,
/// `pg_available_extensions.default_version`, since the settings a query
/// turns on come from the library the server has, whichever version the
/// database last installed.
async fn new_enough(
    transaction: &mut dyn Transaction,
    migrations: &[Migration],
    names: &[String],
) -> Result<(), MigrateError> {
    let mut needed: Vec<(String, [u32; 3])> = Vec::new();
    for name in names {
        let Some(migration) = migrations.iter().find(|m| &m.name == name) else {
            continue;
        };
        for (extension, least) in migration.least_versions() {
            match needed.iter_mut().find(|(e, _)| *e == extension) {
                Some((_, most)) => *most = (*most).max(least),
                None => needed.push((extension, least)),
            }
        }
    }
    for (extension, least) in needed {
        let rows = transaction
            .query(
                "SELECT default_version FROM pg_available_extensions WHERE name = $1",
                &[SqlValue::Text(extension.clone())],
            )
            .await?;
        let Some(Some(SqlValue::Text(found))) = rows.first().map(|row| row.first()) else {
            return Err(MigrateError::ExtensionMissing { extension });
        };
        if jadpo_std::migration::version(found).is_none_or(|version| version < least) {
            return Err(MigrateError::ExtensionOutdated {
                extension,
                found: found.clone(),
                least: jadpo_std::migration::version_text(least),
            });
        }
    }
    Ok(())
}

/// Whether the database offers every extension a migration not yet
/// applied creates: one installed or one its server could install
/// (`pg_available_extensions`), which the role applying migrations may
/// create ([`may_create`]).
async fn offers_every_extension(
    transaction: &mut dyn Transaction,
    migrations: &[Migration],
) -> Result<Standing, MigrateError> {
    let standing = compare(&recorded(transaction, false).await?, migrations)?;
    for name in &standing.pending {
        let Some(migration) = migrations.iter().find(|m| &m.name == name) else {
            continue;
        };
        for extension in migration.extensions() {
            let rows = transaction
                .query(
                    "SELECT 1 FROM pg_available_extensions WHERE name = $1",
                    &[SqlValue::Text(extension.clone())],
                )
                .await?;
            if rows.is_empty() {
                return Err(MigrateError::ExtensionMissing { extension });
            }
            if PRELOADED.contains(&extension.as_str())
                && !preloaded(transaction, &extension).await?
            {
                return Err(MigrateError::ExtensionNotPreloaded { extension });
            }
            may_create(transaction, &extension).await?;
        }
    }
    Ok(standing)
}

/// The extensions a server must load when it starts, through its
/// `shared_preload_libraries`, before a database can create them.
const PRELOADED: [&str; 1] = ["timescaledb"];

/// Whether the server loaded `extension`'s library when it started: one
/// of the libraries `shared_preload_libraries` names.
async fn preloaded(
    transaction: &mut dyn Transaction,
    extension: &str,
) -> Result<bool, MigrateError> {
    let rows = transaction
        .query("SELECT current_setting('shared_preload_libraries')", &[])
        .await?;
    let Some(Some(SqlValue::Text(libraries))) = rows.first().map(|row| row.first()) else {
        return Ok(false);
    };
    Ok(libraries
        .split(',')
        .map(|library| library.trim().trim_matches('"'))
        .any(|library| library == extension))
}

/// Whether the role may create `extension`, where the database hasn't it
/// yet: created in a savepoint and undone, since whether a role may
/// create an extension that isn't trusted (PostGIS) depends on the server
/// and the provider's roles, so trying it is the one sure test. A role
/// that can't is refused before anything runs (area 20, "A store with no
/// PostGIS"; chunk 5.5u4).
async fn may_create(
    transaction: &mut dyn Transaction,
    extension: &str,
) -> Result<(), MigrateError> {
    let installed = transaction
        .query(
            "SELECT 1 FROM pg_extension WHERE extname = $1",
            &[SqlValue::Text(extension.to_string())],
        )
        .await?;
    if !installed.is_empty() {
        return Ok(());
    }
    transaction.savepoint().await?;
    let created = transaction
        .batch(&format!(
            "CREATE EXTENSION IF NOT EXISTS \"{}\"",
            extension.replace('"', "\"\"")
        ))
        .await;
    transaction.rollback_to_savepoint().await?;
    match created {
        Ok(()) => Ok(()),
        Err(StoreError::Unavailable) => Err(MigrateError::Store(StoreError::Unavailable)),
        Err(_) => Err(MigrateError::ExtensionNotCreatable {
            extension: extension.to_string(),
        }),
    }
}

/// The first migration still to apply, under the table's lock.
async fn next<'m>(
    transaction: &mut dyn Transaction,
    migrations: &'m [Migration],
) -> Result<Option<&'m Migration>, MigrateError> {
    let found = recorded(transaction, true).await?;
    let standing = compare(&found, migrations)?;
    Ok(standing
        .pending
        .first()
        .and_then(|name| migrations.iter().find(|m| &m.name == name)))
}

/// The migrations the store records, in order, locked against another
/// deploy when `lock`. A store that has never been migrated records none.
async fn recorded(
    transaction: &mut dyn Transaction,
    lock: bool,
) -> Result<Vec<(String, String)>, MigrateError> {
    let exists = transaction
        .query("SELECT to_regclass('jadpo_migrations') IS NOT NULL", &[])
        .await?;
    if !matches!(
        exists.first().and_then(|row| row.first()),
        Some(SqlValue::Bool(true))
    ) {
        return Ok(Vec::new());
    }
    if lock {
        transaction
            .batch("LOCK TABLE jadpo_migrations IN EXCLUSIVE MODE")
            .await?;
    }
    named(transaction.query(RECORDED, &[]).await?)
}

/// Every migration a database records, by name.
const RECORDED: &str = "SELECT name, digest FROM jadpo_migrations ORDER BY name";

/// [`RECORDED`], and whether nobody is in the erasure log.
const RECORDED_AND_ERASED: &str = "SELECT name, digest, NOT EXISTS (SELECT 1 FROM jadpo_erasure_log) FROM jadpo_migrations ORDER BY name";

/// The names and digests [`RECORDED`] gave.
fn named(rows: Vec<Row>) -> Result<Vec<(String, String)>, MigrateError> {
    let mut found = Vec::new();
    for row in rows {
        match (row.first(), row.get(1)) {
            (Some(SqlValue::Text(name)), Some(SqlValue::Text(digest))) => {
                found.push((name.clone(), digest.clone()));
            }
            _ => {
                return Err(MigrateError::Store(StoreError::Fault(
                    "jadpo_migrations holds a row that isn't a name and a digest".into(),
                )));
            }
        }
    }
    Ok(found)
}

fn compare(found: &[(String, String)], migrations: &[Migration]) -> Result<Standing, MigrateError> {
    for (name, digest) in found {
        match migrations.iter().find(|m| &m.name == name) {
            None => return Err(MigrateError::Unknown { name: name.clone() }),
            Some(m) if &m.digest != digest => {
                return Err(MigrateError::Changed { name: name.clone() });
            }
            Some(_) => {}
        }
    }
    let mut applied = Vec::new();
    let mut pending = Vec::new();
    for migration in migrations {
        if found.iter().any(|(name, _)| name == &migration.name) {
            if let Some(missing) = pending.first() {
                return Err(MigrateError::OutOfOrder {
                    name: migration.name.clone(),
                    missing: String::clone(missing),
                });
            }
            applied.push(migration.name.clone());
        } else {
            pending.push(migration.name.clone());
        }
    }
    Ok(Standing { applied, pending })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(name: &str, digest: &str) -> Migration {
        Migration {
            name: name.into(),
            digest: digest.into(),
            sql: String::new(),
        }
    }

    fn found(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        rows.iter()
            .map(|(n, d)| (n.to_string(), d.to_string()))
            .collect()
    }

    #[test]
    fn a_store_is_compared_with_the_projects_migrations() {
        let project = [m("a", "1"), m("b", "2"), m("c", "3")];
        assert_eq!(
            compare(&found(&[("a", "1")]), &project),
            Ok(Standing {
                applied: vec!["a".into()],
                pending: vec!["b".into(), "c".into()],
            })
        );
        assert_eq!(
            compare(&found(&[("a", "9")]), &project),
            Err(MigrateError::Changed { name: "a".into() })
        );
        assert_eq!(
            compare(&found(&[("z", "1")]), &project),
            Err(MigrateError::Unknown { name: "z".into() })
        );
        assert_eq!(
            compare(&found(&[("a", "1"), ("c", "3")]), &project),
            Err(MigrateError::OutOfOrder {
                name: "c".into(),
                missing: "b".into(),
            })
        );
    }
}
