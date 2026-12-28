//! Reaching a device out of its box over Bluetooth (area 11, "Pairing a
//! new device"; chunk MT8): it is on no network yet, so a pairing scans
//! for the code's discriminator, connects to the device that advertises
//! it, and carries Matter's messages over the connection until the device
//! has joined the network.
//!
//! - **On Linux** ([`bluez`]) it is BlueZ, asked over the system's D-Bus
//!   in Rust throughout: nothing of BlueZ or D-Bus is linked, so a machine
//!   without either runs Jadpo all the same.
//! - **On a Mac** ([`mac`]) it is CoreBluetooth, through `btleplug`.
//!   macOS keeps Matter's service for its own apps unless Apple's
//!   developer profile is installed ([`HINT`]).
//!
//! What a radio nearby sends is a stranger's until the passcode has opened
//! a session: one device is tried at a time, each scan, connection and
//! message has a time limit and a size, and nothing it sends is shown.
//! Trouble on its connection ends that connection alone ([`Radio`]).
//! Matter's transport over Bluetooth, BTP, is rs-matter's ([`Btp`]).

use std::cell::{Cell, RefCell};
use std::time::Duration;

use rs_matter::error::{Error, ErrorCode};
use rs_matter::transport::network::btp::Btp;
use rs_matter::transport::network::mdns::CommissionableFilter;
use rs_matter::transport::network::{Address, BtAddr, NetworkReceive, NetworkSend};
use rs_matter::utils::futures::{Either, select};
use rs_matter::utils::timers::Timer;

#[cfg(target_os = "linux")]
mod bluez;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod none;
mod rig;

#[cfg(target_os = "linux")]
use bluez as system;
#[cfg(target_os = "macos")]
use mac as system;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use none as system;

/// Whose Bluetooth a controller uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Bluetooth {
    /// This machine's.
    #[default]
    System,
    /// The virtual devices listening at these addresses, for the tests of a
    /// machine without any ([`rig`]).
    Rig(Vec<std::net::SocketAddr>),
}

enum Machine {
    System(system::Machine),
    Rig(rig::Machine),
}

impl Machine {
    async fn open(bluetooth: &Bluetooth, joins: bool) -> Result<Machine, String> {
        match bluetooth {
            Bluetooth::System => system::Machine::open(joins).await.map(Machine::System),
            Bluetooth::Rig(devices) => Ok(Machine::Rig(rig::Machine::open(devices))),
        }
    }

    /// The next device matching `filter` that isn't among `tried`, however
    /// long it takes.
    async fn next(
        &self,
        filter: &CommissionableFilter,
        tried: &[BtAddr],
    ) -> Result<BtAddr, String> {
        match self {
            Machine::System(machine) => machine.next(filter, tried).await,
            Machine::Rig(machine) => machine.next(filter, tried).await,
        }
    }

    /// Connects to `device` and carries `btp`'s messages until the
    /// connection ends.
    async fn talk(&self, device: BtAddr, btp: &Btp) -> Result<(), String> {
        match self {
            Machine::System(machine) => machine.talk(device, btp).await,
            Machine::Rig(machine) => machine.talk(device, btp).await,
        }
    }

    /// Stops scanning, and lets go of the device it `talked` to.
    async fn rest(&self, talked: Option<BtAddr>) {
        match self {
            Machine::System(machine) => machine.rest(talked).await,
            Machine::Rig(_) => {}
        }
    }
}

/// How long a message waits for the one before it to go. A device that
/// takes none would otherwise hold up every other device's, which share
/// the way out.
const SEND_SECS: u64 = 5;

/// How long a search that can't run waits before it tries again.
const AGAIN_SECS: u64 = 5;

/// How long letting go of a device may take.
const REST_SECS: u64 = 5;

/// The longest value Bluetooth carries, which a frame of BTP fits.
const FRAME_MAX: usize = 512;

/// What to know when a device isn't found or doesn't answer over
/// Bluetooth, beside the reason.
#[cfg(target_os = "macos")]
pub(crate) const HINT: Option<&str> = Some(
    "macOS keeps Matter's Bluetooth service for its own apps unless Apple's \"Bluetooth Central Matter Client Developer Mode\" profile is installed; without it, add the device to Apple Home and share it from there",
);
#[cfg(not(target_os = "macos"))]
pub(crate) const HINT: Option<&str> = None;

