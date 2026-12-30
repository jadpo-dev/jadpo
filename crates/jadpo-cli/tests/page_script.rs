//! The script of a page that has something for one to do (area 22, "Pages
//! with a script"; chunk PG8). No feature needs it yet, so these give it to
//! a journey's pages themselves (`Plan::with_page_script`). What the script
//! does is tested in a browser (`jadpo-runtime`'s `tests/page_script/`).

use std::path::Path;

use jadpo_interp::{Prepared, Program};
use jadpo_plan::Plan;
use jadpo_runtime::http::{FIELDS, Request, Response, SCRIPT};
use jadpo_runtime::{Clock, Ctx, Env, NoStore};
use jadpo_test::host::Harness;

use crate::drawn_pages::{FILES, ORDER, header, text};
use crate::served_openapi::project;

/// A request: its method, its path and the headers it has.
type Asked<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// What each of `asked` answers, in the project at `root` with the script on
/// the pages of `journeys`, or as it is without any.
fn answers(root: &Path, journeys: &[&str], asked: &[Asked<'_>]) -> Vec<Response> {
    let loaded = jadpo_db::load(root);
    let plan = Plan::build(&loaded.db, loaded.project);
    let plan = match journeys {
        [] => plan,
        journeys => plan.with_page_script(journeys),
    };
    let program = Program::new(Prepared::from_plan(plan));
    let host = Harness::new(NoStore);
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    asked
        .iter()
        .map(|(method, path, headers)| {
            let request = Request {
                method: (*method).to_string(),
                path: (*path).to_string(),
                headers: headers
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
                ..Request::default()
            };
            runtime.block_on(async {
                let env = Env {
                    seed: Some(1),
                    clock: Clock::TEST,
                };
                let mut ctx = Ctx::of(&program, &host, env);
                jadpo_runtime::http::handle(&program.app(), &program, &mut ctx, &request, "req_1")
                    .await
            })
        })
        .collect()
}

/// Where the script is served.
fn path() -> String {
    let hash = jadpo_value::hash::sha256(SCRIPT.as_bytes());
    let short: String = hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("/_jadpo/page-{short}.js")
}

/// Holds a page with `html`, whose answer began with `head`, to having the
/// script, and `get`, which gives a file's status, head and text, to serving
/// it. `head` may be in small letters, as the tests of Workers read it.
pub(crate) fn has_it(html: &str, head: &str, get: &dyn Fn(&str) -> (u16, String, String)) {
    let hash = jadpo_value::hash::sha256(SCRIPT.as_bytes());
    let hash = format!("sha256-{}", jadpo_value::encoding::to_base64(&hash));
    let path = path();
    let tag = format!("<script src=\"{path}\" integrity=\"{hash}\" data-page=\"");
    // A page that asks for something a script makes easier to give has that
    // one too (`drawn_answers.rs`), allowed by its own hash.
    let fields = html.contains("<script src=\"/_jadpo/fields-");
    let theirs = match fields {
        true => {
            let hash = jadpo_value::hash::sha256(FIELDS.as_bytes());
            format!(" 'sha256-{}'", jadpo_value::encoding::to_base64(&hash))
        }
        false => String::new(),
    };
    let scripts = 1 + usize::from(fields);
    assert_eq!(html.matches("<script").count(), scripts, "{html}");
    assert!(html.contains(&tag), "{html}");
    let policy = line(head, "content-security-policy");
    assert!(
        policy.to_ascii_lowercase().ends_with(&format!(
            "; script-src '{}'{}; connect-src 'self'",
            hash.to_ascii_lowercase(),
            theirs.to_ascii_lowercase()
        )),
        "{policy}"
    );
    // What drew it is on the page and in its header alike.
    let by = line(head, "jadpo-page");
    assert_eq!(by.len(), 8, "{by}");
    assert!(html.contains(&format!("{tag}{by}\"")), "{by}: {html}");

    let (status, head, script) = get(&path);
    assert_eq!(status, 200, "{head}");
    assert_eq!(script, SCRIPT);
    assert_eq!(
        line(&head, "content-type"),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        line(&head, "cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(line(&head, "x-content-type-options"), "nosniff");
}

/// Holds a page to having no script, and its host to serving none.
pub(crate) fn has_none(html: &str, head: &str, get: &dyn Fn(&str) -> (u16, String, String)) {
    assert!(!html.contains("<script"), "{html}");
    assert!(!html.contains("data-notice"), "{html}");
    let policy = line(head, "content-security-policy");
    assert!(policy.starts_with("default-src 'none'"), "{policy}");
    assert!(!policy.contains("script-src"), "{policy}");
    assert!(!policy.contains("connect-src"), "{policy}");
    assert!(!head.to_ascii_lowercase().contains("jadpo-"), "{head}");
    assert_eq!(get(&path()).0, 404);
}

/// The header `name` of an answer that began with `head`.
fn line<'h>(head: &'h str, name: &str) -> &'h str {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(held, _)| held.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.trim())
}

/// `response`'s headers as a host writes them.
fn head(response: &Response) -> String {
    response
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect()
}

#[test]
fn a_page_that_needs_a_script_is_sent_it() {
    let (_dir, root) = project(FILES);
    let ask = |path: &str, headers: &[(&str, &str)]| {
        answers(&root, &["PlaceOrder"], &[("GET", path, headers)]).remove(0)
    };
    let get = |path: &str| {
        let file = ask(path, &[]);
        (file.status, head(&file), text(&file))
    };
    let page = ask(ORDER, &[]);
    assert_eq!(page.status, 200);
    let html = text(&page);
    has_it(&html, &head(&page), &get);
    // Its words are Jadpo's, in the reader's language, and nothing they or
    // the script add is inside `main`, which is all the script replaces.
    let (_, drawn) = html.split_once("<main>").expect("a main");
    let (main, after) = drawn.split_once("</main>").expect("its end");
    assert!(!main.contains("data-notice"), "{main}");
    assert!(
        after.starts_with("<div data-notice data-sending=\"Sending…\" data-lost=\"We couldn&#39;t reach the server."),
        "{after}"
    );
    assert!(
        after.contains("<div role=\"status\"><p></p><p data-report></p></div><button type=\"button\" class=\"secondary\" hidden>Load it</button></div>"),
        "{after}"
    );
    let american = text(&ask(ORDER, &[("accept-language", "en-US")]));
    assert!(
        american.contains(" data-stale=\"We couldn&#39;t update"),
        "{american}"
    );
    // Its style is let in by its hash, as every other is.
    let style = html
        .rsplit_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(style, _)| style)
        .expect("its style");
    let hash = jadpo_value::hash::sha256(style.as_bytes());
    let named = format!(
        " 'sha256-{}'; font-src",
        jadpo_value::encoding::to_base64(&hash)
    );
    assert!(header(&page, "content-security-policy")[0].contains(&named));

    // A refusal is one of its pages too.
    let gone = ask("/orders/00000000-0000-4000-8000-000000000404", &[]);
    assert_eq!(gone.status, 404);
    has_it(&text(&gone), &head(&gone), &get);
    // The API's own answers aren't.
    let json = ask(&format!("/api{ORDER}"), &[]);
    assert!(header(&json, "jadpo-page").is_empty());
    assert!(header(&json, "content-security-policy").is_empty());
}

