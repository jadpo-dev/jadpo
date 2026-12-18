//! Installing packages (area 11, "Where packages come from", "Installing
//! safely" and "Developing and publishing a package"; area 18, "The lock"
//! and "Package upgrades"; chunk 7.1b2): `jadpo package add`, `update`,
//! `remove`, `link` and `unlink`.
//!
//! A package is added from a folder holding `package.jadpo` (a `path`
//! source) or from a git repository at a release tag
//! (`<repository>@v<version>`, a `git` source), and verified first: it is
//! compiled as the app's own integration would be, and the surface its
//! code gives has to be its committed `surface.jadpo_record`, byte for
//! byte, at the version that file names (the tag's, for git). Only then is
//! it copied into `packages/<name>/<version>/`, without hidden files, and
//! locked with its version, digest and source.
//!
//! ```text
//! ✓ Added Postcodes.v2 2.1.0
//!   folder    packages/postcodes/v2
//!   source    git github.com/acme/postcodes tag v2.1.0
//!   surface   matches its code
//!
//! ✓ package added  Postcodes.v2 2.1.0 · 1 function · 2 types · 1 failure
//!
//! → jadpo package show postcodes  shows what it offers
//! ```
//!
//! Given another Jadpo app's folder or its API's address, `add` first makes
//! that API's package (`package_app`, chunk K9), then verifies, installs
//! and locks it as an `app` source like any other.
//!
//! `link` points the lock at a live checkout, which every check then
//! compiles in the installed folder's place (`jadpo_db::load`); the line it
//! replaces is kept in `.jadpo/links` for `unlink` to restore. CI refuses
//! a link (`install.link_refused`), so one never ships.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use jadpo_check::acceptances::upgrades;
use jadpo_check::publishing;
use jadpo_check::surface::Surface;
use jadpo_db::{Locked, Source};
use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_registry::names::ScopedName;
use jadpo_term::{Block, ChangeMark, Fact, Json, Outcome, Screen};

use crate::fmt::project_needed;
use crate::package::{
    Compiled, Git, Scratch, and_list, arguments, compile, in_package, index_name, plural, semver,
    write_failed,
};
use crate::registry;
use crate::run::{Call, Reply};

/// Where `link` keeps each lock line it replaced, for `unlink`.
const LINKS: &str = ".jadpo/links";

// --- the project and its lock ----------------------------------------------

pub(crate) fn root_of(call: &Call, command: &str) -> Result<PathBuf, Reply> {
    let cwd = cwd(call);
    jadpo_db::find_root(&cwd).ok_or_else(|| project_needed(command))
}

fn cwd(call: &Call) -> PathBuf {
    call.cwd.clone().unwrap_or_else(|| PathBuf::from("."))
}

/// The lock's lines; none when the project has no lock yet.
pub(crate) fn read_lock(root: &Path) -> Result<Vec<Locked>, Reply> {
    let Ok(text) = std::fs::read_to_string(root.join(jadpo_db::LOCK)) else {
        return Ok(Vec::new());
    };
    jadpo_db::parse_lock(&text).map_err(|(line, why)| {
        Reply::failed(
            Diagnostic::new(
                &rule::RECORD_EDITED,
                format!("`{}` can't be read", jadpo_db::LOCK),
            )
            .reason(format!("Line {}: {why}.", line + 1))
            .next("Run `jadpo records` to see what is wrong with it, then put it right"),
        )
    })
}

/// Writes the lock's `lines`, keeping the Jadpo release it pins.
pub(crate) fn write_lock(root: &Path, lines: &[Locked], command: &str) -> Result<(), Reply> {
    let path = root.join(jadpo_db::LOCK);
    let pinned = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| jadpo_db::locked_jadpo(&text))
        .map(|(version, _)| version);
    std::fs::write(&path, jadpo_db::write_pinned_lock(pinned.as_deref(), lines))
        .map_err(|error| write_failed(command, jadpo_db::LOCK, &error.to_string()))
}

/// The lock line `wanted` names: its folder's name (`postcodes`), its name
/// in code (`Postcodes`) or with its version (`Postcodes.v2`).
fn find<'a>(lines: &'a [Locked], wanted: &str, command: &str) -> Result<&'a Locked, Reply> {
    let matches = |line: &Locked| {
        let (code, _) = line.package.rsplit_once('.').unwrap_or((&line.package, ""));
        wanted == line.package
            || wanted == code
            || wanted == jadpo_db::to_snake(code)
            || registry_name_is(line, wanted)
    };
    let found: Vec<&Locked> = lines.iter().filter(|line| matches(line)).collect();
    if let [line] = found.as_slice() {
        return Ok(line);
    }
    if let [first, .., last] = found.as_slice() {
        // Two versions side by side (chunk 7.1c2): each is its own package.
        let held: Vec<String> = found.iter().map(|line| line.package.clone()).collect();
        return Err(Reply::failed(arguments(
            format!("`{wanted}` names {} packages", found.len()),
            format!(
                "`{}` holds {} side by side, so the command needs the version too.",
                jadpo_db::LOCK,
                and_list(&crate::run::quoted(&held))
            ),
            format!(
                "Use `jadpo package {command} {}` or `jadpo package {command} {}`",
                first.package, last.package
            ),
        )));
    }
    let folders: Vec<String> = lines
        .iter()
        .map(|line| {
            let (code, _) = line.package.rsplit_once('.').unwrap_or((&line.package, ""));
            jadpo_db::to_snake(code)
        })
        .collect();
    let message = format!("`{wanted}` isn't an installed package");
    Err(Reply::failed(if folders.is_empty() {
        arguments(
            message,
            format!("`{}` names no package.", jadpo_db::LOCK),
            "Install one with `jadpo package add <folder or repository@tag>`".to_string(),
        )
    } else {
        let holds = format!(
            "`{}` names {}.",
            jadpo_db::LOCK,
            and_list(&crate::run::quoted(&folders))
        );
        match nearest(wanted, folders.iter().map(String::as_str)) {
            Some(near) => arguments(
                message,
                format!("{holds} Did you mean `{near}`?"),
                format!("Use `jadpo package {command} {near}`"),
            ),
            None => arguments(
                message,
                holds,
                format!("Run `jadpo package {command} <name>`"),
            ),
        }
    }))
}

/// Whether `wanted` is the registry name `line` was installed by: its
/// scoped name, `@acme/postcodes`, or for Jadpo's own the bare one `add`
/// takes, `postcodes` for `@jadpo/postcodes` (Richard, 2026-11-07).
pub(crate) fn registry_name_is(line: &Locked, wanted: &str) -> bool {
    let Source::Registry { name, .. } = &line.source else {
        return false;
    };
    name == wanted
        || name
            .strip_prefix("@jadpo/")
            .is_some_and(|bare| bare == wanted)
}

/// The folder's name of `Name.vN`: `postcodes`.
pub(crate) fn folder_name(package: &str) -> String {
    let (code, _) = package.rsplit_once('.').unwrap_or((package, ""));
    jadpo_db::to_snake(code)
}

/// `to` as the lock writes it from `root`: relative, with `/`, or
/// absolute when nothing is shared.
fn relative(root: &Path, to: &Path) -> String {
    let (root, to) = (real(root), real(to));
    let from: Vec<_> = root.components().collect();
    let target: Vec<_> = to.components().collect();
    let shared = from.iter().zip(&target).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return to.to_string_lossy().replace('\\', "/");
    }
    let mut parts: Vec<String> = vec!["..".to_string(); from.len() - shared];
    parts.extend(
        target[shared..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// `path` with `.` and `..` worked out and its longest existing start
/// resolved as the file system does (`/var` is `/private/var` on macOS),
/// so a folder that isn't there yet is written like one that is.
fn real(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                plain.pop();
            }
            std::path::Component::CurDir => {}
            other => plain.push(other.as_os_str()),
        }
    }
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut base = plain.clone();
    loop {
        if let Ok(found) = std::fs::canonicalize(&base) {
            let mut out = found;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (
            base.file_name().map(|name| name.to_os_string()),
            base.parent(),
        ) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                base = parent.to_path_buf();
            }
            _ => return plain,
        }
    }
}

// --- verifying a package ---------------------------------------------------

