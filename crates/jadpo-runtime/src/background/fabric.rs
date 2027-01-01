//! Holding the app's Matter fabric (area 11, "Where it runs"; chunk MT1):
//! what a native server runs beside its tick, on its first worker, when
//! its plan keeps a `Driver.matter` connection.
//!
//! Of a deployable's servers one holds the fabric, by a lock in the events
//! store ([`crate::Database::hold`]); the others wait as standbys: each
//! answers `/health/ready` as not ready and serves nothing else
//! ([`standby`]), tries for the lock every few seconds, and takes the
//! fabric within ten seconds of its holder stopping. The holder makes the
//! fabric's row in `jadpo_matter_fabric` the first time, reads the next
//! node id and how many devices it has, and checks it still holds the lock
//! as long as it runs, beside its work and never after it: a check that
//! isn't answered in time counts as the lock lost, so two servers never
//! run one fabric. What a fabric is, and the devices on it, is the native
//! host's controller's ([`Controller`]); this only says when this server
//! holds it.

use std::rc::Rc;

use jadpo_std::matter::Standing;
use zeroize::Zeroizing;

use crate::holding::{Duty, Lanes, tend};
use crate::program::race::{First, race};
use crate::{Executor, Host, SqlValue};

/// Makes the fabric's row, the first time a server holds it: its id and
/// the node id the first device is given, which only grows.
pub const MAKE: &str = "INSERT INTO \"jadpo_matter_fabric\" (\"fabric_id\", \"next_node_id\", \"made_at\") VALUES ($1, $2, $3) ON CONFLICT (\"fabric_id\") DO NOTHING";

/// The fabric's next node id, how many devices it has, and how many of
/// them answered when last heard from.
pub const READ: &str = "SELECT \"f\".\"next_node_id\", (SELECT count(*) FROM \"jadpo_matter_devices\" AS \"d\" WHERE \"d\".\"fabric_id\" = \"f\".\"fabric_id\"), (SELECT count(*) FROM \"jadpo_matter_devices\" AS \"r\" WHERE \"r\".\"fabric_id\" = \"f\".\"fabric_id\" AND \"r\".\"reachable\") FROM \"jadpo_matter_fabric\" AS \"f\" WHERE \"f\".\"fabric_id\" = $1";

/// What the events store says of a fabric as a server takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The node id the next device paired is given.
    pub next_node_id: i64,
    /// How many devices the fabric has.
    pub devices: i64,
    /// How many of them answered when last heard from.
    pub reachable: i64,
}

/// A pairing the controller is given (chunk MT3): its id, the node id
/// the device is given, and the code's passcode and discriminator, which
/// nothing logs or keeps.
pub struct Pairing {
    pub pairing: [u8; 16],
    pub node_id: i64,
    pub code: jadpo_std::matter::setup_code::SetupCodeParts,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pairing")
            .field("node_id", &self.node_id)
            .finish_non_exhaustive()
    }
}

/// What a device was found to be as it paired, by Matter's numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub vendor_id: u16,
    pub product_id: u16,
    /// `Matter.Network`'s value: `ethernet`, `wifi` or `thread`.
    pub network: &'static str,
    /// `Matter.Attestation`'s value: `production` or `test`.
    pub attestation: &'static str,
    /// Its attestation certificates by issuer and serial number, as JSON
    /// the controller writes and reads: what a later release's revocation
    /// lists are asked by. `None` for a simulated device, which has none.
    pub attested_by: Option<String>,
    /// Each revocation list this release couldn't read that may name one
    /// of them: its name, and why it wasn't read.
    pub unread: Vec<(String, String)>,
    pub description: Description,
}

/// What a device says of itself, which an update may change (chunk MT6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub vendor_name: Option<String>,
    pub product_name: Option<String>,
    pub serial_number: Option<String>,
    pub unique_id: Option<String>,
    pub software_version: Option<String>,
    /// Every endpoint but the root.
    pub endpoints: Vec<ReportEndpoint>,
}

/// One endpoint a device reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportEndpoint {
    pub number: u16,
    pub device_types: Vec<u32>,
    pub clusters: Vec<u32>,
    /// Each of its clusters' feature map, by cluster id.
    pub features: Vec<(u32, u32)>,
}

/// A device the controller keeps a subscription on (area 11,
/// "Subscriptions"; chunk MT6): the clusters whose reports the app takes
/// that it has, by id, and how often it reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub node_id: i64,
    pub clusters: Vec<u32>,
    /// Where the app takes where people are, each endpoint with each of its
    /// clusters Jadpo has no types for: the controller knows which of them
    /// say it.
    pub positions: Vec<(u16, u32)>,
    pub min_interval_ms: u64,
    pub max_interval_ms: u64,
}

