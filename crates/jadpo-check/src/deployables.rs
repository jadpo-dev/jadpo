//! Deployables (area 14, "Deployables"; area 11, question 24; roadmap chunk
//! 8.1o2): `application { deployables: { } }` in `app.jadpo` declares
//! each program the app is built into, what it serves and runs and what
//! it is built for:
//!
//! ```text
//! deployables: {
//!     kiosk: {
//!         serves: [main, webhooks]
//!         runs: [Trigger.schedules, Trigger.subscribers]
//!         target: Target.native
//!     }
//! }
//! ```
//!
//! With none declared there is one deployable, `app`, which serves every
//! API and runs everything, and which has no target until a build asks
//! for one: `jadpo build` builds it natively, and
//! no driver is refused for it. Once declared, every API with routes must
//! be served by one, and the app's schedules and subscribers run by one
//! ([`unserved`]).
//!
//! [`reaches`] follows what each deployable reaches, from the routes of
//! the APIs it serves, the background work it runs and what Jadpo runs by
//! name (chunk 8.1o3: the actions `on_first_sign_in:` and `magic_link: {
//! send: }` name, the email templates and the provider packages' `decode:`
//! and `encode:`), through every callable those call, to the connections
//! they use, which is what its program holds (`jadpo_plan::Plan::
//! for_deployable`); a deployable that
//! declares a target is refused each one whose driver that target can't
//! run, naming the alternative ([`target_problems`]): the disk and a
//! service Jadpo runs (`runs:`) without `host:` on Workers, a Cloudflare
//! queue or rate-limiting binding in a native deployable, and SMTP on port
//! 25, which Workers blocks; one built for Workers that serves an API
//! needs a store its rate limits are counted in (area 16; chunk 8.2m2);
//! and one built for Workers that runs the schedules is refused each
//! schedule more often than once a minute, which its minute's cron can't
//! run (chunk 8.2f). Its `max_concurrent:` caps on Workers count per
//! instance, which [`per_instance`] lists for the network report.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::body::{Body, Callee, Expr as BodyExpr, Node};
use jadpo_graph::{Detail, EdgeKind, Key, Kind};
use jadpo_std::batch::BatchOp;
use jadpo_std::{ClientAddressSource, DeployTarget, Runs, Trigger};
use jadpo_syntax::ast::{self, AstNode, Expr};

use crate::config::singletons;
use crate::data::ConnectionKind;
use crate::tree::{self, node_span};
use crate::types::Const;

/// The one deployable of an app that declares none.
pub const APP: &str = "app";

/// What a deployable's entry may hold.
pub const SETTINGS: [&str; 3] = ["serves", "runs", "target"];

/// The API the routes of every connection's webhooks are in (area 7,
/// "Webhooks").
const WEBHOOKS: &str = crate::webhooks::DEFAULT_PREFIX;

/// One deployable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployable {
    pub name: String,
    /// Where its name is written; `None` for `app`, which nothing declares.
    pub at: Option<Span>,
    /// The APIs it serves, in the order written, each once.
    pub serves: Vec<String>,
    /// The background work it runs.
    pub runs: Runs,
    /// The target it declares, and where; `None` for one that declares
    /// none, which is built natively and holds no driver to a target.
    pub target: Option<(DeployTarget, Span)>,
}

impl Deployable {
    /// What `jadpo build` builds it for: its target, or native.
    pub fn builds_for(&self) -> DeployTarget {
        self.target
            .as_ref()
            .map_or(DeployTarget::Native, |(target, _)| *target)
    }

    /// Whether it serves API `api`.
    pub fn serves(&self, api: &str) -> bool {
        self.serves.iter().any(|served| served == api)
    }

    /// What it runs, as `runs:` writes it: `schedules, subscribers`.
    pub fn runs_words(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.runs.schedules {
            out.push(Trigger::Schedules.name());
        }
        if self.runs.subscribers {
            out.push(Trigger::Subscribers.name());
        }
        out
    }
}

/// The app's deployables and the problems in declaring them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deployables {
    /// Whether `app.jadpo` declares `deployables:`.
    pub declared: bool,
    /// The declared ones in name order, or `app` alone.
    pub list: Vec<Deployable>,
    /// Where `deployables:` is written.
    pub at: Option<Span>,
    pub problems: Vec<Diagnostic>,
}

impl Deployables {
    pub fn get(&self, name: &str) -> Option<&Deployable> {
        self.list.iter().find(|deployable| deployable.name == name)
    }

    /// Their names, in order.
    pub fn names(&self) -> Vec<&str> {
        self.list
            .iter()
            .map(|deployable| deployable.name.as_str())
            .collect()
    }
}

/// The APIs a deployable can serve: each the app declares, or `main`,
/// and `webhooks` when connections receive webhooks and the app declares
/// no API of that name.
pub fn api_names(db: &dyn Db, project: Project) -> Vec<String> {
    let mut out: Vec<String> = crate::routes::api_table(db, project)
        .apis
        .iter()
        .map(|api| api.name.clone())
        .collect();
    if !crate::webhooks::webhooks(db, project).routes.is_empty()
        && !out.iter().any(|api| api == WEBHOOKS)
    {
        out.push(WEBHOOKS.to_string());
    }
    out.sort();
    out
}

/// The app's deployables, as `app.jadpo` declares them.
#[salsa::tracked(returns(ref))]
pub fn deployables(db: &dyn Db, project: Project) -> Deployables {
    let mut out = Deployables::default();
    let apis = api_names(db, project);
    let mut declared: BTreeMap<String, Deployable> = BTreeMap::new();
    for found in singletons(db, project, "application") {
        for (key, member) in tree::members(found.list.clone()) {
            if tree::name_text(&key).as_deref() != Some("deployables") {
                continue;
            }
            out.declared = true;
            let at = node_span(&found.path, key.syntax());
            out.at.get_or_insert_with(|| at.clone());
            let Some(block) = member.block() else {
                out.problems.push(
                    invalid("`deployables:` isn't a block", at, "a block goes here")
                        .reason("`deployables:` names each program the app is built into, with what it serves, what it runs and its target: `deployables: { api: { serves: [main] target: Target.native } }`.")
                        .next("Write `deployables: { <name>: { serves: [<api>] runs: [Trigger.<trigger>] target: Target.<target> } }`"),
                );
                continue;
            };
            let entries = tree::members(Some(block));
            if entries.is_empty() {
                out.problems.push(
                    invalid("`deployables:` names no deployable", at.clone(), "empty")
                        .reason("With `deployables:` declared, the app is built into exactly the deployables it names, so an empty one would build nothing; without it, the app has one deployable, `app`, which serves every API and runs everything.")
                        .next("Name a deployable, `deployables: { api: { serves: [main] } }`, or remove `deployables:`"),
                );
            }
            let mut reader = Reader {
                path: &found.path,
                apis: &apis,
                problems: &mut out.problems,
            };
            for (name, entry) in entries {
                let Some(text) = tree::name_text(&name) else {
                    continue;
                };
                let span = node_span(&found.path, name.syntax());
                if let Some(deployable) = reader.deployable(&text, span, &entry) {
                    declared.insert(text, deployable);
                }
            }
        }
    }
    out.list = if out.declared {
        declared.into_values().collect()
    } else {
        vec![Deployable {
            name: APP.to_string(),
            at: None,
            serves: apis,
            runs: Runs::EVERYTHING,
            target: None,
        }]
    };
    out
}

/// The problems in declaring the app's deployables, and those with what
/// they serve, run and reach.
#[salsa::tracked(returns(ref))]
pub fn deployable_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let deployables = deployables(db, project);
    let mut out = deployables.problems.clone();
    // What a deployable serves, runs and reaches is checked once every
    // one reads cleanly, so a misspelling isn't followed by its knock-on
    // errors.
    if deployables.declared && out.is_empty() {
        out.extend(unserved(db, project, deployables));
        out.extend(settle_problems(db, project, deployables));
        out.extend(target_problems(db, project));
        out.extend(matter_shared(db, project));
    }
    // A route no deployable serves may be the one that reaches it, so
    // what is wrong above is said alone.
    if out.is_empty() {
        out.extend(border_router_unused(db, project));
    }
    out
}

