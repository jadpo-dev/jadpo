//! Channels (area 12, "Channels"; chunk WS2): a channel carries messages
//! to the clients holding a WebSocket open, as they happen. It is a `type
//! X = Channel { ... }` in a domain's `channels/` folder, one to a file,
//! whose block holds only its settings:
//!
//! - `message:`, the `Output` each message is, sent as a route sends its
//!   output;
//! - `key:`, the `id` of an entity, `Lamp.id`, which splits the channel so
//!   each socket hears only its own part; without it the channel is one
//!   stream for every subscriber, which only an app without a `tenant:`
//!   has;
//! - `wire_name:`, the `type` a message carries to the client, or its
//!   domain and name, `devices.LampCommands`.
//!
//! [`analysis`] reads every channel once, with what is wrong with each:
//! `channel.settings_invalid`. In an app with a `tenant:` every channel has
//! a key, and one for a whole tenant is keyed by the tenant's `id`, `key:
//! Household.id` (chunk WS2b, decided by Richard on 2026-12-24): a request
//! has no tenant of its own, so a socket names the tenant it hears. The
//! body check reads a channel's key and message types to type its `send`,
//! a route's `subscribe:` and `assert sent`.

use jadpo_db::{Base, Db, ItemKind, Ownership, Project, Symbol, symbols};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::{AstNode, Decl};

use crate::lookups::{Lookup, Name, file_at};
use crate::tree::{self, node_span};
use crate::types::{Const, FieldsBase, Ty, TypeRef, TypeView};

/// What a channel's block holds.
pub const SETTINGS: [&str; 3] = ["key", "message", "wire_name"];

/// The `type`s a socket's frames carry that are Jadpo's own (area 7, "The
/// messages"), which no channel's wire name may be.
pub const RESERVED_WIRE_NAMES: [&str; 4] = ["reply", "failure", "ping", "pong"];

/// Why a channel's settings are what they are.
const HOLDS: &str = "A channel's block holds `message:`, the `Output` each message is; `key:`, the `id` of the entity whose record each socket hears the messages of, `<Entity>.id`, or, in an app without a `tenant:`, nothing for one stream every subscriber hears; and `wire_name:`, the `type` its messages carry to the client.";

/// One channel, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelFacts {
    /// The name the type table knows it by.
    pub name: String,
    /// Its domain and name, `devices.LampCommands`: what policy's
    /// `channels:` lines name it by, and its wire name without one.
    pub born: String,
    /// The `.jadpo` file declaring it, and its place among the file's
    /// declarations.
    pub path: String,
    pub index: u32,
    /// Where its name is written.
    pub name_span: Span,
    /// The entity whose `id` is its key, when it has one.
    pub key: Option<String>,
    /// The `Output` each message is; `None` when `message:` is wrong.
    pub message: Option<String>,
    /// The `type` its messages carry to the client.
    pub wire_name: String,
    /// Who owns it: its domain, or the loose files.
    pub ownership: Ownership,
    /// Its `///` description.
    pub description: Option<String>,
    /// Whether it checked: its message and key are known, and nothing in
    /// its block is wrong.
    pub sound: bool,
}

impl ChannelFacts {
    /// The type of its key's values, `Lamp.id`.
    pub fn key_ty(&self) -> Option<Ty> {
        self.key
            .as_ref()
            .map(|entity| Ty::Field(entity.clone(), vec!["id".to_string()]))
    }

    /// The type of its messages.
    pub fn message_ty(&self) -> Ty {
        self.message.clone().map_or(Ty::Error, Ty::Named)
    }
}

/// Every channel in the project, and what is wrong with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Channels {
    pub channels: Vec<ChannelFacts>,
    pub problems: Vec<Diagnostic>,
}

impl Channels {
    /// The channel the type table knows as `name`.
    pub fn get(&self, name: &str) -> Option<&ChannelFacts> {
        self.channels.iter().find(|facts| facts.name == name)
    }

    /// The channel born as `born`, `devices.LampCommands`.
    pub fn born(&self, born: &str) -> Option<&ChannelFacts> {
        self.channels.iter().find(|facts| facts.born == born)
    }

