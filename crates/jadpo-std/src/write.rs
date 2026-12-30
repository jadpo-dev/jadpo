//! What a write runs (area 6, "The operations every entity gets";
//! docs/compiler-runtime.md §2.5): one statement per `create`, `update` or
//! `delete`, where each parameter comes from, what the row it returns
//! becomes, the constraints whose refusal the write maps and what each
//! raises, and the failure when the record it names isn't there, decided
//! once by `jadpo-plan` and run by `jadpo-runtime` for both executors.
//!
//! The executor works out the write's inputs first (a loaded record or an
//! `id`, the values `set:` gives, a patch's input), in the order they are
//! written; each parameter names an input, a field inside one, whether a
//! patch supplied a field, a new identity or the clock. The text is fixed
//! when the project is compiled: a patch's field is written
//! `CASE WHEN <supplied> THEN <value> ELSE <column> END`, so the same write
//! always sends the same statement.

use crate::read::{Column, MissingPlan, Record, SqlType};

/// Which operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WriteOp {
    Create,
    Update,
    Delete,
}

impl WriteOp {
    /// As Jadpo writes it: `create`.
    pub fn word(self) -> &'static str {
        match self {
            WriteOp::Create => "create",
            WriteOp::Update => "update",
            WriteOp::Delete => "delete",
        }
    }
}

/// Where a write's parameter comes from when it runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WriteSource {
    /// The executor's input at this position.
    Input(u32),
    /// A field of the input at this position: a loaded record's `id`, or a
    /// patch's field, `NULL` when the patch left it out.
    Field { input: u32, field: String },
    /// Whether the patch at this position supplied `field`.
    Supplied { input: u32, field: String },
    /// Whether the patch at this position supplied any of `fields`.
    AnySupplied { input: u32, fields: Vec<String> },
    /// A new identity: a version 7 UUID (area 5).
    NewId,
    /// The operation's clock, for a generated field (area 5).
    Now,
    /// Who is calling, for the policy compiled into the statement (area
    /// 9).
    Caller(crate::policy::CallerPart),
    /// The column at `index` of those a compound standard type from `of`
    /// is stored in (`Money`'s amount, then its currency, area 19); `NULL`
    /// for no value.
    Part { of: Box<WriteSource>, index: u32 },
    /// The value from `of` written as its contract's JSON, by the codec
    /// `codec` names in the plan's JSON table, for a JSON-held standard
    /// value's `jsonb` column (chunk 5.5w2b); `NULL` for no value.
    Json { of: Box<WriteSource>, codec: u32 },
    /// A literal or an enum value the statement sets or compares with, as
    /// the storage codec binds it (area 19, chunk 5.5w3b).
    Stored(crate::SqlValue),
    /// The value from `of`, sealed with the application's field key for a
    /// sealed field's `bytea` (area 15, "Encrypted fields"; chunk P9),
    /// bound to `bound` and the record's `id`, from `id`: `NULL` for no
    /// value.
    Sealed {
        of: Box<WriteSource>,
        form: crate::read::SealedForm,
        bound: String,
        id: Box<WriteSource>,
    },
    /// The variant from `of`, of an enum without data, written by the name
    /// at its place in `stored`, the one it was born with (area 5, "What a
    /// rename keeps"); `NULL` for no value.
    Variant {
        of: Box<WriteSource>,
        stored: Vec<String>,
    },
    /// An enum's variant the statement compares with, bound as
    /// [`WriteSource::Stored`] is; a development timeline shows it as it
    /// is rather than hashed as text is (area 17, "What the SQL shows";
    /// chunk E2).
    StoredVariant(crate::SqlValue),
}

/// One parameter: `$1` is the first.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WriteParam {
    pub source: WriteSource,
    pub ty: SqlType,
}

/// What the row a `create` or an `update` returns becomes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Returned {
    /// What each returned column becomes, in order.
    pub columns: Vec<Column>,
    /// The rules each column's field is held to when read back (chunk
    /// 5.9d), as a read's [`crate::read::Select::held`].
    pub held: Vec<Option<crate::read::FieldRules>>,
    pub record: Record,
    /// The rules across the entity's fields the record is held to when
    /// read back (chunk Q14), as a read's [`crate::read::Select::rules`].
    #[serde(default)]
    pub rules: Vec<crate::read::ReadCheck>,
}

