//! Migrations as `jadpo check` sees them (area 5, "Migrations"; area 18):
//! each folder under `database/migrations/` holds the whole schema at that
//! point (`snapshot.json`), the SQL that got there (`postgres.sql`), and
//! `changes.jadpo` when a change needed a person's decision. `jadpo check`
//! fails while the entities and the latest snapshot disagree, naming what
//! changed and the command to run, and while the latest migration waits
//! for a decision or its SQL doesn't hold the decisions yet.
//!
//! What a migration needs and the SQL it gets are worked out in
//! `jadpo_graph::migration`, from the schemas alone, so `jadpo check` and
//! `jadpo migrate new` agree on them.

use std::collections::BTreeMap;
use std::sync::Arc;

use jadpo_db::{Db, File, Layout, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::migration::{
    Decided, Needed, NeededKind, decisions_needed, migration_sql, next_snapshot,
    unexplained_removals,
};
use jadpo_graph::schema::{self, Change, Holds, Schema};
use jadpo_std::{Builtin, EntityChange, FieldChange, Num};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr};

use super::{DataModel, data_model};
use crate::lookups::{Lookup, Name};
use crate::tree::{self, file_span, node_span};
use crate::types::{Const, Def, Ty, TypeView};

/// Where migrations live.
pub const FOLDER: &str = "database/migrations";

/// One migration folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    /// `20261020T1400_add_priority`.
    pub name: String,
    /// Its snapshot, or why it can't be read; `None` when it is missing.
    pub snapshot: Option<Result<Schema, String>>,
    /// Its `postgres.sql`, or why it can't be read.
    pub sql: Option<Result<String, String>>,
    /// Its `sqlite.sql`, for its stores on D1 (chunk Q20), or why it
    /// can't be read.
    pub sqlite: Option<Result<String, String>>,
    /// Whether it has a `changes.jadpo`.
    pub changes: bool,
}

impl Migration {
    pub fn folder(&self) -> String {
        format!("{FOLDER}/{}", self.name)
    }

    pub fn snapshot_path(&self) -> String {
        format!("{FOLDER}/{}/snapshot.json", self.name)
    }

    pub fn sql_path(&self) -> String {
        format!("{FOLDER}/{}/postgres.sql", self.name)
    }

    pub fn sqlite_path(&self) -> String {
        format!("{FOLDER}/{}/sqlite.sql", self.name)
    }

    pub fn changes_path(&self) -> String {
        format!("{FOLDER}/{}/changes.jadpo", self.name)
    }

    /// Its snapshot, when it could be read.
    pub fn schema(&self) -> Option<&Schema> {
        self.snapshot.as_ref().and_then(|s| s.as_ref().ok())
    }
}

/// Every migration, in the order they apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Migrations {
    pub list: Vec<Migration>,
}

impl Migrations {
    /// The latest migration's schema; empty before the first.
    pub fn latest_schema(&self) -> &Schema {
        self.list
            .last()
            .and_then(Migration::schema)
            .unwrap_or(&NOTHING_STORED)
    }

    /// The schema before the latest migration: the one it migrates from.
    pub fn before_latest(&self) -> &Schema {
        self.list
            .len()
            .checked_sub(2)
            .and_then(|at| self.list.get(at))
            .and_then(Migration::schema)
            .unwrap_or(&NOTHING_STORED)
    }
}

/// The schema of a project before its first migration.
static NOTHING_STORED: std::sync::LazyLock<Schema> = std::sync::LazyLock::new(Schema::default);

/// Whether a folder name is a timestamp and a purpose:
/// `20261020T1400_add_priority`.
pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 14
        && bytes[..8].iter().all(u8::is_ascii_digit)
        && bytes[8] == b'T'
        && bytes[9..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b'_'
        && crate::case::is_lower_snake(&name[14..])
}

/// The project's migrations, from its records and `changes.jadpo` files.
#[salsa::tracked(returns(ref))]
pub fn migrations(db: &dyn Db, project: Project) -> Arc<Migrations> {
    let mut folders: BTreeMap<String, Migration> = BTreeMap::new();
    fn folder<'f>(folders: &'f mut BTreeMap<String, Migration>, name: &str) -> &'f mut Migration {
        folders
            .entry(name.to_string())
            .or_insert_with(|| Migration {
                name: name.to_string(),
                snapshot: None,
                sql: None,
                sqlite: None,
                changes: false,
            })
    }
    for record in project.records(db) {
        if let ["database", "migrations", name, file] =
            record.path.split('/').collect::<Vec<_>>().as_slice()
        {
            let migration = folder(&mut folders, name);
            if *file == "snapshot.json" {
                migration.snapshot = Some(record.text.clone().and_then(|text| Schema::read(&text)));
            } else if *file == "sqlite.sql" {
                migration.sqlite = Some(record.text.clone());
            } else {
                migration.sql = Some(record.text.clone());
            }
        }
    }
    for file in project.files(db) {
        if let ["database", "migrations", name, "changes.jadpo"] =
            file.path(db).split('/').collect::<Vec<_>>().as_slice()
        {
            folder(&mut folders, name).changes = true;
        }
    }
    Arc::new(Migrations {
        list: folders.into_values().collect(),
    })
}

/// One decision written in a `changes.jadpo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    /// `Todo.priority`.
    pub key: String,
    pub span: Span,
    pub value: DecisionValue,
    /// Where it is: its `migration`'s place among the file's declarations
    /// and its own among the migration's decisions, which name a computed
    /// backfill's body (chunk 5.6b).
    pub decl: u32,
    pub member: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionValue {
    /// `Todo.priority: {}`, as `jadpo migrate new` leaves it to fill in.
    Pending,
    Change(FieldChange),
    /// `Todo: EntityChange.retired`, about the whole entity (chunk V3).
    Entity(EntityChange),
    /// `backfill:`'s value, with where it is written.
    Backfill(Const, Span),
    /// Anything else: what it is, for the error.
    Invalid(String, Span),
}

/// The decisions a `changes.jadpo` holds, and the span of its `migration`
/// keyword, where a missing decision is reported.
pub fn read_decisions(path: &str, source: &ast::SourceFile) -> (Vec<Decision>, Span) {
    let mut out = Vec::new();
    let mut at = file_span(path);
    for (decl_index, decl) in source.decls().enumerate() {
        let Decl::SingletonDecl(singleton) = decl else {
            continue;
        };
        let Some(keyword) = singleton.keyword() else {
            continue;
        };
        if keyword.text() != "migration" {
            continue;
        }
        let range = keyword.text_range();
        at = Span::new(path, range.start().into(), range.end().into());
        let members = singleton
            .member_list()
            .into_iter()
            .flat_map(|list| list.member_items())
            .filter_map(|item| match item {
                ast::MemberItem::Member(member) => Some(member),
                _ => None,
            });
        for (member_index, member) in members.enumerate() {
            let Some(key) = member.member_key() else {
                continue;
            };
            let names: Vec<String> = key.names().filter_map(|n| tree::name_text(&n)).collect();
            let span = node_span(path, key.syntax());
            let block = member.block().or_else(|| match member.value() {
                Some(Expr::RecordExpr(record)) => record.member_list(),
                _ => None,
            });
            let value = match (block, member.value()) {
                (Some(block), _) => backfill(path, block, &span),
                (None, Some(value)) => {
                    let value_span = node_span(path, value.syntax());
                    match Const::from_expr(&value) {
                        Const::Path(p) if p.len() == 2 && p[0] == FieldChange::NAME => {
                            match FieldChange::from_name(&p[1]) {
                                Some(change) => DecisionValue::Change(change),
                                None => {
                                    DecisionValue::Invalid(format!("`{}`", p.join(".")), value_span)
                                }
                            }
                        }
                        Const::Path(p) if p.len() == 2 && p[0] == EntityChange::NAME => {
                            match EntityChange::from_name(&p[1]) {
                                Some(change) => DecisionValue::Entity(change),
                                None => {
                                    DecisionValue::Invalid(format!("`{}`", p.join(".")), value_span)
                                }
                            }
                        }
                        _ => DecisionValue::Invalid(
                            format!("`{}`", tree::written(value.syntax())),
                            value_span,
                        ),
                    }
                }
                (None, None) => DecisionValue::Pending,
            };
            out.push(Decision {
                key: names.join("."),
                span,
                value,
                decl: decl_index as u32,
                member: member_index as u32,
            });
        }
    }
    (out, at)
}

/// The decision at `index` among a migration's, when it is a backfill:
/// the entity and field it is about and its value (area 5, chunk 5.6b).
pub fn backfill_member(
    migration: &ast::SingletonDecl,
    index: usize,
) -> Option<(String, String, ast::Expr)> {
    if migration.keyword()?.text() != "migration" {
        return None;
    }
    let member = migration
        .member_list()?
        .member_items()
        .filter_map(|item| match item {
            ast::MemberItem::Member(member) => Some(member),
            _ => None,
        })
        .nth(index)?;
    let names: Vec<String> = member
        .member_key()?
        .names()
        .filter_map(|n| tree::name_text(&n))
        .collect();
    let [entity, field] = names.as_slice() else {
        return None;
    };
    let block = member.block().or_else(|| match member.value() {
        Some(Expr::RecordExpr(record)) => record.member_list(),
        _ => None,
    })?;
    let members = tree::members(Some(block));
    let [(name, value)] = members.as_slice() else {
        return None;
    };
    if tree::name_text(name).as_deref() != Some("backfill") {
        return None;
    }
    Some((entity.clone(), field.clone(), value.value()?))
}

/// The fields of `entity` the latest migration retires, each with the
/// built-in type its column holds: what that migration's computed
/// backfills may still read (area 5, "Computed backfills"). A retired
/// column of any other kind (an enum's text, a structured value) isn't
/// offered, since its type is no longer declared anywhere.
pub fn retired_fields(db: &dyn Db, project: Project, entity: &str) -> Vec<(String, Ty)> {
    let set = migrations(db, project);
    let (before, after) = (set.before_latest(), set.latest_schema());
    let mut out = Vec::new();
    for (store, tables) in &after.stores {
        for (name, table) in &tables.tables {
            if table.holds != Holds::Entity(entity.to_string()) {
                continue;
            }
            let was = before.stores.get(store).and_then(|s| s.tables.get(name));
            for (column, now) in &table.columns {
                let held = was.and_then(|t| t.columns.get(column));
                if !now.retired || held.is_none_or(|c| c.retired) {
                    continue;
                }
                let enum_text = now.allows.as_ref().is_some_and(|a| !a.values.is_empty());
                if let (Some(field), Some(prim), false) =
                    (&now.field, retired_type(&now.sql_type), enum_text)
                {
                    out.push((field.clone(), Ty::Prim(prim)));
                }
            }
        }
    }
    out
}

