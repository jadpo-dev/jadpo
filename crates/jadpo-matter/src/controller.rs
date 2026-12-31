//! The controller (area 11, "How the Matter controller works"; chunk
//! MT3): the server holding a fabric runs one, on a thread of its own,
//! which pairs devices onto the fabric one at a time and takes them off
//! it again.
//!
//! It owns rs-matter's node, the fabric's keys, a UDP socket, mDNS
//! (Bonjour on a Mac, rs-matter's own responder on Linux) and, for a
//! device out of its box, Bluetooth ([`crate::bluetooth`]). Requests arrive
//! over a channel ([`Controller::pair`], [`Controller::remove`]) and what
//! happens to each pairing leaves over another ([`Happening`]), which the
//! runtime turns into the device's record and its events.
//!
//! A pairing runs the steps area 11 lists, rs-matter's own requests made
//! one at a time so Jadpo's checks come between them:
//!
//! 1. **Finding.** `_matterc._udp` is searched for the code's
//!    discriminator, and Bluetooth beside it, and each device that answers
//!    is tried in turn, those on the network first.
//! 2. **Opening.** The code's passcode opens a PASE session. A device
//!    that doesn't know it can't complete the exchange, so a device
//!    claiming another's discriminator gets no further.
//! 3. **The fail-safe** is armed for [`FAIL_SAFE_SECS`].
//! 4. **Attestation.** The device's certificates, its answer to a fresh
//!    nonce and its basic information's vendor and product ids go to
//!    [`crate::attestation::verify`]; a device that fails isn't given a
//!    certificate.
//! 5. **Its certificate.** The device's certificate request must be signed
//!    by the key it holds and, with the session's challenge, by its
//!    attested certificate's key, so the key the certificate is issued for
//!    is the attested device's. The certificate is issued with the node id
//!    the runtime gave, no end date, and CaseAdminSubject Jadpo's own node,
//!    the one access-list entry Jadpo writes.
//! 6. **Reading** its endpoints and basic information, still under the
//!    fail-safe, so a device whose answers don't read leaves as it came.
//! 7. **Joining** the network `wifi:` or `thread:` names, for a device
//!    found over Bluetooth ([`joining`], chunks MT8 and MT9).
//! 8. **CASE and `CommissioningComplete`**, which ends the fail-safe, then
//!    the fabric's label, which is no reason to fail when the device
//!    refuses it.
//!
//! Until `CommissioningComplete` is sent a failure, a cancel or the
//! server stopping disarms the fail-safe, so the device drops the
//! certificate at once; a device that can't be reached drops it when the
//! fail-safe passes. After it is sent the device keeps the certificate,
//! and a pairing that fails there says so ([`Happening::Failed`]'s
//! `holds`), so the runtime removes it.
//!
//! The pairing code never leaves this module: it is held in memory that
//! is wiped when it is dropped, shown by `Debug` as redacted and named by
//! no error. The Wi-Fi network's name and password are held the same way
//! ([`crate::wifi`]).
//!
//! A paired device's window is opened for another app the same way, with a
//! code of its own that only whoever asked is given ([`sharing`], chunk
//! MT11).
//!
//! Beside the pairings it keeps a subscription on each device it is told
//! to watch ([`Controller::watch`]), and says what each reports and when
//! one stops answering ([`subscriptions`], chunk MT6).

use core::num::NonZeroU8;
use core::pin::pin;
use std::collections::VecDeque;
use std::mem::MaybeUninit;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration as StdDuration;

use async_io::Async;
use rs_matter::basic_info::BasicInfoConfig;
use rs_matter::cert::MAX_CERT_TLV_AND_ASN1_LEN;
use rs_matter::cert::r#gen::VALID_FOREVER;
use rs_matter::crypto::{CanonAeadKeyRef, CanonPkcSecretKeyRef, Crypto, default_crypto};
use rs_matter::dm::clusters::decl::basic_information::BasicInformationClient as _;
use rs_matter::dm::clusters::decl::descriptor::DescriptorClient as _;
use rs_matter::dm::clusters::decl::general_commissioning::{
    CommissioningErrorEnum, GeneralCommissioningClient as _,
};
use rs_matter::dm::clusters::decl::operational_credentials::{
    CertificateChainTypeEnum, NodeOperationalCertStatusEnum, OperationalCredentialsClient as _,
};
use rs_matter::error::{Error, ErrorCode};
use rs_matter::im::{IMStatusCode, ImClient as _};
use rs_matter::onboard::noc::NocGenerator;
use rs_matter::sc::ExchangeInitiator as _;
use rs_matter::sc::pase::{Spake2pVerifierPassword, Spake2pVerifierPasswordRef};
use rs_matter::tlv::{FromTLV as _, OctetStr, TLVElement, TLVTag};
use rs_matter::transport::exchange::Exchange;
use rs_matter::transport::network::mdns::{CommissionableFilter, MdnsBrowseMatch, MdnsBrowseQuery};
use rs_matter::transport::network::{Address, BtAddr, ChainedNetwork, NoNetwork};
use rs_matter::transport::proto::im::InvokeSenderSlot;
use rs_matter::transport::session::SessionMode;
use rs_matter::utils::futures::{Coalesce, Either, select, select3};
use rs_matter::utils::init::InitMaybeUninit;
use rs_matter::utils::timers::{Duration, Timer};
use rs_matter::{BasicCommData, Matter};
use zeroize::Zeroizing;

use crate::attestation::{self, Evidence, NONCE_LEN};
use crate::bluetooth::{Bluetooth, Nearby, Radio};
use crate::device::{self, Description, DeviceReport, EndpointReport, Network};
use crate::mdns::Place;
use crate::mesh::{Carrier, Mesh};
use crate::thread::ThreadDataset;
use crate::tlv::Tlv;
use crate::wifi::Wifi;
use crate::{Fabric, TrustStore};

pub(crate) mod answers;
mod happenings;
mod joining;
mod pase;
mod sharing;
pub(crate) mod subscriptions;
mod tries;
mod ways;

pub use sharing::{ShareRequest, Shared, SharingCode, WINDOW_SECS};
pub use subscriptions::{Reported, Watch};

use answers::{Invoked, Read};
pub use happenings::Happenings;
use happenings::Teller;
use subscriptions::Watching;
use tries::{Part, Steady, Tries, kept_running};

/// How long a device's fail-safe is armed for: the pairing undoes itself
/// unless it finishes within this (area 11, "Pairing, step by step").
pub const FAIL_SAFE_SECS: u16 = 60;

/// How long finding a device by its discriminator goes on.
pub const FIND_SECS: u64 = 30;

/// How long finding goes on for another device advertising the same
/// discriminator once those found didn't open: longer than
/// looking up one that no longer answers takes, so another is still found.
const FIND_AGAIN_SECS: u64 = 12;

/// The most devices one pairing tries its passcode on. A manual code names
/// four bits of the discriminator, so a few devices may share them; more
/// than this is something making them up.
const DEVICES_TRIED: usize = 16;

/// How long finding the device and opening its session may take in all,
/// before the last try begins: a pairing waits for the one before it.
const OPEN_SECS: u64 = 120;

/// How long the runtime has to keep that a pairing is about to complete.
const KEEP_SECS: u64 = 15;

/// The most pairings that wait their turn, and the most calls, removals
/// and other requests that wait to be taken up.
const PAIRINGS_WAITING: usize = 32;
const REQUESTS_WAITING: usize = 256;

/// The most calls that wait for one device, behind the one it is
/// answering.
const CALLS_WAITING: usize = 32;

/// How long each step waits for a device that has stopped answering,
/// over what rs-matter's own retransmissions wait.
const STEP_SECS: u64 = 30;

/// How long a device has at each of its addresses to answer the first message
/// of a pairing: a little over how long rs-matter goes on sending it. After
/// that rs-matter spends as long again telling the device that the pairing is
/// off, which one that never answered needn't hear.
const ANSWER_SECS: u64 = 11;

/// How long a stopping controller gives a device to disarm.
const DISARM_SECS: u64 = 8;

/// How long a stopping controller's thread has to end: a pairing's step
/// under way, then its device disarmed, and a little more.
const STOP_SECS: u64 = STEP_SECS + DISARM_SECS + 2;

/// How many CASE attempts follow the device's certificate: the first
/// regularly races the device announcing itself.
const CASE_ATTEMPTS: u32 = 3;

/// The endpoint every device's own clusters are on.
const ROOT: u16 = 0;

/// The clusters whose feature maps a record keeps: those `Matter.Cluster`
/// names (area 19, "Matter types").
pub const KNOWN_CLUSTERS: [u32; 10] = [
    0x0006, 0x0008, 0x002F, 0x0090, 0x0091, 0x009C, 0x0201, 0x0204, 0x0402, 0x0405,
];

// ---------------------------------------------------------------------------
// What the controller is given and says.

/// What a controller runs with.
pub struct Config {
    pub fabric: Fabric,
    /// `label:`, what other apps show for this one among a device's
    /// controllers.
    pub label: String,
    /// `interface:`, the network interface devices are found on.
    pub interface: Option<String>,
    /// `test_devices: true`.
    pub test_devices: bool,
    /// `wifi:`, the Wi-Fi network a device out of its box is given.
    pub wifi: Option<Wifi>,
    /// `thread:`, the Thread network such a device is given.
    pub thread: Option<ThreadDataset>,
    /// Whose Bluetooth finds that device: this machine's, but for a test.
    pub bluetooth: Bluetooth,
    /// The network of Jadpo's own Thread radio, when it has one.
    pub mesh: Option<Arc<dyn Mesh>>,
    pub trust: TrustStore,
}

impl core::fmt::Debug for Config {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Config")
            .field("fabric", &self.fabric)
            .field("label", &self.label)
            .field("interface", &self.interface)
            .field("test_devices", &self.test_devices)
            .field("wifi", &self.wifi)
            .field("thread", &self.thread)
            .field("bluetooth", &self.bluetooth)
            .finish_non_exhaustive()
    }
}

/// A pairing code, read: the passcode and the discriminator. Never shown.
#[derive(Clone)]
pub struct Code {
    passcode: Zeroizing<u32>,
    discriminator: Discriminator,
}

impl Code {
    pub fn new(passcode: u32, discriminator: Discriminator) -> Code {
        Code {
            passcode: Zeroizing::new(passcode),
            discriminator,
        }
    }

    pub fn discriminator(&self) -> Discriminator {
        self.discriminator
    }
}

impl core::fmt::Debug for Code {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Code")
            .field("passcode", &"<redacted>")
            .field("discriminator", &self.discriminator)
            .finish()
    }
}

/// The discriminator a code names: all twelve bits from a QR code, the
/// upper four from a manual code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discriminator {
    Long(u16),
    Short(u8),
}

impl Discriminator {
    fn filter(self) -> CommissionableFilter {
        let mut filter = CommissionableFilter::default();
        match self {
            Discriminator::Long(long) => filter.discriminator = Some(long),
            Discriminator::Short(short) => filter.short_discriminator = Some(short),
        }
        filter
    }

    /// The number shown for it: the twelve-bit one, or the four bits.
    pub fn shown(self) -> u16 {
        match self {
            Discriminator::Long(long) => long,
            Discriminator::Short(short) => u16::from(short),
        }
    }
}

/// One pairing to run.
#[derive(Debug)]
pub struct PairRequest {
    /// The pairing's id, as the runtime gave it.
    pub pairing: [u8; 16],
    /// The node id the device is given, which the runtime took from the
    /// fabric's next.
    pub node_id: u64,
    pub code: Code,
}

/// A step of a pairing, as the runtime keeps it in the pairing's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Finding,
    Opening,
    Attesting,
    Issuing,
    Reading,
    /// A device found over Bluetooth is given this network, the one
    /// `wifi:` or `thread:` names, its fail-safe armed again for as long as
    /// joining takes; or needs this one, and the connection has none to give
    /// it, which fails the pairing before its certificate.
    Joining(Network),
    /// `CommissioningComplete` is about to be sent: from here a device
    /// may hold the fabric's certificate for good, so the controller waits
    /// until the runtime has kept this ([`Handle::keeps`]).
    Completing,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Finding => "finding",
            Step::Opening => "opening",
            Step::Attesting => "attesting",
            Step::Issuing => "issuing",
            Step::Reading => "reading",
            Step::Joining(_) => "joining",
            Step::Completing => "completing",
        }
    }
}

/// Why a pairing failed: `Matter.PairingRefusal`'s values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    WrongCode,
    Attestation,
    TestDevice,
    Revoked,
    NoNetwork,
    Refused,
    TimedOut,
    Interrupted,
}

