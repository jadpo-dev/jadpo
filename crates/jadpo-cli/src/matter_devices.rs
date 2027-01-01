//! `jadpo matter pair`, `devices`, `remove` and `share` (area 14, "`jadpo
//! matter`"; area 11, "Pairing Matter devices"; chunks MT3 and MT11): each
//! asks the running app, which holds the fabric, through the socket it
//! listens on ([`jadpo_host_native::matter::listen`]), never the devices
//! themselves.
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, run unattended with no one to answer its questions,
//! so its assumptions are marked):
//!
//! - *Job.* Someone, or their coding agent, adds a device in the house to
//!   the app's fabric from the code another app shows, sees which devices
//!   the fabric holds, looks at one, and takes one off. Mode: operate. What
//!   keeps the house safe is that the code is on no screen, in no argument
//!   and in no log: it is typed at a hidden prompt and goes over the app's
//!   own socket, which only its owner can open.
//! - `pair [--label <label>]` refuses before it asks anything: no terminal
//!   (`cli.matter_arguments`, *assumption:* the arguments rule, since the
//!   refusal is about how it was run), a label that isn't a
//!   `Matter.DeviceLabel`, an app that isn't running, has no fabric or is a
//!   standby (`matter.unavailable`). Then the command header, `jadpo matter
//!   pair · home · fabric 5A3C9E01D2F4B687`, and the hidden prompt, which
//!   collapses to `✓ Pairing code  hidden`. Each step prints its status
//!   line to stderr as it finishes, append-only: found (with the code's
//!   discriminator), verified (*assumption:* without the maker's name,
//!   which the device only gives once its record is read), issued (with
//!   the node id), read (with its endpoints' device types). stdout ends
//!   with the footer, `✓ paired  Desk lamp · 4c1e77a0 · Example Lighting
//!   A19 in 18.4 s` (*assumption:* the product joins the footer, since the
//!   verified line can't carry it), and the one hint, `→ jadpo matter
//!   devices show 4c1e77a0  shows its endpoints and clusters`. A pairing
//!   that fails marks the step it was at `✗`, says the
//!   `Matter.PairingRefusal` and what it means, and ends `✗ not paired
//!   wrong_code in 4.1 s` with the hint for that refusal; a device behind
//!   a border router this machine has no route to says the host's
//!   settings. `--json` writes one document at the end, the record or the
//!   refusal, never the code.
//! - `devices` is the table area 14 shows: short id, label, product (`test`
//!   after it for a test device), network, state, endpoints, age. The
//!   state is the one thing to look for: `● reachable` or `▲ unreachable`
//!   for a paired device, `○ pairing` and `– removing` for the rest. The
//!   footer counts them (`✓ 3 devices  3 reachable`), an alert once one
//!   doesn't answer (`▲ 3 devices  2 reachable · 1 unreachable`), whose
//!   hint then names that device, the one worth looking at; an empty
//!   fabric is `✓ No devices  home has none` with the hint that pairs one.
//! - `devices show <device>` gives the record as fields, the last of them
//!   when it last answered (`answered  2 min ago`), then its
//!   endpoints as a table (endpoint, device types, clusters), then, for a
//!   device whose addresses are all on a network this machine has no route
//!   to, an alert naming the host's settings. A device is named by its id,
//!   the first eight characters of it, or its label when one device has it.
//! - `remove <device>` asks the app to tell the device, then says what
//!   happened: `✓ removed  Desk lamp · 4c1e77a0`, or `… · it had already
//!   left`. One that doesn't answer is `matter.remove_unreachable`, whose
//!   next step is `--forget`, a person's call since the device keeps the
//!   fabric's certificate. `--forget` asks first, at a terminal, unless
//!   `--yes`; forgotten, the footer is an alert: `▲ forgotten  Desk lamp
//!   it keeps your certificate until it is reset`.
//! - `share <device> [--window <minutes>]` prints what someone types or
//!   turns into a QR code in another app, first: `code`, grouped as phones
//!   show one, `qr code`, its text whole so it copies, and `window`, how
//!   long both work. Then `✓ shared  Desk lamp · 4c1e77a0`, with `the
//!   earlier code no longer works` when it replaced one, and the hint `→
//!   jadpo matter share 4c1e77a0  makes a new code if this one is lost`,
//!   since nothing keeps this one. The code is the point of the command, so
//!   unlike `pair`'s it is on the screen (*assumption:* and in `--json`, as
//!   the page gives every action, ungrouped): it opens the device for a few
//!   minutes, once. A window another app opened, a device another app is
//!   changing, one that refuses, one that doesn't answer and one still
//!   pairing are `matter.unavailable`, each naming the device and what to
//!   do; a simulated device and a window outside 3 to 15 minutes are
//!   `cli.matter_arguments`.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_term::{
    Block, Cell, ColorChoice, Environment, Fact, Outcome, Screen, Stream, Style, Symbol, Table,
};
use serde_json::{Value, json};

use crate::fmt::project_not_found;
use crate::run::{Call, Reply, Session};

/// Whose fabric is asked: the project's `jadpo dev`, or a deployable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    Dev,
    Deployable(String),
}

/// Where the running app is asked, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub whose: Whose,
    pub socket: PathBuf,
    pub connection: String,
    /// The setting holding its fabric.
    pub setting: Option<String>,
}

/// `command` as it is typed: `jadpo thread`, or one of `jadpo matter`'s.
fn typed(command: &str) -> String {
    match command {
        "thread" => "jadpo thread".to_string(),
        _ => format!("jadpo matter {command}"),
    }
}

/// The running app `call` names, found from the project at its folder:
/// `jadpo dev`'s, or with `--deployable` that deployable's. `command` is
/// `thread`, or what follows `jadpo matter`.
pub fn app(call: &Call, command: &str) -> Result<App, Box<Reply>> {
    let (typed, thread) = (typed(command), command == "thread");
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        let name = if thread { "thread" } else { "matter" };
        return Err(Box::new(project_not_found(name)));
    };
    let loaded = jadpo_db::load(&root);
    let whose = match call.value("--deployable") {
        None => Whose::Dev,
        Some(name) => {
            let declared = jadpo_check::deployables::deployables(&loaded.db, loaded.project);
            if declared.get(name).is_none() {
                let names = declared.names();
                let listed: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
                let mut refused = arguments(
                    format!("`{name}` isn't one of the app's deployables"),
                    format!("The app's deployables are {}.", listed.join(", ")),
                    match jadpo_diag::nearest(name, names.iter().copied()) {
                        Some(near) => format!("Use `--deployable {near}`"),
                        None => "Name one of them with `--deployable`".to_string(),
                    },
                );
                if thread {
                    refused.rule = &rule::CLI_THREAD_ARGUMENTS;
                }
                return Err(Box::new(Reply::failed(refused)));
            }
            Whose::Deployable(name.to_string())
        }
    };
    let connections = jadpo_check::matter::matter_connections(&loaded.db, loaded.project);
    let Some(connection) = connections.list.first() else {
        return Err(Box::new(Reply::failed(unavailable(
            "The app has no Matter connection".to_string(),
            format!(
                "`{typed}` works on a Matter connection's fabric, `driver: Driver.matter` in `app.jadpo`, and the app declares none."
            ),
            "Declare one, then make its fabric with `jadpo matter fabric new`".to_string(),
            Decider::Agent,
        ))));
    };
    let folder =
        jadpo_host_native::matter::folder(&|name| call.environment.var(name).map(str::to_string));
    let network = match &whose {
        Whose::Dev => crate::dev_services::network_name(&root),
        Whose::Deployable(name) => format!(
            "jadpo-{}",
            jadpo_codegen::workers::worker_name(loaded.project.name(&loaded.db), name)
        ),
    };
    Ok(App {
        whose,
        socket: jadpo_host_native::matter::socket(&folder, &network),
        connection: connection.name.clone(),
        setting: connection.fabric.clone(),
    })
}

