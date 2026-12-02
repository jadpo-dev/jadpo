//! Events published through a package, against live PostgreSQL and a local
//! SQS (area 12, "Publishing events outward"; area 11, "How a package
//! provides a capability"; chunk J5b): the dispatch desk publishes
//! `ParcelPacked` through the SQS package (`packages/amazon_sqs`, its
//! `provides/publishing.jadpo` mapping `publish:` onto `SendMessage`).
//! Once the action that emits it commits, its delivery sends one message
//! to the queue, signed with AWS Signature Version 4, its body the event's
//! id, type, payload and the trace of the work that delivered it; an answer
//! of `503` is tried again, under the same id, once the delivery's backoff
//! has passed.
//!
//! The same project runs compiled: its `jadpo test` both ways in the
//! gate's compiled step (`compiled.rs`, "an event published through a
//! package"), where a test's host catches each event, and built as a
//! native deployable here, which sends to the queue itself.
//!
//! Nothing reaches a network: the queue is a server on this machine
//! (`support::fake_sqs`). The database is the one `JADPO_TEST_DATABASE_URL`
//! names or one started from the machine's PostgreSQL tools;
//! `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::{Output, run};
use jadpo_drivers::package::JsonHttp;
use jadpo_host_native::Runtime;
use jadpo_host_native::fetch::NativeFetch;
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::outbox::Trace;
use jadpo_runtime::runner::{run_deferred, sweep};
use jadpo_runtime::{Executor, Outcome, SqlValue};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::support::fake_sqs::FakeSqs;

/// When the test starts: 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
/// An hour, past the first retry's wait.
const HOUR: i64 = 3_600_000;
/// The trace the packing runs in.
const TRACE: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

const KEY_ID: &str = "AKIDEXAMPLE";
const SECRET: &str = "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY";
const QUEUE: &str = "parcel-events";

const APP: &str = "use dispatch/events { ParcelPacked }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        partner_queue: {
            package: AmazonSqs.v2012_11_05
            credential: {
                key_id: config.aws_key_id
                secret: config.aws_secret_key
            }
            host: config.sqs_endpoint
            queue_url: config.partner_queue_url
        }
    }
    events: {
        store: main
    }
    publishing: {
        partner_queue: {
            events: [ParcelPacked]
        }
    }
}
";

const CONFIG: &str = "config {
    /// The dispatch desk's database.
    database_url: PostgresUrl
    aws_key_id: Text
    aws_secret_key: Text {
        secret: true
    }
    sqs_endpoint: Url
    /// The queue each packed parcel is announced on.
    partner_queue_url: Text
}
";

/// The SQS package as this repository holds it.
fn sqs_package() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packages/amazon_sqs")
}

/// The dispatch desk publishing through the SQS package, its package the
/// app's own integration, so a project written from these files alone
/// holds it: what the compiled corpus runs both ways.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = crate::publishing::files()
        .into_iter()
        .map(|(path, text)| match path.as_str() {
            "app.jadpo" => (path, APP.to_string()),
            "config.jadpo" => (path, CONFIG.to_string()),
            _ => (path, text),
        })
        .collect();
    let home = "shared/providers/amazon_sqs/v2012_11_05";
    let package = sqs_package();
    let mut stack = vec![package.clone()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).expect("the package") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let relative = path.strip_prefix(&package).expect("inside");
            let name = relative.to_string_lossy().to_string();
            // What an installed copy carries beside its code.
            if name == "surface.jadpo_record" || name == "CHANGELOG.md" {
                continue;
            }
            out.push((
                format!("{home}/{name}"),
                fs::read_to_string(&path).expect("text"),
            ));
        }
    }
    out
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