/// A package verified for installing: compiled, its surface its code's.
pub(crate) struct Verified {
    pub(crate) package: String,
    pub(crate) version: String,
    /// Its files, relative to its folder, with their bytes.
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) digest: String,
    surface: Surface,
    /// Its committed `surface.jadpo_record`.
    pub(crate) surface_text: String,
    /// What a release shows of it, worked out from its code.
    pub(crate) facts: Option<jadpo_check::release::Facts>,
    /// Findings of the publishing bar in its code, which a newer Jadpo
    /// makes and its publisher answers: an alert, never a refusal (area
    /// 11, "How the package format is read").
    publishers: Vec<Diagnostic>,
}

impl Verified {
    /// The alert its publisher's findings make, before the summary.
    pub(crate) fn alert(&self, screen: &mut Screen) {
        if !self.publishers.is_empty() {
            screen.push(Block::Alerts(vec![crate::check::publisher_alert(
                &self.package,
                &self.publishers,
            )]));
        }
    }

    /// Its publisher's findings as `--json` gives them.
    fn alerts_json(&self) -> Json {
        crate::check::publishers_json(&if self.publishers.is_empty() {
            Vec::new()
        } else {
            vec![(self.package.clone(), self.publishers.clone())]
        })
    }
}

/// The version a committed surface names in its package entry.
pub(crate) fn surface_version(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("    version "))
        .map(str::to_string)
}

/// The publisher a surface's text names.
pub(crate) fn surface_publisher(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("    publisher "))
        .map(str::to_string)
}

/// Verifies the package in `folder` (area 11, "Installing safely"): it
/// compiles, and the surface its code gives at its committed surface's
/// version is that surface, byte for byte. `tag` is a git release's,
/// which the surface's version has to be. `shown` is how the reader
/// knows the folder, for its problems' paths.
fn verify(folder: &Path, tag: Option<&str>, shown: &str, command: &str) -> Result<Verified, Reply> {
    verify_with(folder, tag, shown, command, &[])
}

/// [`verify`], leaving out the findings whose rules `unasked` names.
fn verify_with(
    folder: &Path,
    tag: Option<&str>,
    shown: &str,
    command: &str,
    unasked: &[&str],
) -> Result<Verified, Reply> {
    let compiled = match compile(folder, command) {
        Ok(compiled) => compiled,
        Err(Some(reply)) => return Err(reply),
        Err(None) => {
            return Err(Reply::failed(arguments(
                format!("`{shown}` isn't a package"),
                format!(
                    "A package's folder holds `{}` at its root, naming the package and its version.",
                    jadpo_db::PACKAGE_INDEX
                ),
                "Give the folder of a package, or a git repository whose tag holds one".to_string(),
            )));
        }
    };
    // A finding a newer Jadpo makes of the publishing bar is the
    // publisher's to answer; anything else means the package doesn't
    // compile.
    let (publishers, refusing): (Vec<Diagnostic>, Vec<Diagnostic>) = compiled
        .problems
        .iter()
        .filter(|d| !unasked.contains(&d.rule.id))
        .cloned()
        .partition(|d| publishing::publishers_to_answer(d.rule));
    if !refusing.is_empty() {
        return Err(does_not_compile(&compiled, refusing, shown, command));
    }
    let publishers = in_package(&compiled, publishers);
    let package = compiled.package.clone();
    let mismatch = |reason: String| {
        Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_SURFACE_MISMATCH,
                format!(
                    "`{package}`'s {} doesn't match its code",
                    jadpo_db::record::SURFACE_FILE
                ),
            )
            .reason(format!(
                "{reason} A package is installed only when its surface, what reviewers read, is what its code offers."
            ))
            .next(format!(
                "Run `jadpo package check` in the package's repository, commit its {}, and release it again",
                jadpo_db::record::SURFACE_FILE
            )),
        )
    };
    let Ok(committed) = std::fs::read_to_string(folder.join(jadpo_db::record::SURFACE_FILE)) else {
        return Err(mismatch(format!(
            "It has no {}: a package's repository commits the surface `jadpo package check` writes.",
            jadpo_db::record::SURFACE_FILE
        )));
    };
    let committed = jadpo_db::record::normalise(&committed);
    let Some(version) = surface_version(&committed) else {
        return Err(mismatch(
            "Its committed surface names no version.".to_string(),
        ));
    };
    if let Some(tag) = tag
        && tag.strip_prefix('v') != Some(version.as_str())
    {
        return Err(mismatch(format!(
            "Its tag is `{tag}`, and its committed surface says {version}."
        )));
    }
    let Some(surface) = compiled.surface() else {
        return Err(mismatch("Its code has no package.".to_string()));
    };
    let now = surface.text(Some(&version));
    if now != committed {
        let changes = publishing::changes(&committed, &now);
        let said: Vec<String> = changes
            .iter()
            .map(|(word, heading)| match word.as_str() {
                "added" => format!("its code has `{heading}`, which its committed surface doesn't"),
                "removed" => {
                    format!("its committed surface has `{heading}`, which its code doesn't")
                }
                _ => format!("`{heading}` differs"),
            })
            .collect();
        let reason = if said.is_empty() {
            "Its code's surface differs from its committed one.".to_string()
        } else {
            let mut sentence = and_list(&said);
            sentence[..1].make_ascii_uppercase();
            format!("{sentence}.")
        };
        return Err(mismatch(reason));
    }
    let mut files = Vec::new();
    for path in jadpo_db::package_files(folder) {
        let relative = path
            .strip_prefix(folder)
            .unwrap_or(&path)
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let bytes = std::fs::read(&path)
            .map_err(|error| write_failed(command, &format!("`{relative}`"), &error.to_string()))?;
        files.push((relative, bytes));
    }
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let digest = jadpo_db::package_digest(&borrowed);
    let facts = jadpo_check::release::facts(
        &compiled.loaded.db,
        compiled.loaded.project,
        &compiled.mount,
    );
    Ok(Verified {
        facts,
        publishers,
        package,
        version,
        files,
        digest,
        surface,
        surface_text: committed.into_owned(),
    })
}

/// Verifies a package made from another app's API (chunk K9) as
/// [`verify`] does any. Its fields carry no personal-data labels, which
/// only its own publisher could give, so `package.personal_unlabelled` in
/// the scratch app doesn't refuse it: installed, its fields count as ones
/// that may hold personal data, as any installed package's unlabelled
/// fields do (area 15, "What a package sends").
pub(crate) fn verify_made(folder: &Path, shown: &str, command: &str) -> Result<Verified, Reply> {
    verify_with(
        folder,
        None,
        shown,
        command,
        &[rule::PACKAGE_PERSONAL_UNLABELLED.id],
    )
}

/// A package that doesn't compile: its problems in its folder, as the
/// reader knows it.
fn does_not_compile(
    compiled: &Compiled,
    problems: Vec<Diagnostic>,
    shown: &str,
    command: &str,
) -> Reply {
    let diagnostics: Vec<Diagnostic> = in_package(compiled, problems)
        .into_iter()
        .map(|mut d| {
            for label in d.primary.iter_mut().chain(d.secondary.iter_mut()) {
                label.span.path = format!("{shown}/{}", label.span.path);
            }
            d
        })
        .collect();
    let sources: BTreeMap<String, String> = compiled
        .sources()
        .into_iter()
        .map(|(path, text)| (format!("{shown}/{path}"), text))
        .collect();
    let mut screen = Screen::new();
    for diagnostic in &diagnostics {
        screen.push(Block::diagnostic_from(diagnostic, &sources, None));
    }
    let verb = if command == "package update" {
        "package not updated"
    } else {
        "package not added"
    };
    screen.push(Block::summary(
        Outcome::Failure,
        verb,
        [
            Fact::problem(plural(diagnostics.len(), "error", "errors")),
            Fact::plain(format!("{} doesn't compile", compiled.package)),
        ],
    ));
    Reply::Report {
        screen,
        data: Json::object([("package", Json::from(compiled.package.as_str()))]),
        diagnostics,
        sources,
    }
}

