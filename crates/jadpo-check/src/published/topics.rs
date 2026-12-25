//! An MQTT connection's entry in `publishing:` (area 11, "The MQTT
//! driver", "Publishing"; chunk WS5): `topics:` maps each topic Jadpo
//! publishes to onto the events sent there, each event under one topic: a
//! `{name}` level filled from the event's field, `payload_field:` for a
//! payload that is one field alone, `qos:` and `retain:`.
//!
//! Each of these is `publishing.invalid`: a topic with `+` or `#`, an
//! event under two topics, a `{name}` or `payload_field:` that isn't a
//! field of every event the topic lists, a field neither gives beside
//! `payload_field:`, and a topic that a receiving filter of the same
//! connection matches, since the app would receive its own events back.

use jadpo_diag::{Decider, Diagnostic, Span, nearest, rule};
use jadpo_std::mqtt::Level;
use jadpo_syntax::ast::{self, AstNode};

use super::{PublishedEvent, PublishedTopic, Reader};
use crate::receiving::SourceModel;
use crate::receiving::topics::{described, keyed, quality};
use crate::tree::{self, name_text, node_span};
use crate::types::Const;

/// What one topic holds under `topics:`.
pub const TOPIC_KEYS: [&str; 4] = ["events", "payload_field", "qos", "retain"];

const REASON: &str = "An MQTT connection's entry in `publishing:` gives `topics:`, mapping each topic Jadpo publishes to onto the events sent there, each event under one topic: a `{name}` level is filled from the event's field of that name, and no topic has a wildcard. Each topic gives `events:`, `payload_field:` for a payload that is one field alone, every other field then in the topic, `qos:`, 0, 1 or 2, and `retain: true` for a topic that holds state. No receiving filter of the same connection may match a topic it publishes to, or the app would receive its own events back.";

impl Reader<'_, '_> {
    fn topic_invalid(&mut self, span: Span, message: String, label: &str, next: &str) {
        self.out.push(
            Diagnostic::new(&rule::PUBLISHING_INVALID, message)
                .at(span, label.to_string())
                .reason(REASON)
                .next(next.to_string()),
        );
    }

    /// `topics: { "<topic>": { … } }`: each topic, and every event they
    /// list, with where it is written.
    #[allow(clippy::type_complexity)]
    pub(super) fn topics(
        &mut self,
        name: &str,
        member: &ast::Member,
    ) -> Option<(Vec<PublishedTopic>, Vec<(PublishedEvent, Span)>)> {
        let Some(block) = member.block() else {
            self.topic_invalid(
                self.span(member),
                "`topics:` isn't a block".to_string(),
                "not a block",
                "Write `topics: { \"<topic>\": { events: [<Event>] } }`",
            );
            return None;
        };
        // What the connection receives: a topic it publishes to may match
        // none of it.
        let filters: Vec<(String, Vec<Level>)> = crate::receiving::receiving(self.db, self.project)
            .queues
            .iter()
            .filter(|queue| queue.connection == name)
            .filter_map(|queue| match &queue.source {
                SourceModel::Mqtt(filter) => jadpo_std::mqtt::levels(&filter.filter)
                    .ok()
                    .map(|levels| (filter.filter.clone(), levels)),
                _ => None,
            })
            .collect();
        let mut topics = Vec::new();
        let mut events: Vec<(PublishedEvent, Span)> = Vec::new();
        let mut ok = true;
        for (topic, key, entry) in keyed(Some(block)) {
            let at = node_span(self.path, key.syntax());
            match self.topic(&topic, at, &entry, &filters, &events) {
                Some((read, listed)) => {
                    topics.push(read);
                    events.extend(listed);
                }
                None => ok = false,
            }
        }
        if ok && topics.is_empty() {
            self.topic_invalid(
                self.span(member),
                "`topics:` lists no topic".to_string(),
                "empty",
                "List the topics it publishes to, or remove the connection from `publishing:`",
            );
            return None;
        }
        ok.then_some((topics, events))
    }

