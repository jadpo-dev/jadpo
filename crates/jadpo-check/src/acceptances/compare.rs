//! What a change needs a person to accept (area 18, "Acceptances"), read
//! by comparing the records at the before side with the records today's
//! source writes: the API records and event records for `ApiChange`,
//! `access.jadpo_record` for `PolicyChange`, `network.jadpo_record` for
//! `NetworkChange`, `jadpo.lock` for `PackageChange`, and the domain
//! folders for `DomainChange` (Richard, 2026-10-30). `DataChange` is read
//! from the migrations this change adds ([`super::data`]).
//!
//! Each comparison is of entries by heading, as a record's diff reads. A
//! record the before side doesn't have is compared with nothing: the
//! change that adds it is reviewed as its diff.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::record::{self as format, Entry, Kind};

/// One change that needs a person: what an acceptance lists, and where it
/// shows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Need {
    /// As an acceptance lists it: a dotted name (`main.TodoView.priority`)
    /// or, for a route, quoted (`"main GET /books"`).
    pub subject: String,
    /// `ApiChange.output_field_removed`.
    pub change: String,
    /// The record the change shows in, for the message and its place.
    pub family: Family,
    /// The project-relative file it shows in, and the line there that
    /// starts its entry, when there is one.
    pub path: String,
    pub heading: Option<String>,
    /// The change in plain words, who can now do what to which data, as
    /// the approval report says it (area 17, "Reviewing a change").
    pub said: String,
    /// Who it lets in, as the grant lists name them (`Access.public`,
    /// `StaffRole.admin`): where the approval report's path for it starts.
    /// Empty for a change that lets no named caller in.
    pub who: Vec<String>,
}

/// Which record a change was read from, which words its message uses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    Api,
    Events,
    Access,
    Network,
    Lock,
    Domains,
    Decline,
    /// A migration's removal, whose file is its `changes.jadpo`.
    Data,
    /// A domain's `monitoring.jadpo`, or `app.jadpo`'s disk floors.
    Thresholds,
    /// What leaves through a connection that can't erase it, which is judged
    /// as things stand rather than against the before side's records.
    Erasure,
}

fn need(
    out: &mut Vec<Need>,
    family: Family,
    path: &str,
    heading: Option<&str>,
    subject: String,
    change: &str,
) {
    out.push(Need {
        said: super::words::said(&family, &subject, change),
        subject,
        change: change.to_string(),
        family,
        path: path.to_string(),
        heading: heading.map(str::to_string),
        who: Vec::new(),
    });
}

/// A record's entries, or none when it can't be read.
pub fn entries(text: &str, kind: &Kind) -> Vec<Entry> {
    format::read(&format::normalise(text), kind).unwrap_or_default()
}

fn by_heading(entries: &[Entry]) -> BTreeMap<&str, &Entry> {
    entries
        .iter()
        .map(|entry| (entry.heading.as_str(), entry))
        .collect()
}

/// `"main GET /books"`: a route's subject, quoted since it isn't a dotted
/// name.
pub fn route_subject(api: &str, route: &str) -> String {
    format::quote(&format!("{api} {route}"))
}

// --- fields and their types -------------------------------------------------

/// A field line of a record, `name: Type default 20`, read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldLine {
    name: String,
    ty: Shape,
    /// It may be left out: `optional`, or it has a `default`.
    optional: bool,
}

impl FieldLine {
    /// Whether a client must send it. An API's client must send every
    /// field of what it sends that is neither `optional` nor has a
    /// `default`, a `none` one too, if only as `null` (area 2; chunk
    /// 10.7b). An event's field that may be `none` isn't counted.
    fn required(&self, family: &Family) -> bool {
        !self.optional && (*family == Family::Api || !self.ty.nullable)
    }
}

/// A type as a record writes it: its base, its rules and whether it may
/// be `none`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shape {
    base: String,
    rules: BTreeMap<String, String>,
    nullable: bool,
}

/// How the values a type allows changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmp {
    Same,
    /// Fewer values: what was sent may now be refused.
    Narrower,
    /// More values: what is read may now be something new.
    Wider,
    /// Neither: another type.
    Different,
}

impl Cmp {
    fn and(self, other: Cmp) -> Cmp {
        match (self, other) {
            (Cmp::Same, other) | (other, Cmp::Same) => other,
            (a, b) if a == b => a,
            _ => Cmp::Different,
        }
    }
}

/// The parts of `text` split at `sep` outside brackets and strings.
fn split_top(text: &str, sep: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            }
        } else {
            match c {
                b'"' => in_string = true,
                b'{' | b'<' | b'(' | b'[' => depth += 1,
                b'}' | b'>' | b')' | b']' => depth -= 1,
                _ if depth == 0 && text[i..].starts_with(sep) => {
                    out.push(text[start..i].to_string());
                    i += sep.len();
                    start = i;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(text[start..].to_string());
    out
}

fn shape(text: &str) -> Shape {
    let text = text.trim();
    let (text, nullable) = match text.strip_suffix('?') {
        Some(rest) => (rest.trim_end(), true),
        None => (text, false),
    };
    let parts = split_top(text, " {");
    let base = parts[0].trim().to_string();
    let mut rules = BTreeMap::new();
    if parts.len() > 1 {
        let inner = text[parts[0].len() + 2..]
            .trim()
            .trim_end_matches('}')
            .trim();
        for rule in split_top(inner, ", ") {
            if let Some((key, value)) = rule.split_once(": ") {
                rules.insert(key.trim().to_string(), value.trim().to_string());
            }
        }
    }
    Shape {
        base,
        rules,
        nullable,
    }
}

fn field_line(line: &str) -> Option<FieldLine> {
    let (name, rest) = line.split_once(": ")?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    let words = split_top(rest, " ");
    let marker = words
        .iter()
        .position(|word| matches!(word.as_str(), "header" | "default" | "optional"))
        .unwrap_or(words.len());
    let ty = words[..marker].join(" ");
    let optional = words[marker..]
        .iter()
        .any(|word| word == "default" || word == "optional");
    Some(FieldLine {
        name: name.to_string(),
        ty: shape(&ty),
        optional,
    })
}

/// A number a rule holds, for telling a bound raised from one lowered:
/// `200`, `0.50`, `1h`.
fn number(text: &str) -> Option<f64> {
    if let Some(duration) = jadpo_std::Dur::parse(text) {
        return Some(duration.millis as f64);
    }
    text.replace('_', "").parse().ok()
}

const LOWER_BOUNDS: [&str; 4] = ["min", "min_length", "min_items", "min_count"];
const UPPER_BOUNDS: [&str; 4] = ["max", "max_length", "max_items", "max_count"];

fn compare(before: &Shape, after: &Shape) -> Cmp {
    if before.base != after.base {
        return Cmp::Different;
    }
    let mut cmp = match (before.nullable, after.nullable) {
        (true, false) => Cmp::Narrower,
        (false, true) => Cmp::Wider,
        _ => Cmp::Same,
    };
    let keys: BTreeSet<&String> = before.rules.keys().chain(after.rules.keys()).collect();
    for key in keys {
        let step =
            match (before.rules.get(key), after.rules.get(key)) {
                (Some(was), Some(now)) if was == now => Cmp::Same,
                (Some(was), Some(now)) => {
                    match (number(was), number(now)) {
                        (Some(was), Some(now)) if LOWER_BOUNDS.contains(&key.as_str()) => {
                            if now > was { Cmp::Narrower } else { Cmp::Wider }
                        }
                        (Some(was), Some(now)) if UPPER_BOUNDS.contains(&key.as_str()) => {
                            if now < was { Cmp::Narrower } else { Cmp::Wider }
                        }
                        _ => Cmp::Different,
                    }
                }
                // A new rule refuses what it didn't; one gone allows more.
                (None, Some(_)) => Cmp::Narrower,
                (Some(_), None) => Cmp::Wider,
                (None, None) => Cmp::Same,
            };
        cmp = cmp.and(step);
    }
    cmp
}

fn fields(entry: Option<&Entry>) -> BTreeMap<String, FieldLine> {
    entry
        .map(|entry| {
            entry
                .members
                .iter()
                .filter_map(|member| field_line(&member.line))
                .map(|field| (field.name.clone(), field))
                .collect()
        })
        .unwrap_or_default()
}

fn variants(entry: &Entry) -> BTreeSet<String> {
    entry
        .members
        .iter()
        .filter_map(|member| member.line.strip_prefix("variant "))
        .map(str::to_string)
        .collect()
}

/// Where a compared pair of entries is, for the needs it gives.
struct Pair<'a> {
    family: Family,
    path: &'a str,
    /// The subject's start before and after (`main.TodoView`), which differ
    /// when a route switched to another type.
    was: String,
    now: String,
    heading: Option<&'a str>,
    /// Clients send it (an input), read it (an output), or both.
    sent: bool,
    read: bool,
}

/// What changed between two entries' fields that can break whoever sends
/// or reads them.
fn compare_fields(
    pair: &Pair<'_>,
    before: Option<&Entry>,
    after: Option<&Entry>,
    out: &mut Vec<Need>,
) {
    let was = fields(before);
    let now = fields(after);
    let mut add = |subject: String, change: &str| {
        need(
            out,
            pair.family.clone(),
            pair.path,
            pair.heading,
            subject,
            change,
        );
    };
    for name in was.keys() {
        if !now.contains_key(name) && pair.read {
            add(
                format!("{}.{name}", pair.was),
                "ApiChange.output_field_removed",
            );
        }
    }
    for (name, field) in &now {
        let subject = format!("{}.{name}", pair.now);
        let Some(old) = was.get(name) else {
            if pair.sent && field.required(&pair.family) {
                add(subject, "ApiChange.input_field_required");
            }
            continue;
        };
        let cmp = compare(&old.ty, &field.ty);
        let newly_required = old.optional && field.required(&pair.family);
        if pair.sent
            && (matches!(cmp, Cmp::Narrower)
                || (cmp == Cmp::Different && !pair.read)
                || newly_required)
        {
            add(subject.clone(), "ApiChange.rule_tightened");
        }
        if pair.read && matches!(cmp, Cmp::Wider | Cmp::Different) {
            add(subject, "ApiChange.output_field_retyped");
        }
    }
    if pair.sent
        && let (Some(before), Some(after)) = (before, after)
        && before.heading.starts_with("enum ")
    {
        let kept = variants(after);
        for variant in variants(before) {
            if !kept.contains(&variant) {
                add(
                    format!("{}.{variant}", pair.now),
                    "ApiChange.rule_tightened",
                );
            }
        }
    }
}

/// What changed between two entries' fields that can break whoever reads
/// them, as [`api`] compares an output: what another app's package
/// receives with no route reaching it, an event's payload (chunk K10).
/// Each need's subject starts `was` for a field removed and `now`
/// otherwise.
pub fn read_fields(
    was: &str,
    now: &str,
    path: &str,
    before: Option<&Entry>,
    after: Option<&Entry>,
    out: &mut Vec<Need>,
) {
    let pair = Pair {
        family: Family::Api,
        path,
        was: was.to_string(),
        now: now.to_string(),
        heading: None,
        sent: false,
        read: true,
    };
    compare_fields(&pair, before, after, out);
}

/// The types of `entries` clients send to route `route` and read from it,
/// each named type and every type those name in turn (chunk K10).
pub fn route_reach(entries: &[Entry], route: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let only: Vec<Entry> = entries
        .iter()
        .filter(|entry| entry.heading == route || type_name(&entry.heading).is_some())
        .cloned()
        .collect();
    let (_, sent, read) = directions(&only);
    (
        sent.into_iter().map(str::to_string).collect(),
        read.into_iter().map(str::to_string).collect(),
    )
}

/// The types of `entries` no route or failure reaches (chunk K10).
pub fn unreached(entries: &[Entry]) -> BTreeSet<String> {
    let (types, sent, read) = directions(entries);
    types
        .keys()
        .filter(|name| !sent.contains(*name) && !read.contains(*name))
        .map(|name| name.to_string())
        .collect()
}

// --- API records ------------------------------------------------------------

const TYPE_WORDS: [&str; 5] = ["input", "output", "object", "entity", "enum"];

fn type_name(heading: &str) -> Option<&str> {
    let (word, name) = heading.split_once(' ')?;
    TYPE_WORDS.contains(&word).then_some(name)
}

fn is_route(heading: &str) -> bool {
    heading.split(' ').next().is_some_and(|word| {
        word == jadpo_std::http::WEBSOCKET
            || jadpo_std::HttpMethod::ALL.iter().any(|m| m.word() == word)
    })
}

/// What a route takes: its `input`, a socket's each message (area 7,
/// "OpenAPI, the record and the client").
fn input_fact(entry: &Entry) -> Option<&str> {
    fact(entry, "input")
}

/// What a route answers with: its `output`, a socket's reply to each
/// message.
fn output_fact(entry: &Entry) -> Option<&str> {
    fact(entry, "output")
}

/// The names in `text` that are entries of `types`.
fn names_in<'t>(text: &str, types: &BTreeMap<&'t str, &'t Entry>) -> Vec<&'t str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .filter_map(|word| types.get_key_value(word).map(|(name, _)| *name))
        .collect()
}

