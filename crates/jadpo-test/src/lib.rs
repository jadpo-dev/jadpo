//! The test runner (area 13, "Running tests"; docs/compiler-runtime.md
//! §2.1 and §2.7): finds the `test` declarations of a project that checks
//! without errors, picks the ones asked for (a file, the test at a line, a
//! name, a kind, last run's failures), runs them in an order a seed decides
//! and reproduces, each in the interpreter, and reports every failure as
//! area 13 decides: the assertion broken into its parts' values, the
//! failure or fault that happened instead with its `.jadpo` frames, a
//! stable code, and the command that reruns it.
//!
//! [`run`] does the work; [`screen`] renders a run for people, on the CLI
//! design language's grid, and [`json`] as data for `--json`. A project
//! keeps its last run's failures in `build/test/last-run.json`, so
//! `--failed` can rerun them.
//!
//! Each test runs through the runtime's executor trait, the interpreter
//! until compiled code joins it in Phase 8, with its own environment
//! ([`TestEnv`]: its seed and clock, and the places its database and fakes
//! will take), on one thread per core; results come back in the seed's
//! order.
//!
//! [`compiled`] runs a project's tests on its compiled program beside the
//! interpreter and compares their records, and [`workerd`] its route tests
//! on its compiled program inside workerd (chunk 8.2e).
//!
//! [`fuzz`] generates well-typed function bodies and their inputs from a
//! seed, for the differential run to compare both ways (chunk 9.3).
//!
//! [`postgres`] gives tests a PostgreSQL server: the one
//! `JADPO_TEST_DATABASE_URL` names, or a disposable one from the machine's
//! own PostgreSQL tools; [`live`] says whether a Rust test's live part
//! runs, the one helper every such test calls; and [`host::Harness`] is the
//! one host a Rust test that drives the runtime runs on (chunk 7.0c).
//!
//! What later phases add is left out rather than imitated: the trace of
//! what ran, fakes, the kept database and clock overrides. Route and
//! schedule tests come with their areas.

pub mod compiled;
pub mod contract;
pub mod database;
mod diff;
pub mod differential;
mod entries;
mod env;
pub mod fuzz;
pub mod generated;
pub mod host;
mod json;
pub mod kept_trace;
pub mod leftovers;
mod live;
pub mod local_d1;
mod outcome;
pub mod postgres;
mod record;
mod run;
mod screen;
mod select;
pub mod watch;
pub mod pages;
pub mod what_ran;
pub mod wire;
pub mod workerd;
pub mod workerd_install;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::{EdgeKind, Graph, Kind};
use jadpo_interp::Prepared;

pub use differential::{Difference, TestRecord, differential};
pub use env::{Fakes, TestDatabase, TestEnv};
pub use json::{json, schema};
pub use live::{REQUIRE_VARIABLE, SKIP_VARIABLE, live, skip_for_version};
pub use outcome::{
    AssertionFailure, Change, ChangeMark, Detail, FailureInfo, FaultInfo, Located, RecordingInfo,
    ShownLine, ShownPart, StackFrame, TestFailure,
};
pub use record::RECORD;
pub use screen::{footer, reports, screen};

/// What a test calls, which decides what it proves (area 13, "Kinds of
/// test").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TestKind {
    /// Calls functions only.
    Pure,
    /// Calls actions, queries or fixtures directly.
    Action,
    /// Sends a request through a route (area 7).
    Route,
    /// Runs a schedule (area 12).
    Schedule,
    /// Reads a recording of one of the app's own integrations as its
    /// operation's output, through the package's decoders (area 11,
    /// "Provenance and confirmation"; chunk 7.2d2), or a recording of a
    /// prompt's answer through each type the prompt is asked for as (area
    /// 21, "Tests"; chunk 5.5v4): not a `test` declaration, but checked on
    /// every run as one.
    Recording,
    /// Does again, in a browser on this machine, what a browser reported of
    /// a page that went wrong (area 17, "Replaying what the browser saw";
    /// chunk PG17): not a `test` declaration, but a file in `tests/pages/`.
    Page,
}

impl TestKind {
    pub const ALL: [TestKind; 6] = [
        TestKind::Pure,
        TestKind::Action,
        TestKind::Route,
        TestKind::Schedule,
        TestKind::Recording,
        TestKind::Page,
    ];

    pub fn word(self) -> &'static str {
        match self {
            TestKind::Pure => "pure",
            TestKind::Action => "action",
            TestKind::Route => "route",
            TestKind::Schedule => "schedule",
            TestKind::Recording => "recording",
            TestKind::Page => "page",
        }
    }

    pub fn from_word(word: &str) -> Option<TestKind> {
        TestKind::ALL.into_iter().find(|kind| kind.word() == word)
    }
}

/// One `test` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Test {
    /// Its identity key: the subject it sits beside and its sentence.
    pub key: String,
    /// Its sentence.
    pub name: String,
    /// Its file, relative to the project root.
    pub file: String,
    /// The lines it covers, both ends included.
    pub line: u32,
    pub end_line: u32,
    pub kind: TestKind,
}

