//! The D1 driver (area 5, "Actions on D1"; chunks Q20, Q20b and Q20c):
//! the golden todo with its `main` store on D1, its migrations written for
//! SQLite, and its tests, its routes', an action's that writes twice and
//! its schedule's, whose events are delivered on D1, run on workerd's
//! local D1, by the interpreter and inside a Worker
//! under workerd; and `jadpo migrate` reaching D1 on Cloudflare through a
//! stand-in for Cloudflare's API.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

use crate::support;

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut output = run(&args, &Environment::empty().with_cwd(cwd));
    output.stdout = support::without_run_time(&output.stdout);
    output
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if ![".jadpo", "node_modules"].contains(&entry.file_name().to_string_lossy().as_ref()) {
                copy_folder(&path, &target);
            }
        } else {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// The golden todo's reads and single writes, each through its route as
/// its owner: a todo added, edited, read, listed and listed as its
/// owner's.
pub(crate) const READS_AND_SINGLE_WRITES: &str = r#"use todo/entities { User }
use todo/types { CreateTodo, ListTodos, PatchTodo }
use todo/fixtures { alice }

test "a todo is added, edited, read and listed on D1" {
    clock: "2026-01-15T12:00:00Z"
    var owner: User = alice()
    var added: Response = request {
        method: HttpMethod.post
        path: "/todos"
        input: CreateTodo {
            title: "Buy milk"
            due_at: "2026-02-01T00:00:00Z"
        }
        as: Principal.user(owner)
    }
    assert added.status == 201
    match added.output {
        none -> {}
        some(item) -> {
            var edited: Response = request {
                method: HttpMethod.patch
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                input: PatchTodo {
                    title: "Buy oat milk"
                    due_at: none
                }
                as: Principal.user(owner)
            }
            assert edited.status == 200
            var read: Response = request {
                method: HttpMethod.get
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                as: Principal.user(owner)
            }
            assert read.status == 200
            match read.output {
                none -> {}
                some(found) -> {
                    assert found.title == "Buy oat milk"
                }
            }
        }
    }
    var listed: Response = request {
        method: HttpMethod.get
        path: "/todos"
        input: ListTodos {}
        as: Principal.user(owner)
    }
    assert listed.status == 200
    var theirs: Response = request {
        method: HttpMethod.get
        path: "/users/{user_id}/todos"
        params: {
            user_id: owner.id
        }
        as: Principal.user(owner)
    }
    assert theirs.status == 200
}
"#;

/// An action that writes twice, beside the golden todo's actions: both
/// todos renamed in one batch, or neither.
const RENAME_BOTH: &str = r#"use todo/entities { Todo, TodoNotFound }
use todo/types { TodoTitle }

action rename_both(first: Todo.id, second: Todo.id, title: TodoTitle) fails TodoNotFound -> Unit {
    var one: Todo = attempt Todo.get(first)
    var two: Todo = attempt Todo.get(second)
    Todo.update(one) {
        set: {
            title: title
        }
    }
    Todo.update(two) {
        set: {
            title: title
        }
    }
}
"#;

/// [`RENAME_BOTH`] on D1: its two writes commit together.
const TWO_WRITES_ON_D1: &str = r#"use todo/entities { Todo, User }
use todo/types { CreateTodo, TodoView }
use todo/actions { add_todo }
use todo/fixtures { alice }

test "an action's two writes commit together on D1" {
    clock: "2026-01-15T12:00:00Z"
    var owner: User = alice()
    var first: TodoView = attempt add_todo(
        CreateTodo {
            title: "Buy milk"
        },
        Principal.user(owner)
    )
    var second: TodoView = attempt add_todo(
        CreateTodo {
            title: "Post a letter"
        },
        Principal.user(owner)
    )
    attempt rename_both(first.id, second.id, "Errands")
    var one: Todo = attempt Todo.get(first.id)
    var two: Todo = attempt Todo.get(second.id)
    assert one.title == "Errands"
    assert two.title == "Errands"
}
"#;

/// A todo added again with the key it was added with, answered as the
/// first time, on D1, beside [`READS_AND_SINGLE_WRITES`].
pub(crate) const RESENT_ON_D1: &str = r#"
test "a todo sent again with its key is added once on D1" {
    clock: "2026-01-15T12:00:00Z"
    var owner: User = alice()
    var first: Response = request {
        method: HttpMethod.post
        path: "/todos"
        idempotency_key: "milk-1"
        input: CreateTodo {
            title: "Buy milk"
        }
        as: Principal.user(owner)
    }
    var resent: Response = request {
        method: HttpMethod.post
        path: "/todos"
        idempotency_key: "milk-1"
        input: CreateTodo {
            title: "Buy milk"
        }
        as: Principal.user(owner)
    }
    assert first.status == 201
    assert resent.status == 201
    assert resent.output == first.output
}
"#;

/// The golden todo's schedule run on D1 (chunk Q20c): an overdue todo's
/// reminder queued by `overdue_reminders`, prepared by `prepare_delivery`
/// and sent through the faked `reminder_mail` by `send_reminder`, each
/// delivery made on the local D1 between the test's steps.
const REMINDED_ON_D1: &str = r#"use app { reminder_mail }
use todo/entities { Todo, User }
use todo/types { CreateTodo, TodoView }
use todo/actions { add_todo }
use todo/fixtures { alice }
use shared/providers/reminder_mail

test "an overdue todo's reminder is queued, prepared and sent on D1" {
    clock: "2026-01-15T12:00:00Z"
    fakes: {
        reminder_mail.messages.send: [
            ReminderMail.Receipt {
                message_id: "message-1"
                accepted_at: "2026-01-15T13:00:00Z"
            }
        ]
    }

    var owner: User = alice()
    var added: TodoView = attempt add_todo(
        CreateTodo {
            title: "Buy milk"
            due_at: "2026-01-15T12:30:00Z"
        },
        Principal.user(owner)
    )
    clock.advance(1h)
    overdue_reminders.run()
    var sent: List<ReminderMail.SendReminder> = reminder_mail.messages.send.requests
    assert list.count(sent) == 1
    assert list.map(sent, message -> message.to) == ["alice@example.test"]
    var reminded: Todo = attempt Todo.get(added.id)
    assert reminded.reminder_queued_at != none
    assert reminded.reminder_sent_at != none
}
"#;

/// The golden todo copied into `folder`, its `main` store on D1 and its
/// migrations written again for it, with [`READS_AND_SINGLE_WRITES`]
/// beside its routes and [`REMINDED_ON_D1`] beside its schedule.
pub(crate) fn golden_todo_on_d1(folder: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo");
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    copy_folder(&from, &root);
    for twin in ["typescript", "build", "database/migrations"] {
        let _ = fs::remove_dir_all(root.join(twin));
    }
    let app = fs::read_to_string(root.join("app.jadpo")).expect("app.jadpo");
    let on_d1 = app.replace(
        "            driver: Driver.postgres\n            url: config.database_url\n",
        "            driver: Driver.d1\n",
    );
    assert_ne!(app, on_d1, "the golden todo's `main` is on PostgreSQL");
    fs::write(root.join("app.jadpo"), on_d1).expect("app.jadpo");
    // Its settings without the address no connection reads now.
    let config = fs::read_to_string(root.join("config.jadpo")).expect("config.jadpo");
    let without: Vec<&str> = config
        .lines()
        .filter(|line| !line.trim_start().starts_with("database_url:"))
        .collect();
    fs::write(root.join("config.jadpo"), without.join("\n") + "\n").expect("config.jadpo");
    fs::write(
        root.join("domains/todo/routes/todos.test.jadpo"),
        format!("{READS_AND_SINGLE_WRITES}{RESENT_ON_D1}"),
    )
    .expect("a test");
    fs::write(
        root.join("domains/todo/actions/rename_both.jadpo"),
        RENAME_BOTH,
    )
    .expect("an action");
    fs::write(
        root.join("domains/todo/actions/rename_both.test.jadpo"),
        TWO_WRITES_ON_D1,
    )
    .expect("a test");
    fs::write(
        root.join("domains/todo/schedules/overdue_reminders.test.jadpo"),
        REMINDED_ON_D1,
    )
    .expect("a test");
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

/// The one migration's folder.
fn migration(root: &Path) -> PathBuf {
    let folder = root.join("database/migrations");
    let mut found: Vec<PathBuf> = fs::read_dir(&folder)
        .expect("migrations")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    found.sort();
    found.pop().expect("a migration")
}

#[test]
fn a_d1_store_s_migration_is_written_for_sqlite() {
    let root = golden_todo_on_d1("d1-migration");
    let folder = migration(&root);
    assert!(
        !folder.join("postgres.sql").exists(),
        "a project whose stores are all on D1 has no PostgreSQL to migrate"
    );
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    // Each entity's table whole, with its row version.
    assert!(
        sql.contains(
            "CREATE TABLE \"todo\" (\n    \"id\" TEXT NOT NULL,\n    \"owner_id\" TEXT NOT NULL,"
        ),
        "{sql}"
    );
    assert!(
        sql.contains("\"jadpo_version\" INTEGER NOT NULL DEFAULT 1,\n    CONSTRAINT \"todo_pkey\" PRIMARY KEY (\"id\")"),
        "{sql}"
    );
    assert!(
        sql.contains("CONSTRAINT \"todo_owner_id_fkey\" FOREIGN KEY (\"owner_id\") REFERENCES \"user\" (\"id\") ON DELETE RESTRICT"),
        "{sql}"
    );
    // The runtime's own tables keep no row version.
    let sessions = sql
        .split("CREATE TABLE \"jadpo_sessions\"")
        .nth(1)
        .and_then(|rest| rest.split(");").next())
        .expect("the sessions' table");
    assert!(!sessions.contains("jadpo_version"), "{sessions}");
    // Checked, the project needs nothing more.
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
}

#[test]
fn the_golden_todo_s_tests_pass_on_the_local_d1() {
    let root = golden_todo_on_d1("d1-interpreted");
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(!tested.stdout.contains("failed"), "{}", tested.stdout);
}

/// A stand-in for Cloudflare's API on this machine: it lists one account
/// and runs each statement posted to database `db-1`'s `raw` endpoint on
/// the local D1, answering as Cloudflare documents it, but only for the
/// token `jadpo-test-token`. It keeps each request's method and path.
struct Cloudflare {
    port: u16,
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

/// The token the stand-in takes, never a real one.
const TOKEN: &str = "jadpo-test-token";

fn http(stream: &mut std::net::TcpStream) -> Option<(String, String, String)> {
    use std::io::{BufRead, BufReader, Read};
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut start = String::new();
    reader.read_line(&mut start).ok()?;
    let mut length = 0;
    let mut authorization = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap_or(0),
                "authorization" => authorization = value.trim().to_string(),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let mut words = start.split_whitespace();
    let line = format!("{} {}", words.next()?, words.next()?);
    Some((line, authorization, String::from_utf8(body).ok()?))
}

/// Posts `body` to the local D1 at `url`, giving its answer.
pub(super) fn local_d1(url: &str, body: &str) -> String {
    use std::io::{Read, Write};
    let rest = url.trim_start_matches("http://");
    let (host, path) = rest.split_once('/').expect("a path");
    let mut stream = std::net::TcpStream::connect(host).expect("the local D1");
    write!(
        stream,
        "POST /{path}/query?resultsFormat=ROWS_AND_COLUMNS HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("a request");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    answer
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default()
}

impl Cloudflare {
    fn start(database: String) -> Cloudflare {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some((line, authorization, body)) = http(&mut stream) else {
                    continue;
                };
                kept.lock().expect("the requests").push(line.clone());
                let (status, answer) = if authorization != format!("Bearer {TOKEN}") {
                    (
                        401,
                        serde_json::json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error"}], "messages": [], "result": null}),
                    )
                } else if line == "GET /client/v4/accounts" {
                    (
                        200,
                        serde_json::json!({"success": true, "errors": [], "messages": [], "result": [{"id": "acc-1", "name": "Jadpo test"}]}),
                    )
                } else if line == "POST /client/v4/accounts/acc-1/d1/database/db-1/raw" {
                    let posted: serde_json::Value =
                        serde_json::from_str(&body).expect("a JSON body");
                    let sql = posted["sql"].as_str().unwrap_or_default();
                    let params = posted
                        .get("params")
                        .cloned()
                        .unwrap_or(serde_json::json!([]));
                    // Several statements in one text run as one batch.
                    let statements = jadpo_std::sqlite::split(sql);
                    let forwarded = if statements.len() > 1 {
                        serde_json::Value::Array(
                            statements
                                .iter()
                                .map(|sql| serde_json::json!({"sql": sql, "params": []}))
                                .collect(),
                        )
                    } else {
                        serde_json::json!({"sql": sql, "params": params})
                    };
                    let ran: serde_json::Value =
                        serde_json::from_str(&local_d1(&database, &forwarded.to_string()))
                            .unwrap_or(serde_json::Value::Null);
                    match ran.get("error").and_then(|e| e.as_str()) {
                        Some(error) => (
                            400,
                            serde_json::json!({"success": false, "errors": [{"code": 7500, "message": error}], "messages": [], "result": null}),
                        ),
                        None => (
                            200,
                            serde_json::json!({"success": true, "errors": [], "messages": [], "result": ran}),
                        ),
                    }
                } else {
                    (
                        404,
                        serde_json::json!({"success": false, "errors": [{"code": 7003, "message": "Could not route"}], "messages": [], "result": null}),
                    )
                };
                let body = answer.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Cloudflare { port, seen }
    }
}

fn remote(cwd: &Path, args: &[&str], cloudflare: &Cloudflare, token: &str) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let environment = Environment::empty()
        .with_cwd(cwd)
        .with_var("CLOUDFLARE_API_TOKEN", token)
        .with_var("JADPO_D1_MAIN", "db-1")
        .with_var(
            "CLOUDFLARE_API_BASE_URL",
            &format!("http://127.0.0.1:{}/client/v4", cloudflare.port),
        );
    run(&args, &environment)
}

#[test]
fn migrate_apply_remote_reaches_d1_through_cloudflare_s_api() {
    let root = golden_todo_on_d1("d1-remote");
    let local = jadpo_test::local_d1::LocalD1::start(None).unwrap_or_else(|why| panic!("{why}"));
    let cloudflare = Cloudflare::start(local.url("remote"));
    let applied = remote(&root, &["migrate", "apply", "--remote"], &cloudflare, TOKEN);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    assert!(
        applied
            .stdout
            .contains("Applied 1 migration to `main` on Cloudflare"),
        "{}",
        applied.stdout
    );
    let status = remote(
        &root,
        &["migrate", "status", "--remote"],
        &cloudflare,
        TOKEN,
    );
    assert_eq!(status.code, 0, "{}{}", status.stdout, status.stderr);
    assert!(
        status
            .stdout
            .contains("`main` on Cloudflare: 1 applied, 0 pending"),
        "{}",
        status.stdout
    );
    // The account the token reaches was asked for once a run, and every
    // statement went to the database's `raw` endpoint.
    let seen = cloudflare.seen.lock().expect("the requests").clone();
    assert!(
        seen.contains(&"GET /client/v4/accounts".to_string()),
        "{seen:?}"
    );
    assert!(
        seen.iter().all(|line| line == "GET /client/v4/accounts"
            || line == "POST /client/v4/accounts/acc-1/d1/database/db-1/raw"),
        "{seen:?}"
    );
    // A token Cloudflare refuses is said to be refused, and never shown.
    let refused = remote(
        &root,
        &["migrate", "status", "--remote"],
        &cloudflare,
        "a-wrong-token",
    );
    assert_ne!(refused.code, 0);
    let said = format!("{}{}", refused.stdout, refused.stderr);
    assert!(said.contains("Authentication error"), "{said}");
    assert!(!said.contains("a-wrong-token"), "{said}");
}

/// A note whose `id` its phone made (area 5, "Ids the client makes";
/// chunk F2), its `main` store on D1: created with the id it gives,
/// changed by that id, a second create with it refused by the table's
/// primary key as the create's own conflict, and an id from two days
/// ahead or of version 4 refused with that conflict too.
const SUPPLIED_ID: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/types/note_body.jadpo",
        "type NoteBody = Text {\n    min_length: 1\n    max_length: 2000\n}\n",
    ),
    (
        "domains/notes/entities/note.jadpo",
        "use notes/types { NoteBody }\n\n/// A note, made on a phone that may be offline.\nentity Note {\n    id: Uuid {\n        supplied: true\n    }\n    body: NoteBody\n}\n",
    ),
    (
        "domains/notes/failures/note_id_taken.jadpo",
        "type NoteIdTaken = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/notes/types/new_note.jadpo",
        "use notes/entities { Note }\n\n/// A note as the phone made it, with its id.\ntype NewNote = Input {\n    pick: [Note.id, Note.body]\n}\n",
    ),
    (
        "domains/notes/actions/save_note.jadpo",
        "use notes/entities { Note }\nuse notes/types { NewNote }\nuse notes/failures { NoteIdTaken }\n\naction save_note(note: NewNote) fails NoteIdTaken -> Note {\n    return attempt Note.create {\n        set: {\n            id: note.id\n            body: note.body\n        }\n        conflict: {\n            Note.id: NoteIdTaken\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/actions/edit_note.jadpo",
        "use notes/entities { Note, NoteNotFound }\n\naction edit_note(note_id: Note.id, body: Note.body) fails NoteNotFound -> Note {\n    return attempt Note.update(note_id) {\n        set: {\n            body: body\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/actions/save_note.test.jadpo",
        "use notes/entities { Note }\nuse notes/types { NewNote }\nuse notes/failures { NoteIdTaken }\nuse notes/actions { edit_note }\n\ntest \"a note keeps the id its phone made on D1\" {\n    clock: \"2026-12-12T12:00:00Z\"\n    var saved: Note = attempt save_note(NewNote {\n        id: \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Buy milk\"\n    })\n    var edited: Note = attempt edit_note(saved.id, \"Buy oat milk\")\n    assert edited.id == \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n    assert edited.body == \"Buy oat milk\"\n    assert save_note(NewNote {\n        id: \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Buy milk\"\n    }) fails NoteIdTaken\n    assert save_note(NewNote {\n        id: \"01a2746c-8a00-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Pay rent\"\n    }) fails NoteIdTaken\n    assert save_note(NewNote {\n        id: \"0b9a5f8e-3c1d-4e2f-8a7b-6c5d4e3f2a1b\"\n        body: \"Pay rent\"\n    }) fails NoteIdTaken\n}\n",
    ),
];

#[test]
fn a_supplied_id_is_created_changed_and_refused_again_on_the_local_d1() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("d1-supplied-id");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in SUPPLIED_ID {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("folders");
        fs::write(&file, text).expect("a file");
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("1 passed"), "{}", tested.stdout);
}

