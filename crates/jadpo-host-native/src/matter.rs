//! The Matter controller a native server runs (area 11, "Where it runs";
//! chunk MT1): the fabric its setting holds, read once as the server
//! starts and shared by every worker, and where this server stands with
//! it, which the runtime's [`jadpo_runtime::fabric::hold`] moves as the
//! lock in the events store is taken and lost.
//!
//! The setting holds the fabric's keys, which stay here: nothing below
//! prints, logs or returns one. The root key is never in it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use jadpo_matter::OnRadio;
use jadpo_runtime::fabric::{
    Asked, Controller, Description, Happening, Kept, Next, Pairing, Removed, Report,
    ReportEndpoint, Reported, Request, Revocation, Shared as Sharing, SharingCode, Watch,
};
use jadpo_std::matter::Standing;
use serde_json::{Value, json};

use crate::radio::{BorderRouter, Mesh, Radio};

/// What the connection says of how its controller runs: the name other
/// apps show for this one, the interface devices are found on, whether
/// test devices may join, and the Wi-Fi and Thread networks a new device
/// is given, which its `Debug` doesn't show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub label: String,
    pub interface: Option<String>,
    pub test_devices: bool,
    pub wifi: Option<jadpo_matter::Wifi>,
    pub thread: Option<jadpo_matter::ThreadDataset>,
    /// The serial device of Jadpo's own radio on that network (chunk
    /// MT12).
    pub radio: Option<RadioSetting>,
}

/// `thread:`'s `radio:`: the device it names, and the variable that does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioSetting {
    pub device: PathBuf,
    pub variable: String,
}

/// The app's Matter connection's fabric, as one server holds it.
pub struct MatterFabric {
    connection: String,
    /// `None` for `jadpo dev`'s stand-in, before a fabric is made.
    fabric: Option<jadpo_matter::Fabric>,
    settings: Settings,
    standing: AtomicU8,
    next_node_id: AtomicI64,
    devices: AtomicI64,
    /// How many of them answer.
    reachable: AtomicI64,
    /// The controller, running while this server holds the fabric.
    running: Mutex<Option<jadpo_matter::Controller>>,
    /// The trust store, read to ask it about the fabric's devices, for the
    /// controller about to start.
    trust: Mutex<Option<jadpo_matter::TrustStore>>,
    /// The node ids of the devices that are revoked.
    revoked: Mutex<BTreeSet<i64>>,
    handle: Mutex<Option<jadpo_matter::Handle>>,
    /// Its own Thread radio, in use while the controller runs.
    radio: Mutex<Option<Radio>>,
    /// That radio's network's border router, where Jadpo is it, as long as
    /// the server runs (chunks MT16 and MT17).
    border: OnceLock<BorderRouter>,
    /// The network it is on, once it is, which outlasts it.
    mesh: Mesh,
    /// What happened to that radio, for the worker holding the fabric.
    heard: (
        async_channel::Sender<jadpo_runtime::fabric::Radio>,
        async_channel::Receiver<jadpo_runtime::fabric::Radio>,
    ),
    /// Whether a controller was told to stop and hasn't yet.
    stopping: AtomicBool,
    /// What a test has the next stop wait for, until it is sent to.
    #[cfg(test)]
    stop_after: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// Whether `jadpo matter simulate` may add devices: `jadpo dev`'s
    /// fabric alone (chunk MT5).
    simulates: AtomicBool,
    /// What operators ask through `jadpo matter`, for the worker holding
    /// the fabric: at most [`REQUESTS_WAITING`] of them.
    asked: (
        async_channel::Sender<Request>,
        async_channel::Receiver<Request>,
    ),
}

impl std::fmt::Debug for MatterFabric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatterFabric")
            .field("connection", &self.connection)
            .field("standing", &self.standing())
            .finish_non_exhaustive()
    }
}

/// What `jadpo matter fabric show` is told of a fabric: never a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub connection: String,
    pub summary: Option<jadpo_matter::FabricSummary>,
    pub standing: Standing,
    pub next_node_id: i64,
    pub devices: i64,
}

impl MatterFabric {
    /// The fabric of connection `connection`, read from its setting's text
    /// `text` at `now_unix`, its controller run as `settings` say.
    pub fn read(
        connection: &str,
        text: &str,
        now_unix: u64,
        settings: Settings,
    ) -> Result<Arc<MatterFabric>, jadpo_matter::FabricError> {
        let fabric = jadpo_matter::Fabric::from_setting(text, now_unix)?;
        Ok(Arc::new(MatterFabric::of(
            connection,
            Some(fabric),
            settings,
        )))
    }

    /// `jadpo dev`'s stand-in while no fabric is set: no devices, and
    /// nothing to hold.
    pub fn stand_in(connection: &str) -> Arc<MatterFabric> {
        Arc::new(MatterFabric::of(connection, None, Settings::default()))
    }

    fn of(
        connection: &str,
        fabric: Option<jadpo_matter::Fabric>,
        settings: Settings,
    ) -> MatterFabric {
        let standing = match fabric {
            Some(_) => Standing::Standby,
            None => Standing::NoFabric,
        };
        MatterFabric {
            connection: connection.to_string(),
            fabric,
            settings,
            standing: AtomicU8::new(code(standing)),
            next_node_id: AtomicI64::new(jadpo_std::matter::FIRST_DEVICE_NODE_ID),
            devices: AtomicI64::new(0),
            reachable: AtomicI64::new(0),
            running: Mutex::new(None),
            trust: Mutex::new(None),
            revoked: Mutex::default(),
            simulates: AtomicBool::new(false),
            handle: Mutex::new(None),
            radio: Mutex::new(None),
            border: OnceLock::new(),
            mesh: Default::default(),
            heard: async_channel::bounded(RADIO_WAITING),
            stopping: AtomicBool::new(false),
            #[cfg(test)]
            stop_after: Mutex::new(None),
            asked: async_channel::bounded(REQUESTS_WAITING),
        }
    }