impl Test {
    /// Whether the compiler generated it, for a route or a person entity,
    /// rather than the project writing it (area 13, "Tests generated for
    /// each route").
    pub fn generated(&self) -> bool {
        self.key.starts_with(generated::GENERATED_KEY)
    }
}

/// What `jadpo test` was asked to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The folder the command runs in.
    pub cwd: PathBuf,
    /// A file or folder, as written, with an optional `:line`.
    pub target: Option<String>,
    /// Text the test's sentence contains, ignoring case.
    pub name: Option<String>,
    pub kind: Option<TestKind>,
    /// Only the tests that failed last time.
    pub failed: bool,
    /// The order seed; a new one when not given.
    pub seed: Option<u64>,
    /// Keep a failed test's database for inspection (area 13).
    pub keep_failed: bool,
    /// Running in CI (the `CI` variable is set), where a package linked to
    /// a live checkout is refused (area 11).
    pub ci: bool,
    /// Keep each test's outcome-and-effect record ([`TestRecord`]), for
    /// the differential run (chunk 8.1c). Off, nothing is recorded.
    pub record: bool,
    /// `--full`: repeats and passing tests are kept in what the run reports
    /// rather than shortened (chunk A14), and all PostgreSQL said when the
    /// test database can't start (chunk A13).
    pub full: bool,
    /// `--affected`: only the tests that reach what changed since this
    /// base, within what else was asked for.
    pub since: Option<Arc<Since>>,
    /// `--kind contract`: the tests that reach a provider operation, their
    /// unscripted calls sent to its sandbox with the connection's settings
    /// read from these variables (chunk K4c).
    pub contract: Option<Arc<contract::Contract>>,
    /// `jadpo replay`: the test that replays a production request, run
    /// beside the project's files without writing it or anything else
    /// (area 17, "Replaying a production request"; chunk E1b).
    pub replay: Option<Arc<Replay>>,
}

/// A production request `jadpo replay` runs as a test that no file holds
/// (area 17, "Replaying a production request"; chunk E1b).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replay {
    /// Each file it adds to the project's or puts in place of one, by its
    /// path relative to the root: the route's test file with the test
    /// that replays the request, and any fixture file it needs.
    pub files: Vec<(String, String)>,
    /// The random bytes the request drew in production, which it draws
    /// again from once its route is found.
    pub random: Vec<u8>,
}

/// What `--affected` measures a change against (area 14, "What
/// `--affected` measures against"): the project's files at the base
/// commit, read through the same before side as diffs. Empty files mean
/// the project is new since then, so every test reaches the change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Since {
    /// How the base was found, as `jadpo check` says it: `origin/main at
    /// 1a2b3c4`.
    pub described: String,
    pub files: jadpo_db::FileSet,
}

/// How a request to run tests ended.
#[derive(Debug)]
pub enum Ran {
    /// Run outside any project, with no path to say what to run.
    NoProject,
    /// The project has errors, so nothing ran: its check's diagnostics,
    /// the sources they point into, and how many files.
    Refused {
        diagnostics: Vec<Diagnostic>,
        sources: BTreeMap<String, String>,
        files: usize,
        /// Where the project is from the folder the command ran in.
        root: Option<String>,
    },
    /// Nothing ran, and this says why: no tests, nothing matched, a
    /// command-line mistake, or a kind not built yet.
    Stopped(Box<Diagnostic>),
    /// `--failed`, and nothing failed last time (`gone` is 0), or every
    /// test that did is gone from the project now (`gone` counts them).
    NothingToRerun {
        gone: usize,
    },
    /// `--affected`, and no test asked for reaches what changed since the
    /// base `since` describes.
    NothingReached {
        since: String,
    },
    /// The test database's server refused `store`'s migrations for an
    /// extension it doesn't have, or has too old, so no test that needs a
    /// database could run (areas 20 and 21): the command reports it as
    /// `jadpo migrate apply` does.
    Unmigrated {
        store: String,
        error: jadpo_runtime::MigrateError,
    },
    Done(Box<Run>),
}

/// The tests that ran and how each ended.
#[derive(Debug)]
pub struct Run {
    pub seed: u64,
    /// The folder the run's paths are relative to, as the command line
    /// spelt it when the command ran outside it (`jadpo_db::shown_root`);
    /// `None` from inside, where the project's own paths work.
    pub root: Option<String>,
    /// What was asked for, for `--json`.
    pub selection: Selection,
    /// Every test in the project, by kind.
    pub total: BTreeMap<TestKind, usize>,
    /// In the order they ran.
    pub results: Vec<TestResult>,
    /// Each recording of a prompt's answer the run read that was made from
    /// another version of its prompt (chunk 5.5v4), in path order.
    pub alerts: Vec<StaleRecording>,
    /// How many tests of a page's report weren't run, as this machine has
    /// no browser to open a page in (chunk PG17).
    pub unopened: usize,
    pub elapsed: Duration,
    /// `--full`: what the run reports isn't shortened (chunk A14).
    pub full: bool,
    /// What each generated test that ran sends and expects (area 13,
    /// "Tests generated for each route"), by key, which `--json --full` lists.
    pub generated: Arc<generated::Table>,
    /// A contract run's operations no case sent and the suites it takes
    /// through `--live` (chunk K4c); `None` for every other run.
    pub contract: Option<contract::ContractRun>,
}

