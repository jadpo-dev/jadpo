//! A journey's `form:` (area 22, "Forms"): what its page asks before there
//! is a record, held to the route it is sent to. The route's input says
//! what is needed, so each answer is asked for once and nothing else is;
//! its failures say what can be refused, so each one the person can put
//! right names the answer to go back to; and what it returns opens the
//! page of the record it made.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::pages::Control;
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};

use super::button::Page;
use super::components::uses::UseModel;
use super::general::Listing;
use super::{Named, Reader, Takes, params};
use crate::lookups::{Name, failure_info};
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{
    Const, Fact, FieldDef, FieldsBase, Num, Prim, Rules, Ty, TypeView, body_facts, named,
};

/// What a `form:` holds.
const ITEMS: [&str; 5] = ["on_submit", "steps", "check", "agrees_to", "if_refused"];

/// What a step holds.
const STEP_ITEMS: [&str; 1] = ["fields"];

/// What a field with choices holds.
const CHOICE_ITEMS: [&str; 7] = [
    "from",
    "name",
    "price",
    "left",
    "photo",
    "component",
    STARTS_AS,
];

/// What a field a button asks for holds, chosen or not: what it is answered
/// with to begin with.
const STARTS_AS: &str = "starts_as";

/// What a choice starts as when no record says: the first there is.
const FIRST: (&str, &str) = ("Choice", "first");

/// What it is answered with, `Control.slider`, where its type can't say.
const SHOWN_AS: &str = "shown_as";

/// The answer that is the high end of the range this is the low end of.
const UP_TO: &str = "up_to";

/// What the two ends of a range may be, each of them or built on it.
const ENDS: [&str; 5] = [
    "Int",
    "Decimal",
    "CalendarDate",
    "LocalTime",
    "LocalDateTime",
];

/// The most stars there may be to choose from, and the shortest and the
/// longest a code may be to have a box for each character.
const STARS: i64 = 10;
const BOXES: std::ops::RangeInclusive<u64> = 3..=12;

/// What something agreed to holds.
const AGREED_ITEMS: [&str; 2] = ["from", "name"];

/// What a form lists where its answers are looked over.
const CHECK_ITEMS: [&str; 3] = ["load", "rows", "each"];

/// Where a form's answers are looked over before they are sent, as
/// `back_to:` names it.
const CHECK: &str = "check";

/// The kinds of failure a person can put right by changing an answer. A
/// form's route has no record in its path, so what isn't found is one they
/// chose. The rest are nothing they typed: what they may do, how often, or
/// a fault.
const PUT_RIGHT: [&str; 4] = ["conflict", "invalid_value", "not_found", "rejected"];

const ON_SUBMIT: Named = Named {
    item: "on_submit",
    takes: Takes::Change,
    example: "POST",
    reason: "A form is sent to one of the app's routes, so the route's sign-in, checks and logic always apply to it.",
};

const FROM: Named = Named {
    item: "from",
    takes: Takes::Get,
    example: "GET",
    reason: "The choices are what one of the app's `GET` routes returns, so nobody is offered one they may not see.",
};

const SLOT: Named = Named {
    item: "from",
    takes: Takes::Change,
    example: "POST",
    reason: "A file goes to a slot, which one of the app's own routes gives, so that route says who may send one and how often.",
};

const AGREED: Named = Named {
    item: "from",
    takes: Takes::Get,
    example: "GET",
    reason: "What someone agrees to is what one of the app's `GET` routes returns as they look over their answers.",
};

const CHECKED: Named = Named {
    item: "load",
    takes: Takes::Get,
    example: "GET",
    reason: "What someone looks over is what one of the app's `GET` routes returns, such as what is in their basket.",
};

/// The `default:` of `field` as a page sends an answer.
fn sent(field: &FieldDef) -> Option<String> {
    match field.default.as_ref()? {
        Const::Bool(true) => Some("yes".to_string()),
        Const::Bool(false) => Some("no".to_string()),
        Const::Number { value, .. } => Some(value.to_string()),
        _ => None,
    }
}

/// Whether an answer of this type is a file.
fn uploaded(ty: &Ty) -> bool {
    matches!(ty.strip_nullable(), Ty::Opaque(name, _) if name == jadpo_std::files::FILE_UPLOAD)
}

/// What a form lists beside the answers as they are looked over (area 22,
/// "Showing what they are about to send").
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CheckModel {
    /// The route that returns it, as `GET /baskets/{basket_id}`.
    pub load: String,
    /// The answers its path is filled from.
    pub given: Vec<String>,
    /// The record the route returns, or each row when it returns a list.
    pub output: String,
    pub rows: Listing,
}

/// Where a field's choices come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Choices {
    /// The route that lists them, as `jadpo routes` prints it, and what
    /// each one is.
    pub from: String,
    pub item: String,
    /// The route's placeholders that earlier answers fill.
    pub given: Vec<String>,
    /// The field that names each one, and those that say what it costs
    /// and how many are left.
    pub name: String,
    pub price: Option<String>,
    pub left: Option<String>,
    /// The one that holds a picture of it.
    pub photo: Option<String>,
    /// The app's own component they are drawn with.
    pub component: Option<UseModel>,
    /// Whether the first that can be chosen is, to begin with.
    pub first: bool,
}

/// Where a file someone sends from a page goes (area 22, "Sending a file").
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileModel {
    /// The route that gives it a slot, as `jadpo routes` prints it.
    pub from: String,
    /// The entity's field the slot is for: its entity and its name.
    pub entity: String,
    pub field: String,
}

/// The two fields of a basket's row: which record, and how many of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rows {
    pub id: String,
    pub count: String,
}

/// One answer a form asks for: a field of the route's input.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldModel {
    pub name: String,
    /// Whether it takes as many as the person picks.
    pub many: bool,
    /// When each is a row of its own, how many of it: a basket.
    pub rows: Option<Rows>,
    pub choices: Option<Choices>,
    /// Where a file it asks for goes.
    pub file: Option<FileModel>,
    /// The field of what the button is on that it starts as.
    pub starts_as: Option<String>,
    /// What it is when nobody answers, its `default:`, as a page sends it.
    pub default: Option<String>,
    /// The least and the most a whole number may be, when it has both.
    pub limits: Option<(i64, i64)>,
    /// The most characters text may have.
    pub most: Option<u64>,
    pub shown_as: Option<Control>,
    /// Whether leaving it at `default` is leaving it unanswered.
    pub open: bool,
    /// Whether all it takes is digits.
    pub digits: bool,
    /// The high end of the range this is the low end of, and the low end
    /// of the one it is the high end of.
    pub up_to: Option<String>,
    pub from: Option<String>,
}

/// A field of the form's input that nobody fills in: what a route returns
/// as the answers are looked over, sent as it was shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgreedModel {
    pub name: String,
    /// The route that says it, as `jadpo routes` prints it, and the field
    /// of what it returns.
    pub from: String,
    pub shows: String,
    /// The route's placeholders that answers fill.
    pub given: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StepModel {
    pub name: String,
    pub fields: Vec<FieldModel>,
}

impl FormModel {
    /// The components its questions are drawn with, and the route each is
    /// given the choices of.
    pub fn components(&self) -> impl Iterator<Item = (&UseModel, &str)> {
        let fields = self.steps.iter().flat_map(|step| &step.fields);
        let choices = fields.filter_map(|field| field.choices.as_ref());
        choices.filter_map(|held| Some((held.component.as_ref()?, held.from.as_str())))
    }
}

