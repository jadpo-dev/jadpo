//! Documents (area 16, "Documents"; chunk C6): a document is a `type X =
//! Document { ... }` in a domain's `documents/` folder, its words in
//! `<name>.html` beside it under the email template rules, wrapped in the
//! document layout, and rendered by `documents.html(document, locale:)`.
//!
//! - [`settings`]: `application { documents: { layout: connection: } }`,
//!   the layout named and the connection that makes PDFs, which
//!   [`connection`] gives once its package provides `documents` (chunk
//!   C6b).
//! - [`analysis`]: every document with its template, the layout in use
//!   (`layout:`'s, or `shared/documents/layout.html`), and a template
//!   with no document.
//! - [`template_host`]: what a document's template is checked against,
//!   its `locale` and its fields, and the layout's, `content` and
//!   `locale`. A document's template's callable takes the document and
//!   the locale, and gives the HTML wrapped in the layout.
//! - [`problems`]: all of the above, each template's own, and a field no
//!   template writes (declinable).

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Base, Db, ItemKind, Ownership, Project, Symbol, symbols};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::{Key, Kind};
use jadpo_syntax::ast::{AstNode, Decl};

use crate::case::to_snake;
use crate::emails::{Host, TemplateHost};
use crate::lookups::{Lookup, Name, file_at};
use crate::tree::{self, name_text, node_span};
use crate::types::{Def, Ty, TypeRef, TypeView};

/// The namespace a document is rendered through: `documents.html`.
pub const NAMESPACE: &str = "documents";

/// The folder the document layout is in, and the layout used when
/// `documents: { layout: }` names none.
pub const SHARED_FOLDER: &str = "shared/documents/";
pub const LAYOUT: &str = "shared/documents/layout.html";

/// What `documents:` holds.
const KEYS: [&str; 2] = ["layout", "connection"];

/// How every document's callable is named: `document billing.Invoice`.
pub const LABEL: &str = "document ";

/// How the layout's callable is named.
pub const LAYOUT_LABEL: &str = "document layout";

/// One document type and its template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentFacts {
    /// The name the checker's tables know it by.
    pub canonical: String,
    /// As written in its file.
    pub type_name: String,
    /// The `.jadpo` file declaring it.
    pub path: String,
    pub name_span: Span,
    pub ownership: Ownership,
    /// Its template, when it exists: `<name>.html`.
    pub html: Option<String>,
    /// Its fields, with their types and where each is written.
    pub fields: Vec<(String, Ty, Span)>,
}

impl DocumentFacts {
    /// How a log names it: `billing.InvoiceDocument`.
    pub fn name(&self) -> String {
        match crate::translations::scope_of(&self.ownership) {
            Some(scope) => format!("{scope}.{}", self.type_name),
            None => self.type_name.clone(),
        }
    }

    /// The key of the callable its template became, which
    /// `documents.html` calls.
    pub fn key(&self) -> Key {
        Key::new(Kind::Function, &format!("{LABEL}{}", self.name()))
    }
}

/// `application { documents: }`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The layout `layout:` names, when it names one that is there.
    pub layout: Option<String>,
    /// Whether `layout:` is written, so `shared/documents/layout.html`
    /// isn't the layout even when it names one that isn't there.
    pub names_layout: bool,
    /// The connection `connection:` names, as written, and where (chunk
    /// C6b); [`connection`] says whether its package provides
    /// `documents`.
    pub connection: Option<(String, Span)>,
    pub problems: Vec<Diagnostic>,
}

/// Every document, and the layout in use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub documents: Vec<DocumentFacts>,
    /// The layout every document is wrapped in, when there is one.
    pub layout: Option<String>,
    pub problems: Vec<Diagnostic>,
}

impl Analysis {
    /// The document whose template is at `path`.
    pub fn document_of(&self, path: &str) -> Option<&DocumentFacts> {
        self.documents
            .iter()
            .find(|document| document.html.as_deref() == Some(path))
    }
}

/// What a document's template is checked and lowered with (area 16,
/// "Documents"): its callable takes the document, unpacked into the
/// names its template reads, and hands what it writes to the layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentShape {
    /// The document's type, by the name the tables know it.
    pub canonical: String,
    /// The layout's callable, when there is a layout.
    pub layout: Option<Key>,
}

