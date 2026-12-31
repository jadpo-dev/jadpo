//! `jadpo check`: checks the project, found by walking up to `app.jadpo`,
//! or the file or folder named, and prints every problem then one summary
//! line. Outside a project, the files named are checked as loose files: one
//! implicit domain with the layout rules off (area 1). In a project it also
//! writes the derived files in `build/` ([`crate::derived`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use jadpo_check::acceptances::first::Notice;
use jadpo_check::deployables::PerInstance;
use jadpo_db::Layout;
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_term::{Block, DecisionRow, Fact, Json, Outcome, Screen};

use crate::derived;
use crate::fmt::project_not_found;
use crate::run::{Call, Reply};

/// Elapsed time joins the summary only when someone would notice it.
pub(crate) const SHOW_TIME_FROM: Duration = Duration::from_millis(100);

pub fn check(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let target = match call.arguments.first() {
        Some(argument) => {
            let path = cwd.join(argument);
            if !path.exists() {
                return Reply::failed(
                    Diagnostic::new(
                        &rule::CLI_CHECK_ARGUMENTS,
                        format!("`{argument}` doesn't exist"),
                    )
                    .reason("There is no file or folder at this path.")
                    .next("Give the path of a project, a `.jadpo` file or a folder"),
                );
            }
            if path.is_file() && path.extension().and_then(|e| e.to_str()) != Some("jadpo") {
                return Reply::failed(
                    Diagnostic::new(
                        &rule::CLI_CHECK_ARGUMENTS,
                        format!("`{argument}` isn't a Jadpo file"),
                    )
                    .reason("`jadpo check` reads files whose names end in `.jadpo`.")
                    .next("Give a `.jadpo` file, or a folder to check every one in it"),
                );
            }
            path
        }
        None => match jadpo_db::find_root(&cwd) {
            Some(root) => root,
            None => return project_not_found("check"),
        },
    };
    let started = Instant::now();
    let mut checked = match checked_before(call, &target, JudgedOn::Today) {
        Ok(checked) => checked,
        Err(reply) => return *reply,
    };
    // Outside CI, what only a command would write from the source is
    // written here, and the project checked again: an out-of-date record
    // or migration costs no run of its own (area 18, "How `jadpo check`
    // keeps records up to date"). CI holds the commit to them as it is.
    if !crate::run::in_ci(&call.environment) {
        let mut updated: Vec<(String, &'static str)> = Vec::new();
        for _ in 0..2 {
            let written = match kept_up_to_date(&checked) {
                Ok(written) => written,
                Err(reply) => return *reply,
            };
            if written.is_empty() {
                break;
            }
            updated.extend(written);
            checked = match checked_before(call, &target, JudgedOn::Today) {
                Ok(checked) => checked,
                Err(reply) => return *reply,
            };
        }
        checked.updated = updated;
        migration_waits(&mut checked);
    }
    across_apps(&mut checked);
    reported(
        &cwd,
        checked,
        started.elapsed(),
        "check failed",
        call.flag("--full"),
    )
}

/// What `jadpo check` says of the other Jadpo apps beside a project (area
/// 11, "When the other app changes"; chunk K10): each package it made from
/// another app's folder that is out of date, as an alert, and each call
/// another app in its repository makes that a change to its API breaks,
/// once nothing but an acceptance stands in the project's own way, since
/// its API is read from code that checks.
fn across_apps(checked: &mut Checked) {
    let loaded = &checked.loaded;
    if loaded.project.layout(&loaded.db) != Layout::Project || !loaded.unreadable.is_empty() {
        return;
    }
    checked.out_of_date = crate::app_changes::out_of_date(&loaded.root);
    let clean = checked
        .diagnostics
        .iter()
        .all(|d| d.rule.id.starts_with("acceptance."));
    // The TypeScript clients made from this app (area 7, "A TypeScript
    // client"): one edited by hand at once, one behind once the app checks.
    let (edited, stale) = crate::client_ts::in_repository(loaded, clean);
    checked.diagnostics.extend(edited);
    checked
        .out_of_date
        .extend(stale.into_iter().map(crate::app_changes::OutOfDate::client));
    if !clean {
        return;
    }
    for broken in crate::app_changes::broken_elsewhere(loaded) {
        checked.elsewhere.push(broken.source);
        checked.diagnostics.push(broken.diagnostic);
    }
}

/// What `jadpo check` writes itself of `checked`'s project, each path
/// with what was done to it: the next migration when one is out of date
/// and needs no decision, then each record view out of date, missing or
/// under its old name. Nothing for loose files.
fn kept_up_to_date(checked: &Checked) -> Result<Vec<(String, &'static str)>, Box<Reply>> {
    let loaded = &checked.loaded;
    if loaded.project.layout(&loaded.db) != Layout::Project {
        return Ok(Vec::new());
    }
    let out_of_date = |id: &str| checked.diagnostics.iter().any(|d| d.rule.id == id);
    let mut written = Vec::new();
    if out_of_date(rule::MIGRATION_OUT_OF_DATE.id)
        && let Some(folder) = crate::migrate::written_by_check(loaded, &checked.diagnostics)
    {
        written.push((folder, "written"));
    }
    if out_of_date(rule::RECORD_OUT_OF_DATE.id) {
        written.extend(
            crate::records::kept_by_check(loaded)
                .map_err(|problem| Box::new(Reply::failed(*problem)))?,
        );
    }
    Ok(written)
}

/// A migration out of date beside another error, outside CI: `jadpo
/// check` writes none while the error stands and `jadpo migrate new` stops
/// on it. One the next check writes itself is left unsaid (chunk 10.9a);
/// one that needs a decision says to fix the rest first, then names the
/// command (chunk 10.4c).
fn migration_waits(checked: &mut Checked) {
    if checked
        .diagnostics
        .iter()
        .all(crate::migrate::leaves_migration)
    {
        return;
    }
    let written = crate::migrate::written_once_fixed(&checked.loaded, &checked.diagnostics);
    // One `jadpo check` writes itself once the rest is fixed is nothing an
    // agent can act on, so it isn't said at all (chunk 10.9a: agents met
    // it in 33 of 35 failing calls in one run, each beside other errors,
    // and spent turns on it). One that needs a decision stays.
    if written {
        checked
            .diagnostics
            .retain(|d| d.rule.id != rule::MIGRATION_OUT_OF_DATE.id);
        return;
    }
    for diagnostic in checked
        .diagnostics
        .iter_mut()
        .filter(|d| d.rule.id == rule::MIGRATION_OUT_OF_DATE.id)
    {
        let Some(next) = diagnostic.next.as_mut() else {
            continue;
        };
        if let Some(command) = next.text.strip_prefix("Run ") {
            next.text = format!("Fix the other errors first, then run {command}");
        }
    }
}

/// The date a rule triggered by time passing is judged at (area 1, "Rules
/// triggered by time passing").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JudgedOn {
    /// Today: what `jadpo check` judges at, so CI fails a new change.
    Today,
    /// The commit's date: what `jadpo build` judges at, so rebuilding a
    /// merged revision is never blocked by a date passing.
    Commit,
}

