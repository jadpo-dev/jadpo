//! What stands between OpenThread and the radio (chunk MT12): [`Line`],
//! which hands Spinel frames to and from the serial port, and [`Guard`],
//! which hands OpenThread the radio.
//!
//! The `openthread` crate stops the whole process when the radio refuses
//! an order or doesn't answer one, and doesn't notice one that has reset
//! by itself, which forgets everything it was told. So the two watch for
//! each of those and say so through [`Broken`], and from then on nothing
//! more is asked of the radio: the call that failed never ends, and
//! [`crate::stack`] drops it with the stack and starts again.

use std::cell::{Cell, RefCell};
use std::future::{Future, pending, poll_fn};
use std::rc::Rc;
use std::task::{Poll, Waker};

use openthread::spinel::{SpinelRadio, SpinelTransport};
use openthread::{
    Config, CslConfig, MacKeys, PsduRxInfo, PsduTxInfo, Radio, RadioCaps, RadioErrorKind,
    RadioEvent, SrcMatchConfig,
};

use crate::port::Port;
use crate::spinel;

/// How many sends in a row may fail for no reason of the network's before
/// the radio counts as lost.
const FAILED_SENDS: u8 = 3;

/// Whether the radio was lost, and why.
#[derive(Default)]
pub(crate) struct Broken {
    why: RefCell<Option<String>>,
    waiting: RefCell<Option<Waker>>,
    /// Whether a reset is one nobody asked for.
    running: Cell<bool>,
}

impl Broken {
    /// The radio is lost, for `why`: the first reason is the one kept.
    fn say(&self, why: &str) {
        self.why.borrow_mut().get_or_insert_with(|| why.to_string());
        if let Some(waiting) = self.waiting.borrow_mut().take() {
            waiting.wake();
        }
    }

    /// The radio has been started, so a reset from now on is its own.
    pub(crate) fn started(&self) {
        self.running.set(true);
    }

    /// Why the radio was lost, once it is.
    pub(crate) fn wait(&self) -> impl Future<Output = String> {
        poll_fn(|context| match self.why.borrow().clone() {
            Some(why) => Poll::Ready(why),
            None => {
                *self.waiting.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            }
        })
    }
}

/// The serial port as OpenThread's Spinel reads and writes it.
pub(crate) struct Line {
    port: Port,
    broken: Rc<Broken>,
}

impl Line {
    pub(crate) fn new(port: Port, broken: &Rc<Broken>) -> Line {
        Line {
            port,
            broken: Rc::clone(broken),
        }
    }
}

impl SpinelTransport for Line {
    type Error = std::io::ErrorKind;

    async fn send(&mut self, frame: &[u8]) -> Result<(), Self::Error> {
        self.port.send(frame).await.map_err(|error| {
            self.broken.say("it can't be written to any more");
            error.kind()
        })
    }

    async fn recv(&mut self, room: &mut [u8]) -> Result<usize, Self::Error> {
        loop {
            let frame = self.port.frame().await.map_err(|error| {
                self.broken.say("it can't be read any more");
                error.kind()
            })?;
            if self.broken.running.get() && spinel::read(&frame).is_some_and(|told| told.is_reset())
            {
                self.broken.say("it reset by itself");
            }
            // One longer than the radio layer reads is none it asked for.
            if let Some(to) = room.get_mut(..frame.len()) {
                to.copy_from_slice(&frame);
                return Ok(frame.len());
            }
        }
    }
}

/// The radio as OpenThread is given it.
pub(crate) struct Guard<'a> {
    radio: SpinelRadio<'a, Line>,
    broken: Rc<Broken>,
    failed: u8,
    /// The frame counter OpenThread last gave the radio to go on from.
    counter: u32,
}

impl<'a> Guard<'a> {
    pub(crate) fn new(radio: SpinelRadio<'a, Line>, broken: &Rc<Broken>) -> Guard<'a> {
        Guard {
            radio,
            broken: Rc::clone(broken),
            failed: 0,
            counter: 0,
        }
    }
}

/// `done`'s value, unless the radio refused or didn't answer, which loses
/// it: then this never ends.
async fn held<T>(broken: &Broken, done: Result<T, RadioErrorKind>) -> Result<T, RadioErrorKind> {
    if done.is_err() {
        broken.say("it stopped answering");
        pending::<()>().await;
    }
    done
}

impl Radio for Guard<'_> {
    type Error = RadioErrorKind;