/// Asks `app` `request`, giving each line it answers to `each` until it
/// gives `false`; `Err` the refusal to show when nothing answers.
pub fn ask(
    app: &App,
    command: &str,
    request: &Value,
    each: &mut dyn FnMut(Value) -> bool,
) -> Result<(), Box<Diagnostic>> {
    let mut any = false;
    let asked = jadpo_host_native::control::ask(&app.socket, request, &mut |value| {
        any = true;
        each(value)
    });
    match asked {
        Ok(()) if any => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(Box::new(not_yours(command, &error.to_string())))
        }
        _ => Err(Box::new(unreachable(&app.whose, command))),
    }
}

/// The folder the app's socket is in isn't this user's alone, as `why`
/// says, so nothing was sent there.
fn not_yours(command: &str, why: &str) -> Diagnostic {
    let typed = typed(command);
    unavailable(
        "The folder the app listens in isn't yours alone".to_string(),
        format!(
            "{why}. `{typed}` asks only through a folder no other user can change, since whoever answers in another could take a pairing code."
        ),
        format!(
            "Run it as the user the app runs as, with the `{}` it was started with",
            jadpo_host_native::matter::FOLDER_VARIABLE
        ),
        Decider::Human,
    )
}

/// The one answer to `request`; `Err` the refusal when it is refused.
pub(crate) fn answer(app: &App, command: &str, request: &Value) -> Result<Value, Box<Diagnostic>> {
    let mut answer = Value::Null;
    ask(app, command, request, &mut |value| {
        answer = value;
        false
    })?;
    if let Some(code) = answer.get("refused").and_then(Value::as_str) {
        return Err(Box::new(refused(app, command, code, &answer)));
    }
    Ok(answer)
}

/// What a refusal from the running app means.
fn refused(app: &App, command: &str, code: &str, answer: &Value) -> Diagnostic {
    let message = answer
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(code)
        .to_string();
    let typed = typed(command);
    match code {
        "no_fabric" => unavailable(
            format!("{} has no fabric", running(&app.whose)),
            format!("{message}."),
            "Make one with `jadpo matter fabric new`, then restart the app".to_string(),
            Decider::Agent,
        ),
        "standby" => unavailable(
            format!("{} waits as a standby", running(&app.whose)),
            match command {
                "thread" => format!("{message}: only the server that holds the fabric runs its radio."),
                _ => format!("{message}: only the server that holds the fabric pairs and removes devices."),
            },
            format!("Run `{typed}` on the machine whose server holds it"),
            Decider::Human,
        ),
        "busy" => unavailable(
            format!("{} is busy", running(&app.whose)),
            format!("{message}."),
            format!("Run `{typed}` again in a few seconds"),
            Decider::Agent,
        ),
        "device_unknown" => arguments(
            "No device on the fabric has that name".to_string(),
            "A device is named by its id, the first eight characters of it, or its label when one device has it.".to_string(),
            "Run `jadpo matter devices` to see their ids".to_string(),
        ),
        "unreachable" => {
            let device = &answer["device"];
            remove_unreachable(
                &device["label"]
                    .as_str()
                    .map_or_else(|| short(device), str::to_string),
                &short(device),
            )
        }
        "read_refused" | "read_unanswered" | "not_paired" | "simulated" | "revoked"
            if command == "read" =>
        {
            crate::matter_read::not_read(code, answer)
        }
        "window_open" | "device_busy" | "device_refused" | "share_unreachable" | "not_paired"
        | "simulated" | "revoked" => not_shared(code, answer),
        "device_ambiguous" => arguments(
            "More than one device has that label".to_string(),
            "A label names a device only when one device has it.".to_string(),
            "Name it by its id, from `jadpo matter devices`".to_string(),
        ),
        _ => unavailable(
            format!("{} couldn't do it", running(&app.whose)),
            format!("{message}."),
            format!("Run `{typed}` again once it has started"),
            Decider::Human,
        ),
    }
}

// --- devices -------------------------------------------------------------------

/// `jadpo matter devices`, `devices list` or `devices show <device>`.
pub fn devices(call: &Call) -> Reply {
    if let Some(given) = given_flags(call).find(|given| *given != "--deployable") {
        return Reply::failed(arguments(
            format!("`jadpo matter devices` takes no `{given}`"),
            "It takes `--deployable`.".to_string(),
            format!("Run `jadpo matter devices` without `{given}`"),
        ));
    }
    let action = call.arguments.get(1).map(String::as_str);
    match action {
        None | Some("list") if call.arguments.len() <= 2 => list(call),
        Some("show") => match (call.arguments.get(2), call.arguments.len()) {
            (Some(device), 3) => show(call, device),
            _ => Reply::failed(arguments(
                "`jadpo matter devices show` needs one device".to_string(),
                "A device is named by its id, the first eight characters of it, or its label when one device has it.".to_string(),
                "Run `jadpo matter devices show <device>`".to_string(),
            )),
        },
        _ => Reply::failed(arguments(
            format!(
                "`{}` isn't something `jadpo matter devices` does",
                call.arguments[1..].join(" ")
            ),
            "It lists the fabric's devices, `list`, and shows one, `show <device>`.".to_string(),
            "Run `jadpo matter devices`".to_string(),
        )),
    }
}

pub(crate) fn given_flags(call: &Call) -> impl Iterator<Item = &'static str> + '_ {
    call.flags
        .iter()
        .copied()
        .chain(call.values.iter().map(|(flag, _)| *flag))
}

fn list(call: &Call) -> Reply {
    let app = match app(call, "devices") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let answer = match answer(&app, "devices", &json!({"do": "devices"})) {
        Ok(answer) => answer,
        Err(problem) => return Reply::failed(*problem),
    };
    let devices = answer["devices"].as_array().cloned().unwrap_or_default();
    let data = crate::telemetry::to_json(&json!({ "devices": devices }));
    Reply::screen(devices_screen(&devices, &app.connection, now_ms()), data)
}

/// The table of `devices`, as `jadpo matter devices` prints it at `now`.
pub fn devices_screen(devices: &[Value], connection: &str, now: i64) -> Screen {
    if devices.is_empty() {
        return Screen::new()
            .with(Block::summary(
                Outcome::Success,
                "No devices",
                vec![Fact::plain(format!("{connection} has none"))],
            ))
            .with(Block::hint("jadpo matter pair", "pairs one"));
    }
    let mut table = Table::new([
        "device",
        "label",
        "product",
        "network",
        "state",
        "endpoints",
        "paired",
    ])
    .cut(2)
    .right(5);
    for device in devices {
        let endpoints = device["endpoints"].as_array().map_or(0, Vec::len);
        table = table.row(vec![
            Cell::text(short(device)),
            Cell::text(device["label"].as_str().unwrap_or("–")),
            product_cell(device),
            Cell::text(device["network"].as_str().unwrap_or("–")),
            state_cell(standing(device)),
            Cell::text(if device["state"] == "paired" {
                endpoints.to_string()
            } else {
                "–".to_string()
            }),
            Cell::muted(
                device["paired_at"]
                    .as_str()
                    .and_then(jadpo_std::instant_millis)
                    .map_or_else(|| "–".to_string(), |at| age(at, now)),
            ),
        ]);
    }
    let count = |state: &str| {
        devices
            .iter()
            .filter(|device| standing(device) == state)
            .count()
    };
    let facts: Vec<Fact> = ["reachable", "unreachable", "revoked", "pairing", "removing"]
        .into_iter()
        .filter_map(|state| match count(state) {
            0 => None,
            n => Some(Fact::plain(format!("{n} {state}"))),
        })
        .collect();
    let away = |device: &&Value| standing(device) == "unreachable";
    let away = devices
        .iter()
        .filter(away)
        .find(|device| device["disowned"] == true)
        .or_else(|| devices.iter().find(away));
    let revoked = devices.iter().find(|device| standing(device) == "revoked");
    let (outcome, named, reason) = match revoked.or(away) {
        Some(device) if standing(device) == "revoked" => {
            (Outcome::Alert, device, "says how to remove it")
        }
        Some(device) if device["disowned"] == true => (
            Outcome::Alert,
            device,
            "says how to remove it if it was reset",
        ),
        Some(device) => (Outcome::Alert, device, "says when it last answered"),
        None => (
            Outcome::Success,
            &devices[0],
            "shows its endpoints and clusters",
        ),
    };
    Screen::new()
        .with(Block::Table(table))
        .with(Block::summary(
            outcome,
            crate::package::plural(devices.len(), "device", "devices"),
            facts,
        ))
        .with(Block::hint(
            format!("jadpo matter devices show {}", short(named)),
            reason,
        ))
}

