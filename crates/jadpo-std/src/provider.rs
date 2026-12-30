//! Provider calls as plain data (area 11, "Calling" and "Decoding"; chunk
//! 7.2c): each connection to a provider package, how its address and
//! credential are read and how long a call waits, and each operation an
//! application calls through it, how it is sent and how its answer is
//! read. Both executors send a call from this through the capability seam
//! (`jadpo_runtime::provider`). Chunk 7.2c2 adds the built-in encodings
//! ([`WireEncoding`]), a whole answer's decoder and `retry:`.

use crate::HttpMethod;
use crate::subscriber::Repeat;

/// What a call waits for its answer when its connection gives no
/// `timeout:` (area 11, question 8): 3 seconds, so its 3 attempts fit a
/// route's 10-second default deadline.
pub const DEFAULT_TIMEOUT_MS: u64 = 3_000;

/// How often a call is tried, and for how long, when its connection gives
/// no `retry:` (area 11, question 8).
pub const DEFAULT_RETRY: RetryPlan = RetryPlan {
    attempts: 3,
    within_ms: 30_000,
};

/// The most a connection's `retry:` may try a call, and the longest it may
/// keep trying: a call is part of an action a person or a delivery waits
/// on (chunk 7.2c2).
pub const MAX_ATTEMPTS: u32 = 10;
pub const MAX_WITHIN_MS: u64 = 5 * 60 * 1000;

/// The first wait before a call is sent again, doubled after each attempt;
/// each wait is drawn evenly from zero to its ceiling (full jitter), and
/// none goes past the end of `within:` (chunk 7.2c2).
pub const RETRY_BASE_MS: u64 = 200;

/// A connection's `retry:`: how many times a call that may be sent again is
/// tried, the first included, and within how long of the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RetryPlan {
    pub attempts: u32,
    pub within_ms: u64,
}

impl Default for RetryPlan {
    fn default() -> RetryPlan {
        DEFAULT_RETRY
    }
}

/// The built-in encodings a provider package's field names with `wire:`
/// (area 11, "Decoding"; chunks 7.2c2 and WR1): a fixed list of sixteen,
/// extended by Jadpo releases. A field without one is sent as the
/// contract writes its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WireEncoding {
    /// An `Instant` as a number of seconds since 1970, read with any
    /// fraction kept to the millisecond and written whole.
    UnixSeconds,
    /// An `Instant` as a whole number of milliseconds since 1970.
    UnixMilliseconds,
    /// An `Instant` as ISO 8601 text with any offset from UTC
    /// (`2026-10-20T10:00:00+01:00`), written in UTC.
    Iso8601,
    /// A `CalendarDate` as `20/10/2026`.
    DayMonthYear,
    /// A `LocalTime` to the minute as `07:30`.
    HoursMinutes,
    /// A `Duration` as a number of seconds, to the millisecond: `1.5`.
    Seconds,
    /// A `Duration` as a whole number of milliseconds: `250`.
    Milliseconds,
    /// An `Int`, a `Decimal`, a quantity in the unit `unit:` names,
    /// `Money` in major units or a `Bool`, as text: `"42"`, `"2.50"`,
    /// `"true"`.
    Text,
    /// The same as a JSON number: `2.50`, `21.5`, `1`.
    Number,
    /// A `Percentage` as a JSON number of percent: `85` is 85%.
    Percent,
    /// A `Percentage` as a JSON number of its fraction: `0.85` is 85%.
    DecimalFraction,
    /// A list of single values as one text, joined by commas: `"a,b,c"`.
    CommaSeparated,
    /// `Text` as the Base64 of its UTF-8.
    Base64,
    /// Any value as its JSON, inside a string.
    JsonText,
    /// An amount of `Money` as a whole number of its currency's minor
    /// units, its one currency fixed by its type's `currency:`.
    MinorUnits,
    /// In a reply written as XML (area 11, "Replies in XML"; chunk L2d),
    /// the element's text rather than one of its attributes; anywhere
    /// else the checker refuses it, and on JSON it is the contract's.
    XmlText,
}

impl WireEncoding {
    pub const ALL: [WireEncoding; 16] = [
        WireEncoding::UnixSeconds,
        WireEncoding::UnixMilliseconds,
        WireEncoding::Iso8601,
        WireEncoding::DayMonthYear,
        WireEncoding::HoursMinutes,
        WireEncoding::Seconds,
        WireEncoding::Milliseconds,
        WireEncoding::Text,
        WireEncoding::Number,
        WireEncoding::Percent,
        WireEncoding::DecimalFraction,
        WireEncoding::CommaSeparated,
        WireEncoding::Base64,
        WireEncoding::JsonText,
        WireEncoding::MinorUnits,
        WireEncoding::XmlText,
    ];

    /// Its name after `Wire.`: `unix_seconds`.
    pub fn name(self) -> &'static str {
        match self {
            WireEncoding::UnixSeconds => "unix_seconds",
            WireEncoding::UnixMilliseconds => "unix_milliseconds",
            WireEncoding::Iso8601 => "iso_8601",
            WireEncoding::DayMonthYear => "day_month_year",
            WireEncoding::HoursMinutes => "hours_minutes",
            WireEncoding::Seconds => "seconds",
            WireEncoding::Milliseconds => "milliseconds",
            WireEncoding::Text => "text",
            WireEncoding::Number => "number",
            WireEncoding::Percent => "percent",
            WireEncoding::DecimalFraction => "decimal_fraction",
            WireEncoding::CommaSeparated => "comma_separated",
            WireEncoding::Base64 => "base64",
            WireEncoding::JsonText => "json_text",
            WireEncoding::MinorUnits => "minor_units",
            WireEncoding::XmlText => "xml_text",
        }
    }

    /// The encoding called `name` after `Wire.`.
    pub fn from_name(name: &str) -> Option<WireEncoding> {
        WireEncoding::ALL
            .into_iter()
            .find(|encoding| encoding.name() == name)
    }

    /// The values it holds, as a problem names them.
    pub fn holds(self) -> &'static str {
        match self {
            WireEncoding::UnixSeconds | WireEncoding::UnixMilliseconds | WireEncoding::Iso8601 => {
                "an `Instant`"
            }
            WireEncoding::DayMonthYear => "a `CalendarDate`",
            WireEncoding::HoursMinutes => "a `LocalTime`",
            WireEncoding::Seconds | WireEncoding::Milliseconds => "a `Duration`",
            WireEncoding::Text | WireEncoding::Number => {
                "an `Int`, a `Decimal`, a quantity, `Money` or a `Bool`"
            }
            WireEncoding::Percent | WireEncoding::DecimalFraction => "a `Percentage`",
            WireEncoding::CommaSeparated => {
                "a list of text, numbers or an enum's variants without data"
            }
            WireEncoding::Base64 => "`Text`",
            WireEncoding::JsonText => "any value",
            WireEncoding::MinorUnits => "`Money` in one currency, fixed by `currency:`",
            WireEncoding::XmlText => "one value, as an XML element's text",
        }
    }
}

