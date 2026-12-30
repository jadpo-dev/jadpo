//! `jadpo package` (area 11, "The surface" and "Developing and publishing
//! a package"; area 14; chunks 7.1b and 7.1b2): `show` prints a package's
//! description, licence, version, kind and public surface, or one
//! declaration in full, or its guide; `check` runs the publishing bar in a
//! package's own repository, its examples as tests, and writes its
//! `surface.jadpo_record` and its changelog's new section. `import` reads
//! a provider's description into the app's own integration
//! ([`crate::package_import`], chunk 7.2). Installing (`add`, `update`,
//! `remove`, `link`, `unlink`) is in [`crate::install`], and starting a package
//! (`new`) in [`crate::package_new`].
//!
//! `show` answers what the package is first, its facts on the grid, then a
//! list per section and a footer counting them, and the one command that
//! shows a declaration in full:
//!
//! ```text
//! UK postcodes: reading and normalising them.
//!   package   Postcodes.v2
//!   kind      library
//!   version   2.1.0
//!   source    path ../postcodes
//!   …
//!
//! Functions
//!   uk.parse         (written: WrittenPostcode) fails InvalidPostcode -> UkPostcode
//!
//! ✓ Postcodes.v2  1 function · 2 types · 1 failure
//! → jadpo package show postcodes uk.parse  shows one in full, with its file
//! ```
//!
//! `check` prints the package's problems at their places in its folder,
//! then the bar as a list, a row per item with its state as a symbol and a
//! word, then what it wrote and the footer:
//!
//! ```text
//! Publishing bar
//! ✓ compiles   passed  no errors
//! ✓ examples   passed  2 examples, every failure shown
//! ✓ version    passed  2.1.0, 1 added since 2.0.0
//! ✓ changelog  passed  2.1.0 says why
//!
//! ✓ Wrote surface.jadpo_record and CHANGELOG.md
//! ✓ package check passed  Postcodes.v2 2.1.0 · 7 passed
//! → git tag v2.1.0  tags the release once surface.jadpo_record is committed
//! ```
//!
//! A release's facts and change record come above the bar, and `verify` is
//! this bar run as the registry runs it ([`crate::package_release`]).
//!
//! A provider package whose operations send personal data says which, before
//! the bar: each operation with what it sends and its category, and the
//! hosts it goes to (area 15; chunk V5):
//!
//! ```text
//! Personal data sent
//!   to https://api.acme-pay.example
//!   to https://sandbox.acme-pay.example
//!   customers.create  CustomerRequest.name   identifying
//!   customers.create  CustomerRequest.notes  health, sensitive
//!   customers.create  CustomerRequest.plan   personal: none
//! ```
//!
//! and after them each field it labels `personal: none` (chunk K8).
//!
//! The package is checked placed as the app's own integration in a scratch
//! app (the golden rule: a package compiles as the app's own code does),
//! and every path is shown relative to the package's folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use jadpo_check::ai_personal::Holder;
use jadpo_check::personal_data::PackageSend;
use jadpo_check::publishing::{self, Bump};
use jadpo_check::release::{self, ChangeEntry};
use jadpo_check::surface::{self, Declaration, Surface, What, first_paragraph};
use jadpo_db::{Locked, Source};
use jadpo_diag::{Decider, Diagnostic, nearest, rule};
use jadpo_term::{Block, Fact, Json, Outcome, Row, RowState, Screen};

use crate::fmt::project_needed;
use crate::package_release::{self, Behaviour, Previous};
use crate::run::{Call, Reply, either, quoted};
use crate::table::Value;

/// What `jadpo package` does today.
pub const ACTIONS: &[Value] = &[
    Value {
        name: "new",
        description: "Start a package in its own repository",
    },
    Value {
        name: "show",
        description: "Show a package's surface, one declaration, or its guide",
    },
    Value {
        name: "check",
        description: "Run the publishing bar and write surface.jadpo_record",
    },
    Value {
        name: "verify",
        description: "Run the bar as the registry does, and write all a release shows",
    },
    Value {
        name: "import",
        description: "Read a provider's OpenAPI document into the app",
    },
    Value {
        name: "record",
        description: "Call a provider's sandbox and keep the answer as a recording",
    },
    Value {
        name: "conform",
        description: "Run a capability's conformance suite against a package",
    },
    Value {
        name: "protocol",
        description: "Check a registry's OpenAPI document against the registry protocol",
    },
    Value {
        name: "add",
        description: "Install a package from a folder or a git repository's tag",
    },
    Value {
        name: "update",
        description: "Move an installed package to its newest release",
    },
    Value {
        name: "remove",
        description: "Remove an installed package the app no longer uses",
    },
    Value {
        name: "link",
        description: "Compile the app against a package's live checkout",
    },
    Value {
        name: "unlink",
        description: "Go back to the installed version of a linked package",
    },
    Value {
        name: "recipe",
        description: "Copy one of a package's recipes into a domain",
    },
    Value {
        name: "search",
        description: "Find packages and standard-library functions for a need",
    },
    Value {
        name: "audit",
        description: "List the advisories against the app's packages",
    },
    Value {
        name: "outdated",
        description: "List each installed package's newer releases and advisories",
    },
    Value {
        name: "publish",
        description: "Ask the registry to release the package from a tag",
    },
    Value {
        name: "preview",
        description: "Serve the package's registry page locally",
    },
];

pub fn package(call: &Call) -> Reply {
    let names: Vec<&str> = ACTIONS.iter().map(|action| action.name).collect();
    let action = call.arguments.first().map(String::as_str);
    if call.flag("--guide") && action != Some("show") {
        return Reply::failed(arguments(
            "`--guide` goes with `jadpo package show`".to_string(),
            "`--guide` prints a package's `GUIDE.md`, which only `show` does.".to_string(),
            "Run `jadpo package show <name> --guide`".to_string(),
        ));
    }
    for (flag, goes_with, with) in [
        (
            "--to",
            &["add", "update", "search"][..],
            "`add`, `update` and `search`",
        ),
        ("--from", &["search"][..], "`search`"),
        ("--kind", &["search"][..], "`search`"),
        ("--publisher", &["verify", "new"][..], "`verify` and `new`"),
    ] {
        if call.value(flag).is_some() && !action.is_some_and(|action| goes_with.contains(&action)) {
            return Reply::failed(arguments(
                format!("`{flag}` goes with {with}"),
                "No other action of `jadpo package` reads it.".to_string(),
                format!("Run `jadpo package {} ... {flag} <value>`", goes_with[0]),
            ));
        }
    }
    for flag in ["--library", "--provider"] {
        if call.flag(flag) && action != Some("new") {
            return Reply::failed(arguments(
                format!("`{flag}` goes with `jadpo package new`"),
                "It says what kind of package to start, which only `new` does.".to_string(),
                format!("Run `jadpo package new <Name> {flag}`"),
            ));
        }
    }
    if call.flag("--plan") && action != Some("update") {
        return Reply::failed(arguments(
            "`--plan` goes with `jadpo package update`".to_string(),
            "It shows what an update would reach in the app and changes nothing, which only `update` does.".to_string(),
            "Run `jadpo package update <name> --plan`".to_string(),
        ));
    }
    if call.flag("--dry-run") && action != Some("publish") {
        return Reply::failed(arguments(
            "`--dry-run` goes with `jadpo package publish`".to_string(),
            "It runs the registry's verifier on the pushed tag and publishes nothing, which only `publish` does.".to_string(),
            "Run `jadpo package publish --dry-run`".to_string(),
        ));
    }
    match action {
        None => Reply::failed(arguments(
            "`jadpo package` needs something to do".to_string(),
            "`jadpo package show <name>` prints a package's surface, and `jadpo package check` runs the publishing bar in a package's own folder.".to_string(),
            "Run `jadpo package show <name>` or `jadpo package check`".to_string(),
        )),
        Some("new") => crate::package_new::new(call),
        Some("show") => show(call),
        Some("check") => check(call),
        Some("verify") => package_release::verify(call),
        Some("add") => crate::install::add(call),
        Some("update") => crate::install::update(call),
        Some("remove") => crate::install::remove(call),
        Some("link") => crate::install::link(call),
        Some("unlink") => crate::install::unlink(call),
        Some("import") => crate::package_import::import(call),
        Some("record") => crate::package_record::record(call),
        Some("conform") => crate::package_conform::conform(call),
        Some("protocol") => crate::package_protocol::protocol(call),
        Some("recipe") => crate::package_recipe::recipe(call),
        Some("search") => crate::package_search::search(call),
        Some("audit") => crate::package_audit::audit(call),
        Some("outdated") => crate::package_outdated::outdated(call),
        Some("publish") => crate::package_publish::publish(call),
        Some("preview") => crate::package_preview::preview(call),
        Some(other) => {
            let reason = format!("`jadpo package` can {}.", either(&quoted(&names)));
            Reply::failed(match nearest(other, names.iter().copied()) {
                Some(near) => arguments(
                    format!("`{other}` isn't something `jadpo package` does"),
                    format!("{reason} Did you mean `{near}`?"),
                    format!("Use `jadpo package {near}`"),
                ),
                None => arguments(
                    format!("`{other}` isn't something `jadpo package` does"),
                    reason,
                    "Run `jadpo package show <name>` or `jadpo package check`".to_string(),
                ),
            })
        }
    }
}

pub(crate) fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_PACKAGE_ARGUMENTS, message)
        .reason(reason)
        .next(next)
}

pub(crate) fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

// --- show ------------------------------------------------------------------

fn show(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_needed("package show");
    };
    // A package is shown whole, its resources the app doesn't call
    // included (chunk 7.1c2).
    let loaded = jadpo_db::load_whole(&root);
    let (db, project) = (&loaded.db, loaded.project);
    let homes = surface::homes(db, project);
    let folders: Vec<String> = homes.values().map(|home| home.name.clone()).collect();
    let Some(wanted) = call.arguments.get(1) else {
        let reason = if folders.is_empty() {
            "The project holds no package: none in `packages/` or `shared/providers/`.".to_string()
        } else {
            format!(
                "Give the package by its folder's name; the project holds {}.",
                and_list(&quoted(&folders))
            )
        };
        return Reply::failed(arguments(
            "`jadpo package show` needs a package".to_string(),
            reason,
            "Run `jadpo package show <name>`".to_string(),
        ));
    };
    let all: Vec<&jadpo_db::PackageHome> = homes
        .values()
        .filter(|home| {
            *wanted == home.name
                || *wanted == home.code
                || *wanted == home.versioned()
                || lock_line(&loaded, &home.versioned())
                    .is_some_and(|line| crate::install::registry_name_is(&line, wanted))
        })
        .collect();
    if let [first, .., last] = all.as_slice() {
        // Two versions side by side (chunk 7.1c2): each is its own package.
        let held: Vec<String> = all.iter().map(|home| home.versioned()).collect();
        return Reply::failed(arguments(
            format!("`{wanted}` names {} packages", all.len()),
            format!(
                "The project holds {} side by side, so `jadpo package show` needs the version too.",
                and_list(&quoted(&held))
            ),
            format!(
                "Use `jadpo package show {}` or `jadpo package show {}`",
                first.versioned(),
                last.versioned()
            ),
        ));
    }
    let found = all.first().copied();
    let Some(home) = found else {
        let diagnostic = |reason: String, next: String| {
            arguments(
                format!("`{wanted}` isn't a package in this project"),
                reason,
                next,
            )
        };
        if folders.is_empty() {
            return Reply::failed(diagnostic(
                "The project holds no package: none in `packages/` or `shared/providers/`."
                    .to_string(),
                "Install one with `jadpo package add`, or write the app's own in `shared/providers/<name>/<version>/`".to_string(),
            ));
        }
        let holds = format!("The project holds {}.", and_list(&quoted(&folders)));
        return Reply::failed(match nearest(wanted, folders.iter().map(String::as_str)) {
            Some(near) => diagnostic(
                format!("{holds} Did you mean `{near}`?"),
                format!("Use `jadpo package show {near}`"),
            ),
            None => diagnostic(holds, "Run `jadpo package show <name>`".to_string()),
        });
    };
    let Some(surface) = surface::surface(db, project, &home.folder) else {
        return Reply::failed(arguments(
            format!("`{wanted}` isn't a package in this project"),
            "Its folder holds no package.".to_string(),
            "Run `jadpo package show <name>`".to_string(),
        ));
    };
    let locked = lock_line(&loaded, &surface.package);
    if call.flag("--guide") {
        if call.arguments.len() > 2 {
            return Reply::failed(arguments(
                "`--guide` prints the package's guide, not a declaration's".to_string(),
                "A package's `GUIDE.md` says how to use the whole package.".to_string(),
                format!("Run `jadpo package show {} --guide`", home.name),
            ));
        }
        return guide(&loaded, &surface, &home.name);
    }
    match call.arguments.get(2) {
        Some(name) => declaration(&surface, &home.name, name),
        None => {
            // A package with errors may hold calls that can't be followed,
            // so its facts would say less than its code does. An installed
            // one compiled when it was installed.
            let prefix = format!("{}/", home.folder);
            let clean = surface.installed
                || !jadpo_check::check(db, project).iter().any(|problem| {
                    problem
                        .primary
                        .as_ref()
                        .is_some_and(|label| label.span.path.starts_with(&prefix))
                });
            let facts = clean
                .then(|| release::facts(db, project, &home.folder))
                .flatten();
            overview(&surface, facts.as_ref(), &home.name, locked.as_ref())
        }
    }
}

