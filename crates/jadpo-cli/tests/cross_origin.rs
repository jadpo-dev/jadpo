//! Calls from another origin in a real browser (area 7, "Calls from another
//! origin"; area 8, "`browser_session`"; chunk F1). `jadpo dev` serves an
//! API that lists two origins, against live PostgreSQL, and headless Chrome
//! loads three pages, each from a small server of the test's own:
//!
//! - one on the same site as the API (`127.0.0.1`, another port), listed,
//!   signs up by browser session, reads the CSRF token from the
//!   `X-Jadpo-CSRF` header, since it can't read the API's cookie, and
//!   writes with it; a write without it is refused;
//! - one on another site (`localhost`), listed, sends no cookie however it
//!   asks, and signs in with an API token instead;
//! - one not listed can't read any answer.
//!
//! Each page posts what it saw to its own server and moves on to the next,
//! so all three run in one browser. A fourth, on the API's site, calls it
//! through the client `jadpo client ts` writes, signed in by browser
//! session (chunk F4). The server is the one
//! `JADPO_TEST_DATABASE_URL` names or one started from the machine's
//! PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the test. Chrome is the
//! one `JADPO_CHROME` names, or the usual install; `JADPO_SKIP_BROWSER=1`
//! skips the test where there is none.

use std::io::{BufRead, BufReader, Read, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use super::http::{Dev, jadpo, tempdir, write};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use notes/entities { Member }

application {
    apis: {
        main: {
            prefix: /
            allowed_origins: [config.web_origin, config.desktop_origin]
        }
    }
}

principal {
    user: {
        subject: Member.handle
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    web_origin: Url
    desktop_origin: Url
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "notes_session"
        origin: config.web_origin
    }
    api_token: {}
}
"#,
    ),
    (
        "domains/notes/actions/register.jadpo",
        r#"use notes/entities { Member }
use notes/types { Handle }
use notes/failures { HandleTaken }

action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
"#,
    ),
    (
        "domains/notes/actions/sign_up.jadpo",
        r#"use notes/entities { Member }
use notes/types { NewMember }
use notes/failures { HandleTaken }
use notes/actions { register }

/// Registers a member and signs them in by browser session.
action sign_up(input: NewMember) fails HandleTaken -> Unit {
    var member: Member = attempt register(input.handle)
    sessions.start(member.id)
}
"#,
    ),
    (
        "domains/notes/actions/sign_up_with_token.jadpo",
        r#"use notes/entities { Member }
use notes/failures { HandleTaken }
use notes/types { NewMember }
use notes/actions { register }

/// Registers a member and gives them an API token, as a desktop app signs
/// in.
action sign_up_with_token(input: NewMember) fails HandleTaken -> Issued {
    var member: Member = attempt register(input.handle)
    return Issued {
        token: sessions.issue_token(member.id)
    }
}

/// A new API token, shown once.
type Issued = Output {
    token: ApiToken
}
"#,
    ),
    (
        "domains/notes/failures/handle_taken.jadpo",
        r#"type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
"#,
    ),
    (
        "domains/notes/actions/write_note.jadpo",
        r#"use notes/entities { Note }
use notes/types { NoteText, NoteView }

/// Writes a note as the signed-in member.
action write_note(input: WriteNote, author: Principal.user) -> NoteView {
    var note: Note = Note.create {
        set: {
            author_id: author.id
            text: input.text
        }
    }
    return NoteView {
        text: note.text
    }
}

/// What writing a note takes.
type WriteNote = Input {
    text: NoteText
}
"#,
    ),
    (
        "domains/notes/entities/member.jadpo",
        r#"use notes/types { Handle }

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/notes/entities/note.jadpo",
        r#"use notes/entities { Member }
use notes/types { NoteText }

entity Note {
    id: Uuid
    author_id: Member.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/notes/routes/account.jadpo",
        r#"use notes/types { NewMember }
use notes/actions { Issued, sign_up, sign_up_with_token }

/// Signing up, by browser session or for a token.
routes Account {
    prefix: /account

    /// Its response sets the session's cookies.
    POST /sign-up {
        authentication: RouteAuthentication.none
        input: NewMember
        status: SuccessStatus.no_content
        run: sign_up(input)
    }

    /// Its answer is an API token.
    POST /token {
        authentication: RouteAuthentication.none
        input: NewMember
        output: Issued
        run: sign_up_with_token(input)
    }
}
"#,
    ),
    (
        "domains/notes/routes/notes.jadpo",
        r#"use notes/types { NoteView }
use notes/actions { WriteNote, write_note }

/// The signed-in member's notes.
routes Notes {
    prefix: /notes

    POST / {
        input: WriteNote
        output: NoteView
        status: SuccessStatus.created
        run: write_note(input, current_principal.user)
    }
}
"#,
    ),
    (
        "domains/notes/types/handle.jadpo",
        r#"type Handle = Text {
    min_length: 3
    max_length: 40
}
"#,
    ),
    (
        "domains/notes/types/new_member.jadpo",
        r#"use notes/types { Handle }

/// What signing up takes.
type NewMember = Input {
    handle: Handle
}
"#,
    ),
    (
        "domains/notes/types/note_text.jadpo",
        r#"type NoteText = Text {
    min_length: 1
    max_length: 500
}
"#,
    ),
    (
        "domains/notes/types/note_view.jadpo",
        r#"use notes/types { NoteText }

type NoteView = Output {
    text: NoteText
}
"#,
    ),
];

