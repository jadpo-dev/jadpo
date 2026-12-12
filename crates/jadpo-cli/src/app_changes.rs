//! When the other app changes (area 11; chunk K10): a package made from
//! another Jadpo app's API made again by `jadpo package update`, an app's
//! `jadpo check` saying when such a package is out of date, and the
//! called app's `jadpo check` naming each call of another app in its
//! repository that a change to its API breaks.
//!
//! - **Made again.** `update` reads the API again from the folder or the
//!   address the lock records, the same API. A document the installed
//!   package was made from is up to date. Otherwise the package is made
//!   again and its surface compared with the installed one, as area 7
//!   judges an API's change ([`jadpo_check::app_breaks`]): nothing that
//!   breaks a caller is the next minor version, or the next patch when no
//!   surface entry changed; a break is a new major version, installed
//!   beside the old one while callers move, its lock line from the same
//!   source.
//! - **Out of date.** An app's `jadpo check` compares each package made
//!   from an app's folder with the document that app's code gives now,
//!   and says when they differ, as an alert: the app still checks, since
//!   what it installed still compiles. An address isn't read, since `jadpo
//!   check` never goes online.
//! - **Breaks across apps.** In one git repository, the called app's
//!   `jadpo check` reads every other app's `jadpo.lock` and, for each
//!   package made from its own folder that is out of date, names each call
//!   the other app makes that the change breaks (`install.call_broken`),
//!   before the change merges. An app whose package was made again from
//!   the API as it is now has nothing broken.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jadpo_check::app_breaks::{self, Break};
use jadpo_db::{Locked, Source};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_term::{Block, ChangeMark, Fact, Json, Outcome, Screen};

use crate::package_app::{self, Made};
use crate::run::{Call, Reply};

/// What `update` makes of a package made from another app's API.
pub(crate) enum Again {
    /// The API is the one the installed package was made from.
    UpToDate,
    /// The same package again, at the version it takes: the next patch or
    /// minor version, or the installed one put back over a changed copy.
    Install(Box<Made>),
    /// A new major version, for callers to move to.
    Beside { made: Box<Made>, breaks: Vec<Break> },
}

/// The digest of the document the package in `folder` was made from, as
/// its `provider.jadpo`'s `imported:` records it.
pub(crate) fn imported_digest(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(jadpo_db::PROVIDER_FILE)).ok()?;
    let (_, imported) = text.split_once("imported:")?;
    let (_, after) = imported.split_once("digest:")?;
    let quoted = after.trim_start().strip_prefix('"')?;
    Some(quoted.split('"').next()?.to_string())
}

/// `1.2.3` as numbers.
fn parts(version: &str) -> (u64, u64, u64) {
    let mut numbers = version
        .split(['-', '+'])
        .next()
        .unwrap_or(version)
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0));
    (
        numbers.next().unwrap_or(0),
        numbers.next().unwrap_or(0),
        numbers.next().unwrap_or(0),
    )
}

/// The folder or address a package made from another app's API was read
/// from.
fn app_from(line: &Locked) -> Option<&str> {
    match &line.source {
        Source::App { from, .. } => Some(from),
        _ => None,
    }
}

/// `Depot.v1` as `Depot`.
fn code_of(package: &str) -> &str {
    package.rsplit_once('.').map_or(package, |(code, _)| code)
}

/// The major version a package's label gives: `Depot.v2` is 2.
fn major_of(package: &str) -> u64 {
    package
        .rsplit_once(".v")
        .and_then(|(_, major)| major.parse().ok())
        .unwrap_or(1)
}