/// A recording of a prompt's answer made from another version of its
/// prompt than the one there now (area 21, "Tests"; chunk 5.5v4): its
/// answer still decodes, but may no longer be what the model says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleRecording {
    pub file: String,
    /// `answer_question`.
    pub prompt: String,
    /// `sesame`.
    pub name: String,
    /// The version it was made from, `answer_question@1a2b3c4d`.
    pub recorded: String,
    /// The prompt's version now, `answer_question@864ad76b`.
    pub now: String,
}

impl StaleRecording {
    /// The command that records it again, from the prompt now (chunk
    /// 5.5v4b): `jadpo ai record answer_question --as not_covered`.
    pub fn next(&self) -> String {
        format!("jadpo ai record {} --as {}", self.prompt, self.name)
    }
}

/// One path the run's tests took through the app (area 17, "Coverage by
/// path"; chunk E1b): a route's request that went that way, with how it
/// was answered and the tests that sent one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRan {
    /// `POST /lobby`.
    pub route: String,
    /// Its number, in decimal, which `jadpo path dev <path>` draws.
    pub path: String,
    /// `pk_` and sixteen hex digits, the same in any build.
    pub key: String,
    /// How the first request that took it was answered.
    pub status: u16,
    pub code: Option<String>,
    /// Each test that sent a request this way, by its sentence, in the
    /// order they ran.
    pub tests: Vec<String>,
    /// How many requests took it.
    pub requests: usize,
}

impl PathRan {
    /// How it was answered: `200`, or `409 todo_mutation_conflict`.
    pub fn answer(&self) -> String {
        match &self.code {
            Some(code) => format!("{} {code}", self.status),
            None => self.status.to_string(),
        }
    }
}

impl Run {
    pub fn total(&self) -> usize {
        self.total.values().sum()
    }

    /// Each path the tests that ran took, once, by route and then by
    /// number (area 17, "Coverage by path"; chunk E1b).
    pub fn paths(&self) -> Vec<PathRan> {
        let mut out: Vec<PathRan> = Vec::new();
        // A generated test's answer is given in place of what its route
        // runs, so it takes no way through the app's code.
        for result in self
            .results
            .iter()
            .filter(|result| !result.test.generated())
        {
            for request in &result.requests {
                match out
                    .iter_mut()
                    .find(|seen| seen.route == request.route && seen.key == request.id.key)
                {
                    Some(seen) => {
                        seen.requests += 1;
                        if !seen.tests.contains(&result.test.name) {
                            seen.tests.push(result.test.name.clone());
                        }
                    }
                    None => out.push(PathRan {
                        route: request.route.clone(),
                        path: request.id.path.clone(),
                        key: request.id.key.clone(),
                        status: request.status,
                        code: request.code.clone(),
                        tests: vec![result.test.name.clone()],
                        requests: 1,
                    }),
                }
            }
        }
        // A number can pass 64 bits, so a shorter one is the smaller.
        out.sort_by(|a, b| {
            (a.route.as_str(), a.path.len(), a.path.as_str()).cmp(&(
                b.route.as_str(),
                b.path.len(),
                b.path.as_str(),
            ))
        });
        out
    }

    pub fn failed(&self) -> usize {
        self.results
            .iter()
            .filter(|result| result.failure.is_some())
            .count()
    }

    pub fn passed(&self) -> usize {
        self.results.len() - self.failed()
    }

    /// For each result, the `order` of the earlier failed test whose fault
    /// says the same, when it is a repeat (chunk A14): the same kind, reason
    /// and next step. None with `--full`.
    pub(crate) fn fault_repeats(&self) -> Vec<Option<usize>> {
        let mut first: Vec<(&outcome::FaultInfo, usize)> = Vec::new();
        self.results
            .iter()
            .enumerate()
            .map(|(index, result)| {
                if self.full {
                    return None;
                }
                let failure = result.failure.as_ref()?;
                let outcome::Detail::Fault(info) = &failure.detail else {
                    return None;
                };
                info.reason.as_ref()?;
                let same = first.iter().find(|(seen, _)| {
                    seen.kind == info.kind && seen.reason == info.reason && seen.next == info.next
                });
                match same {
                    Some((_, order)) => Some(*order),
                    None => {
                        first.push((info.as_ref(), index + 1));
                        None
                    }
                }
            })
            .collect()
    }