    /// Lets `jadpo matter simulate` add simulated devices to this fabric,
    /// as `jadpo dev`'s is.
    pub fn simulating(&self) {
        self.simulates
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The connection's name.
    pub fn connection(&self) -> &str {
        &self.connection
    }

    /// Where this server stands with the fabric now.
    pub fn standing(&self) -> Standing {
        match self.standing.load(Ordering::SeqCst) {
            0 => Standing::Held,
            1 => Standing::Standby,
            _ => Standing::NoFabric,
        }
    }

    /// What `jadpo matter fabric show` prints of it.
    pub fn shown(&self) -> Shown {
        Shown {
            connection: self.connection.clone(),
            summary: self.fabric.as_ref().map(jadpo_matter::Fabric::summary),
            standing: self.standing(),
            next_node_id: self.next_node_id.load(Ordering::SeqCst),
            devices: self.devices.load(Ordering::SeqCst),
        }
    }

    /// The controller one worker's host gives the runtime.
    pub fn controller(self: &Arc<MatterFabric>) -> Rc<dyn Controller> {
        Rc::new(Shared(Arc::clone(self)))
    }

    /// Asks the worker holding the fabric `request`, whose answers come
    /// through its `say`: `busy` when it has as many as it takes already.
    fn ask(&self, request: Request) {
        if let Err(full) = self.asked.0.try_send(request) {
            let _ = (full.into_inner().say)(jadpo_runtime::fabric::busy());
        }
    }

    fn handle(&self) -> Option<jadpo_matter::Handle> {
        lock(&self.handle).clone()
    }

    /// Starts the controller, as this server takes the fabric or once the
    /// one before it has stopped by itself: `Err` why it can't. One that
    /// was told to stop and hasn't yet is waited for, since two would take
    /// the devices' answers from each other.
    fn start(&self) -> Result<(), String> {
        let Some(fabric) = &self.fabric else {
            return Ok(());
        };
        if self.stopping.load(Ordering::SeqCst) {
            return Err("The controller before it hasn't stopped yet".to_string());
        }
        let mut running = lock(&self.running);
        if running
            .as_ref()
            .is_some_and(jadpo_matter::Controller::running)
        {
            return Ok(());
        }
        *lock(&self.handle) = None;
        *running = None;
        let trust = match lock(&self.trust).take() {
            Some(trust) => trust,
            None => trust_store()?,
        };
        let controller = jadpo_matter::Controller::start(jadpo_matter::Config {
            fabric: fabric.clone(),
            label: self.settings.label.clone(),
            interface: self.settings.interface.clone(),
            test_devices: self.settings.test_devices,
            wifi: self.settings.wifi.clone(),
            thread: self.settings.thread.clone(),
            bluetooth: jadpo_matter::Bluetooth::System,
            mesh: self.settings.radio.as_ref().and(self.mesh.shared()),
            trust,
        })
        .map_err(|error| error.to_string())?;
        *lock(&self.handle) = Some(controller.handle());
        *running = Some(controller);
        drop(running);
        self.start_radio();
        Ok(())
    }

    /// Starts the connection's own Thread radio, unless it has none or it
    /// runs already, as when the controller alone stopped and is started
    /// again.
    fn start_radio(&self) {
        let (Some(setting), Some(dataset)) = (&self.settings.radio, &self.settings.thread) else {
            return;
        };
        let mut radio = lock(&self.radio);
        if radio.is_none() {
            let border = self.border.get();
            *radio = Radio::start(setting, dataset, border, &self.mesh, &self.heard.0);
        }
    }

    /// As a Thread border router, takes back what this server announced on
    /// the home's network (chunk MT17), as it stops: before its radio does,
    /// so nothing is sent to a router that is gone.
    pub fn stop_routing(&self) {
        if let Some(border) = self.border.get() {
            border.stop();
        }
    }

    /// Takes the radio out, to be stopped.
    fn take_radio(&self) -> Option<Radio> {
        lock(&self.radio).take()
    }

    /// How the connection's own radio is, in a word, while this server is
    /// the one to run it.
    fn radio_word(&self) -> Option<&'static str> {
        self.settings.radio.as_ref()?;
        (self.standing() == Standing::Held)
            .then(|| lock(&self.radio).as_ref().map_or("stopped", Radio::word))
    }

    /// The connection's own radio, and what it does as its network's border
    /// router if it is to be, for `jadpo thread`; `null` when it has none.
    fn radio_shown(&self) -> Value {
        let Some(setting) = &self.settings.radio else {
            return Value::Null;
        };
        let mut shown = match &*lock(&self.radio) {
            Some(radio) => radio.shown(),
            None => json!({
                "state": "stopped",
                "firmware": null,
                "network": null,
                "role": null,
                "reason": "The app's Matter controller, which runs the radio, or the radio's own thread didn't start.",
                "next": "Read why in the app's log, at `matter.controller_failed` or `matter.radio_stopped`",
            }),
        };
        if let Some(fields) = shown.as_object_mut() {
            fields.insert("device".into(), json!(setting.device.display().to_string()));
            let border = self.border.get().map(BorderRouter::shown);
            fields.insert("border_router".into(), json!(border));
        }
        shown
    }

    /// What `jadpo thread` is told, made of `devices`, the line every
    /// device's record is answered with: how many of those on Thread
    /// answer, and which way they are reached, and nothing of any one of
    /// them. A line that refuses is given as it is.
    fn thread_shown(
        connection: &str,
        radio: &Value,
        on_radio: Option<&OnRadio>,
        devices: &str,
    ) -> String {
        let answered: Value = serde_json::from_str(devices).unwrap_or(Value::Null);
        let Some(devices) = answered.get("devices").and_then(Value::as_array) else {
            return devices.to_string();
        };
        let (mut by_radio, mut by_router, mut unreachable) = (0, 0, 0);
        // A revoked one is reached no way.
        let paired = |one: &&Value| one["state"] == "paired" && one["revocation"] != "revoked";
        for device in devices.iter().filter(paired) {
            let node_id = device["node_id"].as_u64();
            let through = node_id.and_then(|node| on_radio?.get(&node));
            if through.is_none() && device["network"] != "thread" {
                continue;
            }
            match (device["reachable"] == false, through) {
                (true, _) => unreachable += 1,
                (false, Some(true)) => by_radio += 1,
                // Over IP, whichever networks it is on.
                (false, _) => by_router += 1,
            }
        }
        // A radio that isn't on its network has nothing registered, though
        // the devices it reached may not be known to be gone yet.
        let known = radio.is_null() || (radio["state"] == "joined" && on_radio.is_some());
        json!({ "thread": {
            "connection": connection,
            "radio": radio,
            "devices": {
                "reached": by_radio + by_router,
                "through_radio": known.then_some(by_radio),
                "through_border_router": known.then_some(by_router),
                "unreachable": unreachable,
            },
        }})
        .to_string()
    }

    /// The devices on the network of the connection's own radio, and which
    /// of them it reaches: `None` when the controller doesn't say.
    fn on_radio(&self) -> Option<OnRadio> {
        self.handle()?.on_radio(PLACED_WITHIN)
    }

    /// Whether the controller runs.
    fn running(&self) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(jadpo_matter::Controller::running)
    }

    /// Whether the controller keeps failing.
    fn failing(&self) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(jadpo_matter::Controller::failing)
    }

    /// Takes the controller out, to be stopped: nothing asks it any more.
    fn take(&self) -> Option<jadpo_matter::Controller> {
        *lock(&self.handle) = None;
        lock(&self.running).take()
    }
}

/// The trust store this release carries, or why it doesn't read.
fn trust_store() -> Result<jadpo_matter::TrustStore, String> {
    jadpo_matter::TrustStore::built_in()
        .map_err(|error| format!("The trust store doesn't read: {error}"))
}

/// What `trust`'s lists say of the device whose certificates were kept as
/// `attested_by`. Of one with none kept, or none that read, it isn't known.
fn revocation(trust: &jadpo_matter::TrustStore, attested_by: Option<&str>) -> Revocation {
    let said = attested_by
        .and_then(|text| serde_json::from_str(text).ok())
        .and_then(|certificates| trust.revocation(&certificates));
    match said {
        Some(jadpo_matter::Revocation::Clear) => Revocation::Clear,
        Some(jadpo_matter::Revocation::Revoked) => Revocation::Revoked,
        Some(jadpo_matter::Revocation::Unknown) | None => Revocation::Unknown,
    }
}

/// `mutex`'s value, whatever panicked holding it.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Drop for MatterFabric {
    fn drop(&mut self) {
        self.stop_routing();
        if let Some(radio) = self.take_radio() {
            radio.stop();
        }
        if let Some(mut controller) = self.take() {
            controller.stop();
        }
    }
}

