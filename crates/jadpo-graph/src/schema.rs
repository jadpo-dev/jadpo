//! The physical schema (area 5, "Storage types" and "Migrations"): every
//! store's tables, columns, keys, references and indexes, with the names
//! the database knows them by. `jadpo-check` builds the schema the source
//! asks for; each migration folder holds the whole schema at that point as
//! `snapshot.json` ([`Schema::to_document`], [`Schema::read`]), and
//! [`changes`] lists what differs between two, which `jadpo check` reports
//! as drift and `jadpo migrate new` turns into SQL.
//!
//! Physical names never change once made (area 18, "Stable identity"): a
//! table is named after its entity's born name and a column after its
//! field's, so the snapshot keeps the born names beside them.

use std::collections::BTreeMap;
use std::fmt;

use crate::json::{self, Value};

/// The snapshot format this compiler writes and reads. It changes only
/// when a field is removed or changes meaning (area 18).
pub const FORMAT: i64 = 1;

/// The longest name PostgreSQL keeps: longer identifiers are cut, so two
/// long names could become one.
pub const MAX_NAME: usize = 63;

/// Every store's schema, by connection name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    pub stores: BTreeMap<String, Store>,
}

/// One store: its driver and its tables, by physical name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Store {
    /// `postgres`: the driver's name in `Driver`.
    pub driver: String,
    pub tables: BTreeMap<String, Table>,
}

/// What a table holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Holds {
    /// An entity's records, by the entity's born name.
    Entity(String),
    /// One of the runtime's system tables (area 5, "System tables"), by
    /// what it is for: `outbox`, `deliveries`, `idempotency_keys`.
    System(String),
}

impl fmt::Display for Holds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Holds::Entity(name) => write!(f, "entity `{name}`"),
            Holds::System(name) => write!(f, "system table for {}", name.replace('_', " ")),
        }
    }
}

/// One table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub holds: Holds,
    /// Retired by a migration (area 5, "Migrations"): no entity holds it
    /// any more, and it stays, with its records, until a later migration
    /// drops it.
    pub retired: bool,
    /// By physical name.
    pub columns: BTreeMap<String, Column>,
    pub primary_key: Key,
    /// Unique constraints, by name.
    pub unique: BTreeMap<String, Unique>,
    /// Foreign keys, by name.
    pub foreign_keys: BTreeMap<String, ForeignKey>,
    /// Indexes that aren't a constraint's, by name.
    pub indexes: BTreeMap<String, Index>,
    /// Check constraints, by name: a column that holds one of a few
    /// values, as a `Money` type that fixes its currency gives its
    /// currency column (area 19).
    pub checks: BTreeMap<String, Check>,
    /// For a time-series entity's table, the TimescaleDB hypertable it is
    /// (area 5, "Time-series entities on TimescaleDB"; chunk TS1). A
    /// snapshot written before chunk TS1 has none.
    pub hypertable: Option<Hypertable>,
}

/// A table kept as a TimescaleDB hypertable: partitioned by one column's
/// time, each partition holding `partition` of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hypertable {
    /// The column its partitions are chosen by, which the primary key
    /// holds after `id`.
    pub time: String,
    /// How much time one partition holds, as PostgreSQL writes an
    /// interval: `1 day`.
    pub partition: String,
}

impl Table {
    /// The columns in the order they are declared.
    pub fn ordered(&self) -> Vec<(&String, &Column)> {
        let mut columns: Vec<_> = self.columns.iter().collect();
        columns.sort_by_key(|(name, column)| (column.position, name.as_str()));
        columns
    }

    /// The column holding field `field` (its born name).
    pub fn column_of(&self, field: &str) -> Option<(&String, &Column)> {
        self.columns
            .iter()
            .find(|(_, column)| column.field.as_deref() == Some(field))
    }
}

/// One column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// Where it stands among the table's columns, from 0.
    pub position: u32,
    /// The born name of the field it holds; `None` in a system table.
    pub field: Option<String>,
    /// The column type as PostgreSQL writes it: `uuid`, `numeric(10, 2)`.
    pub sql_type: String,
    pub nullable: bool,
    /// Retired by a migration (area 5, "Removing data"): no field holds it,
    /// and it stays, nullable, until a later migration drops it.
    pub retired: bool,
    /// The values its field's type allows beyond what the column type
    /// says, which the application checks rather than the database: a
    /// change to them changes which stored values are valid, so it is a
    /// change to the schema like any other (area 5, "Storage types").
    /// `None` in a system table, and in a snapshot written before chunk
    /// 3.10, which didn't record it: the next migration does, with nothing
    /// to decide, since the application always checked it.
    pub allows: Option<Allows>,
    /// The comment PostgreSQL keeps on it: for a quantity, its kind and the
    /// SI unit it holds, `Length in metre (m)` (area 19, chunk 5.5w).
    pub comment: Option<String>,
    /// For a column PostgreSQL works out from others on every write, the
    /// expression it is generated from (`GENERATED ALWAYS AS (...)
    /// STORED`): an entity's searchable words (area 16, "Search"; chunk
    /// B12). Such a column holds nothing of its own, so it is dropped
    /// rather than retired, and made again when its expression changes.
    pub generated: Option<String>,
    /// Whether its field is kept sealed with the application's
    /// `field_encryption_key:` (area 15, "Encrypted fields"; chunk P9): its
    /// `bytea` holds only sealed bytes, which no SQL can read or write. A
    /// `Bytes` field's column is `bytea` either way, so the type alone
    /// doesn't say; a snapshot written before chunk P9 has none.
    pub sealed: bool,
    /// Whether it holds its record's `RecordVersion` (area 6, "A change
    /// made from an old copy"; chunk Q16): added to a table with records,
    /// each starts at 1 with nothing to decide, and a backfill or a refit
    /// moves it on as any change does. A snapshot written before chunk Q16
    /// has none.
    pub version: bool,
    /// What it totals, when it holds a total the database keeps (area 5,
    /// "Totals the runtime keeps"; chunk Q17): a trigger on the counted
    /// table moves it by each record a statement adds, removes or changes
    /// there.
    pub total: Option<TotalHeld>,
    /// Whether an engine keeps what it holds (area 16, "An engine instead
    /// of PostgreSQL"; chunk C4): a searched field's column, or the
    /// tenancy reference's, of an entity whose search names a `store:`.
    /// A trigger on the table notes each row whose such columns change in
    /// `jadpo_search_pending`. A snapshot written before chunk C4 has none.
    pub searched: bool,
    /// The value a row written without it starts with, as SQL: a total's 0,
    /// and the currency of an amount of money a total holds, so a server
    /// still on the build before can add a record (chunk Q17).
    pub default: Option<String>,
}

/// A total as a column holds it (chunk Q17): how many rows of the counted
/// table refer to the row, or what one of their columns adds up to, of the
/// rows a condition holds of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TotalHeld {
    /// As written: `count(Cheer.story_id)`.
    pub written: String,
    /// The counted table.
    pub counted: String,
    /// Its column naming the row the total is kept on.
    pub reference: String,
    /// For a sum, the column it adds up; for a count, none.
    pub part: Option<String>,
    /// The condition a counted row meets, as SQL over its own columns.
    pub condition: Option<String>,
}

