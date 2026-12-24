//! A D1 store's schema as SQLite holds it (area 5, "Actions on D1"; chunk
//! Q20): the tables the D1 driver reads and names refusals by
//! ([`tables`]), and the SQL a migration runs there, its `sqlite.sql`
//! ([`migration_sql`]).
//!
//! SQLite can't add a constraint to a table it already holds, so a table
//! is created whole: its primary key, unique constraints, foreign keys and
//! checks inside `CREATE TABLE`, and each entity's table with its row
//! version, [`jadpo_std::sqlite::VERSION`], last. A later migration adds a
//! table, an optional column or an index as it is; any other change makes
//! the table again (chunk Q20d), after the backfills that fill its new
//! required columns, each worked out in Jadpo or given by `UPDATE`.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_std::sqlite::{self, Constraint, Tables};

use crate::migration::{Decided, Needed, NeededKind, Refusal, Sql, Statement, decisions_needed};
use crate::schema::{Change, Check, Holds, OnDelete, Schema, Store, Table, changes};
use jadpo_std::SqlType;

/// The driver's name a D1 store's snapshot records.
pub const DRIVER: &str = "d1";

/// Whether `store` is on D1.
pub fn is_sqlite(store: &Store) -> bool {
    store.driver == DRIVER
}

/// The SQL files a migration to `schema` holds: `postgres.sql` unless
/// every store is on D1, and `sqlite.sql` when any is.
pub fn files(schema: &Schema) -> (bool, bool) {
    let d1 = schema
        .stores
        .values()
        .filter(|store| is_sqlite(store))
        .count();
    (d1 == 0 || d1 < schema.stores.len(), d1 > 0)
}

/// `schema` with only its stores on D1, or (`d1` false) only its others.
pub fn stores_on(schema: &Schema, d1: bool) -> Schema {
    Schema {
        stores: schema
            .stores
            .iter()
            .filter(|(_, store)| is_sqlite(store) == d1)
            .map(|(name, store)| (name.clone(), store.clone()))
            .collect(),
    }
}

/// `store`'s tables as the D1 driver reads them: each column with the type
/// it is read as, its unique constraints and its foreign keys by name, and
/// whether it keeps a row version. A column of a type D1 holds no form of
/// is left out, as its migration refuses it.
pub fn tables(store: &Store) -> Tables {
    let mut tables = Vec::new();
    for (name, table) in &store.tables {
        let columns = table
            .ordered()
            .into_iter()
            .filter_map(|(column, def)| {
                Some(sqlite::Column {
                    name: column.clone(),
                    ty: sqlite::column_type(&def.sql_type)?,
                    default: def.default.clone(),
                })
            })
            .collect();
        let mut unique = vec![Constraint {
            name: table.primary_key.name.clone(),
            columns: table.primary_key.columns.clone(),
            table: None,
            restricts: false,
        }];
        unique.extend(table.unique.iter().map(|(name, key)| Constraint {
            name: name.clone(),
            columns: key.columns.clone(),
            table: None,
            restricts: false,
        }));
        let references = table
            .foreign_keys
            .iter()
            .map(|(name, key)| Constraint {
                name: name.clone(),
                columns: key.columns.clone(),
                table: Some(key.table.clone()),
                restricts: key.on_delete == OnDelete::Restrict,
            })
            .collect();
        tables.push(sqlite::Table {
            name: name.clone(),
            columns,
            versioned: versioned(table),
            unique,
            references,
        });
    }
    Tables { tables }
}

/// Whether `table` keeps a row version: an entity's.
fn versioned(table: &Table) -> bool {
    matches!(table.holds, Holds::Entity(_))
}