/// What a field in one of the built-in encodings holds, where the
/// encoding alone doesn't say how its number or text is read (area 11,
/// "Quantities and money sent as bare numbers"; chunk WR1).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WireHeld {
    /// The type the encoding holds on its own: an `Int` or a `Decimal`
    /// for `Wire.number` and `Wire.text`.
    Own,
    /// A `Bool`: `1` and `0`, or `true` and `false` in any case.
    Bool,
    /// A quantity of `kind`, sent as a number in its unit named `unit`
    /// in its kind's unit enum (`celsius`), as the field's `unit:` says.
    Quantity {
        kind: crate::QuantityKind,
        unit: String,
    },
    /// `Money` in the one currency its type fixes, by its code (`GBP`):
    /// in major units for `Wire.number` and `Wire.text`, and in minor
    /// units for `Wire.minor_units`.
    Money { currency: String },
}

/// The setting a provider package's quantity field names the unit its
/// provider's bare number is in with (area 11, "A quantity in a named
/// unit"; chunk WR1): `unit: TemperatureUnit.celsius`.
pub const UNIT: &str = "unit";

/// The built-in type of a provider package's input field that takes any
/// of the app's object types and sends it as its JSON (areas 2 and 11,
/// "Types"), as an email provider's template variables and a payment
/// provider's metadata need. It is written only as a field of a provider
/// package's object type, which only an operation's `input:` may hold.
pub const ANY_OBJECT: &str = "AnyObject";

/// The setting a provider package's field reads its standard type's parts
/// from its object's own members with (area 11, "Mapping imported types
/// to standard types"; chunk 7.2e): `amount: Money { wire_parts: { amount:
/// "amount" currency: "currency" } }`, so Stripe's `"amount": 1050,
/// "currency": "gbp"` is one `Money`.
pub const WIRE_PARTS: &str = "wire_parts";

/// The parts standard type `standard` is read from with `wire_parts:`, in
/// its own order: a type sent as an object of named members (`Money`'s
/// `amount` and `currency`, `InstantRange`'s `start` and `end`), and a
/// `Point` by its `latitude` and `longitude`, which GeoJSON sends as a
/// pair. `None` for a type made of no parts.
pub fn wire_parts(standard: &str) -> Option<Vec<&'static str>> {
    use crate::standard::Json;
    if standard == crate::standard::geo::POINT {
        return Some(vec!["latitude", "longitude"]);
    }
    match crate::standard_type(standard)?.json {
        Json::Parts(parts) => Some(parts.iter().map(|(name, _)| *name).collect()),
        Json::Fields(fields) => Some(fields.to_vec()),
        _ => None,
    }
}

/// The common names a part of a standard type goes by, from the shape
/// `type.standard_exists` matches (area 19, "Distinctive shapes only"): a `Money`'s
/// `amount`, `value`, `cents`; a `Point`'s `lat` and `lng`.
fn shape_names(standard: &str, meaning: &str) -> &'static [&'static str] {
    crate::standard_type(standard)
        .and_then(|entry| entry.shape)
        .and_then(|shape| shape.iter().find(|field| field.meaning == meaning))
        .map_or(&[], |field| field.names)
}

/// Whether a field named `name` is an amount by `Money`'s shape:
/// `amount`, `value`, `cents`, `pence`.
pub fn amount_named(name: &str) -> bool {
    shape_names("Money", "an amount").contains(&name)
}

/// Whether a field named `name` reads as an amount of money though the
/// shape doesn't match it: `amount_refunded`, `total_amount`.
pub fn amount_like(name: &str) -> bool {
    amount_named(name) || name.starts_with("amount_") || name.ends_with("_amount")
}

/// Whether a field named `name` is a currency by `Money`'s shape.
pub fn currency_named(name: &str) -> bool {
    shape_names("Money", "a currency").contains(&name)
}

/// Whether a field named `name` is a latitude by `Point`'s shape.
pub fn latitude_named(name: &str) -> bool {
    shape_names(crate::standard::geo::POINT, "a latitude").contains(&name)
}

/// Whether a field named `name` is a longitude by `Point`'s shape.
pub fn longitude_named(name: &str) -> bool {
    shape_names(crate::standard::geo::POINT, "a longitude").contains(&name)
}

/// Whether a whole number named `name` reads as a time (area 11,
/// "Mapping imported types to standard types"): `created`, `expires`,
/// `paid_at`, `start_time`, a candidate `Instant` sent as seconds.
pub fn time_named(name: &str) -> bool {
    matches!(
        name,
        "created" | "updated" | "deleted" | "expires" | "timestamp" | "time"
    ) || ["_at", "_time", "_timestamp"]
        .iter()
        .any(|end| name.len() > end.len() && name.ends_with(end))
}

/// What a provider package's `Text` field may be by its name and its
/// object's other fields (area 11, "Mapping imported types to standard
/// types"): an email address, a part of a person's name, a phone number,
/// or free text a person wrote, which only a mark says is personal data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCandidate {
    /// An email's sender or recipient, `to`, `from`, `cc`, `bcc` or
    /// `reply_to` beside an email's `subject`, `cc` or `bcc`: an `Email`,
    /// or an `EmailWithName` where a name is shown with it.
    Mailbox,
    /// Named like an email address: `email`, `customer_email`.
    Email,
    /// A first name: `GivenName`.
    GivenName,
    /// A surname: `FamilyName`.
    FamilyName,
    /// A whole name as one text, which no standard type holds: a
    /// `PersonName` keeps its parts apart.
    WholeName,
    /// A phone number: `PhoneNumber`.
    Phone,
    /// An email's subject or body, a message's content or a model's
    /// prompt: free text, to mark `personal:`, with what it is.
    FreeText(&'static str),
}

/// The names an email's sender and recipients go by.
const MAILBOXES: [&str; 5] = ["to", "from", "cc", "bcc", "reply_to"];

