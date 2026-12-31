//! Every statement the runtime runs on its system tables (area 5,
//! "System tables"; chunk 6.8), by where it is declared: what a live test
//! prepares against the schema [`jadpo_std::system`] gives, so a
//! statement and the table it names can't drift apart unseen. A test
//! here finds every statement in the runtime's source that names a system
//! table, so one left out of the list fails it.
//!
//! What a plan builds on the system tables with an application's own
//! (a session read with its user's record) is the plan's, and its tests'.

/// Each statement, by `module::NAME`, with its SQL.
pub fn system_statements() -> Vec<(&'static str, String)> {
    let mut statements = crate::analytics::store::statements();
    statements.extend(vec![
        (
            "schedules::housekeeping::CLAIM",
            crate::schedules::housekeeping::CLAIM.to_string(),
        ),
        (
            "schedules::housekeeping::RELEASE",
            crate::schedules::housekeeping::RELEASE.to_string(),
        ),
        ("ai_budget::DEBIT", crate::ai_budget::DEBIT.to_string()),
        ("fabric::MAKE", crate::fabric::MAKE.to_string()),
        ("fabric::READ", crate::fabric::READ.to_string()),
        ("devices::NEXT_NODE", crate::devices::NEXT_NODE.to_string()),
        (
            "devices::SIMULATED_FABRIC",
            crate::devices::SIMULATED_FABRIC.to_string(),
        ),
        (
            "devices::SIMULATED_DEVICE",
            crate::devices::SIMULATED_DEVICE.to_string(),
        ),
        ("devices::LOGGED", crate::devices::LOGGED.to_string()),
        (
            "commands::LOG_SENDING",
            crate::commands::LOG_SENDING.to_string(),
        ),
        (
            "commands::LOG_OUTCOME",
            crate::commands::LOG_OUTCOME.to_string(),
        ),
        ("commands::OVERDUE", crate::commands::OVERDUE.to_string()),
        ("commands::DEVICE", crate::commands::DEVICE.to_string()),
        ("commands::SWEEP", crate::commands::SWEEP.to_string()),
        ("devices::START", crate::devices::START.to_string()),
        (
            "devices::KEEP_PAIRING",
            crate::devices::KEEP_PAIRING.to_string(),
        ),
        ("devices::STEP", crate::devices::STEP.to_string()),
        ("devices::PAIRING", crate::devices::PAIRING.to_string()),
        ("devices::PAIRED", crate::devices::PAIRED.to_string()),
        ("devices::ENDED", crate::devices::ENDED.to_string()),
        ("devices::DROP_NODE", crate::devices::DROP_NODE.to_string()),
        (
            "devices::HELD_ANYWAY",
            crate::devices::HELD_ANYWAY.to_string(),
        ),
        (
            "devices::STOPPED_PAIRINGS",
            crate::devices::STOPPED_PAIRINGS.to_string(),
        ),
        (
            "devices::UNFINISHED",
            crate::devices::UNFINISHED.to_string(),
        ),
        (
            "devices::INTERRUPTED_REMOVALS",
            crate::devices::INTERRUPTED_REMOVALS.to_string(),
        ),
        ("devices::DEVICE", crate::devices::DEVICE.to_string()),
        ("devices::DEVICES", crate::devices::DEVICES.to_string()),
        (
            "devices::EVERY_DEVICE",
            crate::devices::EVERY_DEVICE.to_string(),
        ),
        (
            "devices::MARK_REMOVING",
            crate::devices::MARK_REMOVING.to_string(),
        ),
        ("devices::JOINED", crate::devices::JOINED.to_string()),
        (
            "devices::MARK_REVOKED",
            crate::devices::MARK_REVOKED.to_string(),
        ),
        ("devices::UNMARK", crate::devices::UNMARK.to_string()),
        (
            "devices::DROP_STATE",
            crate::devices::DROP_STATE.to_string(),
        ),
        ("devices::COUNT", crate::devices::COUNT.to_string()),
        (
            "reports::WATCHED",
            crate::background::reports::WATCHED.to_string(),
        ),
        (
            "reports::LOCK",
            crate::background::reports::LOCK.to_string(),
        ),
        (
            "reports::STATE",
            crate::background::reports::STATE.to_string(),
        ),
        (
            "reports::KEEP_STATE",
            crate::background::reports::KEEP_STATE.to_string(),
        ),
        (
            "reports::WRITTEN",
            crate::background::reports::WRITTEN.to_string(),
        ),
        (
            "reports::REACHABLE",
            crate::background::reports::REACHABLE.to_string(),
        ),
        (
            "reports::RECORD",
            crate::background::reports::RECORD.to_string(),
        ),
        (
            "reports::LEFT",
            crate::background::reports::LEFT.to_string(),
        ),
        (
            "http::browser::KEEP",
            crate::http::browser::KEEP.to_string(),
        ),
        (
            "http::browser::READ",
            crate::http::browser::READ.to_string(),
        ),
        ("http::browser::OLD", crate::http::browser::OLD.to_string()),
        ("ai_keep::KEEP", crate::ai_keep::KEEP.to_string()),
        (
            "ai_keep::OLD_CONTENT",
            crate::ai_keep::OLD_CONTENT.to_string(),
        ),
        (
            "erasure::INSERT_LOG",
            crate::erasure::INSERT_LOG.to_string(),
        ),
        ("erasure::LOG_PAGE", crate::erasure::LOG_PAGE.to_string()),
        (
            "erasure::KEY_IN_OUTBOX",
            crate::erasure::KEY_IN_OUTBOX.to_string(),
        ),
        ("erasure::CLEAR_KEY", crate::erasure::CLEAR_KEY.to_string()),
        ("flags::READ", crate::flags::READ.to_string()),
        (
            "flags::READ_CHANGES",
            crate::flags::READ_CHANGES.to_string(),
        ),
        ("flags::READ_STORED", crate::flags::READ_STORED.to_string()),
        (
            "flags::INSERT_STATE",
            crate::flags::INSERT_STATE.to_string(),
        ),
        (
            "flags::UPDATE_STATE",
            crate::flags::UPDATE_STATE.to_string(),
        ),
        (
            "flags::DELETE_STATE",
            crate::flags::DELETE_STATE.to_string(),
        ),
        (
            "audit::HISTORY_ENTRIES",
            crate::audit::HISTORY_ENTRIES.to_string(),
        ),
        (
            "audit::INSERT_AUDIT",
            crate::audit::INSERT_AUDIT.to_string(),
        ),
        (
            "ai_budget::OLD_DAYS",
            crate::ai_budget::OLD_DAYS.to_string(),
        ),
        ("ai_budget::READ", crate::ai_budget::READ.to_string()),
        ("ai_budget::TAKE", crate::ai_budget::TAKE.to_string()),
        (
            "ai_budget::TAKE_APP",
            crate::ai_budget::TAKE_APP.to_string(),
        ),
        ("batches::ADVANCE", crate::batches::ADVANCE.to_string()),
        ("ctx::ITEM_STARTED", crate::ctx::ITEM_STARTED.to_string()),
        ("batches::CANCEL", crate::batches::CANCEL.to_string()),
        ("batches::CANCELLED", crate::batches::CANCELLED.to_string()),
        (
            "batches::CANCEL_COPY",
            crate::batches::CANCEL_COPY.to_string(),
        ),
        ("batches::CLAIM", crate::batches::CLAIM.to_string()),
        ("batches::END", crate::batches::END.to_string()),
        ("batches::ENDED", crate::batches::ENDED.to_string()),
        ("batches::LOCK", crate::batches::LOCK.to_string()),
        (
            "batches::calling::PEEK",
            crate::batches::calling::PEEK.to_string(),
        ),
        (
            "batches::file::PLACE",
            crate::batches::file::PLACE.to_string(),
        ),
        ("batches::PROBLEM", crate::batches::PROBLEM.to_string()),
        ("batches::PROBLEMS", crate::batches::PROBLEMS.to_string()),
        ("batches::RELEASE", crate::batches::RELEASE.to_string()),
        ("batches::START", crate::batches::START.to_string()),
        ("batches::STATUS", crate::batches::STATUS.to_string()),
        (
            "batches::UNKEPT_CANCELS",
            crate::batches::UNKEPT_CANCELS.to_string(),
        ),
        (
            "batches::UNFINISHED",
            crate::batches::UNFINISHED.to_string(),
        ),
        ("batches::WAITING", crate::batches::WAITING.to_string()),
        (
            "batches::operator::LIST",
            crate::batches::operator::LIST.to_string(),
        ),
        (
            "batches::operator::FIND",
            crate::batches::operator::FIND.to_string(),
        ),
        (
            "batches::operator::COUNTS",
            crate::batches::operator::COUNTS.to_string(),
        ),
        (
            "batches::operator::PROBLEMS_PAGE",
            crate::batches::operator::PROBLEMS_PAGE.to_string(),
        ),
        (
            "batches::operator::CANCEL_LOGGED",
            crate::batches::operator::CANCEL_LOGGED.to_string(),
        ),
        (
            "batches::operator::DISMISS_LOGGED",
            crate::batches::operator::DISMISS_LOGGED.to_string(),
        ),
        (
            "batches::operator::OLD_ACTIONS",
            crate::batches::operator::OLD_ACTIONS.to_string(),
        ),
        ("files::DUE", crate::files::DUE.to_string()),
        ("files::GONE", crate::files::GONE.to_string()),
        ("files::HOLDERS", crate::files::HOLDERS.to_string()),
        ("files::MARK", crate::files::MARK.to_string()),
        ("files::UNMARK", crate::files::UNMARK.to_string()),
        ("files::KEEP_PUT", crate::files::KEEP_PUT.to_string()),
        ("files::RELEASED", crate::files::RELEASED.to_string()),
        ("breaker::CLOSE", crate::breaker::CLOSE.to_string()),
        ("breaker::FAILED", crate::breaker::FAILED.to_string()),
        ("breaker::HOLD", crate::breaker::HOLD.to_string()),
        (
            "breaker::PROBE_UNUSED",
            crate::breaker::PROBE_UNUSED.to_string(),
        ),
        ("breaker::RAISE", crate::breaker::RAISE.to_string()),
        ("breaker::READ", crate::breaker::READ.to_string()),
        (
            "breaker::TAKE_PROBE",
            crate::breaker::TAKE_PROBE.to_string(),
        ),
        (
            "breaker::UNAVAILABLE",
            crate::breaker::UNAVAILABLE.to_string(),
        ),
        (
            "breaker::release_held_sql",
            crate::breaker::release_held_sql(),
        ),
        ("breaker::succeeded_sql", crate::breaker::succeeded_sql()),
        ("breaker::wake_sql", crate::breaker::wake_sql()),
        (
            "deliveries::ACT_DELIVERY",
            crate::deliveries::ACT_DELIVERY.to_string(),
        ),
        (
            "deliveries::ABANDON_WITH_RECORD",
            crate::deliveries::ABANDON_WITH_RECORD.to_string(),
        ),
        (
            "deliveries::CANCEL_REQUEST",
            crate::deliveries::CANCEL_REQUEST.to_string(),
        ),
        (
            "deliveries::CANCELLED_RUNS",
            crate::deliveries::CANCELLED_RUNS.to_string(),
        ),
        (
            "deliveries::DELIVERY_COUNTS",
            crate::deliveries::DELIVERY_COUNTS.to_string(),
        ),
        (
            "deliveries::FIND_REQUESTED",
            crate::deliveries::FIND_REQUESTED.to_string(),
        ),
        (
            "deliveries::LOG_RUN",
            crate::deliveries::LOG_RUN.to_string(),
        ),
        (
            "deliveries::REQUESTED_RUNS",
            crate::deliveries::REQUESTED_RUNS.to_string(),
        ),
        (
            "deliveries::RETRY_WITH_RECORD",
            crate::deliveries::RETRY_WITH_RECORD.to_string(),
        ),
        (
            "deliveries::SETTLE_RUN",
            crate::deliveries::SETTLE_RUN.to_string(),
        ),
        (
            "deliveries::deliveries_sql",
            crate::deliveries::deliveries_sql(),
        ),
        (
            "deliveries::dismissed_runs_sql",
            crate::deliveries::dismissed_runs_sql(),
        ),
        (
            "deliveries::find_delivery_sql",
            crate::deliveries::find_delivery_sql(),
        ),
        (
            "deliveries::find_run_sql",
            crate::deliveries::find_run_sql(),
        ),
        (
            "deliveries::find_request_sql",
            crate::deliveries::find_request_sql(),
        ),
        (
            "deliveries::request_counts_sql",
            crate::deliveries::request_counts_sql(),
        ),
        (
            "deliveries::requests_sql",
            crate::deliveries::requests_sql(),
        ),
        ("deliveries::runs_sql", crate::deliveries::runs_sql()),
        ("deliveries::batches_sql", crate::deliveries::batches_sql()),
        (
            "deliveries::find_batch_sql",
            crate::deliveries::find_batch_sql(),
        ),
        (
            "deliveries::batch_counts_sql",
            crate::deliveries::batch_counts_sql(),
        ),
        (
            "http::idempotency::CLAIM",
            crate::http::idempotency::CLAIM.to_string(),
        ),
        (
            "http::idempotency::CLAIM_ALONE",
            crate::http::idempotency::CLAIM_ALONE.to_string(),
        ),
        (
            "http::idempotency::KEPT",
            crate::http::idempotency::KEPT.to_string(),
        ),
        (
            "http::idempotency::RELEASE",
            crate::http::idempotency::RELEASE.to_string(),
        ),
        (
            "http::idempotency::SETTLED",
            crate::http::idempotency::SETTLED.to_string(),
        ),
        (
            "http::idempotency::STORE",
            crate::http::idempotency::STORE.to_string(),
        ),
        (
            "http::identity::END",
            crate::http::identity::END.to_string(),
        ),
        (
            "http::identity::BROWSER_SESSIONS",
            crate::http::identity::BROWSER_SESSIONS.to_string(),
        ),
        (
            "http::identity::REVOKE_BROWSER_SESSION",
            crate::http::identity::REVOKE_BROWSER_SESSION.to_string(),
        ),
        (
            "http::identity::ISSUE_KEY",
            crate::http::identity::ISSUE_KEY.to_string(),
        ),
        (
            "http::identity::KEYS",
            crate::http::identity::KEYS.to_string(),
        ),
        (
            "http::identity::REVOKE_KEY",
            crate::http::identity::REVOKE_KEY.to_string(),
        ),
        (
            "http::identity::REVOKE_TOKEN",
            crate::http::identity::REVOKE_TOKEN.to_string(),
        ),
        (
            "http::identity::START",
            crate::http::identity::START.to_string(),
        ),
        (
            "http::identity::ISSUE_SCOPED",
            crate::http::identity::ISSUE_SCOPED.to_string(),
        ),
        (
            "http::identity::TOKENS",
            crate::http::identity::TOKENS.to_string(),
        ),
        (
            "http::identity::TOKENS_NO_CLIENT",
            crate::http::identity::TOKENS_NO_CLIENT.to_string(),
        ),
        (
            "http::identity::REVOKE_TOKEN_NO_CLIENT",
            crate::http::identity::REVOKE_TOKEN_NO_CLIENT.to_string(),
        ),
        (
            "http::oauth_provider::CLIENT",
            crate::http::oauth_provider::CLIENT.to_string(),
        ),
        (
            "http::oauth_provider::REGISTERED",
            crate::http::oauth_provider::REGISTERED.to_string(),
        ),
        (
            "http::oauth_provider::CLIENT_AT",
            crate::http::oauth_provider::CLIENT_AT.to_string(),
        ),
        (
            "http::oauth_provider::KEEP_DOCUMENT",
            crate::http::oauth_provider::KEEP_DOCUMENT.to_string(),
        ),
        (
            "http::oauth_provider::REGISTER",
            crate::http::oauth_provider::REGISTER.to_string(),
        ),
        (
            "http::oauth_provider::CLIENTS",
            crate::http::oauth_provider::CLIENTS.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE",
            crate::http::oauth_provider::REVOKE.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_TOKENS",
            crate::http::oauth_provider::REVOKE_TOKENS.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_REQUESTS",
            crate::http::oauth_provider::REVOKE_REQUESTS.to_string(),
        ),
        (
            "http::oauth_provider::SWEEP",
            crate::http::oauth_provider::SWEEP.to_string(),
        ),
        (
            "http::oauth_provider::PUT",
            crate::http::oauth_provider::PUT.to_string(),
        ),
        (
            "http::oauth_provider::PENDING",
            crate::http::oauth_provider::PENDING.to_string(),
        ),
        (
            "http::oauth_provider::APPROVE",
            crate::http::oauth_provider::APPROVE.to_string(),
        ),
        (
            "http::oauth_provider::DENY",
            crate::http::oauth_provider::DENY.to_string(),
        ),
        (
            "http::oauth_provider::TAKE",
            crate::http::oauth_provider::TAKE.to_string(),
        ),
        (
            "http::oauth_provider::CONSENTING",
            crate::http::oauth_provider::CONSENTING.to_string(),
        ),
        (
            "http::oauth_provider::ISSUE",
            crate::http::oauth_provider::ISSUE.to_string(),
        ),
        (
            "http::oauth_provider::KEY",
            crate::http::oauth_provider::KEY.to_string(),
        ),
        (
            "http::oauth_provider::PUT_KEY",
            crate::http::oauth_provider::PUT_KEY.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_REFRESH",
            crate::http::oauth_provider::REVOKE_REFRESH.to_string(),
        ),
        (
            "http::oauth_provider::PUT_REFRESH",
            crate::http::oauth_provider::PUT_REFRESH.to_string(),
        ),
        (
            "http::oauth_provider::USE_REFRESH",
            crate::http::oauth_provider::USE_REFRESH.to_string(),
        ),
        (
            "http::oauth_provider::REPLACED_REFRESH",
            crate::http::oauth_provider::REPLACED_REFRESH.to_string(),
        ),
        (
            "http::oauth_provider::REFRESH_OF",
            crate::http::oauth_provider::REFRESH_OF.to_string(),
        ),
        (
            "http::oauth_provider::END_GRANT_TOKENS",
            crate::http::oauth_provider::END_GRANT_TOKENS.to_string(),
        ),
        (
            "http::oauth_provider::END_GRANT",
            crate::http::oauth_provider::END_GRANT.to_string(),
        ),
        (
            "http::oauth_provider::SWEEP_REFRESH",
            crate::http::oauth_provider::SWEEP_REFRESH.to_string(),
        ),
        (
            "http::identity::MCP_TOKEN",
            crate::http::identity::MCP_TOKEN.to_string(),
        ),
        (
            "http::oauth_provider::ACCESS_OF",
            crate::http::oauth_provider::ACCESS_OF.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_ACCESS",
            crate::http::oauth_provider::REVOKE_ACCESS.to_string(),
        ),
        (
            "http::oauth_provider::REGISTER_SERVICE",
            crate::http::oauth_provider::REGISTER_SERVICE.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_SERVICE_TOKENS",
            crate::http::oauth_provider::REVOKE_SERVICE_TOKENS.to_string(),
        ),
        (
            "http::oauth_provider::PUT_SERVICE_TOKEN",
            crate::http::oauth_provider::PUT_SERVICE_TOKEN.to_string(),
        ),
        (
            "http::oauth_provider::SWEEP_SERVICE_TOKENS",
            crate::http::oauth_provider::SWEEP_SERVICE_TOKENS.to_string(),
        ),
        (
            "http::oauth_provider::SERVICE_ACCESS_OF",
            crate::http::oauth_provider::SERVICE_ACCESS_OF.to_string(),
        ),
        (
            "http::oauth_provider::REVOKE_SERVICE_ACCESS",
            crate::http::oauth_provider::REVOKE_SERVICE_ACCESS.to_string(),
        ),
        (
            "http::magic_links::ASKED",
            crate::http::magic_links::ASKED.to_string(),
        ),
        (
            "http::magic_links::BY_ADDRESS",
            crate::http::magic_links::BY_ADDRESS.to_string(),
        ),
        (
            "http::magic_links::BY_TOKEN",
            crate::http::magic_links::BY_TOKEN.to_string(),
        ),
        (
            "http::magic_links::ENSURE",
            crate::http::magic_links::ENSURE.to_string(),
        ),
        (
            "http::magic_links::LOCK",
            crate::http::magic_links::LOCK.to_string(),
        ),
        (
            "http::magic_links::MINT",
            crate::http::magic_links::MINT.to_string(),
        ),
        (
            "http::magic_links::SWEEP",
            crate::http::magic_links::SWEEP.to_string(),
        ),
        (
            "http::magic_links::USED",
            crate::http::magic_links::USED.to_string(),
        ),
        (
            "http::magic_links::WRONG",
            crate::http::magic_links::WRONG.to_string(),
        ),
        (
            "http::confirmation::OWN",
            crate::http::confirmation::OWN.to_string(),
        ),
        (
            "http::confirmation::USED",
            crate::http::confirmation::USED.to_string(),
        ),
        (
            "http::passkeys::ADD",
            crate::http::passkeys::ADD.to_string(),
        ),
        (
            "http::passkeys::LIST",
            crate::http::passkeys::LIST.to_string(),
        ),
        (
            "http::passkeys::PUT_CHALLENGE",
            crate::http::passkeys::PUT_CHALLENGE.to_string(),
        ),
        (
            "http::passkeys::REMOVE",
            crate::http::passkeys::REMOVE.to_string(),
        ),
        (
            "http::passkeys::RENAME",
            crate::http::passkeys::RENAME.to_string(),
        ),
        (
            "http::passkeys::SWEEP",
            crate::http::passkeys::SWEEP.to_string(),
        ),
        (
            "http::passkeys::TAKE",
            crate::http::passkeys::TAKE.to_string(),
        ),
        (
            "http::passkeys::USED",
            crate::http::passkeys::USED.to_string(),
        ),
        (
            "http::unsubscribe::KEEP",
            crate::http::unsubscribe::KEEP.to_string(),
        ),
        (
            "http::unsubscribe::FIND",
            crate::http::unsubscribe::FIND.to_string(),
        ),
        (
            "http::privacy::SWEEP",
            crate::http::privacy::SWEEP.to_string(),
        ),
        (
            "http::privacy::ENSURE",
            crate::http::privacy::ENSURE.to_string(),
        ),
        (
            "http::privacy::LOCK",
            crate::http::privacy::LOCK.to_string(),
        ),
        (
            "http::privacy::ASKED",
            crate::http::privacy::ASKED.to_string(),
        ),
        (
            "http::privacy::MINT",
            crate::http::privacy::MINT.to_string(),
        ),
        (
            "http::privacy::BY_TOKEN",
            crate::http::privacy::BY_TOKEN.to_string(),
        ),
        (
            "http::privacy::USED",
            crate::http::privacy::USED.to_string(),
        ),
        (
            "http::privacy::CREATE",
            crate::http::privacy::CREATE.to_string(),
        ),
        (
            "http::privacy::EXISTING",
            crate::http::privacy::EXISTING.to_string(),
        ),
        (
            "http::privacy::CANCEL",
            crate::http::privacy::CANCEL.to_string(),
        ),
        (
            "http::privacy::EXPORT_BY_KEY",
            crate::http::privacy::EXPORT_BY_KEY.to_string(),
        ),
        (
            "http::privacy::EXPORT_USED",
            crate::http::privacy::EXPORT_USED.to_string(),
        ),
        (
            "http::privacy_steps::LIST_BY_DEADLINE",
            crate::http::privacy_steps::LIST_BY_DEADLINE.to_string(),
        ),
        (
            "http::privacy_steps::LIST_NEWEST",
            crate::http::privacy_steps::LIST_NEWEST.to_string(),
        ),
        (
            "http::privacy_steps::COUNTS",
            crate::http::privacy_steps::COUNTS.to_string(),
        ),
        (
            "http::privacy_steps::READ_REQUEST",
            crate::http::privacy_steps::READ_REQUEST.to_string(),
        ),
        (
            "http::privacy_steps::LOCK_REQUEST",
            crate::http::privacy_steps::LOCK_REQUEST.to_string(),
        ),
        (
            "http::privacy_steps::EXPORT_READY",
            crate::http::privacy_steps::EXPORT_READY.to_string(),
        ),
        (
            "http::privacy_steps::EXPORT_ENDED",
            crate::http::privacy_steps::EXPORT_ENDED.to_string(),
        ),
        (
            "http::privacy_steps::EXPORTS_OF",
            crate::http::privacy_steps::EXPORTS_OF.to_string(),
        ),
        (
            "http::privacy_steps::ERASING_NOW",
            crate::http::privacy_steps::ERASING_NOW.to_string(),
        ),
        (
            "http::privacy_steps::OUTSTANDING",
            crate::http::privacy_steps::OUTSTANDING.to_string(),
        ),
        (
            "http::privacy_steps::STALLED_NOW",
            crate::http::privacy_steps::STALLED_NOW.to_string(),
        ),
        (
            "http::privacy_steps::COMPLETED_NOW",
            crate::http::privacy_steps::COMPLETED_NOW.to_string(),
        ),
        (
            "http::privacy_steps::STEP_DONE",
            crate::http::privacy_steps::STEP_DONE.to_string(),
        ),
        (
            "http::privacy_steps::PAYLOAD",
            crate::http::privacy_steps::PAYLOAD.to_string(),
        ),
        (
            "http::privacy_steps::LOCALE_OF",
            crate::http::privacy_steps::LOCALE_OF.to_string(),
        ),
        (
            "http::grants::SWEEP_STARTS",
            crate::http::grants::SWEEP_STARTS.to_string(),
        ),
        (
            "http::grants::PUT_START",
            crate::http::grants::PUT_START.to_string(),
        ),
        (
            "http::grants::TAKE_START",
            crate::http::grants::TAKE_START.to_string(),
        ),
        (
            "http::grants::SESSION_LIVE",
            crate::http::grants::SESSION_LIVE.to_string(),
        ),
        (
            "http::grants::SWEEP_COMPLETIONS",
            crate::http::grants::SWEEP_COMPLETIONS.to_string(),
        ),
        (
            "http::grants::PUT_COMPLETION",
            crate::http::grants::PUT_COMPLETION.to_string(),
        ),
        (
            "http::grants::TAKE_COMPLETION",
            crate::http::grants::TAKE_COMPLETION.to_string(),
        ),
        ("http::grants::KEEP", crate::http::grants::KEEP.to_string()),
        ("http::grants::END", crate::http::grants::END.to_string()),
        (
            "http::grants::STATUS",
            crate::http::grants::STATUS.to_string(),
        ),
        (
            "http::grants::END_REVOKING",
            crate::http::grants::END_REVOKING.to_string(),
        ),
        (
            "http::grants::CLAIM",
            crate::http::grants::CLAIM.to_string(),
        ),
        (
            "http::grants::CLAIM_ONE",
            crate::http::grants::CLAIM_ONE.to_string(),
        ),
        (
            "http::grants::REVOKED",
            crate::http::grants::REVOKED.to_string(),
        ),
        ("grant_calls::READ", crate::grant_calls::READ.to_string()),
        ("grant_calls::HOLD", crate::grant_calls::HOLD.to_string()),
        (
            "grant_calls::REFRESHED",
            crate::grant_calls::REFRESHED.to_string(),
        ),
        (
            "grant_calls::END_GIVING",
            crate::grant_calls::END_GIVING.to_string(),
        ),
        ("grant_calls::FAKE", crate::grant_calls::FAKE.to_string()),
        (
            "http::grants::RETRY",
            crate::http::grants::RETRY.to_string(),
        ),
        (
            "http::provider_sign_in::PUT",
            crate::http::provider_sign_in::PUT.to_string(),
        ),
        (
            "http::provider_sign_in::SWEEP",
            crate::http::provider_sign_in::SWEEP.to_string(),
        ),
        (
            "http::provider_sign_in::TAKE",
            crate::http::provider_sign_in::TAKE.to_string(),
        ),
        (
            "http::sign_in_links::LINK",
            crate::http::sign_in_links::LINK.to_string(),
        ),
        ("outbox::CLAIM", crate::outbox::CLAIM.to_string()),
        (
            "outbox::claim_breakers_sql",
            crate::outbox::claim_breakers_sql(),
        ),
        ("outbox::DUE", crate::outbox::DUE.to_string()),
        (
            "outbox::DUE_THROUGH",
            crate::outbox::DUE_THROUGH.to_string(),
        ),
        (
            "outbox::FIND_HANDLED",
            crate::outbox::FIND_HANDLED.to_string(),
        ),
        ("outbox::GIVE_UP", crate::outbox::GIVE_UP.to_string()),
        ("outbox::HANDED_ON", crate::outbox::HANDED_ON.to_string()),
        (
            "outbox::MARK_SENDING",
            crate::outbox::MARK_SENDING.to_string(),
        ),
        (
            "outbox::INSERT_DELIVERIES",
            crate::outbox::INSERT_DELIVERIES.to_string(),
        ),
        (
            "outbox::INSERT_HANDLED",
            crate::outbox::INSERT_HANDLED.to_string(),
        ),
        (
            "outbox::INSERT_OUTBOX",
            crate::outbox::INSERT_OUTBOX.to_string(),
        ),
        ("outbox::PARK", crate::outbox::PARK.to_string()),
        ("outbox::PARK_LOST", crate::outbox::PARK_LOST.to_string()),
        ("outbox::RELEASE", crate::outbox::RELEASE.to_string()),
        ("outbox::SETTLE", crate::outbox::SETTLE.to_string()),
        (
            "outgoing::RECORD_SENT",
            crate::outgoing::RECORD_SENT.to_string(),
        ),
        ("outgoing::REGISTER", crate::outgoing::REGISTER.to_string()),
        ("outgoing::SENT", crate::outgoing::SENT.to_string()),
        ("schedules::CLAIM", crate::schedules::CLAIM.to_string()),
        (
            "schedules::CLAIM_REQUESTED",
            crate::schedules::CLAIM_REQUESTED.to_string(),
        ),
        ("schedules::ENDED", crate::schedules::ENDED.to_string()),
        (
            "schedules::ENDED_SERVICE_KEYS",
            crate::schedules::ENDED_SERVICE_KEYS.to_string(),
        ),
        (
            "schedules::ENDED_SESSIONS",
            crate::schedules::ENDED_SESSIONS.to_string(),
        ),
        (
            "schedules::BY_HAND_DELIVERIES",
            crate::schedules::BY_HAND_DELIVERIES.to_string(),
        ),
        ("schedules::ENSURE", crate::schedules::ENSURE.to_string()),
        (
            "schedules::EXPIRED_KEYS",
            crate::schedules::EXPIRED_KEYS.to_string(),
        ),
        ("schedules::HANDLED", crate::schedules::HANDLED.to_string()),
        (
            "schedules::OLD_DELIVERY_ACTIONS",
            crate::schedules::OLD_DELIVERY_ACTIONS.to_string(),
        ),
        (
            "schedules::OLD_RUN_ACTIONS",
            crate::schedules::OLD_RUN_ACTIONS.to_string(),
        ),
        (
            "schedules::OLD_RUNS",
            crate::schedules::OLD_RUNS.to_string(),
        ),
        ("schedules::RECORD", crate::schedules::RECORD.to_string()),
        ("schedules::REGRID", crate::schedules::REGRID.to_string()),
        ("schedules::RELEASE", crate::schedules::RELEASE.to_string()),
        ("schedules::SETTLED", crate::schedules::SETTLED.to_string()),
        (
            "schedules::SETTLED_BY_HAND",
            crate::schedules::SETTLED_BY_HAND.to_string(),
        ),
        (
            "schedules::SETTLED_EVENTS",
            crate::schedules::SETTLED_EVENTS.to_string(),
        ),
        (
            "schedules::SETTLED_FOUND",
            crate::schedules::SETTLED_FOUND.to_string(),
        ),
        ("schedules::SKIP", crate::schedules::SKIP.to_string()),
        (
            "schedules::records::RETIME",
            crate::schedules::records::RETIME.to_string(),
        ),
        (
            "schedules::records::LOST",
            crate::schedules::records::LOST.to_string(),
        ),
        ("later::WITHDRAW", crate::later::WITHDRAW.to_string()),
        ("later::FORGET", crate::later::FORGET.to_string()),
        ("later::KEEP", crate::later::KEEP.to_string()),
        ("schedules::TICKED", crate::schedules::TICKED.to_string()),
        (
            "schedules::watch::CLAIM_NOW",
            crate::schedules::watch::CLAIM_NOW.to_string(),
        ),
        (
            "schedules::watch::METRICS",
            crate::schedules::watch::METRICS.to_string(),
        ),
        (
            "schedules::watch::RAISE",
            crate::schedules::watch::RAISE.to_string(),
        ),
        (
            "schedules::watch::REQUEST",
            crate::schedules::watch::REQUEST.to_string(),
        ),
        (
            "schedules::watch::SET_PAUSED",
            crate::schedules::watch::SET_PAUSED.to_string(),
        ),
        (
            "schedules::watch::STATES",
            crate::schedules::watch::STATES.to_string(),
        ),
        (
            "schedules::watch::STREAKS",
            crate::schedules::watch::STREAKS.to_string(),
        ),
        (
            "schedules::watch::WITHDRAW",
            crate::schedules::watch::WITHDRAW.to_string(),
        ),
        (
            "schedules::watch::latest_runs_sql",
            crate::schedules::watch::latest_runs_sql(),
        ),
        (
            "schedules::watch::run_sql",
            crate::schedules::watch::run_sql(),
        ),
        (
            "schedules::watch::history_sql",
            crate::schedules::watch::history_sql(),
        ),
        ("steps::ANSWER", crate::steps::ANSWER.to_string()),
        (
            "steps::ANSWER_TAKEN",
            crate::steps::ANSWER_TAKEN.to_string(),
        ),
        ("steps::CREATE", crate::steps::CREATE.to_string()),
        ("steps::DELETE", crate::steps::DELETE.to_string()),
        ("steps::DIVERGE", crate::steps::DIVERGE.to_string()),
        ("steps::NEW_KEY", crate::steps::NEW_KEY.to_string()),
        (
            "steps::NEW_KEY_TAKEN",
            crate::steps::NEW_KEY_TAKEN.to_string(),
        ),
        ("steps::OPEN", crate::steps::OPEN.to_string()),
        ("steps::SEND", crate::steps::SEND.to_string()),
        ("steps::SEND_TAKEN", crate::steps::SEND_TAKEN.to_string()),
        ("steps::STEPS", crate::steps::STEPS.to_string()),
        ("steps::TAKE", crate::steps::TAKE.to_string()),
        (
            "steps::TAKE_TO_SEND",
            crate::steps::TAKE_TO_SEND.to_string(),
        ),
        (
            "unfinished::ABANDON",
            crate::unfinished::ABANDON.to_string(),
        ),
        (
            "unfinished::ABANDON_REQUEST",
            crate::unfinished::ABANDON_REQUEST.to_string(),
        ),
        (
            "unfinished::ABANDONED",
            crate::unfinished::ABANDONED.to_string(),
        ),
        ("unfinished::MARK", crate::unfinished::MARK.to_string()),
        (
            "unfinished::MARKED_BEFORE",
            crate::unfinished::MARKED_BEFORE.to_string(),
        ),
        (
            "unfinished::OLD_ACTIONS",
            crate::unfinished::OLD_ACTIONS.to_string(),
        ),
        (
            "unfinished::OLD_ANSWERS",
            crate::unfinished::OLD_ANSWERS.to_string(),
        ),
        ("unfinished::METRIC", crate::unfinished::METRIC.to_string()),
        ("unfinished::RAISE", crate::unfinished::RAISE.to_string()),
        ("unfinished::RETRY", crate::unfinished::RETRY.to_string()),
        ("unfinished::STEPS", crate::unfinished::STEPS.to_string()),
        ("unfinished::by_id_sql", crate::unfinished::by_id_sql()),
        (
            "unfinished::of_delivery_sql",
            crate::unfinished::of_delivery_sql(),
        ),
        (
            "unfinished::unfinished_sql",
            crate::unfinished::unfinished_sql(),
        ),
        (
            "webhooks::OLD_RECEIVED",
            crate::webhooks::OLD_RECEIVED.to_string(),
        ),
        ("webhooks::RECEIVE", crate::webhooks::RECEIVE.to_string()),
        ("receiving::PARK", crate::receiving::PARK.to_string()),
        ("brokers::PACKET", crate::brokers::PACKET.to_string()),
        (
            "brokers::MARKED_REPEAT",
            crate::brokers::MARKED_REPEAT.to_string(),
        ),
        (
            "brokers::SUBSCRIBED",
            crate::brokers::SUBSCRIBED.to_string(),
        ),
        ("brokers::SUBSCRIBE", crate::brokers::SUBSCRIBE.to_string()),
        ("polls::CLAIM", crate::polls::CLAIM.to_string()),
        ("polls::AGAIN", crate::polls::AGAIN.to_string()),
        ("polls::CHANGED", crate::polls::CHANGED.to_string()),
        ("receiving::RETRIED", crate::receiving::RETRIED.to_string()),
        ("receiving::DONE", crate::receiving::DONE.to_string()),
        (
            "receiving::OLD_DISMISSED",
            crate::receiving::OLD_DISMISSED.to_string(),
        ),
        (
            "receiving::OLD_MESSAGE_ACTIONS",
            crate::receiving::OLD_MESSAGE_ACTIONS.to_string(),
        ),
        (
            "deliveries::ACT_MESSAGE",
            crate::deliveries::ACT_MESSAGE.to_string(),
        ),
        (
            "deliveries::MESSAGE_COUNTS",
            crate::deliveries::MESSAGE_COUNTS.to_string(),
        ),
        (
            "deliveries::messages_sql",
            crate::deliveries::messages_sql(),
        ),
        (
            "deliveries::find_message_sql",
            crate::deliveries::find_message_sql(),
        ),
        (
            "webhooks::replies::CLAIM",
            crate::webhooks::replies::CLAIM.to_string(),
        ),
        (
            "webhooks::replies::FIND",
            crate::webhooks::replies::FIND.to_string(),
        ),
        (
            "webhooks::replies::KEEP",
            crate::webhooks::replies::KEEP.to_string(),
        ),
        (
            "webhooks::replies::RELEASE",
            crate::webhooks::replies::RELEASE.to_string(),
        ),
        (
            "webhooks::replies::RETAKE",
            crate::webhooks::replies::RETAKE.to_string(),
        ),
        // Their forms on a store that runs no write inside a `WITH`
        // (D1; chunk Q20d).
        (
            "ai_budget::TAKE_SQLITE",
            crate::ai_budget::TAKE_SQLITE.to_string(),
        ),
        (
            "batches::ENDED_CANCELS",
            crate::batches::ENDED_CANCELS.to_string(),
        ),
        (
            "batches::ENDED_RUNS",
            crate::batches::ENDED_RUNS.to_string(),
        ),
        ("batches::STARTED", crate::batches::STARTED.to_string()),
        (
            "batches::START_ALONE",
            crate::batches::START_ALONE.to_string(),
        ),
        (
            "batches::operator::ASK_CANCEL",
            crate::batches::operator::ASK_CANCEL.to_string(),
        ),
        (
            "batches::operator::RUNNING_RUN",
            crate::batches::operator::RUNNING_RUN.to_string(),
        ),
        (
            "deliveries::DELIVERY_EVENT",
            crate::deliveries::DELIVERY_EVENT.to_string(),
        ),
        (
            "deliveries::LOG_ITEM",
            crate::deliveries::LOG_ITEM.to_string(),
        ),
        (
            "deliveries::MOVE_DELIVERY",
            crate::deliveries::MOVE_DELIVERY.to_string(),
        ),
        (
            "deliveries::MOVE_MESSAGE",
            crate::deliveries::MOVE_MESSAGE.to_string(),
        ),
        (
            "deliveries::WITHDRAW_REQUEST",
            crate::deliveries::WITHDRAW_REQUEST.to_string(),
        ),
        (
            "flags::DELETE_ALONE",
            crate::flags::DELETE_ALONE.to_string(),
        ),
        (
            "flags::INSERT_ALONE",
            crate::flags::INSERT_ALONE.to_string(),
        ),
        ("flags::LOG_CHANGE", crate::flags::LOG_CHANGE.to_string()),
        (
            "flags::UPDATE_ALONE",
            crate::flags::UPDATE_ALONE.to_string(),
        ),
        (
            "http::grants::ENDED_ALONE",
            crate::http::grants::ENDED_ALONE.to_string(),
        ),
        (
            "http::grants::KEEP_REVOKING",
            crate::http::grants::KEEP_REVOKING.to_string(),
        ),
        (
            "unfinished::ABANDON_TAKEN",
            crate::unfinished::ABANDON_TAKEN.to_string(),
        ),
        (
            "unfinished::RETRY_RECORD",
            crate::unfinished::RETRY_RECORD.to_string(),
        ),
        (
            "unfinished::RETRY_STEP",
            crate::unfinished::RETRY_STEP.to_string(),
        ),
        (
            "schedules::watch::METRICS_ROWS",
            crate::schedules::watch::METRICS_ROWS.to_string(),
        ),
    ]);
    statements
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The system tables `sql` names, without their prefix.
    fn tables(sql: &str) -> Vec<&str> {
        sql.split("\"jadpo_")
            .skip(1)
            .filter_map(|rest| rest.split_once('"').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn every_statement_names_only_system_tables_and_their_columns() {
        for (name, sql) in system_statements() {
            let named = tables(&sql);
            assert!(!named.is_empty(), "{name} names no system table");
            for table in named {
                assert!(
                    jadpo_std::system::by_name(table).is_some(),
                    "{name} names `jadpo_{table}`, which no system table is"
                );
            }
        }
    }

    /// The folders lib.rs groups the runtime's modules in, each module
    /// re-exported at the crate root.
    const GROUPS: &[&str] = &[
        "access",
        "background",
        "data",
        "errors",
        "integrations",
        "llm",
        "observability",
        "program",
        "testing",
    ];

    /// Every `const` in the runtime's source whose statement names a
    /// system table is listed, by its module and name.
    #[test]
    fn every_statement_on_a_system_table_is_listed() {
        let listed: Vec<&str> = system_statements()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut folders = vec![src.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the source").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let module = path
                    .strip_prefix(&src)
                    .expect("under src")
                    .with_extension("")
                    .to_string_lossy()
                    .replace('/', "::")
                    .trim_end_matches("::mod")
                    .to_string();
                // A module in one of the folders lib.rs groups the runtime
                // by is named by the path it is re-exported at.
                let module = match module.split_once("::") {
                    Some((folder, rest)) if GROUPS.contains(&folder) => rest.to_string(),
                    _ => module,
                };
                let text = std::fs::read_to_string(&path).expect("a source file");
                let text = text.split("#[cfg(test)]").next().unwrap_or_default();
                for part in text.split("const ").skip(1) {
                    let Some((name, rest)) = part.split_once(": &str =") else {
                        continue;
                    };
                    let statement = rest.split("\";").next().unwrap_or_default();
                    // A savepoint's name isn't a table, and a statement
                    // written for SQLite, a D1 store's, isn't PostgreSQL's
                    // to prepare.
                    if tables(statement).is_empty()
                        || statement.contains("SAVEPOINT")
                        || name.trim().ends_with("_SQLITE")
                    {
                        continue;
                    }
                    found.push(format!("{module}::{}", name.trim()));
                }
            }
        }
        assert!(found.len() > 50, "{found:?}");
        for name in found {
            assert!(listed.contains(&name.as_str()), "{name} isn't listed");
        }
    }
}

/// What the runtime runs on a D1 store to deliver events, run schedules,
/// hold a circuit breaker, sweep its system tables and keep the record of
/// an action's changing calls has a SQLite form (area 5, "Actions on D1";
/// chunk Q20c).
#[cfg(test)]
mod on_d1 {
    use jadpo_std::sqlite::{Column, Constraint, Table, Tables};

    /// Every system table, as a D1 store's migration makes it.
    fn system_tables() -> Tables {
        let tables = jadpo_std::system::ALL
            .iter()
            .map(|system| {
                let named = |columns: &[&str], end: &str| {
                    format!("{}_{}_{end}", system.table, columns.join("_"))
                };
                let mut unique = vec![Constraint::unique(
                    &format!("{}_pkey", system.table),
                    system.primary_key,
                )];
                unique.extend(
                    system
                        .unique
                        .iter()
                        .map(|key| Constraint::unique(&named(key.columns, "key"), key.columns)),
                );
                Table {
                    name: system.table.to_string(),
                    columns: system
                        .columns
                        .iter()
                        .filter_map(|column| {
                            Some(Column {
                                name: column.name.to_string(),
                                ty: jadpo_std::sqlite::column_type(
                                    &column.sql_type.postgres_column(),
                                )?,
                                default: column.default.map(str::to_string),
                            })
                        })
                        .collect(),
                    versioned: false,
                    unique,
                    references: system
                        .foreign_keys
                        .iter()
                        .map(|key| Constraint {
                            name: named(key.columns, "fkey"),
                            columns: key.columns.iter().map(|c| c.to_string()).collect(),
                            table: Some(key.table.to_string()),
                            restricts: false,
                        })
                        .collect(),
                }
            })
            .collect();
        Tables { tables }.with_runtime()
    }

    /// Written for PostgreSQL alone, each with the statements a store on
    /// D1 runs in its place: a write inside a `WITH` taken apart, a
    /// function SQLite lacks worked out in Jadpo (chunks Q20c, Q20d).
    const POSTGRES_ONLY: &[(&str, &[&str])] = &[
        ("ai_budget::TAKE", &["ai_budget::TAKE_SQLITE"]),
        (
            "batches::ENDED",
            &["batches::ENDED_RUNS", "batches::ENDED_CANCELS"],
        ),
        (
            "batches::START",
            &["batches::STARTED", "batches::START_ALONE"],
        ),
        (
            "batches::operator::CANCEL_LOGGED",
            &[
                "batches::operator::RUNNING_RUN",
                "batches::operator::ASK_CANCEL",
                "deliveries::LOG_ITEM",
            ],
        ),
        (
            "breaker::succeeded_sql",
            &["breaker::CLOSE", "breaker::release_held_sql"],
        ),
        (
            "deliveries::ABANDON_WITH_RECORD",
            &[
                "deliveries::DELIVERY_EVENT",
                "deliveries::MOVE_DELIVERY",
                "unfinished::ABANDON",
                "deliveries::LOG_ITEM",
            ],
        ),
        (
            "deliveries::ACT_DELIVERY",
            &[
                "deliveries::DELIVERY_EVENT",
                "deliveries::MOVE_DELIVERY",
                "deliveries::LOG_ITEM",
            ],
        ),
        (
            "deliveries::ACT_MESSAGE",
            &["deliveries::MOVE_MESSAGE", "deliveries::LOG_ITEM"],
        ),
        (
            "deliveries::CANCEL_REQUEST",
            &["deliveries::WITHDRAW_REQUEST", "deliveries::LOG_ITEM"],
        ),
        (
            "deliveries::RETRY_WITH_RECORD",
            &[
                "deliveries::DELIVERY_EVENT",
                "deliveries::MOVE_DELIVERY",
                "unfinished::RETRY_RECORD",
                "unfinished::RETRY_STEP",
                "deliveries::LOG_ITEM",
            ],
        ),
        (
            "flags::DELETE_STATE",
            &["flags::DELETE_ALONE", "flags::LOG_CHANGE"],
        ),
        (
            "flags::INSERT_STATE",
            &["flags::INSERT_ALONE", "flags::LOG_CHANGE"],
        ),
        (
            "flags::UPDATE_STATE",
            &["flags::UPDATE_ALONE", "flags::LOG_CHANGE"],
        ),
        (
            "http::grants::END_REVOKING",
            &["http::grants::ENDED_ALONE", "http::grants::KEEP_REVOKING"],
        ),
        (
            "http::idempotency::CLAIM",
            &["http::idempotency::CLAIM_ALONE"],
        ),
        (
            "outbox::claim_breakers_sql",
            &["outbox::CLAIM", "breaker::READ"],
        ),
        (
            "schedules::SETTLED",
            &[
                "schedules::SETTLED_FOUND",
                "schedules::SETTLED_EVENTS",
                "schedules::HANDLED",
            ],
        ),
        (
            "schedules::SETTLED_BY_HAND",
            &["schedules::BY_HAND_DELIVERIES", "schedules::HANDLED"],
        ),
        (
            "schedules::watch::METRICS",
            &["schedules::watch::METRICS_ROWS"],
        ),
        ("steps::ANSWER", &["steps::TAKE", "steps::ANSWER_TAKEN"]),
        ("steps::NEW_KEY", &["steps::TAKE", "steps::NEW_KEY_TAKEN"]),
        ("steps::SEND", &["steps::TAKE_TO_SEND", "steps::SEND_TAKEN"]),
        (
            "unfinished::ABANDON_REQUEST",
            &["unfinished::ABANDON_TAKEN", "deliveries::LOG_ITEM"],
        ),
        (
            "unfinished::RAISE",
            &["unfinished::MARKED_BEFORE", "unfinished::MARK"],
        ),
        (
            "unfinished::RETRY",
            &["unfinished::RETRY_RECORD", "unfinished::RETRY_STEP"],
        ),
    ];

    /// Held for a batch, an action's, the sweep's or that of a change
    /// taken apart, so each needs a preview too.
    const IN_A_BATCH: &[&str] = &[
        "batches::ENDED_CANCELS",
        "batches::ENDED_RUNS",
        "batches::START_ALONE",
        "batches::operator::ASK_CANCEL",
        "deliveries::LOG_ITEM",
        "deliveries::MOVE_DELIVERY",
        "deliveries::MOVE_MESSAGE",
        "deliveries::WITHDRAW_REQUEST",
        "flags::DELETE_ALONE",
        "flags::INSERT_ALONE",
        "flags::LOG_CHANGE",
        "flags::UPDATE_ALONE",
        "http::grants::ENDED_ALONE",
        "http::grants::KEEP_REVOKING",
        "unfinished::ABANDON",
        "unfinished::ABANDON_TAKEN",
        "unfinished::RETRY_RECORD",
        "unfinished::RETRY_STEP",
        "outbox::INSERT_DELIVERIES",
        "outbox::INSERT_HANDLED",
        "outbox::INSERT_OUTBOX",
        "schedules::BY_HAND_DELIVERIES",
        "schedules::HANDLED",
        "schedules::SETTLED_EVENTS",
        "steps::DELETE",
    ];

    #[test]
    fn every_system_statement_has_a_sqlite_form() {
        let tables = system_tables();
        let all = super::system_statements();
        let listed = |name: &str| all.iter().any(|(listed, _)| *listed == name);
        let mut refused = Vec::new();
        for (name, instead) in POSTGRES_ONLY {
            assert!(listed(name), "{name} isn't listed");
            for name in *instead {
                assert!(listed(name), "{name} isn't listed");
            }
        }
        for name in IN_A_BATCH {
            assert!(listed(name), "{name} isn't listed");
        }
        for (name, sql) in &all {
            // D1 takes exactly as many parameters as the highest a statement
            // names, and PostgreSQL can't type one it never uses.
            let used = numbered(sql);
            if let Some(gap) = (1..=used.len()).find(|n| !used.contains(n)) {
                refused.push(format!("{name} never uses ${gap}"));
            }
            let postgres_only = POSTGRES_ONLY.iter().any(|(only, _)| only == name);
            match jadpo_std::sqlite::translate(sql, &tables) {
                Ok(statement) => {
                    if postgres_only {
                        refused.push(format!("{name} has a SQLite form: list it no longer"));
                    }
                    if IN_A_BATCH.contains(name)
                        && let Some(Err(why)) = &statement.preview
                    {
                        refused.push(format!("{name}'s preview: {why}"));
                    }
                }
                Err(_) if postgres_only => {}
                Err(why) => refused.push(format!("{name}: {why}")),
            }
        }
        assert!(refused.is_empty(), "{refused:#?}");
    }

    /// The parameters `$1`, `$2`, … a statement names.
    fn numbered(sql: &str) -> std::collections::BTreeSet<usize> {
        let bytes = sql.as_bytes();
        let mut found = std::collections::BTreeSet::new();
        for (at, byte) in bytes.iter().enumerate() {
            if *byte != b'$' {
                continue;
            }
            let digits: String = sql[at + 1..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(n) = digits.parse() {
                found.insert(n);
            }
        }
        found
    }
}
