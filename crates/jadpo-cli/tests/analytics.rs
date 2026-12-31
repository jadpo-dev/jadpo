//! Analytics of the app itself (area 16, "Analytics"; chunks AN1 to AN5):
//! the workshop of `page_reports.rs`, with `analytics: true` and nothing
//! else, against live PostgreSQL. What it answered is recorded after it
//! answered, visits read in order with and without a script, nothing typed
//! or stored is kept, and `jadpo analytics` alone shows a planted fault.
//!
//! The same store is held to its rules in memory, on PostgreSQL and on D1.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use jadpo_host_native::{Postgres, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::analytics::{InDatabase, conformance, write_now};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, SqlValue};
use jadpo_test::host::Harness;
use serde_json::{Value, json};

use super::http::{tempdir, write};
use super::page_reports::{BOOKED, FILES, FINISHED, PRIVATE, REPAIR, repairs};
use super::support::cli::Jadpo;

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;
const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile/15E148";
/// Eight hours' ride and two wheels: a booking that goes well.
const FINE: &str = "&hours=8&";

fn jadpo(root: &Path, args: &[&str]) -> jadpo_cli::Output {
    Jadpo::default()
        .dated_at(NOW / 1000 + 60)
        .test_database()
        .run(root, args)
}

/// The workshop, whose `application { }` says `said` first.
fn project(said: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("analytics");
    let root = dir.path().to_path_buf();
    for (path, text) in FILES {
        let text = text.replace("application {\n", &format!("application {{\n{said}"));
        write(&root, path, &text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

struct Served {
    runtime: Runtime,
    program: Program,
    host: Harness<Postgres>,
    worker: Worker,
    url: String,
    _databases: jadpo_test::database::TestDatabases,
    _copy: jadpo_test::database::Copy,
}

impl Served {
    /// The workshop with its repairs.
    fn new(root: &Path, variables: &[(&str, &str)]) -> Served {
        let served = Served::start(root, variables);
        served.rows(&repairs());
        served
    }

    fn start(root: &Path, variables: &[(&str, &str)]) -> Served {
        let loaded = jadpo_db::load(root);
        let steps = jadpo_check::data::migrations::store_steps(
            jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
        );
        let databases = jadpo_test::database::TestDatabases::new(steps, false);
        let copy = databases.acquire().expect("a test database");
        let (_, url) = copy.stores.get("main").expect("main").clone();
        let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
        let mut host = Harness::postgres(&url).at(NOW).random_from(7);
        for (name, value) in variables {
            host = host.variable(name, value);
        }
        Served {
            runtime: Runtime::new().expect("a runtime"),
            program: Program::new(prepared),
            host,
            worker: Worker::default(),
            url,
            _databases: databases,
            _copy: copy,
        }
    }

    fn rows(&self, sql: &str) -> Vec<Vec<SqlValue>> {
        self.runtime
            .block_on(self.host.store().query_once(sql, &[]))
            .expect("it ran")
    }

    /// The one text `sql` answers.
    fn read(&self, sql: &str) -> String {
        match self.rows(sql).first().and_then(|row| row.first()) {
            Some(SqlValue::Text(text)) => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn answer(&self, request: &Request) -> Response {
        let app = self.program.app();
        let (program, host) = (&self.program, &self.host);
        self.runtime
            .block_on(serve_request(&app, program, host, &self.worker, request))
    }

    fn written(&self) {
        self.runtime.block_on(write_now(&self.program, &self.host));
    }

    /// Each event kept, in order, as JSON.
    fn events(&self) -> Vec<Value> {
        self.written();
        let events = self.read(
            "SELECT coalesce(json_agg(e ORDER BY at, kind = 'route' DESC, name, step), '[]')::text FROM jadpo_analytics_events e",
        );
        serde_json::from_str(&events).expect("events")
    }

    /// What `jadpo analytics` says with `args`, as data.
    fn command(&self, root: &Path, args: &[&str]) -> Value {
        self.written();
        let mut all = vec!["analytics"];
        all.extend(args);
        all.extend(["--url", &self.url, "--json"]);
        let done = jadpo(root, &all);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
        let said: Value = serde_json::from_str(&done.stdout).expect("JSON");
        said["data"].clone()
    }

    fn screen(&self, root: &Path, args: &[&str]) -> String {
        self.written();
        let mut all = vec!["analytics"];
        all.extend(args);
        all.extend(["--url", &self.url]);
        let done = jadpo(root, &all);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
        done.stdout
    }
}

/// A browser's request, from the address ending in `who`.
fn browser(who: u8, method: &str, path: &str, body: &str) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        headers: [
            ("host", "spokes.test"),
            ("origin", "http://spokes.test"),
            ("content-type", "application/x-www-form-urlencoded"),
            ("user-agent", PHONE),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec(),
        body: body.as_bytes().to_vec(),
        address: Some(format!("10.0.0.{who}")),
        ..Request::default()
    }
}

fn with(mut request: Request, name: &str, value: &str) -> Request {
    request.headers.retain(|(held, _)| held != name);
    request.headers.push((name.to_string(), value.to_string()));
    request
}

fn api(who: u8, method: &str, path: &str, body: &str) -> Request {
    with(
        browser(who, method, path, body),
        "content-type",
        "application/json",
    )
}

/// What `event` says happened, without when or whose it was.
fn told(event: &Value) -> Value {
    json!([
        event["kind"],
        event["name"],
        event["step"],
        event["status"],
        event["code"],
        event["filled"]
    ])
}

/// The booking that goes well, on its way through the form.
fn books(served: &Served, who: u8) -> Vec<u16> {
    let send = BOOKED.replace("&hours=48213&", FINE);
    let first = send
        .replace("_step=_check", "_step=bicycle")
        .replace("_go=send", "_go=next");
    let second = first.replace("_step=bicycle", "_step=you");
    [
        browser(who, "GET", "/repairs", ""),
        browser(who, "POST", "/repairs", &first),
        browser(who, "POST", "/repairs", &second),
        browser(who, "POST", "/repairs", &send),
    ]
    .iter()
    .map(|request| served.answer(request).status)
    .collect()
}

#[test]
fn a_visit_reads_in_order_and_keeps_nothing_anyone_typed() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("    analytics: true\n");
    let served = Served::new(&root, &[]);
    assert_eq!(books(&served, 1), [200, 200, 200, 303]);
    let pressed = browser(1, "POST", &format!("/repairs/{REPAIR}"), FINISHED);
    served.answer(&pressed);
    let sent = r#"{"bicycle":"Zebedee","kind":"road","hours":6,"budget":"2718.28","bought_on":"1987-06-05","email":"zelda.quux@example.com"}"#;
    assert_eq!(
        served.answer(&api(1, "POST", "/api/repairs", sent)).status,
        200
    );
    served.answer(&browser(1, "GET", "/nowhere/zelda.quux", ""));
    served.answer(&browser(1, "GET", "/health", ""));

    let events = served.events();
    let reached = |step: &str, status: u16| json!(["step", "FollowRepair", step, status, "", ""]);
    let all = "bicycle,bought_on,budget,email,hours,kind";
    let with_story = format!("{all},story");
    let mut expected = vec![
        reached("bicycle", 200),
        reached("you", 200),
        reached("check", 200),
        json!(["route", "POST /api/repairs", "", 200, "", with_story]),
        reached("finished", 303),
        json!(["route", "POST /api/repairs", "", 200, "", all]),
    ];
    let said: Vec<Value> = events.iter().map(told).collect();
    for each in &expected {
        assert!(said.contains(each), "{each} isn't in {said:#?}");
    }
    expected.clear();
    let press = said.iter().find(|each| each[0] == "press");
    let press = press.expect("the button that was pressed");
    assert_eq!(press[2], "finish");
    // Nothing nobody declares is a name.
    assert!(
        said.iter()
            .all(|each| !each.to_string().contains("nowhere"))
    );
    // One visit, whose code gives nothing back.
    let visit = events[0]["visit"].as_str().expect("a code");
    assert_eq!(visit.len(), 16);
    for event in &events {
        assert_eq!(event["visit"], visit);
        assert_eq!(event["client"], "phone");
        assert_eq!(event["release"], "dev");
    }

    // Nothing typed, held in a record or sent by the browser is in any table.
    let everything = served.read(
        "SELECT (SELECT json_agg(e) FROM jadpo_analytics_events e)::text || (SELECT json_agg(t) FROM jadpo_analytics_totals t)::text",
    );
    for private in PRIVATE {
        assert!(!everything.contains(private), "`{private}` was kept");
    }
    for private in ["10.0.0", "iPhone", REPAIR, "spokes.test", "typed-key"] {
        assert!(!everything.contains(private), "`{private}` was kept");
    }

    // The command shows the journey in its order, and the visit in its own.
    let data = served.command(&root, &[]);
    assert_eq!(data["visits"], 1, "{data:#}");
    let steps: Vec<&Value> = data["reached"]
        .as_array()
        .expect("steps")
        .iter()
        .filter(|line| line["kind"] == "step")
        .map(|line| &line["step"])
        .collect();
    assert_eq!(json!(steps), json!(["bicycle", "you", "check", "finished"]));
    let data = served.command(&root, &["visits"]);
    let visits = data["visits"].as_array().expect("visits");
    assert_eq!(visits.len(), 1);
    assert_eq!(
        visits[0]["events"].as_array().map(Vec::len),
        Some(events.len())
    );
}

#[test]
fn who_asks_not_to_be_followed_and_who_is_nobody_have_no_code() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("    analytics: true\n");
    let served = Served::new(&root, &[]);
    let open = || browser(1, "GET", "/repairs", "");
    for request in [
        with(open(), "sec-gpc", "1"),
        with(open(), "dnt", "1"),
        with(open(), "user-agent", "curl/8.7.1"),
        with(
            open(),
            "user-agent",
            "Mozilla/5.0 (compatible; Examplebot/2.1)",
        ),
    ] {
        served.answer(&request);
    }
    let events = served.events();
    assert_eq!(events.len(), 4, "{events:#?}");
    assert!(events.iter().all(|event| event["visit"] == ""));
    // A page's script looking whether it is right, or asking again for what
    // changed, is no visit.
    served.answer(&with(open(), "jadpo-check", "1"));
    assert_eq!(served.events().len(), 4);

    // The same browser is somebody else tomorrow, and today's key is gone.
    served.answer(&open());
    served.written();
    served.host.set_now(NOW + 86_400_000);
    served.answer(&open());
    let codes: std::collections::BTreeSet<String> = served
        .events()
        .iter()
        .filter_map(|event| event["visit"].as_str().map(str::to_string))
        .collect();
    assert_eq!(codes.len(), 3, "{codes:?}");
    assert_eq!(
        served.read("SELECT string_agg(coalesce(length(visit_key), 0)::text, ',' ORDER BY day) FROM jadpo_analytics_days"),
        "0,44"
    );
}

#[test]
fn an_app_without_the_line_or_a_deployment_that_says_false_keeps_nothing() {
    let (_dir, root) = project("");
    let loaded = jadpo_db::load(&root);
    let plan = jadpo_plan::Plan::build(&loaded.db, loaded.project);
    assert_eq!(plan.routes().analytics, None);
    let refused = jadpo(&root, &["analytics"]);
    assert_eq!(refused.code, 2);
    assert!(
        refused.stderr.contains("cli.analytics_arguments"),
        "{refused:?}"
    );
    let folder = std::fs::read_dir(root.join("database/migrations"))
        .expect("its migrations")
        .flatten()
        .find(|entry| entry.path().is_dir())
        .expect("the first")
        .path();
    let sql = std::fs::read_to_string(folder.join("postgres.sql")).expect("its SQL");
    assert!(sql.contains("CREATE TABLE"), "{sql}");
    assert!(!sql.contains("jadpo_analytics"));

    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("    analytics: true\n");
    let served = Served::new(&root, &[("JADPO_ANALYTICS", "false")]);
    served.answer(&browser(1, "GET", "/repairs", ""));
    assert!(served.events().is_empty());
    assert_eq!(served.command(&root, &[])["visits"], 0);
    assert!(served.screen(&root, &[]).contains("Nothing was counted"));
}

/// A shop with no page and no form, only an API.
const API_ONLY: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    analytics: true\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n}\n",
    ),
    (
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n",
    ),
    (
        "policy.jadpo",
        "use shop\n\npolicy {\n    actions: {\n        shop.place_order: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/shop/types/placed.jadpo",
        "/// An order that was placed.\ntype Placed = Output {\n    id: Uuid\n}\n",
    ),
    (
        "domains/shop/entities/order.jadpo",
        "/// An order.\nentity Order {\n    id: Uuid\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/shop/actions/place_order.jadpo",
        "use shop/entities { Order }\nuse shop/types { Placed }\n\n/// Places an order.\naction place_order() -> Placed {\n    var order: Order = Order.create {\n        set: {}\n    }\n    return Placed {\n        id: order.id\n    }\n}\n",
    ),
    (
        "domains/shop/routes/shop.jadpo",
        "use shop/actions { place_order }\nuse shop/types { Placed }\n\n/// The shop.\nroutes Shop {\n    prefix: /shop\n\n    /// Places an order.\n    POST /orders {\n        output: Placed\n        status: SuccessStatus.created\n        authentication: RouteAuthentication.none\n        run: place_order()\n    }\n}\n",
    ),
];

