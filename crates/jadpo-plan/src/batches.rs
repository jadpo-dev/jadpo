//! Each batch's run (area 12): the query, list or file it walks, the
//! store it is kept in, what `each:` does with an item, and the level its
//! batches begin their transactions at.

use jadpo_db::{Db, Project};
use jadpo_graph::{Graph, Key};
use jadpo_std::batch::{BatchCall, BatchEach, BatchFrom, BatchPlan, FileRows, FileWrite};

use crate::queries::QueryPlan;
use crate::sites::BatchSite;
use crate::{Isolation, row_columns};

/// Each batch site's plan, and each site's batch number: a call whose
/// query or action has no plan is refused by the checker, and its site
/// finds no batch.
pub(crate) fn plans(
    db: &dyn Db,
    project: Project,
    graph: &Graph,
    queries: &[QueryPlan],
    batch_sites: Vec<BatchSite>,
) -> (Vec<BatchPlan>, Vec<Option<u32>>) {
    let mut batches: Vec<BatchPlan> = Vec::new();
    let mut batch_numbers: Vec<Option<u32>> = Vec::new();
    let run_stores = jadpo_check::types::file_run_stores(db, project);
    // An action that makes outside calls runs each item, and
    // `finished:`, as a batch of its own (area 12, chunk 7.4b).
    let outside = jadpo_check::types::outside_calls(db, project);
    let calling = |(key, call): (Key, BatchCall)| BatchCall {
        calls: outside
            .get(&key)
            .is_some_and(|outside| outside.calls.is_some()),
        ..call
    };
    for plan in batch_sites.into_iter().map(|site| {
        // A query's pages, kept in its store; or a file's rows, kept
        // where the run's actions write (chunk 6.4b).
        let (from, store) = match (&site.file, &site.listed) {
            (_, Some(listed)) => (
                BatchFrom::Listed(listed.clone()),
                run_stores.get(&site.starter).cloned().flatten()?,
            ),
            (Some((format, row, ty)), None) => (
                BatchFrom::File(FileRows {
                    format: *format,
                    row: *row,
                    columns: row_columns(db, project, ty),
                    items_at: site.items_at.clone(),
                    max_unpacked: site.max_unpacked,
                    encoding: site.encoding,
                }),
                run_stores.get(&site.starter).cloned().flatten()?,
            ),
            (None, None) => {
                let read = queries.get(site.query? as usize)?.read.clone();
                let store = read.store.clone();
                (BatchFrom::Query(Box::new(read)), store)
            }
        };
        // `each:` calls an action, or gives a writer's row (chunk
        // 6.4b2).
        let (each, to) = match &site.write {
            Some(write) => (
                BatchEach::Row(write.each.clone()),
                Some(FileWrite {
                    format: write.format,
                    store: write.store.clone(),
                    row: write.row,
                    columns: row_columns(db, project, &write.row_ty),
                    name: write.name,
                    csv_format: write.csv_format,
                }),
            ),
            None => (BatchEach::Action(calling(site.each.clone()?)), None),
        };
        let isolation = [&site.each, &site.finished]
            .into_iter()
            .flatten()
            .map(|(key, _)| {
                graph
                    .get(key)
                    .and_then(|node| node.isolation())
                    .unwrap_or_default()
            })
            .max()
            .unwrap_or(Isolation::ReadCommitted);
        // A provider's list whose `each:` action makes outside calls
        // keeps its place by its items' `id`s rather than by its next
        // page's cursor (chunk J6), so a deploy that makes `each:`
        // start or stop calling out changes what a run's position
        // means, and ends a run started the other way.
        let shape = match (&from, &each) {
            (BatchFrom::Listed(_), BatchEach::Action(call)) if call.calls => {
                format!("{} item by id", site.shape)
            }
            _ => site.shape,
        };
        Some(BatchPlan {
            name: site.name,
            shape,
            store,
            isolation,
            from,
            captured: site.captured,
            from_args: site.from_args,
            each,
            to,
            finished: site.finished.map(calling),
            key: site.key,
            tenant: jadpo_check::batches::run_tenant(
                db,
                project,
                &site.saved_types,
                site.key_type.as_ref(),
            ),
        })
    }) {
        batch_numbers.push(plan.map(|plan| {
            batches.push(plan);
            (batches.len() - 1) as u32
        }));
    }
    (batches, batch_numbers)
}
