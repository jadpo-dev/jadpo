//! A stage's `actions:` (area 22, "Buttons"): each names the route it
//! presses. What the route's action does to the record says whether the
//! button can work at that stage, since a lifecycle's transition starts
//! only where its `when:` holds; and what it fails with says what the page
//! has to do before or after a press. One that leaves for another site may
//! call no route at all, when the page already has the address.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Rule, Span, nearest, rule};
use jadpo_graph::Key;
use jadpo_graph::body::{Expr as BodyExpr, Node};
use jadpo_syntax::ast::{self, AstNode};

use super::at_once::AtOnce;
use super::form::{FieldModel, put_right, required};
use super::leave::LeaveModel;
use super::{Named, Reader, Takes, holds, params};
use crate::data::lifecycle::LifecycleModel;
use crate::lookups::Name;
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{
    Fact, FieldDef, Prim, Ty, TypeView, body_facts, named, transition_key, typed_body,
};

/// What a button holds.
const ITEMS: [&str; 10] = [
    "on_press",
    "leaves_for",
    "button",
    "dialog",
    "fields",
    "needs",
    "if_refused",
    "goes_to",
    "show_at_once",
    "keep_offline",
];

/// What a board's button holds.
const ON_A_CARD: [&str; 10] = [
    "on_press",
    "at",
    "button",
    "dialog",
    "fields",
    "needs",
    "if_refused",
    "goes_to",
    "show_at_once",
    "keep_offline",
];

/// How a button looks, `Button.secondary`. Only `button:` reads it, so an
/// app may still have a `Button` of its own.
const LOOKS: &str = "Button";

/// Where a dialog opens, `Dialog.side`, which only `dialog:` reads.
const PLACES: &str = "Dialog";

/// An item that is one of a few names, written `Button.secondary` after the
/// item's own.
pub(super) struct OneOf<'a, T> {
    pub rule: &'static Rule,
    pub kind: &'static str,
    pub names: &'a [(&'static str, T)],
    /// The one to write when what is written is near none of them.
    pub usual: &'static str,
    /// What the item is there to say.
    pub says: &'static str,
    pub not: &'static str,
    pub reason: &'static str,
}

pub(super) const ON_PRESS: Named = Named {
    item: "on_press",
    takes: Takes::Change,
    example: "POST",
    reason: "A button calls one of the app's routes, so the route's sign-in, checks and logic always apply to it.",
};

/// Which of a stage's buttons a page draws people to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Primary,
    Secondary,
    /// One that deletes or cancels.
    Destructive,
}

impl Look {
    const NAMES: [(&'static str, Look); 3] = [
        ("primary", Look::Primary),
        ("secondary", Look::Secondary),
        ("destructive", Look::Destructive),
    ];
}

/// Where a button's dialog opens on a wide screen; on a phone each comes up
/// from the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogPlace {
    Center,
    Side,
}

impl DialogPlace {
    const NAMES: [(&'static str, DialogPlace); 2] =
        [("center", DialogPlace::Center), ("side", DialogPlace::Side)];
}

/// One button at a stage.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ButtonModel {
    pub name: String,
    /// The route it calls, as `jadpo routes` prints it; `None` for one that
    /// only leaves for the address the page has.
    pub on_press: Option<String>,
    /// The other site it leaves for, once its route has answered.
    pub leaves_for: Option<LeaveModel>,
    pub look: Look,
    /// Where the dialog opens that asks before the route is called, and
    /// asks for `fields` when there are any.
    pub dialog: Option<DialogPlace>,
    /// What it asks for first.
    pub fields: Vec<FieldModel>,
    /// The yes-or-no field that has to be true before it can be pressed,
    /// `packed` with the list whose every row holds it, or none.
    pub needs: Option<(Option<String>, String)>,
    /// Each failure whose words are shown, and the answer to go back to.
    pub refused: Vec<(String, Option<String>)>,
    /// Each placeholder of the route that the button's row fills, and the
    /// field that does.
    pub from: Vec<(String, String)>,
    /// Those the card that holds its row fills, the same way.
    pub above: Vec<(String, String)>,
    /// The field of its card that holds the stage, and those it is offered
    /// at; `None` for all of them.
    pub at: Option<(String, Vec<String>)>,
    /// The page it opens once it has worked, when that isn't its own again.
    pub goes_to: Option<Vec<Segment>>,
    /// Whether a press the connection loses is kept, to send later.
    pub keep_offline: bool,
    /// What is shown as it is pressed, before its route has answered.
    pub at_once: Option<AtOnce>,
}

/// What the action called `name` does to records, itself or through the
/// actions it calls, without positions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moves {
    /// The lifecycle transitions it runs.
    pub transitions: BTreeSet<Key>,
    /// The failures that only say a record had already moved on.
    pub moved_on: BTreeSet<Key>,
}