fn code(standing: Standing) -> u8 {
    match standing {
        Standing::Held => 0,
        Standing::Standby => 1,
        Standing::NoFabric => 2,
    }
}

/// A worker's handle on the process's fabric.
struct Shared(Arc<MatterFabric>);

impl Controller for Shared {
    fn standing(&self) -> Standing {
        self.0.standing()
    }

    fn fabric_id(&self) -> Option<String> {
        self.0
            .fabric
            .as_ref()
            .map(|fabric| format!("{:016X}", fabric.fabric_id()))
    }

    fn revocations(&self, attested_by: &[Option<String>]) -> Result<Vec<Revocation>, String> {
        let trust = trust_store()?;
        let found = attested_by
            .iter()
            .map(|kept| revocation(&trust, kept.as_deref()))
            .collect();
        *lock(&self.0.trust) = Some(trust);
        Ok(found)
    }

    fn revoked(&self, nodes: Vec<i64>) {
        *lock(&self.0.revoked) = nodes.into_iter().collect();
    }

    fn is_revoked(&self, node_id: i64) -> bool {
        lock(&self.0.revoked).contains(&node_id)
    }

    fn took(&self, kept: Kept) {
        if self.0.fabric.is_none() {
            return;
        }
        self.0
            .next_node_id
            .store(kept.next_node_id, Ordering::SeqCst);
        self.counted(kept.devices, kept.reachable);
        self.0
            .standing
            .store(code(Standing::Held), Ordering::SeqCst);
    }

    fn start(&self) -> Result<(), String> {
        self.0.start()
    }

    fn running(&self) -> bool {
        self.0.running()
    }

    fn failing(&self) -> bool {
        self.0.failing()
    }

    /// This server answers as a standby at once. The controller stops on a
    /// thread of its own: undoing a pairing under way takes seconds, which
    /// a worker's requests don't wait for.
    fn lost(&self) -> jadpo_runtime::LocalFuture<'_, ()> {
        if self.0.fabric.is_some() {
            self.0
                .standing
                .store(code(Standing::Standby), Ordering::SeqCst);
        }
        let controller = self.0.take();
        let radio = self.0.take_radio();
        Box::pin(async move {
            let Some(mut controller) = controller else {
                // A radio may outlive a controller that stopped by itself.
                if let Some(radio) = radio {
                    radio.stop();
                }
                return;
            };
            let (done, stopped) = async_channel::bounded::<()>(1);
            let fabric = Arc::clone(&self.0);
            fabric.stopping.store(true, Ordering::SeqCst);
            let stopping = std::thread::Builder::new()
                .name("jadpo-matter-stop".to_string())
                .spawn(move || {
                    #[cfg(test)]
                    if let Some(told) = lock(&fabric.stop_after).take() {
                        let _ = told.recv_timeout(std::time::Duration::from_secs(60));
                    }
                    controller.stop();
                    drop(controller);
                    if let Some(radio) = radio {
                        radio.stop();
                    }
                    fabric.stopping.store(false, Ordering::SeqCst);
                    drop(done);
                });
            if stopping.is_err() {
                // The controller stopped as its closure was dropped.
                self.0.stopping.store(false, Ordering::SeqCst);
            }
            let _ = stopped.recv().await;
        })
    }

    fn devices(&self) -> (u64, u64) {
        let counted = |of: &AtomicI64| u64::try_from(of.load(Ordering::SeqCst)).unwrap_or_default();
        (counted(&self.0.reachable), counted(&self.0.devices))
    }

    fn counted(&self, devices: i64, reachable: i64) {
        self.0.devices.store(devices, Ordering::SeqCst);
        self.0.reachable.store(reachable, Ordering::SeqCst);
    }

    fn pair(&self, pairing: Pairing) -> bool {
        let (Some(handle), Ok(node_id)) = (self.0.handle(), u64::try_from(pairing.node_id)) else {
            return false;
        };
        self.0
            .next_node_id
            .fetch_max(pairing.node_id.saturating_add(1), Ordering::SeqCst);
        let discriminator = match pairing.code.discriminator {
            jadpo_std::matter::setup_code::Discriminator::Long(long) => {
                jadpo_matter::Discriminator::Long(long)
            }
            jadpo_std::matter::setup_code::Discriminator::Short(short) => {
                jadpo_matter::Discriminator::Short(short)
            }
        };
        handle.pair(jadpo_matter::PairRequest {
            pairing: pairing.pairing,
            node_id,
            code: jadpo_matter::Code::new(pairing.code.passcode, discriminator),
        })
    }

    fn keeps(&self, pairing: [u8; 16], kept: bool) {
        if let Some(handle) = self.0.handle() {
            handle.keeps(pairing, kept);
        }
    }

    fn disowned(&self, node_id: i64) -> bool {
        u64::try_from(node_id).is_ok_and(|node_id| {
            self.0
                .handle()
                .is_some_and(|handle| handle.disowned(node_id))
        })
    }

    fn remove(&self, node_id: i64) -> jadpo_runtime::LocalFuture<'_, Removed> {
        let handle = self.0.handle();
        Box::pin(async move {
            let (Some(handle), Ok(node_id)) = (handle, u64::try_from(node_id)) else {
                return Removed::Unreachable;
            };
            match handle.remove(node_id).await {
                jadpo_matter::Removal::Removed => Removed::Removed,
                jadpo_matter::Removal::Left => Removed::Left,
                jadpo_matter::Removal::Unreachable => Removed::Unreachable,
            }
        })
    }

    fn share(
        &self,
        node_id: i64,
        (vendor_id, product_id): (u16, u16),
        seconds: u16,
    ) -> jadpo_runtime::LocalFuture<'_, Sharing> {
        let (Some(handle), Ok(node_id)) = (self.0.handle(), u64::try_from(node_id)) else {
            return Box::pin(async { Sharing::Unreachable });
        };
        Box::pin(async move {
            let request = jadpo_matter::ShareRequest {
                node_id,
                vendor_id,
                product_id,
                window_secs: seconds,
            };
            match handle.share(request).await {
                jadpo_matter::Shared::Opened(code) => Sharing::Opened(SharingCode {
                    manual: code.manual,
                    qr: code.qr,
                    replaced: code.replaced,
                }),
                jadpo_matter::Shared::WindowOpen => Sharing::WindowOpen,
                jadpo_matter::Shared::Busy => Sharing::Busy,
                jadpo_matter::Shared::Refused(status) => Sharing::Refused(status),
                jadpo_matter::Shared::Unreachable => Sharing::Unreachable,
            }
        })
    }

    fn watch(&self, watch: Watch) {
        if let (Some(handle), Ok(node_id)) = (self.0.handle(), u64::try_from(watch.node_id)) {
            handle.watch(jadpo_matter::Watch {
                node_id,
                clusters: watch.clusters,
                positions: watch
                    .positions
                    .into_iter()
                    .filter(|(_, cluster)| jadpo_matter::positions::is_source(*cluster))
                    .collect(),
                min_interval_ms: watch.min_interval_ms,
                max_interval_ms: watch.max_interval_ms,
            });
        }
    }

    fn unwatch(&self, node_id: i64) {
        if let (Some(handle), Ok(node_id)) = (self.0.handle(), u64::try_from(node_id)) {
            handle.unwatch(node_id);
        }
    }

    fn heard(&self, node_id: i64) -> Option<i64> {
        self.0.handle()?.heard(u64::try_from(node_id).ok()?)
    }

    fn describe(&self, node_id: i64) -> jadpo_runtime::LocalFuture<'_, Option<Description>> {
        let handle = self.0.handle();
        Box::pin(async move {
            let node_id = u64::try_from(node_id).ok()?;
            handle?.describe(node_id).await.map(described)
        })
    }

    fn ask(
        &self,
        node_id: i64,
        ask: jadpo_std::matter::Ask,
        timeout_ms: u64,
    ) -> jadpo_runtime::LocalFuture<'_, jadpo_std::matter::Answered> {
        let handle = self.0.handle();
        Box::pin(async move {
            let Some(handle) = handle else {
                return jadpo_std::matter::Answered::Unreachable;
            };
            answered(handle.ask(node_id, asking(ask), timeout_ms).await)
        })
    }

    fn radio(&self) -> Option<&'static str> {
        self.0.radio_word()
    }

    fn radio_refused(&self) -> Option<String> {
        crate::radio::refused(self.0.settings.radio.as_ref()?)
    }

    fn route(&self, node_id: i64) -> jadpo_runtime::LocalFuture<'_, Option<bool>> {
        let handle = self.0.handle();
        Box::pin(async move {
            let (Some(handle), Ok(node_id)) = (handle, u64::try_from(node_id)) else {
                return None;
            };
            handle.route(node_id).await
        })
    }

    fn next(&self) -> jadpo_runtime::LocalFuture<'_, Next> {
        use std::future::Future as _;
        use std::task::Poll;
        let asked = self.0.asked.1.clone();
        let happenings = self.0.handle().map(|handle| handle.happenings());
        let heard = self.0.heard.1.clone();
        Box::pin(async move {
            // Each `recv` is kept across polls, so the wake it asked for
            // comes; neither takes a message unless it is the one ready.
            let mut asking = std::pin::pin!(asked.recv());
            let mut happening = std::pin::pin!(async {
                match &happenings {
                    Some(happenings) => happenings.recv().await,
                    // No controller: nothing happens until one is started.
                    None => std::future::pending().await,
                }
            });
            let mut hearing = std::pin::pin!(heard.recv());
            let next = std::future::poll_fn(|cx| {
                if let Poll::Ready(Ok(request)) = asking.as_mut().poll(cx) {
                    return Poll::Ready(Next::Asked(request));
                }
                if let Poll::Ready(happened) = happening.as_mut().poll(cx) {
                    return Poll::Ready(happened.map_or(Next::Stopped, |happened| {
                        Next::Happened(happening_of(happened))
                    }));
                }
                if let Poll::Ready(Ok(radio)) = hearing.as_mut().poll(cx) {
                    return Poll::Ready(Next::Happened(Happening::Radio(radio)));
                }
                Poll::Pending
            })
            .await;
            if matches!(next, Next::Stopped) {
                // Said once: nothing asks it any more.
                *lock(&self.0.handle) = None;
            }
            next
        })
    }
}