/// One write: its statement, its parameters, what it returns and the
/// constraints whose refusal it maps.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WritePlan {
    /// The store it writes (a connection's name).
    pub store: String,
    pub op: WriteOp,
    pub sql: String,
    /// The statement without the policy compiled into `sql`, when policy
    /// limits it: what a test's call without a caller runs (area 9). It
    /// takes the same parameters.
    pub unpoliced: Option<String>,
    /// When policy limits it: what writing no row means (area 9).
    pub policy: Option<PolicyRefusal>,
    pub params: Vec<WriteParam>,
    /// The record a `create` or `update` gives; `None` for a `delete`.
    pub returns: Option<Returned>,
    /// Whether it names its record by `id` rather than a loaded record:
    /// then writing no row means the record isn't there, which is the
    /// entity's not-found failure, rather than a record loaded earlier and
    /// gone since.
    pub by_id: bool,
    /// The constraints a refusal can name that the write maps, in order,
    /// each with what it raises. A lifecycle transition's `when:` is one
    /// too, written `when: Loan.check_in`.
    pub refusals: Vec<Refusal>,
    /// For a transition whose `when:` can refuse a visible record: what
    /// to ask when the write changed no row.
    pub guard: Option<Guard>,
    /// A write by `id` that finds no record: the entity's not-found
    /// failure, given the `id`.
    pub missing: Option<MissingPlan>,
    /// Whether its statement, with policy or without, also writes no row
    /// when a reference it sets points into another tenant (area 9,
    /// "References stay inside the tenant"): then writing no row without
    /// policy, a create or a record that is there, is `not_permitted` too.
    pub kept_in_tenant: bool,
    /// For an update or a delete, a lifecycle's transitions among them:
    /// how its row is checked to be the version loaded before an outside
    /// call (area 6, "Outside calls hold no transaction"; chunk 7.4).
    pub row: Option<RowCheck>,
    /// Each `File` field it writes, held to its settings before the
    /// statement runs (area 16, "What a write checks"; chunk B1).
    pub files: Vec<FileCheck>,
    /// For a write of an audited entity: the entry it records in the same
    /// transaction (area 16, "Audit trail"; chunk B11). A person's erasure
    /// records none; it deletes the entries of every record it deletes,
    /// and erases what was theirs in those of the records it keeps.
    pub audit: Option<crate::audit::AuditPlan>,
    /// For a delete whose cascade deletes or changes audited records: the
    /// entry it records for each, in the same transaction (area 16,
    /// "Changes a delete's cascade makes"; chunk B16).
    #[serde(default)]
    pub cascades: Option<crate::audit::CascadePlan>,
    /// A person's erasure (area 15; chunk P4c): by the first column of each
    /// row its statement returns, the person entity's name, each row a
    /// person whose `PersonErased` commits with it.
    pub erased: Vec<(i32, String)>,
    /// A delete that takes the sign-in state of someone who signs in with
    /// their record (area 8, "Deleting someone who signs in"; chunk
    /// 10.13b), or the OAuth grants of a record that owns some (area 11;
    /// chunk K12c): its statement deletes the record inside a `WITH` and
    /// gives back a row for each record it deleted, so its rows are read
    /// rather than counted.
    #[serde(default)]
    pub signs_out: bool,
    /// The cached entries it may change, cleared once it commits (area 5,
    /// "Caches" and "What a change clears"; chunks Q9 and Q15): by cache,
    /// the entity it writes, by the values its entries are kept apart by
    /// where they are, and for a delete every entity its cascade may
    /// reach, whole; for an erasure, everything every cache holds.
    #[serde(default)]
    pub clears: Vec<crate::caches::Clear>,
    /// The entity it writes, by name.
    #[serde(default)]
    pub entity: String,
    /// Where the row its statement gives back holds the value of each
    /// field a cache keeps its entity's entries apart by, before the write
    /// and after it (area 5, "What a change clears"; chunk Q15), by the
    /// name its column was born with: a create gives each after, a delete
    /// each before, and an update both, the one before read and locked in
    /// its own statement.
    #[serde(default)]
    pub apart: Vec<HeldApart>,
    /// For an entity in Redis (area 6, "Reading and writing entities in
    /// Redis"; chunk Q10): what it keeps, in place of `sql`, which then
    /// runs nothing.
    #[serde(default)]
    pub redis: Option<Box<crate::redis::RedisWrite>>,
    /// For a write with `expected_version:` (area 6, "A change made from
    /// an old copy"; chunk Q16): what it asks when it changed no row.
    #[serde(default)]
    pub version: Option<VersionCheck>,
    /// The rules across the entity's fields it checks before anything is
    /// sent (area 5, "Rules across an entity's fields"; chunk Q14): every
    /// rule of a create, and each rule over the fields a change to a loaded
    /// record writes, or an update by `id` gives every field of. A change
    /// by `id` that leaves a field a rule reads as it is checks the rule in
    /// its statement instead, as [`Guard::rules`] says.
    #[serde(default)]
    pub rules: Vec<KeptRule>,
    /// For a create that gives its record's `id` (area 5, "Ids the client
    /// makes"; chunk F2): where the id comes from, held to version 7 and to
    /// a time at most [`SUPPLIED_ID_AHEAD_MS`] after the operation's clock
    /// before anything is sent, and refused as a taken one is otherwise.
    #[serde(default)]
    pub supplied: Option<SuppliedId>,
}

