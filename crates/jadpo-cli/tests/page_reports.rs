//! What goes wrong on a page is reported (area 22, "When a page goes
//! wrong"; area 17, "A page's report"; chunk PG12), interpreted here
//! against live PostgreSQL, and compiled in `deployable.rs` and
//! `workers/pages.rs`.
//!
//! A workshop mends bicycles. Opening a repair with three wheels, sending
//! the form with many hours, and pressing either of a repair's buttons
//! each run into a sum past the largest `Int`, which is a fault. Each is
//! logged once as `request.recorded`, with nothing set, and says the page,
//! what was done and each route the page called. Nothing typed, no text a
//! record holds and nothing personal is in the log. `jadpo replay` gets
//! the same result from each, and another once the action is mended.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_host_native::{Postgres, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::http::{App, Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, Isolation, LocalFuture, Row, SqlValue, StoreError, Transaction};
use jadpo_test::host::Harness;
use serde_json::{Value, json};

use super::http::{jadpo, tempdir, write};

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;
pub(crate) const REPAIR: &str = "00000000-0000-4000-8000-0000000000b1";
/// Three wheels, which opening it can't add up.
const TRICYCLE: &str = "00000000-0000-4000-8000-0000000000b3";

/// What is typed, and what the records hold: none may reach a log.
pub(crate) const PRIVATE: [&str; 9] = [
    "Zebedee",
    "Penny",
    "quietly",
    "48213",
    "1987-06-05",
    "2718.28",
    "zelda.quux",
    "Farthing",
    "whistles",
];

const BOOK: &str = "domains/repairs/actions/book_repair.jadpo";
const SHOW: &str = "domains/repairs/actions/show_repair.jadpo";
const QUOTE: &str = "domains/repairs/actions/quote_repair.jadpo";
const FINISH: &str = "domains/repairs/actions/finish_repair.jadpo";

pub(crate) const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    display_name: \"Spokes\"\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/repairs/types/repair_stage.jadpo",
        "/// Where a repair is.\ntype RepairStage = Enum {\n    booked\n    mended\n}\n",
    ),
    (
        "domains/repairs/types/bicycle_kind.jadpo",
        "/// What sort of bicycle it is.\ntype BicycleKind = Enum {\n    road\n    folding\n}\n",
    ),
    (
        "domains/repairs/failures/work_refused.jadpo",
        "/// Nobody mends that.\ntype WorkRefused = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/repairs/entities/repair.jadpo",
        r"use repairs/types { BicycleKind, BicycleName, RepairStage, WorkHours }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    bicycle: BicycleName
    story: Text?
    kind: BicycleKind
    wheels: Int
    hours: WorkHours
    budget: Decimal?
    bought_on: CalendarDate?
    email: Email
    stage: RepairStage

    lifecycle: {
        initial: {
            stage: RepairStage.booked
        }
        transitions: {
            finish: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
",
    ),
    (
        "domains/repairs/types/book_repair_input.jadpo",
        r"use repairs/types { BicycleKind, BicycleName, WorkHours }

/// What someone sends to book a repair.
type BookRepairInput = Input {
    bicycle: BicycleName
    kind: BicycleKind
    story: Text {
        optional: true
    }
    hours: WorkHours
    budget: Decimal {
        optional: true
    }
    bought_on: CalendarDate {
        optional: true
    }
    email: Email
}
",
    ),
    (
        "domains/repairs/types/bicycle_name.jadpo",
        "/// What the bicycle is called.\ntype BicycleName = Text {\n    min_length: 2\n    max_length: 40\n}\n",
    ),
    (
        "domains/repairs/types/work_hours.jadpo",
        "/// How long the work takes.\ntype WorkHours = Int {\n    min: 1\n    max: 90000\n}\n",
    ),
    (
        "domains/repairs/types/quote_input.jadpo",
        "/// What the workshop asks for the work.\ntype QuoteInput = Input {\n    hours: Int {\n        min: 1\n    }\n    note: Text\n}\n",
    ),
    (
        "domains/repairs/types/repair_view.jadpo",
        "use repairs/entities { Repair }\nuse repairs/types { BicycleName, RepairStage }\n\n/// A repair as its owner sees it.\ntype RepairView = Output {\n    id: Repair.id\n    bicycle: BicycleName\n    parts: Int\n    stage: RepairStage\n}\n",
    ),
    (
        SHOW,
        r"use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
action show_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    var repair: Repair = attempt Repair.get(repair_id)
    var parts: Int = repair.wheels * 4000000000000000000
    return RepairView {
        id: repair.id
        bicycle: repair.bicycle
        parts: parts
        stage: repair.stage
    }
}
",
    ),
    (
        BOOK,
        r"use repairs/entities { Repair, RepairNotFound }
use repairs/types { BookRepairInput, RepairView }

/// Books a repair.
action book_repair(input: BookRepairInput) fails RepairNotFound -> RepairView {
    var booked: Repair = Repair.create {
        set: {
            bicycle: input.bicycle
            story: input.story
            kind: input.kind
            wheels: 2
            hours: input.hours
            budget: input.budget
            bought_on: input.bought_on
            email: input.email
        }
    }
    var kept: Repair = attempt Repair.get(booked.id)
    var parts: Int = kept.hours * 1000000000000000
    return RepairView {
        id: kept.id
        bicycle: kept.bicycle
        parts: parts
        stage: kept.stage
    }
}
",
    ),
    (
        QUOTE,
        r"use repairs/entities { Repair, RepairNotFound }
use repairs/failures { WorkRefused }
use repairs/types { QuoteInput }

/// Says how long it will take.
action quote_repair(repair_id: Repair.id, input: QuoteInput) fails RepairNotFound, WorkRefused {
    var repair: Repair = attempt Repair.get(repair_id)
    if (input.hours < 10) {
        reject WorkRefused
    }
    var parts: Int = input.hours * 1000000000000000
    Repair.update(repair) {
        set: {
            wheels: parts
        }
    }
}
",
    ),
    (
        FINISH,
        r"use repairs/entities { Repair, RepairNotFound }
use repairs/failures { WorkRefused }

/// Says it is mended.
action finish_repair(repair_id: Repair.id) fails RepairNotFound, WorkRefused {
    var repair: Repair = attempt Repair.finish(repair_id) {
        conflict: {
            Repair.finish: WorkRefused
        }
    }
    var parts: Int = repair.wheels * 5000000000000000000
    if (parts == 0) {
        reject WorkRefused
    }
}
",
    ),
    (
        "domains/repairs/routes/api_repairs.jadpo",
        r"use repairs/entities { Repair }
use repairs/types { BookRepairInput, QuoteInput, RepairView }
use repairs/actions { book_repair, finish_repair, quote_repair, show_repair }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// Books one.
    POST / {
        authentication: RouteAuthentication.none
        input: BookRepairInput
        output: RepairView
        run: book_repair(input)
    }

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: show_repair(repair_id)
    }

    /// Says how long it will take.
    POST /{repair_id: Repair.id}/quote {
        authentication: RouteAuthentication.none
        input: QuoteInput
        status: SuccessStatus.no_content
        run: quote_repair(repair_id, input)
    }

    /// Says it is mended.
    POST /{repair_id: Repair.id}/finish {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: finish_repair(repair_id)
    }
}
",
    ),
    (
        "domains/repairs/journeys/follow_repair.jadpo",
        r"use repairs/entities { Repair }

/// Someone books a repair and collects their bicycle.
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, kind, story]
            }
            you: {
                fields: [hours, budget, bought_on, email]
            }
        }
        if_refused: {
            RepairNotFound: {
                back_to: bicycle
            }
        }
    }

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
            actions: {
                quote: {
                    on_press: POST /api/repairs/{repair_id}/quote
                    fields: [hours, note]
                    if_refused: {
                        WorkRefused: {}
                    }
                }
                finish: {
                    on_press: POST /api/repairs/{repair_id}/finish
                    if_refused: {
                        WorkRefused: {}
                    }
                }
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
",
    ),
    (
        "domains/repairs/translations/en_gb.jadpo",
        r#"translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs mending?" {
                    fields: {
                        bicycle: "What do you call it?"
                        kind: "What sort is it?"
                        story: "What's wrong? (optional)"
                    }
                }
                you: "About you" {
                    fields: {
                        hours: "How many hours have you ridden it?"
                        budget: "What can you spend? (optional)"
                        bought_on: "When did you buy it? (optional)"
                        email: "Your email"
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending {bicycle}" {
                actions: {
                    quote: "Send the quote" {
                        fields: {
                            hours: "Hours of work"
                            note: "What will you do?"
                        }
                    }
                    finish: "It's mended"
                }
            }
            mended: "Ready to ride"
        }
    }
    bicycle_kind: {
        road: "Road"
        folding: "Folding"
    }
    work_refused: "Nobody mends that."
    repair_not_found: "We can't find that repair."
}
"#,
    ),
    (
        "policy.jadpo",
        "use repairs\n\npolicy {\n    actions: {\n        repairs.book_repair: [Access.public]\n        repairs.finish_repair: [Access.public]\n        repairs.quote_repair: [Access.public]\n        repairs.show_repair: [Access.public]\n    }\n}\n",
    ),
];

