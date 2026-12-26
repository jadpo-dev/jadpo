//! Each callable's plan: its label and line, every site of its body
//! decoded, who may call it, the transaction it begins, and what a test
//! gives itself (the dev and test section, chunk 8.1e).

use std::collections::{BTreeMap, HashMap};

use jadpo_db::{Db, Project};
use jadpo_graph::{Graph, Key, Kind, TypeRef};

use crate::declared::Found;
use crate::sites::{self, PromptFields};
use crate::{CallablePlan, Constant, Types, config, flags, holds_caller};

/// What each callable's sites are decoded against: the numbers of
/// everything else the plan holds, by key.
pub(crate) struct Numbers<'a> {
    pub(crate) callable: &'a dyn Fn(&Key) -> Option<u32>,
    pub(crate) by_key: &'a HashMap<Key, u32>,
    pub(crate) query: &'a dyn Fn(&Key) -> Option<u32>,
    pub(crate) entity_ids: &'a HashMap<Key, u32>,
    pub(crate) history_ids: &'a HashMap<Key, u32>,
    pub(crate) export_ids: &'a HashMap<Key, u32>,
    pub(crate) upload_ids: &'a HashMap<(Key, String), u32>,
    pub(crate) write_ids: &'a HashMap<(Key, u32), u32>,
    pub(crate) setting: &'a dyn Fn(&Key) -> Option<u32>,
    pub(crate) setting_ids: &'a HashMap<Key, u32>,
    pub(crate) prompt: &'a dyn Fn(&str) -> Option<PromptFields>,
    pub(crate) called: &'a dyn Fn(&str, &str, &str) -> jadpo_std::provider::Called,
}

/// What the project declares of each callable besides its body.
pub(crate) struct Given<'a> {
    pub(crate) files: &'a BTreeMap<String, String>,
    /// The field and line each backfill's frame names, by its key.
    pub(crate) backfill_lines: &'a HashMap<Key, (String, u32)>,
    pub(crate) gates: &'a HashMap<String, jadpo_std::policy::Gate>,
    pub(crate) lookup_gates: &'a HashMap<String, jadpo_std::policy::Gate>,
    /// Who may send a Matter command to a record's endpoint, by the action
    /// and the record's entity (chunk MT5).
    pub(crate) matter_gates: &'a HashMap<(String, String), (String, jadpo_std::policy::Gated)>,
    pub(crate) overrides: &'a HashMap<Key, Vec<(String, String)>>,
    pub(crate) clocks: &'a HashMap<Key, i64>,
    pub(crate) test_flags: &'a HashMap<Key, Vec<(u32, u32)>>,
}

/// The callables planned, and what planning them gathered.
pub(crate) struct Planned {
    pub(crate) callables: Vec<CallablePlan>,
    /// Each test's key, and what each test gives itself.
    pub(crate) testing: jadpo_std::testing::TestingPlan,
    /// Each callable's number by its key, but a test's.
    pub(crate) keyed: BTreeMap<String, u32>,
    /// Each `batches.each` call, as its site decodes it (area 12).
    pub(crate) batch_sites: Vec<sites::BatchSite>,
}

