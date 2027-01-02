//! The developer console (area 17, "The developer console"; chunk V1):
//! `jadpo dev` serves it on a port of its own on this machine, and it
//! shows as web pages what the commands read: the requests `jadpo dev`
//! answered and each one's trace ([`requests`], [`trace_page`]), errors
//! grouped by place, the slowest routes and queries, its logs and metrics
//! and the traces failed tests kept ([`evidence`]), and the mail it caught
//! ([`mail`]).
//!
//! It only reads, and only what is kept under `build/`; where there is
//! something to do, a page names the command. It shows what `jadpo trace`
//! shows, text as its keyed hash, and what was sent to a provider not at
//! all: the command that prints either is beside it. Mail alone is shown
//! whole.
//!
//! Only a request addressed to this machine by name is answered, so a page
//! elsewhere can't read it by pointing a name of its own at it.
//!
//! `jadpo console` opens it in the browser ([`console`]), at the address
//! `jadpo dev` writes to [`ADDRESS`] while it serves one.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use jadpo_diag::{Diagnostic, rule};
use jadpo_runtime::http::{Request, Response};
use jadpo_std::email::escape_html as esc;
use jadpo_term::{Block, Json, Outcome, Screen};
use serde_json::{Value, json};

use crate::dev_inbox::{self, Mail};
use crate::run::{Call, Reply};

mod evidence;
mod mail;
mod requests;
mod trace_page;

const STYLE: &str = include_str!("console/page.css");
const SCRIPT: &str = include_str!("console/page.js");

/// Where `jadpo dev` says it serves the console, relative to the project.
const ADDRESS: &str = "build/dev/console.json";

/// The console of the project at `root`.
#[derive(Clone)]
pub(crate) struct Console {
    root: PathBuf,
    /// The app's own address, which an empty list of requests names.
    app: String,
}

/// What every page reads: its counts are in the list of pages.
struct Kept {
    /// The project's folder, as the heading names it.
    project: String,
    app: String,
    /// Each request's timeline, oldest first.
    requests: Vec<Value>,
    mails: Vec<Mail>,
    tests: Vec<evidence::Failed>,
}

/// The pages, in the order they are listed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Requests,
    Errors,
    Slow,
    Logs,
    Mail,
    Tests,
}

impl Page {
    const ALL: [Page; 6] = [
        Page::Requests,
        Page::Errors,
        Page::Slow,
        Page::Logs,
        Page::Mail,
        Page::Tests,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::Requests => "Requests",
            Page::Errors => "Errors",
            Page::Slow => "Slow",
            Page::Logs => "Logs and metrics",
            Page::Mail => "Mail",
            Page::Tests => "Failed tests",
        }
    }

    fn address(self) -> &'static str {
        match self {
            Page::Requests => "/",
            Page::Errors => "/errors",
            Page::Slow => "/slow",
            Page::Logs => "/logs",
            Page::Mail => "/mail",
            Page::Tests => "/tests",
        }
    }

    /// What it holds, counted, and whether that is something wrong.
    fn count(self, kept: &Kept) -> Option<(usize, bool)> {
        match self {
            Page::Requests => Some((kept.requests.len(), false)),
            Page::Errors => Some((kept.requests.iter().filter(|one| failed(one)).count(), true)),
            Page::Mail => Some((kept.mails.len(), false)),
            Page::Tests => Some((kept.tests.len(), true)),
            Page::Slow | Page::Logs => None,
        }
    }
}

/// A page as it is written into the console's own.
struct Shown {
    page: Page,
    /// The browser's title, before the project's name.
    title: String,
    body: String,
    /// Whether it changes as the app runs: it is drawn again while its
    /// reader is at its top, and offered otherwise.
    follows: bool,
    status: u16,
}

impl Shown {
    fn new(page: Page, body: String) -> Shown {
        Shown {
            page,
            title: page.title().to_string(),
            body,
            follows: true,
            status: 200,
        }
    }

    /// One of a page's own, which has an address of its own and stays as
    /// it is.
    fn one(page: Page, title: String, body: String) -> Shown {
        Shown {
            title,
            follows: false,
            ..Shown::new(page, body)
        }
    }

