//! `jadpo watch` (area 17, "Watching code run: `jadpo watch`"; chunk
//! E6), against live PostgreSQL, on the todo list `jadpo trace`'s tests
//! use: adding a todo writes it and emits `TodoAdded`, which `read_added`
//! hears and runs `note_added`, which reads it with `find_todo`; finishing
//! a todo twice fails the second time.
//!
//! An agent starts `jadpo watch <kind> <name> --once --json` before it
//! triggers a flow, and the command ends with the first run that matches:
//! the step that ran with its inputs and output in full, the queries,
//! writes and calls inside it with theirs, the events it emitted, its
//! time and its request id. A name the compiler doesn't know names the
//! nearest, and a watch that sees nothing in its `--timeout` says so.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jadpo_cli::Session;
use jadpo_term::Environment;

use super::http::{Dev, jadpo};
use super::request_timeline::project;

/// A title the watch shows in full.
const TITLE: &str = "Buy oat milk";

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("buffer")).into_owned()
    }
}

/// A `jadpo watch` running as an agent starts it, in the background.
struct Watching {
    out: Buffer,
    err: Buffer,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<u8>>,
}

impl Watching {
    fn start(root: &Path, args: &[&str]) -> Watching {
        let started = jadpo(root, args);
        assert_eq!(
            started.code, 0,
            "{args:?}: {}{}",
            started.stdout, started.stderr
        );
        let Some(Session::WatchCode(watch)) = started.session else {
            panic!(
                "{args:?} started no watch: {}{}",
                started.stdout, started.stderr
            );
        };
        let (out, err) = (Buffer::default(), Buffer::default());
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (mut out, mut err) = (out.clone(), err.clone());
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                jadpo_cli::watching::serve_to(
                    &watch,
                    &Environment::empty(),
                    &mut out,
                    &mut err,
                    &|| stop.load(Ordering::SeqCst),
                )
            })
        };
        Watching {
            out,
            err,
            stop,
            thread: Some(thread),
        }
    }

    /// Waits up to 30 seconds for it to end by itself: its exit code and
    /// what it wrote.
    fn finished(mut self) -> (u8, String, String) {
        let started = Instant::now();
        let thread = self.thread.take().expect("running");
        while !thread.is_finished() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the watch didn't end:\n{}{}",
                self.out.text(),
                self.err.text()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let code = thread.join().expect("the watch");
        (code, self.out.text(), self.err.text())
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The one match a `--once --json` watch wrote.
fn only_match(out: &str) -> serde_json::Value {
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 1, "one document a match: {out}");
    let document: serde_json::Value = serde_json::from_str(lines[0]).expect("json");
    assert!(document["schemaVersion"].is_u64(), "{document}");
    assert_eq!(document["command"], "watch", "{document}");
    document["data"].clone()
}

fn inside<'a>(found: &'a serde_json::Value, kind: &str, name: &str) -> &'a serde_json::Value {
    found["inside"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|step| step["kind"] == kind && step["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} {name} inside: {found}"))
}

fn add(dev: &Dev) -> (String, String) {
    let added = dev.send("POST", "/todos", &[], &format!(r#"{{"title":"{TITLE}"}}"#));
    assert_eq!(added.status, 200, "{added:?}");
    let todo = added.json()["id"].as_str().expect("an id").to_string();
    let id = added.header("x-request-id").expect("an id").to_string();
    (todo, id)
}

#[test]
fn a_name_the_compiler_doesnt_know_names_the_nearest() {
    let (_dir, root) = project();
    let wrong = jadpo(&root, &["watch", "action", "planning.add_todos"]);
    assert_ne!(wrong.code, 0, "{}{}", wrong.stdout, wrong.stderr);
    let said = format!("{}{}", wrong.stdout, wrong.stderr);
    assert!(said.contains("cli.watch_arguments"), "{said}");
    assert!(said.contains("planning.add_todo"), "the nearest: {said}");
    let kind = jadpo(&root, &["watch", "acton", "planning.add_todo"]);
    let said = format!("{}{}", kind.stdout, kind.stderr);
    assert!(said.contains("cli.watch_arguments"), "{said}");
    assert!(said.contains("`action`"), "the nearest kind: {said}");
    let call = jadpo(&root, &["watch", "call", "couriers.pickups.create"]);
    let said = format!("{}{}", call.stdout, call.stderr);
    assert!(said.contains("cli.watch_arguments"), "{said}");
}

#[test]
fn a_watch_that_sees_nothing_in_its_timeout_says_so() {
    let (_dir, root) = project();
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "action",
            "planning.board",
            "--timeout",
            "200ms",
            "--json",
        ],
    );
    let (code, out, err) = watch.finished();
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.is_empty(), "nothing on stderr with --json: {err}");
    let document: serde_json::Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(document["ok"], false, "{document}");
    assert_eq!(
        document["diagnostics"][0]["rule"], "cli.watch_timed_out",
        "{document}"
    );
    assert_eq!(document["data"]["matches"], 0, "{document}");
}

