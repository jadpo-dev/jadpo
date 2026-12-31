//! A journey's page on Workers (area 22, "Who sees what"; chunk PG6):
//! built for `Target.wasm` and served by workerd, one claim's page speaks
//! to each person as `jadpo dev` and a native deployable have it speak
//! (`drawn_people.rs`).

use std::path::Path;
use std::time::{Duration, Instant};

use jadpo_term::Environment;
use serde_json::Value;

use crate::components;
use crate::deployable::{apply, migrations};
use crate::drawn_choices;
use crate::drawn_files;
use crate::drawn_lists;
use crate::drawn_people::{PAGE, built, built_from, changed, reads_as_on_every_host};
use crate::drawn_photos;
use crate::drawn_sign_in;
use crate::page_reports;
use crate::page_script;
use crate::support::fake_smtp::FakeSmtp;

use super::{Database, Workerd, jadpo, jadpo_in};
use crate::drawn_payments;

#[test]
fn workerd_draws_a_page_for_each_person() {
    if !jadpo_test::live() {
        return;
    }
    let root = built("workers/pages", "wasm");
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    // Its pages have a script, which no feature gives one yet (chunk PG8).
    let environment = Environment::empty().with_page_script(&["ClaimMoney"]);
    jadpo_in(&root, &["build", "--json"], environment);
    let out = root.join("build/target/claims");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    reads_as_on_every_host(
        "http://kiosk",
        &|method, path, headers, body| {
            let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
            sent.extend(headers);
            let (status, _, bytes) = worker.exchange(method, path, &sent, body);
            (status, String::from_utf8(bytes).expect("text"))
        },
        &|sql| changed(&database.native, sql),
    );
    let get = |path: &str| got(&worker, path);
    let (_, head, html) = get(PAGE);
    page_script::has_it(&html, &head, &get);
}

/// General pages (chunk PG7): a list is searched and walked
/// (`drawn_lists.rs`).
#[test]
fn workerd_draws_a_list() {
    if !jadpo_test::live() {
        return;
    }
    let root = built_from("workers/lists", &drawn_lists::files(Some("wasm")));
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/recipes");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    drawn_lists::a_recipe_is_found_and_cooked(
        "http://kiosk",
        &|method, path, headers, body| {
            let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
            sent.extend(headers);
            let (status, _, bytes) = worker.exchange(method, path, &sent, body);
            (status, String::from_utf8(bytes).expect("text"))
        },
        &|sql| changed(&database.native, sql),
    );
}

/// Choices that depend on an earlier answer, and an agreed price (chunk
/// PG10): a coat is bought (`drawn_choices.rs`).
#[test]
fn workerd_sells_a_coat() {
    if !jadpo_test::live() {
        return;
    }
    let root = built_from("workers/choices", &drawn_choices::files(Some("wasm")));
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/coats");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    drawn_choices::a_coat_is_chosen_and_bought("http://kiosk", &|method, path, headers, body| {
        let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
        sent.extend(headers);
        let (status, _, bytes) = worker.exchange(method, path, &sent, body);
        (status, String::from_utf8(bytes).expect("text"))
    });
}

/// An app's own component (chunk PG8): a board is drawn and its errands moved
/// (`components.rs`).
#[test]
fn workerd_draws_a_component() {
    if !jadpo_test::live() {
        return;
    }
    let root = built_from("workers/components", &components::files(Some("wasm")));
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/errands");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    let send: components::Send<'_> = &|method, path, headers, body| {
        let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
        sent.extend(headers);
        let (status, _, bytes) = worker.exchange(method, path, &sent, body);
        // As it came, since a hash in it is told apart by its case.
        let head = worker.last_head.lock().expect("the last head").clone();
        (status, head, String::from_utf8(bytes).expect("text"))
    };
    let sql = |sql: &str| changed(&database.native, sql);
    components::a_board_is_drawn_and_its_errands_are_moved("http://kiosk", send, &sql);
    components::a_journey_and_a_long_list_have_components("http://kiosk", send, &sql);
}

