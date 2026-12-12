//! One trace across two apps (area 16, "Jadpo's own calls to the apps it
//! trusts"; chunk O8). The invoicing app is area 16's from "Trace context
//! and request IDs from outside", which trusts the `orders` app's calls;
//! the orders app is the one beside it, which calls the invoicing app
//! through a package made from its API and names that connection in its
//! own `trusted_callers:`. A request to the orders app calls the invoicing
//! app, its request carrying `traceparent` for the call's span, and the
//! invoicing app's request, signed in with the key it gave `orders`,
//! continues that trace beneath the call: one trace, as each app sends it
//! over OTLP. With the connection left out of the list, nothing about the
//! trace is sent, and the invoicing app keeps a trace of its own.
//!
//! The orders app's package driver is the real one; only its transport is
//! the invoicing app's HTTP component, run in the same process, so nothing
//! reaches a network. The invoicing app's database is the one
//! `JADPO_TEST_DATABASE_URL` names or started from the machine's
//! PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_drivers::package::{Fetch, FetchError, JsonHttp};
use jadpo_host_native::Runtime;
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::http::{Request, Response, handle};
use jadpo_runtime::outbox::Trace;
use jadpo_runtime::spans::Kind;
use jadpo_runtime::telemetry::{Invocation, Resource, What, otlp};
use jadpo_runtime::{Executor, LocalFuture, NoStore, Outcome};
use jadpo_test::host::Harness;
use jadpo_value::Value;
use serde_json::Value as Json;

use crate::app_packages::{ok, page_project};
use crate::http::{tempdir, write};

const AREA_16: &str = include_str!("../../../docs/language/16-built-in-services.md");

/// When the test starts: 2026-12-12T09:00:00Z.
const T0: i64 = 1_797_066_000_000;

/// Where the orders app's settings say the invoicing app is.
const INVOICING_URL: &str = "https://invoicing.example";

/// The orders app's `telemetry:` section, which names the invoicing app.
const TRUSTING: &str = "    telemetry: {\n        trusted_callers: [\"invoicing\"]\n    }\n";

/// The invoicing app, area 16's, in `<dir>/invoicing`, migrated.
fn invoicing(dir: &Path) -> PathBuf {
    let root = dir.join("invoicing");
    for (path, text) in page_project(AREA_16, "trace-context") {
        write(&root, &path, &text);
    }
    ok(&root, &["migrate", "new", "initial"]);
    ok(&root, &["records", "update"]);
    root
}

/// The orders app beside it, in `<dir>/<name>`, as the page shows it, the
/// package made from the invoicing app's API among its files; without its
/// `telemetry:` section unless `trusting`.
fn orders(dir: &Path, name: &str, trusting: bool) -> PathBuf {
    let root = dir.join(name);
    for (path, text) in page_project(AREA_16, "trace-orders") {
        let text = if path == "app.jadpo" && !trusting {
            assert!(text.contains(TRUSTING), "{text}");
            text.replace(TRUSTING, "")
        } else {
            text
        };
        write(&root, &path, &text);
    }
    ok(&root, &["records", "update"]);
    root
}