impl Refusal {
    pub fn name(self) -> &'static str {
        match self {
            Refusal::NotFound => "not_found",
            Refusal::WrongCode => "wrong_code",
            Refusal::Attestation => "attestation",
            Refusal::TestDevice => "test_device",
            Refusal::Revoked => "revoked",
            Refusal::NoNetwork => "no_network",
            Refusal::Refused => "refused",
            Refusal::TimedOut => "timed_out",
            Refusal::Interrupted => "interrupted",
        }
    }
}

/// What happens to a pairing, in order, and to a device watched.
#[derive(Clone, Debug, PartialEq)]
pub enum Happening {
    /// It started `step`; the device's fail-safe, once armed, passes at
    /// `fail_safe_until`, in seconds since 1970. `bluetooth` says the
    /// device is reached over Bluetooth.
    Step {
        pairing: [u8; 16],
        step: Step,
        fail_safe_until: Option<u64>,
        bluetooth: bool,
    },
    /// The device joined: what it said of itself, the authority its
    /// certificates end at and the certificate it was issued, Matter TLV.
    Paired {
        pairing: [u8; 16],
        node_id: u64,
        report: Box<DeviceReport>,
        authority: String,
        certificate: Vec<u8>,
    },
    /// It didn't. `detail` is for the log, never naming the code; `holds`
    /// says the device may hold the fabric's certificate even so, since
    /// `CommissioningComplete` was sent; `route` that the device's
    /// addresses were all on a network this machine has no route to.
    Failed {
        pairing: [u8; 16],
        node_id: u64,
        refusal: Refusal,
        detail: String,
        holds: bool,
        route: bool,
    },
    /// A device watched reported: `clusters` as the report gave them, none
    /// when it only said that the device answers, and `description`, what
    /// the device says it is now without its feature maps, in a
    /// subscription's first report and when it changes after. The
    /// controller had it at `received_at_ms`, in milliseconds since 1970.
    Reported {
        node_id: u64,
        received_at_ms: i64,
        clusters: Vec<Reported>,
        description: Option<Description>,
    },
    /// A device watched has gone without a report for longer than it said
    /// it would, and doesn't answer. It is still tried.
    Unreachable { node_id: u64 },
    /// A device watched no longer holds the fabric, as it said over its
    /// operational session: it was reset, or another app removed Jadpo. It
    /// is watched no longer.
    Left { node_id: u64 },
    /// Part of the controller stopped, `what` it does, and is started
    /// again: `why`, for the log.
    Trouble { what: &'static str, why: String },
}

/// How a removal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// The device forgot the fabric when told to.
    Removed,
    /// It no longer held it, as it said over its operational session:
    /// another app removed Jadpo.
    Left,
    /// It didn't answer, or what did didn't prove to be it.
    Unreachable,
}

/// What a call asks of one of a device's endpoints (area 11, "Commands,
/// reads and writes"; chunk MT5): the numbers the data model gives its
/// cluster, command and attribute, and the values as TLV carries them.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    /// Sends one of the cluster's commands, its fields by their ids.
    Invoke {
        endpoint: u16,
        cluster: u32,
        command: u32,
        fields: Vec<(u8, Tlv)>,
    },
    /// Sets one attribute.
    Write {
        endpoint: u16,
        cluster: u32,
        attribute: u32,
        value: Tlv,
    },
    /// Reads every attribute of the cluster on the endpoint.
    Read { endpoint: u16, cluster: u32 },
}

/// How a call went.
#[derive(Clone, Debug, PartialEq)]
pub enum Answered {
    /// A command or write the device did.
    Done,
    /// A read's attributes by id, as the device sent them, every chunk
    /// read; a list sent in pieces is whole.
    Attributes(Vec<(u32, Tlv)>),
    /// The device refused it, with its interaction-model status code:
    /// `0x87` a constraint error, `0x81` a command it doesn't have,
    /// `0x86` an attribute it doesn't have, `0x88` one it won't let be
    /// written, `0xC3` a cluster the endpoint doesn't have (or, for a
    /// read, an endpoint the device doesn't have). It did nothing.
    Status(u8),
    /// No session could be opened, or nothing was sent: it surely did
    /// nothing.
    Unreachable,
    /// It was sent and no answer came within the time: it may have acted.
    Lost,
}

/// How many calls run at once, each to a device of its own.
const ASKING_AT_ONCE: usize = 16;

/// One call queued for the controller's thread, answered once: as it
/// went, or, dropped unanswered as the controller stops, as `Lost` once
/// it was sent and `Unreachable` before.
struct Ask {
    node_id: u64,
    asking: Asking,
    /// When its time is up, its wait for its turn counted.
    ends: std::time::Instant,
    sent: core::cell::Cell<bool>,
    answer: Option<async_channel::Sender<Answered>>,
}

impl Ask {
    /// Whether it is still worth sending: its caller still waits for it,
    /// and its time isn't up.
    fn wanted(&self) -> bool {
        self.answer
            .as_ref()
            .is_some_and(|answer| !answer.is_closed())
            && std::time::Instant::now() < self.ends
    }

    fn answer(mut self, answered: Answered) {
        if let Some(answer) = self.answer.take() {
            let _ = answer.try_send(answered);
        }
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            let _ = answer.try_send(if self.sent.get() {
                Answered::Lost
            } else {
                Answered::Unreachable
            });
        }
    }
}

enum Request {
    Pair(PairRequest),
    Remove {
        node_id: u64,
        answer: async_channel::Sender<Removal>,
    },
    Route {
        node_id: u64,
        answer: async_channel::Sender<Option<bool>>,
    },
    Describe {
        node_id: u64,
        answer: async_channel::Sender<Description>,
    },
    Share {
        request: ShareRequest,
        answer: async_channel::Sender<Shared>,
    },
}

/// Why a controller couldn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartError(pub String);

impl core::fmt::Display for StartError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StartError {}

/// A running controller. Dropping it stops it.
pub struct Controller {
    pairs: async_channel::Sender<Request>,
    others: async_channel::Sender<Request>,
    asks: async_channel::Sender<Ask>,
    watches: async_channel::Sender<Watching>,
    keeps: async_channel::Sender<Kept>,
    placings: async_channel::Sender<Placing>,
    heard: Heard,
    happenings: Happenings,
    stopping: Arc<AtomicBool>,
    failing: Arc<AtomicU8>,
    stop: async_channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl core::fmt::Debug for Controller {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Controller").finish_non_exhaustive()
    }
}

impl Controller {
    /// Starts a controller for `config`'s fabric, on a thread of its own.
    pub fn start(config: Config) -> Result<Controller, StartError> {
        let (pairs, pair_requests) = async_channel::bounded(PAIRINGS_WAITING);
        let (others, other_requests) = async_channel::bounded(REQUESTS_WAITING);
        let (asks, ask_requests) = async_channel::bounded(REQUESTS_WAITING);
        // The runtime's own, one for each device it holds.
        let (watches, watch_requests) = async_channel::unbounded();
        // One answer for the one pairing under way.
        let (keeps, kept) = async_channel::bounded(1);
        let (placings, placing) = async_channel::bounded(REQUESTS_WAITING);
        let heard = Heard::default();
        let hearing = heard.clone();
        let (happened, happenings) = happenings::channel();
        let (stop, stopped) = async_channel::bounded(1);
        let (ready, started) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopping);
        let failing = Arc::new(AtomicU8::new(0));
        let fails = Arc::clone(&failing);
        // rs-matter's futures are large: its own tests run them on 16 MiB.
        let thread = std::thread::Builder::new()
            .name("jadpo-matter".to_string())
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let lines = Lines {
                    pairs: pair_requests,
                    others: other_requests,
                    asks: ask_requests,
                    watches: watch_requests,
                    kept,
                    placings: placing,
                    heard: hearing,
                    happened,
                    stopped,
                    stopping: flag,
                    failing: fails,
                };
                run(config, lines, &ready);
            })
            .map_err(|error| {
                StartError(format!("the controller's thread didn't start: {error}"))
            })?;
        match started.recv_timeout(StdDuration::from_secs(10)) {
            Ok(Ok(())) => Ok(Controller {
                pairs,
                others,
                asks,
                watches,
                keeps,
                placings,
                heard,
                happenings,
                stopping,
                failing,
                stop,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err(StartError(
                "the controller didn't start within 10 seconds".to_string(),
            )),
        }
    }

    /// Queues `request`, which runs once those before it have, as
    /// [`Handle::pair`] does.
    pub fn pair(&self, request: PairRequest) -> bool {
        self.handle().pair(request)
    }

    /// Takes the device with node id `node_id` off the fabric, beside any
    /// pairing under way.
    pub async fn remove(&self, node_id: u64) -> Removal {
        self.handle().remove(node_id).await
    }

    /// Whether this machine has a route to the device with node id
    /// `node_id`, by its radio or over IP: `None` when it can't be found at
    /// all.
    pub async fn route(&self, node_id: u64) -> Option<bool> {
        self.handle().route(node_id).await
    }

    /// Sends `asking` to the device with node id `node_id`, as
    /// [`Handle::ask`] does.
    pub async fn ask(&self, node_id: i64, asking: Asking, timeout_ms: u64) -> Answered {
        self.handle().ask(node_id, asking, timeout_ms).await
    }

    /// Keeps a subscription on a device, as [`Handle::watch`] does.
    pub fn watch(&self, watch: Watch) -> bool {
        self.handle().watch(watch)
    }

    /// Watches the device with node id `node_id` no longer.
    pub fn unwatch(&self, node_id: u64) -> bool {
        self.handle().unwatch(node_id)
    }

    /// Reads what the device with node id `node_id` is, as
    /// [`Handle::describe`] does.
    pub async fn describe(&self, node_id: u64) -> Option<Description> {
        self.handle().describe(node_id).await
    }

    /// Opens a paired device's window for another app, as
    /// [`Handle::share`] does.
    pub async fn share(&self, request: ShareRequest) -> Shared {
        self.handle().share(request).await
    }

    /// A handle that asks it from any thread, for as long as it runs.
    pub fn handle(&self) -> Handle {
        Handle {
            pairs: self.pairs.clone(),
            others: self.others.clone(),
            asks: self.asks.clone(),
            watches: self.watches.clone(),
            keeps: self.keeps.clone(),
            placings: self.placings.clone(),
            heard: self.heard.clone(),
            happenings: self.happenings.clone(),
        }
    }

    /// What happens to each pairing and each device watched, for one
    /// reader.
    pub fn happenings(&self) -> Happenings {
        self.happenings.clone()
    }

    /// Whether it still runs: one that has stopped by itself answers
    /// nothing more, and another is started in its place.
    pub fn running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    /// Whether what carries its messages or finds its devices keeps
    /// failing: it ended more than once in a row and hasn't run for a
    /// minute since.
    pub fn failing(&self) -> bool {
        self.failing.load(Ordering::SeqCst) != 0
    }

    /// Stops it: a pairing under way is cancelled, its device disarmed
    /// and reported [`Refusal::Interrupted`], and the thread ends. It
    /// blocks until then, at most [`STOP_SECS`].
    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = self.stop.try_send(());
        self.pairs.close();
        self.others.close();
        self.asks.close();
        self.watches.close();
        self.placings.close();
        let Some(thread) = self.thread.take() else {
            return;
        };
        let ends = std::time::Instant::now() + StdDuration::from_secs(STOP_SECS);
        while !thread.is_finished() {
            if std::time::Instant::now() >= ends {
                log::warn!("matter: the controller hasn't stopped in {STOP_SECS} seconds");
                return;
            }
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = thread.join();
    }
}

/// A [`Controller`]'s requests, sent from any thread; each answers as a
/// stopped controller would once it stops.
#[derive(Clone)]
pub struct Handle {
    pairs: async_channel::Sender<Request>,
    others: async_channel::Sender<Request>,
    asks: async_channel::Sender<Ask>,
    watches: async_channel::Sender<Watching>,
    keeps: async_channel::Sender<Kept>,
    placings: async_channel::Sender<Placing>,
    heard: Heard,
    happenings: Happenings,
}

/// Who asks which devices are on the radio's network, and waits.
type Placing = std::sync::mpsc::SyncSender<OnRadio>;

/// The devices on the network of the controller's radio, by node id, and
/// whether each is reached through the radio now: one found over IP too may
/// be reached there.
pub type OnRadio = std::collections::BTreeMap<u64, bool>;

/// Whether the runtime kept that a pairing is about to complete.
struct Kept {
    pairing: [u8; 16],
    kept: bool,
}