/// One cluster of one endpoint, as a device's report gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reported {
    pub endpoint: u16,
    pub cluster: u32,
    /// The device's data version of the cluster; `None` for a simulated
    /// device, which keeps none.
    pub version: Option<u32>,
    /// Attributes by id: every one in a subscription's first report, those
    /// that changed in a later one.
    pub attributes: Vec<(u32, jadpo_std::matter::Element)>,
}

/// What happened to a pairing the controller was given, or to a device it
/// watches.
#[derive(Clone, Debug, PartialEq)]
pub enum Happening {
    /// It began `step` (`finding`, `opening`, `attesting`, `issuing`,
    /// `reading`, `joining` for a device given a network, or
    /// `completing`); the device's fail-safe, once armed, passes at
    /// `fail_safe_until`, in milliseconds. `bluetooth`: it is reached over
    /// Bluetooth, being on no network yet. `network`: at `joining`, the
    /// kind it is given, `wifi` or `thread`.
    Step {
        pairing: [u8; 16],
        step: &'static str,
        fail_safe_until: Option<i64>,
        bluetooth: bool,
        network: Option<&'static str>,
    },
    /// The device joined, holding `certificate`, Matter TLV.
    Paired {
        pairing: [u8; 16],
        node_id: i64,
        report: Box<Report>,
        certificate: Vec<u8>,
    },
    /// It didn't, for `refusal`, a `Matter.PairingRefusal`'s value. `holds`:
    /// the device may hold the fabric's certificate even so. `route`: its
    /// addresses were all on a network this machine has no route to.
    /// `detail`: which check failed, or what the device answered, for the
    /// log and an operator; never anything secret.
    Failed {
        pairing: [u8; 16],
        node_id: i64,
        refusal: &'static str,
        holds: bool,
        route: bool,
        detail: Option<String>,
    },
    /// A watched device reported, or answered again: what of the clusters
    /// it is watched for, and what it says it is now, its feature maps
    /// left out, when the report said any of that. The controller had it
    /// at `received_at`, in milliseconds.
    Reported {
        node_id: i64,
        received_at: i64,
        clusters: Vec<Reported>,
        description: Option<Description>,
    },
    /// A watched device went without a report for too long and doesn't
    /// answer.
    Unreachable { node_id: i64 },
    /// A watched device no longer holds the fabric.
    Left { node_id: i64 },
    /// Part of the controller stopped, as when the network's socket fails,
    /// and is started again: what, and why.
    Trouble { what: &'static str, message: String },
    /// Something happened to the connection's own Thread radio (area 11,
    /// "Through a radio of Jadpo's own"; chunk MT12).
    Radio(Radio),
}

/// What happened to a Thread radio of Jadpo's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Radio {
    /// Its device can't be used, for `message`, and is looked for again.
    Refused { message: String },
    /// It is on its network as `role`: `child`, `router` or `leader`.
    /// `firmware` is the radio's own name for itself.
    Joined {
        firmware: String,
        role: &'static str,
    },
    /// It was in use and is lost, for `message`, and is looked for again.
    Lost { message: String },
    /// It is given up until the app restarts, for `message`.
    Stopped { message: String },
    /// As its network's border router (area 11, "Jadpo as a border router";
    /// chunk MT17), Jadpo announces a route to `route` on `interface`, and
    /// gives the network there the address range `range` if it had none.
    Announced {
        interface: String,
        route: String,
        range: Option<String>,
    },
    /// It announces nothing there, for `message`.
    Unannounced { message: String },
    /// Nothing there finds the Thread network's devices, for `message`
    /// (chunk MT18).
    Unpublished { message: String },
    /// Nothing passes between the Thread network and the home's by IPv6, for
    /// `message` (chunk MT19).
    Unreached { message: String },
}

/// What this release's revocation lists say of a paired device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revocation {
    /// None names one of its certificates.
    Clear,
    /// Whether one does isn't known: a list that may couldn't be read as
    /// the release was made, or the device paired before Jadpo kept what a
    /// list names it by.
    Unknown,
    /// One does.
    Revoked,
}

/// How a removal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// The device forgot the fabric when told to.
    Removed,
    /// It no longer held it.
    Left,
    /// It didn't answer.
    Unreachable,
}

/// The code that pairs a shared device with another app, given to the
/// operator who asked, wiped once they have it, and kept or logged nowhere.
pub struct SharingCode {
    /// Its eleven digits.
    pub manual: Zeroizing<String>,
    /// The text its QR code holds.
    pub qr: Zeroizing<String>,
    /// Whether it replaced one Jadpo gave before, which opens nothing now.
    pub replaced: bool,
}

impl std::fmt::Debug for SharingCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharingCode")
            .field("replaced", &self.replaced)
            .finish_non_exhaustive()
    }
}

