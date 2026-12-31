use std::task::{Context, Poll, Waker};

use super::memory::InMemory;
use super::*;
use crate::MemoryHost;

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;

/// Runs `future`, which never waits here.
fn now<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("it waited"),
    }
}

fn event(at: i64, who: &str) -> Event {
    Event {
        id: [1; 16],
        at,
        kind: ROUTE,
        name: "GET /cakes".into(),
        step: String::new(),
        status: 200,
        code: String::new(),
        ms: 12,
        client: "computer",
        signed_in: false,
        flags: String::new(),
        filled: String::new(),
        visitor: Some(Rc::new(Visitor::new(who, "Mozilla/5.0"))),
    }
}

/// A host with one variable.
struct Says(&'static str, &'static str);

impl Host for Says {
    fn database(&self, _: &str) -> Option<&dyn crate::Database> {
        None
    }
    fn variable(&self, name: &str) -> Option<String> {
        (name == self.0).then(|| self.1.to_string())
    }
    fn random(&self, _: &mut [u8]) -> bool {
        false
    }
}

/// A store that is down, or stops as it commits.
struct Broken(Unkept);

impl Store for Broken {
    fn open(&self, _: i32, key: Option<String>) -> store::Asked<'_, Day> {
        let day = Day { key, share: PLACES };
        Box::pin(std::future::ready(Ok(day)))
    }
    fn add<'a>(&'a self, _: &'a Batch) -> crate::LocalFuture<'a, Result<i64, Unkept>> {
        Box::pin(std::future::ready(Err(self.0)))
    }
    fn thin(&self, _: i32, _: i32, _: i32) -> store::Asked<'_, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn ask<'a>(&'a self, _: &'a Question) -> store::Asked<'a, Answer> {
        Box::pin(std::future::ready(Err(crate::StoreError::Unavailable)))
    }
    fn clear(&self, _: i64, _: i32) -> store::Asked<'_, store::Cleared> {
        Box::pin(std::future::ready(Err(crate::StoreError::Unavailable)))
    }
    fn say<'a>(&'a self, _: &'a Change) -> store::Asked<'a, bool> {
        Box::pin(std::future::ready(Err(crate::StoreError::Unavailable)))
    }
}

#[test]
fn a_store_in_memory_does_what_every_store_must() {
    now(conformance::holds(&InMemory::default()));
}

#[test]
fn a_visit_s_code_says_nothing_and_changes_with_the_day_s_key() {
    let who = Visitor::new("10.0.0.1", "Mozilla/5.0");
    let one = code("monday", &who);
    assert_eq!(one.len(), 16);
    assert_eq!(
        one,
        code("monday", &Visitor::new("10.0.0.1", "Mozilla/5.0"))
    );
    assert_ne!(one, code("tuesday", &who));
    assert_ne!(
        one,
        code("monday", &Visitor::new("10.0.0.2", "Mozilla/5.0"))
    );
    // What one part ends with is never read as what the next begins with.
    assert_ne!(
        code("k", &Visitor::new("ab", "c")),
        code("k", &Visitor::new("a", "bc"))
    );
    assert_eq!(format!("{who:?}"), "Visitor");
    let day = Day {
        key: Some("monday".into()),
        share: PLACES,
    };
    assert!(!format!("{day:?}").contains("monday"));
}

#[test]
fn a_store_that_is_down_holds_up_nothing_and_what_is_dropped_is_counted() {
    let held = Held::default();
    let host = MemoryHost::default();
    for _ in 0..MOST_WAITING + 5 {
        held.keep(event(NOW, "a"));
    }
    assert_eq!(held.waiting(), (MOST_WAITING, 5));
    now(held.write(&Broken(Unkept::Not), &host, NOW));
    held.day.replace(None);
    assert_eq!(held.waiting(), (MOST_WAITING, 5));
    // Once it is back, everything is there and what was dropped is said.
    let store = InMemory::default();
    now(held.write(&store, &host, NOW));
    assert_eq!(held.waiting(), (0, 0));
    let days = Question::Days { from: 0 };
    let Ok(Answer::Days(days)) = now(store.ask(&days)) else {
        panic!("no days");
    };
    assert_eq!(days[0].dropped, 5);
}

#[test]
fn a_batch_that_may_have_been_kept_is_never_counted_twice() {
    let held = Held::default();
    held.keep(event(NOW, "a"));
    now(held.write(&Broken(Unkept::Unknown), &MemoryHost::default(), NOW));
    assert_eq!(held.waiting(), (0, 1));
}

#[test]
fn one_write_runs_at_a_time_until_it_is_abandoned() {
    let held = Held::default();
    assert!(!held.begins(NOW), "nothing waits");
    held.keep(event(NOW, "a"));
    assert!(held.begins(NOW));
    assert!(!held.begins(NOW + 1_000));
    assert!(held.begins(NOW + ABANDONED_MS));
}

#[test]
fn events_either_side_of_midnight_are_written_to_their_own_days() {
    let held = Held::default();
    let midnight = store::start_of(day_of(NOW) + 1);
    held.keep(event(midnight - 1, "a"));
    held.keep(event(midnight, "a"));
    let store = InMemory::default();
    now(held.write(&store, &MemoryHost::default(), midnight + 5));
    let days = Question::Days { from: 0 };
    let Ok(Answer::Days(days)) = now(store.ask(&days)) else {
        panic!("no days");
    };
    assert_eq!(days.len(), 2);
}

#[test]
fn a_client_is_a_kind_and_never_which() {
    let kind = |agent: &str| {
        client(&Request {
            headers: vec![("user-agent".into(), agent.into())],
            ..Request::default()
        })
    };
    for (agent, expected) in [
        (
            "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile/15E148 Safari/604.1",
            "phone",
        ),
        (
            "Mozilla/5.0 (Linux; Android 16) Chrome/143.0 Mobile Safari/537.36",
            "phone",
        ),
        (
            "Mozilla/5.0 (Linux; Android 16) Chrome/143.0 Safari/537.36",
            "tablet",
        ),
        ("Mozilla/5.0 (iPad; CPU OS 19_0 like Mac OS X)", "tablet"),
        ("Mozilla/5.0 (X11; Linux x86_64) Firefox/147.0", "computer"),
        ("Mozilla/5.0 (compatible; Examplebot/2.1)", "crawler"),
        ("curl/8.7.1", "program"),
        ("", "program"),
    ] {
        assert_eq!(kind(agent), expected, "{agent}");
    }
}

#[test]
fn only_the_names_of_filled_fields_are_read() {
    let body = br#"{"name":"Zebedee","note":null,"address":{"street":"High Street"},"count":0}"#;
    assert_eq!(given(body), ["address", "count", "name"]);
    assert!(given(b"[1]").is_empty());
    assert!(given(b"\xff").is_empty());
}

#[test]
fn a_deployment_turns_them_off_and_says_how_long_events_are_kept() {
    let host = |name, value| Says(name, value);
    assert!(wanted(&MemoryHost::default()));
    assert!(!wanted(&host(VARIABLE, "false")));
    assert!(wanted(&host(VARIABLE, "true")));
    assert_eq!(event_days(&MemoryHost::default()), 1);
    for (said, days) in [("7", 7), ("400", MOST_EVENT_DAYS), ("0", 1), ("soon", 1)] {
        assert_eq!(event_days(&host(DAYS_VARIABLE, said)), days);
    }
}
