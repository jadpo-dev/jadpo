//! A D1 store's schema as SQLite holds it (area 5, "Actions on D1"; chunk
//! Q20): the tables the D1 driver reads and names refusals by
//! ([`tables`]), and the SQL a migration runs there, its `sqlite.sql`
//! ([`migration_sql`]).
//!
//! SQLite can't add a constraint to a table it already holds, so a table
//! is created whole: its primary key, unique constraints, foreign keys and
//! checks inside `CREATE TABLE`, and each entity's table with its row
//! version, [`jadpo_std::sqlite::VERSION`], last. A later migration adds a
//! table, an optional column or an index; any other change to a D1 store
//! is refused until SQLite's way of making it, a table rebuilt, is built.

use std::collections::BTreeMap;

use jadpo_std::sqlite::{self, Constraint, Tables};

use crate::migration::{Refusal, Sql, Statement};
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
/// SQLite; what it can't make yet is refused.
pub fn migration_sql(before: &Schema, after: &Schema) -> Result<Sql, Vec<Refusal>> {
    let before = stores_on(before, true);
    let after = stores_on(after, true);
    let mut out = Sql::default();
    let mut refusals = Vec::new();
    let mut later: BTreeMap<String, Vec<Statement>> = BTreeMap::new();
    let table_in = |schema: &Schema, store: &str, table: &str| -> Option<Table> {
        schema.stores.get(store)?.tables.get(table).cloned()
    };
    let not_yet = |change: String| {
        Refusal {
        change,
        reason: "SQLite changes a table it already holds by making it again, which isn't built for a D1 store yet: a D1 store takes new tables, new optional fields and new indexes.".into(),
    }
    };
    for change in changes(&before, &after) {
        let (store, _) = change.table();
        let statements = out.stores.entry(store.to_string()).or_default();
        match &change {
            Change::AddStore { .. } => {}
            Change::AddTable { store, table } => {
                let Some(def) = table_in(&after, store, table) else {
                    continue;
                };
                match create_table(table, &def) {
                    Ok(sql) => statements.push(Statement {
                        sql,
                        does: "create table",
                    }),
                    Err(refused) => refusals.extend(refused),
                }
                for name in def.indexes.keys() {
                    match create_index(table, name, &def) {
                        Ok(statement) => later.entry(store.clone()).or_default().push(statement),
                        Err(refused) => refusals.push(refused),
                    }
                }
            }
            Change::AddColumn {
                store,
                table,
                column,
            } => {
                let Some(def) = table_in(&after, store, table) else {
                    continue;
                };
                let Some(col) = def.columns.get(column) else {
                    continue;
                };
                if !col.nullable && col.default.is_none() {
                    refusals.push(Refusal {
                        change: format!("required column `{table}.{column}` added"),
                        reason: "A D1 store adds a column only as optional or with a value every row starts with: filling the rows already there isn't built for D1 yet. Add the field as optional, set it on every record, then make it required in a later migration.".into(),
                    });
                    continue;
                }
                match column_def(table, column, &def) {
                    Ok(sql) => statements.push(Statement {
                        sql: format!("ALTER TABLE {} ADD COLUMN {sql}", sqlite::quoted(table)),
                        does: "add column",
                    }),
                    Err(refused) => refusals.push(refused),
                }
            }
            Change::AddIndex { store, table, name } => {
                let Some(def) = table_in(&after, store, table) else {
                    continue;
                };
                // A new table's indexes come with it.
                if before
                    .stores
                    .get(store)
                    .is_some_and(|s| !s.tables.contains_key(table))
                    || !before.stores.contains_key(store)
                {
                    continue;
                }
                match create_index(table, name, &def) {
                    Ok(statement) => later.entry(store.clone()).or_default().push(statement),
                    Err(refused) => refusals.push(refused),
                }
            }
            Change::DropIndex { name, .. } => statements.push(Statement {
                sql: format!("DROP INDEX {}", sqlite::quoted(name)),
                does: "drop index",
            }),
            // A new table's constraints are made with it.
            Change::AddUnique { store, table, .. }
            | Change::AddForeignKey { store, table, .. }
            | Change::AddCheck { store, table, .. }
                if !before
                    .stores
                    .get(store)
                    .is_some_and(|s| s.tables.contains_key(table)) => {}
            Change::RetireTable { .. } => {}
            other => refusals.push(not_yet(describe(other))),
        }
    }
    for (store, statements) in later {
        out.stores.entry(store).or_default().extend(statements);
    }
    out.stores.retain(|_, statements| !statements.is_empty());
    if refusals.is_empty() {
        Ok(out)
    } else {
        Err(refusals)
    }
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
    }
}

