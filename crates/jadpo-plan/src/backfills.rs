//! The latest migration's backfills that `jadpo migrate apply` works out
//! in Jadpo (chunk 5.6b2), each a callable of its own numbered after every
//! callable the project declares, and the JSON each reads and writes.

use std::collections::HashMap;
use std::sync::Arc;

use jadpo_db::{Db, Project};
use jadpo_graph::{Graph, Key, Kind, TypeRef};

use crate::declared::Found;
use crate::{BackfillPlan, MigrationJson, Types, ValidatorId, json_number};

/// Each backfill worked out in Jadpo, with what its plan is finished from.
#[derive(Default)]
pub(crate) struct Backfills {
    /// Each backfill, keyed by its migration and field.
    pub(crate) plans: Vec<BackfillPlan>,
    /// The field each fills, by its entity's and its own name.
    pub(crate) fields: Vec<(String, String)>,
    /// The fields each reads, by their names now.
    pub(crate) reads: Vec<Vec<Option<String>>>,
    /// The field and line each callable's frame names, by its key.
    pub(crate) lines: HashMap<Key, (String, u32)>,
    /// The rules across its entity's fields each holds records to.
    pub(crate) rules: Vec<Vec<jadpo_check::data::backfill::HeldTo>>,
}

/// Each backfill of the latest migration worked out in Jadpo, its
/// callable added to `found`; none unless `with_backfills`.
pub(crate) fn backfills(
    db: &dyn Db,
    project: Project,
    with_backfills: bool,
    found: &mut Vec<Found>,
) -> Backfills {
    let mut out = Backfills::default();
    if !with_backfills {
        return out;
    }
    for backfill in jadpo_check::data::migrations::jadpo_backfills(db, project) {
        let key = Key::new(
            Kind::Function,
            &format!("backfill {} {}", backfill.migration, backfill.field),
        );
        // A swapped field's conversion runs no code of its own
        // (chunk Q7).
        let swap = backfill.plan.swap.clone();
        out.plans.push(BackfillPlan {
            migration: backfill.migration.clone(),
            field: backfill.field.clone(),
            callable: if swap.is_some() {
                u32::MAX
            } else {
                found.len() as u32
            },
            reads: backfill
                .plan
                .reads
                .iter()
                .flat_map(|read| read.decode.iter().cloned())
                .collect(),
            held: Vec::new(),
            write: backfill.plan.write.clone(),
            validator: ValidatorId(0),
            refits: backfill.plan.refits.clone(),
            stored: backfill.plan.stored.clone(),
            swap: swap.clone(),
            params: u32::try_from(backfill.plan.params).unwrap_or(u32::MAX),
            rules: Vec::new(),
        });
        out.rules.push(backfill.plan.rules.clone());
        out.reads.push(
            backfill
                .plan
                .reads
                .iter()
                .map(|read| read.name.clone())
                .collect::<Vec<_>>(),
        );
        out.fields.push(backfill.plan.fills.clone());
        if swap.is_some() {
            continue;
        }
        out.lines
            .insert(key.clone(), (backfill.field.clone(), backfill.line));
        found.push((
            key,
            Kind::Function,
            backfill.file.clone(),
            Arc::clone(&backfill.plan.body),
        ));
    }
    out
}