/// Whether a pairing looks over Bluetooth for a connection that `joins`
/// devices to a network, or doesn't. Without credentials to give, a device
/// found is refused `no_network`, which is worth looking for on Linux
/// where Bluetooth is on already; a Mac may ask its user first.
fn looks(bluetooth: &Bluetooth, joins: bool) -> bool {
    joins || cfg!(target_os = "linux") || *bluetooth != Bluetooth::System
}

/// The controller's end of Matter's transport over Bluetooth, which lives
/// as long as it does: messages to and from the one device being paired.
///
/// It shares the way in with the network and the Thread radio, so trouble
/// on a connection ends that connection alone, and the next begins afresh.
pub(crate) struct Radio {
    bluetooth: Bluetooth,
    btp: Btp,
    /// The device a connection is open to.
    open: Cell<Option<BtAddr>>,
    /// Told that the connection is in trouble, which ends it.
    broken: (async_channel::Sender<()>, async_channel::Receiver<()>),
    /// The trouble a test gives the connection.
    #[cfg(test)]
    trouble: Cell<Option<ErrorCode>>,
}

impl Radio {
    pub(crate) fn new(bluetooth: Bluetooth) -> Radio {
        Radio {
            bluetooth,
            btp: Btp::new(),
            open: Cell::new(None),
            broken: async_channel::bounded(1),
            #[cfg(test)]
            trouble: Cell::new(None),
        }
    }

    /// Begins a connection to `device`, which lasts until what this gives
    /// is dropped, and leaves nothing to the next.
    fn begin(&self, device: BtAddr) -> Conversation<'_> {
        self.end();
        while self.broken.1.try_recv().is_ok() {}
        self.btp.set_initiator(true);
        self.open.set(Some(device));
        Conversation(self)
    }

    fn end(&self) {
        self.open.set(None);
        self.btp.reset();
    }

    async fn hear(&self, buffer: &mut [u8]) -> Result<(usize, BtAddr), Error> {
        #[cfg(test)]
        if let Some(trouble) = self.trouble.take() {
            return Err(trouble.into());
        }
        self.btp.recv(buffer).await
    }
}

/// A connection to a device, over once this is dropped.
struct Conversation<'a>(&'a Radio);

impl Drop for Conversation<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

impl NetworkSend for &Radio {
    /// Sends to the device a connection is open to. To any other, or once
    /// the connection has ended, the message is dropped at once: the way
    /// out is every device's.
    async fn send_to(&mut self, data: &[u8], addr: Address) -> Result<(), Error> {
        let to = addr.btp().ok_or(ErrorCode::NoNetworkInterface)?;
        if self.open.get() != Some(to) {
            return Err(ErrorCode::NoNetworkInterface.into());
        }
        let mut sending = core::pin::pin!(self.btp.send(data, to));
        match select(&mut sending, Timer::after_secs(SEND_SECS)).await {
            Either::First(sent) => sent,
            Either::Second(()) => Err(ErrorCode::TxTimeout.into()),
        }
    }
}

impl NetworkReceive for &Radio {
    async fn wait_available(&mut self) -> Result<(), Error> {
        self.btp.wait_available().await
    }

    async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
        loop {
            if let Ok((length, from)) = self.hear(buffer).await {
                return Ok((length, Address::Btp(from)));
            }
            self.end();
            let _ = self.broken.0.try_send(());
        }
    }
}

/// What a [`Nearby`] does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Resting,
    /// Scanning for the next device not tried yet.
    Looking,
    /// Connected to a device, carrying its messages.
    Talking(BtAddr),
}

/// One pairing's use of Bluetooth: [`Nearby::run`], polled beside the
/// pairing, does what the pairing last asked for.
pub(crate) struct Nearby<'a> {
    radio: &'a Radio,
    filter: CommissionableFilter,
    /// Whether the connection has a network to give, so Bluetooth may be
    /// turned on for it.
    joins: bool,
    doing: Cell<Doing>,
    changed: (async_channel::Sender<()>, async_channel::Receiver<()>),
    quiet: (async_channel::Sender<()>, async_channel::Receiver<()>),
    lost: (async_channel::Sender<()>, async_channel::Receiver<()>),
    found: Cell<Option<BtAddr>>,
    tried: RefCell<Vec<BtAddr>>,
    /// Whether a scan has run.
    looked: Cell<bool>,
    /// Why the last scan or connection ended.
    trouble: RefCell<Option<String>>,
}

