//! What an operator sees and does with `jadpo deliveries` (area 12, "What
//! an operator sees"; area 14, "Operator commands"; chunk 6.12): each delivery of
//! an event to a subscriber, and each schedule's run, as an item with a
//! state, and the actions that change one, each logged with who did it.
//!
//! - **Deliveries** are their records in `jadpo_deliveries`, in every
//!   store that holds an entity. An operator retries a `failed` one
//!   (`pending` again, due now, with a fresh budget: its attempts counted
//!   from none and its `within:` from the retry, `retried_at`), dismisses
//!   it (`dismissed`), cancels a `pending` one (`cancelled`), and resolves
//!   one whose outcome is unknown as done (`succeeded`) or not done
//!   (retried as above). Each is one statement that changes the record
//!   only from the state it was read in and writes its log row, so two
//!   operators never both act on it, and nothing is changed unlogged.
//! - **Schedule runs** are each schedule's latest run, in `schedules: {
//!   store: }`: one that failed, or whose outcome is unknown, is an item
//!   until a later run ends it or an operator settles it. Dismissing one,
//!   or resolving it as done, is its log row; retrying one, or resolving
//!   it as not done, asks the application's tick to run the schedule
//!   ([`super::schedules::watch::request_run`]), and a run asked for that
//!   way is `pending` until a tick takes it, which cancelling withdraws.
//! - **Parked queue messages** (chunk 7.7c) are their rows in
//!   `jadpo_parked_messages`, in the store a queue's events are kept in:
//!   `failed` until an operator retries one (`pending`, read again by the
//!   app's next tick) or dismisses it (`dismissed`).
//! - **Batch runs** are their rows in `jadpo_batch_runs`, in each store
//!   a batch walks: `running`, `finished`, `failed` or `cancelled`, as
//!   `batches.status` gives them. A failed one needs an operator until
//!   one dismisses it (its log row, as a schedule's run is dismissed),
//!   and one running is stopped after the batch in hand by a cancel
//!   ([`crate::batches::operator`]).
//! - **The log** (`jadpo_operator_actions`) is in the store the item is
//!   in: when, what, the item and its state then, the name the operator's
//!   machine gives, and the database role PostgreSQL authenticated, which
//!   the statement reads itself (`session_user`), so it can't be claimed.
//! - **What is kept.** A delivery dismissed or cancelled, and each log row,
//!   is kept 30 days after the operator acted, as run records are; the
//!   tick then deletes it, a log row once its delivery or run is gone
//!   ([`super::schedules`]; chunk 6.13).
//!
//! None of this runs the application's code: the tick's sweep delivers a
//! retried delivery, and its tick runs a schedule.

use std::collections::BTreeMap;

use crate::outbox::micros;
use crate::{Database, Host, SqlType, SqlValue, StoreError};

/// An item's states (area 12's table, and what an operator's action
/// leaves).
pub const PENDING: &str = "pending";
pub const RUNNING: &str = "running";
pub const SUCCEEDED: &str = "succeeded";
pub const FAILED: &str = "failed";
pub const OUTCOME_UNKNOWN: &str = "outcome_unknown";
pub const DISMISSED: &str = "dismissed";
pub const CANCELLED: &str = "cancelled";
/// A schedule's run that isn't its latest, or a skipped tick: nothing
/// to act on.
pub const SUPERSEDED: &str = "superseded";
/// A schedule's run an operator resolved as done.
pub const RESOLVED: &str = "resolved";

/// A delivery whose action, with several changing calls, no longer
/// matches the record of its steps (chunk 7.5b): held for an operator to
/// deploy a fix and retry, or abandon.
pub const DIVERGED: &str = crate::outbox::DIVERGED;
/// A delivery, or a route's record, whose action with several changing
/// calls an operator abandoned (chunk 7.5c): it never runs again, and its
/// step list is kept 30 days.
pub const ABANDONED: &str = "abandoned";
/// A route's record of several changing calls that ended without
/// committing and whose client's key has lapsed (chunk 7.5c).
pub const UNFINISHED: &str = "unfinished";

/// A delivery a circuit breaker holds while a provider it calls is
/// unavailable (chunk 7.2b).
pub const HELD: &str = crate::breaker::HELD;

/// A delivery whose unkeyed call is on its way out (chunk 7.0c): shown
/// as `running`, as a worker has it.
pub const SENDING: &str = crate::outbox::SENDING;

/// A record's state as an operator is shown it.
fn shown_state(state: &str) -> String {
    if state == SENDING { RUNNING } else { state }.to_string()
}

/// The states an operator is shown by default: those that need one.
pub const NEEDS_AN_OPERATOR: [&str; 4] = [FAILED, OUTCOME_UNKNOWN, DIVERGED, UNFINISHED];

/// The columns every item is read with: its id, kind, target (the
/// subscriber's or the schedule's identity key), event, state, attempts,
/// when it was last tried (a run's start), its next attempt, its
/// failure's code and kind, its last operator action (when, which, by
/// whom and as which role), and the time it is ordered by; then a
/// delivery's connection and time held, while a circuit breaker holds it
/// (chunk 7.2b).
const DELIVERY_COLUMNS: &str = "\"d\".\"id\", 'delivery', \"d\".\"subscriber\", \"o\".\"event\", \"d\".\"status\", \"d\".\"attempts\", \"d\".\"last_tried_at\", \"d\".\"next_attempt_at\", \"d\".\"last_failure\" ->> 'code', \"d\".\"last_failure\" ->> 'kind', \"a\".\"acted_at\", \"a\".\"action\", \"a\".\"operator\", \"a\".\"role\", COALESCE(\"d\".\"last_tried_at\", \"o\".\"emitted_at\"), \"d\".\"held_for\", \"d\".\"held_since\"";

fn delivery_from() -> &'static str {
    "FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" LEFT JOIN \"jadpo_operator_actions\" AS \"a\" ON \"a\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_operator_actions\" AS \"l\" WHERE \"l\".\"item\" = \"d\".\"id\" ORDER BY \"l\".\"acted_at\" DESC, \"l\".\"id\" DESC LIMIT 1)"
}

/// A schedule run's state: dismissed or resolved by an operator, else
/// its outcome.
const RUN_COLUMNS: &str = "\"r\".\"id\", 'schedule_run', \"r\".\"schedule\", NULL::text, CASE WHEN \"a\".\"action\" = 'dismiss' THEN 'dismissed' WHEN \"a\".\"action\" = 'resolve_done' THEN 'resolved' ELSE \"r\".\"outcome\" END, NULL::int4, \"r\".\"started_at\", NULL::timestamptz, \"r\".\"failure\" ->> 'code', \"r\".\"failure\" ->> 'kind', \"a\".\"acted_at\", \"a\".\"action\", \"a\".\"operator\", \"a\".\"role\", \"r\".\"started_at\"";

