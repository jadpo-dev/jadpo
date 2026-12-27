//! An MQTT connection's entry in `receiving:` (area 11, "The MQTT
//! driver", "Receiving"; chunk WS5): `topics:` maps each topic filter
//! Jadpo subscribes to onto the events its messages are, each filter a
//! queue of its own: `events:`, `type_at:` and `id_at:` as a queue gives
//! them, `payload_field:` for a bare payload, `qos:` and `retained:`.
//!
//! Each of these is `receiving.invalid`: a filter with `#` anywhere but
//! alone in its last level, or a wildcard or `{name}` sharing a level with
//! other characters; a `{name}` or `payload_field:` that isn't a field of
//! every event the filter lists; a filter with `payload_field:` whose
//! events require a field neither it nor the topic gives; two filters one
//! topic could match; and `$share/`.

use std::collections::BTreeMap;

use jadpo_diag::{Decider, Diagnostic, Span, nearest, rule};
use jadpo_std::mqtt::{Level, LevelProblem};
use jadpo_syntax::ast::{self, AstNode};

use super::{MqttFilterModel, QueueEventModel, QueueModel, Reader, SourceModel, place_ok};
use crate::tree::{self, name_text, node_span};
use crate::types::Const;

/// What one topic filter holds under `topics:`.
pub const FILTER_KEYS: [&str; 6] = [
    "events",
    "type_at",
    "id_at",
    "payload_field",
    "qos",
    "retained",
];

const REASON: &str = "An MQTT connection's entry in `receiving:` gives `topics:`, mapping each topic filter Jadpo subscribes to onto the events its messages are: `/` between levels, `+` for any one level, `#` alone as the last for any number, and `{name}` for one level put in the field `name` of every event it lists. Each filter gives `events:`, `type_at:` where its messages are of several kinds, `id_at:` for a device that sends an id, `payload_field:` for a bare payload, `qos:`, 0, 1 or 2, and `retained: false` to skip the message a broker keeps on a topic. No two filters may match one topic, so each message belongs to exactly one.";

/// A topic filter or topic written as a key of `topics:`: quoted, as
/// `"zigbee2mqtt/{device}"`, or a plain name.
pub(crate) fn keyed(list: Option<ast::MemberList>) -> Vec<(String, ast::MemberKey, ast::Member)> {
    list.into_iter()
        .flat_map(|list| list.member_items())
        .filter_map(|item| match item {
            ast::MemberItem::Member(member) => {
                let key = member.member_key()?;
                let text = match key.string_token() {
                    Some(token) => crate::types::rules::unescape(token.text()),
                    None => key.syntax().text().to_string(),
                };
                Some((text, key, member))
            }
            _ => None,
        })
        .collect()
}

/// Why a topic filter or topic doesn't read, as a sentence and a label.
pub(crate) fn described(written: &str, problem: &LevelProblem) -> (String, &'static str) {
    match problem {
        LevelProblem::Empty => ("A topic is empty".to_string(), "empty"),
        LevelProblem::Rest => (
            format!("`{written}` has `#` somewhere but alone in its last level"),
            "`#` out of place",
        ),
        LevelProblem::Shared(level) => (
            format!(
                "`{written}`'s level `{level}` mixes a wildcard or `{{name}}` with other characters"
            ),
            "a level of its own",
        ),
        LevelProblem::Name(level) => (
            format!("`{written}`'s level `{level}` doesn't name a field"),
            "not a field's name",
        ),
        LevelProblem::Twice(name) => (
            format!("`{written}` puts two levels in `{name}`"),
            "named twice",
        ),
        LevelProblem::Wildcard => (
            format!("`{written}` holds a wildcard, and a message is published to one topic"),
            "a wildcard",
        ),
        LevelProblem::ShareGroup => (format!("`{written}` is a shared subscription"), "`$share/`"),
        LevelProblem::Null => (
            format!("`{written}` holds the null character, which no topic may"),
            "the null character",
        ),
    }
}

/// `qos:`, 0, 1 or 2, written out.
pub(crate) fn quality(value: &ast::Expr) -> Option<u8> {
    match Const::from_expr(value) {
        Const::Number {
            value,
            decimal: false,
        } if value.scale == 0 && (0..=2).contains(&value.mantissa) => {
            u8::try_from(value.mantissa).ok()
        }
        _ => None,
    }
}

