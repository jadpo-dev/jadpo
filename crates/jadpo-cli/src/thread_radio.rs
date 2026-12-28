//! `jadpo thread` on its own (area 14, "`jadpo thread`"; chunk MT15): the
//! running app's Thread radio, the network it is on and how many devices
//! are reached which way, or, for an app with no radio, the border routers
//! on this network.
//!
//! It asks the running app through the socket `jadpo matter` uses, which
//! only the app's own user can reach, and never the radio itself: a serial
//! device takes one program, so opening it would take the radio from the
//! app, or find it busy and call it broken. The border routers it looks for
//! itself, over mDNS, since the app keeps no list of them and this command
//! runs on the same machine (*assumption*).
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, run unattended, so its assumptions are marked):
//!
//! - *Job.* Someone, or their coding agent, has plugged a radio in, or has
//!   a device that doesn't answer, and wants to know whether the radio is
//!   in use, and if not what to do. Mode: operate. Looked at in passing and
//!   often, so it asks nothing and ends at once.
//! - *The one thing to look for* is the footer: `✓ thread up`, `● thread
//!   joining`, or `▲ radio refused`, `lost` or `stopped`. An alert and not a
//!   failure, exit code 0, as `jadpo matter devices` is with a device that
//!   doesn't answer: the command did what it was asked, and the app runs on
//!   (*assumption*).
//! - *The fields* are what a person compares with the radio in their hand
//!   and the network they meant: its device and firmware, the network's
//!   name, channel and PAN id, the role, the devices by the way they are
//!   reached. One that isn't known yet is left out, not dashed.
//! - *A radio that isn't in use* has two more, `reason` and `next`, in a
//!   diagnostic's words, since that is what they are. One that was in use
//!   keeps its firmware and network, so that it is plain which radio is
//!   meant.
//! - *A border router* says so in its role, once it is one: what is
//!   announced, and where, is on two lines of its own, `route` and `range`,
//!   to compare with what another machine on the network has. One that
//!   should be and isn't is an alert with `reason` and `next`, though the
//!   radio and its devices are well (*assumption*: what the app was told to
//!   do isn't done).
//! - *Which of its devices the home's network finds* is `published`, by
//!   number: what to compare when another app's hub or phone doesn't find
//!   one. Those another machine answers for, as a hub that has them now
//!   does, are counted beside. That none can be found is an alert too.
//! - *What passes between the two networks* is `passed`, `refused` and
//!   `nat64`, by number, for a device that is found and doesn't answer:
//!   nothing to devices says the other machine never found the way, some to
//!   them and none back that the device is silent, and what is refused why.
//!   So `passed` is there while nothing has, and `refused` only once
//!   something was. That nothing can pass is an alert too, and so is that
//!   it can't for every machine there.
//! - *Which way each device is reached* is told only while the radio is on
//!   its network or there is none: in between nobody knows.
//! - *Never shown:* the dataset, a key, or which devices they are, for
//!   which there is `jadpo matter devices`. Nor is the extended PAN id,
//!   though a range given to the home's network is made from it, as every
//!   border router makes one, and is no secret there.
//!
//! ```text
//! $ jadpo thread
//!   radio     /dev/ttyACM0
//!   firmware  OPENTHREAD/20261201; EFR32
//!   network   jadpo-4f1e · channel 15 · PAN 0x4f1e
//!   role      router
//!   devices   6 reached · 4 through the radio · 2 through a border router
//!
//! ✓ thread up  router · 6 devices
//! ```

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_matter::border_router::{self, BorderRouter};
use jadpo_term::{Block, Cell, Fact, Outcome, Screen, Table};
use serde_json::{Value, json};

use crate::matter_devices::{answer, app, given_flags};
use crate::package::plural;
use crate::run::{Call, Reply};