/// How opening a device's pairing window for another app went.
#[derive(Debug)]
pub enum Shared {
    Opened(SharingCode),
    /// Another app, or the device's own button, has it open.
    WindowOpen,
    /// Another app is pairing with it or changing it now.
    Busy,
    /// It refused, with this interaction-model status code.
    Refused(u8),
    /// It didn't answer.
    Unreachable,
}

/// What an operator asks of the fabric through `jadpo matter`.
#[derive(Debug)]
pub enum Asked {
    /// `jadpo matter pair`: pair the device whose code this is.
    Pair {
        code: jadpo_std::matter::setup_code::SetupCodeParts,
        label: Option<String>,
    },
    /// `jadpo matter devices`.
    Devices,
    /// `jadpo matter devices show <device>`.
    Device { device: String },
    /// `jadpo matter remove <device>`, `--forget` or not.
    Remove { device: String, forget: bool },
    /// `jadpo matter share <device>`: open its pairing window for this
    /// many minutes.
    Share { device: String, minutes: u16 },
    /// `jadpo matter read <device> <endpoint> <cluster>`: what the device
    /// holds of any cluster now, by Matter's numbers.
    Read {
        device: String,
        endpoint: u16,
        cluster: u32,
    },
    /// `jadpo matter log`: the entries sent from `since`, in milliseconds
    /// since 1970, newest first, of one device or one principal's.
    Log {
        since: i64,
        device: Option<String>,
        by: Option<String>,
    },
    /// `jadpo matter simulate <device type>`, on `jadpo dev` alone.
    Simulate {
        device_type: String,
        label: Option<String>,
    },
}

/// One request from an operator, with where to say what happens: a JSON
/// object a line, until `say` gives `false`, when no one listens.
pub struct Request {
    pub asked: Asked,
    pub say: Box<dyn Fn(String) -> bool + Send>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("asked", &self.asked)
            .finish_non_exhaustive()
    }
}

/// What the controller has next for the server that holds the fabric.
#[derive(Debug)]
pub enum Next {
    Happened(Happening),
    Asked(Request),
    /// The controller stopped by itself, and nothing more happens until
    /// [`Controller::start`] starts it again.
    Stopped,
}

/// A Matter connection's controller, as the native host runs it: one a
/// process, shared by its workers.
pub trait Controller {
    /// Where this server stands with the fabric now.
    fn standing(&self) -> Standing;

    /// The fabric's id, as its setting holds it, in 16 hexadecimal digits;
    /// `None` for `jadpo dev`'s stand-in, which has no fabric to hold.
    fn fabric_id(&self) -> Option<String>;

    /// What this release's revocation lists say of each device, given what
    /// was kept of its certificates as it paired ([`Report::attested_by`]),
    /// in the same order: `Err` why the lists can't be read, and the fabric
    /// isn't taken.
    fn revocations(&self, attested_by: &[Option<String>]) -> Result<Vec<Revocation>, String>;

    /// The devices with the node ids `nodes` are revoked, and no others:
    /// told as this server takes the fabric, before it starts.
    fn revoked(&self, _nodes: Vec<i64>) {}

    /// Whether the device with node id `node_id` is one of those.
    fn is_revoked(&self, _node_id: i64) -> bool {
        false
    }

    /// This server holds the fabric now, which the store keeps as `kept`.
    fn took(&self, kept: Kept);

    /// Starts the controller, unless it runs: `Err` why it can't, as when
    /// `interface:` names none this machine has. The fabric is held all the
    /// same, each device unreachable, and it is tried again at each check
    /// of the lock.
    fn start(&self) -> Result<(), String> {
        Ok(())
    }

    /// Whether the controller runs, which it does while the fabric is held
    /// unless it couldn't start or stopped by itself.
    fn running(&self) -> bool {
        true
    }

    /// Whether the controller, though it runs, keeps failing to hear its
    /// devices or to find them.
    fn failing(&self) -> bool {
        false
    }

    /// This server holds it no more: it is stopping, or lost its lock.
    /// Finishes once the controller has stopped, a pairing under way undone
    /// on its device first.
    fn lost(&self) -> crate::LocalFuture<'_, ()>;

    /// How many of the fabric's devices answer now, and how many it has:
    /// what `/health/ready` lists, never failing for a device that is off.
    fn devices(&self) -> (u64, u64);

    /// Says the fabric has `devices` now, `reachable` of them answering.
    fn counted(&self, _devices: i64, _reachable: i64) {}

    /// Starts `pairing`, after those before it; `false` when the
    /// controller isn't running, as on a standby or `jadpo dev`'s
    /// stand-in.
    fn pair(&self, _pairing: Pairing) -> bool {
        false
    }

