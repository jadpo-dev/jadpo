//! What the runtime's HTTP component runs (area 7; docs/compiler-runtime.md
//! §2.6): the route table, as plain data `jadpo-plan` decides from the
//! checked routes and `jadpo-runtime` runs for either executor, so the
//! interpreter and compiled code route, decode and answer a request the
//! same way.
//!
//! - A [`RoutePlan`] is one route: its method and path, where its input
//!   comes from, how its output is written, its success status, its
//!   deadline, what it runs and how each argument is made from the
//!   placeholders and the input.
//! - A [`Codec`] says how a value of one type crosses the boundary as JSON
//!   (area 2): a scalar checked by its validator, an object's fields in
//!   declared order, an enum's variants by name, collections, and `none`.
//! - [`RouteTable`] holds them all, numbered, with each declared failure's
//!   client fields' codecs and the default rate limits (area 16).

use crate::read::{Column, ReadPlan};
use crate::types::{ShapeId, ValidatorId};
use crate::{
    AuthenticationMethod, Builtin, ClientAddressSource, HttpMethod, RateLimitKey, SuccessStatus,
};

/// A route's deadline when it says none (area 7, "Time limits").
pub const DEFAULT_DEADLINE_MS: u32 = 10_000;
/// The longest deadline a route may give.
pub const MAX_DEADLINE_MS: u32 = 60_000;
/// The largest body a request may send (area 7, "Deadline and body limit"), answered 413
/// past it.
pub const BODY_LIMIT: usize = 1024 * 1024;

/// How long a stored response answers a repeat of its request (area 7,
/// "Idempotent writes"): a lookup ignores a key kept longer.
pub const IDEMPOTENCY_KEEP_MS: i64 = 24 * 60 * 60 * 1000;
/// The longest `Idempotency-Key` the runtime takes, in characters.
pub const IDEMPOTENCY_KEY_MAX: usize = 255;
/// How long `GET /health/ready` waits for the stores (area 7, "Health").
pub const READY_WITHIN_MS: u32 = 2_000;
/// The paths the runtime answers itself (area 7, "Health"): whether the
/// process runs, and whether its stores answer.
pub const HEALTH_LIVE: [&str; 2] = ["health", "live"];
pub const HEALTH_READY: [&str; 2] = ["health", "ready"];

/// The largest whole number JavaScript holds exactly: an `Int` whose
/// declared range stays within it is a JSON number, any other a string
/// (area 2, question 8).
pub const SAFE_INTEGER: i128 = 9_007_199_254_740_991;

/// A codec, by number.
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
pub struct CodecId(pub u32);

/// How a value of one type is read from JSON and written as JSON.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Codec {
    /// A value of a type built on `builtin`, checked against `validator`.
    /// An `Int` is a JSON number when `int_as_number` (its declared range
    /// fits [`SAFE_INTEGER`]), a string otherwise; a `Decimal` is always a
    /// string.
    Scalar {
        builtin: Builtin,
        validator: ValidatorId,
        int_as_number: bool,
    },
    /// An object: the shape's fields in declared order, each with its codec,
    /// and, for a type built on a standard object that adds rules (a rate
    /// type's currencies, chunk 5.5h4), the validator the whole value is
    /// checked against once read.
    Object {
        shape: ShapeId,
        fields: Vec<CodecId>,
        validator: Option<ValidatorId>,
    },
    /// An enum: a plain variant is its name as a string; a variant with
    /// fields is an object with `tag` and its fields (area 2). A
    /// `ZonedTime` is a [`Codec::Scalar`] written as an object of its
    /// `instant` and `zone` (area 10).
    Enum {
        ty: String,
        variants: Vec<VariantCodec>,
    },
    /// A list, checked against the lengths its type adds.
    List {
        item: CodecId,
        validator: ValidatorId,
    },
    /// A set: a JSON array refused when it repeats a value (area 2,
    /// question 5).
    Set {
        item: CodecId,
        validator: ValidatorId,
    },
    /// A map: a JSON object, keyed by text or UUIDs.
    Map {
        key: CodecId,
        value: CodecId,
        validator: ValidatorId,
    },
    /// `T?`: `null`, or a `T`.
    Nullable(CodecId),
    /// A page of results (area 6): `{ "items": [...], "next": cursor }`.
    Page { item: CodecId },
    /// A standard type held as a record of its parts whose JSON is its
    /// canonical text (area 19, "Time and calendar additions"): a
    /// `LocalTime` is `"09:30:00"`, read and written by the contract's
    /// one implementation for the type called `ty`.
    Standard { ty: String },
    /// A vector's item (area 19, chunk 5.5s2): a JSON number, held as the
    /// decimal that is the nearest single-precision float
    /// (`standard::ai::float`) and written as that decimal.
    Float,
    /// A GeoJSON `Feature` (area 20, chunk 5.5u6): `{"type": "Feature",
    /// "geometry": ..., "properties": {...}}`, its geometry and its
    /// properties each read and written by its own codec; held as a
    /// `Feature` record of the two.
    Feature {
        geometry: CodecId,
        properties: CodecId,
    },
    /// A GeoJSON `FeatureCollection` (chunk 5.5u6): `{"type":
    /// "FeatureCollection", "features": [...]}`, each feature read and
    /// written by `feature`.
    FeatureCollection { feature: CodecId },
    /// A provider package's field that names its encoding on the wire
    /// (area 11, "Decoding"; chunk 7.2c2): read and written as `coding`
    /// says on a provider's wire, and as `contract` everywhere else, so a
    /// value the app writes with `json.write` or answers a route with is
    /// the contract's.
    Wired {
        contract: CodecId,
        coding: WireCoding,
    },
    /// A provider package's `AnyObject` field (areas 2 and 11, "Types"):
    /// one of the app's object types, written as that type's codec writes
    /// it, found by the record's type's name among `objects`. Nothing reads
    /// one, since JSON doesn't say which type it was.
    AnyObject { objects: Vec<(String, CodecId)> },
}

/// How a provider package's field is sent ([`Codec::Wired`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WireCoding {
    /// One of the built-in encodings its `wire:` names, and what the
    /// field holds where the encoding alone doesn't say how it is read:
    /// a quantity's unit, money's one currency or a `Bool` (chunk WR1).
    Encoding {
        encoding: crate::provider::WireEncoding,
        held: crate::provider::WireHeld,
    },
    /// Its own `decode:` and `encode:`, the package's functions by
    /// identity key, run by the executor at the call's site: the value on
    /// the wire is read and written with `wire`, the codec of the type
    /// `decode:` takes.
    Functions {
        decode: String,
        encode: String,
        wire: CodecId,
    },
    /// Its `wire_parts:` (chunk 7.2e): standard type `standard`'s parts,
    /// each read from and written to the member of the object holding the
    /// field that `parts` spells it, in the type's own order. The field
    /// has no member of its own on the provider's wire.
    Parts {
        standard: String,
        parts: Vec<(String, String)>,
    },
}

/// One variant of an enum codec.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct VariantCodec {
    pub name: String,
    /// The string a plain variant is sent as: its name, except that a
    /// `Zone` is its IANA name (`Europe/London`) and a `Locale` its BCP 47
    /// tag (`en-GB`), as area 10's table and a setting spell them.
    pub wire: String,
    /// Its place among the enum's variants, from 0.
    pub ordinal: u32,
    /// A payload variant's shape and its fields' codecs.
    pub fields: Option<(ShapeId, Vec<CodecId>)>,
}

/// One segment of a route's full path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Segment {
    Fixed(String),
    /// A typed placeholder, decoded from the segment's text.
    Param {
        name: String,
        codec: CodecId,
    },
}

/// Where a route's `input:` comes from (area 7, "One input").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct InputPlan {
    /// The `Input` object's codec.
    pub codec: CodecId,
    /// Read from the query string (`GET`, `DELETE`) rather than the body.
    pub query: bool,
    /// The fields read from headers: each field's name and the header's,
    /// lower case.
    pub headers: Vec<(String, String)>,
}

/// What a route runs (area 7, "What a route runs").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Run {
    /// An action, by its callable number in the plan.
    Action(u32),
    /// A named query's read.
    Query(Box<ReadPlan>),
    /// `sessions.tokens` (or the service entity's `keys` when `keys`, or
    /// `sessions.browser_sessions` when `browser`) run by a `GET` itself
    /// (area 8): the holder's tokens, keys or browser sessions that
    /// haven't ended, limited by its record's `read` grants (area 9).
    Listing {
        keys: bool,
        #[serde(default)]
        browser: bool,
    },
    /// `POST /auth/exchange`, generated with a revocation delay and
    /// service keys (area 8, "Ways to sign in"): the service key the
    /// request signed in with, traded for a short-lived signed token.
    Exchange,
    /// One of the routes `passkey:` generates (area 8, "Passkeys"), which
    /// the runtime answers itself.
    Passkey(PasskeyStep),
    /// One of the routes `magic_link:` generates (area 8, "Magic links"),
    /// which the runtime answers itself.
    MagicLink(MagicLinkStep),
    /// One of the two routes each sign-in provider generates (area 8,
    /// "Providers"; chunk A7b): the provider by its place in
    /// [`ProvidersPlan::providers`], which the runtime answers itself.
    Provider(u32, ProviderStep),
    /// One of the three routes each connection whose credential is an
    /// OAuth grant generates (area 11, "Connecting"; chunk K12): the
    /// connection by its place in [`GrantsPlan::connections`], which the
    /// runtime answers itself.
    Grant(u32, GrantStep),
    /// One of the routes `privacy:` generates (area 15, "Data requests"),
    /// which the runtime answers itself.
    Privacy(PrivacyStep),
    /// `POST /email/unsubscribe` (area 16, "Bulk mail"; chunk L2e): a bulk
    /// email's one-click unsubscribe, which the runtime answers itself,
    /// keeping the address its token names in `store`'s
    /// `jadpo_unsubscribes`; the token is checked against the
    /// `SigningKey` setting numbered `key`.
    Unsubscribe { store: String, key: Option<u32> },
    /// `GET <prefix>/openapi.json` (area 7, "OpenAPI"): the API's own
    /// OpenAPI document, its text as `jadpo check` writes it, which the
    /// runtime answers with as it is.
    OpenApi(String),
    /// `<path>/confirmation`, generated for a route with `confirm:
    /// Confirmation.passkey` and asked with its method (area 8, "Confirm
    /// one request with a passkey"): the options for confirming that
    /// route's request, which it reads as the route itself would, by the
    /// route's number.
    Confirmation(u32),
    /// `GET <prefix>/flags` (area 16, "Flags in browsers and apps"; chunk
    /// B10): each `client: true` flag, by its number in the flags plan,
    /// worked out for the caller. One decided by tenant is answered only
    /// for `?tenant=<id>` to a caller `member` finds holding a membership
    /// there (chunk B17).
    Flags {
        numbers: Vec<u32>,
        member: Option<crate::flags::TenantMember>,
    },
    /// One of the routes `oauth_provider:` generates (area 8, "Acting as
    /// an OAuth provider"), which the runtime answers itself.
    OAuth(crate::oauth::OAuthStep),
    /// `POST <prefix>/mcp`, an API's MCP endpoint (area 7, "Actions as
    /// tools for agents"), by its number in [`RouteTable::mcp`].
    Mcp(u32),
    /// `GET /.well-known/oauth-protected-resource<prefix>/mcp`, the
    /// endpoint's protected-resource metadata (RFC 9728), by its number in
    /// [`RouteTable::mcp`].
    McpMetadata(u32),
    /// A `WEBSOCKET` route the client only listens on (area 7, "What a
    /// WebSocket route holds"; chunk WS2b): it hears its channel and runs
    /// nothing for a message, so the runtime answers a message holding
    /// `data` with a `failure`, `invalid_request`, and the socket stays
    /// open.
    Listens,
}

/// An API's MCP server (area 7, "Actions as tools for agents"): what its
/// endpoint answers, and the tools it serves.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct McpPlan {
    /// The API, by its number in [`RouteTable::apis`].
    pub api: u32,
    /// The endpoint's path: the API's prefix's segments, then `mcp`.
    pub endpoint: Vec<String>,
    /// What `serverInfo` names: the project's name.
    pub name: String,
    /// The `tools` declaration's doc comment, sent as `instructions`.
    pub instructions: Option<String>,
    /// Each tool, in declaration order.
    pub tools: Vec<ToolPlan>,
    /// The `tools` array `tools/list` answers with, as JSON, worked out
    /// when compiling.
    pub listed: String,
}

/// One tool: its name, and the hidden route that runs its action as a
/// route would, by its number in [`RouteTable::routes`].
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ToolPlan {
    pub name: String,
    pub route: u32,
}

/// The last segment of an API's MCP endpoint (area 7, "Actions as tools
/// for agents").
pub const MCP_PATH: &str = "mcp";

/// Where an MCP endpoint's protected-resource metadata is, before the
/// endpoint's own path (RFC 9728 §3.1).
pub const PROTECTED_RESOURCE_PATH: [&str; 2] = [".well-known", "oauth-protected-resource"];

/// The last segment of each API's generated `GET <prefix>/flags`.
pub const FLAGS_PATH: &str = "flags";

/// The routes `privacy:` generates (area 15, "Data requests"), each
/// under its `path:`: asking by email and what that link's page posts,
/// and the two a signed-in person calls for themselves.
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
pub enum PrivacyStep {
    /// `POST <path>/requests`: an address asks to make a request.
    Request,
    /// `POST <path>/requests/confirm`: the checked link's token and what
    /// the person wants, which makes the request.
    Confirm,
    /// `POST <path>/requests/cancel`: an erasure's cancel link's token.
    Cancel,
    /// `POST <path>/export`: the signed-in person's own export.
    Export,
    /// `POST <path>/erasure`: the signed-in person's own erasure.
    Erasure,
    /// `POST <path>/exports/download`: an export's link's token, used up
    /// as the file is given.
    Download,
}

impl PrivacyStep {
    pub const ALL: [PrivacyStep; 6] = [
        PrivacyStep::Request,
        PrivacyStep::Confirm,
        PrivacyStep::Cancel,
        PrivacyStep::Export,
        PrivacyStep::Erasure,
        PrivacyStep::Download,
    ];

    pub fn method(self) -> crate::HttpMethod {
        crate::HttpMethod::Post
    }

    /// Whether `self_service:` generates it, rather than `privacy:` alone.
    pub fn self_service(self) -> bool {
        matches!(
            self,
            PrivacyStep::Request | PrivacyStep::Confirm | PrivacyStep::Cancel
        )
    }

