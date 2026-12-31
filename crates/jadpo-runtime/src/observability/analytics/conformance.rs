//! What every [`Store`] must do, held against each one there is: in memory,
//! PostgreSQL and D1 (chunk AN1).

use std::collections::BTreeMap;
use std::rc::Rc;

use super::store::{Counted, Kept, MET, VISIT, start_of};
use super::{
    Answer, Batch, Browser, Change, DAY_MS, Day, EXPERIMENT, Event, FINISHED, GOAL, HOUR_MS, PAGE,
    PLACES, Period, Question, ROUTE, STEP, Split, Store, Total, code, day_of,
};

/// 2026-11-30T09:12:44Z.
const NOW: i64 = 1_796_029_964_000;

/// Event number `n`, at `at`, of the browser `who`.
fn event(n: u32, at: i64, kind: &'static str, name: &str, who: Option<&str>) -> Event {
    let mut id = [7u8; 16];
    id[12..].copy_from_slice(&n.to_be_bytes());
    Event {
        id,
        at,
        kind,
        name: name.to_string(),
        step: String::new(),
        status: 200,
        code: String::new(),
        ms: 50 * n,
        client: "phone",
        signed_in: n % 2 == 1,
        flags: "basket=true".into(),
        filled: "city,name".into(),
        visitor: who.map(|who| Rc::new(Browser::new(who, "Mozilla/5.0"))),
    }
}

async fn events(store: &dyn Store, code: Option<&str>) -> Vec<Kept> {
    let question = Question::Latest {
        code: code.map(str::to_string),
        most: 10,
    };
    match store.ask(&question).await.expect("the latest") {
        Answer::Events(events) => events,
        other => panic!("{other:?}"),
    }
}

async fn totals(store: &dyn Store, question: &Question) -> BTreeMap<(Option<i64>, Counted), i64> {
    match store.ask(question).await.expect("totals") {
        Answer::Totals(totals) => totals
            .into_iter()
            .map(|Total { start, of, sum }| ((start, of), sum.count))
            .collect(),
        other => panic!("{other:?}"),
    }
}

fn of(kind: &str, name: &str, step: &str, code: &str) -> Counted {
    Counted {
        kind: kind.into(),
        name: name.into(),
        step: step.into(),
        code: code.into(),
        ..Counted::default()
    }
}

