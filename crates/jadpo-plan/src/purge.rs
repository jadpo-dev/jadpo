//! The SQL a lifecycle's `purge:` runs (area 5, "Lifecycle"): one batch
//! deletes the oldest hidden records whose `since:` field is older than the
//! run's time less `after:`, at most [`PURGE_BATCH`] of them, as
//! [`jadpo_std::write::PurgePlan`]s the runtime's purge entry point runs.
//! An entity's `retention:` and its fields' (area 15, "Retention"; chunk
//! P2) are planned beside it ([`plans`]): one batch deletes the oldest
//! records, hidden or not, whose `since:` is older than the cutoff, or
//! clears a field's value on them.
//!
//! A record a `restricted` reference holds, or one that removing would
//! cascade to a record a `restricted` reference holds, stays: the batch
//! leaves it out with `NOT EXISTS`, so one held record never stops the
//! rest going. Each chain of cascades is a chain of joins; when one leads
//! back to an entity already on it (a folder inside a folder), a recursive
//! query follows the cascades as deep as the data goes. References that `cascade` and those `cleared` do what the
//! database's foreign keys say, as for any delete. The rows are locked
//! `FOR UPDATE SKIP LOCKED`, so a purge never waits on, or undoes, a
//! request changing one of them.

use jadpo_check::data::event_retention::EventRetention;
use jadpo_check::data::retention::RetentionModel;
use jadpo_check::data::{DataModel, EntityModel, FieldModel};
use jadpo_sql::statement::{self as text, Cascade, Hold};
use jadpo_sql::{Bind, Value};
use jadpo_std::OnDelete;
use jadpo_std::read::SqlType;
use jadpo_std::write::{PURGE_BATCH, PurgeKind, PurgeParam, PurgePlan, PurgeSource};

use crate::queries::{column_type, field};
use crate::writes::GrantOwner;

/// A purge statement's parameters.
#[derive(Default)]
struct Purging {
    params: Vec<PurgeParam>,
}

impl Purging {
    fn param(&mut self, source: PurgeSource, ty: SqlType) -> String {
        let param = PurgeParam { source, ty };
        let at = match self.params.iter().position(|p| *p == param) {
            Some(at) => at,
            None => {
                self.params.push(param);
                self.params.len() - 1
            }
        };
        jadpo_sql::placeholder(at)
    }
}

impl Bind for Purging {
    fn bind(&mut self, value: &Value, ty: SqlType) -> Option<String> {
        match value {
            Value::Now => Some(self.param(PurgeSource::Now, ty)),
            _ => None,
        }
    }

    /// A literal or an enum value `visible:` compares with, bound as the
    /// storage codec made it (chunk 5.5w3b).
    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        let ty = value.ty();
        Some(self.param(PurgeSource::Stored(value), ty))
    }
}

/// The runtime's own tables holding the sign-in state of someone who signs
/// in, each with the column holding their `id` (area 5, "Tables for
/// sign-in"), and what was kept for them: what retention, erasure and a
/// delete remove beside their record.
pub(crate) const SIGN_IN_STATE: [(&str, &str); 9] = [
    (jadpo_std::system::SESSIONS.table, "principal_id"),
    // The calls `ai: { keep_content: }` kept for them (area 21; chunk K6).
    (jadpo_std::system::AI_CONTENT.table, "principal_id"),
    (jadpo_std::system::SERVICE_KEYS.table, "principal_id"),
    (jadpo_std::system::PASSKEYS.table, "principal_id"),
    (jadpo_std::system::PASSKEY_CHALLENGES.table, "principal_id"),
    (jadpo_std::system::SIGN_IN_LINKS.table, "user_id"),
    // A client's request a person approved, not yet traded for a token
    // (area 8, "Acting as an OAuth provider").
    (jadpo_std::system::OAUTH_REQUESTS.table, "user_id"),
    // The refresh tokens a client holds for them.
    (
        jadpo_std::system::OAUTH_REFRESH_TOKENS.table,
        "principal_id",
    ),
    // The tokens a client tied to a service holds as it (area 8, "Client
    // credentials").
    (
        jadpo_std::system::OAUTH_SERVICE_TOKENS.table,
        "principal_id",
    ),
];