    /// Something a page no longer holds.
    fn missing(page: Page, heading: &str, why: &str) -> Shown {
        Shown {
            status: 404,
            ..Shown::one(
                page,
                heading.to_string(),
                format!(
                    "{}<h1>{}</h1><p class=\"lead\">{why}</p>",
                    back(page),
                    esc(heading)
                ),
            )
        }
    }
}

impl Console {
    pub(crate) fn new(root: &Path, app: String) -> Console {
        Console {
            root: root.to_path_buf(),
            app,
        }
    }

    /// What the console answers `request` with.
    pub(crate) fn answer(&self, request: &Request) -> Response {
        if !local_host(request.header("host")) {
            return plain(
                421,
                "The console answers only requests addressed to localhost.",
            );
        }
        if request.method != "GET" && request.method != "HEAD" {
            let mut response = plain(405, "The console is read-only.");
            response.headers.push(("allow".into(), "GET, HEAD".into()));
            return response;
        }
        let asked = |name: &str| {
            request
                .query
                .as_deref()
                .and_then(|query| {
                    query.split('&').find_map(|pair| {
                        let (key, value) = pair.split_once('=')?;
                        (key == name).then_some(value)
                    })
                })
                .unwrap_or("")
        };
        let root = self.root.as_path();
        let segments: Vec<&str> = request.path.trim_matches('/').split('/').collect();
        match segments.as_slice() {
            // A browser asks for one unprompted, and there is none.
            ["favicon.ico"] => return respond(204, "image/x-icon", Vec::new(), Vec::new()),
            ["state.json"] => {
                let body = json!({ "pid": std::process::id(), "stamp": stamp(root) });
                return respond(
                    200,
                    "application/json",
                    format!("{body}\n").into_bytes(),
                    Vec::new(),
                );
            }
            ["mail", id, "body"] => return mail::body(root, id),
            ["mail", id, "attachments", index] => return mail::attachment(root, id, index),
            _ => {}
        }
        // Read before what it is of, so a change between the two is seen
        // as one.
        let stamp = stamp(root);
        let kept = self.kept();
        let shown = match segments.as_slice() {
            [""] => requests::list(&kept, asked("only")),
            ["requests", id] => trace_page::request(root, &kept, id),
            ["errors"] => requests::errors(&kept),
            ["slow"] => requests::slow(&kept),
            ["logs"] => evidence::logs(root, &kept),
            ["mail"] => mail::list(&kept, asked("view")),
            ["mail", id] => mail::one(&kept, id, asked("view")),
            ["tests"] => evidence::tests(&kept),
            ["tests", id] => trace_page::test(root, id),
            _ => return plain(404, "There is nothing here."),
        };
        framed(&kept, &shown, &stamp)
    }

    fn kept(&self) -> Kept {
        let folder = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone());
        Kept {
            project: folder
                .file_name()
                .map_or_else(|| "app".into(), |name| name.to_string_lossy().into_owned()),
            app: self.app.clone(),
            requests: crate::trace::lines(&self.root, crate::trace::REQUESTS),
            mails: dev_inbox::read_all(&self.root),
            tests: evidence::failed_tests(&self.root),
        }
    }
}

