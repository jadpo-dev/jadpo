//! Jadpo's own text (area 10, "Jadpo's and packages' text"): the messages
//! Jadpo writes itself, which are its failures' wording for client apps, the
//! built-in emails' wording and the wording of its own enums. Each is a
//! member of the root `translations/<locale>.jadpo` file's `jadpo: { }`
//! group, keyed by its name, with the wording Jadpo ships as the default.
//!
//! Jadpo ships its wording in `en_gb` and `en_us`; an app that supports any
//! other locale words the messages of the features it has switched on, in
//! that group. Rewording a message of a feature that is off is an error.
//! Every message may write `{app_name}`, the application's `display_name:`.

use crate::translation::ParamKind;

/// The locales Jadpo ships wording for, as `Locale` variants.
pub const SHIPS_IN: [&str; 2] = ["en_gb", "en_us"];

/// The name of the owner of Jadpo's own messages in the root file.
pub const GROUP: &str = "jadpo";

/// The placeholder every Jadpo message may write: the application's
/// `display_name:`.
pub const APP_NAME: &str = "app_name";

/// What switches a group of messages on. Only the messages of the features
/// an app has on are listed, required in its locales and rewordable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feature {
    /// Any route is served: the failures every request can meet.
    Requests,
    /// A route needs a caller: the failures of signing in.
    SignIn,
    /// The API signs users in (a browser session or an API token).
    UserSignIn,
    /// Tokens from an external identity provider.
    ExternalToken,
    /// The API signs services in (a service key).
    ServiceSignIn,
    /// The API accepts browser sessions, whose writes carry a CSRF token.
    BrowserSession,
    /// The application declares its locales: the wording of `TextDirection`.
    Locales,
    /// Magic-link sign-in (area 8): its email and its failures, on once
    /// `sign_in: { magic_link: }` is declared (chunk 7.3b).
    MagicLink,
    /// Passkeys (area 8, "Passkeys"): their failures.
    Passkey,
    /// Magic links' routes the application writes itself, with
    /// `generate_routes: false` (area 8; chunk 7.3b3): the failure of a
    /// return path `magic_links.request` refuses.
    MagicLinkRoutes,
    /// Sign-in providers (area 8, "Providers"; chunk A7b): the failure of
    /// a sign-in through one, and those it shares with magic links.
    Providers,
    /// A route's `confirm: Confirmation.passkey` (area 8, "Confirm one
    /// request with a passkey"): the failure of a request not confirmed.
    Confirmation,
    /// Data requests (area 15): the address-check email and their
    /// failures, on once `privacy:`'s routes are.
    Privacy,
    /// Outgoing webhooks to the addresses customers register (area 16;
    /// chunk C1b): the failures of registering one, on once an entity
    /// has `webhooks:`.
    OutgoingWebhooks,
    /// Bot protection (area 16, "Bot protection"; chunk C5): the failure
    /// of a request whose challenge token doesn't pass, on once a route
    /// is checked.
    BotCheck,
    /// Acting as an OAuth provider (area 8, "Acting as an OAuth
    /// provider"): the failures of a consent and of registering a client,
    /// on once `oauth_provider:` is declared.
    OAuthProvider,
    /// A journey's page asks for something (area 22; chunk PG6b): what its
    /// form says around the app's own words.
    Forms,
    /// A journey's page signs people in (area 22, "Signing in from a
    /// page"; chunk PG6b).
    PageSignIn,
    /// A page has something for a script to do (area 22, "Pages with a
    /// script"; chunk PG8).
    PageScript,
    /// A page's button leaves for another site (area 22; chunk PG11): what
    /// is said when it can't.
    Leaving,
    /// A page's button asks in a dialog (area 22, "Asking first").
    Dialog,
    /// A row has more buttons than fit beside each other (area 22, "Buttons
    /// in a list").
    Others,
    /// A list is searched by enough to fold away on a phone (area 22,
    /// "General pages").
    Filters,
    /// The links at the top of every page go behind a menu on a narrow
    /// screen (area 22, "A header and footer").
    Menu,
    /// `application { site: }`: the link past what every page has.
    Places,
    /// Pages in several languages: the list a reader picks one from.
    Languages,
    /// A page that leads to a file its record holds.
    PageFiles,
    /// A page that leads to where a place is.
    Map,
    /// A page with a map on it.
    DrawnMap,
    /// `site: { breadcrumbs: true }`.
    Trail,
    /// Several of `site: { notices: }`, which take turns.
    Notices,
    /// Rows laid out as `Layout.row`.
    Sliding,
    /// The app is made for a phone (area 22, "An app for Android"; chunk
    /// PG24): what it says around the words of a page.
    PhoneApp,
    /// That app signs people in with a passkey (area 22, "Signing in from an
    /// app"; chunk PG25).
    PhonePasskey,
}

