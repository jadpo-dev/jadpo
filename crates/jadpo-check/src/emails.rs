//! Email (area 16, "Email"; chunk 7.3): an email is a `type X =
//! EmailMessage { ... }` in a domain's `emails/` folder, its words in
//! `<name>.html` and `<name>.txt` beside it, sent by emitting it through
//! the connection `application { email: }` names.
//!
//! - [`settings`]: `application { email: { connection: from: } }` and
//!   `display_name:`.
//! - [`smtp_connections`]: each connection with `driver: Driver.smtp`, its
//!   `host:`, `port:` and `credential: { username: password: }` (area 11's
//!   settings for the driver, chosen in chunk 7.3).
//! - [`analysis`]: every email with its templates, the shared layout in
//!   `shared/emails/`, and a template with no email or an email with
//!   none.
//! - [`template_host`]: what a template is checked against, which
//!   [`crate::types::template_body`] reads: the email's fields, or the
//!   layout's `content`, `subject` and `locale`.
//! - [`email_problems`]: all of the above, each template's own, a field
//!   nothing writes (declinable), and an email emitted with no
//!   connection to send it.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Base, Db, ItemKind, Ownership, Project, Symbol, symbols};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Key;
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::case::to_snake;
use crate::config::{config, singletons};
use crate::data::ConnectionKind;
use crate::lookups::{Lookup, Name, file_at};
use crate::tree::{self, name_text, node_span};
use crate::types::{Def, Prim, Ty, TypeRef, TypeView};

/// The shared layout's files (area 16, "Level 3: branding").
pub const LAYOUT_HTML: &str = "shared/emails/layout.html";
pub const LAYOUT_TEXT: &str = "shared/emails/layout.txt";

/// The keys `email:` takes, and those it must.
const EMAIL_KEYS: [&str; 3] = ["connection", "from", "bulk"];
const EMAIL_NEEDED: [&str; 2] = ["connection", "from"];

/// The keys `email: { bulk: }` takes (area 16, "Bulk mail"; chunk L2e).
const BULK_KEYS: [&str; 5] = ["connection", "from", "store", "signing_key", "link"];

/// The keys a connection with `driver: Driver.smtp` takes.
const SMTP_KEYS: [&str; 4] = ["driver", "host", "port", "credential"];

/// Where `email: { from: }` comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sender {
    /// `config.<name>`, an `Email` setting.
    Setting(String),
    /// An address written out.
    Address(String),
}

/// `application { email: display_name: }`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The connection `email: { connection: }` names, when it sends email.
    pub connection: Option<String>,
    pub from: Option<Sender>,
    /// `display_name:`, the application's name as its readers see it.
    pub display_name: Option<String>,
    /// Whether `email:` is written at all.
    pub written: bool,
    /// `email: { bulk: }`, when it is written (chunk L2e).
    pub bulk: Option<Bulk>,
    pub problems: Vec<Diagnostic>,
}

/// `email: { bulk: { connection: from: store: signing_key: link: } }`
/// (area 16, "Bulk mail"; chunk L2e): how bulk mail is sent, and how its
/// unsubscribes are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bulk {
    /// The connection every bulk email goes through.
    pub connection: Option<String>,
    /// Who bulk mail is from: `email: { from: }`'s when it gives none.
    pub from: Option<Sender>,
    /// The database the unsubscribes are kept in: the only one when it
    /// names none.
    pub store: Option<String>,
    /// The `SigningKey` setting its links are signed with.
    pub signing_key: Option<String>,
    /// The frontend's page its visible link opens.
    pub link: String,
    /// Where `bulk:` is written.
    pub span: Span,
}

/// Where an SMTP server's name comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SmtpHost {
    Setting(String),
    Written(String),
}

/// A connection with `driver: Driver.smtp`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Smtp {
    pub name: String,
    pub host: Option<SmtpHost>,
    pub port: u16,
    /// The settings `credential: { username: password: }` reads.
    pub username: Option<String>,
    pub password: Option<String>,
}

/// Every SMTP connection, and what is wrong with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmtpConnections {
    pub list: Vec<Smtp>,
    pub problems: Vec<Diagnostic>,
}

/// One email type and its templates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmailFacts {
    /// The name the checker's tables know it by.
    pub canonical: String,
    /// As written in its file.
    pub type_name: String,
    /// The `.jadpo` file declaring it.
    pub path: String,
    pub name_span: Span,
    pub ownership: Ownership,
    /// Its subject's key in its domain's language files: `welcome_email`.
    pub subject: String,
    /// Its templates that exist: `<name>.html` and `<name>.txt`.
    pub html: Option<String>,
    pub text: Option<String>,
    /// Its fields, `to` and `locale` first, with their types and where
    /// each is written (its type's name for the two every email has).
    pub fields: Vec<(String, Ty, Span)>,
    /// Its fields sending files, each one or several attachments: a
    /// `File`, a `FileContents`, or a list, set or map of them.
    pub attachments: Vec<String>,
    /// Its fields holding a file no email would send, reported as that.
    pub unattached: Vec<String>,
    /// Each attachment with its `max_size:` in bytes, when it gives one,
    /// and where it is written (chunk 7.3c): for a field of several, the
    /// most its files hold in all.
    pub attachment_sizes: Vec<(String, Option<u64>, Span)>,
    /// Whether it is bulk mail, a `BulkEmailMessage` (chunk L2e).
    pub bulk: bool,
}

impl EmailFacts {
    /// The scope its subject is worded in: its domain, or `shared`.
    pub fn scope(&self) -> Option<String> {
        crate::translations::scope_of(&self.ownership)
    }

    /// Its templates, the HTML first.
    pub fn templates(&self) -> impl Iterator<Item = &String> {
        self.html.iter().chain(&self.text)
    }
}

/// One partial and its templates (area 16, "Email"; chunk 7.3c): a
/// `type Name = EmailPartial { ... }` in `shared/emails/` or a domain's
/// `emails/`, included from a template with its fields by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialFacts {
    /// The name the checker's tables know it by.
    pub canonical: String,
    /// As written in its file.
    pub type_name: String,
    /// How a template includes it: `button`.
    pub called: String,
    /// The `.jadpo` file declaring it.
    pub path: String,
    pub name_span: Span,
    pub ownership: Ownership,
    /// Its templates that exist: `<name>.html` and `<name>.txt`.
    pub html: Option<String>,
    pub text: Option<String>,
    /// Its fields, `locale` first, with their types and where each is
    /// written (its type's name for `locale`, which it is given).
    pub fields: Vec<(String, Ty, Span)>,
    /// Its fields holding a file, reported as that.
    pub unattached: Vec<String>,
}

impl PartialFacts {
    /// Its templates, the HTML first.
    pub fn templates(&self) -> impl Iterator<Item = &String> {
        self.html.iter().chain(&self.text)
    }

    /// How a log names it: `shared.Button`, `accounts.Signature`.
    pub fn name(&self) -> String {
        match crate::translations::scope_of(&self.ownership) {
            Some(scope) => format!("{scope}.{}", self.type_name),
            None => self.type_name.clone(),
        }
    }

    /// The key of the callable its template of either kind became.
    pub fn key(&self, html: bool) -> Key {
        Key::new(
            jadpo_graph::Kind::Function,
            &partial_label(&self.name(), html),
        )
    }
}

/// How a partial's template's callable is named: `email partial
/// shared.Button html`.
pub fn partial_label(name: &str, html: bool) -> String {
    format!(
        "{PARTIAL_LABEL}{name} {}",
        if html { "html" } else { "text" }
    )
}

/// What every partial's callable is named after.
pub const PARTIAL_LABEL: &str = "email partial ";

/// Every email and the shared layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub emails: Vec<EmailFacts>,
    /// Every partial, in canonical order.
    pub partials: Vec<PartialFacts>,
    /// The layout's files that exist.
    pub layout_html: Option<String>,
    pub layout_text: Option<String>,
    pub problems: Vec<Diagnostic>,
}

impl Analysis {
    /// The email whose template is at `path`.
    pub fn email_of(&self, path: &str) -> Option<&EmailFacts> {
        self.emails
            .iter()
            .find(|email| email.templates().any(|template| template == path))
    }

