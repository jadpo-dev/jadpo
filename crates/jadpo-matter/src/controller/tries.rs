//! What the controller tries again when it fails: what carries its
//! messages, what finds its devices, and what comes over the network, each
//! after a longer wait than the last, and none of them holding up another.

use core::cell::Cell;
use core::pin::pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use rs_matter::error::Error;
use rs_matter::transport::network::{Address, NetworkReceive};
use rs_matter::utils::futures::{Either, select};
use rs_matter::utils::timers::Timer;

use super::happenings::Teller;
use super::{Happening, embassy};

/// What of the controller is tried again when it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// What carries its messages, by every way there is.
    Messages,
    Discovery,
    /// What comes over the network's socket.
    Network,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Messages => "messages",
            Part::Discovery => "discovery",
            Part::Network => "network",
        }
    }

    fn bit(self) -> u8 {
        match self {
            Part::Messages => 1,
            Part::Discovery => 2,
            Part::Network => 4,
        }
    }
}

/// How often a part of the controller has failed in a row, and so how long
/// it waits: a second, then two, and so on to a minute.
pub(super) struct Tries<'a> {
    happened: &'a Teller,
    /// The bit of each [`Part`] that keeps failing.
    failing: &'a AtomicU8,
    part: Part,
    failed: Cell<u32>,
}

impl<'a> Tries<'a> {
    const LONGEST: Duration = Duration::from_secs(60);

    pub(super) fn new(happened: &'a Teller, failing: &'a AtomicU8, part: Part) -> Tries<'a> {
        Tries {
            happened,
            failing,
            part,
            failed: Cell::new(0),
        }
    }

    /// It failed, for the reason `ended` gives: how long to wait before it
    /// is tried again. Each failure is told of.
    fn failed(&self, ended: &str) -> Duration {
        let before = self.failed.get();
        self.failed.set(before.saturating_add(1));
        if before > 0 {
            self.failing.fetch_or(self.part.bit(), Ordering::SeqCst);
        }
        let wait = Duration::from_secs(1 << before.min(6)).min(Tries::LONGEST);
        self.happened.tell(Happening::Trouble {
            what: self.part.name(),
            why: format!("{ended}, and starts again in {} seconds", wait.as_secs()),
        });
        wait
    }

    /// It works again.
    fn works(&self) {
        if self.failed.replace(0) > 0 {
            self.failing.fetch_and(!self.part.bit(), Ordering::SeqCst);
        }
    }
}

/// Runs `run`, which is `part`, again each time it ends, as when port 5353
/// can't be had: after a second, then longer ([`Tries`]), and from a second
/// again once it has run for a minute.
pub(super) async fn kept_running<F: Future<Output = Result<(), Error>>>(
    happened: &Teller,
    failing: &AtomicU8,
    part: Part,
    run: impl Fn() -> F,
) -> Result<(), Error> {
    let tries = Tries::new(happened, failing, part);
    loop {
        let ended = {
            let mut running = pin!(run());
            let lasted = Timer::after(embassy(Tries::LONGEST));
            match select(&mut running, lasted).await {
                Either::First(ended) => ended,
                Either::Second(()) => {
                    tries.works();
                    running.await
                }
            }
        };
        let ended = ended.map_or_else(
            |error| format!("It stopped with rs-matter's error {:?}", error.code()),
            |()| "It stopped without an error".to_string(),
        );
        Timer::after(embassy(tries.failed(&ended))).await;
    }
}

/// What comes in from `network`, which waits and tries again when that
/// fails, so that it holds up none of the ways in beside it.
pub(super) struct Steady<'a, N> {
    network: N,
    tries: &'a Tries<'a>,
    /// When it is tried again, once it failed.
    again: Option<Instant>,
}

impl<'a, N: NetworkReceive> Steady<'a, N> {
    pub(super) fn new(network: N, tries: &'a Tries<'a>) -> Steady<'a, N> {
        Steady {
            network,
            tries,
            again: None,
        }
    }

    /// Waits until a message may have come. It works again once it has run
    /// for a minute, though nothing came: a network may be quiet.
    async fn ready(&mut self) {
        loop {
            let Some(again) = self.again else {
                match self.network.wait_available().await {
                    Ok(()) => return,
                    Err(error) => self.failed(&error),
                }
                continue;
            };
            until(again).await;
            let quiet = until(again + Tries::LONGEST);
            match select(self.network.wait_available(), quiet).await {
                Either::First(Ok(())) => return,
                Either::First(Err(error)) => self.failed(&error),
                Either::Second(()) => self.works(),
            }
        }
    }

    fn failed(&mut self, error: &Error) {
        let ended = format!("It stopped with rs-matter's error {:?}", error.code());
        self.again = Some(Instant::now() + self.tries.failed(&ended));
    }

    fn works(&mut self) {
        self.again = None;
        self.tries.works();
    }
}