    /// Whether a failed test ended in a fault only a person can act on:
    /// one whose `next` is marked `(human)`.
    pub fn needs_a_person(&self) -> bool {
        self.results.iter().any(|result| {
            result.failure.as_ref().is_some_and(|failure| {
                matches!(&failure.detail, outcome::Detail::Fault(info)
                    if info.next.as_deref().is_some_and(|next| next.ends_with("(human)")))
            })
        })
    }
}

/// The filters a run applied, as asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The file or folder, relative to the root.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub name: Option<String>,
    pub kind: Option<TestKind>,
    pub failed: bool,
    /// `--affected`: the base the change was measured against, as
    /// [`Since::described`] says it.
    pub affected: Option<String>,
}

#[derive(Debug)]
pub struct TestResult {
    pub test: Test,
    /// `None` when it passed.
    pub failure: Option<Box<TestFailure>>,
    /// What it did, when the run kept records ([`Options::record`]).
    pub record: Option<TestRecord>,
    /// Each request its routes answered, with the path it took and how it
    /// was answered, in order (area 17, "Coverage by path"; chunk E1b).
    pub requests: Vec<jadpo_runtime::path_ids::RequestRun>,
}

/// Runs what `options` asks for.
pub fn run(options: Options) -> Ran {
    running(options, None)
}

/// Runs what `options` asks for as [`run`] does, each test through the
/// executor `make` gives each thread, given the settings a test run reads,
/// rather than the interpreter: compiled code (chunk 8.1f). Each test that
/// fails keeps its trace for `jadpo trace`, saying it ran compiled, as
/// `--keep-failed` keeps an interpreted one's, without keeping its
/// database unless `--keep-failed` asks (chunk E5).
pub fn run_with<E: jadpo_runtime::Executor + 'static>(
    options: Options,
    make: impl Fn(Option<&jadpo_runtime::config::ConfigValues>) -> E + Sync,
) -> Ran {
    let boxed = move |values: Option<&jadpo_runtime::config::ConfigValues>| {
        Box::new(make(values)) as Box<dyn jadpo_runtime::Executor>
    };
    running(options, Some(&boxed))
}

/// Runs what `options` asks for, on the interpreter or through `maker`'s
/// executors.
fn running(options: Options, maker: Option<run::Maker<'_>>) -> Ran {
    let target = match select::resolve(&options) {
        Ok(target) => target,
        Err(ran) => return ran,
    };
    let started = Instant::now();
    let full = options.full;
    match jadpo_interp::on_large_stack(move || execute(target, options, started, maker)) {
        Ok(Ran::Refused {
            mut diagnostics,
            sources,
            files,
            root,
        }) => {
            if !full {
                jadpo_diag::shorten_repeats(&mut diagnostics);
            }
            Ran::Refused {
                diagnostics,
                sources,
                files,
                root,
            }
        }
        Ok(ran) => ran,
        Err(error) => Ran::Stopped(Box::new(
            Diagnostic::new(
                &rule::TEST_RUNTIME_START_FAILED,
                "The interpreter couldn't start",
            )
            .reason(format!(
                "Tests run on a thread with a large stack, and starting it failed: {error}."
            ))
            .next("Free some memory, then run `jadpo test` again"),
        )),
    }
}

/// Loads, checks, selects and runs, on the interpreter's thread.
fn execute(
    target: select::Target,
    options: Options,
    started: Instant,
    maker: Option<run::Maker<'_>>,
) -> Ran {
    let loaded = match &options.replay {
        Some(replay) => jadpo_db::load_with(&target.folder, &replay.files),
        None => jadpo_db::load(&target.folder),
    };
    if options.ci {
        let refused = jadpo_check::packages::links_refused(&loaded.db, loaded.project);
        if !refused.is_empty() {
            return Ran::Refused {
                diagnostics: refused,
                sources: sources(&loaded),
                files: loaded
                    .project
                    .files(&loaded.db)
                    .iter()
                    .filter(|file| !jadpo_db::is_builtin(file.path(&loaded.db)))
                    .count(),
                root: jadpo_db::shown_root(&options.cwd, &loaded.root),
            };
        }
    }
    let checked = match prepare(&loaded, &options.cwd) {
        Ok(checked) => checked,
        Err(ran) => return ran,
    };
    let Some(since) = &options.since else {
        return choose_and_run(&loaded, &checked, &target, &options, None, started, maker);
    };
    let only = reached_since(&loaded, since);
    let ran = choose_and_run(
        &loaded,
        &checked,
        &target,
        &options,
        Some(&only),
        started,
        maker,
    );
    nothing_reached(ran, since)
}

/// The keys of the tests that reach what changed since `since`: every
/// node whose digest differs from the base's, as watch mode finds a save's
/// (area 14, "What `--affected` measures against").
pub(crate) fn reached_since(
    loaded: &jadpo_db::Loaded,
    since: &Since,
) -> std::collections::BTreeSet<String> {
    let now = Arc::clone(jadpo_check::graph::graph(&loaded.db, loaded.project));
    let base = jadpo_db::load_files(loaded.root.clone(), &since.files);
    let before = Arc::clone(jadpo_check::graph::graph(&base.db, base.project));
    watch::affected(&now, &before)
}

