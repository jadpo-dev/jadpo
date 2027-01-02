use super::*;
use crate::spam::Spam;

fn get(root: &Path, path: &str, query: Option<&str>) -> Response {
    Console::new(root, "http://localhost:3000".into()).answer(&Request {
        method: "GET".into(),
        path: path.into(),
        query: query.map(str::to_string),
        headers: vec![("host".into(), "localhost:3001".into())],
        ..Request::default()
    })
}

fn body(response: &Response) -> String {
    String::from_utf8_lossy(&response.body).into_owned()
}

#[test]
fn only_requests_to_this_machine_by_name_are_answered() {
    assert!(local_host(Some("localhost:3001")));
    assert!(local_host(Some("127.0.0.1:3001")));
    assert!(local_host(Some("[::1]:3001")));
    assert!(local_host(Some("inbox.localhost")));
    assert!(!local_host(Some("evil.example:3001")));
    assert!(!local_host(None));
    let root = std::env::temp_dir().join(format!("jadpo-console-{}", std::process::id()));
    let response = Console::new(&root, String::new()).answer(&Request {
        method: "GET".into(),
        path: "/".into(),
        headers: vec![("host".into(), "evil.example".into())],
        ..Request::default()
    });
    assert_eq!(response.status, 421);
}

#[test]
fn the_page_shows_the_newest_mail_its_parts_and_its_health() {
    let root = std::env::temp_dir().join(format!("jadpo-console-mail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let empty = get(&root, "/mail", None);
    assert_eq!(empty.status, 200);
    assert!(body(&empty).contains("No mail yet"));
    let message = jadpo_value::Value::record(
        jadpo_std::email::MESSAGE,
        jadpo_std::email::MESSAGE_FIELDS
            .iter()
            .zip([
                jadpo_value::Value::text("hello@notes.example"),
                jadpo_value::Value::text("mo@notes.example"),
                jadpo_value::Value::text("Sign in <now>"),
                jadpo_value::Value::text(
                    "<html><head></head><body><a href=\"http://localhost:5173/sign-in?token=abc\">Sign in</a> 123456</body></html>",
                ),
                jadpo_value::Value::None,
                jadpo_value::Value::List(Vec::new().into()),
            ])
            .map(|(name, value)| (std::rc::Rc::from(*name), value))
            .collect(),
    );
    dev_inbox::keep(&root, &message, None, 0, Spam::NotInstalled).expect("kept");
    let page = body(&get(&root, "/mail", None));
    assert!(page.contains("Sign in &lt;now&gt;"), "{page}");
    assert!(
        page.contains("Health: <strong>1 problem</strong> · 7 of 8 checks pass"),
        "{page}"
    );
    assert!(page.contains("can&#39;t predict"), "{page}");
    // SpamAssassin isn't installed: said, never that the mail is clean.
    assert!(page.contains("· SpamAssassin not run"), "{page}");
    let health = body(&get(&root, "/mail/mail_1", Some("view=health")));
    assert!(
        health.contains("That doesn&#39;t make the mail clean."),
        "{health}"
    );
    let links = body(&get(&root, "/mail/mail_1", Some("view=links")));
    assert!(links.contains("jadpo email open mail_1 1"));
    let text = body(&get(&root, "/mail/mail_1", Some("view=text")));
    assert!(text.contains("no plain-text part"));
    let framed = get(&root, "/mail/mail_1/body", None);
    assert!(body(&framed).contains("<head><base target=\"_blank\"></head>"));
    assert!(
        framed
            .headers
            .iter()
            .any(|(name, value)| name == "content-security-policy" && value.starts_with("sandbox"))
    );
    assert_eq!(get(&root, "/mail/mail_9", None).status, 404);
    assert_eq!(get(&root, "/nope", None).status, 404);
    // A mail SpamAssassin calls spam: one more problem, its rules shown.
    let report = crate::spam::Report {
        score: "6.2".to_string(),
        required: "5.0".to_string(),
        rules: vec![
            crate::spam::Rule {
                name: "HTML_IMAGE_ONLY_08".to_string(),
                points: "1.5".to_string(),
                description: "BODY: HTML: images with 400-800 bytes of words".to_string(),
            },
            crate::spam::Rule {
                name: "HTML_MESSAGE".to_string(),
                points: "0.0".to_string(),
                description: "BODY: HTML included in message".to_string(),
            },
        ],
    };
    dev_inbox::keep(&root, &message, None, 1, Spam::Ran(report)).expect("kept");
    let page = body(&get(&root, "/mail/mail_2", Some("view=health")));
    assert!(
        page.contains("Health: <strong>2 problems</strong> · 7 of 8 checks pass"),
        "{page}"
    );
    assert!(
        page.contains("SpamAssassin calls it spam: 6.2 points, spam from 5.0"),
        "{page}"
    );
    assert!(
        page.contains("<tr class=\"counts\"><td class=\"pts\">1.5</td><td><code>HTML_IMAGE_ONLY_08</code></td>"),
        "{page}"
    );
    assert!(page.contains("<tr class=\"info\">"), "{page}");
}

/// A project folder of this test's own, holding `files`.
fn kept(name: &str, files: &[(&str, String)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("jadpo-console-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a folder");
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, text).expect("written");
    }
    root
}

fn request(id: &str, status: u16, ms: u64) -> Value {
    json!({
        "requestId": id, "traceId": format!("{id:0<32}"), "at": "2026-12-01T09:00:00Z",
        "method": "GET", "path": "/gizmos", "route": "GET /gizmos",
        "routePlace": "domains/planning/routes/gizmos.jadpo:4",
        "status": status, "code": (status >= 400).then_some("gizmo_gone"), "ms": ms,
        "caller": null, "transactions": [], "emitted": [], "steps": [], "fault": null,
        "failure": null, "flags": { "queries": 1, "unindexed": [] },
        "spans": [{ "kind": "read", "name": "polished_gizmos", "parent": null, "startMs": 0, "ms": ms,
            "rows": 2, "code": null, "statements": [{ "sql": "SELECT \"id\" FROM \"gizmo\" WHERE \"title\" = $1",
            "params": ["hmac-sha256:3f2a9c1e00aa"], "rows": 2 }] }]
    })
}

fn lines(all: &[Value]) -> String {
    all.iter().map(|one| format!("{one}\n")).collect()
}

#[test]
fn faults_come_before_refusals_and_each_place_is_listed_once() {
    let mut broke = request("req_cccc0003", 500, 4);
    broke["code"] = json!("internal_fault");
    broke["fault"] = json!({ "classification": "internal_fault", "frames": ["domains/planning/actions/remind.jadpo:13"] });
    let root = kept(
        "errors",
        &[(
            crate::trace::REQUESTS,
            lines(&[
                request("req_aaaa0001", 404, 1),
                request("req_aaaa0002", 404, 1),
                broke,
                request("req_dddd0004", 200, 9),
            ]),
        )],
    );
    let page = body(&get(&root, "/errors", None));
    let fault = page.find("internal_fault").expect("the fault");
    let refusal = page.find("gizmo_gone").expect("the refusal");
    assert!(fault < refusal, "{page}");
    assert_eq!(page.matches(">gizmo_gone<").count(), 1, "{page}");
    assert!(page.contains("2 times"), "{page}");
    assert!(page.contains("remind.jadpo:13"), "{page}");
    assert!(page.contains("href=\"/requests/req_aaaa0002\""), "{page}");
    // The id is cut to what names it alone.
    assert!(page.contains("jadpo why req_cccc<"), "{page}");
    let trace = body(&get(&root, "/requests/req_aaaa0002", None));
    assert!(trace.contains("jadpo trace req_aaaa0002<"), "{trace}");
    // Only the failed ones, when they are asked for.
    let failed = body(&get(&root, "/", Some("only=failed")));
    assert!(!failed.contains("req_dddd0004"), "{failed}");
    assert!(failed.contains("req_aaaa0001"), "{failed}");
}

#[test]
fn the_slowest_come_first_and_text_is_shown_as_its_mark() {
    let root = kept(
        "slow",
        &[(
            crate::trace::REQUESTS,
            lines(&[
                request("req_aaaa0001", 200, 3),
                request("req_bbbb0002", 200, 40),
                request("req_cccc0003", 200, 5),
            ]),
        )],
    );
    let page = body(&get(&root, "/slow", None));
    assert!(page.contains("3 requests, slowest 40 ms"), "{page}");
    assert!(
        page.contains("<span class=\"figure\">5 ms</span>"),
        "{page}"
    );
    assert!(page.contains("href=\"/requests/req_bbbb0002\""), "{page}");
    let trace = body(&get(&root, "/requests/req_bbbb", None));
    assert!(trace.contains("$1 title</span> text #3f2a9c1e"), "{trace}");
    assert!(
        trace.contains("jadpo watch route &quot;GET /gizmos&quot;"),
        "{trace}"
    );
    assert_eq!(get(&root, "/requests/req_ffff", None).status, 404);
    assert_eq!(get(&root, "/requests/t-00000000", None).status, 404);
}

#[test]
fn what_a_page_shows_is_escaped() {
    let mut nasty = request("req_aaaa0001", 404, 1);
    nasty["path"] = json!("/<script>x</script>");
    nasty["route"] = Value::Null;
    nasty["code"] = json!("<b>gone</b>");
    nasty["spans"][0]["name"] = json!("<i>read</i>");
    let root = kept("escaped", &[(crate::trace::REQUESTS, lines(&[nasty]))]);
    for path in ["/", "/errors", "/slow", "/requests/req_aaaa0001"] {
        let page = body(&get(&root, path, None));
        for raw in ["<script>x", "<b>gone", "<i>read"] {
            assert!(!page.contains(raw), "{path}: {page}");
        }
    }
}

#[test]
fn a_failed_tests_trace_is_listed_once_and_opened() {
    let trace = |name: &str| {
        json!({ "traceId": "t-1", "test": { "name": name, "location": "a.test.jadpo:3", "ran": "interpreted" },
            "spans": [], "transactions": [], "emitted": [], "steps": [], "failure": null, "fault": null })
        .to_string()
    };
    let root = kept(
        "tests",
        &[
            ("build/test/traces/t-0000000a.json", trace("adds a gizmo")),
            ("build/test/traces/t-0000000b.json", trace("adds a gizmo")),
            ("build/test/traces/t-0000000c.json", trace("finishes one")),
        ],
    );
    let page = body(&get(&root, "/tests", None));
    assert_eq!(page.matches(">adds a gizmo<").count(), 1, "{page}");
    assert!(page.contains("the newest of 2"), "{page}");
    let one = get(&root, "/tests/t-0000000c", None);
    assert_eq!(one.status, 200);
    assert!(body(&one).contains("finishes one"), "{}", body(&one));
    assert!(body(&one).contains("jadpo trace t-0000000c"));
    assert_eq!(get(&root, "/tests/t-..", None).status, 404);
}

#[test]
fn nothing_kept_says_what_to_do() {
    let root = kept("empty", &[]);
    for (path, says) in [
        ("/", "No requests yet"),
        ("/errors", "No errors"),
        ("/slow", "Nothing to time yet"),
        ("/logs", "logged anything yet"),
        ("/mail", "No mail yet"),
        ("/tests", "No failed tests kept"),
    ] {
        let page = get(&root, path, None);
        assert_eq!(page.status, 200, "{path}");
        assert!(body(&page).contains(says), "{path}: {}", body(&page));
    }
}

/// A file a stopped `jadpo dev` left names an address nothing of its own
/// answers at.
#[test]
fn a_console_that_has_stopped_is_not_running() {
    let root = kept("stopped", &[]);
    assert_eq!(running(&root), None);
    remember(&root, "http://localhost:1");
    assert_eq!(running(&root), None);
    forget(&root);
    assert!(!root.join(ADDRESS).exists());
}
