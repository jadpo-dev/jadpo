//! Area 12's schedules (chunk 6.2): each schedule read into a
//! [`ScheduleModel`] (how often it runs and the action of its own domain
//! it runs, with no arguments), `application { schedules: { store:
//! trigger: } }`, where every schedule's state and lease are kept and what
//! ticks a native deployable (chunk 8.2g), and the problems found on the
//! way.
//!
//! A schedule runs as the system with no tenant (area 9, `Access.system`;
//! area 12, "Background work and tenants"), so what its action reaches that
//! only `Access.public` grants is `policy.system_grant_missing`, as for a
//! subscriber (decided 2026-10-19). Its state and lease go in the store
//! `schedules: { store: }` names, or the only database when there is one;
//! with several and none named, each schedule is
//! `schedule.store_required` (area 12, "Outbox placement").

use std::collections::BTreeMap;
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Project, item_tree, location};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::{Key, Kind};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr};

use crate::lookups::{Lookup, NameView, SigView};
use crate::resolve::Names;
use crate::std_lib::StdNames;
use crate::tree::{self, node_span};
use crate::types::{Def, Ty, TypeView};

/// What a schedule holds, in the order `jadpo fmt` writes them.
pub const SCHEDULE_ITEMS: [&str; 6] = ["each", "every", "at", "on", "zone", "run"];

/// The units `every:` is written in (area 12): seconds, minutes, hours or
/// days, a day being exactly 24 hours.
pub const EVERY_UNITS: [&str; 4] = ["s", "m", "h", "d"];

/// One schedule, without positions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScheduleModel {
    pub key: Key,
    pub name: String,
    /// Its project-relative file and the line it starts on.
    pub path: String,
    pub line: u32,
    /// `every:`, in milliseconds: a whole number of seconds above zero.
    pub every_ms: u64,
    /// What it runs.
    pub run: ScheduleRun,
    /// For a schedule with `at:`, when it runs (area 12, "At a time of
    /// day"; chunk SC1); `every_ms` is then the longest gap between two of
    /// its days, or a minute over records.
    pub calendar: Option<jadpo_std::schedule::Calendar>,
    /// For a schedule over records, `each:` (chunk SC1).
    pub each: Option<EachModel>,
}

/// A schedule over an entity's records (area 12, "At times kept in
/// records"; chunk SC1).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EachModel {
    /// The entity whose records it reads.
    pub entity: String,
    /// Each argument of its action, a path read from the record: empty for
    /// the record itself.
    pub args: Vec<Vec<String>>,
    /// The tenant each record's run is limited to.
    pub tenant: crate::events::Tenant,
}

/// What a schedule runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScheduleRun {
    /// An action of its own domain, by key, called with nothing.
    Action(Key),
    /// The built-in purge of the entity of this name (area 5,
    /// "Lifecycle"): every entity whose lifecycle has `purge:` gets one,
    /// with nothing written for it (area 12, "Schedules"; chunk 6.2c), and
    /// so does every entity with a `retention:` of its own or on a field
    /// (area 15, "Retention"; chunk P2), which it applies too, and every
    /// event or email with a `retention:` on a field, by the type's
    /// identity (chunk P13).
    Purge(String),
    /// The built-in re-seal of every sealed field (area 15, "Rotating the
    /// key"; chunk P9): an application that keeps anything sealed gets one.
    Reseal,
}

impl ScheduleRun {
    /// The action it runs, when it runs one.
    pub fn action(&self) -> Option<&Key> {
        match self {
            ScheduleRun::Action(key) => Some(key),
            ScheduleRun::Purge(_) | ScheduleRun::Reseal => None,
        }
    }
}

/// How often the built-in purge schedule runs: hourly (area 12).
pub const PURGE_EVERY_MS: u64 = 60 * 60 * 1000;

/// Where the built-in purge schedule of an entity is declared: its
/// lifecycle's `purge:`, or else its own `retention:`, or else its first
/// field's (area 15; chunk P2), or else its audit's (area 16; chunk B11);
/// `None` when it has none of them.
pub fn purge_place(read: &crate::data::EntityRead) -> Option<&Span> {
    read.spans
        .purge
        .as_ref()
        .or(read.spans.retention.as_ref())
        .or(read.spans.field_retentions.first().map(|(_, span)| span))
        .or(read.spans.audit_retention.as_ref())
}

/// The built-in purge schedule of `entity`, when its lifecycle purges or
/// it has a retention, and it has a store: `Member.purge`, keyed by the
/// entity's born name so a rename keeps its state and run records,
/// declared where its `purge:` is written, or its first `retention:`.
fn purge_schedule(
    db: &dyn Db,
    project: Project,
    read: &crate::data::EntityRead,
) -> Option<ScheduleModel> {
    let entity = &read.model;
    entity.store.as_ref()?;
    let span = purge_place(read)?;
    Some(ScheduleModel {
        key: Key::new(Kind::Schedule, &format!("{}.purge", entity.born)),
        name: format!("{}.purge", entity.name),
        path: entity.path.clone(),
        line: crate::events::location_line(db, project, &entity.path, span.start),
        every_ms: PURGE_EVERY_MS,
        run: ScheduleRun::Purge(entity.name.clone()),
        calendar: None,
        each: None,
    })
}

/// Every entity's built-in purge schedule, by the entity's name, with
/// where its `purge:` or first `retention:` is written; then each event's
/// or email's whose field has a `retention:` (chunk P13), by the type's
/// identity, with where its first is written.
#[salsa::tracked(returns(ref))]
pub fn purge_schedules(db: &dyn Db, project: Project) -> Vec<(Arc<ScheduleModel>, Span)> {
    let mut out: Vec<(Arc<ScheduleModel>, Span)> = crate::data::entity_names(db, project)
        .iter()
        .filter_map(|name| {
            let read =
                crate::data::entity_read(db, project, crate::lookups::Name::new(db, name.clone()))
                    .as_ref()?;
            let model = purge_schedule(db, project, read)?;
            Some((Arc::new(model), purge_place(read)?.clone()))
        })
        .collect();
    for found in crate::data::event_retention::retained_types(db, project) {
        out.push((
            Arc::new(ScheduleModel {
                key: Key::new(Kind::Schedule, &format!("{}.purge", found.target())),
                name: format!("{}.purge", found.host),
                path: found.path.clone(),
                line: crate::events::location_line(db, project, &found.path, found.span.start),
                every_ms: PURGE_EVERY_MS,
                run: ScheduleRun::Purge(found.target().to_string()),
                calendar: None,
                each: None,
            }),
            found.span.clone(),
        ));
    }
    out
}