impl Feature {
    /// The name `jadpo translations builtin` groups the feature's messages
    /// under.
    pub fn heading(self) -> &'static str {
        match self {
            Feature::Requests => "Requests",
            Feature::SignIn => "Signing in",
            Feature::UserSignIn => "Signing users in",
            Feature::ExternalToken => "External identity tokens",
            Feature::ServiceSignIn => "Signing services in",
            Feature::BrowserSession => "Browser sessions",
            Feature::Locales => "Locales",
            Feature::MagicLink => "Magic links",
            Feature::Passkey => "Passkeys",
            Feature::MagicLinkRoutes => "Magic-link routes",
            Feature::Providers => "Sign-in providers",
            Feature::Confirmation => "Confirming a request",
            Feature::Privacy => "Data requests",
            Feature::OutgoingWebhooks => "Outgoing webhooks",
            Feature::BotCheck => "Bot protection",
            Feature::OAuthProvider => "Acting as an OAuth provider",
            Feature::Forms => "Forms",
            Feature::PageSignIn => "Signing in from a page",
            Feature::PageScript => "Pages with a script",
            Feature::Leaving => "Leaving for another site",
            Feature::Dialog => "Asking first",
            Feature::Others => "More buttons",
            Feature::Filters => "Filters",
            Feature::Menu => "A menu on every page",
            Feature::Places => "Getting around",
            Feature::Languages => "Choosing a language",
            Feature::PageFiles => "Files on a page",
            Feature::Map => "Places on a map",
            Feature::DrawnMap => "A map on a page",
            Feature::Trail => "Where a page is",
            Feature::Notices => "Notices that take turns",
            Feature::Sliding => "Rows that slide",
            Feature::PhoneApp => "Phone apps",
            Feature::PhonePasskey => "Passkeys in phone apps",
        }
    }

    /// The word `--json` gives it.
    pub fn word(self) -> &'static str {
        match self {
            Feature::Requests => "requests",
            Feature::SignIn => "sign_in",
            Feature::UserSignIn => "user_sign_in",
            Feature::ExternalToken => "external_token",
            Feature::ServiceSignIn => "service_sign_in",
            Feature::BrowserSession => "browser_session",
            Feature::Locales => "locales",
            Feature::MagicLink => "magic_link",
            Feature::Passkey => "passkey",
            Feature::MagicLinkRoutes => "magic_link_routes",
            Feature::Providers => "providers",
            Feature::Confirmation => "confirmation",
            Feature::Privacy => "privacy",
            Feature::OutgoingWebhooks => "outgoing_webhooks",
            Feature::BotCheck => "bot_check",
            Feature::OAuthProvider => "oauth_provider",
            Feature::Forms => "forms",
            Feature::PageSignIn => "page_sign_in",
            Feature::PageScript => "page_script",
            Feature::Leaving => "leaving",
            Feature::Dialog => "dialog",
            Feature::Others => "others",
            Feature::Filters => "filters",
            Feature::Menu => "menu",
            Feature::Places => "places",
            Feature::Languages => "languages",
            Feature::PageFiles => "page_files",
            Feature::Map => "map",
            Feature::DrawnMap => "drawn_map",
            Feature::Trail => "trail",
            Feature::Notices => "notices",
            Feature::Sliding => "sliding",
            Feature::PhoneApp => "phone_app",
            Feature::PhonePasskey => "phone_passkey",
        }
    }

    /// What switches it on, in a few words.
    pub fn when(self) -> &'static str {
        match self {
            Feature::Requests => "an API serves routes",
            Feature::SignIn => "a route needs a caller",
            Feature::UserSignIn => "an API signs users in",
            Feature::ExternalToken => "an API accepts external identity tokens",
            Feature::ServiceSignIn => "an API signs services in",
            Feature::BrowserSession => "an API accepts browser sessions",
            Feature::Locales => "the application declares its locales",
            Feature::MagicLink => "the application signs users in with magic links",
            Feature::Passkey => "the application signs users in with passkeys",
            Feature::MagicLinkRoutes => "the application writes its own magic-link routes",
            Feature::Providers => "the application signs users in through a provider",
            Feature::Confirmation => "a route asks for a passkey's confirmation",
            Feature::Privacy => "the application takes data requests",
            Feature::OutgoingWebhooks => "an entity's records register webhook addresses",
            Feature::BotCheck => "a route checks a challenge token",
            Feature::OAuthProvider => "the application acts as an OAuth provider",
            Feature::Forms => "a page asks for something",
            Feature::PageSignIn => "a page signs people in",
            Feature::PageScript => "a page has something for a script to do",
            Feature::Leaving => "a page's button leaves for another site",
            Feature::Dialog => "a page's button asks in a dialog",
            Feature::Others => "a row has more than two buttons",
            Feature::Filters => "a page is searched by three things or more",
            Feature::Menu => "the header of every page has links to fold away",
            Feature::Places => "the application says what every page has",
            Feature::Languages => "pages are read in more than one language",
            Feature::PageFiles => "a page shows a file",
            Feature::Map => "a page shows a place",
            Feature::DrawnMap => "a page has a map on it",
            Feature::Trail => "every page shows what is above it",
            Feature::Notices => "every page has several notices",
            Feature::Sliding => "a page has a row that slides",
            Feature::PhoneApp => "the application is made for a phone",
            Feature::PhonePasskey => "its app for a phone signs people in with a passkey",
        }
    }

    pub const ALL: [Feature; 34] = [
        Feature::Requests,
        Feature::SignIn,
        Feature::UserSignIn,
        Feature::ExternalToken,
        Feature::ServiceSignIn,
        Feature::BrowserSession,
        Feature::Locales,
        Feature::MagicLink,
        Feature::Passkey,
        Feature::MagicLinkRoutes,
        Feature::Providers,
        Feature::Confirmation,
        Feature::Privacy,
        Feature::OutgoingWebhooks,
        Feature::BotCheck,
        Feature::OAuthProvider,
        Feature::Forms,
        Feature::PageSignIn,
        Feature::PageScript,
        Feature::Leaving,
        Feature::Dialog,
        Feature::Others,
        Feature::Filters,
        Feature::Menu,
        Feature::Places,
        Feature::Languages,
        Feature::PageFiles,
        Feature::Map,
        Feature::DrawnMap,
        Feature::Trail,
        Feature::Notices,
        Feature::Sliding,
        Feature::PhoneApp,
        Feature::PhonePasskey,
    ];
}

