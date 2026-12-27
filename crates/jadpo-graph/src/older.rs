//! Whether the build before a migration can still start once it is applied
//! (area 5, "Going back to the build before").
//!
//! A build knows the migrations it was made with and no later one, so
//! whether it may run beside a later one is worked out here, where both
//! snapshots are, and recorded in the database when the migration is
//! applied. Only what is certain is said: a change this doesn't know
//! leaves the older build refused, as every unknown migration was.

use crate::migration::files_held;
use crate::schema::{Column, Holds, OnDelete, Schema, Table};

/// Whether a build made for `before` reads and writes `store` rightly once
/// it is migrated to `after`: the migration only adds entities' tables,
/// optional fields, and indexes, none of which the older build has to know
/// of. `watched` says whether the runtime does more with an entity's field,
/// both by born name, than read and write it: erases it with a person,
/// keeps its history or a cached copy. The older build wouldn't.
///
/// What it adds is taken away again, and what is left must be `before`
/// exactly, so any other difference, one added to the snapshot later
/// included, is a refusal.
pub fn older_build_starts(
    before: &Schema,
    after: &Schema,
    store: &str,
    watched: &dyn Fn(&str, &str) -> bool,
) -> bool {
    let (Some(old), Some(new)) = (before.stores.get(store), after.stores.get(store)) else {
        return false;
    };
    if old.driver != new.driver || crate::sqlite::is_sqlite(new) {
        return false;
    }
    let mut left = new.clone();
    for (name, table) in &new.tables {
        match old.tables.get(name) {
            None => {
                if !unseen(table, watched) {
                    return false;
                }
                left.tables.remove(name);
            }
            Some(was) => {
                let Some(kept) = without_added(was, table, watched) else {
                    return false;
                };
                left.tables.insert(name.clone(), kept);
            }
        }
    }
    left == *old
}

/// Whether a build that doesn't know `table`, which is new, can delete and
/// erase what its records refer to: the database deletes them or clears
/// the reference itself, and the runtime does nothing more with them.
fn unseen(table: &Table, watched: &dyn Fn(&str, &str) -> bool) -> bool {
    let Holds::Entity(entity) = &table.holds else {
        // A system table comes with something the runtime does from then
        // on, such as keeping an entity's history, which the older build
        // wouldn't.
        return false;
    };
    !table.retired
        && table.hypertable.is_none()
        && table
            .foreign_keys
            .values()
            .all(|key| key.on_delete != OnDelete::Restrict)
        && table
            .columns
            .iter()
            .all(|(name, column)| plain(entity, name, column, watched))
}

/// `now` without the optional fields and the indexes it adds to `was`;
/// `None` when one of them isn't one an older build can leave alone.
fn without_added(was: &Table, now: &Table, watched: &dyn Fn(&str, &str) -> bool) -> Option<Table> {
    let mut left = now.clone();
    let Holds::Entity(entity) = &now.holds else {
        return Some(left);
    };
    let added: Vec<(&String, &Column)> = now
        .columns
        .iter()
        .filter(|(name, _)| !was.columns.contains_key(*name))
        .collect();
    for (name, column) in &added {
        // Another column of a field the older build writes holds part of
        // its value, or the whole of it moved there.
        let shared = was
            .columns
            .values()
            .any(|old| old.field.is_some() && old.field == column.field);
        if shared || !column.nullable || !plain(entity, name, column, watched) {
            return None;
        }
        left.columns.remove(*name);
    }
    let is_added = |column: &String| added.iter().any(|(name, _)| *name == column);
    // An optional field's own rules hold nothing of a row without it.
    left.checks.retain(|name, check| {
        was.checks.contains_key(name) || check.rule.is_some() || !is_added(&check.column)
    });
    // Neither does its reference, unless it stops a delete.
    left.foreign_keys.retain(|name, key| {
        was.foreign_keys.contains_key(name)
            || key.on_delete == OnDelete::Restrict
            || !key.columns.iter().all(is_added)
    });
    // An index says which query it is for, which changes nothing of it.
    left.indexes
        .retain(|name, _| was.indexes.contains_key(name));
    for (name, index) in &mut left.indexes {
        if let Some(old) = was.indexes.get(name).filter(|old| old.builds_same(index)) {
            *index = old.clone();
        }
    }
    Some(left)
}

/// Whether `column`, new, needs nothing of a build that doesn't know it:
/// nothing keeps it but its own field's writes, the runtime does nothing
/// more with it, and it holds no stored file.
fn plain(entity: &str, name: &str, column: &Column, watched: &dyn Fn(&str, &str) -> bool) -> bool {
    !column.retired
        && !column.sealed
        && !column.searched
        && column.total.is_none()
        && column.generated.is_none()
        && files_held(name, column).is_none()
        && column
            .field
            .as_deref()
            .is_some_and(|field| !watched(entity, field))
}