/// The workshop as one deployable built for `target` serves it.
pub(crate) fn deployed_files(target: &str) -> Vec<(&'static str, String)> {
    let (limits, counted) = match target {
        "wasm" => (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1002\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        ),
        _ => ("", ""),
    };
    let application = format!(
        "application {{\n    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n    }}\n{counted}    deployables: {{\n        workshop: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n"
    );
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, text.replace("application {\n", &application)))
        .collect();
    files.push((
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n".to_string(),
    ));
    files
}

/// The two repairs, whose words are nobody else's business.
pub(crate) fn repairs() -> String {
    format!(
        "INSERT INTO repair (id, bicycle, story, kind, wheels, hours, email, stage) VALUES ('{REPAIR}', 'Penny Farthing', 'It whistles', 'road', 2, 6, 'zelda.quux@example.com', 'booked'), ('{TRICYCLE}', 'Penny Farthing', 'It whistles', 'road', 3, 6, 'zelda.quux@example.com', 'booked')"
    )
}

/// What a browser sends for the form's last step.
pub(crate) const BOOKED: &str = "_step=_check&_go=send&_key=typed-key-0001&bicycle=Zebedee+%C3%A9&kind=folding&story=It+quietly%2C+oddly%0D%0Asqueaks+5+times&hours=48213&budget=2718.28&bought_on=1987-06-05&email=zelda.quux%40example.com";
/// What it sends for the button that asks for hours.
pub(crate) const QUOTED: &str =
    "_press=booked.quote&_key=typed-key-0002&hours=48213&note=Zebedee+quietly";
pub(crate) const FINISHED: &str = "_press=booked.finish&_key=typed-key-0003";

/// Each request that goes wrong: its method, path and body.
pub(crate) fn going_wrong() -> [(&'static str, String, &'static str); 4] {
    [
        ("GET", format!("/repairs/{TRICYCLE}"), ""),
        ("POST", "/repairs".to_string(), BOOKED),
        ("POST", format!("/repairs/{REPAIR}"), QUOTED),
        ("POST", format!("/repairs/{REPAIR}"), FINISHED),
    ]
}

fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("page-reports");
    let root = dir.path().to_path_buf();
    for (path, text) in FILES {
        write(&root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}", output(&done));
    }
    (dir, root)
}

fn output(done: &jadpo_cli::Output) -> String {
    format!("{}{}", done.stdout, done.stderr)
}

/// What a [`Told`] store does when a report reads a record back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadBack {
    Reads,
    Refuses,
    /// Runs [`STALLED`] instead.
    Stalls,
}

/// A statement that takes far longer than a report waits.
const STALLED: &str = "SELECT 1 FROM pg_sleep(60) AS stalled_read_back";

/// A store that keeps each statement sent to it, and can fail to read a
/// record back.
struct Told {
    store: Postgres,
    sent: Rc<RefCell<Vec<String>>>,
    read_back: Cell<ReadBack>,
}

struct ToldTransaction {
    inner: Box<dyn Transaction>,
    sent: Rc<RefCell<Vec<String>>>,
}

impl ToldTransaction {
    fn tell(&self, sql: &str) {
        self.sent.borrow_mut().push(sql.to_string());
    }
}

/// Whether `sql` is how a report reads a repair back.
fn reads_back(sql: &str) -> bool {
    sql.starts_with("SELECT ") && sql.ends_with(" FROM \"repair\" WHERE \"id\" = $1")
}

impl Transaction for ToldTransaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.tell(sql);
        self.inner.query(sql, params)
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        self.tell(sql);
        self.inner.execute(sql, params)
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.tell(sql);
        self.inner.batch(sql)
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.tell("savepoint");
        self.inner.savepoint()
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.tell("release");
        self.inner.release_savepoint()
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.tell("rollback to");
        self.inner.rollback_to_savepoint()
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.tell("commit");
        self.inner.commit()
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.tell("rollback");
        self.inner.rollback()
    }
}

impl Database for Told {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        Box::pin(async move {
            let inner = self.store.begin_at(isolation).await?;
            let sent = Rc::clone(&self.sent);
            sent.borrow_mut().push(format!("begin {isolation:?}"));
            Ok(Box::new(ToldTransaction { inner, sent }) as Box<dyn Transaction>)
        })
    }

    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.sent.borrow_mut().push(sql.to_string());
        match self.read_back.get() {
            ReadBack::Refuses if reads_back(sql) => {
                Box::pin(async { Err(StoreError::Unavailable) })
            }
            ReadBack::Stalls if reads_back(sql) => self.store.query_once(STALLED, &[]),
            _ => self.store.query_once(sql, params),
        }
    }
}

/// The workshop, served as a deployment whose variable is `variable`.
struct Served {
    runtime: Runtime,
    program: Program,
    host: Harness<Told>,
    worker: Worker,
    _databases: jadpo_test::database::TestDatabases,
    _copy: jadpo_test::database::Copy,
}

impl Served {
    fn new(root: &Path, variable: Option<&str>) -> Served {
        let loaded = jadpo_db::load(root);
        let steps = jadpo_check::data::migrations::store_steps(
            jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
        );
        let databases = jadpo_test::database::TestDatabases::new(steps, false);
        let copy = databases.acquire().expect("a test database");
        let (_, url) = copy.stores.get("main").expect("main").clone();
        let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
        let store = Told {
            store: jadpo_host_native::postgres(&url).expect("the store"),
            sent: Rc::default(),
            read_back: Cell::new(ReadBack::Reads),
        };
        let mut host = Harness::new(store)
            .at(NOW)
            .random_from(7)
            .variable("JADPO_LOG_HASH_KEY", "the deployment's log key");
        if let Some(variable) = variable {
            host = host.variable(jadpo_runtime::recording::VARIABLE, variable);
        }
        // A report waits for what may still be being written.
        host.set_timer(300, jadpo_test::host::Timer::Now);
        let served = Served {
            runtime: Runtime::new().expect("a runtime"),
            program: Program::new(prepared),
            host,
            worker: Worker::default(),
            _databases: databases,
            _copy: copy,
        };
        served.sql(&repairs());
        served
    }

    fn sql(&self, sql: &str) {
        self.runtime
            .block_on(self.host.store().query_once(sql, &[] as &[SqlValue]))
            .expect("it ran");
    }

