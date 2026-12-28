//! A migration from one schema to the next (area 5, "Migrations"): which
//! changes need a person's decision, the snapshot the migration records,
//! and the SQL that gets there, for every store. Pure functions of the two
//! schemas and the decisions, so `jadpo migrate new` writes exactly what
//! `jadpo check` expects to find.
//!
//! A migration's `postgres.sql` holds one section per store, each opened
//! by a `-- store: <name>` line; `migrate apply` and the test database run
//! a store's section in one transaction, and record its digest.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_std::Num;

use jadpo_sql::table;

use crate::schema::{
    Allows, Bounds, Change, Check, Column, Holds, Schema, Store, Table, TotalHeld, Unique, changes,
};

/// A decision a change needs before its SQL can be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needed {
    pub store: String,
    pub table: String,
    pub column: String,
    /// The entity's and field's born names, as `changes.jadpo` names them.
    pub entity: String,
    pub field: String,
    pub kind: NeededKind,
    /// A refit only Jadpo can carry out: one for a new `pattern:`, whose
    /// stored values SQL can't find, since PostgreSQL's regular
    /// expressions aren't Jadpo's (chunk Q3), and any on D1 (chunk Q20e).
    /// `jadpo migrate apply` reads
    /// every stored value in batches, checks it with the field's rules and
    /// replaces those they refuse with the backfill, worked out in Jadpo.
    pub in_jadpo: bool,
    /// A backfill converting a field whose column changes type other than
    /// by widening (area 5, "Changing a column's type"; chunk Q3b): the
    /// field moves to new columns, which the backfill fills from the old
    /// ones, read as the built-in type they hold, whether or not the field
    /// may be `none`; the old columns stay, retired, for servers still on
    /// the old build.
    pub converts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeededKind {
    /// A required column existing rows have no value for: a new one, or
    /// one that could be `none` until now.
    Backfill,
    /// A field gone from its entity: its column is retired, kept with its
    /// data until a later migration drops it.
    Retire,
    /// A field whose type allows less than it did (a variant gone, a
    /// shorter `max_length`, a narrower range, a new `pattern:`): stored
    /// rows it no longer allows need a value it does.
    Refit,
    /// A structured field stored as JSON whose type may no longer read
    /// every value stored under the type it had (chunk 5.9c): the
    /// migration checks them and refuses while one doesn't read, so the
    /// decision may be left out; a `backfill:` rewrites them instead.
    Unreadable,
    /// A retired column this migration removes for good, as `jadpo migrate
    /// new --drop` asks and an acceptance allows (chunk V3).
    DropField,
    /// An entity gone from the source (chunk V3): its table is retired,
    /// kept with its records until a later migration drops it.
    RetireEntity,
    /// A retired table this migration removes for good, with its records
    /// (chunk V3).
    DropEntity,
}

impl NeededKind {
    /// Whether a migration is finished without this decision.
    pub fn optional(self) -> bool {
        self == NeededKind::Unreadable
    }
}

impl Needed {
    /// `Todo.priority`, or `Todo` for a decision about the whole entity.
    pub fn key(&self) -> String {
        if self.field.is_empty() {
            self.entity.clone()
        } else {
            format!("{}.{}", self.entity, self.field)
        }
    }
}

/// What a person decided about one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decided {
    /// The SQL literal existing rows get.
    Backfill(String),
    /// A computed backfill (area 5, "Computed backfills"; chunk 5.6b):
    /// the SQL expression each existing row gets, reading the row's own
    /// columns as `"table"."column"`, filled in batches.
    Computed(String),
    /// A computed backfill with an operation that has no SQL form (chunk
    /// 5.6b2): `jadpo migrate apply` reads each batch's `reads` columns,
    /// works the values out in Jadpo with the code whose digest is `code`,
    /// and writes them back. `held` names each rule across the entity's
    /// fields each record it would write is first held to (chunk Q18),
    /// `Course.enough_seats`, which puts even a backfill with a SQL form
    /// here, since only Jadpo holds a record to every rule.
    InJadpo {
        reads: Vec<String>,
        code: String,
        held: Vec<String>,
    },
    Retired,
    /// A retired column or table goes for good, its data with it.
    Dropped,
}

/// A change this compiler can't migrate yet, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub change: String,
    pub reason: String,
}

/// The snapshot the next migration records, from the latest one and the
/// schema the source asks for: retired columns and tables stay, a column
/// whose field is gone is retired, and so is a table whose entity is gone
/// from its store (the only first step a removal has). A system table
/// nothing asks for any more stays as it is: it may hold what a person
/// must decide about, such as an audit trail, and costs nothing.
///
/// Columns stand where the database has them, since PostgreSQL can't move
/// one: a column the latest snapshot has keeps its position, and a new
/// one goes after them all, in the order its fields are written. So the
/// order fields are written in is never a change.
pub fn next_snapshot(latest: &Schema, source: &Schema) -> Schema {
    let mut out = source.clone();
    for (store_name, store) in &latest.stores {
        for (table_name, table) in &store.tables {
            let Some(now) = out
                .stores
                .get_mut(store_name)
                .and_then(|s| s.tables.get_mut(table_name))
            else {
                out.stores
                    .entry(store_name.clone())
                    .or_insert_with(|| Store {
                        driver: store.driver.clone(),
                        tables: BTreeMap::new(),
                    })
                    .tables
                    .insert(table_name.clone(), kept(table));
                continue;
            };
            let written: Vec<String> = now.ordered().into_iter().map(|(n, _)| n.clone()).collect();
            let mut after = table
                .columns
                .values()
                .map(|c| c.position + 1)
                .max()
                .unwrap_or(0);
            for name in written {
                let position = match table.columns.get(&name) {
                    Some(was) => was.position,
                    None => {
                        after += 1;
                        after - 1
                    }
                };
                if let Some(column) = now.columns.get_mut(&name) {
                    column.position = position;
                }
            }
            if !matches!(table.holds, Holds::Entity(_)) {
                continue;
            }
            for (column_name, column) in &table.columns {
                // A generated column holds nothing of its own, so it is
                // dropped, never retired (area 16, "Search").
                if !now.columns.contains_key(column_name) && column.generated.is_none() {
                    now.columns.insert(
                        column_name.clone(),
                        Column {
                            nullable: true,
                            retired: true,
                            ..column.clone()
                        },
                    );
                }
            }
        }
    }
    set_rules_checks(latest, &mut out);
    out
}

/// The snapshot an unfinished migration records when it is written again,
/// once its decisions are: [`next_snapshot`] from its own snapshot, with
/// the checks holding fields' rules worked out from `before`, the snapshot
/// of the migration before it (chunk Q3c). Its own snapshot records what
/// its fields allow now, so a refit worked out from it would narrow its
/// check in its own migration, while a server on the old build may still
/// write what the narrower rule refuses.
pub fn rewritten_snapshot(before: &Schema, unfinished: &Schema, source: &Schema) -> Schema {
    let mut out = next_snapshot(unfinished, source);
    set_rules_checks(before, &mut out);
    out
}

/// `table`, which nothing in the source asks for: a system table as it
/// is, an entity's retired. A retired table refers to nothing, so its rows
/// don't hold back a delete of what they named, and nothing can refer to
/// it. Its keys and indexes stay for servers still running the old build.
fn kept(table: &Table) -> Table {
    let mut out = table.clone();
    if matches!(table.holds, Holds::Entity(_)) {
        out.retired = true;
        out.foreign_keys.clear();
    }
    out
}

/// A copy of `latest` without the retired column or table `name` gives,
/// `Todo.legacy_flag` or `Todo` by born names, or the feature flags' two
/// tables by `jadpo_flags`: what `jadpo migrate new --drop` works the next
/// snapshot out from (chunk V3). `source` is what the source asks for now.
/// `Err` says why it can't be dropped.
pub fn without_retired(
    latest: &Schema,
    source: &Schema,
    name: &str,
) -> Result<Schema, Undroppable> {
    if name == jadpo_std::system::FLAGS.table {
        return without_flag_tables(latest, source);
    }
    let mut out = latest.clone();
    let holding = |entity: &str| Holds::Entity(entity.to_string());
    let mut found = false;
    let mut live = false;
    match name.split_once('.') {
        Some((entity, field)) => {
            for table in out.stores.values_mut().flat_map(|s| s.tables.values_mut()) {
                if table.holds != holding(entity) {
                    continue;
                }
                let before = table.columns.len();
                live |= table
                    .columns
                    .values()
                    .any(|column| !column.retired && column.field.as_deref() == Some(field));
                table.columns.retain(|_, column| {
                    !(column.retired && column.field.as_deref() == Some(field))
                });
                found |= table.columns.len() != before;
            }
        }
        None => {
            for store in out.stores.values_mut() {
                live |= store
                    .tables
                    .values()
                    .any(|table| !table.retired && table.holds == holding(name));
                let before = store.tables.len();
                store
                    .tables
                    .retain(|_, table| !(table.retired && table.holds == holding(name)));
                found |= store.tables.len() != before;
            }
        }
    }
    if found {
        Ok(out)
    } else if live {
        Err(Undroppable::NotRetired(name.to_string()))
    } else {
        Err(Undroppable::Unknown(name.to_string()))
    }
}

/// The two tables feature flags keep, the state and the log of its changes
/// (area 16, "Removing"), which `--drop jadpo_flags` takes together.
const FLAG_TABLES: [&str; 2] = [
    jadpo_std::system::FLAGS.table,
    jadpo_std::system::FLAG_CHANGES.table,
];

/// `latest` without the feature flags' two tables, wherever it holds them:
/// refused while `source` still asks for them.
fn without_flag_tables(latest: &Schema, source: &Schema) -> Result<Schema, Undroppable> {
    let asked = source
        .stores
        .values()
        .any(|store| store.tables.contains_key(jadpo_std::system::FLAGS.table));
    if asked {
        return Err(Undroppable::FlagsDeclared);
    }
    let mut out = latest.clone();
    let mut found = false;
    for store in out.stores.values_mut() {
        for table in FLAG_TABLES {
            found |= store.tables.remove(table).is_some();
        }
    }
    if found {
        Ok(out)
    } else {
        Err(Undroppable::Unknown(
            jadpo_std::system::FLAGS.table.to_string(),
        ))
    }
}

/// Why a name can't be dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undroppable {
    /// It is still in use: it is removed from the source first.
    NotRetired(String),
    /// The project still declares a feature flag, so its tables are in use.
    FlagsDeclared,
    /// No field or entity of the latest snapshot goes by it.
    Unknown(String),
}

/// What is retired in `schema`, each by the name `--drop` takes: entities
/// first, then fields, each once.
pub fn retired(schema: &Schema) -> Vec<(String, bool)> {
    let mut entities = BTreeSet::new();
    let mut fields = BTreeSet::new();
    for table in schema.stores.values().flat_map(|s| s.tables.values()) {
        let Holds::Entity(entity) = &table.holds else {
            continue;
        };
        if table.retired {
            entities.insert(entity.clone());
        }
        for column in table.columns.values().filter(|column| column.retired) {
            if let Some(field) = &column.field {
                fields.insert(format!("{entity}.{field}"));
            }
        }
    }
    entities
        .into_iter()
        .map(|name| (name, true))
        .chain(fields.into_iter().map(|name| (name, false)))
        .collect()
}

/// What a migration takes out of the app's reach or removes for good, and
/// so needs a person's acceptance (area 18, `DataChange`; chunk V3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub kind: RemovalKind,
    pub store: String,
    pub table: String,
    /// The entity's born name; `None` for a system table.
    pub entity: Option<String>,
    /// The field's born name, for a column dropped.
    pub field: Option<String>,
    /// The columns that go, by name, each with its type: a field's own, or
    /// every column of a table dropped.
    pub columns: Vec<(String, String)>,
    /// Whether any of them holds a `File`, however deep, which its rows
    /// let go of.
    pub files: bool,
    /// Whether the store keeps an audit trail, whose entries stay.
    pub history: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemovalKind {
    /// A retired column is gone, with every value in it.
    ColumnDropped,
    /// A table is gone, with every record in it.
    TableDropped,
    /// An entity is gone from the source: its table stays, retired.
    EntityRemoved,
    /// An entity's table is in another store now, empty there, and its
    /// records stay behind here, retired.
    EntityMoved { to: String },
}

impl Removal {
    /// As an acceptance lists it: `Todo.legacy_flag`, `Todo`, or a system
    /// table by its store, `main.jadpo_audit`.
    pub fn subject(&self) -> String {
        match (&self.entity, &self.field) {
            (Some(entity), Some(field)) => format!("{entity}.{field}"),
            (Some(entity), None) => entity.clone(),
            (None, _) => format!("{}.{}", self.store, self.table),
        }
    }

    /// `DataChange.column_dropped`.
    pub fn change(&self) -> &'static str {
        match self.kind {
            RemovalKind::ColumnDropped => "DataChange.column_dropped",
            RemovalKind::TableDropped => "DataChange.table_dropped",
            RemovalKind::EntityRemoved => "DataChange.entity_removed",
            RemovalKind::EntityMoved { .. } => "DataChange.entity_moved",
        }
    }
}

/// What the migration from `before` to `after` removes.
pub fn removals(before: &Schema, after: &Schema) -> Vec<Removal> {
    let mut out = Vec::new();
    for (store_name, store) in &before.stores {
        let history = store.tables.contains_key(jadpo_std::system::AUDIT.table);
        for (name, was) in &store.tables {
            let entity = match &was.holds {
                Holds::Entity(entity) => Some(entity.clone()),
                Holds::System(_) => None,
            };
            let removal =
                |kind: RemovalKind, field: Option<String>, columns: &[(&String, &Column)]| {
                    Removal {
                        kind,
                        store: store_name.clone(),
                        table: name.clone(),
                        entity: entity.clone(),
                        field,
                        columns: columns
                            .iter()
                            .map(|(name, column)| ((*name).clone(), column.sql_type.clone()))
                            .collect(),
                        files: columns
                            .iter()
                            .any(|(name, column)| files_held(name, column).is_some()),
                        history,
                    }
                };
            // A generated column holds nothing of its own.
            let stored: Vec<(&String, &Column)> = was
                .ordered()
                .into_iter()
                .filter(|(_, column)| column.generated.is_none())
                .collect();
            let Some(now) = table_in(after, store_name, name) else {
                out.push(removal(RemovalKind::TableDropped, None, &stored));
                continue;
            };
            if now.retired && !was.retired {
                let moved = entity
                    .as_deref()
                    .and_then(|entity| after.live_store_of(entity))
                    .filter(|to| *to != store_name);
                out.push(removal(
                    match moved {
                        Some(to) => RemovalKind::EntityMoved { to: to.to_string() },
                        None => RemovalKind::EntityRemoved,
                    },
                    None,
                    &stored,
                ));
            }
            // A field held in several columns is one removal.
            let mut fields: BTreeMap<String, Vec<(&String, &Column)>> = BTreeMap::new();
            for (column_name, column) in stored {
                if !now.columns.contains_key(column_name) {
                    fields
                        .entry(column.field.clone().unwrap_or_else(|| column_name.clone()))
                        .or_default()
                        .push((column_name, column));
                }
            }
            for (field, columns) in fields {
                out.push(removal(RemovalKind::ColumnDropped, Some(field), &columns));
            }
        }
    }
    out
}

/// The statements of `document`, a migration's `postgres.sql`, that remove
/// what the migration from `before` to `after` doesn't: a hand's work, since
/// [`migration_sql`] writes only what the snapshots say. So a migration
/// other than the latest, whose SQL can't be written again from code that
/// has moved on, can't drop what no acceptance was asked about.
pub fn unexplained_removals(document: &str, before: &Schema, after: &Schema) -> Vec<String> {
    let unquoted = |word: &str| word.trim_matches('"').to_string();
    let mut out = Vec::new();
    for section in sections(document) {
        let store = section.store.as_str();
        for line in section.sql.lines() {
            let statement = line.trim().trim_end_matches(';');
            let upper = statement.to_ascii_uppercase();
            let words: Vec<&str> = statement.split_whitespace().collect();
            let explained = if upper.starts_with("TRUNCATE ") || upper.starts_with("DELETE FROM ") {
                false
            } else if upper.starts_with("DROP TABLE ") {
                let name = unquoted(words.last().copied().unwrap_or_default());
                table_in(before, store, &name).is_some() && table_in(after, store, &name).is_none()
            } else if upper.starts_with("ALTER TABLE ") && upper.contains(" DROP COLUMN ") {
                let name = unquoted(words.get(2).copied().unwrap_or_default());
                let column = unquoted(words.last().copied().unwrap_or_default());
                let was = table_in(before, store, &name).and_then(|t| t.columns.get(&column));
                let now = table_in(after, store, &name).and_then(|t| t.columns.get(&column));
                was.is_some_and(|was| {
                    now.is_none()
                        || was.generated.is_some()
                        || now.is_some_and(|c| c.generated.is_some())
                })
            } else if upper.starts_with("DROP ") {
                upper.starts_with("DROP INDEX ") || upper.starts_with("DROP TRIGGER ")
            } else {
                true
            };
            if !explained {
                out.push(statement.to_string());
            }
        }
    }
    out
}

