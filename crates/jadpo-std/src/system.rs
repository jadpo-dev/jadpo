//! The system tables (area 5, "System tables"; chunk 6.8): the tables the
//! runtime keeps its own records in, prefixed `jadpo_`, defined once,
//! here. The checker puts each in the stores that need it, so migrations
//! create them and drift in them fails `jadpo check`; the runtime's
//! statements read and write them, and a live test prepares every one of
//! those statements against the schema these give.
//!
//! Each table is a constant, and [`ALL`] lists them: a name no table has
//! is no table ([`by_name`]), never another one.

use crate::SqlType;

/// A system table: its columns in order, its primary key, and its unique
/// rules, foreign keys and indexes, each named from its table and columns
/// as an entity's are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemTable {
    /// Its name in the store: `jadpo_outbox`.
    pub table: &'static str,
    pub columns: &'static [SystemColumn],
    pub primary_key: &'static [&'static str],
    pub unique: &'static [SystemUnique],
    pub foreign_keys: &'static [SystemForeignKey],
    pub indexes: &'static [SystemIndex],
}

/// A column: its name, its type and whether it may be `NULL`. The type is
/// a store's own, never an engine's text: PostgreSQL's column is
/// [`SqlType::postgres_column`], so a table added here adds no SQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColumn {
    pub name: &'static str,
    pub sql_type: SqlType,
    pub nullable: bool,
    /// The value a row written without it holds, as SQL: what a column
    /// added to a table that may hold rows starts them with, and what a
    /// server still on the build before writes.
    pub default: Option<&'static str>,
}

/// A unique rule over `columns`, with what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemUnique {
    pub columns: &'static [&'static str],
    pub rule: &'static str,
}

/// A foreign key from `columns` to `table`'s primary key: deleting the
/// row it names deletes this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemForeignKey {
    pub columns: &'static [&'static str],
    /// The table it names, with its prefix: `jadpo_outbox`.
    pub table: &'static str,
}

/// An index of `columns`, ascending, with what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemIndex {
    pub columns: &'static [&'static str],
    pub reason: &'static str,
}

impl SystemTable {
    /// Its name without the `jadpo_` prefix, as a schema says what a
    /// system table holds: `outbox`, `batch_runs`.
    pub fn name(&self) -> &'static str {
        self.table.strip_prefix("jadpo_").unwrap_or(self.table)
    }

    /// Its column `name`.
    pub fn column(&self, name: &str) -> Option<&'static SystemColumn> {
        self.columns.iter().find(|column| column.name == name)
    }
}

const fn column(name: &'static str, sql_type: SqlType, nullable: bool) -> SystemColumn {
    SystemColumn {
        name,
        sql_type,
        nullable,
        default: None,
    }
}

/// A column never `NULL`, `default` in a row written without it.
const fn column_or(name: &'static str, sql_type: SqlType, default: &'static str) -> SystemColumn {
    SystemColumn {
        name,
        sql_type,
        nullable: false,
        default: Some(default),
    }
}

/// The event outbox (area 12, "Emitting an event"): each event an action
/// emitted, written with its writes.
pub const OUTBOX: SystemTable = SystemTable {
    table: "jadpo_outbox",
    columns: &[
        column("id", SqlType::Uuid, false),
        // The event type's identity key, which survives a rename.
        column("event", SqlType::Text, false),
        column("payload", SqlType::Json, false),
        column("emitted_at", SqlType::Timestamp, false),
        // W3C trace context of the action that emitted it.
        column("traceparent", SqlType::Text, true),
        // The encoding its payload was written in (area 19, "Changing a
        // standard type's encoding"; chunk 5.9), which a delivery reads
        // it by (chunk 6.8). The runtime always writes it; a migration
        // adds it to a table that may hold rows already, so it may be
        // `NULL`, a payload written before, read as encoding 1.
        column("encoding", SqlType::Int2, true),
        // How many events led to it from the request that set the chain
        // off, which stops a loop at 16 (area 12, "Limits"; chunk 6.1b).
        // Added to a table that may hold rows, so it may be `NULL`, read
        // as 0.
        column("depth", SqlType::Int4, true),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["emitted_at"],
        reason: "system outbox",
    }],
};

/// The delivery of each event to each subscriber (area 12, "Delivery: at
/// least once, safe to repeat").
pub const DELIVERIES: SystemTable = SystemTable {
    table: "jadpo_deliveries",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("outbox_id", SqlType::Uuid, false),
        column("subscriber", SqlType::Text, false),
        column("status", SqlType::Text, false),
        column("attempts", SqlType::Int4, false),
        column("next_attempt_at", SqlType::Timestamp, true),
        column("last_failure", SqlType::Json, true),
        // `NULL` until it is first tried (chunk 6.1b).
        column("last_tried_at", SqlType::Timestamp, true),
        // When an operator last retried it, or resolved it as not done
        // (`jadpo deliveries`; chunk 6.12): its `within:` counts from
        // then rather than from its event. `NULL` for one never retried.
        column("retried_at", SqlType::Timestamp, true),
        // While it is `held` by its connection's circuit breaker (area
        // 12, question 18; chunk 7.2b): the connection, and since when.
        // `NULL` otherwise.
        column("held_for", SqlType::Text, true),
        column("held_since", SqlType::Timestamp, true),
        // How long it has been held before, in milliseconds, which its
        // `within:` doesn't count: held deliveries keep their budget.
        // `NULL` for one never held.
        column("held_ms", SqlType::Int8, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["outbox_id", "subscriber"],
        rule: "system deliveries",
    }],
    foreign_keys: &[SystemForeignKey {
        columns: &["outbox_id"],
        table: OUTBOX.table,
    }],
    indexes: &[SystemIndex {
        columns: &["status", "next_attempt_at"],
        reason: "system deliveries",
    }],
};

