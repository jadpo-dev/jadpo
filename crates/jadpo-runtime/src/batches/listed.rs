//! A run over a provider's list operation, walked by `page.next` (area
//! 12, "Walking records or a provider's list: `batches.each`"; chunk J2).
//! A file helper's write over one asks for its pages with [`ask`] too, and
//! writes them as an export does (chunk J4).
//!
//! No outside call goes out while a transaction is open, so each page is
//! asked for first, as the system and with no transaction, with the
//! run's saved input and, after the first page, the cursor the page
//! before gave put in the input's `PageCursor` field. Then the batch's
//! transaction opens, holds the run's row to the position the page was
//! asked after, runs the page's items, and commits their writes with the
//! problems and the page's `next` cursor as the run's position. A page is
//! one batch, whatever its size: the provider, not the run, says where a
//! page ends, and a page asked for again is asked with the same cursor.
//! A run whose page couldn't be had waits for the tick; the list's own
//! failure, or an answer that isn't a page, ends it `failed`.
//!
//! When `each:`'s action makes outside calls, the run takes the list one
//! item at a time instead ([`item`]; area 12, "Items that make outside
//! calls"; chunk J6), each item a batch of its own, as a query's item is
//! ([`super::calling`]). The runner asks for a page once and holds it
//! across its items ([`InHand`]); the run's place is the cursor the page
//! was asked with and the provider's own `id`s of the page's items done so
//! far, and each item's calls are keyed from the run and its `id`, never
//! its position on the page. A runner that doesn't hold the page, after a
//! crash, a deploy, a paused item or an invocation's budget, asks for it
//! again and does the items whose `id` isn't among those done, so an item
//! the provider added, removed or took off the list as it was done never
//! makes one be done twice or passed over.

use std::collections::BTreeSet;

use jadpo_std::BatchState;
use jadpo_std::batch::{BatchPlan, Listed};
use jadpo_value::Value;

use super::calling::{self, Next, Total};
use super::{Batches, Fetched, Ran, Saved, Step, arguments, batch, batch_of, with_at};
use crate::provider::{Calling, Done, Site};
use crate::runner::Batch;
use crate::{Ctx, Executor, SqlValue};

/// The codes of a list's failure that pass: the run waits for the tick.
const PASSING: [&str; 3] = ["unavailable", "rate_limited", "timed_out"];

/// One page of a run over a provider's list, or, once its last page has
/// committed or a cancel was asked for, what any run's last batch does.
#[allow(clippy::too_many_arguments)]
pub(super) async fn page(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    batches: Batches<'_>,
    plan: &BatchPlan,
    listed: &Listed,
    start: &super::BatchStart,
    saved: Saved<'_>,
    times: (i64, i64),
) -> Step {
    let id = SqlValue::Uuid(start.run);
    let (held, cancelled) = match super::calling::peek(ctx, plan, &id).await {
        Ok(found) => found,
        Err(step) => return step,
    };
    if cancelled || held.read_all {
        return batch(executor, ctx, batches, plan, start, saved, times).await;
    }
    let (items, next) = match ask(
        executor,
        ctx,
        listed,
        start,
        saved,
        held.position.as_deref(),
    )
    .await
    {
        Ok(page) => page,
        Err(step) => return step,
    };
    let fetched = Fetched {
        after: held.position,
        items,
        next,
    };
    batch_of(
        executor,
        ctx,
        batches,
        plan,
        start,
        saved,
        times,
        Some(fetched),
    )
    .await
}

