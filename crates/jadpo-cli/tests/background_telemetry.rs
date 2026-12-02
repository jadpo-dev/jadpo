//! Background work in telemetry (area 16, "What is sent"; area 12,
//! "Watching schedules" and "How a delivery runs"; chunk O7). One project,
//! a household whose `round` schedule calls round each minute, saying a
//! chore is due for someone, whose `reminders` subscriber finds nobody home
//! and is tried again later, and whose `sweeping` schedule never finds a
//! broom. Ticked by a native deployable's `tick` command in `deployable.rs`
//! and by a Worker's cron under workerd in `workers/telemetry.rs`, both
//! send the collector double on this machine the same things: a span of
//! its own for each schedule run and for the delivery, the delivery's a
//! span of the round's trace; each run's duration, lateness and failure,
//! the delivery's duration and failure, the queue of deliveries waiting
//! and a paused schedule's skipped tick as metrics; and the alert
//! `sweeping` raised as a log event. None of it carries who the chore was
//! for, nor the database's address.

use std::path::Path;

use serde_json::Value;

use super::telemetry::{Collector, Received, attribute, metrics, parts, records, spans};

/// Who the chore is due for: a value of the app's data, which no payload
/// may carry.
pub(crate) const WHO: &str = "Ada Lovelace";

/// The household as a native deployable: its endpoint a setting, its logs
/// from `LogLevel.info`.
pub(crate) const NATIVE: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n    events: {\n        store: main\n    }\n    telemetry: {\n        endpoint: config.collector\n        send: {\n            logs: LogLevel.info\n        }\n    }\n}\n";

/// The household as a Worker that serves nothing and runs its schedules
/// and subscribers on the minute's cron.
pub(crate) const WORKER: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n    events: {\n        store: main\n    }\n    telemetry: {\n        endpoint: config.collector\n        send: {\n            logs: LogLevel.info\n        }\n    }\n    deployables: {\n        household: {\n            runs: [Trigger.schedules, Trigger.subscribers]\n            target: Target.wasm\n        }\n    }\n}\n";

/// The project's files: `application` given, the rest fixed, its
/// migrations and sources from an earlier run gone, so its schema is
/// this run's.
pub(crate) fn project_at(root: &Path, application: &str) {
    let _ = std::fs::remove_dir_all(root.join("database"));
    let _ = std::fs::remove_dir_all(root.join("domains"));
    let round = format!(
        "use home/entities {{ Visit }}\nuse home/events {{ ChoreDue }}\n\n/// Calls round the chores that are due.\naction call_round() -> Visit {{\n    emit ChoreDue {{\n        who: \"{WHO}\"\n    }}\n    return Visit.create {{\n        set: {{\n            chores: 1\n        }}\n    }}\n}}\n"
    );
    let files = [
        ("app.jadpo", application),
        (
            "config.jadpo",
            "config {\n    database_url: PostgresUrl\n    collector: Url\n}\n",
        ),
        (
            "domains/home/entities/visit.jadpo",
            "/// A round of the house.\nentity Visit {\n    id: Uuid\n    chores: Int\n\n    policy: {\n        create: [Access.system]\n        read: [Access.system]\n    }\n}\n",
        ),
        (
            "domains/home/events/chore_due.jadpo",
            "/// A chore came due for someone.\ntype ChoreDue = Event {\n    who: Text {\n        max_length: 40\n    }\n}\n",
        ),
        (
            "domains/home/failures/nobody_home.jadpo",
            "/// There is nobody home to remind.\ntype NobodyHome = Failure {\n    kind: FailureKind.unavailable\n    message: \"There is nobody home.\"\n}\n",
        ),
        (
            "domains/home/failures/no_broom.jadpo",
            "/// There is no broom to sweep with.\ntype NoBroom = Failure {\n    kind: FailureKind.conflict\n    message: \"There is no broom.\"\n}\n",
        ),
        ("domains/home/actions/call_round.jadpo", round.as_str()),
        (
            "domains/home/actions/sweep.jadpo",
            "use home/failures { NoBroom }\n\n/// Sweeps, and finds no broom.\naction sweep() fails NoBroom -> Unit {\n    reject NoBroom\n}\n",
        ),
        (
            "domains/home/actions/remind.jadpo",
            "use home/events { ChoreDue }\nuse home/failures { NobodyHome }\n\n/// Reminds whoever a chore is due for, and finds nobody home.\naction remind(event: ChoreDue) fails NobodyHome -> Unit {\n    reject NobodyHome\n}\n",
        ),
        (
            "domains/home/schedules/round.jadpo",
            "use home/actions { call_round }\n\n/// Calls round every minute.\nschedule round {\n    every: 1m\n    run: call_round()\n}\n",
        ),
        (
            "domains/home/schedules/sweeping.jadpo",
            "use home/actions { sweep }\n\n/// Sweeps every minute.\nschedule sweeping {\n    every: 1m\n    run: sweep()\n}\n",
        ),
        (
            "domains/home/subscribers/reminders.jadpo",
            "use home/actions { remind }\nuse home/events { ChoreDue }\n\n/// Reminds whoever each chore is due for.\nsubscriber reminders {\n    on: ChoreDue\n    run: remind(event)\n}\n",
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
            std::fs::write(&path, text).expect("written");
        }
    }
}