fn is_document(symbol: &Symbol) -> bool {
    symbol.kind == ItemKind::Type(Base::Document)
        && !symbol.test
        && symbol.library.is_none()
        && symbol.provided.is_none()
        && symbol.ownership.package().is_none()
}

/// The folder a path is in, with its `/`, or nothing at the root.
fn folder_of(path: &str) -> &str {
    path.rfind('/')
        .and_then(|at| path.get(..=at))
        .unwrap_or_default()
}

fn settings_invalid(title: impl Into<String>, span: Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::DOCUMENTS_SETTINGS_INVALID, title).at(span, label.to_string())
}

/// `application { documents: { layout: connection: } }`: the layout
/// named, a `.html` file in `shared/documents/` that is there, and the
/// connection that makes PDFs (chunk C6b), as written.
#[salsa::tracked(returns(ref))]
pub fn settings(db: &dyn Db, project: Project) -> Settings {
    let mut out = Settings::default();
    let records = project.records(db);
    for (path, key, member) in crate::emails::application(db, project) {
        if name_text(&key).as_deref() != Some(NAMESPACE) {
            continue;
        }
        let Some(block) = member.block() else {
            let span = member.value().map_or_else(
                || node_span(&path, member.syntax()),
                |value| node_span(&path, value.syntax()),
            );
            out.problems.push(
                settings_invalid("`documents:` isn't a section", span, "not `{ ... }`")
                    .reason("`documents:` is a section: `documents: { layout: \"shared/documents/letterhead.html\" }` names the layout every document is wrapped in.")
                    .next("Write `documents: { layout: \"shared/documents/<file>.html\" }`, or leave `documents:` out to use `shared/documents/layout.html`"),
            );
            continue;
        };
        for (setting, value) in tree::members(Some(block)) {
            let span = node_span(&path, setting.syntax());
            let written = name_text(&setting).unwrap_or_default();
            match written.as_str() {
                "layout" => {
                    out.names_layout = true;
                    let at = value
                        .value()
                        .map_or_else(|| span.clone(), |v| node_span(&path, v.syntax()));
                    let named = value.value().as_ref().and_then(crate::emails::literal_text);
                    let Some(named) = named else {
                        out.problems.push(
                            settings_invalid("`layout:` isn't a file's path", at, "not a path")
                                .reason("`layout:` names the document layout by its path in the project, a `.html` file in `shared/documents/`, written as text.")
                                .next("Write `layout: \"shared/documents/<file>.html\"`"),
                        );
                        continue;
                    };
                    let file = named.strip_prefix(SHARED_FOLDER).unwrap_or_default();
                    if file.is_empty()
                        || file.contains('/')
                        || !jadpo_db::is_document_template(&named)
                    {
                        out.problems.push(
                            settings_invalid(
                                format!("`{named}` isn't in `shared/documents/`"),
                                at,
                                "not a document layout",
                            )
                            .reason("The document layout is a `.html` file in `shared/documents/`, which holds only it, so every domain's documents are wrapped in the same one.")
                            .next(format!(
                                "Move the layout to `shared/documents/{}` and name it there",
                                named.rsplit('/').next().unwrap_or(&named)
                            )),
                        );
                        continue;
                    }
                    if !records.iter().any(|record| record.path == named) {
                        out.problems.push(
                            settings_invalid(
                                format!("`layout:` names `{named}`, which doesn't exist"),
                                at,
                                "no such file",
                            )
                                .reason("`layout:` names the file every document is wrapped in, so it must exist.")
                                .next(format!(
                                    "Create `{named}`, reading `{{{{ content }}}}` where each document goes, or name a layout that is there"
                                )),
                        );
                        continue;
                    }
                    out.layout = Some(named);
                }
                // The connection that makes PDFs (chunk C6b): checked
                // against its package's mapping in [`connection_problems`].
                "connection" => {
                    let at = value
                        .value()
                        .map_or_else(|| span.clone(), |v| node_span(&path, v.syntax()));
                    match value.value() {
                        Some(jadpo_syntax::ast::Expr::NameRef(name)) => {
                            out.connection = tree::name_ref_text(&name).map(|name| (name, at));
                        }
                        _ => out.problems.push(
                            settings_invalid("`connection:` isn't a connection's name", at, "not a connection")
                                .reason("`connection:` names the connection in `app.jadpo` that turns each document's HTML into a PDF, one whose package provides `documents`.")
                                .next("Write `connection: <name>`, a connection whose package has `provides/documents.jadpo`"),
                        ),
                    }
                }
                _ => {
                    let near = nearest(&written, KEYS);
                    let problem = settings_invalid(
                        format!("`{written}` isn't something `documents:` holds"),
                        span.clone(),
                        "not a setting",
                    )
                    .reason("`documents:` holds `layout:`, the document layout's path, and `connection:`, the connection that makes PDFs.");
                    out.problems.push(match near {
                        Some(near) => problem
                            .next(format!("Use `{near}` instead of `{written}`"))
                            .edit(span, near),
                        None => problem.next(format!("Remove `{written}` from `documents:`")),
                    });
                }
            }
        }
    }
    out
}