/// A run under `--affected` that ran nothing: no test asked for reaches
/// the change.
pub(crate) fn nothing_reached(ran: Ran, since: &Since) -> Ran {
    match ran {
        Ran::Done(run) if run.results.is_empty() => Ran::NothingReached {
            since: since.described.clone(),
        },
        ran => ran,
    }
}

/// A project that checked without errors, ready to run: its prepared
/// program, shared by the threads that run it, and every test in it.
pub(crate) struct Checked {
    pub prepared: Arc<Prepared>,
    pub tests: Vec<Test>,
    /// A project, rather than loose files: only a project keeps a record.
    pub project: bool,
    /// Each store's migrations, which build the test databases; empty
    /// when the project has no tables.
    pub steps: BTreeMap<String, Vec<jadpo_runtime::Migration>>,
    /// What each generated test sends (area 13, "Tests generated for each route"), by
    /// key.
    pub generated: Arc<generated::Table>,
}

/// The project's sources by path, for the code frames of its errors.
pub(crate) fn sources(loaded: &jadpo_db::Loaded) -> BTreeMap<String, String> {
    jadpo_db::source_texts(&loaded.db, loaded.project)
}

/// Checks what `loaded` holds and loads its program, or refuses with its
/// errors.
pub(crate) fn prepare(loaded: &jadpo_db::Loaded, cwd: &std::path::Path) -> Result<Checked, Ran> {
    let db = &loaded.db;
    let root = jadpo_db::shown_root(cwd, &loaded.root);
    let file_count = loaded.project.files(db).len() + loaded.unreadable.len();
    if !loaded.unreadable.is_empty() {
        let diagnostics = loaded
            .unreadable
            .iter()
            .map(|file| {
                Diagnostic::new(
                    &rule::TOOLCHAIN_SOURCE_READ_FAILED,
                    format!("`{}` couldn't be read", file.path),
                )
                .at(Span::new(&file.path, 0, 0), "")
                .reason(format!("Reading it failed: {}.", file.error))
                .next("Check it can be read, then run `jadpo test` again")
            })
            .collect();
        return Err(Ran::Refused {
            diagnostics,
            sources: sources(loaded),
            files: file_count,
            root: root.clone(),
        });
    }
    let mut diagnostics = jadpo_check::check(db, loaded.project);
    if diagnostics.iter().any(jadpo_check::blocks_running) {
        // A linked package's problems show in its checkout, where they are
        // fixed (area 11).
        let mut sources = sources(loaded);
        jadpo_db::show_in_checkouts(&loaded.links, &mut diagnostics, &mut sources);
        return Err(Ran::Refused {
            diagnostics,
            sources,
            files: file_count,
            root: root.clone(),
        });
    }
    let graph = jadpo_check::graph::graph(db, loaded.project);
    let project = loaded.project.layout(db) == jadpo_db::Layout::Project;
    let steps = if project {
        jadpo_check::data::migrations::store_steps(jadpo_check::data::migrations::migrations(
            db,
            loaded.project,
        ))
    } else {
        BTreeMap::new()
    };
    let prepared = Prepared::checked(db, loaded.project);
    let mut tests = discover(graph);
    tests.extend(recordings(&prepared));
    if project {
        tests.extend(pages::tests(&loaded.root));
    }
    // The tests generated for each route a project's APIs document (area
    // 13, "Tests generated for each route").
    let generated = if project {
        let (made, mut table) = generated::discover(&prepared, graph, || {
            let title = jadpo_check::routes::openapi::title(db, loaded.project);
            jadpo_check::routes::openapi::documents(db, loaded.project, &title)
        });
        tests.extend(made);
        // The test generated for each person entity no test erases (area
        // 15, "Export"; chunk W2b).
        let (made, erasures) = generated::erasures(&prepared, graph);
        tests.extend(made);
        table.extend(erasures);
        table
    } else {
        generated::Table::new()
    };
    tests.sort_by(|a, b| (&a.file, a.line, &a.key).cmp(&(&b.file, b.line, &b.key)));
    Ok(Checked {
        prepared,
        tests,
        project,
        steps,
        generated: Arc::new(generated),
    })
}