const ITEM: &str = "domains/shop/entities/item.jadpo";
const CODE_INT: &str = "entity Item {\n    id: Uuid\n    code: Int\n    note: Int?\n}\n";
const CODE_TEXT: &str = "entity Item {\n    id: Uuid\n    code: Text\n    note: Text?\n}\n";

/// The rows `sql` gives on the local D1 kept in `root`, each value as its
/// JSON.
fn on_local_d1(root: &Path, sql: &str) -> Vec<Vec<String>> {
    let local = jadpo_test::local_d1::LocalD1::start(Some(&root.join(".jadpo/d1")))
        .unwrap_or_else(|why| panic!("{why}"));
    let body = serde_json::json!({ "sql": sql, "params": [] }).to_string();
    let answer: serde_json::Value =
        serde_json::from_str(&local_d1(&local.url("main"), &body)).expect("an answer");
    let rows = answer[0]["results"]["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"))
        .clone();
    rows.iter()
        .map(|row| {
            row.as_array()
                .expect("a row")
                .iter()
                .map(|value| match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect()
        })
        .collect()
}

/// Changing a column's type on D1 (area 5, "Actions on D1"; chunk Q20d):
/// the field moves to a new column, which the backfill fills from the old
/// one, worked out in Jadpo since a D1 store runs no SQL form, and the
/// table is made again so the new column is required and the old one,
/// retired, isn't, every row kept with its version.
#[test]
fn a_column_whose_type_changes_is_filled_and_its_table_made_again_on_the_local_d1() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("d1-conversion");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("domains/shop/entities")).expect("folders");
    fs::write(
        root.join("app.jadpo"),
        "application {\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n",
    )
    .expect("app.jadpo");
    fs::write(root.join(ITEM), CODE_INT).expect("the entity");
    let ok = |out: Output| {
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
        out
    };
    ok(jadpo(&root, &["migrate", "new", "initial"]));
    ok(jadpo(&root, &["migrate", "apply"]));
    on_local_d1(
        &root,
        "INSERT INTO \"item\" (\"id\", \"code\", \"note\", \"jadpo_version\") VALUES ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e', 7, NULL, 1), ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2f', 42, 5, 3)",
    );
    fs::write(root.join(ITEM), CODE_TEXT).expect("the entity");
    ok(jadpo(&root, &["migrate", "new", "second"]));
    let name = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .find(|name| name.ends_with("_second"))
        .expect("the second migration");
    let folder = root.join("database/migrations").join(&name);
    fs::write(
        folder.join("changes.jadpo"),
        "migration {\n    Item.code: {\n        backfill: text.from(Item.code)\n    }\n    Item.note: {\n        backfill: none\n    }\n}\n",
    )
    .expect("the decisions");
    ok(jadpo(&root, &["migrate", "new"]));
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    for expected in [
        "ALTER TABLE \"item\" ADD COLUMN \"code__2\" TEXT;\n",
        "-- fill Item.code in Jadpo: each row read",
        "SELECT \"id\", \"jadpo_version\", \"code\" FROM \"item\" ORDER BY \"id\";\n",
        "UPDATE \"item\" SET \"code__2\" = ?2, \"jadpo_version\" = \"jadpo_version\" + 1 WHERE \"id\" = ?1;\n",
        "PRAGMA defer_foreign_keys = on;\n",
        "\"code\" INTEGER,\n",
        "\"code__2\" TEXT NOT NULL,\n",
        "ALTER TABLE \"item__new\" RENAME TO \"item\";\n",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    ok(jadpo(&root, &["records", "update"]));
    ok(jadpo(&root, &["check"]));
    ok(jadpo(&root, &["migrate", "apply"]));
    assert_eq!(
        on_local_d1(
            &root,
            "SELECT \"code\", \"code__2\", \"note\", \"note__2\", \"jadpo_version\" FROM \"item\" ORDER BY \"code\""
        ),
        [
            ["7", "7", "null", "null", "2"],
            ["42", "42", "5", "null", "4"]
        ]
    );
    let made = on_local_d1(
        &root,
        "SELECT \"sql\" FROM sqlite_master WHERE \"name\" = 'item'",
    );
    let made = &made[0][0];
    assert!(made.contains("\"code\" INTEGER,\n"), "{made}");
    assert!(made.contains("\"code__2\" TEXT NOT NULL,\n"), "{made}");
}