/// Says what is kept now, so an open page knows when that has changed: the
/// length and time of each file the console reads.
fn stamp(root: &Path) -> String {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    for path in [
        crate::trace::REQUESTS,
        crate::trace::DELIVERIES,
        dev_inbox::INBOX,
        crate::trace::TESTS,
        "build/dev/telemetry/logs.jsonl",
        "build/dev/telemetry/metrics.jsonl",
    ] {
        let found = std::fs::metadata(root.join(path)).ok();
        found.as_ref().map(std::fs::Metadata::len).hash(&mut hasher);
        found
            .and_then(|found| found.modified().ok())
            .hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// Whether a request was answered with a failure.
fn failed(document: &Value) -> bool {
    !document["fault"].is_null() || document["status"].as_u64().unwrap_or_default() >= 400
}

// --- the page around each -------------------------------------------------------

fn framed(kept: &Kept, shown: &Shown, stamp: &str) -> Response {
    let pages: String = Page::ALL
        .iter()
        .map(|page| {
            let count = match page.count(kept) {
                Some((count, wrong)) => format!(
                    "<span class=\"count{}\">{count}</span>",
                    if wrong && count > 0 { " bad" } else { "" }
                ),
                None => String::new(),
            };
            format!(
                "<li><a href=\"{}\"{}>{}{count}</a></li>",
                page.address(),
                if *page == shown.page {
                    " aria-current=\"page\""
                } else {
                    ""
                },
                page.title(),
            )
        })
        .collect();
    let html = format!(
        "<!doctype html>\n<html lang=\"en-GB\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>{title} · {project}</title><style>{STYLE}</style></head><body data-stamp=\"{stamp}\"><header class=\"bar\"><a class=\"home\" href=\"/\">{project}</a><span class=\"facts\">last {count} · on this machine only</span><span class=\"live\" id=\"live\" role=\"status\"></span></header><div class=\"body\"><nav class=\"pages\" id=\"pages\" aria-label=\"Console\"><ul>{pages}</ul></nav><main class=\"view\" id=\"view\"{follows}>{body}</main></div><script>{SCRIPT}</script></body></html>\n",
        title = esc(&shown.title),
        project = esc(&kept.project),
        count = counted(kept.requests.len(), "request", "requests"),
        follows = if shown.follows { " data-follows" } else { "" },
        body = shown.body,
    );
    respond(
        shown.status,
        "text/html; charset=utf-8",
        html.into_bytes(),
        vec![(
            "content-security-policy".into(),
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".into(),
        )],
    )
}

/// Whether the `Host` header names this machine.
fn local_host(host: Option<&str>) -> bool {
    let Some(host) = host else { return false };
    let name = if host.starts_with('[') {
        host.split(']')
            .next()
            .map(|name| format!("{name}]"))
            .unwrap_or_default()
    } else {
        host.rsplit_once(':')
            .map_or(host, |(name, _)| name)
            .to_string()
    };
    let name = name.to_ascii_lowercase();
    name == "localhost" || name == "127.0.0.1" || name == "[::1]" || name.ends_with(".localhost")
}

fn respond(
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    extra: Vec<(String, String)>,
) -> Response {
    let mut headers = vec![
        ("content-type".to_string(), content_type.to_string()),
        ("cache-control".to_string(), "no-store".to_string()),
        ("x-content-type-options".to_string(), "nosniff".to_string()),
        ("referrer-policy".to_string(), "no-referrer".to_string()),
        (
            "cross-origin-resource-policy".to_string(),
            "same-origin".to_string(),
        ),
    ];
    headers.extend(extra);
    Response {
        status,
        headers,
        body,
        ..Response::default()
    }
}

fn plain(status: u16, text: &str) -> Response {
    respond(
        status,
        "text/plain; charset=utf-8",
        format!("{text}\n").into_bytes(),
        Vec::new(),
    )
}

// --- what the pages are written with ----------------------------------------------

const WRONG: &str = "<span class=\"sym bad\" aria-hidden=\"true\">✗</span>";
const RIGHT: &str = "<span class=\"sym ok\" aria-hidden=\"true\">✓</span>";
const WARNS: &str = "<span class=\"sym warn\" aria-hidden=\"true\">▲</span>";
const SAYS: &str = "<span class=\"sym muted\" aria-hidden=\"true\">–</span>";

/// An instant as the page shows it: `<time>` with the instant whole, which
/// the script words in the reader's own zone.
fn time(at: &str, short: bool) -> String {
    let shown = at.replace('T', " ").replace('Z', " UTC");
    format!(
        "<time datetime=\"{at}\"{short}>{shown}</time>",
        at = esc(at),
        short = if short { " data-short" } else { "" },
        shown = esc(&shown),
    )
}

/// The command that shows the same, to copy.
fn command(says: &str, command: &str) -> String {
    let command = esc(command);
    format!(
        "<p class=\"cmd\"><span>{says}</span> <code>{command}</code> <button type=\"button\" data-copy=\"{command}\">Copy command</button></p>"
    )
}

fn back(page: Page) -> String {
    format!(
        "<a class=\"back\" href=\"{}\">← {}</a>",
        page.address(),
        page.title()
    )
}

/// One line of a list: its symbol, what it is, a figure, and more under
/// it; a link where there is something to open.
fn row(symbol: &str, what: &str, figure: &str, more: &str, opens: Option<&str>) -> String {
    let inside = format!(
        "{symbol}<span class=\"what\">{what}</span><span class=\"figure\">{figure}</span><span class=\"more\">{more}</span>"
    );
    match opens {
        Some(address) => format!(
            "<li><a class=\"row\" href=\"{}\">{inside}</a></li>",
            esc(address)
        ),
        None => format!("<li><div class=\"row\">{inside}</div></li>"),
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// `text` escaped, each `` `code` `` set as code.
fn code_spans(text: &str) -> String {
    let mut out = String::new();
    for (at, piece) in text.split('`').enumerate() {
        if at % 2 == 1 {
            out.push_str(&format!("<code>{}</code>", esc(piece)));
        } else {
            out.push_str(&esc(piece));
        }
    }
    out
}

// --- `jadpo console` ----------------------------------------------------------------

/// Writes where `jadpo dev` serves the console of the project at `root`.
pub(crate) fn remember(root: &Path, url: &str) {
    let path = root.join(ADDRESS);
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let document = json!({ "pid": std::process::id(), "url": url });
    let _ = std::fs::write(path, format!("{document}\n"));
}

/// Removes what [`remember`] wrote, as the session stops, unless another
/// session has written its own since.
pub(crate) fn forget(root: &Path) {
    if kept_address(root).is_some_and(|(pid, _)| pid == u64::from(std::process::id())) {
        let _ = std::fs::remove_file(root.join(ADDRESS));
    }
}

fn kept_address(root: &Path) -> Option<(u64, String)> {
    let text = std::fs::read_to_string(root.join(ADDRESS)).ok()?;
    let document: Value = serde_json::from_str(&text).ok()?;
    Some((
        document["pid"].as_u64()?,
        document["url"].as_str()?.to_string(),
    ))
}

/// The console's address, when the `jadpo dev` that wrote it still answers
/// there: one that was stopped short leaves its file behind, and another
/// program may have its port since.
fn running(root: &Path) -> Option<String> {
    let (pid, url) = kept_address(root)?;
    let port: u16 = url.rsplit(':').next()?.parse().ok()?;
    let patience = Duration::from_secs(2);
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), patience).ok()?;
    stream.set_read_timeout(Some(patience)).ok()?;
    stream.set_write_timeout(Some(patience)).ok()?;
    stream
        .write_all(
            format!(
                "GET /state.json HTTP/1.1\r\nhost: localhost:{port}\r\nconnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .ok()?;
    let mut answer = String::new();
    stream.take(64 * 1024).read_to_string(&mut answer).ok()?;
    let body = answer.split_once("\r\n\r\n")?.1;
    let state: Value = serde_json::from_str(body.trim()).ok()?;
    (state["pid"].as_u64() == Some(pid)).then_some(url)
}

/// `jadpo console`.
pub fn console(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_not_found("console");
    };
    if let Some(extra) = call.arguments.first() {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONSOLE_ARGUMENTS,
                format!("`jadpo console` takes no `{extra}`"),
            )
            .reason(
                "It opens the developer console at its list of requests, and everything else is reached from there.",
            )
            .next("Run `jadpo console`, or `jadpo trace <id>` to see one request here"),
        );
    }
    let Some(url) = running(&root) else {
        return Reply::failed(
            Diagnostic::new(
                &rule::CONSOLE_NOT_RUNNING,
                "No `jadpo dev` is serving this project's console",
            )
            .reason(
                "`jadpo dev` serves the console while it runs, and none is running for this project on this machine.",
            )
            .next("Run `jadpo dev` in another terminal, then `jadpo console` again"),
        );
    };
    let opens = !call.flag("--no-open")
        && !call.json
        && call.environment.stdout_terminal
        && !crate::run::in_ci(&call.environment);
    let opened = opens && crate::email::start_browser(&url, &call.environment).is_ok();
    let text = if opened {
        format!("Opened the console at {url}")
    } else {
        format!("The console is at {url}")
    };
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text,
        rows: Vec::new(),
    });
    if opens && !opened {
        screen.push(Block::hint(
            format!("open {url}"),
            "opens it, since no browser could be started",
        ));
    }
    Reply::screen(
        screen,
        Json::object([
            ("url", Json::from(url.as_str())),
            ("opened", Json::from(opened)),
        ]),
    )
}

#[cfg(test)]
mod tests;
