//! Rules across an entity's fields (area 5, "Rules across an entity's
//! fields"; chunk Q14), against live PostgreSQL: the first migration holds
//! a rule with an exact SQL form as a `CHECK` constraint, which refuses a
//! row written around Jadpo; each write the action makes is refused by the
//! rule, a create and a change to a loaded record before anything is sent
//! and a change by `id` in its statement; a stored record that breaks a
//! rule, written around Jadpo, is a defect when it is read, naming the rule
//! and never a value; and a rule added to a table with rows waits for the
//! next migration, which is refused, by count, while records break it.
//! The interpreter drives the actions here; the page's own tests run both
//! ways in the differential run. `JADPO_SKIP_POSTGRES=1` skips the live
//! part.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_interp::Program;
use jadpo_runtime::{Clock, Ctx, Database as _, Env, Executor, Outcome};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::support;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("entity-rules-q14-{name}"));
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
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    let mut output = run(&args, &env.with_cwd(cwd));
    output.stdout = support::without_run_time(&output.stdout);
    output
}

fn ok(out: &Output) {
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
}

fn migrations(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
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

/// What the action `name` gives with `args`, run by the interpreter.
fn call(program: &Program, host: &Harness, name: &str, args: Vec<Value>) -> Outcome {
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let id = program.plan().find(name).expect("the action");
    runtime.block_on(async {
        let env = Env {
            seed: Some(1),
            clock: Clock::TEST,
        };
        let mut ctx = Ctx::of(program, host, env);
        program.run(&mut ctx, id, args).await
    })
}

fn failed_with(outcome: &Outcome, failure: &str) -> bool {
    matches!(outcome, Outcome::Failed(found) if found.name == failure)
}

const BOOKING: &str = "domains/stays/entities/booking.jadpo";

fn booking(rules: &str) -> String {
    format!(
        "use stays/types {{ Moment, Nights }}\n\n/// A room booked from one moment to another.\nentity Booking {{\n    id: Uuid\n    starts: Moment\n    ends: Moment\n    nights: Nights\n{rules}\n    policy: {{\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n    }}\n}}\n"
    )
}

const ENDS_AFTER_START: &str = "\n    rule ends_after_start: ends > starts\n";

const STAYS: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/stays/types/moment.jadpo",
        "/// A moment a booking starts or ends.\ntype Moment = Instant {}\n",
    ),
    (
        "domains/stays/types/nights.jadpo",
        "/// How many nights a booking lasts.\ntype Nights = Int {\n    min: 1\n    max: 30\n}\n",
    ),
    (
        "domains/stays/failures/booking_backwards.jadpo",
        "/// The booking would end before it starts.\ntype BookingBackwards = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/stays/actions/book.jadpo",
        "use stays/entities { Booking }\nuse stays/types { Moment }\nuse stays/failures { BookingBackwards }\n\n/// Books a room.\naction book(starts: Moment, ends: Moment) fails BookingBackwards -> Booking {\n    return attempt Booking.create {\n        set: {\n            starts: starts\n            ends: ends\n            nights: 1\n        }\n        conflict: {\n            Booking.ends_after_start: BookingBackwards\n        }\n    }\n}\n",
    ),
    (
        "domains/stays/actions/extend.jadpo",
        "use stays/entities { Booking, BookingNotFound }\nuse stays/types { Moment }\nuse stays/failures { BookingBackwards }\n\n/// Moves a booking's end, by id.\naction extend(booking_id: Booking.id, ends: Moment) fails BookingNotFound, BookingBackwards -> Booking {\n    return attempt Booking.update(booking_id) {\n        set: {\n            ends: ends\n        }\n        conflict: {\n            Booking.ends_after_start: BookingBackwards\n        }\n    }\n}\n",
    ),
    (
        "domains/stays/actions/start_at.jadpo",
        "use stays/entities { Booking, BookingNotFound }\nuse stays/types { Moment }\nuse stays/failures { BookingBackwards }\n\n/// Moves a booking's start, loaded first.\naction start_at(booking_id: Booking.id, starts: Moment) fails BookingNotFound, BookingBackwards -> Booking {\n    var booking: Booking = attempt Booking.get(booking_id)\n    return attempt Booking.update(booking) {\n        set: {\n            starts: starts\n        }\n        conflict: {\n            Booking.ends_after_start: BookingBackwards\n        }\n    }\n}\n",
    ),
    (
        "domains/stays/actions/find.jadpo",
        "use stays/entities { Booking, BookingNotFound }\n\n/// One booking, by id.\naction find(booking_id: Booking.id) fails BookingNotFound -> Booking {\n    return attempt Booking.get(booking_id)\n}\n",
    ),
];

