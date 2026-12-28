//! The connection with `driver: Driver.matter` (area 11, "Matter devices";
//! chunk MT1): the `Matter.Fabric` setting holding the fabric's keys
//! (`fabric:`), the domains whose actions may call it (`domains:`), the
//! name other apps show for this one among a device's controllers
//! (`label:`), the network interface devices are found on
//! (`interface:`), whether devices with the CSA's test certificates may
//! join (`test_devices:`, chunk MT2) and the Wi-Fi and Thread networks a
//! new device is given (`wifi:`, chunk MT8; `thread:`, chunk MT9, with
//! Jadpo's own radio on it, chunk MT12, which may make Jadpo its border
//! router, chunk MT16). An app has at most one
//! (`connection.matter_repeated`), its devices are kept in the events
//! store, and it runs natively only: a deployable built for Workers that
//! reaches it is refused, and so is a second deployable reaching it
//! ([`crate::deployables`]).

use jadpo_db::{Db, Project};
use jadpo_diag::{Decider, Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use crate::config::config;
use crate::data::ConnectionKind;
use crate::emails::{application, literal_text, reads};
use crate::lookups::Lookup;
use crate::tree::{self, name_text, node_span};
use crate::types::{Const, Prim, Ty, TypeView};

/// What a connection with `driver: Driver.matter` gives.
pub const MATTER_KEYS: [&str; 11] = [
    "driver",
    "fabric",
    "domains",
    "label",
    "interface",
    "test_devices",
    "timeout",
    "rate_limit",
    "audit",
    "wifi",
    "thread",
];

/// What `thread:` gives.
const THREAD_KEYS: [&str; 3] = ["dataset", "radio", "border_router"];

/// `wifi: { ssid: password: }`: the network a new device is given, each a
/// setting's name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MatterWifi {
    /// The network's name, a `Text` setting.
    pub ssid: String,
    /// Its password, a secret one.
    pub password: String,
}

/// `thread: { dataset: radio: border_router: }`: the Thread network a new
/// device is given, by the name of the `Matter.ThreadDataset` setting that
/// holds it, and the `FilePath` setting naming the serial device of the
/// radio that puts Jadpo on that network itself, where it has one (chunk
/// MT12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatterThread {
    pub dataset: String,
    pub radio: Option<String>,
    /// Where `border_router: true` makes Jadpo that network's border
    /// router (chunk MT16), when it does.
    pub border_router: Option<Span>,
}

/// `interface:`, written out or read from a setting.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatterText {
    Setting(String),
    Written(String),
}

/// The connection with `driver: Driver.matter`, as far as it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatterConnection {
    pub name: String,
    /// The `Matter.Fabric` setting, by name.
    pub fabric: Option<String>,
    /// The domains whose actions may call it.
    pub domains: Vec<String>,
    /// `label:`, or the application's name, at most 32 characters.
    pub label: String,
    pub interface: Option<MatterText>,
    /// `test_devices: true`: devices whose certificates are the CSA's
    /// test authorities' may join (area 11, "Test devices").
    pub test_devices: bool,
    /// `timeout:`, how long a call waits for its device, in milliseconds
    /// (area 11, "How long a call waits, and how often"; chunk MT5).
    pub timeout_ms: u64,
    /// `rate_limit: { commands: within: }`: how many commands and writes
    /// each device takes in how many milliseconds.
    pub rate_limit: (u32, u64),
    /// `audit: { retention: { after: } }`: the `Duration` setting the
    /// command log's entries are kept for, by name; a year without it.
    pub retention: Option<String>,
    /// `wifi:`, the network a device paired over Bluetooth is given
    /// (area 11, "Pairing a new device"; chunk MT8).
    pub wifi: Option<MatterWifi>,
    /// `thread:`, the Thread network such a device is given (chunk MT9).
    pub thread: Option<MatterThread>,
    /// Where its name is written.
    pub at: Span,
    /// Whether every part it gives read, so the controller can be built.
    pub complete: bool,
}

impl MatterConnection {
    /// Where `border_router: true` makes Jadpo its Thread network's border
    /// router, when it does (chunk MT16).
    pub fn border_router(&self) -> Option<&Span> {
        self.thread.as_ref()?.border_router.as_ref()
    }
}

