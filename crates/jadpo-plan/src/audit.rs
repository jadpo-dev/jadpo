//! The audit trail's plans (area 16, "Audit trail"; chunk B11), which
//! both executors run through the runtime: what each write of an audited
//! entity records beside its statement ([`Planner::audit`]), what a
//! delete records of the audited records its cascade changes
//! ([`Planner::cascades`], chunk B16), and what an audited entity's
//! `history` reads ([`histories`]). The retention of its entries, and of a
//! field's copies in them, are purge plans ([`crate::purge`]), and a
//! person's erasure deletes the entries of every record it deletes and
//! erases their values in those of the records it keeps
//! ([`crate::writes`]).

use jadpo_check::data::{EntityModel, FieldModel};
use jadpo_check::lookups::Lookup;
use jadpo_check::policy::Effect;
use jadpo_graph::{Key, TypeRef};
use jadpo_sql::statement as text;
use jadpo_std::audit::{
    AuditBefore, AuditCascade, AuditPlan, AuditedField, CascadePlan, HistoryPlan,
};
use jadpo_std::read::{Source, SqlType};
use jadpo_std::write::{WriteOp, WriteSource};

use crate::policy::Row;
use crate::queries::{Planner, Reach, Statement, tag};
use crate::types::Types;

impl Planner<'_> {
    /// What a write of `op` to `entity` records, when it is audited: the
    /// record before it, read by the `id` from `id` for an update or a
    /// delete, and the fields an entry holds. `Some(None)` when `entity`
    /// keeps no history; `None` when a field can't be read back.
    pub(crate) fn audit(
        &mut self,
        entity: &EntityModel,
        op: WriteOp,
        transition: bool,
        id: Option<WriteSource>,
    ) -> Option<Option<AuditPlan>> {
        if entity.audit.is_none() {
            return Some(None);
        }
        let policy = self.access.entity(&entity.name);
        let mut fields = Vec::new();
        for field in &entity.fields {
            // The record's `id` is the entry's, and a field no request may
            // touch is left out of its history (area 16).
            let server_only = policy
                .and_then(|policy| policy.field(&field.name))
                .is_some_and(|field| field.server_only);
            if field.name == "id" || server_only {
                continue;
            }
            // A password's hash never leaves the server, so its history
            // says only that it changed (chunk B16).
            let password_hash = jadpo_check::types::holds_password_hash(self.lookup, &field.ty);
            fields.push(AuditedField {
                name: field.name.clone(),
                json: self.audited_json(entity, field),
                sealed: field.sealed.is_some() || password_hash,
                hashed: self.personal_category(entity, &field.name).is_some(),
                since: field
                    .retention
                    .as_ref()
                    .map(|retention| retention.since.clone()),
            });
        }
        let columns: Vec<String> = entity
            .fields
            .iter()
            .flat_map(|field| field.columns().into_iter().map(|(column, _)| column))
            .collect();
        // A lifecycle's `delete` runs its transition, which keeps the
        // record: locked as an update locks it, and read again after.
        let removes = op == WriteOp::Delete && !transition;
        let read = |planner: &mut Self, id: &WriteSource| -> Option<AuditBefore> {
            Some(AuditBefore {
                sql: text::audit_before(&columns, &entity.table, removes),
                id: id.clone(),
                returned: planner.returned(entity)?,
            })
        };
        let (before, after) = match (op, &id) {
            (WriteOp::Create, _) | (_, None) => (None, None),
            (WriteOp::Delete, Some(id)) if transition => {
                (Some(read(self, id)?), Some(read(self, id)?))
            }
            (_, Some(id)) => (Some(read(self, id)?), None),
        };
        Some(Some(AuditPlan {
            entity: entity.name.clone(),
            born: entity.born.clone(),
            before,
            after,
            fields,
            subscribers: Vec::new(),
        }))
    }

    /// The codec a JSON-held field of `entity` is kept in its history with:
    /// its own, writing each `File` it holds, however deep, as its id, name,
    /// size and digest (area 16, "Files in a history"; chunk B16).
    fn audited_json(&self, entity: &EntityModel, field: &FieldModel) -> Option<u32> {
        field.json.as_ref()?;
        let id = self.types.graph().named(
            jadpo_graph::Kind::Field,
            &format!("{}.{}", entity.name, field.name),
        )?;
        self.json_number(crate::routes::files_as_audited(
            crate::queries::stored_json(
                field,
                TypeRef::Field(self.types.graph().node(id).key.clone()),
            ),
        ))
    }

    /// What a delete of a record of `entity` records of the audited records
    /// its cascade deletes or changes, each an entry of its own in the same
    /// transaction, naming the delete (area 16, "Changes a delete's cascade
    /// makes"; chunk B16): `Some(None)` when it reaches none, or for
    /// anything but a delete by `id` that removes the record; `None` when a
    /// record can't be read back.
    pub(crate) fn cascades(
        &mut self,
        entity: &EntityModel,
        op: WriteOp,
        transition: bool,
        id: Option<WriteSource>,
    ) -> Option<Option<CascadePlan>> {
        let (WriteOp::Delete, false, Some(id)) = (op, transition, id) else {
            return Some(None);
        };
        let model = self.model;
        if !model.entities.iter().any(|held| held.audit.is_some()) {
            return Some(None);
        }
        let (reached, cascades) = crate::purge::cascades_from(model, entity)?;
        let mut out = Vec::new();
        // The records it deletes, the deleted record's own entity's but
        // the record itself among them.
        for (at, name) in reached.iter().enumerate() {
            let held = model.entity(name)?;
            if held.audit.is_some() && (at > 0 || cascades.iter().any(|edge| edge.to == 0)) {
                out.push(self.cascade_read(
                    held,
                    &cascades,
                    text::CascadeRead::Deleted { entity: at },
                )?);
            }
        }
        // The records it keeps, a reference to one it deletes cleared:
        // each audited holder once, however many of its references it
        // clears.
        let mut cleared: Vec<(String, Vec<(String, usize)>)> = Vec::new();
        for (at, name) in reached.iter().enumerate() {
            for (holder, field_name, on_delete) in crate::purge::referring(model, name) {
                let held = model.entity(&holder)?;
                if on_delete != Some(jadpo_std::OnDelete::Cleared) || held.audit.is_none() {
                    continue;
                }
                let column = crate::queries::field(held, &field_name)?.column.clone();
                match cleared.iter_mut().find(|(name, _)| *name == holder) {
                    Some((_, references)) => references.push((column, at)),
                    None => cleared.push((holder, vec![(column, at)])),
                }
            }
        }
        for (holder, references) in &cleared {
            let held = model.entity(holder)?;
            let read = text::CascadeRead::Cleared {
                references,
                entity: reached.iter().position(|reached| reached == holder),
            };
            out.push(self.cascade_read(held, &cascades, read)?);
        }
        if out.is_empty() {
            return Some(None);
        }
        Some(Some(CascadePlan {
            entity: entity.name.clone(),
            born: entity.born.clone(),
            id,
            reached: out,
        }))
    }

    /// What a delete's cascade reads of `held`'s records as `read` says.
    fn cascade_read(
        &mut self,
        held: &EntityModel,
        cascades: &[text::Cascade<'_>],
        read: text::CascadeRead<'_>,
    ) -> Option<AuditCascade> {
        let deletes = matches!(read, text::CascadeRead::Deleted { .. });
        let op = if deletes {
            WriteOp::Delete
        } else {
            WriteOp::Update
        };
        let plan = self.audit(held, op, false, None)??;
        let columns: Vec<String> = held
            .fields
            .iter()
            .flat_map(|field| field.columns().into_iter().map(|(column, _)| column))
            .collect();
        Some(AuditCascade {
            plan,
            sql: text::cascade_reach(&held.table, &columns, cascades, read),
            returned: self.returned(held)?,
            after: (!deletes).then(|| text::audit_before(&columns, &held.table, false)),
        })
    }

    /// `entity`'s `history`, when it is audited: whether the caller may
    /// read the record, under its lifecycle and its `read` grant, and each
    /// field whose own `policy:` narrows who reads it.
    fn history(&mut self, entity: &EntityModel) -> Option<HistoryPlan> {
        entity.audit.as_ref()?;
        let store = entity.store.clone()?;
        let mut statement = Statement::default();
        let id = statement.param(
            Source::Arg {
                index: 0,
                path: Vec::new(),
            },
            SqlType::Uuid,
        );
        let mut conditions = vec![text::equal("id", &id)];
        conditions.extend(self.access(&mut statement, entity, Reach::Read)?);
        let granted = self.policy(&mut statement, entity, Effect::Read, &Row::Table)?;
        if granted != jadpo_sql::policy::ANYONE {
            conditions.push(granted);
        }
        let mut grants = Vec::new();
        let mut restricted = Vec::new();
        let mut fields = Vec::new();
        let policy = self.access.entity(&entity.name);
        for field in &entity.fields {
            // A field no request may touch is never kept in a history.
            let server_only = policy
                .and_then(|policy| policy.field(&field.name))
                .is_some_and(|field| field.server_only);
            if field.name == "id" || server_only {
                continue;
            }
            fields.push(field.name.clone());
            if let Some(grant) = self.field_policy(
                &mut statement,
                entity,
                &field.name,
                Effect::Read,
                &Row::Table,
            )? {
                grants.push(grant);
                restricted.push(field.name.clone());
            }
        }
        let mut access = text::history_access(&entity.table, &grants);
        text::where_clause(&mut access, &conditions, "");
        Some(HistoryPlan {
            store,
            born: entity.born.clone(),
            access,
            params: statement.into_params(),
            restricted,
            fields,
            tag: tag(&Key::from_text(format!("history {}", entity.born))),
            // An entry keeps the entity whose delete caused it by its born
            // name, given by its name now.
            causes: self
                .model
                .entities
                .iter()
                .filter(|cause| cause.born != cause.name)
                .map(|cause| (cause.born.clone(), cause.name.clone()))
                .collect(),
        })
    }
}