/// Holds `store`, which has nothing in it, to all of it.
pub async fn holds(store: &dyn Store) {
    let today = day_of(NOW);
    let open = async |day, key: &str| store.open(day, Some(key.into())).await.expect("a day");
    let first = open(today, "one").await;
    assert_eq!(
        first,
        Day {
            key: Some("one".into()),
            share: PLACES
        }
    );
    // Whichever instance made the day, both count with its key.
    assert_eq!(open(today, "two").await, first);

    // Two instances' batches, in one hour and the next.
    let next_hour = NOW + HOUR_MS;
    let refused = |n, at, who| Event {
        status: 409,
        code: "limit_reached".into(),
        ..event(n, at, ROUTE, "POST /orders", who)
    };
    let step = |n, step: &str, who| Event {
        step: step.into(),
        ..event(n, NOW, STEP, "Checkout", who)
    };
    let here = [
        event(1, NOW, ROUTE, "POST /orders", Some("a")),
        refused(2, NOW, Some("b")),
        step(3, "address", Some("a")),
        step(4, "address", Some("b")),
        step(5, FINISHED, Some("a")),
    ];
    let there = [
        refused(21, next_hour, Some("b")),
        event(22, next_hour, ROUTE, "POST /orders", None),
        event(23, next_hour, PAGE, "Checkout", None),
    ];
    let kept = store
        .add(&Batch::of(today, &first, &here, "r1", 0))
        .await
        .expect("kept");
    assert_eq!(kept, 5);
    let batch = Batch::of(today, &first, &there, "r2", 3);
    assert_eq!(store.add(&batch).await.expect("kept"), 8);

    // One visit reads as one list, in order, with whose it was gone.
    let a = code("one", &Browser::new("a", "Mozilla/5.0"));
    let b = code("one", &Browser::new("b", "Mozilla/5.0"));
    let latest = events(store, None).await;
    let of_visit = |visit: &str| -> Vec<(String, String)> {
        let of = latest.iter().filter(|held| held.visit == visit);
        of.map(|held| (held.of.name.clone(), held.of.step.clone()))
            .collect()
    };
    let pair = |name: &str, step: &str| (name.to_string(), step.to_string());
    assert_eq!(
        of_visit(&a),
        [
            pair("POST /orders", ""),
            pair("Checkout", "address"),
            pair("Checkout", FINISHED)
        ]
    );
    assert_eq!(latest.len(), 6);
    let met = events(store, Some("limit_reached")).await;
    assert!(
        met.len() == 3 && met.iter().all(|held| held.visit == b),
        "{met:?}"
    );
    assert_eq!(met, batch_events(&latest, &b));
    assert!(events(store, Some("nothing")).await.is_empty());

    // The totals are what the events come to, however they are asked for.
    let ask = |period, split, each| Question::Totals {
        period,
        from: start_of(today),
        to: start_of(today + 1),
        split,
        each,
    };
    let day = totals(store, &ask(Period::Day, Split::None, false)).await;
    let status = |of: Counted, status| Counted { status, ..of };
    let orders = of(ROUTE, "POST /orders", "", "");
    let limited = of(ROUTE, "POST /orders", "", "limit_reached");
    assert_eq!(day[&(None, status(orders.clone(), 200))], 2);
    assert_eq!(day[&(None, status(limited.clone(), 409))], 2);
    assert_eq!(
        day[&(None, status(of(STEP, "Checkout", "address", ""), 200))],
        2
    );
    assert_eq!(day.values().sum::<i64>(), 8);
    let hour = NOW.div_euclid(HOUR_MS) * HOUR_MS;
    let hours = totals(store, &ask(Period::Hour, Split::Release, true)).await;
    let in_release = |release: &str| Counted {
        release: release.into(),
        ..status(limited.clone(), 409)
    };
    assert_eq!(hours[&(Some(hour), in_release("r1"))], 1);
    assert_eq!(hours[&(Some(hour + HOUR_MS), in_release("r2"))], 1);
    assert_eq!(hours.values().sum::<i64>(), 8);
    let clients = totals(store, &ask(Period::Hour, Split::Client, false)).await;
    assert!(clients.keys().all(|(_, of)| of.client == "phone"));
    let Answer::Totals(timed) = store
        .ask(&ask(Period::Day, Split::None, false))
        .await
        .expect("timings")
    else {
        panic!("no totals");
    };
    // Events 1 and 22 took 50 ms and 1.1 s.
    let sum = timed
        .iter()
        .find(|total| total.of == status(orders.clone(), 200))
        .expect("the orders")
        .sum;
    assert_eq!((sum.ms, sum.under), (1150, [1, 1, 1, 2]));

    // Visits are counted once each, whatever they did how often.
    let now_visits = Question::VisitsNow {
        day: today,
        split: Split::None,
    };
    let visits = BTreeMap::from([
        ((None, of(VISIT, "", "", "")), 2),
        ((None, orders.clone()), 2),
        ((None, limited.clone()), 1),
        ((None, of(STEP, "Checkout", "address", "")), 2),
        ((None, of(STEP, "Checkout", FINISHED, "")), 1),
    ]);
    assert_eq!(totals(store, &now_visits).await, visits);
    // Counting them for good, again and again, comes to the same.
    for _ in 0..2 {
        let cleared = store.clear(NOW + 2 * HOUR_MS, 1).await.expect("cleared");
        assert!(cleared.done && cleared.events == 0, "{cleared:?}");
        let kept = totals(store, &ask(Period::Visits, Split::None, false)).await;
        assert_eq!(kept, visits);
    }
    // One that met two releases is one of each, and still one visit.
    for split in [Split::Release, Split::Client] {
        let now = Question::VisitsNow { day: today, split };
        let kept = totals(store, &ask(Period::Visits, split, false)).await;
        assert_eq!(kept, totals(store, &now).await);
    }

    // A share of whole visits is kept, and stands for all of them.
    let share = latest
        .iter()
        .map(|event| event.place)
        .max()
        .expect("a place");
    let left = latest.iter().filter(|event| event.place < share);
    let left = left.map(|event| event.visit.clone()).collect::<Vec<_>>();
    store.thin(today, PLACES, share).await.expect("thinned");
    // Another instance that also saw too many changes nothing more.
    store.thin(today, PLACES, 1).await.expect("thinned already");
    let latest = events(store, None).await;
    let visits = latest.iter().map(|event| event.visit.clone());
    assert_eq!(visits.collect::<Vec<_>>(), left);
    assert_eq!(open(today, "three").await.share, share);
    assert_eq!(
        totals(store, &ask(Period::Day, Split::None, false)).await,
        day
    );

    // The next day has a key of its own, and the last one's is gone.
    let tomorrow = open(today + 1, "four").await;
    assert_eq!(tomorrow.key.as_deref(), Some("four"));
    let days = async |from| match store.ask(&Question::Days { from }).await {
        Ok(Answer::Days(days)) => days,
        other => panic!("{other:?}"),
    };
    let read: Vec<(i32, bool, i64)> = days(today)
        .await
        .iter()
        .map(|day| (day.day, day.keyed, day.dropped))
        .collect();
    assert_eq!(read, [(today, false, 3), (today + 1, true, 0)]);
    let late = store.open(today, None).await.expect("yesterday");
    assert_eq!(late.key, None);

    // Events go once the next day is over, and leave the totals.
    let later = start_of(today + 1) + 2 * HOUR_MS;
    let kept = store.clear(later, 1).await.expect("cleared");
    assert_eq!(kept.events, 0);
    let later = start_of(today + 2) + HOUR_MS;
    let cleared = store.clear(later, 1).await.expect("cleared");
    assert_eq!(
        cleared.events,
        latest.len() as u64 + unvisited(&there, share)
    );
    assert!(events(store, None).await.is_empty());
    assert!(days(today).await.iter().all(|day| !day.keyed));
    assert_eq!(days(today).await[1].cleared_at, Some(later));
    assert_eq!(
        totals(store, &ask(Period::Day, Split::None, false)).await,
        day
    );
    // The hours go after 90 days, and the days after three years.
    store.clear(NOW + 91 * DAY_MS, 1).await.expect("cleared");
    let hours = totals(store, &ask(Period::Hour, Split::None, false)).await;
    assert!(hours.is_empty(), "{hours:?}");
    assert_eq!(
        totals(store, &ask(Period::Day, Split::None, false)).await,
        day
    );
    store
        .clear(NOW + 4 * 366 * DAY_MS, 1)
        .await
        .expect("cleared");
    assert!(days(0).await.is_empty());
    let gone = totals(store, &ask(Period::Day, Split::None, false)).await;
    assert!(gone.is_empty(), "{gone:?}");

    // A change is said once.
    let change = Change {
        number: "refused route POST /orders".into(),
        at: NOW,
        detail: "{\"count\":41}".into(),
    };
    assert!(store.say(&change).await.expect("said"));
    assert!(!store.say(&change).await.expect("said already"));
    let asked = store.ask(&Question::Changes { from: NOW }).await;
    assert_eq!(asked.expect("changes"), Answer::Changes(vec![change]));
    let asked = store.ask(&Question::Changes { from: NOW + 1 }).await;
    assert_eq!(asked.expect("changes"), Answer::Changes(Vec::new()));

    tries_versions(store).await;
}

