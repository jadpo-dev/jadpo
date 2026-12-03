//! Production incidents after the code has changed (area 17; area 18,
//! "Production builds" and "Stable identity"; chunk E0e). An order's
//! points overflow in `price_line`, which a later commit changes and a
//! later one renames to `line_price`. `jadpo incident` reads the
//! deployable's `operation.failed` event out of the log text it sits in,
//! rebuilds the build that ran from the commit its stamp names, checks
//! the build id, shows the line there, and follows the declaration by its
//! stable identity to where it is now; it says when it changed, was
//! removed or was split, and when the build can't be rebuilt.
//!
//! The events here are written as the deployable writes them, with the
//! build id `jadpo check` works out; `deployable.rs` and
//! `workers/incident.rs` take the same event from a compiled deployable
//! on each target and give it to the command. The log text is untrusted:
//! nothing in it reaches the screen, git or the disk unless it is of the
//! form the runtime writes.

use std::path::Path;
use std::process::Command;

use jadpo_cli::run;
use jadpo_term::Environment;
use serde_json::Value;

use super::http::tempdir;

/// This `jadpo`'s version, which a build it makes is stamped with.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The shop's files at its first commit, its one deployable built for
/// `target`: `native`, or `wasm` with the rate-limiting binding a Worker
/// counts in.
pub(crate) fn project_at(root: &Path, target: &str) {
    // Only this run's files: an earlier run's rename would add its own.
    for folder in ["domains", "database", ".git"] {
        let _ = std::fs::remove_dir_all(root.join(folder));
    }
    let limits = if target == "wasm" {
        "    connections: {\n        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n    }\n    rate_limits: {\n        store: limits\n    }\n"
    } else {
        ""
    };
    let application = format!(
        "application {{\n{limits}    deployables: {{\n        shop: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n}}\n"
    );
    let files = [
        (".gitignore", "build/\nevent.json\n".to_string()),
        ("app.jadpo", application),
        (
            "policy.jadpo",
            "use ordering\n\npolicy {\n    actions: {\n        ordering.place_order: [Access.public]\n    }\n}\n"
                .to_string(),
        ),
        (
            "domains/ordering/types/points.jadpo",
            "/// Loyalty points.\ntype Points = Int {}\n".to_string(),
        ),
        (
            "domains/ordering/types/quantity.jadpo",
            "/// How many of something.\ntype Quantity = Int {}\n".to_string(),
        ),
        (
            "domains/ordering/types/new_order.jadpo",
            "use ordering/types { Points, Quantity }\n\n/// What a caller sends to price an order of one line.\ntype NewOrder = Input {\n    quantity: Quantity\n    points_each: Points\n}\n"
                .to_string(),
        ),
        (
            "domains/ordering/types/order_total.jadpo",
            "use ordering/types { Points }\n\n/// What an order earns.\ntype OrderTotal = Output {\n    points: Points\n}\n"
                .to_string(),
        ),
        ("domains/ordering/actions/price_line.jadpo", PRICE_LINE.to_string()),
        (
            "domains/ordering/actions/place_order.jadpo",
            "use ordering/types { NewOrder, OrderTotal, Points }\nuse ordering/actions { price_line }\n\n/// Prices an order. It stores nothing.\n///\n/// Each line is priced on its own, so that a\n/// line's price can be checked alone, and the\n/// order's total is what its lines add up to.\n/// An order of one line is priced as that line.\naction place_order(order: NewOrder) -> OrderTotal {\n    var line: Points = price_line(order)\n    return OrderTotal {\n        points: line\n    }\n}\n"
                .to_string(),
        ),
        (
            "domains/ordering/routes/orders.jadpo",
            "use ordering/types { NewOrder, OrderTotal }\nuse ordering/actions { place_order }\n\n/// Orders.\nroutes Orders {\n    prefix: /orders\n\n    POST / {\n        authentication: RouteAuthentication.none\n        input: NewOrder\n        output: OrderTotal\n        run: place_order(input)\n    }\n}\n"
                .to_string(),
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text).expect("written");
        }
    }
    jadpo(root, &["records", "update"]);
    git(root, &["init", "-q"]);
    commit(root, "Price each line");
}