/// Each audited entity's `history`, by the entity's key, in key order.
pub(crate) fn histories(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &std::cell::RefCell<Vec<TypeRef>>,
) -> Vec<(Key, HistoryPlan)> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    let mut out: Vec<(Key, HistoryPlan)> = model
        .entities
        .iter()
        .filter_map(|entity| {
            let key = planner.types.named(&entity.name)?;
            Some((key, planner.history(entity)?))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The identity keys of the subscribers `AuditEntryRecorded` is delivered
/// to, in key order: an application's own, since no package's subscriber
/// hears an event its app emits.
pub(crate) fn subscribers(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<String> {
    let mut out = subscribers_of(db, project, jadpo_std::audit::AUDIT_EVENT_KEY);
    // Each connection `publishing:` sends it through hears it too (area
    // 16, "Sending audit entries elsewhere").
    out.extend(
        jadpo_check::published::publishing(db, project)
            .of_event(jadpo_std::audit::AUDIT_EVENT_KEY)
            .map(|(connection, _)| {
                jadpo_std::publishing::subscriber(connection, jadpo_std::audit::AUDIT_EVENT_KEY)
            }),
    );
    out.sort();
    out
}

/// The identity keys of an application's own subscribers of the built-in
/// event whose key is `event`, in key order.
pub(crate) fn subscribers_of(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    event: &str,
) -> Vec<String> {
    let mut out: Vec<String> = jadpo_check::events::subscribers(db, project)
        .iter()
        .filter(|model| model.event.as_str() == event && model.package.is_none())
        .map(|model| model.key.as_str().to_string())
        .collect();
    out.sort();
    out
}

/// Gives each audited write in `writes` and in the erasure tests' makes
/// its entity's subscribers, which its entries are emitted to as
/// `AuditEntryRecorded` (area 16, "Sending audit entries elsewhere").
pub(crate) fn attach_subscribers(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    writes: &mut [crate::WriteSitePlan],
    erasure_tests: &mut [jadpo_std::testing::ErasureTest],
) {
    let audit_subscribers = subscribers(db, project);
    let erasure_creates = erasure_tests
        .iter_mut()
        .flat_map(|test| test.makes.iter_mut().map(|making| &mut making.create));
    for plan in writes
        .iter_mut()
        .map(|write| &mut write.plan)
        .chain(erasure_creates)
    {
        if let Some(audit) = &mut plan.audit {
            audit.subscribers = audit_subscribers.clone();
        }
        for reached in plan
            .cascades
            .iter_mut()
            .flat_map(|cascades| &mut cascades.reached)
        {
            reached.plan.subscribers = audit_subscribers.clone();
        }
    }
}