/// Every other page is what it was before there was a script, to the byte.
#[test]
fn a_page_that_needs_none_is_sent_nothing_more() {
    let (_dir, root) = project(FILES);
    let gone = "/orders/00000000-0000-4000-8000-000000000404";
    let american: &[(&str, &str)] = &[("accept-language", "en-US")];
    let script = path();
    let asked: &[Asked<'_>] = &[
        ("GET", ORDER, &[]),
        ("GET", ORDER, american),
        ("GET", gone, &[]),
        ("POST", ORDER, &[]),
        ("GET", &script, &[]),
    ];
    let without = answers(&root, &[], asked);
    // Nor does another journey's page having one change it.
    let beside = answers(&root, &["SendClaim"], asked);
    for (one, other) in without.iter().zip(&beside).take(4) {
        assert_eq!(one.status, other.status);
        assert_eq!(one.headers, other.headers);
        assert_eq!(text(one), text(other));
    }
    assert_eq!((without[4].status, beside[4].status), (404, 200));

    let html = text(&without[2]);
    has_none(&html, &head(&without[2]), &|_| {
        (without[4].status, String::new(), String::new())
    });
    let look = html
        .split_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(look, _)| look)
        .expect("a look");
    let title = "We can&#39;t find that order.";
    assert_eq!(
        html,
        format!(
            "<!doctype html>\n<html lang=\"en-GB\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><link rel=\"preload\" href=\"/_jadpo/hanken-grotesk-170db667.woff2\" as=\"font\" type=\"font/woff2\" crossorigin><style>{look}</style></head><body class=\"page-place-order\"><main><h1>{title}</h1></main></body></html>\n"
        )
    );
    let hash = jadpo_value::hash::sha256(look.as_bytes());
    let policy = format!(
        "default-src 'none'; style-src 'sha256-{}'; font-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        jadpo_value::encoding::to_base64(&hash)
    );
    let own: Vec<(&str, &str)> = without[2]
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let drawn = [
        ("content-type", "text/html; charset=utf-8"),
        ("cache-control", "no-store"),
        ("vary", "accept-language"),
        ("referrer-policy", "same-origin"),
        ("x-content-type-options", "nosniff"),
        ("content-security-policy", policy.as_str()),
        ("x-request-id", "req_1"),
        ("vary", "accept-encoding"),
    ];
    assert_eq!(own, drawn);
}
