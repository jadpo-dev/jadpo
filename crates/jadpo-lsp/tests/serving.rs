//! The server's loop with the project checked on another thread
//! (docs/compiler-runtime.md §2.4): it answers while a check runs, what it
//! publishes is always the newest version's, and after any run of edits,
//! however they fall across the checks they stop, the editor shows what a
//! server started afresh shows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use jadpo_lsp::Server;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use serde_json::{Value, json};

use crate::call_cycles;
use crate::mutate::Rng;
use crate::project_edits::{Edits, files};
use crate::support::{ask, at, start, uri};

/// Longer than any answer takes on a slow machine.
const PATIENCE: Duration = Duration::from_secs(300);

/// An editor with the server on a thread of its own.
struct Editor {
    root: PathBuf,
    connection: Connection,
    server: JoinHandle<Result<(), String>>,
    /// What each file shows, by its address.
    shown: BTreeMap<String, Value>,
    /// Every message the server has sent, in order.
    log: Vec<Message>,
    asked: i32,
}

/// A copy of the repository's `project` in a folder of its own.
fn copy(project: &str, name: &str) -> (PathBuf, BTreeMap<String, String>) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(project);
    let files = files(&from);
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    (crate::support::project(name, &borrowed), files)
}

impl Editor {
    fn new(root: &Path) -> Editor {
        let (connection, server) = Connection::memory();
        let cwd = root.to_path_buf();
        let server = std::thread::spawn(move || jadpo_lsp::serve(&server, &cwd));
        let mut editor = Editor {
            root: root.to_path_buf(),
            connection,
            server,
            shown: BTreeMap::new(),
            log: Vec::new(),
            asked: 0,
        };
        let id = editor.ask(
            "initialize",
            json!({
                "processId": null,
                "rootUri": format!("file://{}", root.display()),
                "capabilities": {},
            }),
        );
        editor.answer(&id);
        editor.tell("initialized", json!({}));
        editor
    }

    fn tell(&self, method: &str, params: Value) {
        self.connection
            .sender
            .send(Message::Notification(Notification::new(
                method.to_string(),
                params,
            )))
            .expect("the server is there");
    }

    fn ask(&mut self, method: &str, params: Value) -> RequestId {
        self.asked += 1;
        let id = RequestId::from(self.asked);
        self.connection
            .sender
            .send(Message::Request(Request::new(
                id.clone(),
                method.to_string(),
                params,
            )))
            .expect("the server is there");
        id
    }

    /// Reads what the server sends until its answer to `id`.
    fn answer(&mut self, id: &RequestId) -> Response {
        loop {
            let message = self
                .connection
                .receiver
                .recv_timeout(PATIENCE)
                .expect("an answer");
            self.log.push(message.clone());
            match message {
                Message::Response(response) if response.id == *id => return response,
                Message::Notification(shown)
                    if shown.method == "textDocument/publishDiagnostics" =>
                {
                    let uri = shown.params["uri"].as_str().expect("a uri").to_string();
                    self.shown.insert(uri, shown.params["diagnostics"].clone());
                }
                _ => {}
            }
        }
    }

    /// Waits until the project as it is now is checked and shown: the
    /// actions a file offers come from its errors.
    fn settle(&mut self) {
        let any = files(&self.root).into_keys().next().expect("a file");
        let actions = json!({
            "textDocument": { "uri": uri(&self.root, &any) },
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 0 },
            },
            "context": { "diagnostics": [] },
        });
        let id = self.ask("textDocument/codeAction", actions);
        let response = self.answer(&id);
        assert!(response.response_result.is_ok(), "{response:?}");
    }

    fn open(&self, path: &str, text: &str) {
        self.tell(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri(&self.root, path),
                "languageId": "jadpo",
                "version": 1,
                "text": text,
            } }),
        );
    }

    fn change(&self, path: &str, text: &str) {
        self.tell(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(&self.root, path), "version": 2 },
                "contentChanges": [{ "text": text }],
            }),
        );
    }

    /// Ends the session as an editor does.
    fn close(mut self) {
        let id = self.ask("shutdown", Value::Null);
        self.answer(&id);
        self.tell("exit", Value::Null);
        let until = std::time::Instant::now() + PATIENCE;
        while !self.server.is_finished() {
            assert!(std::time::Instant::now() < until, "the server never ended");
            std::thread::sleep(Duration::from_millis(1));
        }
        let ended = self.server.join().expect("the server's thread");
        assert_eq!(ended, Ok(()));
    }

    /// Where in the log the answer to `id` came, and the first errors shown.
    fn order(&self, id: &RequestId) -> (Option<usize>, Option<usize>) {
        let answer = self
            .log
            .iter()
            .position(|message| matches!(message, Message::Response(r) if r.id == *id));
        let shown = self.log.iter().position(|message| {
            matches!(message, Message::Notification(n)
                if n.method == "textDocument/publishDiagnostics")
        });
        (answer, shown)
    }
}

