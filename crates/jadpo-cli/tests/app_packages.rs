//! Another Jadpo app's package in one step (area 11, "Packages from other
//! Jadpo apps" and "How the OpenAPI importer reads a document"; area 7,
//! "The `x-jadpo` fields"; area 14, "`jadpo package add`"; chunk K9).
//!
//! The depot is area 12's app from "Publishing events outward", which
//! ships parcels through its API and posts each `ParcelShipped` to a
//! partner; the shop is area 11's from "Receiving its events". `jadpo
//! package add ../depot` in the shop makes the depot's package from
//! its API as it stands, with the event it publishes and how it signs it,
//! byte for byte the files the page shows; and the event the depot's
//! runtime posts, signed, is kept by the shop's generated webhook route
//! and reaches its subscriber. The same package comes from the address
//! the depot's API serves its document at, here a server on this
//! machine: nothing reaches a network.
//!
//! The live test's databases are the ones `JADPO_TEST_DATABASE_URL` names
//! or started from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1`
//! skips it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use jadpo_cli::{Output, run};
use jadpo_drivers::package::Fetch;
use jadpo_drivers::webhook::Webhook;
use jadpo_host_native::Runtime;
use jadpo_host_native::fetch::NativeFetch;
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::http::{Request, handle};
use jadpo_runtime::runner::run_deferred;
use jadpo_runtime::{Executor, Outcome, SqlValue};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::http::{tempdir, write};
use crate::support::fake_hooks::FakeHooks;

const AREA_11: &str = include_str!("../../../docs/language/11-integrations.md");
const AREA_12: &str = include_str!("../../../docs/language/12-jobs-and-events.md");

/// When the test starts: 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;

/// What `jadpo package add ../depot` prints in the shop.
const ADDED: &str = "Added Depot.v1 1.0.0
    folder  packages/depot/v1
    source  app ../depot
    read    exactly, from its x-jadpo fields
    events  1, signed as Standard Webhooks

package added: Depot.v1 1.0.0, 1 operation, 2 types, 1 event

next: jadpo package show depot  shows what it offers
";

pub(crate) fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    jadpo_with(cwd, args, &[])
}

pub(crate) fn jadpo_with(cwd: &Path, args: &[&str], vars: &[(&str, &str)]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    for (name, value) in vars {
        env = env.with_var(name, value);
    }
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

pub(crate) fn ok(cwd: &Path, args: &[&str]) {
    let out = jadpo(cwd, args);
    assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
}

/// The files of `project`'s ```jadpo check blocks on a language page.
pub(crate) fn page_project(page: &str, project: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        let Some(attrs) = line.strip_prefix("```jadpo check ") else {
            continue;
        };
        if !attrs
            .split_whitespace()
            .any(|attr| attr == format!("project={project}"))
        {
            continue;
        }
        let file = attrs
            .split_whitespace()
            .find_map(|attr| attr.strip_prefix("file="))
            .unwrap_or("main.jadpo")
            .to_string();
        let mut text = String::new();
        for line in lines.by_ref() {
            if line.starts_with("```") {
                break;
            }
            text.push_str(line);
            text.push('\n');
        }
        out.push((file, text));
    }
    out
}

/// Whether `path` is one `jadpo package add` writes, not the shop's own.
fn installed(path: &str) -> bool {
    path.starts_with("packages/") || path == "jadpo.lock"
}

/// The depot, area 12's publishing app, in `<dir>/depot`, migrated and
/// with its records.
pub(crate) fn depot(dir: &Path) -> PathBuf {
    let root = dir.join("depot");
    let files = page_project(AREA_12, "publishing-events");
    assert!(
        files.iter().any(|(path, _)| path.contains("/routes/")),
        "the depot has an API"
    );
    for (path, text) in &files {
        write(&root, path, text);
    }
    ok(&root, &["migrate", "new", "initial"]);
    ok(&root, &["records", "update"]);
    root
}

/// The shop, area 11's receiving app, in `<dir>/shop`: its own files
/// written, and the files the page shows `jadpo package add` writing.
pub(crate) fn shop(dir: &Path) -> (PathBuf, BTreeMap<String, String>) {
    let root = dir.join("shop");
    let files = page_project(AREA_11, "app-events");
    assert!(!files.is_empty(), "area 11 has the shop");
    let mut made = BTreeMap::new();
    for (path, text) in files {
        if installed(&path) {
            made.insert(path, text);
        } else {
            write(&root, &path, &text);
        }
    }
    (root, made)
}