    /// Its number among the channels, in the order they are planned.
    pub fn number(&self, name: &str) -> Option<u32> {
        self.channels
            .iter()
            .position(|facts| facts.name == name)
            .and_then(|at| u32::try_from(at).ok())
    }
}

/// Whether a symbol is a channel's declaration.
fn is_channel(symbol: &Symbol) -> bool {
    symbol.kind == ItemKind::Type(Base::Channel)
        && !symbol.test
        && symbol.library.is_none()
        && symbol.provided.is_none()
}

/// Every channel, read once, sorted by its domain and name.
#[salsa::tracked(returns(ref))]
pub fn analysis(db: &dyn Db, project: Project) -> Channels {
    let mut out = Channels::default();
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| is_channel(symbol))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    let root = crate::policy::root_policy(db, project);
    let tenant = root.tenant.clone();
    for symbol in found {
        let Some(file) = file_at(db, project, Name::new(db, symbol.path.clone())) else {
            continue;
        };
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let Some(Decl::TypeDecl(decl)) = tree::decl_at(&source, symbol.index) else {
            continue;
        };
        let lookup = Lookup::within(db, project, &symbol.ownership);
        let canonical = lookup.canonical_name(&symbol.name);
        // A name declared twice is the naming rules' to report; the first
        // is kept.
        if out.get(&canonical).is_some() {
            continue;
        }
        let name_span = decl.name().map_or_else(
            || node_span(&symbol.path, decl.syntax()),
            |name| node_span(&symbol.path, name.syntax()),
        );
        let born = match symbol.ownership.domain() {
            Some(domain) => format!("{domain}.{}", symbol.name),
            None => symbol.name.clone(),
        };
        let before = out.problems.len();
        let mut reading = Reading {
            path: &symbol.path,
            name: &symbol.name,
            lookup: &lookup,
            out: &mut out.problems,
        };
        let mut key = None;
        let mut message = None;
        let mut wire_name = None;
        let mut sound_key = true;
        let mut seen: Vec<String> = Vec::new();
        for (setting, member) in tree::members(decl.member_list()) {
            let Some(written) = tree::name_text(&setting) else {
                continue;
            };
            let key_span = node_span(&symbol.path, setting.syntax());
            if seen.contains(&written) {
                reading.out.push(
                    Diagnostic::new(
                        &rule::CHANNEL_SETTINGS_INVALID,
                        format!("`{}` gives `{written}:` twice", symbol.name),
                    )
                    .at(key_span, "again")
                    .reason(HOLDS)
                    .next(format!("Remove the second `{written}:`")),
                );
                continue;
            }
            seen.push(written.clone());
            let Some(value) = member.value() else {
                reading.out.push(
                    Diagnostic::new(
                        &rule::CHANNEL_SETTINGS_INVALID,
                        format!("`{}`'s `{written}:` has no value", symbol.name),
                    )
                    .at(key_span, "no value")
                    .reason(HOLDS)
                    .next(format!("Give `{written}:` a value, or remove it")),
                );
                continue;
            };
            let value_span = node_span(&symbol.path, value.syntax());
            match written.as_str() {
                "key" => {
                    key = reading.key(&value, value_span);
                    sound_key = key.is_some();
                }
                "message" => message = reading.message(&value, value_span),
                "wire_name" => wire_name = reading.wire_name(&value, value_span),
                _ => reading.unknown(&written, key_span),
            }
        }
        if !seen.iter().any(|setting| setting == "message") {
            out.problems.push(
                Diagnostic::new(
                    &rule::CHANNEL_SETTINGS_INVALID,
                    format!("`{}` doesn't say what its messages are", symbol.name),
                )
                .at(name_span.clone(), "no `message:`")
                .reason(HOLDS)
                .next("Add `message: <Output>`, the type of each message sent to it"),
            );
        }
        // In an app with a `tenant:`, a channel for a whole tenant is keyed
        // by the tenant's `id` (chunk WS2b): a request has no tenant of its
        // own to say which tenant's stream a socket hears.
        if key.is_none()
            && sound_key
            && let Some(tenant) = &tenant
        {
            out.problems.push(
                Diagnostic::new(
                    &rule::CHANNEL_SETTINGS_INVALID,
                    format!("`{}` has no key, in an app with a `tenant:`", symbol.name),
                )
                .at(name_span.clone(), "no `key:`")
                .reason(format!(
                    "In an app with a `tenant:`, every channel has a key. A request has no tenant of its own, and a caller may belong to several `{tenant}` records, so a socket names the one it hears: a channel for a whole `{tenant}` is keyed by its `id`, and who may hear a key is who may read that `{tenant}`. {HOLDS}"
                ))
                .next(format!(
                    "Add `key: {tenant}.id`, and name the `{tenant}` in the socket's `subscribe:`"
                )),
            );
        }
        if out.problems.len() == before && sound_key {
            hearers(
                db,
                project,
                (&born, key.as_deref(), &name_span),
                root.channel(&born),
                &mut out.problems,
            );
        }
        let sound = out.problems.len() == before && message.is_some();
        out.channels.push(ChannelFacts {
            name: canonical,
            wire_name: wire_name.unwrap_or_else(|| born.clone()),
            born,
            path: symbol.path.clone(),
            index: symbol.index,
            name_span,
            key,
            message,
            ownership: symbol.ownership.clone(),
            description: crate::graph::text::doc(decl.syntax()),
            sound,
        });
    }
    out.channels.sort_by(|a, b| a.born.cmp(&b.born));
    out
}

