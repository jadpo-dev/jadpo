//! The `email` capability's plan (area 16, "Email"; chunk 7.3): plain data
//! `jadpo-plan` decides and the runtime sends from, so both executors send
//! an email the same way.
//!
//! An email is emitted as an event is, and its delivery hands it to the
//! connection `application { email: }` names once its action commits. At
//! send, the runtime renders it whole: the callables its `.html` and
//! `.txt` templates became, given its fields, each wrapped in the shared
//! layout's; its subject, its member in its domain's language files, in
//! its locale; and each `File` field read from its store as an
//! attachment. The connection's driver is sent the message
//! ([`MESSAGE_FIELDS`]) and answers whether it went.

use crate::LocalePlan;
use crate::translation::TranslationEntry;

/// The operation a connection that fills `email` is sent a message with.
pub const SEND: &str = "send";

/// The generated namespace a test reads the mail it sent through:
/// `email.sent` (area 16, "Email"; chunk 7.3c).
pub const NAMESPACE: &str = "email";

/// The built-in type each email `email.sent` lists is.
pub const SENT_EMAIL: &str = "SentEmail";

/// What a `SentEmail` holds, in order: the address it went to, the one it
/// is from, its subject, its HTML and its text (each `none` without that
/// template), every link in it, each attachment's file name, and, for the
/// sign-in email, the link's token and the code it carries (`none` for
/// any other), which a route test posts to the confirmation (area 8, "In
/// development and tests"); the address check's token; and a bulk email's
/// unsubscribe token, which a route test posts to `POST
/// /email/unsubscribe` (chunk L2e).
pub const SENT_EMAIL_FIELDS: [&str; 11] = [
    "to",
    "from",
    "subject",
    "html",
    "text",
    "links",
    "attachments",
    "sign_in_token",
    "sign_in_code",
    "privacy_token",
    "unsubscribe_token",
];

/// The fields a caught sign-in email's message carries beside its parts,
/// only where the host catches the mail in place of sending it: the
/// link's token and the code, read back as `SentEmail`'s.
pub const SIGN_IN_TOKEN: &str = "sign_in_token";
pub const SIGN_IN_CODE: &str = "sign_in_code";

/// The field a caught address-check email's message carries beside its
/// parts, for a route test to post to the confirmation (area 15).
pub const PRIVACY_TOKEN: &str = "privacy_token";

/// The fields of the message the runtime sends a driver, in order:
/// `from`, `to`, `subject`, `html` (`none` without an `.html` template),
/// `text` (`none` without a `.txt` template) and `attachments`, each a
/// record of [`ATTACHMENT_FIELDS`].
pub const MESSAGE_FIELDS: [&str; 6] = ["from", "to", "subject", "html", "text", "attachments"];

/// The type name the message's record carries.
pub const MESSAGE: &str = "EmailMessage";

/// The base a bulk email's type is declared on (area 16, "Bulk mail";
/// chunk L2e): `type WeeklyDigest = BulkEmailMessage { ... }`. Every rule
/// of an email holds for it; it goes through `email: { bulk: }`'s
/// connection, carries a one-click unsubscribe, and isn't sent to an
/// address that unsubscribed.
pub const BULK_MESSAGE: &str = "BulkEmailMessage";

/// The two parts of a bulk email's message beside [`MESSAGE_FIELDS`]: its
/// `List-Unsubscribe` header's value, `<https://.../email/unsubscribe?token=...>`,
/// and its `List-Unsubscribe-Post` header's, [`ONE_CLICK`] (RFC 8058).
/// A transactional email's message has neither.
pub const LIST_UNSUBSCRIBE: &str = "list_unsubscribe";
pub const LIST_UNSUBSCRIBE_POST: &str = "list_unsubscribe_post";

/// `List-Unsubscribe-Post`'s one value (RFC 8058, section 3.1).
pub const ONE_CLICK: &str = "List-Unsubscribe=One-Click";

/// The name a bulk email's templates read its unsubscribe link by: the
/// frontend's page `bulk: { link: }` names, at the browser origin, with
/// the link's token.
pub const UNSUBSCRIBE_LINK: &str = "unsubscribe_link";