/// The decisions the migration from `before` to `after` (a snapshot from
/// [`next_snapshot`]) needs.
pub fn decisions_needed(before: &Schema, after: &Schema) -> Vec<Needed> {
    let mut out = Vec::new();
    let whole = |store: &str, table: &str, entity: &str, kind: NeededKind| Needed {
        store: store.to_string(),
        table: table.to_string(),
        column: String::new(),
        entity: entity.to_string(),
        field: String::new(),
        kind,
        in_jadpo: false,
        converts: false,
    };
    for change in changes(before, after) {
        let (store, table, column) = match &change {
            Change::AddColumn {
                store,
                table,
                column,
            }
            | Change::AlterColumn {
                store,
                table,
                column,
            } => (store, table, column),
            // A table retired because its entity is gone. A move is the
            // person's acceptance alone: there is nothing else to decide.
            Change::RetireTable { store, table } => {
                if let Some(Table {
                    holds: Holds::Entity(entity),
                    ..
                }) = table_in(before, store, table)
                    && after.live_store_of(entity).is_none()
                {
                    out.push(whole(store, table, entity, NeededKind::RetireEntity));
                }
                continue;
            }
            Change::DropTable { store, table } => {
                if let Some(Table {
                    holds: Holds::Entity(entity),
                    retired: true,
                    ..
                }) = table_in(before, store, table)
                {
                    out.push(whole(store, table, entity, NeededKind::DropEntity));
                }
                continue;
            }
            Change::RemoveColumn {
                store,
                table,
                column,
            } => {
                let was = table_in(before, store, table);
                let (Some(Holds::Entity(entity)), Some(held)) = (
                    was.map(|t| &t.holds),
                    was.and_then(|t| t.columns.get(column)),
                ) else {
                    continue;
                };
                if held.retired {
                    let needed = Needed {
                        store: store.clone(),
                        table: table.clone(),
                        column: column.clone(),
                        entity: entity.clone(),
                        field: held.field.clone().unwrap_or_else(|| column.clone()),
                        kind: NeededKind::DropField,
                        in_jadpo: false,
                        converts: false,
                    };
                    if !out.iter().any(|other: &Needed| {
                        other.store == needed.store
                            && other.table == needed.table
                            && other.key() == needed.key()
                            && other.kind == needed.kind
                    }) {
                        out.push(needed);
                    }
                }
                continue;
            }
            _ => continue,
        };
        let (Some(old), Some(new)) = (
            table_in(before, store, table),
            table_in(after, store, table),
        ) else {
            continue;
        };
        let Holds::Entity(entity) = &new.holds else {
            continue;
        };
        let was = old.columns.get(column);
        let Some(now) = new.columns.get(column) else {
            continue;
        };
        // PostgreSQL fills a generated column itself.
        if now.generated.is_some() {
            continue;
        }
        // No SQL reads or writes a sealed column, so nothing a person could
        // decide here would fill or fit one: [`migration_sql`] refuses it
        // or leaves it to `SET NOT NULL` instead (area 15, "Encrypted
        // fields"; chunk P9). Retiring one keeps its data, as any other's.
        let field = now.field.clone().unwrap_or_else(|| column.clone());
        // A field moved to new columns, since its column's type changes
        // other than by widening (chunk Q3b): its old columns retire with
        // nothing to decide, and its new ones are filled from them.
        let converts = was.is_none() && !now.retired && retyped(old, new, &field);
        let kind = match was {
            // A record's version starts at 1, with nothing to decide (area
            // 6, "A change made from an old copy"; chunk Q16).
            None if now.version => continue,
            // A total starts at 0, and is worked out from the records it
            // counts; so does its currency's column, at its one currency
            // (area 5, "Totals the runtime keeps"; chunk Q17).
            None if now.default.is_some() && !now.retired => continue,
            Some(was) if now.total.is_some() && !now.retired && was.total != now.total => continue,
            None if converts && !now.sealed => NeededKind::Backfill,
            None if !now.nullable && !now.sealed => NeededKind::Backfill,
            Some(was) if !was.retired && now.retired && retyped(old, new, &field) => continue,
            Some(was) if !was.retired && now.retired => NeededKind::Retire,
            Some(_) if now.sealed => continue,
            Some(was) if was.nullable && !now.nullable && !now.retired => NeededKind::Backfill,
            Some(was) if !now.retired && allows_less(was, now) => NeededKind::Refit,
            Some(was) if reads_less(was, now) => NeededKind::Unreadable,
            _ => continue,
        };
        let needed = Needed {
            store: store.clone(),
            table: table.clone(),
            column: column.clone(),
            entity: entity.clone(),
            field,
            kind,
            // On D1 every refit is worked out in Jadpo: SQLite keeps a
            // decimal as text, which no SQL compares as a number, and a
            // backfill there is worked out in Jadpo anyway (chunk Q20e).
            in_jadpo: kind == NeededKind::Refit
                && (was.is_some_and(|was| adds_pattern(was, now))
                    || after
                        .stores
                        .get(store)
                        .is_some_and(crate::sqlite::is_sqlite)),
            converts,
        };
        // A field stored in two columns (an amount of money, area 19) is
        // one decision.
        let decided = out.iter().any(|other: &Needed| {
            other.store == needed.store
                && other.table == needed.table
                && other.key() == needed.key()
                && other.kind == needed.kind
        });
        if !decided {
            out.push(needed);
        }
    }
    out
}

/// Whether field `field` (its born name) moves from the columns `old`
/// holds it in to others in `new` (chunk Q3b): its column's type changes
/// other than by widening, or its type now takes other columns, as an
/// `Int` becoming an amount of money does. A column only added, as a
/// standard type's new part, moves nothing.
pub fn retyped(old: &Table, new: &Table, field: &str) -> bool {
    let live = |table: &Table| -> BTreeSet<String> {
        table
            .columns
            .iter()
            .filter(|(_, column)| !column.retired && column.field.as_deref() == Some(field))
            .map(|(name, _)| name.clone())
            .collect()
    };
    let (was, now) = (live(old), live(new));
    // A column only added, as a standard type's new part, moves nothing.
    !was.is_empty() && !now.is_empty() && was.iter().any(|column| !now.contains(column))
}

/// Whether column `now` refuses a value `was` allowed; never when `was`
/// comes from a snapshot that didn't record what it allows.
pub fn narrowed(was: &Column, now: &Column) -> bool {
    match (&was.allows, &now.allows) {
        (Some(was), Some(now)) => narrows(was, now),
        _ => false,
    }
}

/// Whether column `now` refuses a value `was` allowed, a new `pattern:`
/// included: what needs a refit (chunk Q3).
pub fn allows_less(was: &Column, now: &Column) -> bool {
    narrowed(was, now) || adds_pattern(was, now)
}

/// Whether column `now` holds text to a pattern `was` didn't: one SQL
/// can't test, since PostgreSQL's regular expressions aren't Jadpo's, so
/// only Jadpo finds the stored values it refuses (chunk Q3). Never when
/// `was` comes from a snapshot that didn't record what it allows.
pub fn adds_pattern(was: &Column, now: &Column) -> bool {
    match (&was.allows, &now.allows) {
        (Some(was), Some(now)) => now.patterns.iter().any(|p| !was.patterns.contains(p)),
        _ => false,
    }
}

/// Whether column `now` holds a structured value as JSON whose type may
/// not read every value stored under `was`'s (chunk 5.9c): never for a
/// change that only widens what is read; always when `was` comes from a
/// snapshot that recorded nothing of what it read, before chunk 5.9c,
/// since nothing shows the values stored then read now.
pub fn reads_less(was: &Column, now: &Column) -> bool {
    if now.retired || was.retired || was.sql_type != now.sql_type {
        return false;
    }
    fn reads(column: &Column) -> Option<&crate::stored_json::Reads> {
        column.allows.as_ref().and_then(|a| a.json.as_ref())
    }
    match (reads(was), reads(now)) {
        (Some(was), Some(now)) => !crate::stored_json::reads_every(now, was),
        (None, Some(_)) => true,
        _ => false,
    }
}

/// Whether `now` refuses a value `was` allowed that SQL can find: a
/// variant gone, or a bound or length tighter or new. A new pattern is
/// [`adds_pattern`]'s, since no SQL finds the values it refuses.
pub fn narrows(was: &Allows, now: &Allows) -> bool {
    let tighter = |old: &Option<String>, new: &Option<String>, below: bool| match (old, new) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(old), Some(new)) => match (Num::parse(old), Num::parse(new)) {
            (Some(old), Some(new)) => {
                let order = new.compare(old);
                if below { order.is_gt() } else { order.is_lt() }
            }
            _ => old != new,
        },
    };
    let shorter = |old: Option<u64>, new: Option<u64>, below: bool| match (old, new) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(old), Some(new)) => {
            if below {
                new > old
            } else {
                new < old
            }
        }
    };
    (!was.values.is_empty() && was.values.iter().any(|v| !now.values.contains(v)))
        || (was.values.is_empty() && !now.values.is_empty())
        || tighter(&was.min, &now.min, true)
        || tighter(&was.max, &now.max, false)
        || shorter(was.min_length, now.min_length, true)
        || shorter(was.max_length, now.max_length, false)
}

/// The conditions under which a stored value of `column`, which `was`
/// held, breaks what `now` allows: none unless `now` allows less. A
/// pattern is left out, since PostgreSQL's regular expressions are not
/// Jadpo's.
fn refit(was: &Column, now: &Column, column: &str) -> Vec<String> {
    match &now.allows {
        Some(allows) if narrowed(was, now) => table::breaks(column, &allowed(allows, now)),
        _ => Vec::new(),
    }
}

/// What `allows` allows of `column`, as the SQL renderer reads it.
fn allowed<'a>(allows: &'a Allows, column: &Column) -> table::Allowed<'a> {
    table::Allowed {
        values: &allows.values,
        min: allows.min.as_deref(),
        max: allows.max.as_deref(),
        min_length: allows.min_length,
        max_length: allows.max_length,
        bytes: column.sql_type == "bytea",
    }
}

/// The name of the check holding the rules of the field `column` holds in
/// `table` (chunk Q3c): `tool_stars_rules`.
pub fn rules_check_name(table: &str, column: &str) -> String {
    crate::schema::object_name(&[table, column], "rules")
}

/// The name of the check holding the bound of the total the column
/// `column` of `table` keeps (chunk Q17): `project_todo_count_total`, so a
/// write it refuses is told from a check Jadpo should have kept to.
pub fn total_check_name(table: &str, column: &str) -> String {
    crate::schema::object_name(&[table, column], jadpo_std::write::TOTAL_CHECK_SUFFIX)
}

/// What SQL can test of what `column` allows, by its type (area 5, "A
/// field's rules in the database"; chunk Q3c): a text's variants and
/// lengths, a number's bounds, bytes' lengths. Never a pattern, since
/// PostgreSQL's regular expressions aren't Jadpo's, nor anything of a
/// value kept as JSON, sealed or generated, which no SQL tests. `None`
/// when the snapshot doesn't record what it allows, written before chunk
/// 3.10.
fn held(column: &Column) -> Option<(Vec<String>, Bounds)> {
    let allows = column.allows.as_ref()?;
    if column.sealed || column.generated.is_some() || allows.json.is_some() {
        return Some((Vec::new(), Bounds::default()));
    }
    let ty = column.sql_type.as_str();
    let number = matches!(
        ty,
        "smallint" | "integer" | "bigint" | "real" | "double precision"
    ) || ty.starts_with("numeric");
    let text = ty == "text" || ty.starts_with("char(") || ty.starts_with("varchar");
    let counted = text || ty == "bytea";
    Some((
        if text {
            allows.values.clone()
        } else {
            Vec::new()
        },
        Bounds {
            min: allows.min.clone().filter(|_| number),
            max: allows.max.clone().filter(|_| number),
            min_length: allows.min_length.filter(|_| counted),
            max_length: allows.max_length.filter(|_| counted),
        },
    ))
}

/// What both `was` and `now` allow of a column's rules, the loosest of
/// each: what a check holds while servers on either build may write it,
/// so neither has a write refused (chunk Q3c). A rule only one has is
/// none.
fn loosest(was: (Vec<String>, Bounds), now: (Vec<String>, Bounds)) -> (Vec<String>, Bounds) {
    let values = if was.0.is_empty() || now.0.is_empty() {
        Vec::new()
    } else {
        let mut all: Vec<String> = was.0.into_iter().chain(now.0).collect();
        all.sort();
        all.dedup();
        all
    };
    let bound = |a: Option<String>, b: Option<String>, lower: bool| match (a, b) {
        (Some(a), Some(b)) => match (Num::parse(&a), Num::parse(&b)) {
            (Some(x), Some(y)) => {
                let b_looser = if lower {
                    y.compare(x).is_lt()
                } else {
                    y.compare(x).is_gt()
                };
                Some(if b_looser { b } else { a })
            }
            _ => None,
        },
        _ => None,
    };
    let length = |a: Option<u64>, b: Option<u64>, lower: bool| match (a, b) {
        (Some(a), Some(b)) => Some(if lower { a.min(b) } else { a.max(b) }),
        _ => None,
    };
    (
        values,
        Bounds {
            min: bound(was.1.min, now.1.min, true),
            max: bound(was.1.max, now.1.max, false),
            min_length: length(was.1.min_length, now.1.min_length, true),
            max_length: length(was.1.max_length, now.1.max_length, false),
        },
    )
}

/// Sets the checks holding fields' rules on each entity table of `out`,
/// the next snapshot, from `latest` (chunk Q3c). A live column's holds
/// what both its latest snapshot and the source allow, since servers on
/// the build before may write it until the new one replaces them: a
/// change that allows more has its check widened at once, and one that
/// allows less, a refit, keeps the check it had until the next migration,
/// made once the build carrying the refit is deployed. A new column's
/// holds what the source allows, since no build wrote it, and a retired
/// column's stays as it was. A column the snapshot can't say what it
/// allowed has no check until the next migration, nor has a column
/// another check holds already, a fixed currency's.
fn set_rules_checks(latest: &Schema, out: &mut Schema) {
    for (store_name, store) in &mut out.stores {
        for (table_name, table) in &mut store.tables {
            if table.retired || !matches!(table.holds, Holds::Entity(_)) {
                continue;
            }
            let was = latest
                .stores
                .get(store_name)
                .and_then(|s| s.tables.get(table_name));
            table.checks.retain(|_, check| check.rules.is_none());
            let taken: BTreeSet<String> = table.checks.values().map(|c| c.column.clone()).collect();
            let mut checks = Vec::new();
            for (column_name, column) in &table.columns {
                if taken.contains(column_name) {
                    continue;
                }
                // A total's bound refuses a write to another record, the
                // one it counts, which maps it (chunk Q17).
                let name = if column.total.is_some() {
                    total_check_name(table_name, column_name)
                } else {
                    rules_check_name(table_name, column_name)
                };
                if column.retired {
                    if let Some(check) = was
                        .and_then(|t| t.checks.get(&name))
                        .filter(|check| check.rules.is_some())
                    {
                        checks.push((name, check.clone()));
                    }
                    continue;
                }
                let now = held(column);
                let rules = match was.and_then(|t| t.columns.get(column_name)) {
                    Some(old) if !old.retired => match (held(old), now) {
                        (Some(old), Some(now)) => Some(loosest(old, now)),
                        _ => None,
                    },
                    _ => now,
                };
                let Some((values, bounds)) = rules else {
                    continue;
                };
                if values.is_empty() && bounds == Bounds::default() {
                    continue;
                }
                checks.push((
                    name,
                    Check {
                        column: column_name.clone(),
                        values,
                        geography: false,
                        rules: Some(bounds),
                        rule: None,
                    },
                ));
            }
            table.checks.extend(checks);
            set_rule_checks(was, table);
        }
    }
}

/// Sets the checks holding an entity's rules across its fields on
/// `table`, from `was`, its latest snapshot (area 5, "Rules across an
/// entity's fields"; chunk Q14), as a field's rules are set: a new table's
/// hold what the source asks; a rule added to a table the build before
/// wrote waits for the next migration, since a server still on that build
/// may write a record that breaks it; one that waited is made; and a rule
/// that changes holds what either build allows, both conditions joined
/// with `OR`, until the next migration carries the new one alone.
fn set_rule_checks(was: Option<&Table>, table: &mut Table) {
    for (name, check) in table.checks.iter_mut() {
        let Some(rule) = check.rule.as_mut() else {
            continue;
        };
        let Some(was) = was else {
            continue;
        };
        let now = rule.conditions.first().cloned().unwrap_or_default();
        match was.checks.get(name).and_then(|check| check.rule.as_ref()) {
            None => rule.waiting = true,
            Some(old) => {
                if let Some(before) = old.conditions.first()
                    && *before != now
                {
                    rule.conditions = vec![now, before.clone()];
                }
            }
        }
    }
}

/// The born name of the entity `table` holds, for a field's name.
fn entity_of(table: Option<&Table>) -> String {
    match table.map(|t| &t.holds) {
        Some(Holds::Entity(entity)) => entity.clone(),
        _ => String::new(),
    }
}

fn table_in<'s>(schema: &'s Schema, store: &str, table: &str) -> Option<&'s Table> {
    schema.stores.get(store).and_then(|s| s.tables.get(table))
}

/// A migration's SQL, per store, and a word for each statement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sql {
    /// Each store's statements, in the order they run.
    pub stores: BTreeMap<String, Vec<Statement>>,
    /// Each D1 store's statements, written for SQLite, its `sqlite.sql`
    /// (chunk Q20).
    pub sqlite: BTreeMap<String, Vec<Statement>>,
}

/// One statement and what it does, in words: `add column`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub sql: String,
    pub does: &'static str,
}

impl Sql {
    /// The `postgres.sql` document.
    pub fn to_document(&self, name: &str) -> String {
        document(name, &self.stores)
    }