/// Each connection's circuit breaker (area 12, question 18; chunk 7.2b),
/// beside the deliveries it holds: `closed`, counting `failures`, the
/// deliveries in a row whose call through the connection found its
/// provider unavailable; `open` once that run is long enough, holding the
/// deliveries that call it, since `opened_at`, until `probe_at`, after
/// `pauses` pauses; `probing` while one delivery, `probe_id`, is tried,
/// its claim lasting until `probe_until`. `alerted_at` is when a tick
/// raised its alert, so of several instances one raises it, once per
/// outage (chunk 6.9's alerts, recorded on state).
pub const CIRCUIT_BREAKERS: SystemTable = SystemTable {
    table: "jadpo_circuit_breakers",
    columns: &[
        column("connection", SqlType::Text, false),
        column("state", SqlType::Text, false),
        column("failures", SqlType::Int4, false),
        column("opened_at", SqlType::Timestamp, true),
        column("pauses", SqlType::Int4, false),
        column("probe_at", SqlType::Timestamp, true),
        column("probe_id", SqlType::Uuid, true),
        column("probe_until", SqlType::Timestamp, true),
        column("alerted_at", SqlType::Timestamp, true),
    ],
    primary_key: &["connection"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// A subscriber's handled record (area 12, "Outbox placement";
/// chunk 6.1b): in the store its action writes, committed with its
/// writes, so a repeated delivery finds it and does nothing. Keyed by the
/// delivery's `id`, which the outbox's store holds: no reference across
/// stores.
pub const HANDLED_DELIVERIES: SystemTable = SystemTable {
    table: "jadpo_handled_deliveries",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("handled_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// The events received from outside, by where they came from and the
/// sender's own id (area 11, "Receiving from outside"; chunk 7.7): a
/// webhook's provider event id, under `webhook <connection>`, so a repeat
/// is dropped. Committed with the event's outbox row, in the store webhook
/// events are kept in, and deleted by the tick once a provider no longer
/// sends it again. A webhook that needs a reply keeps the reply its
/// action gave, so a repeat is answered with it (chunk 7.7b): none while
/// the action runs.
pub const RECEIVED_EVENTS: SystemTable = SystemTable {
    table: "jadpo_received_events",
    columns: &[
        column("source", SqlType::Text, false),
        column("event_id", SqlType::Text, false),
        column("received_at", SqlType::Timestamp, false),
        column("reply", SqlType::Text, true),
    ],
    primary_key: &["source", "event_id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["received_at"],
        reason: "system received events",
    }],
};

/// Each key a later run waits under (area 12, "Running an action later";
/// chunk SC1): the JSON text of the key `later.run` was given, and the
/// delivery that runs it, kept in the asking action's transaction in the
/// store its events are kept in, so a run asked for again with the key
/// cancels the one waiting, and `later.cancel` withdraws it.
pub const LATER: SystemTable = SystemTable {
    table: "jadpo_later",
    columns: &[
        column("key", SqlType::Text, false),
        column("delivery", SqlType::Uuid, false),
    ],
    primary_key: &["key"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// A channel's message too long for PostgreSQL's `NOTIFY` (area 7, "Where
/// it runs"; chunk WS2): kept in the sending action's transaction, the
/// notification naming its `id`, so every server reads it once it
/// commits, and deleted by the tick five minutes on. `frame` is the frame
/// the client is sent.
pub const CHANNEL_MESSAGES: SystemTable = SystemTable {
    table: "jadpo_channel_messages",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("frame", SqlType::Text, false),
        column("kept_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["kept_at"],
        reason: "system channel messages",
    }],
};

/// Queue messages parked for an operator (area 12, "Events from outside";
/// chunk 7.7c): one whose type the queue doesn't list, or that can't be
/// read as its event, kept whole so nothing is dropped, in the store its
/// queue's events are kept in, once per queue and body. `status` is
/// `failed` until an operator retries it (`pending`, for the app's tick)
/// or dismisses it (`dismissed`, deleted by the tick 30 days on).
pub const PARKED_MESSAGES: SystemTable = SystemTable {
    table: "jadpo_parked_messages",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("queue", SqlType::Text, false),
        column("digest", SqlType::Text, false),
        column("body", SqlType::Text, false),
        column("status", SqlType::Text, false),
        column("reason", SqlType::Text, false),
        column("event", SqlType::Text, true),
        column("message_id", SqlType::Text, true),
        column("problems", SqlType::Json, true),
        column("parked_at", SqlType::Timestamp, false),
        column("retried_at", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["queue", "digest"],
        rule: "system parked messages",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["status", "parked_at"],
        reason: "system parked messages",
    }],
};

/// The messages each MQTT connection kept without an id of their own
/// (area 11, "Repeats"; chunk WS5): by the packet identifier the broker
/// gave each on its session, with a digest of its topic and payload, in
/// the same transaction as its event, until a message without MQTT's mark
/// for a repeat takes that identifier again. A marked message matching
/// one recorded is acknowledged and dropped.
pub const MQTT_PACKETS: SystemTable = SystemTable {
    table: "jadpo_mqtt_packets",
    columns: &[
        column("connection", SqlType::Text, false),
        column("packet_id", SqlType::Int4, false),
        column("digest", SqlType::Text, false),
        column("kept_at", SqlType::Timestamp, false),
    ],
    primary_key: &["connection", "packet_id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// The topic filters each MQTT connection's session was last subscribed
/// to (area 11, "The session"; chunk WS5), so a session the broker kept
/// is subscribed only to filters a new build added, and unsubscribed from
/// those it removed: each filter on a line of its own, with its quality
/// of service and whether it asked for retained messages.
pub const MQTT_SESSIONS: SystemTable = SystemTable {
    table: "jadpo_mqtt_sessions",
    columns: &[
        column("connection", SqlType::Text, false),
        column("filters", SqlType::Text, false),
        column("subscribed_at", SqlType::Timestamp, false),
    ],
    primary_key: &["connection"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// What each poll last saw (area 11, "Polls"; chunk 7.6c), by its name,
/// `poll <connection>.<poll>`, in the store its events are kept in: when
/// it is next due, and the digest of the event its last answer made, so an
/// answer that changes nothing keeps nothing. A digest changes in the
/// transaction that keeps the event.
pub const POLLS: SystemTable = SystemTable {
    table: "jadpo_polls",
    columns: &[
        column("poll", SqlType::Text, false),
        column("next_at", SqlType::Timestamp, false),
        column("digest", SqlType::Text, true),
        column("last_change", SqlType::Timestamp, true),
        // The interval it was last claimed under, so only one claimed
        // under another counts as shortened (chunk 7.9c). Added to a
        // table that may hold rows, so it may be `NULL`: a row claimed
        // before.
        column("every_ms", SqlType::Int8, true),
    ],
    primary_key: &["poll"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Idempotency keys (area 7): one stored response per key and caller.
pub const IDEMPOTENCY_KEYS: SystemTable = SystemTable {
    table: "jadpo_idempotency_keys",
    columns: &[
        column("scope", SqlType::Text, false),
        column("key", SqlType::Text, false),
        column("request_digest", SqlType::Text, false),
        column("status", SqlType::Int2, true),
        column("response", SqlType::Json, true),
        column("stored_at", SqlType::Timestamp, false),
        column("kept_until", SqlType::Timestamp, false),
    ],
    primary_key: &["scope", "key"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["kept_until"],
        reason: "system idempotency keys",
    }],
};

/// Each schedule's state (area 12, "Schedules"; chunk 6.2): the interval
/// its due times were worked out with, when it is next due, whether an
/// operator paused it, the lease that lets one instance run it at a time,
/// the run and the instance holding it, the last tick that reached it, and when its
/// last successful run started, which the alerts read (chunk 6.2b). In
/// `schedules: { store: }`.
pub const SCHEDULES: SystemTable = SystemTable {
    table: "jadpo_schedules",
    columns: &[
        column("schedule", SqlType::Text, false),
        column("every_ms", SqlType::Int8, false),
        column("next_run_at", SqlType::Timestamp, false),
        column("paused", SqlType::Bool, false),
        column("lease_until", SqlType::Timestamp, true),
        column("run_id", SqlType::Uuid, true),
        column("last_tick_at", SqlType::Timestamp, true),
        column("last_succeeded_at", SqlType::Timestamp, true),
        // The run an operator asked for with `jadpo schedules run`
        // against a deployment (chunk 6.2d): the id its record will have,
        // until the application's own tick takes it.
        column("run_requested", SqlType::Uuid, true),
        // The alerts a tick raised that still hold, each with when it was
        // raised (chunk 6.9), so of several instances' ticks one raises
        // each.
        column("alerts", SqlType::Json, true),
        // The instance holding the lease, by the name its host gave it
        // (area 12, "Watching schedules"): while a run holds it, or after
        // its worker was lost. `NULL` where the host names none.
        column("lease_holder", SqlType::Text, true),
    ],
    primary_key: &["schedule"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Each run of a schedule, and each due tick it skipped and why (area 12,
/// "Watching schedules"; chunk 6.2): when it was due, started and ended,
/// how it ended with its failure's code and kind, never a value, how many
/// events it emitted, its trace, and how many items it processed. Kept 30
/// days.
pub const SCHEDULE_RUNS: SystemTable = SystemTable {
    table: "jadpo_schedule_runs",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("schedule", SqlType::Text, false),
        column("due_slot", SqlType::Timestamp, false),
        column("started_at", SqlType::Timestamp, false),
        column("ended_at", SqlType::Timestamp, true),
        column("outcome", SqlType::Text, false),
        column("reason", SqlType::Text, true),
        column("failure", SqlType::Json, true),
        column("events", SqlType::Int4, true),
        column("traceparent", SqlType::Text, true),
        // The items a run processed, for a run that counts them: the
        // records a purge deleted (area 5; chunk 6.2c).
        column("items", SqlType::Int4, true),
        // The partitions a time-series entity's retention dropped, whose
        // records `items` counts (area 15; chunk TS2).
        column("partitions", SqlType::Int4, true),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["schedule", "started_at"],
            reason: "system schedule runs",
        },
        SystemIndex {
            columns: &["started_at"],
            reason: "system schedule runs",
        },
    ],
};

/// Browser sessions and API tokens (area 8): each found by its token's
/// verifier, never the token itself, with a browser session's CSRF
/// token's; an API token has none.
pub const SESSIONS: SystemTable = SystemTable {
    table: "jadpo_sessions",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("principal_id", SqlType::Uuid, false),
        column("verifier", SqlType::Text, false),
        column("csrf_verifier", SqlType::Text, true),
        column("started_at", SqlType::Timestamp, false),
        column("ends_at", SqlType::Timestamp, false),
        // The `SignInMethod` it was started through, by name (area 8,
        // "How a session started"; chunk A10): `NULL` for one
        // `sessions.start` or `sessions.issue_token` started, and for
        // one kept before methods were recorded.
        column("sign_in_method", SqlType::Text, true),
        // `multi_factor` when that sign-in proved more than one factor (a
        // passkey, or a provider's `amr` naming a second one); `NULL` for
        // one factor.
        column("strength", SqlType::Text, true),
        // The scope-tokens an API token was issued narrowed to, separated
        // by spaces (area 8, "API tokens"; chunk 10.13b): `NULL` for one
        // that may do whatever its person may, and for a browser session.
        column("scopes", SqlType::Text, true),
        // The OAuth client an access token was issued to (area 8, "Acting
        // as an OAuth provider"): `NULL` for every other session or token.
        // Only a project with `oauth_provider:` has it
        // ([`SESSIONS_OAUTH`]), so no other needs a migration for it.
        column("client_id", SqlType::Uuid, true),
        // The MCP endpoint an access token was issued for, as its
        // resource's address (area 7, "Actions as tools for agents"):
        // `NULL` for every other session or token. Only a project with
        // `oauth_provider:` has it, as `client_id`.
        column("resource", SqlType::Text, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["verifier"],
        rule: "system sessions",
    }],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["principal_id"],
            reason: "system sessions",
        },
        SystemIndex {
            columns: &["ends_at"],
            reason: "system sessions",
        },
    ],
};

/// Service keys (area 8): each found by its verifier, never the key
/// itself, with the service it signs in and when it expires.
pub const SERVICE_KEYS: SystemTable = SystemTable {
    table: "jadpo_service_keys",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("principal_id", SqlType::Uuid, false),
        column("verifier", SqlType::Text, false),
        column("started_at", SqlType::Timestamp, false),
        column("ends_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["verifier"],
        rule: "system service keys",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["principal_id"],
        reason: "system service keys",
    }],
};

/// Passkeys (area 8, "Passkeys"): each found by its credential ID, kept
/// as the `WebAuthnCredential` it is, with its user and the user handle
/// its device keeps. Nothing in it signs anyone in.
pub const PASSKEYS: SystemTable = SystemTable {
    table: "jadpo_passkeys",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("principal_id", SqlType::Uuid, false),
        column("credential_id", SqlType::Bytes, false),
        column("user_handle", SqlType::Bytes, false),
        column("credential", SqlType::Json, false),
        column("registered_at", SqlType::Timestamp, false),
        // The encoding `credential` was written in (chunk 5.9); `NULL`
        // for a passkey kept before encodings were recorded.
        column("encoding", SqlType::Int2, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["credential_id"],
        rule: "system passkeys",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["principal_id"],
        reason: "system passkeys",
    }],
};

/// Passkey ceremonies under way (area 8, "Passkeys"): each found by its
/// challenge's verifier and used once, bound to the browser or session
/// that asked, with the state the ceremony checks the answer against.
pub const PASSKEY_CHALLENGES: SystemTable = SystemTable {
    table: "jadpo_passkey_challenges",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("challenge", SqlType::Text, false),
        column("purpose", SqlType::Text, false),
        column("binding", SqlType::Text, false),
        column("principal_id", SqlType::Uuid, true),
        column("user_handle", SqlType::Bytes, true),
        column("state", SqlType::Text, false),
        column("expires_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[
        SystemUnique {
            columns: &["challenge"],
            rule: "system passkey challenges",
        },
        SystemUnique {
            columns: &["purpose", "binding"],
            rule: "system passkey challenges",
        },
    ],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["expires_at"],
        reason: "system passkey challenges",
    }],
};

/// Magic-link sign-ins (area 8, "Magic links"; chunk 7.3b): one row per
/// address, found by the address's digest, never the address. It holds
/// the latest request's link and code, each only as a verifier and filled
/// as its email is sent, the address sealed under the link's token so a
/// confirmed link can name it, where to go after signing in, the browser
/// a `same_browser:` link is bound to, and the counts the send and
/// wrong-code limits read. Nothing in it signs anyone in.
pub const SIGN_IN_REQUESTS: SystemTable = SystemTable {
    table: "jadpo_sign_in_requests",
    columns: &[
        column("id", SqlType::Uuid, false),
        // The address's digest in lower case, so the limits count every
        // way of writing it as one; and as it was written, which the
        // address a code is confirmed with must match.
        column("address", SqlType::Text, false),
        column("exact", SqlType::Text, true),
        // The latest request, which its email's delivery names; `NULL`
        // once its link or code is used.
        column("request", SqlType::Uuid, true),
        column("token", SqlType::Text, true),
        column("code", SqlType::Text, true),
        column("sealed", SqlType::Bytes, true),
        column("return_to", SqlType::Text, true),
        column("binding", SqlType::Text, true),
        column("wrong_codes", SqlType::Int4, false),
        column("requested_at", SqlType::Timestamp, true),
        column("expires_at", SqlType::Timestamp, true),
        // The hour the sends are counted in, and how many.
        column("sends_since", SqlType::Timestamp, true),
        column("sends", SqlType::Int4, false),
        // The UTC day the wrong codes are counted in, and how many.
        column("failed_since", SqlType::Timestamp, true),
        column("failed", SqlType::Int4, false),
        // When nothing in the row counts any more.
        column("kept_until", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[
        SystemUnique {
            columns: &["address"],
            rule: "system sign-in requests",
        },
        SystemUnique {
            columns: &["request"],
            rule: "system sign-in requests",
        },
        SystemUnique {
            columns: &["token"],
            rule: "system sign-in requests",
        },
    ],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["kept_until"],
        reason: "system sign-in requests",
    }],
};

/// The address checks a data request starts with (area 15, "Self-service
/// by email"): one row per address, found by its digest, holding the
/// latest check's link only as a verifier, and the address sealed under
/// its token, so a confirmed link can name it. Nothing in it is an
/// address or a link.
pub const PRIVACY_ADDRESS_CHECKS: SystemTable = SystemTable {
    table: "jadpo_privacy_address_checks",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("address", SqlType::Text, false),
        // The latest check, which its email's delivery names; `NULL` once
        // its link is used.
        column("request", SqlType::Uuid, true),
        column("token", SqlType::Text, true),
        column("sealed", SqlType::Bytes, true),
        column("requested_at", SqlType::Timestamp, true),
        column("expires_at", SqlType::Timestamp, true),
        // The hour the sends are counted in, and how many.
        column("sends_since", SqlType::Timestamp, true),
        column("sends", SqlType::Int4, false),
        // When nothing in the row counts any more.
        column("kept_until", SqlType::Timestamp, false),
        // The language the person asked in, which their request takes.
        column("locale", SqlType::Text, true),
    ],
    primary_key: &["id"],
    unique: &[
        SystemUnique {
            columns: &["address"],
            rule: "system privacy address checks",
        },
        SystemUnique {
            columns: &["request"],
            rule: "system privacy checks by request",
        },
        SystemUnique {
            columns: &["token"],
            rule: "system privacy checks by token",
        },
    ],
    foreign_keys: &[],
    indexes: &[],
};

/// Every data request (area 15, "Deadlines and events"): what it is, who
/// made it and how they knew the person, and the person's `id` (never an
/// address, which is read when it is needed). `open` is set while a
/// request of its kind for that person is still to happen, so asking
/// twice gives the same request and cancelling one cancels the one there
/// is.
pub const PRIVACY_REQUESTS: SystemTable = SystemTable {
    table: "jadpo_privacy_requests",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("kind", SqlType::Text, false),
        column("source", SqlType::Text, false),
        column("person", SqlType::Uuid, false),
        column("created_by", SqlType::Text, true),
        column("identity_check", SqlType::Text, true),
        column("state", SqlType::Text, false),
        column("requested_at", SqlType::Timestamp, false),
        column("deadline", SqlType::Timestamp, false),
        column("erases_at", SqlType::Timestamp, true),
        column("cancelled_at", SqlType::Timestamp, true),
        column("cancel_key", SqlType::Text, true),
        column("open", SqlType::Text, true),
        // The language the emails about it are written in.
        column("locale", SqlType::Text, false),
        // Where an export's encrypted file is kept, when its link stops
        // working, and the link kept only as a verifier.
        column("export_file", SqlType::Text, true),
        column("export_expires_at", SqlType::Timestamp, true),
        column("export_key", SqlType::Text, true),
        // When its export was downloaded, or when it was erased and when
        // that was finished.
        column("downloaded_at", SqlType::Timestamp, true),
        column("erased_at", SqlType::Timestamp, true),
        column("completed_at", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[
        SystemUnique {
            columns: &["open"],
            rule: "system privacy requests, one open of a kind for a person",
        },
        SystemUnique {
            columns: &["cancel_key"],
            rule: "system privacy requests by cancel link",
        },
        SystemUnique {
            columns: &["export_key"],
            rule: "system privacy requests by download link",
        },
    ],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["deadline"],
        reason: "finding the requests nearing their deadline",
    }],
};