/// Every document and its template, and the layout in use.
#[salsa::tracked(returns(ref))]
pub fn analysis(db: &dyn Db, project: Project) -> Analysis {
    let mut out = Analysis::default();
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| is_document(symbol))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    let records = project.records(db);
    let exists = |path: &str| records.iter().any(|record| record.path == path);
    let mut claimed: Vec<String> = Vec::new();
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
        let name_span = decl.name().map_or_else(
            || node_span(&symbol.path, decl.syntax()),
            |name| node_span(&symbol.path, name.syntax()),
        );
        let written: Vec<(String, Span)> = tree::members(decl.member_list())
            .into_iter()
            .filter_map(|(name, _)| {
                Some((
                    tree::name_text(&name)?,
                    node_span(&symbol.path, name.syntax()),
                ))
            })
            .collect();
        let lookup = Lookup::within(db, project, &symbol.ownership);
        let canonical = lookup.canonical_name(&symbol.name);
        let defs = match lookup.def(&canonical) {
            Some(Def::Fields { fields, .. }) => fields.clone(),
            _ => Vec::new(),
        };
        let mut fields: Vec<(String, Ty, Span)> = Vec::new();
        for field in &defs {
            let span = written
                .iter()
                .find(|(name, _)| *name == field.name)
                .map_or_else(|| name_span.clone(), |(_, span)| span.clone());
            // Its template is given the locale it is rendered in by that
            // name.
            if field.name == "locale" {
                out.problems.push(
                    Diagnostic::new(
                        &rule::TYPE_DUPLICATE_FIELD,
                        format!("`{}` declares `locale`, which every document is rendered in", symbol.name),
                    )
                    .at(span, "already a name its template reads")
                    .reason("A document's template reads `locale`, the locale `documents.html(document, locale:)` renders it in, beside the fields it declares.")
                    .next("Remove `locale`; pass the locale to `documents.html` as `locale:`"),
                );
                continue;
            }
            fields.push((field.name.clone(), field.declared.clone(), span));
        }
        let stem = format!("{}{}", folder_of(&symbol.path), to_snake(&symbol.name));
        let html = format!("{stem}.html");
        claimed.push(html.clone());
        let html = exists(&html).then_some(html);
        if html.is_none() {
            let file = to_snake(&symbol.name);
            out.problems.push(
                Diagnostic::new(
                    &rule::EMAIL_TEMPLATE_MISSING,
                    format!("`{}` has no template", symbol.name),
                )
                .at(name_span.clone(), "nothing to render")
                .reason(format!(
                    "A document's words live beside its type in `{file}.html`, its HTML, reading its fields inside `{{{{ }}}}` as an email's templates do."
                ))
                .next(format!(
                    "Create `{stem}.html` beside `{}`",
                    symbol.path.rsplit('/').next().unwrap_or(&symbol.path)
                )),
            );
        }
        out.documents.push(DocumentFacts {
            canonical,
            type_name: symbol.name.clone(),
            path: symbol.path.clone(),
            name_span,
            ownership: symbol.ownership.clone(),
            html,
            fields,
        });
    }
    let settings = settings(db, project);
    out.layout = if settings.names_layout {
        settings.layout.clone()
    } else {
        exists(LAYOUT).then(|| LAYOUT.to_string())
    };
    // A template that belongs to no document, and a file in
    // `shared/documents/` that isn't the layout in use.
    for record in records {
        let path = &record.path;
        if !jadpo_db::is_document_template(path)
            || claimed.contains(path)
            || out.layout.as_deref() == Some(path.as_str())
            || settings.layout.as_deref() == Some(path.as_str())
        {
            continue;
        }
        let file = path.rsplit('/').next().unwrap_or(path);
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let first = record
            .text
            .as_deref()
            .unwrap_or("")
            .lines()
            .next()
            .map_or(0, str::len);
        let at = Span::new(path, 0, u32::try_from(first).unwrap_or(0));
        let diagnostic = if path.starts_with(SHARED_FOLDER) {
            Diagnostic::new(
                &rule::EMAIL_TEMPLATE_MISSING,
                format!("`{file}` isn't the document layout"),
            )
            .at(at, "not the layout")
            .reason("`shared/documents/` holds only the document layout every document is wrapped in: `layout.html`, or the file `documents: { layout: }` names. A document's own template sits beside its type in its domain's `documents/`.")
            .next(format!(
                "Name it in `documents: {{ layout: \"{path}\" }}`, or move it beside the document it belongs to, or remove it"
            ))
        } else {
            let type_name = crate::case::to_camel(stem);
            Diagnostic::new(
                &rule::EMAIL_TEMPLATE_MISSING,
                format!("`{file}` belongs to no document"),
            )
            .at(at, "no type beside it")
            .reason(format!(
                "A document's template sits beside its `type X = Document {{ ... }}`, named after it, so nothing renders `{file}` until a `{type_name}` is declared in `{}{stem}.jadpo`.",
                folder_of(path)
            ))
            .next(format!(
                "Declare `type {type_name} = Document {{ ... }}` beside it, or remove the file"
            ))
        };
        out.problems.push(diagnostic);
    }
    out.documents.sort_by(|a, b| a.canonical.cmp(&b.canonical));
    out
}