/// A server started now, and every file with errors, and them, as it shows
/// them.
fn afresh(root: &Path) -> (Server, BTreeMap<String, Value>) {
    let mut server = start(root, json!({}));
    server.handle(Message::Notification(Notification::new(
        "initialized".to_string(),
        json!({}),
    )));
    let shown = server
        .flush()
        .into_iter()
        .filter_map(|message| match message {
            Message::Notification(shown) => Some((
                shown.params["uri"].as_str()?.to_string(),
                shown.params["diagnostics"].clone(),
            )),
            _ => None,
        })
        .collect();
    (server, shown)
}

/// What each server says of a few words picked from the project as it is
/// now, asked of both the same way: what they are, where they are declared
/// and where they are used. Returns how many answers said something.
fn same_answers(editor: &mut Editor, fresh: &mut Server, rng: &mut Rng) -> usize {
    let sources: Vec<(String, String)> = files(&editor.root)
        .into_iter()
        .filter(|(path, text)| path.ends_with(".jadpo") && !text.is_empty())
        .collect();
    let mut said = 0;
    for _ in 0..12 {
        let (path, text) = &sources[rng.below(sources.len())];
        let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let words: Vec<usize> = text
            .char_indices()
            .filter(|&(at, c)| part(c) && !text[..at].ends_with(part))
            .map(|(at, _)| at)
            .filter(|&at| !text[..at].rsplit('\n').next().unwrap_or("").contains("//"))
            .collect();
        if words.is_empty() {
            continue;
        }
        let before = &text[..words[rng.below(words.len())]];
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        let position = json!({
            "line": before.matches('\n').count(),
            "character": before[start..].encode_utf16().count(),
        });
        let params = asking(&editor.root, path, &position);
        for method in ["hover", "definition", "references"] {
            let method = format!("textDocument/{method}");
            let id = editor.ask(&method, params.clone());
            let kept = editor.answer(&id).response_result.expect("an answer");
            let fresh = ask(fresh, &method, params.clone());
            assert_eq!(kept, fresh, "{method} at {position} in {path}");
            said += usize::from(!fresh.is_null() && fresh != json!([]));
        }
    }
    said
}

fn with_errors(shown: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    shown
        .iter()
        .filter(|(_, errors)| **errors != json!([]))
        .map(|(uri, errors)| (uri.clone(), errors.clone()))
        .collect()
}

const TITLE: &str = "domains/todo/types/todo_title.jadpo";

fn hover(root: &Path, text: &str, needle: &str) -> Value {
    json!({
        "textDocument": { "uri": uri(root, TITLE) },
        "position": at(text, needle, 0, 1),
    })
}

#[test]
fn hover_is_answered_while_the_project_is_checked() {
    let (root, files) = copy("benchmarks/golden-todo", "lsp-answers");
    let mut editor = Editor::new(&root);
    // An error, so the first check has something to show once it ends.
    let text = files[TITLE].replace("max_length", "longest");
    editor.open(TITLE, &text);
    let hover = hover(&root, &text, "TodoTitle");
    let id = editor.ask("textDocument/hover", hover);
    let answer = editor.answer(&id);
    let shown = answer.response_result.expect("a hover").to_string();
    assert!(shown.contains("TodoTitle"), "{shown}");
    editor.settle();
    let (answered, first) = editor.order(&id);
    assert!(answered < first, "answered {answered:?}, shown {first:?}");
    editor.close();
}

