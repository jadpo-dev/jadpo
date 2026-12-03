//! Jadpo's bot-check packages (area 16, "Bot protection"; area 11, "How
//! provider calls are made"; chunk C5b): Cloudflare Turnstile, hCaptcha
//! and Google reCAPTCHA, each sending the connection's secret as the form
//! field `secret` (`CredentialScheme.form_field`), held with these tests
//! in `tests/fixtures/packages/`.
//!
//! - **Each conforms** to `bot_check`'s suite, against its recordings and
//!   the local fake `jadpo package conform` starts on this machine.
//! - **The secret goes in the body and nowhere else**: a desk's route
//!   checked through Turnstile, against a provider started here, sends
//!   it as the body's last field, and neither the call log, the events
//!   the runtime logs, the spans and calls a check keeps, the answers the
//!   desk gives nor a recording made through the connection hold it.
//!
//! Nothing reaches a network.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::{Output, run};
use jadpo_drivers::package::JsonHttp;
use jadpo_host_native::fetch::NativeFetch;
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::call_log::{CallLog, Seen};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Clock, Ctx, Env};
use jadpo_term::Environment;
use jadpo_test::host::Harness;

use crate::bot_checks::Nothing;
use crate::support::fake_provider::FakeProvider;

/// The secret the desk's connection holds: no case may show it.
const SECRET: &str = "0x4AAAAAAAc5bSecretNeverShown";

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bot-check-packages-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &Environment::empty().with_cwd(cwd))
}

fn said(out: &Output) -> String {
    format!("{}{}", out.stdout, out.stderr)
}

fn package(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/packages")
        .join(name)
}

