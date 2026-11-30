//! `jadpo call` (area 17, "Running a query or action: `jadpo call`",
//! "Policy always applies" and "Writes, on your machine only"; chunk E0d),
//! against live PostgreSQL, on `tests/fixtures/call`: todos only each
//! todo's owner sees and changes, a query listing a user's todos, an
//! action completing one, and an action checking a pass phrase.
//!
//! The page's two examples run: the query as its owner, and the action
//! rolled back, which leaves the database as it was. A refused grant
//! answers as it does through a route, whose own tests (the fixture's
//! `todos.test.jadpo`) run on both executors in the compiled differential.
//! A database that isn't on this machine is refused before anything runs.
//! Each call is kept in the timeline, so `jadpo trace` and `jadpo why`
//! read it, and a `Password` given as input is never printed or kept.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! tests that need it.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_runtime::{Database, SqlValue};
use jadpo_term::Environment;

const ANN: &str = "0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7";
const BOB: &str = "0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8db0";
const MILK: &str = "0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8df1";
const PHRASE: &str = "correct horse battery staple";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/call")
}

/// The fixture's files, by path: what the compiled differential runs, so
/// both executors answer the route's refused grant alike.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(&fixture(), &fixture(), &mut out);
    out.sort();
    out
}

fn walk(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            out.push((
                path.strip_prefix(root)
                    .expect("inside")
                    .to_string_lossy()
                    .replace('\\', "/"),
                fs::read_to_string(&path).expect("text"),
            ));
        }
    }
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &Environment::empty().with_cwd(cwd))
}

fn printed(output: &Output) -> String {
    format!("{}{}", output.stdout, output.stderr)
}

/// The fixture, with its first migration written, in a folder of its own.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("call-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}", printed(&done));
    }
    root
}

/// Runs `sql`, giving each row's columns as text.
fn rows(url: &str, sql: &str) -> Vec<Vec<String>> {
    let store = jadpo_host_native::postgres(url).expect("store");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        let rows = transaction.query(sql, &[]).await.expect("query");
        transaction.commit().await.expect("commit");
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        SqlValue::Text(text) => text,
                        SqlValue::Null(_) => "none".to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    })
}

/// A project whose database holds Ann, Bob and Ann's todo, migrated; or
/// `None` when live PostgreSQL is skipped.
fn with_data(name: &str) -> Option<(PathBuf, String)> {
    let root = project(name);
    if !jadpo_test::live() {
        return None;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database(&format!("call_{name}"))
        .expect("a database");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}", printed(&applied));
    rows(
        &url,
        &format!(
            "INSERT INTO \"user\" (id, subject, active) VALUES ('{ANN}', 'ann', true), ('{BOB}', 'bob', true)"
        ),
    );
    rows(
        &url,
        &format!("INSERT INTO todo (id, owner_id, title) VALUES ('{MILK}', '{ANN}', 'Buy milk')"),
    );
    Some((root, url))
}

fn todos(url: &str) -> Vec<Vec<String>> {
    rows(
        url,
        "SELECT id::text, owner_id::text, title, completed_at::text FROM todo ORDER BY id",
    )
}

fn data(output: &Output) -> serde_json::Value {
    let document: serde_json::Value =
        serde_json::from_str(&output.stdout).unwrap_or_else(|_| panic!("{}", printed(output)));
    document["data"].clone()
}