/// Who may subscribe to the channel `born`, keyed by `key`'s `id` (area 9,
/// "Who may subscribe to a channel"): its key's record's readers, or
/// `line`, its line under `channels:`. A line naming what can't stand
/// there is `policy.binding_invalid`; a channel that lets nobody in is
/// `policy.channel_ungranted`.
fn hearers(
    db: &dyn Db,
    project: Project,
    (born, key, name_span): (&str, Option<&str>, &Span),
    line: Option<&crate::policy::ActionGrants>,
    out: &mut Vec<Diagnostic>,
) {
    use crate::policy::{ActionWho, Effect, Grant};
    let line_span = crate::policy::root_read(db, project)
        .places
        .iter()
        .find(|(listed, _)| listed == born)
        .map(|(_, span)| span.clone());
    let at = line_span.clone().unwrap_or_else(|| name_span.clone());
    let memberships = crate::policy::memberships(db, project);
    let ungranted = |why: String, next: &str| {
        Diagnostic::new(
            &rule::POLICY_CHANNEL_UNGRANTED,
            format!("Nobody may subscribe to `{born}`"),
        )
        .at(at.clone(), "lets nobody in")
        .reason(why)
        .next(next.to_string())
    };
    let Some(key) = key else {
        let Some(line) = line else {
            out.push(
                Diagnostic::new(
                    &rule::POLICY_CHANNEL_UNGRANTED,
                    format!("Nobody may subscribe to `{born}`"),
                )
                .at(name_span.clone(), "no key and no line")
                .reason("A channel without a key names no record whose readers may hear it, so who may subscribe is its line under `channels:` in `policy.jadpo`, and it has none.")
                .next(format!(
                    "Add `{born}: [Access.authenticated]`, or the roles that may hear it, under `channels:` in `policy.jadpo`"
                )),
            );
            return;
        };
        for who in &line.who {
            if let ActionWho::Field { entity, field, .. } = who {
                out.push(
                    Diagnostic::new(
                        &rule::POLICY_BINDING_INVALID,
                        format!("`{entity}.{field}` can't let anyone hear `{born}`"),
                    )
                    .at(at.clone(), "a record's field")
                    .reason(format!(
                        "`{born}` has no key, so no record of `{entity}` goes with a subscription for its field to name the caller."
                    ))
                    .next("Name a role held across the application, or `Access.authenticated`"),
                );
                return;
            }
        }
        if line.gate(&[], memberships) == crate::policy::LineGate::Nobody {
            out.push(ungranted(
                format!("`{born}`'s line under `channels:` names only the system or roles held in a record, and a channel without a key goes with no record, so no socket's caller is let in."),
                "Name `Access.authenticated`, or a role held across the application",
            ));
        }
        return;
    };
    let Some(entity) =
        crate::data::entity_model(db, project, crate::lookups::Name::new(db, key.to_string()))
            .clone()
    else {
        return;
    };
    let grants: Vec<Grant> = match line {
        Some(line) => {
            for who in &line.who {
                if let ActionWho::Field {
                    entity: owner,
                    field,
                    ..
                } = who
                    && owner != key
                {
                    out.push(
                        Diagnostic::new(
                            &rule::POLICY_BINDING_INVALID,
                            format!("`{owner}.{field}` can't let anyone hear `{born}`"),
                        )
                        .at(at.clone(), format!("not a field of `{key}`"))
                        .reason(format!(
                            "`{born}` is keyed by `{key}.id`, so a field its line names is one of the `{key}` the socket asks for, which points at the caller."
                        ))
                        .next(format!("Name a field of `{key}` that refers to the caller, a role or `Access`")),
                    );
                    return;
                }
            }
            line.on(&entity, memberships)
        }
        None => crate::policy::entity_policy(
            db,
            project,
            crate::lookups::Name::new(db, key.to_string()),
        )
        .as_ref()
        .map(|policy| policy.grants(Effect::Read).to_vec())
        .unwrap_or_default(),
    };
    let policies = crate::policy::Policies::new(db, project);
    let reached = policies.reaching(&grants);
    if reached.iter().all(|grant| matches!(grant, Grant::System)) {
        out.push(match line {
            Some(_) => ungranted(
                format!("`{born}`'s line under `channels:` replaces `{key}`'s `read:` grants for it, and names nobody a socket's caller can be."),
                "Name a field of the key's record that refers to the caller, a role or `Access.authenticated`",
            ),
            None => ungranted(
                format!("`{born}` lets in whoever may read the `{key}` its key names, and `{key}`'s `read:` grants nobody a socket's caller can be."),
                &format!("Grant `read:` on `{key}`, or list `{born}` under `channels:` in `policy.jadpo` with who may subscribe"),
            ),
        });
    }
}

