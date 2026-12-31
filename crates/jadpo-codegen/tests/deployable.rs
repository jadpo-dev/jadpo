//! A deployable's workspace (roadmap chunks 8.1o and 8.2b;
//! docs/compiler-runtime.md §2.6, "A native deployable" and "A Workers
//! deployable", and §2.8): the program's crate, a binary named after the
//! deployable whose `main` hands it, its build stamp and each store's
//! migrations to the native host, or for Workers a `cdylib` exporting the
//! Worker's `fetch`, which hands the same three to the Workers host,
//! linking only the drivers it reaches; the toolchain pinned and the
//! runtime crates' lock beside them, the same files every time. Then what
//! a Worker is deployed from: Jadpo's module shim and the Wrangler file.

use std::collections::BTreeMap;

use jadpo_codegen::deployable::{Deployable, Drivers, Host, Stamp, workspace};
use jadpo_codegen::workers;
use jadpo_db::{Database, File, Layout, Project};
use jadpo_plan::Plan;
use jadpo_std::RuntimePlan;
use jadpo_std::parts::Part;

fn plan() -> Plan {
    plan_of(&[("app.jadpo", "application {}\n")])
}

/// The plan of the project holding `files`, which checks but for its
/// migrations, which a deployable's workspace is written without.
fn plan_of(files: &[(&str, &str)]) -> Plan {
    let db = Database::default();
    let inputs: Vec<File> = files
        .iter()
        .map(|(path, text)| File::new(&db, path.to_string(), text.to_string()))
        .collect();
    let project = Project::new(
        &db,
        inputs,
        Vec::new(),
        Layout::Project,
        Default::default(),
        Vec::new(),
    );
    let problems: Vec<String> = jadpo_check::check(&db, project)
        .iter()
        .filter(|diagnostic| jadpo_check::blocks_running(diagnostic))
        .map(|diagnostic| format!("{}: {}", diagnostic.rule.id, diagnostic.message))
        .filter(|problem| !problem.starts_with("migration."))
        .collect();
    assert!(problems.is_empty(), "{problems:#?}");
    Plan::build(&db, project)
}

fn deployable(stores: &BTreeMap<String, Vec<(String, String)>>) -> Deployable<'_> {
    Deployable {
        name: "kiosk",
        app: "Repair Café",
        host: Host::Native,
        stamp: Stamp {
            build: "b_3c41d07a9e12",
            commit: Some("8d113e6"),
            modified: false,
            compiler: "0.1.0",
            target: "native",
        },
        stores,
        runtime: "/opt/jadpo/crates",
        toolchain: "[toolchain]\nchannel = \"1.99.0\"\n",
        lock: b"# the runtime crates' lock\n",
    }
}

fn text(files: &BTreeMap<String, Vec<u8>>, path: &str) -> String {
    let bytes = files
        .get(path)
        .unwrap_or_else(|| panic!("no {path} in {:?}", files.keys()));
    String::from_utf8(bytes.clone()).expect("text")
}