/// `jadpo thread`.
pub fn status(call: &Call) -> Reply {
    if let Some(given) = given_flags(call).find(|given| *given != "--deployable") {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_THREAD_ARGUMENTS,
                format!("`jadpo thread` takes no `{given}` on its own"),
            )
            .reason("On its own it shows the running app's radio and network, and takes `--deployable`.")
            .next_for(
                format!("Run `jadpo thread` without `{given}`, or `jadpo thread dataset fetch <setting>` with it"),
                Decider::Agent,
            ),
        );
    }
    let app = match app(call, "thread") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let answer = match answer(&app, "thread", &json!({"do": "thread"})) {
        Ok(answer) => answer,
        Err(problem) => return Reply::failed(*problem),
    };
    let thread = &answer["thread"];
    let routers = thread["radio"].is_null().then(|| {
        crate::run::say("Looking for border routers");
        border_router::networks()
    });
    Reply::screen(
        screen(thread, routers.as_ref()),
        crate::telemetry::to_json(&data(thread, routers.as_ref())),
    )
}

/// The border routers a search found, or why it couldn't.
type Searched = Result<Vec<BorderRouter>, String>;

/// What `--json` gives: the app's answer, and the border routers when it
/// has no radio.
pub fn data(thread: &Value, routers: Option<&Searched>) -> Value {
    let listed = routers.and_then(|found| found.as_ref().ok()).map(|found| {
        let one = |one: &BorderRouter| json!({"name": one.name, "network": one.network});
        found.iter().map(one).collect::<Vec<Value>>()
    });
    let mut data = thread.clone();
    if let Some(fields) = data.as_object_mut() {
        fields.insert("border_routers".into(), json!(listed));
        let failed = routers.and_then(|found| found.as_ref().err());
        fields.insert("search_failed".into(), json!(failed));
    }
    data
}

/// What it prints.
pub fn screen(thread: &Value, routers: Option<&Searched>) -> Screen {
    let connection = thread["connection"].as_str().unwrap_or_default();
    let devices = Devices::of(&thread["devices"]);
    match routers {
        None => with_radio(&thread["radio"], connection, &devices),
        Some(routers) => without_radio(routers, connection, &devices),
    }
}

/// How many of the app's devices on Thread answer, and which way.
struct Devices {
    reached: u64,
    unreachable: u64,
    /// Through the radio and through a border router, while that is known.
    ways: Option<(u64, u64)>,
}

impl Devices {
    fn of(counts: &Value) -> Devices {
        let count = |name: &str| counts[name].as_u64();
        Devices {
            reached: count("reached").unwrap_or_default(),
            unreachable: count("unreachable").unwrap_or_default(),
            ways: count("through_radio").zip(count("through_border_router")),
        }
    }

    fn all(&self) -> String {
        match self.reached + self.unreachable {
            0 => "no devices".to_string(),
            all => plural(
                usize::try_from(all).unwrap_or(usize::MAX),
                "device",
                "devices",
            ),
        }
    }

    /// `6 reached · 4 through the radio · 2 through a border router`.
    fn field(&self) -> String {
        if self.reached + self.unreachable == 0 {
            return "none on Thread yet".to_string();
        }
        let (radio, router) = self.ways.unwrap_or_default();
        let mut parts = vec![format!("{} reached", self.reached)];
        for (count, how) in [
            (radio, "through the radio"),
            (router, "through a border router"),
            (self.unreachable, "unreachable"),
        ] {
            if count > 0 {
                parts.push(format!("{count} {how}"));
            }
        }
        parts.join(" · ")
    }

    /// The footer's facts, and the hint when one doesn't answer.
    fn facts(&self) -> Vec<Fact> {
        let mut facts = vec![Fact::plain(self.all())];
        if self.unreachable > 0 {
            facts.push(Fact::plain(format!("{} unreachable", self.unreachable)));
        }
        facts
    }

    fn hint(&self) -> Option<Block> {
        (self.unreachable > 0)
            .then(|| Block::hint("jadpo matter devices", "says which don't answer"))
    }
}

