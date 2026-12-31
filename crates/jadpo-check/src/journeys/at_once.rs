//! `show_at_once:` (area 22, "Showing the result straight away"; chunk
//! PG20): what a row, a card or a page's record holds once a button has
//! worked, shown as it is pressed and put back if the server refuses. The
//! compiler holds it to the fields the page's route returns, and to the
//! stage the button's own action moves the record to.

use jadpo_diag::{Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode};

use super::Reader;
use super::button::{Moves, Page};
use crate::data::queries::Value;
use crate::lookups::Name;
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{Prim, Ty, TypeView, shown, transition_key};

/// What is shown as soon as a button is pressed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AtOnce {
    /// The fields that change, each with what it becomes.
    Fields(Vec<(String, Becomes)>),
    /// `Row.gone`: the row or the card isn't there any more.
    Gone,
}

/// What a field becomes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Becomes {
    Nothing,
    Bool(bool),
    /// A value of the field's enum.
    Variant(String),
}

const REASON: &str = "What a button shows at once is drawn before the server has answered, so it is fixed when the app is built: fields the page's route returns, each with the value it will have.";

impl Reader<'_> {
    /// `show_at_once:` on the button `name`; `beside` is an item it can't be
    /// with.
    pub(super) fn at_once(
        &mut self,
        name: &str,
        member: &ast::Member,
        key: &Span,
        page: &Page<'_>,
        beside: Option<&str>,
        action: Option<(&RouteModel, &Moves)>,
    ) -> Option<AtOnce> {
        if page.moving.is_some() {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` is on a journey, which shows only what has happened"),
                (key.clone(), "not on a journey"),
                "A journey's page says where something has got to, so it changes once the server has said so.",
                "Remove `show_at_once:`",
            );
            return None;
        }
        if let Some(item) = beside {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` shows its result at once, and has `{item}:`"),
                (key.clone(), "can't have both"),
                "Only a button that needs nothing but a press, and stays on its page, can show its result before the server has answered.",
                format!("Remove `{item}:`, or `show_at_once:`"),
            );
            return None;
        }
        let entries = tree::members(member.block());
        if entries.is_empty() {
            return self.gone(member, key, page);
        }
        let holds = self.lookup.fields(page.output).unwrap_or_default();
        let mut out: Vec<(String, Becomes)> = Vec::new();
        for (written, entry) in entries {
            let Some(field) = tree::name_text(&written) else {
                continue;
            };
            let span = self.span(&written);
            let found = holds.iter().find(|held| held.name == field);
            let Some(found) = found.filter(|_| !out.iter().any(|(held, _)| *held == field)) else {
                let near = nearest(&field, holds.iter().map(|held| held.name.as_str()));
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    match found {
                        Some(_) => format!("`{field}` is given twice"),
                        None => format!("`{}` has no `{field}`", page.output),
                    },
                    (span, "not another field"),
                    REASON,
                    match near.filter(|near| *near != field) {
                        Some(near) => format!("Use `{near}`"),
                        None => format!("Remove `{field}`"),
                    },
                );
                return None;
            };
            let value = entry.value();
            let span = value.as_ref().map_or(span, |value| self.span(value));
            let text = value.as_ref().map(|value| tree::written(value.syntax()));
            let text = text.unwrap_or_default();
            let may_be_none = matches!(found.declared, Ty::Nullable(_));
            let plain = found.declared.strip_nullable().clone();
            let values = self.plain_values(&plain);
            let mut fits: Vec<String> = match &values {
                Some((kind, all)) => all.iter().map(|one| format!("{kind}.{one}")).collect(),
                None if self.lookup.representation(&plain) == Some(Prim::Bool) => {
                    vec!["true".into(), "false".into()]
                }
                None => Vec::new(),
            };
            if may_be_none {
                fits.push("none".into());
            }
            // An enum may have been imported under another name.
            let named = value.as_ref().and_then(tree::dotted);
            let canonical = named.and_then(|(first, rest)| {
                let [variant] = rest.as_slice() else {
                    return None;
                };
                let kind = self.lookup.canonical_name(&tree::name_ref_text(&first)?);
                Some((kind, tree::name_ref_text(variant)?))
            });
            let becomes = match (text.as_str(), canonical, &values) {
                ("none", ..) if may_be_none => Some(Becomes::Nothing),
                ("true" | "false", _, None) if fits.contains(&text) => {
                    Some(Becomes::Bool(text == "true"))
                }
                (_, Some((kind, variant)), Some((own, all)))
                    if kind == *own && all.contains(&variant) =>
                {
                    Some(Becomes::Variant(variant))
                }
                _ => None,
            };
            let Some(becomes) = becomes else {
                let list: Vec<String> = fits.iter().map(|fit| format!("`{fit}`")).collect();
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{field}` can't become this at once"),
                    (span, "not a value it can be given here"),
                    REASON,
                    match list.is_empty() {
                        true => format!(
                            "Remove `{field}`: only a `Bool`, an enum or `none` can be shown at once"
                        ),
                        false => format!("Use {}", crate::or_list(&list)),
                    },
                );
                return None;
            };
            if let (Becomes::Variant(variant), Some((kind, _)), Some((route, moves))) =
                (&becomes, &values, action)
                && let Some(moved) = self.moves_to(kind, route, moves)
                && !moved.contains(variant)
            {
                let list: Vec<String> = moved.iter().map(|to| format!("`{kind}.{to}`")).collect();
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{name}` never makes it `{variant}`"),
                    (span, "not where it goes"),
                    &format!(
                        "`{}` moves the record on, so what is shown at once is the stage it moves to.",
                        route.label()
                    ),
                    format!("Use {}", crate::or_list(&list)),
                );
                return None;
            }
            out.push((field, becomes));
        }
        Some(AtOnce::Fields(out))
    }

    /// `show_at_once: Row.gone`, on a row or a card.
    fn gone(&mut self, member: &ast::Member, key: &Span, page: &Page<'_>) -> Option<AtOnce> {
        let value = member.value();
        let text = value.as_ref().map(|value| tree::written(value.syntax()));
        if page.row && text.as_deref() == Some("Row.gone") {
            return Some(AtOnce::Gone);
        }
        let span = value.map_or_else(|| key.clone(), |value| self.span(&value));
        self.report(
            &rule::JOURNEY_BUTTON_INVALID,
            "`show_at_once:` doesn't say what changes",
            (span, "nothing to show"),
            REASON,
            match page.row {
                true => "Write `show_at_once: { <field>: <value> }`, or `show_at_once: Row.gone` for a button that takes its row away",
                false => "Write `show_at_once: { <field>: <value> }`",
            },
        );
        None
    }

    /// The values of the enum `kind` that the transitions `route`'s action
    /// makes can leave its record at; `None` when nothing says.
    fn moves_to(&self, kind: &str, route: &RouteModel, moves: &Moves) -> Option<Vec<String>> {
        let registry = crate::graph::registry(self.db, self.project);
        for segment in &route.segments {
            let Segment::Param {
                ty: Ty::Field(entity, field),
                ..
            } = segment
            else {
                continue;
            };
            if !matches!(field.as_slice(), [id] if id == "id") {
                continue;
            }
            let name = Name::new(self.db, entity.clone());
            let model = crate::data::entity_model(self.db, self.project, name);
            let Some(lifecycle) = model.as_ref().and_then(|model| model.lifecycle.as_ref()) else {
                continue;
            };
            let mut to: Vec<String> = lifecycle
                .transitions
                .iter()
                .filter(|held| {
                    moves
                        .transitions
                        .contains(&transition_key(registry, entity, &held.name))
                })
                .flat_map(|held| &held.set)
                .filter_map(|(_, value)| match value {
                    Value::Variant { ty, variant } if *ty == shown(kind) => Some(variant.clone()),
                    _ => None,
                })
                .collect();
            to.sort();
            to.dedup();
            if !to.is_empty() {
                return Some(to);
            }
        }
        None
    }
}