/// Asks `listed` for the page after `cursor`, the first when there is
/// none, with the run's saved input and the cursor put in its
/// `PageCursor` field, as the system and with no transaction open: its
/// items and the cursor of the page after it. A list that can't give it
/// now pauses the run for the tick; its own failure, a fault or an
/// answer that isn't a page ends the run `failed`. A file helper's write
/// over a provider's list asks for its pages here too (chunk J4).
pub(super) async fn ask(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    listed: &Listed,
    start: &super::BatchStart,
    saved: Saved<'_>,
    cursor: Option<&str>,
) -> Result<(Vec<Value>, Option<String>), Step> {
    let mut input = saved.values.first().cloned().unwrap_or(Value::Unit);
    if let Some(cursor) = cursor {
        input = with_at(&input, &listed.cursor, Value::text(cursor));
    }
    let site = jadpo_std::provider::CallSite {
        called: listed.called,
        ..jadpo_std::provider::CallSite::default()
    };
    let calling = Calling {
        plan: executor.plan(),
        site: Site {
            call: &site,
            functions: &crate::receiving::NoFunctions,
            at: 0,
        },
    };
    let operation = listed.operation.as_str();
    match crate::provider::call(ctx, calling, Some(input)).await {
        Done::Value(Value::Record(record)) => Ok((
            match record.get("items") {
                Some(Value::List(items)) => items.to_vec(),
                _ => Vec::new(),
            },
            match record.get("next") {
                Some(Value::Text(cursor)) => Some(cursor.to_string()),
                _ => None,
            },
        )),
        Done::Value(_) => {
            Err(failed(ctx, start, &format!("`{operation}` answered with no page")).await)
        }
        Done::Failed(failure) if PASSING.contains(&failure.code.as_str()) => {
            Err(Step::Ended(Ran::Paused(format!(
                "`{operation}` couldn't give its page (`{}`)",
                failure.code
            ))))
        }
        Done::Failed(failure) => {
            let why = format!("`{operation}` refused its page (`{}`)", failure.code);
            Err(failed(ctx, start, &why).await)
        }
        Done::Fault(kind) => {
            let why = format!(
                "asking `{operation}` for its page faulted with `{}`",
                kind.classification()
            );
            Err(failed(ctx, start, &why).await)
        }
    }
}

/// Ends the run `start` names `failed`, saying `why`.
async fn failed(ctx: &mut Ctx<'_>, start: &super::BatchStart, why: &str) -> Step {
    super::end(ctx.host(), start, BatchState::Failed, Some(why)).await;
    Step::Ended(Ran::Failed(why.to_string()))
}

/// The page a run over a provider's list whose `each:` action makes
/// outside calls is walking, as its runner asked for it (chunk J6): held
/// across the page's items within one invocation, so the provider is asked
/// for a page once unless the run is taken up partway through it.
pub(crate) struct InHand {
    /// The cursor it was asked with: `None` for the first page, asked for
    /// with the input as it was saved.
    cursor: Option<String>,
    items: Vec<Value>,
    /// Each item's `id`, as text, in the items' order.
    ids: Vec<String>,
    /// The cursor of the page after it.
    next: Option<String>,
}

/// The place a run over a provider's list whose items make calls keeps
/// (chunk J6), from its row's position: the cursor the page in hand was
/// asked with, the `id`s of its items done so far, in the order they were
/// done, and the item started and not yet committed, if one is. A run that
/// hasn't asked for a page yet has none of them. Kept as the JSON triple
/// `[cursor, [id, ...], started]`, the cursor `null` for the first page;
/// the `id`s are cleared as the run moves to the next page, so the row
/// keeps at most a page's worth.
#[derive(Debug, Default)]
struct Place {
    cursor: Option<String>,
    done: Vec<String>,
    started: Option<Started>,
}

/// An item started and not yet committed: its `id`, and its copy as its
/// type's JSON codec writes it, as the run's saved values are kept.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Started {
    id: String,
    item: String,
}

/// The [`Place`] a run's row keeps, from its position.
fn place_of(position: Option<&str>) -> Result<Place, String> {
    let Some(text) = position else {
        return Ok(Place::default());
    };
    serde_json::from_str::<(Option<String>, Vec<String>, Option<Started>)>(text)
        .map(|(cursor, done, started)| Place {
            cursor,
            done,
            started,
        })
        .map_err(|_| "its place in the list isn't one this release reads".to_string())
}

/// The position a run's row keeps for `cursor`, `done` and `started`, as
/// [`place_of`] reads it.
fn place(cursor: Option<&str>, done: &[String], started: Option<&Started>) -> String {
    serde_json::to_string(&(cursor, done, started)).unwrap_or_default()
}

/// An item's `id`, the provider's own ID for it, as text: what keys its
/// calls and keeps the run's place (chunk J6). The checker holds the
/// item type to a required `id` holding text, a whole number or a `Uuid`.
fn id_of(item: &Value) -> Option<String> {
    let Value::Record(record) = item else {
        return None;
    };
    // Its canonical text, as `text.from` gives it.
    match jadpo_value::standard::from(record.get("id")?) {
        Ok(Value::Text(text)) => Some(text.to_string()),
        _ => None,
    }
}

