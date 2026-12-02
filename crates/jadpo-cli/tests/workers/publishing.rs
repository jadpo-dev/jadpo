//! Publishing to Cloudflare Queues from a Worker (area 12, "Publishing
//! events outward"; area 11, "The Cloudflare Queues driver"; area 14, "The
//! Wrangler file"; chunk J5): the dispatch desk of `publishing.rs`, built
//! for Workers, publishes `ParcelPacked` through a connection with
//! `driver: Driver.cloudflare_queues` naming a queue and no dead-letter
//! queue. Its Wrangler file names the queue's producer by Wrangler's own
//! setting names, which Wrangler's `deploy --dry-run` accepts without a
//! warning or a network call. Under workerd, whose producer binding sends
//! each message to the test's cron in place of Cloudflare, the event
//! reaches the queue once the action that emits it commits: one message,
//! sent as JSON, holding the event's id, its type, its payload and the
//! trace context of the work that delivered it. A send the queue refuses
//! leaves the delivery to be tried again, and the retry sends the same id.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jadpo_term::Environment;
use serde_json::{Value, json};

use super::{Database, Workerd, apply, jadpo, jadpo_in, migrations, now_ms, rows};

const APP: &str = "use dispatch/events { ParcelPacked }

application {
    connections: {
        limits: {
            driver: Driver.cloudflare_rate_limits
            namespace: 1001
        }
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        partner_queue: {
            driver: Driver.cloudflare_queues
            queue: \"parcel-events\"
        }
    }
    rate_limits: {
        store: limits
    }
    publishing: {
        partner_queue: {
            events: [ParcelPacked]
        }
    }
    deployables: {
        desk: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.wasm
        }
    }
}
";

const CONFIG: &str = "config {
    /// The dispatch desk's database.
    database_url: PostgresUrl
}
";

/// The Hyperdrive configuration's id the build is given, as Wrangler
/// requires one.
const HYPERDRIVE_ID: &str = "c020574a5623407bbe0ccd192bab9545";

/// The desk, written where its build is kept between runs, with its
/// migration.
fn desk() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/queue-publishing");
    for (path, text) in crate::publishing::files() {
        let text = match path.as_str() {
            "app.jadpo" => APP.to_string(),
            "config.jadpo" => CONFIG.to_string(),
            _ => text,
        };
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            fs::write(&path, text).expect("written");
        }
    }
    crate::deployable::migrated(&root);
    jadpo(&root, &["records", "update"]);
    root
}

#[test]
fn an_event_a_worker_publishes_reaches_its_queue() {
    let root = desk();
    jadpo_in(
        &root,
        &["build", "--json"],
        Environment::empty().with_var("JADPO_HYPERDRIVE_DATABASE_URL", HYPERDRIVE_ID),
    );
    let out = root.join("build/target/desk");
    let wrangler: Value = serde_json::from_str(
        &fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    // The queue's producer, by Wrangler's setting names, and no consumer.
    assert_eq!(
        wrangler["queues"],
        json!({ "producers": [{ "queue": "parcel-events", "binding": "PARTNER_QUEUE" }] }),
        "{wrangler}"
    );

    // Wrangler accepts the file as it is, with no account and no network.
    let dry = super::queues::dry_run(&out);
    assert!(dry.contains("--dry-run: exiting now."), "{dry}");
    for refused in ["WARNING", "ERROR", "jadpo-offline:"] {
        assert!(!dry.contains(refused), "{refused} in:\n{dry}");
    }

    if !jadpo_test::live() {
        return;
    }
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(&out, &wrangler, &[("DATABASE_URL", &database.worker)]);
    let queued = || -> Vec<Value> {
        worker
            .ask_cron("/queued")
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let wait_for = |count: usize| {
        let until = Instant::now() + Duration::from_secs(60);
        while queued().len() < count {
            assert!(Instant::now() < until, "nothing queued:\n{}", worker.log());
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    // Once the packing commits, its event reaches the queue, after the
    // response, as one JSON message.
    let (status, body) = worker.send(
        "POST",
        "/parcels",
        &[("CF-Connecting-IP", "203.0.113.9")],
        r#"{"label":"Blue box"}"#,
    );
    assert_eq!(status, 201, "{body}\n{}", worker.log());
    wait_for(1);
    let messages = queued();
    let [message] = messages.as_slice() else {
        panic!("one message: {messages:?}");
    };
    assert_eq!(message["format"], "json", "{message}");
    let sent: Value =
        serde_json::from_str(message["body"].as_str().expect("a body")).expect("JSON");
    let outbox = || {
        rows(
            &database.native,
            "SELECT \"id\"::text FROM \"jadpo_outbox\" ORDER BY \"emitted_at\"",
        )
    };
    assert_eq!(sent["id"], outbox()[0][0].as_str(), "{sent}");
    assert_eq!(sent["type"], "dispatch.ParcelPacked", "{sent}");
    assert_eq!(sent["data"]["label"], "Blue box", "{sent}");
    assert!(sent["data"]["packed_at"].is_string(), "{sent}");
    // A span of the trace the packing emitted it in, kept with its outbox
    // row.
    let traceparent = sent["traceparent"].as_str().expect("the trace context");
    let emitted = rows(
        &database.native,
        "SELECT \"traceparent\" FROM \"jadpo_outbox\" ORDER BY \"emitted_at\" LIMIT 1",
    );
    let emitted = &emitted[0][0];
    assert_eq!(
        traceparent.get(..36),
        emitted.get(..36),
        "{traceparent} {emitted}"
    );
    assert_ne!(traceparent, emitted.as_str(), "a span of its own");
    let delivered = || {
        rows(
            &database.native,
            "SELECT d.\"status\", d.\"attempts\"::text FROM \"jadpo_deliveries\" d JOIN \"jadpo_outbox\" o ON o.\"id\" = d.\"outbox_id\" WHERE d.\"subscriber\" LIKE 'publish %' ORDER BY o.\"emitted_at\"",
        )
    };
    assert_eq!(
        delivered(),
        vec![vec!["succeeded".to_string(), "1".to_string()]]
    );

    // A send the queue refuses is tried again, at least once, under the
    // same id.
    worker.ask_cron("/refuse?count=1");
    let (status, body) = worker.send(
        "POST",
        "/parcels",
        &[("CF-Connecting-IP", "203.0.113.9")],
        r#"{"label":"Red box"}"#,
    );
    assert_eq!(status, 201, "{body}\n{}", worker.log());
    let until = Instant::now() + Duration::from_secs(60);
    // Its first attempt ends given back, to be tried again.
    let refused = vec!["pending".to_string(), "1".to_string()];
    while delivered().get(1) != Some(&refused) {
        assert!(
            Instant::now() < until,
            "{:?}\n{}",
            delivered(),
            worker.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(queued().len(), 1, "the refused send kept nothing");
    // Its wait over, the minute's tick sends it again.
    rows(
        &database.native,
        "UPDATE \"jadpo_deliveries\" SET \"next_attempt_at\" = now() - interval '1 second' WHERE \"status\" = 'pending' RETURNING \"id\"::text",
    );
    assert_eq!(worker.scheduled(now_ms()), "ok", "{}", worker.log());
    wait_for(2);
    let resent: Value =
        serde_json::from_str(queued()[1]["body"].as_str().expect("a body")).expect("JSON");
    assert_eq!(resent["id"], outbox()[1][0].as_str(), "{resent}");
    assert_eq!(resent["data"]["label"], "Red box", "{resent}");
    assert_eq!(
        delivered()[1],
        vec!["succeeded".to_string(), "2".to_string()]
    );
}