/// What `name`, a `Text` field of an object whose fields are `siblings`
/// (itself among them), may be; `None` for text that names nothing.
/// Names alone decide it, and only the distinctive ones: `to` and `from`
/// are an email's only beside its `subject`, `cc` or `bcc`, and `content`
/// a message's only beside its `role`.
pub fn text_candidate(name: &str, siblings: &[&str]) -> Option<TextCandidate> {
    let has = |wanted: &str| siblings.contains(&wanted);
    let email = has("subject") || has("cc") || has("bcc");
    let suffixed = |names: &[&str], ends: &[&str]| {
        names.contains(&name)
            || ends
                .iter()
                .any(|end| name.len() > end.len() && name.ends_with(end))
    };
    if email && MAILBOXES.contains(&name) {
        return Some(TextCandidate::Mailbox);
    }
    if suffixed(&["email", "email_address"], &["_email", "_email_address"]) {
        return Some(TextCandidate::Email);
    }
    if suffixed(
        &["first_name", "given_name", "forename"],
        &["_first_name", "_given_name"],
    ) {
        return Some(TextCandidate::GivenName);
    }
    if suffixed(
        &["last_name", "family_name", "surname"],
        &["_last_name", "_family_name", "_surname"],
    ) {
        return Some(TextCandidate::FamilyName);
    }
    if suffixed(&["full_name"], &["_full_name"]) {
        return Some(TextCandidate::WholeName);
    }
    if suffixed(
        &["phone", "phone_number", "telephone", "msisdn"],
        &["_phone", "_phone_number"],
    ) {
        return Some(TextCandidate::Phone);
    }
    if email
        && matches!(
            name,
            "subject" | "html" | "text" | "body" | "html_body" | "text_body"
        )
    {
        return Some(TextCandidate::FreeText("an email's subject or body"));
    }
    if has("role") && matches!(name, "content" | "text") {
        return Some(TextCandidate::FreeText("a message's content"));
    }
    if has("model") && matches!(name, "prompt" | "system" | "instructions") {
        return Some(TextCandidate::FreeText("a prompt to a model"));
    }
    None
}

/// The operations an application calls through its connections to
/// provider packages, whose connections, each a
/// [`crate::connections::ConnectionDriver::Package`], are in the plan's
/// connections table (chunk 8.1d).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ProviderPlan {
    /// The application's name, which every derived idempotency key is
    /// made from (area 12, "Keys").
    pub application: String,
    pub operations: Vec<OperationPlan>,
    /// Each connection given a webhook secret, whose provider's events the
    /// runtime receives at its generated route (area 11, "Receiving from
    /// outside"; chunk 7.7).
    pub webhooks: Vec<WebhookPlan>,
    /// Each queue the app receives through `receiving:` (area 12, "Events
    /// from outside"; chunk 7.7c), fetched by the tick through its
    /// connection's package.
    pub queues: Vec<crate::receiving::QueuePlan>,
    /// Each connection's polls whose event the app subscribes to (area
    /// 11, "Polls"; chunk 7.6c), called by the tick through it.
    pub polls: Vec<PollPlan>,
    /// Each connection's first operation's number in `operations`, by the
    /// connection's number in the plan's connections table; `u32::MAX`
    /// for one that isn't a package's. A connection's operations follow
    /// its first in its package's order, so a package action's own
    /// operation is found from the connection it was called through
    /// ([`Called::Own`]; chunk 8.1d2).
    pub first: Vec<u32>,
}

/// One poll the tick runs (area 11, "Polls"; chunk 7.6c): a connection's
/// call of its package's operation, at its interval, whose answer is made
/// into the package's event and kept only when it changed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PollPlan {
    /// The connection it calls through, `fuel`.
    pub connection: String,
    /// Its name in the package's `polls:`, `latest`.
    pub name: String,
    /// The operation it calls, `prices.latest`, which takes nothing.
    pub operation: String,
    /// That operation's number in the plan's provider operations (chunk
    /// 8.1d2).
    pub called: u32,
    /// How often it is called: the connection's interval, or its
    /// package's `every:`.
    pub every_ms: u64,
    /// The event's identity key, which its outbox row records.
    pub event: String,
    /// The event's number in the plan's JSON table: its payload is
    /// written with its codec.
    pub number: u32,
    /// The event's fields, each taken from the answer's field of its name.
    pub fields: Vec<String>,
    /// The store its events, and what it last saw, are kept in.
    pub store: String,
}

impl PollPlan {
    /// How its state is named in `jadpo_polls`: `poll fuel.latest`.
    pub fn key(&self) -> String {
        format!("poll {}.{}", self.connection, self.name)
    }
}

/// One recording, `recordings/<resource>.<operation>.json`, of a package
/// the app's own integration holds (chunk 7.2d2).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RecordedPlan {
    /// Its path in the project.
    pub file: String,
    /// The package's name and version, `AcmeCouriers.v1`.
    pub package: String,
    /// `pickups.create`, from the file's name.
    pub operation: String,
    /// The operation it records, planned as a call through a connection
    /// would be (its `connection` is `u32::MAX` when no connection calls
    /// it); `None` when the package has no such operation.
    pub plan: Option<OperationPlan>,
    /// The recording as committed.
    pub text: String,
}

impl ProviderPlan {
    /// The operation numbered `number`, with how calls through its
    /// connection are made, from the plan's connections table `table`.
    pub fn numbered<'a>(
        &'a self,
        table: &'a [crate::connections::Connection],
        number: u32,
    ) -> Option<(&'a ConnectionPlan, &'a OperationPlan)> {
        let found = self.operations.get(number as usize)?;
        Some((crate::connections::package(table, found.connection)?, found))
    }

    /// The number of operation `operation` (`bookings.create`) of
    /// connection `connection`, by their names: for a call named from
    /// outside the plan, as `jadpo package record` names one.
    pub fn number_of(
        &self,
        table: &[crate::connections::Connection],
        connection: &str,
        operation: &str,
    ) -> Option<u32> {
        let (at, _) = crate::connections::named(table, connection)?;
        let found = self
            .operations
            .iter()
            .position(|op| op.name == operation && op.connection == at)?;
        u32::try_from(found).ok()
    }

    /// Operation `operation` (`bookings.create`) of connection
    /// `connection`, with the connection, from the plan's connections
    /// table `table`.
    pub fn operation<'a>(
        &'a self,
        table: &'a [crate::connections::Connection],
        connection: &str,
        operation: &str,
    ) -> Option<(&'a ConnectionPlan, &'a OperationPlan)> {
        self.numbered(table, self.number_of(table, connection, operation)?)
    }

    /// The number of the operation a call's site calls: its own, or for
    /// a package action's own operation, the one at its place among the
    /// operations of `through`, the connection the action was called
    /// through, by its number.
    pub fn called(&self, called: Called, through: Option<u32>) -> Option<u32> {
        match called {
            Called::Operation(number) => Some(number),
            Called::Own(place) => {
                let first = *self.first.get(through? as usize)?;
                let number = first.checked_add(place)?;
                let op = self.operations.get(number as usize)?;
                (op.connection == through?).then_some(number)
            }
        }
    }
}

/// A connection's credential (area 11, `credential:`): how its package
/// sends it and where the connection's calls get it (chunk 10.3f).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct CredentialPlan {
    pub scheme: CredentialScheme,
    pub source: CredentialSource,
}

