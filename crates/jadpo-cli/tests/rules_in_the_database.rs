//! A field's rules in the database (area 5, "A field's rules in the
//! database"; chunk Q3c): each field's variants, bounds and lengths are
//! held by a `CHECK` constraint, as its type is. A change that allows more
//! widens the check in its own migration; a refit keeps the check it had,
//! since a server still on the old build may write a value the narrower
//! rule refuses, and the next migration made after it carries the
//! narrower one, added `NOT VALID` and then proved. Applying is refused,
//! naming the count, while stored values break it. The live tests need
//! PostgreSQL, which `JADPO_SKIP_POSTGRES=1` skips.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_runtime::{Database as _, SqlValue};
use jadpo_term::Environment;

use crate::support;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rules-q3c-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut output = run(&args, &Environment::empty().with_cwd(cwd));
    output.stdout = support::without_run_time(&output.stdout);
    output
}

fn ok(out: &Output) {
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
}

fn latest(root: &Path) -> String {
    let mut names: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names.pop().expect("a migration")
}

fn sql(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join(format!("database/migrations/{name}/postgres.sql")))
        .expect("postgres.sql")
}

/// Runs `sql`, `Err` with PostgreSQL's refusal when it fails.
fn statement(url: &str, sql: &str) -> Result<(), String> {
    let store = jadpo_host_native::postgres(url).expect("store");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        match transaction.batch(sql).await {
            Ok(()) => {
                transaction.commit().await.expect("commit");
                Ok(())
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(format!("{error:?}"))
            }
        }
    })
}

fn rows(url: &str, sql: &str) -> Vec<Vec<String>> {
    let store = jadpo_host_native::postgres(url).expect("store");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        let rows = transaction.query(sql, &[]).await.expect("query");
        transaction.commit().await.expect("commit");
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        SqlValue::Text(text) => text,
                        SqlValue::Int8(n) => n.to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    })
}

const STARS: &str = "domains/workshop/types/stars.jadpo";
const TOOL: &str = "domains/workshop/entities/tool.jadpo";

fn stars(max: u32) -> String {
    format!("/// How well a tool works.\ntype Stars = Int {{\n    min: 1\n    max: {max}\n}}\n")
}

const TOOL_FIELDS: &str = "use workshop/types { Stars }\n\nentity Tool {\n    id: Uuid\n    name: Text {\n        max_length: 40\n    }\n    stars: Stars\n";

fn tool(more: &str) -> String {
    format!("{TOOL_FIELDS}{more}}}\n")
}

/// A workshop whose first migration made `Tool`, its stars from 1 to 5.
fn workshop(name: &str) -> PathBuf {
    let root = folder(name);
    write(&root, "app.jadpo", "application {}\n");
    write(&root, STARS, &stars(5));
    write(&root, TOOL, &tool(""));
    ok(&jadpo(&root, &["migrate", "new", "initial"]));
    root
}

#[test]
fn a_new_tables_fields_hold_their_rules_as_checks() {
    let root = workshop("initial");
    let initial = sql(&root, &latest(&root));
    for line in [
        "ALTER TABLE \"tool\" ADD CONSTRAINT \"tool_name_rules\" CHECK (char_length(\"name\") <= 40);",
        "ALTER TABLE \"tool\" ADD CONSTRAINT \"tool_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 5);",
    ] {
        assert!(initial.contains(line), "{line}\n{initial}");
    }
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server
        .create_database("rules_q3c_initial")
        .expect("database");
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    statement(
        &url,
        "INSERT INTO tool (id, name, stars) VALUES (gen_random_uuid(), 'Spade', 4)",
    )
    .expect("a tool its rules allow");
    let refused = statement(
        &url,
        "INSERT INTO tool (id, name, stars) VALUES (gen_random_uuid(), 'Rake', 9)",
    )
    .expect_err("the database holds the rule");
    assert!(refused.contains("tool_stars_rules"), "{refused}");
}

