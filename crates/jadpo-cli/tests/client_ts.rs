//! `jadpo client ts` (area 7, "A TypeScript client"; area 14, `jadpo
//! client`; chunk F4).
//!
//! - The market (`tests/fixtures/client-ts-market/`), an app with every
//!   shape a client meets: pages, a Decimal, a large Int, an enum with
//!   fields, a header field, a passkey-confirmed route, a file slot and a
//!   model's stream. Its client is compared with its golden copy
//!   (`tests/goldens/client-ts/market/`; `JADPO_BLESS=1` rewrites it), and
//!   `market.test.mjs` beside it drives that copy with an injected fetch on
//!   Node and on Bun.
//! - The golden todo's web client (`benchmarks/golden-todo/web/`): its
//!   committed client is what the command writes now, and its test runs on
//!   Node and on Bun against the app under `jadpo dev`, on live PostgreSQL
//!   (`JADPO_SKIP_POSTGRES=1` skips it).
//! - The command's refusals (`cli.client_arguments`), and in a repository a
//!   client edited by hand (`client.edited`) or left behind by a change to
//!   its API.
//!
//! Node and Bun are the ones on the `PATH`; outside CI a missing one is
//! said and skipped.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::http::{Dev, jadpo, tempdir, write};

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn goldens() -> PathBuf {
    manifest_dir().join("tests/goldens/client-ts")
}

fn golden_todo() -> PathBuf {
    manifest_dir().join("../../benchmarks/golden-todo")
}

/// `from`'s files copied into `to`, leaving out hidden folders, `build/`,
/// the TypeScript twin and anything installed.
fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_dir() {
            if !(name.starts_with('.')
                || ["build", "typescript", "node_modules", "dist"].contains(&name.as_str()))
            {
                copy_folder(&path, &to.join(&name));
            }
        } else if name != ".env.local" {
            fs::copy(&path, to.join(&name)).expect("a copy");
        }
    }
}

/// Every file under `folder`, by its path inside it.
fn files(folder: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(folder)
                    .expect("inside")
                    .to_string_lossy()
                    .replace('\\', "/");
                found.push((name, fs::read_to_string(&path).expect("text")));
            }
        }
    }
    found.sort();
    found
}

/// The market, checked, in a folder of its own.
fn market(dir: &tempdir::Dir) -> PathBuf {
    let root = dir.path().join("market");
    copy_folder(
        &manifest_dir().join("tests/fixtures/client-ts-market"),
        &root,
    );
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    root
}

/// `runtime` on the `PATH`, or `None` after a `skipped:` line; under CI a
/// missing one fails.
fn runtime(runtime: &str) -> Option<&str> {
    let found = Command::new(runtime)
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success());
    if found {
        return Some(runtime);
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{runtime} isn't installed, and CI installs it (.github/workflows/validation.yml)"
    );
    println!("skipped: {runtime} isn't installed");
    None
}

/// `script` run by Node and by Bun in `cwd` with `env`, each passing.
fn on_node_and_bun(cwd: &Path, script: &str, env: &[(&str, String)]) {
    for name in ["node", "bun"] {
        let Some(runner) = runtime(name) else {
            continue;
        };
        let out = Command::new(runner)
            .arg(script)
            .current_dir(cwd)
            .envs(env.iter().map(|(key, value)| (*key, value.as_str())))
            .output()
            .unwrap_or_else(|error| panic!("{runner}: {error}"));
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{script} failed on {runner}:\n{said}");
        assert!(said.contains(" passed, 0 failed"), "{runner}:\n{said}");
    }
}

#[test]
fn the_markets_client_is_its_golden_copy() {
    let dir = tempdir::Dir::new("client-ts-market");
    let root = market(&dir);
    let written = jadpo(&root, &["client", "ts", ".", "--out", "web/api"]);
    assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
    assert!(
        written
            .stdout
            .starts_with("Wrote the TypeScript client to web/api\n"),
        "{}",
        written.stdout
    );
    assert!(
        written
            .stdout
            .contains("client written: 19 routes, 7 files"),
        "{}",
        written.stdout
    );
    let made = files(&root.join("web/api"));
    let golden = goldens().join("market");
    if std::env::var_os("JADPO_BLESS").is_some() {
        let _ = fs::remove_dir_all(&golden);
        for (name, text) in &made {
            write(&golden, name, text);
        }
        return;
    }
    let names = |list: &[(String, String)]| list.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    let saved = files(&golden);
    assert_eq!(
        names(&made),
        names(&saved),
        "the client's files changed; JADPO_BLESS=1 rewrites them"
    );
    for ((name, text), (_, kept)) in made.iter().zip(&saved) {
        assert_eq!(
            text, kept,
            "{name} changed; JADPO_BLESS=1 cargo test -p jadpo-cli --test integration client_ts:: rewrites it"
        );
    }
}