/// What the built-in re-seal schedule is called: every sealed field shares
/// one, since they share one key.
pub const RESEAL_SCHEDULE: &str = "field_encryption.reseal";

/// The built-in re-seal schedule (area 15, "Rotating the key"; chunk P9),
/// when the application keeps anything sealed in a store and names its key,
/// declared where `field_encryption_key:` is written.
#[salsa::tracked(returns(ref))]
pub fn reseal_schedule(db: &dyn Db, project: Project) -> Option<(Arc<ScheduleModel>, Span)> {
    let read = crate::data::sealed::field_key(db, project);
    read.setting.as_ref()?;
    let span = read.span.clone()?;
    let kept = crate::data::data_model(db, project)
        .entities
        .iter()
        .any(|entity| {
            entity.store.is_some() && entity.fields.iter().any(|field| field.sealed.is_some())
        });
    if !kept {
        return None;
    }
    Some((
        Arc::new(ScheduleModel {
            key: Key::new(Kind::Schedule, RESEAL_SCHEDULE),
            name: RESEAL_SCHEDULE.to_string(),
            path: span.path.clone(),
            line: crate::events::location_line(db, project, &span.path, span.start),
            every_ms: PURGE_EVERY_MS,
            run: ScheduleRun::Reseal,
            calendar: None,
            each: None,
        }),
        span,
    ))
}

/// One schedule as read, with its problems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleRead {
    pub name: String,
    pub model: Option<Arc<ScheduleModel>>,
    /// Where its declaration's name is, for a problem found later.
    pub span: Span,
    /// Where its `every:` value is written, when it is.
    pub every: Option<Span>,
    pub problems: Vec<Diagnostic>,
}

/// The schedules `file` declares, read.
#[salsa::tracked(returns(ref))]
pub fn schedules_in(db: &dyn Db, project: Project, file: File) -> Vec<ScheduleRead> {
    let items = item_tree(db, file);
    if !items
        .items
        .iter()
        .any(|item| item.kind == ItemKind::Schedule)
    {
        return Vec::new();
    }
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let path = file.path(db);
    let ownership = &location(db, project, file).ownership;
    let lookup = Lookup::within(db, project, ownership);
    let names = Names {
        path,
        ownership,
        table: &lookup,
        types: &lookup,
        std: StdNames::get(),
        library: None,
    };
    let mut out = Vec::new();
    for item in &items.items {
        if item.kind != ItemKind::Schedule {
            continue;
        }
        let Some(Decl::ScheduleDecl(decl)) = tree::decl_at(&source, item.index) else {
            continue;
        };
        let mut reader = Reader {
            db,
            project,
            path,
            lookup: &lookup,
            names: &names,
            domain: ownership.domain().map(str::to_string),
            out: Vec::new(),
        };
        let model = reader.schedule(&decl, &item.name, ownership);
        let span = decl.name().map_or_else(
            || node_span(path, decl.syntax()),
            |name| node_span(path, name.syntax()),
        );
        let every = decl
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
            .filter_map(|item| match item {
                ast::MemberItem::Member(member) => Some(member),
                _ => None,
            })
            .find(|member| {
                member
                    .member_key()
                    .is_some_and(|key| tree::written(key.syntax()) == "every")
            })
            .and_then(|member| member.value())
            .map(|value| node_span(path, value.syntax()));
        out.push(ScheduleRead {
            name: item.name.clone(),
            model: model.map(Arc::new),
            span,
            every,
            problems: reader.out,
        });
    }
    out
}

/// Every schedule that reads cleanly, the built-in purge schedules
/// among them, in key order.
#[salsa::tracked(returns(ref))]
pub fn schedules(db: &dyn Db, project: Project) -> Arc<Vec<Arc<ScheduleModel>>> {
    let mut out: Vec<Arc<ScheduleModel>> = project
        .files(db)
        .iter()
        .flat_map(|&file| schedules_in(db, project, file).iter())
        .filter_map(|read| read.model.clone())
        .chain(
            purge_schedules(db, project)
                .iter()
                .map(|(model, _)| Arc::clone(model)),
        )
        .chain(
            reseal_schedule(db, project)
                .iter()
                .map(|(model, _)| Arc::clone(model)),
        )
        .collect();
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out.dedup_by(|a, b| a.key == b.key);
    Arc::new(out)
}

/// Whether the project has a schedule at all: one it declares, read
/// cleanly or not, or an entity's built-in purge schedule.
#[salsa::tracked]
pub fn declares_schedules(db: &dyn Db, project: Project) -> bool {
    project.files(db).iter().any(|&file| {
        item_tree(db, file)
            .items
            .iter()
            .any(|item| item.kind == ItemKind::Schedule)
    }) || !purge_schedules(db, project).is_empty()
        || reseal_schedule(db, project).is_some()
}

/// The problems of the schedules `file` declares: how each reads, where
/// its state is kept, then what its action reaches that only
/// `Access.public` grants (area 9).
#[salsa::tracked(returns(ref))]
pub fn schedule_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let settings = schedules_settings(db, project);
    for read in schedules_in(db, project, file) {
        out.extend(read.problems.iter().cloned());
        if settings.store.is_none() && settings.problems.is_empty() {
            out.push(store_required(db, project, &read.name, &read.span));
        }
        let Some(model) = &read.model else { continue };
        let Some(action) = model.run.action() else {
            continue;
        };
        if !crate::policy::policy_clean(db, project) {
            continue;
        }
        // A schedule over records reads them as the system at every tick
        // (chunk SC1).
        if let Some(each) = &model.each
            && let Some(found) =
                crate::policy::reach::system_refused_read(db, project, &each.entity)
        {
            out.push(crate::events::system_refused(
                "schedule",
                &model.name,
                &read.span,
                &found,
            ));
            continue;
        }
        if let Some(found) = crate::policy::reach::system_refused(db, project, action.name()) {
            out.push(crate::events::system_refused(
                "schedule",
                &model.name,
                &read.span,
                &found,
            ));
        }
    }
    // An entity's built-in purge schedule keeps its state where every
    // schedule does.
    if settings.store.is_none() && settings.problems.is_empty() {
        let path = file.path(db);
        for (model, span) in purge_schedules(db, project) {
            if model.path == *path
                && let ScheduleRun::Purge(entity) = &model.run
            {
                out.push(purge_store_required(db, project, entity, span));
            }
        }
        // And the field key's built-in re-seal (area 15; chunk P9).
        if let Some((model, span)) = reseal_schedule(db, project)
            && model.path == *path
        {
            out.push(store_required(db, project, &model.name, span));
        }
    }
    out
}