/// Where a device stands: paired, whether it answers or is revoked, or what
/// is happening to it.
fn standing(device: &Value) -> &str {
    match device["state"].as_str().unwrap_or_default() {
        "paired" if device["revocation"] == "revoked" => "revoked",
        "paired" if device["reachable"] == false => "unreachable",
        "paired" => "reachable",
        state => state,
    }
}

fn product_cell(device: &Value) -> Cell {
    let product = device["product_name"]
        .as_str()
        .map(str::to_string)
        .or_else(|| {
            device["product_id"]
                .as_u64()
                .map(|id| format!("product 0x{id:04X}"))
        })
        .unwrap_or_else(|| "–".to_string());
    let product = match device["vendor_name"].as_str() {
        Some(vendor) if !product.starts_with(vendor) && device["product_name"].is_string() => {
            format!("{vendor} {product}")
        }
        _ => product,
    };
    if device["attestation"] == "test" {
        Cell::text(product).then(" test")
    } else {
        Cell::text(product)
    }
}

fn state_cell(state: &str) -> Cell {
    match state {
        "reachable" => Cell::state(Symbol::Running, "reachable"),
        "unreachable" => Cell::state(Symbol::Warning, "unreachable"),
        "revoked" => Cell::state(Symbol::Failure, "revoked"),
        "pairing" => Cell::state(Symbol::Pending, "pairing"),
        _ => Cell::state(Symbol::Skipped, "removing"),
    }
}

/// A device's short id: the first eight characters of its id.
pub(crate) fn short(device: &Value) -> String {
    device["device_id"]
        .as_str()
        .or_else(|| device["id"].as_str())
        .map_or_else(String::new, |id| id.chars().take(8).collect())
}

/// How long ago `at` was, in the largest unit: `now`, `5 min`, `3 h`,
/// `12 d`.
fn age(at: i64, now: i64) -> String {
    let seconds = (now - at).max(0) / 1000;
    match seconds {
        0..60 => "now".to_string(),
        60..3600 => format!("{} min", seconds / 60),
        3600..86_400 => format!("{} h", seconds / 3600),
        _ => format!("{} d", seconds / 86_400),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn show(call: &Call, device: &str) -> Reply {
    let app = match app(call, "devices show") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let answer = match answer(
        &app,
        "devices show",
        &json!({"do": "device", "device": device}),
    ) {
        Ok(answer) => answer,
        Err(problem) => return Reply::failed(*problem),
    };
    let data = crate::telemetry::to_json(&answer);
    Reply::screen(
        device_screen(&answer["device"], &answer["route"], now_ms()),
        data,
    )
}

/// One device's record, when it last answered before `now`, its endpoints,
/// and whether this machine has a route to it.
pub fn device_screen(device: &Value, route: &Value, now: i64) -> Screen {
    let text = |name: &str| device[name].as_str().unwrap_or("–").to_string();
    let vendor = match (device["vendor_name"].as_str(), device["vendor_id"].as_u64()) {
        (Some(name), Some(id)) => format!("{name}, 0x{id:04X}"),
        (None, Some(id)) => format!("0x{id:04X}"),
        _ => "–".to_string(),
    };
    let product = match (
        device["product_name"].as_str(),
        device["product_id"].as_u64(),
    ) {
        (Some(name), Some(id)) => format!("{name}, 0x{id:04X}"),
        (None, Some(id)) => format!("0x{id:04X}"),
        _ => "–".to_string(),
    };
    let node = device["node_id"]
        .as_u64()
        .map_or_else(|| "–".to_string(), |node| format!("0x{node:016X}"));
    let fields = vec![
        ("device".to_string(), text("device_id")),
        ("label".to_string(), text("label")),
        ("vendor".to_string(), vendor),
        ("product".to_string(), product),
        ("node".to_string(), node),
        ("network".to_string(), text("network")),
        ("proof".to_string(), text("attestation")),
        (
            "revoked".to_string(),
            match device["revocation"].as_str() {
                Some("revoked") => device["revoked_at"].as_str().unwrap_or("yes"),
                Some("unknown") => "unknown",
                Some(_) => "no",
                None => "–",
            }
            .to_string(),
        ),
        ("software".to_string(), text("software_version")),
        ("serial".to_string(), text("serial_number")),
        ("paired".to_string(), text("paired_at")),
        (
            "answered".to_string(),
            device["last_report_at"]
                .as_str()
                .and_then(jadpo_std::instant_millis)
                .map_or_else(
                    || "–".to_string(),
                    |at| match age(at, now).as_str() {
                        "now" => "just now".to_string(),
                        age => format!("{age} ago"),
                    },
                ),
        ),
    ];
    let mut screen = Screen::new().with(Block::Fields(fields));
    let endpoints = device["endpoints"].as_array().cloned().unwrap_or_default();
    if !endpoints.is_empty() {
        let mut table = Table::new(["endpoint", "device types", "clusters"])
            .right(0)
            .cut(2);
        for endpoint in &endpoints {
            table = table.row(vec![
                Cell::text(endpoint["endpoint"]["number"].to_string()),
                Cell::text(names(&endpoint["device_types"])),
                Cell::text(names(&endpoint["clusters"])),
            ]);
        }
        screen.push(Block::Table(table));
    }
    if route == &Value::Bool(false) {
        screen.push(Block::Alerts(vec![format!(
            "No route to its network: {}",
            jadpo_matter::route::ADVICE
        )]));
    }
    let standing = standing(device);
    if standing == "revoked" {
        screen.push(Block::Alerts(vec![format!(
            "One of its certificates was revoked, so your app sends it nothing and takes none of its reports. `jadpo matter remove {}` takes it off your fabric",
            short(device)
        )]));
    }
    // Nothing proves who said so, so it is told and never acted on.
    if standing == "unreachable" && device["disowned"] == true {
        screen.push(Block::Alerts(vec![format!(
            "It says it no longer holds your fabric. If it was reset, run `jadpo matter remove {} --forget`",
            short(device)
        )]));
    }
    let name = device["label"]
        .as_str()
        .map_or_else(|| short(device), str::to_string);
    screen.push(Block::summary(
        if matches!(standing, "unreachable" | "revoked") {
            Outcome::Alert
        } else {
            Outcome::Success
        },
        name,
        vec![
            Fact::plain(standing),
            Fact::plain(crate::package::plural(
                endpoints.len(),
                "endpoint",
                "endpoints",
            )),
        ],
    ));
    screen
}

/// The names in a list of device types or clusters, `other` by number.
fn names(list: &Value) -> String {
    let names: Vec<String> = list
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    Value::String(name) => name.clone(),
                    other => other["value"]
                        .as_u64()
                        .map_or_else(|| "other".to_string(), |id| format!("0x{id:04X}")),
                })
                .collect()
        })
        .unwrap_or_default();
    if names.is_empty() {
        "–".to_string()
    } else {
        names.join(", ")
    }
}

// --- pair ------------------------------------------------------------------------

/// What a `jadpo matter pair` or `remove --forget` session works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatterArgs {
    pub app: App,
    pub doing: Doing,
    pub json: bool,
    pub choice: ColorChoice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    Pair {
        label: Option<String>,
    },
    Forget {
        device: String,
    },
    /// `jadpo matter log --follow`.
    Follow(crate::matter_log::Query),
}