#[test]
fn the_markets_client_runs_on_node_and_bun_with_an_injected_fetch() {
    on_node_and_bun(&goldens(), "market.test.mjs", &[]);
}

#[test]
fn writing_again_replaces_only_its_own_files_and_says_so_as_json() {
    let dir = tempdir::Dir::new("client-ts-again");
    let root = market(&dir);
    assert_eq!(
        jadpo(&root, &["client", "ts", ".", "--out", "web/api"]).code,
        0
    );
    // A file the client used to write and no longer does is removed; one of
    // the frontend's own beside it isn't there to remove, since the folder
    // is the client's.
    let manifest = root.join("web/api/jadpo-client.json");
    let text = fs::read_to_string(&manifest).expect("the manifest");
    let mut said: serde_json::Value = serde_json::from_str(&text).expect("json");
    said["files"]["old.js"] = serde_json::Value::from("sha256:00");
    fs::write(&manifest, said.to_string()).expect("written");
    write(&root, "web/api/old.js", "export {};\n");
    let again = jadpo(
        &root,
        &[
            "client", "ts", ".", "--api", "main", "--out", "web/api", "--json",
        ],
    );
    assert_eq!(again.code, 0, "{}{}", again.stdout, again.stderr);
    assert!(!root.join("web/api/old.js").exists());
    let document: serde_json::Value = serde_json::from_str(&again.stdout).expect("json");
    let data = &document["data"];
    assert_eq!(data["language"], "ts");
    assert_eq!(data["api"], "main");
    assert_eq!(data["source"], "../..");
    assert_eq!(data["routes"], 19);
    assert_eq!(data["wording"], serde_json::json!(["en_gb"]));
}

#[test]
fn the_golden_todos_web_client_is_up_to_date() {
    let dir = tempdir::Dir::new("client-ts-golden-todo");
    let root = dir.path().join("golden-todo");
    copy_folder(&golden_todo(), &root);
    let written = jadpo(&root, &["client", "ts", ".", "--out", "web/src/api"]);
    assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
    assert_eq!(
        files(&root.join("web/src/api")),
        files(&golden_todo().join("web/src/api")),
        "the golden todo's client is out of date: run `jadpo client ts . --out web/src/api` in benchmarks/golden-todo"
    );
}

/// A signing key only this test uses, on a database of its own.
const SIGNING_KEY: &str = "client-ts-test-signing-key-0123456789abcdef";

#[test]
fn the_golden_todos_web_client_works_against_the_app_on_node_and_bun() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("client-ts-live");
    let root = dir.path().join("golden-todo");
    copy_folder(&golden_todo(), &root);
    write(
        &root,
        ".env.local",
        &format!(
            "BROWSER_ORIGIN=http://localhost:5173\nMAIL_API_KEY=unused\nOIDC_AUDIENCE=golden-todo\nOIDC_ISSUER=https://identity.example/tenant/\nSESSION_SIGNING_KEY={SIGNING_KEY}\n"
        ),
    );
    let dev = Dev::start(&root);
    // One person for each runtime, each signed in with an API token.
    let people = [
        ("node", "00000000-0000-4000-8000-0000000000a1", "a1"),
        ("bun", "00000000-0000-4000-8000-0000000000b2", "b2"),
    ];
    for (name, id, mark) in people {
        let token = mark.repeat(32);
        super::deployable::rows(
            dev.url(),
            &format!(
                "INSERT INTO \"user\" (\"id\", \"authentication_subject\", \"status\", \"email\") VALUES ('{id}', '{name}', 'active', '{name}@example.test') RETURNING 1"
            ),
        );
        super::deployable::rows(
            dev.url(),
            &format!(
                "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES (gen_random_uuid(), '{id}', '{}', now(), now() + interval '1 day') RETURNING 1",
                jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{token}"))
            ),
        );
    }
    let web = golden_todo().join("web");
    for (name, id, mark) in people {
        let Some(runner) = runtime(name) else {
            continue;
        };
        let out = Command::new(runner)
            .arg("test/client.test.mjs")
            .current_dir(&web)
            .env("JADPO_API_URL", format!("http://127.0.0.1:{}/", dev.port))
            .env("JADPO_TOKEN", format!("jadpo_token_{}", mark.repeat(32)))
            .env("JADPO_USER_ID", id)
            .output()
            .unwrap_or_else(|error| panic!("{runner}: {error}"));
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.status.success() && said.contains(" passed, 0 failed"),
            "the web client's test failed on {runner}:\n{said}\n--- jadpo dev:\n{}",
            dev.log()
        );
    }
}