/// `jadpo <args>` as the operator `sam` at `at`, seconds since 1970, as a
/// terminal with colour off shows it, bold taken out.
fn operating(root: &Path, at: i64, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", &at.to_string())
        .with_var("USER", "sam")
        .with_terminals(true, true, true)
        .with_var("TERM", "xterm-256color")
        .with_var("NO_COLOR", "1");
    let mut output = run(&args, &env.with_cwd(root));
    output.stdout = output.stdout.replace("\x1b[1m", "").replace("\x1b[0m", "");
    output.stderr = output.stderr.replace("\x1b[1m", "").replace("\x1b[0m", "");
    output
}

/// `jadpo deliveries` on a D1 store (area 5, "Actions on D1"; area 14,
/// "Operator commands"; chunk Q20d): its failed deliveries are listed
/// from the local D1, and retried and dismissed there, each only from the
/// state it applies to and logged with who did it, as role `d1`, since D1
/// has no roles.
#[test]
fn a_d1_store_s_deliveries_are_listed_retried_and_dismissed_on_the_local_d1() {
    let root = golden_todo_on_d1("d1-deliveries");
    let applied = jadpo(&root, &["migrate", "apply"]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    // Two of `ReminderPrepared`'s deliveries to `send_reminder` that
    // failed, the second tried last.
    on_local_d1(
        &root,
        "INSERT INTO \"jadpo_outbox\" (\"id\", \"event\", \"payload\", \"emitted_at\", \"encoding\", \"depth\") VALUES ('01a26996-7dc0-7c1a-9d2e-0000000000e1', 'event todo.ReminderPrepared', '{}', '2026-01-15T12:00:00.000Z', 1, 0), ('01a26996-7dc0-7c1a-9d2e-0000000000e2', 'event todo.ReminderPrepared', '{}', '2026-01-15T12:01:00.000Z', 1, 0)",
    );
    on_local_d1(
        &root,
        "INSERT INTO \"jadpo_deliveries\" (\"id\", \"outbox_id\", \"subscriber\", \"status\", \"attempts\", \"last_failure\", \"last_tried_at\") VALUES ('01a26996-7dc0-7c1a-9d2e-00000000d001', '01a26996-7dc0-7c1a-9d2e-0000000000e1', 'subscriber todo.send_reminder', 'failed', 5, '{\"code\":\"mail_down\",\"kind\":\"failure\"}', '2026-01-15T12:30:00.000Z'), ('01a26996-7dc0-7c1a-9d2e-00000000d002', '01a26996-7dc0-7c1a-9d2e-0000000000e2', 'subscriber todo.send_reminder', 'failed', 5, '{\"code\":\"mail_down\",\"kind\":\"failure\"}', '2026-01-15T12:31:00.000Z')",
    );
    // 2026-01-15T13:00:00Z.
    let one = 1_768_482_000;
    let listed = operating(&root, one, &["deliveries"]);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    for line in [
        "0000d002  ReminderPrepared → send_reminder  ✗ failed  12:31:00 · mail_down\n",
        "0000d001  ReminderPrepared → send_reminder  ✗ failed  12:30:00 · mail_down\n",
        "✗ 2 failed\n",
    ] {
        assert!(listed.stdout.contains(line), "{line}\n{}", listed.stdout);
    }

    let retried = operating(&root, one + 60, &["deliveries", "retry", "0000d001"]);
    assert_eq!(retried.code, 0, "{}{}", retried.stdout, retried.stderr);
    assert_eq!(
        retried.stdout,
        "✓ Queued `0000d001` for retry: the app's next tick sends `ReminderPrepared` to `send_reminder` again, with a fresh retry budget\n    logged  sam · role d1\n"
    );
    let again = operating(&root, one + 70, &["deliveries", "retry", "0000d001"]);
    assert_eq!(again.code, 1, "{}{}", again.stdout, again.stderr);
    assert!(
        again
            .stderr
            .contains("✗ error  `0000d001` hasn't failed, so there is nothing to retry\n"),
        "{}",
        again.stderr
    );
    let dismissed = operating(&root, one + 120, &["deliveries", "dismiss", "0000d002"]);
    assert_eq!(
        dismissed.code, 0,
        "{}{}",
        dismissed.stdout, dismissed.stderr
    );
    assert_eq!(
        dismissed.stdout,
        "✓ Dismissed `0000d002`: `send_reminder` won't receive `ReminderPrepared`\n    logged  sam · role d1\n"
    );
    let set_aside = operating(&root, one + 130, &["deliveries", "--state", "dismissed"]);
    assert!(
        set_aside
            .stdout
            .contains("0000d002  ReminderPrepared → send_reminder  – dismissed  13:02:00 · sam\n"),
        "{}",
        set_aside.stdout
    );

    // Each moved from the state it was in, the retried one with a fresh
    // budget, and each change logged.
    assert_eq!(
        on_local_d1(
            &root,
            "SELECT \"status\", \"attempts\", \"retried_at\", \"next_attempt_at\" FROM \"jadpo_deliveries\" ORDER BY \"id\""
        ),
        [
            [
                "pending",
                "0",
                "2026-01-15T13:01:00.000Z",
                "2026-01-15T13:01:00.000Z"
            ],
            ["dismissed", "5", "null", "null"],
        ]
    );
    assert_eq!(
        on_local_d1(
            &root,
            "SELECT \"action\", \"kind\", \"target\", \"event\", \"was\", \"operator\", \"role\" FROM \"jadpo_operator_actions\" ORDER BY \"acted_at\""
        ),
        [
            [
                "retry",
                "delivery",
                "subscriber todo.send_reminder",
                "event todo.ReminderPrepared",
                "failed",
                "sam",
                "d1"
            ],
            [
                "dismiss",
                "delivery",
                "subscriber todo.send_reminder",
                "event todo.ReminderPrepared",
                "failed",
                "sam",
                "d1"
            ],
        ]
    );
}

const D1_APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n";

/// A project in `folder` with `files`, its `main` store on D1.
fn d1_project(folder: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    for (path, text) in [("app.jadpo", D1_APP)].iter().chain(files) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("folders");
        fs::write(&file, text).expect("a file");
    }
    root
}