/// A picture of each record, from a store with an address of its own
/// (`drawn_photos.rs`).
#[test]
fn workerd_shows_pictures() {
    if !jadpo_test::live() {
        return;
    }
    let root = built_from("workers/photos", &drawn_photos::files(true, Some("wasm")));
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/gallery");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let s3 = crate::support::fake_s3::FakeS3::start(
        drawn_photos::BUCKET,
        drawn_photos::KEY_ID,
        drawn_photos::SECRET,
    );
    let host = s3.address();
    let [site, at, key_id, secret] = drawn_photos::settings(&host);
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[
            ("DATABASE_URL", database.worker.as_str()),
            site,
            at,
            key_id,
            secret,
        ],
    );
    let send: components::Send<'_> = &|method, path, headers, body| {
        let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
        sent.extend(headers);
        let (status, _, bytes) = worker.exchange(method, path, &sent, body);
        // As it came, since a hash in it is told apart by its case.
        let head = worker.last_head.lock().expect("the last head").clone();
        (status, head, String::from_utf8(bytes).expect("text"))
    };
    let sql = |sql: &str| changed(&database.native, sql);
    drawn_photos::each_page_shows_its_picture(send, &sql, Some(&host), "http://kiosk");
}

/// A file sent from a page (area 22, "Sending a file"; chunk PG14), to a
/// store on S3 (`drawn_files.rs`).
#[test]
fn workerd_takes_a_file_from_a_page() {
    if !jadpo_test::live() {
        return;
    }
    let root = built_from("workers/files", &drawn_files::files(Some("wasm")));
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/club");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let s3 = crate::support::fake_s3::FakeS3::start(
        drawn_photos::BUCKET,
        drawn_photos::KEY_ID,
        drawn_photos::SECRET,
    );
    let host = s3.address();
    let [_, at, key_id, secret] = drawn_photos::settings(&host);
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[
            ("DATABASE_URL", database.worker.as_str()),
            at,
            key_id,
            secret,
        ],
    );
    let send: components::Send<'_> = &|method, path, headers, body| {
        let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
        sent.extend(headers);
        let (status, _, bytes) = worker.exchange(method, path, &sent, body);
        // As it came, since a hash in it is told apart by its case.
        let head = worker.last_head.lock().expect("the last head").clone();
        (status, head, String::from_utf8(bytes).expect("text"))
    };
    drawn_files::a_file_is_sent_to_s3(send, "http://kiosk", &s3);
}

/// Signing in from a page (chunk PG6b): an expense claim goes from its form
/// to its end (`drawn_sign_in.rs`).
#[test]
fn workerd_signs_people_in_from_a_page() {
    if !jadpo_test::live() {
        return;
    }
    let mail = FakeSmtp::start();
    let root = built_from(
        "workers/signing_in",
        &drawn_sign_in::files("wasm", mail.port),
    );
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/claims");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[
            ("DATABASE_URL", database.worker.as_str()),
            ("SITE", drawn_sign_in::SITE),
        ],
    );
    drawn_sign_in::a_claim_reaches_its_end(
        &|method, path, headers, body| {
            let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
            sent.extend(headers);
            let (status, head, bytes) = worker.exchange(method, path, &sent, body);
            (status, head, String::from_utf8(bytes).expect("text"))
        },
        &mail,
        &database.native,
    );
    // None of its pages needs a script, so it holds none.
    let get = |path: &str| got(&worker, path);
    let (_, head, html) = get("/sign-in");
    page_script::has_none(&html, &head, &get);
}

/// What a `GET` of `path` with nobody signed in answers: its status, its
/// head and its text.
fn got(worker: &Workerd, path: &str) -> (u16, String, String) {
    let (status, head, bytes) =
        worker.exchange("GET", path, &[("CF-Connecting-IP", "203.0.113.9")], "");
    (status, head, String::from_utf8(bytes).expect("text"))
}

