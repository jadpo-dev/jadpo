//! Backfills held to an entity's rules, and money backfilled (area 5,
//! "Rules across an entity's fields" and "How a backfill runs"; area 19,
//! "Storing money"; chunk Q18). A backfill of a field a rule across the
//! entity's fields reads is worked out in Jadpo, even a value written out,
//! and each record it would write is held to the rule before it writes,
//! as a write is: one that breaks it stops the run at that record, naming
//! its key and the rule and never a value, its batch rolled back. A new
//! required amount of money is filled by a computed backfill in both its
//! columns, keeping every minor unit. The live part needs PostgreSQL,
//! which `JADPO_SKIP_POSTGRES=1` skips.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_runtime::{Database as _, SqlValue};
use jadpo_term::Environment;

use crate::support;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("backfill-rules-q18-{name}"));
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

const COURSE: &str = "domains/school/entities/course.jadpo";

/// A project whose first migration made `Course` as `first` says, and whose
/// second is written once its entity says `then`: the second migration's
/// folder name and what `jadpo migrate new` said.
fn two_migrations(root: &Path, path: &str, first: &str, then: &str) -> (String, Output) {
    write(root, "app.jadpo", "application {}\n");
    write(
        root,
        "domains/school/types/seats.jadpo",
        "/// A number of seats on a course.\ntype Seats = Int {}\n",
    );
    write(root, path, first);
    ok(&jadpo(root, &["migrate", "new", "initial"]));
    write(root, path, then);
    let second = jadpo(root, &["migrate", "new", "second"]);
    assert!(
        second.stdout.contains("Wrote database/migrations/"),
        "{}{}",
        second.stdout,
        second.stderr
    );
    (latest(root), second)
}

fn latest(root: &Path) -> String {
    let mut names: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names.pop().expect("a migration")
}

fn file(root: &Path, name: &str, file: &str) -> String {
    fs::read_to_string(root.join(format!("database/migrations/{name}/{file}"))).expect(file)
}

fn decide(root: &Path, name: &str, decisions: &str) {
    write(
        root,
        &format!("database/migrations/{name}/changes.jadpo"),
        &format!("migration {{\n{decisions}}}\n"),
    );
}