/// The SQL from `before` to `after` for their stores on D1, written for
/// SQLite, with `decided` giving each decision the migration needs, as
/// [`crate::migration::migration_sql`] takes it; what it can't make yet
/// is refused.
///
/// SQLite changes a table it already holds only by adding a column, so
/// any other change makes the table again (area 5, "Actions on D1"):
/// each column the migration adds is added first, as optional, so a
/// backfill can fill it; then, with foreign keys checked only at the
/// batch's end, the table is created under another name as the snapshot
/// now has it, every row is copied into it with its row version, the old
/// table goes and the new one takes its name, and its indexes are made
/// again. Every table whose references reach it is made again with it,
/// so that dropping the old table deletes no row of theirs and leaves no
/// reference to a table that is gone.
pub fn migration_sql(
    before: &Schema,
    after: &Schema,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
) -> Result<Sql, Vec<Refusal>> {
    let before = stores_on(before, true);
    let after = stores_on(after, true);
    let needed = decisions_needed(&before, &after);
    let mut out = Sql::default();
    let mut refusals = Vec::new();
    let not_yet = |change: String, reason: &str| Refusal {
        change,
        reason: reason.to_string(),
    };
    for (store, now) in &after.stores {
        let was = before.stores.get(store);
        let held = |table: &str| was.and_then(|s| s.tables.get(table));
        // The tables made again, and those whose references reach them.
        let mut rebuilt: BTreeSet<String> = now
            .tables
            .iter()
            .filter(|(name, def)| held(name).is_some_and(|old| needs_rebuild(old, def)))
            .map(|(name, _)| name.clone())
            .collect();
        loop {
            let reaching: Vec<String> = now
                .tables
                .iter()
                .filter(|(name, def)| {
                    !rebuilt.contains(*name)
                        && held(name).is_some_and(|old| {
                            old.foreign_keys
                                .values()
                                .chain(def.foreign_keys.values())
                                .any(|key| rebuilt.contains(&key.table))
                        })
                })
                .map(|(name, _)| name.clone())
                .collect();
            if reaching.is_empty() {
                break;
            }
            rebuilt.extend(reaching);
        }
        let mut phases = Phases::default();
        for change in changes(&before, &after) {
            if change.table().0 != store {
                continue;
            }
            match &change {
                Change::AddStore { .. } | Change::RetireTable { .. } => {}
                Change::AddTable { table, .. } => {
                    let Some(def) = now.tables.get(table) else {
                        continue;
                    };
                    match create_table(table, table, def, &|target| target.to_string()) {
                        Ok(sql) => phases.create.push(Statement {
                            sql,
                            does: "create table",
                        }),
                        Err(refused) => refusals.extend(refused),
                    }
                    for name in def.indexes.keys() {
                        match create_index(table, name, def) {
                            Ok(statement) => phases.indexes.push(statement),
                            Err(refused) => refusals.push(refused),
                        }
                    }
                }
                // A retired table goes for good, with its rows.
                Change::DropTable { table, .. } => phases.drop.push(Statement {
                    sql: format!("DROP TABLE {}", sqlite::quoted(table)),
                    does: "drop table",
                }),
                Change::AddColumn { table, column, .. } => {
                    let Some(def) = now.tables.get(table) else {
                        continue;
                    };
                    // Added as optional to a table made again, which makes
                    // it required once its backfill has filled it.
                    let optional = rebuilt.contains(table);
                    match column_def(table, column, def, optional) {
                        Ok(sql) => phases.add.push(Statement {
                            sql: format!("ALTER TABLE {} ADD COLUMN {sql}", sqlite::quoted(table)),
                            does: "add column",
                        }),
                        Err(refused) => refusals.push(refused),
                    }
                }
                // A table made again has its indexes made again with it.
                Change::AddIndex { table, name, .. }
                    if held(table).is_some() && !rebuilt.contains(table) =>
                {
                    if let Some(def) = now.tables.get(table) {
                        match create_index(table, name, def) {
                            Ok(statement) => phases.indexes.push(statement),
                            Err(refused) => refusals.push(refused),
                        }
                    }
                }
                Change::DropIndex { table, name, .. } if !rebuilt.contains(table) => {
                    phases.add.insert(
                        0,
                        Statement {
                            sql: format!("DROP INDEX {}", sqlite::quoted(name)),
                            does: "drop index",
                        },
                    );
                }
                Change::ReviveTable { .. } => refusals.push(not_yet(
                    describe(&change),
                    "Bringing a retired table back isn't built for a D1 store yet.",
                )),
                // What a table made again, or a new one, holds.
                _ => {}
            }
        }
        for need in needed.iter().filter(|need| &need.store == store) {
            match fill(need, now, held(&need.table), decided) {
                Ok(statements) => phases.fill.extend(statements),
                Err(refused) => refusals.push(refused),
            }
        }
        if !rebuilt.is_empty() {
            match rebuild(now, was, &rebuilt) {
                Ok((statements, indexes)) => {
                    phases.rebuild = statements;
                    phases.indexes.splice(0..0, indexes);
                }
                Err(refused) => refusals.extend(refused),
            }
        }
        let statements = phases.into_statements();
        if !statements.is_empty() {
            out.stores.insert(store.clone(), statements);
        }
    }
    if refusals.is_empty() {
        Ok(out)
    } else {
        Err(refusals)
    }
}

/// A store's statements, by when they run.
#[derive(Default)]
struct Phases {
    drop: Vec<Statement>,
    create: Vec<Statement>,
    add: Vec<Statement>,
    fill: Vec<Statement>,
    rebuild: Vec<Statement>,
    indexes: Vec<Statement>,
}