    /// Whether `pairing`, which is at `completing`, was kept so: only then
    /// is its device told that the pairing is complete, so a device never
    /// holds a certificate the store doesn't know of.
    fn keeps(&self, _pairing: [u8; 16], _kept: bool) {}

    /// Whether the device with node id `node_id` last said it holds no
    /// fabric of this app's, in an answer that proved nothing of who sent
    /// it: shown, and never acted on.
    fn disowned(&self, _node_id: i64) -> bool {
        false
    }

    /// Takes the device with node id `node_id` off the fabric.
    fn remove(&self, _node_id: i64) -> crate::LocalFuture<'_, Removed> {
        Box::pin(async { Removed::Unreachable })
    }

    /// Opens the pairing window of the device with node id `node_id`, whose
    /// vendor and product are `ids`, for `seconds`, with a code made for it
    /// alone (area 11, "Sharing a device, and its access"; chunk MT11).
    fn share(
        &self,
        _node_id: i64,
        _ids: (u16, u16),
        _seconds: u16,
    ) -> crate::LocalFuture<'_, Shared> {
        Box::pin(async { Shared::Unreachable })
    }

    /// Whether this machine has a route to the device with node id
    /// `node_id`: `None` when it can't be found.
    fn route(&self, _node_id: i64) -> crate::LocalFuture<'_, Option<bool>> {
        Box::pin(async { None })
    }

    /// Keeps a subscription on `watch`'s device from now on, in place of
    /// any before, each report and whether it answers coming from
    /// [`Controller::next`] (chunk MT6).
    fn watch(&self, _watch: Watch) {}

    /// Watches the device with node id `node_id` no longer.
    fn unwatch(&self, _node_id: i64) {}

    /// When the device with node id `node_id` last reported, in
    /// milliseconds, a report that only says it is there too; `None` when
    /// it hasn't since this server took the fabric.
    fn heard(&self, _node_id: i64) -> Option<i64> {
        None
    }

    /// What the device with node id `node_id` says it is now, read afresh:
    /// `None` when it doesn't answer.
    fn describe(&self, _node_id: i64) -> crate::LocalFuture<'_, Option<Description>> {
        Box::pin(async { None })
    }

    /// Asks the device with node id `node_id` `ask` over its session,
    /// Matter sending it again until the device acknowledges it, waiting
    /// at most `timeout_ms` in all (area 11, "Commands, reads and
    /// writes"; chunk MT5).
    fn ask(
        &self,
        _node_id: i64,
        _ask: jadpo_std::matter::Ask,
        _timeout_ms: u64,
    ) -> crate::LocalFuture<'_, jadpo_std::matter::Answered> {
        Box::pin(async { jadpo_std::matter::Answered::Unreachable })
    }

    /// The commands it has sent each device lately, for `rate_limit:`;
    /// `None` keeps them for the whole process, by fabric.
    fn window(&self) -> Option<&Window> {
        None
    }

    /// How the connection's own Thread radio is, in a word, while this
    /// server runs one: `opening`, `refused`, `joining`, `joined`, `lost` or
    /// `stopped`.
    fn radio(&self) -> Option<&'static str> {
        None
    }

    /// Why the connection's own Thread radio couldn't be used if this
    /// server, a standby, took the fabric now, so that it is known before
    /// it does. The radio isn't opened to find out.
    fn radio_refused(&self) -> Option<String> {
        None
    }

    /// Whether it is a test's simulated fabric, whose devices a test makes
    /// with `make.Matter.Device` and whose calls answer through the
    /// connection's fake (area 11, "Matter in development and tests").
    fn simulated(&self) -> bool {
        false
    }

    /// What it has next: a pairing's step or end, what a watched device
    /// reports, or an operator's request; never ends while the controller
    /// runs.
    fn next(&self) -> crate::LocalFuture<'_, Next> {
        Box::pin(std::future::pending())
    }
}

/// Has `jadpo logs` and the collector hear now what was just logged, since
/// no request or tick may come on this worker for a while.
pub(crate) fn heard_now(host: &dyn Host) {
    if let Some(telemetry) = host.telemetry()
        && let Some(sending) = telemetry.left(host)
    {
        host.defer(sending);
    }
}

