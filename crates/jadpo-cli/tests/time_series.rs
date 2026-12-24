//! Time-series entities on TimescaleDB (area 5, "Time-series entities on
//! TimescaleDB"; chunk TS1): `time_series:` makes the entity's table a
//! hypertable, its primary key `id` and the time field, in the migration
//! that adds it, the first one creating the extension; added to a table
//! with rows, the migration moves them into partitions; a new
//! `partition:` applies to later partitions; removing it, or changing
//! `time:`, is refused by `jadpo migrate new`; each thing a hypertable
//! can't keep is `data.time_series_invalid` where it is written; and a
//! server without TimescaleDB, or not preloading it, stops `jadpo migrate
//! apply` with `migration.extension_missing` before anything changes.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools, which must offer TimescaleDB
//! preloaded for the live tests that make hypertables (CI's image does,
//! `tools/fixtures/postgres/Dockerfile`): on a machine whose server
//! doesn't, they are skipped, saying so, except under CI, where they fail.
//! `JADPO_SKIP_POSTGRES=1` skips the live part.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::Output;
use jadpo_runtime::{Database, SqlValue};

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

const SENSOR: &str = "use sensing/types { SensorName }\n\n/// A thermometer that reports readings.\nentity Sensor {\n    id: Uuid\n    name: SensorName\n}\n";

const SERIES: &str =
    "\n    time_series: {\n        time: sampled_at\n        partition: 1d\n    }\n";

/// `Measurement`, with `extra` after its fields: a `time_series:` section, or
/// nothing.
fn measurement(extra: &str) -> String {
    format!(
        "use sensing/entities {{ Sensor }}\n\n/// One temperature a sensor reported.\nentity Measurement {{\n    id: Uuid\n    sensor_id: Sensor.id {{\n        on_delete: OnDelete.cascade\n    }}\n    sampled_at: Instant\n    temperature: Temperature\n{extra}}}\n"
    )
}

/// A project keeping each sensor's readings, with a test that records two
/// and reads back those since a time; `series` makes `Measurement` a time
/// series.
fn project(name: &str, series: bool) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("time-series-{name}"));
    let _ = fs::remove_dir_all(&root);
    write(&root, "app.jadpo", "application {}\n");
    write(
        &root,
        "domains/sensing/types/sensor_name.jadpo",
        "/// What a sensor is called.\ntype SensorName = Text {\n    max_length: 80\n}\n",
    );
    write(&root, "domains/sensing/entities/sensor.jadpo", SENSOR);
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(if series { SERIES } else { "" }),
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
    write(
        &root,
        "domains/sensing/queries/measurements_since.jadpo",
        "use sensing/entities { Measurement, Sensor }\n\n/// A sensor's readings since a time, newest first.\nquery measurements_since(sensor_id: Sensor.id, since: Measurement.sampled_at) -> List<Measurement> {\n    from: Measurement\n    where: Measurement.sensor_id == sensor_id and Measurement.sampled_at >= since\n    order: [Measurement.sampled_at desc]\n    limit: 100\n}\n",
    );
    write(
        &root,
        "domains/sensing/actions/record_measurement.test.jadpo",
        "use sensing/actions { add_sensor }\nuse sensing/entities { Measurement, Sensor }\nuse sensing/queries { measurements_since }\n\ntest \"a sensor's readings are kept and read back by time\" {\n    var sensor: Sensor = add_sensor(\"Kitchen\")\n    var first: Measurement = record_measurement(sensor, \"2026-12-20T08:00:00Z\", 19.5degC)\n    var second: Measurement = record_measurement(sensor, \"2026-12-24T08:00:00Z\", 21degC)\n    var found: List<Measurement> = measurements_since(sensor.id, \"2026-12-23T00:00:00Z\")\n    assert found == [second]\n    var kept: Measurement = attempt Measurement.get(first.id)\n    assert kept == first\n}\n",
    );
    root
}

/// The migrations' folders, oldest first.
fn migrations(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found
}

/// The newest migration's SQL, and its path.
fn latest_sql(root: &Path) -> (String, PathBuf) {
    let folder = migrations(root).pop().expect("a migration");
    let path = folder.join("postgres.sql");
    (fs::read_to_string(&path).expect("postgres.sql"), path)
}