    /// The one text `sql` answers.
    fn read(&self, sql: &str) -> String {
        let rows = self
            .runtime
            .block_on(self.host.store().query_once(sql, &[]))
            .expect("it ran");
        match rows.first().and_then(|row| row.first()) {
            Some(SqlValue::Text(text)) => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn ask(&self, request: &Request) -> Response {
        let app = self.program.app();
        self.answered(&app, request)
    }

    /// What `request` is answered, once what it left for after is done.
    fn answered(&self, app: &App<'_>, request: &Request) -> Response {
        self.runtime.block_on(async {
            let mut answered =
                serve_request(app, &self.program, &self.host, &self.worker, request).await;
            let work = std::mem::take(&mut answered.deferred);
            jadpo_runtime::runner::run_deferred(&self.program, &self.host, work).await;
            answered
        })
    }

    fn send(&self, method: &str, path: &str, body: &str) -> Response {
        self.send_to(&self.program.app(), method, path, body)
    }

    fn send_to(&self, app: &App<'_>, method: &str, path: &str, body: &str) -> Response {
        self.answered(app, &request(method, path, body))
    }

    /// What `send` answers, with each statement it sent.
    fn told(&self, method: &str, path: &str, body: &str) -> (Response, Vec<String>) {
        self.host.store().sent.borrow_mut().clear();
        let answered = self.send(method, path, body);
        (answered, self.host.store().sent.take())
    }

    /// Whether [`STALLED`] is still running in its database.
    fn stalled(&self) -> bool {
        let running = "SELECT 1 FROM pg_stat_activity WHERE state = 'active' AND datname = current_database() AND query LIKE '%stalled_read_back%' AND pid <> pg_backend_pid()";
        let read = self.host.store().store.query_once(running, &[]);
        !self.runtime.block_on(read).expect("it ran").is_empty()
    }

    /// The reports it has logged.
    fn reports(&self) -> Vec<Value> {
        reports(&self.host.logged())
    }
}

fn request(method: &str, path: &str, body: &str) -> Request {
    let (path, query) = path
        .split_once('?')
        .map_or((path, None), |(path, query)| (path, Some(query)));
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.map(str::to_string),
        headers: [
            ("host", "spokes.test"),
            ("origin", "http://spokes.test"),
            ("content-type", "application/x-www-form-urlencoded"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec(),
        body: body.as_bytes().to_vec(),
        address: Some("10.0.0.1".into()),
        ..Request::default()
    }
}

pub(crate) fn reports(logged: &[Value]) -> Vec<Value> {
    logged
        .iter()
        .filter(|event| event["event"] == "request.recorded")
        .cloned()
        .collect()
}

pub(crate) fn log_text(logged: &[Value]) -> String {
    logged.iter().map(|event| format!("{event}\n")).collect()
}

/// Holds `text`, a whole log, to saying nothing typed or stored.
pub(crate) fn says_nothing_private(text: &str) {
    for private in PRIVATE {
        assert!(!text.contains(private), "`{private}` was logged:\n{text}");
    }
    // The date as the days a recording counts it in, and the keys and
    // names a browser sends beside the answers.
    for private in [
        "{\"date\":6364}",
        "typed-key",
        "\"_key\"",
        "_key=",
        "_csrf",
        "<html",
    ] {
        assert!(!text.contains(private), "`{private}` was logged:\n{text}");
    }
}

/// Holds the four reports of [`going_wrong`] to what each request did.
pub(crate) fn says_what_was_done(reports: &[Value]) {
    let told: Vec<Value> = reports
        .iter()
        .map(|report| {
            let page = &report["page"];
            json!([
                report["route"],
                report["status"],
                report["code"],
                page["name"],
                page["did"],
                page["stage"],
                page["button"],
                page["step"],
                page["calls"]
                    .as_array()
                    .expect("calls")
                    .iter()
                    .map(|call| json!([call["route"], call["status"], call["code"]]))
                    .collect::<Vec<_>>(),
            ])
        })
        .collect();
    let fault = |route: &str| json!([route, 500, "internal_fault"]);
    let shown = json!(["GET /api/repairs/{repair_id}", 200, null]);
    assert_eq!(
        json!(told),
        json!([
            [
                "GET /repairs/{repair_id}",
                500,
                "internal_fault",
                "FollowRepair",
                "opened",
                null,
                null,
                null,
                [fault("GET /api/repairs/{repair_id}")]
            ],
            [
                "POST /repairs",
                500,
                "internal_fault",
                "FollowRepair",
                "sent",
                null,
                null,
                "_check",
                [fault("POST /api/repairs")]
            ],
            [
                "POST /repairs/{repair_id}",
                500,
                "internal_fault",
                "FollowRepair",
                "pressed",
                "booked",
                "quote",
                null,
                [fault("POST /api/repairs/{repair_id}/quote"), shown]
            ],
            [
                "POST /repairs/{repair_id}",
                500,
                "internal_fault",
                "FollowRepair",
                "pressed",
                "booked",
                "finish",
                null,
                [fault("POST /api/repairs/{repair_id}/finish"), shown]
            ],
        ])
    );
    let mut fingerprints: Vec<&str> = reports
        .iter()
        .map(|report| report["fingerprint"].as_str().expect("a fingerprint"))
        .collect();
    fingerprints.sort_unstable();
    fingerprints.dedup();
    assert_eq!(fingerprints.len(), 4, "{reports:#?}");
}

#[test]
fn each_fault_on_a_page_is_reported_once_and_replays() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, None);
    for (method, path, body) in going_wrong() {
        for _ in 0..2 {
            let answered = served.send(method, &path, body);
            assert_eq!(answered.status, 500, "{method} {path} {body}");
        }
    }
    let logged = served.host.logged();
    let text = log_text(&logged);
    says_nothing_private(&text);
    let reports = served.reports();
    assert_eq!(reports.len(), 4, "{logged:#?}");
    says_what_was_done(&reports);
    replays_each(&root, &reports, &text);
}

/// Two general pages (area 22, "General pages") of the same workshop: a
/// list searched by a number, and a repair with a button.
const GENERAL: &[(&str, &str)] = &[
    (
        "domains/repairs/types/find_estimates.jadpo",
        "/// What estimates are searched by.\ntype FindEstimates = Input {\n    ridden: Int {\n        default: 1\n    }\n}\n",
    ),
    (
        "domains/repairs/types/estimate_row.jadpo",
        "use repairs/entities { Repair }\n\n/// An estimate in the list.\ntype EstimateRow = Output {\n    pick: [Repair.id, Repair.bicycle]\n}\n",
    ),
    (
        "domains/repairs/actions/list_estimates.jadpo",
        "use repairs/failures { WorkRefused }\nuse repairs/types { EstimateRow, FindEstimates }\n\n/// The estimates for a bicycle ridden that far.\naction list_estimates(input: FindEstimates) fails WorkRefused -> List<EstimateRow> {\n    var parts: Int = input.ridden * 1000000000000000\n    if (parts == 0) {\n        reject WorkRefused\n    }\n    return []\n}\n",
    ),
    (
        "domains/repairs/routes/api_estimates.jadpo",
        "use repairs/actions { list_estimates }\nuse repairs/types { EstimateRow, FindEstimates }\n\n/// Estimates.\nroutes ApiEstimates {\n    prefix: /api/estimates\n\n    /// Those that fit.\n    GET / {\n        authentication: RouteAuthentication.none\n        input: FindEstimates\n        output: List<EstimateRow>\n        run: list_estimates(input)\n    }\n}\n",
    ),
    (
        "domains/repairs/pages/see_estimates.jadpo",
        "/// Every estimate.\npage SeeEstimates {\n    path: /estimates\n    load: GET /api/estimates\n    find_by: [ridden]\n    each: {\n        goes_to: /estimates/{repair_id}\n    }\n}\n",
    ),
    (
        "domains/repairs/pages/show_estimate.jadpo",
        "/// One estimate.\npage ShowEstimate {\n    path: /estimates/{repair_id}\n    load: GET /api/repairs/{repair_id}\n    show: [bicycle]\n    actions: {\n        finish: {\n            on_press: POST /api/repairs/{repair_id}/finish\n            if_refused: {\n                WorkRefused: {}\n            }\n        }\n    }\n}\n",
    ),
];

/// A general page has no stage to say, and what a list is searched by is
/// hidden as an answer is.
#[test]
fn a_general_page_s_faults_are_reported_too() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    for (path, text) in GENERAL {
        write(&root, path, text);
    }
    for (path, was, is) in [
        (
            "policy.jadpo",
            "        repairs.quote_repair:",
            "        repairs.list_estimates: [Access.public]\n        repairs.quote_repair:",
        ),
        (
            "domains/repairs/translations/en_gb.jadpo",
            "    bicycle_kind: {",
            "    see_estimates: \"Estimates\" {\n        fields: {\n            ridden: \"Hours ridden\"\n        }\n        find: \"Find\"\n        each: \"{bicycle}\"\n        none: \"Nothing fits.\"\n    }\n    show_estimate: \"{bicycle}\" {\n        show: {\n            bicycle: \"Bicycle\"\n        }\n        actions: {\n            finish: \"It's mended\"\n        }\n    }\n    bicycle_kind: {",
        ),
    ] {
        let path = root.join(path);
        let text = std::fs::read_to_string(&path).expect("the file");
        std::fs::write(&path, text.replacen(was, is, 1)).expect("written");
    }
    let done = jadpo(&root, &["check"]);
    assert_eq!(done.code, 0, "{}", output(&done));

    let served = Served::new(&root, None);
    let one = format!("/estimates/{REPAIR}");
    assert_eq!(served.send("GET", "/estimates", "").status, 200);
    assert_eq!(served.send("GET", &one, "").status, 200);
    assert_eq!(served.reports(), Vec::<Value>::new());
    let searched = served.send("GET", "/estimates?ridden=48213", "");
    assert_eq!(searched.status, 500);
    let pressed = served.send("POST", &one, "_press=.finish&_key=typed-key-0004");
    assert_eq!(pressed.status, 500);

