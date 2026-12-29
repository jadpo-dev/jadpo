//! A person's erasure on Workers (area 15, "What erasure doesn't rewrite";
//! chunk P4c): a desk built for `Target.wasm` erases a member through its
//! routes, their ticket in another store and the log written after the
//! commit in a database of its own; a restore of `main`, which leaves the
//! log, brings them back; and the next
//! isolate erases them again before it answers anything, saying so, though
//! never while one of its stores is behind the build, while a start with
//! nothing to do says nothing.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::deployable::{apply, rows};

use super::{Database, Workerd, jadpo};

const APPLICATION: &str = "    connections: {
        limits: {
            driver: Driver.cloudflare_rate_limits
            namespace: 1001
        }
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        archive: {
            driver: Driver.postgres
            url: config.archive_url
        }
        erasures: {
            driver: Driver.postgres
            url: config.erasures_url
        }
    }
    rate_limits: {
        store: limits
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
    deployables: {
        desk: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.wasm
        }
    }
";

const CONFIG: &str =
    "    database_url: PostgresUrl\n    archive_url: PostgresUrl\n    erasures_url: PostgresUrl\n";

fn project() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/erased-desk");
    let _ = std::fs::remove_dir_all(root.join("database"));
    for (path, text) in crate::erasure_stores::served_files(APPLICATION, CONFIG) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        jadpo(&root, args);
    }
    root
}

