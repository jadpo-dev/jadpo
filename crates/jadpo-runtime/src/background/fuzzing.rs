//! What the fuzz target `matter` (`fuzz/src/matter.rs`) drives of the
//! runtime: a device's values, kept and made an event of as its reports are
//! ([`super::reports`]), without a device or a store.

use jadpo_std::matter::Element;
use jadpo_std::matter::data as model;
use serde_json::{Map, Value as Json};

use crate::Executor;
use crate::background::{commands, reports};
use crate::fabric::Description;

/// The state `before` with a report's `attributes` over it: the state, the
/// places of the attributes that changed, and the names of those whose
/// value the specification doesn't allow.
pub fn merged(
    cluster: &'static model::Cluster,
    before: Map<String, Json>,
    attributes: &[(u32, Element)],
) -> (Map<String, Json>, Vec<usize>, Vec<&'static str>) {
    let merged = reports::merged(cluster, before, attributes);
    (merged.state, merged.changed, merged.refused)
}

/// The attributes a device's `cluster` starts with.
pub fn defaults(cluster: &'static model::Cluster) -> Vec<(u32, Element)> {
    cluster
        .attributes
        .iter()
        .filter_map(|attribute| {
            Some((attribute.id, commands::default_element(cluster, attribute)?))
        })
        .collect()
}

/// A value as a state keeps it, and back.
pub fn as_json(element: &Element) -> Json {
    reports::as_json(element)
}

pub fn from_json(kept: &Json) -> Option<Element> {
    reports::from_json(kept)
}

/// The payload of the event that the attributes at `changed` make with
/// `state`: `None` when nothing hears it, `Err` why it can't be one.
pub fn event(
    executor: &dyn Executor,
    cluster: &'static model::Cluster,
    state: &Map<String, Json>,
    changed: &[usize],
) -> Result<Option<String>, String> {
    reports::event(executor, cluster, state, changed)
}

/// Whether a device's `record` says other than it does, and the record as
/// it says.
pub fn differs(record: &Json, said: &Description) -> bool {
    reports::differs(record, said)
}

pub fn redescribed(record: &Json, said: &Description) -> Json {
    reports::redescribed(record, said)
}