    /// The partial whose template is at `path`.
    pub fn partial_of(&self, path: &str) -> Option<&PartialFacts> {
        self.partials
            .iter()
            .find(|partial| partial.templates().any(|template| template == path))
    }

    /// The partial a template includes as `called`, wherever it is.
    pub fn partial_called(&self, called: &str) -> Option<&PartialFacts> {
        self.partials
            .iter()
            .find(|partial| partial.called == called)
    }
}

/// What a template is written for (area 16).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    /// An email's `.html` or `.txt`, by the name the tables know its type.
    Email(String),
    /// A partial's, likewise (chunk 7.3c).
    Partial(String),
    /// The shared layout.
    Layout,
    /// A document's `.html`, by the name the tables know its type (area
    /// 16, "Documents"; chunk C6).
    Document(String),
    /// The document layout.
    DocumentLayout,
    /// A component's `.html`, by the component's name (area 22, "An app's
    /// own components").
    Component(String),
}

/// What one template is checked against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateHost {
    pub host: Host,
    /// Whether it is HTML, whose values are escaped, rather than text.
    pub html: bool,
    /// The names it may read, in order: what its callable is given.
    pub names: Vec<(String, Ty, Span)>,
    /// Who owns it, for what it may name.
    pub ownership: Ownership,
    /// How its callable is named: `email accounts.WelcomeEmail html`.
    pub label: String,
    /// For a document's template, the document its callable is given and
    /// the layout it hands what it writes to (chunk C6).
    pub document: Option<crate::documents::DocumentShape>,
    /// For a component's template, where each value starts that is written
    /// plainly, in an attribute nobody is read.
    pub plain: Option<BTreeSet<u32>>,
    /// For a component's template, where each value starts that is all an
    /// attribute leads to, with the attribute: only a file's own link.
    pub links: BTreeMap<u32, String>,
    /// For a component's template, what is written in place of some of its
    /// own text, in order: where one of the app's pictures is served.
    pub swaps: Vec<Swap>,
}

/// Text written in place of a template's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

impl TemplateHost {
    /// What the template is written for, in the reader's words.
    pub fn noun(&self) -> &'static str {
        match self.host {
            Host::Document(_) | Host::DocumentLayout => "document",
            Host::Component(_) => "component",
            _ => "email",
        }
    }

    /// Where the values its template writes are worked out.
    pub fn made(&self) -> &'static str {
        match self.host {
            Host::Document(_) | Host::DocumentLayout => "built",
            Host::Component(_) => "given its data",
            _ => "emitted",
        }
    }
}

/// Whether a symbol is an email type the application sends.
fn is_email(symbol: &Symbol) -> bool {
    symbol.kind == ItemKind::Type(Base::EmailMessage) && is_app_own(symbol)
}

/// Whether a symbol is one of the application's email partials.
fn is_partial(symbol: &Symbol) -> bool {
    symbol.kind == ItemKind::Type(Base::EmailPartial) && is_app_own(symbol)
}

fn is_app_own(symbol: &Symbol) -> bool {
    !symbol.test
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

/// The `application { }` block's members, with the file they are in.
pub(crate) fn application(db: &dyn Db, project: Project) -> Vec<(String, ast::Name, ast::Member)> {
    singletons(db, project, "application")
        .into_iter()
        .flat_map(|found| {
            tree::members(found.list.clone())
                .into_iter()
                .map(move |(key, member)| (found.path.clone(), key, member))
        })
        .collect()
}

fn settings_invalid(title: impl Into<String>, span: Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::EMAIL_SETTINGS_INVALID, title).at(span, label.to_string())
}

/// `config.<name>` as the name it reads.
pub(crate) fn reads(value: &ast::Expr) -> Option<String> {
    let (first, rest) = tree::dotted(value)?;
    if tree::name_ref_text(&first).as_deref() != Some("config") || rest.len() != 1 {
        return None;
    }
    tree::name_ref_text(&rest[0])
}

/// The text a literal is, `"..."`.
pub(crate) fn literal_text(value: &ast::Expr) -> Option<String> {
    match crate::types::Const::from_expr(value) {
        crate::types::Const::Str(text) => Some(text),
        _ => None,
    }
}

/// The connection `application { email: { connection: } }` names, as
/// written, read from the syntax alone so that reading connections can
/// ask it (chunk 7.3c).
pub fn written_connection(db: &dyn Db, project: Project) -> Option<String> {
    application(db, project)
        .into_iter()
        .filter(|(_, key, _)| name_text(key).as_deref() == Some("email"))
        .flat_map(|(_, _, member)| tree::members(member.block()))
        .find(|(key, _)| name_text(key).as_deref() == Some("connection"))
        .and_then(|(_, member)| member.value())
        .map(|value| tree::written(value.syntax()))
}

/// The connection `email: { bulk: { connection: } }` names, as written,
/// read from the syntax alone, as [`written_connection`] is (chunk L2e).
pub fn written_bulk_connection(db: &dyn Db, project: Project) -> Option<String> {
    application(db, project)
        .into_iter()
        .filter(|(_, key, _)| name_text(key).as_deref() == Some("email"))
        .flat_map(|(_, _, member)| tree::members(member.block()))
        .filter(|(key, _)| name_text(key).as_deref() == Some("bulk"))
        .flat_map(|(_, member)| tree::members(member.block()))
        .find(|(key, _)| name_text(key).as_deref() == Some("connection"))
        .and_then(|(_, member)| member.value())
        .map(|value| tree::written(value.syntax()))
}

/// The connection an email whose type's identity key is `event` goes
/// through: `bulk:`'s for bulk mail, `email:`'s for the rest.
pub fn connection_of(db: &dyn Db, project: Project, event: &Key) -> Option<String> {
    let settings = settings(db, project);
    if bulk_keys(db, project).contains(event) {
        settings.bulk.as_ref()?.connection.clone()
    } else {
        settings.connection.clone()
    }
}

/// The database `email: { bulk: }` keeps its unsubscribes in, read from
/// the syntax and the connections alone, so the schema can ask it (chunk
/// L2e): its `store:`, or the only database.
pub fn bulk_store(db: &dyn Db, project: Project) -> Option<String> {
    let bulk = application(db, project)
        .into_iter()
        .filter(|(_, key, _)| name_text(key).as_deref() == Some("email"))
        .flat_map(|(_, _, member)| tree::members(member.block()))
        .find(|(key, _)| name_text(key).as_deref() == Some("bulk"))?
        .1;
    let connections = crate::data::connections(db, project);
    let written = tree::members(bulk.block())
        .into_iter()
        .find(|(key, _)| name_text(key).as_deref() == Some("store"))
        .and_then(|(_, member)| member.value())
        .map(|value| tree::written(value.syntax()));
    match written {
        Some(store) => connections
            .kind(&store)
            .is_some_and(ConnectionKind::is_database)
            .then_some(store),
        None => match connections.databases().as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        },
    }
}