#[test]
fn an_isolate_replays_the_log_before_it_answers() {
    if !jadpo_test::live() {
        return;
    }
    let root = project();
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/desk");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");

    let (main, archive, erasures) = (Database::on_tcp(), Database::on_tcp(), Database::on_tcp());
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main.native, &steps["main"]);
    apply(&archive.native, &steps["archive"]);
    apply(&erasures.native, &steps["erasures"]);
    let bindings = [
        ("DATABASE_URL", main.worker.as_str()),
        ("ARCHIVE_URL", archive.worker.as_str()),
        ("ERASURES_URL", erasures.worker.as_str()),
    ];
    let worker = Workerd::start(&out, &wrangler, &bindings);
    let (status, body) = worker.send("POST", "/members", &[], r#"{"handle":"ada"}"#);
    assert_eq!(status, 201, "{body}\n{}", worker.log());
    let joined: Value = serde_json::from_str(&body).expect("JSON");
    let id = joined["id"].as_str().expect("an id").to_string();
    let ticket = format!(r#"{{"owner_id":"{id}","title":"The heating"}}"#);
    let (status, body) = worker.send("POST", "/members/tickets", &[], &ticket);
    assert_eq!(status, 201, "{body}\n{}", worker.log());
    let (status, body) = worker.send("POST", &format!("/members/{id}/close"), &[], "");
    assert_eq!(status, 200, "{body}\n{}", worker.log());
    assert!(rows(&main.native, "SELECT id::text FROM member").is_empty());
    // Its subscribers, once `waitUntil` has run them.
    let waited = std::time::Instant::now();
    while rows(&erasures.native, "SELECT entity FROM jadpo_erasure_log").is_empty()
        || !rows(&archive.native, "SELECT id::text FROM ticket").is_empty()
    {
        assert!(
            waited.elapsed() < std::time::Duration::from_secs(30),
            "no entry: {}",
            worker.log()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    drop(worker);

    // A restore of `main`, which leaves the log.
    rows(
        &main.native,
        &format!("INSERT INTO member (id, handle) VALUES ('{id}', 'ada')"),
    );
    // Another store is behind the build, and the log isn't replayed, which
    // writes, until every store has been found current.
    rows(
        &archive.native,
        "ALTER TABLE jadpo_migrations RENAME TO held_back",
    );
    let restarted = Workerd::start(&out, &wrangler, &bindings);
    let (status, body) = restarted.send("POST", "/members", &[], r#"{"handle":"bob"}"#);
    assert_eq!(status, 503, "{body}\n{}", restarted.log());
    let refused = restarted.events("runtime.");
    let [refused] = refused.as_slice() else {
        panic!("one event: {refused:?}");
    };
    assert_eq!(refused["event"], "runtime.startup_failed", "{refused}");
    assert_eq!(refused["problems"][0]["store"], "archive", "{refused}");
    assert_eq!(
        rows(&main.native, "SELECT handle FROM member"),
        [["ada".to_string()]]
    );
    rows(
        &archive.native,
        "ALTER TABLE held_back RENAME TO jadpo_migrations",
    );
    let (status, body) = restarted.send("POST", "/members", &[], r#"{"handle":"bob"}"#);
    assert_eq!(status, 201, "{body}\n{}", restarted.log());
    let left = rows(&main.native, "SELECT handle FROM member");
    assert_eq!(left, [["bob".to_string()]], "{}", restarted.log());
    assert!(
        restarted.log().contains("runtime.erasures_replayed"),
        "{}",
        restarted.log()
    );
    drop(restarted);

    // Nothing to do: nothing said.
    let quiet = Workerd::start(&out, &wrangler, &bindings);
    let (status, body) = quiet.send("POST", "/members", &[], r#"{"handle":"cy"}"#);
    assert_eq!(status, 201, "{body}\n{}", quiet.log());
    assert!(
        !quiet.log().contains("runtime.erasures_replayed"),
        "{}",
        quiet.log()
    );
}

/// A Worker serves the erasure log to the backup service's own key (area
/// 15, "What a backup service reads"; chunk O5), as a native deployable
/// does: no key is refused, the key reads each entry's three fields.
#[test]
fn an_isolate_serves_the_log_to_the_backup_services_key() {
    if !jadpo_test::live() {
        return;
    }
    use crate::erasure_stores::{READER_KEY, assert_page};
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/erasure-reader-desk");
    let _ = std::fs::remove_dir_all(root.join("database"));
    let application = APPLICATION.replace(
        "            store: erasures\n",
        "            store: erasures\n            reader: config.erasure_log_reader\n",
    );
    let config = format!("{CONFIG}    erasure_log_reader: SigningKey\n");
    for (path, text) in crate::erasure_stores::served_files(&application, &config) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        jadpo(&root, args);
    }
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/desk");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    assert!(
        wrangler["secrets"]["required"]
            .to_string()
            .contains("ERASURE_LOG_READER"),
        "{wrangler}"
    );
    let (main, archive, erasures) = (Database::on_tcp(), Database::on_tcp(), Database::on_tcp());
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main.native, &steps["main"]);
    apply(&archive.native, &steps["archive"]);
    apply(&erasures.native, &steps["erasures"]);
    let id = "0190f4c2-6a8b-7c3d-9e1f-2a4b6c8d0e1f";
    rows(
        &erasures.native,
        &format!(
            "INSERT INTO jadpo_erasure_log (entity, person_id, erased_at) VALUES ('Member', '{id}', '2026-11-29T10:15:00Z')"
        ),
    );
    let bindings = [
        ("DATABASE_URL", main.worker.as_str()),
        ("ARCHIVE_URL", archive.worker.as_str()),
        ("ERASURES_URL", erasures.worker.as_str()),
        ("ERASURE_LOG_READER", READER_KEY),
    ];
    let worker = Workerd::start(&out, &wrangler, &bindings);
    let (status, body) = worker.send("GET", "/privacy/erasure-log", &[], "");
    assert_eq!(status, 401, "{body}\n{}", worker.log());
    assert!(!body.contains(id), "{body}");
    let bearer = format!("Bearer {READER_KEY}");
    let (status, body) = worker.send(
        "GET",
        "/privacy/erasure-log",
        &[("authorization", bearer.as_str())],
        "",
    );
    assert_eq!(status, 200, "{body}\n{}", worker.log());
    let page: Value = serde_json::from_str(&body).expect("JSON");
    assert_page(&page, &[id], false);
    assert_eq!(page["entries"][0]["erased_at"], "2026-11-29T10:15:00Z");
}
