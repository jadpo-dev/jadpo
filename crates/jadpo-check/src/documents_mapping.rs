//! A PDF-rendering package's mapping (area 11, "How a package provides a
//! capability"; area 16, "Documents"; chunk C6b).
//!
//! `provides/documents.jadpo` maps the capability's one operation onto
//! the package's own, as data:
//!
//! ```text
//! provide documents {
//!     pdf: {
//!         call: pdfs.render
//!         input: {
//!             html: document.html
//!             paper: settings.paper
//!         }
//!         pdf: response.pdf
//!     }
//! }
//! ```
//!
//! - `call:` names an operation that may be sent again as it is (`changes:
//!   false`, or `idempotent: true`): a render changes nothing at the
//!   provider, so a call that timed out is tried again, and `timed_out` is
//!   one `documents.pdf` can end in;
//! - its `input:` gives the HTML `documents.html` gives
//!   (`document.html`), and may give a setting the package declares
//!   (`settings.<name>`), a value written there, or a block giving the
//!   fields of an object the operation takes;
//! - `pdf:` names the `Bytes` field of the answer that holds the PDF
//!   (`response.<field>...`), sent as Base64 in its JSON, as Jadpo's
//!   contract writes `Bytes`; or, for an operation that reads its whole
//!   answer as `Bytes`, the answer itself (`response`), as Gotenberg
//!   answers with the PDF (chunk C6c). `document.html` given to a `Bytes`
//!   field, as a file part, is its UTF-8.

use std::collections::BTreeMap;

use jadpo_db::{Db, Folder, Ownership, Place, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::tree::{self, dotted, name_text, node_span};
use crate::types::{Const, Prim, Ty, TypeView, type_table};

/// The capability's one operation.
pub const OPERATION: &str = "pdf";

/// What `pdf:` holds.
const KEYS: [&str; 3] = ["call", "input", "pdf"];

/// What the capability gives the mapping's input.
pub const HTML: &str = "document.html";

/// A value a mapping gives the operation's input.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mapped {
    /// `settings.<name>`: the package's setting, which each connection
    /// gives.
    Setting(String),
    Text(String),
    Int(i64),
    Bool(bool),
    /// `document.html`.
    Html,
    /// `document.html` given to a `Bytes` field: its UTF-8 (chunk C6c).
    HtmlBytes,
    /// A block: an object of type `ty`, each of its fields by name.
    Object {
        ty: String,
        members: Vec<(String, Mapped)>,
    },
}

/// A package's `provide documents`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mapping {
    /// `pdfs.render`.
    pub operation: String,
    /// Its input type's name.
    pub ty: String,
    /// Each member of its input, by its field's name.
    pub input: Vec<(String, Mapped)>,
    /// Where the PDF's bytes are in the answer, by field names: none for
    /// an answer read whole.
    pub pdf: Vec<String>,
}

/// Every provider package's `provide documents`, by its folder, and the
/// problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mappings {
    pub of: BTreeMap<String, Mapping>,
    /// The folders whose mapping doesn't read.
    pub broken: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

const REASON: &str = "`provide documents` maps the capability's one operation, `pdf:`, onto one of the package's own, as data: `call:` names an operation that changes nothing, its `input:` gives the HTML as `document.html`, and `pdf: response.<field>` names the `Bytes` field of the answer holding the PDF, or `pdf: response` an answer that is the PDF itself, read whole as `Bytes`. An input's value may also be `settings.<name>`, a setting the package declares, a value written there, or a block giving an object's fields.";

