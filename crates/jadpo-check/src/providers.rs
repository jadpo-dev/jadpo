//! A provider package's operations (area 11, "How the API is reached",
//! "Calling" and "Decoding"; chunk 7.2c): each resource's operations in
//! `resources/`, read and checked, for the calls an app makes through a
//! connection (`couriers.bookings.create(request)`) and the plan the
//! runtime sends them with.
//!
//! An operation says how it is sent, `method:` and `path:` (its
//! placeholders, `{id}`, filled from the input's fields of that spelling
//! on the wire), what it takes and gives (`input:` and `output:`, the
//! package's own types), whether it `changes:` anything and is
//! `idempotent:`, the package failures it answers with (`failures:`,
//! read from the provider's `error_code:`), where the real object is in
//! an envelope (`output_at:`), and an answer that is really a failure
//! (`failed_when: { path: equals: }`). Since chunk 7.2c2 an operation may
//! read its whole answer as `wire_output:` and turn it into its `output:`
//! with the package's own function, `decode:`; and a field of the
//! package's types decoded and encoded by its own `decode:` and `encode:`
//! functions is checked here too, against what they take and give
//! (`package.wire_invalid`). Problems with an operation are
//! `package.operation_invalid`.

use std::collections::BTreeMap;

use jadpo_db::{Db, Folder, Ownership, Place, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr};

use crate::lookups::{FailureView, Lookup, NameView, SigView};
use crate::tree::{self, name_text, node_span};
use crate::types::{Const, Def, FieldsBase, Ty, TypeRef, TypeView, type_table};

/// The keys an operation may give (area 11).
pub const OPERATION_KEYS: [&str; 15] = [
    "method",
    "path",
    "input",
    "output",
    "wire_output",
    "decode",
    "output_at",
    "failed_when",
    "changes",
    "idempotent",
    "failures",
    "source",
    "docs",
    "scope",
    "large_output",
];

/// The keys of `failed_when:`.
pub const FAILED_WHEN_KEYS: [&str; 2] = ["path", "equals"];

/// One part of an operation's path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PathPart {
    /// Text sent as it is: `/v1/bookings`.
    Fixed(String),
    /// A placeholder, `{id}`: the input's field of this spelling on the
    /// wire.
    Field(String),
}

/// `failed_when:`: a `200` answer that is really a failure, by the value
/// at `path` (area 11, "Decoding").
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FailedWhen {
    /// Dotted, from the answer's root: `ok`, `result.status`.
    pub path: String,
    /// The value that marks it, as JSON: `false`, `"error"`, `0`.
    pub equals: String,
}

/// One operation of a provider package's resource, read and checked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Operation {
    /// The package's folder, `shared/providers/acme_couriers/v1`.
    pub folder: String,
    /// The package's name in code, `AcmeCouriers`.
    pub package: String,
    pub resource: String,
    pub name: String,
    /// Whether its resource is `public`, so a connection calls it.
    pub public: bool,
    pub method: jadpo_std::HttpMethod,
    pub path: Vec<PathPart>,
    /// Its input's type as the checker knows it, and its name as the app
    /// writes it (`AcmeCouriers.CreateBooking`).
    pub input: Option<(Ty, String)>,
    /// What it gives: `Unit` when it gives nothing.
    pub output: Ty,
    pub output_at: Option<String>,
    pub failed_when: Option<FailedWhen>,
    /// The answer as sent, `wire_output:`, and the package's function that
    /// turns it into `output:`, `decode:`, by its key (chunk 7.2c2).
    pub decode: Option<(Ty, jadpo_graph::Key)>,
    pub changes: bool,
    pub idempotent: bool,
    /// `large_output: true`: its answer may be large, so it is never one
    /// of several changing calls, whose answers are kept for a rerun
    /// (area 12, "Several changing calls in one action"; chunk 7.5).
    pub large_output: bool,
    /// Its failures as the checker knows them.
    pub failures: Vec<String>,
    /// `source: PackageSource.written`: written from the provider's
    /// documentation rather than imported from a description it publishes
    /// (area 11, "Provenance and confirmation"), so a contract run needs a
    /// case for it while no recording confirms it (chunk K4c).
    pub written: bool,
    /// `scope:`, the OAuth scope a call through a connection whose
    /// credential is a grant needs (area 11, "OAuth grants"; chunk K12).
    pub scope: Option<String>,
    /// Where it is declared.
    pub file: String,
}

impl Operation {
    /// How a call names it after its connection: `bookings.create`.
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.resource, self.name)
    }

    /// Whether it may be sent again as it is: it changes nothing, or is
    /// marked `idempotent: true` (area 11, "Calling").
    pub fn safe_to_repeat(&self) -> bool {
        !self.changes || self.idempotent
    }

    /// Whether its answer is read whole (area 11, "Decoding"; chunk C6c):
    /// its `output:` is `Bytes`, or a type built on it, so the answer's
    /// whole body is its value, as a provider that answers with a file
    /// itself sends it.
    pub fn reads_whole(&self, types: &dyn TypeView) -> bool {
        reads_whole(&self.output, types)
    }

    /// Its path as written, placeholders in braces.
    pub fn written_path(&self) -> String {
        self.path
            .iter()
            .map(|part| match part {
                PathPart::Fixed(text) => text.clone(),
                PathPart::Field(name) => format!("{{{name}}}"),
            })
            .collect()
    }
}

/// A provider package's field read and written by the package's own
/// `decode:` and `encode:` functions (area 11, "Decoding"; chunk 7.2c2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldDecoder {
    /// The field's type, as the checker's tables know it, and the field.
    pub host: String,
    pub field: String,
    pub decode: jadpo_graph::Key,
    pub encode: jadpo_graph::Key,
    /// The type its value has on the wire: what `decode:` takes and
    /// `encode:` gives.
    pub wire: Ty,
}

/// Every provider package's operations, and the problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Operations {
    pub list: Vec<Operation>,
    /// The fields the packages' own functions decode and encode.
    pub decoders: Vec<FieldDecoder>,
    pub problems: Vec<Diagnostic>,
}