/// `application { email: display_name: }`.
#[salsa::tracked(returns(ref))]
pub fn settings(db: &dyn Db, project: Project) -> Settings {
    let mut out = Settings::default();
    let connections = crate::data::connections(db, project);
    let lookup = Lookup::new(db, project);
    for (path, key, member) in application(db, project) {
        match name_text(&key).as_deref() {
            Some("display_name") => {
                let span = member.value().map_or_else(
                    || node_span(&path, member.syntax()),
                    |value| node_span(&path, value.syntax()),
                );
                match member.value().as_ref().and_then(literal_text) {
                    Some(name) if !name.trim().is_empty() && !name.contains(['\n', '\r']) => {
                        out.display_name = Some(name);
                    }
                    _ => out.problems.push(
                        settings_invalid("`display_name:` must be the application's name, written out", span, "not a name")
                            .reason("`display_name:` is the application's name as its readers see it, in emails' layouts and Jadpo's own wording: plain text on one line, written in `app.jadpo`.")
                            .next("Write `display_name: \"Acme\"`, the name its readers know it by"),
                    ),
                }
            }
            Some("email") => {
                out.written = true;
                let Some(block) = member.block() else {
                    out.problems.push(
                        settings_invalid("`email:` holds no block", node_span(&path, member.syntax()), "not a block")
                            .reason("`email: { connection: <name>  from: config.<name> }` names the connection every email goes through and the address it is from.")
                            .next("Write `email: { connection: mail  from: config.mail_sender }`"),
                    );
                    continue;
                };
                let mut given = BTreeSet::new();
                for (setting, entry) in tree::members(Some(block)) {
                    let name = name_text(&setting).unwrap_or_default();
                    let span = entry.value().map_or_else(
                        || node_span(&path, entry.syntax()),
                        |value| node_span(&path, value.syntax()),
                    );
                    if !EMAIL_KEYS.contains(&name.as_str()) {
                        out.problems.push(
                            settings_invalid(format!("`{name}` isn't an email setting"), node_span(&path, setting.syntax()), "not a setting")
                                .reason("`email:` holds `connection:`, the connection every email goes through, and `from:`, the address they are from; anything a provider offers besides is the connection's own setting.")
                                .next(format!("Remove `{name}:`")),
                        );
                        continue;
                    }
                    given.insert(name.clone());
                    if name == "bulk" {
                        out.bulk = Some(bulk(
                            db,
                            project,
                            &path,
                            &setting,
                            &entry,
                            &mut out.problems,
                        ));
                        continue;
                    }
                    let Some(value) = entry.value() else { continue };
                    if name == "connection" {
                        let written = tree::written(value.syntax());
                        let package = connections.kind(&written) == Some(ConnectionKind::Package);
                        let provides = package
                            && crate::connections::package_connections(db, project)
                                .connections
                                .iter()
                                .find(|known| known.name == written)
                                .is_some_and(|known| {
                                    let mappings = crate::mail::mappings(db, project);
                                    mappings.of.contains_key(&known.folder)
                                        || mappings.broken.contains(&known.folder)
                                });
                        match connections.kind(&written) {
                            Some(ConnectionKind::Smtp) => out.connection = Some(written),
                            // A mail package (chunk 7.3c): one whose
                            // mapping doesn't read is reported there.
                            Some(ConnectionKind::Package) if provides => {
                                out.connection = Some(written);
                            }
                            found => {
                                let smtp: Vec<String> = connections
                                    .declared
                                    .iter()
                                    .filter(|(_, kind)| *kind == ConnectionKind::Smtp)
                                    .map(|(name, _)| format!("`{name}`"))
                                    .collect();
                                let what = match found {
                                    Some(ConnectionKind::Package) => format!(
                                        "`{written}` is a connection to a package with no `provides/email.jadpo`"
                                    ),
                                    Some(_) => {
                                        format!("`{written}` is a connection that sends no email")
                                    }
                                    None => format!("`{written}` is no connection"),
                                };
                                let reason = if smtp.is_empty() {
                                    format!(
                                        "`email: {{ connection: }}` names a connection that provides `email`: one with `driver: Driver.smtp`, or to a mail package that maps `send` in its `provides/email.jadpo`; {what}, and `app.jadpo` declares none with `driver: Driver.smtp`."
                                    )
                                } else {
                                    format!(
                                        "`email: {{ connection: }}` names a connection that provides `email`: one with `driver: Driver.smtp`, or to a mail package that maps `send` in its `provides/email.jadpo`; {what}. The application's with `driver: Driver.smtp` are {}.",
                                        crate::and_list(&smtp)
                                    )
                                };
                                out.problems.push(
                                    settings_invalid(format!("`connection: {written}` sends no email"), span, "not an email connection")
                                        .reason(reason)
                                        .next("Declare a connection with `driver: Driver.smtp` in `connections:`, and name it here"),
                                );
                            }
                        }
                        continue;
                    }
                    // `from:`: an `Email` setting, or an address written
                    // out on one line.
                    out.from = sender(db, project, &lookup, &value, span, &mut out.problems);
                }
                for needed in EMAIL_NEEDED {
                    if !given.contains(needed) {
                        out.problems.push(
                            settings_invalid(format!("`email:` has no `{needed}:`"), node_span(&path, key.syntax()), "incomplete")
                                .reason("`email:` names `connection:`, the connection every email goes through, and `from:`, the address they are from.")
                                .next(format!("Add `{needed}:` to `email:`")),
                        );
                    }
                }
                // Bulk mail goes through a connection of its own, so its
                // reputation and its provider's stream stay apart from the
                // mail a person waits for (chunk L2e).
                if let Some(bulk) = &mut out.bulk
                    && bulk.connection.is_some()
                    && bulk.connection == out.connection
                {
                    let shared = bulk.connection.take().unwrap_or_default();
                    out.problems.push(
                        settings_invalid(format!("Bulk mail goes through `{shared}`, as every other email does"), bulk.span.clone(), "the same connection")
                            .reason("Bulk mail goes through a connection of its own, so complaints about bulk mail never hold up a sign-in link or a receipt, and a provider's separate stream or account for bulk mail can be used; `bulk: { connection: }` names the one `email: { connection: }` does.")
                            .next("Declare a second connection for bulk mail in `connections:`, and name it in `bulk: { connection: }`"),
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// `from:`'s address: an `Email` setting, or an address written out on
/// one line.
fn sender(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    value: &ast::Expr,
    span: Span,
    problems: &mut Vec<Diagnostic>,
) -> Option<Sender> {
    let headline = "`from:` must be the address every email is from";
    let reason = "`from:` is the address every email is from: an `Email` setting, `config.<name>`, or an address written out, `\"sender@example.test\"`.";
    match (reads(value), literal_text(value)) {
        (Some(field), _) => match config(db, project).setting(&field) {
            Some(setting) if lookup.base_prim(&setting.ty) == Some(Prim::Email) => {
                Some(Sender::Setting(field))
            }
            Some(setting) => {
                problems.push(
                    settings_invalid(headline, span, &format!("`{field}` is `{}`", setting.ty))
                        .reason(reason)
                        .next(format!("Declare `{field}: Email` in `config.jadpo`")),
                );
                None
            }
            // An unknown setting is reported where it is read.
            None => None,
        },
        (None, Some(address))
            if address.split('@').count() == 2
                && address.split('@').all(|part| !part.is_empty())
                && !address.chars().any(|c| c.is_control() || c.is_whitespace()) =>
        {
            Some(Sender::Address(address))
        }
        _ => {
            problems.push(
                settings_invalid(headline, span, "not an address")
                    .reason(reason)
                    .next("Write `from: config.mail_sender`, declaring `mail_sender: Email` in `config.jadpo`"),
            );
            None
        }
    }
}

/// `email: { bulk: { } }` (area 16, "Bulk mail"; chunk L2e): its
/// connection, which sends email and isn't `email:`'s own, and can send
/// the unsubscribe headers; who it is from; the database its unsubscribes
/// are kept in; the `SigningKey` its links are signed with; and the page
/// its visible link opens.
fn bulk(
    db: &dyn Db,
    project: Project,
    path: &str,
    key: &ast::Name,
    member: &ast::Member,
    problems: &mut Vec<Diagnostic>,
) -> Bulk {
    let span = node_span(path, key.syntax());
    let mut out = Bulk {
        connection: None,
        from: None,
        store: None,
        signing_key: None,
        link: jadpo_std::email::UNSUBSCRIBE_PAGE.to_string(),
        span: span.clone(),
    };
    let shape = "`bulk:` says how bulk mail is sent: `connection:`, a connection of its own that sends email, `store:`, the database the addresses that unsubscribed are kept in, `signing_key:`, the `SigningKey` setting its unsubscribe links are signed with, and, if they differ from the defaults, `from:` and `link:`, the frontend's page its visible unsubscribe link opens.";
    let Some(block) = member.block() else {
        problems.push(
            settings_invalid("`bulk:` holds no block", span, "not a block")
                .reason(shape)
                .next("Write `bulk: { connection: <connection>  signing_key: config.<setting> }`"),
        );
        return out;
    };
    let connections = crate::data::connections(db, project);
    let lookup = Lookup::new(db, project);
    let mut given = BTreeSet::new();
    for (setting, entry) in tree::members(Some(block)) {
        let name = name_text(&setting).unwrap_or_default();
        let at = entry.value().map_or_else(
            || node_span(path, entry.syntax()),
            |value| node_span(path, value.syntax()),
        );
        if !BULK_KEYS.contains(&name.as_str()) {
            problems.push(
                settings_invalid(
                    format!("`{name}` isn't a setting of `bulk:`"),
                    node_span(path, setting.syntax()),
                    "not a setting",
                )
                .reason(shape)
                .next(format!("Remove `{name}:`")),
            );
            continue;
        }
        given.insert(name.clone());
        let Some(value) = entry.value() else { continue };
        match name.as_str() {
            "connection" => {
                let written = tree::written(value.syntax());
                let found = connections.kind(&written);
                let mapping = (found == Some(ConnectionKind::Package))
                    .then(|| crate::mail::mapping_of(db, project, &written))
                    .flatten();
                let broken = found == Some(ConnectionKind::Package)
                    && mapping.is_none()
                    && crate::connections::package_connections(db, project)
                        .connections
                        .iter()
                        .find(|known| known.name == written)
                        .is_some_and(|known| {
                            crate::mail::mappings(db, project).broken.contains(&known.folder)
                        });
                match (found, mapping) {
                    (Some(ConnectionKind::Smtp), _) => out.connection = Some(written),
                    (Some(ConnectionKind::Package), Some(mapping)) if mapping.headers => {
                        out.connection = Some(written);
                    }
                    (Some(ConnectionKind::Package), Some(_)) => problems.push(
                        settings_invalid(format!("`{written}` can't send the unsubscribe headers"), at, "no `List-Unsubscribe`")
                            .reason(format!("Every bulk email carries a one-click unsubscribe, the `List-Unsubscribe` and `List-Unsubscribe-Post` headers (RFC 8058), which `{written}`'s package doesn't map in its `provides/email.jadpo`."))
                            .next("Map `message.list_unsubscribe` and `message.list_unsubscribe_post` to the headers in the package's `provides/email.jadpo`, or name a connection with `driver: Driver.smtp`"),
                    ),
                    // A mail package whose mapping doesn't read is
                    // reported there.
                    (Some(ConnectionKind::Package), None) if broken => {}
                    (found, _) => {
                        let what = match found {
                            Some(ConnectionKind::Package) => format!(
                                "`{written}` is a connection to a package with no `provides/email.jadpo`"
                            ),
                            Some(_) => format!("`{written}` is a connection that sends no email"),
                            None => format!("`{written}` is no connection"),
                        };
                        problems.push(
                            settings_invalid(format!("`connection: {written}` sends no email"), at, "not an email connection")
                                .reason(format!("`bulk: {{ connection: }}` names the connection bulk mail goes through: one with `driver: Driver.smtp`, or to a mail package that maps `send` in its `provides/email.jadpo`; {what}."))
                                .next("Declare a connection for bulk mail in `connections:`, and name it here"),
                        );
                    }
                }
            }
            "from" => out.from = sender(db, project, &lookup, &value, at, problems),
            "store" => {
                let written = tree::written(value.syntax());
                if connections
                    .kind(&written)
                    .is_some_and(ConnectionKind::is_database)
                {
                    out.store = Some(written);
                } else {
                    let databases = connections.databases();
                    problems.push(
                        settings_invalid(format!("`store: {written}` isn't a database"), at, "not a database")
                            .reason("The addresses that unsubscribed from bulk mail are kept in a database, so every server honours each one.")
                            .next(match databases.first() {
                                Some(first) => format!("Write `store: {first}`, naming a database connection"),
                                None => "Add a PostgreSQL connection under `connections:` in `app.jadpo`, and name it here".to_string(),
                            }),
                    );
                }
            }
            "signing_key" => match reads(&value) {
                Some(field) => match config(db, project).setting(&field) {
                    Some(setting) if lookup.base_prim(&setting.ty) == Some(Prim::SigningKey) => {
                        out.signing_key = Some(field);
                    }
                    Some(setting) => problems.push(
                        settings_invalid("`signing_key:` must read a `SigningKey` setting", at, &format!("`{field}` is `{}`", setting.ty))
                            .reason("Each unsubscribe link is signed with the key `signing_key:` reads, so a link names only the address it was sent to and can't be made for another.")
                            .next(format!("Declare `{field}: SigningKey` in `config.jadpo`")),
                    ),
                    // An unknown setting is reported where it is read.
                    None => {}
                },
                None => problems.push(
                    settings_invalid("`signing_key:` must read a `SigningKey` setting", at, "not a setting")
                        .reason("Each unsubscribe link is signed with the key `signing_key:` reads, so a link names only the address it was sent to and can't be made for another.")
                        .next("Write `signing_key: config.<setting>`, declaring the setting as a `SigningKey` in `config.jadpo`"),
                ),
            },
            _ => match literal_text(&value).filter(|text| {
                crate::identity::site_path(text) && !text.contains(['?', '#'])
            }) {
                Some(text) => out.link = text,
                None => problems.push(
                    settings_invalid("`link:` must be a page on your site, written as a path", at, "not a path")
                        .reason("`link:` is the frontend's page a bulk email's unsubscribe link opens, at the browser origin, with the link's token: a path starting with `/`, with no query.")
                        .next("Write a path such as \"/unsubscribe\""),
                ),
            },
        }
    }
    for needed in ["connection", "signing_key"] {
        if !given.contains(needed) {
            problems.push(
                settings_invalid(
                    format!("`bulk:` has no `{needed}:`"),
                    span.clone(),
                    "incomplete",
                )
                .reason(shape)
                .next(format!("Add `{needed}:` to `bulk:`")),
            );
        }
    }
    // The only database, when it names none, as `flags:` takes it.
    if !given.contains("store") {
        match connections.databases().as_slice() {
            [only] => out.store = Some(only.clone()),
            databases => problems.push(
                settings_invalid("`bulk:` doesn't say where unsubscribes are kept", span.clone(), "no `store:`")
                    .reason(if databases.is_empty() {
                        "The addresses that unsubscribed from bulk mail are kept in a database, so every server honours each one, and this application has none.".to_string()
                    } else {
                        format!("The addresses that unsubscribed from bulk mail are kept in a database, so every server honours each one; this application has {}.", crate::and_list(&databases.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>()))
                    })
                    .next(match databases.first() {
                        Some(first) => format!("Add `store: {first}` to `bulk:`"),
                        None => "Add a PostgreSQL connection under `connections:` in `app.jadpo`".to_string(),
                    }),
            ),
        }
    }
    out
}

/// Each connection with `driver: Driver.smtp`.
#[salsa::tracked(returns(ref))]
pub fn smtp_connections(db: &dyn Db, project: Project) -> SmtpConnections {
    let mut out = SmtpConnections::default();
    let lookup = Lookup::new(db, project);
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("connections") {
            continue;
        }
        for (name, entry) in tree::members(member.block()) {
            let Some(connection) = name_text(&name) else {
                continue;
            };
            if crate::data::connection_kind(entry.block()) != ConnectionKind::Smtp {
                continue;
            }
            let mut smtp = Smtp {
                name: connection.clone(),
                host: None,
                port: jadpo_std::email::SMTP_PORT,
                username: None,
                password: None,
            };
            let invalid = |title: String, span: Span, label: &str| {
                Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, title).at(span, label.to_string())
            };
            for (setting, option) in tree::members(entry.block()) {
                let word = name_text(&setting).unwrap_or_default();
                let span = option.value().map_or_else(
                    || node_span(&path, option.syntax()),
                    |value| node_span(&path, value.syntax()),
                );
                match word.as_str() {
                    "driver" => {}
                    "host" => {
                        let value = option.value();
                        match (value.as_ref().and_then(reads), value.as_ref().and_then(literal_text)) {
                            (Some(field), _) => match config(db, project).setting(&field) {
                                Some(found) if lookup.base_prim(&found.ty) == Some(Prim::Text) => {
                                    smtp.host = Some(SmtpHost::Setting(field));
                                }
                                Some(found) => out.problems.push(
                                    invalid(format!("`{connection}`'s `host:` must be a server's name"), span, &format!("`{field}` is `{}`", found.ty))
                                        .reason("`host:` is the SMTP server's name, `smtp.example.com`: text written out, or a setting built on `Text`, `config.<name>`, read from each deployment's environment.")
                                        .next(format!("Declare `{field}: Hostname` in `config.jadpo`")),
                                ),
                                None => {}
                            },
                            (None, Some(host))
                                if !host.is_empty()
                                    && !host.chars().any(|c| c.is_control() || c.is_whitespace() || c == '/') =>
                            {
                                smtp.host = Some(SmtpHost::Written(host));
                            }
                            _ => out.problems.push(
                                invalid(format!("`{connection}`'s `host:` must be a server's name"), span, "not a server's name")
                                    .reason("`host:` is the SMTP server's name, `smtp.example.com`: text written out, or a setting built on `Text`, `config.<name>`, read from each deployment's environment.")
                                    .next("Write `host: \"smtp.example.com\"`, or `host: config.smtp_host`"),
                            ),
                        }
                    }
                    "port" => match option.value().as_ref().map(crate::types::Const::from_expr) {
                        Some(crate::types::Const::Number { decimal: false, .. })
                            if option
                                .value()
                                .and_then(|value| tree::written(value.syntax()).parse::<u16>().ok())
                                .is_some_and(|port| port > 0) =>
                        {
                            smtp.port = option
                                .value()
                                .and_then(|value| tree::written(value.syntax()).parse::<u16>().ok())
                                .unwrap_or(jadpo_std::email::SMTP_PORT);
                        }
                        _ => out.problems.push(
                            invalid(format!("`{connection}`'s `port:` must be a port number"), span, "not a port")
                                .reason("`port:` is the port the SMTP server listens on, a whole number from 1 to 65535: 587 for submission, which it is when left out, or 465 where the server starts with TLS. Cloudflare Workers can't reach port 25.")
                                .next("Write `port: 587`, or remove it"),
                        ),
                    },
                    "credential" => {
                        let Some(block) = option.block() else {
                            out.problems.push(
                                invalid(format!("`{connection}`'s `credential:` holds no block"), span, "not a block")
                                    .reason("An SMTP server's credential is a user name and a password, `credential: { username: config.<name>  password: config.<name> }`, each read from a setting.")
                                    .next("Write `credential: { username: config.smtp_username  password: config.smtp_password }`"),
                            );
                            continue;
                        };
                        for (part, value) in tree::members(Some(block)) {
                            let part_name = name_text(&part).unwrap_or_default();
                            let part_span = value.value().map_or_else(
                                || node_span(&path, value.syntax()),
                                |value| node_span(&path, value.syntax()),
                            );
                            if part_name != "username" && part_name != "password" {
                                out.problems.push(
                                    Diagnostic::new(&rule::CONNECTION_KEY_INVALID, format!("`{connection}`'s credential takes no `{part_name}:`"))
                                        .at(node_span(&path, part.syntax()), "not a part of the credential")
                                        .reason("An SMTP server's credential is a user name and a password: `username:` and `password:`, each read from a setting.")
                                        .next(format!("Remove `{part_name}:`")),
                                );
                                continue;
                            }
                            let Some(field) = value.value().as_ref().and_then(reads) else {
                                out.problems.push(
                                    invalid(format!("`{connection}`'s `{part_name}:` must be a setting"), part_span, "written in source")
                                        .reason("A credential is read from the deployment's environment, so each part is a setting, `config.<name>`, and the password a `secret: true` one.")
                                        .next(format!("Declare `smtp_{part_name}: Text` in `config.jadpo`, and write `{part_name}: config.smtp_{part_name}`")),
                                );
                                continue;
                            };
                            let Some(found) = config(db, project).setting(&field) else {
                                continue;
                            };
                            if part_name == "password" && !found.secret {
                                out.problems.push(
                                    invalid(format!("`{connection}`'s password must be a secret setting"), part_span, &format!("`{field}` isn't secret"))
                                        .reason("A password is read from the deployment's environment and never seen by code, so it is a `secret: true` setting.")
                                        .next(format!("Add `secret: true` to `{field}` in `config.jadpo`")),
                                );
                                continue;
                            }
                            if part_name == "username" {
                                smtp.username = Some(field);
                            } else {
                                smtp.password = Some(field);
                            }
                        }
                        if smtp.username.is_some() != smtp.password.is_some()
                            && !out.problems.iter().any(|p| p.rule.id == rule::CONNECTION_VALUE_INVALID.id)
                        {
                            out.problems.push(
                                Diagnostic::new(&rule::CONNECTION_KEY_MISSING, format!("`{connection}`'s credential needs a user name and a password"))
                                    .at(span, "one part given")
                                    .reason("An SMTP server's credential is a user name and a password, each read from a setting; one without the other can't sign in.")
                                    .next("Give both `username:` and `password:`"),
                            );
                        }
                    }
                    other => out.problems.push(
                        Diagnostic::new(&rule::CONNECTION_KEY_INVALID, format!("A connection with `driver: Driver.smtp` takes no `{other}:`"))
                            .at(node_span(&path, setting.syntax()), "not an SMTP setting")
                            .reason("A connection to an SMTP server gives `host:`, the server's name, and may give `port:` (587 when left out) and `credential: { username: password: }`.")
                            .next(format!("Remove `{other}:`")),
                    ),
                }
            }
            if !tree::members(entry.block())
                .iter()
                .any(|(setting, _)| name_text(setting).as_deref() == Some("host"))
            {
                out.problems.push(
                    Diagnostic::new(&rule::CONNECTION_KEY_MISSING, format!("`{connection}` doesn't say which server it reaches"))
                        .at(node_span(&path, name.syntax()), "no `host:`")
                        .reason("A connection with `driver: Driver.smtp` gives `host:`, its SMTP server's name: text written out, or a setting, `config.<name>`.")
                        .next("Add `host: config.smtp_host`, declaring `smtp_host: Hostname` in `config.jadpo`"),
                );
            }
            debug_assert!(SMTP_KEYS.contains(&"host"));
            out.list.push(smtp);
        }
    }
    out.list.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Whether a field of type `ty` holds a file that no email would send.
/// `top` says an email's own field may be `ty`, so that its files are
/// attachments: a `File`, a `FileContents`, or a list, set or map's values
/// of them, however deep (chunk B14), each written as that type rather
/// than named through another. A partial's fields are never sent, and a
/// map's keys are never attachments. An object is read for its other
/// fields, so one holding a file is left alone.
fn unattached(lookup: &Lookup<'_>, ty: &Ty, top: bool) -> bool {
    match lookup.structure(ty) {
        Ty::Nullable(inner) => unattached(lookup, &inner, top),
        Ty::Opaque(name, _)
            if name == jadpo_std::files::FILE || name == jadpo_std::files::FILE_CONTENTS =>
        {
            !top || !matches!(ty.strip_nullable(), Ty::Opaque(..))
        }
        Ty::List(inner) | Ty::Set(inner) => unattached(lookup, &inner, top),
        Ty::Map(key, value) => unattached(lookup, &key, false) || unattached(lookup, &value, top),
        _ => false,
    }
}

/// Whether a field of type `ty` sends files as attachments where it may:
/// a `File` or a `FileContents`, alone or in a list, a set or a map's
/// values, however deep.
fn sends_files(lookup: &Lookup<'_>, ty: &Ty) -> bool {
    match lookup.structure(ty) {
        Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) | Ty::Map(_, inner) => {
            sends_files(lookup, &inner)
        }
        Ty::Opaque(name, _) => {
            name == jadpo_std::files::FILE || name == jadpo_std::files::FILE_CONTENTS
        }
        _ => false,
    }
}

/// `toolchain.not_built_yet`: `host.field`, of type `ty`, holds a file no
/// email would send.
fn file_not_attached(host: &str, field: &str, ty: &Ty, partial: bool, span: Span) -> Diagnostic {
    let (reason, next) = if partial {
        (
            "A partial's fields are what its templates write, and a file isn't written out; only an email's own fields send files, as attachments.".to_string(),
            format!("Remove `{field}`, and give the email a `File` field"),
        )
    } else {
        (
            "An email's attachments are its fields declared as `File` or `FileContents`, or as a list, set or map of them, read as it is sent. This field holds a file another way, so it would compile and never reach anyone.".to_string(),
            format!("Declare `{field}` as `File`, or a `List<File>`, in place of `{ty}`"),
        )
    };
    Diagnostic::new(
        &rule::TOOLCHAIN_NOT_BUILT_YET,
        format!("`{host}.{field}` is `{ty}`, and sending a file this way isn't built yet"),
    )
    .at(span, "never sent")
    .reason(reason)
    .next(next)
}

/// Every email, its templates, and the shared layout.
#[salsa::tracked(returns(ref))]
pub fn analysis(db: &dyn Db, project: Project) -> Analysis {
    let mut out = Analysis::default();
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| is_email(symbol) || is_partial(symbol))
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
        let fields: Vec<(String, Ty, Span)> = defs
            .iter()
            .map(|field| {
                let span = written
                    .iter()
                    .find(|(name, _)| *name == field.name)
                    .map_or_else(|| name_span.clone(), |(_, span)| span.clone());
                (field.name.clone(), field.declared.clone(), span)
            })
            .collect();
        // Its attachments: each field sending files, one or several.
        let attachments: Vec<String> = defs
            .iter()
            .filter(|field| {
                !is_partial(symbol)
                    && sends_files(&lookup, &field.declared)
                    && !unattached(&lookup, &field.declared, true)
            })
            .map(|field| field.name.clone())
            .collect();
        // Nothing sends a file held any other way.
        let mut unattached_fields = Vec::new();
        for field in &defs {
            if unattached(&lookup, &field.declared, !is_partial(symbol)) {
                let span = written
                    .iter()
                    .find(|(name, _)| *name == field.name)
                    .map_or_else(|| name_span.clone(), |(_, span)| span.clone());
                out.problems.push(file_not_attached(
                    &symbol.name,
                    &field.name,
                    &field.declared,
                    is_partial(symbol),
                    span,
                ));
                unattached_fields.push(field.name.clone());
            }
        }
        // Each attachment's `max_size:`, which a mail package's limit is
        // checked against (chunk 7.3c); one that isn't a size counts as
        // none.
        let attachment_sizes: Vec<(String, Option<u64>, Span)> = attachments
            .iter()
            .map(|name: &String| {
                let found = tree::members(decl.member_list())
                    .into_iter()
                    .find(|(field, _)| tree::name_text(field).as_deref() == Some(name.as_str()));
                let span = fields
                    .iter()
                    .find(|(field, ..)| field == name)
                    .map_or_else(|| name_span.clone(), |(_, _, span)| span.clone());
                let size = found.and_then(|(_, member)| {
                    let settings = match member.value() {
                        Some(ast::Expr::RecordExpr(record)) => tree::members(record.member_list()),
                        _ => Vec::new(),
                    };
                    settings
                        .into_iter()
                        .find(|(key, _)| tree::name_text(key).as_deref() == Some("max_size"))
                        .and_then(|(_, setting)| setting.value())
                        .and_then(|value| jadpo_std::files::size(&tree::written(value.syntax())))
                        .filter(|bytes| *bytes > 0)
                });
                (name.clone(), size, span)
            })
            .collect();
        let stem = format!("{}{}", folder_of(&symbol.path), to_snake(&symbol.name));
        let html = format!("{stem}.html");
        let text = format!("{stem}.txt");
        claimed.push(html.clone());
        claimed.push(text.clone());
        let html = exists(&html).then_some(html);
        let text = exists(&text).then_some(text);
        if html.is_none() && text.is_none() {
            let file = to_snake(&symbol.name);
            out.problems.push(
                Diagnostic::new(
                    &rule::EMAIL_TEMPLATE_MISSING,
                    format!("`{}` has no template", symbol.name),
                )
                .at(name_span.clone(), "nothing to send")
                .reason(format!(
                    "{} words live beside its type: `{file}.html`, its HTML, and `{file}.txt`, its plain text, each reading its fields inside `{{{{ }}}}`. It needs at least one.",
                    if is_partial(symbol) { "A partial's" } else { "An email's" }
                ))
                .next(format!(
                    "Create `{stem}.html` and `{stem}.txt` beside `{}`",
                    symbol.path.rsplit('/').next().unwrap_or(&symbol.path)
                )),
            );
        }
        if is_partial(symbol) {
            out.partials.push(PartialFacts {
                canonical,
                type_name: symbol.name.clone(),
                called: to_snake(&symbol.name),
                path: symbol.path.clone(),
                name_span,
                ownership: symbol.ownership.clone(),
                html,
                text,
                fields,
                unattached: unattached_fields,
            });
            continue;
        }
        out.emails.push(EmailFacts {
            canonical,
            type_name: symbol.name.clone(),
            path: symbol.path.clone(),
            name_span,
            ownership: symbol.ownership.clone(),
            subject: to_snake(&symbol.name),
            html,
            text,
            fields,
            attachments,
            unattached: unattached_fields,
            attachment_sizes,
            bulk: decl
                .base()
                .is_some_and(|base| tree::written(base.syntax()) == jadpo_std::email::BULK_MESSAGE),
        });
    }
    out.layout_html = exists(LAYOUT_HTML).then(|| LAYOUT_HTML.to_string());
    out.layout_text = exists(LAYOUT_TEXT).then(|| LAYOUT_TEXT.to_string());
    // A template that belongs to no email, and a file in `shared/emails/`
    // that isn't the layout.
    for record in records {
        let path = &record.path;
        if !jadpo_db::is_email_template(path)
            || claimed.contains(path)
            || path == LAYOUT_HTML
            || path == LAYOUT_TEXT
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
        let diagnostic = if path.starts_with("shared/emails/") {
            let type_name = crate::case::to_camel(stem);
            Diagnostic::new(
                &rule::EMAIL_TEMPLATE_MISSING,
                format!("`{file}` belongs to no email"),
            )
            .at(at, "not the layout")
            .reason("`shared/emails/` holds the layout every email is wrapped in, `layout.html` and `layout.txt`, and the partials every domain's emails may include, each a `type X = EmailPartial { ... }` with its templates beside it; an email's own templates sit beside its type in its domain's `emails/`.")
            .next(format!("Declare `type {type_name} = EmailPartial {{ ... }}` in `shared/emails/{stem}.jadpo`, or move `{file}` beside the email it belongs to, or remove it"))
        } else {
            let type_name = crate::case::to_camel(stem);
            Diagnostic::new(
                &rule::EMAIL_TEMPLATE_MISSING,
                format!("`{file}` belongs to no email"),
            )
            .at(at, "no type beside it")
            .reason(format!(
                "An email's templates sit beside its `type X = EmailMessage {{ ... }}`, named after it, so nothing sends `{file}` until a `{type_name}` is declared in `{}{stem}.jadpo`.",
                folder_of(path)
            ))
            .next(format!(
                "Declare `type {type_name} = EmailMessage {{ ... }}` beside it, or remove the file"
            ))
        };
        out.problems.push(diagnostic);
    }
    out.emails.sort_by(|a, b| a.canonical.cmp(&b.canonical));
    out.partials.sort_by(|a, b| a.canonical.cmp(&b.canonical));
    out
}

/// What the template at `path` is checked against, when it belongs to an
/// email or is the layout.
pub fn template_host(db: &dyn Db, project: Project, path: &str) -> Option<TemplateHost> {
    if jadpo_db::is_document_template(path) {
        return crate::documents::template_host(db, project, path);
    }
    if jadpo_db::is_component_file(path) {
        return crate::journeys::components::template_host(db, project, path);
    }
    let analysis = analysis(db, project);
    let html = path.ends_with(".html");
    let kind = if html { "html" } else { "text" };
    if path == LAYOUT_HTML || path == LAYOUT_TEXT {
        let lookup = Lookup::new(db, project);
        let std =
            |name: &str| lookup.resolve_std(&TypeRef::Path(vec![name.to_string()], Vec::new()));
        let at = Span::new(path, 0, 0);
        let content = if html {
            std("Html")
        } else {
            Ty::Prim(Prim::Text)
        };
        return Some(TemplateHost {
            host: Host::Layout,
            html,
            names: vec![
                ("content".to_string(), content, at.clone()),
                (
                    "subject".to_string(),
                    Ty::Prim(Prim::PresentationText),
                    at.clone(),
                ),
                ("locale".to_string(), std(jadpo_std::LOCALE), at),
            ],
            ownership: Ownership::Shared,
            label: format!("email layout {kind}"),
            document: None,
            plain: None,
            links: BTreeMap::new(),
            swaps: Vec::new(),
        });
    }
    if let Some(partial) = analysis.partial_of(path) {
        return Some(TemplateHost {
            host: Host::Partial(partial.canonical.clone()),
            html,
            names: partial.fields.clone(),
            ownership: partial.ownership.clone(),
            label: partial_label(&partial.name(), html),
            document: None,
            plain: None,
            links: BTreeMap::new(),
            swaps: Vec::new(),
        });
    }
    let email = analysis.email_of(path)?;
    // A bulk email's templates are given its unsubscribe link after its
    // fields (chunk L2e).
    let mut names = email.fields.clone();
    if email.bulk {
        let lookup = Lookup::new(db, project);
        names.push((
            jadpo_std::email::UNSUBSCRIBE_LINK.to_string(),
            lookup.resolve_std(&TypeRef::Path(vec!["Url".to_string()], Vec::new())),
            email.name_span.clone(),
        ));
    }
    Some(TemplateHost {
        host: Host::Email(email.canonical.clone()),
        html,
        names,
        ownership: email.ownership.clone(),
        label: format!("email {} {kind}", email_name(email)),
        document: None,
        plain: None,
        links: BTreeMap::new(),
        swaps: Vec::new(),
    })
}

/// How a log names an email: `accounts.WelcomeEmail`.
pub fn email_name(email: &EmailFacts) -> String {
    match email.scope() {
        Some(scope) => format!("{scope}.{}", email.type_name),
        None => email.type_name.clone(),
    }
}

/// Every template's path: each email's, then the layout's.
pub fn template_paths(db: &dyn Db, project: Project) -> Vec<String> {
    let analysis = analysis(db, project);
    analysis
        .emails
        .iter()
        .flat_map(|email| email.templates().cloned())
        .chain(
            analysis
                .partials
                .iter()
                .flat_map(|partial| partial.templates().cloned()),
        )
        .chain(analysis.layout_html.clone())
        .chain(analysis.layout_text.clone())
        .collect()
}

/// The identity keys of every email type.
pub fn email_keys(db: &dyn Db, project: Project) -> BTreeSet<Key> {
    let lookup = Lookup::new(db, project);
    analysis(db, project)
        .emails
        .iter()
        .filter_map(|email| crate::graph::declaration_key(&lookup, &email.canonical))
        .collect()
}

/// Every problem with the project's email: its settings, its SMTP
/// connections, its templates and what they read, a field nothing
/// writes, and an email emitted with nothing to send it.
#[salsa::tracked(returns(ref))]
pub fn email_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    out.extend(settings(db, project).problems.iter().cloned());
    out.extend(smtp_connections(db, project).problems.iter().cloned());
    out.extend(
        crate::s3::s3_connections(db, project)
            .problems
            .iter()
            .cloned(),
    );
    let analysis = analysis(db, project);
    out.extend(analysis.problems.iter().cloned());
    for path in template_paths(db, project) {
        out.extend(
            crate::types::template_body(db, project, Name::new(db, path))
                .problems
                .iter()
                .cloned(),
        );
    }
    out.extend(unused_fields(db, project));
    out.extend(unsubscribe_missing(db, project));
    out.extend(bulk_origin(db, project));
    out.extend(crate::bulk_sends::sent_in_bulk(db, project));
    out.extend(unused_partial_fields(db, project));
    out.extend(crate::mail::attachment_problems(db, project));
    out.extend(include_cycles(db, project));
    out.extend(crate::mail_health::health_problems(db, project));
    out.extend(unsent(db, project));
    out
}

/// The partials each template includes, by the callable each include
/// runs, with where the include is written.
fn included(db: &dyn Db, project: Project, path: &str) -> Vec<(Key, Span)> {
    let checked = crate::types::template_body(db, project, Name::new(db, path.to_string()));
    checked
        .body
        .sites
        .iter()
        .filter_map(|site| match &site.node {
            jadpo_graph::body::Node::Expr(jadpo_graph::body::Expr::Call {
                callee: jadpo_graph::body::Callee::Function(key),
                ..
            }) if key.name().starts_with(PARTIAL_LABEL) => {
                Some((key.clone(), Span::new(path, site.start, site.end)))
            }
            _ => None,
        })
        .collect()
}

/// `email.partial_invalid`: a partial that includes itself, at once or
/// through others, which would never finish writing (chunk 7.3c).
fn include_cycles(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let analysis = analysis(db, project);
    // Each partial's template, by the key of its callable.
    let mut templates: Vec<(Key, &PartialFacts, &String)> = Vec::new();
    for partial in &analysis.partials {
        for (html, path) in [(true, &partial.html), (false, &partial.text)] {
            if let Some(path) = path {
                templates.push((partial.key(html), partial, path));
            }
        }
    }
    let edges: Vec<Vec<(Key, Span)>> = templates
        .iter()
        .map(|(_, _, path)| included(db, project, path))
        .collect();
    let mut out = Vec::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for (start, (key, partial, _)) in templates.iter().enumerate() {
        if reported.contains(&partial.canonical) {
            continue;
        }
        // Walks what it includes, breadth first, keeping the way back.
        let mut seen: Vec<Option<usize>> = vec![None; templates.len()];
        let mut queue = std::collections::VecDeque::from([start]);
        let mut found = None;
        'walk: while let Some(at) = queue.pop_front() {
            for (included, _) in &edges[at] {
                if included == key {
                    found = Some(at);
                    break 'walk;
                }
                if let Some(next) = templates.iter().position(|(k, ..)| k == included)
                    && next != start
                    && seen[next].is_none()
                {
                    seen[next] = Some(at);
                    queue.push_back(next);
                }
            }
        }
        let Some(last) = found else { continue };
        // The partials the cycle goes through, from the first included.
        let mut through = Vec::new();
        let mut at = last;
        while at != start {
            through.push(templates[at].1.called.clone());
            at = seen[at].unwrap_or(start);
        }
        through.reverse();
        let first = edges[start]
            .iter()
            .find(|(included, _)| {
                through.first().map_or(included == key, |name| {
                    templates
                        .iter()
                        .any(|(k, p, _)| k == included && p.called == *name)
                })
            })
            .map(|(_, span)| span.clone());
        let Some(span) = first else { continue };
        for (_, partial, _) in templates
            .iter()
            .filter(|(_, p, _)| *p == templates[start].1 || through.contains(&p.called))
        {
            reported.insert(partial.canonical.clone());
        }
        let called = &partial.called;
        let message = if through.is_empty() {
            format!("`{called}` includes itself")
        } else {
            let names: Vec<String> = through.iter().map(|name| format!("`{name}`")).collect();
            format!(
                "`{called}` includes itself through {}",
                crate::and_list(&names)
            )
        };
        out.push(
            Diagnostic::new(&rule::EMAIL_PARTIAL_INVALID, message)
                .at(span, "would never finish")
                .reason("A partial writes its own templates' text where it is included, so one that includes itself, at once or through other partials, would never finish writing.")
                .next(format!("Remove the `{{{{ include }}}}` that leads back to `{called}`")),
        );
    }
    out
}