/// Each entity someone signs in as (the `user:` or `service:` of
/// `principal { }`), with the tables of [`SIGN_IN_STATE`] its store
/// holds: what deleting one of their records deletes with them, for
/// retention (chunk P2) and erasure (chunk P3).
pub(crate) fn sign_in_state(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> std::collections::BTreeMap<String, Vec<(&'static str, &'static str)>> {
    let identity = jadpo_check::identity::identity(db, project);
    let schema = jadpo_check::data::schema(db, project);
    let model = jadpo_check::data::data_model(db, project);
    model
        .entities
        .iter()
        .filter(|entity| {
            identity
                .variants
                .iter()
                .any(|variant| variant.entity == entity.name)
        })
        .filter_map(|entity| {
            let store = schema.stores.get(entity.store.as_ref()?)?;
            let tables = SIGN_IN_STATE
                .iter()
                .filter(|(table, _)| store.tables.contains_key(*table))
                .copied()
                .collect();
            Some((entity.name.clone(), tables))
        })
        .collect()
}

/// Everything the purge schedule of `entity` runs, in the order a run
/// applies them: its `retention:`, which deletes whole records first, then
/// its lifecycle's `purge:`, then each field's `retention:` in field
/// order. `sign_in` are, for each entity someone signs in as, the tables
/// of [`SIGN_IN_STATE`] its store holds, and `granting` the entities that
/// own OAuth grants, whose grants go with each record either deletes
/// (chunk K12c).
pub(crate) fn plans(
    model: &DataModel,
    entity: &EntityModel,
    setting: &dyn Fn(&str) -> Option<u32>,
    (sign_in, granting): (&SignInState, &[GrantOwner]),
) -> Vec<PurgePlan> {
    let mut out = Vec::new();
    if let Some(retention) = &entity.retention
        && let Some(found) = expired(model, entity, retention, setting, (sign_in, granting))
    {
        out.push(found);
    }
    out.extend(plan(model, entity, setting, granting));
    for field in &entity.fields {
        if let Some(retention) = &field.retention
            && let Some(found) = cleared(entity, field, retention, setting)
        {
            out.push(found);
            // The copies its history keeps go on the same schedule (area
            // 16, "A field with its own retention"; chunk B16).
            if let Some(found) = audited_field(entity, field, retention, setting) {
                out.push(found);
            }
        }
    }
    if let Some(found) = audited(entity, setting) {
        out.push(found);
    }
    out
}

/// For each entity someone signs in as, the tables of [`SIGN_IN_STATE`]
/// its store holds, each with the column holding their `id`.
pub(crate) type SignInState = std::collections::BTreeMap<String, Vec<(&'static str, &'static str)>>;

/// `entity`'s `audit: { retention: }` (area 16, "Audit trail"; chunk
/// B11): the oldest entries of its history written before the cutoff, by
/// the entity's born name, which its entries are kept under.
fn audited(entity: &EntityModel, setting: &dyn Fn(&str) -> Option<u32>) -> Option<PurgePlan> {
    let retention = entity.audit.as_ref()?.retention.as_ref()?;
    let store = entity.store.clone()?;
    let mut purging = Purging::default();
    let born = purging.param(
        PurgeSource::Stored(jadpo_std::SqlValue::Text(entity.born.clone())),
        SqlType::Text,
    );
    let cutoff = purging.param(PurgeSource::Cutoff, SqlType::Timestamp);
    Some(PurgePlan {
        counted: None,
        clears: Vec::new(),
        entity: entity.name.clone(),
        kind: PurgeKind::Audit,
        store,
        sql: text::audit_purge(&born, &cutoff, PURGE_BATCH),
        params: purging.params,
        after: 0,
        after_setting: Some(setting(&retention.setting)?),
    })
}

/// `field`'s retention on `entity`'s history, when it is audited (area
/// 16, "A field with its own retention"; chunk B16): each entry's copy of
/// the field blanked once the `since:` it was kept under is older than the
/// cutoff, whether its record is there or not.
fn audited_field(
    entity: &EntityModel,
    field_model: &FieldModel,
    retention: &RetentionModel,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<PurgePlan> {
    entity.audit.as_ref()?;
    let store = entity.store.clone()?;
    let mut purging = Purging::default();
    let born = purging.param(
        PurgeSource::Stored(jadpo_std::SqlValue::Text(entity.born.clone())),
        SqlType::Text,
    );
    let cutoff = purging.param(PurgeSource::Cutoff, SqlType::Timestamp);
    Some(PurgePlan {
        counted: None,
        clears: Vec::new(),
        entity: entity.name.clone(),
        kind: PurgeKind::AuditField(field_model.name.clone()),
        store,
        sql: text::audit_field_expiry(&born, &field_model.name, &cutoff, PURGE_BATCH),
        params: purging.params,
        after: 0,
        after_setting: Some(setting(&retention.setting)?),
    })
}

/// `entity`'s retention: on a time-series entity, its partitions wholly
/// older than the cutoff, dropped (chunk TS2); on any other, the oldest
/// records, hidden or not, whose `since:` field is older than the cutoff,
/// deleted with what cascades from them, and with the sign-in state of every record deleted, or reached
/// through a cascade (chunk P4), of an entity someone signs in as. The
/// check refuses a retention a `restricted` reference could hold, so none
/// is left out here; one that did would make its batch fail on its
/// foreign key rather than keep the record unseen.
fn expired(
    model: &DataModel,
    entity: &EntityModel,
    retention: &RetentionModel,
    setting: &dyn Fn(&str) -> Option<u32>,
    (sign_in, granting): (&SignInState, &[GrantOwner]),
) -> Option<PurgePlan> {
    let store = entity.store.clone()?;
    let since = field(entity, &retention.since)?;
    let mut purging = Purging::default();
    let cutoff = purging.param(PurgeSource::Cutoff, column_type(since)?.param());
    // A time-series entity's records go a partition at a time (chunk
    // TS2): nothing refers to them, so nothing cascades and nobody signs
    // in as one.
    if entity
        .time_series
        .as_ref()
        .is_some_and(|series| series.time == retention.since)
    {
        return Some(PurgePlan {
            counted: Some(text::partition_records(
                &entity.table,
                &since.column,
                &cutoff,
            )),
            clears: Vec::new(),
            entity: entity.name.clone(),
            kind: PurgeKind::Partitions,
            store,
            sql: text::drop_partitions(&entity.table, &cutoff),
            params: purging.params,
            after: 0,
            after_setting: Some(setting(&retention.setting)?),
        });
    }
    let conditions = vec![text::less_than(&since.column, &cutoff)];
    let sql = text::purge(&entity.table, &conditions, &since.column, PURGE_BATCH);
    let now = grants_reached(model, entity, granting)
        .then(|| purging.param(PurgeSource::Now, SqlType::Timestamp));
    let sql = signing_out(
        model,
        entity,
        &sql,
        sign_in,
        &[],
        (granting, now.as_deref()),
    )
    .unwrap_or(sql);
    Some(PurgePlan {
        counted: None,
        clears: Vec::new(),
        entity: entity.name.clone(),
        kind: PurgeKind::Retention,
        store,
        sql,
        params: purging.params,
        after: 0,
        after_setting: Some(setting(&retention.setting)?),
    })
}

/// `delete`, a statement deleting records of `entity` and returning their
/// `id`s, with the sign-in state of each record it deletes, or reaches
/// through a cascade, of an entity someone signs in as, deleted in the
/// same statement (area 8, "Deleting someone who signs in"; chunk
/// 10.13b), as retention and erasure delete it, giving back `giving`
/// after each `id` as `delete` does (chunk Q15). `None` when it deletes no
/// one who signs in, so the statement stays as it is.
///
/// With `now`, the placeholder of the time it runs, it takes the OAuth
/// grants of each record it deletes or reaches that `granting` says owns
/// some too, moving those a provider revokes to be revoked from `now`
/// (area 11, "A grant follows its owner's record"; chunk K12c); give `now`
/// whenever [`grants_reached`] says so.
pub(crate) fn signing_out(
    model: &DataModel,
    entity: &EntityModel,
    delete: &str,
    sign_in: &SignInState,
    giving: &[String],
    (granting, now): (&[GrantOwner], Option<&str>),
) -> Option<String> {
    let (reached, cascades) = cascades_from(model, entity)?;
    let mut removed = Vec::new();
    for (at, name) in reached.iter().enumerate() {
        for (table, column) in sign_in.get(name).into_iter().flatten() {
            removed.push((at, *table, *column));
        }
    }
    let granted = match now {
        Some(now) => granted(&reached, entity, granting, now),
        None => Vec::new(),
    };
    if removed.is_empty() && granted.is_empty() {
        return None;
    }
    // Only the cascades that lead to someone who signs in, or to a record
    // owning grants, are followed.
    let ends: Vec<usize> = removed
        .iter()
        .map(|(entity, ..)| *entity)
        .chain(granted.iter().map(|granted| granted.entity))
        .collect();
    let leading = leading_to(&cascades, &ends);
    Some(text::with_removed_granted(
        delete, &leading, &removed, giving, &granted,
    ))
}

/// Whether deleting a record of `entity` deletes one, its own or one a
/// cascade reaches, that owns OAuth grants in its store (chunk K12c): its
/// statement then needs the time it runs.
pub(crate) fn grants_reached(
    model: &DataModel,
    entity: &EntityModel,
    granting: &[GrantOwner],
) -> bool {
    cascades_from(model, entity)
        .is_some_and(|(reached, _)| !granted(&reached, entity, granting, "").is_empty())
}

/// The grants each of `reached`, numbered by place, owns in `entity`'s
/// store, revoked from `now`.
fn granted<'m>(
    reached: &[String],
    entity: &EntityModel,
    granting: &'m [GrantOwner],
    now: &'m str,
) -> Vec<text::Granted<'m>> {
    let Some(store) = entity.store.as_deref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (at, name) in reached.iter().enumerate() {
        for owner in granting
            .iter()
            .filter(|owner| owner.entity == *name && owner.store == store)
        {
            out.push(text::Granted {
                entity: at,
                connections: owner.connections.as_slice(),
                revocable: owner.revocable.as_slice(),
                now,
            });
        }
    }
    out
}

