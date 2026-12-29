//! A journey's `form:` (area 22, "Forms"): what its page asks before there
//! is a record, held to the route it is sent to. The route's input says
//! what is needed, so each answer is asked for once and nothing else is;
//! its failures say what can be refused, so each one the person can put
//! right names the answer to go back to; and what it returns opens the
//! page of the record it made.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};

use super::{Named, Reader, params};
use crate::lookups::{Name, failure_info};
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{FieldDef, FieldsBase, Ty, TypeView};

/// What a `form:` holds.
const ITEMS: [&str; 3] = ["on_submit", "steps", "if_refused"];

/// What a step holds.
const STEP_ITEMS: [&str; 1] = ["fields"];

/// What a field with choices holds.
const CHOICE_ITEMS: [&str; 4] = ["from", "name", "price", "left"];

/// The kinds of failure a person can put right by changing an answer. A
/// form's route has no record in its path, so what isn't found is one they
/// chose. The rest are nothing they typed: what they may do, how often, or
/// a fault.
const PUT_RIGHT: [&str; 4] = ["conflict", "invalid_value", "not_found", "rejected"];

const ON_SUBMIT: Named = Named {
    item: "on_submit",
    reads: false,
    example: "POST",
    reason: "A form is sent to one of the app's routes, so the route's sign-in, checks and logic always apply to it.",
};

const FROM: Named = Named {
    item: "from",
    reads: true,
    example: "GET",
    reason: "The choices are what one of the app's `GET` routes returns, so nobody is offered one they may not see.",
};

/// Where a field's choices come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Choices {
    /// The route that lists them, as `jadpo routes` prints it, and what
    /// each one is.
    pub from: String,
    pub item: String,
    /// The field that names each one, and those that say what it costs
    /// and how many are left.
    pub name: String,
    pub price: Option<String>,
    pub left: Option<String>,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StepModel {
    pub name: String,
    pub fields: Vec<FieldModel>,
}

/// What a page asks before there is a record.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormModel {
    /// The route it is sent to, as `jadpo routes` prints it.
    pub on_submit: String,
    pub steps: Vec<StepModel>,
    /// Each failure the person can put right, and the field to go back to.
    pub refused: Vec<(String, String)>,
    /// The page's placeholders, and the field of the route's answer that
    /// gives each.
    pub opens: Vec<(String, String)>,
}

/// An answer already asked for, and where.
pub(super) type Asked = Vec<(String, Span)>;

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
        let (steps, asked) = get("steps")
            .map(|(steps, key)| self.steps(&steps, key, input, fields))
            .unwrap_or_default();
        let refused = self.refused(get("if_refused"), key, route, &asked);
        if self.out.len() > before {
            return None;
        }
        Some(FormModel {
            on_submit: label,
            steps,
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

    /// `steps:`: what each asks, and every answer asked for.
    fn steps(
        &mut self,
        member: &ast::Member,
        key: Span,
        input: &str,
        fields: &[FieldDef],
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
                .map(|(_, member, _)| self.fields(member, input, fields, &mut asked))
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
            asked.push((name.clone(), span.clone()));
            let choices = match (block, self.chosen(&field.declared)) {
                (Some(block), true) => match self.choices(block, span.clone()) {
                    Some(choices) => Some(choices),
                    None => continue,
                },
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
            let Some((many, rows)) = self.several(&name, &field.declared, span) else {
                continue;
            };
            out.push(FieldModel {
                name,
                many,
                rows,
                choices,
            });
        }
        out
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
    fn choices(&mut self, block: ast::MemberList, at: Span) -> Option<Choices> {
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
        if let Some(needs) = params(&route.segments).first() {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `from:` its `{{{needs}}}`"),
                (from_at, "needs a value"),
                "A form is filled in before there is a record, so the route's path can't need one.",
                "Name a route that lists the choices",
            );
            return None;
        }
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
        if self.out.len() > before {
            return None;
        }
        Some(Choices {
            from: label,
            item: item.clone(),
            name: name?,
            price,
            left,
        })
    }

    /// `name: ItemView.name`: a field of what the route lists.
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
                    (span, "not in the list"),
                    "Each choice shows only what the route that lists them returns.",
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
        asked: &Asked,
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
