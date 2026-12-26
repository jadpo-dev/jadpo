//! Each connection with `driver: Driver.mqtt` (area 11, "The MQTT
//! driver"; chunk WS5): the broker's address (`address:`, a `Url` setting
//! or written out), whether it is on a private network (`private_network:
//! true`), how it is secured (`authority:` or `tls: false`, as the
//! WebSocket driver's are, `tls: false` only on a private network), the
//! name the broker knows this deployment by (`client_id:`, required), the
//! credential it signs in with (`credential: { username: password: }`)
//! and the version it speaks (`version:`). It runs natively only: a
//! deployable built for Workers that reaches one is refused
//! ([`crate::deployables`]). What its topic filters receive is read in
//! [`crate::receiving`], and what it publishes in [`crate::published`].

use jadpo_db::{Db, Project};
use jadpo_diag::{Decider, Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode};

use crate::config::config;
use crate::data::ConnectionKind;
use crate::databases::DatabaseTls;
use crate::emails::{application, literal_text, reads};
use crate::lookups::Lookup;
use crate::tree::{self, name_text, node_span};
use crate::types::{Const, Prim, Ty, TypeView};
use crate::websocket::SocketText;

/// What a connection with `driver: Driver.mqtt` gives.
pub const MQTT_KEYS: [&str; 8] = [
    "driver",
    "address",
    "private_network",
    "authority",
    "tls",
    "client_id",
    "credential",
    "version",
];

/// `credential: { username: password: }`, sent as it connects.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrokerCredential {
    pub username: SocketText,
    /// A secret setting, by name.
    pub password: String,
}

/// One connection with `driver: Driver.mqtt`, as far as it reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrokerConnection {
    pub name: String,
    pub address: Option<SocketText>,
    pub private_network: bool,
    pub tls: DatabaseTls,
    pub client_id: Option<SocketText>,
    pub credential: Option<BrokerCredential>,
    pub version: Option<jadpo_std::MqttVersion>,
    /// Whether every part it gives read, so a driver can be built from it.
    pub complete: bool,
}

/// Every MQTT connection, and the problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrokerConnections {
    pub list: Vec<BrokerConnection>,
    pub problems: Vec<Diagnostic>,
}

impl BrokerConnections {
    pub fn named(&self, name: &str) -> Option<&BrokerConnection> {
        self.list.iter().find(|known| known.name == name)
    }
}

pub(crate) const REASON: &str = "A connection with `driver: Driver.mqtt` gives `address:`, the broker's `mqtts://` address, as a `Url` setting or written out; `client_id:`, the name the broker knows this deployment by; `private_network: true` when the broker is on a private network, such as a house's; `authority:` for a broker whose certificate you signed yourself, or `tls: false` for one on a private network that offers none; `credential:`, `username:` and `password:`, sent as it connects; and `version:`, `MqttVersion.v5` or `MqttVersion.v3_1_1`, to pin one.";

const ADDRESS_REASON: &str = "`address:` is the broker's `mqtts://` address, a `Url` setting or written out, port 8883 when it gives none. `mqtt://`, with no TLS and port 1883 by default, reaches only this machine, or a broker on a private network with `private_network: true` and `tls: false`, so a reviewer sees that the password and every message cross the network as they are.";

const CLIENT_ID_REASON: &str = "`client_id:` is the name the broker knows this deployment by, text or a `Text` setting: 1 to 64 letters, digits, `-` and `_`. A broker holds one session for each name and closes the older connection when a second one uses it, so each deployment gives its own; one Jadpo made up could be another client's.";

const CREDENTIAL_REASON: &str = "An MQTT credential is sent once, as the connection opens: `username:`, text or a setting, and `password:`, a `secret: true` setting. Neither is ever logged. A broker that takes anyone leaves `credential:` out.";

const VERSION_REASON: &str = "`version:` pins the protocol, `MqttVersion.v5` or `MqttVersion.v3_1_1`. Without it, Jadpo speaks MQTT 5 and falls back to 3.1.1 for a broker that doesn't speak 5.";