/// What `/health/ready` lists for the Matter connection `controller`
/// runs, under `integrations`: where this server stands with the fabric,
/// and how many of its devices answer of how many it has, never failing
/// for a device that is off: `{"fabric":"held","reachable":2,"devices":3}`,
/// with `"radio":"joined"`, or the word for how it is otherwise, when it
/// runs a Thread radio, and `"controller":"stopped"` when the controller of
/// a fabric it holds isn't running, or `"failing"` when it keeps failing to
/// hear its devices or to find them. Anyone may read it, so of the radio and
/// its network it says that word alone.
pub fn health(controller: &dyn Controller) -> String {
    let (reachable, devices) = controller.devices();
    let standing = controller.standing();
    let trouble = if standing != Standing::Held {
        ""
    } else if !controller.running() {
        ",\"controller\":\"stopped\""
    } else if controller.failing() {
        ",\"controller\":\"failing\""
    } else {
        ""
    };
    let radio = controller
        .radio()
        .map_or_else(String::new, |word| format!(",\"radio\":\"{word}\""));
    format!(
        "{{\"fabric\":\"{}\",\"reachable\":{reachable},\"devices\":{devices}{radio}{trouble}}}",
        standing.name()
    )
}

/// What an operator is answered when as many requests as are answered at
/// once wait already.
pub fn busy() -> String {
    serde_json::json!({
        "refused": "busy",
        "message": "The app is answering as many requests as it takes at once",
    })
    .to_string()
}

/// The app's Matter connection, by name, when the plan keeps one.
pub fn connection(executor: &dyn Executor) -> Option<&str> {
    jadpo_std::connections::matter(executor.plan().connections)
}

/// Whether this server waits as a standby for the fabric another holds,
/// and so serves nothing but its health checks.
pub fn standby(executor: &dyn Executor, host: &dyn Host) -> bool {
    connection(executor)
        .and_then(|name| host.matter(name))
        .is_some_and(|controller| controller.standing() == Standing::Standby)
}

/// The events store, where the fabric's tables are, as a device's socket
/// finds it (chunk WS4): the one `events: { store: }` names, or else the
/// one the app's queues and outbox are kept in.
pub fn store(executor: &dyn Executor) -> Option<String> {
    let plan = executor.plan();
    plan.events()
        .and_then(|events| events.plan.store.clone())
        .or_else(|| {
            plan.receiving()
                .and_then(|receiving| receiving.queues.first().map(|queue| queue.store.clone()))
        })
        .or_else(|| {
            plan.schedules()
                .and_then(|schedules| schedules.stores.first().cloned())
        })
}

/// Holds the fabric of `executor`'s Matter connection whenever this server
/// has its lock, on `host`, until it begins to shut down.
pub async fn hold(executor: Rc<dyn Executor>, host: Rc<dyn Host>) {
    let Some(name) = connection(executor.as_ref()) else {
        return;
    };
    let Some(controller) = host.matter(name) else {
        return;
    };
    let Some(fabric_id) = controller.fabric_id() else {
        return;
    };
    let Some(store) = store(executor.as_ref()) else {
        return;
    };
    let key = jadpo_std::matter::lock_key(name);
    let lanes = Rc::new(Lanes::default());
    // Whether this server has looked at its radio since it began to wait.
    let mut looked = false;
    // Why it had the lock and didn't take the fabric, as last logged.
    let mut untaken: Option<String> = None;
    loop {
        let Some(database) = host.database(&store) else {
            return;
        };
        let held = match race(host.stopping(), database.hold(key)).await {
            First::Left(()) => return,
            First::Right(Ok(Some(held))) => Some(held),
            First::Right(Ok(None)) => {
                if !std::mem::replace(&mut looked, true)
                    && let Some(message) = controller.radio_refused()
                {
                    let fields = serde_json::Map::from_iter([("message".into(), message.into())]);
                    host.log("matter.radio_refused", fields);
                    heard_now(&*host);
                }
                None
            }
            First::Right(Err(_)) => None,
        };
        if let Some(held) = held {
            looked = false;
            let fabric = Fabric {
                executor: &executor,
                host: &host,
                store: &store,
                fabric_id: &fabric_id,
                controller: &controller,
                lanes: &lanes,
            };
            let ended = race(
                host.stopping(),
                race(losing(host.as_ref(), &*held), holding(&fabric)),
            )
            .await;
            // The lock is kept until the controller has stopped, so the
            // server that takes it next never runs beside it.
            controller.lost().await;
            match ended {
                First::Left(()) => return,
                First::Right(First::Right(Some(why))) => {
                    if untaken.as_ref() != Some(&why) {
                        let fields =
                            serde_json::Map::from_iter([("message".into(), why.clone().into())]);
                        host.log("matter.controller_failed", fields);
                        heard_now(&*host);
                        untaken = Some(why);
                    }
                }
                First::Right(_) => {}
            }
        }
        if let First::Left(()) = race(
            host.stopping(),
            host.sleep(jadpo_std::matter::LOCK_CHECK_MS),
        )
        .await
        {
            return;
        }
    }
}

/// The fabric this server holds, and what its work is done with.
pub(crate) struct Fabric<'a> {
    pub(crate) executor: &'a Rc<dyn Executor>,
    pub(crate) host: &'a Rc<dyn Host>,
    pub(crate) store: &'a str,
    pub(crate) fabric_id: &'a str,
    pub(crate) controller: &'a Rc<dyn Controller>,
    pub(crate) lanes: &'a Rc<Lanes>,
}