impl Operations {
    /// The decoder of field `field` of type `host`.
    pub fn decoder(&self, host: &str, field: &str) -> Option<&FieldDecoder> {
        self.decoders
            .iter()
            .find(|decoder| decoder.host == host && decoder.field == field)
    }

    /// The package in `folder`'s operation `resource.name`.
    pub fn find(&self, folder: &str, resource: &str, name: &str) -> Option<&Operation> {
        self.list.iter().find(|operation| {
            operation.folder == folder && operation.resource == resource && operation.name == name
        })
    }

    /// The package in `folder`'s operations.
    pub fn of<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a Operation> + 'a {
        self.list
            .iter()
            .filter(move |operation| operation.folder == folder)
    }
}

/// Every provider package's operations, read from its `resources/`.
#[salsa::tracked(returns(ref))]
pub fn operations(db: &dyn Db, project: Project) -> Operations {
    let mut out = Operations::default();
    let table = type_table(db, project);
    let contested = jadpo_db::contested(db, project);
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        let (Ownership::Package(home), Place::Folder(Folder::Resources)) =
            (&location.ownership, &location.place)
        else {
            continue;
        };
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let path = file.path(db).clone();
        let canonical = |written: &str| contested.canonical(written, Some(&home.code));
        let lookup = Lookup::within(db, project, &location.ownership);
        let reach = crate::connections::reach(db, project, home);
        let oauth = reach.as_ref().is_some_and(|reach| reach.oauth.is_some());
        let credential_field = reach
            .as_ref()
            .filter(|reach| reach.credential.as_deref() == Some("form_field"))
            .and_then(|reach| reach.credential_field.clone());
        for decl in source.decls() {
            let Decl::ResourceDecl(resource) = decl else {
                continue;
            };
            let Some(resource_name) = resource.name().as_ref().and_then(name_text) else {
                continue;
            };
            for (name, member) in tree::members(resource.member_list()) {
                let Some(operation) = name_text(&name) else {
                    continue;
                };
                let reader = Reader {
                    path: &path,
                    table,
                    canonical: &canonical,
                    lookup: &lookup,
                    package: &home.code,
                    operation: format!("{resource_name}.{operation}"),
                    oauth,
                    credential_field: credential_field.clone(),
                };
                if let Some(read) = reader.read(&member, &mut out.problems) {
                    out.list.push(Operation {
                        folder: home.folder.clone(),
                        package: home.code.clone(),
                        resource: resource_name.clone(),
                        name: operation,
                        public: resource.visibility().is_some(),
                        file: path.clone(),
                        ..read
                    });
                }
            }
        }
    }
    field_decoders(db, project, &mut out);
    out
}

/// Each provider package's field decoded and encoded by its own functions
/// (chunk 7.2c2): `decode:` taking one value, the field's on the wire, and
/// giving the field's type; `encode:` taking the field's type and giving
/// back what `decode:` takes. Whether the pair is given whole, and only in
/// a provider package, the declaration check says.
fn field_decoders(db: &dyn Db, project: Project, out: &mut Operations) {
    let table = type_table(db, project);
    let contested = jadpo_db::contested(db, project);
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        let Ownership::Package(home) = &location.ownership else {
            continue;
        };
        if crate::connections::reach(db, project, home).is_none() {
            continue;
        }
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let path = file.path(db).clone();
        let lookup = Lookup::within(db, project, &location.ownership);
        for decl in source.decls() {
            let Decl::TypeDecl(decl) = decl else {
                continue;
            };
            let Some(name) = decl.name().as_ref().and_then(name_text) else {
                continue;
            };
            let host = contested.canonical(&name, Some(&home.code));
            let Some(fields) = table.fields(&host) else {
                continue;
            };
            for (key, member) in tree::members(decl.member_list()) {
                let Some(field) = name_text(&key) else {
                    continue;
                };
                let Some(Expr::RecordExpr(record)) = member.value() else {
                    continue;
                };
                let settings = tree::members(record.member_list());
                let named = |wanted: &str| {
                    settings.iter().find_map(|(key, member)| {
                        (name_text(key).as_deref() == Some(wanted)).then_some(member)
                    })
                };
                let (Some(decode), Some(encode)) =
                    (named(crate::types::DECODE), named(crate::types::ENCODE))
                else {
                    continue;
                };
                let Some(def) = fields.iter().find(|def| def.name == field) else {
                    continue;
                };
                let checker = Coder {
                    path: &path,
                    table,
                    lookup: &lookup,
                    field: &field,
                    declared: &def.declared,
                };
                let before = out.problems.len();
                let Some((decode_key, wire)) = checker.decode(decode, &mut out.problems) else {
                    continue;
                };
                let Some(encode_key) = checker.encode(encode, &wire, &mut out.problems) else {
                    continue;
                };
                if out.problems.len() == before {
                    out.decoders.push(FieldDecoder {
                        host: host.clone(),
                        field: field.clone(),
                        decode: decode_key,
                        encode: encode_key,
                        wire,
                    });
                }
            }
        }
    }
}

/// Checks a field's `decode:` and `encode:` against the package's
/// functions.
struct Coder<'a, 'db> {
    path: &'a str,
    table: &'a crate::types::TypeTable,
    lookup: &'a Lookup<'db>,
    field: &'a str,
    declared: &'a Ty,
}