/// What goes wrong on a page on Workers (area 17, "A page's report"; chunk
/// PG12): the workshop of `page_reports.rs` logs each fault's report once
/// from an isolate, and says nothing anybody typed.
#[test]
fn a_worker_reports_each_fault_on_a_page_once() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/page_reports");
    crate::sockets::write_at(&root, &page_reports::deployed_files("wasm"));
    crate::deployable::migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/workshop");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    changed(&database.native, &page_reports::repairs());
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    for (method, path, body) in page_reports::going_wrong() {
        for _ in 0..2 {
            let headers = [
                ("CF-Connecting-IP", "203.0.113.9"),
                ("Origin", "http://kiosk"),
                ("Content-Type", "application/x-www-form-urlencoded"),
            ];
            let (status, _, _) = worker.exchange(method, &path, &headers, body);
            assert_eq!(status, 500, "{method} {path}\n{}", worker.log());
        }
    }
    // The console's lines reach workerd's log as they are written.
    let until = Instant::now() + Duration::from_secs(30);
    while worker.events("operation.failed").len() < 8 {
        assert!(Instant::now() < until, "{}", worker.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    let reports = worker.events("request.recorded");
    assert_eq!(reports.len(), 4, "{reports:#?}");
    page_reports::says_what_was_done(&reports);
    page_reports::says_nothing_private(&worker.log());
}

/// Analytics on Workers (area 16, "Analytics"; chunk AN1): with nothing
/// written but the line, an isolate keeps what it answered.
#[test]
fn a_worker_keeps_what_it_answered() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/workers/analytics");
    crate::sockets::write_at(&root, &crate::analytics::deployed_files("wasm"));
    crate::deployable::migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/workshop");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    changed(&database.native, &page_reports::repairs());
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[("DATABASE_URL", database.worker.as_str())],
    );
    for (method, path) in crate::analytics::asked() {
        let mut headers = vec![("CF-Connecting-IP", "203.0.113.9")];
        headers.extend(crate::analytics::ASKED_WITH);
        let (status, _, _) = worker.exchange(method, &path, &headers, "");
        assert_eq!(status, 200, "{method} {path}\n{}", worker.log());
    }
    crate::analytics::kept_by_a_deployable(&database.native);
}

/// A button that leaves for a payment site (area 22, "Leaving for another
/// site"; chunk PG11) on Workers: as on `jadpo dev` (`drawn_payments.rs`).
#[test]
fn workerd_takes_someone_to_pay_and_back() {
    use drawn_payments::{Answered, PAY_KEY, PAY_SECRET, PAY_SITE, Till, header};
    if !jadpo_test::live() {
        return;
    }
    let till = Till::start();
    let root = drawn_payments::built("workers/payments", "wasm");
    if !root.join("migrations").exists() {
        jadpo(&root, &["migrate", "new", "initial"]);
    }
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let out = root.join("build/target/shop");
    let wrangler: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("wrangler.json")).expect("the Wrangler file"),
    )
    .expect("JSON");
    let database = Database::on_tcp();
    apply(&database.native, &migrations(&root));
    let worker = Workerd::start(
        &out,
        &wrangler,
        &[
            ("DATABASE_URL", database.worker.as_str()),
            ("PAY_HOST", till.url()),
            ("PAY_KEY", PAY_KEY),
            ("PAY_SITE", PAY_SITE),
            ("PAY_WEBHOOK_SECRET", PAY_SECRET),
        ],
    );
    drawn_payments::pays_as_on_every_host(
        "http://kiosk",
        &|method, path, headers, body| {
            let mut sent = vec![("CF-Connecting-IP", "203.0.113.9")];
            sent.extend(headers);
            let (status, head, bytes) = worker.exchange(method, path, &sent, body);
            Answered {
                status,
                location: header(&head, "location"),
                policy: header(&head, "content-security-policy"),
                body: String::from_utf8(bytes).expect("text"),
            }
        },
        &till,
        &|sql| changed(&database.native, sql),
    );
}