/// The frontend's page an unsubscribe link opens when `bulk: { link: }`
/// names none.
pub const UNSUBSCRIBE_PAGE: &str = "/unsubscribe";

/// The generated route a one-click unsubscribe posts to, and the page's
/// own post: `POST /email/unsubscribe`, the token in its query or in a
/// JSON body.
pub const UNSUBSCRIBE_PATH: [&str; 2] = ["email", "unsubscribe"];

/// What a route test sends that route, as the API record names it.
pub const EMAIL_UNSUBSCRIBE: &str = "EmailUnsubscribe";

/// One attachment's fields: its file name, its media type and its bytes.
pub const ATTACHMENT_FIELDS: [&str; 3] = ["name", "content_type", "content"];

/// The type name an attachment's record carries.
pub const ATTACHMENT: &str = "EmailAttachment";

/// The failure a driver answers with when the server refused the
/// address it was sent to for good (area 11's `EmailFailure`).
pub const RECIPIENT_REJECTED: &str = "recipient_rejected";

/// The failure a driver answers with when the message itself was refused
/// for good (area 11's `EmailFailure`).
pub const MESSAGE_REJECTED: &str = "message_rejected";

/// The port a connection with `driver: Driver.smtp` reaches its server on
/// when it gives none: submission, which Cloudflare Workers allows (area
/// 16, "Email").
pub const SMTP_PORT: u16 = 587;

/// Every email the application sends, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EmailsPlan {
    /// The connection `application { email: { connection: } }` names.
    pub connection: Option<String>,
    /// Who every email is from: `email: { from: }`.
    pub from: Option<Sender>,
    /// Each email type, in key order.
    pub emails: Vec<EmailPlan>,
    /// The shared layout's callables (`shared/emails/layout.html` and
    /// `layout.txt`), each given the rendered body, the subject and the
    /// locale.
    pub layout_html: Option<u32>,
    pub layout_text: Option<u32>,
    /// The locales the application supports, which a subject's wording
    /// falls back through.
    pub locales: Option<LocalePlan>,
    /// How the mail package `connection` names sends a message, when it
    /// is a package's (`provides/email.jadpo`; chunk 7.3c).
    pub package: Option<PackageEmail>,
    /// How bulk mail is sent, when `email: { bulk: }` says (chunk L2e).
    #[serde(default)]
    pub bulk: Option<BulkPlan>,
}

/// `email: { bulk: }` (area 16, "Bulk mail"; chunk L2e): the connection
/// every bulk email goes through, who it is from, where the addresses that
/// unsubscribed are kept, the key its links are signed with, and where its
/// links point.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct BulkPlan {
    pub connection: String,
    /// `bulk: { from: }`, or `email: { from: }`'s when it gives none.
    pub from: Option<Sender>,
    /// How the mail package `connection` names sends a message, when it
    /// is a package's.
    pub package: Option<PackageEmail>,
    /// The database `jadpo_unsubscribes` is kept in.
    pub store: String,
    /// The number of the `SigningKey` setting `signing_key:` reads.
    pub key: Option<u32>,
    /// The number of the `Url` setting the browser session's `origin:`
    /// reads: where both links point.
    pub origin: Option<u32>,
    /// The frontend's page the visible link opens: `/unsubscribe` unless
    /// `link:` says.
    pub link: String,
}

/// A mail package's `provide email` (area 11, "How a package provides
/// one"; chunk 7.3c): the operation a message is sent through, its input
/// built from the message as data, where the provider's id for it is, and
/// how its failures are an email's.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PackageEmail {
    /// `emails.send`.
    pub operation: String,
    /// Its number in the plan's provider operations (chunk 8.1d2).
    pub called: u32,
    /// Each field of its input, by its spelling on the wire.
    pub input: Vec<(String, MailInput)>,
    /// Where the provider's id for the message is in its answer, by field
    /// names.
    pub receipt: Option<Vec<String>>,
    /// Each of the operation's failures, by its code, and the email failure
    /// ([`RECIPIENT_REJECTED`] or [`MESSAGE_REJECTED`]) it is.
    pub failures: Vec<(String, String)>,
    /// The total size of attachments the provider accepts, in bytes: a
    /// message over it is refused before it goes out.
    pub attachments: u64,
}

