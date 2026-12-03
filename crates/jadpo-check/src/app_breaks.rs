//! Breaks across apps (area 11, "When the other app changes"; chunk K10):
//! what a change to another Jadpo app's API breaks of the package an app
//! made from it, read from two surfaces of that package, the one installed
//! and the one the API makes now.
//!
//! A breaking change is one area 7 says needs an acceptance in the other
//! app ("Breaking changes"): a route removed or sending another kind of
//! body, a field clients must send added, a rule tightened, a field clients
//! read removed or retyped, a failure's code gone or its status changed.
//! The surfaces are read as the API records they came from, so the same
//! comparison ([`compare::api_entries`]) judges them: each operation as its
//! route, each object as an object, each refined type written out where a
//! field names it, each failure by its code. A package's field that may be
//! left out or be `none` is written `?`, which the record splits in two, so
//! it counts as one clients may leave out. A type no operation reaches is
//! an event's payload, which subscribers read.
//!
//! Each break names the operations it breaks, the calls an app makes that
//! would now fail.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::record::{self as format, Entry};

use crate::acceptances::compare::{self, Need};

/// What a break is said in, as an API is named in a record's subjects.
const APP: &str = "app";

/// One change to another app's API that breaks what its package's callers
/// send or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Break {
    /// As the change names it, without the API: `ShipRequest.weight_grams`,
    /// `POST /parcels` or a failure's code.
    pub subject: String,
    /// `ApiChange.input_field_required`.
    pub change: String,
    /// The change in plain words.
    pub said: String,
    /// The package's operations it breaks: `parcels.create`.
    pub operations: BTreeSet<String>,
}

/// The surface `text` read as the API record it was made from.
struct AsApi {
    entries: Vec<Entry>,
    /// Each operation's route heading: `parcels.create` → `POST /parcels`.
    routes: BTreeMap<String, String>,
    /// Each operation's failures' codes.
    fails: BTreeMap<String, BTreeSet<String>>,
}

fn surface(text: &str) -> Vec<Entry> {
    format::read(&format::normalise(text), &format::SURFACE).unwrap_or_default()
}

/// `type ShipRequest = Object` as (`ShipRequest`, `Object`).
fn type_heading(heading: &str) -> Option<(&str, &str)> {
    heading.strip_prefix("type ")?.split_once(" = ")
}

/// A member line that says something about the declaration rather than
/// holding it.
fn noted(line: &str) -> bool {
    line.starts_with("///") || line.starts_with("file ")
}