/// The day `on` names for the project at `root`, in days since
/// 1970-01-01, in UTC: `SOURCE_DATE_EPOCH` when it is set, as everything a
/// build stamps; else today, or for [`JudgedOn::Commit`] the time of the
/// commit checked out, when there is one.
pub(crate) fn judged_day(call: &Call, root: &std::path::Path, on: JudgedOn) -> i32 {
    let seconds = call
        .environment
        .var("SOURCE_DATE_EPOCH")
        .and_then(|epoch| epoch.trim().parse::<i64>().ok())
        .or_else(|| match on {
            JudgedOn::Commit => crate::build::commit_seconds(root),
            JudgedOn::Today => None,
        })
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
        });
    i32::try_from(seconds.div_euclid(86_400)).unwrap_or(0)
}

/// [`checked`], with the before side read from git first, so acceptances
/// are judged (area 18, chunk A8), and the date rules triggered by time
/// passing are judged at, `on`: what `jadpo check` and `jadpo build` run.
/// `--before` names the branch or commit to compare with.
pub(crate) fn checked_before(
    call: &Call,
    target: &std::path::Path,
    on: JudgedOn,
) -> Result<Checked, Box<Reply>> {
    checked_before_as(call, target, on, &rule::CLI_CHECK_ARGUMENTS)
}