/// `jadpo matter pair [--label <label>]`.
pub fn pair(call: &Call) -> Reply {
    if let Some(given) =
        given_flags(call).find(|given| !["--label", "--deployable"].contains(given))
    {
        return Reply::failed(arguments(
            format!("`jadpo matter pair` takes no `{given}`"),
            "It takes `--label` and `--deployable`; the code is asked for at a prompt.".to_string(),
            format!("Run `jadpo matter pair` without `{given}`"),
        ));
    }
    if call.arguments.len() > 1 {
        return Reply::failed(arguments(
            "`jadpo matter pair` takes no code as an argument".to_string(),
            "A pairing code in an argument stays in the shell's history, so it is asked for at a hidden prompt.".to_string(),
            "Run `jadpo matter pair` and type the code when asked".to_string(),
        ));
    }
    let label = call.value("--label").map(str::to_string);
    if let Some(label) = &label
        && !jadpo_host_native::matter::label_ok(label)
    {
        return Reply::failed(arguments(
            "That label isn't a device's".to_string(),
            format!(
                "A device's label, a `Matter.DeviceLabel`, is 1 to {} characters, with no control characters.",
                jadpo_std::matter::DEVICE_LABEL_MAX
            ),
            "Give a shorter `--label`".to_string(),
        ));
    }
    if !call.environment.stdin_terminal {
        return Reply::failed(arguments(
            "`jadpo matter pair` needs a terminal".to_string(),
            "The pairing code is typed at a hidden prompt, never given as an argument or piped in, so it can't land in shell history, a log or a chat.".to_string(),
            "Run `jadpo matter pair` yourself in a terminal".to_string(),
        )
        .next_for(
            "Run `jadpo matter pair` yourself in a terminal",
            Decider::Human,
        ));
    }
    let app = match app(call, "pair") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    Reply::Session(Session::Matter(Box::new(MatterArgs {
        app,
        doing: Doing::Pair { label },
        json: call.json,
        choice: ColorChoice::Auto,
    })))
}

/// Runs a `jadpo matter pair` or `remove --forget` session: its prompt,
/// then what the running app says; the exit code.
pub fn serve(args: &MatterArgs, env: &Environment) -> u8 {
    let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
    let mut err = std::io::stderr();
    let fail = |problem: &Diagnostic, err: &mut dyn std::io::Write| {
        let screen = Screen::new().with(Block::diagnostic(problem, &()));
        let _ = err.write_all(screen.render(&err_style).as_bytes());
        1
    };
    match &args.doing {
        Doing::Pair { .. } => {
            // The app is asked first, so a code is never typed for an
            // app that can't take it.
            let fabric = match answer(&args.app, "pair", &json!({"do": "fabric show"})) {
                Ok(answer) => answer["fabric"].clone(),
                Err(problem) => return fail(&problem, &mut err),
            };
            if fabric["standing"] != "held" {
                let code = match fabric["standing"].as_str() {
                    Some("no_fabric") => "no_fabric",
                    _ => "standby",
                };
                let problem = refused(
                    &args.app,
                    "pair",
                    code,
                    &json!({
                        "message": if code == "no_fabric" {
                            "The app runs an empty stand-in, with no fabric to pair a device on"
                        } else {
                            "This server waits as a standby; another holds the fabric"
                        }
                    }),
                );
                return fail(&problem, &mut err);
            }
            let header = Screen::new().with(Block::header(
                "jadpo matter pair",
                [
                    args.app.connection.clone(),
                    format!(
                        "fabric {}",
                        fabric["fabric_id"].as_str().unwrap_or_default()
                    ),
                ],
            ));
            let _ = err.write_all(header.render(&err_style).as_bytes());
            let paint = |token: jadpo_term::Token, text: &str| token.painted(text, &err_style);
            let typed = crate::config::read_value(true, || {
                let _ = write!(
                    err,
                    "{} Pairing code {}  ",
                    paint(jadpo_term::Token::Accent, "?"),
                    paint(jadpo_term::Token::Muted, "hidden")
                );
                let _ = err.flush();
            });
            let _ = writeln!(err);
            let code = match typed {
                Ok(typed) => typed,
                Err(why) => {
                    return fail(
                        &unavailable(
                            "The prompt for the pairing code failed".to_string(),
                            why,
                            "Run `jadpo matter pair` again in a terminal that can hide what you type".to_string(),
                            Decider::Human,
                        ),
                        &mut err,
                    );
                }
            };
            let ran = pair_with(args, &code, env);
            drop(code);
            let _ = err.write_all(ran.stderr.as_bytes());
            let _ = std::io::stdout().write_all(ran.stdout.as_bytes());
            ran.code
        }
        Doing::Forget { device } => {
            let paint = |token: jadpo_term::Token, text: &str| token.painted(text, &err_style);
            let typed = crate::config::read_value(false, || {
                let _ = write!(
                    err,
                    "{} Forget {device} if it can't be reached? It keeps your certificate until it is reset {}  ",
                    paint(jadpo_term::Token::Accent, "?"),
                    paint(jadpo_term::Token::Muted, "y/N")
                );
                let _ = err.flush();
            })
            .unwrap_or_default();
            if !matches!(typed.trim(), "y" | "Y" | "yes") {
                let screen = Screen::new().with(Block::summary(
                    Outcome::Success,
                    "Nothing removed",
                    vec![Fact::plain(format!("{device} is as it was"))],
                ));
                let _ = err.write_all(screen.render(&err_style).as_bytes());
                return 0;
            }
            let ran = removed(&args.app, device, true, args.json, env, args.choice);
            let _ = err.write_all(ran.stderr.as_bytes());
            let _ = std::io::stdout().write_all(ran.stdout.as_bytes());
            ran.code
        }
        Doing::Follow(query) => crate::matter_log::follow(args, query, env),
    }
}

/// What a session printed: stdout, stderr and its exit code.
#[derive(Debug)]
pub struct Ran {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
}