/// `email.field_unused` for a partial: a field none of its templates
/// reads, besides the `locale` it is given (chunk 7.3c).
fn unused_partial_fields(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for partial in &analysis(db, project).partials {
        if partial.html.is_none() && partial.text.is_none() {
            continue;
        }
        let mut read: BTreeSet<String> = BTreeSet::new();
        let mut broken = false;
        for path in partial.templates() {
            let checked = crate::types::template_body(db, project, Name::new(db, path.clone()));
            if !checked.problems.is_empty() {
                broken = true;
            }
            read.extend(crate::types::template_reads(&checked.body));
        }
        if broken {
            continue;
        }
        for (name, _, span) in &partial.fields {
            if crate::types::PARTIAL_FIELDS
                .iter()
                .any(|(own, _)| own == name)
                || partial.unattached.contains(name)
                || read.contains(name)
            {
                continue;
            }
            out.push(
                Diagnostic::new(
                    &rule::EMAIL_FIELD_UNUSED,
                    format!("`{}.{name}` is written nowhere", partial.type_name),
                )
                .at(span.clone(), "no template writes it")
                .reason(format!(
                    "A partial's fields are what its templates read, so a field none of them reads is given for nothing, or is a value a template was meant to show; no template of `{}` reads `{name}`.",
                    partial.type_name
                ))
                .next(format!(
                    "Read `{name}` in a template, or remove it from `{}`",
                    partial.type_name
                )),
            );
        }
    }
    out
}