/// [`checked_before`], refusing a `--before` git doesn't know with the
/// arguments rule of the command that runs it, `arguments`.
pub(crate) fn checked_before_as(
    call: &Call,
    target: &std::path::Path,
    on: JudgedOn,
    arguments: &'static jadpo_diag::Rule,
) -> Result<Checked, Box<Reply>> {
    let with = call
        .values
        .iter()
        .find(|(flag, _)| *flag == "--before")
        .map(|(_, value)| value.as_str());
    checked_with(call, target, |loaded| {
        let day = judged_day(call, &loaded.root, on);
        loaded.set_judged_on(Some(day));
        if loaded.project.layout(&loaded.db) != Layout::Project {
            return Ok(());
        }
        let has_acceptances = loaded
            .project
            .files(&loaded.db)
            .iter()
            .any(|file| jadpo_check::acceptances::files::is_acceptance(file.path(&loaded.db)))
            || jadpo_check::acceptances::data::removes_data(&loaded.db, loaded.project);
        match crate::before::read(&loaded.root, with, has_acceptances) {
            Ok(before) => {
                loaded.set_before(before);
                Ok(())
            }
            Err(crate::before::UnknownRef(reference)) => Err(Box::new(Reply::failed(
                Diagnostic::new(
                    arguments,
                    format!("`{reference}` isn't a branch or commit"),
                )
                .reason("`--before` names the branch or commit the change is compared with, and git knows none by this name.")
                .next("Name a branch or commit git knows, such as `--before main`"),
            ))),
        }
    })
}

/// Gives `loaded` the before side `jadpo check` compares it with, read
/// from git at the default branch's merge base, so the acceptances a
/// change needs are judged: what `jadpo fix` checks a swap against
/// (chunk Q7). Without one, nothing is judged, as for `jadpo check`.
pub(crate) fn judge_acceptances(call: &Call, loaded: &mut jadpo_db::Loaded) {
    if loaded.project.layout(&loaded.db) != Layout::Project {
        return;
    }
    let day = judged_day(call, &loaded.root, JudgedOn::Today);
    loaded.set_judged_on(Some(day));
    let has_acceptances = loaded
        .project
        .files(&loaded.db)
        .iter()
        .any(|file| jadpo_check::acceptances::files::is_acceptance(file.path(&loaded.db)))
        || jadpo_check::acceptances::data::removes_data(&loaded.db, loaded.project);
    if let Ok(before) = crate::before::read(&loaded.root, None, has_acceptances) {
        loaded.set_before(before);
    }
}

/// What `jadpo check` shows of `checked`, run from `cwd` in `elapsed`:
/// each diagnostic, then the summary, whose headline is `failed` when
/// there are errors.
pub(crate) fn reported(
    cwd: &std::path::Path,
    checked: Checked,
    elapsed: Duration,
    failed: &str,
    full: bool,
) -> Reply {
    let Checked {
        loaded,
        mut diagnostics,
        written,
        publishers,
        updated,
        out_of_date,
        elsewhere,
    } = checked;
    let db = &loaded.db;
    let layout = loaded.project.layout(db);
    let files = loaded.project.files(db);
    let mut sources: BTreeMap<String, String> = jadpo_db::source_texts(db, loaded.project);
    sources.extend(elsewhere);
    // A linked package's problems are shown in its checkout, where they
    // are fixed.
    if !loaded.links.is_empty() {
        jadpo_db::show_in_checkouts(&loaded.links, &mut diagnostics, &mut sources);
    }
    if !full {
        jadpo_diag::shorten_repeats(&mut diagnostics);
    }
    let paths: Vec<&String> = files
        .iter()
        .map(|file| file.path(db))
        .filter(|path| !jadpo_db::is_builtin(path))
        .collect();
    let root = jadpo_db::shown_root(cwd, &loaded.root);
    // The scoped review and the unconfirmed calls (chunk 7.2e2), for a
    // project only.
    let reviews: &[jadpo_check::review::ProviderReview] = if layout == Layout::Project {
        jadpo_check::review::review(db, loaded.project)
    } else {
        &[]
    };
    // Each cap on calls a deployable built for Workers counts per instance
    // (area 11's notes, "Decisions", 2026-10-21; chunk 8.1o2).
    let per_instance = if layout == Layout::Project && diagnostics.is_empty() {
        jadpo_check::deployables::per_instance(db, loaded.project)
    } else {
        Vec::new()
    };
    // What the change was compared with (area 18, chunk A8): said only
    // when there was nothing to compare with, in one line.
    let before = match (layout, loaded.project.before(db)) {
        (Layout::Project, jadpo_db::Before::At(side)) => Some(Json::object([(
            "compared_with",
            side.described.as_str().into(),
        )])),
        (Layout::Project, jadpo_db::Before::Nothing(reason)) => {
            Some(Json::object([("not_judged", reason.as_str().into())]))
        }
        _ => None,
    };
    // What a first record holds that a person decides (area 18, chunk A15).
    let notice_list = jadpo_check::acceptances::first::notice_list(db, loaded.project);
    let not_judged = match loaded.project.before(db) {
        jadpo_db::Before::Nothing(reason) if layout == Layout::Project => {
            Some(format!("none, so acceptances aren't judged: {reason}"))
        }
        jadpo_db::Before::At(side) if layout == Layout::Project => {
            let introduced = jadpo_check::acceptances::introduced(db, loaded.project);
            (!introduced.is_empty()).then(|| {
                let names: Vec<String> =
                    introduced.iter().map(|path| format!("`{path}`")).collect();
                format!(
                    "{} {} new since {}, so the changes in {} aren't judged",
                    names.join(" and "),
                    if names.len() == 1 { "is" } else { "are" },
                    side.described,
                    if names.len() == 1 { "it" } else { "them" },
                )
            })
        }
        _ => None,
    };
    report(
        diagnostics,
        sources,
        root,
        &paths,
        loaded.unreadable.len(),
        (
            layout,
            written,
            reviews,
            &per_instance,
            notice_list,
            &publishers,
            &updated,
            &out_of_date,
        ),
        (elapsed, failed, before, not_judged, full),
    )
}