/// The fields of `entity` the latest migration refits, since what they
/// allow is less (chunk Q3), each with the built-in type its column holds,
/// as which its computed backfills read it: a stored value may break the
/// rules the field has now, so it isn't read as the field's type. `None`
/// for one held otherwise, an enum's variant among them, which isn't
/// offered, as a retired one isn't.
///
/// So is each field the latest migration converts, since its column's type
/// changes other than by widening (chunk Q3b), marked `true`: read as the
/// built-in type its old column holds, which may be `none` when that
/// column could be, and `None` for one held otherwise.
pub fn refitted_fields(
    db: &dyn Db,
    project: Project,
    entity: &str,
) -> Vec<(String, Option<Ty>, bool)> {
    let set = migrations(db, project);
    let (before, after) = (set.before_latest(), set.latest_schema());
    let mut out = Vec::new();
    for (store, tables) in &after.stores {
        for (name, table) in &tables.tables {
            if table.holds != Holds::Entity(entity.to_string()) {
                continue;
            }
            let was = before.stores.get(store).and_then(|s| s.tables.get(name));
            for field in converted(was, table) {
                let old: Vec<&schema::Column> = was
                    .map(|was| {
                        was.columns
                            .values()
                            .filter(|c| !c.retired && c.field.as_deref() == Some(field.as_str()))
                            .collect()
                    })
                    .unwrap_or_default();
                let ty = match old.as_slice() {
                    [column]
                        if column.allows.as_ref().is_none_or(|a| a.values.is_empty())
                            && !column.sealed =>
                    {
                        retired_type(&column.sql_type).map(|prim| {
                            if column.nullable {
                                Ty::Prim(prim).nullable()
                            } else {
                                Ty::Prim(prim)
                            }
                        })
                    }
                    _ => None,
                };
                out.push((field, ty, true));
            }
            for (column, now) in &table.columns {
                let Some(held) = was.and_then(|t| t.columns.get(column)) else {
                    continue;
                };
                if now.retired || held.retired || !jadpo_graph::migration::allows_less(held, now) {
                    continue;
                }
                let Some(field) = &now.field else {
                    continue;
                };
                let enum_text = now.allows.as_ref().is_some_and(|a| !a.values.is_empty());
                let ty = retired_type(&now.sql_type)
                    .filter(|_| !enum_text)
                    .map(Ty::Prim);
                if !out
                    .iter()
                    .any(|(known, ..): &(String, Option<Ty>, bool)| known == field)
                {
                    out.push((field.clone(), ty, false));
                }
            }
        }
    }
    out
}

/// The fields of `entity` the latest migration adds: what its computed
/// backfills may not read, since no stored record has a value for them
/// while the backfill runs (chunk 5.8b).
pub fn added_fields(db: &dyn Db, project: Project, entity: &str) -> Vec<String> {
    let set = migrations(db, project);
    let (before, after) = (set.before_latest(), set.latest_schema());
    let mut out = Vec::new();
    for (store, tables) in &after.stores {
        for (name, table) in &tables.tables {
            if table.holds != Holds::Entity(entity.to_string()) {
                continue;
            }
            let was = before.stores.get(store).and_then(|s| s.tables.get(name));
            let converted = converted(was, table);
            for (column, now) in &table.columns {
                if now.retired || was.is_some_and(|t| t.columns.contains_key(column)) {
                    continue;
                }
                // A converted field's new columns are filled from its old
                // ones, which the backfill reads (chunk Q3b).
                if now.field.as_ref().is_some_and(|f| converted.contains(f)) {
                    continue;
                }
                if let Some(field) = &now.field
                    && !out.contains(field)
                {
                    out.push(field.clone());
                }
            }
        }
    }
    out
}

/// The fields of a table, by born name, that a migration from `was` to
/// `now` moves to new columns, since a column's type changes other than
/// by widening (chunk Q3b).
fn converted(was: Option<&schema::Table>, now: &schema::Table) -> Vec<String> {
    let Some(was) = was else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for column in now.columns.values() {
        if let Some(field) = &column.field
            && !column.retired
            && !out.contains(field)
            && jadpo_graph::migration::retyped(was, now, field)
        {
            out.push(field.clone());
        }
    }
    out
}

/// The built-in type a column of `sql_type` holds, when it holds one.
fn retired_type(sql_type: &str) -> Option<Builtin> {
    Some(match sql_type.split('(').next()?.trim() {
        "boolean" => Builtin::Bool,
        "text" => Builtin::Text,
        "uuid" => Builtin::Uuid,
        "smallint" | "integer" | "bigint" => Builtin::Int,
        "numeric" => Builtin::Decimal,
        "timestamptz" => Builtin::Instant,
        "date" => Builtin::CalendarDate,
        _ => return None,
    })
}

fn backfill(path: &str, block: ast::MemberList, at: &Span) -> DecisionValue {
    let members = tree::members(Some(block));
    match members.as_slice() {
        [] => DecisionValue::Pending,
        [(name, member)] if tree::name_text(name).as_deref() == Some("backfill") => {
            match member.value() {
                Some(value) => DecisionValue::Backfill(
                    Const::from_expr(&value),
                    node_span(path, value.syntax()),
                ),
                None => DecisionValue::Pending,
            }
        }
        _ => DecisionValue::Invalid(
            "a block that isn't `{ backfill: <value> }`".into(),
            at.clone(),
        ),
    }
}

/// Why a backfill value doesn't fit a field of type `ty`, if it doesn't.
pub fn backfill_problem(lookup: &dyn TypeView, ty: &Ty, value: &Const) -> Option<String> {
    let structure = lookup.structure(ty);
    let rules: Vec<_> = lookup
        .rule_chain(ty)
        .into_iter()
        .map(|(_, r)| r.clone())
        .collect();
    // PostgreSQL text can't hold the NUL character, so a statement can't
    // either, and no parameter holding one is ever stored (chunk 5.5w3b).
    if matches!(value, Const::Str(text) if text.contains('\0')) {
        return Some("PostgreSQL text can't hold the NUL character".into());
    }
    match (&structure, value) {
        (Ty::Prim(prim), Const::Str(text)) if prim.representation() == Builtin::Text => {
            let length = text.chars().count() as u64;
            for rules in &rules {
                if rules.min_length.is_some_and(|min| length < min) {
                    return Some("it is shorter than the field's `min_length`".into());
                }
                if rules.max_length.is_some_and(|max| length > max) {
                    return Some("it is longer than the field's `max_length`".into());
                }
            }
            // A standard type held as text checks its own (an email
            // address), as any literal of it is checked.
            literal_problem(lookup, ty, value, *prim)
        }
        (Ty::Prim(Builtin::Uuid), Const::Str(text)) => {
            let shape = text.len() == 36
                && text.chars().enumerate().all(|(i, c)| {
                    matches!(i, 8 | 13 | 18 | 23) == (c == '-')
                        && (c == '-' || c.is_ascii_hexdigit())
                });
            (!shape).then(|| "it isn't a UUID".to_string())
        }
        (Ty::Prim(Builtin::Bool), Const::Bool(_)) => None,
        (Ty::Prim(prim @ (Builtin::Int | Builtin::Decimal)), Const::Number { value, .. }) => {
            if *prim == Builtin::Int && !value.fits_int() {
                return Some("an `Int` holds whole numbers".into());
            }
            for rules in &rules {
                if rules.min.is_some_and(|min| value.compare(min).is_lt()) {
                    return Some("it is below the field's `min`".into());
                }
                if rules.max.is_some_and(|max| value.compare(max).is_gt()) {
                    return Some("it is above the field's `max`".into());
                }
                if rules
                    .scale
                    .is_some_and(|scale| value.significant_places() > scale)
                {
                    return Some("it has more places than the field's `scale`".into());
                }
            }
            None
        }
        (Ty::Named(name), Const::Path(path)) => match lookup.def(name) {
            Some(Def::Enum { variants })
                if path.len() == 2
                    && &path[0] == name
                    && variants
                        .iter()
                        .any(|v| v.name == path[1] && v.fields.is_none()) =>
            {
                None
            }
            Some(Def::Enum { .. }) => Some(format!("it isn't a plain variant of `{name}`")),
            _ => Some(format!("a `{name}` can't be written as a literal here")),
        },
        // An amount of money has no literal: one is worked out, and fills
        // both its columns in Jadpo (area 19, "Storing money"; chunk Q18).
        (Ty::Prim(Builtin::Money), _) => Some(match money_example(lookup, ty) {
            Some(example) => {
                format!("an amount of money has no literal, so work one out, such as `{example}`")
            }
            None => "an amount of money has no literal, so work one out with `money.from_minor`, in the currency the records are in".into(),
        }),
        // Every other built-in type's literal (an instant or a date from
        // its text, a duration, a quantity, a percentage), checked as any
        // literal of it is (chunk 5.5w3b).
        (Ty::Prim(prim), value) if !matches!(value, Const::Path(_) | Const::Other) => {
            literal_problem(lookup, ty, value, *prim)
        }
        (Ty::Prim(prim), _) => Some(format!("it isn't a `{}` literal", prim.name())),
        (other, _) => Some(format!(
            "a `{other}` can't be backfilled with a literal yet"
        )),
    }
}

/// Why a literal doesn't fit a field of type `ty`, as the checker says of
/// any literal, if it doesn't.
fn literal_problem(lookup: &dyn TypeView, ty: &Ty, value: &Const, prim: Builtin) -> Option<String> {
    use crate::types::literal::{Problem, check};
    match check(lookup, ty, value) {
        Ok(()) => None,
        Err(Problem::Builtin(why)) => Some(format!("the value {why}")),
        Err(Problem::Broken(_, broken)) => Some(format!("the value {}", broken.why)),
        Err(_) => Some(format!("it isn't a `{}` literal", prim.name())),
    }
}

/// A backfill value as SQL, for `field`: decoded for its type and made the
/// value its column is given by the storage codec, exactly as the runtime
/// would bind it, then written as SQL text, since a migration's
/// `postgres.sql` takes no parameters (area 19, chunk 5.5w3b). `None` for a
/// value SQL text can't hold.
pub fn backfill_sql(field: &super::FieldModel, value: &Const) -> Option<String> {
    let value = match value {
        Const::Path(path) if path.len() == 2 => jadpo_sql::Value::Variant {
            ty: path[0].clone(),
            variant: path[1].clone(),
        },
        other => jadpo_sql::Value::Literal(other.literal()?),
    };
    jadpo_sql::value(&mut jadpo_sql::Fixed, &value, &field.column())
}

fn number_text(value: Num) -> String {
    let negative = value.mantissa < 0;
    let digits = value.mantissa.unsigned_abs().to_string();
    let scale = value.scale as usize;
    let text = if scale == 0 {
        digits
    } else if digits.len() > scale {
        format!(
            "{}.{}",
            &digits[..digits.len() - scale],
            &digits[digits.len() - scale..]
        )
    } else {
        format!("0.{}{digits}", "0".repeat(scale - digits.len()))
    };
    if negative { format!("-{text}") } else { text }
}

/// A value of a field's type to suggest for its backfill: the first plain
/// variant of an enum, `false`, the smallest number its rules allow, or a
/// text of the shortest length allowed; none for text held to a pattern or
/// a format, which no such text is sure to meet.
pub fn example_backfill(lookup: &dyn TypeView, ty: &Ty) -> Option<String> {
    let rules: Vec<_> = lookup
        .rule_chain(ty)
        .into_iter()
        .map(|(_, r)| r.clone())
        .collect();
    Some(match lookup.structure(ty) {
        Ty::Named(name) => match lookup.def(&name)? {
            Def::Enum { variants } => {
                let first = variants.iter().find(|v| v.fields.is_none())?;
                format!("{name}.{}", first.name)
            }
            _ => return None,
        },
        Ty::Prim(Builtin::Bool) => "false".into(),
        Ty::Prim(Builtin::Money) => return money_example(lookup, ty),
        Ty::Prim(Builtin::Int | Builtin::Decimal) => rules
            .iter()
            .find_map(|r| r.min)
            .map_or_else(|| "0".into(), number_text),
        Ty::Prim(prim) if prim.representation() == Builtin::Text => {
            if rules
                .iter()
                .any(|r| r.pattern.is_some() || r.format.is_some())
            {
                return None;
            }
            let min = rules.iter().find_map(|r| r.min_length).unwrap_or(0);
            format!("\"{}\"", "x".repeat(usize::try_from(min).unwrap_or(0)))
        }
        _ => return None,
    })
}