/// Every Matter connection, in the order they are declared, and the
/// problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatterConnections {
    pub list: Vec<MatterConnection>,
    pub problems: Vec<Diagnostic>,
}

impl MatterConnections {
    pub fn named(&self, name: &str) -> Option<&MatterConnection> {
        self.list.iter().find(|known| known.name == name)
    }
}

pub(crate) const REASON: &str = "A connection with `driver: Driver.matter` gives `fabric:`, the `Matter.Fabric` setting `jadpo matter fabric new` writes, and may give `domains:`, the domains whose actions call it, `label:`, the name other apps show for this one among a device's controllers, `interface:`, the network interface devices are found on, `wifi:` and `thread:`, the networks a new device is given, and `test_devices: true`, which lets in devices whose certificates are the CSA's test authorities'.";

const TEST_DEVICES_REASON: &str = "`test_devices: true` lets in devices whose certificates are the CSA's test authorities', which anyone can sign with, so nobody certified them; their certificates are still checked in full. Left out, such a device is refused `test_device`.";

const LABEL_REASON: &str = "`label:` is the name other apps show for this one among a device's controllers, such as \"Connected services\" in Apple Home: text of at most 32 characters, written out. Without it the app's name is shown.";

const TIMEOUT_REASON: &str = "`timeout:` is how long a call waits for its device, Matter sending each message again until the device acknowledges it: a duration written out, at most 30 seconds, 5 seconds without it.";

const RATE_REASON: &str = "`rate_limit:` caps the commands and writes each device takes from the app, `commands:` of them, from 1, `within:` a duration of at most a minute; without it a device takes 10 each second.";

const AUDIT_REASON: &str = "`audit: { retention: { after: } }` says how long the connection's command log keeps its entries, read from a `Duration` setting; without it they are kept a year.";

const WIFI_REASON: &str = "`wifi:` is the Wi-Fi network a new device is given as it is paired over Bluetooth: `ssid:`, the network's name, a `Text` setting, and `password:`, a `secret: true` setting read from each deployment's environment. Only the connection reads them, and only a device whose certificates it has verified is given them.";

const THREAD_REASON: &str = "`thread:` is the Thread network a new device is given as it is paired over Bluetooth: `dataset:`, a `Matter.ThreadDataset` setting, which holds the network's credentials as its border router gives them. It is always secret, only the connection reads it, and only a device whose certificates it has verified is given it. `radio:`, a `FilePath` setting, may name the serial device of a radio that puts Jadpo on that network itself, and `border_router: true` beside it makes Jadpo that network's border router.";

const RADIO_REASON: &str = "`radio:` is the serial device of a USB Thread radio on OpenThread's co-processor firmware, such as `/dev/ttyACM0`, through which Jadpo is a router on the network `dataset:` names. It differs from machine to machine, so it is a `FilePath` setting, read from each deployment's environment.";

const BORDER_ROUTER_REASON: &str = "`border_router: true` makes Jadpo the border router of its own Thread network, so the rest of your network reaches the network's devices through the radio `radio:` names. It changes how your network routes, so it is written out where a person reviews it, never read from a setting.";

const INTERFACE_REASON: &str = "`interface:` names the network interface devices are found on, such as `eth0`, as the machine names it: 1 to 15 letters, digits, `.`, `_`, `-` and `:`, written out or read from a `Text` setting. Without it every interface but loopback and those a container engine or VPN made is used.";

