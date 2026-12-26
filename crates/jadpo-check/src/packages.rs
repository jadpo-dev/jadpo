//! Packages (area 11, revised 2026-10-16; chunk 7.1): the package format,
//! the two kinds, where packages live, their names, and the lock.
//!
//! A package is a folder laid out as `shared/` is: installed ones in
//! `packages/<name>/<version>/`, the app's own integrations in
//! `shared/providers/<name>/<version>/`. Its index, `package.jadpo`, holds
//! one `package Name.vN { licence: ... jadpo: ... }` with a `///`
//! description; a provider package adds `provider.jadpo`, one `provider {
//! }` with a fixed set of keys. The kind follows from what is inside: a
//! package with `resources/` is a provider and needs `provider.jadpo`,
//! one without is a library.
//!
//! [`package_problems`] reads every package the project holds and the
//! lock: each installed package has its line in `jadpo.lock` and matches
//! its digest there, and each line has its package. A package's name joins
//! the names of the app's domains and libraries, so the app can't already
//! use it, and the app's own integration can't take a provider's reserved
//! brand name. Names inside a package are bare and its own (`jadpo-db`'s
//! symbol table scopes them to it); the app writes them through it.

use std::collections::BTreeMap;

use jadpo_db::{
    Db, File, Folder, ItemKind, Locked, Ownership, PackageHome, Place, Project, Source, location,
    package_digest, parse_lock, symbols,
};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::case::to_snake;
use crate::tree::{self, file_span, node_span};

/// The keys every package index has (area 11, "The index: `package.jadpo`").
pub const INDEX_KEYS: [&str; 2] = ["licence", "jadpo"];

/// The one key an index may leave out: a package only used by path or from
/// git needs no publisher, and the publishing bar asks for it.
pub const PUBLISHER_KEY: &str = "publisher";

/// `@acme`: one part of a registry's scoped name, as the protocol's `Handle`
/// reads it, with its `@`.
pub fn is_publisher_handle(text: &str) -> bool {
    let Some(part) = text.strip_prefix('@') else {
        return false;
    };
    let bytes = part.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 39
        && bytes[0].is_ascii_lowercase()
        && bytes[bytes.len() - 1] != b'-'
        && !part.contains("--")
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// The licences a package may declare (area 11): `Licence.<name>`.
pub const LICENCES: [&str; 8] = [
    "mit",
    "apache_2_0",
    "bsd_2_clause",
    "bsd_3_clause",
    "isc",
    "mpl_2_0",
    "unlicense",
    "proprietary",
];

/// The licence only a package installed from git may have.
pub const PROPRIETARY: &str = "proprietary";

/// The keys `provider.jadpo`'s `provider { }` may hold (area 11, "How the
/// API is reached").
pub const PROVIDER_KEYS: [&str; 20] = [
    "protocol",
    "hosts",
    "runs",
    "credential",
    "oauth",
    "idempotency",
    "error_code",
    "webhooks",
    "polls",
    "erasure",
    "max_concurrent",
    "settings",
    "imported",
    "reviewed",
    "description",
    "aws",
    "credential_header",
    "credential_field",
    "headers",
    "request_id_header",
];

/// The headers the package driver writes itself, which `headers:` and
/// `credential_header:` can't name (chunk 5.5v7), in lowercase.
pub const DRIVER_HEADERS: [&str; 8] = [
    "accept",
    "authorization",
    "content-length",
    "content-type",
    "host",
    "user-agent",
    "x-amz-date",
    "x-amz-target",
];

/// `Name: value`, one of `headers:`'s lines, split; `None` for a line
/// that isn't a header: a name of a token's characters, and a value with
/// no line breaks.
pub fn header_line(line: &str) -> Option<(String, String)> {
    let (name, value) = line.split_once(':')?;
    let name = name.trim();
    let value = value.trim();
    let token = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c));
    (token && !value.is_empty() && !value.contains(['\r', '\n']))
        .then(|| (name.to_string(), value.to_string()))
}

/// How a provider's bodies are sent: `Protocol.<name>`.
pub const PROTOCOLS: [&str; 4] = ["json_http", "form_http", "multipart_http", "aws_json"];

/// How a provider's credential is sent: `CredentialScheme.<name>` (area
/// 11, "How the API is reached").
pub const CREDENTIAL_SCHEMES: [&str; 5] = ["bearer", "header", "basic", "aws_sigv4", "form_field"];

/// The longest name `credential_field:` gives a form field (chunk C5b).
pub const CREDENTIAL_FIELD_LIMIT: usize = 64;

/// Whether `name` can be the form field `CredentialScheme.form_field`
/// sends the credential in: 1 to 64 letters, digits, `_`, `-` and `.`, so
/// it is one field as every form reader takes it, never brackets that
/// would read as an object's member (chunk C5b).
pub fn credential_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= CREDENTIAL_FIELD_LIMIT
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// The keys of `hosts:`.
pub const HOST_KEYS: [&str; 2] = ["live", "sandbox"];

/// The keys of `webhooks:` (area 11, "Receiving from outside"; chunk
/// 7.7): how the provider signs them, the header one scheme reads, and
/// where each event's id, type and time are in the body; and
/// `handshake:`, how the provider checks an address first (chunk 7.7b);
/// and `reply_format:`, how a reply is written (chunk L2d).
pub const WEBHOOK_KEYS: [&str; 8] = [
    "check",
    "header",
    "event_id",
    "event_type",
    "occurred_at",
    "handshake",
    "request_id_header",
    "reply_format",
];

/// The formats `webhooks: { reply_format: }` names, after `ReplyFormat.`
/// (area 11, "Replies in XML"; chunk L2d): a reply is the package's JSON
/// unless its provider takes XML.
pub const REPLY_FORMATS: [&str; 2] = ["json", "xml"];

/// The keys of `idempotency:`.
pub const IDEMPOTENCY_KEYS: [&str; 7] = [
    "header",
    "window",
    "max_length",
    "in_use",
    "reused",
    "new_key_on",
    "replays_failures",
];

/// The keys of `aws:` (chunk 7.7c): the service an AWS API's requests are
/// signed for, and the prefix its operations are named under in
/// `X-Amz-Target`.
pub const AWS_KEYS: [&str; 2] = ["service", "target"];

/// The keys of `runs:`.
pub const RUNS_KEYS: [&str; 3] = ["image", "port", "asks"];

/// Provider brand names Jadpo keeps for official packages, none of which
/// exists yet (area 11, "Names"), as folders: the app's own integration
/// can't take one, so `Stripe` in code can't come to mean two things.
pub const RESERVED: [&str; 3] = ["stripe", "twilio", "github"];

/// One package the project holds: where it is, and its files.
struct Package {
    home: PackageHome,
    /// Its source files, by path.
    files: Vec<File>,
}

/// The packages the project holds, by folder.
fn packages(db: &dyn Db, project: Project) -> BTreeMap<String, Package> {
    let mut out: BTreeMap<String, Package> = BTreeMap::new();
    // A resource the app doesn't call into yet is still the package's
    // (chunk 7.1c2), though it isn't compiled.
    for &file in project.files(db).iter().chain(project.lazy(db)) {
        // The built-in `Matter` package is Jadpo's, never installed
        // (area 19, "Matter types").
        if let Ownership::Package(home) = &location(db, project, file).ownership
            && !home.builtin
        {
            out.entry(home.folder.clone())
                .or_insert_with(|| Package {
                    home: home.clone(),
                    files: Vec::new(),
                })
                .files
                .push(file);
        }
    }
    for record in project.records(db) {
        if let Some((home, _)) = jadpo_db::package_at(&record.path) {
            out.entry(home.folder.clone()).or_insert_with(|| Package {
                home,
                files: Vec::new(),
            });
        }
    }
    out
}

/// Every problem with the project's packages and its lock.
#[salsa::tracked(returns(ref))]
pub fn package_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let all = packages(db, project);
    let lock = lock(db, project);
    for package in all.values() {
        let index = index(db, package, &mut out);
        provider(db, project, package, &mut out);
        names(db, project, package, &mut out);
        if package.home.installed {
            locked(
                db,
                project,
                package,
                index.as_ref(),
                lock.as_ref(),
                &mut out,
            );
        }
    }
    if let Some((path, locked)) = &lock {
        for line in locked {
            if matches!(line.source, Source::Link { .. }) {
                continue;
            }
            let installed = all
                .values()
                .any(|package| package.home.installed && package.home.versioned() == line.package);
            if !installed {
                out.push(not_installed(path, line));
            }
        }
    }
    out
}