/// Pairs the device whose code is `code` through `args.app`: the steps as
/// they finish on stderr, the outcome on stdout. What a session runs once
/// the code is typed, and what a test runs with a device's code. The code
/// goes to the app's socket and nowhere else.
pub fn pair_with(args: &MatterArgs, code: &str, env: &Environment) -> Ran {
    let style = Style::detect(env, args.json, args.choice, Stream::Stdout);
    let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
    let label = match &args.doing {
        Doing::Pair { label } => label.clone(),
        Doing::Forget { .. } | Doing::Follow(_) => None,
    };
    let mut stderr = String::new();
    let status = |outcome: Outcome, text: String| {
        Screen::new()
            .with(Block::Status {
                outcome,
                text,
                rows: Vec::new(),
            })
            .render(&err_style)
    };
    stderr.push_str(&status(
        Outcome::Success,
        "Pairing code  hidden".to_string(),
    ));
    let discriminator = jadpo_std::matter::setup_code::parse(code)
        .map(|parts| parts.discriminator.to_string())
        .unwrap_or_default();
    let started = Instant::now();
    let mut node = None;
    let mut step: Option<String> = None;
    let mut way = Way::default();
    let mut ended: Option<Value> = None;
    let mut refusal: Option<Diagnostic> = None;
    let mut request = json!({"do": "pair", "code": code, "label": label});
    let asked = ask(&args.app, "pair", &request, &mut |line| {
        if let Some(code) = line.get("refused").and_then(Value::as_str) {
            refusal = Some(refused(&args.app, "pair", code, &line));
            return false;
        }
        if let Some(started) = line.get("started") {
            node = started["node_id"].as_u64();
            return true;
        }
        if let Some(next) = line.get("step").and_then(Value::as_str) {
            way.bluetooth = line.get("bluetooth") == Some(&Value::Bool(true));
            way.thread |= line.get("network").and_then(Value::as_str) == Some("thread");
            if let Some(done) = step
                .as_deref()
                .and_then(|done| finished(done, &discriminator, way, node))
            {
                stderr.push_str(&status(Outcome::Success, done));
            }
            step = Some(next.to_string());
            return true;
        }
        ended = Some(line);
        false
    });
    if let Some(Value::String(text)) = request.get_mut("code") {
        zeroize::Zeroize::zeroize(text);
    }
    let elapsed = started.elapsed().as_secs_f64();
    let fail = |problem: Diagnostic, stderr: String| {
        let screen = Screen::new().with(Block::diagnostic(&problem, &()));
        Ran {
            stdout: if args.json {
                document(None, std::slice::from_ref(&problem))
            } else {
                String::new()
            },
            stderr: stderr + &screen.render(&err_style),
            code: 1,
        }
    };
    if let Err(problem) = asked {
        return fail(*problem, stderr);
    }
    if let Some(problem) = refusal {
        return fail(problem, stderr);
    }
    let Some(ended) = ended else {
        return fail(
            unavailable(
                format!(
                    "{} stopped answering while it paired",
                    running(&args.app.whose)
                ),
                "The pairing went on in the app; it fails `interrupted` if the app stopped."
                    .to_string(),
                "Run `jadpo matter devices` to see whether the device joined".to_string(),
                Decider::Human,
            ),
            stderr,
        );
    };
    if let Some(record) = ended.get("paired") {
        if let Some(done) = step
            .as_deref()
            .and_then(|done| finished(done, &discriminator, way, node))
        {
            stderr.push_str(&status(Outcome::Success, done));
        }
        stderr.push_str(&status(Outcome::Success, read_line(record)));
        let short: String = record["id"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(8)
            .collect();
        let mut facts = Vec::new();
        if let Some(label) = record["label"].as_str() {
            facts.push(Fact::plain(label));
        }
        facts.push(Fact::plain(short.clone()));
        let product = product_cell(record);
        facts.push(Fact::plain(format!("{}{}", product.text, product.muted)));
        facts.push(Fact::plain(format!("in {elapsed:.1} s")));
        let screen = Screen::new()
            .with(Block::summary(Outcome::Success, "paired", facts))
            .with(Block::hint(
                format!("jadpo matter devices show {short}"),
                "shows its endpoints and clusters",
            ));
        let data = crate::telemetry::to_json(&json!({ "device": record }));
        return Ran {
            stdout: if args.json {
                document(Some(data), &[])
            } else {
                screen.render(&style)
            },
            stderr,
            code: 0,
        };
    }
    let failed = &ended["failed"];
    let reason = failed["reason"].as_str().unwrap_or("refused");
    let at = step.as_deref().unwrap_or("finding");
    let detail = failed["detail"].as_str();
    stderr.push_str(
        &Screen::new()
            .with(Block::Status {
                outcome: Outcome::Failure,
                text: format!(
                    "{}: {reason}, {}",
                    doing_words(at, way),
                    refusal_words(reason)
                ),
                rows: detail
                    .map(|detail| ("because".to_string(), detail.to_string()))
                    .into_iter()
                    .collect(),
            })
            .render(&err_style),
    );
    let mut screen = Screen::new();
    if failed["route"] == Value::Bool(true) {
        screen.push(Block::Alerts(vec![format!(
            "No route to the device's network: {}",
            jadpo_matter::route::ADVICE
        )]));
    }
    screen.push(Block::summary(
        Outcome::Failure,
        "not paired",
        vec![
            Fact::problem(reason),
            Fact::plain(format!("in {elapsed:.1} s")),
        ],
    ));
    let (command, why) = refusal_hint(reason);
    screen.push(Block::hint(command, why));
    let data = crate::telemetry::to_json(&json!({
        "failed": { "reason": reason, "step": at, "detail": detail },
    }));
    Ran {
        stdout: if args.json {
            document(Some(data), &[])
        } else {
            screen.render(&style)
        },
        stderr,
        code: 1,
    }
}

/// The way a device was paired, as its steps said.
#[derive(Clone, Copy, Default)]
struct Way {
    /// It was found over Bluetooth, being on no network.
    bluetooth: bool,
    /// The network it was given is a Thread one.
    thread: bool,
}

impl Way {
    fn network(self) -> &'static str {
        if self.thread { "Thread" } else { "Wi-Fi" }
    }
}

/// The status line of step `step` once it has finished; `None` for one
/// the screen doesn't list.
fn finished(step: &str, discriminator: &str, way: Way, node: Option<u64>) -> Option<String> {
    match step {
        "finding" => {
            let place = if way.bluetooth {
                "over Bluetooth"
            } else {
                "on the network"
            };
            Some(format!(
                "Found the device {place}, discriminator {discriminator}"
            ))
        }
        "attesting" => Some("Verified its attestation".to_string()),
        "issuing" => Some(match node {
            Some(node) => format!("Issued its certificate, node 0x{node:016X}"),
            None => "Issued its certificate".to_string(),
        }),
        "joining" => Some(format!("Gave it the {} network", way.network())),
        _ => None,
    }
}

/// The read step's line, from the record.
fn read_line(record: &Value) -> String {
    let endpoints = record["endpoints"].as_array().cloned().unwrap_or_default();
    let mut types: Vec<String> = Vec::new();
    for endpoint in &endpoints {
        for name in names(&endpoint["device_types"]).split(", ") {
            if !types.iter().any(|known| known == name) {
                types.push(name.to_string());
            }
        }
    }
    format!(
        "Read its {}, {}",
        crate::package::plural(endpoints.len(), "endpoint", "endpoints"),
        crate::run::both(&types)
    )
}

/// What step `step` was doing, for the line that says it failed.
fn doing_words(step: &str, way: Way) -> &'static str {
    match step {
        "opening" => "Opening a session",
        "attesting" => "Verifying its attestation",
        "issuing" => "Issuing its certificate",
        "reading" => "Reading its endpoints",
        "joining" if way.thread => "Joining the Thread network",
        "joining" => "Joining the Wi-Fi network",
        "completing" => "Completing the pairing",
        _ => "Finding the device",
    }
}

/// What a `Matter.PairingRefusal` means (area 11, "Pairing a device").
fn refusal_words(reason: &str) -> &'static str {
    match reason {
        "not_found" => "no device with the code's discriminator answered",
        "wrong_code" => "a device answered, and the passcode didn't open a session",
        "attestation" => "its certificates didn't verify against an authority Jadpo trusts",
        "test_device" => {
            "its certificates are a test authority's, and the connection doesn't allow test devices"
        }
        "revoked" => "its certificate is on the CSA's list of revoked ones",
        "no_network" => "it needs Wi-Fi or Thread credentials the connection doesn't have",
        "timed_out" => "it stopped answering",
        "interrupted" => "the server stopped, or couldn't keep it, while pairing",
        _ => "the device refused a step",
    }
}

/// The one hint after a refusal.
fn refusal_hint(reason: &str) -> (&'static str, &'static str) {
    match reason {
        "not_found" => (
            "jadpo matter pair",
            "again once the device is in pairing mode nearby",
        ),
        "wrong_code" => (
            "jadpo matter pair",
            "again with the code the device shows now",
        ),
        "test_device" => (
            "jadpo help matter",
            "says how `test_devices: true` lets a test device join",
        ),
        "no_network" => (
            "jadpo help matter",
            "says how `wifi:` and `thread:` give a new device its network",
        ),
        _ => ("jadpo matter pair", "tries again"),
    }
}

// --- remove ----------------------------------------------------------------------

/// `jadpo matter remove <device> [--forget] [--yes]`.
pub fn remove(call: &Call) -> Reply {
    if let Some(given) =
        given_flags(call).find(|given| !["--forget", "--yes", "--deployable"].contains(given))
    {
        return Reply::failed(arguments(
            format!("`jadpo matter remove` takes no `{given}`"),
            "It takes `--forget`, `--yes` and `--deployable`.".to_string(),
            format!("Run `jadpo matter remove` without `{given}`"),
        ));
    }
    let (Some(device), 2) = (call.arguments.get(1), call.arguments.len()) else {
        return Reply::failed(arguments(
            "`jadpo matter remove` needs one device".to_string(),
            "A device is named by its id, the first eight characters of it, or its label when one device has it.".to_string(),
            "Run `jadpo matter remove <device>`".to_string(),
        ));
    };
    let forget = call.flag("--forget");
    if call.flag("--yes") && !forget {
        return Reply::failed(arguments(
            "`--yes` answers `--forget`'s prompt".to_string(),
            "Without `--forget` nothing is asked.".to_string(),
            format!("Run `jadpo matter remove {device}`"),
        ));
    }
    let app = match app(call, "remove") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    if forget && !call.flag("--yes") {
        if !call.environment.stdin_terminal {
            return Reply::failed(arguments(
                "`jadpo matter remove --forget` asks first".to_string(),
                "A device that can't be reached keeps your certificate until it is reset, so forgetting it is confirmed at a prompt; there is no terminal to ask at.".to_string(),
                format!("Run `jadpo matter remove {device} --forget --yes` to answer it"),
            ));
        }
        return Reply::Session(Session::Matter(Box::new(MatterArgs {
            app,
            doing: Doing::Forget {
                device: device.clone(),
            },
            json: call.json,
            choice: ColorChoice::Auto,
        })));
    }
    let request = json!({"do": "remove", "device": device, "forget": forget});
    match answer(&app, "remove", &request) {
        Ok(answer) => {
            let data = crate::telemetry::to_json(&answer);
            Reply::screen(removed_screen(&answer["removed"]), data)
        }
        Err(problem) => Reply::failed(*problem),
    }
}