/// What a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Text Jadpo writes for people, such as an email's line.
    Message,
    /// A failure's text for client apps, keyed by its code.
    Failure,
    /// The wording of one of Jadpo's enums, one for each value.
    Enum,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Message => "message",
            Kind::Failure => "failure",
            Kind::Enum => "enum",
        }
    }
}

/// How a message is worded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One wording.
    Plain(&'static str),
    /// One wording for each value of an enum, by the value's name.
    Variants(&'static [(&'static str, &'static str)]),
}

/// Where Jadpo ships a message's wording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ships {
    /// In [`SHIPS_IN`]'s locales.
    English,
    /// In every locale, because the wording is the same in all of them
    /// (the HTML values `ltr` and `rtl`).
    Everywhere,
}

/// One message of Jadpo's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    /// The member that words it: the name in lower_snake_case, or a
    /// failure's code.
    pub key: &'static str,
    pub kind: Kind,
    /// For an enum: its name.
    pub type_name: &'static str,
    pub feature: Feature,
    /// The placeholders it may write besides `{app_name}`.
    pub fields: &'static [(&'static str, ParamKind)],
    /// The `///` description a translator reads.
    pub description: &'static str,
    /// The wording Jadpo ships.
    pub shape: Shape,
    pub ships: Ships,
}

impl Message {
    /// Whether Jadpo ships wording for the locale (a `Locale` variant).
    pub fn ships_in(&self, locale: &str) -> bool {
        match self.ships {
            Ships::English => SHIPS_IN.contains(&locale),
            Ships::Everywhere => true,
        }
    }

    /// The placeholders a wording may write: its fields, then `app_name`.
    pub fn placeholders(&self) -> impl Iterator<Item = (&'static str, ParamKind)> {
        self.fields
            .iter()
            .copied()
            .chain(std::iter::once((APP_NAME, ParamKind::Text)))
    }
}

const fn failure(
    key: &'static str,
    feature: Feature,
    description: &'static str,
    text: &'static str,
) -> Message {
    Message {
        key,
        kind: Kind::Failure,
        type_name: "",
        feature,
        fields: &[],
        description,
        shape: Shape::Plain(text),
        ships: Ships::English,
    }
}

const fn message(
    key: &'static str,
    feature: Feature,
    fields: &'static [(&'static str, ParamKind)],
    description: &'static str,
    text: &'static str,
) -> Message {
    Message {
        key,
        kind: Kind::Message,
        type_name: "",
        feature,
        fields,
        description,
        shape: Shape::Plain(text),
        ships: Ships::English,
    }
}

/// A refusal shared by built-in sign-in methods belongs to each method
/// that can produce it, without switching on unrelated method messages.
impl Message {
    pub fn enabled(&self, features: &std::collections::BTreeSet<Feature>) -> bool {
        features.contains(&self.feature)
            || (self.key == "sign_in_refused" && features.contains(&Feature::ExternalToken))
            // A provider's sign-in can be refused by the application, go
            // back to a path that isn't the site's, or find its provider's
            // configuration invalid (chunk A7b).
            || (matches!(
                self.key,
                "sign_in_refused" | "sign_in_return_invalid" | "authentication_misconfigured"
            ) && features.contains(&Feature::Providers))
            // Someone who comes back from another site is led on to the
            // page they were on, whether or not the application has a form.
            || (self.key == "page_continue" && features.contains(&Feature::PageSignIn))
    }
}

