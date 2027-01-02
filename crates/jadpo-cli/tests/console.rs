//! The developer console (area 17, "The developer console"; chunk V1),
//! against live PostgreSQL, on the todo list `request_timeline` uses:
//!
//! - a request the app answers is in the console's list, which opens its
//!   trace: its route, action, query with the value it was sent, and the
//!   failure with its place; text only as its keyed hash, on every page;
//! - a refusal is among the errors by its place, a query no index serves
//!   is said to be one, and a failed test's kept trace opens;
//! - only requests to this machine by name are answered, and nothing but
//!   a read;
//! - `jadpo console` gives its address while `jadpo dev` runs, and says
//!   that none does once it has stopped;
//! - its pages are usable by everyone, on a phone and a wide screen.

use super::http::{Dev, jadpo};
use super::page_quality;
use super::request_timeline::project;

/// A title no page may hold as it was sent.
const TITLE: &str = "Feed the neighbour's cat";

#[test]
fn a_request_opens_from_the_consoles_list_to_its_trace() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let stopped = jadpo(&root, &["console"]);
    assert_eq!(stopped.code, 1, "{}{}", stopped.stdout, stopped.stderr);
    assert!(
        format!("{}{}", stopped.stdout, stopped.stderr).contains("console.not_running"),
        "{}{}",
        stopped.stdout,
        stopped.stderr
    );
    let dev = Dev::start(&root);
    let first = dev.console("/");
    assert_eq!(first.status, 200, "{first:?}");
    assert!(first.body().contains("No requests yet"), "{}", first.body());

    let added = dev.send("POST", "/todos", &[], &format!(r#"{{"title":"{TITLE}"}}"#));
    assert_eq!(added.status, 200, "{added:?}");
    let todo = added.json()["id"].as_str().expect("an id").to_string();
    let added_id = added.header("x-request-id").expect("an id").to_string();
    let done = format!("/todos/{todo}/done");
    assert_eq!(dev.send("POST", &done, &[], "").status, 200);
    let again = dev.send("POST", &done, &[], "");
    assert_eq!(again.status, 409, "{again:?}");
    let again_id = again.header("x-request-id").expect("an id").to_string();
    assert_eq!(dev.send("GET", "/todos/count", &[], "").status, 200);

    // From the list to the trace.
    let list = dev.console("/");
    let link = format!("href=\"/requests/{again_id}\"");
    assert!(list.body().contains(&link), "{}", list.body());
    assert!(list.body().contains("409 todo_already_done"));
    assert!(list.body().contains("no index"), "{}", list.body());
    let trace = dev.console(&format!("/requests/{again_id}"));
    let shown = trace.body();
    for part in [
        "POST /todos/{todo_id}/done",
        "domains/planning/routes/todos.jadpo:",
        "complete_todo",
        "find_todo",
        "SELECT … FROM &quot;todo&quot;",
        "TodoAlreadyDone",
        "domains/planning/actions/complete_todo.jadpo:10",
        "jadpo why ",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    assert!(
        shown.contains(&format!("$1 id</span> {}…", &todo[..4])),
        "{shown}"
    );
    // Adding wrote text, which is shown as its mark and never as sent.
    let wrote = dev.console(&format!("/requests/{added_id}"));
    assert!(wrote.body().contains("INSERT INTO &quot;todo&quot; …"));
    assert!(
        wrote.body().contains("title</span> text #"),
        "{}",
        wrote.body()
    );
    assert!(wrote.body().contains("Committed; emitted TodoAdded"));

    // The other pages.
    let errors = dev.console("/errors");
    assert!(errors.body().contains("Refusals"), "{}", errors.body());
    assert!(errors.body().contains(&link), "{}", errors.body());
    let slow = dev.console("/slow");
    assert!(slow.body().contains("GET /todos/count"), "{}", slow.body());
    assert!(slow.body().contains("no index serves it"));
    let logs = dev.console("/logs");
    assert!(
        logs.body().contains("http.server.request.duration"),
        "{}",
        logs.body()
    );
    assert!(logs.body().contains("failure.rejected"), "{}", logs.body());

    // A failed test's trace.
    let tested = jadpo(&root, &["test", "--keep-failed"]);
    assert_eq!(tested.code, 1, "{}{}", tested.stdout, tested.stderr);
    let tests = dev.console("/tests");
    assert!(
        tests.body().contains("a new todo starts done"),
        "{}",
        tests.body()
    );
    let kept = tests
        .body()
        .split("href=\"/tests/")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a kept trace")
        .to_string();
    let test = dev.console(&format!("/tests/{kept}"));
    assert!(test.body().contains("add_todo"), "{}", test.body());
    assert!(test.body().contains("Todo.create"), "{}", test.body());
    for page in [&list, &trace, &wrote, &errors, &slow, &logs, &tests, &test] {
        assert!(!page.body().contains("neighbour"), "{}", page.body());
    }
    assert_eq!(dev.console("/requests/req_nothing").status, 404);

    // `jadpo console` gives its address, and opens nothing for a program.
    let asked = jadpo(&root, &["console", "--json"]);
    assert_eq!(asked.code, 0, "{}{}", asked.stdout, asked.stderr);
    let data =
        serde_json::from_str::<serde_json::Value>(&asked.stdout).expect("json")["data"].clone();
    assert!(
        data["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("http://localhost:")),
        "{data}"
    );
    assert_eq!(data["opened"], false, "{data}");
    drop(dev);
    let after = jadpo(&root, &["console"]);
    assert_eq!(after.code, 1, "{}{}", after.stdout, after.stderr);
    assert!(!root.join("build/dev/console.json").exists());

    page_quality::hold_the_web();
}