/// `email.field_unused`: a field of an email that no template writes and
/// its subject's wording leaves out in every locale, besides `to:`,
/// `locale:` and its attachments.
fn unused_fields(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let plan = crate::translations::plan(db, project);
    for email in &analysis(db, project).emails {
        if email.html.is_none() && email.text.is_none() {
            continue;
        }
        let mut read: BTreeSet<String> = BTreeSet::new();
        let mut broken = false;
        for path in email.templates() {
            let checked = crate::types::template_body(db, project, Name::new(db, path.clone()));
            if !checked.problems.is_empty() {
                broken = true;
            }
            read.extend(crate::types::template_reads(&checked.body));
        }
        if broken {
            continue;
        }
        if let Some(scope) = email.scope()
            && let Some((_, entry)) = plan.entry(&format!("{scope}.{}", email.subject))
        {
            for (_, wording) in &entry.wordings {
                if let jadpo_std::translation::Wording::Plain(template) = wording {
                    read.extend(template.fields().map(str::to_string));
                }
            }
        }
        for (name, _, span) in &email.fields {
            if crate::types::EMAIL_FIELDS
                .iter()
                .any(|(own, _)| own == name)
                || email.attachments.contains(name)
                || email.unattached.contains(name)
                || read.contains(name)
            {
                continue;
            }
            out.push(
                Diagnostic::new(
                    &rule::EMAIL_FIELD_UNUSED,
                    format!("`{}.{name}` is written nowhere", email.type_name),
                )
                .at(span.clone(), "no template writes it")
                .reason(format!(
                    "An email's fields are what its templates and its subject read, so a field none of them reads is sent for nothing, or is a value a template was meant to show; no template of `{}` reads `{name}`, and no wording of its subject writes `{{{name}}}`.",
                    email.type_name
                ))
                .next(format!(
                    "Read `{name}` in a template or the subject, or remove it from `{}`",
                    email.type_name
                )),
            );
        }
    }
    out
}