    /// The `sqlite.sql` document, for the D1 stores (chunk Q20).
    pub fn to_sqlite_document(&self, name: &str) -> String {
        document(name, &self.sqlite)
    }

    pub fn count(&self) -> usize {
        self.stores
            .values()
            .chain(self.sqlite.values())
            .map(Vec::len)
            .sum()
    }

    /// What its statements do, each kind once, in order of first use.
    pub fn summary(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for statement in self.stores.values().chain(self.sqlite.values()).flatten() {
            if !out.contains(&statement.does) {
                out.push(statement.does);
            }
        }
        out
    }
}

/// A migration's SQL document: each store's section, opened by `-- store:
/// <name>`.
fn document(name: &str, stores: &BTreeMap<String, Vec<Statement>>) -> String {
    let mut out = format!(
        "-- {name}: written by `jadpo migrate new` from the snapshots; never edit it by hand.\n"
    );
    for (store, statements) in stores {
        out.push_str(&format!("\n-- store: {store}\n"));
        for statement in statements {
            out.push_str(&statement.sql);
            out.push_str(";\n");
        }
    }
    out
}

/// A store's section of a `postgres.sql`, as `migrate apply` runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub store: String,
    pub sql: String,
}

/// The sections of a `postgres.sql` document, in order.
pub fn sections(document: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for line in document.lines() {
        if let Some(store) = line.strip_prefix("-- store: ") {
            out.push(Section {
                store: store.trim().to_string(),
                sql: String::new(),
            });
            continue;
        }
        if let Some(section) = out.last_mut() {
            section.sql.push_str(line);
            section.sql.push('\n');
        }
    }
    for section in &mut out {
        section.sql = section.sql.trim().to_string();
    }
    out
}

/// The digest a store records for a migration's section.
pub fn section_digest(sql: &str) -> String {
    blake3::hash(sql.as_bytes()).to_hex()[..16].to_string()
}

