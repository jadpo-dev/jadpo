//! `jadpo review <pr>` (area 17, "Reviewing a pull request"; chunk U2):
//! fetches a pull request into a worktree of its own, has the release its
//! base runs with write the approval report there, and opens the page
//! ([`crate::review_page`]).
//!
//! The pull request is somebody else's work, perhaps a stranger's, so what
//! it holds is only ever read:
//!
//! - **Nothing of it runs.** Every git command here, and those the report
//!   runs, have hooks, filters and the file-system monitor turned off
//!   ([`Git`]): a hook folder set by a relative path, as `core.hooksPath =
//!   .husky` is, would otherwise be the pull request's own.
//! - **Nothing outside the worktree is read.** Its symbolic links are
//!   written as plain files, so none leads anywhere, and a `jadpo.lock`
//!   that links a package to a folder outside the worktree is refused
//!   before any release reads it ([`links_outside`]), since a link's files
//!   are read into the report.
//! - **It can't write its own report.** A `build/` it commits is removed
//!   first: a kept before side there (`build/before/<commit>/`) would be
//!   believed.
//! - **It doesn't choose its reviewer.** The release is the one the
//!   project at the merge base asks for ([`launcher::reporting`]). That
//!   release refuses a project naming another line, so where the pull
//!   request names one the release reads its own instead ([`Moved`]), and
//!   the page and the terminal say so. The files are put back after.
//!
//! The developer's checkout is only read: the worktree is in the cache
//! folder, `jadpo/reviews/<repository>/<number>/`, and the repository gains
//! that worktree and the refs `refs/jadpo/review/<number>/`. A worktree
//! holding edits or commits of the developer's is left, and said.

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use jadpo_check::jadpo_version;
use jadpo_diag::{Diagnostic, rule};
use jadpo_graph::json::{self, Value};
use jadpo_term::{Block, DecisionRow, Outcome, Screen};
use sha2::{Digest, Sha256};

use crate::fmt::project_needed;
use crate::launcher;
use crate::releases::Release;
use crate::run::{Call, Reply, in_ci, say};

/// A step that stops the command with what went wrong.
type Step<T> = Result<T, Box<Diagnostic>>;

pub fn review(call: &Call) -> Reply {
    match reviewed(call) {
        Ok(reply) => reply,
        Err(problem) => Reply::Failed(problem),
    }
}

fn reviewed(call: &Call) -> Step<Reply> {
    let asked = Asked::read(call.arguments.first().map_or("", String::as_str))?;
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return Ok(project_needed("review"));
    };
    let git = Git::new(&root);
    let Some(top) = git.line(&root, &["rev-parse", "--show-toplevel"]) else {
        return Err(arguments(
            "This project isn't in a git repository".to_string(),
            "`jadpo review` fetches the pull request from the repository's remote.",
            "Run it in a clone of the repository the pull request is on",
        ));
    };
    let prefix = git
        .line(&root, &["rev-parse", "--show-prefix"])
        .unwrap_or_default();
    let remote = remote(&git, &root, &asked)?;
    let number = asked.number;
    let pull = fetch(&git, &root, &remote, number, call.value("--base"))?;

    let place = Place::of(&git, &root, Path::new(&top), number, call)?;
    say("Making its worktree");
    place.make(&git, &root, &pull.head)?;
    let project = place.worktree.join(&prefix);
    if !project.join(jadpo_db::PROJECT_FILE).is_file() {
        return Err(not_written(
            number,
            format!(
                "It holds no `{prefix}{}`, so it removes this project.",
                jadpo_db::PROJECT_FILE
            ),
            "Read the change on the git host, which shows the files it removes",
        ));
    }
    clear_build(&project)?;
    let lock = std::fs::read(project.join(jadpo_db::LOCK))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    if let Some(outside) = links_outside(&lock, &prefix).first() {
        return Err(Box::new(
            Diagnostic::new(
                &rule::REVIEW_LINK_OUTSIDE,
                format!("Pull request {number} links a package to a folder outside it"),
            )
            .reason(format!(
                "Its `{}` has `{outside}`. The report would read that folder on this machine, which is no part of the pull request, so nothing was read.",
                jadpo_db::LOCK
            ))
            .next("Ask whoever opened it to run `jadpo package unlink` and push the lock; CI refuses a link too"),
        ));
    }

    // The release the base runs with, and what the pull request changes of
    // that.
    let base_app = crate::before::file_at(&root, &pull.base, jadpo_db::PROJECT_FILE);
    let base_lock = crate::before::file_at(&root, &pull.base, jadpo_db::LOCK);
    let kept = launcher::reporting(
        base_app.as_deref().unwrap_or_default(),
        base_lock.as_deref(),
        &call.environment,
    )?;
    let (release, binary) = match kept {
        Some((release, binary)) => (release, binary),
        None => (
            Release::running(),
            std::env::current_exe().map_err(|error| {
                not_written(
                    number,
                    format!("This `jadpo` couldn't find its own program: {error}."),
                    "Run the command again",
                )
            })?,
        ),
    };
    let moved = base_app
        .as_deref()
        .map(|app| Moved::between(app, base_lock.as_deref(), &project, &lock))
        .unwrap_or_default();

    say(&format!("Writing the report with Jadpo {release}"));
    let read_as = ReadAs::line_of(release, &project, &lock)?;
    let ran = git
        .settle(&mut Command::new(&binary))
        .args(["approval", "--json", "--before", &pull.base_ref])
        .current_dir(&project)
        .env(launcher::LAUNCHED, release.to_string())
        .stdin(Stdio::null())
        .output();
    read_as.put_back()?;
    let ran = ran.map_err(|error| {
        not_written(
            number,
            format!("Jadpo {release} couldn't start: {error}."),
            "Run the command again",
        )
    })?;

    let page = project.join(crate::review_page::PAGE);
    let about = about(&pull, number, release, &moved);
    let drawn = std::fs::read_to_string(&page)
        .ok()
        .and_then(|text| crate::review_page::reviewing(&text, &about));
    let Some((html, data)) = drawn else {
        return Err(no_page(number, release, &ran.stdout));
    };
    std::fs::write(&page, html).map_err(|error| unwritable(&page, &error))?;

    let opens = !call.flag("--no-open")
        && !call.json
        && call.environment.stdout_terminal
        && !in_ci(&call.environment);
    let opened =
        opens && crate::email::start_browser(&page.to_string_lossy(), &call.environment).is_ok();
    if let Some(blocked) = data.get("blocked") {
        return Err(source_errors(number, blocked, &page, &moved, release));
    }
    Ok(shown(&about, &data, &page, &place.worktree, opened))
}