/// The line that overflows is the sixth.
const PRICE_LINE: &str = "use ordering/types { NewOrder, Points }\n\n/// What one line of an order earns, in hundredths of a point.\naction price_line(order: NewOrder) -> Points {\n    var each: Points = Points(order.quantity * order.points_each)\n    return Points(each * 100)\n}\n";

/// The order that overflows: a point is a hundred hundredths, and a
/// hundred times this is past the largest `Int`.
pub(crate) const OVERFLOWING: &str = "{\"quantity\": 1, \"points_each\": 100000000000000000}";

/// The event's frames, as area 17's fault shows them.
pub(crate) const STACK: [&str; 3] = [
    "domains/ordering/actions/price_line.jadpo:6  action price_line",
    "domains/ordering/actions/place_order.jadpo:11  action place_order",
    "domains/ordering/routes/orders.jadpo:8  route POST /orders",
];

/// Runs git in `root` as no one in particular, with nothing of this
/// machine's own settings, at a fixed time, so a commit's name is the
/// same each run.
fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Shop")
        .env("GIT_AUTHOR_EMAIL", "shop@example.test")
        .env("GIT_COMMITTER_NAME", "Shop")
        .env("GIT_COMMITTER_EMAIL", "shop@example.test")
        .env("GIT_AUTHOR_DATE", "2026-11-30T10:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-11-30T10:00:00Z")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Commits everything; the commit's name.
fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

/// `jadpo` with `args` in `root`, which must succeed.
fn jadpo(root: &Path, args: &[&str]) -> jadpo_cli::Output {
    let output = jadpo_any(root, args);
    assert_eq!(
        output.code, 0,
        "{args:?}: {}{}",
        output.stdout, output.stderr
    );
    output
}

fn jadpo_any(root: &Path, args: &[&str]) -> jadpo_cli::Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &Environment::empty().with_cwd(root))
}

/// What the code does after the build that ran: a commit guarding an
/// empty order, which moves the line down, then `jadpo rename`, which
/// renames the action and its file. Each commit's name.
pub(crate) fn changed_since(root: &Path) -> [String; 2] {
    let file = root.join("domains/ordering/actions/price_line.jadpo");
    let guarded = PRICE_LINE.replace(
        "Points {\n    var each",
        "Points {\n    if (order.quantity == 0) {\n        return Points(0)\n    }\n    var each",
    );
    std::fs::write(&file, guarded).expect("written");
    jadpo(root, &["check"]);
    let guarded = commit(root, "Guard an empty order");
    jadpo(root, &["rename", "price_line", "line_price"]);
    jadpo(root, &["check"]);
    let renamed = commit(root, "Rename price_line to line_price");
    [guarded, renamed]
}

/// The build id `jadpo check` gives the shop now, as a deployable built
/// now is stamped.
fn build_id(root: &Path) -> String {
    jadpo(root, &["check"]);
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("build/manifest.json")).expect("the manifest"),
    )
    .expect("JSON");
    manifest["deployables"]["shop"]["build"]
        .as_str()
        .expect("a build id")
        .to_string()
}

/// The way the overflowing order goes through the shop's build: into
/// `place_order`, into `price_line`, and stopped at its sixth line.
pub(crate) const PATH: &str = "682";

/// The event a deployable built at `commit` as `build` logs for the
/// overflowing order, as one line of JSON.
fn event(build: &str, commit: &str, target: &str) -> String {
    serde_json::json!({
        "event": "operation.failed",
        "classification": "int_overflow",
        "cause": null,
        "route": "POST /orders",
        "request_id": "req_0b1e5c",
        "path": PATH,
        "path_key": "pk_cd259c91f08f6bb1",
        "bug_in_jadpo": false,
        "report": null,
        "build": build,
        "commit": commit,
        "modified": false,
        "compiler": VERSION,
        "deployable": "shop",
        "target": target,
        "stack": STACK,
    })
    .to_string()
}