/// Sign-ins through a provider under way (area 8, "Providers"; chunk
/// A7b): each found by its `state`'s digest and taken once, bound to the
/// browser that started it by its cookie's digest, with where to go
/// next. The PKCE verifier and the nonce are worked out from the cookie,
/// so nothing in it signs anyone in or can be exchanged.
pub const PROVIDER_SIGN_INS: SystemTable = SystemTable {
    table: "jadpo_provider_sign_ins",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("provider", SqlType::Text, false),
        column("state", SqlType::Text, false),
        column("binding", SqlType::Text, false),
        column("return_to", SqlType::Text, false),
        column("expires_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["state"],
        rule: "system provider sign-ins",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["expires_at"],
        reason: "system provider sign-ins",
    }],
};

/// The columns of [`SESSIONS`] only a project with `oauth_provider:`
/// keeps: the client an access token was issued to, and the MCP endpoint
/// it was issued for.
pub const SESSIONS_OAUTH: [&str; 2] = ["client_id", "resource"];

/// The client applications that may ask people for access (area 8,
/// "Acting as an OAuth provider"), in the user store: each by its
/// `client_id`, its redirect URIs separated by spaces, for a
/// confidential client its secret's verifier, never the secret, and the
/// service record a confidential client acts as with the
/// `client_credentials` grant, when it was registered tied to one. A
/// client named by a metadata document is kept by that document's
/// address, with when what was read of it is to be read again.
pub const OAUTH_CLIENTS: SystemTable = SystemTable {
    table: "jadpo_oauth_clients",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("name", SqlType::Text, false),
        column("redirect_uris", SqlType::Text, false),
        column("secret_verifier", SqlType::Text, true),
        column("registered_at", SqlType::Timestamp, false),
        column("service_id", SqlType::Uuid, true),
        // The address of the metadata document a client is named by (area
        // 8, "Clients named by a metadata document"), its `client_id` as
        // the client sends it, and until when the document read is kept.
        column("metadata_address", SqlType::Text, true),
        column("fresh_until", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["metadata_address"],
        rule: "system OAuth clients by metadata document",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["registered_at"],
        reason: "system OAuth clients",
    }],
};

