//! Telemetry from a Worker (area 16, "Telemetry" and "When the collector
//! can't be reached"; chunks O1 and O6): the greeter of `telemetry.rs`,
//! built for `Target.wasm` and served by workerd, sends the collector
//! double on this machine what `jadpo dev --export-telemetry` and a native
//! deployable send it. Then the collector goes down: every request is
//! answered, the isolate keeps the payloads in its memory, and it sends
//! them once the collector is back.

use std::path::Path;

use serde_json::Value;

use super::{Workerd, jadpo};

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
