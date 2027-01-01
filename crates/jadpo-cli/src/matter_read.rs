//! `jadpo matter read <device> <endpoint> <cluster> [attribute]` (area 14,
//! "`jadpo matter`"): what a device holds of any cluster now, asked of the
//! device by the running app, as the device sends it.
//!
//! Designed against the CLI design language before it was built:
//!
//! - *Job.* Someone adding support for a device, or wondering why an app sees
//!   what it does, looks at what the device itself says, a maker's own
//!   clusters among them. Mode: read. It changes nothing.
//! - The table has a row for each attribute: its number, its name where Matter
//!   or Jadpo gives it one (`–` for a maker's own), and its value exactly as
//!   sent, a number still in the device's unit. The value comes last and is
//!   cut to the terminal; `--json` gives it whole.
//! - The footer names the device, the endpoint and the cluster. No hint: what
//!   to do next depends on what was read.

use jadpo_diag::{Decider, Diagnostic};
use jadpo_std_data::matter::{Cluster, model};
use jadpo_term::{Block, Cell, Fact, Outcome, Screen, Table};
use serde_json::{Value, json};

use crate::matter_devices::{answer, app, arguments, given_flags, short, unavailable};
use crate::run::{Call, Reply};

/// The attributes every cluster has, which Matter numbers alike in each.
const GLOBAL: [(u32, &str); 5] = [
    (0xFFF8, "generated_command_list"),
    (0xFFF9, "accepted_command_list"),
    (0xFFFB, "attribute_list"),
    (0xFFFC, "feature_map"),
    (0xFFFD, "cluster_revision"),
];

/// `jadpo matter read <device> <endpoint> <cluster> [attribute]`.
pub fn read(call: &Call) -> Reply {
    if let Some(given) = given_flags(call).find(|given| *given != "--deployable") {
        return Reply::failed(arguments(
            format!("`jadpo matter read` takes no `{given}`"),
            "It takes `--deployable`.".to_string(),
            format!("Run `jadpo matter read` without `{given}`"),
        ));
    }
    let (device, endpoint, cluster, attribute) = match call.arguments.get(1..) {
        Some([device, endpoint, cluster]) => (device, endpoint, cluster, None),
        Some([device, endpoint, cluster, attribute]) => {
            (device, endpoint, cluster, Some(attribute))
        }
        _ => {
            return Reply::failed(arguments(
                "`jadpo matter read` needs a device, an endpoint and a cluster".to_string(),
                "It reads one cluster of one endpoint, or one attribute of it named last."
                    .to_string(),
                "Run `jadpo matter devices show <device>` to see its endpoints and clusters"
                    .to_string(),
            ));
        }
    };
    let Some(endpoint) = number(endpoint).and_then(|number| u16::try_from(number).ok()) else {
        return Reply::failed(arguments(
            format!("`{endpoint}` isn't an endpoint's number"),
            "A device numbers its endpoints from 0, the device itself, to 65534.".to_string(),
            "Run `jadpo matter devices show <device>` to see its endpoints".to_string(),
        ));
    };
    let Some(id) = cluster_id(cluster) else {
        let names = model::CLUSTERS.iter().map(|cluster| cluster.snake);
        return Reply::failed(arguments(
            format!("`{cluster}` isn't a cluster Jadpo knows by name"),
            "A cluster is named as `Matter.Cluster` names it, or by its number, a maker's own among them.".to_string(),
            match jadpo_diag::nearest(cluster, names) {
                Some(near) => format!("Use `{near}`"),
                None => "Give its number, such as `0x0406`".to_string(),
            },
        ));
    };
    let known = model::CLUSTERS.iter().find(|known| known.id == id);
    let wanted = match attribute {
        None => None,
        Some(attribute) => match attribute_id(known, attribute) {
            Some(id) => Some(id),
            None => {
                return Reply::failed(arguments(
                    format!("`{attribute}` isn't an attribute Jadpo knows of that cluster"),
                    "An attribute is named as the cluster's `Attribute` type names it, or by its number.".to_string(),
                    "Leave it out to read every attribute the device has".to_string(),
                ));
            }
        },
    };
    let app = match app(call, "read") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let request = json!({"do": "read", "device": device, "endpoint": endpoint, "cluster": id});
    let mut read = match answer(&app, "read", &request) {
        Ok(mut answer) => answer["read"].take(),
        Err(problem) => return Reply::failed(*problem),
    };
    if let Some(attributes) = read["attributes"].as_array_mut() {
        attributes.retain(|given| wanted.is_none_or(|id| given["id"] == id));
        attributes.sort_by_key(|given| given["id"].as_u64());
        for given in attributes.iter_mut() {
            given["name"] = json!(name_of(known, &given["id"]));
        }
        if let Some(id) = wanted
            && attributes.is_empty()
        {
            return Reply::failed(unavailable(
                format!("The device has no attribute 0x{id:04X} there"),
                "It gave the cluster's other attributes, and not that one.".to_string(),
                "Leave the attribute out to see those it has".to_string(),
                Decider::Agent,
            ));
        }
    }
    let data = crate::telemetry::to_json(&read);
    Reply::screen(read_screen(&read), data)
}

