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
//! was asked with and the provider's own `id` of the item done last, and
//! each item's calls are keyed from the run and its `id`, never its
//! position on the page. A runner that doesn't hold the page, after a
//! crash, a deploy, a paused item or an invocation's budget, asks for it
//! again and carries on after that `id`, so an item the provider added or
//! removed in the meantime never shifts the run's place.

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

/// Why a run over a provider's list ends when the item it did last isn't
/// on the page it was walking, asked for again: it can't tell which of the
/// page's other items it did, and neither does any again nor passes any
/// over. Never the item's `id`, which may be personal.
pub const ITEM_GONE: &str = "the item it did last is no longer on the page it was walking, so it can't tell which of the page's items are done";

/// The place a run over a provider's list whose items make calls keeps
/// (chunk J6), from its row's position: the cursor the page in hand was
/// asked with, and the `id` of the item of it done last. A run that hasn't
/// asked for a page yet has neither. Kept as the JSON pair `[cursor, id]`,
/// either `null`.
fn place_of(position: Option<&str>) -> Result<(Option<String>, Option<String>), String> {
    let Some(text) = position else {
        return Ok((None, None));
    };
    serde_json::from_str::<(Option<String>, Option<String>)>(text)
        .map_err(|_| "its place in the list isn't one this release reads".to_string())
}

/// The position a run's row keeps for `cursor` and `done`, as
/// [`place_of`] reads it.
fn place(cursor: Option<&str>, done: Option<&str>) -> String {
    serde_json::Value::Array(vec![
        cursor.map_or(serde_json::Value::Null, |cursor| cursor.into()),
        done.map_or(serde_json::Value::Null, |done| done.into()),
    ])
    .to_string()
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

/// Where on `page` the item after the one whose `id` is `done` is: its
/// first item when none of it is done, and `None` when the page doesn't
/// list `done`.
fn after(page: &InHand, done: Option<&str>) -> Option<usize> {
    match done {
        None => Some(0),
        Some(done) => page.ids.iter().position(|id| id == done).map(|at| at + 1),
    }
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
/// names asked for unless this runner holds it, `in_hand`. A page held
/// that doesn't list the item done last is asked for again once, in case
/// another runner's was newer; one asked for that doesn't ends the run
/// `failed` ([`ITEM_GONE`]). The item's calls are keyed from the run and
/// its `id`, and its writes commit with the run's next place: the same
/// page with this item done, or, once it is the page's last, the next
/// page's cursor with none of it done, or every item done.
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
    let (cursor, done) = match place_of(held.position.as_deref()) {
        Ok(place) => place,
        Err(why) => return failed(ctx, start, &why).await,
    };
    let kept = in_hand.take().filter(|page| page.cursor == cursor);
    let asked_now = kept.is_none();
    let mut page = match kept {
        Some(page) => page,
        None => match asked(executor, ctx, listed, start, saved, cursor.clone()).await {
            Ok(page) => page,
            Err(step) => return step,
        },
    };
    let mut at = after(&page, done.as_deref());
    if at.is_none() && !asked_now {
        page = match asked(executor, ctx, listed, start, saved, cursor.clone()).await {
            Ok(page) => page,
            Err(step) => return step,
        };
        at = after(&page, done.as_deref());
    }
    let Some(at) = at else {
        return failed(ctx, start, ITEM_GONE).await;
    };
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
            position: Some(place(Some(next), None)),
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
    // after the one done last have gone. On to the page after it.
    let Some((item, own_id)) = page.items.get(at).zip(page.ids.get(at)) else {
        let last = held.position.clone().unwrap_or_else(|| place(None, None));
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
    let finishes_page = at + 1 == page.items.len();
    let done_here = place(cursor.as_deref(), Some(own_id));
    let next = if finishes_page {
        onward(done_here)
    } else {
        Next {
            position: Some(done_here),
            read_all: false,
            total: Total::Kept,
        }
    };
    let mut open = open;
    let args = arguments(&each.args, item, saved.values);
    // Its calls are keyed from the run and its own `id`, which a run taken
    // up again finds it by, wherever it has moved on the page.
    open.ctx()
        .set_call_key(calling::SCOPE, calling::key(start, &format!("id {own_id}")));
    let ran = calling::run(executor, &mut open, each.callable, args).await;
    let stepped = calling::committed(
        open,
        plan,
        &id,
        held.position.as_deref(),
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