/// The package's line in the lock, when it is installed.
fn lock_line(loaded: &jadpo_db::Loaded, package: &str) -> Option<Locked> {
    let record = loaded
        .project
        .records(&loaded.db)
        .iter()
        .find(|record| record.path == jadpo_db::LOCK)?;
    let text = record.text.as_ref().ok()?;
    jadpo_db::parse_lock(text)
        .ok()?
        .into_iter()
        .find(|line| line.package == package)
}

/// The version a lock line holds, and where it came from, in words.
fn source_words(surface: &Surface, locked: Option<&Locked>) -> (Option<String>, String) {
    if !surface.installed {
        return (None, "the app's own".to_string());
    }
    match locked.map(|locked| &locked.source) {
        Some(Source::Path { version, path, .. }) => (Some(version.clone()), format!("path {path}")),
        Some(Source::Git {
            version,
            repository,
            tag,
            ..
        }) => (Some(version.clone()), format!("git {repository} tag {tag}")),
        Some(Source::Registry { version, name, .. }) => {
            (Some(version.clone()), format!("registry {name}"))
        }
        Some(source @ Source::App { version, .. }) => {
            (Some(version.clone()), crate::install::source_words(source))
        }
        Some(Source::Link { path }) => (None, format!("a link to {path}")),
        None => (None, "not in jadpo.lock".to_string()),
    }
}

/// A declaration's one line in a list.
fn summary(declaration: &Declaration) -> String {
    match &declaration.what {
        What::Operation {
            method,
            path,
            input,
            output,
            ..
        } => {
            let mut out = format!("{method} {path}");
            match (input, output) {
                (Some(input), Some(output)) => out.push_str(&format!("  {input} -> {output}")),
                (None, Some(output)) => out.push_str(&format!("  -> {output}")),
                (Some(input), None) => out.push_str(&format!("  {input}")),
                (None, None) => {}
            }
            out
        }
        What::Function {
            params,
            result,
            fails,
        }
        | What::Action {
            params,
            result,
            fails,
            ..
        } => {
            let params: Vec<String> = params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            let mut out = format!("({})", params.join(", "));
            if !fails.is_empty() {
                out.push_str(&format!(" fails {}", fails.join(", ")));
            }
            if let Some(result) = result {
                out.push_str(&format!(" -> {result}"));
            }
            out
        }
        What::Type {
            base,
            rules,
            fields,
            variants,
        } => {
            let inner: Vec<String> = if !variants.is_empty() {
                variants.iter().map(|(name, _)| name.clone()).collect()
            } else if !fields.is_empty() {
                fields.iter().map(|(n, t)| format!("{n}: {t}")).collect()
            } else {
                rules.iter().map(|(n, v)| format!("{n}: {v}")).collect()
            };
            if inner.is_empty() {
                base.clone()
            } else {
                format!("{base} {{ {} }}", inner.join(", "))
            }
        }
        What::Failure { kind, code, .. } => kind.clone().unwrap_or_else(|| code.clone()),
        What::Message { fields } => {
            let fields: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            format!("({})", fields.join(", "))
        }
        What::Recipe => declaration.file.clone(),
    }
}

/// The sections a package's surface lists, in the record's order.
const SECTIONS: [(&str, &str, &str); 6] = [
    ("operation", "Operations", "operation"),
    ("function", "Functions", "function"),
    ("message", "Messages", "message"),
    ("type", "Types", "type"),
    ("failure", "Failures", "failure"),
    ("recipe", "Recipes", "recipe"),
];

fn overview(
    surface: &Surface,
    facts: Option<&release::Facts>,
    folder_name: &str,
    locked: Option<&Locked>,
) -> Reply {
    let (version, source) = source_words(surface, locked);
    let headline = surface
        .description
        .as_deref()
        .and_then(first_paragraph)
        .unwrap_or_else(|| surface.package.clone());
    let mut fields: Vec<(String, String)> = vec![
        ("package".into(), surface.package.clone()),
        ("kind".into(), surface.kind.to_string()),
    ];
    if let Some(version) = &version {
        fields.push(("version".into(), version.clone()));
    }
    fields.push(("source".into(), source.clone()));
    if let Some(publisher) = &surface.publisher {
        fields.push(("publisher".into(), publisher.clone()));
    }
    if let Some(licence) = &surface.licence {
        fields.push(("licence".into(), licence.clone()));
    }
    if let Some(jadpo) = &surface.jadpo {
        fields.push(("jadpo".into(), jadpo.clone()));
    }
    if !surface.locales.is_empty() {
        fields.push(("locales".into(), surface.locales.join(", ")));
    }
    fields.push(("folder".into(), surface.folder.clone()));
    if surface.guide {
        fields.push(("guide".into(), surface::GUIDE.to_string()));
    }
    let mut screen = Screen::new().with(Block::Answer { headline, fields });
    if let Some(facts) = facts {
        screen.push(package_release::facts_block(facts));
    }
    if let Some(provider) = &surface.provider {
        let rows = provider
            .facts
            .iter()
            .map(|fact| match fact.rsplit_once(' ') {
                Some((name, value)) => Row::new(name, value),
                None => Row::new(fact.as_str(), ""),
            })
            .collect();
        screen.push(Block::list("Provider", rows));
    }
    let mut counts = Vec::new();
    for (word, heading, noun) in SECTIONS {
        let rows: Vec<Row> = surface
            .declarations
            .iter()
            .filter(|d| d.what.word() == word)
            .map(|d| Row::new(d.name.as_str(), summary(d)))
            .collect();
        if rows.is_empty() {
            continue;
        }
        counts.push(Fact::plain(plural(rows.len(), noun, &format!("{noun}s"))));
        screen.push(Block::list(heading, rows));
    }
    if counts.is_empty() {
        counts.push(Fact::plain("nothing public yet"));
    }
    screen.push(Block::summary(
        Outcome::Success,
        surface.package.clone(),
        counts,
    ));
    if let Some(first) = surface
        .declarations
        .iter()
        .find(|d| !matches!(d.what, What::Recipe))
    {
        screen.push(Block::hint(
            format!("jadpo package show {folder_name} {}", first.name),
            "shows one in full, with its file",
        ));
    }
    let data = Json::object([
        (
            "package",
            Json::object([
                ("name", Json::from(surface.package.as_str())),
                ("kind", Json::from(surface.kind)),
                ("version", version.as_deref().map_or(Json::Null, Json::from)),
                ("source", Json::from(source.as_str())),
                (
                    "publisher",
                    surface.publisher.as_deref().map_or(Json::Null, Json::from),
                ),
                (
                    "licence",
                    surface.licence.as_deref().map_or(Json::Null, Json::from),
                ),
                (
                    "jadpo",
                    surface.jadpo.as_deref().map_or(Json::Null, Json::from),
                ),
                ("folder", Json::from(surface.folder.as_str())),
                ("guide", surface.guide.into()),
                (
                    "locales",
                    Json::array(surface.locales.iter().map(String::as_str)),
                ),
                (
                    "description",
                    surface
                        .description
                        .as_deref()
                        .map_or(Json::Null, Json::from),
                ),
            ]),
        ),
        (
            "facts",
            facts.map_or(Json::Null, package_release::facts_json),
        ),
        (
            "provider",
            surface.provider.as_ref().map_or(Json::Null, |provider| {
                Json::object([(
                    "facts",
                    Json::array(provider.facts.iter().map(String::as_str)),
                )])
            }),
        ),
        (
            "declarations",
            Json::array(
                surface
                    .declarations
                    .iter()
                    .map(|d| declaration_json(&surface.folder, d)),
            ),
        ),
    ]);
    Reply::screen(screen, data)
}

fn declaration_json(folder: &str, declaration: &Declaration) -> Json {
    Json::object([
        ("name", Json::from(declaration.name.as_str())),
        ("kind", Json::from(declaration.what.word())),
        (
            "description",
            declaration
                .description
                .as_deref()
                .map_or(Json::Null, Json::from),
        ),
        ("file", Json::from(format!("{folder}/{}", declaration.file))),
        (
            "line",
            declaration
                .line
                .map_or(Json::Null, |line| Json::from(line as usize)),
        ),
        (
            "facts",
            Json::array(
                declaration
                    .facts()
                    .into_iter()
                    .map(|member| Json::from(member.line)),
            ),
        ),
    ])
}