/// The problems in the project's channels.
pub fn channel_problems(db: &dyn Db, project: Project) -> &[Diagnostic] {
    &analysis(db, project).problems
}

/// A channel named where a value's type goes.
pub(crate) fn not_a_type(name: &str, span: Span) -> Diagnostic {
    Diagnostic::new(
        &rule::TYPE_NOT_A_VALUE,
        format!("`{name}` is a channel, not a type of value"),
    )
    .at(span, "a channel")
    .reason(format!(
        "A channel carries messages to the WebSockets subscribed to it; it holds no value, so `{name}` is never the type of a field, a parameter or a variable. Its messages are of the type its `message:` names."
    ))
    .next("Use the channel's `message:` type here, or another type")
}

/// One channel's settings, as they are read.
struct Reading<'a, 'db> {
    path: &'a str,
    name: &'a str,
    lookup: &'a Lookup<'db>,
    out: &'a mut Vec<Diagnostic>,
}

impl Reading<'_, '_> {
    /// `key:`: an entity's `id`, giving the entity.
    fn key(&mut self, value: &jadpo_syntax::ast::Expr, span: Span) -> Option<String> {
        let written = tree::written(value.syntax());
        let ty = crate::types::looks_like_type(value)
            .then(|| self.lookup.resolve(&TypeRef::from_expr(value)));
        match ty {
            Some(Ty::Error) => None,
            Some(Ty::Field(owner, path))
                if path.len() == 1
                    && path[0] == "id"
                    && matches!(
                        self.lookup.def(&owner),
                        Some(crate::types::Def::Fields {
                            base: FieldsBase::Entity,
                            ..
                        })
                    ) =>
            {
                Some(owner)
            }
            _ => {
                self.out.push(
                    Diagnostic::new(
                        &rule::CHANNEL_SETTINGS_INVALID,
                        format!("`{}` is keyed by `{written}`, which isn't an entity's `id`", self.name),
                    )
                    .at(span, "not an entity's `id`")
                    .reason(format!(
                        "A channel's key is the `id` of an entity, so the right to hear a key is the right to read that record. {HOLDS}"
                    ))
                    .next("Key it by an entity's `id`, `key: <Entity>.id`, or leave `key:` out for one stream"),
                );
                None
            }
        }
    }