/// What is known of each device watched beside its reports, by node id.
#[derive(Clone, Default)]
struct Heard(Arc<std::sync::Mutex<std::collections::BTreeMap<u64, Last>>>);

/// When a device last reported, in milliseconds since 1970, a report that
/// only says it is there too; and whether what answers for it has said
/// since that it holds none of the fabric.
#[derive(Clone, Copy, Default)]
struct Last {
    at: Option<i64>,
    disowned: bool,
}

impl Heard {
    fn now(&self, node_id: u64) {
        if let Ok(mut heard) = self.0.lock() {
            heard.insert(
                node_id,
                Last {
                    at: Some(now_unix_ms()),
                    disowned: false,
                },
            );
        }
    }

    /// Whether this is the first it says so since it was last heard.
    fn disowned(&self, node_id: u64) -> bool {
        let Ok(mut heard) = self.0.lock() else {
            return false;
        };
        let last = heard.entry(node_id).or_default();
        !core::mem::replace(&mut last.disowned, true)
    }

    fn get(&self, node_id: u64) -> Last {
        self.0
            .lock()
            .ok()
            .and_then(|heard| heard.get(&node_id).copied())
            .unwrap_or_default()
    }

    fn forget(&self, node_id: u64) {
        if let Ok(mut heard) = self.0.lock() {
            heard.remove(&node_id);
        }
    }
}

impl core::fmt::Debug for Handle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct(core::any::type_name::<Self>())
            .finish_non_exhaustive()
    }
}

impl Handle {
    /// Queues `request`; `false` when the controller has stopped, or has
    /// [`PAIRINGS_WAITING`] waiting already.
    pub fn pair(&self, request: PairRequest) -> bool {
        self.pairs.try_send(Request::Pair(request)).is_ok()
    }

    /// Keeps a subscription on `watch`'s device from now on, in place of
    /// any it was watched with before, saying what it reports and whether
    /// it answers as [`Happening`]s; `false` when the controller has
    /// stopped.
    pub fn watch(&self, watch: Watch) -> bool {
        self.watches.try_send(Watching::Start(watch)).is_ok()
    }

    /// Watches the device with node id `node_id` no longer.
    pub fn unwatch(&self, node_id: u64) -> bool {
        self.watches.try_send(Watching::Stop(node_id)).is_ok()
    }

    /// When the device with node id `node_id` last reported, in
    /// milliseconds since 1970, a report that only says it is there too;
    /// `None` for one not watched, or not heard since it was.
    pub fn heard(&self, node_id: u64) -> Option<i64> {
        self.heard.get(node_id).at
    }

    /// Whether what answers at the address of the device with node id
    /// `node_id`, which doesn't open a session, says that it holds none of
    /// this fabric. Nothing signs that, so it only hints at why a device
    /// doesn't answer: it was reset, or something else answers for it.
    pub fn disowned(&self, node_id: u64) -> bool {
        self.heard.get(node_id).disowned
    }

    /// Answers [`Step::Completing`] of `pairing`: whether it is kept, so
    /// that a device that joins from here on is known of whatever happens.
    /// The controller waits for this, and undoes the pairing without it.
    pub fn keeps(&self, pairing: [u8; 16], kept: bool) {
        let _ = self.keeps.force_send(Kept { pairing, kept });
    }

    /// Reads what the device with node id `node_id` is now, as it was read
    /// when it paired: `None` when it doesn't answer.
    pub async fn describe(&self, node_id: u64) -> Option<Description> {
        let (answer, answered) = async_channel::bounded(1);
        self.others
            .try_send(Request::Describe { node_id, answer })
            .ok()?;
        answered.recv().await.ok()
    }

    /// What happens to each pairing and each device watched, for one
    /// reader.
    pub fn happenings(&self) -> Happenings {
        self.happenings.clone()
    }

    /// Takes the device with node id `node_id` off the fabric.
    pub async fn remove(&self, node_id: u64) -> Removal {
        let (answer, answered) = async_channel::bounded(1);
        if self
            .others
            .try_send(Request::Remove { node_id, answer })
            .is_err()
        {
            return Removal::Unreachable;
        }
        answered.recv().await.unwrap_or(Removal::Unreachable)
    }

    /// Opens the pairing window of a paired device for another app, with a
    /// code made for it alone, in place of one Jadpo opened before. The
    /// code is given here and kept nowhere; a window whose asker has gone
    /// before it opens isn't opened.
    pub async fn share(&self, request: ShareRequest) -> Shared {
        let (answer, answered) = async_channel::bounded(1);
        if self
            .others
            .try_send(Request::Share { request, answer })
            .is_err()
        {
            return Shared::Unreachable;
        }
        answered.recv().await.unwrap_or(Shared::Unreachable)
    }

    /// Whether this machine has a route to the device with node id
    /// `node_id`, by its radio or over IP: `None` when it can't be found at
    /// all.
    pub async fn route(&self, node_id: u64) -> Option<bool> {
        let (answer, answered) = async_channel::bounded(1);
        self.others
            .try_send(Request::Route { node_id, answer })
            .ok()?;
        answered.recv().await.ok().flatten()
    }

    /// The devices on the radio's network and which of them it reaches, by
    /// the sessions there are and, for a device with none, the way one would
    /// be opened first. It sends nothing and opens nothing, and blocks for
    /// at most `within`: `None` when the controller hasn't said by then, or
    /// has stopped.
    pub fn on_radio(&self, within: StdDuration) -> Option<OnRadio> {
        let (answer, answered) = std::sync::mpsc::sync_channel(1);
        self.placings.try_send(answer).ok()?;
        answered.recv_timeout(within).ok()
    }

    /// Sends `asking` to the device with node id `node_id` over its
    /// operational session, waiting at most `timeout_ms` in all, its turn
    /// and the session opened included. Calls to one device go in the order
    /// asked, [`CALLS_WAITING`] at most waiting for the one before them;
    /// calls to different devices don't wait on each other until
    /// [`ASKING_AT_ONCE`] are under way. One whose caller has gone, its
    /// future dropped, is never sent if it hadn't been.
    pub async fn ask(&self, node_id: i64, asking: Asking, timeout_ms: u64) -> Answered {
        let Ok(node_id) = u64::try_from(node_id) else {
            return Answered::Unreachable;
        };
        let (answer, answered) = async_channel::bounded(1);
        let ask = Ask {
            node_id,
            asking,
            ends: std::time::Instant::now() + StdDuration::from_millis(timeout_ms),
            sent: core::cell::Cell::new(false),
            answer: Some(answer),
        };
        if let Err(refused) = self.asks.try_send(ask) {
            // Answered before it is dropped, so it says nothing more.
            refused.into_inner().answer(Answered::Unreachable);
            return Answered::Unreachable;
        }
        answered.recv().await.unwrap_or(Answered::Lost)
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Lines {
    pairs: async_channel::Receiver<Request>,
    others: async_channel::Receiver<Request>,
    asks: async_channel::Receiver<Ask>,
    watches: async_channel::Receiver<Watching>,
    kept: async_channel::Receiver<Kept>,
    placings: async_channel::Receiver<Placing>,
    heard: Heard,
    happened: Teller,
    stopped: async_channel::Receiver<()>,
    stopping: Arc<AtomicBool>,
    /// The bit of each [`Part`] that keeps failing.
    failing: Arc<AtomicU8>,
}

// ---------------------------------------------------------------------------
// The thread.

/// The node's own commissioning details: a passcode drawn at random and
/// never shown, for a window that is never opened, since the controller
/// answers no one's pairing.
fn own_comm() -> BasicCommData {
    let mut bytes = [0u8; 4];
    let _ = getrandom::fill(&mut bytes);
    let passcode = 1 + u32::from_le_bytes(bytes) % 99_999_997;
    BasicCommData {
        password: Spake2pVerifierPassword::new_from_ref(Spake2pVerifierPasswordRef::new(
            &passcode.to_le_bytes(),
        )),
        discriminator: 0,
    }
}

/// What the controller's own node says of itself, were anyone to ask.
fn own_details(vendor_id: u16) -> BasicInfoConfig<'static> {
    BasicInfoConfig {
        vid: vendor_id,
        pid: 1,
        hw_ver: 1,
        hw_ver_str: "1",
        sw_ver: 1,
        sw_ver_str: env!("CARGO_PKG_VERSION"),
        serial_no: "jadpo",
        unique_id: "jadpo",
        vendor_name: "Jadpo",
        product_name: "Jadpo",
        device_name: "Jadpo",
        ..rs_matter::dm::devices::test::TEST_DEV_DET
    }
}

/// A node that attests nothing: the controller is never paired.
struct NoAttestation;

static NO_KEY: [u8; 32] = [0; 32];
static NO_PUBLIC_KEY: [u8; 65] = [0; 65];

impl rs_matter::attest::DeviceAttestation for NoAttestation {
    fn cert_declaration(&self) -> &[u8] {
        &[]
    }
    fn pai(&self) -> &[u8] {
        &[]
    }
    fn dac(&self) -> &[u8] {
        &[]
    }
    fn dac_pub_key(&self) -> rs_matter::crypto::CanonPkcPublicKeyRef<'_> {
        rs_matter::crypto::CanonPkcPublicKeyRef::new(&NO_PUBLIC_KEY)
    }
    fn dac_priv_key(&self) -> CanonPkcSecretKeyRef<'_> {
        CanonPkcSecretKeyRef::new(&NO_KEY)
    }
}

fn run(config: Config, lines: Lines, ready: &std::sync::mpsc::Sender<Result<(), StartError>>) {
    let socket = match socket() {
        Ok(socket) => socket,
        Err(error) => {
            let _ = ready.send(Err(StartError(format!(
                "the controller's UDP socket didn't open: {error}"
            ))));
            return;
        }
    };
    let port = socket.get_ref().local_addr().map_or(0, |addr| addr.port());
    let mdns = match crate::mdns::Mdns::open(config.interface.as_deref()) {
        Ok(mdns) => mdns,
        // A machine may have its radio alone.
        Err(_) if config.mesh.is_some() && config.interface.is_none() => {
            crate::mdns::Mdns::nowhere()
        }
        Err(error) => {
            let _ = ready.send(Err(StartError(error)));
            return;
        }
    };
    let details = own_details(config.fabric.vendor_id());
    let attestation = NoAttestation;
    let mut slot: Box<MaybeUninit<Matter<'_>>> = Box::new_uninit();
    let matter: &Matter<'_> = slot.init_with(Matter::init(
        &details,
        own_comm().into(),
        &attestation,
        port,
    ));
    let crypto = default_crypto(
        rand_core::UnwrapErr(getrandom::SysRng),
        CanonPkcSecretKeyRef::new(&NO_KEY),
    );
    let fabric = &config.fabric;
    let installed = matter.with_state(|state| {
        state
            .fabrics
            .add(
                &crypto,
                CanonPkcSecretKeyRef::new(fabric.noc_key()),
                fabric.root_certificate(),
                fabric.operational_certificate(),
                fabric.intermediate_certificate(),
                Some(CanonAeadKeyRef::new(fabric.ipk())),
                fabric.vendor_id(),
                fabric.node_id(),
            )
            .map(|added| added.fab_idx())
    });
    let fab_idx = match installed {
        Ok(fab_idx) => fab_idx,
        Err(error) => {
            let _ = ready.send(Err(StartError(format!(
                "the fabric's certificates didn't install: {error:?}"
            ))));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    let radio = Radio::new(config.bluetooth.clone());
    let mesh = Carrier::new(config.mesh.clone());
    let node = Node {
        matter,
        crypto: &crypto,
        fab_idx,
        config: &config,
        lines: &lines,
        mdns: &mdns,
        radio: &radio,
        mesh: &mesh,
        nearby: core::cell::Cell::new(false),
        removing: std::cell::RefCell::default(),
        ways: std::cell::RefCell::new(ways::Ways::new(std::time::Instant::now())),
        replaced: ways::Replaced::default(),
        doubted: ways::Doubted::default(),
    };
    futures_lite::future::block_on(async {
        let over_ip = Tries::new(&lines.happened, &lines.failing, Part::Network);
        let mut transport = pin!(kept_running(
            &lines.happened,
            &lines.failing,
            Part::Messages,
            || {
                // Messages to a device out of its box go over Bluetooth, and
                // those to one on Jadpo's own Thread network by its radio.
                let out = ChainedNetwork::new(crate::mesh::by_radio, &mesh, &socket);
                let heard = Steady::new(&socket, &over_ip);
                let heard = ChainedNetwork::new(crate::mesh::by_radio, &mesh, heard);
                matter.run(
                    &crypto,
                    ChainedNetwork::new(Address::is_btp, &radio, out),
                    ChainedNetwork::new(Address::is_btp, &radio, heard),
                    NoNetwork,
                )
            }
        ));
        let mut discovery = pin!(kept_running(
            &lines.happened,
            &lines.failing,
            Part::Discovery,
            || { mdns.run_beside(&mesh, matter, &crypto) }
        ));
        let mut registered = pin!(mesh.find(matter));
        let mut finding = pin!(select(&mut discovery, &mut registered));
        let mut work = pin!(node.work());
        // `work` alone ends, when the controller is stopped.
        let _ = select3(&mut transport, &mut finding, &mut work).await;
    });
}

/// The controller's UDP socket: IPv6 and IPv4 both, on a port the system
/// picks.
fn socket() -> std::io::Result<Async<UdpSocket>> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0)).into())?;
    Async::new_nonblocking(socket.into())
}