/// A number as someone writes it: in decimal, or in hexadecimal after `0x`.
fn number(written: &str) -> Option<u32> {
    match written
        .strip_prefix("0x")
        .or_else(|| written.strip_prefix("0X"))
    {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => written.parse().ok(),
    }
}

fn cluster_id(written: &str) -> Option<u32> {
    number(written).or_else(|| {
        model::CLUSTERS
            .iter()
            .find(|cluster| cluster.snake == written)
            .map(|cluster| cluster.id)
    })
}

fn attribute_id(cluster: Option<&Cluster>, written: &str) -> Option<u32> {
    number(written)
        .or_else(|| Some(cluster?.attribute(written)?.id))
        .or_else(|| {
            GLOBAL
                .iter()
                .find(|(_, name)| *name == written)
                .map(|(id, _)| *id)
        })
}

/// What attribute `id` is called, when it has a name.
fn name_of(cluster: Option<&Cluster>, id: &Value) -> Option<&'static str> {
    let id = u32::try_from(id.as_u64()?).ok()?;
    GLOBAL
        .iter()
        .find(|(global, _)| *global == id)
        .map(|(_, name)| *name)
        .or_else(|| {
            let known = cluster?.attributes.iter().find(|known| known.id == id)?;
            Some(known.name)
        })
}

/// What was read, an attribute a row.
pub fn read_screen(read: &Value) -> Screen {
    let device = &read["device"];
    let cluster = read["cluster"].as_u64().unwrap_or_default();
    let attributes = read["attributes"].as_array().cloned().unwrap_or_default();
    let mut table = Table::new(["attribute", "name", "value"]).cut(2);
    for given in &attributes {
        table = table.row(vec![
            Cell::text(format!(
                "0x{:04X}",
                given["id"].as_u64().unwrap_or_default()
            )),
            Cell::text(given["name"].as_str().unwrap_or("–")),
            Cell::text(match &given["value"] {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            }),
        ]);
    }
    let known = model::CLUSTERS
        .iter()
        .find(|known| u64::from(known.id) == cluster);
    Screen::new().with(Block::Table(table)).with(Block::summary(
        Outcome::Success,
        device["label"]
            .as_str()
            .map_or_else(|| short(device), str::to_string),
        vec![
            Fact::plain(format!("endpoint {}", read["endpoint"])),
            Fact::plain(match known {
                Some(known) => format!("{} 0x{cluster:04X}", known.snake),
                None => format!("cluster 0x{cluster:04X}"),
            }),
            Fact::plain(crate::package::plural(
                attributes.len(),
                "attribute",
                "attributes",
            )),
        ],
    ))
}

/// Why the device `answer` names wasn't read.
pub(crate) fn not_read(code: &str, answer: &Value) -> Diagnostic {
    let device = &answer["device"];
    let id = short(device);
    let name = device["label"]
        .as_str()
        .map_or_else(|| id.clone(), str::to_string);
    match code {
        "read_refused" => unavailable(
            format!("{name} gave nothing of that cluster"),
            match answer["status"].as_u64() {
                Some(0x7F) => "It has no such endpoint.".to_string(),
                Some(0xC3) => "That endpoint has no such cluster.".to_string(),
                Some(0x7E) => "It says your app may not read it.".to_string(),
                status => format!(
                    "It answered with Matter's status 0x{:02X}.",
                    status.unwrap_or_default()
                ),
            },
            format!("Run `jadpo matter devices show {id}` to see its endpoints and clusters"),
            Decider::Agent,
        ),
        "not_paired" => unavailable(
            format!("{name} isn't paired"),
            "Only a device that has joined the fabric, and isn't being removed, can be read."
                .to_string(),
            "Run `jadpo matter devices` to see where it stands".to_string(),
            Decider::Agent,
        ),
        "revoked" => unavailable(
            format!("{name} is revoked, so it isn't read"),
            "One of its certificates was revoked since it paired, so your app sends it nothing."
                .to_string(),
            format!("Take it off your fabric with `jadpo matter remove {id}`"),
            Decider::Human,
        ),
        "simulated" => arguments(
            format!("{name} is a simulated device"),
            "`jadpo matter simulate` made it, so there is no device to ask.".to_string(),
            "Read a device you paired, from `jadpo matter devices`".to_string(),
        ),
        _ => unavailable(
            format!("{name} didn't answer"),
            "It was asked for 30 seconds. One on a battery sleeps, and answers only when it next wakes.".to_string(),
            format!("Run `jadpo matter devices show {id}` to see when it last answered, then read it again"),
            Decider::Human,
        ),
    }
}