/// The document the lock line's API gives now: read from its folder, as
/// its `jadpo check` would write it, or fetched from its address.
fn document_now(
    call: &Call,
    root: &Path,
    line: &Locked,
) -> Result<(Vec<u8>, Option<String>), Reply> {
    let Source::App { from, api, .. } = &line.source else {
        unreachable!("only a package made from an app's API is made again");
    };
    let api = call.value("--api").map(str::to_string).or(api.clone());
    if package_app::is_address(from) {
        if call.value("--api").is_some() {
            return Err(Reply::failed(crate::package::arguments(
                "`--api` doesn't go with an address".to_string(),
                format!(
                    "`{}` was made from `{from}`, which is one API's already; `--api` names one of the APIs of an app's folder.",
                    line.package
                ),
                format!(
                    "Run `jadpo package update {}`",
                    crate::install::folder_name(&line.package)
                ),
            )));
        }
        return Ok((
            package_app::served_document(call, from, &package_app::Asked::Package(None))?,
            None,
        ));
    }
    let folder = root.join(from);
    if !folder.join(jadpo_db::PROJECT_FILE).is_file() {
        return Err(Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_FETCH_FAILED,
                format!("`{from}` isn't an app any more"),
            )
            .reason(format!(
                "`{}` was made from the API of the app in `{from}`, and that folder holds no `{}`.",
                line.package,
                jadpo_db::PROJECT_FILE
            ))
            .next_for(
                format!("Put the app back at `{from}`, or remove `{}` and add the app's package from where it is now", line.package),
                jadpo_diag::Decider::Human,
            ),
        ));
    }
    let name = crate::install::folder_name(&line.package);
    let bytes = package_app::folder_document(&folder, from, api.as_deref(), Some(&name))?;
    Ok((bytes, api))
}

/// What `update` makes of `line`, a package made from another app's API,
/// beside the lock's other `lines`; `intact` when its installed copy is
/// the one locked.
pub(crate) fn again(
    call: &Call,
    root: &Path,
    lines: &[Locked],
    line: &Locked,
    intact: bool,
) -> Result<Again, Reply> {
    let Source::App {
        from,
        version,
        api: locked_api,
        ..
    } = &line.source
    else {
        unreachable!("only a package made from an app's API is made again");
    };
    let (bytes, api) = document_now(call, root, line)?;
    let document = package_app::read_document(&bytes, from, &package_app::Asked::Package(None))?;
    let installed = root.join(jadpo_db::package_folder(&line.package));
    let digest = crate::package_import::digest(&bytes);
    let source = (from.clone(), api.clone());
    if imported_digest(&installed).as_deref() == Some(digest.as_str()) && &api == locked_api {
        if intact {
            return Ok(Again::UpToDate);
        }
        // A changed copy, put back as the lock has it.
        let made = package_app::made_as(&document, &bytes, &line.package, version, source, from)?;
        return Ok(Again::Install(Box::new(made)));
    }
    let before =
        std::fs::read_to_string(installed.join(jadpo_db::record::SURFACE_FILE)).unwrap_or_default();
    let candidate = package_app::made_as(
        &document,
        &bytes,
        &line.package,
        version,
        source.clone(),
        from,
    )?;
    let breaks = app_breaks::breaks(&before, &candidate.surface);
    let (major, minor, patch) = parts(version);
    if breaks.is_empty() {
        let next = if jadpo_check::publishing::changes(&before, &candidate.surface).is_empty() {
            format!("{major}.{minor}.{}", patch + 1)
        } else {
            format!("{major}.{}.0", minor + 1)
        };
        let made = package_app::made_as(&document, &bytes, &line.package, &next, source, from)?;
        return Ok(Again::Install(Box::new(made)));
    }
    // A new major version beside the one installed: one past the newest
    // held, so a third never takes a name the lock has.
    let code = code_of(&line.package);
    let newest = lines
        .iter()
        .filter(|held| code_of(&held.package) == code)
        .map(|held| major_of(&held.package))
        .max()
        .unwrap_or(1);
    let package = format!("{code}.v{}", newest + 1);
    let made = package_app::made_as(
        &document,
        &bytes,
        &package,
        &format!("{}.0.0", newest + 1),
        source,
        from,
    )?;
    Ok(Again::Beside {
        made: Box::new(made),
        breaks,
    })
}

/// Each break as a change list's row: its mark, what changed and how.
pub(crate) fn break_rows(breaks: &[Break]) -> Vec<(ChangeMark, Vec<String>)> {
    breaks
        .iter()
        .map(|found| {
            let mark = match found.change.as_str() {
                "ApiChange.input_field_required" => ChangeMark::Added,
                "ApiChange.route_removed" | "ApiChange.output_field_removed" => ChangeMark::Removed,
                _ => ChangeMark::Changed,
            };
            (mark, vec![found.subject.clone(), short(found).to_string()])
        })
        .collect()
}

