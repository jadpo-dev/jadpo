//! `jadpo test new --from` and `--from-event` (area 17, "Capturing a
//! failing request as a test"; chunk E0c), against live PostgreSQL, on
//! `tests/fixtures/capture`: a todo list only each todo's owner sees,
//! whose todos may name who they are for, and whose done todos can't be
//! completed again.
//!
//! The page's example: a todo completed twice answers a conflict.
//! `jadpo dev` keeps the request whole, `jadpo test new --from` writes a
//! route test beside the route that replays it, with the user it ran as
//! and the todo it read as fixtures, made through their builders, and
//! asserting what was observed. The test passes as written and fails once
//! its assertion is changed to what should have happened. No personal
//! value (the user's email and name, whom the todo is for) reaches a file
//! it writes. `--from-event` writes the same from a production event,
//! without fixtures.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::http::{Dev, jadpo, tempdir, write};

const ANN: &str = "00000000-0000-4000-8000-0000000000a7";
/// Personal data no captured test may hold.
const EMAIL: &str = "ann.lovelace@example.com";
const NAME: &str = "Ann Lovelace";
const FOR_WHOM: &str = "agnes.hartley@example.org";
/// A title, which is no one's personal data, and is copied.
const TITLE: &str = "Buy oat milk";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/capture")
}

/// The fixture's files, by path, with the test `jadpo test new --from`
/// writes for the page's example and its fixtures, as it writes them: what
/// the compiled differential runs, so both executors replay a captured
/// request alike.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut out = walk(&fixture());
    out.extend(
        [
            (
                "domains/planning/fixtures/captured_user_1.jadpo",
                "use accounts/entities { User }\n\n/// Captured from req_0b1e by jadpo test new --from: the user it ran as.\nfixture captured_user_1() -> Principal.user {\n    var user: User = make.User {\n        subject: \"ann\"\n        active: true\n    }\n    return Principal.user(user)\n}\n",
            ),
            (
                "domains/planning/fixtures/captured_todo_1.jadpo",
                "use planning/entities { Todo }\n\n/// Captured from req_0b1e by jadpo test new --from: a todo it read.\nfixture captured_todo_1(user_1: Principal.user) -> Todo {\n    return make.Todo {\n        owner_id: user_1.id\n        title: \"Buy oat milk\"\n        done: true\n    }\n}\n",
            ),
            (
                "domains/planning/routes/todos.test.jadpo",
                "use planning/entities { Todo }\nuse planning/fixtures { captured_todo_1, captured_user_1 }\n\n/// Captured from req_0b1e by jadpo test new --from.\ntest \"POST /todos/{todo_id}/complete answers 409 todo_mutation_conflict\" {\n    clock: \"2026-10-12T09:14:03Z\"\n\n    var user_1: Principal.user = captured_user_1()\n    var todo_1: Todo = captured_todo_1(user_1)\n    var response: Response = request {\n        method: HttpMethod.post\n        path: \"/todos/{todo_id}/complete\"\n        params: {\n            todo_id: todo_1.id\n        }\n        as: user_1\n    }\n    // observed: 409 todo_mutation_conflict\n    assert response.status == 409\n    assert response.code == \"todo_mutation_conflict\"\n}\n",
            ),
        ]
        .map(|(path, text)| (path.to_string(), text.to_string())),
    );
    out.sort();
    out
}

fn walk(root: &Path) -> Vec<(String, String)> {
    fn at(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                at(root, &path, out);
            } else {
                out.push((
                    path.strip_prefix(root)
                        .expect("inside")
                        .to_string_lossy()
                        .replace('\\', "/"),
                    std::fs::read_to_string(&path).expect("text"),
                ));
            }
        }
    }
    let mut out = Vec::new();
    at(root, root, &mut out);
    out
}