/// The same-site page: signs up by browser session and writes with the
/// CSRF token the API sends it.
const SAME_SITE: &str = r#"
const out = {};
try {
    const json = { "content-type": "application/json" };
    let answer = await fetch(API + "/account/sign-up", {
        method: "POST", credentials: "include", headers: json,
        body: JSON.stringify({ handle: "ann" }),
    });
    out.signed_up = answer.status;
    const csrf = answer.headers.get("x-jadpo-csrf") || "";
    out.csrf_length = csrf.length;
    answer = await fetch(API + "/notes", {
        method: "POST", credentials: "include", headers: json,
        body: JSON.stringify({ text: "without the token" }),
    });
    out.without_token = answer.status;
    answer = await fetch(API + "/notes", {
        method: "POST", credentials: "include",
        headers: { ...json, "x-jadpo-csrf": csrf },
        body: JSON.stringify({ text: "from the same site" }),
    });
    out.wrote = answer.status;
    out.note = (await answer.json()).text;
    out.same_token_again = answer.headers.get("x-jadpo-csrf") === csrf;
} catch (error) {
    out.error = String(error);
}
"#;

/// The page on another site: no cookie, so it signs in with a token.
const CROSS_SITE: &str = r#"
const out = {};
try {
    const json = { "content-type": "application/json" };
    let answer = await fetch(API + "/notes", {
        method: "POST", credentials: "include", headers: json,
        body: JSON.stringify({ text: "by cookie" }),
    });
    out.by_cookie = answer.status;
    answer = await fetch(API + "/account/token", {
        method: "POST", headers: json, body: JSON.stringify({ handle: "bob" }),
    });
    out.issued = answer.status;
    const token = (await answer.json()).token;
    answer = await fetch(API + "/notes", {
        method: "POST",
        headers: { ...json, authorization: "Bearer " + token },
        body: JSON.stringify({ text: "from another site" }),
    });
    out.wrote = answer.status;
    out.note = (await answer.json()).text;
} catch (error) {
    out.error = String(error);
}
"#;

/// The page the API doesn't list: the browser keeps every answer from it.
const UNLISTED: &str = r#"
const out = {};
try {
    const answer = await fetch(API + "/account/token", {
        method: "POST", headers: { "content-type": "application/json" },
        body: JSON.stringify({ handle: "eve" }),
    });
    out.status = answer.status;
} catch (error) {
    out.refused = error.name;
}
"#;