/// What a mail package's mapping gives one field of its operation's input.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum MailInput {
    /// A part of the message: `from`, `to`, `subject`, `html` or `text`.
    Message(String),
    /// A part of one attachment: `name`, `content` or `content_type`.
    Item(String),
    /// The value of the setting numbered here, from the connection's
    /// setting of the package.
    Setting(u32),
    Text(String),
    Int(i64),
    Bool(bool),
    /// An object's fields, by their wire names.
    Object(Vec<(String, MailInput)>),
    /// The attachments, each as an object of these fields.
    Each(Vec<(String, MailInput)>),
}

impl EmailsPlan {
    /// The email whose type has identity key `key`.
    pub fn email(&self, key: &str) -> Option<&EmailPlan> {
        self.emails.iter().find(|email| email.key == key)
    }

    /// The connections mail goes through: `email:`'s, then bulk mail's.
    pub fn connections(&self) -> impl Iterator<Item = &str> {
        self.connection
            .as_deref()
            .into_iter()
            .chain(self.bulk.as_ref().map(|bulk| bulk.connection.as_str()))
    }

    /// How the mail package `connection` sends a message, when it is a
    /// package's: `email:`'s or bulk mail's.
    pub fn package_of(&self, connection: &str) -> Option<&PackageEmail> {
        match &self.bulk {
            Some(bulk) if bulk.connection == connection => bulk.package.as_ref(),
            _ if self.connection.as_deref() == Some(connection) => self.package.as_ref(),
            _ => None,
        }
    }
}

/// Where `email: { from: }` comes from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Sender {
    /// `config.<name>`, by the setting's number.
    Setting(u32),
    /// An address written in `app.jadpo`.
    Address(String),
}

/// One email type: how its delivery renders it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EmailPlan {
    /// Its type's identity key, which its outbox rows name.
    pub key: String,
    /// As a log names it: `accounts.WelcomeEmail`.
    pub name: String,
    /// Its fields, `to` and `locale` first: what each template callable
    /// is given, in this order, read from the emitted value by name.
    pub fields: Vec<String>,
    /// The callables its `.html` and `.txt` templates became.
    pub html: Option<u32>,
    pub text: Option<u32>,
    /// Its subject: its member in its domain's language files, its
    /// parameters its fields the wording may write, given by name.
    pub subject: Option<TranslationEntry>,
    /// Its `File` fields, each an attachment, in order.
    pub attachments: Vec<String>,
    /// Whether it is bulk mail (`BulkEmailMessage`; chunk L2e): its
    /// templates are given its unsubscribe link after its fields, as
    /// [`UNSUBSCRIBE_LINK`].
    #[serde(default)]
    pub bulk: bool,
    /// For one of Jadpo's own emails (area 16, "Built-in emails"), how
    /// Jadpo writes it; `None` for the application's.
    pub builtin: Option<BuiltinEmail>,
}

/// The identity key Jadpo's own magic-link email's outbox rows name, and
/// the name its delivery's subscriber is known by (area 16, "Built-in
/// emails"; chunk 7.3b).
pub const MAGIC_LINK_EMAIL: &str = "jadpo.MagicLinkEmail";

/// The fields of the magic-link email's outbox payload, in order: the
/// address it goes to, its locale, and the sign-in request whose link and
/// code it carries, which are made as it is sent and kept only as
/// verifiers, so the outbox never holds them.
pub const MAGIC_LINK_EMAIL_FIELDS: [&str; 3] = ["to", "locale", "request"];

/// The built-in type the application's own sign-in email takes its
/// fields from with `pick:` (area 16, "Built-in emails", level 4): the
/// address, the link, the code and how long both work, which Jadpo fills.
/// App code never makes or emits one.
pub const MAGIC_LINK_EMAIL_TYPE: &str = "MagicLinkEmail";

