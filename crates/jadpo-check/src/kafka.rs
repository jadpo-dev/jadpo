//! Each connection with `driver: Driver.kafka` (area 11, "The Kafka
//! driver"; chunk L2g): the brokers it bootstraps from (`brokers:`), the
//! one topic it reads and publishes to (`topic:`), the consumer group the
//! app's servers read it as (`group:`, which `receiving:` needs), how it
//! signs in (`credential: { mechanism: username: password: }`, SASL) and
//! how it is secured (`authority:` or `tls: false`, as a database
//! connection is). It runs natively only: a deployable built for Workers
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

/// What a connection with `driver: Driver.kafka` gives.
pub const KAFKA_KEYS: [&str; 7] = [
    "driver",
    "brokers",
    "topic",
    "group",
    "credential",
    "authority",
    "tls",
];

/// One of a connection's settings, written out or read from a setting.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KafkaText {
    Setting(String),
    Written(String),
}

/// `credential: { mechanism: username: password: }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KafkaCredential {
    pub mechanism: jadpo_std::SaslMechanism,
    pub username: KafkaText,
    /// The secret setting, by name.
    pub password: String,
}

/// One connection with `driver: Driver.kafka`, as far as it reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KafkaConnection {
    pub name: String,
    pub brokers: Option<KafkaText>,
    pub topic: Option<KafkaText>,
    pub group: Option<KafkaText>,
    pub credential: Option<KafkaCredential>,
    pub tls: DatabaseTls,
    /// Whether every part it gives read, so a driver can be built from it.
    pub complete: bool,
}

/// Every Kafka connection, and the problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KafkaConnections {
    pub list: Vec<KafkaConnection>,
    pub problems: Vec<Diagnostic>,
}

impl KafkaConnections {
    pub fn named(&self, name: &str) -> Option<&KafkaConnection> {
        self.list.iter().find(|known| known.name == name)
    }
}

pub(crate) const REASON: &str = "A connection with `driver: Driver.kafka` gives `brokers:`, the brokers it starts from as `host:port` separated by commas, and `topic:`, the one topic it reads and publishes to; `receiving:` needs `group:` too, the consumer group the app's servers read the topic as. It may sign in with `credential: { mechanism: SaslMechanism.<name>  username:  password: }`, and is secured as a database connection is: TLS, `authority:` for a private authority, or `tls: false`.";

const NAME_REASON: &str = "A topic or group is named as Kafka names a topic: 1 to 249 letters, digits, `.`, `_` and `-`, written out or read from a `Text` setting, `config.<name>`.";

const CREDENTIAL_REASON: &str = "A Kafka credential signs in with SASL: `mechanism:`, `SaslMechanism.plain`, `scram_sha_256` or `scram_sha_512`, `username:`, text or a setting, and `password:`, a `secret: true` setting read from each deployment's environment and never seen by code.";