impl<'a> Nearby<'a> {
    pub(crate) fn new(radio: &'a Radio, filter: CommissionableFilter, joins: bool) -> Nearby<'a> {
        Nearby {
            radio,
            filter,
            joins,
            doing: Cell::new(Doing::Resting),
            changed: async_channel::bounded(1),
            quiet: async_channel::bounded(1),
            lost: async_channel::bounded(1),
            found: Cell::new(None),
            tried: RefCell::default(),
            looked: Cell::new(false),
            trouble: RefCell::default(),
        }
    }

    /// Looks for a device not tried yet from now on.
    pub(crate) fn look(&self) {
        if looks(&self.radio.bluetooth, self.joins) {
            self.set(Doing::Looking);
        }
    }

    /// The device found, if one has been, which isn't found again.
    pub(crate) fn take(&self) -> Option<BtAddr> {
        let found = self.found.take()?;
        self.tried.borrow_mut().push(found);
        Some(found)
    }

    /// Lets `device`, tried already, be found again.
    pub(crate) fn again(&self, device: BtAddr) {
        self.tried.borrow_mut().retain(|tried| *tried != device);
        // A scan under way leaves it out still.
        let _ = self.changed.0.try_send(());
    }

    /// How many devices were tried.
    pub(crate) fn tried(&self) -> usize {
        self.tried.borrow().len()
    }

    /// Connects to `device`, and carries its messages until
    /// [`Nearby::rest`] or the connection ends. Resolves once messages may
    /// go; `false` when the connection ended first.
    pub(crate) async fn talk(&self, device: BtAddr) -> bool {
        while self.lost.1.try_recv().is_ok() {}
        self.trouble.replace(None);
        self.set(Doing::Talking(device));
        loop {
            if self.radio.open.get() == Some(device)
                && self.radio.btp.is_session_established(device)
            {
                return true;
            }
            let mut lost = core::pin::pin!(self.lost());
            if let Either::First(()) = select(&mut lost, Timer::after_millis(20)).await {
                return false;
            }
        }
    }

    /// Resolves once the connection [`Nearby::talk`] opened has ended.
    pub(crate) async fn lost(&self) {
        let _ = self.lost.1.recv().await;
        // Said to whoever asks next too.
        let _ = self.lost.0.try_send(());
    }

    /// Stops scanning, and lets go of the device it is connected to.
    pub(crate) fn rest(&self) {
        self.set(Doing::Resting);
    }

    /// As [`Nearby::rest`], resolving once it has, or after
    /// [`REST_SECS`] at most.
    pub(crate) async fn close(&self) {
        if self.doing.get() == Doing::Resting {
            return;
        }
        while self.quiet.1.try_recv().is_ok() {}
        self.rest();
        let mut quiet = core::pin::pin!(self.quiet.1.recv());
        let _ = select(&mut quiet, Timer::after_secs(REST_SECS)).await;
    }

    /// Whether a scan ran, whatever it found.
    pub(crate) fn looked(&self) -> bool {
        self.looked.get()
    }

    /// Why the last scan couldn't run, or the last connection ended.
    pub(crate) fn trouble(&self) -> Option<String> {
        self.trouble.borrow().clone()
    }

    fn set(&self, doing: Doing) {
        if self.doing.replace(doing) != doing {
            let _ = self.changed.0.try_send(());
        }
    }

    /// Does what the pairing asks for, for as long as it is polled.
    pub(crate) async fn run(&self) {
        let mut machine: Option<Machine> = None;
        loop {
            // What it is told from here on ends what it does now.
            while self.changed.1.try_recv().is_ok() {}
            let doing = self.doing.get();
            {
                let mut work = core::pin::pin!(self.work(doing, &mut machine));
                let mut changed = core::pin::pin!(self.changed.1.recv());
                let _ = select(&mut work, &mut changed).await;
            }
            if let (Some(machine), true) = (&machine, doing != Doing::Resting) {
                let talked = match doing {
                    Doing::Talking(device) => Some(device),
                    Doing::Resting | Doing::Looking => None,
                };
                let mut resting = core::pin::pin!(machine.rest(talked));
                let _ = select(&mut resting, Timer::after_secs(REST_SECS)).await;
            }
            let _ = self.quiet.0.try_send(());
        }
    }

    async fn work(&self, doing: Doing, machine: &mut Option<Machine>) {
        match doing {
            Doing::Resting => {}
            Doing::Looking => self.looking(machine).await,
            Doing::Talking(device) => {
                let ended = match machine {
                    Some(machine) => self.talking(machine, device).await,
                    None => "Bluetooth stopped".to_string(),
                };
                self.trouble.replace(Some(ended));
                let _ = self.lost.0.try_send(());
            }
        }
        core::future::pending().await
    }

    async fn looking(&self, machine: &mut Option<Machine>) {
        loop {
            let using = match machine {
                Some(using) => Ok(using),
                None => Machine::open(&self.radio.bluetooth, self.joins)
                    .await
                    .map(|opened| machine.insert(opened)),
            };
            let why = match using {
                Ok(using) => {
                    self.looked.set(true);
                    let tried = self.tried.borrow().clone();
                    match using.next(&self.filter, &tried).await {
                        Ok(device) => {
                            self.found.set(Some(device));
                            return;
                        }
                        Err(why) => {
                            *machine = None;
                            why
                        }
                    }
                }
                Err(why) => why,
            };
            log::info!("matter: Bluetooth wasn't searched: {why}");
            self.trouble.replace(Some(why));
            Timer::after_secs(AGAIN_SECS).await;
        }
    }

    /// Carries `device`'s messages, and says why it ended.
    async fn talking(&self, machine: &Machine, device: BtAddr) -> String {
        let _conversation = self.radio.begin(device);
        let mut broken = core::pin::pin!(self.radio.broken.1.recv());
        let mut talk = core::pin::pin!(machine.talk(device, &self.radio.btp));
        match select(&mut broken, &mut talk).await {
            Either::First(_) => "the Bluetooth connection to the device failed".to_string(),
            Either::Second(Ok(())) => "the device stopped answering over Bluetooth".to_string(),
            Either::Second(Err(why)) => why,
        }
    }
}

/// `work`, or `late` once `limit` has passed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn within<T>(
    limit: Duration,
    late: &str,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let limit = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
    let mut work = core::pin::pin!(work);
    match select(&mut work, Timer::after_millis(limit)).await {
        Either::First(done) => done,
        Either::Second(()) => Err(late.to_string()),
    }
}