/// The runtime's form of what the controller said happened.
fn happening_of(happened: jadpo_matter::Happening) -> Happening {
    let node = |node_id: u64| i64::try_from(node_id).unwrap_or(i64::MAX);
    match happened {
        jadpo_matter::Happening::Step {
            pairing,
            step,
            fail_safe_until,
            bluetooth,
        } => Happening::Step {
            pairing,
            step: step.name(),
            bluetooth,
            network: match step {
                jadpo_matter::Step::Joining(network) => Some(network.name()),
                _ => None,
            },
            fail_safe_until: fail_safe_until
                .and_then(|seconds| i64::try_from(seconds).ok())
                .map(|seconds| seconds.saturating_mul(1000)),
        },
        jadpo_matter::Happening::Paired {
            pairing,
            node_id,
            report,
            certificate,
            ..
        } => Happening::Paired {
            pairing,
            node_id: node(node_id),
            report: Box::new(report_of(*report)),
            certificate,
        },
        jadpo_matter::Happening::Failed {
            pairing,
            node_id,
            refusal,
            detail,
            holds,
            route,
        } => Happening::Failed {
            pairing,
            node_id: node(node_id),
            refusal: refusal.name(),
            holds,
            route,
            detail: Some(detail).filter(|detail| !detail.is_empty()),
        },
        jadpo_matter::Happening::Reported {
            node_id,
            received_at_ms,
            clusters,
            description,
        } => Happening::Reported {
            node_id: node(node_id),
            received_at: received_at_ms,
            clusters: clusters
                .into_iter()
                .map(|reported| Reported {
                    endpoint: reported.endpoint,
                    cluster: reported.cluster,
                    version: reported.version,
                    attributes: reported
                        .attributes
                        .into_iter()
                        .map(|(id, value)| (id, element(value)))
                        .collect(),
                })
                .collect(),
            description: description.map(described),
        },
        jadpo_matter::Happening::Unreachable { node_id } => Happening::Unreachable {
            node_id: node(node_id),
        },
        jadpo_matter::Happening::Left { node_id } => Happening::Left {
            node_id: node(node_id),
        },
        jadpo_matter::Happening::Trouble { what, why } => Happening::Trouble { what, message: why },
    }
}

fn report_of(report: jadpo_matter::DeviceReport) -> Report {
    Report {
        vendor_id: report.vendor_id,
        product_id: report.product_id,
        network: report.network.name(),
        attestation: report.attestation.name(),
        attested_by: serde_json::to_string(&report.certificates).ok(),
        unread: report
            .unread
            .into_iter()
            .map(|list| (list.label, list.why))
            .collect(),
        description: described(report.description),
    }
}

fn described(said: jadpo_matter::Description) -> Description {
    Description {
        vendor_name: said.vendor_name,
        product_name: said.product_name,
        serial_number: said.serial_number,
        unique_id: said.unique_id,
        software_version: said.software_version,
        endpoints: said
            .endpoints
            .into_iter()
            .map(|endpoint| ReportEndpoint {
                number: endpoint.number,
                device_types: endpoint.device_types,
                clusters: endpoint.clusters,
                features: endpoint.features,
            })
            .collect(),
    }
}