// --- what was asked for ---------------------------------------------------------

fn arguments(message: String, reason: &str, next: &str) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(&rule::CLI_REVIEW_ARGUMENTS, message)
            .reason(reason)
            .next(next),
    )
}

/// The pull request asked for.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    number: u64,
    /// The repository its address names, `github.com/acme/library`.
    repository: Option<String>,
}

impl Asked {
    /// `41`, `#41`, or `https://<host>/<owner>/<repository>/pull/41` with
    /// anything after it, as a browser's address bar has it.
    fn read(text: &str) -> Step<Asked> {
        let number = |digits: &str| {
            (!digits.is_empty()
                && digits.len() <= 12
                && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| digits.parse::<u64>().ok())
            .flatten()
            .filter(|number| *number > 0)
        };
        let found = match text.split_once("://") {
            None => number(text.strip_prefix('#').unwrap_or(text)).map(|number| Asked {
                number,
                repository: None,
            }),
            Some(("https" | "http", rest)) => {
                let path = rest.split(['?', '#']).next().unwrap_or_default();
                match path.split('/').collect::<Vec<_>>().as_slice() {
                    [host, owner, name, "pull", digits, ..]
                        if ![host, owner, name].iter().any(|part| part.is_empty()) =>
                    {
                        number(digits).map(|number| Asked {
                            number,
                            repository: Some(format!("{host}/{owner}/{name}").to_lowercase()),
                        })
                    }
                    _ => None,
                }
            }
            Some(_) => None,
        };
        found.ok_or_else(|| {
            arguments(
                if text.is_empty() {
                    "`jadpo review` needs a pull request".to_string()
                } else {
                    format!("`{text}` isn't a pull request")
                },
                "`jadpo review` takes a pull request's number, or its address on the git host.",
                "Give its number, such as `jadpo review 41`",
            )
        })
    }
}

/// A remote's address as `<host>/<owner>/<repository>`, from any form git
/// takes: `https://`, `ssh://` or `git@host:`.
fn repository_of(address: &str) -> Option<String> {
    let rest = match address.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            let host = host.rsplit('@').next()?;
            format!("{}/{path}", host.split(':').next()?)
        }
        None => {
            let (host, path) = address.split_once(':')?;
            format!(
                "{}/{}",
                host.rsplit('@').next()?,
                path.trim_start_matches('/')
            )
        }
    };
    let rest = rest.trim_end_matches('/');
    Some(rest.strip_suffix(".git").unwrap_or(rest).to_lowercase())
}