fn declaration(surface: &Surface, folder_name: &str, name: &str) -> Reply {
    let Some(found) = surface.declaration(name) else {
        let names: Vec<String> = surface
            .declarations
            .iter()
            .map(|d| d.name.clone())
            .collect();
        let holds = if names.len() <= 10 {
            format!("Its public surface holds {}.", and_list(&quoted(&names)))
        } else {
            format!(
                "Its public surface holds {}.",
                plural(names.len(), "declaration", "declarations")
            )
        };
        let message = format!("`{}` has no public `{name}`", surface.package);
        return Reply::failed(match nearest(name, names.iter().map(String::as_str)) {
            Some(near) => arguments(
                message,
                format!("{holds} Did you mean `{near}`?"),
                format!("Use `jadpo package show {folder_name} {near}`"),
            ),
            None => arguments(
                message,
                holds,
                format!("Run `jadpo package show {folder_name}` to see them all"),
            ),
        });
    };
    let headline = found
        .description
        .as_deref()
        .and_then(first_paragraph)
        .unwrap_or_else(|| found.name.clone());
    let file = match found.line {
        Some(line) => format!("{}/{}:{line}", surface.folder, found.file),
        None => format!("{}/{}", surface.folder, found.file),
    };
    let mut fields: Vec<(String, String)> = vec![
        ("name".into(), found.name.clone()),
        ("kind".into(), found.what.word().to_string()),
        ("package".into(), surface.package.clone()),
        ("file".into(), file),
    ];
    let mut lists: Vec<Block> = Vec::new();
    match &found.what {
        What::Operation {
            method,
            path,
            input,
            output,
            wire_output,
            output_at,
            changes,
            idempotent,
            fails,
            source,
            confirmed,
        } => {
            fields.push(("request".into(), format!("{method} {path}")));
            if let Some(input) = input {
                fields.push(("input".into(), input.clone()));
            }
            if let Some(output) = output {
                fields.push(("output".into(), output.clone()));
            }
            // The answer as sent, beside the output it is decoded into
            // (chunk 7.2c2).
            if let Some((wire, decode)) = wire_output {
                fields.push(("sent as".into(), format!("{wire}, decoded by {decode}")));
            }
            if let Some(at) = output_at {
                fields.push(("output at".into(), at.clone()));
            }
            fields.push(("changes".into(), answer(*changes)));
            fields.push((
                "repeats".into(),
                if *idempotent {
                    "safely".into()
                } else {
                    "not safely".into()
                },
            ));
            if !fails.is_empty() {
                fields.push(("fails".into(), fails.join(", ")));
            }
            if let Some((how, docs)) = source {
                fields.push(("source".into(), how.clone()));
                if let Some(docs) = docs {
                    fields.push(("docs".into(), docs.clone()));
                }
            }
            fields.push((
                "checked".into(),
                confirmed.clone().map_or_else(
                    || "against no recording yet".to_string(),
                    |path| format!("against {path}"),
                ),
            ));
        }
        What::Function {
            params,
            result,
            fails,
        }
        | What::Action {
            params,
            result,
            fails,
            ..
        } => {
            let params: Vec<String> = params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            fields.push((
                "takes".into(),
                if params.is_empty() {
                    "nothing".to_string()
                } else {
                    params.join(", ")
                },
            ));
            fields.push((
                "returns".into(),
                result.clone().unwrap_or_else(|| "nothing".to_string()),
            ));
            if !fails.is_empty() {
                fields.push(("fails".into(), fails.join(", ")));
            }
            // What can follow its own changing call (chunk 7.5e).
            if let What::Action { after_effect, .. } = &found.what
                && !after_effect.is_empty()
            {
                fields.push(("after effect".into(), after_effect.join(", ")));
            }
        }
        What::Type {
            base,
            rules,
            fields: own,
            variants,
        } => {
            fields.push(("built on".into(), base.clone()));
            if !rules.is_empty() {
                let rules: Vec<String> = rules.iter().map(|(n, v)| format!("{n}: {v}")).collect();
                fields.push(("rules".into(), rules.join(", ")));
            }
            if !own.is_empty() {
                lists.push(Block::list(
                    "Fields",
                    own.iter()
                        .map(|(n, t)| Row::new(n.as_str(), t.as_str()))
                        .collect(),
                ));
            }
            if !variants.is_empty() {
                lists.push(Block::list(
                    "Variants",
                    variants
                        .iter()
                        .map(|(n, fields)| {
                            let inner: Vec<String> =
                                fields.iter().map(|(f, t)| format!("{f}: {t}")).collect();
                            Row::new(
                                n.as_str(),
                                if inner.is_empty() {
                                    String::new()
                                } else {
                                    format!("{{ {} }}", inner.join(", "))
                                },
                            )
                        })
                        .collect(),
                ));
            }
        }
        What::Failure {
            kind,
            code,
            message,
            wire_status,
            wire_name,
            fields: own,
        } => {
            if let Some(kind) = kind {
                fields.push(("failure".into(), kind.clone()));
            }
            fields.push(("code".into(), code.clone()));
            if let Some(message) = message {
                fields.push(("message".into(), message.clone()));
            }
            // How the provider answers it (area 11, "A provider's failures"): its status, then its own text.
            let answered: Vec<String> = wire_status
                .map(|status| status.to_string())
                .into_iter()
                .chain(wire_name.iter().map(|text| jadpo_db::record::quote(text)))
                .collect();
            if !answered.is_empty() {
                fields.push(("answered as".into(), answered.join(" ")));
            }
            if !own.is_empty() {
                lists.push(Block::list(
                    "Fields",
                    own.iter()
                        .map(|(n, t)| Row::new(n.as_str(), t.as_str()))
                        .collect(),
                ));
            }
        }
        What::Message { fields: own } => {
            let own: Vec<String> = own.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            fields.push((
                "takes".into(),
                if own.is_empty() {
                    "locale".to_string()
                } else {
                    format!("{}, locale", own.join(", "))
                },
            ));
            fields.push(("returns".into(), "PresentationText".into()));
            if !surface.locales.is_empty() {
                fields.push(("worded in".into(), surface.locales.join(", ")));
            }
        }
        What::Recipe => {}
    }
    let mut screen = Screen::new().with(Block::Answer { headline, fields });
    for list in lists {
        screen.push(list);
    }
    // A description longer than its first paragraph is printed whole.
    if let Some(description) = &found.description {
        let paragraphs: Vec<String> = description
            .split("\n\n")
            .map(|paragraph| {
                paragraph
                    .lines()
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|paragraph| !paragraph.is_empty())
            .collect();
        if paragraphs.len() > 1 {
            let mut lines = Vec::new();
            for (i, paragraph) in paragraphs.iter().enumerate() {
                if i > 0 {
                    lines.push(String::new());
                }
                lines.extend(wrap(paragraph, 76));
            }
            screen.push(Block::section("Description", lines));
        }
    }
    Reply::screen(
        screen,
        Json::object([
            ("package", Json::from(surface.package.as_str())),
            ("declaration", declaration_json(&surface.folder, found)),
        ]),
    )
}

fn answer(yes: bool) -> String {
    if yes { "yes" } else { "no" }.to_string()
}

/// Words to lines of at most `width` characters, a long word whole.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn guide(loaded: &jadpo_db::Loaded, surface: &Surface, folder_name: &str) -> Reply {
    let path = format!("{}/{}", surface.folder, surface::GUIDE);
    let text = loaded
        .project
        .records(&loaded.db)
        .iter()
        .find(|record| record.path == path)
        .and_then(|record| record.text.clone().ok());
    match text {
        Some(text) => Reply::raw(
            text.clone(),
            Json::object([
                ("package", Json::from(surface.package.as_str())),
                ("path", Json::from(path.as_str())),
                ("guide", Json::from(text.as_str())),
            ]),
        ),
        None => Reply::failed(arguments(
            format!("`{}` has no guide", surface.package),
            format!(
                "A package's `{}` says how to use it well; `{path}` isn't there.",
                surface::GUIDE
            ),
            format!("Run `jadpo package show {folder_name}` for its surface"),
        )),
    }
}

// --- check -----------------------------------------------------------------

/// One row of the publishing bar.
struct Item {
    name: &'static str,
    state: RowState,
    detail: String,
    /// A skipped row that won't be checked: nothing is owed, only said.
    left_out: bool,
    /// What `--json` says instead of `detail`, which the screen keeps
    /// short: the registry's page of a refused release shows it whole.
    whole: Option<String>,
}

impl Item {
    fn passed(name: &'static str, detail: impl Into<String>) -> Item {
        Item {
            name,
            state: RowState::Done,
            detail: detail.into(),
            left_out: false,
            whole: None,
        }
    }

    fn failed(name: &'static str, detail: impl Into<String>) -> Item {
        Item {
            name,
            state: RowState::Failed,
            detail: detail.into(),
            left_out: false,
            whole: None,
        }
    }

    fn later(name: &'static str, detail: impl Into<String>) -> Item {
        Item {
            name,
            state: RowState::Skipped,
            detail: detail.into(),
            left_out: false,
            whole: None,
        }
    }

    fn left_out(name: &'static str, detail: impl Into<String>) -> Item {
        Item {
            left_out: true,
            ..Item::later(name, detail)
        }
    }

    fn whole(self, detail: impl Into<String>) -> Item {
        Item {
            whole: Some(detail.into()),
            ..self
        }
    }

    fn word(&self) -> &'static str {
        if self.left_out {
            return "left out";
        }
        match self.state {
            RowState::Done => "passed",
            RowState::Failed => "failed",
            RowState::Skipped => "not checked yet",
        }
    }
}

/// A scratch app the package is checked in, removed when dropped.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub(crate) fn new() -> std::io::Result<Scratch> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        // Two scratch apps made in the same tick by one process (tests run
        // side by side) still get folders of their own.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("jadpo-package-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&path)?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The package's name in code from its index's text: `Postcodes.v2`.
pub(crate) fn index_name(text: &str) -> Option<String> {
    use jadpo_syntax::ast::{self, AstNode};
    let parse = jadpo_syntax::parse_file(text);
    let source = ast::SourceFile::cast(parse.syntax())?;
    source.decls().find_map(|decl| match decl {
        ast::Decl::PackageDecl(decl) => {
            let path = decl.path()?;
            Some(
                path.syntax()
                    .descendants_with_tokens()
                    .filter_map(|element| element.into_token())
                    .filter(|token| !token.kind().is_trivia())
                    .map(|token| token.text().to_string())
                    .collect(),
            )
        }
        _ => None,
    })
}

/// Every file under `folder`, relative, leaving out hidden entries and a
/// `build/` at its root.
pub(crate) fn package_files(folder: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if !(dir == folder && name == "build") {
                        pending.push(path);
                    }
                }
                Ok(kind) if kind.is_file() => {
                    if let Ok(relative) = path.strip_prefix(folder) {
                        out.push(
                            relative
                                .components()
                                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                                .collect::<Vec<_>>()
                                .join("/"),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    out.sort();
    out
}

pub(crate) fn no_package(command: &str) -> Reply {
    Reply::failed(arguments(
        "There is no package here".to_string(),
        format!(
            "`jadpo {command}` runs in a package's own folder, the one holding `{}`: its description, licence and the earliest Jadpo version it needs.",
            jadpo_db::PACKAGE_INDEX
        ),
        format!("Run it in the package's folder, or give the folder: `jadpo {command} <folder>`"),
    ))
}

/// A package's folder compiled as the app's own integration in a scratch
/// app (the golden rule: a package compiles as the app's own code does).
pub(crate) struct Compiled {
    pub scratch: Scratch,
    pub loaded: jadpo_db::Loaded,
    /// Where the package sits in the scratch app,
    /// `shared/providers/postcodes/v2`.
    pub mount: String,
    /// Its name and version label, `Postcodes.v2`.
    pub package: String,
    pub code: String,
    pub label: String,
    /// Its problems, paths still in the scratch app.
    pub problems: Vec<Diagnostic>,
}

impl Compiled {
    /// A path in the scratch app as the package's folder names it, when it
    /// is in the package.
    pub fn mount_relative<'a>(&self, path: &'a str) -> Option<&'a str> {
        path.strip_prefix(&format!("{}/", self.mount))
    }

    /// A path in the scratch app as the package's folder names it.
    pub fn relative(&self, path: &str) -> String {
        let prefix = format!("{}/", self.mount);
        path.strip_prefix(&prefix).unwrap_or(path).to_string()
    }

    /// The package's source texts, by path in its folder.
    pub fn sources(&self) -> BTreeMap<String, String> {
        let prefix = format!("{}/", self.mount);
        jadpo_db::source_texts(&self.loaded.db, self.loaded.project)
            .into_iter()
            .filter_map(|(path, text)| Some((path.strip_prefix(&prefix)?.to_string(), text)))
            .collect()
    }

    /// The package's surface, when it has one.
    pub fn surface(&self) -> Option<Surface> {
        surface::surface(&self.loaded.db, self.loaded.project, &self.mount)
    }
}

/// Compiles the package in `folder`; `Err(None)` when there is no package
/// there, `Err(Some(reply))` when the scratch app couldn't be written.
pub(crate) fn compile(folder: &Path, command: &str) -> Result<Compiled, Option<Reply>> {
    let index = std::fs::read_to_string(folder.join(jadpo_db::PACKAGE_INDEX)).map_err(|_| None)?;
    let package = index_name(&index).ok_or(None)?;
    let (code, label) = package.rsplit_once('.').ok_or(None)?;
    if !jadpo_db::is_version_label(label) || code.is_empty() {
        return Err(None);
    }
    let (code, label) = (code.to_string(), label.to_string());
    let mount = format!(
        "shared/{}/{}/{label}",
        jadpo_db::PROVIDERS,
        jadpo_db::to_snake(&code)
    );
    let scratch = Scratch::new().map_err(|error| {
        Some(write_failed(
            command,
            "a scratch folder",
            &error.to_string(),
        ))
    })?;
    let copied = std::fs::write(scratch.0.join("app.jadpo"), "application {}\n").and_then(|()| {
        for file in package_files(folder) {
            let to = scratch.0.join(&mount).join(&file);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(folder.join(&file), to)?;
        }
        Ok(())
    });
    if let Err(error) = copied {
        return Err(Some(write_failed(
            command,
            "the scratch app the package is checked in",
            &error.to_string(),
        )));
    }
    let loaded = jadpo_db::load(&scratch.0);
    let prefix = format!("{mount}/");
    let relative = |path: &str| path.strip_prefix(&prefix).unwrap_or(path).to_string();
    let mut problems: Vec<Diagnostic> = loaded
        .unreadable
        .iter()
        .map(|file| {
            Diagnostic::new(
                &rule::TOOLCHAIN_SOURCE_READ_FAILED,
                format!("`{}` couldn't be read", relative(&file.path)),
            )
            .reason(format!("Reading it failed: {}.", file.error))
            .next(format!(
                "Check it can be read, then run `jadpo {command}` again"
            ))
        })
        .collect();
    problems.extend(
        jadpo_check::check(&loaded.db, loaded.project)
            .into_iter()
            // An official package takes a name Jadpo keeps for it.
            .filter(|d| d.rule.id != rule::PACKAGE_RESERVED_NAME.id),
    );
    Ok(Compiled {
        scratch,
        loaded,
        mount,
        package,
        code,
        label,
        problems,
    })
}