/// `schedule.store_required` for an entity's built-in purge schedule, at
/// its `purge:`.
fn purge_store_required(db: &dyn Db, project: Project, entity: &str, span: &Span) -> Diagnostic {
    let databases = crate::data::connections(db, project).databases();
    let listed = crate::and_list(
        &databases
            .iter()
            .map(|d| format!("`{d}`"))
            .collect::<Vec<_>>(),
    );
    // The database the entity is in is the one to suggest.
    let model = crate::data::data_model(db, project);
    let first = model
        .entity(entity)
        .and_then(|entity| entity.store.as_deref())
        .or(databases.first().map(String::as_str))
        .unwrap_or("main");
    Diagnostic::new(
        &rule::SCHEDULE_STORE_REQUIRED,
        format!("`{entity}`'s purge has no database named to keep its state in"),
    )
    .at(span.clone(), "a schedule with no store for its state")
    .reason(format!(
        "Purge runs as a built-in schedule every hour, and each schedule keeps its next due time and the lease that lets one instance run it at a time in a database; this application has {listed}, and `app.jadpo` names none with `schedules: {{ store: }}`."
    ))
    .next(format!("Add `schedules: {{ store: {first} }}` to `application {{ }}` in `app.jadpo`"))
}

/// `schedule.store_required`: no database is named to keep a schedule's
/// state and lease in, and there isn't exactly one to default to.
fn store_required(db: &dyn Db, project: Project, name: &str, span: &Span) -> Diagnostic {
    let databases = crate::data::connections(db, project).databases();
    let listed = crate::and_list(
        &databases
            .iter()
            .map(|d| format!("`{d}`"))
            .collect::<Vec<_>>(),
    );
    let (message, reason, next) = match databases.first() {
        Some(first) => (
            format!("`{name}` has no database named to keep its state in"),
            format!(
                "Each schedule keeps its next due time and the lease that lets one instance run it at a time in a database; this application has {listed}, and `app.jadpo` names none with `schedules: {{ store: }}`."
            ),
            format!("Add `schedules: {{ store: {first} }}` to `application {{ }}` in `app.jadpo`"),
        ),
        None => (
            format!("`{name}` has no database to keep its state in"),
            "Each schedule keeps its next due time and the lease that lets one instance run it at a time in a database, and this application has none.".to_string(),
            "Add a PostgreSQL connection under `connections:` in `app.jadpo`".to_string(),
        ),
    };
    Diagnostic::new(&rule::SCHEDULE_STORE_REQUIRED, message)
        .at(span.clone(), "no store for its state")
        .reason(reason)
        .next(next)
}

/// `application { schedules: { store: } }`, read (area 12).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchedulesRead {
    /// The store every schedule's state and lease are kept in: the one
    /// named, or the only database. `None` with several databases and
    /// none named, or none at all.
    pub store: Option<String>,
    /// What ticks a native deployable (area 12, question 16; chunk 8.2g):
    /// the server's own timer unless `trigger:` says otherwise.
    pub trigger: jadpo_std::ScheduleTrigger,
    pub problems: Vec<Diagnostic>,
}