/// Runs `sql` with `params` on the database at `url`, committed.
fn rows(url: &str, sql: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, String> {
    let store = jadpo_host_native::postgres(url).map_err(|e| format!("{e:?}"))?;
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.map_err(|e| format!("{e:?}"))?;
        let found = transaction.query(sql, params).await;
        match found {
            Ok(found) => {
                transaction.commit().await.map_err(|e| format!("{e:?}"))?;
                Ok(found)
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(format!("{error:?}"))
            }
        }
    })
}

fn text(found: &[Vec<SqlValue>]) -> Vec<Vec<String>> {
    found
        .iter()
        .map(|row| {
            row.iter()
                .map(|value| match value {
                    SqlValue::Text(text) => text.clone(),
                    SqlValue::Int4(n) => n.to_string(),
                    SqlValue::Int8(n) => n.to_string(),
                    other => format!("{other:?}"),
                })
                .collect()
        })
        .collect()
}

/// A new database on the run's server that offers TimescaleDB preloaded,
/// or `None`, saying so, where the server doesn't (a failure under CI).
fn timescale_database(stem: &str) -> Option<String> {
    let server = jadpo_test::database::server_for(true).unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database(stem).expect("database");
    let offered = rows(
        &url,
        "SELECT count(*)::int FROM pg_available_extensions WHERE name = 'timescaledb'",
        &[],
    )
    .expect("extensions");
    let preloaded = rows(
        &url,
        "SELECT current_setting('shared_preload_libraries')",
        &[],
    )
    .expect("setting");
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

#[test]
fn a_migration_makes_the_hypertable_and_the_tests_pass() {
    let root = project("made", true);
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    let (sql, _) = latest_sql(&root);
    assert!(
        sql.contains("-- store: main\nCREATE EXTENSION IF NOT EXISTS \"timescaledb\";\n"),
        "{sql}"
    );
    assert!(
        sql.contains("    CONSTRAINT \"measurement_pkey\" PRIMARY KEY (\"id\", \"sampled_at\")\n"),
        "{sql}"
    );
    assert!(
        sql.contains("SELECT create_hypertable('\"measurement\"', by_range('sampled_at', INTERVAL '1 day'), create_default_indexes => false);\n"),
        "{sql}"
    );
    assert!(
        sql.contains(
            "CREATE INDEX \"measurement_sampled_at_idx\" ON \"measurement\" (\"sampled_at\");\n"
        ),
        "{sql}"
    );
    // The hypertable comes before the reference and the index, which
    // then hold on every partition.
    let made = sql.find("create_hypertable").expect("made");
    assert!(
        made < sql
            .find("ADD CONSTRAINT \"measurement_sensor_id_fkey\"")
            .expect("reference")
    );
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("series_made") else {
        return;
    };
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let found = rows(
        &url,
        "SELECT d.hypertable_name::text, d.column_name::text, d.time_interval::text FROM timescaledb_information.dimensions d",
        &[],
    )
    .expect("dimensions");
    assert_eq!(text(&found), [["measurement", "sampled_at", "1 day"]]);
    let key = rows(
        &url,
        "SELECT a.attname::text FROM pg_index i JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey) WHERE i.indrelid = 'measurement'::regclass AND i.indisprimary ORDER BY array_position(i.indkey, a.attnum)",
        &[],
    )
    .expect("key");
    assert_eq!(text(&key), [["id"], ["sampled_at"]]);
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(
        tested.stdout.contains("tested: 1 passed"),
        "{}",
        tested.stdout
    );
}

#[test]
fn a_table_with_rows_moves_them_into_the_hypertable() {
    let root = project("moved", false);
    let first = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(first.code, 0, "{}{}", first.stdout, first.stderr);
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(SERIES),
    );
    let second = jadpo(&root, &["migrate", "new", "keep_readings_by_time"]);
    assert_eq!(second.code, 0, "{}{}", second.stdout, second.stderr);
    let (sql, _) = latest_sql(&root);
    assert!(
        sql.contains("ALTER TABLE \"measurement\" DROP CONSTRAINT \"measurement_pkey\";\nALTER TABLE \"measurement\" ADD CONSTRAINT \"measurement_pkey\" PRIMARY KEY (\"id\", \"sampled_at\");\n-- moves every row of `measurement` into the hypertable's partitions, holding the table locked against reads and writes while it copies them: best applied while the table is quiet\nSELECT create_hypertable('\"measurement\"', by_range('sampled_at', INTERVAL '1 day'), create_default_indexes => false, migrate_data => true);\n"),
        "{sql}"
    );
    assert!(
        sql.starts_with(&format!(
            "-- {}: written by",
            migrations(&root)[1].file_name().unwrap().to_string_lossy()
        )) && sql.contains("CREATE EXTENSION IF NOT EXISTS \"timescaledb\";\n"),
        "{sql}"
    );
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("series_moved") else {
        return;
    };
    // The first migration alone, then rows, then the second.
    let latest = migrations(&root).pop().expect("second");
    let held = root.join("held-back");
    fs::rename(&latest, &held).expect("held back");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    rows(
        &url,
        "INSERT INTO sensor (id, name) VALUES ('0190a000-0000-7000-8000-000000000001', 'Hall')",
        &[],
    )
    .expect("a sensor");
    rows(
        &url,
        "INSERT INTO measurement (id, sensor_id, sampled_at, temperature) SELECT gen_random_uuid(), '0190a000-0000-7000-8000-000000000001', timestamptz '2026-12-01T00:00:00Z' + n * interval '1 day', 290.15 FROM generate_series(0, 9) AS n",
        &[],
    )
    .expect("rows");
    fs::rename(&held, &latest).expect("put back");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let counted = rows(
        &url,
        "SELECT (SELECT count(*)::int FROM measurement), (SELECT count(*)::int FROM timescaledb_information.chunks WHERE hypertable_name = 'measurement')",
        &[],
    )
    .expect("counted");
    assert_eq!(text(&counted), [["10", "10"]]);
}

