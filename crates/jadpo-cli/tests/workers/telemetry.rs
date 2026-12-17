//! Telemetry from a Worker (area 16, "Telemetry" and "When the collector
//! can't be reached"; chunks O1 and O6): the greeter of `telemetry.rs`,
//! built for `Target.wasm` and served by workerd, sends the collector
//! double on this machine what `jadpo dev --export-telemetry` and a native
//! deployable send it. Then the collector goes down: every request is
//! answered, the isolate keeps the payloads in its memory, and it sends
//! them once the collector is back.
//!
//! A household's background work (chunk O7) is sent from a Worker's cron
//! too: its schedules' runs, its delivery, the tick's metrics and its
//! alert, as a native deployable's `tick` command sends them.

use std::path::Path;

use serde_json::Value;

use crate::deployable::{apply, migrations};

use super::{Database, Workerd, jadpo, now_ms};

/// The greeter as a Worker: its rate limits counted by Cloudflare's
/// binding, its endpoint a setting, its logs from `LogLevel.info`.
const APPLICATION: &str = "application {\n    connections: {\n        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n    }\n    rate_limits: {\n        store: limits\n    }\n    telemetry: {\n        endpoint: config.collector\n        send: {\n            logs: LogLevel.info\n        }\n    }\n    deployables: {\n        greeter: {\n            serves: [main]\n            target: Target.wasm\n        }\n    }\n}\n";

#[test]
fn a_worker_sends_its_telemetry_and_keeps_it_while_the_collector_is_down() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/telemetry");
    crate::telemetry::project_at(&root, APPLICATION);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/greeter");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let collector = crate::telemetry::Collector::start();
    let worker = Workerd::start(&out, &wrangler, &[("COLLECTOR", &collector.address)]);
    crate::telemetry::reaches_the_collector(&collector, |method, path, headers, body| {
        worker.send(method, path, headers, body).0
    });
    let traces = collector.received();
    let trace = traces
        .iter()
        .find(|one| one.path == "/v1/traces")
        .expect("a trace");
    assert!(trace.body.contains("\"wasm\""), "{}", trace.body);
    crate::telemetry::outlasts_an_outage(&collector, None, |method, path, headers, body| {
        worker.send(method, path, headers, body).0
    });
}

/// Background work in telemetry under workerd (area 16, "What is sent";
/// area 12, "Watching schedules"; chunk O7): the household of
/// `background_telemetry.rs`, built for `Target.wasm`, sends from its cron
/// what a native deployable's `tick` command sends, in the cron's own
/// invocation.
#[test]
fn a_workers_cron_sends_its_background_work_to_the_collector() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/background-telemetry");
    crate::background_telemetry::project_at(&root, crate::background_telemetry::WORKER);
    crate::deployable::migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/household");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let collector = crate::telemetry::Collector::start();
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[
            ("DATABASE_URL", &database.worker),
            ("COLLECTOR", &collector.address),
        ],
    );
    crate::background_telemetry::reaches_the_collector(
        &collector,
        &database.native,
        &database.worker,
        || {
            // A cron at the end of its minute ticks once.
            assert_eq!(
                worker.scheduled(now_ms() - 59_000),
                "ok",
                "{}",
                worker.log()
            );
        },
    );
    let traces = collector.received();
    let trace = traces
        .iter()
        .find(|one| one.path == "/v1/traces")
        .expect("a trace");
    assert!(trace.body.contains("\"wasm\""), "{}", trace.body);
}