impl Phases {
    fn into_statements(self) -> Vec<Statement> {
        [
            self.drop,
            self.create,
            self.add,
            self.fill,
            self.rebuild,
            self.indexes,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// Whether SQLite holds `new` only once the table `old` is made again: a
/// column gone, or declared otherwise (its type, whether it is required,
/// the value it starts with), a required column with no value to start
/// with added, or a key, a unique rule, a reference or a check changed.
fn needs_rebuild(old: &Table, new: &Table) -> bool {
    let declared = |column: &crate::schema::Column| {
        (
            sqlite::column_type(&column.sql_type),
            column.nullable,
            column.default.clone(),
        )
    };
    old.columns
        .keys()
        .any(|name| !new.columns.contains_key(name))
        || new
            .columns
            .iter()
            .any(|(name, column)| match old.columns.get(name) {
                Some(was) => declared(was) != declared(column),
                None => !column.nullable && column.default.is_none(),
            })
        || old.primary_key != new.primary_key
        || old.unique != new.unique
        || old.foreign_keys != new.foreign_keys
        || held_checks(old) != held_checks(new)
}

/// The checks `def`'s table holds on SQLite, each one's condition.
fn held_checks(def: &Table) -> BTreeMap<&String, String> {
    def.checks
        .iter()
        .filter_map(|(name, check)| match check_condition(check, def) {
            Held::Exactly(condition) => Some((name, condition)),
            Held::ByTheApplication | Held::Not => None,
        })
        .collect()
}

/// The name a table is created under while it is made again.
fn rebuilding(table: &str) -> String {
    format!("{table}__new")
}

/// The statements making `tables` of `store` again, and their indexes:
/// each created under another name, referring to the others by theirs,
/// filled with every row of the old one, which goes, children first, and
/// renamed, which renames each reference to it.
fn rebuild(
    store: &Store,
    was: Option<&Store>,
    tables: &BTreeSet<String>,
) -> Result<(Vec<Statement>, Vec<Statement>), Vec<Refusal>> {
    let mut refusals = Vec::new();
    let mut out = vec![Statement {
        sql: "PRAGMA defer_foreign_keys = on".into(),
        does: "check references at the end",
    }];
    let mut indexes = Vec::new();
    let target = |name: &str| {
        if tables.contains(name) {
            rebuilding(name)
        } else {
            name.to_string()
        }
    };
    for name in tables {
        let Some(def) = store.tables.get(name) else {
            continue;
        };
        match create_table(&rebuilding(name), name, def, &target) {
            Ok(sql) => out.push(Statement {
                sql,
                does: "make table again",
            }),
            Err(refused) => refusals.extend(refused),
        }
        for index in def.indexes.keys() {
            match create_index(name, index, def) {
                Ok(statement) => indexes.push(statement),
                Err(refused) => refusals.push(refused),
            }
        }
    }
    for name in tables {
        let Some(def) = store.tables.get(name) else {
            continue;
        };
        let mut columns: Vec<String> = def
            .ordered()
            .into_iter()
            .map(|(column, _)| sqlite::quoted(column))
            .collect();
        if versioned(def) {
            columns.push(sqlite::quoted(sqlite::VERSION));
        }
        let columns = columns.join(", ");
        out.push(Statement {
            sql: format!(
                "INSERT INTO {} ({columns}) SELECT {columns} FROM {}",
                sqlite::quoted(&rebuilding(name)),
                sqlite::quoted(name)
            ),
            does: "copy rows",
        });
    }
    // A table another refers to goes after it: dropping a table deletes
    // its rows first, and a row referring to one of them would be
    // deleted or kept from going with it.
    let refers = |from: &str, to: &str| {
        from != to
            && was
                .and_then(|s| s.tables.get(from))
                .is_some_and(|t| t.foreign_keys.values().any(|key| key.table == to))
    };
    let mut left: Vec<&String> = tables.iter().collect();
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|name| !left.iter().any(|other| refers(other, name)))
            .unwrap_or(0);
        let name = left.remove(at);
        out.push(Statement {
            sql: format!("DROP TABLE {}", sqlite::quoted(name)),
            does: "drop table made again",
        });
    }
    for name in tables {
        out.push(Statement {
            sql: format!(
                "ALTER TABLE {} RENAME TO {}",
                sqlite::quoted(&rebuilding(name)),
                sqlite::quoted(name)
            ),
            does: "rename table made again",
        });
    }
    if refusals.is_empty() {
        Ok((out, indexes))
    } else {
        Err(refusals)
    }
}

/// What filling `need`'s column takes on D1, before its table is made
/// again with the column required: a value worked out in Jadpo for each
/// row, or the same value for every row, given by `UPDATE`. A backfill
/// with a SQL form is worked out in Jadpo too, since a SQL form is
/// PostgreSQL's (area 19, "SQL forms"). Nothing while the decision is
/// still to make.
fn fill(
    need: &Needed,
    store: &Store,
    old: Option<&Table>,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
) -> Result<Vec<Statement>, Refusal> {
    let not_yet = |what: &str| Refusal {
        change: format!("`{}`", need.key()),
        reason: format!("{what}, which isn't built for a D1 store yet."),
    };
    let Some(def) = store.tables.get(&need.table) else {
        return Ok(Vec::new());
    };
    match need.kind {
        NeededKind::Backfill => {}
        NeededKind::Retire | NeededKind::RetireEntity | NeededKind::DropEntity => {
            return Ok(Vec::new());
        }
        NeededKind::DropField => return Ok(Vec::new()),
        NeededKind::Refit | NeededKind::Unreadable => {
            return rewrite(need, def, decided).map_err(|what| not_yet(&what));
        }
    }
    // The field's columns, from its first.
    let columns: Vec<(&String, &crate::schema::Column)> = def
        .ordered()
        .into_iter()
        .filter(|(_, column)| {
            !column.retired && column.field.as_deref() == Some(need.field.as_str())
        })
        .collect();
    let Some((first, _)) = columns.first() else {
        return Ok(Vec::new());
    };
    let version = def
        .columns
        .iter()
        .find(|(_, column)| column.version && !column.retired)
        .map(|(name, _)| name.as_str());
    match decided(need) {
        None => Ok(Vec::new()),
        // A converted field that may be `none`, given `none`: its new
        // column starts empty.
        Some(Decided::Backfill(value)) if value.starts_with("NULL") => Ok(Vec::new()),
        Some(Decided::Backfill(value)) => {
            let mut sql = jadpo_sql::table::fill(
                &need.table,
                first,
                &value,
                &[jadpo_sql::table::is_null(first)],
            );
            if let Some(version) = version {
                sql = jadpo_sql::table::with_bump(
                    &sql,
                    &jadpo_sql::table::version_bump(&need.table, version),
                );
            }
            let translated = sqlite::translate(&sql, &tables(store))
                .map_err(|why| not_yet(&format!("Its backfill is `{value}`: {why}")))?;
            Ok(vec![Statement {
                sql: translated.sql,
                does: "fill existing rows",
            }])
        }
        Some(Decided::InJadpo { reads, .. }) => {
            if def.primary_key.columns != ["id"] {
                return Err(not_yet("Its records are keyed by more than an `id`"));
            }
            let mut read: Vec<String> = vec![sqlite::quoted("id"), sqlite::quoted(sqlite::VERSION)];
            read.extend(reads.iter().map(|column| sqlite::quoted(column)));
            let table = sqlite::quoted(&need.table);
            // A column the table already held fills its rows without a
            // value; a new one fills every row.
            let filter = if old.is_some_and(|old| old.columns.contains_key(*first)) {
                format!(" WHERE {} IS NULL", sqlite::quoted(first))
            } else {
                String::new()
            };
            let mut set: Vec<String> = columns
                .iter()
                .enumerate()
                .map(|(at, (column, _))| format!("{} = ?{}", sqlite::quoted(column), at + 2))
                .collect();
            set.push(format!(
                "{v} = {v} + 1",
                v = sqlite::quoted(sqlite::VERSION)
            ));
            if let Some(version) = version {
                set.push(format!("{v} = {v} + 1", v = sqlite::quoted(version)));
            }
            Ok(vec![Statement {
                sql: format!(
                    "{marker}{field} {how}: each row read, worked out in Jadpo and written in this batch, held to the version it was read at\n\
                     SELECT {read} FROM {table}{filter} ORDER BY \"id\";\n\
                     UPDATE {table} SET {set} WHERE \"id\" = ?1",
                    marker = jadpo_std::FILL_MARKER,
                    field = need.key(),
                    how = jadpo_std::IN_JADPO,
                    read = read.join(", "),
                    set = set.join(", "),
                ),
                does: "fill existing rows in Jadpo",
            }])
        }
        Some(Decided::Computed(_)) => Err(not_yet(
            "Its backfill has a SQL form, which is PostgreSQL's: on D1 it is worked out in Jadpo",
        )),
        Some(Decided::Retired | Decided::Dropped) => Ok(Vec::new()),
    }
}

/// A field's stored values on D1 that its type may no longer read, or its
/// rules no longer allow (chunk Q20e): each read with its row version and
/// checked in Jadpo with the field's type and rules now. A refit, or a
/// structured field's rewrite, works out in Jadpo the backfill's value
/// of each that is refused and writes it in the migration's batch, held to
/// the version it was read at; a structured field with no backfill is
/// only checked, the migration refused while one doesn't read. Nothing
/// while a refit's decision is still to make; why it can't be done, else.
fn rewrite(
    need: &Needed,
    def: &Table,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
) -> Result<Vec<Statement>, String> {
    let made = decided(need);
    let checks = need.kind == NeededKind::Unreadable && made.is_none();
    let (reads, code) = match made {
        Some(Decided::InJadpo { reads, code, .. }) => (reads, code),
        None if checks => (Vec::new(), String::new()),
        None => return Ok(Vec::new()),
        Some(Decided::Computed(_) | Decided::Backfill(_)) => {
            return Err(
                "Its backfill would be given by SQL, which is PostgreSQL's: on D1 it is worked out in Jadpo".into(),
            );
        }
        Some(Decided::Retired | Decided::Dropped) => return Ok(Vec::new()),
    };
    if def.primary_key.columns != ["id"] {
        return Err("Its records are keyed by more than an `id`".into());
    }
    let table = sqlite::quoted(&need.table);
    let value = sqlite::quoted(&need.column);
    let mut read = vec![
        sqlite::quoted("id"),
        sqlite::quoted(sqlite::VERSION),
        value.clone(),
    ];
    read.extend(reads.iter().map(|column| sqlite::quoted(column)));
    let read = format!(
        "SELECT {} FROM {table} WHERE {value} IS NOT NULL ORDER BY \"id\"",
        read.join(", ")
    );
    let field = need.key();
    let what = if need.kind == NeededKind::Refit {
        "rules"
    } else {
        "type"
    };
    if checks {
        return Ok(vec![Statement {
            sql: format!(
                "{marker}{field} {how}: each stored value read with its row version and checked with the field's type now, the migration refused while one doesn't read\n{read}",
                marker = jadpo_std::FILL_MARKER,
                how = jadpo_std::CHECKED_IN_JADPO,
            ),
            does: "check stored values in Jadpo",
        }]);
    }
    // The field's columns, from its first, each given a value.
    let columns: Vec<&String> = def
        .ordered()
        .into_iter()
        .filter(|(_, column)| {
            !column.retired && column.field.as_deref() == Some(need.field.as_str())
        })
        .map(|(name, _)| name)
        .collect();
    let mut set: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(at, column)| format!("{} = ?{}", sqlite::quoted(column), at + 2))
        .collect();
    set.push(format!(
        "{v} = {v} + 1",
        v = sqlite::quoted(sqlite::VERSION)
    ));
    if let Some((version, _)) = def
        .columns
        .iter()
        .find(|(_, column)| column.version && !column.retired)
    {
        set.push(format!("{v} = {v} + 1", v = sqlite::quoted(version)));
    }
    Ok(vec![Statement {
        sql: format!(
            "{marker}{field} {how}: each stored value read with its row version and checked with the field's {what} now, those they refuse worked out in Jadpo and written in this batch, held to the version it was read at; its code's digest {code}\n\
             {read};\n\
             UPDATE {table} SET {set} WHERE \"id\" = ?1",
            marker = jadpo_std::FILL_MARKER,
            how = jadpo_std::REWRITTEN_IN_JADPO,
            set = set.join(", "),
        ),
        does: if need.kind == NeededKind::Refit {
            "replace values no longer allowed in Jadpo"
        } else {
            "rewrite values no longer read in Jadpo"
        },
    }])
}