#[test]
fn a_refit_keeps_its_check_until_the_next_migration_which_is_refused_while_values_break_it() {
    let root = workshop("refit");
    // A refit: stars from 1 to 3, the records stored above it given 3.
    write(&root, STARS, &stars(3));
    ok(&jadpo(&root, &["migrate", "new", "fewer_stars"]));
    let refit = latest(&root);
    write(
        &root,
        &format!("database/migrations/{refit}/changes.jadpo"),
        "/// Rates tools out of three.\nmigration {\n    Tool.stars: {\n        backfill: Stars(3)\n    }\n}\n",
    );
    ok(&jadpo(&root, &["migrate", "new"]));
    let refit_sql = sql(&root, &refit);
    assert!(
        !refit_sql.contains("tool_stars_rules"),
        "a server on the old build may still write 5\n{refit_sql}"
    );
    // The check waiting for the next migration is no drift.
    ok(&jadpo(&root, &["check"]));
    let nothing = jadpo(&root, &["migrate", "new", "nothing"]);
    ok(&nothing);
    assert_eq!(latest(&root), refit, "{}", nothing.stdout);

    let url = if jadpo_test::live() {
        let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
        let url = server.create_database("rules_q3c_refit").expect("database");
        ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
        // A server still on the old build writes 5 after the refit.
        statement(
            &url,
            "INSERT INTO tool (id, name, stars) VALUES (gen_random_uuid(), 'Spade', 5)",
        )
        .expect("the check still allows what the old build writes");
        Some(url)
    } else {
        None
    };

    // The next migration, made once the refit's build is deployed,
    // carries the narrower check.
    write(&root, TOOL, &tool("    note: Text?\n"));
    ok(&jadpo(&root, &["migrate", "new", "add_note"]));
    let next = latest(&root);
    let next_sql = sql(&root, &next);
    for line in [
        "ALTER TABLE \"tool\" DROP CONSTRAINT \"tool_stars_rules\";",
        "ALTER TABLE \"tool\" ADD CONSTRAINT \"tool_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 3) NOT VALID;",
        "-- step: check every stored value keeps its field's rules, locking out neither reads nor writes\n-- breaks Tool.stars: `min: 1`, `max: 3`\nSELECT count(*) FROM \"tool\" WHERE NOT (\"stars\" >= 1 AND \"stars\" <= 3);\nALTER TABLE \"tool\" VALIDATE CONSTRAINT \"tool_stars_rules\";",
    ] {
        assert!(next_sql.contains(line), "{line}\n{next_sql}");
    }
    ok(&jadpo(&root, &["check"]));
    let Some(url) = url else {
        return;
    };
    let refused = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_ne!(refused.code, 0, "{}", refused.stdout);
    let said = format!("{}{}", refused.stdout, refused.stderr);
    assert!(
        said.contains("`Tool.stars` holds 1 stored value its rules refuse"),
        "{said}"
    );
    assert!(!said.contains("Spade"), "never a value: {said}");
    // Every row written since is held to it already.
    let written = statement(
        &url,
        "INSERT INTO tool (id, name, stars) VALUES (gen_random_uuid(), 'Rake', 5)",
    )
    .expect_err("the check holds new writes");
    assert!(written.contains("tool_stars_rules"), "{written}");
    statement(&url, "UPDATE tool SET stars = 3 WHERE stars > 3").expect("fixed");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    ok(&applied);
    assert!(
        applied.stdout.contains(&format!("{next}  applied")),
        "{}",
        applied.stdout
    );
    assert_eq!(
        rows(
            &url,
            "SELECT convalidated::text FROM pg_constraint WHERE conname = 'tool_stars_rules'"
        ),
        [["true".to_string()]]
    );
}

#[test]
fn a_rule_that_allows_more_widens_its_check_in_its_own_migration() {
    let root = workshop("wider");
    write(&root, STARS, &stars(10));
    ok(&jadpo(&root, &["migrate", "new", "more_stars"]));
    let wider = latest(&root);
    let wider_sql = sql(&root, &wider);
    assert!(
        wider_sql.contains("ALTER TABLE \"tool\" DROP CONSTRAINT \"tool_stars_rules\";\nALTER TABLE \"tool\" ADD CONSTRAINT \"tool_stars_rules\" CHECK (\"stars\" >= 1 AND \"stars\" <= 10) NOT VALID;"),
        "{wider_sql}"
    );
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database("rules_q3c_wider").expect("database");
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    statement(
        &url,
        "INSERT INTO tool (id, name, stars) VALUES (gen_random_uuid(), 'Spade', 9)",
    )
    .expect("the new build's values are allowed");
}