/// `remove`'s screen once the app has answered.
fn removed_screen(removed: &Value) -> Screen {
    let device = &removed["device"];
    let name = device["label"]
        .as_str()
        .map_or_else(|| short(device), str::to_string);
    let short = short(device);
    match removed["reason"].as_str() {
        Some("forgotten") => Screen::new().with(
            Block::summary(
                Outcome::Alert,
                "forgotten",
                vec![
                    Fact::plain(name),
                    Fact::plain("it keeps your certificate until it is reset"),
                ],
            )
            .with_plain_headline("forgotten"),
        ),
        Some("left") => Screen::new().with(Block::summary(
            Outcome::Success,
            "removed",
            vec![
                Fact::plain(name),
                Fact::plain(short),
                Fact::plain("it had already left"),
            ],
        )),
        _ => Screen::new().with(Block::summary(
            Outcome::Success,
            "removed",
            vec![Fact::plain(name), Fact::plain(short)],
        )),
    }
}

// --- share -----------------------------------------------------------------------

/// How many minutes a window is open unless `--window` says.
const WINDOW_DEFAULT: u16 = 15;

/// `jadpo matter share <device> [--window <minutes>]`.
pub fn share(call: &Call) -> Reply {
    if let Some(given) =
        given_flags(call).find(|given| !["--window", "--deployable"].contains(given))
    {
        return Reply::failed(arguments(
            format!("`jadpo matter share` takes no `{given}`"),
            "It takes `--window` and `--deployable`.".to_string(),
            format!("Run `jadpo matter share` without `{given}`"),
        ));
    }
    let (Some(device), 2) = (call.arguments.get(1), call.arguments.len()) else {
        return Reply::failed(arguments(
            "`jadpo matter share` needs one device".to_string(),
            "A device is named by its id, the first eight characters of it, or its label when one device has it.".to_string(),
            "Run `jadpo matter share <device>`".to_string(),
        ));
    };
    let allowed = jadpo_host_native::matter::WINDOW_MINUTES;
    let minutes = match call.value("--window") {
        None => WINDOW_DEFAULT,
        Some(written) => match written.parse::<u16>() {
            Ok(minutes) if allowed.contains(&minutes) => minutes,
            _ => {
                return Reply::failed(arguments(
                    format!("`{written}` isn't how long a pairing window can be open"),
                    format!(
                        "A Matter device opens its window for {} to {} minutes.",
                        allowed.start(),
                        allowed.end()
                    ),
                    format!(
                        "Give whole minutes, such as `--window {}`, or leave it out for {WINDOW_DEFAULT}",
                        allowed.start()
                    ),
                ));
            }
        },
    };
    let app = match app(call, "share") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let request = json!({"do": "share", "device": device, "window": minutes});
    match answer(&app, "share", &request) {
        Ok(answer) => {
            let data = crate::telemetry::to_json(&answer);
            Reply::screen(shared_screen(&answer["shared"]), data)
        }
        Err(problem) => Reply::failed(*problem),
    }
}

/// `share`'s screen: the one place the code is shown.
pub fn shared_screen(shared: &Value) -> Screen {
    let device = &shared["device"];
    let short = short(device);
    let minutes = shared["window_minutes"].as_u64().unwrap_or_default();
    let mut facts = Vec::new();
    if let Some(label) = device["label"].as_str() {
        facts.push(Fact::plain(label));
    }
    facts.push(Fact::plain(short.clone()));
    if shared["replaced"] == true {
        facts.push(Fact::plain("the earlier code no longer works"));
    }
    Screen::new()
        .with(Block::Fields(vec![
            (
                "code".to_string(),
                grouped(shared["code"].as_str().unwrap_or_default()),
            ),
            (
                "qr code".to_string(),
                shared["qr_code"].as_str().unwrap_or_default().to_string(),
            ),
            (
                "window".to_string(),
                format!("{minutes} minutes, or until an app pairs with the code"),
            ),
        ]))
        .with(Block::summary(Outcome::Success, "shared", facts))
        .with(Block::hint(
            format!("jadpo matter share {short}"),
            "makes a new code if this one is lost",
        ))
}

/// A manual code's eleven digits as phones show them: `3497-011-2332`.
fn grouped(code: &str) -> String {
    match (code.get(..4), code.get(4..7), code.get(7..)) {
        (Some(first), Some(second), Some(rest)) => format!("{first}-{second}-{rest}"),
        _ => code.to_string(),
    }
}

/// Why the device `answer` names wasn't shared.
fn not_shared(code: &str, answer: &Value) -> Diagnostic {
    let device = &answer["device"];
    let id = short(device);
    let name = device["label"]
        .as_str()
        .map_or_else(|| id.clone(), str::to_string);
    let again = format!("jadpo matter share {id}");
    match code {
        "window_open" => unavailable(
            format!("{name}'s pairing window is already open"),
            "A device has one window at a time, and another app, or the device's own button, opened this one, so it is left as it is.".to_string(),
            format!("Use the code that app shows, or run `{again}` once that window closes, at most 15 minutes after it opened"),
            Decider::Human,
        ),
        "device_busy" => unavailable(
            format!("Another app is pairing with {name} or changing it"),
            "A device takes one such change at a time, and said that one is under way.".to_string(),
            format!("Run `{again}` in a minute"),
            Decider::Agent,
        ),
        "device_refused" => unavailable(
            format!("{name} refused to open its pairing window"),
            match answer["status"].as_u64() {
                // Matter's `UNSUPPORTED_ACCESS`.
                Some(0x7E) => "It says your app may not administer it: another app that does may have changed what yours can do.".to_string(),
                Some(status) => format!("It answered with Matter's status 0x{status:02X}."),
                None => "It gave no reason.".to_string(),
            },
            "Open its pairing window from another app that controls it, or with its button".to_string(),
            Decider::Human,
        ),
        "not_paired" => unavailable(
            format!("{name} isn't paired"),
            "Only a device that has joined the fabric, and isn't being removed, can be shared.".to_string(),
            "Run `jadpo matter devices` to see where it stands".to_string(),
            Decider::Agent,
        ),
        "revoked" => unavailable(
            format!("{name} is revoked, so it isn't shared"),
            "One of its certificates was revoked since it paired, so your app sends it nothing.".to_string(),
            format!("Take it off your fabric with `jadpo matter remove {id}`"),
            Decider::Human,
        ),
        "simulated" => arguments(
            format!("{name} is a simulated device"),
            "`jadpo matter simulate` made it, so there is no device whose window could open.".to_string(),
            "Share a device you paired, from `jadpo matter devices`".to_string(),
        ),
        _ => unavailable(
            format!("{name} can't be reached, so it isn't shared"),
            "It didn't answer. If its window did open, nobody has the code, and it closes by itself.".to_string(),
            format!("Check that it is on and on the network, then run `{again}` again"),
            Decider::Human,
        ),
    }
}