/// The last operator action on run `"r"`.
fn run_action() -> &'static str {
    "LEFT JOIN \"jadpo_operator_actions\" AS \"a\" ON \"a\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_operator_actions\" AS \"l\" WHERE \"l\".\"item\" = \"r\".\"id\" ORDER BY \"l\".\"acted_at\" DESC, \"l\".\"id\" DESC LIMIT 1)"
}

/// A route's record as an operator item's state: `diverged` or
/// `abandoned` as kept, else `unfinished` (chunk 7.5c).
const REQUEST_STATE: &str = "CASE WHEN \"r\".\"state\" IN ('diverged', 'abandoned') THEN \"r\".\"state\" ELSE 'unfinished' END";

/// A route's record of several changing calls as an item (chunk 7.5c):
/// its id, its action, its state, when its last run took it (and so its
/// order), `diverged` as its code when it diverged, and its last operator
/// action. Never its key, which its client sent.
fn request_columns() -> String {
    format!(
        "\"r\".\"id\", 'request', \"r\".\"action\", NULL::text, {REQUEST_STATE}, NULL::int4, \"r\".\"taken_at\", NULL::timestamptz, CASE WHEN \"r\".\"state\" = 'diverged' THEN 'diverged' END, NULL::text, \"a\".\"acted_at\", \"a\".\"action\", \"a\".\"operator\", \"a\".\"role\", \"r\".\"taken_at\", NULL::text, NULL::timestamptz"
    )
}

/// Routes' records that are operator items: abandoned, or last taken at
/// or before `$2`, so their client's key has lapsed.
fn request_from() -> &'static str {
    "FROM \"jadpo_step_records\" AS \"r\" LEFT JOIN \"jadpo_operator_actions\" AS \"a\" ON \"a\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_operator_actions\" AS \"l\" WHERE \"l\".\"item\" = \"r\".\"id\" ORDER BY \"l\".\"acted_at\" DESC, \"l\".\"id\" DESC LIMIT 1) WHERE \"r\".\"scope\" <> 'delivery' AND (\"r\".\"state\" = 'abandoned' OR \"r\".\"taken_at\" <= $2)"
}

/// Routes' records in states `$1`, as items, whose key lapsed by `$2`,
/// most recent first, at most `$3` (chunk 7.5c).
pub fn requests_sql() -> String {
    format!(
        "SELECT {} {} AND {REQUEST_STATE} = ANY($1::text[]) ORDER BY 15 DESC, \"r\".\"id\" DESC LIMIT $3",
        request_columns(),
        request_from()
    )
}

/// A batch run's state as an item: `dismissed` once an operator set a
/// failed one aside, else its own.
const BATCH_STATE: &str = "CASE WHEN \"r\".\"state\" = 'failed' AND \"a\".\"action\" = 'dismiss' THEN 'dismissed' ELSE \"r\".\"state\" END";

/// A batch run as an item: its call as its target, its state, when it
/// ended or else started, ordered by when it ended or last moved, its
/// last operator action; then its items done, its estimated total and its
/// problems.
fn batch_columns() -> String {
    format!(
        "\"r\".\"id\", 'batch_run', \"r\".\"batch\", NULL::text, {BATCH_STATE}, NULL::int4, COALESCE(\"r\".\"finished_at\", \"r\".\"started_at\"), NULL::timestamptz, NULL::text, NULL::text, \"a\".\"acted_at\", \"a\".\"action\", \"a\".\"operator\", \"a\".\"role\", COALESCE(\"r\".\"finished_at\", \"r\".\"stepped_at\"), \"r\".\"items_done\", \"r\".\"estimated_total\", \"r\".\"problems\""
    )
}

fn batch_from() -> &'static str {
    "FROM \"jadpo_batch_runs\" AS \"r\" LEFT JOIN \"jadpo_operator_actions\" AS \"a\" ON \"a\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_operator_actions\" AS \"l\" WHERE \"l\".\"item\" = \"r\".\"id\" ORDER BY \"l\".\"acted_at\" DESC, \"l\".\"id\" DESC LIMIT 1)"
}

/// The batch runs in states `$1`, as items, most recent first, at most
/// `$2`.
pub fn batches_sql() -> String {
    format!(
        "SELECT {} {} WHERE {BATCH_STATE} = ANY($1::text[]) ORDER BY 15 DESC, \"r\".\"id\" DESC LIMIT $2",
        batch_columns(),
        batch_from()
    )
}

/// The batch runs, as items, whose id, as 32 hex digits, ends with `$1`.
pub fn find_batch_sql() -> String {
    format!(
        "SELECT {} {} WHERE substr(replace(\"r\".\"id\"::text, '-', ''), 33 - length($1::text)) = $1::text",
        batch_columns(),
        batch_from()
    )
}

/// How many batch runs, as items, are in each state.
pub fn batch_counts_sql() -> String {
    format!("SELECT {BATCH_STATE}, count(*) {} GROUP BY 1", batch_from())
}

/// The routes' records, as items whose key lapsed by `$2`, whose id ends
/// with `$1`.
pub fn find_request_sql() -> String {
    format!(
        "SELECT {} {} AND substr(replace(\"r\".\"id\"::text, '-', ''), 33 - length($1::text)) = $1::text",
        request_columns(),
        request_from()
    )
}

/// How many routes' records, as items whose key lapsed by `$1`, are in
/// each state.
pub fn request_counts_sql() -> String {
    format!(
        "SELECT {REQUEST_STATE}, count(*) FROM \"jadpo_step_records\" AS \"r\" WHERE \"r\".\"scope\" <> 'delivery' AND (\"r\".\"state\" = 'abandoned' OR \"r\".\"taken_at\" <= $1) GROUP BY 1"
    )
}

/// The deliveries in states `$1`, most recently tried first, at most
/// `$2`.
pub fn deliveries_sql() -> String {
    format!(
        "SELECT {DELIVERY_COLUMNS} {} WHERE \"d\".\"status\" = ANY($1::text[]) ORDER BY 15 DESC, \"d\".\"id\" DESC LIMIT $2",
        delivery_from()
    )
}

/// The deliveries whose id, as 32 hex digits, ends with `$1`.
pub fn find_delivery_sql() -> String {
    format!(
        "SELECT {DELIVERY_COLUMNS} {} WHERE substr(replace(\"d\".\"id\"::text, '-', ''), 33 - length($1::text)) = $1::text",
        delivery_from()
    )
}

/// How many deliveries are in each state.
pub const DELIVERY_COUNTS: &str =
    "SELECT \"status\", count(*) FROM \"jadpo_deliveries\" GROUP BY \"status\"";