/// What a break says beside its subject in a change list.
fn short(found: &Break) -> &'static str {
    match found.change.as_str() {
        "ApiChange.route_removed" => "route removed",
        "ApiChange.media_type_changed" => "sends another kind of body",
        "ApiChange.input_field_required" => "callers must send it",
        "ApiChange.rule_tightened" => "refuses some values callers send",
        "ApiChange.output_field_removed" => "no longer sent back",
        "ApiChange.output_field_retyped" => "can hold other values",
        "ApiChange.failure_changed" => "failure gone or its status changed",
        _ => "changed",
    }
}

/// The app's own source texts, by project-relative path.
fn app_files(root: &Path) -> Vec<(String, String)> {
    jadpo_db::files_under(root, true)
        .into_iter()
        .filter(|path| path.ends_with(".jadpo"))
        .filter_map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).ok()?;
            Some((path, text))
        })
        .collect()
}

/// Each place the app at `root` calls an operation of `package` that
/// `breaks` breaks.
fn broken_calls(
    root: &Path,
    package: &str,
    breaks: &[Break],
) -> Vec<(jadpo_check::acceptances::upgrades::Written, String)> {
    let names: BTreeSet<String> = breaks
        .iter()
        .flat_map(|found| found.operations.iter().cloned())
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let files = app_files(root);
    let found = jadpo_check::acceptances::upgrades::written_through(
        files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
        package,
        &names,
    );
    found
        .into_iter()
        .filter_map(|written| {
            let text = files
                .iter()
                .find(|(path, _)| *path == written.path)
                .map(|(_, text)| text.clone())?;
            Some((written, text))
        })
        .collect()
}

/// `text`'s line and column, from 1, at byte `at`.
fn line_column(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |line| line.chars().count())
        + 1;
    (line, column)
}

/// The update that adds a new major version of `line`'s package beside it
/// (`--plan` changes nothing and says what it would do): installed and
/// locked from the same source, then the breaks it brings and each of the
/// app's calls they break, which move to the new version.
pub(crate) fn added_beside(
    call: &Call,
    root: &Path,
    lines: &[Locked],
    line: &Locked,
    made: &Made,
    breaks: &[Break],
) -> Reply {
    let plan = call.flag("--plan");
    let verified = match crate::install::verify_made(&made.folder, &made.from, "package update") {
        Ok(verified) => verified,
        Err(reply) => return reply,
    };
    let source = Source::App {
        version: verified.version.clone(),
        from: made.from.clone(),
        api: made.api.clone(),
        digest: verified.digest.clone(),
    };
    if !plan {
        if let Err(reply) = crate::install::install(root, &verified, "package update") {
            return reply;
        }
        let locked = Locked {
            package: verified.package.clone(),
            source: source.clone(),
        };
        if let Err(reply) = crate::install::write_lock(
            root,
            &crate::install::with_line(lines, locked),
            "package update",
        ) {
            let _ = std::fs::remove_dir_all(root.join(jadpo_db::package_folder(&verified.package)));
            return reply;
        }
    }
    let old_version = crate::install::version_of(&line.source)
        .unwrap_or("")
        .to_string();
    let calls = broken_calls(root, &line.package, breaks);
    let folder = jadpo_db::package_folder(&verified.package);
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: if plan {
            format!(
                "Would add {} {} beside {}",
                verified.package, verified.version, line.package
            )
        } else {
            format!(
                "Added {} {} beside {}",
                verified.package, verified.version, line.package
            )
        },
        rows: vec![
            ("folder".to_string(), folder.clone()),
            ("source".to_string(), crate::install::source_words(&source)),
            (
                "read".to_string(),
                "exactly, from its x-jadpo fields".to_string(),
            ),
        ],
    });
    let mut groups = vec![(
        format!("Breaks since {} {old_version}", line.package),
        break_rows(breaks),
    )];
    if !calls.is_empty() {
        groups.push((
            format!("Calls to move to {}", verified.package),
            calls
                .iter()
                .map(|(written, text)| {
                    let (at, _) = line_column(text, written.start);
                    (
                        ChangeMark::Changed,
                        vec![
                            format!("{}.{}", written.connection, written.name),
                            format!("{}:{at}", written.path),
                        ],
                    )
                })
                .collect(),
        ));
    }
    screen.push(Block::Changes { note: None, groups });
    verified.alert(&mut screen);
    let mut facts = vec![Fact::plain(format!(
        "{} {}",
        verified.package, verified.version
    ))];
    facts.push(Fact::problem(crate::package::plural(
        breaks.len(),
        "break",
        "breaks",
    )));
    if !calls.is_empty() {
        facts.push(Fact::plain(crate::package::plural(
            calls.len(),
            "call to move",
            "calls to move",
        )));
    }
    screen.push(Block::summary(
        Outcome::Success,
        if plan {
            "nothing changed"
        } else {
            "package added"
        },
        facts,
    ));
    screen.push(if plan {
        Block::hint(
            format!(
                "jadpo package update {}",
                crate::install::folder_name(&line.package)
            ),
            format!("adds {} beside {}", verified.package, line.package),
        )
    } else {
        Block::hint(
            "jadpo check",
            format!("lists what to move to {}", verified.package),
        )
    });
    let data = Json::object([
        ("package", Json::from(verified.package.as_str())),
        ("beside", Json::from(line.package.as_str())),
        ("from", Json::from(old_version.as_str())),
        ("version", Json::from(verified.version.as_str())),
        (
            "source",
            Json::from(crate::install::source_words(&source).as_str()),
        ),
        ("plan", plan.into()),
        ("breaks", breaks_json(breaks)),
        (
            "calls",
            Json::array(calls.iter().map(|(written, text)| {
                let (at, column) = line_column(text, written.start);
                Json::object([
                    ("file", Json::from(written.path.as_str())),
                    ("line", Json::Int(at as i64)),
                    ("column", Json::Int(column as i64)),
                    (
                        "call",
                        Json::from(format!("{}.{}", written.connection, written.name).as_str()),
                    ),
                ])
            })),
        ),
    ]);
    Reply::screen(screen, data)
}

