//! Acceptances (area 18, "Acceptances"; chunk A8): a person's decision to
//! allow changes that can break someone else or widen who can do what.
//!
//! [`needs`] compares the records at the before side, which `jadpo check`
//! reads from git ([`jadpo_db::Before`]), with the records today's source
//! writes, and lists every change that needs a person. [`problems`] then
//! judges the acceptance files a change adds: each change needs an added
//! acceptance listing it, each listed entry must match a change, and each
//! added acceptance needs a person's `///` reason. Acceptances already on
//! the before side are history, and editing one is an error.
//!
//! With no before side (not a git repository, no default branch, a
//! project new since its base), nothing is compared or judged, and `jadpo
//! check` says so in one line (Richard, 2026-10-30); only a migration that
//! removes data is still held to an acceptance ([`data::unaccepted`]). What
//! such a first record holds that a person decides is a notice, not a need
//! ([`first`]).
//!
//! One kind isn't a change: a connection that receives personal data and
//! can't erase it needs a person for as long as that is so (chunk V6). So it
//! is a need until an acceptance lists it, on the before side as well as
//! added, and that acceptance goes on allowing it while it is kept.

pub mod access;
pub mod compare;
pub mod copies;
pub mod data;
pub mod files;
pub mod first;
pub mod moves;
pub mod network;
pub mod upgrades;
pub mod words;

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::record as format;
use jadpo_db::{Before, BeforeSide, Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};

pub use compare::{Family, Need};

/// Every stored field the project has, as the access record names it:
/// `todo.Todo.created_at` (chunk 10.4b).
pub(crate) fn present_fields(db: &dyn Db, project: Project) -> std::collections::BTreeSet<String> {
    let lookup = crate::lookups::Lookup::new(db, project);
    let entities = crate::data::Entities::new(db, project);
    let mut out = std::collections::BTreeSet::new();
    for policy in crate::policy::access(db, project).entities.values() {
        let name = crate::policy::report::qualified(&lookup, &policy.entity);
        if let Some(model) = entities.get(&policy.entity) {
            for field in &model.fields {
                out.insert(format!("{name}.{}", field.name));
            }
        }
    }
    out
}

/// Every change since the before side that needs a person, sorted by
/// subject; empty without a before side. A record whose source has errors
/// isn't compared, since what it would say isn't known.
#[salsa::tracked(returns(ref))]
pub fn needs(db: &dyn Db, project: Project) -> Vec<Need> {
    let Before::At(before) = project.before(db) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let graph = crate::graph::graph(db, project);
    let moves = moves::Moves::new(before.text(jadpo_db::IDENTITIES), &before.domains, graph);
    api_needs(db, project, before, &mut out);
    event_needs(db, project, before, &moves, &mut out);
    if let Some(now) = access::record_text(db, project) {
        let now = now.as_deref().unwrap_or("");
        let was = before.text(access::PATH);
        if let Some(was) = was {
            // Read in today's names, so a domain moved keeps its grants.
            let fields = present_fields(db, project);
            compare::access_needs(
                access::PATH,
                &moves.text_now(was),
                now,
                &|field| fields.contains(field),
                &mut out,
            );
        }
        compare::own_source_needs(access::PATH, was.unwrap_or(""), now, &mut out);
    }
    if let (Some(was), Some(now)) = (network_before(before), network::record_text(db, project)) {
        compare::network(network::PATH, was, now.as_deref().unwrap_or(""), &mut out);
    }
    let now = written(db, project, jadpo_db::LOCK).unwrap_or_default();
    let own = &crate::own_sources::own_sources(db, project).entries;
    compare::lock(
        jadpo_db::LOCK,
        before.text(jadpo_db::LOCK).unwrap_or(""),
        &now,
        own,
        &mut out,
    );
    if let Some(was) = before.text(jadpo_db::LOCK)
        && was != now
    {
        upgrade_needs(db, project, before, &mut out);
    }
    let registry = crate::graph::registry(db, project);
    compare::domains(
        &before.domains,
        |domain| moves.born(domain),
        &domains(db, project),
        |domain| registry.born(jadpo_graph::Kind::Domain, domain, None),
        &mut out,
    );
    data::needs(db, project, before, &mut out);
    threshold_needs(db, project, before, &moves, &mut out);
    erasure_needs(db, project, before, &mut out);
    out.sort();
    out.dedup_by(|a, b| a.subject == b.subject && a.change == b.change);
    out
}

