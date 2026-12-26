//! Running an action later (area 12, "Running an action later"; chunk
//! SC1): each action a `later.run` runs is delivered as a subscriber's
//! action is, so a later run is a delivery due at its time, kept with the
//! asking action's writes, retried and shown to an operator as any is.

use jadpo_db::{Db, Project};
use jadpo_graph::{Key, TypeRef};
use jadpo_std::batch::BatchTenant;
use jadpo_std::subscriber::{LaterPlan, SubscriberPlan, Target, TenantFrom};

/// Each action a `later.run` runs, as a subscriber hearing its runs, with
/// the plan its saved arguments are read with; a deployable that doesn't
/// run the subscribers (`running` false) lists each without its action.
pub(crate) fn plan(
    db: &dyn Db,
    project: Project,
    graph: &jadpo_graph::Graph,
    callable: &dyn Fn(&Key) -> Option<u32>,
    json_types: &mut Vec<TypeRef>,
    running: bool,
) -> (Vec<SubscriberPlan>, Vec<LaterPlan>) {
    let mut number = |ty: &TypeRef| -> u32 {
        let at = match json_types.iter().position(|known| known == ty) {
            Some(at) => at,
            None => {
                json_types.push(ty.clone());
                json_types.len() - 1
            }
        };
        u32::try_from(at).unwrap_or(u32::MAX)
    };
    let written = jadpo_check::types::written_stores(db, project);
    let called = jadpo_check::types::called_connections(db, project);
    let retry = jadpo_check::events::DEFAULT_RETRY;
    let mut subscribers = Vec::new();
    let mut later = Vec::new();
    for key in jadpo_check::later::targets(db, project) {
        let Some(node) = graph.get(key) else {
            continue;
        };
        let Some(signature) = node.signature() else {
            continue;
        };
        let event = jadpo_check::later::event(key);
        let types: Vec<TypeRef> = signature.params.iter().map(|(_, ty)| ty.clone()).collect();
        // The tenant its one argument of the tenant's `id` type names;
        // with none, or more than one, the records every tenant shares.
        let tenant = match jadpo_check::batches::run_tenant(db, project, &types, None) {
            BatchTenant::Untenanted => TenantFrom::Untenanted,
            BatchTenant::Saved { captured, .. } => match captured.as_slice() {
                [one] => signature
                    .params
                    .get(*one as usize)
                    .map_or(TenantFrom::Nowhere, |(name, _)| {
                        TenantFrom::Field(name.clone())
                    }),
                _ => TenantFrom::Nowhere,
            },
        };
        let target = match (running, callable(key)) {
            (true, Some(callable)) => Target::Action {
                callable,
                args: signature
                    .params
                    .iter()
                    .map(|(name, _)| vec![name.clone()])
                    .collect(),
            },
            (true, None) => continue,
            (false, _) => Target::Elsewhere,
        };
        let name = key.name();
        let subscriber = SubscriberPlan {
            key: event.clone(),
            name: format!("{}{}", jadpo_std::subscriber::LATER_PREFIX, node.name),
            event: event.clone(),
            target,
            attempts: retry.attempts,
            within_ms: retry.within_ms,
            tenant,
            // The store its action writes, or, writing none, the one its
            // events are kept in, as a subscriber's.
            store: written
                .get(name)
                .and_then(|stores| stores.keys().next().cloned())
                .or_else(|| jadpo_check::events::outbox_store(db, project, name)),
            connections: called
                .get(name)
                .map(|connections| connections.iter().cloned().collect())
                .unwrap_or_default(),
            through: None,
            file: node
                .place
                .as_ref()
                .map(|place| place.file.clone())
                .unwrap_or_default(),
            line: node.place.as_ref().map_or(1, |place| place.lines.0),
        };
        subscribers.push(if running {
            subscriber
        } else {
            subscriber.elsewhere()
        });
        later.push(LaterPlan {
            event,
            params: signature
                .params
                .iter()
                .map(|(name, ty)| (name.clone(), number(ty)))
                .collect(),
        });
    }
    (subscribers, later)
}
