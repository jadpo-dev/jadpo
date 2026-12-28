//! Work that holds a core, run off the worker's thread (chunk 9.2;
//! [`jadpo_runtime::Host::aside`]): a password hashed or checked, on
//! tokio's blocking pool, so the other requests its worker serves carry
//! on. At most one per core runs at once in the whole process, whichever
//! workers asked, and the rest wait their turn without a thread: each
//! holds 19 MiB while it runs, so a burst of sign-ins takes no more memory
//! than one per worker did when each ran where it was asked.

use std::sync::{Arc, OnceLock};

use jadpo_runtime::Aside;
use tokio::sync::Semaphore;

/// The process's turns: one per core.
fn turns() -> &'static Arc<Semaphore> {
    static TURNS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    TURNS.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Arc::new(Semaphore::new(cores))
    })
}

/// Runs `work` once one of `turns` is free. Dropped while it waits, as
/// when its request runs out of time, the work never runs; dropped later,
/// the work ends by itself and keeps its turn until it has.
async fn run_with(turns: &Arc<Semaphore>, work: Aside) {
    // Never closed, so there is always a turn to wait for.
    let Ok(turn) = Arc::clone(turns).acquire_owned().await else {
        return;
    };
    // Work that panicked left no result, which whoever asked finds.
    let _ = tokio::task::spawn_blocking(move || {
        work();
        drop(turn);
    })
    .await;
}

/// Runs `work` off this thread, in its turn.
pub(crate) async fn run(work: Aside) {
    run_with(turns(), work).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::{NativeHost, Runtime};
    use jadpo_runtime::Host;

    /// The work ends only once the thread that asked has done something
    /// else, which it couldn't were the work holding it.
    #[test]
    fn the_thread_that_asked_carries_on_while_the_work_runs() {
        let runtime = Runtime::new().unwrap();
        let host = NativeHost::new();
        let (tell, told) = mpsc::channel();
        let heard = Arc::new(Mutex::new(false));
        let kept = Arc::clone(&heard);
        runtime.block_on(async {
            let work = host.aside(Box::new(move || {
                *kept.lock().unwrap() = told.recv_timeout(Duration::from_secs(30)).is_ok();
            }));
            tokio::task::spawn_local(async move { tell.send(()).unwrap() });
            work.await;
        });
        assert!(*heard.lock().unwrap(), "the thread was held");
    }

    #[test]
    fn no_more_runs_at_once_than_there_are_turns() {
        let runtime = Runtime::new().unwrap();
        let turns = Arc::new(Semaphore::new(2));
        let (running, most, ran) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        runtime.block_on(async {
            let tasks: Vec<_> = (0..12)
                .map(|_| {
                    let (running, most, ran) =
                        (Arc::clone(&running), Arc::clone(&most), Arc::clone(&ran));
                    let turns = Arc::clone(&turns);
                    tokio::task::spawn_local(async move {
                        run_with(
                            &turns,
                            Box::new(move || {
                                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                                most.fetch_max(now, Ordering::SeqCst);
                                std::thread::sleep(Duration::from_millis(5));
                                running.fetch_sub(1, Ordering::SeqCst);
                                ran.fetch_add(1, Ordering::SeqCst);
                            }),
                        )
                        .await;
                    })
                })
                .collect();
            for task in tasks {
                task.await.unwrap();
            }
        });
        assert_eq!(ran.load(Ordering::SeqCst), 12);
        assert!(most.load(Ordering::SeqCst) <= 2);
    }

    /// A request that ran out of time: queued, its work never runs; begun,
    /// it keeps its turn until it ends.
    #[test]
    fn work_given_up_runs_only_if_it_had_begun() {
        let runtime = Runtime::new().unwrap();
        let turns = Arc::new(Semaphore::new(1));
        runtime.block_on(async {
            let (release, held) = mpsc::channel::<()>();
            let (began, begun) = tokio::sync::oneshot::channel();
            let first = tokio::task::spawn_local({
                let turns = Arc::clone(&turns);
                async move {
                    run_with(
                        &turns,
                        Box::new(move || {
                            let _ = began.send(());
                            let _ = held.recv();
                        }),
                    )
                    .await;
                }
            });
            begun.await.unwrap();
            let ran = Arc::new(AtomicUsize::new(0));
            let kept = Arc::clone(&ran);
            let queued = run_with(
                &turns,
                Box::new(move || {
                    kept.fetch_add(1, Ordering::SeqCst);
                }),
            );
            let waited = tokio::time::timeout(Duration::from_millis(20), queued).await;
            assert!(waited.is_err(), "it waits its turn");
            first.abort();
            let _ = first.await;
            assert_eq!(turns.available_permits(), 0, "the work begun has its turn");
            release.send(()).unwrap();
            run_with(&turns, Box::new(|| ())).await;
            assert_eq!(ran.load(Ordering::SeqCst), 0, "the work given up never ran");
        });
    }
}