impl Coder<'_, '_> {
    /// `decode:`'s function, with the type it takes.
    fn decode(
        &self,
        member: &ast::Member,
        out: &mut Vec<Diagnostic>,
    ) -> Option<(jadpo_graph::Key, Ty)> {
        let (library, function, sig, key, span) = self.function(member, "decode", out)?;
        let declared = self.declared.strip_nullable();
        let fits = sig.params.len() == 1 && self.table.assignable(&sig.result, declared);
        if !fits {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_WIRE_INVALID,
                    format!("`{library}.{function}` can't decode `{}`", self.field),
                )
                .at(span, "not a decoder of this field")
                .reason(format!(
                    "`decode:` names a function taking one value, the field as the provider sends it, and giving the field's type, `{declared}`; `{library}.{function}` {}.",
                    shape_of(&sig)
                ))
                .next(format!(
                    "Name a function of one parameter giving `{declared}`, or change `{library}.{function}` to be one"
                )),
            );
            return None;
        }
        Some((key, sig.params[0].1.clone()))
    }

    /// `encode:`'s function, which must turn the field's type back into
    /// `wire`, what `decode:` takes.
    fn encode(
        &self,
        member: &ast::Member,
        wire: &Ty,
        out: &mut Vec<Diagnostic>,
    ) -> Option<jadpo_graph::Key> {
        let (library, function, sig, key, span) = self.function(member, "encode", out)?;
        let declared = self.declared.strip_nullable();
        let fits = sig.params.len() == 1
            && self.table.assignable(declared, &sig.params[0].1)
            && self.table.assignable(&sig.result, wire)
            && sig.fails.is_empty();
        if !fits {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_WIRE_INVALID,
                    format!("`{library}.{function}` can't encode `{}`", self.field),
                )
                .at(span, "not an encoder of this field")
                .reason(format!(
                    "`encode:` names a function taking the field's type, `{declared}`, and giving back what `decode:` takes, `{wire}`, without failing; `{library}.{function}` {}.",
                    shape_of(&sig)
                ))
                .next(format!(
                    "Name a function from `{declared}` to `{wire}`, or change `{library}.{function}` to be one"
                )),
            );
            return None;
        }
        Some(key)
    }

    /// The package's function `member`'s value names.
    #[allow(clippy::type_complexity)]
    fn function(
        &self,
        member: &ast::Member,
        key: &str,
        out: &mut Vec<Diagnostic>,
    ) -> Option<(String, String, crate::types::Sig, jadpo_graph::Key, Span)> {
        let value = member.value()?;
        let span = node_span(self.path, value.syntax());
        let Const::Path(names) = Const::from_expr(&value) else {
            // The declaration check says it isn't a function.
            return None;
        };
        let [library, function] = names.as_slice() else {
            return None;
        };
        let Some(sig) = self.lookup.library_signature(library, function).cloned() else {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_WIRE_INVALID,
                    format!("`{library}.{function}` isn't one of the package's functions"),
                )
                .at(span, "no such function")
                .reason(format!(
                    "`{key}:` names a function in the package's own `libraries/`, written `library.function`, which the runtime runs at each call that sends or reads the field."
                ))
                .next(format!(
                    "Declare `function {function}(...)` in `library {library}` in the package's `libraries/`, or name one that is there"
                )),
            );
            return None;
        };
        let key = crate::graph::library_function_key(
            self.lookup.registry(),
            &self.lookup.canonical_name(library),
            function,
        );
        Some((library.clone(), function.clone(), sig, key, span))
    }
}

/// What a function takes and gives, as a problem says it: "takes `Text`
/// and gives `SlotWindow`".
fn shape_of(sig: &crate::types::Sig) -> String {
    let takes = match sig.params.as_slice() {
        [] => "takes nothing".to_string(),
        params => format!(
            "takes {}",
            crate::and_list(
                &params
                    .iter()
                    .map(|(_, ty)| format!("`{ty}`"))
                    .collect::<Vec<_>>()
            )
        ),
    };
    let fails = if sig.fails.is_empty() {
        String::new()
    } else {
        format!(", failing with {}", sig.fails.join(", "))
    };
    format!("{takes} and gives `{}`{fails}", sig.result)
}

/// The problems with every provider package's operations.
pub fn operation_problems(db: &dyn Db, project: Project) -> &Vec<Diagnostic> {
    &operations(db, project).problems
}

/// Whether an operation with `output:` of type `output` reads its whole
/// answer as `Bytes` (chunk C6c).
pub fn reads_whole(output: &Ty, types: &dyn TypeView) -> bool {
    !matches!(output, Ty::Nullable(_)) && types.base_prim(output) == Some(crate::types::Prim::Bytes)
}

/// The keys that look into an answer as JSON, which an answer read whole
/// isn't (chunk C6c).
const LOOKING_IN: [&str; 4] = ["output_at", "failed_when", "wire_output", "decode"];

/// Reads one operation.
struct Reader<'a> {
    path: &'a str,
    table: &'a crate::types::TypeTable,
    canonical: &'a dyn Fn(&str) -> String,
    lookup: &'a Lookup<'a>,
    package: &'a str,
    /// `bookings.create`, as problems name it.
    operation: String,
    /// Whether its package gives `oauth:`, so every operation names the
    /// scope it needs (chunk K12).
    oauth: bool,
    /// The form field its package's `CredentialScheme.form_field` sends
    /// the credential in, so every operation sends a body without a field
    /// of its own of that spelling (chunk C5b).
    credential_field: Option<String>,
}