/// Each connection with `driver: Driver.matter`, read.
#[salsa::tracked(returns(ref))]
pub fn matter_connections(db: &dyn Db, project: Project) -> MatterConnections {
    let mut out = MatterConnections::default();
    let lookup = Lookup::new(db, project);
    let domains: Vec<String> = jadpo_db::symbols(db, project)
        .domains
        .iter()
        .cloned()
        .collect();
    let default_label = default_label(db, project);
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("connections") {
            continue;
        }
        for (name, entry) in tree::members(member.block()) {
            let Some(connection) = name_text(&name) else {
                continue;
            };
            if crate::data::connection_kind(entry.block()) != ConnectionKind::Matter {
                continue;
            }
            let mut reader = Reading {
                db,
                project,
                lookup: &lookup,
                path: &path,
                connection: &connection,
                domains: &domains,
                problems: &mut out.problems,
            };
            out.list
                .push(reader.connection(&name, entry.block(), &default_label));
        }
    }
    // One fabric an app: the first declared is the app's, and each after
    // it is refused.
    if let Some((first, rest)) = out.list.split_first() {
        for repeated in rest {
            out.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_MATTER_REPEATED,
                    format!(
                        "`{}` is a second Matter connection, beside `{}`",
                        repeated.name, first.name
                    ),
                )
                .at(repeated.at.clone(), "a second fabric")
                .also(first.at.clone(), "the app's Matter connection")
                .reason(format!(
                    "An app runs one fabric, the keys that sign each device in, through one Matter connection; every device the app controls is paired on it, and a device holds the fabrics of several apps itself. `{}` would be a second fabric of the same app.",
                    repeated.name
                ))
                .next_for(
                    format!(
                        "Remove `{}`, and pair its devices through `{}`",
                        repeated.name, first.name
                    ),
                    Decider::Human,
                ),
            );
        }
    }
    out
}

/// The name other apps show when a connection gives no `label:`: the
/// app's `display_name:`, else its own name, cut to 32 characters.
fn default_label(db: &dyn Db, project: Project) -> String {
    let name = crate::emails::settings(db, project)
        .display_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| crate::routes::openapi::title(db, project));
    name.chars().take(jadpo_std::matter::LABEL_MAX).collect()
}

struct Reading<'r, 'db> {
    db: &'db dyn Db,
    project: Project,
    lookup: &'r Lookup<'db>,
    path: &'r str,
    connection: &'r str,
    domains: &'r [String],
    problems: &'r mut Vec<Diagnostic>,
}

impl Reading<'_, '_> {
    fn span_of(&self, option: &ast::Member) -> Span {
        option.value().map_or_else(
            || node_span(self.path, option.syntax()),
            |value| node_span(self.path, value.syntax()),
        )
    }

