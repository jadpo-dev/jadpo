//! `jadpo why` for a request, an event, a delivery and a record (area 17,
//! "`jadpo why`: why the language decided something"; chunk E0b), against
//! live PostgreSQL, on `tests/fixtures/why`: a todo list only each todo's
//! owner sees, whose deleted todos are hidden and purged, whose list is
//! kept in a cache, and whose finished todos the statistics hear.
//!
//! Each of the page's four examples is answered from what `jadpo dev`
//! kept and its database: a todo policy concealed from someone else, which
//! grant was checked against which facts; one its lifecycle hides, and
//! when it is purged; which subscribers ran for an event; and a list
//! served from its cache. An id nothing kept is `cli.why_arguments`,
//! naming the nearest. And (chunk E3) a line under root `policy {
//! actions: }` deciding its action's writes, a role that needs a way in
//! checked against how its holder signed in, and a request read from a
//! production log.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::http::{Dev, jadpo, tempdir, write};

/// The fixture, copied, migrated and recorded.
fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("why");
    let root = dir.path().to_path_buf();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/why");
    copy(&fixture, &root);
    write(&root, ".env.local", "REDIS_URL=redis://127.0.0.1:9\n");
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

/// The fixture's files, by path: what the compiled differential runs too,
/// so both executors keep the same record of what `jadpo why` reads
/// (chunk E0b): the failure policy concealed, the cache's answer and the
/// events and their deliveries.
pub(crate) fn files() -> Vec<(String, String)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(at).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).expect("inside");
                out.push((
                    relative.to_string_lossy().replace('\\', "/"),
                    std::fs::read_to_string(&path).expect("text"),
                ));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/why");
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    out.sort();
    out
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folders");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("a copy");
        }
    }
}

/// Runs `sql` on the session's database, behind the app's back.
fn run_sql(url: &str, sql: &str, params: &[jadpo_runtime::SqlValue]) {
    use jadpo_runtime::Database;
    let database = jadpo_host_native::postgres(url).expect("the database");
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    runtime
        .block_on(database.query_once(sql, params))
        .expect("it ran");
}