#[test]
fn a_request_waiting_for_a_check_is_refused_once_the_project_is_edited() {
    let (root, files) = copy("benchmarks/golden-todo", "lsp-refuses");
    let mut editor = Editor::new(&root);
    editor.open(TITLE, &files[TITLE]);
    let actions = json!({
        "textDocument": { "uri": uri(&root, TITLE) },
        "range": {
            "start": { "line": 0, "character": 0 },
            "end": { "line": 0, "character": 0 },
        },
        "context": { "diagnostics": [] },
    });
    let before = editor.ask("textDocument/codeAction", actions.clone());
    editor.change(TITLE, &format!("\n{}", files[TITLE]));
    let after = editor.ask("textDocument/codeAction", actions.clone());
    let refused = editor.answer(&before).response_result;
    assert_eq!(
        refused.expect_err("refused").code,
        ErrorCode::ContentModified as i32
    );
    assert!(editor.answer(&after).response_result.is_ok());
    // And one the editor cancels is answered as cancelled.
    editor.change(TITLE, &files[TITLE]);
    let cancelled = editor.ask("textDocument/codeAction", actions);
    editor.tell(
        "$/cancelRequest",
        json!({ "id": serde_json::to_value(&cancelled).expect("an id") }),
    );
    let answer = editor.answer(&cancelled).response_result;
    assert_eq!(
        answer.expect_err("cancelled").code,
        ErrorCode::RequestCanceled as i32
    );
    editor.close();
}

#[test]
fn closing_the_editor_stops_a_check() {
    let (root, files) = copy("benchmarks/golden-todo", "lsp-closes");
    let editor = Editor::new(&root);
    editor.open(TITLE, &files[TITLE]);
    editor.close();
    // And an editor that goes without a word ends the server too.
    let editor = Editor::new(&root);
    let Editor {
        connection, server, ..
    } = editor;
    drop(connection);
    assert_eq!(server.join().expect("the server's thread"), Ok(()));
}

/// Random edits, some typed into open files and some made on disk, sent in
/// bursts that stop checks part of the way through.
#[test]
fn after_any_edits_the_editor_shows_what_a_fresh_server_does() {
    for (project, name, seed, rounds) in [
        ("benchmarks/golden-todo", "lsp-golden-todo", 0x2545_f491, 60),
        (
            "examples/26-delivery-desk",
            "lsp-delivery-desk",
            0x4f6c_dd1d,
            30,
        ),
    ] {
        let (root, files) = copy(project, name);
        let mut edits = Edits::new(files.clone(), seed);
        let mut editor = Editor::new(&root);
        // Every other source file is open, and its text the editor's.
        let open: Vec<&String> = files
            .keys()
            .filter(|path| path.ends_with(".jadpo") && *path != "app.jadpo")
            .step_by(2)
            .collect();
        for path in &open {
            editor.open(path, &files[*path]);
        }
        let mut made = Vec::new();
        let (mut rng, mut said) = (Rng(seed), 0);
        for round in 0..rounds {
            for _ in 0..=round % 4 {
                let edit = edits.next();
                // A project that stops being one is another project, which
                // an editor opens anew.
                if edit.changes.get("app.jadpo") == Some(&None) {
                    edits.undo(&edit);
                    continue;
                }
                made.push(edit.what);
                for (path, text) in &edit.changes {
                    let on_disk = root.join(path);
                    match text {
                        Some(text) => {
                            std::fs::create_dir_all(on_disk.parent().expect("a parent"))
                                .expect("its folder");
                            std::fs::write(&on_disk, text).expect("written");
                        }
                        None => std::fs::remove_file(&on_disk).expect("removed"),
                    }
                    if open.contains(&path)
                        && let Some(text) = text
                    {
                        editor.change(path, text);
                        continue;
                    }
                    if open.contains(&path) {
                        editor.tell(
                            "textDocument/didClose",
                            json!({ "textDocument": { "uri": uri(&root, path) } }),
                        );
                    }
                    let kind = if text.is_none() { 3 } else { 2 };
                    editor.tell(
                        "workspace/didChangeWatchedFiles",
                        json!({ "changes": [{ "uri": uri(&root, path), "type": kind }] }),
                    );
                }
                std::thread::sleep(Duration::from_millis((round % 7 * 9) as u64));
            }
            editor.settle();
            let (mut fresh, shown) = afresh(&root);
            assert_eq!(
                with_errors(&editor.shown),
                with_errors(&shown),
                "{project}, seed {seed:#x}, round {round}, after:\n{}",
                made.join("\n")
            );
            said += same_answers(&mut editor, &mut fresh, &mut rng);
        }
        assert!(said > rounds, "only {said} answers said anything");
        editor.close();
    }
}