/// The key of the layout's callable.
pub fn layout_key() -> Key {
    Key::new(Kind::Function, &format!("{LAYOUT_LABEL} html"))
}

/// What the template at `path` is checked against, when it is a
/// document's or the document layout.
pub fn template_host(db: &dyn Db, project: Project, path: &str) -> Option<TemplateHost> {
    let analysis = analysis(db, project);
    let lookup = Lookup::new(db, project);
    let std = |name: &str| lookup.resolve_std(&TypeRef::Path(vec![name.to_string()], Vec::new()));
    if analysis.layout.as_deref() == Some(path) {
        let at = Span::new(path, 0, 0);
        return Some(TemplateHost {
            host: Host::DocumentLayout,
            html: true,
            names: vec![
                ("content".to_string(), std("Html"), at.clone()),
                ("locale".to_string(), std(jadpo_std::LOCALE), at),
            ],
            ownership: Ownership::Shared,
            label: format!("{LAYOUT_LABEL} html"),
            document: None,
            plain: None,
            links: BTreeMap::new(),
            swaps: Vec::new(),
        });
    }
    let document = analysis.document_of(path)?;
    let mut names = vec![(
        "locale".to_string(),
        std(jadpo_std::LOCALE),
        document.name_span.clone(),
    )];
    names.extend(document.fields.iter().cloned());
    Some(TemplateHost {
        host: Host::Document(document.canonical.clone()),
        html: true,
        names,
        ownership: document.ownership.clone(),
        label: format!("{LABEL}{}", document.name()),
        document: Some(DocumentShape {
            canonical: document.canonical.clone(),
            layout: analysis.layout.as_ref().map(|_| layout_key()),
        }),
        plain: None,
        links: BTreeMap::new(),
        swaps: Vec::new(),
    })
}

/// Every document template's path, then the layout's.
pub fn template_paths(db: &dyn Db, project: Project) -> Vec<String> {
    let analysis = analysis(db, project);
    analysis
        .documents
        .iter()
        .filter_map(|document| document.html.clone())
        .chain(analysis.layout.clone())
        .collect()
}

