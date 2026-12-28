//! Production path counts (area 17, "Coverage by path", "Production in
//! review" and "Query cost of a change"; chunk E1c). Area 16's lobby,
//! whose tests welcome Ada Lovelace twice and refuse nobody but no longer
//! greet a new guest by name, is given counts exported from a monitoring
//! tool: `jadpo test --production` lists Grace Hopper's path, which
//! production took and no test does, the busiest first, and nobody's,
//! which the tests take and production hasn't for 90 days; a path the
//! source doesn't have is counted apart. `jadpo approval --production`
//! says how much of what production used the change touches, and the
//! library of `acceptances.rs` the queries a change adds to a route, with
//! how many requests production sent it. The file is untrusted: anything
//! but aggregate numbers is refused, saying where, never what it held.

use std::path::Path;

use serde_json::Value;

use super::http::tempdir;
use super::path_ids::{APPLICATION, jadpo, project_at};

/// The route tests: Ada twice and nobody, and no new guest.
const TESTS: &str = "use lobby/types { Doorbell }

test \"welcomes Ada back\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Ada Lovelace\"
        }
    }
    assert response.status == 200
}

test \"welcomes Ada back again\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Ada Lovelace\"
        }
    }
    assert response.status == 200
}

test \"refuses nobody\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Nemo\"
        }
    }
    assert response.code == \"no_guest\"
}
";

/// Ada's path, Grace's and nobody's, as area 16 numbers them.
const ADA: (&str, &str) = ("2354", "pk_bf714e0857520468");
const GRACE: (&str, &str) = ("114", "pk_d5442fe42e9ae2fc");
const NOBODY: (&str, &str) = ("86", "pk_3df0b27971c13a61");

/// Ninety days of counts: Ada's and Grace's paths, none of nobody's, and
/// a path an older build took that this source doesn't have.
const NINETY_DAYS: &str = r#"{
  "from": "2026-09-01T00:00:00Z",
  "to": "2026-11-30T00:00:00Z",
  "paths": [
    { "path_key": "pk_bf714e0857520468", "path": "2354", "requests": 27412, "failed": 3, "last_seen": "2026-11-29T23:58:10Z" },
    { "path_key": "pk_d5442fe42e9ae2fc", "path": "114", "requests": 9318, "last_seen": "2026-11-29T23:41:52Z" },
    { "path_key": "pk_0a1b2c3d4e5f6071", "path": "5770", "requests": 1204 }
  ]
}
"#;

fn lobby() -> tempdir::Dir {
    let dir = tempdir::Dir::new("production-counts");
    project_at(dir.path(), APPLICATION);
    write(dir.path(), "domains/lobby/routes/lobby.test.jadpo", TESTS);
    let (code, out, err) = jadpo(dir.path(), &["records", "update"]);
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
    std::fs::write(path, text).expect("written");
}

fn row<'a>(out: &'a str, path: &str) -> &'a str {
    out.lines()
        .find(|line| {
            line.split_whitespace().nth(2) == Some(path)
                || line.split_whitespace().nth(1) == Some(path)
        })
        .unwrap_or_else(|| panic!("no row for path {path}:\n{out}"))
}

#[test]
fn test_lists_the_paths_production_took_that_no_test_takes() {
    let dir = lobby();
    write(dir.path(), "paths.json", NINETY_DAYS);
    let (code, out, err) = jadpo(dir.path(), &["test", "--production", "paths.json"]);
    assert_eq!(code, 0, "{out}{err}");
    // Grace's path, which no test takes, with its counts.
    assert!(out.contains("1 path production took has no test"), "{out}");
    let grace = row(&out, GRACE.0);
    assert!(grace.contains("POST /lobby"), "{grace}");
    assert!(grace.contains("9318"), "{grace}");
    assert!(grace.contains(GRACE.1), "{grace}");
    // Nobody's, which the tests take and production didn't.
    assert!(
        out.contains("1 path production hasn't used for 90 days"),
        "{out}"
    );
    let nobody = row(&out, NOBODY.0);
    assert!(nobody.contains("refuses nobody"), "{nobody}");
    assert!(nobody.contains(NOBODY.1), "{nobody}");
    // Ada's is tested and used.
    assert!(!out.contains(ADA.1), "{out}");
    assert!(
        out.contains(
            "traffic: 37934 requests in the 90 days to 2026-11-29; 1204 on paths this source doesn't have"
        ),
        "{out}"
    );
    assert!(out.contains("jadpo path dev 114"), "{out}");
    // The footer is the run's own.
    let footer = out
        .lines()
        .find(|line| line.contains("passed"))
        .unwrap_or_default();
    assert!(footer.contains("2 paths"), "{out}");
    // The number draws.
    let (code, drawn, err) = jadpo(dir.path(), &["path", "dev", GRACE.0]);
    assert_eq!(code, 0, "{drawn}{err}");
    assert!(drawn.contains(GRACE.1), "{drawn}");
}

