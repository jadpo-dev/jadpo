//! How many connections a worker's PostgreSQL stores may have open.
//!
//! A native server opens at most a set number in all, which it divides
//! between its workers before they start (chunk 9.8). Each worker's part is
//! a [`Share`], which its stores draw on together: PostgreSQL's
//! `max_connections` is a whole server's, and nothing tells Jadpo whether
//! two addresses reach the same one. A worker is one thread, so a share
//! needs no lock and waits on no other worker. A store made without one,
//! as on Workers, has [`MAX_OPEN`] connections of its own.
//!
//! **Why work that needs two doesn't wait for itself.** Most work has one
//! connection open at a time. Some needs a second beside it: a snapshot of
//! another store, or a transaction that is kept whatever the action does
//! next. The runtime says the most one piece of work may have open at once,
//! in all its stores, and counts what it has ([`Holding`]). A connection is
//! given only while as many would be left as that work may still ask for
//! ([`Share::free_for`]): with two at once, the last is kept for work that
//! has one already. Take the waiting work with the most open, and the last
//! connection given that is still out. Too few are left for that work, so
//! the last went to work that had at least as many open, which now has
//! more. That work isn't waiting, then, since none that waits has more: it
//! ends, and gives its connections back.
//!
//! That holds over several shares too, because what counts is everything
//! the work has open and not only what it has here. It rests on work giving
//! back the last it was given first, before it asks for another: an
//! action's boundary does, and a debug build refuses work that doesn't.
//! Where the most is one, the rule asks for one free connection, which is
//! no rule at all.
//!
//! **Taking another store's place.** When the share is all open and some
//! other store has an idle connection, that one is closed for the store
//! that needs a place. Two busy stores would close each other's in turn,
//! each time paying for a new connection, so a place moves only from a
//! store that still has as many as the one it goes to, or once its
//! connection has been idle for [`SPARE_AFTER`]. Work that has a connection
//! already doesn't wait for either: it is keeping others waiting.
//!
//! **Opening a few at a time.** The system PostgreSQL runs on queues new
//! connections until PostgreSQL accepts them, and resets or drops those
//! that come while the queue is full (chunk 9.9). A worker in a server's
//! total opens only a few at once ([`Share::opening_at_once`]), and other
//! work waits for one of those, or for a connection to go idle. Two kinds
//! don't wait: work that has a connection already, which keeps others
//! waiting, and a store that is opening none, so that a database that
//! doesn't answer never holds up another. An opening always ends, within
//! its address's `connect_timeout`, so nothing waits on it for good.
//!
//! **Keeping them.** A store keeps every connection it is given back, since
//! the share already says how many there can be: closing one that the next
//! work opens again costs a round trip or more and, on the server's side of
//! the network, a port for as long as the system holds it. In a server's
//! total, one that nothing has used for [`IDLE_FOR`] is closed, but never a
//! store's last: opening one to a distant database takes several round
//! trips, which the first request after a quiet spell would wait for.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::task::Waker;
use std::time::Duration;

use jadpo_runtime::{Holding, StoreError};

/// The most connections a store has open at once to begin transactions on,
/// idle or in one, unless its server was given a total; a transaction that
/// would open one more waits for one to end.
pub const MAX_OPEN: usize = 10;

/// How long work that has a connection open waits for another. A route's
/// deadline comes first where there is one; this ends the wait of work
/// that has none, such as a delivery, which then runs again.
pub(super) const HOLDING_MS: u64 = 30_000;

/// How long a store's connection is idle before any other may have its
/// place.
pub(super) const SPARE_AFTER: Duration = Duration::from_secs(1);

/// How long a connection of a server's total may be idle before it is
/// closed, all but its store's last, so that a quiet server gives them
/// back. Long enough that a load that comes and goes doesn't open them
/// again each time.
pub(super) const IDLE_FOR: Duration = Duration::from_secs(5 * 60);