    /// Its segments after `path:`.
    pub fn tail(self) -> &'static [&'static str] {
        match self {
            PrivacyStep::Request => &["requests"],
            PrivacyStep::Confirm => &["requests", "confirm"],
            PrivacyStep::Cancel => &["requests", "cancel"],
            PrivacyStep::Export => &["export"],
            PrivacyStep::Erasure => &["erasure"],
            PrivacyStep::Download => &["exports", "download"],
        }
    }

    /// Its full path's segments under `path`.
    pub fn segments(self, path: &[String]) -> Vec<String> {
        path.iter()
            .cloned()
            .chain(self.tail().iter().map(|text| text.to_string()))
            .collect()
    }

    /// Anyone may ask or confirm by a link; the signed-in routes act on
    /// the caller's own record, behind a recent sign-in.
    pub fn authentication(self) -> Authentication {
        if self.self_service() || self == PrivacyStep::Download {
            Authentication::Public
        } else {
            Authentication::Fresh
        }
    }

    /// Whatever it does is done later, so each is accepted; a cancelled
    /// request has nothing to say.
    pub fn status(self) -> crate::SuccessStatus {
        match self {
            PrivacyStep::Cancel => crate::SuccessStatus::NoContent,
            PrivacyStep::Download => crate::SuccessStatus::Ok,
            _ => crate::SuccessStatus::Accepted,
        }
    }

    /// What `jadpo routes` and the API record say it runs.
    pub fn label(self) -> &'static str {
        match self {
            PrivacyStep::Request => "data request",
            PrivacyStep::Confirm => "data request confirmation",
            PrivacyStep::Cancel => "data request cancellation",
            PrivacyStep::Export => "own data export",
            PrivacyStep::Erasure => "own data erasure",
            PrivacyStep::Download => "data export download",
        }
    }

    /// What it reads from the body, by the name the API record gives it.
    pub fn input(self) -> Option<&'static str> {
        match self {
            PrivacyStep::Request => Some(PRIVACY_ASK),
            PrivacyStep::Confirm => Some(PRIVACY_CONFIRMATION),
            PrivacyStep::Cancel => Some(PRIVACY_CANCELLATION),
            PrivacyStep::Download => Some(PRIVACY_DOWNLOAD),
            PrivacyStep::Export | PrivacyStep::Erasure => None,
        }
    }

    /// What it answers with, by the name the API record gives it.
    pub fn output(self) -> Option<&'static str> {
        match self {
            PrivacyStep::Request | PrivacyStep::Cancel => None,
            PrivacyStep::Download => Some(crate::erasure::PERSONAL_DATA_EXPORT),
            _ => Some(PRIVACY_REQUEST_ACCEPTED),
        }
    }
}

/// What a route test sends the generated privacy routes, and what they
/// answer (area 15, "Data requests"), as the API record names them.
pub const PRIVACY_ASK: &str = "PrivacyAsk";
pub const PRIVACY_CONFIRMATION: &str = "PrivacyConfirmation";
pub const PRIVACY_CANCELLATION: &str = "PrivacyCancellation";
pub const PRIVACY_DOWNLOAD: &str = "PrivacyDownload";
pub const PRIVACY_REQUEST_ACCEPTED: &str = "PrivacyRequestAccepted";

/// `PrivacyRequestAccepted`'s fields, in order.
pub const PRIVACY_REQUEST_ACCEPTED_FIELDS: [&str; 3] = ["request_id", "kind", "deadline"];

/// The events a data request publishes (area 15, "Deadlines and events"),
/// which only the runtime emits. An erasure's carries its cancel link,
/// which the erasure-confirmed email is written from; none carries an
/// address.
pub const PRIVACY_REQUEST_RECEIVED: &str = "PrivacyRequestReceived";
pub const PRIVACY_ERASURE_SCHEDULED: &str = "PrivacyErasureScheduled";
pub const PRIVACY_EXPORT_READY: &str = "PrivacyExportReady";
pub const PRIVACY_ERASURE_COMPLETED: &str = "PrivacyErasureCompleted";
pub const PRIVACY_REQUEST_OVERDUE: &str = "PrivacyRequestOverdue";

/// `privacy.create_request`, the generated action `actions:` grants.
pub const PRIVACY_CREATE_REQUEST: &str = "privacy.create_request";

/// How long an address-check link works: as long as a magic link, 15
/// minutes (area 16, "Every built-in email").
pub const PRIVACY_CHECK_EXPIRES_AFTER_MS: i64 = 15 * 60 * 1000;

/// The least time between two address checks sent to one address, and
/// how many one address may be sent in an hour.
pub const PRIVACY_CHECK_RESEND_AFTER_MS: i64 = 60 * 1000;
pub const PRIVACY_CHECKS_PER_HOUR: u32 = 5;

/// An erasure's cooling-off period, 14 days by default (area 15,
/// "Erasures"), and how short and long `cooling_off:` may make it: a day,
/// so a person has time to see the email, to 21 days, which leaves a week of
/// the shortest legal month for the providers to confirm.
pub const PRIVACY_COOLING_OFF_MS: i64 = 14 * 24 * 60 * 60 * 1000;
pub const PRIVACY_COOLING_OFF_MIN_MS: i64 = 24 * 60 * 60 * 1000;
pub const PRIVACY_COOLING_OFF_MAX_MS: i64 = 21 * 24 * 60 * 60 * 1000;

/// How long an export's link and file last, 7 days by default (area 15,
/// "Exports"), and how short and long `keep:` may make it: a day, so a
/// person has time to see the email, to 30 days.
pub const PRIVACY_EXPORT_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const PRIVACY_EXPORT_KEEP_MIN_MS: i64 = 24 * 60 * 60 * 1000;
pub const PRIVACY_EXPORT_KEEP_MAX_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The frontend page an export's link opens unless `exports: { link: }`
/// says.
pub const PRIVACY_EXPORT_LINK: &str = "/privacy/download";

/// How long before its deadline a request still open raises its alert
/// (area 15, "Deadlines and events").
pub const PRIVACY_ALERT_BEFORE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The default `path:` of the routes `privacy:` generates.
pub const PRIVACY_PATH: &str = "privacy";

/// The default frontend pages the self-service emails link to.
pub const PRIVACY_LINK: &str = "/privacy/confirm";
pub const PRIVACY_CANCEL_LINK: &str = "/privacy/cancel";

/// The routes `sign_in: { passkey: }` generates (area 8, "Passkeys"),
/// each under its `path:`.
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
pub enum PasskeyStep {
    /// `POST <path>/sign-in/options`: a challenge to sign in with.
    SignInOptions,
    /// `POST <path>/sign-in`: the device's answer, which starts a browser
    /// session.
    SignIn,
    /// `POST <path>/register/options`: a challenge to add a passkey with.
    RegisterOptions,
    /// `POST <path>/register`: the new passkey and its name, kept.
    Register,
    /// `GET <path>`: the person's passkeys.
    List,
    /// `PATCH <path>/{passkey_id}`: renames one.
    Rename,
    /// `DELETE <path>/{passkey_id}`: removes one.
    Remove,
}

impl PasskeyStep {
    pub const ALL: [PasskeyStep; 7] = [
        PasskeyStep::SignInOptions,
        PasskeyStep::SignIn,
        PasskeyStep::RegisterOptions,
        PasskeyStep::Register,
        PasskeyStep::List,
        PasskeyStep::Rename,
        PasskeyStep::Remove,
    ];

    pub fn method(self) -> crate::HttpMethod {
        match self {
            PasskeyStep::List => crate::HttpMethod::Get,
            PasskeyStep::Rename => crate::HttpMethod::Patch,
            PasskeyStep::Remove => crate::HttpMethod::Delete,
            _ => crate::HttpMethod::Post,
        }
    }

    /// Its segments after `path:`; [`PASSKEY_ID`] is the placeholder.
    pub fn tail(self) -> &'static [&'static str] {
        match self {
            PasskeyStep::SignInOptions => &["sign-in", "options"],
            PasskeyStep::SignIn => &["sign-in"],
            PasskeyStep::RegisterOptions => &["register", "options"],
            PasskeyStep::Register => &["register"],
            PasskeyStep::List => &[],
            PasskeyStep::Rename | PasskeyStep::Remove => &[PASSKEY_ID],
        }
    }

    /// Signing in is open to anyone; adding a passkey reads the person's
    /// record now, so a disabled account adds none even with a revocation
    /// delay; listing, renaming and removing need the person signed in.
    pub fn authentication(self) -> Authentication {
        match self {
            PasskeyStep::SignInOptions | PasskeyStep::SignIn => Authentication::Public,
            PasskeyStep::RegisterOptions | PasskeyStep::Register => Authentication::Fresh,
            _ => Authentication::Required,
        }
    }

    pub fn status(self) -> crate::SuccessStatus {
        match self {
            PasskeyStep::Register => crate::SuccessStatus::Created,
            PasskeyStep::SignIn | PasskeyStep::Remove => crate::SuccessStatus::NoContent,
            _ => crate::SuccessStatus::Ok,
        }
    }

    /// What `jadpo routes` and the API record say it runs: `passkey
    /// sign-in options`.
    pub fn label(self) -> &'static str {
        match self {
            PasskeyStep::SignInOptions => "passkey sign-in options",
            PasskeyStep::SignIn => "passkey sign-in",
            PasskeyStep::RegisterOptions => "passkey registration options",
            PasskeyStep::Register => "passkey registration",
            PasskeyStep::List => "passkey listing",
            PasskeyStep::Rename => "passkey renaming",
            PasskeyStep::Remove => "passkey removal",
        }
    }

    /// What it answers with, by the name the API record gives it: the
    /// options WebAuthn's own `PublicKeyCredential*OptionsJSON` reads, or
    /// a passkey as its holder sees it.
    pub fn output(self) -> Option<&'static str> {
        match self {
            PasskeyStep::SignInOptions => Some(PASSKEY_REQUEST_OPTIONS),
            PasskeyStep::RegisterOptions => Some(PASSKEY_CREATION_OPTIONS),
            PasskeyStep::Register | PasskeyStep::Rename => Some(PASSKEY_VIEW),
            PasskeyStep::List => Some("List<PasskeyView>"),
            PasskeyStep::SignIn | PasskeyStep::Remove => None,
        }
    }

    /// Its full path's segments under `path`.
    pub fn segments(self, path: &[String]) -> Vec<String> {
        path.iter()
            .cloned()
            .chain(self.tail().iter().map(|text| text.to_string()))
            .collect()
    }
}

/// The placeholder in the paths that name one passkey.
pub const PASSKEY_ID: &str = "{passkey_id}";

/// Where `passkey:`'s routes go unless its `path:` says otherwise.
pub const PASSKEY_PATH: [&str; 2] = ["auth", "passkey"];

/// How long a passkey ceremony's challenge lasts unless `expires_after:`
/// says otherwise (area 8, chosen in chunk 5.5z), and the shortest and
/// longest it may.
pub const PASSKEY_EXPIRES_MS: i64 = 5 * 60 * 1000;
pub const PASSKEY_EXPIRES_MIN_MS: i64 = 60 * 1000;
pub const PASSKEY_EXPIRES_MAX_MS: i64 = 10 * 60 * 1000;

/// The most passkeys one person has (area 8, "Passkeys").
pub const PASSKEY_LIMIT: i64 = 20;

/// What the options routes answer with, as the API record names them.
pub const PASSKEY_CREATION_OPTIONS: &str = "PasskeyCreationOptions";
pub const PASSKEY_REQUEST_OPTIONS: &str = "PasskeyRequestOptions";

/// A passkey as its holder sees it: `id`, `name`, `registered_at` and
/// `last_used_at`, never its key or credential ID.
pub const PASSKEY_VIEW: &str = "PasskeyView";

/// The segment a route's `confirm:` adds after its path for the route the
/// runtime answers with the options for a confirmation (area 8, "Confirm
/// one request with a passkey"): `<path>/confirmation`.
pub const CONFIRMATION_SEGMENT: &str = "confirmation";

/// The method a route's `…/confirmation` is asked with: the route's own,
/// so a client sends the same request there first, and two routes at one
/// path each have theirs; a `GET`'s is a `POST`, since asking keeps a
/// challenge.
pub fn confirmation_method(method: crate::HttpMethod) -> crate::HttpMethod {
    match method {
        crate::HttpMethod::Get => crate::HttpMethod::Post,
        other => other,
    }
}

/// The header a confirmed request carries the device's answer in: the
/// JSON WebAuthn's `toJSON()` writes, in base64.
pub const CONFIRMATION_HEADER: &str = "X-Jadpo-Confirmation";

/// How long a confirmation's challenge lasts: two minutes, whatever
/// `passkey:`'s `expires_after:` says (area 8).
pub const CONFIRMATION_EXPIRES_MS: i64 = 2 * 60 * 1000;

/// What a route's `confirm:` reports when the request isn't confirmed
/// (area 8): 403, and nothing runs.
pub const CONFIRMATION_REQUIRED: &str = "confirmation_required";

/// What `passkey:` generates and how the runtime answers it (area 8,
/// "Passkeys").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PasskeyPlan {
    /// `path:`'s segments.
    pub path: Vec<String>,
    /// How long a challenge lasts, in milliseconds.
    pub expires_after_ms: i64,
    /// A passkey found by its credential ID with its user's record, `$1`
    /// the credential ID and `$2` the time now: the passkey's `id`, its
    /// `WebAuthnCredential` JSON and the encoding that JSON was written in,
    /// its user handle, the user's `id` and subject, and whether the
    /// user's `active:` holds. None when no passkey has it or its user
    /// isn't visible.
    pub lookup: String,
    /// `WebAuthnCredential`'s number in the plan's JSON table, whose codec
    /// writes and reads a passkey as the contract's JSON (chunk 5.9).
    pub credential: u32,
    /// The user's address, the field `magic_link:`'s `address:` names,
    /// `$1` the user's `id` and `$2` the time now: what the person's
    /// device lists a new passkey under (chunk 5.5z2). `None` without
    /// magic links, when the subject is listed instead.
    pub address: Option<String>,
    /// The SHA-256 of each certificate the application's Android app is
    /// signed with, `14:6D:…`, which a passkey's answer there names in place
    /// of the site. Empty when the app can't sign in with one.
    pub app_certificates: Vec<String>,
}

/// The routes `sign_in: { magic_link: }` generates (area 8, "Magic
/// links"), each under its `path:`, each open to anyone.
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
pub enum MagicLinkStep {
    /// `POST <path>`: an address asks for a link and a code.
    Request,
    /// `POST <path>/confirm`: a link's token, or an address and its code,
    /// which starts a browser session.
    Confirm,
    /// `POST <path>/redeem`: an address and its code, traded for an API
    /// token; only with `api_token:`.
    Redeem,
}

impl MagicLinkStep {
    pub const ALL: [MagicLinkStep; 3] = [
        MagicLinkStep::Request,
        MagicLinkStep::Confirm,
        MagicLinkStep::Redeem,
    ];

    pub fn method(self) -> crate::HttpMethod {
        crate::HttpMethod::Post
    }

    /// Its segments after `path:`.
    pub fn tail(self) -> &'static [&'static str] {
        match self {
            MagicLinkStep::Request => &[],
            MagicLinkStep::Confirm => &["confirm"],
            MagicLinkStep::Redeem => &["redeem"],
        }
    }

    /// Anyone may call each: the person isn't signed in yet.
    pub fn authentication(self) -> Authentication {
        Authentication::Public
    }

    /// A request is accepted whether or not an account has the address.
    pub fn status(self) -> crate::SuccessStatus {
        match self {
            MagicLinkStep::Request => crate::SuccessStatus::Accepted,
            _ => crate::SuccessStatus::Ok,
        }
    }

    /// What `jadpo routes` and the API record say it runs: `magic link
    /// request`.
    pub fn label(self) -> &'static str {
        match self {
            MagicLinkStep::Request => "magic link request",
            MagicLinkStep::Confirm => "magic link confirmation",
            MagicLinkStep::Redeem => "magic link redemption",
        }
    }

    /// What it reads from the body, by the name the API record gives it.
    pub fn input(self) -> &'static str {
        match self {
            MagicLinkStep::Request => MAGIC_LINK_ASK,
            MagicLinkStep::Confirm => MAGIC_LINK_CONFIRMATION,
            MagicLinkStep::Redeem => MAGIC_LINK_CODE,
        }
    }

    /// What it answers with, by the name the API record gives it.
    pub fn output(self) -> Option<&'static str> {
        match self {
            MagicLinkStep::Request => None,
            MagicLinkStep::Confirm => Some(MAGIC_LINK_CONFIRMED),
            MagicLinkStep::Redeem => Some(MAGIC_LINK_TOKEN),
        }
    }

    /// Its full path's segments under `path`.
    pub fn segments(self, path: &[String]) -> Vec<String> {
        path.iter()
            .cloned()
            .chain(self.tail().iter().map(|text| text.to_string()))
            .collect()
    }
}