/// The package's description and each public declaration's, as fields of
/// their own (area 11, "The verifier"), so the registry needn't read them
/// back out of the surface record; `null` until the package compiles.
fn descriptions_json(surface: Option<&Surface>) -> Json {
    let text = |description: &Option<String>| description.as_deref().map_or(Json::Null, Json::from);
    match surface {
        Some(surface) => Json::object([
            ("package", text(&surface.description)),
            (
                "declarations",
                Json::array(surface.declarations.iter().map(|declaration| {
                    Json::object([
                        ("name", Json::from(declaration.name.as_str())),
                        ("description", text(&declaration.description)),
                    ])
                })),
            ),
        ]),
        None => Json::Null,
    }
}

/// Shows each problem at its place in the package's folder.
pub(crate) fn in_package(compiled: &Compiled, diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .map(|mut d| {
            if let Some(label) = &mut d.primary {
                label.span.path = compiled.relative(&label.span.path);
            }
            for label in &mut d.secondary {
                label.span.path = compiled.relative(&label.span.path);
            }
            d
        })
        .collect()
}

fn check(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    if call.arguments.len() > 2 {
        return Reply::failed(arguments(
            format!(
                "`jadpo package check` takes one folder, not `{}`",
                call.arguments[2]
            ),
            "It checks the package in one folder.".to_string(),
            "Run `jadpo package check [<folder>]`".to_string(),
        ));
    }
    let folder = match call.arguments.get(1) {
        Some(argument) => cwd.join(argument),
        None => cwd.clone(),
    };
    // The release the registry holds, when a tag names one it never took
    // (area 14, Richard, 2026-11-07).
    let previous = match call.value("--previous") {
        None => Compared::Tags,
        Some("none") => Compared::First,
        Some(version) if semver(&format!("v{version}")).is_some() => {
            Compared::Version(version.to_string())
        }
        Some(other) => {
            return Reply::failed(arguments(
                format!("`{other}` isn't a release"),
                "For `jadpo package check`, `--previous` names the release the registry holds that this one follows, by its version, or `none` for a first release.".to_string(),
                "Run `jadpo package check --previous <version>`, such as `--previous 1.0.0`, or `--previous none`".to_string(),
            ));
        }
    };
    bar(call, &folder, Mode::Check { previous })
}

/// Which release `jadpo package check` compares with.
pub(crate) enum Compared {
    /// The last `v<version>` tag the checkout grew from.
    Tags,
    /// None: a first release, whatever tags there are.
    First,
    /// The tagged release with this version.
    Version(String),
}

/// How the bar runs.
pub(crate) enum Mode {
    /// `jadpo package check`: in the author's checkout, against the git
    /// tags or the release `--previous` names, writing the surface and the
    /// changelog's new section.
    Check { previous: Compared },
    /// `jadpo package verify`: on a commit as it stands, against the
    /// release given, writing nothing.
    /// With `run` false, none of the package's code runs: the verifier's
    /// first pass, whose facts its code can't touch.
    /// `publisher` is who the release was asked for, when that is known.
    Verify {
        previous: Option<Box<Previous>>,
        run: bool,
        publisher: Option<String>,
    },
}

/// Runs the publishing bar on the package in `folder`.
/// The bar's `publisher` row (area 11, "Names and publishers"). `check` is
/// also run by a package only used by path or from git, which needs none; what
/// the registry reads, `verify` and `publish`, can't go without.
fn publisher_row(
    verifying: bool,
    surface: Option<&Surface>,
    asked: Option<&str>,
    problems: &mut Vec<Diagnostic>,
) -> Item {
    let Some(surface) = surface else {
        return Item::later("publisher", "the package has errors");
    };
    let index = jadpo_db::PACKAGE_INDEX;
    match (&surface.publisher, asked) {
        (None, _) if !verifying => Item::left_out("publisher", "publishing needs it"),
        (None, _) => {
            problems.push(
                Diagnostic::new(
                    &rule::PUBLISH_PUBLISHER_MISSING,
                    format!("`{}` names no publisher", surface.package),
                )
                .reason(format!(
                    "The registry publishes it under the publisher `{index}` names, and only their releasers can confirm it, so a fork can't be published as the original."
                ))
                .next_for(
                    format!("Add `publisher: \"@<your handle>\"` to `{index}`, run `jadpo package check` and tag a new release"),
                    Decider::Human,
                ),
            );
            Item::failed("publisher", format!("`{index}` names none"))
        }
        (Some(named), Some(asked)) if named != asked => {
            problems.push(
                Diagnostic::new(
                    &rule::PUBLISH_PUBLISHER_MISMATCH,
                    format!("`{}` is `{named}`'s, not `{asked}`'s", surface.package),
                )
                .reason(format!(
                    "`{index}` names `{named}`, and this release was asked for `{asked}`."
                ))
                .next_for(
                    format!("Ask for it as `{named}`, or, if this is a fork of it, name your own handle in `{index}` and publish under that"),
                    Decider::Human,
                ),
            );
            Item::failed("publisher", format!("`{named}`, asked for `{asked}`"))
        }
        (Some(named), _) => Item::passed("publisher", named.clone()),
    }
}

/// The bar's `licence` row (area 11, "What publishing requires"). The registry
/// carries what others may use, so what it reads, `verify` and `publish`, can't
/// be proprietary; `check` is also run by a private package, which may be.
fn licence_row(
    verifying: bool,
    package: &str,
    licence: Option<&str>,
    jadpo: Option<&str>,
    problems: &mut Vec<Diagnostic>,
) -> Item {
    let (Some(licence), Some(jadpo)) = (licence, jadpo) else {
        return Item::failed("licence", "the index doesn't say");
    };
    if licence != "proprietary" {
        return Item::passed("licence", format!("{licence}, from Jadpo {jadpo}"));
    }
    if !verifying {
        return Item::passed("licence", "proprietary, registry refuses it");
    }
    let index = jadpo_db::PACKAGE_INDEX;
    problems.push(
        Diagnostic::new(
            &rule::PUBLISH_LICENCE_PROPRIETARY,
            format!("`{package}` is proprietary, and the public registry carries only open licences"),
        )
        .reason(format!(
            "`{index}` says `Licence.proprietary`, so only its owner may use it, and the registry carries packages others may use. A private package stays in git, where `jadpo package check` is all it needs."
        ))
        .next_for(
            format!("Choose an open licence in `{index}`, such as `Licence.mit`, run `jadpo package check` and tag a new release, or keep it private and install it from git"),
            Decider::Human,
        ),
    );
    Item::failed("licence", "proprietary")
}