/// The store's migrations, as `migrate apply` hands them to the runtime.
fn steps(root: &Path) -> Vec<jadpo_runtime::Migration> {
    let mut names: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
        .into_iter()
        .flat_map(|name| {
            let sql = file(root, &name, "postgres.sql");
            jadpo_graph::migration::sections(&sql)
                .into_iter()
                .map(move |section| jadpo_runtime::Migration {
                    name: name.clone(),
                    digest: jadpo_graph::migration::section_digest(&section.sql),
                    sql: section.sql,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Applies the first migration only, to a database of its own.
fn first_applied(root: &Path, database: &str) -> String {
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database(database).expect("database");
    let migrations = steps(root);
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let store = jadpo_host_native::postgres(&url).expect("store");
    runtime
        .block_on(jadpo_runtime::migrate(&store, &migrations[..1]))
        .expect("the first migration");
    url
}

fn statement(url: &str, sql: &str) {
    let store = jadpo_host_native::postgres(url).expect("store");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        transaction.batch(sql).await.expect("statement");
        transaction.commit().await.expect("commit");
    });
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
                        SqlValue::Bool(b) => b.to_string(),
                        SqlValue::Null(_) => "NULL".to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    })
}

/// Whether each of `columns` of `table` may be `NULL`, in order.
fn nullable(url: &str, table: &str, columns: &[&str]) -> Vec<String> {
    columns
        .iter()
        .map(|column| {
            rows(
                url,
                &format!(
                    "SELECT is_nullable::text FROM information_schema.columns WHERE table_name = '{table}' AND column_name = '{column}'"
                ),
            )[0][0]
                .clone()
        })
        .collect()
}

const COURSE_FIRST: &str =
    "use school/types { Seats }\n\nentity Course {\n    id: Uuid\n    min_seats: Seats\n}\n";
const COURSE_THEN: &str = "use school/types { Seats }\n\nentity Course {\n    id: Uuid\n    min_seats: Seats\n    max_seats: Seats\n\n    rule enough_seats: max_seats >= min_seats\n}\n";

/// The record no backfill of 12 seats can hold: it needs 20.
const CROWDED: &str = "ffffffff-0000-7000-8000-000000000001";

#[test]
fn a_value_written_out_for_a_field_a_rule_reads_is_held_to_the_rule_in_jadpo() {
    let root = folder("written-out");
    let (name, _) = two_migrations(&root, COURSE, COURSE_FIRST, COURSE_THEN);
    decide(
        &root,
        &name,
        "    Course.max_seats: {\n        backfill: 12\n    }\n",
    );
    ok(&jadpo(&root, &["migrate", "new"]));
    let sql = file(&root, &name, "postgres.sql");
    // Even a value written out is worked out in Jadpo, reading what the
    // rule reads beside it, since only Jadpo holds a record to every rule.
    for expected in [
        "-- backfill Course.max_seats: in Jadpo, 1000 rows a batch, each batch its own transaction, slower than by UPDATE since each record is first held to the rule `Course.enough_seats`; its code's digest ",
        "SELECT \"id\", \"min_seats\" FROM \"course\" WHERE \"id\" > $1 AND \"max_seats\" IS NULL ORDER BY \"id\" LIMIT 1000 FOR NO KEY UPDATE;\n",
        "-- fill Course.max_seats in Jadpo: the rows written meanwhile\n",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    assert!(!sql.contains("SET \"max_seats\" = 12"), "{sql}");
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let url = first_applied(&root, "backfill_rules_written_out");
    statement(
        &url,
        &format!(
            "INSERT INTO \"course\" (\"id\", \"min_seats\") SELECT gen_random_uuid(), n % 12 FROM generate_series(1, 1200) AS n; \
             INSERT INTO \"course\" (\"id\", \"min_seats\") VALUES ('{CROWDED}', 20)"
        ),
    );
    // The record that would break the rule stops the run, named by its key
    // and the rule, never its values; its batch rolls back, and the one
    // before it stays.
    let stopped = jadpo(&root, &["migrate", "apply", "--url", &url]);
    let said = format!("{}{}", stopped.stdout, stopped.stderr);
    assert_ne!(stopped.code, 0, "{said}");
    for expected in [
        &format!("Working out `Course.max_seats` in Jadpo stopped at record `{CROWDED}`") as &str,
        "the `Course` it would write breaks its rule `enough_seats`",
    ] {
        assert!(said.contains(expected), "{expected}\n{said}");
    }
    assert!(!said.contains(" 20"), "{said}");
    assert_eq!(
        rows(
            &url,
            "SELECT count(*) FROM \"course\" WHERE \"max_seats\" IS NOT NULL"
        ),
        [["1000"]]
    );
    assert_eq!(nullable(&url, "course", &["max_seats"]), ["YES"]);
    // Once the record keeps it, the run carries on from where it stopped.
    statement(
        &url,
        &format!("UPDATE \"course\" SET \"min_seats\" = 10 WHERE \"id\" = '{CROWDED}'"),
    );
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    assert_eq!(
        rows(
            &url,
            "SELECT count(*) FROM \"course\" WHERE \"max_seats\" = 12"
        ),
        [["1201"]]
    );
    assert_eq!(nullable(&url, "course", &["max_seats"]), ["NO"]);
}

#[test]
fn a_computed_backfill_held_to_a_rule_reads_each_column_once() {
    let root = folder("computed");
    let (name, _) = two_migrations(&root, COURSE, COURSE_FIRST, COURSE_THEN);
    decide(
        &root,
        &name,
        "    Course.max_seats: {\n        backfill: Seats(integer.max(Course.min_seats, 12))\n    }\n",
    );
    ok(&jadpo(&root, &["migrate", "new"]));
    let sql = file(&root, &name, "postgres.sql");
    // It has a SQL form, but runs in Jadpo, reading `min_seats` once for
    // the backfill and the rule both.
    for expected in [
        "-- backfill Course.max_seats: in Jadpo, ",
        "SELECT \"id\", \"min_seats\" FROM \"course\" WHERE \"id\" > $1 AND \"max_seats\" IS NULL",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let url = first_applied(&root, "backfill_rules_computed");
    statement(
        &url,
        "INSERT INTO \"course\" (\"id\", \"min_seats\") SELECT gen_random_uuid(), n FROM generate_series(1, 30) AS n",
    );
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    ok(&applied);
    assert_eq!(
        rows(
            &url,
            "SELECT count(*) FROM \"course\" WHERE \"max_seats\" = greatest(\"min_seats\", 12)"
        ),
        [["30"]]
    );
}

#[test]
fn a_rule_over_two_new_fields_is_held_when_the_second_is_filled() {
    let root = folder("two-fields");
    let then = "use school/types { Seats }\n\nentity Course {\n    id: Uuid\n    min_seats: Seats\n    low: Seats\n    high: Seats\n\n    rule ordered: high >= low\n}\n";
    let (name, _) = two_migrations(&root, COURSE, COURSE_FIRST, then);
    decide(
        &root,
        &name,
        "    Course.low: {\n        backfill: Course.min_seats\n    }\n    Course.high: {\n        backfill: 10\n    }\n",
    );
    ok(&jadpo(&root, &["migrate", "new"]));
    let sql = file(&root, &name, "postgres.sql");
    for expected in [
        "-- backfill Course.low: in Jadpo, ",
        "-- backfill Course.high: in Jadpo, ",
        "SELECT \"id\", \"min_seats\", \"high\" FROM \"course\"",
        "SELECT \"id\", \"low\" FROM \"course\"",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let url = first_applied(&root, "backfill_rules_two_fields");
    statement(
        &url,
        &format!(
            "INSERT INTO \"course\" (\"id\", \"min_seats\") SELECT gen_random_uuid(), n FROM generate_series(1, 5) AS n; \
             INSERT INTO \"course\" (\"id\", \"min_seats\") VALUES ('{CROWDED}', 20)"
        ),
    );
    // `high` is filled first, in the order the table holds its columns,
    // while `low` has no value to hold it to; `low`'s backfill then holds
    // each record to the rule.
    let stopped = jadpo(&root, &["migrate", "apply", "--url", &url]);
    let said = format!("{}{}", stopped.stdout, stopped.stderr);
    assert_ne!(stopped.code, 0, "{said}");
    for expected in [
        &format!("Working out `Course.low` in Jadpo stopped at record `{CROWDED}`") as &str,
        "the `Course` it would write breaks its rule `ordered`",
    ] {
        assert!(said.contains(expected), "{expected}\n{said}");
    }
    assert_eq!(
        rows(
            &url,
            "SELECT count(*) FROM \"course\" WHERE \"low\" IS NOT NULL"
        ),
        [["0"]]
    );
}

const ORDER: &str = "domains/bakery/entities/order.jadpo";
const ORDER_FIRST: &str =
    "use bakery/types { CakePrice }\n\nentity Order {\n    id: Uuid\n    total: CakePrice\n}\n";
const ORDER_THEN: &str = "use bakery/types { CakePrice }\n\nentity Order {\n    id: Uuid\n    total: CakePrice\n    delivery: CakePrice\n}\n";

#[test]
fn a_new_required_amount_of_money_is_filled_by_a_computed_backfill() {
    let root = folder("money");
    write(&root, "app.jadpo", "application {}\n");
    write(
        &root,
        "domains/bakery/types/cake_price.jadpo",
        "/// What a cake costs, in pounds.\ntype CakePrice = Money {\n    currency: Currency.gbp\n    min: 0\n}\n",
    );
    write(&root, ORDER, ORDER_FIRST);
    ok(&jadpo(&root, &["migrate", "new", "initial"]));
    write(&root, ORDER, ORDER_THEN);
    let second = jadpo(&root, &["migrate", "new", "delivery"]);
    let name = latest(&root);
    // `jadpo migrate new` says how an amount is worked out, since money has
    // no literal.
    assert!(
        second.stdout.contains(
            "Set `backfill:` for `Order.delivery`, such as `CakePrice(money.from_minor(0, Currency.gbp))`"
        ),
        "{}",
        second.stdout
    );
    // A number alone is no amount: the decision says how to write one.
    decide(
        &root,
        &name,
        "    Order.delivery: {\n        backfill: 0\n    }\n",
    );
    let refused = jadpo(&root, &["migrate", "new"]);
    assert!(
        refused.stdout.contains(
            "an amount of money has no literal, so work one out, such as `CakePrice(money.from_minor(0, Currency.gbp))`"
        ),
        "{}",
        refused.stdout
    );
    assert!(
        !refused.stdout.contains("can't be backfilled yet"),
        "{}",
        refused.stdout
    );
    decide(
        &root,
        &name,
        "    Order.delivery: {\n        backfill: CakePrice(Order.total * 2.5%)\n    }\n",
    );
    ok(&jadpo(&root, &["migrate", "new"]));
    let sql = file(&root, &name, "postgres.sql");
    for expected in [
        "-- backfill Order.delivery: in Jadpo, ",
        "SELECT \"id\", \"total_amount\", \"total_currency\" FROM \"order\"",
        "UPDATE \"order\" SET \"delivery_amount\" = \"jadpo_value\".\"value_1\", \"delivery_currency\" = \"jadpo_value\".\"value_2\" FROM unnest($1::uuid[], $2::bigint[], $3::char(3)[])",
        "ALTER TABLE \"order\" ALTER COLUMN \"delivery_amount\" SET NOT NULL;\n",
        "ALTER TABLE \"order\" ALTER COLUMN \"delivery_currency\" SET NOT NULL;\n",
    ] {
        assert!(sql.contains(expected), "{expected}\n{sql}");
    }
    jadpo(&root, &["records", "update"]);
    let checked = jadpo(&root, &["check"]);
    ok(&checked);
    assert!(
        !checked.stdout.contains("not_built_yet"),
        "{}",
        checked.stdout
    );
    if !jadpo_test::live() {
        return;
    }
    let url = first_applied(&root, "backfill_money");
    // Pence past what a double holds exactly, and amounts that round: 2.5%
    // of 1050p is 26.25p, kept as 26p; of 1100p, 27.5p, kept as 28p, half
    // to even, as code keeps them.
    statement(
        &url,
        "INSERT INTO \"order\" (\"id\", \"total_amount\", \"total_currency\") VALUES \
         ('00000000-0000-7000-8000-000000000001', 1050, 'GBP'), \
         ('00000000-0000-7000-8000-000000000002', 1100, 'GBP'), \
         ('00000000-0000-7000-8000-000000000003', 0, 'GBP'), \
         ('00000000-0000-7000-8000-000000000004', 9007199254740991, 'GBP')",
    );
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    assert_eq!(
        rows(
            &url,
            "SELECT \"delivery_amount\", \"delivery_currency\"::text FROM \"order\" ORDER BY \"id\""
        ),
        [
            ["26", "GBP"],
            ["28", "GBP"],
            ["0", "GBP"],
            ["225179981368525", "GBP"],
        ]
    );
    assert_eq!(
        nullable(&url, "order", &["delivery_amount", "delivery_currency"]),
        ["NO", "NO"]
    );
}
