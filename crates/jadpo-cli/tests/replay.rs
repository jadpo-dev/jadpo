//! Recording failing requests in production and `jadpo replay` (area 17,
//! "Replaying a production request"; chunk E1b), interpreted here against
//! live PostgreSQL and compiled natively in `deployable.rs`.
//!
//! A library lends a book to whoever asks, with a code drawn at random: a
//! borrower asking again is refused as already holding it, and anyone
//! else as the book being on loan. Served as a deployment that sets
//! `JADPO_RECORD_FAILING_REQUESTS=true`, each refused request is logged
//! once as `request.recorded`, and the one that succeeded isn't; no email
//! reaches the log, each kept as its keyed hash, and the random bytes it
//! drew are kept. `jadpo replay` runs each on this machine, its records
//! made in a throwaway database and the same email generated wherever the
//! same hash was, and gets the same status, code and path; it writes
//! nothing in the project. Once the action changes, the replay differs and
//! says how. Mistakes are `cli.replay_arguments`.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::path::{Path, PathBuf};

use jadpo_host_native::Runtime;
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::http::{Request, Worker, serve_request};
use jadpo_test::host::Harness;
use serde_json::Value;

use super::http::{jadpo, tempdir, write};

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;
const ADA: &str = "ada.lovelace@example.com";
const GRACE: &str = "grace.hopper@example.org";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay")
}