/// Each package `jadpo.lock` links to a live checkout, refused where CI
/// and production build (area 11, "Developing and publishing a package"):
/// a link compiles the app against a folder on one machine, so it must
/// never ship. `jadpo check` and `jadpo test` add these when the `CI`
/// variable is set, and `jadpo build` will always.
pub fn links_refused(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let Some(record) = project
        .records(db)
        .iter()
        .find(|record| record.path == jadpo_db::LOCK)
    else {
        return Vec::new();
    };
    let Ok(text) = record.text.as_ref() else {
        return Vec::new();
    };
    let Ok(lines) = parse_lock(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in lines {
        let Source::Link { path } = &line.source else {
            continue;
        };
        let written = line.line();
        let mut offset = 0usize;
        let mut span = file_span(&record.path);
        for text_line in text.split_inclusive('\n') {
            if text_line.trim_end() == written {
                let end = offset + text_line.trim_end().len();
                span = Span::new(&record.path, offset as u32, end as u32);
                break;
            }
            offset += text_line.len();
        }
        let name = folder_of(&line.package);
        let name = name.rsplit('/').nth(1).unwrap_or(&line.package).to_string();
        out.push(
            Diagnostic::new(
                &rule::INSTALL_LINK_REFUSED,
                format!("`{}` is linked to `{path}`", line.package),
            )
            .at(span, "a live checkout")
            .reason("A link compiles the app against a checkout on one machine, so CI (the `CI` variable is set) and production builds refuse it, and a link never ships.")
            .next(format!(
                "Run `jadpo package unlink {name}`, then commit `{}`",
                jadpo_db::LOCK
            )),
        );
    }
    out
}

/// The lock's lines, when the project has one that reads; one that
/// doesn't is the records' to report.
pub(crate) fn lock(db: &dyn Db, project: Project) -> Option<(String, Vec<Locked>)> {
    let record = project
        .records(db)
        .iter()
        .find(|record| record.path == jadpo_db::LOCK)?;
    let text = record.text.as_ref().ok()?;
    Some((record.path.clone(), parse_lock(text).ok()?))
}

/// What a package's index says, once read.
struct Index {
    /// The licence's name, `mit`.
    licence: Option<String>,
    /// Where the licence is written, for a problem with it.
    licence_span: Option<Span>,
}

fn index_path(home: &PackageHome) -> String {
    format!("{}/{}", home.folder, jadpo_db::PACKAGE_INDEX)
}

/// The package's index: present, one `package` declaration naming the
/// package its folder holds, a description, `licence:` and `jadpo:`, and
/// perhaps `publisher:`.
fn index(db: &dyn Db, package: &Package, out: &mut Vec<Diagnostic>) -> Option<Index> {
    let home = &package.home;
    let path = index_path(home);
    let Some(file) = package
        .files
        .iter()
        .copied()
        .find(|file| *file.path(db) == path)
    else {
        let at = package
            .files
            .first()
            .map_or_else(|| home.folder.clone(), |file| file.path(db).clone());
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_INDEX_INVALID,
                format!("Package `{}` has no index", home.versioned()),
            )
            .at(file_span(&at), "")
            .reason(format!(
                "Every package has `{}` at its root: its description, its licence and the earliest Jadpo version it needs. It is how a package is known and installed.",
                jadpo_db::PACKAGE_INDEX
            ))
            .next(format!(
                "Add `{path}` holding `/// <what it does>` and `package {} {{ licence: Licence.mit  jadpo: \"1.0\" }}`",
                home.versioned()
            )),
        );
        return None;
    };
    let source = tree::source(db, file)?;
    let decls: Vec<ast::PackageDecl> = source
        .decls()
        .filter_map(|decl| match decl {
            Decl::PackageDecl(decl) => Some(decl),
            _ => None,
        })
        .collect();
    let Some(decl) = decls.first() else {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_INDEX_INVALID,
                format!("`{path}` declares no package"),
            )
            .at(file_span(&path), "")
            .reason("A package's index holds its one `package` declaration.")
            .next(format!(
                "Write `package {} {{ licence: Licence.mit  jadpo: \"1.0\" }}` here, with a `///` description",
                home.versioned()
            )),
        );
        return None;
    };
    for extra in decls.iter().skip(1) {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_INDEX_INVALID,
                format!("`{path}` declares a second package"),
            )
            .at(node_span(&path, extra.syntax()), "a second `package`")
            .reason("A package's index holds its one `package` declaration; one folder is one package at one version.")
            .next("Remove this declaration"),
        );
    }
    let written = decl
        .path()
        .map(|path| tree::written(path.syntax()))
        .unwrap_or_default();
    let name_span = decl.path().map_or_else(
        || node_span(&path, decl.syntax()),
        |p| node_span(&path, p.syntax()),
    );
    if written != home.versioned() {
        out.push(name_mismatch(name_span.clone(), &written, home));
    }
    if crate::graph::text::doc(decl.syntax()).is_none() {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_INDEX_INVALID,
                format!("Package `{written}` has no description"),
            )
            .at(name_span.clone(), "no `///` description")
            .reason("A package's index starts with a `///` description of what the package is for: it heads `jadpo package show` and the registry's page.")
            .next("Add a `///` line above `package` saying what the package does"),
        );
    }
    let mut licence = None;
    let mut licence_span = None;
    let mut seen: Vec<String> = Vec::new();
    for (name, member) in tree::members(decl.member_list()) {
        let key = tree::name_text(&name).unwrap_or_default();
        let span = node_span(&path, member.syntax());
        if !INDEX_KEYS.contains(&key.as_str()) && key != PUBLISHER_KEY {
            let (reason, next) = if key == "requires" {
                (
                    "Packages have no dependencies: a package that needs another's code carries a copy, so installing one is one folder and one line in the lock.".to_string(),
                    "Remove `requires:`, and copy what the package needs into it".to_string(),
                )
            } else {
                (
                    format!(
                        "Every package's index is the same: a `///` description, `licence:` and `jadpo:`, `publisher:` when it is published, and nothing else; `{key}:` isn't one of them. Files are found by name, so the index lists none."
                    ),
                    format!("Remove `{key}:`"),
                )
            };
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_INDEX_INVALID,
                    format!("A package's index can't hold `{key}:`"),
                )
                .at(span.clone(), "not an index key")
                .reason(reason)
                .next(next)
                .edit(tree::removal(&path, &member), ""),
            );
            continue;
        }
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        match key.as_str() {
            "licence" => {
                let value = member.value().map(|value| tree::written(value.syntax()));
                match value.as_deref().and_then(|value| value.strip_prefix("Licence.")) {
                    Some(name) if LICENCES.contains(&name) => {
                        licence = Some(name.to_string());
                        licence_span = Some(span);
                    }
                    _ => out.push(bad_value(
                        span,
                        "licence",
                        value.as_deref().unwrap_or(""),
                        &format!(
                            "A package's licence is one of {}.",
                            crate::and_list(
                                &LICENCES
                                    .iter()
                                    .map(|name| format!("`Licence.{name}`"))
                                    .collect::<Vec<_>>()
                            )
                        ),
                        "Write `licence: Licence.mit`, or the licence the package is published under",
                    )),
                }
            }
            PUBLISHER_KEY => {
                let value = member.value().map(|value| tree::written(value.syntax()));
                let handle = value
                    .as_deref()
                    .and_then(|value| value.strip_prefix('"')?.strip_suffix('"'));
                if !handle.is_some_and(is_publisher_handle) {
                    out.push(bad_value(
                        span,
                        "publisher",
                        value.as_deref().unwrap_or(""),
                        "`publisher:` is who publishes the package in the registry, a handle as its name is scoped: `@` and lower-case letters and digits, starting with a letter, with single `-`s between them, at most 39 characters. A fork publishes under its own.",
                        "Write `publisher: \"@acme\"`, with your own handle on jadpo.dev, or remove it if the package isn't published",
                    ));
                }
            }
            _ => {
                let value = member.value().map(|value| tree::written(value.syntax()));
                let version = value
                    .as_deref()
                    .and_then(|value| value.strip_prefix('"')?.strip_suffix('"'));
                if !version.is_some_and(is_language_version) {
                    out.push(bad_value(
                        span,
                        "jadpo",
                        value.as_deref().unwrap_or(""),
                        "`jadpo:` is the earliest Jadpo version the package needs, its major and minor numbers as text.",
                        "Write `jadpo: \"1.0\"`, or the earliest version the package needs",
                    ));
                }
            }
        }
    }
    let span = node_span(&path, decl.syntax());
    for key in INDEX_KEYS {
        if !seen.iter().any(|seen| seen == key) {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_INDEX_INVALID,
                    format!("Package `{written}` doesn't give `{key}:`"),
                )
                .at(span.clone(), format!("no `{key}:`"))
                .reason(if key == "licence" {
                    "Every package declares its licence, from a fixed list, so an app knows on what terms it uses the code.".to_string()
                } else {
                    "Every package gives the earliest Jadpo version it needs, so an older Jadpo refuses it rather than misreading it.".to_string()
                })
                .next(if key == "licence" {
                    "Add `licence: Licence.mit`, or the licence the package is published under"
                        .to_string()
                } else {
                    "Add `jadpo: \"1.0\"`, or the earliest version the package needs".to_string()
                }),
            );
        }
    }
    Some(Index {
        licence,
        licence_span,
    })
}