/// What an upgrade changed of what the app uses (area 18, "Package
/// upgrades"; chunk V4), read only when the lock moved: `jadpo check` reads
/// the before side's sources and surfaces then.
fn upgrade_needs(db: &dyn Db, project: Project, before: &BeforeSide, out: &mut Vec<Need>) {
    let was = upgrades::Side::read(
        before
            .files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );
    let sources = project
        .files(db)
        .iter()
        .map(|file| (file.path(db).as_str(), file.text(db).as_str()));
    let surfaces = project.records(db).iter().filter_map(|record| {
        let text = record.text.as_ref().ok()?;
        Some((record.path.as_str(), text.as_str()))
    });
    let now = upgrades::Side::read(sources.chain(surfaces));
    for finding in upgrades::review(&was, &now) {
        let path = format!(
            "{}/{}",
            jadpo_db::package_folder(&finding.package),
            format::SURFACE_FILE
        );
        out.push(Need {
            subject: finding.subject,
            change: finding.change,
            family: Family::Lock,
            path,
            heading: finding.heading,
            said: finding.said,
            who: Vec::new(),
        });
    }
}

/// The network record on the before side. A before side with none whose
/// `app.jadpo` has no `connections:` block reached no outside host, so it
/// is read as empty and the change that adds the first host is compared as
/// usual; one with the block and no record is a project from before the
/// record, compared with nothing (2026-10-31).
fn network_before(before: &BeforeSide) -> Option<&str> {
    match before.text(network::PATH) {
        Some(text) => Some(text),
        None if !before_connections(before) => Some(""),
        None => None,
    }
}

/// Whether the before side's `application { }` has a `connections:` block;
/// `true` when its `app.jadpo` can't be read, so nothing is assumed.
fn before_connections(before: &BeforeSide) -> bool {
    use jadpo_syntax::ast::{self, AstNode};
    let Some(text) = before.text(jadpo_db::PROJECT_FILE) else {
        return true;
    };
    let parse = jadpo_syntax::parse_file(text);
    if parse.has_errors() {
        return true;
    }
    parse
        .syntax()
        .children()
        .filter_map(ast::SingletonDecl::cast)
        .filter(|decl| {
            decl.keyword()
                .is_some_and(|word| word.text() == "application")
        })
        .filter_map(|decl| decl.member_list())
        .flat_map(|list| {
            list.syntax()
                .children()
                .filter_map(ast::Member::cast)
                .collect::<Vec<_>>()
        })
        .any(|member| {
            member
                .member_key()
                .is_some_and(|key| key.syntax().text() == "connections")
        })
}

fn written(db: &dyn Db, project: Project, path: &str) -> Option<String> {
    project
        .records(db)
        .iter()
        .find(|record| record.path == path)
        .and_then(|record| record.text.clone().ok())
}

/// The project's domains: each folder under `domains/` holding a file.
fn domains(db: &dyn Db, project: Project) -> BTreeSet<String> {
    project
        .files(db)
        .iter()
        .map(|file| file.path(db).as_str())
        .chain(
            project
                .records(db)
                .iter()
                .map(|record| record.path.as_str()),
        )
        .chain(project.other_files(db).iter().map(String::as_str))
        .filter_map(|path| {
            let rest = path.strip_prefix("domains/")?;
            let (domain, _) = rest.split_once('/')?;
            Some(domain.to_string())
        })
        .collect()
}

fn api_needs(db: &dyn Db, project: Project, before: &BeforeSide, out: &mut Vec<Need>) {
    if !crate::routes::routes_clean(db, project) {
        return;
    }
    let after = crate::routes::record::record_texts(db, project);
    for (path, text) in &before.files {
        let Some((kind, _)) = format::kind_of(path) else {
            continue;
        };
        if kind.word != format::API.word {
            continue;
        }
        let api = path
            .trim_start_matches("api/")
            .trim_end_matches(format::EXTENSION);
        compare::api(api, path, text, after.get(api).map(String::as_str), out);
    }
    // An API new in this change compares nothing, but one whose rate
    // limits are off still needs a person (area 16, "Turning a limit off").
    for (api, text) in after {
        let path = crate::routes::record::path(api);
        if before.text(&path).is_none() {
            compare::rate_limits(api, &path, "", text, out);
        }
    }
}