/// The SQL from `before` to `after`, with `decided` giving each needed
/// decision (`None` while it is still to make, which leaves a comment in
/// its place). Changes this compiler can't migrate yet are refused.
pub fn migration_sql(
    before: &Schema,
    after: &Schema,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
) -> Result<Sql, Vec<Refusal>> {
    // A store on D1 takes SQL written for SQLite, its `sqlite.sql`
    // (chunk Q20).
    let sqlite = crate::sqlite::migration_sql(before, after, decided);
    let before = &crate::sqlite::stores_on(before, false);
    let after = &crate::sqlite::stores_on(after, false);
    let all = changes(before, after);
    let needed = decisions_needed(before, after);
    // Each decision worked out once: a computed backfill's is a body
    // checked and written as SQL.
    let made: Vec<Option<Decided>> = needed.iter().map(decided).collect();
    let decided = |need: &Needed| -> Option<Decided> {
        needed
            .iter()
            .position(|n| n == need)
            .and_then(|at| made[at].clone())
    };
    // The stores whose section fills a backfill in batches: there every
    // column a backfill fills is made required in the section's last
    // steps, once every batch is filled (chunk 5.8b).
    let batched: BTreeSet<&str> = needed
        .iter()
        .zip(&made)
        .filter(|(need, made)| {
            need.kind == NeededKind::Backfill
                && matches!(made, Some(Decided::Computed(_) | Decided::InJadpo { .. }))
        })
        .map(|(need, _)| need.store.as_str())
        .collect();
    let mut refusals = Vec::new();
    let mut plans: BTreeMap<String, Plan> = BTreeMap::new();
    for change in &all {
        let (store, table) = change.table();
        let plan = plans.entry(store.to_string()).or_default();
        let new = table.and_then(|t| table_in(after, store, t));
        let old = table.and_then(|t| table_in(before, store, t));
        match change {
            Change::AddStore { .. } => {}
            Change::AddTable { table, .. } => {
                if let Some(new) = new {
                    plan.create.push(Statement {
                        sql: create_table(table, new),
                        does: "create table",
                    });
                    // What a quantity's column holds (area 19, chunk 5.5w).
                    let mut commented: Vec<(&String, &Column)> = new
                        .columns
                        .iter()
                        .filter(|(_, column)| column.comment.is_some())
                        .collect();
                    commented.sort_by_key(|(_, column)| column.position);
                    for (name, column) in commented {
                        plan.create.push(Statement {
                            sql: table::comment_on_column(table, name, column.comment.as_deref()),
                            does: "comment on column",
                        });
                    }
                    for name in new.unique.keys() {
                        plan.constraints.push(add_unique(table, name, new));
                    }
                    for name in new.checks.keys() {
                        plan.constraints.push(add_check(table, name, new));
                    }
                    for name in new.foreign_keys.keys() {
                        plan.references.push(add_foreign_key(table, name, new));
                    }
                    for name in new.indexes.keys() {
                        plan.indexes.push(create_index(table, name, new));
                    }
                    // A time-series entity's table, made a hypertable
                    // while it holds no row (chunk TS1).
                    if let Some(hypertable) = &new.hypertable {
                        plan.hypertables.push(Statement {
                            sql: table::create_hypertable(
                                table,
                                &hypertable.time,
                                &hypertable.partition,
                                false,
                            ),
                            does: "make a hypertable",
                        });
                    }
                }
            }
            // A table that becomes a time series, or whose partitions
            // change (chunk TS1). TimescaleDB can't turn a hypertable back
            // into a table, nor partition one by another column.
            Change::TimeSeries { table, .. } => {
                let (Some(old), Some(new)) = (old, new) else {
                    continue;
                };
                let what = old.holds.to_string();
                match (&old.hypertable, &new.hypertable) {
                    (None, Some(hypertable)) => {
                        if old.primary_key != new.primary_key {
                            plan.hypertables.push(Statement {
                                sql: table::drop_constraint(table, &old.primary_key.name),
                                does: "drop primary key",
                            });
                            plan.hypertables.push(Statement {
                                sql: table::add_primary_key(
                                    table,
                                    &new.primary_key.name,
                                    &new.primary_key.columns,
                                ),
                                does: "add primary key",
                            });
                        }
                        plan.hypertables.push(Statement {
                            sql: format!(
                                "{}\n{}",
                                table::comment(&format!(
                                    "moves every row of `{table}` into the hypertable's partitions, holding the table locked against reads and writes while it copies them: best applied while the table is quiet"
                                )),
                                table::create_hypertable(
                                    table,
                                    &hypertable.time,
                                    &hypertable.partition,
                                    true,
                                )
                            ),
                            does: "make a hypertable of the rows there",
                        });
                    }
                    (Some(_), None) => refusals.push(Refusal {
                        change: format!("{what} no longer kept as a time series"),
                        reason: "TimescaleDB can't turn a hypertable back into a table. Declare a new entity without `time_series:`, copy the records across in an action, then remove this one.".into(),
                    }),
                    (Some(was), Some(now)) if was.time != now.time => refusals.push(Refusal {
                        change: format!(
                            "{what} kept as a time series by `{}` instead of `{}`",
                            now.time, was.time
                        ),
                        reason: "TimescaleDB can't partition a hypertable by another column. Declare a new entity kept by the new field, copy the records across in an action, then remove this one.".into(),
                    }),
                    (Some(was), Some(now)) => {
                        if was.partition != now.partition {
                            plan.hypertables.push(Statement {
                                sql: table::set_partition(table, &now.partition),
                                does: "change the time each new partition holds",
                            });
                        }
                    }
                    (None, None) => refusals.push(Refusal {
                        change: format!("{what}'s primary key changes"),
                        reason: "An entity's primary key is its `id`, and a time-series entity's its `id` and its time field; nothing else changes it.".into(),
                    }),
                }
            }
            // Nothing in the database changes: the table stays, and what
            // it refers to goes as a reference dropped.
            Change::RetireTable { table, .. } => {
                let need = needed.iter().find(|n| {
                    n.store == store && &n.table == table && n.kind == NeededKind::RetireEntity
                });
                if let Some(need) = need
                    && decided(need).is_none()
                {
                    plan.columns.push(waiting(need));
                }
            }
            Change::ReviveTable { table, .. } => {
                refusals.push(Refusal {
                    change: format!("retired table `{table}` comes back"),
                    reason: format!(
                        "An entity can't take back a retired table: its records have been out of the app's reach, and erasure's and retention's, since it was retired. Drop it first with `jadpo migrate new <purpose> --drop {}`, which needs a person's acceptance, then add the entity in a later migration.",
                        entity_of(old)
                    ),
                });
            }
            Change::DropTable { table, .. } => {
                let need = needed.iter().find(|n| {
                    n.store == store && &n.table == table && n.kind == NeededKind::DropEntity
                });
                match need {
                    Some(need) => match decided(need) {
                        Some(Decided::Dropped) => plan.removals.push(Statement {
                            sql: table::drop_table(table),
                            does: "drop table",
                        }),
                        _ => plan.columns.push(waiting(need)),
                    },
                    // `--drop jadpo_flags` asked for this, and an acceptance
                    // says so: the one system table that goes.
                    None if FLAG_TABLES.contains(&table.as_str())
                        && old.is_some_and(|t| matches!(t.holds, Holds::System(_))) =>
                    {
                        plan.removals.push(Statement {
                            sql: table::drop_table(table),
                            does: "drop table",
                        });
                    }
                    None => {
                        let what =
                            old.map_or_else(|| format!("table `{table}`"), |t| t.holds.to_string());
                        refusals.push(Refusal {
                            change: format!("{what} removed"),
                            reason: "A table is dropped only after it was retired, in an earlier migration, and only an entity's table: a system table stays, since what it holds can't be judged from here.".into(),
                        });
                    }
                }
            }
            Change::AddColumn { table, column, .. } => {
                let Some(col) = new.and_then(|t| t.columns.get(column)) else {
                    continue;
                };
                // Existing rows would need a sealed value, which takes the
                // application's key and each row's `id`, so no SQL makes one
                // (area 15, "Encrypted fields"; chunk P9).
                if col.sealed && !col.nullable {
                    refusals.push(Refusal {
                        change: format!("required sealed column `{table}.{column}` added"),
                        reason: "A migration can't seal a value for the rows already there: that takes the application's key, which SQL never sees. Add the field as optional, set it on every record in an action, then make it required.".into(),
                    });
                    continue;
                }
                let need = needed
                    .iter()
                    .find(|n| &n.table == table && &n.column == column);
                // A record's version, added to a table that may hold
                // records: each starts at 1, as a new record does (chunk
                // Q16), and every write sets it from then on.
                if col.version {
                    plan.columns.push(Statement {
                        sql: table::add_column(
                            table,
                            column,
                            &format!("{} NOT NULL DEFAULT 1", col.sql_type),
                        ),
                        does: "add column",
                    });
                    plan.columns.push(Statement {
                        sql: table::drop_default(table, column),
                        does: "drop default",
                    });
                    continue;
                }
                // A total, which the rows there hold as 0 until it is
                // worked out below, and a row a server on the build before
                // adds holds as 0 too (chunk Q17).
                if let Some(default) = col.default.as_deref().filter(|_| !col.retired) {
                    plan.columns.push(Statement {
                        sql: table::add_column(
                            table,
                            column,
                            &format!("{} NOT NULL DEFAULT {default}", col.sql_type),
                        ),
                        does: "add column",
                    });
                    continue;
                }
                plan.columns.push(Statement {
                    sql: table::add_column(
                        table,
                        column,
                        &table::generated_type(&col.sql_type, col.generated.as_deref()),
                    ),
                    does: "add column",
                });
                if let Some(comment) = &col.comment {
                    plan.columns.push(Statement {
                        sql: table::comment_on_column(table, column, Some(comment)),
                        does: "comment on column",
                    });
                }
                if let Some(need) = need {
                    let key = new
                        .map(|t| t.primary_key.columns.clone())
                        .unwrap_or_default();
                    // A value held in several columns, an amount of
                    // money's two, is worked out once in Jadpo and fills
                    // them all, from its first (chunk Q3b).
                    let held_columns: Vec<(&str, &str, bool)> = match (decided(need), new) {
                        (Some(Decided::InJadpo { .. }), Some(new)) => new
                            .ordered()
                            .into_iter()
                            .filter(|(name, c)| {
                                !c.retired
                                    && c.field == col.field
                                    && old.is_none_or(|old| !old.columns.contains_key(*name))
                            })
                            .map(|(name, c)| (name.as_str(), c.sql_type.as_str(), c.nullable))
                            .collect(),
                        _ => Vec::new(),
                    };
                    if held_columns.len() > 1 && held_columns[0].0 != column {
                        continue;
                    }
                    let held_columns = if held_columns.len() > 1 {
                        held_columns
                    } else {
                        vec![(column.as_str(), col.sql_type.as_str(), col.nullable)]
                    };
                    let filled = backfill(
                        table,
                        &key,
                        &held_columns,
                        &[],
                        need,
                        &decided,
                        (batched.contains(store), !need.converts || !col.nullable),
                        new.and_then(version_column),
                    );
                    plan.fill(table, filled);
                }
            }
            Change::AlterColumn { table, column, .. } => {
                let (Some(was), Some(now)) = (
                    old.and_then(|t| t.columns.get(column)),
                    new.and_then(|t| t.columns.get(column)),
                ) else {
                    continue;
                };
                // A generated column is made again from its new
                // expression, with the indexes on it (area 16, "Search").
                if was.generated.is_some() || now.generated.is_some() {
                    plan.columns.push(Statement {
                        sql: table::drop_column(table, column),
                        does: "drop generated column",
                    });
                    plan.columns.push(Statement {
                        sql: table::add_column(
                            table,
                            column,
                            &table::generated_type(&now.sql_type, now.generated.as_deref()),
                        ),
                        does: "add column",
                    });
                    if let Some(new) = new {
                        for (name, index) in &new.indexes {
                            let added = all.iter().any(|other| {
                                matches!(other, Change::AddIndex { table: t, name: n, .. } if t == table && n == name)
                            });
                            if index.columns.contains(column) && !added {
                                plan.indexes.push(create_index(table, name, new));
                            }
                        }
                    }
                    continue;
                }
                if was.comment != now.comment {
                    plan.columns.push(Statement {
                        sql: table::comment_on_column(table, column, now.comment.as_deref()),
                        does: "comment on column",
                    });
                }
                // A field that becomes a total, or stops being one (chunk
                // Q17): a row added without it starts at 0, or at nothing.
                if was.default != now.default {
                    plan.columns.push(Statement {
                        sql: match &now.default {
                            Some(default) => table::set_default(table, column, default),
                            None => table::drop_default(table, column),
                        },
                        does: if now.default.is_some() {
                            "set default"
                        } else {
                            "drop default"
                        },
                    });
                }
                // Stored values would have to be sealed or opened one by
                // one with the key, which SQL never sees (area 15, "Encrypted
                // fields"; chunk P9). Retiring a field isn't a change of what
                // its column holds.
                if was.sealed != now.sealed && !now.retired {
                    let word = if now.sealed { "on" } else { "off" };
                    refusals.push(Refusal {
                        change: format!("column `{table}.{column}` turns `encrypted:` {word}"),
                        reason: "Turning `encrypted:` on or off needs a data migration, since stored values would have to be sealed or opened one by one with the application's key, which SQL never sees. Add a new field with the setting you want, copy each record's value across in an action, then retire the old field.".into(),
                    });
                    continue;
                }
                if now.sealed
                    && !now.retired
                    && was.allows.is_some()
                    && (allows_less(was, now) || reads_less(was, now))
                {
                    refusals.push(Refusal {
                        change: format!("sealed column `{table}.{column}` allows less"),
                        reason: "No SQL finds the stored values a sealed field no longer allows, since none can read them, and reading one back would then be a defect. Add a new field with the narrower type, copy each record's value across in an action, then retire the old field.".into(),
                    });
                    continue;
                }
                if was.sql_type != now.sql_type {
                    if widens(&was.sql_type, &now.sql_type) {
                        plan.columns.push(Statement {
                            sql: table::change_type(table, column, &now.sql_type),
                            does: "change column type",
                        });
                    } else {
                        refusals.push(Refusal {
                            change: format!(
                                "column `{table}.{column}` changes from `{}` to `{}`",
                                was.sql_type, now.sql_type
                            ),
                            reason: "Only a change that keeps every stored value (a wider whole number, more digits) is migrated by this compiler; others need a conversion whose form isn't decided yet.".into(),
                        });
                        continue;
                    }
                }
                if was.retired && !now.retired {
                    let field = format!(
                        "{}.{}",
                        entity_of(old),
                        was.field.as_deref().unwrap_or(column)
                    );
                    refusals.push(Refusal {
                        change: format!("retired column `{table}.{column}` comes back"),
                        reason: format!(
                            "A field can't take back a retired column's name: drop it first with `jadpo migrate new <purpose> --drop {field}`, which needs a person's acceptance, then add the field in a later migration."
                        ),
                    });
                    continue;
                }
                let need = needed
                    .iter()
                    .find(|n| &n.table == table && &n.column == column);
                // A structured value's type that may read less (chunk
                // 5.9c): its stored values are checked first, or, with a
                // backfill, those it doesn't read are rewritten.
                if reads_less(was, now)
                    && let Some(key) = new.map(|t| &t.primary_key.columns)
                    && let [key] = key.as_slice()
                {
                    let field =
                        need.map_or_else(|| format!("{}.{column}", entity_of(new)), Needed::key);
                    match need.and_then(decided) {
                        Some(Decided::InJadpo { reads, code, .. }) => {
                            plan.batches.push(Statement {
                                sql: table::rewrite_in_jadpo(
                                    &field,
                                    table,
                                    key,
                                    column,
                                    &now.sql_type,
                                    &reads,
                                    &code,
                                ),
                                does: "rewrite values no longer read in batches in Jadpo",
                            })
                        }
                        _ => plan.checks.push(Statement {
                            sql: table::check_in_jadpo(&field, table, key, column),
                            does: "check stored values in batches in Jadpo",
                        }),
                    }
                }
                match need {
                    Some(need) if need.kind == NeededKind::Unreadable => {}
                    Some(need) => {
                        let key = new
                            .map(|t| t.primary_key.columns.clone())
                            .unwrap_or_default();
                        let filled = backfill(
                            table,
                            &key,
                            &[(column.as_str(), now.sql_type.as_str(), now.nullable)],
                            &refit(was, now, column),
                            need,
                            &decided,
                            (batched.contains(store), true),
                            new.and_then(version_column),
                        );
                        plan.fill(table, filled);
                    }
                    None if !was.nullable && now.nullable => plan.columns.push(Statement {
                        sql: table::drop_not_null(table, column),
                        does: "allow none",
                    }),
                    // A sealed field made required: no SQL fills it, so a
                    // record still without a value stops the migration.
                    None if was.nullable && !now.nullable && now.sealed && !now.retired => {
                        plan.columns.push(Statement {
                            sql: table::set_not_null(table, column),
                            does: "require a value",
                        })
                    }
                    None => {}
                }
            }
            Change::RemoveColumn { table, column, .. }
                if old
                    .and_then(|t| t.columns.get(column))
                    .is_some_and(|c| c.generated.is_some()) =>
            {
                plan.columns.push(Statement {
                    sql: table::drop_column(table, column),
                    does: "drop generated column",
                });
            }
            Change::RemoveColumn { table, column, .. } => {
                let was = old.and_then(|t| t.columns.get(column));
                let need = was.filter(|was| was.retired).and_then(|was| {
                    let field = was.field.as_deref().unwrap_or(column);
                    needed.iter().find(|n| {
                        n.store == store
                            && &n.table == table
                            && n.kind == NeededKind::DropField
                            && n.field == field
                    })
                });
                match need {
                    Some(need) => match decided(need) {
                        Some(Decided::Dropped) => plan.removals.push(Statement {
                            sql: table::drop_column(table, column),
                            does: "drop column",
                        }),
                        // One line for a field held in several columns.
                        _ if &need.column == column => plan.columns.push(waiting(need)),
                        _ => {}
                    },
                    None => refusals.push(Refusal {
                        change: format!("column `{table}.{column}` dropped"),
                        reason: "A column is dropped only after it was retired, in an earlier migration.".into(),
                    }),
                }
            }
            // A unique rule holding a value kept as JSON is a unique index
            // of its digest, dropped as an index is (chunk Q2).
            Change::DropUnique { name, .. }
                if old
                    .and_then(|t| t.unique.get(name))
                    .is_some_and(Unique::is_index) =>
            {
                plan.drop.push(Statement {
                    sql: table::drop_index(name),
                    does: "drop unique rule",
                });
            }
            Change::DropForeignKey { table, name, .. }
            | Change::DropUnique { table, name, .. }
            | Change::DropCheck { table, name, .. } => {
                plan.drop.push(Statement {
                    sql: table::drop_constraint(table, name),
                    does: "drop constraint",
                });
            }
            Change::DropIndex { name, .. } => plan.drop.push(Statement {
                sql: table::drop_index(name),
                does: "drop index",
            }),
            Change::AddUnique { table, name, .. } => {
                if let Some(new) = new {
                    // Over columns the table had, before anything else,
                    // so a refused migration has applied nothing; over a
                    // column it adds, once it is filled.
                    let had = new.unique.get(name).is_some_and(|unique| {
                        unique
                            .columns
                            .iter()
                            .all(|column| old.is_some_and(|old| old.columns.contains_key(column)))
                    });
                    let found = unique_duplicates(table, name, new);
                    if had {
                        plan.duplicates.extend(found);
                    } else {
                        plan.constraints.extend(found);
                    }
                    plan.constraints.push(add_unique(table, name, new));
                }
            }
            Change::AddCheck { table, name, .. } => {
                if let Some(new) = new {
                    // A field's rules on a table with rows (chunk Q3c):
                    // added `NOT VALID`, holding every row written from
                    // then on, and proved in a step of its own.
                    match new.checks.get(name) {
                        // An entity's rule on a table with rows (chunk
                        // Q14), added and proved as a field's rules are.
                        Some(Check {
                            rule: Some(rule), ..
                        }) if old.is_some() => {
                            let condition = rule.condition();
                            plan.constraints.push(Statement {
                                sql: table::add_condition_not_valid(table, name, &condition),
                                does: "add check",
                            });
                            plan.proofs.push(Statement {
                                sql: format!(
                                    "{}{}: rule `{}`\n{}",
                                    jadpo_std::migration::BREAKS_MARKER,
                                    entity_of(Some(new)),
                                    rule.name,
                                    table::count_breaking(table, &condition)
                                ),
                                does: "count stored records its rule refuses",
                            });
                            plan.proofs.push(Statement {
                                sql: table::validate_constraint(table, name),
                                does: "check every stored record keeps its rule",
                            });
                        }
                        Some(check) if check.rules.is_some() && old.is_some() => {
                            let condition = rules_condition(check, new);
                            plan.constraints.push(Statement {
                                sql: table::add_condition_not_valid(table, name, &condition),
                                does: "add check",
                            });
                            let field = new
                                .columns
                                .get(&check.column)
                                .and_then(|c| c.field.as_deref())
                                .unwrap_or(&check.column);
                            plan.proofs.push(Statement {
                                sql: format!(
                                    "{}{}.{field}: {}\n{}",
                                    jadpo_std::migration::BREAKS_MARKER,
                                    entity_of(Some(new)),
                                    check.written(),
                                    table::count_breaking(table, &condition)
                                ),
                                does: "count stored values its field's rules refuse",
                            });
                            plan.proofs.push(Statement {
                                sql: table::validate_constraint(table, name),
                                does: "check every stored value keeps its field's rules",
                            });
                        }
                        _ => plan.constraints.push(add_check(table, name, new)),
                    }
                }
            }
            Change::AddForeignKey { table, name, .. } => {
                if let Some(new) = new {
                    plan.references.push(add_foreign_key(table, name, new));
                }
            }
            Change::AddIndex { table, name, .. } => {
                if let Some(new) = new {
                    plan.indexes.push(create_index(table, name, new));
                }
            }
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }
    // Each store that keeps a record of which files its records hold
    // counts them with a trigger on each table with a column holding
    // files: a `File` column, or a structured value with files inside,
    // however deep (area 16, "Deleting and erasing"; chunk B3).
    let stores: BTreeSet<&String> = before.stores.keys().chain(after.stores.keys()).collect();
    for store in stores {
        let had = held_files(before, store);
        let has = held_files(after, store);
        if had == has {
            continue;
        }
        let plan = plans.entry(store.clone()).or_default();
        let starts = had.is_none() && has.is_some();
        let had = had.unwrap_or_default();
        let has = has.unwrap_or_default();
        // The functions the triggers and counts below run, made when the
        // store starts its record, and made again whenever a structured
        // value's files are counted, as a record made before they were
        // has a function that reads only `File` columns.
        let walks = has
            .values()
            .chain(had.values())
            .flatten()
            .any(|held| held.within.is_some());
        if starts || walks {
            plan.files.push(Statement {
                sql: table::create_files_within(),
                does: "create the function that finds the files a value holds",
            });
            plan.files.push(Statement {
                sql: table::create_files_function(),
                does: "create the function that counts a file's holders",
            });
        }
        // What a drop lets go of, counted before its column or table goes,
        // since no trigger sees a row of it again: its bytes go once nothing
        // else holds them (chunk V3). A column's trigger is made again
        // first, which keeps writes out of the table until this commits; a
        // table has only this statement to do so.
        for (name, columns) in &had {
            let kept = table_in(after, store, name);
            let gone: Vec<table::Held> = columns
                .iter()
                .filter(|held| kept.is_none_or(|table| !table.columns.contains_key(&held.column)))
                .cloned()
                .collect();
            if gone.is_empty() {
                continue;
            }
            if kept.is_none() {
                plan.releases.push(Statement {
                    sql: table::lock_against_writes(name),
                    does: "lock against writes",
                });
            }
            plan.releases.push(Statement {
                sql: table::release_held_files(name, &gone),
                does: "let go of the files its rows hold",
            });
        }
        for (name, columns) in &has {
            let was = had.get(name);
            if was == Some(columns) {
                continue;
            }
            if was.is_some() {
                plan.files.push(Statement {
                    sql: table::drop_files_trigger(name),
                    does: "drop the trigger that counts a file's holders",
                });
            }
            plan.files.push(Statement {
                sql: table::create_files_trigger(name, columns),
                does: "count a file's holders",
            });
            // A column whose type now finds its files elsewhere in its
            // value lets go of those it found before, then counts them
            // where they are now.
            let moved: Vec<table::Held> = was
                .into_iter()
                .flatten()
                .filter(|held| {
                    columns
                        .iter()
                        .any(|now| now.column == held.column && now != *held)
                })
                .cloned()
                .collect();
            if !moved.is_empty() {
                plan.files.push(Statement {
                    sql: table::release_held_files(name, &moved),
                    does: "let go of the files its rows hold",
                });
            }
            // The files rows already hold, in columns no trigger counted.
            let stored: Vec<table::Held> = columns
                .iter()
                .filter(|held| {
                    was.is_none_or(|was| !was.contains(held))
                        && table_in(before, store, name)
                            .is_some_and(|table| table.columns.contains_key(&held.column))
                })
                .cloned()
                .collect();
            if !stored.is_empty() {
                plan.files.push(Statement {
                    sql: table::count_held_files(name, &stored),
                    does: "count the files stored rows hold",
                });
            }
        }
        for name in had.keys() {
            if !has.contains_key(name) && table_in(after, store, name).is_some() {
                plan.files.push(Statement {
                    sql: table::drop_files_trigger(name),
                    does: "drop the trigger that counts a file's holders",
                });
            }
        }
    }
    // Each table searched in an engine notes the records whose kept
    // columns change, for the engine (area 16, "An engine instead of
    // PostgreSQL"; chunk C4): a trigger made again whenever those columns
    // change, after the function it runs, made once the store keeps the
    // table it notes them in.
    let stores: BTreeSet<&String> = before.stores.keys().chain(after.stores.keys()).collect();
    for store in stores {
        let had = searched_tables(before, store);
        let has = searched_tables(after, store);
        if had == has {
            continue;
        }
        let plan = plans.entry(store.clone()).or_default();
        if had.is_empty() {
            plan.files.push(Statement {
                sql: jadpo_sql::search::create_pending_function(),
                does: "create the function that notes records an engine keeps",
            });
        }
        for (name, kept) in &has {
            let was = had.get(name);
            if was == Some(kept) {
                continue;
            }
            if was.is_some() {
                plan.files.push(Statement {
                    sql: jadpo_sql::search::drop_pending_trigger(name),
                    does: "drop the trigger that notes records an engine keeps",
                });
            }
            plan.files.push(Statement {
                sql: jadpo_sql::search::create_pending_trigger(name, &kept.2, &kept.0, &kept.1),
                does: "note the records an engine keeps as they change",
            });
        }
        for name in had.keys() {
            if !has.contains_key(name) && table_in(after, store, name).is_some() {
                plan.files.push(Statement {
                    sql: jadpo_sql::search::drop_pending_trigger(name),
                    does: "drop the trigger that notes records an engine keeps",
                });
            }
        }
    }
    // Each total the database keeps (area 5, "Totals the runtime keeps";
    // chunk Q17): a function on each counted table, run by its three
    // triggers after each statement, made again whenever what it keeps
    // changes, and each total new or changed worked out from the records
    // there, with the counted table locked against writes, so no record
    // is written between the count and the trigger that keeps it.
    let stores: BTreeSet<&String> = before.stores.keys().chain(after.stores.keys()).collect();
    for store in stores {
        let had = totals_kept(before, store);
        let has = totals_kept(after, store);
        if had == has {
            continue;
        }
        let plan = plans.entry(store.clone()).or_default();
        for (counted, kept) in &has {
            let was = had.get(counted);
            if was == Some(kept) {
                continue;
            }
            let existed = table_in(before, store, counted).is_some();
            let function = totals_function(counted);
            let mut statements = Vec::new();
            if existed {
                statements.push(Statement {
                    sql: table::lock_against_writes(counted),
                    does: "lock against writes",
                });
            }
            let held: Vec<jadpo_sql::totals::Kept<'_>> = kept.iter().map(kept_of).collect();
            statements.push(Statement {
                sql: jadpo_sql::totals::create_function(&function, &held),
                does: "create the function that keeps its totals",
            });
            if was.is_none() {
                for sql in jadpo_sql::totals::create_triggers(counted, &function) {
                    statements.push(Statement {
                        sql,
                        does: "keep its totals after each statement",
                    });
                }
            }
            // Each total new or changed, worked out from the rows there.
            for (total, (parent, column, total_held)) in held.iter().zip(kept) {
                let same = was.is_some_and(|was| {
                    was.iter()
                        .any(|(p, c, h)| p == parent && c == column && h == total_held)
                });
                if same || !existed {
                    continue;
                }
                if let Some(breaks) = total_breaks(after, store, counted, total, total_held) {
                    statements.push(breaks);
                }
                statements.push(Statement {
                    sql: jadpo_sql::totals::work_out(counted, total),
                    does: "work the total out from the records there",
                });
                // A field that was optional, now a total: every row holds
                // one once it is worked out.
                if table_in(before, store, parent)
                    .and_then(|t| t.columns.get(column))
                    .is_some_and(|was| was.nullable)
                {
                    statements.push(Statement {
                        sql: table::set_not_null(parent, column),
                        does: "require a value",
                    });
                }
            }
            if existed {
                plan.totals_locked.extend(statements);
            } else {
                plan.totals.extend(statements);
            }
        }
        // A table no total counts any more: its function goes, with the
        // triggers that run it.
        for counted in had.keys() {
            if !has.contains_key(counted) {
                plan.totals.push(Statement {
                    sql: jadpo_sql::totals::drop_function(&totals_function(counted)),
                    does: "drop the function that kept its totals",
                });
            }
        }
    }
    let mut out = Sql::default();
    for (store, mut plan) in plans {
        // An extension the store's columns need now and didn't before,
        // created first (area 21, chunk 5.5v1).
        let had = extensions(before, &store);
        let created: Vec<Statement> = extensions(after, &store)
            .into_iter()
            .filter(|extension| !had.contains(extension))
            .map(|extension| Statement {
                sql: table::create_extension(extension),
                does: "create extension",
            })
            .collect();
        let last = plan.last_steps();
        // Each field's rules added to a table with rows, proved in a step
        // of its own once everything else is made, reading every row
        // under `SHARE UPDATE EXCLUSIVE`, which lets reads and writes go
        // on (chunk Q3c). A retired column or table that goes for good
        // goes in that step too, after the proof, so a migration refused
        // there has lost nothing.
        let mut proofs = std::mem::take(&mut plan.proofs);
        let mut totals_locked = std::mem::take(&mut plan.totals_locked);
        if let Some(first) = totals_locked.first_mut() {
            first.sql = table::in_a_step(
                "keep each total of a table there before, working it out with the table locked against writes",
                &first.sql,
            );
        }
        if let Some(first) = proofs.first_mut() {
            first.sql = table::in_a_step(
                "check every stored value keeps its field's rules, locking out neither reads nor writes",
                &first.sql,
            );
        }
        // Checks come first, so a migration refused for a stored value its
        // type no longer reads (chunk 5.9c), or for records a new unique
        // rule would hold the same, has applied nothing.
        let statements: Vec<Statement> = plan
            .duplicates
            .into_iter()
            .chain(plan.checks)
            .chain(created)
            .chain(plan.drop)
            .chain(plan.create)
            .chain(plan.columns)
            .chain(plan.batches)
            .chain(last)
            .chain(plan.hypertables)
            .chain(plan.constraints)
            .chain(plan.references)
            .chain(plan.indexes)
            .chain(plan.files)
            .chain(plan.totals)
            .chain(plan.releases)
            .chain(totals_locked)
            .chain(proofs)
            .chain(plan.removals)
            .collect();
        if !statements.is_empty() {
            out.stores.insert(store, statements);
        }
    }
    out.sqlite = sqlite?.stores;
    Ok(out)
}

/// Each total `schema` keeps in `store` (chunk Q17), by the table it
/// counts, each with the table and column it is kept in, in the order of
/// those tables' names and their columns': a retired column's too, which
/// a server still on the build before reads, until it is dropped. Only a
/// total whose table and counted table are both there.
pub fn totals_kept(
    schema: &Schema,
    store: &str,
) -> BTreeMap<String, Vec<(String, String, TotalHeld)>> {
    let mut out: BTreeMap<String, Vec<(String, String, TotalHeld)>> = BTreeMap::new();
    let Some(held) = schema.stores.get(store) else {
        return out;
    };
    for (name, table) in &held.tables {
        if !matches!(table.holds, Holds::Entity(_)) {
            continue;
        }
        for (column_name, column) in &table.columns {
            let Some(total) = &column.total else {
                continue;
            };
            if !held.tables.contains_key(&total.counted) {
                continue;
            }
            out.entry(total.counted.clone()).or_default().push((
                name.clone(),
                column_name.clone(),
                total.clone(),
            ));
        }
    }
    out
}

/// The function keeping the totals that count `counted`.
pub fn totals_function(counted: &str) -> String {
    crate::schema::object_name(&["jadpo", counted], "totals")
}

fn kept_of((table, column, total): &(String, String, TotalHeld)) -> jadpo_sql::totals::Kept<'_> {
    jadpo_sql::totals::Kept {
        table,
        column,
        reference: &total.reference,
        part: total.part.as_deref(),
        condition: total.condition.as_deref(),
    }
}