/// The desk with the SQS package installed as an app installs it,
/// migrated and recorded, in a folder of its own under `base`.
fn project(base: &Path, name: &str) -> PathBuf {
    let root = base.join(name);
    let _ = fs::remove_dir_all(&root);
    for (path, text) in crate::publishing::files() {
        let text = match path.as_str() {
            "app.jadpo" => APP.to_string(),
            "config.jadpo" => CONFIG.to_string(),
            _ => text,
        };
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    let package = sqs_package();
    let package = package.to_str().expect("a path");
    for args in [
        &["package", "add", package][..],
        &["migrate", "new", "initial"],
        &["records", "update"],
        &["check"],
    ] {
        let out = jadpo(&root, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    root
}

struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The desk's program, its settings naming `sqs`'s queue.
fn load(name: &str, sqs: &FakeSqs) -> Option<Loaded> {
    let root = project(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        &format!("publishing-package-{name}"),
    );
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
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
    let endpoint = sqs.url.clone();
    let queue = sqs.queue_url(QUEUE);
    let variables = move |name: &str| -> Option<String> {
        match name {
            "DATABASE_URL" => Some(database.clone()),
            "AWS_KEY_ID" => Some(KEY_ID.into()),
            "AWS_SECRET_KEY" => Some(SECRET.into()),
            "SQS_ENDPOINT" => Some(endpoint.clone()),
            "PARTNER_QUEUE_URL" => Some(queue.clone()),
            _ => None,
        }
    };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    let program = Program::new(prepared).with_config(&values);
    Some(Loaded {
        _root: root,
        program,
        _databases: databases,
        url,
    })
}

/// The publish delivery's state, attempts and last failure's code.
async fn deliveries(
    harness: &Harness<jadpo_host_native::Postgres>,
) -> Vec<(String, i32, Option<String>)> {
    harness
        .rows(
            "SELECT \"status\", \"attempts\", \"last_failure\" ->> 'code' FROM \"jadpo_deliveries\" WHERE \"subscriber\" LIKE 'publish %'",
        )
        .await
        .into_iter()
        .map(|row| match row.as_slice() {
            [SqlValue::Text(status), SqlValue::Int4(attempts), code] => (
                status.clone(),
                *attempts,
                match code {
                    SqlValue::Text(code) => Some(code.clone()),
                    _ => None,
                },
            ),
            other => panic!("not a delivery: {other:?}"),
        })
        .collect()
}

/// Checks `body`, a message on the queue, is the desk's `ParcelPacked` for
/// `label`, and gives it as JSON.
fn announced(body: &str, label: &str) -> serde_json::Value {
    let message: serde_json::Value = serde_json::from_str(body).expect("JSON");
    assert_eq!(message["type"], "dispatch.ParcelPacked", "{message}");
    assert_eq!(message["data"]["label"], label, "{message}");
    assert!(message["data"]["packed_at"].is_string(), "{message}");
    assert!(message["id"].is_string(), "{message}");
    message
}

/// A packed parcel is sent to the queue through the package once its
/// action commits, signed, in the packing's trace. A `503` is tried again
/// within the attempt, as any call safe to send again is (three tries by
/// default); once those are spent, the delivery is tried again after its
/// backoff, the same message under the same id, succeeds on its second
/// attempt and is never sent again.
#[test]
fn an_event_reaches_the_packages_queue_after_commit_and_is_retried() {
    let sqs = FakeSqs::start(QUEUE, KEY_ID, SECRET);
    let Some(loaded) = load("interpreted", &sqs) else {
        return;
    };
    sqs.fail_sends(&[503, 503, 503]);
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
    let host = Faked::new(&harness).with("partner_queue", driver);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let program = &loaded.program;
        let id = program.plan().find("pack_parcel").expect("the action");
        let mut ctx = harness.ctx_on(program, &host);
        ctx.set_trace(Trace::parse(TRACE));
        let request = Value::record(
            "PackRequest",
            vec![(Rc::from("label"), Value::text("Blue box"))],
        );
        match program.run(&mut ctx, id, vec![request]).await {
            Outcome::Value(_) => {}
            other => panic!("the parcel is packed: {other:?}"),
        }
        let work = ctx.take_deferred();
        drop(ctx);
        // Nothing is sent until the commit.
        assert!(sqs.seen().is_empty(), "{:?}", sqs.seen());
        let ran = run_deferred(program, &host, work).await;
        assert_eq!(ran.len(), 1, "{ran:?}");
        assert_eq!(sqs.seen().len(), 3, "{:?}", sqs.seen());
        assert!(sqs.left(QUEUE).is_empty());
        assert_eq!(
            deliveries(&harness).await,
            vec![("pending".to_string(), 1, Some("unavailable".to_string()))]
        );

        // An hour on, the sweep sends it again; the queue takes it.
        harness.set_now(T0 + HOUR);
        sweep(program, &host, "main", T0 + HOUR)
            .await
            .expect("the sweep runs");
        let left = sqs.left(QUEUE);
        assert_eq!(left.len(), 1, "{left:?}");
        let message = announced(&left[0], "Blue box");
        let outbox = harness
            .rows("SELECT \"id\"::text FROM \"jadpo_outbox\"")
            .await;
        assert_eq!(
            outbox,
            vec![vec![SqlValue::Text(
                message["id"].as_str().expect("an id").to_string()
            )]],
            "its id is the event's"
        );
        let traceparent = message["traceparent"].as_str().expect("a trace");
        let carried = Trace::parse(traceparent).expect("a trace context");
        let packing = Trace::parse(TRACE).expect("the packing's");
        assert_eq!(carried.trace_id, packing.trace_id, "{traceparent}");
        let seen = sqs.seen();
        assert_eq!(seen.len(), 4, "{seen:?}");
        // The same event every time, under its id; only the trace's span,
        // each attempt's own, differs.
        let event = |request: &crate::support::fake_sqs::Seen| {
            let mut message: serde_json::Value =
                serde_json::from_str(request.body["MessageBody"].as_str().expect("a body"))
                    .expect("JSON");
            message
                .as_object_mut()
                .expect("an object")
                .remove("traceparent");
            message
        };
        assert!(
            seen.iter().all(|request| event(request) == event(&seen[0])),
            "the same event every time: {seen:?}"
        );
        assert!(seen.iter().all(|request| request.signed), "{seen:?}");
        assert!(
            seen.iter()
                .all(|request| request.target == "AmazonSQS.SendMessage"
                    && request.authorization.contains("Credential=AKIDEXAMPLE/")
                    && !request.authorization.contains(SECRET))
        );
        assert_eq!(seen[3].body["QueueUrl"], sqs.queue_url(QUEUE));
        assert_eq!(
            deliveries(&harness).await,
            vec![("succeeded".to_string(), 2, None)]
        );
        harness.set_now(T0 + 2 * HOUR);
        sweep(program, &host, "main", T0 + 2 * HOUR)
            .await
            .expect("the sweep runs");
        assert_eq!(sqs.seen().len(), 4, "sent once it succeeded, never again");
    });
}

/// A queue the package refuses for good, one that doesn't exist, fails the
/// delivery with the package's failure, left for an operator and never
/// sent again by itself.
#[test]
fn a_refused_event_fails_with_the_packages_failure() {
    let sqs = FakeSqs::start("another-queue", KEY_ID, SECRET);
    let Some(loaded) = load("refused", &sqs) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
    let host = Faked::new(&harness).with("partner_queue", driver);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let program = &loaded.program;
        let id = program.plan().find("pack_parcel").expect("the action");
        let mut ctx = harness.ctx_on(program, &host);
        let request = Value::record(
            "PackRequest",
            vec![(Rc::from("label"), Value::text("Red box"))],
        );
        match program.run(&mut ctx, id, vec![request]).await {
            Outcome::Value(_) => {}
            other => panic!("the parcel is packed: {other:?}"),
        }
        let work = ctx.take_deferred();
        drop(ctx);
        run_deferred(program, &host, work).await;
        assert_eq!(
            deliveries(&harness).await,
            vec![(
                "failed".to_string(),
                1,
                Some("queue_does_not_exist".to_string())
            )]
        );
        harness.set_now(T0 + HOUR);
        sweep(program, &host, "main", T0 + HOUR)
            .await
            .expect("the sweep runs");
        assert_eq!(sqs.seen().len(), 1, "not sent again");
    });
}

