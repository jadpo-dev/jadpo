//! The Matter controller a native server runs (area 11, "Where it runs";
//! chunk MT1): the fabric its setting holds, read once as the server
//! starts and shared by every worker, and where this server stands with
//! it, which the runtime's [`jadpo_runtime::fabric::hold`] moves as the
//! lock in the events store is taken and lost.
//!
//! The setting holds the fabric's keys, which stay here: nothing below
//! prints, logs or returns one. The root key is never in it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use jadpo_runtime::fabric::{
    Asked, Controller, Description, Happening, Kept, Next, Pairing, Removed, Report,
    ReportEndpoint, Reported, Request, Watch,
};
use jadpo_std::matter::Standing;
use serde_json::{Value, json};

/// What the connection says of how its controller runs: the name other
/// apps show for this one, the interface devices are found on, and
/// whether test devices may join.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub label: String,
    pub interface: Option<String>,
    pub test_devices: bool,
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
    handle: Mutex<Option<jadpo_matter::Handle>>,
    /// Whether `jadpo matter simulate` may add devices: `jadpo dev`'s
    /// fabric alone (chunk MT5).
    simulates: std::sync::atomic::AtomicBool,
    /// What operators ask through `jadpo matter`, for the worker holding
    /// the fabric.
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
            simulates: std::sync::atomic::AtomicBool::new(false),
            handle: Mutex::new(None),
            asked: async_channel::unbounded(),
        }
    }

    /// The connection's name.
    /// Lets `jadpo matter simulate` add simulated devices to this fabric,
    /// as `jadpo dev`'s is.
    pub fn simulating(&self) {
        self.simulates
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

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

    /// Asks the worker holding the fabric `asked`, its answers said
    /// through `say`; `false` when this server doesn't hold it.
    pub fn ask(&self, request: Request) -> bool {
        self.standing() == Standing::Held && self.asked.0.try_send(request).is_ok()
    }

    fn handle(&self) -> Option<jadpo_matter::Handle> {
        self.handle.lock().ok()?.clone()
    }

    /// Starts the controller, as this server takes the fabric.
    fn start(&self) {
        let Some(fabric) = &self.fabric else {
            return;
        };
        let Ok(mut running) = self.running.lock() else {
            return;
        };
        if running.is_some() {
            return;
        }
        let Ok(trust) = jadpo_matter::TrustStore::built_in() else {
            return;
        };
        let started = jadpo_matter::Controller::start(jadpo_matter::Config {
            fabric: fabric.clone(),
            label: self.settings.label.clone(),
            interface: self.settings.interface.clone(),
            test_devices: self.settings.test_devices,
            trust,
        });
        if let Ok(controller) = started {
            if let Ok(mut handle) = self.handle.lock() {
                *handle = Some(controller.handle());
            }
            *running = Some(controller);
        }
    }

    /// Stops the controller, as this server loses the fabric or stops: a
    /// pairing under way is cancelled, its device disarmed.
    fn stop(&self) {
        if let Ok(mut handle) = self.handle.lock() {
            *handle = None;
        }
        let controller = self
            .running
            .lock()
            .ok()
            .and_then(|mut running| running.take());
        if let Some(mut controller) = controller {
            controller.stop();
        }
    }
}

