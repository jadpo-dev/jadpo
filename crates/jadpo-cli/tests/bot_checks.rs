//! Bot protection (area 16, "Bot protection"; chunk C5): a sales desk
//! whose demo-request route says `bot_check: true`, checked through a
//! package that fills `bot_check` and scores each request.
//!
//! - **In tests** every check passes through the local driver, and a test
//!   scripts `bot_check_failed`, `passed` or `unavailable`: the project's
//!   own tests, which the gate's compiled step also runs compiled with
//!   the same records (`compiled.rs`, "bot checks"), so both executors
//!   refuse a failed token and let a good one through.
//! - **Through the package** the token in `X-Bot-Check` goes out mapped
//!   onto its operation with the client's address and the connection's
//!   site key; its answer's verdict, and its score against the
//!   connection's threshold, decide. No token is refused without a call;
//!   a provider that can't be reached refuses the request, unless
//!   `pass_when_unreachable: true` lets it through.
//!
//! Nothing reaches a network: the package's driver is a fake answering as
//! the provider would.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Answer, Capability, Fake, Faked, Scripted};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, Isolation, LocalFuture, Row, SqlValue, StoreError, Transaction};
use jadpo_test::host::Harness;
use jadpo_value::Value;

const PACKAGE: &str = "shared/providers/acme_shield/v1";

/// The desk: `app.jadpo` with `bot_check:` as given.
fn app(bot_check: &str) -> String {
    format!(
        "application {{\n    connections: {{\n        shield: {{\n            package: AcmeShield.v1\n            credential: config.shield_key\n            host: config.shield_host\n            site_key: config.shield_site\n        }}\n    }}\n    bot_check: {{\n        connection: shield\n{bot_check}    }}\n}}\n"
    )
}

/// The desk's files, its package's included, and its route's tests.
pub fn files() -> Vec<(String, String)> {
    files_with("")
}