impl Reader<'_> {
    fn span(&self, node: &jadpo_syntax::SyntaxNode) -> Span {
        node_span(self.path, node)
    }

    fn problem(&self, message: impl Into<String>, span: Span, label: &str) -> Diagnostic {
        Diagnostic::new(&rule::PACKAGE_OPERATION_INVALID, message).at(span, label)
    }

    /// The operation `member` declares; `None` when it can't be called.
    fn read(&self, member: &ast::Member, out: &mut Vec<Diagnostic>) -> Option<Operation> {
        let before = out.len();
        let operation = &self.operation;
        let Some(block) = member.block() else {
            out.push(
                self.problem(
                    format!("`{operation}` isn't a block"),
                    self.span(member.syntax()),
                    "no `{ ... }`",
                )
                .reason("An operation is a block of keys: how it is sent, `method:` and `path:`, and what it takes and gives.")
                .next(format!("Write `{} {{ method: HttpMethod.get path: \"/...\" ... }}`", operation.rsplit('.').next().unwrap_or(operation))),
            );
            return None;
        };
        let mut method = None;
        let mut path = None;
        let mut input = None;
        let mut output = None;
        let mut output_at = None;
        let mut failed_when = None;
        let mut wire_output = None;
        let mut decode = None;
        let mut changes = None;
        let mut idempotent = false;
        let mut large_output = false;
        let mut failures = Vec::new();
        let mut written = false;
        let mut scope = None;
        let mut scope_given = false;
        // Each key that looks into an answer as JSON, where it is written.
        let mut looking_in: Vec<(String, Span)> = Vec::new();
        for (key, inner) in tree::members(Some(block.clone())) {
            let word = name_text(&key).unwrap_or_default();
            let key_span = self.span(key.syntax());
            if LOOKING_IN.contains(&word.as_str()) {
                looking_in.push((word.clone(), key_span.clone()));
            }
            let value = inner.value();
            let value_span = value
                .as_ref()
                .map_or_else(|| self.span(inner.syntax()), |v| self.span(v.syntax()));
            let constant = value.as_ref().map_or(Const::Other, Const::from_expr);
            match word.as_str() {
                "method" => method = self.method(&constant, value_span, out),
                "path" => path = self.path(&constant, value_span, out),
                "input" => input = self.ty(value.as_ref(), value_span, "input", out),
                "output" => output = self.ty(value.as_ref(), value_span, "output", out),
                "output_at" => output_at = self.dotted(&constant, value_span, "output_at", out),
                "failed_when" => failed_when = self.failed_when(&inner, value_span, out),
                "changes" => changes = self.flag(&constant, value_span, "changes", out),
                "idempotent" => {
                    idempotent = self
                        .flag(&constant, value_span, "idempotent", out)
                        .unwrap_or(false);
                }
                "failures" => failures = self.failures(value.as_ref(), value_span, out),
                // The whole answer as sent, turned into `output:` by the
                // package's own function (chunk 7.2c2).
                "wire_output" => {
                    wire_output = self
                        .ty(value.as_ref(), value_span.clone(), "wire_output", out)
                        .map(|(ty, _)| (ty, key_span, value_span));
                }
                "decode" => decode = Some((constant, key_span, value_span)),
                "large_output" => {
                    large_output = self
                        .flag(&constant, value_span, "large_output", out)
                        .unwrap_or(false);
                }
                "source" => {
                    written = matches!(&constant, Const::Path(parts)
                        if parts.len() == 2 && parts[0] == "PackageSource" && parts[1] == "written");
                }
                "docs" => {}
                // The OAuth scope a grant's call needs (chunk K12): one
                // scope-token, as RFC 6749 §3.3 writes it.
                "scope" => {
                    scope_given = true;
                    match &constant {
                        Const::Str(text) if jadpo_std::http::scope_token(text) => {
                            scope = Some(text.clone());
                        }
                        _ => out.push(
                            self.problem(
                                format!("`{operation}`'s `scope:` isn't a scope"),
                                value_span,
                                "not a scope-token",
                            )
                            .reason("`scope:` names the OAuth scope the operation needs, as the provider's documentation spells it: printable characters other than a space, `\"` and `\\`.")
                            .next("Write `scope: \"<scope>\"`, such as `scope: \"calendar.events\"`"),
                        ),
                    }
                }
                other => {
                    let near = nearest(other, OPERATION_KEYS.iter().copied());
                    let mut problem = self
                        .problem(
                            format!("`{operation}` has no key `{other}:`"),
                            key_span.clone(),
                            "not an operation's key",
                        )
                        .reason(format!(
                            "An operation holds {}.{}",
                            crate::and_list(
                                &OPERATION_KEYS
                                    .iter()
                                    .map(|key| format!("`{key}:`"))
                                    .collect::<Vec<_>>()
                            ),
                            near.map_or_else(String::new, |near| format!(
                                " Did you mean `{near}:`?"
                            ))
                        ));
                    problem = match near {
                        Some(near) => problem
                            .next(format!("Use `{near}:` instead of `{other}:`"))
                            .edit(key_span, near),
                        None => problem.next(format!("Remove `{other}:`")),
                    };
                    out.push(problem);
                }
            }
        }
        let name_span = member
            .member_key()
            .map_or_else(|| self.span(member.syntax()), |key| self.span(key.syntax()));
        for (missing, given) in [("method", method.is_some()), ("path", path.is_some())] {
            if !given {
                out.push(
                    self.problem(
                        format!("`{operation}` doesn't give `{missing}:`"),
                        name_span.clone(),
                        &format!("no `{missing}:`"),
                    )
                    .reason("An operation says how it is sent: its `method:` and its `path:` on the provider's host.")
                    .next(match missing {
                        "method" => "Add `method: HttpMethod.get`, or the method the API documents".to_string(),
                        _ => "Add `path: \"/...\"` with the path the API documents".to_string(),
                    }),
                );
            }
        }
        let method = method?;
        let path = path?;
        // Each placeholder is one of the input's fields, by its spelling on
        // the wire.
        let fields = input
            .as_ref()
            .and_then(|(ty, _)| match ty {
                Ty::Named(name) => self.table.fields(name),
                _ => None,
            })
            .unwrap_or_default();
        for part in &path {
            let PathPart::Field(placeholder) = part else {
                continue;
            };
            let found = fields.iter().any(|field| {
                field.wire_name.as_deref().unwrap_or(&field.name) == placeholder.as_str()
            });
            if !found {
                let span = block
                    .member_items()
                    .find_map(|item| match item {
                        ast::MemberItem::Member(member)
                            if member
                                .member_key()
                                .and_then(|key| key.names().next())
                                .and_then(|name| name_text(&name))
                                .as_deref()
                                == Some("path") =>
                        {
                            member.value()
                        }
                        _ => None,
                    })
                    .map_or_else(|| name_span.clone(), |value| self.span(value.syntax()));
                let takes = match &input {
                    Some((_, written)) => {
                        format!("its input, `{written}`, has no field sent as `{placeholder}`")
                    }
                    None => "it has no `input:`".to_string(),
                };
                out.push(
                    self.problem(
                        format!("`{operation}`'s path names `{{{placeholder}}}`, which its input doesn't give"),
                        span,
                        "a placeholder with no field",
                    )
                    .reason(format!(
                        "A placeholder in `path:` is filled from the input's field of that spelling on the wire, and {takes}."
                    ))
                    .next(format!(
                        "Add a field `{placeholder}` to the input, or give the field the provider's spelling with `wire_name: \"{placeholder}\"`"
                    )),
                );
            }
        }
        // Every operation of a provider owners connect to through
        // `oauth:` names the scope it needs, so a call through a grant is
        // checked against what the grant asks for (chunk K12).
        if self.oauth && !scope_given {
            out.push(
                self.problem(
                    format!("`{operation}` doesn't give `scope:`"),
                    name_span.clone(),
                    "no `scope:`",
                )
                .reason("Its package connects through `oauth:`, acting with each owner's consent, so each operation names the scope it needs and `jadpo check` holds every call to the scopes its connection asks for.")
                .next("Add `scope: \"<scope>\"`, the scope the provider's documentation says the operation needs"),
            );
        }
        // A credential sent as a field of the body (chunk C5b): every
        // operation sends a body, and none of its own fields is spelled as
        // that field, which would send two values under one name.
        if let Some(field) = &self.credential_field {
            if method.reads_query() {
                out.push(
                    self.problem(
                        format!(
                            "`{operation}` is a `{}`, which sends no body for the credential",
                            method.word()
                        ),
                        name_span.clone(),
                        "no body",
                    )
                    .reason(format!(
                        "Its package sends the connection's credential as the body's field `{field}` (`CredentialScheme.form_field`), and a `{}` sends its input in the address, where the credential would be logged.",
                        method.word()
                    ))
                    .next("Write `method: HttpMethod.post`, as the provider's documentation says the operation is sent"),
                );
            }
            if fields
                .iter()
                .any(|known| known.wire_name.as_deref().unwrap_or(&known.name) == field.as_str())
            {
                let written = input.as_ref().map_or("", |(_, written)| written.as_str());
                out.push(
                    self.problem(
                        format!("`{operation}`'s input has a field sent as `{field}`, where the credential goes"),
                        name_span.clone(),
                        "the credential's field",
                    )
                    .reason(format!(
                        "Its package sends the connection's credential as the body's field `{field}` (`CredentialScheme.form_field`), so the input, `{written}`, can't send a field of that spelling too."
                    ))
                    .next(format!("Remove the field sent as `{field}` from `{written}`; the connection's credential fills it")),
                );
            }
        }
        let output = output.map(|(ty, _)| ty);
        self.whole_answer(output.as_ref(), &looking_in, &name_span, out);
        let decode = self.whole_decoder(wire_output, decode, output.as_ref(), &name_span, out);
        if out.len() != before {
            return None;
        }
        Some(Operation {
            folder: String::new(),
            package: String::new(),
            resource: String::new(),
            name: String::new(),
            public: false,
            changes: changes.unwrap_or(method != jadpo_std::HttpMethod::Get),
            method,
            path,
            input,
            output: output.unwrap_or(Ty::Prim(crate::types::Prim::Unit)),
            output_at,
            failed_when,
            decode,
            idempotent,
            large_output,
            failures,
            written,
            scope,
            file: String::new(),
        })
    }

    /// An answer read whole (area 11, "Decoding"; chunk C6c): an
    /// operation whose `output:` is `Bytes` is its answer's whole body, so
    /// nothing in it is looked into as JSON, and it is never `none`.
    fn whole_answer(
        &self,
        output: Option<&Ty>,
        looking_in: &[(String, Span)],
        name_span: &Span,
        out: &mut Vec<Diagnostic>,
    ) {
        let operation = &self.operation;
        let Some(output) = output else {
            return;
        };
        if matches!(output, Ty::Nullable(_))
            && self.table.base_prim(output.strip_nullable()) == Some(crate::types::Prim::Bytes)
        {
            out.push(
                self.problem(
                    format!("`{operation}`'s `output:` is `Bytes` that may be `none`"),
                    name_span.clone(),
                    "an answer read whole that may be none",
                )
                .reason("An operation whose `output:` is `Bytes` reads its answer's whole body, which is always there, if empty.")
                .next(format!("Write `output: {}`", output.strip_nullable())),
            );
            return;
        }
        if !reads_whole(output, self.table) {
            return;
        }
        for (word, span) in looking_in {
            out.push(
                self.problem(
                    format!("`{operation}` reads its whole answer as `Bytes`, so it can't give `{word}:`"),
                    span.clone(),
                    "an answer read whole",
                )
                .reason("An operation whose `output:` is `Bytes` reads its answer's whole body, as a provider that answers with a file itself sends it, so there is no JSON to look into.")
                .next(format!("Remove `{word}:`, or give `output:` an object type with a `Bytes` field if the provider answers JSON holding the bytes")),
            );
        }
    }

    /// `wire_output:` with `decode:` (chunk 7.2c2): the answer read as
    /// `wire_output:`, given whole to the package's function `decode:`,
    /// which takes that type and gives `output:`.
    fn whole_decoder(
        &self,
        wire_output: Option<(Ty, Span, Span)>,
        decode: Option<(Const, Span, Span)>,
        output: Option<&Ty>,
        name_span: &Span,
        out: &mut Vec<Diagnostic>,
    ) -> Option<(Ty, jadpo_graph::Key)> {
        let operation = &self.operation;
        let (wire, decode) = match (wire_output, decode) {
            (None, None) => return None,
            (Some((_, key_span, _)), None) => {
                out.push(
                    self.problem(
                        format!("`{operation}` gives `wire_output:` without `decode:`"),
                        key_span,
                        "no `decode:`",
                    )
                    .reason("`wire_output:` is the answer as the provider sends it, which the package's own function, `decode:`, turns into `output:`.")
                    .next("Add `decode: <library>.<function>`, taking the `wire_output:` type and giving the `output:` type"),
                );
                return None;
            }
            (None, Some((_, key_span, _))) => {
                out.push(
                    self.problem(
                        format!("`{operation}` gives `decode:` without `wire_output:`"),
                        key_span,
                        "no `wire_output:`",
                    )
                    .reason("An operation's `decode:` turns the answer as the provider sends it, its `wire_output:` type, into its `output:`.")
                    .next("Add `wire_output: <Type>`, the answer as the provider sends it"),
                );
                return None;
            }
            (Some(wire), Some(decode)) => (wire, decode),
        };
        let (wire, _, _) = wire;
        let (value, _, value_span) = decode;
        let Some(output) = output else {
            out.push(
                self.problem(
                    format!("`{operation}` decodes its answer, but gives no `output:`"),
                    name_span.clone(),
                    "no `output:`",
                )
                .reason("`decode:` turns the answer as the provider sends it into the operation's `output:`, which the call gives.")
                .next("Add `output: <Type>`, what `decode:` gives"),
            );
            return None;
        };
        let Const::Path(names) = &value else {
            out.push(
                self.problem(
                    format!("`{operation}`'s `decode:` names one of the package's functions"),
                    value_span,
                    "not a function",
                )
                .reason("`decode:` is a function in the package's own `libraries/`, written `library.function`, that turns the answer as sent into `output:`.")
                .next("Write `decode: <library>.<function>`"),
            );
            return None;
        };
        let [library, function] = names.as_slice() else {
            out.push(
                self.problem(
                    format!("`{operation}`'s `decode:` names one of the package's functions"),
                    value_span,
                    "not a function",
                )
                .reason("`decode:` is a function in the package's own `libraries/`, written `library.function`.")
                .next("Write `decode: <library>.<function>`"),
            );
            return None;
        };
        let Some(sig) = self.lookup.library_signature(library, function).cloned() else {
            out.push(
                self.problem(
                    format!("`{library}.{function}` isn't one of the package's functions"),
                    value_span,
                    "no such function",
                )
                .reason("`decode:` names a function in the package's own `libraries/`, which the runtime runs on each answer.")
                .next(format!(
                    "Declare `function {function}(...)` in `library {library}` in the package's `libraries/`, or name one that is there"
                )),
            );
            return None;
        };
        let fits = sig.params.len() == 1
            && self.table.assignable(&wire, &sig.params[0].1)
            && self.table.assignable(&sig.result, output);
        if !fits {
            out.push(
                self.problem(
                    format!("`{library}.{function}` can't decode `{operation}`'s answer"),
                    value_span,
                    "not this answer's decoder",
                )
                .reason(format!(
                    "`decode:` names a function taking the answer as sent, `{wire}`, and giving `{output}`; `{library}.{function}` {}.",
                    shape_of(&sig)
                ))
                .next(format!(
                    "Name a function from `{wire}` to `{output}`, or change `{library}.{function}` to be one"
                )),
            );
            return None;
        }
        let key = crate::graph::library_function_key(
            self.lookup.registry(),
            &self.lookup.canonical_name(library),
            function,
        );
        Some((wire, key))
    }

    fn method(
        &self,
        value: &Const,
        span: Span,
        out: &mut Vec<Diagnostic>,
    ) -> Option<jadpo_std::HttpMethod> {
        if let Const::Path(names) = value
            && let [enum_name, variant] = names.as_slice()
            && enum_name == "HttpMethod"
            && let Some(method) = jadpo_std::HttpMethod::from_name(variant)
        {
            return Some(method);
        }
        out.push(
            self.problem(
                format!("`{}`'s `method:` isn't an HTTP method", self.operation),
                span,
                "not a method",
            )
            .reason("`method:` is how the operation is sent: `HttpMethod.get`, `.post`, `.put`, `.patch` or `.delete`.")
            .next("Write `method: HttpMethod.post`, or the method the API documents"),
        );
        None
    }

    fn path(&self, value: &Const, span: Span, out: &mut Vec<Diagnostic>) -> Option<Vec<PathPart>> {
        let refuse = |why: &str, out: &mut Vec<Diagnostic>| {
            out.push(
                self.problem(
                    format!("`{}`'s `path:` isn't a path", self.operation),
                    span.clone(),
                    "not a path",
                )
                .reason(format!(
                    "`path:` is the operation's path on the provider's host, starting with `/`, each placeholder a name in braces: `\"/v1/things/{{id}}\"`; {why}."
                ))
                .next("Write the path the API documents, such as `path: \"/v1/things\"`"),
            );
            None
        };
        let Const::Str(text) = value else {
            return refuse("this isn't text", out);
        };
        if !text.starts_with('/') {
            return refuse("this doesn't start with `/`", out);
        }
        if text.contains('#') {
            return refuse("a fragment is never sent", out);
        }
        // A fixed query after the path (chunk L2h), as Gemini's
        // `?alt=sse` asks for its answer as server-sent events: each
        // `name=value` written out, never a placeholder, since the input's
        // other fields make a `GET`'s query and every other method's body.
        let (text, query) = match text.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (text.as_str(), None),
        };
        if let Some(query) = query {
            let fixed = !query.is_empty()
                && query.split('&').all(|pair| {
                    pair.split_once('=').is_some_and(|(name, value)| {
                        let plain = |part: &str| {
                            part.chars().all(|c| {
                                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~')
                            })
                        };
                        !name.is_empty() && plain(name) && plain(value)
                    })
                });
            if !fixed {
                return refuse(
                    "a query after it is written out as `?name=value`, each name and value plain letters, digits, `-`, `_`, `.` or `~`, with no placeholder, since the input's other fields make a `GET`'s query and every other method's body",
                    out,
                );
            }
        }
        let mut parts = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let (fixed, after) = rest.split_at(open);
            if fixed.contains('}') {
                return refuse("a `}` closes no placeholder", out);
            }
            if !fixed.is_empty() {
                parts.push(PathPart::Fixed(fixed.to_string()));
            }
            let Some(close) = after.find('}') else {
                return refuse("a `{` is never closed", out);
            };
            let name = &after[1..close];
            if name.is_empty() || name.contains(['{', '/']) {
                return refuse("a placeholder names one field", out);
            }
            parts.push(PathPart::Field(name.to_string()));
            rest = &after[close + 1..];
        }
        if rest.contains('}') {
            return refuse("a `}` closes no placeholder", out);
        }
        if !rest.is_empty() {
            parts.push(PathPart::Fixed(rest.to_string()));
        }
        if let Some(query) = query {
            parts.push(PathPart::Fixed(format!("?{query}")));
        }
        Some(parts)
    }

    /// `input:` or `output:`: a type of the package's own, as the app
    /// writes it through the package.
    fn ty(
        &self,
        value: Option<&Expr>,
        span: Span,
        key: &str,
        out: &mut Vec<Diagnostic>,
    ) -> Option<(Ty, String)> {
        let value = value?;
        let written = tree::written(value.syntax());
        let resolved = self
            .table
            .resolve(&TypeRef::from_expr(value).scoped(self.canonical));
        if resolved.has_error() {
            // Resolution reports a name that isn't declared.
            return None;
        }
        if key == "input" {
            let object = match &resolved {
                Ty::Named(name) => matches!(
                    self.table.def(name),
                    Some(Def::Fields {
                        base: FieldsBase::Object,
                        ..
                    })
                ),
                _ => false,
            };
            if !object {
                out.push(
                    self.problem(
                        format!("`{}`'s input `{written}` isn't an object type", self.operation),
                        span,
                        "not an object",
                    )
                    .reason("An operation's input is one object type of the package's: its fields fill the path's placeholders, then the query or the body.")
                    .next(format!(
                        "Declare `type {written} = Object {{ ... }}` in the package's `types/`, and name it here"
                    )),
                );
                return None;
            }
        }
        // A `File` is the store and key its bytes are under: read in, it
        // lets the provider name any file (area 16, "What a `File` holds").
        // Written out, it is sent as its bytes, read from its store as the
        // call is made (chunk B14).
        if key != "input"
            && let Some(held) =
                crate::types::decl::held_file(self.table, &resolved, &mut Vec::new())
        {
            out.push(crate::types::decl::file_taken(
                &format!("`{}`'s `{key}:`", self.operation),
                &held,
                span.clone(),
            ));
        }
        // An `AnyObject` goes out as the JSON of the app's object it was
        // given, which no answer says (areas 2 and 11, "Types").
        if key != "input"
            && let Some(held) =
                crate::types::decl::held_any_object(self.table, &resolved, &mut Vec::new())
        {
            out.push(crate::types::decl::any_object_held(
                &format!("`{}`'s `{key}:`", self.operation),
                &held,
                "An operation's answer is read from what the provider sends.",
                span.clone(),
            ));
        }
        // A file's bytes go out as Base64 (area 16, "`FileContents`"), but
        // nothing reads an answer as them.
        if key != "input"
            && let Some(held) =
                crate::types::decl::held_contents(self.table, &resolved, &mut Vec::new())
        {
            out.push(crate::types::decl::contents_taken(
                &format!("`{}`'s `{key}:`", self.operation),
                &held,
                span.clone(),
            ));
        }
        let shown = match &resolved {
            Ty::Named(name) if !name.contains('.') => format!("{}.{name}", self.package),
            _ => format!("{}.{written}", self.package),
        };
        Some((resolved, shown))
    }

    fn dotted(
        &self,
        value: &Const,
        span: Span,
        key: &str,
        out: &mut Vec<Diagnostic>,
    ) -> Option<String> {
        if let Const::Str(text) = value
            && !text.is_empty()
            && text.split('.').all(|part| !part.is_empty())
        {
            return Some(text.clone());
        }
        out.push(
            self.problem(
                format!("`{}`'s `{key}:` isn't a path into the answer", self.operation),
                span,
                "not a path",
            )
            .reason(format!(
                "`{key}:` names a place in the provider's JSON answer, its members' names joined by dots from the root: `\"data\"`, `\"result.items\"`."
            ))
            .next(format!("Write `{key}: \"data\"`, or where the API puts it")),
        );
        None
    }

    fn flag(
        &self,
        value: &Const,
        span: Span,
        key: &str,
        out: &mut Vec<Diagnostic>,
    ) -> Option<bool> {
        if let Const::Bool(flag) = value {
            return Some(*flag);
        }
        out.push(
            self.problem(
                format!("`{}`'s `{key}:` takes `true` or `false`", self.operation),
                span,
                "not `true` or `false`",
            )
            .reason(match key {
                "changes" => "`changes:` says whether the operation changes anything at the provider, which decides whether it may be sent again.".to_string(),
                "large_output" => "`large_output: true` says the operation's answer may be large, so it is never one of several changing calls, whose answers are kept for a rerun.".to_string(),
                _ => "`idempotent: true` says the operation is safe to send again: with the package's `idempotency:` key, or because repeating it changes nothing.".to_string(),
            })
            .next(format!("Write `{key}: true` or `{key}: false`")),
        );
        None
    }

    /// `failed_when: { path: equals: }`.
    fn failed_when(
        &self,
        member: &ast::Member,
        span: Span,
        out: &mut Vec<Diagnostic>,
    ) -> Option<FailedWhen> {
        let mut path = None;
        let mut equals = None;
        let before = out.len();
        for (key, inner) in tree::members(member.block()) {
            let word = name_text(&key).unwrap_or_default();
            let value_span = inner
                .value()
                .map_or_else(|| self.span(inner.syntax()), |v| self.span(v.syntax()));
            let value = inner
                .value()
                .as_ref()
                .map_or(Const::Other, Const::from_expr);
            match word.as_str() {
                "path" => path = self.dotted(&value, value_span, "failed_when: { path:", out),
                "equals" => match json_literal(&value) {
                    Some(json) => equals = Some(json),
                    None => out.push(
                        self.problem(
                            format!("`{}`'s `failed_when: {{ equals: }}` isn't a literal", self.operation),
                            value_span,
                            "not a literal",
                        )
                        .reason("`equals:` is the value at `path:` that marks an answer as a failure, written as a literal: `false`, `\"error\"`, `0` or `none` for JSON's `null`.")
                        .next("Write the value the API documents, such as `equals: false`"),
                    ),
                },
                other => out.push(
                    self.problem(
                        format!("`failed_when:` has no key `{other}:`"),
                        self.span(key.syntax()),
                        "not one of its keys",
                    )
                    .reason("`failed_when:` holds `path:`, where in the answer to look, and `equals:`, the value that marks a failure.")
                    .next(format!("Remove `{other}:`")),
                ),
            }
        }
        if out.len() != before {
            return None;
        }
        match (path, equals) {
            (Some(path), Some(equals)) => Some(FailedWhen { path, equals }),
            _ => {
                out.push(
                    self.problem(
                        format!("`{}`'s `failed_when:` needs `path:` and `equals:`", self.operation),
                        span,
                        "incomplete",
                    )
                    .reason("`failed_when:` marks a `200` answer that is really a failure by the value at a place in it: `path:` says where, `equals:` the value.")
                    .next("Write `failed_when: { path: \"ok\" equals: false }`"),
                );
                None
            }
        }
    }

    /// `failures:`: the package's own failures, as the app maps them.
    fn failures(&self, value: Option<&Expr>, span: Span, out: &mut Vec<Diagnostic>) -> Vec<String> {
        let Some(Expr::ListExpr(list)) = value else {
            out.push(
                self.problem(
                    format!("`{}`'s `failures:` isn't a list", self.operation),
                    span,
                    "not a list",
                )
                .reason("`failures:` lists the package's failures the provider answers this operation with, in square brackets.")
                .next("Write the package's failures in brackets: `failures: [<Failure>]`"),
            );
            return Vec::new();
        };
        let mut found = Vec::new();
        // How each failure listed so far is read from a refusal, and the
        // one it came from (area 11, "A provider's failures").
        let mut read_as: Vec<(Reads, String)> = Vec::new();
        for entry in list.exprs() {
            let written = tree::written(entry.syntax());
            let resolved = self
                .table
                .resolve(&TypeRef::from_expr(&entry).scoped(self.canonical));
            let failure = match &resolved {
                Ty::Named(name) => matches!(
                    self.table.def(name),
                    Some(Def::Fields {
                        base: FieldsBase::Failure,
                        ..
                    })
                )
                .then(|| name.clone()),
                _ => None,
            };
            match failure {
                Some(name) => {
                    if found.contains(&name) {
                        continue;
                    }
                    if let Some(info) = self.lookup.failure_info(&name) {
                        let reads = Reads::of(info);
                        if let Some((_, first)) = read_as.iter().find(|(other, _)| *other == reads) {
                            out.push(
                                self.problem(
                                    format!("`{written}` and `{first}` are read from the same refusal"),
                                    self.span(entry.syntax()),
                                    "read the same way",
                                )
                                .reason(format!(
                                    "`{}`'s failures are told apart by what the provider answers: {}. Two read the same way leave the runtime no way to say which one came.",
                                    self.operation,
                                    reads.describe()
                                ))
                                .next(format!("Give `{written}` or `{first}` its own `wire_status:` or `wire_name:`, or list only one")),
                            );
                        } else {
                            read_as.push((reads, written.clone()));
                        }
                    }
                    found.push(name);
                }
                None if resolved.has_error() => {}
                None => out.push(
                    self.problem(
                        format!("`{written}` isn't one of the package's failures"),
                        self.span(entry.syntax()),
                        "not a failure",
                    )
                    .reason(format!(
                        "`failures:` lists the package's own failures, each `type X = Failure {{ ... }}` in its `failures/`, whose codes the provider answers `{}` with.",
                        self.operation
                    ))
                    .next(format!("Declare `{written}` in the package's `failures/`, or remove it")),
                ),
            }
        }
        found
    }
}