/// The remote the pull request is fetched from: the one its address
/// names, else `origin`, else the only one.
fn remote(git: &Git, root: &Path, asked: &Asked) -> Step<String> {
    let listed = git.text(root, &["remote"]).unwrap_or_default();
    let remotes: Vec<&str> = listed
        .lines()
        // One git would read as an option is no remote of ours.
        .filter(|name| !name.is_empty() && !name.starts_with('-'))
        .collect();
    let found = match &asked.repository {
        Some(wanted) => remotes.iter().find(|name| {
            git.line(root, &["remote", "get-url", name])
                .and_then(|address| repository_of(&address))
                .as_ref()
                == Some(wanted)
        }),
        None => remotes
            .iter()
            .find(|name| **name == "origin")
            .or_else(|| remotes.first().filter(|_| remotes.len() == 1)),
    };
    found.map(|name| (*name).to_string()).ok_or_else(|| {
        match &asked.repository {
            Some(wanted) => arguments(
                format!("No remote of this repository is `{wanted}`"),
                "A pull request is fetched from a remote you have added, never from an address alone.",
                "Run it in a clone of that repository, or add it with `git remote add`",
            ),
            None => arguments(
                "This repository has no remote named `origin`".to_string(),
                "A pull request's number is looked for on `origin`, or on the only remote there is.",
                "Give the pull request's address instead of its number",
            ),
        }
    })
}

// --- git --------------------------------------------------------------------------

/// git as every command here runs it, whatever the developer's own
/// settings are: no hook, filter or file-system monitor runs, and a
/// symbolic link is written as a plain file holding its target.
struct Git {
    settings: Vec<(String, String)>,
}

impl Git {
    fn new(root: &Path) -> Git {
        let mut settings: Vec<(String, String)> = [
            ("core.hooksPath", "/dev/null"),
            ("core.symlinks", "false"),
            ("core.fsmonitor", "false"),
            ("core.sparseCheckout", "false"),
            ("submodule.recurse", "false"),
        ]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into();
        // A filter is the developer's own program, which the pull request's
        // `.gitattributes` would choose the files of.
        let filters = Git {
            settings: Vec::new(),
        }
        .text(
            root,
            &["config", "--name-only", "--get-regexp", r"^filter\."],
        )
        .unwrap_or_default();
        for key in filters.lines() {
            match key.rsplit('.').next() {
                Some("smudge" | "clean" | "process") => {
                    settings.push((key.to_string(), String::new()));
                }
                Some("required") => settings.push((key.to_string(), "false".to_string())),
                _ => {}
            }
        }
        Git { settings }
    }

    /// Gives `command`, and every git it starts, these settings, and none
    /// of a git that started this `jadpo` (a hook's or an alias's), which
    /// would name another repository or index.
    fn settle<'c>(&self, command: &'c mut Command) -> &'c mut Command {
        let given: usize = std::env::var("GIT_CONFIG_COUNT")
            .ok()
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        for (at, (key, value)) in self.settings.iter().enumerate() {
            command
                .env(format!("GIT_CONFIG_KEY_{}", given + at), key)
                .env(format!("GIT_CONFIG_VALUE_{}", given + at), value);
        }
        command
            .env(
                "GIT_CONFIG_COUNT",
                (given + self.settings.len()).to_string(),
            )
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_PREFIX",
            "GIT_COMMON_DIR",
            "GIT_NAMESPACE",
        ] {
            command.env_remove(name);
        }
        command
    }

    /// Runs git in `dir`: what it printed, or why it failed.
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new("git");
        self.settle(&mut command).arg("-C").arg(dir);
        // Said again on the command line, for a git from before 2.31,
        // which doesn't read them from the environment.
        for (key, value) in &self.settings {
            command.arg("-c").arg(format!("{key}={value}"));
        }
        let output = command
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("`git` couldn't start: {error}"))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        // Its own reason, without what the server says around it.
        let line = said
            .lines()
            .find(|line| line.starts_with("fatal: ") || line.starts_with("error: "))
            .or_else(|| said.lines().next_back())
            .unwrap_or("it gave no reason");
        let line = line
            .trim_start_matches("fatal: ")
            .trim_start_matches("error: ")
            .trim_end_matches('.');
        Err(line.chars().take(300).collect())
    }

    fn text(&self, dir: &Path, args: &[&str]) -> Option<String> {
        self.run(dir, args).ok()
    }

    fn line(&self, dir: &Path, args: &[&str]) -> Option<String> {
        self.text(dir, args)
            .map(|out| out.trim().to_string())
            .filter(|out| !out.is_empty())
    }
}

// --- fetching ---------------------------------------------------------------------

/// A pull request fetched.
struct Pull {
    /// Its last commit, whole.
    head: String,
    /// The commit it left its base branch at, whole.
    base: String,
    /// The ref naming that commit, as `--before` takes it.
    base_ref: String,
    /// The base branch, as it is said: `main`.
    onto: String,
    /// Why the base is a guess, when it is.
    guessed: bool,
}

