//! Asking a model (area 21): each prompt's fields, the connection `ai:`
//! names with its models, limits and prices, and every recording of a
//! prompt's answer.

use std::collections::HashMap;

use jadpo_db::{Db, Project};
use jadpo_graph::{Graph, Kind, TypeRef};

use crate::sites::PromptFields;
use crate::{CallablePlan, Decoded, ai_package, deployable, kept_in, providers};

/// Each prompt's place in `prompts` and the type of each field its text
/// writes, read from its type's field nodes, by the prompt's name.
pub(crate) fn prompt_fields(
    db: &dyn Db,
    project: Project,
    graph: &Graph,
    prompts: &jadpo_std::prompt::PromptPlan,
) -> HashMap<String, PromptFields> {
    prompts
        .entries
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| {
            let node = graph.get(&jadpo_check::graph::registry(db, project).key(
                Kind::Prompt,
                &entry.key,
                None,
            ))?;
            let parent = node.parent.clone()?;
            let fields = entry
                .fields
                .iter()
                .map(|field| {
                    graph
                        .nodes()
                        .iter()
                        .find(|child| {
                            child.kind == Kind::Field
                                && child.parent.as_ref() == Some(&parent)
                                && child.name.rsplit('.').next() == Some(field.name.as_str())
                        })
                        .map_or(TypeRef::None, |child| TypeRef::Field(child.key.clone()))
                })
                .collect();
            Some((entry.key.clone(), (at as u32, fields)))
        })
        .collect()
}

/// The connection `ai:` names, its address and its models (area 21;
/// chunk 5.5v3), which a deployable keeps only when it reaches the model
/// (chunk 8.1o3).
pub(crate) fn plan(
    db: &dyn Db,
    project: Project,
    pruning: Option<&deployable::Pruning<'_>>,
    setting_number: &dyn Fn(&str) -> Option<u32>,
    numbering: &providers::Numbering,
) -> Option<jadpo_std::ai::AiPlan> {
    let asks_a_model = jadpo_check::ai::settings(db, project)
        .connection
        .as_ref()
        .is_some_and(|name| pruning.is_none_or(|pruning| pruning.keep.connections.contains(name)));
    if !asks_a_model {
        return None;
    }
    let settings = jadpo_check::ai::settings(db, project);
    let connections = jadpo_check::ai::model_connections(db, project);
    let number = setting_number;
    // What its calls may spend, and where that is counted
    // (chunk 5.5v5).
    let limits = settings.limits.store.as_ref().and_then(|store| {
        Some(jadpo_std::ai::AiLimits {
            store: store.clone(),
            per_request: settings.limits.per_request,
            per_day: settings.limits.per_day?,
            cost: match &settings.limits.cost {
                Some(setting) => Some(number(setting)?),
                None => None,
            },
            per_caller_per_day: settings.limits.per_caller_per_day,
        })
    });
    // The prices it sets for its models (chunk 5.5v7).
    let prices: Vec<jadpo_std::ai::AiPriceSetting> = settings
        .prices
        .iter()
        .filter_map(|price| {
            Some(jadpo_std::ai::AiPriceSetting {
                model: price.model.clone(),
                input: number(&price.input)?,
                cached: match &price.cached {
                    Some(setting) => Some(number(setting)?),
                    None => None,
                },
                output: number(&price.output)?,
            })
        })
        .collect();
    // The prompts whose calls are kept, and where (chunk K6).
    let keep = kept_in(db, project).and_then(|store| {
        let read = settings.keep.as_ref()?;
        Some(jadpo_std::ai::AiKeep {
            prompts: read.prompts.clone(),
            store,
            keep_ms: read.keep_ms?,
        })
    });
    settings.connection.as_ref().and_then(|name| {
        let models = settings
            .models
            .iter()
            .filter_map(|(model, setting)| Some((model.clone(), number(setting)?)))
            .collect();
        if let Some(connection) = connections.list.iter().find(|found| found.name == *name) {
            let url = match connection.url.as_ref()? {
                jadpo_check::ai::ModelUrl::Setting(setting) => {
                    jadpo_std::ai::AiUrl::Setting(number(setting)?)
                }
                jadpo_check::ai::ModelUrl::Written(text) => {
                    jadpo_std::ai::AiUrl::Written(text.clone())
                }
            };
            return Some(jadpo_std::ai::AiPlan {
                connection: name.clone(),
                driver: jadpo_std::ai::AiDriver::OpenAiCompatible(url),
                models,
                schema: jadpo_std::ai::SchemaMode::StrictSubset,
                limits,
                prices,
                keep: keep.clone(),
            });
        }
        // A package filling `ai` (chunk 5.5v3b).
        let connection = jadpo_check::connections::package_connections(db, project)
            .connections
            .iter()
            .find(|found| found.name == *name)?;
        let mapping = jadpo_check::ai_mapping::mappings(db, project)
            .of
            .get(&connection.folder)?;
        let called = |operation: &str| numbering.number(name, operation).unwrap_or(u32::MAX);
        let package = ai_package(mapping, connection, number, &called)?;
        Some(jadpo_std::ai::AiPlan {
            connection: name.clone(),
            driver: jadpo_std::ai::AiDriver::Package(Box::new(package)),
            models,
            schema: mapping.schema,
            limits,
            prices,
            keep: keep.clone(),
        })
    })
}

/// Every recording of a prompt's answer (chunk 5.5v4), decoded by `jadpo
/// test` through each type the prompt's calls in `callables` ask for.
pub(crate) fn prompt_recordings(
    db: &dyn Db,
    project: Project,
    callables: &[CallablePlan],
) -> Vec<jadpo_std::embed::PromptRecording> {
    let analysis = jadpo_check::prompts::analysis(db, project);
    jadpo_check::prompt_recordings::recordings(db, project)
        .iter()
        .filter_map(|found| {
            let text = found.text.clone().ok()?;
            let beside = jadpo_check::prompt_recordings::beside_its_prompt(db, project, found);
            let mut answers: Vec<u32> = Vec::new();
            for callable in callables {
                for site in &callable.sites {
                    if let Decoded::Generate(generate) = &site.decoded
                        && generate.prompt == found.prompt
                        && !answers.contains(&generate.answer)
                    {
                        answers.push(generate.answer);
                    }
                }
            }
            Some(jadpo_std::embed::PromptRecording {
                file: found.file.clone(),
                prompt: found.prompt.clone(),
                name: found.name.clone(),
                version: beside
                    .then(|| analysis.prompt(&found.prompt))
                    .flatten()
                    .and_then(|facts| {
                        facts
                            .digest
                            .as_ref()
                            .map(|digest| format!("{}@{digest}", facts.key))
                    }),
                answers,
                text,
            })
        })
        .collect()
}