struct Node<'a, C: Crypto> {
    matter: &'a Matter<'a>,
    crypto: &'a C,
    fab_idx: NonZeroU8,
    config: &'a Config,
    lines: &'a Lines,
    mdns: &'a crate::mdns::Mdns,
    radio: &'a Radio,
    mesh: &'a Carrier,
    /// Whether the pairing under way reaches its device over Bluetooth.
    nearby: core::cell::Cell<bool>,
    /// The devices being removed now, whose sessions their subscriptions
    /// leave alone: a device says it is leaving before it answers.
    removing: std::cell::RefCell<Vec<u64>>,
    /// What has come of the ways to each device (chunk MT14).
    ways: std::cell::RefCell<ways::Ways>,
    replaced: ways::Replaced,
    doubted: ways::Doubted,
}

impl<C: Crypto> Node<'_, C> {
    /// Pairings one at a time, beside removals and route checks, calls and
    /// subscriptions, until the controller is stopped.
    async fn work(&self) -> Result<(), Error> {
        let mut pairing = pin!(self.pairings());
        // Removals end when the controller stops; a pairing under way
        // still has its device to disarm.
        let mut others = pin!(async {
            // A device that doesn't answer its removal doesn't hold up the
            // next's.
            let others = futures_lite::future::zip(
                self.others(),
                futures_lite::future::zip(self.others(), self.others()),
            );
            let _ = futures_lite::future::zip(
                futures_lite::future::zip(others, self.asks()),
                futures_lite::future::zip(
                    self.subscriptions(),
                    futures_lite::future::zip(self.moves(), self.placings()),
                ),
            )
            .await;
            core::future::pending::<Result<(), Error>>().await
        });
        let mut stopped = pin!(self.lines.stopped.recv());
        // A stop ends removals at once, but a pairing under way first
        // disarms its device.
        match select(select(&mut pairing, &mut others).coalesce(), &mut stopped).await {
            Either::First(_) => {}
            Either::Second(_) => {
                let _ = select(
                    &mut pairing,
                    Timer::after(Duration::from_secs(DISARM_SECS + STEP_SECS)),
                )
                .await;
            }
        }
        Ok(())
    }

    async fn pairings(&self) -> Result<(), Error> {
        loop {
            let Ok(request) = self.lines.pairs.recv().await else {
                return Ok(());
            };
            let Request::Pair(request) = request else {
                continue;
            };
            if self.lines.stopping.load(Ordering::SeqCst) {
                self.failed(
                    &request,
                    Refusal::Interrupted,
                    "the server is stopping",
                    false,
                    false,
                );
                continue;
            }
            self.pair(&request).await;
        }
    }

    async fn others(&self) -> Result<(), Error> {
        loop {
            match self.lines.others.recv().await {
                Err(_) => return Ok(()),
                Ok(Request::Remove { node_id, answer }) => {
                    let removal = self.remove(node_id).await;
                    let _ = answer.send(removal).await;
                }
                Ok(Request::Route { node_id, answer }) => {
                    let route = self.route(node_id).await;
                    let _ = answer.send(route).await;
                }
                Ok(Request::Describe { node_id, answer }) => {
                    // Dropped unanswered, it is `None`.
                    if let Some(description) = self.describe(node_id).await {
                        let _ = answer.send(description).await;
                    }
                }
                Ok(Request::Share { request, answer }) => {
                    let shared = self.share(&request, || !answer.is_closed()).await;
                    let _ = answer.send(shared).await;
                }
                Ok(Request::Pair(_)) => {}
            }
        }
    }

    fn tell(&self, happening: Happening) {
        self.lines.happened.tell(happening);
    }

    fn step(&self, request: &PairRequest, step: Step, fail_safe_until: Option<u64>) {
        self.tell(Happening::Step {
            pairing: request.pairing,
            step,
            fail_safe_until,
            bluetooth: self.nearby.get(),
        });
    }

    fn failed(
        &self,
        request: &PairRequest,
        refusal: Refusal,
        detail: &str,
        holds: bool,
        route: bool,
    ) {
        log::info!(
            "matter: pairing of node {:016X} failed, {}: {detail}",
            request.node_id,
            refusal.name()
        );
        self.tell(Happening::Failed {
            pairing: request.pairing,
            node_id: request.node_id,
            refusal,
            detail: detail.to_string(),
            holds,
            route,
        });
    }

    /// Resolves once the controller is stopping.
    async fn cancelled(&self) {
        loop {
            if self.lines.stopping.load(Ordering::SeqCst) {
                return;
            }
            Timer::after(Duration::from_millis(100)).await;
        }
    }

    /// `work`, unless the controller stops or `secs` pass first: for work
    /// that opens no exchange on a session, which may be dropped part way.
    async fn cancellable<T>(
        &self,
        secs: u64,
        work: impl core::future::Future<Output = Result<T, Error>>,
    ) -> Result<T, Failure> {
        let mut work = pin!(work);
        let mut stop = pin!(self.cancelled());
        let mut late = pin!(Timer::after(Duration::from_secs(secs)));
        match select3(&mut work, &mut stop, &mut late).await {
            rs_matter::utils::futures::Either3::First(Ok(value)) => Ok(value),
            rs_matter::utils::futures::Either3::First(Err(error)) => Err(Failure::Matter(error)),
            rs_matter::utils::futures::Either3::Second(()) => Err(Failure::Stopped),
            rs_matter::utils::futures::Either3::Third(()) => Err(Failure::Late),
        }
    }

    /// `work`, an exchange on a session, unless `secs` pass first; a stop
    /// is seen before it starts and after it ends, never part way, since
    /// rs-matter closes a session whose exchange is dropped with a message
    /// still unacknowledged, and the device's fail-safe is disarmed on it.
    async fn bounded<T>(
        &self,
        secs: u64,
        work: impl core::future::Future<Output = Result<T, Error>>,
    ) -> Result<T, Failure> {
        if self.lines.stopping.load(Ordering::SeqCst) {
            return Err(Failure::Stopped);
        }
        let mut work = pin!(work);
        let mut late = pin!(Timer::after(Duration::from_secs(secs)));
        let done = match select(&mut work, &mut late).await {
            Either::First(Ok(value)) => Ok(value),
            Either::First(Err(error)) => Err(Failure::Matter(error)),
            Either::Second(()) => Err(Failure::Late),
        };
        if self.lines.stopping.load(Ordering::SeqCst) {
            return Err(Failure::Stopped);
        }
        done
    }

    // --- pairing -----------------------------------------------------------

    async fn pair(&self, request: &PairRequest) {
        log::info!(
            "matter: pairing node {:016X}, discriminator {}",
            request.node_id,
            request.code.discriminator.shown()
        );
        self.nearby.set(false);
        let nearby = Nearby::new(
            self.radio,
            request.code.discriminator.filter(),
            self.gives_a_network(),
        );
        let pairing = async {
            let mut pase = None;
            let outcome = self.pair_steps(request, &nearby, &mut pase).await;
            if let Err(ended) = &outcome
                && let Some(session) = pase
            {
                if !ended.holds {
                    self.disarm(session).await;
                }
                self.end_pase(session);
            }
            nearby.close().await;
            outcome
        };
        // Bluetooth is run beside the steps that use it, and never ends
        // before them.
        let bluetooth = async {
            nearby.run().await;
            core::future::pending().await
        };
        match futures_lite::future::or(pairing, bluetooth).await {
            Ok(paired) => self.tell(paired),
            Err(Ended {
                refusal,
                detail,
                holds,
                route,
            }) => self.failed(request, refusal, &detail, holds, route),
        }
    }

    async fn pair_steps(
        &self,
        request: &PairRequest,
        nearby: &Nearby<'_>,
        pase: &mut Option<u32>,
    ) -> Result<Happening, Ended> {
        // 1. Finding, and 2. opening: each device that answered, until one
        // opens. A manual code's discriminator is four bits, so devices
        // that aren't the one meant often share it: one that doesn't open,
        // for its passcode or for want of an answer, is left out of the
        // next search, which goes on a few seconds more (chunk MT3).
        self.step(request, Step::Finding, None);
        let now = std::time::Instant::now;
        let mut until = now() + StdDuration::from_secs(FIND_SECS);
        let ends = now() + StdDuration::from_secs(OPEN_SECS);
        let mut tried: Vec<u64> = Vec::new();
        // Why, of the devices tried, the one that says most didn't open: that
        // another then doesn't answer takes nothing from a wrong code.
        let mut refused: Option<(Unopened, Ended)> = None;
        // Those the passcode wasn't tried on, asked again once nothing new is
        // found.
        let mut held: pase::Held<Tried> = pase::Held::new();
        // Those that didn't answer at the addresses tried so far, and the rest
        // of their addresses: tried one at a time, a search before each, so
        // that one which is gone doesn't keep the one meant waiting.
        let mut unanswered: VecDeque<(u64, Vec<Address>)> = VecDeque::new();
        let mut opening = false;
        let session = loop {
            // Something may answer under a new name each time, or always be
            // busy, so all the searches and tries together end too.
            let due = if unanswered.is_empty() {
                held.due()
            } else {
                Some(now())
            };
            let full = tried.len() + nearby.tried() >= DEVICES_TRIED;
            if (now() >= ends || (due.is_none() && (full || now() >= until)))
                && let Some((_, ended)) = refused.take()
            {
                return Err(ended);
            }
            let found = if let Some(due) = due.filter(|_| full) {
                self.wait_until(due.min(ends)).await?;
                None
            } else {
                nearby.look();
                let until = due.unwrap_or(until).min(ends);
                match self
                    .find(request.code.discriminator, &tried, nearby, until)
                    .await
                {
                    Ok(found) => Some(found),
                    Err(ended) if ended.refusal == Refusal::NotFound => {
                        if due.is_none() {
                            return Err(refused.map_or(ended, |(_, ended)| ended));
                        }
                        None
                    }
                    Err(ended) => return Err(ended),
                }
            };
            let candidates = match found {
                Some(found) => found,
                None if now() >= ends => continue,
                None => match held.take(now()) {
                    Some(Tried::OnNetwork(id, addrs)) => Found::OnNetwork(vec![(id, addrs)]),
                    // Connected to only as a scan finds it.
                    Some(Tried::Nearby(device)) => {
                        nearby.again(device);
                        until = now() + StdDuration::from_secs(FIND_AGAIN_SECS);
                        continue;
                    }
                    None => match unanswered.pop_front() {
                        Some(device) => Found::OnNetwork(vec![device]),
                        None => continue,
                    },
                },
            };
            self.nearby.set(matches!(candidates, Found::Nearby(_)));
            if !opening {
                self.step(request, Step::Opening, None);
                opening = true;
            }
            let candidates = match candidates {
                Found::OnNetwork(candidates) => candidates,
                // Whatever keeps this one from opening, another nearby may
                // be the one meant.
                Found::Nearby(device) => {
                    match self.open_nearby(nearby, device, &request.code).await {
                        Ok(session) => break session,
                        Err(Unopened::Stopped) => return Err(Ended::stopped()),
                        Err(why) => {
                            if let Some(most) = why.asked_again() {
                                held.again(&Tried::Nearby(device), now(), most);
                            }
                            let mut ended = why.ended();
                            if why == Unopened::Unconnected
                                && let Some(trouble) = nearby.trouble()
                            {
                                ended.detail =
                                    joining::hinted(format!("{}: {trouble}", ended.detail));
                            }
                            if refused.as_ref().is_none_or(|(worst, _)| why >= *worst) {
                                refused = Some((why, ended));
                            }
                            until = now() + StdDuration::from_secs(FIND_AGAIN_SECS);
                            continue;
                        }
                    }
                }
            };
            nearby.rest();
            let mut untried = Vec::new();
            let mut silent = Vec::new();
            match self
                .open(&candidates, &request.code, ends, &mut untried, &mut silent)
                .await
            {
                Ok(session) => break session,
                Err(Unopened::Stopped) => return Err(Ended::stopped()),
                Err(why) => {
                    for (id, addrs) in candidates {
                        let again = untried.iter().find(|(untried, _)| *untried == id);
                        if let Some((_, most)) = again {
                            held.again(&Tried::OnNetwork(id, addrs), now(), *most);
                        } else if silent.contains(&id)
                            && let Some((_, rest)) = addrs.split_first()
                            && !rest.is_empty()
                        {
                            unanswered.push_back((id, rest.to_vec()));
                        }
                        if !tried.contains(&id) {
                            tried.push(id);
                        }
                    }
                    if refused.as_ref().is_none_or(|(worst, _)| why >= *worst) {
                        refused = Some((why, why.ended()));
                    }
                    until = now() + StdDuration::from_secs(FIND_AGAIN_SECS);
                }
            }
        };
        *pase = Some(session);

        // 3. The fail-safe.
        self.arm(session, FAIL_SAFE_SECS)
            .await
            .map_err(|failure| failure.ended("arming the fail-safe", Refusal::Refused))?;
        let fail_safe_until = now_unix() + u64::from(FAIL_SAFE_SECS);

        // 4. Attestation.
        self.step(request, Step::Attesting, Some(fail_safe_until));
        let attested = self.attest(session).await?;
        let network = if self.nearby.get() {
            self.needs(request, session, fail_safe_until).await?
        } else {
            None
        };

        // 5. Its certificate, with Jadpo's admin entry.
        self.step(request, Step::Issuing, Some(fail_safe_until));
        let certificate = self.issue(session, request.node_id, &attested.dac).await?;

        // 6. Its record.
        self.step(request, Step::Reading, Some(fail_safe_until));
        let report = self
            .read(session, &attested)
            .await
            .map_err(|failure| failure.ended("reading its endpoints", Refusal::Refused))?;

        // 7. Its network.
        let fail_safe_until = match network {
            Some(network) => self.join(request, nearby, session, network).await?,
            None => fail_safe_until,
        };

        // 8. CASE and CommissioningComplete, then its label.
        self.keep(request, fail_safe_until).await?;
        // One that has just joined takes a while to be found there.
        let found_by = network.map(|_| {
            now()
                + StdDuration::from_secs(fail_safe_until.saturating_sub(now_unix() + STEP_SECS / 2))
        });
        self.complete(request.node_id, found_by).await?;
        self.end_pase(session);
        *pase = None;
        self.label(request.node_id).await;

        log::info!(
            "matter: paired node {:016X}, {} endpoints",
            request.node_id,
            report.description.endpoints.len()
        );
        Ok(Happening::Paired {
            pairing: request.pairing,
            node_id: request.node_id,
            report: Box::new(report),
            authority: attested.authority,
            certificate,
        })
    }

    /// Each device advertising `discriminator` on the network, those this
    /// machine has no route to left out, and those in `tried` too; else the
    /// one `nearby` found, which comes first once one on the network was
    /// tried, so that others there can't keep it waiting; searched for
    /// until `until`.
    async fn find(
        &self,
        discriminator: Discriminator,
        tried: &[u64],
        nearby: &Nearby<'_>,
        until: std::time::Instant,
    ) -> Result<Found, Ended> {
        let query = MdnsBrowseQuery::Commissionable(discriminator.filter());
        let mut unroutable = false;
        loop {
            if self.lines.stopping.load(Ordering::SeqCst) {
                return Err(Ended::stopped());
            }
            let mut ids = Vec::new();
            let room = DEVICES_TRIED.saturating_sub(tried.len()).min(8);
            let searched = self
                .cancellable(
                    10,
                    self.matter.transport().browse(&query, 1_500, |found| {
                        if let MdnsBrowseMatch::Commissionable { id } = found
                            && ids.len() < room
                            && !tried.contains(&id)
                        {
                            ids.push(id);
                        }
                    }),
                )
                .await;
            if let Err(Failure::Stopped) = searched {
                return Err(Ended::stopped());
            }
            if !tried.is_empty()
                && let Some(device) = nearby.take()
            {
                return Ok(Found::Nearby(device));
            }
            let mut found = Vec::new();
            for (at, id) in ids.into_iter().enumerate() {
                if at > 0 && std::time::Instant::now() >= until {
                    break;
                }
                if let Ok(addrs) = self
                    .cancellable(8, self.matter.transport().resolve_commissionable_addrs(id))
                    .await
                {
                    let mut device = Vec::new();
                    for addr in addrs {
                        let addr = self.mesh.mark(addr);
                        if crate::mesh::by_radio(&addr) {
                            device.push(addr);
                            continue;
                        }
                        if self.mesh.is_own(&addr) {
                            continue;
                        }
                        match self.mdns.place(&addr) {
                            Place::Reached => device.push(addr),
                            Place::Unrouted => unroutable = true,
                            Place::Elsewhere => {}
                        }
                    }
                    if !device.is_empty() {
                        found.push((id, device));
                    }
                }
            }
            if !found.is_empty() {
                return Ok(Found::OnNetwork(found));
            }
            if let Some(device) = nearby.take() {
                return Ok(Found::Nearby(device));
            }
            if std::time::Instant::now() >= until {
                return Err(joining::not_found(
                    discriminator,
                    unroutable,
                    nearby,
                    self.gives_a_network(),
                ));
            }
        }
    }

    /// Resolves at `at`; an error when the server stops first.
    async fn wait_until(&self, at: std::time::Instant) -> Result<(), Ended> {
        let left = at.saturating_duration_since(std::time::Instant::now());
        let left = u64::try_from(left.as_millis()).unwrap_or(u64::MAX);
        let mut stop = pin!(self.cancelled());
        match select(&mut stop, Timer::after(Duration::from_millis(left))).await {
            Either::First(()) => Err(Ended::stopped()),
            Either::Second(()) => Ok(()),
        }
    }

    /// A PASE session with the first device the passcode opens. Each is
    /// tried at the first of its addresses: one that doesn't answer there is
    /// added to `silent`, and may at its next; one that refuses the passcode
    /// isn't asked again; and one it wasn't tried on is added to `untried`,
    /// with how often it may be asked again. No try begins after `ends` but
    /// the first.
    async fn open(
        &self,
        devices: &[(u64, Vec<Address>)],
        code: &Code,
        ends: std::time::Instant,
        untried: &mut Vec<(u64, usize)>,
        silent: &mut Vec<u64>,
    ) -> Result<u32, Unopened> {
        let mut worst = Unopened::Unanswered;
        let mut began = false;
        for (id, addrs) in devices {
            let Some(addr) = addrs.first() else {
                continue;
            };
            if began && std::time::Instant::now() >= ends {
                return Err(worst);
            }
            began = true;
            let crypto = pase::Bounded::new(self.crypto);
            let opening = self.cancellable(
                STEP_SECS,
                Exchange::establish_pase(self.matter, &crypto, *addr, *code.passcode),
            );
            let nothing = async {
                Timer::after(Duration::from_secs(ANSWER_SECS)).await;
                if crypto.derived() {
                    core::future::pending::<()>().await;
                }
                Err(Failure::Matter(ErrorCode::TxTimeout.into()))
            };
            match futures_lite::future::or(opening, nothing).await {
                Ok(session) => return Ok(session),
                Err(Failure::Stopped) => return Err(Unopened::Stopped),
                // The device answered at this address and then went quiet:
                // its other addresses reach the same device (chunk MT3).
                Err(Failure::Late) => {}
                // Nothing answers here: the device may at its next address.
                Err(Failure::Matter(error)) if error.is_peer_unresponsive() => silent.push(*id),
                Err(Failure::Matter(error)) => {
                    let why = unopened(&error, &crypto);
                    if let Some(most) = why.asked_again() {
                        untried.push((*id, most));
                    }
                    worst = worst.max(why);
                }
            }
        }
        Err(worst)
    }

    /// Has the runtime keep that the pairing is about to complete, before
    /// the device may hold the fabric's certificate for good, so that no
    /// device does without Jadpo knowing of it.
    async fn keep(&self, request: &PairRequest, fail_safe_until: u64) -> Result<(), Ended> {
        while self.lines.kept.try_recv().is_ok() {}
        self.step(request, Step::Completing, Some(fail_safe_until));
        let answered = self
            .cancellable(KEEP_SECS, async {
                loop {
                    match self.lines.kept.recv().await {
                        Ok(answer) if answer.pairing == request.pairing => return Ok(answer.kept),
                        Ok(_) => {}
                        Err(_) => return Ok(false),
                    }
                }
            })
            .await;
        match answered {
            Ok(true) => Ok(()),
            Err(Failure::Stopped) => Err(Ended::stopped()),
            _ => Err(Ended {
                refusal: Refusal::Interrupted,
                detail: "the store didn't keep that the pairing was about to finish".to_string(),
                holds: false,
                route: false,
            }),
        }
    }

    fn exchange(&self, session: u32) -> Result<Exchange<'_>, Error> {
        Exchange::initiate_for_session(self.matter.transport(), self.crypto, session)
    }

    async fn arm(&self, session: u32, secs: u16) -> Result<(), Failure> {
        let work = async {
            let handle = self
                .exchange(session)?
                .general_commissioning()
                .arm_fail_safe(ROOT, |req| {
                    req.expiry_length_seconds(secs)?.breadcrumb(0)?.end()
                })
                .await?;
            let code = handle.response()?.error_code()?;
            handle.complete().await?;
            if code == CommissioningErrorEnum::OK {
                Ok(())
            } else {
                Err(ErrorCode::Failure.into())
            }
        };
        self.bounded(STEP_SECS, work).await
    }

    /// Disarms the device's fail-safe, so it drops what the pairing gave
    /// it at once: a stopping server still waits for this.
    async fn disarm(&self, session: u32) {
        let work = async {
            let handle = self
                .exchange(session)?
                .general_commissioning()
                .arm_fail_safe(ROOT, |req| {
                    req.expiry_length_seconds(0)?.breadcrumb(0)?.end()
                })
                .await?;
            handle.complete().await
        };
        let mut work = pin!(work);
        let _ = select(&mut work, Timer::after(Duration::from_secs(DISARM_SECS))).await;
    }

    fn end_pase(&self, session: u32) {
        self.matter.with_state(|state| {
            state.sessions.expire_where(|candidate| {
                candidate.id() == session
                    && matches!(candidate.get_session_mode(), SessionMode::Pase { .. })
            });
        });
    }

    /// Step 4: the device's certificates and its answer to a fresh nonce,
    /// checked against the trust store.
    async fn attest(&self, session: u32) -> Result<Attested, Ended> {
        let chain = |kind: CertificateChainTypeEnum| async move {
            let handle = self
                .exchange(session)?
                .operational_credentials()
                .certificate_chain_request(ROOT, |req| req.certificate_type(kind)?.end())
                .await?;
            let der = bounded_bytes(handle.response()?.certificate()?.0, 600)?;
            handle.complete().await?;
            Ok::<_, Error>(der)
        };
        // A device that refuses to answer has shown nothing wrong with it.
        let reading = |failure: Failure| {
            let refusal = match &failure {
                Failure::Matter(error) if answered_status(error).is_some() => Refusal::Refused,
                _ => Refusal::Attestation,
            };
            failure.ended("reading its attestation", refusal)
        };
        let dac = self
            .bounded(STEP_SECS, chain(CertificateChainTypeEnum::DACCertificate))
            .await
            .map_err(reading)?;
        let pai = self
            .bounded(STEP_SECS, chain(CertificateChainTypeEnum::PAICertificate))
            .await
            .map_err(reading)?;
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| Ended::internal("no randomness"))?;
        let answer = async {
            let handle = self
                .exchange(session)?
                .operational_credentials()
                .attestation_request(ROOT, |req| {
                    req.attestation_nonce(OctetStr::new(&nonce))?.end()
                })
                .await?;
            let (elements, signature) = {
                let response = handle.response()?;
                (
                    bounded_bytes(response.attestation_elements()?.0, 900)?,
                    bounded_bytes(response.attestation_signature()?.0, 64)?,
                )
            };
            handle.complete().await?;
            Ok::<_, Error>((elements, signature))
        };
        let (elements, signature) = self.bounded(STEP_SECS, answer).await.map_err(reading)?;
        let vendor_id = self
            .bounded(STEP_SECS, async {
                self.exchange(session)?
                    .basic_information()
                    .vendor_id_read(ROOT)
                    .await
            })
            .await
            .map_err(reading)?;
        let product_id = self
            .bounded(STEP_SECS, async {
                self.exchange(session)?
                    .basic_information()
                    .product_id_read(ROOT)
                    .await
            })
            .await
            .map_err(reading)?;
        let challenge = self
            .challenge(session)
            .ok_or_else(|| Ended::internal("the session has no attestation challenge"))?;
        let evidence = Evidence {
            device_certificate: &dac,
            intermediate_certificate: &pai,
            elements: &elements,
            signature: &signature,
            challenge: &challenge,
            nonce: &nonce,
            vendor_id,
            product_id,
        };
        match attestation::verify(
            &evidence,
            &self.config.trust,
            self.config.test_devices,
            now_unix(),
        ) {
            Ok(attested) => Ok(Attested {
                dac,
                challenge,
                attestation: attested.attestation,
                authority: attested.authority,
                certificates: attested.certificates,
                unread: attested.unread,
                vendor_id,
                product_id,
            }),
            Err(refusal) => Err(Ended {
                refusal: match refusal.reason() {
                    "revoked" => Refusal::Revoked,
                    "test_device" => Refusal::TestDevice,
                    _ => Refusal::Attestation,
                },
                detail: refusal.to_string(),
                holds: false,
                route: false,
            }),
        }
    }

    fn challenge(&self, session: u32) -> Option<[u8; 16]> {
        self.matter.with_state(|state| {
            state
                .sessions
                .iter()
                .find(|candidate| candidate.id() == session)
                .and_then(|candidate| candidate.get_att_challenge())
                .map(|challenge| *challenge.access())
        })
    }

    /// Step 5: the device's certificate, for the key its request carries,
    /// that request signed by the attested certificate's key.
    async fn issue(&self, session: u32, node_id: u64, dac: &[u8]) -> Result<Vec<u8>, Ended> {
        let fabric = &self.config.fabric;
        let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        let mut generator = NocGenerator::create(
            CanonPkcSecretKeyRef::new(fabric.icac_key()),
            fabric.root_certificate(),
            fabric.intermediate_certificate(),
            &mut buf,
        )
        .map_err(|_| Ended::internal("the fabric's intermediate can't sign"))?;
        let mut csr_nonce = [0u8; 32];
        getrandom::fill(&mut csr_nonce).map_err(|_| Ended::internal("no randomness"))?;
        let challenge = self
            .challenge(session)
            .ok_or_else(|| Ended::internal("the session has no attestation challenge"))?;
        let dac_key = crate::x509::Cert::read(dac).map(|cert| *cert.key());
        let request = async {
            let handle = self
                .exchange(session)?
                .operational_credentials()
                .csr_request(ROOT, |req| {
                    req.csr_nonce(OctetStr::new(&csr_nonce))?
                        .is_for_update_noc(None)?
                        .end()
                })
                .await?;
            let noc = {
                let response = handle.response()?;
                let elements = bounded_bytes(response.nocsr_elements()?.0, 900)?;
                let signature = bounded_bytes(response.attestation_signature()?.0, 64)?;
                // The request's elements and the challenge, signed by the
                // attested certificate's key.
                let signed = [elements.as_slice(), challenge.as_slice()].concat();
                let signature = <[u8; 64]>::try_from(signature.as_slice())
                    .ok()
                    .and_then(|raw| p256::ecdsa::Signature::from_slice(&raw).ok());
                let by_device = match (&dac_key, signature) {
                    (Some(key), Some(signature)) => crate::x509::verifies(key, &signed, &signature),
                    _ => false,
                };
                if !by_device {
                    return Err(Error::from(ErrorCode::InvalidSignature));
                }
                let root = TLVElement::new(&elements).structure()?;
                let csr = OctetStr::from_tlv(&root.ctx(1)?)?;
                let echoed = OctetStr::from_tlv(&root.ctx(2)?)?;
                if echoed.0 != csr_nonce.as_slice() {
                    return Err(Error::from(ErrorCode::InvalidData));
                }
                generator
                    .generate(self.crypto, csr.0, node_id, &[], VALID_FOREVER)?
                    .to_vec()
            };
            handle.complete().await?;
            Ok::<_, Error>(noc)
        };
        let noc = match self.bounded(STEP_SECS, request).await {
            Ok(noc) => noc,
            Err(Failure::Matter(error)) if error.code() == ErrorCode::InvalidSignature => {
                return Err(Ended {
                    refusal: Refusal::Attestation,
                    detail:
                        "its certificate request isn't signed by its attested certificate's key"
                            .to_string(),
                    holds: false,
                    route: false,
                });
            }
            Err(failure) => {
                return Err(failure.ended("asking for its certificate request", Refusal::Refused));
            }
        };
        let root = fabric.root_certificate().to_vec();
        self.bounded(STEP_SECS, async {
            self.exchange(session)?
                .operational_credentials()
                .add_trusted_root_certificate(ROOT, |req| {
                    req.root_ca_certificate(OctetStr::new(&root))?.end()
                })
                .await
        })
        .await
        .map_err(|failure| failure.ended("installing the fabric's root", Refusal::Refused))?;
        let icac = fabric.intermediate_certificate().to_vec();
        let ipk = Zeroizing::new(*fabric.ipk());
        let admin = fabric.node_id();
        let vendor = fabric.vendor_id();
        let added = async {
            let handle = self
                .exchange(session)?
                .operational_credentials()
                .add_noc(ROOT, |req| {
                    req.noc_value(OctetStr::new(&noc))?
                        .icac_value(Some(OctetStr::new(&icac)))?
                        .ipk_value(OctetStr::new(ipk.as_slice()))?
                        .case_admin_subject(admin)?
                        .admin_vendor_id(vendor)?
                        .end()
                })
                .await?;
            let (status, index) = {
                let response = handle.response()?;
                (response.status_code()?, response.fabric_index()?)
            };
            handle.complete().await?;
            Ok::<_, Error>((status, index))
        };
        let (status, index) = self
            .bounded(STEP_SECS, added)
            .await
            .map_err(|failure| failure.ended("installing its certificate", Refusal::Refused))?;
        if status != NodeOperationalCertStatusEnum::OK || index.and_then(NonZeroU8::new).is_none() {
            return Err(Ended {
                refusal: Refusal::Refused,
                detail: match status {
                    NodeOperationalCertStatusEnum::FabricConflict => {
                        "it already holds a certificate on this fabric".to_string()
                    }
                    NodeOperationalCertStatusEnum::TableFull => {
                        "it holds as many fabrics as it can".to_string()
                    }
                    other => format!("it refused its certificate, {other:?}"),
                },
                holds: false,
                route: false,
            });
        }
        Ok(noc)
    }

    /// Step 6: what the device says it is, and how it is reached.
    async fn read(&self, session: u32, attested: &Attested) -> Result<DeviceReport, Failure> {
        let network = self.network(session).await?;
        Ok(DeviceReport {
            vendor_id: attested.vendor_id,
            product_id: attested.product_id,
            network,
            attestation: attested.attestation,
            certificates: attested.certificates.clone(),
            unread: attested.unread.clone(),
            description: self.described(session).await?,
        })
    }

    /// What a paired device says it is now, over its operational session;
    /// `None` when it doesn't answer within a step's time.
    async fn describe(&self, node_id: u64) -> Option<Description> {
        let reading = async {
            let exchange = self.reach(node_id).await?;
            let session = exchange.id().session_id();
            drop(exchange);
            Ok::<_, Error>(self.described(session).await.ok())
        };
        self.bounded(STEP_SECS, reading).await.ok().flatten()
    }

    /// Its basic information and each endpoint's device types, clusters
    /// and feature maps, all read within [`FAIL_SAFE_SECS`]: a pairing
    /// can't finish after that.
    async fn described(&self, session: u32) -> Result<Description, Failure> {
        let ends = std::time::Instant::now() + StdDuration::from_secs(u64::from(FAIL_SAFE_SECS));
        let left = || step_secs(ends);
        let text = |max: usize| {
            move |read: Result<rs_matter::tlv::Utf8Str<'_>, Error>| {
                read.ok().and_then(|text| device::cleaned(text, max))
            }
        };
        let basic = self.exchange(session).map_err(Failure::Matter)?;
        let vendor_name = self
            .bounded(
                left(),
                basic
                    .basic_information()
                    .vendor_name_read_with(ROOT, text(device::NAME_MAX)),
            )
            .await?;
        let product_name = self
            .bounded(left(), async {
                self.exchange(session)?
                    .basic_information()
                    .product_name_read_with(ROOT, text(device::NAME_MAX))
                    .await
            })
            .await?;
        // Optional attributes: a device without them answers with an
        // error, which is none.
        let serial_number = self
            .bounded(left(), async {
                Ok(self
                    .exchange(session)?
                    .basic_information()
                    .serial_number_read_with(ROOT, text(device::NAME_MAX))
                    .await
                    .ok()
                    .flatten())
            })
            .await?;
        let unique_id = self
            .bounded(left(), async {
                Ok(self
                    .exchange(session)?
                    .basic_information()
                    .unique_id_read_with(ROOT, text(device::NAME_MAX))
                    .await
                    .ok()
                    .flatten())
            })
            .await?;
        let software_version = self
            .bounded(left(), async {
                self.exchange(session)?
                    .basic_information()
                    .software_version_string_read_with(ROOT, text(device::VERSION_MAX))
                    .await
            })
            .await?;
        let parts: Vec<u16> = self
            .bounded(left(), async {
                self.exchange(session)?
                    .descriptor()
                    .parts_list_read_with(ROOT, |list| {
                        list.map(|list| {
                            list.iter()
                                .filter_map(Result::ok)
                                .filter(|number| *number != ROOT)
                                .take(device::MAX_ENDPOINTS)
                                .collect::<Vec<u16>>()
                        })
                    })
                    .await?
            })
            .await?;
        let mut endpoints = Vec::new();
        for number in dedup(parts) {
            endpoints.push(self.read_endpoint(session, number, ends).await?);
        }
        Ok(Description {
            vendor_name,
            product_name,
            serial_number,
            unique_id,
            software_version,
            endpoints,
        })
    }

    async fn read_endpoint(
        &self,
        session: u32,
        number: u16,
        ends: std::time::Instant,
    ) -> Result<EndpointReport, Failure> {
        let left = || step_secs(ends);
        let device_types: Vec<u32> = self
            .bounded(left(), async {
                self.exchange(session)?
                    .descriptor()
                    .device_type_list_read_with(number, |list| {
                        list.map(|list| {
                            list.iter()
                                .filter_map(Result::ok)
                                .filter_map(|entry| entry.device_type().ok())
                                .take(device::MAX_PER_ENDPOINT)
                                .collect::<Vec<u32>>()
                        })
                    })
                    .await?
            })
            .await?;
        let clusters: Vec<u32> = self
            .bounded(left(), async {
                self.exchange(session)?
                    .descriptor()
                    .server_list_read_with(number, |list| {
                        list.map(|list| {
                            list.iter()
                                .filter_map(Result::ok)
                                .take(device::MAX_PER_ENDPOINT)
                                .collect::<Vec<u32>>()
                        })
                    })
                    .await?
            })
            .await?;
        let clusters = dedup(clusters);
        let mut features = Vec::new();
        for cluster in clusters
            .iter()
            .copied()
            .filter(|id| KNOWN_CLUSTERS.contains(id))
        {
            let map = self
                .bounded(left(), self.feature_map(session, number, cluster))
                .await?;
            if let Some(map) = map {
                features.push((cluster, map));
            }
        }
        Ok(EndpointReport {
            number,
            device_types: dedup(device_types),
            clusters,
            features,
        })
    }

    /// The feature map of cluster `cluster` on endpoint `number`, `None`
    /// when the device doesn't give one.
    async fn feature_map(
        &self,
        session: u32,
        number: u16,
        cluster: u32,
    ) -> Result<Option<u32>, Error> {
        use rs_matter::dm::clusters::decl::{
            electrical_energy_measurement::ElectricalEnergyMeasurementClient as _,
            electrical_power_measurement::ElectricalPowerMeasurementClient as _,
            level_control::LevelControlClient as _, on_off::OnOffClient as _,
            power_source::PowerSourceClient as _, power_topology::PowerTopologyClient as _,
            relative_humidity_measurement::RelativeHumidityMeasurementClient as _,
            temperature_measurement::TemperatureMeasurementClient as _,
            thermostat::ThermostatClient as _,
            thermostat_user_interface_configuration::ThermostatUserInterfaceConfigurationClient as _,
        };
        let exchange = self.exchange(session)?;
        let read = match cluster {
            0x0006 => exchange.on_off().feature_map_read(number).await,
            0x0008 => exchange.level_control().feature_map_read(number).await,
            0x002F => exchange.power_source().feature_map_read(number).await,
            0x0090 => {
                exchange
                    .electrical_power_measurement()
                    .feature_map_read(number)
                    .await
            }
            0x0091 => {
                exchange
                    .electrical_energy_measurement()
                    .feature_map_read(number)
                    .await
            }
            0x009C => exchange.power_topology().feature_map_read(number).await,
            0x0201 => exchange.thermostat().feature_map_read(number).await,
            0x0204 => {
                exchange
                    .thermostat_user_interface_configuration()
                    .feature_map_read(number)
                    .await
            }
            0x0402 => {
                exchange
                    .temperature_measurement()
                    .feature_map_read(number)
                    .await
            }
            0x0405 => {
                exchange
                    .relative_humidity_measurement()
                    .feature_map_read(number)
                    .await
            }
            _ => return Ok(None),
        };
        Ok(read.ok())
    }

    /// Step 8: CASE with the device's new certificate, and
    /// `CommissioningComplete` over it. A device that has just joined the
    /// network is looked for until `found_by`.
    async fn complete(
        &self,
        node_id: u64,
        found_by: Option<std::time::Instant>,
    ) -> Result<(), Ended> {
        let mut last = Failure::Late;
        let mut attempts = 0;
        while attempts < CASE_ATTEMPTS
            || found_by.is_some_and(|found_by| std::time::Instant::now() < found_by)
        {
            if attempts >= CASE_ATTEMPTS {
                Timer::after(Duration::from_secs(1)).await;
            }
            attempts += 1;
            let opened = self.cancellable(STEP_SECS, self.reach(node_id)).await;
            let exchange = match opened {
                Ok(exchange) => exchange,
                Err(Failure::Stopped) => return Err(Ended::stopped()),
                Err(failure) => {
                    last = failure;
                    continue;
                }
            };
            // Not cancellable from here: the device may commit as soon as
            // it has the request, so a stop waits for its answer.
            let sent = async {
                let handle = exchange
                    .general_commissioning()
                    .commissioning_complete(ROOT)
                    .await?;
                let code = handle.response()?.error_code()?;
                handle.complete().await?;
                Ok::<_, Error>(code)
            };
            let mut sent = pin!(sent);
            let answered = select(&mut sent, Timer::after(Duration::from_secs(STEP_SECS))).await;
            return match answered {
                Either::First(Ok(CommissioningErrorEnum::OK)) => Ok(()),
                Either::First(Ok(code)) => Err(Ended {
                    refusal: Refusal::Refused,
                    detail: format!("it refused to finish pairing, {code:?}"),
                    holds: true,
                    route: false,
                }),
                Either::First(Err(error)) => Err(Ended {
                    refusal: if error.is_peer_unresponsive() {
                        Refusal::TimedOut
                    } else {
                        Refusal::Refused
                    },
                    detail: format!("finishing the pairing failed: {}", error.code() as u32),
                    holds: true,
                    route: false,
                }),
                Either::Second(()) => Err(Ended {
                    refusal: Refusal::TimedOut,
                    detail: "it stopped answering as the pairing finished".to_string(),
                    holds: true,
                    route: false,
                }),
            };
        }
        if found_by.is_none() {
            return Err(last.ended("opening its operational session", Refusal::TimedOut));
        }
        let ended = last.ended(
            "finding it on the network it joined and opening its operational session",
            Refusal::TimedOut,
        );
        Err(joining::stranded(ended, self.route(node_id).await))
    }

    /// The fabric's label, set over the device's operational session: a
    /// device that refuses it, as one that holds another fabric with the
    /// same label does, is paired all the same.
    async fn label(&self, node_id: u64) {
        let label = self.config.label.clone();
        let set = self
            .bounded(STEP_SECS, async {
                let exchange = self.reach(node_id).await?;
                let handle = exchange
                    .operational_credentials()
                    .update_fabric_label(ROOT, |req| req.label(label.as_str())?.end())
                    .await?;
                let status = handle.response()?.status_code()?;
                handle.complete().await?;
                Ok::<_, Error>(status)
            })
            .await;
        if !matches!(set, Ok(NodeOperationalCertStatusEnum::OK)) {
            log::info!("matter: node {node_id:016X} kept its pairing without the fabric's label");
        }
    }

    // --- removal -----------------------------------------------------------

    async fn remove(&self, node_id: u64) -> Removal {
        self.removing.borrow_mut().push(node_id);
        let removal = self.remove_fabric(node_id).await;
        if removal != Removal::Unreachable {
            self.ways.borrow_mut().forget(node_id);
        }
        self.removing.borrow_mut().retain(|known| *known != node_id);
        removal
    }

    /// An exchange on the device's operational session, opened if there is
    /// none; `None` for a device that doesn't answer.
    async fn operational(&self, node_id: u64) -> Option<Exchange<'_>> {
        let opened = self.cancellable(STEP_SECS, self.reach(node_id)).await;
        // One that says it shares no fabric says so before it has shown
        // what it is, as anything on the network may, so it is a device
        // that doesn't answer.
        if let Err(Failure::Matter(error)) = &opened
            && error.code() == ErrorCode::NoSharedTrustRoots
        {
            self.disowned(node_id);
        }
        opened.ok()
    }

    async fn remove_fabric(&self, node_id: u64) -> Removal {
        let Some(exchange) = self.operational(node_id).await else {
            return Removal::Unreachable;
        };
        let index = self
            .bounded(
                STEP_SECS,
                exchange
                    .operational_credentials()
                    .current_fabric_index_read(ROOT),
            )
            .await;
        let Ok(index) = index else {
            return Removal::Unreachable;
        };
        let removed = self
            .bounded(STEP_SECS, async {
                let exchange = self.reach(node_id).await?;
                let handle = exchange
                    .operational_credentials()
                    .remove_fabric(ROOT, |req| req.fabric_index(index)?.end())
                    .await?;
                let status = handle.response()?.status_code()?;
                // The device drops the session with the fabric, so its
                // acknowledgement may never come.
                let _ = handle.complete().await;
                Ok::<_, Error>(status)
            })
            .await;
        self.matter.with_state(|state| {
            state.sessions.remove_case_for_peer(self.fab_idx, node_id);
        });
        match removed {
            Ok(NodeOperationalCertStatusEnum::OK) => Removal::Removed,
            Ok(NodeOperationalCertStatusEnum::InvalidFabricIndex) => Removal::Left,
            Ok(_) | Err(_) => Removal::Unreachable,
        }
    }

    /// Notes that what answers for the device said it shares no fabric with
    /// Jadpo, which nothing signs.
    fn disowned(&self, node_id: u64) {
        if self.lines.heard.disowned(node_id) {
            log::warn!(
                "matter: what answers for node {node_id:016X} says it holds none of this fabric, unsigned, so it counts as not answering"
            );
        }
    }

    async fn route(&self, node_id: u64) -> Option<bool> {
        if self.registered(node_id).is_some() {
            return Some(true);
        }
        let cfid = self.matter.with_state(|state| {
            state
                .fabrics
                .fabric(self.fab_idx)
                .ok()
                .map(|fabric| fabric.compressed_fabric_id())
        })?;
        let addrs = self
            .cancellable(
                8,
                self.matter
                    .transport()
                    .resolve_operational_addrs(cfid, node_id),
            )
            .await
            .ok()?;
        let mut places = addrs
            .iter()
            .filter(|at| !self.mesh.is_own(at))
            .map(|at| self.mdns.place(at))
            .filter(|place| *place != Place::Elsewhere)
            .peekable();
        places.peek()?;
        Some(places.any(|place| place == Place::Reached))
    }

    // --- commands, reads and writes ------------------------------------

    /// The calls asked of devices, [`ASKING_AT_ONCE`] at a time, each
    /// device's in the order asked, until the controller stops.
    async fn asks(&self) -> Result<(), Error> {
        let queue = Queue::new();
        let taking = async {
            while let Ok(ask) = self.lines.asks.recv().await {
                queue.add(ask);
                let _ = queue.wake.0.try_send(());
            }
            queue.closed.set(true);
            for _ in 0..ASKING_AT_ONCE {
                let _ = queue.wake.0.try_send(());
            }
        };
        let worker = || async {
            loop {
                let ask = loop {
                    if let Some(ask) = queue.take() {
                        break Some(ask);
                    }
                    if queue.closed.get() && queue.waiting.borrow().is_empty() {
                        break None;
                    }
                    if queue.wake.1.recv().await.is_err() {
                        break None;
                    }
                };
                let Some(ask) = ask else {
                    return;
                };
                let node_id = ask.node_id;
                let answered = if ask.wanted() {
                    self.ask(&ask).await
                } else {
                    Answered::Unreachable
                };
                ask.answer(answered);
                queue.done(node_id);
            }
        };
        let mut workers: Vec<_> = (0..ASKING_AT_ONCE).map(|_| Box::pin(worker())).collect();
        let workers = core::future::poll_fn(|cx| {
            workers.retain_mut(|worker| worker.as_mut().poll(cx).is_pending());
            if workers.is_empty() {
                core::task::Poll::Ready(())
            } else {
                core::task::Poll::Pending
            }
        });
        let _ = futures_lite::future::zip(taking, workers).await;
        Ok(())
    }

    /// One call: its device's operational session, then its request,
    /// within its time in all.
    async fn ask(&self, ask: &Ask) -> Answered {
        let left = || {
            ask.ends
                .saturating_duration_since(std::time::Instant::now())
        };
        // A request that can't be written never goes.
        if !writable(&ask.asking) {
            return Answered::Unreachable;
        }
        let mut opening = pin!(self.reach(ask.node_id));
        let exchange = match select(&mut opening, Timer::after(embassy(left()))).await {
            Either::First(Ok(exchange)) => exchange,
            Either::First(Err(error)) => {
                log::info!(
                    "matter: node {:016X} couldn't be reached: rs-matter error {}",
                    ask.node_id,
                    error.code() as u32
                );
                return Answered::Unreachable;
            }
            Either::Second(()) => return Answered::Unreachable,
        };
        if left().is_zero() {
            return Answered::Unreachable;
        }
        ask.sent.set(true);
        let session = exchange.id().session_id();
        let answered = self.sent(ask, exchange, left()).await;
        // The next request doesn't go on a session that left one without an
        // answer; this one is never sent again (chunk MT14).
        if answered == Answered::Lost {
            self.unheard(ask.node_id, session);
        } else {
            self.heard(ask.node_id, session);
        }
        answered
    }

    /// What `ask`, sent on `exchange`, is answered within `left`.
    async fn sent(&self, ask: &Ask, exchange: Exchange<'_>, left: StdDuration) -> Answered {
        let mut sending = pin!(send(exchange, ask.node_id, &ask.asking));
        match select(&mut sending, Timer::after(embassy(left))).await {
            Either::First(Ok(answered)) => answered,
            Either::First(Err(error)) if let Some(code) = answered_status(&error) => {
                Answered::Status(code)
            }
            Either::First(Err(error)) => {
                log::info!(
                    "matter: a call to node {:016X} had no answer: rs-matter error {}",
                    ask.node_id,
                    error.code() as u32
                );
                Answered::Lost
            }
            Either::Second(()) => Answered::Lost,
        }
    }
}