#[test]
fn a_client_command_with_something_missing_is_refused_with_its_rule() {
    let dir = tempdir::Dir::new("client-ts-arguments");
    let root = market(&dir);
    write(&root, "web/notes.txt", "the frontend's own\n");
    write(&root, "a-file", "not a folder\n");
    for (args, says) in [
        (&["client"][..], "language"),
        (
            &["client", "py", ".", "--out", "web/api"],
            "`py` isn't a language",
        ),
        (
            &["client", "ts", "--out", "web/api"],
            "needs the app to read",
        ),
        (
            &["client", "ts", ".", "extra", "--out", "web/api"],
            "takes 2 arguments",
        ),
        (&["client", "ts", "."], "needs `--out`"),
        (
            &["client", "ts", ".", "--out", "a-file"],
            "`a-file` is a file",
        ),
        (
            &["client", "ts", ".", "--out", "web"],
            "`web` holds files no client wrote",
        ),
        (
            &["client", "ts", "nowhere", "--out", "web/api"],
            "`nowhere` isn't a Jadpo app's folder",
        ),
    ] {
        let refused = jadpo(&root, args);
        assert_eq!(
            refused.code, 2,
            "{args:?}: {}{}",
            refused.stdout, refused.stderr
        );
        assert!(
            refused.stderr.contains("rule: cli.client_arguments"),
            "{args:?}: {}",
            refused.stderr
        );
        assert!(
            refused.stderr.contains(says),
            "{args:?} should say {says:?}: {}",
            refused.stderr
        );
    }
    assert!(!root.join("web/api").exists());
    assert_eq!(
        fs::read_to_string(root.join("web/notes.txt")).expect("kept"),
        "the frontend's own\n"
    );
}

/// `git` in `root`, passing.
fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.test"])
        .args(args)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn in_a_repository_check_finds_a_client_edited_by_hand_or_left_behind() {
    let dir = tempdir::Dir::new("client-ts-repository");
    let repository = dir.path().join("shop");
    let root = repository.join("market");
    copy_folder(
        &manifest_dir().join("tests/fixtures/client-ts-market"),
        &root,
    );
    git(&repository, &["init", "-q"]);
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        assert_eq!(jadpo(&root, args).code, 0);
    }
    let written = jadpo(&root, &["client", "ts", ".", "--out", "../web/src/api"]);
    assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
    git(&repository, &["add", "-A"]);
    git(&repository, &["commit", "-q", "-m", "first"]);

    let clean = jadpo(&root, &["check"]);
    assert_eq!(clean.code, 0, "{}{}", clean.stdout, clean.stderr);
    assert!(!clean.stdout.contains("client"), "{}", clean.stdout);

    // The API changes: a route's description, which the client's
    // declarations carry.
    let routes = root.join("domains/market/routes/stalls.jadpo");
    let text = fs::read_to_string(&routes).expect("routes");
    let changed = text.replacen("/// Opens a stall.", "/// Opens a stall for the day.", 1);
    assert_ne!(text, changed);
    fs::write(&routes, changed).expect("written");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let stale = jadpo(&root, &["check", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&stale.stdout).expect("json");
    let found = document.to_string();
    assert!(
        found.contains(r#""client":"../web/src/api""#)
            && found.contains(r#""command":"jadpo client ts . --api main --out ../web/src/api""#),
        "{}",
        stale.stdout
    );
    let shown = jadpo(&root, &["check"]);
    assert!(
        shown.stdout.contains(
            "The TypeScript client in `../web/src/api` is out of date: the API `main` has changed since it was written, and `jadpo client ts . --api main --out ../web/src/api` writes it again"
        ),
        "{}",
        shown.stdout
    );

    // Written again, it is current; edited by hand, it is an error.
    assert_eq!(
        jadpo(
            &root,
            &[
                "client",
                "ts",
                ".",
                "--api",
                "main",
                "--out",
                "../web/src/api"
            ]
        )
        .code,
        0
    );
    let index = repository.join("web/src/api/index.js");
    let text = fs::read_to_string(&index).expect("the client");
    fs::write(&index, text.replacen("export", "// a quick fix\nexport", 1)).expect("written");
    let edited = jadpo(&root, &["check"]);
    assert_eq!(edited.code, 1, "{}{}", edited.stdout, edited.stderr);
    let said = format!("{}{}", edited.stdout, edited.stderr);
    assert!(said.contains("client.edited"), "{said}");
    assert!(said.contains("index.js"), "{said}");
    assert!(!said.contains("out of date"), "{said}");
    fs::remove_file(repository.join("web/src/api/runtime.js")).expect("removed");
    let missing = jadpo(&root, &["check"]);
    let said = format!("{}{}", missing.stdout, missing.stderr);
    assert!(said.contains("runtime.js"), "{said}");
}
