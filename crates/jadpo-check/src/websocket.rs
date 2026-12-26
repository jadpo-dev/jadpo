//! Each connection with `driver: Driver.websocket` (area 11, "The
//! WebSocket driver"; chunk WS4): the socket's address (`address:`, a
//! `Url` setting or written out), whether it is on a private network
//! (`private_network: true`), how it is secured (`authority:` or `tls:
//! false`, as a database connection is, `tls: false` only on a private
//! network), the credential sent with the upgrade (`credential: { bearer:
//! }` or `{ username: password: }`) and the subprotocol asked for
//! (`protocol:`). It runs natively only: a deployable built for Workers
//! that reaches one is refused ([`crate::deployables`]).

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

/// What a connection with `driver: Driver.websocket` gives.
pub const WEBSOCKET_KEYS: [&str; 7] = [
    "driver",
    "address",
    "private_network",
    "authority",
    "tls",
    "credential",
    "protocol",
];

/// One of a connection's settings, written out or read from a setting.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SocketText {
    Setting(String),
    Written(String),
}

/// `credential:`, sent with the upgrade.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SocketCredential {
    /// `bearer:`, a secret setting by name.
    Bearer(String),
    /// `username:` and `password:`, the password a secret setting by name.
    Basic {
        username: SocketText,
        password: String,
    },
}

/// One connection with `driver: Driver.websocket`, as far as it reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SocketConnection {
    pub name: String,
    pub address: Option<SocketText>,
    pub private_network: bool,
    pub tls: DatabaseTls,
    pub credential: Option<SocketCredential>,
    pub protocol: Option<SocketText>,
    /// Whether every part it gives read, so a driver can be built from it.
    pub complete: bool,
}

/// Every WebSocket connection, and the problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocketConnections {
    pub list: Vec<SocketConnection>,
    pub problems: Vec<Diagnostic>,
}

impl SocketConnections {
    pub fn named(&self, name: &str) -> Option<&SocketConnection> {
        self.list.iter().find(|known| known.name == name)
    }
}

pub(crate) const REASON: &str = "A connection with `driver: Driver.websocket` gives `address:`, the socket's `wss://` address, as a `Url` setting or written out; `private_network: true` when it is on a private network, such as a house's; `authority:` for a device that signs its own certificate, or `tls: false` for one on a private network that offers none; `credential:`, `bearer:` or `username:` and `password:`, sent with the upgrade; and `protocol:`, a subprotocol the device needs.";

const ADDRESS_REASON: &str = "`address:` is the socket's `wss://` address, a `Url` setting or written out. `ws://`, with no TLS, reaches only this machine, or a device on a private network with `private_network: true` and `tls: false`, so a reviewer sees that what the socket carries crosses the network as it is.";

const CREDENTIAL_REASON: &str = "A WebSocket credential is sent once, with the upgrade: `bearer:`, a `secret: true` setting sent as `Authorization: Bearer`, or `username:`, text or a setting, and `password:`, a `secret: true` setting, sent as HTTP Basic. Neither is ever logged.";