    let text = log_text(&served.host.logged());
    says_nothing_private(&text);
    let reports = served.reports();
    let said: Vec<Value> = reports
        .iter()
        .map(|report| {
            let page = &report["page"];
            json!([page["name"], page["did"], page["stage"], page["button"]])
        })
        .collect();
    assert_eq!(
        json!(said),
        json!([
            ["SeeEstimates", "opened", null, null],
            ["ShowEstimate", "pressed", null, "finish"],
        ])
    );
    std::fs::write(root.join("production.log"), &text).expect("the log");
    for report in &reports {
        let id = report["request_id"].as_str().expect("an id");
        let done = jadpo(&root, &["replay", "production.log", "--request", id]);
        assert_eq!(done.code, 0, "{}", output(&done));
        let name = report["page"]["name"].as_str().expect("a name");
        assert!(done.stdout.contains(name), "{}", output(&done));
    }
}

/// What times a repair from a component of the app's own (chunk PG8). None
/// of its names is asked for by a form or a button.
const TIMED: &[(&str, &str)] = &[
    (
        "domains/repairs/types/time_taken.jadpo",
        "/// How long the work took.\ntype TimeTaken = Input {\n    minutes: Int\n    done_on: CalendarDate\n    said: Text\n}\n",
    ),
    (
        "domains/repairs/actions/time_repair.jadpo",
        "use repairs/entities { Repair, RepairNotFound }\nuse repairs/types { TimeTaken }\n\n/// Says how long it took.\naction time_repair(repair_id: Repair.id, input: TimeTaken) fails RepairNotFound {\n    var repair: Repair = attempt Repair.get(repair_id)\n    var parts: Int = input.minutes * 1000000000000000\n    Repair.update(repair) {\n        set: {\n            wheels: parts\n        }\n    }\n}\n",
    ),
    (
        "domains/repairs/routes/api_times.jadpo",
        "use repairs/actions { time_repair }\nuse repairs/entities { Repair }\nuse repairs/types { TimeTaken }\n\n/// Times.\nroutes ApiTimes {\n    prefix: /api/times\n\n    /// Says how long one took.\n    POST /{repair_id: Repair.id} {\n        authentication: RouteAuthentication.none\n        input: TimeTaken\n        status: SuccessStatus.no_content\n        run: time_repair(repair_id, input)\n    }\n}\n",
    ),
    (
        "domains/repairs/components/stopwatch.jadpo",
        "use repairs/types { RepairView }\n\n/// Times the work.\ncomponent Stopwatch {\n    takes: RepairView\n    calls: {\n        stop: [minutes, done_on, said]\n    }\n}\n",
    ),
    (
        "domains/repairs/components/stopwatch.html",
        "<button type=\"button\">{{ data.bicycle }}</button>\n",
    ),
    (
        "domains/repairs/components/stopwatch.js",
        "function start(el, { call }) {\n  el.onclick = () => call.stop({ minutes: 1, done_on: '2026-01-01', said: '' });\n}\n",
    ),
    (
        "domains/repairs/pages/time_work.jadpo",
        "use repairs/components { Stopwatch }\n\n/// Times one repair.\npage TimeWork {\n    path: /times/{repair_id}\n    load: GET /api/repairs/{repair_id}\n    component: Stopwatch {\n        calls: {\n            stop: POST /api/times/{repair_id}\n        }\n    }\n}\n",
    ),
];

/// The workshop with a page that times a repair in a component.
fn timed() -> (tempdir::Dir, PathBuf) {
    let (dir, root) = project();
    for (path, text) in TIMED {
        write(&root, path, text);
    }
    for (path, was, is) in [
        (
            "policy.jadpo",
            "        repairs.quote_repair:",
            "        repairs.time_repair: [Access.public]\n        repairs.quote_repair:",
        ),
        (
            "domains/repairs/translations/en_gb.jadpo",
            "    bicycle_kind: {",
            "    time_work: \"Time it\"\n    bicycle_kind: {",
        ),
    ] {
        let path = root.join(path);
        let text = std::fs::read_to_string(&path).expect("the file");
        std::fs::write(&path, text.replacen(was, is, 1)).expect("written");
    }
    // It has a script, so what it is sent is kept for an hour.
    for args in [&["migrate", "new", "answers"][..], &["check"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}", output(&done));
    }
    (dir, root)
}

/// A component's call is said by its name, and none of what it sent is.
#[test]
fn a_component_s_call_is_reported_with_none_of_its_values() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = timed();
    let served = Served::new(&root, None);
    let one = format!("/times/{REPAIR}");
    assert_eq!(served.send("GET", &one, "").status, 200);
    // `{"minutes":48213,"done_on":"1987-06-05","said":"Zebedee whistles"}`
    let sent = "_call=stop&_key=typed-key-0005&_sent=%7B%22minutes%22%3A48213%2C%22done_on%22%3A%221987-06-05%22%2C%22said%22%3A%22Zebedee%20whistles%22%7D";
    let called = served.send("POST", &one, sent);
    assert_eq!(called.status, 500);
    // One the page doesn't list is named by nothing it was sent.
    let other = served.send("POST", &one, "_call=whistles&_sent=%7B%7D");
    assert_eq!(other.status, 400);

    let text = log_text(&served.host.logged());
    says_nothing_private(&text);
    let reports = served.reports();
    assert_eq!(reports.len(), 1, "{text}");
    let page = &reports[0]["page"];
    assert_eq!(
        json!([
            page["name"],
            page["did"],
            page["stage"],
            page["button"],
            page["answers"]
        ]),
        json!(["TimeWork", "called", null, "stop", []])
    );
    std::fs::write(root.join("production.log"), &text).expect("the log");
    let id = reports[0]["request_id"].as_str().expect("an id");
    let done = jadpo(&root, &["replay", "production.log", "--request", id]);
    assert_eq!(done.code, 0, "{}", output(&done));
    assert!(done.stdout.contains("TimeWork"), "{}", output(&done));
}

/// The header `name` of `response`.
fn header<'r>(response: &'r Response, name: &str) -> &'r str {
    response.header(name).unwrap_or_else(|| panic!("no {name}"))
}

/// What the browser of the page at `path` says of a component that failed.
fn failed_component(path: &str, page: &str, script: &str) -> Value {
    json!({
        "what": "script",
        "page": page,
        "path": path,
        "name": "TypeError",
        "message": "Cannot read properties of undefined (reading 'Zebedee') minutes",
        "at": [[script, 3, 9]],
        "zone": "Europe/London",
        "language": "en-GB",
        "screen": [390, 844],
        "window": [390, 700],
        "steps": [
            [10, "click", "1/0 button"],
            [20, "typed", "1/2 input", "Penny 48213", "story"],
            [30, "ask", 1, "call", "stop", { "minutes": 48213, "said": "Zebedee whistles", "Farthing": 1 }],
            [40, "got", 1, "00000000-0000-4000-8000-00000000abcd"],
            [50, "key", "1/0 button", "Enter"],
            [60, "typed", "Penny", "x", "y"],
        ],
        "dropped": 0,
    })
}

