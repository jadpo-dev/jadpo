//! What runs a program's callables, behind one trait the test runner
//! calls (docs/compiler-runtime.md §2.5 and §2.7): the interpreter is its
//! first implementation and compiled code its second (Phase 8), so the
//! runner hands both the same context and reads the same [`Outcome`].
//!
//! [`block_on`] drives one invocation's future on the thread that made it,
//! with no reactor: for one that waits on nothing outside it, such as a
//! function, or an action on a host with no store. One that waits on a
//! store's I/O runs inside the native host's current-thread runtime
//! instead (§2.6, chunk 3.1), which drives it.

use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};

use jadpo_value::Value;

use crate::{Ctx, LocalFuture, Outcome, Places, Plan, Started};

/// Runs a program's callables: where each frame is ([`Executor::places`]),
/// what the runtime reads of the program's plan ([`Executor::plan`]) and
/// what it started with ([`Executor::started`]), and running a callable
/// ([`Executor::run`], [`Executor::function`], [`Executor::row`]). The
/// runtime builds what each of its parts runs with from those (chunk
/// 7.9e), finds a callable by its key through the plan, and reads a
/// test's `config:`, `clock:` and the recordings from the plan's dev and
/// test section (chunk 8.1e), so an executor bundles none of it.
pub trait Executor {
    /// Where every frame is: the callables' numbers, labels, files and
    /// sites.
    fn places(&self) -> &Places;

    /// What the runtime reads of the program's plan (chunk 7.9e), borrowed
    /// from its one loaded runtime plan ([`crate::Loaded::plan`], chunk
    /// 8.1a): nothing, for an executor that only runs callables.
    fn plan(&self) -> Plan<'_> {
        Plan::NONE
    }

    /// What a request's path reads of each callable's frames, by callable
    /// number (area 16, "Path IDs"; chunk E1): none, for an executor that
    /// only runs callables, whose requests' paths name their routes alone.
    fn path_shapes(&self) -> &[jadpo_std::path_ids::Shape] {
        &[]
    }

    /// What the HTTP component answers the program's routes with (area 7):
    /// its plan's route table and codecs ([`Plan::app`]), read and written
    /// by the codec walk, as the interpreter does. Compiled code gives its
    /// routes' typed entries besides (chunk 8.1p), so what serves a
    /// deployable ([`crate::serve::Serving`]) and a route test run what it
    /// runs (chunk 8.4c).
    fn app(&self) -> crate::http::App<'_> {
        self.plan().app()
    }

    /// What the program started with (chunk 7.9e): its settings' values
    /// and what is held apart from them, which every context the runtime
    /// makes for it is given ([`Ctx::of`]). `None` for an executor that
    /// keeps no settings.
    fn started(&self) -> Option<Rc<Started>> {
        None
    }

    /// Runs callable `callable` with `args`, one per parameter, against
    /// `ctx`, whose stack is empty: an action or fixture inside the
    /// runtime's action boundary, anything else as it is.
    fn run<'a, 'p: 'a>(
        &'a self,
        ctx: &'a mut Ctx<'p>,
        callable: u32,
        args: Vec<Value>,
    ) -> LocalFuture<'a, Outcome>;

    /// Runs function `callable`, a package's own `decode:` or `encode:`
    /// (area 11, "Decoding"; chunk 7.2c2), on `args`, from the site
    /// numbered `at` in the frame on top of `ctx`: what it gives, or a
    /// description of how it ended instead, its failure's code or its
    /// fault, never a value. Pure, so it never waits. What a call's site
    /// and a recording's check run the package's functions through
    /// ([`crate::provider::Functions`], chunk 8.1e).
    fn function(
        &self,
        ctx: &mut Ctx<'_>,
        callable: u32,
        args: Vec<Value>,
        at: u32,
    ) -> Result<Value, String> {
        let _ = (ctx, callable, args, at);
        Err("a fault, `defect`".to_string())
    }

    /// A file helper's write's row for `item` (area 12, "Batches"; chunk
    /// 6.4b2): the inline function `row` names, in the body of the action
    /// that started the run, its parameter given `item` and each local of
    /// the action it reads given the value at its place in `saved`, the
    /// run's saved values. Pure, so it never waits; a fault is the item's
    /// problem. An executor that runs no writes gives a defect.
    fn row<'a, 'p: 'a>(
        &'a self,
        ctx: &'a mut Ctx<'p>,
        row: &'a jadpo_std::batch::BatchRow,
        item: Value,
        saved: &'a [Value],
    ) -> LocalFuture<'a, Outcome> {
        let _ = (row, item, saved);
        Box::pin(async move {
            Outcome::Fault(ctx.fault(
                crate::FaultKind::Defect("a row written by an executor that runs no writes".into()),
                crate::Frame::ENTRY,
            ))
        })
    }
}

/// Gives the thread back once: pending the first time it is polled, after
/// asking to be polled again, so whatever else the thread runs (other
/// requests a worker answers, the route's own deadline) has a turn. What
/// an executor awaits each time it checks a request's deadline while
/// running work that never waits (area 7, "Time limits"; chunk 4.10).
pub fn yield_now() -> YieldNow {
    YieldNow(false)
}

/// The future [`yield_now`] gives.
#[derive(Debug)]
pub struct YieldNow(bool);

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}

/// A future [`block_on`] gave up on: it waited for something nothing will
/// wake it for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stalled;

/// Notes that the future asked to be polled again.
struct Flag(AtomicBool);

impl Wake for Flag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Drives `future` to its end on this thread: polled again whenever it
/// wakes itself, and [`Stalled`] when it waits with nothing to wake it.
pub fn block_on<F: Future>(future: F) -> Result<F::Output, Stalled> {
    let flag = Arc::new(Flag(AtomicBool::new(false)));
    let waker = Waker::from(Arc::clone(&flag));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        let mut output = None;
        let _ = future
            .as_mut()
            .poll(&mut context)
            .map(|value| output = Some(value));
        if let Some(output) = output {
            return Ok(output);
        }
        if !flag.0.swap(false, Ordering::SeqCst) {
            return Err(Stalled);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::task::Poll;

    use super::*;

    /// Pending once, after waking itself.
    struct Yield(bool);

    impl Future for Yield {
        type Output = u8;

        fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u8> {
            if self.0 {
                return Poll::Ready(7);
            }
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    #[test]
    fn a_future_runs_to_its_end_or_stalls() {
        assert_eq!(block_on(async { 1 + 1 }), Ok(2));
        assert_eq!(block_on(Yield(false)), Ok(7));
        assert_eq!(block_on(std::future::pending::<()>()), Err(Stalled));
    }
}