/// A record's type entries by name, and the names clients send and read.
type Directions<'t> = (
    BTreeMap<&'t str, &'t Entry>,
    BTreeSet<&'t str>,
    BTreeSet<&'t str>,
);

/// The types clients send (`sent`) and read (`read`) in an API record:
/// what its routes take and answer with, its failures' client fields, and
/// every type those name in turn.
fn directions(entries: &[Entry]) -> Directions<'_> {
    let types: BTreeMap<&str, &Entry> = entries
        .iter()
        .filter_map(|entry| type_name(&entry.heading).map(|name| (name, entry)))
        .collect();
    let mut sent: BTreeSet<&str> = BTreeSet::new();
    let mut read: BTreeSet<&str> = BTreeSet::new();
    for entry in entries {
        if is_route(&entry.heading) {
            sent.extend(names_in(&entry.heading, &types));
            for member in &entry.members {
                let line = member.line.as_str();
                if let Some(input) = line.strip_prefix("input ") {
                    sent.extend(names_in(input, &types));
                } else if let Some(output) = line
                    .strip_prefix("output ")
                    .or_else(|| line.strip_prefix("channel "))
                {
                    read.extend(names_in(output, &types));
                }
            }
        } else if entry.heading.starts_with("failure ") {
            for member in &entry.members {
                if let Some(field) = field_line(&member.line) {
                    read.extend(names_in(&field.ty.base, &types));
                    read.extend(field.ty.rules.values().flat_map(|v| names_in(v, &types)));
                }
            }
        }
    }
    for set in [&mut sent, &mut read] {
        let mut queue: Vec<&str> = set.iter().copied().collect();
        while let Some(name) = queue.pop() {
            let Some(entry) = types.get(name) else {
                continue;
            };
            for member in &entry.members {
                let lines = std::iter::once(&member.line).chain(member.nested.iter());
                for line in lines {
                    for found in names_in(line.split_once(": ").map_or("", |(_, ty)| ty), &types) {
                        if set.insert(found) {
                            queue.push(found);
                        }
                    }
                }
            }
        }
    }
    (types, sent, read)
}

fn simple_type(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.'))
    .then_some(text)
}

fn fact<'e>(entry: &'e Entry, word: &str) -> Option<&'e str> {
    entry
        .members
        .iter()
        .find_map(|member| member.line.strip_prefix(&format!("{word} ")))
}

/// Each route, or API `api` itself, whose rate limits are off in `after`
/// (`rate_limit none`) and weren't in `before`: a caller may now send as
/// many requests as they like (area 16, "Turning a limit off"). A route or
/// an API new in `after` counts too, since it would otherwise have the
/// default limits; putting a limit back needs no one.
pub fn rate_limits(api: &str, path: &str, before: &str, after: &str, out: &mut Vec<Need>) {
    let off = |entry: &Entry| {
        entry
            .members
            .iter()
            .any(|member| member.line == crate::routes::record::RATE_LIMIT_NONE)
    };
    let before = entries(before, &format::API);
    let was = by_heading(&before);
    for entry in entries(after, &format::API) {
        if !off(&entry) || was.get(entry.heading.as_str()).is_some_and(|was| off(was)) {
            continue;
        }
        let subject = if is_route(&entry.heading) {
            route_subject(api, &entry.heading)
        } else if entry.heading == format!("api {api}") {
            api.to_string()
        } else {
            continue;
        };
        need(
            out,
            Family::Api,
            path,
            Some(&entry.heading),
            subject,
            RATE_LIMIT_REMOVED,
        );
    }
}

/// The change turning a rate limit off is accepted as.
pub const RATE_LIMIT_REMOVED: &str = "PolicyChange.rate_limit_removed";

/// What a change to API `api`'s record needs: a route removed or made
/// public, a required input field added, a rule tightened, an output field
/// removed or retyped, a failure code changed (areas 7 and 9).
pub fn api(api: &str, path: &str, before: &str, after: Option<&str>, out: &mut Vec<Need>) {
    rate_limits(api, path, before, after.unwrap_or(""), out);
    let before = entries(before, &format::API);
    let after = after
        .map(|text| entries(text, &format::API))
        .unwrap_or_default();
    api_entries(api, path, &before, &after, out);
}