/// Removes `device`, forgetting it if it can't be reached, as a session's
/// prompt agreed.
fn removed(
    app: &App,
    device: &str,
    forget: bool,
    json: bool,
    env: &Environment,
    choice: ColorChoice,
) -> Ran {
    let style = Style::detect(env, json, choice, Stream::Stdout);
    let err_style = Style::detect(env, false, choice, Stream::Stderr);
    let request = json!({"do": "remove", "device": device, "forget": forget});
    match answer(app, "remove", &request) {
        Ok(answer) => Ran {
            stdout: if json {
                document(Some(crate::telemetry::to_json(&answer)), &[])
            } else {
                removed_screen(&answer["removed"]).render(&style)
            },
            stderr: String::new(),
            code: 0,
        },
        Err(problem) => Ran {
            stdout: String::new(),
            stderr: Screen::new()
                .with(Block::diagnostic(&problem, &()))
                .render(&err_style),
            code: 1,
        },
    }
}

/// A removal the device didn't answer: `device` names it as the screens
/// do, its label or its short id, and the commands name it by its short
/// id, `id`, which needs no quoting.
pub fn remove_unreachable(device: &str, id: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::MATTER_REMOVE_UNREACHABLE,
        format!("`{device}` didn't answer, so it still holds your fabric"),
    )
    .reason("A device told to forget the fabric must answer; one that can't be reached keeps your certificate, so its record is kept too.")
    .next_for(
        format!("Bring it back on the network and run `jadpo matter remove {id}` again, or `jadpo matter remove {id} --forget` to delete its record anyway"),
        Decider::Human,
    )
}

// --- words ------------------------------------------------------------------------

/// A session's `--json` document: the envelope every command writes.
fn document(data: Option<jadpo_term::Json>, diagnostics: &[Diagnostic]) -> String {
    jadpo_term::short_envelope(Some("matter"), data, diagnostics, &()).to_document()
}

/// What is asked, in words.
pub fn running(whose: &Whose) -> String {
    match whose {
        Whose::Dev => "`jadpo dev`".to_string(),
        Whose::Deployable(name) => format!("`{name}`"),
    }
}

/// Nothing answers where the app listens.
pub fn unreachable(whose: &Whose, command: &str) -> Diagnostic {
    let typed = typed(command);
    match whose {
        Whose::Dev => unavailable(
            "No `jadpo dev` is running for this project".to_string(),
            format!("`{typed}` asks the running app, which holds the fabric, never the devices."),
            format!("Start `jadpo dev`, then run `{typed}` again"),
            Decider::Agent,
        ),
        Whose::Deployable(name) => unavailable(
            format!("`{name}` isn't running on this machine"),
            format!(
                "`{typed} --deployable {name}` asks the running deployable, and nothing answers where it listens. A deployable started with another `{}` listens in that folder instead.",
                jadpo_host_native::matter::FOLDER_VARIABLE
            ),
            format!(
                "Run it on the machine `{name}` runs on, with the same `{}`",
                jadpo_host_native::matter::FOLDER_VARIABLE
            ),
            Decider::Human,
        ),
    }
}

pub fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_MATTER_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