/// `"1.0"`: a major and a minor number.
fn is_language_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (*part == "0" || !part.starts_with('0'))
        })
}

fn bad_value(span: Span, key: &str, written: &str, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::PACKAGE_INDEX_INVALID,
        format!("`{written}` isn't a package's `{key}:`"),
    )
    .at(span, "not one Jadpo reads")
    .reason(reason)
    .next(next)
}

fn name_mismatch(span: Span, written: &str, home: &PackageHome) -> Diagnostic {
    Diagnostic::new(
        &rule::PACKAGE_NAME_MISMATCH,
        format!(
            "`{written}` is in the folder of `{}`",
            home.versioned()
        ),
    )
    .at(span.clone(), format!("the folder says `{}`", home.versioned()))
    .reason(format!(
        "A package's folder is its name in `lower_snake_case` and its version, `{}/{}`, so its name in code is `{}`, the folder's in `UpperCamelCase`, and the index gives the same.",
        home.name,
        home.version,
        home.versioned()
    ))
    .next(format!("Write `package {}`", home.versioned()))
    .edit(span, home.versioned())
}

/// `provider.jadpo`: one `provider { }` with the fixed keys, `protocol:`
/// among them, and where the API is from one place; and the kind: a
/// package with resources has one, and a provider carries no
/// translations.
fn provider(db: &dyn Db, project: Project, package: &Package, out: &mut Vec<Diagnostic>) {
    let home = &package.home;
    let provider_path = format!("{}/{}", home.folder, jadpo_db::PROVIDER_FILE);
    let provider_file = package
        .files
        .iter()
        .copied()
        .find(|file| *file.path(db) == provider_path);
    let in_folder = |folder: Folder| {
        package
            .files
            .iter()
            .copied()
            .filter(move |file| location(db, project, *file).place == Place::Folder(folder))
    };
    if provider_file.is_none()
        && let Some(file) = in_folder(Folder::Resources).next()
    {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_MISSING,
                format!(
                    "Package `{}` has resources but no `{}`",
                    home.versioned(),
                    jadpo_db::PROVIDER_FILE
                ),
            )
            .at(file_span(file.path(db)), "")
            .reason(format!(
                "A package with `resources/` describes an API, so it says how the API is reached in `{}`: its protocol, hosts and credential. A package without resources is a library.",
                jadpo_db::PROVIDER_FILE
            ))
            .next(format!(
                "Add `{provider_path}` with `provider {{ protocol: Protocol.json_http ... }}`, or move the resources out if this is a library"
            )),
        );
    }
    let Some(file) = provider_file else {
        return;
    };
    for translations in in_folder(Folder::Translations) {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_TRANSLATIONS,
                format!(
                    "Provider package `{}` carries translations",
                    home.versioned()
                ),
            )
            .at(file_span(translations.path(db)), "")
            .reason("A provider package shows no text of its own: its failures are always mapped to the app's own, which the app words. Only a library package carries translations, for its own messages and failures.")
            .next("Remove the package's `translations/`, and word what users see in the app's own failures"),
        );
    }
    let path = provider_path;
    let Some(source) = tree::source(db, file) else {
        return;
    };
    let Some(decl) = source.decls().find_map(|decl| match decl {
        Decl::SingletonDecl(decl)
            if decl
                .keyword()
                .is_some_and(|keyword| keyword.text() == "provider") =>
        {
            Some(decl)
        }
        _ => None,
    }) else {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                format!("`{path}` declares no `provider`"),
            )
            .at(file_span(&path), "")
            .reason("A provider package's `provider.jadpo` holds one `provider { }`: how its API is reached and called.")
            .next("Write `provider { protocol: Protocol.json_http ... }` here"),
        );
        return;
    };
    let mut seen: BTreeMap<String, Span> = BTreeMap::new();
    for (name, member) in tree::members(decl.member_list()) {
        let key = tree::name_text(&name).unwrap_or_default();
        let span = node_span(&path, member.syntax());
        if !PROVIDER_KEYS.contains(&key.as_str()) {
            let near = jadpo_diag::nearest(&key, PROVIDER_KEYS.iter().copied());
            let mut problem = Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                format!("`provider` has no key `{key}:`"),
            )
            .at(node_span(&path, name.syntax()), "not a provider key")
            .reason(format!(
                "`provider {{ }}` has one fixed set of keys: {}.{}",
                crate::and_list(
                    &PROVIDER_KEYS
                        .iter()
                        .map(|key| format!("`{key}:`"))
                        .collect::<Vec<_>>()
                ),
                near.map_or_else(String::new, |near| format!(" Did you mean `{near}:`?"))
            ));
            problem = match near {
                Some(near) => problem
                    .next(format!("Use `{near}:` instead of `{key}:`"))
                    .edit(node_span(&path, name.syntax()), near),
                None => problem.next(format!("Remove `{key}:`")),
            };
            out.push(problem);
            continue;
        }
        seen.entry(key.clone()).or_insert(span.clone());
        match key.as_str() {
            "protocol" => {
                let value = member
                    .value()
                    .map(|value| tree::written(value.syntax()))
                    .unwrap_or_default();
                let known = value
                    .strip_prefix("Protocol.")
                    .is_some_and(|name| PROTOCOLS.contains(&name));
                if !known {
                    out.push(
                        Diagnostic::new(
                            &rule::PACKAGE_PROVIDER_INVALID,
                            format!("`{value}` isn't a protocol"),
                        )
                        .at(span, "not a protocol")
                        .reason(format!(
                            "`protocol:` says how bodies are sent: {}.",
                            crate::and_list(
                                &PROTOCOLS
                                    .iter()
                                    .map(|name| format!("`Protocol.{name}`"))
                                    .collect::<Vec<_>>()
                            )
                        ))
                        .next("Write `protocol: Protocol.json_http`, or the protocol the API uses"),
                    );
                }
            }
            "hosts" => nested_keys(&path, &key, &member, &HOST_KEYS, out),
            "credential" => {
                let value = member
                    .value()
                    .map(|value| tree::written(value.syntax()))
                    .unwrap_or_default();
                let known = value
                    .strip_prefix("CredentialScheme.")
                    .is_some_and(|name| CREDENTIAL_SCHEMES.contains(&name));
                if !known {
                    out.push(
                        Diagnostic::new(
                            &rule::PACKAGE_PROVIDER_INVALID,
                            format!("`{value}` isn't a credential scheme"),
                        )
                        .at(span, "not a credential scheme")
                        .reason(format!(
                            "`credential:` says how the connection's credential is sent: {}.",
                            crate::or_list(
                                &CREDENTIAL_SCHEMES
                                    .iter()
                                    .map(|name| format!("`CredentialScheme.{name}`"))
                                    .collect::<Vec<_>>()
                            )
                        ))
                        .next("Write the scheme the provider's documentation describes, such as `credential: CredentialScheme.bearer`"),
                    );
                }
            }
            "idempotency" => {
                nested_keys(&path, &key, &member, &IDEMPOTENCY_KEYS, out);
                let has_window = tree::members(member.block())
                    .iter()
                    .any(|(name, _)| tree::name_text(name).as_deref() == Some("window"));
                if member.block().is_some() && !has_window {
                    out.push(
                        Diagnostic::new(
                            &rule::PACKAGE_PROVIDER_INVALID,
                            "`idempotency:` doesn't give `window:`",
                        )
                        .at(span, "no `window:`")
                        .reason("`window:` is how long the provider keeps an idempotency key; a retry after it would make the change again, so it is required.")
                        .next("Add `window:` with the provider's documented time, such as `window: 24h`"),
                    );
                }
            }
            "runs" => {
                nested_keys(&path, &key, &member, &RUNS_KEYS, out);
                runs(&path, &member, out);
            }
            "aws" => nested_keys(&path, &key, &member, &AWS_KEYS, out),
            "webhooks" => webhooks(&path, &member, out),
            "oauth" => oauth(&path, &decl, &member, out),
            "max_concurrent" if crate::connections::whole(&member).is_none() => out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    "`max_concurrent:` must be a whole number of at least 1",
                )
                .at(
                    member.value().map_or_else(|| span.clone(), |value| node_span(&path, value.syntax())),
                    "not 1 or more",
                )
                .reason("`max_concurrent:` caps how many calls through each connection to the package go out at once per app instance, as the provider allows; further calls wait, and a connection may lower it.")
                .next("Write the provider's limit, such as `max_concurrent: 4`, or remove it"),
            ),
            "settings" => crate::connections::provider_settings(&path, &member, out),
            "credential_header" => credential_header(&path, &member, out),
            "credential_field" => credential_field(&path, &member, out),
            "request_id_header" => request_id_header(&path, &member, "provider", out),
            "headers" => headers(&path, &member, out),
            "imported" => {
                crate::review::imported_problems(db, project, &home.folder, &path, &member, out);
            }
            "reviewed" => {
                let imported = tree::members(decl.member_list())
                    .iter()
                    .any(|(name, _)| tree::name_text(name).as_deref() == Some("imported"));
                crate::review::reviewed_problems(
                    db,
                    project,
                    &home.folder,
                    &path,
                    &member,
                    imported,
                    out,
                );
            }
            _ => {}
        }
    }
    if !seen.contains_key("protocol") {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`provider` doesn't give `protocol:`",
            )
            .at(node_span(&path, decl.syntax()), "no `protocol:`")
            .reason("`protocol:` says how the API's bodies are sent, and is required.")
            .next("Add `protocol: Protocol.json_http`, or the protocol the API uses"),
        );
    }
    aws_needs(&path, &decl, out);
    header_needs(&path, &decl, out);
    field_needs(&path, &decl, out);
    host_placeholders(&path, &decl, out);
    if let (Some(hosts), Some(_)) = (seen.get("hosts"), seen.get("runs")) {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`provider` gives both `hosts:` and `runs:`",
            )
            .at(hosts.clone(), "a fixed host")
            .reason("Where an API is comes from exactly one place: `hosts:` when it is on the internet, `runs:` when Jadpo runs it in a container, or neither when the app gives `host:` on the connection.")
            .next("Keep `hosts:` or `runs:`, and remove the other"),
        );
    }
}