/// A change as a person reads it.
fn describe(change: &Change) -> String {
    match change {
        Change::AddStore { store } => format!("store `{store}` added"),
        Change::AddTable { table, .. } => format!("table `{table}` added"),
        Change::DropTable { table, .. } => format!("table `{table}` dropped"),
        Change::RetireTable { table, .. } => format!("table `{table}` retired"),
        Change::ReviveTable { table, .. } => format!("table `{table}` revived"),
        Change::AddColumn { table, column, .. } => format!("column `{table}.{column}` added"),
        Change::RemoveColumn { table, column, .. } => {
            format!("column `{table}.{column}` removed")
        }
        Change::AlterColumn { table, column, .. } => {
            format!("column `{table}.{column}` changed")
        }
        Change::AddUnique { table, name, .. } => format!("unique `{name}` added to `{table}`"),
        Change::DropUnique { table, name, .. } => {
            format!("unique `{name}` dropped from `{table}`")
        }
        Change::AddForeignKey { table, name, .. } => {
            format!("reference `{name}` added to `{table}`")
        }
        Change::DropForeignKey { table, name, .. } => {
            format!("reference `{name}` dropped from `{table}`")
        }
        Change::AddIndex { table, name, .. } => format!("index `{name}` added to `{table}`"),
        Change::DropIndex { table, name, .. } => {
            format!("index `{name}` dropped from `{table}`")
        }
        Change::AddCheck { table, name, .. } => format!("check `{name}` added to `{table}`"),
        Change::DropCheck { table, name, .. } => {
            format!("check `{name}` dropped from `{table}`")
        }
        Change::TimeSeries { table, .. } => format!("table `{table}` kept as a time series"),
    }
}