/// Every file under `root` that `jadpo package add` writes, by its path.
fn written(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .expect("inside")
                .to_string_lossy()
                .replace('\\', "/");
            if installed(&relative) {
                out.insert(
                    relative,
                    std::fs::read_to_string(&path).expect("a text file"),
                );
            }
        }
    }
    out
}

/// Every file under `root`, by its path, with its bytes.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                out.insert(path.clone(), std::fs::read(&path).expect("bytes"));
            }
        }
    }
    out
}

/// Area 11's example, run: the shop adds the depot's package from its
/// folder in one step, and what is written is what the page shows,
/// package and lock line alike; nothing is written in the depot's
/// folder; the shop checks with it; and added again it is refused.
#[test]
fn another_apps_package_is_added_from_its_folder_as_the_page_shows() {
    let dir = tempdir::Dir::new("app-packages-folder");
    let depot = depot(dir.path());
    let (shop, shown) = shop(dir.path());
    let before = snapshot(&depot);
    let added = jadpo(&shop, &["package", "add", "../depot"]);
    assert_eq!(added.code, 0, "{}{}", added.stdout, added.stderr);
    assert_eq!(added.stdout, ADDED);
    assert_eq!(
        snapshot(&depot),
        before,
        "nothing is written in the other app"
    );
    let made = written(&shop);
    for (path, text) in &made {
        assert_eq!(
            Some(text),
            shown.get(path),
            "area 11's {path} is what `jadpo package add` writes:\n{text}"
        );
    }
    assert_eq!(
        made.keys().collect::<Vec<_>>(),
        shown.keys().collect::<Vec<_>>()
    );
    let lock = jadpo_db::parse_lock(&made["jadpo.lock"]).expect("a lock that reads");
    assert!(
        matches!(&lock[0].source, jadpo_db::Source::App { version, from, api: None, .. } if version == "1.0.0" && from == "../depot"),
        "{lock:?}"
    );
    ok(&shop, &["migrate", "new", "initial"]);
    ok(&shop, &["records", "update"]);
    ok(&shop, &["check"]);
    let shown = jadpo(&shop, &["package", "show", "depot"]);
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    assert!(shown.stdout.contains("app ../depot"), "{}", shown.stdout);

    let again = jadpo(&shop, &["package", "add", "../depot"]);
    assert_eq!(again.code, 2, "{}", again.stdout);
    assert!(
        again
            .stderr
            .starts_with("error: `Depot.v1` is already installed\n"),
        "{}",
        again.stderr
    );
    // Made again from a depot that hasn't changed, it is up to date
    // (area 11, "When the other app changes").
    let update = jadpo(&shop, &["package", "update", "depot"]);
    assert_eq!(update.code, 0, "{}{}", update.stdout, update.stderr);
    assert_eq!(
        update.stdout,
        "Depot.v1 is up to date: 1.0.0, app ../depot\n"
    );
}