/// Where on `page` its items not yet done are, in the page's order: those
/// whose `id` isn't in `done`. An item done and since taken off the list
/// leaves nothing to find, so no item is done twice or passed over however
/// the page has changed.
fn left(page: &InHand, done: &[String]) -> Vec<usize> {
    let done: BTreeSet<&str> = done.iter().map(String::as_str).collect();
    page.ids
        .iter()
        .enumerate()
        .filter(|(_, id)| !done.contains(id.as_str()))
        .map(|(at, _)| at)
        .collect()
}

/// Asks `listed` for the page after `cursor`, as [`ask`] does, with each
/// of its items' `id`s. A page with an item that has none, or that lists
/// one `id` twice, ends the run `failed`: its place and its keys couldn't
/// tell its items apart.
async fn asked(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    listed: &Listed,
    start: &super::BatchStart,
    saved: Saved<'_>,
    cursor: Option<String>,
) -> Result<InHand, Step> {
    let (items, next) = ask(executor, ctx, listed, start, saved, cursor.as_deref()).await?;
    let operation = listed.operation.as_str();
    let mut ids = Vec::with_capacity(items.len());
    let mut seen = BTreeSet::new();
    for item in &items {
        let Some(id) = id_of(item) else {
            let why = format!("`{operation}` gave an item with no `id`");
            return Err(failed(ctx, start, &why).await);
        };
        if !seen.insert(id.clone()) {
            let why = format!("`{operation}` listed one item twice on a page");
            return Err(failed(ctx, start, &why).await);
        }
        ids.push(id);
    }
    Ok(InHand {
        cursor,
        items,
        ids,
        next,
    })
}