/// A field's type as a record writes it: a refined type named by the
/// package written out, and `?` last, after the rules.
fn field_type(text: &str, refined: &BTreeMap<String, String>) -> String {
    let mut text = text.trim().to_string();
    let mut maybe = false;
    if let Some(at) = text.find("? {") {
        text.replace_range(at..at + 1, "");
        maybe = true;
    } else if let Some(rest) = text.strip_suffix('?') {
        text = rest.to_string();
        maybe = true;
    }
    // A refined type named whole, or inside `List<…>`.
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        match refined.get(word.as_str()) {
            Some(written) => out.push_str(written),
            None => out.push_str(word),
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    if maybe {
        // One clients may leave out, and one that may be `none`.
        out.push_str("? optional");
    }
    out
}

fn as_api(text: &str) -> AsApi {
    let entries = surface(text);
    // Each refined type written out: `TrackingCode` → `Text { … }`.
    let mut refined = BTreeMap::new();
    for entry in &entries {
        let Some((name, base)) = type_heading(&entry.heading) else {
            continue;
        };
        if matches!(base, "Object" | "Input" | "Output" | "Enum") {
            continue;
        }
        let rules: Vec<&str> = entry
            .members
            .iter()
            .map(|member| member.line.as_str())
            .filter(|line| !noted(line) && line.contains(": "))
            .collect();
        let written = if rules.is_empty() {
            base.to_string()
        } else {
            format!("{base} {{ {} }}", rules.join(", "))
        };
        refined.insert(name.to_string(), written);
    }
    let codes: BTreeMap<String, String> = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.heading.strip_prefix("failure ")?;
            let code = entry
                .members
                .iter()
                .find_map(|member| member.line.strip_prefix("code "))?;
            Some((name.to_string(), code.to_string()))
        })
        .collect();
    let mut out = AsApi {
        entries: Vec::new(),
        routes: BTreeMap::new(),
        fails: BTreeMap::new(),
    };
    for entry in &entries {
        if let Some(operation) = entry.heading.strip_prefix("operation ") {
            let Some(route) = entry
                .members
                .iter()
                .find_map(|member| member.line.strip_prefix("request "))
            else {
                continue;
            };
            let mut converted = Entry::new(route);
            for member in &entry.members {
                for word in ["input ", "output "] {
                    if let Some(ty) = member.line.strip_prefix(word) {
                        converted.push(format!("{word}{ty}"));
                    }
                }
                if let Some(failure) = member.line.strip_prefix("fails ") {
                    let code = codes.get(failure).cloned().unwrap_or(failure.to_string());
                    out.fails
                        .entry(operation.to_string())
                        .or_default()
                        .insert(code);
                }
            }
            out.routes.insert(operation.to_string(), route.to_string());
            out.entries.push(converted);
        } else if let Some((name, base)) = type_heading(&entry.heading) {
            let mut converted = match base {
                "Object" | "Input" | "Output" => Entry::new(format!("object {name}")),
                "Enum" => Entry::new(format!("enum {name}")),
                _ => continue,
            };
            for member in &entry.members {
                if noted(&member.line) {
                    continue;
                }
                if member.line.starts_with("variant ") {
                    converted.push(member.line.clone());
                } else if let Some((field, ty)) = member.line.split_once(": ") {
                    converted.push(format!("{field}: {}", field_type(ty, &refined)));
                }
            }
            out.entries.push(converted);
        } else if let Some(name) = entry.heading.strip_prefix("failure ") {
            let Some(code) = codes.get(name) else {
                continue;
            };
            let mut converted = Entry::new(format!("failure {code}"));
            for member in &entry.members {
                if let Some(status) = member.line.strip_prefix("wire_status ") {
                    converted.push(format!("status {status}"));
                } else if let Some(kind) = member.line.strip_prefix("kind ") {
                    converted.push(format!("kind {kind}"));
                } else if !noted(&member.line)
                    && let Some((field, ty)) = member.line.split_once(": ")
                {
                    converted.push(format!("{field}: {}", field_type(ty, &refined)));
                }
            }
            out.entries.push(converted);
        }
    }
    out
}

/// What clients send, rather than read, for a change of this kind.
fn sent(change: &str) -> bool {
    matches!(
        change,
        "ApiChange.input_field_required" | "ApiChange.rule_tightened"
    )
}

/// A change in plain words, as a package's caller reads it.
pub fn said(change: &str, subject: &str) -> String {
    match change {
        "ApiChange.route_removed" => format!("`{subject}` is gone"),
        "ApiChange.media_type_changed" => format!("`{subject}` now sends another kind of body"),
        "ApiChange.input_field_required" => format!("callers must now send `{subject}`"),
        "ApiChange.rule_tightened" => format!("`{subject}` now refuses some values callers send"),
        "ApiChange.output_field_removed" => format!("callers no longer get `{subject}`"),
        "ApiChange.output_field_retyped" => {
            format!("callers can now get other values in `{subject}`")
        }
        "ApiChange.failure_changed" => {
            format!("failure `{subject}` is gone, or answers with another status")
        }
        _ => format!("`{subject}` changed"),
    }
}

/// What the package whose surface is now `now` breaks of the one whose
/// surface was `before`, both made from another app's API, in the order
/// the changes are found, each once.
pub fn breaks(before: &str, now: &str) -> Vec<Break> {
    let (was, is) = (as_api(before), as_api(now));
    let mut needs: Vec<Need> = Vec::new();
    compare::api_entries(APP, "", &was.entries, &is.entries, &mut needs);
    // What no route reaches is an event's payload, which subscribers read.
    let object = |entries: &[Entry], name: &str| -> Option<Entry> {
        entries
            .iter()
            .find(|entry| entry.heading == format!("object {name}"))
            .cloned()
    };
    let unreached = compare::unreached(&was.entries);
    let now_reached: BTreeSet<String> = {
        let still = compare::unreached(&is.entries);
        is.entries
            .iter()
            .filter_map(|entry| entry.heading.strip_prefix("object "))
            .filter(|name| !still.contains(*name))
            .map(str::to_string)
            .collect()
    };
    for name in &unreached {
        if now_reached.contains(name) {
            continue;
        }
        let subject = format!("{APP}.{name}");
        compare::read_fields(
            &subject,
            &subject,
            "",
            object(&was.entries, name).as_ref(),
            object(&is.entries, name).as_ref(),
            &mut needs,
        );
    }
    let mut out: Vec<Break> = Vec::new();
    for need in needs {
        let subject = match need.subject.strip_prefix('"') {
            Some(quoted) => quoted
                .trim_end_matches('"')
                .trim_start_matches(&format!("{APP} "))
                .to_string(),
            None => need
                .subject
                .trim_start_matches(&format!("{APP}."))
                .to_string(),
        };
        if out
            .iter()
            .any(|known| known.subject == subject && known.change == need.change)
        {
            continue;
        }
        let operations = broken(&need.change, &subject, &was, &is);
        out.push(Break {
            said: said(&need.change, &subject),
            subject,
            change: need.change,
            operations,
        });
    }
    out
}