fn fetch_failed(number: u64, reason: String, next: &str) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(
            &rule::REVIEW_FETCH_FAILED,
            format!("Pull request {number} couldn't be fetched"),
        )
        .reason(reason)
        .next(next),
    )
}

/// Fetches pull request `number` from `remote`, and its base: the branch
/// `named`, else the one the git host merges it into, which the host's
/// trial merge (`pull/<number>/merge`) has as its first parent, else the
/// default branch, as when the two conflict and there is no trial merge.
fn fetch(git: &Git, root: &Path, remote: &str, number: u64, named: Option<&str>) -> Step<Pull> {
    let theirs = format!("refs/pull/{number}");
    let (their_head, their_merge) = (format!("{theirs}/head"), format!("{theirs}/merge"));
    let their_base = named.map(|branch| format!("refs/heads/{branch}"));
    let mut ask = vec![
        "ls-remote",
        "--symref",
        remote,
        "HEAD",
        &their_head,
        &their_merge,
    ];
    ask.extend(their_base.as_deref());
    let listed = git.run(root, &ask).map_err(|why| {
        fetch_failed(
            number,
            format!("git couldn't read `{remote}`: {why}."),
            "Check that `git fetch` works here, then run the command again",
        )
    })?;
    let holds = |name: &str| {
        listed.lines().any(|line| {
            line.split_once('\t')
                .is_some_and(|(_, found)| found == name)
        })
    };
    if !holds(&their_head) {
        return Err(fetch_failed(
            number,
            format!("`{remote}` has no pull request {number}."),
            "Check the number, or give the pull request's address if it is on another remote",
        ));
    }
    if let (Some(branch), Some(name)) = (named, &their_base)
        && !holds(name)
    {
        return Err(arguments(
            format!("`{remote}` has no branch `{branch}`"),
            "`--base` names the branch the pull request merges into.",
            "Name a branch of that remote, or leave `--base` out",
        ));
    }
    let default = listed
        .lines()
        .find_map(|line| {
            line.strip_prefix("ref: refs/heads/")?
                .strip_suffix("\tHEAD")
        })
        .unwrap_or("the default branch")
        .to_string();

    let ours = format!("refs/jadpo/review/{number}");
    let has_merge = named.is_none() && holds(&their_merge);
    let mut specs = vec![
        format!("+{their_head}:{ours}/head"),
        format!("+{}:{ours}/onto", their_base.as_deref().unwrap_or("HEAD")),
    ];
    if has_merge {
        specs.push(format!("+{their_merge}:{ours}/merge"));
    }
    let mut args = vec![
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        remote,
    ];
    args.extend(specs.iter().map(String::as_str));
    git.run(root, &args).map_err(|why| {
        fetch_failed(
            number,
            format!("`git fetch` from `{remote}` failed: {why}."),
            "Check that `git fetch` works here, then run the command again",
        )
    })?;
    let commit = |name: &str| {
        git.line(
            root,
            &["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")],
        )
    };
    let unread = || {
        fetch_failed(
            number,
            "What git fetched isn't a commit.".to_string(),
            "Run the command again",
        )
    };
    let head = commit(&format!("{ours}/head")).ok_or_else(unread)?;
    let tip = commit(&format!("{ours}/onto")).ok_or_else(unread)?;
    // The trial merge says which branch it merges into, while it is of this
    // head.
    let merged_onto = has_merge
        .then(|| {
            let merge = format!("{ours}/merge");
            (commit(&format!("{merge}^2")).as_ref() == Some(&head))
                .then(|| commit(&format!("{merge}^1")))
                .flatten()
        })
        .flatten();
    let guessed = named.is_none() && merged_onto.is_none();
    let on_default = |at: &str| {
        git.run(root, &["merge-base", "--is-ancestor", at, &tip])
            .is_ok()
    };
    let (tip, onto) = match (named, merged_onto) {
        (Some(branch), _) => (tip, branch.to_string()),
        (None, Some(at)) if !on_default(&at) => (at, "its base branch".to_string()),
        (None, Some(at)) => (at, default),
        (None, None) => (tip, default),
    };
    let Some(base) = git.line(root, &["merge-base", &head, &tip]) else {
        return Err(Box::new(
            Diagnostic::new(
                &rule::ACCEPTANCE_BASE_MISSING,
                format!(
                    "The commit pull request {number} left {onto} at isn't in this clone"
                ),
            )
            .reason("The report compares the pull request with the commit it left its base branch at, and this clone was made without that commit.")
            .next("Fetch the history with `git fetch --unshallow`, then run the command again"),
        ));
    };
    if base == head {
        return Err(arguments(
            format!("Pull request {number} changes nothing on {onto}"),
            "Its last commit is already part of that branch, as when it was merged with a merge commit.",
            "Name the branch it merges into with `--base <branch>` if that isn't the one",
        ));
    }
    let kept = git.run(root, &["update-ref", &format!("{ours}/base"), &base]);
    kept.map_err(|why| {
        fetch_failed(
            number,
            format!("git couldn't keep its base: {why}."),
            "Check that the repository's `.git` can be written, then run the command again",
        )
    })?;
    for spare in ["onto", "merge"] {
        let _ = git.run(root, &["update-ref", "-d", &format!("{ours}/{spare}")]);
    }
    Ok(Pull {
        head,
        base,
        base_ref: format!("jadpo/review/{number}/base"),
        onto,
        guessed,
    })
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