/// Each installed package whose own code holds a finding a newer Jadpo
/// makes of the publishing bar (area 11, "How the package format is read"): an alert
/// about the package, before the summary, never an error of the app's.
pub(crate) fn publisher_alerts(publishers: &[Publishers]) -> Option<Block> {
    (!publishers.is_empty()).then(|| {
        Block::Alerts(
            publishers
                .iter()
                .map(|(package, found)| publisher_alert(package, found))
                .collect(),
        )
    })
}

/// An installed package's name and the findings left to its publisher.
pub(crate) type Publishers = (String, Vec<Diagnostic>);

/// One package's alert: its findings' rules, for its publisher.
pub(crate) fn publisher_alert(package: &str, found: &[Diagnostic]) -> String {
    let mut rules: Vec<String> = found.iter().map(|d| format!("`{}`", d.rule.id)).collect();
    rules.dedup();
    rules.sort();
    rules.dedup();
    format!(
        "`{package}` has {} for its publisher, not this app: {}",
        count(found.len(), "finding", "findings"),
        rules.join(", ")
    )
}

/// `publishers` as `--json` gives them.
pub(crate) fn publishers_json(publishers: &[Publishers]) -> Json {
    Json::array(publishers.iter().map(|(package, found)| {
        Json::object([
            ("package", package.as_str().into()),
            (
                "findings",
                Json::array(found.iter().map(|d| {
                    Json::object([
                        ("rule", d.rule.id.into()),
                        ("message", d.message.as_str().into()),
                        (
                            "file",
                            d.primary
                                .as_ref()
                                .map_or(Json::Null, |label| label.span.path.as_str().into()),
                        ),
                    ])
                })),
            ),
        ])
    }))
}

/// What a person reads of `notice_list`: each thing nothing compared, then that
/// it is theirs to decide. `jadpo check` shows them once it passes, and the
/// approval report leads with them.
///
/// `for_person` is the approval report, whose reader is the person who
/// decides: a decision marked `(human)`. `jadpo check` is read by whoever
/// is building, usually an agent, which carries on and tells its user, so
/// it is a notice marked `(agent)` and nothing in it says to stop.
pub(crate) fn notice_blocks(notice_list: &[Notice], for_person: bool) -> Vec<Block> {
    let (one, heading) = match notice_list.len() {
        0 => return Vec::new(),
        1 => (true, "1 decision about the app as it stands".to_string()),
        n => (false, format!("{n} decisions about the app as it stands")),
    };
    vec![
        Block::Decisions {
            heading,
            rows: notice_list
                .iter()
                .map(|notice| DecisionRow {
                    decided: false,
                    // The acceptance that allows it is named where the person
                    // reads it, so they know what to ask for.
                    text: if notice.refused_next() {
                        format!(
                            "{}. An acceptance listing `{}: {}` allows it",
                            notice.said, notice.subject, notice.kind
                        )
                    } else {
                        notice.said.clone()
                    },
                    state: if notice.refused_next() {
                        "refused from the next change".to_string()
                    } else {
                        "as it stands".to_string()
                    },
                    path: vec![notice.place()],
                })
                .collect(),
        },
        if for_person {
            Block::Decision {
                subject: if one {
                    "no commit holds this to compare it with, so a person reads it before it goes in".to_string()
                } else {
                    "no commit holds these to compare them with, so a person reads them before they go in".to_string()
                },
                location: None,
                next: format!(
                    "A person decides whether the app means {it}. This passes either way, and {subject} compared as usual once a commit holds {it}.",
                    it = if one { "it" } else { "them" },
                    subject = if one { "it is" } else { "they are" },
                ),
            }
        } else {
            Block::Notice {
                subject: if one {
                    "this is the app as it stands, with no commit to compare it with, so a person reads it before it goes in".to_string()
                } else {
                    "these are the app as it stands, with no commit to compare them with, so a person reads them before they go in"
                        .to_string()
                },
                next: format!(
                    "Carry on: this passes, it describes the app rather than a change you made, and nothing here is yours to decide or to stop for. When you hand over, tell your user what {said}, so they decide whether the app means {it}. {subject} compared as usual once a commit holds {it}.",
                    said = if one { "it said" } else { "each said" },
                    it = if one { "it" } else { "them" },
                    subject = if one { "It is" } else { "They are" },
                ),
            }
        },
    ]
}