/// Where a connection's credential comes from (chunk 10.3f). A call's
/// asynchronous caller resolves it before the request is made, and it
/// decides what the provider rejecting it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum CredentialSource {
    /// One for the whole connection, `credential: config.<name>`: the
    /// `secret: true` setting numbered `secret`, held from start-up, and
    /// for [`CredentialScheme::AwsSigV4`] the access key id the setting
    /// numbered `key_id` holds (`credential: { key_id: secret: }`).
    Setting { secret: u32, key_id: Option<u32> },
    /// An OAuth grant owned by one of the app's records (area 11,
    /// "Calling with a grant"; chunk K12b): the access token of the grant
    /// the call's `on_behalf_of:` names, read from its owner's store and
    /// renewed there. `grant` is the connection's place among the plan's
    /// grant connections ([`crate::http::GrantsPlan::connections`]).
    Grant { grant: u32 },
}

impl CredentialSource {
    /// The settings it is read from, by number: its secret's, then its
    /// key id's.
    pub fn settings(&self) -> Vec<u32> {
        match self {
            CredentialSource::Setting { secret, key_id } => {
                std::iter::once(*secret).chain(*key_id).collect()
            }
            // A grant's client is read from the grants' own settings.
            CredentialSource::Grant { .. } => Vec::new(),
        }
    }
}

/// How a credential is sent (area 11, `credential:`): the scheme the
/// package names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum CredentialScheme {
    /// `Authorization: Bearer <secret>`.
    Bearer,
    /// `Authorization: Basic <base64 of the secret>`: the secret is
    /// `user:password`, as RFC 7617 joins them.
    Basic,
    /// AWS Signature Version 4 (chunk 7.7c): each request signed with the
    /// secret access key under the access key id, both from the
    /// credential's source.
    AwsSigV4,
    /// The secret alone, in the header the connection's
    /// [`ConnectionPlan::credential_header`] names (chunk 5.5v7), as
    /// Anthropic's `x-api-key`.
    Header,
    /// The secret alone, as the field of a form-encoded body the
    /// connection's [`ConnectionPlan::credential_field`] names (chunk C5b),
    /// as Cloudflare Turnstile's, hCaptcha's and reCAPTCHA's `secret`:
    /// added to the body that goes out and to nothing shown of it.
    FormField,
}

/// How a provider's bodies are sent (area 11, `protocol:`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Protocol {
    /// JSON over HTTP, each operation at its method and path.
    #[default]
    JsonHttp,
    /// AWS's JSON protocol (chunk 7.7c): every operation a `POST` to `/`
    /// with `Content-Type: application/x-amz-json-1.0`, named by
    /// `X-Amz-Target: <target>.<Operation>`.
    AwsJson,
    /// A body form-encoded (`application/x-www-form-urlencoded`), its
    /// members as [`form_pairs`] flattens them, the answer JSON (chunk K2).
    FormHttp,
    /// A body of parts (`multipart/form-data`): each of the input's members
    /// a part named by its spelling, a file part for each member
    /// [`OperationPlan::files`] names, the rest text as a form's members are
    /// (chunk K2); the answer JSON.
    MultipartHttp,
}

/// The placeholder a package's host holds, filled from one of its
/// settings (area 11, "How the API is reached"; chunk K2):
/// `"https://{project_ref}.supabase.co"`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct HostFill {
    /// The setting's name, `project_ref`, as the host writes it.
    pub name: String,
    pub value: HostValue,
}

/// Where a host's placeholder's value comes from: a setting the
/// connection reads, by number, or text written in `app.jadpo` or given
/// as the package setting's default.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum HostValue {
    Setting(u32),
    Written(String),
}

/// `host` with its placeholder `{name}` filled with `value` (chunk K2):
/// `None` when the value isn't one DNS label of letters, digits and
/// hyphens, at most 63 long and neither starting nor ending with a hyphen,
/// so a setting can never move a call to another host, port or path.
pub fn filled_host(host: &str, name: &str, value: &str) -> Option<String> {
    let label = !value.is_empty()
        && value.len() <= 63
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-');
    let placeholder = format!("{{{name}}}");
    (label && host.contains(&placeholder)).then(|| host.replacen(&placeholder, value, 1))
}

/// The placeholder a host holds, `project_ref` of
/// `"https://{project_ref}.supabase.co"`, and whether it holds just one,
/// in its host name: `Err` with what is wrong otherwise.
pub fn host_placeholder(host: &str) -> Result<Option<String>, &'static str> {
    let opens = host.matches('{').count();
    let closes = host.matches('}').count();
    if opens == 0 && closes == 0 {
        return Ok(None);
    }
    if opens != 1 || closes != 1 {
        return Err("holds more than one placeholder");
    }
    let start = host.find('{').unwrap_or_default();
    let end = host.find('}').unwrap_or_default();
    if end < start {
        return Err("isn't a placeholder");
    }
    let name = &host[start + 1..end];
    let named = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        && name.starts_with(|c: char| c.is_ascii_lowercase());
    if !named {
        return Err("isn't a setting's name");
    }
    let authority = host
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let name_part = authority
        .rsplit_once(':')
        .map_or(authority, |(name, _)| name);
    if !name_part.contains(&format!("{{{name}}}")) {
        return Err("is outside its host name");
    }
    Ok(Some(name.to_string()))
}

/// A JSON object's members as a form's pairs (chunk K2), the way Stripe
/// and every Rack, PHP and `qs` reader takes them: text as it is, a number
/// as `number` gives it, a flag as `true` or `false`; a member that is
/// `null` left out; an object's members as `name[member]`, a list's items
/// as `name[0]`, `name[1]`, at any depth.
pub fn form_pairs(
    members: &serde_json::Map<String, serde_json::Value>,
    number: &dyn Fn(&[String], &serde_json::Number) -> String,
) -> Vec<(String, String)> {
    fn walk(
        name: &str,
        at: &mut Vec<String>,
        value: &serde_json::Value,
        number: &dyn Fn(&[String], &serde_json::Number) -> String,
        out: &mut Vec<(String, String)>,
    ) {
        match value {
            serde_json::Value::Null => {}
            serde_json::Value::Bool(flag) => out.push((name.to_string(), flag.to_string())),
            serde_json::Value::Number(n) => out.push((name.to_string(), number(at, n))),
            serde_json::Value::String(text) => out.push((name.to_string(), text.clone())),
            serde_json::Value::Array(items) => {
                for (place, item) in items.iter().enumerate() {
                    at.push(place.to_string());
                    walk(&format!("{name}[{place}]"), at, item, number, out);
                    at.pop();
                }
            }
            serde_json::Value::Object(inner) => {
                for (member, item) in inner {
                    at.push(member.clone());
                    walk(&format!("{name}[{member}]"), at, item, number, out);
                    at.pop();
                }
            }
        }
    }
    let mut out = Vec::new();
    for (member, value) in members {
        let mut at = vec![member.clone()];
        walk(member, &mut at, value, number, &mut out);
    }
    out
}