// --- the worktree -----------------------------------------------------------------

/// Where a pull request's worktree is.
struct Place {
    /// `<cache>/jadpo/reviews/<repository>/<number>/`.
    folder: PathBuf,
    /// The worktree in it, named as the developer's checkout is, which an
    /// editor shows.
    worktree: PathBuf,
}

fn unwritable(path: &Path, error: &std::io::Error) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            format!("`{}` couldn't be written", path.display()),
        )
        .reason(format!("Writing it failed: {error}."))
        .next("Check that the folder can be written, then run the command again"),
    )
}

impl Place {
    fn of(git: &Git, root: &Path, top: &Path, number: u64, call: &Call) -> Step<Place> {
        let Some(home) = crate::package_cache::home(&call.environment) else {
            return Err(Box::new(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    "There is no cache folder to keep the worktree in",
                )
                .reason("None of `XDG_CACHE_HOME`, `HOME` and `LOCALAPPDATA` is set.")
                .next("Set `XDG_CACHE_HOME` to a folder, then run the command again"),
            ));
        };
        let home = std::path::absolute(&home).unwrap_or(home);
        // One folder for a repository, whichever of its worktrees this is.
        let shared = git
            .line(root, &["rev-parse", "--git-common-dir"])
            .map_or_else(|| top.to_path_buf(), |dir| root.join(dir));
        let shared = std::fs::canonicalize(&shared).unwrap_or(shared);
        let digest = Sha256::digest(shared.to_string_lossy().as_bytes());
        let key: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
        let name = top
            .file_name()
            .map_or_else(|| "project".into(), |name| name.to_os_string());
        let folder = home
            .join("jadpo/reviews")
            .join(key)
            .join(number.to_string());
        Ok(Place {
            worktree: folder.join(name),
            folder,
        })
    }

    /// The commit the worktree was made at.
    fn made_at(&self) -> PathBuf {
        self.folder.join("head")
    }

    /// Makes the worktree at `head`, in place of an earlier review's. One
    /// holding edits or commits since is the developer's work, and stays.
    fn make(&self, git: &Git, root: &Path, head: &str) -> Step<()> {
        let shown = self.worktree.to_string_lossy().into_owned();
        if self.worktree.exists() {
            let was = std::fs::read_to_string(self.made_at()).unwrap_or_default();
            let at = git.line(&self.worktree, &["rev-parse", "HEAD"]);
            let changed = git.text(
                &self.worktree,
                &[
                    "status",
                    "--porcelain",
                    "--untracked-files=all",
                    "--",
                    ".",
                    ":(exclude,glob)**/build/**",
                ],
            );
            if at.as_deref() != Some(was.trim()) || changed.is_none_or(|text| !text.is_empty()) {
                return Err(Box::new(
                    Diagnostic::new(
                        &rule::REVIEW_WORKTREE_CHANGED,
                        "The worktree of an earlier review has changes in it",
                    )
                    .reason(format!(
                        "`{shown}` holds edits or commits made since, which a new review would remove."
                    ))
                    .next(format!(
                        "Keep what you want of them, run `git worktree remove --force '{shown}'`, then run the command again"
                    )),
                ));
            }
            let _ = git.run(root, &["worktree", "remove", "--force", &shown]);
            if self.worktree.exists() {
                std::fs::remove_dir_all(&self.worktree)
                    .map_err(|error| unwritable(&self.worktree, &error))?;
            }
        }
        std::fs::create_dir_all(&self.folder).map_err(|error| unwritable(&self.folder, &error))?;
        // `--force` takes the place of one whose folder somebody deleted,
        // which git still lists.
        git.run(
            root,
            &[
                "worktree", "add", "--quiet", "--force", "--detach", &shown, head,
            ],
        )
        .map_err(|why| {
            Box::new(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    "The pull request's worktree couldn't be made",
                )
                .reason(format!("`git worktree add` failed for `{shown}`: {why}."))
                .next("Check that the folder can be written, then run the command again"),
            )
        })?;
        std::fs::write(self.made_at(), head).map_err(|error| unwritable(&self.made_at(), &error))
    }
}