/// A page's half of a report is logged once with what the server had sent
/// it, and nothing typed or personal is in either, or in the database
/// (chunk PG16).
#[test]
fn what_the_browser_saw_is_reported_with_what_it_was_sent() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = timed();
    let served = Served::new(&root, None);
    let one = format!("/times/{REPAIR}");
    let opened = served.send("GET", &one, "");
    assert_eq!(opened.status, 200);
    let sent = header(&opened, "jadpo-sent").to_string();
    let page = sent.split(' ').next().expect("an id").to_string();
    let html = String::from_utf8_lossy(&opened.body).into_owned();
    assert!(html.contains(&format!("data-sent=\"{sent}\"")), "{html}");
    // The same page asked for again is another answer of the open one.
    let mut again = request("GET", &one, "");
    again.headers.push(("jadpo-seen".into(), page.clone()));
    let again = served.ask(&again);
    let second = header(&again, "jadpo-sent")
        .split(' ')
        .next()
        .expect("an id")
        .to_string();
    assert_ne!(second, page);

    let at = html.find("/_jadpo/repairs-stopwatch-").expect("its script");
    let script = html[at..].split('"').next().expect("a path").to_string();
    let mut said = failed_component(&one, &page, &script);
    said["steps"][3][3] = second.clone().into();
    let report = |said: &Value| served.send("POST", "/_jadpo/report", &said.to_string());
    for _ in 0..12 {
        assert_eq!(report(&said).status, 202);
    }
    let logged = served.host.logged();
    let text = log_text(&logged);
    says_nothing_private(&text);
    // The open page's id would undo its stand-ins.
    assert!(!text.contains(&page), "{text}");
    let reports = served.reports();
    assert_eq!(reports.len(), 1, "{text}");
    let report_said = &reports[0];
    assert_eq!(
        json!([
            report_said["page"]["name"],
            report_said["page"]["did"],
            report_said["page"]["path"],
            report_said["page"]["error"]["name"],
            report_said["page"]["error"]["at"],
            report_said["browser"]["time_zone"],
            report_said["browser"]["screen"],
            report_said["sent_missing"],
        ]),
        json!([
            "TimeWork",
            "script_failed",
            one,
            "TypeError",
            [{ "script": "repairs.stopwatch", "line": 2, "column": 9 }],
            "Europe/London",
            [390, 844],
            false,
        ]),
        "{report_said:#}"
    );
    let message = report_said["page"]["error"]["message"]
        .as_str()
        .expect("words");
    assert!(
        message.starts_with("Cannot read properties of undefined (reading '"),
        "{message}"
    );
    assert!(message.ends_with("minutes"), "{message}");
    let steps = report_said["browser"]["steps"].as_array().expect("steps");
    let did: Vec<&str> = steps
        .iter()
        .filter_map(|step| step["did"].as_str())
        .collect();
    assert_eq!(did, ["click", "typed", "asked", "arrived", "key"]);
    assert_eq!(steps[2]["call"], "stop");
    assert!(steps[2]["values"].get("Farthing").is_none());
    assert_eq!(steps[3]["answer"], 1);
    let answers = report_said["sent"].as_array().expect("answers");
    assert_eq!(answers.len(), 2, "{answers:#?}");
    assert_eq!(answers[1]["same_as"], 0, "{answers:#?}");
    let route = &answers[0]["routes"][0];
    assert_eq!(route["route"], "GET /api/repairs/{repair_id}");
    assert_eq!(route["answer"]["id"], REPAIR);
    assert_eq!(route["answer"]["stage"], "booked");
    // Met again, it is only counted.
    let counted: Vec<&Value> = logged
        .iter()
        .filter(|event| event["event"] == "request.recorded_again")
        .collect();
    assert_eq!(counted.len(), 1);
    assert_eq!(counted[0]["times"], 10);

    // What is kept is hidden before it is written, and gone in an hour.
    let kept = served.read(
        "SELECT string_agg(coalesce(body, ''), ' ') || count(*)::text FROM jadpo_page_answers",
    );
    says_nothing_private(&kept);
    assert!(kept.contains(REPAIR) && kept.ends_with('2'), "{kept}");
}

/// A component whose button, on its second line, does `does`.
fn does(root: &Path, does: &str) {
    let script = format!(
        "function start(el, {{ call }}) {{\n  el.onclick = () => {{ {does} }};\n  el.ondblclick = () => call.stop({{ minutes: 1, done_on: '2026-01-01', said: '' }});\n}}\n"
    );
    write(root, "domains/repairs/components/stopwatch.js", &script);
}

/// A component that goes on saying what it said first.
const KEEPS: &str = "let first;\nfunction start(el, { call }) {\n  const button = el.querySelector('button');\n  first ??= button.textContent;\n  button.textContent = first;\n  el.onclick = () => call.stop({ minutes: 1, done_on: '2026-01-01', said: '' });\n}\n";

/// What the page at `path` logs of `said`, once each answer in `later` was
/// sent, so many milliseconds after the page was.
fn reported(root: &Path, later: &[i64], said: impl Fn(&str, &str, &[String]) -> Value) -> Value {
    let served = Served::new(root, None);
    let one = format!("/times/{REPAIR}");
    let opened = served.send("GET", &one, "");
    let html = String::from_utf8_lossy(&opened.body).into_owned();
    let page = header(&opened, "jadpo-sent")
        .split(' ')
        .next()
        .expect("an id")
        .to_string();
    served.sql("UPDATE repair SET bicycle = 'Tandem'");
    let ids: Vec<String> = later
        .iter()
        .map(|after| {
            served.host.set_now(NOW + after);
            let mut again = request("GET", &one, "");
            again.headers.push(("jadpo-seen".into(), page.clone()));
            let again = served.ask(&again);
            header(&again, "jadpo-sent")
                .split(' ')
                .next()
                .expect("an id")
                .to_string()
        })
        .collect();
    let at = html.find("/_jadpo/repairs-stopwatch-").expect("its script");
    let script = html[at..].split('"').next().expect("a path").to_string();
    let said = said(&page, &script, &ids);
    assert_eq!(
        served
            .send("POST", "/_jadpo/report", &said.to_string())
            .status,
        202
    );
    let mut reports = served.reports();
    assert_eq!(reports.len(), 1, "{reports:#?}");
    reports.remove(0)
}

/// What a browser reported happens again from its report alone, in a
/// browser here, and so does the test it is kept as, until the page is put
/// right (chunk PG17).
#[test]
fn what_a_browser_reported_happens_again_from_its_report() {
    if !jadpo_test::live() || jadpo_test::pages::installed().is_none() {
        return;
    }
    let (_dir, root) = timed();
    let one = format!("/times/{REPAIR}");
    let button = "0/1/0 button";
    let failed = |page: &str, script: &str, name: &str, zone: &str, steps: Value| {
        let mut said = failed_component(&one, page, script);
        said["name"] = name.into();
        said["zone"] = zone.into();
        said["at"] = json!([[script, 3, 1]]);
        said["steps"] = steps;
        said
    };
    let pressed = json!([[10, "click", button]]);
    // A component that fails, one that is wrong only where the day is
    // another, and an answer that comes after a newer one.
    let nothing = "el.querySelector('.minutes').textContent = '1';";
    let day = "if (new Date('2026-07-01T20:00:00Z').getDate() !== 1) throw new RangeError('day');";
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a [i64],
        Box<dyn Fn(&str, &str, &[String]) -> Value + 'a>,
    );
    let cases: [Case<'_>; 5] = [
        (
            nothing,
            "TypeError in repairs.stopwatch, line 2",
            &[],
            Box::new(|page, script, _| {
                failed(page, script, "TypeError", "Europe/London", pressed.clone())
            }),
        ),
        (
            day,
            "RangeError in repairs.stopwatch, line 2",
            &[],
            Box::new(|page, script, _| {
                failed(
                    page,
                    script,
                    "RangeError",
                    "Pacific/Auckland",
                    pressed.clone(),
                )
            }),
        ),
        (
            "",
            "it was given an older answer",
            &[5000, -9000],
            Box::new(|page, _, ids| {
                let mut said = failed_component(&one, page, "");
                said["what"] = "order".into();
                said["name"] = "".into();
                said["message"] = "".into();
                said["at"] = json!([]);
                said["steps"] = json!([
                    [10, "ask", 1, "refresh"],
                    [20, "got", 1, ids[0]],
                    [30, "ask", 2, "refresh"],
                    [40, "got", 2, ids[1]],
                ]);
                said
            }),
        ),
        (
            "",
            "it was given an answer that was out of date",
            &[1500, 5000],
            Box::new(|page, _, ids| {
                let mut said = failed_component(&one, page, "");
                said["what"] = "stale".into();
                said["name"] = Value::Null;
                said["at"] = json!([]);
                // The page is asked for again, and given what it had.
                said["steps"] = json!([
                    [10, "ask", 1, "refresh"],
                    [20, "got", 1, page],
                    [30, "ask", 2, "check"],
                    [40, "got", 2, ids[0]],
                    [50, "ask", 3, "check"],
                    [60, "got", 3, ids[1]],
                ]);
                said
            }),
        ),
        (
            KEEPS,
            "repairs.stopwatch still shows what it did before",
            &[1500],
            Box::new(|page, _, ids| {
                let mut said = failed_component(&one, page, "");
                said["what"] = "old".into();
                said["name"] = Value::Null;
                said["at"] = json!([]);
                said["on"] = json!(["0/1 div", "repairs.stopwatch"]);
                said["steps"] = json!([[10, "ask", 1, "refresh"], [20, "got", 1, ids[0]]]);
                said
            }),
        ),
    ];
    for (script, what, later, said) in &cases {
        if *script == KEEPS {
            write(&root, "domains/repairs/components/stopwatch.js", KEEPS);
        } else {
            does(&root, script);
        }
        let event = reported(&root, later, said);
        std::fs::write(root.join("production.log"), event.to_string()).expect("the log");
        let done = jadpo(&root, &["replay", "production.log"]);
        println!("{}", output(&done));
        assert_eq!(done.code, 0, "{event:#}");
        assert!(done.stdout.contains(what), "{}", output(&done));
        assert!(done.stdout.contains("the page went wrong the same way"));
        // What the server sent can't be put right on the page.
        let old = what.contains("answer");
        let kept = jadpo(&root, &["test", "new", "--from-event", "production.log"]);
        assert_eq!(kept.code != 0, old, "{}", output(&kept));
        assert_eq!(output(&kept).contains("was only sent an old answer"), old);
    }
    // The script is right now, so none of the faults it had is there.
    does(&root, "");
    let run = || jadpo(&root, &["test", "tests/pages"]);
    let done = run();
    println!("{}", output(&done));
    assert_eq!(done.code, 0, "{}", output(&done));
    assert!(done.stdout.contains("3 passed"), "{}", output(&done));
    does(&root, day);
    let done = run();
    println!("{}", output(&done));
    assert_eq!(done.code, 1, "{}", output(&done));
    assert!(done.stdout.contains("test.page_replay_failed"));
    assert!(
        done.stdout
            .contains("goes wrong again: RangeError in repairs.stopwatch, line 2")
    );
    assert!(done.stdout.contains("2 passed"), "{}", output(&done));
    // A page that no longer has what was pressed can't show it is right.
    write(
        &root,
        "domains/repairs/components/stopwatch.html",
        "<p>{{ data.bicycle }}</p>\n",
    );
    let done = run();
    println!("{}", output(&done));
    assert_eq!(done.code, 1, "{}", output(&done));
    assert!(
        done.stdout.contains("can't be followed to the end"),
        "{}",
        output(&done)
    );
}