/// The connections one worker's stores may have open.
#[derive(Clone)]
pub struct Share(Rc<Shared>);

struct Shared {
    /// The most its stores have open at once between them for
    /// transactions and statements.
    limit: Cell<usize>,
    /// The most one store has open to begin with, before any work that
    /// holds a connection needs another.
    each: Cell<usize>,
    /// The most one piece of work has open at once, over its stores.
    at_once: Cell<usize>,
    /// Whether whoever made it said what `at_once` is.
    said: Cell<bool>,
    /// Whether it is part of a server's total rather than one store's own.
    of_total: bool,
    open: Cell<usize>,
    /// The most its stores open at the same moment.
    opening_limit: Cell<usize>,
    /// Those that PostgreSQL may not have accepted yet.
    opening: Cell<usize>,
    /// Those of `open` whose sockets are closing.
    closing: Cell<usize>,
    waiting: RefCell<Vec<Waker>>,
    /// The connections kept for as long as the worker runs: one that
    /// listens, one that holds a lock. They are counted apart, so that they
    /// take nothing from `limit`.
    standing_limit: usize,
    standing: Cell<usize>,
    stores: RefCell<Vec<Weak<dyn Store>>>,
}

impl fmt::Debug for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionShare")
            .field("limit", &self.0.limit.get())
            .field("each", &self.0.each.get())
            .field("open", &self.0.open.get())
            .field("standing_limit", &self.0.standing_limit)
            .field("standing", &self.0.standing.get())
            .finish_non_exhaustive()
    }
}

/// A store that draws on a [`Share`].
pub(super) trait Store {
    /// How many connections it has open.
    fn open(&self) -> usize;
    /// How many it is opening that PostgreSQL may not have accepted yet.
    fn opening(&self) -> usize;
    /// How many of them are idle.
    fn idle(&self) -> usize;
    /// How long the one idle longest has been.
    fn longest_idle(&self) -> Option<Duration>;
    /// Closes that one.
    fn close_longest_idle(&self);
}

/// What a store that asked for a connection does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// Takes one of its own that is idle.
    Idle,
    /// Opens one.
    Open,
    /// Waits to be woken, and asks again after the time given, if any.
    Wait(Option<Duration>),
}

impl Share {
    /// A worker's part of its server's total: `limit` connections between
    /// its stores, no more than `each` to one of them to begin with, and
    /// `standing` more that stay open while it runs. One piece of work has
    /// at most `at_once` of the `limit` open, which can't be fewer.
    pub fn new(limit: usize, each: usize, at_once: usize, standing: usize) -> Share {
        Share::of(limit, each, at_once, standing, true)
    }

    /// The same, opening at most `few` at the same moment, and at least
    /// one.
    pub fn opening_at_once(self, few: usize) -> Share {
        self.0.opening_limit.set(few.max(1));
        self
    }

    /// One store's own, where no server's total is shared.
    pub(super) fn own() -> Share {
        Share::of(MAX_OPEN, MAX_OPEN, 1, usize::MAX, false)
    }

    fn of(
        limit: usize,
        each: usize,
        at_once: usize,
        standing_limit: usize,
        of_total: bool,
    ) -> Share {
        Share(Rc::new(Shared {
            limit: Cell::new(limit.max(at_once).max(1)),
            each: Cell::new(each.max(1)),
            at_once: Cell::new(at_once.max(1)),
            said: Cell::new(of_total),
            of_total,
            open: Cell::new(0),
            opening_limit: Cell::new(usize::MAX),
            opening: Cell::new(0),
            closing: Cell::new(0),
            waiting: RefCell::default(),
            standing_limit,
            standing: Cell::new(0),
            stores: RefCell::default(),
        }))
    }

