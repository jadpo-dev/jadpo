//! `application { keeps: }` (area 22, "Kept between visits"; chunk PG10):
//! the id of a record each browser holds with nobody signed in, such as
//! its basket's. A route's placeholder of that name is filled from it
//! wherever a page's address doesn't give one, and the record is made the
//! first time a press needs it.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_syntax::ast::{self, AstNode};

use super::form::required;
use super::{Named, Reader, Takes, params};
use crate::emails::application;
use crate::lookups::Lookup;
use crate::routes::{RouteModel, Segment};
use crate::tree::{self, name_text};
use crate::types::{Prim, Ty, TypeView};

/// What each thing kept says of itself.
const ITEMS: [&str; 3] = ["made_by", "lasts", "renewed_on"];

/// The least and most a browser is asked to keep something, in seconds:
/// browsers themselves forget a cookie after 400 days.
const LEAST: u64 = 60 * 60;
const MOST: u64 = 400 * 24 * 60 * 60;

const MADE_BY: Named = Named {
    item: "made_by",
    takes: Takes::Change,
    example: "POST",
    reason: "The first press that needs one makes it, through one of the app's own routes.",
};

/// One thing a browser keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptModel {
    /// The placeholder it fills.
    pub name: String,
    /// The route that makes one, as `jadpo routes` prints it.
    pub made_by: String,
    /// How long after its last use it is forgotten.
    pub seconds: u64,
    /// The failures after which it is let go of.
    pub renewed_on: Vec<String>,
    /// What the placeholder is, the made record's `id`.
    ty: Ty,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub items: Vec<KeptModel>,
    pub problems: Vec<Diagnostic>,
}

impl Kept {
    /// Whether `failure` of `route` only means that what was kept is of no
    /// more use, so the press is tried again with a new one.
    pub(super) fn renews(&self, route: &RouteModel, failure: &str) -> bool {
        self.items.iter().any(|kept| {
            self.fills(route, &kept.name) && kept.renewed_on.iter().any(|held| held == failure)
        })
    }

    /// Whether it fills the placeholder `name` of `route`.
    pub(super) fn fills(&self, route: &RouteModel, name: &str) -> bool {
        let ty = route.segments.iter().find_map(|segment| match segment {
            Segment::Param { name: held, ty } if held == name => Some(ty),
            _ => None,
        });
        self.items
            .iter()
            .any(|kept| kept.name == name && Some(&kept.ty) == ty)
    }
}

/// What the project's app has browsers keep.
#[salsa::tracked(returns(ref))]
pub fn kept_records(db: &dyn Db, project: Project) -> Kept {
    let mut out = Kept::default();
    let lookup = Lookup::new(db, project);
    let sections = application(db, project);
    for (path, key, member) in &sections {
        if name_text(key).as_deref() != Some("keeps") {
            continue;
        }
        let mut reader = Reader {
            db,
            project,
            lookup: &lookup,
            path,
            out: Vec::new(),
            leads: Vec::new(),
            pictures: Vec::new(),
        };
        let entries = tree::members(member.block());
        if entries.is_empty() {
            let span = reader.span(key);
            reader.report(
                &rule::PAGE_KEPT_INVALID,
                "`keeps:` names nothing",
                (span, "nothing to keep"),
                "`keeps:` names what each browser holds between visits, as the app's routes name it in their paths.",
                "Write `keeps: { <placeholder>: { made_by: POST /<path> lasts: 30d } }`, or remove `keeps:`",
            );
        }
        for (name, entry) in entries {
            out.items.extend(reader.kept(&name, &entry));
        }
        out.problems.append(&mut reader.out);
    }
    out
}