/// `connection.border_router_unused` (area 11, "Jadpo as a border
/// router"): `border_router: true` on a Matter connection that none of the
/// app's deployables reaches. Only the one that reaches it runs its radio,
/// so nothing would route for its Thread network.
fn border_router_unused(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let connections = crate::matter::matter_connections(db, project);
    if !connections.problems.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for matter in &connections.list {
        let Some(at) = matter.border_router() else {
            continue;
        };
        let home = &matter.name;
        if reaches(db, project)
            .iter()
            .any(|reached| reached.connections.contains_key(home))
        {
            continue;
        }
        out.push(
            Diagnostic::new(
                &rule::CONNECTION_BORDER_ROUTER_UNUSED,
                format!(
                    "`{home}` makes Jadpo a border router, and no code the app runs reaches `{home}`"
                ),
            )
            .at(at.clone(), "nothing would route")
            .reason(format!(
                "The deployable that reaches a Matter connection runs its radio, and is its Thread network's border router. A deployable reaches `{home}` when a route or tool it serves, or a subscriber or schedule it runs, calls it, or when it runs subscribers and `receiving:` lists `{home}`'s events. None does, so no server would open the radio or route anything."
            ))
            .next(format!(
                "Call `{home}` from an action that a route, a subscriber or a schedule runs, list the events you take from it in `receiving:`, or remove `border_router: true`"
            )),
        );
    }
    out
}

/// `deployable.matter_shared` (area 11, "Where it runs"; chunk MT3): of
/// an app's deployables, one reaches a Matter connection, since one
/// server holds its fabric and keeps the devices' sessions.
fn matter_shared(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let deployables = deployables(db, project);
    let kinds = crate::data::connections(db, project);
    let mut holders: BTreeMap<String, Vec<(&Deployable, &Via)>> = BTreeMap::new();
    for (deployable, reached) in deployables.list.iter().zip(reaches(db, project)) {
        for (name, via) in &reached.connections {
            if kinds.kind(name) == Some(ConnectionKind::Matter) {
                holders
                    .entry(name.clone())
                    .or_default()
                    .push((deployable, via));
            }
        }
    }
    let declared = connection_spans(db, project);
    let mut out = Vec::new();
    for (name, held) in holders {
        if held.len() < 2 {
            continue;
        }
        let Some(span) = declared.get(&name) else {
            continue;
        };
        let names: Vec<String> = held
            .iter()
            .map(|(deployable, _)| format!("`{}`", deployable.name))
            .collect();
        let ways: Vec<String> = held
            .iter()
            .map(|(deployable, via)| format!("`{}` {}", deployable.name, via.words()))
            .collect();
        let each = if held.len() == 2 { "both" } else { "each" };
        let mut problem = Diagnostic::new(
            &rule::DEPLOYABLE_MATTER_SHARED,
            format!(
                "{} {each} reach `{name}`, whose fabric one deployable holds",
                crate::and_list(&names)
            ),
        )
        .at(span.clone(), "one fabric");
        for (deployable, _) in &held {
            if let Some(at) = &deployable.at {
                problem = problem.also(at.clone(), "reaches it");
            }
        }
        out.push(
            problem
                .reason(format!(
                    "One server holds a Matter connection's fabric, by a lock in the events store, and keeps each device's session, so only one deployable may reach it: {}.",
                    crate::and_list(&ways)
                ))
                .next(format!(
                    "Serve the routes that reach `{name}` and run the subscribers and schedules that do from one deployable"
                )),
        );
    }
    out
}

struct Reader<'a> {
    path: &'a str,
    apis: &'a [String],
    problems: &'a mut Vec<Diagnostic>,
}

