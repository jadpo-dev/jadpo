//! `board` (area 22, "Boards"; chunk PG9): a page staff work from. It shows
//! a list as cards, each with its fields, the rows it holds and what can be
//! done with it at the stage it is at, counted by that stage and put in
//! order.

use jadpo_diag::{Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::button::{self, ButtonModel, Moves};
use super::general::{Listing, Opens};
use super::{Reader, holds, platforms};
use crate::lookups::Name;
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{Def, Ty, TypeView, transition_key};

/// What a `board` holds.
pub(super) const ITEMS: [&str; 16] = [
    "path",
    "load",
    "refresh_on",
    "find_by",
    "count",
    "sort",
    "photo",
    "map",
    "show",
    "rows",
    "each",
    "goes_to",
    "actions",
    "links",
    platforms::SUPPORTED,
    platforms::OVERRIDES,
];

/// What a board will hold, a later chunk's.
pub(super) const LATER: [&str; 1] = ["component"];

/// The cards of a board.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Board {
    /// What each card is.
    pub item: String,
    /// The page a card opens.
    pub opens: Option<Opens>,
    /// The field each has a picture in.
    pub photo: Option<String>,
    /// The field that says where each is, on one map of them all.
    pub map: Option<String>,
    /// The fields each shows beside their names.
    pub facts: Vec<String>,
    pub buttons: Vec<ButtonModel>,
    /// The list each card holds.
    pub rows: Option<Listing>,
    /// The field whose values the cards are counted by.
    pub count: Option<String>,
    /// As [`super::Shows::List`]'s.
    pub after: Option<String>,
}

/// One way to put a list's rows, or a board's cards, in order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SortModel {
    pub name: String,
    pub field: String,
    pub desc: bool,
}

type Given<'g> = Option<(&'g ast::Member, Span)>;

