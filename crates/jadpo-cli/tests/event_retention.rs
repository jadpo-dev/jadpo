//! Retention on an event's or an email's field against live PostgreSQL
//! (area 15, "On an event's or an email's field"; area 12, "Where the
//! event is kept" and "The purge schedule"; area 16, "Email and personal
//! data"; chunk P13), on the interpreter and on the compiled executor,
//! which runs from the plan's canonical bytes as generated code holds
//! them:
//!
//! - a visitor's arrival is emitted with the address they came from and
//!   an email to the desk with what they said, each kept for 30 days; the
//!   arrival's subscriber refuses an arrival that still holds its address,
//!   so its delivery fails and the event waits for an operator;
//! - the first hourly run of `VisitorArrived.purge` and of
//!   `ArrivalEmail.purge` after that time replaces each value with JSON
//!   `null` in its outbox row, and in a message the door's dead-letter
//!   queue handed back, parked as the event, and leaves every other field, the rows and their deliveries
//!   as they were; what isn't due yet stays;
//! - an operator's retry then delivers the event, which reads `none`.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_runtime::receiving::{Pushed, consume};
use jadpo_runtime::schedules::tick;
use jadpo_runtime::{Executor, Outcome, SqlValue};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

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
    run(&args, &env.with_cwd(cwd))
}

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "use club/events { VisitorArrived }

application {
    display_name: \"Club\"
    connections: {
        mail: {
            driver: Driver.smtp
            host: \"smtp.club.example\"
        }
        door_queue: {
            driver: Driver.cloudflare_queues
            queue: \"door-arrivals\"
            dead_letter_queue: \"door-arrivals-dead\"
        }
    }
    email: {
        connection: mail
        from: \"desk@club.example\"
    }
    receiving: {
        door_queue: {
            id_at: \"message_id\"
            events: [VisitorArrived]
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
",
    ),
    (
        "config.jadpo",
        "config {
    arrival_retention: Duration {
        default: 30d
    }
}
",
    ),
    (
        "domains/club/types/visit_note.jadpo",
        "/// What a visitor said at the desk.
type VisitNote = Text {
    max_length: 200
}
",
    ),
    (
        "domains/club/events/visitor_arrived.jadpo",
        "/// A visitor arrived, from an address kept for 30 days.
type VisitorArrived = Event {
    ip: IpAddress? {
        personal: PersonalData.online
        retention: {
            after: config.arrival_retention
            since: arrived_at
        }
    }
    arrived_at: Instant
}
",
    ),
    (
        "domains/club/emails/arrival_email.jadpo",
        "use club/types { VisitNote }

/// Tells the desk someone arrived, with what they said, kept for 30 days.
type ArrivalEmail = EmailMessage {
    decline email.field_unused: \"Read by the desk from the outbox, not the mail.\"
    note: VisitNote? {
        personal: PersonalData.identifying
        retention: {
            after: config.arrival_retention
            since: arrived_at
        }
    }
    decline email.field_unused: \"When its note's retention starts.\"
    arrived_at: Instant
}
",
    ),
    (
        "domains/club/emails/arrival_email.txt",
        "Someone arrived at the desk.
",
    ),
    (
        "domains/club/translations/en_gb.jadpo",
        "translations {
    arrival_email: \"Someone arrived\"
}
",
    ),
    (
        "domains/club/entities/visit.jadpo",
        "/// A visit to the desk.
entity Visit {
    id: Uuid
    at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/club/entities/arrival.jadpo",
        "/// An arrival noted once its address had gone.
entity Arrival {
    id: Uuid
    arrived_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
",
    ),
    (
        "domains/club/failures/address_still_held.jadpo",
        "/// The arrival still holds its address.
type AddressStillHeld = Failure {
    kind: FailureKind.conflict
}
",
    ),
    (
        "domains/club/actions/arrive.jadpo",
        "use club/emails { ArrivalEmail }
use club/entities { Visit }
use club/events { VisitorArrived }
use club/types { VisitNote }

/// Records a visit, and says who arrived.
action arrive(ip: IpAddress?, note: VisitNote?) -> Visit {
    var visit: Visit = Visit.create {
        set: {}
    }
    emit VisitorArrived {
        ip: ip
        arrived_at: clock.now
    }
    emit ArrivalEmail {
        to: \"desk@club.example\"
        locale: Locale.en_gb
        note: note
        arrived_at: clock.now
    }
    return visit
}
",
    ),
    (
        "domains/club/actions/note_arrival.jadpo",
        "use club/entities { Arrival }
use club/events { VisitorArrived }
use club/failures { AddressStillHeld }

/// Notes an arrival, once its address has gone.
action note_arrival(arrived: VisitorArrived) fails AddressStillHeld -> Arrival {
    if (arrived.ip != none) {
        reject AddressStillHeld
    }
    return Arrival.create {
        set: {
            arrived_at: arrived.arrived_at
        }
    }
}
",
    ),
    (
        "domains/club/subscribers/notes_arrivals.jadpo",
        "use club/actions { note_arrival }
use club/events { VisitorArrived }

/// Notes each arrival.
subscriber notes_arrivals {
    on: VisitorArrived
    run: note_arrival(event)
}
",
    ),
];

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("retention-p13-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in FILES {
        write(&root, path, text);
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

/// 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

/// Runs `action` with `args` at the harness's clock, as no one.
async fn call(program: &Program, host: &Harness, action: &str, args: Vec<Value>) -> Value {
    let id = program.plan().find(action).expect("the action");
    let mut ctx = host.ctx(program);
    match program.run(&mut ctx, id, args).await {
        Outcome::Value(value) => value,
        other => panic!("{action}: expected a value, got {other:?}"),
    }
}

/// The text in each row's first column, `none` for `NULL`.
async fn texts(host: &Harness, sql: &str) -> Vec<String> {
    host.rows(sql)
        .await
        .into_iter()
        .map(|row| match &row[0] {
            SqlValue::Text(text) => text.clone(),
            SqlValue::Null(_) => "none".to_string(),
            other => panic!("not text: {other:?}"),
        })
        .collect()
}

/// Each kept event's field `field`, as its JSON, and its other field
/// `arrived_at`'s presence, oldest first: `"10.0.0.1" kept` or `null kept`.
async fn kept(host: &Harness, event: &str, field: &str) -> Vec<String> {
    texts(
        host,
        &format!(
            "SELECT (\"payload\" -> '{field}')::text || CASE WHEN jsonb_exists(\"payload\", 'arrived_at') THEN ' kept' ELSE ' gone' END FROM \"jadpo_outbox\" WHERE \"event\" LIKE '%{event}' ORDER BY \"emitted_at\""
        ),
    )
    .await
}

/// The compiled executor on `program`'s plan, as generated code holds it:
/// its canonical bytes, decoded as the program starts. The purge
/// schedule's run calls no callable, so none is given.
fn compiled(program: &Program) -> jadpo_runtime::compiled::Program {
    use jadpo_runtime::compiled::{Code, Shared};
    let bytes = program
        .plan()
        .runtime()
        .encode_deployable()
        .expect("the plan's bytes");
    let code: &'static Code = Box::leak(Box::new(Code {
        plan: Box::leak(bytes.into_boxed_slice()),
        places: &[],
        callable: |_| None,
        row: |_, _| None,
        routes: |_| None,
        shared: Box::leak(Box::new(Shared::new())),
    }));
    jadpo_runtime::compiled::Program::new(code).expect("the plan decodes")
}