/// Each connection with `driver: Driver.mqtt`, read.
#[salsa::tracked(returns(ref))]
pub fn broker_connections(db: &dyn Db, project: Project) -> BrokerConnections {
    let mut out = BrokerConnections::default();
    let lookup = Lookup::new(db, project);
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("connections") {
            continue;
        }
        for (name, entry) in tree::members(member.block()) {
            let Some(connection) = name_text(&name) else {
                continue;
            };
            if crate::data::connection_kind(entry.block()) != ConnectionKind::Mqtt {
                continue;
            }
            let mut reader = Reading {
                db,
                project,
                lookup: &lookup,
                path: &path,
                connection: &connection,
                problems: &mut out.problems,
            };
            out.list.push(reader.connection(&name, entry.block()));
        }
    }
    out.list.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

struct Reading<'r, 'db> {
    db: &'db dyn Db,
    project: Project,
    lookup: &'r Lookup<'db>,
    path: &'r str,
    connection: &'r str,
    problems: &'r mut Vec<Diagnostic>,
}

impl Reading<'_, '_> {
    fn span_of(&self, option: &ast::Member) -> Span {
        option.value().map_or_else(
            || node_span(self.path, option.syntax()),
            |value| node_span(self.path, value.syntax()),
        )
    }

    fn invalid(&mut self, span: Span, message: String, label: &str, reason: &str, next: String) {
        self.problems.push(
            Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, message)
                .at(span, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    /// `private_network:` or `tls:`, written only as `wanted`.
    fn flag(&mut self, option: &ast::Member, span: Span, word: &str, wanted: bool) -> bool {
        let connection = self.connection;
        match option.value().as_ref().map(Const::from_expr) {
            Some(Const::Bool(written)) if written == wanted => true,
            written => {
                let default = written == Some(Const::Bool(!wanted));
                let (reason, write) = if wanted {
                    (
                        "A broker is reached only at public addresses unless its connection says `private_network: true`, for a broker on a private network; it is decided in `app.jadpo`, where a review sees it, never by a setting.",
                        "true",
                    )
                } else {
                    (
                        "A broker is reached over TLS unless its connection says `tls: false`, for a broker on a private network that offers none; it is decided in `app.jadpo`, where a review sees it, never by a setting.",
                        "false",
                    )
                };
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_VALUE_INVALID,
                        format!("`{connection}`'s `{word}:` is written only as `{write}`"),
                    )
                    .at(
                        span,
                        if default {
                            "the default already".to_string()
                        } else {
                            format!("not `{write}`")
                        },
                    )
                    .reason(reason)
                    .next_for(
                        if default {
                            format!("Remove `{word}: {}`", !wanted)
                        } else {
                            format!("Write `{word}: {write}`, or remove `{word}:`")
                        },
                        if default {
                            Decider::Agent
                        } else {
                            Decider::Human
                        },
                    ),
                );
                false
            }
        }
    }