/// `runs:` (area 11, "Services"; chunk K11): the image Jadpo runs,
/// pinned by its digest so the package's own digest pins exactly what
/// runs; the port it listens on inside its container; and the hosts it
/// asks to reach, each a host's name alone.
fn runs(path: &str, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    let members = tree::members(member.block());
    let span = node_span(path, member.syntax());
    let value_span = |inner: &ast::Member| {
        inner.value().map_or_else(
            || node_span(path, inner.syntax()),
            |value| node_span(path, value.syntax()),
        )
    };
    let find = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .map(|(_, inner)| inner)
    };
    match find("image") {
        Some(inner) => {
            let text = match inner.value().as_ref().map(crate::types::Const::from_expr) {
                Some(crate::types::Const::Str(text)) => Some(text),
                _ => None,
            };
            if text.as_deref().and_then(jadpo_std::services::pinned).is_none() {
                let shown = text.unwrap_or_else(|| {
                    inner
                        .value()
                        .map(|value| tree::written(value.syntax()))
                        .unwrap_or_default()
                });
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_PROVIDER_INVALID,
                        format!("`{shown}` isn't pinned by its digest"),
                    )
                    .at(value_span(inner), "no digest")
                    .reason("A service's `image:` is the image's name with its digest, `<name>:<tag>@sha256:<64 hex digits>`, so the package's own digest pins exactly what runs and an upgrade can't swap in another image unseen.")
                    .next("Write the image with the digest its registry gives for the tag, such as `image: \"gotenberg/gotenberg:8@sha256:<digest>\"`"),
                );
            }
        }
        None => out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`runs:` doesn't give `image:`")
                .at(span.clone(), "no `image:`")
                .reason("`runs:` names the container image Jadpo starts for the provider, pinned by its digest.")
                .next("Add `image: \"<name>:<tag>@sha256:<digest>\"`"),
        ),
    }
    match find("port") {
        Some(inner) => {
            if crate::connections::whole(inner).is_none_or(|port| !(1..=65535).contains(&port)) {
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_PROVIDER_INVALID,
                        "`port:` must be a port from 1 to 65535",
                    )
                    .at(value_span(inner), "not a port")
                    .reason("`port:` is the port the service listens on inside its container; Jadpo publishes it and hands the connection the address, so two packages may both use 3000.")
                    .next("Write the port the image's documentation gives, such as `port: 3000`"),
                );
            }
        }
        None => out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`runs:` doesn't give `port:`")
                .at(span, "no `port:`")
                .reason("`port:` is the port the service listens on inside its container, which Jadpo publishes and hands the connection.")
                .next("Add `port:` with the port the image's documentation gives, such as `port: 3000`"),
        ),
    }
    if let Some(inner) = find("asks") {
        let hosts = match inner.value().as_ref().map(crate::types::Const::from_expr) {
            Some(crate::types::Const::List(items)) => items
                .into_iter()
                .map(|item| match item {
                    crate::types::Const::Str(text) => Some(text),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>(),
            _ => None,
        };
        let bad = match &hosts {
            None => Some("`asks:` isn't a list of hosts' names".to_string()),
            Some(hosts) => hosts
                .iter()
                .find(|host| !jadpo_std::services::host_name(host))
                .map(|host| format!("`{host}` isn't a host's name")),
        };
        if let Some(bad) = bad {
            out.push(
                Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, bad)
                    .at(value_span(inner), "not hosts' names")
                    .reason("`asks:` lists the hosts the service needs to reach, each a host's name alone with no scheme, port, path or wildcard; the app grants each with `outbound:` on its connection.")
                    .next("Write each host's name as text, such as `asks: [\"fonts.googleapis.com\"]`"),
            );
        }
    }
}

/// `credential_header:` (chunk 5.5v7): the header
/// `CredentialScheme.header` sends the credential in, a header's name the
/// driver doesn't write itself.
fn credential_header(path: &str, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    let span = member.value().map_or_else(
        || node_span(path, member.syntax()),
        |value| node_span(path, value.syntax()),
    );
    let name = match member.value().as_ref().map(crate::types::Const::from_expr) {
        Some(crate::types::Const::Str(text)) => Some(text),
        _ => None,
    };
    let fits = name.as_deref().is_some_and(|name| {
        header_line(&format!("{name}: x")).is_some_and(|(found, _)| found == name)
            && !DRIVER_HEADERS.contains(&name.to_ascii_lowercase().as_str())
    });
    if !fits {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`credential_header:` isn't a header the credential can go in",
            )
            .at(span, "not a header's name")
            .reason("`CredentialScheme.header` sends the connection's credential in the header `credential_header:` names, as the provider's documentation spells it, and never in one the driver writes itself (`Authorization`, `Content-Type`, `Accept`, `User-Agent`, `Host`).")
            .next("Write the header's name as text, such as `credential_header: \"x-api-key\"`"),
        );
    }
}