/// `semantic.auth_setting_required`: `bulk:` with no browser session's
/// origin for its links to name (chunk L2e), as `privacy:`'s need one.
fn bulk_origin(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let Some(bulk) = &settings(db, project).bulk else {
        return Vec::new();
    };
    let identity = crate::identity::identity(db, project);
    if identity
        .method(jadpo_std::AuthenticationMethod::BrowserSession)
        .and_then(|method| method.origin.as_ref())
        .is_some()
    {
        return Vec::new();
    }
    vec![
        Diagnostic::new(
            &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
            "`bulk:` needs a browser session's origin",
        )
        .at(bulk.span.clone(), "no origin for its links")
        .reason("Each bulk email's unsubscribe links, the one-click one in its headers and the one its templates show, point at the browser origin, which `browser_session: { origin: }` gives: the first posts to `POST /email/unsubscribe` there, and the second opens your frontend's page.")
        .next("Add `browser_session: { cookie: \"<name>\"  origin: config.<setting> }` to `authentication { }`"),
    ]
}

/// `email.unsubscribe_missing`: a bulk email's template that doesn't
/// write `{{ unsubscribe_link }}` (chunk L2e). Each part of a bulk email
/// shows the reader a way out, as well as its headers' one-click
/// unsubscribe.
fn unsubscribe_missing(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for email in analysis(db, project)
        .emails
        .iter()
        .filter(|email| email.bulk)
    {
        for path in email.templates() {
            let checked = crate::types::template_body(db, project, Name::new(db, path.clone()));
            if !checked.problems.is_empty() {
                continue;
            }
            let reads = crate::types::template_reads(&checked.body);
            if reads.contains(jadpo_std::email::UNSUBSCRIBE_LINK) {
                continue;
            }
            let file = path.rsplit('/').next().unwrap_or(path);
            let html = path.ends_with(".html");
            out.push(
                Diagnostic::new(
                    &rule::EMAIL_UNSUBSCRIBE_MISSING,
                    format!("`{}`'s `{file}` has no unsubscribe link", email.type_name),
                )
                .at(email.name_span.clone(), format!("nothing in {file} to unsubscribe with"))
                .reason(format!(
                    "`{}` is bulk mail, so every part of it shows its reader a way to stop it, beside the one-click unsubscribe in its headers: mail providers ask bulk senders for both, and a reader who can't find one marks the mail as spam.",
                    email.type_name
                ))
                .next(if html {
                    format!("Write `<a href=\"{{{{ unsubscribe_link }}}}\">Unsubscribe</a>` in `{file}`")
                } else {
                    format!("Write `Unsubscribe: {{{{ unsubscribe_link }}}}` in `{file}`")
                }),
            );
        }
    }
    out
}