/// Each connection with `driver: Driver.websocket`, read.
#[salsa::tracked(returns(ref))]
pub fn socket_connections(db: &dyn Db, project: Project) -> SocketConnections {
    let mut out = SocketConnections::default();
    let lookup = Lookup::new(db, project);
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("connections") {
            continue;
        }
        for (name, entry) in tree::members(member.block()) {
            let Some(connection) = name_text(&name) else {
                continue;
            };
            if crate::data::connection_kind(entry.block()) != ConnectionKind::WebSocket {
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

/// Whether `host`, as an address names it, is this machine.
fn local(host: &str) -> bool {
    jadpo_std::kafka::this_machine(host)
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

    fn connection(&mut self, name: &ast::Name, block: Option<ast::MemberList>) -> SocketConnection {
        let connection = self.connection.to_string();
        let before = self.problems.len();
        let mut found = SocketConnection {
            name: connection.clone(),
            address: None,
            private_network: false,
            tls: DatabaseTls::Roots,
            credential: None,
            protocol: None,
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
                "private_network" => match option.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(true)) => found.private_network = true,
                    written => {
                        let default = written == Some(Const::Bool(false));
                        self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `private_network:` is written only as `true`"),
                            )
                            .at(span, if default { "the default already" } else { "not `true`" })
                            .reason("A socket reaches only public addresses unless its connection says `private_network: true`, for a device on a private network; it is decided in `app.jadpo`, where a review sees it, never by a setting.")
                            .next_for(
                                if default { "Remove `private_network: false`" } else { "Write `private_network: true`, or remove `private_network:`" },
                                if default { Decider::Agent } else { Decider::Human },
                            ),
                        );
                    }
                },
                "authority" => {
                    if let Some(field) = self.authority(&option, span) {
                        authority = Some((field, node_span(self.path, setting.syntax())));
                    }
                }
                "tls" => match option.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(false)) => off = Some(node_span(self.path, setting.syntax())),
                    written => {
                        let default = written == Some(Const::Bool(true));
                        self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `tls:` is written only as `false`"),
                            )
                            .at(span, if default { "the default already" } else { "not `false`" })
                            .reason("A socket uses TLS unless its connection says `tls: false`, for a device on a private network that offers none; it is decided in `app.jadpo`, where a review sees it, never by a setting.")
                            .next_for(
                                if default { "Remove `tls: true`" } else { "Write `tls: false`, or remove `tls:`" },
                                if default { Decider::Agent } else { Decider::Human },
                            ),
                        );
                    }
                },
                "credential" => found.credential = self.credential(&option, span),
                "protocol" => found.protocol = self.protocol(&option, span),
                other => {
                    let near = nearest(other, WEBSOCKET_KEYS.iter().copied())
                        .filter(|near| *near != "driver");
                    let at = node_span(self.path, setting.syntax());
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("A connection with `driver: Driver.websocket` takes no `{other}:`"),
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
                    .reason("`authority:` is what the device's certificate is checked against, and a connection with `tls: false` never asks for one.")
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
                .reason("`tls: false` is for a device on a private network that offers no TLS: what the socket carries, its credential included, then crosses the network as it is, so it is never sent that way across the Internet.")
                .next_for(
                    "Add `private_network: true` if the device is on a private network, or remove `tls: false`",
                    Decider::Human,
                ),
            );
        }
        // A written address is checked against how the connection is
        // secured: `ws://` only to this machine or with `tls: false`, and
        // `wss://` never with `tls: false`.
        if let (Some(SocketText::Written(text)), Some(at)) = (&found.address, address_at.clone())
            && let Ok(read) = jadpo_std::websocket::address(text)
        {
            match (read.secure, off.is_some()) {
                (false, false) if !local(&read.host) => self.invalid(
                    at,
                    format!("`{connection}`'s `address:` is plain `ws://` to another machine"),
                    "no TLS",
                    ADDRESS_REASON,
                    "Use the device's `wss://` address, or, for a device on a private network that offers no TLS, add `private_network: true` and `tls: false`".to_string(),
                ),
                (true, true) => self.invalid(
                    at,
                    format!("`{connection}`'s `address:` is `wss://` and its connection goes without TLS"),
                    "`wss://`",
                    ADDRESS_REASON,
                    "Write the device's `ws://` address, or remove `tls: false`".to_string(),
                ),
                _ => {}
            }
        }
        let written: Vec<String> = tree::members(block)
            .iter()
            .filter_map(|(setting, _)| name_text(setting))
            .collect();
        if !written.iter().any(|name| name == "address") {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!("`{connection}` doesn't say where its socket is"),
                )
                .at(node_span(self.path, name.syntax()), "no `address:`")
                .reason(REASON)
                .next(format!(
                    "Add `address: config.{connection}_address`, declaring `{connection}_address: Url` in `config.jadpo`"
                )),
            );
        }
        found.complete = self.problems.len() == before;
        found
    }

    /// `address:`: a `Url` setting, or a `wss://` or `ws://` address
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
            Some(text) if jadpo_std::websocket::address(&text).is_ok() => {
                Some(SocketText::Written(text))
            }
            Some(text) => {
                let why = jadpo_std::websocket::address(&text)
                    .err()
                    .unwrap_or_default();
                self.invalid(
                    span,
                    format!("`{connection}`'s `address:` isn't a socket's address: {why}"),
                    "not a `wss://` address",
                    ADDRESS_REASON,
                    "Write the socket's address, such as `address: \"wss://hall-hub.lan:8443/events\"`, or read it from a `Url` setting".to_string(),
                );
                None
            }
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
        let reason = "`authority:` is the authority a device's certificate is checked against, as PEM: a `Certificate` setting, `config.<name>`, read from each deployment's environment, for a device that signs its own.";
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

    /// Text written out or a `Text` setting: a `username:` or a
    /// `protocol:`, `check` saying whether written text is taken.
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
            _ => {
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

    /// `protocol:`, a subprotocol's name: a token, as HTTP names one.
    fn protocol(&mut self, option: &ast::Member, span: Span) -> Option<SocketText> {
        self.text(
            "protocol",
            option.value(),
            span,
            "`protocol:` names the subprotocol asked for in `Sec-WebSocket-Protocol`, for a device that needs one: a token, letters, digits and `!#$%&'*+-.^_`|~`, written out or read from a `Text` setting.",
            token,
            "hub.v1",
        )
    }

    /// A secret setting, by name: a `bearer:` or a `password:`.
    fn secret(&mut self, word: &str, value: Option<ast::Expr>, span: Span) -> Option<String> {
        let connection = self.connection;
        let Some(field) = value.as_ref().and_then(reads) else {
            self.invalid(
                span,
                format!("`{connection}`'s `{word}:` must be a setting"),
                "written in source",
                CREDENTIAL_REASON,
                format!("Declare `{connection}_{word}: Text {{ secret: true }}` in `config.jadpo`, and write `{word}: config.{connection}_{word}`"),
            );
            return None;
        };
        match config(self.db, self.project).setting(&field) {
            Some(found) if found.secret => Some(field),
            Some(_) => {
                self.invalid(
                    span,
                    format!("`{connection}`'s `{word}:` must be a secret setting"),
                    &format!("`{field}` isn't secret"),
                    CREDENTIAL_REASON,
                    format!("Add `secret: true` to `{field}` in `config.jadpo`"),
                );
                None
            }
            None => None,
        }
    }

    /// `credential: { bearer: }` or `credential: { username: password: }`.
    fn credential(&mut self, option: &ast::Member, span: Span) -> Option<SocketCredential> {
        let connection = self.connection;
        let Some(block) = option.block() else {
            self.invalid(
                span,
                format!("`{connection}`'s `credential:` holds no block"),
                "not a block",
                CREDENTIAL_REASON,
                format!("Write `credential: {{ bearer: config.{connection}_token }}`"),
            );
            return None;
        };
        let mut bearer = None;
        let mut username = None;
        let mut password = None;
        let mut given: Vec<(String, Span)> = Vec::new();
        for (part, value) in tree::members(Some(block)) {
            let word = name_text(&part).unwrap_or_default();
            let at = self.span_of(&value);
            given.push((word.clone(), node_span(self.path, part.syntax())));
            match word.as_str() {
                "bearer" => bearer = self.secret("bearer", value.value(), at),
                "password" => password = self.secret("password", value.value(), at),
                "username" => {
                    username = self.text(
                        "username",
                        value.value(),
                        at,
                        CREDENTIAL_REASON,
                        |text| !text.is_empty() && !text.contains(':'),
                        "hub",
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
                    .next(format!("Remove `{other}:`")),
                ),
            }
        }
        let has = |name: &str| given.iter().any(|(word, _)| word == name);
        if has("bearer") && (has("username") || has("password")) {
            let at = given
                .iter()
                .find(|(word, _)| word == "username" || word == "password")
                .map_or(span.clone(), |(_, at)| at.clone());
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_INVALID,
                    format!("`{connection}`'s credential gives a bearer token and a password"),
                )
                .at(at, "one or the other")
                .reason(CREDENTIAL_REASON)
                .next_for(
                    "Keep `bearer:`, or `username:` and `password:`, whichever the device takes",
                    Decider::Human,
                ),
            );
            return None;
        }
        if has("bearer") {
            return bearer.map(SocketCredential::Bearer);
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
            if !has(needed) {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_MISSING,
                        format!("`{connection}`'s credential doesn't give `{needed}:`"),
                    )
                    .at(span.clone(), format!("no `{needed}:`"))
                    .reason(CREDENTIAL_REASON)
                    .next(if given.is_empty() {
                        format!("Write `credential: {{ bearer: config.{connection}_token }}`, or give `username:` and `password:`")
                    } else {
                        next
                    }),
                );
                if given.is_empty() {
                    return None;
                }
            }
        }
        Some(SocketCredential::Basic {
            username: username?,
            password: password?,
        })
    }
}

/// Whether `text` is a token, as HTTP names a subprotocol.
pub fn token(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}