/// Only the app's own page can send one, of a bounded size and number, and
/// one that names nothing the app has says nothing (chunk PG16).
#[test]
fn a_browser_s_report_is_data_from_outside() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = timed();
    let served = Served::new(&root, None);
    let one = format!("/times/{REPAIR}");
    let opened = served.send("GET", &one, "");
    let html = String::from_utf8_lossy(&opened.body).into_owned();
    let at = html.find("/_jadpo/repairs-stopwatch-").expect("its script");
    let script = html[at..].split('"').next().expect("a path").to_string();
    // Of a page the server knows nothing of.
    let page = "00000000-0000-4000-8000-00000000ffff";
    let good = failed_component(&one, page, &script);

    let mut elsewhere = request("POST", "/_jadpo/report", &good.to_string());
    for (name, value) in &mut elsewhere.headers {
        if name == "origin" {
            *value = "https://elsewhere.test".into();
        }
    }
    assert_eq!(served.ask(&elsewhere).status, 403);
    let long = format!("{{\"path\":\"{}\"}}", "x".repeat(65 * 1024));
    assert_eq!(served.send("POST", "/_jadpo/report", &long).status, 413);
    assert_eq!(served.send("POST", "/_jadpo/report", "Zebedee").status, 400);
    for (name, value) in [
        ("at", json!([["chrome-extension://abc/x.js", 1, 1]])),
        ("at", json!([])),
        ("path", json!("/nowhere")),
        ("path", json!("/repairs-zelda.quux")),
        ("what", json!("whistles")),
        ("page", json!("Penny")),
        ("page", json!({ "a": [1, 2] })),
    ] {
        let mut said = good.clone();
        said[name] = value;
        assert_eq!(
            served
                .send("POST", "/_jadpo/report", &said.to_string())
                .status,
            202
        );
    }
    assert_eq!(served.reports(), Vec::<Value>::new());
    // Every member may be anything.
    let mut odd = good.clone();
    for name in [
        "name", "message", "zone", "language", "screen", "window", "steps", "dropped",
    ] {
        odd[name] = json!({ "Zebedee": ["Penny", 48213] });
    }
    assert_eq!(
        served
            .send("POST", "/_jadpo/report", &odd.to_string())
            .status,
        202
    );
    let reports = served.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["sent_missing"], true, "{reports:#?}");
    says_nothing_private(&log_text(&served.host.logged()));

    // Turned off, a page is told no id, and nothing is kept or logged.
    let off = Served::new(&root, Some("false"));
    let opened = off.send("GET", &one, "");
    assert!(opened.header("jadpo-sent").is_none());
    assert_eq!(
        off.send("POST", "/_jadpo/report", &good.to_string()).status,
        202
    );
    assert_eq!(off.reports(), Vec::<Value>::new());
    assert_eq!(
        off.read("SELECT count(*)::text FROM jadpo_page_answers"),
        "0"
    );
}

/// Replays each of `reports`, in the log `text`, on the workshop at
/// `root`: the same result, and another once its action is mended.
pub(crate) fn replays_each(root: &Path, reports: &[Value], text: &str) {
    std::fs::write(root.join("production.log"), text).expect("the log");
    let before = sources(root);
    let replayed = |id: &str| {
        let done = jadpo(
            root,
            &["replay", "production.log", "--request", id, "--json"],
        );
        let document: Value = serde_json::from_str(&done.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", output(&done)));
        (done, document)
    };
    let id = |report: &Value| report["request_id"].as_str().expect("an id").to_string();
    for report in reports {
        let (done, document) = replayed(&id(report));
        let data = &document["data"];
        assert_eq!(data["same"], true, "{report:#}\n{}", output(&done));
        assert_eq!(done.code, 0, "{}", output(&done));
        assert_eq!(data["page"]["name"], "FollowRepair", "{data}");
        assert_eq!(data["page"]["did"], report["page"]["did"], "{data}");
        assert_eq!(
            data["page"]["calls"].as_array().map(Vec::len),
            report["page"]["calls"].as_array().map(Vec::len),
            "{data}"
        );
    }
    let screen = jadpo(
        root,
        &["replay", "production.log", "--request", &id(&reports[2])],
    );
    for said in [
        "FollowRepair",
        "quote",
        "POST /api/repairs/{repair_id}/quote",
        "500 internal_fault",
        "the same status, code and path",
    ] {
        assert!(screen.stdout.contains(said), "{said}: {}", output(&screen));
    }
    assert_eq!(sources(root), before, "nothing was written");
    // Mended, each one differs.
    let mended = [
        (SHOW, "4000000000000000000"),
        (BOOK, "1000000000000000"),
        (QUOTE, "1000000000000000"),
        (FINISH, "5000000000000000000"),
    ];
    for ((path, sum), report) in mended.iter().zip(reports) {
        let path = root.join(path);
        let was = std::fs::read_to_string(&path).expect("the action");
        std::fs::write(&path, was.replace(&format!(" * {sum}"), " * 2")).expect("mended");
        let (done, document) = replayed(&id(report));
        assert_eq!(done.code, 1, "{}", output(&done));
        assert_eq!(document["data"]["same"], false, "{}", output(&done));
        std::fs::write(&path, was).expect("as it was");
    }
}

/// The project's own files, by path.
fn sources(root: &Path) -> Vec<(PathBuf, String)> {
    fn at(folder: &Path, out: &mut Vec<(PathBuf, String)>) {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                at(&path, out);
            } else {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                out.push((path, text));
            }
        }
    }
    let mut out = Vec::new();
    at(&root.join("domains"), &mut out);
    out.sort();
    out
}

#[test]
fn an_ordinary_refusal_is_reported_only_when_asked_for() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let refused = QUOTED.replace("48213", "7");
    let path = format!("/repairs/{REPAIR}");
    let served = Served::new(&root, None);
    assert_eq!(served.send("POST", &path, &refused).status, 409);
    assert_eq!(served.reports(), Vec::<Value>::new());

    let served = Served::new(&root, Some("true"));
    assert_eq!(served.send("POST", &path, &refused).status, 409);
    // What an answer that can't be taken says isn't the app's refusal.
    let wrong = QUOTED.replace("48213", "0");
    assert_eq!(served.send("POST", &path, &wrong).status, 422);
    let reports = served.reports();
    assert_eq!(reports.len(), 1, "{reports:#?}");
    assert_eq!(reports[0]["code"], "work_refused");
    says_nothing_private(&log_text(&served.host.logged()));
    let text = log_text(&served.host.logged());
    std::fs::write(root.join("production.log"), text).expect("the log");
    let done = jadpo(&root, &["replay", "production.log"]);
    assert_eq!(done.code, 0, "{}", output(&done));
}

#[test]
fn false_turns_a_page_s_reports_off_and_an_api_s_request_needs_true() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, Some("false"));
    for (method, path, body) in going_wrong() {
        assert_eq!(served.send(method, &path, body).status, 500);
    }
    assert_eq!(served.reports(), Vec::<Value>::new());

    let served = Served::new(&root, None);
    let answered = served.send("GET", &format!("/api/repairs/{TRICYCLE}"), "");
    assert_eq!(answered.status, 500);
    assert_eq!(served.reports(), Vec::<Value>::new());
}