/// Gives each backfill its field's validator, the rules across its
/// entity's fields it holds records to, and the rules each stored value
/// it reads is held to.
pub(crate) fn hold(db: &dyn Db, project: Project, types: &mut Types, backfills: &mut Backfills) {
    if backfills.plans.is_empty() {
        return;
    }
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    for (((backfill, (entity, field)), reads), held) in backfills
        .plans
        .iter_mut()
        .zip(&backfills.fields)
        .zip(&backfills.reads)
        .zip(&backfills.rules)
    {
        let key = jadpo_check::graph::field_key(&lookup, entity, std::slice::from_ref(field));
        backfill.validator = types.validator_id(&TypeRef::Field(key));
        // Each rule across the entity's fields it holds records to,
        // lowered as a write's is (chunk Q18).
        if !held.is_empty() {
            let across = types
                .named(entity)
                .map(|key| types.across(&TypeRef::Node(key)))
                .unwrap_or_default();
            backfill.rules = held
                .iter()
                .filter_map(|held| {
                    Some(jadpo_std::migration::HeldRule {
                        name: format!("{entity}.{}", held.name),
                        rule: across.iter().find(|r| r.name == held.name)?.clone(),
                        fields: held.fields.clone(),
                    })
                })
                .collect();
        }
        // Each stored value it reads is held to its field's rules,
        // as a query's read is (chunk 5.9d).
        // A field kept as JSON, by its codec (chunk Q3b).
        let json_read: Vec<bool> = {
            let mut out = Vec::new();
            for column in &backfill.reads {
                match column {
                    jadpo_std::read::Column::Part => {}
                    other => out.push(matches!(other, jadpo_std::read::Column::Json(_))),
                }
            }
            out
        };
        backfill.held = reads
            .iter()
            .zip(json_read.iter().chain(std::iter::repeat(&false)))
            .map(|(read, json)| {
                if *json {
                    return None;
                }
                let read = read.as_ref()?;
                let key =
                    jadpo_check::graph::field_key(&lookup, entity, std::slice::from_ref(read));
                Some(jadpo_std::read::FieldRules {
                    field: format!("{entity}.{read}"),
                    validator: types.validator_id(&TypeRef::Field(key)),
                })
            })
            .collect();
    }
}

/// Each structured field the latest migration reads or writes as JSON,
/// by its field's type, as a query reads it (chunk 5.9c), numbering in
/// `json_types` that, each swapped standard type kept inside JSON, and
/// each JSON-held field a backfill reads; none unless `with_backfills`.
pub(crate) fn migration_json(
    db: &dyn Db,
    project: Project,
    graph: &Graph,
    with_backfills: bool,
    backfills: &mut Backfills,
    json_types: &mut Vec<TypeRef>,
) -> Vec<MigrationJson> {
    let mut migration_json = Vec::new();
    if !with_backfills {
        return migration_json;
    }
    for stored in jadpo_check::data::migrations::stored_json_fields(db, project) {
        let Some(id) = graph.named(Kind::Field, &format!("{}.{}", stored.entity, stored.name))
        else {
            continue;
        };
        let mut ty = TypeRef::Field(graph.node(id).key.clone());
        // By the names born with, as its column stores it (area 5).
        if let Some(field) = jadpo_check::data::data_model(db, project)
            .entity(&stored.entity)
            .and_then(|entity| entity.fields.iter().find(|f| f.name == stored.name))
        {
            ty = crate::queries::stored_json(field, ty);
        }
        let number = json_number(json_types, ty);
        migration_json.push(MigrationJson {
            migration: stored.migration.clone(),
            field: stored.field.clone(),
            number: u32::try_from(number).unwrap_or(u32::MAX),
        });
    }
    // A swapped type inside a value kept as JSON is written, once
    // converted, by the standard type's own codec (chunk Q19).
    for backfill in backfills.plans.iter_mut() {
        if let Some(jadpo_std::migration::Swap {
            standard,
            held: jadpo_std::migration::Held::Inside { number, .. },
            ..
        }) = &mut backfill.swap
        {
            let ty = TypeRef::Std(standard.clone(), Vec::new());
            let at = json_number(json_types, ty);
            *number = u32::try_from(at).unwrap_or(u32::MAX);
        }
    }
    // A field kept as JSON that a backfill in Jadpo reads, by its
    // field's type, as a query reads it (chunk Q3b).
    let model = jadpo_check::data::data_model(db, project);
    for ((backfill, (entity, _)), names) in backfills
        .plans
        .iter_mut()
        .zip(&backfills.fields)
        .zip(&backfills.reads)
    {
        let mut names = names.iter();
        for column in backfill.reads.iter_mut() {
            if matches!(column, jadpo_std::read::Column::Part) {
                continue;
            }
            let name = names.next().cloned().flatten();
            let jadpo_std::read::Column::Json(number) = column else {
                continue;
            };
            let Some(name) = name else {
                continue;
            };
            let Some(id) = graph.named(Kind::Field, &format!("{entity}.{name}")) else {
                continue;
            };
            let mut ty = TypeRef::Field(graph.node(id).key.clone());
            if let Some(field) = model
                .entity(entity)
                .and_then(|e| e.fields.iter().find(|f| f.name == name))
            {
                ty = crate::queries::stored_json(field, ty);
            }
            let at = json_number(json_types, ty);
            *number = u32::try_from(at).unwrap_or(u32::MAX);
        }
    }
    migration_json
}
