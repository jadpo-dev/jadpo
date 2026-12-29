//! Checking the project for the editor: a check runs on a handle of its
//! own ([`jadpo_db::Snapshot`]), so the server's loop can run it on
//! another thread and go on answering ([`crate::serve`]), and an edit
//! stops it. A finished check carries the version of the project it read,
//! and [`Server::publish`] takes only the version the server is at, so an
//! older check never replaces a newer one's errors.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use jadpo_db::Snapshot;
use jadpo_diag::Diagnostic;
use lsp_server::{Message, Notification};
use lsp_types::PublishDiagnosticsParams;
use lsp_types::notification::{Notification as _, PublishDiagnostics};

use crate::convert::{self, Encoding};
use crate::server::{Server, is_record};

/// A check to run: the project at one version, and how to show what it
/// finds.
#[derive(Debug)]
pub(crate) struct Check {
    project: Snapshot,
    version: u64,
    root: PathBuf,
    encoding: Encoding,
}

/// What a check found.
#[derive(Debug)]
pub(crate) struct Checked {
    /// The version of the project it read ([`Server::version`]).
    pub(crate) version: u64,
    problems: Arc<Vec<Diagnostic>>,
    /// Each file's errors as the editor shows them.
    by_file: BTreeMap<String, Vec<lsp_types::Diagnostic>>,
    /// Every file and record the project holds.
    held: BTreeSet<String>,
}

impl Check {
    /// Runs it; `None` when an edit stopped it.
    pub(crate) fn run(self) -> Option<Checked> {
        jadpo_db::until_edited(|| self.checked())
    }

    fn checked(&self) -> Checked {
        let (db, project) = (&self.project.db, self.project.project);
        let problems = jadpo_check::check(db, project);
        let mut texts: BTreeMap<String, String> = jadpo_db::source_texts(db, project);
        // A record's errors are shown on the record (area 18).
        for record in project.records(db) {
            if let Ok(text) = &record.text
                && is_record(&record.path)
            {
                texts
                    .entry(record.path.clone())
                    .or_insert_with(|| text.clone());
            }
        }
        let source_of = |path: &str| texts.get(path).cloned();
        let mut by_file: BTreeMap<String, Vec<lsp_types::Diagnostic>> = BTreeMap::new();
        for problem in &problems {
            self.project.stop_if_edited();
            let Some(label) = &problem.primary else {
                continue;
            };
            let Some(text) = texts.get(&label.span.path) else {
                continue;
            };
            by_file
                .entry(label.span.path.clone())
                .or_default()
                .push(convert::diagnostic(
                    problem,
                    text,
                    &self.root,
                    &source_of,
                    self.encoding,
                ));
        }
        Checked {
            version: self.version,
            problems: Arc::new(problems),
            by_file,
            held: texts.into_keys().collect(),
        }
    }
}

impl Server {
    /// The check the project needs now, when anything was edited since the
    /// last one was taken.
    pub(crate) fn next_check(&mut self) -> Option<Check> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let loaded = self.loaded()?;
        Some(Check {
            project: loaded.snapshot(),
            version: self.version,
            root: self.uri_root(loaded).to_path_buf(),
            encoding: self.encoding(),
        })
    }

    /// Publishes every file's diagnostics that changed since the last
    /// time; nothing for a check of an older version, whose errors the
    /// next check replaces.
    pub(crate) fn publish(&mut self, checked: Checked) -> Vec<Message> {
        if checked.version != self.version {
            return Vec::new();
        }
        let Checked {
            problems,
            mut by_file,
            held,
            ..
        } = checked;
        self.problems = Some(problems);
        let paths: BTreeSet<String> = by_file
            .keys()
            .chain(self.published.keys())
            .cloned()
            .collect();
        let mut out = Vec::new();
        for path in paths {
            let now = by_file.remove(&path).unwrap_or_default();
            let before = self.published.get(&path);
            if before == Some(&now) || (before.is_none() && now.is_empty()) {
                continue;
            }
            let Some(uri) = self
                .loaded()
                .and_then(|loaded| convert::uri_of(&self.uri_root(loaded).join(&path)))
            else {
                continue;
            };
            out.push(Message::Notification(Notification::new(
                PublishDiagnostics::METHOD.to_string(),
                PublishDiagnosticsParams {
                    uri,
                    diagnostics: now.clone(),
                    version: None,
                },
            )));
            if now.is_empty() && !held.contains(&path) {
                self.published.remove(&path);
            } else {
                self.published.insert(path, now);
            }
        }
        out
    }

    /// Every problem in the project now: the last check's, or, when it was
    /// edited since, a check run here.
    pub(crate) fn problems(&self) -> Arc<Vec<Diagnostic>> {
        if let Some(problems) = &self.problems {
            return Arc::clone(problems);
        }
        let problems = self
            .loaded()
            .map(|loaded| jadpo_check::check(&loaded.db, loaded.project));
        Arc::new(problems.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "shared/types/title.jadpo";

    fn server() -> Server {
        let mut files = jadpo_db::FileSet::default();
        files.insert("app.jadpo", Ok("application {}\n".into()));
        let loaded = jadpo_db::load_files(PathBuf::from("/project"), &files);
        Server::new(Some(loaded), Encoding::Utf16)
    }

    /// Types `text` into the file, as the editor would.
    fn change(server: &mut Server, text: &str) {
        let params = serde_json::json!({
            "textDocument": { "uri": format!("file:///project/{PATH}"), "version": 2 },
            "contentChanges": [{ "text": text }],
        });
        server.handle(Message::Notification(Notification::new(
            "textDocument/didChange".to_string(),
            params,
        )));
    }

    /// A check that ended just before an edit is read says nothing after
    /// it, whatever order the two are taken in.
    #[test]
    fn an_older_checks_errors_are_never_published() {
        let mut server = server();
        let checked = |server: &mut Server, text: &str| {
            change(server, text);
            let check = server.next_check().expect("a check");
            check.run().expect("nothing stops it")
        };
        let older = checked(&mut server, "type Title = Missing {}\n");
        // A shared type nothing uses, another error.
        let newer = checked(&mut server, "type Title = Text {}\n");
        assert_ne!(older.problems, newer.problems);
        let now = Arc::clone(&newer.problems);
        assert_eq!(server.publish(newer).len(), 1);
        assert_eq!(server.publish(older).len(), 0);
        assert_eq!(server.problems(), now);
    }

    /// A check an edit stops gives nothing, and the next is the same as
    /// one that was never stopped.
    #[test]
    fn a_stopped_check_leaves_nothing_behind() {
        let mut server = server();
        change(&mut server, "type Title = Missing {}\n");
        let check = server.next_check().expect("a check");
        let (started, wait) = std::sync::mpsc::channel();
        let running = std::thread::spawn(move || {
            jadpo_db::until_edited(|| {
                started.send(()).expect("the test is there");
                loop {
                    check.checked();
                    check.project.stop_if_edited();
                }
            })
        });
        wait.recv().expect("started");
        change(&mut server, "type Title = Absent {}\n");
        assert_eq!(running.join().expect("no panic"), None::<()>);
        let shown = server.flush();
        let mut fresh = self::server();
        change(&mut fresh, "type Title = Absent {}\n");
        assert_eq!(format!("{shown:?}"), format!("{:?}", fresh.flush()));
        assert_eq!(shown.len(), 1);
    }
}