/// How far after the operation's clock a supplied id's time may be (area
/// 5, "Ids the client makes"; chunk F2): a day, so a device whose clock is
/// set a time zone or a few hours out still creates, while an id from far
/// ahead, which would sort after every record made until then, is refused.
pub const SUPPLIED_ID_AHEAD_MS: i64 = 24 * 60 * 60 * 1000;

/// The `id` a create gives (chunk F2), and the refusal its identity's arm
/// is at.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SuppliedId {
    pub source: WriteSource,
    /// The position in `refusals` of the arm keyed by the identity, which a
    /// taken id and one refused here both raise.
    pub refusal: u32,
}

/// Where a write's row holds one field's value before and after it
/// (chunk Q15): each a column of the row, by its place.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct HeldApart {
    /// The name its column was born with.
    pub field: String,
    pub before: Option<u32>,
    pub after: Option<u32>,
}

/// A rule across an entity's fields a write checks before its statement
/// (area 5, "Rules across an entity's fields"; chunk Q14): the record as
/// it would be once written, each field from where the write takes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct KeptRule {
    /// `Booking.ends_after_start`, as a refusal and a defect name it.
    pub name: String,
    pub rule: crate::across::CrossRule,
    /// Each of the entity's fields, in the order it declares them, as the
    /// rule's locals number them.
    pub fields: Vec<RuleValue>,
    /// The position in `refusals` of the arm mapping it; `None` when the
    /// values the write gives prove it, or for a data builder, so a record
    /// that breaks it anyway is a defect.
    pub refusal: Option<u32>,
}

/// Where a field's value comes from for a [`KeptRule`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum RuleValue {
    /// As a parameter's value is found: an input, a field of a loaded
    /// record, the clock, a new identity.
    Source(WriteSource),
    /// A value fixed while compiling: a lifecycle's `initial:`.
    Constant(crate::Constant),
    /// A patch's field when the patch supplied it, else `otherwise`.
    Patched {
        supplied: WriteSource,
        value: WriteSource,
        otherwise: Box<RuleValue>,
    },
    /// No value: an optional field the create leaves out.
    None,
}

/// What a write made from an old copy asks when it changed no row (area 6,
/// "A change made from an old copy"; chunk Q16): whether the record is
/// there, visible and the caller's to change, with a version other than
/// the one the write expected. Found, the version is stale, the refusal at
/// `refusal`; not found, the write is classified as one without it would
/// be, so a missing record is still its not-found failure.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct VersionCheck {
    /// `SELECT` of the version of the record by `id` whose version isn't
    /// the expected one, under its lifecycle and policy.
    pub sql: String,
    /// The same without policy.
    pub unpoliced: Option<String>,
    /// Its parameters, from the write's inputs.
    pub params: Vec<WriteParam>,
    /// The position in `refusals` of the arm mapping the entity's version.
    pub refusal: u32,
    /// The parameter, from 0, holding the version the write expected,
    /// which a development timeline shows beside the one found (area 17;
    /// chunk E2).
    #[serde(default)]
    pub expected: Option<u32>,
}