#[test]
fn the_pages_examples_run() {
    let Some((root, url)) = with_data("examples") else {
        return;
    };
    // The query, as the user whose todos they are.
    let listed = jadpo(
        &root,
        &[
            "call",
            "todos_for_owner",
            "--as",
            ANN,
            "--input",
            &format!(r#"{{"owner_id":"{ANN}"}}"#),
            "--url",
            &url,
        ],
    );
    assert_eq!(listed.code, 0, "{}", printed(&listed));
    assert_eq!(
        listed.stdout,
        format!("{{\"items\":[{{\"id\":\"{MILK}\",\"title\":\"Buy milk\"}}],\"next\":null}}\n")
    );
    assert_eq!(listed.stderr, "", "a value is all a query prints");

    // The action, rolled back: it answers as it would have, and keeps
    // nothing.
    let before = todos(&url);
    let completed = jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--as",
            ANN,
            "--input",
            &format!(r#"{{"todo_id":"{MILK}"}}"#),
            "--rollback",
            "--url",
            &url,
        ],
    );
    assert_eq!(completed.code, 0, "{}", printed(&completed));
    let answered: serde_json::Value =
        serde_json::from_str(completed.stdout.trim_end()).expect("one JSON document");
    assert_eq!(answered["id"], MILK, "{}", completed.stdout);
    assert!(answered["completed_at"].is_string(), "{}", completed.stdout);
    assert_eq!(completed.stderr.trim_end(), "rolled back");
    assert_eq!(todos(&url), before, "the database is as it was");

    // Without `--rollback`, it commits.
    let kept = jadpo(
        &root,
        &[
            "call",
            "planning.complete_todo",
            "--as",
            ANN,
            "--input",
            &format!(r#"{{"todo_id":"{MILK}"}}"#),
            "--url",
            &url,
        ],
    );
    assert_eq!(kept.code, 0, "{}", printed(&kept));
    assert_eq!(kept.stderr, "");
    assert_ne!(todos(&url)[0][3], "none", "completed");
}

#[test]
fn a_refused_grant_answers_as_through_a_route() {
    let Some((root, url)) = with_data("refused") else {
        return;
    };
    let before = todos(&url);
    // Bob isn't the todo's owner: policy conceals it, as the route's
    // test sees, 404 `todo_not_found` with the id it looked for.
    for caller in [Some(BOB), None] {
        let mut args = vec!["call", "complete_todo"];
        if let Some(caller) = caller {
            args.extend(["--as", caller]);
        }
        let input = format!(r#"{{"todo_id":"{MILK}"}}"#);
        args.extend(["--input", &input, "--url", &url]);
        let refused = jadpo(&root, &args);
        assert_eq!(refused.code, 1, "{}", printed(&refused));
        let envelope: serde_json::Value =
            serde_json::from_str(refused.stdout.trim_end()).expect("one JSON document");
        assert_eq!(envelope["error"]["code"], "todo_not_found", "{envelope}");
        assert_eq!(envelope["error"]["message"], "Todo not found.");
        assert_eq!(envelope["error"]["details"]["todo_id"], MILK);
        assert!(
            envelope["error"]["request_id"]
                .as_str()
                .is_some_and(|id| id.starts_with("req_")),
            "{envelope}"
        );
        assert!(
            refused
                .stderr
                .contains("`complete_todo` answered 404 todo_not_found"),
            "{}",
            refused.stderr
        );
        assert!(
            refused.stderr.contains("jadpo why req_"),
            "{}",
            refused.stderr
        );
        let mut json = args.clone();
        json.push("--json");
        let document = data(&jadpo(&root, &json));
        assert_eq!(document["status"], 404, "{document}");
        assert_eq!(document["code"], "todo_not_found");
    }
    assert_eq!(todos(&url), before, "nothing changed");
    // Bob's reading of Ann's todos finds none.
    let listed = jadpo(
        &root,
        &[
            "call",
            "todos_for_owner",
            "--as",
            BOB,
            "--input",
            &format!(r#"{{"owner_id":"{ANN}"}}"#),
            "--url",
            &url,
        ],
    );
    assert_eq!(
        listed.stdout,
        "{\"items\":[],\"next\":null}\n",
        "{}",
        printed(&listed)
    );
}

#[test]
fn a_call_is_kept_in_the_timeline() {
    let Some((root, url)) = with_data("timeline") else {
        return;
    };
    let rolled = data(&jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--as",
            ANN,
            "--input",
            &format!(r#"{{"todo_id":"{MILK}"}}"#),
            "--rollback",
            "--url",
            &url,
            "--json",
        ],
    ));
    assert_eq!(rolled["rolledBack"], true, "{rolled}");
    let id = rolled["requestId"]
        .as_str()
        .expect("a request id")
        .to_string();
    let traced = jadpo(&root, &["trace", &id]);
    assert_eq!(traced.code, 0, "{}", printed(&traced));
    for expected in [
        "call complete_todo",
        "ok",
        "as user 0192…a7",
        "action",
        "complete_todo",
        "UPDATE",
        "rolled back; no events emitted",
    ] {
        assert!(
            traced.stdout.contains(expected),
            "{expected}: {}",
            traced.stdout
        );
    }
    let refused = data(&jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--as",
            BOB,
            "--input",
            &format!(r#"{{"todo_id":"{MILK}"}}"#),
            "--url",
            &url,
            "--json",
        ],
    ));
    let id = refused["requestId"]
        .as_str()
        .expect("a request id")
        .to_string();
    let traced = jadpo(&root, &["trace", &id]);
    assert!(
        traced.stdout.contains("404 todo_not_found"),
        "{}",
        traced.stdout
    );
    let why = jadpo(&root, &["why", &id, "--url", &url]);
    assert_eq!(why.code, 0, "{}", printed(&why));
    assert!(why.stdout.contains("conceal"), "{}", why.stdout);
}

#[test]
fn a_password_is_never_printed_or_kept() {
    let Some((root, url)) = with_data("secret") else {
        return;
    };
    let input = format!(r#"{{"form":{{"phrase":"{PHRASE}"}}}}"#);
    let checked = jadpo(
        &root,
        &["call", "check_phrase", "--input", &input, "--url", &url],
    );
    assert_eq!(checked.code, 0, "{}", printed(&checked));
    assert_eq!(checked.stdout, "{\"accepted\":true}\n");
    let refused = jadpo(
        &root,
        &[
            "call",
            "check_phrase",
            "--input",
            &format!(r#"{{"form":{{"phrase":"{PHRASE}","extra":"{PHRASE}"}}}}"#),
            "--url",
            &url,
            "--json",
        ],
    );
    assert_eq!(refused.code, 1, "{}", printed(&refused));
    assert!(
        refused.stdout.contains("invalid_input"),
        "{}",
        refused.stdout
    );
    for output in [&checked, &refused] {
        assert!(!printed(output).contains(PHRASE), "{}", printed(output));
    }
    let kept = fs::read_to_string(root.join("build/dev/timelines.jsonl")).expect("kept");
    assert!(!kept.contains(PHRASE), "{kept}");
}

#[test]
fn input_is_read_as_a_requests_body_is() {
    let Some((root, url)) = with_data("input") else {
        return;
    };
    let missing = jadpo(
        &root,
        &["call", "complete_todo", "--as", ANN, "--url", &url],
    );
    assert_eq!(missing.code, 1, "{}", printed(&missing));
    let envelope: serde_json::Value =
        serde_json::from_str(missing.stdout.trim_end()).expect("one JSON document");
    assert_eq!(envelope["error"]["code"], "invalid_input", "{envelope}");
    assert_eq!(
        envelope["error"]["details"]["problems"],
        serde_json::json!([{ "field": "todo_id", "rule": "required" }])
    );
    let unknown = jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--input",
            &format!(r#"{{"todo_id":"{MILK}","title":"x"}}"#),
            "--url",
            &url,
        ],
    );
    assert!(
        unknown.stdout.contains("unknown_field"),
        "{}",
        printed(&unknown)
    );
    let nobody = jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--as",
            "0192f0c4-7c1e-7a2b-9d3e-000000000000",
            "--url",
            &url,
        ],
    );
    assert_eq!(nobody.code, 2, "{}", printed(&nobody));
    assert!(
        printed(&nobody).contains("No user has the id"),
        "{}",
        printed(&nobody)
    );
    assert!(
        printed(&nobody).contains("cli.call_arguments"),
        "{}",
        printed(&nobody)
    );
}

