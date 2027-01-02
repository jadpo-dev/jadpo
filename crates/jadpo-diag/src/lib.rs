//! The rule catalogue and the diagnostic model (docs/compiler-runtime.md §2.2).
//!
//! Every rule is declared once in the `rules!` table below and used through
//! its typed constant in [`rule`], so a misspelt rule does not compile. A
//! [`Diagnostic`] carries the rule, the spans it points at, the reason, the
//! recommended next step with any edits, and who decides. `jadpo-term`
//! renders it; nothing here knows about terminals.

mod suggest;

use std::fmt;

pub use suggest::nearest;

/// Whether a rule can be declined (area 1, "Keeping code as it is, with a reason"):
/// every finding is an error, and a judgement call may be answered by a
/// `decline <rule>: "<reason>"` line above the declaration instead of a fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A plain mistake: only a fix answers it.
    Error,
    /// A judgement call: a fix, or a decline with a reason.
    Declinable,
    /// A judgement call the catalogue marks as a security rule: its
    /// decline also needs a person's acceptance (area 1, "Writing a
    /// decline"; area 18, "Acceptances"), since an agent can write a
    /// decline's reason itself.
    Security,
}

/// Who acts on a diagnostic's next step (area 14): a coding agent can make
/// the change, or a person has to decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Decider {
    Agent,
    Human,
}

impl Decider {
    pub fn word(self) -> &'static str {
        match self {
            Decider::Agent => "agent",
            Decider::Human => "human",
        }
    }
}

/// One entry in the rule catalogue.
#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    /// `area.name`, lower case, for example `cli.unknown_command`.
    pub id: &'static str,
    /// The language area (1–22) whose page documents the rule.
    pub area: u8,
    /// Whether a `decline` line may answer it instead of a fix.
    pub declinable: bool,
    /// Whether the catalogue marks it as a security rule, whose decline a
    /// person accepts (`PolicyChange.<rule name>_declined`, area 18).
    pub security: bool,
    /// Who usually decides the next step.
    pub decides: Decider,
    /// One line, sentence case, no full stop.
    pub summary: &'static str,
}

/// Where the site serves each rule's error page: the page of
/// `docs/errors/<id>.md` is this address followed by the rule's ID.
pub const ERROR_PAGES: &str = "https://jadpo.dev/docs/errors/";

/// Each language area's name, as `docs/language/README.md` lists them:
/// what a reader sees where the compiler points at an area, since a number
/// is nothing a reader can follow.
pub const AREAS: [&str; 22] = [
    "Project layout and modules",
    "Values and types",
    "Logic",
    "Failures",
    "Entities, stores and migrations",
    "Reads and writes",
    "HTTP",
    "Sign-in and identity",
    "Policy",
    "Configuration",
    "External services",
    "Background work",
    "Testing",
    "Tools",
    "Personal data",
    "Built-in services",
    "Debugging",
    "Review and records",
    "Standard library",
    "Geospatial",
    "AI",
    "Pages",
];

/// The name of area `area` (1–22), or `""` for a number outside them.
pub fn area_name(area: u32) -> &'static str {
    (area as usize)
        .checked_sub(1)
        .and_then(|i| AREAS.get(i))
        .copied()
        .unwrap_or("")
}

impl Rule {
    /// The name of the area whose page documents the rule.
    pub fn area_name(&self) -> &'static str {
        area_name(u32::from(self.area))
    }

    /// The help link printed on the `help` line: the address of the
    /// rule's own error page on the site, which a reader can open
    /// wherever they are, `https://jadpo.dev/docs/errors/<id>`.
    pub fn help(&self) -> String {
        format!("{ERROR_PAGES}{}", self.id)
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id)
    }
}

macro_rules! rules {
    ($($name:ident: $id:literal, area $area:literal, $kind:ident, $decides:ident, $summary:literal;)*) => {
        /// Typed constants for every rule in the catalogue.
        pub mod rule {
            use super::{Decider, Kind, Rule};
            $(
                #[doc = $summary]
                pub const $name: Rule = Rule {
                    id: $id,
                    area: $area,
                    declinable: matches!(Kind::$kind, Kind::Declinable | Kind::Security),
                    security: matches!(Kind::$kind, Kind::Security),
                    decides: Decider::$decides,
                    summary: $summary,
                };
            )*
        }

        /// Every rule, sorted by id.
        pub static CATALOGUE: &[Rule] = &[$(rule::$name),*];
    };
}