/// The folder of the migration whose name ends with `_<purpose>`.
fn named_migration(root: &Path, purpose: &str) -> PathBuf {
    let name = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .find(|name| name.ends_with(&format!("_{purpose}")))
        .expect("the migration");
    root.join("database/migrations").join(name)
}

fn succeeded(out: Output) -> Output {
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    out
}

const SIZE: &str = "domains/shop/types/size.jadpo";
const SIZE_UP_TO_10: &str = "type Size = Int {\n    min: 0\n    max: 10\n}\n";
const SIZE_UP_TO_5: &str = "type Size = Int {\n    min: 0\n    max: 5\n}\n";
const SIZED_ITEM: &str =
    "use shop/types { Size }\n\nentity Item {\n    id: Uuid\n    size: Size\n}\n";

/// A refit on D1 (area 5, "Changing what a field allows"; chunk Q20e): an
/// `Int` field's `max:` lowered, and the rows above it given the
/// backfill's value, each checked in Jadpo with the field's rules now and
/// written in the migration's batch at the version it was read at; a row
/// the field still allows is never touched.
#[test]
fn a_refit_lowers_an_int_s_max_and_replaces_the_rows_above_it_on_the_local_d1() {
    let root = d1_project(
        "d1-refit",
        &[
            (SIZE, SIZE_UP_TO_10),
            ("domains/shop/entities/item.jadpo", SIZED_ITEM),
        ],
    );
    succeeded(jadpo(&root, &["migrate", "new", "initial"]));
    succeeded(jadpo(&root, &["migrate", "apply"]));
    on_local_d1(
        &root,
        "INSERT INTO \"item\" (\"id\", \"size\", \"jadpo_version\") VALUES ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d21', 3, 1), ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d22', 8, 2), ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d23', 10, 1)",
    );
    fs::write(root.join(SIZE), SIZE_UP_TO_5).expect("the type");
    let asked = jadpo(&root, &["migrate", "new", "smaller"]);
    assert!(
        !format!("{}{}", asked.stdout, asked.stderr).contains("isn't built"),
        "{}{}",
        asked.stdout,
        asked.stderr
    );
    let folder = named_migration(&root, "smaller");
    fs::write(
        folder.join("changes.jadpo"),
        "migration {\n    Item.size: {\n        backfill: 5\n    }\n}\n",
    )
    .expect("the decision");
    succeeded(jadpo(&root, &["migrate", "new"]));
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    for expected in [
        "-- fill Item.size rewritten in Jadpo: each stored value read with its row version and checked with the field's rules now",
        "SELECT \"id\", \"jadpo_version\", \"size\" FROM \"item\" WHERE \"size\" IS NOT NULL ORDER BY \"id\";\n",
        "UPDATE \"item\" SET \"size\" = ?2, \"jadpo_version\" = \"jadpo_version\" + 1 WHERE \"id\" = ?1",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    succeeded(jadpo(&root, &["records", "update"]));
    succeeded(jadpo(&root, &["check"]));
    succeeded(jadpo(&root, &["migrate", "apply"]));
    assert_eq!(
        on_local_d1(
            &root,
            "SELECT \"size\", \"jadpo_version\" FROM \"item\" ORDER BY \"id\""
        ),
        [["3", "1"], ["5", "3"], ["5", "2"]]
    );
}

const TAG: &str = "domains/shipping/types/tag.jadpo";
const LABELLED: &[(&str, &str)] = &[
    (TAG, "type Tag = Text {\n    max_length: 20\n}\n"),
    (
        "domains/shipping/types/label.jadpo",
        "use shipping/types { Tag }\n\n/// What is printed on a parcel.\ntype Label = Object {\n    line: Tag\n    note: Tag?\n}\n",
    ),
    (
        "domains/shipping/entities/parcel.jadpo",
        "use shipping/types { Label }\n\nentity Parcel {\n    id: Uuid\n    label: Label\n}\n",
    ),
];

/// A structured field whose type may no longer read every value stored,
/// on D1 (area 5, "Migrating structured values"; chunk Q20e): with no
/// decision, each stored value is checked in Jadpo and the migration
/// refused while one doesn't read, nothing of it applied; with a
/// `backfill:`, those that don't read are rewritten and the rest left as
/// they are.
#[test]
fn a_structured_field_s_stored_values_are_checked_and_rewritten_on_the_local_d1() {
    let root = d1_project("d1-structured", LABELLED);
    succeeded(jadpo(&root, &["migrate", "new", "initial"]));
    succeeded(jadpo(&root, &["migrate", "apply"]));
    on_local_d1(
        &root,
        "INSERT INTO \"parcel\" (\"id\", \"label\", \"jadpo_version\") VALUES ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d31', '{\"line\":\"Fragile\",\"note\":null}', 1), ('01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d32', '{\"line\":\"Keep this side up please\",\"note\":null}', 1)",
    );
    fs::write(root.join(TAG), "type Tag = Text {\n    max_length: 12\n}\n").expect("the type");
    succeeded(jadpo(&root, &["migrate", "new", "shorten_tags"]));
    let folder = named_migration(&root, "shorten_tags");
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    assert!(
        sql.contains("-- fill Parcel.label checked in Jadpo: each stored value read with its row version and checked with the field's type now, the migration refused while one doesn't read\nSELECT \"id\", \"jadpo_version\", \"label\" FROM \"parcel\" WHERE \"label\" IS NOT NULL ORDER BY \"id\";"),
        "{sql}"
    );
    succeeded(jadpo(&root, &["records", "update"]));
    succeeded(jadpo(&root, &["check"]));
    let refused = jadpo(&root, &["migrate", "apply"]);
    assert_ne!(refused.code, 0, "{}{}", refused.stdout, refused.stderr);
    let said = format!("{}{}", refused.stdout, refused.stderr);
    assert!(said.contains("max_length"), "{said}");
    assert!(!said.contains("Keep this side"), "never a value: {said}");
    // Nothing of it was applied.
    assert_eq!(
        on_local_d1(&root, "SELECT count(*) FROM \"jadpo_migrations\""),
        [["1"]]
    );
    fs::write(
        folder.join("changes.jadpo"),
        "migration {\n    Parcel.label: {\n        backfill: Label {\n            line: \"Unlabelled\"\n            note: none\n        }\n    }\n}\n",
    )
    .expect("the decision");
    succeeded(jadpo(&root, &["migrate", "new"]));
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    assert!(
        sql.contains("-- fill Parcel.label rewritten in Jadpo: each stored value read with its row version and checked with the field's type now"),
        "{sql}"
    );
    succeeded(jadpo(&root, &["records", "update"]));
    succeeded(jadpo(&root, &["check"]));
    succeeded(jadpo(&root, &["migrate", "apply"]));
    let rows = on_local_d1(
        &root,
        "SELECT json_extract(\"label\", '$.line'), \"jadpo_version\" FROM \"parcel\" ORDER BY \"id\"",
    );
    assert_eq!(rows, [["Fragile", "1"], ["Unlabelled", "2"]]);
}

/// Two keyed batch runs started by one action on D1 (area 5, "Actions on
/// D1"; area 12, "Starting a run, and `key:`"; chunk Q20e): each its own
/// run, the second's start reading what is committed beside the first's
/// held insert, and a start with a key the action already started giving
/// the same run.
const TWO_RUNS: &[(&str, &str)] = &[
    (
        "domains/shelf/entities/packet.jadpo",
        "/// A packet on the shelves.\nentity Packet {\n    id: Uuid\n    seen: Int\n\n    policy: {\n        read: [Access.system]\n        update: [Access.system]\n    }\n}\n",
    ),
    (
        "domains/shelf/entities/count.jadpo",
        "/// A count of the shelves.\nentity Count {\n    id: Uuid\n    counted: Int?\n\n    policy: {\n        update: [Access.system]\n    }\n}\n",
    ),
    (
        "domains/shelf/types/packet_page.jadpo",
        "/// Where a walk over the packets has got to.\ntype PacketPage = Input {\n    page_size: PageSize {\n        default: 50\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/shelf/queries/all_packets.jadpo",
        "use shelf/entities { Packet }\nuse shelf/types { PacketPage }\n\n/// Every packet, a page at a time.\nquery all_packets(page: PacketPage) -> Page<Packet> {\n    from: Packet\n    order: [Packet.id asc]\n    page: {\n        size: page.page_size\n        after: page.after\n    }\n}\n",
    ),
    (
        "domains/shelf/actions/add_packet.jadpo",
        "use shelf/entities { Packet }\n\n/// Puts a packet on the shelves.\naction add_packet() -> Packet {\n    return Packet.create {\n        set: {\n            seen: 0\n        }\n    }\n}\n",
    ),
    (
        "domains/shelf/actions/open_count.jadpo",
        "use shelf/entities { Count }\n\n/// Opens a count.\naction open_count() -> Count {\n    return Count.create {\n        set: {\n            counted: none\n        }\n    }\n}\n",
    ),
    (
        "domains/shelf/actions/see_packet.jadpo",
        "use shelf/entities { Packet }\n\n/// Counts a packet once more.\naction see_packet(packet: Packet) -> Unit {\n    var seen: Packet = Packet.update(packet) {\n        set: {\n            seen: packet.seen + 1\n        }\n    }\n    assert seen.seen > 0\n}\n",
    ),
    (
        "domains/shelf/actions/record_count.jadpo",
        "use shelf/entities { Count, CountNotFound }\n\n/// Keeps how many packets a walk went through.\naction record_count(summary: ImportSummary, count_id: Count.id) fails CountNotFound -> Unit {\n    attempt Count.update(count_id) {\n        set: {\n            counted: summary.items\n        }\n    }\n}\n",
    ),
    (
        "domains/shelf/actions/walk_once.jadpo",
        "use shelf/entities { Count }\nuse shelf/types { PacketPage }\nuse shelf/actions { see_packet, record_count }\nuse shelf/queries { all_packets }\n\n/// Walks the shelves once for a count, keyed by it.\naction walk_once(count: Count) -> BatchRun {\n    return batches.each(\n        from: all_packets(PacketPage {}),\n        each: packet -> see_packet(packet),\n        finished: summary -> record_count(summary, count.id),\n        key: count.id\n    )\n}\n",
    ),
    (
        "domains/shelf/actions/start_both.jadpo",
        "use shelf/entities { Count }\nuse shelf/types { PacketPage }\nuse shelf/actions { see_packet, walk_once }\nuse shelf/queries { all_packets }\n\n/// Walks the shelves twice: once for the count, once more by itself.\naction start_both(count: Count) -> BatchRun {\n    var first: BatchRun = walk_once(count)\n    var again: BatchRun = walk_once(count)\n    assert again == first\n    var second: BatchRun = batches.each(\n        from: all_packets(PacketPage {}),\n        each: packet -> see_packet(packet),\n        key: count.id\n    )\n    assert second != first\n    return second\n}\n",
    ),
    (
        "domains/shelf/actions/start_both.test.jadpo",
        "use shelf/entities { Count, Packet }\nuse shelf/actions { add_packet, open_count }\n\ntest \"an action on D1 starts two keyed batch runs\" {\n    var one: Packet = add_packet()\n    var two: Packet = add_packet()\n    var count: Count = open_count()\n    var second: BatchRun = start_both(count)\n    var restarted: BatchRun = start_both(count)\n    assert restarted == second\n    var counted: Count = attempt Count.get(count.id)\n    assert counted.counted == 2\n    var one_now: Packet = attempt Packet.get(one.id)\n    var two_now: Packet = attempt Packet.get(two.id)\n    assert one_now.seen == 2\n    assert two_now.seen == 2\n}\n",
    ),
];

#[test]
fn an_action_starts_two_keyed_batch_runs_on_the_local_d1() {
    let root = d1_project("d1-two-runs", TWO_RUNS);
    succeeded(jadpo(&root, &["migrate", "new", "initial"]));
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("1 passed"), "{}", tested.stdout);
}