/// Functions that call each other across files, asked about while they are
/// checked: a rename checks the project on the thread that answers, so both
/// threads work out one cycle at once, each from the function it comes to
/// first, and an edit stops one of them part of the way round. Nothing
/// hangs, and what the editor ends up with is what a fresh server says.
#[test]
fn a_call_cycle_is_worked_out_by_the_check_and_the_answers_at_once() {
    const METHODS: &[&str] = &[
        "hover",
        "completion",
        "definition",
        "references",
        "prepareRename",
        "rename",
    ];
    let mut seen = BTreeSet::new();
    for seed in 1..=4u64 {
        let mut files = call_cycles::files();
        let borrowed: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let root = crate::support::project(&format!("lsp-call-cycles-{seed}"), &borrowed);
        let mut editor = Editor::new(&root);
        for (path, text) in &files {
            editor.open(path, text);
        }
        let mut rng = Rng(seed * 0x2545_f491);
        // A function's name where a file declares or calls it.
        let place = |files: &BTreeMap<String, String>, rng: &mut Rng| {
            let names = [
                "there(",
                "back(",
                "between(",
                "show_first(",
                "last(",
                "after(",
            ];
            loop {
                let path = ["a.jadpo", "b.jadpo", "c.jadpo"][rng.below(3)];
                let name = names[rng.below(names.len())];
                let places = files[path].matches(name).count();
                if places > 0 {
                    return (path, at(&files[path], name, rng.below(places), 1));
                }
            }
        };
        let mut round = 0;
        while round < 100 {
            let Some((path, _)) = call_cycles::flip(&mut files, &mut rng) else {
                continue;
            };
            round += 1;
            std::fs::write(root.join(&path), &files[&path]).expect("written");
            editor.change(&path, &files[&path]);
            // At another point of the check each time.
            std::thread::sleep(Duration::from_micros(rng.below(20_000) as u64));
            let asked: Vec<RequestId> = (0..=rng.below(4))
                .map(|_| {
                    let (path, position) = place(&files, &mut rng);
                    let method = METHODS[rng.below(METHODS.len())];
                    let params = asking(&root, path, &position);
                    editor.ask(&format!("textDocument/{method}"), params)
                })
                .collect();
            for id in &asked {
                if let Err(refused) = editor.answer(id).response_result {
                    let broken = [ErrorCode::InvalidParams, ErrorCode::InternalError];
                    assert!(
                        !broken.iter().any(|code| *code as i32 == refused.code),
                        "seed {seed}, round {round}: {refused:?}"
                    );
                }
            }
            if round % 5 != 0 {
                continue;
            }
            editor.settle();
            let (mut fresh, shown) = afresh(&root);
            let shown = with_errors(&shown);
            assert_eq!(
                with_errors(&editor.shown),
                shown,
                "seed {seed}, round {round}"
            );
            seen.insert(format!("{shown:?}"));
            let (path, position) = place(&files, &mut rng);
            for method in METHODS {
                let method = format!("textDocument/{method}");
                let params = asking(&root, path, &position);
                let id = editor.ask(&method, params.clone());
                let kept = editor.answer(&id);
                let request = Request::new(id, method.clone(), params);
                let answered = fresh.handle(Message::Request(request));
                let [Message::Response(answer)] = &answered[..] else {
                    panic!("{answered:?}");
                };
                assert_eq!(
                    format!("{kept:?}"),
                    format!("{answer:?}"),
                    "seed {seed}, round {round}, {method} in {path}"
                );
            }
        }
        editor.close();
    }
    assert!(
        seen.len() > 40,
        "the edits change what is found: {}",
        seen.len()
    );
}

/// What any of the requests about a place in a file is asked with.
fn asking(root: &Path, path: &str, position: &Value) -> Value {
    json!({
        "textDocument": { "uri": uri(root, path) },
        "position": position,
        "context": { "includeDeclaration": true, "triggerKind": 1 },
        "newName": "renamed",
    })
}
