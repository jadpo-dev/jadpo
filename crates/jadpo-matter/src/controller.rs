//! The controller (area 11, "How the Matter controller works"; chunk
//! MT3): the server holding a fabric runs one, on a thread of its own,
//! which pairs devices onto the fabric one at a time and takes them off
//! it again.
//!
//! It owns rs-matter's node, the fabric's keys, a UDP socket and mDNS:
//! Bonjour on a Mac, rs-matter's own responder on Linux. Requests arrive
//! over a channel ([`Controller::pair`], [`Controller::remove`]) and what
//! happens to each pairing leaves over another ([`Happening`]), which the
//! runtime turns into the device's record and its events.
//!
//! A pairing runs the steps area 11 lists, rs-matter's own requests made
//! one at a time so Jadpo's checks come between them:
//!
//! 1. **Finding.** `_matterc._udp` is searched for the code's
//!    discriminator, and each device that answers is tried in turn.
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
//! 7. **CASE and `CommissioningComplete`**, which ends the fail-safe, then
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
//! no error.
//!
//! Beside the pairings it keeps a subscription on each device it is told
//! to watch ([`Controller::watch`]), and says what each reports and when
//! one stops answering ([`subscriptions`], chunk MT6).

use core::num::NonZeroU8;
use core::pin::pin;
use std::mem::MaybeUninit;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
use rs_matter::dm::clusters::decl::network_commissioning::NetworkCommissioningClient as _;
use rs_matter::dm::clusters::decl::operational_credentials::{
    CertificateChainTypeEnum, NodeOperationalCertStatusEnum, OperationalCredentialsClient as _,
};
use rs_matter::error::{Error, ErrorCode};
use rs_matter::im::{AttrResp, CmdResp, IMStatusCode, ImClient as _};
use rs_matter::onboard::noc::NocGenerator;
use rs_matter::sc::ExchangeInitiator as _;
use rs_matter::sc::pase::{Spake2pVerifierPassword, Spake2pVerifierPasswordRef};
use rs_matter::tlv::{FromTLV as _, OctetStr, TLVElement, TLVTag};
use rs_matter::transport::TransportPreference;
use rs_matter::transport::exchange::Exchange;
use rs_matter::transport::network::mdns::{CommissionableFilter, MdnsBrowseMatch, MdnsBrowseQuery};
use rs_matter::transport::network::{Address, NoNetwork};
use rs_matter::transport::session::SessionMode;
use rs_matter::utils::futures::{Coalesce, Either, select, select3};
use rs_matter::utils::init::InitMaybeUninit;
use rs_matter::utils::timers::{Duration, Timer};
use rs_matter::{BasicCommData, Matter};
use zeroize::Zeroizing;

use crate::attestation::{self, Evidence, NONCE_LEN};
use crate::device::{self, Description, DeviceReport, EndpointReport, Network};
use crate::tlv::Tlv;
use crate::{Fabric, TrustStore};

mod subscriptions;

pub use subscriptions::{Reported, Watch};

use subscriptions::Watching;

/// How long a device's fail-safe is armed for: the pairing undoes itself
/// unless it finishes within this (area 11, "Pairing, step by step").
pub const FAIL_SAFE_SECS: u16 = 60;

/// How long finding a device by its discriminator goes on.
pub const FIND_SECS: u64 = 30;

/// How long finding goes on for another device advertising the same
/// discriminator once the passcode didn't open those found.
const FIND_AGAIN_SECS: u64 = 5;

/// How long each step waits for a device that has stopped answering,
/// over what rs-matter's own retransmissions wait.
const STEP_SECS: u64 = 30;

/// How long a stopping controller gives a device to disarm.
const DISARM_SECS: u64 = 8;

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
    pub trust: TrustStore,
}