/// Each of `found`'s plan, in order, its sites decoded into `types`,
/// `constants` and `json_types`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plans(
    db: &dyn Db,
    project: Project,
    graph: &Graph,
    found: Vec<Found>,
    numbers: &Numbers<'_>,
    given: &Given<'_>,
    types: &mut Types,
    constants: &mut Vec<Constant>,
    json_types: &mut Vec<TypeRef>,
) -> Planned {
    let mut callables = Vec::with_capacity(found.len());
    let mut testing = jadpo_std::testing::TestingPlan::default();
    let mut keyed: BTreeMap<String, u32> = BTreeMap::new();
    // What the runtime keeps for an action with several changing calls
    // (area 12; chunk 7.5b).
    let record_plans = jadpo_check::types::record_plans(db, project);
    // The stores each action and fixture writes (area 6).
    let written = jadpo_check::types::written_stores(db, project);
    let mut batch_sites: Vec<sites::BatchSite> = Vec::new();
    for (key, kind, file, body) in found {
        let node = graph.get(&key);
        let name = node.map_or(key.name(), |node| node.name.as_str());
        let backfill = given.backfill_lines.get(&key);
        let label = match (kind, backfill) {
            (_, Some((field, _))) => format!("backfill {field}"),
            // An email's template: `email accounts.WelcomeEmail html`.
            _ if node.is_none() && key.name().starts_with("email ") => key.name().to_string(),
            (Kind::Test, _) => format!("test \"{name}\""),
            (kind, _) => format!("{} {name}", kind.word()),
        };
        let line = node
            .and_then(|node| node.place.as_ref())
            .map_or(backfill.map_or(1, |(_, line)| *line), |place| place.lines.0);
        let isolation = node.and_then(|node| node.isolation()).unwrap_or_default();
        let text = given
            .files
            .get(&file)
            .map(String::as_str)
            .unwrap_or_default();
        let entity = |key: &Key| numbers.entity_ids.get(key).copied();
        let history = |key: &Key| numbers.history_ids.get(key).copied();
        let export = |key: &Key| numbers.export_ids.get(key).copied();
        let upload = |key: &Key, field: &str| {
            numbers
                .upload_ids
                .get(&(key.clone(), field.to_string()))
                .copied()
        };
        let write = |site: u32| numbers.write_ids.get(&(key.clone(), site)).copied();
        let sites = sites::Decoder {
            types: &mut *types,
            constants: &mut *constants,
            callable: numbers.callable,
            query: numbers.query,
            entity: &entity,
            history: &history,
            export: &export,
            upload: &upload,
            write: &write,
            setting: numbers.setting,
            flag: &|key: &Key| flags::number(db, project, key.name()),
            json: &mut *json_types,
            prompt: numbers.prompt,
            schema: &|ty: &TypeRef| {
                jadpo_check::ai::schema(
                    graph,
                    jadpo_check::locales::locales(db, project).plan.as_ref(),
                    ty,
                )
            },
            starter: &key,
            batches: &mut batch_sites,
            called: &|connection: &str, operation: &str| {
                (numbers.called)(&file, connection, operation)
            },
            matter_gate: &|entity: &str| {
                given
                    .matter_gates
                    .get(&(key.name().to_string(), entity.to_string()))
                    .cloned()
            },
        }
        .body(&body, text);
        let gate = (kind == Kind::Action)
            .then(|| given.gates.get(key.name()).cloned())
            .flatten()
            .or_else(|| {
                // An action looking a person up is checked as it starts,
                // in the record its line's role is held in (chunk
                // 10.13b).
                (kind == Kind::Action)
                    .then(|| given.lookup_gates.get(key.name()).cloned())
                    .flatten()
            });
        let caller = body
            .params
            .iter()
            .position(|param| {
                body.locals
                    .get(param.0 as usize)
                    .is_some_and(|local| holds_caller(&local.ty))
            })
            .and_then(|at| u32::try_from(at).ok());
        let settings: Vec<(u32, String)> = given
            .overrides
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|(name, text)| {
                let at = numbers.setting_ids.get(&config::key(
                    jadpo_check::graph::registry(db, project),
                    name,
                ))?;
                Some((*at, text.clone()))
            })
            .collect();
        let clock = given.clocks.get(&key).copied();
        let given_flags = given.test_flags.get(&key).cloned().unwrap_or_default();
        let number = u32::try_from(callables.len()).unwrap_or(u32::MAX);
        if kind == Kind::Test {
            testing.tests.insert(key.as_str().to_string(), number);
            if !settings.is_empty() || clock.is_some() || !given_flags.is_empty() {
                testing.setups.insert(
                    number,
                    jadpo_std::testing::TestSetup {
                        settings,
                        clock,
                        flags: given_flags,
                    },
                );
            }
        } else {
            keyed.insert(key.as_str().to_string(), number);
        }
        let outbox = (kind == Kind::Action)
            .then(|| jadpo_check::events::outbox_store(db, project, key.name()))
            .flatten();
        let record = record_plans.get(&key).cloned();
        // Where its transaction is (area 6, "One store per action";
        // chunk Q5): the store it writes, else its outbox's or its
        // record's, so a read of any other store runs outside it.
        let store = matches!(kind, Kind::Action | Kind::Fixture)
            .then(|| {
                written
                    .get(key.name())
                    .and_then(|stores| stores.keys().next().cloned())
                    .or_else(|| outbox.clone())
                    .or_else(|| record.as_ref().map(|record| record.store.clone()))
            })
            .flatten();
        let paths = jadpo_graph::paths::number(&body);
        let digest = graph
            .get(&key)
            .and_then(|node| node.digest.as_ref())
            .map(jadpo_graph::Digest::short)
            .unwrap_or_default();
        let shape = jadpo_graph::flow::shape(
            &body,
            &paths,
            &|callee: &Key| numbers.by_key.get(callee).copied(),
            jadpo_graph::flow::identity(&key, &digest),
        );
        callables.push(CallablePlan {
            outbox,
            store,
            record,
            key,
            kind,
            file,
            label,
            line,
            paths,
            shape,
            body,
            sites,
            isolation,
            gate,
            caller,
        });
    }
    Planned {
        callables,
        testing,
        keyed,
        batch_sites,
    }
}