/// Every file under `from`, in name order.
fn walk(from: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut entries: Vec<PathBuf> = fs::read_dir(from)
        .expect("a folder")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// One of the three packages: its folder, its name in code, and what its
/// connection gives besides its credential and address.
struct Package {
    folder: &'static str,
    name: &'static str,
    settings: &'static str,
}

const TURNSTILE: Package = Package {
    folder: "turnstile",
    name: "Turnstile.v0",
    settings: "",
};
const HCAPTCHA: Package = Package {
    folder: "hcaptcha",
    name: "Hcaptcha.v1",
    settings: "            site_key: \"10000000-ffff-ffff-ffff-000000000001\"\n",
};
const RECAPTCHA: Package = Package {
    folder: "recaptcha",
    name: "Recaptcha.v1",
    settings: "",
};

/// A sales desk whose demo requests are checked through `package`, its
/// connection `shield`, the package's files placed by `place`.
fn desk(root: &Path, package: &Package) {
    write(
        root,
        "app.jadpo",
        &format!(
            "application {{\n    connections: {{\n        shield: {{\n            package: {}\n            credential: config.shield_secret\n            host: config.shield_host\n{}        }}\n    }}\n    bot_check: {{\n        connection: shield\n    }}\n}}\n",
            package.name, package.settings
        ),
    );
    write(
        root,
        "config.jadpo",
        "config {\n    shield_host: Url {\n        default: \"https://provider.invalid\"\n    }\n    shield_secret: Text {\n        secret: true\n    }\n}\n",
    );
    write(
        root,
        "policy.jadpo",
        "use sales\n\npolicy {\n    actions: {\n        sales.request_demo: [Access.public]\n    }\n}\n",
    );
    write(
        root,
        "domains/sales/types/demo_form.jadpo",
        "/// A demo request.\ntype DemoForm = Input {\n    company: Text {\n        max_length: 80\n    }\n}\n",
    );
    write(
        root,
        "domains/sales/types/demo_received.jadpo",
        "/// A demo request taken.\ntype DemoReceived = Output {\n    company: Text {\n        max_length: 80\n    }\n}\n",
    );
    write(
        root,
        "domains/sales/actions/request_demo.jadpo",
        "use sales/types { DemoForm, DemoReceived }\n\n/// Takes a demo request.\naction request_demo(enquiry: DemoForm) -> DemoReceived {\n    return DemoReceived {\n        company: enquiry.company\n    }\n}\n",
    );
    write(
        root,
        "domains/sales/routes/demo_requests.jadpo",
        "use sales/actions { request_demo }\nuse sales/types { DemoForm, DemoReceived }\n\n/// Demo requests, which scripts can't send.\nroutes DemoRequests {\n    prefix: /demo-requests\n\n    POST / {\n        authentication: RouteAuthentication.none\n        input: DemoForm\n        output: DemoReceived\n        status: SuccessStatus.created\n        run: request_demo(input)\n        bot_check: true\n    }\n}\n",
    );
}

/// The desk with `package` installed from its folder, as an app installs
/// it, checked.
fn installed(test: &str, package: &Package) -> PathBuf {
    let root = folder(test);
    desk(&root, package);
    let source = self::package(package.folder);
    let added = jadpo(&root, &["package", "add", source.to_str().expect("a path")]);
    assert_eq!(added.code, 0, "{}", said(&added));
    jadpo(&root, &["records", "update"]);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", said(&checked));
    root
}

/// The desk with `package` as its own integration, in
/// `shared/providers/<folder>/<version>`, so a recording can be made
/// into it.
fn own(test: &str, package: &Package) -> PathBuf {
    let root = folder(test);
    desk(&root, package);
    let source = self::package(package.folder);
    let version = package.name.rsplit('.').next().expect("a version");
    for entry in walk(&source) {
        let relative = entry.strip_prefix(&source).expect("inside");
        let text = fs::read_to_string(&entry).expect("text");
        write(
            &root,
            &format!(
                "shared/providers/{}/{version}/{}",
                package.folder,
                relative.display()
            ),
            &text,
        );
    }
    let updated = jadpo(&root, &["records", "update"]);
    assert_eq!(updated.code, 0, "{}", said(&updated));
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", said(&checked));
    root
}

/// Each case's key and state in a `--json` run.
fn cases(out: &Output) -> Vec<(String, String)> {
    let json: serde_json::Value = serde_json::from_str(&out.stdout).expect("JSON");
    json["data"]["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("no cases: {}", out.stdout))
        .iter()
        .map(|case| {
            (
                case["case"].as_str().unwrap_or_default().to_string(),
                case["state"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn states(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(case, state)| (case.to_string(), state.to_string()))
        .collect()
}

/// Each package passes `bot_check`'s suite against its recordings and a
/// local fake: a token passing, sent where its mapping puts it; one
/// failing; one scoring under the threshold, for reCAPTCHA, the only one
/// that reads a score; and a provider that can't be reached refusing the
/// request.
#[test]
fn each_package_conforms_to_bot_check_against_a_local_fake() {
    for (package, low_score) in [
        (TURNSTILE, "skipped"),
        (HCAPTCHA, "skipped"),
        (RECAPTCHA, "passed"),
    ] {
        let root = installed(&format!("conform-{}", package.folder), &package);
        let out = jadpo(
            &root,
            &["package", "conform", package.folder, "bot_check", "--json"],
        );
        assert_eq!(out.code, 0, "{}: {}", package.name, said(&out));
        assert_eq!(
            cases(&out),
            states(&[
                ("pass", "passed"),
                ("fail", "passed"),
                ("low_score", low_score),
                ("unavailable", "passed"),
            ]),
            "{}: {}",
            package.name,
            out.stdout
        );
        let document: serde_json::Value = serde_json::from_str(&out.stdout).expect("JSON");
        assert_eq!(document["data"]["capability"], "bot_check");
        assert_eq!(document["data"]["against"], "recordings");
    }
    let root = installed("conform-plain", &RECAPTCHA);
    let out = jadpo(&root, &["package", "conform", "recaptcha", "bot_check"]);
    assert_eq!(out.code, 0, "{}", said(&out));
    assert_eq!(
        out.stdout,
        "Conformance suite\n  \
         pass          passed                        its token sent, read as a pass\n  \
         fail          passed                        the verdict read as a fail\n  \
         low score     passed                        under the threshold, a fail\n  \
         unavailable   passed                        a 503 refuses the request\n\
         \n\
         bot_check conforms: Recaptcha.v1, 4 passed, its recordings and a local fake\n",
    );
}

/// A token comes only from the widget in a person's browser, so the
/// suite has no live run.
#[test]
fn bot_check_has_no_live_run() {
    let root = installed("conform-live", &TURNSTILE);
    let out = jadpo(
        &root,
        &["package", "conform", "turnstile", "bot_check", "--live"],
    );
    assert_eq!(out.code, 1, "{}", said(&out));
    assert!(said(&out).contains("conform.refused"), "{}", said(&out));
    assert!(
        said(&out).contains("`bot_check` has no live run"),
        "{}",
        said(&out)
    );
}

/// Each call the development call log is handed, as it shows it.
#[derive(Default)]
struct Shown(RefCell<Vec<String>>);

impl CallLog for Shown {
    fn seen(&self, seen: &Seen<'_>) {
        self.0.borrow_mut().push(format!(
            "{} {} {:?} {:?} {seen:?}",
            seen.method, seen.url, seen.body, seen.answer
        ));
    }
}

/// The desk at `root`, its secret [`SECRET`] and its provider at `host`.
fn program(root: &Path, host: &str) -> Program {
    let loaded = jadpo_db::load(root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let host = host.to_string();
    let values = prepared
        .config(
            &move |name: &str| -> Option<String> {
                match name {
                    "SHIELD_SECRET" => Some(SECRET.to_string()),
                    "SHIELD_HOST" => Some(host.clone()),
                    _ => None,
                }
            },
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

/// A demo request carrying `token`, from `203.0.113.9`.
fn demo(token: &str) -> Request {
    Request {
        method: "POST".to_string(),
        path: "/demo-requests".to_string(),
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("x-bot-check".to_string(), token.to_string()),
        ],
        body: br#"{"company":"Acme"}"#.to_vec(),
        address: Some("203.0.113.9".to_string()),
        ..Request::default()
    }
}

/// The desk's answer to `request`, through the package driver over HTTP;
/// what the call log was shown and what the runtime logged, as text.
fn served(program: &Program, request: &Request) -> (Response, String) {
    let shown = Rc::new(Shown::default());
    let harness = Harness::new(Nothing)
        .at(1_792_400_400_000)
        .random_from(1)
        .with_call_log(Rc::clone(&shown) as Rc<dyn CallLog>);
    let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
    let host = Faked::new(&harness).with("shield", driver);
    let app = program.app();
    let worker = Worker::default();
    let response = jadpo_host_native::Runtime::new()
        .expect("runtime")
        .block_on(serve_request(&app, program, &host, &worker, request));
    let logged = serde_json::Value::from(harness.logged()).to_string();
    let seen = shown.0.borrow().join("\n");
    (response, format!("{seen}\n{logged}"))
}

/// The secret goes out as the body's last field, form-encoded, beside the
/// token and the client's address; it shows nowhere else, whatever the
/// provider answers: not in the call log, the events the runtime logs,
/// the desk's answers, nor the spans and calls a check keeps.
#[test]
fn the_secret_goes_in_the_body_and_nowhere_else() {
    let provider = FakeProvider::start();
    let root = own("secret", &TURNSTILE);
    let program = program(&root, &provider.url);

    provider.answer(200, r#"{"success": true, "hostname": "desk.example"}"#);
    let (taken, shown) = served(&program, &demo("tok-1"));
    assert_eq!(
        taken.status,
        201,
        "{}",
        String::from_utf8_lossy(&taken.body)
    );
    let requests = provider.requests();
    let [request] = requests.as_slice() else {
        panic!("one check: {requests:?}");
    };
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/turnstile/v0/siteverify");
    assert_eq!(
        request.header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(
        request.body,
        format!("remoteip=203.0.113.9&response=tok-1&secret={SECRET}")
    );
    assert_eq!(request.header("authorization"), None);
    assert!(
        request
            .headers
            .iter()
            .all(|(_, value)| !value.contains(SECRET)),
        "{:?}",
        request.headers
    );
    // The call log shows the request as sent, but for its secret.
    assert!(
        shown.contains("remoteip=203.0.113.9&response=tok-1"),
        "{shown}"
    );
    assert!(!shown.contains(SECRET), "{shown}");

    // A token that fails, a secret the provider rejects, an answer that
    // can't be read and a provider that is down: refused, and the secret
    // shown nowhere.
    for (status, answer, expected) in [
        (
            200,
            r#"{"success": false, "error-codes": ["invalid-input-response"]}"#,
            403,
        ),
        (
            200,
            r#"{"success": false, "error-codes": ["invalid-input-secret"]}"#,
            403,
        ),
        (200, "not json", 503),
        (
            400,
            r#"{"success": false, "error-codes": ["bad-request"]}"#,
            503,
        ),
        (503, "", 503),
    ] {
        provider.answer(status, answer);
        let (refused, shown) = served(&program, &demo("tok-2"));
        let body = String::from_utf8_lossy(&refused.body);
        assert_eq!(refused.status, expected, "{answer}: {body}");
        assert!(!body.contains(SECRET), "{body}");
        assert!(!shown.contains(SECRET), "{answer}: {shown}");
        assert!(
            refused
                .headers
                .iter()
                .all(|(_, value)| !value.contains(SECRET)),
            "{:?}",
            refused.headers
        );
    }

    // What a check keeps of its call: its spans and the calls it made.
    provider.answer(200, r#"{"success": true}"#);
    let harness = Harness::new(Nothing).at(1_792_400_400_000).random_from(1);
    let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
    let host = Faked::new(harness).with("shield", driver);
    let mut ctx = Ctx::of(
        &program,
        &host,
        Env {
            seed: Some(7),
            clock: Clock::TEST,
        },
    );
    ctx.allow_standalone_calls();
    let plan = program
        .runtime_plan()
        .routes
        .and_then(|table| table.bot_check.clone())
        .expect("a bot check");
    let verdict = jadpo_host_native::Runtime::new()
        .expect("runtime")
        .block_on(jadpo_runtime::bot_check::check(
            &program,
            &mut ctx,
            &plan,
            Some("tok-3"),
        ));
    assert_eq!(verdict, jadpo_runtime::bot_check::Verdict::Passed);
    let kept = format!("{:?} {:?}", ctx.spans(), ctx.capabilities().calls());
    assert!(!kept.contains(SECRET), "{kept}");
    let last = provider.requests().pop().expect("the check's request");
    assert!(
        last.body.ends_with(&format!("&secret={SECRET}")),
        "{last:?}"
    );
}

/// A recording made through the connection keeps the provider's answer:
/// the secret goes to the provider and into neither the recording nor
/// what `jadpo package record` prints.
#[test]
fn a_recording_never_holds_the_secret() {
    let provider = FakeProvider::start();
    let root = own("record", &TURNSTILE);
    write(
        &root,
        ".env.local",
        &format!("SHIELD_SECRET={SECRET}\nSHIELD_HOST={}\n", provider.url),
    );
    provider.answer(
        200,
        r#"{"success": true, "challenge_ts": "2026-12-03T10:00:00.000Z", "hostname": "desk.example", "error-codes": [], "action": "", "cdata": ""}"#,
    );
    let recorded = jadpo(
        &root,
        &[
            "package",
            "record",
            "shield",
            "siteverify.verify",
            "--input",
            r#"{"response": "XXXX.DUMMY.TOKEN.XXXX"}"#,
        ],
    );
    assert_eq!(recorded.code, 0, "{}", said(&recorded));
    assert!(!said(&recorded).contains(SECRET), "{}", said(&recorded));
    let file = root.join("shared/providers/turnstile/v0/recordings/siteverify.verify.json");
    let kept = fs::read_to_string(&file).expect("the recording");
    assert!(!kept.contains(SECRET), "{kept}");
    let requests = provider.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(
        requests[0].body,
        format!("response=XXXX.DUMMY.TOKEN.XXXX&secret={SECRET}")
    );
}