/// `MagicLinkEmail`'s fields, in order, each with the built-in type it
/// is.
pub const MAGIC_LINK_EMAIL_TYPE_FIELDS: [(&str, crate::Builtin); 4] = [
    ("address", crate::Builtin::Email),
    ("sign_in_link", crate::Builtin::Url),
    ("code", crate::Builtin::SignInCode),
    ("expires_in", crate::Builtin::PresentationText),
];

/// The built-in type the action `magic_link: { send: }` names is given
/// (area 16, "Built-in emails", level 5): the address, the link, the code,
/// when both stop working and the locale to write in, made as it runs.
pub const MAGIC_LINK_REQUEST: &str = "MagicLinkRequest";

/// `MagicLinkRequest`'s fields, in order.
pub const MAGIC_LINK_REQUEST_FIELDS: [&str; 5] =
    ["address", "sign_in_link", "code", "expires_at", "locale"];

/// One of Jadpo's own emails, which it writes itself.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum BuiltinEmail {
    /// The magic-link email (area 8, "Magic links"), at level 1: Jadpo's
    /// HTML and text in its own wording, which the application may
    /// reword (level 2), wrapped in the application's layout (level 3).
    MagicLink(MagicLinkEmailPlan),
    /// The address-check email of a data request (area 15, "Self-service
    /// by email"), at level 1, reworded and wrapped as the magic-link
    /// email is.
    PrivacyAddressCheck(PrivacyAddressCheckEmailPlan),
    /// One of the other three privacy emails, each sent on its event.
    PrivacyNotice(PrivacyNoticePlan),
}

/// The three privacy emails sent on an event (area 16, "Every built-in
/// email"), with what each is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PrivacyNotice {
    ExportReady,
    ErasureConfirmed,
    ErasureCompleted,
}

impl PrivacyNotice {
    pub const ALL: [PrivacyNotice; 3] = [
        PrivacyNotice::ExportReady,
        PrivacyNotice::ErasureConfirmed,
        PrivacyNotice::ErasureCompleted,
    ];

    /// As `privacy: { emails: { } }` names it.
    pub fn setting(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => "export_ready",
            PrivacyNotice::ErasureConfirmed => "erasure_confirmed",
            PrivacyNotice::ErasureCompleted => "erasure_completed",
        }
    }

    /// The built-in event it is sent on, whose identity key its plan keys.
    pub fn event(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => crate::http::PRIVACY_EXPORT_READY,
            PrivacyNotice::ErasureConfirmed => crate::http::PRIVACY_ERASURE_SCHEDULED,
            PrivacyNotice::ErasureCompleted => crate::http::PRIVACY_ERASURE_COMPLETED,
        }
    }

    /// The identity key of the event it is sent on.
    pub fn key(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => "jadpo.PrivacyExportReady",
            PrivacyNotice::ErasureConfirmed => "jadpo.PrivacyErasureScheduled",
            PrivacyNotice::ErasureCompleted => "jadpo.PrivacyErasureCompleted",
        }
    }

    /// As a log and its subscriber's key name it.
    pub fn name(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => "jadpo.PrivacyExportEmail",
            PrivacyNotice::ErasureConfirmed => "jadpo.PrivacyErasureConfirmedEmail",
            PrivacyNotice::ErasureCompleted => "jadpo.PrivacyErasureCompletedEmail",
        }
    }

    /// The built-in type an application's own email picks from.
    pub fn email_type(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => "PrivacyExportEmail",
            PrivacyNotice::ErasureConfirmed => "PrivacyErasureConfirmedEmail",
            PrivacyNotice::ErasureCompleted => "PrivacyErasureCompletedEmail",
        }
    }

    /// The built-in type the application's own sending is given.
    pub fn request_type(self) -> &'static str {
        match self {
            PrivacyNotice::ExportReady => "PrivacyExportRequest",
            PrivacyNotice::ErasureConfirmed => "PrivacyErasureConfirmedRequest",
            PrivacyNotice::ErasureCompleted => "PrivacyErasureCompletedRequest",
        }
    }

    /// The notice with event key `key`.
    pub fn with_key(key: &str) -> Option<PrivacyNotice> {
        PrivacyNotice::ALL
            .into_iter()
            .find(|notice| notice.key() == key)
    }
}