/// A provider's `aws: { service: target: }` (chunk 7.7c): the service
/// name its requests are signed for, `sqs`, and the prefix its operations
/// are named under in `X-Amz-Target`, `AmazonSQS`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AwsPlan {
    pub service: String,
    pub target: Option<String>,
}

/// Where a connection's API is (area 11, "Where an API is").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Address {
    /// The package's `hosts:`, chosen by the `ProviderEnvironment` setting
    /// numbered `environment`.
    Hosts {
        live: Option<String>,
        sandbox: Option<String>,
        environment: u32,
    },
    /// The connection's `host:`, the `Url` setting numbered here.
    Setting(u32),
    /// A service Jadpo runs (`runs:`, chunk K11), at the address the host
    /// that started it hands the connection: the plan's
    /// [`ConnectionPlan::service`] says what it runs.
    Service,
    /// None that can be read: a setting it needs isn't declared.
    Unknown,
}

/// A provider's `idempotency:` as a call needs it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct IdempotencyPlan {
    /// The header the key goes in.
    pub header: String,
    /// The longest key the provider takes: the derived key is cut to it.
    pub max_length: Option<u32>,
    /// The provider's code for a key whose first request is still
    /// running: wait and send again (area 12, "One runner per record").
    pub in_use: Option<String>,
    /// The provider's code for a key sent with a different request.
    pub reused: Option<String>,
    /// How long the provider keeps a key, in milliseconds (`window:`): a
    /// step in doubt is sent again under its key only within it (area 11,
    /// "Keys and windows"; chunk 7.5b).
    pub window_ms: Option<u64>,
    /// The provider's code for "the first attempt failed and the key can't
    /// be used again" (`new_key_on:`): sent again under the next key.
    pub new_key_on: Option<String>,
    /// Whether the provider replays a failed answer under the same key
    /// (`replays_failures: true`), so a `5xx` it answered parks the step.
    pub replays_failures: bool,
}

/// How calls through one connection to a provider package are made: its
/// entry's driver in the plan's connections table, which holds its name.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ConnectionPlan {
    /// The package's name and version, `AcmeCouriers.v1`.
    pub package: String,
    pub address: Address,
    /// How its credential is sent and where it comes from.
    pub credential: Option<CredentialPlan>,
    /// The header [`CredentialScheme::Header`] sends the credential in.
    pub credential_header: Option<String>,
    /// The form field [`CredentialScheme::FormField`] sends the credential
    /// in (chunk C5b).
    #[serde(default)]
    pub credential_field: Option<String>,
    /// The header the provider's answers carry a request ID in, as its
    /// package's `request_id_header:` names it (chunk O2): kept on each
    /// call's span.
    #[serde(default)]
    pub request_id_header: Option<String>,
    /// Whether its calls carry the work's trace context as `traceparent`
    /// (area 16; chunk O8): its name is one `telemetry: { trusted_apps:
    /// }` lists, another app of the installation. Every other provider is
    /// sent none.
    #[serde(default)]
    pub trace_context: bool,
    /// The fixed headers every request carries, each its name and value
    /// (chunk 5.5v7).
    pub headers: Vec<(String, String)>,
    /// How its bodies are sent, and, for an AWS API, what its requests are
    /// signed for and named under (chunk 7.7c).
    pub protocol: Protocol,
    pub aws: Option<AwsPlan>,
    /// How long a call waits for its answer, in milliseconds.
    pub timeout_ms: u64,
    /// How a call that may be sent again is retried (chunk 7.2c2).
    pub retry: RetryPlan,
    pub idempotency: Option<IdempotencyPlan>,
    /// Where a failed answer's code is, dotted from its root.
    pub error_code: Option<String>,
    /// The operations `jadpo dev` lets through to the provider's sandbox,
    /// `pickups.create` (area 11, "Provider calls in development"; chunk
    /// 7.2d); every other call there is faked.
    pub sandbox: Vec<String>,
    /// The placeholders its package's hosts hold and what fills each
    /// (chunk K2); empty when they hold none.
    #[serde(default)]
    pub host_fills: Vec<HostFill>,
    /// How many of its calls go out at once per app instance (area 11,
    /// "Calling"; chunk 7.6c): its package's `max_concurrent:`, or the
    /// connection's lower one; `None` for no cap.
    pub max_concurrent: Option<u32>,
    /// The service Jadpo runs for it, when its package has `runs:` and the
    /// connection gives no `host:` (chunk K11).
    #[serde(default)]
    pub service: Option<crate::services::ServicePlan>,
}

impl ConnectionPlan {
    /// The settings where its calls go are read from, by number: its
    /// environment's or its `host:`'s, and the one filling its host's
    /// placeholder (chunk K2).
    pub fn address_settings(&self) -> Vec<u32> {
        let address = match &self.address {
            Address::Hosts { environment, .. } => Some(*environment),
            Address::Setting(at) => Some(*at),
            Address::Service | Address::Unknown => None,
        };
        let fills = self.host_fills.iter().filter_map(|fill| match fill.value {
            HostValue::Setting(at) => Some(at),
            HostValue::Written(_) => None,
        });
        address.into_iter().chain(fills).collect()
    }
}

/// One part of an operation's path.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PathPart {
    Fixed(String),
    /// A placeholder: the input's member of this spelling on the wire.
    Field(String),
}

/// Whether a provider's refusal with `status` can be one of an
/// operation's failures (area 11, "A provider's failures";
/// decided 2026-11-07): a `4xx` the package driver doesn't read first, as
/// a rejected credential (`401`, `403`) or a call that did nothing (`408`,
/// `429`).
pub fn is_failure_status(status: u16) -> bool {
    (400..=499).contains(&status) && !matches!(status, 401 | 403 | 408 | 429)
}

/// How a provider answers one of an operation's failures (area 11, "A provider's failures"; decided 2026-11-07): its Jadpo code, the
/// status it refuses with (`wire_status:`) and its own text for it at
/// `error_code:` (`wire_name:`). A failure that gives neither is read by its
/// code.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FailureMatch {
    pub code: String,
    pub status: Option<u16>,
    pub text: Option<String>,
}

/// The code of the failure among `failures` that a refusal with `status`
/// is, whose text at `error_code:` is `raw` as the provider wrote it and
/// `code` as a failure's code reads it (the same text but for AWS's error
/// types): the most specific first, a failure's status and text, then its
/// text (its code, where it gives no `wire_name:` or status), then its
/// status alone. `None` when none matches.
pub fn matched_failure<'a>(
    failures: &'a [FailureMatch],
    status: u16,
    raw: Option<&str>,
    code: Option<&str>,
) -> Option<&'a str> {
    let both = failures.iter().find(|failure| {
        failure.status == Some(status) && failure.text.is_some() && failure.text.as_deref() == raw
    });
    let text = || {
        failures.iter().find(|failure| {
            failure.status.is_none()
                && match &failure.text {
                    Some(text) => Some(text.as_str()) == raw,
                    None => code.is_some_and(|code| code == failure.code),
                }
        })
    };
    let alone = || {
        failures
            .iter()
            .find(|failure| failure.status == Some(status) && failure.text.is_none())
    };
    both.or_else(text)
        .or_else(alone)
        .map(|failure| failure.code.as_str())
}