/// `credential_field:` (chunk C5b): the field of a form-encoded body
/// `CredentialScheme.form_field` sends the credential in.
fn credential_field(path: &str, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    let span = member.value().map_or_else(
        || node_span(path, member.syntax()),
        |value| node_span(path, value.syntax()),
    );
    let fits = matches!(
        member.value().as_ref().map(crate::types::Const::from_expr),
        Some(crate::types::Const::Str(name)) if credential_field_name(&name)
    );
    if !fits {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`credential_field:` isn't a field the credential can go in",
            )
            .at(span, "not a form field's name")
            .reason("`CredentialScheme.form_field` sends the connection's credential as the field of each request's form-encoded body that `credential_field:` names, as the provider's documentation spells it: 1 to 64 letters, digits, `_`, `-` and `.`.")
            .next("Write the field's name as text, such as `credential_field: \"secret\"`"),
        );
    }
}

/// `request_id_header:` (chunk O2), on `provider` or its `webhooks:`: the
/// header its answers, or each webhook it sends, carry its request ID in,
/// which the runtime keeps on the call's span. A header's name, as the
/// provider's documentation spells it.
pub(crate) fn request_id_header(
    path: &str,
    member: &ast::Member,
    block: &str,
    out: &mut Vec<Diagnostic>,
) {
    let span = member.value().map_or_else(
        || node_span(path, member.syntax()),
        |value| node_span(path, value.syntax()),
    );
    let fits = match member.value().as_ref().map(crate::types::Const::from_expr) {
        Some(crate::types::Const::Str(name)) => {
            header_line(&format!("{name}: x")).is_some_and(|(found, _)| found == name)
        }
        _ => false,
    };
    if !fits {
        let (what, example) = if block == "webhooks" {
            ("each webhook", "X-Hook-Id")
        } else {
            ("its answers", "Request-Id")
        };
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`request_id_header:` isn't a header's name",
            )
            .at(span, "not a header's name")
            .reason(format!("`request_id_header:` names the header {what} carries the provider's own request ID in, which Jadpo keeps on the call's span so a support ticket with the provider can name it."))
            .next(format!("Write the header's name as text, as the provider's documentation spells it, such as `request_id_header: \"{example}\"`")),
        );
    }
}

/// `headers:` (chunk 5.5v7): the headers every request to the API
/// carries, each `"Name: value"`, never one the driver writes itself.
fn headers(path: &str, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    let span = member.value().map_or_else(
        || node_span(path, member.syntax()),
        |value| node_span(path, value.syntax()),
    );
    let lines = match member.value().as_ref().map(crate::types::Const::from_expr) {
        Some(crate::types::Const::List(items)) => items
            .into_iter()
            .map(|item| match item {
                crate::types::Const::Str(text) => Some(text),
                _ => None,
            })
            .collect::<Option<Vec<_>>>(),
        _ => None,
    };
    let bad = match &lines {
        None => Some("isn't a list of header lines".to_string()),
        Some(lines) => lines.iter().find_map(|line| match header_line(line) {
            None => Some(format!("has `{line}`, which isn't `Name: value`")),
            Some((name, _)) if DRIVER_HEADERS.contains(&name.to_ascii_lowercase().as_str()) => {
                Some(format!("names `{name}`, which the driver writes itself"))
            }
            Some(_) => None,
        }),
    };
    if let Some(bad) = bad {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                format!("`headers:` {bad}"),
            )
            .at(span, "not the API's headers")
            .reason("`headers:` lists the fixed headers every request to the API carries, such as the version of the API it is written for, each as text `\"Name: value\"`; the driver writes `Authorization`, `Content-Type`, `Accept`, `User-Agent` and `Host` itself.")
            .next("Write `headers: [\"anthropic-version: 2023-06-01\"]`, a line for each header the provider's documentation requires"),
        );
    }
}

/// Each host's placeholder (chunk K2): at most one, in its host name,
/// naming a `Text` setting the provider declares, which fills it.
fn host_placeholders(path: &str, decl: &ast::SingletonDecl, out: &mut Vec<Diagnostic>) {
    let members = tree::members(decl.member_list());
    let block = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .map(|(_, member)| tree::members(member.block()))
            .unwrap_or_default()
    };
    // Each setting the provider declares, with its type as written.
    let settings: Vec<(String, String)> = block("settings")
        .iter()
        .filter_map(|(name, inner)| {
            let written = match inner.value()? {
                ast::Expr::RecordExpr(record) => tree::written(record.expr()?.syntax()),
                other => tree::written(other.syntax()),
            };
            Some((tree::name_text(name)?, written))
        })
        .collect();
    for (_, inner) in block("hosts") {
        let Some(crate::types::Const::Str(host)) =
            inner.value().as_ref().map(crate::types::Const::from_expr)
        else {
            continue;
        };
        let span = inner.value().map_or_else(
            || node_span(path, inner.syntax()),
            |value| node_span(path, value.syntax()),
        );
        let reason = "A host may hold one placeholder in its host name, `\"https://{project_ref}.supabase.co\"`, filled from the `Text` setting of its name, which the connection gives; the value is checked to be one DNS label, so it can't move a call elsewhere.";
        let name = match jadpo_std::provider::host_placeholder(&host) {
            Ok(Some(name)) => name,
            Ok(None) => continue,
            Err(what) => {
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_PROVIDER_INVALID,
                        format!("Host `{host}` {what}"),
                    )
                    .at(span, "not one placeholder in its host name")
                    .reason(reason)
                    .next(
                        "Write one placeholder, a setting's name in braces, inside the host's name",
                    ),
                );
                continue;
            }
        };
        match settings.iter().find(|(setting, _)| *setting == name) {
            Some((_, ty)) if ty == "Text" => {}
            Some((_, ty)) => out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("Host `{host}`'s placeholder `{{{name}}}` is a `{ty}` setting"),
                )
                .at(span, "not a `Text` setting")
                .reason(reason)
                .next(format!("Declare `{name}: Text` in `settings:`")),
            ),
            None => out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("Host `{host}`'s placeholder `{{{name}}}` isn't a setting"),
                )
                .at(span, "no such setting")
                .reason(reason)
                .next(format!("Declare `{name}: Text` in `settings:`")),
            ),
        }
    }
}

/// `CredentialScheme.header` names its header with `credential_header:`,
/// and only it does (chunk 5.5v7).
fn header_needs(path: &str, decl: &ast::SingletonDecl, out: &mut Vec<Diagnostic>) {
    let members = tree::members(decl.member_list());
    let find = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .map(|(_, member)| member)
    };
    let scheme = find("credential")
        .and_then(ast::Member::value)
        .map(|value| tree::written(value.syntax()));
    let header = scheme.as_deref() == Some("CredentialScheme.header");
    match (header, find("credential_header")) {
        (true, None) => out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`provider` doesn't give `credential_header:`",
            )
            .at(node_span(path, decl.syntax()), "no `credential_header:`")
            .reason("`CredentialScheme.header` sends the credential in a header the provider names, which `credential_header:` gives.")
            .next("Add `credential_header: \"<name>\"`, the header the provider's documentation names"),
        ),
        (false, Some(member)) => out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`credential_header:` goes with `CredentialScheme.header` alone",
            )
            .at(node_span(path, member.syntax()), "no header credential")
            .reason("Only `CredentialScheme.header` sends the credential in a header the provider names; the other schemes write their own.")
            .next("Remove `credential_header:`, or write `credential: CredentialScheme.header`"),
        ),
        _ => {}
    }
}