fn files_with(bot_check: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![
        ("app.jadpo".into(), app(bot_check)),
        (
            "config.jadpo".into(),
            "config {\n    shield_host: Url {\n        default: \"https://shield.example\"\n    }\n    shield_key: Text {\n        secret: true\n    }\n    shield_site: Text {\n        default: \"site-1\"\n    }\n}\n".into(),
        ),
        (
            "policy.jadpo".into(),
            "use sales\n\npolicy {\n    actions: {\n        sales.request_demo: [Access.public]\n    }\n}\n".into(),
        ),
        (
            "domains/sales/types/demo_form.jadpo".into(),
            "/// A demo request.\ntype DemoForm = Input {\n    company: Text {\n        max_length: 80\n    }\n}\n".into(),
        ),
        (
            "domains/sales/types/demo_received.jadpo".into(),
            "/// A demo request taken.\ntype DemoReceived = Output {\n    company: Text {\n        max_length: 80\n    }\n}\n".into(),
        ),
        (
            "domains/sales/actions/request_demo.jadpo".into(),
            "use sales/types { DemoForm, DemoReceived }\n\n/// Takes a demo request.\naction request_demo(enquiry: DemoForm) -> DemoReceived {\n    return DemoReceived {\n        company: enquiry.company\n    }\n}\n".into(),
        ),
        (
            "domains/sales/routes/demo_requests.jadpo".into(),
            "use sales/actions { request_demo }\nuse sales/types { DemoForm, DemoReceived }\n\n/// Demo requests, which scripts can't send.\nroutes DemoRequests {\n    prefix: /demo-requests\n\n    POST / {\n        authentication: RouteAuthentication.none\n        input: DemoForm\n        output: DemoReceived\n        status: SuccessStatus.created\n        run: request_demo(input)\n        bot_check: true\n    }\n}\n".into(),
        ),
        (
            "domains/sales/routes/demo_requests.test.jadpo".into(),
            "use sales/types { DemoForm }\n\ntest \"a request whose token passes is taken\" {\n    var response: Response = request {\n        method: HttpMethod.post\n        path: \"/demo-requests\"\n        input: DemoForm {\n            company: \"Acme\"\n        }\n    }\n    assert response.status == 201\n}\n\ntest \"a request whose token fails is refused before it runs\" {\n    fakes: {\n        bot_check: [bot_check_failed, passed]\n    }\n    var refused: Response = request {\n        method: HttpMethod.post\n        path: \"/demo-requests\"\n        input: DemoForm {\n            company: \"Acme\"\n        }\n    }\n    assert refused.status == 403\n    assert refused.code == \"bot_check_failed\"\n    var taken: Response = request {\n        method: HttpMethod.post\n        path: \"/demo-requests\"\n        input: DemoForm {\n            company: \"Acme\"\n        }\n    }\n    assert taken.status == 201\n}\n\ntest \"a provider that can't be reached refuses the request\" {\n    fakes: {\n        bot_check: [unavailable]\n    }\n    var refused: Response = request {\n        method: HttpMethod.post\n        path: \"/demo-requests\"\n        input: DemoForm {\n            company: \"Acme\"\n        }\n    }\n    assert refused.status == 503\n    assert refused.code == \"unavailable\"\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/package.jadpo"),
            "/// Acme Shield.\npackage AcmeShield.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/provider.jadpo"),
            "/// Acme Shield's token check, each request carrying the account's key\n/// as a bearer credential.\nprovider {\n    protocol: Protocol.json_http\n    credential: CredentialScheme.bearer\n    error_code: \"code\"\n    settings: {\n        site_key: Text\n        score_threshold: Decimal {\n            default: 0.5\n        }\n    }\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/resources/siteverify.jadpo"),
            "public resource siteverify {\n    verify: {\n        method: HttpMethod.post\n        path: \"/siteverify\"\n        input: VerifyRequest\n        output: TokenVerdict\n        changes: false\n        source: PackageSource.written\n    }\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/types/verify_request.jadpo"),
            "/// A token to check.\npublic type VerifyRequest = Object {\n    response: Text {\n        personal: none\n    }\n    remoteip: Text? {\n        personal: PersonalData.online\n    }\n    sitekey: Text {\n        personal: none\n    }\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/types/token_verdict.jadpo"),
            "/// Whether the token passed, and how likely its sender is a person.\npublic type TokenVerdict = Object {\n    token_valid: Bool\n    score: Decimal?\n}\n".into(),
        ),
        (
            format!("{PACKAGE}/provides/bot_check.jadpo"),
            "/// Checks each token with the address it came from; a request scoring\n/// under the connection's threshold fails.\nprovide bot_check {\n    check: {\n        call: siteverify.verify\n        input: {\n            response: check.token\n            remoteip: check.client_address\n            sitekey: settings.site_key\n        }\n        passed: response.token_valid\n        score: response.score\n        threshold: settings.score_threshold\n    }\n}\n".into(),
        ),
    ];
    out.sort();
    out
}

fn root(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bot-checks-c5-{name}"))
}

fn write(root: &Path, files: &[(String, String)]) {
    let _ = std::fs::remove_dir_all(root);
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
}