/// `root`'s program, checked, its settings from `variables`.
fn program(root: &Path, variables: &dyn Fn(&str) -> Option<String>) -> Program {
    ok(root, &["check"]);
    let loaded = jadpo_db::load(root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let values = prepared
        .config(
            &|name: &str| variables(name),
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

/// The invoicing app as the orders app's package driver reaches it: each
/// request handed to its HTTP component, and what it answered kept with
/// the request as it arrived.
struct Invoicing {
    program: Program,
    harness: Harness<jadpo_host_native::Postgres>,
    answered: RefCell<Vec<(Request, Response)>>,
}

impl Fetch for Invoicing {
    fn fetch<'a>(
        &'a self,
        request: &'a jadpo_runtime::provider::Request,
    ) -> LocalFuture<'a, Result<jadpo_runtime::provider::Response, FetchError>> {
        Box::pin(async move {
            let path = request
                .url
                .strip_prefix(INVOICING_URL)
                .expect("sent to the invoicing app's address");
            let arrived = Request {
                method: request.method.word().to_string(),
                path: path.to_string(),
                headers: request
                    .headers
                    .iter()
                    .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
                    .collect(),
                body: request.body.clone().unwrap_or_default().into_bytes(),
                address: Some("192.0.2.30".into()),
                ..Request::default()
            };
            let app = self.program.app();
            let mut ctx = self.harness.ctx(&self.program);
            let mut response =
                handle(&app, &self.program, &mut ctx, &arrived, "req_invoicing").await;
            // What a host hands its telemetry, as a deployable does.
            response.spans = ctx.take_spans();
            drop(ctx);
            let answer = jadpo_runtime::provider::Response {
                status: response.status,
                headers: response.headers.clone(),
                body: response.body.clone(),
            };
            self.answered.borrow_mut().push((arrived, response));
            Ok(answer)
        })
    }
}

/// `response`'s trace as its app sends it over OTLP: each of its spans.
fn sent_spans(program: &dyn Executor, request: &Request, response: &Response) -> Vec<Json> {
    let trace = response.trace.expect("a trace");
    let invocation = Invocation {
        what: What::Request {
            method: &request.method,
            route: response.route.as_deref(),
            status: response.status,
            request_id: response.header("x-request-id"),
        },
        trace: Some(trace),
        parent: response.outside.as_ref().and_then(|outside| outside.parent),
        link: response.outside.as_ref().and_then(|outside| outside.link),
        outside: &[],
        start_ms: T0,
        began: None,
        ms: 1,
        spans: &response.spans,
        recorded: &response.recorded,
        failure: None,
        fault: None,
        path: None,
        program,
    };
    let mut drawn = 0u8;
    let mut id = || {
        drawn += 1;
        [0x5a, 0, 0, 0, 0, 0, 0, drawn]
    };
    let sent = otlp::traces(&Resource::default(), &invocation, trace, &mut id);
    sent["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .expect("spans")
        .clone()
}

/// The span named `name` among `spans`.
fn named<'s>(spans: &'s [Json], name: &str) -> &'s Json {
    spans
        .iter()
        .find(|span| span["name"] == name)
        .unwrap_or_else(|| panic!("a span named {name}: {spans:#?}"))
}