/// Each connection with `driver: Driver.kafka`, read.
#[salsa::tracked(returns(ref))]
pub fn kafka_connections(db: &dyn Db, project: Project) -> KafkaConnections {
    let mut out = KafkaConnections::default();
    let lookup = Lookup::new(db, project);
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("connections") {
            continue;
        }
        for (name, entry) in tree::members(member.block()) {
            let Some(connection) = name_text(&name) else {
                continue;
            };
            if crate::data::connection_kind(entry.block()) != ConnectionKind::Kafka {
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

    fn connection(&mut self, name: &ast::Name, block: Option<ast::MemberList>) -> KafkaConnection {
        let connection = self.connection.to_string();
        let before = self.problems.len();
        let mut found = KafkaConnection {
            name: connection.clone(),
            brokers: None,
            topic: None,
            group: None,
            credential: None,
            tls: DatabaseTls::Roots,
            complete: false,
        };
        let mut authority: Option<(String, Span)> = None;
        let mut off = false;
        for (setting, option) in tree::members(block.clone()) {
            let word = name_text(&setting).unwrap_or_default();
            let span = self.span_of(&option);
            match word.as_str() {
                "driver" => {}
                "brokers" => found.brokers = self.text(&word, &option, span, None),
                "topic" => {
                    found.topic = self.text(&word, &option, span, Some("warehouse-events"));
                }
                "group" => found.group = self.text(&word, &option, span, Some("shop")),
                "credential" => found.credential = self.credential(&option, span),
                "authority" => {
                    if let Some(field) = self.authority(&option, span) {
                        authority = Some((field, node_span(self.path, setting.syntax())));
                    }
                }
                "tls" => match option.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(false)) => off = true,
                    written => {
                        let default = written == Some(Const::Bool(true));
                        self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `tls:` is written only as `false`"),
                            )
                            .at(span, if default { "the default already" } else { "not `false`" })
                            .reason("A Kafka connection uses TLS unless it says `tls: false`, for brokers elsewhere that offer none; it is decided in `app.jadpo`, where a review sees it, never by a setting.")
                            .next_for(
                                if default { "Remove `tls: true`" } else { "Write `tls: false`, or remove `tls:`" },
                                if default { Decider::Agent } else { Decider::Human },
                            ),
                        );
                    }
                },
                other => {
                    let near =
                        nearest(other, KAFKA_KEYS.iter().copied()).filter(|near| *near != "driver");
                    let at = node_span(self.path, setting.syntax());
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("A connection with `driver: Driver.kafka` takes no `{other}:`"),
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
        found.tls = match (authority, off) {
            (Some((_, at)), true) => {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_INVALID,
                        format!("`{connection}` names an authority and goes without TLS"),
                    )
                    .at(at, "never checked")
                    .reason("`authority:` is what the brokers' certificates are checked against, and a connection with `tls: false` never asks for one.")
                    .next_for("Remove `authority:`, or `tls: false`", Decider::Human),
                );
                DatabaseTls::Off
            }
            (Some((field, _)), false) => DatabaseTls::Authority(field),
            (None, true) => DatabaseTls::Off,
            (None, false) => DatabaseTls::Roots,
        };
        let written: Vec<String> = tree::members(block)
            .iter()
            .filter_map(|(setting, _)| name_text(setting))
            .collect();
        let head = node_span(self.path, name.syntax());
        for (key, says, next) in [
            (
                "brokers",
                "where its brokers are",
                format!(
                    "Add `brokers: config.{connection}_brokers`, declaring `{connection}_brokers: Text` in `config.jadpo`"
                ),
            ),
            (
                "topic",
                "which topic it reads",
                "Add `topic:` with the topic's name, such as `topic: \"warehouse-events\"`"
                    .to_string(),
            ),
        ] {
            if !written.iter().any(|name| name == key) {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_MISSING,
                        format!("`{connection}` doesn't say {says}"),
                    )
                    .at(head.clone(), format!("no `{key}:`"))
                    .reason(REASON)
                    .next(next),
                );
            }
        }
        found.complete = self.problems.len() == before;
        found
    }

    /// `brokers:`, `topic:` or `group:`: text written out, or a setting
    /// built on `Text`; a topic's or group's name as Kafka takes one
    /// (`example` its example), brokers as `host:port` separated by
    /// commas.
    fn text(
        &mut self,
        word: &str,
        option: &ast::Member,
        span: Span,
        example: Option<&str>,
    ) -> Option<KafkaText> {
        let connection = self.connection;
        let value = option.value();
        let reason = match example {
            Some(_) => NAME_REASON,
            None => REASON,
        };
        match (
            value.as_ref().and_then(reads),
            value.as_ref().and_then(literal_text),
        ) {
            (Some(field), _) => match config(self.db, self.project).setting(&field) {
                Some(found) if self.lookup.base_prim(&found.ty) == Some(Prim::Text) => {
                    Some(KafkaText::Setting(field))
                }
                Some(found) => {
                    self.problems.push(
                        Diagnostic::new(
                            &rule::CONNECTION_VALUE_INVALID,
                            format!("`{connection}`'s `{word}:` must be text"),
                        )
                        .at(span, format!("`{field}` is `{}`", found.ty))
                        .reason(reason)
                        .next(format!("Declare `{field}: Text` in `config.jadpo`")),
                    );
                    None
                }
                // An unknown setting is reported where it is read.
                None => None,
            },
            (None, Some(text)) => {
                let ok = match example {
                    Some(_) => jadpo_std::kafka::name_ok(&text),
                    None => jadpo_std::kafka::brokers(&text).is_ok(),
                };
                if ok {
                    return Some(KafkaText::Written(text));
                }
                let (title, label, next) = match example {
                    Some(example) => (
                        format!("`{connection}`'s `{word}:` isn't a name Kafka takes"),
                        "not a topic's name",
                        format!("Write the name with letters, digits, `.`, `_` and `-`, such as `{word}: \"{example}\"`"),
                    ),
                    None => (
                        format!("`{connection}`'s `brokers:` isn't a list of brokers"),
                        "not `host:port`",
                        "Write each broker as `host:port`, separated by commas, such as `brokers: \"localhost:9092\"`".to_string(),
                    ),
                };
                self.problems.push(
                    Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, title)
                        .at(span, label)
                        .reason(reason)
                        .next(next),
                );
                None
            }
            (None, None) => {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_VALUE_INVALID,
                        format!("`{connection}`'s `{word}:` must be text"),
                    )
                    .at(span, "not text")
                    .reason(reason)
                    .next(format!("Write `{word}: config.{connection}_{word}`")),
                );
                None
            }
        }
    }

    /// `authority:`, a `Certificate` setting.
    fn authority(&mut self, option: &ast::Member, span: Span) -> Option<String> {
        let connection = self.connection;
        let invalid = |label: String, next: String| {
            Diagnostic::new(
                &rule::CONNECTION_VALUE_INVALID,
                format!("`{connection}`'s `authority:` must be a `Certificate` setting"),
            )
            .at(span.clone(), label)
            .reason("`authority:` is the authority its brokers' certificates are checked against, as PEM: a `Certificate` setting, `config.<name>`, read from each deployment's environment.")
            .next(next)
        };
        let Some(field) = option.value().as_ref().and_then(reads) else {
            self.problems.push(invalid(
                "written in source".to_string(),
                format!("Write `authority: config.{connection}_authority`, declaring `{connection}_authority: Certificate` in `config.jadpo`"),
            ));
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
        self.problems.push(invalid(
            format!("`{field}` is `{}`", found.ty),
            format!("Declare `{field}: Certificate` in `config.jadpo`"),
        ));
        None
    }

    /// `credential: { mechanism: username: password: }`.
    fn credential(&mut self, option: &ast::Member, span: Span) -> Option<KafkaCredential> {
        let connection = self.connection;
        let Some(block) = option.block() else {
            self.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_VALUE_INVALID,
                    format!("`{connection}`'s `credential:` holds no block"),
                )
                .at(span, "not a block")
                .reason(CREDENTIAL_REASON)
                .next(format!("Write `credential: {{ mechanism: SaslMechanism.scram_sha_512  username: config.{connection}_username  password: config.{connection}_password }}`")),
            );
            return None;
        };
        let mut mechanism = None;
        let mut username = None;
        let mut password = None;
        let mut given = Vec::new();
        for (part, value) in tree::members(Some(block)) {
            let word = name_text(&part).unwrap_or_default();
            let at = self.span_of(&value);
            given.push(word.clone());
            match word.as_str() {
                "mechanism" => {
                    let named = value.value().as_ref().and_then(|value| {
                        let (first, rest) = tree::dotted(value)?;
                        let host = tree::name_ref_text(&first)?;
                        let [variant] = rest.as_slice() else {
                            return None;
                        };
                        (host == jadpo_std::SaslMechanism::NAME)
                            .then(|| tree::name_ref_text(variant))
                            .flatten()
                    });
                    match named.as_deref().and_then(jadpo_std::SaslMechanism::from_name) {
                        Some(found) => mechanism = Some(found),
                        None => self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `mechanism:` isn't a SASL mechanism"),
                            )
                            .at(at, "not a `SaslMechanism`")
                            .reason(CREDENTIAL_REASON)
                            .next("Write `mechanism: SaslMechanism.scram_sha_512`, or the mechanism your brokers take"),
                        ),
                    }
                }
                "username" => {
                    let field = value.value().as_ref().and_then(reads);
                    let text = value.value().as_ref().and_then(literal_text);
                    match (field, text) {
                        (Some(field), _) => match config(self.db, self.project).setting(&field) {
                            Some(found) if self.lookup.base_prim(&found.ty) == Some(Prim::Text) => {
                                username = Some(KafkaText::Setting(field));
                            }
                            Some(found) => self.problems.push(
                                Diagnostic::new(
                                    &rule::CONNECTION_VALUE_INVALID,
                                    format!("`{connection}`'s `username:` must be text"),
                                )
                                .at(at, format!("`{field}` is `{}`", found.ty))
                                .reason(CREDENTIAL_REASON)
                                .next(format!("Declare `{field}: Text` in `config.jadpo`")),
                            ),
                            None => {}
                        },
                        (None, Some(text)) if !text.is_empty() => {
                            username = Some(KafkaText::Written(text));
                        }
                        _ => self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `username:` must be text"),
                            )
                            .at(at, "not text")
                            .reason(CREDENTIAL_REASON)
                            .next(format!("Write `username: config.{connection}_username`")),
                        ),
                    }
                }
                "password" => {
                    let Some(field) = value.value().as_ref().and_then(reads) else {
                        self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `password:` must be a setting"),
                            )
                            .at(at, "written in source")
                            .reason(CREDENTIAL_REASON)
                            .next(format!("Declare `{connection}_password: Text {{ secret: true }}` in `config.jadpo`, and write `password: config.{connection}_password`")),
                        );
                        continue;
                    };
                    match config(self.db, self.project).setting(&field) {
                        Some(found) if found.secret => password = Some(field),
                        Some(_) => self.problems.push(
                            Diagnostic::new(
                                &rule::CONNECTION_VALUE_INVALID,
                                format!("`{connection}`'s `password:` must be a secret setting"),
                            )
                            .at(at, format!("`{field}` isn't secret"))
                            .reason(CREDENTIAL_REASON)
                            .next(format!("Add `secret: true` to `{field}` in `config.jadpo`")),
                        ),
                        None => {}
                    }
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
        for needed in ["mechanism", "username", "password"] {
            if !given.iter().any(|word| word == needed) {
                self.problems.push(
                    Diagnostic::new(
                        &rule::CONNECTION_KEY_MISSING,
                        format!("`{connection}`'s credential doesn't give `{needed}:`"),
                    )
                    .at(span.clone(), format!("no `{needed}:`"))
                    .reason(CREDENTIAL_REASON)
                    .next(match needed {
                        "mechanism" => "Add `mechanism: SaslMechanism.scram_sha_512`, or the mechanism your brokers take".to_string(),
                        "username" => format!("Add `username: config.{connection}_username`"),
                        _ => format!("Add `password: config.{connection}_password`, a `secret: true` setting"),
                    }),
                );
            }
        }
        Some(KafkaCredential {
            mechanism: mechanism?,
            username: username?,
            password: password?,
        })
    }
}