/// `jadpo <args>` with `--remote`'s settings, as [`operating`] runs it.
fn operating_remote(root: &Path, at: i64, args: &[&str], cloudflare: &Cloudflare) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", &at.to_string())
        .with_var("USER", "sam")
        .with_terminals(true, true, true)
        .with_var("TERM", "xterm-256color")
        .with_var("NO_COLOR", "1")
        .with_var("CLOUDFLARE_API_TOKEN", TOKEN)
        .with_var("JADPO_D1_MAIN", "db-1")
        .with_var(
            "CLOUDFLARE_API_BASE_URL",
            &format!("http://127.0.0.1:{}/client/v4", cloudflare.port),
        );
    let mut output = run(&args, &env.with_cwd(root));
    output.stdout = output.stdout.replace("\x1b[1m", "").replace("\x1b[0m", "");
    output.stderr = output.stderr.replace("\x1b[1m", "").replace("\x1b[0m", "");
    output
}

/// The rows `sql` gives on the database at `url`, each value as its JSON.
fn rows_at(url: &str, sql: &str) -> Vec<Vec<String>> {
    let body = serde_json::json!({ "sql": sql, "params": [] }).to_string();
    let answer: serde_json::Value = serde_json::from_str(&local_d1(url, &body)).expect("an answer");
    answer[0]["results"]["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"))
        .iter()
        .map(|row| {
            row.as_array()
                .expect("a row")
                .iter()
                .map(|value| match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect()
        })
        .collect()
}