/// One item of a run over a provider's list whose `each:` action makes
/// outside calls (area 12, "Items that make outside calls"; chunk J6), a
/// batch of its own taken from the page in hand; or, once every item is
/// done or a cancel was asked for, what any run's last batch does.
///
/// The run's place is read on its own, locking nothing, and the page it
/// names asked for unless this runner holds it, `in_hand`. The item is the
/// one started and not yet committed, if there is one: from the page while
/// it lists it, otherwise from its copy. Otherwise it is the page's first
/// whose `id` isn't among those done, and its first outside call writes
/// its start, its copy kept with the run's place ([`crate::ctx::ItemStart`]).
/// Its calls are keyed from the run and its `id`; an item started before
/// sends no changing call with no key again. Its writes commit with the
/// run's next place: the same page with this item done too, or, once no
/// other item of the page is left, the next page's cursor with none of it
/// done, or every item done.
#[allow(clippy::too_many_arguments)]
pub(super) async fn item(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    batches: Batches<'_>,
    plan: &BatchPlan,
    listed: &Listed,
    start: &super::BatchStart,
    saved: Saved<'_>,
    in_hand: &mut Option<InHand>,
    (now, lease_until): (i64, i64),
) -> Step {
    let id = SqlValue::Uuid(start.run);
    let (held, cancelled) = match calling::peek(ctx, plan, &id).await {
        Ok(found) => found,
        Err(step) => return step,
    };
    if cancelled || held.read_all {
        *in_hand = None;
        return batch(
            executor,
            ctx,
            batches,
            plan,
            start,
            saved,
            (now, lease_until),
        )
        .await;
    }
    let Some(each) = plan.each.action() else {
        return Step::Ended(Ran::Failed("a run with no action to call".into()));
    };
    let Some(codec) = listed.item else {
        return failed(ctx, start, "its items have no type it can keep").await;
    };
    let Place {
        cursor,
        mut done,
        started,
    } = match place_of(held.position.as_deref()) {
        Ok(place) => place,
        Err(why) => return failed(ctx, start, &why).await,
    };
    let page = match in_hand.take().filter(|page| page.cursor == cursor) {
        Some(page) => page,
        None => match asked(executor, ctx, listed, start, saved, cursor.clone()).await {
            Ok(page) => page,
            Err(step) => return step,
        },
    };
    let left = left(&page, &done);
    // The item to do: the one started before, wherever it is now, and
    // otherwise the page's first not done.
    let started = started.filter(|started| !done.contains(&started.id));
    let chosen: Option<(Value, String, bool)> = match &started {
        Some(started) => match page.ids.iter().position(|own| *own == started.id) {
            Some(at) => page
                .items
                .get(at)
                .map(|item| (item.clone(), started.id.clone(), true)),
            None => match batches.json.read(codec, &started.item) {
                Ok(item) => Some((item, started.id.clone(), true)),
                Err(_) => {
                    let why = "the item it started is no longer one this release reads";
                    return failed(ctx, start, why).await;
                }
            },
        },
        None => left.first().and_then(|&at| {
            Some((
                page.items.get(at)?.clone(),
                page.ids.get(at)?.clone(),
                false,
            ))
        }),
    };
    // Before its first outside call, a new item's copy is kept with the
    // run's place; an item started before has its copy kept already.
    let mut started_at = None;
    if let Some((item, own_id, false)) = &chosen {
        match batches.json.write(codec, item) {
            Ok(SqlValue::Json(text)) => {
                let copy = Started {
                    id: own_id.clone(),
                    item: text,
                };
                started_at = Some(place(cursor.as_deref(), &done, Some(&copy)));
            }
            _ => {
                let why = "it couldn't keep a copy of an item it was starting";
                return failed(ctx, start, why).await;
            }
        }
    }
    let open = match Batch::open_for_calls(ctx, &plan.store, plan.isolation, saved.system) {
        Ok(open) => open,
        Err(error) => {
            return Step::Ended(Ran::Paused(format!(
                "the store refused its batch ({error:?})"
            )));
        }
    };
    // The page after this one, with none of it done; or, after the last
    // page, every item done, the run kept where it got to.
    let onward = |last: String| match &page.next {
        Some(next) => Next {
            position: Some(place(Some(next), &[], None)),
            read_all: false,
            total: Total::Kept,
        },
        None => Next {
            position: Some(last),
            read_all: true,
            total: Total::Kept,
        },
    };
    // Nothing of the page left to do: an empty page, or one whose items
    // not done have gone. On to the page after it.
    let Some((item, own_id, resumed)) = chosen else {
        let last = held
            .position
            .clone()
            .unwrap_or_else(|| place(None, &[], None));
        return calling::committed(
            open,
            plan,
            &id,
            held.position.as_deref(),
            None,
            onward(last),
            (now, lease_until),
        )
        .await;
    };
    let finishes_page = !left
        .iter()
        .any(|&at| page.ids.get(at).is_some_and(|other| *other != own_id));
    let mut open = open;
    open.ctx().set_item_start(Some(crate::ctx::ItemStart {
        store: plan.store.clone(),
        run: id.clone(),
        from: held.position.clone(),
        to: started_at.clone().unwrap_or_default(),
        written: resumed,
        resumed,
    }));
    done.push(own_id.clone());
    let done_here = place(cursor.as_deref(), &done, None);
    let next = if finishes_page {
        onward(done_here)
    } else {
        Next {
            position: Some(done_here),
            read_all: false,
            total: Total::Kept,
        }
    };
    let args = arguments(&each.args, &item, saved.values);
    // Its calls are keyed from the run and its own `id`, by which a run
    // taken up again knows it, wherever it has moved on the page or
    // whether or not the page still lists it.
    open.ctx()
        .set_call_key(calling::SCOPE, calling::key(start, &format!("id {own_id}")));
    let ran = calling::run(executor, &mut open, each.callable, args).await;
    // The run's place is where the item's start left it, once written.
    let wrote = open
        .ctx()
        .set_item_start(None)
        .is_some_and(|start| start.written && !start.resumed);
    let held_at = if wrote {
        started_at
    } else {
        held.position.clone()
    };
    let stepped = calling::committed(
        open,
        plan,
        &id,
        held_at.as_deref(),
        Some((ran, None)),
        next,
        (now, lease_until),
    )
    .await;
    match stepped {
        Step::Next if finishes_page => Step::Next,
        // The page goes on in this runner's hands: its next item, or this
        // one again after a change by another transaction.
        Step::Next => {
            *in_hand = Some(page);
            Step::Item
        }
        Step::Changed => {
            *in_hand = Some(page);
            Step::Changed
        }
        ended => ended,
    }
}