/// What each version of an experiment came to: a visit is counted once, and
/// its goal only when it was met with or after a version.
async fn tries_versions(store: &dyn Store) {
    let now = NOW + 5 * 366 * DAY_MS;
    let today = day_of(now);
    let day = store.open(today, Some("five".into())).await.expect("a day");
    let given = |n, at, version: &str, who| Event {
        step: version.into(),
        ..event(n, now + at, EXPERIMENT, "layout", Some(who))
    };
    let goal = |n, at, who| event(n, now + at, GOAL, "layout", who);
    let events = [
        given(1, 0, "wide", "a"),
        given(2, 5, "wide", "a"),
        goal(3, 6, Some("a")),
        goal(4, 7, Some("a")),
        // With the version, in one request.
        given(5, 0, "narrow", "b"),
        goal(6, 0, Some("b")),
        // Before it, another experiment's, and nobody's.
        goal(7, 0, Some("c")),
        given(8, 1, "wide", "c"),
        given(9, 0, "narrow", "d"),
        event(10, now + 1, GOAL, "price", Some("d")),
        goal(11, 9, None),
    ];
    let batch = Batch::of(today, &day, &events, "r1", 0);
    store.add(&batch).await.expect("kept");
    let of = |kind: &str, step: &str| (Some(start_of(today)), of(kind, "layout", step, ""));
    let tried = BTreeMap::from([
        (of(EXPERIMENT, "narrow"), 2),
        (of(EXPERIMENT, "wide"), 2),
        (of(MET, "narrow"), 1),
        (of(MET, "wide"), 1),
    ]);
    let asked = |from: i32, to: i32| Question::Tried {
        from: start_of(from),
        to: start_of(to),
    };
    for _ in 0..2 {
        store.clear(now + HOUR_MS, 1).await.expect("cleared");
        assert_eq!(totals(store, &asked(today, today + 1)).await, tried);
    }
    assert!(totals(store, &asked(today + 1, today + 9)).await.is_empty());
}

fn batch_events(of: &[Kept], visit: &str) -> Vec<Kept> {
    let of = of.iter().filter(|held| held.visit == visit);
    of.cloned().collect()
}

/// How many of `events` that are nobody's visit a share of `share` keeps.
fn unvisited(events: &[Event], share: i32) -> u64 {
    let of = events.iter().filter(|event| event.visitor.is_none());
    of.filter(|event| super::place("", &event.id) < share)
        .count() as u64
}