/// `notice_list` as `--json` gives it.
fn notice_list_json(notice_list: &[Notice]) -> Json {
    Json::array(notice_list.iter().map(|notice| {
        Json::object([
            ("subject", notice.subject.as_str().into()),
            ("kind", notice.kind.as_str().into()),
            ("said", notice.said.as_str().into()),
            ("decides", "agent".into()),
            ("file", notice.path.as_str().into()),
            ("line", notice.line.map_or(Json::Null, Json::Int)),
        ])
    }))
}

/// What `jadpo check` says once it passes of each `max_concurrent:` a
/// deployable built for Workers reaches: Workers runs as many instances as
/// traffic needs, and each counts the cap on its own.
fn per_instance_block(caps: &[PerInstance]) -> Block {
    let mut lines = vec![
        "Workers runs as many instances as traffic needs, and each counts".to_string(),
        "`max_concurrent:` on its own; only the provider's rate limit caps the total.".to_string(),
    ];
    let width = caps
        .iter()
        .map(|cap| cap.connection.len())
        .max()
        .unwrap_or(0);
    for PerInstance {
        connection,
        cap,
        deployable,
    } in caps
    {
        lines.push(format!(
            "  {connection:width$}  {cap} at once in each instance of `{deployable}`"
        ));
    }
    Block::Section {
        heading: "On Workers".to_string(),
        lines,
    }
}