/// An operation an application calls.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct OperationPlan {
    /// Its connection's number: its place in the plan's connections
    /// table (chunk 8.1d).
    pub connection: u32,
    /// `bookings.create`.
    pub name: String,
    pub method: HttpMethod,
    pub path: Vec<PathPart>,
    /// Its input type's number in the plan's JSON table.
    pub input: Option<u32>,
    /// Its output type's number in the plan's JSON table; `None` when it
    /// gives nothing.
    pub output: Option<u32>,
    /// The answer as sent, `wire_output:`'s number in the plan's JSON
    /// table, and the identity key of the package's function, `decode:`,
    /// that turns it into the output (chunk 7.2c2).
    pub decode: Option<(u32, String)>,
    /// Where the real object is in an envelope, dotted.
    pub output_at: Option<String>,
    /// A `200` answer that is really a failure: the place, dotted, and
    /// the JSON value that marks it.
    pub failed_when: Option<(String, String)>,
    /// Whether it may be sent again: safe when it changes nothing or is
    /// marked idempotent without a key, keyed when it takes its package's
    /// key, unkeyed otherwise.
    pub repeat: Repeat,
    /// Whether it changes something (`changes: true`): a step of an action
    /// with several changing calls from the first such call on (chunk
    /// 7.5b).
    pub changes: bool,
    /// The identity keys of the package failures it answers with, whose
    /// codes the provider's error code is matched against.
    pub failures: Vec<String>,
    /// The input's members, by their spellings, that
    /// [`Protocol::MultipartHttp`] sends as file parts: those holding
    /// `Bytes`, `FileContents` or a `File`, written as Base64 in the input's
    /// JSON (chunk K2).
    #[serde(default)]
    pub files: Vec<String>,
    /// Whether its answer is read whole (area 11, "Decoding"; chunk C6c):
    /// its `output:` is `Bytes`, so a success's whole body is its value,
    /// carried, recorded and faked as the JSON text of its Base64, as
    /// Jadpo's contract writes `Bytes`.
    #[serde(default)]
    pub whole: bool,
}

/// What the call at one site needs (chunk 7.2c2): the operation it calls,
/// by number (chunk 8.1d2), the fields of its output its code reads, the
/// only ones decoded, and whether its `attempt` maps `timed_out:`.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    jadpo_std_derive::Blank,
    jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct CallSite {
    pub called: Called,
    /// The output's fields read, by name; `None` when the whole value is
    /// used (returned, passed on, or anything but a field read).
    pub reads: Option<Vec<String>>,
    /// Whether a timeout is the call's `timed_out` failure, which its
    /// `attempt` maps, rather than the runtime's `unavailable`.
    pub timed_out: bool,
    /// Whether the call is safe to send again whatever its operation says:
    /// a published event's, whose message carries the event's id, so a
    /// receiver that keeps ids keeps it once (chunk J5b).
    #[serde(default)]
    pub again: bool,
    /// Whether its `attempt` maps `grant_missing:` or `grant_revoked:`, a
    /// call through a grant's conditions (chunk K12b): where it maps
    /// neither, either is a fault naming the call.
    #[serde(default)]
    pub grant: bool,
}

/// The operation a call's site calls (chunk 8.1d2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Called {
    /// Its number in the plan's provider operations.
    Operation(u32),
    /// A package action's call of its package's own operation (chunk
    /// 7.6): the operation's place among its package's operations, which
    /// goes through the connection the action was called through, from
    /// that connection's first ([`ProviderPlan::first`]).
    Own(u32),
}

impl Default for Called {
    /// No operation the plan has.
    fn default() -> Called {
        Called::Operation(u32::MAX)
    }
}

/// How a provider signs its webhooks (area 11, "Receiving from outside";
/// chunk 7.7): the built-in schemes, extended by Jadpo releases, each
/// checked over the request's raw body.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum SignatureScheme {
    /// Stripe's `Stripe-Signature: t=<seconds>,v1=<hex>`: HMAC-SHA-256 of
    /// `<t>.<body>` under the secret as written.
    Stripe,
    /// Standard Webhooks (Svix and others): `webhook-id`,
    /// `webhook-timestamp` and `webhook-signature: v1,<base64>`, or the
    /// same headers under `svix-`; HMAC-SHA-256 of `<id>.<timestamp>.<body>`
    /// under the Base64 after the secret's `whsec_`.
    StandardWebhooks,
    /// HMAC-SHA-256 of the body under the secret, in the header named here,
    /// as hex or Base64, with or without a leading `sha256=`. It carries
    /// no time, so no age is checked.
    HmacSha256 { header: String },
    /// No signature: HTTP basic authentication with the secret as
    /// `user:password` (Postmark).
    Basic,
    /// Twilio's `X-Twilio-Signature`: the Base64 of the HMAC-SHA1, under
    /// the account's auth token, of the URL it requested followed by each
    /// form member's name and value, sorted by name (chunk 7.7b). The body
    /// is a form; no time is signed.
    Twilio,
    /// Slack's `X-Slack-Signature: v0=<hex>`: HMAC-SHA-256 of
    /// `v0:<X-Slack-Request-Timestamp>:<body>` under the signing secret
    /// (chunk 7.7b).
    Slack,
    /// AWS SNS: the message's own `Signature`, RSA over its listed members
    /// with SHA-1 (`SignatureVersion` 1) or SHA-256 (2), by the
    /// certificate at its `SigningCertURL` on one of AWS's SNS hosts,
    /// fetched by the runtime; the secret is the topic's ARN, which the
    /// message must come from (chunk 7.7b).
    Sns,
}

impl SignatureScheme {
    /// Every scheme, by its name after `SignatureScheme.`.
    pub const BUILT: [&'static str; 7] = [
        "stripe",
        "standard_webhooks",
        "hmac_sha256",
        "basic",
        "twilio",
        "slack",
        "sns",
    ];

    /// The scheme called `name`, with `header` for `hmac_sha256`.
    pub fn from_name(name: &str, header: Option<&str>) -> Option<SignatureScheme> {
        Some(match name {
            "stripe" => SignatureScheme::Stripe,
            "standard_webhooks" => SignatureScheme::StandardWebhooks,
            "hmac_sha256" => SignatureScheme::HmacSha256 {
                header: header?.to_string(),
            },
            "basic" => SignatureScheme::Basic,
            "twilio" => SignatureScheme::Twilio,
            "slack" => SignatureScheme::Slack,
            "sns" => SignatureScheme::Sns,
            _ => return None,
        })
    }