/// `jadpo deliveries --remote` (area 14, "Operator commands"; chunk
/// Q20e): a D1 store's deliveries listed and retried in its database on
/// Cloudflare, reached through Cloudflare's API as `jadpo migrate apply
/// --remote` reaches it, the local D1 left alone; `--remote` beside
/// `--url` is refused.
#[test]
fn deliveries_remote_lists_and_retries_a_d1_store_s_deliveries_through_cloudflare_s_api() {
    let root = golden_todo_on_d1("d1-deliveries-remote");
    let local = jadpo_test::local_d1::LocalD1::start(None).unwrap_or_else(|why| panic!("{why}"));
    let database = local.url("remote");
    let cloudflare = Cloudflare::start(database.clone());
    let applied = remote(&root, &["migrate", "apply", "--remote"], &cloudflare, TOKEN);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    rows_at(
        &database,
        "INSERT INTO \"jadpo_outbox\" (\"id\", \"event\", \"payload\", \"emitted_at\", \"encoding\", \"depth\") VALUES ('01a26996-7dc0-7c1a-9d2e-0000000000e1', 'event todo.ReminderPrepared', '{}', '2026-01-15T12:00:00.000Z', 1, 0)",
    );
    rows_at(
        &database,
        "INSERT INTO \"jadpo_deliveries\" (\"id\", \"outbox_id\", \"subscriber\", \"status\", \"attempts\", \"last_failure\", \"last_tried_at\") VALUES ('01a26996-7dc0-7c1a-9d2e-00000000d001', '01a26996-7dc0-7c1a-9d2e-0000000000e1', 'subscriber todo.send_reminder', 'failed', 5, '{\"code\":\"mail_down\",\"kind\":\"failure\"}', '2026-01-15T12:30:00.000Z')",
    );
    // 2026-01-15T13:00:00Z.
    let one = 1_768_482_000;
    let listed = operating_remote(&root, one, &["deliveries", "--remote"], &cloudflare);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    for line in [
        "0000d001  ReminderPrepared → send_reminder  ✗ failed  12:30:00 · mail_down\n",
        "✗ 1 failed\n",
    ] {
        assert!(listed.stdout.contains(line), "{line}\n{}", listed.stdout);
    }
    let retried = operating_remote(
        &root,
        one + 60,
        &["deliveries", "retry", "0000d001", "--remote"],
        &cloudflare,
    );
    assert_eq!(retried.code, 0, "{}{}", retried.stdout, retried.stderr);
    assert!(
        retried.stdout.starts_with("✓ Queued `0000d001` for retry"),
        "{}",
        retried.stdout
    );
    assert_eq!(
        rows_at(
            &database,
            "SELECT \"status\", \"attempts\" FROM \"jadpo_deliveries\""
        ),
        [["pending", "0"]]
    );
    assert_eq!(
        rows_at(
            &database,
            "SELECT \"action\", \"operator\", \"role\" FROM \"jadpo_operator_actions\""
        ),
        [["retry", "sam", "d1"]]
    );
    // Every statement went to the database's `raw` endpoint, and the
    // local D1 under `.jadpo/d1/` was never made.
    let seen = cloudflare.seen.lock().expect("the requests").clone();
    assert!(
        seen.iter().all(|line| line == "GET /client/v4/accounts"
            || line == "POST /client/v4/accounts/acc-1/d1/database/db-1/raw"),
        "{seen:?}"
    );
    assert!(!root.join(".jadpo/d1").exists());
    let both = operating_remote(
        &root,
        one + 70,
        &[
            "deliveries",
            "--remote",
            "--url",
            "postgresql://localhost/todo",
        ],
        &cloudflare,
    );
    assert_ne!(both.code, 0);
    assert!(
        both.stderr
            .contains("`--remote` and `--url` each name a database"),
        "{}",
        both.stderr
    );
}