/// A program for `root`, checked, with a test database of its own and
/// its settings from `variables`; `None` when live tests are skipped.
struct Loaded {
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

fn load(root: &Path, variables: &dyn Fn(&str, &str) -> Option<String>) -> Option<Loaded> {
    ok(root, &["check"]);
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let database = crate::deployable::as_url(&url);
    let values = prepared
        .config(
            &|name: &str| variables(name, &database),
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Some(Loaded {
        program: Program::new(prepared).with_config(&values),
        _databases: databases,
        url,
    })
}

/// A Standard Webhooks secret made for this run, never one written in
/// source.
fn made_secret() -> String {
    let bytes: Vec<u8> = (0u8..32).map(|at| at.wrapping_mul(29) ^ 0x3c).collect();
    format!("whsec_{}", jadpo_value::encoding::to_base64(&bytes))
}

/// The done condition: the depot ships a parcel, its runtime posts the
/// `ParcelShipped` to the shop's address signed with the secret both
/// hold, and the shop's generated `POST /webhooks/depot` keeps it and
/// hands it to the subscriber, which records the parcel from the event's
/// `data`.
#[test]
fn the_other_apps_published_event_reaches_the_apps_subscriber() {
    let dir = tempdir::Dir::new("app-packages-event");
    let depot_root = depot(dir.path());
    let (shop_root, _) = shop(dir.path());
    let added = jadpo(&shop_root, &["package", "add", "../depot"]);
    assert_eq!(added.code, 0, "{}{}", added.stdout, added.stderr);
    ok(&shop_root, &["migrate", "new", "initial"]);
    ok(&shop_root, &["records", "update"]);
    let hooks = FakeHooks::start(&[]);
    let secret = made_secret();
    let address = format!("{}/webhooks/depot", hooks.url);
    let shared = secret.clone();
    let Some(depot) = load(&depot_root, &move |name, database| match name {
        "MAIN_URL" => Some(database.to_string()),
        "PARTNER_HOOK_URL" => Some(address.clone()),
        "PARTNER_HOOK_SECRET" => Some(shared.clone()),
        _ => None,
    }) else {
        return;
    };
    let shared = secret.clone();
    let shop = load(&shop_root, &move |name, database| match name {
        "DATABASE_URL" => Some(database.to_string()),
        "DEPOT_URL" => Some("https://depot.example".to_string()),
        "DEPOT_WEBHOOK_SECRET" => Some(shared.clone()),
        _ => None,
    })
    .expect("live, as the depot is");
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        // The depot ships a parcel; its runtime posts the event.
        let harness = Harness::postgres(&depot.url).at(T0).random_from(0);
        let driver: Rc<dyn Capability> = Rc::new(
            Webhook::new(
                Rc::new(NativeFetch::new()) as Rc<dyn Fetch>,
                Rc::new(|| T0),
                &format!("{}/webhooks/depot", hooks.url),
                &secret,
            )
            .expect("a webhook"),
        );
        let host = Faked::new(&harness).with("partner_hooks", driver);
        let program = &depot.program;
        let id = program.plan().find("ship_parcel").expect("the action");
        let mut ctx = harness.ctx_on(program, &host);
        match program
            .run(&mut ctx, id, vec![Value::text("TRK-1042")])
            .await
        {
            Outcome::Value(_) => {}
            other => panic!("the parcel ships: {other:?}"),
        }
        let work = ctx.take_deferred();
        drop(ctx);
        run_deferred(program, &host, work).await;
        let sent = hooks.received();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].path, "/webhooks/depot");

        // The shop's webhook route keeps it, and its subscriber runs.
        let harness = Harness::postgres(&shop.url).at(T0 + 2_000).random_from(0);
        let program = &shop.program;
        let request = Request {
            address: Some("192.0.2.20".into()),
            ..sent[0].as_request()
        };
        let app = program.app();
        let mut ctx = harness.ctx(program);
        let response = handle(&app, program, &mut ctx, &request, "req_test").await;
        let work = ctx.take_deferred();
        drop(ctx);
        assert_eq!(
            response.status,
            204,
            "{}",
            String::from_utf8_lossy(&response.body)
        );
        assert_eq!(response.route.as_deref(), Some("POST /webhooks/depot"));
        let ran = run_deferred(program, &harness, work).await;
        assert!(matches!(ran.as_slice(), [Outcome::Value(_)]), "{ran:?}");
        let kept = harness
            .rows("SELECT \"tracking_code\", \"shipped_at\" FROM \"shipped_parcel\"")
            .await;
        assert_eq!(
            kept,
            vec![vec![
                SqlValue::Text("TRK-1042".into()),
                SqlValue::Timestamp(T0 * 1000),
            ]]
        );
        // Sent again, it is a repeat: answered the same, nothing kept.
        let mut ctx = harness.ctx(program);
        let again = handle(&app, program, &mut ctx, &request, "req_again").await;
        assert_eq!(again.status, 204);
        assert!(ctx.take_deferred().is_empty());
    });
}

/// A path the server answers, with its status, headers and body.
type Route = (&'static str, u16, Vec<(&'static str, String)>, Vec<u8>);