impl core::fmt::Debug for Config {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Config")
            .field("fabric", &self.fabric)
            .field("label", &self.label)
            .field("interface", &self.interface)
            .field("test_devices", &self.test_devices)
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
    /// `CommissioningComplete` is about to be sent: from here a device
    /// may hold the fabric's certificate for good.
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
            Step::Completing => "completing",
        }
    }

    pub fn from_name(name: &str) -> Option<Step> {
        [
            Step::Finding,
            Step::Opening,
            Step::Attesting,
            Step::Issuing,
            Step::Reading,
            Step::Completing,
        ]
        .into_iter()
        .find(|step| step.name() == name)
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
    /// `fail_safe_until`, in seconds since 1970.
    Step {
        pairing: [u8; 16],
        step: Step,
        fail_safe_until: Option<u64>,
    },
    /// The device joined: what it said of itself, the authority its
    /// certificates end at and the certificate it was issued, Matter TLV.
    Paired {
        pairing: [u8; 16],
        node_id: u64,
        report: DeviceReport,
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
    /// A device watched no longer holds the fabric: it was reset, or
    /// another app removed Jadpo. It is watched no longer.
    Left { node_id: u64 },
}

/// How a removal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// The device forgot the fabric when told to.
    Removed,
    /// It no longer held it: it was reset, or another app removed Jadpo.
    Left,
    /// It didn't answer.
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
const ASKING_AT_ONCE: usize = 4;

/// One call queued for the controller's thread, answered once: as it
/// went, or, dropped unanswered as the controller stops, as `Lost` once
/// it was sent and `Unreachable` before.
struct Ask {
    node_id: u64,
    asking: Asking,
    timeout_ms: u64,
    sent: core::cell::Cell<bool>,
    answer: Option<async_channel::Sender<Answered>>,
}

impl Ask {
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
    heard: Heard,
    happenings: async_channel::Receiver<Happening>,
    stopping: Arc<AtomicBool>,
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
        let (pairs, pair_requests) = async_channel::unbounded();
        let (others, other_requests) = async_channel::unbounded();
        let (asks, ask_requests) = async_channel::unbounded();
        let (watches, watch_requests) = async_channel::unbounded();
        let heard = Heard::default();
        let hearing = heard.clone();
        let (happened, happenings) = async_channel::unbounded();
        let (stop, stopped) = async_channel::bounded(1);
        let (ready, started) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopping);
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
                    heard: hearing,
                    happened,
                    stopped,
                    stopping: flag,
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
                heard,
                happenings,
                stopping,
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

    /// Queues `request`, which runs once those before it have; `false`
    /// when the controller has stopped.
    pub fn pair(&self, request: PairRequest) -> bool {
        self.handle().pair(request)
    }

    /// Takes the device with node id `node_id` off the fabric, beside any
    /// pairing under way.
    pub async fn remove(&self, node_id: u64) -> Removal {
        self.handle().remove(node_id).await
    }

    /// Whether this machine has a route to the device with node id
    /// `node_id`: `None` when it can't be found by mDNS at all.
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

    /// A handle that asks it from any thread, for as long as it runs.
    pub fn handle(&self) -> Handle {
        Handle {
            pairs: self.pairs.clone(),
            others: self.others.clone(),
            asks: self.asks.clone(),
            watches: self.watches.clone(),
            heard: self.heard.clone(),
            happenings: self.happenings.clone(),
        }
    }

    /// What happens to each pairing and each device watched, for one
    /// reader.
    pub fn happenings(&self) -> async_channel::Receiver<Happening> {
        self.happenings.clone()
    }

    /// Stops it: a pairing under way is cancelled, its device disarmed
    /// and reported [`Refusal::Interrupted`], and the thread ends.
    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = self.stop.try_send(());
        self.pairs.close();
        self.others.close();
        self.asks.close();
        self.watches.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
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
    heard: Heard,
    happenings: async_channel::Receiver<Happening>,
}

/// When each device watched last reported, in milliseconds since 1970, by
/// node id: a report that only says the device is there too.
#[derive(Clone, Default)]
struct Heard(Arc<std::sync::Mutex<std::collections::BTreeMap<u64, i64>>>);