/// Each schedule's latest run, a skipped tick aside, in states `$1`,
/// unless an operator dismissed it or resolved it as done: most recent
/// first, at most `$2`.
pub fn runs_sql() -> String {
    format!(
        "SELECT {RUN_COLUMNS} FROM (SELECT * FROM \"jadpo_schedule_runs\" AS \"s\" WHERE \"s\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_schedule_runs\" AS \"l\" WHERE \"l\".\"schedule\" = \"s\".\"schedule\" AND \"l\".\"outcome\" <> 'skipped' ORDER BY \"l\".\"started_at\" DESC, \"l\".\"id\" DESC LIMIT 1)) AS \"r\" {} WHERE \"r\".\"outcome\" = ANY($1::text[]) AND \"a\".\"action\" IS DISTINCT FROM 'dismiss' AND \"a\".\"action\" IS DISTINCT FROM 'resolve_done' ORDER BY 15 DESC, \"r\".\"id\" DESC LIMIT $2",
        run_action()
    )
}

/// The runs an operator dismissed, most recent first, at most `$1`.
pub fn dismissed_runs_sql() -> String {
    format!(
        "SELECT {RUN_COLUMNS} FROM \"jadpo_schedule_runs\" AS \"r\" {} WHERE \"a\".\"action\" = 'dismiss' ORDER BY 15 DESC, \"r\".\"id\" DESC LIMIT $1",
        run_action()
    )
}

/// The runs asked for by hand that an operator cancelled before a tick
/// took them, which only the log keeps: most recent first, at most `$1`.
pub const CANCELLED_RUNS: &str = "SELECT \"item\", 'schedule_run', \"target\", NULL::text, 'cancelled', NULL::int4, NULL::timestamptz, NULL::timestamptz, NULL::text, NULL::text, \"acted_at\", \"action\", \"operator\", \"role\", \"acted_at\" FROM \"jadpo_operator_actions\" WHERE \"kind\" = 'schedule_run' AND \"action\" = 'cancel' ORDER BY \"acted_at\" DESC, \"id\" DESC LIMIT $1";

/// The runs asked for by hand that no tick has taken yet (chunk 6.2d).
pub const REQUESTED_RUNS: &str = "SELECT \"run_requested\", 'schedule_run', \"schedule\", NULL::text, 'pending', NULL::int4, NULL::timestamptz, NULL::timestamptz, NULL::text, NULL::text, NULL::timestamptz, NULL::text, NULL::text, NULL::text, NULL::timestamptz FROM \"jadpo_schedules\" WHERE \"run_requested\" IS NOT NULL ORDER BY \"schedule\"";

/// The run records whose id, as 32 hex digits, ends with `$1`, each with
/// whether it is its schedule's latest run, a skipped tick aside.
pub fn find_run_sql() -> String {
    format!(
        "SELECT {RUN_COLUMNS}, \"r\".\"outcome\" <> 'skipped' AND \"r\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_schedule_runs\" AS \"l\" WHERE \"l\".\"schedule\" = \"r\".\"schedule\" AND \"l\".\"outcome\" <> 'skipped' ORDER BY \"l\".\"started_at\" DESC, \"l\".\"id\" DESC LIMIT 1) FROM \"jadpo_schedule_runs\" AS \"r\" {} WHERE substr(replace(\"r\".\"id\"::text, '-', ''), 33 - length($1::text)) = $1::text",
        run_action()
    )
}

/// The runs asked for by hand, not yet taken, whose id ends with `$1`.
pub const FIND_REQUESTED: &str = "SELECT \"run_requested\", 'schedule_run', \"schedule\", NULL::text, 'pending', NULL::int4, NULL::timestamptz, NULL::timestamptz, NULL::text, NULL::text, NULL::timestamptz, NULL::text, NULL::text, NULL::text, NULL::timestamptz FROM \"jadpo_schedules\" WHERE substr(replace(\"run_requested\"::text, '-', ''), 33 - length($1::text)) = $1::text";

/// Moves delivery `$1` from state `$5` to `$6` at `$2`, due at `$8`, a
/// fresh budget when `$9` (its attempts from none and its `within:` from
/// now), and logs it as action `$7` with id `$3` by `$4`: one statement,
/// so the change and its log row commit together, and only from the
/// state it was read in. The role it was logged as.
pub const ACT_DELIVERY: &str = "WITH \"d\" AS (UPDATE \"jadpo_deliveries\" SET \"status\" = $6, \"next_attempt_at\" = $8, \"attempts\" = CASE WHEN $9 THEN 0 ELSE \"attempts\" END, \"retried_at\" = CASE WHEN $9 THEN $2 ELSE \"retried_at\" END, \"held_ms\" = CASE WHEN $9 THEN NULL ELSE \"held_ms\" END WHERE \"id\" = $1 AND \"status\" = $5 RETURNING \"id\", \"subscriber\", \"outbox_id\") INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, $7, 'delivery', \"d\".\"id\", \"d\".\"subscriber\", \"o\".\"event\", $5, $4, session_user FROM \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" RETURNING \"role\"";

/// [`ACT_DELIVERY`] with its record of several changing calls `$10`, in
/// the same store, made ready for the retry in the same statement (chunk
/// 7.5c): its generation back to none, as its attempts are, and when
/// `$11` names a step, that step's answer cleared and its key moved to
/// the next generation, sent at `$2`.
pub const RETRY_WITH_RECORD: &str = "WITH \"d\" AS (UPDATE \"jadpo_deliveries\" SET \"status\" = $6, \"next_attempt_at\" = $8, \"attempts\" = CASE WHEN $9 THEN 0 ELSE \"attempts\" END, \"retried_at\" = CASE WHEN $9 THEN $2 ELSE \"retried_at\" END, \"held_ms\" = CASE WHEN $9 THEN NULL ELSE \"held_ms\" END WHERE \"id\" = $1 AND \"status\" = $5 RETURNING \"id\", \"subscriber\", \"outbox_id\"), \"r\" AS (UPDATE \"jadpo_step_records\" SET \"generation\" = 0 WHERE \"id\" = $10 AND \"state\" <> 'abandoned' AND EXISTS (SELECT 1 FROM \"d\") RETURNING \"id\"), \"s\" AS (UPDATE \"jadpo_steps\" SET \"key_generation\" = \"key_generation\" + 1, \"outcome\" = NULL, \"answer\" = NULL, \"answered_at\" = NULL, \"dispatched_at\" = $2 WHERE \"record_id\" IN (SELECT \"id\" FROM \"r\") AND \"position\" = $11::int4 RETURNING 1) INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, $7, 'delivery', \"d\".\"id\", \"d\".\"subscriber\", \"o\".\"event\", $5, $4, session_user FROM \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" RETURNING \"role\"";

/// [`ACT_DELIVERY`] abandoning its record `$10` in the same store, in the
/// same statement, at `$2` (chunk 7.5c).
pub const ABANDON_WITH_RECORD: &str = "WITH \"d\" AS (UPDATE \"jadpo_deliveries\" SET \"status\" = $6, \"next_attempt_at\" = $8, \"attempts\" = CASE WHEN $9 THEN 0 ELSE \"attempts\" END, \"retried_at\" = CASE WHEN $9 THEN $2 ELSE \"retried_at\" END, \"held_ms\" = CASE WHEN $9 THEN NULL ELSE \"held_ms\" END WHERE \"id\" = $1 AND \"status\" = $5 RETURNING \"id\", \"subscriber\", \"outbox_id\"), \"r\" AS (UPDATE \"jadpo_step_records\" SET \"state\" = 'abandoned', \"taken_at\" = $2 WHERE \"id\" = $10 AND EXISTS (SELECT 1 FROM \"d\") RETURNING \"id\") INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, $7, 'delivery', \"d\".\"id\", \"d\".\"subscriber\", \"o\".\"event\", $5, $4, session_user FROM \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" RETURNING \"role\"";