/// What a page asks before there is a record.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormModel {
    /// The route it is sent to, as `jadpo routes` prints it.
    pub on_submit: String,
    pub steps: Vec<StepModel>,
    pub agreed: Vec<AgreedModel>,
    /// What is listed as the answers are looked over.
    pub check: Option<CheckModel>,
    /// Each failure the person can put right, and the field to go back to,
    /// or `check`, where the answers are looked over.
    pub refused: Vec<(String, String)>,
    /// The page's placeholders, and the field of the route's answer that
    /// gives each.
    pub opens: Vec<(String, String)>,
}

/// An answer already asked for, and where.
pub(super) type Asked = Vec<(String, Span)>;

/// The answers a route's placeholders may be filled from.
struct Answers<'f> {
    input: &'f str,
    fields: &'f [FieldDef],
    before: &'f [(String, Span)],
    /// The address of the page a button is on; none for a form, which has
    /// steps instead.
    page: Option<&'f [Segment]>,
}

impl<'a> Reader<'a> {
    /// `form:`, given the page's address and the route it reads once both
    /// are known.
    pub(super) fn form(
        &mut self,
        member: &ast::Member,
        key: Span,
        page: Option<(&[Segment], &str)>,
    ) -> Option<FormModel> {
        let before = self.out.len();
        let Some(block) = member.block() else {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                "`form:` doesn't say what it asks",
                (key, "no block"),
                "A form asks for what the route it is sent to needs, in one or more steps.",
                "Write `form: { on_submit: POST /<path> ... }`",
            );
            return None;
        };
        let items = self.items(Some(block), "a form", &ITEMS, &[]);
        let get = |item: &str| {
            items
                .iter()
                .find(|(held, _, _)| *held == item)
                .map(|(_, member, span)| (member.clone(), span.clone()))
        };
        for (item, next) in [
            ("on_submit", "Add `on_submit: POST /<path>`"),
            ("steps", "Add `steps: { <step>: { fields: [<field>] } }`"),
        ] {
            if get(item).is_none() {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("The form has no `{item}:`"),
                    (key.clone(), "not given"),
                    "A form says where its answers are sent, and the steps it asks for them in.",
                    next,
                );
            }
        }
        let (submit, submit_key) = get("on_submit")?;
        let submit_at = submit
            .value()
            .map_or_else(|| submit_key.clone(), |value| self.span(&value));
        let (label, route) = self.route(&submit, submit_key, &ON_SUBMIT)?;
        let kept = super::kept_records(self.db, self.project);
        if let Some(needs) = params(&route.segments)
            .into_iter()
            .find(|name| !kept.fills(route, name))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `on_submit:` its `{{{needs}}}`"),
                (submit_at, "needs a value"),
                "A form is filled in before there is a record, so its route's path can only need what the browser keeps.",
                format!("Name the route that makes the record, or add `{needs}` to `keeps:` in `application {{ }}`"),
            );
            return None;
        }
        let Some(input) = route.input.as_deref() else {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{label}` takes no answers"),
                (submit_at, "has no `input:`"),
                "A form asks for what its route's input holds.",
                "Name a route with an `input:`, or remove `form:`",
            );
            return None;
        };
        let fields = self.lookup.fields(input)?;
        // Only the browser or a program sets a header, never a person.
        if let Some(header) = fields
            .iter()
            .find(|field| field.header.is_some() && required(field))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{label}` needs `{}`, which is a header", header.name),
                (submit_at, "a form can't send it"),
                "A form sends what a person fills in, and nobody fills in a request's header.",
                format!(
                    "Give `{input}.{}` a `default:`, or make it `optional: true`",
                    header.name
                ),
            );
            return None;
        }
        let opens = page.and_then(|page| self.opens(route, page, submit_at));
        let agrees = get("agrees_to").map(|(member, key)| (tree::members(member.block()), key));
        let shown: Vec<String> = agrees
            .iter()
            .flat_map(|(entries, _)| entries)
            .filter_map(|(name, _)| tree::name_text(name))
            .collect();
        let (steps, asked) = get("steps")
            .map(|(steps, key)| self.steps(&steps, key, (input, fields), &shown))
            .unwrap_or_default();
        let agreed = agrees.map_or_else(Vec::new, |(entries, key)| {
            self.agreed(entries, key, (input, fields), &asked)
        });
        let check = get(CHECK);
        let shows = !shown.is_empty() || check.is_some();
        let check = check.and_then(|(member, key)| {
            let answers = Answers {
                input,
                fields,
                before: &asked,
                page: None,
            };
            self.checked(&member, key, &answers)
        });
        let refused = self.refused(get("if_refused"), key, route, (&asked, shows));
        if self.out.len() > before {
            return None;
        }
        Some(FormModel {
            on_submit: label,
            steps,
            agreed,
            check,
            refused,
            opens: opens?,
        })
    }

    /// Which field of the route's answer gives each placeholder of the
    /// page's address: the one of the same name, else the only one of the
    /// placeholder's type.
    fn opens(
        &mut self,
        route: &RouteModel,
        (address, load): (&[Segment], &str),
        at: Span,
    ) -> Option<Vec<(String, String)>> {
        let groups = crate::routes::groups(self.db, self.project);
        let (_, read) = groups.routes().find(|(_, route)| route.label() == load)?;
        let answer = match &route.output {
            Some(Ty::Named(answer)) => self.lookup.fields(answer),
            _ => None,
        }
        .unwrap_or_default();
        let mut out = Vec::new();
        for name in params(address) {
            let ty = read.segments.iter().find_map(|segment| match segment {
                Segment::Param { name: held, ty } if held == name => Some(ty),
                _ => None,
            });
            let typed: Vec<&FieldDef> = answer
                .iter()
                .filter(|field| Some(&field.declared) == ty)
                .collect();
            let found = answer
                .iter()
                .find(|field| field.name == name && ty.is_none_or(|ty| field.declared == *ty))
                .or(match typed.as_slice() {
                    [one] => Some(*one),
                    _ => None,
                });
            let Some(found) = found else {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{}` doesn't return the page's `{{{name}}}`", route.label()),
                    (at, "nothing to open next"),
                    "Sending the form opens the page of the record it made, whose address needs its id.",
                    format!("Add `{name}` to the route's output"),
                );
                return None;
            };
            out.push((name.to_string(), found.name.clone()));
        }
        Some(out)
    }

    /// `steps:`: what each asks, and every answer asked for, where what is
    /// in `shown` needs no asking.
    fn steps(
        &mut self,
        member: &ast::Member,
        key: Span,
        (input, fields): (&str, &[FieldDef]),
        shown: &[String],
    ) -> (Vec<StepModel>, Asked) {
        let before = self.out.len();
        let mut out: Vec<StepModel> = Vec::new();
        let mut asked: Asked = Vec::new();
        for (name, step) in tree::members(member.block()) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let span = self.span(&name);
            if out.iter().any(|held| held.name == text) {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("The step `{text}` is given twice"),
                    (span, "given again"),
                    "Each step has its own name, which its words are kept under.",
                    format!("Rename one `{text}`"),
                );
                continue;
            }
            let items = self.items(step.block(), "a step", &STEP_ITEMS, &[]);
            let found = items
                .first()
                .map(|(_, member, _)| self.fields(member, input, fields, &mut asked, None))
                .unwrap_or_default();
            if found.is_empty() && self.out.len() == before {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("The step `{text}` asks for nothing"),
                    (span, "no fields"),
                    "A step is a screen with something to fill in.",
                    "Add `fields: [<field>]`, or remove the step",
                );
            }
            out.push(StepModel {
                name: text,
                fields: found,
            });
        }
        let missing: Vec<String> = fields
            .iter()
            .filter(|field| field.header.is_none() && required(field))
            .filter(|field| !shown.contains(&field.name))
            .filter(|field| !asked.iter().any(|(held, _)| *held == field.name))
            .map(|field| format!("`{}`", field.name))
            .collect();
        // A misspelt field has said so already.
        if !missing.is_empty() && self.out.len() == before {
            let list = crate::and_list(&missing);
            self.report(
                &rule::JOURNEY_FORM_FIELD_MISSING,
                format!("The form never asks for {list}"),
                (key, "not every answer"),
                &format!("`{input}` needs {list}, so without it every form sent would be refused."),
                format!("Add {list} to a step's `fields:`"),
            );
        }
        (out, asked)
    }

    /// A step's `fields:`, a list of names, or a block when one has
    /// choices.
    pub(super) fn fields(
        &mut self,
        member: &ast::Member,
        input: &str,
        fields: &[FieldDef],
        asked: &mut Asked,
        page: Option<&Page<'_>>,
    ) -> Vec<FieldModel> {
        // Each name as written, with its block when it has one.
        let mut named: Vec<(String, Span, Option<ast::MemberList>)> = Vec::new();
        if let Some(block) = member.block() {
            for item in block.member_items() {
                if let MemberItem::Member(member) = &item
                    && let Some(key) = member.member_key()
                {
                    named.push((tree::written(key.syntax()), self.span(&key), member.block()));
                }
            }
        } else if let Some(Expr::ListExpr(list)) = member.value() {
            for name in list.exprs() {
                named.push((tree::written(name.syntax()), self.span(&name), None));
            }
        }
        let mut out = Vec::new();
        let mut ends: Vec<(usize, Span)> = Vec::new();
        // The answers a choice's list may depend on: those to earlier steps,
        // or those a button asks for first, as it asks a bit at a time.
        let steps = asked.len();
        for (name, span, block) in named {
            let Some(field) = fields
                .iter()
                .find(|field| field.name == name && field.header.is_none())
            else {
                let names = fields
                    .iter()
                    .filter(|field| field.header.is_none())
                    .map(|field| field.name.as_str());
                let near = nearest(&name, names);
                let problem = Diagnostic::new(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("`{input}` has no field `{name}`"),
                )
                .at(span.clone(), "nothing takes this answer")
                .reason("A form asks only for what the route it is sent to takes.");
                self.out.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{name}`"))
                        .edit(span, near),
                    None => problem.next(format!("Remove `{name}`, or add it to `{input}`")),
                });
                continue;
            };
            if let Some((_, first)) = asked.iter().find(|(held, _)| *held == name) {
                self.out.push(
                    Diagnostic::new(
                        &rule::JOURNEY_FORM_INVALID,
                        format!("`{name}` is asked for twice"),
                    )
                    .at(span, "asked again")
                    .also(first.clone(), "first asked here")
                    .reason("The route takes one answer, so asking again leaves a question of which counts.")
                    .next(format!("Remove one `{name}`")),
                );
                continue;
            }
            let earlier = page.map_or(steps, |_| asked.len());
            asked.push((name.clone(), span.clone()));
            let starts = block.as_ref().and_then(|block| {
                let mut members = tree::members(Some(block.clone())).into_iter();
                members.find(|(name, _)| tree::name_text(name).as_deref() == Some(STARTS_AS))
            });
            let first = starts
                .as_ref()
                .is_some_and(|(_, member)| starts_first(member));
            let starts_as = match starts.filter(|_| !first || page.is_none()) {
                Some((key, member)) => {
                    let key = self.span(&key);
                    match self.starts_as(&member, key, field, page) {
                        Some(found) => Some(found),
                        None => continue,
                    }
                }
                None => None,
            };
            let said = |item: &str| {
                let mut members = tree::members(block.clone()).into_iter();
                let (key, member) =
                    members.find(|(name, _)| tree::name_text(name).as_deref() == Some(item))?;
                Some((self.span(&key), member))
            };
            let (shown, up_to) = (said(SHOWN_AS), said(UP_TO));
            let own = usize::from(starts_as.is_some() || first)
                + usize::from(shown.is_some())
                + usize::from(up_to.is_some());
            let only_own = |block: &ast::MemberList| block.member_items().count() == own;
            let file = if uploaded(&field.declared) {
                let from = said("from");
                let of = (name.as_str(), span.clone());
                let page = page.map(|page| page.segments);
                let Some(file) = self.file(from, own, block.as_ref(), of, page) else {
                    continue;
                };
                Some(file)
            } else {
                None
            };
            let block = block.filter(|_| file.is_none());
            let mut choices = match (block, self.chosen(&field.declared)) {
                (Some(block), true) => match self.choices(
                    block,
                    span.clone(),
                    &Answers {
                        input,
                        fields,
                        before: &asked[..earlier],
                        page: page.map(|page| page.segments),
                    },
                ) {
                    Some(choices) => Some(choices),
                    None => continue,
                },
                // `{}`, beside others that have choices.
                (Some(block), false) if only_own(&block) => None,
                (Some(_), false) => {
                    self.report(
                        &rule::JOURNEY_FORM_INVALID,
                        format!("`{name}` isn't chosen from a list"),
                        (span, "typed, or an enum's own values"),
                        "Only an answer that names another record has choices to fetch; an enum already has its own.",
                        format!("Write `{name}: {{}}`, or list the fields by name"),
                    );
                    continue;
                }
                (None, true) => {
                    self.report(
                        &rule::JOURNEY_FORM_CHOICES_REQUIRED,
                        format!("Nothing says what `{name}` is chosen from"),
                        (span, "no choices"),
                        "Nobody can type another record's id, so the page offers the ones a route returns.",
                        format!("Write `{name}: {{ from: GET /<path> name: <Output>.<field> }}` in a `fields: {{ }}` block"),
                    );
                    continue;
                }
                (None, false) => None,
            };
            if (starts_as.is_some() || first)
                && let Some(needs) = choices.as_ref().and_then(|held| held.given.first())
            {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("`{name}` is asked only once `{needs}` is answered"),
                    (span, "has nothing to start as by then"),
                    "What there is to choose depends on another answer, which may not be the one the record has.",
                    format!("Remove `starts_as:` from `{name}`"),
                );
                continue;
            }
            let Some((many, rows)) = self.several(&name, &field.declared, span.clone()) else {
                continue;
            };
            if many
                && choices
                    .as_ref()
                    .is_some_and(|held| held.component.is_some())
            {
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    format!("`{name}` takes several answers, and a component gives one"),
                    (span, "more than one"),
                    "`answer(id)` chooses one, in place of whichever was chosen before.",
                    "Remove `component:`, so Jadpo draws the choices",
                );
                continue;
            }
            if first {
                match &mut choices {
                    Some(held) if !many => held.first = true,
                    _ => {
                        self.report(
                            &rule::JOURNEY_FORM_INVALID,
                            format!("`{name}` has no first choice to start as"),
                            (span, "not one choice from a list"),
                            "`Choice.first` starts a question with the first of the records its `from:` lists, for one that is answered with a single record.",
                            format!("Remove `starts_as:` from `{name}`"),
                        );
                        continue;
                    }
                }
            }
            let (default, limits, most) = (sent(field), self.limits(field), self.most(field));
            let shown_as = match shown {
                Some((key, member)) => match self.shown_as(&member, key, field) {
                    Some(found) => Some(found),
                    None => continue,
                },
                None => None,
            };
            let up_to = up_to.map(|(key, member)| {
                let value = member.value();
                let at = value.as_ref().map_or(key, |value| self.span(value));
                let named = value.map(|value| tree::written(value.syntax()));
                (named.unwrap_or_default(), at)
            });
            if let Some((_, at)) = &up_to {
                ends.push((out.len(), at.clone()));
            }
            out.push(FieldModel {
                default,
                limits,
                most,
                shown_as,
                open: false,
                digits: self.digits(field),
                up_to: up_to.map(|(named, _)| named),
                from: None,
                name,
                many,
                rows,
                choices,
                file,
                starts_as,
            });
        }
        for (low, at) in ends {
            self.range(&mut out, low, at, fields);
        }
        self.resting(&mut out, fields, asked);
        out
    }

    /// `shown_as: Control.slider`; `None` once it is said why `field` can't
    /// be answered with that.
    fn shown_as(&mut self, member: &ast::Member, key: Span, field: &FieldDef) -> Option<Control> {
        let value = member.value();
        let at = value.as_ref().map_or(key, |value| self.span(value));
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
            let mut names = Control::NAMES.iter();
            (first == Control::NAME).then(|| names.find(|(name, _)| name == variant))?
        });
        let Some((name, control)) = found else {
            let near = written
                .and_then(|(_, variant)| {
                    nearest(&variant, Control::NAMES.iter().map(|(name, _)| *name))
                })
                .unwrap_or("slider");
            self.out.push(
                Diagnostic::new(
                    &rule::JOURNEY_FORM_INVALID,
                    "`shown_as:` doesn't say what the answer is given with",
                )
                .at(at.clone(), "not a `Control`")
                .reason("Jadpo picks what suits an answer's type. `Control.slider`, `Control.stars` and `Control.code` are for where the type can't say.")
                .next(format!("Write `shown_as: Control.{near}`, or remove it"))
                .edit(at, format!("Control.{near}")),
            );
            return None;
        };
        let (suits, reason, next) = match control {
            Control::Slider => (
                self.limits(field).is_some_and(|(min, max)| min < max),
                "A slider goes from the least a whole number may be to the most, so its type has both.",
                "Give it a `min:` and a `max:`",
            ),
            Control::Stars => (
                self.limits(field)
                    .is_some_and(|(min, max)| min == 1 && (2..=STARS).contains(&max)),
                "Stars are counted from one, so there is a star for each whole number from 1 to the most there may be, which is 10 or less.",
                "Give it `min: 1` and a `max:` from 2 to 10",
            ),
            Control::Code => (
                self.rule(field, |rules| rules.min_length)
                    .zip(self.most(field))
                    .is_some_and(|(min, max)| min == max && BOXES.contains(&max)),
                "A code has a box for each character, so how many it has is always the same.",
                "Give it a `min_length:` and a `max_length:` that are the same, from 3 to 12",
            ),
        };
        if !suits {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{}` can't be shown as `Control.{name}`", field.name),
                (at, "not for this type"),
                reason,
                format!("{next}, or remove `shown_as:`"),
            );
            return None;
        }
        Some(*control)
    }

    /// Joins the answer at `low` to the one its `up_to:` names, the two ends
    /// of one range.
    fn range(&mut self, out: &mut [FieldModel], low: usize, at: Span, fields: &[FieldDef]) {
        const REASON: &str = "A range is drawn as one question, its low end and then its high end, and nobody gets past it with the two the wrong way round.";
        let Some((first, rest)) = out.get_mut(low..).and_then(|out| out.split_first_mut()) else {
            return;
        };
        let named = first.up_to.clone().unwrap_or_default();
        let next = rest.first_mut().filter(|next| next.name == named);
        let Some(next) = next else {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{}` doesn't go up to the answer after it", first.name),
                (at, "not the next answer"),
                REASON,
                format!(
                    "Ask for the high end right after `{}`, and name it here",
                    first.name
                ),
            );
            return;
        };
        let ty = |name: &str| {
            let field = fields.iter().find(|field| field.name == *name)?;
            let built_on = self.lookup.structure(&field.declared).to_string();
            ENDS.contains(&built_on.as_str()).then_some(built_on)
        };
        let same = ty(&first.name).is_some() && ty(&first.name) == ty(&next.name);
        if !same || first.shown_as != next.shown_as || next.up_to.is_some() {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{}` and `{named}` aren't the two ends of a range", first.name),
                (at, "another kind of answer"),
                REASON,
                "Use two numbers, two dates or two times, both shown the same way, or remove `up_to:`",
            );
            return;
        }
        next.from = Some(first.name.clone());
    }

    /// Where each slider is to begin with, as it is always somewhere. The
    /// ends of a range begin at its ends, which is no answer to one that can
    /// be left out.
    fn resting(&mut self, out: &mut [FieldModel], fields: &[FieldDef], asked: &Asked) {
        for held in out {
            let slides = held.shown_as == Some(Control::Slider) && held.default.is_none();
            let Some((min, max)) = held.limits.filter(|_| slides) else {
                continue;
            };
            let high = held.from.is_some();
            held.default = Some(if high { max } else { min }.to_string());
            let field = fields.iter().find(|field| field.name == held.name);
            if !field.is_some_and(|field| !required(field)) {
                continue;
            }
            held.open = high || held.up_to.is_some();
            let at = asked.iter().find(|(name, _)| *name == held.name);
            if let Some((_, at)) = at.filter(|_| !held.open) {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("Nobody could leave `{}` out", held.name),
                    (at.clone(), "a slider is always somewhere"),
                    "What a slider is at is its answer, so one that can be left out has to say what it is then. The two ends of a range need no saying.",
                    format!("Give `{}` a `default:`, or remove `shown_as:`", held.name),
                );
            }
        }
    }

    /// Whether all that text may hold is digits, by its `pattern:`.
    fn digits(&self, field: &FieldDef) -> bool {
        self.rule(field, |rules| rules.pattern.clone())
            .is_some_and(|pattern| {
                let own = pattern.trim_start_matches('^').trim_end_matches('$');
                let rest = own.strip_prefix("[0-9]").or(own.strip_prefix("\\d"));
                rest.is_some_and(|rest| {
                    let counted = rest
                        .strip_prefix('{')
                        .and_then(|rest| rest.strip_suffix('}'));
                    matches!(rest, "" | "+" | "*")
                        || counted.is_some_and(|count| {
                            count
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || byte == b',')
                        })
                })
            })
    }

    /// The first of the rules `field` is held to that `of` finds something
    /// in: its own, then its type's.
    fn rule<T>(&self, field: &FieldDef, of: impl Fn(&Rules) -> Option<T>) -> Option<T> {
        let chain = self.lookup.rule_chain(field.declared.strip_nullable());
        of(&field.rules).or_else(|| chain.iter().find_map(|(_, rules)| of(rules)))
    }

    /// The least and the most a whole number may be, when it has both.
    fn limits(&self, field: &FieldDef) -> Option<(i64, i64)> {
        let whole = self.lookup.representation(&field.declared) == Some(Prim::Int);
        let limit = |of: fn(&Rules) -> Option<Num>| {
            let held = self.rule(field, of).filter(|held| held.scale == 0)?;
            i64::try_from(held.mantissa).ok()
        };
        whole.then_some(())?;
        limit(|rules| rules.min).zip(limit(|rules| rules.max))
    }

    /// The most characters text may have.
    fn most(&self, field: &FieldDef) -> Option<u64> {
        self.rule(field, |rules| rules.max_length)
    }

    /// `starts_as: LineView.how_many`: the field of the record or the row a
    /// button is on that its question `field` is answered with to begin
    /// with; `None` once it is said why it can't be.
    fn starts_as(
        &mut self,
        member: &ast::Member,
        key: Span,
        field: &FieldDef,
        page: Option<&Page<'_>>,
    ) -> Option<String> {
        const REASON: &str = "A button's question can start as what its record or its row holds already, so someone changes it rather than typing it again.";
        let Some(page) = page else {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{}` has nothing to start as", field.name),
                (key, "no record yet"),
                REASON,
                "Remove `starts_as:`",
            );
            return None;
        };
        let of = page.output;
        let at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let name = self.shown(member, key, STARTS_AS, of)?;
        let fields = self.lookup.fields(of).unwrap_or_default();
        let held = fields.iter().find(|held| held.name == name)?;
        if self.answers(&field.declared, &held.declared) {
            return Some(name);
        }
        let fits: Vec<String> = fields
            .iter()
            .filter(|held| self.answers(&field.declared, &held.declared))
            .map(|held| format!("`{of}.{}`", held.name))
            .collect();
        self.report(
            &rule::JOURNEY_FORM_INVALID,
            format!("`{}` can't start as `{of}.{name}`", field.name),
            (at, "another kind of value"),
            REASON,
            match fits.is_empty() {
                true => format!("Remove `starts_as:`, or give `{of}` a field of the same type"),
                false => format!("Use {}", crate::or_list(&fits)),
            },
        );
        None
    }

    /// Whether what a record holds as `held` answers a question of type
    /// `asked`.
    fn answers(&self, asked: &Ty, held: &Ty) -> bool {
        let (asked, held) = (asked.strip_nullable(), held.strip_nullable());
        if let (Ty::List(asked) | Ty::Set(asked), Ty::List(held) | Ty::Set(held)) = (asked, held) {
            // A basket's rows hold more than what was picked.
            return !matches!(self.lookup.structure(asked), Ty::Named(name)
                if self.lookup.fields(&name).is_some())
                && self.answers(asked, held);
        }
        if self.chosen(asked) || self.chosen(held) {
            return asked == held;
        }
        let (own, other) = (self.lookup.structure(asked), self.lookup.structure(held));
        own == other
            || self
                .lookup
                .representation(asked)
                .is_some_and(|prim| self.lookup.representation(held) == Some(prim))
    }

    /// Whether an answer of this type is several, and what its rows hold;
    /// `None` once it is said why nobody could give it.
    fn several(&mut self, name: &str, ty: &Ty, at: Span) -> Option<(bool, Option<Rows>)> {
        let ty = match ty {
            Ty::Nullable(inner) => inner.as_ref(),
            ty => ty,
        };
        let (Ty::List(item) | Ty::Set(item)) = ty else {
            return Some((false, None));
        };
        if matches!(item.as_ref(), Ty::Field(..)) && self.chosen(item) {
            return Some((true, None));
        }
        if let Ty::Named(named) = item.as_ref() {
            if matches!(self.lookup.def(named), Some(crate::types::Def::Enum { .. })) {
                return Some((true, None));
            }
            let fields = self.lookup.fields(named).unwrap_or_default();
            let ids: Vec<&FieldDef> = fields
                .iter()
                .filter(|field| matches!(field.declared, Ty::Field(..)))
                .filter(|field| self.chosen(&field.declared))
                .collect();
            let whole = |field: &&FieldDef| {
                self.lookup.representation(&field.declared) == Some(crate::types::Prim::Int)
            };
            let counts: Vec<&FieldDef> = fields.iter().filter(whole).collect();
            if let ([id], [count]) = (ids.as_slice(), counts.as_slice())
                && fields.iter().all(|field| {
                    !required(field) || field.name == id.name || field.name == count.name
                })
            {
                return Some((
                    true,
                    Some(Rows {
                        id: id.name.clone(),
                        count: count.name.clone(),
                    }),
                ));
            }
        }
        self.report(
            &rule::JOURNEY_FORM_INVALID,
            format!("Nobody could fill in `{name}`"),
            (at, "a list a page can't ask for"),
            "A page asks for several of an enum's values, several records, or a basket, whose rows hold a record's id and how many as an `Int`.",
            format!("Make each of `{name}` one of those"),
        );
        None
    }

    /// Whether an answer of this type is picked from other records: an
    /// entity's id, or a list whose rows hold one.
    fn chosen(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) => self.chosen(inner),
            Ty::Field(owner, path) => {
                path.len() == 1
                    && path[0] == "id"
                    && self.lookup.base(owner) == Some(FieldsBase::Entity)
            }
            Ty::Named(name) => self.lookup.fields(name).is_some_and(|fields| {
                fields.iter().any(|field| {
                    matches!(&field.declared, Ty::Field(..)) && self.chosen(&field.declared)
                })
            }),
            _ => false,
        }
    }

    /// A field's choices: the route that lists them and what each shows.
    fn choices(
        &mut self,
        block: ast::MemberList,
        at: Span,
        answers: &Answers<'_>,
    ) -> Option<Choices> {
        let before = self.out.len();
        let items = self.items(Some(block), "a field's choices", &CHOICE_ITEMS, &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        for (item, next) in [
            ("from", "Add `from: GET /<path>`"),
            ("name", "Add `name: <Output>.<field>`"),
        ] {
            if get(item).is_none() {
                self.report(
                    &rule::JOURNEY_FORM_CHOICES_REQUIRED,
                    format!("The choices have no `{item}:`"),
                    (at.clone(), "not given"),
                    "Choices come from a route that lists them, and each is shown by a name people know it by.",
                    next,
                );
            }
        }
        let (_, from, key) = get("from")?;
        let from_at = from
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(from, key.clone(), &FROM)?;
        let given = self.given(route, from_at.clone(), answers)?;
        let listed = match &route.output {
            Some(Ty::List(inner)) => Some(inner.as_ref()),
            Some(Ty::Opaque(name, args)) if name == "Page" && args.len() == 1 => Some(&args[0]),
            _ => None,
        };
        let Some(Ty::Named(item)) = listed else {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{label}` doesn't return a list"),
                (from_at, "nothing to choose from"),
                FROM.reason,
                "Name a route whose output is a `List` or a `Page`",
            );
            return None;
        };
        let mut shown = |item_name: &str| -> Option<String> {
            let (_, member, key) = get(item_name)?;
            self.shown(member, key.clone(), item_name, item)
        };
        let (name, price, left) = (shown("name"), shown("price"), shown("left"));
        if let Some(name) = &name
            && let Some(field) = self
                .lookup
                .fields(item)
                .and_then(|fields| fields.iter().find(|held| held.name == *name))
            && (matches!(field.declared, Ty::Nullable(_))
                || !super::general::shown(self.lookup, &field.declared))
        {
            let ty = field.declared.to_string();
            let (_, member, key) = get("name")?;
            let span = member
                .value()
                .map_or_else(|| key.clone(), |value| self.span(&value));
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{item}.{name}` can't name a choice"),
                (span, &format!("a `{ty}`")),
                "Each choice is known by its name, so every one has a name, which is text, a number, money, a date or an enum with words.",
                "Name a field of one of those types",
            );
        }
        let photo = get("photo").and_then(|(_, member, key)| self.photo(member, key.clone(), item));
        let component = match get("component") {
            Some((_, _, key)) if answers.page.is_some() => {
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    "A button's question can't have a component",
                    (key.clone(), "not in a form"),
                    "A component of the app's own draws a question of a journey's `form:`, which is a page of its own.",
                    "Remove `component:`, or give the whole page one that makes the call itself",
                );
                None
            }
            Some((_, member, key)) => self.question(member, key.clone(), item),
            None => None,
        };
        if self.out.len() > before {
            return None;
        }
        Some(Choices {
            from: label,
            item: item.clone(),
            given,
            name: name?,
            price,
            left,
            photo,
            component,
            first: false,
        })
    }

    /// `from: POST /api/snaps/slots`, on a field that takes a file: the
    /// route that gives the slot, and the entity's field it is for. `None`
    /// once it is said why a page can't send one there.
    fn file(
        &mut self,
        from: Option<(Span, ast::Member)>,
        own: usize,
        block: Option<&ast::MemberList>,
        (name, at): (&str, Span),
        page: Option<&[Segment]>,
    ) -> Option<FileModel> {
        let write = format!("Write `{name}: {{ from: POST /<path> }}` in a `fields: {{ }}` block");
        let Some((key, member)) = from else {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("Nothing says where `{name}` goes"),
                (at, "no route gives it a slot"),
                SLOT.reason,
                write,
            );
            return None;
        };
        if own > 0 || block.is_some_and(|block| block.member_items().count() > 1) {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("`{name}` is a file, which takes only `from:`"),
                (at, "holds something else"),
                "What a file may be, and how large, are its entity's to say, and the page says them from there.",
                format!("Leave only `from:` in `{name}`"),
            );
            return None;
        }
        let from_at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(&member, key, &SLOT)?;
        let slot = jadpo_std::files::UPLOAD_SLOT;
        let gives = matches!(&route.output, Some(Ty::Opaque(held, _)) if held == slot);
        if !gives || route.input.is_some() || !label.starts_with("POST ") {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("`{label}` doesn't just give a slot"),
                (from_at, "nowhere for the file to go"),
                "The page asks for a slot with nothing but its address, and sends the file there.",
                format!("Name a `POST` route with no `input:` and `output: {slot}`"),
            );
            return None;
        }
        let kept = super::kept_records(self.db, self.project);
        let lacks = params(&route.segments).into_iter().find(|held| {
            !page.is_some_and(|page| params(page).contains(held)) && !kept.fills(route, held)
        });
        if let Some(lacks) = lacks {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("Nothing gives `{label}` its `{{{lacks}}}`"),
                (from_at, "needs a value"),
                "The page asks for the slot as the file arrives, with only what its own address and the browser hold.",
                "Name a route whose path needs only those",
            );
            return None;
        }
        let found = self.slots(route);
        let [(entity, field)] = found.as_slice() else {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("`{label}` doesn't give a slot for one field"),
                (from_at, "not known what it takes"),
                "The page says what kinds of file it takes and how large, which are the settings of the one field its slot is for.",
                "Name a route whose action returns one entity's `<field>_upload()`",
            );
            return None;
        };
        let most = crate::data::data_model(self.db, self.project)
            .entity(entity)
            .and_then(|model| model.fields.iter().find(|held| held.name == *field))
            .and_then(|held| held.file.as_ref())
            .map(|file| file.max_size)?;
        if most > jadpo_std::files::SINGLE_SLOT_LIMIT {
            self.report(
                &rule::JOURNEY_FORM_FILE,
                format!("`{entity}.{field}` is too large to send from a page"),
                (from_at, "a slot in parts"),
                "A file of more than 100 MB is sent in parts, which a page can't do.",
                format!("Give `{entity}.{field}` a `max_size:` of `100mb` or less, or send it from an app of your own"),
            );
            return None;
        }
        Some(FileModel {
            from: label,
            entity: entity.clone(),
            field: field.clone(),
        })
    }

    /// Each entity's field that what `route` runs gives a slot for.
    fn slots(&self, route: &RouteModel) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut next: Vec<String> = route.run.iter().map(|run| run.name.clone()).collect();
        while let Some(name) = next.pop() {
            if seen.contains(&name) {
                continue;
            }
            for callable in named(self.db, self.project, &name) {
                for fact in &body_facts(self.db, self.project, callable).facts {
                    match fact {
                        Fact::Uploads(entity, field) => {
                            let found = (entity.clone(), field.clone());
                            if !out.contains(&found) {
                                out.push(found);
                            }
                        }
                        Fact::Action(called) => next.push(called.name().to_string()),
                        _ => {}
                    }
                }
            }
            seen.push(name);
        }
        out
    }

    /// The placeholders of `route` that answers fill; the rest are what the
    /// browser keeps. `None` once it is said why one has nothing to fill it.
    fn given(
        &mut self,
        route: &RouteModel,
        at: Span,
        answers: &Answers<'_>,
    ) -> Option<Vec<String>> {
        let kept = super::kept_records(self.db, self.project);
        let mut out = Vec::new();
        for segment in &route.segments {
            let Segment::Param { name, ty } = segment else {
                continue;
            };
            if answers
                .page
                .is_some_and(|page| params(page).contains(&name.as_str()))
            {
                continue;
            }
            let field = answers
                .fields
                .iter()
                .find(|field| field.name == *name && field.header.is_none());
            let before = answers.before.iter().any(|(held, _)| held == name);
            let (label, reason, next) = match field {
                Some(field)
                    if before && field.declared.strip_nullable() != ty && *ty != Ty::Error =>
                {
                    (
                        "another kind of value",
                        "An answer fills the placeholder of its name only when both are of the same type.",
                        format!(
                            "Give `{}.{name}` the type the route gives `{{{name}}}`",
                            answers.input
                        ),
                    )
                }
                Some(field) if before && !required(field) => (
                    "may have no answer",
                    "An answer that can be left out can't be what the next one depends on.",
                    format!("Make `{}.{name}` one that has to be given", answers.input),
                ),
                Some(_) if before => {
                    out.push(name.clone());
                    continue;
                }
                _ if kept.fills(route, name) => continue,
                Some(_) if answers.page.is_some() => (
                    "not answered yet",
                    "What a choice offers can depend only on what the button asks for before it.",
                    format!("Ask for `{name}` first in the button's `fields:`"),
                ),
                None if answers.page.is_some() => (
                    "needs a value",
                    "What a button's choice needs comes from the page's own address, an earlier answer, or what the browser keeps.",
                    format!(
                        "Ask for `{name}` first in the button's `fields:`, or put `{{{name}}}` in the page's `path:`"
                    ),
                ),
                Some(_) => (
                    "not answered yet",
                    "A step is drawn whole, so what it offers can depend only on the answers to the steps before it.",
                    format!("Ask for `{name}` in an earlier step of a form"),
                ),
                None => (
                    "needs a value",
                    "A form is filled in before there is a record, so the route's path can need only an earlier answer or what the browser keeps.",
                    "Name a route that needs neither, or ask for it in an earlier step".to_string(),
                ),
            };
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `from:` its `{{{name}}}`"),
                (at, label),
                reason,
                next,
            );
            return None;
        }
        self.sought(route, at, answers, &mut out).then_some(out)
    }

    /// The fields of a `GET` route's input that answers of their names fill,
    /// put in `out`; whether nothing it needs is left without one.
    fn sought(
        &mut self,
        route: &RouteModel,
        at: Span,
        answers: &Answers<'_>,
        out: &mut Vec<String>,
    ) -> bool {
        let Some(input) = route.input.as_deref() else {
            return true;
        };
        let several =
            |field: &FieldDef| matches!(self.lookup.structure(&field.declared), Ty::List(_));
        for wants in self.lookup.fields(input).unwrap_or_default() {
            let field = answers
                .fields
                .iter()
                .find(|field| field.name == wants.name && field.header.is_none())
                .filter(|_| wants.header.is_none())
                .filter(|_| answers.before.iter().any(|(held, _)| *held == wants.name))
                .filter(|field| !several(field) && !several(wants));
            let name = &wants.name;
            let (label, reason, next) = match field {
                Some(field)
                    if field.declared.strip_nullable() != wants.declared.strip_nullable() =>
                {
                    (
                        "another kind of value",
                        "An answer fills the field of its name only when both are of the same type.",
                        format!(
                            "Give `{}.{name}` and `{input}.{name}` the same type",
                            answers.input
                        ),
                    )
                }
                Some(field) if required(wants) && !required(field) => (
                    "may have no answer",
                    "An answer that can be left out can't be what the next one depends on.",
                    format!("Make `{input}.{name}` one that can be left out too"),
                ),
                Some(_) => {
                    out.push(name.clone());
                    continue;
                }
                None if required(wants) => (
                    "needs a value",
                    "What a route needs in its input comes from an earlier answer of the same name.",
                    format!(
                        "Ask for `{name}` before this, or make `{input}.{name}` `optional: true`"
                    ),
                ),
                None => continue,
            };
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `{}` its `{name}`", route.label()),
                (at, label),
                reason,
                next,
            );
            return false;
        }
        true
    }

    /// `check: { load: GET /baskets/{basket_id} rows: BasketView.lines }`:
    /// what the page lists as the answers are looked over.
    fn checked(
        &mut self,
        member: &ast::Member,
        key: Span,
        answers: &Answers<'_>,
    ) -> Option<CheckModel> {
        let items = self.items(member.block(), "a form's `check:`", &CHECK_ITEMS, &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        let Some((_, load, load_key)) = get("load") else {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                "`check:` doesn't say what it lists",
                (key, "needs `load:`"),
                CHECKED.reason,
                "Write `check: { load: GET /<path> rows: <Output>.<field> }`, or remove `check:`",
            );
            return None;
        };
        let load_at = load
            .value()
            .map_or_else(|| load_key.clone(), |value| self.span(&value));
        let (label, route) = self.route(load, load_key.clone(), &CHECKED)?;
        let given = self.given(route, load_at.clone(), answers)?;
        let rows = get("rows");
        let known = |ty: &Ty| match ty {
            Ty::Named(name) if self.lookup.fields(name).is_some() => Some(name.clone()),
            _ => None,
        };
        let (output, field, item) = match &route.output {
            Some(Ty::List(item)) if known(item).is_some() => {
                let item = known(item)?;
                if let Some((_, _, span)) = rows {
                    self.report(
                        &rule::JOURNEY_FORM_INVALID,
                        format!("`{label}` returns the list itself"),
                        (span.clone(), "nothing to pick a list from"),
                        "`rows:` names the field of a record that holds the list.",
                        "Remove `rows:`",
                    );
                    return None;
                }
                (item.clone(), None, item)
            }
            Some(output) if known(output).is_some() => {
                let output = known(output)?;
                let Some((_, rows, rows_key)) = rows else {
                    self.report(
                        &rule::JOURNEY_FORM_INVALID,
                        "`check:` doesn't say which list it shows",
                        (load_at, "returns one record"),
                        "`rows:` names the field of the record that holds the list.",
                        format!("Add `rows: {output}.<field>`"),
                    );
                    return None;
                };
                let (field, item) = self.rows(rows, rows_key.clone(), &output)?;
                (output, Some(field), item)
            }
            _ => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{label}` returns nothing to list"),
                    (load_at, "not a list, or a record with one"),
                    CHECKED.reason,
                    "Name a route whose `output:` is a `List`, or a type with a field that is one",
                );
                return None;
            }
        };
        let each = get("each").map(|(_, member, span)| (member, span.clone()));
        let rows = self.each(each.clone(), field, &item, (&[], None, false));
        if let Some((_, span)) = each
            && (rows.opens.is_some() || !rows.buttons.is_empty())
        {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                "A row here only shows something",
                (span, "opens a page, or has buttons"),
                "Someone looking over their answers hasn't sent them yet, and would lose them by going to another page.",
                "Remove `goes_to:` and `actions:` from this `each:`",
            );
            return None;
        }
        Some(CheckModel {
            load: label,
            given,
            output,
            rows,
        })
    }

    /// `agrees_to:`: what the page shows beside the answers as they are
    /// looked over, each a field of the input, sent as it was shown.
    fn agreed(
        &mut self,
        entries: Vec<(ast::Name, ast::Member)>,
        key: Span,
        (input, fields): (&str, &[FieldDef]),
        asked: &Asked,
    ) -> Vec<AgreedModel> {
        if entries.is_empty() {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                "`agrees_to:` shows nothing",
                (key, "nothing to agree to"),
                "`agrees_to:` names what someone is shown before they send the form, such as what they will pay.",
                "Write `agrees_to: { <field>: { from: GET /<path> name: <Output>.<field> } }`, or remove `agrees_to:`",
            );
        }
        let mut out: Vec<AgreedModel> = Vec::new();
        for (name, entry) in entries {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let span = self.span(&name);
            let field = fields
                .iter()
                .find(|field| field.name == text && field.header.is_none());
            let Some(field) = field else {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("`{input}` has no field `{text}`"),
                    (span, "nothing takes this"),
                    "What someone agreed to is sent with their answers, so the route can refuse it when it has changed.",
                    format!("Add `{text}` to `{input}`, or remove it"),
                );
                continue;
            };
            let twice = out.iter().any(|held| held.name == text);
            if twice || asked.iter().any(|(held, _)| *held == text) {
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("`{text}` is asked for twice"),
                    (span, "given again"),
                    "What someone agrees to is only shown, so no step asks for it and it is given once.",
                    format!("Remove one `{text}`"),
                );
                continue;
            }
            let answers = Answers {
                input,
                fields,
                before: asked,
                page: None,
            };
            out.extend(self.agrees(text, entry.block(), span, field, &answers));
        }
        out
    }

    /// One thing agreed to: the route that says it, and which field.
    fn agrees(
        &mut self,
        name: String,
        block: Option<ast::MemberList>,
        at: Span,
        field: &FieldDef,
        answers: &Answers<'_>,
    ) -> Option<AgreedModel> {
        let items = self.items(block, "something agreed to", &AGREED_ITEMS, &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        let (Some((_, from, from_key)), Some((_, shows, shows_key))) = (get("from"), get("name"))
        else {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{name}` doesn't say what is shown"),
                (at, "needs `from:` and `name:`"),
                AGREED.reason,
                format!("Write `{name}: {{ from: GET /<path> name: <Output>.<field> }}`"),
            );
            return None;
        };
        let from_at = from
            .value()
            .map_or_else(|| from_key.clone(), |value| self.span(&value));
        let (label, route) = self.route(from, from_key.clone(), &AGREED)?;
        let given = self.given(route, from_at.clone(), answers)?;
        let output = match &route.output {
            Some(Ty::Named(output)) if self.lookup.fields(output).is_some() => output,
            _ => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{label}` doesn't return one record"),
                    (from_at, "nothing to show"),
                    AGREED.reason,
                    "Name a route whose output is one type with fields",
                );
                return None;
            }
        };
        let shows_at = shows
            .value()
            .map_or_else(|| shows_key.clone(), |value| self.span(&value));
        let shows = self.shown(shows, shows_key.clone(), "name", output)?;
        let returned = self
            .lookup
            .fields(output)?
            .iter()
            .find(|held| held.name == shows)?;
        let read = matches!(
            self.lookup.representation(&field.declared),
            Some(Prim::Text | Prim::Int | Prim::Decimal | Prim::Money | Prim::CalendarDate)
        );
        if !read || self.chosen(&field.declared) {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("Nobody could agree to `{name}`"),
                (at, "not something people read"),
                "What someone agrees to is money, a number, a date or text.",
                format!("Ask for `{name}` in a step, or give it one of those types"),
            );
            return None;
        }
        let same =
            self.lookup.structure(&returned.declared) == self.lookup.structure(&field.declared);
        let empty = matches!(returned.declared, Ty::Nullable(_)) && required(field);
        if !same || empty {
            self.report(
                &rule::JOURNEY_FORM_INVALID,
                format!("`{output}.{shows}` isn't what `{name}` takes"),
                (shows_at, if same { "may be empty" } else { "another kind of value" }),
                "What was shown is sent as it is, so the route has to take what the other one returns.",
                format!("Give `{output}.{shows}` and `{}.{name}` the same type", answers.input),
            );
            return None;
        }
        Some(AgreedModel {
            name,
            from: label,
            shows,
            given,
        })
    }

    /// `name: ItemView.name`: a field of what the route returns.
    fn shown(&mut self, member: &ast::Member, key: Span, item: &str, of: &str) -> Option<String> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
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
        let fields = self.lookup.fields(of).unwrap_or_default();
        match named {
            Some((ty, field)) if ty == of && fields.iter().any(|held| held.name == field) => {
                Some(field)
            }
            named => {
                let near = named
                    .and_then(|(_, field)| {
                        nearest(&field, fields.iter().map(|held| held.name.as_str()))
                    })
                    .map_or_else(|| "<field>".to_string(), ToString::to_string);
                self.report(
                    &rule::JOURNEY_FORM_INVALID,
                    format!("`{item}:` isn't a field of `{of}`"),
                    (span, "not what the route returns"),
                    "A page shows only what its route returns.",
                    format!("Write `{item}: {of}.{near}`"),
                );
                None
            }
        }
    }

    /// `if_refused:`: each failure of the route the person can put right,
    /// with the answer to go back to.
    fn refused(
        &mut self,
        given: Option<(ast::Member, Span)>,
        form: Span,
        route: &RouteModel,
        (asked, agrees): (&Asked, bool),
    ) -> Vec<(String, String)> {
        let before = self.out.len();
        let mut out: Vec<(String, String)> = Vec::new();
        let at = given.as_ref().map_or(form, |(_, key)| key.clone());
        let entries = given
            .map(|(member, _)| tree::members(member.block()))
            .unwrap_or_default();
        for (name, entry) in entries {
            let Some(written) = tree::name_text(&name) else {
                continue;
            };
            let failure = self.lookup.canonical_name(&written);
            let span = self.span(&name);
            if !route.fails.contains(&failure) {
                self.report(
                    &rule::JOURNEY_FORM_REFUSAL,
                    format!("`{}` is never refused with `{written}`", route.label()),
                    (span, "can't happen"),
                    "A form says what to do about the failures its own route can answer with.",
                    format!("Remove `{written}`"),
                );
                continue;
            }
            if out.iter().any(|(held, _)| *held == failure) {
                self.report(
                    &rule::JOURNEY_FORM_REFUSAL,
                    format!("`{written}` is given twice"),
                    (span, "given again"),
                    "A refusal goes back to one answer.",
                    format!("Remove one `{written}`"),
                );
                continue;
            }
            let items = self.items(entry.block(), "a refusal", &["back_to"], &[]);
            let back = items.first().and_then(|(_, member, _)| {
                let value = member.value()?;
                Some((tree::written(value.syntax()), self.span(&value)))
            });
            match back {
                Some((field, _)) if asked.iter().any(|(held, _)| *held == field) => {
                    out.push((failure, field));
                }
                Some((field, _)) if field == CHECK && agrees => out.push((failure, field)),
                Some((field, at)) if field == CHECK => self.report(
                    &rule::JOURNEY_FORM_REFUSAL,
                    "Nothing on the page `check` could have changed",
                    (at, "the same answers again"),
                    "`check` is where someone looks over their answers. Going back there helps only when it shows something new, such as a price.",
                    "Add `agrees_to:` to the form, or write `back_to: <field>`",
                ),
                back => {
                    let (message, at) = match back {
                        Some((field, at)) => (format!("The form never asks for `{field}`"), at),
                        None => (format!("`{written}` doesn't say what to go back to"), span),
                    };
                    self.report(
                        &rule::JOURNEY_FORM_REFUSAL,
                        message,
                        (at, "no answer to change"),
                        "Someone who is refused goes back to the answer that caused it, with the rest still filled in.",
                        "Write `back_to: <field>`, a field the form asks for",
                    );
                }
            }
        }
        if self.out.len() > before {
            return out;
        }
        let kept = super::kept_records(self.db, self.project);
        let missing: Vec<String> = route
            .fails
            .iter()
            .filter(|failure| !kept.renews(route, failure))
            .filter(|failure| !out.iter().any(|(held, _)| held == *failure))
            .filter(|failure| kind_is(self.db, self.project, failure, &PUT_RIGHT))
            .map(|failure| format!("`{failure}`"))
            .collect();
        if !missing.is_empty() {
            let list = crate::and_list(&missing);
            self.report(
                &rule::JOURNEY_FORM_REFUSAL,
                format!("Nothing says what to do about {list}"),
                (at, "not every refusal"),
                "The route can refuse what was sent, and someone who is refused needs to know which answer to change.",
                format!("Add {list} to `if_refused:`, such as `<Failure>: {{ back_to: <field> }}`"),
            );
        }
        out
    }
}

/// Whether a failure's kind is one of `kinds`.
fn kind_is(db: &dyn Db, project: Project, failure: &str, kinds: &[&str]) -> bool {
    failure_info(db, project, Name::new(db, failure.to_string()))
        .as_ref()
        .and_then(|info| info.kind.as_deref())
        .is_some_and(|kind| kinds.contains(&kind))
}

/// The failures among `fails` that a button's page should prepare someone
/// for: those a rule of the app gives, never that a record is gone.
pub(super) fn put_right(db: &dyn Db, project: Project, fails: &[String]) -> Vec<String> {
    fails
        .iter()
        .filter(|failure| {
            kind_is(
                db,
                project,
                failure,
                &["conflict", "invalid_value", "rejected"],
            )
        })
        .cloned()
        .collect()
}

/// Whether the sender has to give a field.
pub(super) fn required(field: &FieldDef) -> bool {
    !field.optional && field.default.is_none() && !matches!(field.declared, Ty::Nullable(_))
}

/// Whether `starts_as:` in `member` says `Choice.first`.
fn starts_first(member: &ast::Member) -> bool {
    let written = member.value().as_ref().and_then(tree::dotted);
    written.is_some_and(|(first, rest)| {
        let [variant] = rest.as_slice() else {
            return false;
        };
        let (first, variant) = (tree::name_ref_text(&first), tree::name_ref_text(variant));
        (first.as_deref(), variant.as_deref()) == (Some(FIRST.0), Some(FIRST.1))
    })
}