#[test]
fn an_app_with_no_page_is_counted_too() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("analytics-api");
    let root = dir.path();
    for (path, text) in API_ONLY {
        write(root, path, text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    let served = Served::start(root, &[]);
    let ordered = served.answer(&browser(1, "POST", "/shop/orders", ""));
    assert_eq!(ordered.status, 201, "{ordered:?}");
    let events = served.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        (&events[0]["kind"], &events[0]["status"]),
        (&json!("route"), &json!(201))
    );
}

#[test]
fn anything_but_true_or_false_is_refused() {
    let (_dir, root) = project("");
    let path = root.join("app.jadpo");
    let text = std::fs::read_to_string(&path).expect("app.jadpo");
    let text = text.replace("application {\n", "application {\n    analytics: \"yes\"\n");
    std::fs::write(&path, text).expect("written");
    let refused = jadpo(&root, &["check"]);
    assert_eq!(refused.code, 1);
    assert!(refused.stdout.contains("analytics.invalid"), "{refused:?}");
}

/// Someone given only `jadpo analytics` and the source finds the fault: from
/// one release on, finishing a repair is refused.
#[test]
fn a_planted_fault_is_seen_in_the_command_alone() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("    analytics: true\n");
    let served = Served::new(&root, &[]);
    for who in 1..=6 {
        assert_eq!(books(&served, who), [200, 200, 200, 303]);
        let quote = "_press=booked.quote&_key=typed-key-0002&hours=4&note=Zebedee+quietly";
        served.answer(&browser(who, "POST", &format!("/repairs/{REPAIR}"), quote));
    }
    let data = served.command(&root, &[]);
    let refused = &data["refused"][0];
    assert_eq!(refused["route"], "POST /api/repairs/{repair_id}/quote");
    assert_eq!(refused["code"], "work_refused");
    assert_eq!(
        (&refused["times"], &refused["visits"]),
        (&json!(6), &json!(6))
    );
    let screen = served.screen(&root, &[]);
    for said in [
        "work_refused",
        "100%",
        "jadpo analytics visits --code work_refused",
    ] {
        assert!(screen.contains(said), "`{said}` isn't in:\n{screen}");
    }
    let visits = served.command(&root, &["visits", "--code", "work_refused"]);
    assert_eq!(visits["visits"].as_array().map(Vec::len), Some(5));
    let by = served.command(&root, &["--by", "client"]);
    assert_eq!(by["refused"][0]["client"], "phone");
    for (args, rule) in [
        (&["analytics", "people"][..], "has no `people`"),
        (&["analytics", "--days", "0"], "is no number of days"),
        (&["analytics", "--by", "town"], "split by `town`"),
        (&["analytics", "--code", "x"], "chooses among visits"),
    ] {
        let refused = jadpo(&root, args);
        assert_ne!(refused.code, 0);
        assert!(refused.stderr.contains(rule), "{refused:?}");
    }
}