#[test]
fn a_database_that_isnt_on_this_machine_is_refused_before_anything_runs() {
    let root = project("elsewhere");
    let refused = jadpo(
        &root,
        &[
            "call",
            "complete_todo",
            "--rollback",
            "--url",
            "postgresql://app@db.example.com/todos",
        ],
    );
    assert_eq!(refused.code, 1, "{}", printed(&refused));
    assert!(
        printed(&refused).contains("The database `main` at db.example.com isn't on this machine"),
        "{}",
        printed(&refused)
    );
    assert!(printed(&refused).contains("call.production_refused"));
    assert!(
        !root.join("build/dev/timelines.jsonl").exists(),
        "nothing ran"
    );
}

#[test]
fn a_name_the_project_doesnt_declare_is_refused() {
    let root = project("names");
    let refused = jadpo(&root, &["call", "complete_todos"]);
    assert_eq!(refused.code, 2, "{}", printed(&refused));
    assert!(
        printed(&refused).contains("Use `complete_todo` instead of `complete_todos`"),
        "{}",
        printed(&refused)
    );
    let not_json = jadpo(&root, &["call", "complete_todo", "--input", "todo_id=1"]);
    assert_eq!(not_json.code, 2, "{}", printed(&not_json));
    assert!(printed(&not_json).contains("`--input` isn't JSON"));
}
