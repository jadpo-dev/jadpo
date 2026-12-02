//! A search engine's package mapping (area 11, "How a package provides a
//! capability"; area 16, "An engine instead of PostgreSQL"; chunk C4).
//!
//! `provides/search.jadpo` maps the capability's three operations onto the
//! package's own, as data:
//!
//! - `upsert:` keeps a record's words: its input gives the record's id
//!   (`record.id`) and its document (`record.document`, each searched
//!   field's text by the field's name, and its tenant's id);
//! - `remove:` takes a record out by its id, and `gone:` lists the
//!   operation's failures that say the engine held no such record, which
//!   count as removed;
//! - `find:` finds records by words: its input gives what was typed
//!   (`search.phrase`), the equality filters (`search.filters`, each
//!   field's name and the text it must equal), how many to find
//!   (`search.limit`) and how many of the best to pass over
//!   (`search.offset`); `hits:` names the list of what it found in the
//!   answer (`response.<field>...`), best first, and `id:` each one's id
//!   (`item.<field>...`).
//!
//! An input's value may also be a setting the package declares
//! (`settings.<name>`), a value written there, or a block giving the
//! fields of an object the operation takes. Whatever the engine's own
//! syntax needs (a filter written as text, a query's shape) is the
//! package's fields' `encode:` functions' job.

use std::collections::BTreeMap;

use jadpo_db::{Db, Folder, Ownership, Place, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr};

use crate::case::to_snake;
use crate::tree::{self, dotted, name_text, node_span};
use crate::types::{Const, Prim, Ty, TypeView, type_table};

/// The capability's operations a package maps.
pub const OPERATIONS: [&str; 3] = ["upsert", "remove", "find"];

/// The keys each operation's mapping takes.
const UPSERT_KEYS: [&str; 2] = ["call", "input"];
const REMOVE_KEYS: [&str; 3] = ["call", "input", "gone"];
const QUERY_KEYS: [&str; 4] = ["call", "input", "hits", "id"];

/// A value the capability gives a mapping, by where it is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Given {
    /// `record.id`: the record's id, as text.
    Id,
    /// `record.document`: each searched field's text by its name, and the
    /// tenant's id, a `Map<Text, Text?>`.
    Document,
    /// `search.phrase`: what was typed, as text.
    Phrase,
    /// `search.filters`: each equality filter's field by name and the text
    /// it must equal, a `Map<Text, Text>`.
    Filters,
    /// `search.limit`: how many records to find.
    Limit,
    /// `search.offset`: how many of the best to pass over.
    Offset,
}

impl Given {
    /// How a mapping writes it.
    pub fn written(self) -> &'static str {
        match self {
            Given::Id => "record.id",
            Given::Document => "record.document",
            Given::Phrase => "search.phrase",
            Given::Filters => "search.filters",
            Given::Limit => "search.limit",
            Given::Offset => "search.offset",
        }
    }

    fn of(first: &str, second: &str) -> Option<Given> {
        Some(match (first, second) {
            ("record", "id") => Given::Id,
            ("record", "document") => Given::Document,
            ("search", "phrase") => Given::Phrase,
            ("search", "filters") => Given::Filters,
            ("search", "limit") => Given::Limit,
            ("search", "offset") => Given::Offset,
            _ => return None,
        })
    }

    /// The operation whose input it may be given to.
    fn belongs(self, operation: &str) -> bool {
        match self {
            Given::Id => operation == "upsert" || operation == "remove",
            Given::Document => operation == "upsert",
            Given::Phrase | Given::Filters | Given::Limit | Given::Offset => operation == "find",
        }
    }

    /// What each operation must give its input somewhere.
    fn needed(operation: &str) -> &'static [Given] {
        match operation {
            "upsert" => &[Given::Id, Given::Document],
            "remove" => &[Given::Id],
            _ => &[Given::Phrase, Given::Filters, Given::Limit, Given::Offset],
        }
    }
}

/// A value a mapping gives an operation's input.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mapped {
    /// `settings.<name>`: the package's setting, which each connection
    /// gives.
    Setting(String),
    Text(String),
    Int(i64),
    Bool(bool),
    Given(Given),
    /// A block: an object of type `ty`, each of its fields by name.
    Object {
        ty: String,
        members: Vec<(String, Mapped)>,
    },
}

/// One of the capability's operations, as a package maps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MappedCall {
    /// `documents.search`.
    pub operation: String,
    /// Its input type's name, empty when it takes none.
    pub ty: String,
    /// Each member of its input, by its field's name.
    pub input: Vec<(String, Mapped)>,
}

