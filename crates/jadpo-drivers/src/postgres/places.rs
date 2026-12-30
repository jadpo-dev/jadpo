//! How many connections a store's transactions may have open, and which
//! work is given the next.
//!
//! A store opens at most [`MAX_OPEN`] for transactions and statements, and
//! work that needs one more waits for one to come back. Most work has one
//! open at a time. Some needs a second beside it: a snapshot of another
//! store, or a transaction that is kept whatever the action does next. The
//! runtime says the most one piece of work may have open at once, in all
//! its stores, and counts what it has ([`Holding`]).
//!
//! **Why work that needs two doesn't wait for itself.** A store gives a
//! connection only while it would have as many left as that work may still
//! ask for ([`Places::free_for`]): with two at once, the last is kept for
//! work that has one already. Take the waiting work with the most open, and
//! the last connection its store gave that is still out. The store has too
//! few left for that work, so it gave its last to work that had at least as
//! many open, which now has more. That work isn't waiting, then, since none
//! that waits has more: it ends, and gives its connections back.
//!
//! That holds over several stores, each with places of its own, because
//! what counts is everything the work has open and not only what it has
//! here. It rests on work giving back the last it was given first, before
//! it asks for another: an action's boundary does, and a debug build
//! refuses work that doesn't.
//!
//! Where the most is one, the rule asks for one free connection, which is
//! no rule at all.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Poll, Waker};

use jadpo_runtime::{Holding, StoreError};

/// The most connections a store has open at once, idle or in a
/// transaction; a transaction that would open one more waits for one to
/// end. Natively each worker thread has its stores, so a server opens at
/// most this many per worker.
pub const MAX_OPEN: usize = 10;

/// How long work that has a connection open waits for another. A route's
/// deadline comes first where there is one; this ends the wait of work
/// that has none, such as a delivery, which then runs again.
pub(super) const HOLDING_MS: u64 = 30_000;

/// The connections a store may open: a count, and who is waiting for one.
pub(super) struct Places {
    /// The most it has open.
    size: Cell<usize>,
    /// The most one piece of work has open at once, over all its stores.
    at_once: Cell<usize>,
    /// Whether whoever made the store said what `at_once` is.
    said: Cell<bool>,
    open: Cell<usize>,
    waiting: RefCell<Vec<Waker>>,
}

impl Default for Places {
    fn default() -> Places {
        Places {
            size: Cell::new(MAX_OPEN),
            at_once: Cell::new(1),
            said: Cell::new(false),
            open: Cell::new(0),
            waiting: RefCell::default(),
        }
    }
}

/// What work that asked for a connection has: an idle one is there to
/// take, or a place to open one.
pub(super) enum Got {
    Idle,
    New(Slot),
}

impl Places {
    /// Has `size` places, for work that has at most `at_once` open, which
    /// can't be more.
    pub(super) fn sized(&self, size: usize, at_once: usize) {
        self.size.set(size.max(at_once).max(1));
        self.at_once.set(at_once.max(1));
        self.said.set(true);
    }

    pub(super) fn at_once(&self) -> usize {
        self.at_once.get()
    }

    /// How many must be free before work that has `open` is given one: that
    /// one, and any it may still ask for.
    fn free_for(&self, open: usize) -> usize {
        self.at_once.get().saturating_sub(open).max(1)
    }

    /// An idle connection, of which there are `idle`, or a place for a new
    /// one, waiting until there is either and enough are left besides.
    pub(super) async fn next(self: &Rc<Places>, held: &Holding, idle: impl Fn() -> usize) -> Got {
        std::future::poll_fn(|cx| {
            let resting = idle();
            let unopened = self.size.get().saturating_sub(self.open.get());
            if resting + unopened < self.free_for(held.open()) {
                self.waiting.borrow_mut().push(cx.waker().clone());
                return Poll::Pending;
            }
            if resting > 0 {
                return Poll::Ready(Got::Idle);
            }
            self.open.set(self.open.get() + 1);
            Poll::Ready(Got::New(Slot {
                _place: Rc::new(Place(Rc::clone(self))),
            }))
        })
        .await
    }