#[test]
fn a_new_partition_applies_to_later_partitions() {
    let root = project("partition", true);
    assert_eq!(jadpo(&root, &["migrate", "new", "initial"]).code, 0);
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(&SERIES.replace("partition: 1d", "partition: 6h")),
    );
    let second = jadpo(&root, &["migrate", "new", "finer_partitions"]);
    assert_eq!(second.code, 0, "{}{}", second.stdout, second.stderr);
    let (sql, _) = latest_sql(&root);
    assert!(
        sql.ends_with(
            "-- store: main\nSELECT set_chunk_time_interval('\"measurement\"', INTERVAL '6 hours');\n"
        ),
        "{sql}"
    );
    // The same span written another way is no change.
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(&SERIES.replace("partition: 1d", "partition: 360m")),
    );
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("series_partition") else {
        return;
    };
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let found = rows(
        &url,
        "SELECT time_interval::text FROM timescaledb_information.dimensions WHERE hypertable_name = 'measurement'",
        &[],
    )
    .expect("dimensions");
    assert_eq!(text(&found), [["06:00:00"]]);
}

#[test]
fn removing_a_time_series_or_changing_its_time_is_refused() {
    let root = project("refused", true);
    assert_eq!(jadpo(&root, &["migrate", "new", "initial"]).code, 0);
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(""),
    );
    let found = rules(&root);
    assert!(
        found.contains(&(
            "data.time_series_invalid".to_string(),
            "`Measurement` is no longer a time-series entity".to_string()
        )),
        "{found:?}"
    );
    let removed = jadpo(&root, &["migrate", "new", "plain_readings"]);
    assert_eq!(removed.code, 1, "{}{}", removed.stdout, removed.stderr);
    assert!(
        format!("{}{}", removed.stdout, removed.stderr)
            .contains("TimescaleDB can't turn a hypertable back into a table."),
        "{}{}",
        removed.stdout,
        removed.stderr
    );
    write(
        &root,
        "domains/sensing/entities/measurement.jadpo",
        &measurement(SERIES)
            .replace(
                "    sampled_at: Instant\n",
                "    sampled_at: Instant\n    received_at: Instant\n",
            )
            .replace("time: sampled_at", "time: received_at"),
    );
    let found = rules(&root);
    assert!(
        found.contains(&(
            "data.time_series_invalid".to_string(),
            "`Measurement` would be kept by `received_at` instead of `sampled_at`".to_string()
        )),
        "{found:?}"
    );
    let moved = jadpo(&root, &["migrate", "new", "by_arrival"]);
    assert_eq!(moved.code, 1, "{}{}", moved.stdout, moved.stderr);
    assert!(
        format!("{}{}", moved.stdout, moved.stderr)
            .contains("TimescaleDB can't partition a hypertable by another column."),
        "{}{}",
        moved.stdout,
        moved.stderr
    );
    assert_eq!(migrations(&root).len(), 1);
}