/// A server on this machine answering `GET <path>` with what `routes`
/// gives it, or 404, and 401 to a request without `Authorization: Bearer
/// <key>` when `key` is set; it keeps each path it was asked for.
struct Served {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

fn serve(routes: Vec<Route>, key: Option<&'static str>) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a localhost port");
    let url = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("address").port()
    );
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().expect("a stream"));
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let mut authorised = key.is_none();
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
                if let (Some(key), Some((name, value))) = (key, header.split_once(':'))
                    && name.eq_ignore_ascii_case("authorization")
                    && value.trim() == format!("Bearer {key}")
                {
                    authorised = true;
                }
            }
            kept.lock().expect("asked").push(path.clone());
            let (status, headers, body) = match routes.iter().find(|(at, ..)| *at == path) {
                _ if !authorised => (401, Vec::new(), b"{}".to_vec()),
                Some((_, status, headers, body)) => (*status, headers.clone(), body.clone()),
                None => (404, Vec::new(), b"{}".to_vec()),
            };
            let mut answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                answer.push_str(&format!("{name}: {value}\r\n"));
            }
            answer.push_str("\r\n");
            let mut stream = stream;
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Served { url, asked }
}

/// The depot's document as its API serves it.
fn served_document(depot: &Path) -> Vec<u8> {
    ok(depot, &["check"]);
    std::fs::read(depot.join("build/openapi/main.json")).expect("the depot's document")
}