/// The key of the callable `documents.html` renders a value of `ty` with,
/// when `ty` is one of the application's documents.
pub fn document_key(db: &dyn Db, project: Project, ty: &Ty) -> Option<Key> {
    let Ty::Named(name) = ty else {
        return None;
    };
    analysis(db, project)
        .documents
        .iter()
        .find(|document| &document.canonical == name)
        .map(DocumentFacts::key)
}

/// Every problem with the project's documents: its settings, its
/// templates and what they read, and a field nothing writes.
#[salsa::tracked(returns(ref))]
pub fn problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    out.extend(settings(db, project).problems.iter().cloned());
    out.extend(connection_problems(db, project));
    out.extend(route_problems(db, project));
    out.extend(analysis(db, project).problems.iter().cloned());
    for path in template_paths(db, project) {
        out.extend(
            crate::types::template_body(db, project, Name::new(db, path))
                .problems
                .iter()
                .cloned(),
        );
    }
    out.extend(unused_fields(db, project));
    out
}

/// The connection `documents: { connection: }` names, as written, read
/// from the syntax alone, so the connections' own reading can tell it
/// needs no `domains:` without reading this section's settings.
pub fn written_connection(db: &dyn Db, project: Project) -> Option<String> {
    crate::emails::application(db, project)
        .into_iter()
        .filter(|(_, key, _)| name_text(key).as_deref() == Some(NAMESPACE))
        .flat_map(|(_, _, member)| tree::members(member.block()))
        .find(|(key, _)| name_text(key).as_deref() == Some("connection"))
        .and_then(|(_, member)| member.value())
        .map(|value| tree::written(value.syntax()))
}

/// The connection PDFs are made through (chunk C6b): the one `documents:
/// { connection: }` names, when its package provides `documents` with a
/// mapping that reads.
pub fn connection(db: &dyn Db, project: Project) -> Option<String> {
    let (name, _) = settings(db, project).connection.as_ref()?;
    crate::documents_mapping::mapping_of(db, project, name)?;
    Some(name.clone())
}

/// `documents.settings_invalid` where `documents: { connection: }` names
/// a connection whose package doesn't provide `documents` (area 11,
/// "One `connections:` block").
fn connection_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let Some((name, span)) = settings(db, project).connection.clone() else {
        return Vec::new();
    };
    let packages = &crate::connections::package_connections(db, project).connections;
    let mappings = crate::documents_mapping::mappings(db, project);
    let found = packages.iter().find(|known| known.name == name);
    match found {
        // Its mapping's own problems are reported where it is written.
        Some(known)
            if mappings.of.contains_key(&known.folder)
                || mappings.broken.contains(&known.folder) =>
        {
            Vec::new()
        }
        Some(known) => vec![
            settings_invalid(
                format!("`{name}`'s package doesn't provide `documents`"),
                span,
                "no `provides/documents.jadpo`",
            )
            .reason(format!(
                "`connection:` names the connection that turns each document's HTML into a PDF, so its package maps the `documents` capability onto one of its operations in `provides/documents.jadpo`; `{}` has no such mapping.",
                known.folder
            ))
            .next("Name a connection whose package provides `documents`, or add the mapping to the package"),
        ],
        None => {
            let names: Vec<&str> = packages.iter().map(|known| known.name.as_str()).collect();
            let problem = settings_invalid(
                format!("`connection:` names `{name}`, which isn't a package's connection"),
                span.clone(),
                "no such package connection",
            )
            .reason("`connection:` names the connection in `app.jadpo` that turns each document's HTML into a PDF, a connection to a package that provides `documents`; no built-in driver makes PDFs.");
            vec![match nearest(&name, names.iter().copied()) {
                Some(near) => problem
                    .next(format!("Use `{near}` instead of `{name}`"))
                    .edit(span, near),
                None => problem.next(format!(
                    "Add a connection `{name}` to `app.jadpo`, to a package that provides `documents`"
                )),
            }]
        }
    }
}