    /// Has `size` connections, for work that has at most `at_once` open,
    /// which can't be more.
    pub(super) fn sized(&self, size: usize, at_once: usize) {
        let size = size.max(at_once).max(1);
        self.0.limit.set(size);
        self.0.each.set(size);
        self.0.at_once.set(at_once.max(1));
        self.0.said.set(true);
    }

    /// The most connections it was told one piece of work has open.
    pub fn at_once(&self) -> usize {
        self.0.at_once.get()
    }

    /// How many must be free before work that has `open` is given one: that
    /// one, and any it may still ask for.
    fn free_for(&self, open: usize) -> usize {
        self.0.at_once.get().saturating_sub(open).max(1)
    }

    /// Refuses, in a debug build, work that breaks what the rule above
    /// rests on, and names where it asked ([`Holding::broken`]). A release
    /// build lets it wait, for [`HOLDING_MS`] at the most.
    pub(super) fn check(&self, held: &Holding) -> Result<(), StoreError> {
        match held.broken(self.at_once()) {
            Some(said) if self.0.said.get() => Err(StoreError::Fault(said)),
            _ => Ok(()),
        }
    }

    /// Counts `store` among those that draw on it.
    pub(super) fn join(&self, store: Weak<dyn Store>) {
        self.0.stores.borrow_mut().push(store);
    }

    /// Whether it is part of a server's total, so that a connection's place
    /// is given back only once its socket has closed.
    pub(super) fn of_total(&self) -> bool {
        self.0.of_total
    }

    /// What `store` does next for a transaction or a statement of work
    /// that has `held` connections already.
    pub(super) fn turn(&self, store: &dyn Store, held: usize) -> Turn {
        let shared = &*self.0;
        let idle = store.idle();
        // Work that holds none may wait for as long as it takes; work that
        // holds one already isn't kept from ending by this store's part.
        if held == 0 && idle == 0 && store.open() >= shared.each.get() {
            return Turn::Wait(None);
        }
        let free = (shared.limit.get() + self.idle()).saturating_sub(shared.open.get());
        if free < self.free_for(held) {
            return Turn::Wait(None);
        }
        if idle > 0 {
            return Turn::Idle;
        }
        if shared.open.get() < shared.limit.get() {
            // Whoever is opening one wakes the rest once it is accepted.
            let queued = shared.opening.get() >= shared.opening_limit.get();
            if queued && held == 0 && store.opening() > 0 {
                return Turn::Wait(None);
            }
            return Turn::Open;
        }
        // Every place is open and another store has an idle one.
        if shared.closing.get() > 0 {
            return Turn::Wait(None);
        }
        let mut soonest = None;
        for other in self.stores().iter().filter(|other| other.idle() > 0) {
            let idle_for = other.longest_idle().unwrap_or_default();
            if held > 0 || idle_for >= SPARE_AFTER || other.open() >= store.open() + 2 {
                // Its place comes back once its socket has closed, which
                // wakes whoever waits.
                other.close_longest_idle();
                return Turn::Wait(None);
            }
            let left = SPARE_AFTER.saturating_sub(idle_for);
            soonest = Some(soonest.map_or(left, |soonest: Duration| soonest.min(left)));
        }
        Turn::Wait(soonest)
    }

    /// How many connections its stores have idle between them. Every
    /// request asks, so it makes no list of them.
    fn idle(&self) -> usize {
        let stores = self.0.stores.borrow();
        let stores = stores.iter().filter_map(Weak::upgrade);
        stores.map(|store| store.idle()).sum()
    }