/// What a privacy email's built-in types hold beyond a built-in value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filled {
    Of(crate::Builtin),
    /// A list of [`crate::privacy::KEPT_RECORD`].
    Kept,
    /// The `Locale` of the request.
    Locale,
}

/// The fields, in order, of the built-in email or request type called
/// `name` of a privacy email: what an application's own email picks from
/// and its own sending is given.
pub fn privacy_type_fields(name: &str) -> Option<&'static [(&'static str, Filled)]> {
    use crate::Builtin::{Email, Instant, PresentationText, Url};
    match name {
        PRIVACY_ADDRESS_CHECK_EMAIL_TYPE => Some(&[
            ("address", Filled::Of(Email)),
            ("confirm_link", Filled::Of(Url)),
            ("expires_in", Filled::Of(PresentationText)),
        ]),
        PRIVACY_ADDRESS_CHECK_REQUEST => Some(&[
            ("address", Filled::Of(Email)),
            ("confirm_link", Filled::Of(Url)),
            ("expires_at", Filled::Of(Instant)),
            ("locale", Filled::Locale),
        ]),
        "PrivacyExportEmail" => Some(&[
            ("address", Filled::Of(Email)),
            ("download_link", Filled::Of(Url)),
            ("expires_in", Filled::Of(PresentationText)),
        ]),
        "PrivacyExportRequest" => Some(&[
            ("address", Filled::Of(Email)),
            ("download_link", Filled::Of(Url)),
            ("expires_at", Filled::Of(Instant)),
            ("locale", Filled::Locale),
        ]),
        "PrivacyErasureConfirmedEmail" => Some(&[
            ("address", Filled::Of(Email)),
            ("erases_on", Filled::Of(PresentationText)),
            ("cancel_link", Filled::Of(Url)),
        ]),
        "PrivacyErasureConfirmedRequest" => Some(&[
            ("address", Filled::Of(Email)),
            ("erases_at", Filled::Of(Instant)),
            ("cancel_link", Filled::Of(Url)),
            ("locale", Filled::Locale),
        ]),
        "PrivacyErasureCompletedEmail" => {
            Some(&[("address", Filled::Of(Email)), ("kept", Filled::Kept)])
        }
        "PrivacyErasureCompletedRequest" => Some(&[
            ("address", Filled::Of(Email)),
            ("kept", Filled::Kept),
            ("locale", Filled::Locale),
        ]),
        crate::privacy::KEPT_RECORD => Some(&[
            ("name", Filled::Of(PresentationText)),
            ("kept_until", Filled::Of(PresentationText)),
        ]),
        _ => None,
    }
}

/// The built-in event and email types the privacy emails' fields can read
/// from: the built-in types an application's email may `pick:` from.
pub const PRIVACY_EMAIL_TYPES: [&str; 4] = [
    PRIVACY_ADDRESS_CHECK_EMAIL_TYPE,
    "PrivacyExportEmail",
    "PrivacyErasureConfirmedEmail",
    "PrivacyErasureCompletedEmail",
];

/// How Jadpo writes and sends a privacy email that goes out on an event.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PrivacyNoticePlan {
    pub notice: PrivacyNotice,
    /// `application { display_name: }`.
    pub app_name: String,
    /// Jadpo's messages the email is written with, by key.
    pub messages: Vec<TranslationEntry>,
    /// The locales its wording falls back through.
    pub locales: LocalePlan,
    /// `email:`, the application's own email (level 4), by its key.
    pub own: Option<String>,
    /// `send:`, the action that sends it itself (level 5), by callable
    /// number: given its request type.
    pub send: Option<u32>,
}

impl PrivacyNoticePlan {
    /// The message called `key`, without its `jadpo.`.
    pub fn message(&self, key: &str) -> Option<&TranslationEntry> {
        self.messages
            .iter()
            .find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))
    }
}