fn breaks_json(breaks: &[Break]) -> Json {
    Json::array(breaks.iter().map(|found| {
        Json::object([
            ("subject", Json::from(found.subject.as_str())),
            ("change", Json::from(found.change.as_str())),
            ("said", Json::from(found.said.as_str())),
            (
                "operations",
                Json::array(found.operations.iter().map(String::as_str)),
            ),
        ])
    }))
}

// --- jadpo check ----------------------------------------------------------

/// A package made from another app's folder whose document has changed
/// since: what the app's `jadpo check` says of it.
pub(crate) struct OutOfDate {
    pub(crate) package: String,
    pub(crate) version: String,
    pub(crate) from: String,
    /// A TypeScript client made from this app, rather than a package made
    /// from another (area 7, "A TypeScript client").
    pub(crate) client: Option<crate::client_ts::Stale>,
}

impl OutOfDate {
    /// Its alert, before the summary.
    pub(crate) fn alert(&self) -> String {
        if let Some(client) = &self.client {
            return format!(
                "The TypeScript client in `{}` is out of date: the API `{}` has changed since it was written, and `{}` writes it again",
                client.folder, client.api, client.command
            );
        }
        format!(
            "`{}` {} is out of date: `{}`'s API has changed since it was made, and `jadpo package update {}` makes it again",
            self.package,
            self.version,
            self.from,
            crate::install::folder_name(&self.package)
        )
    }

    pub(crate) fn json(&self) -> Json {
        if let Some(client) = &self.client {
            return Json::object([
                ("client", Json::from(client.folder.as_str())),
                ("api", Json::from(client.api.as_str())),
                ("command", Json::from(client.command.as_str())),
            ]);
        }
        Json::object([
            ("package", Json::from(self.package.as_str())),
            ("version", Json::from(self.version.as_str())),
            ("from", Json::from(self.from.as_str())),
        ])
    }

    /// The alert for a client `stale`.
    pub(crate) fn client(stale: crate::client_ts::Stale) -> OutOfDate {
        OutOfDate {
            package: String::new(),
            version: String::new(),
            from: String::new(),
            client: Some(stale),
        }
    }
}