/// A listed page on the API's site calling it through the client
/// `jadpo client ts` wrote (area 7, "A TypeScript client"), signed in by
/// browser session: the client sends the CSRF token on each write itself.
const CLIENT_PAGE: &str = r#"
const out = {};
try {
    const { browserSession, createClient } = await import("/api/index.js");
    const api = createClient({ baseUrl: API + "/", signIn: browserSession() });
    const signed = await api.account.create({ input: { handle: "cyd" } });
    out.signed_up = signed.ok;
    const wrote = await api.notes.create({ input: { text: "through the client" } });
    out.wrote = wrote.ok ? wrote.value.text : wrote.failure.code;
    const again = await api.notes.create({ input: { text: "and again" } });
    out.again = again.ok ? again.value.text : again.failure.code;
    const unsigned = createClient({ baseUrl: API + "/" });
    const refused = await unsigned.notes.create({ input: { text: "with no session" } });
    out.without_session = refused.ok ? "written" : refused.failure.code;
} catch (error) {
    out.error = String(error);
}
"#;

/// A page's server: `GET /` is the page, running `script` against the API
/// and posting what it saw to `POST /result`, which this hands on to
/// `results`, before going to `next`.
fn page_server(
    listener: TcpListener,
    api: String,
    script: &'static str,
    next: Option<String>,
    results: mpsc::Sender<(u16, String)>,
) {
    page_server_with(listener, api, script, next, results, Vec::new());
}

/// As [`page_server`], also serving each of `modules`, a path and its
/// JavaScript.
fn page_server_with(
    listener: TcpListener,
    api: String,
    script: &'static str,
    next: Option<String>,
    results: mpsc::Sender<(u16, String)>,
    modules: Vec<(String, String)>,
) {
    let port = listener.local_addr().expect("an address").port();
    let next = next.map_or_else(String::new, |next| format!("location.href = {next:?};"));
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>page</title><script type=module>\nconst API = {api:?};\n{script}\nawait fetch(\"/result\", {{ method: \"POST\", body: JSON.stringify(out) }});\n{next}\n</script>"
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let mut reader = BufReader::new(stream.try_clone().expect("a stream"));
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut length = 0;
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let answer = if line.starts_with("GET / ") {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                    page.len()
                )
            } else if let Some((_, module)) = modules
                .iter()
                .find(|(path, _)| line.starts_with(&format!("GET {path} ")))
            {
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/javascript\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{module}",
                    module.len()
                )
            } else if line.starts_with("POST /result ") {
                let _ = results.send((port, String::from_utf8_lossy(&body).into_owned()));
                "HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_string()
            } else {
                "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    .to_string()
            };
            let _ = stream.write_all(answer.as_bytes());
        }
    });
}

/// The Chrome to run: the one `JADPO_CHROME` names, or the usual install.
fn chrome() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("JADPO_CHROME") {
        return Some(PathBuf::from(named));
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.exists())
}