/// How many rows of a total's table would hold one past its bound once
/// worked out, before it is (chunk Q17): a migration is refused while any
/// would, by count, never a value.
fn total_breaks(
    schema: &Schema,
    store: &str,
    counted: &str,
    total: &jadpo_sql::totals::Kept<'_>,
    held: &TotalHeld,
) -> Option<Statement> {
    let table = table_in(schema, store, total.table)?;
    let check = table
        .checks
        .values()
        .find(|check| check.column == total.column && check.rules.is_some())?;
    let bounds = check.rules.clone().unwrap_or_default();
    // A count is never below 0, so only its `max:` can be passed; a sum's
    // `min:` can be too.
    if bounds.max.is_none() && (bounds.min.is_none() || total.part.is_none()) {
        return None;
    }
    let keeps = table::keeps(
        "total",
        &table::Allowed {
            values: &[],
            min: bounds.min.as_deref(),
            max: bounds.max.as_deref(),
            min_length: None,
            max_length: None,
            bytes: false,
        },
    );
    let field = table
        .columns
        .get(total.column)
        .and_then(|c| c.field.as_deref())
        .unwrap_or(total.column);
    Some(Statement {
        sql: format!(
            "{}{}.{field}: total `{}`, {}\n{}",
            jadpo_std::migration::BREAKS_MARKER,
            entity_of(Some(table)),
            held.written,
            check.written(),
            jadpo_sql::totals::count_breaking(counted, total, &keeps)
        ),
        does: "count stored records whose total would break its bound",
    })
}

/// The columns of each entity table of `store` in `schema` whose rows
/// hold stored files, by table, in the order the table's columns stand,
/// when the store keeps a record of which files its records hold
/// (`jadpo_files`; area 16, "Deleting and erasing"; chunk B3): what its
/// tables' triggers count. A `File` column holds one, and a structured
/// value's column every `File` inside it, however deep, with where they
/// are. A retired column is still counted, since its rows still hold
/// their files. `None` for a store that keeps none.
pub fn held_files(schema: &Schema, store: &str) -> Option<BTreeMap<String, Vec<table::Held>>> {
    let store = schema.stores.get(store)?;
    if !store.tables.contains_key(jadpo_std::system::FILES.table) {
        return None;
    }
    let mut out = BTreeMap::new();
    for (name, table) in &store.tables {
        if !matches!(table.holds, Holds::Entity(_)) {
            continue;
        }
        let columns: Vec<table::Held> = table
            .ordered()
            .into_iter()
            .filter_map(|(name, column)| files_held(name, column))
            .collect();
        if !columns.is_empty() {
            out.insert(name.clone(), columns);
        }
    }
    Some(out)
}

/// Each entity table of `store` in `schema` an engine keeps columns of
/// (area 16, "An engine instead of PostgreSQL"; chunk C4), by table: its
/// entity's born name, its `id` column and the kept columns, in the order
/// they stand. Empty for a store that notes none.
pub fn searched_tables(
    schema: &Schema,
    store: &str,
) -> BTreeMap<String, (String, String, Vec<String>)> {
    let mut out = BTreeMap::new();
    let Some(held) = schema.stores.get(store) else {
        return out;
    };
    if !held.tables.contains_key(jadpo_std::search::PENDING) {
        return out;
    }
    for (name, table) in &held.tables {
        let Holds::Entity(born) = &table.holds else {
            continue;
        };
        let kept: Vec<String> = table
            .ordered()
            .into_iter()
            .filter(|(_, column)| column.searched && !column.retired)
            .map(|(name, _)| name.clone())
            .collect();
        let Some(id) = table.primary_key.columns.first() else {
            continue;
        };
        if !kept.is_empty() {
            out.insert(name.clone(), (born.clone(), id.clone(), kept));
        }
    }
    out
}

/// What `column` holds of stored files: a `File` as its JSON, or a
/// structured value holding some, with where.
pub(crate) fn files_held(name: &str, column: &Column) -> Option<table::Held> {
    let reads = column.allows.as_ref()?.json.as_ref()?;
    let within = crate::stored_json::files_within(reads)?;
    if within.get("at").and_then(crate::json::Value::as_str) == Some("file") {
        return Some(table::Held::file(name));
    }
    Some(table::Held {
        column: name.to_string(),
        within: Some(within.to_text()),
    })
}

/// The PostgreSQL extensions `store`'s columns need in `schema`: pgvector's
/// `vector` for a vector column (area 21, chunk 5.5v1), PostGIS's
/// `postgis` for a `geography` column, which every geometry index is on
/// (area 20, chunk 5.5u4). An application with none needs none, so its
/// migrations never create one.
pub fn extensions(schema: &Schema, store: &str) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    let Some(store) = schema.stores.get(store) else {
        return out;
    };
    for table in store.tables.values() {
        for column in table.columns.values() {
            match column.sql_type.split('(').next() {
                Some("vector") => {
                    out.insert("vector");
                }
                Some("geography") => {
                    out.insert("postgis");
                }
                _ => {}
            }
        }
        // A time-series entity's hypertable (area 5, "Time-series
        // entities on TimescaleDB"; chunk TS1).
        if table.hypertable.is_some() {
            out.insert("timescaledb");
        }
        // A search inside text's trigram index (area 6, "Searching inside
        // text"; chunk 10.3).
        if table.indexes.values().any(|index| {
            index
                .method
                .as_ref()
                .is_some_and(|m| m.operator_class == jadpo_sql::condition::TRIGRAM_OPS)
        }) {
            out.insert("pg_trgm");
        }
    }
    out
}

/// One store's statements, grouped so each can depend on the ones before:
/// constraints are dropped first, tables made before columns change, and
/// references added once every table they name exists. A section that
/// fills backfills in batches fills every one of them before its last
/// steps make any column required (chunk 5.8b).
#[derive(Default)]
struct Plan {
    /// Each new unique rule's search for the stored records that break
    /// it, over columns the table had (area 5, "Unique rules").
    duplicates: Vec<Statement>,
    /// Each structured field's check of its stored values (chunk 5.9c).
    checks: Vec<Statement>,
    drop: Vec<Statement>,
    create: Vec<Statement>,
    columns: Vec<Statement>,
    /// Each computed backfill's batches.
    batches: Vec<Statement>,
    /// The columns a backfill fills that become required only in the
    /// last steps, by table in the order first filled: each with what
    /// fills the rows written meanwhile.
    required: Vec<(String, Vec<Required>)>,
    constraints: Vec<Statement>,
    references: Vec<Statement>,
    indexes: Vec<Statement>,
    /// What counts the holders of each stored file (chunk B3).
    files: Vec<Statement>,
    /// The function and triggers keeping the totals of a table this
    /// migration makes, which holds no row yet (chunk Q17).
    totals: Vec<Statement>,
    /// Those of a table there before, each made and its totals worked out
    /// with the table locked against writes, in a step of their own.
    totals_locked: Vec<Statement>,
    /// What a drop lets go of, once the triggers that would count it again
    /// are made (chunk V3).
    releases: Vec<Statement>,
    /// Each check holding a field's rules added to a table with rows:
    /// its count of the stored values it refuses, then its proof, in a
    /// step of their own (chunk Q3c).
    proofs: Vec<Statement>,
    /// Retired columns and tables going for good, last of all, so nothing
    /// is lost to a migration that stops on anything else (chunk V3).
    removals: Vec<Statement>,
    /// Each table made a TimescaleDB hypertable, or whose partitions
    /// change, once its columns are filled and before its constraints,
    /// references and indexes, which then hold on every partition (chunk
    /// TS1).
    hypertables: Vec<Statement>,
}

impl Plan {
    fn fill(&mut self, table: &str, filled: Filled) {
        self.columns.extend(filled.now);
        self.batches.extend(filled.batches);
        if let Some((column, meanwhile)) = filled.required {
            let require = filled.require;
            let mut columns = vec![(column, Some(meanwhile), require)];
            columns.extend(filled.also.into_iter().map(|c| (c, None, require)));
            match self.required.iter_mut().find(|(t, _)| t == table) {
                Some((_, held)) => held.extend(columns),
                None => self.required.push((table.to_string(), columns)),
            }
        }
    }

    /// The last steps of a section that fills backfills in batches (area
    /// 5, "Computed backfills"; chunk 5.8b), once every batch is filled.
    /// First, in one transaction, each table is locked against writes and
    /// never reads (`SHARE ROW EXCLUSIVE`), the rows servers still on the
    /// old build wrote meanwhile are filled, and a check that every row
    /// has a value is added `NOT VALID`, reading no row, so every row
    /// written from then on is held to it. Then, in a step of its own,
    /// each check is proved, reading every row under `SHARE UPDATE
    /// EXCLUSIVE`, which lets reads and writes go on. Last, each column is
    /// made required, which PostgreSQL does without reading a row since
    /// the proved check already says so, and the check goes; the step
    /// that records the migration.
    fn last_steps(&mut self) -> Vec<Statement> {
        let required = std::mem::take(&mut self.required);
        let mut fill = Vec::new();
        let mut checks = Vec::new();
        let mut proofs = Vec::new();
        let mut columns = Vec::new();
        let mut drops = Vec::new();
        for (table, filled) in &required {
            fill.push(Statement {
                sql: table::lock_against_writes(table),
                does: "lock against writes",
            });
            for (column, meanwhile, require) in filled {
                fill.extend(meanwhile.clone());
                // A converted field that may be `none` keeps the rows
                // whose value is `none` (chunk Q3b).
                if !require {
                    continue;
                }
                let name = crate::schema::object_name(&[table.as_str(), column.as_str()], "filled");
                checks.push(Statement {
                    sql: table::add_filled_check(table, &name, column),
                    does: "add check",
                });
                proofs.push(Statement {
                    sql: table::validate_constraint(table, &name),
                    does: "check every row has a value",
                });
                columns.push(Statement {
                    sql: table::set_not_null(table, column),
                    does: "require a value",
                });
                drops.push(Statement {
                    sql: table::drop_constraint(table, &name),
                    does: "drop constraint",
                });
            }
        }
        let opening = |statements: &mut Vec<Statement>, what: &str| {
            if let Some(first) = statements.first_mut() {
                first.sql = table::in_a_step(what, &first.sql);
            }
        };
        opening(
            &mut proofs,
            "check every row has a value, locking out neither reads nor writes",
        );
        opening(
            &mut columns,
            "require a value, which the proved check lets PostgreSQL do without reading a row",
        );
        fill.into_iter()
            .chain(checks)
            .chain(proofs)
            .chain(columns)
            .chain(drops)
            .collect()
    }
}

/// A column a backfill fills that becomes required in the last steps:
/// its name, what fills its rows written meanwhile (none for a later
/// column of a value held in several, filled with the first), and
/// whether it is made required at all (chunk Q3b).
type Required = (String, Option<Statement>, bool);

/// What a decision about one column runs, and where.
#[derive(Default)]
struct Filled {
    /// With the section's other column changes.
    now: Vec<Statement>,
    /// A computed backfill's batches.
    batches: Vec<Statement>,
    /// In a section that fills backfills in batches, the column made
    /// required in its last steps, and what fills the rows written
    /// meanwhile there, with the table locked against writes.
    required: Option<(String, Statement)>,
    /// Whether that column is then made required: not for a converted
    /// field that may be `none` (chunk Q3b).
    require: bool,
    /// The other columns of a value held in several, made required with
    /// it (chunk Q3b).
    also: Vec<String>,
}

/// The column of `table` holding its records' `RecordVersion`, when it
/// has one (chunk Q16).
fn version_column(table: &Table) -> Option<&str> {
    table
        .columns
        .iter()
        .find(|(_, column)| column.version && !column.retired)
        .map(|(name, _)| name.as_str())
}

#[allow(clippy::too_many_arguments)]
fn backfill(
    table: &str,
    key: &[String],
    columns: &[(&str, &str, bool)],
    broken: &[String],
    need: &Needed,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
    (batched, require): (bool, bool),
    version: Option<&str>,
) -> Filled {
    // A converted field that may be `none`, given `none`: its new column
    // starts empty, with nothing to fill (chunk Q3b).
    if !require
        && let Some(Decided::Backfill(value)) = decided(need)
        && value.starts_with("NULL")
    {
        return Filled::default();
    }
    let mut filled = filling(table, key, columns, broken, need, decided, batched);
    // A backfill or a refit changes each record it fills, so its version
    // moves on (area 6, "A change made from an old copy"; chunk Q16).
    if let Some(version) = version {
        let bump = table::version_bump(table, version);
        for statement in filled
            .now
            .iter_mut()
            .chain(filled.batches.iter_mut())
            .chain(filled.required.iter_mut().map(|(_, statement)| statement))
        {
            statement.sql = table::with_bump(&statement.sql, &bump);
        }
    }
    filled.require = require;
    // The other columns of a value held in several, each required too
    // unless it may be `NULL`, as an object's part that may be `none` is.
    filled.also = columns
        .iter()
        .skip(1)
        .filter(|(_, _, nullable)| !nullable)
        .map(|(column, ..)| column.to_string())
        .collect();
    if !require {
        filled
            .now
            .retain(|statement| statement.does != "require a value");
    }
    filled
}

#[allow(clippy::too_many_arguments)]
fn filling(
    table: &str,
    key: &[String],
    columns: &[(&str, &str, bool)],
    broken: &[String],
    need: &Needed,
    decided: &dyn Fn(&Needed) -> Option<Decided>,
    batched: bool,
) -> Filled {
    let (column, sql_type) = columns.first().map_or(("", ""), |(c, t, _)| (*c, *t));
    let written: Vec<(&str, &str)> = columns.iter().map(|(c, t, _)| (*c, *t)).collect();
    match (need.kind, decided(need)) {
        // The same steps, each batch read, worked out in Jadpo and written
        // back by `jadpo migrate apply`, and the rows written meanwhile
        // too (chunk 5.6b2).
        (NeededKind::Backfill, Some(Decided::InJadpo { reads, code, held })) if key.len() == 1 => {
            Filled {
                batches: vec![Statement {
                    sql: table::backfill_in_jadpo(
                        &need.key(),
                        table,
                        &key[0],
                        &written,
                        &reads,
                        &code,
                        &held,
                    ),
                    does: "fill existing rows in batches in Jadpo",
                }],
                required: Some((
                    column.to_string(),
                    Statement {
                        sql: table::fill_in_jadpo(&need.key(), table, &key[0], &written, &reads),
                        does: "fill rows written meanwhile in Jadpo",
                    },
                )),
                ..Filled::default()
            }
        }
        // Filled in batches, each its own transaction, then the rows
        // written meanwhile filled with the table locked against writes,
        // and the column made required, in the migration's last steps
        // (chunks 5.6b and 5.8b). An entity's key is its one `id`.
        (NeededKind::Backfill, Some(Decided::Computed(value))) if key.len() == 1 => Filled {
            batches: vec![Statement {
                sql: table::backfill_in_batches(&need.key(), table, &key[0], column, &value),
                does: "fill existing rows in batches",
            }],
            required: Some((
                column.to_string(),
                Statement {
                    sql: table::fill(table, column, &value, &[table::is_null(column)]),
                    does: "fill rows written meanwhile",
                },
            )),
            ..Filled::default()
        },
        (NeededKind::Backfill, Some(Decided::Backfill(value))) => {
            let mut empty = vec![table::is_null(column)];
            empty.extend(broken.iter().cloned());
            let now = Statement {
                sql: table::fill(table, column, &value, &empty),
                does: "fill existing rows",
            };
            // Beside backfills filled in batches, it too is required only
            // once they are filled, its rows written meanwhile filled
            // again in the last step (chunk 5.8b).
            if batched {
                return Filled {
                    now: vec![now],
                    required: Some((
                        column.to_string(),
                        Statement {
                            sql: table::fill(table, column, &value, &empty),
                            does: "fill rows written meanwhile",
                        },
                    )),
                    ..Filled::default()
                };
            }
            Filled {
                now: vec![
                    now,
                    Statement {
                        sql: table::set_not_null(table, column),
                        does: "require a value",
                    },
                ],
                ..Filled::default()
            }
        }
        // A refit worked out in Jadpo, or one only Jadpo can find the
        // values of (a new `pattern:`): every stored value read in
        // batches, checked with the field's rules now, and those they
        // refuse given the backfill's value (chunk Q3).
        (NeededKind::Refit, Some(Decided::InJadpo { reads, code, .. })) if key.len() == 1 => {
            Filled {
                batches: vec![Statement {
                    sql: table::refit_in_jadpo(
                        &need.key(),
                        table,
                        &key[0],
                        column,
                        sql_type,
                        &reads,
                        &code,
                    ),
                    does: "replace values no longer allowed in batches in Jadpo",
                }],
                ..Filled::default()
            }
        }
        // A computed refit with a SQL form, in batches by `UPDATE` of the
        // rows breaking what the field allows now (chunk Q3).
        (NeededKind::Refit, Some(Decided::Computed(value)))
            if key.len() == 1 && !need.in_jadpo && !broken.is_empty() =>
        {
            Filled {
                batches: vec![Statement {
                    sql: table::refit_in_batches(
                        &need.key(),
                        table,
                        &key[0],
                        column,
                        &value,
                        broken,
                    ),
                    does: "replace values no longer allowed in batches",
                }],
                ..Filled::default()
            }
        }
        (NeededKind::Refit, Some(Decided::Backfill(value))) if !need.in_jadpo => Filled {
            now: vec![Statement {
                sql: table::fill(table, column, &value, broken),
                does: "replace values no longer allowed",
            }],
            ..Filled::default()
        },
        // An entity that stops keeping erased people's records would show
        // those it holds again as ordinary ones (area 15, "The person's own
        // record"), so the column retires only with none left: adding the
        // constraint fails if a record holds a value.
        (NeededKind::Retire, Some(Decided::Retired)) if column == jadpo_std::ERASED_AT => {
            let check = crate::schema::object_name(&[table, "holds_no_erased_person"], "check");
            Filled {
                now: vec![
                    Statement {
                        sql: table::add_condition(
                            table,
                            &check,
                            &jadpo_sql::statement::not_erased(),
                        ),
                        does: "check no one erased is kept",
                    },
                    Statement {
                        sql: table::drop_constraint(table, &check),
                        does: "check no one erased is kept",
                    },
                    Statement {
                        sql: table::drop_not_null(table, column),
                        does: "retire column",
                    },
                ],
                ..Filled::default()
            }
        }
        (NeededKind::Retire, Some(Decided::Retired)) => Filled {
            now: vec![Statement {
                sql: table::drop_not_null(table, column),
                does: "retire column",
            }],
            ..Filled::default()
        },
        _ => Filled {
            now: vec![waiting(need)],
            ..Filled::default()
        },
    }
}