/// The operations a change breaks: the route's, those listing the
/// failure, or those whose input or output reaches the type it names.
fn broken(change: &str, subject: &str, was: &AsApi, is: &AsApi) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    match change {
        "ApiChange.route_removed" | "ApiChange.media_type_changed" => {
            for (operation, route) in &was.routes {
                if route == subject {
                    out.insert(operation.clone());
                }
            }
        }
        "ApiChange.failure_changed" => {
            for (operation, codes) in &was.fails {
                if codes.contains(subject) {
                    out.insert(operation.clone());
                }
            }
        }
        _ => {
            let ty = subject.split('.').next().unwrap_or(subject);
            for side in [was, is] {
                for (operation, route) in &side.routes {
                    let (sends, reads) = compare::route_reach(&side.entries, route);
                    let reached = if sent(change) { sends } else { reads };
                    if reached.contains(ty) {
                        out.insert(operation.clone());
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(entries: &str) -> String {
        format!(
            "// Generated by Jadpo from this package's code; update it with `jadpo package check`, never by hand.\nrecord surface 1\n\npackage Depot.v1\n    file package.jadpo\n    kind provider\n\n{entries}"
        )
    }

    const SHIP: &str = "operation parcels.create
    file resources/parcels.jadpo
    request POST /parcels
    input ShipRequest
    changes

type ShipRequest = Object
    file types/ship_request.jadpo
    tracking_code: Text { min_length: 1, max_length: 20 }
";

    #[test]
    fn an_optional_field_breaks_nothing_and_a_required_one_breaks_the_call() {
        let before = surface(SHIP);
        let optional = surface(&format!("{SHIP}    weight_grams: Int?\n"));
        assert_eq!(breaks(&before, &optional), Vec::new());
        let required = surface(&format!("{SHIP}    weight_grams: Int\n"));
        let found = breaks(&before, &required);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].subject, "ShipRequest.weight_grams");
        assert_eq!(found[0].change, "ApiChange.input_field_required");
        assert_eq!(
            found[0].operations,
            BTreeSet::from(["parcels.create".to_string()])
        );
    }

    #[test]
    fn a_route_gone_breaks_its_operation() {
        let before = surface(SHIP);
        let now = surface(
            "type ShipRequest = Object
    file types/ship_request.jadpo
    tracking_code: Text { min_length: 1, max_length: 20 }
",
        );
        let found = breaks(&before, &now);
        assert_eq!(found[0].subject, "POST /parcels");
        assert_eq!(found[0].change, "ApiChange.route_removed");
        assert!(found[0].operations.contains("parcels.create"));
    }

    #[test]
    fn a_tighter_rule_breaks_and_a_looser_one_doesnt() {
        let before = surface(SHIP);
        let tighter = surface(&SHIP.replace("max_length: 20", "max_length: 12"));
        assert_eq!(
            breaks(&before, &tighter)[0].change,
            "ApiChange.rule_tightened"
        );
        let looser = surface(&SHIP.replace("max_length: 20", "max_length: 40"));
        assert_eq!(breaks(&before, &looser), Vec::new());
    }

    #[test]
    fn an_events_payload_is_read() {
        let payload = "type ParcelShippedData = Object
    file types/parcel_shipped_data.jadpo
    shipped_at: Instant
    tracking_code: Text { min_length: 1, max_length: 20 }
";
        let before = surface(&format!("{SHIP}\n{payload}"));
        let added = surface(&format!("{SHIP}\n{payload}    weight_grams: Int\n"));
        assert_eq!(breaks(&before, &added), Vec::new());
        let removed = surface(&format!(
            "{SHIP}\n{}",
            payload.replace("    shipped_at: Instant\n", "")
        ));
        let found = breaks(&before, &removed);
        assert_eq!(found[0].subject, "ParcelShippedData.shipped_at");
        assert_eq!(found[0].change, "ApiChange.output_field_removed");
        assert!(found[0].operations.is_empty());
    }
}