/// What a column's field allows beyond its column type: an enum's
/// variants, and the field's bounds, lengths and patterns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allows {
    /// The variant names of an enum without data, sorted.
    pub values: Vec<String>,
    /// The bounds of a number, written as the numbers they are.
    pub min: Option<String>,
    pub max: Option<String>,
    /// A text's least and most characters.
    pub min_length: Option<u64>,
    pub max_length: Option<u64>,
    /// The regular expressions the whole text must match, sorted.
    pub patterns: Vec<String>,
    /// For a column holding a structured value as its JSON, what its type
    /// reads (chunk 5.9c): the value's shape with every rule inside it.
    /// `None` for any other column, and in a snapshot written before chunk
    /// 5.9c, which recorded nothing of it.
    pub json: Option<crate::stored_json::Reads>,
}

impl Allows {
    fn to_value(&self) -> Value {
        let mut value = Value::object();
        value.set_some("values", strings(&self.values));
        if let Some(min) = &self.min {
            value.set("min", min);
        }
        if let Some(max) = &self.max {
            value.set("max", max);
        }
        if let Some(n) = self.min_length {
            value.set("min_length", i64::try_from(n).unwrap_or(i64::MAX));
        }
        if let Some(n) = self.max_length {
            value.set("max_length", i64::try_from(n).unwrap_or(i64::MAX));
        }
        value.set_some("patterns", strings(&self.patterns));
        if let Some(json) = &self.json {
            value.set("json", json.to_value());
        }
        value
    }

    fn from_value(value: &Value) -> Result<Allows, String> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(String::from);
        let count = |key: &str| match value.get(key) {
            Some(Value::Int(n)) => u64::try_from(*n).ok(),
            _ => None,
        };
        Ok(Allows {
            values: list_of(value, "values").unwrap_or_default(),
            min: text("min"),
            max: text("max"),
            min_length: count("min_length"),
            max_length: count("max_length"),
            patterns: list_of(value, "patterns").unwrap_or_default(),
            json: value
                .get("json")
                .map(crate::stored_json::Reads::from_value)
                .transpose()?,
        })
    }
}

/// A primary key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub columns: Vec<String>,
}

/// A unique constraint, and the rule it enforces, which a write's conflict
/// names (area 6): `Todo.email` for a field's `unique: true`,
/// `Project.name_per_owner` for a rule in the entity's `unique:` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unique {
    pub columns: Vec<String>,
    pub rule: String,
    /// The columns among `columns` that hold a value whole as its JSON,
    /// which the key holds as the digest of that JSON, `md5("tags"::text)`,
    /// since a B-tree's entry holds about 2.7 kB and a stored value up to
    /// 1 MiB (area 5, "Unique rules"; chunk Q2). A key holding one is a
    /// unique index rather than a constraint.
    pub digest: Vec<String>,
    /// Whether its columns' `NULL`s count as equal (`NULLS NOT
    /// DISTINCT`): a key over a value kept in several columns, one of
    /// which may be `NULL` while the value is there (`EmailWithName`'s
    /// name), so two values equal in every part, an empty one included,
    /// are one value (area 5, "Unique rules").
    pub nulls_not_distinct: bool,
    /// The condition a row's value must meet to be held, for a field that
    /// may be `none` whose key counts `NULL`s as equal: it holds a value,
    /// so any number of records may hold none. A key with one is a
    /// partial unique index rather than a constraint.
    pub predicate: Option<String>,
}

impl Unique {
    /// Whether it is a unique index rather than a constraint: one holding
    /// a value's digest, or only some rows.
    pub fn is_index(&self) -> bool {
        !self.digest.is_empty() || self.predicate.is_some()
    }
}

/// A check constraint: `column` holds one of `values`, written as text;
/// or, for a `geography` column, a geometry in WGS84 (SRID 4326) whose
/// `GeometryType` is one of `values` (`POINT`, area 20, chunk 5.5u4); or
/// a field's own rules, as far as SQL can test them (chunk Q3c).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub column: String,
    pub values: Vec<String>,
    /// Whether `values` are the geometry types a `geography` holds.
    pub geography: bool,
    /// For the check holding a field's rules (area 5, "A field's rules in
    /// the database"; chunk Q3c), its bounds and lengths, `values` being
    /// its enum's variants, if any: what both the build before the
    /// migration and the one after it allow, so neither writes a value it
    /// refuses. `None` for a fixed currency's check and a geometry's.
    pub rules: Option<Bounds>,
    /// For the check holding a rule across an entity's fields (area 5,
    /// "Rules across an entity's fields"; chunk Q14), `column` being empty.
    pub rule: Option<RuleHeld>,
}

/// A rule across an entity's fields as a check holds it (chunk Q14).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleHeld {
    /// The rule, `ends_after_start`.
    pub name: String,
    /// The rule as written, `ends > starts`.
    pub written: String,
    /// Its condition's SQL in each build whose writes the check allows,
    /// joined with `OR`: the build after the migration's, and, while a
    /// server may still run it, the build before's, when it differs.
    pub conditions: Vec<String>,
    /// A rule added to an entity whose table the build before wrote: no
    /// check is made yet, since a server still on that build may write a
    /// record that breaks it, and the next migration made after it adds
    /// the check, as it adds a refit's narrower one (area 5, "A field's
    /// rules in the database").
    pub waiting: bool,
}

impl RuleHeld {
    /// The condition the check holds.
    pub fn condition(&self) -> String {
        match self.conditions.as_slice() {
            [one] => one.clone(),
            many => many
                .iter()
                .map(|c| format!("({c})"))
                .collect::<Vec<_>>()
                .join(" OR "),
        }
    }
}

/// A number's bounds and a text's or bytes' lengths, as a check holds
/// them: what [`Allows`] records, but its patterns, which PostgreSQL's
/// regular expressions can't test as Jadpo does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub min: Option<String>,
    pub max: Option<String>,
    pub min_length: Option<u64>,
    pub max_length: Option<u64>,
}

impl Check {
    /// The rules it holds as a field's rules are written, `min: 1`,
    /// `max_length: 80`, or its variants, `` `medium` or `small` ``.
    pub fn written(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        if !self.values.is_empty() {
            out.push(
                self.values
                    .iter()
                    .map(|v| format!("`{v}`"))
                    .collect::<Vec<_>>()
                    .join(" or "),
            );
        }
        if let Some(rules) = &self.rules {
            for (key, value) in [
                ("min", rules.min.clone()),
                ("max", rules.max.clone()),
                ("min_length", rules.min_length.map(|n| n.to_string())),
                ("max_length", rules.max_length.map(|n| n.to_string())),
            ] {
                if let Some(value) = value {
                    out.push(format!("`{key}: {value}`"));
                }
            }
        }
        out.join(", ")
    }
}

/// A foreign key: the reference a field typed `X.id` makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    /// The referenced table, whose primary key it names.
    pub table: String,
    pub on_delete: OnDelete,
}

/// What deleting a referenced row does, as PostgreSQL says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OnDelete {
    Restrict,
    Cascade,
    SetNull,
}