/// The entities deleting a record of `entity` cascades to, its own first,
/// each numbered by its place, and each cascading reference followed, as
/// the walk of [`not_held_anywhere`] numbers them.
pub(crate) fn cascades_from<'m>(
    model: &'m DataModel,
    entity: &EntityModel,
) -> Option<(Vec<String>, Vec<Cascade<'m>>)> {
    let mut reached: Vec<String> = vec![entity.name.clone()];
    let mut cascades: Vec<Cascade<'m>> = Vec::new();
    let mut at = 0;
    while let Some(current) = reached.get(at).cloned() {
        for (child, field_name, on_delete) in referring(model, &current) {
            if on_delete != Some(OnDelete::Cascade) {
                continue;
            }
            let holder = model.entity(&child)?;
            let number = match reached.iter().position(|name| *name == child) {
                Some(number) => number,
                None => {
                    reached.push(child.clone());
                    reached.len() - 1
                }
            };
            cascades.push(Cascade {
                from: at,
                to: number,
                table: holder.table.as_str(),
                column: field(holder, &field_name)?.column.as_str(),
            });
        }
        at += 1;
    }
    Some((reached, cascades))
}

/// The cascades of `cascades` on a way to one of the entities `ends`
/// numbers: each one whose end leads, through cascades, to one of them.
fn leading_to<'m>(cascades: &[Cascade<'m>], ends: &[usize]) -> Vec<Cascade<'m>> {
    let mut wanted: std::collections::BTreeSet<usize> = ends.iter().copied().collect();
    loop {
        let before = wanted.len();
        for cascade in cascades {
            if wanted.contains(&cascade.to) {
                wanted.insert(cascade.from);
            }
        }
        if wanted.len() == before {
            break;
        }
    }
    cascades
        .iter()
        .filter(|cascade| wanted.contains(&cascade.to))
        .cloned()
        .collect()
}