/// Removes the `build/` a pull request commits: the report believes the
/// before side kept there, and its page would be taken for this one's.
fn clear_build(project: &Path) -> Step<()> {
    let build = project.join("build");
    let removed = match std::fs::symlink_metadata(&build) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&build),
        Ok(_) => std::fs::remove_file(&build),
        Err(_) => Ok(()),
    };
    removed.map_err(|error| unwritable(&build, &error))
}

/// The lines of a `jadpo.lock` that link a package to a folder outside the
/// repository, whose folder `prefix` holds the project. Read line by line
/// as well as by the lock's own reader: the release that will read it may
/// be another, and one line it takes that this doesn't would be enough.
fn links_outside(lock: &str, prefix: &str) -> Vec<String> {
    let outside = |link: &str| {
        let mut depth = 0i64;
        for part in Path::new(prefix).join(link).components() {
            match part {
                Component::Normal(_) => depth += 1,
                Component::CurDir => {}
                Component::ParentDir => depth -= 1,
                Component::RootDir | Component::Prefix(_) => return true,
            }
            if depth < 0 {
                return true;
            }
        }
        false
    };
    let mut found: Vec<String> = lock
        .lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let at = words.iter().position(|word| *word == "link")?;
            // `package <Name>.v<major> link <path>`, the path the rest.
            (at == 2 && outside(&words[3..].join(" "))).then(|| line.trim().to_string())
        })
        .collect();
    for (folder, link) in jadpo_db::links_in(lock) {
        if outside(&link) && !found.iter().any(|line| line.ends_with(&link)) {
            found.push(format!("{folder} link {link}"));
        }
    }
    found
}

// --- which release ----------------------------------------------------------------

/// What the pull request changes of the release its project runs with:
/// the line `jadpo:` names and the lock's pin, each before and after.
#[derive(Debug, Default, PartialEq, Eq)]
struct Moved {
    line: Option<(Option<String>, Option<String>)>,
    pin: Option<(Option<String>, Option<String>)>,
}

impl Moved {
    fn between(app: &str, lock: Option<&str>, project: &Path, lock_now: &str) -> Moved {
        let line = |app: &str| {
            jadpo_version::declared(app).map(|found| found.written.trim_matches('"').to_string())
        };
        let pin = |lock: &str| jadpo_db::locked_jadpo(lock).map(|(version, _)| version);
        let app_now =
            std::fs::read_to_string(project.join(jadpo_db::PROJECT_FILE)).unwrap_or_default();
        let changed = |was: Option<String>, now: Option<String>| (was != now).then_some((was, now));
        Moved {
            line: changed(line(app), line(&app_now)),
            pin: changed(lock.and_then(pin), pin(lock_now)),
        }
    }

    /// Each change in words: "`jadpo:` from 0.11 to 0.12".
    fn said(&self) -> Vec<String> {
        let words = |what: &str, change: &Option<(Option<String>, Option<String>)>| {
            change.as_ref().map(|change| match change {
                (Some(was), Some(now)) => format!("{what} from {was} to {now}"),
                (None, Some(now)) => format!("{what} to {now}, where there was none"),
                (Some(was), None) => format!("{what} from {was} to none"),
                (None, None) => what.to_string(),
            })
        };
        words("`jadpo:`", &self.line)
            .into_iter()
            .chain(words("the pin in `jadpo.lock`", &self.pin))
            .collect()
    }
}

/// The worktree's `app.jadpo` and `jadpo.lock` while the report is
/// written, naming the release that writes it: another line is refused
/// before anything is read.
struct ReadAs {
    /// Each file changed, and what it held.
    held: Vec<(PathBuf, Vec<u8>)>,
}

impl ReadAs {
    fn line_of(release: Release, project: &Path, lock: &str) -> Step<ReadAs> {
        let mut read_as = ReadAs { held: Vec::new() };
        let line = release.line();
        let app_path = project.join(jadpo_db::PROJECT_FILE);
        if let Ok(app) = std::fs::read_to_string(&app_path)
            && let Some(declared) = jadpo_version::declared(&app)
            && declared.line().is_some_and(|named| named != line)
        {
            let text = format!(
                "{}\"{}.{}\"{}",
                &app[..declared.start as usize],
                line.0,
                line.1,
                &app[declared.end as usize..]
            );
            read_as.write(app_path, app.into_bytes(), &text)?;
        }
        if let Some((pinned, at)) = jadpo_db::locked_jadpo(lock)
            && Release::parse(&pinned).is_some_and(|pinned| pinned.line() != line)
        {
            let text: String = lock
                .split_inclusive('\n')
                .enumerate()
                .map(|(n, text)| match n == at {
                    true => text.replace(&pinned, &release.to_string()),
                    false => text.to_string(),
                })
                .collect();
            let path = project.join(jadpo_db::LOCK);
            let held = std::fs::read(&path).map_err(|error| unwritable(&path, &error))?;
            read_as.write(path, held, &text)?;
        }
        Ok(read_as)
    }