rules! {
    ACCEPTANCE_BASE_MISSING: "acceptance.base_missing", area 14, Error, Agent,
        "This clone doesn't hold the commit on the default branch that the change is compared with";
    ACCEPTANCE_EDITED: "acceptance.edited", area 14, Error, Agent,
        "An acceptance already on the default branch was edited";
    ACCEPTANCE_INVALID: "acceptance.invalid", area 14, Error, Agent,
        "An acceptance file holds something other than one `acceptance { changes: { ... } }`";
    ACCEPTANCE_MISSING: "acceptance.missing", area 14, Error, Human,
        "A change could break someone else or widen who can do what, and no acceptance this change adds says a person agreed to it";
    ACCEPTANCE_NO_REASON: "acceptance.no_reason", area 14, Error, Human,
        "An acceptance this change adds has no `///` line above `acceptance` saying why a person accepted the changes it lists";
    ACCEPTANCE_UNMATCHED: "acceptance.unmatched", area 14, Error, Agent,
        "An acceptance lists a change that this change doesn't make";
    AI_CONNECTION_REQUIRED: "ai.connection_required", area 21, Error, Agent,
        "An action asks a model, but the application names no `ai:` connection to ask it through";
    AI_SETTINGS_INVALID: "ai.settings_invalid", area 21, Error, Agent,
        "The application's `ai:` holds a setting it doesn't take, or leaves out one it needs";
    AI_USAGE_UNAVAILABLE: "ai.usage_unavailable", area 14, Error, Human,
        "The app's AI usage couldn't be read from its database, because it can't be reached or has no table for it yet";
    ANALYTICS_INVALID: "analytics.invalid", area 16, Error, Agent,
        "The application's `analytics:` is neither `true` nor `false`";
    ANALYTICS_UNAVAILABLE: "analytics.unavailable", area 14, Error, Human,
        "The app's analytics couldn't be read from its database, because it can't be reached or has no table for them yet";
    API_ALLOWED_ORIGINS_INVALID: "api.allowed_origins_invalid", area 7, Error, Agent,
        "An API's `allowed_origins:` isn't a list of origins, each a `Url` setting or a fixed origin of another scheme written as text";
    API_AUTHENTICATION_INVALID: "api.authentication_invalid", area 7, Error, Agent,
        "An API's `authentication:` isn't a list of sign-in methods the application declares";
    API_IDEMPOTENCY_INVALID: "api.idempotency_invalid", area 7, Error, Agent,
        "An API's `idempotency:` holds something other than `Idempotency.required` or `Idempotency.optional`";
    API_ORIGIN_COOKIE_ONLY: "api.origin_cookie_only", area 7, Declinable, Agent,
        "An API lists an origin on another site, but its only way in for people is the browser session, whose cookie a browser never sends there";
    API_PREFIX_OVERLAP: "api.prefix_overlap", area 7, Error, Agent,
        "Two APIs share a prefix";
    API_PREFIX_REQUIRED: "api.prefix_required", area 7, Error, Agent,
        "A declared API has no `prefix:`, or its prefix isn't a path";
    API_ROUTE_NEEDS_SIGN_IN: "api.route_needs_sign_in", area 7, Error, Human,
        "A route needs a signed-in caller, but its API says `authentication: []`, which accepts no way to sign in";
    API_SERVE_OPENAPI_INVALID: "api.serve_openapi_invalid", area 7, Error, Agent,
        "An API's `serve_openapi:` setting holds something other than `true` or `false`";
    API_SETTING_UNKNOWN: "api.setting_unknown", area 7, Error, Agent,
        "An API in `apis:` has a setting an API doesn't take";
    BATCHES_UNAVAILABLE: "batches.unavailable", area 14, Error, Human,
        "The app's batch runs couldn't be read or cancelled in their database, because it can't be reached or has no table for them yet";
    BOT_CHECK_SETTINGS_INVALID: "bot_check.settings_invalid", area 16, Error, Agent,
        "An application's `bot_check:`, or a route's, is invalid, or a route asks for a check with no connection to make it";
    CALL_PRODUCTION_REFUSED: "call.production_refused", area 14, Error, Human,
        "A query or action was run with `jadpo call` against a database that isn't on this machine, which may be production";
    CALL_UNAVAILABLE: "call.unavailable", area 14, Error, Human,
        "The database `jadpo call` runs against couldn't be reached or has migrations not yet applied, so nothing was run";
    CHANNEL_SEND_INVALID: "channel.send_invalid", area 12, Error, Agent,
        "Something other than an action sends to a channel, or a send, an `assert sent` or a socket's `.received` is written in a way a channel doesn't take";
    CHANNEL_SETTINGS_INVALID: "channel.settings_invalid", area 12, Error, Agent,
        "A channel's `key:`, `message:` or `wire_name:` is missing, or isn't what a channel takes";
    CLI_ACCEPTANCE_ARGUMENTS: "cli.acceptance_arguments", area 14, Error, Agent,
        "A `jadpo acceptance` command names no action, one it doesn't have, or no purpose for `new`";
    CLI_AI_ARGUMENTS: "cli.ai_arguments", area 14, Error, Agent,
        "A `jadpo ai` command names no action, one it doesn't have, or a prompt the project doesn't declare";
    CLI_ANALYTICS_ARGUMENTS: "cli.analytics_arguments", area 14, Error, Agent,
        "A `jadpo analytics` command names something it can't show, or is run in an app that keeps no analytics";
    CLI_API_ARGUMENTS: "cli.api_arguments", area 14, Error, Agent,
        "A `jadpo api` command names no action, one it doesn't have, or more than `update`";
    CLI_APPROVAL_ARGUMENTS: "cli.approval_arguments", area 14, Error, Agent,
        "A `jadpo approval` command is given an argument it doesn't take, names a `--before` git doesn't know, or has nothing to compare with";
    CLI_BATCHES_ARGUMENTS: "cli.batches_arguments", area 14, Error, Agent,
        "A `jadpo batches` command names an action it doesn't have, no id or an id no batch run has, or a state or page it doesn't list";
    CLI_BUILD_ARGUMENTS: "cli.build_arguments", area 14, Error, Agent,
        "A `jadpo build` command names a deployable the app doesn't have, or more than one";
    CLI_CALL_ARGUMENTS: "cli.call_arguments", area 14, Error, Agent,
        "A `jadpo call` command names no query or action, one the project doesn't declare, input that isn't a JSON object, or a user `--as` can't sign in as";
    CLI_CALLS_ARGUMENTS: "cli.calls_arguments", area 14, Error, Agent,
        "A `jadpo calls` command names an action it doesn't have, a call the log doesn't hold, or an answer without its operation";
    CLI_CHECK_ARGUMENTS: "cli.check_arguments", area 14, Error, Agent,
        "A `jadpo check` command names a path that isn't there or isn't a `.jadpo` file, or a `--before` git doesn't know";
    CLI_CI_ARGUMENTS: "cli.ci_arguments", area 14, Error, Agent,
        "A `jadpo ci` command names an action other than `init`, or `init` names no host or one it doesn't write for";
    CLI_CLIENT_ARGUMENTS: "cli.client_arguments", area 14, Error, Agent,
        "A `jadpo client` command names no language or one it doesn't write, no app or API to read, or no `--out` folder, or one holding files no client wrote";
    CLI_COMPLETIONS_ARGUMENTS: "cli.completions_arguments", area 14, Error, Agent,
        "A `jadpo completions` command names no shell, or one Jadpo writes no completions for";
    CLI_CONFIG_ARGUMENTS: "cli.config_arguments", area 14, Error, Agent,
        "A `jadpo config` command names no action, an action it doesn't have, a setting `config.jadpo` doesn't declare, or a program `config push` can't store values for";
    CLI_CONFIG_GENERATE_REFUSED: "cli.config_generate_refused", area 14, Error, Human,
        "A new key would be written where a person could read it, by `jadpo config generate`, or `--generate` would replace a key already set";
    CLI_CONFIG_PROMPT_FAILED: "cli.config_prompt_failed", area 14, Error, Human,
        "Nothing was typed at the prompt of `jadpo config set` or `jadpo config push`, or the terminal couldn't hide what you type there";
    CLI_CONFIG_PUSH_FAILED: "cli.config_push_failed", area 14, Error, Human,
        "Wrangler couldn't be run for `jadpo config push`, or couldn't list the Worker's secrets or store the values typed";
    CLI_CONFIG_RESET_REFUSED: "cli.config_reset_refused", area 14, Error, Human,
        "A `jadpo config push --reset` would replace the key sealed fields are read with while the Worker holds no `_PREVIOUS` key to read them by";
    CLI_CONFIG_ROTATION_UNAVAILABLE: "cli.config_rotation_unavailable", area 14, Error, Human,
        "The sealed rows `jadpo config rotation` counts couldn't be counted, because their database can't be reached or has no table for them yet";
    CLI_CONFIG_TTY_REQUIRED: "cli.config_tty_required", area 14, Error, Human,
        "You ran `jadpo config set`, or `jadpo config push` with values to ask for, where there is no terminal to type them at, such as from a coding agent or a script";
    CLI_CONSOLE_ARGUMENTS: "cli.console_arguments", area 14, Error, Agent,
        "A `jadpo console` command is given an argument, which it doesn't take";
    CLI_DECLINES_ARGUMENTS: "cli.declines_arguments", area 14, Error, Agent,
        "A `jadpo declines` command names no action, one it doesn't have, or a rule or path that isn't the project's";
    CLI_DELIVERIES_ARGUMENTS: "cli.deliveries_arguments", area 14, Error, Agent,
        "A `jadpo deliveries` command names an action it doesn't have, no id for one that needs it, or a state or page it doesn't list";
    CLI_DEV_ARGUMENTS: "cli.dev_arguments", area 14, Error, Agent,
        "A `jadpo dev` command names an action it doesn't have, `token` without a user's id, or a `--url` the project's several stores can't share";
    CLI_DEV_PORT_INVALID: "cli.dev_port_invalid", area 14, Error, Agent,
        "A `jadpo dev --port` flag holds something other than a whole number from 0 to 65535";
    CLI_DEV_START_FAILED: "cli.dev_start_failed", area 14, Error, Human,
        "The app couldn't start under `jadpo dev`, usually because another program is using its port, it has no database to run on, or a connection would call a provider's live API";
    CLI_DOMAIN_ARGUMENTS: "cli.domain_arguments", area 14, Error, Agent,
        "A `jadpo domain` command names a move it doesn't make, a domain the project doesn't have, a new name that is taken or isn't one, or a split or merge the domains can't take";
    CLI_EMAIL_ARGUMENTS: "cli.email_arguments", area 14, Error, Agent,
        "A `jadpo email` command names an action it doesn't have, or a mail or link the dev inbox doesn't hold";
    CLI_EXPERIMENTS_ARGUMENTS: "cli.experiments_arguments", area 14, Error, Agent,
        "A `jadpo experiments` command names something that isn't an experiment, or asks for something it doesn't do";
    CLI_EXPLAIN_ARGUMENTS: "cli.explain_arguments", area 14, Error, Agent,
        "A `jadpo explain` command is given an argument, which it doesn't take";
    CLI_FILES_ARGUMENTS: "cli.files_arguments", area 14, Error, Agent,
        "A `jadpo files` command names an action it doesn't have, a store the app doesn't keep files in, a file the store doesn't hold, or a local file it can't use";
    CLI_FIX_ARGUMENTS: "cli.fix_arguments", area 14, Error, Agent,
        "A `jadpo fix` command names a declaration with nothing to fix, or a fix it doesn't have";
    CLI_FLAGS_ARGUMENTS: "cli.flags_arguments", area 14, Error, Agent,
        "A `jadpo flags` command names an action it doesn't have, a flag the project doesn't declare, or a value, user or share the flag can't take";
    CLI_FMT_ARGUMENTS: "cli.fmt_arguments", area 14, Error, Agent,
        "A `jadpo fmt` command names a path that isn't there or isn't a `.jadpo` file";
    CLI_HELP_ARGUMENTS: "cli.help_arguments", area 14, Error, Agent,
        "A `jadpo help` command names more than one command or rule, or a topic the docs don't have";
    CLI_IMPACT_ARGUMENTS: "cli.impact_arguments", area 14, Error, Agent,
        "A `jadpo impact` command names no declaration, one the project doesn't have, or a name two domains share";
    CLI_INCIDENT_ARGUMENTS: "cli.incident_arguments", area 14, Error, Agent,
        "A `jadpo incident` command is given more than one file, one it can't read, or nothing where there is no terminal to give text at";
    CLI_INCIDENT_INVALID: "cli.incident_invalid", area 14, Error, Agent,
        "The log text `jadpo incident` was given holds no deployable's `operation.failed` or `failure.rejected` event";
    CLI_INSPECT_ARGUMENTS: "cli.inspect_arguments", area 14, Error, Agent,
        "A `jadpo inspect` command names a declaration the project doesn't have, or a name two domains share";
    CLI_LOGS_ARGUMENTS: "cli.logs_arguments", area 14, Error, Agent,
        "A `jadpo logs` command is given something it doesn't take, or a filter or level it can't read";
    CLI_LSP_ARGUMENTS: "cli.lsp_arguments", area 14, Error, Agent,
        "A `jadpo lsp` command is given an argument, which it doesn't take";
    CLI_MANIFEST_ARGUMENTS: "cli.manifest_arguments", area 14, Error, Agent,
        "A `jadpo manifest` command names no action, one it doesn't have, a deployable the app doesn't declare, or no address to check";
    CLI_MATTER_ARGUMENTS: "cli.matter_arguments", area 14, Error, Agent,
        "A `jadpo matter` command names an action it doesn't have, or an option its action doesn't take";
    CLI_METRICS_ARGUMENTS: "cli.metrics_arguments", area 14, Error, Agent,
        "A `jadpo metrics` command is given something it doesn't take, or a filter it can't read";
    CLI_MIGRATE_ARGUMENTS: "cli.migrate_arguments", area 14, Error, Agent,
        "A `jadpo migrate` command names no action, one it doesn't have, a purpose for an action that takes none, or a `--drop` of what isn't retired";
    CLI_NEW_ARGUMENTS: "cli.new_arguments", area 14, Error, Agent,
        "A `jadpo new` command names no project, more than one, or a `--ci` host it doesn't write for";
    CLI_PACKAGE_ARGUMENTS: "cli.package_arguments", area 14, Error, Agent,
        "A `jadpo package` command names no action, one it doesn't have, or a package the project doesn't hold";
    CLI_PACKAGE_NOT_OPENAPI: "cli.package_not_openapi", area 14, Error, Agent,
        "A file given to `jadpo package import` is JSON but not an OpenAPI 3.0 or 3.1 document";
    CLI_PACKAGE_UNREADABLE: "cli.package_unreadable", area 14, Error, Agent,
        "A file given to `jadpo package import` isn't there, can't be read, or isn't JSON";
    CLI_PAGES_ARGUMENTS: "cli.pages_arguments", area 14, Error, Agent,
        "A `jadpo pages` command names something other than `check` or `android`, an address that isn't one of the app's pages, a user `--as` can't sign in as, or a `--site` no app can be of";
    CLI_PATH_ARGUMENTS: "cli.path_arguments", area 14, Error, Agent,
        "A `jadpo path` command isn't given a build and a path, or the build isn't this source's, or the path isn't one of the build's";
    CLI_PRESENTATION_ARGUMENTS: "cli.presentation_arguments", area 14, Error, Agent,
        "A `--color` flag holds something other than `auto`, `always` or `never`, or nothing";
    CLI_PRIVACY_ARGUMENTS: "cli.privacy_arguments", area 14, Error, Agent,
        "A `jadpo privacy` command names an action it doesn't have, or a state or page `requests` doesn't list";
    CLI_PRODUCTION_COUNTS: "cli.production_counts", area 14, Error, Agent,
        "A `--production` file given to `jadpo test` or `jadpo approval` can't be read, or holds anything but production path counts: aggregate numbers by path key";
    CLI_RECORDS_ARGUMENTS: "cli.records_arguments", area 14, Error, Agent,
        "A `jadpo records` command names an action other than `update`";
    CLI_RENAME_ARGUMENTS: "cli.rename_arguments", area 14, Error, Agent,
        "A `jadpo rename` command names a declaration or field the project doesn't have, one it doesn't rename, or a new name that is taken or isn't one";
    CLI_REPLAY_ARGUMENTS: "cli.replay_arguments", area 14, Error, Agent,
        "A `jadpo replay` command is given no file of a production log, one that can't be read or holds no recording, or a request the file doesn't hold";
    CLI_REVIEW_ARGUMENTS: "cli.review_arguments", area 14, Error, Agent,
        "A `jadpo review` command names no pull request, or one no remote of this repository has an address for";
    CLI_ROUTES_ARGUMENTS: "cli.routes_arguments", area 14, Error, Agent,
        "A `jadpo routes` command is given an argument, which it doesn't take";
    CLI_RUNS_ARGUMENTS: "cli.runs_arguments", area 14, Error, Agent,
        "A `jadpo runs` command names an action other than `unfinished`, or leaves out its `--build`";
    CLI_SCHEDULES_ARGUMENTS: "cli.schedules_arguments", area 14, Error, Agent,
        "A `jadpo schedules` command names an action it doesn't have, or a schedule the project doesn't declare";
    CLI_SEARCH_ARGUMENTS: "cli.search_arguments", area 14, Error, Agent,
        "A `jadpo search` command names no action or one it doesn't have, or an entity the project doesn't declare or doesn't search in an engine";
    CLI_SEED_ARGUMENTS: "cli.seed_arguments", area 14, Error, Agent,
        "A `jadpo seed` command names no seed, one the project doesn't have, or more than one";
    CLI_SERVICES_ARGUMENTS: "cli.services_arguments", area 14, Error, Agent,
        "A `jadpo services` command names an action it doesn't have, a service the app doesn't run, or an option its action doesn't take";
    CLI_SIGNAL_HANDLER_FAILED: "cli.signal_handler_failed", area 14, Error, Human,
        "SIGTERM and ctrl-c couldn't be watched, so `jadpo dev` runs without them, and a signal ends it at once";
    CLI_SQL_ARGUMENTS: "cli.sql_arguments", area 14, Error, Agent,
        "A `jadpo sql` command names no query or action, one the project doesn't declare, or an action that writes nothing";
    CLI_SQL_EXPLAIN_UNAVAILABLE: "cli.sql_explain_unavailable", area 14, Error, Human,
        "A `jadpo sql --explain` command can't make the disposable database it plans a query's statements on";
    CLI_SUGGEST_ARGUMENTS: "cli.suggest_arguments", area 14, Error, Agent,
        "A `jadpo suggest` command names an action it doesn't have, or a suggestion the last scan didn't find";
    CLI_TEST_ARGUMENTS: "cli.test_arguments", area 14, Error, Agent,
        "A `jadpo test` command names a path that isn't there, or a seed, a kind or a `--name` it can't use, or asks for `--affected` with nothing to compare with or `--interactive` where it can't open";
    CLI_THREAD_ARGUMENTS: "cli.thread_arguments", area 14, Error, Agent,
        "A `jadpo thread` command names an action it doesn't have, a setting that isn't a Thread dataset, or runs where no code can be typed";
    CLI_TOOLCHAIN_ARGUMENTS: "cli.toolchain_arguments", area 14, Error, Agent,
        "A `jadpo toolchain` command names an action it doesn't have, or a release that isn't kept";
    CLI_TRACE_ARGUMENTS: "cli.trace_arguments", area 14, Error, Agent,
        "A `jadpo trace` command is given no id, or one no kept timeline has, or the start of several requests' ids";
    CLI_TRACES_ARGUMENTS: "cli.traces_arguments", area 14, Error, Agent,
        "A `jadpo traces` command is given something it doesn't take, or a filter it can't read";
    CLI_TRANSLATIONS_ARGUMENTS: "cli.translations_arguments", area 14, Error, Agent,
        "A `jadpo translations` command names no action, one it doesn't have, or a locale the project doesn't translate into";
    CLI_UNKNOWN_COMMAND: "cli.unknown_command", area 14, Error, Agent,
        "A `jadpo` command line starts with a command Jadpo doesn't have, or asks `jadpo help` about a command or rule it doesn't have";
    CLI_UNKNOWN_FLAG: "cli.unknown_flag", area 14, Error, Agent,
        "A `jadpo` command line has a flag the command doesn't take";
    CLI_VERIFIER_START_FAILED: "cli.verifier_start_failed", area 14, Error, Human,
        "The verifier won't start, for want of its credential or a sandbox to run packages in, or because it can't listen";
    CLI_VERSION_ARGUMENTS: "cli.version_arguments", area 14, Error, Agent,
        "A `jadpo version` command is given an argument, which it doesn't take";
    CLI_WATCH_ARGUMENTS: "cli.watch_arguments", area 14, Error, Agent,
        "A `jadpo watch` command names a kind of code it can't watch, or a route, action, query, subscriber, schedule, provider operation, domain or file the project doesn't have";
    CLI_WATCH_TIMED_OUT: "cli.watch_timed_out", area 14, Error, Agent,
        "A `jadpo watch` command's `--timeout` passed before `jadpo dev` ran what it watches as often as it waited for";
    CLI_WHY_ARGUMENTS: "cli.why_arguments", area 14, Error, Agent,
        "A `jadpo why` command names nothing to explain, an id nothing kept, an entity or schedule the project doesn't declare, a production log that doesn't hold the request, or more than one thing";
    CLIENT_EDITED: "client.edited", area 7, Error, Agent,
        "A file of a TypeScript client that `jadpo client ts` writes was changed by hand, or is missing";
    COMPONENT_DECLARATION_INVALID: "component.declaration_invalid", area 22, Error, Agent,
        "A component's declaration doesn't say what it is given, what a call sends or what a setting is";
    COMPONENT_FILE_MISSING: "component.file_missing", area 22, Error, Agent,
        "A component has no template beside it, or no script when it needs one, or one of those files belongs to no component";
    COMPONENT_NAME_MISSING: "component.name_missing", area 22, Error, Agent,
        "A picture, a question or something to press in a component's template has no words for someone who can't see it";
    COMPONENT_SCRIPT_INVALID: "component.script_invalid", area 22, Error, Agent,
        "A component's script has no `start`, or uses something its declaration doesn't list or a component can't have";
    COMPONENT_TEMPLATE_INVALID: "component.template_invalid", area 22, Error, Agent,
        "A component's template isn't whole HTML, or has something the page around it can't hold";
    COMPONENT_UNUSED: "component.unused", area 22, Error, Agent,
        "No page uses a component";
    COMPONENT_USE_INVALID: "component.use_invalid", area 22, Error, Agent,
        "A page doesn't give a component what its declaration asks for, or gives it something else";
    CONFIGURATION_BINDING_EMPTY: "configuration.binding_empty", area 10, Error, Agent,
        "A setting's `binding:` names no environment variable";
    CONFIGURATION_BINDING_INVALID: "configuration.binding_invalid", area 10, Error, Agent,
        "A setting's `binding:` isn't a variable name of capital letters, digits and `_`, in quotes";
    CONFIGURATION_CLIENT_ADDRESS_DUPLICATE: "configuration.client_address_duplicate", area 10, Error, Agent,
        "The app declares `client_address:` twice";
    CONFIGURATION_CLIENT_ADDRESS_HOPS_INVALID: "configuration.client_address_hops_invalid", area 10, Error, Agent,
        "A `client_address:` that counts proxies has no `hops:`, or one that isn't a count from 1";
    CONFIGURATION_CLIENT_ADDRESS_HOPS_UNUSED: "configuration.client_address_hops_unused", area 10, Error, Agent,
        "A `client_address:` gives `hops:` to a source that counts no proxies";
    CONFIGURATION_CLIENT_ADDRESS_INVALID: "configuration.client_address_invalid", area 10, Error, Agent,
        "The app's `client_address:` isn't a block of a `source:` and, for some sources, `hops:`";
    CONFIGURATION_CLIENT_ADDRESS_SOURCE_UNKNOWN: "configuration.client_address_source_unknown", area 10, Error, Agent,
        "A `client_address:` names a `source:` that isn't one of the four `ClientAddressSource` values";
    CONFIGURATION_DEFAULT_INVALID: "configuration.default_invalid", area 10, Error, Agent,
        "A setting's `default:` or `test:` value, or a test's `config:` value, breaks the rules of the setting's type";
    CONFIGURATION_DEFAULT_LITERAL_REQUIRED: "configuration.default_literal_required", area 10, Error, Agent,
        "A setting's `default:` or `test:` value isn't a literal";
    CONFIGURATION_DEFAULT_TYPE: "configuration.default_type", area 10, Error, Agent,
        "A setting's `default:` or `test:` value, or a test's `config:` value, is the wrong kind of value for its type";
    CONFIGURATION_DUPLICATE_BINDING: "configuration.duplicate_binding", area 10, Error, Agent,
        "Two settings read the same environment variable";
    CONFIGURATION_DUPLICATE_OPTION: "configuration.duplicate_option", area 10, Error, Agent,
        "A setting gives one of its options twice, or a test's `config:` gives one setting twice";
    CONFIGURATION_EXPECTED_FIELD: "configuration.expected_field", area 10, Error, Agent,
        "A `config { }` holds something that isn't a setting";
    CONFIGURATION_FIELD_UNKNOWN: "configuration.field_unknown", area 10, Error, Agent,
        "Code or a test names a setting `config { }` doesn't declare";
    CONFIGURATION_LOCAL_CHANGED: "configuration.local_changed", area 14, Error, Human,
        "Something else saved `.env.local` while `jadpo config set` was saving a value in it";
    CONFIGURATION_LOCAL_INVALID_ENCODING: "configuration.local_invalid_encoding", area 14, Error, Human,
        "The `.env.local` file holds bytes that aren't UTF-8 text";
    CONFIGURATION_LOCAL_READ_FAILED: "configuration.local_read_failed", area 14, Error, Human,
        "The `.env.local` file is there, but it couldn't be read: it is a folder, or you aren't allowed to read it";
    CONFIGURATION_LOCAL_SYNTAX: "configuration.local_syntax", area 14, Error, Human,
        "A line of `.env.local` isn't blank, a `#` comment or `NAME=value`, or it sets a variable a line above it already sets";
    CONFIGURATION_LOCAL_UNSAFE_TARGET: "configuration.local_unsafe_target", area 14, Error, Human,
        "The `.env.local` file that `jadpo config set` would save a value in is a link, not an ordinary file";
    CONFIGURATION_LOCAL_WRITE_FAILED: "configuration.local_write_failed", area 14, Error, Human,
        "Saving a value in `.env.local` failed, usually because the project's folder can't be written";
    CONFIGURATION_MOVE_NAME_TAKEN: "configuration.move_name_taken", area 14, Error, Agent,
        "A constant `jadpo config move` was asked to make a setting has the name of a setting `config { }` already declares";
    CONFIGURATION_MOVE_READ_UNSUPPORTED: "configuration.move_read_unsupported", area 14, Error, Agent,
        "A constant `jadpo config move` was asked to make a setting is read where a setting can't be: in a query, an update by `id`, a backfill or another constant's value";
    CONFIGURATION_MOVE_TYPE_UNSUPPORTED: "configuration.move_type_unsupported", area 14, Error, Agent,
        "A constant `jadpo config move` was asked to make a setting has a type one environment variable can't hold, such as a list or an object";
    CONFIGURATION_MULTIPLE_DECLARATIONS: "configuration.multiple_declarations", area 10, Error, Agent,
        "A project declares `config { }` more than once";
    CONFIGURATION_SECRET_DEFAULT: "configuration.secret_default", area 10, Error, Agent,
        "A secret setting has a value in source, in its `default:`, its `test:` or a test's `config:`";
    CONFIGURATION_SECRET_FLOW: "configuration.secret_flow", area 10, Error, Agent,
        "Your code reads a secret setting somewhere other than the few places where Jadpo keeps it on the server";
    CONFIGURATION_SECRET_INVALID: "configuration.secret_invalid", area 10, Error, Agent,
        "A setting's `secret:` isn't `true` or `false`";
    CONFIGURATION_TEST_VALUE_MISSING: "configuration.test_value_missing", area 10, Error, Agent,
        "A test reaches code that reads a setting, and the setting has no value for tests to use";
    CONFIGURATION_TYPE_UNSUPPORTED: "configuration.type_unsupported", area 10, Error, Agent,
        "A setting's type can't be read from one environment variable, or a secret setting's type isn't text";
    CONFIGURATION_UNKNOWN_OPTION: "configuration.unknown_option", area 10, Error, Agent,
        "A setting has an option that settings don't take";
    CONFIGURATION_URL_TYPE: "configuration.url_type", area 10, Error, Agent,
        "A connection's `url:` isn't a setting of the type its driver needs";
    CONFIGURATION_VALUE_INVALID: "configuration.value_invalid", area 14, Error, Human,
        "A setting's value on this machine, from the environment or `.env.local`, or one typed for `jadpo config push`, doesn't fit the type `config.jadpo` gives it";
    CONFIGURATION_VALUE_MISSING: "configuration.value_missing", area 14, Error, Human,
        "A setting `config.jadpo` declares without a `default:` has no value on this machine, in the environment or `.env.local`";
    CONFORM_FAILED: "conform.failed", area 14, Error, Agent,
        "A package's answers to `jadpo package conform` don't fit the capability it fills, or the suite couldn't run";
    CONFORM_REFUSED: "conform.refused", area 14, Error, Human,
        "The conformance suite wasn't sent to the provider's live API, because the app has no connection to the package, nothing sets the connection's credential or address, `ai:` or `email:` doesn't go through it, or the capability is `receiving`, `search`, `publishing` or `bot_check`, which have no live run";
    CONNECTION_ASKS_NOT_GRANTED: "connection.asks_not_granted", area 11, Declinable, Human,
        "A package's service asks to reach a host that its connection's `outbound:` doesn't grant";
    CONNECTION_BORDER_ROUTER_UNUSED: "connection.border_router_unused", area 11, Error, Human,
        "A Matter connection says `border_router: true`, and no code the app runs reaches the connection, so nothing would route";
    CONNECTION_DISK_PATH_INVALID: "connection.disk_path_invalid", area 16, Error, Human,
        "A disk store's `path:` isn't an absolute folder outside the project";
    CONNECTION_DOMAIN_NOT_LISTED: "connection.domain_not_listed", area 11, Error, Human,
        "An action calls an outside service through a connection whose `domains:` list doesn't include the action's domain";
    CONNECTION_KEY_INVALID: "connection.key_invalid", area 11, Error, Agent,
        "A connection gives a key its package or driver doesn't take";
    CONNECTION_KEY_MISSING: "connection.key_missing", area 11, Error, Agent,
        "A connection leaves out a key its package or driver needs";
    CONNECTION_MATTER_REPEATED: "connection.matter_repeated", area 11, Error, Human,
        "An app declares more than one Matter connection, when it runs one fabric";
    CONNECTION_MEMORY_CACHE: "connection.memory_cache", area 16, Declinable, Human,
        "A cache connection keeps its cache in each server's own memory";
    CONNECTION_ON_BEHALF_OF_MISSING: "connection.on_behalf_of_missing", area 11, Error, Agent,
        "A call through a connection whose credential is an OAuth grant doesn't say whose grant it uses with `on_behalf_of:`";
    CONNECTION_PACKAGE_UNKNOWN: "connection.package_unknown", area 11, Error, Agent,
        "A connection names a package the app doesn't hold, or a library package, which needs no connection";
    CONNECTION_SCOPE_NOT_REQUESTED: "connection.scope_not_requested", area 11, Error, Human,
        "A call through a connection whose credential is an OAuth grant reaches an operation whose scope the connection's `scopes:` doesn't ask for";
    CONNECTION_VALUE_INVALID: "connection.value_invalid", area 11, Error, Agent,
        "A connection's key holds a value it can't take, such as a credential that isn't a secret setting";
    CONSOLE_NOT_RUNNING: "console.not_running", area 14, Error, Agent,
        "No `jadpo dev` is serving the developer console of this project on this machine";
    CONSTANT_CYCLE: "constant.cycle", area 3, Error, Agent,
        "A constant's value depends on itself";
    CONSTANT_SIMILAR_EXISTS: "constant.similar_exists", area 3, Declinable, Agent,
        "A constant has the same type and value as another constant";
    CONSTANT_VALUE_NOT_FIXED: "constant.value_not_fixed", area 3, Error, Agent,
        "A constant's value is only known while the app runs, because it comes from a call, `config` or `clock`";
    DATA_BATCH_WRITE_ORDER: "data.batch_write_order", area 5, Error, Agent,
        "An action on D1 reads after a write, uses what an earlier write gave back, or carries on after a write is refused";
    DATA_CACHE_INVALID: "data.cache_invalid", area 5, Error, Agent,
        "An entity's `caches:` names no cache, keeps its records too long or too briefly, or caches records whose policy a cached copy can't be held to";
    DATA_CLEARED_REQUIRED_REFERENCE: "data.cleared_required_reference", area 5, Error, Agent,
        "A reference that can't be `none` is set to be cleared when the record it refers to is deleted";
    DATA_CONFLICT_CANNOT_BREAK: "data.conflict_cannot_break", area 6, Error, Agent,
        "A write's `conflict:` block maps a rule that the write can never break";
    DATA_CONFLICT_UNKNOWN: "data.conflict_unknown", area 6, Error, Agent,
        "A write's `conflict:` block names something that isn't a unique rule, a reference or a transition";
    DATA_CONFLICT_UNMAPPED: "data.conflict_unmapped", area 6, Error, Agent,
        "A write could be refused by a unique rule or a reference, and its `conflict:` block doesn't say which failure the caller gets then";
    DATA_DUPLICATE_RULE: "data.duplicate_rule", area 5, Error, Agent,
        "A unique rule or an index covers the same fields as another, or an index gives one of its settings twice";
    DATA_ENCRYPTED_FIELD_INVALID: "data.encrypted_field_invalid", area 15, Error, Agent,
        "A field that can't be stored sealed, or that says it isn't sealed when its type always is";
    DATA_ENCRYPTED_FIELD_USED: "data.encrypted_field_used", area 15, Error, Agent,
        "An encrypted field is used somewhere the database or a log would have to read it";
    DATA_ENTITY_IN_FIELD: "data.entity_in_field", area 5, Error, Agent,
        "A field holds a whole entity instead of a reference to one";
    DATA_ERASE_FIELD_REQUIRED: "data.erase_field_required", area 15, Error, Human,
        "Erasing a person would clear a field that can't be `none`: a reference whose record erasure keeps, a marked field of a record it anonymises, or a marked field of the person's own record it keeps";
    DATA_ERASE_OWN_FIELD: "data.erase_own_field", area 15, Error, Human,
        "A person's own record says something about erasure it can't: `erase:` on a field with anything but `Erasure.retained` or with no `personal:`, a reference that deletes a record that must stay, or a field named as the column erasure keeps";
    DATA_ERASE_REQUIRED: "data.erase_required", area 15, Error, Human,
        "A `restricted` reference into records that erasing a person deletes doesn't say what erasure does to the record holding it";
    DATA_ERASE_RETENTION_REQUIRED: "data.erase_retention_required", area 15, Error, Human,
        "Erasing a person keeps records with `Erasure.retained`, their own or others', but their entity has no `retention:` saying when they go";
    DATA_ERASE_UNREACHED: "data.erase_unreached", area 15, Error, Agent,
        "A field's `erase:` is on a field erasing a person never reaches: one that isn't a reference, or a reference to records erasure never deletes";
    DATA_ERASURE_LOG_READER_INVALID: "data.erasure_log_reader_invalid", area 15, Error, Agent,
        "The erasure log's `reader:` reads something other than a `SigningKey` setting of its own";
    DATA_ERASURE_LOG_REQUIRED: "data.erasure_log_required", area 15, Error, Human,
        "An action erases a person, and the application doesn't say where the erasure log is kept, so restoring a backup would bring them back";
    DATA_ERASURE_LOG_STORE: "data.erasure_log_store", area 15, Error, Human,
        "The erasure log is kept somewhere restoring a person's database would take it back with them, or somewhere it can't be kept";
    DATA_EXPECTED_VERSION_UNVERSIONED: "data.expected_version_unversioned", area 6, Error, Agent,
        "A write says `expected_version:` of an entity that keeps no `RecordVersion`";
    DATA_EXPIRY_REQUIRED: "data.expiry_required", area 5, Error, Agent,
        "An entity kept in Redis doesn't say with `expires_after:` how long its records live";
    DATA_EXPIRY_UNEXPECTED: "data.expiry_unexpected", area 5, Error, Agent,
        "An entity kept in a database says with `expires_after:` when its records expire, which only an entity in Redis does";
    DATA_FIELD_ENCRYPTION_KEY_INVALID: "data.field_encryption_key_invalid", area 15, Error, Agent,
        "The application's `field_encryption_key:` reads something other than an `EncryptionKey` setting";
    DATA_FIELD_ENCRYPTION_KEY_REQUIRED: "data.field_encryption_key_required", area 15, Error, Human,
        "A field is kept sealed, but the application names no key to seal it with";
    DATA_FIELD_LIST_REQUIRED: "data.field_list_required", area 5, Error, Agent,
        "A `unique:` or `indexes:` section isn't a block of named lists, each of at least one of the entity's fields";
    DATA_FIELD_WITHOUT_JSON: "data.field_without_json", area 5, Error, Agent,
        "A field kept as JSON holds a type with no stored form, such as an event";
    DATA_FILE_FIELD_INVALID: "data.file_field_invalid", area 16, Error, Agent,
        "A `File` field's store, size or types are missing or wrong";
    DATA_GENERATED_TYPE: "data.generated_type", area 5, Error, Agent,
        "A field with `generated:` isn't a required `Instant`";
    DATA_IDENTITY_MISSING: "data.identity_missing", area 5, Error, Agent,
        "An entity has no `id` field";
    DATA_IDENTITY_TYPE: "data.identity_type", area 5, Error, Agent,
        "An entity's `id` isn't a required `Uuid`, has data settings of its own, or is supplied and pins a version other than 7";
    DATA_LIFECYCLE_CONDITION: "data.lifecycle_condition", area 5, Error, Agent,
        "A lifecycle's `visible:` or `when:` condition isn't a plain test of the record's own fields against fixed values";
    DATA_LIFECYCLE_HARD_DELETE: "data.lifecycle_hard_delete", area 6, Error, Human,
        "Code would remove a record that has a lifecycle for good, which only the lifecycle's own purge may do";
    DATA_LIFECYCLE_INITIAL_REQUIRED: "data.lifecycle_initial_required", area 5, Error, Agent,
        "A required field that a lifecycle's transition sets has no starting value in `initial:`";
    DATA_LIFECYCLE_OWNED_FIELD: "data.lifecycle_owned_field", area 6, Error, Agent,
        "A create, update or patch sets a field that only the entity's lifecycle may change";
    DATA_LIFECYCLE_PURGE_AFTER: "data.lifecycle_purge_after", area 5, Error, Agent,
        "A lifecycle's `purge:` has an `after:` that isn't a positive duration or a `Duration` setting";
    DATA_LIFECYCLE_PURGE_SINCE: "data.lifecycle_purge_since", area 5, Error, Agent,
        "A lifecycle's `purge:` has a `since:` that isn't one of the record's `Instant` fields";
    DATA_LIFECYCLE_PURGE_VISIBLE: "data.lifecycle_purge_visible", area 5, Error, Agent,
        "A lifecycle has a `purge:` but no `visible:` saying which records are hidden";
    DATA_LIFECYCLE_SECTION: "data.lifecycle_section", area 5, Error, Agent,
        "A lifecycle, a transition or a `purge:` has a part it doesn't take, lacks one it needs, or gives one twice";
    DATA_LIFECYCLE_TRANSITION_NAME: "data.lifecycle_transition_name", area 5, Error, Agent,
        "A lifecycle's transition is named after an operation the entity already has or one of its fields, or isn't in lower_snake_case";
    DATA_LIFECYCLE_UNKNOWN_FIELD: "data.lifecycle_unknown_field", area 5, Error, Agent,
        "A lifecycle names a field the entity doesn't have";
    DATA_LIFECYCLE_VALUE: "data.lifecycle_value", area 5, Error, Agent,
        "A lifecycle's `set:` or `initial:` gives a field something other than a fixed value";
    DATA_LOOKUP_NOT_EMAIL: "data.lookup_not_email", area 15, Error, Agent,
        "Code looks a record up by a field that doesn't hold an email address, and only an exact email address finds one person";
    DATA_LOOKUP_NOT_UNIQUE: "data.lookup_not_unique", area 15, Error, Human,
        "Code looks a record up by an email field that isn't `unique: true` across the whole table, so an address could find several";
    DATA_NAME_TOO_LONG: "data.name_too_long", area 5, Error, Agent,
        "An entity's or a field's name is too long to be the name of a table or a column";
    DATA_ON_DELETE_NOT_REFERENCE: "data.on_delete_not_reference", area 5, Error, Agent,
        "A field that isn't a reference has `on_delete:`";
    DATA_ON_DELETE_REQUIRED: "data.on_delete_required", area 5, Error, Human,
        "A field refers to a record of another entity but doesn't say what happens to it when that record is deleted";
    DATA_PATCH_FIELD_REQUIRED: "data.patch_field_required", area 6, Error, Agent,
        "A patch's `Input` has a field that isn't optional";
    DATA_PATCH_FIELD_UNKNOWN: "data.patch_field_unknown", area 6, Error, Agent,
        "A patch's `Input` has a field the entity doesn't, or its `when_supplied:` names a field the `Input` doesn't have";
    DATA_PATCH_NOT_INPUT: "data.patch_not_input", area 6, Error, Agent,
        "A patch is given something other than an `Input`";
    DATA_PATCH_OVERLAP: "data.patch_overlap", area 6, Error, Agent,
        "A `when_supplied:` block sets a field that the patch or another of its entries already sets";
    DATA_PERSON_REMOVAL_ACROSS_STORES: "data.person_removal_across_stores", area 15, Error, Human,
        "Something other than erasure would remove a person another store refers to, and nothing would apply what that reference's `erase:` says";
    DATA_PERSONAL_INTO_UNMARKED: "data.personal_into_unmarked", area 15, Declinable, Human,
        "Code sends personal data into a field a package labels `personal: none`, which says the field never holds any";
    DATA_PERSONAL_UNREACHABLE: "data.personal_unreachable", area 15, Error, Human,
        "A field marked as personal data is on an entity erasing a person never reaches, so it could never be found";
    DATA_PERSONAL_UNREAD: "data.personal_unread", area 15, Declinable, Agent,
        "No query, output or action reads a field marked as personal data, so the app holds data it doesn't use";
    DATA_PRIVACY_PERSON_REQUIRED: "data.privacy_person_required", area 15, Error, Human,
        "A data request has no signed-in person to act for, or no address to find them by";
    DATA_PRIVACY_SETTING_INVALID: "data.privacy_setting_invalid", area 15, Error, Agent,
        "A setting under `privacy:` isn't one of its settings, or isn't valid";
    DATA_READ_IN_LOOP: "data.read_in_loop", area 6, Error, Agent,
        "A query or another database read, such as a `get`, is inside a `for` loop";
    DATA_RECORD_VERSION_INVALID: "data.record_version_invalid", area 5, Error, Agent,
        "An entity keeps more than one `RecordVersion`, or one that can be `none`";
    DATA_REDIS_UNSUPPORTED: "data.redis_unsupported", area 5, Error, Human,
        "An entity kept in Redis, or a write of one, uses what only a database keeps, such as a lifecycle, a reference or an index over several fields";
    DATA_REFERENCE_ACROSS_STORES: "data.reference_across_stores", area 5, Error, Human,
        "A field refers to a record of an entity that is kept in a different database";
    DATA_REFERENCE_CYCLE: "data.reference_cycle", area 5, Error, Human,
        "Two or more entities refer to each other through required fields, so none of their records could ever be created first";
    DATA_REPEATED_FIELD: "data.repeated_field", area 5, Error, Agent,
        "A unique rule or an index lists the same field twice";
    DATA_RESERVED_TABLE_NAME: "data.reserved_table_name", area 5, Error, Agent,
        "An entity's table would have a name starting with `jadpo_`";
    DATA_RETENTION_FIELD_REQUIRED: "data.retention_field_required", area 15, Error, Agent,
        "A field's `retention:` is on a field that can't be `none`, so its value could never be cleared";
    DATA_RETENTION_HELD: "data.retention_held", area 15, Error, Human,
        "An entity's `retention:` would delete records that a `restricted` reference keeps from being deleted";
    DATA_RETENTION_LIFECYCLE_FIELD: "data.retention_lifecycle_field", area 15, Error, Human,
        "A field's `retention:` would clear a field the entity's lifecycle owns or reads, changing which records are hidden or undoing what a transition set";
    DATA_RETENTION_PERIOD: "data.retention_period", area 15, Error, Agent,
        "A retention's `after:` isn't a `Duration` setting in `config.jadpo`";
    DATA_RETENTION_SINCE: "data.retention_since", area 15, Error, Agent,
        "A retention's `since:` isn't one of the record's `Instant` fields";
    DATA_RULE_ERASED_FIELD: "data.rule_erased_field", area 15, Error, Agent,
        "A rule across an entity's fields reads a field that erasure or retention clears, so erasing a person could break it";
    DATA_SET_GENERATED_FIELD: "data.set_generated_field", area 6, Error, Agent,
        "A write, a patch or a lifecycle sets `id` or a field the store generates";
    DATA_SQLITE_UNSUPPORTED: "data.sqlite_unsupported", area 5, Error, Human,
        "A query or a write of a store on D1 needs a statement SQLite has no form of";
    DATA_STORE_REQUIRED: "data.store_required", area 5, Error, Human,
        "An entity names no database to live in, and the app declares databases but none called `main`";
    DATA_STORE_UNKNOWN: "data.store_unknown", area 5, Error, Agent,
        "An entity's `store:` names something that isn't one of the app's database connections";
    DATA_STORED_DECIMAL_SCALE: "data.stored_decimal_scale", area 6, Error, Agent,
        "An update by `id` adds or subtracts a decimal with more places than its field keeps";
    DATA_STORED_VALUE_OUTSIDE_UPDATE: "data.stored_value_outside_update", area 6, Error, Agent,
        "A stored field, written `Entity.field`, is read anywhere but an update by `id` of that record";
    DATA_STORED_VALUE_UNPROVEN: "data.stored_value_unproven", area 6, Error, Human,
        "An update by `id` works out a new value from a stored field, and the value could break its type's rules, or it leaves a field an entity's rule reads as stored, and the database can't check the rule";
    DATA_TIME_SERIES_INVALID: "data.time_series_invalid", area 5, Error, Agent,
        "A time-series entity's `time_series:` is wrong, or the entity uses what a TimescaleDB hypertable can't keep, such as a reference to it, a unique rule without its time field or a store that isn't PostgreSQL";
    DATA_TOTAL_INVALID: "data.total_invalid", area 5, Error, Agent,
        "A field's `total:` isn't a count or a sum of another entity's records that refer to its own, kept in the same domain and database";
    DATA_TOTAL_TYPE: "data.total_type", area 5, Error, Agent,
        "A total's type doesn't fit what it totals: a count is built on `Int` with `min: 0`, a sum on what it adds up, and either allows 0";
    DATA_UNIQUE_DECIMAL_PLACES: "data.unique_decimal_places", area 5, Error, Agent,
        "A unique rule covers a field kept as JSON that holds a percentage, or another value whose places its type doesn't fix, which its JSON can write two ways";
    DATA_UNIQUE_NULLABLE_FIELD: "data.unique_nullable_field", area 5, Error, Agent,
        "A unique rule over several fields includes a field that can be `none`";
    DATA_UNIQUE_SINGLE_FIELD: "data.unique_single_field", area 5, Error, Agent,
        "A rule in `unique:` has only one field";
    DATA_UNKNOWN_FIELD: "data.unknown_field", area 5, Error, Agent,
        "A unique rule or an index names a field the entity doesn't have";
    DATA_UNKNOWN_SECTION: "data.unknown_section", area 5, Error, Agent,
        "An entity holds something that is neither a field nor a section it takes";
    DATA_UPDATE_BY_ID_VALUE: "data.update_by_id_value", area 6, Error, Agent,
        "An update by `id` sets a value that the database can't work out on its own, such as one read earlier in the action";
    DATA_VECTOR_STORE_UNSUPPORTED: "data.vector_store_unsupported", area 21, Error, Agent,
        "A field holding a vector is on an entity kept in a store that isn't PostgreSQL";
    DATA_WRITE_BEFORE_CALL: "data.write_before_call", area 6, Error, Agent,
        "A write comes before a later outside call in the same action";
    DATA_WRITE_NOT_ENTITY: "data.write_not_entity", area 6, Error, Agent,
        "A write calls `create`, `update` or `delete` on a type that isn't an entity";
    DATA_WRITE_SECTION_REQUIRED: "data.write_section_required", area 6, Error, Agent,
        "A create or an update doesn't say which fields it sets";
    DATA_WRITE_SECTION_UNEXPECTED: "data.write_section_unexpected", area 6, Error, Agent,
        "A write has a section it doesn't take, gives one twice, or gives `conflict:` as anything but a block";
    DECLINE_NO_REASON: "decline.no_reason", area 1, Error, Agent,
        "A `decline` line gives no reason, or only a blank one";
    DECLINE_NOT_DECLINABLE: "decline.not_declinable", area 1, Error, Agent,
        "A `decline` line names a rule that can't be declined, or no rule at all";
    DECLINE_UNUSED: "decline.unused", area 1, Error, Agent,
        "A `decline` line names a rule that no longer fires on its declaration";
    DELIVERIES_NOT_FOUND: "deliveries.not_found", area 14, Error, Human,
        "The id given to `jadpo deliveries` matches no delivery or schedule run in the database";
    DELIVERIES_UNAVAILABLE: "deliveries.unavailable", area 14, Error, Human,
        "The app's deliveries couldn't be read from their database, because it can't be reached or has no table for them yet";
    DELIVERIES_WRONG_STATE: "deliveries.wrong_state", area 14, Error, Human,
        "A delivery or schedule run was asked to do something its state rules out, such as cancelling one that has already failed";
    DEPLOYABLE_API_UNKNOWN: "deployable.api_unknown", area 14, Error, Agent,
        "A deployable's `serves:` names an API the app doesn't have";
    DEPLOYABLE_EMPTY: "deployable.empty", area 14, Error, Agent,
        "A deployable serves nothing and runs nothing";
    DEPLOYABLE_INVALID: "deployable.invalid", area 14, Error, Agent,
        "A deployable is written in a form `deployables:` doesn't take";
    DEPLOYABLE_MATTER_SHARED: "deployable.matter_shared", area 11, Error, Agent,
        "More than one deployable reaches the Matter connection, whose fabric one server holds";
    DEPLOYABLE_SETTLE_UNRUN: "deployable.settle_unrun", area 14, Error, Agent,
        "A route waits for follow-on work its deployable doesn't run";
    DEPLOYABLE_TARGET_UNKNOWN: "deployable.target_unknown", area 14, Error, Agent,
        "A deployable's `target:` isn't one Jadpo builds for";
    DEPLOYABLE_TARGET_UNSUPPORTED: "deployable.target_unsupported", area 14, Error, Agent,
        "A deployable reaches something its target can't run";
    DEPLOYABLE_TRIGGER_UNKNOWN: "deployable.trigger_unknown", area 14, Error, Agent,
        "A deployable's `runs:` lists something that isn't a trigger";
    DEPLOYABLE_UNSERVED: "deployable.unserved", area 14, Error, Agent,
        "No deployable serves an API the app has, or runs background work the app has";
    DOCUMENTS_PDF_IN_ROUTE: "documents.pdf_in_route", area 16, Error, Agent,
        "A route's action renders a PDF, directly or through an action it calls, which only a subscriber may";
    DOCUMENTS_SETTINGS_INVALID: "documents.settings_invalid", area 16, Error, Agent,
        "An application's `documents:` holds something it doesn't take, a `layout:` that isn't a document layout, or a `connection:` whose package doesn't provide `documents`";
    EFFECT_CALL_IN_LOOP: "effect.call_in_loop", area 3, Error, Agent,
        "An outside call is made for each item of a `for` loop, directly or through an action the loop calls";
    EFFECT_FUNCTION_CALLS_ACTION: "effect.function_calls_action", area 3, Error, Agent,
        "A function, or other code that only works out a value, calls an action or a query";
    EFFECT_FUNCTION_PERSISTENCE: "effect.function_persistence", area 3, Error, Agent,
        "A function, or other code that only works out a value, reads or writes stored data, or calls a store of files, a model or a provider";
    EFFECT_RECURSIVE_ACTION: "effect.recursive_action", area 3, Error, Human,
        "An action calls itself, or calls other actions that end up calling it again";
    EMAIL_ATTACHMENT_LIMIT: "email.attachment_limit", area 16, Error, Agent,
        "An email's attachments may add up to more than its mail package accepts";
    EMAIL_BROWSER_FAILED: "email.browser_failed", area 14, Error, Human,
        "A `jadpo email open` command couldn't start the browser to open a mail's link";
    EMAIL_CONNECTION_REQUIRED: "email.connection_required", area 16, Error, Agent,
        "An action emits an email, or a feature sends one, but the application names no email connection";
    EMAIL_FIELD_UNUSED: "email.field_unused", area 16, Declinable, Agent,
        "An email, partial or document has a field no template and no subject writes";
    EMAIL_HEALTH_PROBLEM: "email.health_problem", area 16, Declinable, Agent,
        "An email's template fails a check of the mail health score";
    EMAIL_PARTIAL_INVALID: "email.partial_invalid", area 16, Error, Agent,
        "An email template includes a partial that doesn't exist, can't be reached from it, or is given the wrong fields";
    EMAIL_SENT_CONTEXT: "email.sent_context", area 16, Error, Agent,
        "Code outside a test reads `email.sent`";
    EMAIL_SENT_IN_BULK: "email.sent_in_bulk", area 16, Declinable, Agent,
        "A transactional email is sent to each item of a loop or a batch with the same words for everyone, as bulk mail is, without bulk mail's unsubscribe";
    EMAIL_SETTINGS_INVALID: "email.settings_invalid", area 16, Error, Agent,
        "An application's `email:` or `display_name:` setting is invalid";
    EMAIL_TEMPLATE_MISSING: "email.template_missing", area 16, Error, Agent,
        "An email or a document has no template, or a template has neither";
    EMAIL_UNSUBSCRIBE_MISSING: "email.unsubscribe_missing", area 16, Error, Agent,
        "A bulk email's template doesn't write its unsubscribe link";
    EVENT_EMIT_INVALID: "event.emit_invalid", area 12, Error, Agent,
        "Something other than an action emits, or what is emitted isn't an event or an email";
    EVENT_SETTINGS_INVALID: "event.settings_invalid", area 12, Error, Agent,
        "The application's `events:` holds something other than a `store:` that names one of its databases";
    EVENT_STORE_REQUIRED: "event.store_required", area 12, Error, Human,
        "An action emits an event, or asks for a later run, but writes no database, and the app names no database to keep its events in";
    FAILURE_ATTEMPT_INFALLIBLE: "failure.attempt_infallible", area 3, Error, Agent,
        "An `attempt` is on something that can't fail";
    FAILURE_ATTEMPT_REQUIRED: "failure.attempt_required", area 3, Error, Agent,
        "A call that can fail is made as if it can't, with nothing passing its failure on or handling it";
    FAILURE_CODE_FORMAT: "failure.code_format", area 4, Error, Agent,
        "A failure's `code:` is empty or isn't lower_snake_case";
    FAILURE_CONTEXT_FIELD_OVERLAP: "failure.context_field_overlap", area 4, Error, Agent,
        "A failure declares a field in both `client:` and `internal:`";
    FAILURE_DUPLICATE_CODE: "failure.duplicate_code", area 4, Error, Human,
        "Two failures have the same code, or a failure has a code the runtime already answers with itself";
    FAILURE_DUPLICATE_CONTEXT_FIELD: "failure.duplicate_context_field", area 4, Error, Agent,
        "A failure is raised with a field given twice, or with a field `json.read` fills in itself";
    FAILURE_DUPLICATE_DECLARATION: "failure.duplicate_declaration", area 4, Error, Agent,
        "A failure is listed twice after `fails`";
    FAILURE_DUPLICATE_MAPPING: "failure.duplicate_mapping", area 4, Error, Agent,
        "An `attempt` block or a `conflict:` block maps the same condition twice";
    FAILURE_INVALID_COVERS_NOTHING: "failure.invalid_covers_nothing", area 4, Error, Agent,
        "An `attempt` block has `invalid:`, but every rule the value can break already has an arm";
    FAILURE_INVALID_OUTSIDE_CONSTRUCTION: "failure.invalid_outside_construction", area 4, Error, Agent,
        "An `attempt` block has `invalid:` on something other than building a value";
    FAILURE_KIND_REQUIRED: "failure.kind_required", area 4, Error, Agent,
        "A failure is declared without a `kind:` saying what sort of failure it is";
    FAILURE_KIND_RUNTIME_ONLY: "failure.kind_runtime_only", area 4, Error, Agent,
        "A failure is declared with a kind only the runtime raises";
    FAILURE_MAPPING_KIND: "failure.mapping_kind", area 4, Error, Agent,
        "A condition is mapped to a failure of the wrong kind";
    FAILURE_MISSING_CONTEXT_FIELD: "failure.missing_context_field", area 4, Error, Agent,
        "A failure is raised without a field it declares";
    FAILURE_OUTCOME_DUPLICATE_ARM: "failure.outcome_duplicate_arm", area 3, Error, Agent,
        "A `match` on a call's outcome handles the same failure twice";
    FAILURE_OUTCOME_INFALLIBLE: "failure.outcome_infallible", area 3, Error, Agent,
        "A `match` on a call's outcome is on a call that can't fail";
    FAILURE_OUTCOME_MISSING_ARM: "failure.outcome_missing_arm", area 3, Error, Agent,
        "A `match` on a call's outcome doesn't handle every failure the call can give";
    FAILURE_OUTCOME_PATTERN_INVALID: "failure.outcome_pattern_invalid", area 3, Error, Agent,
        "A `match` on a call's outcome has an arm with a pattern for values";
    FAILURE_OUTCOME_SUBJECT_REQUIRED: "failure.outcome_subject_required", area 3, Error, Agent,
        "A `match` with `success(...)` arms is on a value or a construction, not a call";
    FAILURE_OUTCOME_SUCCESS_DUPLICATE: "failure.outcome_success_duplicate", area 3, Error, Agent,
        "A `match` on a call's outcome has two `success(...)` arms";
    FAILURE_OUTCOME_SUCCESS_MISSING: "failure.outcome_success_missing", area 3, Error, Agent,
        "A `match` on a call's outcome has no `success(...)` arm";
    FAILURE_OUTCOME_SUCCESS_VALUE_REQUIRED: "failure.outcome_success_value_required", area 3, Error, Agent,
        "A `match` on a call's outcome has `propagate` in its `success(...)` arm";
    FAILURE_OUTCOME_UNKNOWN_ARM: "failure.outcome_unknown_arm", area 3, Error, Agent,
        "A `match` on a call's outcome has an arm for a failure the call can't give";
    FAILURE_OUTCOME_WILDCARD: "failure.outcome_wildcard", area 3, Error, Agent,
        "A `match` on a call's outcome uses `_` for its failures";
    FAILURE_PROPAGATE_PLACEMENT: "failure.propagate_placement", area 3, Error, Agent,
        "A `propagate` isn't the result of a failure arm of a `match` on a call";
    FAILURE_REJECT_PLACEMENT: "failure.reject_placement", area 3, Error, Agent,
        "A `reject` is inside an expression";
    FAILURE_RULE_CANNOT_BREAK: "failure.rule_cannot_break", area 4, Error, Agent,
        "An `attempt` block maps a rule to a failure, but the value being built can never break that rule";
    FAILURE_RULE_UNMAPPED: "failure.rule_unmapped", area 4, Error, Agent,
        "An `attempt` block builds a value that can break one of its type's rules, and no arm says which failure that gives";
    FAILURE_STALE_DECLARATION: "failure.stale_declaration", area 4, Error, Agent,
        "A function or action lists a failure after `fails` that nothing in it can ever raise or pass on";
    FAILURE_UNDECLARED_PROPAGATION: "failure.undeclared_propagation", area 4, Error, Agent,
        "A function or action can end with a failure that its `fails` list doesn't name";
    FAILURE_UNKNOWN_CONTEXT_FIELD: "failure.unknown_context_field", area 4, Error, Agent,
        "A failure is raised with a field it doesn't declare";
    FAILURE_UNKNOWN_MAPPING: "failure.unknown_mapping", area 4, Error, Agent,
        "An `attempt` block maps a condition that what it attempts doesn't have";
    FILES_UNAVAILABLE: "files.unavailable", area 14, Error, Human,
        "A store of files couldn't be reached, read or written by a `jadpo files` command, or its settings have no value here";
    FLAG_DECLARATION_INVALID: "flag.declaration_invalid", area 16, Error, Agent,
        "A flag in `flags { }` isn't a `Bool` or an enum of plain variants, or its `default:`, `owner:` or `expires:` is missing or isn't valid";
    FLAG_EXPIRED: "flag.expired", area 16, Error, Human,
        "A flag's `expires:` date has passed while the flag is still declared";
    FLAG_READ_CONTEXT: "flag.read_context", area 16, Error, Agent,
        "A function, a constant or other pure code reads a flag, which only an action, a test or a route's `run:` can";
    FLAG_STORE_INVALID: "flag.store_invalid", area 16, Error, Agent,
        "Flags' settings in `app.jadpo` hold something other than a database's `store:`";
    FLAG_STORE_REQUIRED: "flag.store_required", area 16, Error, Human,
        "An app declares flags but no database named to keep their state in, because it has several databases or none";
    FLAG_TENANT_READ: "flag.tenant_read", area 16, Error, Agent,
        "A read of a flag decided by tenant names no tenant, or a read of a flag decided by user names one";
    FLAG_UNKNOWN: "flag.unknown", area 16, Error, Agent,
        "Code or a test's `flags:` names a flag that `flags { }` doesn't declare";
    FLAG_VALUE_UNTESTED: "flag.value_untested", area 16, Error, Agent,
        "A flag is read where no test that reaches the read gives it one of its values";
    FLAGS_UNAVAILABLE: "flags.unavailable", area 14, Error, Human,
        "The flags' state couldn't be read or changed in their database, because it can't be reached, has no table for them yet, or changed while the command ran";
    FORMAT_CHANGES_REQUIRED: "format.changes_required", area 14, Error, Agent,
        "A file `jadpo fmt --check` read isn't laid out as `jadpo fmt` would write it";
    FORMAT_UNSAFE: "format.unsafe", area 14, Error, Human,
        "A file was left as it was, because what the formatter made of it didn't read back as the same code, which is a mistake in Jadpo's formatter";
    FORMAT_WRITE_FAILED: "format.write_failed", area 14, Error, Human,
        "A file `jadpo fmt` formatted couldn't be written, usually because it is read-only";
    IMPORT_DUPLICATE: "import.duplicate", area 1, Error, Agent,
        "A file imports the same name twice, or has two `use` lines for one folder";
    IMPORT_MISSING: "import.missing", area 1, Error, Agent,
        "A file uses a name declared elsewhere in the project without bringing it in on a `use` line";
    IMPORT_UNKNOWN: "import.unknown", area 1, Error, Agent,
        "A `use` line names a folder or a name that isn't there";
    IMPORT_UNNEEDED: "import.unneeded", area 1, Error, Agent,
        "A file imports a name it already sees without a `use` line, such as a built-in or something its test subject declares";
    IMPORT_UNUSED: "import.unused", area 1, Error, Agent,
        "A `use` line brings in something the file doesn't use";
    INSTALL_CALL_BROKEN: "install.call_broken", area 14, Error, Agent,
        "A change to the app's API breaks a call another app in the same repository makes through the package it made from that API";
    INSTALL_FETCH_FAILED: "install.fetch_failed", area 14, Error, Human,
        "Installing a package couldn't read its git repository, or found no release there at the tag you gave, or couldn't read another Jadpo app's API";
    INSTALL_IN_USE: "install.in_use", area 14, Error, Agent,
        "A package `jadpo package remove` was asked to remove is still brought in by the app's code";
    INSTALL_LINK_REFUSED: "install.link_refused", area 14, Error, Agent,
        "A package is linked to a checkout in a CI run or a production build";
    INSTALL_NOT_IN_REGISTRY: "install.not_in_registry", area 14, Error, Human,
        "The registry has no package of the name you gave, or no such release of it";
    INSTALL_NOT_PROVED: "install.not_proved", area 14, Error, Human,
        "The registry's answers don't prove the release is the one in its public log";
    INSTALL_SURFACE_MISMATCH: "install.surface_mismatch", area 14, Error, Human,
        "The package you are installing has code that offers something different from its committed `surface.jadpo_record`";
    INSTALL_YANKED: "install.yanked", area 14, Error, Human,
        "The release you asked for has been yanked, so it can't be newly installed";
    JOURNEY_BUTTON_INVALID: "journey.button_invalid", area 22, Error, Agent,
        "A page's button doesn't say which route it calls, or what it needs or how it looks isn't something a button has";
    JOURNEY_BUTTON_REFUSAL: "journey.button_refusal", area 22, Error, Agent,
        "A page's button can be refused by a rule of the app, and the page neither holds it back nor says why";
    JOURNEY_BUTTON_STAGE: "journey.button_stage", area 22, Error, Agent,
        "A page shows a button at a stage its action can't move the record on from";
    JOURNEY_BUTTON_UNUSABLE: "journey.button_unusable", area 22, Error, Agent,
        "A page has a button that nobody who may open the page may use";
    JOURNEY_FORM_CHOICES_REQUIRED: "journey.form_choices_required", area 22, Error, Agent,
        "A form asks someone to pick another record and doesn't say which route lists them, or what each is called";
    JOURNEY_FORM_FIELD_MISSING: "journey.form_field_missing", area 22, Error, Agent,
        "A form or a button never asks for something its route needs";
    JOURNEY_FORM_FILE: "journey.form_file", area 22, Error, Agent,
        "A form or a button asks for a file and doesn't name a route that gives it somewhere to go";
    JOURNEY_FORM_INVALID: "journey.form_invalid", area 22, Error, Agent,
        "A form leaves out its route or its steps, asks for something twice, or asks for something its route doesn't take";
    JOURNEY_FORM_REFUSAL: "journey.form_refusal", area 22, Error, Agent,
        "A form doesn't say which answer to go back to when its route refuses it, or names a refusal the route never gives";
    JOURNEY_ITEM_INVALID: "journey.item_invalid", area 22, Error, Agent,
        "A journey or one of its stages holds an item it doesn't take, gives one twice, leaves one out, or gives one a value it can't have";
    JOURNEY_LEAVE_ADDRESS_INVALID: "journey.leave_address_invalid", area 22, Error, Agent,
        "A page's button leaves for something its route doesn't return, or that isn't a web address";
    JOURNEY_LEAVE_SITE_REQUIRED: "journey.leave_site_required", area 22, Error, Agent,
        "A page's button leaves for another site without naming the setting that holds the only one it may be";
    JOURNEY_ONLY_INVALID: "journey.only_invalid", area 22, Error, Human,
        "A page's `only:` names something that isn't a role, or people its routes refuse, or is on a page anyone may open";
    JOURNEY_PATH_INVALID: "journey.path_invalid", area 22, Error, Agent,
        "A journey's `path:` isn't a path, or one of its placeholders is typed, named twice or shares its segment";
    JOURNEY_PATH_TAKEN: "journey.path_taken", area 22, Error, Agent,
        "A journey's page has the address of a route or of another journey";
    JOURNEY_PERSON_INVALID: "journey.person_invalid", area 22, Error, Agent,
        "A page doesn't say whom its words are for, or names someone who can't open it or can't do what it waits for";
    JOURNEY_ROUTE_INVALID: "journey.route_invalid", area 22, Error, Agent,
        "A page names a route the app doesn't have, one its address can't give what it needs, or one that doesn't return or send what the page needs";
    JOURNEY_STAGE_MISSING: "journey.stage_missing", area 22, Error, Agent,
        "A journey leaves out a stage its record can be at";
    JOURNEY_STAGE_NEXT_REQUIRED: "journey.stage_next_required", area 22, Error, Agent,
        "A journey's stage doesn't say who it waits for or how it ends, says both, or ends where the record can still move on";
    JOURNEY_STAGES_INVALID: "journey.stages_invalid", area 22, Error, Agent,
        "A journey's `stages:` doesn't name an entity's stage field, or lists a stage twice or one the field doesn't have";
    LATER_AFTER_INVALID: "later.after_invalid", area 12, Error, Agent,
        "A later run's `after:` is written as a duration of zero or less";
    LATER_CONTEXT: "later.context", area 12, Error, Agent,
        "Code outside an action calls `later.run` or `later.cancel`";
    LATER_NOT_STORABLE: "later.not_storable", area 12, Error, Agent,
        "A value `later.run` saves with its run, an argument of `run:`'s action or its `key:`, has no stored form, such as a request's `Input`";
    LATER_RUN_INVALID: "later.run_invalid", area 12, Error, Agent,
        "A later run's `run:` isn't one call of an action in the calling action's own domain, or `later.run` is given no `after:` or no `run:`";
    LAYOUT_ASSET_UNREFERENCED: "layout.asset_unreferenced", area 1, Error, Agent,
        "A file that isn't Jadpo sits in a code folder, and no declaration uses it";
    LAYOUT_CALL_DIRECTION: "layout.call_direction", area 1, Error, Human,
        "Code in `shared/` uses a declaration that belongs to one domain";
    LAYOUT_FILE_NAME_MISMATCH: "layout.file_name_mismatch", area 1, Error, Agent,
        "A file's name doesn't match the declaration it holds, or the file holds a second declaration that needs its own";
    LAYOUT_PROMOTION_REQUIRED: "layout.promotion_required", area 1, Error, Agent,
        "A declaration is used beyond the file that holds it";
    LAYOUT_ROUTE_PREFIX_MISMATCH: "layout.route_prefix_mismatch", area 1, Error, Agent,
        "A route group's prefix doesn't match its file name";
    LAYOUT_TEST_WITHOUT_SUBJECT: "layout.test_without_subject", area 1, Error, Agent,
        "A test file has no file of the same name beside it";
    LAYOUT_UNKNOWN_LOCATION: "layout.unknown_location", area 1, Error, Agent,
        "A file is somewhere the project layout has no place for";
    LAYOUT_UNUSED_DECLARATION: "layout.unused_declaration", area 1, Error, Agent,
        "A declaration nothing uses is left in the code";
    LAYOUT_WRONG_FOLDER: "layout.wrong_folder", area 1, Error, Agent,
        "A declaration is in a folder that doesn't hold its kind";
    LIBRARY_SIMILAR_EXISTS: "library.similar_exists", area 1, Declinable, Agent,
        "A function does the same as a library function that already exists";
    MANIFEST_PROTOCOL_MISMATCH: "manifest.protocol_mismatch", area 14, Error, Agent,
        "A monitoring product's endpoint answers the manifest protocol's requests differently from the protocol";
    MANIFEST_SEND_FAILED: "manifest.send_failed", area 14, Error, Human,
        "A build's manifest had nowhere to go, or the endpoint `jadpo manifest send` gives it to couldn't be reached or refused it";
    MATTER_REMOVE_UNREACHABLE: "matter.remove_unreachable", area 14, Error, Human,
        "A device couldn't be reached to take it off the fabric, and `jadpo matter remove` wasn't told to forget it";
    MATTER_UNAVAILABLE: "matter.unavailable", area 14, Error, Human,
        "The running app couldn't be asked about its Matter devices, because it isn't running on this machine, has no Matter connection, or couldn't do what was asked";
    MIGRATION_APPLY_FAILED: "migration.apply_failed", area 14, Error, Human,
        "Applying the project's migrations to a database stopped at a step that failed";
    MIGRATION_BACKFILL_CAN_FAIL: "migration.backfill_can_fail", area 5, Error, Agent,
        "A migration fills a field with a backfill that can fail";
    MIGRATION_BACKFILL_OUTSIDE_ROW: "migration.backfill_outside_row", area 5, Error, Agent,
        "A migration's backfill reads something other than the record it fills";
    MIGRATION_DECISION_INVALID: "migration.decision_invalid", area 5, Error, Agent,
        "A migration's decision doesn't fit the change it is about";
    MIGRATION_DECISION_REQUIRED: "migration.decision_required", area 5, Error, Human,
        "A migration needs your decision, such as a value for records already stored, and its `changes.jadpo` doesn't give one yet";
    MIGRATION_DECISION_UNKNOWN: "migration.decision_unknown", area 5, Error, Agent,
        "A migration decides about something that isn't changing";
    MIGRATION_DROP_NOT_ACCEPTED: "migration.drop_not_accepted", area 14, Error, Human,
        "A migration removes data, and no acceptance in the project says a person agreed to it";
    MIGRATION_EXTENSION_MISSING: "migration.extension_missing", area 14, Error, Human,
        "The project's migrations need a PostgreSQL extension, such as pgvector, that the database server doesn't offer or preload, or that the role applying them can't create";
    MIGRATION_EXTENSION_OUTDATED: "migration.extension_outdated", area 14, Error, Human,
        "The database server's PostgreSQL extension, such as pgvector, is older than the project's migrations and queries need";
    MIGRATION_OUT_OF_DATE: "migration.out_of_date", area 5, Error, Agent,
        "The entities ask for a database schema that no migration has written yet, because they are new or have changed since the latest migration";
    MIGRATION_RECORD_INVALID: "migration.record_invalid", area 5, Error, Human,
        "A file in a migration's folder is missing, can't be read, or was changed by hand, so Jadpo can't use the migration";
    MIGRATION_STORE_DIVERGED: "migration.store_diverged", area 14, Error, Human,
        "The migrations a database has applied don't match the project's: one has changed since it ran, the project doesn't have one, or one comes out of order";
    MIGRATION_UNFINISHED: "migration.unfinished", area 5, Error, Agent,
        "A migration's decisions are written, but its SQL wasn't written from them";
    NAMING_FOLDED_COLLISION: "naming.folded_collision", area 1, Error, Agent,
        "Two names in the project become the same file name";
    NAMING_GENERIC_NAME: "naming.generic_name", area 1, Error, Agent,
        "A domain or library is called something generic, such as `helpers` or `utils`, that says nothing about what it holds";
    NAMING_ROUND_TRIP: "naming.round_trip", area 1, Error, Agent,
        "An `UpperCamelCase` name has consecutive capitals, so it doesn't convert to its file name and back unchanged";
    PACKAGE_ACTION_INVALID: "package.action_invalid", area 11, Error, Agent,
        "A package's action does something package code may not";
    PACKAGE_ADVISORY: "package.advisory", area 14, Error, Human,
        "An advisory is against a declaration of an installed package that the app reaches";
    PACKAGE_DECODE_REPORTS_INVALID: "package.decode_reports_invalid", area 11, Error, Agent,
        "Application's `packages:` sets `report_decode_failures:` to something other than `true` or `false`";
    PACKAGE_DIGEST_MISMATCH: "package.digest_mismatch", area 11, Error, Human,
        "The files of an installed package in `packages/` have been changed, added or removed since it was installed";
    PACKAGE_EMAILS_FOLDER: "package.emails_folder", area 11, Error, Agent,
        "A package holds email templates";
    PACKAGE_INDEX_INVALID: "package.index_invalid", area 11, Error, Agent,
        "A package's index is missing, or holds something an index can't";
    PACKAGE_LICENCE_NOT_ALLOWED: "package.licence_not_allowed", area 11, Error, Human,
        "An installed package says its licence is proprietary, but it wasn't installed from a git repository or made from another Jadpo app's API";
    PACKAGE_NAME_MISMATCH: "package.name_mismatch", area 11, Error, Agent,
        "A package's index gives a different name from its folder";
    PACKAGE_NAME_TAKEN: "package.name_taken", area 11, Error, Human,
        "A package has the same name as one of the app's domains, libraries, declarations or other packages";
    PACKAGE_NOT_INSTALLED: "package.not_installed", area 11, Error, Human,
        "The app's lock file, `jadpo.lock`, lists a package whose folder in `packages/` isn't there";
    PACKAGE_NOT_LOCKED: "package.not_locked", area 11, Error, Human,
        "A package sits in `packages/`, but `jadpo.lock` has no line for it, so it was copied in rather than installed";
    PACKAGE_NOT_PUBLIC: "package.not_public", area 11, Error, Agent,
        "Code uses a declaration of a package that the package doesn't mark `public`";
    PACKAGE_OPERATION_INVALID: "package.operation_invalid", area 11, Error, Agent,
        "A provider package's operation holds something it can't, or lacks something it needs";
    PACKAGE_OWN_SOURCE_INVALID: "package.own_source_invalid", area 11, Error, Agent,
        "Application's `packages:` lists your company's git locations wrongly";
    PACKAGE_PERSONAL_UNLABELLED: "package.personal_unlabelled", area 15, Error, Agent,
        "A field a provider package sends carries no personal-data label: a category, a standard type that is personal data, or `personal: none`";
    PACKAGE_PROVIDER_INVALID: "package.provider_invalid", area 11, Error, Agent,
        "A provider file holds something it can't, or lacks `protocol:`";
    PACKAGE_PROVIDER_MISSING: "package.provider_missing", area 11, Error, Agent,
        "A package has resources but no `provider.jadpo`";
    PACKAGE_PROVIDER_TRANSLATIONS: "package.provider_translations", area 11, Error, Agent,
        "A provider package carries translations";
    PACKAGE_READS_APP: "package.reads_app", area 11, Error, Agent,
        "A package's code reaches out of the package, to `shared/`, a domain, a root file or another package the app installs";
    PACKAGE_RESERVED_NAME: "package.reserved_name", area 11, Error, Agent,
        "An app's own integration takes a name kept for an official package";
    PACKAGE_STANDARD_CANDIDATE: "package.standard_candidate", area 11, Declinable, Agent,
        "A provider package's field looks like a standard type the package doesn't use, or like personal data it doesn't mark";
    PACKAGE_VERSION_NEEDED: "package.version_needed", area 11, Error, Agent,
        "Your code names something through a package that the app holds in two versions, without saying which version it means";
    PACKAGE_VERSION_UNNEEDED: "package.version_unneeded", area 11, Error, Agent,
        "A name written through a package held in one version carries that version";
    PACKAGE_WIRE_INVALID: "package.wire_invalid", area 11, Error, Agent,
        "A provider package's field or failure says how it is sent in a way it can't";
    PACKAGE_WIRE_NAME_INVALID: "package.wire_name_invalid", area 11, Error, Agent,
        "A `wire_name:` is outside a provider package, or repeats or empties a spelling";
    PAGE_KEPT_INVALID: "page.kept_invalid", area 22, Error, Agent,
        "What `keeps:` has each browser hold between visits can't be made, kept or used as written";
    PAGE_LINK_INVALID: "page.link_invalid", area 22, Error, Agent,
        "A page leads to an address no page of the app has, or to one whose placeholders nothing fills";
    PAGE_MAPS_INVALID: "page.maps_invalid", area 22, Error, Agent,
        "The map service an app names isn't one its pages can draw a map from";
    PAGE_ORIGIN_INVALID: "page.origin_invalid", area 22, Error, Agent,
        "A site's `origin:` doesn't read a `Url` setting, or `browser_session:` says the app's address too";
    PAGE_PART_INVALID: "page.part_invalid", area 22, Error, Agent,
        "A page shows, searches by or does something the route it loads doesn't give or take";
    PAGE_PHONE_APP_INVALID: "page.phone_app_invalid", area 22, Error, Agent,
        "The app's `phone_apps:` can't be made into an app for a phone as it is written";
    PAGE_PLATFORM_INVALID: "page.platform_invalid", area 22, Error, Agent,
        "A page names a platform Jadpo doesn't have, or changes on one what can't differ between them";
    PAGES_APP_NOT_WRITTEN: "pages.app_not_written", area 14, Error, Human,
        "You ran `jadpo pages android`, and writing the app's project into `build/android` failed";
    PAGES_AXE_UNAVAILABLE: "pages.axe_unavailable", area 14, Error, Human,
        "The copy of axe-core that `jadpo pages check` checks accessibility with couldn't be fetched or read";
    PAGES_CHECK_FAILED: "pages.check_failed", area 14, Error, Agent,
        "One of the app's pages is slow to load, or can't be used by everyone";
    PAGES_NO_BROWSER: "pages.no_browser", area 14, Error, Human,
        "The app's pages couldn't be checked, because this machine has no Chrome to open them in";
    PAGES_PRODUCTION_REFUSED: "pages.production_refused", area 14, Error, Human,
        "The app's pages were to be checked with a database that isn't on this machine, which may be production";
    PAGES_UNAVAILABLE: "pages.unavailable", area 14, Error, Human,
        "The database the app's pages are checked with couldn't be reached or has migrations not yet applied, or the browser stopped";
    POLICY_BATCH_TENANT_MISSING: "policy.batch_tenant_missing", area 9, Error, Agent,
        "A batch reaches a tenant's records but saves no value naming which tenant, so every run would find none of them";
    POLICY_BINDING_INVALID: "policy.binding_invalid", area 9, Error, Agent,
        "A grant, a membership or a `tenant:` names something that can't say who is allowed or where";
    POLICY_CALL_UNGRANTED: "policy.call_ungranted", area 9, Security, Human,
        "An action listed under `actions:` calls another action that refuses some of the people the listed action's line lets in";
    POLICY_CHANNEL_UNGRANTED: "policy.channel_ungranted", area 9, Error, Human,
        "A channel lets nobody subscribe: its key's record's `read:` grants, or its line under `channels:`, let no caller in, or a channel without a key has no line";
    POLICY_DECLARATION_DUPLICATE: "policy.declaration_duplicate", area 9, Error, Agent,
        "An entity declares `policy:` twice, or the app declares root `policy { }` twice";
    POLICY_EFFECT_DUPLICATE: "policy.effect_duplicate", area 9, Error, Agent,
        "A policy gives the same grant list twice, or lists one action twice under `actions:`";
    POLICY_EFFECT_UNGRANTED: "policy.effect_ungranted", area 9, Error, Human,
        "A route runs an action that nobody is allowed to call, because nothing in the app says who may";
    POLICY_EFFECT_UNKNOWN: "policy.effect_unknown", area 9, Error, Agent,
        "A `policy:`, a `membership:` or root `policy { }` holds something that isn't one of its settings";
    POLICY_EVENT_TENANT_UNPROVED: "policy.event_tenant_unproved", area 9, Error, Agent,
        "An event or a batch names a tenant its action never reached under its caller's policy";
    POLICY_FIELD_WIDENS_ENTITY: "policy.field_widens_entity", area 9, Error, Agent,
        "A field's own `policy:` lets in someone its record's grants don't";
    POLICY_GRANT_CHAINED: "policy.grant_chained", area 9, Error, Agent,
        "A grant goes through another record whose own grants go through a record of their own, a second hop";
    POLICY_GRANT_CONDITION_INVALID: "policy.grant_condition_invalid", area 9, Error, Agent,
        "A grant's `when:` tests something other than the record's own fields";
    POLICY_INVITATION_INVALID: "policy.invitation_invalid", area 9, Error, Agent,
        "An `invitation:` leaves out one of its four fields, or names one that isn't what it needs: its tenancy reference, a unique `Hash`, a membership's role or an `Instant`";
    POLICY_INVITATION_STORE_UNSUPPORTED: "policy.invitation_store_unsupported", area 9, Error, Agent,
        "An entity with `invitation:` is kept in D1 or Redis, where redeeming it and creating the membership it lets in can't run in one transaction";
    POLICY_LOOKUP_UNCHECKED: "policy.lookup_unchecked", area 9, Error, Human,
        "An action looks a person up by email with no permission check of its own before it: it isn't listed under `actions:`, its line names `Access.public`, or its line can't be checked before the lookup";
    POLICY_MATTER_DEVICES_TENANT: "policy.matter_devices_tenant", area 9, Error, Human,
        "An app with a `tenant:` lists an action that reaches the fabric's devices for someone a tenant's record decides, though the fabric's devices belong to no tenant";
    POLICY_MEMBERSHIP_DUPLICATE: "policy.membership_duplicate", area 9, Error, Agent,
        "An entity declares `membership:` twice, or gives its `member:`, `role:` or `requires:` twice";
    POLICY_MEMBERSHIP_MEMBER_REQUIRED: "policy.membership_member_required", area 9, Error, Agent,
        "A `membership:` doesn't say who holds the role in `member:`";
    POLICY_MEMBERSHIP_ROLE_REQUIRED: "policy.membership_role_required", area 9, Error, Agent,
        "A `membership:` doesn't say which field holds the role in `role:`";
    POLICY_MEMBERSHIP_SCOPE_REQUIRED: "policy.membership_scope_required", area 9, Error, Agent,
        "A `membership:` doesn't say what the role is held in";
    POLICY_OUTPUT_FIELD_UNPROVED: "policy.output_field_unproved", area 9, Error, Agent,
        "A query or action lets a caller see a field's value, directly or through what it decides, though not every caller may read that field";
    POLICY_PUBLIC_GRANT_MISSING: "policy.public_grant_missing", area 9, Error, Human,
        "A route that anyone may call, with no sign-in, reads or changes a record that only signed-in people are allowed to see";
    POLICY_REQUIREMENT_INVALID: "policy.requirement_invalid", area 9, Error, Agent,
        "A role's line in `requires:` holds something a requirement can't";
    POLICY_REQUIREMENT_UNSATISFIABLE: "policy.requirement_unsatisfiable", area 9, Error, Human,
        "A role's requirement asks for a sign-in that no way in the app can give";
    POLICY_REQUIREMENTS_INCOMPLETE: "policy.requirements_incomplete", area 9, Error, Human,
        "A membership's `requires:` leaves out one of its roles";
    POLICY_ROLE_FIELD_CREATE_FORBIDDEN: "policy.role_field_create_forbidden", area 9, Error, Agent,
        "An action sets the user field a `create:` grant depends on from the request instead of the caller";
    POLICY_ROLE_UNBOUND: "policy.role_unbound", area 9, Error, Agent,
        "A grant names a role no membership holds, or the app's tenant has no membership held in it";
    POLICY_SCOPE_AMBIGUOUS: "policy.scope_ambiguous", area 9, Error, Agent,
        "An entity has two references a role or the tenant could apply through, and doesn't say which";
    POLICY_SCOPE_DUPLICATE: "policy.scope_duplicate", area 9, Error, Agent,
        "A membership gives `scope:` twice, or a policy gives `tenant:` twice";
    POLICY_SCOPE_MISSING: "policy.scope_missing", area 9, Error, Agent,
        "An entity names a role held in another record, or belongs to the app's tenant, but has no reference to that record";
    POLICY_SUBJECT_DUPLICATE: "policy.subject_duplicate", area 9, Error, Agent,
        "A grant list names the same caller twice";
    POLICY_SYSTEM_GRANT_MISSING: "policy.system_grant_missing", area 9, Error, Human,
        "A schedule or subscriber reaches something whose list doesn't name `Access.system`, the one way an entity lets background work in";
    PRIVACY_UNAVAILABLE: "privacy.unavailable", area 14, Error, Human,
        "The app's data requests couldn't be read from their database, because it can't be reached or has no table for them yet";
    PROMPT_FREE_TEXT_IN_INSTRUCTIONS: "prompt.free_text_in_instructions", area 21, Error, Agent,
        "A prompt writes a free-text value, such as text a user typed, in its instructions rather than in its request";
    PROMPT_PLACEHOLDER_TYPE: "prompt.placeholder_type", area 21, Error, Agent,
        "A prompt's field is of a type a prompt can't send, such as bytes, a file, a secret or a value that may be `none`";
    PROMPT_PLACEHOLDER_UNKNOWN: "prompt.placeholder_unknown", area 21, Error, Agent,
        "A prompt's text writes a placeholder that names no field of its type, or a brace on its own";
    PROMPT_PLACEHOLDER_UNUSED: "prompt.placeholder_unused", area 21, Error, Agent,
        "A prompt's type has a field that its prompt file never writes";
    PROMPT_SECTION_MISSING: "prompt.section_missing", area 21, Error, Agent,
        "A prompt's `.prompt` file doesn't hold `# Instructions` then `# Request`, each once and with text, or a prompt type and its file aren't both there";
    PROTOCOL_MISMATCH: "protocol.mismatch", area 14, Error, Agent,
        "A registry's OpenAPI document differs from the registry protocol";
    PROTOCOL_UNREADABLE: "protocol.unreadable", area 14, Error, Agent,
        "The document given to `jadpo package protocol` couldn't be read as OpenAPI's JSON";
    PUBLISH_BEHAVIOUR_CHANGED: "publish.behaviour_changed", area 14, Error, Human,
        "An example or test of a package's last release fails against its new version, and the change isn't marked a fix";
    PUBLISH_BREAKING_CHANGE: "publish.breaking_change", area 14, Error, Human,
        "A package's new version changes or removes something its last release offered, within the same major version";
    PUBLISH_CHANGELOG_MISSING: "publish.changelog_missing", area 14, Error, Agent,
        "The new version's section of a package's `CHANGELOG.md` doesn't say why it is released";
    PUBLISH_DESCRIPTION_MISSING: "publish.description_missing", area 14, Error, Agent,
        "A public type, failure, library or library function of a package has no `///` description";
    PUBLISH_EXAMPLE_FAILED: "publish.example_failed", area 14, Error, Agent,
        "An example in a package's `///` description doesn't compile, or doesn't hold when it runs as a test";
    PUBLISH_EXAMPLE_MISSING: "publish.example_missing", area 14, Error, Agent,
        "A function of a package's public library has no example in its description, or can fail in a way no example or test shows";
    PUBLISH_FAILED: "publish.failed", area 14, Error, Agent,
        "The registry's verifier refused the release";
    PUBLISH_FILE_NOT_ALLOWED: "publish.file_not_allowed", area 14, Error, Agent,
        "A commit holds a file a release can't: anything but Jadpo source and the package's text files";
    PUBLISH_LICENCE_PROPRIETARY: "publish.licence_proprietary", area 14, Error, Human,
        "A package's licence is `Licence.proprietary`, which the public registry refuses";
    PUBLISH_NOT_AT_TAG: "publish.not_at_tag", area 14, Error, Agent,
        "What `jadpo package publish` would ask for isn't a pushed `v<version>` tag whose commit is the one checked out";
    PUBLISH_PUBLISHER_MISMATCH: "publish.publisher_mismatch", area 14, Error, Human,
        "A release names another publisher than the one asked to publish it";
    PUBLISH_PUBLISHER_MISSING: "publish.publisher_missing", area 14, Error, Human,
        "A package's index names no publisher, and it has to for the registry";
    PUBLISH_REPOSITORY_REFUSED: "publish.repository_refused", area 14, Error, Human,
        "The package's repository isn't one the registry can fetch: a public git repository reached over HTTPS";
    PUBLISH_SAMPLE_MISSING: "publish.sample_missing", area 14, Error, Agent,
        "A package with recipes has no sample app with one domain to compile them in";
    PUBLISH_STALE_FILES: "publish.stale_files", area 14, Error, Agent,
        "A commit's `surface.jadpo_record` or changelog list isn't what the package's code gives";
    PUBLISH_TOO_LARGE: "publish.too_large", area 14, Error, Human,
        "A commit's release is past the size limit";
    PUBLISH_TYPE_UNREVIEWED: "publish.type_unreviewed", area 14, Error, Agent,
        "A provider package's public type isn't in its `reviewed:` list";
    PUBLISHING_INVALID: "publishing.invalid", area 12, Error, Agent,
        "A connection in `publishing:` isn't one events are published through, an entity's `webhooks:` lists an event that names none of its records, or either lists an event that can't leave the app";
    QUERY_AGGREGATE_ARGUMENT: "query.aggregate_argument", area 6, Error, Agent,
        "An aggregate in a query is missing an argument it needs, or is given one it doesn't take";
    QUERY_AGGREGATE_FIELD: "query.aggregate_field", area 6, Error, Agent,
        "An aggregate in a query is worked out over a field it can't add up, compare or average";
    QUERY_AGGREGATE_UNKNOWN: "query.aggregate_unknown", area 6, Error, Agent,
        "An `aggregate:` section isn't a block of `count`, `sum`, `min`, `max` or `average` entries";
    QUERY_BUCKET_INVALID: "query.bucket_invalid", area 6, Error, Agent,
        "A `temporal.bucket`'s `every:` isn't a duration written out that divides a day exactly in whole seconds, from `1s` to `1d`";
    QUERY_CACHE_INVALID: "query.cache_invalid", area 5, Error, Agent,
        "A query's `cache:` names no cache, keeps its entries too long or too briefly, or caches what a cache may not hold";
    QUERY_CONDITION_UNSUPPORTED: "query.condition_unsupported", area 6, Error, Agent,
        "A query's `where:` or `where_present:` line holds a condition the database can't serve";
    QUERY_EVERY_UNSUPPORTED: "query.every_unsupported", area 6, Error, Agent,
        "A query says `limit: every` where it can't read every record that matches: a page's `size:`, an include, or a list ordered by `nearest`";
    QUERY_FROM_NOT_ENTITY: "query.from_not_entity", area 6, Error, Agent,
        "A query's `from:` names something that isn't an entity";
    QUERY_GEOMETRY_FIELD: "query.geometry_field", area 6, Error, Agent,
        "A map-layer query's `geometry:` names a field whose type isn't the shape the layer's result type says each feature holds";
    QUERY_GROUP_KEY: "query.group_key", area 6, Error, Agent,
        "A query's `group:` section isn't a block of fields and time buckets it can group records by";
    QUERY_INCLUDE_DEPTH: "query.include_depth", area 6, Error, Human,
        "A query's includes nest more than two levels deep: records inside records inside records";
    QUERY_INCLUDE_ERASED_READS: "query.include_erased_reads", area 15, Error, Human,
        "A query that finds erased people reads more than their `id` and the fields erasure keeps of them";
    QUERY_INCLUDE_ERASED_UNUSED: "query.include_erased_unused", area 15, Error, Agent,
        "A query says `include_erased: true` on an entity that keeps nothing of an erased person";
    QUERY_INCLUDE_HIDDEN_UNUSED: "query.include_hidden_unused", area 6, Error, Agent,
        "A query says `include_hidden: true` for an entity no lifecycle hides records of";
    QUERY_INCLUDE_RESULT: "query.include_result", area 6, Error, Agent,
        "A query's result type has no field of the right shape to hold what an include reads";
    QUERY_INCLUDE_UNKNOWN: "query.include_unknown", area 6, Error, Agent,
        "A query's `include:` isn't a block of references to or from its entity, in the same store";
    QUERY_LIMIT_RANGE: "query.limit_range", area 6, Error, Agent,
        "A query's `limit:` could be less than 1, either as written or because its value's type allows it";
    QUERY_LIMIT_UNBOUNDED: "query.limit_unbounded", area 6, Error, Agent,
        "A query's `limit:` or page `size:` has no upper bound";
    QUERY_NEAREST_EXACT: "query.nearest_exact", area 21, Declinable, Agent,
        "A query orders by `nearest` on a vector too long for an index, so each call reads every record";
    QUERY_NEAREST_PAGE: "query.nearest_page", area 21, Error, Agent,
        "A query ordered by `nearest` returns a page of records";
    QUERY_NEAREST_TYPE: "query.nearest_type", area 21, Error, Agent,
        "A query's `nearest` order measures from something it can't, sits beside another order, or doesn't agree with what the query returns";
    QUERY_NEAREST_UNINDEXED: "query.nearest_unindexed", area 21, Error, Agent,
        "A query orders by `nearest` on a vector field with no fixed length";
    QUERY_NOT_UNIQUE: "query.not_unique", area 6, Error, Agent,
        "A query that returns one record, or none, picks it by a test that several records could match";
    QUERY_OPTIONAL_VALUE: "query.optional_value", area 6, Error, Agent,
        "A query uses a value that may be absent where it needs one, or `where_present:` with one that is always there";
    QUERY_ORDER_DIRECTION: "query.order_direction", area 6, Error, Agent,
        "An entry of a query's `order:` has no direction, or one it can't sort in";
    QUERY_ORDER_FIELD: "query.order_field", area 6, Error, Agent,
        "A query sorts records by a field, such as a `Bool` or an enum with data, that the database and Jadpo don't order the same way";
    QUERY_OTHER_DOMAIN: "query.other_domain", area 6, Error, Human,
        "A query in one domain reads the records of an entity that belongs to another domain";
    QUERY_PAGE_SETTING: "query.page_setting", area 6, Error, Agent,
        "A query's `page:` isn't a block holding a `size:` and a `PageCursor` in `after:`";
    QUERY_REDIS_UNSUPPORTED: "query.redis_unsupported", area 6, Error, Human,
        "A query reads an entity kept in Redis in a way only a database can serve, such as a range, an `include` or an order";
    QUERY_REPEATED_SECTION: "query.repeated_section", area 6, Error, Agent,
        "A query gives one of its sections twice, or includes the same field twice";
    QUERY_RESULT_FIELD: "query.result_field", area 6, Error, Agent,
        "The fields of a query's result type don't match what the query reads";
    QUERY_RESULT_RULE: "query.result_rule", area 6, Error, Agent,
        "A query returns a type that has rules across its fields";
    QUERY_RESULT_TYPE: "query.result_type", area 6, Error, Agent,
        "A query returns something other than its entity or a type its fields can fill";
    QUERY_SECTION_REQUIRED: "query.section_required", area 6, Error, Agent,
        "A query leaves out a section its result type needs, such as `from:`, or the `limit:` that bounds a list";
    QUERY_SECTION_UNEXPECTED: "query.section_unexpected", area 6, Error, Agent,
        "A query or one of its includes holds a section its result doesn't take";
    QUERY_UNKNOWN_FIELD: "query.unknown_field", area 6, Error, Agent,
        "A query names a field its entity doesn't have";
    QUERY_UNKNOWN_SECTION: "query.unknown_section", area 6, Error, Agent,
        "A query's block holds a section Jadpo doesn't know";
    QUERY_VALUE_UNSUPPORTED: "query.value_unsupported", area 6, Error, Agent,
        "A query uses a value it would have to work out, or reads inside one that may be absent";
    RATE_LIMITS_STORE_INVALID: "rate_limits.store_invalid", area 16, Error, Agent,
        "The `rate_limits:` block names a store that can't count rate limits, or holds something it doesn't take";
    RATE_LIMITS_STORE_REQUIRED: "rate_limits.store_required", area 16, Error, Agent,
        "A deployable built for Workers has nowhere to count its rate limits";
    RATE_LIMITS_WINDOW_UNSUPPORTED: "rate_limits.window_unsupported", area 16, Error, Agent,
        "A rate limit counted in Cloudflare's binding has a window other than 10 or 60 seconds";
    RECEIVING_INVALID: "receiving.invalid", area 12, Error, Agent,
        "A queue in `receiving:` isn't a connection a queue is read through, or doesn't say where each message's id and type are and which events it may be";
    RECORD_EDITED: "record.edited", area 18, Error, Agent,
        "A record file that Jadpo writes holds something Jadpo couldn't have written, or can't be read";
    RECORD_FORMAT_NEWER: "record.format_newer", area 18, Error, Human,
        "A record file in the project was written by a newer Jadpo, in a format this one can't read";
    RECORD_OUT_OF_DATE: "record.out_of_date", area 18, Error, Agent,
        "A record file that Jadpo writes from your code is missing, or no longer matches the code";
    RECORDING_FAILED: "recording.failed", area 14, Error, Agent,
        "A recording by `jadpo package record` or `jadpo ai record` got no answer worth keeping from the sandbox or the model, or its call couldn't be made";
    RECORDING_REFUSED: "recording.refused", area 14, Error, Human,
        "A recording was refused before anything was sent, because its connection would call a live API or has nothing set for its sandbox, its package is installed, or there is nothing to ask its prompt with";
    REGISTRY_UNREACHABLE: "registry.unreachable", area 14, Error, Human,
        "The registry couldn't be reached, or answered in a way that can't be read";
    REPLAY_DIFFERED: "replay.differed", area 14, Error, Agent,
        "A request `jadpo replay` replayed was answered with another status or code, or took another path, than its recording kept";
    REPLAY_NO_BROWSER: "replay.no_browser", area 14, Error, Human,
        "What a browser reported of a page couldn't be done again, because this machine has no Chrome to open the page in";
    REVIEW_FETCH_FAILED: "review.fetch_failed", area 14, Error, Agent,
        "The pull request `jadpo review` names couldn't be fetched, or its remote has none of that number";
    REVIEW_LINK_OUTSIDE: "review.link_outside", area 14, Error, Human,
        "A pull request's `jadpo.lock` links a package to a folder outside the pull request, which its review would read";
    REVIEW_NOT_WRITTEN: "review.not_written", area 14, Error, Human,
        "No report could be written for a pull request: its source has errors, it removes the project, or its base's release writes no review page";
    REVIEW_WORKTREE_CHANGED: "review.worktree_changed", area 14, Error, Human,
        "The worktree an earlier `jadpo review` of this pull request made holds edits or commits made since";
    ROUTE_API_UNKNOWN: "route.api_unknown", area 7, Error, Agent,
        "A route group names an API the application doesn't declare";
    ROUTE_ARGUMENT_INVALID: "route.argument_invalid", area 7, Error, Agent,
        "A route passes what it runs something it didn't read from the request";
    ROUTE_AUTHENTICATION_INVALID: "route.authentication_invalid", area 7, Error, Human,
        "A route's `authentication:` line holds something other than `RouteAuthentication.none` or `RouteAuthentication.fresh`";
    ROUTE_BINDING_UNUSED: "route.binding_unused", area 7, Error, Agent,
        "A route reads a placeholder or an `input:` it never passes on";
    ROUTE_CACHE_INVALID: "route.cache_invalid", area 7, Error, Agent,
        "A route's `cache:` isn't `immutable`, or it keeps an answer a public cache may not hold";
    ROUTE_CALLS_PAST_DEADLINE: "route.calls_past_deadline", area 11, Error, Agent,
        "The outside calls a route makes could, at their slowest, take longer than the route is allowed to run";
    ROUTE_CONFIRM_INVALID: "route.confirm_invalid", area 8, Error, Agent,
        "A route's `confirm:` holds something other than `Confirmation.passkey`, or no signed-in person could confirm the route";
    ROUTE_DEADLINE_INVALID: "route.deadline_invalid", area 7, Error, Agent,
        "A route's `deadline:` isn't a duration above zero and at most 60 seconds";
    ROUTE_HEADER_CREDENTIAL: "route.header_credential", area 7, Error, Agent,
        "A route's input reads a header that sign-in or the runtime reads first, such as `Authorization`, a cookie or `Idempotency-Key`";
    ROUTE_HEADER_DUPLICATE: "route.header_duplicate", area 7, Error, Agent,
        "Two fields of an input read the same header";
    ROUTE_HEADER_NAME_INVALID: "route.header_name_invalid", area 7, Error, Agent,
        "A field's `header:` isn't a valid HTTP header name";
    ROUTE_HEADER_NOT_SCALAR: "route.header_not_scalar", area 7, Error, Agent,
        "A field read from a header isn't a single value";
    ROUTE_INPUT_NOT_INPUT: "route.input_not_input", area 7, Error, Agent,
        "A route's `input:` isn't an `Input` type";
    ROUTE_ITEM_DUPLICATE: "route.item_duplicate", area 7, Error, Agent,
        "A route or a route group gives an item twice";
    ROUTE_ITEM_UNKNOWN: "route.item_unknown", area 7, Error, Agent,
        "A route or a route group has an item it doesn't take";
    ROUTE_OUTPUT_MISMATCH: "route.output_mismatch", area 7, Error, Agent,
        "A route says it sends something other than what it runs returns";
    ROUTE_OUTPUT_NOT_OUTPUT: "route.output_not_output", area 7, Error, Agent,
        "A route's `output:` isn't an `Output` type";
    ROUTE_OUTPUT_REQUIRED: "route.output_required", area 7, Error, Agent,
        "A route doesn't say what it sends, with `output:` or `status: SuccessStatus.no_content`";
    ROUTE_OUTPUT_UNEXPECTED: "route.output_unexpected", area 7, Error, Agent,
        "A route that answers `SuccessStatus.no_content` has an `output:`";
    ROUTE_PATH_OVERLAP: "route.path_overlap", area 7, Error, Agent,
        "Two routes could answer the same request, or a route takes a path the runtime answers itself";
    ROUTE_PLACEHOLDER_DUPLICATE: "route.placeholder_duplicate", area 7, Error, Agent,
        "A route's path names a placeholder twice, or names one `input`";
    ROUTE_PLACEHOLDER_TYPE: "route.placeholder_type", area 7, Error, Agent,
        "A placeholder in a path isn't a whole segment typed with a named scalar or an `X.id`";
    ROUTE_PREFIX_API: "route.prefix_api", area 7, Error, Agent,
        "A route group's prefix doesn't start with its API's prefix";
    ROUTE_PREFIX_REQUIRED: "route.prefix_required", area 7, Error, Agent,
        "A route group has no `prefix:`, or its prefix isn't a path";
    ROUTE_QUERY_FIELD_UNSUPPORTED: "route.query_field_unsupported", area 7, Error, Agent,
        "A field read from the query string isn't a scalar, an enum or a list of them";
    ROUTE_RATE_LIMIT_INVALID: "route.rate_limit_invalid", area 16, Error, Agent,
        "A `rate_limit:` doesn't say how many requests over how long, or says it wrongly";
    ROUTE_RUN_INVALID: "route.run_invalid", area 7, Error, Agent,
        "A route's `run:` isn't a call of a named action or query";
    ROUTE_RUN_KIND: "route.run_kind", area 7, Error, Agent,
        "A `GET` route runs an action that isn't read-only, or a route of another method runs a query";
    ROUTE_RUN_REQUIRED: "route.run_required", area 7, Error, Agent,
        "A route doesn't say what it runs";
    ROUTE_SECRET_OUTSIDE_BODY: "route.secret_outside_body", area 7, Error, Agent,
        "A route reads a secret value from a URL or a header";
    ROUTE_SENDS_INVALID: "route.sends_invalid", area 7, Error, Agent,
        "A route's `sends:` isn't a media type, or what it sends isn't exactly one `Bytes` field";
    ROUTE_SETTLE_INVALID: "route.settle_invalid", area 7, Error, Agent,
        "A route's `settle:` isn't an answer query and a wait shorter than its deadline, or the route has nothing to wait for";
    ROUTE_STATUS_INVALID: "route.status_invalid", area 7, Error, Agent,
        "A route's `status:` isn't a `SuccessStatus`";
    ROUTE_STREAM_INVALID: "route.stream_invalid", area 7, Error, Agent,
        "A route that streams a model's answer says another `status:` or waits with `settle:`";
    ROUTE_WEBSOCKET_INVALID: "route.websocket_invalid", area 7, Error, Agent,
        "A `WEBSOCKET` route takes no message and hears no channel, takes something other than an `Input` or a message with no `output:`, runs something other than an action in `run:`, `opened:` or `closed:`, passes `input` to `opened:` or `closed:` or `close` to `opened:`, or holds an item a socket doesn't take";
    RUNS_UNAVAILABLE: "runs.unavailable", area 14, Error, Human,
        "The app's unfinished runs couldn't be read from their database, because it can't be reached or has no table for them yet";
    SCHEDULE_AT_INVALID: "schedule.at_invalid", area 12, Error, Agent,
        "A schedule's `at:` isn't a clock time to the minute, or, over records, a `LocalTime` field of the record";
    SCHEDULE_EACH_INVALID: "schedule.each_invalid", area 12, Error, Agent,
        "A schedule's `each:` isn't an entity of the schedule's own domain that is kept in a store";
    SCHEDULE_EVERY_INVALID: "schedule.every_invalid", area 12, Error, Agent,
        "A schedule's `every:` says how often it runs in something other than a whole number of seconds, minutes, hours or days";
    SCHEDULE_ITEM_INVALID: "schedule.item_invalid", area 12, Error, Agent,
        "A schedule holds an item it doesn't take or gives one twice, leaves out `run:`, gives both or neither of `every:` and `at:`, or gives `at:` without `zone:`";
    SCHEDULE_ON_INVALID: "schedule.on_invalid", area 12, Error, Agent,
        "A schedule's `on:` isn't a list of `Weekday`s each given once, or, over records, a `List<Weekday>` or `Set<Weekday>` field of the record";
    SCHEDULE_RUN_INVALID: "schedule.run_invalid", area 12, Error, Agent,
        "A schedule's `run:` isn't a call of an action in the schedule's own domain, with no arguments, or, over records, with the record or fields read through it";
    SCHEDULE_SETTINGS_INVALID: "schedule.settings_invalid", area 12, Error, Agent,
        "The application's `schedules:` holds a `store:` that isn't one of its databases, a `trigger:` that isn't a `ScheduleTrigger`, or a setting it doesn't take";
    SCHEDULE_STORE_REQUIRED: "schedule.store_required", area 12, Error, Human,
        "An app has a schedule but no database named to keep its state in, because it has several databases or none";
    SCHEDULE_ZONE_INVALID: "schedule.zone_invalid", area 12, Error, Agent,
        "A schedule's `zone:` isn't a `Zone`, or, over records, a `Zone` field of the record";
    SCHEDULES_LEASE_HELD: "schedules.lease_held", area 14, Error, Human,
        "A schedule was run by hand while another run of it still holds its lease, so it wasn't run again";
    SCHEDULES_NO_TICK: "schedules.no_tick", area 14, Error, Human,
        "A schedule was run by hand against a deployment, and no tick of the app picked the run up in time, so nothing ran";
    SCHEDULES_RUN_FAILED: "schedules.run_failed", area 14, Error, Human,
        "A schedule run by hand ended in a failure, or its run on the app never ended";
    SCHEDULES_UNAVAILABLE: "schedules.unavailable", area 14, Error, Human,
        "The app's schedules couldn't be read from their database, because it can't be reached or has no table for them yet";
    SEARCH_REINDEX_FAILED: "search.reindex_failed", area 14, Error, Human,
        "An entity's index couldn't be rebuilt in its engine, because nothing sets the engine's settings, the database or the engine can't be reached, or the engine refused a record";
    SEARCH_SETTINGS_INVALID: "search.settings_invalid", area 16, Error, Agent,
        "An entity's `search:` holds something it doesn't take, or leaves out what it needs";
    SEARCH_UNDECLARED: "search.undeclared", area 16, Error, Agent,
        "A query searches an entity by words that has no `search:` section";
    SEED_FAILED: "seed.failed", area 14, Error, Agent,
        "A seed `jadpo seed` ran stopped at a call that failed or faulted, and the calls before it stay in the database";
    SEED_PRODUCTION_REFUSED: "seed.production_refused", area 14, Error, Human,
        "A seed was run against a database that isn't on this machine, which may be production";
    SEED_UNAVAILABLE: "seed.unavailable", area 14, Error, Human,
        "The database a seed runs against couldn't be reached, so nothing was run";
    SEMANTIC_AI_BUDGET_MISSING: "semantic.ai_budget_missing", area 21, Error, Agent,
        "An application's `ai:` settings don't give a daily limit on tokens";
    SEMANTIC_AI_DIMENSIONS_MISMATCH: "semantic.ai_dimensions_mismatch", area 21, Error, Agent,
        "The vector type an embedding is asked for has a different length from the model's embeddings, or `ai:` doesn't say how long those are";
    SEMANTIC_AI_FIELD_REFUSED: "semantic.ai_field_refused", area 21, Error, Agent,
        "A value from a field marked `to_models: false`, which must never be sent to a model, reaches a prompt or text sent for an embedding";
    SEMANTIC_AI_FIELD_UNMARKED: "semantic.ai_field_unmarked", area 21, Error, Agent,
        "Code stores a value from a field marked as personal data, or `to_models: false`, in a field that doesn't carry the same marks";
    SEMANTIC_AI_MODEL_LITERAL: "semantic.ai_model_literal", area 21, Error, Agent,
        "A model's name is written out in code instead of coming from a `ModelId` setting";
    SEMANTIC_AI_OUTPUT_TYPE: "semantic.ai_output_type", area 21, Error, Agent,
        "The type a model is asked to answer as holds something a model's answer can't be";
    SEMANTIC_AI_PERSONAL_DATA_NOT_ALLOWED: "semantic.ai_personal_data_not_allowed", area 21, Error, Human,
        "Your code sends a model personal data of a kind, such as health records, that the app's `ai:` settings don't allow it to send";
    SEMANTIC_APPLICATION_SECTION_UNKNOWN: "semantic.application_section_unknown", area 1, Error, Agent,
        "An `application { }` block has a section Jadpo doesn't know";
    SEMANTIC_AUTH_METHOD_DUPLICATE: "semantic.auth_method_duplicate", area 8, Error, Agent,
        "A way of signing in is declared twice in `authentication { }` or `sign_in:`";
    SEMANTIC_AUTH_METHOD_UNKNOWN: "semantic.auth_method_unknown", area 8, Error, Agent,
        "An `authentication { }` or `sign_in:` block names a way of signing in the language doesn't have";
    SEMANTIC_AUTH_NOT_SET_UP: "semantic.auth_not_set_up", area 8, Error, Human,
        "A route needs a signed-in caller, but the app declares no way for anyone to sign in";
    SEMANTIC_AUTH_PRINCIPAL_REQUIRED: "semantic.auth_principal_required", area 8, Error, Agent,
        "A sign-in method signs in a kind of caller the principal doesn't declare";
    SEMANTIC_AUTH_SETTING_INVALID: "semantic.auth_setting_invalid", area 8, Error, Agent,
        "A sign-in setting has a value it can't take";
    SEMANTIC_AUTH_SETTING_REQUIRED: "semantic.auth_setting_required", area 8, Error, Agent,
        "A way of signing in is missing a setting it needs, or code relies on one the app hasn't set up";
    SEMANTIC_AUTH_SETTING_UNKNOWN: "semantic.auth_setting_unknown", area 8, Error, Agent,
        "A sign-in method has a setting it doesn't take";
    SEMANTIC_DUPLICATE_DECLARATION: "semantic.duplicate_declaration", area 1, Error, Agent,
        "A name, or a test's sentence, is already taken where it is declared";
    SEMANTIC_FAKE_INVALID: "semantic.fake_invalid", area 13, Error, Agent,
        "A test's `fakes:` scripts an operation or an answer that the app's connections and prompts don't have";
    SEMANTIC_FIXTURE_FILE_INVALID: "semantic.fixture_file_invalid", area 13, Error, Agent,
        "A test's `fixture_file` names a file its domain's `fixtures/files/` doesn't hold, one of a type a `File` can't hold, or a store that doesn't keep files";
    SEMANTIC_MISSING_RETURN: "semantic.missing_return", area 3, Error, Agent,
        "A function, action or query can end without giving its result, or a `return` gives no value";
    SEMANTIC_MULTIPLE_APPLICATIONS: "semantic.multiple_applications", area 8, Error, Agent,
        "A project declares more than one `application { }`";
    SEMANTIC_MULTIPLE_AUTHENTICATION: "semantic.multiple_authentication", area 8, Error, Agent,
        "A project declares more than one `authentication { }`";
    SEMANTIC_MULTIPLE_LOCALE_DECLARATIONS: "semantic.multiple_locale_declarations", area 10, Error, Agent,
        "A project declares more than one `locales { }`";
    SEMANTIC_MULTIPLE_PRINCIPALS: "semantic.multiple_principals", area 8, Error, Agent,
        "A project declares more than one `principal { }`";
    SEMANTIC_MULTIPLE_SUGGESTIONS: "semantic.multiple_suggestions", area 14, Error, Agent,
        "A project declares more than one `suggestions { }`";
    SEMANTIC_NAME_CASE: "semantic.name_case", area 1, Error, Agent,
        "A name has the wrong case for what it names";
    SEMANTIC_NOT_CALLABLE: "semantic.not_callable", area 1, Error, Agent,
        "Code calls something that can't be called, or can't be called from where it is";
    SEMANTIC_OWN_DOMAIN_QUALIFICATION: "semantic.own_domain_qualification", area 1, Error, Agent,
        "Code calls an action or a query in its own domain through the domain's name";
    SEMANTIC_PRINCIPAL_VARIANT_DUPLICATE: "semantic.principal_variant_duplicate", area 8, Error, Agent,
        "A principal declares `user:` or `service:` twice";
    SEMANTIC_PRINCIPAL_VARIANT_INVALID: "semantic.principal_variant_invalid", area 8, Error, Agent,
        "A principal's `user:` or `service:` isn't a `subject:` and an optional `active:` condition";
    SEMANTIC_PRINCIPAL_VARIANT_REQUIRED: "semantic.principal_variant_required", area 8, Error, Agent,
        "A principal declares neither `user:` nor `service:`";
    SEMANTIC_PRINCIPAL_VARIANT_UNKNOWN: "semantic.principal_variant_unknown", area 8, Error, Agent,
        "A principal declares a kind of caller other than `user:` or `service:`";
    SEMANTIC_REQUEST_INVALID: "semantic.request_invalid", area 13, Error, Agent,
        "A route test's `request { }` doesn't fit its route, or something only a route test uses appears elsewhere";
    SEMANTIC_REQUEST_ITEM_DUPLICATE: "semantic.request_item_duplicate", area 13, Error, Agent,
        "A route test's `request { }` gives an item, or a placeholder in `params:`, twice";
    SEMANTIC_REQUEST_ROUTE_UNKNOWN: "semantic.request_route_unknown", area 13, Error, Agent,
        "A route test's `request { }` names a method and path that no route in the app answers";
    SEMANTIC_REVOCATION_DELAY_INVALID: "semantic.revocation_delay_invalid", area 8, Error, Agent,
        "An application's `revocation_delay:` isn't a duration above zero";
    SEMANTIC_STANDARD_NAMESPACE_RESERVED: "semantic.standard_namespace_reserved", area 1, Error, Agent,
        "A declaration, domain, library or variable takes the name of a standard-library namespace";
    SEMANTIC_STANDARD_OPERATION_MOVED: "semantic.standard_operation_moved", area 19, Error, Agent,
        "Code calls a standard-library operation by a name it has moved from";
    SEMANTIC_STANDARD_OPERATION_QUALIFICATION: "semantic.standard_operation_qualification", area 1, Error, Agent,
        "A standard-library operation is called without its namespace";
    SEMANTIC_TEST_SETTING_DUPLICATE: "semantic.test_setting_duplicate", area 13, Error, Agent,
        "A test gives one of its settings, `clock:`, `config:`, `fakes:` or `flags:`, twice";
    SEMANTIC_UNKNOWN_CALLEE: "semantic.unknown_callee", area 1, Error, Agent,
        "A call names something the code can't reach by that name";
    SEMANTIC_UNKNOWN_NAME: "semantic.unknown_name", area 1, Error, Agent,
        "The code uses a name that nothing in the project or the standard library declares";
    SEMANTIC_UNREACHABLE_CODE: "semantic.unreachable_code", area 3, Error, Agent,
        "Code comes after a statement that always leaves, so it can never run";
    SEMANTIC_UNUSED_RESULT: "semantic.unused_result", area 3, Error, Agent,
        "A value is computed and thrown away";
    SEMANTIC_UNUSED_VARIABLE: "semantic.unused_variable", area 3, Error, Agent,
        "A variable is given a value that nothing ever reads";
    SEMANTIC_WRONG_NAME_KIND: "semantic.wrong_name_kind", area 1, Error, Agent,
        "A name is used as a type or a failure, and it is something else";
    SERVICES_UNAVAILABLE: "services.unavailable", area 14, Error, Human,
        "The running app couldn't be asked about its services, because it isn't running on this machine, or couldn't do what was asked of one";
    STEP_CONTEXT: "step.context", area 12, Error, Human,
        "An action makes several changing calls from somewhere a retry can't carry on where it stopped, such as a route whose API doesn't require `Idempotency-Key`";
    STEP_ENCRYPTION_KEY_REQUIRED: "step.encryption_key_required", area 12, Error, Human,
        "An action makes several changing calls, but the app names no key to encrypt the answers it keeps from them";
    STEP_LARGE_OUTPUT: "step.large_output", area 12, Error, Agent,
        "An action makes several changing calls, and one of them is an operation its package marks `large_output: true`";
    STEP_LATE_FAILURE: "step.late_failure", area 12, Declinable, Agent,
        "An action can fail for good after a call that changes something outside the app took effect, leaving that change behind";
    STEP_SETTINGS_INVALID: "step.settings_invalid", area 12, Error, Agent,
        "The application's `steps:` holds something other than an `encryption_key:` that reads a `SigningKey` setting";
    STEP_STORE_REQUIRED: "step.store_required", area 12, Error, Human,
        "An action makes several changing calls but writes no database, and the app names no database to keep the record of its calls in";
    STEP_TOO_MANY: "step.too_many", area 12, Error, Agent,
        "An action makes more than 8 changing calls on one way through it";
    STEP_UNKEYED: "step.unkeyed", area 12, Error, Agent,
        "An action makes a changing call that takes no idempotency key, and another changing call beside it";
    STORE_ACTION_SPANS_STORES: "store.action_spans_stores", area 6, Error, Human,
        "An action writes to two databases, itself or through an action it calls, but an action's writes all commit in one database";
    SUBSCRIBER_ARGUMENT_INVALID: "subscriber.argument_invalid", area 12, Error, Agent,
        "A subscriber's `run:` passes something other than its event or a field of it";
    SUBSCRIBER_EVENT_INVALID: "subscriber.event_invalid", area 12, Error, Agent,
        "A subscriber's `on:` names something other than an event, such as an entity or a plain type";
    SUBSCRIBER_ITEM_INVALID: "subscriber.item_invalid", area 12, Error, Agent,
        "A subscriber holds an item it doesn't take, gives one twice or leaves out `on:` or `run:`";
    SUBSCRIBER_RETRY_INVALID: "subscriber.retry_invalid", area 12, Error, Agent,
        "A subscriber's `retry:` holds something other than 1 to 100 tries and up to 30 days to keep trying";
    SUBSCRIBER_RUN_INVALID: "subscriber.run_invalid", area 12, Error, Agent,
        "A subscriber's `run:` isn't a call of an action in the subscriber's own domain";
    SUGGEST_RECORD_INVALID: "suggest.record_invalid", area 14, Error, Agent,
        "A suggestions record `jadpo suggest` reads, `ignored_suggestions.jadpo_record` or `taught_suggestions.jadpo_record`, isn't as Jadpo writes it";
    SUGGEST_SHARE_FAILED: "suggest.share_failed", area 14, Error, Human,
        "Jadpo HQ couldn't be reached, or refused what `jadpo suggest share` sent, so the entries wait to be shared again";
    SYNTAX_ASSERTION_FORM: "syntax.assertion_form", area 13, Error, Agent,
        "A test checks a value with another language's assertion instead of `assert`";
    SYNTAX_ASYNC_AWAIT: "syntax.async_await", area 3, Error, Agent,
        "A function or a call is marked `async` or `await`";
    SYNTAX_ATTEMPT_PLACEMENT: "syntax.attempt_placement", area 3, Error, Agent,
        "An `attempt` is written inside an expression instead of starting a statement";
    SYNTAX_COLLECTION_TYPE: "syntax.collection_type", area 2, Error, Agent,
        "A collection type is written in another language's form instead of `List<T>`, `Set<T>` or `Map<K, V>`";
    SYNTAX_COLON_REQUIRED: "syntax.colon_required", area 3, Error, Agent,
        "A member inside braces is written without the colon between its name and its value";
    SYNTAX_COMMENT_STYLE: "syntax.comment_style", area 1, Error, Agent,
        "A comment is written with `#` or `/* */` instead of `//`";
    SYNTAX_CONDITION_BRACKETS: "syntax.condition_brackets", area 3, Error, Agent,
        "A condition isn't wholly inside brackets";
    SYNTAX_ELSE_IF: "syntax.else_if", area 3, Error, Agent,
        "An `if` is continued with `elif`, `elsif` or `elseif` instead of `else if`";
    SYNTAX_EQUALITY_OPERATOR: "syntax.equality_operator", area 3, Error, Agent,
        "A comparison is written with another language's operator instead of `==` or `!=`";
    SYNTAX_EXPECTED_DECLARATION: "syntax.expected_declaration", area 1, Error, Agent,
        "A line at the top of a file doesn't start a declaration";
    SYNTAX_EXPECTED_EXPRESSION: "syntax.expected_expression", area 3, Error, Agent,
        "A value is missing where one is needed";
    SYNTAX_EXPECTED_HTTP_METHOD: "syntax.expected_http_method", area 7, Error, Agent,
        "A route is written with a word other than `GET`, `POST`, `PUT`, `PATCH`, `DELETE` or `WEBSOCKET`";
    SYNTAX_EXPECTED_NAME: "syntax.expected_name", area 1, Error, Agent,
        "A name is missing, or a reserved word stands where a name is needed";
    SYNTAX_EXPECTED_STATEMENT: "syntax.expected_statement", area 3, Error, Agent,
        "A body holds something that isn't a Jadpo statement";
    SYNTAX_EXPORT_KEYWORD: "syntax.export_keyword", area 1, Error, Agent,
        "A declaration is marked `export` or `pub`";
    SYNTAX_FAILS_AFTER_RESULT: "syntax.fails_after_result", area 4, Error, Agent,
        "A signature's `fails` list comes after its result type instead of before `->`";
    SYNTAX_FOR_LOOP: "syntax.for_loop", area 3, Error, Agent,
        "A loop is written in another language's form instead of `for item in items`";
    SYNTAX_FUNCTION_KEYWORD: "syntax.function_keyword", area 3, Error, Agent,
        "A function is declared with `fn`, `func`, `def` or `fun` instead of `function`";
    SYNTAX_IMPORT_STATEMENT: "syntax.import_statement", area 1, Error, Agent,
        "A file brings names in with another language's import instead of `use`";
    SYNTAX_INCREMENT_OPERATOR: "syntax.increment_operator", area 3, Error, Agent,
        "A variable is changed with `++`, `--`, `+=`, `-=` or `*=`";
    SYNTAX_INLINE_FUNCTION_ARROW: "syntax.inline_function_arrow", area 3, Error, Agent,
        "An inline function is written in another language's form instead of `item -> expression`";
    SYNTAX_INVALID_ESCAPE: "syntax.invalid_escape", area 1, Error, Agent,
        "A string holds a backslash followed by something that isn't an escape Jadpo knows";
    SYNTAX_LOCALES_DEFAULT_REQUIRED: "syntax.locales_default_required", area 10, Error, Agent,
        "A `locales { }` declaration has no `default:`";
    SYNTAX_LOCALES_DUPLICATE_OPTION: "syntax.locales_duplicate_option", area 10, Error, Agent,
        "An option of `locales { }` is given twice";
    SYNTAX_LOCALES_SUPPORTED_REQUIRED: "syntax.locales_supported_required", area 10, Error, Agent,
        "A `locales { }` declaration has no `supported:`";
    SYNTAX_LOCALES_UNKNOWN_OPTION: "syntax.locales_unknown_option", area 10, Error, Agent,
        "A `locales { }` declaration sets an option that doesn't exist";
    SYNTAX_LOGICAL_OPERATOR: "syntax.logical_operator", area 3, Error, Agent,
        "A logical operator is written in another language's form instead of `and`, `or` or `not`";
    SYNTAX_MAPPING_BLOCK_REQUIRED: "syntax.mapping_block_required", area 4, Error, Agent,
        "An `attempt`'s mappings are written after the call instead of in a block";
    SYNTAX_MATCH_ARROW: "syntax.match_arrow", area 3, Error, Agent,
        "A `match` arm is written with `=>` instead of `->`";
    SYNTAX_MATCH_PATTERN: "syntax.match_pattern", area 3, Error, Agent,
        "A `match` arm doesn't start with a pattern, or names a case's data other than with one name in brackets";
    SYNTAX_MEMBER_COMMA: "syntax.member_comma", area 3, Error, Agent,
        "Members inside braces are separated by commas";
    SYNTAX_NAMED_ARGUMENT_DUPLICATE: "syntax.named_argument_duplicate", area 3, Error, Agent,
        "A call gives the same named argument twice";
    SYNTAX_NAMED_ARGUMENT_EQUALS: "syntax.named_argument_equals", area 3, Error, Agent,
        "A named argument is written with `=` instead of `:`";
    SYNTAX_NEW_KEYWORD: "syntax.new_keyword", area 2, Error, Agent,
        "A value is created with `new`";
    SYNTAX_NULL_COALESCING: "syntax.null_coalescing", area 2, Error, Agent,
        "A default for a missing value is written with `??` or `?:` instead of a `match`";
    SYNTAX_NULLABLE_TYPE: "syntax.nullable_type", area 2, Error, Agent,
        "A type that may be missing is written in another language's form instead of `T?`";
    SYNTAX_OPTIONAL_CHAINING: "syntax.optional_chaining", area 2, Error, Agent,
        "A field of a value that may be `none` is read with `?.` instead of a `match`";
    SYNTAX_PERCENT_AMBIGUOUS: "syntax.percent_ambiguous", area 19, Error, Agent,
        "A number, `%` and a value touch with no spaces, so the `%` could mean a percentage or a remainder";
    SYNTAX_POSITIONAL_AFTER_NAMED: "syntax.positional_after_named", area 3, Error, Agent,
        "An argument without a name follows a named one";
    SYNTAX_RETURN_TYPE_ARROW: "syntax.return_type_arrow", area 3, Error, Agent,
        "A signature's result type is written after `:` instead of `->`";
    SYNTAX_SEMICOLON: "syntax.semicolon", area 3, Error, Agent,
        "A statement or member ends with `;`";
    SYNTAX_STRING_QUOTES: "syntax.string_quotes", area 2, Error, Agent,
        "A string is written in single quotes or backticks instead of double quotes";
    SYNTAX_SUGGESTIONS_DUPLICATE_OPTION: "syntax.suggestions_duplicate_option", area 14, Error, Agent,
        "A `suggestions { }` block gives the same setting twice";
    SYNTAX_SUGGESTIONS_UNKNOWN_OPTION: "syntax.suggestions_unknown_option", area 14, Error, Agent,
        "A `suggestions { }` block has a setting other than `project_token:` or `share:`";
    SYNTAX_SWITCH_STATEMENT: "syntax.switch_statement", area 3, Error, Agent,
        "A choice between cases is written with `switch`, `when`, `case` or `default` instead of `match`";
    SYNTAX_TERNARY_OPERATOR: "syntax.ternary_operator", area 3, Error, Agent,
        "A value is chosen with `? :` instead of a `match`";
    SYNTAX_TRY_CATCH: "syntax.try_catch", area 3, Error, Agent,
        "A failure is handled with `try`, `catch`, `finally` or `?` instead of `attempt` or a `match`";
    SYNTAX_TYPE_BLOCK_REQUIRED: "syntax.type_block_required", area 2, Error, Agent,
        "A type is declared without a block after its base";
    SYNTAX_TYPE_KEYWORD: "syntax.type_keyword", area 2, Error, Agent,
        "A type is declared with `struct`, `interface` or `enum` instead of `type`";
    SYNTAX_TYPE_PARENT_REQUIRED: "syntax.type_parent_required", area 2, Error, Agent,
        "A type is declared without a base before its block";
    SYNTAX_UNEXPECTED_CHARACTER: "syntax.unexpected_character", area 1, Error, Agent,
        "A file holds a character that isn't part of Jadpo";
    SYNTAX_UNEXPECTED_TOKEN: "syntax.unexpected_token", area 1, Error, Agent,
        "A bracket, a comma or another part of the syntax is missing, or something stands where it doesn't belong";
    SYNTAX_UNSUPPORTED_THROW: "syntax.unsupported_throw", area 3, Error, Agent,
        "A failure is raised with `throw` or `raise` instead of `reject`";
    SYNTAX_UNTERMINATED_STRING: "syntax.unterminated_string", area 1, Error, Agent,
        "A string has no closing `\"` on its line";
    SYNTAX_VARIABLE_KEYWORD: "syntax.variable_keyword", area 3, Error, Agent,
        "A variable is declared with `let`, `const` or `val`, words from other languages, where Jadpo writes `var`";
    SYNTAX_VARIABLE_TYPE_REQUIRED: "syntax.variable_type_required", area 2, Error, Agent,
        "A variable or a constant is declared without a type";
    TELEMETRY_METRIC_INVALID: "telemetry.metric_invalid", area 16, Error, Agent,
        "A `metric` isn't in a domain's `monitoring.jadpo`, isn't a `Counter`, `Measure` or `Gauge`, or doesn't list its labels by name";
    TELEMETRY_PERSONAL_DATA: "telemetry.personal_data", area 16, Error, Agent,
        "A personal field is given as a metric's label or a note's attribute, which would send it to the monitoring service";
    TELEMETRY_RECORD_INVALID: "telemetry.record_invalid", area 16, Error, Agent,
        "A `telemetry.` call names a metric its domain doesn't declare, records it the wrong way, or gives a value, label or attribute of a type it can't carry";
    TELEMETRY_SETTINGS_INVALID: "telemetry.settings_invalid", area 16, Error, Agent,
        "The application's `telemetry:` section holds something it doesn't take, or a value it can't use";
    TEMPLATE_NOT_ALLOWED: "template.not_allowed", area 16, Error, Agent,
        "A template of an email, a document or a component calls a function, does arithmetic or builds a value, when it may only read its fields, translate and format";
    TEMPLATE_VALUE_INVALID: "template.value_invalid", area 16, Error, Agent,
        "A template of an email, a document or a component writes out a value that isn't text, a number or an enum with wording, such as a date";
    TEST_ASSERTION_FAILED: "test.assertion_failed", area 13, Error, Agent,
        "A test's `assert` doesn't hold: its condition is false, or a call checked with `assert … fails` returned or failed differently";
    TEST_CONTRACT_REFUSED: "test.contract_refused", area 14, Error, Human,
        "A contract run sent nothing to the provider's sandbox, because a connection it goes through has nothing set, or nothing valid, for its credential or address, or its environment chooses `live`";
    TEST_CONTRACT_UNCOVERED: "test.contract_uncovered", area 11, Error, Agent,
        "No case of a contract run sent the provider's sandbox an operation the app calls that was written from the provider's documentation and that no recording confirms";
    TEST_DATABASE_UNAVAILABLE: "test.database_unavailable", area 14, Error, Human,
        "The tests that need a database couldn't run, because PostgreSQL for the tests couldn't be started or reached";
    TEST_FAILED: "test.failed", area 14, Error, Agent,
        "A test failed under `jadpo test`, or among a package's own tests under `jadpo package check`";
    TEST_FAKE_EXHAUSTED: "test.fake_exhausted", area 13, Error, Agent,
        "A test called a faked operation more times than its `fakes:` gives answers";
    TEST_FAKE_UNUSED: "test.fake_unused", area 13, Error, Agent,
        "A test passed otherwise, but its `fakes:` scripted more answers for a provider operation than the code called it for";
    TEST_FAULT: "test.fault", area 13, Error, Agent,
        "A test stopped because the code it ran hit a fault";
    TEST_NO_TESTS: "test.no_tests", area 14, Error, Agent,
        "A `jadpo test` command found no test to run: the project has none, or none matches the path, line, name, kind or `--failed` it gives";
    TEST_PAGE_REPLAY_FAILED: "test.page_replay_failed", area 14, Error, Agent,
        "A page goes wrong again as a browser reported it, or the report can't be followed on the page as it is now";
    TEST_RECORDING_UNDECODABLE: "test.recording_undecodable", area 11, Error, Agent,
        "A saved answer from an outside service doesn't fit the types your integration reads that answer as";
    TEST_ROUND_TRIP_FAILED: "test.round_trip_failed", area 11, Error, Agent,
        "A field's `encode:` doesn't give back what its `decode:` read from a recording";
    TEST_RUNTIME_START_FAILED: "test.runtime_start_failed", area 14, Error, Human,
        "The tests couldn't start, because the machine couldn't give `jadpo test` the thread with a large stack they run on, usually for lack of memory";
    TEST_SUBSCRIBER_FAILED: "test.subscriber_failed", area 13, Error, Agent,
        "A subscriber failed for good during a test, or its rerun no longer matched the record of its steps";
    TEST_UNEXPECTED_FAILURE: "test.unexpected_failure", area 13, Error, Agent,
        "A test ended in a failure it didn't check for";
    THEME_CSS_INVALID: "theme.css_invalid", area 22, Error, Agent,
        "An app's `app.css` can't be read as CSS, loads something from elsewhere, or uses a name or a class the app's pages don't have";
    THEME_SETTINGS_INVALID: "theme.settings_invalid", area 22, Error, Agent,
        "The application's `theme:` is empty, or gives a look, a colour, a size or a name it can't have, or something `theme:` doesn't have";
    THEME_VALUE_RAW: "theme.value_raw", area 22, Error, Agent,
        "An app's `app.css` writes a colour or a fixed size itself, where the app's design has names for them";
    THREAD_BORDER_ROUTER_UNAVAILABLE: "thread.border_router_unavailable", area 14, Error, Human,
        "No border router on the network takes a one-time code now, the one named doesn't, or several do and none was named";
    THREAD_CODE_REFUSED: "thread.code_refused", area 14, Error, Human,
        "A border router refused the one-time code, or what was typed can't be one";
    THREAD_FETCH_FAILED: "thread.fetch_failed", area 14, Error, Human,
        "A border router didn't give its dataset: it didn't answer, ended the session, or gave something that isn't one";
    THRESHOLD_DECLARATION_INVALID: "threshold.declaration_invalid", area 16, Error, Agent,
        "A threshold in `thresholds { }` doesn't watch one thing, gives a limit that doesn't apply to it, or gives a value a limit can't take";
    THRESHOLD_SUBJECT_UNKNOWN: "threshold.subject_unknown", area 16, Error, Agent,
        "A threshold watches a route, action, query, schedule or subscriber its domain doesn't have";
    TOOLCHAIN_ARTIFACT_WRITE_FAILED: "toolchain.artifact_write_failed", area 14, Error, Human,
        "A file Jadpo writes for you, such as a record, couldn't be written, usually because it or its folder is read-only";
    TOOLCHAIN_BUILD_FAILED: "toolchain.build_failed", area 14, Error, Human,
        "The Rust `jadpo build` wrote for a deployable didn't compile, because the machine lacks something the build runs, such as a C compiler, or because of a mistake in Jadpo";
    TOOLCHAIN_CI_FILE_EXISTS: "toolchain.ci_file_exists", area 14, Error, Human,
        "You ran `jadpo ci init` in a project that already has the CI file it writes";
    TOOLCHAIN_EMPTY_PROJECT: "toolchain.empty_project", area 1, Error, Agent,
        "The project declares nothing";
    TOOLCHAIN_FETCH_FAILED: "toolchain.fetch_failed", area 14, Error, Human,
        "The Rust toolchain or the crates `jadpo build` compiles with couldn't be fetched, usually because the server they come from, or the mirror in its place, can't be reached";
    TOOLCHAIN_NOT_BUILT_YET: "toolchain.not_built_yet", area 3, Error, Agent,
        "Code uses something the language declares and this compiler can't run yet";
    TOOLCHAIN_PROJECT_NOT_FOUND: "toolchain.project_not_found", area 14, Error, Agent,
        "You ran a command that works on a project in a folder with no `app.jadpo`, in it or in any folder above it";
    TOOLCHAIN_SCAFFOLD_DESTINATION_EXISTS: "toolchain.scaffold_destination_exists", area 14, Error, Human,
        "You ran `jadpo new` or `jadpo package new` with the name of a file that already exists";
    TOOLCHAIN_SCAFFOLD_DESTINATION_NOT_EMPTY: "toolchain.scaffold_destination_not_empty", area 14, Error, Human,
        "You ran `jadpo new` or `jadpo package new` on a folder that already has files in it, hidden files included";
    TOOLCHAIN_SCAFFOLD_NAME_INVALID: "toolchain.scaffold_name_invalid", area 14, Error, Agent,
        "You ran `jadpo new` with a path that doesn't end in a folder's name, such as `..` or `/`";
    TOOLCHAIN_SCAFFOLD_READ_FAILED: "toolchain.scaffold_read_failed", area 14, Error, Human,
        "You ran `jadpo new` or `jadpo package new` on a path Jadpo can't look into, such as a folder you can't read or a path through a file";
    TOOLCHAIN_SCAFFOLD_WRITE_FAILED: "toolchain.scaffold_write_failed", area 14, Error, Human,
        "You ran `jadpo new` or `jadpo package new`, and writing its files failed, usually because the folder they go in can't be written";
    TOOLCHAIN_SOURCE_READ_FAILED: "toolchain.source_read_failed", area 14, Error, Human,
        "A `.jadpo` file in the project couldn't be read, because it isn't UTF-8 text or you aren't allowed to read it";
    TOOLCHAIN_VERSION_INVALID: "toolchain.version_invalid", area 1, Error, Agent,
        "An application's `jadpo:` isn't a major and minor version as text";
    TOOLCHAIN_VERSION_NEWER: "toolchain.version_newer", area 1, Error, Human,
        "The project is written for a later Jadpo release line than the `jadpo` checking it, and that `jadpo` can't run the later release instead";
    TOOLCHAIN_VERSION_OLDER: "toolchain.version_older", area 1, Error, Human,
        "The project is written for an earlier Jadpo release line than the `jadpo` checking it, and that `jadpo` can't run the earlier release instead";
    TOOLS_ACTION_CONFIRMED: "tools.action_confirmed", area 7, Error, Agent,
        "A `tools` declaration lists an action a route confirms with a passkey or holds to a bot check, which an agent's call couldn't pass";
    TOOLS_ACTION_INVALID: "tools.action_invalid", area 7, Error, Agent,
        "A `tools` declaration lists something that isn't an action or a query, lists one twice, or lists one another `tools` declaration of its API serves";
    TOOLS_API_INVALID: "tools.api_invalid", area 7, Error, Agent,
        "A `tools` declaration names an API that isn't declared, or names none while the app declares several";
    TOOLS_ITEM_INVALID: "tools.item_invalid", area 7, Error, Agent,
        "A `tools` declaration holds an item it doesn't take or gives one twice, or its `actions:` isn't a list of names";
    TOOLS_PROVIDER_REQUIRED: "tools.provider_required", area 7, Error, Agent,
        "An app serves tools but doesn't act as an OAuth provider, which is how an agent signs in";
    TOOLS_SIGNATURE_INVALID: "tools.signature_invalid", area 7, Error, Agent,
        "A tool's action takes a parameter an agent can't send, or returns something an agent can't be sent";
    TRANSLATION_EXCHANGE_FILE_INVALID: "translation.exchange_file_invalid", area 14, Error, Human,
        "A file given to `jadpo translations import` isn't XLIFF 2.x or JSON in the shape `export` writes, or can't be read as one";
    TRANSLATION_EXCHANGE_UNIT_UNKNOWN: "translation.exchange_unit_unknown", area 14, Error, Agent,
        "A file given to `jadpo translations import` holds a unit of wording the project doesn't have";
    TRANSLATION_FEATURE_OFF: "translation.feature_off", area 10, Error, Agent,
        "A language file words a Jadpo message of a feature the application has off";
    TRANSLATION_FIELD_TYPE: "translation.field_type", area 10, Error, Agent,
        "A message or failure has a field of a type its wording can't write";
    TRANSLATION_FIELD_UNUSED: "translation.field_unused", area 10, Declinable, Agent,
        "No wording in a language uses one of a message's fields";
    TRANSLATION_FILE_MISSING: "translation.file_missing", area 10, Error, Agent,
        "The app supports a locale, but a folder of messages has no language file for it";
    TRANSLATION_FILE_NAME_INVALID: "translation.file_name_invalid", area 10, Error, Agent,
        "A language file is not named for a locale";
    TRANSLATION_GROUP_UNKNOWN: "translation.group_unknown", area 10, Error, Agent,
        "A group in the root language file is not one Jadpo reads";
    TRANSLATION_JADPO_MISSING: "translation.jadpo_missing", area 10, Error, Agent,
        "The app supports a locale that Jadpo doesn't ship its own messages in, and the app hasn't worded them itself";
    TRANSLATION_LOCALE_UNSUPPORTED: "translation.locale_unsupported", area 10, Error, Agent,
        "A language file is for a locale the application does not support";
    TRANSLATION_LOCALES_REQUIRED: "translation.locales_required", area 10, Error, Agent,
        "A project has translations or an email, but `app.jadpo` declares no locales";
    TRANSLATION_MEMBER_DUPLICATE: "translation.member_duplicate", area 10, Error, Agent,
        "A member is written twice in a language file";
    TRANSLATION_MEMBER_UNKNOWN: "translation.member_unknown", area 10, Error, Agent,
        "A language file words something that is no message, enum, email or stage of a journey";
    TRANSLATION_MESSAGE_UNKNOWN: "translation.message_unknown", area 10, Error, Agent,
        "A translation call names no message or enum";
    TRANSLATION_OPTION_UNKNOWN: "translation.option_unknown", area 10, Error, Agent,
        "An application's `translations:` setting has an option it doesn't take";
    TRANSLATION_PLACEHOLDER_STYLE: "translation.placeholder_style", area 10, Error, Agent,
        "A wording writes an amount of money or a percentage without its style, or a style on another kind of field";
    TRANSLATION_PLACEHOLDER_UNKNOWN: "translation.placeholder_unknown", area 10, Error, Agent,
        "A wording writes a placeholder, such as `{nom}`, that isn't one of its message's fields";
    TRANSLATION_REVIEW_INVALID: "translation.review_invalid", area 10, Error, Agent,
        "An application's `review:` setting for translations holds something other than a `TranslationReview`";
    TRANSLATION_SOURCES_INVALID: "translation.sources_invalid", area 10, Error, Agent,
        "A translations folder's sources record cannot be read";
    TRANSLATION_STALE: "translation.stale", area 10, Error, Agent,
        "A translation was made from default wording that has changed";
    TRANSLATION_TOO_MANY_SELECTORS: "translation.too_many_selectors", area 10, Error, Agent,
        "A message has more than one enum or plural field";
    TRANSLATION_VARIANT_MISSING: "translation.variant_missing", area 10, Error, Agent,
        "A wording that changes with a count or with an enum's value leaves out one of the plural forms or values";
    TRANSLATION_VARIANT_UNKNOWN: "translation.variant_unknown", area 10, Error, Agent,
        "A wording is for a value or plural form that does not exist";
    TRANSLATION_WORDING_INVALID: "translation.wording_invalid", area 10, Error, Agent,
        "A wording is not a plain string with {field} placeholders";
    TRANSLATION_WORDING_MISSING: "translation.wording_missing", area 10, Error, Agent,
        "A language file of a supported locale leaves out one of the messages, or failures, that its folder has to word";
    TRANSLATION_WORDING_SHAPE: "translation.wording_shape", area 10, Error, Agent,
        "A member is written in the wrong shape for what it words";
    TYPE_ABSENT_FIELD: "type.absent_field", area 2, Error, Agent,
        "An `omit:` or `optional:` line names a field that the lines above it don't bring into the type";
    TYPE_ANY_OBJECT_OUTSIDE_INPUT: "type.any_object_outside_input", area 2, Error, Agent,
        "A type is written `AnyObject` anywhere but in a provider package's object type's field, or an operation's answer, an event or a reply holds one";
    TYPE_ARGUMENT_COUNT: "type.argument_count", area 3, Error, Agent,
        "A call passes more or fewer values than the function or action it calls has parameters";
    TYPE_ARGUMENT_EMPTY: "type.argument_empty", area 19, Error, Agent,
        "A call passes text that may be empty where the operation never takes empty text, such as `text.split`'s `separator`";
    TYPE_ARGUMENT_NEGATIVE: "type.argument_negative", area 19, Error, Agent,
        "A list or text operation is given a count or a position that might be negative";
    TYPE_ARITHMETIC_OPERAND: "type.arithmetic_operand", area 3, Error, Agent,
        "A sum, difference or division mixes two different named types, or uses a value that isn't a number";
    TYPE_ASSIGN_IMMUTABLE: "type.assign_immutable", area 3, Error, Agent,
        "A variable declared without `mut`, or a parameter, is given a new value";
    TYPE_ASSIGN_UNKNOWN: "type.assign_unknown", area 3, Error, Agent,
        "An assignment gives a new value to a name that isn't declared in the block it is in or one around it";
    TYPE_AUTH_CREDENTIAL_STORED: "type.auth_credential_stored", area 8, Error, Agent,
        "An entity has a field that holds an API token or a service key";
    TYPE_AUTH_PRINCIPAL_CONSTRUCTION: "type.auth_principal_construction", area 8, Error, Agent,
        "Application code makes a caller from a record with `Principal.user(...)` or `Principal.service(...)`, which only tests, fixtures and seeds may do";
    TYPE_AUTH_PRINCIPAL_FAILURE_CONTEXT: "type.auth_principal_failure_context", area 8, Error, Agent,
        "A failure has a field that holds a caller, a `Principal.user` or a `Principal.service`";
    TYPE_AUTH_PRINCIPAL_INPUT: "type.auth_principal_input", area 8, Error, Agent,
        "An `Input` has a field that holds a caller, a `Principal.user` or a `Principal.service`, as if a request could send who is calling";
    TYPE_AUTH_PRINCIPAL_OUTPUT: "type.auth_principal_output", area 8, Error, Agent,
        "An `Output` has a field that holds a caller, a `Principal.user` or a `Principal.service`";
    TYPE_AUTH_PRINCIPAL_VARIANT_UNKNOWN: "type.auth_principal_variant_unknown", area 8, Error, Agent,
        "A route reads `current_principal.user` or `current_principal.service` for a kind of caller that `principal { }` doesn't declare";
    TYPE_AUTH_PUBLIC_PRINCIPAL: "type.auth_public_principal", area 8, Error, Human,
        "A route that anyone may call, with `authentication: RouteAuthentication.none`, passes on the signed-in caller, though it never looks for one";
    TYPE_AUTH_SESSIONS_CONTEXT: "type.auth_sessions_context", area 8, Error, Agent,
        "Code calls a session, API token or service key operation, such as `sessions.end`, somewhere other than an action, or without the way of signing in it needs";
    TYPE_BASE_OUTSIDE_DECLARATION: "type.base_outside_declaration", area 2, Error, Agent,
        "A field, parameter or result is given `Object`, `Enum`, `Input` or `Output` as its type, which is only ever the base of a type declaration";
    TYPE_BATCH_CAPTURE_NOT_STORABLE: "type.batch_capture_not_storable", area 12, Error, Agent,
        "What a batch's `each:` or `finished:` captures, or its `key:`, is a value an entity field couldn't hold, such as a request's `Input`";
    TYPE_BATCH_CONTEXT: "type.batch_context", area 12, Error, Agent,
        "Code outside an action starts a batch, reads how far a run has got or cancels one";
    TYPE_BATCH_EACH_INVALID: "type.batch_each_invalid", area 12, Error, Agent,
        "A batch's `each:` or `finished:` is something other than one call of an action in its domain, or a file write's `each:` something other than one inline function giving the row";
    TYPE_BATCH_FROM_INVALID: "type.batch_from_invalid", area 12, Error, Agent,
        "A batch's `from:` is something other than a call of a named query that gives a `Page`, such as a query that gives a `List`";
    TYPE_BATCH_INPUT: "type.batch_input", area 12, Error, Agent,
        "An `Input` or a route's placeholder holds a batch type such as `BatchRun`, a `File` or a `FileContents`, or what a provider or a queue sends holds a `File` or a `FileContents`, each of which only the runtime builds";
    TYPE_BATCH_ORDER_UPDATABLE: "type.batch_order_updatable", area 12, Declinable, Agent,
        "A batch's `from:` is a query ordered by a field an update can change";
    TYPE_BATCH_ROW_INVALID: "type.batch_row_invalid", area 12, Error, Agent,
        "A file helper's rows can't be read as the `Input` its `as:` names or written as the `Output` its `each:` gives, or `json.read`'s `items_at:` isn't member names written out between dots, or a reader's `max_unpacked_size:` isn't a size";
    TYPE_CLOCK_CONTEXT: "type.clock_context", area 10, Error, Agent,
        "A function, a library function, an inline function or a backfill reads `clock.now`, or calls an operation that reads the clock such as `crypto.verify_jwt`, which only an action may do";
    TYPE_CONSTRAINT_BASE: "type.constraint_base", area 2, Error, Agent,
        "A type gives a constraint that doesn't apply to what it is built on, such as `min` on a `Text` type";
    TYPE_CONSTRAINT_CONTRADICTION: "type.constraint_contradiction", area 2, Error, Agent,
        "A type's constraints leave no value that follows them all, such as a `max_length` below its `min_length`";
    TYPE_CONSTRAINT_LOOSENED: "type.constraint_loosened", area 2, Error, Agent,
        "A type that builds on another sets a looser bound than the one it inherits, such as a higher `max_length`";
    TYPE_CONSTRAINT_REPEATED: "type.constraint_repeated", area 2, Error, Agent,
        "A type gives the same constraint more than once";
    TYPE_CONSTRUCTOR_ARGUMENT_COUNT: "type.constructor_argument_count", area 2, Error, Agent,
        "A type's constructor, such as `Quantity(...)`, is given more or fewer than one value";
    TYPE_CONSTRUCTOR_INPUT: "type.constructor_input", area 2, Error, Agent,
        "A type's constructor is given a value it can't convert, because the value is built on a different kind of value or may be `none`";
    TYPE_COPY_CLASH: "type.copy_clash", area 2, Error, Agent,
        "A type copies a field with `include` or `pick` that another `include` or `pick` above it has already brought in";
    TYPE_COPY_CYCLE: "type.copy_cycle", area 2, Error, Agent,
        "A type's `include` leads back to the type itself, directly or through another type";
    TYPE_COPY_INTO_INPUT: "type.copy_into_input", area 2, Error, Human,
        "An `Input` type copies every field of another type with `include`, so a request could set any of them";
    TYPE_DECIMAL_SCALE_REQUIRED: "type.decimal_scale_required", area 2, Error, Agent,
        "A type built on `Decimal` doesn't say its `scale`, the number of decimal places it keeps";
    TYPE_DIVISOR_ZERO: "type.divisor_zero", area 3, Error, Agent,
        "A division's divisor has a type that allows zero, so the division could fail when the program runs";
    TYPE_DUPLICATE_FIELD: "type.duplicate_field", area 2, Error, Agent,
        "A value is built with the same field given twice, or a type declares a field twice";
    TYPE_DUPLICATE_VARIANT: "type.duplicate_variant", area 2, Error, Agent,
        "An enum declares the same variant twice";
    TYPE_DUPLICATE_VARIANT_FIELD: "type.duplicate_variant_field", area 2, Error, Agent,
        "An enum variant's value is built with the same field given twice, or a variant declares a field twice";
    TYPE_ENUM_EMPTY: "type.enum_empty", area 2, Error, Agent,
        "An enum declares no variants";
    TYPE_ENUM_LABEL: "type.enum_label", area 2, Error, Agent,
        "An enum variant is given a label or a value, as in `open: \"Open\"`";
    TYPE_FIELD_ON_NON_RECORD: "type.field_on_non_record", area 2, Error, Agent,
        "Code reads a field, as in `name.value`, from a value whose type has no fields, such as one built on `Text`";
    TYPE_FIELD_UNPROVED: "type.field_unproved", area 2, Error, Agent,
        "An object is built with a field value that might break a rule the field adds, such as a value that can be longer than the field's `max_length`";
    TYPE_FIELD_UPDATE_FORBIDDEN: "type.field_update_forbidden", area 9, Error, Agent,
        "An update changes a field that stays fixed once its record exists, such as a user field a grant names or a field marked `immutable: true`";
    TYPE_FILE_READ_TOO_LARGE: "type.file_read_too_large", area 16, Error, Agent,
        "Code reads a whole file into memory from a file field that can hold more than the 10 MB a whole read allows";
    TYPE_FOREIGN_TYPE: "type.foreign_type", area 2, Error, Agent,
        "A type is named as another language names it, such as `string` or `int`, and the project declares no type of that name";
    TYPE_FOREIGN_VALUE: "type.foreign_value", area 2, Error, Agent,
        "A value is written as another language writes it, such as `null` for `none` or Python's `True` for `true`";
    TYPE_HOLE: "type.hole", area 2, Error, Agent,
        "A `_` stands where a value goes, for one the code doesn't give yet";
    TYPE_INCOMPARABLE: "type.incomparable", area 3, Error, Agent,
        "An `==` or `!=` compares two values of different types, neither of which stands in for the other, or compares a value that is never `none` with `none`";
    TYPE_INLINE_FUNCTION_PARAMETERS: "type.inline_function_parameters", area 3, Error, Agent,
        "An inline function has more or fewer parameters than the operation it is passed to gives it, such as one parameter for `map.filter`, which gives two";
    TYPE_INLINE_FUNCTION_PLACEMENT: "type.inline_function_placement", area 3, Error, Agent,
        "An inline function is written somewhere other than as an argument to a standard-library operation that takes one, such as an argument to your own function";
    TYPE_INVALID_LITERAL: "type.invalid_literal", area 2, Error, Agent,
        "A literal value breaks a rule of the type it goes into, such as a number below the type's `min`";
    TYPE_INVALID_PATTERN: "type.invalid_pattern", area 2, Error, Agent,
        "A type's `pattern:` is a regular expression Jadpo can't use, because it has a backreference or lookaround or isn't a valid regular expression";
    TYPE_KEY_AS_VALUE: "type.key_as_value", area 19, Error, Agent,
        "A key held as data is read as a value, when it goes only into a key-type field or a `crypto` call's `key:`";
    TYPE_LOCALE_DEFAULT_UNSUPPORTED: "type.locale_default_unsupported", area 10, Error, Agent,
        "The `default:` of `locales { }` is a locale its `supported:` list doesn't have";
    TYPE_LOCALE_DUPLICATE: "type.locale_duplicate", area 10, Error, Agent,
        "A locale is listed twice in `locales { }`, in `supported:` or in `in_progress:`";
    TYPE_LOCALE_IN_PROGRESS_DEFAULT: "type.locale_in_progress_default", area 10, Error, Agent,
        "The `default:` locale of `locales { }` is also listed in `in_progress:`, as a locale whose wording isn't finished";
    TYPE_LOCALE_IN_PROGRESS_UNSUPPORTED: "type.locale_in_progress_unsupported", area 10, Error, Agent,
        "A locale listed in `in_progress:` isn't in the `supported:` list of `locales { }`";
    TYPE_LOCALE_INVALID: "type.locale_invalid", area 10, Error, Agent,
        "A locale in `locales { }` is written as something other than one of `Locale`'s names, such as a tag in quotes or a misspelt `Locale.en_bg`";
    TYPE_LOCALE_UNSUPPORTED: "type.locale_unsupported", area 10, Error, Agent,
        "Your code writes out a locale, such as `Locale.fr_fr`, that isn't in the app's list of supported locales";
    TYPE_LOGICAL_OPERAND: "type.logical_operand", area 3, Error, Agent,
        "An `and` or an `or` is given a value that isn't a `Bool`, or a `Bool` that may be `none`";
    TYPE_LOOKUP_CONTEXT: "type.lookup_context", area 15, Error, Agent,
        "Code outside an action looks a person up by email with `<Entity>.lookup`";
    TYPE_MAP_KEY_BOUNDARY: "type.map_key_boundary", area 2, Error, Agent,
        "An `Input` or an `Output` holds a map keyed by a type built on something other than `Text` or `Uuid`, though JSON writes a map's keys as text";
    TYPE_MAP_LITERAL_KEY: "type.map_literal_key", area 2, Error, Agent,
        "A map literal's key is a variable, a parameter, a constant or a call, when each key is written out as a literal or an enum variant";
    TYPE_MATCH_ARM_VALUE: "type.match_arm_value", area 3, Error, Agent,
        "An arm of a `match` that gives a value is a block that can reach its end without one";
    TYPE_MATCH_DUPLICATE_PATTERN: "type.match_duplicate_pattern", area 3, Error, Agent,
        "A `match` arm matches a case that an arm above it already matches";
    TYPE_MATCH_NON_EXHAUSTIVE: "type.match_non_exhaustive", area 3, Error, Agent,
        "A `match` on an enum, a `Bool` or a value that may be `none` leaves out one of its cases";
    TYPE_MATCH_PATTERN_TYPE: "type.match_pattern_type", area 3, Error, Agent,
        "A `match` arm's pattern is for a different kind of value from the one matched, such as `true` in a `match` on an enum";
    TYPE_MATCH_SOME_NON_OPTIONAL: "type.match_some_non_optional", area 3, Error, Agent,
        "A `match` uses `some(...)` or `none` on a value whose type says it is never `none`";
    TYPE_MATCH_UNKNOWN_BINDING: "type.match_unknown_binding", area 3, Error, Agent,
        "A `match` arm puts a name in brackets after a variant that carries no data for it to name";
    TYPE_MATCH_UNKNOWN_VARIANT: "type.match_unknown_variant", area 3, Error, Agent,
        "A `match` arm names a variant that the enum doesn't declare";
    TYPE_MATCH_UNREACHABLE_PATTERN: "type.match_unreachable_pattern", area 3, Error, Agent,
        "A `match` arm comes after the `_` arm, which has already matched every value it could";
    TYPE_MATCH_WILDCARD_CLOSED: "type.match_wildcard_closed", area 3, Error, Agent,
        "A `match` on an enum, a `Bool` or a value that may be `none` has a `_` arm instead of an arm for each case";
    TYPE_MATCH_WILDCARD_REQUIRED: "type.match_wildcard_required", area 3, Error, Agent,
        "A `match` on text or a number lists some values but has no `_` arm for all the others";
    TYPE_MATTER_ENDPOINT_MADE: "type.matter_endpoint_made", area 11, Error, Agent,
        "Code builds a `Matter.Endpoint` from its parts, or reads one from a request, a document, a model's answer or a message, where only Jadpo makes one";
    TYPE_MISMATCH: "type.mismatch", area 2, Error, Agent,
        "A value of one type is used where a different type is required";
    TYPE_MISSING_FIELD: "type.missing_field", area 2, Error, Agent,
        "An object value is built without one of the fields its type declares";
    TYPE_MISSING_VARIANT_FIELD: "type.missing_variant_field", area 2, Error, Agent,
        "An enum variant's value is built without one of the fields the variant declares";
    TYPE_MONEY_SPLIT: "type.money_split", area 19, Error, Agent,
        "Code divides money by a whole number with `/`, which would share it out and lose minor units to rounding";
    TYPE_NAMED_ARGUMENT_UNKNOWN: "type.named_argument_unknown", area 3, Error, Agent,
        "A call names an argument that the operation it calls doesn't have, such as a misspelt `itmes:`";
    TYPE_NAMED_ARGUMENT_UNSUPPORTED: "type.named_argument_unsupported", area 3, Error, Agent,
        "A call to your own function or action names its arguments, which only the standard library's operations take";
    TYPE_NOT_A_TYPE: "type.not_a_type", area 2, Error, Agent,
        "A field's type is written as a value, a call or a block of fields, such as an enum's variant where the enum goes";
    TYPE_NOT_A_VALUE: "type.not_a_value", area 3, Error, Agent,
        "A type, function or other declaration is named where a value is read, as in `var placed: Placed = Placed`";
    TYPE_NOT_RECORD: "type.not_record", area 2, Error, Agent,
        "Braces build a value of a type that has no fields, such as one built on `Text`, or of one only the runtime builds, or `include` or `pick` copies from a type with no fields";
    TYPE_NULLABLE_SELECTION: "type.nullable_selection", area 2, Error, Agent,
        "Code reads a field from a value that may be `none`, before a `match` has found it";
    TYPE_OPTIONAL_OUTSIDE_INPUT: "type.optional_outside_input", area 2, Error, Agent,
        "A field has `optional:` or `default:` in a type that isn't an `Input`";
    TYPE_ORDERING_OPERAND: "type.ordering_operand", area 3, Error, Agent,
        "A comparison such as `<` or `>` is used on a value that has no order, such as text or a value that may be `none`";
    TYPE_PASSWORD_HASH_EXPOSED: "type.password_hash_exposed", area 19, Error, Agent,
        "An `Output`, a request's `Input` or a failure's fields hold a `PasswordHash`, which never leaves the server";
    TYPE_PASSWORD_SENT_TO_PROVIDER: "type.password_sent_to_provider", area 19, Security, Human,
        "A `Password` goes out on a provider's operation";
    TYPE_PRESENTATION_TEXT_PERSISTENCE: "type.presentation_text_persistence", area 10, Error, Agent,
        "An entity's field holds `PresentationText`, text already formatted for one reader";
    TYPE_PRIMITIVE_SIGNATURE: "type.primitive_signature", area 2, Error, Agent,
        "A function, an action, a query or a constant uses a built-in type such as `Text` directly, where it needs a named type";
    TYPE_PRINCIPAL_ACTIVE_INVALID: "type.principal_active_invalid", area 8, Error, Agent,
        "The `active:` of `principal { }` is something other than a condition on the entity's own fields, such as a field on its own";
    TYPE_PRINCIPAL_SUBJECT_INVALID: "type.principal_subject_invalid", area 8, Error, Agent,
        "The `subject:` of `principal { }` isn't written as a field of a stored entity, `<Entity>.<field>`, or with `external_token` names one whose type a token's text can't be read as";
    TYPE_PRINCIPAL_SUBJECT_NOT_UNIQUE: "type.principal_subject_not_unique", area 8, Error, Agent,
        "The `subject:` of `principal { }` names a field without `unique: true`, so it could find more than one record";
    TYPE_RANDOM_CONTEXT: "type.random_context", area 19, Error, Agent,
        "A function, an inline function or a constant calls `random`, or an operation that needs random bytes such as `crypto.encrypt`, which only an action, a test or a fixture may do";
    TYPE_RECORD_TYPE_ARGUMENTS: "type.record_type_arguments", area 2, Error, Agent,
        "A record names its type with type arguments, which come from its place or its values";
    TYPE_REDEEM_CONTEXT: "type.redeem_context", area 9, Error, Agent,
        "Code outside an action redeems an invitation with `<Entity>.redeem`";
    TYPE_REDUNDANT_NULLABILITY: "type.redundant_nullability", area 2, Error, Agent,
        "A `?` is added to a type that already allows `none`";
    TYPE_RESERVED_FIELD_NAME: "type.reserved_field_name", area 2, Error, Agent,
        "A field has a name kept for something else, such as `optional`, which builds a type's fields";
    TYPE_RESERVED_VARIANT_NAME: "type.reserved_variant_name", area 19, Error, Agent,
        "An enum declares a variant called `all`, `true`, `false` or `none`, which already mean something else";
    TYPE_RULE_NAME_TAKEN: "type.rule_name_taken", area 2, Error, Agent,
        "A `rule` has the name of a field or another rule of its type, or is called `invalid`";
    TYPE_RULE_NOT_CONDITION: "type.rule_not_condition", area 2, Error, Agent,
        "A `rule`'s condition is something other than a `Bool`, such as a number";
    TYPE_RULE_OUTSIDE_FIELDS: "type.rule_outside_fields", area 2, Error, Agent,
        "A `rule` reads something other than its type's own fields, such as a function of your app, a constant, a setting or the clock";
    TYPE_RULE_OUTSIDE_OBJECT: "type.rule_outside_object", area 2, Error, Agent,
        "A `rule` is written in a type other than an `Object`, an `Input` or an `Output`, or outside an entity, such as in a type built on `Int`";
    TYPE_SECRET_EXPOSED: "type.secret_exposed", area 19, Error, Agent,
        "A secret value, such as a password or an API key, is sent, stored, logged or read as text";
    TYPE_SETTING_VALUE: "type.setting_value", area 2, Error, Agent,
        "A setting is given the wrong kind of value, such as a bare `email` where `TextFormat.email` belongs";
    TYPE_SETUP_CODE_SENT_TO_PROVIDER: "type.setup_code_sent_to_provider", area 19, Error, Agent,
        "A `Matter.SetupCode` goes out on a provider's operation";
    TYPE_SIBLING_MISMATCH: "type.sibling_mismatch", area 2, Error, Agent,
        "A value of one declaration's field type is used where another declaration's field type is required, such as one entity's `id` for another's";
    TYPE_STANDARD_CLASH: "type.standard_clash", area 19, Error, Agent,
        "A declaration has the name of a standard type, usually one a Jadpo release added after you named your own";
    TYPE_STANDARD_EXISTS: "type.standard_exists", area 19, Declinable, Agent,
        "You declared a type with the same fields as a standard type, such as a start and an end, under a name of your own";
    TYPE_SUGGESTIONS_VALUE_INVALID: "type.suggestions_value_invalid", area 14, Error, Agent,
        "A setting of `suggestions { }` has a value it can't take, such as a `project_token:` that isn't 32 hex digits";
    TYPE_TEMPORAL_CLOCK_INVALID: "type.temporal_clock_invalid", area 10, Error, Agent,
        "A clock time written as text isn't in the form `HH:MM` or `HH:MM:SS`, such as one with a single-digit hour";
    TYPE_TEMPORAL_FORMAT_COMPONENT_DUPLICATE: "type.temporal_format_component_duplicate", area 10, Error, Agent,
        "A `TimeFormat` gives the same part twice, such as two `day:` lines";
    TYPE_TEMPORAL_FORMAT_COMPONENT_INVALID: "type.temporal_format_component_invalid", area 10, Error, Agent,
        "A part of a `TimeFormat` has a style it doesn't take, such as `day: ComponentStyle.long`";
    TYPE_TEMPORAL_FORMAT_COMPONENTS_EMPTY: "type.temporal_format_components_empty", area 10, Error, Agent,
        "A declared `TimeFormat` lists no parts to show";
    TYPE_TEMPORAL_FORMAT_INVALID: "type.temporal_format_invalid", area 10, Error, Agent,
        "A `format:` is missing or isn't a built-in `TimeFormat` or the name of a declared one, or a format is used as a type or a value";
    TYPE_TEMPORAL_FORMAT_PART_MISSING: "type.temporal_format_part_missing", area 19, Error, Agent,
        "Your code formats a `LocalTime` or a `LocalDateTime` with a format that shows a part it doesn't have, such as a date or a zone";
    TYPE_TEMPORAL_FORMAT_REQUIRES_TIME: "type.temporal_format_requires_time", area 10, Error, Agent,
        "Your code formats a date with a format that also shows a clock time, and a date has no time to show";
    TYPE_TEMPORAL_LOCALES_REQUIRED: "type.temporal_locales_required", area 10, Error, Agent,
        "Your code formats text for people, chooses a locale from a request or sorts by a locale, and the app declares no `locales { }`";
    TYPE_TEMPORAL_OPTION_UNUSED: "type.temporal_option_unused", area 10, Error, Agent,
        "An operation is given an option that means nothing for its value, such as `dst:` on a date";
    TYPE_TEMPORAL_ZONE_REQUIRED: "type.temporal_zone_required", area 10, Error, Agent,
        "Your code formats an `Instant` for people to read without saying which time zone to show it in";
    TYPE_TEST_CLOCK_CONTEXT: "type.test_clock_context", area 13, Error, Agent,
        "Code outside a test calls `clock.advance`, which only a test may do";
    TYPE_TOKEN_SCOPES_INVALID: "type.token_scopes_invalid", area 8, Error, Agent,
        "Code gives `sessions.issue_token` `scopes:` that aren't a list of scopes `api_token: { scopes: }` declares";
    TYPE_TYPE_ARGUMENT_COUNT: "type.type_argument_count", area 2, Error, Agent,
        "A type is given more or fewer type arguments than it takes, such as two for a `List`";
    TYPE_UNARY_OPERAND: "type.unary_operand", area 3, Error, Agent,
        "A `not` or a minus sign is given a value it can't work on, such as `not` on text";
    TYPE_UNIT_AS_NUMBER: "type.unit_as_number", area 2, Declinable, Agent,
        "You declared a type named for a unit, such as `Grams`, `Pence` or `Percent`, on a plain number";
    TYPE_UNIT_REQUIRED: "type.unit_required", area 19, Error, Agent,
        "A plain number is given where a physical quantity, such as a length or a mass, needs its unit";
    TYPE_UNIT_UNKNOWN: "type.unit_unknown", area 19, Error, Agent,
        "A number is written with a suffix that is no unit, often a unit in the wrong case";
    TYPE_UNKNOWN_ENUM_VARIANT: "type.unknown_enum_variant", area 2, Error, Agent,
        "The code names a variant that the enum doesn't have, often a misspelling of one it does";
    TYPE_UNKNOWN_FIELD: "type.unknown_field", area 2, Error, Agent,
        "Code names a field its type doesn't declare, often a misspelling of one it does";
    TYPE_UNKNOWN_SETTING: "type.unknown_setting", area 2, Error, Agent,
        "A block holds a setting it doesn't have, often a misspelling of one it does, such as `maxlength` for `max_length`";
    TYPE_UNKNOWN_VALUE: "type.unknown_value", area 3, Error, Agent,
        "Code reads a name that isn't defined where it is used, often a misspelling of one that is";
    TYPE_UNKNOWN_VARIANT_FIELD: "type.unknown_variant_field", area 2, Error, Agent,
        "An enum variant's value is built with a field the variant doesn't declare";
    TYPE_VARIANT_RETIRED: "type.variant_retired", area 19, Declinable, Agent,
        "Code writes a retired code of a closed list, one its authority no longer issues, such as `Country.yu`";
    VISIBILITY_PRIVATE_CROSS_DOMAIN: "visibility.private_cross_domain", area 1, Error, Human,
        "Code in one domain uses an action, type or other declaration that another domain keeps private, because it isn't marked `public`";
    VISIBILITY_PUBLIC_NOT_ALLOWED: "visibility.public_not_allowed", area 1, Error, Agent,
        "A declaration that other domains can't use is marked `public`";
    VISIBILITY_PUBLIC_REACHES_PRIVATE: "visibility.public_reaches_private", area 1, Error, Agent,
        "A public declaration's signature names a type or entity that isn't public";
    VISIBILITY_PUBLIC_UNUSED: "visibility.public_unused", area 1, Error, Agent,
        "A declaration is marked `public`, but nothing outside its domain uses it";
}

