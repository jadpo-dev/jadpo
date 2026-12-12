//! `jadpo ci init <host>` (area 14, "Generated CI"): writes the file a CI
//! service reads, which runs `jadpo ci` on every push and pull or merge
//! request and holds no steps of its own. `jadpo new` writes GitHub's the
//! same way. The file is the project's once written, so one that is there
//! already is left as it is.
//!
//! The files are `ci/github.yml` and `ci/gitlab.yml`, with `{release}`
//! filled in with this jadpo's version, whose installer they fetch: its
//! launcher runs the release the project names, so they don't change
//! when the project moves to another one.
//!
//! On GitHub, an app whose contract run sends through a connection also
//! gets `.github/workflows/jadpo-contract.yml` (chunk T8, as Richard
//! decided it on 2026-12-12): `jadpo test --kind contract` every Monday
//! and by hand, never on a pull request, each setting the run reads for
//! its connections given from the repository secret of the same name,
//! `${{ secrets.NAME }}`, which the user adds in GitHub. No value goes in
//! the file. A secret not added reaches the run empty, which counts as
//! unset, so the setting's default is used, or the run is refused naming
//! the variable (`test.contract_refused`).
//!
//! Design (impeccable's shape pass against the CLI design language, run
//! unattended, so its assumptions are marked):
//!
//! - *Job.* Someone, or their coding agent, sets up CI once, and learns in
//!   the same screen the one thing only they can do: add the sandbox
//!   secrets in GitHub. Mode: operate. What makes it trustworthy: it names
//!   every secret, says which can be left out, and never shows a value.
//! - *Success* is the status line it always was, `✓ Wrote <paths>`, with a
//!   row per file written, `runs` for the main workflow and `contract` for
//!   the scheduled one, and a `kept` row naming a file already there. Then
//!   `Secrets to add under Settings → Secrets and variables → Actions`, a
//!   secret a line: its name, the connection it is for and, when
//!   `config.jadpo` gives it a default, `optional, has a default`
//!   (assumption: one list, required first in the plan's order, rather than
//!   two lists). One hint, `git add`, naming the folder when it wrote both.
//! - *States.* No contract run (the screen it always was); a contract run
//!   that reads no settings (no secrets list); one file there already (the
//!   other written, the first `kept`); every file there already
//!   (`toolchain.ci_file_exists`, naming each, nothing written); a project
//!   that doesn't check yet (its errors, as every command shows them, since
//!   the contract run's settings come from the program; assumption: GitLab,
//!   which writes no contract file, still needs no program).

use std::path::Path;

use jadpo_diag::{Diagnostic, rule};
use jadpo_interp::Prepared;
use jadpo_term::{Block, Json, Outcome, Screen};
use jadpo_test::contract::Needed;

use crate::run::{Call, Reply, both, either, quoted};
use crate::suggest::nearest;

/// A CI service `jadpo ci init` and `jadpo new --ci` write for.
pub(crate) struct Host {
    pub name: &'static str,
    /// The service's own name, for sentences.
    pub title: &'static str,
    /// Where the service reads it, from the project's root.
    pub path: &'static str,
    /// When the service runs it.
    pub runs: &'static str,
    template: &'static str,
    /// The scheduled contract run's file, where the service has one:
    /// where it is read from, and its template.
    contract: Option<(&'static str, &'static str)>,
}

/// When the contract file runs, for the screen.
const CONTRACT_RUNS: &str = "jadpo test --kind contract every Monday and by hand";

pub(crate) const HOSTS: &[Host] = &[
    Host {
        name: "github",
        title: "GitHub",
        path: ".github/workflows/jadpo.yml",
        runs: "every push and pull request",
        template: include_str!("../ci/github.yml"),
        contract: Some((
            ".github/workflows/jadpo-contract.yml",
            include_str!("../ci/github-contract.yml"),
        )),
    },
    Host {
        name: "gitlab",
        title: "GitLab",
        path: ".gitlab-ci.yml",
        runs: "every push and merge request",
        template: include_str!("../ci/gitlab.yml"),
        contract: None,
    },
];

pub(crate) fn find(name: &str) -> Option<&'static Host> {
    HOSTS.iter().find(|host| host.name == name)
}

impl Host {
    /// The file's text, as this jadpo writes it.
    pub fn text(&self) -> String {
        self.template.replace("{release}", crate::help::VERSION)
    }
}

/// The scheduled contract file's text, as this jadpo writes it for a
/// contract run that reads `needed`: each one given from the repository
/// secret of its name.
pub(crate) fn contract_text(template: &str, needed: &[Needed]) -> String {
    let env = if needed.is_empty() {
        String::new()
    } else {
        let lines: String = needed
            .iter()
            .map(|setting| format!("          {0}: ${{{{ secrets.{0} }}}}\n", setting.variable))
            .collect();
        format!("        env:\n{lines}")
    };
    template
        .replace("{release}", crate::help::VERSION)
        .replace("{env}", &env)
}

/// A file `jadpo ci init` would write: where, its text, and what the
/// status line's row says of it.
struct File {
    path: &'static str,
    text: String,
    label: &'static str,
    runs: String,
}

pub(crate) fn names() -> Vec<String> {
    HOSTS.iter().map(|host| host.name.to_string()).collect()
}

