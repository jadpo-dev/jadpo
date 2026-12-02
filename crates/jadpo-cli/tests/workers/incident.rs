//! The page's fault and incident screen from a Worker (area 17; chunk
//! E0e): the shop of `incident.rs`, built for WebAssembly from its first
//! commit and served by workerd, answers the overflowing order 500 and
//! logs the fault with its `.jadpo` frames, mapped by the runtime as the
//! native deployable maps them; after the code has changed and been
//! renamed, `jadpo incident` explains that line of the Worker's log as
//! area 17 shows.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::incident::{
    OVERFLOWING, changed_since, expected, explained, head, logged_fault, project_at,
};

use super::{Workerd, jadpo};

#[test]
fn a_workers_fault_is_explained_after_the_code_has_changed() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/incident");
    project_at(&root, "wasm");
    let commit = head(&root);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/shop");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let worker = Workerd::start(&out, &wrangler, &[]);
    let (status, body) = worker.send("POST", "/orders", &[], OVERFLOWING);
    assert_eq!(status, 500, "{body}\n{}", worker.log());
    assert!(body.contains("internal_fault"), "{body}");
    // The console's lines reach workerd's log as they are written.
    let until = Instant::now() + Duration::from_secs(30);
    let fault = loop {
        if let Some(fault) = worker.events("operation.failed").into_iter().next() {
            break fault;
        }
        assert!(Instant::now() < until, "no fault logged:\n{}", worker.log());
        std::thread::sleep(Duration::from_millis(50));
    };
    logged_fault(&fault, "wasm", &commit);
    // The line as the Worker's log holds it, among the others.
    let log = worker.log();
    drop(worker);
    changed_since(&root);
    let output = explained(&root, &log);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let build = fault["build"].as_str().expect("its build");
    let request = fault["request_id"].as_str().expect("its request");
    let path = fault["path"].as_str().expect("its path");
    assert_eq!(output.stdout, expected(build, &commit, request, path));
}