/// A page none of whose routes went wrong, and which can't be drawn: its
/// plan names a field for the stage that its route doesn't answer with.
#[test]
fn a_page_that_cant_be_drawn_says_what_it_did_and_that_nothing_replays_it() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, None);
    let app = served.program.app();
    let mut table = app.table.clone();
    table.pages[0].stage = Some("nowhere".to_string());
    let app = App {
        table: &table,
        ..app
    };
    let answered = served.send_to(&app, "GET", &format!("/repairs/{REPAIR}"), "");
    assert_eq!(answered.status, 500);
    // Whose bug it is, for the fault's own event.
    let fault = answered.fault.as_deref().expect("a fault");
    assert!(fault.kind.is_jadpo_bug(), "{fault:?}");
    let reports = served.reports();
    assert_eq!(reports.len(), 1, "{reports:#?}");
    let page = &reports[0]["page"];
    assert_eq!(page["replays"], Value::Null, "{page}");
    assert_eq!(page["calls"][0]["status"], 200, "{page}");
    let text = log_text(&served.host.logged());
    says_nothing_private(&text);
    std::fs::write(root.join("production.log"), text).expect("the log");
    let done = jadpo(&root, &["replay", "production.log"]);
    assert_eq!(done.code, 2, "{}", output(&done));
    let shown = output(&done);
    for said in [
        "This page's request can't be replayed",
        "FollowRepair, opened",
        "GET /api/repairs/{repair_id}  200",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
}

/// What was typed is hidden wherever the request met it again: in what its
/// route read, in the record it was saved to and read back from, and as
/// the same stand-in, on the same side of its limits.
#[test]
fn what_was_typed_is_hidden_in_the_record_it_was_saved_to() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, None);
    let read_back = "UPDATE repair SET hours = 48213, budget = 2718.28, bought_on = '1987-06-05'";
    served.sql(read_back);
    let path = format!("/repairs/{REPAIR}");
    assert_eq!(served.send("POST", &path, QUOTED).status, 500);
    assert_eq!(served.send("POST", "/repairs", BOOKED).status, 500);
    let reports = served.reports();
    let field = |record: &Value, name: &str| {
        record["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .find(|field| field[0] == name)
            .map(|field| field[1].clone())
            .expect("the field")
    };
    let answer = |report: &Value, name: &str| {
        report["page"]["answers"]
            .as_array()
            .expect("answers")
            .iter()
            .find(|answer| answer["name"] == name)
            .cloned()
            .expect("the answer")
    };
    let quoted = &reports[0];
    let typed = answer(quoted, "hours")["value"]
        .as_str()
        .and_then(|text| text.parse::<i64>().ok())
        .expect("a number");
    assert_ne!(typed, 48213);
    assert_eq!(typed.to_string().len(), 5);
    let recording = &quoted["recording"];
    assert_eq!(field(&recording["input"], "hours"), typed);
    assert_eq!(field(&recording["records"][0]["record"], "hours"), typed);
    // The app's own number stays.
    assert_eq!(field(&recording["records"][0]["record"], "wheels"), 2);
    // The record the form made isn't one the replay starts with.
    let booked = &reports[1];
    assert_eq!(booked["recording"]["records"], json!([]), "{booked:#}");
    assert_eq!(answer(booked, "kind")["value"], "folding");
    assert_eq!(
        answer(booked, "bought_on")["notes"],
        json!(["before_today"])
    );
    assert_eq!(
        answer(booked, "email"),
        json!({ "name": "email", "personal": true })
    );
    let story = answer(booked, "story");
    let story = story["value"].as_str().expect("a stand-in");
    assert_eq!(story.len(), "It quietly, oddly\nsqueaks 5 times".len());
    assert_eq!(story.find(", "), Some(10), "{story}");
}

/// A number and a date typed on one visit and saved are hidden when a later
/// visit meets them, typing nothing.
#[test]
fn what_was_typed_on_an_earlier_visit_is_hidden() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, None);
    let booked = served.send("POST", "/repairs", &BOOKED.replace("48213", "8321"));
    assert_eq!(booked.status, 303);
    let path = booked.header("location").expect("the repair").to_string();
    assert_eq!(served.reports(), Vec::<Value>::new());
    // Its third wheel is found later.
    served.sql("UPDATE repair SET wheels = 3 WHERE hours = 8321");
    assert_eq!(served.send("GET", &path, "").status, 500);
    let reports = served.reports();
    assert_eq!(reports.len(), 1, "{reports:#?}");
    let text = log_text(&served.host.logged());
    says_nothing_private(&text);
    let fields = reports[0]["recording"]["records"][0]["record"]["fields"]
        .as_array()
        .expect("fields")
        .clone();
    let field = |name: &str| {
        let field = fields.iter().find(|field| field[0] == name);
        field.expect("the field")[1].clone()
    };
    let hours = field("hours").as_i64().expect("a number");
    assert_ne!(hours, 8321);
    assert_eq!(hours.to_string().len(), 4);
    assert_ne!(field("budget"), json!({ "decimal": "2718.28" }));
    assert!(field("bought_on")["date"].is_i64(), "{fields:?}");
    // One no page asks for is the app's own.
    assert_eq!(field("wheels"), 3);
    std::fs::write(root.join("production.log"), text).expect("the log");
    let done = jadpo(&root, &["replay", "production.log"]);
    assert_eq!(done.code, 0, "{}", output(&done));
}

/// A button whose route changes a record by its `id` alone costs a press
/// that goes well nothing: the record is read once it has gone wrong, for
/// the first report of it, and is as it was before the press.
#[test]
fn a_record_changed_without_being_read_is_read_only_for_a_report() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let path = format!("/repairs/{REPAIR}");
    let pressed = |variable: Option<&str>| {
        let served = Served::new(&root, variable);
        served.sql("UPDATE repair SET wheels = 1");
        let (answered, sent) = served.told("POST", &path, FINISHED);
        assert_eq!(answered.status, 303);
        assert_eq!(served.reports(), Vec::<Value>::new());
        sent
    };
    let sent = pressed(None);
    assert!(
        sent.iter().any(|sql| sql.starts_with("UPDATE ")),
        "{sent:?}"
    );
    assert_eq!(sent, pressed(Some("false")));

    let served = Served::new(&root, None);
    let read_back = |sent: &[String]| sent.iter().filter(|sql| reads_back(sql)).count();
    let (answered, sent) = served.told("POST", &path, FINISHED);
    assert_eq!(answered.status, 500);
    assert_eq!(read_back(&sent), 1, "{sent:#?}");
    let (_, again) = served.told("POST", &path, FINISHED);
    assert_eq!(read_back(&again), 0, "{again:#?}");
    let reports = served.reports();
    let recording = &reports[0]["recording"];
    assert_eq!(recording["recordsDropped"], false, "{recording:#}");
    let record = recording["records"][0]["record"].to_string();
    assert!(record.contains("\"booked\""), "{record}");
    assert!(!record.contains("\"mended\""), "{record}");
}

/// One that can't be read back, or not in time, is said to be missing, and
/// whoever pressed the button is answered the same. The statement given up
/// on is stopped, so it holds no connection.
#[test]
fn a_record_that_cant_be_read_back_changes_no_answer() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let path = format!("/repairs/{REPAIR}");
    let answered = |read_back: ReadBack| {
        let served = Served::new(&root, None);
        served.host.store().read_back.set(read_back);
        served.host.set_timer(250, jadpo_test::host::Timer::Real);
        let answered = served.send("POST", &path, FINISHED);
        (answered, served)
    };
    let (read, _) = answered(ReadBack::Reads);
    // But for the key each page drawn gives its buttons.
    let drawn = |answered: &Response| {
        let html = String::from_utf8(answered.body.clone()).expect("a page");
        let mut parts = html.split("name=\"_key\" value=\"");
        let first = parts.next().unwrap_or_default().to_string();
        parts.fold(first, |html, part| {
            html + part.split_once('"').map_or(part, |(_, rest)| rest)
        })
    };
    for read_back in [ReadBack::Refuses, ReadBack::Stalls] {
        let began = std::time::Instant::now();
        let (unread, served) = answered(read_back);
        assert!(began.elapsed() < std::time::Duration::from_secs(30));
        assert_eq!(unread.status, read.status);
        assert_eq!(drawn(&unread), drawn(&read));
        let reports = served.reports();
        assert_eq!(reports.len(), 1, "{reports:#?}");
        let recording = &reports[0]["recording"];
        assert_eq!(recording["recordsDropped"], true, "{recording:#}");
        assert_eq!(recording["records"], json!([]), "{recording:#}");
        let text = log_text(&served.host.logged());
        std::fs::write(root.join("production.log"), text).expect("the log");
        let done = jadpo(&root, &["replay", "production.log"]);
        assert!(output(&done).contains("wasn't kept"), "{}", output(&done));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while served.stalled() {
            assert!(std::time::Instant::now() < until, "it still runs");
        }
    }
}