pub(crate) fn bar(call: &Call, folder: &Path, mode: Mode) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let folder = folder.to_path_buf();
    let verifying = matches!(mode, Mode::Verify { .. });
    let running = !matches!(mode, Mode::Verify { run: false, .. });
    let asked = match &mode {
        Mode::Verify { publisher, .. } => publisher.clone(),
        Mode::Check { .. } => None,
    };
    let command = if verifying {
        "package verify"
    } else {
        "package check"
    };
    let compiled = match compile(&folder, command) {
        Ok(compiled) => compiled,
        Err(Some(reply)) => return reply,
        Err(None) => return no_package(command),
    };
    let (package, code, label, mount) = (
        compiled.package.clone(),
        compiled.code.clone(),
        compiled.label.clone(),
        compiled.mount.clone(),
    );
    // Another name would pass as a new major version, which nothing refuses.
    if let Mode::Verify {
        previous: Some(given),
        ..
    } = &mode
        && given
            .package
            .rsplit_once('.')
            .is_none_or(|(name, _)| name != code)
    {
        return Reply::failed(arguments(
            format!("`{}` isn't an earlier release of `{package}`", given.package),
            "A release is compared with the last one of its own package, whatever its major version: a package keeps its name in code.".to_string(),
            format!("Give an earlier release of `{code}` with `--previous`"),
        ));
    }
    let shown = jadpo_db::shown_root(&cwd, &folder);
    let (db, project) = (&compiled.loaded.db, compiled.loaded.project);
    let compile = compiled.problems.clone();
    let described = publishing::undescribed(db, project, &mount);
    let found = compiled.surface();
    let mut sources = compiled.sources();

    let mut items: Vec<Item> = Vec::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    // Which files a commit may hold: the registry refuses the rest before
    // anything is run.
    if verifying {
        match package_release::files_row(&folder) {
            Ok((row, refused)) => {
                items.push(match row {
                    Ok(detail) => Item::passed("files", detail),
                    Err(detail) => Item::failed("files", detail),
                });
                diagnostics.extend(refused);
            }
            Err(error) => {
                return write_failed(command, "the package's files", &error.to_string());
            }
        }
    }
    let compiled_cleanly = compile.is_empty();
    items.push(if compiled_cleanly {
        Item::passed("compiles", "no errors")
    } else {
        Item::failed("compiles", plural(compile.len(), "error", "errors"))
    });
    diagnostics.extend(in_package(&compiled, compile));
    items.push(if described.is_empty() {
        Item::passed("described", "every public declaration")
    } else {
        Item::failed(
            "described",
            format!("{} no description", plural(described.len(), "has", "have")),
        )
    });
    diagnostics.extend(in_package(&compiled, described));
    // A provider package's public types, each gone through against the
    // provider's documentation (area 11, "The scoped review and
    // unconfirmed operations"): what the names `package.standard_candidate`
    // reads can't tell. The row names the types and the step, for the
    // registry's page of a refused release; each type's finding is below.
    if let Some(review) = jadpo_check::review::public_review(db, project, &mount) {
        items.push(match review.unreviewed.as_slice() {
            [] if review.public == 0 => Item::passed("reviewed", "no public types"),
            [] => Item::passed("reviewed", "every public type"),
            names => {
                let listed: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
                let (them, verb) = if names.len() == 1 {
                    ("it", "isn't")
                } else {
                    ("each", "aren't")
                };
                Item::failed("reviewed", format!("{} not in `reviewed:`", names.len())).whole(
                    format!(
                        "{} {verb} reviewed: go through {them} against the provider's documentation, then add it to `reviewed:` {}",
                        and_list(&listed),
                        if review.imported {
                            "in `imported:` in `provider.jadpo`"
                        } else {
                            "in `provider.jadpo`"
                        },
                    ),
                )
            }
        });
        diagnostics.extend(in_package(&compiled, review.problems));
    }
    // A library package's translations: every language it ships is whole
    // (area 10, "Jadpo's and packages' text").
    let (worded, unworded) = jadpo_check::translations::packages::publishing(db, project, &mount);
    if !worded.is_empty() || !unworded.is_empty() {
        items.push(if unworded.is_empty() {
            Item::passed("wording", format!("every message in {}", worded.join(", ")))
        } else {
            Item::failed("wording", format!("{} missing", unworded.len()))
        });
        diagnostics.extend(in_package(&compiled, unworded));
    }
    let mut test_blocks: Vec<Block> = Vec::new();
    let mut decoders: Option<Item> = None;
    match (&found, compiled_cleanly) {
        (Some(_), true) if !running => {
            items.push(Item::later("examples", "not run"));
            items.push(Item::later("tests", "not run"));
        }
        (Some(surface), true) => {
            let ran = examples_and_tests(&compiled, surface, &sources);
            items.push(ran.examples);
            items.push(ran.tests);
            decoders = ran.decoders;
            diagnostics.extend(ran.problems);
            test_blocks = ran.blocks;
        }
        _ => {
            items.push(Item::later("examples", "the package has errors"));
            items.push(Item::later("tests", "the package has errors"));
        }
    }
    let data_files: Vec<String> = package_files(&folder);
    // Every decoder over every recording, run with its tests (chunk
    // 7.2d2).
    if let Some(decoders) = decoders {
        items.push(decoders);
    } else if found.as_ref().is_some_and(|s| s.kind == "provider")
        && data_files.iter().any(|f| f.starts_with("recordings/"))
    {
        items.push(Item::later(
            "decoders",
            if compiled_cleanly {
                "not run"
            } else {
                "the package has errors"
            },
        ));
    }
    // Each recipe compiled in the package's `sample/` app (chunk 7.6b).
    if data_files.iter().any(|f| f.starts_with("recipes/")) {
        match (&found, compiled_cleanly) {
            (Some(_), true) if !running => items.push(Item::later("recipes", "not run")),
            (Some(_), true) => {
                if let Some(ran) = crate::package_recipe::in_sample(&folder, &compiled) {
                    let item = if ran.waiting {
                        Item::later("recipes", ran.detail)
                    } else if ran.passed {
                        Item::passed("recipes", ran.detail)
                    } else {
                        Item::failed("recipes", ran.detail)
                    };
                    items.push(match ran.whole {
                        Some(whole) => item.whole(whole),
                        None => item,
                    });
                    diagnostics.extend(ran.problems);
                    sources.extend(ran.sources);
                    // Each failed recipe test's report, after the package's
                    // own (chunk K5).
                    test_blocks.extend(ran.blocks);
                }
            }
            _ => items.push(Item::later("recipes", "the package has errors")),
        }
    }

    // The suite of each capability it fills, against its recordings, in
    // the run that runs its code (chunk K4b): what the registry lists it
    // for a capability by. A suite that fails is shown, and refuses
    // nothing.
    let conformance = (running && compiled_cleanly && found.is_some())
        .then(|| crate::package_conform::release_runs(&compiled.scratch.0, &package, &folder));

    // What a release shows, once it compiles: a package with errors may
    // hold calls that can't be followed.
    let facts = compiled_cleanly
        .then(|| release::facts(db, project, &mount))
        .flatten();

    // The release it is compared with: the last of this major version, or
    // the last before it for a new major version's first release.
    let git = if verifying { None } else { Git::of(&folder) };
    let mut releases = git
        .as_ref()
        .map(|git| git.releases(&package))
        .unwrap_or_default();
    // `--previous` says which release the registry holds: none, or the one
    // tagged with its version, of this major version or an earlier one.
    let named = match &mode {
        Mode::Check { previous } => match previous {
            Compared::Tags => None,
            Compared::First => Some(None),
            Compared::Version(version) => {
                let held: Vec<Release> = git
                    .as_ref()
                    .map(|git| {
                        git.releases_of_code(&code)
                            .into_iter()
                            .filter(|release| git.in_history(&release.tag))
                            .collect()
                    })
                    .unwrap_or_default();
                let tags: Vec<String> = held.iter().map(|release| release.tag.clone()).collect();
                match held.into_iter().find(|release| release.version == *version) {
                    Some(release) => Some(Some(release)),
                    None => {
                        return Reply::failed(arguments(
                            format!("No tag holds release {version} of `{code}`"),
                            if tags.is_empty() {
                                "`--previous` names a release by its `v<version>` tag, and this checkout grew from none.".to_string()
                            } else {
                                format!(
                                    "`--previous` names a release by its `v<version>` tag, and this checkout grew from {}.",
                                    and_list(&crate::run::quoted(&tags))
                                )
                            },
                            "Name one of those releases, or `--previous none` for a first release"
                                .to_string(),
                        ));
                    }
                }
            }
        },
        Mode::Verify { .. } => None,
    };
    let mut previous: Option<Previous> = None;
    if let Mode::Verify {
        previous: Some(given),
        ..
    } = mode
    {
        if given.package == package {
            releases.push(Release {
                tag: String::new(),
                version: given.release.version.clone(),
                surface: given.release.surface.clone(),
            });
        }
        previous = Some(*given);
    }
    // Only the releases this checkout grew from count: a tag made later,
    // on this branch or another, isn't what it is compared with.
    if let Some(git) = &git {
        releases.retain(|release| git.in_history(&release.tag));
    }
    let chosen = named.is_some();
    // A release of an earlier major version is compared with as a new
    // major's first release is.
    let mut earlier_major: Option<Release> = None;
    if let Some(named) = named {
        releases.clear();
        match named {
            Some(release) if release.named() == package => releases.push(release),
            other => earlier_major = other,
        }
    }
    // A checkout unchanged since a release is that release, checked as
    // publishing and the verifier check it: against the release before.
    let unchanged = match (releases.first(), &git) {
        (Some(last), Some(git)) if !chosen => git.unchanged_since(&last.tag),
        _ => false,
    };
    let tagged: Option<Release> = unchanged.then(|| releases.remove(0));
    if !verifying && compiled_cleanly && found.is_some() {
        let last = releases.first().map(|last| Release {
            tag: last.tag.clone(),
            version: last.version.clone(),
            surface: last.surface.clone(),
        });
        let last = last.or_else(|| {
            if chosen {
                return earlier_major.take();
            }
            git.as_ref().and_then(|git| {
                let before = tagged.as_ref().and_then(|tagged| semver(&tagged.tag));
                git.releases_of_code(&code).into_iter().find(|release| {
                    git.in_history(&release.tag)
                        && before
                            .as_ref()
                            .is_none_or(|before| semver(&release.tag).as_ref() < Some(before))
                })
            })
        });
        if let (Some(git), Some(last)) = (&git, last) {
            let name = last.named();
            previous = Some(Previous::from_tag(git, last, &name));
        }
    }
    let new_major = previous
        .as_ref()
        .is_some_and(|given| given.package != package);
    let since = previous.as_ref().map(|given| given.release.version.clone());

    // The previous release's examples and tests against the new code. Its
    // row goes before the version's, and waits for the changelog's marks.
    let behaviour: Option<Behaviour> = match &previous {
        Some(given) if running && compiled_cleanly && found.is_some() => match &given.compiled {
            Some(old) => match package_release::run_previous(&folder, &compiled, old) {
                Ok(ran) => Some(ran),
                Err(error) => {
                    return write_failed(
                        command,
                        "the scratch app the last release's tests run in",
                        &error.to_string(),
                    );
                }
            },
            None => None,
        },
        _ => None,
    };
    let behaviour_row = items.len();

    // The change record.
    let mut record: Vec<ChangeEntry> = Vec::new();
    if let (Some(given), Some(surface), true) = (&previous, &found, compiled_cleanly) {
        record.extend(release::surface_changes(
            &given.release.surface,
            &surface.text(None),
        ));
        if let Some(facts) = &facts {
            record.extend(release::personal_data_changes(given.facts.as_ref(), facts));
        }
        for failed in behaviour.iter().flat_map(|ran| &ran.failed) {
            record.push(release::behaviour_changed(
                &failed.declaration,
                &failed.kind,
                &failed.test,
            ));
        }
    }

    // The version, from the last release's surface.
    let mut version: Option<String> = None;
    let mut hint: Option<String> = None;
    // A new version's changes, as its changelog lists them; `None` when
    // the version is one already released.
    let mut listed: Option<Vec<String>> = None;
    let listing = || -> Vec<String> {
        if record.is_empty() {
            vec!["no change to what it offers".to_string()]
        } else {
            record.iter().map(ChangeEntry::line).collect()
        }
    };
    match (&found, compiled_cleanly) {
        (Some(surface), true) => {
            let now = surface.text(None);
            let outcome = match releases.first() {
                Some(last) => {
                    publishing::version(label.as_str(), Some((&last.version, &last.surface)), &now)
                        .map(|bump| (bump.version.clone(), bump_words(&bump), Some(listing())))
                }
                None => publishing::version(label.as_str(), None, &now).map(|bump| match &since {
                    Some(since) => (
                        bump.version.clone(),
                        format!("{}, new major since {since}", bump.version),
                        Some(listing()),
                    ),
                    None => (
                        bump.version.clone(),
                        format!("{}, the first release", bump.version),
                        Some(vec!["first release".to_string()]),
                    ),
                }),
            };
            match outcome {
                Ok((next, words, list)) => {
                    let words = match &tagged {
                        Some(tagged) if tagged.version == next => {
                            format!("{next}, released as {}", tagged.tag)
                        }
                        _ => words,
                    };
                    items.push(Item::passed("version", words));
                    if list.is_some() && git.is_some() && tagged.is_none() {
                        hint = Some(next.clone());
                    }
                    listed = list;
                    version = Some(next);
                }
                Err(breaking) => {
                    let since = releases
                        .first()
                        .map(|last| last.version.clone())
                        .unwrap_or_default();
                    items.push(Item::failed(
                        "version",
                        format!(
                            "{} since {since}",
                            plural(breaking.len(), "breaking change", "breaking changes")
                        ),
                    ));
                    diagnostics.push(breaking_change(&package, &code, &label, &since, &breaking));
                }
            }
        }
        _ => {
            items.push(Item::later("version", "the package has errors"));
        }
    }

    // The changelog: the new version's list written from the surface, and
    // the author's why beneath it.
    let log_path = folder.join(publishing::CHANGELOG);
    let old_log = std::fs::read_to_string(&log_path).ok();
    let mut wrote_log = false;
    let mut stale_log = false;
    match (&version, &listed) {
        (Some(version), Some(list)) => {
            let released: Vec<String> = releases
                .iter()
                .map(|r| r.version.clone())
                .chain(since.clone())
                .collect();
            let log = publishing::changelog(old_log.as_deref(), version, list, &released);
            if old_log.as_deref() != Some(log.text.as_str()) {
                if verifying {
                    stale_log = true;
                } else {
                    if let Err(error) = std::fs::write(&log_path, &log.text) {
                        return write_failed(
                            "package check",
                            publishing::CHANGELOG,
                            &error.to_string(),
                        );
                    }
                    wrote_log = true;
                }
            }
            // A previous example or test that now fails needs marking a
            // fix, within a major version.
            let fixes = publishing::fixes(&log.text, version);
            for entry in &mut record {
                if entry.change == release::Change::BehaviourChanged {
                    entry.why = fixes.get(&entry.declaration).cloned();
                }
            }
            if let (Some(ran), Some(since)) = (&behaviour, &since) {
                let refused: Vec<_> = ran
                    .failed
                    .iter()
                    .filter(|failed| !new_major && !fixes.contains_key(&failed.declaration))
                    .collect();
                let next_major = label
                    .strip_prefix('v')
                    .and_then(|digits| digits.parse::<u64>().ok())
                    .map_or_else(
                        || "the package for the API's next version".to_string(),
                        |major| format!("`{code}.v{}`", major + 1),
                    );
                for failed in &refused {
                    diagnostics.push(package_release::behaviour_changed(
                        failed,
                        since,
                        version,
                        &next_major,
                    ));
                }
                let total = ran.total;
                let row = if ran.failed.is_empty() && total == 0 {
                    Item::passed("behaviour", format!("nothing from {since} to run"))
                } else if ran.failed.is_empty() && total == 1 {
                    Item::passed("behaviour", format!("the 1 from {since} holds"))
                } else if ran.failed.is_empty() {
                    Item::passed("behaviour", format!("all {total} from {since} hold"))
                } else {
                    // Short: a row's last column fits or isn't shown. The
                    // release it was is in the change record's heading.
                    let count = ran.failed.len();
                    let verb = if count == 1 { "fails" } else { "fail" };
                    let failing = format!("{count} of {total} {verb}");
                    if !refused.is_empty() {
                        Item::failed("behaviour", format!("{failing}, not marked a fix"))
                    } else if new_major {
                        Item::passed("behaviour", format!("{failing}, a new major"))
                    } else {
                        Item::passed("behaviour", format!("{failing}, marked a fix"))
                    }
                };
                items.insert(behaviour_row, row);
            } else if let (Some(since), true) = (&since, compiled_cleanly) {
                // Nothing of the last release could be read to run.
                items.insert(
                    behaviour_row,
                    Item::later(
                        "behaviour",
                        if running {
                            format!("{since} couldn't be read")
                        } else {
                            "not run".to_string()
                        },
                    ),
                );
            }
            if !running {
                // What its list holds depends on what running shows.
                items.push(Item::later("changelog", "not run"));
            } else if stale_log {
                items.push(Item::failed(
                    "changelog",
                    format!("{version}'s list is out of date"),
                ));
                diagnostics.push(package_release::stale(
                    publishing::CHANGELOG,
                    &format!("The list under `## {version}` isn't what the change record gives."),
                ));
            } else if log.why {
                items.push(Item::passed("changelog", format!("{version} says why")));
            } else {
                items.push(Item::failed(
                    "changelog",
                    format!("{version} doesn't say why"),
                ));
                diagnostics.push(changelog_missing(&log.text, log.line, version));
                sources.insert(publishing::CHANGELOG.to_string(), log.text.clone());
            }
        }
        (Some(version), None) => {
            let why = old_log
                .as_deref()
                .is_some_and(|text| publishing::says_why(text, version));
            items.push(Item::passed(
                "changelog",
                if why {
                    format!("{version} says why")
                } else {
                    format!("{version} is released")
                },
            ));
        }
        (None, _) => {
            // A breaking change usually fails the last release's examples
            // too, so what they say waits with the version.
            if behaviour.is_some() {
                items.insert(
                    behaviour_row,
                    Item::later("behaviour", "waits for an allowed version"),
                );
            }
            items.push(Item::later(
                "changelog",
                if compiled_cleanly && found.is_some() {
                    "waits for an allowed version"
                } else {
                    "the package has errors"
                },
            ));
        }
    }
    let mut written: Option<(String, bool)> = None;
    if let (Some(surface), Some(version)) = (&found, &version) {
        let text = surface.text(Some(version));
        let path = folder.join(jadpo_db::record::SURFACE_FILE);
        let committed = std::fs::read_to_string(&path).ok();
        let same = committed.as_deref().is_some_and(|old| {
            jadpo_db::record::normalise(old) == jadpo_db::record::normalise(&text)
        });
        if verifying {
            if same {
                items.push(Item::passed("surface", "matches its code"));
            } else {
                items.push(Item::failed("surface", "doesn't match its code"));
                diagnostics.push(package_release::stale(
                    jadpo_db::record::SURFACE_FILE,
                    &if committed.is_some() {
                        format!(
                            "What the commit carries isn't the surface of {version}, which its code gives."
                        )
                    } else {
                        "The commit carries none.".to_string()
                    },
                ));
            }
        } else if !same && let Err(error) = std::fs::write(&path, &text) {
            return write_failed(
                "package check",
                jadpo_db::record::SURFACE_FILE,
                &error.to_string(),
            );
        }
        written = Some((in_folder(&shown, jadpo_db::record::SURFACE_FILE), !same));
    }

    items.push(publisher_row(
        verifying,
        found.as_ref(),
        asked.as_deref(),
        &mut diagnostics,
    ));

    let licence = found.as_ref().and_then(|s| s.licence.clone());
    let jadpo = found.as_ref().and_then(|s| s.jadpo.clone());
    let declared = jadpo.clone();
    items.push(licence_row(
        verifying,
        &package,
        licence.as_deref(),
        jadpo.as_deref(),
        &mut diagnostics,
    ));

    let mut screen = Screen::new();
    for diagnostic in &diagnostics {
        screen.push(Block::diagnostic_from(
            diagnostic,
            &sources,
            shown.as_deref(),
        ));
    }
    for block in test_blocks {
        screen.push(block);
    }
    if let Some(facts) = &facts {
        screen.push(package_release::with_conformance(
            package_release::facts_block(facts),
            conformance.as_deref().unwrap_or_default(),
        ));
    }
    // Where its personal data goes (chunk V5), once it compiles: a package
    // with errors may hold calls that can't be followed.
    let sends =
        compiled_cleanly.then(|| jadpo_check::personal_data::package_sends(db, project, &mount));
    // And each field it labels `personal: none` (area 15, "What a package
    // sends"; chunk K8).
    let unmarked = jadpo_check::personal_data::package_not_personal(db, project, &mount);
    if let Some((hosts, sends)) = &sends
        && !(sends.is_empty() && unmarked.is_empty())
    {
        screen.push(personal_data_block(hosts, sends, &unmarked));
    }
    if let (Some(since), false) = (&since, record.is_empty()) {
        screen.push(package_release::changes_block(since, &record));
    }
    let rows: Vec<Row> = items
        .iter()
        .map(|item| {
            Row::new(item.name, item.word())
                .state(item.state)
                .extra([item.detail.clone()])
        })
        .collect();
    screen.push(Block::list("Publishing bar", rows));
    let mut wrote: Vec<String> = Vec::new();
    if let (Some((path, true)), false) = (&written, verifying) {
        wrote.push(path.clone());
    }
    if wrote_log {
        wrote.push(in_folder(&shown, publishing::CHANGELOG));
    }
    if !wrote.is_empty() {
        screen.push(Block::Status {
            outcome: Outcome::Success,
            text: format!("Wrote {}", and_list(&wrote)),
            rows: Vec::new(),
        });
    }
    let count = |state: RowState| items.iter().filter(|item| item.state == state).count();
    let (failed, passed, later) = (
        count(RowState::Failed),
        count(RowState::Done),
        items
            .iter()
            .filter(|item| item.state == RowState::Skipped && !item.left_out)
            .count(),
    );
    let mut counts = Vec::new();
    if failed == 0 {
        counts.push(Fact::plain(match &version {
            Some(version) => format!("{package} {version}"),
            None => package.clone(),
        }));
    } else {
        counts.push(Fact::problem(format!("{failed} failed")));
    }
    counts.push(Fact::plain(format!("{passed} passed")));
    if later > 0 {
        counts.push(Fact::plain(format!("{later} not checked yet")));
    }
    let fingerprints = if verifying && compiled_cleanly {
        release::fingerprints(db, project, &mount)
    } else {
        Vec::new()
    };
    if !fingerprints.is_empty() {
        counts.push(Fact::plain(plural(
            fingerprints.len(),
            "fingerprint",
            "fingerprints",
        )));
    }
    let (outcome, headline) = if failed == 0 {
        (Outcome::Success, format!("{command} passed"))
    } else {
        (Outcome::Failure, format!("{command} failed"))
    };
    screen.push(Block::summary(outcome, headline, counts));
    if failed == 0
        && let Some(version) = &hint
    {
        screen.push(Block::hint(
            format!("git tag v{version}"),
            format!(
                "tags the release once {} is committed",
                jadpo_db::record::SURFACE_FILE
            ),
        ));
    }
    let file_json = |path: Option<(String, bool)>| match path {
        Some((path, wrote)) => Json::object([
            ("path", Json::from(path.as_str())),
            ("written", wrote.into()),
        ]),
        None => Json::Null,
    };
    let bar_json = Json::array(items.iter().map(|item| {
        Json::object([
            ("item", Json::from(item.name)),
            (
                "state",
                Json::from(match item.state {
                    _ if item.left_out => "left_out",
                    RowState::Done => "passed",
                    RowState::Failed => "failed",
                    RowState::Skipped => "not_checked",
                }),
            ),
            (
                "detail",
                Json::from(item.whole.as_deref().unwrap_or(item.detail.as_str())),
            ),
        ])
    }));
    let facts_json = facts
        .as_ref()
        .map_or(Json::Null, package_release::facts_json);
    let record_json = package_release::record_json(&record);
    let behaviour_json = match (&behaviour, &since) {
        (Some(ran), Some(since)) => package_release::behaviour_json(since, ran),
        _ => Json::Null,
    };
    // `null` where nothing ran: `--no-run`, or a package with errors.
    let conformance_json = conformance.as_ref().map_or(Json::Null, |runs| {
        Json::array(runs.iter().map(crate::package_conform::Conformed::json))
    });
    let data = if verifying {
        Json::object([
            ("package", Json::from(package.as_str())),
            ("version", version.as_deref().map_or(Json::Null, Json::from)),
            ("passed", (failed == 0).into()),
            ("bar", bar_json),
            (
                "surface",
                match (&found, &version) {
                    (Some(surface), Some(version)) => Json::from(surface.text(Some(version))),
                    _ => Json::Null,
                },
            ),
            ("facts", facts_json),
            ("descriptions", descriptions_json(found.as_ref())),
            ("change_record", record_json),
            (
                "fingerprints",
                package_release::fingerprints_json(&fingerprints),
            ),
            ("previous", behaviour_json),
            ("conformance", conformance_json.clone()),
            ("fixes", package_release::fixes_json(&compiled)),
            ("jadpo", Json::from(crate::help::VERSION)),
            (
                "jadpo_declared",
                declared.as_deref().map_or(Json::Null, Json::from),
            ),
        ])
    } else {
        Json::object([
            ("package", Json::from(package.as_str())),
            ("version", version.as_deref().map_or(Json::Null, Json::from)),
            ("bar", bar_json),
            ("facts", facts_json),
            (
                "personal_data",
                sends.as_ref().map_or(Json::Null, |(hosts, sends)| {
                    personal_data_json(hosts, sends, &unmarked)
                }),
            ),
            ("change_record", record_json),
            ("previous", behaviour_json),
            ("conformance", conformance_json),
            ("surface", file_json(written)),
            (
                "changelog",
                file_json(
                    (version.is_some() && listed.is_some())
                        .then(|| (in_folder(&shown, publishing::CHANGELOG), wrote_log)),
                ),
            ),
        ])
    };
    Reply::Report {
        screen,
        data,
        diagnostics,
        sources,
    }
}

