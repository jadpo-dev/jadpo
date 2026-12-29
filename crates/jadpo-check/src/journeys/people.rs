//! Who may open a journey's page, and who sees what on it (area 22, "Who
//! sees what"). It all follows from the app: the routes say whether
//! someone signs in, and policy says who reads the record and who may
//! make each move. `only:` narrows who may open the page and never widens
//! it, since the routes still decide.

use std::collections::BTreeSet;

use jadpo_diag::{Span, rule};
use jadpo_std::http::Authentication;
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::{JourneyModel, Next, Reader, moves};
use crate::lookups::Name;
use crate::policy::reach::{admits, named_for, readers};
use crate::policy::{ActionWho, Grant, Policies, caller_kind};
use crate::routes::{RouteModel, Run};
use crate::tree::{self, node_span};

/// One kind of person: a role, or whoever a field of the record names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Person {
    /// As policy writes it: `FinanceRole.payer`, `Claim.manager_id`.
    pub written: String,
    /// What their words are kept under: `payer`, `manager_id`.
    pub name: String,
    pub who: ActionWho,
}

impl Person {
    /// Whether `grant` lets this kind of person in by name, whatever a
    /// `when:` asks besides.
    pub fn is_named_by(&self, grant: &Grant) -> bool {
        match (grant.unconditional(), &self.who) {
            (Grant::Caller { field, .. }, ActionWho::Field { field: own, .. }) => field == own,
            (
                Grant::Role {
                    membership, role, ..
                },
                ActionWho::Role {
                    membership: held,
                    role: own,
                },
            ) => membership == held && role == own,
            _ => false,
        }
    }
}

/// Who may use a route that a button calls.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pressers {
    /// The route, as `jadpo routes` prints it.
    pub route: String,
    /// The kinds of people it lets in.
    pub people: Vec<Person>,
    /// Whether it lets in everyone who opens the page.
    pub everyone: bool,
}

/// Who a journey's page is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct People {
    /// Whether opening it needs someone signed in, as its routes say.
    pub sign_in: bool,
    /// The roles `only:` keeps it to; none when it has no `only:`.
    pub only: Vec<Person>,
    /// Whom a stage's own words speak to, when several kinds of people
    /// may open the page.
    pub made_for: Option<Person>,
    /// The other kinds of people policy lets open it.
    pub others: Vec<Person>,
    /// Whether anyone else may, such as everyone signed in.
    pub open: bool,
    /// Who may use each button's route, once a route.
    pub pressers: Vec<Pressers>,
}

impl People {
    /// Who is told something of their own at a stage that waits for
    /// `turns`: whoever's turn it is, when the usual words speak to
    /// someone else; those who may be; and whether the rest need words
    /// that are true for them.
    pub fn seen_by(&self, next: &Next) -> (Vec<&Person>, Vec<&Person>, bool) {
        if self.made_for.is_none() {
            return (Vec::new(), Vec::new(), false);
        }
        let (turn, rest): (Vec<&Person>, Vec<&Person>) =
            self.others.iter().partition(|person| match next {
                Next::Waits(waits) => waits.iter().any(|(who, _)| *who == person.written),
                Next::Ends(_) => false,
            });
        let others = self.open || !rest.is_empty();
        (turn, rest, others)
    }
}

/// Where the names a journey writes are, for what is said of them.
pub(super) struct Written<'m> {
    pub at: Span,
    pub only: Option<&'m (&'static str, ast::Member, Span)>,
    pub made_for: Option<&'m (&'static str, ast::Member, Span)>,
    /// Each stage as written.
    pub stages: Vec<(String, ast::Member)>,
}

/// The members of a block, each by its whole name, `Claim.manager_id`.
pub(super) fn named(list: Option<ast::MemberList>) -> Vec<(String, ast::MemberKey, ast::Member)> {
    list.into_iter()
        .flat_map(|list| list.member_items())
        .filter_map(|item| match item {
            ast::MemberItem::Member(member) => {
                let key = member.member_key()?;
                Some((tree::written(key.syntax()), key, member))
            }
            _ => None,
        })
        .collect()
}