/// A `File` field a write sets, and what the file it is given must be
/// (area 16, "What a write checks"; chunk B1): kept in the field's
/// `store:`, of a type its `types:` lists, and within its `max_size:`.
/// One that isn't stops the write as the `file_refused` fault, since only
/// the runtime makes a `File`, from the bytes, type and store the action
/// chose.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FileCheck {
    /// The field, `PriceSheet.sheet`, as the fault names it.
    pub field: String,
    /// Where the file comes from: `none` for a field cleared, or a patch
    /// that leaves it out, which nothing checks.
    pub source: WriteSource,
    /// The connection its bytes must be in.
    pub store: String,
    /// The most bytes it may hold.
    pub max_size: u64,
    /// The `FileType` variants it may be; empty for any.
    pub types: Vec<String>,
}

/// What a write holds in its WHERE when its action loaded its row in a snapshot
/// an outside call closed (area 6, "Outside calls hold no transaction";
/// chunk 7.4): that the row is still the version loaded, by PostgreSQL's
/// row version. The write itself locks the row. A row changed or gone
/// since is a concurrent change, which runs the action again. The extra
/// probe runs only when the mutation changes no row, preserving refusal
/// ordering before policy, field, lifecycle and not-found probes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RowCheck {
    /// The entity's table, which names the row among those loaded, as
    /// [`crate::read::RowVersions::table`] does.
    pub table: String,
    /// Where the row's `id` comes from: the `id` the write is given, or
    /// its loaded record's.
    pub id: WriteSource,
    /// The zero-based parameter the runtime replaces with the first-loaded
    /// version, or a typed NULL when this transaction already checked it.
    pub version: u32,
    /// Failure-only probe: `SELECT "xmin"::text FROM <table> WHERE "id" = $1
    /// FOR NO KEY UPDATE`, before classifying a refused write.
    pub sql: String,
}

/// A constraint whose refusal a write maps (area 6, "When a write is
/// refused"), and what the refusal raises.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Refusal {
    /// The constraint as the store names it, or the transition whose
    /// `when:` refused, `when: Loan.check_in`.
    pub constraint: String,
    pub raises: Raises,
}

/// What a refused write raises.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Raises {
    /// The failure the site's `conflict:` arm at this position names,
    /// whose fields the executor works out only then.
    Arm(u32),
    /// A reference naming a record that isn't there: that entity's
    /// not-found failure.
    NotFound(MissingPlan),
    /// A reference read from a record loaded earlier, whose record was
    /// deleted since: a fault saying so.
    Gone(String),
}

/// What a guarded transition asks when it changed no row (area 5,
/// "Lifecycle"): whether the record is there and visible, in which case
/// its `when:` refused it. An update by `id` whose statement holds a value
/// it works out to its type's rules asks the same of the record, and
/// which rule its value breaks now (area 6, "A one-step update that
/// refuses"; chunk Q2b).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Guard {
    /// `SELECT 1` of the record by `id`, under the lifecycle's `visible:`
    /// and policy; for an update whose rules it checks, `SELECT` of
    /// whether each rule holds, a column each.
    pub sql: String,
    /// The same without policy.
    pub unpoliced: Option<String>,
    /// Its parameters, from the write's inputs.
    pub params: Vec<WriteParam>,
    /// The position in `refusals` its refusal takes: a transition's
    /// `when:`.
    pub refusal: u32,
    /// For an update whose rules it checks: the position in `refusals` of
    /// the rule each column says holds, in order. The first that doesn't
    /// is the refusal; a row whose every rule holds changed since the
    /// update, a concurrent change. Empty for a transition.
    pub rules: Vec<u32>,
}

/// What a write that policy limits means when it changed no row (area 9,
/// "When policy says no").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PolicyRefusal {
    /// A create policy refused, the record's grants or a field's own:
    /// `not_permitted`.
    Create,
    /// An update or delete: `SELECT 1` of the record by `id` under its
    /// lifecycle but not policy. Found, policy refused it: a write by `id`
    /// reports the record's not-found failure, logged as concealed by
    /// policy, and one of a record loaded earlier `not_permitted`.
    Probe {
        sql: String,
        params: Vec<WriteParam>,
        /// For an update changing a field whose own `policy:` narrows the
        /// record's grants (area 9, "Field restrictions"): `SELECT 1` of
        /// the record under its lifecycle and the record's grants, but not
        /// the fields'. Found, the caller may change the record but not a
        /// field the request changes, so the whole write is refused with
        /// `not_permitted`, by `id` or not.
        fields: Option<FieldProbe>,
    },
}