/// What a package's operations send, a line for each: aligned columns of
/// the operation, what it sends and its category, after the hosts, and
/// then each field labelled `personal: none`, `unmarked`.
fn personal_data_block(
    hosts: &[String],
    sends: &[PackageSend],
    unmarked: &[(String, String)],
) -> Block {
    let held = |send: &PackageSend| release::named_holder(&send.holder);
    let widest = |of: &dyn Fn(&PackageSend) -> usize| sends.iter().map(of).max().unwrap_or(0);
    let operation = widest(&|send| send.operation.len())
        .max(unmarked.iter().map(|(op, _)| op.len()).max().unwrap_or(0));
    let holder = widest(&|send| held(send).len()).max(
        unmarked
            .iter()
            .map(|(_, field)| field.len())
            .max()
            .unwrap_or(0),
    );
    // A host on a line of its own, so it copies whole.
    let mut lines: Vec<String> = hosts.iter().map(|host| format!("to {host}")).collect();
    for send in sends {
        let categories: Vec<String> = send
            .categories
            .iter()
            .map(|category| {
                if jadpo_check::ai_personal::is_sensitive(category) {
                    format!("{category}, sensitive")
                } else {
                    category.clone()
                }
            })
            .collect();
        lines.push(format!(
            "{:operation$}  {:holder$}  {}{}",
            send.operation,
            held(send),
            categories.join("; "),
            if send.decided {
                " (only decides what is sent)"
            } else {
                ""
            }
        ));
    }
    for (sent_by, field) in unmarked {
        lines.push(format!(
            "{sent_by:operation$}  {field:holder$}  personal: none"
        ));
    }
    Block::Section {
        heading: "Personal data sent".to_string(),
        lines,
    }
}

/// [`personal_data_block`]'s facts, as `--json` gives them.
fn personal_data_json(
    hosts: &[String],
    sends: &[PackageSend],
    unmarked: &[(String, String)],
) -> Json {
    Json::object([
        (
            "not_personal",
            Json::array(unmarked.iter().map(|(operation, field)| {
                Json::object([
                    ("operation", Json::from(operation.as_str())),
                    ("field", Json::from(field.as_str())),
                ])
            })),
        ),
        (
            "hosts",
            Json::array(hosts.iter().map(|host| Json::from(host.as_str()))),
        ),
        (
            "sends",
            Json::array(sends.iter().map(|send| {
                let (host, field, ty) = match &send.holder {
                    Holder::Field { host, field } => (
                        Json::from(host.as_str()),
                        Json::from(field.as_str()),
                        Json::Null,
                    ),
                    Holder::Type(ty) => (Json::Null, Json::Null, Json::from(ty.as_str())),
                };
                Json::object([
                    ("operation", Json::from(send.operation.as_str())),
                    ("host", host),
                    ("field", field),
                    ("type", ty),
                    (
                        "categories",
                        Json::array(send.categories.iter().map(|c| Json::from(c.as_str()))),
                    ),
                    ("decided_only", send.decided.into()),
                ])
            })),
        ),
    ])
}

/// `file` in the package's folder, as the reader reaches it.
fn in_folder(shown: &Option<String>, file: &str) -> String {
    match shown {
        Some(root) => format!("{root}/{file}"),
        None => file.to_string(),
    }
}

/// `publish.changelog_missing` at the new version's heading.
fn changelog_missing(text: &str, line: u32, version: &str) -> Diagnostic {
    let (start, end) = line_span(text, line, 0);
    Diagnostic::new(
        &rule::PUBLISH_CHANGELOG_MISSING,
        format!("{} doesn't say why {version} is released", publishing::CHANGELOG),
    )
    .at(
        jadpo_diag::Span::new(publishing::CHANGELOG, start, end),
        "no why beneath the list",
    )
    .reason("`jadpo package check` writes what changed from the surface; whoever releases it writes why, beneath it. A release reviewers can't tell the purpose of is one they can't judge.")
    .next(format!(
        "Write why {version} is released under `## {version}` in {}, after the list",
        publishing::CHANGELOG
    ))
}

/// The byte range of line `line` (from 1) of `text`, from `skip` bytes in
/// and without its trailing space.
fn line_span(text: &str, line: u32, skip: usize) -> (u32, u32) {
    let mut offset = 0usize;
    for (at, content) in text.split_inclusive('\n').enumerate() {
        if at + 1 == line as usize {
            let trimmed = content.trim_end();
            let start = offset + skip.min(trimmed.len());
            return (start as u32, (offset + trimmed.len()) as u32);
        }
        offset += content.len();
    }
    (offset as u32, offset as u32)
}

