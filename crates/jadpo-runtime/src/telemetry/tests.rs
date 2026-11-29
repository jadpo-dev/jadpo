//! The telemetry's own tests: what is read from the standard variables,
//! and the payloads' shapes.

use super::*;

#[test]
fn the_standard_headers_variable_is_read_as_the_specification_writes_it() {
    // A key made as the test runs, so none is written in the source.
    let key: String = ["k", "e", "y"].concat();
    assert_eq!(
        headers_of(&format!("x-honeycomb-team={key}%3D, other = two")).unwrap(),
        [
            ("x-honeycomb-team".to_string(), format!("{key}=")),
            ("other".to_string(), "two".to_string())
        ]
    );
    assert_eq!(headers_of("").unwrap(), []);
    assert!(headers_of("no-equals").is_none());
    assert!(headers_of("bad name=1").is_none());
}

#[test]
fn an_endpoint_left_out_is_read_from_the_standard_variable() {
    let plan = TelemetryPlan::default();
    let key: String = ["k", "e", "y"].concat();
    let found = destination(&plan, None, None, &|name: &str| match name {
        "OTEL_EXPORTER_OTLP_ENDPOINT" => Some("http://127.0.0.1:4318/".to_string()),
        "OTEL_EXPORTER_OTLP_HEADERS" => Some(format!("x-api-key=a%20{key}")),
        _ => None,
    })
    .unwrap();
    assert_eq!(found.0, "http://127.0.0.1:4318");
    assert_eq!(found.1, [("x-api-key".to_string(), format!("a {key}"))]);
    let missing = destination(&plan, None, None, &|_: &str| None).unwrap_err();
    assert_eq!(missing.code(), "telemetry_endpoint_missing");
    assert!(missing.message().contains("OTEL_EXPORTER_OTLP_ENDPOINT"));
    let invalid = destination(&plan, None, None, &|name: &str| {
        (name == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "collector:4318".to_string())
    })
    .unwrap_err();
    assert_eq!(invalid.code(), "telemetry_endpoint_invalid");
}

#[test]
fn each_runtime_event_has_a_level() {
    assert_eq!(level_of("operation.failed"), Level::Error);
    assert_eq!(level_of("schedule.alert"), Level::Warn);
    assert_eq!(level_of("failure.rejected"), Level::Info);
    assert_eq!(level_of("privacy.read"), Level::Info);
}

#[test]
fn a_logs_payload_keeps_only_the_levels_sent() {
    let records = [
        LogRecord {
            time_ms: 1,
            level: Level::Info,
            event: "failure.rejected".into(),
            fields: Map::new(),
        },
        LogRecord {
            time_ms: 2,
            level: Level::Error,
            event: "operation.failed".into(),
            fields: Map::new(),
        },
    ];
    let payload = otlp::logs(&Resource::default(), &records, None);
    let kept = otlp::logs_from(&payload, Level::Warn).unwrap();
    let records = &kept["resourceLogs"][0]["scopeLogs"][0]["logRecords"];
    assert_eq!(records.as_array().unwrap().len(), 1);
    assert_eq!(records[0]["severityText"], "ERROR");
    assert_eq!(records[0]["body"]["stringValue"], "operation.failed");
    assert!(otlp::logs_from(&payload, Level::Fatal).is_none());
}

#[test]
fn a_log_names_an_endpoint_without_what_was_written_into_it() {
    // Made as the test runs, so no credential is written in the source.
    let password: String = ["pass", "word"].concat();
    let endpoint = format!("https://user:{password}@collector.example:4318/otlp?x=1");
    assert_eq!(origin(&endpoint), "https://collector.example:4318");
    assert_eq!(origin("http://127.0.0.1:4318"), "http://127.0.0.1:4318");
}

/// When the collector can't be reached (chunk O6): a collector double
/// whose answer the test sets, a host whose clock it moves and whose
/// deferred work it runs, and a program that logs an error each time.
mod unreachable {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::super::unsent::{Dropped, InMemory, Retry, Unsent};
    use super::*;
    use crate::host::NoStore;
    use crate::{Database, LocalFuture};

    /// One payload the collector took: its address, headers and body.
    type Posted = (String, Vec<(String, String)>, String);

    /// What the collector answers: `None` for no answer at all.
    struct Collector {
        answer: Cell<Option<u16>>,
        posted: RefCell<Vec<Posted>>,
        tried: Cell<u32>,
    }

    struct Through(Rc<Collector>);