/// A string attribute's value.
fn text<'a>(list: &'a Value, key: &str) -> Option<&'a str> {
    attribute(list, key).and_then(|value| value["stringValue"].as_str())
}

/// Each data point of the metrics named `name`, whatever their shape.
fn points(metrics: &[Value], name: &str) -> Vec<Value> {
    metrics
        .iter()
        .filter(|metric| metric["name"] == name)
        .flat_map(|metric| {
            ["histogram", "sum", "gauge"]
                .iter()
                .flat_map(|shape| {
                    metric[*shape]["dataPoints"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Ticks the household with `tick` until each schedule has run and the
/// delivery has been tried (the first tick sees the schedules, the test
/// makes them due three minutes ago, the second runs them), then once more
/// with `round` paused; then checks what the collector was sent.
/// `database` is the household's database, as the native client opens it;
/// `secret` a value of the deployment's settings that no payload may carry.
pub(crate) fn reaches_the_collector(
    collector: &Collector,
    database: &str,
    secret: &str,
    tick: impl Fn(),
) {
    let rows = |sql: &str| super::deployable::rows(database, sql);
    tick();
    assert_eq!(
        rows("SELECT count(*) FROM jadpo_schedules"),
        vec![vec!["2".to_string()]],
        "the first tick saw both schedules"
    );
    rows("UPDATE jadpo_schedules SET next_run_at = now() - interval '3 minutes' RETURNING 1");
    tick();
    let ran = rows(
        "SELECT schedule, outcome, coalesce(failure::text, '') FROM jadpo_schedule_runs ORDER BY schedule",
    );
    assert_eq!(
        ran,
        vec![
            vec![
                "schedule round".to_string(),
                "succeeded".to_string(),
                String::new()
            ],
            vec![
                "schedule sweeping".to_string(),
                "failed".to_string(),
                ran[1][2].clone(),
            ],
        ]
    );
    assert_eq!(
        rows("SELECT status FROM jadpo_deliveries"),
        vec![vec!["pending".to_string()]],
        "nobody home: the delivery waits to be tried again"
    );
    rows(
        "UPDATE jadpo_schedules SET paused = true, next_run_at = now() - interval '1 second' WHERE schedule = 'schedule round' RETURNING 1",
    );
    tick();
    let received = collector.wait_for(|received| {
        let traces = spans(&parts(received, "/v1/traces"));
        let metrics = metrics(&parts(received, "/v1/metrics"));
        let logged = records(&parts(received, "/v1/logs"));
        traces.iter().any(|span| span["kind"] == 5)
            && traces
                .iter()
                .filter(|span| {
                    span["name"]
                        .as_str()
                        .is_some_and(|n| n.starts_with("schedule "))
                })
                .count()
                >= 2
            && !points(&metrics, "jadpo.schedule.skipped").is_empty()
            && logged
                .iter()
                .any(|record| record["body"]["stringValue"] == "schedule.alert")
    });
    carries_no_value(&received, secret);
    let traces = spans(&parts(&received, "/v1/traces"));

    // Each schedule's run is a trace of its own, the runtime's own work,
    // its action's span under it.
    let round = traces
        .iter()
        .find(|span| span["name"] == "schedule round")
        .expect("the round's span");
    assert_eq!(round["kind"], 1, "{round}");
    assert!(round.get("parentSpanId").is_none(), "{round}");
    assert_eq!(text(&round["attributes"], "jadpo.kind"), Some("schedule"));
    assert_eq!(text(&round["attributes"], "jadpo.name"), Some("home.round"));
    assert_eq!(
        text(&round["attributes"], "jadpo.identity"),
        Some("schedule round")
    );
    let action = traces
        .iter()
        .find(|span| span["name"] == "call_round" && span["traceId"] == round["traceId"])
        .expect("the round's action");
    assert_eq!(action["parentSpanId"], round["spanId"]);
    let sweeping = traces
        .iter()
        .find(|span| span["name"] == "schedule sweeping")
        .expect("the sweep's span, sent whole as it failed");
    assert_eq!(
        text(&sweeping["attributes"], "jadpo.failure"),
        Some("no_broom")
    );
    assert_ne!(sweeping["traceId"], round["traceId"]);

    // The delivery is a span of its own in the round's trace, under the
    // span that emitted its event, consuming it; its subscriber's action
    // under it.
    let delivery = traces
        .iter()
        .find(|span| span["name"] == "subscriber reminders")
        .expect("the delivery's span, sent whole as it failed");
    assert_eq!(delivery["kind"], 5, "{delivery}");
    assert_eq!(delivery["traceId"], round["traceId"]);
    assert_eq!(delivery["parentSpanId"], round["spanId"]);
    assert_eq!(
        text(&delivery["attributes"], "jadpo.kind"),
        Some("subscriber")
    );
    assert_eq!(
        text(&delivery["attributes"], "jadpo.name"),
        Some("home.reminders")
    );
    assert!(
        text(&delivery["attributes"], "jadpo.event")
            .is_some_and(|event| event.starts_with("type ") && event.ends_with("ChoreDue")),
        "{delivery}"
    );
    assert_eq!(
        text(&delivery["attributes"], "jadpo.delivery.state"),
        Some("pending")
    );
    assert_eq!(
        text(&delivery["attributes"], "jadpo.failure"),
        Some("nobody_home")
    );
    let id = text(&delivery["attributes"], "jadpo.delivery").expect("the delivery's id");
    assert_eq!(
        rows("SELECT id::text FROM jadpo_deliveries"),
        vec![vec![id.to_string()]]
    );
    let remind = traces
        .iter()
        .find(|span| span["name"] == "remind" && span["traceId"] == round["traceId"])
        .expect("the subscriber's action");
    assert_eq!(remind["parentSpanId"], delivery["spanId"]);

    // Each run's and the delivery's duration by kind, name and outcome, as
    // a threshold reads them; the due run's lateness; the failures.
    let sent = metrics(&parts(&received, "/v1/metrics"));
    let durations = points(&sent, "jadpo.run.duration");
    for (kind, name, outcome) in [
        ("schedule", "home.round", "value"),
        ("schedule", "home.sweeping", "failure"),
        ("subscriber", "home.reminders", "failure"),
    ] {
        assert!(
            durations.iter().any(|point| {
                text(&point["attributes"], "jadpo.kind") == Some(kind)
                    && text(&point["attributes"], "jadpo.name") == Some(name)
                    && text(&point["attributes"], "jadpo.outcome") == Some(outcome)
            }),
            "no duration for {kind} {name} {outcome}: {durations:#?}"
        );
    }
    let lateness = points(&sent, "jadpo.schedule.lateness");
    let late = lateness
        .iter()
        .find(|point| text(&point["attributes"], "jadpo.name") == Some("home.round"))
        .expect("the round's lateness");
    // Due three minutes before the tick that ran it.
    assert!(late["min"].as_f64().unwrap_or_default() >= 170.0, "{late}");
    let failures = points(&sent, "jadpo.failures");
    for (kind, name, code) in [
        ("schedule", "home.sweeping", "no_broom"),
        ("subscriber", "home.reminders", "nobody_home"),
    ] {
        assert!(
            failures.iter().any(|point| {
                text(&point["attributes"], "jadpo.kind") == Some(kind)
                    && text(&point["attributes"], "jadpo.name") == Some(name)
                    && text(&point["attributes"], "jadpo.failure") == Some(code)
            }),
            "no failure for {kind} {name}: {failures:#?}"
        );
    }

    // The tick's metrics: the delivery waiting, and how long since its
    // event; the paused schedule's skipped tick.
    let waiting = points(&sent, "jadpo.delivery.waiting");
    assert!(
        waiting.iter().any(|point| {
            text(&point["attributes"], "jadpo.name") == Some("home.reminders")
                && point["asInt"] == "1"
        }),
        "{waiting:#?}"
    );
    let oldest = points(&sent, "jadpo.delivery.oldest_waiting");
    assert!(
        oldest.iter().any(|point| {
            text(&point["attributes"], "jadpo.name") == Some("home.reminders")
                && point["asDouble"].as_f64().is_some_and(|age| age >= 0.0)
        }),
        "{oldest:#?}"
    );
    let skipped = points(&sent, "jadpo.schedule.skipped");
    assert!(
        skipped.iter().any(|point| {
            text(&point["attributes"], "jadpo.name") == Some("home.round")
                && text(&point["attributes"], "jadpo.reason") == Some("paused")
                && point["asInt"] == "1"
        }),
        "{skipped:#?}"
    );

    // The alert, a warning, as the host's log says it.
    let logged = records(&parts(&received, "/v1/logs"));
    let alert = logged
        .iter()
        .find(|record| record["body"]["stringValue"] == "schedule.alert")
        .expect("the alert");
    assert_eq!(alert["severityText"], "WARN", "{alert}");
    assert_eq!(
        text(&alert["attributes"], "alert"),
        Some("no_success"),
        "{alert}"
    );
    assert_eq!(
        text(&alert["attributes"], "schedule"),
        Some("sweeping"),
        "{alert}"
    );
    assert!(
        logged
            .iter()
            .any(|record| record["body"]["stringValue"] == "failure.rejected"
                && text(&record["attributes"], "code") == Some("no_broom")),
        "{logged:#?}"
    );
}

/// No payload carries who the chore was for, nor `secret`.
fn carries_no_value(received: &[Received], secret: &str) {
    for one in received {
        assert!(!one.body.contains(WHO), "a value was sent: {}", one.body);
        assert!(
            !one.body.contains(secret),
            "a secret was sent: {}",
            one.body
        );
    }
}