/// What attestation found, for the steps after it.
struct Attested {
    dac: Vec<u8>,
    #[allow(dead_code)]
    challenge: [u8; 16],
    attestation: crate::Attestation,
    authority: String,
    certificates: attestation::Certificates,
    unread: Vec<attestation::UnreadList>,
    vendor_id: u16,
    product_id: u16,
}

/// Why a step didn't give its value.
enum Failure {
    Matter(Error),
    Stopped,
    Late,
}

impl Failure {
    /// What rs-matter said, when it was that.
    fn matter(self) -> Option<Error> {
        match self {
            Failure::Matter(error) => Some(error),
            Failure::Stopped | Failure::Late => None,
        }
    }

    fn ended(self, doing: &str, otherwise: Refusal) -> Ended {
        match self {
            Failure::Stopped => Ended::stopped(),
            Failure::Late => Ended {
                refusal: Refusal::TimedOut,
                detail: format!("it stopped answering while {doing}"),
                holds: false,
                route: false,
            },
            Failure::Matter(error) => Ended {
                refusal: if error.is_peer_unresponsive() {
                    Refusal::TimedOut
                } else {
                    otherwise
                },
                detail: format!("{doing} failed, rs-matter error {}", error.code() as u32),
                holds: false,
                route: false,
            },
        }
    }
}