/// Every file under `root`, by its path from it, with its text.
fn walk(root: &Path) -> Vec<(String, String)> {
    fn at(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                at(root, &path, out);
            } else {
                out.push((
                    path.strip_prefix(root)
                        .expect("inside")
                        .to_string_lossy()
                        .replace('\\', "/"),
                    std::fs::read_to_string(&path).unwrap_or_default(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    at(root, root, &mut out);
    out.sort();
    out
}

/// The library, copied, migrated and recorded.
fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("replay");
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

/// The library's program, interpreted.
fn program(root: &Path) -> Program {
    let loaded = jadpo_db::load(root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let values = prepared
        .config(
            &|_: &str| None,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

/// A `POST` of `body` to `path`.
fn post(path: &str, body: &str) -> Request {
    Request {
        method: "POST".to_string(),
        path: path.to_string(),
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: body.as_bytes().to_vec(),
        ..Request::default()
    }
}

/// Serves the library as a deployment that records its failing requests:
/// a book is added, Ada borrows it, asks again, and Grace asks for it.
/// What each request was answered with, and every event logged.
fn served(root: &Path) -> (Vec<u16>, Vec<Value>) {
    let loaded = jadpo_db::load(root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let program = program(root);
    let harness = Harness::postgres(&url)
        .at(NOW)
        .random_from(7)
        .variable(jadpo_runtime::recording::VARIABLE, "true")
        .variable("JADPO_LOG_HASH_KEY", "the deployment's log key");
    let book = "00000000-0000-4000-8000-00000000b001";
    let runtime = Runtime::new().expect("a runtime");
    runtime.block_on(async {
        use jadpo_runtime::{Database, SqlValue};
        harness
            .store()
            .query_once(
                "INSERT INTO \"book\" (id, title) VALUES ($1::uuid, $2)",
                &[
                    SqlValue::Text(book.to_string()),
                    SqlValue::Text("Notes on the Analytical Engine".to_string()),
                ],
            )
            .await
            .expect("the book");
    });
    let app = program.app();
    let worker = Worker::default();
    let lend = format!("/books/{book}/lend");
    let statuses = runtime.block_on(async {
        let mut statuses = Vec::new();
        for email in [ADA, ADA, GRACE] {
            let answered = serve_request(
                &app,
                &program,
                &harness,
                &worker,
                &post(&lend, &format!("{{\"email\": \"{email}\"}}")),
            )
            .await;
            statuses.push(answered.status);
        }
        statuses
    });
    drop(copy);
    (statuses, harness.logged())
}

/// The recordings among `logged`, each as a line of a deployment's log,
/// with the words a log service puts before it.
fn log_text(logged: &[Value]) -> String {
    logged
        .iter()
        .map(|event| format!("2026-11-30T09:12:44Z app[web.1]: {event}\n"))
        .collect()
}

fn output(done: &jadpo_cli::Output) -> String {
    format!("{}{}", done.stdout, done.stderr)
}

#[test]
fn a_failing_request_is_recorded_without_personal_data_and_replays_the_same() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let (statuses, logged) = served(&root);
    assert_eq!(statuses, [200, 409, 409], "{logged:#?}");
    let recordings: Vec<&Value> = logged
        .iter()
        .filter(|event| event["event"] == "request.recorded")
        .collect();
    // The two refusals, and not the loan.
    assert_eq!(recordings.len(), 2, "{logged:#?}");
    let text = log_text(&logged);
    for email in [ADA, GRACE] {
        assert!(!text.contains(email), "an email reached the log:\n{text}");
    }
    let ada = recordings[0];
    assert_eq!(ada["route"], "POST /books/{book_id}/lend");
    assert_eq!(ada["status"], 409);
    assert_eq!(ada["code"], "already_yours");
    assert!(
        ada["path"].is_string() && ada["path_key"].is_string(),
        "{ada}"
    );
    let recording = &ada["recording"];
    assert_eq!(recording["at"], "2026-11-30T09:12:44Z", "{recording}");
    // Its email, in the input and in the book it read, the same keyed hash.
    let input_email = &recording["input"]["fields"][0][1]["personal"];
    assert!(
        input_email
            .as_str()
            .is_some_and(|hash| hash.starts_with("hmac-")),
        "{recording}"
    );
    let book = &recording["records"][0]["record"];
    let borrower = book["fields"]
        .as_array()
        .and_then(|fields| fields.iter().find(|field| field[0] == "borrower"))
        .map(|field| field[1]["personal"].clone())
        .expect("the borrower");
    assert_eq!(&borrower, input_email, "{book}");
    assert!(
        recording["random"]
            .as_str()
            .is_some_and(|random| !random.is_empty()),
        "{recording}"
    );
    let log = root.join("production.log");
    std::fs::write(&log, &text).expect("the log");
    let before = walk(&root);

    // Two recordings: one must be named.
    let several = jadpo(&root, &["replay", "production.log"]);
    assert_eq!(several.code, 2, "{}", output(&several));
    assert!(
        output(&several).contains("cli.replay_arguments"),
        "{}",
        output(&several)
    );

    for event in &recordings {
        let id = event["request_id"].as_str().expect("an id");
        let short: String = id.chars().take(12).collect();
        let replayed = jadpo(&root, &["replay", "production.log", "--request", &short]);
        assert_eq!(replayed.code, 0, "{}", output(&replayed));
        assert!(
            replayed.stdout.contains("the same status, code and path"),
            "{}",
            output(&replayed)
        );
        assert!(
            replayed
                .stdout
                .contains(event["path_key"].as_str().expect("a key")),
            "{}",
            output(&replayed)
        );
        assert!(
            replayed.stdout.contains("Book.borrower") || replayed.stdout.contains("Loan.email"),
            "{}",
            output(&replayed)
        );
        let json = jadpo(
            &root,
            &["replay", "production.log", "--request", &short, "--json"],
        );
        let document: Value = serde_json::from_str(&json.stdout).expect("JSON");
        let data = &document["data"];
        assert_eq!(data["same"], true, "{data}");
        assert_eq!(data["recorded"], data["replayed"], "{data}");
        assert_eq!(data["records"], 1, "{data}");
        assert!(
            data["randomBytes"].as_u64().is_some_and(|n| n > 0),
            "{data}"
        );
    }
    // Nothing was written in the project.
    assert_eq!(walk(&root), before);

    // Once the action checks the loan first, Ada's request is refused as
    // the book being on loan: the replay differs, and says how.
    let action = root.join("domains/lending/actions/lend_book.jadpo");
    let changed = std::fs::read_to_string(&action)
        .expect("the action")
        .replace(
            "    if (book.borrower == loan.email) {\n        reject AlreadyYours\n    }\n    if (book.borrower != none) {\n        reject OnLoan\n    }\n",
            "    if (book.borrower != none) {\n        reject OnLoan\n    }\n    if (book.borrower == loan.email) {\n        reject AlreadyYours\n    }\n",
        );
    assert!(
        changed.contains("reject OnLoan\n    }\n    if"),
        "{changed}"
    );
    std::fs::write(&action, changed).expect("changed");
    let id = recordings[0]["request_id"].as_str().expect("an id");
    let differed = jadpo(&root, &["replay", "production.log", "--request", id]);
    assert_eq!(differed.code, 1, "{}", output(&differed));
    let said = output(&differed);
    assert!(said.contains("replay.differed"), "{said}");
    assert!(
        said.contains("answered 409 on_loan, not 409 already_yours"),
        "{said}"
    );
    assert!(
        said.contains("jadpo test new --from-event production.log"),
        "{said}"
    );
}

#[test]
fn replay_refuses_what_it_cant_read() {
    let dir = tempdir::Dir::new("replay-arguments");
    super::path_ids::project_at(dir.path(), super::path_ids::APPLICATION);
    let refused = |args: &[&str], said: &str| {
        let done = jadpo(dir.path(), args);
        assert_eq!(done.code, 2, "{args:?}: {}", output(&done));
        assert!(
            output(&done).contains("cli.replay_arguments"),
            "{}",
            output(&done)
        );
        assert!(output(&done).contains(said), "{args:?}: {}", output(&done));
    };
    refused(&["replay"], "takes the log a recording is in");
    refused(&["replay", "missing.log"], "`missing.log` can't be read");
    std::fs::write(
        dir.path().join("quiet.log"),
        "{\"event\": \"runtime.started\", \"address\": \"127.0.0.1:8080\"}\n",
    )
    .expect("a log");
    refused(&["replay", "quiet.log"], "holds no recording");
    std::fs::write(
        dir.path().join("one.log"),
        "{\"event\": \"request.recorded\", \"request_id\": \"req_0b1e\", \"route\": \"POST /lobby\", \"status\": 422, \"recording\": {}}\n",
    )
    .expect("a log");
    refused(
        &["replay", "one.log", "--request", "req_ffff"],
        "No recording of `req_ffff` is here",
    );
}