/// One column as SQLite declares it: its name, type, whether it is
/// required, and the value a row written without it starts with.
fn column_def(table: &str, column: &str, def: &Table) -> Result<String, Refusal> {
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
    if !col.nullable {
        out.push_str(" NOT NULL");
    }
    if let Some(default) = &col.default {
        out.push_str(&format!(" DEFAULT {default}"));
    }
    Ok(out)
}

/// `CREATE TABLE` for `def`, whole.
fn create_table(name: &str, def: &Table) -> Result<String, Vec<Refusal>> {
    let mut refusals = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for (column, _) in def.ordered() {
        match column_def(name, column, def) {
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
            sqlite::quoted(&key.table),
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
            Some(condition) => lines.push(format!(
                "CONSTRAINT {} CHECK ({condition})",
                sqlite::quoted(constraint)
            )),
            None => refusals.push(Refusal {
                change: format!("check `{constraint}` on `{name}`"),
                reason: "It checks a rule across fields, a geometry's type or a decimal's bounds in the database, which a D1 store doesn't yet: a column's variants, a number's bounds and a text's or bytes' lengths are checked there.".into(),
            }),
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }
    Ok(format!(
        "CREATE TABLE {} (\n    {}\n)",
        sqlite::quoted(name),
        lines.join(",\n    ")
    ))
}

/// What `check` holds, as SQLite writes it: a column's variants, an
/// integer's or a real's bounds, and a text's or bytes' lengths, which
/// SQLite's `length` counts as Jadpo does, in characters for text and in
/// bytes for a blob. `None` for what it can't hold yet: a rule across
/// fields, a geometry's type, a decimal's bounds (a decimal is text on
/// SQLite, which a bound would compare as text), and a check of nothing.
fn check_condition(check: &Check, def: &Table) -> Option<String> {
    if check.geography || check.rule.is_some() || check.column.is_empty() {
        return None;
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
        if rules.min.is_some() || rules.max.is_some() {
            if !matches!(
                ty,
                Some(SqlType::Int2 | SqlType::Int4 | SqlType::Int8 | SqlType::Float8)
            ) {
                return None;
            }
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
    (!parts.is_empty()).then(|| parts.join(" AND "))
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
        let sql = migration_sql(&Schema::default(), &todo()).unwrap();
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

    #[test]
    fn a_change_sqlite_makes_by_a_rebuild_is_refused() {
        let before = todo();
        let mut after = todo();
        let table = after
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .get_mut("todo")
            .unwrap();
        table.columns.get_mut("title").unwrap().nullable = true;
        table
            .columns
            .insert("notes".into(), column(4, "text", true));
        let refused = migration_sql(&before, &after).unwrap_err();
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].change, "column `todo.title` changed");
        // An optional column alone is added.
        let mut after = todo();
        after
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .get_mut("todo")
            .unwrap()
            .columns
            .insert("notes".into(), column(4, "text", true));
        let sql = migration_sql(&before, &after).unwrap();
        assert_eq!(
            sql.stores["main"][0].sql,
            "ALTER TABLE \"todo\" ADD COLUMN \"notes\" TEXT"
        );
    }

    #[test]
    fn a_store_on_postgresql_is_left_to_its_own_sql() {
        let mut schema = todo();
        schema.stores.get_mut("main").unwrap().driver = "postgres".into();
        assert_eq!(
            migration_sql(&Schema::default(), &schema).unwrap().count(),
            0
        );
    }
}