fn with_radio(radio: &Value, connection: &str, devices: &Devices) -> Screen {
    let state = radio["state"].as_str().unwrap_or("stopped");
    let mut fields = Vec::new();
    let mut field = |label: &str, value: Option<String>| {
        if let Some(value) = value {
            fields.push((label.to_string(), value));
        }
    };
    let text = |name: &str| radio[name].as_str().map(str::to_string);
    field("radio", text("device"));
    field("firmware", text("firmware"));
    field("network", network(&radio["network"]));
    let joined = state == "joined";
    let router = &radio["border_router"];
    let routing = |name: &str| router[name].as_str().filter(|_| joined);
    let routes = routing("state") == Some("announcing");
    let role = text("role").map(|role| match routes {
        true => format!("{role} · border router"),
        false => role,
    });
    let interface = routing("interface").unwrap_or_default();
    field("role", role);
    if routing("state") == Some("another") {
        field("route", Some("by another border router".to_string()));
    } else if routes {
        field(
            "route",
            routing("route").map(|to| format!("{to} · announced on {interface}")),
        );
        field(
            "range",
            routing("range").map(|to| format!("{to} · given to {interface}")),
        );
    }
    let published = joined.then_some(&router["published"]);
    let unpublished = |name: &str| published.and_then(|all| all[name].as_str());
    if unpublished("reason").is_none() {
        field("published", published.and_then(|all| found(all, interface)));
    }
    let passing = joined.then_some(&router["passing"]);
    let unreached = |name: &str| passing.and_then(|all| all[name].as_str());
    if let Some(passing) = passing {
        field("passed", passed(passing));
        field("refused", refused(&passing["refused"]));
        field("nat64", nat64(passing));
    }
    let why = |name: &str| {
        let router = routing(name).or(unreached(name)).or(unpublished(name));
        text(name).or(router.map(str::to_string))
    };
    field("reason", why("reason"));
    field("next", why("next"));
    field("devices", Some(devices.field()));

    let facts = |first: Option<String>| -> Vec<Fact> {
        first
            .into_iter()
            .map(Fact::plain)
            .chain(devices.facts())
            .collect()
    };
    let on = || Some(connection.to_string());
    let (outcome, words, facts, hint) = match state {
        "joined" if routing("state") == Some("waiting") => (
            Outcome::Alert,
            "border router waiting".to_string(),
            facts(text("role")),
            None,
        ),
        "joined" if unreached("reason").is_some() => (
            Outcome::Alert,
            match passing.is_some_and(|all| all["open"] == true) {
                true => "not every machine reached",
                false => "nothing passed on",
            }
            .to_string(),
            facts(text("role")),
            None,
        ),
        "joined" if unpublished("reason").is_some() => (
            Outcome::Alert,
            "devices not published".to_string(),
            facts(text("role")),
            None,
        ),
        "joined" if devices.unreachable > 0 => (
            Outcome::Alert,
            "thread up".to_string(),
            facts(text("role")),
            devices.hint(),
        ),
        "joined" => (
            Outcome::Success,
            "thread up".to_string(),
            facts(text("role")),
            (devices.reached == 0).then(|| Block::hint("jadpo matter pair", "pairs a device")),
        ),
        "opening" | "joining" => (
            Outcome::Running,
            match state {
                "opening" => "radio opening",
                _ => "thread joining",
            }
            .to_string(),
            facts(on()),
            Some(Block::hint(
                "jadpo thread",
                "shows the network once it is on it",
            )),
        ),
        _ => (Outcome::Alert, format!("radio {state}"), facts(on()), None),
    };
    let screen = Screen::new()
        .with(Block::Fields(fields))
        .with(Block::summary(outcome, words, facts));
    match hint {
        Some(hint) => screen.with(hint),
        None => screen,
    }
}