    /// Refuses, in a debug build, work that breaks what the rule above
    /// rests on, and names where it asked ([`Holding::broken`]). A release
    /// build lets it wait, for [`HOLDING_MS`] at the most.
    pub(super) fn check(&self, held: &Holding) -> Result<(), StoreError> {
        match held.broken(self.at_once.get()) {
            Some(said) if self.said.get() => Err(StoreError::Fault(said)),
            _ => Ok(()),
        }
    }

    /// Wakes every transaction waiting for a connection, now that one has
    /// gone idle or closed: the first to look takes it, and the rest wait
    /// again. Waking them all means one that gave up waiting (its request
    /// ran out of time) never holds the others back.
    pub(super) fn wake(&self) {
        let waiting: Vec<Waker> = self.waiting.borrow_mut().drain(..).collect();
        for next in waiting {
            next.wake();
        }
    }
}

/// One open connection's place, given back when the last of its clones is
/// dropped: its connection's, or that of a statement it left running until
/// the server is asked to stop it.
#[derive(Clone)]
pub(super) struct Slot {
    _place: Rc<Place>,
}

struct Place(Rc<Places>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.open.set(self.0.open.get().saturating_sub(1));
        self.0.wake();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::Context;

    use jadpo_runtime::MemoryHost;

    use super::*;

    /// A store's places and how many of its connections are idle.
    #[derive(Default)]
    struct Store {
        places: Rc<Places>,
        idle: RefCell<Vec<Slot>>,
    }

    impl Store {
        fn sized(size: usize, at_once: usize) -> Store {
            let store = Store::default();
            store.places.sized(size, at_once);
            store
        }

        async fn take(&self, held: &Holding) -> Slot {
            match self.places.next(held, || self.idle.borrow().len()).await {
                Got::Idle => self.idle.borrow_mut().pop().expect("an idle one"),
                Got::New(slot) => slot,
            }
        }

        fn give_back(&self, slot: Slot) {
            self.idle.borrow_mut().push(slot);
            self.places.wake();
        }
    }

    /// Lets every other piece of work go on once.
    async fn pause() {
        let mut paused = false;
        std::future::poll_fn(|_| {
            if std::mem::replace(&mut paused, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    /// Runs `works` in turn until none can go on: how many finished.
    fn finished(works: Vec<Pin<Box<dyn Future<Output = ()> + '_>>>) -> usize {
        let mut waiting = works;
        let all = waiting.len();
        for _ in 0..10_000 {
            let mut cx = Context::from_waker(Waker::noop());
            waiting.retain_mut(|work| work.as_mut().poll(&mut cx).is_pending());
        }
        all - waiting.len()
    }

    /// Twenty-four pieces of work, each of which has a connection open in
    /// `each` places at once, over `stores` stores of `size`, starting with
    /// another store than the one before: how many finish.
    fn holding(size: usize, stores: usize, each: usize, said: usize) -> usize {
        let stores: Vec<Store> = (0..stores).map(|_| Store::sized(size, said)).collect();
        let stores = &stores;
        finished(
            (0..24)
                .map(|work| {
                    Box::pin(async move {
                        let held = Holding::of(&MemoryHost::new());
                        let mut open = Vec::new();
                        for more in 0..each {
                            let store = &stores[(work + more) % stores.len()];
                            open.push((store, store.take(&held).await, held.one()));
                            pause().await;
                        }
                        while let Some((store, slot, one)) = open.pop() {
                            drop(one);
                            store.give_back(slot);
                            pause().await;
                        }
                    }) as Pin<Box<dyn Future<Output = ()>>>
                })
                .collect(),
        )
    }

    /// Work that needs a second connection beside its first finishes,
    /// however many pieces of it there are: in one store, and over several
    /// that each have places of their own. Told that it needs one, a store
    /// gives them all to work that then needs another.
    #[test]
    fn work_that_needs_several_connections_all_finishes() {
        for (size, stores, each) in [
            (10, 1, 2),
            (2, 1, 2),
            (10, 2, 2),
            (2, 2, 2),
            (3, 3, 3),
            (4, 2, 4),
            (10, 3, 4),
        ] {
            assert_eq!(
                holding(size, stores, each, each),
                24,
                "{size} in each of {stores} stores, {each} at once"
            );
        }
        assert_eq!(holding(10, 1, 2, 1), 0);
        assert!(holding(10, 2, 2, 1) < 24);
    }

    /// Work that has one at a time is given every place, with none kept
    /// back.
    #[test]
    fn work_with_one_connection_has_every_place() {
        let store = Store::default();
        let held = Holding::default();
        let mut open = Vec::new();
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..MAX_OPEN {
            let Poll::Ready(slot) = std::pin::pin!(store.take(&held)).poll(&mut cx) else {
                panic!("a place");
            };
            open.push(slot);
        }
        assert!(std::pin::pin!(store.take(&held)).poll(&mut cx).is_pending());
        store.give_back(open.pop().expect("one"));
        assert!(std::pin::pin!(store.take(&held)).poll(&mut cx).is_ready());
    }

    /// With two at once, the last place is kept for work that has one.
    #[test]
    fn the_last_place_is_kept_for_work_that_has_one() {
        let store = Store::sized(3, 2);
        let (first, second) = (
            Holding::of(&MemoryHost::new()),
            Holding::of(&MemoryHost::new()),
        );
        let mut cx = Context::from_waker(Waker::noop());
        let mut open = Vec::new();
        for _ in 0..2 {
            let Poll::Ready(slot) = std::pin::pin!(store.take(&second)).poll(&mut cx) else {
                panic!("a place");
            };
            open.push(slot);
        }
        assert!(
            std::pin::pin!(store.take(&second))
                .poll(&mut cx)
                .is_pending()
        );
        let _one = first.one();
        assert!(std::pin::pin!(store.take(&first)).poll(&mut cx).is_ready());
    }

    /// Work that kept a later connection when it gave an earlier one back is
    /// refused where it next asks, in a debug build: over two stores filled
    /// from both sides, such work would wait for itself.
    #[test]
    fn work_that_gives_back_out_of_order_is_refused_where_it_next_asks() {
        let store = Store::sized(3, 2);
        let held = Holding::of(&MemoryHost::new()).here();
        let (first, second) = (held.one(), held.one());
        drop(second);
        assert_eq!(store.places.check(&held), Ok(()));
        let second = held.one();
        drop(first);
        let Err(StoreError::Fault(said)) = store.places.check(&held) else {
            panic!("a fault");
        };
        assert!(said.contains("places.rs"), "{said}");
        drop(second);
        assert_eq!(store.places.check(&held), Ok(()));
    }

    /// Whether work can come to wait for itself, in every state that any
    /// number of pieces of work can bring `stores` stores of `size` to. A
    /// piece of work is the stores it has a connection in, oldest first; it
    /// may ask any store for its next, and gives back its last, or any of
    /// them where not `in_order`.
    fn can_wait_for_itself(stores: usize, size: usize, at_once: usize, in_order: bool) -> bool {
        type State = Vec<Vec<usize>>;
        let places = Places::default();
        places.sized(size, at_once);
        let mut seen = BTreeSet::from([State::new()]);
        let mut next = vec![State::new()];
        while let Some(state) = next.pop() {
            let free = |store: usize| {
                size - state
                    .iter()
                    .flatten()
                    .filter(|held| **held == store)
                    .count()
            };
            let gives = |store: usize, open: usize| free(store) >= places.free_for(open);
            // None has all it may ask for, and each can want one that its
            // store won't give.
            if !state.is_empty()
                && state.iter().all(|work| {
                    work.len() < at_once && (0..stores).any(|store| !gives(store, work.len()))
                })
            {
                return true;
            }
            let mut after = Vec::new();
            for store in (0..stores).filter(|store| gives(*store, 0)) {
                after.push([state.clone(), vec![vec![store]]].concat());
            }
            for (at, work) in state.iter().enumerate() {
                let mut becomes = |work: Vec<usize>| {
                    let mut state = state.clone();
                    state[at] = work;
                    state.retain(|work| !work.is_empty());
                    after.push(state);
                };
                if work.len() < at_once {
                    for store in (0..stores).filter(|store| gives(*store, work.len())) {
                        becomes([work.clone(), vec![store]].concat());
                    }
                }
                let last = work.len() - 1;
                for back in if in_order { last..=last } else { 0..=last } {
                    let mut left = work.clone();
                    left.remove(back);
                    becomes(left);
                }
            }
            for mut state in after {
                state.sort();
                if seen.insert(state.clone()) {
                    next.push(state);
                }
            }
        }
        false
    }

    /// What the rule relies on: work that gives back the last connection it
    /// was given first never waits for itself, in any state of these small
    /// stores. Work that gives them back in another order can, as soon as
    /// there are two stores.
    #[test]
    fn giving_connections_back_in_order_is_what_the_rule_relies_on() {
        for (size, at_once) in [(2, 2), (3, 2), (4, 2), (3, 3), (4, 3)] {
            let said = format!("stores of {size}, {at_once} at once");
            assert!(!can_wait_for_itself(1, size, at_once, true), "one: {said}");
            assert!(!can_wait_for_itself(2, size, at_once, true), "two: {said}");
            assert!(can_wait_for_itself(2, size, at_once, false), "two: {said}");
        }
    }

    /// Work that begins with a read in either of two stores, then has a
    /// connection in the first beside it, and wants a second one there. Work
    /// that gives the read's back early, before the one it was given after
    /// it, fills the first store and waits for itself: every piece has one
    /// there and none is left. Work that gives them back in order finishes.
    #[test]
    fn two_stores_filled_from_both_sides_need_connections_back_in_order() {
        let works = |in_order: bool| {
            let stores = [Store::sized(4, 2), Store::sized(4, 2)];
            let [first, second] = &stores;
            finished(
                (0..16)
                    .map(|work| {
                        Box::pin(async move {
                            let held = Holding::of(&MemoryHost::new());
                            if work % 2 == 0 {
                                // One in the first store, and one more
                                // there once the others have theirs.
                                let own = (first.take(&held).await, held.one());
                                for _ in 0..200 {
                                    pause().await;
                                }
                                let more = (first.take(&held).await, held.one());
                                drop(more.1);
                                first.give_back(more.0);
                                drop(own.1);
                                first.give_back(own.0);
                                return;
                            }
                            let read = (second.take(&held).await, held.one());
                            pause().await;
                            let own = (first.take(&held).await, held.one());
                            if in_order {
                                drop(own.1);
                                first.give_back(own.0);
                                drop(read.1);
                                second.give_back(read.0);
                                return;
                            }
                            drop(read.1);
                            second.give_back(read.0);
                            for _ in 0..200 {
                                pause().await;
                            }
                            let more = (first.take(&held).await, held.one());
                            drop(more.1);
                            first.give_back(more.0);
                            drop(own.1);
                            first.give_back(own.0);
                        }) as Pin<Box<dyn Future<Output = ()>>>
                    })
                    .collect(),
            )
        };
        assert_eq!(works(true), 16);
        assert!(works(false) < 16);
    }

    /// Work that has more open than was said is refused where it asks, in
    /// a debug build.
    #[test]
    fn work_with_more_open_than_was_said_is_refused_where_it_asks() {
        let store = Store::sized(3, 1);
        let held = Holding::of(&MemoryHost::new()).here();
        assert_eq!(store.places.check(&held), Ok(()));
        let _one = held.one();
        let Err(StoreError::Fault(said)) = store.places.check(&held) else {
            panic!("a fault");
        };
        assert!(said.contains("places.rs"), "{said}");
        // Nobody said what a tool's store is for.
        assert_eq!(Store::default().places.check(&held), Ok(()));
    }
}