/// The project's `schedules:` settings.
#[salsa::tracked(returns(ref))]
pub fn schedules_settings(db: &dyn Db, project: Project) -> Arc<SchedulesRead> {
    let mut out = SchedulesRead::default();
    let connections = crate::data::connections(db, project);
    let databases = connections.databases();
    if let [only] = databases.as_slice() {
        out.store = Some(only.clone());
    }
    let Some(file) = project
        .files(db)
        .iter()
        .find(|file| file.path(db) == jadpo_db::PROJECT_FILE)
    else {
        return Arc::new(out);
    };
    let Some(source) = tree::source(db, *file) else {
        return Arc::new(out);
    };
    let path = file.path(db);
    for decl in source.decls() {
        let Decl::SingletonDecl(singleton) = decl else {
            continue;
        };
        if singleton.keyword().map(|t| t.text().to_string()).as_deref() != Some("application") {
            continue;
        }
        for (key, member) in tree::members(singleton.member_list()) {
            if tree::name_text(&key).as_deref() != Some("schedules") {
                continue;
            }
            let block = member.block();
            if block.is_none() {
                out.problems.push(
                    Diagnostic::new(&rule::SCHEDULE_SETTINGS_INVALID, "`schedules:` holds no block")
                        .at(node_span(path, member.syntax()), "not a block")
                        .reason("`schedules: { store: <connection> }` names the database every schedule's state and lease are kept in, and `trigger:` what ticks a native deployable.")
                        .next("Write `schedules: { store: main }`, naming a database connection"),
                );
            }
            for (setting, entry) in tree::members(block) {
                let name = tree::name_text(&setting).unwrap_or_default();
                if name == "trigger" {
                    if let Some(trigger) = trigger(path, &entry, &mut out.problems) {
                        out.trigger = trigger;
                    }
                    continue;
                }
                if name != "store" {
                    out.problems.push(
                        Diagnostic::new(
                            &rule::SCHEDULE_SETTINGS_INVALID,
                            format!("`{name}` isn't a schedules setting"),
                        )
                        .at(node_span(path, setting.syntax()), "not a setting")
                        .reason("`schedules:` holds `store:`, the database every schedule's state and lease are kept in, and `trigger:`, what ticks a native deployable.")
                        .next(format!("Remove `{name}:`")),
                    );
                    continue;
                }
                let written = entry
                    .value()
                    .map(|value| tree::written(value.syntax()))
                    .unwrap_or_default();
                if connections
                    .kind(&written)
                    .is_some_and(crate::data::ConnectionKind::is_database)
                {
                    out.store = Some(written);
                    continue;
                }
                let span = entry.value().map_or_else(
                    || node_span(path, entry.syntax()),
                    |v| node_span(path, v.syntax()),
                );
                let mut problem = Diagnostic::new(
                    &rule::SCHEDULE_SETTINGS_INVALID,
                    format!("`store: {written}` isn't a database"),
                )
                .at(span.clone(), "not a database")
                .reason(format!(
                    "A schedule's next due time and its lease are kept in a database; this application's databases are {}.",
                    crate::and_list(&databases.iter().map(|d| format!("`{d}`")).collect::<Vec<_>>())
                ));
                problem = match nearest(&written, databases.iter().map(String::as_str)) {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{written}`"))
                        .edit(span, near),
                    None => problem.next("Name a database connection"),
                };
                out.problems.push(problem);
            }
        }
    }
    Arc::new(out)
}

/// `trigger:`'s value, a `ScheduleTrigger`, or the problem with it.
fn trigger(
    path: &str,
    entry: &ast::Member,
    problems: &mut Vec<Diagnostic>,
) -> Option<jadpo_std::ScheduleTrigger> {
    use jadpo_std::ScheduleTrigger;
    let value = entry.value();
    let names = match value.as_ref().map(crate::types::Const::from_expr) {
        Some(crate::types::Const::Path(names)) => names,
        _ => Vec::new(),
    };
    if let [host, variant] = names.as_slice()
        && host == ScheduleTrigger::NAME
        && let Some(trigger) = ScheduleTrigger::from_name(variant)
    {
        return Some(trigger);
    }
    let written = value
        .as_ref()
        .map(|value| tree::written(value.syntax()))
        .unwrap_or_default();
    let span = value.as_ref().map_or_else(
        || node_span(path, entry.syntax()),
        |value| node_span(path, value.syntax()),
    );
    let variant = match names.as_slice() {
        [_, variant] => variant.as_str(),
        _ => written.as_str(),
    };
    // Cloudflare's cron, Kubernetes' CronJob and a timer are each some
    // other scheduler, or the server's own.
    let near = match variant {
        "cron" | "cloudflare_cron" | "cronjob" | "command" | "tick" => Some("external"),
        "timer" | "server" | "internal" => Some("native"),
        _ => nearest(variant, ScheduleTrigger::NAMES.iter().copied()),
    };
    let problem = Diagnostic::new(
        &rule::SCHEDULE_SETTINGS_INVALID,
        format!("`{written}` isn't a schedule trigger"),
    )
    .at(span.clone(), "not a `ScheduleTrigger`")
    .reason(
        "A native deployable ticks on the server's own timer, `ScheduleTrigger.native`, or when another scheduler runs its `tick` command, `ScheduleTrigger.external`; a Worker always ticks on Cloudflare's cron.",
    );
    problems.push(match near {
        Some(near) => problem
            .next(format!("Use `ScheduleTrigger.{near}` instead"))
            .edit(span, format!("ScheduleTrigger.{near}")),
        None => problem.next("Use `ScheduleTrigger.native` or `ScheduleTrigger.external`"),
    });
    None
}

/// Reads one schedule.
struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    path: &'a str,
    lookup: &'a Lookup<'a>,
    names: &'a Names<'a>,
    /// The schedule's own domain, whose action it runs.
    domain: Option<String>,
    out: Vec<Diagnostic>,
}

/// A schedule's `each:`, read: the entity, and the name its record goes
/// by in the schedule's other items.
struct EachRead {
    entity: String,
    binding: String,
}

/// The name a schedule over `entity`'s records calls each record (area
/// 12, "At times kept in records"): the last word of its name, in lower
/// case, `timer` for `PlugTimer`.
pub fn record_binding(entity: &str) -> String {
    let chars: Vec<char> = entity.chars().collect();
    let mut start = 0;
    for at in 1..chars.len() {
        let upper = chars[at].is_uppercase();
        let after_lower = chars[at - 1].is_lowercase() || chars[at - 1].is_ascii_digit();
        let before_lower = chars.get(at + 1).is_some_and(|c| c.is_lowercase());
        if upper && (after_lower || before_lower && chars[at - 1].is_uppercase()) {
            start = at;
        }
    }
    chars[start..].iter().collect::<String>().to_lowercase()
}

/// The longest gap between two of the days `days` holds, Monday the
/// lowest bit, counted round the week: a week for one day.
fn longest_gap(days: u8) -> u64 {
    let set: Vec<u64> = (0..7).filter(|day| days & (1 << day) != 0).collect();
    let Some(&first) = set.first() else {
        return 7;
    };
    let mut longest = 0;
    for pair in set.windows(2) {
        longest = longest.max(pair[1] - pair[0]);
    }
    let last = *set.last().unwrap_or(&first);
    longest.max(first + 7 - last)
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

impl Reader<'_> {
    fn span(&self, node: &impl AstNode) -> Span {
        node_span(self.path, node.syntax())
    }

    fn schedule(
        &mut self,
        decl: &ast::ScheduleDecl,
        name: &str,
        ownership: &jadpo_db::Ownership,
    ) -> Option<ScheduleModel> {
        let mut items: BTreeMap<String, ast::Member> = BTreeMap::new();
        for item in decl
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
        {
            let ast::MemberItem::Member(member) = item else {
                self.out.push(self.item_invalid(
                    self.span(&item),
                    "This isn't one of a schedule's items".to_string(),
                    "not an item",
                ));
                continue;
            };
            let Some(key) = member.member_key() else {
                continue;
            };
            let written = tree::written(key.syntax());
            if !SCHEDULE_ITEMS.contains(&written.as_str()) {
                let near = nearest(&written, SCHEDULE_ITEMS.iter().copied());
                let mut problem = self.item_invalid(
                    self.span(&key),
                    format!("`{written}` isn't something a schedule holds"),
                    "not a schedule item",
                );
                if let Some(near) = near {
                    problem = problem
                        .next(format!("Write `{near}:` instead of `{written}:`"))
                        .edit(self.span(&key), near);
                }
                self.out.push(problem);
                continue;
            }
            if items.contains_key(&written) {
                self.out.push(self.item_invalid(
                    self.span(&key),
                    format!("`{written}:` is given twice"),
                    "given again",
                ));
                continue;
            }
            items.insert(written, member);
        }
        let head = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let shaped = self.shape(&items, name, &head);
        let each = match items.get("each") {
            Some(member) => Some(self.each(member)?),
            None => None,
        };
        let every = items.get("every").and_then(|member| self.every(member));
        let calendar = items
            .contains_key("at")
            .then(|| self.calendar(&items, each.as_ref()))
            .flatten();
        let run = items.get("run").and_then(|member| match &each {
            Some(each) => self.run_each(member, each),
            None => self.run(member).map(|key| (key, Vec::new())),
        });
        if !shaped {
            return None;
        }
        let (run, args) = run?;
        let every_ms = match &calendar {
            Some(calendar) if each.is_some() => {
                let _ = calendar;
                jadpo_std::schedule::MINUTE_MS
            }
            Some(calendar) => match calendar.on {
                jadpo_std::schedule::On::Days(days) => longest_gap(days) * DAY_MS,
                _ => DAY_MS,
            },
            None => every?,
        };
        if items.contains_key("at") && calendar.is_none() {
            return None;
        }
        let registry = crate::graph::registry(self.db, self.project);
        let key = crate::graph::item_key(
            registry,
            Kind::Schedule,
            &ItemKind::Schedule,
            name,
            ownership,
        );
        let line = decl.syntax().text_range().start().into();
        let line = crate::events::location_line(self.db, self.project, self.path, line);
        let each = each.map(|each| EachModel {
            tenant: record_tenant(self.db, self.project, &each.entity),
            entity: each.entity,
            args,
        });
        Some(ScheduleModel {
            key,
            name: name.to_string(),
            path: self.path.to_string(),
            line,
            every_ms,
            run: ScheduleRun::Action(run),
            calendar,
            each,
        })
    }

    /// Which items a schedule gives together: `run:`, and exactly one of
    /// `every:` and `at:`, `at:` with its `zone:`, `on:` and `zone:` only
    /// beside `at:`, and `each:` only with `at:`. Whether they fit.
    fn shape(&mut self, items: &BTreeMap<String, ast::Member>, name: &str, head: &Span) -> bool {
        let has = |item: &str| items.contains_key(item);
        let mut ok = true;
        if !has("run") {
            self.out.push(self.item_invalid(
                head.clone(),
                format!("`{name}` has no `run:`"),
                "no `run:`",
            ));
            ok = false;
        }
        if has("every") && has("at") {
            let span = self.key_span(&items["at"]);
            self.out.push(
                self.item_invalid(
                    span,
                    format!("`{name}` has both `every:` and `at:`"),
                    "beside `every:`",
                )
                .next("Keep one: `every:` for an interval, or `at:` for a time of day"),
            );
            return false;
        }
        if !has("every") && !has("at") {
            self.out.push(self.item_invalid(
                head.clone(),
                format!("`{name}` has no `every:` or `at:`"),
                "no `every:` or `at:`",
            ));
            return false;
        }
        if has("every") {
            for item in ["on", "zone", "each"] {
                if let Some(member) = items.get(item) {
                    self.out.push(
                        self.item_invalid(
                            self.key_span(member),
                            format!("`{item}:` goes with `at:`, not `every:`"),
                            "beside `every:`",
                        )
                        .next(format!(
                            "Remove `{item}:`, or write `at:` in place of `every:`"
                        )),
                    );
                    ok = false;
                }
            }
        } else if !has("zone") {
            self.out.push(
                self.item_invalid(
                    head.clone(),
                    format!("`{name}` has `at:` but no `zone:`"),
                    "no `zone:`",
                )
                .reason("A schedule with `at:` runs when the clock shows that time in its `zone:`, and the same clock time is a different instant in each zone, so it names the zone it means.")
                .next("Add the zone, such as `zone: Zone.europe_london`"),
            );
            ok = false;
        }
        ok
    }

    fn key_span(&self, member: &ast::Member) -> Span {
        member
            .member_key()
            .map_or_else(|| self.span(member), |key| self.span(&key))
    }

    fn item_invalid(&self, span: Span, message: String, label: &str) -> Diagnostic {
        Diagnostic::new(&rule::SCHEDULE_ITEM_INVALID, message)
            .at(span, label.to_string())
            .reason("A schedule says when it runs, with `every:` or with `at:` and its `zone:` and `on:`, over records with `each:`, and the action it runs with `run:`; nothing else, since one run at a time, merged missed ticks and the next due time as the retry are how every schedule runs.")
            .next("Write `every: <duration>` or `at:` with `zone:`, and `run: <action>()`, once each")
    }

    /// `every:`: a whole number of seconds, minutes, hours or days, above
    /// zero.
    fn every(&mut self, member: &ast::Member) -> Option<u64> {
        let value = member.value();
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let span = value
            .as_ref()
            .map_or_else(|| self.span(member), |v| self.span(v));
        let unit_ok = EVERY_UNITS.iter().any(|unit| {
            written
                .strip_suffix(unit)
                .is_some_and(|n| !n.ends_with('m'))
        });
        let millis = jadpo_std::Dur::parse(&written)
            .filter(|_| unit_ok)
            .and_then(|dur| u64::try_from(dur.millis).ok())
            .filter(|&millis| millis > 0 && i64::try_from(millis).is_ok());
        if millis.is_none() {
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_EVERY_INVALID,
                    format!("`every: {written}` can't be how often a schedule runs"),
                )
                .at(span, "not seconds, minutes, hours or days")
                .reason("`every:` is a whole number of seconds, minutes, hours or days above zero (`30s`, `15m`, `1h`, `1d`), counted in UTC from when the application starts.")
                .next("Write a duration such as `every: 15m`"),
            );
        }
        millis
    }

    /// `each:`: an entity of the schedule's own domain kept in a store.
    fn each(&mut self, member: &ast::Member) -> Option<EachRead> {
        let value = member.value();
        let span = value
            .as_ref()
            .map_or_else(|| self.span(member), |v| self.span(v));
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let invalid = |message: String, label: String| {
            Diagnostic::new(&rule::SCHEDULE_EACH_INVALID, message)
                .at(span.clone(), label)
                .reason("`each:` names the entity whose records give a schedule its times, which the runtime reads from the entity's store at every tick, so it is an entity of the schedule's own domain kept in a store.")
        };
        let Some(Expr::NameRef(name)) = value.as_ref() else {
            self.out.push(
                invalid(
                    format!("`each: {written}` isn't an entity"),
                    "not an entity".into(),
                )
                .next("Name an entity of this domain, such as `each: Reminder`"),
            );
            return None;
        };
        let entity = tree::name_ref_text(name)?;
        let Some(symbol) = self.lookup.declared(&entity).first().cloned() else {
            let mut problems = Vec::new();
            self.names
                .type_expr(value.as_ref()?, crate::resolve::Want::Type, &mut problems);
            if problems.is_empty() {
                self.out.push(
                    invalid(format!("`{entity}` isn't an entity"), "not declared".into())
                        .next("Name an entity of this domain"),
                );
            }
            self.out.extend(problems);
            return None;
        };
        if symbol.kind != ItemKind::Entity {
            let what = match &symbol.kind {
                ItemKind::Type(base) => format!("an {} type", format!("{base:?}").to_lowercase()),
                other => other.with_a(),
            };
            self.out.push(
                invalid(format!("`{entity}` isn't an entity"), what).next(format!(
                    "Keep {} as the records of an entity in this domain, and name it in `each:`",
                    plural_of(&record_binding(&entity))
                )),
            );
            return None;
        }
        if symbol.ownership.domain().map(str::to_string) != self.domain {
            let domain = symbol.ownership.domain().unwrap_or("the root").to_string();
            self.out.push(
                invalid(
                    format!("`{entity}` is an entity of domain `{domain}`"),
                    format!("an entity of domain `{domain}`"),
                )
                .next("Write the schedule in the domain whose records give its times"),
            );
            return None;
        }
        let model = crate::data::data_model(self.db, self.project);
        if model
            .entity(&entity)
            .is_none_or(|found| found.store.is_none() || found.redis)
        {
            self.out.push(
                invalid(
                    format!("`{entity}` isn't kept in a database"),
                    "kept in no database".into(),
                )
                .next(format!("Keep `{entity}` in a PostgreSQL connection")),
            );
            return None;
        }
        Some(EachRead {
            binding: record_binding(&entity),
            entity,
        })
    }

    /// `at:`, `on:` and `zone:`, each one value or, over records, a field
    /// of the record.
    fn calendar(
        &mut self,
        items: &BTreeMap<String, ast::Member>,
        each: Option<&EachRead>,
    ) -> Option<jadpo_std::schedule::Calendar> {
        let at = self.at(items.get("at")?, each);
        let on = match items.get("on") {
            Some(member) => self.on(member, each),
            None => Some(jadpo_std::schedule::On::Every),
        };
        let zone = items.get("zone").and_then(|member| self.zone(member, each));
        Some(jadpo_std::schedule::Calendar {
            at: at?,
            on: on?,
            zone: zone?,
        })
    }

    /// `at:`: `"HH:MM"`, or the record's `LocalTime` field.
    fn at(
        &mut self,
        member: &ast::Member,
        each: Option<&EachRead>,
    ) -> Option<jadpo_std::schedule::At> {
        let value = member.value()?;
        let span = self.span(&value);
        let written = tree::written(value.syntax());
        let reason = "`at:` is a clock time to the minute, such as `\"23:00\"`, read in the schedule's `zone:`; over records it may instead be a `LocalTime` field of the record.";
        if let Some(each) = each
            && let Some(found) = self.record_field(&value, each, &rule::SCHEDULE_AT_INVALID, reason)
        {
            let (path, ty) = found?;
            let local = matches!(
                self.lookup.structure(ty.strip_nullable()),
                Ty::Opaque(name, args) if name == "LocalTime" && args.is_empty()
            );
            if local {
                return Some(jadpo_std::schedule::At::Field(path));
            }
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_AT_INVALID,
                    format!("`at: {written}` isn't a `LocalTime`"),
                )
                .at(span, format!("`{ty}`"))
                .reason(reason)
                .next("Read a `LocalTime` field of the record, or write a time such as `at: \"23:00\"`"),
            );
            return None;
        }
        if let crate::types::Const::Str(text) = crate::types::Const::from_expr(&value)
            && let Some(seconds) = clock_minutes(&text)
        {
            return Some(jadpo_std::schedule::At::Time(seconds));
        }
        self.out.push(
            Diagnostic::new(
                &rule::SCHEDULE_AT_INVALID,
                format!("`at: {written}` isn't a time of day to the minute"),
            )
            .at(span, "not hours and minutes")
            .reason(reason)
            .next("Write a time such as `at: \"23:00\"`"),
        );
        None
    }

    /// `on:`: a list of `Weekday`s, each once, or the record's list or set
    /// of them.
    fn on(
        &mut self,
        member: &ast::Member,
        each: Option<&EachRead>,
    ) -> Option<jadpo_std::schedule::On> {
        use jadpo_std::Weekday;
        let value = member.value()?;
        let span = self.span(&value);
        let written = tree::written(value.syntax());
        let reason = "`on:` lists the days a schedule runs, each a `Weekday` once, read in its `zone:`, and is left out for every day; over records it may instead be a `List<Weekday>` or `Set<Weekday>` field of the record.";
        if let Some(each) = each
            && let Some(found) = self.record_field(&value, each, &rule::SCHEDULE_ON_INVALID, reason)
        {
            let (path, ty) = found?;
            let days = match self.lookup.structure(&ty) {
                Ty::List(inner) | Ty::Set(inner) => {
                    matches!(self.lookup.structure(&inner), Ty::Named(name) if name == Weekday::NAME)
                }
                _ => false,
            };
            if days {
                return Some(jadpo_std::schedule::On::Field(path));
            }
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_ON_INVALID,
                    format!("`on: {written}` isn't a list of `Weekday`s"),
                )
                .at(span, format!("`{ty}`"))
                .reason(reason)
                .next("Read a `Set<Weekday>` field of the record, or list the days"),
            );
            return None;
        }
        let next = "Give each day once, such as `on: [Weekday.monday, Weekday.friday]`";
        let Expr::ListExpr(list) = &value else {
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_ON_INVALID,
                    format!("`on: {written}` isn't a list of days"),
                )
                .at(span, "not a list")
                .reason(reason)
                .next(next),
            );
            return None;
        };
        let mut days = 0u8;
        let mut ok = true;
        for item in list.exprs() {
            let at = self.span(&item);
            let day = match crate::types::Const::from_expr(&item) {
                crate::types::Const::Path(names) => match names.as_slice() {
                    [host, variant] if host == Weekday::NAME => {
                        Weekday::NAMES.iter().position(|name| name == variant)
                    }
                    _ => None,
                },
                _ => None,
            };
            let Some(day) = day else {
                self.out.push(
                    Diagnostic::new(
                        &rule::SCHEDULE_ON_INVALID,
                        format!("`{}` isn't a `Weekday`", tree::written(item.syntax())),
                    )
                    .at(at, "not a day of the week")
                    .reason(reason)
                    .next(next),
                );
                ok = false;
                continue;
            };
            let bit = 1u8 << day;
            if days & bit != 0 {
                self.out.push(
                    Diagnostic::new(
                        &rule::SCHEDULE_ON_INVALID,
                        format!("`Weekday.{}` is given twice in `on:`", Weekday::NAMES[day]),
                    )
                    .at(at, "given again")
                    .reason(reason)
                    .next(next),
                );
                ok = false;
                continue;
            }
            days |= bit;
        }
        if days == 0 && ok {
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_ON_INVALID,
                    "`on:` lists no days".to_string(),
                )
                .at(span, "no days")
                .reason(reason)
                .next("List the days it runs on, or leave `on:` out for every day"),
            );
            return None;
        }
        ok.then_some(if days == jadpo_std::schedule::On::EVERY_DAY {
            jadpo_std::schedule::On::Every
        } else {
            jadpo_std::schedule::On::Days(days)
        })
    }

    /// `zone:`: a `Zone`, or the record's `Zone` field.
    fn zone(
        &mut self,
        member: &ast::Member,
        each: Option<&EachRead>,
    ) -> Option<jadpo_std::schedule::ZoneOf> {
        let value = member.value()?;
        let span = self.span(&value);
        let written = tree::written(value.syntax());
        let reason = "`zone:` is the `Zone` the schedule's `at:` and `on:` are read in, such as `Zone.europe_london`; over records it may instead be a `Zone` field of the record.";
        if let Some(each) = each
            && let Some(found) =
                self.record_field(&value, each, &rule::SCHEDULE_ZONE_INVALID, reason)
        {
            let (path, ty) = found?;
            if matches!(self.lookup.structure(&ty), Ty::Named(name) if name == jadpo_std::ZONE) {
                return Some(jadpo_std::schedule::ZoneOf::Field(path));
            }
            self.out.push(
                Diagnostic::new(
                    &rule::SCHEDULE_ZONE_INVALID,
                    format!("`zone: {written}` isn't a `Zone`"),
                )
                .at(span, format!("`{ty}`"))
                .reason(reason)
                .next(
                    "Read a `Zone` field of the record, or name one such as `Zone.europe_london`",
                ),
            );
            return None;
        }
        let constant = crate::types::Const::from_expr(&value);
        if let crate::types::Const::Path(names) = &constant
            && let [host, variant] = names.as_slice()
            && host == jadpo_std::ZONE
            && jadpo_std::ZONES.iter().any(|(name, _)| name == variant)
        {
            return Some(jadpo_std::schedule::ZoneOf::Zone(variant.clone()));
        }
        // The zone a name means: an IANA name, or a variant misspelt.
        let near = match &constant {
            crate::types::Const::Str(text) => jadpo_std::ZONES
                .iter()
                .find(|(_, iana)| iana.eq_ignore_ascii_case(text))
                .map(|(name, _)| (*name).to_string()),
            crate::types::Const::Path(names) => names
                .last()
                .and_then(|last| nearest(last, jadpo_std::ZONES.iter().map(|(name, _)| *name)))
                .map(str::to_string),
            _ => None,
        };
        let problem = Diagnostic::new(
            &rule::SCHEDULE_ZONE_INVALID,
            format!("`zone: {written}` isn't a `Zone`"),
        )
        .at(span.clone(), "not a `Zone`")
        .reason(reason);
        self.out.push(match near {
            Some(near) => problem
                .next(format!("Use `Zone.{near}` instead"))
                .edit(span, format!("Zone.{near}")),
            None => problem.next("Name a zone such as `Zone.europe_london`"),
        });
        None
    }

    /// `value` read through the record, when it starts with the record's
    /// name: its path and type, or `None` inside once reported. `None`
    /// when it doesn't read the record, for the item to read as one value.
    #[allow(clippy::option_option)]
    fn record_field(
        &mut self,
        value: &Expr,
        each: &EachRead,
        rule: &'static jadpo_diag::Rule,
        reason: &str,
    ) -> Option<Option<(Vec<String>, Ty)>> {
        let (first, rest) = tree::dotted(value)?;
        let root = tree::name_ref_text(&first)?;
        if root != each.binding {
            // A name of its own that isn't the record's: one value for every
            // record only when it names a constant or a variant.
            if rest.is_empty() && self.lookup.declared(&root).is_empty() {
                self.out.push(
                    Diagnostic::new(rule, format!("`{root}` isn't the record"))
                        .at(self.span(&first), "not the record")
                        .reason(format!(
                            "{reason} Over `{}`, the record is `{}`.",
                            each.entity, each.binding
                        ))
                        .next(format!(
                            "Read a field of `{}`, such as `{}.<field>`",
                            each.binding, each.binding
                        )),
                );
                return Some(None);
            }
            return None;
        }
        let whole = self.span(value);
        Some(self.record_path(&rest, &whole, each, rule, reason))
    }

    /// The fields `rest` reads through the record, with the type found.
    fn record_path(
        &mut self,
        rest: &[ast::NameRef],
        whole: &Span,
        each: &EachRead,
        rule: &'static jadpo_diag::Rule,
        reason: &str,
    ) -> Option<(Vec<String>, Ty)> {
        let mut ty = Ty::Named(each.entity.clone());
        let mut path = Vec::new();
        for name in rest {
            let field = tree::name_ref_text(name)?;
            let host = match self.lookup.structure(&ty) {
                Ty::Named(host) if matches!(self.lookup.def(&host), Some(Def::Fields { .. })) => {
                    host
                }
                other => {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_FIELD_ON_NON_RECORD,
                            format!("`{other}` has no fields"),
                        )
                        .at(self.span(name), "no fields")
                        .reason("Only objects have fields to read.")
                        .next("Read the value itself"),
                    );
                    return None;
                }
            };
            let Some(def) = self
                .lookup
                .field(&host, std::slice::from_ref(&field))
                .cloned()
            else {
                let fields: Vec<String> = self
                    .lookup
                    .fields(&host)
                    .unwrap_or_default()
                    .iter()
                    .map(|f| format!("`{}`", f.name))
                    .collect();
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_UNKNOWN_FIELD,
                        format!("`{host}` has no field `{field}`"),
                    )
                    .at(self.span(name), "not declared")
                    .reason(format!(
                        "`{host}`'s fields are {}.",
                        crate::and_list(&fields)
                    ))
                    .next(format!("Name a field of `{host}`")),
                );
                return None;
            };
            ty = self.lookup.field_type(&host, std::slice::from_ref(&field));
            if def.optional && def.default.is_none() {
                ty = ty.nullable();
            }
            path.push(field);
        }
        if path.is_empty() {
            self.out.push(
                Diagnostic::new(rule, format!("`{}` is the whole record", each.binding))
                    .at(whole.clone(), "the record")
                    .reason(reason.to_string())
                    .next(format!("Read a field of `{}`", each.binding)),
            );
            return None;
        }
        Some((path, ty))
    }

    /// `run:`: a call of an action in the schedule's own domain, by name,
    /// with the problems found on the way.
    fn callee(&mut self, member: &ast::Member) -> Option<(ast::CallExpr, Expr, String)> {
        let value = member.value();
        let Some(Expr::CallExpr(call)) = value.clone() else {
            let span = value
                .as_ref()
                .map_or_else(|| self.span(member), |v| self.span(v));
            let written = value
                .as_ref()
                .map(|v| tree::written(v.syntax()))
                .unwrap_or_default();
            self.out.push(run_invalid(
                span,
                format!("`run: {written}` isn't a call"),
                "not a call",
            ));
            return None;
        };
        let mut problems = Vec::new();
        self.names.callee(&call, false, &mut problems);
        if !problems.is_empty() {
            self.out.extend(problems);
            return None;
        }
        let callee = call.expr()?;
        let name = match &callee {
            Expr::NameRef(name) => tree::name_ref_text(name)?,
            Expr::FieldExpr(_) => {
                let (_, rest) = tree::dotted(&callee)?;
                tree::name_ref_text(rest.last()?)?
            }
            _ => return None,
        };
        let symbol = self.lookup.declared(&name).first()?.clone();
        let same_domain = symbol.ownership.domain().map(str::to_string) == self.domain;
        if symbol.kind != ItemKind::Action || !same_domain {
            let what = if symbol.kind == ItemKind::Action {
                format!(
                    "an action of domain `{}`",
                    symbol.ownership.domain().unwrap_or("the root")
                )
            } else {
                symbol.kind.with_a().to_string()
            };
            self.out.push(
                run_invalid(self.span(&callee), format!("`{name}` is {what}"), &what).next(
                    format!(
                        "Run an action of this domain, calling `{name}` from it if it is another domain's public action"
                    ),
                ),
            );
            return None;
        }
        Some((call, callee, name))
    }

    /// `run:`: a call of an action in the schedule's own domain, which
    /// takes nothing.
    fn run(&mut self, member: &ast::Member) -> Option<Key> {
        let (call, callee, name) = self.callee(member)?;
        let written = call.arg_list().iter().flat_map(|list| list.args()).count();
        if written > 0 {
            let span = call
                .arg_list()
                .map_or_else(|| self.span(&callee), |list| self.span(&list));
            self.out.push(
                run_invalid(
                    span,
                    format!("A schedule passes nothing to `{name}`"),
                    "arguments given",
                )
                .next(format!(
                    "Write `run: {name}()`, and let `{name}` read `clock.now` and its queries for what it needs"
                )),
            );
            return None;
        }
        let sig = self.lookup.signature(&name)?.clone();
        if !sig.params.is_empty() {
            self.out.push(
                run_invalid(
                    self.span(&callee),
                    format!("`{name}` takes parameters, which a schedule has nothing to pass"),
                    "takes parameters",
                )
                .next(format!(
                    "Run an action that takes nothing, working out what `{name}` needs inside it"
                )),
            );
            return None;
        }
        crate::graph::declaration_key(self.lookup, &name)
    }

    /// `run:` over records: a call of an action in the schedule's own
    /// domain, passed the record or fields read through it, each a path.
    fn run_each(
        &mut self,
        member: &ast::Member,
        each: &EachRead,
    ) -> Option<(Key, Vec<Vec<String>>)> {
        let (call, callee, name) = self.callee(member)?;
        let sig = self.lookup.signature(&name)?.clone();
        let reason = format!(
            "Over records, `run:` calls one action of the schedule's own domain, passing `{}` or fields read through it; the action reads `clock.now` and its queries for anything else.",
            each.binding
        );
        let mut args = Vec::new();
        let mut typed = Vec::new();
        for arg in call.arg_list().iter().flat_map(|list| list.args()) {
            let Some(expr) = arg.expr() else { continue };
            let read = tree::dotted(&expr).and_then(|(first, rest)| {
                (tree::name_ref_text(&first)? == each.binding).then_some(rest)
            });
            let (Some(rest), None) = (read, arg.name()) else {
                self.out.push(
                    run_invalid(
                        self.span(&expr),
                        format!(
                            "A schedule over records passes `{}`, not `{}`",
                            each.binding,
                            tree::written(expr.syntax())
                        ),
                        "not the record",
                    )
                    .reason(reason.clone())
                    .next(format!(
                        "Pass `{}` or a field of it, and move the rest into `{name}`",
                        each.binding
                    )),
                );
                return None;
            };
            let (path, ty) = if rest.is_empty() {
                (Vec::new(), Ty::Named(each.entity.clone()))
            } else {
                let whole = self.span(&expr);
                self.record_path(&rest, &whole, each, &rule::SCHEDULE_RUN_INVALID, &reason)?
            };
            args.push(path);
            typed.push((expr, ty));
        }
        if typed.len() != sig.params.len() {
            let span = call
                .arg_list()
                .map_or_else(|| self.span(&callee), |list| self.span(&list));
            let expected = sig.params.len();
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!(
                        "`{name}` takes {expected} {}, not {}",
                        if expected == 1 {
                            "argument"
                        } else {
                            "arguments"
                        },
                        typed.len()
                    ),
                )
                .at(span, format!("{} given", typed.len()))
                .reason(format!(
                    "`{name}` is declared with ({}).",
                    sig.params
                        .iter()
                        .map(|(param, ty)| format!("{param}: {ty}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .next(format!(
                    "Pass {expected} {}",
                    if expected == 1 { "value" } else { "values" }
                )),
            );
            return None;
        }
        let mut ok = true;
        for ((expr, actual), (param, expected)) in typed.iter().zip(&sig.params) {
            if !self.lookup.assignable(actual, expected) {
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_MISMATCH,
                        format!("`{param}` takes `{expected}`, not `{actual}`"),
                    )
                    .at(self.span(expr), format!("`{actual}`"))
                    .reason(format!(
                        "`{name}`'s parameter `{param}` is `{expected}`; a schedule over records passes the record or its fields as they are."
                    ))
                    .next(format!("Pass a value of type `{expected}`")),
                );
                ok = false;
            }
        }
        if !ok {
            return None;
        }
        let key = crate::graph::declaration_key(self.lookup, &name)?;
        Some((key, args))
    }
}