/// The routes each sign-in provider generates (area 8, "Providers";
/// chunk A7b), under `/auth/<name>`.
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
pub enum ProviderStep {
    /// `POST /auth/<name>/start`: the provider's sign-in address, and the
    /// cookie binding the sign-in to the browser.
    Start,
    /// `GET /auth/<name>/callback`: where the provider sends the browser
    /// back, which starts a browser session.
    Callback,
}

impl ProviderStep {
    pub const ALL: [ProviderStep; 2] = [ProviderStep::Start, ProviderStep::Callback];

    pub fn method(self) -> crate::HttpMethod {
        match self {
            ProviderStep::Start => crate::HttpMethod::Post,
            ProviderStep::Callback => crate::HttpMethod::Get,
        }
    }

    /// Its full path's segments for the provider `name`.
    pub fn segments(self, name: &str) -> Vec<String> {
        let tail = match self {
            ProviderStep::Start => "start",
            ProviderStep::Callback => "callback",
        };
        vec!["auth".to_string(), name.to_string(), tail.to_string()]
    }

    /// Either is open to anyone: the binding cookie is what ties them.
    pub fn authentication(self) -> Authentication {
        Authentication::Public
    }

    /// The status a route plan records; the callback answers `303`
    /// ([`ProviderStep::code`]), which no route of the app's can.
    pub fn status(self) -> crate::SuccessStatus {
        crate::SuccessStatus::Ok
    }

    /// The status it answers with when it succeeds: `200`, or the
    /// callback's `303` to where the person goes next.
    pub fn code(self) -> u16 {
        match self {
            ProviderStep::Start => 200,
            ProviderStep::Callback => 303,
        }
    }

    /// What `jadpo routes` and the API record say it runs: `provider
    /// sign-in start`.
    pub fn label(self) -> &'static str {
        match self {
            ProviderStep::Start => "provider sign-in start",
            ProviderStep::Callback => "provider sign-in callback",
        }
    }
}

/// What `POST /auth/<name>/start` takes and answers with, by the names
/// the API record and OpenAPI give them (chunk A7b).
pub const PROVIDER_START: &str = "ProviderSignInStart";
pub const PROVIDER_ADDRESS: &str = "ProviderSignInAddress";

/// The failure a provider's sign-in comes back with when it expired, was
/// used, came back to another browser, or the provider refused it or sent
/// an ID token that doesn't check (area 8, "Providers"; chunk A7b).
pub const PROVIDER_FAILED: &str = "sign_in_provider_failed";

/// The sign-in providers `sign_in: { providers: }` names (area 8,
/// "Providers"; chunk A7b), and how a provider account finds its user.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ProvidersPlan {
    pub providers: Vec<ProviderPlan>,
    /// The user a provider account signs in, through its link only: the
    /// lookup is given each subject part as `NULL` of the user's
    /// `subject_sql`, so no subject field matches.
    pub first_sign_in: FirstSignInPlan,
}

/// How a sign-in provider signs people in (area 8, "Providers").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum ProviderDriver {
    /// OpenID Connect, its addresses from the issuer's discovery document
    /// and the person from its ID token (chunk A7b).
    Oidc,
    /// GitHub: OAuth 2.0 at GitHub's own fixed addresses, and the person
    /// from its API's `/user` and `/user/emails` (chunk N1).
    Github,
}

/// GitHub's addresses (chunk N1): where the browser signs in, where the
/// code is exchanged, and the API's account and addresses.
pub const GITHUB_AUTHORIZE: &str = "https://github.com/login/oauth/authorize";
pub const GITHUB_TOKEN: &str = "https://github.com/login/oauth/access_token";
pub const GITHUB_USER: &str = "https://api.github.com/user";
pub const GITHUB_EMAILS: &str = "https://api.github.com/user/emails";

/// One sign-in provider, a connection on `Driver.oidc` or `Driver.github`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ProviderPlan {
    /// The connection's name: its routes' segment and its `SignInMethod`.
    pub name: String,
    /// Its place in `SignInMethod`, after the language's own.
    pub ordinal: u32,
    /// Its driver.
    pub driver: ProviderDriver,
    /// The settings its issuer (`Url`, OpenID Connect only), client ID
    /// (`Text`) and client secret (a secret) are read from, by name.
    pub issuer: Option<String>,
    pub client_id: String,
    pub client_secret: String,
    /// The `Text` setting its `organisation:` is read from, by name: the
    /// company whose accounts alone it signs in (area 8, "Company
    /// accounts"; chunk A10).
    pub organisation: Option<String>,
    /// How long a session it starts lasts, in milliseconds: a day when a
    /// role's requirement names it (area 9, "Roles that need a way in"),
    /// else [`SESSION_LIFETIME_MS`].
    pub session_ms: i64,
    /// Whether its sign-in asks for the ID token's `amr`, through the
    /// `claims` parameter, because a role's requirement it can meet needs
    /// a second factor.
    pub asks_amr: bool,
}

/// The ID token claim that names the company an account belongs to, for
/// the provider whose exact issuer is `issuer` (area 8, "Company
/// accounts"; chunk A10): Google's `hd` for `https://accounts.google.com`,
/// Microsoft's `tid` for `https://login.microsoftonline.com/<tenant>/v2.0`;
/// `None` for a provider whose tokens name none.
pub fn organisation_claim(issuer: &str) -> Option<&'static str> {
    if issuer == "https://accounts.google.com" {
        return Some("hd");
    }
    let tenant = issuer
        .strip_prefix("https://login.microsoftonline.com/")?
        .strip_suffix("/v2.0")?;
    (!tenant.is_empty() && !tenant.contains('/')).then_some("tid")
}

/// How long a session lasts when a role's requirement names the
/// provider it was started through: a day (chunk A10), so a person the
/// company's provider stops signing in loses the role within one.
pub const REQUIRED_PROVIDER_SESSION_MS: i64 = 24 * 60 * 60 * 1000;

/// Where `magic_link:`'s routes go unless its `path:` says otherwise.
pub const MAGIC_LINK_PATH: [&str; 2] = ["auth", "magic-link"];

/// What the magic-link routes read and answer with, as the API record
/// names them.
pub const MAGIC_LINK_ASK: &str = "MagicLinkAsk";
pub const MAGIC_LINK_CONFIRMATION: &str = "MagicLinkConfirmation";
pub const MAGIC_LINK_CODE: &str = "MagicLinkCode";
pub const MAGIC_LINK_CONFIRMED: &str = "MagicLinkConfirmed";
pub const MAGIC_LINK_TOKEN: &str = "MagicLinkToken";

/// `magic_link:`'s defaults (area 8, "Magic links"), and the furthest
/// each may be loosened without an acceptance.
pub const MAGIC_LINK_EXPIRES_MS: i64 = 15 * 60 * 1000;
pub const MAGIC_LINK_EXPIRES_MAX_MS: i64 = 60 * 60 * 1000;
pub const MAGIC_LINK_CODE_ATTEMPTS: u32 = 5;
pub const MAGIC_LINK_CODE_ATTEMPTS_MAX: u32 = 10;
pub const MAGIC_LINK_CODES_PER_HOUR: u32 = 10;
pub const MAGIC_LINK_FAILED_CODES_PER_DAY: u32 = 20;
pub const MAGIC_LINK_FAILED_CODES_PER_DAY_MAX: u32 = 50;
pub const MAGIC_LINK_RESEND_AFTER_MS: i64 = 60 * 1000;

/// The longest `return_to` a request may give, in bytes.
pub const RETURN_TO_MAX: usize = 2048;

/// What `magic_link:` generates and how the runtime answers it (area 8,
/// "Magic links").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MagicLinkPlan {
    /// `path:`'s segments.
    pub path: Vec<String>,
    /// `link:`, the frontend path the email's link opens: `/sign-in/confirm`.
    pub link: String,
    /// How long a link and its code last, in milliseconds.
    pub expires_after_ms: i64,
    /// Wrong guesses that end a code.
    pub code_attempts: u32,
    /// Sends to one address in an hour.
    pub codes_per_hour: u32,
    /// Wrong guesses for one address in a UTC day before codes stop.
    pub failed_codes_per_day: u32,
    /// The least time between two sends to one address, in milliseconds.
    pub resend_after_ms: i64,
    /// Whether a link works only in the browser that asked for it.
    pub same_browser: bool,
    /// The user found by the address, `$1` the address as stored and `$2`
    /// the time now: the user's `id`, and whether its `active:` holds.
    /// None when no visible user has it.
    pub lookup: String,
    /// The same, `$1` the user's `id`: the user `on_first_sign_in:`'s
    /// action gave.
    pub lookup_id: String,
    /// `on_first_sign_in:`'s action, by callable number: run for an
    /// address no user has.
    pub first_sign_in: Option<u32>,
}

/// `privacy:`'s data requests, as the runtime answers them (area 15).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PrivacyPlan {
    /// The store its tables are in: the user entity's.
    pub store: String,
    /// `self_service: { link: }`: the page an address check opens.
    pub link: String,
    /// `self_service: { cancel_link: }`: the page a cancel link opens.
    pub cancel_link: String,
    /// A person's `id` by the address `$1`, `$2` the time now: their
    /// `id` and `active:`'s result, as a magic link's lookup gives them.
    pub lookup: Option<String>,
    /// The user with `id` `$1`, `$2` the time now, read the same way.
    pub lookup_id: Option<String>,
    /// Who may call `privacy.create_request` (`None` when no line grants
    /// it).
    pub create_request: Option<crate::policy::Gate>,
    /// `erasures: { cooling_off: }`, in milliseconds.
    pub cooling_off_ms: i64,
    /// The locales a request's language is chosen from.
    pub locales: crate::LocalePlan,
}

/// The built-in `FirstSignIn` (area 8, "A person the app has not seen"):
/// what `on_first_sign_in:`'s action is given.
pub const FIRST_SIGN_IN: &str = "FirstSignIn";

/// The built-in events every sign-in publishes (area 8, "Events"; chunk
/// 7.3b4), which only the runtime emits: a session or API token started
/// (`SignedIn`), a link, code or first sign-in refused (`SignInRefused`),
/// and an address past `failed_codes_per_day:` (`SignInCodesDisabled`).
/// None carries an address, a link, a code or a token.
pub const SIGNED_IN: &str = "SignedIn";
pub const SIGN_IN_REFUSED: &str = "SignInRefused";
pub const SIGN_IN_CODES_DISABLED: &str = "SignInCodesDisabled";
/// A person registered a passkey (`PasskeyAdded`) or removed one of
/// theirs (`PasskeyRemoved`; chunk 5.5z2): the user's `id` and the
/// passkey's, never its credential ID or key.
pub const PASSKEY_ADDED: &str = "PasskeyAdded";
pub const PASSKEY_REMOVED: &str = "PasskeyRemoved";
/// A grant its provider no longer honours was ended (area 11, "Calling
/// with a grant"; chunk K12b): its connection's name and its owner's `id`,
/// never a token.
pub const GRANT_REVOKED: &str = "GrantRevoked";
pub const SIGN_IN_EVENTS: [&str; 11] = [
    SIGNED_IN,
    SIGN_IN_REFUSED,
    SIGN_IN_CODES_DISABLED,
    PASSKEY_ADDED,
    PASSKEY_REMOVED,
    PRIVACY_REQUEST_RECEIVED,
    PRIVACY_ERASURE_SCHEDULED,
    PRIVACY_EXPORT_READY,
    PRIVACY_ERASURE_COMPLETED,
    PRIVACY_REQUEST_OVERDUE,
    GRANT_REVOKED,
];

/// The identity key the outbox keeps the built-in sign-in event `name`
/// under, and its subscribers listen for: `jadpo.SignedIn`.
pub fn sign_in_event_key(name: &str) -> Option<&'static str> {
    match name {
        SIGNED_IN => Some("jadpo.SignedIn"),
        SIGN_IN_REFUSED => Some("jadpo.SignInRefused"),
        SIGN_IN_CODES_DISABLED => Some("jadpo.SignInCodesDisabled"),
        PASSKEY_ADDED => Some("jadpo.PasskeyAdded"),
        PASSKEY_REMOVED => Some("jadpo.PasskeyRemoved"),
        PRIVACY_REQUEST_RECEIVED => Some("jadpo.PrivacyRequestReceived"),
        PRIVACY_ERASURE_SCHEDULED => Some("jadpo.PrivacyErasureScheduled"),
        PRIVACY_EXPORT_READY => Some("jadpo.PrivacyExportReady"),
        PRIVACY_ERASURE_COMPLETED => Some("jadpo.PrivacyErasureCompleted"),
        PRIVACY_REQUEST_OVERDUE => Some("jadpo.PrivacyRequestOverdue"),
        GRANT_REVOKED => Some("jadpo.GrantRevoked"),
        _ => None,
    }
}

/// Whether the built-in event `name` is a passkey's own, which only
/// `passkey:` publishes, rather than one every way in publishes.
pub fn passkey_event(name: &str) -> bool {
    matches!(name, PASSKEY_ADDED | PASSKEY_REMOVED)
}

/// Whether the built-in event `name` is a grant's own, which only a
/// connection whose credential is an OAuth grant publishes.
pub fn grant_event(name: &str) -> bool {
    name == GRANT_REVOKED
}

/// Whether the built-in event `name` is a data request's own, which only
/// `privacy:` publishes.
pub fn privacy_event(name: &str) -> bool {
    matches!(
        name,
        PRIVACY_REQUEST_RECEIVED
            | PRIVACY_ERASURE_SCHEDULED
            | PRIVACY_EXPORT_READY
            | PRIVACY_ERASURE_COMPLETED
            | PRIVACY_REQUEST_OVERDUE
    )
}

/// What publishes the built-in event `name`, for a message: `signing in`,
/// `adding a passkey` or `removing a passkey`.
pub fn published_by(name: &str) -> &'static str {
    match name {
        PASSKEY_ADDED => "adding a passkey",
        PASSKEY_REMOVED => "removing a passkey",
        PRIVACY_REQUEST_RECEIVED => "a data request",
        PRIVACY_ERASURE_SCHEDULED => "a data request for erasure",
        PRIVACY_EXPORT_READY => "an export made for a data request",
        PRIVACY_ERASURE_COMPLETED => "an erasure every provider has confirmed",
        PRIVACY_REQUEST_OVERDUE => "a data request past its deadline",
        GRANT_REVOKED => "a grant its provider no longer honours",
        _ => "signing in",
    }
}