/// What [`api`] finds breaking between two API records' entries, read
/// elsewhere than from a record's text: from the surfaces of two packages
/// made from another app's API (area 11, "When the other app changes";
/// chunk K10). Rate limits aren't compared, since a package has none.
pub fn api_entries(api: &str, path: &str, before: &[Entry], after: &[Entry], out: &mut Vec<Need>) {
    let (old_types, old_sent, old_read) = directions(before);
    let (new_types, new_sent, new_read) = directions(after);
    let new = by_heading(after);
    for entry in before {
        let heading = entry.heading.as_str();
        if is_route(heading) {
            let Some(now) = new.get(heading) else {
                need(
                    out,
                    Family::Api,
                    path,
                    None,
                    route_subject(api, heading),
                    "ApiChange.route_removed",
                );
                continue;
            };
            let public = |entry: &Entry| {
                entry
                    .members
                    .iter()
                    .any(|m| m.line == "authentication none")
            };
            if public(now) && !public(entry) {
                need(
                    out,
                    Family::Api,
                    path,
                    Some(heading),
                    route_subject(api, heading),
                    "PolicyChange.route_public",
                );
            }
            // A route a person confirmed with a passkey that no longer
            // asks: a stolen session is enough again (area 8).
            let confirmed =
                |entry: &Entry| entry.members.iter().any(|m| m.line.starts_with("confirm "));
            if confirmed(entry) && !confirmed(now) {
                need(
                    out,
                    Family::Api,
                    path,
                    Some(heading),
                    route_subject(api, heading),
                    "PolicyChange.confirmation_removed",
                );
            }
            // A route whose body is now another media type, or raw bytes
            // where it was JSON, or JSON where it was raw bytes (area 7,
            // "Sending raw bytes"): what its clients read is gone.
            if fact(entry, "sends") != fact(now, "sends") {
                need(
                    out,
                    Family::Api,
                    path,
                    Some(heading),
                    route_subject(api, heading),
                    "ApiChange.media_type_changed",
                );
            }
            // A route that now takes or answers with another type: compare
            // what its clients sent and read with what it takes and answers.
            let input = |entry: &Entry| {
                input_fact(entry)
                    .and_then(|i| i.split(' ').next())
                    .map(str::to_string)
            };
            let (was_in, now_in) = (input(entry), input(now));
            if was_in != now_in
                && let Some(now_in) = now_in.as_deref()
            {
                let pair = Pair {
                    family: Family::Api,
                    path,
                    was: format!("{api}.{}", was_in.as_deref().unwrap_or(now_in)),
                    now: format!("{api}.{now_in}"),
                    heading: Some(heading),
                    sent: true,
                    read: false,
                };
                let before_type = was_in
                    .as_deref()
                    .and_then(|name| old_types.get(name).copied());
                compare_fields(&pair, before_type, new_types.get(now_in).copied(), out);
            }
            let output = |entry: &Entry| output_fact(entry).map(str::to_string);
            let (was_out, now_out) = (output(entry), output(now));
            if was_out != now_out
                && let Some(was_out) = was_out.as_deref().and_then(simple_type)
                && now_out
                    .as_deref()
                    .is_none_or(|now| simple_type(now).is_some())
            {
                let now_name = now_out.as_deref().and_then(simple_type);
                let pair = Pair {
                    family: Family::Api,
                    path,
                    was: format!("{api}.{was_out}"),
                    now: format!("{api}.{}", now_name.unwrap_or(was_out)),
                    heading: Some(heading),
                    sent: false,
                    read: true,
                };
                compare_fields(
                    &pair,
                    old_types.get(was_out).copied(),
                    now_name.and_then(|name| new_types.get(name).copied()),
                    out,
                );
            }
        } else if let Some(name) = type_name(heading) {
            let Some(now) = new_types.get(name) else {
                continue;
            };
            let pair = Pair {
                family: Family::Api,
                path,
                was: format!("{api}.{name}"),
                now: format!("{api}.{name}"),
                heading: Some(now.heading.as_str()),
                sent: old_sent.contains(name) && new_sent.contains(name),
                read: old_read.contains(name) && new_read.contains(name),
            };
            compare_fields(&pair, Some(entry), Some(now), out);
        } else if let Some(code) = heading.strip_prefix("failure ") {
            match new.get(heading) {
                None => need(
                    out,
                    Family::Api,
                    path,
                    None,
                    format!("{api}.{code}"),
                    "ApiChange.failure_changed",
                ),
                Some(now) if fact(now, "status") != fact(entry, "status") => need(
                    out,
                    Family::Api,
                    path,
                    Some(heading),
                    format!("{api}.{code}"),
                    "ApiChange.failure_changed",
                ),
                Some(_) => {}
            }
        }
    }
}

/// What a change to domain `domain`'s event record needs. Events waiting
/// in the outbox are read with the new shape, and subscribers read what
/// they carry, so an event is both sent and read (Richard, 2026-10-30): an
/// event removed, a field removed or retyped, a required field added or a
/// rule tightened.
pub fn events(domain: &str, path: &str, before: &str, after: Option<&str>, out: &mut Vec<Need>) {
    let after = after
        .map(|text| entries(text, &format::EVENTS))
        .unwrap_or_default();
    let new = by_heading(&after);
    events_now(
        domain,
        path,
        before,
        |heading| new.get(heading).map(|entry| (*entry).clone()),
        out,
    );
}

/// As [`events`], with each of the before side's entries found where it is
/// now by `now`, from its heading: in another domain's record once its
/// domain was renamed, split or merged.
pub fn events_now(
    domain: &str,
    path: &str,
    before: &str,
    now: impl Fn(&str) -> Option<Entry>,
    out: &mut Vec<Need>,
) {
    let before = entries(before, &format::EVENTS);
    for entry in &before {
        let heading = entry.heading.as_str();
        let name = heading.split_once(' ').map_or(heading, |(_, name)| name);
        let found = now(heading);
        let Some(now) = found.as_ref() else {
            if heading.starts_with("event ") {
                need(
                    out,
                    Family::Events,
                    path,
                    None,
                    format!("{domain}.{name}"),
                    "ApiChange.event_removed",
                );
            }
            continue;
        };
        let pair = Pair {
            family: Family::Events,
            path,
            was: format!("{domain}.{name}"),
            now: format!("{domain}.{name}"),
            heading: Some(heading),
            sent: true,
            read: true,
        };
        compare_fields(&pair, Some(entry), Some(now), out);
    }
}

// --- who can do what --------------------------------------------------------

/// Callers by effect: `read` → `Access.public`, `StaffRole.admin`.
type Lists = BTreeMap<String, BTreeSet<String>>;

#[derive(Default)]
struct Access {
    tenant: Option<String>,
    /// Each entity's callers by effect, and `tenant <via>` or `shared`.
    entities: BTreeMap<String, (Lists, Option<String>)>,
    /// Each field row: `server_only`, and its own lists by effect.
    fields: BTreeMap<String, (bool, Lists)>,
    /// Each field row's `generated` or `immutable` (chunk 10.4b).
    fixed: BTreeMap<String, BTreeSet<String>>,
    /// Each `id` a create may give, `supplied` (chunk F2).
    supplied: BTreeSet<String>,
    actions: BTreeMap<String, BTreeSet<String>>,
    queries: BTreeMap<String, BTreeSet<String>>,
    declines: BTreeSet<(String, String)>,
    /// Each field copy a person approved (chunk 10.7c), as `from -> to`.
    copies: BTreeSet<String>,
    sign_in: BTreeMap<String, String>,
    /// The bot check's settings, `bot_check.pass_when_unreachable` (chunk
    /// C5).
    bot_check: BTreeMap<String, String>,
    /// Each Matter connection's `test_devices:`, by name (chunk MT2).
    matter: BTreeMap<String, String>,
    /// Each role's requirement lines (chunk A10), by `domain.Role.value`.
    roles: BTreeMap<String, BTreeSet<String>>,
    /// The scopes external tokens are narrowed to, each name's scope-token
    /// (chunk N2); `None` when no way in narrows.
    scopes: Option<BTreeMap<String, String>>,
    /// Each entity's scope by effect, as written: `read` →
    /// `OAuthScope.notes_read`.
    entity_scopes: BTreeMap<String, BTreeMap<String, String>>,
}

const EFFECTS: [&str; 4] = ["create", "read", "update", "delete"];

/// A grant anyone at all meets, as a record writes it.
const PUBLIC: &str = "Access.public";