/// Writes the verified package into `packages/<name>/<version>/`,
/// replacing what is there, through a hidden folder beside it so a failed
/// write leaves the old one.
pub(crate) fn install(root: &Path, verified: &Verified, command: &str) -> Result<(), Reply> {
    let folder = root.join(jadpo_db::package_folder(&verified.package));
    let parent = folder.parent().unwrap_or(root).to_path_buf();
    let label = folder
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let staging = parent.join(format!(".{label}.installing"));
    let failed = |error: std::io::Error| {
        write_failed(
            command,
            &format!("`{}`", jadpo_db::package_folder(&verified.package)),
            &error.to_string(),
        )
    };
    let _ = std::fs::remove_dir_all(&staging);
    for (path, bytes) in &verified.files {
        let to = staging.join(path);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        std::fs::write(&to, bytes).map_err(failed)?;
    }
    if folder.exists() {
        std::fs::remove_dir_all(&folder).map_err(failed)?;
    }
    std::fs::rename(&staging, &folder).map_err(failed)?;
    Ok(())
}

/// `lines` with `line` in place of the package's own, or added.
pub(crate) fn with_line(lines: &[Locked], line: Locked) -> Vec<Locked> {
    let mut out: Vec<Locked> = lines
        .iter()
        .filter(|other| other.package != line.package)
        .cloned()
        .collect();
    out.push(line);
    out
}

/// The surface's counts for a footer: `1 function`, `2 types`.
fn counts(surface: &Surface) -> Vec<Fact> {
    let mut out = Vec::new();
    for (word, noun) in [
        ("operation", "operation"),
        ("function", "function"),
        ("type", "type"),
        ("failure", "failure"),
        ("recipe", "recipe"),
    ] {
        let n = surface
            .declarations
            .iter()
            .filter(|d| d.what.word() == word)
            .count();
        if n > 0 {
            out.push(Fact::plain(plural(n, noun, &format!("{noun}s"))));
        }
    }
    out
}

/// What a package made from another app's API holds, for a footer:
/// `2 operations`, `3 types`, `1 event`.
fn made_counts(package: &crate::package_import::model::Package) -> Vec<Fact> {
    let operations: usize = package
        .resources
        .values()
        .map(|resource| resource.operations.len())
        .sum();
    [
        (operations, "operation"),
        (package.types.len(), "type"),
        (package.failures.len(), "failure"),
        (package.events.len(), "event"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, noun)| Fact::plain(plural(n, noun, &format!("{noun}s"))))
    .collect()
}

/// A lock line's source in words: `path ../postcodes`, `git <repository>
/// tag v2.1.0`.
pub(crate) fn source_words(source: &Source) -> String {
    match source {
        Source::Path { path, .. } => format!("path {path}"),
        Source::Git {
            repository, tag, ..
        } => format!("git {repository} tag {tag}"),
        Source::Registry { name, .. } => format!("registry {name}"),
        Source::App { from, api, .. } => match api {
            Some(api) => format!("app {from}, its `{api}` API"),
            None => format!("app {from}"),
        },
        Source::Link { path } => format!("a link to {path}"),
    }
}

pub(crate) fn version_of(source: &Source) -> Option<&str> {
    match source {
        Source::Path { version, .. }
        | Source::Git { version, .. }
        | Source::Registry { version, .. }
        | Source::App { version, .. } => Some(version),
        Source::Link { .. } => None,
    }
}

// --- git -------------------------------------------------------------------

/// A git repository as `add` was given it: where to clone it from, and
/// how the lock writes it.
struct Repository {
    url: String,
    locked: String,
}

/// `github.com/acme/postcodes` is fetched over HTTPS; a URL git reads
/// (`https://`, `ssh://`, `file://`, `git@host:`) as written; a folder
/// on this machine from its path, which the lock writes from the root.
fn repository(written: &str, cwd: &Path, root: &Path) -> Repository {
    let local = cwd.join(written);
    let path_like = written.starts_with('.') || Path::new(written).is_absolute();
    if !written.contains("://") && !written.starts_with("git@") && (path_like || local.is_dir()) {
        let real = real(&local);
        return Repository {
            url: real.to_string_lossy().into_owned(),
            locked: if Path::new(written).is_absolute() {
                written.to_string()
            } else {
                relative(root, &real)
            },
        };
    }
    let url = if written.contains("://") || written.starts_with("git@") {
        written.to_string()
    } else {
        format!("https://{written}")
    };
    Repository {
        url,
        locked: written.to_string(),
    }
}

/// The lock's repository as git reads it, from the root.
pub(crate) fn repository_url(locked: &str, root: &Path) -> String {
    repository(locked, root, root).url
}

fn fetch_failed(repository: &str, reason: String) -> Reply {
    Reply::failed(
        Diagnostic::new(
            &rule::INSTALL_FETCH_FAILED,
            format!("`{repository}` couldn't be read"),
        )
        .reason(reason)
        .next(
            "Check the repository's address and your git access to it, then run the command again",
        ),
    )
}

/// A repository that was read but holds no release to install.
fn no_release(message: String, reason: String) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::INSTALL_FETCH_FAILED, message)
            .reason(reason)
            .next("Give one of its release tags, or tag the release in the package's repository after `jadpo package check` passes"),
    )
}

/// What `git <args>` prints, or what it said when it failed.
pub(crate) fn run_git(folder: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .args(["-c", "advice.detachedHead=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        Err(said
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git failed")
            .trim()
            .trim_start_matches("fatal: ")
            .to_string())
    }
}

/// A clone of the repository with nothing checked out, in a scratch
/// folder removed when dropped.
fn clone(repository: &Repository) -> Result<Scratch, Reply> {
    let scratch = Scratch::new()
        .map_err(|error| write_failed("package add", "a scratch folder", &error.to_string()))?;
    let into = scratch.0.join("repository");
    let into_text = into.to_string_lossy().into_owned();
    run_git(
        None,
        &[
            "clone",
            "--quiet",
            "--no-checkout",
            &repository.url,
            &into_text,
        ],
    )
    .map_err(|said| fetch_failed(&repository.locked, format!("Git said: {said}.")))?;
    Ok(scratch)
}

/// The commit a tag names in a clone.
pub(crate) fn tag_commit(clone: &Path, tag: &str) -> Option<String> {
    run_git(
        Some(clone),
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{tag}^{{commit}}"),
        ],
    )
    .ok()
    .map(|commit| commit.trim().to_string())
}

/// Checks out `commit` in the clone.
fn checkout(clone: &Path, commit: &str, repository: &str) -> Result<(), Reply> {
    run_git(Some(clone), &["checkout", "--quiet", commit])
        .map(|_| ())
        .map_err(|said| fetch_failed(repository, format!("Git said: {said}.")))
}

// --- add -------------------------------------------------------------------

/// Where `add` was told to install from.
enum Wanted {
    Path(PathBuf),
    Git {
        repository: String,
        tag: String,
    },
    Registry(ScopedName),
    /// Another Jadpo app's API, its package already made (chunk K9).
    App(Box<crate::package_app::Made>),
}