/// Picks the tests `options` asks for, narrowed to `only` when given (the
/// tests a change reaches, by key), and runs them in the seed's order.
/// When `only` leaves nothing, the run has no results.
pub(crate) fn choose_and_run(
    loaded: &jadpo_db::Loaded,
    checked: &Checked,
    target: &select::Target,
    options: &Options,
    only: Option<&std::collections::BTreeSet<String>>,
    started: Instant,
    maker: Option<run::Maker<'_>>,
) -> Ran {
    let Checked {
        prepared,
        tests,
        project,
        steps,
        generated,
    } = checked;
    let project = *project;
    let filter = target.filter(loaded);
    let last = if options.failed {
        match record::read(&loaded.root, project) {
            Ok(last) => Some(last),
            Err(diagnostic) => return Ran::Stopped(diagnostic),
        }
    } else {
        None
    };
    if let Some(last) = &last {
        if last.is_empty() {
            return Ran::NothingToRerun { gone: 0 };
        }
        if !tests.iter().any(|test| last.contains(&test.key)) {
            return Ran::NothingToRerun { gone: last.len() };
        }
    }
    let selection = Selection {
        path: filter.path.clone(),
        line: filter.line,
        name: options.name.clone(),
        kind: options.kind,
        failed: options.failed,
        affected: options.since.as_ref().map(|since| since.described.clone()),
    };
    // A path, line, name, `--failed` or `--affected` leaves cases out, so
    // a contract run then judges no operation's cover and takes no suite.
    let selected = selection.path.is_some()
        || selection.line.is_some()
        || selection.name.is_some()
        || selection.failed
        || selection.affected.is_some();
    // A contract run's cases, the suites it takes and the operations a
    // case must send (chunk K4c).
    let scope = options.contract.as_ref().map(|_| {
        let mut scope = contract::scope(loaded, prepared, tests);
        if selected {
            scope.suites.clear();
            scope.needed.clear();
        }
        scope
    });
    let mut chosen = if scope.is_some() && tests.is_empty() {
        Vec::new()
    } else {
        match select::choose(tests, &selection, last.as_ref(), project) {
            Ok(chosen) => chosen,
            Err(diagnostic) => return Ran::Stopped(diagnostic),
        }
    };
    if let Some(only) = only {
        chosen.retain(|test| {
            only.contains(&test.key)
                || (test.kind == TestKind::Page && !only.is_empty())
                || generated::route_key(&test.key).is_some_and(|route| only.contains(route))
                || matches!(
                    generated.get(&test.key),
                    Some(generated::Made::Erasure(erasure))
                        if erasure.entities.iter().any(|entity| only.contains(entity))
                )
        });
    }
    // A page's report is done again in a browser, when there is one. The
    // page is interpreted, so a run of compiled code has nothing to say
    // of it.
    let pages = |test: &Test| test.kind == TestKind::Page;
    let mut unopened = 0;
    if maker.is_some() {
        chosen.retain(|test| !pages(test));
    } else if chosen.iter().any(pages) && pages::installed().is_none() {
        unopened = chosen.iter().filter(|test| pages(test)).count();
        chosen.retain(|test| !pages(test));
    }
    let mut contracted = None;
    if let (Some(scope), Some(contract)) = (&scope, &options.contract) {
        let asked = chosen.len();
        chosen.retain(|test| scope.cases.contains_key(&test.key));
        let more = !(scope.suites.is_empty() && scope.needed.is_empty());
        if chosen.is_empty() && !more {
            return Ran::Stopped(contract::no_cases(asked, selected));
        }
        let mut names: std::collections::BTreeSet<String> = chosen
            .iter()
            .filter_map(|test| scope.cases.get(&test.key))
            .flatten()
            .cloned()
            .collect();
        names.extend(scope.suites.iter().map(|suite| suite.connection.clone()));
        let mut values = run::test_values(prepared).unwrap_or_default();
        match contract::settings(prepared, &names, &mut values, contract) {
            Ok(settings) => {
                contracted = Some(run::Contracted {
                    values,
                    settings,
                    reports: !scope.reported.is_empty(),
                });
            }
            Err(refusals) => {
                return Ran::Refused {
                    diagnostics: refusals,
                    sources: sources(loaded),
                    files: loaded.project.files(&loaded.db).len(),
                    root: jadpo_db::shown_root(&options.cwd, &loaded.root),
                };
            }
        }
    }
    let seed = options.seed.unwrap_or_else(select::new_seed);
    let ordered = select::shuffle(chosen, seed);
    let root = jadpo_db::shown_root(&options.cwd, &loaded.root);
    let rerun = Rerun {
        root: root.clone(),
        seed,
        project: loaded.root.clone(),
        // A run on compiled code, which only the differential run makes,
        // keeps each failed test's trace (chunk E5).
        keep_trace: options.keep_failed || maker.is_some(),
        ran: if maker.is_some() {
            kept_trace::Executed::Compiled
        } else {
            kept_trace::Executed::Interpreted
        },
        random: options.replay.as_ref().map(|replay| replay.random.clone()),
    };
    // Only tests that call actions, queries or fixtures use a store.
    let users = ordered
        .iter()
        .filter(|test| {
            !matches!(
                test.kind,
                TestKind::Pure | TestKind::Recording | TestKind::Page
            )
        })
        .count();
    let databases = (!steps.is_empty() && users > 0).then(|| {
        database::TestDatabases::new(steps.clone(), options.keep_failed)
            .with_d1(database::d1_stores(prepared.plan().connections()))
            .for_tests(users)
    });
    // A server without an extension the migrations create, or with too
    // old a one, stops the run before any test does.
    if let Some((store, error)) = databases.as_ref().and_then(|databases| databases.refused())
        && matches!(
            error,
            jadpo_runtime::MigrateError::ExtensionMissing { .. }
                | jadpo_runtime::MigrateError::ExtensionNotCreatable { .. }
                | jadpo_runtime::MigrateError::ExtensionNotPreloaded { .. }
                | jadpo_runtime::MigrateError::ExtensionOutdated { .. }
        )
    {
        return Ran::Unmigrated { store, error };
    }
    // A server that can't be used says so once, before any test, not in
    // every test that needs it (chunk A13).
    if let Some(error) = databases
        .as_ref()
        .and_then(|databases| databases.unavailable())
    {
        return Ran::Stopped(Box::new(database::unavailable_diagnostic(
            &error,
            users,
            ordered.len() - users,
            options.full,
        )));
    }
    let failures = run::run_all(
        prepared,
        &ordered,
        &rerun,
        generated,
        databases.as_ref(),
        run::Keep {
            record: options.record,
        },
        (maker, contracted.as_ref()),
    );
    drop(databases);
    let mut sent = std::collections::BTreeSet::new();
    let mut shaped = Vec::new();
    let results: Vec<TestResult> = ordered
        .into_iter()
        .zip(failures)
        .map(|(test, ((failure, record), to_sandbox, requests))| {
            sent.extend(to_sandbox.sent);
            shaped.extend(to_sandbox.undecodable);
            TestResult {
                test,
                failure,
                record,
                requests,
            }
        })
        .collect();
    // A contract run is not the run `--failed` reruns, nor is a replay,
    // which writes nothing (chunk E1b).
    if project && options.contract.is_none() && options.replay.is_none() {
        record::write(&loaded.root, tests, &results);
    }
    let contract = scope.map(|scope| contract::ContractRun {
        whole: !selected,
        uncovered: contract::uncovered(scope.needed, &sent),
        suites: scope.suites,
        sources: scope.sources,
        undecodable: contract::undecoded(&scope.reported, shaped),
    });
    let mut total = BTreeMap::new();
    for test in tests {
        *total.entry(test.kind).or_default() += 1;
    }
    // Each recording read made from another version of its prompt.
    let alerts = prepared
        .plan()
        .prompt_recordings()
        .iter()
        .filter(|recording| {
            let key = format!("{RECORDING_KEY}{}", recording.file);
            jadpo_runtime::prompt_recordings::stale(recording)
                && results.iter().any(|result| result.test.key == key)
        })
        .filter_map(|recording| {
            Some(StaleRecording {
                file: recording.file.clone(),
                prompt: recording.prompt.clone(),
                name: recording.name.clone(),
                recorded: jadpo_runtime::prompt_recordings::recorded_version(&recording.text)?,
                now: recording.version.clone()?,
            })
        })
        .collect();
    Ran::Done(Box::new(Run {
        seed,
        root,
        selection,
        total,
        results,
        alerts,
        unopened,
        elapsed: started.elapsed(),
        full: options.full,
        generated: Arc::clone(generated),
        contract,
    }))
}