/// One column as SQLite declares it: its name, type, whether it is
/// required (never when `optional`), and the value a row written without
/// it starts with.
fn column_def(table: &str, column: &str, def: &Table, optional: bool) -> Result<String, Refusal> {
    let Some(col) = def.columns.get(column) else {
        return Err(Refusal {
            change: format!("column `{table}.{column}`"),
            reason: "It isn't in the table's snapshot.".into(),
        });
    };
    let unsupported = |what: &str| Refusal {
        change: format!("column `{table}.{column}` added"),
        reason: format!("{what}, which a D1 store doesn't hold yet."),
    };
    if col.generated.is_some() {
        return Err(unsupported(
            "It is worked out by PostgreSQL from other columns",
        ));
    }
    if col.total.is_some() {
        return Err(unsupported("It holds a total the database keeps"));
    }
    if col.searched {
        return Err(unsupported("An engine keeps what it holds"));
    }
    let Some(ty) = sqlite::column_type(&col.sql_type) else {
        return Err(unsupported(&format!("It is `{}`", col.sql_type)));
    };
    let mut out = format!("{} {}", sqlite::quoted(column), sqlite::declared(ty));
    if !col.nullable && !optional {
        out.push_str(" NOT NULL");
    }
    if let Some(default) = &col.default {
        out.push_str(&format!(" DEFAULT {default}"));
    }
    Ok(out)
}

/// `CREATE TABLE` for `def`, table `name`, whole, created as `created`,
/// each reference to a table `target` names as it is called meanwhile.
fn create_table(
    created: &str,
    name: &str,
    def: &Table,
    target: &dyn Fn(&str) -> String,
) -> Result<String, Vec<Refusal>> {
    let mut refusals = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for (column, _) in def.ordered() {
        match column_def(name, column, def, false) {
            Ok(line) => lines.push(line),
            Err(refused) => refusals.push(refused),
        }
    }
    if versioned(def) {
        lines.push(format!(
            "{} INTEGER NOT NULL DEFAULT 1",
            sqlite::quoted(sqlite::VERSION)
        ));
    }
    let list = |columns: &[String]| {
        columns
            .iter()
            .map(|c| sqlite::quoted(c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    lines.push(format!(
        "CONSTRAINT {} PRIMARY KEY ({})",
        sqlite::quoted(&def.primary_key.name),
        list(&def.primary_key.columns)
    ));
    for (constraint, unique) in &def.unique {
        if !unique.digest.is_empty() || unique.nulls_not_distinct || unique.predicate.is_some() {
            refusals.push(Refusal {
                change: format!("unique `{constraint}` on `{name}`"),
                reason: "It compares a value kept in several columns or whole as its JSON, which a D1 store doesn't hold yet.".into(),
            });
            continue;
        }
        lines.push(format!(
            "CONSTRAINT {} UNIQUE ({})",
            sqlite::quoted(constraint),
            list(&unique.columns)
        ));
    }
    for (constraint, key) in &def.foreign_keys {
        lines.push(format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {}",
            sqlite::quoted(constraint),
            list(&key.columns),
            sqlite::quoted(&target(&key.table)),
            list(&["id".to_string()]),
            match key.on_delete {
                OnDelete::Restrict => "RESTRICT",
                OnDelete::Cascade => "CASCADE",
                OnDelete::SetNull => "SET NULL",
            }
        ));
    }
    for (constraint, check) in &def.checks {
        match check_condition(check, def) {
            Held::Exactly(condition) => lines.push(format!(
                "CONSTRAINT {} CHECK ({condition})",
                sqlite::quoted(constraint)
            )),
            Held::ByTheApplication => {}
            Held::Not => refusals.push(Refusal {
                change: format!("check `{constraint}` on `{name}`"),
                reason:
                    "It checks a geometry's type in the database, which a D1 store doesn't hold."
                        .into(),
            }),
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }
    Ok(format!(
        "CREATE TABLE {} (\n    {}\n)",
        sqlite::quoted(created),
        lines.join(",\n    ")
    ))
}

/// What a D1 store's table holds of a check.
enum Held {
    /// A `CHECK` constraint with this condition.
    Exactly(String),
    /// Nothing: what it checks SQLite can't test exactly, so it is the
    /// application's alone, as a rule with no exact SQL form is on
    /// PostgreSQL (area 5, "Actions on D1"; chunk Q20d).
    ByTheApplication,
    /// Refused: a geometry's type, which a D1 store doesn't hold.
    Not,
}

/// What `check` holds, as SQLite writes it: a column's variants, an
/// integer's or a real's bounds, a text's or bytes' lengths, which
/// SQLite's `length` counts as Jadpo does, in characters for text and in
/// bytes for a blob, and a rule across fields whose condition reads no
/// decimal. A decimal is text on SQLite, which a bound or a comparison
/// would compare as text, so its bounds and a rule reading one are the
/// application's alone; every other value a rule's exact SQL form reads
/// compares on SQLite as on PostgreSQL, an instant as UTC text of one
/// width and a date as `YYYY-MM-DD`, which sort as they compare.
fn check_condition(check: &Check, def: &Table) -> Held {
    if check.geography {
        return Held::Not;
    }
    if let Some(rule) = &check.rule {
        // A rule added to a table the build before wrote waits for the
        // next migration, as on PostgreSQL.
        if rule.waiting {
            return Held::ByTheApplication;
        }
        let condition = rule.condition();
        let decimal = quoted_names(&condition).iter().any(|column| {
            def.columns
                .get(column)
                .and_then(|col| sqlite::column_type(&col.sql_type))
                == Some(SqlType::Numeric)
        });
        return if decimal || condition.is_empty() {
            Held::ByTheApplication
        } else {
            Held::Exactly(condition)
        };
    }
    if check.column.is_empty() {
        return Held::ByTheApplication;
    }
    let column = sqlite::quoted(&check.column);
    let mut parts = Vec::new();
    if !check.values.is_empty() {
        let values: Vec<String> = check
            .values
            .iter()
            .map(|value| format!("'{}'", value.replace('\'', "''")))
            .collect();
        parts.push(format!("{column} IN ({})", values.join(", ")));
    }
    if let Some(rules) = &check.rules {
        let ty = def
            .columns
            .get(&check.column)
            .and_then(|col| sqlite::column_type(&col.sql_type));
        if (rules.min.is_some() || rules.max.is_some())
            && matches!(
                ty,
                Some(SqlType::Int2 | SqlType::Int4 | SqlType::Int8 | SqlType::Float8)
            )
        {
            if let Some(min) = &rules.min {
                parts.push(format!("{column} >= {min}"));
            }
            if let Some(max) = &rules.max {
                parts.push(format!("{column} <= {max}"));
            }
        }
        if let Some(n) = rules.min_length {
            parts.push(format!("length({column}) >= {n}"));
        }
        if let Some(n) = rules.max_length {
            parts.push(format!("length({column}) <= {n}"));
        }
    }
    if parts.is_empty() {
        Held::ByTheApplication
    } else {
        Held::Exactly(parts.join(" AND "))
    }
}

/// The names quoted in `sql`, `"ends"`, outside its strings.
fn quoted_names(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = sql.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                }
            }
            '"' => {
                let mut name = String::new();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    name.push(c);
                }
                out.push(name);
            }
            _ => {}
        }
    }
    out
}