/// How a refusal is read as one failure (area 11, "A provider's
/// failures"; decided 2026-11-07): by its status and its text,
/// by its text alone (its code, when it gives neither), or by its status
/// alone.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Reads {
    Both(u16, String),
    Text(String),
    Status(u16),
}

impl Reads {
    fn of(info: &crate::failures::FailureInfo) -> Reads {
        match (info.wire_status, &info.wire_name) {
            (Some(status), Some(text)) => Reads::Both(status, text.clone()),
            (Some(status), None) => Reads::Status(status),
            (None, Some(text)) => Reads::Text(text.clone()),
            (None, None) => Reads::Text(info.code.clone()),
        }
    }

    fn describe(&self) -> String {
        match self {
            Reads::Both(status, text) => format!("both are a `{status}` with {text:?}"),
            Reads::Text(text) => format!("both are {text:?} at `error_code:`"),
            Reads::Status(status) => format!("both are any `{status}`"),
        }
    }
}

/// A literal as the JSON a provider would send it; `None` for anything
/// that isn't one.
fn json_literal(value: &Const) -> Option<String> {
    match value {
        Const::Bool(flag) => Some(flag.to_string()),
        Const::None => Some("null".to_string()),
        Const::Str(text) => Some(
            jadpo_graph::json::Value::Str(text.clone())
                .to_document()
                .trim_end()
                .to_string(),
        ),
        Const::Number { value, .. } => Some(crate::types::show_number(*value)),
        _ => None,
    }
}

/// Whether `operations` holds problems for the package in `folder`.
pub fn has_problems(db: &dyn Db, project: Project, folder: &str) -> bool {
    operation_problems(db, project).iter().any(|problem| {
        problem
            .primary
            .as_ref()
            .is_some_and(|label| label.span.path.starts_with(&format!("{folder}/")))
    })
}

/// The operations of the package in `folder`, by resource then name, for
/// suggestions.
pub fn names_in(db: &dyn Db, project: Project, folder: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for operation in operations(db, project).of(folder) {
        out.entry(operation.resource.clone())
            .or_default()
            .push(operation.name.clone());
    }
    out
}