/// `jadpo incident event.json` in `root`, `text` the file, in plain
/// output.
pub(crate) fn explained(root: &Path, text: &str) -> jadpo_cli::Output {
    std::fs::write(root.join("event.json"), text).expect("written");
    jadpo_any(root, &["incident", "event.json"])
}

/// What the command says of the overflow once the code has changed and
/// been renamed: area 17's incident screen, its path `path` drawn against
/// the build as `jadpo path` draws it.
pub(crate) fn expected(build: &str, commit: &str, request: &str, path: &str) -> String {
    expected_with(build, commit, request, path, "")
}

/// [`expected`], the build rebuilt `with` another release
/// (` with jadpo 0.5.0`).
fn expected_with(build: &str, commit: &str, request: &str, path: &str, with: &str) -> String {
    let short = &commit[..7];
    format!(
        "fault  int_overflow in action price_line
  build     {build} from {short}, rebuilt{with} and it matches
  then      domains/ordering/actions/price_line.jadpo:6
         5 |     var each: Points = Points(order.quantity * order.points_each)
         6 |     return Points(each * 100)
           |     ^^^^^^^^^^^^^^^^^^^^^^^^^ int_overflow
         7 | }}
  now       domains/ordering/actions/line_price.jadpo:9
            changed in 2 commits since {short}
            renamed from `price_line`
  path      POST /orders  path {path} · pk_cd259c91f08f6bb1
    route     domains/ordering/routes/orders.jadpo:8
    action    place_order             domains/ordering/actions/place_order.jadpo:10
      action    price_line              domains/ordering/actions/price_line.jadpo:4
        stopped   :6  arithmetic
      stopped   :11  action price_line
  request   {request}

next: jadpo test new --from-event event.json  captures it as a test
"
    )
}

/// The shop at its first commit in a folder of its own: the folder, the
/// commit, and the build id a deployable built from it carries.
fn shop() -> (tempdir::Dir, String, String) {
    let dir = tempdir::Dir::new("incident");
    project_at(dir.path(), "native");
    let commit = git(dir.path(), &["rev-parse", "HEAD"]);
    let build = build_id(dir.path());
    (dir, commit, build)
}

#[test]
fn a_fault_names_its_line_then_and_now_after_a_change_and_a_rename() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    changed_since(root);
    // As a platform hands it over: a timestamp and a stream before it.
    let text = format!(
        "2026-11-30T10:02:11.402Z stdout F {}\n",
        event(&build, &commit, "native")
    );
    let output = explained(root, &text);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(output.stdout, expected(&build, &commit, "req_0b1e5c", PATH));
    // Each commit is built once, and kept.
    assert!(root.join(format!("build/incident/{commit}.json")).exists());
    let again = explained(root, &text);
    assert_eq!(again.stdout, output.stdout);

    let json = jadpo_any(root, &["incident", "event.json", "--json"]);
    let document: Value = serde_json::from_str(&json.stdout).expect("JSON");
    let incident = &document["data"]["incidents"][0];
    assert_eq!(incident["code"], "int_overflow");
    assert_eq!(incident["in"], "action price_line");
    assert_eq!(incident["build"]["rebuilt"], "matches");
    assert_eq!(incident["then"]["line"], 6);
    assert_eq!(incident["now"]["state"], "changed");
    assert_eq!(
        incident["now"]["file"],
        "domains/ordering/actions/line_price.jadpo"
    );
    assert_eq!(incident["now"]["line"], 9);
    assert_eq!(incident["now"]["commits"], 2);
    assert_eq!(incident["now"]["renamedFrom"], "price_line");
    assert_eq!(
        incident["path"],
        serde_json::json!(["POST /orders", "place_order", "price_line"])
    );
    // The path as `jadpo path --json` gives it, against the build.
    assert_eq!(incident["pathNumber"], PATH);
    assert_eq!(incident["pathKey"], "pk_cd259c91f08f6bb1");
    assert_eq!(incident["drawn"]["key"], "pk_cd259c91f08f6bb1");
    assert_eq!(incident["drawn"]["build"], build.as_str());
    assert_eq!(incident["drawn"]["frame"]["name"], "place_order");
    assert_eq!(
        incident["drawn"]["frame"]["steps"][0]["frame"]["name"],
        "price_line"
    );
}