/// The devices one search found.
enum Found {
    /// On the network, each by its instance id, with its addresses.
    OnNetwork(Vec<(u64, Vec<Address>)>),
    /// Over Bluetooth.
    Nearby(BtAddr),
}

/// A device a pairing tried: one on the network by its instance id, with
/// its addresses, or one over Bluetooth.
#[derive(Clone, PartialEq)]
enum Tried {
    OnNetwork(u64, Vec<Address>),
    Nearby(BtAddr),
}

/// Why `error` ended the opening of a session that `crypto` was used for.
/// rs-matter gives one error for whatever a device refuses, so how far the
/// opening came says which it was: a device that is busy says so before it
/// takes the pairing up, and the passcode is tried only once the device has
/// answered with what its own makes. What isn't a refusal, such as an answer
/// that doesn't read, has another code.
fn unopened<C>(error: &Error, crypto: &pase::Bounded<'_, C>) -> Unopened {
    if error.is_peer_unresponsive() {
        Unopened::Unanswered
    } else if crypto.refused() {
        Unopened::Derivation
    } else if error.code() == ErrorCode::Invalid && crypto.compared() {
        Unopened::WrongCode
    } else if error.code() == ErrorCode::Invalid && !crypto.derived() {
        Unopened::Busy
    } else {
        Unopened::Refused
    }
}