pub fn add(call: &Call) -> Reply {
    let root = match root_of(call, "package add") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let Some(written) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo package add` needs a package".to_string(),
            "A package is added by its registry name, from its folder, from a git repository at a release tag, or from another Jadpo app's folder or API address."
                .to_string(),
            "Run `jadpo package add @<publisher>/<name>`, `jadpo package add <folder>` or `jadpo package add <repository>@v<version>`"
                .to_string(),
        ));
    };
    if call.arguments.len() > 2 {
        return Reply::failed(arguments(
            format!(
                "`jadpo package add` takes one package, not `{}`",
                call.arguments[2]
            ),
            "It adds one package at a time.".to_string(),
            format!("Run `jadpo package add {written}`"),
        ));
    }
    let cwd = cwd(call);
    if call.value("--to").is_some() && !written.starts_with('@') {
        let folder = cwd.join(written);
        if folder.join(jadpo_db::PACKAGE_INDEX).is_file() || written.contains('/') {
            return Reply::failed(arguments(
                format!("`--to` doesn't go with `{written}`"),
                "`--to` names a release of a package in the registry; a folder holds one version, and a repository's is its tag.".to_string(),
                format!("Run `jadpo package add {written}`"),
            ));
        }
    }
    let wanted = match written.rsplit_once('@') {
        _ if crate::package_app::is_address(written) => {
            match crate::package_app::from_served(call, written) {
                Ok(made) => Wanted::App(Box::new(made)),
                Err(reply) => return reply,
            }
        }
        _ if written.starts_with('@') => match registry::name_to_add(written) {
            Some(Ok(name)) => Wanted::Registry(name),
            Some(Err(reply)) => return reply,
            None => unreachable!("a name starting `@` is the registry's"),
        },
        Some((repository, tag)) if !repository.is_empty() && semver(tag).is_some() => Wanted::Git {
            repository: repository.to_string(),
            tag: tag.to_string(),
        },
        _ => {
            let folder = cwd.join(written);
            if folder.join(jadpo_db::PACKAGE_INDEX).is_file() {
                Wanted::Path(folder)
            } else if folder.join(jadpo_db::PROJECT_FILE).is_file() {
                let locked = relative(&root, &folder);
                if locked.contains(char::is_whitespace) {
                    return Reply::failed(arguments(
                        format!("`{written}` can't be locked: its path has a space"),
                        format!("`{}` writes each source as one word.", jadpo_db::LOCK),
                        "Move the app to a folder whose path has no spaces".to_string(),
                    ));
                }
                match crate::package_app::from_folder(call, &folder, locked, written) {
                    Ok(made) => Wanted::App(Box::new(made)),
                    Err(reply) => return reply,
                }
            } else if let Some(name) = registry::name_to_add(written) {
                match name {
                    Ok(name) => Wanted::Registry(name),
                    Err(reply) => return reply,
                }
            } else {
                return Reply::failed(arguments(
                    format!("`{written}` isn't a package's folder or a git repository"),
                    format!(
                        "A package is added from a folder holding `{}`, or from a git repository at a release tag, such as `github.com/acme/holidays@v2.1.0`.",
                        jadpo_db::PACKAGE_INDEX
                    ),
                    "Give the package's folder, or its repository and tag: `<repository>@v<version>`".to_string(),
                ));
            }
        }
    };
    for flag in ["--as", "--api"] {
        if call.value(flag).is_some() && !matches!(wanted, Wanted::App(_)) {
            return Reply::failed(arguments(
                format!("`{flag}` goes with another Jadpo app's API"),
                "It names the package made from an app's folder or address, or which of the app's APIs it is made from; any other package names itself.".to_string(),
                format!("Run `jadpo package add {written}`"),
            ));
        }
    }
    let lines = match read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    // Fetch and verify.
    let mut from_registry: Option<registry::Fetched> = None;
    let (verified, source, _clone) = match &wanted {
        Wanted::Registry(name) => {
            let fetched = match registry::for_add(call, &root, name, written) {
                Ok(fetched) => fetched,
                Err(reply) => return reply,
            };
            let verified = match verify(
                &fetched.folder,
                Some(&fetched.tag()),
                written,
                "package add",
            ) {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            if let Err(reply) = fetched.holds(
                &verified.package,
                &verified.version,
                &verified.digest,
                &verified.surface_text,
            ) {
                return reply;
            }
            let source = Source::Registry {
                version: verified.version.clone(),
                name: name.to_string(),
                digest: verified.digest.clone(),
            };
            from_registry = Some(fetched);
            (verified, source, None)
        }
        Wanted::Path(folder) => {
            let locked = relative(&root, folder);
            if locked.contains(char::is_whitespace) {
                return Reply::failed(arguments(
                    format!("`{written}` can't be locked: its path has a space"),
                    format!("`{}` writes each source as one word.", jadpo_db::LOCK),
                    "Move the package to a folder whose path has no spaces".to_string(),
                ));
            }
            let verified = match verify(folder, None, written, "package add") {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            let source = Source::Path {
                version: verified.version.clone(),
                path: locked,
                digest: verified.digest.clone(),
            };
            (verified, source, None)
        }
        Wanted::Git {
            repository: given,
            tag,
        } => {
            let repo = repository(given, &cwd, &root);
            if repo.locked.contains(char::is_whitespace) {
                return Reply::failed(arguments(
                    format!("`{given}` can't be locked: it has a space"),
                    format!("`{}` writes each source as one word.", jadpo_db::LOCK),
                    "Give the repository's address without spaces".to_string(),
                ));
            }
            let scratch = match clone(&repo) {
                Ok(scratch) => scratch,
                Err(reply) => return reply,
            };
            let at = scratch.0.join("repository");
            let Some(commit) = tag_commit(&at, tag) else {
                let tags: Vec<String> = run_git(Some(&at), &["tag", "--list", "v*"])
                    .unwrap_or_default()
                    .lines()
                    .map(|tag| format!("`{}`", tag.trim()))
                    .collect();
                let has = if tags.is_empty() {
                    "It has no release tags yet.".to_string()
                } else {
                    format!("Its release tags are {}.", and_list(&tags))
                };
                return no_release(format!("`{}` has no tag `{tag}`", repo.locked), has);
            };
            if let Err(reply) = checkout(&at, &commit, &repo.locked) {
                return reply;
            }
            let verified = match verify(&at, Some(tag), given, "package add") {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            let source = Source::Git {
                version: verified.version.clone(),
                repository: repo.locked.clone(),
                tag: tag.clone(),
                commit,
                digest: verified.digest.clone(),
            };
            (verified, source, Some(scratch))
        }
        Wanted::App(made) => {
            if made.from.contains(char::is_whitespace) {
                return Reply::failed(arguments(
                    format!("`{written}` can't be locked: it has a space"),
                    format!("`{}` writes each source as one word.", jadpo_db::LOCK),
                    "Give the API's address without spaces".to_string(),
                ));
            }
            let verified = match verify_made(&made.folder, written, "package add") {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            let source = Source::App {
                version: verified.version.clone(),
                from: made.from.clone(),
                api: made.api.clone(),
                digest: verified.digest.clone(),
            };
            (verified, source, None)
        }
    };
    if lines.iter().any(|line| line.package == verified.package) {
        let name = folder_name(&verified.package);
        return Reply::failed(arguments(
            format!("`{}` is already installed", verified.package),
            format!(
                "`{}` has it, from {}; one version of a package is installed at a time.",
                jadpo_db::LOCK,
                lines
                    .iter()
                    .find(|line| line.package == verified.package)
                    .map_or_else(String::new, |line| source_words(&line.source))
            ),
            format!("Run `jadpo package update {name}` to move it to its newest release"),
        ));
    }
    let lock_before = std::fs::read_to_string(root.join(jadpo_db::LOCK)).ok();
    let folder = jadpo_db::package_folder(&verified.package);
    if let Err(reply) = install(&root, &verified, "package add") {
        return reply;
    }
    let locked = Locked {
        package: verified.package.clone(),
        source: source.clone(),
    };
    if let Err(reply) = write_lock(&root, &with_line(&lines, locked), "package add") {
        let _ = std::fs::remove_dir_all(root.join(&folder));
        return reply;
    }
    // A package's name can't be one the app already uses: undo the
    // install and say so (area 11, "Names").
    let loaded = jadpo_db::load(&root);
    let taken: Vec<Diagnostic> = jadpo_check::check(&loaded.db, loaded.project)
        .into_iter()
        .filter(|d| {
            d.rule.id == rule::PACKAGE_NAME_TAKEN.id
                && d.primary
                    .as_ref()
                    .is_some_and(|label| label.span.path.starts_with(&format!("{folder}/")))
        })
        .collect();
    if !taken.is_empty() {
        let _ = std::fs::remove_dir_all(root.join(&folder));
        let parent = root.join(&folder).parent().map(Path::to_path_buf);
        if let Some(parent) = parent {
            let _ = std::fs::remove_dir(&parent);
        }
        let _ = std::fs::remove_dir(root.join(jadpo_db::PACKAGES));
        let _ = match &lock_before {
            Some(text) => std::fs::write(root.join(jadpo_db::LOCK), text),
            None => std::fs::remove_file(root.join(jadpo_db::LOCK)),
        };
        let sources = jadpo_db::source_texts(&loaded.db, loaded.project);
        let mut screen = Screen::new();
        for d in &taken {
            screen.push(Block::diagnostic_from(d, &sources, None));
        }
        screen.push(Block::summary(
            Outcome::Failure,
            "package not added",
            [Fact::plain(format!(
                "{} takes a name the app uses",
                verified.package
            ))],
        ));
        return Reply::Report {
            screen,
            data: Json::object([("package", Json::from(verified.package.as_str()))]),
            diagnostics: taken,
            sources,
        };
    }
    let name = folder_name(&verified.package);
    let mut rows = vec![
        ("folder".to_string(), folder.clone()),
        ("source".to_string(), source_words(&source)),
    ];
    if let Some(fetched) = &from_registry {
        rows.extend(registry::origin_rows(fetched, registry::now_seconds()));
    }
    let made = match &wanted {
        Wanted::App(made) => Some(&made.package),
        _ => None,
    };
    match made {
        // Made here from the app's document, its surface with it.
        Some(package) => {
            rows.push((
                "read".to_string(),
                "exactly, from its x-jadpo fields".to_string(),
            ));
            if !package.events.is_empty() {
                rows.push((
                    "events".to_string(),
                    crate::package_import::events_row(package),
                ));
            }
        }
        None => rows.push(("surface".to_string(), "matches its code".to_string())),
    }
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: format!("Added {} {}", verified.package, verified.version),
        rows,
    });
    if from_registry.is_some()
        && let Some(facts) = &verified.facts
    {
        screen.push(crate::package_release::facts_block(facts));
    }
    let mut facts = vec![Fact::plain(format!(
        "{} {}",
        verified.package, verified.version
    ))];
    match made {
        Some(package) => facts.extend(made_counts(package)),
        None => facts.extend(counts(&verified.surface)),
    }
    verified.alert(&mut screen);
    screen.push(Block::summary(Outcome::Success, "package added", facts));
    // Named as it was added: from the registry, by its registry name,
    // which `show` takes too (Richard, 2026-11-07).
    let shown = from_registry
        .as_ref()
        .map_or(name, |fetched| fetched.name.to_string());
    screen.push(Block::hint(
        format!("jadpo package show {shown}"),
        "shows what it offers",
    ));
    let mut data = vec![
        ("package", Json::from(verified.package.as_str())),
        ("version", Json::from(verified.version.as_str())),
        ("folder", Json::from(folder.as_str())),
        ("source", Json::from(source_words(&source).as_str())),
        ("digest", Json::from(verified.digest.as_str())),
        ("package_alerts", verified.alerts_json()),
    ];
    if let Some(package) = made {
        data.push(("events", crate::package_import::events_json(package)));
    }
    if let Some(fetched) = &from_registry {
        let publisher = &fetched.package.publisher;
        data.extend([
            ("publisher", Json::from(publisher.handle.as_str())),
            ("verified", publisher.verified.into()),
            ("official", publisher.official.into()),
            (
                "first_released",
                fetched
                    .package
                    .releases
                    .first()
                    .map_or(Json::Null, |first| Json::from(first.released_at.as_str())),
            ),
            ("log_index", Json::from(fetched.logged.index as i64)),
            ("log_entries", Json::from(fetched.logged.size as i64)),
            (
                "facts",
                verified
                    .facts
                    .as_ref()
                    .map_or(Json::Null, crate::package_release::facts_json),
            ),
        ]);
    }
    Reply::screen(screen, Json::object(data))
}

// --- update ----------------------------------------------------------------

pub fn update(call: &Call) -> Reply {
    let root = match root_of(call, "package update") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let Some(wanted) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo package update` needs a package".to_string(),
            "It moves one installed package to its newest release.".to_string(),
            "Run `jadpo package update <name>`".to_string(),
        ));
    };
    let lines = match read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    let line = match find(&lines, wanted, "update") {
        Ok(line) => line.clone(),
        Err(reply) => return reply,
    };
    let name = folder_name(&line.package);
    if call.value("--to").is_some() && !matches!(line.source, Source::Registry { .. }) {
        return Reply::failed(arguments(
            format!(
                "`{}` came from a folder or git, not the registry",
                line.package
            ),
            "`--to` names a release of a package in the registry.".to_string(),
            format!("Run `jadpo package update {name}`"),
        ));
    }
    let folder = jadpo_db::package_folder(&line.package);
    let before = std::fs::read_to_string(root.join(&folder).join(jadpo_db::record::SURFACE_FILE))
        .unwrap_or_default();
    // An installed copy changed by hand (`package.digest_mismatch`) is
    // installed again from its source, even at the same release.
    let intact = digest_of_source(&line.source)
        .is_none_or(|digest| folder_digest(&root.join(&folder)).as_deref() == Some(digest));
    let mut registry_notes: Option<registry::Notes> = None;
    // A package made again from another app's API, in its scratch folder
    // until it is installed.
    let mut remade: Option<Box<crate::package_app::Made>> = None;
    let (verified, source, _clone) = match &line.source {
        Source::Link { path } => {
            return Reply::failed(arguments(
                format!("`{}` is linked to `{path}`", line.package),
                "A linked package is compiled from its checkout, so there is nothing to update."
                    .to_string(),
                format!("Run `jadpo package unlink {name}` first"),
            ));
        }
        // Area 11, "When the other app changes": made again from the same
        // API, an additive change as the next minor version and a breaking
        // one as a new major beside it.
        Source::App { from, .. } => {
            match crate::app_changes::again(call, &root, &lines, &line, intact) {
                Err(reply) => return reply,
                Ok(crate::app_changes::Again::UpToDate) => return up_to_date(&line),
                Ok(crate::app_changes::Again::Beside { made, breaks }) => {
                    return crate::app_changes::added_beside(
                        call, &root, &lines, &line, &made, &breaks,
                    );
                }
                Ok(crate::app_changes::Again::Install(made)) => {
                    let verified = match verify_made(&made.folder, from, "package update") {
                        Ok(verified) => verified,
                        Err(reply) => return reply,
                    };
                    let source = Source::App {
                        version: verified.version.clone(),
                        from: from.clone(),
                        api: made.api.clone(),
                        digest: verified.digest.clone(),
                    };
                    remade = Some(made);
                    (verified, source, None)
                }
            }
        }
        Source::Registry { name, version, .. } => {
            let update = match registry::for_update(call, &root, name, version, !intact) {
                Ok(update) => update,
                Err(reply) => return reply,
            };
            let (fetched, notes) = match update {
                registry::Update::UpToDate {
                    name,
                    waiting,
                    moved,
                } => return up_to_date_in_registry(&line, &name, &waiting, moved.as_ref()),
                registry::Update::Take(taking) => *taking,
            };
            let verified = match verify(
                &fetched.folder,
                Some(&fetched.tag()),
                name,
                "package update",
            ) {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            if let Err(reply) = fetched.holds(
                &verified.package,
                &verified.version,
                &verified.digest,
                &verified.surface_text,
            ) {
                return reply;
            }
            let source = Source::Registry {
                version: verified.version.clone(),
                name: fetched.name.to_string(),
                digest: verified.digest.clone(),
            };
            registry_notes = Some(notes);
            (verified, source, None)
        }
        Source::Path { path, digest, .. } => {
            let from = root.join(path);
            let verified = match verify(&from, None, path, "package update") {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            if &verified.digest == digest && intact {
                return up_to_date(&line);
            }
            let source = Source::Path {
                version: verified.version.clone(),
                path: path.clone(),
                digest: verified.digest.clone(),
            };
            (verified, source, None)
        }
        Source::Git {
            repository,
            tag,
            commit,
            ..
        } => {
            let repo = Repository {
                url: repository_url(repository, &root),
                locked: repository.clone(),
            };
            let scratch = match clone(&repo) {
                Ok(scratch) => scratch,
                Err(reply) => return reply,
            };
            let at = scratch.0.join("repository");
            let newest = Git::of(&at)
                .map(|git| git.releases(&line.package))
                .unwrap_or_default()
                .into_iter()
                .next();
            let Some(newest) = newest else {
                return no_release(
                    format!("`{repository}` has no release of `{}`", line.package),
                    format!(
                        "No `v<version>` tag there has a {} naming `{}`.",
                        jadpo_db::record::SURFACE_FILE,
                        line.package
                    ),
                );
            };
            let older = semver(&newest.tag) <= semver(tag);
            let Some(new_commit) = tag_commit(&at, &newest.tag) else {
                return fetch_failed(
                    repository,
                    format!("Its tag `{}` can't be read.", newest.tag),
                );
            };
            // No newer release: a changed copy is installed again at the
            // release the lock names.
            let (target_tag, target_commit) =
                if older && (&newest.tag != tag || &new_commit == commit) {
                    if intact {
                        return up_to_date(&line);
                    }
                    (tag.clone(), commit.clone())
                } else {
                    (newest.tag.clone(), new_commit)
                };
            if let Err(reply) = checkout(&at, &target_commit, repository) {
                return reply;
            }
            let verified = match verify(&at, Some(&target_tag), repository, "package update") {
                Ok(verified) => verified,
                Err(reply) => return reply,
            };
            let source = Source::Git {
                version: verified.version.clone(),
                repository: repository.clone(),
                tag: target_tag,
                commit: target_commit,
                digest: verified.digest.clone(),
            };
            (verified, source, Some(scratch))
        }
    };
    if verified.package != line.package {
        return Reply::failed(arguments(
            format!(
                "`{}` now holds `{}`",
                source_words(&source),
                verified.package
            ),
            format!(
                "A new major version is a new package beside `{}`, not an update of it.",
                line.package
            ),
            format!(
                "Add it with `jadpo package add`, and move the app's code across before removing `{name}`"
            ),
        ));
    }
    if call.flag("--plan") {
        return crate::package_plan::plan(
            &root,
            call.value("--to"),
            &lines,
            &line,
            &verified,
            &source,
            &before,
            registry_notes.as_ref(),
        );
    }
    let was = review_side(&root);
    if let Err(reply) = install(&root, &verified, "package update") {
        return reply;
    }
    let locked = Locked {
        package: line.package.clone(),
        source: source.clone(),
    };
    if let Err(reply) = write_lock(&root, &with_line(&lines, locked), "package update") {
        return reply;
    }
    // Area 18's review of the change: what the app uses and a person
    // decides, the same list `jadpo check` then asks an acceptance for.
    let used = was.used(&line.package);
    let review = upgrades::review(&was, &review_side(&root));
    let changes = publishing::changes(&before, &verified.surface_text);
    let in_use = |heading: &str| {
        heading
            .split_once(' ')
            .is_some_and(|(_, name)| used.contains(name))
    };
    let mut rows: Vec<(ChangeMark, Vec<String>)> = Vec::new();
    for (word, heading) in &changes {
        let mark = match word.as_str() {
            "added" => ChangeMark::Added,
            "removed" => ChangeMark::Removed,
            _ => ChangeMark::Changed,
        };
        let mut columns = vec![heading.clone()];
        if in_use(heading) {
            columns.push("used by the app".to_string());
        }
        rows.push((mark, columns));
    }
    let decide = review.len();
    let needs: Vec<(ChangeMark, Vec<String>)> = review
        .iter()
        .map(|finding| {
            let mark = match finding.mark() {
                '+' => ChangeMark::Added,
                '-' => ChangeMark::Removed,
                _ => ChangeMark::Changed,
            };
            let mut columns = vec![finding.through.clone(), finding.what.clone()];
            if !finding.detail.is_empty() {
                columns.push(finding.detail.clone());
            }
            (mark, columns)
        })
        .collect();
    let old_version = version_of(&line.source).unwrap_or("").to_string();
    // The release the lock already names, put back over a changed copy.
    let again = !intact && digest_of_source(&line.source) == Some(verified.digest.as_str());
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: if again {
            format!(
                "Installed {} {} again from its source",
                line.package, verified.version
            )
        } else {
            format!(
                "Updated {} from {old_version} to {}",
                line.package, verified.version
            )
        },
        rows: {
            let mut status = vec![
                ("folder".to_string(), folder.clone()),
                ("source".to_string(), source_words(&source)),
            ];
            if let Some(notes) = &registry_notes {
                if !notes.released.is_empty() {
                    status.push(("released".to_string(), notes.released.clone()));
                }
                if let Some(urgent) = &notes.urgent {
                    status.push(("urgent".to_string(), urgent.clone()));
                }
            }
            status.push(if remade.is_some() {
                (
                    "read".to_string(),
                    "exactly, from its x-jadpo fields".to_string(),
                )
            } else {
                ("surface".to_string(), "matches its code".to_string())
            });
            status
        },
    });
    if registry_notes.is_some()
        && let Some(facts) = &verified.facts
    {
        screen.push(crate::package_release::facts_block(facts));
    }
    if let Some((was, now)) = registry_notes
        .as_ref()
        .and_then(|notes| notes.moved.as_ref())
    {
        screen.push(Block::Changes {
            note: None,
            groups: vec![(
                format!("New publisher since {old_version}"),
                vec![(
                    ChangeMark::Changed,
                    vec!["publisher".to_string(), format!("{now}, was {was}")],
                )],
            )],
        });
    }
    if !rows.is_empty() {
        screen.push(Block::Changes {
            note: None,
            groups: vec![(format!("Changes since {old_version}"), rows)],
        });
    }
    if !needs.is_empty() {
        screen.push(Block::Changes {
            note: None,
            groups: vec![("Needs a person".to_string(), needs)],
        });
    }
    if let Some(notes) = &registry_notes {
        if !notes.record.is_empty() {
            screen.push(registry::record_block(
                format!("Change record, {} to {}", notes.from, notes.to),
                &notes.record,
            ));
        }
        if !notes.waiting.is_empty() {
            screen.push(registry::waiting_block(&notes.waiting));
        }
    }
    let mut facts = vec![Fact::plain(format!(
        "{} {}",
        line.package, verified.version
    ))];
    for (word, label) in [
        ("added", "added"),
        ("changed", "changed"),
        ("removed", "removed"),
    ] {
        let n = changes.iter().filter(|(w, _)| w == word).count();
        if n > 0 {
            facts.push(Fact::plain(format!("{n} {label}")));
        }
    }
    if decide > 0 {
        facts.push(Fact::problem(format!(
            "{decide} {}",
            if decide == 1 {
                "needs a person"
            } else {
                "need a person"
            }
        )));
    }
    verified.alert(&mut screen);
    screen.push(Block::summary(
        Outcome::Success,
        if again {
            "package installed again"
        } else {
            "package updated"
        },
        facts,
    ));
    screen.push(if decide > 0 {
        Block::hint(
            format!("jadpo acceptance new upgrade_{name}"),
            "writes these up for a person's reason",
        )
    } else {
        Block::hint(
            "jadpo check",
            format!("checks the app against {}", verified.version),
        )
    });
    let mut data = vec![
        ("package", Json::from(line.package.as_str())),
        ("from", Json::from(old_version.as_str())),
        ("version", Json::from(verified.version.as_str())),
        ("source", Json::from(source_words(&source).as_str())),
        (
            "changes",
            Json::array(changes.iter().map(|(word, heading)| {
                Json::object([
                    ("change", Json::from(word.as_str())),
                    ("entry", Json::from(heading.as_str())),
                    ("used", in_use(heading).into()),
                ])
            })),
        ),
        (
            "review",
            Json::array(review.iter().map(|finding| {
                Json::object([
                    ("subject", Json::from(finding.subject.as_str())),
                    ("change", Json::from(finding.change.as_str())),
                    ("through", Json::from(finding.through.as_str())),
                    ("said", Json::from(finding.said.as_str())),
                ])
            })),
        ),
    ];
    if let Some(notes) = &registry_notes {
        data.extend([
            (
                "facts",
                verified
                    .facts
                    .as_ref()
                    .map_or(Json::Null, crate::package_release::facts_json),
            ),
            (
                "urgent",
                notes.urgent.as_deref().map_or(Json::Null, Json::from),
            ),
            (
                "publisher_was",
                notes
                    .moved
                    .as_ref()
                    .map_or(Json::Null, |(was, _)| Json::from(was.as_str())),
            ),
            ("waiting", waiting_json(&notes.waiting)),
            (
                "change_record",
                Json::array(notes.record.iter().map(|entry| {
                    Json::object([
                        ("declaration", Json::from(entry.declaration.as_str())),
                        ("kind", Json::from(entry.kind.as_str())),
                        ("change", Json::from(change_name(entry.change))),
                        (
                            "detail",
                            entry.detail.as_deref().map_or(Json::Null, Json::from),
                        ),
                        ("why", entry.why.as_deref().map_or(Json::Null, Json::from)),
                    ])
                })),
            ),
        ]);
    }
    Reply::screen(screen, Json::object(data))
}