/// The totals are the events', after a restart and with two instances.
#[test]
fn two_instances_and_a_restart_count_everything_once() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("    analytics: true\n");
    let served = Served::new(&root, &[]);
    let loaded = jadpo_db::load(&root);
    let other = || {
        let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
        (Program::new(prepared), Worker::default())
    };
    // The third is what was restarted: it began with nothing in memory.
    let instances = [other(), other(), other()];
    let host = Harness::postgres(&served.url).at(NOW).random_from(99);
    for (program, worker) in &instances {
        served.runtime.block_on(async {
            for who in 1..=4 {
                let app = program.app();
                let request = browser(who, "GET", "/repairs", "");
                serve_request(&app, program, &host, worker, &request).await;
            }
            write_now(program, &host).await;
        });
    }
    let counts = served.read(
        "SELECT (SELECT count(*) FROM jadpo_analytics_events)::text || ' ' || (SELECT sum(count) FROM jadpo_analytics_totals WHERE period = 'hour')::text || ' ' || (SELECT sum(count) FROM jadpo_analytics_totals WHERE period = 'day')::text || ' ' || (SELECT count(DISTINCT visit) FROM jadpo_analytics_events)::text",
    );
    assert_eq!(counts, "12 12 12 4");
}

/// Every system table a store of analytics needs, migrated as an app's are.
fn steps(driver: &str) -> BTreeMap<String, Vec<jadpo_runtime::Migration>> {
    use jadpo_graph::migration;
    use jadpo_graph::schema::{Schema, Store};
    let tables = jadpo_std::system::ANALYTICS_TABLES.into_iter();
    let tables = tables
        .map(|system| {
            (
                system.table.to_string(),
                jadpo_check::data::system_table(system),
            )
        })
        .collect();
    let mut schema = Schema::default();
    let driver = driver.to_string();
    schema
        .stores
        .insert("main".to_string(), Store { driver, tables });
    let name = "20261130T0000_analytics";
    let document = migration::migration_sql(&Schema::default(), &schema, &|_| None)
        .expect("the tables migrate")
        .to_document(name);
    let mut steps: BTreeMap<String, Vec<jadpo_runtime::Migration>> = BTreeMap::new();
    for section in migration::sections(&document) {
        let step = jadpo_runtime::Migration {
            name: name.to_string(),
            digest: migration::section_digest(&section.sql),
            sql: section.sql,
        };
        steps.entry(section.store).or_default().push(step);
    }
    steps
}