#[test]
fn json_gives_the_same_lists() {
    let dir = lobby();
    write(dir.path(), "paths.json", NINETY_DAYS);
    let (code, out, err) = jadpo(
        dir.path(),
        &["test", "--production", "paths.json", "--json"],
    );
    assert_eq!(code, 0, "{out}{err}");
    let document: Value = serde_json::from_str(&out).expect("JSON");
    let production = &document["data"]["production"];
    assert_eq!(production["from"], "2026-09-01T00:00:00Z", "{production}");
    assert_eq!(production["to"], "2026-11-30T00:00:00Z");
    assert_eq!(production["days"], 90);
    assert_eq!(production["requests"], 37934);
    assert_eq!(
        production["untested"],
        serde_json::json!([{
            "route": "POST /lobby",
            "path": GRACE.0,
            "key": GRACE.1,
            "requests": 9318,
            "failed": 0,
        }])
    );
    assert_eq!(production["unusedJudged"], true);
    assert_eq!(
        production["unused"],
        serde_json::json!([{
            "route": "POST /lobby",
            "path": NOBODY.0,
            "key": NOBODY.1,
            "tests": ["refuses nobody"],
        }])
    );
    assert_eq!(
        production["unplaced"],
        serde_json::json!({ "paths": 1, "requests": 1204 })
    );
}

#[test]
fn a_week_of_counts_calls_no_path_unused() {
    let dir = lobby();
    write(
        dir.path(),
        "week.json",
        r#"{"from": "2026-11-23", "to": "2026-11-30", "paths": [
            {"path_key": "pk_d5442fe42e9ae2fc", "path": "114", "requests": 1100}
        ]}"#,
    );
    let (code, out, err) = jadpo(dir.path(), &["test", "--production", "week.json"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("1 path production took has no test"), "{out}");
    assert!(!out.contains("hasn't used"), "{out}");
    assert!(
        out.contains(
            "traffic: 1100 requests in the 7 days to 2026-11-29, too few days to call a path unused for 90"
        ),
        "{out}"
    );
    let (_, out, _) = jadpo(dir.path(), &["test", "--production", "week.json", "--json"]);
    let document: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(document["data"]["production"]["unusedJudged"], false);
    assert!(document["data"]["production"].get("unused").is_none());
}

#[test]
fn anything_but_aggregate_counts_is_refused_without_echoing_it() {
    let dir = lobby();
    write(
        dir.path(),
        "paths.json",
        r#"{"from": "2026-11-23", "to": "2026-11-30", "paths": [
            {"path_key": "pk_d5442fe42e9ae2fc", "path": "114", "requests": 3,
             "email": "ada@example.com"}
        ]}"#,
    );
    let (code, out, err) = jadpo(dir.path(), &["test", "--production", "paths.json"]);
    assert_ne!(code, 0, "{out}{err}");
    let said = format!("{out}{err}");
    assert!(said.contains("cli.production_counts"), "{said}");
    assert!(said.contains("`paths[0]`"), "{said}");
    assert!(said.contains("`email`"), "{said}");
    assert!(!said.contains("ada@example.com"), "{said}");
    // Nothing ran.
    assert!(!said.contains("passed"), "{said}");
    let (code, out, err) = jadpo(dir.path(), &["test", "--production", "missing.json"]);
    assert_ne!(code, 0);
    assert!(format!("{out}{err}").contains("cli.production_counts"));
    let (code, out, err) = jadpo(
        dir.path(),
        &["test", "--production", "paths.json", "--watch"],
    );
    assert_ne!(code, 0);
    assert!(format!("{out}{err}").contains("cli.production_counts"));
    write(dir.path(), "ok.json", NINETY_DAYS);
    let (code, out, err) = jadpo(dir.path(), &["test", "--production", "ok.json", "--watch"]);
    assert_ne!(code, 0);
    assert!(
        format!("{out}{err}").contains("cli.test_arguments"),
        "{out}{err}"
    );
}

