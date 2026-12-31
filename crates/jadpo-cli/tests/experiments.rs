//! Trying versions on visitors (area 16, "Trying versions on visitors"),
//! against live PostgreSQL: a shop with no page, only an API, which shows
//! itself in one of two layouts and wants orders. Each visitor keeps one
//! layout for the day, those who can't be followed get the usual one and
//! are counted nowhere, and what came of it is said at the looks alone, by
//! `jadpo experiments` and once in the log.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use jadpo_host_native::{Postgres, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::analytics::write_now;
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, SqlValue};
use jadpo_test::host::Harness;
use serde_json::{Value, json};

use super::http::{tempdir, write};
use super::support::cli::Jadpo;

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;
const DAY: i64 = 86_400_000;
const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile/15E148";

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    analytics: true\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n}\n",
    ),
    (
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n",
    ),
    (
        "flags.jadpo",
        r#"use shop
use shop/types { Layout }

flags {
    /// How the shop is laid out, while we see which one sells.
    layout: Layout {
        default: Layout.classic
        owner: "shop"
        expires: "2099-01-31"
        experiment: {
            goal: shop.place_order
        }
    }
}
"#,
    ),
    (
        "policy.jadpo",
        "use shop\n\npolicy {\n    actions: {\n        shop.place_order: [Access.public]\n        shop.show_shop: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/shop/types/layout.jadpo",
        "/// A way to lay the shop out.\ntype Layout = Enum {\n    classic\n    wide\n}\n",
    ),
    (
        "domains/shop/types/shop_view.jadpo",
        "use shop/types { Layout }\n\n/// The shop as it is shown.\ntype ShopView = Output {\n    layout: Layout\n}\n",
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
        "domains/shop/actions/show_shop.jadpo",
        "use shop/types { ShopView }\n\n/// Shows the shop.\naction show_shop() -> ShopView {\n    return ShopView {\n        layout: flags.layout\n    }\n}\n",
    ),
    (
        "domains/shop/actions/place_order.jadpo",
        "use shop/entities { Order }\nuse shop/types { Placed }\n\n/// Places an order.\naction place_order() -> Placed {\n    var order: Order = Order.create {\n        set: {}\n    }\n    return Placed {\n        id: order.id\n    }\n}\n",
    ),
    (
        "domains/shop/actions/show_shop.test.jadpo",
        "use shop/types { Layout }\n\ntest \"the shop is classic by default\" {\n    assert show_shop().layout == Layout.classic\n}\n\ntest \"the shop is wide when it is tried\" {\n    flags: {\n        layout: Layout.wide\n    }\n    assert show_shop().layout == Layout.wide\n}\n",
    ),
    (
        "domains/shop/routes/shop.jadpo",
        r#"use shop/actions { place_order, show_shop }
use shop/types { Placed, ShopView }

/// The shop.
routes Shop {
    prefix: /shop

    /// Shows the shop.
    GET / {
        output: ShopView
        authentication: RouteAuthentication.none
        run: show_shop()
    }

    /// Places an order.
    POST /orders {
        output: Placed
        status: SuccessStatus.created
        authentication: RouteAuthentication.none
        run: place_order()
    }
}
"#,
    ),
];

fn jadpo(root: &Path, now: i64, args: &[&str]) -> jadpo_cli::Output {
    Jadpo::default()
        .dated_at(now / 1000)
        .test_database()
        .run(root, args)
}

fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("experiments");
    let root = dir.path().to_path_buf();
    for (path, text) in FILES {
        write(&root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, NOW, args);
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
    fn new(root: &Path) -> Served {
        let loaded = jadpo_db::load(root);
        let steps = jadpo_check::data::migrations::store_steps(
            jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
        );
        let databases = jadpo_test::database::TestDatabases::new(steps, false);
        let copy = databases.acquire().expect("a test database");
        let (_, url) = copy.stores.get("main").expect("main").clone();
        let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
        Served {
            runtime: Runtime::new().expect("a runtime"),
            program: Program::new(prepared),
            host: Harness::postgres(&url).at(NOW).random_from(7),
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

    /// The JSON list `sql`'s rows make.
    fn list(&self, sql: &str) -> Value {
        let sql = format!("SELECT coalesce(json_agg(r), '[]')::text FROM ({sql}) r");
        match self.rows(&sql).first().and_then(|row| row.first()) {
            Some(SqlValue::Text(text)) => serde_json::from_str(text).expect("JSON"),
            other => panic!("{other:?}"),
        }
    }

    /// Answers `request` as a server does, which reads the flags first.
    fn answer(&self, request: &Request) -> Response {
        let app = self.program.app();
        let (program, host) = (&self.program, &self.host);
        self.runtime.block_on(async {
            jadpo_runtime::flags::refresh(program, host, host.now()).await;
            serve_request(&app, program, host, &self.worker, request).await
        })
    }

    /// The layout `request` is shown the shop in.
    fn layout(&self, request: &Request) -> String {
        let response = self.answer(request);
        assert_eq!(response.status, 200, "{response:?}");
        let body: Value = serde_json::from_slice(&response.body).expect("JSON");
        body["layout"].as_str().expect("a layout").to_string()
    }

    fn written(&self) {
        self.runtime.block_on(write_now(&self.program, &self.host));
    }

    fn tick(&self) {
        let ticked = self.runtime.block_on(jadpo_runtime::schedules::tick(
            &self.program,
            &self.host,
            self.host.now(),
        ));
        assert!(ticked.problems.is_empty(), "{:?}", ticked.problems);
    }

    fn command(&self, root: &Path, args: &[&str]) -> jadpo_cli::Output {
        let mut all = vec!["experiments"];
        all.extend(args);
        all.extend(["--url", &self.url]);
        jadpo(root, self.host.now(), &all)
    }

    fn stands(&self, root: &Path) -> Value {
        let done = self.command(root, &["--json"]);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
        let said: Value = serde_json::from_str(&done.stdout).expect("JSON");
        said["data"]["experiments"][0].clone()
    }
}

/// A browser's request, from the address ending in `who`.
fn browser(who: usize, method: &str, path: &str) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        headers: [("host", "shop.test"), ("user-agent", PHONE)]
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .to_vec(),
        address: Some(format!("10.0.0.{who}")),
        ..Request::default()
    }
}

fn open(who: usize) -> Request {
    browser(who, "GET", "/shop")
}

fn with(mut request: Request, name: &str, value: &str) -> Request {
    request.headers.retain(|(held, _)| held != name);
    request.headers.push((name.to_string(), value.to_string()));
    request
}