    fn write(&mut self, path: PathBuf, held: Vec<u8>, text: &str) -> Step<()> {
        std::fs::write(&path, text).map_err(|error| unwritable(&path, &error))?;
        self.held.push((path, held));
        Ok(())
    }

    /// Puts the pull request's own files back, for the reviewer to read.
    fn put_back(self) -> Step<()> {
        for (path, held) in self.held {
            std::fs::write(&path, held).map_err(|error| unwritable(&path, &error))?;
        }
        Ok(())
    }
}

// --- what is said -----------------------------------------------------------------

/// What the page and `--json` say of the pull request beside its report.
fn about(pull: &Pull, number: u64, release: Release, moved: &Moved) -> Value {
    let mut about = Value::object();
    about.set("number", i64::try_from(number).unwrap_or(i64::MAX));
    about.set("head", pull.head.as_str());
    about.set("base", pull.base.as_str());
    about.set("onto", pull.onto.as_str());
    if pull.guessed {
        about.set("base_guessed", true);
    }
    about.set("release", release.to_string().as_str());
    let said: Vec<Value> = moved
        .said()
        .iter()
        .map(|change| Value::from(change.as_str()))
        .collect();
    about.set_some("release_changes", said);
    about
}

fn not_written(number: u64, reason: String, next: &str) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(
            &rule::REVIEW_NOT_WRITTEN,
            format!("No report could be written for pull request {number}"),
        )
        .reason(reason)
        .next(next),
    )
}

/// Why the release wrote no page this `jadpo` can draw, in its own words
/// when it gave some.
fn no_page(number: u64, release: Release, stdout: &[u8]) -> Box<Diagnostic> {
    let document = json::parse(&String::from_utf8_lossy(stdout)).ok();
    let first = document
        .as_ref()
        .and_then(|document| document.get("diagnostics")?.as_array()?.first());
    match first.and_then(|first| first.get("message")?.as_str()) {
        Some(message) => not_written(
            number,
            format!("Jadpo {release}, the release its base runs with, said: {message}."),
            "Put that right in the pull request, then run the command again",
        ),
        None => not_written(
            number,
            format!(
                "Jadpo {release}, the release its base runs with, wrote no review page. Releases from 0.10.0 write one."
            ),
            "Move the base branch to a later Jadpo line in a change of its own, or read the change on the git host",
        ),
    }
}

/// A pull request whose source has errors, whose page lists them.
fn source_errors(
    number: u64,
    blocked: &Value,
    page: &Path,
    moved: &Moved,
    release: Release,
) -> Box<Diagnostic> {
    let errors = blocked
        .get("errors")
        .and_then(Value::as_array)
        .unwrap_or_default();
    let count = match errors.len() {
        1 => "1 error".to_string(),
        n => format!("{n} errors"),
    };
    let first = errors
        .first()
        .and_then(|error| error.get("message")?.as_str())
        .map_or_else(String::new, |message| format!(", the first: {message}"));
    let changes = moved.said();
    let why = if changes.is_empty() {
        String::new()
    } else {
        format!(
            " It changes {}, and the report is read with Jadpo {release}, so what only the other release reads is an error here.",
            changes.join(" and ")
        )
    };
    not_written(
        number,
        format!("Its source has {count}{first}.{why}"),
        &format!(
            "Read them on the page, `{}`; `jadpo check` on its branch shows them in full",
            page.display()
        ),
    )
}