/// The lobby on `main`, then a branch that changes what Ada is told.
fn changed_lobby(name: &str) -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("production-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    project_at(&root, APPLICATION);
    let (code, out, err) = jadpo(&root, &["records", "update"]);
    assert_eq!(code, 0, "{out}{err}");
    crate::acceptances::git(&root, &["init", "-q"]);
    crate::acceptances::git(&root, &["add", "-A"]);
    crate::acceptances::git(&root, &["commit", "-q", "-m", "The lobby"]);
    crate::acceptances::git(&root, &["checkout", "-q", "-b", "change"]);
    crate::acceptances::edit(
        &root,
        "domains/lobby/actions/welcome_guest.jadpo",
        "return \"Welcome back\"",
        "return \"Welcome back, Ada\"",
    );
    root
}

/// A week of the lobby's traffic: mostly nobody, rung by a bot.
const WEEK: &str = r#"{
  "from": "2026-11-23T00:00:00Z",
  "to": "2026-11-30T00:00:00Z",
  "paths": [
    { "path_key": "pk_3df0b27971c13a61", "path": "86", "requests": 6200, "failed": 6200 },
    { "path_key": "pk_bf714e0857520468", "path": "2354", "requests": 2700, "failed": 12 },
    { "path_key": "pk_d5442fe42e9ae2fc", "path": "114", "requests": 1100 }
  ]
}
"#;