/// The fabric of the Matter connection `plan` keeps, read from its
/// setting in `values`; `Ok(None)` when it keeps none. `Err` a problem
/// naming the setting, never its value, for a setting that isn't a fabric
/// `jadpo matter fabric new` made, or one of `wifi:`'s or `thread:`'s that
/// no such network has.
pub fn fabric(
    plan: &jadpo_std::RuntimePlan,
    values: &jadpo_runtime::config::ConfigValues,
    now_unix: u64,
) -> Result<Option<Arc<MatterFabric>>, Value> {
    let connections = &plan.connections;
    let fields = &plan.config.fields;
    let Some((connection, plan)) = jadpo_std::connections::matter_plan(connections) else {
        return Ok(None);
    };
    let named = |setting: u32, problem: &str, message: String| {
        let field = fields.get(setting as usize);
        json!({
            "problem": problem,
            "setting": field.map_or("", |field| field.name.as_str()),
            "variable": field.map_or("", |field| field.variable.as_str()),
            "message": message,
        })
    };
    let variable_of = |setting: u32, otherwise: &'static str| {
        fields
            .get(setting as usize)
            .map_or(otherwise, |field| field.variable.as_str())
    };
    let variable = variable_of(plan.fabric, "the fabric's setting");
    let Some(text) = values.text_at(plan.fabric) else {
        return Err(named(
            plan.fabric,
            "setting_missing",
            format!(
                "`{variable}` isn't set: `{connection}` runs the fabric it holds, so the app can't start without it."
            ),
        ));
    };
    let of_network = |setting: u32, network: &str| {
        values.text_at(setting).ok_or_else(|| {
            let variable = variable_of(setting, "the network's setting");
            named(
                setting,
                "setting_missing",
                format!(
                    "`{variable}` isn't set: `{connection}` gives new devices the {network} names, so the app can't start without it."
                ),
            )
        })
    };
    let wifi = match &plan.wifi {
        None => None,
        Some(wifi) => {
            let read = |setting: u32| of_network(setting, "Wi-Fi network `wifi:`");
            let given = jadpo_matter::Wifi::new(read(wifi.ssid)?, read(wifi.password)?);
            Some(given.map_err(|error| {
                let setting = match error {
                    jadpo_matter::WifiError::Ssid => wifi.ssid,
                    jadpo_matter::WifiError::Password => wifi.password,
                };
                let variable = variable_of(setting, "the network's setting");
                named(
                    setting,
                    "setting_invalid",
                    format!("`{variable}` can't be `{connection}`'s `wifi:`: {error}."),
                )
            })?)
        }
    };
    let thread = match &plan.thread {
        None => None,
        Some(thread) => {
            let text = of_network(thread.dataset, "Thread network `thread:`")?;
            Some(jadpo_matter::ThreadDataset::read(text).map_err(|error| {
                let variable = variable_of(thread.dataset, "the network's setting");
                named(
                    thread.dataset,
                    "setting_invalid",
                    format!("`{variable}` can't be `{connection}`'s `thread:`: the value {error}."),
                )
            })?)
        }
    };
    let radio = match plan.thread.as_ref().and_then(|thread| thread.radio) {
        None => None,
        Some(setting) => {
            let variable = variable_of(setting, "the radio's setting");
            if !crate::radio::BUILT {
                return Err(named(setting, "radio_unbuilt", radio_unbuilt(connection)));
            }
            let Some(device) = values.text_at(setting) else {
                return Err(named(
                    setting,
                    "setting_missing",
                    format!(
                        "`{variable}` isn't set: it names the serial device of `{connection}`'s Thread radio, so the app can't start without it."
                    ),
                ));
            };
            Some(RadioSetting {
                device: PathBuf::from(device),
                variable: variable.to_string(),
            })
        }
    };
    let settings = Settings {
        label: plan.label.clone(),
        interface: plan
            .interface
            .as_ref()
            .and_then(|interface| match interface {
                jadpo_std::connections::Said::Written(written) => Some(written.clone()),
                jadpo_std::connections::Said::Setting(at) => {
                    values.text_at(*at).map(str::to_string)
                }
            }),
        test_devices: plan.test_devices,
        wifi,
        thread,
        radio,
    };
    MatterFabric::read(connection, text, now_unix, settings)
        .map(Some)
        .map_err(|error| {
            named(
                plan.fabric,
                "setting_invalid",
                format!("`{variable}` isn't a fabric `jadpo matter fabric new` made: {error}."),
            )
        })
}

pub use crate::radio::Permitted;

/// Has the permissions a border router is given kept by one thread, which
/// [`border_router`] has open it: nothing else of this server's has them,
/// nor any program it starts (area 11, "Jadpo as a border router"; chunk
/// MT20). It holds for the calling thread and those that come from it, so a
/// server calls it before it has a second.
pub fn keep_permissions() -> std::io::Result<Permitted> {
    crate::radio::keep_permissions()
}

/// Brings up the network interface of the Thread border router `plan`'s
/// Matter connection makes this server, kept by `fabric` until it is
/// dropped: its name, `Ok(None)` for a server that is none. `Err` a problem
/// for each permission or device the server lacks, with its fix (area 11,
/// "Jadpo as a border router"; chunk MT16). `jadpo dev`, which runs as the
/// person at the terminal, never asks for one. The thread that is
/// `permitted` to has nothing more to do then, and ends.
pub fn border_router<'a>(
    plan: &jadpo_std::RuntimePlan,
    fabric: Option<&'a Arc<MatterFabric>>,
    permitted: Permitted,
) -> Result<Option<&'a str>, Vec<Value>> {
    let connection = jadpo_std::connections::border_router(&plan.connections);
    let (Some(connection), Some(fabric)) = (connection, fabric) else {
        return Ok(None);
    };
    let named = fabric.settings.interface.as_deref();
    let opened = BorderRouter::open(named, &fabric.heard.0, permitted).map_err(|missing| {
        let problem = |(word, said): (&str, String)| {
            json!({
                "problem": word,
                "connection": connection,
                "message": format!(
                    "`{connection}` makes Jadpo a border router (`border_router: true`), but {said}."
                ),
            })
        };
        missing.into_iter().map(problem).collect::<Vec<_>>()
    })?;
    Ok(Some(fabric.border.get_or_init(|| opened).interface()))
}

/// Why a server built without `radio` doesn't start `connection`, which
/// names one.
fn radio_unbuilt(connection: &str) -> String {
    let why = if cfg!(unix) {
        "this server was built without OpenThread, which runs it. `jadpo build` builds it into a deployable whose connection names a radio, and a released `jadpo` has it for `jadpo dev`"
    } else {
        "a radio of Jadpo's own works on Linux and macOS alone"
    };
    format!("`{connection}` has a Thread radio of its own (`radio:`), but {why}.")
}

/// The variable naming the folder `jadpo matter`'s sockets are in.
pub const FOLDER_VARIABLE: &str = "JADPO_MATTER_SOCKETS";

/// The folder `jadpo matter`'s sockets are in: the one
/// [`FOLDER_VARIABLE`] names, else `jadpo-matter` in the system's
/// temporary folder.
pub fn folder(var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    match var(FOLDER_VARIABLE).filter(|folder| !folder.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => std::env::temp_dir().join("jadpo-matter"),
    }
}

/// The socket `jadpo matter` asks the app named `network` through, as
/// `jadpo services` names its own ([`crate::control::socket`]).
pub fn socket(folder: &Path, network: &str) -> PathBuf {
    crate::control::socket(folder, network)
}