impl Reader<'_> {
    fn kept(&mut self, name: &ast::Name, entry: &ast::Member) -> Option<KeptModel> {
        let before = self.out.len();
        let at = self.span(name);
        let name = name_text(name)?;
        let items = self.items(entry.block(), "something kept", &ITEMS, &[]);
        let get = |item: &str| {
            items
                .iter()
                .find(|(held, _, _)| *held == item)
                .map(|(_, member, span)| (member, span.clone()))
        };
        for (item, next) in [
            (
                "made_by",
                "Add `made_by: POST /<path>`, the route that makes one",
            ),
            ("lasts", "Add `lasts: 30d`"),
        ] {
            if get(item).is_none() && self.out.len() == before {
                self.report(
                    &rule::PAGE_KEPT_INVALID,
                    format!("`{name}` has no `{item}:`"),
                    (at.clone(), "not given"),
                    "What a browser keeps says how it is made and how long it is kept.",
                    next,
                );
            }
        }
        let seconds = get("lasts").and_then(|(member, key)| self.lasts(member, key));
        let (made, key) = get("made_by")?;
        let made_at = made
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (made_by, route) = self.route(made, key, &MADE_BY)?;
        let output = match &route.output {
            Some(Ty::Named(output)) => self.lookup.fields(output),
            _ => None,
        };
        let id = output
            .and_then(|fields| fields.iter().find(|field| field.name == "id"))
            .map(|field| field.declared.clone());
        let takes = route
            .input
            .as_deref()
            .and_then(|input| self.lookup.fields(input))
            .and_then(|fields| fields.iter().find(|field| required(field)));
        let wrong = if route.authentication.needs_caller() {
            Some((
                "needs someone signed in".to_string(),
                "Something is kept for people who aren't signed in. What someone signed in has belongs with them, in the app's own records.",
                "Name a route with `authentication: RouteAuthentication.none`".to_string(),
            ))
        } else if let Some(param) = params(&route.segments).first() {
            Some((
                format!("needs `{{{param}}}` in its path"),
                "It is made without asking anyone anything.",
                "Name a route whose path has no placeholder".to_string(),
            ))
        } else if let Some(field) = takes {
            Some((
                format!("needs `{}`", field.name),
                "It is made without asking anyone anything.",
                format!(
                    "Give `{}` a `default:`, or make it `optional: true`",
                    field.name
                ),
            ))
        } else if id.is_none() {
            Some((
                "returns no `id`".to_string(),
                "The browser keeps the `id` of what is made.",
                "Name a route whose output has an `id`".to_string(),
            ))
        } else if !id.as_ref().is_some_and(|id| self.is_uuid(id)) {
            Some((
                "makes something whose `id` isn't a `Uuid`".to_string(),
                "Nobody signs in to use what is kept, so whoever has its `id` can. Only a `Uuid` can't be guessed.",
                "Give the record an `id: Uuid`".to_string(),
            ))
        } else {
            None
        };
        if let Some((what, reason, next)) = wrong {
            self.report(
                &rule::PAGE_KEPT_INVALID,
                format!("`{made_by}` {what}"),
                (made_at, "can't make what is kept"),
                reason,
                next,
            );
            return None;
        }
        let ty = id?;
        let groups = crate::routes::groups(self.db, self.project);
        let named = |ty: Option<&Ty>| {
            groups.routes().any(|(_, route)| {
                route.segments.iter().any(|segment| match segment {
                    Segment::Param {
                        name: held,
                        ty: typed,
                    } => *held == name && ty.is_none_or(|ty| ty == typed),
                    Segment::Fixed(_) => false,
                })
            })
        };
        if !named(Some(&ty)) && crate::routes::routes_clean(self.db, self.project) {
            let (title, next) = match named(None) {
                true => (
                    format!("`{{{name}}}` in the app's routes isn't what `{made_by}` makes"),
                    "Name the route that makes one of those, or call this what the routes that take it do".to_string(),
                ),
                false => {
                    let all: Vec<&str> = groups
                        .routes()
                        .flat_map(|(_, route)| &route.segments)
                        .filter_map(|segment| match segment {
                            Segment::Param { name, ty: typed } if *typed == ty => {
                                Some(name.as_str())
                            }
                            _ => None,
                        })
                        .collect();
                    let near = nearest(&name, all.iter().copied()).or(all.first().copied());
                    (
                        format!("No route has `{{{name}}}` in its path"),
                        match near {
                            Some(near) => format!("Call it `{near}`, as the routes do"),
                            None => format!("Add a route such as `GET /<path>/{{{name}}}`"),
                        },
                    )
                }
            };
            self.report(
                &rule::PAGE_KEPT_INVALID,
                title,
                (at, "fills nothing"),
                "What is kept fills the placeholder of its name in the routes a page calls.",
                next,
            );
            return None;
        }
        let mut renewed_on = self.renewed_on(get("renewed_on").map(|(member, _)| member));
        // Nobody can use a record that is gone, whoever lists its failure.
        let gone = groups
            .routes()
            .filter(|(_, route)| {
                route.segments.iter().any(
                    |segment| matches!(segment, Segment::Param { name: held, .. } if *held == name),
                )
            })
            .flat_map(|(_, route)| &route.fails)
            .find(|failure| match &ty {
                Ty::Field(entity, _) => failure.strip_suffix("NotFound") == Some(entity.as_str()),
                _ => false,
            });
        if let Some(gone) = gone.filter(|gone| !renewed_on.contains(gone)) {
            renewed_on.push(gone.clone());
        }
        (self.out.len() == before).then_some(KeptModel {
            name,
            made_by,
            seconds: seconds?,
            renewed_on,
            ty,
        })
    }

    /// Whether `ty` is a `Uuid`, or the field of a record that is one.
    fn is_uuid(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Prim(Prim::Uuid) => true,
            Ty::Field(entity, path) => self.lookup.fields(entity).is_some_and(|fields| {
                let mut held = fields
                    .iter()
                    .filter(|field| path.as_slice() == [field.name.as_str()]);
                held.any(|field| field.declared == Ty::Prim(Prim::Uuid))
            }),
            _ => false,
        }
    }

    /// `lasts: 30d`.
    fn lasts(&mut self, member: &ast::Member, key: jadpo_diag::Span) -> Option<u64> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let seconds = value
            .and_then(|value| jadpo_std::Dur::parse(&tree::written(value.syntax())))
            .map(|lasts| lasts.millis / 1000)
            .and_then(|seconds| u64::try_from(seconds).ok())
            .filter(|seconds| (LEAST..=MOST).contains(seconds));
        if seconds.is_none() {
            self.report(
                &rule::PAGE_KEPT_INVALID,
                "`lasts:` isn't from an hour to 400 days",
                (span, "how long it is kept"),
                "It is how long after someone last used it their browser forgets it, and no browser keeps anything for more than 400 days.",
                "Write `lasts: 30d`",
            );
        }
        seconds
    }

    /// `renewed_on: [BasketBought]`.
    fn renewed_on(&mut self, member: Option<&ast::Member>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let Some(value) = member.and_then(ast::Member::value) else {
            return out;
        };
        let span = self.span(&value);
        let written = match &value {
            ast::Expr::ListExpr(list) => list
                .exprs()
                .map(|item| (tree::written(item.syntax()), self.span(&item)))
                .collect(),
            other => vec![(tree::written(other.syntax()), span)],
        };
        for (written, at) in written {
            let failure = self.lookup.canonical_name(&written);
            let groups = crate::routes::groups(self.db, self.project);
            if groups
                .routes()
                .any(|(_, route)| route.fails.contains(&failure))
            {
                if !out.contains(&failure) {
                    out.push(failure);
                }
                continue;
            }
            self.report(
                &rule::PAGE_KEPT_INVALID,
                format!("No route is refused with `{written}`"),
                (at, "can't happen"),
                "What is kept is let go of when one of the app's routes answers with one of these failures.",
                format!("Remove `{written}`"),
            );
        }
        out
    }
}