fn event_needs(
    db: &dyn Db,
    project: Project,
    before: &BeforeSide,
    moves: &moves::Moves,
    out: &mut Vec<Need>,
) {
    use crate::events::record as events;
    if !events::events_clean(db, project) {
        return;
    }
    let after: BTreeMap<&str, Vec<format::Entry>> = events::record_texts(db, project)
        .iter()
        .map(|(domain, text)| (domain.as_str(), compare::entries(text, &format::EVENTS)))
        .collect();
    for (path, text) in &before.files {
        let Some(domain) = events::domain_of(path) else {
            continue;
        };
        // Each event is looked for where it is now: under its domain's
        // name now, or in the domain it moved to.
        let now = |heading: &str| {
            let (kind, name) = heading.split_once(' ')?;
            let named = moves.now(&format!("{domain}.{name}"));
            let (domain, name) = named.split_once('.')?;
            after
                .get(domain)?
                .iter()
                .find(|entry| entry.heading == format!("{kind} {name}"))
                .cloned()
        };
        compare::events_now(domain, path, text, now, out);
    }
}

/// Each threshold raised or removed, and each disk floor lowered, since
/// the before side (area 16, "Setting and changing them"; chunk B13): the
/// monitoring files are compared by threshold name, read as text on both
/// sides, once today's thresholds check.
fn threshold_needs(
    db: &dyn Db,
    project: Project,
    before: &BeforeSide,
    moves: &moves::Moves,
    out: &mut Vec<Need>,
) {
    use crate::thresholds;
    if !thresholds::clean(db, project) {
        return;
    }
    for (path, was) in &before.files {
        let Some(domain) = thresholds::domain_of(path) else {
            continue;
        };
        let Some(was) = thresholds::written(was) else {
            continue;
        };
        // The domain's thresholds where they are now: under its name now,
        // or, merged into another, among every domain's.
        let every = || -> Vec<thresholds::Written> {
            project
                .files(db)
                .iter()
                .filter(|file| thresholds::domain_of(file.path(db)).is_some())
                .filter_map(|file| thresholds::written(file.text(db)))
                .flatten()
                .collect()
        };
        let now = match moves.domain_now(domain) {
            Some(now) => {
                let mut found = thresholds::written(&texts(
                    db,
                    project,
                    &format!("domains/{now}/monitoring.jadpo"),
                ))
                .unwrap_or_default();
                // Split, a threshold went with what it watches: the one
                // of its name in another domain watching the same thing.
                let gone: Vec<&thresholds::Written> = was
                    .iter()
                    .filter(|was| !found.iter().any(|now| now.name == was.name))
                    .collect();
                if !gone.is_empty() {
                    let elsewhere = every();
                    for was in gone {
                        if let Some(moved) = elsewhere.iter().find(|now| {
                            now.name == was.name
                                && now.watches.is_some()
                                && now.watches == was.watches
                        }) {
                            found.push(moved.clone());
                        }
                    }
                }
                found
            }
            None => every(),
        };
        for (subject, change) in thresholds::loosened(Some(domain), &was, &now) {
            out.push(Need {
                said: words::said(&Family::Thresholds, &subject, change),
                subject,
                change: change.to_string(),
                family: Family::Thresholds,
                path: path.clone(),
                heading: None,
                who: Vec::new(),
            });
        }
    }
    if let Some(was) = before.text(jadpo_db::PROJECT_FILE) {
        let now = texts(db, project, jadpo_db::PROJECT_FILE);
        for subject in
            thresholds::floors_lowered(&thresholds::floors(was), &thresholds::floors(&now))
        {
            out.push(Need {
                said: words::said(&Family::Thresholds, &subject, thresholds::LOWERED),
                subject,
                change: thresholds::LOWERED.to_string(),
                family: Family::Thresholds,
                path: jadpo_db::PROJECT_FILE.to_string(),
                heading: None,
                who: Vec::new(),
            });
        }
    }
}

/// Each connection that keeps personal data after a person is erased, with
/// no acceptance the before side holds and the project still has saying why.
fn erasure_needs(db: &dyn Db, project: Project, before: &BeforeSide, out: &mut Vec<Need>) {
    use crate::provider_erasure::{self, DATA_STAYS};
    if !provider_erasure::clean(db, project) {
        return;
    }
    let history: Vec<files::Acceptance> = files::acceptances(db, project)
        .into_iter()
        .filter(|acceptance| {
            before.text(&acceptance.path).is_some()
                && acceptance.reason.is_some()
                && acceptance.problems.is_empty()
        })
        .collect();
    for unerased in provider_erasure::unerased(db, project) {
        let accepted = history.iter().any(|acceptance| {
            acceptance
                .entries
                .iter()
                .any(|entry| entry.subject == unerased.connection && entry.change == DATA_STAYS)
        });
        if !accepted {
            out.push(Need {
                said: unerased.said(),
                subject: unerased.connection.clone(),
                change: DATA_STAYS.to_string(),
                family: Family::Erasure,
                path: jadpo_db::PROJECT_FILE.to_string(),
                heading: None,
                who: Vec::new(),
            });
        }
    }
}