impl Reader<'_> {
    fn deployable(&mut self, name: &str, at: Span, entry: &ast::Member) -> Option<Deployable> {
        let Some(list) = entry.block() else {
            self.problems.push(
                invalid(format!("`{name}` isn't a block"), at, "a block goes here")
                    .reason("Each deployable says what it serves, what it runs and its target: `api: { serves: [main] target: Target.native }`.")
                    .next(format!("Write `{name}: {{ serves: [<api>] runs: [Trigger.<trigger>] target: Target.<target> }}`")),
            );
            return None;
        };
        let mut deployable = Deployable {
            name: name.to_string(),
            at: Some(at.clone()),
            serves: Vec::new(),
            runs: Runs {
                schedules: false,
                subscribers: false,
            },
            target: None,
        };
        let before = self.problems.len();
        for (key, member) in tree::members(Some(list)) {
            let Some(setting) = tree::name_text(&key) else {
                continue;
            };
            let key_span = node_span(self.path, key.syntax());
            match setting.as_str() {
                "serves" => deployable.serves = self.serves(name, &key_span, &member),
                "runs" => deployable.runs = self.runs(name, &key_span, &member),
                "target" => deployable.target = self.target(&key_span, &member),
                other => {
                    let near = nearest(other, SETTINGS);
                    let problem = invalid(
                        format!("`{other}` isn't a setting of a deployable"),
                        key_span.clone(),
                        "not a setting",
                    )
                    .reason(format!(
                        "A deployable takes `serves:`, the APIs it serves, `runs:`, the background work it runs, and `target:`, what it is built for.{}",
                        near.map_or_else(String::new, |near| format!(" Did you mean `{near}`?"))
                    ));
                    self.problems.push(match near {
                        Some(near) => problem
                            .next(format!("Use `{near}` instead of `{other}`"))
                            .edit(key_span, near),
                        None => problem.next(format!("Remove `{other}:`")),
                    });
                }
            }
        }
        let idle = Runs {
            schedules: false,
            subscribers: false,
        };
        if self.problems.len() == before && deployable.serves.is_empty() && deployable.runs == idle
        {
            self.problems.push(
                Diagnostic::new(
                    &rule::DEPLOYABLE_EMPTY,
                    format!("`{name}` serves nothing and runs nothing"),
                )
                .at(at, "does nothing")
                .reason("A deployable serves APIs, `serves: [main]`, runs background work, `runs: [Trigger.schedules]`, or both; one that does neither would only answer its health checks.")
                .next(format!("Give `{name}` `serves:` or `runs:`, or remove it")),
            );
        }
        Some(deployable)
    }

    /// The items of `serves:` or `runs:`, each with where it is written;
    /// `None` when the value isn't a list, which is reported.
    fn items(
        &mut self,
        deployable: &str,
        setting: &str,
        key_span: &Span,
        member: &ast::Member,
        form: &str,
    ) -> Option<Vec<(Expr, Span)>> {
        let value = member.value();
        let Some(Expr::ListExpr(list)) = &value else {
            let span = value
                .as_ref()
                .map_or_else(|| key_span.clone(), |v| node_span(self.path, v.syntax()));
            self.problems.push(
                invalid(
                    format!("`{deployable}`'s `{setting}:` isn't a list"),
                    span,
                    "not a list",
                )
                .reason(format!("`{setting}:` is a list, `{setting}: [{form}]`."))
                .next(format!("Write `{setting}: [{form}]`")),
            );
            return None;
        };
        Some(
            list.exprs()
                .map(|item| {
                    let span = node_span(self.path, item.syntax());
                    (item, span)
                })
                .collect(),
        )
    }

    fn serves(&mut self, deployable: &str, key_span: &Span, member: &ast::Member) -> Vec<String> {
        let Some(items) = self.items(deployable, "serves", key_span, member, "<api>") else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for (item, span) in items {
            let name = match &item {
                Expr::NameRef(name) => tree::name_ref_text(name),
                _ => None,
            };
            let Some(api) = name else {
                self.problems.push(
                    invalid(
                        format!("`{deployable}`'s `serves:` lists something other than an API"),
                        span,
                        "not an API's name",
                    )
                    .reason("`serves:` lists the APIs the deployable serves by name, as `apis:` declares them: `serves: [main, webhooks]`.")
                    .next("Write each API's name, `serves: [<api>]`"),
                );
                continue;
            };
            if out.contains(&api) {
                self.problems.push(twice(&api, span, deployable, "serves"));
                continue;
            }
            if !self.apis.contains(&api) {
                let near = nearest(&api, self.apis.iter().map(String::as_str));
                let problem = Diagnostic::new(
                    &rule::DEPLOYABLE_API_UNKNOWN,
                    format!("`{api}` isn't one of the app's APIs"),
                )
                .at(span.clone(), "no such API")
                .reason(format!(
                    "`serves:` names APIs the app has: {}.{}",
                    listed(self.apis),
                    near.map_or_else(String::new, |near| format!(" Did you mean `{near}`?"))
                ));
                self.problems.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{api}`"))
                        .edit(span, near),
                    None => problem.next(format!(
                        "Serve one of the app's APIs, or declare `{api}` in `apis:`"
                    )),
                });
                continue;
            }
            out.push(api);
        }
        out
    }

    fn runs(&mut self, deployable: &str, key_span: &Span, member: &ast::Member) -> Runs {
        let mut out = Runs {
            schedules: false,
            subscribers: false,
        };
        let Some(items) = self.items(
            deployable,
            "runs",
            key_span,
            member,
            "Trigger.schedules, Trigger.subscribers",
        ) else {
            return out;
        };
        for (item, span) in items {
            let written = tree::written(item.syntax());
            let names = match Const::from_expr(&item) {
                Const::Path(names) => names,
                _ => Vec::new(),
            };
            let trigger = match names.as_slice() {
                [host, variant] if host == Trigger::NAME => Trigger::from_name(variant),
                _ => None,
            };
            let Some(trigger) = trigger else {
                let variant = match names.as_slice() {
                    [_, variant] => variant.as_str(),
                    _ => written.as_str(),
                };
                let near = nearest(variant, Trigger::NAMES.iter().copied());
                let problem = Diagnostic::new(
                    &rule::DEPLOYABLE_TRIGGER_UNKNOWN,
                    format!("`{written}` isn't background work a deployable runs"),
                )
                .at(span.clone(), "not a `Trigger`")
                .reason(format!(
                    "`runs:` lists `Trigger.schedules`, the schedules, purges and polls, and `Trigger.subscribers`, the deliveries of events and emails.{}",
                    near.map_or_else(String::new, |near| format!(" Did you mean `Trigger.{near}`?"))
                ));
                self.problems.push(match near {
                    Some(near) => problem
                        .next(format!("Use `Trigger.{near}` instead"))
                        .edit(span, format!("Trigger.{near}")),
                    None => problem.next("Use `Trigger.schedules` or `Trigger.subscribers`"),
                });
                continue;
            };
            let seen = match trigger {
                Trigger::Schedules => &mut out.schedules,
                Trigger::Subscribers => &mut out.subscribers,
            };
            if *seen {
                self.problems
                    .push(twice(&written, span, deployable, "runs"));
            }
            *seen = true;
        }
        out
    }

    fn target(&mut self, key_span: &Span, member: &ast::Member) -> Option<(DeployTarget, Span)> {
        let value = member.value();
        let span = value
            .as_ref()
            .map_or_else(|| key_span.clone(), |v| node_span(self.path, v.syntax()));
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let names = match value.as_ref().map(Const::from_expr) {
            Some(Const::Path(names)) => names,
            _ => Vec::new(),
        };
        if let [host, variant] = names.as_slice()
            && host == DeployTarget::NAME
            && let Some(target) = DeployTarget::from_name(variant)
        {
            return Some((target, span));
        }
        let variant = match names.as_slice() {
            [_, variant] => variant.as_str(),
            _ => written.as_str(),
        };
        // Workers is where WebAssembly runs (compiler-runtime §1).
        let near = match variant {
            "workers" | "cloudflare" | "worker" | "webassembly" => Some("wasm"),
            _ => nearest(variant, DeployTarget::NAMES.iter().copied()),
        };
        let problem = Diagnostic::new(
            &rule::DEPLOYABLE_TARGET_UNKNOWN,
            format!("`{written}` isn't a target"),
        )
        .at(span.clone(), "not a `Target`")
        .reason(format!(
            "A deployable is built for `Target.native`, a server, or `Target.wasm`, WebAssembly on Cloudflare Workers.{}",
            near.map_or_else(String::new, |near| format!(" Did you mean `Target.{near}`?"))
        ));
        self.problems.push(match near {
            Some(near) => problem
                .next(format!("Use `Target.{near}` instead"))
                .edit(span, format!("Target.{near}")),
            None => problem.next("Use `Target.native` or `Target.wasm`"),
        });
        None
    }
}

fn invalid(message: impl Into<String>, at: Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::DEPLOYABLE_INVALID, message).at(at, label)
}

fn twice(written: &str, span: Span, deployable: &str, setting: &str) -> Diagnostic {
    invalid(
        format!("`{deployable}`'s `{setting}:` lists `{written}` twice"),
        span.clone(),
        "listed again",
    )
    .reason(format!("Each entry of `{setting}:` is listed once."))
    .next(format!("Remove the second `{written}`"))
    .edit(span, "")
}

/// `a`, `` `a` and `b` ``, `` `a`, `b` and `c` ``.
fn listed(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    match quoted.as_slice() {
        [] => "none".to_string(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

// --- what no deployable serves or runs ------------------------------------

/// The background work the app has, by the trigger that runs it: one
/// thing of each kind, named as a reader finds it, for the message.
fn background(db: &dyn Db, project: Project) -> (Option<String>, Option<String>) {
    let mut schedules = None;
    if let Some(schedule) = crate::schedules::schedules(db, project).first() {
        schedules = Some(match &schedule.run {
            crate::schedules::ScheduleRun::Action(_) => format!("the schedule `{}`", schedule.name),
            crate::schedules::ScheduleRun::Purge(_) => {
                format!("`{}`'s purge", schedule.name.trim_end_matches(".purge"))
            }
            crate::schedules::ScheduleRun::Reseal => format!("`{}`", schedule.name),
        });
    }
    if schedules.is_none()
        && let Some(poll) = crate::polls::polls(db, project).polls.first()
    {
        schedules = Some(format!("`{}`'s poll `{}`", poll.connection, poll.name));
    }
    if schedules.is_none()
        && let Some(starter) = bodies(db, project)
            .iter()
            .find(|(_, body)| starts_batches(body))
            .map(|(key, _)| key.name().to_string())
    {
        schedules = Some(format!("the batch runs `{starter}` starts"));
    }
    let mut subscribers = crate::events::subscribers(db, project)
        .first()
        .map(|subscriber| format!("the subscriber `{}`", subscriber.name));
    if subscribers.is_none()
        && let Some(email) = crate::emails::analysis(db, project).emails.first()
    {
        subscribers = Some(format!("the email `{}`", email.type_name));
    }
    if subscribers.is_none()
        && let Some(queue) = crate::receiving::receiving(db, project).queues.first()
    {
        subscribers = Some(format!("the queue `{}`", queue.connection));
    }
    if subscribers.is_none()
        && let Some(home) = &crate::receiving::receiving(db, project).matter
    {
        subscribers = Some(format!("the reports of `{}`'s devices", home.connection));
    }
    (schedules, subscribers)
}

/// Each API with routes no deployable serves, and the background work
/// none runs.
fn unserved(db: &dyn Db, project: Project, deployables: &Deployables) -> Vec<Diagnostic> {
    let Some(at) = deployables.at.clone() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut routed: BTreeMap<String, usize> = BTreeMap::new();
    for (group, _) in crate::routes::groups(db, project).routes() {
        *routed.entry(group.api.clone()).or_default() += 1;
    }
    let webhooks = crate::webhooks::webhooks(db, project).routes.len();
    if webhooks > 0 {
        *routed.entry(WEBHOOKS.to_string()).or_default() += webhooks;
    }
    for (api, routes) in routed {
        if deployables.list.iter().any(|d| d.serves(&api)) {
            continue;
        }
        out.push(
            Diagnostic::new(
                &rule::DEPLOYABLE_UNSERVED,
                format!("No deployable serves the API `{api}`"),
            )
            .at(at.clone(), "none serves it")
            .reason(format!(
                "Once `deployables:` is declared, an API's routes are served only by a deployable whose `serves:` names it, and `{api}` has {routes} {}.",
                if routes == 1 { "route" } else { "routes" }
            ))
            .next(format!("Add `{api}` to a deployable's `serves:`")),
        );
    }
    let (schedules, subscribers) = background(db, project);
    let runs_schedules: fn(Runs) -> bool = |runs| runs.schedules;
    let runs_subscribers: fn(Runs) -> bool = |runs| runs.subscribers;
    for (work, trigger, runs) in [
        (schedules, Trigger::Schedules, runs_schedules),
        (subscribers, Trigger::Subscribers, runs_subscribers),
    ] {
        let Some(work) = work else { continue };
        if deployables.list.iter().any(|d| runs(d.runs)) {
            continue;
        }
        out.push(
            Diagnostic::new(
                &rule::DEPLOYABLE_UNSERVED,
                format!("No deployable runs the app's {}", trigger.name()),
            )
            .at(at.clone(), "none runs them")
            .reason(format!(
                "Once `deployables:` is declared, background work runs only in a deployable whose `runs:` lists its trigger, and {work} needs `Trigger.{}`.",
                trigger.name()
            ))
            .next(format!(
                "Add `Trigger.{}` to a deployable's `runs:`",
                trigger.name()
            )),
        );
    }
    out
}

/// Each route that waits for follow-on work in a deployable that doesn't
/// run subscribers (area 7, "Waiting for follow-on work").
fn settle_problems(db: &dyn Db, project: Project, deployables: &Deployables) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for deployable in &deployables.list {
        if deployable.runs.subscribers {
            continue;
        }
        let Some(at) = &deployable.at else { continue };
        let waiting = crate::routes::groups(db, project)
            .routes()
            .find(|(group, route)| route.settle.is_some() && deployable.serves(&group.api));
        let Some((group, route)) = waiting else {
            continue;
        };
        out.push(
            Diagnostic::new(
                &rule::DEPLOYABLE_SETTLE_UNRUN,
                format!(
                    "`{}` waits for follow-on work `{}` doesn't run",
                    route.label(),
                    deployable.name
                ),
            )
            .at(at.clone(), "doesn't run subscribers")
            .reason(format!(
                "`{}` in `{}` has `settle:`, so it waits for the subscribers of what its action emits, and a deployable runs them only when its `runs:` lists `Trigger.subscribers`.",
                route.label(),
                group.api
            ))
            .next(format!(
                "Add `Trigger.subscribers` to `{}`'s `runs:`",
                deployable.name
            )),
        );
    }
    out
}

// --- what each deployable reaches ------------------------------------------

/// Every callable's typed body, by its key.
pub fn bodies(db: &dyn Db, project: Project) -> BTreeMap<Key, Arc<Body>> {
    let mut out = BTreeMap::new();
    for &file in project.files(db) {
        for callable in crate::types::callables_of(db, file) {
            let checked = crate::types::typed_body(db, project, callable);
            if let Some(key) = &checked.key {
                out.insert(key.clone(), Arc::clone(&checked.body));
            }
        }
    }
    out
}

/// Whether `body` starts a batch run, which runs where schedules run.
fn starts_batches(body: &Body) -> bool {
    body.calls().any(|(_, callee)| {
        matches!(
            callee,
            Callee::Batch(BatchOp::Each | BatchOp::Read(_) | BatchOp::Write(_))
        )
    })
}

/// How a deployable reaches a connection: the callable that calls
/// through it, or the part of the app that does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Via {
    /// A callable calls through it, by its key.
    Callable(Key),
    /// It receives the connection's webhooks.
    Webhooks,
    /// It calls the connection's polls.
    Polls,
    /// It receives the queue `receiving:` reads through it.
    Receiving,
    /// It receives what the Matter connection's devices report (area 11,
    /// "What devices report"; chunk MT6).
    Reports,
    /// It sends the app's email through it.
    Email,
    /// The batch runs it carries on write or read files there.
    Batches,
    /// It sends links to files kept there, which its records hold (area 16,
    /// "Downloading").
    Links,
    /// It deletes the files kept there that no record holds any more (area
    /// 16, "Deleting and erasing").
    Released,
    /// It counts its routes' rate limits there, the store `rate_limits:`
    /// names (area 16; chunk 8.2m2).
    RateLimits,
    /// It keeps a data request's exports there, the store `exports:` names
    /// (area 15, "Exports").
    Exports,
    /// It keeps or replays the erasure log there, the connection `privacy:
    /// { erasure_log: }` names (area 15; chunk P4c).
    ErasureLog,
    /// It asks that provider to erase people (area 15, "Erasure at
    /// providers").
    ErasureAt,
    /// It publishes the app's chosen events through it (area 12, "Where
    /// events travel").
    Publishing,
    /// It reads the addresses customers register there, delivering their
    /// events (area 16, "Outgoing webhooks"; chunk C1b).
    Addresses,
    /// It keeps a query's cache there, or clears it as it writes (area 5,
    /// "Caches"; chunk Q9).
    Caches,
    /// It checks the requests it answers for bots through it, the
    /// connection `bot_check:` names (area 16, "Bot protection"; chunk C5).
    BotChecks,
    /// It keeps what its pages with a script are sent there for an hour, for
    /// a report of what goes wrong in a browser (area 22, "When a page goes
    /// wrong"; chunk PG16).
    PageAnswers,
    /// It keeps its analytics there (area 16, "Analytics"; chunk AN1).
    Analytics,
}

impl Via {
    /// The end of a sentence saying how: "through `notes.save_sheet`".
    pub fn words(&self) -> String {
        match self {
            Via::Callable(key) => format!("through `{}`", key.written()),
            Via::Webhooks => "by receiving its webhooks".to_string(),
            Via::Polls => "by calling its polls".to_string(),
            Via::Receiving => "by receiving its queue".to_string(),
            Via::Reports => "by receiving its devices' reports".to_string(),
            Via::Email => "by sending the app's email".to_string(),
            Via::Batches => "in the batch runs it carries on".to_string(),
            Via::Links => "by sending links to files kept there".to_string(),
            Via::Released => "by deleting the files kept there that no record holds".to_string(),
            Via::RateLimits => "by counting its routes' rate limits there".to_string(),
            Via::ErasureLog => "by keeping the erasure log there".to_string(),
            Via::Exports => "by keeping a data request's exports there".to_string(),
            Via::ErasureAt => "by asking its provider to erase people".to_string(),
            Via::Publishing => "by publishing the app's events through it".to_string(),
            Via::Addresses => {
                "by reading the webhook addresses its records register there".to_string()
            }
            Via::Caches => {
                "by keeping its queries' results there and clearing them as it writes".to_string()
            }
            Via::BotChecks => "by checking the requests it answers for bots".to_string(),
            Via::PageAnswers => "by keeping what its pages are sent there for an hour".to_string(),
            Via::Analytics => "by keeping its analytics there".to_string(),
        }
    }
}

/// What one deployable reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reached {
    /// Every callable it reaches, by key: a query or an email template
    /// among them.
    pub callables: BTreeSet<Key>,
    /// Every connection it uses, by name, with the first way found.
    pub connections: BTreeMap<String, Via>,
}

/// What each of the app's deployables reaches, in their order.
#[salsa::tracked(returns(ref))]
pub fn reaches(db: &dyn Db, project: Project) -> Vec<Reached> {
    let bodies = reachable_bodies(db, project);
    deployables(db, project)
        .list
        .iter()
        .map(|deployable| reach(db, project, deployable, &bodies))
        .collect()
}

/// What `deployable` reaches: one of the app's, or one a test makes.
pub fn reached(db: &dyn Db, project: Project, deployable: &Deployable) -> Reached {
    if let Some(at) = deployables(db, project)
        .list
        .iter()
        .position(|declared| declared == deployable)
        && let Some(reached) = reaches(db, project).get(at)
    {
        return reached.clone();
    }
    reach(db, project, deployable, &reachable_bodies(db, project))
}

/// Every callable's typed body, each email template's, which a delivery
/// renders, and each document template's, which `documents.html` calls
/// (area 16), by key.
fn reachable_bodies(db: &dyn Db, project: Project) -> BTreeMap<Key, Arc<Body>> {
    let mut out = bodies(db, project);
    for path in crate::emails::template_paths(db, project)
        .into_iter()
        .chain(crate::documents::template_paths(db, project))
        .chain(crate::journeys::components::template_paths(db, project))
    {
        let checked =
            crate::types::template_body(db, project, crate::lookups::Name::new(db, path.clone()));
        if let Some(key) = &checked.key {
            out.insert(key.clone(), Arc::clone(&checked.body));
        }
    }
    out
}

/// The callables the runtime runs by their key or number rather than
/// because a body calls them, which a deployable that serves `serves`
/// and runs `runs` reaches (roadmap chunk 8.1o3): the action
/// `on_first_sign_in:` names wherever an API is served, since redeeming a
/// magic link runs it; where subscribers run, the action `magic_link: {
/// send: }` names and every email template, which a delivery runs; and
/// every provider package's `decode:` and `encode:` functions, kept
/// whole, which its codecs name by key.
fn named_by_the_runtime(db: &dyn Db, project: Project, deployable: &Deployable) -> Vec<Key> {
    let lookup = crate::lookups::Lookup::new(db, project);
    let named = |name: &Option<String>| {
        name.as_ref()
            .and_then(|name| crate::graph::declaration_key(&lookup, name))
    };
    let mut out = Vec::new();
    if deployable.serves.iter().any(|api| api != WEBHOOKS) {
        out.extend(named(&crate::identity::first_sign_in_action(db, project).0));
    }
    if deployable.runs.subscribers {
        out.extend(named(&crate::identity::sign_in_send_action(db, project).0));
        for (_, action) in &crate::privacy::mail(db, project).send {
            out.extend(named(&Some(action.clone())));
        }
        for path in crate::emails::template_paths(db, project) {
            let checked =
                crate::types::template_body(db, project, crate::lookups::Name::new(db, path));
            out.extend(checked.key.clone());
        }
    }
    // The template of each component on a page it serves (area 22, "An
    // app's own components").
    out.extend(crate::journeys::components::drawn_by(
        db,
        project,
        |route| {
            let groups = crate::routes::groups(db, project);
            groups
                .routes()
                .any(|(group, held)| held.label() == route && deployable.serves(&group.api))
        },
    ));
    let operations = crate::providers::operations(db, project);
    for decoder in &operations.decoders {
        out.push(decoder.decode.clone());
        out.push(decoder.encode.clone());
    }
    out.extend(
        operations
            .list
            .iter()
            .filter_map(|operation| operation.decode.as_ref().map(|(_, key)| key.clone())),
    );
    out
}

/// Whether an answer `deployable` gives holds a `File`, which goes out as a
/// signed link: a route's or a tool's result, or a failure's `client:`.
fn sends_links(db: &dyn Db, project: Project, deployable: &Deployable) -> bool {
    use crate::types::table::TypeView;
    let lookup = crate::lookups::Lookup::new(db, project);
    let holds = |ty: &crate::types::Ty| crate::types::holds_file(&lookup, ty);
    let groups = crate::routes::groups(db, project);
    groups
        .routes()
        .filter(|(group, _)| deployable.serves(&group.api))
        .any(|(_, route)| {
            route.output.as_ref().is_some_and(holds)
                || route.fails.iter().any(|name| {
                    let name = lookup.canonical_name(name);
                    let client = crate::failures::client_fields(
                        db,
                        project,
                        crate::lookups::Name::new(db, name.clone()),
                    );
                    lookup.fields(&name).is_some_and(|fields| {
                        fields
                            .iter()
                            .any(|field| client.contains(&field.name) && holds(&field.declared))
                    })
                })
        })
        || crate::tools::tool_sets(db, project)
            .iter()
            .filter(|set| deployable.serves(&set.api))
            .flat_map(|set| &set.tools)
            .any(|tool| tool.result.as_ref().is_some_and(holds))
}

fn reach(
    db: &dyn Db,
    project: Project,
    deployable: &Deployable,
    bodies: &BTreeMap<Key, Arc<Body>>,
) -> Reached {
    let mut out = Reached::default();
    let mut roots: Vec<Key> = Vec::new();
    let graph = crate::graph::graph(db, project);
    for id in graph.ids() {
        let node = graph.node(id);
        let Detail::Route { api, .. } = &node.detail else {
            continue;
        };
        if node.kind != Kind::Route || !deployable.serves(api) {
            continue;
        }
        roots.extend(
            graph
                .outgoing(id, EdgeKind::Runs)
                .map(|to| graph.node(to).key.clone()),
        );
    }
    // Each tool an API it serves serves runs its action as a route does
    // (area 7, "Actions as tools for agents").
    let lookup = crate::lookups::Lookup::new(db, project);
    for set in crate::tools::tool_sets(db, project).iter() {
        if !deployable.serves(&set.api) {
            continue;
        }
        roots.extend(
            set.tools
                .iter()
                .filter_map(|tool| crate::graph::declaration_key(&lookup, &tool.written)),
        );
    }
    if deployable.serves(WEBHOOKS) {
        for webhook in &crate::webhooks::webhooks(db, project).routes {
            connection(&mut out, &webhook.connection, Via::Webhooks);
            roots.extend(webhook.replies.iter().map(|(_, action)| action.clone()));
        }
    }
    if deployable.runs.schedules {
        roots.extend(
            crate::schedules::schedules(db, project)
                .iter()
                .filter_map(|schedule| schedule.run.action().cloned()),
        );
        for poll in &crate::polls::polls(db, project).polls {
            connection(&mut out, &poll.connection, Via::Polls);
        }
        // A batch run carries on where schedules run, calling what its
        // starter's inline functions call.
        roots.extend(
            bodies
                .iter()
                .filter(|(_, body)| starts_batches(body))
                .map(|(key, _)| key.clone()),
        );
    }
    // Every request it answers past its health checks is rate-limited, in
    // the store `rate_limits:` names.
    if !deployable.serves.is_empty()
        && let Some((store, _)) = &crate::rate_limits::rate_limits(db, project).store
    {
        connection(&mut out, store, Via::RateLimits);
    }
    // The requests it answers are checked for bots through the connection
    // `bot_check:` names (chunk C5).
    if !deployable.serves.is_empty()
        && let Some(checking) = &crate::bot_check::settings(db, project).connection
    {
        connection(&mut out, checking, Via::BotChecks);
    }
    // What it sends a page with a script is kept for an hour (chunk PG16).
    if let Some(store) = crate::page_script::store(db, project)
        && crate::page_script::sent(db, project, |route| {
            let groups = crate::routes::groups(db, project);
            groups
                .routes()
                .any(|(group, held)| held.label() == route && deployable.serves(&group.api))
        })
    {
        connection(&mut out, &store, Via::PageAnswers);
    }
    // What it answers is counted, in the app's own database (chunk AN1).
    if !deployable.serves.is_empty()
        && let Some(store) = crate::analytics::store(db, project)
    {
        connection(&mut out, &store, Via::Analytics);
    }
    let packages = &crate::connections::package_connections(db, project).connections;
    if deployable.runs.subscribers {
        // A later run is delivered as a subscriber's action is (area 12,
        // "Running an action later"; chunk SC1).
        roots.extend(crate::later::targets(db, project).iter().cloned());
        for subscriber in crate::events::subscribers(db, project).iter() {
            roots.push(subscriber.run.clone());
            // A package's own subscriber hears each connection receiving
            // its package's webhooks, and calls through that one.
            if let Some(folder) = &subscriber.package {
                for package in packages.iter().filter(|p| &p.folder == folder) {
                    connection(&mut out, &package.name, Via::Webhooks);
                }
            }
        }
        for queue in &crate::receiving::receiving(db, project).queues {
            connection(&mut out, &queue.connection, Via::Receiving);
        }
        if let Some(home) = &crate::receiving::receiving(db, project).matter {
            connection(&mut out, &home.connection, Via::Reports);
        }
        // A delivery sends the app's emails and the sign-in email, Jadpo's
        // own included, through `email:`'s connection, unless `send:`
        // names an action that sends it.
        let signs_in_by_email = crate::identity::identity(db, project)
            .magic_links()
            .is_some_and(|magic| magic.send.is_none());
        let takes_requests = crate::privacy::privacy(db, project).takes_requests();
        if (signs_in_by_email
            || takes_requests
            || !crate::emails::analysis(db, project).emails.is_empty())
            && let Some(email) = crate::emails::written_connection(db, project)
        {
            connection(&mut out, &email, Via::Email);
        }
        // Bulk mail through its own connection (chunk L2e).
        if crate::emails::analysis(db, project)
            .emails
            .iter()
            .any(|email| email.bulk)
            && let Some(bulk) = crate::emails::written_bulk_connection(db, project)
        {
            connection(&mut out, &bulk, Via::Email);
        }
        // A delivery of `PersonErased` asks each provider that can erase
        // someone to (area 15, "Erasure at providers").
        for key in crate::provider_erasure::provider_keys(db, project) {
            connection(&mut out, &key.connection, Via::ErasureAt);
        }
        // A delivery of a published event posts it through its connection
        // (area 12, "Where events travel").
        for published in &crate::published::publishing(db, project).list {
            connection(&mut out, &published.connection, Via::Publishing);
        }
        // A delivery to the addresses customers register reads them from
        // the store of the records registering them (area 16; chunks C1b
        // and C1c).
        for entity in &crate::outgoing::webhooks(db, project).entities {
            if let Some(store) = crate::data::data_model(db, project)
                .entity(&entity.entity)
                .and_then(|model| model.store.clone())
            {
                connection(&mut out, &store, Via::Addresses);
            }
        }
    }
    roots.extend(named_by_the_runtime(db, project, deployable));
    // Every deployable may read a query's cache or an entity's record
    // cache, or clear it as it writes (area 5, "Caches"; chunks Q9 and
    // Q9b).
    for name in crate::data::queries::query_names(db, project) {
        if let Some(cache) = crate::caches::query_cache(db, project, name) {
            connection(&mut out, &cache.store, Via::Caches);
        }
    }
    for name in crate::data::entity_names(db, project) {
        if let Some(cache) = crate::caches::record_cache(db, project, name) {
            connection(&mut out, &cache.store, Via::Caches);
        }
    }
    // Every start replays the erasure log, whatever it serves or runs, and
    // a deployable running subscribers keeps it (area 15; chunk P4c).
    if let Some((log, _)) = &crate::privacy::privacy(db, project).log {
        connection(&mut out, log, Via::ErasureLog);
    }
    // A delivery keeps a data request's export there, and a route gives it
    // back (area 15, "Exports").
    if let Some(exports) = &crate::privacy::privacy(db, project).exports {
        connection(&mut out, &exports.store, Via::Exports);
    }
    let ai = crate::ai::settings(db, project).connection.clone();
    let files = crate::data::connections(db, project).files();
    let model = crate::data::data_model(db, project);
    // A file a record holds names its store only once it is read, so what
    // signs its link, or deletes it once nothing holds it, needs each store
    // the app's records may keep files in, whichever deployable put them
    // there (area 16, "Downloading").
    let held = if sends_links(db, project, deployable) {
        Some(Via::Links)
    } else if deployable.runs.subscribers {
        Some(Via::Released)
    } else {
        None
    };
    if let Some(via) = held {
        for store in crate::data::held::stores(db, project) {
            connection(&mut out, store, via.clone());
        }
    }
    let mut pending = roots;
    while let Some(key) = pending.pop() {
        if !out.callables.insert(key.clone()) {
            continue;
        }
        let Some(body) = bodies.get(&key) else {
            continue;
        };
        // A constant it reads is run by its key where it is read, as a
        // callable is (area 3, "Constants"), and may read others.
        for site in &body.sites {
            if let Node::Expr(BodyExpr::Constant { constant }) = &site.node {
                pending.push(constant.clone());
            }
            // A write that attaches an upload asks the field's store about
            // the file (area 16, "Uploading").
            if let Node::Expr(BodyExpr::Write {
                attaches: true,
                entity,
                ..
            }) = &site.node
                && let Some(held) = model.entity(entity.name())
            {
                for file in held.fields.iter().filter_map(|field| field.file.as_ref()) {
                    connection(&mut out, &file.store, Via::Callable(key.clone()));
                }
            }
        }
        for (_, callee) in body.calls() {
            match callee {
                // A field's upload slot is the field's store's (area 16,
                // "Uploading").
                Callee::Entity { entity, operation }
                    if jadpo_std::files::upload_field(operation).is_some() =>
                {
                    let field = jadpo_std::files::upload_field(operation).unwrap_or_default();
                    if let Some(store) = model
                        .entity(entity.name())
                        .and_then(|held| held.fields.iter().find(|f| f.name == field))
                        .and_then(|found| found.file.as_ref())
                        .map(|file| &file.store)
                    {
                        connection(&mut out, store, Via::Callable(key.clone()));
                    }
                }
                Callee::Function(next)
                | Callee::Action(next)
                | Callee::Query(next)
                | Callee::Fixture(next)
                | Callee::LibraryFunction(next) => pending.push(next.clone()),
                Callee::PackageAction {
                    connection: through,
                    action,
                } => {
                    connection(&mut out, through, Via::Callable(key.clone()));
                    pending.push(action.clone());
                }
                Callee::Provider {
                    connection: through,
                    ..
                }
                | Callee::Files {
                    connection: through,
                    ..
                }
                | Callee::Matter {
                    connection: through,
                    ..
                }
                | Callee::MatterCall {
                    connection: through,
                    ..
                }
                | Callee::Pdf {
                    connection: through,
                } => connection(&mut out, through, Via::Callable(key.clone())),
                Callee::Generate { .. } | Callee::Stream { .. } | Callee::Embed { .. } => {
                    if let Some(ai) = &ai {
                        connection(&mut out, ai, Via::Callable(key.clone()));
                    }
                }
                // A file's rows are read and written by the batch run,
                // which carries on where schedules run.
                Callee::Batch(BatchOp::Read(_) | BatchOp::Write(_))
                    if deployable.runs.schedules =>
                {
                    for store in &files {
                        connection(&mut out, store, Via::Batches);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Records that `out` uses connection `name`, `via` the first way found;
/// a package action's own operations name none.
fn connection(out: &mut Reached, name: &str, via: Via) {
    if !name.is_empty() {
        out.connections.entry(name.to_string()).or_insert(via);
    }
}

// --- what a deployable's target can't run ----------------------------------

/// Each connection a deployable that declares a target reaches whose
/// driver that target can't run (area 11, question 24).
pub fn target_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let deployables = deployables(db, project);
    if deployables
        .list
        .iter()
        .all(|deployable| deployable.target.is_none())
    {
        return Vec::new();
    }
    let reaches = reaches(db, project);
    let kinds = crate::data::connections(db, project);
    let packages = &crate::connections::package_connections(db, project).connections;
    let smtp = &crate::emails::smtp_connections(db, project).list;
    let declared = connection_spans(db, project);
    let stored = crate::rate_limits::rate_limits(db, project).written;
    let mut out = Vec::new();
    for (deployable, reached) in deployables.list.iter().zip(reaches) {
        let Some((target, at)) = &deployable.target else {
            continue;
        };
        if *target == DeployTarget::Wasm && !deployable.serves.is_empty() && !stored {
            out.push(
                Diagnostic::new(
                    &rule::RATE_LIMITS_STORE_REQUIRED,
                    format!(
                        "`{}` has nowhere to count its rate limits on Workers",
                        deployable.name
                    ),
                )
                .at(at.clone(), "built for Workers")
                .reason("Every route is rate-limited, and a Worker's instances share no memory, so on Workers the counts are kept in a store: Cloudflare's rate-limiting binding, or Redis. `app.jadpo` names none in `rate_limits: { store: }`.")
                .next("Declare a connection with `driver: Driver.cloudflare_rate_limits` and a `namespace:` in `connections:`, and add `rate_limits: { store: <its name> }` to `application { }`"),
            );
        }
        for (name, via) in &reached.connections {
            let refusal = match (target, kinds.kind(name)) {
                (DeployTarget::Wasm, Some(ConnectionKind::Files))
                    if crate::data::files_connections(db, project)
                        .iter()
                        .any(|store| {
                            store.name == *name && store.driver == jadpo_std::Driver::S3
                        }) =>
                {
                    None
                }
                (DeployTarget::Wasm, Some(ConnectionKind::Memory)) => Some(Refusal {
                    message: format!(
                        "`{}` can't keep a cache in `{name}` on Workers, which keeps no memory between requests",
                        deployable.name
                    ),
                    label: "`Driver.memory`",
                    reason: format!(
                        "`{name}` keeps a cache in each server's own memory (`Driver.memory`), and a Worker's instances keep none between requests; `{}` uses it {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!(
                        "Give `{name}` `driver: Driver.redis` and a `url:`, which Workers reaches, or build `{}` for `Target.native`",
                        deployable.name
                    ),
                }),
                (DeployTarget::Wasm, Some(ConnectionKind::Files)) => Some(Refusal {
                    message: format!(
                        "`{}` can't use `{name}` on Workers, which has no disk",
                        deployable.name
                    ),
                    label: "`Driver.disk`",
                    reason: format!(
                        "`{name}` keeps files on the server's own disk (`Driver.disk`), and a Worker has none; `{}` uses it {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!(
                        "Keep `{name}`'s files in a `Driver.s3` connection, such as Cloudflare R2, or use them from a `Target.native` deployable"
                    ),
                }),
                (DeployTarget::Wasm, Some(ConnectionKind::Package)) => {
                    let Some(package) = packages.iter().find(|p| &p.name == name) else {
                        continue;
                    };
                    let (Some(image), None) = (&package.reach.runs, &package.host) else {
                        continue;
                    };
                    Some(Refusal {
                        message: format!(
                            "`{}` can't call `{name}` on Workers, which runs no containers",
                            deployable.name
                        ),
                        label: "a service",
                        reason: format!(
                            "`{}` runs `{image}` as a container beside the app (`runs:`); `{}` calls it {}.",
                            package.package,
                            deployable.name,
                            via.words()
                        ),
                        next: format!(
                            "Give `{name}` `host:`, a `Url` setting holding where the service is hosted, or call it from a `Target.native` deployable"
                        ),
                    })
                }
                (DeployTarget::Wasm, Some(ConnectionKind::Smtp)) => {
                    let blocked = smtp
                        .iter()
                        .any(|server| &server.name == name && server.port == 25);
                    blocked.then(|| Refusal {
                        message: format!(
                            "`{}` can't send email through `{name}` on port 25, which Workers blocks",
                            deployable.name
                        ),
                        label: "port 25",
                        reason: "A Worker can open TCP connections, but not to port 25; mail servers take mail from apps on port 587, submission.".to_string(),
                        next: format!(
                            "Give `{name}` `port: 587`, or send email from a `Target.native` deployable"
                        ),
                    })
                }
                (DeployTarget::Native, Some(ConnectionKind::CloudflareRateLimits)) => {
                    Some(Refusal {
                        message: format!(
                            "`{}` can't count its rate limits in `{name}` natively: Cloudflare's rate-limiting binding is only a Worker's",
                            deployable.name
                        ),
                        label: "`Driver.cloudflare_rate_limits`",
                        reason: format!(
                            "Cloudflare's rate-limiting binding is given to a Worker by Cloudflare, and a native server has none; `{}` reaches `{name}` {}.",
                            deployable.name,
                            via.words()
                        ),
                        next: format!(
                            "Count rate limits in a connection with `driver: Driver.redis`, which every target reaches, or build `{}` for `Target.wasm`",
                            deployable.name
                        ),
                    })
                }
                (DeployTarget::Wasm, Some(ConnectionKind::Kafka)) => Some(Refusal {
                    message: format!(
                        "`{}` can't reach `{name}` on Workers, which keeps no Kafka connection between invocations",
                        deployable.name
                    ),
                    label: "`Driver.kafka`",
                    reason: format!(
                        "A Kafka consumer stays a member of its group between reads, heartbeating as it goes, and a Worker's isolate lives for one invocation; the Kafka driver runs natively. `{}` reaches `{name}` {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!(
                        "Reach `{name}` from a `Target.native` deployable, or bring the topic to Workers through a Cloudflare queue"
                    ),
                }),
                (DeployTarget::Wasm, Some(ConnectionKind::Matter)) => {
                    Some(matter_refusal(&deployable.name, name, via))
                }
                (DeployTarget::Wasm, Some(ConnectionKind::WebSocket)) => Some(Refusal {
                    message: format!(
                        "`{}` can't reach `{name}` on Workers, which holds no socket open between invocations",
                        deployable.name
                    ),
                    label: "`Driver.websocket`",
                    reason: format!(
                        "The WebSocket driver holds a socket open to a device or another server, often on a private network, and a Worker's isolate lives for one invocation and can't reach a private network; the driver runs natively. `{}` reaches `{name}` {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!("Reach `{name}` from a `Target.native` deployable"),
                }),
                (DeployTarget::Wasm, Some(ConnectionKind::Mqtt)) => Some(Refusal {
                    message: format!(
                        "`{}` can't reach `{name}` on Workers, which holds no session open between invocations",
                        deployable.name
                    ),
                    label: "`Driver.mqtt`",
                    reason: format!(
                        "The MQTT driver holds a session open with a broker, often on a private network, and a Worker's isolate lives for one invocation; the driver runs natively. `{}` reaches `{name}` {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!("Reach `{name}` from a `Target.native` deployable"),
                }),
                (DeployTarget::Native, Some(ConnectionKind::D1)) => Some(Refusal {
                    message: format!(
                        "`{}` can't keep records in `{name}` natively: a D1 database is only a Worker's",
                        deployable.name
                    ),
                    label: "`Driver.d1`",
                    reason: format!(
                        "Cloudflare gives a Worker its D1 database through a binding, and a native server has none; `{}` reaches `{name}` {}. `jadpo dev` and `jadpo test` run `{name}` on workerd's local D1, on this machine.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!(
                        "Build `{}` for `Target.wasm`, or keep its records in a connection with `driver: Driver.postgres`",
                        deployable.name
                    ),
                }),
                (DeployTarget::Native, Some(ConnectionKind::CloudflareQueue))
                    if matches!(via, Via::Publishing) =>
                {
                    Some(Refusal {
                        message: format!(
                            "`{}` can't publish to `{name}` natively: a queue's producer binding is only a Worker's",
                            deployable.name
                        ),
                        label: "`Driver.cloudflare_queues`",
                        reason: format!(
                            "Cloudflare gives a Worker a binding that sends to a queue, and a native server has none; a deployable that runs `Trigger.subscribers` delivers the app's published events, and `{}` reaches `{name}` {}.",
                            deployable.name,
                            via.words()
                        ),
                        next: format!(
                            "Publish to `{name}` from a `Target.wasm` deployable that runs `Trigger.subscribers`, or through a package over Cloudflare's HTTP API"
                        ),
                    })
                }
                (DeployTarget::Native, Some(ConnectionKind::CloudflareQueue)) => Some(Refusal {
                    message: format!(
                        "`{}` can't receive `{name}` natively: Cloudflare pushes it only to a Worker",
                        deployable.name
                    ),
                    label: "`Driver.cloudflare_queues`",
                    reason: format!(
                        "Cloudflare pushes a queue's batches to a Worker's consumer, and a native server has none; a deployable that runs `Trigger.subscribers` receives the app's queues, and `{}` reaches `{name}` {}.",
                        deployable.name,
                        via.words()
                    ),
                    next: format!(
                        "Receive `{name}` in a `Target.wasm` deployable that runs `Trigger.subscribers`, or read it through a package over Cloudflare's HTTP pull API"
                    ),
                }),
                _ => None,
            };
            let Some(refusal) = refusal else { continue };
            let mut problem =
                Diagnostic::new(&rule::DEPLOYABLE_TARGET_UNSUPPORTED, refusal.message).at(
                    at.clone(),
                    match target {
                        DeployTarget::Native => "built natively",
                        DeployTarget::Wasm => "built for Workers",
                    },
                );
            if let Some(span) = declared.get(name) {
                problem = problem.also(span.clone(), refusal.label);
            }
            out.push(problem.reason(refusal.reason).next(refusal.next));
        }
        if *target == DeployTarget::Wasm && deployable.runs.schedules {
            out.extend(too_often(db, project, deployable, at));
        }
        if *target == DeployTarget::Wasm {
            out.extend(client_address_unread(db, project, deployable, at));
        }
    }
    out
}

/// A `client_address:` source other than `cloudflare`, which `deployable`,
/// built for Workers, can't read: Cloudflare writes the client's address
/// in `CF-Connecting-IP` on every request, overwriting a caller's, and a
/// Worker has no connection address of its own (area 10, "Client
/// addresses"). The Worker would refuse to start (chunk 8.2d); its error
/// is at the `source:` (chunk 8.2m).
fn client_address_unread(
    db: &dyn Db,
    project: Project,
    deployable: &Deployable,
    at: &Span,
) -> Option<Diagnostic> {
    let declared = crate::client_address::client_address(db, project);
    let (Some(plan), Some(source_at)) = (&declared.plan, &declared.source_at) else {
        return None;
    };
    let from = match plan.source {
        ClientAddressSource::Cloudflare => return None,
        ClientAddressSource::Connection => "the connection",
        ClientAddressSource::ForwardedFor => "`X-Forwarded-For`",
        ClientAddressSource::Forwarded => "`Forwarded`",
    };
    let name = &deployable.name;
    let without = if plan.hops.is_some() {
        " without `hops:`"
    } else {
        ""
    };
    Some(
        Diagnostic::new(
            &rule::DEPLOYABLE_TARGET_UNSUPPORTED,
            format!("`{name}` can't read the client's address from {from} on Workers"),
        )
        .at(source_at.clone(), "not read on Workers")
        .also(at.clone(), "built for Workers")
        .reason(format!(
            "Cloudflare writes the client's address in `CF-Connecting-IP` on every request, overwriting a caller's, and a Worker has no connection address of its own, so `cloudflare` is the only source a Worker reads; `{name}` would refuse to start."
        ))
        .next(format!(
            "Use `{}.cloudflare`{without}, or build `{name}` with `Target.native`",
            ClientAddressSource::NAME
        )),
    )
}

/// How often Cloudflare's cron trigger runs a Worker at most: once a
/// minute (area 12, "The tick").
pub const CRON_EVERY_MS: u64 = 60_000;

/// Each schedule more often than once a minute that `deployable`, built
/// for Workers and running the schedules, would run: its tick is the
/// minute's cron, which can't run it (area 12, decided 2026-10-19), and
/// Jadpo has no warnings. Its error is at the schedule's `every:`, naming
/// the schedule (chunk 8.2f).
fn too_often(db: &dyn Db, project: Project, deployable: &Deployable, at: &Span) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for &file in project.files(db).iter() {
        for read in crate::schedules::schedules_in(db, project, file) {
            let Some(model) = &read.model else { continue };
            if model.every_ms >= CRON_EVERY_MS {
                continue;
            }
            let how_often = match model.every_ms / 1000 {
                1 => "every second".to_string(),
                seconds => format!("every {seconds} seconds"),
            };
            let (name, schedule) = (&deployable.name, &model.name);
            out.push(
                Diagnostic::new(
                    &rule::DEPLOYABLE_TARGET_UNSUPPORTED,
                    format!(
                        "`{name}` can't run `{schedule}` {how_often} on Workers, whose cron runs once a minute"
                    ),
                )
                .at(
                    read.every.clone().unwrap_or_else(|| read.span.clone()),
                    "more often than once a minute",
                )
                .also(at.clone(), "built for Workers")
                .reason(format!(
                    "A Worker ticks when Cloudflare's cron trigger runs it, once a minute at most, so a schedule due {how_often} would run late; `{name}` runs `{schedule}` because its `runs:` lists `Trigger.schedules`."
                ))
                .next(format!(
                    "Give `{schedule}` `every: 1m` or longer, or run `Trigger.schedules` in a `Target.native` deployable"
                )),
            );
        }
    }
    out
}

/// The Matter connection `deployable` holds that makes Jadpo its Thread
/// network's border router (area 11, "Jadpo as a border router"; chunk
/// MT16), and the first way it is reached.
pub fn border_router<'db>(
    db: &'db dyn Db,
    project: Project,
    deployable: &Deployable,
) -> Option<(&'db crate::matter::MatterConnection, &'db Via)> {
    let listed = &deployables(db, project).list;
    let at = listed.iter().position(|one| one.name == deployable.name)?;
    let reached = reaches(db, project).get(at)?;
    let all = &crate::matter::matter_connections(db, project).list;
    all.iter()
        .filter(|matter| matter.border_router().is_some())
        .find_map(|matter| Some((matter, reached.connections.get(&matter.name)?)))
}

/// Why `deployable`, which makes Jadpo a border router, can't be built for
/// a machine running `os`, as `std::env::consts::OS` names it: only Linux
/// has the network interface and the permissions it takes. `jadpo build`
/// asks, since a native deployable runs on the system it is built on.
pub fn border_router_refused(
    db: &dyn Db,
    project: Project,
    deployable: &Deployable,
    os: &str,
) -> Option<Diagnostic> {
    if os == "linux" || deployable.builds_for() != DeployTarget::Native {
        return None;
    }
    let (matter, via) = border_router(db, project, deployable)?;
    let system = match os {
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    };
    let (name, home) = (&deployable.name, &matter.name);
    Some(
        Diagnostic::new(
            &rule::DEPLOYABLE_TARGET_UNSUPPORTED,
            format!("`{name}` can't be a border router on {system}, which this build is for"),
        )
        .at(matter.border_router()?.clone(), "needs Linux")
        .reason(format!(
            "A border router routes through a network interface of its own, which takes Linux's TUN device and two of its permissions, {}, and `jadpo build` builds a native deployable for the system it runs on. `{name}` reaches `{home}` {}.",
            crate::and_list(&jadpo_std::matter::BORDER_ROUTER_CAPABILITIES.map(|one| format!("`{one}`"))),
            via.words()
        ))
        .next_for(
            format!("Build `{name}` on Linux, or remove `border_router: true` from `{home}`"),
            jadpo_diag::Decider::Human,
        ),
    )
}

/// What [`target_problems`] says of a deployable built for Workers that
/// reaches the Matter connection `name` (area 11, "Where it runs"; chunk
/// MT1).
fn matter_refusal(deployable: &str, name: &str, via: &Via) -> Refusal {
    Refusal {
        message: format!(
            "`{deployable}` can't reach `{name}` on Workers, which can't reach the devices' network"
        ),
        label: "`Driver.matter`",
        reason: format!(
            "A Matter connection finds each device by mDNS on the local network and keeps a session with it, and a Worker's isolate lives for one invocation and can't reach a house's network; the controller runs natively. `{deployable}` reaches `{name}` {}.",
            via.words()
        ),
        next: format!("Reach `{name}` from a `Target.native` deployable on the devices' network"),
    }
}

/// What [`target_problems`] says of one connection.
struct Refusal {
    message: String,
    label: &'static str,
    reason: String,
    next: String,
}

/// Where each connection's name is written in `connections:`.
fn connection_spans(db: &dyn Db, project: Project) -> BTreeMap<String, Span> {
    let mut out = BTreeMap::new();
    for found in singletons(db, project, "application") {
        for (key, member) in tree::members(found.list.clone()) {
            if tree::name_text(&key).as_deref() != Some("connections") {
                continue;
            }
            for (name, _) in tree::members(member.block()) {
                if let Some(text) = tree::name_text(&name) {
                    out.entry(text)
                        .or_insert_with(|| node_span(&found.path, name.syntax()));
                }
            }
        }
    }
    out
}

/// A connection's `max_concurrent:` cap that a deployable built for
/// Workers counts per instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerInstance {
    pub connection: String,
    pub cap: u32,
    pub deployable: String,
}

/// Each connection with a `max_concurrent:` cap that a deployable built
/// for Workers reaches, with the cap and that deployable: on Workers it
/// counts per instance, since Workers runs as many as traffic needs
/// (area 11's notes, "Decisions").
pub fn per_instance(db: &dyn Db, project: Project) -> Vec<PerInstance> {
    let deployables = deployables(db, project);
    let workers =
        |deployable: &Deployable| matches!(deployable.target, Some((DeployTarget::Wasm, _)));
    if !deployables.list.iter().any(workers) {
        return Vec::new();
    }
    let packages = &crate::connections::package_connections(db, project).connections;
    let mut out = Vec::new();
    for (deployable, reached) in deployables.list.iter().zip(reaches(db, project)) {
        if !workers(deployable) {
            continue;
        }
        for package in packages {
            if !reached.connections.contains_key(&package.name) {
                continue;
            }
            if let Some(cap) = package.max_concurrent.or(package.reach.max_concurrent) {
                out.push(PerInstance {
                    connection: package.name.clone(),
                    cap,
                    deployable: deployable.name.clone(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod matter_tests {
    use super::*;

    /// A deployable built for Workers that reaches a Matter connection is
    /// refused, naming a native one on the devices' network (chunk MT1).
    #[test]
    fn a_worker_reaching_the_fabric_is_refused_with_the_alternative() {
        let refusal = matter_refusal("kiosk", "home", &Via::Reports);
        assert_eq!(
            refusal.message,
            "`kiosk` can't reach `home` on Workers, which can't reach the devices' network"
        );
        assert_eq!(refusal.label, "`Driver.matter`");
        assert!(
            refusal.reason.contains("by receiving its devices' reports"),
            "{}",
            refusal.reason
        );
        assert_eq!(
            refusal.next,
            "Reach `home` from a `Target.native` deployable on the devices' network"
        );
    }
}