#[test]
fn an_unchanged_line_is_followed_where_the_declaration_moved() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    // Two lines of description above it move it down, and change nothing
    // it does.
    let file = root.join("domains/ordering/actions/price_line.jadpo");
    std::fs::write(
        &file,
        PRICE_LINE.replace(
            "/// What one line",
            "/// Points are earned per line, never per order.\n///\n/// What one line",
        ),
    )
    .expect("written");
    commit_checked(root, "Describe it");
    let output = explained(root, &event(&build, &commit, "native"));
    let short = &commit[..7];
    assert!(
        output.stdout.contains(&format!(
            "  now       domains/ordering/actions/price_line.jadpo:8\n            unchanged since {short}\n"
        )),
        "{}",
        output.stdout
    );
}

fn commit_checked(root: &Path, message: &str) -> String {
    jadpo(root, &["check"]);
    commit(root, message)
}

#[test]
fn a_line_split_out_into_a_new_function_is_said_to_be_split() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    // The line moves to a helper of the action's own file.
    std::fs::write(
        root.join("domains/ordering/actions/price_line.jadpo"),
        PRICE_LINE.replace("    return Points(each * 100)", "    return in_hundredths(each)")
            + "\n/// Points in hundredths of a point.\nfunction in_hundredths(each: Points) -> Points {\n    return Points(each * 100)\n}\n",
    )
    .expect("written");
    commit_checked(root, "Split out the hundredths");
    let output = explained(root, &event(&build, &commit, "native"));
    let short = &commit[..7];
    assert!(
        output.stdout.contains(&format!(
            "  now       domains/ordering/actions/price_line.jadpo:11\n            split since {short}: the line is now in function in_hundredths\n"
        )),
        "{}{}",
        output.stdout,
        output.stderr
    );
}

#[test]
fn a_removed_declaration_is_said_to_be_removed() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    std::fs::remove_file(root.join("domains/ordering/actions/price_line.jadpo")).expect("removed");
    std::fs::write(
        root.join("domains/ordering/actions/place_order.jadpo"),
        "use ordering/types { NewOrder, OrderTotal, Points }\n\n/// Prices an order. It stores nothing.\naction place_order(order: NewOrder) -> OrderTotal {\n    return OrderTotal {\n        points: Points(order.quantity * order.points_each)\n    }\n}\n",
    )
    .expect("written");
    commit_checked(root, "Price the order whole");
    let output = explained(root, &event(&build, &commit, "native"));
    let short = &commit[..7];
    assert!(
        output.stdout.contains(&format!(
            "  now       removed since {short}: nothing has its identity now\n"
        )),
        "{}{}",
        output.stdout,
        output.stderr
    );
}

/// A build that can't be rebuilt is said to be so, and the frames, which
/// the event carries, are still named.
#[test]
fn a_build_that_cant_be_rebuilt_says_why() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    let short = &commit[..7];
    let line = event(&build, &commit, "native");
    let cases = [
        (
            line.replace("\"modified\":false", "\"modified\":true"),
            format!(
                "  build     {build} from a modified tree at {short}\n            only that tree explains it, so it isn't rebuilt\n"
            ),
        ),
        (
            line.replace(&commit, "0123456789abcdef0123456789abcdef01234567"),
            format!(
                "  build     {build} from 0123456\n            this repository doesn't hold the commit: run `git fetch`, then this again\n"
            ),
        ),
        (
            line.replace(
                &format!("\"compiler\":\"{}\"", VERSION),
                "\"compiler\":\"0.0.1\"",
            ),
            format!(
                "  build     {build} from {short}\n            built by jadpo 0.0.1, not this {}, so its id can't be checked\n            jadpo 0.0.1 couldn't be fetched: there is no cache folder to keep",
                VERSION
            ),
        ),
    ];
    for (text, said) in cases {
        let output = explained(root, &text);
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert!(
            output.stdout.contains(&said),
            "{said}\n---\n{}",
            output.stdout
        );
        assert!(
            output.stdout.contains(&format!(
                "  path      POST /orders → place_order → price_line\n            path {PATH} isn't drawn: its build couldn't be rebuilt\n"
            )),
            "{}",
            output.stdout
        );
    }
}