impl Reader<'_> {
    /// The person `written` names, on a journey following `entity`.
    fn person(&self, written: &str, entity: &str) -> Option<Person> {
        let (first, name) = written.split_once('.')?;
        let holder = self.lookup.canonical_name(first);
        let person = |who| Person {
            written: written.to_string(),
            name: name.to_string(),
            who,
        };
        if holder == entity {
            let model = crate::data::entity_model(
                self.db,
                self.project,
                Name::new(self.db, holder.clone()),
            )
            .as_ref()?;
            return caller_kind(self.db, self.project, model, name).map(|kind| {
                person(ActionWho::Field {
                    entity: holder.clone(),
                    field: name.to_string(),
                    kind,
                })
            });
        }
        self.role(written).map(person)
    }

    /// The role `written` names, `FinanceRole.payer`.
    fn role(&self, written: &str) -> Option<ActionWho> {
        let (first, role) = written.split_once('.')?;
        let roles = self.lookup.canonical_name(first);
        let membership = Policies::new(self.db, self.project)
            .memberships()
            .iter()
            .find(|membership| membership.roles == roles)?;
        self.variants(&roles)
            .iter()
            .any(|variant| variant == role)
            .then(|| ActionWho::Role {
                membership: membership.entity.clone(),
                role: role.to_string(),
            })
    }

    fn variants(&self, name: &str) -> Vec<String> {
        use crate::types::{Def, TypeView};
        match self.lookup.def(name) {
            Some(Def::Enum { variants }) => variants.iter().map(|v| v.name.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Whether what `run` does lets `who` in, on a page following
    /// `entity`.
    fn lets(&self, run: Option<&Run>, entity: &str, who: &ActionWho) -> bool {
        run.filter(|run| run.generated.is_none()).is_none_or(|run| {
            admits(
                self.db,
                self.project,
                (&self.lookup.canonical_name(&run.name), run.query),
                entity,
                who,
            )
        })
    }

    fn found(&self, label: &str) -> Option<&RouteModel> {
        crate::routes::groups(self.db, self.project)
            .routes()
            .map(|(_, route)| route)
            .find(|route| route.label() == label)
    }

    /// Who the page is for, held to what its routes and policy say.
    pub(super) fn people(&mut self, model: &JourneyModel, written: &Written<'_>) -> People {
        let entity = model.entity.as_str();
        let closed = |route: Option<&RouteModel>| {
            route.is_some_and(|route| route.authentication != Authentication::Public)
        };
        let load = self.found(&model.load).cloned();
        let submit = model
            .form
            .as_ref()
            .and_then(|form| self.found(&form.on_submit))
            .cloned();
        let sign_in = closed(load.as_ref());

        // Everyone policy lets read the record, by the name it gives them.
        let (reading, mut open) = readers(
            self.db,
            self.project,
            load.as_ref().and_then(|load| load.run.as_ref()),
            entity,
        );
        let mut kinds: Vec<Person> = reading
            .into_iter()
            .filter_map(|who| self.called(who))
            .collect();

        let mut only = Vec::new();
        if let Some((_, member, key)) = written.only {
            only = self.only(
                member,
                key,
                entity,
                sign_in,
                [load.as_ref(), submit.as_ref()],
            );
            if !only.is_empty() {
                open = false;
                kinds.clone_from(&only);
            }
        }

        let made_for = self.made_for(written, entity, &kinds, open);
        self.turns(model, written, &kinds, open);
        self.pressed(model, written, &kinds, open, sign_in);

        let pressers = self.pressers(model, &kinds, open);

        // Two people whose words would be kept under one name.
        let others: Vec<Person> = kinds
            .into_iter()
            .filter(|person| made_for.as_ref().is_none_or(|mine| mine != person))
            .collect();
        let mut names = BTreeSet::new();
        if made_for.is_some()
            && let Some(twice) = others.iter().find(|person| !names.insert(&person.name))
        {
            let at = written.made_for.map_or(&written.at, |(_, _, key)| key);
            self.report(
                &rule::JOURNEY_PERSON_INVALID,
                format!(
                    "Two kinds of people on this page are called `{}`",
                    twice.name
                ),
                (at.clone(), "their words would be mixed up"),
                "What each kind of person reads is kept under the last part of their name.",
                format!("Rename one `{}`", twice.name),
            );
        }
        People {
            sign_in: sign_in || closed(submit.as_ref()),
            only,
            made_for,
            others,
            open,
            pressers,
        }
    }

    /// Who may use each route the page's buttons call: of the people who
    /// open it, or, when anyone may, of those policy names for the route.
    fn pressers(&self, model: &JourneyModel, kinds: &[Person], open: bool) -> Vec<Pressers> {
        let mut out: Vec<Pressers> = Vec::new();
        for button in model.stages.iter().flat_map(|stage| &stage.buttons) {
            // One that only leaves for another site is for whoever opens the
            // page.
            let Some(on_press) = &button.on_press else {
                continue;
            };
            if out.iter().any(|held| held.route == *on_press) {
                continue;
            }
            let run = self.found(on_press).and_then(|route| route.run.as_ref());
            let mut people = kinds.to_vec();
            if open && let Some(run) = run.filter(|run| run.generated.is_none() && !run.query) {
                let name = self.lookup.canonical_name(&run.name);
                people.extend(
                    named_for(self.db, self.project, &name, &model.entity)
                        .into_iter()
                        .filter_map(|who| self.called(who)),
                );
            }
            let mut named: Vec<Person> = Vec::new();
            for person in people {
                if self.lets(run, &model.entity, &person.who)
                    && !named.iter().any(|held| held.who == person.who)
                {
                    named.push(person);
                }
            }
            out.push(Pressers {
                route: on_press.clone(),
                // One kind of person opens the page, and may use every
                // button on it.
                everyone: (!open && kinds.len() < 2)
                    || self.lets(run, &model.entity, &ActionWho::Signed),
                people: named,
            });
        }
        out
    }

    /// `who` with the name policy writes them by.
    fn called(&self, who: ActionWho) -> Option<Person> {
        let (holder, name) = match &who {
            ActionWho::Field { entity, field, .. } => (entity.clone(), field.clone()),
            ActionWho::Role { membership, role } => (
                Policies::new(self.db, self.project)
                    .membership(membership)?
                    .roles
                    .clone(),
                role.clone(),
            ),
            _ => return None,
        };
        Some(Person {
            written: format!("{holder}.{name}"),
            name,
            who,
        })
    }

    /// `only:`, one role or a list of them.
    fn only(
        &mut self,
        member: &ast::Member,
        key: &Span,
        entity: &str,
        sign_in: bool,
        routes: [Option<&RouteModel>; 2],
    ) -> Vec<Person> {
        const REASON: &str = "`only:` keeps a page to people with a role. The routes it uses still decide, so it can leave people out and never let more in.";
        if !sign_in {
            self.report(
                &rule::JOURNEY_ONLY_INVALID,
                "Nothing this page reads asks who is there, so `only:` can't be kept",
                (key.clone(), "anyone may open the page"),
                REASON,
                "Take `authentication: RouteAuthentication.none` off the route in `load:`, or remove `only:`",
            );
            return Vec::new();
        }
        let value = member.value();
        let entries: Vec<Expr> = match &value {
            Some(Expr::ListExpr(list)) => list.exprs().collect(),
            Some(other) => vec![other.clone()],
            None => Vec::new(),
        };
        if entries.is_empty() {
            self.report(
                &rule::JOURNEY_ONLY_INVALID,
                "`only:` names nobody",
                (key.clone(), "no role"),
                REASON,
                "Write `only: [<Roles>.<role>]`, or remove it",
            );
        }
        let mut out: Vec<Person> = Vec::new();
        for entry in entries {
            let text = tree::written(entry.syntax());
            let span = self.span(&entry);
            let Some(who) = self.role(&text) else {
                self.report(
                    &rule::JOURNEY_ONLY_INVALID,
                    format!("`{text}` isn't a role"),
                    (span, "not a membership's role"),
                    REASON,
                    "Name a role an entity's `membership:` gives, such as `<Roles>.<role>`",
                );
                continue;
            };
            if out.iter().any(|held| held.who == who) {
                self.report(
                    &rule::JOURNEY_ONLY_INVALID,
                    format!("`{text}` is given twice"),
                    (span, "given again"),
                    REASON,
                    format!("Remove one `{text}`"),
                );
                continue;
            }
            if let Some(route) = routes
                .into_iter()
                .flatten()
                .find(|route| !self.lets(route.run.as_ref(), entity, &who))
            {
                let label = route.label();
                self.report(
                    &rule::JOURNEY_ONLY_INVALID,
                    format!("`only:` lets in `{text}`, and `{label}` refuses them"),
                    (span, "refused by the route"),
                    REASON,
                    format!(
                        "Remove `{text}`, or let them in where policy says who may use `{label}`"
                    ),
                );
                continue;
            }
            out.extend(self.called(who));
        }
        out
    }

    /// `made_for:`, needed once two kinds of people may open the page.
    fn made_for(
        &mut self,
        written: &Written<'_>,
        entity: &str,
        kinds: &[Person],
        open: bool,
    ) -> Option<Person> {
        const REASON: &str = "A stage's words speak to one kind of person, as in \"Waiting for your manager\". Everyone else who may open the page reads words of their own.";
        let list = |kinds: &[Person]| {
            crate::or_list(
                &kinds
                    .iter()
                    .map(|person| format!("`{}`", person.written))
                    .collect::<Vec<_>>(),
            )
        };
        let Some((_, member, key)) = written.made_for else {
            if let [first, _, ..] = kinds {
                self.report(
                    &rule::JOURNEY_PERSON_INVALID,
                    "The page doesn't say whom its words are for",
                    (written.at.clone(), "several kinds of people may open it"),
                    &format!("{REASON} This one opens for {}.", list(kinds)),
                    format!(
                        "Add `made_for: {}`, or whichever its words speak to",
                        first.written
                    ),
                );
            }
            return None;
        };
        let value = member.value();
        let span = value
            .as_ref()
            .map_or_else(|| key.clone(), |value| self.span(value));
        let text = value.map_or_else(String::new, |value| tree::written(value.syntax()));
        let person = self.person(&text, entity);
        if let Some(person) = &person
            && (open || kinds.iter().any(|held| held.who == person.who))
        {
            return Some(person.clone());
        }
        let next = if kinds.is_empty() {
            "Remove `made_for:`".to_string()
        } else {
            format!("Use {}", list(kinds))
        };
        let (message, label) = if person.is_some() {
            (
                format!("`{text}` can't open this page"),
                "refused by policy",
            )
        } else {
            (
                "`made_for:` doesn't name a kind of person".to_string(),
                "not a role, or a field that names someone",
            )
        };
        self.report(
            &rule::JOURNEY_PERSON_INVALID,
            message,
            (span, label),
            REASON,
            next,
        );
        None
    }

    /// Whoever a stage waits for by the name policy gives them can open
    /// the page and move the record on there.
    fn turns(&mut self, model: &JourneyModel, written: &Written<'_>, kinds: &[Person], open: bool) {
        for (stage, member) in &written.stages {
            let Some(held) = model.stages.iter().find(|held| held.name == *stage) else {
                continue;
            };
            let Some((_, _, waits)) = named(member.block())
                .into_iter()
                .find(|(key, _, _)| key == "waits_for")
            else {
                continue;
            };
            for (who, key, _) in named(waits.block()) {
                if !who.contains('.') {
                    continue;
                }
                let span = node_span(self.path, key.syntax());
                let Some(person) = self.person(&who, &model.entity) else {
                    self.report(
                        &rule::JOURNEY_PERSON_INVALID,
                        format!("`{who}` isn't a kind of person"),
                        (span, "not a role, or a field that names someone"),
                        "A stage waits for a role, for whoever a field of the record names, or for someone outside the app by a plain name.",
                        format!("Use a role, a field of `{}` that refers to a user, or a plain name, `<who>: 7d`", model.entity),
                    );
                    continue;
                };
                if !open && !kinds.iter().any(|held| held.who == person.who) {
                    self.report(
                        &rule::JOURNEY_PERSON_INVALID,
                        format!("`{stage}` waits for `{who}`, who can't open this page"),
                        (span, "refused by policy"),
                        "Someone a stage waits for by name opens the page and does their part there.",
                        format!("Let `{who}` read `{}` in its `policy:`, or give them a plain name if they do it somewhere else", model.entity),
                    );
                    continue;
                }
                let helps = held.buttons.iter().any(|button| {
                    // Someone who leaves for another site does their part
                    // there.
                    let Some(on_press) = &button.on_press else {
                        return true;
                    };
                    self.found(on_press).is_some_and(|route| {
                        self.lets(route.run.as_ref(), &model.entity, &person.who)
                            && route.run.as_ref().is_some_and(|run| {
                                !moves(
                                    self.db,
                                    self.project,
                                    Name::new(self.db, self.lookup.canonical_name(&run.name)),
                                )
                                .transitions
                                .is_empty()
                            })
                    })
                });
                if !helps {
                    self.report(
                        &rule::JOURNEY_PERSON_INVALID,
                        format!("`{stage}` waits for `{who}`, and nothing on the page lets them move it on"),
                        (span, "no button they may use"),
                        "Someone a stage waits for by name opens the page and does their part there.",
                        "Add a button they may use to the stage's `actions:`, or give them a plain name if they do it somewhere else",
                    );
                }
            }
        }
    }

    /// Each button is one that somebody who may open the page may use.
    fn pressed(
        &mut self,
        model: &JourneyModel,
        written: &Written<'_>,
        kinds: &[Person],
        open: bool,
        sign_in: bool,
    ) {
        for (stage, member) in &written.stages {
            let Some(held) = model.stages.iter().find(|held| held.name == *stage) else {
                continue;
            };
            let entries = named(member.block())
                .into_iter()
                .find(|(key, _, _)| key == "actions")
                .map(|(_, _, actions)| named(actions.block()))
                .unwrap_or_default();
            for (name, key, _) in entries {
                let Some(route) = held
                    .buttons
                    .iter()
                    .find(|button| button.name == name)
                    .and_then(|button| self.found(button.on_press.as_deref()?))
                else {
                    continue;
                };
                let label = route.label();
                let span = node_span(self.path, key.syntax());
                if !sign_in && route.authentication != Authentication::Public {
                    self.report(
                        &rule::JOURNEY_BUTTON_UNUSABLE,
                        format!("`{name}` needs someone signed in, and this page never asks"),
                        (span, "refused to everyone here"),
                        "Whether a page asks people to sign in comes from the route it reads.",
                        format!("Read the page from a route that needs someone signed in, or let everyone use `{label}`"),
                    );
                } else if !open
                    && !kinds.is_empty()
                    && !kinds
                        .iter()
                        .any(|person| self.lets(route.run.as_ref(), &model.entity, &person.who))
                {
                    self.report(
                        &rule::JOURNEY_BUTTON_UNUSABLE,
                        format!("Nobody who may open this page may use `{name}`"),
                        (span, "shown to nobody"),
                        "A button shows only to people its route lets in, so this one would never be seen.",
                        format!("Remove `{name}`, or let someone who opens the page use `{label}`"),
                    );
                }
            }
        }
    }
}