impl Reader<'_> {
    /// What the board whose route `load` returns `item`s shows, `get` giving
    /// each of its items.
    pub(super) fn board<'g>(
        &mut self,
        get: &impl Fn(&str) -> Given<'g>,
        item: &str,
        path: &[Segment],
        load: &str,
        (paged, after): (bool, Option<String>),
    ) -> Board {
        self.needs_all(get, "count", load, paged);
        let card = button::Page {
            segments: path,
            load: None,
            output: item,
            moving: None,
            row: true,
            card: Some(item),
        };
        let rows = get("rows")
            .and_then(|(member, key)| self.rows(member, key, item))
            .map(|(field, row)| {
                self.each(get("each"), Some(field), &row, (path, Some(item), false))
            });
        if let Some((_, span)) = get("each").filter(|_| get("rows").is_none()) {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`each:` is about a card's own rows, and there are none",
                (span, "no rows"),
                "`each:` says what a row of a card shows, and what can be done with it.",
                format!("Add `rows: {item}.<field>` to list one of its fields"),
            );
        }
        Board {
            item: item.to_string(),
            opens: get("goes_to")
                .and_then(|(member, key)| self.opened("goes_to", member, key, item)),
            photo: get("photo").and_then(|(member, key)| self.photo(member, key, item)),
            map: get("map").and_then(|(member, key)| self.map(member, key, item)),
            facts: get("show")
                .map(|(member, _)| self.facts(member, item))
                .unwrap_or_default(),
            buttons: get("actions")
                .map(|(member, _)| self.buttons("", member, &card))
                .unwrap_or_default(),
            rows,
            count: get("count").and_then(|(member, key)| self.count(member, key, item)),
            after,
        }
    }

    /// `what`, which is worked out from everything a list's route returned.
    fn needs_all<'g>(
        &mut self,
        get: &impl Fn(&str) -> Given<'g>,
        what: &str,
        load: &str,
        paged: bool,
    ) {
        if let Some((_, key)) = get(what).filter(|_| paged) {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{what}:` needs every row, and `{load}` returns a page of them"),
                (key, "only some are here"),
                "A page counts and orders what its route returned, so with a `Page` it would be wrong about the rest.",
                "Return a `List` with a `limit:`, or let `find_by:` narrow it down",
            );
        }
    }

    /// The orders the `item`s a page lists can be put in; `each` is what it
    /// calls them.
    pub(super) fn sorts<'g>(
        &mut self,
        get: &impl Fn(&str) -> Given<'g>,
        (item, each): (&str, &str),
        load: &str,
        paged: bool,
    ) -> Vec<SortModel> {
        self.needs_all(get, "sort", load, paged);
        get("sort")
            .map(|(member, key)| self.sort(member, key, (item, each)))
            .unwrap_or_default()
    }

    /// The names of the enum `ty` when it is one whose values hold nothing.
    pub(super) fn plain_values(&self, ty: &Ty) -> Option<(String, Vec<String>)> {
        let Ty::Named(name) = self.lookup.structure(ty) else {
            return None;
        };
        match self.lookup.def(&name)? {
            Def::Enum { variants }
                if variants
                    .iter()
                    .all(|held| held.fields.as_ref().is_none_or(Vec::is_empty)) =>
            {
                Some((
                    name.clone(),
                    variants.iter().map(|held| held.name.clone()).collect(),
                ))
            }
            _ => None,
        }
    }

    /// `count: OrderRow.stage`.
    fn count(&mut self, member: &ast::Member, key: Span, item: &str) -> Option<String> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let named = value.as_ref().and_then(|value| self.of(value, item));
        let fields = self.lookup.fields(item).unwrap_or_default();
        let fits: Vec<&str> = fields
            .iter()
            .filter(|field| self.plain_values(&field.declared).is_some())
            .map(|field| field.name.as_str())
            .collect();
        if named.as_deref().is_some_and(|field| fits.contains(&field)) {
            return named;
        }
        let all: Vec<String> = fits
            .iter()
            .map(|field| format!("`{item}.{field}`"))
            .collect();
        self.report(
            &rule::PAGE_PART_INVALID,
            "`count:` isn't something cards can be counted by",
            (span, "not an enum the route returns"),
            "A board shows how many cards there are at each value of an enum, and only those at one when it is picked.",
            match all.is_empty() {
                true => format!("Give `{item}` an enum field, or remove `count:`"),
                false => format!("Use {}", crate::or_list(&all)),
            },
        );
        None
    }

    /// The field that `value`, `OrderRow.stage`, names of `item`.
    fn of(&self, value: &Expr, item: &str) -> Option<String> {
        let (first, rest) = tree::dotted(value)?;
        let [field] = rest.as_slice() else {
            return None;
        };
        (self.lookup.canonical_name(&tree::name_ref_text(&first)?) == item)
            .then(|| tree::name_ref_text(field))?
    }

    /// `sort: { newest: [OrderRow.placed_at desc] }`.
    fn sort(
        &mut self,
        member: &ast::Member,
        key: Span,
        (item, each): (&str, &str),
    ) -> Vec<SortModel> {
        let mut out: Vec<SortModel> = Vec::new();
        for (name, entry) in tree::members(member.block()) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let at = entry
                .value()
                .map_or_else(|| self.span(&name), |value| self.span(&value));
            if out.iter().any(|held| held.name == text) {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{text}` is given twice"),
                    (self.span(&name), "given again"),
                    "Each order has its own name, which its words are kept under.",
                    format!("Rename one `{text}`"),
                );
                continue;
            }
            let by = match entry.value() {
                Some(Expr::ListExpr(list)) => {
                    let mut held = list.exprs();
                    held.next().filter(|_| held.next().is_none())
                }
                _ => None,
            };
            let found = match &by {
                Some(Expr::OrderedExpr(by)) => by
                    .expr()
                    .and_then(|expr| self.of(&expr, item))
                    .zip(by.direction().map(|word| word.text() == "desc"))
                    .filter(|_| by.target().is_none()),
                _ => None,
            };
            let fields = self.lookup.fields(item).unwrap_or_default();
            let found = found.filter(|(field, _)| {
                fields.iter().any(|held| {
                    held.name == *field
                        && super::general::shown(self.lookup, &held.declared)
                        && self.plain_values(&held.declared).is_none()
                })
            });
            match found {
                Some((field, desc)) => out.push(SortModel {
                    name: text,
                    field,
                    desc,
                }),
                None => self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{text}` isn't an order {each} can be put in"),
                    (at, "not one field and a direction"),
                    "A page puts what it lists in order by one field its route returns: text, a number, money, a date or time, or yes or no.",
                    format!("Write `{text}: [{item}.<field> asc]`, or `desc`"),
                ),
            }
        }
        if out.is_empty() && tree::members(member.block()).is_empty() {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`sort:` gives no order",
                (key, "nothing to pick"),
                &format!("`sort:` names each order people can put the {each} in. The first is the one they start in."),
                format!("Write `sort: {{ <name>: [{item}.<field> desc] }}`, or remove it"),
            );
        }
        out
    }

    /// `at: OrderStage.packing`: the values of the card's stage at which a
    /// button is offered, and the field that holds it.
    pub(super) fn at(
        &mut self,
        member: &ast::Member,
        key: Span,
        card: &str,
    ) -> Option<(String, Vec<String>)> {
        const REASON: &str = "A button on a board is offered on the cards at one stage or several, which a field its route returns says.";
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let written: Vec<Expr> = match value {
            Some(Expr::ListExpr(list)) => list.exprs().collect(),
            Some(value) => vec![value],
            None => Vec::new(),
        };
        let mut held: Option<(String, Vec<String>)> = None;
        let mut stages: Vec<String> = Vec::new();
        for value in &written {
            let named = tree::dotted(value).and_then(|(first, rest)| {
                let [stage] = rest.as_slice() else {
                    return None;
                };
                Some((
                    self.lookup.canonical_name(&tree::name_ref_text(&first)?),
                    tree::name_ref_text(stage)?,
                ))
            });
            let known = named
                .as_ref()
                .and_then(|(name, _)| self.plain_values(&Ty::Named(name.clone())));
            let (Some((name, stage)), Some((_, all))) = (named, known) else {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    "`at:` isn't a stage",
                    (self.span(value), "not a value of an enum"),
                    REASON,
                    "Write `at: <Enum>.<value>`, or a list of them",
                );
                return None;
            };
            if !all.contains(&stage) || stages.contains(&stage) {
                let near = nearest(&stage, all.iter().map(String::as_str));
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    match all.contains(&stage) {
                        true => format!("`{stage}` is given twice"),
                        false => format!("`{name}` has no `{stage}`"),
                    },
                    (self.span(value), "not another stage"),
                    REASON,
                    match near.filter(|near| *near != stage) {
                        Some(near) => format!("Use `{name}.{near}`"),
                        None => format!("Remove `{}`", tree::written(value.syntax())),
                    },
                );
                return None;
            }
            stages.push(stage);
            if held.as_ref().is_some_and(|(first, _)| *first != name) {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    "`at:` names stages of two kinds",
                    (self.span(value), "another enum"),
                    REASON,
                    "Name values of one enum",
                );
                return None;
            }
            held = Some((name, all));
        }
        let Some((name, _)) = held else {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                "`at:` names no stage",
                (span, "nothing here"),
                REASON,
                "Write `at: <Enum>.<value>`, or leave it out to offer the button on every card",
            );
            return None;
        };
        let fields: Vec<String> = self
            .lookup
            .fields(card)
            .unwrap_or_default()
            .iter()
            .filter(|field| {
                self.plain_values(&field.declared)
                    .is_some_and(|(held, _)| held == name)
            })
            .map(|field| field.name.clone())
            .collect();
        let [field] = fields.as_slice() else {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                match fields.is_empty() {
                    true => format!("`{card}` doesn't say which `{name}` a card is at"),
                    false => format!("`{card}` has more than one `{name}`"),
                },
                (span, "can't tell"),
                REASON,
                format!("Give `{card}` one field that is a `{name}`"),
            );
            return None;
        };
        Some((field.clone(), stages))
    }

    /// Whether a board's button can work where it is offered: at each stage
    /// `at:` names, or at every one without it.
    pub(super) fn can_run_at(
        &mut self,
        name: &str,
        press: Span,
        route: &RouteModel,
        moves: &Moves,
        at: Option<&(String, Vec<String>)>,
        card: &str,
    ) {
        // The records the route is about, by the `id`s in its path.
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
            let Some(model) = crate::data::entity_model(
                self.db,
                self.project,
                Name::new(self.db, entity.clone()),
            ) else {
                continue;
            };
            let Some(lifecycle) = &model.lifecycle else {
                continue;
            };
            // Its stage, which the card shows as well.
            let staged = model.fields.iter().find_map(|held| {
                let (kind, all) = self.plain_values(&held.ty)?;
                lifecycle.owns(&held.name).then_some(())?;
                self.lookup
                    .fields(card)?
                    .iter()
                    .any(|own| {
                        self.plain_values(&own.declared)
                            .is_some_and(|(own, _)| own == kind)
                    })
                    .then(|| (held.name.clone(), kind, all))
            });
            let Some((field, kind, all)) = staged else {
                continue;
            };
            let registry = crate::graph::registry(self.db, self.project);
            let made: Vec<_> = lifecycle
                .transitions
                .iter()
                .filter(|held| {
                    moves
                        .transitions
                        .contains(&transition_key(registry, entity, &held.name))
                })
                .collect();
            let works = |stage: &str| {
                made.is_empty()
                    || made.iter().any(|held| {
                        held.when
                            .as_ref()
                            .is_none_or(|when| holds(when, &field, stage) != Some(false))
                    })
            };
            let offered = at.map_or(&all, |(_, stages)| stages);
            let never: Vec<&String> = offered.iter().filter(|stage| !works(stage)).collect();
            if never.is_empty() {
                continue;
            }
            let list: Vec<String> = never.iter().map(|stage| format!("`{stage}`")).collect();
            let able: Vec<String> = all
                .iter()
                .filter(|stage| works(stage))
                .map(|stage| format!("{kind}.{stage}"))
                .collect();
            self.report(
                &rule::JOURNEY_BUTTON_STAGE,
                format!("`{name}` can never work at {}", crate::and_list(&list)),
                (press.clone(), "always refused there"),
                &format!(
                    "`{}` moves the `{entity}` on, and its lifecycle doesn't let it from there.",
                    route.label()
                ),
                match able.as_slice() {
                    [] => "Change the lifecycle's `when:`, or remove the button".to_string(),
                    [one] => format!("Write `at: {one}`"),
                    many => format!("Write `at: [{}]`", many.join(", ")),
                },
            );
            return;
        }
    }
}