/// Lowercase hex, as OTLP's JSON writes an id.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The done condition, and the same two apps without the orders app's
/// trust: each orders request calls the invoicing app, signed in with the
/// key it gave `orders`.
#[test]
fn a_trace_crosses_from_one_app_into_another_that_trusts_it() {
    let dir = tempdir::Dir::new("trace-across-apps");
    let invoicing_root = invoicing(dir.path());
    let trusting_root = orders(dir.path(), "orders", true);
    let untrusting_root = orders(dir.path(), "orders-untrusting", false);
    // Checked before the databases, so a page that no longer checks fails
    // here even where live tests are skipped.
    for root in [&invoicing_root, &trusting_root, &untrusting_root] {
        ok(root, &["check"]);
    }
    if !jadpo_test::live() {
        return;
    }
    let loaded = jadpo_db::load(&invoicing_root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.values().next().expect("one store").clone();
    let database = crate::deployable::as_url(&url);
    let invoicing_program = program(&invoicing_root, &|_| Some(database.clone()));
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        // The invoicing app gives `orders` its key.
        let harness = Harness::postgres(&url).at(T0).random_from(0);
        let id = invoicing_program
            .plan()
            .find("add_service")
            .expect("the action");
        let mut ctx = harness.ctx(&invoicing_program);
        // As a seed would, with no caller.
        ctx.set_unpoliced();
        let key = match invoicing_program
            .run(&mut ctx, id, vec![Value::text("orders")])
            .await
        {
            Outcome::Value(Value::Text(key)) => key.to_string(),
            other => panic!("the key is issued: {other:?}"),
        };
        drop(ctx);
        let invoicing = Rc::new(Invoicing {
            program: invoicing_program,
            harness: Harness::postgres(&url).at(T0 + 1_000).random_from(1),
            answered: RefCell::new(Vec::new()),
        });

        // One request to the orders app, its call to the invoicing app
        // sent through the package driver.
        let cross = async |root: &Path| {
            let key = key.clone();
            let orders = program(root, &move |name| match name {
                "INVOICING_URL" => Some(INVOICING_URL.to_string()),
                "INVOICING_SERVICE_KEY" => Some(key.clone()),
                _ => None,
            });
            let harness = Harness::new(NoStore).at(T0 + 1_000).random_from(2);
            let driver: Rc<dyn Capability> =
                Rc::new(JsonHttp::new(Rc::clone(&invoicing) as Rc<dyn Fetch>));
            let host = Faked::new(&harness).with("invoicing", driver);
            let request = Request {
                method: "POST".into(),
                path: "/account-checks".into(),
                address: Some("192.0.2.20".into()),
                ..Request::default()
            };
            let app = orders.app();
            let mut ctx = harness.ctx_on(&orders, &host);
            let mut response = handle(&app, &orders, &mut ctx, &request, "req_orders").await;
            response.spans = ctx.take_spans();
            drop(ctx);
            assert_eq!(
                response.status,
                204,
                "{}",
                String::from_utf8_lossy(&response.body)
            );
            let spans = sent_spans(&orders, &request, &response);
            let (arrived, answered) = invoicing
                .answered
                .borrow_mut()
                .pop()
                .expect("the invoicing app was called");
            assert_eq!(
                (answered.status, answered.route.as_deref()),
                (200, Some("GET /me")),
                "{}",
                String::from_utf8_lossy(&answered.body)
            );
            (response, spans, arrived, answered)
        };

        // Trusting it, the orders app's call names its span to the
        // invoicing app, which continues the trace beneath it.
        let (response, spans, arrived, answered) = cross(&trusting_root).await;
        let trace = response.trace.expect("the orders request's trace");
        let named_by = Trace::parse(arrived.header("traceparent").expect("a traceparent"))
            .expect("one W3C Trace Context reads");
        assert_eq!(
            named_by.trace_id, trace.trace_id,
            "the orders request's trace"
        );
        assert!(arrived.header("tracestate").is_none(), "never sent");
        let call = response
            .spans
            .iter()
            .find(|span| {
                span.kind
                    == Kind::Call {
                        connection: "invoicing".into(),
                        operation: "me.list".into(),
                    }
            })
            .expect("the call's span");
        assert_eq!(
            call.sent_as,
            Some(named_by.span_id),
            "named by its own span"
        );
        let continued = answered.trace.expect("the invoicing request's trace");
        assert_eq!(continued.trace_id, trace.trace_id, "one trace");
        assert_eq!(
            answered.outside.as_ref().and_then(|outside| outside.parent),
            Some(named_by.span_id),
            "beneath the orders app's call"
        );
        // As each app sends it: the call's span under the id it named,
        // and the invoicing app's request its child, in the same trace.
        let sent_call = named(&spans, "invoicing.me.list");
        assert_eq!(sent_call["traceId"], hex(&trace.trace_id));
        assert_eq!(sent_call["spanId"], hex(&named_by.span_id));
        let program = &invoicing.program;
        let theirs = sent_spans(program, &arrived, &answered);
        let root = named(&theirs, "GET /me");
        assert_eq!(root["traceId"], hex(&trace.trace_id));
        assert_eq!(root["parentSpanId"], hex(&named_by.span_id));
        assert!(root.get("links").is_none(), "{root}");

        // Not trusting it, nothing about the trace leaves the orders app:
        // its call still has its span, and the invoicing app's request a
        // trace of its own.
        let (response, spans, arrived, answered) = cross(&untrusting_root).await;
        let trace = response.trace.expect("the orders request's trace");
        assert!(
            arrived.header("traceparent").is_none(),
            "{:?}",
            arrived.headers
        );
        assert_eq!(
            named(&spans, "invoicing.me.list")["traceId"],
            hex(&trace.trace_id)
        );
        let own = answered.trace.expect("the invoicing request's trace");
        assert_ne!(own.trace_id, trace.trace_id, "a trace of its own");
        assert_eq!(
            answered.outside.as_ref().and_then(|outside| outside.parent),
            None
        );
    });
}
