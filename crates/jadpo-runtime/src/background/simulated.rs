//! `jadpo dev`'s simulated devices (area 11, "Matter in development and
//! tests"; chunk MT5): a device `jadpo matter simulate` added to the
//! development fabric, answering its calls as its clusters say, for
//! working without hardware. Each endpoint's clusters start as a device of
//! that type does, each attribute at the specification's default, and
//! keep what was written to them and what their commands change, in this
//! process: a write sets its attribute, a read gives every attribute, and
//! the commands below change the attributes they name. Any other command
//! is done and changes nothing. A restart starts them afresh. What each
//! now is it reports as a device on the network does
//! ([`super::reports::simulated`], chunk MT6).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use jadpo_std::matter::data as model;
use jadpo_std::matter::{Answered, Ask, Element};

/// Each simulated endpoint's cluster, by fabric, node, endpoint and
/// cluster id: the attributes changed from its start.
type Kept = HashMap<(String, i64, u16, u32), BTreeMap<u32, Element>>;

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// How the simulated device `node` on `fabric` answers `ask`.
pub(crate) fn answer(fabric: &str, node: i64, ask: &Ask) -> Answered {
    let (endpoint, cluster) = match ask {
        Ask::Invoke {
            endpoint, cluster, ..
        }
        | Ask::Write {
            endpoint, cluster, ..
        }
        | Ask::Read { endpoint, cluster } => (*endpoint, *cluster),
    };
    let Some(model) = model::model::CLUSTERS
        .iter()
        .find(|known| known.id == cluster)
    else {
        // Status 0xC3, unsupported cluster.
        return Answered::Status(0xC3);
    };
    let Ok(mut kept) = kept().lock() else {
        return Answered::Unreachable;
    };
    let state = kept
        .entry((fabric.to_string(), node, endpoint, cluster))
        .or_default();
    match ask {
        Ask::Read { .. } => Answered::Attributes(
            state
                .iter()
                .map(|(id, element)| (*id, element.clone()))
                .collect(),
        ),
        Ask::Write {
            attribute, value, ..
        } => {
            state.insert(*attribute, value.clone());
            Answered::Done
        }
        Ask::Invoke {
            command, fields, ..
        } => {
            if let Some(command) = model.commands.iter().find(|known| known.id == *command) {
                acted(model, command.snake, fields, state);
            }
            Answered::Done
        }
    }
}

/// Every attribute the simulated device `node`'s cluster on `endpoint` has,
/// as it now is: what was changed over what each starts with. An optional
/// one with no start isn't one it has until something sets it.
pub(crate) fn attributes(
    fabric: &str,
    node: i64,
    endpoint: u16,
    cluster: u32,
) -> Vec<(u32, Element)> {
    let Some(model) = model::model::CLUSTERS
        .iter()
        .find(|known| known.id == cluster)
    else {
        return Vec::new();
    };
    let changed = kept()
        .lock()
        .ok()
        .and_then(|kept| {
            kept.get(&(fabric.to_string(), node, endpoint, cluster))
                .cloned()
        })
        .unwrap_or_default();
    model
        .attributes
        .iter()
        .filter_map(|attribute| {
            let now = match changed.get(&attribute.id) {
                Some(element) => element.clone(),
                None => crate::commands::default_element(model, attribute)?,
            };
            Some((attribute.id, now))
        })
        .collect()
}

/// What `command` changes of `state`.
fn acted(
    cluster: &model::Cluster,
    command: &str,
    fields: &[(u8, Element)],
    state: &mut BTreeMap<u32, Element>,
) {
    let field = |name: &str| {
        let command = cluster
            .commands
            .iter()
            .find(|known| known.snake == command)?;
        let id = command.fields.iter().find(|known| known.name == name)?.id;
        fields
            .iter()
            .find(|(tag, _)| u32::from(*tag) == id)
            .map(|(_, element)| element.clone())
    };
    let id_of = |attribute: &str| {
        cluster
            .attributes
            .iter()
            .find(|known| known.name == attribute)
            .map(|known| known.id)
    };
    let was_on = id_of("on_off")
        .and_then(|id| state.get(&id))
        .is_some_and(|element| matches!(element, Element::Bool(true)));
    let mut set = |attribute: &str, element: Element| {
        if let Some(id) = id_of(attribute) {
            state.insert(id, element);
        }
    };
    match (cluster.snake, command) {
        ("on_off", "on") => set("on_off", Element::Bool(true)),
        ("on_off", "off") => set("on_off", Element::Bool(false)),
        ("on_off", "toggle") => set("on_off", Element::Bool(!was_on)),
        ("level_control", "move_to_level" | "move_to_level_with_on_off") => {
            if let Some(level) = field("level") {
                set("current_level", level);
            }
        }
        ("thermostat", "set_active_preset_request") => {
            if let Some(handle) = field("preset_handle") {
                set("active_preset_handle", handle);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulated_plug_keeps_what_it_was_told() {
        let on_off = model::model::CLUSTERS
            .iter()
            .find(|cluster| cluster.snake == "on_off")
            .expect("on_off");
        let invoke = |snake: &str| Ask::Invoke {
            endpoint: 1,
            cluster: on_off.id,
            command: on_off
                .commands
                .iter()
                .find(|command| command.snake == snake)
                .expect("a command")
                .id,
            fields: Vec::new(),
        };
        let read = Ask::Read {
            endpoint: 1,
            cluster: on_off.id,
        };
        let fabric = "simulated-test";
        assert_eq!(answer(fabric, 7, &read), Answered::Attributes(Vec::new()));
        assert_eq!(answer(fabric, 7, &invoke("toggle")), Answered::Done);
        assert_eq!(
            answer(fabric, 7, &read),
            Answered::Attributes(vec![(0, Element::Bool(true))])
        );
        assert_eq!(answer(fabric, 7, &invoke("off")), Answered::Done);
        assert_eq!(
            answer(fabric, 7, &read),
            Answered::Attributes(vec![(0, Element::Bool(false))])
        );
    }

    #[test]
    fn a_simulated_plug_reports_its_start_and_then_what_changed() {
        let fabric = "simulated-report-test";
        let on_off = |attributes: Vec<(u32, Element)>| {
            attributes
                .into_iter()
                .find(|(id, _)| *id == 0)
                .map(|(_, element)| element)
        };
        assert_eq!(
            on_off(attributes(fabric, 7, 1, 0x0006)),
            Some(Element::Bool(false))
        );
        let on = Ask::Invoke {
            endpoint: 1,
            cluster: 0x0006,
            command: 1,
            fields: Vec::new(),
        };
        assert_eq!(answer(fabric, 7, &on), Answered::Done);
        assert_eq!(
            on_off(attributes(fabric, 7, 1, 0x0006)),
            Some(Element::Bool(true))
        );
        // Another endpoint of the same device is its own.
        assert_eq!(
            on_off(attributes(fabric, 7, 2, 0x0006)),
            Some(Element::Bool(false))
        );
    }
}