impl OnDelete {
    /// As the snapshot writes it.
    pub fn word(self) -> &'static str {
        match self {
            OnDelete::Restrict => "restrict",
            OnDelete::Cascade => "cascade",
            OnDelete::SetNull => "set_null",
        }
    }

    /// As SQL writes it.
    pub fn sql(self) -> &'static str {
        match self {
            OnDelete::Restrict => "RESTRICT",
            OnDelete::Cascade => "CASCADE",
            OnDelete::SetNull => "SET NULL",
        }
    }

    fn from_word(word: &str) -> Option<OnDelete> {
        [OnDelete::Restrict, OnDelete::Cascade, OnDelete::SetNull]
            .into_iter()
            .find(|on| on.word() == word)
    }
}

/// An index, and why it exists: `reference Todo.owner_id` for a
/// reference's, `index Todo.by_due_at` for one the entity declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub columns: Vec<String>,
    /// The expression it holds in place of its columns, as SQL, which reads
    /// them: an operation's SQL form a query's condition compares (area 6,
    /// "Operations in conditions", chunk 6.3b), `char_length("title")::bigint`.
    /// `None` for an index of its columns.
    pub expression: Option<String>,
    pub reason: String,
    /// A partial index's condition, as SQL: the records a lifecycle's
    /// `visible:` lets normal reads see (area 5, "Indexes").
    pub predicate: Option<String>,
    /// The text columns it keeps in code-point order (`COLLATE "C"`), as a
    /// query sorts them (area 6), so a sorted read can use it.
    pub collate: Vec<String>,
    /// An access method other than a B-tree, with the operator class of
    /// its one column: `hnsw` with `vector_cosine_ops` for a vector a
    /// `nearest` query searches (area 21, chunk 5.5v1b).
    pub method: Option<IndexMethod>,
    /// The columns among `columns` that hold a value whole as its JSON,
    /// which a B-tree holds as the digest of that JSON, as a unique key
    /// does ([`Unique::digest`]; chunk Q2).
    pub digest: Vec<String>,
}

impl Index {
    /// Whether it builds the same index as `other`: the same columns or
    /// expression, kind, operator class, settings and partial condition.
    /// Its reason is only what it is for, so a query that sorts first and
    /// needs the same index changes nothing the database holds (chunk
    /// 5.9d).
    pub fn builds_same(&self, other: &Index) -> bool {
        let unreasoned = |index: &Index| Index {
            reason: String::new(),
            ..index.clone()
        };
        unreasoned(self) == unreasoned(other)
    }
}

/// An index's access method and its column's operator class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexMethod {
    pub name: String,
    pub operator_class: String,
    /// The type its one column is cast to, which makes it an index of
    /// that expression: `halfvec(3072)` for a vector of 2,001 to 4,000
    /// dimensions, indexed at half precision (area 21, chunk 5.5v1c), or
    /// `geometry` for a `BoundingBox` filter on a point's `geography` (area
    /// 20, "Indexes", chunk 5.5u5).
    pub cast: Option<String>,
    /// Its storage parameters in the order written, `WITH (m = 24,
    /// ef_construction = 128)`: an HNSW index's tuning (area 21, chunk
    /// 5.5v1c).
    pub with: Vec<(String, u32)>,
}

impl IndexMethod {
    /// Whether it builds the same index as `other` but for its storage
    /// parameters: the one a tuned `indexes:` entry and a query's own
    /// would both be.
    pub fn same_but_tuning(&self, other: &IndexMethod) -> bool {
        self.name == other.name
            && self.operator_class == other.operator_class
            && self.cast == other.cast
    }
}

/// A name the database keeps whole: `table_part1_suffix`, cut to fit
/// [`MAX_NAME`] with a digest of the whole so two long names stay apart.
pub fn object_name(parts: &[&str], suffix: &str) -> String {
    let whole = format!("{}_{suffix}", parts.join("_"));
    if whole.len() <= MAX_NAME {
        return whole;
    }
    let digest = blake3::hash(whole.as_bytes()).to_hex();
    let keep = MAX_NAME - suffix.len() - 10;
    let mut head: String = parts.join("_");
    while head.len() > keep {
        head.pop();
    }
    format!("{head}_{}_{suffix}", &digest.as_str()[..8])
}

// --- snapshot.json -----------------------------------------------------------

impl Schema {
    /// Whether it asks the database for what `other` does, but for what
    /// waits for the next migration written for another change, never a
    /// change of its own: every index's reason, which says which query
    /// first needed it (chunk 5.9d), and the checks holding fields' rules
    /// (chunk Q3c), which follow from what the fields allow, recorded
    /// beside them, and from what the build before allowed. A check a
    /// refit narrows waits so for the build carrying the refit to be
    /// deployed (area 5, "A field's rules in the database").
    pub fn same_but_deferred(&self, other: &Schema) -> bool {
        fn deferred(schema: &Schema) -> Schema {
            let mut out = schema.clone();
            for store in out.stores.values_mut() {
                for table in store.tables.values_mut() {
                    for index in table.indexes.values_mut() {
                        index.reason.clear();
                    }
                    table
                        .checks
                        .retain(|_, check| check.rules.is_none() && check.rule.is_none());
                }
            }
            out
        }
        deferred(self) == deferred(other) && self.rules_wait_for(other)
    }

    /// Whether every check holding an entity's rule in `self`, the next
    /// snapshot, is one `latest` asks for already, or waits for the next
    /// migration written for another change (chunk Q14): one added to a
    /// table that has rows waits, as does one made once it has waited, and
    /// one whose build before also allowed what it did. A rule changed
    /// from what the database holds, or gone from it, is a change of its
    /// own, so neither build has a write refused.
    fn rules_wait_for(&self, latest: &Schema) -> bool {
        let rule_checks = |schema: &Schema| -> BTreeMap<(String, String, String), RuleHeld> {
            let mut out = BTreeMap::new();
            for (store_name, store) in &schema.stores {
                for (table_name, table) in &store.tables {
                    for (name, check) in &table.checks {
                        if let Some(rule) = &check.rule {
                            out.insert(
                                (store_name.clone(), table_name.clone(), name.clone()),
                                rule.clone(),
                            );
                        }
                    }
                }
            }
            out
        };
        let next = rule_checks(self);
        let was = rule_checks(latest);
        for (key, old) in &was {
            match next.get(key) {
                _ if old.waiting => {}
                None => return false,
                Some(new) if new.waiting => return false,
                Some(new) if new.conditions.first() != old.conditions.first() => return false,
                Some(_) => {}
            }
        }
        next.iter()
            .all(|(key, new)| new.waiting || was.contains_key(key))
    }

    /// The snapshot document, in canonical JSON.
    pub fn to_document(&self) -> String {
        let mut root = Value::object();
        root.set("format", FORMAT);
        let mut stores = Value::object();
        for (name, store) in &self.stores {
            let mut value = Value::object();
            value.set("driver", &store.driver);
            let mut tables = Value::object();
            for (table_name, table) in &store.tables {
                tables.set(table_name, table.to_value());
            }
            value.set("tables", tables);
            stores.set(name, value);
        }
        root.set("stores", stores);
        root.to_document()
    }

