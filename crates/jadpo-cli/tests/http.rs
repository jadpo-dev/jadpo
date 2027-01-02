//! Routes served over real HTTP (area 7): `jadpo dev` runs a project in the
//! interpreter on the native host, against live PostgreSQL, and each test
//! sends requests over TCP as any client would, reading the status, the
//! headers and the JSON: a created record and reading it back, the failure
//! envelope with its `request_id` and `x-request-id`, input problems as
//! `{ field, rule }`, a `GET`'s input from the query string and a header,
//! `HEAD` and `OPTIONS`, unknown routes and methods, the default rate limit,
//! a save swapping in a new version while the last good one keeps
//! serving through an error, and the request guarantees (chunk 4.2):
//! health, the body limit, a retried write answered from its
//! `Idempotency-Key`, and a write held past its deadline by another
//! transaction's lock, which commits nothing. The project's OpenAPI document is compared
//! with its golden copy (`JADPO_BLESS=1` rewrites it). Signing in (area 8):
//! a browser session with its CSRF token, an API token an action issues,
//! and a service key, each ended or revoked. Request soundness (chunk
//! 4.9): a body read only as JSON, a query string or body a route doesn't
//! read refused, a header that isn't ASCII refused, work that never waits
//! stopped at its deadline, a credential on a route anyone may call
//! counted before it runs, and a handled failure keeping the session. And
//! work that never waits giving its worker thread to another request
//! (chunk 4.10). And area 7's dish route (chunk Q16): a `HEAD` keeping
//! none of the events its action emits, and `If-Match` and
//! `If-Unmodified-Since` answered 412 before anything runs.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live tests.

use std::io::{Read, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jadpo_cli::dev::{DevArgs, serve_to};
use jadpo_cli::{Output, run};
use jadpo_term::{ColorChoice, Environment};

pub(super) fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    std::fs::write(path, text).expect("write");
}

pub(super) fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1792504800")
        .with_cwd(cwd);
    run(&args, &env)
}

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {}
"#,
    ),
    (
        "domains/planning/actions/create_todo.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoStatus, TodoTitle, TodoView }

action create_todo(input: CreateTodo) -> TodoView {
    var todo: Todo = Todo.create {
        set: {
            title: input.title
            status: TodoStatus.open
        }
    }
    return TodoView {
        id: todo.id
        title: todo.title
        status: todo.status
    }
}

/// What creating a todo takes.
type CreateTodo = Input {
    title: TodoTitle
}
"#,
    ),
    (
        "domains/planning/entities/todo.jadpo",
        r#"use planning/types { TodoStatus, TodoTitle }

entity Todo {
    id: Uuid
    title: TodoTitle
    status: TodoStatus

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/planning/failures/todo_not_found.jadpo",
        r#"use planning/entities { Todo }

type TodoNotFound = Failure {
    kind: FailureKind.not_found
    message: "Todo not found."
    client: {
        todo_id: Todo.id
    }
}
"#,
    ),
    (
        "domains/planning/queries/find_todo.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }
use planning/failures { TodoNotFound }

query find_todo(todo_id: Todo.id) fails TodoNotFound -> TodoView {
    from: Todo
    where: Todo.id == todo_id
    missing: TodoNotFound {
        todo_id: todo_id
    }
}
"#,
    ),
    (
        "domains/planning/queries/list_todos.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoLimit, TodoStatus, TodoTitle, TodoView }

/// Todos, by title.
query list_todos(input: ListTodos) -> List<TodoView> {
    from: Todo
    where_present: Todo.status in input.status
    order: [Todo.title asc]
    limit: input.limit
}

/// Which todos to list.
type ListTodos = Input {
    status: List<TodoStatus> {
        optional: true
    }
    limit: TodoLimit {
        default: 20
    }
    request_tag: TodoTitle {
        header: "X-Request-Tag"
        optional: true
    }
}
"#,
    ),
    (
        "domains/planning/routes/todos.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }
use planning/actions { CreateTodo, create_todo }
use planning/queries { ListTodos, find_todo, list_todos }

/// Todos: making one and reading them back.
routes Todos {
    prefix: /todos

    /// Creates a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: CreateTodo
        output: TodoView
        status: SuccessStatus.created
        run: create_todo(input)
    }

    /// Todos, by title.
    GET / {
        authentication: RouteAuthentication.none
        input: ListTodos
        output: List<TodoView>
        run: list_todos(input)
    }

    /// One todo.
    GET /{todo_id: Todo.id} {
        authentication: RouteAuthentication.none
        output: TodoView
        run: find_todo(todo_id)
    }
}
"#,
    ),
    (
        "domains/planning/types/todo_limit.jadpo",
        r#"type TodoLimit = Int {
    min: 1
    max: 50
}
"#,
    ),
    (
        "domains/planning/types/todo_status.jadpo",
        r#"/// Where a todo is.
type TodoStatus = Enum {
    open
    done
}
"#,
    ),
    (
        "domains/planning/types/todo_title.jadpo",
        r#"type TodoTitle = Text {
    min_length: 1
    max_length: 200
}
"#,
    ),
    (
        "domains/planning/types/todo_view.jadpo",
        r#"use planning/entities { Todo }

/// A todo as clients see it.
type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status]
}
"#,
    ),
];

/// The project, migrated and recorded, checking cleanly.
fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("http");
    let root = dir.path().to_path_buf();
    for (path, text) in FILES {
        write(&root, path, text);
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    let recorded = jadpo(&root, &["records", "update"]);
    assert_eq!(recorded.code, 0, "{}{}", recorded.stdout, recorded.stderr);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    (dir, root)
}

/// A folder removed when the test ends.
pub(super) mod tempdir {
    use std::path::{Path, PathBuf};

    pub struct Dir(PathBuf);