/// The statement that tells a field's policy refusing a write from the
/// record's (see [`PolicyRefusal::Probe`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FieldProbe {
    pub sql: String,
    pub params: Vec<WriteParam>,
}

/// The suffix of the check holding a total's bound (area 5, "Totals the
/// runtime keeps"; chunk Q17), `project_todo_count_total`: a write to a
/// counted record that would take the total past it is refused by the
/// database, a conflict its `conflict:` block maps, keyed by the total,
/// where any other check broken is Jadpo's own mistake.
pub const TOTAL_CHECK_SUFFIX: &str = "total";

/// How many records one purge batch deletes at most (area 5: "in small
/// audited batches"), each batch its own transaction.
pub const PURGE_BATCH: u32 = 500;

/// Where a purge statement's parameter comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PurgeSource {
    /// The run's time less the lifecycle's or the retention's `after:`: a
    /// record hidden, or counted from, before it goes.
    Cutoff,
    /// The run's time, for a `visible:` that reads `clock.now`, and for
    /// the `Generated.on_change` fields a retention's clearing sets.
    Now,
    /// A literal or an enum value `visible:` compares with, as the storage
    /// codec binds it (area 19, chunk 5.5w3b).
    Stored(crate::SqlValue),
}

/// One purge parameter: `$1` is the first.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PurgeParam {
    pub source: PurgeSource,
    pub ty: SqlType,
}

/// What a purge plan removes once its time is up.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PurgeKind {
    /// A lifecycle's `purge:` (area 5, "Lifecycle"): the records hidden
    /// for its `after:`.
    Hidden,
    /// An entity's `retention:` (area 15, "Retention"; chunk P2): every
    /// record, hidden or not, whose `since:` field is older than its
    /// `after:`, with what cascades from it.
    Retention,
    /// A time-series entity's `retention:` (area 15, "On a time-series
    /// entity"; chunk TS2): each partition of its hypertable whose whole
    /// span is older than its `after:`, dropped with TimescaleDB's
    /// `drop_chunks`, with the records it held.
    Partitions,
    /// A field's `retention:`, the field by name: its value, cleared on
    /// every record whose `since:` field is older than its `after:`.
    FieldRetention(String),
    /// An audited entity's `audit: { retention: }` (area 16, "Audit
    /// trail"; chunk B11): its history's entries older than its `after:`.
    Audit,
    /// A field's `retention:` on an audited entity, the field by name (area
    /// 16, "A field with its own retention"; chunk B16): its copies in the
    /// history, blanked where the `since:` each was kept under is older
    /// than its `after:`.
    AuditField(String),
    /// A field's `retention:` on an event or an email, the field by name
    /// (area 15, "On a field"; chunk P13): its value, replaced with JSON
    /// `null`, which a delivery reads as `none`, in each outbox row of the
    /// event whose `since:` field is older than its `after:`; the row
    /// stays.
    EventField(String),
    /// The same field in the queue messages parked for an operator as that
    /// event (area 12, "Queues, through `receiving`"), where the body is a
    /// JSON object whose `since:` reads as a time.
    ParkedField(String),
}

/// How many rows one batch of the field key's re-seal rewrites (area 15,
/// "Rotating the key"; chunk P9).
pub const RESEAL_BATCH: u32 = 500;

/// What the field key's re-seal reads and writes of one sealed field (area
/// 15, "Rotating the key"; chunk P9): the compiler's own operation, outside
/// every action and policy, which the built-in schedule
/// `field_encryption.reseal` runs while a `_PREVIOUS` key is set, and
/// `jadpo config rotation` counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ResealPlan {
    /// `Consultation.notes`.
    pub field: String,
    pub store: String,
    /// What each value in it is bound to, besides the record's `id`.
    pub bound: String,
    /// One batch of the rows still sealed with the previous key, `$1` that
    /// key's identity, in `id` order: each row's `id` and sealed bytes.
    pub select: String,
    /// Writes a batch back: `$1` the `id`s, `$2` the bytes each row held and
    /// `$3` what each now holds, leaving a row anything else has changed
    /// since; it returns each row it rewrote.
    pub update: String,
    /// How the rows stand: `$1` the current key's identity, `$2` the
    /// previous key's or `NULL`, giving how many rows hold a value, and how
    /// many of them each key sealed.
    pub count: String,
    /// Whether a value sealed with neither key is among the first and last
    /// [`KEY_PROBE`] values by `id`, `$1` and `$2` as for `count`: a row if
    /// so, which a start that wasn't given that key refuses (area 15, "What
    /// a restore needs"; chunk O5).
    #[serde(default)]
    pub probe: String,
}