/// Where a threshold's change shows: the threshold's name when it is
/// still there, else the file.
fn threshold_span(db: &dyn Db, project: Project, need: &Need) -> Span {
    crate::thresholds::thresholds(db, project)
        .thresholds
        .iter()
        .find(|threshold| {
            need.subject == threshold.subject
                || need
                    .subject
                    .strip_prefix(&threshold.subject)
                    .is_some_and(|rest| rest.starts_with('.'))
        })
        .map_or_else(
            || crate::tree::file_span(&need.path),
            |threshold| threshold.at.clone(),
        )
}

/// The added acceptances: those the before side doesn't have.
fn added(before: &BeforeSide, all: &[files::Acceptance]) -> Vec<files::Acceptance> {
    all.iter()
        .filter(|acceptance| before.text(&acceptance.path).is_none())
        .cloned()
        .collect()
}

/// The changes no added acceptance lists yet, which `jadpo acceptance new`
/// drafts.
pub fn unaccepted(db: &dyn Db, project: Project) -> Vec<Need> {
    let Before::At(before) = project.before(db) else {
        return Vec::new();
    };
    let listed: BTreeSet<(String, String)> = added(before, &files::acceptances(db, project))
        .iter()
        .flat_map(|acceptance| acceptance.entries.iter())
        .map(|entry| (entry.subject.clone(), entry.change.clone()))
        .collect();
    needs(db, project)
        .iter()
        .filter(|need| !listed.contains(&(need.subject.clone(), need.change.clone())))
        .cloned()
        .collect()
}

/// Every problem with the project's acceptances: `acceptance.invalid`
/// always, and with a before side `acceptance.missing`,
/// `acceptance.unmatched`, `acceptance.no_reason` and `acceptance.edited`,
/// or `acceptance.base_missing` when the base commit isn't in the clone.
#[salsa::tracked(returns(ref))]
pub fn problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    if project.layout(db) != jadpo_db::Layout::Project {
        return Vec::new();
    }
    let all = files::acceptances(db, project);
    let mut out: Vec<Diagnostic> = all
        .iter()
        .flat_map(|acceptance| acceptance.problems.iter().cloned())
        .collect();
    let before = match project.before(db) {
        Before::At(before) => before,
        Before::Missing { base } => {
            out.push(base_missing(base));
            return out;
        }
        // With no before side, nothing says what this change added, so a
        // removal is held to any acceptance with a reason (chunk V3).
        Before::Nothing(_) => {
            out.extend(data::unaccepted(db, project));
            return out;
        }
        Before::NotRead => return out,
    };
    for acceptance in &all {
        if let Some(was) = before.text(&acceptance.path)
            && format::normalise(was) != format::normalise(&texts(db, project, &acceptance.path))
        {
            out.push(edited(acceptance, before));
        }
    }
    let added = added(before, &all);
    let needs = needs(db, project);
    let uncompared = uncompared(db, project);
    let wanted: BTreeSet<(&str, &str)> = needs
        .iter()
        .map(|need| (need.subject.as_str(), need.change.as_str()))
        .collect();
    let mut listed: BTreeSet<(&str, &str)> = BTreeSet::new();
    for acceptance in &added {
        if acceptance.problems.is_empty() && acceptance.reason.is_none() {
            out.push(no_reason(acceptance));
        }
        for entry in &acceptance.entries {
            listed.insert((&entry.subject, &entry.change));
            if !wanted.contains(&(entry.subject.as_str(), entry.change.as_str())) {
                out.push(unmatched(entry, needs, before, &uncompared));
            }
        }
    }
    // One error per kind of change and file, naming each subject.
    let mut missing: BTreeMap<(String, String, Family), Vec<&Need>> = BTreeMap::new();
    for need in needs {
        if !listed.contains(&(need.subject.as_str(), need.change.as_str())) {
            missing
                .entry((need.path.clone(), need.change.clone(), need.family.clone()))
                .or_default()
                .push(need);
        }
    }
    for ((path, change, family), needs) in missing {
        out.push(missing_acceptance(
            db, project, &path, &change, &family, &needs,
        ));
    }
    out
}

fn texts(db: &dyn Db, project: Project, path: &str) -> String {
    project
        .files(db)
        .iter()
        .find(|file| file.path(db) == path)
        .map(|file| file.text(db).clone())
        .unwrap_or_default()
}