async fn until(then: Instant) {
    let left = then.saturating_duration_since(Instant::now());
    Timer::after(embassy(left)).await;
}

impl<N: NetworkReceive> NetworkReceive for Steady<'_, N> {
    async fn wait_available(&mut self) -> Result<(), Error> {
        self.ready().await;
        Ok(())
    }

    async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
        loop {
            self.ready().await;
            match self.network.recv_from(buffer).await {
                Ok(heard) => {
                    self.works();
                    return Ok(heard);
                }
                Err(error) => self.failed(&error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_lite::future::{block_on, or};
    use rs_matter::error::ErrorCode;
    use rs_matter::transport::network::ChainedNetwork;

    use super::*;

    /// A way in that fails so many times, then gives its message for good.
    struct Way(u32, &'static [u8]);

    impl NetworkReceive for Way {
        async fn wait_available(&mut self) -> Result<(), Error> {
            Ok(())
        }

        async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
            if let Some(left) = self.0.checked_sub(1) {
                self.0 = left;
                return Err(ErrorCode::StdIoError.into());
            }
            buffer[..self.1.len()].copy_from_slice(self.1);
            Ok((self.1.len(), Address::new()))
        }
    }

    /// While the network fails, what comes another way is heard, at once.
    #[test]
    fn a_network_that_fails_holds_up_no_other_way_in() {
        let (happened, happenings) = super::super::happenings::channel();
        let failing = AtomicU8::new(0);
        let tries = Tries::new(&happened, &failing, Part::Network);
        let network = Steady::new(Way(u32::MAX, b""), &tries);
        let mut ways = ChainedNetwork::new(Address::is_btp, network, Way(0, b"hello"));
        let began = Instant::now();
        let mut heard = [0u8; 8];
        for _ in 0..3 {
            let (length, _) = block_on(ways.recv_from(&mut heard)).unwrap();
            assert_eq!(&heard[..length], b"hello");
        }
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(matches!(
            happenings.try_recv(),
            Some(Happening::Trouble {
                what: "network",
                ..
            })
        ));
    }

    /// A network that works again with nothing to say isn't said to fail.
    #[test]
    fn a_quiet_network_works_again() {
        struct Quiet;

        impl NetworkReceive for Quiet {
            async fn wait_available(&mut self) -> Result<(), Error> {
                core::future::pending().await
            }

            async fn recv_from(&mut self, _: &mut [u8]) -> Result<(usize, Address), Error> {
                core::future::pending().await
            }
        }

        let (happened, _happenings) = super::super::happenings::channel();
        let failing = AtomicU8::new(0);
        let tries = Tries::new(&happened, &failing, Part::Network);
        for _ in 0..2 {
            tries.failed("It stopped");
        }
        assert_ne!(failing.load(Ordering::SeqCst), 0);
        let mut network = Steady::new(Quiet, &tries);
        // It has run for all but a moment of its minute.
        let run = Tries::LONGEST - Duration::from_millis(50);
        network.again = Instant::now().checked_sub(run);
        let cleared = async {
            while failing.load(Ordering::SeqCst) != 0 {
                Timer::after_millis(10).await;
            }
            Ok(())
        };
        block_on(or(network.wait_available(), cleared)).unwrap();
        assert_eq!(failing.load(Ordering::SeqCst), 0);
    }

    /// It is said to keep failing from the second failure in a row until it
    /// works again, and is waited for longer each time.
    #[test]
    fn what_keeps_failing_is_said_until_it_works() {
        let (happened, _happenings) = super::super::happenings::channel();
        let failing = AtomicU8::new(0);
        let tries = Tries::new(&happened, &failing, Part::Discovery);
        let mut waits = vec![tries.failed("It stopped").as_secs()];
        assert_eq!(failing.load(Ordering::SeqCst), 0);
        waits.extend((0..7).map(|_| tries.failed("It stopped").as_secs()));
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_ne!(failing.load(Ordering::SeqCst), 0);
        tries.works();
        assert_eq!(failing.load(Ordering::SeqCst), 0);
        assert_eq!(tries.failed("It stopped").as_secs(), 1);
    }

    #[test]
    fn what_fails_twice_in_a_row_is_run_again_and_said_to_fail() {
        let (happened, _happenings) = super::super::happenings::channel();
        let failing = AtomicU8::new(0);
        let runs = Cell::new(0);
        let kept = kept_running(&happened, &failing, Part::Messages, || {
            runs.set(runs.get() + 1);
            core::future::ready(Err(ErrorCode::StdIoError.into()))
        });
        let seen = async {
            while failing.load(Ordering::SeqCst) == 0 {
                Timer::after_millis(20).await;
            }
            Ok(())
        };
        block_on(or(kept, seen)).unwrap();
        assert_eq!(runs.get(), 2);
    }
}
