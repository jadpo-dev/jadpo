//! A Matter connection's entry in `receiving:` (area 11, "What devices
//! report"; chunk MT6): `events:`, the reports and device events the app
//! takes, and how often a device reports, `min_interval:` and
//! `max_interval:`.
//!
//! Each event is one of the connection's own: `Matter.<Cluster>.Changed`,
//! whose cluster Jadpo subscribes to on every endpoint that has it, or one
//! of the six device events. Any other is `receiving.invalid`, and so are
//! a key the entry doesn't have and an interval that isn't a duration
//! written out, is longer than an hour, or is a longest shorter than the
//! least.

use jadpo_diag::{Span, nearest};
use jadpo_graph::Key;
use jadpo_syntax::ast;

use super::Reader;
use crate::tree::{self, name_text};
use crate::types::Const;

/// What a Matter connection's entry holds.
pub const MATTER_KEYS: [&str; 3] = ["events", "min_interval", "max_interval"];

/// What happens to devices, in the order the page lists them.
pub const DEVICE_EVENTS: [&str; 6] = [
    jadpo_std::matter::DEVICE_ADDED,
    jadpo_std::matter::PAIRING_FAILED,
    jadpo_std::matter::DEVICE_CHANGED,
    jadpo_std::matter::DEVICE_REMOVED,
    jadpo_std::matter::REACHABILITY_CHANGED,
    jadpo_std::matter::POSITIONS_CHANGED,
];

const REASON: &str = "A Matter connection's entry in `receiving:` gives `events:`, the connection's own events the app takes: `Matter.<Cluster>.Changed` for each cluster whose reports it wants, which Jadpo subscribes to on every device that has it, and the device events, `Matter.DeviceAdded`, `Matter.PairingFailed`, `Matter.DeviceChanged`, `Matter.DeviceRemoved`, `Matter.ReachabilityChanged` and `Matter.PositionsChanged`. `min_interval:`, 1 second without it, is the least time between a device's reports, and `max_interval:`, 1 minute without it, the longest it goes without one: each a duration written out, at most an hour, the longest no shorter than the least.";

/// A Matter connection's entry, read and checked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MatterReceivingModel {
    pub connection: String,
    /// The device events it lists, by name, as [`DEVICE_EVENTS`] names
    /// them.
    pub device_events: Vec<(String, Key)>,
    /// The cluster reports it lists, by the cluster's id, in the ids'
    /// order.
    pub reports: Vec<(u32, Key)>,
    pub min_interval_ms: u64,
    pub max_interval_ms: u64,
}

/// The id of the cluster whose report `event` is, by its full name,
/// `Matter.OnOff.Changed`.
fn cluster_of(event: &str) -> Option<u32> {
    let name = event.strip_prefix("Matter.")?.strip_suffix(".Changed")?;
    jadpo_std::matter::model::CLUSTERS
        .iter()
        .find(|cluster| cluster.name == name)
        .map(|cluster| cluster.id)
}