/// A build made by another release of Jadpo is rebuilt with that release,
/// fetched as the launcher fetches a pinned one (here, kept already: a
/// stand-in that is this `jadpo`), so its id is checked and its path
/// drawn as that release draws it; the rebuild is kept like any other.
#[cfg(unix)]
#[test]
fn a_build_another_release_made_is_rebuilt_with_it_and_its_path_drawn() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    changed_since(root);
    let older = older_release();
    let cache = tempdir::Dir::new("incident-releases");
    keep_release(cache.path(), &older);
    let text = event(&build, &commit, "native").replace(
        &format!("\"compiler\":\"{VERSION}\""),
        &format!("\"compiler\":\"{older}\""),
    );
    std::fs::write(root.join("event.json"), &text).expect("written");
    let env = Environment::empty()
        .with_cwd(root)
        .with_var("XDG_CACHE_HOME", &cache.path().display().to_string());
    let args: Vec<String> = ["incident", "event.json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let output = run(&args, &env);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(
        output.stdout,
        expected_with(
            &build,
            &commit,
            "req_0b1e5c",
            PATH,
            &format!(" with jadpo {older}")
        )
    );
    let kept: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(format!("build/incident/{commit}.json"))).expect("kept"),
    )
    .expect("JSON");
    assert_eq!(kept["compiler"], older.as_str());
    // The commit's files were written apart to be rebuilt, and are gone.
    assert!(
        !std::env::temp_dir()
            .join(format!(
                "jadpo-incident-{}-{}",
                std::process::id(),
                &commit[..7]
            ))
            .exists()
    );
    let json = run(&[args.clone(), vec!["--json".to_string()]].concat(), &env);
    let document: Value = serde_json::from_str(&json.stdout).expect("JSON");
    let incident = &document["data"]["incidents"][0];
    assert_eq!(incident["build"]["rebuilt"], "matches");
    assert_eq!(incident["build"]["rebuiltWith"], older.as_str());
    assert_eq!(incident["drawn"]["key"], "pk_cd259c91f08f6bb1");
}

/// A number that isn't a path of the build is said not to be drawn, and
/// why, and the callables the event names are still its path.
#[test]
fn a_path_the_build_doesnt_have_is_said_not_to_be_drawn() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    let text =
        event(&build, &commit, "native").replace(&format!("\"path\":\"{PATH}\""), "\"path\":\"4\"");
    let output = explained(root, &text);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(
        output.stdout.contains(&format!(
            "  path      POST /orders → place_order → price_line\n            path 4 isn't drawn: it is past every path through `{build}"
        )),
        "{}",
        output.stdout
    );
}

/// A release before this one: the line before's first, or this line's
/// patch before.
#[cfg(unix)]
fn older_release() -> String {
    let parts: Vec<u64> = VERSION
        .split('.')
        .map(|part| part.parse().expect("a number"))
        .collect();
    match parts.as_slice() {
        [major, minor, patch] if *patch > 0 => format!("{major}.{minor}.{}", patch - 1),
        [major, minor, _] if *minor > 0 => format!("{major}.{}.0", minor - 1),
        [major, _, _] => format!("{}.0.0", major.saturating_sub(1)),
        _ => panic!("{VERSION}"),
    }
}

/// Keeps release `version` in the cache folder `cache` as the launcher
/// keeps one it fetched: a stand-in that runs this `jadpo`.
#[cfg(unix)]
fn keep_release(cache: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt;
    let binary = cache.join(format!("jadpo/releases/{version}/jadpo"));
    std::fs::create_dir_all(binary.parent().expect("a folder")).expect("kept");
    std::fs::write(
        &binary,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", env!("CARGO_BIN_EXE_jadpo")),
    )
    .expect("kept");
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("runs");
}

