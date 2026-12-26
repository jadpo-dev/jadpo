//! What an MQTT connection's topics give its events (area 11, "The MQTT
//! driver"; chunk WS5), read from the graph: for each field a topic's
//! level or a bare payload gives, the member the event's data spells it as
//! and whether its contract sends it as text, so a level or payload is
//! given as it is rather than read as JSON.

use jadpo_check::routes::wire::{Shape, Wire, field_type, scalar_schema};
use jadpo_db::{Db, Project};
use jadpo_graph::{Detail, FieldCoding, Key, Node};
use jadpo_std::mqtt::GivenField;

/// The built-in encodings that send a value as text (area 11, "The
/// built-in encodings").
const TEXT_ENCODINGS: [&str; 7] = [
    "iso_8601",
    "day_month_year",
    "hours_minutes",
    "text",
    "comma_separated",
    "base64",
    "json_text",
];

/// Whether `field`'s contract sends it as text: a `Text` or anything else
/// JSON writes as a string, an enum, or a field whose `wire:` is text.
fn sent_as_text(wire: &Wire<'_>, field: &Node) -> bool {
    if let Detail::Field {
        coding: Some(coding),
        ..
    } = &field.detail
    {
        return match coding {
            FieldCoding::Encoding { name, .. } => TEXT_ENCODINGS.contains(&name.as_str()),
            FieldCoding::Functions { wire: ty, .. } => shaped_as_text(wire, ty),
            _ => false,
        };
    }
    shaped_as_text(wire, &field_type(field))
}

fn shaped_as_text(wire: &Wire<'_>, ty: &jadpo_graph::TypeRef) -> bool {
    match wire.shape(ty) {
        Shape::Enum(_) | Shape::StdEnum(_) => true,
        Shape::Scalar(builtin, rules) => {
            scalar_schema(builtin, &rules)
                .get("type")
                .and_then(|kind| kind.as_str())
                == Some("string")
        }
        _ => false,
    }
}

/// Each of `names`, a field of the event `event`, with the member its data
/// spells it as and whether it is sent as text.
pub(crate) fn given(
    db: &dyn Db,
    project: Project,
    event: &Key,
    names: &[String],
) -> Vec<GivenField> {
    let graph = jadpo_check::graph::graph(db, project);
    let wire = Wire {
        graph,
        locales: None,
    };
    let fields = wire.fields(event);
    names
        .iter()
        .map(|name| {
            let node = fields.iter().find(|field| field.name == **name);
            let member = node
                .and_then(|field| match &field.detail {
                    Detail::Field { wire_name, .. } => wire_name.clone(),
                    _ => None,
                })
                .unwrap_or_else(|| name.to_string());
            GivenField {
                field: name.to_string(),
                member,
                text: node.is_some_and(|field| sent_as_text(&wire, field)),
            }
        })
        .collect()
}

/// The fields a filter or topic's levels name, then `payload_field:`.
pub(crate) fn named(written: &str, payload_field: Option<&str>) -> Vec<String> {
    let levels = jadpo_std::mqtt::levels(written).unwrap_or_default();
    let mut out: Vec<String> = jadpo_std::mqtt::fields(&levels)
        .into_iter()
        .map(str::to_string)
        .collect();
    out.extend(payload_field.map(str::to_string));
    out
}