#[test]
fn approval_says_how_much_of_what_production_uses_the_change_touches() {
    let root = changed_lobby("approval-traffic");
    write(&root, "paths.json", WEEK);
    let output = crate::acceptances::jadpo(&root, &["approval", "--production", "paths.json"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stdout.contains(
            "traffic: touches paths that served 38% of requests in the 7 days to 2026-11-29; one failed 12 times"
        ),
        "{}",
        output.stdout
    );
    let output =
        crate::acceptances::jadpo(&root, &["approval", "--production", "paths.json", "--json"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    let production = &document["data"]["production"];
    assert_eq!(production["requests"], 10000, "{production}");
    assert_eq!(production["days"], 7);
    let touched = &production["touched"];
    assert_eq!(touched["requests"], 3800, "{touched}");
    assert_eq!(touched["failed"], 12);
    assert_eq!(touched["failing_paths"], 1);
    let paths = touched["paths"].as_array().expect("paths");
    let keys: Vec<&str> = paths.iter().filter_map(|p| p["key"].as_str()).collect();
    assert_eq!(keys, [ADA.1, GRACE.1], "{touched}");
    assert_eq!(paths[0]["path"], ADA.0);
    assert_eq!(paths[0]["route"], "POST /lobby");
    assert_eq!(
        paths[0]["changed"],
        serde_json::json!(["lobby.salutation_for"])
    );
    assert_eq!(
        production["unplaced"],
        serde_json::json!({ "paths": 0, "requests": 0 })
    );
    // The lobby sends no query.
    assert_eq!(document["data"]["queries"], serde_json::json!([]));
    let markdown =
        std::fs::read_to_string(root.join("build/review/approval.md")).expect("the report");
    assert!(markdown.contains("## What production uses"), "{markdown}");
    assert!(
        markdown.contains(
            "| `POST /lobby` | 2354 `pk_bf714e0857520468` | 2700 | 12 | `lobby.salutation_for` |"
        ),
        "{markdown}"
    );
    // The page carries the same, with the terminal's sentence.
    let page = crate::review_page::data_at(&root);
    assert_eq!(&page["report"]["production"], production);
    assert_eq!(
        page["said"]["traffic"],
        "touches paths that served 38% of requests in the 7 days to 2026-11-29; one failed 12 times"
    );
    assert!(page["said"].get("queries").is_none(), "{}", page["said"]);
    // Without counts, nothing is said of production.
    let output = crate::acceptances::jadpo(&root, &["approval", "--json"]);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    assert!(document["data"].get("production").is_none());
    let page = crate::review_page::data_at(&root);
    assert!(page["report"].get("production").is_none());
    assert!(page["said"].get("traffic").is_none(), "{}", page["said"]);
    // A file that isn't counts stops it before anything is built.
    write(&root, "bad.json", "{\"paths\": []}");
    let output = crate::acceptances::jadpo(&root, &["approval", "--production", "bad.json"]);
    assert_ne!(output.code, 0);
    assert!(
        format!("{}{}", output.stdout, output.stderr).contains("cli.production_counts"),
        "{}",
        output.stdout
    );
}

/// Each route's place in `jadpo dev`'s route table, by its label: the
/// number of a request that stopped before its action, or of a route that
/// runs none.
fn places(root: &Path) -> Vec<String> {
    let loaded = jadpo_db::load(root);
    jadpo_plan::Plan::build(&loaded.db, loaded.project)
        .flow_routes()
        .iter()
        .map(|route| {
            route
                .id
                .strip_prefix("route ")
                .unwrap_or(&route.id)
                .to_string()
        })
        .collect()
}

#[test]
fn approval_says_the_queries_a_change_adds_the_busiest_route_first() {
    let root = crate::acceptances::library("production-queries");
    crate::acceptances::edit(
        &root,
        "domains/lending/actions/borrow.jadpo",
        "    var book: Book = attempt Book.get(book_id)\n    assert book.id == book_id\n",
        "    var book: Book = attempt Book.get(book_id)\n    var again: Book = attempt Book.get(book_id)\n    assert book.id == again.id\n",
    );
    let output = crate::acceptances::jadpo(&root, &["approval"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output
            .stdout
            .contains("queries: adds 1 to POST /books/{book_id}/borrow\n"),
        "{}",
        output.stdout
    );
    // The requests that stopped before borrowing, which signed in with no
    // token, and the catalogue's, as production counted them.
    let places = places(&root);
    let borrow = places
        .iter()
        .position(|label| label == "POST /books/{book_id}/borrow")
        .expect("the borrow route");
    let catalogue = places
        .iter()
        .position(|label| label == "GET /books")
        .expect("the catalogue");
    let key = |number: usize| {
        let (code, out, err) = jadpo(&root, &["path", "dev", &number.to_string(), "--json"]);
        assert_eq!(code, 0, "{out}{err}");
        let document: Value = serde_json::from_str(&out).expect("JSON");
        document["data"]["key"].as_str().expect("a key").to_string()
    };
    write(
        &root,
        "paths.json",
        &format!(
            r#"{{"from": "2026-11-23", "to": "2026-11-30", "paths": [
                {{"path_key": "{}", "path": "{borrow}", "requests": 4210, "failed": 4210}},
                {{"path_key": "{}", "path": "{catalogue}", "requests": 31877}}
            ]}}"#,
            key(borrow),
            key(catalogue)
        ),
    );
    let output =
        crate::acceptances::jadpo(&root, &["approval", "--production", "paths.json", "--json"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    assert_eq!(
        document["data"]["queries"],
        serde_json::json!([{
            "runs": "route",
            "name": "POST /books/{book_id}/borrow",
            "before": 1,
            "after": 2,
            "requests": 4210,
        }])
    );
    let page = crate::review_page::data_at(&root);
    assert_eq!(page["report"]["queries"], document["data"]["queries"]);
    assert_eq!(
        page["said"]["queries"],
        "adds 1 to POST /books/{book_id}/borrow (4210 requests)"
    );
    // Neither path runs what changed: one stopped before the action, the
    // other runs only the query.
    assert_eq!(document["data"]["production"]["touched"]["requests"], 0);
    let output = crate::acceptances::jadpo(&root, &["approval", "--production", "paths.json"]);
    assert!(
        output
            .stdout
            .contains("queries: adds 1 to POST /books/{book_id}/borrow (4210 requests)"),
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("traffic: touches no path production took in the 7 days to 2026-11-29"),
        "{}",
        output.stdout
    );
}