/// `CredentialScheme.form_field` names its field with `credential_field:`,
/// and only it does; and it sends its bodies form-encoded, since the
/// credential is one of their fields (chunk C5b).
fn field_needs(path: &str, decl: &ast::SingletonDecl, out: &mut Vec<Diagnostic>) {
    let members = tree::members(decl.member_list());
    let find = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .map(|(_, member)| member)
    };
    let written = |key: &str| {
        find(key)
            .and_then(ast::Member::value)
            .map(|value| tree::written(value.syntax()))
    };
    let field = written("credential").as_deref() == Some("CredentialScheme.form_field");
    match (field, find("credential_field")) {
        (true, None) => out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`provider` doesn't give `credential_field:`",
            )
            .at(node_span(path, decl.syntax()), "no `credential_field:`")
            .reason("`CredentialScheme.form_field` sends the credential as a field of the request's body, which `credential_field:` names.")
            .next("Add `credential_field: \"<name>\"`, the field the provider's documentation names, such as `\"secret\"`"),
        ),
        (false, Some(member)) => out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`credential_field:` goes with `CredentialScheme.form_field` alone",
            )
            .at(node_span(path, member.syntax()), "no form field credential")
            .reason("Only `CredentialScheme.form_field` sends the credential as a field of the request's body; the other schemes send it in a header.")
            .next("Remove `credential_field:`, or write `credential: CredentialScheme.form_field`"),
        ),
        _ => {}
    }
    if field && written("protocol").as_deref() != Some("Protocol.form_http") {
        let span = find("protocol").map_or_else(
            || node_span(path, decl.syntax()),
            |member| node_span(path, member.syntax()),
        );
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`CredentialScheme.form_field` needs `protocol: Protocol.form_http`",
            )
            .at(span, "not form-encoded")
            .reason("The credential goes as a field of a form-encoded body (`application/x-www-form-urlencoded`), so every request's body is one.")
            .next("Write `protocol: Protocol.form_http`"),
        );
    }
}

/// What an AWS API needs of `aws:` (chunk 7.7c): `target:` for
/// `Protocol.aws_json`, which names each operation under it, and
/// `service:` for `CredentialScheme.aws_sigv4`, which signs for it.
fn aws_needs(path: &str, decl: &ast::SingletonDecl, out: &mut Vec<Diagnostic>) {
    let members = tree::members(decl.member_list());
    let written = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .and_then(|(_, member)| member.value())
            .map(|value| tree::written(value.syntax()))
    };
    let aws: Vec<(String, Option<String>)> = members
        .iter()
        .find(|(name, _)| tree::name_text(name).as_deref() == Some("aws"))
        .map(|(_, member)| {
            tree::members(member.block())
                .iter()
                .filter_map(|(key, inner)| {
                    let text = match inner.value().as_ref().map(crate::types::Const::from_expr) {
                        Some(crate::types::Const::Str(text)) if !text.is_empty() => Some(text),
                        _ => None,
                    };
                    Some((tree::name_text(key)?, text))
                })
                .collect()
        })
        .unwrap_or_default();
    let has = |key: &str| aws.iter().any(|(name, text)| name == key && text.is_some());
    let needs = [
        (
            written("protocol").as_deref() == Some("Protocol.aws_json"),
            "target",
            "`Protocol.aws_json` names each operation in `X-Amz-Target` under the API's prefix, `aws: { target: }`, such as `\"AmazonSQS\"`.",
        ),
        (
            written("credential").as_deref() == Some("CredentialScheme.aws_sigv4"),
            "service",
            "`CredentialScheme.aws_sigv4` signs each request for the API's service, `aws: { service: }`, such as `\"sqs\"`.",
        ),
    ];
    for (needed, key, reason) in needs {
        if needed && !has(key) {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("`provider` doesn't give `aws: {{ {key}: }}`"),
                )
                .at(
                    node_span(path, decl.syntax()),
                    format!("no `aws: {{ {key}: }}`"),
                )
                .reason(reason)
                .next(format!(
                    "Add `aws: {{ {key}: \"...\" }}` with the API's own name"
                )),
            );
        }
    }
}

/// `webhooks:` (chunk 7.7): `check:` one of the built-in signature
/// schemes, `header:` for the one that reads a header the provider names
/// and only for it, `event_id:` and `event_type:` given, and each place in
/// the body a dotted path; `handshake:` one of the built-in handshakes,
/// signed as its provider's scheme signs it (chunk 7.7b).
/// The keys of `oauth:` (area 11, "OAuth grants"; chunk K12): where the
/// browser asks the owner's consent, where the code is exchanged for
/// tokens and where a token is revoked.
pub const OAUTH_KEYS: [&str; 3] = ["authorize", "token", "revoke"];

/// `oauth: { authorize: token: revoke: }` (chunk K12): a block of the
/// provider's HTTPS addresses, the first two required, beside the bearer
/// scheme the grant's access token is sent with (RFC 6750).
fn oauth(path: &str, decl: &ast::SingletonDecl, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    let span = node_span(path, member.syntax());
    let shape = "Write `oauth: { authorize: \"https://...\"  token: \"https://...\" }`, with `revoke:` where the provider takes a revocation";
    let reason = "`oauth:` gives the provider's OAuth addresses, as its documentation names them: `authorize:`, where the browser asks the owner's consent; `token:`, where a code is exchanged for tokens; and `revoke:`, where a token is revoked, when the provider takes one. Each is an HTTPS address.";
    if member.block().is_none() {
        out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`oauth:` isn't a block")
                .at(span, "not a block")
                .reason(reason)
                .next(shape),
        );
        return;
    }
    nested_keys(path, "oauth", member, &OAUTH_KEYS, out);
    let members = tree::members(member.block());
    for key in OAUTH_KEYS {
        let found = members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key));
        let Some((_, inner)) = found else {
            if key != "revoke" {
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_PROVIDER_INVALID,
                        format!("`oauth:` doesn't give `{key}:`"),
                    )
                    .at(span.clone(), format!("no `{key}:`"))
                    .reason(reason)
                    .next(shape),
                );
            }
            continue;
        };
        let value_span = inner.value().map_or_else(
            || node_span(path, inner.syntax()),
            |value| node_span(path, value.syntax()),
        );
        let address = match inner.value().as_ref().map(crate::types::Const::from_expr) {
            Some(crate::types::Const::Str(text)) => Some(text),
            _ => None,
        };
        if !address.as_deref().is_some_and(oauth_address) {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("`oauth:`'s `{key}:` isn't an HTTPS address"),
                )
                .at(value_span, "not an HTTPS address")
                .reason(reason)
                .next(format!(
                    "Write `{key}: \"https://...\"`, the address the provider's documentation gives"
                )),
            );
        }
    }
    let bearer = tree::members(decl.member_list())
        .iter()
        .any(|(name, inner)| {
            tree::name_text(name).as_deref() == Some("credential")
                && inner
                    .value()
                    .is_some_and(|value| tree::written(value.syntax()) == "CredentialScheme.bearer")
        });
    if !bearer {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                "`oauth:` needs `credential: CredentialScheme.bearer`",
            )
            .at(span, "no bearer scheme")
            .reason("A grant's access token is sent with each call as a bearer token, as RFC 6750 says, so a provider that connects through `oauth:` names that scheme.")
            .next("Add `credential: CredentialScheme.bearer` to `provider { }`"),
        );
    }
}

/// Whether `address` is an HTTPS address with a host and nothing a
/// browser or a client could read otherwise: no whitespace, no fragment,
/// no credentials before the host.
pub fn oauth_address(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    !host.is_empty()
        && !host.contains('@')
        && !address.contains('#')
        && address.bytes().all(|b| b.is_ascii_graphic())
}