/// Authorization requests under way, for ten minutes each: the client's
/// request as checked, the verifier of the cookie binding it to its
/// browser, and once approved the verifier of its code, the person who
/// approved it and how their session started. Taken once by its code.
pub const OAUTH_REQUESTS: SystemTable = SystemTable {
    table: "jadpo_oauth_requests",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("client_id", SqlType::Uuid, false),
        column("redirect_uri", SqlType::Text, false),
        column("scopes", SqlType::Text, false),
        column("state", SqlType::Text, true),
        column("code_challenge", SqlType::Text, false),
        column("nonce", SqlType::Text, true),
        column("binding", SqlType::Text, false),
        column("code", SqlType::Text, true),
        column("user_id", SqlType::Uuid, true),
        column("sign_in_method", SqlType::Text, true),
        column("strength", SqlType::Text, true),
        column("auth_time", SqlType::Timestamp, true),
        column("expires_at", SqlType::Timestamp, false),
        // The MCP endpoint the client asked for a token for (RFC 8707's
        // `resource`), when it did.
        column("resource", SqlType::Text, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["code"],
        rule: "system OAuth requests",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["expires_at"],
        reason: "system OAuth requests",
    }],
};

/// Refresh tokens (area 8, "Acting as an OAuth provider"), each kept as
/// its verifier, never the token: the approval it continues (`grant_id`,
/// shared by every token rotated from one approval), its client and
/// person, the scope-tokens approved, how the person's session started,
/// and the access token issued with it. Using one marks it
/// `replaced_at` and keeps it until it ends, so a second use is seen as
/// a stolen token's and ends the whole grant (RFC 9700 §4.14.2).
pub const OAUTH_REFRESH_TOKENS: SystemTable = SystemTable {
    table: "jadpo_oauth_refresh_tokens",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("grant_id", SqlType::Uuid, false),
        column("client_id", SqlType::Uuid, false),
        column("principal_id", SqlType::Uuid, false),
        column("verifier", SqlType::Text, false),
        column("scopes", SqlType::Text, false),
        column("sign_in_method", SqlType::Text, true),
        column("strength", SqlType::Text, true),
        column("access_id", SqlType::Uuid, false),
        column("started_at", SqlType::Timestamp, false),
        column("ends_at", SqlType::Timestamp, false),
        column("replaced_at", SqlType::Timestamp, true),
        // The MCP endpoint its access tokens are for, when the approval
        // was for one.
        column("resource", SqlType::Text, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["verifier"],
        rule: "system OAuth refresh tokens",
    }],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["grant_id"],
            reason: "system OAuth refresh tokens",
        },
        SystemIndex {
            columns: &["client_id"],
            reason: "system OAuth refresh tokens",
        },
        SystemIndex {
            columns: &["principal_id"],
            reason: "system OAuth refresh tokens",
        },
        SystemIndex {
            columns: &["ends_at"],
            reason: "system OAuth refresh tokens",
        },
    ],
};

/// The access tokens the `client_credentials` grant gives (area 8,
/// "Client credentials"), each kept as its verifier, never the token: the
/// service it acts as, the client it was given to, and the scope-tokens
/// it was asked for. Kept beside the service's record, in the user store
/// with the clients, only where the app acts as an OAuth provider and
/// declares a service; deleting the service takes them with it.
pub const OAUTH_SERVICE_TOKENS: SystemTable = SystemTable {
    table: "jadpo_oauth_service_tokens",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("principal_id", SqlType::Uuid, false),
        column("client_id", SqlType::Uuid, false),
        column("verifier", SqlType::Text, false),
        column("scopes", SqlType::Text, false),
        column("started_at", SqlType::Timestamp, false),
        column("ends_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["verifier"],
        rule: "system OAuth service tokens",
    }],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["principal_id"],
            reason: "system OAuth service tokens",
        },
        SystemIndex {
            columns: &["client_id"],
            reason: "system OAuth service tokens",
        },
        SystemIndex {
            columns: &["ends_at"],
            reason: "system OAuth service tokens",
        },
    ],
};

/// The key ID tokens are signed with: a P-256 key held as data, made once
/// by the runtime and kept sealed with `field_encryption_key:`, by what it
/// is for (`id_token`) and the `kid` the key set publishes it under.
pub const OAUTH_KEYS: SystemTable = SystemTable {
    table: "jadpo_oauth_keys",
    columns: &[
        column("purpose", SqlType::Text, false),
        column("kid", SqlType::Text, false),
        column("sealed", SqlType::Bytes, false),
        column("made_at", SqlType::Timestamp, false),
    ],
    primary_key: &["purpose"],
    unique: &[SystemUnique {
        columns: &["kid"],
        rule: "system OAuth keys",
    }],
    foreign_keys: &[],
    indexes: &[],
};

/// OAuth grants (area 11, "Where grants are kept"; chunk K12): one for
/// each connection and owner, in the owner entity's store, its tokens
/// sealed with `grants: { encryption_key: }` and bound to the connection
/// and the owner, so a token moved to another row opens for no one. The
/// scopes are those the provider granted, space-separated.
pub const GRANTS: SystemTable = SystemTable {
    table: "jadpo_grants",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("connection", SqlType::Text, false),
        column("owner", SqlType::Uuid, false),
        column("scopes", SqlType::Text, false),
        column("access_token", SqlType::Bytes, false),
        column("refresh_token", SqlType::Bytes, true),
        column("expires_at", SqlType::Timestamp, true),
        column("connected_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["connection", "owner"],
        rule: "one grant for each connection and owner",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["owner"],
        reason: "finding an erased owner's grants",
    }],
};

/// Connections under way (area 11, "Connecting"; chunk K12): each found by
/// its `state`'s digest and taken once, for the owner and the connection
/// it was started for, bound to the caller who started it: their browser
/// session or API token, their key (`user <id>`), and, for a start made
/// in a browser, the digest of the binding cookie it set. Its PKCE
/// verifier is sealed as a grant's tokens are. Ten minutes each.
pub const GRANT_STARTS: SystemTable = SystemTable {
    table: "jadpo_grant_starts",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("connection", SqlType::Text, false),
        column("owner", SqlType::Uuid, false),
        column("state", SqlType::Text, false),
        column("verifier", SqlType::Bytes, false),
        column("session", SqlType::Uuid, true),
        column("expires_at", SqlType::Timestamp, false),
        // The binding cookie's digest, for a start made in a browser; and
        // the key of the caller who started it.
        column("binding", SqlType::Text, true),
        column("caller", SqlType::Text, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["state"],
        rule: "system grant starts",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["expires_at"],
        reason: "system grant starts",
    }],
};

/// Connections waiting to be completed (area 11, "Connecting"): a start
/// made with an API token or any credential but the browser session's,
/// whose consent the callback took. Each is found by its completion
/// code's digest and taken once, for the caller and credential that
/// started it, with the provider's code and the PKCE verifier sealed as a
/// grant's tokens are, so nothing here can be exchanged without the
/// grants' key. Five minutes each.
pub const GRANT_COMPLETIONS: SystemTable = SystemTable {
    table: "jadpo_grant_completions",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("connection", SqlType::Text, false),
        column("owner", SqlType::Uuid, false),
        column("completion", SqlType::Text, false),
        column("verifier", SqlType::Bytes, false),
        column("code", SqlType::Bytes, false),
        column("session", SqlType::Uuid, true),
        column("caller", SqlType::Text, false),
        column("expires_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["completion"],
        rule: "system grant completions",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["expires_at"],
        reason: "system grant completions",
    }],
};

/// Grants deleted and waiting to be revoked at their provider (area 11,
/// "Disconnecting"; area 15, "What erasure reaches"; chunk K12): written
/// with the deletion, by a disconnection or an erasure, its tokens still
/// sealed as they were, and deleted once the provider confirms, retried
/// until then.
pub const GRANT_REVOCATIONS: SystemTable = SystemTable {
    table: "jadpo_grant_revocations",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("connection", SqlType::Text, false),
        column("owner", SqlType::Uuid, false),
        column("access_token", SqlType::Bytes, false),
        column("refresh_token", SqlType::Bytes, true),
        column("since", SqlType::Timestamp, false),
        column("attempts", SqlType::Int4, false),
        column("next_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["next_at"],
        reason: "finding the revocations due",
    }],
};