/// The fixture, copied, migrated and recorded.
fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("captured");
    let root = dir.path().to_path_buf();
    for (path, text) in walk(&fixture()) {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

/// A user signing in as `subject`, written into the session's database.
fn user(url: &str, id: &str, subject: &str) {
    use jadpo_runtime::{Database, SqlValue};
    let database = jadpo_host_native::postgres(url).expect("the database");
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    runtime
        .block_on(database.query_once(
            "INSERT INTO \"user\" (id, subject, active, email, display_name) VALUES ($1::uuid, $2, true, $3, $4)",
            &[
                SqlValue::Text(id.to_string()),
                SqlValue::Text(subject.to_string()),
                SqlValue::Text(EMAIL.to_string()),
                SqlValue::Text(NAME.to_string()),
            ],
        ))
        .expect("it ran");
}

/// A bearer token for user `id`, from `jadpo dev token`.
fn bearer(root: &Path, url: &str, id: &str) -> String {
    let args: Vec<String> = ["dev", "token", id, "--url", url]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let printed = jadpo_cli::run(&args, &jadpo_term::Environment::empty().with_cwd(root));
    assert_eq!(printed.code, 0, "{}{}", printed.stdout, printed.stderr);
    format!("Bearer {}", printed.stdout.trim_end())
}

/// Waits up to 30 seconds for `ready`.
fn eventually(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every file under `root`'s `domains/`, as text.
fn sources(root: &Path) -> String {
    walk(&root.join("domains"))
        .into_iter()
        .map(|(path, text)| format!("// {path}\n{text}"))
        .collect()
}

fn output(done: &jadpo_cli::Output) -> String {
    format!("{}{}", done.stdout, done.stderr)
}

#[test]
fn a_captured_test_replays_the_request_and_fails_once_its_assertion_changes() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    user(dev.url(), ANN, "ann");
    let ann = bearer(&root, dev.url(), ANN);
    let headers = [("authorization", ann.as_str())];
    let added = dev.send(
        "POST",
        "/todos",
        &headers,
        &format!(r#"{{"title":"{TITLE}","notify":"{FOR_WHOM}"}}"#),
    );
    assert_eq!(added.status, 200, "{added:?}");
    let todo = added.json()["id"].as_str().expect("an id").to_string();
    let added_id = added.header("x-request-id").expect("an id").to_string();
    let done = dev.send("POST", &format!("/todos/{todo}/complete"), &headers, "");
    assert_eq!(done.status, 200, "{done:?}");
    let again = dev.send("POST", &format!("/todos/{todo}/complete"), &headers, "");
    assert_eq!(again.status, 409, "{again:?}");
    assert_eq!(again.json()["error"]["code"], "todo_mutation_conflict");
    let again_id = again.header("x-request-id").expect("an id").to_string();
    let kept = root.join("build/dev/requests.jsonl");
    eventually("the request is kept", || {
        std::fs::read_to_string(&kept).is_ok_and(|text| text.contains(&again_id))
    });
    // Kept whole, on this machine, for its owner alone.
    let held = std::fs::read_to_string(&kept).expect("kept");
    assert!(held.contains(FOR_WHOM), "the input is kept whole");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&kept).expect("kept").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Never logged.
    assert!(!dev.log().contains(FOR_WHOM), "{}", dev.log());

    // The page's example, by any start of its id.
    let short: String = again_id.chars().take(8).collect();
    let captured = jadpo(
        &root,
        &["test", "new", "--from", &short, "--url", dev.url()],
    );
    assert_eq!(captured.code, 0, "{}", output(&captured));
    assert!(
        captured
            .stdout
            .contains("Wrote domains/planning/routes/todos.test.jadpo"),
        "{}",
        output(&captured)
    );
    assert!(
        captured.stdout.contains("captured_todo_1.jadpo"),
        "{}",
        output(&captured)
    );
    let test_file = root.join("domains/planning/routes/todos.test.jadpo");
    let test = std::fs::read_to_string(&test_file).expect("the test");
    for expected in [
        &format!("/// Captured from {again_id} by jadpo test new --from."),
        "test \"POST /todos/{todo_id}/complete answers 409 todo_mutation_conflict\" {",
        "clock: \"",
        "var user_1: Principal.user = captured_user_1()",
        "var todo_1: Todo = captured_todo_1(user_1)",
        "method: HttpMethod.post",
        "path: \"/todos/{todo_id}/complete\"",
        "todo_id: todo_1.id",
        "as: user_1",
        "// observed: 409 todo_mutation_conflict",
        "assert response.status == 409",
        "assert response.code == \"todo_mutation_conflict\"",
    ] {
        assert!(
            test.contains(expected),
            "{expected}: {test}\n{}\n{}",
            sources(&root),
            std::fs::read_to_string(&kept).unwrap_or_default()
        );
    }
    let todo_fixture =
        std::fs::read_to_string(root.join("domains/planning/fixtures/captured_todo_1.jadpo"))
            .expect("the todo's fixture");
    for expected in [
        "fixture captured_todo_1(user_1: Principal.user) -> Todo {",
        "make.Todo {",
        "owner_id: user_1.id",
        &format!("title: \"{TITLE}\""),
        "done: true",
    ] {
        assert!(
            todo_fixture.contains(expected),
            "{expected}: {todo_fixture}"
        );
    }
    let user_fixture =
        std::fs::read_to_string(root.join("domains/planning/fixtures/captured_user_1.jadpo"))
            .expect("the user's fixture");
    for expected in [
        "fixture captured_user_1() -> Principal.user {",
        "make.User {",
        "subject: \"ann\"",
        "active: true",
        "return Principal.user(user)",
    ] {
        assert!(
            user_fixture.contains(expected),
            "{expected}: {user_fixture}\n{}",
            output(&captured)
        );
    }

    // The request that added it: its input, whom it is for replaced.
    let captured_add = jadpo(
        &root,
        &[
            "test",
            "new",
            "--from",
            &added_id,
            "--json",
            "--url",
            dev.url(),
        ],
    );
    assert_eq!(captured_add.code, 0, "{}", output(&captured_add));
    let data: serde_json::Value = serde_json::from_str(&captured_add.stdout).expect("json");
    let personal = data["data"]["personal"].as_array().expect("a list");
    assert!(
        personal.contains(&serde_json::json!("NewTodo.notify")),
        "{data}"
    );
    assert!(
        personal.contains(&serde_json::json!("User.email")),
        "{data}"
    );
    let test = std::fs::read_to_string(&test_file).expect("the test");
    assert!(test.contains("input: NewTodo {"), "{test}");
    assert!(test.contains(&format!("title: \"{TITLE}\"")), "{test}");
    assert!(test.contains("assert response.status == 200"), "{test}");
    assert!(test.contains("assert response.code == none"), "{test}");

    // No personal value reaches a file it wrote.
    let written = sources(&root);
    for personal in [EMAIL, NAME, FOR_WHOM] {
        assert!(
            !written.contains(personal),
            "{personal} was copied: {written}"
        );
    }
    drop(dev);

    // It replays what was observed, on its own database.
    let ran = jadpo(&root, &["test", "domains/planning/routes/todos.test.jadpo"]);
    assert_eq!(ran.code, 0, "{}", output(&ran));
    // Changed to what should happen, it fails until the code is fixed.
    let changed = std::fs::read_to_string(&test_file)
        .expect("the test")
        .replacen(
            "assert response.status == 409",
            "assert response.status == 200",
            1,
        );
    std::fs::write(&test_file, changed).expect("changed");
    let ran = jadpo(&root, &["test", "domains/planning/routes/todos.test.jadpo"]);
    assert_eq!(ran.code, 1, "{}", output(&ran));
    assert!(
        output(&ran).contains("answers 409 todo_mutation_conflict"),
        "{}",
        output(&ran)
    );
}

#[test]
fn a_production_event_is_captured_without_fixtures() {
    let dir = tempdir::Dir::new("captured-event");
    let root = dir.path().to_path_buf();
    for (path, text) in walk(&fixture()) {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    write(
        &root,
        "event.json",
        "2026-11-30T09:14:03Z worker: {\"event\":\"failure.rejected\",\"build\":\"b_9a1f03c6d2e4\",\"commit\":\"8d113e6\",\"modified\":false,\"code\":\"todo_mutation_conflict\",\"kind\":\"conflict\",\"site\":\"domains/planning/actions/complete_todo.jadpo:9\",\"trace\":[\"action complete_todo\",\"route POST /todos/{todo_id}/complete\"],\"request_id\":\"req_0c2f9a7e\",\"internal\":{}}\n",
    );
    let captured = jadpo(&root, &["test", "new", "--from-event", "event.json"]);
    assert_eq!(captured.code, 0, "{}", output(&captured));
    assert!(
        captured.stdout.contains("an event keeps no records"),
        "{}",
        output(&captured)
    );
    let test = std::fs::read_to_string(root.join("domains/planning/routes/todos.test.jadpo"))
        .expect("the test");
    for expected in [
        "/// Captured from req_0c2f9a7e by jadpo test new --from-event.",
        "// A production event keeps no records",
        "path: \"/todos/{todo_id}/complete\"",
        "// The event doesn't say who called",
        "// observed: 409 todo_mutation_conflict, raised at domains/planning/actions/complete_todo.jadpo:9",
        "assert response.status == 409",
        "assert response.code == \"todo_mutation_conflict\"",
    ] {
        assert!(test.contains(expected), "{expected}: {test}");
    }
    assert!(
        !root.join("domains/planning/fixtures").exists(),
        "no fixtures"
    );
}

#[test]
fn what_test_new_refuses() {
    let dir = tempdir::Dir::new("captured-refused");
    let root = dir.path().to_path_buf();
    for (path, text) in walk(&fixture()) {
        write(&root, &path, &text);
    }
    let refused = |args: &[&str], said: &str| {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 2, "{args:?}: {}", output(&done));
        assert!(
            output(&done).contains("cli.test_arguments"),
            "{}",
            output(&done)
        );
        assert!(output(&done).contains(said), "{said}: {}", output(&done));
    };
    refused(&["test", "new"], "needs `--from` or `--from-event`");
    refused(
        &[
            "test",
            "new",
            "--from",
            "req_1",
            "--from-event",
            "event.json",
        ],
        "can't both be given",
    );
    refused(
        &["test", "new", "--from", "req_ffffffff"],
        "No request `req_ffffffff` is kept",
    );
    refused(
        &["test", "new", "--from-event", "missing.json"],
        "`missing.json` can't be read",
    );
    write(&root, "other.json", "{\"event\":\"runtime.started\"}\n");
    refused(
        &["test", "new", "--from-event", "other.json"],
        "holds no event of a route's failure",
    );
    refused(
        &["test", "--from", "req_1"],
        "`--from` goes with `jadpo test new`",
    );
}

/// A request's provider calls become `fakes:` giving the answers it
/// received: a booking the fake generated, and the `slot_taken` scripted
/// for the next one, which the action maps to its own failure. The desk
/// has no tables, so nothing here needs a database.
#[test]
fn a_requests_provider_calls_become_fakes() {
    let root = crate::dev_provider_calls::desk(
        "captured-fakes",
        "https://sandbox.acme-couriers.example",
        "",
    );
    let dev = Dev::start_without_database(&root);
    let book = || dev.send("POST", "/bookings", &[], r#"{"postcode": "N1 9GU"}"#);
    let booked = book();
    assert_eq!(booked.status, 201, "{booked:?}");
    let booked_id = booked.header("x-request-id").expect("an id").to_string();
    let scripted = jadpo(
        &root,
        &["calls", "script", "couriers.bookings.create", "slot_taken"],
    );
    assert_eq!(scripted.code, 0, "{}", output(&scripted));
    let gone = book();
    assert_eq!(gone.status, 409, "{gone:?}");
    let gone_id = gone.header("x-request-id").expect("an id").to_string();
    let kept = root.join("build/dev/requests.jsonl");
    eventually("both are kept", || {
        std::fs::read_to_string(&kept).is_ok_and(|text| text.contains(&gone_id))
    });
    for id in [&booked_id, &gone_id] {
        let captured = jadpo(&root, &["test", "new", "--from", id]);
        assert_eq!(captured.code, 0, "{}", output(&captured));
        assert!(
            captured.stdout.contains("couriers.bookings.create"),
            "{}",
            output(&captured)
        );
    }
    drop(dev);
    let test = std::fs::read_to_string(root.join("domains/shipping/routes/bookings.test.jadpo"))
        .expect("the test");
    for expected in [
        "use shared/providers/acme_couriers",
        "AcmeCouriers.Booking {",
        "id: \"example\"",
        "couriers.bookings.create: [slot_taken]",
        "input: BookingForm {",
        "postcode: \"N1 9GU\"",
        "assert response.status == 201",
        "assert response.status == 409",
        "assert response.code == \"slot_gone\"",
    ] {
        assert!(test.contains(expected), "{expected}: {test}");
    }
    let ran = jadpo(
        &root,
        &["test", "domains/shipping/routes/bookings.test.jadpo"],
    );
    assert_eq!(ran.code, 0, "{}", output(&ran));
}
