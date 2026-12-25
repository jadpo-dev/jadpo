//! `jadpo help Matter.<Type>`: a page for each Matter type (area 19, "Matter
//! types"; chunk MT4). The types are the built-in `Matter` package's
//! generated source, so each page is read from it, with what the data model
//! adds: each value's number, what a device sends a unit in, and the
//! specification's defaults.

use jadpo_std_data::matter::{self, Cluster, DataKind, Value, Written};
use jadpo_term::{Block, Json, Row, Screen};

use crate::run::Reply;

/// One declaration of the generated source.
struct Declared {
    /// Its name in code: `Matter.Thermostat.SystemMode`.
    name: String,
    cluster: Option<&'static Cluster>,
    base: String,
    doc: String,
    /// Each field or variant, with its type (none for a variant) and doc.
    members: Vec<Member>,
}

struct Member {
    name: String,
    ty: Option<String>,
    doc: String,
}

/// Every declaration of the built-in `Matter` package.
fn declared() -> Vec<Declared> {
    let mut out = Vec::new();
    for (path, source) in matter::model::SOURCES {
        let cluster = path
            .split_once('/')
            .and_then(|(folder, _)| matter::model::CLUSTERS.iter().find(|c| c.snake == folder));
        let mut doc: Vec<&str> = Vec::new();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            if let Some(text) = line.strip_prefix("/// ") {
                doc.push(text);
                continue;
            }
            let Some(rest) = line.strip_prefix("public type ") else {
                doc.clear();
                continue;
            };
            let (name, base) = rest.split_once(" = ").unwrap_or((rest, ""));
            let base = base.trim_end_matches(" {}").trim_end_matches(" {");
            let mut members = Vec::new();
            let mut member_doc: Vec<&str> = Vec::new();
            if !rest.ends_with("{}") {
                for body in lines.by_ref() {
                    if body == "}" {
                        break;
                    }
                    let Some(inner) = body.strip_prefix("    ") else {
                        continue;
                    };
                    if inner.starts_with(' ') || inner == "}" {
                        continue;
                    }
                    if let Some(text) = inner.strip_prefix("/// ") {
                        member_doc.push(text);
                        continue;
                    }
                    let (member, ty) = match inner.split_once(": ") {
                        Some((member, ty)) => {
                            let ty = ty.trim_end_matches(" {").trim_end_matches('{');
                            (member, (!ty.is_empty()).then(|| ty.to_string()))
                        }
                        None => (inner.trim_end_matches(": {"), None),
                    };
                    members.push(Member {
                        name: member.trim_end_matches(':').to_string(),
                        ty,
                        doc: std::mem::take(&mut member_doc).join(" "),
                    });
                }
            }
            let name = match cluster {
                Some(cluster) => format!("Matter.{}.{name}", cluster.name),
                None => format!("Matter.{name}"),
            };
            out.push(Declared {
                name,
                cluster,
                base: base.to_string(),
                doc: std::mem::take(&mut doc).join(" "),
                members,
            });
        }
    }
    out
}

/// The Matter type a word names, `Matter.Thermostat.SystemMode`, in any
/// case.
pub fn find(word: &str) -> Option<String> {
    if !word.to_ascii_lowercase().starts_with("matter.") {
        return None;
    }
    declared()
        .into_iter()
        .find(|declared| declared.name.eq_ignore_ascii_case(word))
        .map(|declared| declared.name)
}

/// What the data model says of a field of a cluster's type: what a device
/// sends its unit in, its default, and whether 1.6 deprecated it.
fn model_notes(declared: &Declared, member: &str) -> Vec<String> {
    let Some(cluster) = declared.cluster else {
        return Vec::new();
    };
    let own = declared.name.rsplit('.').next().unwrap_or_default();
    let mut notes = Vec::new();
    let value = if own == "State" {
        cluster.attribute(member).map(|attribute| {
            if let Some(written) = cluster.default_of(attribute) {
                notes.push(format!("default {}", shown(&written)));
            }
            if attribute.deprecated {
                notes.push(format!("deprecated in Matter {}", matter::MATTER_VERSION));
            }
            &attribute.value
        })
    } else {
        cluster
            .command(own)
            .map(|command| command.fields)
            .or_else(|| match cluster.data_type(own).map(|data| &data.kind) {
                Some(DataKind::Struct { fields }) => Some(*fields),
                _ => None,
            })
            .and_then(|fields| fields.iter().find(|field| field.name == member))
            .map(|field| &field.value)
    };
    if let Some(sent) = value.and_then(sent_as) {
        notes.insert(0, sent);
    }
    notes
}

/// How a device sends a value, with its limits: `sent in hundredths of a
/// degree Celsius, -27315 to 32767`.
fn sent_as(value: &Value) -> Option<String> {
    match value {
        Value::Unit { unit, min, max } => Some(format!("sent in {}, {min} to {max}", unit.words())),
        Value::Int { min, max } => Some(format!("{min} to {max}")),
        Value::Named { of, .. } | Value::List(of) => sent_as(of),
        _ => None,
    }
}

fn shown(written: &Written) -> String {
    match written {
        Written::None => "none".to_string(),
        Written::Bool(value) => value.to_string(),
        Written::Number(value) => value.to_string(),
        Written::Quantity(text) | Written::Duration(text) | Written::Percentage(text) => {
            text.clone()
        }
        Written::Variant { of, variant } => format!("{of}.{variant}"),
        Written::Empty => "[]".to_string(),
    }
}