#[test]
fn a_deployable_is_its_program_and_a_binary_named_after_it() {
    let mut stores = BTreeMap::new();
    stores.insert(
        "main".to_string(),
        vec![
            ("20261019T2016_initial".to_string(), "4b1d".to_string()),
            (
                "20261020T0626_hold_deliveries".to_string(),
                "9e0a".to_string(),
            ),
        ],
    );
    let plan = plan();
    let generated = workspace(&plan, &deployable(&stores)).expect("written");
    let files = &generated.files;
    // The workspace: its two packages, the toolchain pinned and the
    // runtime crates' lock.
    let manifest = text(files, "Cargo.toml");
    assert!(
        manifest.contains("members = [\"program\", \"deployable\"]"),
        "{manifest}"
    );
    // Built as it ships (chunk 8.4f): the whole program optimised as one
    // unit at link time, for speed natively, its symbols kept for a
    // backtrace and a profiler.
    assert!(
        manifest.contains("[profile.release]\nopt-level = 3\nlto = \"fat\"\ncodegen-units = 1\n"),
        "{manifest}"
    );
    assert!(!manifest.contains("strip"), "{manifest}");
    assert_eq!(
        text(files, "rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.99.0\"\n"
    );
    assert_eq!(text(files, "Cargo.lock"), "# the runtime crates' lock\n");
    // The program, as `generate` writes it, holding the plan's bytes
    // without the dev and test section.
    // Its package is named after the deployable, so the programs of
    // several deployables built into one cargo target never share a
    // unit (chunk 8.1o2).
    let program = text(files, "program/Cargo.toml");
    assert!(
        program.contains("name = \"jadpo-program-kiosk\""),
        "{program}"
    );
    assert!(
        program.contains("jadpo-runtime = { path = \"/opt/jadpo/crates/jadpo-runtime\" }"),
        "{program}"
    );
    let bytes = files.get("program/plan.bin").expect("the plan's bytes");
    assert_eq!(
        RuntimePlan::decode(bytes).expect("a plan"),
        RuntimePlan::decode(&plan.runtime().encode_deployable().expect("bytes")).expect("a plan")
    );
    // The binary, named after the deployable, on the native host without
    // the `testing` feature.
    let binary = text(files, "deployable/Cargo.toml");
    assert!(binary.contains("name = \"kiosk\""), "{binary}");
    assert!(
        binary.contains(
            "jadpo-program = { path = \"../program\", package = \"jadpo-program-kiosk\" }"
        ),
        "{binary}"
    );
    assert!(
        binary.contains("jadpo-host-native = { path = \"/opt/jadpo/crates/jadpo-host-native\" }"),
        "{binary}"
    );
    assert!(!binary.contains("testing"), "{binary}");
    let main = text(files, "deployable/src/main.rs");
    syn::parse_file(&main).expect("Rust");
    for held in [
        "jadpo_host_native::deployable::run(&DEPLOYABLE)",
        "program: jadpo_program::program",
        "build: \"b_3c41d07a9e12\"",
        "commit: Some(\"8d113e6\")",
        "modified: false",
        "compiler: \"0.1.0\"",
        "deployable: \"kiosk\"",
        "target: \"native\"",
        "name: \"main\"",
        "name: \"20261020T0626_hold_deliveries\"",
        "digest: \"9e0a\"",
    ] {
        assert!(main.contains(held), "{held} isn't in:\n{main}");
    }
    // The same files every time.
    assert_eq!(
        workspace(&plan, &deployable(&stores)).expect("written"),
        generated
    );
}

/// Matter's controller is built only into a deployable whose plan keeps
/// the Matter connection (area 11, "Where it runs"): the native host's
/// `matter` feature, so a deployable that never reaches Matter doesn't
/// compile rs-matter.
#[test]
fn only_a_deployable_reaching_matter_builds_its_controller() {
    let stores = BTreeMap::new();
    let plain = workspace(&plan(), &deployable(&stores)).expect("written");
    let binary = text(&plain.files, "deployable/Cargo.toml");
    assert!(!binary.contains("matter"), "{binary}");
    let matter = plan_of(&[
        (
            "app.jadpo",
            "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n        }\n    }\n    events: {\n        store: main\n    }\n}\n",
        ),
        (
            "config.jadpo",
            "config {\n    /// The fabric's keys.\n    home_fabric: Matter.Fabric\n}\n",
        ),
        (
            "domains/lighting/entities/lamp.jadpo",
            "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n",
        ),
    ]);
    assert!(
        jadpo_std::connections::matter(&matter.runtime().connections).is_some(),
        "the plan keeps `home`"
    );
    let reaching = workspace(&matter, &deployable(&stores)).expect("written");
    let binary = text(&reaching.files, "deployable/Cargo.toml");
    assert!(
        binary.contains(
            "jadpo-host-native = { path = \"/opt/jadpo/crates/jadpo-host-native\", features = [\"matter\"] }"
        ),
        "{binary}"
    );
    // OpenThread only where the connection names a radio of Jadpo's own
    // (area 11, "Through a radio of Jadpo's own"; chunk MT12).
    let radio = plan_of(&[
        (
            "app.jadpo",
            "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            thread: {\n                dataset: config.home_thread_dataset\n                radio: config.thread_radio\n            }\n        }\n    }\n    events: {\n        store: main\n    }\n}\n",
        ),
        (
            "config.jadpo",
            "config {\n    /// The fabric's keys.\n    home_fabric: Matter.Fabric\n    /// The Thread network's credentials.\n    home_thread_dataset: Matter.ThreadDataset\n    /// The radio's serial device.\n    thread_radio: FilePath\n}\n",
        ),
        (
            "domains/lighting/entities/lamp.jadpo",
            "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n",
        ),
    ]);
    assert!(jadpo_std::connections::radio(&radio.runtime().connections));
    assert!(!jadpo_std::connections::radio(
        &matter.runtime().connections
    ));
    let carrying = workspace(&radio, &deployable(&stores)).expect("written");
    let binary = text(&carrying.files, "deployable/Cargo.toml");
    assert!(binary.contains("features = [\"radio\"]"), "{binary}");
}

#[test]
fn a_build_with_no_commit_says_so() {
    let stores = BTreeMap::new();
    let mut unstamped = deployable(&stores);
    unstamped.stamp.commit = None;
    unstamped.stamp.modified = true;
    let generated = workspace(&plan(), &unstamped).expect("written");
    let main = text(&generated.files, "deployable/src/main.rs");
    assert!(main.contains("commit: None"), "{main}");
    assert!(main.contains("modified: true"), "{main}");
    assert!(main.contains("stores: &[]"), "{main}");
    // Its services are named from the app's name and its own (chunk
    // K11b).
    assert!(main.contains("qualified: \"repair-caf-kiosk\""), "{main}");
}

#[test]
fn a_worker_is_its_program_and_a_cdylib_exporting_fetch() {
    let mut stores = BTreeMap::new();
    stores.insert(
        "main".to_string(),
        vec![("20261019T2016_initial".to_string(), "4b1d".to_string())],
    );
    let plan = plan();
    let mut worker = deployable(&stores);
    worker.host = Host::Workers(Drivers {
        postgres: true,
        ..Drivers::default()
    });
    worker.stamp.target = "wasm";
    let generated = workspace(&plan, &worker).expect("written");
    let files = &generated.files;
    assert!(
        text(files, "Cargo.toml").contains("members = [\"program\", \"deployable\"]"),
        "{:?}",
        files.keys()
    );
    // A Worker's module is optimised for size, under a plan's limit on
    // what it uploads, as one unit at link time (chunk 8.4f); its names go
    // when it is bound (`workers::bind`).
    let manifest = text(files, "Cargo.toml");
    assert!(
        manifest
            .contains("[profile.release]\nopt-level = \"s\"\nlto = \"fat\"\ncodegen-units = 1\n"),
        "{manifest}"
    );
    assert!(text(files, "program/Cargo.toml").contains("name = \"jadpo-program-kiosk\""));
    // A `cdylib` named after the deployable, on the Workers host with the
    // one driver it reaches beyond HTTP, without the `testing` feature.
    let manifest = text(files, "deployable/Cargo.toml");
    for held in [
        "name = \"jadpo-worker-kiosk\"",
        "crate-type = [\"cdylib\"]",
        "jadpo-program = { path = \"../program\", package = \"jadpo-program-kiosk\" }",
        "jadpo-host-workers = { path = \"/opt/jadpo/crates/jadpo-host-workers\", features = [\"postgres\"] }",
    ] {
        assert!(manifest.contains(held), "{held} isn't in:\n{manifest}");
    }
    assert!(!manifest.contains("testing"), "{manifest}");
    assert!(!manifest.contains("jadpo-host-native"), "{manifest}");
    assert!(!files.contains_key("deployable/src/main.rs"));
    // The module's own stack, given at its link alone (chunk 8.4a).
    let build = text(files, "deployable/build.rs");
    syn::parse_file(&build).expect("Rust");
    let stack = format!(
        "cargo::rustc-link-arg=-zstack-size={}",
        jadpo_std::compiled::WASM_STACK_BYTES
    );
    assert!(build.contains(&stack), "{build}");
    let lib = text(files, "deployable/src/lib.rs");
    syn::parse_file(&lib).expect("Rust");
    for held in [
        "wasm_bindgen = jadpo_host_workers::wasm_bindgen",
        "pub fn fetch(request: JsValue, env: JsValue, ctx: JsValue) -> JsValue",
        "jadpo_host_workers::deployable::fetch(&DEPLOYABLE, request, env, ctx)",
        "pub fn scheduled(controller: JsValue, env: JsValue, ctx: JsValue) -> JsValue",
        "jadpo_host_workers::deployable::scheduled(&DEPLOYABLE, controller, env, ctx)",
        "pub fn hand_on(work: String, env: JsValue, ctx: JsValue) -> JsValue",
        "jadpo_host_workers::deployable::hand_on(&DEPLOYABLE, work, env, ctx)",
        "pub fn queue(batch: JsValue, env: JsValue, ctx: JsValue) -> JsValue",
        "jadpo_host_workers::deployable::queue(&DEPLOYABLE, batch, env, ctx)",
        "program: jadpo_program::program",
        "build: \"b_3c41d07a9e12\"",
        "deployable: \"kiosk\"",
        "target: \"wasm\"",
        "name: \"20261019T2016_initial\"",
    ] {
        assert!(lib.contains(held), "{held} isn't in:\n{lib}");
    }
    assert_eq!(workspace(&plan, &worker).expect("written"), generated);

    // A Worker that reaches no database and no SMTP server links neither.
    worker.host = Host::Workers(Drivers::default());
    let bare = workspace(&plan, &worker).expect("written");
    let manifest = text(&bare.files, "deployable/Cargo.toml");
    assert!(
        manifest.contains("jadpo-host-workers = { path = \"/opt/jadpo/crates/jadpo-host-workers\", features = [] }"),
        "{manifest}"
    );
    worker.host = Host::Workers(Drivers {
        postgres: true,
        smtp: true,
        redis: false,
        d1: false,
    });
    let both = workspace(&plan, &worker).expect("written");
    assert!(
        text(&both.files, "deployable/Cargo.toml").contains("features = [\"postgres\", \"smtp\"]")
    );
    // A Worker whose rate limits are counted in Redis links its driver
    // (chunk Q8).
    worker.host = Host::Workers(Drivers {
        redis: true,
        ..Drivers::default()
    });
    let counted = workspace(&plan, &worker).expect("written");
    assert!(text(&counted.files, "deployable/Cargo.toml").contains("features = [\"redis\"]"));
}

/// A Worker's module leaves out each part of Jadpo its app uses none of
/// (roadmap chunk 9.7), and a native deployable carries every part.
#[test]
fn a_worker_leaves_out_what_its_app_uses_none_of() {
    let stores = BTreeMap::new();
    let mut worker = deployable(&stores);
    worker.host = Host::Workers(Drivers::default());
    let manifest = |files: &[(&str, &str)]| {
        let generated = workspace(&plan_of(files), &worker).expect("written");
        text(&generated.files, "deployable/Cargo.toml")
    };
    let plain = manifest(&[("app.jadpo", "application {}\n")]);
    for part in Part::ALL {
        assert!(
            plain.contains(&format!("\"{}\"", part.without())),
            "{part:?}: {plain}"
        );
    }
    let native = workspace(&plan(), &deployable(&stores)).expect("written");
    let native = text(&native.files, "deployable/Cargo.toml");
    assert!(!native.contains("without-"), "{native}");
}

/// Every way a plan names a part keeps it: a part left out by mistake
/// answers nothing, so each is written into a plan that names none.
#[test]
fn a_worker_keeps_each_part_its_plan_names() {
    use jadpo_std::caches::RouteCache;
    use jadpo_std::http::{GrantStep, MagicLinkStep, PasskeyStep, PrivacyStep, ProviderStep, Run};
    use jadpo_std::subscriber::{SubscriberPlan, Target, TenantFrom};
    let route = |run: Run| {
        let mut plan = RuntimePlan::default();
        plan.routes.routes = vec![jadpo_std::http::RoutePlan {
            key: "a".into(),
            method: jadpo_std::HttpMethod::Post,
            segments: Vec::new(),
            api: 0,
            input: None,
            output: None,
            status: jadpo_std::SuccessStatus::Ok,
            deadline_ms: 1,
            run,
            settle: None,
            stream: false,
            sends: None,
            links: false,
            immutable: false,
            socket: false,
            opened: None,
            closed: None,
            cache: None,
            keys: None,
            args: Vec::new(),
            authentication: jadpo_std::http::Authentication::Public,
            caller: None,
            confirm: false,
            bot_check: false,
            rate_limit: None,
            file: "a.jadpo".into(),
            line: 1,
        }];
        plan
    };
    let delivers = |target: Target| {
        let mut plan = RuntimePlan::default();
        plan.events.subscribers.push(SubscriberPlan {
            key: "a".into(),
            name: "a".into(),
            event: "a".into(),
            target,
            attempts: 1,
            within_ms: 1,
            tenant: TenantFrom::Untenanted,
            store: None,
            connections: Vec::new(),
            through: None,
            file: "a.jadpo".into(),
            line: 1,
        });
        plan
    };
    let with = |set: fn(&mut RuntimePlan)| {
        let mut plan = RuntimePlan::default();
        set(&mut plan);
        plan
    };
    let connection = || "files".to_string();
    let mut confirmed = route(Run::Listens);
    confirmed.routes.routes[0].confirm = true;
    let mut cached = route(Run::Listens);
    cached.routes.routes[0].cache = Some(RouteCache {
        store: "cache".into(),
        keep_ms: 1,
        tags: Vec::new(),
        key: "k".into(),
        records: None,
        apart: None,
    });
    for (part, plan) in [
        (
            Part::Passkeys,
            route(Run::Passkey(PasskeyStep::SignInOptions)),
        ),
        (Part::Passkeys, route(Run::Confirmation(0))),
        (Part::Passkeys, confirmed),
        (
            Part::MagicLinks,
            route(Run::MagicLink(MagicLinkStep::Request)),
        ),
        (
            Part::SignInProviders,
            route(Run::Provider(0, ProviderStep::Start)),
        ),
        (Part::Grants, route(Run::Grant(0, GrantStep::Start))),
        (Part::Privacy, route(Run::Privacy(PrivacyStep::Request))),
        (
            Part::Privacy,
            delivers(Target::PrivacySteps { exports: None }),
        ),
        (
            Part::OAuthProvider,
            route(Run::OAuth(jadpo_std::oauth::OAuthStep::Authorize)),
        ),
        (
            Part::Emails,
            route(Run::Unsubscribe {
                store: "main".into(),
                key: None,
            }),
        ),
        (
            Part::Emails,
            delivers(Target::Email {
                connection: connection(),
            }),
        ),
        (
            Part::Mcp,
            with(|plan| plan.routes.mcp.push(Default::default())),
        ),
        (Part::Caches, cached),
        (
            Part::Files,
            delivers(Target::Files {
                connection: connection(),
            }),
        ),
        (
            Part::Erasure,
            delivers(Target::ErasureIn {
                store: "main".into(),
            }),
        ),
        (
            Part::Search,
            delivers(Target::Search {
                entity: "Product".into(),
                connection: connection(),
            }),
        ),
        (
            Part::Receiving,
            with(|plan| plan.schedules.received = Some("main".into())),
        ),
        (
            Part::Receiving,
            with(|plan| plan.schedules.parked = Some("main".into())),
        ),
        (
            Part::Batches,
            with(|plan| plan.schedules.cleanup_batches = vec!["main".into()]),
        ),
        (
            Part::Analytics,
            with(|plan| plan.schedules.analytics = Some("main".into())),
        ),
        (
            Part::Analytics,
            with(|plan| plan.routes.analytics = Some("main".into())),
        ),
        (
            Part::Analytics,
            with(|plan| {
                plan.flags.flags = vec![jadpo_std::flags::FlagPlan {
                    name: "checkout_layout".into(),
                    enum_type: None,
                    values: vec!["classic".into(), "compact".into()],
                    default: 0,
                    client: false,
                    by_tenant: false,
                    experiment: Some(jadpo_std::flags::ExperimentPlan { goal: None }),
                }];
            }),
        ),
        (
            Part::Pages,
            with(|plan| plan.schedules.page_answers = Some("main".into())),
        ),
    ] {
        assert!(part.named_by(&plan), "{part:?}");
        for other in Part::ALL {
            if *other != part {
                assert!(!other.named_by(&plan), "{other:?} beside {part:?}");
            }
        }
        // Built with every part, as this test is, none is missing.
        assert_eq!(Part::missing(&plan), []);
    }
}

/// A Worker serving a `WEBSOCKET` route holds its sockets in a Durable
/// Object its shim exports, SQLite-backed, which its Wrangler file binds and
/// creates (area 7, "Where it runs"; area 14, "The Wrangler file"; chunk
/// WS3); one serving none has neither.
#[test]
fn a_worker_serving_sockets_exports_binds_and_creates_their_object() {
    let shim = workers::shim("lamps", true);
    for held in [
        "import { DurableObject, WorkerEntrypoint } from \"cloudflare:workers\";",
        "socket_fetch as socketFetch, socket_message as socketMessage, socket_close as socketClose, socket_error as socketError, socket_alarm as socketAlarm } from \"./lamps.js\";",
        "export class JadpoSockets extends DurableObject {",
        "return socketFetch(request, this.env, this.ctx);",
        "webSocketMessage(socket, message) {",
        "return socketMessage(socket, message, this.env, this.ctx);",
        "webSocketClose(socket, code, reason) {",
        "return socketClose(socket, code, reason, this.env, this.ctx);",
        "webSocketError(socket) {",
        "return socketError(socket, this.env, this.ctx);",
        "alarm() {",
        "return socketAlarm(this.env, this.ctx);",
        // Still the Worker's own handlers, and its entrypoint.
        "export class JadpoHandOn extends WorkerEntrypoint {",
        "return handleFetch(request, env, ctx);",
    ] {
        assert!(shim.contains(held), "{held} isn't in:\n{shim}");
    }
    let plain = workers::shim("lamps", false);
    assert!(!plain.contains("DurableObject"), "{plain}");
    assert!(!plain.contains("socket"), "{plain}");
    let file = |sockets: bool| -> serde_json::Value {
        serde_json::from_str(&workers::wrangler(&workers::Wrangler {
            app: "lamps",
            deployable: "edge",
            required: &[],
            hyperdrive: &[],
            d1: &[],
            tick_every_ms: None,
            public_identity: false,
            rate_limits: &[],
            queues: &[],
            producers: &[],
            sockets,
        }))
        .expect("JSON")
    };
    let held = file(true);
    assert_eq!(
        held["durable_objects"],
        serde_json::json!({
            "bindings": [{ "name": "JADPO_SOCKETS", "class_name": "JadpoSockets" }],
        })
    );
    assert_eq!(
        held["migrations"],
        serde_json::json!([{ "tag": "jadpo-sockets-1", "new_sqlite_classes": ["JadpoSockets"] }])
    );
    let none = file(false);
    assert!(none.get("durable_objects").is_none(), "{none}");
    assert!(none.get("migrations").is_none(), "{none}");
}

#[test]
fn a_worker_is_deployed_from_its_shim_and_its_wrangler_file() {
    let shim = workers::shim("back_office", false);
    for held in [
        "import module from \"./back_office.wasm\";",
        "import { initSync, fetch as handleFetch, scheduled as handleScheduled, queue as handleQueue, hand_on as handleHandOn } from \"./back_office.js\";",
        "initSync({ module });",
        "export default {",
        "return handleFetch(request, env, ctx);",
        "scheduled(controller, env, ctx) {",
        "return handleScheduled(controller, env, ctx);",
        // Each batch Cloudflare Queues pushes to its consumer (chunk 8.2k).
        "queue(batch, env, ctx) {",
        "return handleQueue(batch, env, ctx);",
        // Work handed on reaches a named entrypoint, never the default
        // export a request from outside reaches.
        "import { WorkerEntrypoint } from \"cloudflare:workers\";",
        "export class JadpoHandOn extends WorkerEntrypoint {",
        "handOn(work) {",
        "return handleHandOn(work, this.env, this.ctx);",
    ] {
        assert!(shim.contains(held), "{held} isn't in:\n{shim}");
    }
    let file = workers::Wrangler {
        app: "Acme Ops",
        deployable: "back_office",
        required: &["MAIL_SENDER".to_string()],
        hyperdrive: &[
            workers::Hyperdrive {
                binding: "DATABASE_URL".to_string(),
                id: Some("c020574a5623407bbe0ccd192bab9545".to_string()),
            },
            workers::Hyperdrive {
                binding: "LEDGER_URL".to_string(),
                id: None,
            },
        ],
        d1: &[
            workers::D1 {
                binding: "MAIN".to_string(),
                database_name: "acme-ops-main".to_string(),
                id: Some("8a2f7c1e-5b0d-4e2a-9f3c-6d1e0b7a4c55".to_string()),
            },
            workers::D1 {
                binding: "AUDIT".to_string(),
                database_name: "acme-ops-audit".to_string(),
                id: None,
            },
        ],
        tick_every_ms: Some(60_000),
        public_identity: false,
        rate_limits: &[],
        queues: &[],
        producers: &[],
        sockets: false,
    };
    let written = workers::wrangler(&file);
    let wrangler: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(
        wrangler,
        serde_json::json!({
            // The app's name and the deployable's (chunk 8.4f), so two
            // apps' `back_office`s are two Workers in one account.
            "name": "acme-ops-back-office",
            "main": "worker.mjs",
            "compatibility_date": workers::COMPATIBILITY_DATE,
            "no_bundle": true,
            "find_additional_modules": true,
            "rules": [
                { "type": "ESModule", "globs": ["**/*.mjs", "**/*.js"] },
                // Wrangler warns of a rule that hides its own default
                // without saying so (chunk 8.2k).
                { "type": "CompiledWasm", "globs": ["**/*.wasm"], "fallthrough": false },
            ],
            // Workers Logs keeps what the Worker logs only when it is
            // enabled, which Wrangler leaves off unless the file says so
            // (chunk 8.4f).
            "observability": { "enabled": true },
            "secrets": { "required": ["MAIL_SENDER"] },
            // Each database's address is a Hyperdrive binding (chunk
            // 8.2i), with the id the build was given; without one, Wrangler
            // refuses to deploy until it has one.
            "hyperdrive": [
                { "binding": "DATABASE_URL", "id": "c020574a5623407bbe0ccd192bab9545" },
                { "binding": "LEDGER_URL" },
            ],
            // Each D1 store's binding, named after its connection, and its
            // database's name (chunk Q20), with the id the build was given;
            // without one, Wrangler refuses to deploy until it has one.
            "d1_databases": [
                {
                    "binding": "MAIN",
                    "database_name": "acme-ops-main",
                    "database_id": "8a2f7c1e-5b0d-4e2a-9f3c-6d1e0b7a4c55",
                },
                { "binding": "AUDIT", "database_name": "acme-ops-audit" },
            ],
            "triggers": { "crons": ["* * * * *"] },
            // No binding to itself by name (chunk 8.4b): work is handed on
            // through the loopback `ctx.exports` gives `JadpoHandOn`, which
            // reaches the Worker that handed it on whatever name or
            // environment `wrangler deploy --name` or `--env` gave it,
            // where a service binding would still name `back-office`.
        })
    );
    // Written for a person to read: its name first, a short entry on one
    // line, the same file every time.
    assert!(
        written
            .starts_with("{\n  \"name\": \"acme-ops-back-office\",\n  \"main\": \"worker.mjs\",\n"),
        "{written}"
    );
    assert!(
        written.contains(
            "\n    { \"type\": \"ESModule\", \"globs\": [\"**/*.mjs\", \"**/*.js\"] },\n"
        ),
        "{written}"
    );
    assert!(written.ends_with("\n}\n"), "{written}");
    assert_eq!(workers::wrangler(&file), written);
    // With no setting to give, there is no secret to require and no
    // binding to name; with no store for its tick to keep or sweep, no
    // cron to run it.
    let bare: serde_json::Value = serde_json::from_str(&workers::wrangler(&workers::Wrangler {
        app: "web",
        deployable: "web",
        required: &[],
        hyperdrive: &[],
        d1: &[],
        tick_every_ms: None,
        public_identity: false,
        rate_limits: &[],
        queues: &[],
        producers: &[],
        sockets: false,
    }))
    .expect("JSON");
    assert_eq!(bare["name"], "web-web");
    assert_eq!(
        bare["observability"],
        serde_json::json!({ "enabled": true })
    );
    for absent in [
        "secrets",
        "hyperdrive",
        "triggers",
        "services",
        "ratelimits",
        "queues",
    ] {
        assert!(bare.get(absent).is_none(), "{absent} in {bare}");
    }
}

/// The cron trigger follows how often the app ticks (area 12, "The tick";
/// jadpo-dev/jadpo#768): every minute for one with work that can't wait,
/// or ticking more often than that, which the Worker ticks again within
/// each cron's minute; on the quarter hours for one whose shortest
/// schedule is every 15 minutes and that has nothing to deliver; and each
/// hour for one with only its cleanup to do.
#[test]
fn a_workers_cron_follows_how_often_its_app_ticks() {
    for (every, cron) in [
        (10_000, "* * * * *"),
        (30_000, "* * * * *"),
        (60_000, "* * * * *"),
        (5 * 60_000, "*/5 * * * *"),
        (15 * 60_000, "*/15 * * * *"),
        (30 * 60_000, "*/30 * * * *"),
        (60 * 60_000, "0 * * * *"),
    ] {
        assert_eq!(workers::cron(every), cron, "{every} ms");
        let wrangler: serde_json::Value =
            serde_json::from_str(&workers::wrangler(&workers::Wrangler {
                app: "registry",
                deployable: "web",
                required: &[],
                hyperdrive: &[],
                d1: &[],
                tick_every_ms: Some(every),
                public_identity: false,
                rate_limits: &[],
                queues: &[],
                producers: &[],
                sockets: false,
            }))
            .expect("JSON");
        assert_eq!(
            wrangler["triggers"],
            serde_json::json!({ "crons": [cron] }),
            "{every} ms"
        );
    }
}

/// A Worker's name on Cloudflare is its app's and its deployable's, in the
/// letters, digits and dashes Cloudflare takes, at most 63 of them, the
/// deployable's kept whole (chunk 8.4f).
#[test]
fn a_worker_is_named_after_its_app_and_its_deployable() {
    for (app, deployable, name) in [
        ("23-repair-cafe", "kiosk", "23-repair-cafe-kiosk"),
        ("Repair Café", "back_office", "repair-caf-back-office"),
        ("--acme__ops..", "web", "acme-ops-web"),
        // A project with no name of its own, as a test's.
        ("", "kiosk", "kiosk"),
        ("Ω", "kiosk", "kiosk"),
        (
            "the-very-long-name-of-a-community-repair-cafe-in-a-market-town",
            "back_office",
            "the-very-long-name-of-a-community-repair-cafe-in-a-back-office",
        ),
    ] {
        let named = workers::worker_name(app, deployable);
        assert_eq!(named, name, "{app:?} and {deployable:?}");
        assert!(named.len() <= 63, "{named}");
        assert!(!named.starts_with('-') && !named.ends_with('-'), "{named}");
        assert!(
            named
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{named}"
        );
    }
}

/// Each limit counted in Cloudflare's rate-limiting binding is a binding
/// of the Worker's own in its Wrangler file, its namespace id as text and
/// its window in seconds (chunk 8.2m2).
#[test]
fn a_worker_is_given_a_rate_limiting_binding_for_each_limit() {
    let bindings =
        jadpo_std::http::rate_limit_bindings("limits", 1001, &jadpo_std::http::COUNTED_LIMITS)
            .expect("numbered");
    let wrangler: serde_json::Value =
        serde_json::from_str(&workers::wrangler(&workers::Wrangler {
            app: "shop",
            deployable: "web",
            required: &["DATABASE_URL".to_string()],
            hyperdrive: &[],
            d1: &[],
            tick_every_ms: Some(60_000),
            public_identity: false,
            rate_limits: &bindings,
            queues: &[],
            producers: &[],
            sockets: false,
        }))
        .expect("JSON");
    assert_eq!(
        wrangler["ratelimits"],
        serde_json::json!([
            {
                "name": "LIMITS_120_PER_60S",
                "namespace_id": "1001",
                "simple": { "limit": 120, "period": 60 },
            },
            {
                "name": "LIMITS_600_PER_60S",
                "namespace_id": "1002",
                "simple": { "limit": 600, "period": 60 },
            },
        ])
    );
    assert_eq!(
        wrangler["secrets"]["required"],
        serde_json::json!(["DATABASE_URL"])
    );
    assert_eq!(
        wrangler["triggers"]["crons"],
        serde_json::json!(["* * * * *"])
    );
}

/// Each queue on Cloudflare Queues the Worker receives is a consumer in its
/// Wrangler file, by Wrangler's own setting names (chunk 8.2k), and so is
/// its dead-letter queue (chunk 8.4b); a package's queue, fetched on the
/// tick, is none.
#[test]
fn a_worker_consumes_each_cloudflare_queue_it_receives() {
    use jadpo_std::receiving::{CloudflareQueue, QueuePlan, QueueSource};
    let queue = |connection: &str, name: &str| QueuePlan {
        connection: connection.to_string(),
        type_at: None,
        id_at: "id".to_string(),
        events: Vec::new(),
        store: "main".to_string(),
        source: QueueSource::Cloudflare(CloudflareQueue {
            queue: name.to_string(),
            dead_letter_queue: format!("{name}-dead"),
        }),
    };
    let bindings =
        jadpo_std::http::rate_limit_bindings("limits", 1001, &jadpo_std::http::COUNTED_LIMITS)
            .expect("numbered");
    let file = workers::Wrangler {
        app: "depot",
        deployable: "depot",
        required: &[],
        hyperdrive: &[],
        d1: &[],
        tick_every_ms: Some(60_000),
        public_identity: false,
        rate_limits: &bindings,
        queues: &[queue("warehouse_queue", "warehouse-events")],
        producers: &[],
        sockets: false,
    };
    let written = workers::wrangler(&file);
    let wrangler: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(
        wrangler["queues"],
        serde_json::json!({
            "consumers": [
                {
                    "queue": "warehouse-events",
                    "max_batch_size": 10,
                    "max_batch_timeout": 5,
                    "max_retries": 30,
                    "dead_letter_queue": "warehouse-events-dead",
                },
                // Its dead-letter queue's consumer parks what reaches it
                // (chunk 8.4b).
                {
                    "queue": "warehouse-events-dead",
                    "max_batch_size": 10,
                    "max_batch_timeout": 5,
                    "max_retries": 100,
                },
            ]
        })
    );
    // Every binding beside it, none dropped for another (chunk 8.4f).
    assert_eq!(
        wrangler["triggers"]["crons"],
        serde_json::json!(["* * * * *"])
    );
    assert_eq!(wrangler["ratelimits"].as_array().map(Vec::len), Some(2));
    // Each consumer its queue first.
    assert!(
        written.contains("{\n        \"queue\": \"warehouse-events\",\n"),
        "{written}"
    );
    // With no queue on Cloudflare Queues, no consumers (a package's queue,
    // fetched on the tick, is none: `jadpo_std::receiving`'s own test).
    let none: serde_json::Value = serde_json::from_str(&workers::wrangler(&workers::Wrangler {
        queues: &[],
        ..file
    }))
    .expect("JSON");
    assert!(none.get("queues").is_none(), "{none}");
    assert_eq!(none["ratelimits"].as_array().map(Vec::len), Some(2));
}

/// Each queue on Cloudflare Queues the Worker publishes to is a producer
/// in the Wrangler file, by Wrangler's own setting names (chunk J5),
/// beside the consumers of the queues it receives.
#[test]
fn a_worker_produces_to_each_cloudflare_queue_it_publishes_to() {
    let producers = [jadpo_std::publishing::QueueProducer {
        queue: "parcel-events".into(),
        binding: jadpo_std::publishing::producer_binding("partner_queue"),
    }];
    let file = workers::Wrangler {
        app: "depot",
        deployable: "depot",
        required: &[],
        hyperdrive: &[],
        d1: &[],
        tick_every_ms: Some(60_000),
        public_identity: false,
        rate_limits: &[],
        queues: &[],
        producers: &producers,
        sockets: false,
    };
    let wrangler: serde_json::Value =
        serde_json::from_str(&workers::wrangler(&file)).expect("JSON");
    assert_eq!(
        wrangler["queues"],
        serde_json::json!({
            "producers": [{ "queue": "parcel-events", "binding": "PARTNER_QUEUE" }]
        })
    );
    // Beside a consumer, both under `queues`.
    use jadpo_std::receiving::{CloudflareQueue, QueuePlan, QueueSource};
    let received = [QueuePlan {
        connection: "warehouse_queue".into(),
        type_at: None,
        id_at: "id".into(),
        events: Vec::new(),
        store: "main".into(),
        source: QueueSource::Cloudflare(CloudflareQueue {
            queue: "warehouse-events".into(),
            dead_letter_queue: "warehouse-events-dead".into(),
        }),
    }];
    let both: serde_json::Value = serde_json::from_str(&workers::wrangler(&workers::Wrangler {
        queues: &received,
        ..file
    }))
    .expect("JSON");
    assert_eq!(
        both["queues"]["producers"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        both["queues"]["consumers"].as_array().map(Vec::len),
        Some(2)
    );
}

#[test]
fn external_identity_fetches_are_strictly_public_on_workers() {
    let written = workers::wrangler(&workers::Wrangler {
        app: "identity",
        deployable: "web",
        required: &[],
        hyperdrive: &[],
        d1: &[],
        tick_every_ms: None,
        public_identity: true,
        rate_limits: &[],
        queues: &[],
        producers: &[],
        sockets: false,
    });
    let config: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(
        config["compatibility_flags"],
        serde_json::json!(["global_fetch_strictly_public"])
    );
}
