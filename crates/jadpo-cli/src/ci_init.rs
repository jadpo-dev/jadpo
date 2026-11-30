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

use std::path::Path;

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{Block, Json, Outcome, Screen};

use crate::run::{Call, Reply, either, quoted};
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
}

pub(crate) const HOSTS: &[Host] = &[
    Host {
        name: "github",
        title: "GitHub",
        path: ".github/workflows/jadpo.yml",
        runs: "every push and pull request",
        template: include_str!("../ci/github.yml"),
    },
    Host {
        name: "gitlab",
        title: "GitLab",
        path: ".gitlab-ci.yml",
        runs: "every push and merge request",
        template: include_str!("../ci/gitlab.yml"),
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
    let path = root.join(host.path);
    if std::fs::symlink_metadata(&path).is_ok() {
        return Reply::failed(exists(host));
    }
    if let Err(error) = write(&path, &host.text()) {
        return Reply::failed(
            Diagnostic::new(
                &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                format!("`{}` couldn't be written", host.path),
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
    let mut screen = Screen::new();
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!("Wrote {}", host.path),
        rows: vec![("runs".to_string(), format!("jadpo ci on {}", host.runs))],
    });
    screen.push(Block::hint(
        format!("git add {}", host.path),
        format!("{} runs it from the next push", host.title),
    ));
    Reply::screen(
        screen,
        Json::object([
            ("host", Json::from(host.name)),
            ("path", Json::from(host.path)),
        ]),
    )
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

fn exists(host: &Host) -> Diagnostic {
    Diagnostic::new(
        &rule::TOOLCHAIN_CI_FILE_EXISTS,
        format!("`{}` is already there", host.path),
    )
    .reason(
        "The file is the project's once it is written, so `jadpo ci init` doesn't replace it. It wrote nothing.",
    )
    .next(format!(
        "Keep the file and change it yourself, or remove it and run `jadpo ci init {}` again",
        host.name
    ))
}