/// `"HH:MM"`, a clock time to the minute, in seconds after midnight.
fn clock_minutes(text: &str) -> Option<u32> {
    let (hours, minutes) = text.split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let hours: u32 = hours.parse().ok().filter(|h| *h < 24)?;
    let minutes: u32 = minutes.parse().ok().filter(|m| *m < 60)?;
    Some(hours * 3600 + minutes * 60)
}

/// `timer` as many: `timers`.
fn plural_of(word: &str) -> String {
    if word.ends_with('s') {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

/// The tenant each run of a schedule over `entity`'s records is limited
/// to (area 12, "Background work and tenants"): the record's tenant,
/// through its tenancy reference, or its own `id` on the tenant itself;
/// none for a record every tenant shares.
fn record_tenant(db: &dyn Db, project: Project, entity: &str) -> crate::events::Tenant {
    if crate::policy::root_policy(db, project).tenant.is_none() {
        return crate::events::Tenant::Untenanted;
    }
    match crate::policy::entity_policy(
        db,
        project,
        crate::lookups::Name::new(db, entity.to_string()),
    )
    .as_ref()
    .and_then(|policy| policy.tenancy.as_ref().map(|tenancy| tenancy.via.clone()))
    {
        Some(via) => crate::events::Tenant::Field(via),
        None => crate::events::Tenant::None,
    }
}

/// `schedule.run_invalid`, with the shared reason and a default next step.
fn run_invalid(span: Span, message: String, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::SCHEDULE_RUN_INVALID, message)
        .at(span, label.to_string())
        .reason("`run:` calls one action of the schedule's own domain with no arguments; the action reads `clock.now`, fixed for the run, and queries for anything else, so all the logic lives in the action.")
        .next("Write `run: <action>()`")
}