/// A computed backfill for an amount of money of type `ty`, for a type
/// that fixes its currency (area 19, "Storing money"; chunk Q18): the
/// amount nearest zero its bounds allow, in minor units, made a value of
/// the named type, `CakePrice(money.from_minor(0, Currency.gbp))`. `None`
/// where the type leaves the currency open, since only the records' own
/// currency would be right.
fn money_example(lookup: &dyn TypeView, ty: &Ty) -> Option<String> {
    let rules: Vec<_> = lookup
        .rule_chain(ty)
        .into_iter()
        .map(|(_, r)| r.clone())
        .collect();
    let currency = rules.iter().find_map(|r| r.currency)?;
    let variant = jadpo_std::money::variant(currency)?;
    let whole = |value: Num| (value.scale == 0).then_some(value.mantissa);
    let mut amount: i128 = 0;
    for rules in &rules {
        if let Some(min) = rules.min {
            amount = amount.max(whole(min)?);
        }
        if let Some(max) = rules.max {
            amount = amount.min(whole(max)?);
        }
    }
    let fits = rules.iter().all(|rules| {
        rules.min.and_then(whole).is_none_or(|min| amount >= min)
            && rules.max.and_then(whole).is_none_or(|max| amount <= max)
    });
    if !fits {
        return None;
    }
    let made = format!("money.from_minor({amount}, Currency.{variant})");
    Some(match ty.strip_nullable() {
        Ty::Named(name) => format!("{name}({made})"),
        _ => made,
    })
}

/// The type of field `entity.field` by born names, from the entities.
pub fn field_type<'m>(model: &'m DataModel, entity: &str, field: &str) -> Option<&'m Ty> {
    field_model(model, entity, field).map(|f| &f.ty)
}

/// Field `entity.field` by born names, from the entities.
pub fn field_model<'m>(
    model: &'m DataModel,
    entity: &str,
    field: &str,
) -> Option<&'m super::FieldModel> {
    model
        .entities
        .iter()
        .find(|e| e.born == entity)?
        .fields
        .iter()
        .find(|f| f.born == field)
}

/// What the decisions written in a migration's `changes.jadpo` decide:
/// each needed decision as SQL, and why one doesn't fit its change.
#[allow(missing_debug_implementations)]
pub struct Decide<'a> {
    pub db: &'a dyn Db,
    pub project: Project,
    pub lookup: &'a dyn TypeView,
    pub model: &'a DataModel,
    pub decisions: &'a [Decision],
    /// The `changes.jadpo` they are written in, whose computed backfills
    /// are checked as bodies (chunk 5.6b).
    pub file: Option<File>,
    /// The schema the migration starts from: the columns a computed
    /// backfill reads.
    pub before: &'a Schema,
}

/// A computed backfill checked (area 5, "Computed backfills"; chunk
/// 5.6b): what is wrong with it, and its SQL when nothing is and every
/// operation in it has a SQL form, or otherwise how `jadpo migrate apply`
/// works it out in Jadpo (chunk 5.6b2) when it can.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Computed {
    pub problems: Vec<Diagnostic>,
    pub sql: Option<String>,
    pub jadpo: Option<super::backfill::InJadpo>,
}