/// The stays project, its first migration written, its booking holding
/// `rules`, with the actions `actions` names.
fn stays(name: &str, rules: &str, actions: &[&str]) -> PathBuf {
    let root = folder(name);
    for (file, text) in STAYS {
        let action = file
            .strip_prefix("domains/stays/actions/")
            .and_then(|f| f.strip_suffix(".jadpo"));
        if action.is_some_and(|action| !actions.contains(&action)) {
            continue;
        }
        write(&root, file, text);
    }
    write(&root, BOOKING, &booking(rules));
    ok(&jadpo(&root, &["migrate", "new", "initial"]));
    root
}

fn instant(text: &str) -> Value {
    Value::Instant(jadpo_std::instant_millis(text).unwrap_or_else(|| panic!("an instant: {text}")))
}

#[test]
fn a_rule_is_held_by_the_database_and_refused_by_every_write() {
    let root = stays(
        "writes",
        ENDS_AFTER_START,
        &["book", "extend", "start_at", "find"],
    );
    let names = migrations(&root);
    let initial = sql(&root, names.last().expect("a migration"));
    let line = "ALTER TABLE \"booking\" ADD CONSTRAINT \"booking_ends_after_start_rule\" CHECK (\"ends\" > \"starts\");";
    assert!(initial.contains(line), "{initial}");
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server
        .create_database("entity_rules_q14_writes")
        .expect("database");
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    // A row written around Jadpo that breaks the rule is refused by the
    // database itself.
    statement(
        &url,
        "INSERT INTO booking (id, starts, ends, nights) VALUES (gen_random_uuid(), '2026-03-02T09:00:00Z', '2026-03-02T10:00:00Z', 1)",
    )
    .expect("a booking the rule allows");
    let refused = statement(
        &url,
        "INSERT INTO booking (id, starts, ends, nights) VALUES (gen_random_uuid(), '2026-03-02T10:00:00Z', '2026-03-02T09:00:00Z', 1)",
    )
    .expect_err("the database holds the rule");
    assert!(
        refused.contains("booking_ends_after_start_rule"),
        "{refused}"
    );

    let loaded = jadpo_db::load(&root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let host = Harness::postgres(&url);
    let nine = || instant("2026-03-02T09:00:00Z");
    let ten = || instant("2026-03-02T10:00:00Z");
    let eight = || instant("2026-03-02T08:00:00Z");
    let eleven = || instant("2026-03-02T11:00:00Z");
    // A create is checked before it is sent.
    let backwards = call(&program, &host, "book", vec![ten(), nine()]);
    assert!(failed_with(&backwards, "BookingBackwards"), "{backwards:?}");
    let Outcome::Value(made) = call(&program, &host, "book", vec![nine(), ten()]) else {
        panic!("a booking the rule allows");
    };
    let Value::Record(made) = made else {
        panic!("a booking");
    };
    let id = made.get("id").cloned().expect("its id");
    // A change by `id` that leaves `starts` as stored is checked in its
    // statement, and a missing booking is still not found.
    let moved = call(&program, &host, "extend", vec![id.clone(), eight()]);
    assert!(failed_with(&moved, "BookingBackwards"), "{moved:?}");
    let missing = call(
        &program,
        &host,
        "extend",
        vec![
            Value::uuid("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e"),
            eleven(),
        ],
    );
    assert!(failed_with(&missing, "BookingNotFound"), "{missing:?}");
    assert!(matches!(
        call(&program, &host, "extend", vec![id.clone(), eleven()]),
        Outcome::Value(_)
    ));
    // A change to a loaded record is checked before it is sent.
    let late = call(&program, &host, "start_at", vec![id.clone(), eleven()]);
    assert!(failed_with(&late, "BookingBackwards"), "{late:?}");
    assert!(matches!(
        call(&program, &host, "start_at", vec![id, eight()]),
        Outcome::Value(_)
    ));
}

#[test]
fn a_stored_record_that_breaks_a_rule_is_a_defect_when_it_is_read() {
    // A rule with no SQL form is the application's alone, so a row written
    // around Jadpo can break it.
    let short = "\n    rule short_from_nine: match nights {\n        1 -> true\n        _ -> starts != \"2026-03-02T09:00:00Z\"\n    }\n";
    let root = stays("reads", &format!("{ENDS_AFTER_START}{short}"), &["find"]);
    let names = migrations(&root);
    let initial = sql(&root, names.last().expect("a migration"));
    assert!(!initial.contains("short_from_nine"), "{initial}");
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server
        .create_database("entity_rules_q14_reads")
        .expect("database");
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    let id = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2f";
    statement(
        &url,
        &format!("INSERT INTO booking (id, starts, ends, nights) VALUES ('{id}', '2026-03-02T09:00:00Z', '2026-03-02T10:00:00Z', 17)"),
    )
    .expect("written around Jadpo");
    let loaded = jadpo_db::load(&root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let host = Harness::postgres(&url);
    let Outcome::Fault(fault) = call(&program, &host, "find", vec![Value::uuid(id)]) else {
        panic!("a defect");
    };
    let why = format!("{:?}", fault.kind);
    assert!(why.contains("Defect"), "{why}");
    assert!(
        why.contains("a stored `Booking` that breaks its rule `short_from_nine`"),
        "{why}"
    );
    assert!(!why.contains("17"), "never a value: {why}");
}

#[test]
fn a_rule_added_to_a_table_with_rows_waits_for_the_next_migration() {
    let root = stays("added", "", &[]);
    let first = migrations(&root);
    // The build before never kept the rule, so its check waits: adding the
    // rule is no migration of its own, and no drift.
    write(&root, BOOKING, &booking(ENDS_AFTER_START));
    jadpo(&root, &["records", "update"]);
    ok(&jadpo(&root, &["check"]));
    ok(&jadpo(&root, &["migrate", "new", "nothing"]));
    assert_eq!(migrations(&root), first);
    // The next migration, made for another change, records it waiting.
    let with_note = |note: &str| booking(&format!("{ENDS_AFTER_START}{note}"));
    write(&root, BOOKING, &with_note("    note: Text?\n"));
    ok(&jadpo(&root, &["migrate", "new", "add_note"]));
    let second = migrations(&root);
    assert_eq!(second.len(), 2, "{second:?}");
    let noted = sql(&root, second.last().expect("a migration"));
    assert!(!noted.contains("booking_ends_after_start_rule"), "{noted}");

    let url = if jadpo_test::live() {
        let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
        let url = server
            .create_database("entity_rules_q14_added")
            .expect("database");
        ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
        // A server still on the build before writes a record that breaks it.
        statement(
            &url,
            "INSERT INTO booking (id, starts, ends, nights) VALUES (gen_random_uuid(), '2026-03-02T10:00:00Z', '2026-03-02T09:00:00Z', 1)",
        )
        .expect("nothing holds the rule yet");
        Some(url)
    } else {
        None
    };

    // The migration after it adds the check, `NOT VALID`, then proves it.
    write(
        &root,
        BOOKING,
        &with_note("    note: Text?\n    room: Text?\n"),
    );
    ok(&jadpo(&root, &["migrate", "new", "add_room"]));
    let third = migrations(&root);
    let next = third.last().expect("a migration").clone();
    let next_sql = sql(&root, &next);
    for line in [
        "ALTER TABLE \"booking\" ADD CONSTRAINT \"booking_ends_after_start_rule\" CHECK (\"ends\" > \"starts\") NOT VALID;",
        "-- breaks Booking: rule `ends_after_start`\nSELECT count(*) FROM \"booking\" WHERE NOT (\"ends\" > \"starts\");\nALTER TABLE \"booking\" VALIDATE CONSTRAINT \"booking_ends_after_start_rule\";",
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
        said.contains("`Booking` holds 1 stored record its rule `ends_after_start` refuses"),
        "{said}"
    );
    statement(
        &url,
        "UPDATE booking SET ends = starts + interval '1 hour' WHERE ends <= starts",
    )
    .expect("fixed");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    ok(&applied);
    assert!(
        applied.stdout.contains(&format!("{next}  applied")),
        "{}",
        applied.stdout
    );
}

#[test]
fn a_rule_that_changes_holds_what_either_build_allows_until_the_next_migration() {
    let root = stays("changed", "\n    rule a_month: nights <= 30\n", &[]);
    write(
        &root,
        BOOKING,
        &booking("\n    rule a_month: nights <= 14\n"),
    );
    ok(&jadpo(&root, &["migrate", "new", "a_fortnight"]));
    let names = migrations(&root);
    assert_eq!(names.len(), 2, "a changed rule is a migration of its own");
    let changed = sql(&root, names.last().expect("a migration"));
    assert!(
        changed.contains("ADD CONSTRAINT \"booking_a_month_rule\" CHECK ((\"nights\" <= 14) OR (\"nights\" <= 30)) NOT VALID;"),
        "{changed}"
    );
    ok(&jadpo(&root, &["check"]));
    // The next migration carries the new rule alone.
    write(
        &root,
        BOOKING,
        &booking("\n    rule a_month: nights <= 14\n    note: Text?\n"),
    );
    ok(&jadpo(&root, &["migrate", "new", "add_note"]));
    let names = migrations(&root);
    let next = sql(&root, names.last().expect("a migration"));
    assert!(
        next.contains(
            "ADD CONSTRAINT \"booking_a_month_rule\" CHECK (\"nights\" <= 14) NOT VALID;"
        ),
        "{next}"
    );
}