fn change_name(change: jadpo_registry::protocol::Change) -> &'static str {
    use jadpo_registry::protocol::Change;
    match change {
        Change::Added => "added",
        Change::Removed => "removed",
        Change::Retyped => "retyped",
        Change::NewFailure => "new_failure",
        Change::NewHost => "new_host",
        Change::PersonalDataSent => "personal_data_sent",
        Change::MarkedNotPersonal => "marked_not_personal",
        Change::BehaviourChanged => "behaviour_changed",
    }
}

fn waiting_json(waiting: &[registry::Waiting]) -> Json {
    Json::array(waiting.iter().map(|entry| {
        Json::object([
            ("version", Json::from(entry.version.as_str())),
            ("why", Json::from(entry.why.as_str())),
        ])
    }))
}

/// A package from the registry with nothing to take yet, and what is on its
/// way.
fn up_to_date_in_registry(
    line: &Locked,
    name: &ScopedName,
    waiting: &[registry::Waiting],
    moved: Option<&(String, String)>,
) -> Reply {
    let version = version_of(&line.source).unwrap_or("").to_string();
    let mut screen = Screen::new();
    if let Some((was, now)) = moved {
        screen.push(Block::Status {
            outcome: Outcome::Success,
            text: format!("{} moved to {name}", line.package),
            rows: vec![("publisher".to_string(), format!("{now}, was {was}"))],
        });
    }
    if !waiting.is_empty() {
        screen.push(registry::waiting_block(waiting));
    }
    let mut facts = vec![
        Fact::plain(version.clone()),
        Fact::plain(source_words(&line.source)),
    ];
    if !waiting.is_empty() {
        facts.push(Fact::plain(format!("{} newer", waiting.len())));
    }
    screen.push(Block::summary(
        Outcome::Success,
        format!("{} is up to date", line.package),
        facts,
    ));
    if let Some(next) = waiting.iter().rev().find(|entry| entry.same_major) {
        screen.push(Block::hint(
            format!(
                "jadpo package update {} --to {}",
                folder_name(&line.package),
                next.version
            ),
            "takes it now, after showing its facts",
        ));
    }
    Reply::screen(
        screen,
        Json::object([
            ("package", Json::from(line.package.as_str())),
            ("version", Json::from(version.as_str())),
            ("updated", false.into()),
            ("registry", Json::from(name.to_string().as_str())),
            ("waiting", waiting_json(waiting)),
            (
                "publisher_was",
                moved.map_or(Json::Null, |(was, _)| Json::from(was.as_str())),
            ),
        ]),
    )
}