/// A user signing in as `subject`, written into the session's database.
fn user(url: &str, id: &str, subject: &str) {
    use jadpo_runtime::SqlValue;
    run_sql(
        url,
        "INSERT INTO \"user\" (id, subject) VALUES ($1::uuid, $2)",
        &[
            SqlValue::Text(id.to_string()),
            SqlValue::Text(subject.to_string()),
        ],
    );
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

/// `jadpo why <args>` on the session's database, which must succeed.
fn why(root: &Path, dev: &Dev, args: &[&str]) -> String {
    let mut all = vec!["why"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--url", dev.url()]);
    ok(root, &all)
}

/// `jadpo <args>`, which must succeed: its standard output.
fn ok(root: &Path, args: &[&str]) -> String {
    let done = jadpo(root, args);
    assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    done.stdout
}

/// Waits up to 30 seconds for `ready`.
fn eventually(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

const ANN: &str = "00000000-0000-4000-8000-0000000000a7";
const CAROL: &str = "00000000-0000-4000-8000-0000000000c3";

#[test]
fn jadpo_why_answers_for_a_request_an_event_a_delivery_and_a_record() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    user(dev.url(), ANN, "ann");
    user(dev.url(), CAROL, "carol");
    let ann = bearer(&root, dev.url(), ANN);
    let carol = bearer(&root, dev.url(), CAROL);
    let as_ann = [("authorization", ann.as_str())];
    let as_carol = [("authorization", carol.as_str())];

    let added = dev.send("POST", "/todos", &as_ann, r#"{"title":"Buy milk"}"#);
    assert_eq!(added.status, 200, "{added:?}");
    let todo = added.json()["id"].as_str().expect("an id").to_string();

    // Policy concealed Ann's todo from Carol: which grant list, against
    // which facts, and where it is written.
    let hidden = dev.send("GET", &format!("/todos/{todo}"), &as_carol, "");
    assert_eq!(hidden.status, 404, "{hidden:?}");
    let hidden_id = hidden.header("x-request-id").expect("an id").to_string();
    let said = why(&root, &dev, &[&hidden_id]);
    assert!(
        said.starts_with(&format!(
            "GET /todos/{}… answered 404 todo_not_found\n",
            &todo[..4]
        )),
        "{said}"
    );
    assert!(
        said.contains(&format!(
            "  Todo {}… exists, but policy concealed it (area 4: hidden looks absent)\n",
            &todo[..4]
        )),
        "{said}"
    );
    assert!(
        said.contains("  read: [owner_id]          owner_id is user 0000…a7; caller is user 0000…c3   no match\n"),
        "{said}"
    );
    assert!(
        said.ends_with("  policy   domains/planning/entities/todo.jadpo:31\n"),
        "{said}"
    );
    let json = data(&root, &["why", &hidden_id, "--url", dev.url()]);
    assert_eq!(json["decisions"][0]["kind"], "concealment", "{json}");

    // The list, read once and then from its cache.
    let first = dev.send("GET", "/todos", &as_ann, "");
    assert_eq!(first.status, 200, "{first:?}");
    let first_id = first.header("x-request-id").expect("an id").to_string();
    let second = dev.send("GET", "/todos", &as_ann, "");
    assert_eq!(second.status, 200, "{second:?}");
    let second_id = second.header("x-request-id").expect("an id").to_string();
    let missed = why(&root, &dev, &[&first_id, "--query", "todos_for_owner"]);
    assert!(
        missed.starts_with("todos_for_owner read the store: cache `cache` held no copy for it\n"),
        "{missed}"
    );
    let served = why(&root, &dev, &[&second_id, "--query", "todos_for_owner"]);
    assert!(
        served.starts_with("todos_for_owner served from cache `cache` (age "),
        "{served}"
    );
    assert!(served.contains(", keep: 60 s)\n"), "{served}");
    assert!(
        served.contains("  display read on GET /todos; "),
        "{served}"
    );
    assert!(
        served.ends_with("  cache    domains/planning/queries/todos_for_owner.jadpo:10\n"),
        "{served}"
    );
    let request = why(&root, &dev, &[&second_id]);
    assert!(
        request.contains("todos_for_owner was served from cache `cache`"),
        "{request}"
    );

    // Finishing the todo emits `TodoCompleted`, which the statistics hear
    // and the reminder doesn't.
    let done = dev.send("POST", &format!("/todos/{todo}/done"), &as_ann, "");
    assert_eq!(done.status, 200, "{done:?}");
    let done_id = done.header("x-request-id").expect("an id").to_string();
    eventually("the subscriber ran", || {
        std::fs::read_to_string(root.join("build/dev/deliveries.jsonl"))
            .is_ok_and(|text| text.contains("succeeded"))
    });
    let emitted = why(&root, &dev, &[&done_id]);
    let event = emitted
        .split("emitted TodoCompleted ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("no event: {emitted}"))
        .to_string();
    assert!(event.starts_with("evt_"), "{emitted}");
    let start: String = event.chars().take(8).collect();
    let ran = why(&root, &dev, &[&start]);
    assert!(
        ran.starts_with(&format!(
            "TodoCompleted from {} (complete_todo, committed)\n",
            &done_id[..8]
        )),
        "{ran}"
    );
    assert!(
        ran.contains("  update_statistics   succeeded, 1 attempt, "),
        "{ran}"
    );
    assert!(
        ran.contains("domains/planning/subscribers/update_statistics.jadpo:6\n"),
        "{ran}"
    );
    assert!(
        ran.contains("  send_reminder       not subscribed: listens for ReminderDue   domains/planning/subscribers/send_reminder.jadpo:6\n"),
        "{ran}"
    );
    // The delivery, by its id's last 8 hex digits.
    let kept = std::fs::read_to_string(root.join("build/dev/deliveries.jsonl")).expect("kept");
    let delivery: serde_json::Value =
        serde_json::from_str(kept.lines().last().expect("an attempt")).expect("json");
    let id: String = delivery["delivery"]
        .as_str()
        .expect("an id")
        .chars()
        .filter(|c| *c != '-')
        .collect();
    let attempts = why(&root, &dev, &[&id[id.len() - 8..]]);
    assert!(
        attempts.starts_with(&format!(
            "update_statistics for TodoCompleted {event} from {}: succeeded, 1 attempt",
            &done_id[..8]
        )),
        "{attempts}"
    );

    // The record and a caller: Ann reads her todo, Carol doesn't.
    let own = why(&root, &dev, &["Todo", &todo, "--as", ANN]);
    assert!(
        own.starts_with(&format!(
            "Todo {}…{} is visible to user 0000…a7\n",
            &todo[..4],
            &todo[34..]
        )),
        "{own}"
    );
    let theirs = why(&root, &dev, &["Todo", &todo, "--as", CAROL]);
    assert!(
        theirs.contains("is hidden from user 0000…c3 by policy"),
        "{theirs}"
    );

    // A line under root `policy { actions: }` decides the writes in its
    // action's own body: Carol is neither the todo's owner nor support
    // staff (chunk E3).
    let tidied = dev.send("POST", &format!("/todos/{todo}/tidy"), &as_carol, "");
    assert_eq!(tidied.status, 404, "{tidied:?}");
    let tidied_id = tidied.header("x-request-id").expect("an id").to_string();
    let line = why(&root, &dev, &[&tidied_id]);
    assert!(
        line.contains("  planning.tidy_title: [Todo.owner_id, StaffRole.support]   anyone it names lets the caller in   no match\n"),
        "{line}"
    );
    assert!(
        line.contains("  Todo.owner_id             owner_id is user 0000…a7; caller is user 0000…c3   no match\n"),
        "{line}"
    );
    assert!(line.ends_with("  policy   policy.jadpo:10\n"), "{line}");

    // Carol is an admin, which counts only signed in with an external
    // token and a second factor; `jadpo dev token`'s has one factor.
    run_sql(
        dev.url(),
        "INSERT INTO \"staff_member\" (id, user_id, role) VALUES ('00000000-0000-4000-8000-00000000057a'::uuid, $1::uuid, 'admin')",
        &[jadpo_runtime::SqlValue::Text(CAROL.to_string())],
    );
    let note = dev.send("POST", "/staff/note", &as_carol, "");
    assert_eq!(note.status, 403, "{note:?}");
    let note_id = note.header("x-request-id").expect("an id").to_string();
    let signed = why(&root, &dev, &[&note_id]);
    assert!(
        signed.contains("  Policy refused the call to `staff_note` as it started (area 9)\n"),
        "{signed}"
    );
    assert!(
        signed.contains("caller holds admin, signed in with an external token; admin counts only signed in through `external_token` with a second factor   no match   domains/planning/entities/staff_member.jadpo:18\n"),
        "{signed}"
    );
    assert!(signed.ends_with("  policy   policy.jadpo:9\n"), "{signed}");

    // A request production logged, read from the log text it is in.
    write(
        &root,
        "export.txt",
        r#"2026-12-01T09:14:02Z stdout F {"event":"failure.rejected","code":"todo_not_found","kind":"not_found","site":"domains/planning/queries/find_todo.jadpo:9","trace":["query find_todo","route GET /todos/{todo_id}"],"request_id":"req_0b1e5f0a9c3d2e1f","internal":{"concealed_by":"policy"},"commit":"8d113e6f00c1a2b3c4d5e6f708192a3b4c5d6e7f"}
"#,
    );
    let logged = ok(&root, &["why", "req_0b1e", "--log", "export.txt"]);
    assert!(
        logged.starts_with("GET /todos/{todo_id} answered todo_not_found, in production\n  Policy concealed the Todo it looked for (area 4: hidden looks absent)\n"),
        "{logged}"
    );
    assert!(
        logged.contains("  policy   domains/planning/entities/todo.jadpo:31\n"),
        "{logged}"
    );
    let unlogged = jadpo(&root, &["why", "req_ffff", "--log", "export.txt"]);
    assert_eq!(unlogged.code, 2, "{}{}", unlogged.stdout, unlogged.stderr);
    assert!(
        unlogged
            .stderr
            .contains("The nearest is `req_0b1e5f0a9c3d2e1f`"),
        "{}",
        unlogged.stderr
    );

    // Deleted, behind the app's back: its lifecycle hides it, and when it
    // is purged.
    run_sql(
        dev.url(),
        "UPDATE \"todo\" SET \"deleted_at\" = '2026-10-11T08:02:00Z' WHERE \"id\" = $1::uuid",
        &[jadpo_runtime::SqlValue::Text(todo.clone())],
    );
    let gone = why(&root, &dev, &["Todo", &todo, "--as", ANN]);
    assert_eq!(
        gone,
        format!(
            "Todo {}…{} is not visible to normal reads\n  lifecycle visible: deleted_at == none   deleted_at is 2026-10-11T08:02:00Z\n  purged after config.soft_delete_retention (30d), on 2026-11-10\n  lifecycle  domains/planning/entities/todo.jadpo:15\n",
            &todo[..4],
            &todo[34..]
        )
    );
    let read = dev.send("GET", &format!("/todos/{todo}"), &as_ann, "");
    assert_eq!(read.status, 404, "{read:?}");
    let read_id = read.header("x-request-id").expect("an id").to_string();
    let hid = why(&root, &dev, &[&read_id]);
    assert!(
        hid.contains("exists, but its lifecycle hides it from normal reads"),
        "{hid}"
    );

    // Ids nothing kept: the nearest that is.
    let missing = jadpo(&root, &["why", "req_ffffffff"]);
    assert_eq!(missing.code, 2, "{}{}", missing.stdout, missing.stderr);
    assert!(
        missing.stderr.contains("cli.why_arguments"),
        "{}",
        missing.stderr
    );
    assert!(
        missing.stderr.contains("The nearest is `req_"),
        "{}",
        missing.stderr
    );
    let missing = jadpo(&root, &["why", "evt_ffffffff"]);
    assert!(
        missing.stderr.contains("cli.why_arguments"),
        "{}",
        missing.stderr
    );
    let missing = jadpo(
        &root,
        &[
            "why",
            "Todo",
            "ffffffff-0000-4000-8000-000000000000",
            "--url",
            dev.url(),
        ],
    );
    assert_eq!(missing.code, 0, "{}{}", missing.stdout, missing.stderr);
    assert!(
        missing
            .stdout
            .starts_with("No Todo ffffffff-0000-4000-8000-000000000000 is in the local database"),
        "{}",
        missing.stdout
    );
    drop(dev);
}

/// `jadpo <args> --json`'s data.
fn data(root: &Path, args: &[&str]) -> serde_json::Value {
    let mut args = args.to_vec();
    args.push("--json");
    let text = ok(root, &args);
    serde_json::from_str::<serde_json::Value>(&text).expect("json")["data"].clone()
}