fn webhooks(path: &str, member: &ast::Member, out: &mut Vec<Diagnostic>) {
    use jadpo_std::provider::SignatureScheme;
    let span = node_span(path, member.syntax());
    let Some(block) = member.block() else {
        out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`webhooks:` isn't a block")
                .at(span, "not a block")
                .reason("`webhooks:` says how the provider signs its webhooks, `check:`, and where each event's id and type are in its body, `event_id:` and `event_type:`.")
                .next("Write `webhooks: { check: SignatureScheme.stripe  event_id: \"id\"  event_type: \"type\" }`"),
        );
        return;
    };
    nested_keys(path, "webhooks", member, &WEBHOOK_KEYS, out);
    let members = tree::members(Some(block));
    if let Some((_, inner)) = members
        .iter()
        .find(|(name, _)| tree::name_text(name).as_deref() == Some("request_id_header"))
    {
        request_id_header(path, inner, "webhooks", out);
    }
    let find = |key: &str| {
        members
            .iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(key))
            .map(|(_, inner)| inner)
    };
    let value_span = |inner: &ast::Member| {
        inner.value().map_or_else(
            || node_span(path, inner.syntax()),
            |value| node_span(path, value.syntax()),
        )
    };
    let schemes: Vec<String> = SignatureScheme::BUILT
        .iter()
        .map(|name| format!("`SignatureScheme.{name}`"))
        .collect();
    let scheme = match find("check") {
        None => {
            out.push(
                Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`webhooks:` doesn't give `check:`")
                    .at(span.clone(), "no `check:`")
                    .reason(format!(
                        "`check:` names how the provider signs its webhooks, which the runtime checks before anything in one is kept: {}.",
                        crate::or_list(&schemes)
                    ))
                    .next("Add `check:` with the provider's scheme, such as `check: SignatureScheme.standard_webhooks`"),
            );
            None
        }
        Some(inner) => {
            let written = inner
                .value()
                .map(|value| tree::written(value.syntax()))
                .unwrap_or_default();
            let name = written.strip_prefix("SignatureScheme.").unwrap_or_default();
            if SignatureScheme::BUILT.contains(&name) {
                Some(name.to_string())
            } else {
                out.push(
                    Diagnostic::new(
                        &rule::PACKAGE_PROVIDER_INVALID,
                        format!("`{written}` isn't a signature scheme"),
                    )
                    .at(value_span(inner), "not a signature scheme")
                    .reason(format!(
                        "`check:` names one of the built-in signature schemes: {}.",
                        crate::or_list(&schemes)
                    ))
                    .next("Name the scheme the provider signs with, such as `SignatureScheme.standard_webhooks`"),
                );
                None
            }
        }
    };
    match (scheme.as_deref(), find("header")) {
        (Some("hmac_sha256"), None) => out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`webhooks:` doesn't give `header:`")
                .at(span.clone(), "no `header:`")
                .reason("`SignatureScheme.hmac_sha256` reads the signature from the header the provider names, which `header:` gives.")
                .next("Add `header:` with the provider's header, such as `header: \"X-Signature\"`"),
        ),
        (Some("hmac_sha256"), Some(inner)) => {
            let fits = matches!(
                inner.value().as_ref().map(crate::types::Const::from_expr),
                Some(crate::types::Const::Str(text)) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            );
            if !fits {
                out.push(
                    Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, "`header:` isn't a header's name")
                        .at(value_span(inner), "not a header's name")
                        .reason("`header:` names the header the signature comes in, as text of letters, digits and dashes.")
                        .next("Write the header's name as text, such as `header: \"X-Signature\"`"),
                );
            }
        }
        (Some(other), Some(inner)) => out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                format!("`SignatureScheme.{other}` takes no `header:`"),
            )
            .at(value_span(inner), "not read")
            .reason(format!(
                "Only `SignatureScheme.hmac_sha256` reads a header the provider names; `SignatureScheme.{other}` knows where its signature is."
            ))
            .next("Remove `header:`"),
        ),
        _ => {}
    }
    for (key, required) in [
        ("event_id", true),
        ("event_type", true),
        ("occurred_at", false),
    ] {
        match find(key) {
            None if required => out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("`webhooks:` doesn't give `{key}:`"),
                )
                .at(span.clone(), format!("no `{key}:`"))
                .reason(
                    "`event_id:` says where each webhook's event id is in its body, by which repeats are dropped, and `event_type:` where its type is, which names the event it carries.",
                )
                .next(format!("Add `{key}:` with the place in the body, such as `{key}: \"{}\"`", if key == "event_id" { "id" } else { "type" })),
            ),
            None => {}
            Some(inner) => {
                let fits = matches!(
                    inner.value().as_ref().map(crate::types::Const::from_expr),
                    Some(crate::types::Const::Str(text)) if !text.is_empty() && text.split('.').all(|part| !part.is_empty())
                );
                if !fits {
                    out.push(
                        Diagnostic::new(
                            &rule::PACKAGE_PROVIDER_INVALID,
                            format!("`{key}:` isn't a place in the body"),
                        )
                        .at(value_span(inner), "not a place")
                        .reason(format!(
                            "`{key}:` says where in a webhook's JSON body the value is, as its members' names from the root joined by dots, such as `\"data.id\"`."
                        ))
                        .next(format!("Write `{key}:` as text, such as `{key}: \"id\"`")),
                    );
                }
            }
        }
    }
    if let Some(inner) = find("reply_format") {
        let written = inner
            .value()
            .map(|value| tree::written(value.syntax()))
            .unwrap_or_default();
        let named = written.strip_prefix("ReplyFormat.").unwrap_or_default();
        if !REPLY_FORMATS.contains(&named) {
            out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("`{written}` isn't a reply format"),
                )
                .at(value_span(inner), "not a reply format")
                .reason("`reply_format:` says how the runtime writes a reply its provider waits for: `ReplyFormat.json`, the package's JSON, which is what it is when left out, or `ReplyFormat.xml`, as Twilio takes TwiML.")
                .next("Write `reply_format: ReplyFormat.xml`, or remove it for JSON"),
            );
        }
    }
    if let Some(inner) = find("handshake") {
        use jadpo_std::provider::WebhookHandshake;
        let written = inner
            .value()
            .map(|value| tree::written(value.syntax()))
            .unwrap_or_default();
        let name = written
            .strip_prefix("WebhookHandshake.")
            .unwrap_or_default();
        let handshakes: Vec<String> = WebhookHandshake::NAMED
            .iter()
            .map(|name| format!("`WebhookHandshake.{name}`"))
            .collect();
        match WebhookHandshake::from_name(name) {
            None => out.push(
                Diagnostic::new(
                    &rule::PACKAGE_PROVIDER_INVALID,
                    format!("`{written}` isn't a webhook handshake"),
                )
                .at(value_span(inner), "not a handshake")
                .reason(format!(
                    "`handshake:` names how the provider checks an address before sending to it, one of the built-in rules the runtime answers: {}.",
                    crate::or_list(&handshakes)
                ))
                .next("Name the provider's handshake, such as `WebhookHandshake.slack`"),
            ),
            // SNS's confirmation and Slack's challenge are signed as their
            // provider's events are, and checked before they are answered.
            Some(handshake) => {
                if let (Some(needed), Some(scheme)) = (handshake.scheme(), scheme.as_deref())
                    && needed != scheme
                {
                    out.push(
                        Diagnostic::new(
                            &rule::PACKAGE_PROVIDER_INVALID,
                            format!("`WebhookHandshake.{name}` needs `SignatureScheme.{needed}`"),
                        )
                        .at(value_span(inner), "signed otherwise")
                        .reason(format!(
                            "The provider signs its handshake as it signs its webhooks, with `SignatureScheme.{needed}`, and the runtime checks that signature before it answers."
                        ))
                        .next(format!("Write `check: SignatureScheme.{needed}`")),
                    );
                }
            }
        }
    }
}

/// A block's keys, each one of `keys`.
fn nested_keys(
    path: &str,
    key: &str,
    member: &ast::Member,
    keys: &[&str],
    out: &mut Vec<Diagnostic>,
) {
    for (name, _) in tree::members(member.block()) {
        let inner = tree::name_text(&name).unwrap_or_default();
        if keys.contains(&inner.as_str()) {
            continue;
        }
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_PROVIDER_INVALID,
                format!("`{key}:` has no key `{inner}:`"),
            )
            .at(node_span(path, name.syntax()), "not one of its keys")
            .reason(format!(
                "`{key}:` holds {}.",
                crate::and_list(
                    &keys
                        .iter()
                        .map(|key| format!("`{key}:`"))
                        .collect::<Vec<_>>()
                )
            ))
            .next(format!("Remove `{inner}:`")),
        );
    }
}