/// Each package the app at `root` made from another app's folder whose
/// document has changed. An app that doesn't check, or no longer has the
/// API, says nothing here: its own `jadpo check` and `update` say why.
pub(crate) fn out_of_date(root: &Path) -> Vec<OutOfDate> {
    let Ok(text) = std::fs::read_to_string(root.join(jadpo_db::LOCK)) else {
        return Vec::new();
    };
    let Ok(lines) = jadpo_db::parse_lock(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // Each app is compiled once, however many of its APIs are installed.
    let mut apps: BTreeMap<PathBuf, Option<Vec<(String, String)>>> = BTreeMap::new();
    for line in &lines {
        let Source::App {
            from, api, version, ..
        } = &line.source
        else {
            continue;
        };
        if package_app::is_address(from) {
            continue;
        }
        let folder = root.join(from);
        if !folder.join(jadpo_db::PROJECT_FILE).is_file() {
            continue;
        }
        let key = std::fs::canonicalize(&folder).unwrap_or(folder.clone());
        let digests = apps.entry(key).or_insert_with(|| digests_of(&folder));
        let Some(digests) = digests else {
            continue;
        };
        let now = match api {
            Some(api) => digests.iter().find(|(name, _)| name == api),
            None if digests.len() == 1 => digests.first(),
            None => None,
        };
        // An older major version held while callers move to a newer one
        // made from the same API is meant to be behind.
        let newer = lines.iter().any(|other| {
            app_from(other) == Some(from.as_str())
                && code_of(&other.package) == code_of(&line.package)
                && major_of(&other.package) > major_of(&line.package)
        });
        if newer {
            continue;
        }
        let installed = imported_digest(&root.join(jadpo_db::package_folder(&line.package)));
        match now {
            Some((_, digest)) if installed.as_deref() == Some(digest.as_str()) => {}
            // An API gone, or one of several with none named: `update`
            // says which.
            _ => out.push(OutOfDate {
                package: line.package.clone(),
                version: version.clone(),
                from: from.clone(),
                client: None,
            }),
        }
    }
    out
}

/// Each API's document digest of the app in `folder`, when it checks.
fn digests_of(folder: &Path) -> Option<Vec<(String, String)>> {
    let loaded = jadpo_db::load(folder);
    if !loaded.unreadable.is_empty() || !jadpo_check::check(&loaded.db, loaded.project).is_empty() {
        return None;
    }
    Some(
        package_app::documents(&loaded.db, loaded.project)
            .into_iter()
            .map(|(api, document)| {
                let bytes = document.to_document().into_bytes();
                (api, crate::package_import::digest(&bytes))
            })
            .collect(),
    )
}

/// A call another app makes that this app's change breaks.
pub(crate) struct Broken {
    pub(crate) diagnostic: Diagnostic,
    /// The other app's file, as the diagnostic's path names it, and its
    /// text, for its code frame.
    pub(crate) source: (String, String),
}

/// The top folder of the git repository holding `root`, unless git
/// ignores the project there (a test's, under `target/`).
pub(crate) fn repository(root: &Path) -> Option<PathBuf> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
    };
    let top = git(&["rev-parse", "--show-toplevel"])?;
    if !top.status.success() {
        return None;
    }
    if git(&["check-ignore", "-q", "."]).is_some_and(|out| out.status.success()) {
        return None;
    }
    let top = String::from_utf8_lossy(&top.stdout).trim().to_string();
    (!top.is_empty()).then(|| PathBuf::from(top))
}

/// Every `jadpo.lock` in the repository at `top`, tracked or not, that git
/// doesn't ignore: each other app's.
fn locks_in(top: &Path) -> Vec<PathBuf> {
    files_named(top, jadpo_db::LOCK)
}