impl Reader<'_, '_> {
    /// `<connection>: { events: [...] min_interval: max_interval: }`.
    pub(super) fn matter(
        &mut self,
        name: &str,
        span: Span,
        entry: &ast::Member,
    ) -> Option<MatterReceivingModel> {
        self.reason = REASON;
        let Some(block) = entry.block() else {
            self.invalid(
                self.span(entry),
                format!("`{name}` in `receiving:` isn't a block"),
                "not a block",
                "Write `<connection>: { events: [Matter.<Cluster>.Changed] }`",
            );
            return None;
        };
        let mut ok = true;
        let mut events = None;
        let mut min = None;
        let mut max = None;
        for (key, member) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            match written.as_str() {
                "events" => events = Some(self.events(&member, true)),
                "min_interval" | "max_interval" => {
                    let least = written == "min_interval";
                    match self.interval(&written, least, &member) {
                        Some(given) if least => min = Some(given),
                        Some(given) => max = Some((given, self.span(&member))),
                        None => ok = false,
                    }
                }
                other => {
                    ok = false;
                    let near = nearest(other, MATTER_KEYS.iter().copied());
                    self.invalid(
                        self.span(&key),
                        format!("A Matter connection in `receiving:` has no key `{other}:`"),
                        "not one of its keys",
                        &match near {
                            Some(near) => format!("Use `{near}:` instead of `{other}:`"),
                            None => format!("Remove `{other}:`"),
                        },
                    );
                }
            }
        }
        let min = min.unwrap_or(jadpo_std::matter::MIN_INTERVAL_MS);
        // A least longer than a minute takes the longest with it.
        let (max, max_at) = match max {
            Some((given, at)) => (given, Some(at)),
            None => (jadpo_std::matter::MAX_INTERVAL_MS.max(min), None),
        };
        if let Some(at) = max_at.filter(|_| max < min) {
            ok = false;
            self.invalid(
                at,
                "`max_interval:` is shorter than `min_interval:`".to_string(),
                "shorter than the least",
                "Write a `max_interval:` at least as long as `min_interval:`",
            );
        }
        let Some(events) = events else {
            self.invalid(
                span,
                format!("`{name}` doesn't list the events the app takes from it"),
                "no `events:`",
                "Add `events:` with `Matter.<Cluster>.Changed` for each cluster whose reports the app takes, and the device events it subscribes to",
            );
            return None;
        };
        let mut out = MatterReceivingModel {
            connection: name.to_string(),
            device_events: Vec::new(),
            reports: Vec::new(),
            min_interval_ms: min,
            max_interval_ms: max,
        };
        for (event, at) in events? {
            let known = event.key.written().to_string();
            if let Some(cluster) = cluster_of(&known) {
                out.reports.push((cluster, event.key));
            } else if DEVICE_EVENTS.contains(&known.as_str()) {
                out.device_events.push((known, event.key));
            } else {
                ok = false;
                let next = if known == jadpo_std::matter::COMMAND_RECORDED {
                    "Remove it: a subscriber to `Matter.CommandRecorded` hears each entry of the command log without `receiving:`"
                } else {
                    "List `Matter.<Cluster>.Changed` for a cluster whose reports the app takes, or a device event, such as `Matter.DeviceAdded`"
                };
                self.invalid(
                    at,
                    format!(
                        "`{}` isn't an event a Matter connection receives",
                        event.name
                    ),
                    "not one of its events",
                    next,
                );
            }
        }
        out.reports.sort_by_key(|(cluster, _)| *cluster);
        ok.then_some(out)
    }

    /// `min_interval:` or `max_interval:`, a duration written out, at most
    /// an hour; the longest is more than nothing.
    fn interval(&mut self, key: &str, least: bool, member: &ast::Member) -> Option<u64> {
        let given = match member.value().as_ref().map(Const::from_expr) {
            Some(Const::Duration(text)) => jadpo_std::Dur::parse(&text)
                .and_then(|dur| u64::try_from(dur.millis).ok())
                .filter(|millis| least || *millis > 0),
            _ => None,
        };
        let at = member
            .value()
            .map_or_else(|| self.span(member), |value| self.span(&value));
        let example = if least { "10s" } else { "5m" };
        match given {
            Some(millis) if millis <= jadpo_std::matter::INTERVAL_MAX_MS => Some(millis),
            Some(_) => {
                self.invalid(
                    at,
                    format!("`{key}:` is longer than an hour"),
                    "longer than an hour",
                    &format!("Write a `{key}:` of at most `1h`, such as `{key}: {example}`"),
                );
                None
            }
            None => {
                self.invalid(
                    at,
                    format!("`{key}:` isn't a duration written out"),
                    "not a duration",
                    &format!("Write a duration, such as `{key}: {example}`"),
                );
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_clusters_report_is_named_for_it() {
        assert_eq!(super::cluster_of("Matter.OnOff.Changed"), Some(0x0006));
        assert_eq!(
            super::cluster_of("Matter.TemperatureMeasurement.Changed"),
            Some(0x0402)
        );
        assert_eq!(super::cluster_of("Matter.DeviceChanged"), None);
        assert_eq!(super::cluster_of("Matter.Dimmer.Changed"), None);
    }
}