/// The fields, in order, of the built-in objects a test, fixture or seed
/// may build to call an action directly (chunk 7.3b4): `FirstSignIn`,
/// which `on_first_sign_in:`'s action is given, and the sign-in events,
/// which a subscriber's action is given; and the inputs a route test
/// sends the generated magic-link routes. Only the runtime makes them
/// anywhere else.
pub fn test_built_fields(name: &str) -> Option<&'static [&'static str]> {
    match name {
        FIRST_SIGN_IN => Some(&["method", "address", "address_verified", "subject", "name"]),
        // How a socket ended, which `closed:`'s action is given (area 7).
        SOCKET_CLOSE => Some(&["code", "reason"]),
        SIGNED_IN => Some(&["user_id", "method", "first_time"]),
        SIGN_IN_REFUSED => Some(&["method", "reason", "user_id"]),
        SIGN_IN_CODES_DISABLED => Some(&["user_id", "until"]),
        PASSKEY_ADDED | PASSKEY_REMOVED => Some(&["user_id", "passkey_id"]),
        // A data request's events, and what a route test sends and is
        // answered by the generated privacy routes (area 15).
        PRIVACY_REQUEST_RECEIVED => Some(&["request_id", "user_id", "kind", "source", "deadline"]),
        PRIVACY_ERASURE_SCHEDULED => Some(&["request_id", "user_id", "erases_at", "cancel_link"]),
        PRIVACY_EXPORT_READY => Some(&["request_id", "user_id", "download_link", "expires_at"]),
        PRIVACY_ERASURE_COMPLETED => Some(&["request_id", "user_id", "completed_at"]),
        PRIVACY_REQUEST_OVERDUE => Some(&["request_id", "user_id", "kind", "deadline"]),
        GRANT_REVOKED => Some(&["connection", "owner_id"]),
        PRIVACY_ASK => Some(&["address", "locale"]),
        PRIVACY_CONFIRMATION => Some(&["token", "kind"]),
        PRIVACY_CANCELLATION => Some(&["token"]),
        PRIVACY_DOWNLOAD => Some(&["token"]),
        // What a route test sends a bulk email's unsubscribe (area 16,
        // "Bulk mail"; chunk L2e).
        crate::email::EMAIL_UNSUBSCRIBE => Some(&["token"]),
        // What a route test sends the generated magic-link routes (area 8,
        // "In development and tests").
        MAGIC_LINK_ASK => Some(&["address", "return_to", "locale"]),
        MAGIC_LINK_CONFIRMATION => Some(&["token", "address", "code"]),
        MAGIC_LINK_CODE => Some(&["address", "code"]),
        // What a test's provider says about the person (chunk A7b).
        TEST_ACCOUNT => Some(&[
            "subject",
            "email",
            "email_verified",
            "name",
            "organisation",
            "strength",
        ]),
        _ => None,
    }
}

/// Whether `name` is the input of a generated magic-link route, which a
/// route test builds to call it (area 8, "In development and tests"):
/// its fields that may be `none` may be left out, as a request's body
/// may leave them out.
pub fn magic_link_input(name: &str) -> bool {
    matches!(
        name,
        MAGIC_LINK_ASK
            | MAGIC_LINK_CONFIRMATION
            | MAGIC_LINK_CODE
            | PRIVACY_ASK
            | PRIVACY_CONFIRMATION
            | PRIVACY_CANCELLATION
            | PRIVACY_DOWNLOAD
            | crate::email::EMAIL_UNSUBSCRIBE
    )
}

/// The built-in sign-in event whose identity key is `key`.
pub fn sign_in_event_named(key: &str) -> Option<&'static str> {
    SIGN_IN_EVENTS
        .into_iter()
        .find(|name| sign_in_event_key(name) == Some(key))
}

/// The namespace of magic links' generated operations (area 8, "Writing
/// the routes yourself").
pub const MAGIC_LINKS: &str = "magic_links";

/// The namespace of `privacy:`'s generated operations (area 15,
/// "Changing the routes").
pub const PRIVACY: &str = "privacy";

/// The namespace only route tests call (area 8, "In development and
/// tests"; chunk 5.5z2): a software authenticator driving the generated
/// passkey routes, `test_passkeys.register`, `.sign_in` and `.confirm`.
pub const TEST_PASSKEYS: &str = "test_passkeys";

/// The namespace a route test signs in through a provider with (area 8,
/// "Providers"; chunk A7b), and what it says about the person.
pub const TEST_PROVIDERS: &str = "test_providers";
pub const TEST_ACCOUNT: &str = "TestAccount";

/// The namespace an application's own consent page calls (area 8,
/// "Acting as an OAuth provider").
pub const OAUTH: &str = "oauth";

/// The built-in name whose operations keep OAuth client applications.
pub const OAUTH_CLIENT: &str = "OAuthClient";

/// The `TestAccount` fields a test may leave out (chunk A10): the company
/// the account belongs to and how strongly it signed in, `none` when left
/// out.
pub const TEST_ACCOUNT_OPTIONAL: [&str; 2] = ["organisation", "strength"];

/// The device holding a passkey `test_passkeys.register` added: only a
/// test holds one, and nothing reads its parts.
pub const TEST_PASSKEY: &str = "TestPasskey";

/// The built-in `MagicLinkRedeemed`: what `magic_links.redeem` and
/// `.redeem_code` give, the user's `id` (`user_id`) and the path the
/// person asked to go back to (`return_to`, `/` unless they gave one).
pub const MAGIC_LINK_REDEEMED: &str = "MagicLinkRedeemed";

/// What one argument of the call is made from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum ArgRoot {
    /// A placeholder, by its place among the path's placeholders.
    Param(u32),
    Input,
    /// The signed-in caller, `current_principal` (area 8); a variant the
    /// route selects is the route's [`RoutePlan::caller`].
    Caller,
    /// A socket's own id, `socket_id`, which its `opened:` and `closed:`
    /// read (area 7, "When a socket opens and closes").
    SocketId,
    /// How a socket ended, `close`, which its `closed:` reads.
    Close,
    /// `flags.<name>`, by the flag's number in the plan's flags: its value
    /// worked out for the caller (area 16, "Feature flags"; chunk B9).
    Flag(u32),
}

/// Whether a route needs a signed-in caller (area 8, "Routes: signed in
/// by default").
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Authentication {
    /// Every route's unless it says otherwise.
    #[default]
    Required,
    /// `RouteAuthentication.none`: no credential is read.
    Public,
    /// `RouteAuthentication.fresh`: the caller's record is read now, even
    /// with a revocation delay.
    Fresh,
}

impl Authentication {
    /// Whether a caller must be signed in.
    pub fn needs_caller(self) -> bool {
        !matches!(self, Authentication::Public)
    }
}

/// The two kinds of caller (area 8, "The principal").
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
pub enum PrincipalKind {
    /// A person.
    User,
    /// Another system.
    Service,
}

impl PrincipalKind {
    /// As code selects it: `current_principal.user`.
    pub fn name(self) -> &'static str {
        match self {
            PrincipalKind::User => "user",
            PrincipalKind::Service => "service",
        }
    }

    pub fn from_name(name: &str) -> Option<PrincipalKind> {
        match name {
            "user" => Some(PrincipalKind::User),
            "service" => Some(PrincipalKind::Service),
            _ => None,
        }
    }

    /// The caller value's type name: `Principal.user`.
    pub fn type_name(self) -> &'static str {
        match self {
            PrincipalKind::User => "Principal.user",
            PrincipalKind::Service => "Principal.service",
        }
    }
}

/// What an action does with sessions, API tokens and service keys (area
/// 8): the operations the compiler generates in the `sessions` namespace
/// and on the principal's service entity; and with the addresses customers
/// register for outgoing webhooks (area 16; chunk C1b), the operations it
/// generates on the entity whose `webhooks:` section lists events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SessionOp {
    /// `sessions.start(user_id)`.
    Start,
    /// `sessions.end()`.
    End,
    /// `sessions.issue_token(user_id)`: an `ApiToken`, shown once.
    IssueToken,
    /// `sessions.tokens(user_id)`: the user's live tokens.
    Tokens,
    /// `sessions.revoke_token(token_id)`.
    RevokeToken,
    /// `sessions.browser_sessions(user_id)` (chunk 10.13): the user's live
    /// browser sessions.
    BrowserSessions,
    /// `sessions.revoke_browser_session(session_id)`.
    RevokeBrowserSession,
    /// `Service.issue_key(service_id, expires_at)`: a `ServiceKey`, shown
    /// once.
    IssueKey,
    /// `Service.keys(service_id)`: the service's live keys.
    Keys,
    /// `Service.revoke_key(key_id)`.
    RevokeKey,
    /// `Customer.register_webhook(customer_id, url)` (area 16, "Outgoing
    /// webhooks"; chunk C1b): keeps an address the customer's record
    /// receives its events at, and gives its `WebhookSecret`, shown once.
    RegisterWebhook,
    /// `Customer.webhooks(customer_id)`: the record's addresses, as
    /// `RegisteredWebhook`s, never their secrets.
    Webhooks,
    /// `Customer.remove_webhook(webhook_id)`.
    RemoveWebhook,
    /// `magic_links.request(address, locale, return_to)` (area 8, "Writing
    /// the routes yourself"; chunk 7.3b3): asks for a link and a code, as
    /// `POST /auth/magic-link` does.
    MagicLinkRequest,
    /// `magic_links.redeem(token)`: uses a link's token, giving a
    /// `MagicLinkRedeemed`.
    MagicLinkRedeem,
    /// `magic_links.redeem_code(address, code)`: the same for a code.
    MagicLinkRedeemCode,
    /// `privacy.request(address, locale)` (area 15, "Changing the routes"):
    /// asks for an address-check email, as `POST <path>/requests` does.
    PrivacyRequest,
    /// `privacy.confirm(token, kind)`: uses a checked address's link and
    /// makes the request, giving a `PrivacyRequestAccepted`.
    PrivacyConfirm,
    /// `privacy.cancel(token)`: cancels the erasure its cancel link names.
    PrivacyCancel,
    /// `privacy.download(token)`: the export an export's link names, used
    /// up as it is given, as a `PersonalDataExport`.
    PrivacyDownload,
    /// `privacy.create_request(user_id, kind, identity_check)` (area 15,
    /// "Made by staff"): granted in policy, a request made for someone
    /// staff have identified, giving a `PrivacyRequestAccepted`.
    PrivacyCreateRequest,
    /// `test_passkeys.register(user, name)` (area 8, "In development and
    /// tests"; chunk 5.5z2): only a test calls it, adding a passkey on a
    /// software authenticator through the generated routes, signed in as
    /// `as:` signs in, and giving the `TestPasskey` that holds it.
    TestPasskeyRegister,
    /// `test_passkeys.sign_in(passkey)`: signs in with it through the two
    /// sign-in routes, giving the second's `Response`.
    TestPasskeySignIn,
    /// `test_passkeys.confirm(passkey)` (area 8, "Confirm one request with
    /// a passkey"): the next request a route test makes to a route with
    /// `confirm:` is confirmed with it, through the route's generated
    /// `…/confirmation`.
    TestPasskeyConfirm,
    /// `test_providers.sign_in(method, account)` (area 8, "Providers";
    /// chunk A7b): only a test calls it, signing `account` in through the
    /// provider's two routes with the local issuer as the provider, and
    /// giving the callback's `Response`.
    TestProviderSignIn,
    /// `oauth.request(request_id)` (area 8, "Acting as an OAuth
    /// provider"): what a client's authorization request asks, for the
    /// app's own consent page, as an `OAuthRequest`.
    OAuthRequest,
    /// `oauth.approve(request_id, user)`: the request approved by the
    /// signed-in person, giving the `OAuthRedirect` carrying its code.
    OAuthApprove,
    /// `oauth.deny(request_id)`: the request refused, giving the
    /// `OAuthRedirect` carrying `error=access_denied`.
    OAuthDeny,
    /// `OAuthClient.register(name, redirect_uris, confidential)`: keeps a
    /// client application, giving a `RegisteredClient` with its secret,
    /// shown once, for a confidential one.
    RegisterClient,
    /// `OAuthClient.list()`: the registered clients, as `IssuedClient`s,
    /// never a secret.
    Clients,
    /// `OAuthClient.revoke(client_id)`: removes a client and ends its
    /// tokens.
    RevokeClient,
    /// `OAuthClient.register(name, redirect_uris, confidential, service:)`:
    /// keeps a confidential client tied to a service record, which its
    /// `client_credentials` tokens act as (area 8, "Client credentials"),
    /// for a service the caller may update.
    RegisterServiceClient,
}