/// The whole story: events and emails emitted through the interpreter,
/// the hourly ticks run by the interpreter, or the purge's by the compiled
/// executor when `compiled_too`, each value replaced at the first run
/// after its time.
fn values_go_from_every_copy_at_the_first_run_after_their_time(name: &str, compiled_too: bool) {
    let root = project(name);
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let made = compiled_too.then(|| compiled(&program));
    let purging: &dyn Executor = match &made {
        Some(made) => made,
        None => &program,
    };
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let host = Harness::postgres(&url).at(T0).random_from(0);
    let runtime = Runtime::new().expect("runtime");
    let ran = |ticked: &jadpo_runtime::schedules::Ticked, schedule: &str| -> Vec<Option<u64>> {
        ticked
            .due
            .iter()
            .filter(|due| due.schedule == format!("schedule {schedule}"))
            .map(|due| due.items)
            .collect()
    };

    // Ada arrives at T0, Bob ten days later, each saying something.
    runtime.block_on(async {
        for (at, ip, note) in [
            (T0, "10.0.0.1", "Ada, for the tour"),
            (T0 + 10 * DAY, "10.0.0.2", "Bob, for the cafe"),
        ] {
            host.set_now(at);
            call(
                &program,
                &host,
                "arrive",
                vec![Value::text(ip), Value::text(note)],
            )
            .await;
        }
    });
    // A message handed back from the door's dead-letter queue, holding an
    // address, is parked as the event; one that isn't JSON is parked too,
    // and left as it is.
    runtime.block_on(async {
        let pushed = |body: &str| Pushed {
            body: body.to_string(),
            attempts: 1,
        };
        let consumed = consume(
            &program,
            &host,
            "door-arrivals-dead",
            &[
                pushed(
                    r#"{"message_id":"d-1","ip":"10.0.0.9","arrived_at":"2026-10-19T09:00:00Z"}"#,
                ),
                pushed("not json at all"),
            ],
            T0,
        )
        .await;
        assert_eq!(consumed.received.parked, 2);
    });
    // The first tick keeps the schedules' state and runs the deliveries:
    // each arrival still holds its address, so its delivery fails and the
    // event stays for an operator.
    let tick_at = |at: i64, executor: &dyn Executor| {
        host.set_now(at);
        runtime.block_on(tick(executor, &host, at))
    };
    tick_at(T0 + 10 * DAY, &program);
    runtime.block_on(async {
        assert_eq!(
            texts(
                &host,
                "SELECT \"d\".\"status\" FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" WHERE \"o\".\"event\" LIKE '%VisitorArrived' ORDER BY \"o\".\"emitted_at\""
            )
            .await,
            ["failed", "failed"]
        );
    });

    // Thirty days to the second after Ada arrived, her values stay: a
    // value goes only once it is older than its period.
    let boundary = tick_at(T0 + 30 * DAY, purging);
    assert_eq!(ran(&boundary, "club.VisitorArrived.purge"), [Some(0)]);
    runtime.block_on(async {
        assert_eq!(
            kept(&host, "VisitorArrived", "ip").await,
            ["\"10.0.0.1\" kept", "\"10.0.0.2\" kept"]
        );
    });

    // The next hourly run replaces her address with `null` in the event's
    // row and in the parked message, and what she said in the email's
    // row; Bob's, ten days younger, stay, and so does every row.
    let cleared = tick_at(T0 + 30 * DAY + HOUR, purging);
    assert_eq!(ran(&cleared, "club.VisitorArrived.purge"), [Some(2)]);
    assert_eq!(ran(&cleared, "club.ArrivalEmail.purge"), [Some(1)]);
    runtime.block_on(async {
        assert_eq!(
            kept(&host, "VisitorArrived", "ip").await,
            ["null kept", "\"10.0.0.2\" kept"]
        );
        assert_eq!(
            kept(&host, "ArrivalEmail", "note").await,
            ["null kept", "\"Bob, for the cafe\" kept"]
        );
        assert_eq!(
            texts(
                &host,
                "SELECT \"payload\" ->> 'to' FROM \"jadpo_outbox\" WHERE \"event\" LIKE '%ArrivalEmail' ORDER BY \"emitted_at\""
            )
            .await,
            ["desk@club.example", "desk@club.example"]
        );
        assert_eq!(
            texts(
                &host,
                "SELECT \"body\" FROM \"jadpo_parked_messages\" ORDER BY \"message_id\" NULLS LAST"
            )
            .await,
            [
                "{\"ip\": null, \"arrived_at\": \"2026-10-19T09:00:00Z\", \"message_id\": \"d-1\"}",
                "not json at all"
            ]
        );
        assert_eq!(
            texts(
                &host,
                "SELECT count(*)::text FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" WHERE \"o\".\"event\" LIKE '%VisitorArrived'"
            )
            .await,
            ["2"]
        );
    });

    // An operator retries Ada's delivery: it reads `none`, so it notes her
    // arrival.
    runtime.block_on(async {
        host.rows(
            "UPDATE \"jadpo_deliveries\" SET \"status\" = 'pending', \"next_attempt_at\" = TIMESTAMPTZ '2026-11-18 10:00:00+00', \"retried_at\" = TIMESTAMPTZ '2026-11-18 10:00:00+00' WHERE \"outbox_id\" = (SELECT \"id\" FROM \"jadpo_outbox\" WHERE \"event\" LIKE '%VisitorArrived' ORDER BY \"emitted_at\" LIMIT 1)",
        )
        .await;
    });
    tick_at(T0 + 30 * DAY + 2 * HOUR, &program);
    runtime.block_on(async {
        assert_eq!(
            texts(
                &host,
                "SELECT to_char(\"arrived_at\" AT TIME ZONE 'UTC', 'YYYY-MM-DD') FROM \"arrival\""
            )
            .await,
            ["2026-10-19"]
        );
    });
    drop(host);
    databases.release(copy, false);
}

#[test]
fn event_retention_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    values_go_from_every_copy_at_the_first_run_after_their_time("interpreted", false);
}

#[test]
fn event_retention_compiled() {
    if !jadpo_test::live() {
        return;
    }
    values_go_from_every_copy_at_the_first_run_after_their_time("compiled", true);
}