impl Decide<'_> {
    /// What a needed decision is, as SQL: `None` for one still to make,
    /// or that doesn't fit, or a computed backfill that can't run yet.
    pub fn decided(&self, need: &Needed) -> Option<Decided> {
        // A field `jadpo fix` swapped for a standard type, with no decision
        // written, is converted by its shape (chunk Q7).
        let Some(decision) = self
            .decisions
            .iter()
            .find(|d| d.key == need.key() && !matches!(d.value, DecisionValue::Pending))
        else {
            let plan = self.swap_plan(need)?;
            return Some(in_jadpo_decided(plan));
        };
        match (&decision.value, need.kind) {
            (
                DecisionValue::Backfill(value, _),
                NeededKind::Backfill | NeededKind::Unreadable | NeededKind::Refit,
            ) if self.is_computed(need, value) => {
                let computed = self.computed(decision, need)?;
                if !computed.problems.is_empty() {
                    return None;
                }
                match (computed.sql, computed.jadpo) {
                    (Some(sql), _) => Some(Decided::Computed(sql)),
                    (None, Some(jadpo)) => Some(in_jadpo_decided(jadpo)),
                    (None, None) => None,
                }
            }
            (DecisionValue::Backfill(value, _), NeededKind::Backfill | NeededKind::Refit) => {
                let field = field_model(self.model, &need.entity, &need.field)?;
                if backfill_problem(self.lookup, &field.ty, value).is_some() {
                    return None;
                }
                backfill_sql(field, value).map(Decided::Backfill)
            }
            (DecisionValue::Change(FieldChange::Retired), NeededKind::Retire)
            | (DecisionValue::Entity(EntityChange::Retired), NeededKind::RetireEntity) => {
                Some(Decided::Retired)
            }
            (DecisionValue::Change(FieldChange::Dropped), NeededKind::DropField)
            | (DecisionValue::Entity(EntityChange::Dropped), NeededKind::DropEntity) => {
                Some(Decided::Dropped)
            }
            _ => None,
        }
    }

    /// The conversion of a field whose type `jadpo fix` swapped for a
    /// standard one (area 19, "Swap to the standard type"; chunk Q7), and
    /// the old column it reads: a field moving to new columns whose old
    /// one held an object of the application's as JSON, and whose type
    /// now is a standard type held by its parts, every one of which the
    /// object's recorded fields give by the shape `type.standard_exists`
    /// matches (or by the part's own name, for a standard type with no
    /// shape, as a clash's own name gives). Since chunk Q19 also a field
    /// moving to new columns whose old one held text, and whose type now
    /// is a standard type with a text form, each value read whole by that
    /// type's own reader; and a structured field kept as JSON whose old
    /// shape holds such an object where its shape now holds the standard
    /// type, each converted in place. `None` for any other change, which
    /// needs its decision written.
    pub fn swapped(&self, need: &Needed) -> Option<(String, jadpo_std::migration::Swap)> {
        let inside = need.kind == NeededKind::Unreadable;
        if !inside && (need.kind != NeededKind::Backfill || !need.converts) {
            return None;
        }
        let table = self
            .before
            .stores
            .get(&need.store)?
            .tables
            .get(&need.table)?;
        let (column, held) = table.columns.iter().find(|(_, column)| {
            !column.retired && column.field.as_deref() == Some(need.field.as_str())
        })?;
        if inside {
            let was = held.allows.as_ref()?.json.as_ref()?;
            let field = field_model(self.model, &need.entity, &need.field)?;
            let now = field.allows.json.as_ref()?;
            return Some((column.clone(), swapped_inside(was, now)?));
        }
        if held.sql_type == "text" && held.allows.as_ref().is_none_or(|a| a.json.is_none()) {
            let field = field_model(self.model, &need.entity, &need.field)?;
            let entry = self.standard_of(&field.ty)?;
            entry.text?;
            return Some((
                column.clone(),
                jadpo_std::migration::Swap {
                    from: "Text".to_string(),
                    standard: entry.name.to_string(),
                    parts: Vec::new(),
                    held: jadpo_std::migration::Held::Text,
                },
            ));
        }
        if held.sql_type != "jsonb" {
            return None;
        }
        let reads = held.allows.as_ref()?.json.as_ref()?;
        let from = match &reads.shape {
            jadpo_graph::stored_json::Shape::Named(name) => name,
            jadpo_graph::stored_json::Shape::Optional(inner) => match &**inner {
                jadpo_graph::stored_json::Shape::Named(name) => name,
                _ => return None,
            },
            _ => return None,
        };
        let jadpo_graph::stored_json::Named::Object { fields, .. } = reads.types.get(from)? else {
            return None;
        };
        let field = field_model(self.model, &need.entity, &need.field)?;
        let entry = self.standard_of(&field.ty)?;
        let parts = recorded_parts(entry, fields, &reads.types)?;
        Some((
            column.clone(),
            jadpo_std::migration::Swap {
                from: from.clone(),
                standard: entry.name.to_string(),
                parts,
                held: jadpo_std::migration::Held::Object,
            },
        ))
    }

    /// The standard type a field's type is, `?` aside.
    fn standard_of(&self, ty: &Ty) -> Option<&'static jadpo_std::StandardType> {
        let name = match self.lookup.structure(ty) {
            Ty::Nullable(inner) => match self.lookup.structure(&inner) {
                Ty::Named(name) | Ty::Opaque(name, _) => name,
                Ty::Prim(builtin) => builtin.name().to_string(),
                _ => return None,
            },
            Ty::Named(name) | Ty::Opaque(name, _) => name,
            Ty::Prim(builtin) => builtin.name().to_string(),
            _ => return None,
        };
        jadpo_std::standard_type(&name)
    }

    /// How `jadpo migrate apply` converts a swapped field (chunk Q7), as a
    /// backfill in Jadpo with no code of its own: it reads the old column's
    /// JSON and writes the field's new columns through the storage codec.
    pub fn swap_plan(&self, need: &Needed) -> Option<super::backfill::InJadpo> {
        let (column, swap) = self.swapped(need)?;
        let entity = self.model.entities.iter().find(|e| e.born == need.entity)?;
        let field = field_model(self.model, &need.entity, &need.field)?;
        let write = field
            .columns()
            .iter()
            .map(|(_, sql_type)| jadpo_std::SqlType::of_column(sql_type))
            .collect::<Option<Vec<_>>>()?;
        if write.is_empty() {
            return None;
        }
        let mut reads = vec![super::backfill::Read {
            field: need.field.clone(),
            columns: vec![column],
            decode: vec![jadpo_std::read::Column::Text],
            name: None,
        }];
        let rules = self.held_rules(need, &mut reads)?;
        Some(super::backfill::InJadpo {
            body: Arc::new(jadpo_graph::body::Body::default()),
            reads,
            params: 1,
            rules,
            write,
            scale: field.scale,
            fills: (entity.name.clone(), field.name.clone()),
            code: held_code(swap_digest(&swap), &self.rules_reading(need)),
            refits: None,
            stored: Vec::new(),
            swap: Some(swap),
        })
    }

    /// Why the decision written about `need` doesn't fit its change, when
    /// one is written and doesn't: what `jadpo migrate new` shows beside
    /// it. A computed backfill's own problems are `jadpo check`'s.
    pub fn misfit(&self, need: &Needed) -> Option<String> {
        let decision = self.decisions.iter().find(|d| d.key == need.key())?;
        if matches!(decision.value, DecisionValue::Pending) {
            return None;
        }
        if let DecisionValue::Backfill(value, _) = &decision.value
            && self.is_computed(need, value)
        {
            return None;
        }
        misfit(self.lookup, self.model, need, decision).map(|(_, why)| why)
    }

    /// Whether a backfill's value is worked out from each row rather than
    /// written out: anything but a literal or an enum's variant
    /// (`Priority.normal`), which a backfill has given since chunk 3.1.
    pub fn is_computed(&self, need: &Needed, value: &Const) -> bool {
        // A structured value stored as JSON is written through the route
        // codec, so even a literal or a variant is worked out in Jadpo
        // (chunk 5.9c).
        if field_model(self.model, &need.entity, &need.field).is_some_and(|f| f.json.is_some()) {
            return true;
        }
        // Only Jadpo finds the stored values a new pattern refuses, so even
        // a literal replacing them is written back from Jadpo (chunk Q3).
        // And only Jadpo holds a record to every rule across its entity's
        // fields, so a value written out for a field one reads is too
        // (chunk Q18).
        if need.in_jadpo || !self.rules_reading(need).is_empty() {
            return true;
        }
        match value {
            Const::Other => true,
            Const::Path(path) => {
                !(path.len() == 2
                    && path[0] != need.entity
                    && (matches!(self.lookup.def(&path[0]), Some(Def::Enum { .. }))
                        || jadpo_std::standard_type(&path[0]).is_some_and(|entry| {
                            matches!(entry.holds, jadpo_std::standard::Holds::Enum(_))
                        })))
            }
            _ => false,
        }
    }

    /// A computed backfill checked as a body, and its SQL.
    pub fn computed(&self, decision: &Decision, need: &Needed) -> Option<Computed> {
        let file = self.file?;
        let callable =
            crate::types::Callable::new(self.db, file, decision.decl, Some(decision.member));
        let checked = crate::types::typed_body(self.db, self.project, callable);
        let mut problems: Vec<Diagnostic> = checked.problems.clone();
        problems.extend(checked.deferred.iter().map(|(_, problem)| problem.clone()));
        // A setting read through a function it calls, which `jadpo migrate
        // apply` has none of (chunk 5.8b).
        let path = file.path(self.db);
        for (at, function, setting) in
            super::backfill::settings_reached(self.db, self.project, &checked.body)
        {
            let site = checked.body.site(at);
            let entity = &need.entity;
            problems.push(
                super::backfill::outside_row(
                    &need.key(),
                    &setting,
                    Span::new(path.clone(), site.start, site.end),
                    &format!("reads a setting, through `{function}`"),
                )
                .reason(format!(
                    "A backfill gives each `{entity}` record the value its own fields give, whenever and wherever the migration runs, and `{function}` reads `{setting}`, which each deployment sets for itself."
                ))
                .next(format!(
                    "Work the value out without `{setting}`: from `{entity}`'s own fields, or a constant"
                )),
            );
        }
        if !problems.is_empty() {
            return Some(Computed {
                problems,
                sql: None,
                jadpo: None,
            });
        }
        let columns: BTreeMap<String, String> = self
            .before
            .stores
            .get(&need.store)
            .and_then(|store| store.tables.get(&need.table))
            .map(|table| {
                // A field's live column, not one an earlier conversion
                // retired (chunk Q3b).
                let mut out = BTreeMap::new();
                for (column, def) in &table.columns {
                    if let Some(field) = &def.field
                        && (!def.retired || !out.contains_key(field))
                    {
                        out.insert(field.clone(), column.clone());
                    }
                }
                out
            })
            .unwrap_or_default();
        let scale = field_model(self.model, &need.entity, &need.field).and_then(|f| f.scale);
        let row = super::backfill::Row {
            table: &need.table,
            columns: &columns,
        };
        // A structured value has no SQL form: its JSON is the route
        // codec's, written in Jadpo (chunk 5.9c).
        let json =
            field_model(self.model, &need.entity, &need.field).is_some_and(|f| f.json.is_some());
        // A field a rule across the entity's fields reads is filled in
        // Jadpo, which holds each record to the rule first (chunk Q18).
        let held = !self.rules_reading(need).is_empty();
        // A store on D1 runs no SQL form, which is PostgreSQL's (area 19):
        // its backfills are worked out in Jadpo (chunk Q20d).
        let d1 = self
            .before
            .stores
            .get(&need.store)
            .is_some_and(jadpo_graph::sqlite::is_sqlite);
        let sql = (!json && !need.in_jadpo && !held && !d1)
            .then(|| super::backfill::sql(self.db, self.project, &checked.body, &row, scale))
            .flatten();
        let jadpo = match sql {
            Some(_) => None,
            None => self.in_jadpo(need, &checked.body, &columns, scale),
        };
        Some(Computed {
            problems: Vec::new(),
            sql,
            jadpo,
        })
    }

    /// The rules across the entity's fields that read the field `need`
    /// fills (area 5, "Rules across an entity's fields"; chunk Q18): every
    /// write keeps each rule over the fields it writes, a backfill's
    /// included.
    pub fn rules_reading(&self, need: &Needed) -> Vec<&super::entity_rules::RuleModel> {
        let Some(entity) = self.model.entities.iter().find(|e| e.born == need.entity) else {
            return Vec::new();
        };
        let Some(field) = entity.fields.iter().find(|f| f.born == need.field) else {
            return Vec::new();
        };
        entity
            .rules
            .iter()
            .filter(|rule| rule.reads.contains(&field.name))
            .collect()
    }

    /// Each rule that reads the field `need` fills, with where each of the
    /// entity's fields comes from for it (chunk Q18): the value worked out,
    /// or a stored field the batch reads, added to `reads` after what the
    /// backfill itself reads unless it reads that field already, by the
    /// columns that hold it now. `None` when one can't be read, a sealed
    /// value or a vector, as a backfill can't read one.
    fn held_rules(
        &self,
        need: &Needed,
        reads: &mut Vec<super::backfill::Read>,
    ) -> Option<Vec<super::backfill::HeldTo>> {
        use jadpo_std::migration::RuleField;
        let rules = self.rules_reading(need);
        if rules.is_empty() {
            return Some(Vec::new());
        }
        let entity = self.model.entities.iter().find(|e| e.born == need.entity)?;
        // Each field's columns before the migration, by born name.
        let before: BTreeMap<String, Vec<String>> = self
            .before
            .stores
            .get(&need.store)
            .and_then(|store| store.tables.get(&need.table))
            .map(|table| {
                let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for (column, def) in table.ordered() {
                    if let Some(field) = &def.field
                        && !def.retired
                    {
                        out.entry(field.clone()).or_default().push(column.clone());
                    }
                }
                out
            })
            .unwrap_or_default();
        let refitted: Vec<String> = refitted_fields(self.db, self.project, &need.entity)
            .into_iter()
            .filter(|(_, _, converted)| !converted)
            .map(|(field, ..)| field)
            .collect();
        let mut out = Vec::new();
        for rule in rules {
            let mut fields = Vec::with_capacity(entity.fields.len());
            for field in &entity.fields {
                if field.born == need.field {
                    fields.push(RuleField::Written);
                    continue;
                }
                if !rule.reads.contains(&field.name) {
                    fields.push(RuleField::Unread);
                    continue;
                }
                let columns: Vec<String> = field.columns().into_iter().map(|(c, _)| c).collect();
                let refit = refitted.contains(&field.born);
                // A field this migration fills too: one added as required,
                // or moved to new columns.
                let was = before.get(&field.born);
                let filled = was != Some(&columns) && (!field.nullable || was.is_some());
                let known = reads.iter().position(|read| {
                    read.name.as_deref() == Some(field.name.as_str()) && read.columns == columns
                });
                let at = match known {
                    Some(at) if !refit => at,
                    _ => {
                        let decode = decode_columns(self.lookup, &entity.name, field)?;
                        if decode.len() != columns.len() {
                            return None;
                        }
                        reads.push(super::backfill::Read {
                            field: field.born.clone(),
                            columns,
                            decode,
                            name: Some(field.name.clone()),
                        });
                        reads.len() - 1
                    }
                };
                fields.push(RuleField::Read {
                    at: u32::try_from(at).ok()?,
                    filled,
                    refit,
                });
            }
            out.push(super::backfill::HeldTo {
                name: rule.name.clone(),
                fields,
            });
        }
        Some(out)
    }

    /// How `jadpo migrate apply` works out in Jadpo a computed backfill
    /// with no SQL form (chunk 5.6b2), whose typed body is `body` and which
    /// reads the row's `columns` (by born name): `None` when it reads or
    /// fills a sealed value or a vector. A structured value it fills is
    /// written through the route codec (chunk 5.9c), and a value held in
    /// several columns or as JSON is read and written as a query and a
    /// write do (chunk Q3b).
    fn in_jadpo(
        &self,
        need: &Needed,
        body: &jadpo_graph::body::Body,
        columns: &BTreeMap<String, String>,
        scale: Option<u32>,
    ) -> Option<super::backfill::InJadpo> {
        let entity = self.model.entities.iter().find(|e| e.born == need.entity)?;
        let field = field_model(self.model, &need.entity, &need.field)?;
        // A refit reads the field's own column too, checking each value
        // with the field's rules now (chunk Q3): one held in one column.
        let refits = match need.kind {
            NeededKind::Refit if field.json.is_none() => {
                Some(decode_column(self.lookup, &entity.name, field)?)
            }
            NeededKind::Refit => return None,
            _ => None,
        };
        let write = field
            .columns()
            .iter()
            .map(|(_, sql_type)| jadpo_std::SqlType::of_column(sql_type))
            .collect::<Option<Vec<_>>>()?;
        if write.is_empty()
            || (field.json.is_none() && decode_columns(self.lookup, &entity.name, field).is_none())
        {
            return None;
        }
        // Each field's columns before the migration, by born name.
        let held: BTreeMap<String, Vec<String>> = self
            .before
            .stores
            .get(&need.store)
            .and_then(|store| store.tables.get(&need.table))
            .map(|table| {
                let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for (column, def) in table.ordered() {
                    if let Some(field) = &def.field
                        && !def.retired
                    {
                        out.entry(field.clone()).or_default().push(column.clone());
                    }
                }
                out
            })
            .unwrap_or_default();
        let (function, names) = super::backfill::as_function(body);
        // A field retired or refitted is read as the built-in type its
        // column holds (chunk Q3).
        let mut retired = retired_fields(self.db, self.project, &need.entity);
        for (field, ty, _) in refitted_fields(self.db, self.project, &need.entity) {
            retired.push((field, ty.unwrap_or(Ty::Error)));
        }
        let mut reads = Vec::new();
        for name in names {
            let (decode, now, columns) = match retired.iter().find(|(field, _)| *field == name) {
                Some((_, Ty::Prim(builtin))) => (
                    vec![jadpo_std::read::Column::of_builtin(*builtin)?],
                    None,
                    vec![columns.get(&name)?.clone()],
                ),
                Some((_, Ty::Nullable(inner))) if matches!(**inner, Ty::Prim(_)) => {
                    let Ty::Prim(builtin) = **inner else {
                        return None;
                    };
                    (
                        vec![jadpo_std::read::Column::of_builtin(builtin)?],
                        None,
                        vec![columns.get(&name)?.clone()],
                    )
                }
                Some(_) => return None,
                None => {
                    let read = field_model(self.model, &need.entity, &name)?;
                    let decode = decode_columns(self.lookup, &entity.name, read)?;
                    let columns = held.get(&name)?.clone();
                    if columns.len() != decode.len() {
                        return None;
                    }
                    (decode, Some(read.name.clone()), columns)
                }
            };
            reads.push(super::backfill::Read {
                columns,
                field: name,
                decode,
                name: now,
            });
        }
        let params = reads.len();
        let rules = self.held_rules(need, &mut reads)?;
        let code = held_code(
            super::backfill::fingerprint(self.db, self.project, body),
            &self.rules_reading(need),
        );
        Some(super::backfill::InJadpo {
            body: Arc::new(function),
            reads,
            params,
            rules,
            write,
            scale,
            fills: (entity.name.clone(), field.name.clone()),
            code,
            refits,
            stored: field
                .born_variants
                .iter()
                .flatten()
                .map(|(_, stored)| stored.clone())
                .collect(),
            swap: None,
        })
    }
}

/// The digest `code` of what a backfill worked out in Jadpo runs, with
/// each rule it holds records to (chunk Q18): a rule changed since the
/// migration was written changes its SQL, as a change to the code does,
/// so a resumed backfill never holds some records to one condition and
/// the rest to another.
fn held_code(code: String, rules: &[&super::entity_rules::RuleModel]) -> String {
    if rules.is_empty() {
        return code;
    }
    let mut text = code;
    for rule in rules {
        text.push_str(&format!("\nrule {}: {}", rule.name, rule.written));
    }
    jadpo_graph::migration::section_digest(&text)
}

/// How the migration's SQL runs a backfill worked out in Jadpo: the
/// columns each batch reads, the digest of what it runs, and the rules
/// each record it would write is held to (chunk Q18).
fn in_jadpo_decided(plan: super::backfill::InJadpo) -> Decided {
    Decided::InJadpo {
        reads: plan
            .reads
            .iter()
            .flat_map(|read| read.columns.iter().cloned())
            .collect(),
        held: plan
            .rules
            .iter()
            .map(|rule| format!("{}.{}", plan.fills.0, rule.name))
            .collect(),
        code: plan.code,
    }
}