/// Every message, in the order `jadpo translations builtin` lists a feature's.
pub static MESSAGES: [Message; 154] = [
    failure(
        "invalid_request",
        Feature::Requests,
        "The request could not be read: it is not JSON, or a header is malformed.",
        "The request couldn't be read. Try again.",
    ),
    failure(
        "invalid_input",
        Feature::Requests,
        "Something the request sent is missing, unknown or breaks a rule.",
        "Some of the information sent isn't valid. Check it and try again.",
    ),
    failure(
        "route_not_found",
        Feature::Requests,
        "No route answers the address.",
        "We couldn't find what you were looking for.",
    ),
    failure(
        "method_not_allowed",
        Feature::Requests,
        "The address exists but does not answer this method.",
        "That isn't something this address can do.",
    ),
    failure(
        "request_too_large",
        Feature::Requests,
        "The request body is over the limit.",
        "What was sent is too big. Send less and try again.",
    ),
    failure(
        "precondition_failed",
        Feature::Requests,
        "The request carried `If-Match` or `If-Unmodified-Since`, which can't hold, since the server sends no entity tags or dates.",
        "That couldn't be saved safely. Reload and try again.",
    ),
    failure(
        "idempotency_key_reused",
        Feature::Requests,
        "An idempotency key came again with a different request.",
        "That request was already sent with different details. Start again.",
    ),
    failure(
        "rate_limited",
        Feature::Requests,
        "The caller sent too many requests.",
        "Too many requests. Wait a moment, then try again.",
    ),
    failure(
        "unavailable",
        Feature::Requests,
        "A store or service the route needs cannot be reached.",
        "A service this depends on isn't available right now. Try again soon.",
    ),
    failure(
        "internal_fault",
        Feature::Requests,
        "The server failed to answer.",
        "Something went wrong on our side. Try again soon.",
    ),
    failure(
        "deadline_exceeded",
        Feature::Requests,
        "The route's deadline passed and nothing it did was kept.",
        "That took too long, and nothing was saved. Try again.",
    ),
    failure(
        "authentication_required",
        Feature::SignIn,
        "The request carries no credential.",
        "Sign in to continue.",
    ),
    failure(
        "invalid_credentials",
        Feature::SignIn,
        "The credential is malformed, expired or unknown.",
        "Your sign-in is invalid or has expired. Sign in again.",
    ),
    failure(
        "ambiguous_credentials",
        Feature::SignIn,
        "The request carries more than one credential.",
        "More than one way of signing in was sent. Use one.",
    ),
    failure(
        "not_permitted",
        Feature::SignIn,
        "The caller is known but may not do this.",
        "You can't do that.",
    ),
    failure(
        "authentication_unavailable",
        Feature::SignIn,
        "The store sessions are kept in cannot be reached.",
        "Signing in isn't available right now. Try again soon.",
    ),
    failure(
        "authentication_misconfigured",
        Feature::ExternalToken,
        "The external identity provider's configuration or published keys are invalid.",
        "Signing in isn't configured correctly.",
    ),
    failure(
        "user_disabled",
        Feature::UserSignIn,
        "The signed-in user's record is not active.",
        "This account is disabled.",
    ),
    failure(
        "service_disabled",
        Feature::ServiceSignIn,
        "The signed-in service's record is not active.",
        "This service is disabled.",
    ),
    failure(
        "csrf_rejected",
        Feature::BrowserSession,
        "A write from a browser session has no matching origin or CSRF token.",
        "That request didn't come from this site. Reload the page and try again.",
    ),
    Message {
        key: "text_direction",
        kind: Kind::Enum,
        type_name: "TextDirection",
        feature: Feature::Locales,
        fields: &[],
        description: "Which way a locale's text runs, written as the HTML values for a template's `dir=` attribute.",
        shape: Shape::Variants(&[("left_to_right", "ltr"), ("right_to_left", "rtl")]),
        ships: Ships::Everywhere,
    },
    message(
        "magic_link_email",
        Feature::MagicLink,
        &[],
        "The subject of the sign-in email.",
        "Sign in to {app_name}",
    ),
    message(
        "magic_link_heading",
        Feature::MagicLink,
        &[],
        "The heading of the sign-in email.",
        "Sign in",
    ),
    message(
        "magic_link_intro",
        Feature::MagicLink,
        &[("address", ParamKind::Text)],
        "Says who asked to sign in.",
        "Someone asked to sign in as {address}.",
    ),
    message(
        "magic_link_button",
        Feature::MagicLink,
        &[],
        "The sign-in button's label.",
        "Sign in",
    ),
    message(
        "magic_link_code_line",
        Feature::MagicLink,
        &[("code", ParamKind::Text)],
        "Offers the six-digit code as another way in.",
        "Or enter this code: {code}",
    ),
    message(
        "magic_link_expiry_line",
        Feature::MagicLink,
        &[("expires_in", ParamKind::Text)],
        "Says how long the link and the code work, as Jadpo formats the time.",
        "The link and the code work for {expires_in}.",
    ),
    message(
        "magic_link_ignore_line",
        Feature::MagicLink,
        &[],
        "Tells someone who did not ask to ignore the email.",
        "If you didn't ask to sign in, you can ignore this email.",
    ),
    failure(
        "sign_in_link_expired",
        Feature::MagicLink,
        "The sign-in link has expired or been used.",
        "This link has expired or has been used. Ask for a new one.",
    ),
    failure(
        "sign_in_link_other_browser",
        Feature::MagicLink,
        "The link was opened in a browser other than the one that asked for it.",
        "Open this link in the browser where you asked for it, or enter the code instead.",
    ),
    failure(
        "sign_in_code_invalid",
        Feature::MagicLink,
        "The code typed is wrong.",
        "That code isn't right. Check it, or ask for a new one.",
    ),
    failure(
        "sign_in_codes_disabled",
        Feature::MagicLink,
        "Too many wrong codes were typed today.",
        "Too many wrong codes today. Use the link in your email instead.",
    ),
    failure(
        "sign_in_refused",
        Feature::MagicLink,
        "The sign-in was refused.",
        "We couldn't sign you in.",
    ),
    failure(
        "sign_in_provider_failed",
        Feature::Providers,
        "A sign-in through a provider expired, was used, came back to another browser, or the provider refused it.",
        "We couldn't sign you in with that account. Try again.",
    ),
    failure(
        "sign_in_return_invalid",
        Feature::MagicLinkRoutes,
        "The path to go back to after signing in isn't a path on the application's own site.",
        "We can't send you back there after signing in. Start again from this site.",
    ),
    failure(
        "passkey_challenge_expired",
        Feature::Passkey,
        "A passkey request expired, was used, or came from another browser.",
        "That took too long. Try your passkey again.",
    ),
    failure(
        "passkey_rejected",
        Feature::Passkey,
        "A passkey's answer couldn't be checked, or the passkey isn't registered.",
        "We couldn't sign you in with that passkey. Try another passkey, or sign in with your email.",
    ),
    failure(
        "passkey_already_registered",
        Feature::Passkey,
        "The passkey is registered already.",
        "This passkey is already set up.",
    ),
    failure(
        "passkey_limit_reached",
        Feature::Passkey,
        "The person has as many passkeys as an account holds.",
        "You have as many passkeys as an account can hold. Remove one to add another.",
    ),
    failure(
        "passkey_not_found",
        Feature::Passkey,
        "No passkey of the signed-in person has the id given.",
        "That passkey isn't on your account.",
    ),
    failure(
        "confirmation_required",
        Feature::Confirmation,
        "A request that needs the person's passkey came without one of theirs, for another request, used already or too late.",
        "Confirm this with your passkey to go on.",
    ),
    message(
        "privacy_address_check_email",
        Feature::Privacy,
        &[],
        "The subject of the email that checks an address before a data request.",
        "Confirm your data request with {app_name}",
    ),
    message(
        "privacy_address_check_heading",
        Feature::Privacy,
        &[],
        "The heading of the address-check email.",
        "Confirm your data request",
    ),
    message(
        "privacy_address_check_intro",
        Feature::Privacy,
        &[("address", ParamKind::Text)],
        "Says which address asked for a data request.",
        "Someone asked to see or erase the data held about {address}.",
    ),
    message(
        "privacy_address_check_button",
        Feature::Privacy,
        &[],
        "The link's button in the address-check email.",
        "Confirm",
    ),
    message(
        "privacy_address_check_expiry_line",
        Feature::Privacy,
        &[("expires_in", ParamKind::Text)],
        "Says how long the address-check link works.",
        "The link works for {expires_in}.",
    ),
    message(
        "privacy_address_check_ignore_line",
        Feature::Privacy,
        &[],
        "Tells someone who did not ask to ignore the email.",
        "If you didn't ask, you can ignore this email.",
    ),
    message(
        "privacy_export_email",
        Feature::Privacy,
        &[],
        "The subject of the email that delivers a person's export.",
        "Your data from {app_name} is ready",
    ),
    message(
        "privacy_export_heading",
        Feature::Privacy,
        &[],
        "The heading of the export email.",
        "Your data is ready",
    ),
    message(
        "privacy_export_intro",
        Feature::Privacy,
        &[],
        "Says what the export email carries.",
        "Here is the copy of your data you asked {app_name} for.",
    ),
    message(
        "privacy_export_button",
        Feature::Privacy,
        &[],
        "The link's button in the export email.",
        "Download your data",
    ),
    message(
        "privacy_export_expiry_line",
        Feature::Privacy,
        &[("expires_in", ParamKind::Text)],
        "Says how long the download link works.",
        "The link works once, for {expires_in}.",
    ),
    message(
        "privacy_export_ignore_line",
        Feature::Privacy,
        &[],
        "Tells someone who did not ask that the file goes.",
        "If you didn't ask for this, you can ignore this email. The file is deleted when the link ends.",
    ),
    message(
        "privacy_erasure_confirmation_email",
        Feature::Privacy,
        &[],
        "The subject of the email that confirms an erasure is waiting.",
        "We'll erase your data from {app_name}",
    ),
    message(
        "privacy_erasure_confirmation_heading",
        Feature::Privacy,
        &[],
        "The heading of the erasure-confirmed email.",
        "We'll erase your data",
    ),
    message(
        "privacy_erasure_confirmation_intro",
        Feature::Privacy,
        &[("erases_on", ParamKind::Text)],
        "Says when the person's data will be erased.",
        "Everything {app_name} holds about you will be erased on {erases_on}.",
    ),
    message(
        "privacy_erasure_confirmation_button",
        Feature::Privacy,
        &[],
        "The cancel link's button in the erasure-confirmed email.",
        "Cancel the erasure",
    ),
    message(
        "privacy_erasure_confirmation_cancel_line",
        Feature::Privacy,
        &[],
        "Says what cancelling does.",
        "If you change your mind, cancel before then and nothing is erased.",
    ),
    message(
        "privacy_erasure_completed_email",
        Feature::Privacy,
        &[],
        "The subject of the email that says an erasure has finished.",
        "Your data has been erased from {app_name}",
    ),
    message(
        "privacy_erasure_completed_heading",
        Feature::Privacy,
        &[],
        "The heading of the erasure-completed email.",
        "Your data has been erased",
    ),
    message(
        "privacy_erasure_completed_intro",
        Feature::Privacy,
        &[],
        "Says the erasure has finished.",
        "We've erased what {app_name} held about you.",
    ),
    message(
        "privacy_erasure_completed_kept_intro",
        Feature::Privacy,
        &[],
        "Introduces the records the law makes the application keep.",
        "The law makes us keep these records for a while longer:",
    ),
    message(
        "privacy_erasure_completed_kept_line",
        Feature::Privacy,
        &[("name", ParamKind::Text), ("kept_until", ParamKind::Text)],
        "One record kept and until when.",
        "{name}, until {kept_until}",
    ),
    message(
        "privacy_erasure_completed_nothing_kept",
        Feature::Privacy,
        &[],
        "Says nothing was kept.",
        "Nothing was kept.",
    ),
    failure(
        "privacy_link_expired",
        Feature::Privacy,
        "A data request's link has expired, been used or been replaced.",
        "This link has expired or has been used. Ask again.",
    ),
    failure(
        "privacy_person_not_found",
        Feature::Privacy,
        "A request was made for someone the application holds nothing about.",
        "We can't find that person.",
    ),
    failure(
        "oauth_request_expired",
        Feature::OAuthProvider,
        "An app's request for access expired, was used, or came from another browser.",
        "That request for access has expired. Go back to the app and start again.",
    ),
    failure(
        "oauth_client_invalid",
        Feature::OAuthProvider,
        "A client has no name, no redirect URI, or one that isn't https or http on this device.",
        "That app can't be registered. Give it a name and https:// addresses to return to.",
    ),
    failure(
        "webhook_address_invalid",
        Feature::OutgoingWebhooks,
        "A webhook address isn't an HTTPS address on the public internet.",
        "That address can't receive webhooks. Use an https:// address on the public internet.",
    ),
    failure(
        "webhook_addresses_full",
        Feature::OutgoingWebhooks,
        "A record has as many webhook addresses as it may.",
        "You have as many webhook addresses as you can. Remove one to add another.",
    ),
    failure(
        "bot_check_failed",
        Feature::BotCheck,
        "A request that checks for bots came without a challenge token, or with one its provider didn't pass.",
        "We couldn't check that you're not a robot. Try again.",
    ),
    message(
        "page_step",
        Feature::Forms,
        &[("step", ParamKind::Text), ("steps", ParamKind::Text)],
        "The place someone has reached in a form of several steps.",
        "Step {step} of {steps}",
    ),
    message(
        "page_continue",
        Feature::Forms,
        &[],
        "The button that goes on to a form's next step, or to a page someone comes back to.",
        "Continue",
    ),
    message(
        "page_back",
        Feature::Forms,
        &[],
        "The button that goes back to a form's step before.",
        "Back",
    ),
    message(
        "page_change",
        Feature::Forms,
        &[],
        "The button that goes back to change an answer, before what it is called.",
        "Change",
    ),
    message(
        "page_yes",
        Feature::Forms,
        &[],
        "The answer yes, to a question of yes or no.",
        "Yes",
    ),
    message(
        "page_no",
        Feature::Forms,
        &[],
        "The answer no, to a question of yes or no.",
        "No",
    ),
    message(
        "page_choose",
        Feature::Forms,
        &[],
        "The first line of a list to choose from, before anything is chosen.",
        "Choose one",
    ),
    message(
        "page_check_answers",
        Feature::Forms,
        &[],
        "The heading over a list of answers that can't be taken yet.",
        "Check your answers",
    ),
    message(
        "page_answer_required",
        Feature::Forms,
        &[],
        "Nothing was given for an answer that is needed.",
        "Enter an answer.",
    ),
    message(
        "page_choice_required",
        Feature::Forms,
        &[],
        "Nothing was chosen, or what was isn't there any more.",
        "Choose one of these.",
    ),
    message(
        "page_answer_number",
        Feature::Forms,
        &[],
        "An answer that should be a number isn't one.",
        "Enter a number, such as 12.",
    ),
    message(
        "page_answer_date",
        Feature::Forms,
        &[],
        "An answer that should be a date isn't one.",
        "Enter a real date.",
    ),
    message(
        "page_answer_email",
        Feature::Forms,
        &[],
        "An answer that should be an email address isn't one.",
        "Enter an email address, such as name@example.com.",
    ),
    message(
        "page_answer_too_long",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "An answer has more characters than it may.",
        "Use {limit} characters or fewer.",
    ),
    message(
        "page_answer_too_short",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "An answer has fewer characters than it must.",
        "Use {limit} characters or more.",
    ),
    message(
        "page_answer_too_big",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "An answer is a number over the most it may be.",
        "Enter {limit} or less.",
    ),
    message(
        "page_answer_too_small",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "An answer is a number under the least it may be.",
        "Enter {limit} or more.",
    ),
    message(
        "page_characters_left",
        Feature::Forms,
        &[("count", ParamKind::Text)],
        "Under a long answer as it is typed: how many more characters it may have, less than none once it has too many.",
        "Characters left: {count}",
    ),
    message(
        "page_file_takes",
        Feature::Forms,
        &[("types", ParamKind::Text), ("limit", ParamKind::Text)],
        "What kinds of file an answer takes, and how large.",
        "{types}. Up to {limit}.",
    ),
    message(
        "page_file_size",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "How large a file an answer takes, of any kind.",
        "Up to {limit}.",
    ),
    message(
        "page_file_required",
        Feature::Forms,
        &[],
        "An answer that has to be a file has none.",
        "Choose a file.",
    ),
    message(
        "page_file_too_large",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "A file is larger than the answer takes.",
        "Choose a file of {limit} or less.",
    ),
    message(
        "page_file_type",
        Feature::Forms,
        &[("types", ParamKind::Text)],
        "A file isn't one of the kinds the answer takes.",
        "Choose a file of one of these kinds: {types}.",
    ),
    message(
        "page_file_later",
        Feature::Forms,
        &[],
        "A file can't be taken just now.",
        "We can't take that file just now. Try again in a minute.",
    ),
    message(
        "page_file_remove",
        Feature::Forms,
        &[],
        "The button that takes away a file someone has sent, before the rest is.",
        "Remove",
    ),
    message(
        "page_file_unnamed",
        Feature::Forms,
        &[],
        "What a file is called that came with no name.",
        "Your file",
    ),
    message(
        "page_no_match",
        Feature::Forms,
        &[],
        "Under a long list to choose from, when what was typed is in none of it.",
        "Nothing matches that.",
    ),
    message(
        "page_answer_too_early",
        Feature::Forms,
        &[("limit", ParamKind::Text)],
        "The end of a range of dates or times is before its start.",
        "Enter {limit} or later.",
    ),
    message(
        "page_stars",
        Feature::Forms,
        &[("count", ParamKind::Text), ("limit", ParamKind::Text)],
        "What each star someone can choose is called, and the answer when it is read over.",
        "{count} out of {limit}",
    ),
    message(
        "page_answer_time",
        Feature::Forms,
        &[],
        "An answer that should be a time of day isn't one.",
        "Enter a real time.",
    ),
    message(
        "page_from",
        Feature::Forms,
        &[],
        "Above the first day of a range of dates.",
        "From",
    ),
    message(
        "page_to",
        Feature::Forms,
        &[],
        "Above the last day of a range of dates.",
        "To",
    ),
    message(
        "page_answer_invalid",
        Feature::Forms,
        &[],
        "An answer breaks some other rule.",
        "Check this answer.",
    ),
    message(
        "page_sign_in",
        Feature::PageSignIn,
        &[],
        "The title of the page where people sign in, and the button that finishes signing in.",
        "Sign in",
    ),
    message(
        "page_sign_in_with",
        Feature::PageSignIn,
        &[("provider", ParamKind::Text)],
        "The button that signs in through another company, such as Google.",
        "Continue with {provider}",
    ),
    message(
        "page_sign_in_passkey",
        Feature::PhonePasskey,
        &[],
        "The button in a phone's app that signs in with a passkey.",
        "Sign in with a passkey",
    ),
    message(
        "page_sign_in_address",
        Feature::PageSignIn,
        &[],
        "What the box for someone's email address is called.",
        "Email address",
    ),
    message(
        "page_sign_in_address_wrong",
        Feature::PageSignIn,
        &[],
        "What was typed isn't an email address.",
        "Enter an email address, such as name@example.com.",
    ),
    message(
        "page_sign_in_send",
        Feature::PageSignIn,
        &[],
        "The button that sends an email to sign in with.",
        "Email me a link",
    ),
    message(
        "page_sign_in_sent",
        Feature::PageSignIn,
        &[],
        "The title once the email has been asked for.",
        "Check your email",
    ),
    message(
        "page_sign_in_sent_to",
        Feature::PageSignIn,
        &[("address", ParamKind::Text)],
        "What to do once the email has been asked for. It mustn't say whether the address has an account.",
        "If {address} can sign in here, we've sent it a link and a code. Open the link, or type the code.",
    ),
    message(
        "page_sign_in_code",
        Feature::PageSignIn,
        &[],
        "What the box for the code in the email is called.",
        "Code from the email",
    ),
    message(
        "page_sign_in_again",
        Feature::PageSignIn,
        &[],
        "The button that goes back to give another email address.",
        "Use another address",
    ),
    message(
        "page_sending",
        Feature::PageScript,
        &[],
        "Said when a page has been sending what was pressed for a while.",
        "Sending…",
    ),
    message(
        "page_lost",
        Feature::PageScript,
        &[],
        "A page sent what was pressed and got no answer. It may have been done, and sending it again does it once.",
        "We couldn't reach the server. What you typed is still here, so try again.",
    ),
    message(
        "page_waiting",
        Feature::PageScript,
        &[],
        "What was pressed is kept on the page, because there is no connection, and is sent once there is one.",
        "We can't connect right now. This will be sent once we can, so keep this page open.",
    ),
    message(
        "page_stale",
        Feature::PageScript,
        &[],
        "A page tried to show what is new and couldn't.",
        "We couldn't update this page. It may be out of date.",
    ),
    message(
        "page_changed",
        Feature::PageScript,
        &[],
        "There is a newer page, and showing it would lose what someone has typed. A button after it loads the page.",
        "There's a newer version of this page. Loading it clears what you've typed.",
    ),
    message(
        "page_load",
        Feature::PageScript,
        &[],
        "The button that loads the newer page.",
        "Load it",
    ),
    message(
        "page_updated",
        Feature::PageScript,
        &[],
        "Read out by a screen reader when a page has brought itself up to date.",
        "This page has been updated.",
    ),
    message(
        "page_cant_leave",
        Feature::Leaving,
        &[],
        "A button should lead to another site, such as one where people pay, and the address isn't one the page may open.",
        "We can't open the other site just now. Try again later.",
    ),
    message(
        "page_go_back",
        Feature::Dialog,
        &[],
        "The button that closes a dialog and changes nothing.",
        "Go back",
    ),
    message(
        "page_others",
        Feature::Others,
        &[],
        "The button that opens what else can be done with a row.",
        "More",
    ),
    message(
        "page_filters",
        Feature::Filters,
        &[],
        "The button that opens what a list is searched by, where there is no room for it.",
        "Filters",
    ),
    message(
        "page_menu",
        Feature::Menu,
        &[],
        "The button that shows a site's links on a narrow screen.",
        "Menu",
    ),
    message(
        "page_skip",
        Feature::Places,
        &[],
        "The link, for whoever uses a keyboard or a screen reader, that goes past what every page has.",
        "Skip to main content",
    ),
    message(
        "page_language",
        Feature::Languages,
        &[],
        "What a screen reader calls the list of languages at the foot of a page.",
        "Language",
    ),
    message(
        "page_file",
        Feature::PageFiles,
        &[],
        "The link to a file that has no name of its own.",
        "Open the file",
    ),
    message(
        "page_map",
        Feature::Map,
        &[],
        "The link that opens a map where a place is.",
        "Open a map",
    ),
    message(
        "page_map_shown",
        Feature::DrawnMap,
        &[],
        "What a screen reader calls a map on a page.",
        "Map",
    ),
    message(
        "page_map_in",
        Feature::DrawnMap,
        &[],
        "The button that shows less of a map, larger, for whoever can't see its sign.",
        "Zoom in",
    ),
    message(
        "page_map_out",
        Feature::DrawnMap,
        &[],
        "The button that shows more of a map, smaller, for whoever can't see its sign.",
        "Zoom out",
    ),
    message(
        "page_breadcrumbs",
        Feature::Trail,
        &[],
        "What a screen reader calls the links to the pages above this one.",
        "Breadcrumbs",
    ),
    message(
        "page_home",
        Feature::Trail,
        &[],
        "The link to the app's front page, before those to the pages above this one.",
        "Home",
    ),
    message(
        "page_notices_stop",
        Feature::Notices,
        &[],
        "What stops the notices above the site's name taking turns.",
        "Stop the messages changing",
    ),
    message(
        "page_row_back",
        Feature::Sliding,
        &[],
        "The button that slides a row back, for whoever can't see its arrow.",
        "Previous",
    ),
    message(
        "page_row_on",
        Feature::Sliding,
        &[],
        "The button that slides a row on, for whoever can't see its arrow.",
        "Next",
    ),
    message(
        "app_menu",
        Feature::PhoneApp,
        &[],
        "The button that opens the app's links, for whoever can't see its sign.",
        "Menu",
    ),
    message(
        "app_back",
        Feature::PhoneApp,
        &[],
        "The button that goes back a page, for whoever can't see its arrow.",
        "Back",
    ),
    message(
        "app_close",
        Feature::PhoneApp,
        &[],
        "The button that closes a question when the page gives it no words.",
        "Close",
    ),
    message(
        "app_loading",
        Feature::PhoneApp,
        &[],
        "What a screen reader says while a page is fetched.",
        "Loading",
    ),
    message(
        "app_offline",
        Feature::PhoneApp,
        &[],
        "Said when the phone can't reach the site. Nothing typed is lost.",
        "You seem to be offline. Check your connection and try again.",
    ),
    message(
        "app_waiting",
        Feature::PhoneApp,
        &[],
        "Said while a button that was pressed with no connection waits for one, and is then sent by itself.",
        "There's no connection, so what you pressed is waiting. We'll send it as soon as we can.",
    ),
    message(
        "app_not_sent",
        Feature::PhoneApp,
        &[],
        "Said when something pressed with no connection was given up on, because it waited too long or someone else signed in.",
        "Something you pressed with no connection may not have been sent. Check, and press it again.",
    ),
    message(
        "app_unavailable",
        Feature::PhoneApp,
        &[],
        "Said when the site answered with something the app can't show.",
        "This isn't working at the moment. Try again in a few minutes.",
    ),
    message(
        "app_try_again",
        Feature::PhoneApp,
        &[],
        "The button that fetches a page again.",
        "Try again",
    ),
    message(
        "app_too_old",
        Feature::PhoneApp,
        &[],
        "Said when the site no longer answers an app this old.",
        "This app is too old to show this page. Update it, or open the page in your browser.",
    ),
    message(
        "app_open_browser",
        Feature::PhoneApp,
        &[],
        "The button that opens the page in the phone's browser, which shows what the app can't.",
        "Open in your browser",
    ),
    message(
        "page_open_app",
        Feature::PhoneApp,
        &[],
        "The button on a page in a phone's browser that opens the same page in the app.",
        "Open in the app",
    ),
    message(
        "app_choose_file",
        Feature::PhoneApp,
        &[],
        "The button that chooses a file to send.",
        "Choose a file",
    ),
    message(
        "app_fewer",
        Feature::PhoneApp,
        &[],
        "The button that takes one from a number, before what it counts.",
        "One fewer",
    ),
    message(
        "app_more",
        Feature::PhoneApp,
        &[],
        "The button that adds one to a number, before what it counts.",
        "One more",
    ),
    message(
        "app_on_map",
        Feature::PhoneApp,
        &[],
        "The link that shows a place in the phone's own map app.",
        "Map",
    ),
];

