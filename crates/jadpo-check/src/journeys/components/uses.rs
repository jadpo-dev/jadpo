//! A page's `component:` (area 22, "An app's own components"): the
//! component is given what the page loads, and the page says which route
//! each of its calls is, so both sides are held to the declaration.

use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, Expr};

use super::super::form::required;
use super::super::{Named, Reader, Takes, params};
use super::{ComponentModel, SettingValue, reads};
use crate::routes::{RouteModel, Segment};
use crate::tree;
use crate::types::{Ty, TypeView};

/// What a page says about the component it uses.
const ITEMS: [&str; 2] = ["calls", "settings"];

/// One call, by the route the page gives it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CallModel {
    pub name: String,
    /// The route, as `jadpo routes` prints it.
    pub route: String,
    /// The names sent that go in the route's body, or its query when it
    /// has no body.
    pub fields: Vec<String>,
    /// The names sent that fill the route's path; its other placeholders
    /// are the page's own.
    pub path: Vec<String>,
}

/// A component as a page uses it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UseModel {
    pub domain: String,
    pub name: String,
    pub calls: Vec<CallModel>,
    /// Everything that can be set about it, as this page has it.
    pub settings: Vec<(String, SettingValue)>,
}

/// What a page that uses a component has.
pub(in crate::journeys) struct Page<'m> {
    pub segments: &'m [Segment],
    /// The route it loads.
    pub route: &'m RouteModel,
}

/// The component a `component:` names, and what it says about it.
fn written(member: &ast::Member) -> (Option<Expr>, Option<ast::MemberList>) {
    match member.value() {
        // `Piles { calls: ... }` reads as a record with those fields.
        Some(Expr::RecordExpr(record)) => (record.expr(), record.member_list()),
        other => (other, member.block()),
    }
}

/// The name of the component a `component:` names.
pub(in crate::journeys) fn used(member: &ast::Member) -> Option<String> {
    match written(member).0 {
        Some(Expr::NameRef(name)) => tree::name_ref_text(&name),
        _ => None,
    }
}