impl SessionOp {
    pub const ALL: [SessionOp; 32] = [
        SessionOp::Start,
        SessionOp::End,
        SessionOp::IssueToken,
        SessionOp::Tokens,
        SessionOp::RevokeToken,
        SessionOp::BrowserSessions,
        SessionOp::RevokeBrowserSession,
        SessionOp::IssueKey,
        SessionOp::Keys,
        SessionOp::RevokeKey,
        SessionOp::RegisterWebhook,
        SessionOp::Webhooks,
        SessionOp::RemoveWebhook,
        SessionOp::MagicLinkRequest,
        SessionOp::MagicLinkRedeem,
        SessionOp::MagicLinkRedeemCode,
        SessionOp::PrivacyRequest,
        SessionOp::PrivacyConfirm,
        SessionOp::PrivacyCancel,
        SessionOp::PrivacyDownload,
        SessionOp::PrivacyCreateRequest,
        SessionOp::TestPasskeyRegister,
        SessionOp::TestPasskeySignIn,
        SessionOp::TestPasskeyConfirm,
        SessionOp::TestProviderSignIn,
        SessionOp::OAuthRequest,
        SessionOp::OAuthApprove,
        SessionOp::OAuthDeny,
        SessionOp::RegisterClient,
        SessionOp::Clients,
        SessionOp::RevokeClient,
        SessionOp::RegisterServiceClient,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SessionOp::Start => "start",
            SessionOp::End => "end",
            SessionOp::IssueToken => "issue_token",
            SessionOp::Tokens => "tokens",
            SessionOp::RevokeToken => "revoke_token",
            SessionOp::BrowserSessions => "browser_sessions",
            SessionOp::RevokeBrowserSession => "revoke_browser_session",
            SessionOp::IssueKey => "issue_key",
            SessionOp::Keys => "keys",
            SessionOp::RevokeKey => "revoke_key",
            SessionOp::RegisterWebhook => "register_webhook",
            SessionOp::Webhooks => "webhooks",
            SessionOp::RemoveWebhook => "remove_webhook",
            SessionOp::MagicLinkRequest => "request",
            SessionOp::MagicLinkRedeem => "redeem",
            SessionOp::MagicLinkRedeemCode => "redeem_code",
            SessionOp::PrivacyRequest => "request",
            SessionOp::PrivacyConfirm => "confirm",
            SessionOp::PrivacyCancel => "cancel",
            SessionOp::PrivacyDownload => "download",
            SessionOp::PrivacyCreateRequest => "create_request",
            SessionOp::TestPasskeyRegister => "register",
            SessionOp::TestPasskeySignIn | SessionOp::TestProviderSignIn => "sign_in",
            SessionOp::TestPasskeyConfirm => "confirm",
            SessionOp::OAuthRequest => "request",
            SessionOp::OAuthApprove => "approve",
            SessionOp::OAuthDeny => "deny",
            SessionOp::RegisterClient | SessionOp::RegisterServiceClient => "register",
            SessionOp::Clients => "list",
            SessionOp::RevokeClient => "revoke",
        }
    }

    /// The namespace it is called through: `sessions`, `magic_links`, or
    /// none for the service entity's.
    pub fn namespace(self) -> Option<&'static str> {
        if self.on_service() || self.on_webhooks() || self.on_clients() {
            None
        } else if self.oauth() {
            Some(OAUTH)
        } else if self.magic_link() {
            Some(MAGIC_LINKS)
        } else if self.privacy() {
            Some(PRIVACY)
        } else if self.test_passkey() {
            Some(TEST_PASSKEYS)
        } else if self == SessionOp::TestProviderSignIn {
            Some(TEST_PROVIDERS)
        } else {
            Some("sessions")
        }
    }

    /// The operation `sessions.<name>` names.
    pub fn from_name(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.namespace() == Some("sessions") && op.name() == name)
    }

    /// The operation `magic_links.<name>` names.
    pub fn magic_link_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.magic_link() && op.name() == name)
    }

    /// Whether it is one of magic links' generated operations, which the
    /// application's own routes call with `generate_routes: false`.
    pub fn magic_link(self) -> bool {
        matches!(
            self,
            SessionOp::MagicLinkRequest
                | SessionOp::MagicLinkRedeem
                | SessionOp::MagicLinkRedeemCode
        )
    }

    /// The operation `privacy.<name>` names.
    pub fn privacy_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.privacy() && op.name() == name)
    }

    /// Whether it is one of `privacy:`'s generated operations (area 15).
    pub fn privacy(self) -> bool {
        matches!(
            self,
            SessionOp::PrivacyRequest
                | SessionOp::PrivacyConfirm
                | SessionOp::PrivacyCancel
                | SessionOp::PrivacyDownload
                | SessionOp::PrivacyCreateRequest
        )
    }

    /// The operation `test_passkeys.<name>` names.
    pub fn test_passkey_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.test_passkey() && op.name() == name)
    }

    /// Whether it is one of `test_passkeys`' operations, which only route
    /// tests call.
    pub fn test_passkey(self) -> bool {
        matches!(
            self,
            SessionOp::TestPasskeyRegister
                | SessionOp::TestPasskeySignIn
                | SessionOp::TestPasskeyConfirm
        )
    }

    /// The operation `oauth.<name>` names (area 8, "Acting as an OAuth
    /// provider").
    pub fn oauth_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.oauth() && op.name() == name)
    }

    /// Whether it is one of the consent page's `oauth` operations.
    pub fn oauth(self) -> bool {
        matches!(
            self,
            SessionOp::OAuthRequest | SessionOp::OAuthApprove | SessionOp::OAuthDeny
        )
    }

    /// The operation `OAuthClient.<name>` names.
    pub fn client_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.on_clients() && op.name() == name)
    }

    /// Whether it is one of `OAuthClient`'s operations, which keep the
    /// client applications that may ask people for access.
    pub fn on_clients(self) -> bool {
        matches!(
            self,
            SessionOp::RegisterClient
                | SessionOp::Clients
                | SessionOp::RevokeClient
                | SessionOp::RegisterServiceClient
        )
    }

    /// The operation `<Service>.<name>` names on the service entity.
    pub fn key_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.on_service() && op.name() == name)
    }

    /// Whether it is the service entity's (`Service.issue_key`) rather
    /// than the `sessions` namespace's.
    pub fn on_service(self) -> bool {
        matches!(
            self,
            SessionOp::IssueKey | SessionOp::Keys | SessionOp::RevokeKey
        )
    }

    /// The operation `<Customer>.<name>` names on the entity whose
    /// `webhooks:` section lists events (area 16; chunk C1b).
    pub fn webhook_op(name: &str) -> Option<SessionOp> {
        SessionOp::ALL
            .into_iter()
            .find(|op| op.on_webhooks() && op.name() == name)
    }

    /// Whether it is one of the operations on the entity whose records
    /// register addresses for outgoing webhooks.
    pub fn on_webhooks(self) -> bool {
        matches!(
            self,
            SessionOp::RegisterWebhook | SessionOp::Webhooks | SessionOp::RemoveWebhook
        )
    }

    /// Whether it only reads.
    pub fn reads_only(self) -> bool {
        matches!(
            self,
            SessionOp::Tokens
                | SessionOp::BrowserSessions
                | SessionOp::Keys
                | SessionOp::Webhooks
                | SessionOp::Clients
        )
    }

    /// The sign-in method it needs declared.
    pub fn method(self) -> crate::AuthenticationMethod {
        match self {
            // Magic links' operations need `magic_link:`, which signs a
            // browser session in, rather than a method of their own.
            SessionOp::Start
            | SessionOp::End
            | SessionOp::BrowserSessions
            | SessionOp::RevokeBrowserSession
            | SessionOp::MagicLinkRequest
            | SessionOp::MagicLinkRedeem
            | SessionOp::MagicLinkRedeemCode
            | SessionOp::PrivacyRequest
            | SessionOp::PrivacyConfirm
            | SessionOp::PrivacyCancel
            | SessionOp::PrivacyDownload
            | SessionOp::PrivacyCreateRequest
            | SessionOp::TestPasskeyRegister
            | SessionOp::TestPasskeySignIn
            | SessionOp::TestPasskeyConfirm
            | SessionOp::TestProviderSignIn => crate::AuthenticationMethod::BrowserSession,
            // An outgoing webhook's address signs nothing in: these are
            // checked by their entity's `webhooks:`, never by a method.
            SessionOp::RegisterWebhook | SessionOp::Webhooks | SessionOp::RemoveWebhook => {
                crate::AuthenticationMethod::BrowserSession
            }
            SessionOp::IssueToken | SessionOp::Tokens | SessionOp::RevokeToken => {
                crate::AuthenticationMethod::ApiToken
            }
            SessionOp::IssueKey | SessionOp::Keys | SessionOp::RevokeKey => {
                crate::AuthenticationMethod::ServiceKey
            }
            // Acting as an OAuth provider gives `oauth_token`s.
            SessionOp::OAuthRequest
            | SessionOp::OAuthApprove
            | SessionOp::OAuthDeny
            | SessionOp::RegisterClient
            | SessionOp::Clients
            | SessionOp::RevokeClient
            | SessionOp::RegisterServiceClient => crate::AuthenticationMethod::OauthToken,
        }
    }
}

/// What `sessions.tokens` lists, never the token itself: `IssuedToken`.
pub const ISSUED_TOKEN: &str = "IssuedToken";

/// What `Service.keys` lists, never the key itself: `IssuedKey`.
pub const ISSUED_KEY: &str = "IssuedKey";

/// The fields of an `IssuedKey`, in order, and the first of an
/// `IssuedToken`'s.
pub const ISSUED_FIELDS: [(&str, crate::Builtin); 3] = [
    ("id", crate::Builtin::Uuid),
    ("started_at", crate::Builtin::Instant),
    ("ends_at", crate::Builtin::Instant),
];

/// The fields of an `IssuedToken`, in order: an `IssuedKey`'s, then the
/// scope-tokens it was issued narrowed to (chunk 10.13b), a
/// `List<OAuthScope>?` ([`listed_field`]).
pub const ISSUED_TOKEN_FIELDS: [(&str, crate::Builtin); 4] = [
    ("id", crate::Builtin::Uuid),
    ("started_at", crate::Builtin::Instant),
    ("ends_at", crate::Builtin::Instant),
    (ISSUED_SCOPES, crate::Builtin::Text),
];

/// An `IssuedToken`'s scopes (area 8, "API tokens"; chunk 10.13b): the
/// scope-tokens `sessions.issue_token(user_id, scopes:)` narrowed it to,
/// `none` for a token that may do whatever its person may, and for a
/// browser session.
pub const ISSUED_SCOPES: &str = "scopes";

/// Whether field `field` of the built-in object `object` holds an
/// optional list of its built-in type's values, `List<OAuthScope>?`,
/// rather than one value: only an `IssuedToken`'s `scopes`.
pub fn listed_field(object: &str, field: &str) -> bool {
    object == ISSUED_TOKEN && field == ISSUED_SCOPES
}

/// The first problem `json.read`'s `mismatch` found (area 19, "Data
/// formats"): the field's path, list positions as numbers
/// (`lines.2.quantity`), and the rule (`max`), never the value. Only the
/// runtime builds one, for a failure mapped from `mismatch` that declares
/// a field [`DECODE_PROBLEM_FIELD`] of this type.
pub const DECODE_PROBLEM: &str = "DecodeProblem";

/// The name of the failure field that receives a [`DECODE_PROBLEM`].
pub const DECODE_PROBLEM_FIELD: &str = "problem";

/// The fields of a `DecodeProblem`, in order, named as area 7's input
/// problems are: `{ field, rule }`.
pub const DECODE_PROBLEM_FIELDS: [(&str, crate::Builtin); 2] = [
    ("field", crate::Builtin::Text),
    ("rule", crate::Builtin::Text),
];

/// A file's signed link as an API's record lists it.
const FILE_LINK_RECORD_FIELDS: [(&str, crate::Builtin); 4] = [
    ("url", crate::Builtin::Text),
    ("name", crate::Builtin::Text),
    ("size", crate::Builtin::Int),
    ("type", crate::Builtin::Text),
];

/// An upload slot as an API's record lists it.
const UPLOAD_SLOT_RECORD_FIELDS: [(&str, crate::Builtin); 5] = [
    ("url", crate::Builtin::Text),
    ("token", crate::Builtin::Text),
    ("max_size", crate::Builtin::Int),
    ("part_size", crate::Builtin::Int),
    ("parts_url", crate::Builtin::Text),
];

/// The fields of a built-in object type the boundary carries, which the
/// runtime builds and a program only reads: `IssuedToken` and `IssuedKey`
/// (area 8), `DecodeProblem` (area 19), and a file's signed link and an
/// upload slot (area 16).
pub fn builtin_object_fields(name: &str) -> Option<&'static [(&'static str, crate::Builtin)]> {
    match name {
        ISSUED_TOKEN => Some(&ISSUED_TOKEN_FIELDS),
        ISSUED_KEY => Some(&ISSUED_FIELDS),
        DECODE_PROBLEM => Some(&DECODE_PROBLEM_FIELDS),
        crate::files::FILE_LINK => Some(&FILE_LINK_RECORD_FIELDS),
        crate::files::UPLOAD_SLOT => Some(&UPLOAD_SLOT_RECORD_FIELDS),
        crate::outgoing::REGISTERED_WEBHOOK => Some(&crate::outgoing::REGISTERED_FIELDS),
        _ => None,
    }
}

/// What an API token starts with, before its 64 hexadecimal digits.
pub const API_TOKEN_PREFIX: &str = "jadpo_token_";

/// What an Android app's origin starts with, before the SHA-256 of the
/// certificate it is signed with.
pub const ANDROID_ORIGIN: &str = "android:apk-key-hash:";

/// What a service key starts with, before its 64 hexadecimal digits.
pub const SERVICE_KEY_PREFIX: &str = "jadpo_key_";

/// What the token `POST /auth/exchange` gives a service starts with,
/// before its signed part (area 8, chosen in chunk 5.1b).
pub const SERVICE_TOKEN_PREFIX: &str = "jadpo_service_token_";

/// The path of the generated exchange (area 8, "Ways to sign in").
pub const EXCHANGE_PATH: [&str; 2] = ["auth", "exchange"];

/// The last segment of the path each API serves its OpenAPI document at,
/// after its prefix (area 7, "OpenAPI"): `/v1/openapi.json`.
pub const OPENAPI_PATH: &str = "openapi.json";

/// What `POST /auth/exchange` answers with: the token and when it
/// expires.
pub const EXCHANGED_TOKEN: &str = "ExchangedToken";

/// The response header a renewed API token comes back in (area 8, chosen
/// in chunk 5.1b): a client that keeps it signs in without a read until
/// it expires.
pub const TOKEN_HEADER: &str = "x-jadpo-token";

/// How long a browser session lasts from when it starts (area 8, chosen
/// in chunk 4.3): 30 days, after which the caller signs in again.
pub const SESSION_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The header a browser sends its session's CSRF token back in (area 8).
pub const CSRF_HEADER: &str = "x-jadpo-csrf";

/// Who can sign in and how (area 8): the cookie a browser session travels
/// in, which bearer credentials are accepted, and how each kind of caller
/// is looked up.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct IdentityPlan {
    /// The store `jadpo_sessions` lives in: the user entity's, so a
    /// session is read with its user's record.
    pub store: String,
    /// Whether anything signs a caller in; without, the plan only makes
    /// callers from records in tests.
    pub signs_in: bool,
    /// The browser session's cookie, when `browser_session` is declared;
    /// its CSRF token travels in the same name with `_csrf` after it.
    pub cookie: Option<String>,
    /// Whether `api_token` is declared.
    pub api_tokens: bool,
    /// An external provider, checked independently of the revocation delay.
    #[serde(default)]
    pub external_token: Option<ExternalTokenPlan>,
    pub user: Option<PrincipalPlan>,
    pub service: Option<PrincipalPlan>,
    /// The credential statements the owning record's grants limit (area
    /// 9, question 8), each `None` when nothing declares what it needs.
    pub gated: GatedStatements,
    /// `application { revocation_delay: }`, in milliseconds (area 8, "The
    /// application and revocation"): with one, sessions, API tokens and
    /// exchanged service tokens carry a signed part that signs them in
    /// without a read until it expires, at most this long after the
    /// record was last read. `None` checks the record on every request.
    pub revocation_delay_ms: Option<i64>,
    /// The setting each method's `signing_key:` reads (area 10, "Signing
    /// keys"), by method.
    pub signing_keys: Vec<(AuthenticationMethod, String)>,
    /// The setting a browser session's `origin:` reads: a cookie write's
    /// `Origin` must be exactly it. `None` takes the server's own, the one
    /// the `Host` header names.
    pub origin: Option<String>,
    /// `sign_in: { passkey: }` (area 8, "Passkeys"), when declared.
    pub passkeys: Option<PasskeyPlan>,
    /// `sign_in: { magic_link: }` (area 8, "Magic links"), when declared.
    pub magic_links: Option<MagicLinkPlan>,
    /// `application { privacy: }`'s data requests (area 15, "Data
    /// requests"), when its routes are on.
    #[serde(default)]
    pub privacy: Option<PrivacyPlan>,
    /// `sign_in: { providers: }` (area 8, "Providers"; chunk A7b), when
    /// declared.
    #[serde(default)]
    pub providers: Option<ProvidersPlan>,
    /// The connections whose credential is an OAuth grant (area 11, "OAuth
    /// grants"; chunk K12), when any is.
    #[serde(default)]
    pub grants: Option<GrantsPlan>,
    /// `oauth_provider:` (area 8, "Acting as an OAuth provider"), when
    /// declared.
    #[serde(default)]
    pub oauth: Option<crate::oauth::OAuthProviderPlan>,
}