/// What an upgrade's review reads of the project as it stands.
pub(crate) fn review_side(root: &Path) -> upgrades::Side {
    let files: Vec<(String, String)> = jadpo_db::files_under(root, true)
        .into_iter()
        .filter(|path| upgrades::read_for_a_review(path))
        .filter_map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).ok()?;
            Some((path, text))
        })
        .collect();
    upgrades::Side::read(files.iter().map(|(p, t)| (p.as_str(), t.as_str())))
}

/// The digest the lock gives a package's source.
fn digest_of_source(source: &Source) -> Option<&str> {
    match source {
        Source::Registry { digest, .. }
        | Source::Git { digest, .. }
        | Source::Path { digest, .. }
        | Source::App { digest, .. } => Some(digest),
        Source::Link { .. } => None,
    }
}

/// The digest of an installed package's folder as it is now, as
/// `jadpo check` works it out; `None` when it can't be read.
pub(crate) fn folder_digest(folder: &Path) -> Option<String> {
    let mut files = Vec::new();
    for path in jadpo_db::package_files(folder) {
        let relative = path
            .strip_prefix(folder)
            .ok()?
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        files.push((relative, std::fs::read(&path).ok()?));
    }
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    Some(jadpo_db::package_digest(&borrowed))
}

fn up_to_date(line: &Locked) -> Reply {
    let version = version_of(&line.source).unwrap_or("").to_string();
    let screen = Screen::new().with(Block::summary(
        Outcome::Success,
        format!("{} is up to date", line.package),
        [
            Fact::plain(version.clone()),
            Fact::plain(source_words(&line.source)),
        ],
    ));
    Reply::screen(
        screen,
        Json::object([
            ("package", Json::from(line.package.as_str())),
            ("version", Json::from(version.as_str())),
            ("updated", false.into()),
        ]),
    )
}