    /// Reads a snapshot document; the error says what is wrong.
    pub fn read(text: &str) -> Result<Schema, String> {
        let value = json::parse(text)?;
        match value.get("format") {
            Some(Value::Int(FORMAT)) => {}
            Some(Value::Int(other)) => {
                return Err(format!(
                    "it is format {other}, and this compiler reads format {FORMAT}"
                ));
            }
            _ => return Err("it has no `format`".into()),
        }
        let mut schema = Schema::default();
        for (name, store) in object(&value, "stores")? {
            let mut tables = BTreeMap::new();
            for (table_name, table) in object(store, "tables")? {
                tables.insert(
                    table_name.clone(),
                    Table::from_value(table).map_err(|e| format!("table `{table_name}`: {e}"))?,
                );
            }
            schema.stores.insert(
                name.clone(),
                Store {
                    driver: text_of(store, "driver")?,
                    tables,
                },
            );
        }
        if schema.to_document() != text {
            return Err("it isn't in the canonical form `jadpo migrate new` writes".into());
        }
        Ok(schema)
    }

    /// The store whose table, not retired, holds `entity` (its born name).
    pub fn live_store_of(&self, entity: &str) -> Option<&str> {
        self.stores.iter().find_map(|(name, store)| {
            store
                .tables
                .values()
                .any(|table| !table.retired && table.holds == Holds::Entity(entity.to_string()))
                .then_some(name.as_str())
        })
    }

    /// The digest of the snapshot document.
    pub fn digest(&self) -> String {
        blake3::hash(self.to_document().as_bytes()).to_hex()[..16].to_string()
    }
}

impl Table {
    fn to_value(&self) -> Value {
        let mut value = Value::object();
        match &self.holds {
            Holds::Entity(name) => value.set("entity", name),
            Holds::System(name) => value.set("system", name),
        }
        value.set_some("retired", self.retired);
        let mut columns = Value::object();
        for (name, column) in &self.columns {
            let mut entry = Value::object();
            entry.set("position", column.position);
            if let Some(field) = &column.field {
                entry.set("field", field);
            }
            entry.set("type", &column.sql_type);
            entry.set_some("nullable", column.nullable);
            entry.set_some("retired", column.retired);
            entry.set_some("sealed", column.sealed);
            entry.set_some("version", column.version);
            entry.set_some("searched", column.searched);
            if let Some(allows) = &column.allows {
                entry.set("allows", allows.to_value());
            }
            if let Some(comment) = &column.comment {
                entry.set("comment", comment);
            }
            if let Some(generated) = &column.generated {
                entry.set("generated", generated);
            }
            // Written only for a total, so older snapshots stay canonical
            // (chunk Q17).
            if let Some(total) = &column.total {
                let mut held = Value::object();
                held.set("written", &total.written);
                held.set("counted", &total.counted);
                held.set("reference", &total.reference);
                if let Some(part) = &total.part {
                    held.set("part", part);
                }
                if let Some(condition) = &total.condition {
                    held.set("where", condition);
                }
                entry.set("total", held);
            }
            if let Some(default) = &column.default {
                entry.set("default", default);
            }
            columns.set(name, entry);
        }
        value.set("columns", columns);
        let mut key = Value::object();
        key.set("name", &self.primary_key.name);
        key.set("columns", strings(&self.primary_key.columns));
        value.set("primary_key", key);
        let mut unique = Value::object();
        for (name, rule) in &self.unique {
            let mut entry = Value::object();
            entry.set("columns", strings(&rule.columns));
            entry.set("rule", &rule.rule);
            // Written only when it holds one, so older snapshots stay
            // canonical (chunk Q2).
            entry.set_some("digest", strings(&rule.digest));
            // Written only when set, so older snapshots stay canonical.
            if rule.nulls_not_distinct {
                entry.set("nulls_not_distinct", true);
            }
            if let Some(predicate) = &rule.predicate {
                entry.set("where", predicate);
            }
            unique.set(name, entry);
        }
        value.set_some("unique", unique);
        let mut foreign = Value::object();
        for (name, key) in &self.foreign_keys {
            let mut entry = Value::object();
            entry.set("columns", strings(&key.columns));
            entry.set("table", &key.table);
            entry.set("on_delete", key.on_delete.word());
            foreign.set(name, entry);
        }
        value.set_some("foreign_keys", foreign);
        let mut indexes = Value::object();
        for (name, index) in &self.indexes {
            let mut entry = Value::object();
            entry.set("columns", strings(&index.columns));
            if let Some(expression) = &index.expression {
                entry.set("expression", expression);
            }
            entry.set("reason", &index.reason);
            if let Some(predicate) = &index.predicate {
                entry.set("where", predicate);
            }
            entry.set_some("collate_c", strings(&index.collate));
            entry.set_some("digest", strings(&index.digest));
            if let Some(method) = &index.method {
                entry.set("method", &method.name);
                entry.set("operator_class", &method.operator_class);
                if let Some(cast) = &method.cast {
                    entry.set("cast", cast);
                }
                let with: Vec<String> = method
                    .with
                    .iter()
                    .map(|(name, value)| format!("{name} = {value}"))
                    .collect();
                entry.set_some("with", strings(&with));
            }
            indexes.set(name, entry);
        }
        value.set_some("indexes", indexes);
        let mut checks = Value::object();
        for (name, check) in &self.checks {
            let mut entry = Value::object();
            entry.set("column", &check.column);
            entry.set("values", strings(&check.values));
            if check.geography {
                entry.set("geography", true);
            }
            // Written only for a field's rules, so older snapshots stay
            // canonical (chunk Q3c).
            if let Some(rules) = &check.rules {
                let mut held = Value::object();
                if let Some(min) = &rules.min {
                    held.set("min", min);
                }
                if let Some(max) = &rules.max {
                    held.set("max", max);
                }
                if let Some(n) = rules.min_length {
                    held.set("min_length", i64::try_from(n).unwrap_or(i64::MAX));
                }
                if let Some(n) = rules.max_length {
                    held.set("max_length", i64::try_from(n).unwrap_or(i64::MAX));
                }
                entry.set("rules", held);
            }
            // Written only for an entity's rule (chunk Q14).
            if let Some(rule) = &check.rule {
                let mut held = Value::object();
                held.set("name", &rule.name);
                held.set("written", &rule.written);
                held.set("conditions", strings(&rule.conditions));
                if rule.waiting {
                    held.set("waiting", true);
                }
                entry.set("rule", held);
            }
            checks.set(name, entry);
        }
        value.set_some("checks", checks);
        // Written only for a hypertable, so older snapshots stay
        // canonical (chunk TS1).
        if let Some(hypertable) = &self.hypertable {
            let mut held = Value::object();
            held.set("time", &hypertable.time);
            held.set("partition", &hypertable.partition);
            value.set("hypertable", held);
        }
        value
    }