/// Events inside other log text are found and grouped by request: the
/// requests that ended at one place are one block, each request counted
/// once, and a failure the app declares is a block of its own.
#[test]
fn events_are_found_in_log_text_and_grouped_by_request() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    let one = event(&build, &commit, "native");
    let two = one.replace("req_0b1e5c", "req_77aa01");
    let failure = format!(
        "{{\"event\":\"failure.rejected\",\"code\":\"order_closed\",\"kind\":\"conflict\",\"site\":\"domains/ordering/actions/place_order.jadpo:11\",\"trace\":[\"action place_order\",\"route POST /orders\"],\"request_id\":\"req_9c3d02\",\"build\":\"{build}\",\"commit\":\"{commit}\",\"modified\":false,\"compiler\":\"{}\",\"internal\":{{}}}}",
        VERSION
    );
    let text = format!(
        "Nov 30 10:02:11 web-1 shop[812]: {one}\nNov 30 10:02:11 web-1 shop[812]: {{\"event\":\"runtime.ticked\"}}\nsomething else entirely\n{two}\n{one}\n{}\n",
        serde_json::json!({ "outcome": "ok", "logs": [{ "message": [failure] }] })
    );
    let output = explained(root, &text);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(
        output
            .stdout
            .matches("fault  int_overflow in action price_line")
            .count(),
        1,
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("  requests  req_0b1e5c, req_77aa01\n"),
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("failed  order_closed in action place_order\n"),
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("  path      POST /orders → place_order\n"),
        "{}",
        output.stdout
    );
}

/// Production's log text is untrusted: what isn't of the form the
/// runtime writes is left out, so no escape sequence reaches the terminal
/// and nothing reaches git but a commit's name and a project's path.
#[test]
fn log_text_is_never_run_followed_or_shown_as_it_came() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    let pwned = root.join("pwned");
    let hostile = event(&build, &commit, "native")
        .replace(
            "\"req_0b1e5c\"",
            "\"req_\\u001b[2J\\u001b]8;;https://example.test\\u0007x\"",
        )
        .replace(
            &format!("\"commit\":\"{commit}\""),
            &format!("\"commit\":\"--output={}\"", pwned.display()),
        )
        .replace(
            "\"domains/ordering/actions/price_line.jadpo:6  action price_line\"",
            "\"../../../etc/passwd.jadpo:6  action price_line\",\"domains/ordering/actions/price_line.jadpo:6  action price_line\\u001b[31m\"",
        );
    let output = explained(root, &hostile);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(!output.stdout.contains('\u{1b}'), "{:?}", output.stdout);
    assert!(!output.stdout.contains("passwd"), "{}", output.stdout);
    assert!(!pwned.exists());
    // What was of the right form is still explained.
    assert!(
        output
            .stdout
            .starts_with("fault  int_overflow in action place_order\n"),
        "{}",
        output.stdout
    );
}

#[test]
fn text_with_no_event_and_wrong_arguments_are_refused() {
    let (dir, _, _) = shop();
    let root = dir.path();
    let output = explained(
        root,
        "2026-11-30 listening on :8080\n{\"event\":\"runtime.started\"}\n",
    );
    assert_eq!(output.code, 2, "{}", output.stdout);
    assert!(
        output.stderr.contains("cli.incident_invalid"),
        "{}",
        output.stderr
    );
    for args in [
        &["incident", "a.json", "b.json"][..],
        &["incident", "missing.json"],
        // No terminal to paste into.
        &["incident"],
    ] {
        let output = jadpo_any(root, args);
        assert_eq!(output.code, 2, "{args:?}: {}", output.stdout);
        assert!(
            output.stderr.contains("cli.incident_arguments"),
            "{args:?}: {}",
            output.stderr
        );
    }
}

/// The commit the project at `root` is at.
pub(crate) fn head(root: &Path) -> String {
    git(root, &["rev-parse", "HEAD"])
}

