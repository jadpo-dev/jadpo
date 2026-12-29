//! Bot protection (area 16, "Bot protection"; chunk C5): the `bot_check`
//! capability, one operation that checks the token a challenge widget
//! gave the browser, pass or fail.
//!
//! `application { bot_check: { connection: } }` names the connection to a
//! package that fills it, and a route, or Jadpo's own magic-link and data
//! requests, are checked before they run. The token comes in
//! [`HEADER`], never in a route's input. The package maps the check onto
//! one of its operations in `provides/bot_check.jadpo` ([`BotCheckPlan`]),
//! as data: the operation's input from the token, the client's address,
//! its settings and values written there, and where in its answer the
//! verdict, and for a provider that scores, the score, are.

use crate::Num;

/// The header the browser sends the widget's token in.
pub const HEADER: &str = "X-Bot-Check";

/// The capability's one operation, as the runtime calls it through the
/// local driver of development and tests.
pub const CHECK: &str = "check";

/// The capability's name: `fakes: { bot_check: [...] }` scripts its fake.
pub const CAPABILITY: &str = "bot_check";

/// The built-in failure a check that fails is answered with (403).
pub const FAILED: &str = "bot_check_failed";

/// What a test's `fakes: { bot_check: }` may script a check to answer:
/// pass, fail, or a provider that can't be reached.
pub const PASSED: &str = "passed";
pub const UNAVAILABLE: &str = "unavailable";
pub const ANSWERS: [&str; 3] = [PASSED, FAILED, UNAVAILABLE];

/// The longest token the runtime sends a provider: Cloudflare Turnstile's
/// limit, longer than hCaptcha's and reCAPTCHA's tokens. A longer one is
/// refused without a call.
pub const TOKEN_LIMIT: usize = 2048;

/// A value the mapping gives the operation's input: data, never code.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Mapped {
    /// The value of the setting numbered here, from the connection's
    /// setting of the package (`settings.site_key`).
    Setting(u32),
    Text(String),
    Int(i64),
    Bool(bool),
    Decimal(Num),
    /// The widget's token, from [`HEADER`] (`check.token`).
    Token,
    /// The address the request counts as (`check.client_address`), left
    /// out where the host gives none.
    ClientAddress,
}

/// How the bot check is made through its connection's package.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct BotCheckPlan {
    /// The connection `bot_check:` names.
    pub connection: String,
    /// The package's operation, `siteverify.verify`.
    pub operation: String,
    /// Its number in the plan's provider operations.
    pub called: u32,
    /// Each member of its input, by its spelling on the wire.
    pub input: Vec<(String, Mapped)>,
    /// Where the verdict, a `Bool`, is in its answer, by field names.
    pub passed: Vec<String>,
    /// For a provider that scores each request (reCAPTCHA v3): where the
    /// score is, and the lowest that passes.
    pub score: Option<ScorePlan>,
    /// Whether a request is let through while the provider can't be
    /// reached, which a person's acceptance allows (area 18); otherwise it
    /// is refused, so the check fails closed.
    pub pass_when_unreachable: bool,
}

/// A score's place in the answer and the threshold it must reach.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ScorePlan {
    pub at: Vec<String>,
    pub threshold: Mapped,
}
