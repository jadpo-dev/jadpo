//! How the server holding the fabric gets through its work (area 11,
//! "Where it runs").
//!
//! What the controller says happened, what operators ask and what each
//! check of the lock finds to do are pieces of work ([`Duty`]). Pieces
//! about one thing, a device or a pairing, run one after another in the
//! order they came; pieces about different things run beside each other
//! ([`tending`]), so a device that answers slowly, or an operator removing
//! one that is gone, holds nothing else up. Nor does the app's own code:
//! the subscribers of the events written run in tasks of their own
//! ([`Lanes`]), which finish whatever becomes of the fabric.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::task::Poll;

use crate::devices::Work;
use crate::fabric::{Happening, Next, Request};
use crate::runner::{Deferred, HandOn};
use crate::{Executor, Host, LocalFuture};

/// How many of the controller's happenings are handled at once: more wait
/// in the controller, where what one device reports is put together.
const HAPPENINGS_AT_ONCE: usize = 8;

/// How many operators' requests are answered at once.
const REQUESTS_AT_ONCE: usize = 16;

/// How many deliveries' tasks run at once, and how many events' deliveries
/// wait for one: any more are left in the outbox, for the minute's tick.
const LANES: usize = 8;
const DELIVERIES_WAITING: usize = 256;

/// What a piece of work is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum About {
    /// A device, by node id.
    Node(i64),
    Pairing([u8; 16]),
    /// A device read afresh, which waits for it to answer.
    Describing(i64),
    /// An operator's request, each on its own.
    Operator(u64),
    /// What each check of the lock finds to do.
    Check,
    /// The devices told again to forget the fabric.
    Removals,
}

/// One piece of work.
#[derive(Debug)]
pub(crate) enum Duty {
    Happened(Happening),
    Asked(Request),
    /// Read this device afresh: it says it isn't what its record says.
    Describe(i64),
    Check,
    Removals,
}

impl Duty {
    fn about(&self, operators: &mut u64) -> About {
        match self {
            Duty::Happened(
                Happening::Step { pairing, .. }
                | Happening::Paired { pairing, .. }
                | Happening::Failed { pairing, .. },
            ) => About::Pairing(*pairing),
            Duty::Happened(
                Happening::Reported { node_id, .. }
                | Happening::Unreachable { node_id }
                | Happening::Left { node_id },
            ) => About::Node(*node_id),
            Duty::Happened(Happening::Trouble { .. } | Happening::Radio(_)) | Duty::Check => {
                About::Check
            }
            Duty::Describe(node) => About::Describing(*node),
            Duty::Asked(_) => {
                *operators = operators.wrapping_add(1);
                About::Operator(*operators)
            }
            Duty::Removals => About::Removals,
        }
    }
}

/// A piece of work under way or waiting for the one before it, which gives
/// the pieces it leads to.
struct Task<'a> {
    about: About,
    happening: bool,
    doing: LocalFuture<'a, Vec<Duty>>,
}

/// The work under way.
struct Tending<'a> {
    work: &'a Work<'a>,
    tasks: Vec<Task<'a>>,
    operators: u64,
}