/// `field`'s retention: its value cleared on the oldest records, hidden or
/// not, that hold one and whose `since:` field is older than the cutoff,
/// every `Generated.on_change` field set to the run's time, since the
/// record changes.
fn cleared(
    entity: &EntityModel,
    field_model: &FieldModel,
    retention: &RetentionModel,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<PurgePlan> {
    let store = entity.store.clone()?;
    let since = field(entity, &retention.since)?;
    let mut purging = Purging::default();
    let cutoff = purging.param(PurgeSource::Cutoff, column_type(since)?.param());
    let columns: Vec<String> = field_model
        .columns()
        .into_iter()
        .map(|(column, _)| column)
        .collect();
    if columns.is_empty() {
        return None;
    }
    let mut set: Vec<(String, String)> = Vec::new();
    for changed in &entity.fields {
        if changed.generated == Some(jadpo_std::Generated::OnChange) {
            let now = purging.param(PurgeSource::Now, column_type(changed)?.param());
            set.push((changed.column.clone(), now));
        }
    }
    let held: Vec<&str> = columns.iter().map(String::as_str).collect();
    let conditions = vec![
        text::any_present(&held),
        text::less_than(&since.column, &cutoff),
    ];
    let mut sql = text::clear(
        &entity.table,
        &columns,
        &set,
        &conditions,
        &since.column,
        PURGE_BATCH,
    );
    // Each copy the cleared records' entries hold goes with the value.
    if entity.audit.is_some() {
        let born = purging.param(
            PurgeSource::Stored(jadpo_std::SqlValue::Text(entity.born.clone())),
            SqlType::Text,
        );
        sql = text::with_history_copies_blanked(&sql, &born, &field_model.name);
    }
    Some(PurgePlan {
        counted: None,
        clears: Vec::new(),
        entity: entity.name.clone(),
        kind: PurgeKind::FieldRetention(field_model.name.clone()),
        store,
        sql,
        params: purging.params,
        after: 0,
        after_setting: Some(setting(&retention.setting)?),
    })
}

/// What a field's `retention:` on an event or an email clears (area 15,
/// "On a field"; chunk P13), in each of `stores`, the stores whose schema
/// holds the runtime's outbox, each with whether it holds parked queue
/// messages too: the field's value, replaced with JSON `null` in the
/// payload of each outbox row of the event whose `since:` field is older
/// than the cutoff, and in the body of each message parked as the event
/// that is a JSON object whose `since:` reads as a time. The rows stay,
/// with their deliveries, so a delivery still waiting reads `none`. The
/// field's and `since:`'s names are bound, as the payload's keys, and a
/// `since:` that isn't a time leaves its row alone rather than failing the
/// batch.
pub(crate) fn event_field(
    found: &EventRetention,
    stores: &[(String, bool)],
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Vec<PurgePlan> {
    let Some(after_setting) = setting(&found.retention.setting) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (store, parked) in stores {
        let tables = [
            (PurgeKind::EventField(found.field.clone()), true),
            (PurgeKind::ParkedField(found.field.clone()), *parked),
        ];
        for (kind, held) in tables {
            if !held {
                continue;
            }
            let mut purging = Purging::default();
            let stored = |purging: &mut Purging, text: &str| {
                purging.param(
                    PurgeSource::Stored(jadpo_std::SqlValue::Text(text.to_string())),
                    SqlType::Text,
                )
            };
            let event = stored(&mut purging, found.key.as_str());
            let field = stored(&mut purging, &found.field);
            let since = stored(&mut purging, &found.retention.since);
            let cutoff = purging.param(PurgeSource::Cutoff, SqlType::Timestamp);
            let sql = match kind {
                PurgeKind::EventField(_) => text::outbox_field_expiry(
                    jadpo_std::system::OUTBOX.table,
                    &event,
                    &field,
                    &since,
                    &cutoff,
                    PURGE_BATCH,
                ),
                _ => text::parked_field_expiry(
                    jadpo_std::system::PARKED_MESSAGES.table,
                    &event,
                    &field,
                    &since,
                    &cutoff,
                    PURGE_BATCH,
                ),
            };
            out.push(PurgePlan {
                counted: None,
                clears: Vec::new(),
                entity: found.target().to_string(),
                kind,
                store: store.clone(),
                sql,
                params: purging.params,
                after: 0,
                after_setting: Some(after_setting),
            });
        }
    }
    out
}

/// `entity`'s purge, when its lifecycle has one.
pub(crate) fn plan(
    model: &DataModel,
    entity: &EntityModel,
    setting: &dyn Fn(&str) -> Option<u32>,
    granting: &[GrantOwner],
) -> Option<PurgePlan> {
    let lifecycle = entity.lifecycle.as_ref()?;
    let purge = lifecycle.purge.as_ref()?;
    let visible = lifecycle.visible.as_ref()?;
    let store = entity.store.clone()?;
    let since = field(entity, &purge.since)?;
    let mut purging = Purging::default();
    let cutoff = purging.param(PurgeSource::Cutoff, column_type(since)?.param());
    let mut conditions = vec![
        // Hidden: `visible:` doesn't hold.
        jadpo_sql::condition(&mut purging, entity, visible, true)?,
        text::less_than(&since.column, &cutoff),
    ];
    match held_by(model, &entity.name) {
        Some(paths) => {
            for path in paths {
                conditions.push(not_held(model, entity, &path)?);
            }
        }
        None => conditions.push(not_held_anywhere(model, entity)?),
    }
    let sql = text::purge(&entity.table, &conditions, &since.column, PURGE_BATCH);
    // The grants of every record it purges go with it, as any other
    // deletion's do (chunk K12c).
    let sql = match grants_reached(model, entity, granting) {
        true => {
            let now = purging.param(PurgeSource::Now, SqlType::Timestamp);
            signing_out(
                model,
                entity,
                &sql,
                &SignInState::new(),
                &[],
                (granting, Some(&now)),
            )
            .unwrap_or(sql)
        }
        false => sql,
    };
    Some(PurgePlan {
        counted: None,
        clears: Vec::new(),
        entity: entity.name.clone(),
        kind: PurgeKind::Hidden,
        store,
        sql,
        params: purging.params,
        after: i64::try_from(purge.after).ok()?,
        after_setting: match &purge.setting {
            Some(name) => Some(setting(name)?),
            None => None,
        },
    })
}

/// Each way a `restricted` reference can hold a record of `entity`: the
/// references followed from it, each `(holder, field)`, through
/// references that cascade, ending at one that is restricted. Every path
/// is kept, so a record reached two ways is checked both ways; `None` when
/// a cascade leads back to an entity already on its path (a folder inside
/// a folder), which no fixed number of joins follows.
fn held_by(model: &DataModel, entity: &str) -> Option<Vec<Vec<(String, String)>>> {
    let mut out = Vec::new();
    let mut stack: Vec<(String, Vec<(String, String)>)> = vec![(entity.to_string(), Vec::new())];
    while let Some((current, path)) = stack.pop() {
        for (child, field_name, on_delete) in referring(model, &current) {
            let mut next = path.clone();
            next.push((child.clone(), field_name));
            match on_delete {
                Some(OnDelete::Restricted) | None => out.push(next),
                Some(OnDelete::Cascade) => {
                    let looped = child == entity || path.iter().any(|(holder, _)| *holder == child);
                    if looped {
                        return None;
                    }
                    stack.push((child, next));
                }
                Some(OnDelete::Cleared) => {}
            }
        }
    }
    Some(out)
}

/// Each reference to `target`: its entity, its field and what deleting
/// the target does to it.
pub(crate) fn referring(
    model: &DataModel,
    target: &str,
) -> Vec<(String, String, Option<OnDelete>)> {
    let mut out = Vec::new();
    for child in &model.entities {
        for field in &child.fields {
            // One that says nothing is a person's in another store (area
            // 15; chunk P4c), which no statement here can read.
            if let Some(reference) = &field.reference
                && reference.target == target
                && reference.on_delete.is_some()
            {
                out.push((child.name.clone(), field.name.clone(), reference.on_delete));
            }
        }
    }
    out
}

/// `NOT EXISTS` a record a `restricted` reference holds among those
/// deleting this one would cascade to, however deep and wherever the
/// cascades lead back: a recursive query walks every cascading reference
/// from the record (each record once, so a loop in the data ends too),
/// tagging each record it reaches with its entity's number, then asks
/// whether any restricted reference holds one.
fn not_held_anywhere(model: &DataModel, entity: &EntityModel) -> Option<String> {
    // The entities deleting one cascades to, the record's own first.
    let mut reached: Vec<String> = vec![entity.name.clone()];
    let mut cascades: Vec<Cascade<'_>> = Vec::new();
    let mut holds: Vec<Hold<'_>> = Vec::new();
    let mut at = 0;
    while let Some(current) = reached.get(at).cloned() {
        for (child, field_name, on_delete) in referring(model, &current) {
            let holder = model.entity(&child)?;
            let column = field(holder, &field_name)?.column.as_str();
            let table = holder.table.as_str();
            match on_delete {
                Some(OnDelete::Cascade) => {
                    let number = match reached.iter().position(|name| *name == child) {
                        Some(number) => number,
                        None => {
                            reached.push(child.clone());
                            reached.len() - 1
                        }
                    };
                    cascades.push(Cascade {
                        from: at,
                        to: number,
                        table,
                        column,
                    });
                }
                Some(OnDelete::Restricted) | None => holds.push(Hold {
                    entity: at,
                    table,
                    column,
                }),
                Some(OnDelete::Cleared) => {}
            }
        }
        at += 1;
    }
    Some(text::not_held_anywhere(&entity.table, &cascades, &holds))
}

/// `NOT EXISTS` a record holding this one through `path`.
fn not_held(model: &DataModel, entity: &EntityModel, path: &[(String, String)]) -> Option<String> {
    let mut steps = Vec::new();
    for (holder, field_name) in path {
        let holder = model.entity(holder)?;
        steps.push((
            holder.table.as_str(),
            field(holder, field_name)?.column.as_str(),
        ));
    }
    Some(text::not_held(&entity.table, &steps))
}

/// What the field key's re-seal reads and writes of each sealed field (area
/// 15, "Rotating the key"; chunk P9): every sealed field of every entity in
/// a store, in name order, then the calls `ai: { keep_content: }` keeps in
/// `kept_in` (chunk K6).
pub(crate) fn reseals(
    model: &DataModel,
    kept_in: Option<&str>,
) -> Vec<jadpo_std::write::ResealPlan> {
    let mut out = Vec::new();
    for entity in &model.entities {
        let Some(store) = &entity.store else {
            continue;
        };
        for field in &entity.fields {
            if field.sealed.is_none() {
                continue;
            }
            out.push(jadpo_std::write::ResealPlan {
                field: format!("{}.{}", entity.name, field.name),
                store: store.clone(),
                bound: crate::queries::sealed_bound(entity, field),
                select: text::reseal_select(
                    &entity.table,
                    &field.column,
                    jadpo_std::write::RESEAL_BATCH,
                ),
                update: text::reseal_update(&entity.table, &field.column),
                count: text::reseal_count(&entity.table, &field.column),
                probe: text::reseal_probe(
                    &entity.table,
                    &field.column,
                    jadpo_std::write::KEY_PROBE,
                ),
            });
        }
        // The secrets of the addresses its records register for outgoing
        // webhooks, sealed beside them (area 16; chunk C1b): its own
        // alone, since another entity's records may keep theirs in the
        // same table (chunk C1c).
        if entity.webhooks {
            let table = jadpo_std::system::WEBHOOK_ADDRESSES.table;
            out.push(jadpo_std::write::ResealPlan {
                field: format!("{}.{}", entity.name, jadpo_std::outgoing::SECTION),
                store: store.clone(),
                bound: jadpo_std::outgoing::SECRET_BOUND.to_string(),
                select: jadpo_sql::outgoing::reseal_select(
                    &entity.table,
                    jadpo_std::write::RESEAL_BATCH,
                ),
                update: text::reseal_update(table, "secret"),
                count: jadpo_sql::outgoing::reseal_count(&entity.table),
                probe: jadpo_sql::outgoing::reseal_probe(
                    &entity.table,
                    jadpo_std::write::KEY_PROBE,
                ),
            });
        }
    }
    if let Some(store) = kept_in {
        let table = jadpo_std::system::AI_CONTENT.table;
        for (column, bound) in [
            ("messages", jadpo_std::ai::KEPT_MESSAGES_BOUND),
            ("answer", jadpo_std::ai::KEPT_ANSWER_BOUND),
        ] {
            out.push(jadpo_std::write::ResealPlan {
                field: format!("ai.keep_content.{column}"),
                store: store.to_string(),
                bound: bound.to_string(),
                select: text::reseal_select(table, column, jadpo_std::write::RESEAL_BATCH),
                update: text::reseal_update(table, column),
                count: text::reseal_count(table, column),
                probe: text::reseal_probe(table, column, jadpo_std::write::KEY_PROBE),
            });
        }
    }
    out
}

/// Every purge and retention `model`'s entities run where schedules run,
/// and each event's or email's field's retention, which clears the value
/// in each store keeping an outbox (area 15; chunk P13).
pub(crate) fn project_purges(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    model: &DataModel,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Vec<PurgePlan> {
    // Someone who signs in goes with their sign-in state, in the
    // tables their store holds (area 15; chunks P2 and P4).
    let sign_in = sign_in_state(db, project);
    // A record owning OAuth grants goes with them (chunk K12c).
    let granting = crate::writes::granting_entities(db, project);
    let mut purges: Vec<PurgePlan> = model
        .entities
        .iter()
        .flat_map(|entity| plans(model, entity, setting, (&sign_in, &granting)))
        .collect();
    let schema = jadpo_check::data::schema(db, project);
    let outboxes: Vec<(String, bool)> = schema
        .stores
        .iter()
        .filter(|(_, store)| store.tables.contains_key(jadpo_std::system::OUTBOX.table))
        .map(|(name, store)| {
            (
                name.clone(),
                store
                    .tables
                    .contains_key(jadpo_std::system::PARKED_MESSAGES.table),
            )
        })
        .collect();
    for found in jadpo_check::data::event_retention::event_retentions(db, project).iter() {
        purges.extend(event_field(found, &outboxes, setting));
    }
    purges
}