    /// One topic's entry.
    fn topic(
        &mut self,
        topic: &str,
        head: Span,
        entry: &ast::Member,
        filters: &[(String, Vec<Level>)],
        before: &[(PublishedEvent, Span)],
    ) -> Option<(PublishedTopic, Vec<(PublishedEvent, Span)>)> {
        let levels = match jadpo_std::mqtt::topic(topic) {
            Ok(levels) => levels,
            Err(problem) => {
                let (message, label) = described(topic, &problem);
                self.topic_invalid(
                    head,
                    message,
                    label,
                    "Write each level out, or as `{name}` filled from the event's field",
                );
                return None;
            }
        };
        // The topic as a filter matches it: each `{name}` any one level.
        let as_filter: Vec<Level> = levels
            .iter()
            .map(|level| match level {
                Level::Field(_) => Level::One,
                other => other.clone(),
            })
            .collect();
        if let Some((filter, _)) = filters
            .iter()
            .find(|(_, filter)| jadpo_std::mqtt::overlap(filter, &as_filter))
        {
            self.topic_invalid(
                head,
                format!("The connection receives `{filter}`, which matches `{topic}`"),
                "received back",
                "Publish to a topic none of the connection's receiving filters match, so the app never receives its own events back",
            );
            return None;
        }
        let Some(block) = entry.block() else {
            self.topic_invalid(
                self.span(entry),
                format!("`{topic}` in `topics:` isn't a block"),
                "not a block",
                "Write `\"<topic>\": { events: [<Event>] }`",
            );
            return None;
        };
        let mut events = None;
        let mut payload_field: Option<(String, Span)> = None;
        let mut qos = 1;
        let mut retain = false;
        let mut ok = true;
        for (key, member) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            let at = self.span(&member);
            match written.as_str() {
                "events" => events = self.events(&member),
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
                "retain" => match member.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(true)) => retain = true,
                    written => {
                        ok = false;
                        let default = written == Some(Const::Bool(false));
                        self.out.push(
                            Diagnostic::new(
                                &rule::PUBLISHING_INVALID,
                                "`retain:` is written only as `true`".to_string(),
                            )
                            .at(at, if default { "the default already" } else { "not `true`" })
                            .reason(REASON)
                            .next_for(
                                if default {
                                    "Remove `retain: false`"
                                } else {
                                    "Write `retain: true` for a topic that holds state, or remove `retain:`"
                                },
                                if default { Decider::Agent } else { Decider::Human },
                            ),
                        );
                    }
                },
                other => {
                    ok = false;
                    let near = nearest(other, TOPIC_KEYS.iter().copied());
                    self.topic_invalid(
                        self.span(&key),
                        format!("A topic in `publishing:` has no key `{other}:`"),
                        "not a topic's key",
                        &match near {
                            Some(near) => format!("Use `{near}:` instead of `{other}:`"),
                            None => format!("Remove `{other}:`"),
                        },
                    );
                }
            }
        }
        let Some(events) = events else {
            if ok {
                self.topic_invalid(
                    head,
                    format!("`{topic}` doesn't list the events published to it"),
                    "no `events:`",
                    "Add `events: [<Event>]`, each a `public` event of one of the app's domains or a device package's",
                );
            }
            return None;
        };
        if !ok {
            return None;
        }
        let given = jadpo_std::mqtt::fields(&levels);
        for (event, at) in &events {
            if before.iter().any(|(known, _)| known.key == event.key) {
                self.topic_invalid(
                    at.clone(),
                    format!("`{}` is published to two topics", event.name),
                    "under another topic already",
                    &format!("List `{}` under one topic", event.name),
                );
                return None;
            }
            let has = |field: &str| event.fields.iter().any(|known| known == field);
            if let Some(missing) = given.iter().find(|field| !has(field)) {
                self.topic_invalid(
                    head,
                    format!(
                        "`{topic}` fills a level from `{missing}`, which isn't a field of `{}`",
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
                if let Some(left) = event
                    .fields
                    .iter()
                    .find(|known| *known != field && !given.contains(&known.as_str()))
                {
                    self.topic_invalid(
                        at.clone(),
                        format!("`{}`'s `{left}` would be left out: neither `{topic}` nor its payload gives it", event.name),
                        "a field left out",
                        &format!("Add a `{{{left}}}` level to the topic, or publish the event's JSON without `payload_field:`"),
                    );
                    return None;
                }
            }
        }
        let read = PublishedTopic {
            topic: topic.to_string(),
            events: events.iter().map(|(event, _)| event.key.clone()).collect(),
            payload_field: payload_field.map(|(field, _)| field),
            qos,
            retain,
        };
        Some((read, events))
    }
}