/// The rules `jadpo check --json` reports for `root`.
fn rules(root: &Path) -> Vec<(String, String)> {
    let checked = jadpo(root, &["check", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&checked.stdout).expect("json");
    document["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| {
            (
                d["rule"].as_str().unwrap_or_default().to_string(),
                d["message"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

#[test]
fn each_thing_a_hypertable_can_t_keep_is_refused_where_it_is_written() {
    let cases: [(&str, &str, &str, &str); 11] = [
        (
            "no-time",
            "domains/sensing/entities/measurement.jadpo",
            "time: sampled_at\n",
            "`Measurement`'s `time_series:` has no `time:`",
        ),
        (
            "optional-time",
            "domains/sensing/entities/measurement.jadpo",
            "sampled_at: Instant\n",
            "`Measurement.sampled_at` can be `none`",
        ),
        (
            "not-a-time",
            "domains/sensing/entities/measurement.jadpo",
            "time: sampled_at",
            "`Measurement.temperature` isn't a time to keep records by",
        ),
        (
            "partition",
            "domains/sensing/entities/measurement.jadpo",
            "partition: 1d",
            "`Measurement`'s `partition:` must be a time from `1h` to `365d`",
        ),
        (
            "supplied",
            "domains/sensing/entities/measurement.jadpo",
            "    id: Uuid\n",
            "`Measurement` is a time-series entity whose `id` callers supply",
        ),
        (
            "unique",
            "domains/sensing/entities/measurement.jadpo",
            "    temperature: Temperature\n",
            "`Measurement`'s unique rule `one_per_sensor` doesn't hold `sampled_at`",
        ),
        (
            "reference",
            "domains/sensing/entities/sensor.jadpo",
            "    name: SensorName\n",
            "`Sensor.latest_id` refers to `Measurement`, a time-series entity",
        ),
        (
            "audit",
            "domains/sensing/entities/measurement.jadpo",
            "    temperature: Temperature\n",
            "`Measurement` is a time-series entity with an `audit:`",
        ),
        (
            "total",
            "domains/sensing/entities/sensor.jadpo",
            "    name: SensorName\n",
            "`Sensor.readings` totals `Measurement`, a time-series entity",
        ),
        (
            "redis",
            "domains/sensing/entities/measurement.jadpo",
            "    temperature: Temperature\n",
            "`Measurement` is a time-series entity in `cache`, which is a Redis connection",
        ),
        (
            "update",
            "domains/sensing/actions/record_measurement.jadpo",
            "",
            "`Measurement.update` changes `Measurement.sampled_at`, the time its records are kept by",
        ),
    ];
    for (name, file, find, message) in cases {
        let root = project(&format!("refusal-{name}"), true);
        let path = root.join(file);
        let was = fs::read_to_string(&path).expect("file");
        let now = match name {
            "no-time" => was.replace(find, ""),
            "optional-time" => was.replace(find, "sampled_at: Instant?\n"),
            "not-a-time" => was.replace(find, "time: temperature"),
            "partition" => was.replace(find, "partition: 30m"),
            "supplied" => was.replace(find, "    id: Uuid {\n        supplied: true\n    }\n"),
            "unique" => was.replace(
                find,
                "    temperature: Temperature\n\n    unique: {\n        one_per_sensor: [sensor_id, temperature]\n    }\n",
            ),
            "reference" => format!(
                "use sensing/entities {{ Measurement }}\n{}",
                was.replace(
                    find,
                    "    name: SensorName\n    latest_id: Measurement.id? {\n        on_delete: OnDelete.cleared\n    }\n",
                )
            ),
            "audit" => was.replace(find, "    temperature: Temperature\n\n    audit: {}\n"),
            "total" => {
                write(
                    &root,
                    "domains/sensing/types/measurement_count.jadpo",
                    "/// How many readings a sensor has reported.\ntype MeasurementCount = Int {\n    min: 0\n}\n",
                );
                format!(
                    "use sensing/entities {{ Measurement }}\nuse sensing/types {{ MeasurementCount }}\n{}",
                    was.replace(
                            find,
                            "    name: SensorName\n    readings: MeasurementCount {\n        total: count(Measurement.sensor_id)\n    }\n",
                        )
                )
            }
            "redis" => {
                write(
                    &root,
                    "app.jadpo",
                    "application {\n    connections: {\n        cache: {\n            driver: Driver.redis\n            url: config.redis_url\n        }\n    }\n}\n",
                );
                write(&root, "config.jadpo", "config {\n    redis_url: RedisUrl\n}\n");
                was.replace(find, "    temperature: Temperature\n\n    store: cache\n    expires_after: 1d\n")
            }
            _ => format!(
                "{was}\n/// Moves a reading to another time.\naction retime_measurement(reading: Measurement, sampled_at: Measurement.sampled_at) -> Measurement {{\n    return Measurement.update(reading) {{\n        set: {{\n            sampled_at: sampled_at\n        }}\n    }}\n}}\n"
            ),
        };
        assert_ne!(was, now, "{name}");
        fs::write(&path, now).expect("write");
        let found = rules(&root);
        assert!(
            found
                .iter()
                .any(|(rule, said)| rule == "data.time_series_invalid" && said == message),
            "{name}: {found:?}"
        );
    }
}

#[test]
fn a_server_without_timescaledb_is_refused_before_anything_runs() {
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database("series_missing").expect("database");
    let root = project("missing", true);
    assert_eq!(jadpo(&root, &["migrate", "new", "initial"]).code, 0);
    // A server whose TimescaleDB is missing, as a name no server offers.
    let (sql, path) = latest_sql(&root);
    fs::write(
        &path,
        sql.replace(
            "CREATE EXTENSION IF NOT EXISTS \"timescaledb\"",
            "CREATE EXTENSION IF NOT EXISTS \"jadpo_missing_timescaledb\"",
        ),
    )
    .expect("write");
    let refused = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(refused.code, 1, "{}{}", refused.stdout, refused.stderr);
    assert!(
        refused
            .stderr
            .starts_with("error: `main` has no `jadpo_missing_timescaledb` extension\n"),
        "{}",
        refused.stderr
    );
    let tables = rows(
        &url,
        "SELECT count(*)::int FROM pg_tables WHERE schemaname = 'public'",
        &[],
    );
    assert_eq!(tables, Ok(vec![vec![SqlValue::Int4(0)]]));
}

/// A server offering TimescaleDB without loading it: where the machine has
/// TimescaleDB installed, a disposable server of its own started without
/// it preloaded; where it hasn't, the server doesn't offer it at all, and
/// either way `jadpo migrate apply` says which.
#[test]
fn a_server_not_preloading_timescaledb_says_so() {
    if !jadpo_test::live() {
        return;
    }
    let Ok(server) = jadpo_test::postgres::Server::start_on_tcp(None) else {
        println!("skipped: no PostgreSQL tools on this machine to start a server of its own");
        return;
    };
    let url = server.create_database("series_unloaded").expect("database");
    let root = project("unloaded", true);
    assert_eq!(jadpo(&root, &["migrate", "new", "initial"]).code, 0);
    let refused = Jadpo::default()
        .dated()
        .run(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(refused.code, 1, "{}{}", refused.stdout, refused.stderr);
    let offered = rows(
        &url,
        "SELECT count(*)::int FROM pg_available_extensions WHERE name = 'timescaledb'",
        &[],
    )
    .expect("extensions");
    if offered == vec![vec![SqlValue::Int4(1)]] {
        assert_eq!(
            refused.stderr,
            "error: `main`'s server doesn't preload `timescaledb`\n  reason: `timescaledb` is TimescaleDB, which keeps the project's time-series entities in hypertables; there is no fallback, since their tables are made as hypertables. The project's migrations create it, and its database server offers it, but the server must load it when it starts, through `shared_preload_libraries`, which it doesn't name, so nothing was applied. Only whoever runs the server can set it.\n  next: Add `timescaledb` to the server's `shared_preload_libraries` and restart it (on a hosted service, in its settings), then run the command again (human)\n  rule: migration.extension_missing\n  help: https://jadpo.dev/docs/errors/migration.extension_missing\n"
        );
    } else {
        assert!(
            refused
                .stderr
                .starts_with("error: `main` has no `timescaledb` extension\n"),
            "{}",
            refused.stderr
        );
    }
}