/// Looks a rule up by id, for tools that read ids back from JSON.
pub fn find(id: &str) -> Option<&'static Rule> {
    CATALOGUE.iter().find(|rule| rule.id == id)
}

/// The declinable rules that no longer fire anywhere, each with why: a
/// `decline` line naming one has outlived its reason, so it is
/// `decline.unused`, which removes it, rather than a rule Jadpo doesn't
/// know (area 1, "Keeping code as it is, with a reason"; chunk Q8).
pub const RETIRED: &[(&str, &str)] = &[(
    "rate_limits.counted_in_memory",
    "a Redis store counts a Worker's rate limits in one count its instances share",
)];

/// Why rule `id` no longer fires, when it is one of [`RETIRED`].
pub fn retired(id: &str) -> Option<&'static str> {
    RETIRED
        .iter()
        .find(|(retired, _)| *retired == id)
        .map(|(_, why)| *why)
}

/// What a declinable rule's next step adds: the line that declines it,
/// and for a security rule that a person accepts the decline.
pub fn decline_offer(rule: &Rule) -> String {
    decline_offer_above(rule, "it")
}

/// As [`decline_offer`], the line going above `above`.
fn decline_offer_above(rule: &Rule, above: &str) -> String {
    let accepted = if rule.security {
        ", which a person then accepts"
    } else {
        ""
    };
    format!(
        ", or write `decline {}: \"<why>\"` above {above} if this is deliberate{accepted}",
        rule.id
    )
}