/// Ends once the lock is lost: a check says so, or isn't answered in
/// [`jadpo_std::matter::LOCK_ANSWER_MS`], as when the connection to the
/// store is gone and neither side has noticed.
async fn losing(host: &dyn Host, held: &dyn crate::HeldLock) {
    loop {
        host.sleep(jadpo_std::matter::LOCK_CHECK_MS).await;
        let answer = race(
            held.still_held(),
            host.sleep(jadpo_std::matter::LOCK_ANSWER_MS),
        );
        if !matches!(answer.await, First::Left(true)) {
            return;
        }
    }
}

/// While this server has the lock: the fabric's row made and read, each
/// paired device asked about in this release's revocation lists, the
/// controller started, the pairings a stopped server left tidied, then each
/// pairing's steps, each device's reports and each operator's request
/// handled ([`crate::devices`]). Ends only when the store can't say what it
/// keeps of the fabric, or, giving why, when the lists can't be read.
async fn holding(fabric: &Fabric<'_>) -> Option<String> {
    let host = fabric.host.as_ref();
    let database = host.database(fabric.store)?;
    let now = host.now_ms().unwrap_or_default();
    let made = database
        .query_once(
            MAKE,
            &[
                SqlValue::Text(fabric.fabric_id.to_string()),
                SqlValue::Int8(jadpo_std::matter::FIRST_DEVICE_NODE_ID),
                crate::outbox::micros(now),
            ],
        )
        .await;
    if made.is_err() {
        return None;
    }
    let work = crate::devices::Work::new(fabric);
    // Before a command is served or a device listened to.
    match work.recheck().await {
        Ok(()) => {}
        Err(crate::devices::Unchecked::Store) => return None,
        Err(crate::devices::Unchecked::Lists(why)) => return Some(why),
    }
    let Ok(rows) = database
        .query_once(READ, &[SqlValue::Text(fabric.fabric_id.to_string())])
        .await
    else {
        return None;
    };
    let int = |at: usize| {
        rows.first().and_then(|row| match row.get(at) {
            Some(SqlValue::Int8(value)) => Some(*value),
            Some(SqlValue::Int4(value)) => Some(i64::from(*value)),
            _ => None,
        })
    };
    let (Some(next_node_id), Some(devices), Some(reachable)) = (int(0), int(1), int(2)) else {
        return None;
    };
    // Started before the server serves, so its first request finds it.
    work.begin().await;
    fabric.controller.took(Kept {
        next_node_id,
        devices,
        reachable,
    });
    tend(
        &work,
        host,
        jadpo_std::matter::LOCK_CHECK_MS,
        vec![Duty::Check],
    )
    .await;
    None
}

/// The fabric id a test's simulated fabric has: no fabric's but its own.
pub const SIMULATED_FABRIC_ID: &str = "0000000000005e57";

/// When each device's latest commands were sent, for the connection's
/// `rate_limit:` (area 11, "Commands, reads and writes"). Times are on one
/// clock that never goes back, in milliseconds.
#[derive(Debug, Default)]
pub struct Window {
    sent: std::sync::Mutex<Sent>,
}

#[derive(Debug, Default)]
struct Sent {
    times: std::collections::HashMap<[u8; 16], std::collections::VecDeque<i64>>,
    /// When devices with nothing in the window were last let go of.
    cleared: i64,
}

impl Window {
    /// Takes a place for a command to `device` at `now`, in milliseconds:
    /// `false` when it has had `limit.0` within the last `limit.1`.
    pub fn take(&self, device: &[u8; 16], now: i64, limit: (u32, u64)) -> bool {
        let (commands, within) = limit;
        let within = i64::try_from(within).unwrap_or(i64::MAX);
        let mut sent = match self.sent.lock() {
            Ok(sent) => sent,
            Err(poisoned) => poisoned.into_inner(),
        };
        let past = |at: &i64| now.saturating_sub(*at) >= within;
        if past(&sent.cleared) {
            sent.cleared = now;
            sent.times
                .retain(|_, times| times.back().is_some_and(|at| !past(at)));
        }
        let times = sent.times.entry(*device).or_default();
        while times.front().is_some_and(past) {
            times.pop_front();
        }
        if times.len() >= commands as usize {
            return false;
        }
        times.push_back(now);
        true
    }
}

/// A test's simulated fabric (area 11, "Matter in development and
/// tests"): held from the start, with no devices but those the test makes
/// with `make.Matter.Device`, whose calls answer through the connection's
/// fake; its rate limit is its own, so one test's commands never count
/// against another's.
#[derive(Debug, Default)]
pub struct SimulatedFabric {
    window: Window,
}