/// [`ACT_DELIVERY`]'s first half on a store that runs no write inside a
/// `WITH` (D1; chunk Q20d): delivery `$1` moved at `$2` from state `$3`
/// to `$4`, due at `$5`, with a fresh budget when `$6`, giving back its
/// subscriber. Its event is read first
/// ([`DELIVERY_EVENT`]), and its log row written after it ([`LOG_ITEM`]),
/// in the same transaction.
pub const MOVE_DELIVERY: &str = "UPDATE \"jadpo_deliveries\" SET \"status\" = $4, \"next_attempt_at\" = $5, \"attempts\" = CASE WHEN $6 THEN 0 ELSE \"attempts\" END, \"retried_at\" = CASE WHEN $6 THEN $2 ELSE \"retried_at\" END, \"held_ms\" = CASE WHEN $6 THEN NULL ELSE \"held_ms\" END WHERE \"id\" = $1 AND \"status\" = $3 RETURNING \"subscriber\"";

/// The event delivery `$1` delivers, for its log row on D1.
pub const DELIVERY_EVENT: &str = "SELECT \"o\".\"event\" FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" WHERE \"d\".\"id\" = $1";

/// An operator's log row on D1 (chunk Q20d), written in the transaction
/// that changes its item: id `$1`, at `$2`, action `$3` on item `$5` of
/// kind `$4`, its target `$6`, its event `$7` and its state then `$8`, by
/// `$9`. The role it was logged as.
pub const LOG_ITEM: &str = "INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, session_user) RETURNING \"role\"";

/// [`ACT_MESSAGE`]'s first half on D1 (chunk Q20d): message `$1` moved
/// at `$2` from state `$3` to `$4`, giving back its queue and event.
pub const MOVE_MESSAGE: &str = "UPDATE \"jadpo_parked_messages\" SET \"status\" = $4, \"retried_at\" = CASE WHEN $4 = 'pending' THEN $2 ELSE \"retried_at\" END WHERE \"id\" = $1 AND \"status\" = $3 RETURNING \"queue\", \"event\"";

/// [`CANCEL_REQUEST`]'s first half on D1 (chunk Q20d): the run asked for
/// by hand `$1` withdrawn, giving back its schedule.
pub const WITHDRAW_REQUEST: &str = "UPDATE \"jadpo_schedules\" SET \"run_requested\" = NULL WHERE \"run_requested\" = $1 RETURNING \"schedule\"";

/// Logs run `$1`, while its outcome is `$6` and no operator has settled
/// it, as action `$5` at `$2` with id `$3` by `$4`: a dismissal, or a
/// resolution as done. The role it was logged as.
pub const SETTLE_RUN: &str = "INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, $5, 'schedule_run', \"r\".\"id\", \"r\".\"schedule\", NULL, \"r\".\"outcome\", $4, session_user FROM \"jadpo_schedule_runs\" AS \"r\" WHERE \"r\".\"id\" = $1 AND \"r\".\"outcome\" = $6 AND NOT EXISTS (SELECT 1 FROM \"jadpo_operator_actions\" AS \"a\" WHERE \"a\".\"item\" = \"r\".\"id\" AND \"a\".\"action\" IN ('dismiss', 'resolve_done')) RETURNING \"role\"";

/// Withdraws the run asked for by hand with id `$1`, unless a tick has
/// taken it, and logs it as cancelled at `$2` with id `$3` by `$4`. The
/// role it was logged as.
pub const CANCEL_REQUEST: &str = "WITH \"s\" AS (UPDATE \"jadpo_schedules\" SET \"run_requested\" = NULL WHERE \"run_requested\" = $1 RETURNING \"schedule\") INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, 'cancel', 'schedule_run', $1, \"s\".\"schedule\", NULL, 'pending', $4, session_user FROM \"s\" RETURNING \"role\"";

/// Logs action `$3` on schedule `$5`'s run `$4`, which was `$6`, at `$2`
/// with id `$1` by `$7`: a retry, or a resolution as not done, once the
/// tick has been asked for the run. The role it was logged as.
pub const LOG_RUN: &str = "INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") VALUES ($1, $2, $3, 'schedule_run', $4, $5, NULL, $6, $7, session_user) RETURNING \"role\"";

/// A parked queue message's columns (chunk 7.7c): its queue as its
/// target, the event it was read as when it got that far, its state, when
/// it was parked, and why as its code.
const MESSAGE_COLUMNS: &str = "\"m\".\"id\", 'message', \"m\".\"queue\", \"m\".\"event\", \"m\".\"status\", NULL::int4, \"m\".\"parked_at\", NULL::timestamptz, \"m\".\"reason\", NULL::text, \"a\".\"acted_at\", \"a\".\"action\", \"a\".\"operator\", \"a\".\"role\", COALESCE(\"m\".\"retried_at\", \"m\".\"parked_at\")";

fn message_from() -> &'static str {
    "FROM \"jadpo_parked_messages\" AS \"m\" LEFT JOIN \"jadpo_operator_actions\" AS \"a\" ON \"a\".\"id\" = (SELECT \"l\".\"id\" FROM \"jadpo_operator_actions\" AS \"l\" WHERE \"l\".\"item\" = \"m\".\"id\" ORDER BY \"l\".\"acted_at\" DESC, \"l\".\"id\" DESC LIMIT 1)"
}

/// The parked messages in states `$1`, most recent first, at most `$2`.
pub fn messages_sql() -> String {
    format!(
        "SELECT {MESSAGE_COLUMNS} {} WHERE \"m\".\"status\" = ANY($1::text[]) ORDER BY 15 DESC, \"m\".\"id\" DESC LIMIT $2",
        message_from()
    )
}

/// The parked messages whose id, as 32 hex digits, ends with `$1`.
pub fn find_message_sql() -> String {
    format!(
        "SELECT {MESSAGE_COLUMNS} {} WHERE substr(replace(\"m\".\"id\"::text, '-', ''), 33 - length($1::text)) = $1::text",
        message_from()
    )
}

/// How many parked messages are in each state.
pub const MESSAGE_COUNTS: &str =
    "SELECT \"status\", count(*) FROM \"jadpo_parked_messages\" GROUP BY \"status\"";