/// A byte range in one project file. Paths are project-relative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub path: String,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(path: impl Into<String>, start: u32, end: u32) -> Span {
        Span {
            path: path.into(),
            start,
            end,
        }
    }
}

/// A span with the few words printed beside its carets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub text: String,
}

/// A text replacement an editor or agent can apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub replacement: String,
}

/// The recommended next step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    pub text: String,
    pub decides: Decider,
    pub edits: Vec<Edit>,
}

/// One problem, in the shape every Jadpo error shares (area 14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub rule: &'static Rule,
    /// The headline's subject: what is wrong, in the reader's terms.
    pub message: String,
    pub primary: Option<Label>,
    pub secondary: Vec<Label>,
    pub reason: Option<String>,
    pub next: Option<Next>,
    /// Printed only when it says something the rest does not.
    pub impact: Option<String>,
    /// The names in use that a rename should know about, each with its
    /// file (`semantic.duplicate_declaration`, area 1): printed as the `in
    /// use` field after `next`.
    pub in_use: Vec<(String, String)>,
    /// Which earlier diagnostic of the same list says the same thing, by
    /// its place: this one has no `reason` of its own, set by
    /// [`shorten_repeats`].
    pub repeat_of: Option<usize>,
    /// For `type.hole` (area 2, "Typed holes"): the type that goes there
    /// and the values in scope that fit, which `--json` gives as
    /// `expected` and `fits` and hovering over the `_` shows.
    pub hole: Option<Hole>,
    /// Which earlier diagnostic of the same list has the same rule and
    /// the same long next step: this one's `next` points back to it in
    /// text, set by [`shorten_repeats`] (chunk 10.9a).
    pub next_repeat_of: Option<usize>,
    /// What only a person can clear, said as the question to ask them and
    /// the acceptance entries their agreement writes (area 14, "Errors
    /// only a person can clear"; chunk 10.9a).
    pub sign_off: Option<SignOff>,
}