/// Who a first sign-in linked (area 8, "A person the app has not seen";
/// chunk A7): each way in and the subject it names, a provider's or an
/// external token's, to the user `on_first_sign_in:`'s action gave, so
/// the next sign-in finds them without it. The way in is
/// `SignInMethod`'s name, the subject as the token sent it. Nothing in it
/// signs anyone in on its own: the user's record is read beside it.
pub const SIGN_IN_LINKS: SystemTable = SystemTable {
    table: "jadpo_sign_in_links",
    columns: &[
        column("method", SqlType::Text, false),
        column("subject", SqlType::Text, false),
        column("user_id", SqlType::Uuid, false),
        column("linked_at", SqlType::Timestamp, false),
    ],
    primary_key: &["method", "subject"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["user_id"],
        reason: "system sign-in links",
    }],
};

/// Batch runs (area 12, "How a run goes"; chunk 6.4): which `batches.each`
/// call each is and the shape it saved under, its `key:` and saved values
/// as their types' JSON, how far it got (the cursor of the next page, or
/// that it read them all) and its counts, its state, the lease its runner
/// holds it by, and the depth in a chain of events it started at.
pub const BATCH_RUNS: SystemTable = SystemTable {
    table: "jadpo_batch_runs",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("batch", SqlType::Text, false),
        column("shape", SqlType::Text, false),
        column("key", SqlType::Text, true),
        column("captured", SqlType::Json, false),
        column("state", SqlType::Text, false),
        column("position", SqlType::Text, true),
        column("read_all", SqlType::Bool, false),
        column("items_done", SqlType::Int8, false),
        column("problems", SqlType::Int8, false),
        column("failure", SqlType::Text, true),
        column("lease_until", SqlType::Timestamp, true),
        column("started_at", SqlType::Timestamp, false),
        column("stepped_at", SqlType::Timestamp, false),
        column("finished_at", SqlType::Timestamp, true),
        // How deep in a chain of events the action that started it was,
        // which its items run at (chunk 6.6a); `NULL` in a run kept
        // before, which counts from the start.
        column("depth", SqlType::Int4, true),
        // The tenant the run is limited to, all zeros for none, which its
        // `key:` is unique within (chunk 6.6c); `NULL` in a run kept
        // before, which no later start finds.
        column("tenant", SqlType::Uuid, true),
        // The encoding its saved values and its `key:` were written in
        // (area 19, "Changing a standard type's encoding"; chunk 6.8);
        // `NULL` in a run kept before, whose values are encoding 1's.
        column("encoding", SqlType::Int2, true),
        // How many items the run is expected to hold, which
        // `batches.status` gives (chunk 6.4b3): its query's count, taken
        // as its first page is read, or worked out from its file's size
        // and how far into it the run is; `NULL` until then, and in a run
        // kept before.
        column("estimated_total", SqlType::Int8, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["batch", "tenant", "key"],
        rule: "system batch runs",
    }],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["state", "lease_until"],
        reason: "system batch runs",
    }],
};

/// Each item of a run that had a problem: its row, column and rule, never
/// its value (area 12, "Problems never stop a run").
pub const BATCH_PROBLEMS: SystemTable = SystemTable {
    table: "jadpo_batch_problems",
    columns: &[
        column("run_id", SqlType::Uuid, false),
        column("row", SqlType::Int8, false),
        column("column", SqlType::Text, false),
        column("rule", SqlType::Text, false),
    ],
    primary_key: &["run_id", "row"],
    unique: &[],
    foreign_keys: &[SystemForeignKey {
        columns: &["run_id"],
        table: BATCH_RUNS.table,
    }],
    indexes: &[],
};