/// Whether the email the checker's tables call `canonical` is bulk mail.
pub fn is_bulk(db: &dyn Db, project: Project, canonical: &str) -> bool {
    analysis(db, project)
        .emails
        .iter()
        .any(|email| email.bulk && email.canonical == canonical)
}

/// The identity keys of every bulk email type.
pub fn bulk_keys(db: &dyn Db, project: Project) -> BTreeSet<Key> {
    let lookup = Lookup::new(db, project);
    analysis(db, project)
        .emails
        .iter()
        .filter(|email| email.bulk)
        .filter_map(|email| crate::graph::declaration_key(&lookup, &email.canonical))
        .collect()
}

/// `email.connection_required` for bulk mail: a bulk email is emitted, and
/// `email:` has no `bulk:` to send it through.
fn unsent_bulk(db: &dyn Db, project: Project, settings: &Settings) -> Vec<Diagnostic> {
    if settings.bulk.is_some() {
        return Vec::new();
    }
    let keys = bulk_keys(db, project);
    if keys.is_empty() {
        return Vec::new();
    }
    for &file in project.files(db) {
        for callable in crate::types::callables_of(db, file) {
            let checked = crate::types::typed_body(db, project, callable);
            for (fact, (start, end)) in crate::types::facts_at(&checked.body) {
                let crate::types::Fact::Emits(event) = fact else {
                    continue;
                };
                if !keys.contains(&event) {
                    continue;
                }
                let name = event
                    .name()
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                return vec![
                    Diagnostic::new(
                        &rule::EMAIL_CONNECTION_REQUIRED,
                        format!("`{name}` is bulk mail, and nothing sends bulk mail"),
                    )
                    .at(Span::new(file.path(db), start, end), "no bulk mail connection")
                    .reason("Bulk mail goes through a connection of its own, which `email: { bulk: { connection: } }` names, with a one-click unsubscribe signed with the key its `signing_key:` reads; `email:` has no `bulk:`.")
                    .next("Declare a second connection for bulk mail in `connections:`, and add `bulk: { connection: <its name>  signing_key: config.<setting> }` to `email:`"),
                ];
            }
        }
    }
    Vec::new()
}