impl<'a> Tending<'a> {
    fn count(&self, of: impl Fn(&Task<'_>) -> bool) -> usize {
        self.tasks.iter().filter(|task| of(task)).count()
    }

    fn add(&mut self, duty: Duty) {
        let about = duty.about(&mut self.operators);
        match (&duty, about) {
            (Duty::Asked(request), _)
                if self.count(|task| matches!(task.about, About::Operator(_)))
                    >= REQUESTS_AT_ONCE =>
            {
                let _ = (request.say)(crate::fabric::busy());
                return;
            }
            // Already being read: it may have changed since, so it is
            // compared again at the next check.
            (_, About::Describing(node)) if self.count(|task| task.about == about) > 0 => {
                self.work.missed(node);
                return;
            }
            // One to come sees all there is to do.
            (Duty::Check | Duty::Removals, _) if self.count(|task| task.about == about) > 1 => {
                return;
            }
            _ => {}
        }
        self.tasks.push(Task {
            about,
            happening: matches!(duty, Duty::Happened(_)),
            doing: Box::pin(self.work.handle(duty)),
        });
    }

    /// Moves each piece on that has none before it about the same thing:
    /// whether any ended, and whether a check of the lock did.
    fn poll(&mut self, cx: &mut std::task::Context<'_>) -> (bool, bool) {
        let mut under_way: Vec<About> = Vec::new();
        let mut led_to = Vec::new();
        let (mut ended, mut checked) = (false, false);
        let mut at = 0;
        while let Some(task) = self.tasks.get_mut(at) {
            if under_way.contains(&task.about) {
                at += 1;
                continue;
            }
            match task.doing.as_mut().poll(cx) {
                Poll::Ready(more) => {
                    checked |= task.about == About::Check;
                    ended = true;
                    led_to.extend(more);
                    // In order, so the next about the same thing is met yet.
                    drop(self.tasks.remove(at));
                }
                Poll::Pending => {
                    under_way.push(task.about);
                    at += 1;
                }
            }
        }
        for duty in led_to {
            self.add(duty);
        }
        (ended, checked)
    }
}

/// Does `first`, then what the controller has next and what each check
/// finds, every `check_ms`: never ends.
pub(crate) async fn tend(work: &Work<'_>, host: &dyn Host, check_ms: u64, first: Vec<Duty>) {
    let mut tending = Tending {
        work,
        tasks: Vec::new(),
        operators: 0,
    };
    for duty in first {
        tending.add(duty);
    }
    let mut next = work.next();
    let mut check = host.sleep(check_ms);
    std::future::poll_fn(|cx| {
        loop {
            let (mut moved, checked) = tending.poll(cx);
            // A check may have started the controller again, whose
            // happenings the wait before didn't know of.
            if checked {
                next = work.next();
            }
            if check.as_mut().poll(cx).is_ready() {
                check = host.sleep(check_ms);
                tending.add(Duty::Check);
                moved = true;
            }
            if tending.count(|task| task.happening) < HAPPENINGS_AT_ONCE
                && let Poll::Ready(had) = next.as_mut().poll(cx)
            {
                next = work.next();
                match had {
                    Next::Happened(happening) => tending.add(Duty::Happened(happening)),
                    Next::Asked(request) => tending.add(Duty::Asked(request)),
                    Next::Stopped => {
                        work.stopped();
                        tending.add(Duty::Check);
                    }
                }
                moved = true;
            }
            if !moved {
                return Poll::<()>::Pending;
            }
        }
    })
    .await;
}

/// The deliveries of the events the fabric's work writes, each run in a
/// task the host gives it ([`Host::hand_on`]): a few at once, those about
/// one thing one after another.
#[derive(Debug, Default)]
pub(crate) struct Lanes {
    running: Cell<usize>,
    busy: RefCell<BTreeSet<About>>,
    waiting: RefCell<VecDeque<(About, Vec<Deferred>)>>,
}

/// One task's place among the lanes, and what its work is about: let go of
/// once it ends, or is never run.
#[derive(Debug)]
pub(crate) struct Lane {
    lanes: Rc<Lanes>,
    about: Option<About>,
}

impl Lanes {
    /// Runs `work`, about `about`, once a lane is free.
    pub(crate) fn give(
        self: &Rc<Lanes>,
        executor: &Rc<dyn Executor>,
        host: &Rc<dyn Host>,
        about: About,
        work: Vec<Deferred>,
    ) {
        if work.is_empty() {
            return;
        }
        {
            let mut waiting = self.waiting.borrow_mut();
            if waiting.len() >= DELIVERIES_WAITING {
                return;
            }
            waiting.push_back((about, work));
        }
        if self.running.get() >= LANES {
            return;
        }
        if let Some((about, work)) = self.take() {
            self.running.set(self.running.get() + 1);
            let lane = Lane {
                lanes: Rc::clone(self),
                about: Some(about),
            };
            host.hand_on(HandOn::in_lane(
                Rc::clone(executor),
                Rc::clone(host),
                work,
                lane,
            ));
        }
    }

    /// The first work waiting that is about nothing a lane is busy with.
    fn take(&self) -> Option<(About, Vec<Deferred>)> {
        let mut waiting = self.waiting.borrow_mut();
        let mut busy = self.busy.borrow_mut();
        let at = waiting
            .iter()
            .position(|(about, _)| !busy.contains(about))?;
        let (about, work) = waiting.remove(at)?;
        busy.insert(about);
        Some((about, work))
    }
}

impl Lane {
    fn set_free(&mut self) {
        if let Some(about) = self.about.take() {
            self.lanes.busy.borrow_mut().remove(&about);
        }
    }

    /// The work this lane runs next, its last having ended.
    pub(crate) fn next(&mut self) -> Option<Vec<Deferred>> {
        self.set_free();
        let (about, work) = self.lanes.take()?;
        self.about = Some(about);
        Some(work)
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.set_free();
        self.lanes
            .running
            .set(self.lanes.running.get().saturating_sub(1));
    }
}