/// The routes each connection whose credential is an OAuth grant
/// generates (area 11, "Connecting"; chunk K12), under
/// `/connections/<name>`, which the runtime answers itself.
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
pub enum GrantStep {
    /// `POST /connections/<name>/start`: the provider's consent address
    /// for an owner the signed-in caller may update, its `state` kept on
    /// the server.
    Start,
    /// `GET /connections/<name>/callback`: where the provider sends the
    /// person back, which keeps the grant of a start made in this browser
    /// and redirects to `return_to`, or, for a start made with any other
    /// credential, redirects there with a completion code.
    Callback,
    /// `POST /connections/<name>/complete`: a completion code the callback
    /// gave, posted with the credential that started the connection, which
    /// keeps the grant.
    Complete,
    /// `POST /connections/<name>/disconnect`: the owner's grant deleted,
    /// and revoked at the provider where its package says how.
    Disconnect,
    /// `GET /connections/<name>/status?owner=<id>`: whether an owner the
    /// signed-in caller may read is connected, its scopes and when, never
    /// its tokens (area 11, "Whether an owner is connected"; chunk K12c).
    Status,
}

impl GrantStep {
    pub const ALL: [GrantStep; 5] = [
        GrantStep::Start,
        GrantStep::Callback,
        GrantStep::Complete,
        GrantStep::Disconnect,
        GrantStep::Status,
    ];

    pub fn method(self) -> crate::HttpMethod {
        match self {
            GrantStep::Callback | GrantStep::Status => crate::HttpMethod::Get,
            GrantStep::Start | GrantStep::Complete | GrantStep::Disconnect => {
                crate::HttpMethod::Post
            }
        }
    }

    /// Its full path's segments for the connection `name`.
    pub fn segments(self, name: &str) -> Vec<String> {
        let tail = match self {
            GrantStep::Start => "start",
            GrantStep::Callback => "callback",
            GrantStep::Complete => "complete",
            GrantStep::Disconnect => "disconnect",
            GrantStep::Status => "status",
        };
        vec![GRANTS_PATH.to_string(), name.to_string(), tail.to_string()]
    }

    /// The start, the completion, the disconnection and the status need a
    /// signed-in caller. The callback needs none: the session's cookie
    /// isn't sent on the provider's redirect, so the binding cookie the
    /// start set, or the completion's credential, ties it to the caller
    /// who started it.
    pub fn authentication(self) -> Authentication {
        match self {
            GrantStep::Callback => Authentication::Public,
            GrantStep::Start | GrantStep::Complete | GrantStep::Disconnect | GrantStep::Status => {
                Authentication::Required
            }
        }
    }

    /// The status a route plan records; the callback answers `303`
    /// ([`GrantStep::code`]), which no route of the app's can.
    pub fn status(self) -> crate::SuccessStatus {
        match self {
            GrantStep::Complete | GrantStep::Disconnect => crate::SuccessStatus::NoContent,
            GrantStep::Start | GrantStep::Callback | GrantStep::Status => crate::SuccessStatus::Ok,
        }
    }

    /// The status it answers with when it succeeds.
    pub fn code(self) -> u16 {
        match self {
            GrantStep::Start | GrantStep::Status => 200,
            GrantStep::Callback => 303,
            GrantStep::Complete | GrantStep::Disconnect => 204,
        }
    }

    /// What `jadpo routes` and the API record say it runs: `grant start`.
    pub fn label(self) -> &'static str {
        match self {
            GrantStep::Start => "grant start",
            GrantStep::Callback => "grant callback",
            GrantStep::Complete => "grant complete",
            GrantStep::Disconnect => "grant disconnect",
            GrantStep::Status => "grant status",
        }
    }
}

/// The first segment of every grant route: `/connections/<name>/...`.
pub const GRANTS_PATH: &str = "connections";

/// Whether `path` is a path on the application's own site, which a
/// browser can't read as another host: one `/`, then printable ASCII with
/// no `\`, at most [`RETURN_TO_MAX`] bytes.
pub fn site_path(path: &str) -> bool {
    path.len() <= RETURN_TO_MAX
        && path.starts_with('/')
        && !path.starts_with("//")
        && path.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
}

/// Whether `text` is one scope-token as RFC 6749 §3.3 writes it: one or
/// more of `%x21 / %x23-5B / %x5D-7E`, printable ASCII but for a space,
/// `"` and `\`.
pub fn scope_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b == 0x21 || (0x23..=0x5B).contains(&b) || (0x5D..=0x7E).contains(&b))
}

/// What `POST /connections/<name>/start` and `/disconnect` take, and what
/// the start answers with, by the names the API record and OpenAPI give
/// them (chunk K12).
pub const GRANT_OWNER: &str = "GrantOwner";
pub const GRANT_ADDRESS: &str = "GrantAddress";

/// What `POST /connections/<name>/complete` takes, by the name the API
/// record and OpenAPI give it: `{ "completion": "<code>" }`, the code the
/// callback's redirect gave after `?completion=`.
pub const GRANT_COMPLETION: &str = "GrantCompletion";
pub const COMPLETION: &str = "completion";

/// What `GET /connections/<name>/status` answers with, by the name the API
/// record and OpenAPI give it (chunk K12c): `connected`, `scopes` and
/// `connected_at`, never a token or anything worked out from one.
pub const GRANT_STATUS: &str = "GrantStatus";

/// The codes the callback's redirect names after `?error=` (chunk K12):
/// the owner said no at the provider; the consent came back to a browser
/// that didn't start it; or the consent expired, was used, was started
/// from a session that has since ended, or the provider refused the code,
/// answered with no usable token or couldn't be reached. The completion
/// refuses with `grant_failed` too.
pub const GRANT_DECLINED: &str = "grant_declined";
pub const GRANT_OTHER_BROWSER: &str = "grant_other_browser";
pub const GRANT_FAILED: &str = "grant_failed";

/// The two conditions a call through a grant raises for its `attempt` to
/// map (area 11, "Calling with a grant"; chunk K12b): the owner it names
/// has no grant, or its grant can act no longer.
pub const GRANT_MISSING: &str = "grant_missing";
pub const GRANT_REVOKED_CONDITION: &str = "grant_revoked";

/// `connection.disconnect(on_behalf_of: id)`, the disconnection's
/// operation (chunk K12b): the one name a grant connection answers beside
/// its package's operations and actions.
pub const GRANT_DISCONNECT: &str = "disconnect";

/// `on_behalf_of:`, the argument naming whose grant a call uses.
pub const ON_BEHALF_OF: &str = "on_behalf_of";

/// The connections whose credential is an OAuth grant (area 11, "OAuth
/// grants"; chunk K12).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct GrantsPlan {
    /// The `SigningKey` setting `application { grants: { encryption_key:
    /// } }` reads, by its number in the plan's settings once they are
    /// numbered: what every token is sealed with.
    pub encryption_key: Option<u32>,
    pub connections: Vec<GrantPlan>,
}

/// One connection whose credential is an OAuth grant.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct GrantPlan {
    /// The connection's name: its routes' segment.
    pub name: String,
    /// Its package's name and version, `GoogleCalendar.v3`.
    pub package: String,
    /// The entity owning its grants, and the store `jadpo_grants` is in
    /// beside it.
    pub owner: String,
    pub store: String,
    /// The settings its client's id and secret are read from, by name.
    pub client_id: String,
    pub client_secret: String,
    /// The scopes it asks for, in the order written.
    pub scopes: Vec<String>,
    /// The path on the app's own site the callback redirects to.
    pub return_to: String,
    /// The provider's addresses, from its package's `oauth:`.
    pub authorize: String,
    pub token: String,
    pub revoke: Option<String>,
    /// Whether the caller may `update` the owner's record, `$1` its `id`:
    /// a row when it may, none when it may not or there is no such record
    /// (area 11, "Who may connect"). `None` when the owner's entity can't
    /// be read for a caller, so no caller may.
    pub may_update: Option<crate::policy::Gated>,
    /// Whether the caller may `read` the owner's record, `$1` its `id`, as
    /// [`GrantPlan::may_update`] says it may update it: what the status
    /// needs (area 11, "Whether an owner is connected"; chunk K12c).
    #[serde(default)]
    pub may_read: Option<crate::policy::Gated>,
}

impl GrantsPlan {
    /// The stores grants are kept in, each once.
    pub fn stores(&self) -> Vec<&str> {
        let mut stores: Vec<&str> = self
            .connections
            .iter()
            .map(|connection| connection.store.as_str())
            .collect();
        stores.sort_unstable();
        stores.dedup();
        stores
    }

    /// The connection called `name`.
    pub fn connection(&self, name: &str) -> Option<&GrantPlan> {
        self.connections
            .iter()
            .find(|connection| connection.name == name)
    }
}

/// External JWT authentication (area 8): configuration names and one
/// subject-to-current-user query, `$1` subject and `$2` invocation time; a
/// subject in several columns gives its first as `$1` and the others from
/// `$3` on (chunk N1b).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ExternalTokenPlan {
    pub issuer: String,
    pub audience: String,
    pub lookup: String,
    /// Subject field's codec in the program's JSON type table.
    pub subject_type: u32,
    /// A user's subject by its `id`, which `jadpo dev token` signs a
    /// local issuer's token for (area 8, "External tokens in tests and
    /// `jadpo dev`"; chunk A3): `$1` the `id`, `$2` the time now, giving
    /// the subject's columns; no row for a user the lifecycle doesn't show.
    #[serde(default)]
    pub subject_of: Option<String>,
    /// What decides a first sign-in, when `on_first_sign_in:` is declared
    /// (area 8, "A person the app has not seen"; chunk A7).
    #[serde(default)]
    pub first_sign_in: Option<FirstSignInPlan>,
    /// The scope-tokens `scopes:` declares, each by its name (area 8,
    /// "Scopes"; chunk N2): every token is narrowed to those its `scope`
    /// claim carries of these. `None` when it declares none, so no token
    /// is narrowed.
    #[serde(default)]
    pub scopes: Option<Vec<(String, String)>>,
}

/// How an external token's subject no user has is decided and found
/// again (area 8, "A person the app has not seen"; chunk A7): the action
/// `on_first_sign_in:` names, and the statements that read the user it
/// gave, each giving the user's `id`, whether its `active:` holds and its
/// `subject:` field.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FirstSignInPlan {
    /// The action, by callable number; `None` where a deployable keeps
    /// none.
    pub action: Option<u32>,
    /// The user a token signs in, in one read: the one whose subject field
    /// is `$1` (the subject as the field's type, `NULL` when it isn't
    /// one; a subject in several columns its first, the others from `$5`
    /// on), else the one `jadpo_sign_in_links` links way in `$3` and
    /// subject `$4` (as the token sent it) to; `$2` the time now.
    pub lookup: String,
    /// The user the action gave, by `$1` its `id`, `$2` the time now.
    pub by_id: String,
}

/// Listing, issuing and revoking credentials, limited to holders whose
/// record the caller may read (to list) or update (to issue or revoke).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct GatedStatements {
    /// `sessions.tokens(user_id)`: `$1` the user, `$2` the time now.
    pub tokens: Option<crate::policy::Gated>,
    /// `sessions.revoke_token(token_id)`: `$1` the token.
    pub revoke_token: Option<crate::policy::Gated>,
    /// `sessions.browser_sessions(user_id)`: `$1` the user, `$2` the time
    /// now (chunk 10.13).
    #[serde(default)]
    pub browser_sessions: Option<crate::policy::Gated>,
    /// `sessions.revoke_browser_session(session_id)`: `$1` the session.
    #[serde(default)]
    pub revoke_browser_session: Option<crate::policy::Gated>,
    /// `Service.issue_key(...)`: `$1` the key's `id`, `$2` the service,
    /// `$3` its verifier, `$4` the time now and `$5` when it expires.
    pub issue_key: Option<crate::policy::Gated>,
    /// `Service.keys(service_id)`: `$1` the service, `$2` the time now.
    pub keys: Option<crate::policy::Gated>,
    /// `Service.revoke_key(key_id)`: `$1` the key.
    pub revoke_key: Option<crate::policy::Gated>,
}

impl IdentityPlan {
    /// The cookie the CSRF token travels in: `todo_session_csrf`.
    pub fn csrf_cookie(&self) -> Option<String> {
        self.cookie.as_ref().map(|cookie| format!("{cookie}_csrf"))
    }

    pub fn principal(&self, kind: PrincipalKind) -> Option<&PrincipalPlan> {
        match kind {
            PrincipalKind::User => self.user.as_ref(),
            PrincipalKind::Service => self.service.as_ref(),
        }
    }

    /// The setting `method`'s `signing_key:` reads.
    pub fn signing_key(&self, method: AuthenticationMethod) -> Option<&str> {
        self.signing_keys
            .iter()
            .find(|(found, _)| *found == method)
            .map(|(_, setting)| setting.as_str())
    }

    /// The store `jadpo_service_keys` lives in, when service keys are
    /// declared: the service entity's.
    pub fn keys_store(&self) -> Option<&str> {
        self.service
            .as_ref()
            .filter(|service| service.lookup.is_some())
            .map(|service| service.store.as_str())
    }
}

/// How one kind of caller is looked up (area 8, "The principal").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PrincipalPlan {
    /// The entity it is: `User`.
    pub entity: String,
    /// The store it lives in, which keeps its sessions or keys.
    pub store: String,
    /// The field `subject:` names, which a caller made from a record in a
    /// test reads (`Principal.user(user)`).
    pub subject: String,
    /// How the subject's column reads back: one column, a standard type's
    /// several (`Column::Compound`) or JSON (`Column::Json`).
    pub column: Column,
    /// The type each of the subject's columns is sent as, in order: one,
    /// or a standard type's several (chunk N1b). A caller's statement gives
    /// them last, after its other columns.
    pub subject_sql: Vec<crate::SqlType>,
    /// How a credential finds it, `$1` the credential's verifier and `$2`
    /// the time now: for a user, a session's lookup, one row of the
    /// session's id, its CSRF token's verifier (`NULL` for an API token),
    /// the record's `id`, whether its `active:` holds, when the session
    /// ends, how it was started, and the subject's columns; for a service,
    /// a key's, the same without the CSRF token's verifier and how it was
    /// started.
    /// None when no live session or key or visible record has it. `None`
    /// when nothing signs this kind of caller in.
    pub lookup: Option<String>,
}

/// One argument: a placeholder or the input, or a field read through them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Arg {
    pub root: ArgRoot,
    pub path: Vec<String>,
}

/// A `WEBSOCKET` route's `opened:` or `closed:` (area 7, "WebSockets"):
/// the action, by its callable number in the plan, and its arguments, each
/// a placeholder, the caller or a flag.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SocketHook {
    pub callable: u32,
    pub args: Vec<Arg>,
}

/// How a route waits for the work its action set off (area 7, "Waiting
/// for follow-on work"; chunk 6.3): `settle: { answer: within: }`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SettlePlan {
    /// The named query's read it answers with, run as the request's
    /// caller under the query's policy.
    pub answer: Box<ReadPlan>,
    /// Its arguments, each a path read through the action's result
    /// (`result.id` is `["id"]`).
    pub args: Vec<Vec<String>>,
    /// The codec each argument is kept with beside an `Idempotency-Key`,
    /// its parameter's type's, so a repeat runs the query again.
    pub codecs: Vec<CodecId>,
    /// How long the route waits, from when the request came in, before it
    /// answers 202 with what the query gives so far.
    pub within_ms: u32,
}

/// What a route with `cache: immutable` writes on its 200 (area 7,
/// "Answers that never change").
pub const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// A route that sends raw bytes (`sends:`, area 7, "Sending raw bytes"):
/// its success's body is `field` of its `Output`, as `media_type`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Sends {
    pub media_type: String,
    pub field: String,
}