/// Listens at `path` for `jadpo matter`, answering of `fabric`: one JSON
/// object a line, as `jadpo services`'s socket does. The socket is its
/// owner's alone ([`crate::control`]), which is why a pairing code may
/// come through it; the line that carried one is wiped once read, and no
/// request is logged.
///
/// | Request | Answer |
/// |---|---|
/// | `{"do": "fabric show"}` | `{"fabric": {...}}`, never a key |
/// | `{"do": "pair", "code": "...", "label": ...}` | `{"started": {...}}`, then `{"step": "..."}` for each step, then `{"paired": <record>}` or `{"failed": {"reason", "route", "detail"}}` |
/// | `{"do": "devices"}` | `{"devices": [...]}`, each device's record with its `state` |
/// | `{"do": "thread"}` | `{"thread": {"connection", "radio", "devices"}}`: the connection's own Thread radio, `null` when it has none, and how many devices on Thread answer, never a key or a device ([`MatterFabric::thread_shown`]) |
/// | `{"do": "device", "device": "..."}` | `{"device": {...}, "route": true \| false \| null}` |
/// | `{"do": "remove", "device": "...", "forget": false}` | `{"removed": {"device", "reason"}}`, or `{"refused": "unreachable"}` |
/// | `{"do": "share", "device": "...", "window": 15}` | `{"shared": {"device", "code", "qr_code", "window_minutes", "replaced"}}`, the one line with the code, wiped once sent, or `{"refused": "window_open" \| "device_busy" \| "device_refused" \| "share_unreachable" \| "not_paired" \| "simulated"}` |
/// | `{"do": "read", "device": "...", "endpoint": 1, "cluster": 1030}` | `{"read": {"device", "endpoint", "cluster", "attributes": [{"id", "value"}]}}`, each as the device sends it, or `{"refused": "read_refused" \| "read_unanswered" \| "not_paired" \| "revoked" \| "simulated"}` |
///
/// Anything else is `{"refused": "request_unknown", "message": "..."}`; a
/// request to a server that doesn't hold the fabric `{"refused":
/// "standby"}` or `{"refused": "no_fabric"}`; one more than it answers at
/// once `{"refused": "busy"}`; a code that isn't one `{"refused":
/// "code_invalid"}`, never repeating it.
#[cfg(unix)]
pub fn listen(path: &Path, fabric: &Arc<MatterFabric>) -> Result<crate::control::Control, String> {
    let fabric = Arc::clone(fabric);
    crate::control::Control::answering(
        path,
        FOLDER_VARIABLE,
        Arc::new(move |stream, _stop: &std::sync::atomic::AtomicBool| answer(stream, &fabric)),
    )
}

#[cfg(not(unix))]
pub fn listen(
    _path: &Path,
    _fabric: &Arc<MatterFabric>,
) -> Result<crate::control::Control, String> {
    Err("a control socket needs a Unix system".to_string())
}

/// How much of what happened to the radio waits for the worker holding the
/// fabric: the oldest goes as one more comes.
const RADIO_WAITING: usize = 16;

/// The most operators' requests that wait for the worker holding the
/// fabric: one more is answered `busy`.
const REQUESTS_WAITING: usize = 64;

/// How long `jadpo thread` waits for the controller to say which way its
/// devices are reached, which it knows without asking them.
const PLACED_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// How many minutes a shared device's pairing window may be open: what a
/// device takes, [`jadpo_matter::WINDOW_SECS`], in minutes.
pub const WINDOW_MINUTES: std::ops::RangeInclusive<u16> =
    *jadpo_matter::WINDOW_SECS.start() / 60..=*jadpo_matter::WINDOW_SECS.end() / 60;