/// How a failed test's rerun command names its file: under the project
/// as the command line spelt it when the command ran outside it, so the
/// command runs from the same folder; otherwise relative to the root,
/// which works from anywhere inside.
#[derive(Clone, Debug)]
pub(crate) struct Rerun {
    pub root: Option<String>,
    pub seed: u64,
    /// The project's folder, which a test's fixture files are read from
    /// (area 13, "Files").
    pub project: std::path::PathBuf,
    /// Whether a failed test's trace is kept for `jadpo trace`
    /// (`--keep-failed`; area 13; chunk E0).
    pub keep_trace: bool,
    /// How its tests run, which a kept trace says (chunk E5).
    pub ran: kept_trace::Executed,
    /// For a production request `jadpo replay` replays, the random bytes
    /// its recording gave it (area 17; chunk E1b).
    pub random: Option<Vec<u8>>,
}

impl Rerun {
    /// `jadpo test <file>:<line> --seed <seed>`.
    pub fn command(&self, file: &str, line: u32) -> String {
        let path = jadpo_term::shown_path(self.root.as_deref(), file);
        format!("jadpo test {path}:{line} --seed {}", self.seed)
    }

    /// `jadpo test <file>:<line> --name "<name>" --seed <seed>`: the test
    /// called `name` alone among those at the line, as a route's generated
    /// tests are (area 13).
    pub fn named(&self, file: &str, line: u32, name: &str) -> String {
        let path = jadpo_term::shown_path(self.root.as_deref(), file);
        format!(
            "jadpo test {path}:{line} --name \"{name}\" --seed {}",
            self.seed
        )
    }
}

/// The key of the check of the recording at `file` (chunk 7.2d2).
pub const RECORDING_KEY: &str = "recording ";

