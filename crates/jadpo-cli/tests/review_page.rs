//! The review web view (area 17, "The web view"; chunk U1): the page
//! `jadpo approval` writes beside its report, `build/review/approval.html`.
//! It is drawn from the report's JSON, carried in the page with the source
//! of every place the report names; it pins its own script and style by
//! digest and asks for nothing outside itself, so it opens from a file; and
//! nothing written in the change can end the data it is carried in.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::acceptances::{acceptance_files, change, edit, git, jadpo, library};

/// The golden todo (`benchmarks/golden-todo`), committed on `main` in a
/// repository of its own, with a branch `change` checked out.
fn golden(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("review-page-{name}"));
    let _ = fs::remove_dir_all(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo"),
        &root,
    );
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "The golden todo"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    root
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folder");
    for entry in fs::read_dir(from).expect("read") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        if ["build", "typescript", ".jadpo"].contains(&name.to_str().unwrap_or("")) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy(&path, &to.join(&name));
        } else {
            fs::copy(&path, to.join(&name)).expect("copied");
        }
    }
}

/// An agent's change to the golden todo: `updated_at` gone from what
/// clients get, and a second route running the page of todos, which
/// doesn't change but is now reached from somewhere new.
fn golden_change(root: &Path) {
    edit(
        root,
        "domains/todo/types/todo_view.jadpo",
        ", Todo.created_at, Todo.updated_at]",
        ", Todo.created_at]",
    );
    for action in ["add_todo", "edit_todo"] {
        let path = format!("domains/todo/actions/{action}.jadpo");
        let text = fs::read_to_string(root.join(&path)).expect("read");
        let kept: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("updated_at: "))
            .collect();
        fs::write(root.join(&path), kept.join("\n") + "\n").expect("written");
    }
    edit(
        root,
        "domains/todo/routes/todos.jadpo",
        "    GET /{todo_id: Todo.id} {",
        "    GET /recent {\n        input: ListTodos\n        output: Page<TodoView>\n        run: todos_page(input)\n    }\n    GET /{todo_id: Todo.id} {",
    );
    assert_eq!(jadpo(root, &["fmt"]).code, 0);
    let recorded = jadpo(root, &["records", "update"]);
    assert_eq!(recorded.code, 0, "{}", recorded.stdout);
}

const PAGE: &str = "build/review/approval.html";
const DATA_OPEN: &str = r#"<script type="application/json" id="review-data">"#;

fn page_text(root: &Path) -> String {
    fs::read_to_string(root.join(PAGE)).expect("the page is written")
}

/// The text between `open` and the next `close` after it.
fn between<'t>(text: &'t str, open: &str, close: &str) -> &'t str {
    let start = text
        .find(open)
        .unwrap_or_else(|| panic!("{open} in the page"))
        + open.len();
    let end = text[start..].find(close).expect("its end") + start;
    &text[start..end]
}

/// The data the page carries, as JSON.
fn page_data(html: &str) -> serde_json::Value {
    serde_json::from_str(between(html, DATA_OPEN, "</script>")).expect("the page's data is JSON")
}

/// The data the page written at `root` carries.
pub(crate) fn data_at(root: &Path) -> serde_json::Value {
    page_data(&page_text(root))
}

/// The page's own script: the last script element.
fn page_script(html: &str) -> &str {
    let start = html.rfind("<script>").expect("the page's script") + "<script>".len();
    let end = html[start..].find("</script>").expect("its end") + start;
    &html[start..end]
}

fn pinned(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    format!("'sha256-{}'", jadpo_value::encoding::to_base64(&digest))
}

fn approval_json(root: &Path) -> serde_json::Value {
    serde_json::from_str(
        &fs::read_to_string(root.join("build/review/approval.json")).expect("written"),
    )
    .expect("JSON")
}