/// A package's name against the app's (area 11, "Names"): its own
/// integration can't take a reserved brand name, and no package's name
/// can be a domain's, a library's or a declaration's of the app, or
/// another package's.
fn names(db: &dyn Db, project: Project, package: &Package, out: &mut Vec<Diagnostic>) {
    let home = &package.home;
    let Some(first) = package.files.first() else {
        return;
    };
    let at = package
        .files
        .iter()
        .find(|file| *file.path(db) == index_path(home))
        .unwrap_or(first)
        .path(db)
        .clone();
    let span = file_span(&at);
    let folded = home.name.replace('_', "");
    if !home.installed && RESERVED.contains(&folded.as_str()) {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_RESERVED_NAME,
                format!("`{}` is a reserved provider name", home.code),
            )
            .at(span.clone(), "")
            .reason(format!(
                "Jadpo keeps a few provider names for official packages, none of which exists yet, so `{}` in code can't come to mean two things. The app's own integration takes a name of its own.",
                home.code
            ))
            .next(format!(
                "Rename the folder `{}` to a name of the app's own, such as `{}_api`, and the index with it",
                home.folder, home.name
            )),
        );
    }
    let table = symbols(db, project);
    let mut taken: Vec<String> = Vec::new();
    if table.domains.contains(&home.name) {
        taken.push(format!("domain `{}`", home.name));
    }
    for (name, found) in &table.declarations {
        if *name != home.code && to_snake(name) != home.name {
            continue;
        }
        for symbol in found {
            if symbol.ownership.package().is_some() || symbol.provided.is_some() {
                continue;
            }
            let is_library = symbol.kind == ItemKind::Library && symbol.library.is_none();
            if *name == home.code || is_library {
                taken.push(format!(
                    "{} `{name}` in `{}`",
                    symbol.kind.word(),
                    symbol.path
                ));
            }
        }
    }
    // While two versions are held, a library package's text is worded
    // under its folder's name and version (`postcodes_v3: { }`), which no
    // domain can share either (chunk 7.1c3).
    if home.through != home.code
        && table.domains.contains(&home.wording_key())
        && package
            .files
            .iter()
            .any(|file| location(db, project, *file).place == Place::Folder(Folder::Translations))
    {
        taken.push(format!(
            "domain `{}`, the key its wording takes while two versions are held",
            home.wording_key()
        ));
    }
    // Two versions of one package, both installed or both the app's own,
    // sit side by side with names carrying the version (chunk 7.1c2); an
    // installed package and the app's own of one name are a clash.
    if let Some(homes) = table.homes.get(&home.code)
        && let Some(other) = homes
            .iter()
            .find(|other| other.folder < home.folder && other.installed != home.installed)
    {
        taken.push(format!(
            "package `{}` in `{}`",
            other.versioned(),
            other.folder
        ));
    }
    if taken.is_empty() {
        return;
    }
    out.push(
        Diagnostic::new(
            &rule::PACKAGE_NAME_TAKEN,
            format!("Package `{}`'s name is already taken", home.code),
        )
        .at(span, "")
        .reason(format!(
            "A package's name joins the names of the app's domains and libraries, which are unique among themselves, and two packages never share a name in code, so `{}.` means one thing; it is already {}.",
            home.code,
            crate::and_list(&taken)
        ))
        .next(if home.installed {
            "Rename the app's own declaration with `jadpo rename` first, then install the package".to_string()
        } else {
            "Rename one of them".to_string()
        }),
    );
}

/// An installed package against the lock: its line, its digest and, for a
/// proprietary package, a git source.
fn locked(
    db: &dyn Db,
    project: Project,
    package: &Package,
    index: Option<&Index>,
    lock: Option<&(String, Vec<Locked>)>,
    out: &mut Vec<Diagnostic>,
) {
    let home = &package.home;
    let at = index_path(home);
    let at = if package.files.iter().any(|file| *file.path(db) == at) {
        at
    } else {
        package
            .files
            .first()
            .map_or_else(|| home.folder.clone(), |file| file.path(db).clone())
    };
    let line =
        lock.and_then(|(_, lines)| lines.iter().find(|line| line.package == home.versioned()));
    let Some(line) = line else {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_NOT_LOCKED,
                format!("Package `{}` isn't in `{}`", home.versioned(), jadpo_db::LOCK),
            )
            .at(file_span(&at), "")
            .reason(format!(
                "`{}/` holds only installed packages, each with its line in `{}`: its version, digest and source. A package with no line was copied in rather than installed, so nothing says where it came from.",
                jadpo_db::PACKAGES,
                jadpo_db::LOCK
            ))
            .next(format!(
                "Install it with `jadpo package add`, or, if it is the app's own code, move it to `shared/{}/{}/{}/`",
                jadpo_db::PROVIDERS,
                home.name,
                home.version
            )),
        );
        return;
    };
    let digest = match &line.source {
        Source::Registry { digest, .. }
        | Source::Git { digest, .. }
        | Source::Path { digest, .. }
        | Source::App { digest, .. } => digest,
        Source::Link { .. } => return,
    };
    let now = digest_of(db, project, home);
    if now.as_deref() != Ok(digest.as_str()) {
        let found = match &now {
            Ok(now) => format!("its files now give `{now}`"),
            Err(path) => format!("`{path}` can't be read"),
        };
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_DIGEST_MISMATCH,
                format!(
                    "Package `{}` differs from what was installed",
                    home.versioned()
                ),
            )
            .at(file_span(&at), "")
            .reason(format!(
                "An installed package is read-only: `{}` locks it with digest `{digest}`, and {found}, so a file in `{}/` was changed, added or removed since it was installed.",
                jadpo_db::LOCK,
                home.folder
            ))
            .next(format!(
                "Restore `{}/` from version control, or install it again from its source with `jadpo package update {}`; change the app's own code instead",
                home.folder,
                // `update` needs the version while two are held.
                if home.through == home.code {
                    home.name.clone()
                } else {
                    home.versioned()
                }
            )),
        );
    }
    if let Some(Index {
        licence: Some(licence),
        licence_span: Some(span),
    }) = index
        && licence == PROPRIETARY
        && !matches!(line.source, Source::Git { .. } | Source::App { .. })
    {
        out.push(
            Diagnostic::new(
                &rule::PACKAGE_LICENCE_NOT_ALLOWED,
                format!(
                    "Package `{}` is proprietary but wasn't installed from git",
                    home.versioned()
                ),
            )
            .at(span.clone(), "proprietary")
            .reason("Only a company's private package may be `Licence.proprietary`: one installed from git, or made from another Jadpo app's API; the registry and other sources carry packages others may use.")
            .next("Install the package from its git repository, or publish it under one of the open licences"),
        );
    }
}

/// An installed package's digest from the files it holds now, or the path
/// of one that can't be read.
pub fn digest_of(db: &dyn Db, project: Project, home: &PackageHome) -> Result<String, String> {
    let prefix = format!("{}/", home.folder);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for &file in project.files(db).iter().chain(project.lazy(db)) {
        if let Some(relative) = file.path(db).strip_prefix(&prefix) {
            files.push((relative.to_string(), file.text(db).clone().into_bytes()));
        }
    }
    for record in project.records(db) {
        if let Some(relative) = record.path.strip_prefix(&prefix) {
            match &record.text {
                Ok(text) => files.push((relative.to_string(), text.clone().into_bytes())),
                Err(_) => return Err(record.path.clone()),
            }
        }
    }
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    Ok(package_digest(&borrowed))
}

fn not_installed(path: &str, line: &Locked) -> Diagnostic {
    let folder = folder_of(&line.package);
    Diagnostic::new(
        &rule::PACKAGE_NOT_INSTALLED,
        format!("`{}` names `{}`, which isn't installed", jadpo_db::LOCK, line.package),
    )
    .at(file_span(path), "")
    .reason(format!(
        "Each line of the lock is a package in `{}/`; `{}` has none at `{folder}/`, so the lock and the folder disagree, as removing the folder by hand leaves them.",
        jadpo_db::PACKAGES,
        line.package
    ))
    .next(format!(
        "Restore `{folder}/` from version control, or remove the package with `jadpo package remove`"
    ))
}

/// `packages/<name>/<version>` for `Name.vN`.
fn folder_of(package: &str) -> String {
    match package.rsplit_once('.') {
        Some((name, version)) => format!("{}/{}/{version}", jadpo_db::PACKAGES, to_snake(name)),
        None => format!("{}/{package}", jadpo_db::PACKAGES),
    }
}