    /// `message:`: an `Output`.
    fn message(&mut self, value: &jadpo_syntax::ast::Expr, span: Span) -> Option<String> {
        let written = tree::written(value.syntax());
        let ty = crate::types::looks_like_type(value)
            .then(|| self.lookup.resolve(&TypeRef::from_expr(value)));
        match ty {
            Some(Ty::Error) => None,
            Some(Ty::Named(name)) if self.lookup.base(&name) == Some(FieldsBase::Output) => {
                Some(name)
            }
            _ => {
                self.out.push(
                    Diagnostic::new(
                        &rule::CHANNEL_SETTINGS_INVALID,
                        format!("`{}`'s messages are `{written}`, which isn't an `Output`", self.name),
                    )
                    .at(span, "not an `Output`")
                    .reason(format!(
                        "Each message is sent to the client as a route sends its output, so it is an `Output`, whose fields policy holds to what every subscriber may read. {HOLDS}"
                    ))
                    .next("Declare `type <Name> = Output { ... }` and name it in `message:`"),
                );
                None
            }
        }
    }

    /// `wire_name:`: text in quotes, of printable ASCII, other than the
    /// frames Jadpo sends itself.
    fn wire_name(&mut self, value: &jadpo_syntax::ast::Expr, span: Span) -> Option<String> {
        let problem = match Const::from_expr(value) {
            Const::Str(text) if text.is_empty() || text.len() > 100 => {
                "is empty or longer than 100 characters"
            }
            Const::Str(text) if !text.chars().all(|c| c.is_ascii_graphic()) => {
                "holds a space or a character outside printable ASCII"
            }
            Const::Str(text) if RESERVED_WIRE_NAMES.contains(&text.as_str()) => {
                "is one of the frames Jadpo sends itself"
            }
            Const::Str(text) => return Some(text),
            _ => "isn't text in quotes",
        };
        self.out.push(
            Diagnostic::new(
                &rule::CHANNEL_SETTINGS_INVALID,
                format!("`{}`'s `wire_name:` {problem}", self.name),
            )
            .at(span, "not a wire name")
            .reason(format!(
                "`wire_name:` is the `type` each message carries to the client, such as `\"sensors.reading\"`: 1 to 100 printable ASCII characters, never `reply`, `failure`, `ping` or `pong`, which a socket's own frames carry. {HOLDS}"
            ))
            .next("Write the wire name in quotes, or remove `wire_name:` to send the channel's domain and name"),
        );
        None
    }

    /// A setting a channel doesn't take.
    fn unknown(&mut self, written: &str, span: Span) {
        let fields = !SETTINGS.contains(&written);
        self.out.push(
            Diagnostic::new(
                &rule::CHANNEL_SETTINGS_INVALID,
                format!("`{}` can't hold `{written}:`", self.name),
            )
            .at(span, "not a channel's setting")
            .reason(format!(
                "{}{HOLDS}",
                if fields {
                    "A channel has no fields of its own: what each message holds is its `message:` type's. "
                } else {
                    ""
                }
            ))
            .next(format!(
                "Remove `{written}:`; a field each message carries belongs in the `message:` type"
            )),
        );
        let _ = self.path;
    }
}

/// The stores the actions that send to a channel send from (area 7,
/// "Where it runs"; chunk WS2): each keeps the messages too long for
/// `NOTIFY` in `jadpo_channel_messages`.
#[salsa::tracked(returns(ref))]
pub fn sending_stores(db: &dyn Db, project: Project) -> std::collections::BTreeSet<String> {
    let channels = analysis(db, project);
    if channels.channels.is_empty() {
        return std::collections::BTreeSet::new();
    }
    let lookup = crate::lookups::Lookup::new(db, project);
    let keys: std::collections::BTreeSet<jadpo_graph::Key> = channels
        .channels
        .iter()
        .filter_map(|facts| crate::graph::declaration_key(&lookup, &facts.name))
        .collect();
    crate::events::emitting(db, project)
        .iter()
        .filter(|(_, sent)| sent.iter().any(|key| keys.contains(key)))
        .filter_map(|(action, _)| crate::events::outbox_store(db, project, action))
        .collect()
}
