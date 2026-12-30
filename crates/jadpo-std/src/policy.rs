//! What policy (area 9) leaves the runtime to do, as plain data both
//! executors read: the plan compiles every grant into the statements it
//! runs (`jadpo-plan`), so the runtime only binds who is calling, and
//! raises what a statement policy refused means.
//!
//! - A statement's caller parameters ([`CallerPart`]): the signed-in
//!   user's or service's `id`, `NULL` for anyone else, whether anyone
//!   is signed in, and whether the system runs it (`Access.system`:
//!   schedules and subscribers, area 12) and in which tenant.
//! - Each statement policy limits also comes without its policy
//!   (`unpoliced`), which a call a test makes without a caller runs: what
//!   it proves is behaviour and data, and the route test proves policy
//!   (area 13). Nothing else runs it. A read of exactly one record instead
//!   selects its grant as a column (`read::Select::permitted`), so one
//!   statement serves both, and tells a record policy hid from one that
//!   isn't there.
//! - A [`Gate`]: who may call an action that reaches no entity, from its
//!   line under root `policy { actions: }`.

use crate::read::{Param, SqlType};

/// Which part of the caller a statement's parameter is.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum CallerPart {
    /// The signed-in user's `id`; `NULL` for a service or no one.
    User,
    /// The signed-in service's `id`; `NULL` for a user or no one.
    Service,
    /// Whether anyone is signed in: `Access.authenticated`.
    Signed,
    /// Whether the system runs the statement: `Access.system`, the caller
    /// of a schedule's run and a subscriber's delivery (area 12), which no
    /// request ever is (chunk 6.1a).
    System,
    /// The tenant the system is limited to, the one a subscriber's event
    /// came from; `NULL` for a schedule's run, which every tenant's
    /// records it is granted are open to, and for every other caller.
    SystemTenant,
    /// The `SignInMethod` the caller's session was started through, by
    /// name (area 9, "Roles that need a way in"; chunk A10): `NULL` for a
    /// session `sessions.start` or `sessions.issue_token` started, a
    /// service or no one, so no role that needs one counts.
    SignInMethod,
    /// Whether the caller's session proved more than one factor
    /// (`AuthenticationStrength.multi_factor`).
    MultiFactor,
    /// The scope-tokens a narrowed token carries of those its way in
    /// declares, joined by spaces as a `scope` claim joins them (area 9,
    /// "Scopes"; chunk N2): `NULL` for every caller that isn't narrowed,
    /// whom scopes don't touch, and an empty text for a narrowed token
    /// that carries none, which every effect refuses.
    Scopes,
}

impl CallerPart {
    /// The type it is sent as.
    pub fn ty(self) -> SqlType {
        match self {
            CallerPart::User | CallerPart::Service | CallerPart::SystemTenant => SqlType::Uuid,
            CallerPart::Signed | CallerPart::System | CallerPart::MultiFactor => SqlType::Bool,
            CallerPart::SignInMethod | CallerPart::Scopes => SqlType::Text,
        }
    }
}

/// Who may call an action that reaches no entity (area 9, "Actions"):
/// checked as it starts, wherever it is called from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Gate {
    /// Which signed-in callers its line lets in.
    pub callers: Callers,
    /// Whether its line names `Access.system`, so a schedule's run or a
    /// subscriber's delivery may call it (area 12; chunk 6.1a). Nothing a
    /// request runs is the system.
    pub system: bool,
    /// What it asks of a narrowed token besides its callers (area 9,
    /// "Scopes"; chunk N2): one of these scope-tokens, an upload slot's
    /// being its entity's `create` and `update` scopes; none at all for an
    /// action listed under `actions:`, since no entity's scope names it,
    /// so a narrowed token is refused. `None` where the statements behind
    /// it ask for the scope themselves (a listed query), and where no way
    /// in narrows.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

impl Gate {
    /// A line's callers, without the system.
    pub fn of(callers: Callers) -> Gate {
        Gate {
            callers,
            system: false,
            scopes: None,
        }
    }
}

/// The callers a [`Gate`] lets in besides the system.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Callers {
    /// Anyone at all: a gate only for what it asks of a narrowed token
    /// (chunk N2).
    Anyone,
    /// Anyone signed in.
    Signed,
    /// A caller holding one of the roles its line names: `SELECT 1` of
    /// their membership, in the store memberships live in.
    Roles {
        store: String,
        sql: String,
        params: Vec<Param>,
    },
    /// Nobody a request signs in as: the line names only schedules and
    /// subscribers (`Access.system`, area 12), or callers that only a
    /// record the action never writes could name.
    Nobody,
}

/// A statement about a principal's credentials that the owning record's
/// grants limit (area 9, question 8): listing a user's tokens or a
/// service's keys needs `read` on its record, and revoking one or issuing
/// a key `update`. Its first parameters are the runtime's own, as the
/// statement without policy takes them; the caller's follow, in order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Gated {
    pub sql: String,
    /// The parameters after the runtime's own: the caller's parts, and
    /// the time now when the holder's lifecycle reads `clock.now`.
    pub extra: Vec<Param>,
}

/// One effect's grants on an entity, applied to a record in Jadpo's own
/// code once it is read rather than compiled into a statement (area 6,
/// "Reading and writing entities in Redis"; chunk Q10): any of `grants`
/// lets the caller in, and a narrowed token needs what `narrowed` says
/// besides. An entity in Redis is held to these, and a record cache
/// applies a read's the same way (area 9, "Caches and personal data").
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RecordGrants {
    /// Empty: nobody, since policy is always on.
    pub grants: Vec<RecordGrant>,
    pub narrowed: Narrowed,
}

/// A grant a record is tested against once read.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum RecordGrant {
    /// `Access.public`: anyone at all.
    Anyone,
    /// `Access.authenticated`: anyone signed in.
    Signed,
    /// `Access.system`: a schedule's run or a subscriber's delivery.
    System,
    /// The caller a field of the record names: equal to the signed-in
    /// user's `id` (`part` [`CallerPart::User`]) or service's.
    Caller { field: String, part: CallerPart },
}

/// What a narrowed token needs besides a grant (area 9, "Scopes").
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Narrowed {
    /// No way in narrows: scopes don't touch it.
    #[default]
    Untouched,
    /// This scope-token among those the token carries.
    Needs(String),
    /// Nothing lets a narrowed token in: the effect has no scope.
    Refused,
}