    /// Its stores, listed so that one can close a connection, which may
    /// come back to this share.
    fn stores(&self) -> Vec<Rc<dyn Store>> {
        self.0
            .stores
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Has `waker` woken when a connection goes idle or closes.
    pub(super) fn wait(&self, waker: &Waker) {
        self.0.waiting.borrow_mut().push(waker.clone());
    }

    /// Wakes every transaction waiting for a connection, now that one has
    /// gone idle or closed: the first to look takes it, and the rest wait
    /// again. Waking them all means one that gave up waiting (its request
    /// ran out of time) never holds the others back.
    pub(super) fn wake(&self) {
        let waiting: Vec<Waker> = self.0.waiting.borrow_mut().drain(..).collect();
        for next in waiting {
            next.wake();
        }
    }

    /// A place for a connection of the store that has `open`, once
    /// [`Share::turn`] said to open one.
    pub(super) fn place(&self, open: &Rc<Cell<usize>>) -> Slot {
        self.0.open.set(self.0.open.get() + 1);
        open.set(open.get() + 1);
        self.slot(Some(Rc::clone(open)))
    }

    /// Counts a connection as opening until PostgreSQL has accepted it, for
    /// the store that is opening `store` of them.
    pub(super) fn begin_opening(&self, store: &Rc<Cell<usize>>) -> Opening {
        self.0.opening.set(self.0.opening.get() + 1);
        store.set(store.get() + 1);
        Opening {
            share: self.clone(),
            store: Rc::clone(store),
            accepted: Cell::new(false),
        }
    }

    /// A place for a connection that stays open while the worker runs, or
    /// `None` while each is taken.
    pub(super) fn stand(&self) -> Option<Slot> {
        if self.0.standing.get() >= self.0.standing_limit {
            return None;
        }
        self.0.standing.set(self.0.standing.get() + 1);
        Some(self.slot(None))
    }

    fn slot(&self, store: Option<Rc<Cell<usize>>>) -> Slot {
        Slot(Rc::new(Place {
            share: self.clone(),
            store,
            closing: Cell::new(false),
        }))
    }
}

/// A connection being opened, counted until PostgreSQL has accepted it or
/// this is dropped.
pub(super) struct Opening {
    share: Share,
    /// Its store's count of those it is opening.
    store: Rc<Cell<usize>>,
    accepted: Cell<bool>,
}

impl Opening {
    /// PostgreSQL has answered on it, so it is in no queue.
    pub(super) fn accepted(&self) {
        if !self.accepted.replace(true) {
            for count in [&self.share.0.opening, &*self.store] {
                count.set(count.get().saturating_sub(1));
            }
            // With no limit, nothing waited for this.
            if self.share.0.opening_limit.get() != usize::MAX {
                self.share.wake();
            }
        }
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.accepted();
    }
}

/// One open connection's place in a [`Share`], given back when the last of
/// its clones is dropped: its connection's, its socket's while it closes,
/// or that of a statement it left running until the server is asked to
/// stop it.
#[derive(Clone)]
pub(super) struct Slot(Rc<Place>);

struct Place {
    share: Share,
    /// Its store's count of open connections; `None` for one that stands.
    store: Option<Rc<Cell<usize>>>,
    closing: Cell<bool>,
}

impl Slot {
    /// Its connection is done with, and its socket is closing.
    pub(super) fn closing(&self) {
        if self.0.store.is_some() && !self.0.closing.replace(true) {
            let closing = &self.0.share.0.closing;
            closing.set(closing.get() + 1);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let shared = &self.share.0;
        let less = |count: &Cell<usize>| count.set(count.get().saturating_sub(1));
        match &self.store {
            Some(store) => {
                less(&shared.open);
                less(store);
            }
            None => less(&shared.standing),
        }
        if self.closing.get() {
            less(&shared.closing);
        }
        self.share.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store whose connections are what the test says.
    #[derive(Default)]
    struct Fixed {
        open: Rc<Cell<usize>>,
        opening: Rc<Cell<usize>>,
        idle: Cell<usize>,
        longest: Cell<Duration>,
        closed: Cell<usize>,
        places: RefCell<Vec<Slot>>,
    }

    impl Store for Fixed {
        fn open(&self) -> usize {
            self.open.get()
        }
        fn opening(&self) -> usize {
            self.opening.get()
        }
        fn idle(&self) -> usize {
            self.idle.get()
        }
        fn longest_idle(&self) -> Option<Duration> {
            Some(self.longest.get())
        }
        fn close_longest_idle(&self) {
            self.idle.set(self.idle.get() - 1);
            self.closed.set(self.closed.get() + 1);
            if let Some(place) = self.places.borrow().last() {
                place.closing();
            }
        }
    }

    /// Stores on `share`, each with as many open as `open` says.
    fn stores<const N: usize>(share: &Share, open: [usize; N]) -> [Rc<Fixed>; N] {
        open.map(|open| {
            let store = Rc::new(Fixed::default());
            let joined: Weak<Fixed> = Rc::downgrade(&store);
            share.join(joined);
            for _ in 0..open {
                let place = share.place(&store.open);
                store.places.borrow_mut().push(place);
            }
            store
        })
    }

    /// With one store the last place goes to whoever asks: nothing is kept
    /// back.
    #[test]
    fn one_store_opens_every_place() {
        let share = Share::new(3, 3, 1, 0);
        let [store] = stores(&share, [2]);
        assert_eq!(share.turn(&*store, 0), Turn::Open);
        let last = share.place(&store.open);
        assert_eq!(share.turn(&*store, 0), Turn::Wait(None));
        drop(last);
        assert_eq!(share.turn(&*store, 0), Turn::Open);
    }

    /// With three, a place is given only while the action asking could have
    /// every other it may still need.
    #[test]
    fn a_place_is_given_while_enough_are_left_to_finish_on() {
        let share = Share::new(5, 5, 3, 0);
        let [one, two, _three] = stores(&share, [2, 0, 0]);
        // Three are free, all of which an action starting may need.
        assert_eq!(share.turn(&*one, 0), Turn::Open);
        let _third = share.place(&one.open);
        assert_eq!(share.turn(&*one, 0), Turn::Wait(None));
        // One that has a connection needs two more.
        assert_eq!(share.turn(&*two, 1), Turn::Open);
        let _fourth = share.place(&two.open);
        assert_eq!(share.turn(&*two, 1), Turn::Wait(None));
        assert_eq!(share.turn(&*two, 2), Turn::Open);
    }

    /// A store's own part holds back an action that starts there, never one
    /// that already has a connection to another.
    #[test]
    fn a_stores_own_part_never_holds_back_an_action_that_has_begun() {
        let share = Share::new(20, 2, 2, 0);
        let [one, _two] = stores(&share, [2, 0]);
        assert_eq!(share.turn(&*one, 0), Turn::Wait(None));
        assert_eq!(share.turn(&*one, 1), Turn::Open);
    }

    /// A full share's idle connection makes way for a store with two fewer
    /// at once, and for any other only when it has been idle a while, so
    /// two busy stores never take a place back and forth.
    #[test]
    fn a_place_moves_towards_the_store_with_fewer_or_once_rested() {
        let share = Share::new(4, 4, 1, 0);
        let [one, two] = stores(&share, [3, 1]);
        one.idle.set(2);
        assert_eq!(share.turn(&*two, 0), Turn::Wait(None));
        assert_eq!(one.closed.get(), 1);
        // Until that socket has closed no other is given up for it.
        one.idle.set(2);
        assert_eq!(share.turn(&*two, 0), Turn::Wait(None));
        assert_eq!(one.closed.get(), 1);
        one.places.borrow_mut().pop();
        assert_eq!(share.turn(&*two, 0), Turn::Open);
        two.places.borrow_mut().push(share.place(&two.open));

        // Two each: neither takes the other's while it is in use.
        one.idle.set(2);
        one.longest.set(Duration::from_millis(400));
        assert_eq!(
            share.turn(&*two, 0),
            Turn::Wait(Some(Duration::from_millis(600)))
        );
        assert_eq!(one.closed.get(), 1);
        one.longest.set(SPARE_AFTER);
        assert_eq!(share.turn(&*two, 0), Turn::Wait(None));
        assert_eq!(one.closed.get(), 2);
    }

    /// Work that has a connection already takes the place of another
    /// store's idle one at once, however lately that was used.
    #[test]
    fn a_place_moves_at_once_for_work_that_has_a_connection() {
        let share = Share::new(4, 4, 2, 0);
        let [one, two] = stores(&share, [2, 2]);
        one.idle.set(1);
        assert_eq!(share.turn(&*two, 1), Turn::Wait(None));
        assert_eq!(one.closed.get(), 1);
        one.places.borrow_mut().pop();
        assert_eq!(share.turn(&*two, 1), Turn::Open);
    }

    /// A worker opens a few at a time, and the rest wait until PostgreSQL
    /// has accepted one, or its opening has ended.
    #[test]
    fn a_worker_opens_a_few_at_a_time() {
        let share = Share::new(10, 10, 1, 0).opening_at_once(2);
        let [store] = stores(&share, [2]);
        let first = share.begin_opening(&store.opening);
        assert_eq!(share.turn(&*store, 0), Turn::Open);
        let second = share.begin_opening(&store.opening);
        assert_eq!(share.turn(&*store, 0), Turn::Wait(None));
        first.accepted();
        assert_eq!(share.turn(&*store, 0), Turn::Open);
        // It is counted once, however it ends.
        let _third = share.begin_opening(&store.opening);
        drop(first);
        assert_eq!(share.turn(&*store, 0), Turn::Wait(None));
        drop(second);
        assert_eq!(share.turn(&*store, 0), Turn::Open);
        // One that is idle is there to use meanwhile.
        let _fourth = share.begin_opening(&store.opening);
        store.idle.set(1);
        assert_eq!(share.turn(&*store, 0), Turn::Idle);
    }

    /// Neither work that has a connection nor a store that is opening none
    /// waits for others' to open.
    #[test]
    fn an_opening_never_holds_up_work_that_has_begun_or_another_store() {
        let share = Share::new(10, 10, 2, 0).opening_at_once(1);
        let [one, two] = stores(&share, [1, 0]);
        let _slow = share.begin_opening(&one.opening);
        assert_eq!(share.turn(&*one, 0), Turn::Wait(None));
        assert_eq!(share.turn(&*one, 1), Turn::Open);
        assert_eq!(share.turn(&*two, 0), Turn::Open);
    }

    #[test]
    fn a_connection_that_stands_is_counted_apart() {
        let share = Share::new(1, 1, 1, 1);
        let [store] = stores(&share, [0]);
        let standing = share.stand().expect("a place");
        assert!(share.stand().is_none());
        assert_eq!(share.turn(&*store, 0), Turn::Open);
        drop(standing);
        assert!(share.stand().is_some());
    }
}

/// The rule, as work runs under it.
#[cfg(test)]
mod work {
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use jadpo_runtime::MemoryHost;

    use super::*;

    /// A store on a share, its idle connections no more than their places.
    struct Pooled {
        share: Share,
        open: Rc<Cell<usize>>,
        idle: RefCell<Vec<Slot>>,
    }

    impl Store for Pooled {
        fn open(&self) -> usize {
            self.open.get()
        }
        fn opening(&self) -> usize {
            0
        }
        fn idle(&self) -> usize {
            self.idle.borrow().len()
        }
        fn longest_idle(&self) -> Option<Duration> {
            Some(SPARE_AFTER)
        }
        fn close_longest_idle(&self) {
            let closed = self.idle.borrow_mut().pop();
            drop(closed);
        }
    }

    impl Pooled {
        fn on(share: &Share) -> Rc<Pooled> {
            let store = Rc::new(Pooled {
                share: share.clone(),
                open: Rc::default(),
                idle: RefCell::default(),
            });
            let joined: Weak<Pooled> = Rc::downgrade(&store);
            share.join(joined);
            store
        }

        fn sized(size: usize, at_once: usize) -> Rc<Pooled> {
            let share = Share::own();
            share.sized(size, at_once);
            Pooled::on(&share)
        }

        async fn take(&self, held: &Holding) -> Slot {
            std::future::poll_fn(|cx| match self.share.turn(self, held.open()) {
                Turn::Idle => Poll::Ready(self.idle.borrow_mut().pop().expect("an idle one")),
                Turn::Open => Poll::Ready(self.share.place(&self.open)),
                Turn::Wait(_) => {
                    self.share.wait(cx.waker());
                    Poll::Pending
                }
            })
            .await
        }

        fn give_back(&self, slot: Slot) {
            self.idle.borrow_mut().push(slot);
            self.share.wake();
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

    /// Twenty-four pieces of work, each of which has `each` connections open
    /// at once over `stores`, starting with another store than the one
    /// before: how many finish.
    fn holding(size: usize, stores: usize, each: usize, said: usize) -> usize {
        let stores: Vec<_> = (0..stores).map(|_| Pooled::sized(size, said)).collect();
        holding_in(&stores, each)
    }

    /// [`holding`], over `stores`.
    fn holding_in(stores: &[Rc<Pooled>], each: usize) -> usize {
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

    /// The same, over stores that share their connections: an idle one in
    /// one of them makes way for work another store holds up.
    #[test]
    fn work_that_needs_several_finishes_over_stores_that_share() {
        for (limit, stores, each) in [(2, 2, 2), (6, 2, 2), (3, 3, 3), (6, 2, 4), (6, 3, 4)] {
            let share = Share::new(limit, limit, each, 0);
            let stores: Vec<_> = (0..stores).map(|_| Pooled::on(&share)).collect();
            assert_eq!(
                holding_in(&stores, each),
                24,
                "{limit} over {} stores, {each} at once",
                stores.len()
            );
        }
        let share = Share::new(6, 6, 1, 0);
        let stores: Vec<_> = (0..2).map(|_| Pooled::on(&share)).collect();
        assert!(holding_in(&stores, 2) < 24);
    }

    /// Work that has one at a time is given every place, with none kept
    /// back.
    #[test]
    fn work_with_one_connection_has_every_place() {
        let store = Pooled::on(&Share::own());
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
        let store = Pooled::sized(3, 2);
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
        let store = Pooled::sized(3, 2);
        let held = Holding::of(&MemoryHost::new()).here();
        let (first, second) = (held.one(), held.one());
        drop(second);
        assert_eq!(store.share.check(&held), Ok(()));
        let second = held.one();
        drop(first);
        let Err(StoreError::Fault(said)) = store.share.check(&held) else {
            panic!("a fault");
        };
        assert!(said.contains("share.rs"), "{said}");
        drop(second);
        assert_eq!(store.share.check(&held), Ok(()));
    }

    /// Whether work can come to wait for itself, in every state that any
    /// number of pieces of work can bring `stores` stores of `size` to. A
    /// piece of work is the stores it has a connection in, oldest first; it
    /// may ask any store for its next, and gives back its last, or any of
    /// them where not `in_order`.
    fn can_wait_for_itself(stores: usize, size: usize, at_once: usize, in_order: bool) -> bool {
        type State = Vec<Vec<usize>>;
        let places = Share::own();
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
            let stores = [Pooled::sized(4, 2), Pooled::sized(4, 2)];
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
        let store = Pooled::sized(3, 1);
        let held = Holding::of(&MemoryHost::new()).here();
        assert_eq!(store.share.check(&held), Ok(()));
        let _one = held.one();
        let Err(StoreError::Fault(said)) = store.share.check(&held) else {
            panic!("a fault");
        };
        assert!(said.contains("share.rs"), "{said}");
        // Nobody said what a tool's store is for.
        assert_eq!(Pooled::on(&Share::own()).share.check(&held), Ok(()));
    }
}