/// What is wrong with `text` as what `sends:` sends: it is a lowercase
/// `type/subtype` of RFC 9110's token characters, with any parameters after
/// a `;`, so it goes in a header as written, and not a kind of answer Jadpo
/// already writes itself (JSON's fields, or a model's server-sent events).
pub fn media_type_problem(text: &str) -> Result<(), &'static str> {
    fn token(part: &str) -> bool {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
    }
    let (kind, parameters) = text.split_once(';').unwrap_or((text, ""));
    let Some((main, sub)) = kind.trim_end().split_once('/') else {
        return Err("not a `type/subtype`");
    };
    if !token(main) || !token(sub) {
        return Err("not a `type/subtype`");
    }
    if kind.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Err("not in lowercase");
    }
    if text.contains(';') {
        for parameter in parameters.split(';') {
            let readable = parameter
                .trim_start_matches(' ')
                .split_once('=')
                .is_some_and(|(name, value)| token(name) && token(value));
            if !readable {
                return Err("a parameter isn't `name=value`");
            }
        }
    }
    if sub == "json" || sub.ends_with("+json") {
        return Err("JSON is what an `Output`'s own fields are sent as");
    }
    if kind.trim_end() == crate::ai::events::CONTENT_TYPE {
        return Err("server-sent events are what an `AiStream` is sent as");
    }
    Ok(())
}

/// One route.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RoutePlan {
    /// Its identity key: `route POST /todos`.
    pub key: String,
    pub method: HttpMethod,
    /// Its full path, its group's prefix first.
    pub segments: Vec<Segment>,
    /// The API it belongs to, by number.
    pub api: u32,
    pub input: Option<InputPlan>,
    /// The output's codec; `None` for `no_content`.
    pub output: Option<CodecId>,
    pub status: SuccessStatus,
    pub deadline_ms: u32,
    pub run: Run,
    /// With `settle:`, what it waits for and answers with; its `output` is
    /// then the answer query's result's codec.
    pub settle: Option<SettlePlan>,
    /// Whether it sends a model's answer as it comes, as server-sent
    /// events: its action returns an `AiStream` (area 7, "Streaming a
    /// model's answer"; chunk 5.5v6). Its `output` is then `None`.
    pub stream: bool,
    /// With `sends:`, the field its success's body is, raw, and what that
    /// is (chunk G3). Its `output` is still the `Output`'s codec, which a
    /// route test reads the body back through.
    #[serde(default)]
    pub sends: Option<Sends>,
    /// Whether what it answers can hold a `File`, each sent as its signed
    /// link (area 16, "Downloading"): so an answer with none is written
    /// as it is.
    pub links: bool,
    /// `cache: immutable`: its 200 says a public cache may keep it for
    /// good ([`CACHE_IMMUTABLE`]; chunk G3).
    #[serde(default)]
    pub immutable: bool,
    /// A `WEBSOCKET` route (area 7, "WebSockets"): its `GET` asks to
    /// become a socket, and each message the client sends on it runs
    /// its action as a write's request does, `input` its `data`. Its
    /// `method` is `GET`, which its upgrade is.
    #[serde(default)]
    pub socket: bool,
    /// A `WEBSOCKET` route's `opened:`, run once the socket opens and
    /// before any message, and `closed:`, run once it ends (area 7,
    /// "WebSockets"): each an action with the path's placeholders and the
    /// upgrade's caller, in its own transaction.
    #[serde(default)]
    pub opened: Option<SocketHook>,
    #[serde(default)]
    pub closed: Option<SocketHook>,
    /// For a `GET` that runs a query with `cache:` (area 5, "Caches"):
    /// where its answers are kept, unless a request carries a newer
    /// revision (area 6, "Where a read comes from"; chunk Q9).
    #[serde(default)]
    pub cache: Option<crate::caches::RouteCache>,
    /// The store an action keeps this route's `Idempotency-Key`s in: the
    /// one it writes, so a key commits with the writes it answers for.
    /// `None` for a `GET`, and for an action that writes no store, which
    /// a repeat can run again without changing anything.
    pub keys: Option<String>,
    pub args: Vec<Arg>,
    /// Whether it needs a signed-in caller (area 8).
    pub authentication: Authentication,
    /// The kind of caller its call selects (`current_principal.user`): a
    /// caller of the other kind is refused before it runs.
    pub caller: Option<PrincipalKind>,
    /// Whether it runs only once the signed-in person confirms this one
    /// request with a passkey of their own (`confirm:
    /// Confirmation.passkey`, area 8).
    #[serde(default)]
    pub confirm: bool,
    /// Whether the widget's token in `X-Bot-Check` is checked before it
    /// runs (area 16, "Bot protection"; chunk C5): `bot_check: true`, or
    /// Jadpo's own magic-link and data requests once `bot_check:` names a
    /// connection.
    #[serde(default)]
    pub bot_check: bool,
    /// The limit it, or its API, writes with `rate_limit:` (area 16, "Rate
    /// limits"), which it counts in place of the default limits, or none
    /// at all (`rate_limit: none`); `None` for the defaults.
    #[serde(default)]
    pub rate_limit: Option<RouteLimit>,
    /// Where it is written, for logs and `jadpo dev`.
    pub file: String,
    pub line: u32,
}

impl RoutePlan {
    /// `/todos/{todo_id}`.
    pub fn path(&self) -> String {
        path_text(&self.segments)
    }

    /// `POST /todos`, or `WEBSOCKET /lamps/{lamp}/live`.
    pub fn label(&self) -> String {
        let word = if self.socket {
            WEBSOCKET
        } else {
            self.method.word()
        };
        format!("{word} {}", self.path())
    }
}

/// What a WebSocket route is written with in place of a method (area 7,
/// "WebSockets"), and what its label and its record say.
pub const WEBSOCKET: &str = "WEBSOCKET";

/// The built-in `SocketClose`, how a socket ended, which `closed:` may
/// pass on as `close` (area 7, "When a socket opens and closes"): its
/// `code`, an `Int`, and its `reason`, a `Text`.
pub const SOCKET_CLOSE: &str = "SocketClose";

/// What a socket's `opened:` and `closed:` read besides the path's
/// placeholders and the caller: the socket's own id, and, for `closed:`,
/// how it ended.
pub const SOCKET_ID: &str = "socket_id";
pub const SOCKET_CLOSE_ARG: &str = "close";

/// The code a `WEBSOCKET` route answers a plain `GET` with, 426 (area 7,
/// "Opening the socket").
pub const UPGRADE_REQUIRED: &str = "upgrade_required";

/// The most a socket's message may hold, either way (area 7, "The
/// messages"): one text frame of 64 KiB, refused before it is read.
pub const SOCKET_FRAME_LIMIT: usize = 64 * 1024;

/// How much a socket's outgoing messages may queue before the client is
/// closed for reading too slowly (area 7, "When the client reads slowly").
pub const SOCKET_QUEUE_LIMIT: usize = 1024 * 1024;

/// How long a socket may stay silent before it is closed (area 7,
/// "Keeping it open"): the client sends something at least every 60
/// seconds.
pub const SOCKET_SILENCE_MS: u64 = 90_000;

/// How often an open socket's caller is checked again when it sends
/// nothing (area 7, "Staying signed in").
pub const SOCKET_CHECK_MS: u64 = 60_000;

/// The most sockets one native server holds, apart from its HTTP
/// connections (area 7, "Where it runs"); an upgrade past it answers 503.
pub const SOCKET_SERVER_LIMIT: usize = 10_000;

/// A path as written in a route, its placeholders by name: `/todos/{todo_id}`.
pub fn path_text(segments: &[Segment]) -> String {
    if segments.is_empty() {
        return "/".to_string();
    }
    segments
        .iter()
        .map(|segment| match segment {
            Segment::Fixed(text) => format!("/{text}"),
            Segment::Param { name, .. } => format!("/{{{name}}}"),
        })
        .collect()
}

/// An API (area 7, "APIs and versions").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ApiPlan {
    pub name: String,
    /// Its prefix's segments; empty for `/`.
    pub prefix: Vec<String>,
    /// Whether its writes need an `Idempotency-Key`
    /// (`idempotency: Idempotency.required`).
    pub idempotency: crate::Idempotency,
    /// The sign-in methods it accepts (area 8): its `authentication:`, or
    /// every declared one.
    pub methods: Vec<AuthenticationMethod>,
    /// The origins a browser may call it from (`allowed_origins:`, area 7,
    /// "Calls from another origin"; chunk F1), in written order.
    #[serde(default)]
    pub origins: Vec<AllowedOrigin>,
}

/// One entry of an API's `allowed_origins:` (area 7, "Calls from another
/// origin").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum AllowedOrigin {
    /// `config.<name>`: a `Url` setting, by name, whose scheme, host and
    /// port are the origin.
    Setting(String),
    /// A fixed origin of a scheme other than `http` or `https`, written as
    /// text: `tauri://localhost`.
    Fixed(String),
}

/// Whether `text` is an origin `allowed_origins:` may hold as text: a
/// scheme other than `http` or `https` (RFC 3986's letters, digits, `+`,
/// `-` and `.`, starting with a letter, in lower case), `://`, and a host
/// of lower-case letters, digits, `-` and `.`, with a port from 1 to
/// 65535 if it has one; no path, query, fragment or user.
pub fn fixed_origin(text: &str) -> Result<(), FixedOriginProblem> {
    if text == "*" || text == "null" {
        return Err(FixedOriginProblem::Any);
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return Err(FixedOriginProblem::NotOrigin);
    };
    let scheme_ok = scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    let host_ok = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.'));
    let port_ok = port.is_none_or(|port| {
        !port.starts_with('0') && port.parse::<u16>().is_ok_and(|port| port > 0)
    });
    if !scheme_ok || !host_ok || !port_ok {
        return Err(FixedOriginProblem::NotOrigin);
    }
    if scheme == "http" || scheme == "https" {
        return Err(FixedOriginProblem::Web);
    }
    Ok(())
}

/// Why text isn't an origin `allowed_origins:` holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedOriginProblem {
    /// `*` or `null`.
    Any,
    /// Not `<scheme>://<host>[:<port>]` in lower case.
    NotOrigin,
    /// An `http` or `https` origin, which is a setting.
    Web,
}

/// A declared failure's client fields as they reach a client (area 4):
/// each field's name and codec, in declared order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FailureCodec {
    /// The failure's identity key: `type QuantityUnavailable`.
    pub key: String,
    pub client: Vec<(String, CodecId)>,
}

/// How many requests a caller may make in a window (area 16, "Rate limits").
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RateLimit {
    pub requests: u32,
    pub window_ms: u32,
}

/// The limit on a signed-in caller when nothing says otherwise: 600 a
/// minute (area 16, "Rate limits").
pub const CALLER_LIMIT: RateLimit = RateLimit {
    requests: 600,
    window_ms: 60_000,
};

/// The limit on an address when nothing says otherwise: 120 a minute.
pub const ADDRESS_LIMIT: RateLimit = RateLimit {
    requests: 120,
    window_ms: 60_000,
};

/// The limit on the pictures an address loads from the app's own files, 20
/// for each page [`ADDRESS_LIMIT`] lets it open: a page's pictures load with
/// it, so they are counted apart from its requests. The driver whose files
/// the app serves itself is a disk's, so no Cloudflare binding counts it.
pub const PICTURE_LIMIT: RateLimit = RateLimit {
    requests: 2_400,
    window_ms: 60_000,
};

/// The limit on the files someone sends from a page's form, when the route
/// that gives them somewhere to go has no `rate_limit:` of its own.
pub const PAGE_FILE_RATE: RateLimit = RateLimit {
    requests: 20,
    window_ms: 60_000,
};

/// The shortest window a `rate_limit:` may count over: `Retry-After` and
/// `RateLimit-Policy` say seconds.
pub const SHORTEST_LIMIT_WINDOW_MS: u32 = 1_000;

/// The longest window a `rate_limit:` may count over: a day. A longer
/// allowance is a plan's limit, the application's data (area 16).
pub const LONGEST_LIMIT_WINDOW_MS: u32 = 86_400_000;

/// A limit an API or a route writes for itself with `rate_limit:` (area
/// 16, "Rate limits"), in place of the default limits, and what its count
/// is kept under.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RouteRateLimit {
    pub limit: RateLimit,
    pub by: RateLimitKey,
    /// What each count's key starts with: the route's key, `route POST
    /// /todos`, so it counts alone, or `api main` for the limit an API
    /// gives its routes, which they share.
    pub counted: String,
}

/// What a route counts in place of the default limits (area 16, "Rate
/// limits"): a limit it or its API writes, or nothing at all with
/// `rate_limit: none` ("Turning a limit off"). A request whose credential
/// is refused still counts against its address's default allowance.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum RouteLimit {
    Own(RouteRateLimit),
    Off,
}

impl RouteLimit {
    /// The limit it counts, unless it is off.
    pub fn own(&self) -> Option<&RouteRateLimit> {
        match self {
            RouteLimit::Own(own) => Some(own),
            RouteLimit::Off => None,
        }
    }
}

/// How much memory in-memory rate-limit counters may take before the
/// oldest are dropped (area 16: `memory: 16MB` by default).
pub const RATE_LIMIT_MEMORY: usize = 16 * 1024 * 1024;

/// The limits the HTTP component counts whatever a route says, in the order
/// a store's bindings are numbered (by window, then requests): the
/// address's and the signed-in caller's. A store's bindings also count each
/// limit the app writes with `rate_limit:`.
pub const COUNTED_LIMITS: [RateLimit; 2] = [ADDRESS_LIMIT, CALLER_LIMIT];

/// The windows Cloudflare's rate-limiting binding counts over: 10 seconds
/// and a minute (area 16, "Rate limits"; its `period`, 10 or 60).
pub const BINDING_WINDOWS_MS: [u32; 2] = [10_000, 60_000];

/// Where routes' rate limits are counted: the connection
/// `application { rate_limits: { store: } }` names (area 16, "Rate
/// limits"; chunk 8.2m2). A host that can't reach it counts in its own
/// memory, so no request fails for it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RateLimitStore {
    /// The connection's name.
    pub connection: String,
    /// On Cloudflare's rate-limiting binding, `Driver.cloudflare_rate_limits`,
    /// the binding each limit is counted in, since a binding counts one
    /// limit over one window; empty on Redis.
    pub bindings: Vec<RateLimitBinding>,
}

impl RateLimitStore {
    /// The binding `limit` is counted in, if the store has one for it.
    pub fn binding(&self, limit: RateLimit) -> Option<&RateLimitBinding> {
        self.bindings.iter().find(|binding| binding.limit == limit)
    }
}

/// One of Cloudflare's rate-limiting bindings: the Worker's binding of
/// that name, counting `limit` in the namespace numbered here.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RateLimitBinding {
    pub limit: RateLimit,
    /// The binding's name in the Worker's `env`: the connection's name in
    /// capitals, the requests and the window, `LIMITS_120_PER_60S`.
    pub name: String,
    /// Its `namespace_id` in Cloudflare.
    pub namespace: u32,
}