/// A package's `provide search`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mapping {
    pub upsert: MappedCall,
    pub remove: MappedCall,
    /// The remove's failure codes that say the engine held no such record.
    pub gone: Vec<String>,
    pub query: MappedCall,
    /// Where the list of what the query found is in its answer, and each
    /// one's id, by field names.
    pub hits: Vec<String>,
    pub id: Vec<String>,
}

/// Every provider package's `provide search`, by its folder, and the
/// problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mappings {
    pub of: BTreeMap<String, Mapping>,
    /// The folders whose mapping doesn't read.
    pub broken: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

const REASON: &str = "`provide search` maps the capability's three operations onto the package's own, as data. `upsert:` gives its input the record's `record.id` and `record.document`, each searched field's text by its name; `remove:` gives it `record.id`, and `gone:` lists the failures that say the engine held no such record; `find:` gives it `search.phrase`, `search.filters`, `search.limit` and `search.offset`, and names where the records it found are in its answer (`hits: response.<field>`) and each one's id (`id: item.<field>`). An input's value may also be `settings.<name>`, a setting the package declares, a value written there, or a block giving an object's fields.";

/// Every provider package's `provides/search.jadpo`, read and checked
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
        if location.stem != "search" || location.test {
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

/// The mapping of the package connection `connection` names, when its
/// package provides `search`.
pub fn mapping_of<'db>(
    db: &'db dyn Db,
    project: Project,
    connection: &str,
) -> Option<&'db Mapping> {
    let connections = &crate::connections::package_connections(db, project).connections;
    let found = connections.iter().find(|known| known.name == connection)?;
    mappings(db, project).of.get(&found.folder)
}

struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    path: &'a str,
    folder: &'a str,
    /// The settings its package declares.
    settings: Vec<String>,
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
        let mut found: BTreeMap<String, ast::Member> = BTreeMap::new();
        for (key, member) in tree::members(decl.member_list()) {
            let written = name_text(&key).unwrap_or_default();
            if OPERATIONS.contains(&written.as_str()) {
                found.insert(written, member);
            } else {
                let next = match nearest(&written, OPERATIONS.iter().copied()) {
                    Some(near) => format!("Write `{near}:`"),
                    None => format!(
                        "Remove `{written}:`; `search` has `upsert:`, `remove:` and `find:`"
                    ),
                };
                self.invalid(
                    self.span(&key),
                    format!("`provide search` has no operation `{written}:`"),
                    "not one of `search`'s operations",
                    next,
                );
            }
        }
        let missing: Vec<&str> = OPERATIONS
            .iter()
            .copied()
            .filter(|operation| !found.contains_key(*operation))
            .collect();
        if !missing.is_empty() {
            let listed: Vec<String> = missing.iter().map(|name| format!("`{name}:`")).collect();
            self.invalid(
                head,
                format!(
                    "`provide search` doesn't map {}",
                    crate::and_list(&listed)
                ),
                "an operation not mapped",
                "Map `upsert:`, `remove:` and `find:`, each onto one of the package's operations; a package fills a capability whole".to_string(),
            );
            return None;
        }
        let upsert = found.get("upsert")?.clone();
        let remove = found.get("remove")?.clone();
        let query = found.get("find")?.clone();
        let (upsert, _, _) = self.call("upsert", &upsert, &UPSERT_KEYS)?;
        let (removed, remove_members, remove_op) = self.call("remove", &remove, &REMOVE_KEYS)?;
        let gone = match remove_members.get("gone") {
            Some(member) => self.gone(member, &remove_op)?,
            None => Vec::new(),
        };
        let (queried, members, operation) = self.call("find", &query, &QUERY_KEYS)?;
        let (Some(hits), Some(id)) = (members.get("hits"), members.get("id")) else {
            self.invalid(
                self.span(&query),
                "`find:` doesn't say where the records it found and their ids are".to_string(),
                "`hits:` or `id:` missing",
                "Add `hits: response.<field>`, the list of what it found, best first, and `id: item.<field>`, each one's id".to_string(),
            );
            return None;
        };
        let table = type_table(self.db, self.project);
        let (hits_path, item) = self.list_at(hits, &operation.output, table)?;
        let id_path = self.text_at(id, &item, table)?;
        Some(Mapping {
            upsert,
            remove: removed,
            gone,
            query: queried,
            hits: hits_path,
            id: id_path,
        })
    }

    /// One operation's mapping: its call and input, its other members by
    /// key, and the package's operation it calls.
    fn call(
        &mut self,
        name: &str,
        member: &ast::Member,
        keys: &[&str],
    ) -> Option<(
        MappedCall,
        BTreeMap<String, ast::Member>,
        crate::providers::Operation,
    )> {
        let Some(block) = member.block() else {
            self.invalid(
                self.span(member),
                format!("`{name}:` isn't a block"),
                "not a block",
                "Write `{ call: <resource>.<operation>  input: { } }`".to_string(),
            );
            return None;
        };
        let mut members = BTreeMap::new();
        for (key, inner) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            if !keys.contains(&written.as_str()) {
                let listed: Vec<String> = keys.iter().map(|key| format!("`{key}:`")).collect();
                self.invalid(
                    self.span(&key),
                    format!("`{name}:` has no key `{written}:`"),
                    "not a mapping key",
                    format!(
                        "Remove `{written}:`; `{name}:` takes {}",
                        crate::and_list(&listed)
                    ),
                );
                return None;
            }
            members.insert(written, inner);
        }
        let Some(call) = members.get("call") else {
            self.invalid(
                self.span(member),
                format!("`{name}:` doesn't give `call:`"),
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
            .and_then(|(resource, op)| operations.find(self.folder, resource, op))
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
                    .map_or_else(|| self.span(call), |value| self.span(&value)),
                format!("`{written}` isn't one of the package's operations"),
                "no such operation",
                next,
            );
            return None;
        };
        if operation.decode.is_some() {
            self.invalid(
                self.span(call),
                format!("`{written}`'s answer is read by the package's own `decode:`"),
                "read by a function",
                "Map an operation whose output is read by its types".to_string(),
            );
            return None;
        }
        let input_ty = operation.input.as_ref().map(|(ty, _)| ty.clone());
        let ty_name = match input_ty.as_ref().map(Ty::strip_nullable) {
            Some(Ty::Named(named)) => named.clone(),
            _ => String::new(),
        };
        let mut given = Vec::new();
        let input = match (members.get("input"), input_ty) {
            (Some(input), Some(ty)) => self.object(name, &written, input, &ty, &mut given)?,
            (None, None) => Vec::new(),
            (Some(input), None) => {
                self.invalid(
                    self.span(input),
                    format!("`{written}` takes no input"),
                    "no input to map",
                    "Remove `input:`".to_string(),
                );
                return None;
            }
            (None, Some(_)) => {
                self.invalid(
                    self.span(member),
                    format!("`{name}:` doesn't map `{written}`'s input"),
                    "no `input:`",
                    "Add `input: { }`, giving each of its fields".to_string(),
                );
                return None;
            }
        };
        for needed in Given::needed(name) {
            if !given.contains(needed) {
                self.invalid(
                    self.span(member),
                    format!("`{name}:` doesn't give `{}`", needed.written()),
                    "a part of the capability not sent",
                    format!(
                        "Give `{}` to the field of `{written}`'s input that takes it",
                        needed.written()
                    ),
                );
                return None;
            }
        }
        Some((
            MappedCall {
                operation: written,
                ty: ty_name,
                input,
            },
            members,
            operation,
        ))
    }

    /// A block giving the fields of an object of type `ty`: each field it
    /// gives by name, every field that isn't optional given.
    fn object(
        &mut self,
        operation: &str,
        call: &str,
        member: &ast::Member,
        ty: &Ty,
        given: &mut Vec<Given>,
    ) -> Option<Vec<(String, Mapped)>> {
        let table = type_table(self.db, self.project);
        let name = match ty.strip_nullable() {
            Ty::Named(name) => name.clone(),
            _ => {
                self.invalid(
                    self.span(member),
                    format!("`{}` isn't an object a block can give", ty),
                    "not an object",
                    "Give a value, not a block".to_string(),
                );
                return None;
            }
        };
        let fields = table.fields(&name).map(<[_]>::to_vec).unwrap_or_default();
        let written: Vec<(ast::Name, ast::Member)> = tree::members(member.block());
        let mut out = Vec::new();
        for (key, value) in &written {
            let field_name = name_text(key).unwrap_or_default();
            let Some(field) = fields.iter().find(|field| field.name == field_name) else {
                let next = match nearest(&field_name, fields.iter().map(|f| f.name.as_str())) {
                    Some(near) => format!("Write `{near}:`"),
                    None => format!("Map only the fields of `{name}`"),
                };
                self.invalid(
                    self.span(key),
                    format!("`{name}`, which `{call}` takes, has no field `{field_name}`"),
                    "not one of its fields",
                    next,
                );
                return None;
            };
            let mapped = if value.block().is_some() {
                let inner = self.object(operation, call, value, &field.declared, given)?;
                let ty_name = match field.declared.strip_nullable() {
                    Ty::Named(inner_name) => inner_name.clone(),
                    _ => String::new(),
                };
                Mapped::Object {
                    ty: ty_name,
                    members: inner,
                }
            } else {
                self.value(operation, value, &field.declared, table, given)?
            };
            out.push((field_name, mapped));
        }
        for field in &fields {
            let written = written
                .iter()
                .any(|(key, _)| name_text(key).as_deref() == Some(field.name.as_str()));
            if !written && !matches!(field.declared, Ty::Nullable(_)) && !field.optional {
                self.invalid(
                    self.span(member),
                    format!("`{name}`'s field `{}` isn't given", field.name),
                    "a required field left out",
                    format!("Add `{}:`", field.name),
                );
                return None;
            }
        }
        Some(out)
    }

    /// One field's value: a part of the capability, a setting, or a value
    /// written out, each of a type the field takes.
    fn value(
        &mut self,
        operation: &str,
        member: &ast::Member,
        field: &Ty,
        table: &dyn TypeView,
        given: &mut Vec<Given>,
    ) -> Option<Mapped> {
        let value = member.value()?;
        if let Some((first, rest)) = dotted(&value) {
            let first = tree::name_ref_text(&first).unwrap_or_default();
            let rest: Vec<String> = rest.iter().filter_map(tree::name_ref_text).collect();
            if let ("settings", [name]) = (first.as_str(), rest.as_slice())
                && self.settings.contains(name)
            {
                return Some(Mapped::Setting(name.clone()));
            }
            let part = match rest.as_slice() {
                [second] => Given::of(&first, second),
                _ => None,
            };
            let Some(part) = part.filter(|part| part.belongs(operation)) else {
                self.invalid(
                    self.span(&value),
                    format!(
                        "`{}` isn't something `{operation}:` can give",
                        tree::written(value.syntax())
                    ),
                    "not mapped data",
                    format!(
                        "Give {}, `settings.<name>` or a value",
                        crate::and_list(
                            &Given::needed(operation)
                                .iter()
                                .map(|part| format!("`{}`", part.written()))
                                .collect::<Vec<_>>()
                        )
                    ),
                );
                return None;
            };
            if given.contains(&part) {
                self.invalid(
                    self.span(&value),
                    format!("`{}` is given twice", part.written()),
                    "again",
                    "Give it to one field".to_string(),
                );
                return None;
            }
            if !self.fits(part, field, table) {
                self.invalid(
                    self.span(&value),
                    format!("`{}` doesn't fit a field of type `{field}`", part.written()),
                    "the wrong type",
                    format!(
                        "Give `{}` to a field of type {}",
                        part.written(),
                        wanted(part)
                    ),
                );
                return None;
            }
            given.push(part);
            return Some(Mapped::Given(part));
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
                    "Give a part of the capability, `settings.<name>`, or text, a whole number or `true`".to_string(),
                );
                None
            }
        }
    }

    /// Whether a field of type `field` takes `part`.
    fn fits(&self, part: Given, field: &Ty, table: &dyn TypeView) -> bool {
        let field = field.strip_nullable();
        let text = |ty: &Ty| table.base_prim(ty.strip_nullable()) == Some(Prim::Text);
        match part {
            Given::Id | Given::Phrase => text(field),
            Given::Limit | Given::Offset => table.base_prim(field) == Some(Prim::Int),
            Given::Document | Given::Filters => {
                as_map(field, table).is_some_and(|(key, value)| text(&key) && text(&value))
            }
        }
    }

    /// `gone: [<code>, ...]`: failures of the remove's operation.
    fn gone(
        &mut self,
        member: &ast::Member,
        operation: &crate::providers::Operation,
    ) -> Option<Vec<String>> {
        let codes: Vec<String> = operation
            .failures
            .iter()
            .map(|failure| to_snake(failure.rsplit('.').next().unwrap_or(failure)))
            .collect();
        let name = operation.full_name();
        let items: Vec<Expr> = match member.value() {
            Some(Expr::ListExpr(list)) => list.exprs().collect(),
            _ => {
                self.invalid(
                    self.span(member),
                    "`gone:` isn't a list of failures".to_string(),
                    "not a list",
                    "Write `gone: [not_found]`, the codes of the failures that say the engine held no such record".to_string(),
                );
                return None;
            }
        };
        let mut out = Vec::new();
        for item in items {
            let code = tree::written(item.syntax());
            if !codes.contains(&code) {
                let next = match nearest(&code, codes.iter().map(String::as_str)) {
                    Some(near) => format!("Write `{near}`"),
                    None => {
                        format!("Remove `{code}`; `{name}` answers with no failure of that code")
                    }
                };
                self.invalid(
                    self.span(&item),
                    format!("`{name}` has no failure `{code}`"),
                    "not one of its failures",
                    next,
                );
                return None;
            }
            out.push(code);
        }
        Some(out)
    }

    /// `response.<field>...`: a list in the query's answer, with its
    /// item's type.
    fn list_at(
        &mut self,
        member: &ast::Member,
        output: &Ty,
        table: &dyn TypeView,
    ) -> Option<(Vec<String>, Ty)> {
        let (path, ty) = self.walk(member, "response", output, table)?;
        match ty.strip_nullable() {
            Ty::List(item) => Some((path, (**item).clone())),
            _ => {
                self.invalid(
                    self.span(member),
                    "`hits:` isn't a list in the answer".to_string(),
                    "not a list",
                    "Name the answer's list of what was found, `response.<field>`".to_string(),
                );
                None
            }
        }
    }

    /// `item.<field>...`: text in each hit.
    fn text_at(
        &mut self,
        member: &ast::Member,
        item: &Ty,
        table: &dyn TypeView,
    ) -> Option<Vec<String>> {
        let (path, ty) = self.walk(member, "item", item, table)?;
        if table.base_prim(ty.strip_nullable()) == Some(Prim::Text) {
            return Some(path);
        }
        self.invalid(
            self.span(member),
            "`id:` isn't text".to_string(),
            "not text",
            "Name the text field of each hit that holds the record's id".to_string(),
        );
        None
    }

    /// The fields `<root>.<a>.<b>` names, from type `ty`, and the type at
    /// its end.
    fn walk(
        &mut self,
        member: &ast::Member,
        root: &str,
        ty: &Ty,
        table: &dyn TypeView,
    ) -> Option<(Vec<String>, Ty)> {
        let value = member.value()?;
        let parts = dotted(&value).map(|(first, rest)| {
            std::iter::once(first)
                .chain(rest)
                .filter_map(|part| tree::name_ref_text(&part))
                .collect::<Vec<_>>()
        });
        let Some(parts) = parts
            .filter(|parts| parts.first().map(String::as_str) == Some(root) && parts.len() > 1)
        else {
            self.invalid(
                self.span(&value),
                format!(
                    "`{}` isn't a place in `{root}`",
                    tree::written(value.syntax())
                ),
                "not a place",
                format!("Write `{root}.<field>`"),
            );
            return None;
        };
        let mut at = ty.clone();
        for name in &parts[1..] {
            let host = match at.strip_nullable() {
                Ty::Named(host) => Some(host.clone()),
                _ => None,
            };
            let field = host.as_ref().and_then(|host| {
                table
                    .fields(host)
                    .and_then(|fields| fields.iter().find(|field| field.name == *name).cloned())
            });
            let Some(field) = field else {
                self.invalid(
                    self.span(&value),
                    format!("`{}` has no field `{name}`", tree::written(value.syntax())),
                    "no such field",
                    format!("Name a field of `{root}`"),
                );
                return None;
            };
            at = field.declared.clone();
        }
        Some((parts[1..].to_vec(), at))
    }
}

/// The key and value types of `ty` when it is a map, written so or named
/// as a refinement of one.
fn as_map(ty: &Ty, table: &dyn TypeView) -> Option<(Ty, Ty)> {
    let mut at = ty.strip_nullable().clone();
    for _ in 0..16 {
        match at {
            Ty::Map(key, value) => return Some((*key, *value)),
            Ty::Named(name) => match table.def(&name) {
                Some(crate::types::Def::Scalar { parent, .. }) => at = parent.clone(),
                _ => return None,
            },
            _ => return None,
        }
    }
    None
}

/// The type a field must be to take `part`, as a sentence says it.
fn wanted(part: Given) -> &'static str {
    match part {
        Given::Id | Given::Phrase => "built on `Text`",
        Given::Limit | Given::Offset => "built on `Int`",
        Given::Document => "`Map<Text, Text?>`",
        Given::Filters => "`Map<Text, Text>`",
    }
}