/// A connection to a device's Matter service, as the system's Bluetooth
/// gives it.
trait Link {
    /// The connection's ATT MTU, where the system says it.
    fn mtu(&self) -> Option<u16>;
    /// Writes to the characteristic the device reads, C1, and waits until
    /// the device has it.
    async fn write(&self, value: &[u8]) -> Result<(), String>;
    /// Asks for what the device writes, on C2.
    async fn subscribe(&self) -> Result<(), String>;
}

/// Carries `btp`'s messages to and from `device` over `link`, until either
/// ends: the first write is the handshake, which the device answers once
/// it is asked for what it writes. `said` is each value it writes, none
/// left out, or why the connection ended, which its end says too.
async fn carry(
    btp: &Btp,
    device: BtAddr,
    link: &impl Link,
    said: &mut (impl futures_lite::Stream<Item = Result<Vec<u8>, String>> + Unpin),
) -> Result<(), String> {
    use futures_lite::StreamExt as _;
    use rs_matter::transport::network::btp::C2_MAX_LEN;
    use rs_matter::utils::futures::{Either3, select3};

    let broke = |error: Error| {
        format!(
            "the device broke Matter's Bluetooth protocol, rs-matter error {}",
            error.code() as u32
        )
    };
    let mtu = link.mtu();
    let mut frame = [0u8; FRAME_MAX];
    let length = btp.process_outgoing(mtu, &mut frame).map_err(broke)?;
    link.write(frame.get(..length).unwrap_or_default()).await?;
    link.subscribe().await?;
    let incoming = async {
        while let Some(value) = said.next().await {
            let value = value?;
            if value.is_empty() {
                continue;
            }
            if value.len() > C2_MAX_LEN {
                return Err("the device sent more at once than Matter allows".to_string());
            }
            btp.process_incoming(mtu, device, &value).map_err(broke)?;
        }
        Err("the device closed its Bluetooth connection".to_string())
    };
    let outgoing = async {
        loop {
            let length = btp.process_outgoing(mtu, &mut frame).map_err(broke)?;
            if length == 0 {
                btp.wait_outgoing().await;
            } else {
                link.write(frame.get(..length).unwrap_or_default()).await?;
            }
        }
    };
    let mut incoming = core::pin::pin!(incoming);
    let mut outgoing = core::pin::pin!(outgoing);
    let mut idle = core::pin::pin!(btp.wait_timeout());
    match select3(&mut incoming, &mut outgoing, &mut idle).await {
        Either3::First(ended) | Either3::Second(ended) => ended,
        Either3::Third(()) => Ok(()),
    }
}