/// Every file called `name` in the repository at `top`, tracked or not,
/// that git doesn't ignore.
pub(crate) fn files_named(top: &Path, name: &str) -> Vec<PathBuf> {
    let glob = format!(":(glob)**/{name}");
    let Ok(out) = std::process::Command::new("git")
        .arg("-C")
        .arg(top)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            &glob,
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| top.join(line))
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// `to` as a path from `from`, both absolute: `../shop`.
pub(crate) fn relative_to(from: &Path, to: &Path) -> String {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".to_string(); from.len() - shared];
    parts.extend(
        to[shared..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// Each call another app in the repository makes that a change to the API
/// of the app `loaded` holds breaks: every package another app made from
/// this app's folder, out of date with the document its code gives now,
/// compared with the package that document makes.
pub(crate) fn broken_elsewhere(loaded: &jadpo_db::Loaded) -> Vec<Broken> {
    let Some(top) = repository(&loaded.root) else {
        return Vec::new();
    };
    let here = std::fs::canonicalize(&loaded.root).unwrap_or(loaded.root.clone());
    let documents = package_app::documents(&loaded.db, loaded.project);
    let mut out = Vec::new();
    for lock in locks_in(&top) {
        let Some(other) = lock.parent() else {
            continue;
        };
        let other = std::fs::canonicalize(other).unwrap_or(other.to_path_buf());
        if other == here {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&lock) else {
            continue;
        };
        let Ok(lines) = jadpo_db::parse_lock(&text) else {
            continue;
        };
        let shown = relative_to(&here, &other);
        for line in &lines {
            let Source::App { from, api, .. } = &line.source else {
                continue;
            };
            if package_app::is_address(from)
                || std::fs::canonicalize(other.join(from)).ok().as_ref() != Some(&here)
            {
                continue;
            }
            let document = match api {
                Some(api) => documents.iter().find(|(name, _)| name == api),
                None if documents.len() > 1 => continue,
                None => documents.first(),
            };
            let installed = other.join(jadpo_db::package_folder(&line.package));
            let Ok(before) =
                std::fs::read_to_string(installed.join(jadpo_db::record::SURFACE_FILE))
            else {
                continue;
            };
            // The API gone: every route it had is.
            let now = match document {
                None => String::new(),
                Some((_, document)) => {
                    let bytes = document.to_document().into_bytes();
                    if imported_digest(&installed).as_deref()
                        == Some(crate::package_import::digest(&bytes).as_str())
                    {
                        continue;
                    }
                    let version = crate::install::version_of(&line.source).unwrap_or("1.0.0");
                    let Ok(json) = package_app::read_document(
                        &bytes,
                        &shown,
                        &package_app::Asked::Package(None),
                    ) else {
                        continue;
                    };
                    let Ok(made) = package_app::made_as(
                        &json,
                        &bytes,
                        &line.package,
                        version,
                        (from.clone(), api.clone()),
                        &shown,
                    ) else {
                        continue;
                    };
                    made.surface
                }
            };
            let breaks = app_breaks::breaks(&before, &now);
            for (written, text) in broken_calls(&other, &line.package, &breaks) {
                out.push(broken(&shown, line, &breaks, written, text));
            }
        }
    }
    out
}

/// The error for one call `written` of the app at `shown` that `breaks`
/// break, through its package `line`.
fn broken(
    shown: &str,
    line: &Locked,
    breaks: &[Break],
    written: jadpo_check::acceptances::upgrades::Written,
    text: String,
) -> Broken {
    let path = format!("{shown}/{}", written.path);
    let why: Vec<&Break> = breaks
        .iter()
        .filter(|found| found.operations.contains(&written.name))
        .collect();
    let said: Vec<String> = why.iter().map(|found| found.said.clone()).collect();
    let version = crate::install::version_of(&line.source).unwrap_or("");
    let name = crate::install::folder_name(&line.package);
    let diagnostic = Diagnostic::new(
        &rule::INSTALL_CALL_BROKEN,
        format!(
            "This change breaks `{shown}`'s call to `{}`",
            written.name
        ),
    )
    .at(
        Span::new(&path, written.start as u32, written.end as u32),
        format!("through {} {version}", line.package),
    )
    .reason(format!(
        "`{shown}` calls it through the package it made from this app's API, and {}.",
        crate::package::and_list(&said)
    ))
    .next(format!(
        "Keep the API as it was, or run `jadpo package update {name}` in `{shown}` and move this call to the new major version it adds, in this change"
    ));
    Broken {
        diagnostic,
        source: (path, text),
    }
}