/// What the error says a change does, by the kind of change and the
/// record it shows in.
fn said(change: &str, family: &Family) -> (&'static str, &'static str) {
    let api = *family == Family::Api;
    match change {
        "ApiChange.route_removed" => (
            "removing a route can break clients",
            "Clients that call it get 404 from the next deploy.",
        ),
        "ApiChange.input_field_required" if api => (
            "a new required input field can break clients",
            "Clients that don't send it yet are refused with 400.",
        ),
        "ApiChange.input_field_required" => (
            "a new required field can break the events already waiting",
            "Events in the outbox were written without it, and are read with the new shape.",
        ),
        "ApiChange.rule_tightened" if api => (
            "a tightened rule can refuse what clients send",
            "A value a client sends today may be refused with 400 from the next deploy.",
        ),
        "ApiChange.rule_tightened" => (
            "a tightened rule can refuse the events already waiting",
            "Events in the outbox were written to the old rule, and are read with the new one.",
        ),
        "ApiChange.output_field_removed" if api => (
            "removing an output field can break clients",
            "Clients that read it find it gone.",
        ),
        "ApiChange.output_field_removed" => (
            "removing an event's field can break its subscribers",
            "Subscribers, other domains' among them, read what an event carries.",
        ),
        "ApiChange.output_field_retyped" if api => (
            "retyping an output field can break clients",
            "Clients that read it get values of another kind.",
        ),
        "ApiChange.output_field_retyped" => (
            "retyping an event's field can break its subscribers",
            "Subscribers read what an event carries, and events in the outbox were written with the old type.",
        ),
        "ApiChange.media_type_changed" => (
            "changing what a route sends can break clients",
            "Clients read its body as the media type it had.",
        ),
        "ApiChange.failure_changed" => (
            "changing a failure code can break clients",
            "Clients that handle the failure by its code or status no longer recognise it.",
        ),
        "ApiChange.event_removed" => (
            "removing an event can break its subscribers",
            "Events already in the outbox, and subscribers in other domains, still name it.",
        ),
        "PolicyChange.route_public" => (
            "opening a route to anyone widens who can call it",
            "Anyone at all may now call it, without signing in.",
        ),
        "PolicyChange.confirmation_removed" => (
            "no longer confirming a route with a passkey lets a stolen session through",
            "A signed-in session alone now runs a request that needed the person's own passkey.",
        ),
        "PolicyChange.rate_limit_removed" => (
            "turning a rate limit off lets a caller send as many requests as they like",
            "Nothing of Jadpo's limits how often it is called; only a credential it refuses still counts against its address.",
        ),
        "PolicyChange.widened" => (
            "widening who can do what needs a person",
            "Callers who were refused are now let in.",
        ),
        "PolicyChange.restriction_removed" => (
            "removing a field's restriction widens who can reach it",
            "The field now follows its record's grants, which let more callers in.",
        ),
        "PolicyChange.tenancy_loosened" => (
            "loosening tenancy lets records cross tenants",
            "Records that stayed inside their tenant are now shared by every tenant.",
        ),
        "PolicyChange.shared_entity_added" => (
            "a new entity shared by every tenant needs a person",
            "An entity belongs to a tenant unless a person accepts otherwise.",
        ),
        "PolicyChange.listing_added" => (
            "listing an action replaces its entities' grants",
            "The people its line names may now make its writes, whatever the entities' grants say.",
        ),
        "PolicyChange.listing_removed" => (
            "removing a listing changes who can run it",
            "It now takes its permission from its entities' grants, which may let more callers in.",
        ),
        "PolicyChange.scopes_loosened" => (
            "loosening scopes lets tokens issued to other applications do more",
            "A token that was refused, or needed another scope, is now let in, as far as its person's grants allow.",
        ),
        "PolicyChange.sign_in_loosened" => (
            "loosening sign-in past its limit weakens it",
            "Past its limit, a setting makes guessing or reusing a sign-in link or code easier.",
        ),
        compare::BOT_CHECK_LOOSENED => (
            "letting requests through while the bot check's provider is down weakens it",
            "While the provider can't be reached, a script's requests run as a person's would, with no check at all.",
        ),
        compare::MATTER_TEST_DEVICES => (
            "letting in Matter test devices lets in devices nobody certified",
            "Anyone can sign a certificate with the CSA's test authorities, so a device that only claims to be a certified lock could join the fabric and be given its certificate.",
        ),
        "PolicyChange.role_requirements_changed" => (
            "changing how a role must be signed in to needs a person",
            "Who keeps the role, and where their access is revoked, follows from it, whether it is tighter or looser.",
        ),
        "PolicyChange.own_source_added" => (
            "a new own source lets its repositories in without a person",
            "A package from a repository under it installs without `PackageChange.git_source`, and an agent could use that to let in a stranger's code.",
        ),
        "NetworkChange.host_added" => (
            "a new outside host the app can send data to needs a person",
            "Data the app holds can now leave for a host it couldn't reach before.",
        ),
        compare::BORDER_ROUTER => (
            "making Jadpo a border router changes how your network routes",
            "Other computers and phones on the network then reach its Thread network's devices through Jadpo, and those devices reach them.",
        ),
        "PackageChange.git_source" => (
            "a package installed from git has no verified publisher",
            "Nothing verifies who published a package from git, as the registry does.",
        ),
        "PackageChange.service_image" => (
            "a service's new or changed image needs a person before it runs",
            "Jadpo starts the image beside the app, and the app sends it data, so an upgrade mustn't swap in another image unseen.",
        ),
        crate::provider_erasure::DATA_STAYS => (
            "a connection that can't erase the personal data it receives needs a person",
            "Erasing a person asks each provider that holds their data to erase it, and this one can't be asked.",
        ),
        "PackageChange.operation_removed" => (
            "an upgrade removes an operation the app uses",
            "The app called it, and the package no longer has it.",
        ),
        "PackageChange.declaration_removed" => (
            "an upgrade removes a declaration the app uses",
            "The app wrote its name, and the package no longer has it.",
        ),
        "PackageChange.operation_changed" => (
            "an upgrade changes an operation the app uses",
            "What it sends, what it answers or how it is asked for is no longer what the app was written against.",
        ),
        "PackageChange.field_removed" => (
            "an upgrade removes a field the app uses",
            "An operation or declaration the app uses reaches it, so what the app sends or reads no longer has it.",
        ),
        "PackageChange.field_retyped" => (
            "an upgrade retypes a field the app uses",
            "An operation or declaration the app uses reaches it, so it now holds other values.",
        ),
        "PackageChange.failure_added" => (
            "a new failure on an operation the app uses needs a person",
            "The provider can now answer in a way the app was never written to handle.",
        ),
        "PackageChange.host_changed" => (
            "an upgrade changes the hosts a provider package reaches",
            "The app's data and credential go wherever the package says, and that has moved.",
        ),
        "PackageChange.credential_changed" => (
            "an upgrade changes a provider's credential scheme",
            "The app's secret is now sent another way, and may need replacing.",
        ),
        "ThresholdChange.raised" => (
            "raising a threshold can silence its alert",
            "What went past the old limit no longer goes past this one, so no one is told when it gets worse.",
        ),
        "ThresholdChange.removed" => (
            "removing a threshold can silence its alert",
            "What it watched is no longer judged against it, so no one is told when it gets worse.",
        ),
        "ThresholdChange.lowered" => (
            "lowering a disk store's floor fills more of its disk",
            "Puts go on until less of the disk is free, and the alert on the floor comes later.",
        ),
        "DomainChange.created" => (
            "a new domain needs a person",
            "A domain is a boundary other code is shaped around.",
        ),
        "DomainChange.renamed" => (
            "a renamed domain needs a person",
            "A domain is a boundary other code is shaped around, and its name is written before each call into it.",
        ),
        "DataChange.column_dropped" => (
            "dropping a column removes its data for good",
            "Every value it holds goes when the migration runs, and no build can bring it back.",
        ),
        "DataChange.table_dropped" => (
            "dropping a table removes its records for good",
            "Every record it holds goes when the migration runs, and no build can bring it back.",
        ),
        "DataChange.entity_removed" => (
            "removing an entity takes its records out of the app's reach",
            "Its table stays, retired, where no code, erasure or retention reaches its records, and only dropping the table ends that.",
        ),
        "DataChange.entity_moved" => (
            "moving an entity to another store leaves its records behind",
            "Its table starts empty in the new store, and nothing copies the records across.",
        ),
        copies::CHANGE => (
            "copying a field where more people may read it needs a person",
            "Everyone who may read the field it is stored in sees what only some could read where it came from.",
        ),
        change if change.ends_with("_declined") => (
            "declining a security rule needs a person",
            "An agent can write a decline's reason itself, so a person accepts each decline of a security rule.",
        ),
        _ => (
            "this change needs a person",
            "It can break someone else, or widen who can do what.",
        ),
    }
}