/// The desk, checked and loaded, its settings their defaults.
fn program(name: &str, bot_check: &str) -> Program {
    let root = root(name);
    write(&root, &files_with(bot_check));
    let done = crate::ai_providers::jadpo(&root, &["records", "update"]);
    assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:#?}",
            problems
                .iter()
                .map(|p| p.message.clone())
                .collect::<Vec<_>>()
        )
    });
    let values = prepared
        .config(
            &|name: &str| -> Option<String> {
                (name == "SHIELD_KEY").then(|| "sk_test_shield".to_string())
            },
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

/// A demo request with `token` in `X-Bot-Check`, from `203.0.113.9`.
fn demo(token: Option<&str>) -> Request {
    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if let Some(token) = token {
        headers.push(("x-bot-check".to_string(), token.to_string()));
    }
    Request {
        method: "POST".to_string(),
        path: "/demo-requests".to_string(),
        headers,
        body: br#"{"company":"Acme"}"#.to_vec(),
        address: Some("203.0.113.9".to_string()),
        ..Request::default()
    }
}

fn code(response: &Response) -> String {
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap_or_default();
    body["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// A store the desk never asks for anything: it keeps nothing.
pub(crate) struct Nothing;

impl Database for Nothing {
    fn begin_at(
        &self,
        _isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        Box::pin(async { Err(StoreError::Unavailable) })
    }

    fn query_once<'a>(
        &'a self,
        _sql: &'a str,
        _params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async { Err(StoreError::Unavailable) })
    }
}

/// The provider's answer to a token it passes.
fn passing() -> Answer {
    Answer::Wire(Rc::from(r#"{"token_valid": true}"#))
}

/// `request` answered by `program`, the provider giving each call the
/// next of `answers` and then `otherwise`; and what was sent it.
fn answered(
    program: &Program,
    (answers, otherwise): (&[Answer], Answer),
    request: &Request,
) -> (Response, Vec<Value>) {
    let fake = Rc::new(Fake::answering(otherwise));
    for answer in answers {
        fake.script("siteverify.verify", Scripted::Answer(answer.clone()));
    }
    let harness = Harness::new(Nothing).at(1_792_400_400_000).random_from(1);
    let host = Faked::new(harness).with("shield", Rc::clone(&fake) as Rc<dyn Capability>);
    let app = program.app();
    let worker = Worker::default();
    let response = jadpo_host_native::Runtime::new()
        .expect("runtime")
        .block_on(serve_request(&app, program, &host, &worker, request));
    let sent = fake.sent().into_iter().map(|call| call.input).collect();
    (response, sent)
}

fn field<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    match value {
        Value::Record(record) => record.get(name),
        _ => None,
    }
}

/// The token goes out mapped onto the package's operation with the
/// client's address and the connection's site key, and the request runs
/// once its provider passes it; one it doesn't, or one scoring under the
/// threshold, is refused as `bot_check_failed`; one with no token is
/// refused without a call.
#[test]
fn a_route_refuses_a_failed_token_and_passes_a_good_one_through_its_package() {
    let program = program("package", "");
    let (passed, sent) = answered(&program, (&[], passing()), &demo(Some("tok-1")));
    assert_eq!(
        passed.status,
        201,
        "{}",
        String::from_utf8_lossy(&passed.body)
    );
    let [input] = sent.as_slice() else {
        panic!("one check: {sent:?}");
    };
    assert_eq!(field(input, "response"), Some(&Value::text("tok-1")));
    assert_eq!(field(input, "remoteip"), Some(&Value::text("203.0.113.9")));
    assert_eq!(field(input, "sitekey"), Some(&Value::text("site-1")));

    let failed = Answer::Wire(Rc::from(r#"{"token_valid": false}"#));
    let (refused, _) = answered(&program, (&[failed], passing()), &demo(Some("tok-2")));
    assert_eq!(
        (refused.status, code(&refused).as_str()),
        (403, "bot_check_failed")
    );

    let low = Answer::Wire(Rc::from(r#"{"token_valid": true, "score": "0.3"}"#));
    let (refused, _) = answered(&program, (&[low], passing()), &demo(Some("tok-3")));
    assert_eq!(
        (refused.status, code(&refused).as_str()),
        (403, "bot_check_failed")
    );
    let high = Answer::Wire(Rc::from(r#"{"token_valid": true, "score": "0.9"}"#));
    let (taken, _) = answered(&program, (&[high], passing()), &demo(Some("tok-4")));
    assert_eq!(
        taken.status,
        201,
        "{}",
        String::from_utf8_lossy(&taken.body)
    );

    let (refused, sent) = answered(&program, (&[], passing()), &demo(None));
    assert_eq!(
        (refused.status, code(&refused).as_str()),
        (403, "bot_check_failed")
    );
    assert!(sent.is_empty(), "no token, no call: {sent:?}");
}

/// A provider that can't be reached refuses the request, so the check
/// fails closed; with `pass_when_unreachable: true` the request runs.
#[test]
fn an_unreachable_provider_fails_closed_unless_accepted() {
    let closed = program("closed", "");
    let (refused, _) = answered(&closed, (&[], Answer::Unavailable), &demo(Some("tok-1")));
    assert_eq!(
        (refused.status, code(&refused).as_str()),
        (503, "unavailable")
    );
    let open = program("open", "        pass_when_unreachable: true\n");
    let (taken, _) = answered(&open, (&[], Answer::Unavailable), &demo(Some("tok-1")));
    assert_eq!(
        taken.status,
        201,
        "{}",
        String::from_utf8_lossy(&taken.body)
    );
}