pub fn unavailable(message: String, reason: String, next: String, decider: Decider) -> Diagnostic {
    Diagnostic::new(&rule::MATTER_UNAVAILABLE, message)
        .reason(reason)
        .next_for(next, decider)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen at a terminal 100 columns wide, its bold taken out.
    fn at_a_terminal(screen: &Screen) -> String {
        let mut style = jadpo_term::Style::new(jadpo_term::Mode::Rich);
        style.width = 100;
        let mut text = String::new();
        let mut coded = false;
        for c in screen.render(&style).chars() {
            match c {
                '\u{1b}' => coded = true,
                'm' if coded => coded = false,
                _ if coded => {}
                c => text.push(c),
            }
        }
        text
    }

    fn device(id: &str, label: &str, product: (&str, &str), network: &str, paired: &str) -> Value {
        json!({
            "id": format!("{id}-2f0b-4c57-9d1e-5b8a7c6d4e3f"),
            "label": label,
            "vendor_name": product.0,
            "product_name": product.1,
            "network": network,
            "attestation": "production",
            "state": "paired",
            "reachable": true,
            "last_report_at": "1970-02-19T23:58:00Z",
            "paired_at": format!("{paired}T00:00:00Z"),
            "endpoints": [{}],
        })
    }

    /// The listing area 14 shows, with one device that doesn't answer.
    #[test]
    fn a_device_that_doesnt_answer_is_what_the_listing_points_at() {
        // 1970-02-20.
        let now = 50 * 86_400_000;
        let mut lamp = device(
            "4c1e77a0",
            "Desk lamp",
            ("Example", "Lighting A19"),
            "wifi",
            "1970-02-17",
        );
        lamp["endpoints"] = json!([{}, {}]);
        let sensor = device(
            "9b20d3f1",
            "Hall sensor",
            ("Example", "Sensors TH1"),
            "thread",
            "1970-02-08",
        );
        let mut radiator = device(
            "e7a5c044",
            "Radiator",
            ("Example", "Heating TRV"),
            "thread",
            "1970-01-11",
        );
        radiator["reachable"] = json!(false);
        let shown = at_a_terminal(&devices_screen(
            &[lamp.clone(), sensor, radiator.clone()],
            "home",
            now,
        ));
        let page = include_str!("../../../docs/language/14-tooling.md");
        let after = page
            .split_once("$ jadpo matter devices\n")
            .expect("the page's listing")
            .1;
        let listing = after.split_once("```").expect("its end").0;
        assert_eq!(shown.trim_end(), listing.trim_end(), "{shown}");

        let all = at_a_terminal(&devices_screen(&[lamp], "home", now));
        assert!(all.contains("✓ 1 device  1 reachable"), "{all}");
        let one = at_a_terminal(&device_screen(&radiator, &Value::Null, now));
        assert!(
            one.contains("▲ Radiator  unreachable · 1 endpoint"),
            "{one}"
        );
        assert!(one.contains("answered"), "{one}");
        assert!(one.contains("2 min ago"), "{one}");
    }

    /// A revoked device comes before one that only doesn't answer, and the
    /// screen of one says what that means and how to take it off.
    #[test]
    fn a_revoked_device_is_what_the_listing_points_at() {
        let now = 50 * 86_400_000;
        let of =
            |id: &str, label: &str| device(id, label, ("Example", "Plug P1"), "wifi", "1970-02-17");
        let mut away = of("e7a5c044", "Radiator");
        away["reachable"] = json!(false);
        let mut lamp = of("4c1e77a0", "Desk lamp");
        lamp["revocation"] = json!("clear");
        let clear = at_a_terminal(&device_screen(&lamp, &Value::Null, now));
        assert!(clear.contains("revoked   no\n"), "{clear}");
        lamp["revocation"] = json!("unknown");
        let unknown = at_a_terminal(&device_screen(&lamp, &Value::Null, now));
        assert!(unknown.contains("revoked   unknown\n"), "{unknown}");
        assert!(unknown.contains("✓ Desk lamp  reachable"), "{unknown}");
        lamp["revocation"] = json!("revoked");
        lamp["revoked_at"] = json!("1970-02-19T00:00:00Z");
        lamp["reachable"] = Value::Null;
        let shown = at_a_terminal(&device_screen(&lamp, &Value::Null, now));
        assert!(shown.contains("revoked   1970-02-19T00:00:00Z"), "{shown}");
        assert!(shown.contains("jadpo matter remove 4c1e77a0"), "{shown}");
        assert!(shown.contains("▲ Desk lamp  revoked"), "{shown}");
        let listed = at_a_terminal(&devices_screen(&[away, lamp], "home", now));
        assert!(listed.contains("✗ revoked"), "{listed}");
        assert!(
            listed.contains("jadpo matter devices show 4c1e77a0  says how to remove it"),
            "{listed}"
        );
    }

    /// What a device says unsigned is shown, never acted on: it stays on
    /// the list, and the person says whether it was reset.
    #[test]
    fn a_device_that_says_it_left_is_listed_with_how_to_remove_it() {
        let now = 50 * 86_400_000;
        let mut lamp = device(
            "4c1e77a0",
            "Desk lamp",
            ("Example", "Lighting A19"),
            "wifi",
            "1970-02-17",
        );
        let said = "It says it no longer holds your fabric. If it was reset, run `jadpo matter remove 4c1e77a0 --forget`";
        lamp["disowned"] = json!(true);
        let answers = at_a_terminal(&device_screen(&lamp, &Value::Null, now));
        assert!(!answers.contains("no longer holds"), "{answers}");
        lamp["reachable"] = json!(false);
        let shown = at_a_terminal(&device_screen(&lamp, &Value::Null, now));
        let joined = shown.replace("\n  ", " ");
        assert!(joined.contains(said), "{shown}");
        let mut other = device(
            "e7a5c044",
            "Radiator",
            ("Example", "Heating TRV"),
            "thread",
            "1970-01-11",
        );
        other["reachable"] = json!(false);
        let listed = at_a_terminal(&devices_screen(&[other, lamp], "home", now));
        assert!(
            listed.contains("jadpo matter devices show 4c1e77a0  says how to remove it"),
            "{listed}"
        );
    }

    /// An app that answers each request with `lines`, in a folder of its
    /// own, and what it was sent.
    #[cfg(unix)]
    fn answering(
        name: &str,
        lines: &[Value],
    ) -> (
        MatterArgs,
        jadpo_host_native::control::Control,
        std::sync::Arc<std::sync::Mutex<String>>,
    ) {
        use std::io::{BufRead as _, Write as _};
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("jadpo-mtr-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).expect("a folder");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).expect("private");
        let socket = folder.join("a.sock");
        let sent = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let heard = std::sync::Arc::clone(&sent);
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let control = jadpo_host_native::control::Control::answering(
            &socket,
            jadpo_host_native::matter::FOLDER_VARIABLE,
            std::sync::Arc::new(move |stream, _: &std::sync::atomic::AtomicBool| {
                let mut line = String::new();
                let _ = std::io::BufReader::new(&stream).read_line(&mut line);
                heard.lock().expect("heard").push_str(&line);
                let _ = (&stream).write_all(lines.as_bytes());
            }),
        )
        .expect("a socket");
        let args = MatterArgs {
            app: App {
                whose: Whose::Dev,
                socket,
                connection: "home".to_string(),
                setting: None,
            },
            doing: Doing::Pair { label: None },
            json: false,
            choice: ColorChoice::Never,
        };
        (args, control, sent)
    }

    #[cfg(unix)]
    const CODE: &str = "34970112332";

    #[cfg(unix)]
    #[test]
    fn a_pairing_that_fails_says_exactly_why() {
        let (args, _control, _) = answering(
            "fails",
            &[
                json!({"started": {"node_id": 7}}),
                json!({"step": "attesting"}),
                json!({"failed": {
                    "reason": "attestation",
                    "detail": "the intermediate certificate has expired",
                }}),
            ],
        );
        let env = Environment::empty().with_var("NO_COLOR", "1");
        let ran = pair_with(&args, CODE, &env);
        assert_eq!(ran.code, 1);
        assert!(
            ran.stderr
                .contains("the intermediate certificate has expired"),
            "{}",
            ran.stderr
        );
    }

    /// The network a step names is kept from the step that gives it to the
    /// line that says it was given, or that joining it failed.
    #[cfg(unix)]
    #[test]
    fn a_pairing_names_the_network_it_gave() {
        let joining = [
            json!({"started": {"node_id": 7}}),
            json!({"step": "finding"}),
            json!({"step": "reading", "bluetooth": true}),
            json!({"step": "joining", "bluetooth": true, "network": "thread"}),
        ];
        let env = Environment::empty().with_var("NO_COLOR", "1");
        let mut lines = joining.to_vec();
        lines.push(json!({"step": "completing", "bluetooth": true}));
        lines.push(json!({"paired": {"id": "4c1e77a0-0000-4000-8000-000000000001"}}));
        let (args, _control, _) = answering("thread", &lines);
        let ran = pair_with(&args, CODE, &env);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(
            ran.stderr.contains("Gave it the Thread network"),
            "{}",
            ran.stderr
        );

        let mut lines = joining.to_vec();
        lines.push(json!({"failed": {"reason": "refused", "detail": "it left"}}));
        let (args, _control, _) = answering("unjoined", &lines);
        let ran = pair_with(&args, CODE, &env);
        assert_eq!(ran.code, 1);
        assert!(
            ran.stderr.contains("Joining the Thread network: refused"),
            "{}",
            ran.stderr
        );
    }

    /// A device whose network the connection has no credentials for passed
    /// its attestation: joining is what failed.
    #[cfg(unix)]
    #[test]
    fn a_device_with_no_network_to_join_fails_at_joining() {
        let (args, _control, _) = answering(
            "no-network",
            &[
                json!({"started": {"node_id": 7}}),
                json!({"step": "attesting", "bluetooth": true}),
                json!({"step": "joining", "bluetooth": true, "network": "thread"}),
                json!({"failed": {"reason": "no_network", "detail": "it joins a Thread network"}}),
            ],
        );
        let args = MatterArgs { json: true, ..args };
        let ran = pair_with(&args, CODE, &Environment::empty().with_var("NO_COLOR", "1"));
        assert_eq!(ran.code, 1);
        for line in [
            "Verified its attestation",
            "Joining the Thread network: no_network",
        ] {
            assert!(ran.stderr.contains(line), "{line}: {}", ran.stderr);
        }
        assert!(!ran.stderr.contains("Gave it"), "{}", ran.stderr);
        let said: Value = serde_json::from_str(&ran.stdout).expect("JSON");
        assert_eq!(said["data"]["failed"]["step"], "joining", "{said}");
    }

    #[cfg(unix)]
    #[test]
    fn an_app_answering_all_it_takes_is_busy() {
        let (args, _control, _) = answering(
            "busy",
            &[json!({"refused": "busy", "message": "The app is answering others"})],
        );
        let ran = pair_with(&args, CODE, &Environment::empty());
        assert_eq!(ran.code, 1);
        assert!(ran.stderr.contains("is busy"), "{}", ran.stderr);
        assert!(
            ran.stderr.contains("again in a few seconds"),
            "{}",
            ran.stderr
        );
    }

    /// Another user of the machine may have made the folder first, and
    /// listen in it for a pairing code.
    #[cfg(unix)]
    #[test]
    fn a_code_never_goes_through_a_folder_others_can_change() {
        use std::os::unix::fs::PermissionsExt as _;
        let (args, _control, sent) = answering("open", &[json!({"started": {"node_id": 7}})]);
        let folder = args.app.socket.parent().expect("a folder");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o777)).expect("open");
        let ran = pair_with(&args, CODE, &Environment::empty());
        assert_eq!(ran.code, 1);
        assert!(ran.stderr.contains("isn't yours alone"), "{}", ran.stderr);
        assert_eq!(*sent.lock().expect("sent"), "");
    }

    #[test]
    fn an_age_is_in_its_largest_unit() {
        assert_eq!(age(0, 30_000), "now");
        assert_eq!(age(0, 5 * 60_000), "5 min");
        assert_eq!(age(0, 3 * 3_600_000), "3 h");
        assert_eq!(age(0, 12 * 86_400_000), "12 d");
    }

    #[test]
    fn a_finished_step_says_what_it_found() {
        assert_eq!(
            finished("finding", "3840", Way::default(), None).as_deref(),
            Some("Found the device on the network, discriminator 3840")
        );
        let wifi = Way {
            bluetooth: true,
            thread: false,
        };
        assert_eq!(
            finished("finding", "3840", wifi, None).as_deref(),
            Some("Found the device over Bluetooth, discriminator 3840")
        );
        assert_eq!(
            finished("issuing", "", wifi, Some(7)).as_deref(),
            Some("Issued its certificate, node 0x0000000000000007")
        );
        assert_eq!(
            finished("joining", "", wifi, None).as_deref(),
            Some("Gave it the Wi-Fi network")
        );
        let thread = Way {
            thread: true,
            ..wifi
        };
        assert_eq!(
            finished("joining", "", thread, None).as_deref(),
            Some("Gave it the Thread network")
        );
        assert_eq!(doing_words("joining", thread), "Joining the Thread network");
        assert_eq!(finished("opening", "", wifi, None), None);
    }
}