#[test]
fn each_visitor_keeps_a_version_and_what_they_did_is_counted_by_it() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root);
    assert_eq!(served.stands(&root)["state"], "not_started");
    assert_eq!(served.layout(&open(1)), "classic");
    let started = served.command(&root, &["start", "layout"]);
    assert_eq!(started.code, 0, "{started:?}");
    assert!(
        started
            .stdout
            .contains("classic for 50%, wide for 50% of visitors"),
        "{started:?}"
    );

    // The day after, thirty people look in twice, and some order.
    served.host.set_now(NOW + DAY);
    let mut each: Vec<String> = Vec::new();
    for who in 1..=30 {
        let layout = served.layout(&open(who));
        if who % 3 == 0 {
            let ordered = served.answer(&browser(who, "POST", "/shop/orders"));
            assert_eq!(ordered.status, 201, "{ordered:?}");
        }
        assert_eq!(served.layout(&open(who)), layout, "the same all day");
        each.push(layout);
    }
    assert_eq!(each.iter().collect::<BTreeSet<_>>().len(), 2, "{each:?}");

    // Whoever isn't followed gets the usual one, whichever they'd have had.
    let wide = 1 + each.iter().position(|held| held == "wide").expect("one");
    for request in [
        with(open(wide), "sec-gpc", "1"),
        with(open(wide), "dnt", "1"),
        with(
            open(wide),
            "user-agent",
            "Mozilla/5.0 (compatible; Somebot/2.1)",
        ),
        with(open(wide), "user-agent", "curl/9.1"),
    ] {
        assert_eq!(served.layout(&request), "classic");
    }
    // An order placed before the shop was seen isn't the layout's doing.
    served.answer(&browser(99, "POST", "/shop/orders"));
    served.host.set_now(NOW + DAY + 1000);
    let late = served.layout(&open(99));
    served.written();

    // Counted as the day is, and again to the same.
    let ordered = |of: &str| {
        let each = each.iter().enumerate();
        each.filter(|(at, held)| *held == of && (at + 1) % 3 == 0)
            .count()
    };
    for hours in [2, 26] {
        served.host.set_now(NOW + DAY + hours * 3_600_000);
        served.tick();
        for of in ["classic", "wide"] {
            let all = each.iter().filter(|held| *held == of).count();
            let all = all + usize::from(late == of);
            let kept = served.list(&format!("SELECT kind, count FROM jadpo_analytics_totals WHERE period = 'visits' AND step = '{of}' AND release = '' AND client = '' ORDER BY kind"));
            assert_eq!(
                kept,
                json!([
                    {"kind": "experiment", "count": all},
                    {"kind": "met", "count": ordered(of)}
                ])
            );
        }
    }
    let stands = served.stands(&root);
    assert_eq!(
        (
            &stands["state"],
            &stands["countedFrom"],
            &stands["nextLook"]
        ),
        (
            &json!("running"),
            &json!("2026-12-01"),
            &json!("2026-12-15")
        )
    );
    assert_eq!(stands["versions"][0]["betterPerThousand"], Value::Null);
    assert!(
        served
            .host
            .logged()
            .iter()
            .all(|line| line["event"] != "experiment.ended")
    );

    // Its events are no journey, and nobody's address is in them.
    let shown = jadpo(
        &root,
        served.host.now(),
        &["analytics", "--url", &served.url, "--json"],
    );
    let shown: Value = serde_json::from_str(&shown.stdout).expect("JSON");
    assert_eq!(shown["data"]["reached"], json!([]));
    let kept = served
        .list("SELECT * FROM jadpo_analytics_events")
        .to_string();
    assert!(
        !kept.contains("10.0.0.") && !kept.contains("Mozilla"),
        "{kept}"
    );
}

#[test]
fn it_says_what_to_do_at_a_look_and_a_person_does_it() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let served = Served::new(&root);
    let started = served.command(&root, &["start", "layout"]);
    assert_eq!(started.code, 0, "{started:?}");
    // Naming someone afterwards changes the flag, and not when it began.
    let named = jadpo(
        &root,
        NOW + 3 * DAY,
        &[
            "flags",
            "set",
            "layout",
            "wide",
            "--users",
            "0192f1c4-7a3e-7c1d-9b2a-5e6f7a8b9c0d",
            "--url",
            &served.url,
        ],
    );
    assert_eq!(named.code, 0, "{named:?}");
    // Two weeks of twenty visits a day each, and twice the orders.
    served.rows("INSERT INTO jadpo_analytics_totals (period, start, kind, name, step, status, code, release, client, count, ms, under_100, under_300, under_1000, under_3000) SELECT 'visits', timestamptz '2026-12-01 00:00:00Z' + d * interval '1 day', k, 'layout', s, 0, '', '', '', CASE WHEN k = 'experiment' THEN 20 WHEN s = 'wide' THEN 8 ELSE 4 END, 0, 0, 0, 0, 0 FROM generate_series(0, 20) d, unnest(ARRAY['experiment', 'met']) k, unnest(ARRAY['classic', 'wide']) s");
    served.host.set_now(NOW + 14 * DAY);
    assert_eq!(served.stands(&root)["state"], "running");
    served.host.set_now(NOW + 15 * DAY);
    served.layout(&open(1));
    served.tick();
    served.host.set_now(NOW + 15 * DAY + 2 * 3_600_000);
    served.tick();
    let ended: Vec<Value> = served
        .host
        .logged()
        .into_iter()
        .filter(|line| line["event"] == "experiment.ended")
        .collect();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(
        (&ended[0]["flag"], &ended[0]["says"], &ended[0]["version"]),
        (&json!("layout"), &json!("switch"), &json!("wide"))
    );
    let stands = served.stands(&root);
    assert_eq!(
        (&stands["state"], &stands["version"], &stands["endedOn"]),
        (&json!("switch"), &json!("wide"), &json!("2026-12-15"))
    );
    assert_eq!(stands["versions"][1]["visits"], 280);
    assert_eq!(stands["versions"][1]["metGoal"], 112);
    let screen = served.command(&root, &[]).stdout;
    let expected = "
  layout   visits  met the goal  share  likely better
  classic     280            56    20%              –
  wide        280           112    40%           >99%