/// The app's own source texts: everything outside `packages/`.
fn app_sources(root: &Path) -> Vec<(String, String)> {
    jadpo_db::files_under(root, true)
        .into_iter()
        .filter(|path| {
            path.ends_with(".jadpo") && !path.starts_with(&format!("{}/", jadpo_db::PACKAGES))
        })
        .filter_map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).ok()?;
            Some((path, text))
        })
        .collect()
}

/// Whether the lock holds another version of `package` beside it.
fn held_beside(lines: &[Locked], package: &str) -> bool {
    let code = |package: &str| {
        package
            .rsplit_once('.')
            .map_or(package, |(code, _)| code)
            .to_string()
    };
    lines
        .iter()
        .any(|line| line.package != package && code(&line.package) == code(package))
}

/// Whether `text` writes `word` as a whole name, not part of a longer one:
/// `Postcodes.v2` in `Postcodes.v2.uk.parse(...)` or `package:
/// Postcodes.v2`, but not in `Postcodes.v20`.
fn writes_word(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(|c| part(c) || c == '.') && !after.is_some_and(part)
    })
}

// --- remove ----------------------------------------------------------------

pub fn remove(call: &Call) -> Reply {
    let root = match root_of(call, "package remove") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let Some(wanted) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo package remove` needs a package".to_string(),
            "It removes one installed package.".to_string(),
            "Run `jadpo package remove <name>`".to_string(),
        ));
    };
    let lines = match read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    let line = match find(&lines, wanted, "remove") {
        Ok(line) => line.clone(),
        Err(reply) => return reply,
    };
    let name = folder_name(&line.package);
    if let Source::Link { path } = &line.source {
        return Reply::failed(arguments(
            format!("`{}` is linked to `{path}`", line.package),
            "A linked package goes back to its installed version first.".to_string(),
            format!("Run `jadpo package unlink {name}`, then remove it"),
        ));
    }
    let use_line = format!("use {}/{name}", jadpo_db::PACKAGES);
    // Beside another version, the `use` line stays for that one, and this
    // version is in use while code writes names through it (chunk 7.1c2).
    let beside = held_beside(&lines, &line.package);
    let users: Vec<String> = app_sources(&root)
        .into_iter()
        .filter(|(_, text)| {
            if beside {
                writes_word(text, &line.package)
            } else {
                text.lines().any(|l| l.trim() == use_line)
            }
        })
        .map(|(path, _)| path)
        .collect();
    if beside && !users.is_empty() {
        let quoted: Vec<String> = users.iter().map(|path| format!("`{path}`")).collect();
        return Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_IN_USE,
                format!("The app still uses `{}`", line.package),
            )
            .reason(format!(
                "{} {} names through `{}`, so removing it would leave {} unable to compile.",
                and_list(&quoted),
                if users.len() == 1 { "writes" } else { "write" },
                line.package,
                if users.len() == 1 { "that file" } else { "them" }
            ))
            .next(format!(
                "Move what is written through `{}` to the other version, then run `jadpo package remove {}` again",
                line.package, line.package
            )),
        );
    }
    if !users.is_empty() {
        let quoted: Vec<String> = users.iter().map(|path| format!("`{path}`")).collect();
        return Reply::failed(
            Diagnostic::new(
                &rule::INSTALL_IN_USE,
                format!("The app still uses `{}`", line.package),
            )
            .reason(format!(
                "{} {} it in with `{use_line}`, so removing it would leave {} unable to compile.",
                and_list(&quoted),
                if users.len() == 1 { "brings" } else { "bring" },
                if users.len() == 1 { "that file" } else { "them" }
            ))
            .next(format!(
                "Take `{use_line}` and what it brings in out of the app's code, then run `jadpo package remove {name}` again"
            )),
        );
    }
    let folder = jadpo_db::package_folder(&line.package);
    if root.join(&folder).exists()
        && let Err(error) = std::fs::remove_dir_all(root.join(&folder))
    {
        return write_failed("package remove", &format!("`{folder}`"), &error.to_string());
    }
    if let Some(parent) = root.join(&folder).parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let _ = std::fs::remove_dir(root.join(jadpo_db::PACKAGES));
    let kept: Vec<Locked> = lines
        .iter()
        .filter(|other| other.package != line.package)
        .cloned()
        .collect();
    if let Err(reply) = write_lock(&root, &kept, "package remove") {
        return reply;
    }
    let version = version_of(&line.source).unwrap_or("").to_string();
    let screen = Screen::new()
        .with(Block::Status {
            outcome: Outcome::Success,
            text: format!("Removed {folder} and its line in {}", jadpo_db::LOCK),
            rows: Vec::new(),
        })
        .with(Block::summary(
            Outcome::Success,
            "package removed",
            [Fact::plain(format!("{} {version}", line.package))],
        ));
    Reply::screen(
        screen,
        Json::object([
            ("package", Json::from(line.package.as_str())),
            ("version", Json::from(version.as_str())),
            ("folder", Json::from(folder.as_str())),
        ]),
    )
}

// --- link and unlink -------------------------------------------------------

/// The lock lines `link` replaced, one per package, kept in the lock's
/// own format.
fn saved_links(root: &Path) -> Vec<Locked> {
    std::fs::read_to_string(root.join(LINKS))
        .ok()
        .and_then(|text| jadpo_db::parse_lock(&text).ok())
        .unwrap_or_default()
}

fn write_saved_links(root: &Path, lines: &[Locked], command: &str) -> Result<(), Reply> {
    let written = if lines.is_empty() {
        match std::fs::remove_file(root.join(LINKS)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    } else {
        crate::suggestions::local_folder(root)
            .and_then(|()| std::fs::write(root.join(LINKS), jadpo_db::write_lock(lines)))
    };
    written.map_err(|error| write_failed(command, LINKS, &error.to_string()))
}

pub fn link(call: &Call) -> Reply {
    let root = match root_of(call, "package link") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let Some(written) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo package link` needs a checkout".to_string(),
            "It compiles the app against a package's live checkout, a folder holding its `package.jadpo`.".to_string(),
            "Run `jadpo package link <folder>`".to_string(),
        ));
    };
    let checkout = cwd(call).join(written);
    let index = std::fs::read_to_string(checkout.join(jadpo_db::PACKAGE_INDEX)).ok();
    let Some(package) = index.as_deref().and_then(index_name) else {
        return Reply::failed(arguments(
            format!("`{written}` isn't a package's checkout"),
            format!(
                "A link is to a folder holding `{}`, the package's own repository.",
                jadpo_db::PACKAGE_INDEX
            ),
            "Give the folder of the package's checkout".to_string(),
        ));
    };
    let path = relative(&root, &checkout);
    if path.contains(char::is_whitespace) {
        return Reply::failed(arguments(
            format!("`{written}` can't be linked: its path has a space"),
            format!("`{}` writes each source as one word.", jadpo_db::LOCK),
            "Move the checkout to a folder whose path has no spaces".to_string(),
        ));
    }
    let lines = match read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    let mut saved = saved_links(&root);
    let replaced = lines.iter().find(|line| line.package == package).cloned();
    if let Some(line) = &replaced
        && !matches!(line.source, Source::Link { .. })
    {
        saved.retain(|other| other.package != package);
        saved.push(line.clone());
        if let Err(reply) = write_saved_links(&root, &saved, "package link") {
            return reply;
        }
    }
    let installed = saved.iter().find(|line| line.package == package).cloned();
    let locked = Locked {
        package: package.clone(),
        source: Source::Link { path: path.clone() },
    };
    if let Err(reply) = write_lock(&root, &with_line(&lines, locked), "package link") {
        return reply;
    }
    // The app compiled against the checkout, as every check now is.
    let name = folder_name(&package);
    let loaded = jadpo_db::load(&root);
    let mut diagnostics: Vec<Diagnostic> = loaded
        .unreadable
        .iter()
        .map(|file| {
            Diagnostic::new(
                &rule::TOOLCHAIN_SOURCE_READ_FAILED,
                format!("`{}` couldn't be read", file.path),
            )
            .reason(format!("Reading it failed: {}.", file.error))
            .next("Check it can be read, then run `jadpo check`")
        })
        .collect();
    diagnostics.extend(jadpo_check::check(&loaded.db, loaded.project));
    let mut sources = jadpo_db::source_texts(&loaded.db, loaded.project);
    jadpo_db::show_in_checkouts(&loaded.links, &mut diagnostics, &mut sources);
    let mut screen = Screen::new();
    for d in &diagnostics {
        screen.push(Block::diagnostic_from(d, &sources, None));
    }
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!("Linked {package} to {path}"),
        rows: vec![
            ("checkout".to_string(), path.clone()),
            (
                "installed".to_string(),
                match installed.as_ref().and_then(|line| version_of(&line.source)) {
                    Some(version) => {
                        format!("{version}, restored by jadpo package unlink {name}")
                    }
                    None => "none".to_string(),
                },
            ),
        ],
    });
    let (outcome, fact) = if diagnostics.is_empty() {
        (Outcome::Success, Fact::plain("the app checks against it"))
    } else {
        (
            Outcome::Failure,
            Fact::problem(plural(diagnostics.len(), "error", "errors")),
        )
    };
    screen.push(Block::summary(
        outcome,
        "package linked",
        [Fact::plain(package.clone()), fact],
    ));
    screen.push(Block::hint(
        format!("jadpo package unlink {name}"),
        "goes back to the installed version before you push",
    ));
    Reply::Report {
        screen,
        data: Json::object([
            ("package", Json::from(package.as_str())),
            ("checkout", Json::from(path.as_str())),
            (
                "installed",
                installed
                    .as_ref()
                    .and_then(|line| version_of(&line.source))
                    .map_or(Json::Null, Json::from),
            ),
        ]),
        diagnostics,
        sources,
    }
}