pub(crate) fn init(call: &Call, name: &str) -> Reply {
    let Some(host) = find(name) else {
        let diagnostic =
            crate::ci::arguments(format!("`{name}` isn't a host `jadpo ci init` writes for"));
        let reason = format!(
            "It writes the file {} reads.",
            either(
                &HOSTS
                    .iter()
                    .map(|host| host.title.to_string())
                    .collect::<Vec<_>>()
            )
        );
        return Reply::failed(match nearest(name, HOSTS.iter().map(|host| host.name)) {
            Some(near) => diagnostic
                .reason(format!("{reason} Did you mean `{near}`?"))
                .next(format!("Use `{near}` instead of `{name}`")),
            None => diagnostic
                .reason(format!(
                    "{reason} On any other service, run `jadpo ci` in its job."
                ))
                .next(format!("Use {}", either(&quoted(names())))),
        });
    };
    let root = match crate::install::root_of(call, "ci init") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let mut files = vec![File {
        path: host.path,
        text: host.text(),
        label: "runs",
        runs: format!("jadpo ci on {}", host.runs),
    }];
    let mut secrets: Vec<Needed> = Vec::new();
    if let Some((path, template)) = host.contract {
        let loaded = jadpo_db::load(&root);
        let prepared = match Prepared::load(&loaded.db, loaded.project) {
            Ok(prepared) => prepared,
            Err(problems) => {
                let cwd = call.cwd.clone().unwrap_or_else(|| root.clone());
                return crate::migrate::blocked(&loaded, &cwd, problems, "ci init stopped");
            }
        };
        if let Some(needed) = jadpo_test::contract::needs(&loaded, &prepared) {
            files.push(File {
                path,
                text: contract_text(template, &needed),
                label: "contract",
                runs: CONTRACT_RUNS.to_string(),
            });
            secrets = needed;
        }
    }
    let (kept, written): (Vec<File>, Vec<File>) = files
        .into_iter()
        .partition(|file| std::fs::symlink_metadata(root.join(file.path)).is_ok());
    if written.is_empty() {
        return Reply::failed(exists(host, &kept));
    }
    for file in &written {
        if let Err(error) = write(&root.join(file.path), &file.text) {
            return Reply::failed(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    format!("`{}` couldn't be written", file.path),
                )
                .reason(format!("Writing it failed: {error}."))
                .next_for(
                    format!(
                        "Check the project's folder can be written, then run `jadpo ci init {}` again",
                        host.name
                    ),
                    jadpo_diag::Decider::Human,
                ),
            );
        }
    }
    let paths: Vec<String> = written.iter().map(|file| file.path.to_string()).collect();
    let mut rows: Vec<(String, String)> = written
        .iter()
        .map(|file| (file.label.to_string(), file.runs.clone()))
        .collect();
    for file in &kept {
        rows.push(("kept".to_string(), format!("{}, already there", file.path)));
    }
    let mut screen = Screen::new();
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!("Wrote {}", both(&paths)),
        rows,
    });
    let contract = written
        .iter()
        .chain(&kept)
        .any(|file| file.label == "contract");
    if contract && !secrets.is_empty() {
        let widest = secrets
            .iter()
            .map(|setting| setting.variable.chars().count())
            .max()
            .unwrap_or(0);
        let connection = secrets
            .iter()
            .map(|setting| setting.connection.chars().count())
            .max()
            .unwrap_or(0);
        screen.push(Block::Section {
            heading: "Secrets to add under Settings → Secrets and variables → Actions".to_string(),
            lines: secrets
                .iter()
                .map(|setting| {
                    let line = format!(
                        "{:widest$}  {:connection$}  {}",
                        setting.variable,
                        setting.connection,
                        if setting.default {
                            "optional, has a default"
                        } else {
                            ""
                        }
                    );
                    line.trim_end().to_string()
                })
                .collect(),
        });
    }
    let (added, them) = match written.as_slice() {
        [only] => (only.path.to_string(), "it"),
        _ => (
            Path::new(host.path)
                .parent()
                .map_or_else(String::new, |folder| folder.display().to_string()),
            "them",
        ),
    };
    screen.push(Block::hint(
        format!("git add {added}"),
        format!("{} runs {them} from the next push", host.title),
    ));
    let secrets_json: Vec<Json> = secrets
        .iter()
        .map(|setting| {
            Json::object([
                ("variable", Json::from(setting.variable.as_str())),
                ("connection", Json::from(setting.connection.as_str())),
                ("default", Json::from(setting.default)),
            ])
        })
        .collect();
    Reply::screen(
        screen,
        Json::object([
            ("host", Json::from(host.name)),
            ("path", Json::from(host.path)),
            (
                "contract",
                host.contract
                    .filter(|_| contract)
                    .map_or(Json::Null, |(path, _)| Json::from(path)),
            ),
            (
                "written",
                Json::array(written.iter().map(|file| Json::from(file.path))),
            ),
            (
                "kept",
                Json::array(kept.iter().map(|file| Json::from(file.path))),
            ),
            ("secrets", Json::array(secrets_json)),
        ]),
    )
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

fn exists(host: &Host, kept: &[File]) -> Diagnostic {
    let paths = quoted(kept.iter().map(|file| file.path));
    let (is, file, it, they) = if kept.len() == 1 {
        ("is", "file", "it", "it is")
    } else {
        ("are", "files", "them", "they are")
    };
    Diagnostic::new(
        &rule::TOOLCHAIN_CI_FILE_EXISTS,
        format!("{} {is} already there", both(&paths)),
    )
    .reason(format!(
        "The {file} {is} the project's once {they} written, so `jadpo ci init` doesn't replace {it}. It wrote nothing."
    ))
    .next(format!(
        "Keep the {file} and change {it} yourself, or remove {it} and run `jadpo ci init {}` again",
        host.name
    ))
}