/// How many values from each end of a sealed field, by `id`, a start looks
/// at for one sealed with a key it wasn't given: a sample, so a start
/// against a large table stays quick, among which are a restored backup's
/// own rows (chunk O5).
pub const KEY_PROBE: u32 = 1_000;

/// The permanent deletion of an entity's hidden records once they have
/// been hidden for its lifecycle's `after:` (area 5, "Lifecycle"), or of
/// its records or a field's values once their `retention:` ends (area
/// 15, "Retention"): the compiler's own operation, outside every action
/// and policy (area 9), which the entity's built-in hourly purge schedule
/// runs (area 12).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PurgePlan {
    /// The entity's name, or an event's or an email's identity (chunk P13).
    pub entity: String,
    pub kind: PurgeKind,
    pub store: String,
    /// One batch, of at most [`PURGE_BATCH`] records, oldest first, each
    /// returning its `"id"`: for [`PurgeKind::Hidden`], a `DELETE` of
    /// records that are hidden, hidden since before the cutoff, and that
    /// no `restricted` reference holds; for [`PurgeKind::Retention`], a
    /// `DELETE` of records whose `since:` is before the cutoff, with the
    /// sign-in state of someone who signs in; for
    /// [`PurgeKind::EventField`] and [`PurgeKind::ParkedField`], an
    /// `UPDATE` replacing the field's value with JSON `null` in the outbox
    /// rows, or the parked messages, of the event whose `since:` is before
    /// the cutoff; for
    /// [`PurgeKind::FieldRetention`], an `UPDATE` clearing the field where
    /// it holds a value and `since:` is before the cutoff, setting every
    /// `Generated.on_change` field to the run's time, and on an audited
    /// entity blanking the copies its history's entries of those records
    /// hold; for [`PurgeKind::Audit`], a `DELETE` of entries written before
    /// the cutoff; for [`PurgeKind::AuditField`], an `UPDATE` of entries
    /// blanking each copy of the field kept since before the cutoff, each
    /// returning its `"seq"`; for [`PurgeKind::Partitions`], the
    /// `drop_chunks` of every partition whose span ends at or before the
    /// cutoff, a row for each partition it dropped, run once.
    pub sql: String,
    /// For [`PurgeKind::Partitions`], the records the partitions `sql`
    /// drops hold, counted in the same transaction just before, from the
    /// same parameters: one row, its count.
    #[serde(default)]
    pub counted: Option<String>,
    pub params: Vec<PurgeParam>,
    /// The lifecycle's `after:`, in milliseconds; 0 when a setting gives it
    /// (`after_setting`), as it always does for a retention.
    pub after: i64,
    /// The setting `after:` reads, by its number in the plan's settings
    /// (area 10, "Retention periods"): the period is what the application
    /// started with, so a run is given it (`purge_after`).
    pub after_setting: Option<u32>,
    /// The cached entries a batch may change, cleared once it commits
    /// (area 5, "Caches"; chunk Q9), as a write's are.
    #[serde(default)]
    pub clears: Vec<crate::caches::Clear>,
}

impl PurgePlan {
    /// What it is, for a message: "the purge of `Member`", "the retention
    /// of `Invoice`" or "the retention of `Visitor.signup_ip`".
    pub fn what(&self) -> String {
        match &self.kind {
            PurgeKind::Hidden => format!("the purge of `{}`", self.entity),
            PurgeKind::Retention | PurgeKind::Partitions => {
                format!("the retention of `{}`", self.entity)
            }
            PurgeKind::FieldRetention(field) => {
                format!("the retention of `{}.{field}`", self.entity)
            }
            PurgeKind::Audit => format!("the retention of `{}`'s history", self.entity),
            PurgeKind::AuditField(field) => {
                format!("the retention of `{}.{field}` in its history", self.entity)
            }
            PurgeKind::EventField(field) => {
                format!("the retention of `{}.{field}` in the outbox", self.entity)
            }
            PurgeKind::ParkedField(field) => {
                format!(
                    "the retention of `{}.{field}` in parked messages",
                    self.entity
                )
            }
        }
    }
}