/// Built as a native deployable, the desk sends each packed parcel to the
/// queue itself, through the package, after its response.
#[test]
fn a_native_deployable_publishes_through_the_package() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable");
    let root = project(&base, "publishing-package-desk");
    let output = run(
        &["build".to_string(), "--json".to_string()],
        &crate::deployable::at(&root, &crate::deployable::shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);

    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server
        .create_database("publishing_package_desk")
        .expect("a database");
    crate::deployable::apply(&connection, &crate::deployable::migrations(&root));
    let url = crate::deployable::as_url(&connection);
    let sqs = FakeSqs::start(QUEUE, KEY_ID, SECRET);
    let queue = sqs.queue_url(QUEUE);
    let settings = [
        ("DATABASE_URL", url.as_str()),
        ("AWS_KEY_ID", KEY_ID),
        ("AWS_SECRET_KEY", SECRET),
        ("SQS_ENDPOINT", sqs.url.as_str()),
        ("PARTNER_QUEUE_URL", queue.as_str()),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
    ];
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = crate::deployable::start(&binary, &settings);
    let started = crate::deployable::next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(started["unbuilt"], serde_json::json!([]), "{started}");
    let served = started["address"]
        .as_str()
        .expect("its address")
        .to_string();

    let (status, body) =
        crate::deployable::exchange(&served, "POST", "/parcels", r#"{"label":"Blue box"}"#);
    assert_eq!(status, 201, "{body}");
    assert!(
        crate::disk_files::eventually(60, || !sqs.left(QUEUE).is_empty()),
        "{:?}",
        sqs.seen()
    );
    let left = sqs.left(QUEUE);
    assert_eq!(left.len(), 1, "{left:?}");
    let message = announced(&left[0], "Blue box");
    let outbox = crate::deployable::rows(&connection, "SELECT id::text FROM jadpo_outbox");
    assert_eq!(
        outbox,
        vec![vec![message["id"].as_str().expect("an id").to_string()]]
    );
    assert!(sqs.seen().iter().all(|request| request.signed));
    let settled = || {
        crate::deployable::rows(
            &connection,
            "SELECT status, attempts::text FROM jadpo_deliveries",
        )
    };
    assert!(
        crate::disk_files::eventually(30, || settled()
            == vec![vec!["succeeded".to_string(), "1".to_string()]]),
        "{:?}",
        settled()
    );
    let stopped = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(crate::deployable::ended(&mut child, 30), Some(0));
}

/// `jadpo dev` logs an event a package would publish in place of sending
/// it, as it does a webhook's: nothing reaches the queue.
#[test]
fn jadpo_dev_logs_an_event_a_package_would_publish() {
    if !jadpo_test::live() {
        return;
    }
    let sqs = FakeSqs::start(QUEUE, KEY_ID, SECRET);
    let root = project(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "publishing-package-dev",
    );
    fs::write(
        root.join(".env.local"),
        format!(
            "SQS_ENDPOINT={}\nPARTNER_QUEUE_URL={}\nAWS_KEY_ID={KEY_ID}\n",
            sqs.url,
            sqs.queue_url(QUEUE)
        ),
    )
    .expect("write");
    let dev = crate::http::Dev::start(&root);
    let packed = dev.send("POST", "/parcels", &[], r#"{"label":"Blue box"}"#);
    assert_eq!(packed.status, 201, "{packed:?}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !dev.log().contains("\"event\":\"published\"") {
        assert!(std::time::Instant::now() < until, "{}", dev.log());
        std::thread::park_timeout(std::time::Duration::from_millis(50));
    }
    let log = dev.log();
    let line: serde_json::Value = log
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .map(|line| line["data"].clone())
        .find(|data| data["event"] == "published")
        .expect("the published line");
    assert_eq!(line["type"], "dispatch.ParcelPacked", "{line}");
    assert_eq!(line["connection"], "partner_queue", "{line}");
    assert!(!log.contains("Blue box"), "{log}");
    assert!(sqs.seen().is_empty(), "{:?}", sqs.seen());
}