/// What the fuzz target `matter` drives (`crate::fuzzing`).
pub(crate) mod fuzzed {
    use futures_lite::stream;
    use rs_matter::transport::network::MAX_RX_PACKET_SIZE;
    use rs_matter::transport::network::btp::AdvData;

    use futures_lite::future::{block_on, or, poll_once};

    use super::{BtAddr, Btp, FRAME_MAX, Link, carry};

    const DEVICE: BtAddr = BtAddr([0, 0, 0, 0, 0, 1]);
    const MTU: Option<u16> = Some(247);

    /// The discriminator an advertisement of Matter's service names.
    pub fn advertised(data: &[u8]) -> Option<u16> {
        AdvData::parse_service_data(data).map(|said| said.discriminator())
    }

    /// A device that takes whatever it is sent.
    struct Taking;

    impl Link for Taking {
        fn mtu(&self) -> Option<u16> {
            MTU
        }

        async fn write(&self, _value: &[u8]) -> Result<(), String> {
            Ok(())
        }

        async fn subscribe(&self) -> Result<(), String> {
            Ok(())
        }
    }

    /// The length of each message the values `said` make, up to the one
    /// that ends the connection.
    pub fn nearby(said: &[&[u8]]) -> Vec<usize> {
        let btp = Btp::new();
        btp.set_initiator(true);
        let mut lengths = Vec::new();
        let values = said.iter().map(|value| Ok(value.to_vec()));
        // Each is taken before the next is said, as a controller does.
        let mut said = std::pin::pin!(stream::unfold(values, |mut values| async {
            futures_lite::future::yield_now().await;
            values.next().map(|value| (value, values))
        }));
        let hears = async {
            let mut message = vec![0u8; MAX_RX_PACKET_SIZE];
            while let Ok((length, _)) = btp.recv(&mut message).await {
                lengths.push(length);
            }
        };
        let carried = async {
            let _ = carry(&btp, DEVICE, &Taking, &mut said).await;
        };
        block_on(or(hears, carried));
        lengths
    }