fn access(text: &str) -> Access {
    let mut out = Access::default();
    for entry in entries(text, &format::ACCESS) {
        let Some((word, rest)) = entry.heading.split_once(' ') else {
            continue;
        };
        let lists = |entry: &Entry| {
            let mut lists: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for member in &entry.members {
                if let Some((effect, who)) = member.line.split_once(' ')
                    && EFFECTS.contains(&effect)
                {
                    let list = lists.entry(effect.to_string()).or_default();
                    if who != super::access::NOBODY {
                        list.insert(who.to_string());
                    }
                }
            }
            lists
        };
        match word {
            "tenant" => out.tenant = Some(rest.to_string()),
            "entity" => {
                let tenancy = entry.members.iter().find_map(|member| {
                    if member.line == "shared" {
                        Some("shared".to_string())
                    } else {
                        member.line.strip_prefix("tenant ").map(str::to_string)
                    }
                });
                out.entities
                    .insert(rest.to_string(), (lists(&entry), tenancy));
                let scopes: BTreeMap<String, String> = entry
                    .members
                    .iter()
                    .filter_map(|member| member.line.strip_prefix("scope "))
                    .filter_map(|line| line.split_once(' '))
                    .map(|(effect, scope)| (effect.to_string(), scope.to_string()))
                    .collect();
                out.entity_scopes.insert(rest.to_string(), scopes);
            }
            "scopes" => {
                out.scopes = Some(
                    entry
                        .members
                        .iter()
                        .filter_map(|member| member.line.strip_prefix("scope "))
                        .filter_map(|line| line.split_once(' '))
                        .map(|(name, token)| {
                            (name.to_string(), token.trim_matches('"').to_string())
                        })
                        .collect(),
                );
            }
            "field" => {
                let server_only = entry.members.iter().any(|m| m.line == "server_only");
                out.fields
                    .insert(rest.to_string(), (server_only, lists(&entry)));
                let fixed: BTreeSet<String> = entry
                    .members
                    .iter()
                    .filter(|m| m.line == "generated" || m.line == "immutable")
                    .map(|m| m.line.clone())
                    .collect();
                if !fixed.is_empty() {
                    out.fixed.insert(rest.to_string(), fixed);
                }
                if entry.members.iter().any(|m| m.line == "supplied") {
                    out.supplied.insert(rest.to_string());
                }
            }
            "action" | "query" => {
                let who: BTreeSet<String> = entry
                    .members
                    .iter()
                    .filter_map(|m| m.line.strip_prefix("who ").map(str::to_string))
                    .collect();
                if word == "action" {
                    out.actions.insert(rest.to_string(), who);
                } else {
                    out.queries.insert(rest.to_string(), who);
                }
            }
            "copy" => {
                out.copies.insert(rest.to_string());
            }
            "decline" => {
                if let Some((rule, subject)) = rest.split_once(' ') {
                    out.declines.insert((rule.to_string(), subject.to_string()));
                }
            }
            "role" => {
                let lines: BTreeSet<String> =
                    entry.members.iter().map(|m| m.line.clone()).collect();
                out.roles.insert(rest.to_string(), lines);
            }
            "sign_in" => {
                for member in &entry.members {
                    if let Some((name, value)) = member.line.split_once(": ") {
                        out.sign_in
                            .insert(format!("{rest}.{name}"), value.to_string());
                    }
                }
            }
            "bot_check" => {
                for member in &entry.members {
                    if let Some((name, value)) = member.line.split_once(": ") {
                        out.bot_check
                            .insert(format!("bot_check.{name}"), value.to_string());
                    }
                }
            }
            "matter" => {
                for member in &entry.members {
                    if let Some((TEST_DEVICES, value)) = member.line.split_once(": ") {
                        out.matter.insert(rest.to_string(), value.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The entities whose records anyone may create, change or delete in the
/// access record's `text`, each with those effects: a field's own list only
/// narrows its record's, so it opens nothing of its own.
pub fn public_writes(text: &str) -> BTreeMap<String, Vec<String>> {
    access(text)
        .entities
        .into_iter()
        .filter_map(|(entity, (lists, _))| {
            let effects: Vec<String> = ["create", "update", "delete"]
                .into_iter()
                .filter(|effect| lists.get(*effect).is_some_and(|who| who.contains(PUBLIC)))
                .map(str::to_string)
                .collect();
            (!effects.is_empty()).then_some((entity, effects))
        })
        .collect()
}

/// The entities whose records anyone may read in the access record's `text`,
/// each with the fields kept from them: `server_only`, or with a `read` list
/// of their own that doesn't name anyone at all.
pub fn public_reads(text: &str) -> BTreeMap<String, BTreeSet<String>> {
    let access = access(text);
    access
        .entities
        .iter()
        .filter(|(_, (lists, _))| lists.get("read").is_some_and(|who| who.contains(PUBLIC)))
        .map(|(entity, _)| {
            let kept = access
                .fields
                .iter()
                .filter_map(|(field, (server_only, lists))| {
                    let (of, name) = field.rsplit_once('.')?;
                    let closed =
                        *server_only || lists.get("read").is_some_and(|who| !who.contains(PUBLIC));
                    (of == entity && closed).then(|| name.to_string())
                })
                .collect();
            (entity.clone(), kept)
        })
        .collect()
}

/// The actions under `actions:` in the access record's `text` that anyone
/// may run.
pub fn public_actions(text: &str) -> Vec<String> {
    access(text)
        .actions
        .into_iter()
        .filter(|(_, who)| who.contains(PUBLIC))
        .map(|(action, _)| action)
        .collect()
}

fn added<'a>(was: Option<&'a BTreeSet<String>>, now: &'a BTreeSet<String>) -> bool {
    now.iter().any(|who| was.is_none_or(|was| !kept(was, who)))
}

/// Whether `who` lets in no one `was` didn't: named there, or a `when:`
/// added to an entry named there, which narrows it (chunk F6). A changed
/// `when:` is a new entry, since Jadpo can't tell a narrower condition
/// from a wider one.
fn kept(was: &BTreeSet<String>, who: &str) -> bool {
    was.contains(who) || unconditional(who).is_some_and(|entry| was.contains(&entry))
}

/// An entry without its `when:` (chunk F6): `Access.authenticated` for
/// `Access.authenticated(when: sharing == Sharing.household)`, and
/// `ListRole.reader(list_id)` for `ListRole.reader(list_id, when: open)`.
fn unconditional(who: &str) -> Option<String> {
    let inner = who.strip_suffix(')')?;
    if let Some((entry, _)) = inner.split_once(", when: ") {
        return Some(format!("{entry})"));
    }
    inner
        .split_once("(when: ")
        .map(|(entry, _)| entry.to_string())
}

/// What a change to who can do what needs (area 9, "Protecting policy";
/// the widenings Richard listed, 2026-10-30): a caller added to any grant
/// list; a field's own row or `server_only` removed; tenancy loosened, or
/// a new entity shared by every tenant; a listed query's line removed or a
/// caller added to it; an `actions:` line added or removed; a security
/// rule declined; a sign-in setting loosened past its limit; a role's
/// requirement changed at all, or its line added or removed (chunk A10).
/// Narrowing, listing a query and a new entity of a tenant need no one.
///
/// A field `exists` no longer has had nothing widened: removing it is
/// the data change it is. A field that does exist and was `generated` or
/// `immutable` before, but isn't now, can be set by callers it couldn't
/// be: `PolicyChange.restriction_removed` (chunk 10.4b). So can an `id`
/// of an entity there before that a create may now give, `supplied`
/// (chunk F2).
pub fn access_needs(
    path: &str,
    before: &str,
    after: &str,
    exists: &dyn Fn(&str) -> bool,
    out: &mut Vec<Need>,
) {
    use super::words::{callers, can_run, widened};
    let was = access(before);
    let now = access(after);
    let mut add = |subject: String,
                   change: &str,
                   heading: Option<String>,
                   said: Option<String>,
                   who: Vec<String>| {
        out.push(Need {
            said: said.unwrap_or_else(|| super::words::said(&Family::Access, &subject, change)),
            subject,
            change: change.to_string(),
            family: Family::Access,
            path: path.to_string(),
            heading,
            who,
        });
    };
    // The callers `now` names that `was` didn't.
    let new_callers = |was: Option<&BTreeSet<String>>, now: &BTreeSet<String>| -> Vec<String> {
        now.iter()
            .filter(|who| was.is_none_or(|was| !kept(was, who)))
            .cloned()
            .collect()
    };
    if was.tenant.is_some() && now.tenant.is_none() {
        add(
            "tenant".to_string(),
            "PolicyChange.tenancy_loosened",
            None,
            None,
            Vec::new(),
        );
    }
    // Scopes loosened (chunk N2): external tokens no longer narrowed, a
    // scope reading another scope-token, or an effect a narrowed token
    // was refused, or needed another scope for, now naming one.
    if let Some(was_scopes) = &was.scopes {
        match &now.scopes {
            None => add(
                "external_token".to_string(),
                "PolicyChange.scopes_loosened",
                None,
                Some("tokens from `external_token` are no longer narrowed to their scopes, so each may do whatever its person may".to_string()),
                Vec::new(),
            ),
            Some(now_scopes) => {
                for (name, token) in now_scopes {
                    if let Some(old) = was_scopes.get(name)
                        && old != token
                    {
                        add(
                            format!("OAuthScope.{name}"),
                            "PolicyChange.scopes_loosened",
                            Some("scopes external_token".to_string()),
                            Some(format!(
                                "`OAuthScope.{name}` now reads the scope-token `{token}`, where it read `{old}`"
                            )),
                            Vec::new(),
                        );
                    }
                }
                for (entity, scopes) in &now.entity_scopes {
                    let Some(old_scopes) = was.entity_scopes.get(entity) else {
                        continue;
                    };
                    if !was.entities.contains_key(entity) {
                        continue;
                    }
                    for (effect, scope) in scopes {
                        if old_scopes.get(effect) != Some(scope) {
                            add(
                                format!("{entity}.{effect}"),
                                "PolicyChange.scopes_loosened",
                                Some(format!("entity {entity}")),
                                Some(format!(
                                    "a token carrying `{scope}` can now {effect} `{entity}` records"
                                )),
                                Vec::new(),
                            );
                        }
                    }
                }
            }
        }
    }
    for (entity, (lists, tenancy)) in &now.entities {
        let heading = Some(format!("entity {entity}"));
        let Some((old_lists, old_tenancy)) = was.entities.get(entity) else {
            if now.tenant.is_some() && tenancy.as_deref() == Some("shared") {
                add(
                    entity.clone(),
                    "PolicyChange.shared_entity_added",
                    heading,
                    None,
                    Vec::new(),
                );
            }
            continue;
        };
        for (effect, who) in lists {
            if added(old_lists.get(effect), who) {
                let subject = format!("{entity}.{effect}");
                let who = new_callers(old_lists.get(effect), who);
                add(
                    subject.clone(),
                    "PolicyChange.widened",
                    heading.clone(),
                    Some(widened(&subject, &who)),
                    who,
                );
            }
        }
        if old_tenancy.as_deref().is_some_and(|t| t != "shared")
            && tenancy.as_deref() == Some("shared")
        {
            add(
                entity.clone(),
                "PolicyChange.tenancy_loosened",
                heading,
                None,
                Vec::new(),
            );
        }
    }
    // An `id` a create may now give, of an entity there before (chunk F2):
    // only the store set it, and now callers the record's `create:` lets
    // in choose it.
    for field in now.supplied.difference(&was.supplied) {
        let entity = field.rsplit_once('.').map_or("", |(entity, _)| entity);
        if !was.entities.contains_key(entity) || !exists(field) {
            continue;
        }
        add(
            field.clone(),
            "PolicyChange.restriction_removed",
            Some(format!("field {field}")),
            Some(format!(
                "`{field}` is now `supplied`, so callers its record's `create:` lets in may choose a new record's id"
            )),
            Vec::new(),
        );
    }
    for (field, (server_only, lists)) in &was.fields {
        let entity = field.rsplit_once('.').map_or("", |(entity, _)| entity);
        let Some((entity_lists, _)) = now.entities.get(entity) else {
            continue;
        };
        if !exists(field) {
            continue;
        }
        let Some((now_server_only, now_lists)) = now.fields.get(field) else {
            // A row that narrowed nothing, such as one saying only that a
            // create may give the `id` (chunk F2), opens nothing as it goes.
            if !server_only && lists.is_empty() && !was.fixed.contains_key(field) {
                continue;
            }
            add(
                field.clone(),
                "PolicyChange.restriction_removed",
                None,
                None,
                Vec::new(),
            );
            continue;
        };
        let heading = Some(format!("field {field}"));
        let unfixed = was.fixed.get(field).is_some_and(|fixed| {
            fixed
                .iter()
                .any(|fact| !now.fixed.get(field).is_some_and(|now| now.contains(fact)))
        });
        if unfixed {
            let said = if was
                .fixed
                .get(field)
                .is_some_and(|f| f.contains("generated"))
            {
                format!(
                    "`{field}` is no longer set by the store alone, so callers its record's grants let in may set it"
                )
            } else {
                format!(
                    "`{field}` is no longer `immutable`, so callers its record's `update:` lets in may change it"
                )
            };
            add(
                field.clone(),
                "PolicyChange.restriction_removed",
                heading.clone(),
                Some(said),
                Vec::new(),
            );
            continue;
        }
        if *server_only && !now_server_only {
            add(
                field.clone(),
                "PolicyChange.restriction_removed",
                heading.clone(),
                None,
                Vec::new(),
            );
            continue;
        }
        for (effect, who) in lists {
            // A field whose own list is gone follows its record's.
            let now_who = match now_lists.get(effect) {
                None if !now_server_only => entity_lists.get(effect).cloned().unwrap_or_default(),
                Some(now_who) => now_who.clone(),
                None => continue,
            };
            let let_in = new_callers(Some(who), &now_who);
            let gone_to_record = now_lists.get(effect).is_none();
            if gone_to_record || !let_in.is_empty() {
                let subject = format!("{field}.{effect}");
                let said = if let_in.is_empty() {
                    format!("`{field}` now follows its record's `{effect}` list")
                } else {
                    widened(&subject, &let_in)
                };
                add(
                    subject,
                    "PolicyChange.widened",
                    heading.clone(),
                    Some(said),
                    let_in,
                );
            }
        }
    }
    for (action, who) in &now.actions {
        let heading = Some(format!("action {action}"));
        match was.actions.get(action) {
            None => {
                let said = format!(
                    "{} can now make `{action}`'s writes, whatever its entities' grants say",
                    callers(&who.iter().cloned().collect::<Vec<_>>())
                );
                add(
                    action.clone(),
                    "PolicyChange.listing_added",
                    heading,
                    Some(said),
                    who.iter().cloned().collect(),
                );
            }
            Some(old) if added(Some(old), who) => {
                let who = new_callers(Some(old), who);
                add(
                    action.clone(),
                    "PolicyChange.widened",
                    heading,
                    Some(can_run(action, &who)),
                    who,
                );
            }
            Some(_) => {}
        }
    }
    for action in was.actions.keys() {
        if !now.actions.contains_key(action) {
            add(
                action.clone(),
                "PolicyChange.listing_removed",
                None,
                None,
                Vec::new(),
            );
        }
    }
    for (query, who) in &was.queries {
        match now.queries.get(query) {
            None => add(
                query.clone(),
                "PolicyChange.listing_removed",
                None,
                None,
                Vec::new(),
            ),
            Some(now_who) if added(Some(who), now_who) => {
                let let_in = new_callers(Some(who), now_who);
                add(
                    query.clone(),
                    "PolicyChange.widened",
                    Some(format!("query {query}")),
                    Some(can_run(query, &let_in)),
                    let_in,
                );
            }
            Some(_) => {}
        }
    }
    // A role's requirement changed either way, or a role's line added or
    // removed, needs a person (Richard, 2026-10-31): who keeps a role
    // through which sign-in is as much policy as who holds it.
    let named: BTreeSet<&String> = was.roles.keys().chain(now.roles.keys()).collect();
    for role in named {
        let (old, new) = (was.roles.get(role), now.roles.get(role));
        if old != new {
            let lines = |lines: Option<&BTreeSet<String>>| match lines {
                Some(lines) if !lines.is_empty() => lines
                    .iter()
                    .map(|line| format!("`{line}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => "any sign-in".to_string(),
            };
            let said = format!(
                "`{role}` now needs {}, where it needed {}",
                lines(new),
                lines(old)
            );
            add(
                role.clone(),
                "PolicyChange.role_requirements_changed",
                now.roles.contains_key(role).then(|| format!("role {role}")),
                Some(said),
                Vec::new(),
            );
        }
    }
    for (rule, subject) in &now.declines {
        if !was.declines.contains(&(rule.clone(), subject.clone())) {
            let name = rule.split_once('.').map_or(rule.as_str(), |(_, name)| name);
            let said = if rule == "policy.call_ungranted" {
                format!("callers no grant names can now call `{subject}`, which declines `{rule}`")
            } else {
                format!("`{subject}` declines the security rule `{rule}`")
            };
            out.push(Need {
                subject: subject.clone(),
                change: format!("PolicyChange.{name}_declined"),
                family: Family::Decline,
                path: path.to_string(),
                heading: Some(format!("decline {rule} {subject}")),
                said,
                who: Vec::new(),
            });
        }
    }
    // A field copy newly approved (chunk 10.7c): what only some may read
    // is now stored where more people may read it.
    for copy in now.copies.difference(&was.copies) {
        let Some((from, to)) = copy.split_once(" -> ") else {
            continue;
        };
        let said = if super::copies::failure(to) {
            format!(
                "callers who may not read `{from}` may now learn from whether `{to}` is raised one fact about what it holds"
            )
        } else {
            format!(
                "what `{from}` holds may now be stored in `{to}`, which people who may not read `{from}` may read"
            )
        };
        out.push(Need {
            said,
            subject: super::copies::subject(from, to),
            change: super::copies::CHANGE.to_string(),
            family: Family::Access,
            path: path.to_string(),
            heading: Some(format!("{}{copy}", super::copies::HEADING)),
            who: Vec::new(),
        });
    }
    for (setting, limit) in super::access::sign_in_limits() {
        let key = format!("magic_link.{setting}");
        let Some(text) = now.sign_in.get(&key) else {
            continue;
        };
        let (Some(value), Some(most)) = (number(text), number(&limit)) else {
            continue;
        };
        let was_value = was.sign_in.get(&key).and_then(|text| number(text));
        if value > most && was_value.is_none_or(|was| value > was) {
            out.push(Need {
                said: format!("`{key}` is now `{text}`, past its limit of `{limit}`"),
                subject: key,
                change: "PolicyChange.sign_in_loosened".to_string(),
                family: Family::Access,
                path: path.to_string(),
                heading: Some("sign_in magic_link".to_string()),
                who: Vec::new(),
            });
        }
    }
    // A bot check that now lets requests through while its provider can't
    // be reached (area 16, "Bot protection"; chunk C5).
    let key = format!("bot_check.{PASS_WHEN_UNREACHABLE}");
    if now.bot_check.get(&key).map(String::as_str) == Some("true")
        && was.bot_check.get(&key).map(String::as_str) != Some("true")
    {
        let heading = now_bot_check_heading(after);
        out.push(Need {
            said:
                "requests are let through without a bot check while its provider can't be reached"
                    .to_string(),
            subject: key,
            change: BOT_CHECK_LOOSENED.to_string(),
            family: Family::Access,
            path: path.to_string(),
            heading,
            who: Vec::new(),
        });
    }
    // A Matter connection that now lets in devices whose certificates are
    // the CSA's test authorities' (area 11, "Test devices"; chunk MT2).
    for (connection, value) in &now.matter {
        if value == "true" && was.matter.get(connection).map(String::as_str) != Some("true") {
            out.push(Need {
                said: format!(
                    "`{connection}` now lets in Matter devices nobody certified, whose certificates are the CSA's test authorities'"
                ),
                subject: connection.clone(),
                change: MATTER_TEST_DEVICES.to_string(),
                family: Family::Access,
                path: path.to_string(),
                heading: Some(format!("matter {connection}")),
                who: Vec::new(),
            });
        }
    }
}

/// The change a bot check that passes while its provider is down is.
pub const BOT_CHECK_LOOSENED: &str = "PolicyChange.bot_check_loosened";

/// The change a Matter connection that now lets in test devices is.
pub const MATTER_TEST_DEVICES: &str = "PolicyChange.matter_test_devices";

/// The setting that lets them in.
pub const TEST_DEVICES: &str = "test_devices";

/// The setting that lets it.
pub const PASS_WHEN_UNREACHABLE: &str = "pass_when_unreachable";

/// The access record's `bot_check <connection>` heading in `text`.
fn now_bot_check_heading(text: &str) -> Option<String> {
    entries(text, &format::ACCESS)
        .into_iter()
        .find(|entry| entry.heading.starts_with("bot_check "))
        .map(|entry| entry.heading)
}

// --- outside hosts, packages and domains ------------------------------------

/// What a change to the outside hosts needs: every host a connection
/// reaches that it didn't, a new connection's included (Richard,
/// 2026-10-30), named by its connection.
pub fn network(path: &str, before: &str, after: &str, out: &mut Vec<Need>) {
    let hosts = |text: &str| -> BTreeMap<String, BTreeSet<String>> {
        entries(text, &format::NETWORK)
            .into_iter()
            .filter_map(|entry| {
                let connection = entry.heading.strip_prefix("connection ")?.to_string();
                let hosts = entry
                    .members
                    .iter()
                    .filter_map(|m| m.line.strip_prefix("host ").map(str::to_string))
                    .collect();
                Some((connection, hosts))
            })
            .collect()
    };
    // Each connection's service images (chunk K11): one new, or another
    // than the before side's, waits for a person before it runs.
    let images = |text: &str| -> BTreeMap<String, BTreeSet<String>> {
        entries(text, &format::NETWORK)
            .into_iter()
            .filter_map(|entry| {
                let connection = entry.heading.strip_prefix("connection ")?.to_string();
                let images = entry
                    .members
                    .iter()
                    .filter_map(|m| m.line.strip_prefix("service ").map(str::to_string))
                    .collect();
                Some((connection, images))
            })
            .collect()
    };
    let ran = images(before);
    let reaching = hosts(after);
    for (connection, now) in images(after) {
        let new: Vec<&String> = now
            .iter()
            .filter(|image| ran.get(&connection).is_none_or(|was| !was.contains(*image)))
            .collect();
        let Some(image) = new.first() else {
            continue;
        };
        let granted: Vec<String> = reaching
            .get(&connection)
            .map(|hosts| hosts.iter().map(|host| format!("`{host}`")).collect())
            .unwrap_or_default();
        let reach = match granted.as_slice() {
            [] => "which reaches no outside host".to_string(),
            [one] => format!("which may reach {one}"),
            [rest @ .., last] => format!("which may reach {} and {last}", rest.join(", ")),
        };
        out.push(Need {
            said: format!("`{connection}` runs a new image, `{image}`, {reach}"),
            subject: connection.clone(),
            change: "PackageChange.service_image".to_string(),
            family: Family::Network,
            path: path.to_string(),
            heading: Some(format!("connection {connection}")),
            who: Vec::new(),
        });
    }
    let was = hosts(before);
    for (connection, now) in hosts(after) {
        if added(was.get(&connection), &now) {
            let new: Vec<String> = now
                .iter()
                .filter(|host| was.get(&connection).is_none_or(|was| !was.contains(*host)))
                .map(|host| format!("`{host}`"))
                .collect();
            let hosts = match new.as_slice() {
                [one] => one.clone(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => "a host it couldn't".to_string(),
            };
            out.push(Need {
                said: format!("connection `{connection}` can now reach {hosts}"),
                subject: connection.clone(),
                change: "NetworkChange.host_added".to_string(),
                family: Family::Network,
                path: path.to_string(),
                heading: Some(format!("connection {connection}")),
                who: Vec::new(),
            });
        }
    }
    // A connection that now makes Jadpo its Thread network's border router
    // (area 11, "Jadpo as a border router"; chunk MT16).
    let was = border_routers(before);
    for connection in border_routers(after).difference(&was) {
        out.push(Need {
            said: format!(
                "connection `{connection}` now makes Jadpo a border router, which routes between its Thread network and the local network"
            ),
            subject: connection.clone(),
            change: BORDER_ROUTER.to_string(),
            family: Family::Network,
            path: path.to_string(),
            heading: Some(format!("connection {connection}")),
            who: Vec::new(),
        });
    }
}

/// The connections of the network record's `text` that make Jadpo a border
/// router.
fn border_routers(text: &str) -> BTreeSet<String> {
    entries(text, &format::NETWORK)
        .into_iter()
        .filter(|entry| {
            let mut lines = entry.members.iter().map(|member| member.line.as_str());
            lines.any(|line| line == super::network::BORDER_ROUTER)
        })
        .filter_map(|entry| Some(entry.heading.strip_prefix("connection ")?.to_string()))
        .collect()
}

/// The change a connection that now makes Jadpo a border router is.
pub const BORDER_ROUTER: &str = "NetworkChange.border_router";

/// What the access record's `own_source` lines say.
fn own_source_lines(text: &str) -> Vec<String> {
    entries(text, &format::ACCESS)
        .into_iter()
        .filter_map(|entry| {
            entry
                .heading
                .strip_prefix("own_source ")
                .map(str::to_string)
        })
        .collect()
}

/// An own source added or widened (area 11, "Installing safely"): an entry
/// that lets in a repository the before side's list didn't. Removing one,
/// or narrowing one, lets nothing new in and needs nothing. A before side
/// with no access record had no list, so its first entry needs a person
/// like any other.
pub fn own_source_needs(path: &str, before: &str, after: &str, out: &mut Vec<Need>) {
    let was = own_source_lines(before);
    for entry in own_source_lines(after) {
        if !crate::own_sources::covers(&was, &entry) {
            need(
                out,
                Family::Access,
                path,
                Some(&format!("own_source {entry}")),
                format!("\"{entry}\""),
                "PolicyChange.own_source_added",
            );
        }
    }
}

/// A third party's package installed from git (area 11, "Publisher
/// trust"): a package locked from a git repository it wasn't locked from
/// before, unless the repository is under one of `own`, today's
/// `own_sources:`. A package moved to another repository is new code from
/// someone new, so it counts as much as one new to git. A before side with
/// no lock had no packages, so its first needs a person like any other.
pub fn lock(path: &str, before: &str, after: &str, own: &[String], out: &mut Vec<Need>) {
    let from_git = |text: &str| -> BTreeMap<String, String> {
        jadpo_db::parse_lock(&format::normalise(text))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|locked| match locked.source {
                jadpo_db::Source::Git { repository, .. } => Some((locked.package, repository)),
                _ => None,
            })
            .collect()
    };
    let was = from_git(before);
    for (package, repository) in from_git(after) {
        if was.get(&package) != Some(&repository)
            && crate::own_sources::covering(own, &repository).is_none()
        {
            out.push(Need {
                heading: Some(format!("package {package}")),
                said: super::words::said(&Family::Lock, &package, "PackageChange.git_source"),
                subject: package,
                change: "PackageChange.git_source".to_string(),
                family: Family::Lock,
                path: path.to_string(),
                who: Vec::new(),
            });
        }
    }
}

/// A domain created or renamed (area 1, "Domains"): its folder wasn't
/// there before, and its born name, `born` gives it, was no domain's
/// there (`before_born`) or was one's.
pub fn domains(
    before: &BTreeSet<String>,
    before_born: impl Fn(&str) -> String,
    after: &BTreeSet<String>,
    born: impl Fn(&str) -> String,
    out: &mut Vec<Need>,
) {
    let was: BTreeSet<String> = before.iter().map(|domain| before_born(domain)).collect();
    for domain in after.difference(before) {
        let renamed = was.contains(&born(domain));
        need(
            out,
            Family::Domains,
            &format!("domains/{domain}"),
            None,
            domain.clone(),
            if renamed {
                "DomainChange.renamed"
            } else {
                "DomainChange.created"
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: &Kind, from: &str, body: &str) -> String {
        format!("{}{body}", format::header(kind, from))
    }

    fn api_needs(before: &str, after: &str) -> Vec<(String, String)> {
        let from = "the routes of API main";
        let mut out = Vec::new();
        api(
            "main",
            "api/main.jadpo_record",
            &record(&format::API, from, before),
            Some(&record(&format::API, from, after)),
            &mut out,
        );
        out.into_iter().map(|n| (n.subject, n.change)).collect()
    }

    const TODOS: &str = "
GET /todos/{todo_id: Uuid}
    output TodoView
    status 200

POST /todos
    input CreateTodo (body)
    output TodoView
    status 201
    fails todo_locked

input CreateTodo
    title: Text { min_length: 1, max_length: 200 }

output TodoView
    id: Uuid
    priority: Int
    title: Text { min_length: 1, max_length: 200 }

failure todo_locked
    status 409
";

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn removing_an_output_field_needs_a_person() {
        let after = TODOS.replace("    priority: Int\n", "");
        assert_eq!(
            api_needs(TODOS, &after),
            pairs(&[("main.TodoView.priority", "ApiChange.output_field_removed")])
        );
    }

    #[test]
    fn adding_only_needs_no_one() {
        let after = TODOS
            .replace("    priority: Int\n", "    priority: Int\n    tags: Text?\n")
            .replace("    title: Text { min_length: 1, max_length: 200 }\n\noutput", "    note: Text optional\n    title: Text { min_length: 1, max_length: 300 }\n\noutput");
        assert_eq!(api_needs(TODOS, &after), Vec::<(String, String)>::new());
    }

    #[test]
    fn breaking_changes_are_each_named() {
        let after = TODOS
            .replace("GET /todos/{todo_id: Uuid}\n    output TodoView\n    status 200\n\n", "")
            .replace("input CreateTodo\n    title: Text { min_length: 1, max_length: 200 }", "input CreateTodo\n    due: Date\n    title: Text { min_length: 3, max_length: 200 }")
            .replace("    priority: Int\n", "    priority: Text\n")
            .replace("    status 409\n", "    status 423\n");
        assert_eq!(
            api_needs(TODOS, &after),
            pairs(&[
                (
                    "\"main GET /todos/{todo_id: Uuid}\"",
                    "ApiChange.route_removed"
                ),
                ("main.CreateTodo.due", "ApiChange.input_field_required"),
                ("main.CreateTodo.title", "ApiChange.rule_tightened"),
                ("main.TodoView.priority", "ApiChange.output_field_retyped"),
                ("main.todo_locked", "ApiChange.failure_changed"),
            ])
        );
    }

    #[test]
    fn a_change_to_what_a_route_sends_is_a_break() {
        let raw = |media: &str| {
            TODOS.replace(
                "GET /todos/{todo_id: Uuid}\n    output TodoView\n",
                &format!("GET /todos/{{todo_id: Uuid}}\n    output TodoView\n    sends {media}\n"),
            )
        };
        let changed = pairs(&[(
            "\"main GET /todos/{todo_id: Uuid}\"",
            "ApiChange.media_type_changed",
        )]);
        assert_eq!(api_needs(TODOS, &raw("application/x-tar")), changed);
        assert_eq!(api_needs(&raw("application/x-tar"), TODOS), changed);
        assert_eq!(
            api_needs(&raw("application/x-tar"), &raw("application/gzip")),
            changed
        );
        assert_eq!(
            api_needs(&raw("application/x-tar"), &raw("application/x-tar")),
            pairs(&[])
        );
    }

    const SOCKETS: &str = "
WEBSOCKET /lamps/{lamp: Uuid}/live
    input LampReport
    output LampState

input LampReport
    on: Bool

output LampState
    on: Bool
    reports: Int
";

    /// A socket's messages and replies are classified as a route's input
    /// and output are (area 7, "OpenAPI, the record and the client").
    #[test]
    fn a_change_to_a_sockets_messages_or_replies_is_a_break() {
        let after = SOCKETS
            .replace(
                "    on: Bool

output",
                "    level: Int
    on: Bool

output",
            )
            .replace(
                "    reports: Int
",
                "",
            );
        assert_eq!(
            api_needs(SOCKETS, &after),
            pairs(&[
                ("main.LampReport.level", "ApiChange.input_field_required"),
                ("main.LampState.reports", "ApiChange.output_field_removed"),
            ])
        );
        let gone = SOCKETS.replace(
            "WEBSOCKET /lamps/{lamp: Uuid}/live\n    input LampReport\n    output LampState\n\n",
            "",
        );
        assert_eq!(
            api_needs(SOCKETS, &gone),
            pairs(&[(
                "\"main WEBSOCKET /lamps/{lamp: Uuid}/live\"",
                "ApiChange.route_removed"
            )])
        );
    }

    #[test]
    fn a_route_made_public_is_a_policy_change() {
        let after = TODOS.replace("POST /todos\n", "POST /todos\n    authentication none\n");
        assert_eq!(
            api_needs(TODOS, &after),
            pairs(&[("\"main POST /todos\"", "PolicyChange.route_public")])
        );
    }

    /// A client that sends no body still may once a route takes an input
    /// none of whose fields must be sent, since a blank body reads as `{}`;
    /// a field it must send, `none` or not, breaks it (area 7, "A request
    /// with no body"; chunk 10.7b).
    #[test]
    fn an_input_needs_a_person_only_when_it_gains_a_field_clients_must_send() {
        let solve = |fields: Option<&str>| {
            let route = "POST /todos/{todo_id: Uuid}/solve\n";
            match fields {
                None => format!("{TODOS}\n{route}    status 204\n"),
                Some(fields) => format!(
                    "{TODOS}\n{route}    input SolveTodo (body)\n    status 204\n\ninput SolveTodo\n{fields}"
                ),
            }
        };
        let none = Vec::<(String, String)>::new();
        let required = |field: &str| {
            vec![(
                format!("main.SolveTodo.{field}"),
                "ApiChange.input_field_required".to_string(),
            )]
        };
        let note = "    note: Text optional\n";
        // A route that had no input.
        assert_eq!(api_needs(&solve(None), &solve(Some(note))), none);
        assert_eq!(
            api_needs(&solve(None), &solve(Some("    note: Text default none\n"))),
            none
        );
        assert_eq!(
            api_needs(&solve(None), &solve(Some("    note: Text\n"))),
            required("note")
        );
        assert_eq!(
            api_needs(&solve(None), &solve(Some("    assignee_id: Uuid?\n"))),
            required("assignee_id")
        );
        // An input that had only optional fields.
        let with = |more: &str| solve(Some(&format!("{more}{note}")));
        assert_eq!(
            api_needs(&solve(Some(note)), &with("    kind: Text optional\n")),
            none
        );
        assert_eq!(
            api_needs(&solve(Some(note)), &with("    kind: Text\n")),
            required("kind")
        );
        assert_eq!(
            api_needs(&solve(Some(note)), &with("    assignee_id: Uuid?\n")),
            required("assignee_id")
        );
        // An optional field clients must now send, if only as `null`.
        assert_eq!(
            api_needs(&solve(Some(note)), &solve(Some("    note: Text?\n"))),
            pairs(&[("main.SolveTodo.note", "ApiChange.rule_tightened")])
        );
    }

    /// A route that stops asking for the person's passkey needs a person;
    /// one that starts asking needs no one (area 8).
    #[test]
    fn a_route_no_longer_confirmed_is_a_policy_change() {
        let confirmed = TODOS.replace(
            "POST /todos\n    input",
            "POST /todos\n    confirm passkey\n    input",
        );
        assert_eq!(
            api_needs(&confirmed, TODOS),
            pairs(&[("\"main POST /todos\"", "PolicyChange.confirmation_removed")])
        );
        assert_eq!(api_needs(TODOS, &confirmed), Vec::<(String, String)>::new());
    }

    /// A route, or an API, whose rate limits are turned off needs a
    /// person, a new route among them; putting a limit back needs no one
    /// (area 16, "Turning a limit off").
    #[test]
    fn turning_a_rate_limit_off_is_a_policy_change() {
        let off = TODOS.replace(
            "POST /todos\n    input",
            "POST /todos\n    rate_limit none\n    input",
        );
        assert_eq!(
            api_needs(TODOS, &off),
            pairs(&[("\"main POST /todos\"", "PolicyChange.rate_limit_removed")])
        );
        assert_eq!(api_needs(&off, TODOS), Vec::<(String, String)>::new());
        let added = format!("{TODOS}\nPOST /restocks\n    rate_limit none\n    status 202\n");
        assert_eq!(
            api_needs(TODOS, &added),
            pairs(&[("\"main POST /restocks\"", "PolicyChange.rate_limit_removed")])
        );
        let api_off = format!("\napi main\n    rate_limit none\n{TODOS}");
        assert_eq!(
            api_needs(TODOS, &api_off),
            pairs(&[("main", "PolicyChange.rate_limit_removed")])
        );
        assert_eq!(api_needs(&api_off, TODOS), Vec::<(String, String)>::new());
    }

    #[test]
    fn types_are_compared_by_what_they_allow() {
        let cmp = |a: &str, b: &str| compare(&shape(a), &shape(b));
        assert_eq!(
            cmp("Text { max_length: 200 }", "Text { max_length: 100 }"),
            Cmp::Narrower
        );
        assert_eq!(cmp("Text { max_length: 200 }", "Text"), Cmp::Wider);
        assert_eq!(cmp("Int", "Int { min: 0 }"), Cmp::Narrower);
        assert_eq!(cmp("Uuid?", "Uuid"), Cmp::Narrower);
        assert_eq!(cmp("Uuid", "Text"), Cmp::Different);
        assert_eq!(
            cmp(
                "Text { min_length: 1, max_length: 200 }",
                "Text { min_length: 2, max_length: 300 }"
            ),
            Cmp::Different
        );
        assert_eq!(
            cmp("Duration { max: 1h }", "Duration { max: 2h }"),
            Cmp::Wider
        );
    }

    fn access_record(body: &str) -> String {
        record(&format::ACCESS, format::ACCESS_FROM, body)
    }

    fn widenings(before: &str, after: &str) -> Vec<(String, String)> {
        widenings_where(before, after, &|_| true)
    }

    fn widenings_where(
        before: &str,
        after: &str,
        exists: &dyn Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        access_needs(
            "access.jadpo_record",
            &access_record(before),
            &access_record(after),
            exists,
            &mut out,
        );
        out.into_iter().map(|n| (n.subject, n.change)).collect()
    }

    const LIBRARY: &str = "
tenant Branch

entity library.Book
    create StaffRole.librarian
    read Access.authenticated
    tenant branch_id

field library.Book.cost
    read StaffRole.librarian

action lending.borrow_book
    who Access.authenticated

query catalogue.staff_books
    who StaffRole.librarian

sign_in magic_link
    code_attempts: 5
    expires_after: 15m
    failed_codes_per_day: 20
";

    const SCOPED: &str = r#"
scopes external_token
    scope notes_read "notes:read"
    scope notes_write "notes.write"

entity notes.Note
    create writer_id
    read writer_id
    delete writer_id
    scope create OAuthScope.notes_write
    scope read OAuthScope.notes_read
"#;

    #[test]
    fn loosening_scopes_needs_a_person_and_narrowing_them_none() {
        let loosened = |after: &str| widenings(SCOPED, after);
        // External tokens no longer narrowed at all.
        assert_eq!(
            loosened(&SCOPED.replace(
                "scopes external_token\n    scope notes_read \"notes:read\"\n    scope notes_write \"notes.write\"\n\n",
                ""
            )),
            pairs(&[("external_token", "PolicyChange.scopes_loosened")])
        );
        // A scope reading another scope-token.
        assert_eq!(
            loosened(&SCOPED.replace("\"notes:read\"", "\"notes\"")),
            pairs(&[("OAuthScope.notes_read", "PolicyChange.scopes_loosened")])
        );
        // An effect that was refused to every narrowed token now naming a
        // scope, and one now naming another.
        assert_eq!(
            loosened(&SCOPED.replace(
                "    scope read OAuthScope.notes_read\n",
                "    scope delete OAuthScope.notes_write\n    scope read OAuthScope.notes_write\n"
            )),
            pairs(&[
                ("notes.Note.delete", "PolicyChange.scopes_loosened"),
                ("notes.Note.read", "PolicyChange.scopes_loosened"),
            ])
        );
        // Narrowing needs no one: a scope removed from an effect, a scope
        // declared that nothing names yet, or another removed, and an app
        // that narrows its tokens for the first time.
        for narrower in [
            SCOPED.replace("    scope read OAuthScope.notes_read\n", ""),
            SCOPED.replace(
                "    scope notes_write \"notes.write\"\n",
                "    scope notes_write \"notes.write\"\n    scope notes_admin \"notes:admin\"\n",
            ),
            SCOPED.replace("    scope notes_write \"notes.write\"\n", ""),
        ] {
            assert_eq!(
                loosened(&narrower),
                Vec::<(String, String)>::new(),
                "{narrower}"
            );
        }
        let unscoped = "
entity notes.Note
    create writer_id
    read writer_id
    delete writer_id
";
        assert_eq!(widenings(unscoped, SCOPED), Vec::<(String, String)>::new());
    }

    const SET_BY: &str = "
entity todo.Todo
    create owner_id
    read owner_id
    update owner_id

field todo.Todo.created_at
    generated

field todo.Todo.reference
    read owner_id
    immutable
";

    #[test]
    fn letting_callers_set_a_field_the_store_sets_or_that_never_changes_needs_a_person() {
        // `generated:` gone from a field that is still there (chunk 10.4b).
        assert_eq!(
            widenings(
                SET_BY,
                &SET_BY.replace("field todo.Todo.created_at\n    generated\n\n", "")
            ),
            pairs(&[("todo.Todo.created_at", "PolicyChange.restriction_removed")])
        );
        // `immutable: true` gone, its own `read:` kept.
        assert_eq!(
            widenings(SET_BY, &SET_BY.replace("    immutable\n", "")),
            pairs(&[("todo.Todo.reference", "PolicyChange.restriction_removed")])
        );
        // A field removed altogether widens nothing.
        assert_eq!(
            widenings_where(
                SET_BY,
                &SET_BY.replace("field todo.Todo.created_at\n    generated\n\n", ""),
                &|field| field != "todo.Todo.created_at"
            ),
            Vec::<(String, String)>::new()
        );
        // A field newly generated or immutable narrows.
        assert_eq!(
            widenings(&SET_BY.replace("    immutable\n", ""), SET_BY),
            Vec::<(String, String)>::new()
        );
    }

    #[test]
    fn letting_a_create_give_its_id_needs_a_person() {
        // An `id` made `supplied: true` on an entity there before (chunk
        // F2): callers choose a new record's id, which only the store did.
        let supplied = format!("{SET_BY}\nfield todo.Todo.id\n    supplied\n");
        assert_eq!(
            widenings(SET_BY, &supplied),
            pairs(&[("todo.Todo.id", "PolicyChange.restriction_removed")])
        );
        // A new entity's needs no one, nor does taking it away.
        let new_entity = "
entity todo.Note
    create Access.public

field todo.Note.id
    supplied
";
        assert_eq!(
            widenings(SET_BY, &format!("{SET_BY}{new_entity}")),
            Vec::<(String, String)>::new()
        );
        assert_eq!(widenings(&supplied, SET_BY), Vec::<(String, String)>::new());
    }

    #[test]
    fn every_widening_needs_a_person() {
        let after = LIBRARY
            .replace("    read Access.authenticated\n", "    read Access.authenticated\n    read Access.public\n")
            .replace("    tenant branch_id\n", "    shared\n")
            .replace("field library.Book.cost\n    read StaffRole.librarian\n\n", "")
            .replace("query catalogue.staff_books\n    who StaffRole.librarian\n\n", "")
            .replace("    expires_after: 15m\n", "    expires_after: 2h\n")
            .replace("\nsign_in", "\naction lending.renew_loan\n    who Access.authenticated\n\ndecline policy.call_ungranted lending.borrow_book\n\nsign_in");
        assert_eq!(
            widenings(LIBRARY, &after),
            pairs(&[
                ("library.Book.read", "PolicyChange.widened"),
                ("library.Book", "PolicyChange.tenancy_loosened"),
                ("library.Book.cost", "PolicyChange.restriction_removed"),
                ("lending.renew_loan", "PolicyChange.listing_added"),
                ("catalogue.staff_books", "PolicyChange.listing_removed"),
                (
                    "lending.borrow_book",
                    "PolicyChange.call_ungranted_declined"
                ),
                ("magic_link.expires_after", "PolicyChange.sign_in_loosened"),
            ])
        );
    }

    #[test]
    fn narrowing_needs_no_one() {
        let after = LIBRARY
            .replace("    create StaffRole.librarian\n", "")
            .replace("    expires_after: 15m\n", "    expires_after: 1h\n")
            .replace("\nsign_in", "\nquery catalogue.new_books\n    who Access.authenticated\n\nsign_in")
            .replace("\nfield library.Book.cost", "\nentity library.Shelf\n    read Access.authenticated\n    tenant branch_id\n\nfield library.Book.cost");
        assert_eq!(widenings(LIBRARY, &after), Vec::<(String, String)>::new());
    }

    /// A Matter connection that now lets in test devices needs a person,
    /// named by the connection (area 11, "Test devices"; chunk MT2);
    /// one that stops letting them in, or one that never did, needs no
    /// one.
    #[test]
    fn letting_in_matter_test_devices_needs_a_person() {
        let closed = format!("{LIBRARY}\nmatter home\n    test_devices: false\n");
        let open = closed.replace("test_devices: false", "test_devices: true");
        assert_eq!(
            widenings(&closed, &open),
            pairs(&[("home", MATTER_TEST_DEVICES)])
        );
        assert_eq!(
            widenings(LIBRARY, &open),
            pairs(&[("home", MATTER_TEST_DEVICES)])
        );
        assert_eq!(widenings(&open, &closed), Vec::<(String, String)>::new());
        assert_eq!(widenings(&open, &open), Vec::<(String, String)>::new());
        assert_eq!(widenings(LIBRARY, &closed), Vec::<(String, String)>::new());
    }

    /// A connection that now makes Jadpo a border router needs a person,
    /// a new connection's included (area 11, "Jadpo as a border router";
    /// chunk MT16); one that stops, or one that already did, needs no one.
    #[test]
    fn a_border_router_needs_a_person() {
        const NONE: &str = "// Generated by Jadpo from the hosts the app can reach; update it with `jadpo records update`, never by hand.\nrecord network 1\n";
        let routes =
            format!("{NONE}\nconnection home\n    for Matter devices\n    border_router true\n");
        let without = routes.replace("    border_router true\n", "");
        let needed = |before: &str, after: &str| {
            let mut out = Vec::new();
            network("network.jadpo_record", before, after, &mut out);
            let named = |need: Need| (need.subject, need.change);
            out.into_iter().map(named).collect::<Vec<_>>()
        };
        for before in ["", NONE, &without] {
            assert_eq!(needed(before, &routes), pairs(&[("home", BORDER_ROUTER)]));
        }
        for (before, after) in [(&routes, &routes), (&routes, &without)] {
            assert_eq!(needed(before, after), Vec::<(String, String)>::new());
        }
    }

    /// A `when:` added to an entry already there narrows it; one removed
    /// or changed, or another record's grant added, needs a person (chunk
    /// F6).
    #[test]
    fn a_grants_condition_narrows_when_added_and_widens_otherwise() {
        let conditional = LIBRARY.replace(
            "    read Access.authenticated\n",
            "    read Access.authenticated(when: shelved == true)\n",
        );
        assert_eq!(widenings(LIBRARY, &conditional), pairs(&[]));
        assert_eq!(
            widenings(&conditional, LIBRARY),
            pairs(&[("library.Book.read", "PolicyChange.widened")])
        );
        let changed = conditional.replace("shelved == true", "shelved == false");
        assert_eq!(
            widenings(&conditional, &changed),
            pairs(&[("library.Book.read", "PolicyChange.widened")])
        );
        let hop = LIBRARY.replace(
            "    create StaffRole.librarian\n",
            "    create StaffRole.librarian\n    update Shelf.update(shelf_id)\n",
        );
        assert_eq!(
            widenings(LIBRARY, &hop),
            pairs(&[("library.Book.update", "PolicyChange.widened")])
        );
    }

    #[test]
    fn an_entry_without_its_condition_is_read_from_its_text() {
        assert_eq!(
            unconditional("Access.authenticated(when: sharing == Sharing.household)").as_deref(),
            Some("Access.authenticated")
        );
        assert_eq!(
            unconditional("ListRole.reader(list_id, when: open == true)").as_deref(),
            Some("ListRole.reader(list_id)")
        );
        assert_eq!(unconditional("ShoppingList.read(list_id)"), None);
        assert_eq!(unconditional("owner_id"), None);
    }

    /// Any change to how a role must be signed in to needs a person,
    /// tighter or looser, and so does a role's line added or removed
    /// (Richard, 2026-10-31).
    #[test]
    fn every_change_to_a_roles_requirement_needs_a_person() {
        let roles = "
role desk.StaffRole.admin
    sign_in SignInMethod.google
    strength AuthenticationStrength.multi_factor

role desk.StaffRole.front_desk
    sign_in SignInMethod.google
";
        let before = format!("{LIBRARY}{roles}");
        let looser = before.replace("    strength AuthenticationStrength.multi_factor\n", "");
        let tighter = before.replace(
            "role desk.StaffRole.front_desk\n    sign_in SignInMethod.google\n",
            "role desk.StaffRole.front_desk\n    sign_in SignInMethod.google\n    strength AuthenticationStrength.multi_factor\n",
        );
        let added = format!("{before}\nrole desk.StaffRole.porter\n");
        let removed = before.replace(
            "\nrole desk.StaffRole.front_desk\n    sign_in SignInMethod.google\n",
            "",
        );
        for (after, role) in [
            (&looser, "desk.StaffRole.admin"),
            (&tighter, "desk.StaffRole.front_desk"),
            (&added, "desk.StaffRole.porter"),
            (&removed, "desk.StaffRole.front_desk"),
        ] {
            assert_eq!(
                widenings(&before, after),
                pairs(&[(role, "PolicyChange.role_requirements_changed")]),
                "{after}"
            );
        }
        assert_eq!(widenings(&before, &before), Vec::<(String, String)>::new());
    }
}