#[test]
fn postgresql_keeps_them_as_every_store_must() {
    if !jadpo_test::live() {
        return;
    }
    let databases = jadpo_test::database::TestDatabases::new(steps("postgres"), false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let store = jadpo_host_native::postgres(&url).expect("the store");
    let runtime = Runtime::new().expect("a runtime");
    runtime.block_on(conformance::holds(&InDatabase(&store)));
}

/// The same on workerd's local D1, with the tables an app's migrations and
/// plan make there.
#[test]
fn d1_keeps_them_as_every_store_must() {
    let dir = tempdir::Dir::new("analytics-d1");
    let root = dir.path();
    let application = "application {\n    analytics: true\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n";
    write(root, "app.jadpo", application);
    write(
        root,
        "domains/notes/entities/note.jadpo",
        "/// A note.\nentity Note {\n    id: Uuid\n}\n",
    );
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    let loaded = jadpo_db::load(root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let plan = jadpo_plan::Plan::build(&loaded.db, loaded.project);
    let d1 = jadpo_test::database::d1_stores(plan.connections());
    let tables = d1.get("main").expect("`main` is on D1").clone();
    let databases = jadpo_test::database::TestDatabases::new(steps, false).with_d1(d1);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let store = jadpo_drivers::d1::D1::new(jadpo_test::local_d1::client(&url), tables);
    let runtime = Runtime::new().expect("a runtime");
    runtime.block_on(conformance::holds(&InDatabase(&store)));
}

/// What recording adds to a request, the median of many answered with and
/// without it, and how long each question takes with a year of totals and a
/// million events: run by hand, since a busy machine says nothing.
#[test]
#[ignore = "a measurement, for a quiet machine"]
fn measure() {
    let (_dir, root) = project("    analytics: true\n");
    let median = |served: &Served| {
        let request = browser(1, "GET", &format!("/api/repairs/{REPAIR}"), "");
        let mut took: Vec<u128> = (0..4_000)
            .map(|n| {
                let began = Instant::now();
                served.answer(&request);
                let took = began.elapsed().as_nanos();
                if n % 500 == 499 {
                    served.written();
                }
                took
            })
            .collect();
        took.sort_unstable();
        took[took.len() / 2]
    };
    let on = Served::new(&root, &[]);
    let off = Served::new(&root, &[("JADPO_ANALYTICS", "false")]);
    let _ = (median(&off), median(&on));
    for _ in 0..3 {
        println!("off {} ns, on {} ns", median(&off), median(&on));
    }
    on.rows("INSERT INTO jadpo_analytics_totals (period, start, kind, name, step, status, code, release, client, count, ms, under_100, under_300, under_1000, under_3000) SELECT p, date_trunc('hour', timestamptz '2026-11-30' - n * (CASE p WHEN 'hour' THEN interval '1 hour' ELSE interval '1 day' END)), 'route', 'GET /' || r, '', 200 + s, CASE s WHEN 0 THEN '' ELSE 'refused_' || s END, 'r' || (n / 100), c, 10, 100, 9, 9, 10, 10 FROM unnest(ARRAY['hour', 'day']) p, generate_series(1, 365) n, generate_series(1, 40) r, generate_series(0, 2) s, unnest(ARRAY['phone', 'computer', 'tablet']) c ON CONFLICT DO NOTHING");
    on.rows("INSERT INTO jadpo_analytics_events (id, at, bucket, visit, kind, name, step, status, code, ms, release, client, signed_in, flags, filled) SELECT gen_random_uuid(), timestamptz '2026-11-30' + n * interval '30 milliseconds', n % 1024, md5((n / 10)::text), 'route', 'GET /' || (n % 40), '', 200, CASE n % 50 WHEN 0 THEN 'refused_1' ELSE '' END, 12, 'r1', 'phone', false, '', '' FROM generate_series(1, 1000000) n");
    on.rows("ANALYZE jadpo_analytics_events");
    for args in [
        &["--days", "1"][..],
        &["--days", "365"],
        &["--days", "365", "--by", "release"],
        &["visits"],
        &["visits", "--code", "refused_1"],
    ] {
        let began = Instant::now();
        on.command(&root, args);
        println!("{args:?} {:?}", began.elapsed());
    }
}

/// The workshop a deployable is built from, with nothing said but the line.
pub(crate) fn deployed_files(target: &str) -> Vec<(&'static str, String)> {
    let mut files = super::page_reports::deployed_files(target);
    for (_, text) in &mut files {
        *text = text.replace("application {\n", "application {\n    analytics: true\n");
    }
    files
}

/// What every deployable is asked: a form opened, and a route it calls.
pub(crate) fn asked() -> [(&'static str, String); 2] {
    [
        ("GET", "/repairs".to_string()),
        ("GET", format!("/api/repairs/{REPAIR}")),
    ]
}

/// The headers a phone sends with them.
pub(crate) const ASKED_WITH: [(&str, &str); 1] = [("User-Agent", PHONE)];

/// Holds that a deployable kept what [`asked`] did in `database`, as one
/// visit under one release: it writes within a second or so of answering.
pub(crate) fn kept_by_a_deployable(url: &str) {
    let runtime = Runtime::new().expect("a runtime");
    let store = Harness::postgres(url);
    let until = Instant::now() + std::time::Duration::from_secs(30);
    let events: Vec<Value> = loop {
        let rows = runtime
            .block_on(store.store().query_once(
                "SELECT coalesce(json_agg(e ORDER BY at), '[]')::text FROM jadpo_analytics_events e",
                &[],
            ))
            .expect("it ran");
        let Some(SqlValue::Text(text)) = rows.first().and_then(|row| row.first()) else {
            panic!("{rows:?}");
        };
        let events: Vec<Value> = serde_json::from_str(text).expect("events");
        if events.len() >= 2 {
            break events;
        }
        assert!(Instant::now() < until, "only {events:#?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let said: Vec<Value> = events.iter().map(told).collect();
    assert!(
        said.contains(&json!(["step", "FollowRepair", "bicycle", 200, "", ""])),
        "{said:#?}"
    );
    assert!(
        said.contains(&json!([
            "route",
            "GET /api/repairs/{repair_id}",
            "",
            200,
            "",
            ""
        ])),
        "{said:#?}"
    );
    for event in &events {
        assert_eq!(event["visit"], events[0]["visit"]);
        assert_eq!(event["visit"].as_str().map(str::len), Some(16));
        assert_eq!(event["client"], "phone");
        assert_ne!(event["release"], "dev");
        assert_ne!(event["release"], "");
    }
}