/// The runs `batches.cancel` asked to stop: a row of its own, so asking
/// never waits for the batch in hand, which stops the run once it
/// commits.
pub const BATCH_CANCELS: SystemTable = SystemTable {
    table: "jadpo_batch_cancels",
    columns: &[
        column("run_id", SqlType::Uuid, false),
        column("requested_at", SqlType::Timestamp, false),
    ],
    primary_key: &["run_id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// What an operator did to a delivery or a schedule's run with `jadpo
/// deliveries` (area 12, "What an operator sees"; area 14, "Operator commands";
/// chunk 6.12), in the store the item is in, written by the statement
/// that acts on it: when, what (`retry`, `dismiss`, `cancel`,
/// `resolve_done`, `resolve_not_done`), the item and its state then,
/// and who did it: the name the operator's machine gives, and the
/// database role PostgreSQL authenticated, which the statement reads
/// itself. The tick deletes a row 30 days after it was written, once its
/// delivery or run is gone (chunk 6.13).
pub const OPERATOR_ACTIONS: SystemTable = SystemTable {
    table: "jadpo_operator_actions",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("acted_at", SqlType::Timestamp, false),
        column("action", SqlType::Text, false),
        // `delivery` or `schedule_run`.
        column("kind", SqlType::Text, false),
        column("item", SqlType::Uuid, false),
        // The subscriber's or the schedule's identity key, and a
        // delivery's event type's.
        column("target", SqlType::Text, false),
        column("event", SqlType::Text, true),
        column("was", SqlType::Text, false),
        column("operator", SqlType::Text, false),
        column("role", SqlType::Text, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["item"],
        reason: "system operator actions",
    }],
};

/// The record of an action with several changing calls (area 12,
/// "Several changing calls in one action"; chunk 7.5b): one row for each
/// run that has sent a step, keyed by the action's key, in the store the
/// action writes, beside its outbox. Its id is a digest of its scope and
/// key; it is deleted in the action's commit, its steps with it.
pub const STEP_RECORDS: SystemTable = SystemTable {
    table: "jadpo_step_records",
    columns: &[
        column("id", SqlType::Uuid, false),
        // Whose key it is (`delivery`, a route's caller's scope) and the
        // action's key (a delivery's id, a client's `Idempotency-Key`).
        column("scope", SqlType::Text, false),
        column("key", SqlType::Text, false),
        // The identity key of the action that is run.
        column("action", SqlType::Text, false),
        // The build it started under, and a digest of its action's step
        // shape (area 11, "Deploys").
        column("build", SqlType::Text, false),
        column("shape", SqlType::Text, false),
        // When its first run started: `clock.now` for every rerun.
        column("started_at", SqlType::Timestamp, false),
        // The generation of the runner that holds it, which every write
        // checks: a delivery's attempt, a route's claim.
        column("generation", SqlType::Int8, false),
        // `running`, or `diverged` with what differed (`problem`: the
        // step, its operation and the fields, never a value).
        column("state", SqlType::Text, false),
        column("problem", SqlType::Json, true),
        column("taken_at", SqlType::Timestamp, false),
        // When a tick raised the alert on unfinished records for it, once
        // it had been unfinished a day (chunk 7.5f).
        column("alerted_at", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["scope", "key"],
        rule: "system step records",
    }],
    foreign_keys: &[],
    indexes: &[],
};

/// Each step of a record (chunk 7.5b): written before it is sent, with
/// its operation, a keyed fingerprint of each top-level field of its
/// request and when it was first sent; its answer, encrypted, once it
/// comes. A step with no answer is in doubt.
pub const STEPS: SystemTable = SystemTable {
    table: "jadpo_steps",
    columns: &[
        column("record_id", SqlType::Uuid, false),
        column("position", SqlType::Int4, false),
        // `pay.payments.create`, `sheets.put`.
        column("operation", SqlType::Text, false),
        column("fingerprint", SqlType::Json, false),
        // How many times its key was replaced (a provider's
        // `new_key_on:`).
        column("key_generation", SqlType::Int4, false),
        column("dispatched_at", SqlType::Timestamp, false),
        // `answered` or `failed` once answered; `NULL` while in doubt.
        column("outcome", SqlType::Text, true),
        column("answer", SqlType::Bytes, true),
        column("answered_at", SqlType::Timestamp, true),
    ],
    primary_key: &["record_id", "position"],
    unique: &[],
    foreign_keys: &[SystemForeignKey {
        columns: &["record_id"],
        table: STEP_RECORDS.table,
    }],
    indexes: &[],
};

/// What the application's `ai` calls used (area 21, "Budgets"; chunk
/// 5.5v5), in the store `ai: { limits: }` keeps its counts in: one row
/// for each day (UTC) and window, each change one statement, so every
/// instance shares the counts and none is lost. A window is the
/// application's (`app`, no key), a caller's (`caller`, a digest of who
/// it is, never the caller), or a prompt's with its model (`prompt`,
/// `<prompt> <model>`), which `jadpo ai usage` reads. `reserved_*` is
/// what calls under way may still use, taken before each is sent and
/// given back when it is charged what it used. Never a prompt or an
/// answer.
pub const AI_USAGE: SystemTable = SystemTable {
    table: "jadpo_ai_usage",
    columns: &[
        column("day", SqlType::Date, false),
        column("scope", SqlType::Text, false),
        column("key", SqlType::Text, false),
        column("calls", SqlType::Int4, false),
        column("input_tokens", SqlType::Int8, false),
        column("output_tokens", SqlType::Int8, false),
        column("cached_tokens", SqlType::Int8, false),
        column("reserved_tokens", SqlType::Int8, false),
        // The estimated cost in millionths of `currency`'s major unit:
        // `NULL` currency while no call has had a price.
        column("cost_micros", SqlType::Int8, false),
        column("reserved_micros", SqlType::Int8, false),
        column("currency", SqlType::Text, true),
        column("touched_at", SqlType::Timestamp, false),
    ],
    primary_key: &["day", "scope", "key"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// What a page with a script was sent, for an hour, so a report of what went
/// wrong in a browser says what the page was drawn from (area 22, "When a
/// page goes wrong"; chunk PG16): one row per answer, by the page that is
/// open and the answer's own id. `body` holds what each of the app's routes
/// answered, hidden as a report hides it, and is `NULL` when an earlier row
/// of the page with the same `digest` holds the same.
pub const PAGE_ANSWERS: SystemTable = SystemTable {
    table: "jadpo_page_answers",
    columns: &[
        column("page", SqlType::Uuid, false),
        column("answer", SqlType::Uuid, false),
        column("sent_at", SqlType::Timestamp, false),
        column("digest", SqlType::Text, false),
        // How much of what one page may keep it takes.
        column("size", SqlType::Int8, false),
        column("body", SqlType::Text, true),
    ],
    primary_key: &["page", "answer"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["sent_at"],
        reason: "system page answers",
    }],
};

/// What an app with `analytics: true` answered lately (area 16, "Analytics";
/// chunks AN1 and AN2): one row per route, page, step or press, deleted when
/// its days are up. Every name in it is one the app declares; `visit` is a
/// code no address can be read back from, or empty, and `filled` names the
/// fields that were filled in, never what with. `bucket` places its visit
/// among 1024, so that a share of whole visits can be kept.
pub const ANALYTICS_EVENTS: SystemTable = SystemTable {
    table: "jadpo_analytics_events",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("at", SqlType::Timestamp, false),
        column("bucket", SqlType::Int4, false),
        column("visit", SqlType::Text, false),
        // `route`, `page`, `step` or `press`.
        column("kind", SqlType::Text, false),
        column("name", SqlType::Text, false),
        column("step", SqlType::Text, false),
        column("status", SqlType::Int4, false),
        column("code", SqlType::Text, false),
        column("ms", SqlType::Int8, false),
        column("release", SqlType::Text, false),
        column("client", SqlType::Text, false),
        column("signed_in", SqlType::Bool, false),
        column("flags", SqlType::Text, false),
        column("filled", SqlType::Text, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["at"],
        reason: "system analytics events",
    }],
};

/// What those events add up to (chunk AN3): a row for each hour, day and
/// day's visits (`period`), and each thing they are told apart by. An empty
/// `code` on a day's visits is every visit that got there, whatever it was
/// answered.
pub const ANALYTICS_TOTALS: SystemTable = SystemTable {
    table: "jadpo_analytics_totals",
    columns: &[
        // `hour`, `day` or `visits`.
        column("period", SqlType::Text, false),
        column("start", SqlType::Timestamp, false),
        column("kind", SqlType::Text, false),
        column("name", SqlType::Text, false),
        column("step", SqlType::Text, false),
        column("status", SqlType::Int4, false),
        column("code", SqlType::Text, false),
        column("release", SqlType::Text, false),
        column("client", SqlType::Text, false),
        column("count", SqlType::Int8, false),
        // How long they took together, and how many took under each time.
        column("ms", SqlType::Int8, false),
        column("under_100", SqlType::Int8, false),
        column("under_300", SqlType::Int8, false),
        column("under_1000", SqlType::Int8, false),
        column("under_3000", SqlType::Int8, false),
    ],
    primary_key: &[
        "period", "start", "kind", "name", "step", "status", "code", "release", "client",
    ],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// What each day's analytics were made with (chunks AN2 and AN3): the key
/// its visits' codes are made from, deleted once the day is over, how many
/// in 1024 of its visits have their events kept, how many events were lost,
/// and when its events were last cleared.
pub const ANALYTICS_DAYS: SystemTable = SystemTable {
    table: "jadpo_analytics_days",
    columns: &[
        column("day", SqlType::Date, false),
        column("visit_key", SqlType::Text, true),
        column("share", SqlType::Int4, false),
        // How many of its events are kept, about.
        column("kept", SqlType::Int8, false),
        column("dropped", SqlType::Int8, false),
        column("cleared_at", SqlType::Timestamp, true),
    ],
    primary_key: &["day"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Each time a main number really changed (chunk AN5): said once, however
/// many instances saw it.
pub const ANALYTICS_CHANGES: SystemTable = SystemTable {
    table: "jadpo_analytics_changes",
    columns: &[
        // The number, `step Order finished`.
        column("number", SqlType::Text, false),
        column("at", SqlType::Timestamp, false),
        // What it was, what was expected and what is behind it, as JSON.
        column("detail", SqlType::Text, false),
    ],
    primary_key: &["number", "at"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["at"],
        reason: "system analytics changes",
    }],
};

/// The tables an app with `analytics: true` keeps, all in one store.
pub const ANALYTICS_TABLES: [&SystemTable; 4] = [
    &ANALYTICS_EVENTS,
    &ANALYTICS_TOTALS,
    &ANALYTICS_DAYS,
    &ANALYTICS_CHANGES,
];

/// The prompts and answers `ai: { keep_content: }` keeps (area 21,
/// "Prompts and answers in logs"; chunks K6 and K14), in the store it
/// names: one row per `ai.generate` call of a prompt it lists that a model
/// answered, and per `ai.stream` call of one once its stream has ended or
/// been given up on, with the prompt's name, the model, when and the
/// signed-in caller it was made for, if any. The messages sent and the answer are sealed with the
/// field key, each bound to its column and the row's `id`, as an
/// encrypted field is. Deleted with the caller's record, by erasure as
/// with their sessions, and by the tick once `keep:` has passed.
pub const AI_CONTENT: SystemTable = SystemTable {
    table: "jadpo_ai_content",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("made_at", SqlType::Timestamp, false),
        column("prompt", SqlType::Text, false),
        column("model", SqlType::Text, false),
        // The signed-in caller's record, `NULL` for a call made for no
        // one: an address's, a subscriber's or a schedule's.
        column("principal_id", SqlType::Uuid, true),
        column("messages", SqlType::Bytes, false),
        // `NULL` when the model answered with no text: a refusal or a
        // cut-off with none.
        column("answer", SqlType::Bytes, true),
        // Whether the answer's end never came: a stream the client left,
        // or that ran out of time or broke, before it ended, kept with
        // what had been received (chunk K14).
        column_or("partial", SqlType::Bool, "false"),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["principal_id"],
            reason: "system ai content",
        },
        SystemIndex {
            columns: &["made_at"],
            reason: "system ai content",
        },
    ],
};

/// An audited entity's history (area 16, "Audit trail"; chunk B11): one
/// row per change to one of its records, written in the transaction that
/// makes the change, in the store the entity lives in. Rows are only ever
/// added, then deleted when their entity's `audit: { retention: }` ends
/// or with their record when erasure deletes it.
pub const AUDIT: SystemTable = SystemTable {
    table: "jadpo_audit",
    columns: &[
        // The entity's born name, which survives a rename.
        column("entity", SqlType::Text, false),
        column("record_id", SqlType::Uuid, false),
        // The change's place among the record's: 1 for its first. A change
        // holds its record's row lock, so two never take the same place.
        column("seq", SqlType::Int8, false),
        // The operation's time, as `clock.now` reads it.
        column("at", SqlType::Timestamp, false),
        // `AuditChange`'s variant: `created`, `updated` or `deleted`.
        column("change", SqlType::Text, false),
        // `AuditBy`'s variant, with the signed-in user's or service's `id`.
        column("by", SqlType::Text, false),
        column("user_id", SqlType::Uuid, true),
        column("service_id", SqlType::Uuid, true),
        // The outermost action the change was made through.
        column("action", SqlType::Text, true),
        // The id of the request that made it, when a request did.
        column("request", SqlType::Text, true),
        // The W3C trace id it was made in, which a subscriber's delivery
        // keeps from the request that emitted its event.
        column("trace", SqlType::Text, true),
        // For a change a delete's cascade made (chunk B16), the born name
        // of the entity whose record's delete made it, and that record's
        // `id`.
        column("cause_entity", SqlType::Text, true),
        column("cause_id", SqlType::Uuid, true),
        // Each changed field's name, and its value before and after as
        // canonical text, server-only fields left out; a field with its
        // own retention with the `since:` its copy counts from.
        column("changes", SqlType::Json, false),
        // The encoding `changes` was written in (area 19, "Changing a
        // standard type's encoding").
        column("encoding", SqlType::Int2, false),
    ],
    primary_key: &["entity", "record_id", "seq"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["entity", "at"],
        reason: "system audit trail",
    }],
};