/// Every provider package's `provides/documents.jadpo`, read and checked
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
        if location.stem != jadpo_std::documents::CAPABILITY || location.test {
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
/// package provides `documents`.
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
        let mut found: Option<ast::Member> = None;
        for (key, member) in tree::members(decl.member_list()) {
            let written = name_text(&key).unwrap_or_default();
            if written == OPERATION {
                found = Some(member);
            } else {
                let next = match nearest(&written, [OPERATION]) {
                    Some(near) => format!("Write `{near}:`"),
                    None => format!("Remove `{written}:`; `documents` has one operation, `pdf:`"),
                };
                self.invalid(
                    self.span(&key),
                    format!("`provide documents` has no operation `{written}:`"),
                    "not one of `documents`'s operations",
                    next,
                );
            }
        }
        let Some(member) = found else {
            self.invalid(
                head,
                "`provide documents` doesn't map `pdf:`".to_string(),
                "an operation not mapped",
                "Map `pdf:` onto the package's operation that turns HTML into a PDF".to_string(),
            );
            return None;
        };
        let Some(block) = member.block() else {
            self.invalid(
                self.span(&member),
                "`pdf:` isn't a block".to_string(),
                "not a block",
                "Write `{ call: <resource>.<operation>  input: { }  pdf: response.<field> }`"
                    .to_string(),
            );
            return None;
        };
        let mut members: BTreeMap<String, ast::Member> = BTreeMap::new();
        for (key, inner) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            if !KEYS.contains(&written.as_str()) {
                let next = match nearest(&written, KEYS.iter().copied()) {
                    Some(near) => format!("Write `{near}:`"),
                    None => {
                        format!("Remove `{written}:`; `pdf:` takes `call:`, `input:` and `pdf:`")
                    }
                };
                self.invalid(
                    self.span(&key),
                    format!("`pdf:` has no key `{written}:`"),
                    "not a mapping key",
                    next,
                );
                return None;
            }
            members.insert(written, inner);
        }
        let Some(call) = members.get("call") else {
            self.invalid(
                self.span(&member),
                "`pdf:` doesn't give `call:`".to_string(),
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
        let operation = written
            .split_once('.')
            .and_then(|(resource, op)| operations.find(self.folder, resource, op))
            .cloned();
        let call_span = call
            .value()
            .map_or_else(|| self.span(call), |value| self.span(&value));
        let Some(operation) = operation else {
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
                call_span,
                format!("`{written}` isn't one of the package's operations"),
                "no such operation",
                next,
            );
            return None;
        };
        if operation.decode.is_some() {
            self.invalid(
                call_span,
                format!("`{written}`'s answer is read by the package's own `decode:`"),
                "read by a function",
                "Map an operation whose output is read by its types".to_string(),
            );
            return None;
        }
        if !operation.safe_to_repeat() {
            self.invalid(
                call_span,
                format!("`{written}` changes something at the provider"),
                "`changes: true`",
                format!(
                    "Give `{written}` `changes: false`, since rendering a PDF changes nothing, or `idempotent: true` if the provider says it may be sent again"
                ),
            );
            return None;
        }
        let input_ty = operation.input.as_ref().map(|(ty, _)| ty.clone());
        let ty_name = match input_ty.as_ref().map(Ty::strip_nullable) {
            Some(Ty::Named(named)) => named.clone(),
            _ => String::new(),
        };
        let mut html = false;
        let input = match (members.get("input"), input_ty) {
            (Some(input), Some(ty)) => self.object(&written, input, &ty, &mut html)?,
            (None, None) => Vec::new(),
            (Some(input), None) => {
                self.invalid(
                    self.span(input),
                    format!("`{written}` takes no input"),
                    "no input to map",
                    "Map an operation that takes the HTML in its input".to_string(),
                );
                return None;
            }
            (None, Some(_)) => {
                self.invalid(
                    self.span(&member),
                    format!("`pdf:` doesn't map `{written}`'s input"),
                    "no `input:`",
                    "Add `input: { }`, giving each of its fields, the HTML as `document.html`"
                        .to_string(),
                );
                return None;
            }
        };
        if !html {
            self.invalid(
                self.span(&member),
                format!("`pdf:` doesn't give `{HTML}`"),
                "the HTML not sent",
                format!("Give `{HTML}` to the field of `{written}`'s input that takes the HTML"),
            );
            return None;
        }
        let Some(pdf) = members.get("pdf") else {
            self.invalid(
                self.span(&member),
                "`pdf:` doesn't say where the PDF is in the answer".to_string(),
                "no `pdf:`",
                "Add `pdf: response.<field>`, the `Bytes` field holding the PDF".to_string(),
            );
            return None;
        };
        let table = type_table(self.db, self.project);
        let (path, ty) = self.walk(pdf, &operation.output, table)?;
        if table.base_prim(ty.strip_nullable()) != Some(Prim::Bytes)
            || matches!(ty, Ty::Nullable(_))
        {
            let place = std::iter::once("response")
                .chain(path.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(".");
            self.invalid(
                self.span(pdf),
                format!("`{place}` isn't `Bytes`"),
                "not the PDF's bytes",
                "Name the answer's `Bytes` field that holds the PDF, or `response` for an operation whose `output:` is `Bytes`".to_string(),
            );
            return None;
        }
        Some(Mapping {
            operation: written,
            ty: ty_name,
            input,
            pdf: path,
        })
    }

    /// A block giving the fields of an object of type `ty`: each field it
    /// gives by name, every field that isn't optional given.
    fn object(
        &mut self,
        call: &str,
        member: &ast::Member,
        ty: &Ty,
        html: &mut bool,
    ) -> Option<Vec<(String, Mapped)>> {
        let table = type_table(self.db, self.project);
        let name = match ty.strip_nullable() {
            Ty::Named(name) => name.clone(),
            _ => {
                self.invalid(
                    self.span(member),
                    format!("`{ty}` isn't an object a block can give"),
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
                let inner = self.object(call, value, &field.declared, html)?;
                let ty_name = match field.declared.strip_nullable() {
                    Ty::Named(inner_name) => inner_name.clone(),
                    _ => String::new(),
                };
                Mapped::Object {
                    ty: ty_name,
                    members: inner,
                }
            } else {
                self.value(value, &field.declared, table, html)?
            };
            out.push((field_name, mapped));
        }
        for field in &fields {
            let given = written
                .iter()
                .any(|(key, _)| name_text(key).as_deref() == Some(field.name.as_str()));
            if !given && !matches!(field.declared, Ty::Nullable(_)) && !field.optional {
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

    /// One field's value: the HTML, a setting, or a value written out.
    fn value(
        &mut self,
        member: &ast::Member,
        field: &Ty,
        table: &dyn TypeView,
        html: &mut bool,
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
            if (first.as_str(), rest.as_slice()) != ("document", &["html".to_string()][..]) {
                self.invalid(
                    self.span(&value),
                    format!(
                        "`{}` isn't something `pdf:` can give",
                        tree::written(value.syntax())
                    ),
                    "not mapped data",
                    format!("Give `{HTML}`, `settings.<name>` or a value"),
                );
                return None;
            }
            if *html {
                self.invalid(
                    self.span(&value),
                    format!("`{HTML}` is given twice"),
                    "again",
                    "Give it to one field".to_string(),
                );
                return None;
            }
            let mapped = match table.base_prim(field.strip_nullable()) {
                Some(Prim::Text) => Mapped::Html,
                // Sent as a file, as a body of parts sends `Bytes`
                // (chunk C6c).
                Some(Prim::Bytes) => Mapped::HtmlBytes,
                _ => {
                    self.invalid(
                        self.span(&value),
                        format!("`{HTML}` doesn't fit a field of type `{field}`"),
                        "the wrong type",
                        format!("Give `{HTML}` to a field built on `Text`, or on `Bytes` to send it as a file"),
                    );
                    return None;
                }
            };
            *html = true;
            return Some(mapped);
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
                    "Give `document.html`, `settings.<name>`, or text, a whole number or `true`"
                        .to_string(),
                );
                None
            }
        }
    }

    /// The fields `response.<a>.<b>` names, from the answer's type, and
    /// the type at its end.
    fn walk(
        &mut self,
        member: &ast::Member,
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
        // `response` alone is the whole answer: `Bytes` read whole when
        // the operation's `output:` is `Bytes` (chunk C6c).
        let Some(parts) =
            parts.filter(|parts| parts.first().map(String::as_str) == Some("response"))
        else {
            self.invalid(
                self.span(&value),
                format!(
                    "`{}` isn't a place in `response`",
                    tree::written(value.syntax())
                ),
                "not a place",
                "Write `pdf: response.<field>`".to_string(),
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
                    "Name a field of `response`".to_string(),
                );
                return None;
            };
            at = field.declared.clone();
        }
        Some((parts[1..].to_vec(), at))
    }
}