impl Controller for SimulatedFabric {
    fn standing(&self) -> Standing {
        Standing::Held
    }

    fn fabric_id(&self) -> Option<String> {
        Some(SIMULATED_FABRIC_ID.to_string())
    }

    /// A simulated device has no certificates.
    fn revocations(&self, attested_by: &[Option<String>]) -> Result<Vec<Revocation>, String> {
        Ok(vec![Revocation::Clear; attested_by.len()])
    }

    fn took(&self, _kept: Kept) {}

    fn lost(&self) -> crate::LocalFuture<'_, ()> {
        Box::pin(async {})
    }

    fn devices(&self) -> (u64, u64) {
        (0, 0)
    }

    /// A simulated device leaves when it is asked to.
    fn remove(&self, _node_id: i64) -> crate::LocalFuture<'_, Removed> {
        Box::pin(async { Removed::Removed })
    }

    fn route(&self, _node_id: i64) -> crate::LocalFuture<'_, Option<bool>> {
        Box::pin(async { Some(true) })
    }

    fn window(&self) -> Option<&Window> {
        Some(&self.window)
    }

    fn simulated(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// A fabric this server holds or waits for, whose controller runs or
    /// has stopped, and keeps failing.
    struct Failing(Standing, bool);

    impl Controller for Failing {
        fn standing(&self) -> Standing {
            self.0
        }

        fn fabric_id(&self) -> Option<String> {
            None
        }

        fn revocations(&self, _attested_by: &[Option<String>]) -> Result<Vec<Revocation>, String> {
            Err("no lists".into())
        }

        fn running(&self) -> bool {
            self.1
        }

        fn failing(&self) -> bool {
            true
        }

        fn took(&self, _kept: Kept) {}

        fn lost(&self) -> crate::LocalFuture<'_, ()> {
            Box::pin(async {})
        }

        fn devices(&self) -> (u64, u64) {
            (0, 2)
        }

        fn remove(&self, _node_id: i64) -> crate::LocalFuture<'_, Removed> {
            Box::pin(async { Removed::Removed })
        }

        fn route(&self, _node_id: i64) -> crate::LocalFuture<'_, Option<bool>> {
            Box::pin(async { None })
        }
    }

    /// A server with the lock, its store and its controller at once: three
    /// devices, the last marked revoked by an earlier release.
    struct Rechecking {
        found: Result<Vec<Revocation>, String>,
        /// Whether the store keeps a mark.
        marks: bool,
        asked: RefCell<Vec<String>>,
        logged: RefCell<Vec<(String, serde_json::Value)>>,
        told: RefCell<Option<Vec<i64>>>,
        took: Cell<bool>,
    }

    impl Rechecking {
        fn new(found: Result<Vec<Revocation>, String>, marks: bool) -> Rc<Rechecking> {
            Rc::new(Rechecking {
                found,
                marks,
                asked: RefCell::default(),
                logged: RefCell::default(),
                told: RefCell::default(),
                took: Cell::new(false),
            })
        }

        /// Takes the fabric as far as it can be: what `holding` gives.
        fn takes(self: &Rc<Self>) -> Option<String> {
            let executor: Rc<dyn Executor> = Rc::new(Nothing(crate::Places::default()));
            let host: Rc<dyn Host> = Rc::new(Of(Rc::clone(self)));
            let controller: Rc<dyn Controller> = Rc::new(Of(Rc::clone(self)));
            crate::block_on(holding(&Fabric {
                executor: &executor,
                host: &host,
                store: "main",
                fabric_id: "0000000000000001",
                controller: &controller,
                lanes: &Rc::default(),
            }))
            .expect("it ends")
        }
    }

    struct Of(Rc<Rechecking>);

    struct Nothing(crate::Places);

    impl Executor for Nothing {
        fn places(&self) -> &crate::Places {
            &self.0
        }

        fn run<'a, 'p: 'a>(
            &'a self,
            _: &'a mut crate::Ctx<'p>,
            _: u32,
            _: Vec<jadpo_value::Value>,
        ) -> crate::LocalFuture<'a, crate::Outcome> {
            Box::pin(async { crate::Outcome::Value(jadpo_value::Value::Unit) })
        }
    }

    impl crate::Database for Of {
        fn begin_at(
            &self,
            _: crate::Isolation,
        ) -> crate::LocalFuture<'_, Result<Box<dyn crate::Transaction>, crate::StoreError>>
        {
            Box::pin(async { Err(crate::StoreError::Unavailable) })
        }

        fn query_once<'a>(
            &'a self,
            sql: &'a str,
            params: &'a [SqlValue],
        ) -> crate::LocalFuture<'a, Result<Vec<crate::Row>, crate::StoreError>> {
            Box::pin(async move {
                self.0.asked.borrow_mut().push(sql.to_string());
                if sql == crate::devices::JOINED {
                    let row = |node: i64, revoked: bool| {
                        vec![
                            SqlValue::Int8(node),
                            SqlValue::Uuid([1; 16]),
                            SqlValue::Json("{}".into()),
                            SqlValue::Bool(revoked),
                            SqlValue::Json(r#"{"id":"its id","vendor_id":65521}"#.into()),
                        ]
                    };
                    return Ok(vec![row(1, false), row(2, false), row(3, true)]);
                }
                if sql == crate::devices::MARK_REVOKED {
                    if !self.0.marks {
                        return Err(crate::StoreError::Unavailable);
                    }
                    return Ok(vec![vec![params[1].clone()]]);
                }
                if sql == READ {
                    return Err(crate::StoreError::Unavailable);
                }
                Ok(Vec::new())
            })
        }
    }

    impl Host for Of {
        fn database(&self, _: &str) -> Option<&dyn crate::Database> {
            Some(self)
        }

        fn random(&self, _: &mut [u8]) -> bool {
            false
        }

        fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
            let line = (event.to_string(), fields.into());
            self.0.logged.borrow_mut().push(line);
        }
    }

    impl Controller for Of {
        fn standing(&self) -> Standing {
            Standing::Standby
        }

        fn fabric_id(&self) -> Option<String> {
            None
        }

        fn revocations(&self, attested_by: &[Option<String>]) -> Result<Vec<Revocation>, String> {
            assert_eq!(attested_by.len(), 3);
            self.0.found.clone()
        }

        fn revoked(&self, nodes: Vec<i64>) {
            *self.0.told.borrow_mut() = Some(nodes);
        }

        fn took(&self, _kept: Kept) {
            self.0.took.set(true);
        }

        fn devices(&self) -> (u64, u64) {
            (0, 3)
        }

        fn lost(&self) -> crate::LocalFuture<'_, ()> {
            Box::pin(async {})
        }

        fn remove(&self, _node_id: i64) -> crate::LocalFuture<'_, Removed> {
            Box::pin(async { Removed::Removed })
        }

        fn route(&self, _node_id: i64) -> crate::LocalFuture<'_, Option<bool>> {
            Box::pin(async { None })
        }
    }

    /// A server whose lists don't read, or say less than was asked, or
    /// whose store doesn't keep a mark, doesn't take the fabric.
    #[test]
    fn a_fabric_whose_devices_cant_be_checked_isnt_taken() {
        let unread = Rechecking::new(Err("no lists".into()), true);
        assert_eq!(unread.takes().as_deref(), Some("no lists"));
        let short = Rechecking::new(Ok(vec![Revocation::Clear]), true);
        assert!(short.takes().is_some());
        let found = vec![Revocation::Revoked, Revocation::Clear, Revocation::Clear];
        let unkept = Rechecking::new(Ok(found), false);
        assert_eq!(unkept.takes(), None);
        for server in [unread, short, unkept] {
            assert!(!server.took.get());
            assert_eq!(*server.told.borrow(), None);
            assert!(server.logged.borrow().is_empty());
            assert!(!server.asked.borrow().iter().any(|sql| sql == READ));
        }
    }

    /// A device found revoked is marked and logged; one marked before is
    /// neither, and stays revoked though the lists no longer say so.
    #[test]
    fn a_device_found_revoked_is_marked_and_one_marked_stays_so() {
        let found = vec![Revocation::Revoked, Revocation::Unknown, Revocation::Clear];
        let server = Rechecking::new(Ok(found), true);
        server.takes();
        assert_eq!(*server.told.borrow(), Some(vec![1, 3]));
        let marks = |sql: &&String| sql.as_str() == crate::devices::MARK_REVOKED;
        assert_eq!(server.asked.borrow().iter().filter(marks).count(), 1);
        let logged = server.logged.borrow();
        let [(event, fields)] = &logged[..] else {
            panic!("one line: {logged:?}");
        };
        assert_eq!(event, "matter.device_revoked");
        assert_eq!(fields["node_id"], 1);
        assert_eq!(fields["device_id"], "its id");
        assert_eq!(fields["vendor_id"], 65521);
    }

    #[test]
    fn readiness_says_that_the_controller_keeps_failing() {
        let said = |standing, running| health(&Failing(standing, running));
        assert_eq!(
            said(Standing::Held, true),
            r#"{"fabric":"held","reachable":0,"devices":2,"controller":"failing"}"#
        );
        assert!(said(Standing::Held, false).contains(r#""controller":"stopped""#));
        assert!(!said(Standing::Standby, true).contains("controller"));
    }
}
