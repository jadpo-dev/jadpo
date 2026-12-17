//! A package's `provide publishing` (area 11, "How a package provides a
//! capability"; area 12, "Publishing events outward"; chunk J5b).
//!
//! A package fills `publishing` with `provides/publishing.jadpo`, `provide
//! publishing { publish: { call: input: } }`, mapping the capability's one
//! operation onto one of its own as data ([`mappings`]). Each field of the
//! operation's input is given a part of the event (`event.id`, its id;
//! `event.type`, the type it is named by outside; `event.message`, the
//! message a queue is sent, its id, type and payload with the trace
//! context), a setting the package declares (`settings.<name>`), a value
//! written there, or a nested block: an object's fields, or the fields of
//! the one item of a list of objects, since each delivery publishes one
//! event, as Pub/Sub's `messages: [...]` takes it. `event.message` goes to
//! a text field as its JSON, or to a `Bytes` field as that JSON's bytes,
//! which the wire carries in Base64; `event.id` and `event.type` go to
//! text fields. `event.message` is sent somewhere, or the event would
//! never leave. Every required field is mapped.

use std::collections::BTreeMap;

use jadpo_db::{Db, Folder, Ownership, Place, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::tree::{self, dotted, name_text, node_span};
use crate::types::{Const, FieldDef, Prim, Ty, TypeView, type_table};

/// The parts of a published event a field may be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// `event.id`: the event's id, the same on every attempt.
    Id,
    /// `event.type`: the type it is named by outside.
    Type,
    /// `event.message`: what a queue is sent for it.
    Message,
}

impl Part {
    pub fn word(self) -> &'static str {
        match self {
            Part::Id => "id",
            Part::Type => "type",
            Part::Message => "message",
        }
    }
}

/// How a part is sent: as text, or as its UTF-8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Text,
    Bytes,
}

/// A value a mapping gives one field of the operation's input.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mapped {
    Event(Part, Form),
    /// `settings.<name>`: the package's setting, which each connection
    /// gives.
    Setting(String),
    Text(String),
    Int(i64),
    Bool(bool),
    /// An object's fields, by their wire names.
    Object(Vec<(String, Mapped)>),
    /// The one item of a list of objects, its fields by their wire names.
    One(Vec<(String, Mapped)>),
}

/// A package's `provide publishing`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mapping {
    /// `messages.send_message`.
    pub operation: String,
    /// Each field of its input, by its spelling on the wire.
    pub input: Vec<(String, Mapped)>,
}

/// Every provider package's `provide publishing`, by its folder, and the
/// problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mappings {
    pub of: BTreeMap<String, Mapping>,
    /// The folders whose mapping doesn't read.
    pub broken: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

const REASON: &str = "`provide publishing` maps the capability's one operation onto the package's own, as data: `publish:` calls an operation with its `input:`, each field given `event.id`, `event.type` or `event.message`, `settings.<name>`, a setting the package declares, a value written there, or a nested block for an object or the one item of a list of objects. `event.message`, what a queue is sent for the event, goes to a text field, or to a `Bytes` field as its bytes.";

const EVENT_NEXT: &str = "Give `event.id`, `event.type`, `event.message`, `settings.<name>`, or text, a whole number or `true`";

/// Every provider package's `provides/publishing.jadpo`, read and checked
/// against its operations and settings.
#[salsa::tracked(returns(ref))]
pub fn mappings(db: &dyn Db, project: Project) -> Mappings {
    let mut out = Mappings::default();
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        let (Ownership::Package(home), Place::Folder(Folder::Provides)) =
            (&location.ownership, &location.place)
        else {
            continue;
        };
        if location.stem != "publishing" || location.test {
            continue;
        }
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let path = file.path(db).clone();
        let Some(decl) = source.decls().find_map(|decl| match decl {
            Decl::ProvideDecl(decl) => Some(decl),
            _ => None,
        }) else {
            continue;
        };
        let before = out.problems.len();
        let mut reader = Reader {
            db,
            project,
            path: &path,
            folder: &home.folder,
            settings: crate::connections::reach(db, project, home)
                .map(|reach| {
                    reach
                        .settings
                        .iter()
                        .map(|(name, _)| name.clone())
                        .collect()
                })
                .unwrap_or_default(),
            message: false,
            out: &mut out.problems,
        };
        match reader.mapping(&decl) {
            Some(mapping) if out.problems.len() == before => {
                out.of.insert(home.folder.clone(), mapping);
            }
            _ => out.broken.push(home.folder.clone()),
        }
    }
    out
}

struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    path: &'a str,
    folder: &'a str,
    /// The settings its package declares.
    settings: Vec<String>,
    /// Whether `event.message` was given somewhere.
    message: bool,
    out: &'a mut Vec<Diagnostic>,
}

impl Reader<'_> {
    fn invalid(&mut self, span: Span, message: String, label: &str, next: String) {
        self.out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, message)
                .at(span, label.to_string())
                .reason(REASON)
                .next(next),
        );
    }

    fn span(&self, node: &impl AstNode) -> Span {
        node_span(self.path, node.syntax())
    }

    fn mapping(&mut self, decl: &ast::ProvideDecl) -> Option<Mapping> {
        let head = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let mut publish = None;
        for (key, member) in tree::members(decl.member_list()) {
            let written = name_text(&key).unwrap_or_default();
            if written == "publish" {
                publish = Some(member);
                continue;
            }
            self.invalid(
                self.span(&key),
                format!("`provide publishing` has no operation `{written}:`"),
                "not one of `publishing`'s operations",
                format!("Remove `{written}:`; `publishing` has `publish:`"),
            );
            return None;
        }
        let Some(publish) = publish else {
            self.invalid(
                head,
                "`provide publishing` doesn't map `publish:`".to_string(),
                "an operation not mapped",
                "Map `publish:` onto one of the package's operations".to_string(),
            );
            return None;
        };
        let Some(block) = publish.block() else {
            self.invalid(
                self.span(&publish),
                "`publish:` isn't a block".to_string(),
                "not a block",
                "Write `publish: { call: <resource>.<operation>  input: { } }`".to_string(),
            );
            return None;
        };
        let mut call = None;
        let mut input = None;
        for (key, member) in tree::members(Some(block)) {
            match name_text(&key).unwrap_or_default().as_str() {
                "call" => call = Some(member),
                "input" => input = Some(member),
                other => {
                    self.invalid(
                        self.span(&key),
                        format!("An operation's mapping has no key `{other}:`"),
                        "not a mapping key",
                        format!("Remove `{other}:`; `publish:` takes `call:` and `input:`"),
                    );
                    return None;
                }
            }
        }
        let Some(call) = call else {
            self.invalid(
                self.span(&publish),
                "An operation's mapping doesn't give `call:`".to_string(),
                "no `call:`",
                "Add `call: <resource>.<operation>`, one of the package's operations".to_string(),
            );
            return None;
        };
        let written = call
            .value()
            .map(|value| tree::written(value.syntax()))
            .unwrap_or_default();
        let operations = crate::providers::operations(self.db, self.project);
        let found = written
            .split_once('.')
            .and_then(|(resource, name)| operations.find(self.folder, resource, name))
            .cloned();
        let Some(operation) = found else {
            let known: Vec<String> = operations
                .of(self.folder)
                .map(crate::providers::Operation::full_name)
                .collect();
            let next = match nearest(&written, known.iter().map(String::as_str)) {
                Some(near) => format!("Call `{near}`"),
                None => {
                    "Call one of the package's operations, `<resource>.<operation>`".to_string()
                }
            };
            self.invalid(
                call.value()
                    .map_or_else(|| self.span(&call), |value| self.span(&value)),
                format!("`{written}` isn't one of the package's operations"),
                "no such operation",
                next,
            );
            return None;
        };
        let table = type_table(self.db, self.project);
        let fields = match &operation.input {
            Some((Ty::Named(name), _)) => table.fields(name).map(<[_]>::to_vec).unwrap_or_default(),
            _ => Vec::new(),
        };
        let given = input.as_ref().map(|member| member.block());
        let mapped = self.object(&written, &fields, given.flatten(), &publish, table)?;
        if !self.message {
            self.invalid(
                self.span(&publish),
                "`provide publishing` never sends `event.message`".to_string(),
                "the event left out",
                "Map `event.message` to the field the provider takes a message's body in"
                    .to_string(),
            );
            return None;
        }
        Some(Mapping {
            operation: written,
            input: mapped,
        })
    }

    /// The fields of an object given in `block`, each checked against
    /// `fields`, every required one given.
    fn object(
        &mut self,
        operation: &str,
        fields: &[FieldDef],
        block: Option<ast::MemberList>,
        at: &ast::Member,
        table: &dyn TypeView,
    ) -> Option<Vec<(String, Mapped)>> {
        let given = tree::members(block);
        let mut out = Vec::new();
        for (key, value) in &given {
            let name = name_text(key).unwrap_or_default();
            let Some(field) = fields.iter().find(|field| field.name == name) else {
                self.invalid(
                    self.span(key),
                    format!("`{operation}`'s input has no field `{name}`"),
                    "not an input field",
                    format!("Map only the fields of `{operation}`'s input"),
                );
                return None;
            };
            let mapped = self.field(operation, field, value, table)?;
            out.push((field.wire_name.clone().unwrap_or(name), mapped));
        }
        for field in fields {
            let given = given
                .iter()
                .any(|(key, _)| name_text(key).as_deref() == Some(field.name.as_str()));
            if !given && !matches!(field.declared, Ty::Nullable(_)) && !field.optional {
                self.invalid(
                    self.span(at),
                    format!("`{operation}`'s input field `{}` isn't mapped", field.name),
                    "a required field left out",
                    format!("Add `{}:` to its block", field.name),
                );
                return None;
            }
        }
        Some(out)
    }

    /// What one field is given.
    fn field(
        &mut self,
        operation: &str,
        field: &FieldDef,
        member: &ast::Member,
        table: &dyn TypeView,
    ) -> Option<Mapped> {
        if let Some(block) = member.block() {
            let structure = table.structure(&field.declared);
            let (inner, list) = match &structure {
                Ty::List(item) => (table.structure(item), true),
                other => (other.clone(), false),
            };
            let fields = match &inner {
                Ty::Named(name) => table.fields(name).map(<[_]>::to_vec),
                _ => None,
            };
            let Some(fields) = fields else {
                self.invalid(
                    self.span(member),
                    format!("`{}` isn't an object", field.name),
                    "a block for a value",
                    format!("Give `{}:` a value, not a block", field.name),
                );
                return None;
            };
            let given = self.object(operation, &fields, Some(block), member, table)?;
            return Some(if list {
                Mapped::One(given)
            } else {
                Mapped::Object(given)
            });
        }
        let value = member.value()?;
        if let Some((first, rest)) = dotted(&value) {
            let first = tree::name_ref_text(&first).unwrap_or_default();
            let rest: Vec<String> = rest.iter().filter_map(tree::name_ref_text).collect();
            let part = match (first.as_str(), rest.as_slice()) {
                ("settings", [name]) if self.settings.contains(name) => {
                    return Some(Mapped::Setting(name.clone()));
                }
                ("event", [name]) if name == "id" => Some(Part::Id),
                ("event", [name]) if name == "type" => Some(Part::Type),
                ("event", [name]) if name == "message" => Some(Part::Message),
                _ => None,
            };
            let Some(part) = part else {
                self.invalid(
                    self.span(&value),
                    format!(
                        "`{}` isn't a value a mapping can give",
                        tree::written(value.syntax())
                    ),
                    "not mapped data",
                    EVENT_NEXT.to_string(),
                );
                return None;
            };
            let form = match table.base_prim(&field.declared) {
                Some(Prim::Text) => Some(Form::Text),
                Some(Prim::Bytes) if part == Part::Message => Some(Form::Bytes),
                _ => None,
            };
            let Some(form) = form else {
                let next = if part == Part::Message {
                    "Map `event.message` to a `Text` or `Bytes` field"
                } else {
                    "Map it to a `Text` field"
                };
                self.invalid(
                    self.span(&value),
                    format!("`{}` can't hold `event.{}`", field.name, part.word()),
                    "not text",
                    next.to_string(),
                );
                return None;
            };
            if part == Part::Message {
                self.message = true;
            }
            return Some(Mapped::Event(part, form));
        }
        match Const::from_expr(&value) {
            Const::Str(text) => Some(Mapped::Text(text)),
            Const::Bool(flag) => Some(Mapped::Bool(flag)),
            Const::Number {
                value: number,
                decimal: false,
            } if number.scale == 0 => i64::try_from(number.mantissa).ok().map(Mapped::Int),
            _ => {
                self.invalid(
                    self.span(&value),
                    format!(
                        "`{}` isn't a value a mapping can give",
                        tree::written(value.syntax())
                    ),
                    "not mapped data",
                    EVENT_NEXT.to_string(),
                );
                None
            }
        }
    }
}