    impl Dir {
        pub fn new(stem: &str) -> Dir {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("jadpo-{stem}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("temp folder");
            Dir(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// What `jadpo dev` writes, shared with the test.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("buffer")).into_owned()
    }
}

/// A running `jadpo dev --json` on a database of its own.
pub(super) struct Dev {
    pub(super) port: u16,
    /// The database it serves.
    url: String,
    out: Buffer,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<u8>>,
}

impl Dev {
    pub(super) fn start(root: &Path) -> Dev {
        let server = jadpo_test::database::server().expect("a PostgreSQL server");
        let url = server.create_database("http").expect("a database");
        Dev::launch(root, Some(url), Vec::new(), Vec::new())
    }

    /// As [`Dev::start`], on the database at `url`, which another server
    /// may serve too (chunk MT1).
    pub(super) fn start_on(root: &Path, url: &str) -> Dev {
        Dev::launch(root, Some(url.to_string()), Vec::new(), Vec::new())
    }

    /// A project with no entities, so no database to serve, or whose
    /// connections each find theirs in `.env.local`.
    pub(super) fn start_without_database(root: &Path) -> Dev {
        Dev::launch(root, None, Vec::new(), Vec::new())
    }

    /// As [`Dev::start_without_database`], with `--fake` and `--sandbox`
    /// (chunk 7.2d).
    pub(super) fn start_with_providers(
        root: &Path,
        fake: Vec<String>,
        sandbox: Vec<String>,
    ) -> Dev {
        Dev::launch(root, None, fake, sandbox)
    }

    /// As [`Dev::start_without_database`], with `--export-telemetry`
    /// (chunk O1).
    pub(super) fn start_exporting(root: &Path) -> Dev {
        Dev::launch_with(root, None, Vec::new(), Vec::new(), true)
    }

    /// As [`Dev::start_with_providers`], in `env`: a container engine
    /// `DOCKER_HOST` names for the services it starts (chunk K11).
    pub(super) fn start_in(root: &Path, env: Environment, fake: Vec<String>) -> Dev {
        Dev::launch_in(root, None, fake, Vec::new(), false, env)
    }

    /// As [`Dev::start_in`], serving a database (chunk C6c).
    pub(super) fn start_in_with_database(root: &Path, env: Environment) -> Dev {
        Dev::start_in_with_database_faking(root, env, Vec::new())
    }

    /// The same, with `--fake` naming `fake`.
    pub(super) fn start_in_with_database_faking(
        root: &Path,
        env: Environment,
        fake: Vec<String>,
    ) -> Dev {
        let server = jadpo_test::database::server().expect("a PostgreSQL server");
        let url = server.create_database("http").expect("a database");
        Dev::launch_in(root, Some(url), fake, Vec::new(), false, env)
    }

    fn launch(root: &Path, url: Option<String>, fake: Vec<String>, sandbox: Vec<String>) -> Dev {
        Dev::launch_with(root, url, fake, sandbox, false)
    }

    fn launch_with(
        root: &Path,
        url: Option<String>,
        fake: Vec<String>,
        sandbox: Vec<String>,
        export_telemetry: bool,
    ) -> Dev {
        Dev::launch_in(
            root,
            url,
            fake,
            sandbox,
            export_telemetry,
            Environment::empty(),
        )
    }

    fn launch_in(
        root: &Path,
        url: Option<String>,
        fake: Vec<String>,
        sandbox: Vec<String>,
        export_telemetry: bool,
        env: Environment,
    ) -> Dev {
        let out = Buffer::default();
        let stop = Arc::new(AtomicBool::new(false));
        let args = DevArgs {
            cwd: root.to_path_buf(),
            port: 0,
            url: url.clone(),
            no_run: false,
            json: true,
            choice: ColorChoice::Never,
            fake,
            sandbox,
            export_telemetry,
        };
        let thread = {
            let mut out = out.clone();
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut err = Buffer::default();
                serve_to(&args, &env, &mut out, &mut err, &|| {
                    stop.load(Ordering::SeqCst)
                })
            })
        };
        let started = Instant::now();
        let port = loop {
            let text = out.text();
            if let Some(line) = text.lines().find(|line| line.contains("\"listening\"")) {
                let document: serde_json::Value = serde_json::from_str(line).expect("json");
                let url = document["data"]["url"].as_str().expect("a url").to_string();
                break url
                    .rsplit(':')
                    .next()
                    .expect("a port")
                    .parse()
                    .expect("a number");
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "jadpo dev didn't start:\n{text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        Dev {
            port,
            url: url.unwrap_or_default(),
            out,
            stop,
            thread: Some(thread),
        }
    }

    /// The database it serves.
    pub(super) fn url(&self) -> &str {
        &self.url
    }

    /// What `jadpo dev --json` has written so far.
    pub(super) fn log(&self) -> String {
        self.out.text()
    }

    /// A `GET` of `path` on the developer console (chunk V1), whose address
    /// the listening line gives.
    pub(super) fn console(&self, path: &str) -> Reply {
        let text = self.out.text();
        let line = text
            .lines()
            .find(|line| line.contains("\"listening\""))
            .expect("listening");
        let document: serde_json::Value = serde_json::from_str(line).expect("json");
        let port: u16 = document["data"]["console"]
            .as_str()
            .and_then(|url| url.rsplit(':').next())
            .and_then(|port| port.parse().ok())
            .expect("the console's port");
        let reply = send(port, "GET", path, &[], "");
        crate::page_quality::drawn(path, &String::from_utf8_lossy(reply.bytes()));
        reply
    }

    pub(super) fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Reply {
        let reply = send(self.port, method, path, headers, body);
        let drawn = String::from_utf8_lossy(reply.bytes());
        let accepts = |(name, _): &(&str, &str)| name.eq_ignore_ascii_case("accept");
        if method != "GET" || headers.iter().any(accepts) {
            // Asked again, a press would be pressed again; and one that says
            // what it takes is asked once, where requests are counted.
            crate::page_quality::drawn(path, &drawn);
            return reply;
        }
        crate::page_quality::drawn_and_told(path, &drawn, || {
            let headers = [headers, &[crate::page_quality::AS_DATA]].concat();
            let told = send(self.port, method, path, &headers, body);
            String::from_utf8_lossy(told.bytes()).into_owned()
        });
        reply
    }

    /// The local issuer's account-chooser page (chunk A7c): its address,
    /// as the listening line gives it.
    pub(super) fn sign_in_page(&self) -> String {
        let text = self.out.text();
        let line = text
            .lines()
            .find(|line| line.contains("\"listening\""))
            .expect("listening");
        let document: serde_json::Value = serde_json::from_str(line).expect("json");
        document["data"]["signIn"]
            .as_str()
            .unwrap_or_else(|| panic!("no sign-in page: {line}"))
            .to_string()
    }

    /// A request to the account-chooser page, `path` its path and query.
    pub(super) fn send_sign_in(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Reply {
        let port: u16 = self
            .sign_in_page()
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the page's port");
        // As a browser addresses it: by name and port.
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nhost: localhost:{port}\r\nconnection: close\r\ncontent-length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        request.push_str(body);
        let reply = send_raw(port, request.as_bytes());
        crate::page_quality::drawn(path, &String::from_utf8_lossy(reply.bytes()));
        reply
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A response as a client reads it.
#[derive(Debug)]
pub(super) struct Reply {
    pub(super) status: u16,
    headers: Vec<(String, String)>,
    body: String,
    /// Its body as it came: what isn't text stays as it was (chunk G3).
    raw: Vec<u8>,
}

impl Reply {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Its headers, a line each.
    pub(super) fn head(&self) -> String {
        self.headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect()
    }

    /// Every header called `name`, compared without case.
    pub(super) fn headers(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub(super) fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }

    /// Its body as text: a stream's events, as sent.
    pub(super) fn text(&self) -> &str {
        &self.body
    }

    pub(super) fn body(&self) -> &str {
        &self.body
    }

    /// Its body's bytes, as they came.
    pub(super) fn bytes(&self) -> &[u8] {
        &self.raw
    }
}

/// Sends one HTTP/1.1 request and reads the whole response. A body goes
/// as JSON, with `Content-Type: application/json`, unless `headers` name
/// a type of their own.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Reply {
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-length: {}\r\n",
        body.len()
    );
    let typed = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    if !body.is_empty() && !typed {
        request.push_str("content-type: application/json\r\n");
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    send_raw(port, request.as_bytes())
}

/// Sends `request`'s bytes as they are and reads the whole response.
fn send_raw(port: u16, request: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("timeout");
    stream.write_all(request).expect("sends");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("reads");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .expect("a status line");
    let headers = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let raw = raw
        .windows(4)
        .position(|end| end == b"\r\n\r\n")
        .map_or_else(Vec::new, |at| raw[at + 4..].to_vec());
    Reply {
        status,
        headers,
        body: body.to_string(),
        raw,
    }
}

#[test]
fn a_created_record_reads_back_and_failures_come_in_the_envelope() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);

    let created = dev.send("POST", "/todos", &[], r#"{"title":"Buy milk"}"#);
    assert_eq!(created.status, 201, "{created:?}");
    assert_eq!(created.header("content-type"), Some("application/json"));
    let id = created.header("x-request-id").expect("a request id");
    assert!(id.starts_with("req_") && id.len() == 20, "{id}");
    let todo = created.json();
    assert_eq!(todo["title"], "Buy milk");
    assert_eq!(todo["status"], "open");
    let todo_id = todo["id"].as_str().expect("an id").to_string();

    let read = dev.send("GET", &format!("/todos/{todo_id}"), &[], "");
    assert_eq!(read.status, 200, "{read:?}");
    assert_eq!(read.json(), todo);

    let missing = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e";
    let not_found = dev.send("GET", &format!("/todos/{missing}"), &[], "");
    assert_eq!(not_found.status, 404);
    let error = &not_found.json()["error"];
    assert_eq!(error["code"], "todo_not_found");
    assert_eq!(error["message"], "Todo not found.");
    assert_eq!(error["details"]["todo_id"], missing);
    assert_eq!(
        error["request_id"].as_str(),
        not_found.header("x-request-id"),
        "the body and the header carry one id"
    );

    let invalid = dev.send("POST", "/todos", &[], r#"{"title":"","colour":"red"}"#);
    assert_eq!(invalid.status, 422);
    let error = &invalid.json()["error"];
    assert_eq!(error["code"], "invalid_input");
    assert_eq!(
        error["details"]["problems"],
        serde_json::json!([
            { "field": "title", "rule": "min_length" },
            { "field": "colour", "rule": "unknown_field" }
        ])
    );
    let bad_id = dev.send("GET", "/todos/not-an-id", &[], "");
    assert_eq!(bad_id.status, 422);
    assert_eq!(
        bad_id.json()["error"]["details"]["problems"][0],
        serde_json::json!({ "field": "todo_id", "rule": "format" })
    );
    let unreadable = dev.send("POST", "/todos", &[], "{not json");
    assert_eq!(unreadable.status, 400);
    assert_eq!(unreadable.json()["error"]["code"], "invalid_request");

    let nowhere = dev.send("GET", "/nowhere", &[], "");
    assert_eq!(nowhere.status, 404);
    assert_eq!(nowhere.json()["error"]["code"], "route_not_found");
    let wrong_method = dev.send("DELETE", "/todos", &[], "");
    assert_eq!(wrong_method.status, 405);
    assert_eq!(
        wrong_method.header("allow"),
        Some("GET, HEAD, OPTIONS, POST")
    );
    let options = dev.send("OPTIONS", "/todos", &[], "");
    assert_eq!(options.status, 204);
    assert_eq!(options.header("allow"), Some("GET, HEAD, OPTIONS, POST"));
    let head = dev.send("HEAD", &format!("/todos/{todo_id}"), &[], "");
    assert_eq!((head.status, head.body.as_str()), (200, ""));

    // Each request is a line of `--json`, with its id, written as `jadpo
    // dev` next looks between saves.
    wait_for(&dev, &format!("\"requestId\":\"{id}\""));
}

#[test]
fn a_get_reads_its_input_from_the_query_string_and_its_headers() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    for title in ["Walk the dog", "Buy milk", "Call home"] {
        let created = dev.send("POST", "/todos", &[], &format!(r#"{{"title":"{title}"}}"#));
        assert_eq!(created.status, 201, "{created:?}");
    }
    let listed = dev.send("GET", "/todos?status=open&status=done&limit=2", &[], "");
    assert_eq!(listed.status, 200, "{listed:?}");
    let titles: Vec<String> = listed
        .json()
        .as_array()
        .expect("a list")
        .iter()
        .map(|todo| todo["title"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles[0], "Buy milk", "ordered by title, two of them");

    let tagged = dev.send("GET", "/todos", &[("X-Request-Tag", "from a header")], "");
    assert_eq!(tagged.status, 200, "{tagged:?}");
    assert_eq!(
        tagged.json().as_array().map(Vec::len),
        Some(3),
        "the default limit"
    );

    let problems =
        |path: &str| dev.send("GET", path, &[], "").json()["error"]["details"]["problems"].clone();
    assert_eq!(
        problems("/todos?limit=0"),
        serde_json::json!([{ "field": "limit", "rule": "min" }])
    );
    assert_eq!(
        problems("/todos?status=closed"),
        serde_json::json!([{ "field": "status.0", "rule": "variant" }])
    );
    assert_eq!(
        problems("/todos?request_tag=x"),
        serde_json::json!([{ "field": "request_tag", "rule": "unknown_field" }]),
        "a header field never comes in the query string"
    );
}

#[test]
fn an_address_is_limited_to_its_allowance() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let mut statuses = Vec::new();
    for _ in 0..121 {
        statuses.push(dev.send("GET", "/todos", &[], "").status);
    }
    assert!(
        statuses[..120].iter().all(|status| *status == 200),
        "{statuses:?}"
    );
    let refused = dev.send("GET", "/todos", &[], "");
    assert_eq!(refused.status, 429);
    assert_eq!(refused.json()["error"]["code"], "rate_limited");
    let retry: u64 = refused
        .header("retry-after")
        .expect("Retry-After")
        .parse()
        .expect("seconds");
    assert!((1..=60).contains(&retry), "{retry}");
}

#[test]
fn a_save_swaps_in_the_new_version_and_errors_keep_the_last_good_one() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let routes = root.join("domains/planning/routes/todos.jadpo");
    let text = std::fs::read_to_string(&routes).expect("the routes");
    // An error: the last good version keeps answering.
    save(&routes, &text.replace("SuccessStatus.created", "201"));
    let errors = wait_for(&dev, "\"errors\"");
    assert!(errors.contains("route.status_invalid"), "{errors}");
    let created = dev.send("POST", "/todos", &[], r#"{"title":"Still served"}"#);
    assert_eq!(created.status, 201);
    // Fixed differently: the new version answers.
    save(
        &routes,
        &text.replace("SuccessStatus.created", "SuccessStatus.accepted"),
    );
    wait_for(&dev, "\"reloaded\"");
    let accepted = dev.send("POST", "/todos", &[], r#"{"title":"Reloaded"}"#);
    assert_eq!(accepted.status, 202);
}

#[test]
fn a_save_that_truncates_before_it_writes_never_serves_the_empty_file() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let routes = root.join("domains/planning/routes/todos.jadpo");
    let text = std::fs::read_to_string(&routes).expect("the routes");
    // An editor that saves in place truncates the file, then writes it: the
    // empty file checks cleanly with no routes, so reloading it would answer
    // 404 until the next save (chunk 5.13b). Between the two, the last
    // version keeps serving.
    std::fs::write(&routes, "").expect("truncate");
    std::thread::sleep(Duration::from_millis(400));
    let between = dev.send("POST", "/todos", &[], r#"{"title":"Between"}"#);
    assert_eq!(between.status, 201, "{}", dev.out.text());
    std::fs::write(
        &routes,
        text.replace("SuccessStatus.created", "SuccessStatus.accepted"),
    )
    .expect("write");
    wait_for(&dev, "\"reloaded\"");
    let accepted = dev.send("POST", "/todos", &[], r#"{"title":"Written"}"#);
    assert_eq!(accepted.status, 202);
    let reloads = dev.out.text().matches("\"reloaded\"").count();
    assert_eq!(
        reloads,
        1,
        "one reload, of the written file:\n{}",
        dev.out.text()
    );
}

/// Saves `text` to `path` in one step, as an editor's atomic save does:
/// written beside the project, then renamed over the file. A plain write
/// truncates the file first, and on a loaded machine `jadpo dev` can see the
/// empty file, which checks cleanly without its routes, and reload it.
fn save(path: &Path, text: &str) {
    let project = path
        .ancestors()
        .find(|dir| dir.join("app.jadpo").is_file())
        .expect("the project");
    let name = project
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a name");
    let saving = project
        .parent()
        .expect("the project's folder")
        .join(format!("{name}.saving"));
    std::fs::write(&saving, text).expect("write");
    std::fs::rename(&saving, path).expect("save");
}

/// Waits for `jadpo dev` to write a line holding `needle`.
pub(super) fn wait_for(dev: &Dev, needle: &str) -> String {
    let started = Instant::now();
    loop {
        let text = dev.out.text();
        if let Some(line) = text.lines().find(|line| line.contains(needle)) {
            return line.to_string();
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "no {needle} line:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_openapi_document_matches_its_golden_copy() {
    let dir = tempdir::Dir::new("openapi");
    let root = dir.path().join("todos");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}", migrated.stdout);
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", checked.stdout);
    let document =
        std::fs::read_to_string(root.join("build/openapi/main.json")).expect("the document");
    let record = std::fs::read_to_string(root.join("api/main.jadpo_record")).expect("the record");
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens");
    for (name, text) in [
        ("todos.openapi.json", &document),
        ("todos.main.jadpo_record", &record),
    ] {
        let path = goldens.join(name);
        if std::env::var_os("JADPO_BLESS").is_some() {
            std::fs::create_dir_all(&goldens).expect("goldens folder");
            std::fs::write(&path, text).expect("bless");
            continue;
        }
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            &saved, text,
            "{name} changed; JADPO_BLESS=1 cargo test -p jadpo-cli --test integration http:: rewrites it"
        );
    }
}

#[test]
fn health_is_the_runtimes_and_a_body_past_the_limit_is_refused() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let live = dev.send("GET", "/health/live", &[], "");
    assert_eq!(live.status, 200, "{live:?}");
    assert_eq!(live.json(), serde_json::json!({ "status": "live" }));
    let ready = dev.send("GET", "/health/ready", &[], "");
    assert_eq!(ready.status, 200, "{ready:?}");
    assert_eq!(
        ready.json(),
        serde_json::json!({ "status": "ready", "stores": { "main": "ready" }, "integrations": {} })
    );
    let big = format!(r#"{{"title":"{}"}}"#, "x".repeat(1024 * 1024));
    let refused = dev.send("POST", "/todos", &[], &big);
    assert_eq!(refused.status, 413, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "request_too_large");
    let listed = dev.send("GET", "/todos", &[], "");
    assert_eq!(listed.json(), serde_json::json!([]));
}

#[test]
fn a_retried_write_is_answered_from_its_idempotency_key() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let key = [("Idempotency-Key", "order-1")];
    let first = dev.send("POST", "/todos", &key, r#"{"title":"Buy milk"}"#);
    assert_eq!(first.status, 201, "{first:?}");
    let again = dev.send("POST", "/todos", &key, r#"{"title":"Buy milk"}"#);
    assert_eq!(again.status, 201, "{again:?}");
    assert_eq!(again.body, first.body, "the first response, as it was sent");
    assert_ne!(
        again.header("x-request-id"),
        first.header("x-request-id"),
        "a request of its own"
    );
    let listed = dev.send("GET", "/todos", &[], "");
    assert_eq!(listed.json().as_array().map(Vec::len), Some(1), "one todo");
    let other = dev.send("POST", "/todos", &key, r#"{"title":"Buy eggs"}"#);
    assert_eq!(other.status, 422, "{other:?}");
    assert_eq!(other.json()["error"]["code"], "idempotency_key_reused");
    let bad = dev.send(
        "POST",
        "/todos",
        &[("Idempotency-Key", "")],
        r#"{"title":"x"}"#,
    );
    assert_eq!(bad.status, 400);
    // A `GET` ignores a key.
    let read = dev.send("GET", "/todos", &key, "");
    assert_eq!(read.status, 200);
}

const NOTES: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/notes/entities/note.jadpo",
        "use notes/types { NoteText }\n\nentity Note {\n    id: Uuid\n    text: NoteText\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n        delete: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/notes/types/note_text.jadpo",
        "type NoteText = Text {\n    min_length: 1\n    max_length: 200\n}\n",
    ),
    (
        "domains/notes/types/note_input.jadpo",
        "use notes/types { NoteText }\n\n/// What a note says.\ntype NoteInput = Input {\n    text: NoteText\n}\n",
    ),
    (
        "domains/notes/types/note_view.jadpo",
        "use notes/entities { Note }\n\n/// A note as clients see it.\ntype NoteView = Output {\n    pick: [Note.id, Note.text]\n}\n",
    ),
    (
        "domains/notes/actions/add_note.jadpo",
        "use notes/entities { Note }\nuse notes/types { NoteInput, NoteView }\n\n/// Adds a note.\naction add_note(input: NoteInput) -> NoteView {\n    var note: Note = Note.create {\n        set: {\n            text: input.text\n        }\n    }\n    return NoteView {\n        id: note.id\n        text: note.text\n    }\n}\n",
    ),
    (
        "domains/notes/actions/edit_note.jadpo",
        "use notes/entities { Note, NoteNotFound }\nuse notes/types { NoteInput, NoteView }\n\n/// Rewrites a note in one step.\naction edit_note(note_id: Note.id, input: NoteInput) fails NoteNotFound -> NoteView {\n    var note: Note = attempt Note.update(note_id) {\n        set: {\n            text: input.text\n        }\n    }\n    return NoteView {\n        id: note.id\n        text: note.text\n    }\n}\n",
    ),
    (
        "domains/notes/routes/notes.jadpo",
        "use notes/entities { Note }\nuse notes/types { NoteInput, NoteView }\nuse notes/actions { add_note, edit_note }\n\n/// Notes.\nroutes Notes {\n    prefix: /notes\n\n    /// Adds a note.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: NoteInput\n        output: NoteView\n        status: SuccessStatus.created\n        run: add_note(input)\n    }\n\n    /// Rewrites a note.\n    PUT /{note_id: Note.id} {\n        authentication: RouteAuthentication.none\n        input: NoteInput\n        output: NoteView\n        deadline: 1s\n        run: edit_note(note_id, input)\n    }\n}\n",
    ),
];

/// A UUID's text as its bytes.
fn uuid(text: &str) -> [u8; 16] {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    let mut out = [0u8; 16];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("hex");
    }
    out
}

/// Runs `sql` with `params` on a connection of its own, giving the rows.
pub(super) fn query(
    url: &str,
    sql: &str,
    params: Vec<jadpo_runtime::SqlValue>,
) -> Vec<jadpo_runtime::Row> {
    use jadpo_runtime::Database as _;
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    let store = jadpo_host_native::postgres(url).expect("a store");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begins");
        let rows = transaction.query(sql, &params).await.expect("runs");
        transaction.commit().await.expect("commits");
        rows
    })
}

/// `NOTES` served with its edit route's deadline set to `deadline`, and a
/// note to rewrite.
fn served_note(root: &Path, deadline: &str) -> (Dev, String) {
    for (path, text) in NOTES {
        let text = text.replace("deadline: 1s", &format!("deadline: {deadline}"));
        write(root, path, &text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(root);
    let created = dev.send("POST", "/notes", &[], r#"{"text":"first"}"#);
    assert_eq!(created.status, 201, "{created:?}");
    let id = created.json()["id"].as_str().expect("an id").to_string();
    (dev, id)
}

/// Another transaction holding a note's row until the test lets go.
struct HeldRow {
    release: std::sync::mpsc::Sender<()>,
    holder: std::thread::JoinHandle<()>,
}

impl HeldRow {
    fn hold(url: &str, id: &str) -> HeldRow {
        let (locked_tx, locked) = std::sync::mpsc::channel::<()>();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let holder = {
            let url = url.to_string();
            let id = uuid(id);
            std::thread::spawn(move || {
                use jadpo_runtime::Database as _;
                let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
                let store = jadpo_host_native::postgres(&url).expect("a store");
                runtime.block_on(async {
                    let mut transaction = store.begin().await.expect("begins");
                    transaction
                        .execute(
                            "UPDATE \"note\" SET \"text\" = 'held' WHERE \"id\" = $1",
                            &[jadpo_runtime::SqlValue::Uuid(id)],
                        )
                        .await
                        .expect("locks the row");
                    locked_tx.send(()).expect("says so");
                    released.recv().expect("let go");
                    transaction.rollback().await.expect("rolls back");
                });
            })
        };
        locked.recv().expect("the row is locked");
        HeldRow { release, holder }
    }

    fn let_go(self) {
        self.release.send(()).expect("lets go");
        self.holder.join().expect("the holder ends");
    }
}

/// The rows keeping idempotency key `edit-1`.
fn kept_edit_key(url: &str) -> Vec<jadpo_runtime::Row> {
    query(
        url,
        "SELECT 1 FROM \"jadpo_idempotency_keys\" WHERE \"key\" = 'edit-1'",
        Vec::new(),
    )
}

/// A note's text.
fn note_text(url: &str, id: &str) -> String {
    let rows = query(
        url,
        "SELECT \"text\" FROM \"note\" WHERE \"id\" = $1",
        vec![jadpo_runtime::SqlValue::Uuid(uuid(id))],
    );
    match rows.first().and_then(|row| row.first()) {
        Some(jadpo_runtime::SqlValue::Text(text)) => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_write_past_its_deadline_commits_nothing_and_answers_504() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("deadline");
    let (dev, id) = served_note(dir.path(), "1s");
    let held = HeldRow::hold(&dev.url, &id);

    // The row stays locked until this has answered, so only the deadline
    // can answer it: were it waiting for the lock, it would never come.
    let path = format!("/notes/{id}");
    let key = [("Idempotency-Key", "edit-1")];
    let late = dev.send("PUT", &path, &key, r#"{"text":"late"}"#);
    assert_eq!(late.status, 504, "{late:?}");
    assert_eq!(late.json()["error"]["code"], "deadline_exceeded");
    // It gave its key up as it answered; the key didn't just lapse later.
    assert!(kept_edit_key(&dev.url).is_empty());
    held.let_go();

    assert_eq!(
        note_text(&dev.url, &id),
        "first",
        "the late write committed nothing"
    );
    // Its key was given up, so a retry runs. On a loaded runner a retry can
    // pass the same second, and give its key up the same way, so it is sent
    // again as a client would; a key still held would answer 409 at once.
    let mut retried = dev.send("PUT", &path, &key, r#"{"text":"late"}"#);
    for _ in 0..30 {
        if retried.status != 504 {
            break;
        }
        retried = dev.send("PUT", &path, &key, r#"{"text":"late"}"#);
    }
    assert_eq!(retried.status, 200, "{retried:?}");
    assert_eq!(note_text(&dev.url, &id), "late");
}

/// The first request runs until the test lets it finish: its route's
/// deadline, the longest there is, isn't what this is about.
#[test]
fn a_repeat_while_its_first_request_is_running_answers_409() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("in-flight");
    let (dev, id) = served_note(dir.path(), "60s");
    let held = HeldRow::hold(&dev.url, &id);

    let path = format!("/notes/{id}");
    let key = [("Idempotency-Key", "edit-1")];
    let first = {
        let port = dev.port;
        let path = path.clone();
        std::thread::spawn(move || {
            send(
                port,
                "PUT",
                &path,
                &[("Idempotency-Key", "edit-1")],
                r#"{"text":"late"}"#,
            )
        })
    };
    // The repeat is told the first is running only once the first holds
    // the key; before that it would claim the key and run itself.
    let waited = Instant::now();
    while kept_edit_key(&dev.url).is_empty() {
        assert!(
            waited.elapsed() < Duration::from_secs(60),
            "the first write never claimed its key"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let busy = dev.send("PUT", &path, &key, r#"{"text":"late"}"#);
    assert_eq!(busy.status, 409, "{busy:?}");
    assert_eq!(busy.json()["error"]["code"], "conflict");
    assert_eq!(note_text(&dev.url, &id), "first");

    held.let_go();
    let first = first.join().expect("answered");
    assert_eq!(first.status, 200, "{first:?}");
    assert_eq!(note_text(&dev.url, &id), "late");
    // Now it has finished, a repeat gets its answer.
    let repeat = dev.send("PUT", &path, &key, r#"{"text":"late"}"#);
    assert_eq!(repeat.status, 200, "{repeat:?}");
    assert_eq!(repeat.body, first.body);
}

#[test]
fn an_api_that_requires_keys_says_so_in_its_record_and_openapi() {
    let dir = tempdir::Dir::new("required");
    let root = dir.path().join("notes");
    for (path, text) in NOTES {
        write(&root, path, text);
    }
    write(
        &root,
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /\n            idempotency: Idempotency.required\n        }\n    }\n}\n",
    );
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let record = std::fs::read_to_string(root.join("api/main.jadpo_record")).expect("the record");
    assert!(
        record.contains("record api 1\n\napi main\n    idempotency required\n\nPOST /notes\n"),
        "{record}"
    );
    let document: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("build/openapi/main.json")).expect("the document"),
    )
    .expect("JSON");
    for (path, method) in [("/notes", "post"), ("/notes/{note_id}", "put")] {
        let operation = &document["paths"][path][method];
        let header = operation["parameters"]
            .as_array()
            .and_then(|parameters| {
                parameters
                    .iter()
                    .find(|parameter| parameter["name"] == "Idempotency-Key")
            })
            .unwrap_or_else(|| panic!("{method} {path} lists the key"));
        assert_eq!(header["in"], "header");
        assert_eq!(header["required"], true);
        for status in ["400", "409", "422", "504"] {
            assert!(
                operation["responses"].get(status).is_some(),
                "{method} {path} answers {status}"
            );
        }
    }
}

#[test]
fn a_route_on_a_health_path_is_refused() {
    let dir = tempdir::Dir::new("health-path");
    let root = dir.path().join("notes");
    for (path, text) in NOTES {
        write(&root, path, text);
    }
    write(
        &root,
        "domains/notes/routes/health.jadpo",
        "use notes/types { NoteInput, NoteView }\nuse notes/actions { add_note }\n\n/// Not the runtime's.\nroutes Health {\n    prefix: /health\n\n    POST /ready {\n        authentication: RouteAuthentication.none\n        input: NoteInput\n        output: NoteView\n        run: add_note(input)\n    }\n}\n",
    );
    let checked = jadpo(&root, &["check", "--color", "never"]);
    assert_eq!(checked.code, 1, "{}", checked.stdout);
    assert!(
        checked
            .stdout
            .contains("error: `/health/ready` is the runtime's health check"),
        "{}",
        checked.stdout
    );
    assert!(checked.stdout.contains("rule: route.path_overlap"));
}
/// A project that signs members up and keeps their notes (area 8).
pub(super) const SIGN_IN: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use notes/entities { Member }
use notes/types { MemberStatus }

application {}

principal {
    user: {
        subject: Member.handle
        active: Member.status == MemberStatus.active
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "notes_session"
    }
}
"#,
    ),
    (
        "domains/notes/actions/register.jadpo",
        r#"use notes/entities { Member }
use notes/types { Handle, MemberStatus }
use notes/failures { HandleTaken }

action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
            status: MemberStatus.active
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
"#,
    ),
    (
        "domains/notes/actions/sign_out.jadpo",
        r#"/// Ends the session the request came with.
action sign_out() -> Unit {
    sessions.end()
}
"#,
    ),
    (
        "domains/notes/actions/sign_up.jadpo",
        r#"use notes/entities { Member }
use notes/types { Handle }
use notes/failures { HandleTaken }
use notes/actions { register }

/// Registers a member and signs them in.
action sign_up(input: SignUp) fails HandleTaken -> Unit {
    var member: Member = attempt register(input.handle)
    sessions.start(member.id)
}

/// What signing up takes.
type SignUp = Input {
    handle: Handle
}
"#,
    ),
    (
        "domains/notes/actions/suspend.jadpo",
        r#"use notes/entities { Member, MemberNotFound }
use notes/types { MemberStatus }

action suspend(member_id: Member.id) fails MemberNotFound -> Member {
    return attempt Member.update(member_id) {
        set: {
            status: MemberStatus.suspended
        }
    }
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
        r#"use notes/types { Handle, MemberStatus }

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }
    status: MemberStatus

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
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
        update: [Access.public]
        delete: [Access.public]
    }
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
        "domains/notes/routes/account.jadpo",
        r#"use notes/actions { SignUp, sign_out, sign_up }

/// Signing up and out.
routes Account {
    prefix: /account

    /// Anyone may sign up; the response sets the session's cookies.
    POST /sign-up {
        authentication: RouteAuthentication.none
        input: SignUp
        status: SuccessStatus.no_content
        run: sign_up(input)
    }

    /// Ends the session and clears its cookies.
    POST /sign-out {
        status: SuccessStatus.no_content
        run: sign_out()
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
        "domains/notes/types/member_status.jadpo",
        r#"type MemberStatus = Enum {
    active
    suspended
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

/// The sign-in project, migrated and recorded, checking cleanly.
fn sign_in_project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("sign-in");
    let root = dir.path().join("notes");
    for (path, text) in SIGN_IN {
        write(&root, path, text);
    }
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

/// The session's cookies a response sets: the session's token and its
/// CSRF token, with each one's attributes.
fn session_cookies(reply: &Reply) -> (String, String, Vec<String>) {
    let set: Vec<String> = reply
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, value)| value.clone())
        .collect();
    let value = |name: &str| {
        set.iter()
            .find_map(|cookie| cookie.strip_prefix(&format!("{name}=")))
            .and_then(|rest| rest.split(';').next())
            .unwrap_or_default()
            .to_string()
    };
    (value("notes_session"), value("notes_session_csrf"), set)
}

#[test]
fn a_browser_session_signs_in_writes_with_its_csrf_token_and_signs_out() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = sign_in_project();
    let dev = Dev::start(&root);
    let json = [("content-type", "application/json")];

    // Signing up is public, and its response sets both cookies.
    let signed = dev.send("POST", "/account/sign-up", &json, r#"{"handle":"ann"}"#);
    assert_eq!(signed.status, 204, "{}", signed.body);
    let (token, csrf, set) = session_cookies(&signed);
    assert_eq!(token.len(), 64, "{set:?}");
    assert_eq!(csrf.len(), 64, "{set:?}");
    let session = set
        .iter()
        .find(|cookie| cookie.starts_with("notes_session="))
        .expect("the session's cookie");
    for attribute in [
        "HttpOnly",
        "Secure",
        "SameSite=Strict",
        "Path=/",
        "Max-Age=2592000",
    ] {
        assert!(session.contains(attribute), "{session}");
    }
    let readable = set
        .iter()
        .find(|cookie| cookie.starts_with("notes_session_csrf="))
        .expect("the CSRF token's cookie");
    assert!(!readable.contains("HttpOnly"), "{readable}");

    // Only verifiers are kept.
    let rows = query(
        &dev.url,
        "SELECT \"verifier\", \"csrf_verifier\" FROM \"jadpo_sessions\"",
        Vec::new(),
    );
    assert_eq!(rows.len(), 1);
    for column in &rows[0] {
        let jadpo_runtime::SqlValue::Text(kept) = column else {
            panic!("{column:?}");
        };
        assert_ne!(kept, &token);
        assert_ne!(kept, &csrf);
    }

    let note = r#"{"text":"Buy milk"}"#;
    let cookie = format!("notes_session={token}; notes_session_csrf={csrf}");

    // No credential.
    let anonymous = dev.send("POST", "/notes", &json, note);
    assert_eq!(anonymous.status, 401);
    assert_eq!(anonymous.json()["error"]["code"], "authentication_required");

    // The cookie alone: a write needs the server's origin and the token.
    let forged = dev.send("POST", "/notes", &[json[0], ("cookie", &cookie)], note);
    assert_eq!(forged.status, 403);
    assert_eq!(forged.json()["error"]["code"], "csrf_rejected");
    let elsewhere = dev.send(
        "POST",
        "/notes",
        &[
            json[0],
            ("cookie", &cookie),
            ("origin", "https://elsewhere.test"),
            ("x-jadpo-csrf", &csrf),
        ],
        note,
    );
    assert_eq!(elsewhere.json()["error"]["code"], "csrf_rejected");

    // Signed in, from this server, with the session's token.
    let signed_in = [
        json[0],
        ("cookie", cookie.as_str()),
        ("origin", "http://localhost"),
        ("x-jadpo-csrf", csrf.as_str()),
    ];
    let written = dev.send("POST", "/notes", &signed_in, note);
    assert_eq!(written.status, 201, "{}", written.body);
    assert_eq!(written.json()["text"], "Buy milk");

    // A cookie and a bearer token are two credentials.
    let both = dev.send(
        "POST",
        "/notes",
        &[
            signed_in[0],
            signed_in[1],
            signed_in[2],
            signed_in[3],
            ("authorization", "Bearer x"),
        ],
        note,
    );
    assert_eq!(both.status, 401);
    assert_eq!(both.json()["error"]["code"], "ambiguous_credentials");

    // A session nobody started is refused, and its cookies cleared.
    let unknown = format!("notes_session={}", "0".repeat(64));
    let stale = dev.send("POST", "/notes", &[json[0], ("cookie", &unknown)], note);
    assert_eq!(stale.status, 401);
    assert_eq!(stale.json()["error"]["code"], "invalid_credentials");
    let (_, _, cleared) = session_cookies(&stale);
    assert!(
        cleared.iter().all(|cookie| cookie.contains("Max-Age=0")),
        "{cleared:?}"
    );
    assert_eq!(cleared.len(), 2, "{cleared:?}");

    // Signing out ends the session and clears its cookies.
    let out = dev.send("POST", "/account/sign-out", &signed_in[1..], "");
    assert_eq!(out.status, 204, "{}", out.body);
    let (_, _, cleared) = session_cookies(&out);
    assert!(
        cleared.iter().all(|cookie| cookie.contains("Max-Age=0")),
        "{cleared:?}"
    );
    let after = dev.send("POST", "/notes", &signed_in, note);
    assert_eq!(after.status, 401);
    assert_eq!(after.json()["error"]["code"], "invalid_credentials");
}

#[test]
fn a_signed_in_callers_idempotency_keys_are_their_own() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = sign_in_project();
    let dev = Dev::start(&root);
    let json = ("content-type", "application/json");
    let sign_up = |handle: &str| {
        let reply = dev.send(
            "POST",
            "/account/sign-up",
            &[json],
            &format!(r#"{{"handle":"{handle}"}}"#),
        );
        assert_eq!(reply.status, 204, "{}", reply.body);
        let (token, csrf, _) = session_cookies(&reply);
        (format!("notes_session={token}"), csrf)
    };
    let (ann, ann_csrf) = sign_up("ann");
    let (bob, bob_csrf) = sign_up("bob");
    let write = |cookie: &str, csrf: &str, text: &str| {
        dev.send(
            "POST",
            "/notes",
            &[
                json,
                ("cookie", cookie),
                ("origin", "http://localhost"),
                ("x-jadpo-csrf", csrf),
                ("idempotency-key", "note-1"),
            ],
            &format!(r#"{{"text":"{text}"}}"#),
        )
    };
    let first = write(&ann, &ann_csrf, "Ann's");
    assert_eq!(first.status, 201, "{}", first.body);
    // The same key from another caller is another request.
    let other = write(&bob, &bob_csrf, "Bob's");
    assert_eq!(other.status, 201, "{}", other.body);
    assert_eq!(other.json()["text"], "Bob's");
    // Ann's repeat is answered from her key.
    let repeat = write(&ann, &ann_csrf, "Ann's");
    assert_eq!(repeat.status, 201);
    assert_eq!(repeat.body, first.body);
    let rows = query(&dev.url, "SELECT count(*) FROM \"note\"", Vec::new());
    assert_eq!(rows[0][0], jadpo_runtime::SqlValue::Int8(2));
    let scopes = query(
        &dev.url,
        "SELECT DISTINCT \"scope\" FROM \"jadpo_idempotency_keys\" ORDER BY 1",
        Vec::new(),
    );
    assert_eq!(scopes.len(), 2);
    for scope in scopes {
        let jadpo_runtime::SqlValue::Text(scope) = &scope[0] else {
            panic!("{scope:?}");
        };
        assert!(scope.starts_with("user "), "{scope}");
    }
}

#[test]
fn openapi_shows_the_session_and_what_signing_in_answers() {
    let (_dir, root) = sign_in_project();
    let document: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("build/openapi/main.json")).expect("the document"),
    )
    .expect("JSON");
    let scheme = &document["components"]["securitySchemes"]["browser_session"];
    assert_eq!(scheme["type"], "apiKey");
    assert_eq!(scheme["in"], "cookie");
    assert_eq!(scheme["name"], "notes_session");
    assert_eq!(
        document["security"][0]["browser_session"],
        serde_json::json!([])
    );
    let sign_up = &document["paths"]["/account/sign-up"]["post"];
    assert_eq!(sign_up["security"], serde_json::json!([]));
    assert!(sign_up["responses"].get("401").is_none());
    let write = &document["paths"]["/notes"]["post"]["responses"];
    for status in ["401", "403", "503"] {
        assert!(write.get(status).is_some(), "POST /notes answers {status}");
    }
    let refused = write["403"]["content"]["application/json"]["schema"]["oneOf"]
        .as_array()
        .expect("every refusal");
    // A disabled account, a write without its CSRF token, and policy
    // refusing the create (area 9).
    assert_eq!(refused.len(), 3);
    let record = std::fs::read_to_string(root.join("api/main.jadpo_record")).expect("the record");
    assert!(
        record.contains("POST /account/sign-up\n    authentication none\n"),
        "{record}"
    );
    assert!(
        record.contains("POST /notes\n    caller user\n    input "),
        "{record}"
    );
    assert!(
        record.contains("\napi main\n    authentication browser_session\n"),
        "the record says how clients sign in: {record}"
    );
    let listed = jadpo(&root, &["routes", "--json"]);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    let listed: serde_json::Value = serde_json::from_str(&listed.stdout).expect("JSON");
    let shown: Vec<(String, String)> = listed["data"]["routes"]
        .as_array()
        .expect("routes")
        .iter()
        .map(|route| {
            (
                format!(
                    "{} {}",
                    route["method"].as_str().unwrap_or(""),
                    route["path"].as_str().unwrap_or("")
                ),
                route["authentication"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    assert!(
        shown.contains(&("POST /account/sign-up".into(), "none".into())),
        "{shown:?}"
    );
    assert!(
        shown.contains(&("POST /notes".into(), "required".into())),
        "{shown:?}"
    );
}

const TOKENS: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use journal/entities { Member, Partner }
use journal/types { MemberStatus, PartnerStatus }

application {}

principal {
    user: {
        subject: Member.handle
        active: Member.status == MemberStatus.active
    }
    service: {
        subject: Partner.name
        active: Partner.status == PartnerStatus.active
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    api_token: {}
    service_key: {}
}
"#,
    ),
    (
        "domains/journal/actions/add_device.jadpo",
        r#"/// Gives another of the member's devices a token, shown once.
action add_device(member: Principal.user) -> DeviceAdded {
    return DeviceAdded {
        token: sessions.issue_token(member.id)
    }
}

/// A device's new token.
type DeviceAdded = Output {
    token: ApiToken
}
"#,
    ),
    (
        "domains/journal/actions/add_partner.jadpo",
        r#"use journal/entities { Partner }
use journal/types { PartnerName }
use journal/failures { PartnerNameTaken }
use journal/actions { create_partner }

/// Adds a partner and gives its first key, shown once.
action add_partner(input: AddPartner) fails PartnerNameTaken -> PartnerAdded {
    var partner: Partner = attempt create_partner(input.name)
    return PartnerAdded {
        key: Partner.issue_key(partner.id, input.key_expires_at)
    }
}

/// What adding a partner takes.
type AddPartner = Input {
    name: PartnerName
    key_expires_at: Instant
}

/// The partner's key, which it sends as `Authorization: Bearer`.
type PartnerAdded = Output {
    key: ServiceKey
}
"#,
    ),
    (
        "domains/journal/actions/create_partner.jadpo",
        r#"use journal/entities { Partner }
use journal/types { PartnerName, PartnerStatus }
use journal/failures { PartnerNameTaken }

action create_partner(name: PartnerName) fails PartnerNameTaken -> Partner {
    return attempt Partner.create {
        set: {
            name: name
            status: PartnerStatus.active
        }
        conflict: {
            Partner.name: PartnerNameTaken
        }
    }
}
"#,
    ),
    (
        "domains/journal/actions/list_devices.jadpo",
        r#"/// The member's devices, oldest first.
action list_devices(member: Principal.user) -> DeviceList {
    return DeviceList {
        devices: list.map(sessions.tokens(member.id), token -> DeviceView {
            id: token.id
            signed_in_at: token.started_at
        })
    }
}

/// One device, by its token's id.
type DeviceView = Output {
    id: Uuid
    signed_in_at: Instant
}

/// Every device the member has signed in on.
type DeviceList = Output {
    devices: List<DeviceView>
}
"#,
    ),
    (
        "domains/journal/actions/register.jadpo",
        r#"use journal/entities { Member }
use journal/types { Handle, MemberStatus }
use journal/failures { HandleTaken }

action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
            status: MemberStatus.active
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
"#,
    ),
    (
        "domains/journal/actions/revoke_own_keys.jadpo",
        r#"use journal/entities { Partner }

/// Revokes every key the partner holds, this one's too.
action revoke_own_keys(partner: Principal.service) -> Unit {
    for key in Partner.keys(partner.id) {
        Partner.revoke_key(key.id)
    }
}
"#,
    ),
    (
        "domains/journal/actions/sign_out.jadpo",
        r#"/// Ends the token the request came with.
action sign_out() -> Unit {
    sessions.end()
}
"#,
    ),
    (
        "domains/journal/actions/sign_out_everywhere.jadpo",
        r#"/// Ends every token the member's apps hold, this one's too.
action sign_out_everywhere(member: Principal.user) -> Unit {
    for token in sessions.tokens(member.id) {
        sessions.revoke_token(token.id)
    }
}
"#,
    ),
    (
        "domains/journal/actions/sign_up.jadpo",
        r#"use journal/entities { Member }
use journal/types { Handle }
use journal/failures { HandleTaken }
use journal/actions { register }

/// Registers a member and gives their app a token, shown once.
action sign_up(input: SignUp) fails HandleTaken -> SignedUp {
    var member: Member = attempt register(input.handle)
    return SignedUp {
        token: sessions.issue_token(member.id)
    }
}

/// What signing up takes.
type SignUp = Input {
    handle: Handle
}

/// The app's token, which it sends back as `Authorization: Bearer`.
type SignedUp = Output {
    token: ApiToken
}
"#,
    ),
    (
        "domains/journal/actions/suspend_partner.jadpo",
        r#"use journal/entities { Partner, PartnerNotFound }
use journal/types { PartnerStatus }

action suspend_partner(partner_id: Partner.id) fails PartnerNotFound -> Partner {
    return attempt Partner.update(partner_id) {
        set: {
            status: PartnerStatus.suspended
        }
    }
}
"#,
    ),
    (
        "domains/journal/actions/write_note.jadpo",
        r#"use journal/entities { Note }
use journal/types { NoteText, NoteView }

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
        "domains/journal/entities/member.jadpo",
        r#"use journal/types { Handle, MemberStatus }

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }
    status: MemberStatus

    policy: {
        create: [Access.public]
        read: [id]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/journal/entities/note.jadpo",
        r#"use journal/entities { Member }
use journal/types { NoteText }

entity Note {
    id: Uuid
    author_id: Member.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/journal/entities/partner.jadpo",
        r#"use journal/types { PartnerName, PartnerStatus }

/// Another system that reads the journal with its keys.
entity Partner {
    id: Uuid
    name: PartnerName {
        unique: true
    }
    status: PartnerStatus

    policy: {
        create: [Access.public]
        read: [id]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/journal/failures/handle_taken.jadpo",
        r#"type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
"#,
    ),
    (
        "domains/journal/failures/partner_name_taken.jadpo",
        r#"type PartnerNameTaken = Failure {
    kind: FailureKind.conflict
    message: "That partner already exists."
}
"#,
    ),
    (
        "domains/journal/queries/this_partner.jadpo",
        r#"use journal/entities { Partner, PartnerNotFound }
use journal/types { PartnerView }

/// The partner a key belongs to.
query this_partner(partner: Principal.service) fails PartnerNotFound -> PartnerView {
    from: Partner
    where: Partner.id == partner.id
    missing: PartnerNotFound
}
"#,
    ),
    (
        "domains/journal/routes/account.jadpo",
        r#"use journal/actions { SignUp, SignedUp, sign_out, sign_out_everywhere, sign_up }

/// Signing up and out, from the app.
routes Account {
    prefix: /account

    /// Anyone may sign up; the response holds the app's token.
    POST /sign-up {
        authentication: RouteAuthentication.none
        input: SignUp
        output: SignedUp
        status: SuccessStatus.created
        run: sign_up(input)
    }

    /// Ends the token the request came with.
    POST /sign-out {
        status: SuccessStatus.no_content
        run: sign_out()
    }

    /// Ends every token the member's apps hold.
    POST /sign-out-everywhere {
        status: SuccessStatus.no_content
        run: sign_out_everywhere(current_principal.user)
    }
}
"#,
    ),
    (
        "domains/journal/routes/devices.jadpo",
        r#"use journal/entities { Member }
use journal/actions { DeviceAdded, DeviceList, add_device, list_devices, revoke_own_keys }

/// A member's devices, and a partner's keys.
routes Devices {
    prefix: /devices

    POST / {
        output: DeviceAdded
        status: SuccessStatus.created
        run: add_device(current_principal.user)
    }

    /// The signed-in member's own tokens, oldest first.
    GET / {
        output: List<IssuedToken>
        run: sessions.tokens(current_principal.user.id)
    }

    /// Any member's: a list holds only the tokens of members the caller
    /// may read.
    GET /{member_id: Member.id} {
        output: List<IssuedToken>
        run: sessions.tokens(member_id)
    }

    POST /list {
        output: DeviceList
        run: list_devices(current_principal.user)
    }

    POST /revoke-keys {
        status: SuccessStatus.no_content
        run: revoke_own_keys(current_principal.service)
    }
}
"#,
    ),
    (
        "domains/journal/routes/notes.jadpo",
        r#"use journal/types { NoteView }
use journal/actions { WriteNote, write_note }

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
        "domains/journal/routes/partners.jadpo",
        r#"use journal/entities { Partner }
use journal/types { PartnerView }
use journal/actions { AddPartner, PartnerAdded, add_partner }
use journal/queries { this_partner }

/// Partners and their keys.
routes Partners {
    prefix: /partners

    /// A signed-in member adds a partner; the response holds its key.
    POST / {
        input: AddPartner
        output: PartnerAdded
        status: SuccessStatus.created
        run: add_partner(input)
    }

    /// A partner reads itself, signed in with its key.
    GET /me {
        output: PartnerView
        run: this_partner(current_principal.service)
    }

    /// The keys a partner holds that haven't expired.
    GET /{partner_id: Partner.id}/keys {
        output: List<IssuedKey>
        run: Partner.keys(partner_id)
    }
}
"#,
    ),
    (
        "domains/journal/types/handle.jadpo",
        r#"type Handle = Text {
    min_length: 3
    max_length: 40
}
"#,
    ),
    (
        "domains/journal/types/member_status.jadpo",
        r#"type MemberStatus = Enum {
    active
    suspended
}
"#,
    ),
    (
        "domains/journal/types/note_text.jadpo",
        r#"type NoteText = Text {
    min_length: 1
    max_length: 500
}
"#,
    ),
    (
        "domains/journal/types/note_view.jadpo",
        r#"use journal/types { NoteText }

type NoteView = Output {
    text: NoteText
}
"#,
    ),
    (
        "domains/journal/types/partner_name.jadpo",
        r#"type PartnerName = Text {
    min_length: 1
    max_length: 60
}
"#,
    ),
    (
        "domains/journal/types/partner_status.jadpo",
        r#"type PartnerStatus = Enum {
    active
    suspended
}
"#,
    ),
    (
        "domains/journal/types/partner_view.jadpo",
        r#"use journal/types { PartnerName }

type PartnerView = Output {
    name: PartnerName
}
"#,
    ),
];

/// The tokens-and-keys project, migrated and recorded, checking cleanly:
/// members sign in from their app with API tokens, partners with keys.
fn tokens_project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("tokens");
    let root = dir.path().join("journal");
    for (path, text) in TOKENS {
        write(&root, path, text);
    }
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

/// `Authorization: Bearer <credential>`.
fn bearer(credential: &str) -> String {
    format!("Bearer {credential}")
}

/// Whether `text` is `prefix` and 64 hexadecimal digits.
fn issued_as(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix)
        .is_some_and(|rest| rest.len() == 64 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[test]
fn an_api_token_signs_its_app_in_until_it_is_ended() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = tokens_project();
    let dev = Dev::start(&root);
    let json = ("content-type", "application/json");

    // Signing up answers with the app's token, once.
    let signed = dev.send(
        "POST",
        "/account/sign-up",
        &[json, ("idempotency-key", "sign-up-1")],
        r#"{"handle":"ann"}"#,
    );
    assert_eq!(signed.status, 201, "{}", signed.body);
    let token = signed.json()["token"]
        .as_str()
        .expect("a token")
        .to_string();
    assert!(issued_as(&token, "jadpo_token_"), "{token}");
    assert!(
        !signed
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("set-cookie")),
        "{:?}",
        signed.headers
    );
    // The response isn't kept for a repeat, which runs again.
    let repeat = dev.send(
        "POST",
        "/account/sign-up",
        &[json, ("idempotency-key", "sign-up-1")],
        r#"{"handle":"ann"}"#,
    );
    assert_eq!(repeat.status, 409, "{}", repeat.body);
    assert_eq!(repeat.json()["error"]["code"], "handle_taken");

    // Only its verifier is kept, with no CSRF token.
    let rows = query(
        &dev.url,
        "SELECT \"verifier\", \"csrf_verifier\" FROM \"jadpo_sessions\"",
        Vec::new(),
    );
    assert_eq!(rows.len(), 1);
    let jadpo_runtime::SqlValue::Text(kept) = &rows[0][0] else {
        panic!("{:?}", rows[0]);
    };
    assert_ne!(kept, &token);
    assert!(
        matches!(rows[0][1], jadpo_runtime::SqlValue::Null(_)),
        "{:?}",
        rows[0]
    );

    // A bearer write needs no origin or CSRF token, in any scheme case.
    let note = r#"{"text":"Buy milk"}"#;
    let auth = bearer(&token);
    let written = dev.send("POST", "/notes", &[json, ("authorization", &auth)], note);
    assert_eq!(written.status, 201, "{}", written.body);
    let lower = format!("bearer {token}");
    let again = dev.send("POST", "/notes", &[json, ("authorization", &lower)], note);
    assert_eq!(again.status, 201, "{}", again.body);

    // Anything else in the header is refused, and no cookie is cleared.
    for refused in [
        "Bearer jadpo_token_0000".to_string(),
        bearer(&format!("jadpo_token_{}", "0".repeat(64))),
        format!("Basic {token}"),
        bearer(&token.replace("jadpo_token_", "jadpo_key_")),
    ] {
        let reply = dev.send("POST", "/notes", &[json, ("authorization", &refused)], note);
        assert_eq!(reply.status, 401, "{refused}: {}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "invalid_credentials");
        assert!(
            !reply
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        );
    }

    // Another device gets its own token; both are listed, oldest first.
    let added = dev.send("POST", "/devices", &[("authorization", &auth)], "");
    assert_eq!(added.status, 201, "{}", added.body);
    let second = added.json()["token"].as_str().expect("a token").to_string();
    assert_ne!(second, token);
    let listed = dev.send("POST", "/devices/list", &[("authorization", &auth)], "");
    assert_eq!(listed.status, 200, "{}", listed.body);
    let devices = listed.json()["devices"]
        .as_array()
        .expect("devices")
        .clone();
    assert_eq!(devices.len(), 2, "{}", listed.body);
    // Compared as instants: as text, `…:15Z` sorts after `…:15.250Z`, since
    // an instant on a whole second is written without its milliseconds.
    let signed_in = |device: &serde_json::Value| {
        device["signed_in_at"]
            .as_str()
            .and_then(jadpo_std::instant_millis)
            .unwrap_or_else(|| panic!("an instant: {device}"))
    };
    assert!(
        signed_in(&devices[0]) <= signed_in(&devices[1]),
        "{}",
        listed.body
    );

    // Signing out ends the token it came with, and only that one.
    let out = dev.send("POST", "/account/sign-out", &[("authorization", &auth)], "");
    assert_eq!(out.status, 204, "{}", out.body);
    let after = dev.send("POST", "/notes", &[json, ("authorization", &auth)], note);
    assert_eq!(after.status, 401);
    assert_eq!(after.json()["error"]["code"], "invalid_credentials");
    let other = bearer(&second);
    let still = dev.send("POST", "/notes", &[json, ("authorization", &other)], note);
    assert_eq!(still.status, 201, "{}", still.body);

    // Signing out everywhere revokes every token the member holds.
    let third = dev.send("POST", "/devices", &[("authorization", &other)], "");
    let third = bearer(third.json()["token"].as_str().expect("a token"));
    let everywhere = dev.send(
        "POST",
        "/account/sign-out-everywhere",
        &[("authorization", &other)],
        "",
    );
    assert_eq!(everywhere.status, 204, "{}", everywhere.body);
    for ended in [&other, &third] {
        let reply = dev.send("POST", "/notes", &[json, ("authorization", ended)], note);
        assert_eq!(reply.status, 401, "{}", reply.body);
    }
}

#[test]
fn a_service_key_signs_a_service_in_where_services_may_call() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = tokens_project();
    let dev = Dev::start(&root);
    let json = ("content-type", "application/json");
    let signed = dev.send("POST", "/account/sign-up", &[json], r#"{"handle":"ann"}"#);
    assert_eq!(signed.status, 201, "{}", signed.body);
    let member = bearer(signed.json()["token"].as_str().expect("a token"));

    // A member adds a partner, and the response holds its key, once.
    let added = dev.send(
        "POST",
        "/partners",
        &[json, ("authorization", &member)],
        r#"{"name":"Acme","key_expires_at":"2100-01-01T00:00:00Z"}"#,
    );
    assert_eq!(added.status, 201, "{}", added.body);
    let key = added.json()["key"].as_str().expect("a key").to_string();
    assert!(issued_as(&key, "jadpo_key_"), "{key}");
    let rows = query(
        &dev.url,
        "SELECT \"verifier\" FROM \"jadpo_service_keys\"",
        Vec::new(),
    );
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0][0], jadpo_runtime::SqlValue::Text(key.clone()));

    // The partner reads itself with it.
    let partner = bearer(&key);
    let me = dev.send("GET", "/partners/me", &[("authorization", &partner)], "");
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.json()["name"], "Acme");

    // A key signs in only a service, and a token only a user.
    let note = r#"{"text":"Buy milk"}"#;
    let refused = dev.send("POST", "/notes", &[json, ("authorization", &partner)], note);
    assert_eq!(refused.status, 403, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "not_permitted");
    let refused = dev.send("GET", "/partners/me", &[("authorization", &member)], "");
    assert_eq!(refused.status, 403, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "not_permitted");

    // A key past its expiry signs no one in.
    let expired = dev.send(
        "POST",
        "/partners",
        &[json, ("authorization", &member)],
        r#"{"name":"Old","key_expires_at":"2001-01-01T00:00:00Z"}"#,
    );
    assert_eq!(expired.status, 201, "{}", expired.body);
    let expired = bearer(expired.json()["key"].as_str().expect("a key"));
    let reply = dev.send("GET", "/partners/me", &[("authorization", &expired)], "");
    assert_eq!(reply.status, 401, "{}", reply.body);
    assert_eq!(reply.json()["error"]["code"], "invalid_credentials");

    // A service's idempotency keys are its own, and revoking its keys
    // signs it out.
    let revoked = dev.send(
        "POST",
        "/devices/revoke-keys",
        &[("authorization", &partner), ("idempotency-key", "revoke-1")],
        "",
    );
    assert_eq!(revoked.status, 204, "{}", revoked.body);
    let scopes = query(
        &dev.url,
        "SELECT \"scope\" FROM \"jadpo_idempotency_keys\"",
        Vec::new(),
    );
    let jadpo_runtime::SqlValue::Text(scope) = &scopes[0][0] else {
        panic!("{scopes:?}");
    };
    assert!(scope.starts_with("service "), "{scope}");
    let reply = dev.send("GET", "/partners/me", &[("authorization", &partner)], "");
    assert_eq!(reply.status, 401, "{}", reply.body);
}

/// The id a member signed up with, read from the database.
fn member_id(dev: &Dev, handle: &str) -> String {
    let rows = query(
        &dev.url,
        "SELECT \"id\" FROM \"member\" WHERE \"handle\" = $1",
        vec![jadpo_runtime::SqlValue::Text(handle.to_string())],
    );
    let jadpo_runtime::SqlValue::Uuid(id) = &rows[0][0] else {
        panic!("{:?}", rows[0]);
    };
    jadpo_runtime::uuid_text(id)
}

/// A listing's items: each holds an `id`, `started_at` and `ends_at`, and
/// a token its `scopes`, `null` for one issued without them (chunk
/// 10.13b), and nothing else, never the credential.
fn listed(reply: &Reply) -> Vec<serde_json::Value> {
    assert_eq!(reply.status, 200, "{}", reply.body);
    let items = reply.json().as_array().expect("a list").clone();
    for item in &items {
        let mut fields: Vec<&str> = item
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        fields.sort_unstable();
        if fields.contains(&"scopes") {
            assert_eq!(fields, ["ends_at", "id", "scopes", "started_at"], "{item}");
            assert!(item["scopes"].is_null(), "{item}");
        } else {
            assert_eq!(fields, ["ends_at", "id", "started_at"], "{item}");
        }
    }
    items
}

#[test]
fn a_get_route_lists_a_signed_in_users_tokens_and_a_partners_keys() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = tokens_project();
    let dev = Dev::start(&root);
    let json = ("content-type", "application/json");
    let signed = dev.send("POST", "/account/sign-up", &[json], r#"{"handle":"ann"}"#);
    let first = signed.json()["token"]
        .as_str()
        .expect("a token")
        .to_string();
    let auth = bearer(&first);

    // One token so far, as `IssuedToken`s: when it started and ends.
    let one = dev.send("GET", "/devices", &[("authorization", &auth)], "");
    let items = listed(&one);
    assert_eq!(items.len(), 1, "{}", one.body);
    assert!(!one.body.contains(&first), "{}", one.body);
    assert!(
        items[0]["started_at"].as_str() < items[0]["ends_at"].as_str(),
        "{}",
        one.body
    );
    // The id is the session row's, which the member can revoke by.
    let rows = query(
        &dev.url,
        "SELECT \"id\" FROM \"jadpo_sessions\"",
        Vec::new(),
    );
    let jadpo_runtime::SqlValue::Uuid(row) = &rows[0][0] else {
        panic!("{:?}", rows[0]);
    };
    assert_eq!(items[0]["id"], jadpo_runtime::uuid_text(row));

    // Another device adds a token, and the list holds both, oldest first.
    let added = dev.send("POST", "/devices", &[("authorization", &auth)], "");
    assert_eq!(added.status, 201, "{}", added.body);
    let two = listed(&dev.send("GET", "/devices", &[("authorization", &auth)], ""));
    assert_eq!(two.len(), 2);
    assert_eq!(two[0]["id"], items[0]["id"], "oldest first");
    assert_ne!(two[1]["id"], items[0]["id"]);

    // The route lists a member's own through their id as well.
    let ann = member_id(&dev, "ann");
    let by_id = dev.send(
        "GET",
        &format!("/devices/{ann}"),
        &[("authorization", &auth)],
        "",
    );
    assert_eq!(listed(&by_id).len(), 2, "{}", by_id.body);

    // A revoked token is no longer listed.
    let out = dev.send("POST", "/account/sign-out", &[("authorization", &auth)], "");
    assert_eq!(out.status, 204, "{}", out.body);
    let other = bearer(added.json()["token"].as_str().expect("a token"));
    let rest = listed(&dev.send("GET", "/devices", &[("authorization", &other)], ""));
    assert_eq!(rest.len(), 1);

    // A route needs a signed-in caller like any other.
    let none = dev.send("GET", "/devices", &[], "");
    assert_eq!(none.status, 401, "{}", none.body);
    assert_eq!(none.json()["error"]["code"], "authentication_required");

    // A partner's keys list the same way, for the partner itself.
    let partner = dev.send(
        "POST",
        "/partners",
        &[json, ("authorization", &other)],
        r#"{"name":"Acme","key_expires_at":"2100-01-01T00:00:00Z"}"#,
    );
    let key = partner.json()["key"].as_str().expect("a key").to_string();
    let partner_key = bearer(&key);
    let rows = query(&dev.url, "SELECT \"id\" FROM \"partner\"", Vec::new());
    let jadpo_runtime::SqlValue::Uuid(partner_id) = &rows[0][0] else {
        panic!("{:?}", rows[0]);
    };
    let partner_id = jadpo_runtime::uuid_text(partner_id);
    let keys = dev.send(
        "GET",
        &format!("/partners/{partner_id}/keys"),
        &[("authorization", &partner_key)],
        "",
    );
    let listed_keys = listed(&keys);
    assert_eq!(listed_keys.len(), 1, "{}", keys.body);
    assert!(!keys.body.contains(&key), "{}", keys.body);
    assert!(
        listed_keys[0]["ends_at"]
            .as_str()
            .is_some_and(|ends| ends.starts_with("2100-01-01")),
        "{}",
        keys.body
    );
    // The placeholder is checked like any other: a malformed id is 422.
    let bad = dev.send(
        "GET",
        "/partners/not-an-id/keys",
        &[("authorization", &partner_key)],
        "",
    );
    assert_eq!(bad.status, 422, "{}", bad.body);
}

#[test]
fn another_members_tokens_and_another_partners_keys_are_listed_empty() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = tokens_project();
    let dev = Dev::start(&root);
    let json = ("content-type", "application/json");
    let ann = dev.send("POST", "/account/sign-up", &[json], r#"{"handle":"ann"}"#);
    let ann = bearer(ann.json()["token"].as_str().expect("a token"));
    let bob = dev.send("POST", "/account/sign-up", &[json], r#"{"handle":"bob"}"#);
    let bob = bearer(bob.json()["token"].as_str().expect("a token"));
    let ann_id = member_id(&dev, "ann");
    let bob_id = member_id(&dev, "bob");

    // Each member lists their own device; the other's is empty, which is
    // what a record policy hides reads as: 200 with nothing, not an error.
    let own = dev.send(
        "GET",
        &format!("/devices/{ann_id}"),
        &[("authorization", &ann)],
        "",
    );
    assert_eq!(listed(&own).len(), 1, "{}", own.body);
    let theirs = dev.send(
        "GET",
        &format!("/devices/{bob_id}"),
        &[("authorization", &ann)],
        "",
    );
    assert_eq!(theirs.status, 200, "{}", theirs.body);
    assert_eq!(theirs.json(), serde_json::json!([]));
    let mine = dev.send(
        "GET",
        &format!("/devices/{ann_id}"),
        &[("authorization", &bob)],
        "",
    );
    assert_eq!(mine.json(), serde_json::json!([]));
    // And what bob lists is bob's.
    let bobs = dev.send("GET", "/devices", &[("authorization", &bob)], "");
    assert_eq!(listed(&bobs).len(), 1, "{}", bobs.body);

    // A partner's keys are listed to the partner and nobody else: a member
    // who may not read the partner sees none.
    let partner = dev.send(
        "POST",
        "/partners",
        &[json, ("authorization", &ann)],
        r#"{"name":"Acme","key_expires_at":"2100-01-01T00:00:00Z"}"#,
    );
    let partner = bearer(partner.json()["key"].as_str().expect("a key"));
    let rows = query(&dev.url, "SELECT \"id\" FROM \"partner\"", Vec::new());
    let jadpo_runtime::SqlValue::Uuid(partner_id) = &rows[0][0] else {
        panic!("{:?}", rows[0]);
    };
    let path = format!("/partners/{}/keys", jadpo_runtime::uuid_text(partner_id));
    let own = dev.send("GET", &path, &[("authorization", &partner)], "");
    assert_eq!(listed(&own).len(), 1, "{}", own.body);
    let member = dev.send("GET", &path, &[("authorization", &ann)], "");
    assert_eq!(member.status, 200, "{}", member.body);
    assert_eq!(member.json(), serde_json::json!([]));
}

#[test]
fn openapi_shows_both_bearer_methods_and_who_each_route_refuses() {
    let (_dir, root) = tokens_project();
    let document: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("build/openapi/main.json")).expect("the document"),
    )
    .expect("JSON");
    for method in ["api_token", "service_key"] {
        let scheme = &document["components"]["securitySchemes"][method];
        assert_eq!(scheme["type"], "http", "{method}");
        assert_eq!(scheme["scheme"], "bearer", "{method}");
    }
    let security = document["security"].as_array().expect("security");
    assert_eq!(security.len(), 2, "{security:?}");
    let codes = |path: &str, method: &str| -> Vec<String> {
        let refused = &document["paths"][path][method]["responses"]["403"]["content"]["application/json"]
            ["schema"]["oneOf"];
        refused
            .as_array()
            .expect("refusals")
            .iter()
            .filter_map(|schema| schema["$ref"].as_str())
            .map(|reference| reference.rsplit('/').next().unwrap_or("").to_string())
            .collect()
    };
    let note = codes("/notes", "post");
    assert!(note.contains(&"AccountDisabled".to_string()), "{note:?}");
    assert!(note.contains(&"ServiceDisabled".to_string()), "{note:?}");
    assert!(note.contains(&"WrongKindOfCaller".to_string()), "{note:?}");
    assert!(!note.contains(&"CsrfRejected".to_string()), "{note:?}");
    let me = codes("/partners/me", "get");
    assert!(me.contains(&"WrongKindOfCaller".to_string()), "{me:?}");

    // A listing sends the built-in `IssuedToken` and `IssuedKey`, which
    // have schemas of their own.
    for (path, schema) in [
        ("/devices", "IssuedToken"),
        ("/partners/{partner_id}/keys", "IssuedKey"),
    ] {
        let listed = &document["paths"][path]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        assert_eq!(listed["type"], "array", "{path}");
        assert_eq!(
            listed["items"]["$ref"],
            format!("#/components/schemas/{schema}"),
            "{path}"
        );
        let built_in = &document["components"]["schemas"][schema];
        assert_eq!(built_in["type"], "object", "{schema}");
        let required = if schema == "IssuedToken" {
            serde_json::json!(["id", "started_at", "ends_at", "scopes"])
        } else {
            serde_json::json!(["id", "started_at", "ends_at"])
        };
        assert_eq!(built_in["required"], required, "{schema}");
        assert_eq!(built_in["properties"]["id"]["format"], "uuid", "{schema}");
        assert_eq!(
            built_in["properties"]["ends_at"]["format"], "date-time",
            "{schema}"
        );
    }
}

#[test]
fn a_body_is_read_only_as_json_and_a_route_refuses_what_it_doesnt_read() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let body = r#"{"title":"Buy milk"}"#;
    // A form or plain text a browser could post from another site.
    for (content_type, sent) in [
        ("text/plain", body),
        ("application/x-www-form-urlencoded", "title=Buy+milk"),
        ("multipart/form-data; boundary=x", body),
    ] {
        let refused = dev.send("POST", "/todos", &[("content-type", content_type)], sent);
        assert_eq!(refused.status, 400, "{content_type}: {refused:?}");
        assert_eq!(refused.json()["error"]["code"], "invalid_request");
    }
    let untyped = send_raw(
        dev.port,
        format!(
            "POST /todos HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
    assert_eq!(untyped.status, 400, "{untyped:?}");
    let created = dev.send(
        "POST",
        "/todos",
        &[("content-type", "Application/JSON; charset=utf-8")],
        body,
    );
    assert_eq!(created.status, 201, "{created:?}");
    let id = created.json()["id"].as_str().expect("an id").to_string();

    // A route without `input:` reads no query string and no body.
    let queried = dev.send("GET", &format!("/todos/{id}?shelf=x"), &[], "");
    assert_eq!(queried.status, 422, "{queried:?}");
    assert_eq!(
        queried.json()["error"]["details"]["problems"],
        serde_json::json!([{ "field": "shelf", "rule": "unknown_field" }])
    );
    let bodied = dev.send("GET", &format!("/todos/{id}"), &[], "{}");
    assert_eq!(bodied.status, 422, "{bodied:?}");
    // Nor does one that reads its input from the body read a query string.
    let both = dev.send("POST", "/todos?title=x", &[], body);
    assert_eq!(both.status, 422, "{both:?}");
    assert_eq!(
        both.json()["error"]["details"]["problems"],
        serde_json::json!([{ "field": "title", "rule": "unknown_field" }])
    );
    let read = dev.send("GET", &format!("/todos/{id}"), &[], "");
    assert_eq!(read.status, 200, "{read:?}");
}

#[test]
fn a_header_that_isnt_ascii_is_refused_rather_than_dropped() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let body = r#"{"title":"Buy milk"}"#;
    let mut request = format!(
        "POST /todos HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\nidempotency-key: caf",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(b"\xc3\xa9\r\n\r\n");
    request.extend_from_slice(body.as_bytes());
    let refused = send_raw(dev.port, &request);
    assert_eq!(refused.status, 400, "{refused:?}");
    assert_eq!(refused.json()["error"]["code"], "invalid_request");
    let tagged =
        b"GET /todos HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\nx-request-tag: \xff\r\n\r\n"
            .to_vec();
    let refused = send_raw(dev.port, &tagged);
    assert_eq!(refused.status, 400, "{refused:?}");
    let listed = dev.send("GET", "/todos", &[("x-request-tag", "plain")], "");
    assert_eq!(listed.status, 200, "{listed:?}");
    let rows = query(&dev.url, "SELECT \"id\" FROM \"todo\"", Vec::new());
    assert!(rows.is_empty(), "the refused write never ran");
}

/// A project whose route keeps a mark, then works without waiting for as
/// long as it is asked, against a one-second deadline.
const SPIN: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/busy/entities/mark.jadpo",
        r#"use busy/types { Label }

entity Mark {
    id: Uuid
    label: Label

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/busy/actions/spin.jadpo",
        r#"use busy/entities { Mark }
use busy/types { Calls, Depth, Label }

/// Keeps a mark, then counts calls for a while.
action spin(input: SpinRequest) -> Spun {
    var mark: Mark = Mark.create {
        set: {
            label: input.label
        }
    }
    return Spun {
        label: mark.label
        total: busy(input.depth)
    }
}

/// How long to spin, and the mark to keep.
type SpinRequest = Input {
    label: Label
    depth: Depth
}

/// What spinning counted.
type Spun = Output {
    label: Label
    total: Calls
}

/// Two calls per level.
function busy(depth: Depth) -> Calls {
    if (depth == 0) {
        return 1
    }
    return Calls(busy(Depth(depth - 1)) + busy(Depth(depth - 1)))
}
"#,
    ),
    (
        "domains/busy/routes/busywork.jadpo",
        r#"use busy/actions { SpinRequest, Spun, spin }

/// Spinning.
routes Busywork {
    prefix: /busywork

    /// Anyone may spin, for a second at most.
    POST / {
        authentication: RouteAuthentication.none
        input: SpinRequest
        output: Spun
        deadline: 1s
        run: spin(input)
    }
}
"#,
    ),
    (
        "domains/busy/types/calls.jadpo",
        "/// A count of calls.\ntype Calls = Int {\n    min: 0\n}\n",
    ),
    (
        "domains/busy/types/depth.jadpo",
        "/// A recursion depth.\ntype Depth = Int {\n    min: 0\n    max: 40\n}\n",
    ),
    (
        "domains/busy/types/label.jadpo",
        "type Label = Text {\n    min_length: 1\n    max_length: 40\n}\n",
    ),
];

#[test]
fn work_that_never_waits_stops_at_its_deadline_and_keeps_nothing() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("spin");
    let root = dir.path().join("busy");
    for (path, text) in SPIN {
        write(&root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(&root);
    let quick = dev.send("POST", "/busywork", &[], r#"{"label":"quick","depth":3}"#);
    assert_eq!(quick.status, 200, "{quick:?}");
    assert_eq!(quick.json()["total"], 8, "an `Int` is a JSON number");
    let started = Instant::now();
    let slow = dev.send(
        "POST",
        "/busywork",
        &[("Idempotency-Key", "spin-1")],
        r#"{"label":"slow","depth":30}"#,
    );
    assert_eq!(slow.status, 504, "{slow:?}");
    assert_eq!(slow.json()["error"]["code"], "deadline_exceeded");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stopped at the deadline: {:?}",
        started.elapsed()
    );
    let labels: Vec<String> = query(&dev.url, "SELECT \"label\" FROM \"mark\"", Vec::new())
        .into_iter()
        .filter_map(|row| match row.first() {
            Some(jadpo_runtime::SqlValue::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ["quick"], "the mark kept before the deadline went");
    // Its key was given up, so a retry runs (and runs out of time again).
    let retried = dev.send(
        "POST",
        "/busywork",
        &[("Idempotency-Key", "spin-1")],
        r#"{"label":"slow","depth":30}"#,
    );
    assert_eq!(retried.status, 504, "{retried:?}");
}

#[test]
fn work_that_never_waits_leaves_its_worker_to_other_requests() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("spin-shared");
    let root = dir.path().join("busy");
    for (path, text) in SPIN {
        write(&root, path, text);
    }
    // A longer deadline than SPIN's, so a loaded machine still answers the
    // quick request well inside it.
    let routes = SPIN
        .iter()
        .find(|(path, _)| path.ends_with("busywork.jadpo"))
        .map(|(_, text)| text.replace("deadline: 1s", "deadline: 3s"))
        .expect("the busywork routes");
    write(&root, "domains/busy/routes/busywork.jadpo", &routes);
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(&root);
    let warm = dev.send("POST", "/busywork", &[], r#"{"label":"warm","depth":3}"#);
    assert_eq!(warm.status, 200, "{warm:?}");
    // Both come from one address, so one worker thread answers both. The
    // proof is the order of the replies, not how long the quick one took: a
    // worker held by the slow request could only answer the quick one after
    // the slow one's deadline had passed.
    let port = dev.port;
    let slow = std::thread::spawn(move || {
        let reply = send(
            port,
            "POST",
            "/busywork",
            &[],
            r#"{"label":"slow","depth":30}"#,
        );
        (reply, Instant::now())
    });
    // The quick request goes once the slow one is computing: it has kept
    // its mark, so its transaction holds a write, and it sends nothing more
    // to the database until its deadline ends it. No other request is
    // running, so that transaction is the slow request's.
    let started = Instant::now();
    loop {
        let computing = query(
            &dev.url,
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() \
             AND pid <> pg_backend_pid() AND state = 'idle in transaction' \
             AND backend_xid IS NOT NULL",
            Vec::new(),
        );
        if computing != vec![vec![jadpo_runtime::SqlValue::Int8(0)]] {
            break;
        }
        assert!(
            !slow.is_finished() && started.elapsed() < Duration::from_secs(30),
            "the slow request never started computing"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let quick_sent = Instant::now();
    let quick = dev.send("POST", "/busywork", &[], r#"{"label":"quick","depth":3}"#);
    let quick_answered = Instant::now();
    assert_eq!(quick.status, 200, "{quick:?}");
    let (slow, slow_answered) = slow.join().expect("the slow request");
    assert_eq!(slow.status, 504, "{slow:?}");
    assert!(
        quick_answered < slow_answered,
        "answered while the other computed, not after its deadline: quick took {:?}, \
         slow ended {:?} after it",
        quick_answered - quick_sent,
        slow_answered.saturating_duration_since(quick_answered)
    );
}

#[test]
fn a_credential_on_a_route_anyone_may_call_is_counted_before_it_runs() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = sign_in_project();
    let dev = Dev::start(&root);
    let mut statuses = Vec::new();
    for n in 0..=jadpo_std::http::ADDRESS_LIMIT.requests {
        let reply = dev.send(
            "POST",
            "/account/sign-up",
            &[("authorization", "junk")],
            &format!(r#"{{"handle":"rl{n:03}"}}"#),
        );
        statuses.push(reply.status);
    }
    let limit = jadpo_std::http::ADDRESS_LIMIT.requests as usize;
    assert!(
        statuses[..limit].iter().all(|status| *status == 204),
        "{statuses:?}"
    );
    assert_eq!(statuses[limit], 429);
    let rows = query(
        &dev.url,
        "SELECT \"handle\" FROM \"member\" WHERE \"handle\" = $1",
        vec![jadpo_runtime::SqlValue::Text(format!("rl{limit:03}"))],
    );
    assert!(rows.is_empty(), "the refused sign-up was never kept");
}

#[test]
fn a_handled_failure_keeps_the_session_it_tried_to_end() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = sign_in_project();
    write(
        &root,
        "domains/notes/actions/end_then_fail.jadpo",
        r#"use notes/entities { Member }
use notes/failures { HandleTaken }
use notes/actions { register }
use notes/types { Handle }

/// Ends the request's session, then fails on a taken handle.
action end_then_fail(handle: Handle) fails HandleTaken -> Member {
    sessions.end()
    return attempt register(handle)
}
"#,
    );
    write(
        &root,
        "domains/notes/actions/leave_badly.jadpo",
        r#"use notes/failures { HandleTaken }
use notes/actions { end_then_fail }
use notes/types { Handle, NoteText, NoteView }

/// Signs out through an action whose failure it handles.
action leave_badly(input: LeaveBadly) -> NoteView {
    var word: NoteText = match end_then_fail(input.handle) {
        success -> "kept"
        HandleTaken -> "rolled back"
    }
    return NoteView {
        text: word
    }
}

/// A handle to collide with.
type LeaveBadly = Input {
    handle: Handle
}
"#,
    );
    write(
        &root,
        "domains/notes/routes/leaving.jadpo",
        r#"use notes/types { NoteView }
use notes/actions { LeaveBadly, leave_badly }

/// Leaving, badly.
routes Leaving {
    prefix: /leaving

    POST / {
        input: LeaveBadly
        output: NoteView
        run: leave_badly(input)
    }
}
"#,
    );
    for args in [&["records", "update"][..], &["check"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(&root);
    let signed = dev.send("POST", "/account/sign-up", &[], r#"{"handle":"ann"}"#);
    assert_eq!(signed.status, 204, "{signed:?}");
    let (token, csrf, _) = session_cookies(&signed);
    let cookie = format!("notes_session={token}; notes_session_csrf={csrf}");
    let signed_in = [
        ("cookie", cookie.as_str()),
        ("origin", "http://localhost"),
        ("x-jadpo-csrf", csrf.as_str()),
    ];
    let left = dev.send("POST", "/leaving", &signed_in, r#"{"handle":"ann"}"#);
    assert_eq!(left.status, 200, "{left:?}");
    assert_eq!(left.json()["text"], "rolled back");
    assert!(
        left.header("set-cookie").is_none(),
        "the session it tried to end was kept, so nothing clears its cookies: {left:?}"
    );
    let written = dev.send("POST", "/notes", &signed_in, r#"{"text":"still here"}"#);
    assert_eq!(written.status, 201, "{written:?}");
}

/// A project whose routes send the wire's harder values (a time of day, an
/// enum with plain and tagged variants), page through a query, patch a
/// record, and run actions that use no store or call a listed one.
const WIRE: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "policy.jadpo",
        "use lab\n\npolicy {\n    actions: {\n        lab.echo: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/lab/entities/item.jadpo",
        r#"use lab/types { ItemName, Note }

entity Item {
    id: Uuid
    name: ItemName
    note: Note?

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
"#,
    ),
    (
        "domains/lab/actions/add_item.jadpo",
        r#"use lab/entities { Item }
use lab/types { ItemView }

action add_item(input: AddItem) -> ItemView {
    var item: Item = Item.create {
        set: {
            name: input.name
            note: input.note
        }
    }
    return ItemView {
        id: item.id
        name: item.name
        note: item.note
    }
}

type AddItem = Input {
    pick: [Item.name, Item.note]
}
"#,
    ),
    (
        "domains/lab/actions/edit_item.jadpo",
        r#"use lab/entities { Item, ItemNotFound }
use lab/types { ItemView }

action edit_item(item_id: Item.id, input: ItemChanges) fails ItemNotFound -> ItemView {
    var item: Item = attempt Item.update(item_id) {
        patch: input
    }
    return ItemView {
        id: item.id
        name: item.name
        note: item.note
    }
}

type ItemChanges = Input {
    pick: [Item.name, Item.note]
    optional: all
}
"#,
    ),
    (
        "domains/lab/actions/echo.jadpo",
        r#"use lab/types { EchoInput, EchoView }

/// Sends back what it was given, using no store.
action echo(input: EchoInput) -> EchoView {
    return EchoView {
        moment: input.moment
        outcome: input.outcome
        name: none
    }
}
"#,
    ),
    (
        "domains/lab/types/echo_input.jadpo",
        r#"use lab/types { Moment, Outcome }

type EchoInput = Input {
    moment: Moment
    outcome: Outcome
}
"#,
    ),
    (
        "domains/lab/actions/relay.jadpo",
        r#"use lab/entities { Item, ItemNotFound }
use lab/types { EchoInput, EchoView }
use lab/actions { echo }

/// Echoes through the listed action, with the item's name.
action relay(item_id: Item.id, input: EchoInput) fails ItemNotFound -> EchoView {
    var item: Item = attempt Item.get(item_id)
    var echoed: EchoView = echo(input)
    return EchoView {
        moment: echoed.moment
        outcome: echoed.outcome
        name: item.name
    }
}
"#,
    ),
    (
        "domains/lab/queries/find_item.jadpo",
        r#"use lab/entities { Item }
use lab/types { ItemView }
use lab/failures { ItemMissing }

query find_item(item_id: Item.id) fails ItemMissing -> ItemView {
    from: Item
    where: Item.id == item_id
    missing: ItemMissing {
        item_id: item_id
    }
}
"#,
    ),
    (
        "domains/lab/queries/list_items.jadpo",
        r#"use lab/entities { Item }
use lab/types { ItemView }

/// Items by name, a page at a time.
query list_items(filter: ListItems) -> Page<ItemView> {
    from: Item
    order: [Item.name asc]
    page: {
        size: filter.page_size
        after: filter.after
    }
}

/// Which page.
type ListItems = Input {
    page_size: PageSize {
        default: 10
    }
    after: PageCursor {
        optional: true
    }
}
"#,
    ),
    (
        "domains/lab/failures/item_missing.jadpo",
        r#"use lab/entities { Item }

type ItemMissing = Failure {
    kind: FailureKind.not_found
    message: "No such item."
    client: {
        item_id: Item.id
    }
}
"#,
    ),
    (
        "domains/lab/routes/items.jadpo",
        r#"use lab/entities { Item }
use lab/types { EchoInput, EchoView, ItemView }
use lab/actions { AddItem, ItemChanges, add_item, echo, edit_item, relay }
use lab/queries { ListItems, find_item, list_items }

routes Items {
    prefix: /items

    POST / {
        authentication: RouteAuthentication.none
        input: AddItem
        output: ItemView
        status: SuccessStatus.created
        run: add_item(input)
    }

    GET / {
        authentication: RouteAuthentication.none
        input: ListItems
        output: Page<ItemView>
        run: list_items(input)
    }

    PATCH /{item_id: Item.id} {
        authentication: RouteAuthentication.none
        input: ItemChanges
        output: ItemView
        run: edit_item(item_id, input)
    }

    GET /{item_id: Item.id} {
        authentication: RouteAuthentication.none
        output: ItemView
        run: find_item(item_id)
    }

    POST /echo {
        authentication: RouteAuthentication.none
        input: EchoInput
        output: EchoView
        run: echo(input)
    }

    POST /{item_id: Item.id}/relay {
        authentication: RouteAuthentication.none
        input: EchoInput
        output: EchoView
        run: relay(item_id, input)
    }
}
"#,
    ),
    (
        "domains/lab/routes/items.test.jadpo",
        r#"use lab/types { ItemView }
use lab/actions { AddItem, ItemChanges, add_item }
use lab/queries { find_item }

test "a patch that leaves the note out keeps it" {
    var item: ItemView = add_item(AddItem {
        name: "a"
        note: "keep me"
    })
    var changed: Response = request {
        method: HttpMethod.patch
        path: "/items/{item_id}"
        params: {
            item_id: item.id
        }
        input: ItemChanges {
            name: "b"
        }
    }
    assert changed.status == 200
    var after: ItemView = attempt find_item(item.id)
    assert after.name == "b"
    assert after.note == "keep me"
}
"#,
    ),
    (
        "domains/lab/types/echo_view.jadpo",
        r#"use lab/types { ItemName, Moment, Outcome }

type EchoView = Output {
    moment: Moment
    outcome: Outcome
    name: ItemName?
}
"#,
    ),
    (
        "domains/lab/types/item_name.jadpo",
        "type ItemName = Text {\n    min_length: 1\n    max_length: 80\n}\n",
    ),
    (
        "domains/lab/types/item_view.jadpo",
        "use lab/entities { Item }\n\ntype ItemView = Output {\n    pick: [Item.id, Item.name, Item.note]\n}\n",
    ),
    (
        "domains/lab/types/moment.jadpo",
        "type Moment = ZonedTime {}\n",
    ),
    (
        "domains/lab/types/note.jadpo",
        "type Note = Text {\n    max_length: 200\n}\n",
    ),
    (
        "domains/lab/types/outcome.jadpo",
        "use lab/types { Small }\n\ntype Outcome = Enum {\n    pending\n    paid: {\n        amount: Small\n    }\n}\n",
    ),
    (
        "domains/lab/types/small.jadpo",
        "type Small = Int {\n    min: 0\n    max: 100\n}\n",
    ),
];

/// The wire project, migrated, recorded and checking cleanly.
fn wire_project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("wire");
    let root = dir.path().join("lab");
    for (path, text) in WIRE {
        write(&root, path, text);
    }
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

/// The project's OpenAPI document for `main`.
fn openapi(root: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(root.join("build/openapi/main.json")).expect("written");
    serde_json::from_str(&text).expect("json")
}

#[test]
fn openapi_describes_values_as_they_are_sent() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = wire_project();
    let document = openapi(&root);
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["Outcome"]["oneOf"][0],
        serde_json::json!({ "type": "string", "const": "pending" }),
        "a plain variant is its name"
    );
    assert_eq!(
        schemas["Outcome"]["oneOf"][1]["properties"]["tag"]["const"],
        "paid"
    );
    // A `ZonedTime` is its instant and its zone (area 10).
    let moment = &schemas["EchoInput"]["properties"]["moment"];
    assert_eq!(moment["type"], "object", "{moment}");
    assert_eq!(
        moment["properties"]["instant"]["format"], "date-time",
        "{moment}"
    );
    assert_eq!(moment["required"], serde_json::json!(["instant", "zone"]));
    // What the runtime sends matches what the document says.
    let dev = Dev::start(&root);
    // An instant ends in `Z`, as `text.parse` reads one; an offset is
    // refused (chunk 5.5w2).
    let offset = dev.send(
        "POST",
        "/items/echo",
        &[],
        r#"{"moment":{"instant":"2026-10-25T09:30:00+01:00","zone":"Europe/London"},"outcome":"pending"}"#,
    );
    assert_eq!(offset.status, 422, "{offset:?}");
    let echoed = dev.send(
        "POST",
        "/items/echo",
        &[],
        r#"{"moment":{"instant":"2026-10-25T08:30:00Z","zone":"Europe/London"},"outcome":"pending"}"#,
    );
    assert_eq!(echoed.status, 200, "{echoed:?}");
    assert_eq!(
        echoed.json(),
        serde_json::json!({
            "moment": { "instant": "2026-10-25T08:30:00Z", "zone": "Europe/London" },
            "outcome": "pending",
            "name": null
        })
    );
    let refused = dev.send(
        "POST",
        "/items/echo",
        &[],
        r#"{"moment":{"instant":"2026-10-25T08:30:00Z","zone":"europe_london"},"outcome":"pending"}"#,
    );
    assert_eq!(refused.status, 422, "{refused:?}");
}

#[test]
fn openapi_lists_each_routes_responses_from_what_it_runs() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = wire_project();
    let document = openapi(&root);
    let responses = |method: &str, path: &str| {
        let operation = &document["paths"][path][method];
        let mut statuses: Vec<String> = operation["responses"]
            .as_object()
            .unwrap_or_else(|| panic!("{method} {path}"))
            .keys()
            .cloned()
            .collect();
        statuses.sort();
        statuses
    };
    let key_description = |method: &str, path: &str| {
        document["paths"][path][method]["parameters"]
            .as_array()
            .and_then(|parameters| {
                parameters
                    .iter()
                    .find(|parameter| parameter["name"] == "Idempotency-Key")
            })
            .and_then(|parameter| parameter["description"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    // Every route can be unreadable, conditional, too large or given
    // unknown input.
    for (method, path) in [("get", "/items/{item_id}"), ("get", "/items")] {
        let statuses = responses(method, path);
        for status in ["400", "412", "413", "422", "429", "500", "503", "504"] {
            assert!(
                statuses.contains(&status.to_string()),
                "{method} {path}: {statuses:?}"
            );
        }
    }
    // A write that keeps its response promises the replay.
    assert!(key_description("post", "/items").contains("gets the first response"));
    assert!(responses("post", "/items").contains(&"409".to_string()));
    // One that uses no store keeps nothing, and can't be unavailable.
    let echo = responses("post", "/items/echo");
    assert!(!echo.contains(&"409".to_string()), "{echo:?}");
    assert!(!echo.contains(&"503".to_string()), "{echo:?}");
    assert!(key_description("post", "/items/echo").contains("nothing is kept"));
    // Calling a listed action can be refused.
    assert!(
        responses("post", "/items/{item_id}/relay").contains(&"403".to_string()),
        "{:?}",
        responses("post", "/items/{item_id}/relay")
    );

    // A page's bad cursor is bad input in the field it came in.
    let dev = Dev::start(&root);
    let bad = dev.send("GET", "/items?after=nonsense", &[], "");
    assert_eq!(bad.status, 422, "{bad:?}");
    assert_eq!(
        bad.json()["error"]["details"]["problems"],
        serde_json::json!([{ "field": "after", "rule": "format" }])
    );
}

#[test]
fn a_route_test_leaves_an_omitted_field_out() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = wire_project();
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
}

/// The sign-in project with a second browser, a listing of the member's
/// browser sessions and signing out everywhere (chunk 10.13).
const EVERYWHERE: &[(&str, &str)] = &[
    (
        "domains/notes/actions/another_browser.jadpo",
        r#"/// Starts another session for the signed-in member, as a second
/// browser signing in does.
action another_browser(member: Principal.user) -> Unit {
    sessions.start(member.id)
}
"#,
    ),
    (
        "domains/notes/actions/sign_out_everywhere.jadpo",
        r#"/// Ends every browser session the member has, this one's too.
action sign_out_everywhere(member: Principal.user) -> Unit {
    for session in sessions.browser_sessions(member.id) {
        sessions.revoke_browser_session(session.id)
    }
}
"#,
    ),
    (
        "domains/notes/routes/browsers.jadpo",
        r#"use notes/actions { another_browser, sign_out_everywhere }

/// The member's browsers.
routes Browsers {
    prefix: /browsers

    /// Every browser the member is signed in on, oldest first.
    GET / {
        output: List<IssuedToken>
        run: sessions.browser_sessions(current_principal.user.id)
    }

    /// Signs another browser in.
    POST / {
        status: SuccessStatus.no_content
        run: another_browser(current_principal.user)
    }

    /// Signs the member out of every browser.
    POST /sign-out {
        status: SuccessStatus.no_content
        run: sign_out_everywhere(current_principal.user)
    }
}
"#,
    ),
];

#[test]
fn a_member_lists_their_browsers_and_signs_out_of_every_one() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("everywhere");
    let root = dir.path().join("notes");
    for (path, text) in SIGN_IN.iter().chain(EVERYWHERE) {
        write(&root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(&root);
    let json = [("content-type", "application/json")];
    let signed = dev.send("POST", "/account/sign-up", &json, r#"{"handle":"ann"}"#);
    assert_eq!(signed.status, 204, "{}", signed.body);
    let (first, first_csrf, _) = session_cookies(&signed);
    let headers = |token: &str, csrf: &str| {
        (
            format!("notes_session={token}; notes_session_csrf={csrf}"),
            csrf.to_string(),
        )
    };
    let (cookie, csrf) = headers(&first, &first_csrf);
    let from = |cookie: &str, csrf: &str| {
        vec![
            ("cookie".to_string(), cookie.to_string()),
            ("origin".to_string(), "http://localhost".to_string()),
            ("x-jadpo-csrf".to_string(), csrf.to_string()),
        ]
    };
    let send = |method: &str, path: &str, with: &[(String, String)]| {
        let with: Vec<(&str, &str)> = with.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        dev.send(method, path, &with, "")
    };
    // A second browser signs in beside the first.
    let second = send("POST", "/browsers", &from(&cookie, &csrf));
    assert_eq!(second.status, 204, "{}", second.body);
    let (token, second_csrf, _) = session_cookies(&second);
    assert_eq!(token.len(), 64);
    let (other, other_csrf) = headers(&token, &second_csrf);
    // Both are listed, oldest first, as their ids and times only.
    let listed = send("GET", "/browsers", &from(&other, &other_csrf));
    assert_eq!(listed.status, 200, "{}", listed.body);
    let sessions = listed.json();
    let sessions = sessions.as_array().expect("a list");
    assert_eq!(sessions.len(), 2, "{}", listed.body);
    for session in sessions {
        let mut keys: Vec<&str> = session
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["ends_at", "id", "scopes", "started_at"]);
        assert!(session["scopes"].is_null(), "{session}");
    }
    // Signing out everywhere ends both.
    let out = send("POST", "/browsers/sign-out", &from(&other, &other_csrf));
    assert_eq!(out.status, 204, "{}", out.body);
    for (cookie, csrf) in [(&cookie, &csrf), (&other, &other_csrf)] {
        let after = send("GET", "/browsers", &from(cookie, csrf));
        assert_eq!(after.status, 401, "{}", after.body);
        assert_eq!(after.json()["error"]["code"], "invalid_credentials");
    }
}

/// The files of `project`'s ```jadpo check blocks on a language page.
fn page_project(page: &str, project: &str) -> Vec<(String, String)> {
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

/// How many events `dish` has had kept for it in the outbox.
fn kept_showings(url: &str) -> usize {
    query(url, "SELECT 1 FROM \"jadpo_outbox\"", Vec::new()).len()
}

/// Area 7's dish route (chunk Q16): a `HEAD` runs `show_dish` and sends
/// the `GET`'s head with no body, and keeps none of the events it emits,
/// so the subscriber counting showings counts only `GET`s ("A `GET` that
/// runs an action"); `If-Match` and `If-Unmodified-Since` answer 412
/// `precondition_failed` before anything runs, on a `GET` and on a write,
/// and `If-None-Match` changes nothing ("Conditional headers").
#[test]
fn a_head_keeps_no_events_and_a_condition_answers_412() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("http-dishes");
    let root = dir.path().to_path_buf();
    let page = include_str!("../../../docs/language/07-http.md");
    let files = page_project(page, "get-emits");
    assert!(!files.is_empty());
    for (path, text) in &files {
        write(&root, path, text);
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let dev = Dev::start(&root);
    let id = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e";
    query(
        dev.url(),
        "INSERT INTO \"dish\" (\"id\", \"title\", \"last_shown_at\") VALUES ($1, 'Leek tart', NULL)",
        vec![jadpo_runtime::SqlValue::Uuid(uuid(id))],
    );
    let path = format!("/dishes/{id}");

    // A `HEAD` sends the `GET`'s head and keeps nothing.
    let head = dev.send("HEAD", &path, &[], "");
    assert_eq!(head.status, 200, "{head:?}");
    assert_eq!(head.header("content-type"), Some("application/json"));
    assert!(head.body().is_empty(), "{head:?}");
    assert_eq!(kept_showings(dev.url()), 0, "a HEAD kept an event");
    // A `GET` keeps its event, once.
    let shown = dev.send("GET", &path, &[], "");
    assert_eq!(shown.status, 200, "{shown:?}");
    assert_eq!(shown.json()["title"], "Leek tart");
    assert_eq!(kept_showings(dev.url()), 1);

    // A condition on a tag or a date can't hold: 412 before anything
    // runs, so nothing is kept.
    for header in ["If-Match", "If-Unmodified-Since"] {
        let value = if header == "If-Match" {
            "\"abc\""
        } else {
            "Sun, 29 Nov 2026 12:00:00 GMT"
        };
        let refused = dev.send("GET", &path, &[(header, value)], "");
        assert_eq!(refused.status, 412, "{header}: {refused:?}");
        let error = &refused.json()["error"];
        assert_eq!(error["code"], "precondition_failed");
        assert_eq!(
            error["message"],
            "This server sends no entity tags or dates, so the request's condition can't hold."
        );
        assert!(refused.header("x-request-id").is_some());
    }
    // A method the path doesn't answer is still 405, and a path no route
    // answers 404: the route is found first.
    let refused = dev.send("POST", &path, &[("If-Match", "*")], "{}");
    assert_eq!(refused.status, 405, "{refused:?}");
    let unknown = dev.send("GET", "/menus", &[("If-Match", "*")], "");
    assert_eq!(unknown.status, 404, "{unknown:?}");
    assert_eq!(
        kept_showings(dev.url()),
        1,
        "a refused request kept an event"
    );
    // `If-None-Match` changes nothing.
    let again = dev.send("GET", &path, &[("If-None-Match", "\"abc\"")], "");
    assert_eq!(again.status, 200, "{again:?}");
    assert_eq!(kept_showings(dev.url()), 2);
}