#[salsa::tracked(returns(ref))]
pub fn moves<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> Moves {
    let mut out = Moves::default();
    let mut other: BTreeSet<Key> = BTreeSet::new();
    let mut names = vec![name.text(db).clone()];
    let mut at = 0;
    while let Some(current) = names.get(at).cloned() {
        at += 1;
        for callable in named(db, project, &current) {
            let checked = typed_body(db, project, callable);
            for fact in &body_facts(db, project, callable).facts {
                if let Fact::Action(callee) = fact
                    && !names.iter().any(|held| held == callee.name())
                {
                    names.push(callee.name().to_string());
                }
            }
            for site in &checked.body.sites {
                match &site.node {
                    Node::Expr(BodyExpr::Reject {
                        failure: Some(failure),
                        ..
                    }) => {
                        other.insert(failure.clone());
                    }
                    Node::Expr(BodyExpr::Write {
                        transition,
                        conflicts,
                        ..
                    }) => {
                        out.transitions.extend(transition.clone());
                        for arm in conflicts {
                            let failure = arm.failure.clone();
                            if transition.as_ref() == Some(&arm.rule) {
                                out.moved_on.insert(failure);
                            } else {
                                other.insert(failure);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // One that also says something else isn't only that.
    out.moved_on.retain(|failure| !other.contains(failure));
    out
}

/// What a stage's buttons are held to.
pub(super) struct Page<'m> {
    pub segments: &'m [Segment],
    /// The page's own route, as `jadpo routes` prints it, where `output` is
    /// what it returns; none for a row.
    pub load: Option<&'m str>,
    pub output: &'m str,
    /// What moves the record on; none for a page that follows none.
    pub moving: Option<Moving<'m>>,
    /// Whether `output` is one row of its list.
    pub row: bool,
    /// The board's card it is on, which holds the row when that is another.
    pub card: Option<&'m str>,
}

/// The entity whose lifecycle a page follows, and its stage field.
#[derive(Clone, Copy)]
pub(super) struct Moving<'m> {
    pub entity: &'m str,
    pub field: &'m str,
    pub lifecycle: &'m LifecycleModel,
}

impl Reader<'_> {
    /// One stage's `actions:`.
    pub(super) fn buttons(
        &mut self,
        stage: &str,
        member: &ast::Member,
        page: &Page<'_>,
    ) -> Vec<ButtonModel> {
        let mut out: Vec<ButtonModel> = Vec::new();
        for (name, entry) in tree::members(member.block()) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let span = self.span(&name);
            if out.iter().any(|held| held.name == text) {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{text}` is given twice"),
                    (span, "given again"),
                    "Each button at a stage has its own name, which its words are kept under.",
                    format!("Rename one `{text}`"),
                );
                continue;
            }
            out.extend(self.button(stage, text, span, &entry, page));
        }
        out
    }

    fn button(
        &mut self,
        stage: &str,
        name: String,
        at: Span,
        entry: &ast::Member,
        page: &Page<'_>,
    ) -> Option<ButtonModel> {
        let before = self.out.len();
        let items = match page.card {
            Some(_) => self.items(entry.block(), "a board's button", &ON_A_CARD, &[]),
            None => self.items(entry.block(), "a button", &ITEMS, &[]),
        };
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        if get("on_press").is_none()
            && let Some((_, leaves, key)) = get("leaves_for")
        {
            return self.leaves_only(&name, &items, leaves, key, page);
        }
        let Some((_, press, key)) = get("on_press") else {
            // A misspelt item has said so already.
            if self.out.len() == before {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{name}` doesn't say what it does"),
                    (at, "no `on_press:`"),
                    ON_PRESS.reason,
                    "Add `on_press: POST /<path>`",
                );
            }
            return None;
        };
        let press_at = press
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(press, key.clone(), &ON_PRESS)?;
        let has = params(page.segments);
        let kept = super::kept_records(self.db, self.project);
        let mut from = Vec::new();
        let mut above = Vec::new();
        let holder = page.card.filter(|card| *card != page.output);
        let mut unfilled = None;
        for name in params(&route.segments) {
            if has.contains(&name) || kept.fills(route, name) {
                continue;
            }
            // What a card's row doesn't say, its card does.
            if let Some(card) = holder
                && self
                    .filled(page.output, name)
                    .is_none_or(|field| !self.fills(route, name, page.output, &field))
                && let Some(field) = self
                    .filled(card, name)
                    .filter(|field| self.fills(route, name, card, field))
            {
                above.push((name.to_string(), field));
                continue;
            }
            match self.filled(page.output, name).filter(|_| page.row) {
                Some(field) => from.push((name.to_string(), field)),
                None => unfilled = unfilled.or(Some(name)),
            }
        }
        if let Some(missing) = unfilled {
            if page.row {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("A row doesn't say its `{{{missing}}}`"),
                    (press_at, "nothing to fill it with"),
                    "What a row's button needs in its route's path comes from the row, or from the page's own address.",
                    format!("Add `{missing}` or `id` to `{}`", page.output),
                );
                return None;
            }
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `on_press:` its `{{{missing}}}`"),
                (press_at, "needs a value"),
                "What a button's route needs in its path comes from the page's own address, or from what the browser keeps.",
                format!("Put `{{{missing}}}` in the page's `path:` or in `keeps:` in `application {{ }}`, or name another route"),
            );
            return None;
        }
        if let Some((name, field)) = from
            .iter()
            .find(|(name, field)| !self.fills(route, name, page.output, field))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!(
                    "`{}.{field}` doesn't name what `{{{name}}}` does",
                    page.output
                ),
                (press_at, "another kind of value"),
                "The route a row's button calls finds its record by the value in its path, so both have the same type.",
                format!("Add `{name}` to `{}`, with the type `{label}` takes", page.output),
            );
            return None;
        }
        let action = route
            .run
            .as_ref()
            .filter(|run| !run.query && run.generated.is_none())
            .map(|run| {
                moves(
                    self.db,
                    self.project,
                    Name::new(self.db, self.lookup.canonical_name(&run.name)),
                )
            });
        if let (Some(moves), Some(moving)) = (action, page.moving) {
            self.can_run(stage, &name, press_at.clone(), &label, moves, moving);
        }
        let offered = get("at")
            .zip(page.card)
            .and_then(|((_, member, key), card)| self.at(member, key.clone(), card));
        if let (Some(moves), Some(card)) = (action, page.card)
            && self.out.len() == before
        {
            self.can_run_at(
                &name,
                press_at.clone(),
                route,
                moves,
                offered.as_ref(),
                card,
            );
        }
        let fields = self.asked(get("fields"), route, press_at, page);
        let needs = get("needs").and_then(|(_, member, key)| self.needs(member, key, page));
        let refused = self.button_refused(
            get("if_refused"),
            &name,
            at,
            route,
            &fields,
            get("needs").is_some(),
            action,
        );
        let look = match get("button") {
            Some((_, member, key)) => self.look(member, key.clone())?,
            None => Look::Primary,
        };
        let leaves_for = get("leaves_for").and_then(|(_, member, key)| {
            let output = match &route.output {
                Some(Ty::Named(output)) => Some(output.as_str()),
                _ => None,
            };
            self.leaves(&name, member, key, &label, output)
        });
        let goes_to = get("goes_to")
            .and_then(|(_, member, key)| self.goes_to(&name, member, key.clone(), page));
        if let Some((_, _, key)) = get("goes_to").filter(|_| get("leaves_for").is_some()) {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` can't go to a page and leave for another site"),
                (key.clone(), "can't have both"),
                "A button opens one page once it has worked.",
                "Remove `goes_to:`, or `leaves_for:`",
            );
        }
        let elsewhere = ["leaves_for", "goes_to"]
            .into_iter()
            .find(|item| get(item).is_some());
        let keep_offline = get("keep_offline")
            .is_some_and(|(_, member, key)| self.keep_offline(&name, member, key, elsewhere));
        let dialog = get("dialog").and_then(|(_, member, key)| self.dialog(member, key.clone()));
        if let Some((_, _, key)) = get("dialog").filter(|_| keep_offline) {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` asks in a dialog, so its press can't be kept for later"),
                (key.clone(), "can't have both"),
                "A dialog stays open until the server has answered, and a press kept for later may wait minutes for that.",
                "Remove `dialog:`, or `keep_offline:`",
            );
        }
        let beside = ["dialog", "fields", "goes_to", "leaves_for"]
            .into_iter()
            .find(|item| get(item).is_some());
        let at_once = get("show_at_once").and_then(|(_, member, key)| {
            let action = action.map(|moves| (route, moves));
            self.at_once(&name, member, key, page, beside, action)
        });
        if self.out.len() > before {
            return None;
        }
        Some(ButtonModel {
            name,
            on_press: Some(label),
            leaves_for,
            look,
            dialog,
            fields,
            needs,
            refused,
            from,
            above,
            at: offered,
            goes_to,
            keep_offline,
            at_once,
        })
    }

    /// `keep_offline: true`: a press made with no connection is kept, and
    /// sent once there is one.
    fn keep_offline(
        &mut self,
        name: &str,
        member: &ast::Member,
        key: &Span,
        elsewhere: Option<&str>,
    ) -> bool {
        const REASON: &str = "A press made with no connection is kept on the page and sent once there is one, which may be minutes later.";
        let written = member.value().map(|value| tree::written(value.syntax()));
        let keeps = match written.as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    "`keep_offline:` is `true` or `false`",
                    (key.clone(), "neither"),
                    REASON,
                    "Write `keep_offline: true`, or remove it",
                );
                return false;
            }
        };
        if keeps && let Some(item) = elsewhere {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` is kept for later, and `{item}:` leaves the page"),
                (key.clone(), "can't have both"),
                REASON,
                format!("Remove `{item}:`, or `keep_offline:`"),
            );
            return false;
        }
        keeps
    }

    /// `goes_to: /basket`: the page a button opens once it has worked.
    fn goes_to(
        &mut self,
        name: &str,
        member: &ast::Member,
        key: Span,
        page: &Page<'_>,
    ) -> Option<Vec<Segment>> {
        if page.moving.is_some() {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` leaves a journey's page"),
                (key, "stays on its page"),
                "A journey's page shows the stage its record is at once a button is pressed.",
                "Remove `goes_to:`",
            );
            return None;
        }
        let (segments, span) = self.leads_to("goes_to", member, key)?;
        let has = params(page.segments);
        if let Some(missing) = params(&segments)
            .into_iter()
            .find(|name| !has.contains(name))
        {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("Nothing gives `goes_to:` its `{{{missing}}}`"),
                (span, "needs a value"),
                "Where a button goes is filled in from the page's own address.",
                "Go to a page whose `path:` has no other placeholder",
            );
            return None;
        }
        let opens = super::Opens {
            segments: segments.clone(),
            from: Vec::new(),
            chosen: Vec::new(),
        };
        self.leads.push((opens, None, span));
        Some(segments)
    }

    /// Whether `item.field` is the kind of value the route's `{name}` is.
    fn fills(&self, route: &RouteModel, name: &str, item: &str, field: &str) -> bool {
        let wanted = route.segments.iter().find_map(|segment| match segment {
            Segment::Param { name: held, ty } if held == name => Some(ty),
            _ => None,
        });
        let given = self
            .lookup
            .fields(item)
            .and_then(|fields| fields.iter().find(|held| held.name == field));
        match (wanted, given) {
            (Some(wanted), Some(given)) => {
                *wanted == Ty::Error
                    || !matches!(given.declared, Ty::Nullable(_))
                        && super::general::same_record(self.lookup, wanted, &given.declared)
            }
            _ => true,
        }
    }

    /// A button that calls no route, and leaves for the address the page's
    /// own route answered with.
    fn leaves_only(
        &mut self,
        name: &str,
        items: &[(&'static str, ast::Member, Span)],
        leaves: &ast::Member,
        key: &Span,
        page: &Page<'_>,
    ) -> Option<ButtonModel> {
        let before = self.out.len();
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        for item in [
            "dialog",
            "fields",
            "if_refused",
            "goes_to",
            "show_at_once",
            "keep_offline",
        ] {
            if let Some((_, _, key)) = get(item) {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{name}` calls no route, so `{item}:` has nothing to do"),
                    (key.clone(), "no `on_press:`"),
                    "A button asks before it calls its route, and explains what its route refuses. One with only `leaves_for:` just leaves.",
                    format!("Remove `{item}:`, or add `on_press: POST /<path>`"),
                );
            }
        }
        let Some(load) = page.load else {
            self.report(
                &rule::JOURNEY_BUTTON_INVALID,
                format!("`{name}` is on a row, and calls no route"),
                (key.clone(), "no `on_press:`"),
                "A button with only `leaves_for:` goes to an address the page's own route returned, which says nothing of one row.",
                "Add `on_press: POST /<path>`, for a route that returns the address",
            );
            return None;
        };
        let leaves_for = self.leaves(name, leaves, key, load, Some(page.output));
        let needs = get("needs").and_then(|(_, member, key)| self.needs(member, key, page));
        let look = match get("button") {
            Some((_, member, key)) => self.look(member, key.clone())?,
            None => Look::Primary,
        };
        if self.out.len() > before {
            return None;
        }
        Some(ButtonModel {
            name: name.to_string(),
            on_press: None,
            leaves_for: Some(leaves_for?),
            look,
            dialog: None,
            fields: Vec::new(),
            needs,
            refused: Vec::new(),
            from: Vec::new(),
            above: Vec::new(),
            at: None,
            goes_to: None,
            keep_offline: false,
            at_once: None,
        })
    }

    /// Whether the button's action can move the record on from this stage:
    /// refused when every transition it makes starts somewhere else.
    fn can_run(
        &mut self,
        stage: &str,
        name: &str,
        at: Span,
        label: &str,
        moves: &Moves,
        page: Moving<'_>,
    ) {
        let registry = crate::graph::registry(self.db, self.project);
        let made: Vec<_> = page
            .lifecycle
            .transitions
            .iter()
            .filter(|transition| {
                moves
                    .transitions
                    .contains(&transition_key(registry, page.entity, &transition.name))
            })
            .collect();
        let never = |transition: &&crate::data::lifecycle::TransitionModel| {
            transition
                .when
                .as_ref()
                .is_some_and(|when| holds(when, page.field, stage) == Some(false))
        };
        if made.is_empty() || !made.iter().all(never) {
            return;
        }
        let list = crate::and_list(
            &made
                .iter()
                .map(|transition| format!("`{}.{}`", page.entity, transition.name))
                .collect::<Vec<_>>(),
        );
        self.report(
            &rule::JOURNEY_BUTTON_STAGE,
            format!("`{name}` can never work at `{stage}`"),
            (at, "always refused here"),
            &format!("`{label}` makes {list}, whose `when:` doesn't hold while the record is at `{stage}`."),
            format!("Move `{name}` to a stage where it can run, or change the lifecycle's `when:`"),
        );
    }

    /// A button's `fields:`, held to its route's input.
    fn asked(
        &mut self,
        given: Option<&(&'static str, ast::Member, Span)>,
        route: &RouteModel,
        press: Span,
        page: &Page<'_>,
    ) -> Vec<FieldModel> {
        let before = self.out.len();
        let empty: Vec<FieldDef> = Vec::new();
        let input = route.input.as_deref();
        let takes = input
            .and_then(|input| self.lookup.fields(input))
            .unwrap_or(&empty);
        let mut asked = Vec::new();
        let fields = match (given, input) {
            (Some((_, member, _)), Some(input)) => {
                self.fields(member, input, takes, &mut asked, Some(page))
            }
            (Some((_, _, key)), None) => {
                self.report(
                    &rule::JOURNEY_BUTTON_INVALID,
                    format!("`{}` takes no answers", route.label()),
                    (key.clone(), "nothing takes these"),
                    "A button asks only for what its route's input holds.",
                    "Remove `fields:`",
                );
                return Vec::new();
            }
            (None, _) => Vec::new(),
        };
        let missing: Vec<String> = takes
            .iter()
            .filter(|field| required(field))
            .filter(|field| !asked.iter().any(|(held, _)| *held == field.name))
            .map(|field| format!("`{}`", field.name))
            .collect();
        if !missing.is_empty() && self.out.len() == before {
            let list = crate::and_list(&missing);
            self.report(
                &rule::JOURNEY_FORM_FIELD_MISSING,
                format!("The button never asks for {list}"),
                (press, "needs more than a press"),
                &format!(
                    "`{}` needs {list}, so without it every press would be refused.",
                    route.label()
                ),
                format!("Add {list} to the button's `fields:`"),
            );
        }
        fields
    }

    /// `needs: OrderLineView.packed`: a yes-or-no field the page's route
    /// returns, of the record or of each row of one of its lists.
    fn needs(
        &mut self,
        member: &ast::Member,
        key: &Span,
        page: &Page<'_>,
    ) -> Option<(Option<String>, String)> {
        let value = member.value();
        let span = value
            .as_ref()
            .map_or_else(|| key.clone(), |value| self.span(value));
        let named = value
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [field] = rest.as_slice() else {
                    return None;
                };
                Some((
                    self.lookup.canonical_name(&tree::name_ref_text(&first)?),
                    tree::name_ref_text(field)?,
                ))
            });
        // The page's own output, and the type of each list's rows.
        let output = self.lookup.fields(page.output).unwrap_or_default();
        let mut types: Vec<(Option<String>, &str)> = vec![(None, page.output)];
        for field in output {
            if let Ty::List(row) = &field.declared
                && let Ty::Named(row) = row.as_ref()
            {
                types.push((Some(field.name.clone()), row));
            }
        }
        let yes_or_no = |ty: &str| -> Vec<String> {
            self.lookup
                .fields(ty)
                .unwrap_or_default()
                .iter()
                // A `Bool` picked from a record is still one.
                .filter(|field| {
                    !matches!(self.lookup.structure(&field.declared), Ty::Nullable(_))
                        && self.lookup.representation(&field.declared) == Some(Prim::Bool)
                })
                .map(|field| field.name.clone())
                .collect()
        };
        if let Some((ty, field)) = &named
            && let Some((list, _)) = types.iter().find(|(_, held)| held == ty)
            && yes_or_no(ty).contains(field)
        {
            return Some((list.clone(), field.clone()));
        }
        let all: Vec<String> = types
            .iter()
            .flat_map(|(_, ty)| yes_or_no(ty).into_iter().map(move |f| format!("{ty}.{f}")))
            .collect();
        self.report(
            &rule::JOURNEY_BUTTON_INVALID,
            "`needs:` isn't something the page can check",
            (span, "not a `Bool` the page has"),
            "A button waits for a yes-or-no field that the page's route returns, for the record or for every row of a list.",
            if all.is_empty() {
                format!("Add a `Bool` field to `{}`, and name it here", page.output)
            } else {
                format!("Use {}", crate::or_list(&all.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>()))
            },
        );
        None
    }

    /// `if_refused:` on a button, and the refusals nothing prepares the
    /// person for.
    #[allow(clippy::too_many_arguments)]
    fn button_refused(
        &mut self,
        given: Option<&(&'static str, ast::Member, Span)>,
        name: &str,
        at: Span,
        route: &RouteModel,
        fields: &[FieldModel],
        needs: bool,
        moves: Option<&Moves>,
    ) -> Vec<(String, Option<String>)> {
        let before = self.out.len();
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        for (key, entry) in given
            .map(|(_, member, _)| tree::members(member.block()))
            .unwrap_or_default()
        {
            let Some(written) = tree::name_text(&key) else {
                continue;
            };
            let failure = self.lookup.canonical_name(&written);
            let span = self.span(&key);
            if !route.fails.contains(&failure) || out.iter().any(|(held, _)| *held == failure) {
                self.report(
                    &rule::JOURNEY_BUTTON_REFUSAL,
                    format!("`{}` isn't refused with `{written}` here", route.label()),
                    (span, "can't happen, or given twice"),
                    "A button says what to do about each failure its own route can answer with, once.",
                    format!("Remove `{written}`"),
                );
                continue;
            }
            let items = self.items(entry.block(), "a refusal", &["back_to"], &[]);
            let back = items.first().and_then(|(_, member, _)| member.value());
            let field = back
                .as_ref()
                .map(|value| tree::written(jadpo_syntax::ast::AstNode::syntax(value)));
            if let Some(field) = &field
                && !fields.iter().any(|held| held.name == *field)
            {
                let at = back.map_or(span, |value| self.span(&value));
                self.report(
                    &rule::JOURNEY_BUTTON_REFUSAL,
                    format!("The button never asks for `{field}`"),
                    (at, "no answer to change"),
                    "Someone who is refused goes back to an answer the button asked for.",
                    "Write `back_to: <field>`, or leave it out to only show the refusal's words",
                );
                continue;
            }
            out.push((failure, field));
        }
        if self.out.len() > before {
            return out;
        }
        let kept = super::kept_records(self.db, self.project);
        let left: Vec<String> = put_right(self.db, self.project, &route.fails)
            .into_iter()
            .filter(|failure| !kept.renews(route, failure))
            .filter(|failure| !out.iter().any(|(held, _)| held == failure))
            .filter(|failure| {
                !moves.is_some_and(|moves| {
                    crate::graph::declaration_key(self.lookup, failure)
                        .is_some_and(|key| moves.moved_on.contains(&key))
                })
            })
            .map(|failure| format!("`{failure}`"))
            .collect();
        // `needs:` prevents one; which, only the app knows.
        if left.len() > usize::from(needs) {
            let list = crate::and_list(&left);
            self.report(
                &rule::JOURNEY_BUTTON_REFUSAL,
                format!("`{name}` can be refused with {list}, and the page doesn't say so"),
                (at, "pressed, then refused"),
                "A button people can press should work. When the page can tell that it won't, `needs:` holds it back; when only the app can, `if_refused:` shows why.",
                format!("Add `needs: <Output>.<field>`, or `if_refused: {{ {}: {{}} }}`", left[0].trim_matches('`')),
            );
        }
        out
    }

    /// `button: Button.secondary`.
    pub(super) fn look(&mut self, member: &ast::Member, key: Span) -> Option<Look> {
        self.one_of(
            member,
            key,
            &OneOf {
                rule: &rule::JOURNEY_BUTTON_INVALID,
                kind: LOOKS,
                names: &Look::NAMES,
                usual: "secondary",
                says: "how it looks",
                not: "not a kind of button",
                reason: "A button is `Button.primary`, the one most people want, `Button.secondary`, beside it, or `Button.destructive`, which deletes or cancels. Left out, it is primary.",
            },
        )
    }

    /// `dialog: Dialog.side`.
    fn dialog(&mut self, member: &ast::Member, key: Span) -> Option<DialogPlace> {
        self.one_of(
            member,
            key,
            &OneOf {
                rule: &rule::JOURNEY_BUTTON_INVALID,
                kind: PLACES,
                names: &DialogPlace::NAMES,
                usual: "center",
                says: "where it opens",
                not: "not a place for a dialog",
                reason: "A dialog is `Dialog.center`, for a short question, or `Dialog.side`, for a longer form. On a phone both come up from the bottom.",
            },
        )
    }

    /// The one of its names that an item is.
    pub(super) fn one_of<T: Copy>(
        &mut self,
        member: &ast::Member,
        key: Span,
        choice: &OneOf<'_, T>,
    ) -> Option<T> {
        let value = member.value();
        let written = value
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [variant] = rest.as_slice() else {
                    return None;
                };
                Some((tree::name_ref_text(&first)?, tree::name_ref_text(variant)?))
            });
        let found = written.as_ref().and_then(|(first, variant)| {
            (first == choice.kind)
                .then(|| choice.names.iter().find(|(name, _)| name == variant))?
                .map(|(_, held)| *held)
        });
        if found.is_none() {
            let span = value.map_or(key, |value| self.span(&value));
            let near = written
                .and_then(|(_, variant)| {
                    nearest(&variant, choice.names.iter().map(|(name, _)| *name))
                })
                .unwrap_or(choice.usual);
            let (item, kind) = (choice.kind.to_lowercase(), choice.kind);
            self.out.push(
                Diagnostic::new(
                    choice.rule,
                    format!("`{item}:` doesn't say {}", choice.says),
                )
                .at(span.clone(), choice.not)
                .reason(choice.reason)
                .next(format!("Write `{item}: {kind}.{near}`"))
                .edit(span, format!("{kind}.{near}")),
            );
        }
        found
    }
}