/// The digest of a swapped field's conversion (chunk Q7), standing for
/// the code a backfill in Jadpo would run: the toolchain's version, whose
/// runtime converts, and which part is read from which member.
pub fn swap_digest(swap: &jadpo_std::migration::Swap) -> String {
    let mut text = format!(
        "jadpo {}\nswap {} for {}",
        env!("CARGO_PKG_VERSION"),
        swap.from,
        swap.standard
    );
    for (part, member) in &swap.parts {
        text.push_str(&format!(
            "\n{part}: {}",
            member.as_deref().unwrap_or("none")
        ));
    }
    // Where the old column holds it (chunk Q19); a swap held as the object
    // itself keeps the digest chunk Q7 gave it.
    match &swap.held {
        jadpo_std::migration::Held::Object => {}
        jadpo_std::migration::Held::Text => text.push_str("\nheld as text"),
        jadpo_std::migration::Held::Inside { within, .. } => {
            text.push_str(&format!("\nheld inside {within:?}"));
        }
    }
    jadpo_graph::migration::section_digest(&text)
}

/// The swap inside a structured value kept as JSON (chunk Q19): where the
/// shape the snapshot before records (`was`) holds an application's object
/// and the shape now (`now`) holds, at the same place, a standard object
/// whose parts its recorded fields give (as [`recorded_parts`] matches
/// them). Walked through options, lists, sets, maps' values, objects'
/// members and enums' variants by the names they are stored under. `None`
/// when there is no such place, when two places hold different swaps, or
/// when the walk meets a type that holds itself, whose depth no walk of
/// the shapes can follow: such a value is checked and refused while one
/// doesn't read, as before.
fn swapped_inside(
    was: &jadpo_graph::stored_json::Reads,
    now: &jadpo_graph::stored_json::Reads,
) -> Option<jadpo_std::migration::Swap> {
    use jadpo_graph::stored_json::{Named, Shape};
    use jadpo_std::migration::{Held, Within};

    type Found = Option<(String, &'static str, Vec<(String, Option<String>)>)>;
    struct Walk<'r> {
        was: &'r jadpo_graph::stored_json::Reads,
        now: &'r jadpo_graph::stored_json::Reads,
        found: Found,
        mixed: bool,
        seen: Vec<(String, String)>,
        recursive: bool,
    }
    impl Walk<'_> {
        fn members(
            &mut self,
            was: &BTreeMap<String, Shape>,
            now: &BTreeMap<String, Shape>,
        ) -> Vec<(String, Within)> {
            let mut out = Vec::new();
            for (member, shape) in was {
                if let Some(then) = now.get(member)
                    && let Some(within) = self.shape(shape, then)
                {
                    out.push((member.clone(), within));
                }
            }
            out
        }

        fn shape(&mut self, was: &Shape, now: &Shape) -> Option<Within> {
            match (was, now) {
                (Shape::Optional(was), Shape::Optional(now)) => {
                    self.shape(was, now).map(|w| Within::Optional(Box::new(w)))
                }
                (Shape::List { item: was, .. }, Shape::List { item: now, .. }) => {
                    self.shape(was, now).map(|w| Within::Items(Box::new(w)))
                }
                (Shape::Map { value: was, .. }, Shape::Map { value: now, .. }) => {
                    self.shape(was, now).map(|w| Within::Values(Box::new(w)))
                }
                (Shape::Named(from), Shape::Value(scalar)) => {
                    let Some(Named::Object { fields, .. }) = self.was.types.get(from) else {
                        return None;
                    };
                    let entry = jadpo_std::standard_type(&scalar.ty)?;
                    let parts = recorded_parts(entry, fields, &self.was.types)?;
                    let swap = (from.clone(), entry.name, parts);
                    match &self.found {
                        Some(found) if *found != swap => self.mixed = true,
                        _ => self.found = Some(swap),
                    }
                    Some(Within::Here)
                }
                (Shape::Named(was), Shape::Named(now)) => {
                    let pair = (was.clone(), now.clone());
                    if self.seen.contains(&pair) {
                        self.recursive = true;
                        return None;
                    }
                    self.seen.push(pair);
                    let within = match (self.was.types.get(was), self.now.types.get(now)) {
                        (
                            Some(Named::Object { fields: was, .. }),
                            Some(Named::Object { fields: now, .. }),
                        ) => {
                            let members = self.members(was, now);
                            (!members.is_empty()).then_some(Within::Members(members))
                        }
                        (
                            Some(Named::Enum { variants: was }),
                            Some(Named::Enum { variants: now }),
                        ) => {
                            let mut out = Vec::new();
                            for (variant, fields) in was {
                                if let (Some(was), Some(Some(now))) = (fields, now.get(variant)) {
                                    let members = self.members(was, now);
                                    if !members.is_empty() {
                                        out.push((variant.clone(), members));
                                    }
                                }
                            }
                            (!out.is_empty()).then_some(Within::Variants(out))
                        }
                        _ => None,
                    };
                    self.seen.pop();
                    within
                }
                _ => None,
            }
        }
    }

    let mut walk = Walk {
        was,
        now,
        found: None,
        mixed: false,
        seen: Vec::new(),
        recursive: false,
    };
    let within = walk.shape(&was.shape, &now.shape)?;
    let (from, standard, parts) = walk.found.take()?;
    if walk.mixed || walk.recursive {
        return None;
    }
    Some(jadpo_std::migration::Swap {
        from,
        standard: standard.to_string(),
        parts,
        held: Held::Inside { within, number: 0 },
    })
}

/// Each part of the standard type `entry` with the member of a recorded
/// object (`fields`, by name) it is read from, when the object is the
/// standard type by its shape (area 19, "Packages use the standard
/// types"): every field matched once, built on what the part is, and
/// every part the type requires given (chunk Q7). A standard type with no
/// shape, which only a clash swaps, is matched by its parts' own names.
fn recorded_parts(
    entry: &'static jadpo_std::StandardType,
    fields: &BTreeMap<String, jadpo_graph::stored_json::Shape>,
    types: &BTreeMap<String, jadpo_graph::stored_json::Named>,
) -> Option<Vec<(String, Option<String>)>> {
    use jadpo_graph::stored_json::{Named, Shape};
    use jadpo_std::standard::{Holds, Part};
    let Holds::Object(parts) = entry.holds else {
        return None;
    };
    // What a recorded field is built on, when it is one value.
    let built_on = |shape: &Shape, on: &[Builtin]| -> bool {
        match shape {
            Shape::Value(scalar) => Builtin::from_name(&scalar.ty)
                .is_some_and(|b| on.contains(&b) || on.contains(&b.representation())),
            _ => false,
        }
    };
    let is_enum = |shape: &Shape| match shape {
        Shape::Named(name) => {
            matches!(types.get(name), Some(Named::Enum { variants }) if variants.values().all(Option::is_none))
        }
        Shape::Value(scalar) => jadpo_std::standard_type(&scalar.ty)
            .is_some_and(|entry| matches!(entry.holds, Holds::Enum(_))),
        _ => false,
    };
    let mut matched: Vec<(String, String)> = Vec::new();
    match entry.shape {
        Some(shape) => {
            for wanted in shape {
                let found = fields.iter().find(|(name, field)| {
                    wanted.names.contains(&name.as_str())
                        && wanted.list_of.is_none()
                        && (built_on(field, wanted.built_on) || (wanted.or_enum && is_enum(field)))
                        && !matched.iter().any(|(_, taken)| taken == *name)
                });
                match found {
                    Some((name, _)) => matched.push((wanted.names[0].to_string(), name.clone())),
                    None if wanted.optional => {}
                    None => return None,
                }
            }
        }
        None => {
            for (name, field) in fields {
                if !parts.iter().any(|(part, _)| part == name) || !matches!(field, Shape::Value(_))
                {
                    return None;
                }
                matched.push((name.clone(), name.clone()));
            }
        }
    }
    if matched.len() != fields.len() {
        return None;
    }
    let mut out = Vec::new();
    for (part, kind) in parts {
        let member = matched
            .iter()
            .find(|(standard, _)| standard == part)
            .map(|(_, member)| member.clone());
        if member.is_none() && !matches!(kind, Part::Optional(_)) {
            return None;
        }
        out.push((part.to_string(), member));
    }
    Some(out)
}

/// How a field's columns are read, as the plan reads them for a query
/// (chunk Q3b): its one column, a compound standard type's first column
/// and then its parts, or a value kept as JSON by the codec the plan
/// numbers for the field's type (`Json(0)` here); `None` for a sealed
/// value or a vector.
fn decode_columns(
    lookup: &dyn TypeView,
    entity: &str,
    field: &super::FieldModel,
) -> Option<Vec<jadpo_std::read::Column>> {
    use jadpo_std::read::Column;
    if field.sealed.is_some() || super::holds_vector(field) {
        return None;
    }
    if field.json.is_some() {
        return Some(vec![Column::Json(0)]);
    }
    if field.compound_entry().is_some() {
        let mut out = vec![Column::Compound {
            ty: field.compound_type(),
            may_be_none: field.nullable,
        }];
        out.extend((1..field.columns().len()).map(|_| Column::Part));
        return Some(out);
    }
    if let Some(geometry) = field.geometry {
        return Some(vec![Column::Geography(geometry.to_string())]);
    }
    decode_column(lookup, entity, field).map(|column| vec![column])
}