/// A project, or the files and folders named, checked as `jadpo check`
/// checks them, with the derived files written for a project.
pub(crate) struct Checked {
    pub loaded: jadpo_db::Loaded,
    pub diagnostics: Vec<Diagnostic>,
    /// The derived files written, by path from the project's root.
    pub written: Vec<String>,
    /// Each installed package's findings left to its publisher
    /// ([`jadpo_check::Checked::publishers`]).
    pub publishers: Vec<Publishers>,
    /// The records and migration `jadpo check` wrote itself, each with
    /// what was done to it.
    pub updated: Vec<(String, &'static str)>,
    /// Each package made from another app's folder that is out of date
    /// (chunk K10).
    pub out_of_date: Vec<crate::app_changes::OutOfDate>,
    /// The other apps' files a diagnostic points into, by the path it
    /// names, for their code frames.
    pub elsewhere: Vec<(String, String)>,
}

/// Checks `target` as `jadpo check` does, once `prepare` has set what it
/// needs, and writes a project's derived files in `build/`: what `jadpo
/// build` starts from too.
fn checked_with(
    call: &Call,
    target: &std::path::Path,
    prepare: impl FnOnce(&mut jadpo_db::Loaded) -> Result<(), Box<Reply>>,
) -> Result<Checked, Box<Reply>> {
    let mut loaded = jadpo_db::load(target);
    prepare(&mut loaded)?;
    let cache = crate::package_cache::apply(&call.environment, &mut loaded);
    let db = &loaded.db;
    let mut diagnostics: Vec<Diagnostic> = loaded
        .unreadable
        .iter()
        .map(|file| {
            Diagnostic::new(
                &rule::TOOLCHAIN_SOURCE_READ_FAILED,
                format!("`{}` couldn't be read", file.path),
            )
            .at(Span::new(&file.path, 0, 0), "")
            .reason(format!("Reading it failed: {}.", file.error))
            .next("Check it can be read, then run `jadpo check` again")
        })
        .collect();
    let jadpo_check::Checked {
        problems: mut checked,
        publishers,
    } = jadpo_check::checked(db, loaded.project);
    if let Some(cache) = &cache
        && loaded.unreadable.is_empty()
    {
        // A package file with a finding for its publisher is checked
        // again each time, so its alert keeps being shown.
        let mut held = checked.clone();
        held.extend(
            publishers
                .iter()
                .flat_map(|(_, found)| found.iter().cloned()),
        );
        cache.record(&loaded, &held);
    }
    if crate::run::in_ci(&call.environment) {
        checked.extend(jadpo_check::packages::links_refused(db, loaded.project));
    }
    if diagnostics.is_empty() {
        diagnostics = checked;
    } else {
        // Without every file, the other checks would report knock-on errors.
        diagnostics.extend(
            checked
                .into_iter()
                .filter(|diagnostic| diagnostic.rule.id.starts_with("syntax.")),
        );
    }
    let layout = loaded.project.layout(db);
    let mut written = Vec::new();
    if layout == Layout::Project && loaded.unreadable.is_empty() {
        let errors = diagnostics.len();
        let graph = jadpo_check::graph::graph(db, loaded.project);
        let openapi = derived::openapi(db, loaded.project);
        let permissions = jadpo_check::policy::policy_clean(db, loaded.project)
            .then(|| jadpo_check::policy::report::report(db, loaded.project));
        let mut surfaces = derived::surfaces(db, loaded.project);
        surfaces.extend(derived::network(db, loaded.project));
        surfaces.extend(derived::providers(db, loaded.project));
        // Only a project with no errors: where a body doesn't check, the
        // walk can't say what it sends.
        // What a store on D1 can't run shows only in the plan's
        // statements (chunk Q20b).
        if errors == 0 {
            diagnostics.extend(crate::sql::sqlite_unsupported(db, loaded.project, graph));
        }
        let errors = diagnostics.len();
        if errors == 0 {
            surfaces.extend(derived::personal_data(db, loaded.project));
            let plan = jadpo_plan::Plan::build(db, loaded.project);
            surfaces.extend(derived::database_and_queries(
                db,
                loaded.project,
                graph,
                &plan,
            ));
        } else {
            derived::remove_personal_data(&loaded.root);
            derived::remove_database_and_queries(&loaded.root);
        }
        surfaces.extend(derived::views(graph));
        surfaces.push(derived::diagnostics(db, loaded.project, &diagnostics));
        let monitoring = derived::monitoring(db, loaded.project);
        if let Some(rules) = &monitoring {
            derived::remove_stale_monitoring(&loaded.root, rules);
            surfaces.extend(rules.iter().cloned());
        }
        let stamp = derived::stamp(db, loaded.project, &loaded.root, errors);
        match derived::write(
            &loaded.root,
            graph,
            &stamp,
            &openapi,
            permissions.as_ref(),
            &surfaces,
        ) {
            Ok(paths) => written = paths,
            Err(problem) => diagnostics.push(*problem),
        }
    }
    Ok(Checked {
        loaded,
        diagnostics,
        written,
        publishers,
        updated: Vec::new(),
        out_of_date: Vec::new(),
        elsewhere: Vec::new(),
    })
}

/// What `jadpo check` shows beside the diagnostics: the layout, the
/// derived files written, the scoped review, the caps counted per
/// instance, the first record's notices and the publishers' alerts.
type Shown<'a> = (
    Layout,
    Vec<String>,
    &'a [jadpo_check::review::ProviderReview],
    &'a [PerInstance],
    &'a [Notice],
    &'a [Publishers],
    &'a [(String, &'static str)],
    &'a [crate::app_changes::OutOfDate],
);

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The one hint naming `jadpo fix` (chunk 10.9a), when some errors have an
/// automatic fix: never counting one that needs a person. Last on the
/// screen, and saying what it saves, how many of the errors listed it
/// clears and that it checks again, so an agent reading the last lines
/// runs it before editing by hand (chunk 10.9e).
fn fix_hint(automatic: usize, errors: usize) -> Block {
    let which = if automatic == errors {
        if errors == 1 {
            "this error".to_string()
        } else {
            format!("all {errors} errors")
        }
    } else {
        format!("{automatic} of these {errors} errors")
    };
    Block::hint(
        "jadpo fix",
        format!("fixes {which} for you, then checks again"),
    )
}