/// A check for each recording of the app's own integrations (area 11,
/// "Provenance and confirmation"; chunk 7.2d2), run as a test: its
/// operation's decoders read it; and for each recording of a prompt's
/// answer (area 21, "Tests"; chunk 5.5v4): each type the prompt is asked
/// for as decodes it.
pub fn recordings(prepared: &Prepared) -> Vec<Test> {
    let lines = |text: &str| u32::try_from(text.lines().count().max(1)).unwrap_or(u32::MAX);
    let mut out: Vec<Test> = prepared
        .plan()
        .testing()
        .recorded
        .iter()
        .map(|recorded| Test {
            key: format!("{RECORDING_KEY}{}", recorded.file),
            name: format!("{}'s recording decodes", recorded.operation),
            file: recorded.file.clone(),
            line: 1,
            end_line: lines(&recorded.text),
            kind: TestKind::Recording,
        })
        .collect();
    out.extend(
        prepared
            .plan()
            .prompt_recordings()
            .iter()
            .map(|recording| Test {
                key: format!("{RECORDING_KEY}{}", recording.file),
                name: prompt_recording_name(&recording.prompt, &recording.name),
                file: recording.file.clone(),
                line: 1,
                end_line: lines(&recording.text),
                kind: TestKind::Recording,
            }),
    );
    out
}

/// The name of the check of prompt `prompt`'s recording `name`:
/// `answer_question's sesame recording decodes`.
pub fn prompt_recording_name(prompt: &str, name: &str) -> String {
    format!("{prompt}'s {name} recording decodes")
}

/// Every test in the graph, in file and line order, each with the kind
/// what it calls gives it.
pub fn discover(graph: &Graph) -> Vec<Test> {
    let mut tests: Vec<Test> = graph
        .ids()
        .filter_map(|id| {
            let node = graph.node(id);
            if node.kind != Kind::Test {
                return None;
            }
            let place = node.place.as_ref()?;
            // An entity's `get` read straight from the test needs a store
            // as much as a query does, and so does a record a data builder
            // makes (area 13).
            let acts = graph.outgoing(id, EdgeKind::Calls).any(|callee| {
                matches!(
                    graph.node(callee).kind,
                    Kind::Action | Kind::Query | Kind::Fixture
                )
            }) || graph.outgoing(id, EdgeKind::Reads).next().is_some()
                || graph.outgoing(id, EdgeKind::Writes).next().is_some();
            // A request through a route makes it a route test (area 13), a
            // route the runtime generates included (area 8).
            let routes = graph.outgoing(id, EdgeKind::Calls).any(|callee| {
                matches!(graph.node(callee).kind, Kind::Route | Kind::GeneratedRoute)
            });
            // Running a schedule makes it a schedule test, whatever set up
            // its data (chunk 6.2c).
            let schedules = graph
                .outgoing(id, EdgeKind::Calls)
                .any(|callee| graph.node(callee).kind == Kind::Schedule);
            Some(Test {
                key: node.key.as_str().to_string(),
                name: node.name.clone(),
                file: place.file.clone(),
                line: place.lines.0,
                end_line: place.lines.1,
                kind: if schedules {
                    TestKind::Schedule
                } else if routes {
                    TestKind::Route
                } else if acts {
                    TestKind::Action
                } else {
                    TestKind::Pure
                },
            })
        })
        .collect();
    tests.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    tests
}

#[cfg(test)]
mod a_person_tests {
    use super::*;

    fn failed_with(next: &str) -> TestResult {
        let located = outcome::Located {
            path: "a.test.jadpo".to_string(),
            start: 0,
            end: 0,
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            source: String::new(),
            length: 0,
            label: String::new(),
        };
        TestResult {
            test: Test {
                key: "test".to_string(),
                name: "test".to_string(),
                file: "a.test.jadpo".to_string(),
                line: 1,
                end_line: 1,
                kind: TestKind::Action,
            },
            failure: Some(Box::new(TestFailure {
                rule: &rule::TEST_FAULT,
                delivery: None,
                crash: None,
                location: located,
                detail: outcome::Detail::Fault(Box::new(outcome::FaultInfo {
                    kind: "internal_fault".to_string(),
                    subject: "internal_fault in action a".to_string(),
                    rule: None,
                    at: None,
                    reason: None,
                    next: Some(next.to_string()),
                    stack: Vec::new(),
                })),
                rerun: String::new(),
                kept: Vec::new(),
                trace: None,
                what_ran: crate::what_ran::WhatRan::default(),
            })),
            record: None,
            requests: Vec::new(),
        }
    }

    #[test]
    fn a_fault_for_a_person_is_seen_at_the_top_of_the_run() {
        let run = |next: &str| Run {
            seed: 1,
            root: None,
            selection: Selection::default(),
            total: BTreeMap::new(),
            results: vec![failed_with(next)],
            alerts: Vec::new(),
            unopened: 0,
            elapsed: Duration::ZERO,
            full: false,
            generated: Arc::default(),
            contract: None,
        };
        assert!(run("Check the database it runs against (human)").needs_a_person());
        assert!(!run("Bound the values (agent)").needs_a_person());
    }
}