#[cfg(unix)]
fn answer(stream: std::os::unix::net::UnixStream, fabric: &MatterFabric) {
    use zeroize::Zeroize as _;
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut lines = crate::lines::Lines::new(reader, crate::control::LONGEST_REQUEST);
    let mut request: Value = match lines.next_line() {
        Ok(line) => serde_json::from_slice(line.unwrap_or_default()).unwrap_or(Value::Null),
        Err(_) => return,
    };
    drop(lines);
    let say = |answer: Value| {
        let _ = say_to(&stream, &answer.to_string());
    };
    let asked = match request.get("do").and_then(Value::as_str) {
        Some("fabric show") => {
            return say(json!({ "fabric": shown(&fabric.shown()) }));
        }
        Some("pair") => {
            let code = request
                .get("code")
                .and_then(Value::as_str)
                .and_then(jadpo_std::matter::setup_code::parse);
            if let Some(Value::String(text)) = request.get_mut("code") {
                text.zeroize();
            }
            let Some(code) = code else {
                return say(json!({
                    "refused": "code_invalid",
                    "message": "That isn't a pairing code: an 11- or 21-digit manual code, or a QR code's text starting `MT:`",
                }));
            };
            let label = request
                .get("label")
                .and_then(Value::as_str)
                .map(str::to_string);
            if label.as_deref().is_some_and(|label| !label_ok(label)) {
                return say(json!({
                    "refused": "label_invalid",
                    "message": format!("A device's label is 1 to {} characters, with no control characters", jadpo_std::matter::DEVICE_LABEL_MAX),
                }));
            }
            Asked::Pair { code, label }
        }
        // `thread` counts them, below.
        Some("devices" | "thread") => Asked::Devices,
        Some("log") => Asked::Log {
            since: request.get("since").and_then(Value::as_i64).unwrap_or(0),
            device: request
                .get("device")
                .and_then(Value::as_str)
                .map(str::to_string),
            by: request
                .get("by")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        Some("simulate") => {
            if !fabric.simulates.load(std::sync::atomic::Ordering::SeqCst) {
                return say(json!({
                    "refused": "not_dev",
                    "message": "Only `jadpo dev`'s fabric takes simulated devices",
                }));
            }
            let Some(device_type) = request.get("device_type").and_then(Value::as_str) else {
                return say(json!({
                    "refused": "request_unknown",
                    "message": "The request names no device type",
                }));
            };
            let label = request
                .get("label")
                .and_then(Value::as_str)
                .map(str::to_string);
            if label.as_deref().is_some_and(|label| !label_ok(label)) {
                return say(json!({
                    "refused": "label_invalid",
                    "message": format!("A device's label is 1 to {} characters, with no control characters", jadpo_std::matter::DEVICE_LABEL_MAX),
                }));
            }
            Asked::Simulate {
                device_type: device_type.to_string(),
                label,
            }
        }
        Some(action @ ("device" | "remove")) => {
            let Some(device) = request.get("device").and_then(Value::as_str) else {
                return say(json!({
                    "refused": "request_unknown",
                    "message": "The request names no device",
                }));
            };
            let device = device.to_string();
            if action == "device" {
                Asked::Device { device }
            } else {
                Asked::Remove {
                    device,
                    forget: request.get("forget").and_then(Value::as_bool) == Some(true),
                }
            }
        }
        Some("share") => {
            let window = request
                .get("window")
                .and_then(Value::as_u64)
                .and_then(|minutes| u16::try_from(minutes).ok())
                .filter(|minutes| WINDOW_MINUTES.contains(minutes));
            let (Some(device), Some(minutes)) =
                (request.get("device").and_then(Value::as_str), window)
            else {
                return say(json!({
                    "refused": "request_unknown",
                    "message": format!("The request names no device, or a window that isn't {} to {} minutes", WINDOW_MINUTES.start(), WINDOW_MINUTES.end()),
                }));
            };
            Asked::Share {
                device: device.to_string(),
                minutes,
            }
        }
        Some("read") => {
            let number = |name: &str| request.get(name).and_then(Value::as_u64);
            let (Some(device), Some(endpoint), Some(cluster)) = (
                request.get("device").and_then(Value::as_str),
                number("endpoint").and_then(|number| u16::try_from(number).ok()),
                number("cluster").and_then(|number| u32::try_from(number).ok()),
            ) else {
                return say(json!({
                    "refused": "request_unknown",
                    "message": "The request names no device, endpoint or cluster",
                }));
            };
            Asked::Read {
                device: device.to_string(),
                endpoint,
                cluster,
            }
        }
        _ => {
            return say(json!({
                "refused": "request_unknown",
                "message": "The request isn't one the app's Matter socket answers",
            }));
        }
    };
    let standing = fabric.standing();
    if standing != Standing::Held {
        return say(json!({
            "refused": standing.name(),
            "message": match standing {
                Standing::NoFabric => "The app runs an empty stand-in, with no fabric to pair a device on",
                _ => "This server waits as a standby; another holds the fabric",
            },
        }));
    }
    let Ok(stream) = stream.try_clone() else {
        return;
    };
    if request.get("do").and_then(Value::as_str) == Some("thread") {
        let (connection, radio) = (fabric.connection.clone(), fabric.radio_shown());
        let on_radio = fabric.on_radio();
        fabric.ask(Request {
            asked,
            say: Box::new(move |line: String| {
                let shown =
                    MatterFabric::thread_shown(&connection, &radio, on_radio.as_ref(), &line);
                say_to(&stream, &shown)
            }),
        });
        return;
    }
    fabric.ask(Request {
        asked,
        // A line may hold a shared device's code.
        say: Box::new(move |mut line: String| {
            let said = say_to(&stream, &line);
            line.zeroize();
            said
        }),
    });
}

/// Writes `line` to `stream`; whether it was taken.
#[cfg(unix)]
fn say_to(stream: &std::os::unix::net::UnixStream, line: &str) -> bool {
    use std::io::Write as _;
    let mut stream = stream;
    stream.write_all(line.as_bytes()).is_ok()
        && stream.write_all(b"\n").is_ok()
        && stream.flush().is_ok()
}

/// Whether `label` is a `Matter.DeviceLabel`: 1 to 32 characters, with no
/// control characters.
pub fn label_ok(label: &str) -> bool {
    let count = label.chars().count();
    (1..=jadpo_std::matter::DEVICE_LABEL_MAX).contains(&count)
        && !label.chars().any(char::is_control)
}

/// What `fabric show` is answered: the fabric's id, vendor ID, root
/// fingerprint, Jadpo's node id, the next device's node id, how many
/// devices it holds and where this server stands with it. Never a key.
pub fn shown(shown: &Shown) -> Value {
    let summary = shown.summary.as_ref();
    json!({
        "connection": shown.connection,
        "fabric_id": summary.map(|summary| summary.fabric_id.clone()),
        "vendor_id": summary.map(|summary| summary.vendor_id),
        "root_fingerprint": summary.map(|summary| summary.root_fingerprint.clone()),
        "node_id": summary.map(|summary| summary.node_id.clone()),
        "next_node_id": shown.next_node_id,
        "devices": shown.devices,
        "standing": shown.standing.name(),
    })
}

/// The seconds since 1970 now, by the system clock.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A cluster call, as the controller asks it (chunk MT5).
fn asking(ask: jadpo_std::matter::Ask) -> jadpo_matter::Asking {
    use jadpo_std::matter::Ask;
    match ask {
        Ask::Invoke {
            endpoint,
            cluster,
            command,
            fields,
        } => jadpo_matter::Asking::Invoke {
            endpoint,
            cluster,
            command,
            fields: fields
                .into_iter()
                .map(|(tag, value)| (tag, tlv(value)))
                .collect(),
        },
        Ask::Write {
            endpoint,
            cluster,
            attribute,
            value,
        } => jadpo_matter::Asking::Write {
            endpoint,
            cluster,
            attribute,
            value: tlv(value),
        },
        Ask::Read { endpoint, cluster } => jadpo_matter::Asking::Read { endpoint, cluster },
    }
}

fn tlv(element: jadpo_std::matter::Element) -> jadpo_matter::Tlv {
    use jadpo_matter::Tlv;
    use jadpo_std::matter::Element;
    match element {
        Element::Null => Tlv::Null,
        Element::Bool(flag) => Tlv::Bool(flag),
        Element::Signed(number) => Tlv::Signed(number),
        Element::Unsigned(number) => Tlv::Unsigned(number),
        Element::Float(number) => Tlv::Float(number),
        Element::Text(text) => Tlv::Text(text),
        Element::Bytes(bytes) => Tlv::Bytes(bytes),
        Element::Struct(fields) => Tlv::Struct(
            fields
                .into_iter()
                .map(|(tag, value)| (tag, tlv(value)))
                .collect(),
        ),
        Element::List(items) => Tlv::List(items.into_iter().map(tlv).collect()),
    }
}

fn element(tlv: jadpo_matter::Tlv) -> jadpo_std::matter::Element {
    use jadpo_matter::Tlv;
    use jadpo_std::matter::Element;
    match tlv {
        Tlv::Null => Element::Null,
        Tlv::Bool(flag) => Element::Bool(flag),
        Tlv::Signed(number) => Element::Signed(number),
        Tlv::Unsigned(number) => Element::Unsigned(number),
        Tlv::Float(number) => Element::Float(number),
        Tlv::Text(text) => Element::Text(text),
        Tlv::Bytes(bytes) => Element::Bytes(bytes),
        Tlv::Struct(fields) => Element::Struct(
            fields
                .into_iter()
                .map(|(tag, value)| (tag, element(value)))
                .collect(),
        ),
        Tlv::List(items) => Element::List(items.into_iter().map(element).collect()),
    }
}

// The controller and the runtime name a report of positions alike.
const _: () = {
    use jadpo_matter::positions as controller;
    use jadpo_std::matter::positions as runtime;
    assert!(controller::POSITIONS == runtime::POSITIONS);
    assert!(controller::PEOPLE == runtime::PEOPLE);
    assert!(controller::NUMBER == runtime::NUMBER);
    assert!(controller::ACROSS == runtime::ACROSS);
    assert!(controller::AWAY == runtime::AWAY);
};

fn answered(answered: jadpo_matter::Answered) -> jadpo_std::matter::Answered {
    use jadpo_std::matter::Answered as Ended;
    match answered {
        jadpo_matter::Answered::Done => Ended::Done,
        jadpo_matter::Answered::Attributes(attributes) => Ended::Attributes(
            attributes
                .into_iter()
                .map(|(id, value)| (id, element(value)))
                .collect(),
        ),
        jadpo_matter::Answered::Status(code) => Ended::Status(code),
        jadpo_matter::Answered::Unreachable => Ended::Unreachable,
        jadpo_matter::Answered::Lost => Ended::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `jadpo thread` is told of the devices: how many, and nothing
    /// that says which.
    #[test]
    fn devices_on_thread_are_counted_by_the_way_and_never_named() {
        let device = |node: i64, state: &str, network: &str, reachable: Value| {
            json!({
                "id": format!("id-{node}"),
                "label": format!("Lamp {node}"),
                "node_id": node,
                "state": state,
                "network": network,
                "reachable": reachable,
            })
        };
        // Counted neither as reached nor as away.
        let mut revoked = device(9, "paired", "thread", Value::Null);
        revoked["revocation"] = json!("revoked");
        let line = json!({"devices": [
            device(2, "paired", "thread", json!(true)),
            // Not known yet, so not said to be away.
            device(3, "paired", "thread", Value::Null),
            device(4, "paired", "thread", json!(false)),
            device(5, "paired", "wifi", json!(true)),
            device(6, "pairing", "thread", json!(true)),
            // On the radio's network, and reached over IP.
            device(7, "paired", "thread", json!(true)),
            // On both kinds of network, so on Thread whatever it says.
            device(8, "paired", "wifi", json!(true)),
            revoked,
        ]})
        .to_string();
        let on_radio = OnRadio::from([(3, true), (4, true), (7, false), (8, true)]);
        let counted = |radio: Value, on_radio: Option<&OnRadio>| {
            let shown = MatterFabric::thread_shown("home", &radio, on_radio, &line);
            assert!(!shown.contains("Lamp") && !shown.contains("id-"), "{shown}");
            let shown: Value = serde_json::from_str(&shown).unwrap();
            shown["thread"]["devices"].clone()
        };
        assert_eq!(
            counted(json!({"state": "joined"}), Some(&on_radio)),
            json!({"reached": 4, "through_radio": 2, "through_border_router": 2, "unreachable": 1})
        );
        let somehow = |reached: u32| json!({"reached": reached, "through_radio": null, "through_border_router": null, "unreachable": 1});
        let none = OnRadio::new();
        assert_eq!(counted(json!({"state": "lost"}), Some(&none)), somehow(3));
        // The controller didn't say.
        assert_eq!(counted(json!({"state": "joined"}), None), somehow(3));
        // A refusal goes on as it is.
        let refused = json!({"refused": "standby", "message": "no"}).to_string();
        let shown = MatterFabric::thread_shown("home", &Value::Null, None, &refused);
        assert_eq!(shown, refused);
    }

    /// What was kept of a device's certificates is asked of the lists this
    /// release carries, and a device nothing readable was kept of isn't
    /// known to be clear.
    #[test]
    fn a_device_is_asked_about_by_what_was_kept_of_it() {
        let shared = MatterFabric::stand_in("home").controller();
        let store: Value =
            serde_json::from_str(include_str!("../../jadpo-matter/src/trust/test.json")).unwrap();
        let list = &store["revoked"][0];
        let kept = |serial: &Value| {
            let of = |serial: &Value| {
                json!({
                    "issuer_key_id": list["authority_key_id"],
                    "issuer": list["issuer"],
                    "serial": serial,
                })
            };
            let kept = json!({
                "vendor_id": 0xFFF1,
                "device": of(serial),
                "intermediate": of(&json!("01")),
            });
            Some(kept.to_string())
        };
        let asked = [
            kept(&list["serials"][0]),
            kept(&json!("02")),
            None,
            Some("{}".to_string()),
        ];
        assert_eq!(
            shared.revocations(&asked),
            Ok(vec![
                Revocation::Revoked,
                Revocation::Clear,
                Revocation::Unknown,
                Revocation::Unknown,
            ])
        );
        shared.revoked(vec![3]);
        assert!(shared.is_revoked(3) && !shared.is_revoked(4));
        shared.revoked(Vec::new());
        assert!(!shared.is_revoked(3));
    }

    #[test]
    fn a_stand_in_holds_nothing() {
        let fabric = MatterFabric::stand_in("home");
        let controller = fabric.controller();
        assert_eq!(controller.standing(), Standing::NoFabric);
        assert_eq!(controller.fabric_id(), None);
        controller.took(Kept {
            next_node_id: 9,
            devices: 3,
            reachable: 2,
        });
        assert_eq!(controller.standing(), Standing::NoFabric);
        assert_eq!(controller.devices(), (0, 0));
    }

    fn block_on<T>(work: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(work)
    }

    #[test]
    fn a_fabric_waits_until_its_lock_is_taken() {
        let (made, _root) = jadpo_matter::new_fabric(0xFFF1, now_unix()).unwrap();
        let setting = made.to_setting();
        let fabric = MatterFabric::read("home", &setting, now_unix(), Settings::default()).unwrap();
        let first = fabric.controller();
        let second = fabric.controller();
        assert_eq!(first.standing(), Standing::Standby);
        first.took(Kept {
            next_node_id: 4,
            devices: 2,
            reachable: 1,
        });
        // Every worker's handle sees the one fabric.
        assert_eq!(second.standing(), Standing::Held);
        assert_eq!(second.devices(), (1, 2));
        first.counted(2, 0);
        assert_eq!(second.devices(), (0, 2));
        assert_eq!(fabric.shown().next_node_id, 4);
        assert_eq!(
            first.fabric_id(),
            Some(format!("{:016X}", made.fabric_id()))
        );
        block_on(first.lost());
        assert_eq!(second.standing(), Standing::Standby);
    }

    /// `interface:` naming none this machine has: the reason is said, and
    /// the server says its controller isn't running, not that all is well.
    #[test]
    fn a_controller_that_cant_start_says_why() {
        let (made, _root) = jadpo_matter::new_fabric(0xFFF1, now_unix()).unwrap();
        let settings = Settings {
            interface: Some("jadpo-none0".to_string()),
            ..Settings::default()
        };
        let fabric = MatterFabric::read("home", &made.to_setting(), now_unix(), settings).unwrap();
        let controller = fabric.controller();
        controller.took(Kept {
            next_node_id: 4,
            devices: 2,
            reachable: 0,
        });
        let why = controller.start().unwrap_err();
        assert!(why.contains("jadpo-none0"), "{why}");
        assert!(!controller.running());
        assert_eq!(
            jadpo_runtime::fabric::health(&*controller),
            r#"{"fabric":"held","reachable":0,"devices":2,"controller":"stopped"}"#
        );
    }

    /// Losing the fabric waits for the controller on another thread: a
    /// worker serves its requests meanwhile.
    #[test]
    fn a_controller_stops_without_holding_its_worker() {
        let (made, _root) = jadpo_matter::new_fabric(0xFFF1, now_unix()).unwrap();
        let fabric =
            MatterFabric::read("home", &made.to_setting(), now_unix(), Settings::default())
                .unwrap();
        let controller = fabric.controller();
        controller.took(Kept {
            next_node_id: 4,
            devices: 0,
            reachable: 0,
        });
        controller.start().unwrap();
        assert!(controller.running());
        // It stops only once the worker is seen to be free, however late
        // the worker looks.
        let (stop, told) = std::sync::mpsc::channel();
        *lock(&fabric.stop_after) = Some(told);
        block_on(async {
            let lost = controller.lost();
            // Before anything is waited for, nothing asks it any more.
            assert_eq!(controller.standing(), Standing::Standby);
            assert!(!controller.running());
            let mut lost = std::pin::pin!(lost);
            let free = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(lost.as_mut().poll(cx).is_pending())
            });
            assert!(free.await, "the worker waited for the controller to stop");
            stop.send(()).unwrap();
            lost.await;
        });
        // The next to take it starts another.
        controller.start().unwrap();
        assert!(controller.running());
        block_on(controller.lost());
    }

    #[test]
    fn a_setting_that_isnt_a_fabric_is_named_never_shown() {
        let refused = MatterFabric::read(
            "home",
            "jadpo-matter-fabric:1:AAAA",
            now_unix(),
            Settings::default(),
        );
        let error = refused.unwrap_err().to_string();
        assert!(!error.contains("AAAA"), "the error repeats the setting");
    }
}
