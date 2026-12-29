//! A journey's page on Workers (area 22, "Who sees what"; chunk PG6):
//! built for `Target.wasm` and served by workerd, one claim's page speaks
//! to each person as `jadpo dev` and a native deployable have it speak
//! (`drawn_people.rs`).

use serde_json::Value;

use crate::deployable::{apply, migrations};
use crate::drawn_choices;
use crate::drawn_lists;
use crate::drawn_people::{built, built_from, changed, reads_as_on_every_host};
use crate::drawn_sign_in;
use crate::support::fake_smtp::FakeSmtp;

use super::{Database, Workerd, jadpo};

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
}