/// `documents.pdf_in_route`: a `documents.pdf` call a route's action
/// reaches, itself or through the actions, functions and queries it calls
/// (area 16, "Documents"; chunk C6b). Rendering is heavy work, so it runs
/// in a subscriber; each call is reported once, naming the first route
/// found, in the order the graph holds them.
fn route_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    use jadpo_graph::EdgeKind;
    use jadpo_graph::body::{Callee, Expr, Node};
    let graph = crate::graph::graph(db, project);
    let bodies = crate::deployables::bodies(db, project);
    let rendering: BTreeSet<&Key> = bodies
        .iter()
        .filter(|(_, body)| {
            body.calls()
                .any(|(_, callee)| matches!(callee, Callee::Pdf { .. }))
        })
        .map(|(key, _)| key)
        .collect();
    if rendering.is_empty() {
        return Vec::new();
    }
    let mut reported: BTreeSet<Key> = BTreeSet::new();
    let mut out = Vec::new();
    for id in graph.ids() {
        let route = graph.node(id);
        if route.kind != Kind::Route {
            continue;
        }
        for run in graph.outgoing(id, EdgeKind::Runs) {
            let action = graph.node(run).name.clone();
            let mut pending = vec![run];
            let mut seen = BTreeSet::new();
            while let Some(at) = pending.pop() {
                if !seen.insert(at) {
                    continue;
                }
                pending.extend(graph.outgoing(at, EdgeKind::Calls));
                let node = graph.node(at);
                if !rendering.contains(&node.key) || !reported.insert(node.key.clone()) {
                    continue;
                }
                let (Some(body), Some(place)) = (bodies.get(&node.key), &node.place) else {
                    continue;
                };
                for site in &body.sites {
                    let Node::Expr(Expr::Call {
                        callee: Callee::Pdf { .. },
                        ..
                    }) = &site.node
                    else {
                        continue;
                    };
                    let span = Span::new(&place.file, site.start, site.end);
                    let mut problem = Diagnostic::new(
                        &rule::DOCUMENTS_PDF_IN_ROUTE,
                        format!("`documents.pdf` is reached from route `{}`", route.name),
                    )
                    .at(span, "renders a PDF while a client waits");
                    if let Some(at) = &route.place {
                        problem = problem.also(
                            Span::new(&at.file, at.start, at.end),
                            format!("runs `{action}`"),
                        );
                    }
                    out.push(
                        problem
                            .reason("Rendering a PDF is slow work through an outside service, so it runs in a subscriber, never while a route's client waits: a slow render would hold the request past its deadline, and a provider's cap on renders at once would make clients queue.")
                            .next(format!(
                                "Have `{action}` emit an event, and render the PDF in a subscriber of it, keeping the bytes with `put`; the route answers `202`"
                            )),
                    );
                }
            }
        }
    }
    out
}

/// `email.field_unused`: a document's field its template never reads.
fn unused_fields(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for document in &analysis(db, project).documents {
        let Some(path) = &document.html else {
            continue;
        };
        let checked = crate::types::template_body(db, project, Name::new(db, path.clone()));
        if !checked.problems.is_empty() {
            continue;
        }
        let read = reads(&checked.body);
        for (name, _, span) in &document.fields {
            if read.contains(name) {
                continue;
            }
            out.push(
                Diagnostic::new(
                    &rule::EMAIL_FIELD_UNUSED,
                    format!("`{}.{name}` is written nowhere", document.type_name),
                )
                .at(span.clone(), "its template doesn't write it")
                .reason(format!(
                    "A document's fields are what its template reads, so a field it doesn't read is passed for nothing, or is a value the template was meant to show; `{}` doesn't read `{name}`.",
                    path.rsplit('/').next().unwrap_or(path)
                ))
                .next(format!(
                    "Read `{name}` in the template, or remove it from `{}`",
                    document.type_name
                )),
            );
        }
    }
    out
}

/// The names a document's template reads: every local its body reads but
/// the document it is given, whose fields it unpacks first.
fn reads(body: &jadpo_graph::body::Body) -> BTreeSet<String> {
    let document = body.params.first().copied();
    body.sites
        .iter()
        .filter_map(|site| match &site.node {
            jadpo_graph::body::Node::Expr(jadpo_graph::body::Expr::Local(local))
                if Some(*local) != document =>
            {
                Some(body.local(*local).name.clone())
            }
            _ => None,
        })
        .collect()
}