impl Reader<'_> {
    pub(in crate::journeys) fn uses(
        &mut self,
        member: &ast::Member,
        key: Span,
        page: &Page<'_>,
    ) -> Option<UseModel> {
        let (value, block) = written(member);
        let at = value.as_ref().map_or(key, |value| self.span(value));
        let model = self.named_component(member, at.clone())?;
        let before = self.out.len();
        self.supplied(&model, page, at.clone());
        let items = self.items(block, "a page's `component:`", &ITEMS, &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        let calls = self.used_calls(&model, get("calls"), page, at);
        let settings = self.used_settings(&model, get("settings"));
        (self.out.len() == before).then(|| UseModel {
            domain: model.domain.clone(),
            name: model.name.clone(),
            calls,
            settings,
        })
    }

    /// The component named, when its declaration reads.
    fn named_component(
        &mut self,
        member: &ast::Member,
        at: Span,
    ) -> Option<std::sync::Arc<ComponentModel>> {
        const WHY: &str =
            "A page draws what it loads with a component of its own domain, from `components/`.";
        let Some(name) = used(member) else {
            self.report(
                &rule::COMPONENT_USE_INVALID,
                "`component:` doesn't name a component",
                (at, "not a component's name"),
                WHY,
                "Write `component: <Name>`, or `component: <Name> { calls: { ... } }`",
            );
            return None;
        };
        let domain = self.lookup.domain().unwrap_or_default().to_string();
        let own = |path: &str| path.starts_with(&format!("domains/{domain}/"));
        let all: Vec<_> = reads(self.db, self.project)
            .filter(|read| own(&read.at.path))
            .collect();
        if let Some(read) = all.iter().find(|read| read.name == name) {
            return read.model.clone();
        }
        let elsewhere = reads(self.db, self.project)
            .find(|read| read.name == name)
            .map(|read| read.at.clone());
        let near = nearest(&name, all.iter().map(|read| read.name.as_str()));
        let problem = Diagnostic::new(
            &rule::COMPONENT_USE_INVALID,
            format!("The domain `{domain}` has no component `{name}`"),
        )
        .at(at.clone(), "not one of this domain's")
        .reason(WHY);
        self.out.push(match (elsewhere, near) {
            (Some(other), _) => problem
                .also(other, "another domain's")
                .next(format!("Give `{domain}` a component of its own, or put the page in the domain whose component it is")),
            (None, Some(near)) => problem
                .next(format!("Use `{near}` instead of `{name}`"))
                .edit(at, near),
            (None, None) => problem.next(format!(
                "Declare `component {name}` in `domains/{domain}/components/`"
            )),
        });
        None
    }

    /// Whether the page loads what the component takes.
    fn supplied(&mut self, model: &ComponentModel, page: &Page<'_>, at: Span) {
        let takes = model.takes();
        if page.route.output.as_ref() == Some(&takes) {
            return;
        }
        let label = page.route.label();
        let paged = matches!(
            &page.route.output,
            Some(Ty::Opaque(name, args))
                if name == "Page" && model.many && args.first() == Some(&Ty::Named(model.item.clone()))
        );
        let returns = page
            .route
            .output
            .as_ref()
            .map_or("nothing".to_string(), |ty| format!("`{ty}`"));
        let (reason, next) = match paged {
            true => (
                "A `Page` is only the first rows of a list, and a component has no way to ask for the rest or to say there are more.",
                format!("Load a route that returns `{takes}`"),
            ),
            false => (
                "The component's template and script are checked against what it takes, so the page has to give it exactly that.",
                format!("Load a route that returns `{takes}`, or change the component's `takes:`"),
            ),
        };
        self.report(
            &rule::COMPONENT_USE_INVALID,
            format!(
                "`{}` takes `{takes}`, and `{label}` returns {returns}",
                model.name
            ),
            (at, "given something else"),
            reason,
            next,
        );
    }

    fn used_calls(
        &mut self,
        model: &ComponentModel,
        given: Option<&(&'static str, ast::Member, Span)>,
        page: &Page<'_>,
        at: Span,
    ) -> Vec<CallModel> {
        let before = self.out.len();
        let written = match given {
            Some((_, member, key)) => self.named(member, key.clone(), "calls"),
            None => Vec::new(),
        };
        let mut out = Vec::new();
        for (name, member, span) in &written {
            let Some((_, sent)) = model.calls.iter().find(|(held, _)| held == name) else {
                self.unknown_use(model, "calls", name, span.clone());
                continue;
            };
            out.extend(self.used_call(name, sent, member, span.clone(), page));
        }
        if self.out.len() == before {
            for (name, _) in &model.calls {
                if written.iter().any(|(held, _, _)| held == name) {
                    continue;
                }
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    format!("Nothing says which route `{name}` calls"),
                    (at.clone(), "a call left out"),
                    "A component names its calls, and each page that uses it says which of the app's routes each is.",
                    format!("Add `calls: {{ {name}: POST /<path> }}`"),
                );
            }
        }
        out
    }

    fn used_call(
        &mut self,
        name: &str,
        sent: &[String],
        member: &ast::Member,
        key: Span,
        page: &Page<'_>,
    ) -> Option<CallModel> {
        let call = Named {
            item: name,
            takes: Takes::Change,
            example: "POST",
            reason: "A component calls one of the app's routes, so the route's sign-in, checks and logic always apply to it.",
        };
        let at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(member, key, &call)?;
        for (has, what) in [
            (route.confirm, "asks for a passkey"),
            (route.bot_check, "checks for a robot"),
            (route.sends.is_some(), "answers with a file"),
        ] {
            if has {
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    format!("A component can't call `{label}`, which {what}"),
                    (at.clone(), "needs more than a call"),
                    "A call sends what the component lists and is given the route's answer as data.",
                    "Name another route, or do this from a page's own button",
                );
                return None;
            }
        }
        let empty = Vec::new();
        let input = route.input.as_deref();
        let takes = input
            .and_then(|input| self.lookup.fields(input))
            .unwrap_or(&empty);
        let holes = params(&route.segments);
        let own = params(page.segments);
        let (mut fields, mut path) = (Vec::new(), Vec::new());
        for sent in sent {
            let hole = holes.contains(&sent.as_str());
            let field = takes
                .iter()
                .any(|field| field.name == *sent && field.header.is_none());
            if hole {
                path.push(sent.clone());
            }
            // One name may be both, and is then sent as both.
            if field {
                fields.push(sent.clone());
            }
            if !hole && !field {
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    format!("`{label}` doesn't take `{sent}`, which `{name}` sends"),
                    (at.clone(), "nothing takes it"),
                    "What a component sends would be dropped, so the change someone made would only seem to be kept.",
                    format!("Add `{sent}` to the route's input, or remove it from the component's `calls:`"),
                );
            }
        }
        let missing: Vec<String> = holes
            .iter()
            .filter(|hole| !own.contains(*hole))
            .map(|hole| (*hole).to_string())
            .chain(
                takes
                    .iter()
                    .filter(|field| required(field))
                    .map(|field| field.name.clone()),
            )
            .filter(|needed| !sent.contains(needed))
            .map(|needed| format!("`{needed}`"))
            .collect();
        if !missing.is_empty() {
            let list = crate::and_list(&missing);
            self.report(
                &rule::COMPONENT_USE_INVALID,
                format!("`{name}` never sends {list}, which `{label}` needs"),
                (at, "always refused"),
                "The route refuses a request without it, so every call would fail.",
                format!("Add {list} to `{name}` in the component's `calls:`, and send it from the script"),
            );
        }
        Some(CallModel {
            name: name.to_string(),
            route: label,
            fields,
            path,
        })
    }

    fn used_settings(
        &mut self,
        model: &ComponentModel,
        given: Option<&(&'static str, ast::Member, Span)>,
    ) -> Vec<(String, SettingValue)> {
        let mut out = model.settings.clone();
        let written = match given {
            Some((_, member, key)) => self.named(member, key.clone(), "settings"),
            None => Vec::new(),
        };
        for (name, member, span) in written {
            let Some((_, held)) = out.iter_mut().find(|(held, _)| *held == name) else {
                self.unknown_use(model, "settings", &name, span);
                continue;
            };
            let Some(value) = self.setting(&name, &member, span.clone()) else {
                continue;
            };
            if value.kind() != held.kind() {
                let at = member.value().map_or(span, |value| self.span(&value));
                self.report(
                    &rule::COMPONENT_USE_INVALID,
                    format!("`{name}` is {}", held.kind()),
                    (at, "another kind of value"),
                    "The value in the component's declaration says what kind of value the script expects.",
                    format!("Write {}", held.kind()),
                );
                continue;
            }
            *held = value;
        }
        out
    }

    fn unknown_use(&mut self, model: &ComponentModel, item: &str, name: &str, at: Span) {
        let names: Vec<&str> = match item {
            "calls" => model.calls.iter().map(|(name, _)| name.as_str()).collect(),
            _ => model
                .settings
                .iter()
                .map(|(name, _)| name.as_str())
                .collect(),
        };
        let problem = Diagnostic::new(
            &rule::COMPONENT_USE_INVALID,
            format!("`{}` has no `{name}` in its `{item}:`", model.name),
        )
        .at(at.clone(), "not declared")
        .reason("A page gives a component what its declaration lists, so nothing it is given goes unused.");
        self.out.push(match nearest(name, names.iter().copied()) {
            Some(near) => problem
                .next(format!("Use `{near}` instead of `{name}`"))
                .edit(at, near),
            None => problem.next(format!(
                "Remove `{name}`, or add it to the component's `{item}:`"
            )),
        });
    }
}