/// Why no device opened a session, the one that says most of the code last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Unopened {
    /// The server is stopping.
    Stopped,
    /// It was found over Bluetooth, and the connection to it failed.
    Unconnected,
    Unanswered,
    /// It refused before it took the pairing up.
    Busy,
    /// It failed for something that says nothing of the passcode.
    Refused,
    /// It asked for a key derivation Matter doesn't allow.
    Derivation,
    WrongCode,
}

impl Unopened {
    /// How many times at most a device is asked again, where it is.
    fn asked_again(self) -> Option<usize> {
        match self {
            Unopened::Busy => Some(pase::PAUSES.len()),
            Unopened::Refused => Some(pase::CUT_SHORT),
            _ => None,
        }
    }

    fn ended(self) -> Ended {
        let (refusal, detail) = match self {
            Unopened::Stopped => return Ended::stopped(),
            Unopened::Unconnected => (
                Refusal::TimedOut,
                "the device was found over Bluetooth and couldn't be connected to".to_string(),
            ),
            Unopened::Unanswered => (
                Refusal::TimedOut,
                "the device stopped answering as the session opened".to_string(),
            ),
            Unopened::Busy => (
                Refusal::Refused,
                "the device is busy pairing with someone else".to_string(),
            ),
            Unopened::Refused => (
                Refusal::Refused,
                "the session didn't open, for a reason other than the passcode".to_string(),
            ),
            Unopened::Derivation => (
                Refusal::Refused,
                format!(
                    "the device asked for a key derivation outside Matter's {} to {} rounds",
                    pase::ROUNDS.start(),
                    pase::ROUNDS.end()
                ),
            ),
            Unopened::WrongCode => (
                Refusal::WrongCode,
                "the passcode didn't open a session with the device".to_string(),
            ),
        };
        Ended {
            refusal,
            detail,
            holds: false,
            route: false,
        }
    }
}

