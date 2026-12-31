//! The flags table (area 16, "Feature flags"; chunk B9): plain data the
//! plan decides, so both executors read a flag through the runtime's one
//! path, which works its value out for the caller from the state kept in
//! `jadpo_flags` ([`crate::system::FLAGS`]).

use serde::Serialize;

/// Every flag `flags { }` declares, and where their state is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FlagsPlan {
    /// In name order; a flag's number is its place here.
    pub flags: Vec<FlagPlan>,
    /// The store `jadpo_flags` is in: `flags: { store: }`, or the only
    /// database. `None` when no flag is declared.
    pub store: Option<String>,
}

/// One flag.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FlagPlan {
    /// Its name in `flags { }` and in code, `flags.<name>`.
    pub name: String,
    /// An enum flag's type, as its values carry it; `None` for a `Bool`.
    pub enum_type: Option<String>,
    /// Its values in order, as `jadpo_flags` spells them: `false` and
    /// `true` for a `Bool`, an enum's variants by name in the order it
    /// declares them, so a value's place is its variant's ordinal.
    pub values: Vec<String>,
    /// Its `default:`, as a place in `values`.
    pub default: u32,
    /// `client: true`: also answered, worked out for the caller, by each
    /// API's generated `GET /flags` (chunk B10).
    #[serde(default)]
    pub client: bool,
    /// `by: FlagKey.tenant` (chunk B17): each read names the tenant, and
    /// its rules are named tenants and a share of tenants rather than
    /// users.
    #[serde(default)]
    pub by_tenant: bool,
    /// `experiment: { goal: }`: while it has shares, its values are tried
    /// out on visitors.
    #[serde(default)]
    pub experiment: Option<ExperimentPlan>,
}

/// What a flag's experiment counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ExperimentPlan {
    /// The action its `goal:` names, by its callable number: `None` in a
    /// deployable that doesn't run it.
    pub goal: Option<u32>,
}

/// Whether the caller of `GET <prefix>/flags?tenant=<id>` holds a
/// membership in that tenant (area 16, "A flag for each tenant"; chunk
/// B17): a `SELECT 1` of their membership in the store memberships live
/// in, its tenant the statement's argument 0. Only a member is answered a
/// tenant's flags.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct TenantMember {
    pub store: String,
    pub sql: String,
    pub params: Vec<crate::read::Param>,
}

/// A `Bool` flag's values, in their order.
pub const BOOL_VALUES: [&str; 2] = ["false", "true"];

impl FlagsPlan {
    /// The flag called `name`, with its number.
    pub fn flag(&self, name: &str) -> Option<(u32, &FlagPlan)> {
        self.flags
            .iter()
            .enumerate()
            .find(|(_, flag)| flag.name == name)
            .and_then(|(at, flag)| Some((u32::try_from(at).ok()?, flag)))
    }
}

impl FlagPlan {
    /// The place of value `text` among its values: `None` for text that
    /// names none, such as a variant since removed.
    pub fn value(&self, text: &str) -> Option<u32> {
        self.values
            .iter()
            .position(|value| value == text)
            .and_then(|at| u32::try_from(at).ok())
    }
}