/// `4 devices on eth0 · 1 by another machine`: how many of the Thread
/// network's devices are found on the home's, if any is.
fn found(published: &Value, interface: &str) -> Option<String> {
    let count = |name: &str| published[name].as_u64().unwrap_or_default();
    let (devices, elsewhere) = (count("devices"), count("elsewhere"));
    if devices + elsewhere == 0 {
        return None;
    }
    let many = usize::try_from(devices).unwrap_or(usize::MAX);
    let mut said = plural(many, "device", "devices");
    if !interface.is_empty() {
        said = format!("{said} on {interface}");
    }
    if elsewhere > 0 {
        said = format!("{said} · {elsewhere} by another machine");
    }
    Some(said)
}

/// `214 to devices · 198 from them`: the packets passed on, while any may.
fn passed(passing: &Value) -> Option<String> {
    let count = |name: &str| passing[name].as_u64().unwrap_or_default();
    (passing["open"] == true).then(|| {
        format!(
            "{} to devices · {} from them",
            count("to_devices"),
            count("from_devices")
        )
    })
}

/// `3 to or from elsewhere · 12 not Matter's`: those that weren't, by why.
fn refused(refused: &Value) -> Option<String> {
    let parts = [
        ("elsewhere", "to or from elsewhere"),
        ("not_matter", "not Matter's"),
        ("here", "to this machine"),
        ("too_many", "too many at once"),
        ("broken", "broken"),
    ];
    let part = |(name, why): (&str, &str)| {
        let count = refused[name].as_u64().filter(|count| *count > 0)?;
        Some(format!("{count} {why}"))
    };
    let said: Vec<String> = parts.into_iter().filter_map(part).collect();
    (!said.is_empty()).then(|| said.join(" · "))
}

/// `fd12:3456:789a:64::/96 · 2 sessions`: where devices reach the hosts that
/// have no IPv6.
fn nat64(passing: &Value) -> Option<String> {
    if passing["nat64_elsewhere"] == true {
        return Some("by another border router".to_string());
    }
    let nat64 = &passing["nat64"];
    let sessions = nat64["sessions"].as_u64().unwrap_or_default();
    let sessions = usize::try_from(sessions).unwrap_or(usize::MAX);
    let range = nat64["range"].as_str()?;
    let sessions = plural(sessions, "session", "sessions");
    Some(format!("{range} · {sessions}"))
}

/// `jadpo-4f1e · channel 15 · PAN 0x4f1e`, without the name when nothing
/// of it can be shown.
fn network(network: &Value) -> Option<String> {
    let (channel, pan_id) = network["channel"]
        .as_u64()
        .zip(network["pan_id"].as_u64())?;
    let known = format!("channel {channel} · PAN 0x{pan_id:04x}");
    Some(match network["name"].as_str() {
        Some(name) => format!("{name} · {known}"),
        None => known,
    })
}

fn without_radio(routers: &Searched, connection: &str, devices: &Devices) -> Screen {
    let mut screen = Screen::new();
    let facts = || {
        let mut facts = vec![Fact::plain(format!("{connection} has no radio"))];
        facts.extend(devices.facts());
        facts
    };
    let (outcome, words) = match routers {
        Err(why) => {
            screen.push(Block::Alerts(vec![why.clone()]));
            (Outcome::Alert, "border routers not looked for".to_string())
        }
        // Its devices are behind one that should be there.
        Ok(found) if found.is_empty() => (
            match devices.reached + devices.unreachable {
                0 => Outcome::Success,
                _ => Outcome::Alert,
            },
            "No border routers".to_string(),
        ),
        Ok(found) => {
            let mut table = Table::new(["border router", "network"]);
            for one in found {
                table = table.row(vec![
                    Cell::text(one.name.as_str()),
                    Cell::text(one.network.as_deref().unwrap_or("–")),
                ]);
            }
            screen.push(Block::Table(table));
            (
                match devices.unreachable {
                    0 => Outcome::Success,
                    _ => Outcome::Alert,
                },
                plural(found.len(), "border router", "border routers"),
            )
        }
    };
    screen.push(Block::summary(outcome, words, facts()));
    match devices.hint() {
        Some(hint) => screen.with(hint),
        None => screen,
    }
}