/// What stands in a migration's SQL for a decision still to make.
fn waiting(need: &Needed) -> Statement {
    Statement {
        sql: table::comment(&format!(
            "waiting for the decision about {} in changes.jadpo",
            need.key()
        )),
        does: "decision to make",
    }
}

/// Whether a column type changes to one that holds every value it held.
pub fn widens(from: &str, to: &str) -> bool {
    let rank = |t: &str| match t {
        "smallint" => Some(0),
        "integer" => Some(1),
        "bigint" => Some(2),
        _ => None,
    };
    if let (Some(a), Some(b)) = (rank(from), rank(to)) {
        return a < b;
    }
    let numeric = |t: &str| -> Option<(u32, u32)> {
        let inner = t.strip_prefix("numeric(")?.strip_suffix(')')?;
        let (p, s) = inner.split_once(", ")?;
        Some((p.parse().ok()?, s.parse().ok()?))
    };
    match (numeric(from), numeric(to)) {
        (Some((p1, s1)), Some((p2, s2))) => s1 == s2 && p2 >= p1,
        (Some(_), None) => to == "numeric",
        _ => false,
    }
}

/// A unique key's columns as an index holds them: a value kept as JSON
/// by its digest (chunk Q2).
fn key_columns(unique: &Unique) -> Vec<table::IndexColumn<'_>> {
    unique
        .columns
        .iter()
        .map(|column| table::IndexColumn {
            name: column,
            collate: false,
            digest: unique.digest.contains(column),
        })
        .collect()
}

fn add_unique(table: &str, name: &str, def: &Table) -> Statement {
    let unique = def.unique.get(name);
    let columns = unique.map(|u| u.columns.as_slice()).unwrap_or_default();
    // One holding a value kept as JSON holds its digest, and one over a
    // field that may be `none` only the rows holding a value, which only
    // an index can (chunk Q2).
    let sql = match unique {
        Some(unique) if unique.is_index() => table::create_unique_index(
            table,
            name,
            &key_columns(unique),
            unique.nulls_not_distinct,
            unique.predicate.as_deref(),
        ),
        Some(unique) => table::add_unique(table, name, columns, unique.nulls_not_distinct),
        None => table::add_unique(table, name, columns, false),
    };
    Statement {
        sql,
        does: "add unique rule",
    }
}

/// Before a unique rule is made over a table that may hold rows, the
/// query finding the records that would break it, after a marker the
/// runtime reads: `jadpo migrate apply` refuses the migration, naming
/// them, while it finds any (area 5, "Unique rules").
fn unique_duplicates(table: &str, name: &str, def: &Table) -> Option<Statement> {
    let unique = def.unique.get(name)?;
    // A key counting `NULL`s as different holds no row with one as equal
    // to another, so several records holding `none` share no value under
    // it (chunk 10.9e).
    let distinct = (!unique.nulls_not_distinct)
        .then(|| {
            unique
                .columns
                .iter()
                .filter(|column| def.columns.get(*column).is_some_and(|c| c.nullable))
                .map(|column| format!("{} IS NOT NULL", jadpo_sql::ident(column)))
                .collect::<Vec<_>>()
                .join(" AND ")
        })
        .filter(|condition| !condition.is_empty());
    let predicate = unique.predicate.clone().or(distinct);
    let query = table::duplicates(table, &key_columns(unique), predicate.as_deref());
    Some(Statement {
        sql: format!(
            "{}{}: refused while stored records share a value\n{query}",
            jadpo_std::migration::DUPLICATES_MARKER,
            unique.rule
        ),
        does: "find records the unique rule refuses",
    })
}

/// The condition `check`, which holds a field's rules, puts on its
/// column of `def` (chunk Q3c).
fn rules_condition(check: &Check, def: &Table) -> String {
    let bounds = check.rules.clone().unwrap_or_default();
    table::keeps(
        &check.column,
        &table::Allowed {
            values: &check.values,
            min: bounds.min.as_deref(),
            max: bounds.max.as_deref(),
            min_length: bounds.min_length,
            max_length: bounds.max_length,
            bytes: def
                .columns
                .get(&check.column)
                .is_some_and(|c| c.sql_type == "bytea"),
        },
    )
}

fn add_check(table: &str, name: &str, def: &Table) -> Statement {
    let sql = match def.checks.get(name) {
        Some(Check {
            rule: Some(rule), ..
        }) => table::add_condition(table, name, &rule.condition()),
        Some(check) if check.rules.is_some() => {
            table::add_condition(table, name, &rules_condition(check, def))
        }
        Some(check) if check.geography => {
            table::add_geography_check(table, name, &check.column, &check.values)
        }
        Some(check) => table::add_check(table, name, &check.column, &check.values),
        None => table::add_check(table, name, "", &[]),
    };
    Statement {
        sql,
        does: "add check",
    }
}

fn add_foreign_key(table: &str, name: &str, def: &Table) -> Statement {
    let sql = match def.foreign_keys.get(name) {
        Some(key) => {
            table::add_foreign_key(table, name, &key.columns, &key.table, key.on_delete.sql())
        }
        None => table::add_foreign_key(table, name, &[], "", "RESTRICT"),
    };
    Statement {
        sql,
        does: "add reference",
    }
}

fn create_index(table: &str, name: &str, def: &Table) -> Statement {
    let index = def.indexes.get(name);
    // An index of an operation's result (chunk 6.3b).
    if let Some(found) = index
        && let Some(expression) = &found.expression
    {
        return Statement {
            sql: table::create_expression_index(
                table,
                name,
                expression,
                found.predicate.as_deref(),
                found
                    .method
                    .as_ref()
                    .map(|m| (m.name.as_str(), m.operator_class.as_str())),
            ),
            does: "create index",
        };
    }
    let columns: Vec<table::IndexColumn<'_>> = index
        .map(|i| {
            i.columns
                .iter()
                .map(|column| table::IndexColumn {
                    name: column,
                    collate: i.collate.contains(column),
                    digest: i.digest.contains(column),
                })
                .collect()
        })
        .unwrap_or_default();
    let predicate = index.and_then(|i| i.predicate.as_deref());
    let method = index
        .and_then(|i| i.method.as_ref())
        .map(|m| table::IndexMethod {
            name: &m.name,
            operator_class: &m.operator_class,
            cast: m.cast.as_deref(),
            with: &m.with,
        });
    Statement {
        sql: table::create_index(table, name, &columns, predicate, method),
        does: "create index",
    }
}