/// How a pairing ended short of joining.
struct Ended {
    refusal: Refusal,
    detail: String,
    holds: bool,
    route: bool,
}

impl Ended {
    fn stopped() -> Ended {
        Ended {
            refusal: Refusal::Interrupted,
            detail: "the server stopped while pairing".to_string(),
            holds: false,
            route: false,
        }
    }

    fn internal(what: &str) -> Ended {
        Ended {
            refusal: Refusal::Refused,
            detail: what.to_string(),
            holds: false,
            route: false,
        }
    }
}

/// The calls waiting, and the devices a call is being made to now.
struct Queue {
    waiting: core::cell::RefCell<std::collections::VecDeque<Ask>>,
    busy: core::cell::RefCell<Vec<u64>>,
    closed: core::cell::Cell<bool>,
    wake: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Queue {
    fn new() -> Queue {
        Queue {
            waiting: core::cell::RefCell::new(std::collections::VecDeque::new()),
            busy: core::cell::RefCell::new(Vec::new()),
            closed: core::cell::Cell::new(false),
            wake: async_channel::bounded(ASKING_AT_ONCE),
        }
    }

    /// Has `ask` wait its turn; one past [`CALLS_WAITING`] for its device is
    /// answered at once, as one to a device that doesn't answer.
    fn add(&self, ask: Ask) {
        let mut waiting = self.waiting.borrow_mut();
        // Those no one waits for any more make room first.
        waiting.retain(Ask::wanted);
        let before = waiting
            .iter()
            .filter(|known| known.node_id == ask.node_id)
            .count();
        if before < CALLS_WAITING {
            waiting.push_back(ask);
        } else {
            ask.answer(Answered::Unreachable);
        }
    }

    /// The first call waiting to a device no call is being made to, which
    /// is then busy; a device's later calls wait behind its first.
    fn take(&self) -> Option<Ask> {
        let mut waiting = self.waiting.borrow_mut();
        let mut busy = self.busy.borrow_mut();
        let at = waiting
            .iter()
            .position(|ask| !busy.contains(&ask.node_id))?;
        let ask = waiting.remove(at)?;
        busy.push(ask.node_id);
        Some(ask)
    }

    /// The call to `node_id` is done: its next may go.
    fn done(&self, node_id: u64) {
        self.busy.borrow_mut().retain(|busy| *busy != node_id);
        let _ = self.wake.0.try_send(());
    }
}

/// How long the next step may wait: a step's time, or what is left until
/// `ends`.
fn step_secs(ends: std::time::Instant) -> u64 {
    ends.saturating_duration_since(std::time::Instant::now())
        .as_secs()
        .min(STEP_SECS)
}

pub(crate) fn embassy(duration: StdDuration) -> Duration {
    Duration::from_millis(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
}

/// Whether `asking`'s values write at all: a request that can't be
/// written is never sent.
fn writable(asking: &Asking) -> bool {
    let mut buffer = [0u8; 1024];
    let mut wb = rs_matter::utils::storage::WriteBuf::new(&mut buffer);
    match asking {
        Asking::Invoke { fields, .. } => {
            crate::tlv::write_struct(&mut wb, &TLVTag::Context(1), fields).is_ok()
        }
        Asking::Write { value, .. } => value.write(&mut wb, &TLVTag::Context(2)).is_ok(),
        Asking::Read { .. } => true,
    }
}

/// The status a device answered a whole request with, a status response
/// in place of the answer, where rs-matter made `error` of one. A failure
/// and `NOT_FOUND` are left out, since an answer that doesn't read comes to
/// those too: the device may have acted.
fn answered_status(error: &Error) -> Option<u8> {
    let code = error.code();
    matches!(
        code,
        ErrorCode::UnsupportedAccess
            | ErrorCode::InvalidAction
            | ErrorCode::CommandNotFound
            | ErrorCode::InvalidCommand
            | ErrorCode::AttributeNotFound
            | ErrorCode::ConstraintError
            | ErrorCode::DynamicConstraintError
            | ErrorCode::ResourceExhausted
            | ErrorCode::InvalidDataType
            | ErrorCode::DataVersionMismatch
            | ErrorCode::Busy
            | ErrorCode::NodeNotFound
            | ErrorCode::EndpointNotFound
            | ErrorCode::ClusterNotFound
            | ErrorCode::EventNotFound
            | ErrorCode::NeedsTimedInteraction
            | ErrorCode::FailSafeRequired
            | ErrorCode::InvalidTransportType
            | ErrorCode::InvalidInState
    )
    .then(|| status_code(IMStatusCode::from(code)))
}

/// The interaction-model status code of `status`, as one byte.
fn status_code(status: IMStatusCode) -> u8 {
    u8::try_from(status as u32).unwrap_or(u8::MAX)
}

/// Sends a command on `exchange`, its fields written by `fields` under the
/// tag 1, and reads its answer, every message of it. With `timed`, for a
/// command Matter has a device take no other way, the device is told first
/// that it follows, and refuses it once that many milliseconds have passed.
async fn invoke(
    exchange: Exchange<'_>,
    timed: Option<u16>,
    endpoint: u16,
    cluster: u32,
    command: u32,
    fields: impl Fn(&mut InvokeSenderSlot<'_>) -> Result<(), Error>,
) -> Result<Invoked, Error> {
    let mut chunk = exchange
        .invoke_with(timed, |request| {
            request
                .timed_request(timed.is_some())?
                .invoke_requests()?
                .push()?
                .path(endpoint, cluster, command)?
                .data(|w| fields(w))?
                .end()?
                .end()?
                .end()
        })
        .await?;
    let mut invoked = Invoked::default();
    loop {
        // From here the device had the command, whatever its answer looks
        // like.
        let Ok(response) = chunk.response() else {
            break;
        };
        if invoked.add(response.as_ref()).is_err() {
            break;
        }
        match chunk.complete().await {
            Ok(Some(next)) => chunk = next,
            // The answer is in; an acknowledgement lost after it changes
            // nothing.
            Ok(None) | Err(_) => break,
        }
    }
    Ok(invoked)
}

/// Sends `asking` on `exchange`, and reads its answer, every message of it.
async fn send(exchange: Exchange<'_>, node_id: u64, asking: &Asking) -> Result<Answered, Error> {
    match asking {
        Asking::Invoke {
            endpoint,
            cluster,
            command,
            fields,
        } => {
            let invoked = invoke(exchange, None, *endpoint, *cluster, *command, |w| {
                Ok(crate::tlv::write_struct(w, &TLVTag::Context(1), fields)?)
            })
            .await?;
            Ok(invoked.answered())
        }
        Asking::Write {
            endpoint,
            cluster,
            attribute,
            value,
        } => {
            let (endpoint, cluster, attribute) = (*endpoint, *cluster, *attribute);
            let handle = exchange
                .write_with(None, |request| {
                    request
                        .write_requests()?
                        .push()?
                        .path(endpoint, cluster, attribute)?
                        .data(|w| {
                            value.write(w, &TLVTag::Context(2))?;
                            Ok(())
                        })?
                        .end()?
                        .end()?
                        .end()
                })
                .await?;
            Ok(handle
                .response()
                .map_or(Answered::Lost, |response| answers::written(&response)))
        }
        Asking::Read { endpoint, cluster } => {
            let (endpoint, cluster) = (*endpoint, *cluster);
            let mut chunk = exchange
                .read_with(|request| {
                    request
                        .attr_requests()?
                        .push()?
                        .endpoint(endpoint)?
                        .cluster(cluster)?
                        .end()?
                        .end()?
                        .fabric_filtered(true)?
                        .end()
                })
                .await?;
            let mut read = Read::default();
            loop {
                match chunk.response() {
                    Ok(response) => {
                        if read.add(&response).is_err() {
                            return Ok(answers::unread(node_id, None));
                        }
                    }
                    Err(error) => return Ok(answers::unread(node_id, Some(&error))),
                }
                match chunk.complete().await? {
                    Some(next) => chunk = next,
                    None => break,
                }
            }
            Ok(read.answered())
        }
    }
}

/// Keeps one attribute a read or a report gave: a list sent as its items,
/// each with a list index, added to what came before it. One past
/// [`answers::ATTRIBUTES`] is left out.
fn kept(attributes: &mut Vec<(u32, Tlv)>, attribute: u32, item: bool, value: Tlv) {
    let full = attributes.len() >= answers::ATTRIBUTES;
    let known = attributes
        .iter_mut()
        .find(|(id, _)| *id == attribute)
        .map(|(_, known)| known);
    match (known, item) {
        (Some(Tlv::List(items)), true) => items.push(value),
        (Some(known), true) => *known = Tlv::List(vec![value]),
        (Some(known), false) => *known = value,
        (None, _) if full => {}
        (None, true) => attributes.push((attribute, Tlv::List(vec![value]))),
        (None, false) => attributes.push((attribute, value)),
    }
}

/// `bytes`, copied, refused when longer than `max`.
fn bounded_bytes(bytes: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    if bytes.len() > max {
        return Err(ErrorCode::InvalidData.into());
    }
    Ok(bytes.to_vec())
}

fn dedup<T: Ord + Copy>(mut values: Vec<T>) -> Vec<T> {
    let mut seen = std::collections::BTreeSet::new();
    values.retain(|value| seen.insert(*value));
    values
}

/// The seconds since 1970 now.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The milliseconds since 1970 now.
fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