/// What running a package's examples and tests gave.
struct Ran {
    examples: Item,
    tests: Item,
    /// Every decoder over every recording (chunk 7.2d2); `None` when the
    /// package keeps none.
    decoders: Option<Item>,
    problems: Vec<Diagnostic>,
    blocks: Vec<Block>,
}

/// One example placed as a test in the scratch app.
struct Placed {
    example: publishing::Example,
    /// The declaration's file, in the package's folder.
    file: String,
    /// The test file it is in, in the scratch app.
    test_file: String,
    /// The `test` line and its first statement's line there.
    test_line: u32,
    first: u32,
}

/// Writes each example into the test file beside its declaration's file
/// (the package's own tests first, then the examples), leaving out those
/// in `dropped`.
fn place(
    compiled: &Compiled,
    found: &[(String, publishing::Example)],
    sources: &BTreeMap<String, String>,
    dropped: &[String],
) -> std::io::Result<Vec<Placed>> {
    // Every test file an example goes in is written again, even when all
    // of its examples are left out, so none stays from the last pass.
    let mut by_file: BTreeMap<String, Vec<&(String, publishing::Example)>> = BTreeMap::new();
    for entry in found {
        let test = format!(
            "{}.test.jadpo",
            entry.0.strip_suffix(".jadpo").unwrap_or(&entry.0)
        );
        let entries = by_file.entry(test).or_default();
        if !dropped.contains(&entry.1.name()) {
            entries.push(entry);
        }
    }
    let mut placed = Vec::new();
    for (test, entries) in by_file {
        let mut text = sources.get(&test).cloned().unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if entries.is_empty() && text.is_empty() {
            let _ = std::fs::remove_file(compiled.scratch.0.join(&compiled.mount).join(&test));
            continue;
        }
        for (file, example) in entries {
            if !text.is_empty() {
                text.push('\n');
            }
            let test_line = text.matches('\n').count() as u32 + 1;
            text.push_str(&format!("test \"{}\" {{\n", example.name()));
            for (_, statement) in &example.lines {
                text.push_str(&format!("    {statement}\n"));
            }
            text.push_str("}\n");
            placed.push(Placed {
                example: example.clone(),
                file: file.clone(),
                test_file: format!("{}/{test}", compiled.mount),
                test_line,
                first: test_line + 1,
            });
        }
        std::fs::write(compiled.scratch.0.join(&compiled.mount).join(&test), text)?;
    }
    Ok(placed)
}

/// The placed example a line of a test file in the scratch app is in.
fn placed_at<'a>(placed: &'a [Placed], file: &str, line: u32) -> Option<&'a Placed> {
    placed.iter().find(|p| {
        p.test_file == file && line >= p.test_line && line <= p.first + p.example.lines.len() as u32
    })
}

/// The span of an example's statement on line `line` of the scratch's
/// test file, in its declaration's file: past the `///` and its space.
fn statement_span(
    placed: &Placed,
    line: u32,
    sources: &BTreeMap<String, String>,
) -> jadpo_diag::Span {
    let index = line.saturating_sub(placed.first) as usize;
    let original = placed
        .example
        .lines
        .get(index)
        .or(placed.example.lines.first())
        .map_or(1, |(line, _)| *line);
    let text = sources.get(&placed.file).map_or("", String::as_str);
    let content = text.lines().nth(original as usize - 1).unwrap_or("");
    let skip = content.find("///").map_or(0, |at| {
        at + 3 + usize::from(content[at + 3..].starts_with(' '))
    });
    let (start, end) = line_span(text, original, skip);
    jadpo_diag::Span::new(&placed.file, start, end)
}

