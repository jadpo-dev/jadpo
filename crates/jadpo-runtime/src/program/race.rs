//! Waiting for whichever of two futures finishes first, on the thread that
//! made them: what a route's deadline and the readiness check need from a
//! timer, without an executor of the runtime's own. Also drains a group
//! of local futures completely, as schedules and bounded delivery sweeps need.

use std::future::Future;
use std::task::Poll;

/// Which future finished first, with what it gave.
#[derive(Debug)]
pub(crate) enum First<A, B> {
    Left(A),
    Right(B),
}

/// Runs `left` and `right` together until one finishes, `left` polled
/// first; the other is dropped unfinished.
pub(crate) async fn race<A: Future, B: Future>(left: A, right: B) -> First<A::Output, B::Output> {
    let mut left = std::pin::pin!(left);
    let mut right = std::pin::pin!(right);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = left.as_mut().poll(cx) {
            return Poll::Ready(First::Left(value));
        }
        if let Poll::Ready(value) = right.as_mut().poll(cx) {
            return Poll::Ready(First::Right(value));
        }
        Poll::Pending
    })
    .await
}

/// Runs `futures` together on this thread until every one has finished,
/// giving their outputs in order: each due schedule's run goes on beside
/// the others, so a long one holds none of them up.
pub(crate) async fn join_all<F: Future>(futures: Vec<F>) -> Vec<F::Output> {
    join_at_most(usize::MAX, futures).await
}

/// As [`join_all`], but with at most `most` of them started and unfinished
/// at once, the next one starting, in order, as another finishes.
pub(crate) async fn join_at_most<F: Future>(most: usize, futures: Vec<F>) -> Vec<F::Output> {
    let mut waiting = futures.into_iter().map(Box::pin).enumerate();
    let mut running: Vec<(usize, std::pin::Pin<Box<F>>)> = Vec::new();
    let mut done: Vec<Option<F::Output>> = Vec::new();
    std::future::poll_fn(|cx| {
        running.retain_mut(|(at, future)| settle(*at, future, &mut done, cx));
        while running.len() < most.max(1)
            && let Some((at, mut future)) = waiting.next()
        {
            if settle(at, &mut future, &mut done, cx) {
                running.push((at, future));
            }
        }
        if running.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

/// Polls `future`, keeping what it gave in `done` at `at`: whether it is
/// still running.
fn settle<F: Future>(
    at: usize,
    future: &mut std::pin::Pin<Box<F>>,
    done: &mut Vec<Option<F::Output>>,
    cx: &mut std::task::Context<'_>,
) -> bool {
    let Poll::Ready(value) = future.as_mut().poll(cx) else {
        return true;
    };
    if done.len() <= at {
        done.resize_with(at + 1, || None);
    }
    if let Some(out) = done.get_mut(at) {
        *out = Some(value);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_on;

    #[test]
    fn the_first_to_finish_wins() {
        let won = block_on(race(async { 1 }, std::future::pending::<()>())).unwrap();
        assert!(matches!(won, First::Left(1)));
        let won = block_on(race(std::future::pending::<()>(), async { 2 })).unwrap();
        assert!(matches!(won, First::Right(2)));
    }

    #[test]
    fn as_many_as_allowed_run_at_once_and_their_outputs_keep_their_order() {
        for most in [0, 1, 2, 3, usize::MAX] {
            let running = std::cell::Cell::new(0usize);
            let highest = std::cell::Cell::new(0usize);
            let started = std::cell::RefCell::new(Vec::new());
            // The first takes longest, so they finish out of order.
            let futures = (0..5usize)
                .map(|at| {
                    let (running, highest, started) = (&running, &highest, &started);
                    async move {
                        started.borrow_mut().push(at);
                        running.set(running.get() + 1);
                        highest.set(highest.get().max(running.get()));
                        let mut turns = 5 - at;
                        std::future::poll_fn(|cx| {
                            if turns == 0 {
                                return Poll::Ready(());
                            }
                            turns -= 1;
                            cx.waker().wake_by_ref();
                            Poll::Pending
                        })
                        .await;
                        running.set(running.get() - 1);
                        at
                    }
                })
                .collect();
            let outputs = block_on(join_at_most(most, futures)).unwrap();
            assert_eq!(outputs, [0, 1, 2, 3, 4], "{most}");
            assert_eq!(*started.borrow(), [0, 1, 2, 3, 4], "{most}");
            assert_eq!(highest.get(), most.clamp(1, 5), "{most}");
        }
    }

    #[test]
    fn nothing_to_run_is_done_at_once() {
        let none: Vec<std::future::Ready<()>> = Vec::new();
        assert!(block_on(join_at_most(6, none)).unwrap().is_empty());
    }
}