    /// The values a device says `messages` in, its answer to the handshake
    /// first; none when it can't at once, as when one follows a message so
    /// long that it waits for an acknowledgement, which comes with time.
    pub fn nearby_frames(messages: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let (controller, device) = (Btp::new(), Btp::new());
        controller.set_initiator(true);
        let mut frame = [0u8; FRAME_MAX];
        let mut said = Vec::new();
        // One way, then the other, until neither has more to say.
        let mut settle = |said: &mut Vec<Vec<u8>>| {
            loop {
                let asked = controller.process_outgoing(MTU, &mut frame).ok()?;
                if asked > 0 {
                    let value = frame.get(..asked)?;
                    device.process_incoming(MTU, DEVICE, value).ok()?;
                }
                let answered = device.process_outgoing(MTU, &mut frame).ok()?;
                if answered > 0 {
                    let value = frame.get(..answered)?;
                    controller.process_incoming(MTU, DEVICE, value).ok()?;
                    said.push(value.to_vec());
                }
                if asked + answered == 0 {
                    return Some(());
                }
            }
        };
        if settle(&mut said).is_none() {
            return Vec::new();
        }
        for message in messages {
            let mut heard = vec![0u8; MAX_RX_PACKET_SIZE];
            let sent = block_on(poll_once(device.send(message, DEVICE)));
            if !matches!(sent, Some(Ok(()))) || settle(&mut said).is_none() {
                return Vec::new();
            }
            let heard = block_on(poll_once(controller.recv(&mut heard)));
            if !matches!(heard, Some(Ok(_))) {
                return Vec::new();
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use futures_lite::future::{block_on, or};
    use rs_matter::transport::network::ChainedNetwork;

    use super::*;

    const DEVICE: BtAddr = BtAddr([0, 0, 0, 0, 0, 1]);
    const CONTROLLER: BtAddr = BtAddr([0, 0, 0, 0, 0, 2]);

    /// What the device at the other end of a [`Wire`] does.
    #[derive(Clone, Copy, PartialEq)]
    enum Plays {
        /// Matter's transport, by rs-matter's own device side.
        Along,
        /// It takes no writes.
        Refuses,
        /// It answers the handshake with this many bytes of nothing.
        Noise(usize),
        /// It closes the connection once it is listened to.
        Leaves,
    }

    /// A connection to a device in this process.
    struct Wire {
        plays: Plays,
        device: Rc<Btp>,
        say: async_channel::Sender<Result<Vec<u8>, String>>,
        listened: Cell<bool>,
    }

    type Said = async_channel::Receiver<Result<Vec<u8>, String>>;

    impl Wire {
        fn new(plays: Plays) -> (Wire, Said) {
            let (say, said) = async_channel::unbounded();
            let wire = Wire {
                plays,
                device: Rc::new(Btp::new()),
                say,
                listened: Cell::new(false),
            };
            (wire, said)
        }

        /// The device's own half: what it says, once it is listened to.
        async fn device(&self) {
            let mut frame = [0u8; FRAME_MAX];
            loop {
                let length = if self.listened.get() {
                    self.device
                        .process_outgoing(self.mtu(), &mut frame)
                        .unwrap()
                } else {
                    0
                };
                if length == 0 {
                    Timer::after_millis(2).await;
                } else {
                    self.say.send(Ok(frame[..length].to_vec())).await.unwrap();
                }
            }
        }
    }

    impl Link for Wire {
        fn mtu(&self) -> Option<u16> {
            Some(247)
        }

        async fn write(&self, value: &[u8]) -> Result<(), String> {
            match self.plays {
                Plays::Refuses => Err("it isn't allowed".to_string()),
                Plays::Along => {
                    self.device
                        .process_incoming(self.mtu(), CONTROLLER, value)
                        .unwrap();
                    Ok(())
                }
                Plays::Noise(_) | Plays::Leaves => Ok(()),
            }
        }

        async fn subscribe(&self) -> Result<(), String> {
            self.listened.set(true);
            match self.plays {
                Plays::Noise(length) => {
                    let _ = self.say.send(Ok(vec![0xFF; length])).await;
                }
                Plays::Leaves => {
                    self.say.close();
                }
                Plays::Along | Plays::Refuses => {}
            }
            Ok(())
        }
    }

    fn controller() -> Btp {
        let btp = Btp::new();
        btp.reset();
        btp.set_initiator(true);
        btp
    }

    /// How the connection to a device that `plays` so ends.
    fn ends(plays: Plays) -> String {
        let btp = controller();
        let (wire, said) = Wire::new(plays);
        let mut said = std::pin::pin!(said);
        block_on(carry(&btp, DEVICE, &wire, &mut said)).unwrap_err()
    }

    #[test]
    fn messages_go_both_ways_in_parts() {
        let btp = controller();
        let (wire, said) = Wire::new(Plays::Along);
        let mut said = std::pin::pin!(said);
        let work = async {
            let asked: Vec<u8> = (0..1000).map(|at| at as u8).collect();
            while !btp.is_session_established(DEVICE) {
                Timer::after_millis(2).await;
            }
            btp.send(&asked, DEVICE).await.unwrap();
            let mut heard = [0u8; 1280];
            let (length, from) = wire.device.recv(&mut heard).await.unwrap();
            assert_eq!((&heard[..length], from), (&asked[..], CONTROLLER));

            let answered: Vec<u8> = asked.iter().rev().copied().collect();
            wire.device.send(&answered, CONTROLLER).await.unwrap();
            let (length, from) = btp.recv(&mut heard).await.unwrap();
            assert_eq!((&heard[..length], from), (&answered[..], DEVICE));
        };
        let carried = async {
            let ended = carry(&btp, DEVICE, &wire, &mut said).await;
            panic!("the connection ended: {ended:?}");
        };
        block_on(or(work, or(carried, wire.device())));
    }

    #[test]
    fn a_device_that_breaks_the_protocol_is_let_go_of() {
        assert_eq!(ends(Plays::Refuses), "it isn't allowed");
        assert!(ends(Plays::Noise(20)).contains("broke Matter's Bluetooth protocol"));
        assert!(ends(Plays::Noise(400)).contains("more at once than Matter allows"));
        assert!(ends(Plays::Leaves).contains("closed its Bluetooth connection"));
    }

    /// A message for a device no connection is open to is dropped at once,
    /// so it can't hold up what goes to the others.
    #[test]
    fn only_the_device_being_paired_is_sent_to() {
        block_on(async {
            let radio = Radio::new(Bluetooth::default());
            let began = std::time::Instant::now();
            let sent = (&radio).send_to(b"hello", Address::Btp(DEVICE)).await;
            assert!(sent.is_err());
            radio.open.set(Some(CONTROLLER));
            let sent = (&radio).send_to(b"hello", Address::Btp(DEVICE)).await;
            assert!(sent.is_err());
            assert!(began.elapsed() < Duration::from_secs(1));
        });
    }

    /// Trouble on one Bluetooth connection ends that connection, and what
    /// comes another way is heard all the same.
    #[test]
    fn trouble_over_bluetooth_leaves_the_other_ways_be() {
        /// A network with a message for the controller.
        struct Other;

        impl NetworkReceive for Other {
            async fn wait_available(&mut self) -> Result<(), Error> {
                Ok(())
            }

            async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
                buffer[..5].copy_from_slice(b"hello");
                Ok((5, Address::new()))
            }
        }

        let radio = Radio::new(Bluetooth::default());
        let conversation = radio.begin(DEVICE);
        radio.trouble.set(Some(ErrorCode::StdIoError));
        let mut ways = ChainedNetwork::new(Address::is_btp, &radio, Other);
        let mut heard = [0u8; 8];
        let (length, _) = block_on(ways.recv_from(&mut heard)).unwrap();
        assert_eq!(&heard[..length], b"hello");
        assert_eq!(radio.trouble.take(), None);
        assert_eq!(radio.open.get(), None);
        assert!(radio.broken.1.try_recv().is_ok());
        drop(conversation);

        let next = radio.begin(CONTROLLER);
        assert_eq!(radio.open.get(), Some(CONTROLLER));
        assert!(radio.broken.1.try_recv().is_err());
        drop(next);
        assert_eq!(radio.open.get(), None);
    }

    #[test]
    fn a_device_is_found_once() {
        let radio = Radio::new(Bluetooth::default());
        let nearby = Nearby::new(&radio, CommissionableFilter::default(), false);
        assert_eq!(nearby.take(), None);
        nearby.found.set(Some(DEVICE));
        assert_eq!(nearby.take(), Some(DEVICE));
        assert_eq!(nearby.take(), None);
        assert_eq!(nearby.tried(), 1);
    }

    /// A connection that ended is said to everyone who asks, and letting
    /// go of nothing takes no time.
    #[test]
    fn an_ended_connection_stays_ended() {
        block_on(async {
            let radio = Radio::new(Bluetooth::default());
            let nearby = Nearby::new(&radio, CommissionableFilter::default(), false);
            nearby.lost.0.try_send(()).unwrap();
            nearby.lost().await;
            nearby.lost().await;
            nearby.close().await;
        });
    }

    /// The fuzz target's seeds are heard as they were said, and one that
    /// can't be made is none and never waited for.
    #[test]
    fn a_devices_frames_carry_its_messages() {
        for messages in [vec![vec![7; 40]], vec![vec![1; 400], vec![2; 3]]] {
            let frames = fuzzed::nearby_frames(&messages);
            let said: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
            let lengths: Vec<usize> = messages.iter().map(Vec::len).collect();
            assert_eq!(fuzzed::nearby(&said), lengths);
        }
        assert!(fuzzed::nearby_frames(&[vec![1; 900], vec![2; 3]]).is_empty());
    }
}