/// The erasure log (area 15, "What erasure doesn't rewrite"; chunk P4c): one
/// row per person erased, written after their erasure commits, in a store
/// that holds no person's records, so restoring a person's database can't
/// take it back. Every start reads it and erases again anyone logged who is
/// still there. It holds nothing personal.
pub const ERASURE_LOG: SystemTable = SystemTable {
    table: "jadpo_erasure_log",
    columns: &[
        // The person entity's born name, which survives a rename.
        column("entity", SqlType::Text, false),
        column("person_id", SqlType::Uuid, false),
        column("erased_at", SqlType::Timestamp, false),
    ],
    primary_key: &["entity", "person_id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// One hourly cleanup lease per store. Completion is kept separately from the
/// lease: a failed, capped or interrupted pass is eligible on the next tick.
pub const HOUSEKEEPING: SystemTable = SystemTable {
    table: "jadpo_housekeeping",
    columns: &[
        column("slot", SqlType::Int4, false),
        column("lease_id", SqlType::Uuid, true),
        column("lease_until", SqlType::Timestamp, true),
        column("last_cleaned_at", SqlType::Timestamp, true),
    ],
    primary_key: &["slot"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Which stored files a store's records hold (area 16, "Deleting and
/// erasing"; chunk B3), in the store whose entities' `File` fields name
/// the store of files: a row for each file, by its store of files and
/// key, counting the fields that hold it, a structured value's `File`s
/// inside it included. Triggers on each entity table with a column
/// holding files count them in the same transaction as the row
/// changes, cascades and purges included; a put adds its file at none
/// before its bytes are sent. `holders` is the count, `-1` once its
/// bytes are being deleted and `-2` once they are gone, which no field
/// may then hold; `since` is when it was last held by none, `NULL`
/// while held, or released by a commit that hasn't yet left the event
/// that deletes its bytes.
pub const FILES: SystemTable = SystemTable {
    table: "jadpo_files",
    columns: &[
        column("store", SqlType::Text, false),
        column("key", SqlType::Text, false),
        column("holders", SqlType::Int4, false),
        column("since", SqlType::Timestamp, true),
    ],
    primary_key: &["store", "key"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["holders", "since"],
        reason: "system files",
    }],
};

/// Each record searched in an engine that changed since its change was
/// last turned into an event (area 16, "An engine instead of PostgreSQL";
/// chunk C4), by its entity's born name and its `id`: a trigger on its
/// table notes it as the row changes, and the commit's end, or the tick's
/// sweep, takes it out and leaves `jadpo.SearchChanged` for it in the
/// outbox.
pub const SEARCH_PENDING: SystemTable = SystemTable {
    table: crate::search::PENDING,
    columns: &[
        column("entity", SqlType::Text, false),
        column("id", SqlType::Uuid, false),
    ],
    primary_key: &["entity", "id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Each feature flag's current state (area 16, "Changing a flag"; chunk
/// B9), in `flags: { store: }`: the value everyone gets, `NULL` for the
/// flag's `default:`; the named users' fixed values, a JSON object of
/// each user's `id` to a value; and the shares of users given a value by
/// a stable percentage, a JSON array of `[value, percent]` pairs taken in
/// order. A value is `true` or `false`, or an enum's variant by name. On
/// a flag decided by tenant (chunk B17), the named tenants' fixed values,
/// a JSON object of each tenant's `id` to a value, and the shares are of
/// tenants. A flag with no row gives everyone its `default:`.
pub const FLAGS: SystemTable = SystemTable {
    table: "jadpo_flags",
    columns: &[
        column("flag", SqlType::Text, false),
        column("value", SqlType::Text, true),
        column("users", SqlType::Json, true),
        column("shares", SqlType::Json, true),
        column("set_at", SqlType::Timestamp, false),
        column("tenants", SqlType::Json, true),
    ],
    primary_key: &["flag"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Each change `jadpo flags set` and `reset` made to a flag (area 16,
/// "Flag rules: changing, listing, removing"; chunk B10), in `flags: { store:
/// }`, written by the statement that makes the change: when, the flag,
/// `set` or `reset`, its state before and after as JSON (`value`, `users`
/// and `shares`, as `jadpo_flags` holds them, `null` for no row), and who
/// made it: the name the operator's machine gives, and the database role
/// PostgreSQL authenticated, which the statement reads itself. Kept for
/// good, as the flag's history.
pub const FLAG_CHANGES: SystemTable = SystemTable {
    table: "jadpo_flag_changes",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("made_at", SqlType::Timestamp, false),
        column("flag", SqlType::Text, false),
        column("action", SqlType::Text, false),
        column("was", SqlType::Json, true),
        column("now", SqlType::Json, true),
        column("operator", SqlType::Text, false),
        column("role", SqlType::Text, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["flag"],
        reason: "system flag changes",
    }],
};

/// The addresses customers register for outgoing webhooks (area 16,
/// "Outgoing webhooks"; chunk C1b), beside the records that register them:
/// each address's `url`, the record it was registered on (`holder_id`),
/// and its Standard Webhooks secret, sealed with the application's
/// `field_encryption_key:` (bound to this column and the address's `id`),
/// since signing needs it back. Nothing here is ever listed with its
/// secret.
pub const WEBHOOK_ADDRESSES: SystemTable = SystemTable {
    table: "jadpo_webhook_addresses",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("holder_id", SqlType::Uuid, false),
        column("url", SqlType::Text, false),
        column("secret", SqlType::Bytes, false),
        column("registered_at", SqlType::Timestamp, false),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[SystemIndex {
        columns: &["holder_id"],
        reason: "system webhook addresses",
    }],
};

/// Each address an event's delivery to a customer's addresses has
/// reached (chunk C1b), beside the delivery: an attempt after a failure
/// sends the event only to the addresses not here, so an address that
/// took it isn't sent it again. Deleted with its delivery.
pub const WEBHOOK_SENDS: SystemTable = SystemTable {
    table: "jadpo_webhook_sends",
    columns: &[
        column("delivery", SqlType::Uuid, false),
        column("address_id", SqlType::Uuid, false),
        column("reached_at", SqlType::Timestamp, false),
    ],
    primary_key: &["delivery", "address_id"],
    unique: &[],
    foreign_keys: &[SystemForeignKey {
        columns: &["delivery"],
        table: DELIVERIES.table,
    }],
    indexes: &[],
};

/// The addresses that unsubscribed from the application's bulk mail (area
/// 16, "Bulk mail"; chunk L2e), in `email: { bulk: { store: } }`: each by
/// the digest of its lower-cased text, never the address, and when. A bulk
/// email to one of them is sent to nobody. Kept for good, through a
/// person's erasure, since the objection to bulk mail outlives the record.
pub const UNSUBSCRIBES: SystemTable = SystemTable {
    table: "jadpo_unsubscribes",
    columns: &[
        column("address", SqlType::Text, false),
        column("unsubscribed_at", SqlType::Timestamp, false),
    ],
    primary_key: &["address"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// A Matter connection's fabric (area 11, "How the Matter controller
/// works"; chunk MT1), in the events store: its id, as 16 hexadecimal
/// digits in capitals, and the node id the next device paired is given,
/// which only grows, so no two devices are ever given one.
pub const MATTER_FABRIC: SystemTable = SystemTable {
    table: "jadpo_matter_fabric",
    columns: &[
        column("fabric_id", SqlType::Text, false),
        column("next_node_id", SqlType::Int8, false),
        column("made_at", SqlType::Timestamp, false),
    ],
    primary_key: &["fabric_id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// Each device on a fabric (area 11, "What is kept"): its node id, its
/// `Matter.DeviceId`, never given to another, the
/// operational certificate Jadpo issued it, which is public, its record
/// once it is read, its state, `pairing`, `paired` or `removing`, and,
/// once it is paired, whether it answered when last heard from, and the
/// issuer and serial number of each certificate its attestation was checked
/// by, which are public. One that a later release's revocation lists name
/// is marked with when that was found, which nothing clears. No private key
/// is kept here.
pub const MATTER_DEVICES: SystemTable = SystemTable {
    table: "jadpo_matter_devices",
    columns: &[
        column("fabric_id", SqlType::Text, false),
        column("node_id", SqlType::Int8, false),
        column("device_id", SqlType::Uuid, false),
        column("state", SqlType::Text, false),
        column("certificate", SqlType::Bytes, true),
        column("record", SqlType::Json, true),
        column("reachable", SqlType::Bool, true),
        column("changed_at", SqlType::Timestamp, false),
        // Added to a table that may hold devices: `NULL` for one paired
        // before it was kept, and for a simulated one.
        column("attested_by", SqlType::Json, true),
        column("revoked_at", SqlType::Timestamp, true),
    ],
    primary_key: &["fabric_id", "node_id"],
    unique: &[SystemUnique {
        columns: &["device_id"],
        rule: "system matter devices",
    }],
    foreign_keys: &[],
    indexes: &[],
};

/// Each subscribed endpoint's last state, by cluster, with the device's
/// data version when it last changed (area 11, "What is kept"): what a
/// report is compared with. The state is an object of the attributes the
/// device has, by name, each value as Matter carries it.
pub const MATTER_STATE: SystemTable = SystemTable {
    table: "jadpo_matter_state",
    columns: &[
        column("fabric_id", SqlType::Text, false),
        column("node_id", SqlType::Int8, false),
        column("endpoint", SqlType::Int4, false),
        column("cluster", SqlType::Int8, false),
        column("state", SqlType::Json, false),
        column("data_version", SqlType::Int8, true),
        column("reported_at", SqlType::Timestamp, false),
    ],
    primary_key: &["fabric_id", "node_id", "endpoint", "cluster"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[],
};

/// The command log (area 11, "Every command is kept"): each command and
/// write sent to a device, written as `sending` before it goes out and
/// completed with how it ended; who sent it, from which action and
/// request; the device, endpoint, cluster and command; its fields as
/// canonical text. Reads aren't kept. Never a setup code or a secret: a
/// command's fields are a cluster's, and no cluster's field is one.
pub const MATTER_LOG: SystemTable = SystemTable {
    table: "jadpo_matter_log",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("fabric_id", SqlType::Text, false),
        column("device_id", SqlType::Uuid, false),
        column("node_id", SqlType::Int8, false),
        column("endpoint", SqlType::Int4, false),
        column("cluster", SqlType::Text, false),
        column("command", SqlType::Text, false),
        column("fields", SqlType::Text, true),
        column("principal", SqlType::Text, false),
        column("trace", SqlType::Text, true),
        column("action", SqlType::Text, true),
        column("request_id", SqlType::Text, true),
        column("outcome", SqlType::Text, false),
        column("sent_at", SqlType::Timestamp, false),
        column("answered_at", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[],
    foreign_keys: &[],
    indexes: &[
        SystemIndex {
            columns: &["fabric_id", "device_id", "sent_at"],
            reason: "system matter log",
        },
        SystemIndex {
            columns: &["sent_at"],
            reason: "system matter log retention",
        },
    ],
};

/// Each pairing under way (area 11, "Pairing a device"): its id, the node
/// id and device id it gives the device, the step it is at, who started
/// it, the label it gives the device and when its fail-safe passes. Never
/// its code.
pub const MATTER_PAIRINGS: SystemTable = SystemTable {
    table: "jadpo_matter_pairings",
    columns: &[
        column("id", SqlType::Uuid, false),
        column("fabric_id", SqlType::Text, false),
        column("node_id", SqlType::Int8, false),
        column("device_id", SqlType::Uuid, false),
        column("step", SqlType::Text, false),
        column("started_by", SqlType::Text, false),
        column("label", SqlType::Text, true),
        column("started_at", SqlType::Timestamp, false),
        column("fail_safe_until", SqlType::Timestamp, true),
    ],
    primary_key: &["id"],
    unique: &[SystemUnique {
        columns: &["fabric_id", "node_id"],
        rule: "system matter pairings",
    }],
    foreign_keys: &[],
    indexes: &[],
};

/// A Matter connection's tables, in the events store (chunk MT1), in the
/// order they are made: the fabric before the devices that name it.
pub const MATTER: [&SystemTable; 5] = [
    &MATTER_FABRIC,
    &MATTER_DEVICES,
    &MATTER_STATE,
    &MATTER_LOG,
    &MATTER_PAIRINGS,
];

/// What must commit with an action's own writes, in every store that
/// holds an entity, since any of them can be written: the outbox, its
/// deliveries, handled records and idempotency keys; the log of what
/// operators did to those deliveries (chunk 6.12); and the circuit
/// breakers that hold them (chunk 7.2b).
pub const IN_EVERY_STORE: [&SystemTable; 6] = [
    &OUTBOX,
    &DELIVERIES,
    &HANDLED_DELIVERIES,
    &IDEMPOTENCY_KEYS,
    &OPERATOR_ACTIONS,
    &CIRCUIT_BREAKERS,
];

/// Schedules' state and runs, in `schedules: { store: }` (chunk 6.2), and
/// the log of what operators did to those runs (chunk 6.12).
pub const SCHEDULE_TABLES: [&SystemTable; 3] = [&SCHEDULES, &SCHEDULE_RUNS, &OPERATOR_ACTIONS];

/// What a store some batch walks keeps (chunk 6.4).
pub const BATCH_TABLES: [&SystemTable; 3] = [&BATCH_RUNS, &BATCH_PROBLEMS, &BATCH_CANCELS];

/// What the store an action with several changing calls keeps its record
/// in holds (chunk 7.5b).
pub const STEP_TABLES: [&SystemTable; 2] = [&STEP_RECORDS, &STEPS];

/// Every system table.
pub const ALL: [&SystemTable; 60] = [
    &OUTBOX,
    &DELIVERIES,
    &CIRCUIT_BREAKERS,
    &HANDLED_DELIVERIES,
    &IDEMPOTENCY_KEYS,
    &OPERATOR_ACTIONS,
    &SCHEDULES,
    &SCHEDULE_RUNS,
    &SESSIONS,
    &SERVICE_KEYS,
    &PASSKEYS,
    &PASSKEY_CHALLENGES,
    &SIGN_IN_REQUESTS,
    &SIGN_IN_LINKS,
    &PROVIDER_SIGN_INS,
    &OAUTH_CLIENTS,
    &OAUTH_REQUESTS,
    &OAUTH_REFRESH_TOKENS,
    &OAUTH_SERVICE_TOKENS,
    &OAUTH_KEYS,
    &GRANTS,
    &GRANT_STARTS,
    &GRANT_COMPLETIONS,
    &GRANT_REVOCATIONS,
    &PRIVACY_ADDRESS_CHECKS,
    &PRIVACY_REQUESTS,
    &BATCH_RUNS,
    &BATCH_PROBLEMS,
    &BATCH_CANCELS,
    &STEP_RECORDS,
    &STEPS,
    &RECEIVED_EVENTS,
    &PARKED_MESSAGES,
    &POLLS,
    &MQTT_PACKETS,
    &MQTT_SESSIONS,
    &AI_USAGE,
    &AI_CONTENT,
    &PAGE_ANSWERS,
    &ANALYTICS_EVENTS,
    &ANALYTICS_TOTALS,
    &ANALYTICS_DAYS,
    &ANALYTICS_CHANGES,
    &AUDIT,
    &ERASURE_LOG,
    &FLAGS,
    &FLAG_CHANGES,
    &HOUSEKEEPING,
    &FILES,
    &SEARCH_PENDING,
    &WEBHOOK_ADDRESSES,
    &WEBHOOK_SENDS,
    &UNSUBSCRIBES,
    &CHANNEL_MESSAGES,
    &LATER,
    &MATTER_FABRIC,
    &MATTER_DEVICES,
    &MATTER_STATE,
    &MATTER_LOG,
    &MATTER_PAIRINGS,
];

/// The system table called `name`, without its prefix; `None` for a name
/// no system table has.
pub fn by_name(name: &str) -> Option<&'static SystemTable> {
    ALL.into_iter().find(|table| table.name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_listed_once_and_names_only_its_own_columns() {
        let mut names: Vec<&str> = ALL.iter().map(|table| table.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        for table in ALL {
            assert!(table.table.starts_with("jadpo_"), "{}", table.table);
            assert_eq!(by_name(table.name()), Some(table));
            let mut columns: Vec<&str> = table.columns.iter().map(|c| c.name).collect();
            columns.sort_unstable();
            columns.dedup();
            assert_eq!(columns.len(), table.columns.len(), "{}", table.table);
            let named = table
                .primary_key
                .iter()
                .chain(table.unique.iter().flat_map(|u| u.columns))
                .chain(table.foreign_keys.iter().flat_map(|f| f.columns))
                .chain(table.indexes.iter().flat_map(|i| i.columns));
            for column in named {
                assert!(table.column(column).is_some(), "{}.{column}", table.table);
            }
            for key in table.foreign_keys {
                assert!(
                    ALL.iter().any(|other| other.table == key.table),
                    "{}",
                    key.table
                );
            }
        }
        // A name no table has is none, never another table.
        assert_eq!(by_name("idempotency"), None);
        assert_eq!(by_name(""), None);
        let grouped = IN_EVERY_STORE
            .iter()
            .chain(&SCHEDULE_TABLES)
            .chain(&BATCH_TABLES)
            .chain(&STEP_TABLES);
        for table in grouped {
            assert!(ALL.contains(table), "{}", table.table);
        }
    }

    #[test]
    fn every_column_is_a_plain_type_its_postgresql_column_reads_back_as() {
        for table in ALL {
            for column in table.columns {
                let ty = column.sql_type;
                let text = ty.postgres_column();
                assert_eq!(
                    crate::SqlType::of_column(&text),
                    Some(ty),
                    "{}.{}",
                    table.table,
                    column.name
                );
                assert!(
                    !matches!(
                        ty,
                        crate::SqlType::Array(_)
                            | crate::SqlType::Range(_)
                            | crate::SqlType::Vector
                            | crate::SqlType::Geography
                            | crate::SqlType::Float8
                    ),
                    "{}.{}",
                    table.table,
                    column.name
                );
            }
        }
    }
}