/// `email.connection_required`: an action emits an email, and
/// `application { }` names no connection to send it through; or a bulk
/// email, and `email:` names no `bulk:` connection (chunk L2e).
fn unsent(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let settings = settings(db, project);
    if settings.written {
        return unsent_bulk(db, project, settings);
    }
    let keys = email_keys(db, project);
    if keys.is_empty() {
        return Vec::new();
    }
    let smtp: Vec<String> = smtp_connections(db, project)
        .list
        .iter()
        .map(|connection| connection.name.clone())
        .collect();
    for &file in project.files(db) {
        for callable in crate::types::callables_of(db, file) {
            let checked = crate::types::typed_body(db, project, callable);
            for (fact, (start, end)) in crate::types::facts_at(&checked.body) {
                let crate::types::Fact::Emits(event) = fact else {
                    continue;
                };
                if !keys.contains(&event) {
                    continue;
                }
                let name = event
                    .name()
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let next = match smtp.first() {
                    Some(connection) => format!(
                        "Add `email: {{ connection: {connection}  from: config.mail_sender }}` to `application {{ }}` in `app.jadpo`"
                    ),
                    None => "Declare a connection with `driver: Driver.smtp` in `connections:`, and add `email: { connection: <its name>  from: config.mail_sender }` to `application { }` in `app.jadpo`".to_string(),
                };
                return vec![
                    Diagnostic::new(
                        &rule::EMAIL_CONNECTION_REQUIRED,
                        format!("`{name}` is emitted, but nothing sends email"),
                    )
                    .at(Span::new(file.path(db), start, end), "no email connection")
                    .reason("An email is sent once the action that emits it commits, through the connection `application { email: }` names, from the address its `from:` gives; `app.jadpo` names none.")
                    .next(next),
                ];
            }
        }
    }
    Vec::new()
}