/// Runs the package's examples and its own tests in the scratch app: the
/// bar's two rows, the problems they found, and each failed test's report.
fn examples_and_tests(
    compiled: &Compiled,
    surface: &Surface,
    sources: &BTreeMap<String, String>,
) -> Ran {
    let mut problems: Vec<Diagnostic> = Vec::new();
    let mut found: Vec<(String, publishing::Example)> = Vec::new();
    for declaration in &surface.declarations {
        let (Some(line), Some(text)) = (declaration.line, sources.get(&declaration.file)) else {
            continue;
        };
        for example in publishing::examples(text, &declaration.name, line) {
            found.push((declaration.file.clone(), example));
        }
    }
    // Every function of a public library has an example, and each failure
    // it can raise is shown by an example or a test.
    let shown_in: Vec<String> = found
        .iter()
        .map(|(_, example)| {
            example
                .lines
                .iter()
                .map(|(_, line)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .chain(
            sources
                .iter()
                .filter(|(path, _)| path.ends_with(".test.jadpo"))
                .map(|(_, text)| text.clone()),
        )
        .collect();
    let texts: Vec<&str> = shown_in.iter().map(String::as_str).collect();
    let (mut without, mut unshown) = (0, 0);
    for declaration in &surface.declarations {
        let What::Function { fails, .. } = &declaration.what else {
            continue;
        };
        let span = name_span(declaration, sources);
        let has_example = found
            .iter()
            .any(|(_, example)| example.declaration == declaration.name);
        if !has_example {
            without += 1;
            problems.push(
                Diagnostic::new(
                    &rule::PUBLISH_EXAMPLE_MISSING,
                    format!("Function `{}` has no example", declaration.name),
                )
                .at(span.clone(), "no example in its description")
                .reason("Every function of a published library shows how it is called with an example in its description, a ```jadpo block run as a test, so what the registry's page and `jadpo package show` say of it always runs.")
                .next(format!(
                    "Add a ```jadpo block to `{}`'s `///` description, holding statements as a test does: `assert {}(...) == ...`",
                    declaration.name, declaration.name
                )),
            );
        }
        for failure in fails {
            if !publishing::shows_failure(&texts, &declaration.name, failure) {
                // The bar's row counts a function with no example once, so
                // its detail fits beside it; each failure is still an error.
                if has_example {
                    unshown += 1;
                }
                problems.push(
                    Diagnostic::new(
                        &rule::PUBLISH_EXAMPLE_MISSING,
                        format!(
                            "`{}` can fail with `{failure}`, which no example or test shows",
                            declaration.name
                        ),
                    )
                    .at(span.clone(), format!("fails {failure}"))
                    .reason("A published function shows each failure it can raise, so an app knows when it happens: an example or a test asserts it with `fails`.")
                    .next(format!(
                        "Add `assert {}(...) fails {failure}` to its example or to a test beside it",
                        declaration.name
                    )),
                );
            }
        }
    }

    // Place the examples as tests; one that doesn't compile is shown at
    // its place and left out, so the rest still run.
    let mut dropped: Vec<String> = Vec::new();
    let mut failed_examples = 0;
    let mut placed: Vec<Placed> = Vec::new();
    for _ in 0..2 {
        placed = match place(compiled, &found, sources, &dropped) {
            Ok(placed) => placed,
            Err(error) => {
                return Ran {
                    examples: Item::failed("examples", "couldn't be placed"),
                    tests: Item::later("tests", "the examples couldn't be placed"),
                    decoders: None,
                    problems: vec![
                        Diagnostic::new(
                            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                            "`jadpo package check` couldn't write the examples as tests",
                        )
                        .reason(format!("Writing them failed: {error}."))
                        .next("Check that the temporary folder can be written, then run `jadpo package check` again"),
                    ],
                    blocks: Vec::new(),
                };
            }
        };
        let loaded = jadpo_db::load(&compiled.scratch.0);
        let mut broken = false;
        for diagnostic in jadpo_check::check(&loaded.db, loaded.project) {
            let Some(label) = &diagnostic.primary else {
                continue;
            };
            let text = std::fs::read_to_string(compiled.scratch.0.join(&label.span.path))
                .unwrap_or_default();
            let line = text[..(label.span.start as usize).min(text.len())]
                .matches('\n')
                .count() as u32
                + 1;
            let Some(at) = placed_at(&placed, &label.span.path, line) else {
                continue;
            };
            let name = at.example.name();
            if dropped.contains(&name) {
                continue;
            }
            dropped.push(name);
            broken = true;
            failed_examples += 1;
            problems.push(
                Diagnostic::new(
                    &rule::PUBLISH_EXAMPLE_FAILED,
                    format!("Example of `{}` doesn't compile", at.example.declaration),
                )
                .at(statement_span(at, line, sources), "doesn't compile")
                .reason(format!(
                    "Run as a test of the package, it gives: {} An example runs as a test, so a description always shows what the code does.",
                    sentence(&diagnostic.message)
                ))
                .next("Correct the example, writing statements as a test's body does"),
            );
        }
        if !broken {
            break;
        }
    }

    let ran = jadpo_test::run(jadpo_test::Options {
        cwd: compiled.scratch.0.clone(),
        full: true,
        ..jadpo_test::Options::default()
    });
    let run = match ran {
        jadpo_test::Ran::Done(run) => Some(run),
        // With no database no test ran, which isn't a package with none.
        jadpo_test::Ran::Stopped(diagnostic)
            if diagnostic.rule.id == rule::TEST_DATABASE_UNAVAILABLE.id =>
        {
            let tests = Item::later("tests", "no test database");
            problems.push(*diagnostic);
            return Ran {
                examples: Item::later("examples", "no test database"),
                tests,
                decoders: None,
                problems,
                blocks: Vec::new(),
            };
        }
        jadpo_test::Ran::Refused { .. } | jadpo_test::Ran::NoProject => {
            return Ran {
                examples: if failed_examples > 0 {
                    Item::failed(
                        "examples",
                        format!(
                            "{failed_examples} of {} failed",
                            plural(found.len(), "example", "examples")
                        ),
                    )
                } else {
                    Item::later("examples", "the package has errors")
                },
                tests: Item::later("tests", "the package has errors"),
                decoders: None,
                problems,
                blocks: Vec::new(),
            };
        }
        _ => None,
    };
    let mut own_total = 0;
    let mut own_failed = 0;
    let (mut recordings, mut undecoded) = (0, 0);
    let mut blocks: Vec<Block> = Vec::new();
    if let Some(mut run) = run {
        let mut own: Vec<jadpo_test::TestResult> = Vec::new();
        for result in std::mem::take(&mut run.results) {
            match placed_at(&placed, &result.test.file, result.test.line) {
                Some(at) => {
                    if let Some(failure) = &result.failure {
                        failed_examples += 1;
                        let (label, reason) = what_failed(failure);
                        problems.push(
                            Diagnostic::new(
                                &rule::PUBLISH_EXAMPLE_FAILED,
                                format!("Example of `{}` failed", at.example.declaration),
                            )
                            .at(statement_span(at, failure.location.line, sources), label)
                            .reason(format!(
                                "{reason} An example runs as a test, so a description always shows what the code does."
                            ))
                            .next("Correct the example, or the code if the example says what it should do"),
                        );
                    }
                }
                None => own.push(result),
            }
        }
        // Every place a failure shows is the package's, not the scratch
        // app's it ran in.
        for result in &mut own {
            result.test.file = compiled.relative(&result.test.file);
            if let Some(failure) = &mut result.failure {
                failure.map_paths(&|path| compiled.relative(path));
                // `jadpo test` runs an app's tests; a package's run here.
                failure.rerun = "jadpo package check".to_string();
            }
        }
        // Every decoder over every recording, its own row (chunk 7.2d2).
        let recorded =
            |result: &jadpo_test::TestResult| result.test.kind == jadpo_test::TestKind::Recording;
        own_total = own.iter().filter(|r| !recorded(r)).count();
        own_failed = own
            .iter()
            .filter(|r| !recorded(r) && r.failure.is_some())
            .count();
        recordings = own.iter().filter(|r| recorded(r)).count();
        undecoded = own
            .iter()
            .filter(|r| recorded(r) && r.failure.is_some())
            .count();
        run.results = own;
        if own_failed + undecoded > 0 {
            blocks = jadpo_test::screen(&run).into_blocks();
            blocks.pop();
        }
        if own_failed > 0 {
            problems.push(
                Diagnostic::new(
                    &rule::TEST_FAILED,
                    format!("{own_failed} of {} failed", plural(own_total, "test", "tests")),
                )
                .reason("A package is published only when its own tests pass; each failed test's report is below.")
                .next("Fix each failure, then run `jadpo package check` again"),
            );
        }
        if undecoded > 0 {
            problems.push(
                Diagnostic::new(
                    &rule::TEST_FAILED,
                    format!(
                        "{undecoded} of {} {} decode",
                        plural(recordings, "recording", "recordings"),
                        if undecoded == 1 { "doesn't" } else { "don't" }
                    ),
                )
                .reason("A package is published only when every decoder decodes every recorded answer; each recording's report is below.")
                .next("Fix each one, then run `jadpo package check` again"),
            );
        }
    }
    let tests = if own_total == 0 {
        Item::passed("tests", "no tests")
    } else if own_failed == 0 {
        Item::passed("tests", plural(own_total, "test", "tests"))
    } else {
        Item::failed(
            "tests",
            format!("{own_failed} of {}", plural(own_total, "test", "tests")),
        )
    };
    let total = found.len();
    let mut wrong: Vec<String> = Vec::new();
    if failed_examples > 0 {
        wrong.push(format!(
            "{failed_examples} of {} failed",
            plural(total, "example", "examples")
        ));
    }
    if without > 0 {
        wrong.push(format!(
            "{} no example",
            plural(without, "function has", "functions have")
        ));
    }
    if unshown > 0 {
        wrong.push(format!(
            "{} not shown",
            plural(unshown, "failure", "failures")
        ));
    }
    let any_fails = surface
        .declarations
        .iter()
        .any(|d| matches!(&d.what, What::Function { fails, .. } if !fails.is_empty()));
    let examples = if !wrong.is_empty() {
        Item::failed("examples", wrong.join(", "))
    } else if total == 0 {
        Item::passed("examples", "no functions to show")
    } else if any_fails {
        Item::passed(
            "examples",
            format!(
                "{}, every failure shown",
                plural(total, "example", "examples")
            ),
        )
    } else {
        Item::passed("examples", plural(total, "example", "examples"))
    };
    let decoders = (recordings > 0).then(|| {
        if undecoded == 0 {
            Item::passed(
                "decoders",
                format!("{} decoded", plural(recordings, "recording", "recordings")),
            )
        } else {
            Item::failed(
                "decoders",
                format!(
                    "{undecoded} of {}",
                    plural(recordings, "recording", "recordings")
                ),
            )
        }
    });
    Ran {
        examples,
        tests,
        decoders,
        problems,
        blocks,
    }
}

/// A message as a sentence ending in a full stop.
fn sentence(message: &str) -> String {
    if message.ends_with('.') {
        message.to_string()
    } else {
        format!("{message}.")
    }
}

/// The caret's label and the reason for an example's failed test.
pub(crate) fn what_failed(failure: &jadpo_test::TestFailure) -> (String, String) {
    match &failure.detail {
        jadpo_test::Detail::Assertion(assertion) => {
            if let Some(fails) = &assertion.fails {
                let instead = match (&assertion.returned, &assertion.instead) {
                    (Some(returned), _) => format!("it returned {returned}"),
                    (_, Some(other)) => format!("it failed with `{}`", other.name),
                    _ => "it didn't".to_string(),
                };
                (
                    format!("doesn't fail with `{fails}`"),
                    format!(
                        "Run as a test of the package, the call was to fail with `{fails}`, and {instead}."
                    ),
                )
            } else {
                let reason = match (&assertion.expected, &assertion.actual) {
                    (Some(expected), Some(actual)) => format!(
                        "Run as a test of the package, it expected {expected} and got {actual}."
                    ),
                    _ => "Run as a test of the package, it doesn't hold.".to_string(),
                };
                ("this doesn't hold".to_string(), reason)
            }
        }
        jadpo_test::Detail::Failure(info) => (
            format!("fails with `{}`", info.name),
            format!(
                "Run as a test of the package, it failed with `{}`, which nothing in the example expects.",
                info.name
            ),
        ),
        jadpo_test::Detail::Fault(info) => (
            "faults".to_string(),
            format!(
                "Run as a test of the package, it faulted: {}.",
                info.subject
            ),
        ),
        jadpo_test::Detail::Fake(info) => (
            "its fakes don't match its calls".to_string(),
            format!("Run as a test of the package, {}.", info.subject()),
        ),
        jadpo_test::Detail::Recording(info) => (
            "its recording doesn't decode".to_string(),
            format!("{}.", info.subject),
        ),
        jadpo_test::Detail::Page(info) => (
            "its page's report fails".to_string(),
            format!("{}.", info.subject),
        ),
        jadpo_test::Detail::Generated(info) => (
            "its route breaks its API's document".to_string(),
            format!(
                "`{}` {}, and was answered {} where {} was expected.",
                info.request, info.does, info.got, info.expected
            ),
        ),
    }
}

/// The span of a declaration's name on its line, in the package's folder.
fn name_span(declaration: &Declaration, sources: &BTreeMap<String, String>) -> jadpo_diag::Span {
    let text = sources.get(&declaration.file).map_or("", String::as_str);
    let line = declaration.line.unwrap_or(1);
    let content = text.lines().nth(line as usize - 1).unwrap_or("");
    let name = declaration
        .name
        .rsplit('.')
        .next()
        .unwrap_or(&declaration.name);
    let skip = content
        .match_indices(name)
        .find(|(at, _)| {
            let before = content[..*at].chars().next_back();
            let after = content[at + name.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .map_or(0, |(at, _)| at);
    let (start, _) = line_span(text, line, skip);
    jadpo_diag::Span::new(&declaration.file, start, start + name.len() as u32)
}

pub(crate) fn write_failed(command: &str, what: &str, error: &str) -> Reply {
    Reply::failed(
        Diagnostic::new(
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            format!("`jadpo {command}` couldn't write {what}"),
        )
        .reason(format!("Writing it failed: {error}."))
        .next(format!(
            "Check that the folder can be written, then run `jadpo {command}` again"
        )),
    )
}

/// The version row's words for a new release.
fn bump_words(bump: &Bump) -> String {
    let since = bump.since.as_deref().unwrap_or("");
    if bump.changes.is_empty() {
        return format!("{}, a patch on {since}", bump.version);
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (word, _) in &bump.changes {
        *counts.entry(word.as_str()).or_default() += 1;
    }
    let words: Vec<String> = counts
        .iter()
        .map(|(word, count)| format!("{count} {word}"))
        .collect();
    format!("{}, {} since {since}", bump.version, words.join(", "))
}

fn breaking_change(
    package: &str,
    code: &str,
    label: &str,
    since: &str,
    breaking: &[(String, String)],
) -> Diagnostic {
    let quote = |items: Vec<&String>| -> Vec<String> {
        items.into_iter().map(|item| format!("`{item}`")).collect()
    };
    let changed = quote(
        breaking
            .iter()
            .filter(|(word, _)| word == "changed")
            .map(|(_, heading)| heading)
            .collect(),
    );
    let removed = quote(
        breaking
            .iter()
            .filter(|(word, _)| word == "removed")
            .map(|(_, heading)| heading)
            .collect(),
    );
    let mut parts = Vec::new();
    if !changed.is_empty() {
        parts.push(format!("{} changed", and_list(&changed)));
    }
    if !removed.is_empty() {
        parts.push(format!(
            "{} {} removed",
            and_list(&removed),
            if removed.len() == 1 { "was" } else { "were" }
        ));
    }
    let next_major = label
        .strip_prefix('v')
        .and_then(|digits| digits.parse::<u64>().ok())
        .map(|major| format!("`{code}.v{}`", major + 1));
    let next = match next_major {
        Some(next) => format!(
            "Put back what changed, or publish the change as {next} in a folder of its own"
        ),
        None => "Put back what changed, or publish the change as the package for the API's next version, in a folder of its own".to_string(),
    };
    Diagnostic::new(
        &rule::PUBLISH_BREAKING_CHANGE,
        format!("`{package}` changed in ways that break the apps that use it"),
    )
    .reason(format!(
        "Since {since}, {}, which an app using {since} may rely on. A breaking change is a new major version: a new package beside this one.",
        parts.join(" and ")
    ))
    .next(next)
}

/// The package's repository, when its folder is in one.
pub(crate) struct Git {
    folder: PathBuf,
    /// The folder's path in the repository: `""` at its root, or
    /// `packages/postcodes/`.
    prefix: String,
}

/// A release: a `v<version>` tag whose surface names the package.
pub(crate) struct Release {
    pub tag: String,
    pub version: String,
    pub surface: String,
}

impl Release {
    /// The package its surface names: `Postcodes.v2`.
    pub(crate) fn named(&self) -> String {
        self.surface
            .lines()
            .find_map(|line| line.strip_prefix("package "))
            .unwrap_or_default()
            .to_string()
    }
}

impl Git {
    pub(crate) fn of(folder: &Path) -> Option<Git> {
        let prefix = git(folder, &["rev-parse", "--show-prefix"])?;
        Some(Git {
            folder: folder.to_path_buf(),
            prefix: prefix.trim().to_string(),
        })
    }

    /// The package's releases, newest first.
    pub(crate) fn releases(&self, package: &str) -> Vec<Release> {
        let heading = format!("package {package}");
        self.tagged(|line| line == heading)
    }

    /// The releases of any major version of the package named `code` in
    /// code, newest first.
    pub(crate) fn releases_of_code(&self, code: &str) -> Vec<Release> {
        let heading = format!("package {code}.");
        self.tagged(|line| line.starts_with(&heading))
    }

    /// The `v<version>` tags whose surface has a line `names` accepts.
    fn tagged(&self, names: impl Fn(&str) -> bool) -> Vec<Release> {
        let Some(tags) = git(&self.folder, &["tag", "--list", "v*"]) else {
            return Vec::new();
        };
        let mut out: Vec<(Vec<u64>, Release)> = Vec::new();
        for tag in tags.lines().map(str::trim) {
            let Some(order) = semver(tag) else { continue };
            let spec = format!("{tag}:{}{}", self.prefix, jadpo_db::record::SURFACE_FILE);
            let Some(surface) = git(&self.folder, &["show", &spec]) else {
                continue;
            };
            if !surface.lines().any(&names) {
                continue;
            }
            out.push((
                order,
                Release {
                    tag: tag.to_string(),
                    version: tag[1..].to_string(),
                    surface,
                },
            ));
        }
        out.sort_by(|a, b| b.0.cmp(&a.0));
        out.into_iter().map(|(_, release)| release).collect()
    }

    /// Writes the package's folder as it was at `tag` into `to`.
    pub(crate) fn export(&self, tag: &str, to: &Path) -> bool {
        let Some(files) = git(&self.folder, &["ls-tree", "-r", "--name-only", tag, "."]) else {
            return false;
        };
        files.lines().all(|file| {
            let spec = format!("{tag}:{}{file}", self.prefix);
            let output = Command::new("git")
                .args(["show", &spec])
                .current_dir(&self.folder)
                .output();
            let path = to.join(file);
            match output {
                Ok(output) if output.status.success() => {
                    path.parent()
                        .is_none_or(|parent| std::fs::create_dir_all(parent).is_ok())
                        && std::fs::write(path, output.stdout).is_ok()
                }
                _ => false,
            }
        })
    }

    /// Whether the commit `tag` names is the checkout's or one it grew
    /// from.
    fn in_history(&self, tag: &str) -> bool {
        Command::new("git")
            .args(["merge-base", "--is-ancestor", tag, "HEAD"])
            .current_dir(&self.folder)
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Whether nothing in the package's folder changed since `tag`.
    fn unchanged_since(&self, tag: &str) -> bool {
        let same = Command::new("git")
            .args(["diff", "--quiet", tag, "--", "."])
            .current_dir(&self.folder)
            .status()
            .is_ok_and(|status| status.success());
        let untracked = git(
            &self.folder,
            &["ls-files", "--others", "--exclude-standard", "--", "."],
        );
        same && untracked.is_some_and(|files| files.trim().is_empty())
    }
}

/// `v2.1.0` as numbers to order by; a pre-release orders before its
/// release.
pub(crate) fn semver(tag: &str) -> Option<Vec<u64>> {
    let version = tag.strip_prefix('v')?;
    let (core, pre) = match version.split_once('-') {
        Some((core, _)) => (core, 0),
        None => (version, 1),
    };
    let parts: Option<Vec<u64>> = core.split('.').map(|part| part.parse().ok()).collect();
    let mut parts = parts?;
    if parts.len() != 3 {
        return None;
    }
    parts.push(pre);
    Some(parts)
}

/// What `git <args>` prints in `folder`, when it succeeds.
pub(crate) fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