fn create_table(name: &str, def: &Table) -> String {
    let types: Vec<(&String, bool, String)> = def
        .ordered()
        .into_iter()
        .map(|(column, def)| {
            (
                column,
                def.nullable,
                match &def.default {
                    // A total starts at 0 (chunk Q17).
                    Some(default) => format!(
                        "{} DEFAULT {default}",
                        table::generated_type(&def.sql_type, def.generated.as_deref())
                    ),
                    None => table::generated_type(&def.sql_type, def.generated.as_deref()),
                },
            )
        })
        .collect();
    let columns: Vec<table::ColumnDef<'_>> = types
        .iter()
        .map(|(column, nullable, sql_type)| table::ColumnDef {
            name: column,
            sql_type: sql_type.as_str(),
            nullable: *nullable,
        })
        .collect();
    table::create_table(
        name,
        &columns,
        &def.primary_key.name,
        &def.primary_key.columns,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Index, Key, Store};

    fn schema(columns: &[(&str, &str, bool, bool)]) -> Schema {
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
        for (position, (name, ty, nullable, retired)) in (0u32..).zip(columns) {
            table.columns.insert(
                name.to_string(),
                Column {
                    position,
                    field: Some(name.to_string()),
                    sql_type: ty.to_string(),
                    nullable: *nullable,
                    retired: *retired,
                    sealed: false,
                    version: false,
                    searched: false,
                    allows: None,
                    comment: None,
                    generated: None,
                    total: None,
                    default: None,
                },
            );
        }
        let mut store = Store {
            driver: "postgres".into(),
            tables: BTreeMap::new(),
        };
        store.tables.insert("todo".into(), table);
        let mut out = Schema::default();
        out.stores.insert("main".into(), store);
        out
    }

    #[test]
    fn a_new_table_is_created_with_its_key() {
        let after = schema(&[
            ("id", "uuid", false, false),
            ("due_at", "timestamptz(3)", true, false),
        ]);
        let sql = migration_sql(&Schema::default(), &after, &|_| None).expect("sql");
        assert_eq!(
            sql.to_document("x"),
            "-- x: written by `jadpo migrate new` from the snapshots; never edit it by hand.\n\n-- store: main\nCREATE TABLE \"todo\" (\n    \"id\" uuid NOT NULL,\n    \"due_at\" timestamptz(3),\n    CONSTRAINT \"todo_pkey\" PRIMARY KEY (\"id\")\n);\n"
        );
        assert_eq!(sections(&sql.to_document("x"))[0].store, "main");
    }

    #[test]
    fn a_required_field_waits_for_its_backfill() {
        let before = schema(&[("id", "uuid", false, false)]);
        let after = schema(&[
            ("id", "uuid", false, false),
            ("rank", "integer", false, false),
        ]);
        let needed = decisions_needed(&before, &after);
        assert_eq!(needed.len(), 1);
        assert_eq!(needed[0].key(), "Todo.rank");
        let waiting = migration_sql(&before, &after, &|_| None).expect("sql");
        assert!(waiting.summary().contains(&"decision to make"));
        let done =
            migration_sql(&before, &after, &|_| Some(Decided::Backfill("3".into()))).expect("sql");
        let text = done.to_document("x");
        assert!(text.contains("UPDATE \"todo\" SET \"rank\" = 3 WHERE \"rank\" IS NULL;"));
        assert!(text.contains("SET NOT NULL;"));
    }

    #[test]
    fn a_converted_field_fills_its_new_column_and_retires_the_old_with_nothing_to_decide() {
        // Chunk Q3b: `rank` was `bigint` and is now text, in `rank__2`.
        let before = schema(&[
            ("id", "uuid", false, false),
            ("rank", "bigint", false, false),
            ("note", "bigint", true, false),
        ]);
        let mut source = schema(&[
            ("id", "uuid", false, false),
            ("rank__2", "text", false, false),
            ("note__2", "text", true, false),
        ]);
        for (column, field) in [("rank__2", "rank"), ("note__2", "note")] {
            source
                .stores
                .get_mut("main")
                .unwrap()
                .tables
                .get_mut("todo")
                .unwrap()
                .columns
                .get_mut(column)
                .unwrap()
                .field = Some(field.into());
        }
        let after = next_snapshot(&before, &source);
        let needed = decisions_needed(&before, &after);
        assert_eq!(
            needed
                .iter()
                .map(|n| (n.key(), n.kind, n.converts))
                .collect::<Vec<_>>(),
            [
                ("Todo.note".to_string(), NeededKind::Backfill, true),
                ("Todo.rank".to_string(), NeededKind::Backfill, true),
            ]
        );
        let sql = migration_sql(&before, &after, &|need| {
            Some(match need.field.as_str() {
                "rank" => Decided::Computed("(\"todo\".\"rank\")::text".into()),
                _ => Decided::Backfill("NULL::text".into()),
            })
        })
        .expect("sql")
        .to_document("x");
        assert!(
            sql.contains("ALTER TABLE \"todo\" ALTER COLUMN \"rank\" DROP NOT NULL;"),
            "{sql}"
        );
        assert!(!sql.contains("TYPE text"), "{sql}");
        assert!(
            sql.contains("ALTER TABLE \"todo\" ALTER COLUMN \"rank__2\" SET NOT NULL;"),
            "{sql}"
        );
        assert!(!sql.contains("\"note__2\" SET NOT NULL"), "{sql}");
    }

    #[test]
    fn a_computed_backfill_is_filled_in_batches_then_required() {
        let before = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
        ]);
        let after = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
            ("rank", "bigint", false, false),
        ]);
        let value = "(CASE WHEN \"todo\".\"flag\" THEN 1 ELSE 2 END)";
        let sql = migration_sql(&before, &after, &|_| Some(Decided::Computed(value.into())))
            .expect("sql");
        let document = sql.to_document("x");
        let section = &sections(&document)[0];
        let steps = jadpo_std::Migration {
            name: "x".into(),
            digest: section_digest(&section.sql),
            sql: section.sql.clone(),
        }
        .steps();
        assert_eq!(steps.len(), 5, "{document}");
        assert_eq!(
            steps[0],
            jadpo_std::Step::Once("ALTER TABLE \"todo\" ADD COLUMN \"rank\" bigint;".into())
        );
        let jadpo_std::Step::Batches(batches) = &steps[1] else {
            panic!("{document}");
        };
        assert_eq!(batches.field, "Todo.rank");
        assert_eq!(batches.how, "by UPDATE");
        assert_eq!(
            batches.count,
            "SELECT count(*) FROM \"todo\" WHERE \"rank\" IS NULL"
        );
        assert!(
            batches
                .batch
                .contains(&format!("SET \"rank\" = {value} FROM \"batch\""))
                && batches
                    .batch
                    .contains("WHERE \"id\" > $1 ORDER BY \"id\" LIMIT 1000"),
            "{}",
            batches.batch
        );
        // The last steps (chunk 5.8b): the rows written meanwhile filled
        // with writes locked out and a check added that reads no row; the
        // check proved, locking out neither reads nor writes; the column
        // required, which the proved check lets PostgreSQL do without
        // reading a row, and the check dropped.
        assert_eq!(
            steps[2],
            jadpo_std::Step::Once(format!(
                "LOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;\nUPDATE \"todo\" SET \"rank\" = {value} WHERE \"rank\" IS NULL;\nALTER TABLE \"todo\" ADD CONSTRAINT \"todo_rank_filled\" CHECK (\"rank\" IS NOT NULL) NOT VALID;"
            ))
        );
        assert_eq!(
            steps[3],
            jadpo_std::Step::Once(
                "ALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_rank_filled\";".into()
            )
        );
        assert_eq!(
            steps[4],
            jadpo_std::Step::Once(
                "ALTER TABLE \"todo\" ALTER COLUMN \"rank\" SET NOT NULL;\nALTER TABLE \"todo\" DROP CONSTRAINT \"todo_rank_filled\";".into()
            )
        );
    }

    #[test]
    fn a_literal_backfill_beside_one_in_batches_is_required_in_the_last_steps_too() {
        let before = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
        ]);
        let after = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
            ("rank", "bigint", false, false),
            ("size", "bigint", false, false),
        ]);
        let decided = |need: &Needed| {
            Some(if need.column == "rank" {
                Decided::Computed("(\"todo\".\"flag\")::bigint".into())
            } else {
                Decided::Backfill("3".into())
            })
        };
        let document = migration_sql(&before, &after, &decided)
            .expect("sql")
            .to_document("x");
        let filled = document
            .find("UPDATE \"todo\" SET \"size\" = 3 WHERE \"size\" IS NULL;\n-- backfill")
            .expect(&document);
        let lock = document.find("LOCK TABLE").expect(&document);
        assert!(filled < lock, "{document}");
        assert!(
            document[lock..].contains("UPDATE \"todo\" SET \"size\" = 3 WHERE \"size\" IS NULL;"),
            "{document}"
        );
        assert!(
            document
                .find("ALTER COLUMN \"size\" SET NOT NULL")
                .expect(&document)
                > lock,
            "{document}"
        );
        // Alone, it is filled and required in one transaction, as since
        // chunk 3.1.
        let alone = migration_sql(&before, &after, &|_| Some(Decided::Backfill("3".into())))
            .expect("sql")
            .to_document("x");
        assert!(!alone.contains("LOCK TABLE"), "{alone}");
        assert!(
            alone.contains("UPDATE \"todo\" SET \"size\" = 3 WHERE \"size\" IS NULL;\nALTER TABLE \"todo\" ALTER COLUMN \"size\" SET NOT NULL;"),
            "{alone}"
        );
    }

    #[test]
    fn a_backfill_in_jadpo_reads_and_writes_each_batch_and_its_last_step() {
        let before = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
        ]);
        let after = schema(&[
            ("id", "uuid", false, false),
            ("flag", "boolean", false, false),
            ("rank", "bigint", false, false),
        ]);
        let sql = migration_sql(&before, &after, &|_| {
            Some(Decided::InJadpo {
                reads: vec!["flag".into()],
                code: "0123456789abcdef".into(),
                held: Vec::new(),
            })
        })
        .expect("sql");
        assert!(
            sql.summary()
                .contains(&"fill existing rows in batches in Jadpo")
        );
        let document = sql.to_document("x");
        let section = &sections(&document)[0];
        let steps = jadpo_std::Migration {
            name: "x".into(),
            digest: section_digest(&section.sql),
            sql: section.sql.clone(),
        }
        .steps();
        assert_eq!(steps.len(), 5, "{document}");
        let jadpo_std::Step::Batches(batches) = &steps[1] else {
            panic!("{document}");
        };
        assert_eq!(batches.how, jadpo_std::IN_JADPO);
        assert_eq!(
            batches.batch,
            "SELECT \"id\", \"flag\" FROM \"todo\" WHERE \"id\" > $1 AND \"rank\" IS NULL ORDER BY \"id\" LIMIT 1000 FOR NO KEY UPDATE"
        );
        let write = "UPDATE \"todo\" SET \"rank\" = \"jadpo_value\".\"value\" FROM unnest($1::uuid[], $2::bigint[]) AS \"jadpo_value\"(\"key\", \"value\") WHERE \"todo\".\"id\" = \"jadpo_value\".\"key\" AND \"todo\".\"rank\" IS NULL";
        assert_eq!(batches.write.as_deref(), Some(write));
        assert!(
            document.contains("its code's digest 0123456789abcdef\n"),
            "{document}"
        );
        assert_eq!(
            steps[2],
            jadpo_std::Step::Mixed(vec![
                jadpo_std::migration::Part::Sql("LOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;".into()),
                jadpo_std::migration::Part::Fill(jadpo_std::migration::Fill {
                    field: "Todo.rank".into(),
                    work: jadpo_std::Work::Fill,
                    read: "SELECT \"id\", \"flag\" FROM \"todo\" WHERE \"rank\" IS NULL ORDER BY \"id\"".into(),
                    write: write.into(),
                }),
                jadpo_std::migration::Part::Sql(
                    "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_rank_filled\" CHECK (\"rank\" IS NOT NULL) NOT VALID;".into()
                ),
            ])
        );
        assert_eq!(
            steps[4],
            jadpo_std::Step::Once(
                "ALTER TABLE \"todo\" ALTER COLUMN \"rank\" SET NOT NULL;\nALTER TABLE \"todo\" DROP CONSTRAINT \"todo_rank_filled\";".into()
            )
        );
    }

    #[test]
    fn a_removed_field_is_retired_and_narrowing_is_refused() {
        let before = schema(&[("id", "uuid", false, false), ("old", "text", false, false)]);
        let source = schema(&[("id", "uuid", false, false)]);
        let next = next_snapshot(&before, &source);
        let old = &next.stores["main"].tables["todo"].columns["old"];
        assert!(old.retired && old.nullable);
        assert_eq!(decisions_needed(&before, &next)[0].kind, NeededKind::Retire);
        let narrower = schema(&[
            ("id", "uuid", false, false),
            ("old", "smallint", false, false),
        ]);
        let wider = schema(&[
            ("id", "uuid", false, false),
            ("old", "integer", false, false),
        ]);
        assert!(migration_sql(&wider, &narrower, &|_| None).is_err());
        assert!(migration_sql(&narrower, &wider, &|_| None).is_ok());
        let mut indexed = wider.clone();
        if let Some(table) = indexed
            .stores
            .get_mut("main")
            .and_then(|s| s.tables.get_mut("todo"))
        {
            table.indexes.insert(
                "todo_old_idx".into(),
                Index {
                    expression: None,
                    columns: vec!["old".into()],
                    reason: "index Todo.by_old".into(),
                    predicate: None,
                    collate: Vec::new(),
                    digest: Vec::new(),
                    method: None,
                },
            );
        }
        let sql = migration_sql(&wider, &indexed, &|_| None).expect("sql");
        assert_eq!(sql.summary(), vec!["create index"]);
    }

    /// `Todo` with a `File` column, `scan`, and, when `ledger`, the store's
    /// record of held files (chunk B3).
    fn filed(ledger: bool) -> Schema {
        use crate::stored_json::{Reads, Scalar, Shape};
        let mut out = schema(&[("id", "uuid", false, false), ("scan", "jsonb", true, false)]);
        let store = out.stores.get_mut("main").expect("main");
        if let Some(scan) = store
            .tables
            .get_mut("todo")
            .and_then(|table| table.columns.get_mut("scan"))
        {
            scan.allows = Some(Allows {
                json: Some(Reads {
                    shape: Shape::Value(Scalar {
                        ty: "File".into(),
                        ..Scalar::default()
                    }),
                    ..Reads::default()
                }),
                ..Allows::default()
            });
        }
        if ledger {
            store.tables.insert(
                "jadpo_files".into(),
                Table {
                    holds: Holds::System("files".into()),
                    hypertable: None,
                    retired: false,
                    columns: BTreeMap::new(),
                    primary_key: Key {
                        name: "jadpo_files_pkey".into(),
                        columns: vec!["store".into(), "key".into()],
                    },
                    unique: BTreeMap::new(),
                    foreign_keys: BTreeMap::new(),
                    indexes: BTreeMap::new(),
                    checks: BTreeMap::new(),
                },
            );
        }
        out
    }

    /// An entity gone keeps its table, retired, with nothing to run but
    /// dropping what it refers to, and no later snapshot changes it; a
    /// system table nothing asks for stays as it is, with no migration.
    #[test]
    fn what_the_source_stops_asking_for_stays() {
        let mut latest = schema(&[("id", "uuid", false, false)]);
        let store = latest.stores.get_mut("main").expect("main");
        let todo = store.tables.get_mut("todo").expect("todo");
        todo.foreign_keys.insert(
            "todo_owner_id_fkey".into(),
            crate::schema::ForeignKey {
                columns: vec!["owner_id".into()],
                table: "owner".into(),
                on_delete: crate::schema::OnDelete::Restrict,
            },
        );
        let mut audit = todo.clone();
        audit.holds = Holds::System("audit".into());
        audit.foreign_keys.clear();
        store.tables.insert("jadpo_audit".into(), audit);
        let next = next_snapshot(&latest, &Schema::default());
        let kept = &next.stores["main"].tables;
        assert!(kept["todo"].retired && kept["todo"].foreign_keys.is_empty());
        assert!(!kept["jadpo_audit"].retired);
        assert_eq!(
            next_snapshot(&next, &Schema::default()),
            next,
            "nothing more to migrate"
        );
        // The snapshot round-trips, and says so only of a retired table.
        assert_eq!(Schema::read(&next.to_document()).expect("read"), next);
        let needed = decisions_needed(&latest, &next);
        assert_eq!(needed.len(), 1);
        assert_eq!(
            (needed[0].kind, needed[0].key().as_str()),
            (NeededKind::RetireEntity, "Todo")
        );
        let waiting = migration_sql(&latest, &next, &|_| None).expect("sql");
        assert!(waiting.summary().contains(&"decision to make"));
        let retiring = migration_sql(&latest, &next, &|_| Some(Decided::Retired)).expect("sql");
        assert_eq!(retiring.summary(), vec!["drop constraint"]);
        let removed = removals(&latest, &next);
        assert_eq!(removed.len(), 1);
        assert_eq!(
            (removed[0].change(), removed[0].subject().as_str()),
            ("DataChange.entity_removed", "Todo")
        );
        assert!(removed[0].history, "the store keeps an audit trail");
    }

    /// Only what is retired can be dropped, and a retired table or column
    /// asked for again is refused.
    #[test]
    fn only_what_is_retired_is_dropped() {
        let mut latest = schema(&[("id", "uuid", false, false), ("old", "boolean", true, true)]);
        assert_eq!(
            without_retired(&latest, &Schema::default(), "Todo.id"),
            Err(Undroppable::NotRetired("Todo.id".into()))
        );
        assert_eq!(
            without_retired(&latest, &Schema::default(), "Todo"),
            Err(Undroppable::NotRetired("Todo".into()))
        );
        assert_eq!(
            without_retired(&latest, &Schema::default(), "Nope"),
            Err(Undroppable::Unknown("Nope".into()))
        );
        assert_eq!(
            retired(&latest),
            vec![("Todo.old".to_string(), false)],
            "what `--drop` can name"
        );
        let after = without_retired(&latest, &Schema::default(), "Todo.old").expect("dropped");
        assert_eq!(
            decisions_needed(&latest, &after)[0].kind,
            NeededKind::DropField
        );
        let sql = migration_sql(&latest, &after, &|_| Some(Decided::Dropped)).expect("sql");
        assert_eq!(sql.summary(), vec!["drop column"]);
        assert!(unexplained_removals(&sql.to_document("x"), &latest, &after).is_empty());
        // Not so from a snapshot that never retired it.
        let live = schema(&[
            ("id", "uuid", false, false),
            ("old", "boolean", true, false),
        ]);
        assert!(migration_sql(&live, &after, &|_| Some(Decided::Dropped)).is_err());
        // A table.
        let table = latest
            .stores
            .get_mut("main")
            .and_then(|store| store.tables.get_mut("todo"))
            .expect("todo");
        table.retired = true;
        let gone = without_retired(&latest, &Schema::default(), "Todo").expect("dropped");
        assert_eq!(
            decisions_needed(&latest, &gone)[0].kind,
            NeededKind::DropEntity
        );
        let sql = migration_sql(&latest, &gone, &|_| Some(Decided::Dropped)).expect("sql");
        assert_eq!(sql.stores["main"][0].sql, "DROP TABLE \"todo\"");
        assert!(unexplained_removals(&sql.to_document("x"), &latest, &gone).is_empty());
        let removed = removals(&latest, &gone);
        assert_eq!(
            (removed[0].change(), removed[0].columns.len()),
            ("DataChange.table_dropped", 2)
        );
        // A retired table an entity asks for again.
        let back = schema(&[("id", "uuid", false, false)]);
        let refused = migration_sql(&latest, &next_snapshot(&latest, &back), &|_| None);
        assert!(
            refused.is_err_and(|refusals| refusals[0].change.contains("comes back")),
            "a retired table doesn't come back"
        );
    }

    /// A drop lets go of its rows' files before its column or table goes,
    /// with the trigger that would count them made again first, and comes
    /// last, so nothing is lost to a migration that stops elsewhere.
    #[test]
    fn a_drop_lets_go_of_what_its_rows_hold() {
        let mut before = filed(true);
        let table = before
            .stores
            .get_mut("main")
            .and_then(|store| store.tables.get_mut("todo"))
            .expect("todo");
        let copy = Column {
            position: 2,
            field: Some("copy".into()),
            ..table.columns["scan"].clone()
        };
        table.columns.insert("copy".into(), copy);
        table.columns.get_mut("scan").expect("scan").retired = true;
        let after = without_retired(&before, &Schema::default(), "Todo.scan").expect("dropped");
        let sql = migration_sql(&before, &after, &|_| Some(Decided::Dropped)).expect("sql");
        let does: Vec<&str> = sql.stores["main"].iter().map(|s| s.does).collect();
        assert_eq!(
            does,
            [
                "drop the trigger that counts a file's holders",
                "count a file's holders",
                "let go of the files its rows hold",
                "drop column",
            ]
        );
        assert!(sql.stores["main"][1].sql.contains("UPDATE OF \"copy\""));
        assert!(
            sql.stores["main"][2]
                .sql
                .contains("SELECT \"scan\" AS \"held\"")
        );
        // A table: its rows kept from changing, as no trigger is touched.
        let mut retired_table = before.clone();
        let table = retired_table
            .stores
            .get_mut("main")
            .and_then(|store| store.tables.get_mut("todo"))
            .expect("todo");
        table.retired = true;
        let gone = without_retired(&retired_table, &Schema::default(), "Todo").expect("dropped");
        let sql = migration_sql(&retired_table, &gone, &|_| Some(Decided::Dropped)).expect("sql");
        let does: Vec<&str> = sql.stores["main"].iter().map(|s| s.does).collect();
        assert_eq!(
            does,
            [
                "lock against writes",
                "let go of the files its rows hold",
                "drop table"
            ]
        );
    }

    /// A statement no snapshot explains is a hand's.
    #[test]
    fn a_drop_the_snapshots_dont_show_is_found() {
        let before = schema(&[("id", "uuid", false, false), ("old", "boolean", true, true)]);
        let found = |sql: &str| {
            unexplained_removals(
                &format!("-- x\n\n-- store: main\n{sql}\n"),
                &before,
                &before,
            )
        };
        assert_eq!(found("DROP TABLE \"todo\";").len(), 1);
        assert_eq!(found("drop table todo;").len(), 1);
        assert_eq!(found("ALTER TABLE \"todo\" DROP COLUMN \"old\";").len(), 1);
        assert_eq!(found("TRUNCATE \"todo\";").len(), 1);
        assert_eq!(found("DELETE FROM \"todo\";").len(), 1);
        assert_eq!(found("DROP SCHEMA public CASCADE;").len(), 1);
        assert!(found("DROP INDEX \"todo_idx\";").is_empty());
        assert!(found("UPDATE \"todo\" SET \"old\" = 'DROP TABLE x';").is_empty());
    }

    /// A store that starts keeping its record of held files makes the
    /// function counting a file's holders, a trigger on each table with a
    /// `File` column, and counts the files its rows hold already; a store
    /// keeping one already makes nothing again, and one keeping none has
    /// no trigger.
    #[test]
    fn a_stores_record_of_held_files_counts_each_files_holders() {
        assert_eq!(held_files(&filed(false), "main"), None);
        assert_eq!(
            held_files(&filed(true), "main"),
            Some(BTreeMap::from([(
                "todo".to_string(),
                vec![table::Held::file("scan")]
            )]))
        );
        let sql = migration_sql(&filed(false), &filed(true), &|_| None).expect("sql");
        let statements = &sql.stores["main"];
        let files: Vec<&str> = statements
            .iter()
            .filter(|statement| {
                statement.sql.contains("jadpo_files_held") || statement.sql.contains("count(*)")
            })
            .map(|statement| statement.does)
            .collect();
        assert_eq!(
            files,
            [
                "create the function that counts a file's holders",
                "count a file's holders",
                "count the files stored rows hold",
            ]
        );
        assert!(statements.iter().any(|statement| statement.sql
            == "CREATE TRIGGER \"jadpo_files\" AFTER INSERT OR UPDATE OF \"scan\" OR DELETE ON \"todo\" FOR EACH ROW EXECUTE FUNCTION \"jadpo_files_held\"('scan')"));
        // A new table's rows hold nothing yet, so none are counted.
        let made = migration_sql(&Schema::default(), &filed(true), &|_| None).expect("sql");
        assert!(
            !made.stores["main"]
                .iter()
                .any(|statement| statement.sql.contains("count(*)"))
        );
        let again = migration_sql(&filed(true), &filed(true), &|_| None).expect("sql");
        assert!(again.stores.is_empty(), "{:?}", again.stores);
    }

    /// `Todo` with its searchable words generated from `expression`, and
    /// their GIN index (area 16, chunk B12); none when `None`.
    fn searched(expression: Option<&str>) -> Schema {
        let mut out = schema(&[
            ("id", "uuid", false, false),
            ("title", "text", false, false),
        ]);
        if let (Some(expression), Some(table)) = (
            expression,
            out.stores
                .get_mut("main")
                .and_then(|s| s.tables.get_mut("todo")),
        ) {
            table.columns.insert(
                "jadpo_search".into(),
                Column {
                    position: 2,
                    field: None,
                    sql_type: "tsvector".into(),
                    nullable: true,
                    retired: false,
                    sealed: false,
                    version: false,
                    searched: false,
                    allows: None,
                    comment: None,
                    generated: Some(expression.into()),
                    total: None,
                    default: None,
                },
            );
            table.indexes.insert(
                "todo_jadpo_search_idx".into(),
                Index {
                    expression: None,
                    columns: vec!["jadpo_search".into()],
                    reason: "search Todo".into(),
                    predicate: None,
                    collate: Vec::new(),
                    digest: Vec::new(),
                    method: Some(crate::schema::IndexMethod {
                        name: "gin".into(),
                        operator_class: String::new(),
                        cast: None,
                        with: Vec::new(),
                    }),
                },
            );
        }
        out
    }

    #[test]
    fn a_search_is_added_made_again_and_dropped_with_no_decision() {
        let plain = searched(None);
        let simple = "to_tsvector('simple'::regconfig, coalesce(\"title\", ''))";
        let english = "to_tsvector('english'::regconfig, coalesce(\"title\", ''))";
        // Added: PostgreSQL fills it, so nothing is backfilled.
        let added = next_snapshot(&plain, &searched(Some(simple)));
        assert!(decisions_needed(&plain, &added).is_empty());
        let sql = migration_sql(&plain, &added, &|_| None).expect("sql");
        assert_eq!(
            sql.stores["main"].iter().map(|s| s.sql.as_str()).collect::<Vec<_>>(),
            [
                format!("ALTER TABLE \"todo\" ADD COLUMN \"jadpo_search\" tsvector GENERATED ALWAYS AS ({simple}) STORED").as_str(),
                "CREATE INDEX \"todo_jadpo_search_idx\" ON \"todo\" USING gin (\"jadpo_search\")",
            ]
        );
        // Made again from its new expression, with its index.
        let changed = next_snapshot(&added, &searched(Some(english)));
        let sql = migration_sql(&added, &changed, &|_| None).expect("sql");
        assert_eq!(
            sql.summary(),
            vec!["drop generated column", "add column", "create index"]
        );
        // Dropped, never retired: it holds nothing of its own.
        let removed = next_snapshot(&changed, &plain);
        assert!(
            !removed.stores["main"].tables["todo"]
                .columns
                .contains_key("jadpo_search")
        );
        assert!(decisions_needed(&changed, &removed).is_empty());
        let sql = migration_sql(&changed, &removed, &|_| None).expect("sql");
        assert_eq!(
            sql.stores["main"]
                .iter()
                .map(|s| s.sql.as_str())
                .collect::<Vec<_>>(),
            [
                "DROP INDEX \"todo_jadpo_search_idx\"",
                "ALTER TABLE \"todo\" DROP COLUMN \"jadpo_search\"",
            ]
        );
    }

    /// `Todo` with a `label` stored as JSON, a `Text` of at most `max`
    /// characters, or recorded without what it reads (before chunk 5.9c).
    fn labelled(max: Option<u64>) -> Schema {
        let mut out = schema(&[
            ("id", "uuid", false, false),
            ("label", "jsonb", false, false),
        ]);
        let column = out
            .stores
            .get_mut("main")
            .and_then(|s| s.tables.get_mut("todo"))
            .and_then(|t| t.columns.get_mut("label"))
            .expect("label");
        column.allows = Some(Allows {
            json: max.map(|max| crate::stored_json::Reads {
                shape: crate::stored_json::Shape::Value(crate::stored_json::Scalar {
                    ty: "Text".into(),
                    max_length: Some(max),
                    ..Default::default()
                }),
                types: BTreeMap::new(),
            }),
            ..Allows::default()
        });
        out
    }

    #[test]
    fn a_json_column_that_reads_less_is_checked_first_or_rewritten() {
        let before = labelled(Some(20));
        // Wider: recorded, with nothing to run.
        let wider = labelled(Some(40));
        assert!(decisions_needed(&before, &wider).is_empty());
        assert_eq!(
            migration_sql(&before, &wider, &|_| None)
                .expect("sql")
                .count(),
            0
        );
        // Narrower: a decision that may be left out, and a check first.
        let narrower = labelled(Some(5));
        let needed = decisions_needed(&before, &narrower);
        assert_eq!(needed.len(), 1);
        assert_eq!(needed[0].kind, NeededKind::Unreadable);
        assert!(needed[0].kind.optional());
        let sql = migration_sql(&before, &narrower, &|_| None).expect("sql");
        assert_eq!(
            sql.summary(),
            vec!["check stored values in batches in Jadpo"]
        );
        let document = sql.to_document("20261101T0900_shorten");
        assert!(
            document.contains("-- store: main\n-- check Todo.label: in Jadpo, 1000 rows a batch"),
            "{document}"
        );
        // With a backfill, a rewrite instead.
        let decided = |_: &Needed| {
            Some(Decided::InJadpo {
                reads: Vec::new(),
                code: "abc".into(),
                held: Vec::new(),
            })
        };
        let sql = migration_sql(&before, &narrower, &decided).expect("sql");
        assert_eq!(
            sql.summary(),
            vec!["rewrite values no longer read in batches in Jadpo"]
        );
        let document = sql.to_document("20261101T0900_shorten");
        assert!(
            document.contains("-- rewrite Todo.label: in Jadpo"),
            "{document}"
        );
        assert!(document.contains("$2::jsonb[]"), "{document}");
        // A snapshot that recorded nothing of what it read: checked.
        let unrecorded = labelled(None);
        assert_eq!(
            decisions_needed(&unrecorded, &wider)[0].kind,
            NeededKind::Unreadable
        );
    }

    /// Each column's position in a schema, by name.
    fn positions(schema: &Schema) -> Vec<(String, u32)> {
        schema.stores["main"].tables["todo"]
            .ordered()
            .into_iter()
            .map(|(name, column)| (name.clone(), column.position))
            .collect()
    }

    const BEFORE: [(&str, &str, bool, bool); 3] = [
        ("id", "uuid", false, false),
        ("title", "text", false, false),
        ("done", "boolean", false, false),
    ];

    /// A field added anywhere in its entity is one new column at the end
    /// of its table, which is where PostgreSQL adds it: the columns it
    /// was written before keep their places and don't read as changed.
    #[test]
    fn a_field_added_anywhere_is_only_a_new_column_at_the_end() {
        let before = schema(&BEFORE);
        let note = ("note", "text", true, false);
        for at in 0..=BEFORE.len() {
            let mut fields = BEFORE.to_vec();
            fields.insert(at, note);
            let next = next_snapshot(&before, &schema(&fields));
            assert_eq!(
                changes(&before, &next),
                vec![Change::AddColumn {
                    store: "main".into(),
                    table: "todo".into(),
                    column: "note".into(),
                }],
                "added at {at}"
            );
            assert_eq!(
                positions(&next),
                vec![
                    ("id".into(), 0),
                    ("title".into(), 1),
                    ("done".into(), 2),
                    ("note".into(), 3),
                ],
                "added at {at}"
            );
            let sql = migration_sql(&before, &next, &|_| None).expect("sql");
            assert_eq!(
                sql.to_document("x"),
                "-- x: written by `jadpo migrate new` from the snapshots; never edit it by hand.\n\n-- store: main\nALTER TABLE \"todo\" ADD COLUMN \"note\" text;\n",
                "added at {at}"
            );
        }
    }

    /// Field order is no part of the schema: PostgreSQL can't move a
    /// column, so fields written in another order are nothing to migrate.
    #[test]
    fn reordered_fields_are_nothing_to_migrate() {
        let before = schema(&BEFORE);
        let reordered = schema(&[BEFORE[2], BEFORE[0], BEFORE[1]]);
        let next = next_snapshot(&before, &reordered);
        assert!(next.same_but_deferred(&before));
        assert_eq!(changes(&before, &next), Vec::new());
    }

    /// A real change beside a reorder is the only change, and a field
    /// added beside a retired one goes after it.
    #[test]
    fn a_change_beside_a_reorder_is_the_only_change() {
        let before = schema(&BEFORE);
        let source = schema(&[
            ("title", "text", true, false),
            ("done", "boolean", false, false),
            ("id", "uuid", false, false),
        ]);
        let next = next_snapshot(&before, &source);
        assert_eq!(
            changes(&before, &next),
            vec![Change::AlterColumn {
                store: "main".into(),
                table: "todo".into(),
                column: "title".into(),
            }]
        );
        assert_eq!(positions(&next), positions(&before));
        let source = schema(&[
            ("note", "text", true, false),
            ("done", "boolean", false, false),
            ("id", "uuid", false, false),
        ]);
        let next = next_snapshot(&before, &source);
        assert_eq!(
            positions(&next),
            vec![
                ("id".into(), 0),
                ("title".into(), 1),
                ("done".into(), 2),
                ("note".into(), 3),
            ]
        );
        assert!(next.stores["main"].tables["todo"].columns["title"].retired);
    }

    // --- Fields' rules in the database (area 5, "A field's rules in the
    // database"; chunk Q3c) ---------------------------------------------

    /// A tool's table: `stars` (`integer`) allowing `stars`, `size` (text)
    /// allowing `sizes`, `name` (text) at most `name` characters, `tag`
    /// (`bytea`) at most 16 bytes, and `label` kept as JSON.
    fn tools(stars: (&str, &str), sizes: &[&str], name: u64) -> Schema {
        let mut out = schema(&[
            ("id", "uuid", false, false),
            ("stars", "integer", false, false),
            ("size", "text", false, false),
            ("name", "text", false, false),
            ("tag", "bytea", true, false),
            ("label", "jsonb", true, false),
            ("code", "text", false, false),
        ]);
        let table = out
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .get_mut("todo")
            .unwrap();
        table.holds = Holds::Entity("Tool".into());
        let mut allow = |column: &str, allows: Allows| {
            table.columns.get_mut(column).unwrap().allows = Some(allows);
        };
        allow("id", Allows::default());
        allow(
            "stars",
            Allows {
                min: Some(stars.0.into()),
                max: Some(stars.1.into()),
                ..Allows::default()
            },
        );
        allow(
            "size",
            Allows {
                values: sizes.iter().map(|s| s.to_string()).collect(),
                ..Allows::default()
            },
        );
        allow(
            "name",
            Allows {
                min_length: Some(1),
                max_length: Some(name),
                ..Allows::default()
            },
        );
        allow(
            "tag",
            Allows {
                max_length: Some(16),
                ..Allows::default()
            },
        );
        allow(
            "label",
            Allows {
                max_length: Some(3),
                json: Some(crate::stored_json::Reads {
                    shape: crate::stored_json::Shape::Value(Default::default()),
                    types: BTreeMap::new(),
                }),
                ..Allows::default()
            },
        );
        // A pattern is the application's alone.
        allow(
            "code",
            Allows {
                patterns: vec!["[A-Z]+".into()],
                ..Allows::default()
            },
        );
        out
    }

    fn checks(schema: &Schema) -> Vec<(String, String)> {
        schema.stores["main"].tables["todo"]
            .checks
            .iter()
            .map(|(name, check)| (name.clone(), check.written()))
            .collect()
    }

    #[test]
    fn a_new_tables_fields_hold_their_rules_as_checks() {
        let source = tools(("1", "5"), &["medium", "small"], 80);
        let after = next_snapshot(&Schema::default(), &source);
        assert_eq!(
            checks(&after),
            [
                (
                    "todo_name_rules".to_string(),
                    "`min_length: 1`, `max_length: 80`".to_string()
                ),
                (
                    "todo_size_rules".to_string(),
                    "`medium` or `small`".to_string()
                ),
                (
                    "todo_stars_rules".to_string(),
                    "`min: 1`, `max: 5`".to_string()
                ),
                ("todo_tag_rules".to_string(), "`max_length: 16`".to_string()),
            ]
        );
        let text = migration_sql(&Schema::default(), &after, &|_| None)
            .expect("sql")
            .to_document("x");
        for line in [
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 5);",
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_size_rules\" CHECK (\"size\" IN ('medium', 'small'));",
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_name_rules\" CHECK (char_length(\"name\") >= 1 AND char_length(\"name\") <= 80);",
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_tag_rules\" CHECK (octet_length(\"tag\") <= 16);",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        // An empty table: nothing to prove, so no step of its own.
        assert!(!text.contains("NOT VALID"), "{text}");
        assert!(!text.contains(jadpo_std::STEP_MARKER), "{text}");
        // The snapshot keeps them, read back as written.
        assert_eq!(Schema::read(&after.to_document()).expect("read"), after);
    }

    #[test]
    fn a_rule_that_allows_more_replaces_its_check_in_its_own_migration() {
        let before = next_snapshot(&Schema::default(), &tools(("1", "5"), &["small"], 40));
        let after = next_snapshot(&before, &tools(("1", "5"), &["medium", "small"], 80));
        assert_eq!(
            checks(&after)[..2],
            [
                (
                    "todo_name_rules".to_string(),
                    "`min_length: 1`, `max_length: 80`".to_string()
                ),
                (
                    "todo_size_rules".to_string(),
                    "`medium` or `small`".to_string()
                ),
            ]
        );
        let text = migration_sql(&before, &after, &|_| None)
            .expect("sql")
            .to_document("x");
        assert_eq!(
            text,
            "-- x: written by `jadpo migrate new` from the snapshots; never edit it by hand.\n\n-- store: main\n\
             ALTER TABLE \"todo\" DROP CONSTRAINT \"todo_name_rules\";\n\
             ALTER TABLE \"todo\" DROP CONSTRAINT \"todo_size_rules\";\n\
             ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_name_rules\" CHECK (char_length(\"name\") >= 1 AND char_length(\"name\") <= 80) NOT VALID;\n\
             ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_size_rules\" CHECK (\"size\" IN ('medium', 'small')) NOT VALID;\n\
             -- step: check every stored value keeps its field's rules, locking out neither reads nor writes\n\
             -- breaks Tool.name: `min_length: 1`, `max_length: 80`\n\
             SELECT count(*) FROM \"todo\" WHERE NOT (char_length(\"name\") >= 1 AND char_length(\"name\") <= 80);\n\
             ALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_name_rules\";\n\
             -- breaks Tool.size: `medium` or `small`\n\
             SELECT count(*) FROM \"todo\" WHERE NOT (\"size\" IN ('medium', 'small'));\n\
             ALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_size_rules\";\n"
        );
    }

    #[test]
    fn a_refit_keeps_the_check_it_had_and_the_next_migration_carries_the_narrower_one() {
        let before = next_snapshot(
            &Schema::default(),
            &tools(("1", "5"), &["large", "small"], 80),
        );
        let source = tools(("1", "3"), &["small"], 40);
        let refit = next_snapshot(&before, &source);
        // A server still on the old build may write `5`, `large` or 80
        // characters until the new build replaces it.
        assert_eq!(checks(&refit), checks(&before));
        let text = migration_sql(&before, &refit, &|_| Some(Decided::Backfill("3".into())))
            .expect("sql")
            .to_document("x");
        assert!(!text.contains("CONSTRAINT \"todo_stars_rules\""), "{text}");
        // The check waiting is not drift: `jadpo check` doesn't ask for a
        // migration of its own.
        let next = next_snapshot(&refit, &source);
        assert!(next.same_but_deferred(&refit));
        assert_eq!(
            checks(&next)[..3],
            [
                (
                    "todo_name_rules".to_string(),
                    "`min_length: 1`, `max_length: 40`".to_string()
                ),
                ("todo_size_rules".to_string(), "`small`".to_string()),
                (
                    "todo_stars_rules".to_string(),
                    "`min: 1`, `max: 3`".to_string()
                ),
            ]
        );
        let text = migration_sql(&refit, &next, &|_| None)
            .expect("sql")
            .to_document("x");
        for line in [
            "ALTER TABLE \"todo\" DROP CONSTRAINT \"todo_stars_rules\";",
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 3) NOT VALID;",
            "-- breaks Tool.stars: `min: 1`, `max: 3`\nSELECT count(*) FROM \"todo\" WHERE NOT (\"stars\" >= 1 AND \"stars\" <= 3);\nALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_stars_rules\";",
            "ALTER TABLE \"todo\" ADD CONSTRAINT \"todo_size_rules\" CHECK (\"size\" = 'small') NOT VALID;",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
    }

    #[test]
    fn a_change_both_ways_holds_what_either_build_allows_until_the_next_migration() {
        let before = next_snapshot(&Schema::default(), &tools(("1", "5"), &["small"], 80));
        let source = tools(("2", "10"), &["small"], 80);
        let after = next_snapshot(&before, &source);
        assert_eq!(
            checks(&after)[2],
            (
                "todo_stars_rules".to_string(),
                "`min: 1`, `max: 10`".to_string()
            )
        );
        let next = next_snapshot(&after, &source);
        assert_eq!(
            checks(&next)[2],
            (
                "todo_stars_rules".to_string(),
                "`min: 2`, `max: 10`".to_string()
            )
        );
    }

    #[test]
    fn an_older_snapshot_has_its_checks_added_by_the_next_migration() {
        let source = tools(("1", "5"), &["small"], 80);
        // Written before chunk Q3c: what fields allow, but no checks.
        let mut older = next_snapshot(&Schema::default(), &source);
        for table in older.stores.get_mut("main").unwrap().tables.values_mut() {
            table.checks.clear();
        }
        let next = next_snapshot(&older, &source);
        assert!(next.same_but_deferred(&older), "nothing to migrate for");
        let text = migration_sql(&older, &next, &|_| None)
            .expect("sql")
            .to_document("x");
        assert!(
            text.contains("ADD CONSTRAINT \"todo_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 5) NOT VALID;"),
            "{text}"
        );
        assert!(
            text.contains("VALIDATE CONSTRAINT \"todo_stars_rules\""),
            "{text}"
        );
        // One that recorded nothing of what fields allow (before chunk
        // 3.10) gets none until the migration after.
        let mut oldest = older.clone();
        for table in oldest.stores.get_mut("main").unwrap().tables.values_mut() {
            for column in table.columns.values_mut() {
                column.allows = None;
            }
        }
        assert!(checks(&next_snapshot(&oldest, &source)).is_empty());
    }

    #[test]
    fn a_retired_column_keeps_its_check_for_the_old_build() {
        let before = next_snapshot(&Schema::default(), &tools(("1", "5"), &["small"], 80));
        let mut source = tools(("1", "5"), &["small"], 80);
        source
            .stores
            .get_mut("main")
            .unwrap()
            .tables
            .get_mut("todo")
            .unwrap()
            .columns
            .remove("stars");
        let after = next_snapshot(&before, &source);
        assert!(after.stores["main"].tables["todo"].columns["stars"].retired);
        assert_eq!(checks(&after), checks(&before));
    }
}