    fn from_value(value: &Value) -> Result<Table, String> {
        let holds = match (value.get("entity"), value.get("system")) {
            (Some(Value::Str(name)), None) => Holds::Entity(name.clone()),
            (None, Some(Value::Str(name))) => Holds::System(name.clone()),
            _ => return Err("it names neither an `entity` nor a `system` table".into()),
        };
        let mut columns = BTreeMap::new();
        for (name, entry) in object(value, "columns")? {
            let position = match entry.get("position") {
                Some(Value::Int(n)) => u32::try_from(*n).map_err(|_| "a bad `position`")?,
                _ => return Err(format!("column `{name}` has no `position`")),
            };
            columns.insert(
                name.clone(),
                Column {
                    position,
                    field: entry.get("field").and_then(Value::as_str).map(String::from),
                    sql_type: text_of(entry, "type")?,
                    nullable: flag(entry, "nullable"),
                    retired: flag(entry, "retired"),
                    sealed: flag(entry, "sealed"),
                    version: flag(entry, "version"),
                    searched: flag(entry, "searched"),
                    allows: entry
                        .get("allows")
                        .map(Allows::from_value)
                        .transpose()
                        .map_err(|e| format!("column `{name}`: {e}"))?,
                    comment: entry
                        .get("comment")
                        .and_then(Value::as_str)
                        .map(String::from),
                    generated: entry
                        .get("generated")
                        .and_then(Value::as_str)
                        .map(String::from),
                    total: match entry.get("total") {
                        Some(held) => Some(TotalHeld {
                            written: text_of(held, "written")?,
                            counted: text_of(held, "counted")?,
                            reference: text_of(held, "reference")?,
                            part: held.get("part").and_then(Value::as_str).map(String::from),
                            condition: held.get("where").and_then(Value::as_str).map(String::from),
                        }),
                        None => None,
                    },
                    default: entry
                        .get("default")
                        .and_then(Value::as_str)
                        .map(String::from),
                },
            );
        }
        let key = value.get("primary_key").ok_or("it has no `primary_key`")?;
        let primary_key = Key {
            name: text_of(key, "name")?,
            columns: list_of(key, "columns")?,
        };
        let mut unique = BTreeMap::new();
        for (name, entry) in optional_object(value, "unique")? {
            unique.insert(
                name.clone(),
                Unique {
                    columns: list_of(entry, "columns")?,
                    rule: text_of(entry, "rule")?,
                    digest: list_of(entry, "digest").unwrap_or_default(),
                    nulls_not_distinct: flag(entry, "nulls_not_distinct"),
                    predicate: entry.get("where").and_then(Value::as_str).map(String::from),
                },
            );
        }
        let mut foreign_keys = BTreeMap::new();
        for (name, entry) in optional_object(value, "foreign_keys")? {
            let on_delete = text_of(entry, "on_delete")?;
            foreign_keys.insert(
                name.clone(),
                ForeignKey {
                    columns: list_of(entry, "columns")?,
                    table: text_of(entry, "table")?,
                    on_delete: OnDelete::from_word(&on_delete)
                        .ok_or_else(|| format!("`{on_delete}` isn't an `on_delete`"))?,
                },
            );
        }
        let mut indexes = BTreeMap::new();
        for (name, entry) in optional_object(value, "indexes")? {
            indexes.insert(
                name.clone(),
                Index {
                    expression: entry
                        .get("expression")
                        .and_then(Value::as_str)
                        .map(String::from),
                    columns: list_of(entry, "columns")?,
                    reason: text_of(entry, "reason")?,
                    predicate: entry.get("where").and_then(Value::as_str).map(String::from),
                    collate: list_of(entry, "collate_c").unwrap_or_default(),
                    digest: list_of(entry, "digest").unwrap_or_default(),
                    method: match entry.get("method").and_then(Value::as_str) {
                        Some(method) => Some(IndexMethod {
                            name: method.to_string(),
                            operator_class: text_of(entry, "operator_class")?,
                            cast: entry.get("cast").and_then(Value::as_str).map(String::from),
                            with: list_of(entry, "with")
                                .unwrap_or_default()
                                .iter()
                                .map(|setting| {
                                    setting
                                        .split_once(" = ")
                                        .and_then(|(name, value)| {
                                            Some((name.to_string(), value.parse().ok()?))
                                        })
                                        .ok_or_else(|| {
                                            format!("`{setting}` isn't an index's setting")
                                        })
                                })
                                .collect::<Result<_, _>>()?,
                        }),
                        None => None,
                    },
                },
            );
        }
        let mut checks = BTreeMap::new();
        for (name, entry) in optional_object(value, "checks")? {
            checks.insert(
                name.clone(),
                Check {
                    column: text_of(entry, "column")?,
                    values: list_of(entry, "values")?,
                    geography: matches!(entry.get("geography"), Some(Value::Bool(true))),
                    rules: entry.get("rules").map(|held| {
                        let text =
                            |key: &str| held.get(key).and_then(Value::as_str).map(String::from);
                        let count = |key: &str| match held.get(key) {
                            Some(Value::Int(n)) => u64::try_from(*n).ok(),
                            _ => None,
                        };
                        Bounds {
                            min: text("min"),
                            max: text("max"),
                            min_length: count("min_length"),
                            max_length: count("max_length"),
                        }
                    }),
                    rule: match entry.get("rule") {
                        Some(held) => Some(RuleHeld {
                            name: text_of(held, "name")?,
                            written: text_of(held, "written")?,
                            conditions: list_of(held, "conditions")?,
                            waiting: matches!(held.get("waiting"), Some(Value::Bool(true))),
                        }),
                        None => None,
                    },
                },
            );
        }
        let hypertable = match value.get("hypertable") {
            Some(held) => Some(Hypertable {
                time: text_of(held, "time")?,
                partition: text_of(held, "partition")?,
            }),
            None => None,
        };
        Ok(Table {
            holds,
            retired: flag(value, "retired"),
            columns,
            primary_key,
            unique,
            foreign_keys,
            indexes,
            checks,
            hypertable,
        })
    }
}

fn strings(items: &[String]) -> Value {
    Value::Array(items.iter().map(Value::from).collect())
}

fn object<'v>(value: &'v Value, key: &str) -> Result<&'v BTreeMap<String, Value>, String> {
    match value.get(key) {
        Some(Value::Object(entries)) => Ok(entries),
        _ => Err(format!("it has no `{key}` object")),
    }
}

fn optional_object<'v>(
    value: &'v Value,
    key: &str,
) -> Result<std::collections::btree_map::Iter<'v, String, Value>, String> {
    static EMPTY: BTreeMap<String, Value> = BTreeMap::new();
    match value.get(key) {
        None => Ok(EMPTY.iter()),
        Some(Value::Object(entries)) => Ok(entries.iter()),
        Some(_) => Err(format!("`{key}` isn't an object")),
    }
}

fn text_of(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| format!("it has no `{key}` text"))
}

fn list_of(value: &Value, key: &str) -> Result<Vec<String>, String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().map(String::from))
                .collect()
        })
        .ok_or_else(|| format!("it has no `{key}` list of names"))
}

fn flag(value: &Value, key: &str) -> bool {
    matches!(value.get(key), Some(Value::Bool(true)))
}

// --- changes -----------------------------------------------------------------