/// Several servers, or one started again, each log a fault once: a log of
/// them all holds one report of it.
#[test]
fn a_fault_logged_again_is_read_as_one_report() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let mut text = String::new();
    for _ in 0..2 {
        let served = Served::new(&root, None);
        let answered = served.send("GET", &format!("/repairs/{TRICYCLE}"), "");
        assert_eq!(answered.status, 500);
        text.push_str(&log_text(&served.host.logged()));
    }
    let logged: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let found = reports(&logged);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["fingerprint"], found[1]["fingerprint"]);
    std::fs::write(root.join("production.log"), text).expect("the log");
    let done = jadpo(&root, &["replay", "production.log"]);
    assert_eq!(done.code, 0, "{}", output(&done));
}

/// A log is anybody's text. Whatever a report says, the test written from
/// it holds one request to a route the app declares, and nothing else of
/// the report's is code.
#[test]
fn a_crafted_report_writes_and_runs_nothing_of_its_own() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root, None);
    let path = format!("/repairs/{REPAIR}");
    assert_eq!(served.send("POST", &path, QUOTED).status, 500);
    let report = served.reports().remove(0);
    let before = sources(&root);
    let evil = "x\n}\ntest \"evil\" {\n    assert 1 == 1\n}\n/// ";
    let replayed = |crafted: &Value| {
        std::fs::write(root.join("crafted.log"), format!("{crafted}\n")).expect("the log");
        let done = jadpo(&root, &["replay", "crafted.log", "--json"]);
        let shown = output(&done);
        assert!(!shown.contains("panicked"), "{shown}");
        // Nothing it wrote was read as source, whatever it answered; the
        // request's id is given back as the log has it, as data.
        let id = json!(crafted["request_id"]).to_string();
        let said = shown.replace(&id, "");
        assert!(!said.contains("test \\\"evil\\\""), "{shown}");
        let screen = output(&jadpo(&root, &["replay", "crafted.log"]));
        assert!(!screen.contains("\ntest \"evil\""), "{screen}");
        assert_eq!(sources(&root), before, "something was written");
        done
    };
    // Values that aren't what they say they are.
    let mut crafted = report.clone();
    crafted["request_id"] = json!(evil);
    crafted["page"]["name"] = json!(evil);
    crafted["page"]["button"] = json!(evil);
    crafted["code"] = json!(evil);
    let done = replayed(&crafted);
    assert_eq!(done.code, 0, "{}", output(&done));
    for wrong in [
        json!([{ "table": "repair", "record": { "record": evil, "fields": [], "omitted": [] } }]),
        json!([{ "table": "repair", "record": { "record": "Repair", "omitted": [], "fields": [
            ["id", { "uuid": REPAIR }],
            [evil, 1],
            ["budget", { "decimal": evil }],
            ["kind", { "variant": evil, "name": evil, "fields": [] }],
            ["stage", { "variant": "RepairStage", "name": evil, "fields": [] }],
        ] } }]),
    ] {
        let mut crafted = report.clone();
        crafted["recording"]["records"] = wrong;
        replayed(&crafted);
    }
    let mut crafted = report.clone();
    crafted["recording"]["calls"] = json!([
        { "operation": evil, "answer": 1 },
        { "operation": "couriers.book", "condition": evil },
    ]);
    replayed(&crafted);
    // A route the app doesn't declare, or none.
    for route in [evil, "POST /api/nowhere", "GET /repairs/{repair_id}"] {
        let mut crafted = report.clone();
        crafted["page"]["calls"][0]["route"] = json!(route);
        let done = replayed(&crafted);
        assert_eq!(done.code, 2, "{}", output(&done));
        assert!(output(&done).contains("is declared"), "{}", output(&done));
    }
    for replays in [json!(99), json!(-1), json!("0"), Value::Null] {
        let mut crafted = report.clone();
        crafted["page"]["replays"] = replays;
        let done = replayed(&crafted);
        assert_eq!(done.code, 2, "{}", output(&done));
    }
}

/// `jadpo dev` keeps a page's request, so a test is captured from it, and
/// each is there however often the fault is met.
#[test]
fn a_page_s_request_under_jadpo_dev_is_captured_as_a_test() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database("page_reports_dev")
        .expect("a database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    super::drawn_people::changed(&url, &repairs());
    let dev = super::http::Dev::start_on(&root, &url);
    let path = format!("/repairs/{REPAIR}");
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("origin", "http://localhost"),
    ];
    for body in [FINISHED, QUOTED] {
        assert_eq!(dev.send("POST", &path, &headers, body).status, 500);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let kept = loop {
        let text = std::fs::read_to_string(root.join("build/dev/requests.jsonl"));
        let kept: Vec<Value> = text
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if kept.len() == 2 {
            break kept;
        }
        assert!(std::time::Instant::now() < until, "{kept:#?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    drop(dev);
    for (document, route) in kept.iter().zip([
        "POST /api/repairs/{repair_id}/finish",
        "POST /api/repairs/{repair_id}/quote",
    ]) {
        assert_eq!(document["page"]["did"], "pressed", "{document:#}");
        let id = document["requestId"].as_str().expect("an id");
        let done = jadpo(&root, &["test", "new", "--from", id, "--json"]);
        assert_eq!(done.code, 0, "{}", output(&done));
        let written: Value = serde_json::from_str(&done.stdout).expect("JSON");
        assert_eq!(written["data"]["route"], route, "{written:#}");
        // The repair as it was before it was finished, or quoted.
        assert_eq!(
            written["data"]["fixtures"].as_array().map(Vec::len),
            Some(1),
            "{written:#}"
        );
        let name = written["data"]["test"].as_str().expect("its name");
        let ran = jadpo(&root, &["test", "--name", name]);
        assert!(output(&ran).contains("int_overflow"), "{}", output(&ran));
    }
}

/// Each of `events`, a page's `operation.failed`, names the route that
/// went wrong and its report's fingerprint, and both `jadpo incident` and
/// `jadpo test new --from-event` read it by that route.
pub(crate) fn events_name_the_route(root: &Path, events: &[Value], reports: &[Value]) {
    for report in reports {
        let event = events
            .iter()
            .find(|event| event["request_id"] == report["request_id"])
            .unwrap_or_else(|| panic!("no event for {report:#}: {events:#?}"));
        assert_eq!(event["fingerprint"], report["fingerprint"], "{event:#}");
        assert_eq!(event["route"], report["route"], "{event:#}");
        let called = report["page"]["calls"][0]["route"].clone();
        assert_eq!(event["called"], called, "{event:#}");
        let stack = event["stack"].as_array().expect("a stack");
        assert!(
            stack
                .last()
                .and_then(Value::as_str)
                .is_some_and(|frame| frame
                    .ends_with(&format!("route {}", called.as_str().expect("a route")))),
            "{event:#}"
        );
        std::fs::write(root.join("event.json"), event.to_string()).expect("the event");
        let done = jadpo(root, &["incident", "event.json", "--json"]);
        let shown = output(&done);
        assert!(shown.contains(called.as_str().expect("a route")), "{shown}");
        assert!(
            shown.contains(report["route"].as_str().expect("the page")),
            "{shown}"
        );
    }
    // Every repeat is counted by its own event.
    let first = &reports[0]["fingerprint"];
    let repeats = events
        .iter()
        .filter(|event| event["fingerprint"] == *first)
        .count();
    assert!(repeats > 1, "{events:#?}");
}

/// Writes a test from `event`, in a project of its own.
pub(crate) fn captured_from_event(event: &Value) {
    let (_dir, root) = project();
    std::fs::write(root.join("event.json"), event.to_string()).expect("the event");
    let done = jadpo(
        &root,
        &["test", "new", "--from-event", "event.json", "--json"],
    );
    let written: Value = serde_json::from_str(&done.stdout).expect("JSON");
    assert_eq!(
        written["data"]["route"],
        event["called"],
        "{}",
        output(&done)
    );
}