/// Each named value of one of a cluster's enums or bitmaps, with its
/// number on the wire.
fn numbers(declared: &Declared) -> Vec<(String, String)> {
    let Some(cluster) = declared.cluster else {
        return Vec::new();
    };
    let own = declared.name.rsplit('.').next().unwrap_or_default();
    match cluster.data_type(own).map(|data| &data.kind) {
        Some(DataKind::Enum { values, null }) => {
            let mut out: Vec<(String, String)> = values
                .iter()
                .map(|(number, name)| ((*name).to_string(), format!("{number:#04x}")))
                .collect();
            if let Some(null) = null {
                out.push(((*null).to_string(), "null".to_string()));
            }
            out
        }
        Some(DataKind::Bitmap { bits }) => bits
            .iter()
            .map(|(bit, name)| ((*name).to_string(), format!("{bit:#x}")))
            .collect(),
        _ => Vec::new(),
    }
}

/// `jadpo help Matter.<Type>`: its page. With `--json`, the same as data.
pub fn help(name: &str) -> Reply {
    let all = declared();
    let Some(declared) = all.iter().find(|declared| declared.name == name) else {
        return Reply::failed(crate::run::unknown_topic(name));
    };
    let mut facts = vec![format!("Matter {}", matter::MATTER_VERSION)];
    if let Some(cluster) = declared.cluster {
        facts.push(format!(
            "{} cluster {:#06x}, revision {}",
            cluster.name, cluster.id, cluster.revision
        ));
    }
    let mut screen = Screen::new().with(Block::header(name, facts).with_text(declared.doc.clone()));
    let is_enum = declared.base == "Enum";
    let wire = numbers(declared);
    let rows: Vec<Row> = declared
        .members
        .iter()
        .map(|member| {
            let mut parts = Vec::new();
            if let Some(ty) = &member.ty {
                parts.push(format!("`{ty}`"));
            }
            if let Some((_, number)) = wire.iter().find(|(variant, _)| *variant == member.name) {
                parts.push(number.clone());
            }
            if member.name == "other" && is_enum {
                parts.push(format!(
                    "a value Matter {} doesn't name, kept as its number",
                    matter::MATTER_VERSION
                ));
            }
            parts.extend(model_notes(declared, &member.name));
            Row::new(member.name.clone(), parts.join(" · "))
        })
        .collect();
    let heading = match declared.base.as_str() {
        "Enum" if declared.members.is_empty() => None,
        "Enum" => Some(format!("Values ({})", rows.len())),
        "Object" | "Event" => Some(format!("Fields ({})", rows.len())),
        _ => None,
    };
    match heading {
        Some(heading) => screen.push(Block::list(heading, rows)),
        None => screen.push(Block::section(
            "Shape",
            vec![format!("{} {}", name, declared.base)],
        )),
    }
    let state = declared
        .cluster
        .map(|cluster| format!("Matter.{}.State", cluster.name))
        .filter(|state| state != name);
    if let Some(state) = &state {
        screen.push(Block::hint(
            format!("jadpo help {state}"),
            "shows the cluster's attributes",
        ));
    }
    let data = Json::object([
        ("name", Json::from(name)),
        ("matter", Json::from(matter::MATTER_VERSION)),
        (
            "cluster",
            declared
                .cluster
                .map_or(Json::Null, |cluster| Json::from(cluster.name)),
        ),
        ("base", Json::from(declared.base.as_str())),
        ("meaning", Json::from(declared.doc.as_str())),
        (
            "members",
            Json::array(declared.members.iter().map(|member| {
                Json::object([
                    ("name", Json::from(member.name.as_str())),
                    (
                        "type",
                        member
                            .ty
                            .as_deref()
                            .map_or(Json::Null, Json::from),
                    ),
                    ("meaning", Json::from(member.doc.as_str())),
                    (
                        "notes",
                        Json::array(
                            model_notes(declared, &member.name)
                                .into_iter()
                                .map(Json::from),
                        ),
                    ),
                ])
            })),
        ),
    ]);
    Reply::screen(screen, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_matter_type_has_a_page() {
        let all = declared();
        assert!(all.len() > 100, "{} types", all.len());
        for declared in &all {
            assert_eq!(find(&declared.name).as_deref(), Some(declared.name.as_str()));
            assert!(!declared.doc.is_empty(), "{} has no meaning", declared.name);
        }
        assert_eq!(
            find("matter.thermostat.systemmode").as_deref(),
            Some("Matter.Thermostat.SystemMode")
        );
        assert_eq!(find("Thermostat"), None);
    }

    #[test]
    fn a_state_page_gives_units_and_defaults() {
        let all = declared();
        let state = all
            .iter()
            .find(|declared| declared.name == "Matter.Thermostat.State")
            .expect("the thermostat's state");
        assert_eq!(
            model_notes(state, "abs_min_heat_setpoint_limit"),
            [
                "sent in hundredths of a degree Celsius, -27315 to 32767",
                "default 7degC"
            ]
        );
        assert!(
            model_notes(state, "pi_heating_demand")
                .contains(&"deprecated in Matter 1.6".to_string())
        );
        let mode = all
            .iter()
            .find(|declared| declared.name == "Matter.Thermostat.SystemMode")
            .expect("the system mode");
        assert!(numbers(mode).contains(&("heat".to_string(), "0x04".to_string())));
    }
}