/// The message called `key`.
pub fn message_named(key: &str) -> Option<&'static Message> {
    MESSAGES.iter().find(|message| message.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translation::parse_template;

    #[test]
    fn every_shipped_wording_reads_and_writes_only_its_fields() {
        for message in &MESSAGES {
            let texts: Vec<&str> = match message.shape {
                Shape::Plain(text) => vec![text],
                Shape::Variants(variants) => variants.iter().map(|(_, text)| *text).collect(),
            };
            for text in texts {
                let (_, uses) = parse_template(text)
                    .unwrap_or_else(|error| panic!("{}: {error:?}", message.key));
                for field in uses {
                    assert!(
                        message.placeholders().any(|(name, _)| name == field.name),
                        "{} writes {{{}}}",
                        message.key,
                        field.name
                    );
                }
            }
        }
    }

    #[test]
    fn keys_are_unique_snake_case() {
        let mut seen = std::collections::BTreeSet::new();
        for message in &MESSAGES {
            assert!(seen.insert(message.key), "{} twice", message.key);
            assert!(
                message
                    .key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_'),
                "{}",
                message.key
            );
            assert!(!message.description.is_empty());
        }
    }

    #[test]
    fn the_shipped_locales_are_locales() {
        for tag in SHIPS_IN {
            assert!(crate::locale_ordinal(tag).is_some(), "{tag}");
        }
    }
}
