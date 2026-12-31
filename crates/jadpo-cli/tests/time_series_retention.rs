//! Retention on a time-series entity against TimescaleDB (area 15, "On a
//! time-series entity"; chunk TS2), on the interpreter and on the
//! compiled executor: the hourly purge schedule drops, with
//! `drop_chunks`, exactly the partitions whose whole span is longer ago
//! than the period, and nothing else; a reading older than the period in
//! a partition that isn't wholly past stays until its partition goes; and
//! each run's record counts the partitions dropped and the records they
//! held.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools, which must offer TimescaleDB
//! preloaded (CI's image does): on a machine whose server doesn't, they
//! are skipped, saying so, except under CI, where they fail.
//! `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::Output;
use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_runtime::schedules::{Ran, Ticked, tick};
use jadpo_runtime::{Database, Executor, Outcome, SqlValue};
use jadpo_std::QuantityKind;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::support::cli::Jadpo;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default()
        .dated()
        .test_database()
        .without_run_time()
        .run(cwd, args)
}

/// A project keeping each sensor's readings in partitions of a day for
/// two days.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("series-retention-{name}"));
    let _ = fs::remove_dir_all(&root);
    write(&root, "app.jadpo", "application {}\n");
    write(
        &root,
        "config.jadpo",
        "config {\n    reading_retention: Duration {\n        default: 2d\n    }\n}\n",
    );
    write(
        &root,
        "domains/sensing/types/sensor_name.jadpo",
        "/// What a sensor is called.\ntype SensorName = Text {\n    max_length: 80\n}\n",
    );
    write(
        &root,
        "domains/sensing/entities/sensor.jadpo",
        "use sensing/types { SensorName }\n\n/// A thermometer that reports readings.\nentity Sensor {\n    id: Uuid\n    name: SensorName\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n    }\n}\n",
    );
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        "use sensing/entities { Sensor }\n\n/// One temperature a sensor reported.\nentity Measurement {\n    id: Uuid\n    sensor_id: Sensor.id {\n        on_delete: OnDelete.cascade\n    }\n    sampled_at: Instant\n    temperature: Temperature\n\n    time_series: {\n        time: sampled_at\n        partition: 1d\n    }\n    retention: {\n        after: config.reading_retention\n        since: sampled_at\n    }\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n    }\n}\n",
    );
    write(
        &root,
        "domains/sensing/actions/add_sensor.jadpo",
        "use sensing/entities { Sensor }\n\n/// Adds a sensor.\naction add_sensor(name: Sensor.name) -> Sensor {\n    return Sensor.create {\n        set: {\n            name: name\n        }\n    }\n}\n",
    );
    write(
        &root,
        "domains/sensing/actions/record_measurement.jadpo",
        "use sensing/entities { Measurement, Sensor }\n\n/// Keeps one temperature a sensor reported.\naction record_measurement(sensor: Sensor, sampled_at: Measurement.sampled_at, temperature: Measurement.temperature) -> Measurement {\n    return Measurement.create {\n        set: {\n            sensor_id: sensor.id\n            sampled_at: sampled_at\n            temperature: temperature\n        }\n    }\n}\n",
    );
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

/// Runs `sql` on the database at `url`, committed.
fn rows(url: &str, sql: &str) -> Vec<Vec<SqlValue>> {
    let store = jadpo_host_native::postgres(url).expect("a store");
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begins");
        let found = transaction.query(sql, &[]).await.expect("runs");
        transaction.commit().await.expect("commits");
        found
    })
}