/// Every error only a person can clear, in one place, so the agent asks
/// once (chunk 10.9a): the questions and the acceptance entries their
/// agreement writes.
fn sign_off_block(diagnostics: &[Diagnostic]) -> Option<Block> {
    let signed: Vec<&jadpo_diag::SignOff> = diagnostics
        .iter()
        .filter_map(|d| d.sign_off.as_ref())
        .collect();
    if signed.is_empty() {
        return None;
    }
    let mut entries: Vec<String> = Vec::new();
    for entry in signed.iter().flat_map(|s| s.entries.iter()) {
        if !entries.contains(entry) {
            entries.push(entry.clone());
        }
    }
    Some(Block::SignOff {
        subject: format!(
            "{} only your user can clear",
            count(signed.len(), "error", "errors")
        ),
        asks: signed.iter().map(|s| s.question.clone()).collect(),
        entries,
        next: if signed.len() == 1 {
            "Stop and ask this, saying what it allows and for whom; a general go-ahead isn't agreement. If they agree, `jadpo acceptance new <purpose>` writes the entry once the rest checks, or write it in a file in `acceptances/`, with their own words as its `///` reason".to_string()
        } else {
            "Stop and ask these in one message, saying what each allows and for whom; a general go-ahead isn't agreement. For what they agree to, `jadpo acceptance new <purpose>` writes the entries once the rest checks, or write them in a file in `acceptances/`, with their own words as its `///` reason".to_string()
        },
    })
}

fn sign_off_json(diagnostics: &[Diagnostic]) -> Json {
    Json::array(diagnostics.iter().filter_map(|d| {
        let sign_off = d.sign_off.as_ref()?;
        Some(Json::object([
            ("rule", Json::from(d.rule.id)),
            ("question", Json::from(sign_off.question.as_str())),
            (
                "entries",
                Json::array(sign_off.entries.iter().map(String::as_str)),
            ),
        ]))
    }))
}