#[test]
fn a_change_to_the_golden_todo_opens_as_its_page() {
    let root = golden("change");
    golden_change(&root);
    let output = jadpo(&root, &["approval", "--json"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let document: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    assert_eq!(document["data"]["page"], PAGE);
    let html = page_text(&root);
    let data = page_data(&html);
    // The page is drawn from the report's JSON, all of it.
    assert_eq!(data["report"], approval_json(&root));
    let report = &data["report"];
    let decisions = report["decisions"].as_array().expect("decisions");
    assert_eq!(decisions.len(), 1, "{}", report["decisions"]);
    assert_eq!(
        decisions[0]["said"],
        "clients no longer get `main.TodoView.updated_at`"
    );
    assert_eq!(decisions[0]["record"]["heading"], "output TodoView");
    // Each step that is a declaration carries its key, which is what the
    // page copies for an agent.
    let keys: Vec<Option<&str>> = decisions[0]["paths"][0]
        .as_array()
        .expect("a path")
        .iter()
        .map(|step| step["key"].as_str())
        .collect();
    assert_eq!(
        keys,
        [
            None,
            Some("route GET /todos"),
            Some("field todo.TodoView.updated_at")
        ]
    );
    // What the change newly reaches, with the way there.
    let reachable = &report["newly_reachable"][0];
    assert_eq!(reachable["key"], "query todos_page");
    let way: Vec<&str> = reachable["paths"][0]
        .as_array()
        .expect("the way there")
        .iter()
        .filter_map(|step| step["key"].as_str())
        .collect();
    assert_eq!(way, ["route GET /todos/recent", "query todos_page"]);
    // The graph of the change: what it touches, and what surrounds it.
    let nodes = report["graph"]["nodes"].as_array().expect("nodes");
    let node = |key: &str| {
        nodes
            .iter()
            .find(|node| node["key"] == key)
            .unwrap_or_else(|| panic!("{key} in the graph"))
    };
    assert_eq!(node("route GET /todos/recent")["change"], "added");
    assert_eq!(node("query todos_page")["change"], "reached");
    assert_eq!(node("type todo.TodoView")["change"], "changed");
    assert_eq!(node("field todo.TodoView.updated_at")["change"], "removed");
    assert_eq!(node("entity Todo")["around"], true);
    let edges = report["graph"]["edges"].as_array().expect("edges");
    let edge = |from: &str, to: &str, kind: &str| {
        edges
            .iter()
            .find(|edge| edge["from"] == from && edge["to"] == to && edge["kind"] == kind)
            .unwrap_or_else(|| panic!("{from} {kind} {to} in {edges:?}"))
    };
    // The new route's edges are new with it; one the change cut is said.
    assert!(edge("route GET /todos/recent", "query todos_page", "runs")["change"].is_null());
    assert_eq!(
        edge("type todo.TodoView", "field Todo.updated_at", "uses")["change"],
        "removed"
    );
    // Every source declaration carries its key too.
    assert!(
        report["source"]
            .as_array()
            .expect("source")
            .iter()
            .all(|change| change["key"].is_string()),
        "{}",
        report["source"]
    );
    // The routes file, as it is now and as it was.
    let routes = &data["sources"]["domains/todo/routes/todos.jadpo"];
    assert!(
        routes["now"]
            .as_str()
            .expect("now")
            .contains("GET /recent {")
    );
    assert!(
        !routes["before"]
            .as_str()
            .expect("before")
            .contains("GET /recent {")
    );
    // The other behaviour's parts, in the report's order, as the terminal
    // labels and counts them.
    let sections: Vec<&str> = data["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|section| section["label"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        sections,
        [
            "api", "schema", "failures", "events", "outside", "access", "personal", "declines",
            "prompts", "wording"
        ]
    );
    assert_eq!(data["sections"][0]["counts"][0], "1 route added");
    // What says how things stand is marked as such.
    assert!(
        report["other"]["integrations"]
            .as_array()
            .expect("integrations")
            .iter()
            .all(|item| item["stands"] == true),
        "{}",
        report["other"]["integrations"]
    );
}

#[test]
fn the_page_pins_its_own_script_and_style_and_asks_for_nothing() {
    let root = library("review-page-policy");
    change(&root);
    assert_eq!(jadpo(&root, &["approval"]).code, 0);
    let html = page_text(&root);
    assert!(
        html.starts_with("<!doctype html>\n<html lang=\"en-GB\">\n"),
        "{}",
        &html[..80]
    );
    let policy = between(
        &html,
        r#"<meta http-equiv="Content-Security-Policy" content=""#,
        "\"",
    );
    let style = between(&html, "<style>", "</style>");
    let script = page_script(&html);
    assert_eq!(
        policy,
        format!(
            "default-src 'none'; script-src {}; style-src {}; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; trusted-types 'none'",
            pinned(script),
            pinned(style)
        )
    );
    // The page's script starts with what its copy button may copy and how
    // its flow chart lays its lines, the files their own tests run
    // (request.test.mjs and route.test.mjs).
    let asset = |name: &str| {
        fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/review_page")
                .join(name),
        )
        .expect(name)
    };
    assert!(
        script.starts_with(&format!("{}\n{}\n", asset("request.js"), asset("route.js"))),
        "the page's script starts with request.js, then route.js"
    );
    // One style, and two scripts: the data, which never runs, and the
    // page's own.
    assert_eq!(html.matches("<style").count(), 1);
    assert_eq!(html.matches("<script").count(), 2);
    assert_eq!(html.matches("</script>").count(), 2);
    // Outside the data, the page names nothing it would fetch; the one
    // address in it is SVG's namespace, which names a kind of element.
    let data = between(&html, DATA_OPEN, "</script>");
    let frame = html
        .replacen(data, "", 1)
        .replace("'http://www.w3.org/2000/svg'", "");
    for asked in [
        "http:",
        "https:",
        "src=",
        "<link",
        "@import",
        "url(",
        "<iframe",
        "<img",
        "fetch(",
        "XMLHttpRequest",
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
    ] {
        assert!(
            !frame.contains(asked),
            "{asked} in the page outside its data"
        );
    }
}

#[test]
fn nothing_written_in_the_change_can_end_the_data_or_become_markup() {
    let root = library("review-page-hostile");
    change(&root);
    let hostile = "</script><script>alert(1)</script> <!-- \u{2028} & <b>";
    edit(
        &root,
        "domains/lending/actions/lend.jadpo",
        "/// Lends a book to a member.",
        &format!("/// Lends a book to a member. {hostile}"),
    );
    assert_eq!(
        jadpo(&root, &["acceptance", "new", "open_the_catalogue"]).code,
        0
    );
    let file = acceptance_files(&root).remove(0);
    let text = fs::read_to_string(&file).expect("read");
    fs::write(&file, format!("/// Sam said yes {hostile}\n{text}")).expect("written");
    let output = jadpo(&root, &["approval"]);
    assert_eq!(output.code, 0, "{}", output.stdout);
    let html = page_text(&root);
    let data = between(&html, DATA_OPEN, "</script>");
    for raw in ['<', '>', '&', '\u{2028}', '\u{2029}'] {
        assert!(!data.contains(raw), "{raw:?} in the page's data");
    }
    assert_eq!(html.matches("<script").count(), 2);
    assert_eq!(html.matches("</script>").count(), 2);
    // Kept whole as text, to be shown as it is.
    let data = page_data(&html);
    let reason = data["report"]["decisions"][0]["reason"]
        .as_str()
        .expect("a reason");
    assert!(reason.contains(hostile), "{reason}");
    let lend = data["sources"]["domains/lending/actions/lend.jadpo"]["now"]
        .as_str()
        .expect("the action's source");
    assert!(lend.contains(hostile), "{lend}");
}

/// Every file a report names, wherever it names one.
fn files_named(report: &serde_json::Value) -> Vec<String> {
    fn walk(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(entries) => {
                for (key, value) in entries {
                    if ["file", "record"].contains(&key.as_str())
                        && let Some(file) = value.as_str()
                    {
                        out.push(file.to_string());
                    }
                    walk(value, out);
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(report, &mut out);
    out.sort();
    out.dedup();
    out
}

#[test]
fn every_place_the_report_names_has_its_source_in_the_page() {
    let root = library("review-page-sources");
    change(&root);
    assert_eq!(jadpo(&root, &["approval"]).code, 0);
    let data = page_data(&page_text(&root));
    let sources = &data["sources"];
    // What `build/` holds is written from the source, never shown as it.
    let named: Vec<String> = files_named(&data["report"])
        .into_iter()
        .filter(|file| !file.starts_with("build/"))
        .collect();
    assert!(
        named.contains(&"access.jadpo_record".to_string()),
        "{named:?}"
    );
    for file in &named {
        let source = &sources[file.as_str()];
        assert!(
            source["now"].is_string() || source["before"].is_string(),
            "{file} isn't in the page: {}",
            serde_json::to_string(&sources).unwrap_or_default()
        );
    }
    // A changed declaration's file holds both sides; a new one only today's.
    let borrow = &sources["domains/lending/actions/borrow.jadpo"];
    assert!(
        borrow["now"].is_string() && borrow["before"].is_string(),
        "{borrow}"
    );
    let lend = &sources["domains/lending/actions/lend.jadpo"];
    assert!(
        lend["now"].is_string() && lend["before"].is_null(),
        "{lend}"
    );
}

#[test]
fn the_same_source_writes_the_same_page() {
    let root = library("review-page-same");
    change(&root);
    assert_eq!(jadpo(&root, &["approval"]).code, 0);
    let first = page_text(&root);
    assert_eq!(jadpo(&root, &["approval"]).code, 0);
    assert_eq!(page_text(&root), first);
}

#[test]
fn the_terminal_names_the_page_beside_the_report() {
    let root = library("review-page-screen");
    change(&root);
    let output = jadpo(&root, &["approval"]);
    assert_eq!(output.code, 0, "{}", output.stdout);
    assert!(
        output
            .stdout
            .contains("Wrote build/review/approval.md\n    page  build/review/approval.html\n"),
        "{}",
        output.stdout
    );
}

#[test]
fn a_source_with_errors_leaves_a_page_that_says_so() {
    let root = library("review-page-errors");
    change(&root);
    assert_eq!(jadpo(&root, &["approval"]).code, 0);
    edit(
        &root,
        "domains/lending/actions/lend.jadpo",
        "assert lent.borrower_id == member_id",
        "assert lent.borower_id == member_id",
    );
    let output = jadpo(&root, &["approval"]);
    assert_eq!(output.code, 1, "{}", output.stdout);
    // No report outlives the source it was worked out from.
    assert!(!root.join("build/review/approval.md").exists());
    assert!(!root.join("build/review/approval.json").exists());
    let data = page_data(&page_text(&root));
    assert!(data["report"].is_null(), "{data}");
    let errors = data["blocked"]["errors"].as_array().expect("the errors");
    assert!(!errors.is_empty());
    assert!(
        errors.iter().any(
            |error| error["file"] == "domains/lending/actions/lend.jadpo"
                && error["rule"].is_string()
                && error["line"].is_number()
        ),
        "{errors:?}"
    );
}

#[test]
fn with_nothing_to_compare_the_page_holds_what_the_app_starts_with() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("review-page-first");
    let _ = fs::remove_dir_all(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo"),
        &root,
    );
    git(&root, &["init", "-q"]);
    let output = jadpo(&root, &["approval"]);
    assert_eq!(output.code, 0, "{}", output.stdout);
    let data = page_data(&page_text(&root));
    assert_eq!(
        data["report"]["before"]["not_judged_because"],
        "no commit yet"
    );
    assert!(
        !data["report"]["notice_list"]
            .as_array()
            .expect("notices")
            .is_empty(),
        "{}",
        data["report"]
    );
    assert!(data["sources"]["network.jadpo_record"]["now"].is_string());
}