/// The question an error needs a person to answer, and the entries of
/// `acceptances/` their agreement writes, each `subject: Kind.change`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignOff {
    pub question: String,
    pub entries: Vec<String>,
}

/// The rule families whose edits `jadpo fix` never applies, since what
/// they change is a person's to decide: who may read or write, an
/// acceptance, a migration or a committed record (area 14, "`jadpo fix`").
const PERSON_FAMILIES: &[&str] = &[
    "acceptance.",
    "policy.",
    "privacy.",
    "visibility.",
    "identity.",
    "migration.",
    "record.",
    "decline.",
];

/// Whether an edit to `path` is one `jadpo fix` leaves to a person: an
/// acceptance, a migration or a committed record.
fn person_path(path: &str) -> bool {
    path.starts_with("acceptances/")
        || path.starts_with("database/")
        || path.ends_with(".jadpo_record")
}

/// The length from which a next step said again is pointed back to
/// rather than repeated: one that no longer fits a line.
const LONG_NEXT: usize = 80;

/// What a typed hole asks for: the type, as the code would write it, and
/// up to five values in scope that fit, closest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hole {
    /// The type, as written; `None` where nothing around the `_` says it.
    pub expected: Option<String>,
    pub fits: Vec<Fit>,
}

/// One value that fits a hole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    /// The value as code writes it: `input.name`, `clock.now`.
    pub text: String,
    /// Its type, as written.
    pub ty: String,
    /// The edit that writes it in place of the `_`.
    pub edit: Edit,
}