/// `CREATE INDEX` for index `name` of `def`.
fn create_index(table: &str, name: &str, def: &Table) -> Result<Statement, Refusal> {
    let refused = |what: &str| Refusal {
        change: format!("index `{name}` on `{table}`"),
        reason: format!("{what}, which a D1 store doesn't hold yet."),
    };
    let Some(index) = def.indexes.get(name) else {
        return Err(refused("It isn't in the table's snapshot"));
    };
    if index.expression.is_some() {
        return Err(refused("It holds an expression's value"));
    }
    if index.method.is_some() {
        return Err(refused("It is an index of PostgreSQL's own kind"));
    }
    if !index.digest.is_empty() {
        return Err(refused("It holds a value's digest"));
    }
    let columns: Vec<String> = index.columns.iter().map(|c| sqlite::quoted(c)).collect();
    let mut sql = format!(
        "CREATE INDEX {} ON {} ({})",
        sqlite::quoted(name),
        sqlite::quoted(table),
        columns.join(", ")
    );
    if let Some(predicate) = &index.predicate {
        if predicate.contains("::") {
            return Err(refused("Its condition casts a value"));
        }
        sql.push_str(&format!(" WHERE {predicate}"));
    }
    Ok(Statement {
        sql,
        does: "create index",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Column, ForeignKey, Index, Key, Unique};
    use std::collections::BTreeMap;

    fn column(position: u32, sql_type: &str, nullable: bool) -> Column {
        Column {
            position,
            field: Some(format!("f{position}")),
            sql_type: sql_type.into(),
            nullable,
            retired: false,
            allows: None,
            comment: None,
            generated: None,
            sealed: false,
            version: false,
            total: None,
            searched: false,
            default: None,
        }
    }

    fn todo() -> Schema {
        let mut table = Table {
            holds: Holds::Entity("Todo".into()),
            hypertable: None,
            retired: false,
            columns: BTreeMap::new(),
            primary_key: Key {
                name: "todo_pkey".into(),
                columns: vec!["id".into()],
            },
            unique: BTreeMap::new(),
            foreign_keys: BTreeMap::new(),
            indexes: BTreeMap::new(),
            checks: BTreeMap::new(),
        };
        table.columns.insert("id".into(), column(0, "uuid", false));
        table
            .columns
            .insert("owner_id".into(), column(1, "uuid", false));
        table
            .columns
            .insert("title".into(), column(2, "text", false));
        table
            .columns
            .insert("deleted_at".into(), column(3, "timestamptz(3)", true));
        table.unique.insert(
            "todo_title_key".into(),
            Unique {
                columns: vec!["title".into()],
                rule: "Todo.title".into(),
                digest: Vec::new(),
                nulls_not_distinct: false,
                predicate: None,
            },
        );
        table.foreign_keys.insert(
            "todo_owner_id_fkey".into(),
            ForeignKey {
                columns: vec!["owner_id".into()],
                table: "user".into(),
                on_delete: OnDelete::Restrict,
            },
        );
        table.indexes.insert(
            "todo_owner_id_idx".into(),
            Index {
                columns: vec!["owner_id".into()],
                expression: None,
                reason: String::new(),
                predicate: Some("\"deleted_at\" IS NULL".into()),
                collate: Vec::new(),
                method: None,
                digest: Vec::new(),
            },
        );
        let mut schema = Schema::default();
        schema.stores.insert(
            "main".into(),
            Store {
                driver: DRIVER.into(),
                tables: [("todo".to_string(), table)].into_iter().collect(),
            },
        );
        schema
    }

    #[test]
    fn a_table_is_created_whole_with_its_row_version() {
        let sql = migration_sql(&Schema::default(), &todo(), &|_| None).unwrap();
        assert_eq!(
            sql.to_document("initial"),
            "-- initial: written by `jadpo migrate new` from the snapshots; never edit it by hand.\n\n\
             -- store: main\n\
             CREATE TABLE \"todo\" (\n    \
             \"id\" TEXT NOT NULL,\n    \
             \"owner_id\" TEXT NOT NULL,\n    \
             \"title\" TEXT NOT NULL,\n    \
             \"deleted_at\" TEXT,\n    \
             \"jadpo_version\" INTEGER NOT NULL DEFAULT 1,\n    \
             CONSTRAINT \"todo_pkey\" PRIMARY KEY (\"id\"),\n    \
             CONSTRAINT \"todo_title_key\" UNIQUE (\"title\"),\n    \
             CONSTRAINT \"todo_owner_id_fkey\" FOREIGN KEY (\"owner_id\") REFERENCES \"user\" (\"id\") ON DELETE RESTRICT\n\
             );\n\
             CREATE INDEX \"todo_owner_id_idx\" ON \"todo\" (\"owner_id\") WHERE \"deleted_at\" IS NULL;\n"
        );
        let tables = tables(&todo().stores["main"]);
        let table = tables.table("todo").unwrap();
        assert!(table.versioned);
        assert_eq!(table.references[0].table.as_deref(), Some("user"));
        assert_eq!(table.unique.len(), 2);
    }

    /// `todo()` with a `user` table its `todo` refers to.
    fn with_user() -> Schema {
        let mut schema = todo();
        let mut user = Table {
            holds: Holds::Entity("User".into()),
            hypertable: None,
            retired: false,
            columns: BTreeMap::new(),
            primary_key: Key {
                name: "user_pkey".into(),
                columns: vec!["id".into()],
            },
            unique: BTreeMap::new(),
            foreign_keys: BTreeMap::new(),
            indexes: BTreeMap::new(),
            checks: BTreeMap::new(),
        };
        user.columns.insert("id".into(), column(0, "uuid", false));
        user.columns.insert("name".into(), column(1, "text", true));
        schema
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .insert("user".into(), user);
        schema
    }

    fn table_of<'s>(schema: &'s mut Schema, name: &str) -> &'s mut Table {
        schema
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .get_mut(name)
            .unwrap()
    }

    fn statements(sql: &Sql) -> Vec<&str> {
        sql.stores["main"].iter().map(|s| s.sql.as_str()).collect()
    }

    /// A rule across fields is held by a `CHECK` where SQLite compares
    /// as PostgreSQL does, and a decimal's bounds, or a rule reading a
    /// decimal, are the application's alone (chunk Q20d).
    #[test]
    fn a_rule_is_held_where_sqlite_compares_exactly_and_a_decimal_s_bounds_are_the_application_s() {
        let mut after = todo();
        let todo = table_of(&mut after, "todo");
        todo.columns
            .insert("due_at".into(), column(4, "timestamptz(3)", false));
        todo.columns
            .insert("price".into(), column(5, "numeric(10, 2)", false));
        let rule = |name: &str, condition: &str, waiting: bool| Check {
            column: String::new(),
            values: Vec::new(),
            geography: false,
            rules: None,
            rule: Some(crate::schema::RuleHeld {
                name: name.into(),
                written: String::new(),
                conditions: vec![condition.into()],
                waiting,
            }),
        };
        todo.checks.insert(
            "todo_due_after_deleted_rule".into(),
            rule(
                "due_after_deleted",
                "\"due_at\" >= \"deleted_at\" AND \"title\" <> 'it''s \"price\"'",
                false,
            ),
        );
        todo.checks.insert(
            "todo_priced_rule".into(),
            rule("priced", "\"price\" > 0", false),
        );
        todo.checks.insert(
            "todo_price_rules".into(),
            Check {
                column: "price".into(),
                values: Vec::new(),
                geography: false,
                rules: Some(crate::schema::Bounds {
                    min: Some("0.50".into()),
                    max: None,
                    min_length: None,
                    max_length: None,
                }),
                rule: None,
            },
        );
        let sql = migration_sql(&with_user_only(), &after, &|_| None).unwrap();
        let created = statements(&sql)
            .into_iter()
            .find(|s| s.starts_with("CREATE TABLE \"todo\""))
            .unwrap()
            .to_string();
        assert!(
            created.contains(
                "CONSTRAINT \"todo_due_after_deleted_rule\" CHECK (\"due_at\" >= \"deleted_at\" AND \"title\" <> 'it''s \"price\"')"
            ),
            "{created}"
        );
        assert!(!created.contains("todo_priced_rule"), "{created}");
        assert!(!created.contains("todo_price_rules"), "{created}");
        // A rule's check waiting for the next migration is in no table
        // yet, so the table isn't made again for it.
        let before = after.clone();
        let mut later = after.clone();
        table_of(&mut later, "todo").checks.insert(
            "todo_waits_rule".into(),
            rule("waits", "\"due_at\" > \"deleted_at\"", true),
        );
        let sql = migration_sql(&before, &later, &|_| None).unwrap();
        assert!(
            sql.stores.get("main").is_none_or(Vec::is_empty),
            "{:#?}",
            sql.stores
        );
    }

    /// `with_user()` without its `todo`.
    fn with_user_only() -> Schema {
        let mut schema = with_user();
        schema.stores.get_mut("main").unwrap().tables.remove("todo");
        schema
    }

    #[test]
    fn a_changed_table_is_made_again_with_the_tables_that_refer_to_it() {
        let before = with_user();
        // A field that may now be `none`: SQLite changes whether a column
        // is required only by making its table again.
        let mut after = with_user();
        table_of(&mut after, "todo")
            .columns
            .get_mut("title")
            .unwrap()
            .nullable = true;
        let sql = migration_sql(&before, &after, &|_| None).unwrap();
        assert_eq!(
            statements(&sql),
            [
                "PRAGMA defer_foreign_keys = on",
                "CREATE TABLE \"todo__new\" (\n    \
                 \"id\" TEXT NOT NULL,\n    \
                 \"owner_id\" TEXT NOT NULL,\n    \
                 \"title\" TEXT,\n    \
                 \"deleted_at\" TEXT,\n    \
                 \"jadpo_version\" INTEGER NOT NULL DEFAULT 1,\n    \
                 CONSTRAINT \"todo_pkey\" PRIMARY KEY (\"id\"),\n    \
                 CONSTRAINT \"todo_title_key\" UNIQUE (\"title\"),\n    \
                 CONSTRAINT \"todo_owner_id_fkey\" FOREIGN KEY (\"owner_id\") REFERENCES \"user\" (\"id\") ON DELETE RESTRICT\n\
                 )",
                "INSERT INTO \"todo__new\" (\"id\", \"owner_id\", \"title\", \"deleted_at\", \"jadpo_version\") SELECT \"id\", \"owner_id\", \"title\", \"deleted_at\", \"jadpo_version\" FROM \"todo\"",
                "DROP TABLE \"todo\"",
                "ALTER TABLE \"todo__new\" RENAME TO \"todo\"",
                "CREATE INDEX \"todo_owner_id_idx\" ON \"todo\" (\"owner_id\") WHERE \"deleted_at\" IS NULL",
            ]
        );
        // A table others refer to is made again with them, so dropping it
        // deletes none of their rows: the one referring goes first, and
        // refers to the other by the name it has meanwhile.
        let mut after = with_user();
        table_of(&mut after, "user")
            .columns
            .get_mut("name")
            .unwrap()
            .nullable = false;
        let sql = migration_sql(&before, &after, &|_| None).unwrap();
        let made = statements(&sql);
        assert!(
            made.iter()
                .any(|s| s.starts_with("CREATE TABLE \"todo__new\"")
                    && s.contains("REFERENCES \"user__new\" (\"id\") ON DELETE RESTRICT")),
            "{made:#?}"
        );
        let at = |text: &str| made.iter().position(|s| *s == text).unwrap();
        assert!(at("DROP TABLE \"todo\"") < at("DROP TABLE \"user\""));
        assert!(at("ALTER TABLE \"user__new\" RENAME TO \"user\"") > at("DROP TABLE \"user\""));
        // An optional column alone is added, the table left as it is.
        let mut after = todo();
        table_of(&mut after, "todo")
            .columns
            .insert("notes".into(), column(4, "text", true));
        let sql = migration_sql(&todo(), &after, &|_| None).unwrap();
        assert_eq!(
            statements(&sql),
            ["ALTER TABLE \"todo\" ADD COLUMN \"notes\" TEXT"]
        );
    }

    #[test]
    fn a_backfill_fills_a_new_required_column_before_its_table_is_made_again() {
        let before = todo();
        let mut after = todo();
        table_of(&mut after, "todo")
            .columns
            .insert("rank".into(), column(4, "bigint", false));
        // The same value for every row, by `UPDATE`.
        let sql = migration_sql(&before, &after, &|_| Some(Decided::Backfill("3".into()))).unwrap();
        let made = statements(&sql);
        assert_eq!(made[0], "ALTER TABLE \"todo\" ADD COLUMN \"rank\" INTEGER");
        assert_eq!(
            made[1],
            "UPDATE \"todo\" SET \"rank\" = 3, \"jadpo_version\" = \"jadpo_version\" + 1 WHERE \"rank\" IS NULL"
        );
        assert_eq!(made[2], "PRAGMA defer_foreign_keys = on");
        assert!(
            made[3].contains("\"rank\" INTEGER NOT NULL,"),
            "{}",
            made[3]
        );
        // A value worked out in Jadpo for each row: the rows are read,
        // with their versions, and each written back in the batch.
        let sql = migration_sql(&before, &after, &|_| {
            Some(Decided::InJadpo {
                reads: vec!["title".into()],
                code: "digest".into(),
                held: Vec::new(),
            })
        })
        .unwrap();
        let made = statements(&sql);
        assert_eq!(
            made[1],
            "-- fill Todo.f4 in Jadpo: each row read, worked out in Jadpo and written in this batch, held to the version it was read at\n\
             SELECT \"id\", \"jadpo_version\", \"title\" FROM \"todo\" ORDER BY \"id\";\n\
             UPDATE \"todo\" SET \"rank\" = ?2, \"jadpo_version\" = \"jadpo_version\" + 1 WHERE \"id\" = ?1"
        );
        let steps = jadpo_std::migration::Migration {
            name: "m".into(),
            digest: String::new(),
            sql: crate::migration::sections(&sql.to_document("m"))
                .remove(0)
                .sql,
        }
        .steps();
        assert!(
            matches!(&steps[..], [jadpo_std::migration::Step::Mixed(parts)] if parts.len() == 3),
            "{steps:#?}"
        );
    }

    /// A refit on D1 (chunk Q20e): every stored value read with its row
    /// version, those the field's rules now refuse worked out in Jadpo and
    /// written in the migration's batch, even for a value written out, as
    /// SQLite keeps a decimal as text; nothing until it is decided.
    #[test]
    fn a_refit_reads_every_stored_value_and_rewrites_those_refused_in_jadpo() {
        let mut before = todo();
        let mut rank = column(4, "bigint", false);
        rank.allows = Some(crate::schema::Allows {
            max: Some("10".into()),
            ..Default::default()
        });
        table_of(&mut before, "todo")
            .columns
            .insert("rank".into(), rank.clone());
        let mut after = before.clone();
        rank.allows = Some(crate::schema::Allows {
            max: Some("5".into()),
            ..Default::default()
        });
        table_of(&mut after, "todo")
            .columns
            .insert("rank".into(), rank);
        let needed = decisions_needed(&before, &after);
        assert_eq!(needed.len(), 1, "{needed:#?}");
        assert_eq!(needed[0].kind, NeededKind::Refit);
        assert!(
            needed[0].in_jadpo,
            "a D1 store's refit is worked out in Jadpo"
        );
        assert_eq!(
            migration_sql(&before, &after, &|_| None).unwrap().count(),
            0
        );
        let sql = migration_sql(&before, &after, &|_| {
            Some(Decided::InJadpo {
                reads: Vec::new(),
                code: "digest".into(),
                held: Vec::new(),
            })
        })
        .unwrap();
        let made = statements(&sql);
        assert_eq!(
            made,
            [
                "-- fill Todo.f4 rewritten in Jadpo: each stored value read with its row version and checked with the field's rules now, those they refuse worked out in Jadpo and written in this batch, held to the version it was read at; its code's digest digest\n\
              SELECT \"id\", \"jadpo_version\", \"rank\" FROM \"todo\" WHERE \"rank\" IS NOT NULL ORDER BY \"id\";\n\
              UPDATE \"todo\" SET \"rank\" = ?2, \"jadpo_version\" = \"jadpo_version\" + 1 WHERE \"id\" = ?1"
            ]
        );
        let steps = jadpo_std::migration::Migration {
            name: "m".into(),
            digest: String::new(),
            sql: crate::migration::sections(&sql.to_document("m"))
                .remove(0)
                .sql,
        }
        .steps();
        let [jadpo_std::migration::Step::Mixed(parts)] = &steps[..] else {
            panic!("{steps:#?}");
        };
        let [jadpo_std::migration::Part::Fill(fill)] = &parts[..] else {
            panic!("{parts:#?}");
        };
        assert_eq!(fill.work, jadpo_std::Work::Rewrite);
        assert_eq!(fill.field, "Todo.f4");
        assert!(fill.write.starts_with("UPDATE"), "{}", fill.write);
    }

    #[test]
    fn a_store_on_postgresql_is_left_to_its_own_sql() {
        let mut schema = todo();
        schema.stores.get_mut("main").unwrap().driver = "postgres".into();
        assert_eq!(
            migration_sql(&Schema::default(), &schema, &|_| None)
                .unwrap()
                .count(),
            0
        );
    }
}