impl Heard {
    fn now(&self, node_id: u64) {
        if let Ok(mut heard) = self.0.lock() {
            heard.insert(node_id, now_unix_ms());
        }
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
    /// Queues `request`; `false` when the controller has stopped.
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
        self.heard.0.lock().ok()?.get(&node_id).copied()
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
    pub fn happenings(&self) -> async_channel::Receiver<Happening> {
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

    /// Whether this machine has a route to the device with node id
    /// `node_id`: `None` when it can't be found by mDNS at all.
    pub async fn route(&self, node_id: u64) -> Option<bool> {
        let (answer, answered) = async_channel::bounded(1);
        self.others
            .try_send(Request::Route { node_id, answer })
            .ok()?;
        answered.recv().await.ok().flatten()
    }

    /// Sends `asking` to the device with node id `node_id` over its
    /// operational session, waiting at most `timeout_ms` in all, the
    /// session opened included. Calls to one device go in the order
    /// asked; calls to different devices don't wait on each other.
    pub async fn ask(&self, node_id: i64, asking: Asking, timeout_ms: u64) -> Answered {
        let Ok(node_id) = u64::try_from(node_id) else {
            return Answered::Unreachable;
        };
        let (answer, answered) = async_channel::bounded(1);
        let ask = Ask {
            node_id,
            asking,
            timeout_ms,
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
    heard: Heard,
    happened: async_channel::Sender<Happening>,
    stopped: async_channel::Receiver<()>,
    stopping: Arc<AtomicBool>,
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
    let node = Node {
        matter,
        crypto: &crypto,
        fab_idx,
        config: &config,
        lines: &lines,
        mdns: &mdns,
        removing: std::cell::RefCell::default(),
    };
    futures_lite::future::block_on(async {
        let mut transport = pin!(matter.run(&crypto, &socket, &socket, NoNetwork));
        let mut discovery = pin!(mdns.run(matter, &crypto));
        let mut work = pin!(node.work());
        let _ = select3(&mut transport, &mut discovery, &mut work).await;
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
    /// The devices being removed now, whose sessions their subscriptions
    /// leave alone: a device says it is leaving before it answers.
    removing: std::cell::RefCell<Vec<u64>>,
}

impl<C: Crypto> Node<'_, C> {
    /// Pairings one at a time, beside removals and route checks, calls and
    /// subscriptions, until the controller is stopped.
    async fn work(&self) -> Result<(), Error> {
        let mut pairing = pin!(self.pairings());
        // Removals end when the controller stops; a pairing under way
        // still has its device to disarm.
        let mut others = pin!(async {
            let _ = futures_lite::future::zip(
                futures_lite::future::zip(self.others(), self.asks()),
                self.subscriptions(),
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
                )
                .await;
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
                Ok(Request::Pair(_)) => {}
            }
        }
    }

    async fn tell(&self, happening: Happening) {
        let _ = self.lines.happened.send(happening).await;
    }

    async fn step(&self, request: &PairRequest, step: Step, fail_safe_until: Option<u64>) {
        self.tell(Happening::Step {
            pairing: request.pairing,
            step,
            fail_safe_until,
        })
        .await;
    }

    async fn failed(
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
        })
        .await;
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
        let mut pase = None;
        let outcome = self.pair_steps(request, &mut pase).await;
        match outcome {
            Ok(()) => {}
            Err(Ended {
                refusal,
                detail,
                holds,
                route,
            }) => {
                if let Some(session) = pase
                    && !holds
                {
                    self.disarm(session).await;
                }
                if let Some(session) = pase {
                    self.end_pase(session);
                }
                self.failed(request, refusal, &detail, holds, route).await;
            }
        }
    }

    async fn pair_steps(&self, request: &PairRequest, pase: &mut Option<u32>) -> Result<(), Ended> {
        // 1. Finding, and 2. opening: each device that answered, until one
        // opens. A manual code's discriminator is four bits, so devices
        // that aren't the one meant often share it: one the passcode
        // doesn't open is left out of the next search, which goes on
        // a few seconds more (chunk MT3).
        self.step(request, Step::Finding, None).await;
        let mut until = std::time::Instant::now() + StdDuration::from_secs(FIND_SECS);
        let mut tried: Vec<u64> = Vec::new();
        let mut refused: Option<Ended> = None;
        let mut opening = false;
        let session = loop {
            let candidates = match self.find(request.code.discriminator, &tried, until).await {
                Ok(candidates) => candidates,
                Err(ended) if ended.refusal == Refusal::NotFound => {
                    return Err(refused.unwrap_or(ended));
                }
                Err(ended) => return Err(ended),
            };
            if !opening {
                self.step(request, Step::Opening, None).await;
                opening = true;
            }
            match self.open(&candidates, &request.code).await {
                Ok(session) => break session,
                Err(ended) if ended.refusal == Refusal::WrongCode => {
                    tried.extend(candidates.iter().map(|(id, _)| *id));
                    refused = Some(ended);
                    until = until
                        .min(std::time::Instant::now() + StdDuration::from_secs(FIND_AGAIN_SECS));
                }
                Err(ended) => return Err(ended),
            }
        };
        *pase = Some(session);

        // 3. The fail-safe.
        self.arm(session, FAIL_SAFE_SECS)
            .await
            .map_err(|failure| failure.ended("arming the fail-safe", Refusal::Refused))?;
        let fail_safe_until = now_unix() + u64::from(FAIL_SAFE_SECS);

        // 4. Attestation.
        self.step(request, Step::Attesting, Some(fail_safe_until))
            .await;
        let attested = self.attest(session).await?;

        // 5. Its certificate, with Jadpo's admin entry.
        self.step(request, Step::Issuing, Some(fail_safe_until))
            .await;
        let certificate = self.issue(session, request.node_id, &attested.dac).await?;

        // 6. Its record.
        self.step(request, Step::Reading, Some(fail_safe_until))
            .await;
        let report = self
            .read(session, &attested)
            .await
            .map_err(|failure| failure.ended("reading its endpoints", Refusal::Refused))?;

        // 7. CASE and CommissioningComplete, then its label.
        self.step(request, Step::Completing, Some(fail_safe_until))
            .await;
        self.complete(request.node_id).await?;
        self.end_pase(session);
        *pase = None;
        self.label(request.node_id).await;

        log::info!(
            "matter: paired node {:016X}, {} endpoints",
            request.node_id,
            report.description.endpoints.len()
        );
        self.tell(Happening::Paired {
            pairing: request.pairing,
            node_id: request.node_id,
            report,
            authority: attested.authority,
            certificate,
        })
        .await;
        Ok(())
    }

    /// Each device advertising `discriminator`, by its instance id, with
    /// its addresses, those this machine has no route to left out, and
    /// those in `tried` left out whole; searched for until `until`.
    async fn find(
        &self,
        discriminator: Discriminator,
        tried: &[u64],
        until: std::time::Instant,
    ) -> Result<Vec<(u64, Vec<Address>)>, Ended> {
        let query = MdnsBrowseQuery::Commissionable(discriminator.filter());
        let mut unroutable = false;
        loop {
            if self.lines.stopping.load(Ordering::SeqCst) {
                return Err(Ended::stopped());
            }
            let mut ids = Vec::new();
            let searched = self
                .cancellable(
                    10,
                    self.matter.transport().browse(&query, 1_500, |found| {
                        if let MdnsBrowseMatch::Commissionable { id } = found
                            && ids.len() < 8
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
            let mut found = Vec::new();
            for id in ids {
                if let Ok(addrs) = self
                    .cancellable(8, self.matter.transport().resolve_commissionable_addrs(id))
                    .await
                {
                    let mut device = Vec::new();
                    for addr in addrs.into_iter().filter(|addr| self.mdns.accepts(addr)) {
                        if crate::route::routable(&addr) {
                            device.push(addr);
                        } else {
                            unroutable = true;
                        }
                    }
                    if !device.is_empty() {
                        found.push((id, device));
                    }
                }
            }
            if !found.is_empty() {
                return Ok(found);
            }
            if std::time::Instant::now() >= until {
                return Err(Ended {
                    refusal: Refusal::NotFound,
                    detail: if unroutable {
                        format!(
                            "a device answered, but only from addresses this machine has no route to; {}",
                            crate::route::ADVICE
                        )
                    } else {
                        format!(
                            "no device with discriminator {} answered on the network within {FIND_SECS} seconds",
                            discriminator.shown()
                        )
                    },
                    holds: false,
                    route: unroutable,
                });
            }
        }
    }

    /// A PASE session with the first device the passcode opens. Each is
    /// tried at each of its addresses until one answers: a device that
    /// refuses the passcode isn't asked again.
    async fn open(&self, devices: &[(u64, Vec<Address>)], code: &Code) -> Result<u32, Ended> {
        let mut worst = Refusal::TimedOut;
        for (_, addrs) in devices {
            for addr in addrs {
                match self
                    .cancellable(
                        STEP_SECS,
                        Exchange::establish_pase(self.matter, self.crypto, *addr, *code.passcode),
                    )
                    .await
                {
                    Ok(session) => return Ok(session),
                    Err(Failure::Stopped) => return Err(Ended::stopped()),
                    // The device took the request at this address and
                    // never answered, as one busy pairing with someone
                    // else may: its other addresses reach the same device,
                    // so the next device is tried instead (chunk MT3).
                    Err(Failure::Late) => break,
                    // Nothing took the request: the device may answer at
                    // its next address.
                    Err(Failure::Matter(error)) if error.is_peer_unresponsive() => {}
                    Err(Failure::Matter(error)) if error.code() == ErrorCode::Busy => {
                        if worst != Refusal::WrongCode {
                            worst = Refusal::Refused;
                        }
                        break;
                    }
                    Err(Failure::Matter(_)) => {
                        worst = Refusal::WrongCode;
                        break;
                    }
                }
            }
        }
        Err(Ended {
            refusal: worst,
            detail: match worst {
                Refusal::WrongCode => {
                    "the passcode didn't open a session with the device".to_string()
                }
                Refusal::Refused => "the device is busy pairing with someone else".to_string(),
                _ => "the device stopped answering as the session opened".to_string(),
            },
            holds: false,
            route: false,
        })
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
        let reading =
            |failure: Failure| failure.ended("reading its attestation", Refusal::Attestation);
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
        let ipk = *fabric.ipk();
        let admin = fabric.node_id();
        let vendor = fabric.vendor_id();
        let added = async {
            let handle = self
                .exchange(session)?
                .operational_credentials()
                .add_noc(ROOT, |req| {
                    req.noc_value(OctetStr::new(&noc))?
                        .icac_value(Some(OctetStr::new(&icac)))?
                        .ipk_value(OctetStr::new(&ipk))?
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
        let network = self
            .bounded(STEP_SECS, async {
                Ok(self
                    .exchange(session)?
                    .network_commissioning()
                    .feature_map_read(ROOT)
                    .await
                    .map_or(Network::Ethernet, Network::from_features))
            })
            .await?;
        Ok(DeviceReport {
            vendor_id: attested.vendor_id,
            product_id: attested.product_id,
            network,
            attestation: attested.attestation,
            description: self.described(session).await?,
        })
    }

    /// What a paired device says it is now, over its operational session;
    /// `None` when it doesn't answer within a step's time.
    async fn describe(&self, node_id: u64) -> Option<Description> {
        let reading = async {
            let exchange =
                Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id).await?;
            let session = exchange.id().session_id();
            drop(exchange);
            Ok::<_, Error>(self.described(session).await.ok())
        };
        self.bounded(STEP_SECS, reading).await.ok().flatten()
    }

    /// Its basic information and each endpoint's device types, clusters
    /// and feature maps.
    async fn described(&self, session: u32) -> Result<Description, Failure> {
        let text = |max: usize| {
            move |read: Result<rs_matter::tlv::Utf8Str<'_>, Error>| {
                read.ok().and_then(|text| device::cleaned(text, max))
            }
        };
        let basic = self.exchange(session).map_err(Failure::Matter)?;
        let vendor_name = self
            .bounded(
                STEP_SECS,
                basic
                    .basic_information()
                    .vendor_name_read_with(ROOT, text(device::NAME_MAX)),
            )
            .await?;
        let product_name = self
            .bounded(STEP_SECS, async {
                self.exchange(session)?
                    .basic_information()
                    .product_name_read_with(ROOT, text(device::NAME_MAX))
                    .await
            })
            .await?;
        // Optional attributes: a device without them answers with an
        // error, which is none.
        let serial_number = self
            .bounded(STEP_SECS, async {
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
            .bounded(STEP_SECS, async {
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
            .bounded(STEP_SECS, async {
                self.exchange(session)?
                    .basic_information()
                    .software_version_string_read_with(ROOT, text(device::VERSION_MAX))
                    .await
            })
            .await?;
        let parts: Vec<u16> = self
            .bounded(STEP_SECS, async {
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
            endpoints.push(self.read_endpoint(session, number).await?);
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

    async fn read_endpoint(&self, session: u32, number: u16) -> Result<EndpointReport, Failure> {
        let device_types: Vec<u32> = self
            .bounded(STEP_SECS, async {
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
            .bounded(STEP_SECS, async {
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
                .bounded(STEP_SECS, self.feature_map(session, number, cluster))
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

    /// Step 7: CASE with the device's new certificate, and
    /// `CommissioningComplete` over it.
    async fn complete(&self, node_id: u64) -> Result<(), Ended> {
        let mut last = Failure::Late;
        for _ in 0..CASE_ATTEMPTS {
            let opened = self
                .cancellable(
                    STEP_SECS,
                    Exchange::initiate_with_transport(
                        self.matter,
                        self.crypto,
                        self.fab_idx,
                        node_id,
                        TransportPreference::Mrp,
                    ),
                )
                .await;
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
        Err(last.ended("opening its operational session", Refusal::TimedOut))
    }

    /// The fabric's label, set over the device's operational session: a
    /// device that refuses it, as one that holds another fabric with the
    /// same label does, is paired all the same.
    async fn label(&self, node_id: u64) {
        let label = self.config.label.clone();
        let set = self
            .bounded(STEP_SECS, async {
                let exchange =
                    Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id).await?;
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
        self.removing.borrow_mut().retain(|known| *known != node_id);
        removal
    }

    async fn remove_fabric(&self, node_id: u64) -> Removal {
        let opened = self
            .cancellable(
                STEP_SECS,
                Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id),
            )
            .await;
        let exchange = match opened {
            Ok(exchange) => exchange,
            Err(Failure::Matter(error)) if error.code() == ErrorCode::NoSharedTrustRoots => {
                return Removal::Left;
            }
            Err(_) => return Removal::Unreachable,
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
                let exchange =
                    Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id).await?;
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

    async fn route(&self, node_id: u64) -> Option<bool> {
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
        if addrs.is_empty() {
            return None;
        }
        Some(addrs.iter().any(crate::route::routable))
    }

    // --- commands, reads and writes ------------------------------------

    /// The calls asked of devices, [`ASKING_AT_ONCE`] at a time, each
    /// device's in the order asked, until the controller stops.
    async fn asks(&self) -> Result<(), Error> {
        let queue = Queue::new();
        let taking = async {
            while let Ok(ask) = self.lines.asks.recv().await {
                queue.waiting.borrow_mut().push_back(ask);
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
                let answered = self.ask(&ask).await;
                ask.answer(answered);
                queue.done(node_id);
            }
        };
        // As many as ASKING_AT_ONCE.
        let workers = futures_lite::future::zip(
            futures_lite::future::zip(worker(), worker()),
            futures_lite::future::zip(worker(), worker()),
        );
        let _ = futures_lite::future::zip(taking, workers).await;
        Ok(())
    }

    /// One call: its device's operational session, then its request,
    /// within its time in all.
    async fn ask(&self, ask: &Ask) -> Answered {
        let started = std::time::Instant::now();
        let total = StdDuration::from_millis(ask.timeout_ms);
        let left = || total.saturating_sub(started.elapsed());
        // A request that can't be written never goes.
        if !writable(&ask.asking) {
            return Answered::Unreachable;
        }
        let mut opening = pin!(Exchange::initiate(
            self.matter,
            self.crypto,
            self.fab_idx,
            ask.node_id
        ));
        let exchange = match select(&mut opening, Timer::after(embassy(left()))).await {
            Either::First(Ok(exchange)) => exchange,
            Either::First(Err(_)) | Either::Second(()) => return Answered::Unreachable,
        };
        if left().is_zero() {
            return Answered::Unreachable;
        }
        ask.sent.set(true);
        let mut sending = pin!(send(exchange, &ask.asking));
        match select(&mut sending, Timer::after(embassy(left()))).await {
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
            wake: async_channel::unbounded(),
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

fn embassy(duration: StdDuration) -> Duration {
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
/// is left out, since rs-matter's own come to that too: it may have acted.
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
            | ErrorCode::NotFound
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

/// Sends `asking` on `exchange`, and reads its answer, every chunk of it.
async fn send(exchange: Exchange<'_>, asking: &Asking) -> Result<Answered, Error> {
    match asking {
        Asking::Invoke {
            endpoint,
            cluster,
            command,
            fields,
        } => {
            let (endpoint, cluster, command) = (*endpoint, *cluster, *command);
            let mut chunk = exchange
                .invoke_with(None, |request| {
                    request
                        .invoke_requests()?
                        .push()?
                        .path(endpoint, cluster, command)?
                        .data(|w| {
                            crate::tlv::write_struct(w, &TLVTag::Context(1), fields)?;
                            Ok(())
                        })?
                        .end()?
                        .end()?
                        .end()
                })
                .await?;
            let mut answered = Answered::Done;
            loop {
                if let Some(response) = chunk.response()?
                    && let Some(responses) = response.invoke_responses.as_ref()
                {
                    for response in responses.iter() {
                        if let Ok(CmdResp::Status(status)) = response
                            && status.status.status != IMStatusCode::Success
                        {
                            answered = Answered::Status(status_code(status.status.status));
                        }
                    }
                }
                match chunk.complete().await {
                    Ok(Some(next)) => chunk = next,
                    // The answer is in; an acknowledgement lost after it
                    // changes nothing.
                    Ok(None) | Err(_) => break,
                }
            }
            Ok(answered)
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
            for status in handle.response()?.write_responses.iter() {
                let status = status?.status.status;
                if status != IMStatusCode::Success {
                    return Ok(Answered::Status(status_code(status)));
                }
            }
            Ok(Answered::Done)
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
            let mut attributes: Vec<(u32, Tlv)> = Vec::new();
            loop {
                if let Some(reports) = chunk.response()?.attr_reports.as_ref() {
                    for report in reports.iter() {
                        match report? {
                            AttrResp::Data(data) => {
                                let Some(attribute) = data.path.attr else {
                                    continue;
                                };
                                let value = Tlv::read(&data.data)?;
                                kept(
                                    &mut attributes,
                                    attribute,
                                    data.path.list_index.is_some(),
                                    value,
                                );
                            }
                            AttrResp::Status(status) => {
                                // The endpoint or cluster isn't there: a
                                // wildcard read leaves out each attribute
                                // the cluster lacks, without a status.
                                if status.path.attr.is_none()
                                    && status.status.status != IMStatusCode::Success
                                {
                                    return Ok(Answered::Status(status_code(status.status.status)));
                                }
                            }
                        }
                    }
                }
                match chunk.complete().await? {
                    Some(next) => chunk = next,
                    None => break,
                }
            }
            // A cluster always has its global attributes: none at all is a
            // wildcard read of a cluster or endpoint that isn't there, which
            // a device leaves out without a status.
            if attributes.is_empty() {
                return Ok(Answered::Status(status_code(
                    IMStatusCode::UnsupportedCluster,
                )));
            }
            Ok(Answered::Attributes(attributes))
        }
    }
}

/// Keeps one attribute a read reported: a list sent as its items, each
/// with a list index, added to what came before it.
fn kept(attributes: &mut Vec<(u32, Tlv)>, attribute: u32, item: bool, value: Tlv) {
    if item {
        match attributes.iter_mut().find(|(id, _)| *id == attribute) {
            Some((_, Tlv::List(items))) => items.push(value),
            Some((_, other)) => *other = Tlv::List(vec![value]),
            None => attributes.push((attribute, Tlv::List(vec![value]))),
        }
        return;
    }
    match attributes.iter_mut().find(|(id, _)| *id == attribute) {
        Some((_, kept)) => *kept = value,
        None => attributes.push((attribute, value)),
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