/// Shortens a list of diagnostics for the one reading them, whose context
/// it costs (chunk A14; CLI design language, "Repeats"): a diagnostic with
/// the same rule and reason as an earlier one keeps its headline, place,
/// next step and edits, and points back rather than saying why again.
/// `--full` leaves the list as it is.
pub fn shorten_repeats(diagnostics: &mut [Diagnostic]) {
    let mut first: Vec<(&'static str, String, usize)> = Vec::new();
    for (index, diagnostic) in diagnostics.iter_mut().enumerate() {
        let Some(reason) = &diagnostic.reason else {
            continue;
        };
        let rule = diagnostic.rule.id;
        match first
            .iter()
            .find(|(seen, said, _)| *seen == rule && said == reason)
        {
            Some((_, _, at)) => {
                diagnostic.repeat_of = Some(*at);
                diagnostic.reason = None;
            }
            None => first.push((rule, reason.clone(), index)),
        }
    }
    // A long next step said again by the same rule points back too
    // (chunk 10.9a): the edits stay, so each still shows its own fix.
    let mut said: Vec<(&'static str, String, usize)> = Vec::new();
    for (index, diagnostic) in diagnostics.iter_mut().enumerate() {
        let Some(next) = &diagnostic.next else {
            continue;
        };
        if next.text.len() <= LONG_NEXT {
            continue;
        }
        let rule = diagnostic.rule.id;
        match said
            .iter()
            .find(|(seen, text, _)| *seen == rule && *text == next.text)
        {
            Some((_, _, at)) => diagnostic.next_repeat_of = Some(*at),
            None => said.push((rule, next.text.clone(), index)),
        }
    }
}

impl Diagnostic {
    pub fn new(rule: &'static Rule, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            rule,
            message: message.into(),
            primary: None,
            secondary: Vec::new(),
            reason: None,
            next: None,
            impact: None,
            in_use: Vec::new(),
            repeat_of: None,
            hole: None,
            next_repeat_of: None,
            sign_off: None,
        }
    }

    /// The help link printed on the `help` line: the rule's error page on
    /// the site ([`Rule::help`]).
    pub fn help(&self) -> String {
        self.rule.help()
    }

    pub fn at(mut self, span: Span, label: impl Into<String>) -> Diagnostic {
        self.primary = Some(Label {
            span,
            text: label.into(),
        });
        self
    }

    pub fn also(mut self, span: Span, label: impl Into<String>) -> Diagnostic {
        self.secondary.push(Label {
            span,
            text: label.into(),
        });
        self
    }

    pub fn reason(mut self, reason: impl Into<String>) -> Diagnostic {
        self.reason = Some(reason.into());
        self
    }

    /// The next step, decided by whoever the rule names. A declinable
    /// rule's next step also offers the decline line.
    pub fn next(self, text: impl Into<String>) -> Diagnostic {
        let decides = self.rule.decides;
        self.next_for(text, decides)
    }

    /// The next step, decided by someone other than the rule's default.
    pub fn next_for(mut self, text: impl Into<String>, decides: Decider) -> Diagnostic {
        let mut text = text.into();
        if self.rule.declinable {
            text.push_str(&decline_offer(self.rule));
        }
        self.next = Some(Next {
            text,
            decides,
            edits: Vec::new(),
        });
        self
    }

    /// As [`Diagnostic::next`], for a finding in a body, where no `decline`
    /// can go: the decline line goes above `above`, the declaration around it.
    pub fn next_declined_above(mut self, text: impl Into<String>, above: &str) -> Diagnostic {
        let mut text = text.into();
        text.push_str(&decline_offer_above(self.rule, above));
        self.next = Some(Next {
            text,
            decides: self.rule.decides,
            edits: Vec::new(),
        });
        self
    }

    /// Adds an edit to the next step. Call after [`Diagnostic::next`].
    pub fn edit(mut self, span: Span, replacement: impl Into<String>) -> Diagnostic {
        if let Some(next) = self.next.as_mut() {
            next.edits.push(Edit {
                span,
                replacement: replacement.into(),
            });
        }
        self
    }

    /// The question only a person can answer, and the acceptance entries
    /// their agreement writes (chunk 10.9a).
    pub fn sign_off(mut self, question: impl Into<String>, entries: Vec<String>) -> Diagnostic {
        self.sign_off = Some(SignOff {
            question: question.into(),
            entries,
        });
        self
    }

    /// Whether only a person can clear it: its next step is theirs, or it
    /// waits for their acceptance.
    pub fn needs_person(&self) -> bool {
        self.sign_off.is_some()
            || self.rule.id.starts_with("acceptance.")
            || self
                .next
                .as_ref()
                .is_some_and(|next| next.decides == Decider::Human)
    }

    /// Whether `jadpo fix` applies its edits unattended (area 14, "`jadpo
    /// fix`"): an agent's fix with edits, never one that needs a person,
    /// a security rule's, or one in a family whose edits decide who may
    /// read or write, what is accepted, or what is stored.
    pub fn automatic(&self) -> bool {
        let Some(next) = &self.next else {
            return false;
        };
        !next.edits.is_empty()
            && next.decides == Decider::Agent
            && !self.needs_person()
            && !self.rule.security
            && !PERSON_FAMILIES
                .iter()
                .any(|family| self.rule.id.starts_with(family))
            && next.edits.iter().all(|edit| !person_path(&edit.span.path))
    }

    /// What a typed hole asks for (`type.hole`, area 2).
    pub fn hole(mut self, hole: Hole) -> Diagnostic {
        self.hole = Some(hole);
        self
    }

    /// The names in use, each with its file, printed as the `in use` field.
    pub fn in_use(mut self, names: Vec<(String, String)>) -> Diagnostic {
        self.in_use = names;
        self
    }

    pub fn impact(mut self, impact: impl Into<String>) -> Diagnostic {
        self.impact = Some(impact.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_area_is_named_as_the_language_index_names_it() {
        let index = include_str!("../../../docs/language/README.md");
        for (i, name) in AREAS.iter().enumerate() {
            let row = format!("| {} | [{name}](", i + 1);
            assert!(index.contains(&row), "the index's row {row}…");
        }
        assert_eq!(area_name(9), "Policy");
        assert_eq!(area_name(0), "");
        assert_eq!(area_name(23), "");
        assert!(
            CATALOGUE.iter().all(|rule| !rule.area_name().is_empty()),
            "every rule's area is one of the 22"
        );
    }

    #[test]
    fn catalogue_is_sorted_and_unique() {
        let ids: Vec<&str> = CATALOGUE.iter().map(|rule| rule.id).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            ids, sorted,
            "keep the rules! table sorted by id, with no repeats"
        );
    }

    #[test]
    fn rule_ids_and_summaries_are_well_formed() {
        for rule in CATALOGUE {
            let (area, name) = rule.id.split_once('.').expect("ids are area.name");
            for part in [area, name] {
                assert!(
                    !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                    "{}",
                    rule.id
                );
            }
            assert!(
                (1..=22).contains(&rule.area),
                "{}: area {}",
                rule.id,
                rule.area
            );
            let first = rule.summary.chars().next().expect("summary");
            assert!(
                first.is_uppercase() && !rule.summary.ends_with('.'),
                "{}: {}",
                rule.id,
                rule.summary
            );
        }
    }

    #[test]
    fn a_declinable_rules_next_step_offers_the_decline_line() {
        let diagnostic = Diagnostic::new(&rule::LIBRARY_SIMILAR_EXISTS, "A similar one exists")
            .next("Call `rounding.capped` instead");
        assert_eq!(
            diagnostic.next.map(|next| next.text).as_deref(),
            Some(
                "Call `rounding.capped` instead, or write `decline library.similar_exists: \"<why>\"` above it if this is deliberate"
            )
        );
        let declinable: Vec<&str> = CATALOGUE
            .iter()
            .filter(|rule| rule.declinable)
            .map(|rule| rule.id)
            .collect();
        assert_eq!(
            declinable,
            [
                "api.origin_cookie_only",
                "connection.asks_not_granted",
                "connection.memory_cache",
                "constant.similar_exists",
                "data.personal_into_unmarked",
                "data.personal_unread",
                "email.field_unused",
                "email.health_problem",
                "email.sent_in_bulk",
                "library.similar_exists",
                "package.standard_candidate",
                "policy.call_ungranted",
                "query.nearest_exact",
                "step.late_failure",
                "translation.field_unused",
                "type.batch_order_updatable",
                "type.password_sent_to_provider",
                "type.standard_exists",
                "type.unit_as_number",
                "type.variant_retired"
            ]
        );
    }

    #[test]
    fn a_security_rules_decline_is_accepted_by_a_person() {
        let security: Vec<&str> = CATALOGUE
            .iter()
            .filter(|rule| rule.security)
            .map(|rule| rule.id)
            .collect();
        assert_eq!(
            security,
            ["policy.call_ungranted", "type.password_sent_to_provider"]
        );
        const { assert!(rule::POLICY_CALL_UNGRANTED.declinable) };
        let diagnostic = Diagnostic::new(&rule::POLICY_CALL_UNGRANTED, "A call refuses")
            .next("List the called action for them");
        assert_eq!(
            diagnostic.next.map(|next| next.text).as_deref(),
            Some(
                "List the called action for them, or write `decline policy.call_ungranted: \"<why>\"` above it if this is deliberate, which a person then accepts"
            )
        );
    }

    #[test]
    fn find_returns_the_typed_constant() {
        assert_eq!(
            find("cli.unknown_command"),
            Some(&rule::CLI_UNKNOWN_COMMAND)
        );
        assert_eq!(find("cli.no_such_rule"), None);
    }

    #[test]
    fn builder_fills_the_shared_shape() {
        let diagnostic = Diagnostic::new(&rule::CLI_UNKNOWN_COMMAND, "`x` isn't a jadpo command")
            .reason("Jadpo has no command with this name.")
            .next("Run `jadpo help` to see every command");
        assert!(!diagnostic.rule.declinable);
        assert_eq!(
            diagnostic.next.as_ref().map(|next| next.decides),
            Some(Decider::Agent)
        );
        assert_eq!(
            diagnostic.rule.help(),
            "https://jadpo.dev/docs/errors/cli.unknown_command"
        );
    }
}