impl Reader<'_, '_> {
    fn topic_invalid(&mut self, span: Span, message: String, label: &str, next: &str) {
        self.out.push(
            Diagnostic::new(&rule::RECEIVING_INVALID, message)
                .at(span, label.to_string())
                .reason(REASON)
                .next(next.to_string()),
        );
    }

    /// `<connection>: { topics: { "<filter>": { … } } }`: a queue for
    /// each filter.
    pub(super) fn topics(
        &mut self,
        name: &str,
        span: Span,
        entry: &ast::Member,
    ) -> Vec<QueueModel> {
        let Some(block) = entry.block() else {
            self.topic_invalid(
                self.span(entry),
                format!("`{name}` in `receiving:` isn't a block"),
                "not a block",
                "Write `<connection>: { topics: { \"<filter>\": { events: [<Event>] } } }`",
            );
            return Vec::new();
        };
        let mut topics = None;
        for (key, member) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            if written == "topics" {
                topics = Some(member);
                continue;
            }
            let next = if FILTER_KEYS.contains(&written.as_str()) {
                format!("Move `{written}:` into the topic filter it is for, under `topics:`")
            } else {
                format!("Remove `{written}:`")
            };
            self.topic_invalid(
                self.span(&key),
                format!("An MQTT connection in `receiving:` has no key `{written}:`"),
                "not under `topics:`",
                &next,
            );
        }
        let Some(topics) = topics else {
            self.topic_invalid(
                span,
                format!("`{name}` doesn't list the topic filters it subscribes to"),
                "no `topics:`",
                "Add `topics: { \"<filter>\": { events: [<Event>] } }`, each filter mapped to the events its messages are",
            );
            return Vec::new();
        };
        // The filters are read first, so a filter's own problem is
        // reported whatever the store; the store's is reported only when
        // they have none.
        let store = crate::webhooks::store(self.db, self.project);
        let found = self.out.len();
        let mut out = Vec::new();
        let mut read: Vec<(String, Vec<Level>)> = Vec::new();
        for (filter, key, member) in keyed(topics.block()) {
            let at = node_span(self.path, key.syntax());
            let levels = match jadpo_std::mqtt::levels(&filter) {
                Ok(levels) => levels,
                Err(problem) => {
                    let (message, label) = described(&filter, &problem);
                    let next = match problem {
                        LevelProblem::ShareGroup => {
                            "Subscribe to the topic itself: one server holds the connection, so its session needs no shared subscription"
                        }
                        LevelProblem::Name(_) | LevelProblem::Twice(_) => {
                            "Write `{name}` with the name of a field each listed event has, once in the filter"
                        }
                        _ => {
                            "Write `+` or `{name}` as a whole level, and `#` only alone as the last level"
                        }
                    };
                    self.topic_invalid(at, message, label, next);
                    continue;
                }
            };
            if let Some((first, _)) = read
                .iter()
                .find(|(_, known)| jadpo_std::mqtt::overlap(known, &levels))
            {
                let first = first.clone();
                self.topic_invalid(
                    at,
                    format!("`{filter}` and `{first}` could both match one topic"),
                    "overlaps another filter",
                    "Make the filters match different topics, so each message belongs to one filter and is kept once",
                );
                continue;
            }
            read.push((filter.clone(), levels.clone()));
            if let Some(queue) = self.filter(
                name,
                &filter,
                &levels,
                at,
                &member,
                store.as_deref().unwrap_or_default(),
            ) {
                out.push(queue);
            }
        }
        if store.is_none() {
            if self.out.len() == found {
                let databases = crate::data::connections(self.db, self.project).databases();
                let store = databases.first().cloned().unwrap_or_else(|| "main".into());
                self.out.push(
                    Diagnostic::new(
                        &rule::EVENT_STORE_REQUIRED,
                        format!("`{name}` receives a broker's messages but has no store to keep their events in"),
                    )
                    .at(span, "no outbox")
                    .reason("Each message's event is kept in the outbox until the app's subscribers have it, with what tells a repeat: in the store `events: { store: }` names, or the only store that holds the app's records.")
                    .next(format!(
                        "Add `events: {{ store: {store} }}` to `application {{ }}` in `app.jadpo`, naming a database that holds the app's records"
                    )),
                );
            }
            return Vec::new();
        }
        out
    }

    /// One filter's entry.
    fn filter(
        &mut self,
        name: &str,
        filter: &str,
        levels: &[Level],
        head: Span,
        member: &ast::Member,
        store: &str,
    ) -> Option<QueueModel> {
        let Some(block) = member.block() else {
            self.topic_invalid(
                self.span(member),
                format!("`{filter}` in `topics:` isn't a block"),
                "not a block",
                "Write `\"<filter>\": { events: [<Event>] }`",
            );
            return None;
        };
        let mut type_at = None;
        let mut id_at = None;
        let mut events = None;
        let mut listed = false;
        let mut payload_field: Option<(String, Span)> = None;
        let mut qos = 1;
        let mut retained = true;
        let mut ok = true;
        let mut placed: Vec<(String, Span)> = Vec::new();
        for (key, member) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            let at = self.span(&member);
            match written.as_str() {
                "type_at" | "id_at" => {
                    placed.push((written.clone(), node_span(self.path, key.syntax())));
                    match member.value().as_ref().map(Const::from_expr) {
                        Some(Const::Str(text)) if place_ok(&text) => {
                            if written == "type_at" {
                                type_at = Some(text);
                            } else {
                                id_at = Some(text);
                            }
                        }
                        _ => {
                            ok = false;
                            self.topic_invalid(
                                at,
                                format!("`{written}:` isn't a place in a message"),
                                "not a place",
                                &format!("Write the member's name as text, dotted for one inside another, such as `{written}: \"type\"`"),
                            );
                        }
                    }
                }
                "payload_field" => match member.value().as_ref().map(Const::from_expr) {
                    Some(Const::Str(text)) if !text.is_empty() => payload_field = Some((text, at)),
                    _ => {
                        ok = false;
                        self.topic_invalid(
                            at,
                            "`payload_field:` isn't a field's name".to_string(),
                            "not a name",
                            "Write the name of the field the whole payload is, such as `payload_field: \"state\"`",
                        );
                    }
                },
                "qos" => match member.value().as_ref().and_then(quality) {
                    Some(level) => qos = level,
                    None => {
                        ok = false;
                        self.topic_invalid(
                            at,
                            "`qos:` isn't a quality of service".to_string(),
                            "not 0, 1 or 2",
                            "Write `qos: 0`, `qos: 1` or `qos: 2`, or remove it for 1",
                        );
                    }
                },
                "retained" => match member.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(false)) => retained = false,
                    written => {
                        ok = false;
                        let default = written == Some(Const::Bool(true));
                        self.out.push(
                            Diagnostic::new(
                                &rule::RECEIVING_INVALID,
                                "`retained:` is written only as `false`".to_string(),
                            )
                            .at(
                                at,
                                if default {
                                    "the default already"
                                } else {
                                    "not `false`"
                                },
                            )
                            .reason(REASON)
                            .next_for(
                                if default {
                                    "Remove `retained: true`"
                                } else {
                                    "Write `retained: false`, or remove `retained:`"
                                },
                                if default {
                                    Decider::Agent
                                } else {
                                    Decider::Human
                                },
                            ),
                        );
                    }
                },
                "events" => {
                    listed = true;
                    events = self.events(&member, false);
                }
                other => {
                    ok = false;
                    let near = nearest(other, FILTER_KEYS.iter().copied());
                    self.topic_invalid(
                        self.span(&key),
                        format!("A topic filter in `receiving:` has no key `{other}:`"),
                        "not a filter's key",
                        &match near {
                            Some(near) => format!("Use `{near}:` instead of `{other}:`"),
                            None => format!("Remove `{other}:`"),
                        },
                    );
                }
            }
        }
        let Some(events) = events else {
            if ok && !listed {
                self.topic_invalid(
                    head,
                    format!("`{filter}` doesn't list the events its messages are"),
                    "no `events:`",
                    "Add `events: [<Event>]`, each an event the app declares or a package's public one",
                );
            }
            return None;
        };
        if !ok {
            return None;
        }
        if payload_field.is_some()
            && let Some((written, at)) = placed.first()
        {
            self.topic_invalid(
                at.clone(),
                format!("`{filter}` reads a bare payload, which holds no `{written}:`"),
                "beside `payload_field:`",
                &format!(
                    "Remove `{written}:`: with `payload_field:` the whole payload is one field"
                ),
            );
            return None;
        }
        if !self.typed(filter, head.clone(), &type_at, &events) {
            return None;
        }
        // Each `{name}` and `payload_field:` is a field of every event, and
        // with `payload_field:` the topic and payload give each field an
        // event requires.
        let given = jadpo_std::mqtt::fields(levels);
        for (event, at) in &events {
            let has = |field: &str| event.fields.iter().any(|(known, _)| known == field);
            if let Some(missing) = given.iter().find(|field| !has(field)) {
                self.topic_invalid(
                    head,
                    format!(
                        "`{filter}` puts a level in `{missing}`, which isn't a field of `{}`",
                        event.name
                    ),
                    &format!("no `{missing}` field"),
                    &format!(
                        "Name a field `{}` has, or add `{missing}` to it",
                        event.name
                    ),
                );
                return None;
            }
            if let Some((field, span)) = &payload_field {
                if !has(field) {
                    self.topic_invalid(
                        span.clone(),
                        format!(
                            "`payload_field:` names `{field}`, which isn't a field of `{}`",
                            event.name
                        ),
                        &format!("no `{field}` field"),
                        &format!("Name the field of `{}` the whole payload is", event.name),
                    );
                    return None;
                }
                if let Some((required, _)) = event.fields.iter().find(|(known, required)| {
                    *required && known != field && !given.contains(&known.as_str())
                }) {
                    self.topic_invalid(
                        at.clone(),
                        format!("`{}` requires `{required}`, which neither `{filter}` nor its payload gives", event.name),
                        "a field left out",
                        &format!("Add a `{{{required}}}` level to the filter, or read a JSON payload without `payload_field:`"),
                    );
                    return None;
                }
            }
        }
        Some(QueueModel {
            connection: name.to_string(),
            type_at,
            id_at: id_at.unwrap_or_default(),
            events: events.into_iter().map(|(event, _)| event).collect(),
            store: store.to_string(),
            source: SourceModel::Mqtt(MqttFilterModel {
                filter: filter.to_string(),
                qos,
                retained,
                payload_field: payload_field.map(|(field, _)| field),
            }),
        })
    }

    /// Whether a filter's events can be told apart: one event, or each
    /// with a `wire_name:` of its own matched against `type_at:`.
    fn typed(
        &mut self,
        filter: &str,
        head: Span,
        type_at: &Option<String>,
        events: &[(QueueEventModel, Span)],
    ) -> bool {
        match type_at {
            None if events.len() > 1 => {
                self.topic_invalid(
                    head,
                    format!(
                        "`{filter}` lists {} events but doesn't say where each message's type is",
                        events.len()
                    ),
                    "no `type_at:`",
                    "Add `type_at:` with the member holding each message's type, such as `type_at: \"type\"`",
                );
                false
            }
            None => true,
            Some(_) => {
                let mut seen: BTreeMap<String, String> = BTreeMap::new();
                for (event, at) in events {
                    let Some(wire_name) = &event.wire_name else {
                        self.topic_invalid(
                            at.clone(),
                            format!("`{}` doesn't give `wire_name:`", event.name),
                            "no `wire_name:`",
                            "Add `wire_name:` to the event with the type its messages carry, such as `wire_name: \"device.reported\"`",
                        );
                        return false;
                    };
                    if let Some(first) = seen.insert(wire_name.clone(), event.name.clone()) {
                        self.topic_invalid(
                            at.clone(),
                            format!("`{}` and `{first}` are both `{wire_name}`", event.name),
                            "named already",
                            &format!("Give `{}` a `wire_name:` of its own", event.name),
                        );
                        return false;
                    }
                }
                true
            }
        }
    }
}