/// The built-in type of the privacy address-check email (area 16, "Every
/// built-in email"), which an application's own email picks from, and the
/// request its own sending is given.
pub const PRIVACY_ADDRESS_CHECK_EMAIL: &str = "jadpo.PrivacyAddressCheckEmail";
pub const PRIVACY_ADDRESS_CHECK_EMAIL_TYPE: &str = "PrivacyAddressCheckEmail";
pub const PRIVACY_ADDRESS_CHECK_REQUEST: &str = "PrivacyAddressCheckRequest";

/// The fields the runtime keeps the email as: who it goes to, its
/// language and the check it is for.
pub const PRIVACY_ADDRESS_CHECK_EMAIL_FIELDS: [&str; 3] = ["to", "locale", "request"];

/// How Jadpo writes and sends the address-check email.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PrivacyAddressCheckEmailPlan {
    /// The store `jadpo_privacy_address_checks` is in.
    pub store: String,
    /// The setting the browser session's `origin:` reads.
    pub origin: u32,
    /// The frontend path the link opens.
    pub link: String,
    /// How long the link works, in milliseconds.
    pub expires_after_ms: i64,
    /// `application { display_name: }`.
    pub app_name: String,
    /// Jadpo's messages the email is written with, by key.
    pub messages: Vec<TranslationEntry>,
    /// The locales its wording falls back through.
    pub locales: LocalePlan,
    /// `email:`, the application's own email (level 4), by its key.
    pub own: Option<String>,
    /// `send:`, the action that sends it itself (level 5), by callable
    /// number: given a `PrivacyAddressCheckRequest`.
    pub send: Option<u32>,
}

impl PrivacyAddressCheckEmailPlan {
    /// The message called `key`, without its `jadpo.`.
    pub fn message(&self, key: &str) -> Option<&TranslationEntry> {
        self.messages
            .iter()
            .find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))
    }
}

/// How Jadpo writes and sends its magic-link email.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Blank, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MagicLinkEmailPlan {
    /// The store `jadpo_sign_in_requests` is in: the user entity's.
    pub store: String,
    /// The setting the browser session's `origin:` reads, which the link
    /// starts with.
    pub origin: u32,
    /// The frontend path the link opens.
    pub link: String,
    /// How long the link and the code work, in milliseconds.
    pub expires_after_ms: i64,
    /// `application { display_name: }`, which Jadpo's wording names the
    /// application by.
    pub app_name: String,
    /// Jadpo's messages the email is written with, by key
    /// (`jadpo.magic_link_heading`), each given its fields by name and
    /// then `app_name`.
    pub messages: Vec<TranslationEntry>,
    /// The locales its wording falls back through: the application's, or
    /// `en_gb` alone when it declares none.
    pub locales: LocalePlan,
    /// `email:`, the application's own sign-in email (area 16, "Built-in
    /// emails", level 4), by the key of its [`EmailPlan`]: Jadpo fills it
    /// from the link and the code it makes, and sends it in place of its
    /// own.
    pub own: Option<String>,
    /// `send:`, the action that sends the email itself (level 5), by
    /// callable number: given a `MagicLinkRequest` in place of Jadpo
    /// sending anything, run as a subscriber's action is.
    pub send: Option<u32>,
}

impl MagicLinkEmailPlan {
    /// The message called `key`, without its `jadpo.`.
    pub fn message(&self, key: &str) -> Option<&TranslationEntry> {
        self.messages
            .iter()
            .find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))
    }
}

/// Where an SMTP server's name comes from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum SmtpHost {
    /// `config.<name>`, by the setting's number.
    Setting(u32),
    /// A name written in `app.jadpo`.
    Written(String),
}

/// `text` as it goes into an email's HTML template: `&`, `<`, `>`, `"`
/// and `'` written as their character references, so a value is only
/// ever text there, inside an element or an attribute.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escaping_leaves_only_text() {
        assert_eq!(
            escape_html(r#"<a href="x" title='y'>Tom & Jerry</a>"#),
            "&lt;a href=&quot;x&quot; title=&#39;y&#39;&gt;Tom &amp; Jerry&lt;/a&gt;"
        );
        assert_eq!(escape_html("café"), "café");
    }
}