    fn connection(&mut self, name: &ast::Name, block: Option<ast::MemberList>) -> BrokerConnection {
        let connection = self.connection.to_string();
        let before = self.problems.len();
        let mut found = BrokerConnection {
            name: connection.clone(),
            address: None,
            private_network: false,
            tls: DatabaseTls::Roots,
            client_id: None,
            credential: None,
            version: None,
            complete: false,
        };
        let mut authority: Option<(String, Span)> = None;
        let mut off: Option<Span> = None;
        let mut address_at: Option<Span> = None;
        for (setting, option) in tree::members(block.clone()) {
            let word = name_text(&setting).unwrap_or_default();
            let span = self.span_of(&option);
            match word.as_str() {
                "driver" => {}
                "address" => {
                    address_at = Some(span.clone());
                    found.address = self.address(&option, span);
                }
                "private_network" => {
                    found.private_network = self.flag(&option, span, "private_network", true);
                }
                "authority" => {
                    if let Some(field) = self.authority(&option, span) {
                        authority = Some((field, node_span(self.path, setting.syntax())));
                    }
                }
                "tls" => {
                    if self.flag(&option, span, "tls", false) {
                        off = Some(node_span(self.path, setting.syntax()));
                    }
                }
                "client_id" => {
                    found.client_id = self.text(
                        "client_id",
                        option.value(),
                        span,
                        CLIENT_ID_REASON,
                        jadpo_std::mqtt::client_id_ok,
                        "home-production",
                    );
                }
                "credential" => found.credential = self.credential(&option, span),
                "version" => found.version = self.version(&option, span),
                other => {
                    let near =
                        nearest(other, MQTT_KEYS.iter().copied()).filter(|near| *near != "driver");
                    let at = node_span(self.path, setting.syntax());
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("A connection with `driver: Driver.mqtt` takes no `{other}:`"),
                    )
                    .at(at.clone(), "not a setting of the driver")
                    .reason(REASON);
                    self.problems.push(match near {
                        Some(near) => problem
                            .next(format!("Use `{near}:` instead of `{other}:`"))
                            .edit(at, near),
                        None => problem.next(format!("Remove `{other}:`")),
                    });
                }
            }
        }
        found.tls = match (authority, off.clone()) {
            (Some((_, at)), Some(_)) => {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("`{connection}` names an authority and goes without TLS"),
                    )
                    .at(at, "never checked")
                    .reason("`authority:` is what the broker's certificate is checked against, and a connection with `tls: false` never asks for one.")
                    .next_for("Remove `authority:`, or `tls: false`", Decider::Human),
                );
                DatabaseTls::Off
            }
            (Some((field, _)), None) => DatabaseTls::Authority(field),
            (None, Some(_)) => DatabaseTls::Off,
            (None, None) => DatabaseTls::Roots,
        };
        if let Some(at) = off.clone()
            && !found.private_network
        {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_INVALID,
                    format!("`{connection}` goes without TLS off a private network"),
                )
                .at(at, "`tls: false` without `private_network: true`")
                .reason("`tls: false` is for a broker on a private network that offers no TLS: the password and every message then cross the network as they are, so they are never sent that way across the Internet.")
                .next_for(
                    "Add `private_network: true` if the broker is on a private network, or remove `tls: false`",
                    Decider::Human,
                ),
            );
        }
        // A written address is checked against how the connection is
        // secured: `mqtt://` only to this machine or with `tls: false`, and
        // `mqtts://` never with `tls: false`.
        if let (Some(SocketText::Written(text)), Some(at)) = (&found.address, address_at.clone())
            && let Ok(read) = jadpo_std::mqtt::address(text)
        {
            match (read.secure, off.is_some()) {
                (false, false) if !jadpo_std::kafka::this_machine(&read.host) => self.invalid(
                    at,
                    format!("`{connection}`'s `address:` is plain `mqtt://` to another machine"),
                    "no TLS",
                    ADDRESS_REASON,
                    "Use the broker's `mqtts://` address, or, for a broker on a private network that offers no TLS, add `private_network: true` and `tls: false`".to_string(),
                ),
                (true, true) => self.invalid(
                    at,
                    format!("`{connection}`'s `address:` is `mqtts://` and its connection goes without TLS"),
                    "`mqtts://`",
                    ADDRESS_REASON,
                    "Write the broker's `mqtt://` address, or remove `tls: false`".to_string(),
                ),
                _ => {}
            }
        }
        let written: Vec<String> = tree::members(block)
            .iter()
            .filter_map(|(setting, _)| name_text(setting))
            .collect();
        let head = node_span(self.path, name.syntax());
        if !written.iter().any(|name| name == "address") {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}` doesn't say where its broker is"),
                )
                .at(head.clone(), "no `address:`")
                .reason(REASON)
                .next(format!(
                    "Add `address: config.{connection}_address`, declaring `{connection}_address: Url` in `config.jadpo`"
                )),
            );
        }
        if !written.iter().any(|name| name == "client_id") {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}` doesn't say what the broker knows it by"),
                )
                .at(head, "no `client_id:`")
                .reason(CLIENT_ID_REASON)
                .next_for(
                    format!(
                        "Add `client_id: config.{connection}_client_id`, declaring `{connection}_client_id: Text` in `config.jadpo` and giving each deployment its own"
                    ),
                    Decider::Human,
                ),
            );
        }
        found.complete = self.problems.len() == before;
        found
    }

    /// `address:`: a `Url` setting, or an `mqtts://` or `mqtt://` address
    /// written out.
    fn address(&mut self, option: &ast::Member, span: Span) -> Option<SocketText> {
        let connection = self.connection;
        let value = option.value()?;
        if let Some(field) = reads(&value) {
            let found = config(self.db, self.project).setting(&field)?;
            if self.lookup.base_prim(&found.ty) == Some(Prim::Url) {
                return Some(SocketText::Setting(field));
            }
            self.invalid(
                span,
                format!("`{connection}`'s `address:` must be an address"),
                &format!("`{field}` is `{}`", found.ty),
                ADDRESS_REASON,
                format!("Declare `{field}: Url` in `config.jadpo`"),
            );
            return None;
        }
        match literal_text(&value) {
            Some(text) => match jadpo_std::mqtt::address(&text) {
                Ok(_) => Some(SocketText::Written(text)),
                Err(why) => {
                    self.invalid(
                        span,
                        format!("`{connection}`'s `address:` isn't a broker's address: {why}"),
                        "not an `mqtts://` address",
                        ADDRESS_REASON,
                        "Write the broker's address, such as `address: \"mqtts://broker.lan:8883\"`, or read it from a `Url` setting".to_string(),
                    );
                    None
                }
            },
            None => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `address:` must be an address"),
                    "not an address",
                    ADDRESS_REASON,
                    format!("Write `address: config.{connection}_address`, declaring `{connection}_address: Url` in `config.jadpo`"),
                );
                None
            }
        }
    }

    /// `authority:`, a `Certificate` setting.
    fn authority(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let reason = "`authority:` is the authority a broker's certificate is checked against, as PEM: a `Certificate` setting, `config.<name>`, read from each deployment's environment, for a broker whose certificate you signed yourself.";
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.invalid(
                span,
                format!("`{connection}`'s `authority:` must be a `Certificate` setting"),
                "written in source",
                reason,
                format!("Write `authority: config.{connection}_certificate`, declaring `{connection}_certificate: Certificate` in `config.jadpo`"),
            );
            return None;
        };
        let found = config(self.db, self.project).setting(&field)?;
        let certificate = matches!(
            self.lookup.structure(&found.ty),
            Ty::Opaque(name, args)
                if args.is_empty() && name == jadpo_std::standard::certificates::CERTIFICATE
        );
        if certificate {
            return Some(field);
        }
        self.invalid(
            span,
            format!("`{connection}`'s `authority:` must be a `Certificate` setting"),
            &format!("`{field}` is `{}`", found.ty),
            reason,
            format!("Declare `{field}: Certificate` in `config.jadpo`"),
        );
        None
    }

    /// Text written out or a `Text` setting: a `client_id:` or a
    /// `username:`, `check` saying whether written text is taken.
    fn text(
        &mut self,
        word: &str,
        value: Option<ast::Expr>,
        span: Span,
        reason: &str,
        check: fn(&str) -> bool,
        example: &str,
    ) -> Option<SocketText> {
        let connection = self.connection;
        let field = value.as_ref().and_then(reads);
        let text = value.as_ref().and_then(literal_text);
        match (field, text) {
            (Some(field), _) => match config(self.db, self.project).setting(&field) {
                Some(found) if self.lookup.base_prim(&found.ty) == Some(Prim::Text) => {
                    Some(SocketText::Setting(field))
                }
                Some(found) => {
                    self.invalid(
                        span,
                        format!("`{connection}`'s `{word}:` must be text"),
                        &format!("`{field}` is `{}`", found.ty),
                        reason,
                        format!("Declare `{field}: Text` in `config.jadpo`"),
                    );
                    None
                }
                // An unknown setting is reported where it is read.
                None => None,
            },
            (None, Some(text)) if check(&text) => Some(SocketText::Written(text)),
            (None, Some(_)) => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `{word}:` isn't one the broker takes"),
                    "not taken",
                    reason,
                    format!("Write `{word}: \"{example}\"`, or read it from a `Text` setting"),
                );
                None
            }
            (None, None) => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `{word}:` must be text"),
                    "not text",
                    reason,
                    format!("Write `{word}: \"{example}\"`, or read it from a `Text` setting"),
                );
                None
            }
        }
    }

    /// `password:`, a secret setting, by name.
    fn secret(&mut self, value: Option<ast::Expr>, span: Span) -> Option<String> {
        let connection = self.connection;
        let Some(field) = value.as_ref().and_then(reads) else {
            self.invalid(
                span,
                format!("`{connection}`'s `password:` must be a setting"),
                "written in source",
                CREDENTIAL_REASON,
                format!("Declare `{connection}_password: Text {{ secret: true }}` in `config.jadpo`, and write `password: config.{connection}_password`"),
            );
            return None;
        };
        match config(self.db, self.project).setting(&field) {
            Some(found) if found.secret => Some(field),
            Some(_) => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `password:` must be a secret setting"),
                    &format!("`{field}` isn't secret"),
                    CREDENTIAL_REASON,
                    format!("Add `secret: true` to `{field}` in `config.jadpo`"),
                );
                None
            }
            None => None,
        }
    }

    /// `credential: { username: password: }`.
    fn credential(&mut self, option: &ast::Member, span: Span) -> Option<BrokerCredential> {
        let connection = self.connection;
        let Some(block) = option.block() else {
            self.invalid(
                span,
                format!("`{connection}`'s `credential:` holds no block"),
                "not a block",
                CREDENTIAL_REASON,
                format!("Write `credential: {{ username: config.{connection}_username  password: config.{connection}_password }}`"),
            );
            return None;
        };
        let mut username = None;
        let mut password = None;
        let mut given: Vec<String> = Vec::new();
        for (part, value) in tree::members(Some(block)) {
            let word = name_text(&part).unwrap_or_default();
            let at = self.span_of(&value);
            given.push(word.clone());
            match word.as_str() {
                "password" => password = self.secret(value.value(), at),
                "username" => {
                    username = self.text(
                        "username",
                        value.value(),
                        at,
                        CREDENTIAL_REASON,
                        |text| !text.is_empty(),
                        "home",
                    );
                }
                other => self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("`{connection}`'s credential takes no `{other}:`"),
                    )
                    .at(
                        node_span(self.path, part.syntax()),
                        "not a part of the credential",
                    )
                    .reason(CREDENTIAL_REASON)
                    .next(if other == "bearer" {
                        "Sign in with `username:` and `password:`, which an MQTT broker takes"
                            .to_string()
                    } else {
                        format!("Remove `{other}:`")
                    }),
                ),
            }
        }
        for (needed, next) in [
            (
                "username",
                format!("Add `username: config.{connection}_username`"),
            ),
            (
                "password",
                format!("Add `password: config.{connection}_password`, a `secret: true` setting"),
            ),
        ] {
            if !given.iter().any(|word| word == needed) {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_MISSING,
                        format!("`{connection}`'s credential doesn't give `{needed}:`"),
                    )
                    .at(span.clone(), format!("no `{needed}:`"))
                    .reason(CREDENTIAL_REASON)
                    .next(next),
                );
            }
        }
        Some(BrokerCredential {
            username: username?,
            password: password?,
        })
    }

    /// `version:`, `MqttVersion.v5` or `MqttVersion.v3_1_1`.
    fn version(&mut self, option: &ast::Member, span: Span) -> Option<jadpo_std::MqttVersion> {
        let connection = self.connection;
        let named = option.value().as_ref().and_then(|value| {
            let (first, rest) = tree::dotted(value)?;
            let host = tree::name_ref_text(&first)?;
            let [variant] = rest.as_slice() else {
                return None;
            };
            (host == jadpo_std::MqttVersion::NAME)
                .then(|| tree::name_ref_text(variant))
                .flatten()
        });
        match named.as_deref().and_then(jadpo_std::MqttVersion::from_name) {
            Some(found) => Some(found),
            None => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `version:` isn't a version of MQTT"),
                    "not an `MqttVersion`",
                    VERSION_REASON,
                    "Write `version: MqttVersion.v5` or `version: MqttVersion.v3_1_1`, or remove `version:`".to_string(),
                );
                None
            }
        }
    }
}