/// The changes that let more callers do something, whose question asks
/// for the widening's limits.
fn widens_who(change: &str) -> bool {
    matches!(
        change,
        "PolicyChange.widened"
            | "PolicyChange.restriction_removed"
            | "PolicyChange.listing_added"
            | "PolicyChange.listing_removed"
    )
}

/// Where a change shows: its entry's line in the record when it has one,
/// else the file.
fn place(db: &dyn Db, project: Project, path: &str, heading: Option<&str>) -> Span {
    let text = written(db, project, path).unwrap_or_default();
    let found = heading.and_then(|heading| {
        let mut start = 0usize;
        for line in text.split_inclusive('\n') {
            if line.trim_end_matches('\n') == heading {
                return Some((start, start + heading.len()));
            }
            start += line.len();
        }
        None
    });
    match found {
        Some((start, end)) => Span::new(path, start as u32, end as u32),
        None => crate::tree::file_span(path),
    }
}

fn missing_acceptance(
    db: &dyn Db,
    project: Project,
    path: &str,
    change: &str,
    family: &Family,
    needs: &[&Need],
) -> Diagnostic {
    let (what, why) = said(change, family);
    let subjects: Vec<String> = needs.iter().map(|need| need.subject.clone()).collect();
    // The question to put to the person, and the entries their agreement
    // writes, said once for every such error (chunk 10.9a).
    // A widening of who may do what asks for its limits rather than a yes,
    // since a request that names it rarely says who and which records
    // (chunk 10.11a).
    let asked = if widens_who(change) {
        "Who may do it, and to which records?"
    } else {
        "Do you accept it?"
    };
    let question = format!(
        "{}{}: {}. {asked}",
        what[..1].to_uppercase(),
        &what[1..],
        subjects.join(", ")
    );
    let entries: Vec<String> = needs
        .iter()
        .map(|need| format!("{}: {change}", need.subject))
        .collect();
    let span = match family {
        Family::Decline => decline_span(db, project, needs[0])
            .unwrap_or_else(|| place(db, project, path, needs[0].heading.as_deref())),
        Family::Data => data::span(db, project, needs[0]),
        Family::Thresholds => threshold_span(db, project, needs[0]),
        Family::Erasure => crate::provider_erasure::connection_span(db, project, &needs[0].subject)
            .unwrap_or_else(|| crate::tree::file_span(path)),
        _ => place(db, project, path, needs[0].heading.as_deref()),
    };
    if *family == Family::Erasure {
        let said: Vec<String> = needs.iter().map(|need| need.said.clone()).collect();
        return Diagnostic::new(
            &rule::ACCEPTANCE_MISSING,
            format!("{what}: {}", subjects.join(", ")),
        )
        .at(span, change)
        .reason(format!(
            "{why} Here: {}. So a person says why the data stays: no acceptance lists {}.",
            said.join("; "),
            if subjects.len() == 1 {
                format!("`{}: {change}`", subjects[0])
            } else {
                format!("these as `{change}`")
            }
        ))
        .next("Declare the package's `erasure:` and name the connection's `erasure: { key: }`, or stop and ask your user whether to accept this, saying what it allows and for whom: the decision is theirs, and a general go-ahead isn't one. Once they agree to this change, `jadpo acceptance new <purpose>` writes it, and its reason quotes their words")
        .sign_off(question, entries);
    }
    Diagnostic::new(
        &rule::ACCEPTANCE_MISSING,
        format!("{what}: {}", subjects.join(", ")),
    )
    .at(span, change)
    .reason(format!(
        "{why} So a person accepts it: no acceptance this change adds lists {}.",
        if subjects.len() == 1 {
            format!("`{}: {change}`", subjects[0])
        } else {
            format!("these as `{change}`")
        }
    ))
    .next("Stop and ask your user whether to accept this, saying what it allows and for whom: the decision is theirs, and a general go-ahead isn't one. Once they agree to this change, `jadpo acceptance new <purpose>` writes it, and its reason quotes their words")
    .sign_off(question, entries)
}