impl Drop for MatterFabric {
    fn drop(&mut self) {
        self.stop();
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

    fn took(&self, kept: Kept) {
        if self.0.fabric.is_none() {
            return;
        }
        self.0
            .next_node_id
            .store(kept.next_node_id, Ordering::SeqCst);
        self.counted(kept.devices, kept.reachable);
        self.0.start();
        self.0
            .standing
            .store(code(Standing::Held), Ordering::SeqCst);
    }

    fn lost(&self) {
        if self.0.fabric.is_none() {
            return;
        }
        self.0
            .standing
            .store(code(Standing::Standby), Ordering::SeqCst);
        self.0.stop();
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

    fn watch(&self, watch: Watch) {
        if let (Some(handle), Ok(node_id)) = (self.0.handle(), u64::try_from(watch.node_id)) {
            handle.watch(jadpo_matter::Watch {
                node_id,
                clusters: watch.clusters,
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
        Box::pin(async move {
            // Each `recv` is kept across polls, so the wake it asked for
            // comes; neither takes a message unless it is the one ready.
            let mut asking = std::pin::pin!(asked.recv());
            let next = match &happenings {
                Some(happenings) => {
                    let mut happening = std::pin::pin!(happenings.recv());
                    std::future::poll_fn(|cx| {
                        if let Poll::Ready(request) = asking.as_mut().poll(cx) {
                            return Poll::Ready(request.ok().map(Next::Asked));
                        }
                        if let Poll::Ready(happened) = happening.as_mut().poll(cx) {
                            return Poll::Ready(
                                happened
                                    .ok()
                                    .map(|happened| Next::Happened(happening_of(happened))),
                            );
                        }
                        Poll::Pending
                    })
                    .await
                }
                None => asking.await.ok().map(Next::Asked),
            };
            match next {
                Some(next) => next,
                // A channel closed: the controller stopped, and nothing
                // comes until the runtime notices the lock is gone.
                None => std::future::pending().await,
            }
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
        } => Happening::Step {
            pairing,
            step: step.name(),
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
            report: report_of(report),
            certificate,
        },
        jadpo_matter::Happening::Failed {
            pairing,
            node_id,
            refusal,
            holds,
            route,
            ..
        } => Happening::Failed {
            pairing,
            node_id: node(node_id),
            refusal: refusal.name(),
            holds,
            route,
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
    }
}

fn report_of(report: jadpo_matter::DeviceReport) -> Report {
    Report {
        vendor_id: report.vendor_id,
        product_id: report.product_id,
        network: report.network.name(),
        attestation: report.attestation.name(),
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
/// `jadpo matter fabric new` made.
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
    let field = fields.get(plan.fabric as usize);
    let named = |problem: &str, message: String| {
        json!({
            "problem": problem,
            "setting": field.map_or("", |field| field.name.as_str()),
            "variable": field.map_or("", |field| field.variable.as_str()),
            "message": message,
        })
    };
    let variable = field.map_or("the fabric's setting", |field| field.variable.as_str());
    let Some(text) = values.text_at(plan.fabric) else {
        return Err(named(
            "setting_missing",
            format!(
                "`{variable}` isn't set: `{connection}` runs the fabric it holds, so the app can't start without it."
            ),
        ));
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
    };
    MatterFabric::read(connection, text, now_unix, settings)
        .map(Some)
        .map_err(|error| {
            named(
                "setting_invalid",
                format!("`{variable}` isn't a fabric `jadpo matter fabric new` made: {error}."),
            )
        })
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
/// | `{"do": "pair", "code": "...", "label": ...}` | `{"started": {...}}`, then `{"step": "..."}` for each step, then `{"paired": <record>}` or `{"failed": {"reason", "route"}}` |
/// | `{"do": "devices"}` | `{"devices": [...]}`, each device's record with its `state` |
/// | `{"do": "device", "device": "..."}` | `{"device": {...}, "route": true \| false \| null}` |
/// | `{"do": "remove", "device": "...", "forget": false}` | `{"removed": {"device", "reason"}}`, or `{"refused": "unreachable"}` |
///
/// Anything else is `{"refused": "request_unknown", "message": "..."}`; a
/// request to a server that doesn't hold the fabric `{"refused":
/// "standby"}` or `{"refused": "no_fabric"}`; a code that isn't one
/// `{"refused": "code_invalid"}`, never repeating it.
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

/// The longest request line read: a code and a label are short.
const LONGEST_REQUEST: u64 = 4096;

#[cfg(unix)]
fn answer(stream: std::os::unix::net::UnixStream, fabric: &MatterFabric) {
    use std::io::{BufRead as _, BufReader, Read as _};
    use zeroize::Zeroize as _;
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    if BufReader::new(reader.take(LONGEST_REQUEST))
        .read_line(&mut line)
        .is_err()
    {
        line.zeroize();
        return;
    }
    let mut request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    line.zeroize();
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
        Some("devices") => Asked::Devices,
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
    let request = Request {
        asked,
        say: Box::new(move |line: String| say_to(&stream, &line)),
    };
    if !fabric.ask(request) {
        say(json!({
            "refused": "standby",
            "message": "This server no longer holds the fabric",
        }));
    }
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
        first.lost();
        assert_eq!(second.standing(), Standing::Standby);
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
