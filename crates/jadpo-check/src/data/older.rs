//! Which of a project's migrations the build before them can start after
//! (area 5, "Going back to the build before"): what `jadpo migrate apply`
//! records in the database, since a build knows no migration later than
//! its own.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project};
use jadpo_graph::migration::{migration_sql, sections};
use jadpo_graph::older::older_build_starts;
use jadpo_graph::schema::Schema;

use super::migrations::{Migration, migrations};
use super::{EntityModel, FieldModel, data_model};
use crate::ai_personal::{Marks, holds_personal, marks};
use crate::types::TypeView;

/// The migrations of `store` that a build made before them can start
/// after. One whose records can't be read, that has a decision in
/// `changes.jadpo`, or whose SQL isn't what this compiler writes for it,
/// having been edited by hand, is left out: only what is certain is in.
pub fn older_builds_start(db: &dyn Db, project: Project, store: &str) -> BTreeSet<String> {
    let entities = &data_model(db, project).entities;
    let table = crate::types::type_table(db, project);
    let marks = marks(db, project);
    // What the code no longer declares can't be looked up, so it counts as
    // watched.
    let is_watched = |entity: &str, field: &str| {
        entities
            .iter()
            .find(|found| found.born == entity)
            .and_then(|entity| {
                let field = entity.fields.iter().find(|found| found.born == field)?;
                Some(watched(table, marks, entity, field))
            })
            .unwrap_or(true)
    };
    let mut out = BTreeSet::new();
    let mut previous: Option<&Schema> = None;
    for migration in &migrations(db, project).list {
        let schema = migration.schema();
        if let (Some(before), Some(after)) = (previous, schema)
            && !migration.changes
            && older_build_starts(before, after, store, &is_watched)
            && as_written(migration, before, after, store)
        {
            out.insert(migration.name.clone());
        }
        previous = schema;
    }
    out
}

/// Whether the runtime does more with `entity`'s field than read and write
/// it, which a build that doesn't know the field wouldn't do: hide or purge
/// a record by it, clear it in time, erase it with a person, or keep it in
/// a history, a search or a cached copy.
fn watched(table: &dyn TypeView, marks: &Marks, entity: &EntityModel, field: &FieldModel) -> bool {
    entity.lifecycle.is_some()
        || entity.retention.is_some()
        || entity.search_written
        || entity.audit.is_some()
        || entity.records_cache.is_some()
        || entity.time_series.is_some()
        || entity.redis
        || field.retention.is_some()
        || field.erase.is_some()
        || holds_personal(table, marks, &entity.name, &field.name, &field.ty)
}

/// Whether `migration`'s section for `store` is the SQL this compiler
/// writes for it.
fn as_written(migration: &Migration, before: &Schema, after: &Schema, store: &str) -> bool {
    let Some(Ok(kept)) = &migration.sql else {
        return false;
    };
    let Ok(sql) = migration_sql(before, after, &|_| None) else {
        return false;
    };
    let section = |document: &str| {
        sections(document)
            .into_iter()
            .find(|section| section.store == store)
            .map(|section| section.sql)
    };
    let written = section(&sql.to_document(&migration.name));
    written.is_some() && section(kept) == written
}