/// The `decline` line a need for a declined security rule is about.
fn decline_span(db: &dyn Db, project: Project, need: &Need) -> Option<Span> {
    crate::declines::declines(db, project)
        .into_iter()
        .find(|decline| {
            jadpo_diag::find(&decline.rule).is_some_and(|rule| rule.security)
                && decline
                    .subject
                    .as_deref()
                    .is_some_and(|subject| access::qualify(&decline.path, subject) == need.subject)
        })
        .map(|decline| decline.span)
}

fn no_reason(acceptance: &files::Acceptance) -> Diagnostic {
    Diagnostic::new(
        &rule::ACCEPTANCE_NO_REASON,
        format!("`{}` has no reason", acceptance.path),
    )
    .at(acceptance.span.clone(), "no `///` reason above")
    .reason("An acceptance records a person's decision, so its reason is their own words, on a `///` line above `acceptance`, saying who gave them and where.")
    .next("Write your user's own words agreeing to these changes as the reason, with who said them and where, and never a reason of your own; if they haven't agreed, stop and ask them, and if they don't accept, delete the draft and undo the changes")
}

/// The records `needs` couldn't compare, since their sources have errors
/// (chunk 10.13): a change in them isn't seen until those are fixed.
fn uncompared(db: &dyn Db, project: Project) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !crate::routes::routes_clean(db, project) {
        out.push("the API records");
    }
    if !crate::events::record::events_clean(db, project) {
        out.push("the event records");
    }
    if access::record_text(db, project).is_none() {
        out.push("the access record");
    }
    if network::record_text(db, project).is_none() {
        out.push("the network record");
    }
    out
}