    async fn init(&mut self) -> Result<RadioCaps, Self::Error> {
        self.radio.init().await
    }

    async fn set_config(&mut self, config: &Config) -> Result<(), Self::Error> {
        let done = self.radio.set_config(config).await;
        held(&self.broken, done).await
    }

    async fn set_src_match_config(&mut self, config: &SrcMatchConfig) -> Result<(), Self::Error> {
        let done = match self.radio.set_src_match_config(config).await {
            Ok(()) => Ok(()),
            // Its table is full. Without one it tells every sleeping device
            // that something waits for it, which costs those devices a
            // little power and loses nothing.
            Err(_) => {
                self.radio
                    .set_src_match_config(&SrcMatchConfig::new())
                    .await
            }
        };
        held(&self.broken, done).await
    }

    async fn set_receive(&mut self, channel: u8) -> Result<(), Self::Error> {
        let done = self.radio.set_receive(channel).await;
        held(&self.broken, done).await
    }

    async fn set_receive_at(
        &mut self,
        channel: u8,
        start_us: u64,
        duration_us: u32,
    ) -> Result<(), Self::Error> {
        let done = self
            .radio
            .set_receive_at(channel, start_us, duration_us)
            .await;
        held(&self.broken, done).await
    }

    async fn set_sleep(&mut self) -> Result<(), Self::Error> {
        let done = self.radio.set_sleep().await;
        held(&self.broken, done).await
    }

    async fn set_csl(&mut self, csl: &CslConfig) -> Result<(), Self::Error> {
        let done = self.radio.set_csl(csl).await;
        held(&self.broken, done).await
    }

    /// The keys, then the counter again. OpenThread gives the counter
    /// first, and a radio may start counting from nothing under the keys it
    /// is given, as its own simulated one does. After a reset, whose keys
    /// are the ones it had, that would use each counter a second time under
    /// one key: frames nobody takes, and a cipher that hides them no
    /// longer. A key that is new has a counter of 0 given before it.
    async fn set_mac_keys(&mut self, keys: Option<&MacKeys>) -> Result<(), Self::Error> {
        let mut done = self.radio.set_mac_keys(keys).await;
        if done.is_ok() {
            done = self.radio.set_mac_frame_counter(self.counter, true).await;
        }
        held(&self.broken, done).await
    }

    async fn set_mac_frame_counter(
        &mut self,
        counter: u32,
        raise_only: bool,
    ) -> Result<(), Self::Error> {
        self.counter = if raise_only {
            self.counter.max(counter)
        } else {
            counter
        };
        let done = self.radio.set_mac_frame_counter(counter, raise_only).await;
        held(&self.broken, done).await
    }

    async fn energy_scan(&mut self, channel: u8, millis: u16) -> Result<i8, Self::Error> {
        self.radio.energy_scan(channel, millis).await
    }

    /// A frame nobody acknowledged and a busy channel are the network's; a
    /// radio that fails to send for anything else, time after time, is
    /// lost.
    async fn transmit(
        &mut self,
        frame: &mut [u8],
        about: &mut PsduTxInfo,
        channel: u8,
        power: i8,
        cca_threshold: Option<i8>,
        ack: &mut [u8],
    ) -> Result<Option<PsduRxInfo>, Self::Error> {
        let sent = self
            .radio
            .transmit(frame, about, channel, power, cca_threshold, ack)
            .await;
        self.failed = match sent {
            Err(RadioErrorKind::Other) => self.failed.saturating_add(1),
            _ => 0,
        };
        if self.failed >= FAILED_SENDS {
            return held(&self.broken, sent).await;
        }
        sent
    }

    async fn next_event(&mut self, room: &mut [u8]) -> Result<RadioEvent, Self::Error> {
        let event = self.radio.next_event(room).await;
        held(&self.broken, event).await
    }
}