    impl Transport for Through {
        fn post<'a>(
            &'a self,
            url: &'a str,
            headers: &'a [(String, String)],
            body: Vec<u8>,
            _timeout_ms: u64,
        ) -> LocalFuture<'a, Result<u16, String>> {
            Box::pin(async move {
                let collector = &self.0;
                collector.tried.set(collector.tried.get() + 1);
                match collector.answer.get() {
                    None => Err("connection refused".to_string()),
                    Some(status) => {
                        if (200..300).contains(&status) {
                            collector.posted.borrow_mut().push((
                                url.to_string(),
                                headers.to_vec(),
                                String::from_utf8(body).expect("JSON"),
                            ));
                        }
                        Ok(status)
                    }
                }
            })
        }
    }

    struct Machine {
        store: NoStore,
        now: Cell<i64>,
        deferred: RefCell<Vec<LocalFuture<'static, ()>>>,
        logged: RefCell<Vec<(String, Map<String, Json>)>>,
    }

    impl Host for Machine {
        fn database(&self, _store: &str) -> Option<&dyn Database> {
            Some(&self.store)
        }

        fn random(&self, _bytes: &mut [u8]) -> bool {
            false
        }

        fn now_ms(&self) -> Option<i64> {
            Some(self.now.get())
        }

        fn defer(&self, work: LocalFuture<'static, ()>) {
            self.deferred.borrow_mut().push(work);
        }

        fn log(&self, event: &str, fields: Map<String, Json>) {
            self.logged.borrow_mut().push((event.to_string(), fields));
        }
    }

    impl Machine {
        fn run(&self) {
            let work: Vec<_> = self.deferred.borrow_mut().drain(..).collect();
            for work in work {
                crate::block_on(work).expect("nothing waits");
            }
        }
    }

    /// The credential, made as the test runs, so none is in the source.
    fn credential() -> String {
        ["s", "e", "c", "r", "e", "t"].concat()
    }

    fn program(collector: &Rc<Collector>, unsent: Rc<dyn Unsent>) -> (Telemetry, Machine) {
        let telemetry = Telemetry::new(Resource {
            service: "app".into(),
            ..Resource::default()
        })
        .sending(Sending {
            endpoint: "http://collector.test".into(),
            headers: vec![("x-key".into(), credential())],
            plan: TelemetryPlan::default(),
            transport: Rc::new(Through(Rc::clone(collector))),
        })
        .keeping_unsent(unsent);
        let machine = Machine {
            store: NoStore,
            now: Cell::new(1_800_000_000_000),
            deferred: RefCell::default(),
            logged: RefCell::default(),
        };
        (telemetry, machine)
    }

    fn collector(answer: Option<u16>) -> Rc<Collector> {
        Rc::new(Collector {
            answer: Cell::new(answer),
            posted: RefCell::default(),
            tried: Cell::new(0),
        })
    }

    /// One error logged as request `n`, then sent with a tick.
    fn logged_and_flushed(telemetry: &Telemetry, machine: &Machine, n: u32) {
        let mut fields = Map::new();
        fields.insert("request_id".into(), Json::from(format!("req-{n}")));
        telemetry.log(machine.now_ms(), "operation.failed", &fields);
        telemetry.flush(machine);
        machine.run();
    }

    #[test]
    fn what_the_collector_didnt_answer_is_kept_and_sent_again_oldest_first() {
        let collector = collector(None);
        let unsent = Rc::new(InMemory::default());
        let (telemetry, machine) = program(&collector, unsent.clone());
        logged_and_flushed(&telemetry, &machine, 1);
        assert_eq!(unsent.waiting(), 1);
        assert_eq!(collector.tried.get(), 1);
        // While it waits to try again, a second is kept without a try.
        machine.now.set(machine.now.get() + 500);
        logged_and_flushed(&telemetry, &machine, 2);
        assert_eq!(unsent.waiting(), 2);
        assert_eq!(collector.tried.get(), 1);
        // The collector is back: once the wait is over, what was kept goes
        // first, then what is new.
        collector.answer.set(Some(200));
        machine.now.set(machine.now.get() + 1_000);
        logged_and_flushed(&telemetry, &machine, 3);
        assert_eq!(unsent.waiting(), 0);
        let posted = collector.posted.borrow();
        let ids: Vec<u32> = posted
            .iter()
            .map(|(url, _, body)| {
                assert_eq!(url, "http://collector.test/v1/logs");
                (1..=3)
                    .find(|n| body.contains(&format!("req-{n}")))
                    .expect("a request's log")
            })
            .collect();
        assert_eq!(ids, [1, 2, 3]);
        // Each was sent with the credential, which wasn't kept with it.
        assert!(
            posted
                .iter()
                .all(|(_, headers, _)| headers.contains(&("x-key".into(), credential())))
        );
        // The host's log said, at the next send, how many failed and what
        // waited then.
        let logged = machine.logged.borrow();
        let (event, fields) = logged.first().expect("the failure said");
        assert_eq!(event, "telemetry.send_failed");
        assert_eq!(fields["failed"], 1);
        assert_eq!(fields["waiting"], 1);
        assert_eq!(fields["dropped"], 0);
        assert!(!format!("{fields:?}").contains(&credential()));
    }

    #[test]
    fn a_full_buffer_drops_its_oldest_and_counts_them_for_the_collector() {
        let collector = collector(Some(503));
        // Room for two payloads of this size, not three.
        let probe = {
            let mut fields = Map::new();
            fields.insert("request_id".into(), Json::from("req-1"));
            otlp::logs(
                &Resource {
                    service: "app".into(),
                    ..Resource::default()
                },
                &[LogRecord {
                    time_ms: 1_800_000_000_000,
                    level: Level::Error,
                    event: "operation.failed".into(),
                    fields,
                }],
                None,
            )
            .to_string()
            .len()
        };
        let unsent = Rc::new(InMemory::new(probe * 2 + probe / 2));
        let (telemetry, machine) = program(&collector, unsent.clone());
        for n in 1..=5 {
            logged_and_flushed(&telemetry, &machine, n);
        }
        assert_eq!(unsent.waiting(), 2);
        assert_eq!(
            unsent.dropped(),
            Dropped {
                logs: 3,
                ..Dropped::default()
            }
        );
        // The one try a 503 got, then the wait.
        assert_eq!(collector.tried.get(), 1);
        collector.answer.set(Some(200));
        machine.now.set(machine.now.get() + 2_000);
        telemetry.flush(&machine);
        machine.run();
        let posted = collector.posted.borrow();
        assert_eq!(posted.len(), 3, "the two kept, then the count");
        assert!(posted[0].2.contains("req-4"));
        assert!(posted[1].2.contains("req-5"));
        let (url, _, body) = &posted[2];
        assert_eq!(url, "http://collector.test/v1/metrics");
        let body: Json = serde_json::from_str(body).expect("JSON");
        let metric = &body["resourceMetrics"][0]["scopeMetrics"][0]["metrics"][0];
        assert_eq!(metric["name"], "jadpo.telemetry.dropped");
        assert_eq!(metric["unit"], "{payload}");
        assert_eq!(metric["sum"]["isMonotonic"], true);
        let point = &metric["sum"]["dataPoints"][0];
        assert_eq!(point["asInt"], "3");
        assert_eq!(point["attributes"][0]["key"], "jadpo.signal");
        assert_eq!(point["attributes"][0]["value"]["stringValue"], "logs");
        drop(posted);
        assert!(unsent.dropped().is_empty(), "counted off once told");
        // Told once: the next send carries no count.
        logged_and_flushed(&telemetry, &machine, 6);
        assert_eq!(collector.posted.borrow().len(), 4);
    }

    #[test]
    fn a_payload_the_collector_refuses_is_never_kept() {
        let collector = collector(Some(400));
        let unsent = Rc::new(InMemory::default());
        let (telemetry, machine) = program(&collector, unsent.clone());
        logged_and_flushed(&telemetry, &machine, 1);
        logged_and_flushed(&telemetry, &machine, 2);
        assert_eq!(unsent.waiting(), 0);
        assert_eq!(collector.tried.get(), 2, "no wait after a refusal");
        assert!(unsent.dropped().is_empty());
    }

    #[test]
    fn the_wait_doubles_to_a_minute_and_ends_once_the_collector_answers() {
        let mut retry = Retry::default();
        let mut waits = Vec::new();
        for _ in 0..9 {
            retry.unreachable(0);
            waits.push(retry.waited_ms);
        }
        assert_eq!(
            waits,
            [
                1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000, 60_000
            ]
        );
        assert!(retry.waiting(59_999));
        assert!(!retry.waiting(60_000));
        retry.reached();
        assert!(!retry.waiting(0));
        retry.unreachable(0);
        assert_eq!(retry.waited_ms, 1_000);
    }

    #[test]
    fn a_payload_past_the_whole_bound_is_dropped_itself() {
        let unsent = InMemory::new(10);
        unsent.keep(Signal::Traces, vec![b'x'; 11]);
        unsent.keep(Signal::Metrics, vec![b'y'; 4]);
        assert_eq!(unsent.waiting(), 1);
        assert_eq!(unsent.dropped().traces, 1);
        let claim = unsent.claim().expect("free");
        assert!(unsent.claim().is_none(), "one sender at a time");
        drop(claim);
        assert!(unsent.claim().is_some());
    }
}