/// The reply for a report written: its decisions, what it was compared
/// with, and where the page and the worktree are.
fn shown(about: &Value, data: &Value, page: &Path, worktree: &Path, opened: bool) -> Reply {
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let list = |key: &str| {
        data.get("report")
            .and_then(|report| report.get(key)?.as_array())
            .unwrap_or_default()
    };
    let mut screen = Screen::new();
    // With nothing to compare with, what a person decides of the app as it
    // stands leads in the decisions' place.
    let (decisions, notices) = (list("decisions"), list("notice_list"));
    let rows: Vec<DecisionRow> = decisions
        .iter()
        .map(|decision| {
            let state = text(decision, "acceptance");
            DecisionRow {
                decided: state == "accepted",
                text: text(decision, "said"),
                state: match state.as_str() {
                    "missing" => "acceptance missing".to_string(),
                    _ => state,
                },
                path: Vec::new(),
            }
        })
        .chain(notices.iter().map(|notice| DecisionRow {
            decided: false,
            text: text(notice, "said"),
            state: "as it stands".to_string(),
            path: Vec::new(),
        }))
        .collect();
    match rows.len() {
        0 => screen.push(Block::Section {
            heading: "No decision needs a person".to_string(),
            lines: Vec::new(),
        }),
        n => screen.push(Block::Decisions {
            heading: if n == 1 {
                "1 decision needs a person".to_string()
            } else {
                format!("{n} decisions need a person")
            },
            rows,
        }),
    }
    let onto = text(about, "onto");
    let guessed = about.get("base_guessed").is_some();
    let mut before = format!("{onto} at {}", short(&text(about, "base")));
    if guessed {
        before.push_str(
            ", the default branch: the git host gave no base, so name another with `--base`",
        );
    }
    let release = text(about, "release");
    let changes: Vec<&str> = about
        .get("release_changes")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut by = format!("Jadpo {release}, which the base runs with");
    if !changes.is_empty() {
        by.push_str(&format!(
            "; the pull request changes {}",
            changes.join(" and ")
        ));
    }
    screen.push(Block::Fields(vec![
        ("before".to_string(), before),
        ("report".to_string(), by),
    ]));
    let number = match about.get("number") {
        Some(Value::Int(number)) => *number,
        _ => 0,
    };
    let (page, worktree) = (page.display().to_string(), worktree.display().to_string());
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!(
            "{} pull request {number} at {}",
            if opened {
                "Opened"
            } else {
                "Wrote the page of"
            },
            short(&text(about, "head"))
        ),
        rows: vec![
            ("page".to_string(), page.clone()),
            ("worktree".to_string(), worktree.clone()),
        ],
    });
    let mut reply = about.clone();
    reply.set("page", page.as_str());
    reply.set("worktree", worktree.as_str());
    reply.set("opened", opened);
    if let Some(report) = data.get("report") {
        reply.set("report", report.clone());
    }
    Reply::screen(screen, crate::help::from_graph(&reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_is_a_number_or_an_address() {
        let read = |text: &str| Asked::read(text).ok().map(|a| (a.number, a.repository));
        let library = Some("github.com/acme/library".to_string());
        assert_eq!(read("41"), Some((41, None)));
        assert_eq!(read("#41"), Some((41, None)));
        assert_eq!(
            read("https://github.com/Acme/library/pull/41/files?w=1#diff"),
            Some((41, library.clone()))
        );
        for refused in [
            "",
            "0",
            "-1",
            "--upload-pack=x",
            "4x",
            "../41",
            "9999999999999",
            "https://github.com/acme/library/issues/41",
            "https://github.com//library/pull/41",
            "ext::sh -c x",
            "file:///tmp/a/b/pull/41",
        ] {
            assert_eq!(read(refused), None, "{refused}");
        }
        for address in [
            "https://github.com/acme/library.git",
            "https://token@github.com/acme/library",
            "ssh://git@github.com:22/acme/library.git",
            "git@github.com:acme/library.git",
        ] {
            assert_eq!(repository_of(address), library, "{address}");
        }
        assert_eq!(repository_of("/srv/library"), None);
    }

    #[test]
    fn a_link_may_only_lead_inside_the_repository() {
        let lock = |link: &str| format!("# header\n# header\npackage Acme.v1 link {link}\n");
        for inside in ["../acme", "vendor/acme", "./x/../acme", "../../acme"] {
            assert!(
                links_outside(&lock(inside), "apps/shop/").is_empty(),
                "{inside}"
            );
        }
        for outside in ["../acme", "x/../../acme", "/etc", "..", "../a folder"] {
            assert_eq!(links_outside(&lock(outside), "").len(), 1, "{outside}");
        }
        assert_eq!(links_outside(&lock("../../../acme"), "apps/shop/").len(), 1);
        // A lock this reader refuses still says where it leads.
        assert_eq!(
            links_outside("package  Acme.v1\tlink  ../../.ssh\r\nnonsense", "").len(),
            1
        );
        // A tag may be named `link`.
        assert!(
            links_outside(
                "package Acme.v1 version 1.0.0 git x/y tag link commit ..",
                ""
            )
            .is_empty()
        );
    }

    #[test]
    fn what_moved_is_said() {
        let moved = Moved {
            line: Some((Some("0.11".into()), Some("0.12".into()))),
            pin: Some((None, Some("0.12.1".into()))),
        };
        assert_eq!(
            moved.said(),
            [
                "`jadpo:` from 0.11 to 0.12",
                "the pin in `jadpo.lock` to 0.12.1, where there was none"
            ]
        );
        assert!(Moved::default().said().is_empty());
    }
}
