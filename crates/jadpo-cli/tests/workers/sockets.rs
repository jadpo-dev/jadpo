//! WebSockets on Workers (area 7, "Where it runs"; chunk WS3): the hubs of
//! `sockets.rs` and `channels.rs`, built for `Target.wasm` and served by
//! workerd, do what they do on `jadpo dev` and natively, each socket held
//! by the Durable Object for its channel's key with Cloudflare's WebSocket
//! hibernation. A device signs in with its key, its report answered, its
//! repeat answered the same, its pings answered, and its socket closed
//! with 1008 within a minute of the key's revocation by the object's
//! alarm, its `opened:` and `closed:` run in the object; and a lamp's
//! socket hears its own commands once they commit, handed to its key's
//! object in `waitUntil`, none of a switch that rolled back, a long one
//! whole, and is closed with 1008 within a minute of its hub giving it
//! away. The Wrangler file binds the object and creates its class
//! SQLite-backed, which `wrangler deploy --dry-run` accepts.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::deployable::{apply, migrations};

use jadpo_term::Environment;

use super::{Database, Workerd, jadpo};

/// The Hyperdrive configuration the build is given for the database.
const HYPERDRIVE_ID: &str = "c020574a5623407bbe0ccd192bab9545";

/// `application { }` as a Worker runs it: the native deployable's, its
/// one deployable, `deployable`, built for Workers, its rate limits
/// counted by Cloudflare's binding.
fn on_workers(application: &str, deployable: &str) -> String {
    let marker = "        }\n    }\n}\n\nprincipal";
    assert!(application.contains(marker), "{application}");
    application
        .replacen(
            "    connections: {\n",
            "    connections: {\n        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            1,
        )
        .replacen(
            marker,
            &format!(
                "        }}\n    }}\n    rate_limits: {{\n        store: limits\n    }}\n    deployables: {{\n        {deployable}: {{\n            serves: [main]\n            target: Target.wasm\n        }}\n    }}\n}}\n\nprincipal"
            ),
            1,
        )
}

/// The project at `target/jadpo-compiled/workers/<name>`, its files
/// `files`, built: its folder and its Worker's, `deployable`'s.
fn built(name: &str, deployable: &str, files: Vec<(&'static str, String)>) -> (PathBuf, PathBuf) {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers")
        .join(name);
    // The build stays between runs, the project is written afresh.
    let _ = fs::remove_dir_all(root.join("domains"));
    let mut files = files;
    files.push(("config.jadpo", crate::sockets::NATIVE_CONFIG.to_string()));
    crate::sockets::write_at(&root, &files);
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    // Its database's Hyperdrive configuration, without which Wrangler
    // refuses the file.
    super::jadpo_in(
        &root,
        &["build", "--json"],
        Environment::empty().with_var("JADPO_HYPERDRIVE_DATABASE_URL", HYPERDRIVE_ID),
    );
    let out = root.join("build/target").join(deployable);
    (root, out)
}

/// The Wrangler file in `out`, which binds the sockets' object and creates
/// its class SQLite-backed.
fn wrangler(out: &Path) -> Value {
    let wrangler: Value = serde_json::from_str(
        &fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    assert_eq!(
        wrangler["durable_objects"],
        json!({"bindings": [{"name": "JADPO_SOCKETS", "class_name": "JadpoSockets"}]}),
        "{wrangler}"
    );
    assert_eq!(
        wrangler["migrations"],
        json!([{"tag": "jadpo-sockets-1", "new_sqlite_classes": ["JadpoSockets"]}]),
        "{wrangler}"
    );
    let shim = fs::read_to_string(out.join("worker.mjs")).expect("the shim");
    assert!(
        shim.contains("export class JadpoSockets extends DurableObject {"),
        "{shim}"
    );
    wrangler
}

/// WS1's done-when under workerd: a device signs in with its key, reports,
/// repeats, pings and is closed with 1008 within a minute of its key's
/// revocation, its `opened:` and `closed:` marking its lamp online and
/// offline, as natively (`deployable.rs`) and on `jadpo dev`.
#[test]
fn workerd_holds_a_devices_socket_and_closes_it_once_revoked() {
    let application = on_workers(crate::sockets::NATIVE_APPLICATION, "lamps");
    let (root, out) = built("sockets", "lamps", crate::sockets::files(&application));
    let wrangler = wrangler(&out);
    // Wrangler accepts the file, its object's binding and its migration,
    // with no account and no network.
    let dry = super::queues::dry_run(&out);
    assert!(dry.contains("--dry-run: exiting now."), "{dry}");
    assert!(dry.contains("JADPO_SOCKETS"), "{dry}");
    for refused in ["WARNING", "ERROR", "jadpo-offline:"] {
        assert!(!dry.contains(refused), "{refused} in:\n{dry}");
    }
    if !jadpo_test::live() {
        return;
    }
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    let address = format!("127.0.0.1:{}", worker.port);
    let ran = std::panic::catch_unwind(|| {
        crate::sockets::a_device_reports_repeats_and_is_closed_once_revoked(&address);
    });
    if let Err(failed) = ran {
        eprintln!("workerd's log:\n{}", worker.log());
        std::panic::resume_unwind(failed);
    }
}

/// WS2's done-when under workerd: a lamp's socket hears its own commands
/// once they commit, none of a switch that rolled back, one too long for
/// `NOTIFY` whole, another hub is refused it, and it is closed with 1008
/// within a minute of its hub giving it away, as two native servers on
/// one database do (`deployable.rs`).
#[test]
fn workerd_sends_a_lamp_its_commands_through_its_object() {
    if !jadpo_test::live() {
        return;
    }
    let application = on_workers(crate::channels::NATIVE_APPLICATION, "commands");
    let (root, out) = built("channels", "commands", crate::channels::files(&application));
    let wrangler = wrangler(&out);
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    let address = format!("127.0.0.1:{}", worker.port);
    let ran = std::panic::catch_unwind(|| {
        crate::channels::lamps_hear_their_commands(&address, &address);
    });
    if let Err(failed) = ran {
        eprintln!("workerd's log:\n{}", worker.log());
        std::panic::resume_unwind(failed);
    }
}