/// One difference between two schemas, in the order a migration makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    AddStore {
        store: String,
    },
    AddTable {
        store: String,
        table: String,
    },
    DropTable {
        store: String,
        table: String,
    },
    /// A table whose entity is gone, or has moved to another store: it
    /// stays, with its records, out of the app's reach.
    RetireTable {
        store: String,
        table: String,
    },
    /// A retired table an entity asks for again.
    ReviveTable {
        store: String,
        table: String,
    },
    AddColumn {
        store: String,
        table: String,
        column: String,
    },
    /// A column the source no longer has a field for.
    RemoveColumn {
        store: String,
        table: String,
        column: String,
    },
    /// A column whose type, nullability or retirement differs.
    AlterColumn {
        store: String,
        table: String,
        column: String,
    },
    AddUnique {
        store: String,
        table: String,
        name: String,
    },
    DropUnique {
        store: String,
        table: String,
        name: String,
    },
    AddForeignKey {
        store: String,
        table: String,
        name: String,
    },
    DropForeignKey {
        store: String,
        table: String,
        name: String,
    },
    AddIndex {
        store: String,
        table: String,
        name: String,
    },
    DropIndex {
        store: String,
        table: String,
        name: String,
    },
    AddCheck {
        store: String,
        table: String,
        name: String,
    },
    DropCheck {
        store: String,
        table: String,
        name: String,
    },
    /// A table that becomes a TimescaleDB hypertable, stops being one, or
    /// whose partitioning changes (chunk TS1); its primary key changes
    /// with it.
    TimeSeries {
        store: String,
        table: String,
    },
}

/// What differs from `before` to `after`.
pub fn changes(before: &Schema, after: &Schema) -> Vec<Change> {
    let empty = Store::default();
    let mut out = Vec::new();
    for (store_name, store) in &after.stores {
        let old = before.stores.get(store_name).unwrap_or(&empty);
        if !before.stores.contains_key(store_name) {
            out.push(Change::AddStore {
                store: store_name.clone(),
            });
        }
        for (table_name, table) in &store.tables {
            match old.tables.get(table_name) {
                None => out.push(Change::AddTable {
                    store: store_name.clone(),
                    table: table_name.clone(),
                }),
                Some(was) => table_changes(store_name, table_name, was, table, &mut out),
            }
        }
        for table_name in old.tables.keys() {
            if !store.tables.contains_key(table_name) {
                out.push(Change::DropTable {
                    store: store_name.clone(),
                    table: table_name.clone(),
                });
            }
        }
    }
    for (store_name, store) in &before.stores {
        if !after.stores.contains_key(store_name) {
            for table_name in store.tables.keys() {
                out.push(Change::DropTable {
                    store: store_name.clone(),
                    table: table_name.clone(),
                });
            }
        }
    }
    out
}

fn table_changes(store: &str, table: &str, was: &Table, now: &Table, out: &mut Vec<Change>) {
    let at = |kind: fn(String, String, String) -> Change, name: &str| {
        kind(store.to_string(), table.to_string(), name.to_string())
    };
    if was.retired != now.retired {
        let (store, table) = (store.to_string(), table.to_string());
        out.push(if now.retired {
            Change::RetireTable { store, table }
        } else {
            Change::ReviveTable { store, table }
        });
    }
    for (name, column) in &now.columns {
        match was.columns.get(name) {
            None => out.push(at(add_column, name)),
            Some(old) if old != column => out.push(at(alter_column, name)),
            Some(_) => {}
        }
    }
    for name in was.columns.keys() {
        if !now.columns.contains_key(name) {
            out.push(at(remove_column, name));
        }
    }
    keyed(&was.unique, &now.unique, |name, added| {
        out.push(at(if added { add_unique } else { drop_unique }, name));
    });
    keyed(&was.foreign_keys, &now.foreign_keys, |name, added| {
        out.push(at(if added { add_foreign } else { drop_foreign }, name));
    });
    keyed_by(
        &was.indexes,
        &now.indexes,
        Index::builds_same,
        |name, added| {
            out.push(at(if added { add_index } else { drop_index }, name));
        },
    );
    // A rule's check that waits for the next migration is in no
    // database yet (chunk Q14).
    let made = |checks: &BTreeMap<String, Check>| -> BTreeMap<String, Check> {
        checks
            .iter()
            .filter(|(_, check)| !check.rule.as_ref().is_some_and(|rule| rule.waiting))
            .map(|(name, check)| (name.clone(), check.clone()))
            .collect()
    };
    keyed(&made(&was.checks), &made(&now.checks), |name, added| {
        out.push(at(if added { add_check } else { drop_check }, name));
    });
    if was.hypertable != now.hypertable || was.primary_key != now.primary_key {
        out.push(Change::TimeSeries {
            store: store.to_string(),
            table: table.to_string(),
        });
    }
}

/// Calls `found(name, false)` for each entry gone or changed, then
/// `found(name, true)` for each new or changed one: a changed constraint
/// is dropped and made again.
fn keyed<T: PartialEq>(
    was: &BTreeMap<String, T>,
    now: &BTreeMap<String, T>,
    found: impl FnMut(&str, bool),
) {
    keyed_by(was, now, |a: &T, b: &T| a == b, found);
}

/// [`keyed`], with `same` saying whether two entries are one.
fn keyed_by<T>(
    was: &BTreeMap<String, T>,
    now: &BTreeMap<String, T>,
    same: impl Fn(&T, &T) -> bool,
    mut found: impl FnMut(&str, bool),
) {
    for (name, old) in was {
        if !now.get(name).is_some_and(|new| same(old, new)) {
            found(name, false);
        }
    }
    for (name, new) in now {
        if !was.get(name).is_some_and(|old| same(old, new)) {
            found(name, true);
        }
    }
}

fn add_column(store: String, table: String, column: String) -> Change {
    Change::AddColumn {
        store,
        table,
        column,
    }
}
fn remove_column(store: String, table: String, column: String) -> Change {
    Change::RemoveColumn {
        store,
        table,
        column,
    }
}
fn alter_column(store: String, table: String, column: String) -> Change {
    Change::AlterColumn {
        store,
        table,
        column,
    }
}
fn add_unique(store: String, table: String, name: String) -> Change {
    Change::AddUnique { store, table, name }
}
fn drop_unique(store: String, table: String, name: String) -> Change {
    Change::DropUnique { store, table, name }
}
fn add_foreign(store: String, table: String, name: String) -> Change {
    Change::AddForeignKey { store, table, name }
}
fn drop_foreign(store: String, table: String, name: String) -> Change {
    Change::DropForeignKey { store, table, name }
}
fn add_index(store: String, table: String, name: String) -> Change {
    Change::AddIndex { store, table, name }
}
fn drop_index(store: String, table: String, name: String) -> Change {
    Change::DropIndex { store, table, name }
}
fn add_check(store: String, table: String, name: String) -> Change {
    Change::AddCheck { store, table, name }
}
fn drop_check(store: String, table: String, name: String) -> Change {
    Change::DropCheck { store, table, name }
}