/// Moves parked message `$1` from state `$5` to `$6` at `$2`, and logs it
/// as action `$7` with id `$3` by `$4`: a retry, `pending` for the app's
/// next tick, or a dismissal. The role it was logged as.
pub const ACT_MESSAGE: &str = "WITH \"m\" AS (UPDATE \"jadpo_parked_messages\" SET \"status\" = $6, \"retried_at\" = CASE WHEN $6 = 'pending' THEN $2 ELSE \"retried_at\" END WHERE \"id\" = $1 AND \"status\" = $5 RETURNING \"id\", \"queue\", \"event\") INSERT INTO \"jadpo_operator_actions\" (\"id\", \"acted_at\", \"action\", \"kind\", \"item\", \"target\", \"event\", \"was\", \"operator\", \"role\") SELECT $3, $2, $7, 'message', \"m\".\"id\", \"m\".\"queue\", \"m\".\"event\", $5, $4, session_user FROM \"m\" RETURNING \"role\"";

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Delivery,
    ScheduleRun,
    /// A route's record of several changing calls whose client's key
    /// lapsed (chunk 7.5c).
    Request,
    /// A queue message parked for an operator (chunk 7.7c).
    Message,
    /// A batch run, kept in a store a batch walks.
    Batch,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Delivery => "delivery",
            Kind::ScheduleRun => "schedule_run",
            Kind::Request => "request",
            Kind::Message => "message",
            Kind::Batch => crate::batches::operator::KIND,
        }
    }
}

/// The last thing an operator did to an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Acted {
    pub at: i64,
    pub action: String,
    pub operator: String,
    pub role: String,
}

/// A delivery or a schedule's run as an operator sees it, times in
/// milliseconds since the epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: [u8; 16],
    pub kind: Kind,
    /// The subscriber's identity key, the schedule's, or a route's
    /// record's action's.
    pub target: String,
    /// A delivery's event type's identity key.
    pub event: Option<String>,
    pub state: String,
    /// A delivery's attempts.
    pub attempts: Option<i32>,
    /// When a delivery was last tried, or a run started.
    pub last_tried: Option<i64>,
    /// A pending delivery's next attempt.
    pub next_attempt: Option<i64>,
    pub code: Option<String>,
    pub failure_kind: Option<String>,
    pub acted: Option<Acted>,
    /// The time it is ordered by, most recent first.
    pub at: Option<i64>,
    /// Whether a run is its schedule's latest; always true of a delivery.
    pub latest: bool,
    /// A held delivery's connection, whose circuit breaker holds it, and
    /// since when (chunk 7.2b).
    pub held_for: Option<String>,
    pub held_since: Option<i64>,
    /// A batch run's counts.
    pub batch: Option<BatchCounts>,
}

/// How far a batch run is, as `batches.status` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchCounts {
    pub items_done: i64,
    /// Its estimate, or once finished the items it did.
    pub total: Option<i64>,
    pub problems: i64,
}

/// The states [`items`] lists.
pub fn listable(state: &str) -> bool {
    [
        PENDING,
        RUNNING,
        HELD,
        FAILED,
        OUTCOME_UNKNOWN,
        DIVERGED,
        UNFINISHED,
        ABANDONED,
        DISMISSED,
        CANCELLED,
    ]
    .contains(&state)
}

/// What a store holds: deliveries, when it holds an entity, schedules'
/// runs, when it is `schedules: { store: }`, and the records of actions
/// with several changing calls, when one keeps them there (chunk 7.5c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holds {
    pub deliveries: bool,
    pub runs: bool,
    pub steps: bool,
    /// Parked queue messages, when it is the store queues' events are
    /// kept in (chunk 7.7c).
    pub messages: bool,
    /// Batch runs, when a batch walks it.
    pub batches: bool,
}

/// When a route's record last taken at `now` less a day was: its
/// client's key has lapsed, so it is an operator's item.
fn lapsed(now: i64) -> SqlValue {
    micros(now.saturating_sub(crate::unfinished::ROUTE_LAPSES_MS))
}