switch layout to wide: counted from 2026-12-01 until 2026-12-15

next: jadpo experiments stop layout wide  to give it to everyone
";
    assert_eq!(format!("\n{screen}"), expected);

    // Nothing changed by itself, and stopping it gives everyone that one.
    let stopped = served.command(&root, &["stop", "layout", "wide"]);
    assert_eq!(stopped.code, 0, "{stopped:?}");
    served.host.set_now(NOW + 15 * DAY + 3 * 3_600_000);
    for who in 1..=8 {
        assert_eq!(served.layout(&open(who)), "wide");
    }
    assert_eq!(served.stands(&root)["state"], "not_started");

    for (args, said) in [
        (&["start"][..], "needs a flag"),
        (&["start", "colour"], "isn't an experiment"),
        (&["stop", "layout", "round"], "isn't a value of `layout`"),
        (&["finish", "layout"], "isn't something"),
    ] {
        let refused = served.command(&root, args);
        assert_eq!(refused.code, 2, "{refused:?}");
        assert!(refused.stderr.contains(said), "{refused:?}");
    }
}

/// What `jadpo check` says of the shop with `from` in `path` replaced by `to`.
fn checked(path: &str, from: &str, to: &str) -> String {
    let (_dir, root) = project();
    let (_, text) = FILES.iter().find(|(held, _)| *held == path).expect("it");
    assert!(text.contains(from));
    write(&root, path, &text.replace(from, to));
    let greet = "use shop/types { ShopView }\n\n/// Greets someone.\naction greet() -> ShopView {\n    return ShopView {\n        layout: flags.layout\n    }\n}\n";
    write(&root, "domains/shop/actions/greet.jadpo", greet);
    let done = jadpo(&root, NOW, &["check"]);
    assert_eq!(done.code, 1, "{done:?}");
    done.stdout
}

#[test]
fn an_experiment_that_would_count_nothing_is_refused() {
    let goal = "            goal: shop.place_order\n";
    for (path, from, to, said) in [
        ("flags.jadpo", goal, "", "names no goal"),
        (
            "flags.jadpo",
            "place_order",
            "place_ordr",
            "isn't an action",
        ),
        (
            "flags.jadpo",
            goal,
            "            goal: shop.place_order\n            lasts: 28\n",
            "holds only one `goal:`",
        ),
        (
            "app.jadpo",
            "    analytics: true\n",
            "",
            "the app keeps no analytics",
        ),
        (
            "flags.jadpo",
            "place_order",
            "greet",
            "No route runs `shop.greet`",
        ),
    ] {
        let found = checked(path, from, to);
        assert!(
            found.contains("flag.declaration_invalid") && found.contains(said),
            "`{said}` isn't in:\n{found}"
        );
    }
}