impl Change {
    /// The store and table it is about.
    pub fn table(&self) -> (&str, Option<&str>) {
        match self {
            Change::AddStore { store } => (store, None),
            Change::AddTable { store, table }
            | Change::DropTable { store, table }
            | Change::RetireTable { store, table }
            | Change::ReviveTable { store, table }
            | Change::AddColumn { store, table, .. }
            | Change::RemoveColumn { store, table, .. }
            | Change::AlterColumn { store, table, .. }
            | Change::AddUnique { store, table, .. }
            | Change::DropUnique { store, table, .. }
            | Change::AddForeignKey { store, table, .. }
            | Change::DropForeignKey { store, table, .. }
            | Change::AddIndex { store, table, .. }
            | Change::DropIndex { store, table, .. }
            | Change::AddCheck { store, table, .. }
            | Change::DropCheck { store, table, .. }
            | Change::TimeSeries { store, table } => (store, Some(table)),
        }
    }

    /// What changed, as a person reads it: `new field \`Todo.priority\``.
    /// `before` and `after` are the schemas it was found between.
    pub fn describe(&self, before: &Schema, after: &Schema) -> String {
        let table = |schema: &Schema, store: &str, table: &str| {
            schema
                .stores
                .get(store)
                .and_then(|s| s.tables.get(table))
                .cloned()
        };
        let holds = |store: &str, name: &str| {
            table(after, store, name)
                .or_else(|| table(before, store, name))
                .map_or_else(|| format!("table `{name}`"), |t| t.holds.to_string())
        };
        let field = |store: &str, name: &str, column: &str| {
            let found = table(after, store, name).or_else(|| table(before, store, name));
            match found {
                Some(Table {
                    holds: Holds::Entity(entity),
                    columns,
                    ..
                }) => {
                    let field = columns
                        .get(column)
                        .and_then(|c| c.field.clone())
                        .or_else(|| {
                            table(before, store, name)
                                .and_then(|t| t.columns.get(column).and_then(|c| c.field.clone()))
                        })
                        .unwrap_or_else(|| column.to_string());
                    format!("field `{entity}.{field}`")
                }
                Some(t) => format!("column `{column}` of the {}", t.holds),
                None => format!("column `{name}.{column}`"),
            }
        };
        // A field moved to new columns, since its column's type changes
        // other than by widening (area 5; chunk Q3b).
        let converted = |store: &str, name: &str, column: &str| {
            let (Some(was), Some(now)) = (table(before, store, name), table(after, store, name))
            else {
                return false;
            };
            now.columns
                .get(column)
                .and_then(|c| c.field.as_deref())
                .is_some_and(|field| crate::migration::retyped(&was, &now, field))
        };
        // An entity's searchable words (area 16, "Search"; chunk B12): the
        // one generated column, read as the search it is.
        let generated = |store: &str, name: &str, column: &str| {
            [after, before].iter().find_map(|schema| {
                let found = table(schema, store, name)?;
                let column = found.columns.get(column)?;
                match (&found.holds, &column.generated) {
                    (Holds::Entity(entity), Some(_)) => Some(entity.clone()),
                    _ => None,
                }
            })
        };
        match self {
            Change::AddColumn {
                store,
                table,
                column,
            }
            | Change::RemoveColumn {
                store,
                table,
                column,
            }
            | Change::AlterColumn {
                store,
                table,
                column,
            } if generated(store, table, column).is_some() => {
                let entity = generated(store, table, column).unwrap_or_default();
                match self {
                    Change::AddColumn { .. } => format!("new search of `{entity}`"),
                    Change::RemoveColumn { .. } => format!("search of `{entity}` removed"),
                    _ => format!("search of `{entity}` changed"),
                }
            }
            Change::AddStore { store } => format!("new store `{store}`"),
            Change::AddTable { store, table } => format!("new {}", holds(store, table)),
            Change::DropTable { store, table } => format!("{} removed", holds(store, table)),
            Change::RetireTable { store, table } => {
                match self::table(before, store, table).map(|t| &t.holds) {
                    Some(Holds::Entity(entity)) => match after.live_store_of(entity) {
                        Some(to) if to != store => {
                            format!("entity `{entity}` moved from store `{store}` to `{to}`")
                        }
                        _ => format!("entity `{entity}` removed"),
                    },
                    _ => format!("{} removed", holds(store, table)),
                }
            }
            Change::ReviveTable { table, .. } => format!("retired table `{table}` comes back"),
            Change::AddColumn {
                store,
                table,
                column,
            }
            | Change::AlterColumn {
                store,
                table,
                column,
            } if converted(store, table, column) => {
                format!("{} changes type", field(store, table, column))
            }
            Change::AddColumn {
                store,
                table,
                column,
            } => format!("new {}", field(store, table, column)),
            Change::RemoveColumn {
                store,
                table,
                column,
            } => format!("{} removed", field(store, table, column)),
            Change::AlterColumn {
                store,
                table,
                column,
            } => {
                let retired = self::table(after, store, table)
                    .and_then(|t| t.columns.get(column))
                    .is_some_and(|c| c.retired);
                if retired {
                    format!("{} removed", field(store, table, column))
                } else {
                    format!("{} changed", field(store, table, column))
                }
            }
            Change::AddUnique { store, table, name }
            | Change::DropUnique { store, table, name } => {
                let rule = self::table(after, store, table)
                    .and_then(|t| t.unique.get(name).map(|u| u.rule.clone()))
                    .or_else(|| {
                        self::table(before, store, table)
                            .and_then(|t| t.unique.get(name).map(|u| u.rule.clone()))
                    })
                    .unwrap_or_else(|| name.clone());
                let verb = if matches!(self, Change::AddUnique { .. }) {
                    "new"
                } else {
                    "removed"
                };
                format!("{verb} unique rule `{rule}`")
            }
            Change::AddForeignKey { store, table, name }
            | Change::DropForeignKey { store, table, name } => {
                let verb = if matches!(self, Change::AddForeignKey { .. }) {
                    "new"
                } else {
                    "removed"
                };
                format!("{verb} reference `{name}` on {}", holds(store, table))
            }
            Change::AddIndex { store, table, name } | Change::DropIndex { store, table, name } => {
                let reason = self::table(after, store, table)
                    .and_then(|t| t.indexes.get(name).map(|i| i.reason.clone()))
                    .or_else(|| {
                        self::table(before, store, table)
                            .and_then(|t| t.indexes.get(name).map(|i| i.reason.clone()))
                    })
                    .unwrap_or_else(|| format!("index {name}"));
                let verb = if matches!(self, Change::AddIndex { .. }) {
                    "new"
                } else {
                    "removed"
                };
                match reason.split_once(' ') {
                    Some(("query", what)) => format!("{verb} index for query `{what}`"),
                    Some(("reference", what)) => format!("{verb} index on reference `{what}`"),
                    Some(("time", what)) => format!("{verb} index on time `{what}`"),
                    Some((kind, what)) => format!("{verb} {kind} `{what}`"),
                    None => format!("{verb} {reason}"),
                }
            }
            Change::AddCheck { store, table, name } | Change::DropCheck { store, table, name } => {
                let check = self::table(after, store, table)
                    .and_then(|t| t.checks.get(name).cloned())
                    .or_else(|| {
                        self::table(before, store, table).and_then(|t| t.checks.get(name).cloned())
                    });
                let verb = if matches!(self, Change::AddCheck { .. }) {
                    "new"
                } else {
                    "removed"
                };
                match check {
                    // An entity's rule (chunk Q14).
                    Some(Check {
                        rule: Some(rule), ..
                    }) => format!(
                        "{verb} check that `{}` keeps its rule `{}`",
                        self::table(after, store, table)
                            .or_else(|| self::table(before, store, table))
                            .map_or_else(
                                || table.clone(),
                                |t| match &t.holds {
                                    Holds::Entity(entity) | Holds::System(entity) => entity.clone(),
                                }
                            ),
                        rule.name
                    ),
                    // A field's rules (chunk Q3c).
                    Some(check) if check.rules.is_some() => format!(
                        "{verb} check that `{}` keeps {}",
                        check.column,
                        check.written()
                    ),
                    Some(check) if check.geography => format!(
                        "{verb} check that `{}` is {} in WGS84",
                        check.column,
                        check
                            .values
                            .iter()
                            .map(|v| format!("`{v}`"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ),
                    Some(check) => format!(
                        "{verb} check that `{}` is {}",
                        check.column,
                        check
                            .values
                            .iter()
                            .map(|v| format!("`{v}`"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ),
                    None => format!("{verb} check `{name}`"),
                }
            }
            // A time series (chunk TS1): made, changed or removed.
            Change::TimeSeries { store, table } => {
                let was = self::table(before, store, table).and_then(|t| t.hypertable.clone());
                let now = self::table(after, store, table).and_then(|t| t.hypertable.clone());
                let what = holds(store, table);
                match (was, now) {
                    (None, Some(now)) => format!(
                        "{what} kept as a time series by `{}`, a partition each {}",
                        now.time, now.partition
                    ),
                    (Some(_), None) => format!("{what} no longer kept as a time series"),
                    (Some(was), Some(now)) if was.time != now.time => format!(
                        "{what} kept as a time series by `{}` instead of `{}`",
                        now.time, was.time
                    ),
                    (Some(_), Some(now)) => {
                        format!("{what}'s time series partitioned each {}", now.partition)
                    }
                    (None, None) => format!("{what}'s primary key changes"),
                }
            }
        }
    }
}

fn table<'s>(schema: &'s Schema, store: &str, name: &str) -> Option<&'s Table> {
    schema.stores.get(store).and_then(|s| s.tables.get(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(extra: bool) -> Schema {
        let mut columns = BTreeMap::new();
        columns.insert(
            "id".to_string(),
            Column {
                position: 0,
                field: Some("id".into()),
                sql_type: "uuid".into(),
                nullable: false,
                retired: false,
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
        if extra {
            columns.insert(
                "due_at".to_string(),
                Column {
                    position: 1,
                    field: Some("due_at".into()),
                    sql_type: "timestamptz(3)".into(),
                    nullable: true,
                    retired: false,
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
        let table = Table {
            holds: Holds::Entity("Todo".into()),
            hypertable: None,
            retired: false,
            columns,
            primary_key: Key {
                name: "todo_pkey".into(),
                columns: vec!["id".into()],
            },
            unique: BTreeMap::new(),
            foreign_keys: BTreeMap::new(),
            indexes: BTreeMap::new(),
            checks: BTreeMap::new(),
        };
        let mut store = Store {
            driver: "postgres".into(),
            tables: BTreeMap::new(),
        };
        store.tables.insert("todo".into(), table);
        let mut schema = Schema::default();
        schema.stores.insert("main".into(), store);
        schema
    }

    #[test]
    fn a_snapshot_reads_back_as_written_and_only_in_canonical_form() {
        let schema = todo(true);
        let document = schema.to_document();
        assert_eq!(Schema::read(&document), Ok(schema));
        assert!(Schema::read(&document.replace("  ", "    ")).is_err());
        assert!(Schema::read("{\"format\": 2, \"stores\": {}}\n").is_err());
    }

    #[test]
    fn a_tuned_half_precision_index_reads_back_as_written() {
        // Area 21, "The index" (chunk 5.5v1c): its cast and its storage
        // parameters, in the order written.
        let mut schema = todo(true);
        let table = schema
            .stores
            .get_mut("main")
            .and_then(|store| store.tables.get_mut("todo"))
            .expect("the table");
        table.indexes.insert(
            "todo_meaning_idx".into(),
            Index {
                expression: None,
                columns: vec!["meaning".into()],
                reason: "index Todo.by_meaning".into(),
                predicate: None,
                collate: Vec::new(),
                digest: Vec::new(),
                method: Some(IndexMethod {
                    name: "hnsw".into(),
                    operator_class: "halfvec_cosine_ops".into(),
                    cast: Some("halfvec(3072)".into()),
                    with: vec![("m".into(), 24), ("ef_construction".into(), 128)],
                }),
            },
        );
        let document = schema.to_document();
        assert!(document.contains("\"with\": [\n"), "{document}");
        assert_eq!(Schema::read(&document), Ok(schema));
    }

    #[test]
    fn an_indexs_reason_is_never_a_change() {
        // Chunk 5.9d: only what defines an index is compared.
        let index = |reason: &str, columns: &[&str]| Index {
            columns: columns.iter().map(|c| c.to_string()).collect(),
            expression: None,
            reason: reason.into(),
            predicate: None,
            collate: vec!["title".into()],
            digest: Vec::new(),
            method: None,
        };
        let with = |index: Index| {
            let mut schema = todo(true);
            schema
                .stores
                .get_mut("main")
                .and_then(|store| store.tables.get_mut("todo"))
                .expect("the table")
                .indexes
                .insert("todo_title_id_sorted_idx".into(), index);
            schema
        };
        let before = with(index("query by_title", &["title", "id"]));
        let after = with(index("query a_by_title", &["title", "id"]));
        assert_eq!(changes(&before, &after), Vec::new());
        assert!(before.same_but_deferred(&after));
        assert_ne!(before, after, "the reason is still recorded");
        let other = with(index("query by_title", &["title", "due_at"]));
        assert_eq!(changes(&before, &other).len(), 2, "dropped and made again");
        assert!(!before.same_but_deferred(&other));
    }

    #[test]
    fn changes_name_what_a_person_would() {
        let before = todo(false);
        let after = todo(true);
        let found = changes(&before, &after);
        assert_eq!(
            found,
            vec![Change::AddColumn {
                store: "main".into(),
                table: "todo".into(),
                column: "due_at".into(),
            }]
        );
        assert_eq!(
            found[0].describe(&before, &after),
            "new field `Todo.due_at`"
        );
        let gone = changes(&after, &before);
        assert_eq!(
            gone[0].describe(&after, &before),
            "field `Todo.due_at` removed"
        );
        let fresh = changes(&Schema::default(), &before);
        assert_eq!(fresh.len(), 2);
        assert_eq!(
            fresh[1].describe(&Schema::default(), &before),
            "new entity `Todo`"
        );
    }

    #[test]
    fn long_names_are_cut_with_a_digest() {
        assert_eq!(
            object_name(&["todo", "owner_id"], "fkey"),
            "todo_owner_id_fkey"
        );
        let long = "a".repeat(70);
        let cut = object_name(&[&long, "b"], "key");
        assert!(cut.len() <= MAX_NAME && cut.ends_with("_key"));
        assert_ne!(cut, object_name(&[&long, "c"], "key"));
    }
}