/// What a compiled deployable logged for the overflowing order: area 17's
/// fault, its frames rewritten to the `.jadpo` lines, stamped with the
/// build and its commit, and holding no value from the request.
pub(crate) fn logged_fault(event: &Value, target: &str, commit: &str) {
    assert_eq!(event["event"], "operation.failed", "{event}");
    assert_eq!(event["classification"], "int_overflow", "{event}");
    assert_eq!(event["route"], "POST /orders", "{event}");
    assert_eq!(event["stack"], serde_json::json!(STACK), "{event}");
    assert_eq!(event["commit"], commit, "{event}");
    assert_eq!(event["modified"], false, "{event}");
    assert_eq!(event["target"], target, "{event}");
    assert_eq!(event["deployable"], "shop", "{event}");
    assert_eq!(event["compiler"], VERSION, "{event}");
    assert!(
        event["build"]
            .as_str()
            .is_some_and(|id| id.starts_with("b_")),
        "{event}"
    );
    let text = event.to_string();
    assert!(!text.contains("100000000000000000"), "a value: {text}");
}

/// The page's fault and incident screen from a native deployable (chunk
/// E0e): built from the shop's first commit, it answers the overflowing
/// order 500 and logs the fault with its `.jadpo` frames; after the code
/// has changed and been renamed, `jadpo incident` explains that line of
/// its log as area 17 shows. The project is in a folder of its own, so
/// nothing an earlier run kept in its `build/` is read; its build shares
/// the cache, whose compiled runtime doesn't depend on where it is.
#[test]
fn a_native_deployables_fault_is_explained_after_the_code_has_changed() {
    let dir = tempdir::Dir::new("incident-native");
    let root = dir.path().to_path_buf();
    project_at(&root, "native");
    let commit = head(&root);
    let args: Vec<String> = ["build", "--json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let built = run(
        &args,
        &super::deployable::at(&root, &super::deployable::shared_cache()),
    );
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let binary = root.join("build/target/shop/shop");
    let (mut child, lines) =
        super::deployable::start(&binary, &[("HOST", "127.0.0.1"), ("PORT", "0")]);
    let started = super::deployable::next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let (status, body) = super::deployable::exchange(&address, "POST", "/orders", OVERFLOWING);
    assert_eq!(status, 500, "{body}");
    assert!(body.contains("internal_fault"), "{body}");
    let fault = loop {
        let event = super::deployable::next(&lines, 30);
        if event["event"] == "operation.failed" {
            break event;
        }
    };
    logged_fault(&fault, "native", &commit);
    let _ = child.kill();
    let _ = child.wait();
    changed_since(&root);
    let output = explained(&root, &format!("{fault}\n"));
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let build = fault["build"].as_str().expect("its build");
    let request = fault["request_id"].as_str().expect("its request");
    let path = fault["path"].as_str().expect("its path");
    assert_eq!(output.stdout, expected(build, &commit, request, path));
}

/// A build another `jadpo` of this same version kept, as a compiler
/// rebuilt during development does, isn't taken for this one's: its
/// build ids can differ, so the commit is rebuilt, and kept again as
/// this compiler's.
#[test]
fn a_build_kept_by_another_compiler_of_this_version_is_rebuilt() {
    let (dir, commit, build) = shop();
    let root = dir.path();
    changed_since(root);
    let text = format!("{}\n", event(&build, &commit, "native"));
    let first = explained(root, &text);
    assert_eq!(first.code, 0, "{}{}", first.stdout, first.stderr);
    let file = root.join(format!("build/incident/{commit}.json"));
    let read = || -> Value {
        serde_json::from_str(&std::fs::read_to_string(&file).expect("kept")).expect("JSON")
    };
    let mine = read();
    assert_eq!(mine["compiler"], VERSION);
    // What another binary of this version kept: its own build id.
    let mut other = mine.clone();
    other["builds"] = serde_json::json!([["shop", "b_000000000000"]]);
    other["rebuiltBy"] = serde_json::json!(format!("{VERSION}-another"));
    std::fs::write(&file, format!("{other}\n")).expect("written");
    let output = explained(root, &text);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(output.stdout, expected(&build, &commit, "req_0b1e5c", PATH));
    assert_eq!(read(), mine);
}