/// The same package from the address the depot's API serves its document
/// at, read with the key in `JADPO_PACKAGE_KEY`: the address is locked as
/// given; without the key, the API's 401 is said; a redirect isn't
/// followed; and what isn't a Jadpo app's document is refused.
#[test]
fn another_apps_package_is_added_from_the_address_its_api_serves() {
    let dir = tempdir::Dir::new("app-packages-address");
    let depot = depot(dir.path());
    let document = served_document(&depot);
    let served = serve(
        vec![
            ("/v1/openapi.json", 200, Vec::new(), document.clone()),
            ("/moved/openapi.json", 302, vec![("Location", "https://elsewhere.example/openapi.json".to_string())], Vec::new()),
            ("/plain/openapi.json", 200, Vec::new(), br#"{"openapi": "3.1.0", "info": {"title": "Plain", "version": "1"}, "paths": {"/a": {"get": {"responses": {"200": {"description": "ok"}}}}}}"#.to_vec()),
            ("/page/openapi.json", 200, Vec::new(), b"<html></html>".to_vec()),
        ],
        Some("key_partner_7"),
    );
    let (shop, shown) = shop(dir.path());
    let address = format!("{}/v1", served.url);

    // Without the key, the API refuses it, and nothing is installed.
    let refused = jadpo(&shop, &["package", "add", &address]);
    assert_eq!(refused.code, 1, "{}", refused.stdout);
    assert!(
        refused.stderr.starts_with(&format!(
            "error: `{address}/openapi.json` couldn't be read\n"
        )),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("JADPO_PACKAGE_KEY isn't set"),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("rule: install.fetch_failed"),
        "{}",
        refused.stderr
    );
    assert!(!shop.join("jadpo.lock").exists());

    let key = [("JADPO_PACKAGE_KEY", "key_partner_7")];
    let added = jadpo_with(&shop, &["package", "add", &address], &key);
    assert_eq!(added.code, 0, "{}{}", added.stdout, added.stderr);
    assert_eq!(
        added.stdout,
        ADDED.replace("app ../depot", &format!("app {address}"))
    );
    assert_eq!(
        served
            .asked
            .lock()
            .expect("asked")
            .last()
            .map(String::as_str),
        Some("/v1/openapi.json")
    );
    // The package is the one its folder makes, but for where it came from.
    let made = written(&shop);
    for (path, text) in &made {
        let expected = shown[path]
            .replace("app ../depot", &format!("app {address}"))
            .replace("file: \"../depot\"", &format!("file: \"{address}\""));
        if path == "jadpo.lock" {
            let lock = jadpo_db::parse_lock(text).expect("a lock that reads");
            assert!(
                matches!(&lock[0].source, jadpo_db::Source::App { from, .. } if *from == address),
                "{lock:?}"
            );
        } else {
            assert_eq!(text, &expected, "{path}");
        }
    }
    ok(&shop, &["check"]);
    std::fs::remove_dir_all(shop.join("packages")).expect("removed");
    std::fs::remove_file(shop.join("jadpo.lock")).expect("removed");

    // A redirect isn't followed, so the key goes nowhere else.
    let moved = jadpo_with(
        &shop,
        &["package", "add", &format!("{}/moved", served.url)],
        &key,
    );
    assert_eq!(moved.code, 1, "{}", moved.stdout);
    assert!(
        moved.stderr.contains(
            "redirected to `https://elsewhere.example/openapi.json`, which isn't followed"
        ),
        "{}",
        moved.stderr
    );
    // Another provider's document is imported, not added.
    let plain = jadpo_with(
        &shop,
        &["package", "add", &format!("{}/plain", served.url)],
        &key,
    );
    assert_eq!(plain.code, 2, "{}", plain.stdout);
    assert!(
        plain.stderr.contains("isn't a Jadpo app's API")
            && plain.stderr.contains("rule: cli.package_arguments"),
        "{}",
        plain.stderr
    );
    // An answer that isn't JSON is read as nothing more.
    let page = jadpo_with(
        &shop,
        &["package", "add", &format!("{}/page", served.url)],
        &key,
    );
    assert_eq!(page.code, 2, "{}", page.stdout);
    assert!(
        page.stderr.contains("rule: cli.package_unreadable"),
        "{}",
        page.stderr
    );
    // No document there.
    let missing = jadpo_with(
        &shop,
        &["package", "add", &format!("{}/none", served.url)],
        &key,
    );
    assert_eq!(missing.code, 1, "{}", missing.stdout);
    assert!(
        missing.stderr.contains("It answered 404"),
        "{}",
        missing.stderr
    );
    // Plain HTTP only to this machine.
    let far = jadpo(&shop, &["package", "add", "http://api.depot.example/v1"]);
    assert_eq!(far.code, 1, "{}", far.stdout);
    assert!(
        far.stderr.contains("only on this machine"),
        "{}",
        far.stderr
    );
    assert!(!shop.join("jadpo.lock").exists());
}

/// What `add` can't make a package of: an app that doesn't check, one
/// with no API, one with several and no `--api`, an `--api` it lacks, and
/// `--as` or `--api` given with a package that names itself.
#[test]
fn what_cant_be_made_into_a_package_is_refused() {
    let dir = tempdir::Dir::new("app-packages-refused");
    let depot = depot(dir.path());
    let (shop, _) = shop(dir.path());
    // A mistake in the command exits 2, one in what it reads 1.
    let add = |args: &[&str], code: u8| {
        let mut all = vec!["package", "add"];
        all.extend_from_slice(args);
        let out = jadpo(&shop, &all);
        assert_eq!(out.code, code, "{args:?}: {}{}", out.stdout, out.stderr);
        out.stderr
    };

    // Several APIs: `--api` names one.
    write(
        &depot,
        "app.jadpo",
        &std::fs::read_to_string(depot.join("app.jadpo"))
            .expect("app.jadpo")
            .replace(
                "    events: {",
                "    apis: {\n        main: {\n            prefix: /\n        }\n        partners: {\n            prefix: /partners\n        }\n    }\n    events: {",
            ),
    );
    write(
        &depot,
        "domains/shipping/routes/partners_parcels.jadpo",
        &std::fs::read_to_string(depot.join("domains/shipping/routes/parcels.jadpo"))
            .expect("the depot's routes")
            .replace(
                "routes Parcels {\n    prefix: /parcels",
                "routes PartnersParcels {\n    prefix: /partners/parcels\n    api: partners",
            ),
    );
    ok(&depot, &["records", "update"]);
    let several = add(&["../depot"], 2);
    assert!(
        several.starts_with("error: `../depot` has 2 APIs\n")
            && several.contains("`jadpo package add ../depot --api main`")
            && several.contains("rule: cli.package_arguments"),
        "{several}"
    );
    let unknown = add(&["../depot", "--api", "partner"], 2);
    assert!(
        unknown.starts_with("error: `../depot` has no API `partner`\n")
            && unknown.contains("--api partners"),
        "{unknown}"
    );
    let named = jadpo(
        &shop,
        &[
            "package",
            "add",
            "../depot",
            "--api",
            "main",
            "--as",
            "Parcels.v1",
        ],
    );
    assert_eq!(named.code, 0, "{}{}", named.stdout, named.stderr);
    assert!(
        named.stdout.starts_with("Added Parcels.v1 1.0.0\n"),
        "{}",
        named.stdout
    );
    assert!(
        named
            .stdout
            .contains("    source  app ../depot, its `main` API\n"),
        "{}",
        named.stdout
    );
    let lock = std::fs::read_to_string(shop.join("jadpo.lock")).expect("the lock");
    assert!(
        lock.contains("package Parcels.v1 version 1.0.0 app ../depot api main digest sha256:"),
        "{lock}"
    );

    // An app that doesn't check.
    write(
        &depot,
        "domains/shipping/types/broken.jadpo",
        "type Broken = Nope\n",
    );
    let broken = add(&["../depot"], 1);
    assert!(
        broken.starts_with("error: `../depot`'s API can't be read\n")
            && broken.contains("rule: install.fetch_failed"),
        "{broken}"
    );

    // An app with no routes.
    let quiet = dir.path().join("quiet");
    write(&quiet, "app.jadpo", "application {}\n");
    let none = add(&["../quiet"], 1);
    assert!(
        none.starts_with("error: `../quiet` has no API to call\n")
            && none.contains("rule: install.fetch_failed"),
        "{none}"
    );

    // `--as` and `--api` go with another app only.
    let package = dir.path().join("postcodes");
    write(
        &package,
        "package.jadpo",
        "/// Postcodes.\npackage Postcodes.v1 {\n    licence: Licence.mit\n    jadpo: \"1.0\"\n}\n",
    );
    let as_given = add(&["../postcodes", "--as", "Codes.v1"], 2);
    assert!(
        as_given.starts_with("error: `--as` goes with another Jadpo app's API\n"),
        "{as_given}"
    );
}

/// The importer reads `x-jadpo-events` from any Jadpo application's
/// document: the runtime's audit entry, with no schema of its own, is left
/// out and listed, and events signed with a scheme it doesn't know are
/// left out, `webhooks:` with them, and listed.
#[test]
fn the_importer_reads_the_events_a_document_lists() {
    let dir = tempdir::Dir::new("app-packages-import");
    let depot = depot(dir.path());
    let mut document: serde_json::Value =
        serde_json::from_slice(&served_document(&depot)).expect("JSON");
    document["x-jadpo-events"]["events"]["jadpo.AuditEntryRecorded"] = serde_json::json!({});
    let root = dir.path().join("importer");
    write(&root, "app.jadpo", "application {}\n");
    write(&root, "depot.json", &document.to_string());
    let imported = jadpo(
        &root,
        &["package", "import", "openapi", "depot.json", "--json"],
    );
    assert_eq!(imported.code, 0, "{}{}", imported.stdout, imported.stderr);
    let report: serde_json::Value = serde_json::from_str(&imported.stdout).expect("JSON");
    assert_eq!(
        report["data"]["events"],
        serde_json::json!([{ "name": "ParcelShipped", "wire_name": "parcel.shipped" }])
    );
    let findings = report["data"]["findings"].as_array().expect("findings");
    assert!(
        findings
            .iter()
            .any(|finding| finding["at"] == "jadpo.AuditEntryRecorded"),
        "{findings:?}"
    );
    let folder = root.join("shared/providers/depot/v1");
    assert!(folder.join("events/parcel_shipped.jadpo").is_file());
    assert!(
        std::fs::read_to_string(folder.join("provider.jadpo"))
            .expect("provider")
            .contains("check: SignatureScheme.standard_webhooks")
    );

    document["x-jadpo-events"]["signature"] = serde_json::json!("pgp");
    let other = dir.path().join("other");
    write(&other, "app.jadpo", "application {}\n");
    write(&other, "depot.json", &document.to_string());
    let imported = jadpo(
        &other,
        &["package", "import", "openapi", "depot.json", "--json"],
    );
    assert_eq!(imported.code, 0, "{}{}", imported.stdout, imported.stderr);
    let report: serde_json::Value = serde_json::from_str(&imported.stdout).expect("JSON");
    assert_eq!(report["data"]["events"], serde_json::json!([]));
    assert!(
        report["data"]["findings"]
            .as_array()
            .expect("findings")
            .iter()
            .any(|finding| finding["next"]
                .as_str()
                .is_some_and(|next| next.contains("`pgp`"))),
        "{report}"
    );
    let folder = other.join("shared/providers/depot/v1");
    assert!(!folder.join("events").exists());
    assert!(
        !std::fs::read_to_string(folder.join("provider.jadpo"))
            .expect("provider")
            .contains("webhooks:")
    );
}