#[test]
fn an_agents_once_json_watch_returns_the_first_run_of_the_flow_it_triggers() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);

    // An action: started before the flow, ended by its first run.
    let watch = Watching::start(
        &root,
        &["watch", "action", "planning.add_todo", "--once", "--json"],
    );
    let (todo, added_id) = add(&dev);
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    let found = only_match(&out);
    assert_eq!(found["kind"], "action", "{found}");
    assert_eq!(found["name"], "planning.add_todo", "{found}");
    assert_eq!(found["outcome"], "succeeded", "{found}");
    assert_eq!(found["requestId"], added_id.as_str(), "{found}");
    assert!(
        found["place"]
            .as_str()
            .is_some_and(|place| place.starts_with("domains/planning/actions/add_todo.jadpo:")),
        "{found}"
    );
    // Values in full, in development.
    assert_eq!(
        found["input"][0],
        format!("NewTodo {{ title: \"{TITLE}\" }}"),
        "{found}"
    );
    let output = found["output"].as_str().expect("its output");
    assert!(output.starts_with("TodoView {"), "{found}");
    assert!(output.contains(&todo), "{found}");
    assert!(output.contains("TodoStatus.open"), "{found}");
    let write = inside(&found, "write", "Todo.create");
    assert!(write["input"].is_array(), "{found}");
    assert!(write["ms"].is_u64(), "{found}");
    assert_eq!(found["events"][0], "TodoAdded", "{found}");

    // A route that failed, with `--failed`: the first success isn't one.
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "route",
            "POST /todos/{todo_id}/done",
            "--failed",
            "--once",
            "--json",
        ],
    );
    let done = dev.send("POST", &format!("/todos/{todo}/done"), &[], "");
    assert_eq!(done.status, 200, "{done:?}");
    let again = dev.send("POST", &format!("/todos/{todo}/done"), &[], "");
    assert_eq!(again.status, 409, "{again:?}");
    let again_id = again.header("x-request-id").expect("an id").to_string();
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    let failed = only_match(&out);
    assert_eq!(failed["kind"], "route", "{failed}");
    assert_eq!(failed["outcome"], "failed", "{failed}");
    assert_eq!(failed["code"], "todo_already_done", "{failed}");
    assert_eq!(failed["status"], 409, "{failed}");
    assert_eq!(failed["requestId"], again_id.as_str(), "{failed}");
    assert_eq!(failed["failure"]["name"], "TodoAlreadyDone", "{failed}");
    assert_eq!(
        failed["input"][0],
        format!("todo_id: \"{todo}\""),
        "{failed}"
    );
    let find = inside(&failed, "query", "find_todo");
    assert_eq!(find["rows"], 1, "{failed}");
    assert_eq!(find["input"][0], format!("\"{todo}\""), "{failed}");

    // A subscriber's run, with the query its action ran.
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "subscriber",
            "planning.read_added",
            "--once",
            "--json",
        ],
    );
    let (_, _) = add(&dev);
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    let heard = only_match(&out);
    assert_eq!(heard["kind"], "subscriber", "{heard}");
    assert_eq!(heard["name"], "planning.read_added", "{heard}");
    assert_eq!(heard["outcome"], "succeeded", "{heard}");
    assert_eq!(heard["event"], "TodoAdded", "{heard}");
    assert!(heard["traceId"].is_string(), "{heard}");
    assert!(
        heard["requestId"].is_string(),
        "the request that set it off: {heard}"
    );
    inside(&heard, "action", "planning.note_added");
    inside(&heard, "query", "find_todo");

    // A query, counted: one in each of two subscribers' runs.
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "query",
            "planning.find_todo",
            "--count",
            "2",
            "--json",
        ],
    );
    let (_, _) = add(&dev);
    let (_, _) = add(&dev);
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out.lines().count(), 2, "{out}");

    // A file, on screen: the step, its values, and the command to see the
    // whole request.
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "file",
            "domains/planning/actions/add_todo.jadpo",
            "--once",
        ],
    );
    let (_, added_id) = add(&dev);
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    assert!(err.contains("jadpo watch"), "the header: {err}");
    assert!(out.contains("action planning.add_todo  succeeded"), "{out}");
    assert!(
        out.contains(&format!("input     NewTodo {{ title: \"{TITLE}\" }}")),
        "{out}"
    );
    assert!(out.contains("write     Todo.create"), "{out}");
    assert!(out.contains("emitted   TodoAdded"), "{out}");
    assert!(
        out.contains(&format!("jadpo trace {}", &added_id[..8])),
        "{out}"
    );

    // Every kept run is readable by its owner alone.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root.join("build/dev/watched.jsonl"))
            .expect("kept")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_provider_operations_failed_calls_are_watched_with_what_was_sent() {
    let root =
        super::dev_provider_calls::desk("watched", "https://sandbox.acme-couriers.example", "");
    let dev = Dev::start_without_database(&root);
    let watch = Watching::start(
        &root,
        &[
            "watch",
            "call",
            "couriers.bookings.create",
            "--failed",
            "--once",
            "--json",
        ],
    );
    let booked = dev.send("POST", "/bookings", &[], r#"{"postcode": "N1 9GU"}"#);
    assert_eq!(booked.status, 201, "{booked:?}");
    let scripted = jadpo(
        &root,
        &["calls", "script", "couriers.bookings.create", "slot_taken"],
    );
    assert_eq!(scripted.code, 0, "{}{}", scripted.stdout, scripted.stderr);
    let gone = dev.send("POST", "/bookings", &[], r#"{"postcode": "N1 9GU"}"#);
    assert_eq!(gone.status, 409, "{gone:?}");
    let (code, out, err) = watch.finished();
    assert_eq!(code, 0, "{out}{err}");
    let found = only_match(&out);
    assert_eq!(found["kind"], "call", "{found}");
    assert_eq!(found["name"], "couriers.bookings.create", "{found}");
    assert_eq!(found["outcome"], "failed", "{found}");
    assert_eq!(found["code"], "slot_taken", "{found}");
    assert_eq!(found["source"], "scripted", "{found}");
    assert!(
        found["input"][0]
            .as_str()
            .is_some_and(|input| input.contains("\"N1 9GU\"")),
        "{found}"
    );
    assert_eq!(
        found["requestId"],
        gone.header("x-request-id").expect("an id"),
        "{found}"
    );
}