/// The items in `states` in one store at `now`, most recent first, at
/// most `limit` of each kind.
pub async fn items(
    database: &dyn Database,
    holds: Holds,
    states: &[&str],
    limit: i64,
    now: i64,
) -> Result<Vec<Item>, StoreError> {
    let mut out = Vec::new();
    // A delivery `sending` its unkeyed call (chunk 7.0c) is running.
    let wanted = SqlValue::Array(
        SqlType::Text,
        states
            .iter()
            .flat_map(|s| {
                if *s == RUNNING {
                    vec![RUNNING, SENDING]
                } else {
                    vec![*s]
                }
            })
            .map(|s| SqlValue::Text(s.to_string()))
            .collect(),
    );
    if holds.deliveries {
        let rows = database
            .query_once(&deliveries_sql(), &[wanted.clone(), SqlValue::Int8(limit)])
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.steps {
        let rows = database
            .query_once(
                &requests_sql(),
                &[wanted.clone(), lapsed(now), SqlValue::Int8(limit)],
            )
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.messages {
        let parked: Vec<SqlValue> = states
            .iter()
            .filter(|s| [FAILED, PENDING, DISMISSED].contains(s))
            .map(|s| SqlValue::Text(s.to_string()))
            .collect();
        if !parked.is_empty() {
            let rows = database
                .query_once(
                    &messages_sql(),
                    &[
                        SqlValue::Array(SqlType::Text, parked),
                        SqlValue::Int8(limit),
                    ],
                )
                .await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
    }
    if holds.batches {
        let kept: Vec<SqlValue> = states
            .iter()
            .filter(|s| [FAILED, RUNNING, CANCELLED, DISMISSED].contains(s))
            .map(|s| SqlValue::Text(s.to_string()))
            .collect();
        if !kept.is_empty() {
            let rows = database
                .query_once(
                    &batches_sql(),
                    &[SqlValue::Array(SqlType::Text, kept), SqlValue::Int8(limit)],
                )
                .await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
    }
    if holds.runs {
        let by_outcome: Vec<SqlValue> = states
            .iter()
            .filter(|s| [FAILED, OUTCOME_UNKNOWN, RUNNING].contains(s))
            .map(|s| SqlValue::Text(s.to_string()))
            .collect();
        if !by_outcome.is_empty() {
            let rows = database
                .query_once(
                    &runs_sql(),
                    &[
                        SqlValue::Array(SqlType::Text, by_outcome),
                        SqlValue::Int8(limit),
                    ],
                )
                .await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
        if states.contains(&DISMISSED) {
            let rows = database
                .query_once(&dismissed_runs_sql(), &[SqlValue::Int8(limit)])
                .await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
        if states.contains(&CANCELLED) {
            let rows = database
                .query_once(CANCELLED_RUNS, &[SqlValue::Int8(limit)])
                .await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
        if states.contains(&PENDING) {
            let rows = database.query_once(REQUESTED_RUNS, &[]).await?;
            out.extend(rows.iter().filter_map(|row| read_item(row)));
        }
    }
    sort(&mut out);
    Ok(out)
}

/// Most recent first; a run asked for by hand, which has no time yet,
/// first of all.
pub fn sort(items: &mut [Item]) {
    items.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
    items.sort_by_key(|item| item.at.is_some());
}

/// How many of one store's deliveries are in each state; with its
/// schedules' runs, how many schedules' latest runs need an operator or
/// run, and how many runs asked for by hand wait.
pub async fn counts(
    database: &dyn Database,
    holds: Holds,
    now: i64,
) -> Result<BTreeMap<String, u64>, StoreError> {
    let mut out = BTreeMap::new();
    if holds.deliveries {
        for row in database.query_once(DELIVERY_COUNTS, &[]).await? {
            if let (Some(SqlValue::Text(state)), Some(SqlValue::Int8(n))) =
                (row.first(), row.get(1))
            {
                *out.entry(shown_state(state)).or_default() += u64::try_from(*n).unwrap_or(0);
            }
        }
    }
    if holds.steps {
        for row in database
            .query_once(&request_counts_sql(), &[lapsed(now)])
            .await?
        {
            if let (Some(SqlValue::Text(state)), Some(SqlValue::Int8(n))) =
                (row.first(), row.get(1))
            {
                *out.entry(state.clone()).or_default() += u64::try_from(*n).unwrap_or(0);
            }
        }
    }
    if holds.messages {
        for row in database.query_once(MESSAGE_COUNTS, &[]).await? {
            if let (Some(SqlValue::Text(state)), Some(SqlValue::Int8(n))) =
                (row.first(), row.get(1))
            {
                *out.entry(state.clone()).or_default() += u64::try_from(*n).unwrap_or(0);
            }
        }
    }
    if holds.batches {
        for row in database.query_once(&batch_counts_sql(), &[]).await? {
            if let (Some(SqlValue::Text(state)), Some(SqlValue::Int8(n))) =
                (row.first(), row.get(1))
            {
                *out.entry(state.clone()).or_default() += u64::try_from(*n).unwrap_or(0);
            }
        }
    }
    if holds.runs {
        for item in items(
            database,
            Holds {
                deliveries: false,
                runs: true,
                steps: false,
                messages: false,
                batches: false,
            },
            &[FAILED, OUTCOME_UNKNOWN, RUNNING, PENDING],
            10_000,
            now,
        )
        .await?
        {
            *out.entry(item.state).or_default() += 1;
        }
    }
    Ok(out)
}

/// The items in one store at `now` whose id, as 32 hex digits, ends
/// with `suffix`.
pub async fn find(
    database: &dyn Database,
    holds: Holds,
    suffix: &str,
    now: i64,
) -> Result<Vec<Item>, StoreError> {
    let suffix = SqlValue::Text(suffix.to_string());
    let mut out = Vec::new();
    if holds.deliveries {
        let rows = database
            .query_once(&find_delivery_sql(), std::slice::from_ref(&suffix))
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.steps {
        let rows = database
            .query_once(&find_request_sql(), &[suffix.clone(), lapsed(now)])
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.messages {
        let rows = database
            .query_once(&find_message_sql(), std::slice::from_ref(&suffix))
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.batches {
        let rows = database
            .query_once(&find_batch_sql(), std::slice::from_ref(&suffix))
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    if holds.runs {
        let rows = database
            .query_once(&find_run_sql(), std::slice::from_ref(&suffix))
            .await?;
        out.extend(rows.iter().filter_map(|row| {
            let mut item = read_item(row)?;
            item.latest = matches!(row.get(15), Some(SqlValue::Bool(true)));
            if !item.latest && item.state != RUNNING {
                item.state = SUPERSEDED.to_string();
            }
            Some(item)
        }));
        let rows = database
            .query_once(FIND_REQUESTED, std::slice::from_ref(&suffix))
            .await?;
        out.extend(rows.iter().filter_map(|row| read_item(row)));
    }
    Ok(out)
}

/// What an operator does to an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Retry,
    Dismiss,
    Cancel,
    ResolveDone,
    ResolveNotDone,
    /// A retry whose step in doubt, or that failed, didn't take effect: it
    /// is sent again under its next key generation (chunk 7.5c).
    RetryNotDone,
    /// An action with several changing calls ended for good, its step
    /// list kept (chunk 7.5c).
    Abandon,
}

impl Action {
    /// Its name in the log.
    pub fn word(self) -> &'static str {
        match self {
            Action::Retry => "retry",
            Action::Dismiss => "dismiss",
            Action::Cancel => "cancel",
            Action::ResolveDone => "resolve_done",
            Action::ResolveNotDone => "resolve_not_done",
            Action::RetryNotDone => "retry_not_done",
            Action::Abandon => "abandon",
        }
    }

    /// The state it acts on, the first of those it acts on.
    pub fn from_state(self) -> &'static str {
        match self {
            Action::Retry | Action::Dismiss | Action::RetryNotDone | Action::Abandon => FAILED,
            Action::Cancel => PENDING,
            Action::ResolveDone | Action::ResolveNotDone => OUTCOME_UNKNOWN,
        }
    }

    /// The states it acts on, for an item of `kind`: a delivery that
    /// diverged is retried or abandoned, one in doubt or that failed with
    /// a record is sent again "not done" or abandoned, and a route's
    /// record is only abandoned (chunk 7.5c).
    pub fn from_states(self, kind: Kind) -> &'static [&'static str] {
        match (kind, self) {
            (Kind::Request, Action::Abandon) => &[UNFINISHED, DIVERGED],
            (Kind::Request, _) => &[],
            // A parked queue message is only retried or dismissed (chunk
            // 7.7c).
            (Kind::Message, Action::Retry | Action::Dismiss) => &[FAILED],
            (Kind::Message, _) => &[],
            // A batch run that is going is stopped after the batch in
            // hand, and one that failed is set aside.
            (Kind::Batch, Action::Cancel) => &[RUNNING],
            (Kind::Batch, Action::Dismiss) => &[FAILED],
            (Kind::Batch, _) => &[],
            (Kind::ScheduleRun, Action::RetryNotDone | Action::Abandon) => &[],
            (Kind::ScheduleRun, Action::Retry) => &[FAILED],
            (Kind::Delivery, Action::Retry) => &[FAILED, DIVERGED],
            (Kind::Delivery, Action::RetryNotDone) => &[FAILED, OUTCOME_UNKNOWN],
            (Kind::Delivery, Action::Abandon) => &[FAILED, OUTCOME_UNKNOWN, DIVERGED],
            (_, Action::Dismiss) => &[FAILED],
            (_, Action::Cancel) => &[PENDING],
            (_, Action::ResolveDone | Action::ResolveNotDone) => &[OUTCOME_UNKNOWN],
        }
    }

    /// Whether it may act on `item` as it was read: in a state it acts
    /// on, and, for a schedule's run, its latest.
    pub fn fits(self, item: &Item) -> bool {
        self.from_states(item.kind).contains(&item.state.as_str()) && item.latest
    }

    /// Whether it asks the application's tick for a schedule's run.
    pub fn asks_for_a_run(self) -> bool {
        matches!(self, Action::Retry | Action::ResolveNotDone)
    }
}

/// How an action on an item went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// Done, and logged as the database role it names.
    Logged { role: String },
    /// The item was no longer in the state it was read in: another
    /// operator, or the app, changed it first.
    Changed,
}

/// Does `action` to delivery `item` at `now` as `operator`, logging it,
/// in the state it was read in.
pub async fn act_on_delivery(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    action: Action,
    operator: &str,
    now: i64,
) -> Result<Done, StoreError> {
    act_on_delivery_and_record(database, host, item, action, operator, now, None).await
}

/// [`act_on_delivery`], changing the record of its action's steps,
/// `record`, kept in the same store, in the same statement (chunk 7.5c);
/// a record kept in another store is changed first, on its own
/// ([`crate::unfinished::change_alone`]).
pub async fn act_on_delivery_and_record(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    action: Action,
    operator: &str,
    now: i64,
    record: Option<crate::unfinished::Change>,
) -> Result<Done, StoreError> {
    let (to, due, fresh) = match action {
        Action::Retry | Action::ResolveNotDone | Action::RetryNotDone => (PENDING, Some(now), true),
        Action::Dismiss => (DISMISSED, None, false),
        Action::Cancel => (CANCELLED, None, false),
        Action::ResolveDone => (SUCCEEDED, None, false),
        Action::Abandon => (ABANDONED, None, false),
    };
    let mut params = vec![
        SqlValue::Uuid(item.id),
        micros(now),
        SqlValue::Uuid(log_id(host, now)?),
        SqlValue::Text(operator.to_string()),
        SqlValue::Text(item.state.clone()),
        SqlValue::Text(to.to_string()),
        SqlValue::Text(action.word().to_string()),
        due.map_or(SqlValue::Null(SqlType::Timestamp), micros),
        SqlValue::Bool(fresh),
    ];
    if database.speaks_sqlite() {
        return act_apart(database, item, action, operator, params, record).await;
    }
    let sql = match record {
        None => ACT_DELIVERY,
        Some(crate::unfinished::Change::Retry { record, not_done }) => {
            params.push(SqlValue::Uuid(record));
            params.push(crate::unfinished::position(not_done));
            RETRY_WITH_RECORD
        }
        Some(crate::unfinished::Change::Abandon { record }) => {
            params.push(SqlValue::Uuid(record));
            ABANDON_WITH_RECORD
        }
    };
    let rows = database.query_once(sql, &params).await?;
    Ok(logged(&rows))
}

/// [`act_on_delivery_and_record`] on a store that runs no write inside a
/// `WITH` (D1; chunk Q20d), in one transaction: the delivery's event
/// read, the delivery moved from the state it was read in, its record
/// changed as [`RETRY_WITH_RECORD`] or [`ABANDON_WITH_RECORD`] changes
/// it, and the log row written.
async fn act_apart(
    database: &dyn Database,
    item: &Item,
    action: Action,
    operator: &str,
    params: Vec<SqlValue>,
    record: Option<crate::unfinished::Change>,
) -> Result<Done, StoreError> {
    let id = SqlValue::Uuid(item.id);
    let (now, log) = match (params.get(1), params.get(2)) {
        (Some(now), Some(log)) => (now.clone(), log.clone()),
        _ => {
            return Err(StoreError::Fault(
                "an operator's action with no time".into(),
            ));
        }
    };
    let was = SqlValue::Text(item.state.clone());
    let operator = SqlValue::Text(operator.to_string());
    let word = SqlValue::Text(action.word().to_string());
    let done = crate::apart::in_one(database, move |tx| {
        Box::pin(async move {
            use crate::apart::first;
            let Some(event) = first(tx, DELIVERY_EVENT, std::slice::from_ref(&id)).await? else {
                return Ok(None);
            };
            // ACT_DELIVERY's id, time, states, due time and budget.
            let moved_by: Vec<SqlValue> = [0, 1, 4, 5, 7, 8]
                .iter()
                .filter_map(|at| params.get(*at).cloned())
                .collect();
            let Some(moved) = first(tx, MOVE_DELIVERY, &moved_by).await? else {
                return Ok(None);
            };
            if let Some(change) = record {
                crate::unfinished::change_in(tx, change, &now).await?;
            }
            let row = LogRow {
                id: log,
                now,
                action: word,
                was,
                operator,
            };
            let text = |row: &[SqlValue]| {
                row.first()
                    .cloned()
                    .unwrap_or(SqlValue::Null(SqlType::Text))
            };
            first(
                tx,
                LOG_ITEM,
                &row.params("delivery", id, text(&moved), text(&event)),
            )
            .await
        })
    })
    .await?;
    Ok(logged(&done.into_iter().collect::<Vec<_>>()))
}

/// An operator's log row as [`LOG_ITEM`] takes it, but for its kind, its
/// item and what the change gives back.
pub(crate) struct LogRow {
    pub(crate) id: SqlValue,
    pub(crate) now: SqlValue,
    pub(crate) action: SqlValue,
    pub(crate) was: SqlValue,
    pub(crate) operator: SqlValue,
}

impl LogRow {
    /// [`LOG_ITEM`]'s parameters for item `item` of kind `kind`, with
    /// `target` and `event`.
    pub(crate) fn params(
        self,
        kind: &str,
        item: SqlValue,
        target: SqlValue,
        event: SqlValue,
    ) -> Vec<SqlValue> {
        vec![
            self.id,
            self.now,
            self.action,
            SqlValue::Text(kind.into()),
            item,
            target,
            event,
            self.was,
            self.operator,
        ]
    }
}

/// [`ACT_MESSAGE`], [`CANCEL_REQUEST`] and the like on D1 (chunk Q20d):
/// `change`, then, for the row it gives back, the log row of item `item`
/// of kind `kind`, its target and event taken from that row by `target`,
/// in one transaction.
pub(crate) async fn change_then_log(
    database: &dyn Database,
    change: &'static str,
    params: Vec<SqlValue>,
    kind: &'static str,
    item: SqlValue,
    log: LogRow,
    target: impl FnOnce(&[SqlValue]) -> (SqlValue, SqlValue) + 'static,
) -> Result<Done, StoreError> {
    let done = crate::apart::in_one(database, move |tx| {
        Box::pin(async move {
            let Some(changed) = crate::apart::first(tx, change, &params).await? else {
                return Ok(None);
            };
            let (target, event) = target(&changed);
            crate::apart::first(tx, LOG_ITEM, &log.params(kind, item, target, event)).await
        })
    })
    .await?;
    Ok(logged(&done.into_iter().collect::<Vec<_>>()))
}

/// Retries or dismisses parked message `item` at `now` as `operator`,
/// logging it, in the state it was read in (chunk 7.7c).
pub async fn act_on_message(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    action: Action,
    operator: &str,
    now: i64,
) -> Result<Done, StoreError> {
    let to = match action {
        Action::Retry => PENDING,
        _ => DISMISSED,
    };
    if database.speaks_sqlite() {
        let params = vec![
            SqlValue::Uuid(item.id),
            micros(now),
            SqlValue::Text(action.from_state().to_string()),
            SqlValue::Text(to.to_string()),
        ];
        let log = LogRow {
            id: SqlValue::Uuid(log_id(host, now)?),
            now: micros(now),
            action: SqlValue::Text(action.word().to_string()),
            was: SqlValue::Text(action.from_state().to_string()),
            operator: SqlValue::Text(operator.to_string()),
        };
        return change_then_log(
            database,
            MOVE_MESSAGE,
            params,
            "message",
            SqlValue::Uuid(item.id),
            log,
            |row| {
                let at = |n: usize| row.get(n).cloned().unwrap_or(SqlValue::Null(SqlType::Text));
                (at(0), at(1))
            },
        )
        .await;
    }
    let rows = database
        .query_once(
            ACT_MESSAGE,
            &[
                SqlValue::Uuid(item.id),
                micros(now),
                SqlValue::Uuid(log_id(host, now)?),
                SqlValue::Text(operator.to_string()),
                SqlValue::Text(action.from_state().to_string()),
                SqlValue::Text(to.to_string()),
                SqlValue::Text(action.word().to_string()),
            ],
        )
        .await?;
    Ok(logged(&rows))
}

/// Dismisses schedule run `item`, or resolves it as done, at `now` as
/// `operator`: its log row.
pub async fn settle_run(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    action: Action,
    operator: &str,
    now: i64,
) -> Result<Done, StoreError> {
    let rows = database
        .query_once(
            SETTLE_RUN,
            &[
                SqlValue::Uuid(item.id),
                micros(now),
                SqlValue::Uuid(log_id(host, now)?),
                SqlValue::Text(operator.to_string()),
                SqlValue::Text(action.word().to_string()),
                SqlValue::Text(action.from_state().to_string()),
            ],
        )
        .await?;
    Ok(logged(&rows))
}

/// Cancels the run asked for by hand, `item`, unless a tick has taken it,
/// at `now` as `operator`.
pub async fn cancel_request(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    operator: &str,
    now: i64,
) -> Result<Done, StoreError> {
    if database.speaks_sqlite() {
        let log = LogRow {
            id: SqlValue::Uuid(log_id(host, now)?),
            now: micros(now),
            action: SqlValue::Text("cancel".into()),
            was: SqlValue::Text(PENDING.into()),
            operator: SqlValue::Text(operator.to_string()),
        };
        return change_then_log(
            database,
            WITHDRAW_REQUEST,
            vec![SqlValue::Uuid(item.id)],
            "schedule_run",
            SqlValue::Uuid(item.id),
            log,
            |row| {
                (
                    row.first()
                        .cloned()
                        .unwrap_or(SqlValue::Null(SqlType::Text)),
                    SqlValue::Null(SqlType::Text),
                )
            },
        )
        .await;
    }
    let rows = database
        .query_once(
            CANCEL_REQUEST,
            &[
                SqlValue::Uuid(item.id),
                micros(now),
                SqlValue::Uuid(log_id(host, now)?),
                SqlValue::Text(operator.to_string()),
            ],
        )
        .await?;
    Ok(logged(&rows))
}

/// Logs `action` on schedule run `item` at `now` as `operator`, once the
/// tick has been asked for a run.
pub async fn log_run(
    database: &dyn Database,
    host: &dyn Host,
    item: &Item,
    action: Action,
    operator: &str,
    now: i64,
) -> Result<Done, StoreError> {
    let rows = database
        .query_once(
            LOG_RUN,
            &[
                SqlValue::Uuid(log_id(host, now)?),
                micros(now),
                SqlValue::Text(action.word().to_string()),
                SqlValue::Uuid(item.id),
                SqlValue::Text(item.target.clone()),
                SqlValue::Text(item.state.clone()),
                SqlValue::Text(operator.to_string()),
            ],
        )
        .await?;
    Ok(logged(&rows))
}

fn log_id(host: &dyn Host, now: i64) -> Result<[u8; 16], StoreError> {
    crate::ctx::random_id(host, now)
        .ok_or_else(|| StoreError::Fault("no random bytes for a log row's id".into()))
}

fn logged(rows: &[crate::Row]) -> Done {
    match rows.first().and_then(|row| row.first()) {
        Some(SqlValue::Text(role)) => Done::Logged { role: role.clone() },
        _ => Done::Changed,
    }
}

fn read_item(row: &[SqlValue]) -> Option<Item> {
    let text = |at: usize| match row.get(at) {
        Some(SqlValue::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let millis = |at: usize| match row.get(at) {
        Some(SqlValue::Timestamp(micros)) => Some(micros.div_euclid(1000)),
        _ => None,
    };
    let id = match row.first() {
        Some(SqlValue::Uuid(id)) => *id,
        _ => return None,
    };
    let kind = match text(1)?.as_str() {
        "delivery" => Kind::Delivery,
        "request" => Kind::Request,
        "message" => Kind::Message,
        "batch_run" => Kind::Batch,
        _ => Kind::ScheduleRun,
    };
    let acted = match (millis(10), text(11), text(12), text(13)) {
        (Some(at), Some(action), Some(operator), Some(role)) => Some(Acted {
            at,
            action,
            operator,
            role,
        }),
        _ => None,
    };
    Some(Item {
        id,
        kind,
        target: text(2)?,
        event: text(3),
        state: shown_state(&text(4)?),
        attempts: match row.get(5) {
            Some(SqlValue::Int4(n)) => Some(*n),
            _ => None,
        },
        last_tried: millis(6),
        next_attempt: millis(7),
        code: text(8),
        failure_kind: text(9),
        acted,
        at: millis(14),
        latest: true,
        held_for: if kind == Kind::Delivery {
            text(15)
        } else {
            None
        },
        held_since: if kind == Kind::Delivery {
            millis(16)
        } else {
            None
        },
        batch: match (kind, row.get(15), row.get(16), row.get(17)) {
            (Kind::Batch, Some(SqlValue::Int8(done)), total, Some(SqlValue::Int8(problems))) => {
                Some(BatchCounts {
                    items_done: *done,
                    total: if text(4).as_deref() == Some(crate::batches::operator::FINISHED) {
                        Some(*done)
                    } else {
                        match total {
                            Some(SqlValue::Int8(total)) => Some(*total),
                            _ => None,
                        }
                    },
                    problems: *problems,
                })
            }
            _ => None,
        },
    })
}

/// An id as 32 lower-case hex digits.
pub fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

/// The id an operator is shown: its last 8 hex digits, which are random
/// in a version 7 UUID, where the first are its time.
pub fn short(id: &[u8; 16]) -> String {
    let full = hex(id);
    full.get(24..).unwrap_or_default().to_string()
}