/// A new database on the run's server that offers TimescaleDB preloaded,
/// or `None`, saying so, where the server doesn't (a failure under CI).
pub(super) fn timescale_database(stem: &str) -> Option<String> {
    let server = jadpo_test::database::server_for(true).unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database(stem).expect("database");
    let offered = rows(
        &url,
        "SELECT count(*)::int FROM pg_available_extensions WHERE name = 'timescaledb'",
    );
    let preloaded = rows(&url, "SELECT current_setting('shared_preload_libraries')");
    let preloaded = matches!(
        preloaded.first().and_then(|row| row.first()),
        Some(SqlValue::Text(libraries)) if libraries.split(',').any(|l| l.trim() == "timescaledb")
    );
    if offered != vec![vec![SqlValue::Int4(1)]] || !preloaded {
        jadpo_test::skip_for_version(
            "the server doesn't offer TimescaleDB preloaded, which time-series entities need",
        );
        return None;
    }
    Some(url)
}

fn at(text: &str) -> i64 {
    jadpo_std::instant_millis(text).expect("an instant")
}

/// Runs `action` with `args` at the harness's clock, as no one.
async fn call(program: &Program, host: &Harness, action: &str, args: Vec<Value>) -> Value {
    let id = program.plan().find(action).expect("the action");
    let mut ctx = host.ctx(program);
    match program.run(&mut ctx, id, args).await {
        Outcome::Value(value) => value,
        other => panic!("{action}: expected a value, got {other:?}"),
    }
}

/// The compiled executor on `program`'s plan, as generated code holds it.
/// The purge schedule's run calls no callable, so none is given.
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
        font: None,
        script: None,
        map: None,
        shared: Box::leak(Box::new(Shared::new())),
    }));
    jadpo_runtime::compiled::Program::new(code).expect("the plan decodes")
}

/// The readings left, by when each was taken, oldest first.
fn kept(url: &str) -> Vec<String> {
    rows(
        url,
        "SELECT to_char(\"sampled_at\" AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') FROM \"measurement\" ORDER BY \"sampled_at\"",
    )
    .into_iter()
    .map(|row| match &row[0] {
        SqlValue::Text(text) => text.clone(),
        other => panic!("not text: {other:?}"),
    })
    .collect()
}

/// The start of each of the hypertable's partitions, oldest first.
fn partitions(url: &str) -> Vec<String> {
    rows(
        url,
        "SELECT to_char(range_start AT TIME ZONE 'UTC', 'YYYY-MM-DD') FROM timescaledb_information.chunks WHERE hypertable_name = 'measurement' ORDER BY range_start",
    )
    .into_iter()
    .map(|row| match &row[0] {
        SqlValue::Text(text) => text.clone(),
        other => panic!("not text: {other:?}"),
    })
    .collect()
}

/// What `Measurement.purge`'s run on `ticked` did: how it went, the
/// records it counted and the partitions it dropped.
fn purged(ticked: &Ticked) -> (Vec<Ran>, Option<u64>, Option<u64>) {
    let runs: Vec<_> = ticked
        .due
        .iter()
        .filter(|due| due.schedule == "schedule Measurement.purge")
        .collect();
    (
        runs.iter().map(|due| due.ran.clone()).collect(),
        runs.first().and_then(|due| due.items),
        runs.first().and_then(|due| due.partitions),
    )
}

/// Each succeeded run's record of `Measurement.purge`, oldest first: the
/// records it counted and the partitions it dropped.
fn recorded(url: &str) -> Vec<(Option<i32>, Option<i32>)> {
    rows(
        url,
        "SELECT \"items\", \"partitions\" FROM \"jadpo_schedule_runs\" WHERE \"schedule\" = 'schedule Measurement.purge' AND \"outcome\" = 'succeeded' ORDER BY \"started_at\"",
    )
    .into_iter()
    .map(|row| {
        let count = |value: &SqlValue| match value {
            SqlValue::Int4(n) => Some(*n),
            _ => None,
        };
        (count(&row[0]), count(&row[1]))
    })
    .collect()
}