fn report(
    diagnostics: Vec<Diagnostic>,
    sources: BTreeMap<String, String>,
    root: Option<String>,
    paths: &[&String],
    unreadable: usize,
    (layout, written, reviews, per_instance, notice_list, publishers, updated, out_of_date): Shown<
        '_,
    >,
    (elapsed, failed, before, not_judged, full): (
        Duration,
        &str,
        Option<Json>,
        Option<String>,
        bool,
    ),
) -> Reply {
    let errors = diagnostics.len();
    // With errors the agent's work comes first: a person is asked once it
    // passes.
    let notice_list = if errors == 0 { notice_list } else { &[] };
    let mut facts = Vec::new();
    if errors > 0 {
        facts.push(Fact::problem(count(errors, "error", "errors")));
    } else {
        // What is left to review and confirm is the agent's work, not a
        // problem: shown only once the check passes.
        facts.extend(crate::provider_review::facts(reviews));
    }
    let total = paths.len() + unreadable;
    let mut files = count(total, "file", "files");
    if elapsed >= SHOW_TIME_FROM {
        files.push_str(&format!(" in {:.1} s", elapsed.as_secs_f64()));
    }
    facts.push(Fact::plain(files));
    let (outcome, headline) = if errors > 0 {
        (Outcome::Failure, failed)
    } else {
        (Outcome::Success, "checked")
    };
    let mut screen = Screen::new();
    // What it brought up to date itself, first, so the diff to commit is
    // said before anything left to do.
    for (path, change) in updated {
        screen.push(Block::Status {
            outcome: Outcome::Success,
            text: format!(
                "{} {path}",
                if *change == "removed" {
                    "Removed"
                } else {
                    "Wrote"
                }
            ),
            rows: Vec::new(),
        });
    }
    // With every sign-off said once below, each error's own long step
    // points there (chunk 10.9a).
    let signed = diagnostics.iter().filter(|d| d.sign_off.is_some()).count();
    for diagnostic in &diagnostics {
        let mut shown = diagnostic.clone();
        if shown.sign_off.is_some()
            && let Some(next) = shown.next.as_mut()
        {
            let ask = if signed == 1 {
                "ask your user the question below"
            } else {
                "ask your user, with the other questions below"
            };
            // What the agent may do instead stays: a fix before the
            // question, or a way round after it.
            next.text = match (
                next.text.split_once(", or stop and ask"),
                next.text.split_once("; otherwise "),
            ) {
                (Some((instead, _)), _) => format!("{instead}, or {ask}"),
                (_, Some((_, otherwise))) => {
                    format!(
                        "{}{}; otherwise {otherwise}",
                        ask[..1].to_uppercase(),
                        &ask[1..]
                    )
                }
                _ => format!("{}{}", ask[..1].to_uppercase(), &ask[1..]),
            };
            shown.next_repeat_of = None;
        }
        screen.push(Block::diagnostic_from(&shown, &sources, root.as_deref()));
    }
    if errors == 0 {
        for block in crate::provider_review::check_blocks(reviews) {
            screen.push(block);
        }
        if !per_instance.is_empty() {
            screen.push(per_instance_block(per_instance));
        }
    }
    for block in notice_blocks(notice_list, false) {
        screen.push(block);
    }
    if let Some(said) = &not_judged {
        screen.push(Block::Fields(vec![("before".to_string(), said.clone())]));
    }
    if let Some(alerts) = publisher_alerts(publishers) {
        screen.push(alerts);
    }
    if !out_of_date.is_empty() {
        screen.push(Block::Alerts(
            out_of_date.iter().map(|stale| stale.alert()).collect(),
        ));
    }
    if let Some(block) = sign_off_block(&diagnostics) {
        screen.push(block);
    }
    screen.push(Block::summary(outcome, headline, facts));
    let automatic = diagnostics.iter().filter(|d| d.automatic()).count();
    if errors == 0 && !updated.is_empty() {
        screen.push(Block::hint(
            "git diff",
            "shows what it wrote, to commit with the code",
        ));
    } else if automatic > 0 {
        screen.push(fix_hint(automatic, errors));
    }
    let files_written = if full {
        vec![
            ("files", Json::array(paths.iter().map(|path| path.as_str()))),
            ("errors", errors.into()),
            ("build", Json::array(written)),
        ]
    } else {
        // Every run's list of files and of what it wrote cost more to read
        // than they tell (chunk A14): counted, and whole with `--full`.
        vec![("fileCount", total.into()), ("errors", errors.into())]
    };
    let mut data = Json::object(
        [
            (
                "layout",
                match layout {
                    Layout::Project => "project",
                    Layout::Loose => "loose",
                }
                .into(),
            ),
            ("root", Json::from(root.as_deref().unwrap_or("."))),
        ]
        .into_iter()
        .chain(files_written)
        .chain([
            ("providers", crate::provider_review::json(reviews)),
            (
                "per_instance",
                Json::array(per_instance.iter().map(|cap| {
                    Json::object([
                        ("connection", cap.connection.as_str().into()),
                        ("max_concurrent", cap.cap.into()),
                        ("deployable", cap.deployable.as_str().into()),
                    ])
                })),
            ),
            ("notice_list", notice_list_json(notice_list)),
            ("package_alerts", publishers_json(publishers)),
            (
                "out_of_date",
                Json::array(out_of_date.iter().map(|stale| stale.json())),
            ),
            (
                "automatic_fixes",
                if automatic > 0 {
                    automatic.into()
                } else {
                    Json::Null
                },
            ),
            ("sign_off", sign_off_json(&diagnostics)),
            (
                "updated",
                Json::array(updated.iter().map(|(path, change)| {
                    Json::object([
                        ("path", Json::from(path.as_str())),
                        ("change", Json::from(*change)),
                    ])
                })),
            ),
        ]),
    );
    if let (Some(before), Json::Object(fields)) = (before, &mut data) {
        fields.push(("before".to_string(), before));
    }
    if !full {
        data = data.pruned();
    }
    Reply::Report {
        screen,
        data,
        diagnostics,
        sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_term::Environment;

    fn call(environment: Environment) -> Call {
        Call {
            arguments: Vec::new(),
            flags: Vec::new(),
            values: Vec::new(),
            cwd: None,
            environment,
            json: false,
        }
    }

    fn today() -> i32 {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        i32::try_from(seconds / 86_400).unwrap_or(0)
    }

    #[test]
    fn check_judges_at_today_and_build_at_the_commits_date() {
        let root = std::env::temp_dir().join(format!("jadpo-judged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("folder");
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .env("GIT_AUTHOR_DATE", "2026-03-01T12:00:00Z")
                .env("GIT_COMMITTER_DATE", "2026-03-01T12:00:00Z")
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.test")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.test")
                .output()
                .expect("git runs")
        };
        let plain = call(Environment::empty());
        // Outside git, a build judges at today too.
        assert_eq!(judged_day(&plain, &root, JudgedOn::Commit), today());
        git(&["init", "-q"]);
        std::fs::write(root.join("app.jadpo"), "application {}\n").expect("write");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        let commit = jadpo_std::date_number("2026-03-01").expect("a date");
        assert_eq!(judged_day(&plain, &root, JudgedOn::Commit), commit);
        assert_eq!(judged_day(&plain, &root, JudgedOn::Today), today());
        // `SOURCE_DATE_EPOCH` fixes both, as it fixes what a build stamps.
        let fixed = call(Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800"));
        let day = jadpo_std::date_number("2026-10-20").expect("a date");
        assert_eq!(judged_day(&fixed, &root, JudgedOn::Commit), day);
        assert_eq!(judged_day(&fixed, &root, JudgedOn::Today), day);
        let _ = std::fs::remove_dir_all(&root);
    }
}