pub fn unlink(call: &Call) -> Reply {
    let root = match root_of(call, "package unlink") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let Some(wanted) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo package unlink` needs a package".to_string(),
            "It takes a linked package back to its installed version.".to_string(),
            "Run `jadpo package unlink <name>`".to_string(),
        ));
    };
    let lines = match read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    let line = match find(&lines, wanted, "unlink") {
        Ok(line) => line.clone(),
        Err(reply) => return reply,
    };
    let Source::Link { path } = &line.source else {
        return Reply::failed(arguments(
            format!("`{}` isn't linked", line.package),
            format!(
                "`{}` installs it from {}.",
                jadpo_db::LOCK,
                source_words(&line.source)
            ),
            "Run `jadpo package link <folder>` to link it to a checkout".to_string(),
        ));
    };
    let mut saved = saved_links(&root);
    let restored = saved
        .iter()
        .find(|other| other.package == line.package)
        .cloned();
    let mut kept: Vec<Locked> = lines
        .iter()
        .filter(|other| other.package != line.package)
        .cloned()
        .collect();
    if let Some(restored) = &restored {
        kept.push(restored.clone());
    }
    if let Err(reply) = write_lock(&root, &kept, "package unlink") {
        return reply;
    }
    saved.retain(|other| other.package != line.package);
    if let Err(reply) = write_saved_links(&root, &saved, "package unlink") {
        return reply;
    }
    let installed = match &restored {
        Some(restored) => format!(
            "{}, {}",
            version_of(&restored.source).unwrap_or(""),
            source_words(&restored.source)
        ),
        None => format!("none: `{}` no longer names it", jadpo_db::LOCK),
    };
    let version = restored
        .as_ref()
        .and_then(|restored| version_of(&restored.source))
        .map(str::to_string);
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: format!("Unlinked {} from {path}", line.package),
        rows: vec![("installed".to_string(), installed)],
    });
    screen.push(Block::summary(
        Outcome::Success,
        "package unlinked",
        [Fact::plain(match &version {
            Some(version) => format!("{} {version}", line.package),
            None => line.package.clone(),
        })],
    ));
    if restored.is_none() {
        screen.push(Block::hint(
            "jadpo package add <folder or repository@tag>",
            "installs it again",
        ));
    }
    Reply::screen(
        screen,
        Json::object([
            ("package", Json::from(line.package.as_str())),
            ("checkout", Json::from(path.as_str())),
            ("version", version.as_deref().map_or(Json::Null, Json::from)),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_from_the_root() {
        let base =
            std::env::temp_dir().join(format!("jadpo-install-relative-{}", std::process::id()));
        let app = base.join("shop");
        let package = base.join("postcodes");
        std::fs::create_dir_all(&app).expect("app");
        std::fs::create_dir_all(package.join("v2")).expect("package");
        assert_eq!(relative(&app, &package), "../postcodes");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_surface_names_its_version() {
        assert_eq!(
            surface_version(
                "record surface 1\n\npackage A.v2\n    kind library\n    version 2.1.0\n"
            ),
            Some("2.1.0".to_string())
        );
    }
}