fn unmatched(
    entry: &files::Entry,
    needs: &[Need],
    before: &BeforeSide,
    uncompared: &[&str],
) -> Diagnostic {
    let same_subject: Vec<String> = needs
        .iter()
        .filter(|need| need.subject == entry.subject)
        .map(|need| format!("`{}`", need.change))
        .collect();
    let mut reason = if same_subject.is_empty() {
        "An acceptance allows the changes this change makes, so each entry must name one `jadpo check` reports.".to_string()
    } else {
        format!(
            "An acceptance allows the changes this change makes, so each entry must name one `jadpo check` reports; `{}` changes as {}.",
            entry.subject,
            crate::or_list(&same_subject)
        )
    };
    // Which baseline, and why: on the default branch itself, or with no
    // remote, it may not be the one the author had in mind.
    reason.push_str(&format!(
        " This change was compared with {}, {}.",
        before.described, before.why
    ));
    let next = if uncompared.is_empty() {
        "Remove the entry, or run `jadpo acceptance new <purpose>` to list what this change needs"
            .to_string()
    } else {
        reason.push_str(&format!(
            " While other errors stand, {} aren't compared, so a change in them isn't seen yet.",
            crate::and_list(&uncompared.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        ));
        "Fix the other errors first; if the entry still matches no change, remove it, or run `jadpo acceptance new <purpose>` to list what this change needs".to_string()
    };
    Diagnostic::new(
        &rule::ACCEPTANCE_UNMATCHED,
        format!("`{}: {}` matches no change", entry.subject, entry.change),
    )
    .at(entry.span.clone(), "nothing changed like this")
    .reason(reason)
    .next(next)
}

fn edited(acceptance: &files::Acceptance, before: &BeforeSide) -> Diagnostic {
    Diagnostic::new(
        &rule::ACCEPTANCE_EDITED,
        format!("`{}` was accepted before this change", acceptance.path),
    )
    .at(acceptance.span.clone(), "edited since")
    .reason(format!(
        "It is already on the before side ({}), so it is history: it allowed the change that added it, and allows nothing new.",
        before.described
    ))
    .next(format!(
        "Put it back with `git restore --source={} {}`, and list new changes in an acceptance of their own",
        before.commit, acceptance.path
    ))
}

fn base_missing(base: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::ACCEPTANCE_BASE_MISSING,
        format!("The base to compare with, {base}, isn't in this clone"),
    )
    .reason("`jadpo check` compares the change with the default branch at its merge base, and this clone was made without that commit, so what needs a person's acceptance can't be worked out.")
    .next("Fetch the history with `git fetch --unshallow`; in CI, check out with `fetch-depth: 0`")
}

/// The records the before side doesn't have that today's source writes:
/// `access.jadpo_record` or `network.jadpo_record` arriving with this
/// change, whose changes are compared with nothing (Richard, 2026-10-30).
pub fn introduced(db: &dyn Db, project: Project) -> Vec<&'static str> {
    let Before::At(before) = project.before(db) else {
        return Vec::new();
    };
    let access = (before.text(access::PATH).is_none())
        .then_some((access::PATH, access::record_text(db, project)));
    let network = network_before(before)
        .is_none()
        .then_some((network::PATH, network::record_text(db, project)));
    [access, network]
        .into_iter()
        .flatten()
        .filter(|(_, now)| matches!(now, Some(Some(_))))
        .map(|(path, _)| path)
        .collect()
}
