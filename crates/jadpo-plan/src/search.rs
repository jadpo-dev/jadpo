//! Entities searched in an engine (area 16, "An engine instead of
//! PostgreSQL"; chunk C4): each one's [`EnginePlan`], how its package's
//! mapping calls the engine and which of its columns a document holds,
//! and the subscriber that keeps its records there after each commit.

use jadpo_check::connections::Given as Setting;
use jadpo_check::search_mapping::{Given, Mapped, MappedCall};
use jadpo_db::{Db, Project};
use jadpo_std::search::{EngineCall, EngineInput, EnginePlan, EnginesPlan};
use jadpo_std::subscriber::{SubscriberPlan, Target, TenantFrom};

use crate::providers::Numbering;

/// Each entity whose words an engine keeps, in name order, with its
/// subscriber; `None` in place of one whose mapping or settings don't
/// read, which `jadpo check` has refused.
pub(crate) fn engines(
    db: &dyn Db,
    project: Project,
    numbering: &Numbering,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> EnginesPlan {
    let model = jadpo_check::data::data_model(db, project);
    let connections = &jadpo_check::connections::package_connections(db, project).connections;
    let mut out = EnginesPlan::default();
    for engine in &jadpo_check::search_engines::engines(db, project).of {
        let Some(entity) = model.entity(&engine.entity) else {
            continue;
        };
        let (Some(store), Some(search)) = (entity.store.clone(), entity.search.as_ref()) else {
            continue;
        };
        let Some(mapping) =
            jadpo_check::search_mapping::mapping_of(db, project, &engine.connection)
        else {
            continue;
        };
        let Some(given) = connections
            .iter()
            .find(|known| known.name == engine.connection)
            .map(|known| &known.settings)
        else {
            continue;
        };
        let column = |name: &str| {
            entity
                .fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| (field.name.clone(), field.column.clone()))
        };
        let Some(fields) = engine
            .fields
            .iter()
            .chain(engine.tenancy.iter())
            .map(|name| column(name))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let Some((_, id)) = column("id") else {
            continue;
        };
        let call = |mapped: &MappedCall| -> Option<EngineCall> {
            Some(EngineCall {
                operation: mapped.operation.clone(),
                called: numbering
                    .number(&engine.connection, &mapped.operation)
                    .unwrap_or(u32::MAX),
                ty: mapped.ty.clone(),
                input: inputs(&mapped.input, given, setting)?,
            })
        };
        let (Some(upsert), Some(remove), Some(query)) = (
            call(&mapping.upsert),
            call(&mapping.remove),
            call(&mapping.query),
        ) else {
            continue;
        };
        let read = format!(
            "SELECT {} FROM {} WHERE {} = $1",
            fields
                .iter()
                .map(|(_, column)| format!("{}::text", jadpo_sql::ident(column)))
                .collect::<Vec<_>>()
                .join(", "),
            jadpo_sql::ident(&entity.table),
            jadpo_sql::ident(&id),
        );
        out.engines.push(EnginePlan {
            read,
            entity: entity.name.clone(),
            born: entity.born.clone(),
            connection: engine.connection.clone(),
            store,
            table: entity.table.clone(),
            id,
            fields,
            language: search.language,
            upsert,
            remove,
            gone: mapping.gone.clone(),
            query,
            hits: mapping.hits.clone(),
            hit_id: mapping.id.clone(),
        });
    }
    out
}

/// A mapping's input values, each setting read from the app's setting the
/// connection gives it.
fn inputs(
    mapped: &[(String, Mapped)],
    given: &[(String, Setting)],
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<Vec<(String, EngineInput)>> {
    mapped
        .iter()
        .map(|(name, value)| {
            let input = match value {
                Mapped::Text(text) => EngineInput::Text(text.clone()),
                Mapped::Int(n) => EngineInput::Int(*n),
                Mapped::Bool(flag) => EngineInput::Bool(*flag),
                Mapped::Given(part) => match part {
                    Given::Id => EngineInput::Id,
                    Given::Document => EngineInput::Document,
                    Given::Phrase => EngineInput::Phrase,
                    Given::Filters => EngineInput::Filters,
                    Given::Limit => EngineInput::Limit,
                    Given::Offset => EngineInput::Offset,
                },
                Mapped::Object { ty, members } => EngineInput::Object {
                    ty: ty.clone(),
                    members: inputs(members, given, setting)?,
                },
                Mapped::Setting(package_setting) => {
                    match given
                        .iter()
                        .find(|(known, _)| known == package_setting)
                        .map(|(_, given)| given)?
                    {
                        Setting::Setting(config) => EngineInput::Setting(setting(config)?),
                        Setting::Text(text) => EngineInput::Text(text.clone()),
                        Setting::Int(n) => EngineInput::Int(*n),
                        Setting::Bool(flag) => EngineInput::Bool(*flag),
                        Setting::Other => return None,
                    }
                }
            };
            Some((name.clone(), input))
        })
        .collect()
}

/// The subscriber that keeps each engine's records as they are after
/// each commit: tried as a subscriber is by default, then left for an
/// operator.
pub(crate) fn subscribers(engines: &EnginesPlan, running: bool) -> Vec<SubscriberPlan> {
    let defaults = jadpo_check::events::DEFAULT_RETRY;
    engines
        .engines
        .iter()
        .map(|engine| {
            let subscriber = SubscriberPlan {
                key: jadpo_std::search::subscriber(&engine.entity),
                name: format!("keep {} in {}", engine.entity, engine.connection),
                event: jadpo_std::search::CHANGED.to_string(),
                target: Target::Search {
                    entity: engine.entity.clone(),
                    connection: engine.connection.clone(),
                },
                attempts: defaults.attempts,
                within_ms: defaults.within_ms,
                // It reads each record whatever tenant it belongs to, as
                // the engine keeps every tenant's.
                tenant: TenantFrom::Untenanted,
                store: None,
                connections: vec![engine.connection.clone()],
                through: None,
                file: "app.jadpo".to_string(),
                line: 1,
            };
            if running {
                subscriber
            } else {
                subscriber.elsewhere()
            }
        })
        .collect()
}