/// Readings across five days, then the hourly ticks, run by the
/// interpreter, or by the compiled executor when `compiled_too`: each
/// partition goes at the first run once its whole day is two days past.
fn partitions_go_once_wholly_past_their_period(name: &str, compiled_too: bool) {
    let root = project(name);
    let Some(url) = timescale_database(&format!("series_retention_{name}")) else {
        return;
    };
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let loaded = jadpo_db::load(&root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let made = compiled_too.then(|| compiled(&program));
    let ticking: &dyn Executor = match &made {
        Some(made) => made,
        None => &program,
    };
    let host = Harness::postgres(&url)
        .at(at("2026-12-24T06:00:00Z"))
        .random_from(0);
    let runtime = Runtime::new().expect("runtime");
    let tick_at = |when: i64| {
        host.set_now(when);
        runtime.block_on(tick(ticking, &host, when))
    };
    runtime.block_on(async {
        let sensor = call(&program, &host, "add_sensor", vec![Value::text("Kitchen")]).await;
        for taken in [
            "2026-12-19T10:00:00Z",
            "2026-12-20T23:59:59.999Z",
            "2026-12-21T00:00:00Z",
            "2026-12-21T12:00:00Z",
            "2026-12-22T03:00:00Z",
            "2026-12-23T08:00:00Z",
        ] {
            call(
                &program,
                &host,
                "record_measurement",
                vec![
                    sensor.clone(),
                    Value::Instant(at(taken)),
                    // 21.0 °C, in kelvin at the kind's scale.
                    Value::Quantity(jadpo_value::Quantity {
                        kind: QuantityKind::Temperature,
                        amount: 29_415 * 10_i128.pow(QuantityKind::Temperature.scale() - 2),
                    }),
                ],
            )
            .await;
        }
    });
    assert_eq!(
        partitions(&url),
        [
            "2026-12-19",
            "2026-12-20",
            "2026-12-21",
            "2026-12-22",
            "2026-12-23"
        ]
    );

    // The first tick keeps the schedule's state; an hour on, the run at
    // 06:00 drops the three days that ended by 06:00 two days before, and
    // the four readings they held. The reading at 03:00 on the 22nd is
    // past its period too, but its day isn't, so it stays.
    let first = tick_at(at("2026-12-24T05:00:00Z"));
    assert!(purged(&first).0.is_empty(), "{:?}", first.due);
    let dropped = tick_at(at("2026-12-24T06:00:00Z"));
    assert_eq!(
        purged(&dropped),
        (vec![Ran::Succeeded { events: 0 }], Some(4), Some(3))
    );
    assert_eq!(partitions(&url), ["2026-12-22", "2026-12-23"]);
    assert_eq!(kept(&url), ["2026-12-22 03:00", "2026-12-23 08:00"]);

    // An hour on, nothing more is due.
    let nothing = tick_at(at("2026-12-24T07:00:00Z"));
    assert_eq!(
        purged(&nothing),
        (vec![Ran::Succeeded { events: 0 }], Some(0), Some(0))
    );

    // The 22nd goes once it ended two days before, at the first run from
    // midnight on the 25th, and not an hour before.
    let before = tick_at(at("2026-12-24T23:00:00Z"));
    assert_eq!(purged(&before).1, Some(0));
    assert_eq!(kept(&url), ["2026-12-22 03:00", "2026-12-23 08:00"]);
    let next = tick_at(at("2026-12-25T00:00:00Z"));
    assert_eq!(
        purged(&next),
        (vec![Ran::Succeeded { events: 0 }], Some(1), Some(1))
    );
    assert_eq!(partitions(&url), ["2026-12-23"]);
    assert_eq!(kept(&url), ["2026-12-23 08:00"]);
    // The run records count the same.
    assert_eq!(
        recorded(&url),
        [
            (Some(4), Some(3)),
            (Some(0), Some(0)),
            (Some(0), Some(0)),
            (Some(1), Some(1))
        ]
    );
}

#[test]
fn retention_drops_partitions_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    partitions_go_once_wholly_past_their_period("interpreted", false);
}

#[test]
fn retention_drops_partitions_compiled() {
    if !jadpo_test::live() {
        return;
    }
    partitions_go_once_wholly_past_their_period("compiled", true);
}