    /// Whether its webhooks' bodies are forms rather than JSON: Twilio's.
    pub fn form_body(&self) -> bool {
        matches!(self, SignatureScheme::Twilio)
    }
}

/// How a provider checks an address before it sends to it (area 11,
/// "Handshakes"; chunk 7.7b): built-in rules the runtime answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WebhookHandshake {
    /// AWS SNS's `SubscriptionConfirmation`: signed as every SNS message
    /// is, from the connection's topic, and confirmed by visiting its
    /// `SubscribeURL` on AWS's SNS host.
    Sns,
    /// Slack's `url_verification`: signed, and answered with its
    /// `challenge`.
    Slack,
    /// Microsoft Graph's validation: a `POST` with `validationToken` in
    /// its query, unsigned, answered with the token as plain text.
    MicrosoftGraph,
}

impl WebhookHandshake {
    /// Every handshake, by its name after `WebhookHandshake.`.
    pub const NAMED: [&'static str; 3] = ["sns", "slack", "microsoft_graph"];

    pub fn from_name(name: &str) -> Option<WebhookHandshake> {
        Some(match name {
            "sns" => WebhookHandshake::Sns,
            "slack" => WebhookHandshake::Slack,
            "microsoft_graph" => WebhookHandshake::MicrosoftGraph,
            _ => return None,
        })
    }

    /// The scheme its provider signs with, when it needs one: SNS's
    /// confirmation is signed as its messages are, Slack's challenge as
    /// its events are.
    pub fn scheme(self) -> Option<&'static str> {
        match self {
            WebhookHandshake::Sns => Some("sns"),
            WebhookHandshake::Slack => Some("slack"),
            WebhookHandshake::MicrosoftGraph => None,
        }
    }
}

/// One connection's webhooks: where the runtime receives them, how they
/// are signed, where each event's id, type and time are in its body, the
/// events its package declares, and the store they are kept in.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WebhookPlan {
    /// The connection's name in `connections:`, `payments`.
    pub connection: String,
    /// The generated route's path, by segment: the `webhooks` API's
    /// prefix, then the connection's name.
    pub segments: Vec<String>,
    pub scheme: SignatureScheme,
    /// The check its provider makes of the address first, if any (chunk
    /// 7.7b).
    pub handshake: Option<WebhookHandshake>,
    /// The number of the secret setting the signature is checked with.
    pub secret: u32,
    /// Where the provider's event id, its event type and the time the
    /// event happened are in the body, dotted from its root; `occurred_at`
    /// is `None` when the provider gives none there.
    pub event_id: String,
    pub event_type: String,
    pub occurred_at: Option<String>,
    /// The header each delivery carries the provider's request ID in, as
    /// its package's `webhooks: { request_id_header: }` names it (chunk
    /// O2): kept on the request's root span.
    #[serde(default)]
    pub request_id_header: Option<String>,
    /// The store the events and the ids already received are kept in.
    pub store: String,
    /// Each event the package declares, by its `wire_name:`.
    pub events: Vec<WebhookEvent>,
}

/// An event a provider's webhook carries (chunk 7.7).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WebhookEvent {
    /// The type the provider names it with in `event_type:`'s place,
    /// `payment_intent.succeeded`.
    pub wire_name: String,
    /// The event type's identity key, which its outbox row records.
    pub key: String,
    /// Its number in the plan's JSON table: the body is read with its
    /// codec, and its payload kept with it.
    pub number: u32,
    /// The answer it waits for, when its package names a `reply:` (chunk
    /// 7.7b): the event isn't kept in the outbox, its answering action
    /// runs inside the request instead.
    pub reply: Option<WebhookReply>,
}

/// How a webhook that needs a reply is answered (area 11, "Webhooks that
/// need a reply"; chunk 7.7b).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WebhookReply {
    /// The identity key of the app's action the connection's `replies:`
    /// names, which takes the event and returns the reply.
    pub action: String,
    /// The reply type's number in the plan's JSON table, which the package
    /// encodes the reply with.
    pub number: u32,
    /// The root element's name when the package's provider takes its
    /// replies as XML, `reply_format: ReplyFormat.xml` (area 11, "Replies
    /// in XML"; chunk L2d): the reply type's own `wire_name:`, or its name.
    /// `None` for a reply sent as JSON.
    #[serde(default)]
    pub xml: Option<String>,
}

/// The XML declaration every reply written as XML starts with (chunk
/// L2d): version 1.0, in UTF-8, with no document type after it.
pub const XML_DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";

/// Whether `name` may name an element or an attribute an XML reply writes
/// (chunk L2d): a letter or `_`, then letters, digits, `_`, `-` and `.`,
/// with no `:` (no namespaces) and not starting with `xml` in any case,
/// which XML keeps for itself. The checker holds every spelling to it, and
/// the writer checks again.
pub fn xml_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && !name
            .get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case("xml"))
}