/// The project, migrated and recorded, checking cleanly, with each origin
/// set in `.env.local`.
fn project(web: &str, desktop: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("cross-origin");
    let root = dir.path().join("notes");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(
        &root,
        ".env.local",
        &format!("WEB_ORIGIN={web}\nDESKTOP_ORIGIN={desktop}\n"),
    );
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

/// What a page posted, by its server's port.
fn result(
    results: &mpsc::Receiver<(u16, String)>,
    seen: &mut Vec<(u16, String)>,
    port: u16,
) -> serde_json::Value {
    while !seen.iter().any(|(from, _)| *from == port) {
        let got = results
            .recv_timeout(Duration::from_secs(60))
            .unwrap_or_else(|_| panic!("no result from the page on port {port}; had {seen:?}"));
        seen.push(got);
    }
    let (_, text) = seen
        .iter()
        .find(|(from, _)| *from == port)
        .expect("a result");
    serde_json::from_str(text).expect("json")
}

#[test]
fn a_same_site_page_signs_in_by_cookie_and_another_site_by_token() {
    if !jadpo_test::live() {
        return;
    }
    let Some(chrome) = chrome() else {
        assert!(
            std::env::var("JADPO_SKIP_BROWSER").as_deref() == Ok("1"),
            "no Chrome found: name one with JADPO_CHROME, or set JADPO_SKIP_BROWSER=1"
        );
        return;
    };
    let listen = || TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let (same, cross, unlisted) = (listen(), listen(), listen());
    let port = |listener: &TcpListener| listener.local_addr().expect("an address").port();
    // The API is at 127.0.0.1: a page there on another port is on its
    // site, and one at `localhost` is on another.
    let same_origin = format!("http://127.0.0.1:{}", port(&same));
    let cross_origin = format!("http://localhost:{}", port(&cross));
    let unlisted_origin = format!("http://localhost:{}", port(&unlisted));
    let (_dir, root) = project(&same_origin, &cross_origin);
    let dev = Dev::start(&root);
    let api = format!("http://127.0.0.1:{}", dev.port);

    let (sender, results) = mpsc::channel();
    let ports = (port(&same), port(&cross), port(&unlisted));
    page_server(
        same,
        api.clone(),
        SAME_SITE,
        Some(format!("{cross_origin}/")),
        sender.clone(),
    );
    page_server(
        cross,
        api.clone(),
        CROSS_SITE,
        Some(format!("{unlisted_origin}/")),
        sender.clone(),
    );
    page_server(unlisted, api.clone(), UNLISTED, None, sender);

    let profile = tempdir::Dir::new("cross-origin-chrome");
    let mut browser = std::process::Command::new(&chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
        ])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(format!("{same_origin}/"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("Chrome starts");
    let mut seen = Vec::new();
    let same_site = result(&results, &mut seen, ports.0);
    let other_site = result(&results, &mut seen, ports.1);
    let not_listed = result(&results, &mut seen, ports.2);
    let _ = browser.kill();
    let _ = browser.wait();

    // Same site: the cookie goes with each request, the token comes in a
    // header, a write without it is refused, and one with it goes ahead.
    assert_eq!(
        same_site,
        serde_json::json!({
            "signed_up": 204,
            "csrf_length": 64,
            "without_token": 403,
            "wrote": 201,
            "note": "from the same site",
            "same_token_again": true,
        }),
        "{}",
        dev.log()
    );
    // Another site: the browser sends no cookie, and a token signs in.
    assert_eq!(
        other_site,
        serde_json::json!({
            "by_cookie": 401,
            "issued": 200,
            "wrote": 201,
            "note": "from another site",
        }),
        "{}",
        dev.log()
    );
    // Not listed: the browser keeps the answer from the page.
    assert_eq!(not_listed, serde_json::json!({ "refused": "TypeError" }));
}

/// Headless Chrome opening `url`, until the result from `port` comes.
fn browse(
    chrome: &std::path::Path,
    url: &str,
    results: &mpsc::Receiver<(u16, String)>,
    port: u16,
) -> serde_json::Value {
    let profile = tempdir::Dir::new("cross-origin-chrome");
    let mut browser = std::process::Command::new(chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
        ])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("Chrome starts");
    let got = result(results, &mut Vec::new(), port);
    let _ = browser.kill();
    let _ = browser.wait();
    got
}

#[test]
fn a_page_signs_in_by_cookie_through_the_generated_client() {
    if !jadpo_test::live() {
        return;
    }
    let Some(chrome) = chrome() else {
        assert!(
            std::env::var("JADPO_SKIP_BROWSER").as_deref() == Ok("1"),
            "no Chrome found: name one with JADPO_CHROME, or set JADPO_SKIP_BROWSER=1"
        );
        return;
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let origin = format!("http://127.0.0.1:{port}");
    let (dir, root) = project(&origin, "http://localhost:1420");
    let out = dir.path().join("client");
    let written = jadpo(
        &root,
        &["client", "ts", ".", "--out", out.to_str().expect("a path")],
    );
    assert_eq!(written.code, 0, "{}{}", written.stdout, written.stderr);
    let modules = ["index.js", "runtime.js"]
        .into_iter()
        .map(|name| {
            let text = std::fs::read_to_string(out.join(name)).expect("the client");
            (format!("/api/{name}"), text)
        })
        .collect();
    let dev = Dev::start(&root);
    let api = format!("http://127.0.0.1:{}", dev.port);
    let (sender, results) = mpsc::channel();
    page_server_with(listener, api, CLIENT_PAGE, None, sender, modules);

    let seen = browse(&chrome, &format!("{origin}/"), &results, port);
    // Signed up, the session's cookie goes with each call, and the client
    // sends the CSRF token with each write; with no session the write is
    // refused, as a value.
    assert_eq!(
        seen,
        serde_json::json!({
            "signed_up": true,
            "wrote": "through the client",
            "again": "and again",
            "without_session": "authentication_required",
        }),
        "{}",
        dev.log()
    );
}

#[test]
fn an_unlisted_origin_gets_no_cors_headers() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("http://127.0.0.1:5173", "http://localhost:1420");
    let dev = Dev::start(&root);
    let body = r#"{"handle":"cat"}"#;

    let listed = dev.send(
        "POST",
        "/account/token",
        &[("origin", "http://localhost:1420")],
        body,
    );
    assert_eq!(listed.status, 200, "{}", listed.body());
    assert_eq!(
        listed.header("access-control-allow-origin"),
        Some("http://localhost:1420")
    );
    assert_eq!(
        listed.header("access-control-allow-credentials"),
        Some("true")
    );
    assert_eq!(listed.header("vary"), Some("origin"));

    let unlisted = dev.send(
        "POST",
        "/account/token",
        &[("origin", "https://evil.example")],
        r#"{"handle":"dog"}"#,
    );
    // Answered as ever, but with nothing that lets a page read it.
    assert_eq!(unlisted.status, 200, "{}", unlisted.body());
    assert_eq!(unlisted.header("vary"), Some("origin"));
    for name in [
        "access-control-allow-origin",
        "access-control-allow-credentials",
        "access-control-expose-headers",
    ] {
        assert_eq!(unlisted.header(name), None, "{name}");
    }

    // A preflight from a listed origin names the path's methods and the
    // headers asked for; one from any other gets none.
    let asked = [
        ("origin", "http://127.0.0.1:5173"),
        ("access-control-request-method", "POST"),
        (
            "access-control-request-headers",
            "Content-Type, X-Jadpo-CSRF",
        ),
    ];
    let preflight = dev.send("OPTIONS", "/notes", &asked, "");
    assert_eq!(preflight.status, 204);
    assert_eq!(
        preflight.header("access-control-allow-origin"),
        Some("http://127.0.0.1:5173")
    );
    assert_eq!(
        preflight.header("access-control-allow-methods"),
        Some("OPTIONS, POST")
    );
    assert_eq!(
        preflight.header("access-control-allow-headers"),
        Some("content-type, x-jadpo-csrf")
    );
    assert_eq!(preflight.header("access-control-max-age"), Some("600"));
    let refused = dev.send(
        "OPTIONS",
        "/notes",
        &[
            ("origin", "https://evil.example"),
            ("access-control-request-method", "POST"),
        ],
        "",
    );
    assert_eq!(refused.status, 204);
    assert_eq!(refused.header("access-control-allow-origin"), None);
    assert_eq!(refused.header("access-control-allow-methods"), None);
    // A method no route at the path answers isn't allowed either.
    let deleting = dev.send(
        "OPTIONS",
        "/notes",
        &[
            ("origin", "http://127.0.0.1:5173"),
            ("access-control-request-method", "DELETE"),
        ],
        "",
    );
    assert_eq!(deleting.header("access-control-allow-origin"), None);

    // Health checks are the runtime's own, and send none.
    let health = dev.send(
        "GET",
        "/health/live",
        &[("origin", "http://127.0.0.1:5173")],
        "",
    );
    assert_eq!(health.header("access-control-allow-origin"), None);
    assert_eq!(health.header("vary"), None);
}
