//! An app's data moves from one release of Jadpo to the next (area 5,
//! "Migrations"). Each `fixtures/released-<version>/` is a project as that
//! release left it: its migration and records as the release wrote them,
//! `database.sql`, a dump of the database after it seeded and called the
//! app, stopped while it was handling an event, and `crates.json`, what its
//! `jadpo call all_crates` answered.
//!
//! This release must check the project, need no decision to migrate the
//! database, read every record as that release did, handle the event once
//! and keep writing. A folder is added for each release that changes what a
//! database holds, and none is ever edited: a change that needs one edited
//! breaks someone's app.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_test::host::Harness;

use crate::leaving::{database, jadpo, psql_rows, psql_run, write};

/// Each release's folder.
fn released() -> Vec<PathBuf> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut found: Vec<PathBuf> = fs::read_dir(fixtures)
        .expect("the fixtures")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("released-"))
        })
        .collect();
    found.sort();
    assert!(!found.is_empty());
    found
}

#[test]
fn a_database_an_earlier_release_left_is_read_migrated_and_written() {
    if !jadpo_test::live() {
        return;
    }
    for fixture in released() {
        let release = fixture
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let Some(address) = database("released") else {
            return;
        };
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&release);
        let _ = fs::remove_dir_all(&root);
        for (path, text) in crate::jwk_upgrade::files(&fixture) {
            write(&root, &path, &text);
        }
        write(&root, ".env.local", &format!("DATABASE_URL={address}\n"));
        let dump = fixture.join("database.sql");
        psql_run(&address, &["-f", &dump.to_string_lossy()]);

        let runs = |args: &[&str]| {
            let output = jadpo(&root, args);
            assert_eq!(
                output.code, 0,
                "{release}: {args:?}: {}{}",
                output.stdout, output.stderr
            );
            output.stdout
        };
        // What this release keeps in a database that the earlier one
        // didn't, in a migration that asks nothing, and its checks.
        runs(&["migrate", "new", "upgrade"]);
        runs(&["records", "update"]);
        runs(&["check"]);
        runs(&["migrate", "apply"]);

        // Every record reads as the earlier release read it.
        let kept = fs::read_to_string(fixture.join("crates.json")).expect("its answer");
        assert_eq!(runs(&["call", "all_crates"]).trim(), kept.trim());

        // The event it was handling when it stopped is handled, once.
        let sold = "SELECT label, count(n.id) FROM crate c LEFT JOIN buyer_note n ON n.crate_id = c.id GROUP BY label ORDER BY label";
        assert_eq!(
            psql_rows(&address, sold),
            ["Beans|1", "Leeks|0", "Plums|1"],
            "{release}"
        );
        let loaded = jadpo_db::load(&root);
        let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
        // An hour after it stopped, within the day an event is tried for.
        let left = &psql_rows(
            &address,
            "SELECT (extract(epoch FROM max(last_tried_at)) * 1000)::bigint FROM jadpo_deliveries",
        )[0];
        let later = left.parse::<i64>().expect("a time") + 3_600_000;
        let host = Harness::postgres(&address).at(later).random_from(0);
        let runtime = Runtime::new().expect("a runtime");
        for minute in 0..2 {
            let now = later + minute * 60_000;
            host.set_now(now);
            let ticked = runtime.block_on(jadpo_runtime::schedules::tick(&program, &host, now));
            assert!(ticked.problems.is_empty(), "{release}: {ticked:?}");
        }
        assert_eq!(
            psql_rows(&address, sold),
            ["Beans|1", "Leeks|1", "Plums|1"],
            "{release}"
        );

        // It writes on, and what the database held is still held to.
        let input = |label: &str| {
            format!(
                r#"{{"label":"{label}","price":{{"amount":120,"currency":"GBP"}},"away":{{"value":"800","unit":"metre"}}}}"#
            )
        };
        runs(&["call", "add_crate", "--input", &input("Kale")]);
        let taken = jadpo(&root, &["call", "add_crate", "--input", &input("Leeks")]);
        let said = format!("{}{}", taken.stdout, taken.stderr);
        assert!(said.contains("label_taken"), "{release}: {said}");

        // The next change to the app migrates from the earlier release's
        // snapshot, and does only that.
        let entity = root.join("domains/stall/entities/buyer_note.jadpo");
        let text = fs::read_to_string(&entity).expect("the entity");
        fs::write(
            &entity,
            text.replacen("    words:", "    stars: Int?\n    words:", 1),
        )
        .expect("write");
        let action = root.join("domains/stall/actions/note_sale.jadpo");
        let text = fs::read_to_string(&action).expect("the action");
        fs::write(
            &action,
            text.replacen(
                "            words:",
                "            stars: none\n            words:",
                1,
            ),
        )
        .expect("write");
        runs(&["migrate", "new", "add_stars"]);
        runs(&["migrate", "apply"]);
        assert_eq!(
            psql_rows(&address, "SELECT count(*), count(stars) FROM buyer_note"),
            ["3|0"],
            "{release}"
        );
    }
}