    fn invalid(&mut self, headline: String, span: Span, label: &str, reason: &str, next: String) {
        self.problems.push(
            Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, headline)
                .at(span, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    fn connection(
        &mut self,
        name: &ast::Name,
        block: Option<ast::MemberList>,
        default_label: &str,
    ) -> MatterConnection {
        let connection = self.connection.to_string();
        let before = self.problems.len();
        let head = node_span(self.path, name.syntax());
        let mut found = MatterConnection {
            name: connection.clone(),
            fabric: None,
            domains: Vec::new(),
            label: default_label.to_string(),
            interface: None,
            test_devices: false,
            timeout_ms: jadpo_std::matter::TIMEOUT_MS,
            rate_limit: (
                jadpo_std::matter::RATE_COMMANDS,
                jadpo_std::matter::RATE_WITHIN_MS,
            ),
            retention: None,
            wifi: None,
            thread: None,
            at: head.clone(),
            complete: false,
        };
        let mut given_fabric = false;
        for (setting, option) in tree::members(block) {
            let word = name_text(&setting).unwrap_or_default();
            let span = self.span_of(&option);
            let key_span = node_span(self.path, setting.syntax());
            match word.as_str() {
                "driver" => {}
                "fabric" => {
                    given_fabric = true;
                    found.fabric = self.fabric(&option, span);
                }
                "domains" => found.domains = self.domains(&option),
                "label" => {
                    if let Some(label) = self.label(&option, span) {
                        found.label = label;
                    }
                }
                "interface" => found.interface = self.interface(&option, span),
                "test_devices" => {
                    found.test_devices = self.test_devices(&option, span).unwrap_or(false);
                }
                "timeout" => {
                    if let Some(timeout) = self.timeout(&option, span) {
                        found.timeout_ms = timeout;
                    }
                }
                "rate_limit" => {
                    if let Some(limit) = self.rate_limit(&option, span) {
                        found.rate_limit = limit;
                    }
                }
                "audit" => found.retention = self.audit(&option, span),
                "wifi" => found.wifi = self.wifi(&option, span),
                "thread" => found.thread = self.thread(&option, span),
                other => {
                    let near = nearest(other, MATTER_KEYS.iter().copied())
                        .filter(|near| *near != "driver");
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("A connection with `driver: Driver.matter` takes no `{other}:`"),
                    )
                    .at(key_span.clone(), "not a setting of the driver")
                    .reason(REASON);
                    self.problems.push(match near {
                        Some(near) => problem
                            .next(format!("Use `{near}:` instead of `{other}:`"))
                            .edit(key_span, near),
                        None => problem.next(format!("Remove `{other}:`")),
                    });
                }
            }
        }
        if !given_fabric {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}` doesn't say which fabric it runs"),
                )
                .at(head, "no `fabric:`")
                .reason(REASON)
                .next(format!(
                    "Add `fabric: config.{connection}_fabric`, declaring `{connection}_fabric: Matter.Fabric` in `config.jadpo`, and run `jadpo matter fabric new {connection}_fabric --root-key <file>`"
                )),
            );
        }
        found.complete = self.problems.len() == before;
        found
    }

    /// `fabric:`, a `Matter.Fabric` setting, which is always secret.
    fn fabric(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let reason = "`fabric:` is the fabric's keys: a `Matter.Fabric` setting, `config.<name>`, which `jadpo matter fabric new` writes to `.env.local` and each deployment's environment holds. It is always secret, and only the connection reads it.";
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.invalid(
                format!("`{connection}`'s `fabric:` must be a `Matter.Fabric` setting"),
                span,
                "written in source",
                reason,
                format!(
                    "Write `fabric: config.{connection}_fabric`, declaring `{connection}_fabric: Matter.Fabric` in `config.jadpo`"
                ),
            );
            return None;
        };
        // An unknown setting is reported where it is read.
        let found = config(self.db, self.project).setting(&field)?;
        if self.lookup.base_prim(&found.ty) == Some(Prim::MatterFabric) {
            return Some(field);
        }
        self.invalid(
            format!("`{connection}`'s `fabric:` must be a `Matter.Fabric` setting"),
            span,
            &format!("`{field}` is `{}`", found.ty),
            reason,
            format!("Declare `{field}: Matter.Fabric` in `config.jadpo`"),
        );
        None
    }

    /// `timeout:`, a duration written out, at most 30 seconds.
    fn timeout(&mut self, option: &ast::Member, span: Span) -> Option<u64> {
        let connection = self.connection;
        let given = match option.value().as_ref().map(Const::from_expr) {
            Some(Const::Duration(text)) => jadpo_std::Dur::parse(&text)
                .and_then(|dur| u64::try_from(dur.millis).ok())
                .filter(|millis| *millis > 0),
            _ => None,
        };
        match given {
            Some(millis) if millis <= jadpo_std::matter::TIMEOUT_MAX_MS => Some(millis),
            Some(_) => {
                self.invalid(
                    format!("`{connection}`'s `timeout:` is longer than 30 seconds"),
                    span,
                    "longer than 30 seconds",
                    TIMEOUT_REASON,
                    "Write a `timeout:` of at most `30s`".to_string(),
                );
                None
            }
            None => {
                self.invalid(
                    format!("`{connection}`'s `timeout:` must be a duration"),
                    span,
                    "not a duration",
                    TIMEOUT_REASON,
                    "Write `timeout: 5s`, or remove it to wait 5 seconds".to_string(),
                );
                None
            }
        }
    }

    /// `rate_limit: { commands: 10 within: 1s }`: a count from 1, and a
    /// duration up to a minute.
    fn rate_limit(&mut self, option: &ast::Member, span: Span) -> Option<(u32, u64)> {
        let connection = self.connection;
        let mut commands = None;
        let mut within = None;
        let mut fine = option.block().is_some();
        for (name, member) in tree::members(option.block()) {
            match (
                name_text(&name).as_deref(),
                member.value().as_ref().map(Const::from_expr),
            ) {
                (Some("commands"), _) => {
                    commands = crate::connections::whole(&member);
                    fine &= commands.is_some();
                }
                (Some("within"), Some(Const::Duration(text))) => {
                    within = jadpo_std::Dur::parse(&text)
                        .and_then(|dur| u64::try_from(dur.millis).ok())
                        .filter(|millis| *millis > 0 && *millis <= 60_000);
                    fine &= within.is_some();
                }
                _ => fine = false,
            }
        }
        match (fine, commands, within) {
            (true, Some(commands), Some(within)) => Some((commands, within)),
            _ => {
                self.invalid(
                    format!("`{connection}`'s `rate_limit:` must give `commands:` and `within:`"),
                    span,
                    "not a rate",
                    RATE_REASON,
                    "Write `rate_limit: { commands: 10 within: 1s }`, or remove it".to_string(),
                );
                None
            }
        }
    }

    /// `audit: { retention: { after: config.<name> } }`, a `Duration`
    /// setting.
    fn audit(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let after = tree::members(option.block())
            .into_iter()
            .find(|(name, _)| name_text(name).as_deref() == Some("retention"))
            .and_then(|(_, retention)| {
                tree::members(retention.block())
                    .into_iter()
                    .find(|(name, _)| name_text(name).as_deref() == Some("after"))
            })
            .and_then(|(_, after)| after.value().as_ref().and_then(reads));
        let setting = after
            .as_ref()
            .and_then(|field| config(self.db, self.project).setting(field));
        match (after, setting) {
            (Some(field), Some(found))
                if self.lookup.base_prim(&found.ty) == Some(Prim::Duration) =>
            {
                Some(field)
            }
            _ => {
                self.invalid(
                    format!("`{connection}`'s `audit:` must keep its log for a `Duration` setting"),
                    span,
                    "not a retention",
                    AUDIT_REASON,
                    format!(
                        "Write `audit: {{ retention: {{ after: config.{connection}_log_retention }} }}`, declaring `{connection}_log_retention: Duration` in `config.jadpo`"
                    ),
                );
                None
            }
        }
    }

    /// `wifi: { ssid: config.<name> password: config.<name> }`: a `Text`
    /// setting and a secret one, since neither belongs in source.
    fn wifi(&mut self, option: &ast::Member, span: Span) -> Option<MatterWifi> {
        let connection = self.connection;
        let Some(block) = option.block() else {
            self.invalid(
                format!("`{connection}`'s `wifi:` holds no block"),
                span,
                "not a block",
                WIFI_REASON,
                format!(
                    "Write `wifi: {{ ssid: config.{connection}_wifi_name password: config.{connection}_wifi_password }}`"
                ),
            );
            return None;
        };
        let mut ssid = None;
        let mut password = None;
        let (mut named, mut passworded) = (false, false);
        for (part, value) in tree::members(Some(block)) {
            let at = self.span_of(&value);
            match name_text(&part).unwrap_or_default().as_str() {
                "ssid" => {
                    named = true;
                    ssid = self.wifi_setting("ssid", "wifi_name", &value, at);
                }
                "password" => {
                    passworded = true;
                    password = self.wifi_setting("password", "wifi_password", &value, at);
                }
                other => {
                    let key = node_span(self.path, part.syntax());
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("`{connection}`'s `wifi:` takes no `{other}:`"),
                    )
                    .at(key.clone(), "not a part of `wifi:`")
                    .reason(WIFI_REASON);
                    self.problems
                        .push(match nearest(other, ["ssid", "password"]) {
                            Some(near) => problem
                                .next(format!("Use `{near}:` instead of `{other}:`"))
                                .edit(key, near),
                            None => problem.next(format!("Remove `{other}:`")),
                        });
                }
            }
        }
        for (given, what, next) in [
            (
                named,
                "name",
                format!("Add `ssid: config.{connection}_wifi_name`, a `Text` setting"),
            ),
            (
                passworded,
                "password",
                format!(
                    "Add `password: config.{connection}_wifi_password`, a `secret: true` setting"
                ),
            ),
        ] {
            if !given {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_MISSING,
                        format!("`{connection}`'s `wifi:` doesn't say its network's {what}"),
                    )
                    .at(span.clone(), format!("no {what}"))
                    .reason(WIFI_REASON)
                    .next(next),
                );
            }
        }
        Some(MatterWifi {
            ssid: ssid?,
            password: password?,
        })
    }

    /// `wifi:`'s `key:`, a `Text` setting by name, which a password must be
    /// secret; `name` ends the setting's name in what to write instead.
    fn wifi_setting(
        &mut self,
        key: &str,
        name: &str,
        option: &ast::Member,
        span: Span,
    ) -> Option<String> {
        let connection = self.connection;
        let secret = key == "password";
        let declared = if secret {
            "Text { secret: true }"
        } else {
            "Text"
        };
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.invalid(
                format!("`{connection}`'s `wifi:` reads its `{key}:` from a setting"),
                span,
                "not a setting",
                WIFI_REASON,
                format!(
                    "Declare `{connection}_{name}: {declared}` in `config.jadpo`, and write `{key}: config.{connection}_{name}`"
                ),
            );
            return None;
        };
        // An unknown setting is reported where it is read.
        let found = config(self.db, self.project).setting(&field)?;
        if self.lookup.base_prim(&found.ty) != Some(Prim::Text) {
            let label = format!("`{field}` is `{}`", found.ty);
            self.invalid(
                format!("`{connection}`'s `wifi:` needs a `Text` setting for its `{key}:`"),
                span,
                &label,
                WIFI_REASON,
                format!("Declare `{field}: {declared}` in `config.jadpo`"),
            );
            return None;
        }
        if secret && !found.secret {
            self.invalid(
                format!("`{connection}`'s `wifi:` needs a secret setting for its `password:`"),
                span,
                &format!("`{field}` isn't secret"),
                WIFI_REASON,
                format!("Add `secret: true` to `{field}` in `config.jadpo`"),
            );
            return None;
        }
        Some(field)
    }

    /// `thread: { dataset: config.<name> }`, a `Matter.ThreadDataset`
    /// setting.
    fn thread(&mut self, option: &ast::Member, span: Span) -> Option<MatterThread> {
        let connection = self.connection;
        let Some(block) = option.block() else {
            self.invalid(
                format!("`{connection}`'s `thread:` holds no block"),
                span,
                "not a block",
                THREAD_REASON,
                format!("Write `thread: {{ dataset: config.{connection}_thread_dataset }}`"),
            );
            return None;
        };
        let mut given = false;
        let mut dataset = None;
        // `Some(None)` for one that doesn't read.
        let mut radio = None;
        let mut border_router = None;
        for (part, value) in tree::members(Some(block)) {
            let key = node_span(self.path, part.syntax());
            let word = name_text(&part).unwrap_or_default();
            if word == "dataset" {
                given = true;
                let at = self.span_of(&value);
                dataset = self.dataset(&value, at);
            } else if word == "radio" {
                let at = self.span_of(&value);
                radio = Some(self.radio(&value, at));
            } else if word == "border_router" {
                let at = self.span_of(&value);
                border_router = Some(self.border_router(&value, at.clone()).map(|on| (on, at)));
            } else {
                let problem = Diagnostic::new(
                    &rule::CONNECTION_KEY_INVALID,
                    format!("`{connection}`'s `thread:` takes no `{word}:`"),
                )
                .at(key.clone(), "not a part of `thread:`")
                .reason(THREAD_REASON);
                self.problems.push(match nearest(&word, THREAD_KEYS) {
                    Some(near) => problem
                        .next(format!("Use `{near}:` instead of `{word}:`"))
                        .edit(key, near),
                    None => problem.next(format!("Remove `{word}:`")),
                });
            }
        }
        if !given {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}`'s `thread:` doesn't say which network it is"),
                )
                .at(span, "no `dataset:`")
                .reason(THREAD_REASON)
                .next(format!(
                    "Add `dataset: config.{connection}_thread_dataset`, a `Matter.ThreadDataset` setting"
                )),
            );
        }
        let border_router = match border_router {
            Some(Some((true, at))) => Some(at),
            _ => None,
        };
        if let (Some(at), None) = (&border_router, &radio) {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}`'s `thread:` has a border router and no radio"),
                )
                .at(at.clone(), "no `radio:` beside it")
                .reason(BORDER_ROUTER_REASON)
                .next("Add `radio: config.thread_radio`, a `FilePath` setting naming the radio's serial device, or remove `border_router: true`".to_string()),
            );
        }
        Some(MatterThread {
            dataset: dataset?,
            radio: match radio {
                Some(read) => Some(read?),
                None => None,
            },
            border_router,
        })
    }

    /// `thread:`'s `border_router:`, `true` or `false` written out.
    fn border_router(&mut self, option: &ast::Member, span: Span) -> Option<bool> {
        if let Some(Const::Bool(flag)) = option.value().as_ref().map(Const::from_expr) {
            return Some(flag);
        }
        let connection = self.connection;
        self.invalid(
            format!("`{connection}`'s `border_router:` isn't `true` or `false`"),
            span,
            "not a flag",
            BORDER_ROUTER_REASON,
            "Write `border_router: true`, or remove it".to_string(),
        );
        None
    }

    /// `thread:`'s `radio:`, a `FilePath` setting by name.
    fn radio(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.invalid(
                format!("`{connection}`'s `thread:` reads its `radio:` from a setting"),
                span,
                "not a setting",
                RADIO_REASON,
                "Declare `thread_radio: FilePath` in `config.jadpo`, and write `radio: config.thread_radio`".to_string(),
            );
            return None;
        };
        let found = config(self.db, self.project).setting(&field)?;
        let is_path = |ty: &Ty| matches!(ty, Ty::Named(name) if name == jadpo_std::standard::software::FILE_PATH.name);
        let held = found.ty.strip_nullable();
        if self.lookup.ancestors(held).iter().any(is_path) {
            return Some(field);
        }
        self.invalid(
            format!("`{connection}`'s `thread:` needs a `FilePath` setting for its `radio:`"),
            span,
            &format!("`{field}` is `{}`", found.ty),
            RADIO_REASON,
            format!("Declare `{field}: FilePath` in `config.jadpo`"),
        );
        None
    }

    /// `thread:`'s `dataset:`, a `Matter.ThreadDataset` setting by name.
    fn dataset(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.invalid(
                format!("`{connection}`'s `thread:` reads its `dataset:` from a setting"),
                span,
                "not a setting",
                THREAD_REASON,
                format!(
                    "Declare `{connection}_thread_dataset: Matter.ThreadDataset` in `config.jadpo`, and write `dataset: config.{connection}_thread_dataset`"
                ),
            );
            return None;
        };
        // An unknown setting is reported where it is read.
        let found = config(self.db, self.project).setting(&field)?;
        if self.lookup.base_prim(&found.ty) == Some(Prim::MatterThreadDataset) {
            return Some(field);
        }
        self.invalid(
            format!(
                "`{connection}`'s `thread:` needs a `Matter.ThreadDataset` setting for its `dataset:`"
            ),
            span,
            &format!("`{field}` is `{}`", found.ty),
            THREAD_REASON,
            format!("Declare `{field}: Matter.ThreadDataset` in `config.jadpo`"),
        );
        None
    }

    /// `test_devices:`, `true` or `false` written out.
    fn test_devices(&mut self, option: &ast::Member, span: Span) -> Option<bool> {
        let connection = self.connection;
        match option.value().as_ref().map(Const::from_expr) {
            Some(Const::Bool(flag)) => Some(flag),
            _ => {
                self.invalid(
                    format!("`{connection}`'s `test_devices:` isn't `true` or `false`"),
                    span,
                    "not a flag",
                    TEST_DEVICES_REASON,
                    "Write `test_devices: true`, or remove it".to_string(),
                );
                None
            }
        }
    }

    /// `label:`, text of at most 32 characters, written out.
    fn label(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        match option.value().as_ref().and_then(literal_text) {
            Some(text)
                if !text.trim().is_empty()
                    && text.chars().count() <= jadpo_std::matter::LABEL_MAX
                    && !text.chars().any(char::is_control) =>
            {
                Some(text)
            }
            Some(text) if text.chars().count() > jadpo_std::matter::LABEL_MAX => {
                self.invalid(
                    format!("`{connection}`'s `label:` is longer than 32 characters"),
                    span,
                    &format!("{} characters", text.chars().count()),
                    LABEL_REASON,
                    "Shorten the label to 32 characters".to_string(),
                );
                None
            }
            _ => {
                self.invalid(
                    format!("`{connection}`'s `label:` must be a name, written out"),
                    span,
                    "not a name",
                    LABEL_REASON,
                    "Write `label:` as text, such as `label: \"Home\"`, or remove it".to_string(),
                );
                None
            }
        }
    }

    /// `interface:`, an interface's name written out, or a `Text`
    /// setting.
    fn interface(&mut self, option: &ast::Member, span: Span) -> Option<MatterText> {
        let connection = self.connection;
        let value = option.value();
        match (
            value.as_ref().and_then(reads),
            value.as_ref().and_then(literal_text),
        ) {
            (Some(field), _) => match config(self.db, self.project).setting(&field) {
                Some(found) if self.lookup.base_prim(&found.ty) == Some(Prim::Text) => {
                    Some(MatterText::Setting(field))
                }
                Some(found) => {
                    let label = format!("`{field}` is `{}`", found.ty);
                    self.invalid(
                        format!("`{connection}`'s `interface:` must be text"),
                        span,
                        &label,
                        INTERFACE_REASON,
                        format!("Declare `{field}: Text` in `config.jadpo`"),
                    );
                    None
                }
                None => None,
            },
            (None, Some(text)) if jadpo_std::matter::interface_ok(&text) => {
                Some(MatterText::Written(text))
            }
            (None, Some(_)) => {
                self.invalid(
                    format!("`{connection}`'s `interface:` isn't an interface's name"),
                    span,
                    "not an interface's name",
                    INTERFACE_REASON,
                    "Write the interface's name as the machine shows it, such as `interface: \"eth0\"`".to_string(),
                );
                None
            }
            (None, None) => {
                self.invalid(
                    format!("`{connection}`'s `interface:` must be text"),
                    span,
                    "not text",
                    INTERFACE_REASON,
                    format!("Write `interface: config.{connection}_interface`"),
                );
                None
            }
        }
    }

    /// `domains: [lighting]`: each a domain, once.
    fn domains(&mut self, member: &ast::Member) -> Vec<String> {
        let connection = self.connection;
        let reason = "`domains:` lists the domains whose actions may call the connection, by name.";
        let Some(value) = member.value() else {
            return Vec::new();
        };
        let span = node_span(self.path, value.syntax());
        let Expr::ListExpr(list) = &value else {
            self.invalid(
                format!("`{connection}`'s `domains:` isn't a list of domains"),
                span,
                "not a list",
                reason,
                "Write `domains: [<domain>]`".to_string(),
            );
            return Vec::new();
        };
        let mut read: Vec<String> = Vec::new();
        for entry in list.exprs() {
            let at = node_span(self.path, entry.syntax());
            let Some(domain) = (match &entry {
                Expr::NameRef(name) => tree::name_ref_text(name),
                _ => None,
            }) else {
                self.invalid(
                    format!("`{connection}`'s `domains:` lists something other than a domain"),
                    at,
                    "not a domain's name",
                    reason,
                    "Write each domain's name, `domains: [<domain>]`".to_string(),
                );
                continue;
            };
            if read.contains(&domain) {
                self.invalid(
                    format!("`{connection}` lists `{domain}` twice"),
                    at,
                    "listed already",
                    "`domains:` lists each domain that may call the connection once.",
                    format!("Remove the second `{domain}`"),
                );
                continue;
            }
            if !self.domains.contains(&domain) {
                let near = nearest(&domain, self.domains.iter().map(String::as_str));
                let mut problem = Diagnostic::new(
                    &rule::CONNECTION_VALUE_INVALID,
                    format!("`{connection}` lists `{domain}`, which isn't a domain"),
                )
                .at(at.clone(), "not a domain")
                .reason(reason);
                problem = match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{domain}`"))
                        .edit(at, near),
                    None => problem.next(format!(
                        "List a domain the app has, or add `domains/{domain}/`"
                    )),
                };
                self.problems.push(problem);
                continue;
            }
            read.push(domain);
        }
        read
    }
}

/// The problems of a Matter connection the events store has no room for:
/// its devices are kept there (area 11, "Making a fabric").
#[salsa::tracked(returns(ref))]
pub fn store_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let connections = matter_connections(db, project);
    let Some(first) = connections.list.first() else {
        return Vec::new();
    };
    if crate::webhooks::store(db, project).is_some() {
        return Vec::new();
    }
    let databases = crate::data::connections(db, project).databases();
    let store = databases.first().cloned().unwrap_or_else(|| "main".into());
    vec![
        Diagnostic::new(
            &rule::EVENT_STORE_REQUIRED,
            format!(
                "`{}` runs a fabric but has no store to keep its devices in",
                first.name
            ),
        )
        .at(first.at.clone(), "no events store")
        .reason("The devices on a fabric, and everything Jadpo knows of them, are kept in the store `events: { store: }` names, or the only store that holds the app's records, so a backup of that database holds them.")
        .next(format!(
            "Add `events: {{ store: {store} }}` to `application {{ }}` in `app.jadpo`, naming a database that holds the app's records"
        )),
    ]
}