/// The bindings connection `connection` counts `limits` in, numbered from
/// `namespace`: one a limit, by window and then by requests, each named
/// for the connection and the limit. `None` when the numbers would
/// pass the largest a `u32` holds.
pub fn rate_limit_bindings(
    connection: &str,
    namespace: u32,
    limits: &[RateLimit],
) -> Option<Vec<RateLimitBinding>> {
    let mut limits = limits.to_vec();
    limits.sort_by_key(|limit| (limit.window_ms, limit.requests));
    limits.dedup();
    limits
        .into_iter()
        .zip(0u32..)
        .map(|(limit, at)| {
            Some(RateLimitBinding {
                limit,
                name: format!(
                    "{}_{}_PER_{}S",
                    connection.to_ascii_uppercase(),
                    limit.requests,
                    limit.window_ms / 1000
                ),
                namespace: namespace.checked_add(at)?,
            })
        })
        .collect()
}

/// How many proxies of the deployment's own sit in front of the app
/// (area 10, "Client addresses").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Hops {
    /// Written out: a whole number from 1.
    Count(u32),
    /// Read from the `Int` setting of this name, which declares `min:` of
    /// at least 1.
    Setting(String),
}

/// Where the client's address is read: `application { client_address: }`
/// (area 10, "Client addresses"; chosen in chunk 5.1c). The runtime
/// chooses the address from it, so every host and executor counts a
/// client the same way.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ClientAddressPlan {
    pub source: ClientAddressSource,
    /// Present exactly for the sources that count from the right of a
    /// header: `forwarded_for` and `forwarded`.
    pub hops: Option<Hops>,
}

/// Every route of a project, ready to run.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RouteTable {
    pub apis: Vec<ApiPlan>,
    pub routes: Vec<RoutePlan>,
    pub codecs: Vec<Codec>,
    /// The client fields of every declared failure a route can reach.
    pub failures: Vec<FailureCodec>,
    /// The PostgreSQL stores the application's entities live in, in name
    /// order: what `GET /health/ready` checks.
    pub stores: Vec<String>,
    /// The declared provider-package connections, in name order. Readiness
    /// reports each as unchecked without calling its provider (areas 7/11).
    #[serde(default)]
    pub integrations: Vec<String>,
    /// Who can sign in and how; `None` when nothing is declared.
    pub identity: Option<IdentityPlan>,
    /// Where the client's address is read; `None` takes the host's default
    /// (the connection's natively, `CF-Connecting-IP` on Workers).
    pub client_address: Option<ClientAddressPlan>,
    /// Where rate limits are counted; `None` when `app.jadpo` names no
    /// store, and the host counts in its own memory.
    pub rate_limits: Option<RateLimitStore>,
    /// The longest `keep:` of the application's caches, in milliseconds,
    /// which a write's revision cookie lasts (area 7, "Write revisions";
    /// chunk Q9); `None` for an application with no cache, whose writes
    /// carry no revision.
    #[serde(default)]
    pub revisions: Option<u64>,
    /// What holds personal data in what a route reads, which a recording
    /// of a failing request keeps only as a keyed hash (area 17,
    /// "Replaying a production request"; chunk E1b).
    #[serde(default)]
    pub personal: Personal,
    /// How a route's bot check is made, once `application { bot_check: }`
    /// names a connection (area 16, "Bot protection"; chunk C5).
    #[serde(default)]
    pub bot_check: Option<crate::bot_check::BotCheckPlan>,
    /// Each API's MCP server, in API order (area 7, "Actions as tools for
    /// agents"; chunk V9). The routes its tools run are at the end of
    /// `routes`, where no request's path finds them.
    #[serde(default)]
    pub mcp: Vec<McpPlan>,
    /// Each journey's page (area 22; chunk PG6), which a `GET` finds beside
    /// the routes.
    #[serde(default)]
    pub pages: Vec<crate::pages::PagePlan>,
    /// What a page says of each failure its route can answer with, by the
    /// failure's code.
    #[serde(default)]
    pub refusals: Vec<crate::pages::PageRefusal>,
    /// Each journey's form, which a `GET` finds and a `POST` fills in.
    #[serde(default)]
    pub forms: Vec<crate::pages::PageForm>,
    /// What Jadpo says around them; `None` when nothing is asked.
    #[serde(default)]
    pub form_words: Option<crate::pages::FormWords>,
    /// The page that signs people in, when any other needs them to be.
    #[serde(default)]
    pub sign_in: Option<crate::pages::SignInPage>,
    /// Which of Jadpo's looks its pages have, as `application { theme:
    /// { look: } }` says; `None` for the first.
    #[serde(default)]
    pub look: Option<u32>,
    /// The styles that give its pages the app's own brand colour, once
    /// `application { theme: }` gives one (area 22; chunk PG6c).
    #[serde(default)]
    pub theme: Option<String>,
    /// What every page has at its top and its foot.
    #[serde(default)]
    pub site: Option<crate::pages::PageSite>,
    /// Where its pages' maps come from, when it says and one has a map;
    /// `None` for the service Jadpo starts with.
    #[serde(default)]
    pub maps: Option<crate::pages::PageMaps>,
    /// What each browser holds between visits for its pages' routes.
    #[serde(default)]
    pub keeps: Vec<crate::pages::PageKept>,
    /// The pages that are sent a script, when any needs one (area 22;
    /// chunk PG8).
    #[serde(default)]
    pub script: Option<crate::page_script::PageScript>,
    /// The stores of files its records' files are kept in, in name order: a
    /// page may show a picture from any that has an address of its own.
    #[serde(default)]
    pub files: Vec<String>,
    /// What the language files call each enum its pages may write, by the
    /// enum's name.
    #[serde(default)]
    pub enums: Vec<(String, crate::translation::TranslationEntry)>,
    /// The scripts of the components its pages use (area 22, "An app's own
    /// components"; chunk PG8).
    #[serde(default)]
    pub components: Vec<crate::components::ComponentScript>,
    /// The app's own pictures its pages show (area 22, "A front page").
    #[serde(default)]
    pub pictures: Vec<crate::pages::AppPicture>,
    /// The store an app with `analytics: true` keeps its analytics in (area
    /// 16, "Analytics"; chunk AN1); `None` for one without, which records
    /// nothing.
    #[serde(default)]
    pub analytics: Option<String>,
    /// The pages as each platform has them that an app of its own is told
    /// (area 22, "On phones and the web"; chunk PG22), when they differ there
    /// from the web's.
    #[serde(default)]
    pub apps: Vec<AppPages>,
    /// The app for Android that links to the site open in (area 22, "Opening
    /// links in the app"; chunk PG27), when it says what it is signed with.
    #[serde(default)]
    pub android: Option<crate::pages::AppLinks>,
}

/// What of a [`RouteTable`] is its pages', as one platform has them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AppPages {
    /// As it is written: `ios`.
    pub platform: String,
    pub pages: Vec<crate::pages::PagePlan>,
    pub refusals: Vec<crate::pages::PageRefusal>,
    pub forms: Vec<crate::pages::PageForm>,
    pub sign_in: Option<crate::pages::SignInPage>,
    pub site: Option<crate::pages::PageSite>,
    pub script: Option<crate::page_script::PageScript>,
}

impl RouteTable {
    /// The table as an app on `apps`' platform is answered from.
    pub fn on(&self, apps: &AppPages) -> RouteTable {
        RouteTable {
            pages: apps.pages.clone(),
            refusals: apps.refusals.clone(),
            forms: apps.forms.clone(),
            sign_in: apps.sign_in.clone(),
            site: apps.site.clone(),
            script: apps.script.clone(),
            apps: Vec::new(),
            ..self.clone()
        }
    }

    /// Its pages, as those of `platform`.
    pub fn pages_of(&self, platform: &str) -> AppPages {
        AppPages {
            platform: platform.to_string(),
            pages: self.pages.clone(),
            refusals: self.refusals.clone(),
            forms: self.forms.clone(),
            sign_in: self.sign_in.clone(),
            site: self.site.clone(),
            script: self.script.clone(),
        }
    }
}

/// What a recording of a failing request replaces with a keyed hash
/// (area 17, "Replaying a production request"; area 15, "Marking personal
/// fields"; chunk E1b): each field marked `personal:` or of a standard type
/// that is personal data, and each placeholder of such a type.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Personal {
    /// Each object, input, output, entity, event or package type with a
    /// field holding personal data, by the name its values carry, with
    /// those fields' names.
    pub types: std::collections::BTreeMap<String, Vec<String>>,
    /// Each route with a placeholder holding personal data, by its number
    /// in the table, with the placeholders' places among its own, from 0.
    pub params: std::collections::BTreeMap<u32, Vec<u32>>,
}

impl Personal {
    /// Whether field `field` of a value of type `ty` holds personal data.
    pub fn field(&self, ty: &str, field: &str) -> bool {
        self.types
            .get(ty)
            .is_some_and(|fields| fields.iter().any(|name| name == field))
    }

    /// Whether route `route`'s placeholder `at` holds personal data.
    pub fn param(&self, route: u32, at: u32) -> bool {
        self.params
            .get(&route)
            .is_some_and(|places| places.contains(&at))
    }
}

impl RouteTable {
    /// Whether route `number` runs a tool's action (area 7, "Actions as
    /// tools for agents"): one only its API's MCP endpoint calls, which no
    /// request's path finds.
    pub fn is_tool(&self, number: u32) -> bool {
        self.mcp
            .iter()
            .any(|mcp| mcp.tools.iter().any(|tool| tool.route == number))
    }

    /// The number of the route a test's request names by `key`: a route
    /// of the app's own by its key, `route POST /todos`, or a generated
    /// one by its graph node's, `generated_route POST /auth/magic-link`,
    /// which the table keeps as `route POST /auth/magic-link`.
    pub fn position_of(&self, key: &str) -> Option<usize> {
        let wanted = match key.strip_prefix("generated_route ") {
            Some(label) => format!("route {label}"),
            None => key.to_string(),
        };
        self.routes.iter().position(|plan| plan.key == wanted)
    }

    pub fn codec(&self, id: CodecId) -> Option<&Codec> {
        self.codecs.get(id.0 as usize)
    }

    /// The client fields of failure `key`.
    pub fn failure(&self, key: &str) -> Option<&FailureCodec> {
        self.failures.iter().find(|failure| failure.key == key)
    }
}

/// The codecs `json.read` and `json.write` run with (area 19, "Data
/// formats"): the wire's codec for each type a call reads or writes,
/// numbered as [`RouteTable`]'s are, so a document in memory is read and
/// written exactly as a request and a response are. The same table holds
/// every type the runtime keeps as its contract's JSON: a field stored as
/// JSON (area 5, chunks 5.5w2b and 5.9b), a passkey's credential (chunk
/// 5.9), and each event type, whose payload the outbox keeps (area 12,
/// chunk 5.9b).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct JsonTable {
    pub codecs: Vec<Codec>,
    /// Each call's type's codec, by the number its site gives it.
    pub types: Vec<CodecId>,
    /// Each event type's number in `types`, by the identity key its
    /// outbox row records (area 12, "A payload is the contract's JSON"),
    /// in key order.
    pub events: Vec<EventJson>,
}

/// An event type's place in the [`JsonTable`]: its payload is written and
/// read as its type's contract JSON (area 12; chunk 5.9b).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EventJson {
    /// The event type's identity key, which survives a rename: what the
    /// outbox's `event` column holds.
    pub key: String,
    /// Its number in [`JsonTable::types`].
    pub number: u32,
}

impl JsonTable {
    /// The codec of the type numbered `at`.
    pub fn codec_of(&self, at: u32) -> Option<CodecId> {
        self.types.get(at as usize).copied()
    }

    /// The number of the event type whose identity key is `key`, which
    /// its payload is written and read by.
    pub fn event(&self, key: &str) -> Option<u32> {
        self.events
            .iter()
            .find(|event| event.key == key)
            .map(|event| event.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_origin_is_a_shells_scheme_and_host() {
        for good in [
            "tauri://localhost",
            "capacitor://localhost",
            "app+x.y-z://host.example:8443",
        ] {
            assert_eq!(fixed_origin(good), Ok(()), "{good}");
        }
        for (bad, problem) in [
            ("*", FixedOriginProblem::Any),
            ("null", FixedOriginProblem::Any),
            ("https://app.example", FixedOriginProblem::Web),
            ("http://localhost:5173", FixedOriginProblem::Web),
            ("tauri://localhost/", FixedOriginProblem::NotOrigin),
            ("tauri://Localhost", FixedOriginProblem::NotOrigin),
            ("Tauri://localhost", FixedOriginProblem::NotOrigin),
            ("tauri://", FixedOriginProblem::NotOrigin),
            ("tauri://user@localhost", FixedOriginProblem::NotOrigin),
            ("tauri://localhost:0", FixedOriginProblem::NotOrigin),
            ("tauri://localhost:65536", FixedOriginProblem::NotOrigin),
            ("tauri://localhost?x", FixedOriginProblem::NotOrigin),
            ("localhost", FixedOriginProblem::NotOrigin),
            ("1app://localhost", FixedOriginProblem::NotOrigin),
        ] {
            assert_eq!(fixed_origin(bad), Err(problem), "{bad}");
        }
    }

    #[test]
    fn paths_print_their_placeholders_by_name() {
        let segments = vec![
            Segment::Fixed("todos".into()),
            Segment::Param {
                name: "todo_id".into(),
                codec: CodecId(0),
            },
        ];
        assert_eq!(path_text(&segments), "/todos/{todo_id}");
        assert_eq!(path_text(&[]), "/");
        assert_eq!(SuccessStatus::NoContent.code(), 204);
        assert!(HttpMethod::Delete.reads_query());
        assert_eq!(HttpMethod::from_word("PATCH"), Some(HttpMethod::Patch));
    }

    /// Each limit counted on Cloudflare's binding has a binding of its
    /// own, named for the connection and the limit and numbered from the
    /// connection's namespace in the order of window, then requests
    /// (chunk 8.2m2).
    #[test]
    fn each_limit_has_a_binding_numbered_from_the_namespace() {
        let hourly = RateLimit {
            requests: 5,
            window_ms: 3_600_000,
        };
        let bindings = rate_limit_bindings(
            "limits",
            1001,
            &[CALLER_LIMIT, hourly, ADDRESS_LIMIT, CALLER_LIMIT],
        )
        .expect("numbered");
        let named: Vec<(&str, u32)> = bindings
            .iter()
            .map(|binding| (binding.name.as_str(), binding.namespace))
            .collect();
        assert_eq!(
            named,
            [
                ("LIMITS_120_PER_60S", 1001),
                ("LIMITS_600_PER_60S", 1002),
                ("LIMITS_5_PER_3600S", 1003)
            ]
        );
        assert_eq!(
            rate_limit_bindings("limits", 1001, &COUNTED_LIMITS)
                .expect("numbered")
                .iter()
                .map(|binding| binding.limit)
                .collect::<Vec<_>>(),
            COUNTED_LIMITS
        );
        assert_eq!(
            rate_limit_bindings("limits", u32::MAX, &COUNTED_LIMITS),
            None
        );
        let store = RateLimitStore {
            connection: "limits".into(),
            bindings,
        };
        assert_eq!(
            store.binding(ADDRESS_LIMIT).map(|b| b.name.as_str()),
            Some("LIMITS_120_PER_60S")
        );
        assert!(BINDING_WINDOWS_MS.contains(&ADDRESS_LIMIT.window_ms));
        assert!(!BINDING_WINDOWS_MS.contains(&hourly.window_ms));
    }
}