/// How a field's one column is read, as the plan reads it for a query:
/// `None` for a value held in several columns, as JSON or as a vector.
fn decode_column(
    lookup: &dyn TypeView,
    entity: &str,
    field: &super::FieldModel,
) -> Option<jadpo_std::read::Column> {
    if field.json.is_some()
        || field.compound.is_some()
        || field.range_item.is_some()
        || field.sealed.is_some()
    {
        return None;
    }
    if field
        .sql_type
        .as_deref()
        .is_some_and(|ty| ty.starts_with("vector"))
    {
        return None;
    }
    let ty = Ty::Field(entity.to_string(), vec![field.name.clone()]);
    if let Some(builtin) = lookup.representation(&ty) {
        return jadpo_std::read::Column::of_builtin(builtin);
    }
    match lookup.structure(&ty) {
        Ty::Named(name) => match lookup.def(&name) {
            Some(Def::Enum { variants }) if variants.iter().all(|v| v.fields.is_none()) => {
                Some(jadpo_std::read::Column::Enum {
                    ty: name.clone(),
                    variants: variants.iter().map(|v| v.name.clone()).collect(),
                    stored: field
                        .born_variants
                        .iter()
                        .flatten()
                        .map(|(_, stored)| stored.clone())
                        .collect(),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

/// The latest migration's computed backfills that `jadpo migrate apply`
/// works out in Jadpo (chunk 5.6b2), each with the migration and field it
/// fills and where its decision is written: what the interpreter plans to
/// run. Only the latest migration's are checked against the project's
/// code, so only they are offered.
pub fn jadpo_backfills(db: &dyn Db, project: Project) -> Vec<JadpoBackfill> {
    let mut out = Vec::new();
    if project.layout(db) != Layout::Project {
        return out;
    }
    let set = migrations(db, project);
    let Some(migration) = set.list.last() else {
        return out;
    };
    let Some(after) = migration.schema() else {
        return out;
    };
    let before = set.before_latest();
    let path = migration.changes_path();
    // A migration converting only swapped fields (chunk Q7) has no
    // `changes.jadpo` to read.
    let file = project
        .files(db)
        .iter()
        .copied()
        .find(|f| f.path(db) == &path);
    let decisions = match file.and_then(|file| tree::source(db, file)) {
        Some(source) => read_decisions(&path, &source).0,
        None => Vec::new(),
    };
    let model = data_model(db, project);
    let lookup = Lookup::new(db, project);
    let decide = Decide {
        db,
        project,
        lookup: &lookup,
        model,
        decisions: &decisions,
        file,
        before,
    };
    for need in decisions_needed(before, after) {
        let Some(decision) = decisions.iter().find(|d| d.key == need.key()) else {
            if let Some(plan) = decide.swap_plan(&need) {
                out.push(JadpoBackfill {
                    migration: migration.name.clone(),
                    field: need.key(),
                    file: path.clone(),
                    line: 1,
                    plan,
                });
            }
            continue;
        };
        let Some(file) = file else {
            continue;
        };
        let DecisionValue::Backfill(value, span) = &decision.value else {
            continue;
        };
        if !matches!(
            need.kind,
            NeededKind::Backfill | NeededKind::Unreadable | NeededKind::Refit
        ) || !decide.is_computed(&need, value)
        {
            continue;
        }
        let Some(computed) = decide.computed(decision, &need) else {
            continue;
        };
        if !computed.problems.is_empty() || computed.sql.is_some() {
            continue;
        }
        if let Some(plan) = computed.jadpo {
            out.push(JadpoBackfill {
                migration: migration.name.clone(),
                field: need.key(),
                file: path.clone(),
                line: file
                    .text(db)
                    .get(..span.start as usize)
                    .map_or(1, |text| text.matches('\n').count() as u32 + 1),
                plan,
            });
        }
    }
    out
}

/// The structured fields the latest migration reads or writes as JSON
/// in Jadpo (chunk 5.9c): those whose stored values it checks or
/// rewrites, since their type may no longer read them, and those a
/// backfill fills. `jadpo migrate apply` reads and writes each through
/// the route codec of the field's type now, which only the latest
/// migration is checked against.
#[salsa::tracked(returns(ref))]
pub fn stored_json_fields(db: &dyn Db, project: Project) -> Vec<StoredJson> {
    let mut out: Vec<StoredJson> = Vec::new();
    if project.layout(db) != Layout::Project {
        return out;
    }
    let set = migrations(db, project);
    let Some(migration) = set.list.last() else {
        return out;
    };
    let Some(after) = migration.schema() else {
        return out;
    };
    let before = set.before_latest();
    let model = data_model(db, project);
    for change in schema::changes(before, after) {
        let (Change::AlterColumn {
            store,
            table,
            column,
        }
        | Change::AddColumn {
            store,
            table,
            column,
        }) = &change
        else {
            continue;
        };
        fn find<'s>(
            schema: &'s Schema,
            store: &str,
            table: &str,
            column: &str,
        ) -> Option<(&'s schema::Table, &'s schema::Column)> {
            let table = schema.stores.get(store)?.tables.get(table)?;
            Some((table, table.columns.get(column)?))
        }
        let was = find(before, store, table, column).map(|(_, was)| was);
        let Some((now_table, now)) = find(after, store, table, column) else {
            continue;
        };
        let (Holds::Entity(entity), Some(field)) = (&now_table.holds, &now.field) else {
            continue;
        };
        let read = was.is_some_and(|was| jadpo_graph::migration::reads_less(was, now));
        let filled = was.is_none_or(|was| was.nullable && !now.nullable);
        if !(read || filled) || now.sql_type != "jsonb" {
            continue;
        }
        let Some(current) = model.entities.iter().find(|e| &e.born == entity) else {
            continue;
        };
        let Some(found) = current.fields.iter().find(|f| &f.born == field) else {
            continue;
        };
        if found.json.is_none() {
            continue;
        }
        let key = format!("{entity}.{field}");
        if out.iter().any(|known| known.field == key) {
            continue;
        }
        out.push(StoredJson {
            migration: migration.name.clone(),
            field: key,
            entity: current.name.clone(),
            name: found.name.clone(),
        });
    }
    out
}

/// A structured field the latest migration reads or writes as JSON in
/// Jadpo (chunk 5.9c).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredJson {
    /// The migration's folder name.
    pub migration: String,
    /// `Parcel.label`, by born names, as the migration's SQL names it.
    pub field: String,
    /// The entity and the field as code names them now.
    pub entity: String,
    pub name: String,
}

/// A backfill `jadpo migrate apply` works out in Jadpo (chunk 5.6b2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JadpoBackfill {
    /// The migration's folder name.
    pub migration: String,
    /// `Todo.priority`.
    pub field: String,
    /// Its `changes.jadpo`, and the line its value is written on.
    pub file: String,
    pub line: u32,
    pub plan: super::backfill::InJadpo,
}

/// What `jadpo check` says about the migrations: unreadable records,
/// drift between the entities and the latest snapshot, and the latest
/// migration's decisions.
#[salsa::tracked(returns(ref))]
pub fn migration_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    if project.layout(db) != Layout::Project {
        return Vec::new();
    }
    let set = migrations(db, project);
    let mut out = Vec::new();
    for migration in &set.list {
        if !valid_name(&migration.name) {
            out.push(
                Diagnostic::new(
                    &rule::MIGRATION_RECORD_INVALID,
                    format!("`{}` isn't a migration's name", migration.name),
                )
                .at(file_span(&migration.folder()), "not a timestamp and a purpose")
                .reason("A migration folder is named by when `jadpo migrate new` made it and what it does, `20261020T1400_add_rating`, so the folders sort in the order they apply.")
                .next("Put the folder back as `jadpo migrate new` named it"),
            );
            continue;
        }
        match &migration.snapshot {
            None => out.push(record_invalid(
                &migration.snapshot_path(),
                "it is missing, and every migration has one",
            )),
            Some(Err(why)) => out.push(record_invalid(&migration.snapshot_path(), why)),
            Some(Ok(_)) => {}
        }
        // `postgres.sql` unless every store is on D1, and `sqlite.sql`
        // when any is (chunk Q20).
        let (postgres, sqlite) = migration
            .schema()
            .map_or((true, false), jadpo_graph::sqlite::files);
        match &migration.sql {
            None if postgres => out.push(record_invalid(
                &migration.sql_path(),
                "it is missing, and every migration has one",
            )),
            Some(Err(why)) => out.push(record_invalid(&migration.sql_path(), why)),
            _ => {}
        }
        match &migration.sqlite {
            None if sqlite => out.push(record_invalid(
                &migration.sqlite_path(),
                "it is missing, and every migration of a store on D1 has one",
            )),
            Some(Err(why)) => out.push(record_invalid(&migration.sqlite_path(), why)),
            _ => {}
        }
    }
    if !out.is_empty() {
        return out;
    }
    // A hand's `DROP` in a migration's SQL, which no acceptance would be
    // asked about since the snapshots don't show it (chunk V3).
    let empty = Schema::default();
    let mut previous = &empty;
    for migration in &set.list {
        let Some(schema) = migration.schema() else {
            continue;
        };
        if let Some(Ok(sql)) = &migration.sql {
            for statement in unexplained_removals(sql, previous, schema) {
                out.push(
                    Diagnostic::new(
                        &rule::MIGRATION_RECORD_INVALID,
                        format!("`{}` drops what its snapshot keeps", migration.sql_path()),
                    )
                    .at(file_span(&migration.sql_path()), "edited by hand")
                    .reason(format!(
                        "A migration's SQL is written by `jadpo migrate new` from its snapshots, and `{statement}` isn't what they say, so no person would be asked to accept what it removes."
                    ))
                    .next("Restore it from version control"),
                );
            }
        }
        previous = schema;
    }
    if !out.is_empty() {
        return out;
    }
    let model = data_model(db, project);
    let unknown_type = model
        .entities
        .iter()
        .any(|entity| entity.fields.iter().any(|field| field.ty.has_error()));
    // Schedules' tables have nowhere to go while no store is named for
    // them (`schedule.store_required`, chunk 6.2c).
    let schedules_placed = !*crate::schedules::declares_schedules(db, project)
        || crate::schedules::schedules_settings(db, project)
            .store
            .is_some();
    if unknown_type
        || !super::data_clean(db, project)
        || !schedules_placed
        || !crate::policy::invitations::clean(db, project)
    {
        // The schema is partial until the entities and the queries, which
        // ask for indexes, check, while a field's type names nothing,
        // while the schedules have no store, and while an invitation
        // doesn't read (its token's key is the schema's): their own errors
        // come first.
        return out;
    }
    let source = super::schema(db, project);
    let latest = set.latest_schema();
    let next = next_snapshot(latest, source);
    if !next.same_but_deferred(latest) {
        out.push(out_of_date(db, project, set, model, latest, &next));
        return out;
    }
    if let Some(migration) = set.list.last() {
        out.extend(decision_problems(db, project, set, migration, model));
    }
    out
}

/// The changes from `latest` to `next` in the order a person reads them:
/// entities before the system tables that follow them, and no new store,
/// which its tables already say.
pub fn readable_changes(latest: &Schema, next: &Schema) -> Vec<Change> {
    let system = |change: &Change| {
        let (store, table) = change.table();
        let holds = |schema: &Schema| {
            schema
                .stores
                .get(store)
                .and_then(|s| s.tables.get(table?))
                .map(|t| matches!(t.holds, Holds::System(_)))
        };
        holds(next).or_else(|| holds(latest)).unwrap_or(true)
    };
    let mut changes: Vec<Change> = schema::changes(latest, next)
        .into_iter()
        .filter(|c| !matches!(c, Change::AddStore { .. }))
        .collect();
    changes.sort_by_key(system);
    changes
}

fn out_of_date(
    db: &dyn Db,
    project: Project,
    set: &Migrations,
    model: &DataModel,
    latest: &Schema,
    next: &Schema,
) -> Diagnostic {
    let changes = readable_changes(latest, next);
    // A field that changes type moves to new columns: one change, however
    // many columns it takes (chunk Q3b).
    let mut described: Vec<String> = Vec::new();
    for change in &changes {
        let text = change.describe(latest, next);
        if !described.contains(&text) {
            described.push(text);
        }
    }
    let shown: Vec<String> = described.iter().take(5).cloned().collect();
    let more = described.len().saturating_sub(shown.len());
    let listed = if more > 0 {
        format!("{}, and {more} more", shown.join(", "))
    } else {
        crate::and_list(&shown)
    };
    let at = changes
        .iter()
        .find_map(|change| {
            let (store, table) = change.table();
            let holds = next
                .stores
                .get(store)
                .and_then(|s| s.tables.get(table?))
                .map(|t| t.holds.clone())?;
            let Holds::Entity(born) = holds else {
                return None;
            };
            let entity = model.entities.iter().find(|e| e.born == born)?;
            let read = super::entity_read(db, project, Name::new(db, entity.name.clone()));
            read.as_ref().map(|read| read.spans.name.clone())
        })
        .unwrap_or_else(|| file_span(jadpo_db::PROJECT_FILE));
    let (message, label, compared, purpose) = match set.list.last() {
        Some(last) => (
            "The entities have changed since the latest migration",
            "changed",
            format!(
                "the latest migration's snapshot (`{}`)",
                last.snapshot_path()
            ),
            purpose(&changes, latest, next),
        ),
        None => (
            "No migration creates these entities' tables yet",
            "no table yet",
            "the migrations in `database/migrations/`, and there are none".to_string(),
            "initial".to_string(),
        ),
    };
    Diagnostic::new(&rule::MIGRATION_OUT_OF_DATE, message)
        .at(at, label)
        .reason(format!(
            "`jadpo check` compares the database schema the entities ask for with {compared}: {listed}."
        ))
        .next(format!("Run `jadpo migrate new {purpose}`"))
}

fn record_invalid(path: &str, why: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::MIGRATION_RECORD_INVALID,
        format!("`{path}` can't be read"),
    )
    .at(file_span(path), "unreadable")
    .reason(format!(
        "A migration's records are written by `jadpo migrate new` and never edited by hand; this one can't be used: {why}."
    ))
    .next("Restore it from version control")
}

/// The born name of the field whose column `column` is, when the
/// migration from `before` to `after` moves it to new columns (chunk Q3b).
fn converted_field(
    before: &Schema,
    after: &Schema,
    store: &str,
    table: &str,
    column: &str,
) -> Option<String> {
    let was = before.stores.get(store)?.tables.get(table)?;
    let now = after.stores.get(store)?.tables.get(table)?;
    let field = now.columns.get(column)?.field.clone()?;
    jadpo_graph::migration::retyped(was, now, &field).then_some(field)
}

/// A purpose naming the first change: `add_priority`, `add_tag`.
pub fn purpose(changes: &[Change], before: &Schema, after: &Schema) -> String {
    for change in changes {
        match change {
            Change::AddTable { store, table } => {
                if let Some(Holds::Entity(name)) = after
                    .stores
                    .get(store)
                    .and_then(|s| s.tables.get(table))
                    .map(|t| &t.holds)
                {
                    // Its table is retired in another store: it moved.
                    let moved = after.stores.iter().any(|(other, kept)| {
                        other != store
                            && kept.tables.get(table).is_some_and(|t| {
                                t.retired && t.holds == Holds::Entity(name.clone())
                            })
                    });
                    let verb = if moved { "move" } else { "add" };
                    return format!("{verb}_{}", crate::case::to_snake(name));
                }
            }
            Change::RetireTable { table, .. } => return format!("remove_{table}"),
            Change::DropTable { table, .. } => return format!("drop_{table}"),
            // An entity's search (area 16, chunk B12), by its table.
            Change::AddColumn { table, column, .. } if column == jadpo_std::search::COLUMN => {
                return format!("search_{table}");
            }
            Change::RemoveColumn { table, column, .. } if column == jadpo_std::search::COLUMN => {
                return format!("unsearch_{table}");
            }
            Change::AlterColumn { table, column, .. } if column == jadpo_std::search::COLUMN => {
                return format!("change_{table}_search");
            }
            // A field moved to new columns, by its own name (chunk Q3b).
            Change::AddColumn {
                store,
                table,
                column,
            }
            | Change::AlterColumn {
                store,
                table,
                column,
            } if converted_field(before, after, store, table, column).is_some() => {
                let field =
                    converted_field(before, after, store, table, column).unwrap_or_default();
                return format!("change_{field}");
            }
            Change::AddColumn { column, .. } => return format!("add_{column}"),
            Change::RemoveColumn { column, .. } => return format!("drop_{column}"),
            Change::AlterColumn {
                store,
                table,
                column,
            } => {
                let retired = after
                    .stores
                    .get(store)
                    .and_then(|s| s.tables.get(table))
                    .and_then(|t| t.columns.get(column))
                    .is_some_and(|c| c.retired);
                return if retired {
                    format!("retire_{column}")
                } else {
                    format!("change_{column}")
                };
            }
            Change::AddIndex { store, table, name } => {
                // An index a query needs is named after the query.
                let reason = after
                    .stores
                    .get(store)
                    .and_then(|s| s.tables.get(table))
                    .and_then(|t| t.indexes.get(name))
                    .map(|i| i.reason.as_str());
                return match reason.and_then(|r| r.strip_prefix("query ")) {
                    Some(query) => format!("index_{query}"),
                    None => format!("add_{name}"),
                };
            }
            Change::AddUnique { name, .. } => {
                return format!("add_{name}");
            }
            _ => {}
        }
    }
    "describe_the_change".to_string()
}

/// The latest migration's decisions: each one its changes need must be
/// written in its `changes.jadpo` and fit, and its SQL must hold them.
fn decision_problems(
    db: &dyn Db,
    project: Project,
    set: &Migrations,
    migration: &Migration,
    model: &DataModel,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let before = set.before_latest();
    let Some(after) = migration.schema() else {
        return out;
    };
    let needed = decisions_needed(before, after);
    let path = migration.changes_path();
    let file: Option<File> = project
        .files(db)
        .iter()
        .copied()
        .find(|f| f.path(db) == &path);
    let (decisions, at) = match file.and_then(|f| tree::source(db, f)) {
        Some(source) => read_decisions(&path, &source),
        None => (Vec::new(), file_span(&migration.folder())),
    };
    if needed.is_empty() && decisions.is_empty() {
        return out;
    }
    let lookup = Lookup::new(db, project);
    let decide = Decide {
        db,
        project,
        lookup: &lookup,
        model,
        decisions: &decisions,
        file,
        before,
    };
    for need in &needed {
        let key = need.key();
        let written = decisions.iter().find(|d| d.key == key);
        if matches!(
            written.map(|d| &d.value),
            None | Some(DecisionValue::Pending)
        ) {
            // A structured field's stored values are checked when no
            // `backfill:` rewrites them (chunk 5.9c).
            // A field swapped for a standard type is converted by its
            // shape (chunk Q7).
            if need.kind.optional() || decide.swapped(need).is_some() {
                continue;
            }
            let span = written.map_or_else(|| at.clone(), |d| d.span.clone());
            let example = field_type(model, &need.entity, &need.field)
                .and_then(|ty| example_backfill(&lookup, ty));
            out.push(required(
                migration,
                need,
                span,
                example,
                renamed_to(model, before, after, need),
            ));
            continue;
        }
        let Some(decision) = written else {
            continue;
        };
        // A computed backfill is checked as a body (chunk 5.6b).
        if let DecisionValue::Backfill(value, span) = &decision.value
            && decide.is_computed(need, value)
        {
            out.extend(computed_problems(&decide, need, decision, span));
            continue;
        }
        if let Some((span, reason)) = misfit(&lookup, model, need, decision) {
            out.push(
                Diagnostic::new(
                    &rule::MIGRATION_DECISION_INVALID,
                    format!("The decision about `{key}` doesn't fit its change"),
                )
                .at(span, "doesn't fit")
                .reason(reason)
                .next(match need.kind {
                    NeededKind::Backfill | NeededKind::Refit | NeededKind::Unreadable => {
                        format!("Write `{key}: {{ backfill: <value> }}` with a value of its type")
                    }
                    NeededKind::Retire => format!("Write `{key}: FieldChange.retired`"),
                    NeededKind::DropField => format!("Write `{key}: FieldChange.dropped`"),
                    NeededKind::RetireEntity => format!("Write `{key}: EntityChange.retired`"),
                    NeededKind::DropEntity => format!("Write `{key}: EntityChange.dropped`"),
                }),
            );
        }
    }
    for decision in &decisions {
        if needed.iter().any(|n| n.key() == decision.key) {
            continue;
        }
        // A drop isn't written by hand: the migration has to leave the
        // column or table out of its snapshot and hold the statement.
        if matches!(
            decision.value,
            DecisionValue::Change(FieldChange::Dropped)
                | DecisionValue::Entity(EntityChange::Dropped)
        ) {
            out.push(
                Diagnostic::new(
                    &rule::MIGRATION_DECISION_UNKNOWN,
                    format!("`{}` isn't dropped by this migration", decision.key),
                )
                .at(decision.span.clone(), "no such change")
                .reason(format!(
                    "`{}` still has `{}` in its snapshot, so nothing here drops it: a drop comes from a migration of its own, which writes this line, its snapshot and its SQL.",
                    migration.name, decision.key
                ))
                .next(format!(
                    "Remove the line, then run `jadpo migrate new <purpose> --drop {}` once the migration is finished",
                    decision.key
                )),
            );
            continue;
        }
        out.push(
            Diagnostic::new(
                &rule::MIGRATION_DECISION_UNKNOWN,
                format!("Nothing about `{}` needs a decision", decision.key),
            )
            .at(decision.span.clone(), "no such change")
            .reason(format!(
                "A migration's `changes.jadpo` holds only the decisions its own changes need, and nothing `{}` changes about `{}` does: a decision is a value for existing rows of a required field or for rows a field no longer allows, retiring a field or an entity that is gone, or dropping one that is retired.",
                migration.name, decision.key
            ))
            .next(format!("Remove `{}`", decision.key)),
        );
    }
    if !out.is_empty() {
        return out;
    }
    // Every decision is made: the SQL must hold them. A change no SQL is
    // written for can't have come from `jadpo migrate new`.
    let decided = |need: &Needed| decide.decided(need);
    let sql = match migration_sql(before, after, &decided) {
        Ok(sql) => sql,
        Err(refusals) => {
            let said: Vec<String> = refusals.iter().map(|r| r.change.clone()).collect();
            out.push(record_invalid(
                &migration.snapshot_path(),
                &format!(
                    "`jadpo migrate new` writes no migration for {}",
                    crate::and_list(&said)
                ),
            ));
            return out;
        }
    };
    // Each document the migration has: `postgres.sql` unless every store
    // is on D1, `sqlite.sql` when any is (chunk Q20d).
    let (postgres, sqlite) = jadpo_graph::sqlite::files(after);
    fn text(file: &Option<Result<String, String>>) -> Option<&str> {
        file.as_ref()
            .and_then(|s| s.as_ref().ok())
            .map(String::as_str)
    }
    let stale = [
        (
            postgres,
            text(&migration.sql),
            sql.to_document(&migration.name),
            migration.sql_path(),
        ),
        (
            sqlite,
            text(&migration.sqlite),
            sql.to_sqlite_document(&migration.name),
            migration.sqlite_path(),
        ),
    ]
    .into_iter()
    .find(|(has, written, wanted, _)| *has && *written != Some(wanted.as_str()));
    if let Some((_, _, _, path)) = stale {
        out.push(
            Diagnostic::new(
                &rule::MIGRATION_UNFINISHED,
                format!("Migration `{}` doesn't hold its decisions yet", migration.name),
            )
            .at(at, "decided")
            .reason(format!(
                "Its decisions are all written in `changes.jadpo`, but `{path}` was written before them, so it doesn't carry them out."
            ))
            .next("Run `jadpo migrate new` to finish it"),
        );
    }
    out
}

/// What is wrong with a computed backfill (area 5, "Computed backfills";
/// chunk 5.6b): its body's problems, or that it can't run yet, with an
/// operation that has no SQL form reading or filling a value `jadpo
/// migrate apply` can't yet work out in Jadpo (chunk 5.6b2). A refit is
/// worked out as any other (chunk Q3).
fn computed_problems(
    decide: &Decide<'_>,
    need: &Needed,
    decision: &Decision,
    span: &Span,
) -> Vec<Diagnostic> {
    let key = need.key();
    let Some(computed) = decide.computed(decision, need) else {
        return Vec::new();
    };
    if !computed.problems.is_empty() {
        return computed.problems;
    }
    if computed.sql.is_some() || computed.jadpo.is_some() {
        return Vec::new();
    }
    vec![
        Diagnostic::new(
            &rule::TOOLCHAIN_NOT_BUILT_YET,
            format!("Working out the backfill for `{key}` in Jadpo isn't built yet"),
        )
        .at(span.clone(), "no SQL form")
        .reason(format!(
            "Something in this backfill has no SQL form, so `jadpo migrate apply` would work its values out in Jadpo, row by row; it reads and fills every stored value but a sealed one and a vector, and `{key}` is one of those or reads one."
        ))
        .next(format!(
            "Work `{key}`'s value out with operators, `if`, `match` and standard operations that have a SQL form, or from fields that aren't sealed or vectors"
        )),
    ]
}

/// Why a written decision doesn't fit the change it is about, with where.
fn misfit(
    lookup: &dyn TypeView,
    model: &DataModel,
    need: &Needed,
    decision: &Decision,
) -> Option<(Span, String)> {
    let key = need.key();
    match (&decision.value, need.kind) {
        (
            DecisionValue::Backfill(value, span),
            NeededKind::Backfill | NeededKind::Refit | NeededKind::Unreadable,
        ) => {
            field_type(model, &need.entity, &need.field)
                .and_then(|ty| backfill_problem(lookup, ty, value))
                .map(|why| (span.clone(), format!("This value can't fill `{key}`: {why}.")))
        }
        (DecisionValue::Change(FieldChange::Retired), NeededKind::Retire)
        | (DecisionValue::Change(FieldChange::Dropped), NeededKind::DropField)
        | (DecisionValue::Entity(EntityChange::Retired), NeededKind::RetireEntity)
        | (DecisionValue::Entity(EntityChange::Dropped), NeededKind::DropEntity) => None,
        (DecisionValue::Entity(EntityChange::Dropped), NeededKind::RetireEntity) => Some((
            decision.span.clone(),
            "An entity is removed in two migrations: `EntityChange.retired` first, and `EntityChange.dropped` in a later one.".to_string(),
        )),
        (DecisionValue::Change(FieldChange::Dropped), NeededKind::Retire) => Some((
            decision.span.clone(),
            "A field is removed in two migrations: `FieldChange.retired` first, and `FieldChange.dropped` in a later one.".to_string(),
        )),
        (DecisionValue::Invalid(what, span), _) => Some((
            span.clone(),
            format!("{what} isn't a decision `jadpo migrate new` understands."),
        )),
        (_, NeededKind::Backfill) if need.converts => Some((
            decision.span.clone(),
            format!("`{key}` changes type, and the records already stored need a value of its new type, so its decision is `{{ backfill: <value> }}`, worked out from `{key}` as its old column holds it."),
        )),
        (_, NeededKind::Backfill) => Some((
            decision.span.clone(),
            format!("`{key}` is required and existing rows have no value for it, so its decision is `{{ backfill: <value> }}`."),
        )),
        (_, NeededKind::Retire) => Some((
            decision.span.clone(),
            format!("`{key}` is gone, so its decision is `FieldChange.retired`."),
        )),
        (_, NeededKind::Refit) => Some((
            decision.span.clone(),
            format!("`{key}` allows less than it did, so its decision is `{{ backfill: <value> }}`, the value stored records it no longer allows get."),
        )),
        (_, NeededKind::Unreadable) => Some((
            decision.span.clone(),
            format!("`{key}`'s type may not read every value stored before, so its decision, which may be left out, is `{{ backfill: <value> }}`, the value stored records it doesn't read get."),
        )),
        (_, NeededKind::DropField) => Some((
            decision.span.clone(),
            format!("This migration drops `{key}`'s column, so its decision is `FieldChange.dropped`."),
        )),
        (_, NeededKind::RetireEntity) => Some((
            decision.span.clone(),
            format!("`{key}` is gone, so its decision is `EntityChange.retired`."),
        )),
        (_, NeededKind::DropEntity) => Some((
            decision.span.clone(),
            format!("This migration drops `{key}`'s table, so its decision is `EntityChange.dropped`."),
        )),
    }
}

/// What a field or entity this migration retires may have been renamed
/// to by hand: the one field its entity gains in the migration, or the one
/// entity the migration adds, each by its name; `None` when there isn't
/// exactly one. With the field's or entity's name now, for the command.
fn renamed_to(
    model: &DataModel,
    before: &Schema,
    after: &Schema,
    need: &Needed,
) -> Option<(String, String)> {
    let entity_now = |born: &str| {
        model
            .entities
            .iter()
            .find(|entity| entity.born == born)
            .map_or_else(|| born.to_string(), |entity| entity.name.clone())
    };
    let mut added: Vec<String> = Vec::new();
    for (store, tables) in &after.stores {
        let was = before.stores.get(store);
        for (name, table) in &tables.tables {
            let Holds::Entity(entity) = &table.holds else {
                continue;
            };
            let old = was.and_then(|tables| tables.tables.get(name));
            match need.kind {
                NeededKind::Retire if *entity == need.entity => {
                    for (column, now) in &table.columns {
                        if now.retired || old.is_some_and(|t| t.columns.contains_key(column)) {
                            continue;
                        }
                        if let Some(field) = &now.field
                            && !added.contains(field)
                        {
                            added.push(field.clone());
                        }
                    }
                }
                NeededKind::RetireEntity if old.is_none() && !added.contains(entity) => {
                    added.push(entity.clone());
                }
                _ => {}
            }
        }
    }
    let [one] = added.as_slice() else {
        return None;
    };
    Some(match need.kind {
        NeededKind::RetireEntity => (entity_now(&need.entity), entity_now(one)),
        _ => (
            format!("{}.{}", entity_now(&need.entity), need.field),
            one.clone(),
        ),
    })
}

fn required(
    migration: &Migration,
    need: &Needed,
    span: Span,
    example: Option<String>,
    renamed: Option<(String, String)>,
) -> Diagnostic {
    let key = need.key();
    // The command that renames it and keeps its data, once its old name
    // is back (area 14, `jadpo rename`).
    let rename = |what: &str, keeps: &str| match &renamed {
        Some((old, new)) => format!(
            "if the {what} was renamed to `{new}` instead, give it back its old name and run `jadpo rename {old} {new}`, which keeps its {keeps}."
        ),
        None => format!(
            "if the {what} was renamed instead, give it back its old name and run `jadpo rename {key} <new-name>`, which keeps its {keeps}."
        ),
    };
    let (what, next) = match need.kind {
        NeededKind::Backfill if need.converts => (
            format!(
                "`{key}`'s column changes type other than by widening, so its values move to a new column, filled from the old one, which stays for servers still on the old build; the `{}` records already stored need a value of its new type.",
                need.entity
            ),
            format!(
                "Set `backfill:` for `{key}`, worked out from `{key}`, which a backfill reads as the built-in type its old column holds"
            ),
        ),
        NeededKind::Backfill => (
            format!(
                "`{key}` is required, and the `{}` records already stored have no value for it.",
                need.entity
            ),
            match example {
                Some(example) => {
                    format!("Set `backfill:` for `{key}`, such as `backfill: {example}`")
                }
                None => format!("Set `backfill:` for `{key}`"),
            },
        ),
        NeededKind::Refit => (
            format!(
                "`{key}` allows less than it did (a variant gone, or a tighter rule), and `{}` records already stored may hold a value it no longer allows; they need one it does.",
                need.entity
            ),
            match example {
                Some(example) => {
                    format!(
                        "Set `backfill:` for `{key}`, the value those records get, such as `backfill: {example}`"
                    )
                }
                None => format!("Set `backfill:` for `{key}`, the value those records get"),
            },
        ),
        // Never required: its stored values are checked instead.
        NeededKind::Unreadable => (
            format!(
                "`{key}`'s type may not read every value stored before, and `{}` records already stored may hold one it doesn't read.",
                need.entity
            ),
            format!("Set `backfill:` for `{key}`, the value those records get"),
        ),
        NeededKind::Retire => (
            format!(
                "`{key}` is gone from `{}`. Retiring its column keeps the column and its data while code stops using it; {}",
                need.entity,
                rename("field", "column")
            ),
            format!("Write `{key}: FieldChange.retired`"),
        ),
        NeededKind::DropField => (
            format!("This migration drops `{key}`'s column, and its data with it, so it says so."),
            format!("Write `{key}: FieldChange.dropped`"),
        ),
        NeededKind::RetireEntity => (
            format!(
                "`{key}` is gone. Retiring its table keeps the table and its records while code stops using them, out of the app's reach until a later migration drops them; {}",
                rename("entity", "table")
            ),
            format!("Write `{key}: EntityChange.retired`"),
        ),
        NeededKind::DropEntity => (
            format!(
                "This migration drops `{key}`'s table, and its records with it, so it says so."
            ),
            format!("Write `{key}: EntityChange.dropped`"),
        ),
    };
    Diagnostic::new(
        &rule::MIGRATION_DECISION_REQUIRED,
        format!(
            "Migration `{}` needs a decision about `{key}`",
            migration.name
        ),
    )
    .at(span, "decide here")
    .reason(what)
    .next_for(
        format!("{next}, then run `jadpo migrate new` to finish the migration"),
        jadpo_diag::Decider::Human,
    )
}

/// Each store's steps, in the order they apply: every migration's section
/// for that store, as `migrate apply` and the test database hand them to
/// the runtime. Migrations whose records can't be read give none, and
/// `jadpo check` reports them.
pub fn store_steps(set: &Migrations) -> BTreeMap<String, Vec<jadpo_std::Migration>> {
    let mut out: BTreeMap<String, Vec<jadpo_std::Migration>> = BTreeMap::new();
    for migration in &set.list {
        // Its SQL for PostgreSQL and for SQLite, each store's section in
        // one of them (chunk Q20).
        let documents = [&migration.sql, &migration.sqlite];
        for section in documents
            .into_iter()
            .filter_map(|document| match document {
                Some(Ok(sql)) => Some(sql),
                _ => None,
            })
            .flat_map(|sql| jadpo_graph::migration::sections(sql))
        {
            out.entry(section.store)
                .or_default()
                .push(jadpo_std::Migration {
                    name: migration.name.clone(),
                    digest: jadpo_graph::migration::section_digest(&section.sql),
                    sql: section.sql,
                });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use jadpo_graph::stored_json::{Named, Scalar, Shape};

    use super::recorded_parts;

    fn value(ty: &str) -> Shape {
        Shape::Value(Scalar {
            ty: ty.to_string(),
            ..Scalar::default()
        })
    }

    fn fields(pairs: &[(&str, Shape)]) -> BTreeMap<String, Shape> {
        pairs
            .iter()
            .map(|(name, shape)| (name.to_string(), shape.clone()))
            .collect()
    }

    /// A stored object is converted by the shape `type.standard_exists`
    /// matches, each part from the member the swap renames (chunk Q7).
    #[test]
    fn a_stored_object_gives_each_part_from_the_member_its_shape_matches() {
        let range = jadpo_std::standard_type("InstantRange").expect("InstantRange");
        let types: BTreeMap<String, Named> = BTreeMap::new();
        assert_eq!(
            recorded_parts(
                range,
                &fields(&[
                    ("starts_at", value("Instant")),
                    ("ends_at", value("Instant"))
                ]),
                &types,
            ),
            Some(vec![
                ("start".to_string(), Some("starts_at".to_string())),
                ("end".to_string(), Some("ends_at".to_string())),
            ])
        );
        let point = jadpo_std::standard_type("Point").expect("Point");
        assert_eq!(
            recorded_parts(
                point,
                &fields(&[("lat", value("Decimal")), ("lng", value("Decimal"))]),
                &types,
            ),
            Some(vec![
                ("latitude".to_string(), Some("lat".to_string())),
                ("longitude".to_string(), Some("lng".to_string())),
                ("altitude".to_string(), None),
            ])
        );
    }

    /// Anything else needs its decision: a field the shape doesn't have,
    /// one built on something else, or a part the type requires that
    /// the object hasn't, a colour's alpha.
    #[test]
    fn an_object_that_isnt_the_shape_isnt_converted() {
        let types: BTreeMap<String, Named> = BTreeMap::new();
        let range = jadpo_std::standard_type("InstantRange").expect("InstantRange");
        for wrong in [
            fields(&[
                ("starts_at", value("Instant")),
                ("ends_at", value("Instant")),
                ("room", value("Text")),
            ]),
            fields(&[("starts_at", value("Text")), ("ends_at", value("Instant"))]),
            fields(&[("starts_at", value("Instant"))]),
        ] {
            assert_eq!(recorded_parts(range, &wrong, &types), None, "{wrong:?}");
        }
        let colour = jadpo_std::standard_type("Colour").expect("Colour");
        assert_eq!(
            recorded_parts(
                colour,
                &fields(&[
                    ("r", value("Int")),
                    ("g", value("Int")),
                    ("b", value("Int"))
                ]),
                &types,
            ),
            None
        );
    }
}