/// `address` when a call may be sent to it (area 11, question 9): HTTPS,
/// or plain HTTP to this machine, which is how a test reaches its server;
/// a host and an optional port and path, with no credentials, query or
/// fragment of its own. The runtime holds every provider call to it, and
/// `ai:`'s local driver too (area 21; chunk 5.5v3).
pub fn sendable(address: &str) -> Option<String> {
    let address = address.trim();
    let (secure, rest) = if let Some(rest) = address.strip_prefix("https://") {
        (true, rest)
    } else {
        (false, address.strip_prefix("http://")?)
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || rest.contains(['?', '#']) {
        return None;
    }
    let host = if let Some(inner) = authority.strip_prefix('[') {
        format!("[{}]", inner.split(']').next().unwrap_or_default())
    } else {
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host)
            .to_string()
    };
    if host.is_empty() {
        return None;
    }
    let host = host.to_ascii_lowercase();
    // The host read as an address, never by its first label, so a name
    // like `127.api.example.com` is somewhere else.
    let loopback = host == "localhost"
        || host
            .strip_prefix('[')
            .and_then(|inner| inner.strip_suffix(']'))
            .and_then(|inner| inner.parse::<std::net::Ipv6Addr>().ok())
            .is_some_and(|ip| ip.is_loopback())
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    (secure || loopback).then(|| address.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host's placeholder is one, in its host's name, named as a setting
    /// is; it is filled only with one DNS label (chunk K2).
    #[test]
    fn a_hosts_placeholder_is_one_dns_label_in_its_name() {
        assert_eq!(
            host_placeholder("https://{project_ref}.supabase.co"),
            Ok(Some("project_ref".into()))
        );
        assert_eq!(host_placeholder("https://api.example"), Ok(None));
        assert!(host_placeholder("https://{a}.{b}.example").is_err());
        assert!(host_placeholder("https://api.example/{a}").is_err());
        assert!(host_placeholder("https://api.example:{port}").is_err());
        assert!(host_placeholder("https://{Ref}.example").is_err());
        let host = "https://{project_ref}.supabase.co";
        assert_eq!(
            filled_host(host, "project_ref", "abc-123").as_deref(),
            Some("https://abc-123.supabase.co")
        );
        for bad in ["", "-a", "a-", "a.b", "a/b", "a:1", "a@b", &"a".repeat(64)] {
            assert_eq!(filled_host(host, "project_ref", bad), None, "{bad}");
        }
    }

    /// A form's pairs nest an object's members and a list's items in
    /// brackets and leave `null` out (chunk K2).
    #[test]
    fn a_forms_pairs_nest_in_brackets() {
        let serde_json::Value::Object(members) = serde_json::json!({
            "amount": 1250,
            "none": null,
            "live": false,
            "card": {"num": "4242", "tags": ["a", {"b": 1}]}
        }) else {
            panic!("an object");
        };
        let pairs = form_pairs(&members, &|_, number| number.to_string());
        assert_eq!(
            pairs,
            [
                ("amount".to_string(), "1250".to_string()),
                ("card[num]".to_string(), "4242".to_string()),
                ("card[tags][0]".to_string(), "a".to_string()),
                ("card[tags][1][b]".to_string(), "1".to_string()),
                ("live".to_string(), "false".to_string()),
            ]
        );
    }

    /// Plain HTTP goes only to this machine, the host read as an address
    /// (chunk 8.4d): a name whose first label is `127` is elsewhere.
    #[test]
    fn plain_http_is_sendable_only_to_this_machine() {
        for here in [
            "http://localhost:8080/v1",
            "http://127.0.0.1:9000",
            "http://127.4.5.6/x",
            "http://[::1]:8080/",
        ] {
            assert!(sendable(here).is_some(), "{here}");
        }
        for elsewhere in [
            "http://127.api.example.com/v1",
            "http://127.0.0.1.example.com/",
            "http://127.1.2.3.4/",
            "http://[::2]/",
            "http://api.example.com/",
        ] {
            assert_eq!(sendable(elsewhere), None, "{elsewhere}");
        }
        assert!(sendable("https://127.api.example.com/v1").is_some());
    }

    /// The names the importer and `package.standard_candidate` read a
    /// field's meaning from, and the parts `wire_parts:` takes.
    #[test]
    fn names_and_parts_say_what_a_field_may_be() {
        assert!(time_named("created") && time_named("paid_at") && time_named("start_time"));
        assert!(!time_named("opened") && !time_named("_at") && !time_named("attempts"));
        assert!(amount_named("amount") && amount_named("cents") && !amount_named("amount_due"));
        assert!(amount_like("amount_due") && amount_like("total_amount") && !amount_like("count"));
        assert!(currency_named("currency_code") && !currency_named("country"));
        assert!(latitude_named("lat") && longitude_named("lng") && !latitude_named("lng"));
        assert_eq!(wire_parts("Money"), Some(vec!["amount", "currency"]));
        assert_eq!(wire_parts("Point"), Some(vec!["latitude", "longitude"]));
        assert_eq!(wire_parts("InstantRange"), Some(vec!["start", "end"]));
        assert_eq!(wire_parts("Email"), None);
    }

    /// The text `package.standard_candidate` flags, by name and by the
    /// object's other fields, and what it leaves alone.
    #[test]
    fn text_named_like_a_person_says_what_it_may_be() {
        use TextCandidate::*;
        let email = ["from", "to", "subject", "html", "text"];
        assert_eq!(text_candidate("from", &email), Some(Mailbox));
        assert_eq!(text_candidate("to", &email), Some(Mailbox));
        assert!(matches!(
            text_candidate("subject", &email),
            Some(FreeText(_))
        ));
        assert!(matches!(text_candidate("html", &email), Some(FreeText(_))));
        assert_eq!(text_candidate("cc", &["cc", "to"]), Some(Mailbox));
        // A conversion's `from` and `to` aren't an email's.
        assert_eq!(text_candidate("from", &["from", "to", "amount"]), None);
        assert_eq!(text_candidate("text", &["text", "id"]), None);
        assert_eq!(text_candidate("customer_email", &[]), Some(Email));
        assert_eq!(text_candidate("email", &[]), Some(Email));
        assert_eq!(text_candidate("email_subject", &[]), None);
        assert_eq!(text_candidate("first_name", &[]), Some(GivenName));
        assert_eq!(text_candidate("surname", &[]), Some(FamilyName));
        assert_eq!(text_candidate("full_name", &[]), Some(WholeName));
        assert_eq!(text_candidate("name", &[]), None);
        assert_eq!(text_candidate("phone_number", &[]), Some(Phone));
        assert_eq!(text_candidate("billing_phone", &[]), Some(Phone));
        assert_eq!(text_candidate("_phone", &[]), None);
        assert_eq!(
            text_candidate("content", &["role", "content"]),
            Some(FreeText("a message's content"))
        );
        assert_eq!(text_candidate("content", &["content", "filename"]), None);
        assert!(matches!(
            text_candidate("prompt", &["model", "prompt"]),
            Some(FreeText(_))
        ));
        assert_eq!(text_candidate("prompt", &["prompt"]), None);
    }

    /// A call's site names its operation by number, and a package action's
    /// own operation by its place, from the first of the connection the
    /// action was called through (chunk 8.1d2).
    #[test]
    fn a_call_finds_its_operation_by_number() {
        let op = |connection: u32, name: &str| OperationPlan {
            connection,
            name: name.into(),
            method: HttpMethod::Get,
            path: Vec::new(),
            input: None,
            output: None,
            decode: None,
            output_at: None,
            failed_when: None,
            repeat: Repeat::Safe,
            changes: false,
            failures: Vec::new(),
            files: Vec::new(),
            whole: false,
        };
        let plan = ProviderPlan {
            operations: vec![
                op(2, "a.list"),
                op(2, "a.get"),
                op(0, "a.list"),
                op(0, "a.get"),
            ],
            first: vec![2, u32::MAX, 0],
            ..ProviderPlan::default()
        };
        assert_eq!(plan.called(Called::Operation(1), None), Some(1));
        assert_eq!(plan.called(Called::Own(1), Some(0)), Some(3));
        assert_eq!(plan.called(Called::Own(1), Some(2)), Some(1));
        // Past the connection's own, through no connection, or one that
        // isn't a package's.
        assert_eq!(plan.called(Called::Own(2), Some(2)), None);
        assert_eq!(plan.called(Called::Own(0), None), None);
        assert_eq!(plan.called(Called::Own(0), Some(1)), None);
    }
}
