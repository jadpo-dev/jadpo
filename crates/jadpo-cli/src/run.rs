//! Parsing the command line, dispatching through the table, and writing the
//! result in the stream's mode. Pure: the binary only supplies the
//! environment and prints the [`Output`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{
    Block, ColorChoice, Environment, Json, Screen, Sources, Stream, Style, envelope, short_envelope,
};

use crate::completion;
use crate::help;
use crate::suggest::nearest;
use crate::table::{self, COLORS, Command, Flag, GLOBAL_FLAGS};
use crate::watch::WatchArgs;

/// What one run of `jadpo` writes and how it exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
    /// A session the binary runs on the real streams after writing the
    /// output, such as the language server.
    pub session: Option<Session>,
}

/// A long-running command that owns standard input and output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    /// `jadpo lsp`, started in this folder.
    Lsp(PathBuf),
    /// `jadpo test --watch`, until it is stopped.
    Watch(Box<WatchArgs>),
    /// `jadpo test --interactive`, until it is quit.
    Interactive(Box<crate::interactive::InteractiveArgs>),
    /// `jadpo dev`, until it is stopped.
    Dev(Box<crate::dev::DevArgs>),
    /// `jadpo config set`, which asks for the value at a prompt.
    ConfigSet(Box<crate::config::SetArgs>),
    /// `jadpo matter pair`, which asks for the pairing code at a hidden
    /// prompt, or `jadpo matter remove --forget`, which asks first.
    Matter(Box<crate::matter_devices::MatterArgs>),
    /// `jadpo thread dataset fetch`, which asks for a border router's
    /// one-time code at a hidden prompt.
    Thread(Box<crate::thread::FetchArgs>),
    /// `jadpo config push`, which asks for each value a Worker lacks at a
    /// prompt, then stores them on Cloudflare.
    ConfigPush(Box<crate::config_push::PushArgs>),
    /// `jadpo package new`, which asks who publishes the package.
    PackageNew(Box<crate::package_new::NewArgs>),
    /// `jadpo migrate new` without a purpose, which asks for one.
    MigrateNew(Box<crate::migrate::NewArgs>),
    /// `jadpo package preview`, until it is stopped.
    Preview(Box<crate::package_preview::PreviewArgs>),
    /// `jadpo package verify --serve`, until it is stopped.
    Verifier(Box<crate::verifier::VerifierArgs>),
    /// `jadpo traces`, `metrics` or `logs` with `--follow`, until it is
    /// stopped.
    Follow(Box<crate::telemetry::FollowArgs>),
    /// `jadpo watch`, until it has what it waits for or is stopped.
    WatchCode(Box<crate::watching::WatchCodeArgs>),
    /// `jadpo services logs --follow`, until the service stops or it is
    /// stopped.
    ServiceLogs(Box<crate::services::LogsArgs>),
    /// `jadpo services shell`, until the shell ends.
    ServiceShell(Box<crate::services::ShellArgs>),
}

/// Everything a command's `run` function receives.
#[derive(Debug)]
pub struct Call {
    /// Positional arguments after the command name.
    pub arguments: Vec<String>,
    /// The command's own flags that were given (`--check`).
    pub flags: Vec<&'static str>,
    /// The command's own flags that take a value, with the value given
    /// (`--seed 48213`); each is given at most once.
    pub values: Vec<(&'static str, String)>,
    /// The folder the command runs in.
    pub cwd: Option<PathBuf>,
    /// What it runs under: the process's variables and terminals.
    pub environment: Environment,
    /// Whether `--json` was given, for a command that must refuse it
    /// before it makes anything (`jadpo matter fabric new --stdout`).
    pub json: bool,
}

/// Whether the command runs in CI: the `CI` variable set to anything but
/// empty, as CI services set it (area 14). A package linked to a live
/// checkout is refused there (area 11).
pub(crate) fn in_ci(environment: &Environment) -> bool {
    environment.var("CI").is_some_and(|value| !value.is_empty())
}

impl Call {
    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }

    /// Every value a flag that takes one and may be given again was
    /// given, in order.
    pub fn all(&self, name: &str) -> Vec<&str> {
        self.values
            .iter()
            .filter(|(flag, _)| *flag == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// The value a flag that takes one was given.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(flag, _)| *flag == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What a command produced.
#[derive(Debug)]
pub enum Reply {
    /// Success: text for people (a screen, or exact bytes such as a script)
    /// and data for `--json`.
    Done {
        text: Text,
        data: Json,
    },
    Failed(Box<Diagnostic>),
    /// A result about the project's files: a screen of diagnostics and a
    /// summary, the data for `--json`, and the diagnostics with the sources
    /// their frames and line numbers come from. It fails when any
    /// diagnostic is an error.
    Report {
        screen: Screen,
        data: Json,
        diagnostics: Vec<Diagnostic>,
        sources: BTreeMap<String, String>,
    },
    /// A session that takes over standard input and output.
    Session(Session),
    /// What a pipe is given and nothing else, a new key's text (`jadpo config
    /// generate`): no document ever wraps it, so `--json` is refused.
    Pipe(String),
    /// A document on stdout exactly as given, what follows it on stderr,
    /// and the data for `--json` (`jadpo call`, area 17): fails, with no
    /// diagnostic, when what it answered is a failure.
    Answered {
        stdout: String,
        stderr: Screen,
        data: Json,
        failed: bool,
    },
}

#[derive(Debug)]
pub enum Text {
    Screen(Screen),
    Raw(String),
}

impl Reply {
    pub fn screen(screen: Screen, data: Json) -> Reply {
        Reply::Done {
            text: Text::Screen(screen),
            data,
        }
    }

    pub fn raw(text: impl Into<String>, data: Json) -> Reply {
        Reply::Done {
            text: Text::Raw(text.into()),
            data,
        }
    }

    pub fn failed(diagnostic: Diagnostic) -> Reply {
        Reply::Failed(Box::new(diagnostic))
    }
}

/// Exit codes: 0 done, 1 the command ran and failed, 2 the command line
/// itself was wrong.
fn exit_code(diagnostic: &Diagnostic) -> u8 {
    if diagnostic.rule.id.starts_with("cli.") {
        2
    } else {
        1
    }
}

/// Runs `jadpo` with `args` (without the program name).
pub fn run(args: &[String], env: &Environment) -> Output {
    if args.first().map(String::as_str) == Some(completion::CALLBACK) {
        let words = match args.get(1).map(String::as_str) {
            Some("--") => &args[2..],
            _ => &args[1..],
        };
        return Output {
            stdout: completion::candidates(words, env.cwd.as_deref()),
            stderr: String::new(),
            code: 0,
            session: None,
        };
    }
    let started = std::time::Instant::now();
    let (json, choice) = presentation(args);
    let (name, reply) = match parse(args) {
        Ok(parsed) => dispatch(parsed, env, json),
        Err(diagnostic) => (None, Reply::Failed(diagnostic)),
    };
    let asked = Asked {
        full: args
            .iter()
            .take_while(|arg| *arg != "--")
            .any(|arg| arg == "--full"),
        started: Some(started),
    };
    finish(name, reply, env, json, choice, &asked)
}

/// What a command's document depends on besides its reply.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asked {
    /// `--full`: everything the short form of a document leaves out.
    pub full: bool,
    /// When the command started, for its `durationMs` (chunk A14); `None`
    /// for what isn't a run of a command, as a session's refusal.
    pub started: Option<std::time::Instant>,
}

/// The document `--json` prints for a command that ended like this: short
/// unless `--full` asks for everything, with how long the command took.
fn document(
    name: Option<&str>,
    data: Option<Json>,
    diagnostics: &[Diagnostic],
    sources: &dyn Sources,
    asked: &Asked,
) -> String {
    let made = if asked.full {
        envelope(name, data, diagnostics, sources)
    } else {
        short_envelope(name, data, diagnostics, sources)
    };
    let made = match asked.started {
        Some(started) => {
            let took = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
            made.with_field_after("ok", "durationMs", Json::Int(took))
        }
        None => made,
    };
    made.to_document()
}

fn finish_report(
    name: Option<&str>,
    report: (Screen, Json, Vec<Diagnostic>, BTreeMap<String, String>),
    env: &Environment,
    json: bool,
    choice: ColorChoice,
    asked: &Asked,
) -> Output {
    let (screen, data, diagnostics, sources) = report;
    let code = diagnostics.iter().map(exit_code).max().unwrap_or(0);
    let stdout = if json {
        document(name, Some(data), &diagnostics, &sources, asked)
    } else {
        screen.render(&Style::detect(env, false, choice, Stream::Stdout))
    };
    Output {
        stdout,
        stderr: String::new(),
        code,
        session: None,
    }
}

pub(crate) fn finish(
    name: Option<&str>,
    reply: Reply,
    env: &Environment,
    json: bool,
    choice: ColorChoice,
    asked: &Asked,
) -> Output {
    let (data, diagnostic, text) = match reply {
        // The session writes everything itself, in the form asked for.
        Reply::Session(Session::Watch(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Watch(args)),
            };
        }
        Reply::Session(Session::Interactive(mut args)) => {
            if let Some(refusal) = crate::interactive::refusal(env, json, choice) {
                return finish(name, Reply::failed(refusal), env, json, choice, asked);
            }
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Interactive(args)),
            };
        }
        Reply::Session(Session::ConfigSet(mut args)) => {
            if json {
                // A prompt has no JSON form: `config check` does the reading.
                let refusal = Diagnostic::new(
                    &rule::CLI_CONFIG_ARGUMENTS,
                    "`jadpo config set` can't write JSON",
                )
                .reason("The value is typed at a prompt, and nothing about it may be printed, so there is no document to write.")
                .next("Leave out `--json`; `jadpo config check --json` lists how each setting stands");
                return Output {
                    stdout: document(name, None, &[refusal], &(), asked),
                    stderr: String::new(),
                    code: 2,
                    session: None,
                };
            }
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::ConfigSet(args)),
            };
        }
        Reply::Session(Session::Matter(mut args)) => {
            args.choice = choice;
            args.json = json;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Matter(args)),
            };
        }
        Reply::Session(Session::Thread(mut args)) => {
            args.choice = choice;
            args.json = json;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Thread(args)),
            };
        }
        Reply::Session(Session::ConfigPush(mut args)) => {
            if json {
                // Its prompts have no JSON form: `--dry-run --json` does
                // the reading.
                let refusal = Diagnostic::new(
                    &rule::CLI_CONFIG_ARGUMENTS,
                    "`jadpo config push` can't write JSON while it asks for values",
                )
                .reason("The values are typed at a prompt, and nothing about them may be printed, so there is no document to write.")
                .next("Leave out `--json`; `jadpo config push --dry-run --json` lists how each setting stands");
                return Output {
                    stdout: document(name, None, &[refusal], &(), asked),
                    stderr: String::new(),
                    code: 2,
                    session: None,
                };
            }
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::ConfigPush(args)),
            };
        }
        Reply::Session(Session::PackageNew(mut args)) => {
            // A prompt has no JSON form: JSON goes where there is no one to ask.
            if json {
                return finish(
                    name,
                    crate::package_new::write(&args, None),
                    env,
                    json,
                    choice,
                    asked,
                );
            }
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::PackageNew(args)),
            };
        }
        Reply::Session(Session::MigrateNew(mut args)) => {
            // A prompt has no JSON form: the document names the purpose to
            // give instead.
            if json {
                return finish(
                    name,
                    Reply::failed(crate::migrate::needs_purpose(&args.suggested)),
                    env,
                    json,
                    choice,
                    asked,
                );
            }
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::MigrateNew(args)),
            };
        }
        Reply::Session(Session::Follow(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Follow(args)),
            };
        }
        Reply::Session(Session::ServiceLogs(mut args)) => {
            args.json = json;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::ServiceLogs(args)),
            };
        }
        Reply::Session(Session::ServiceShell(args)) => {
            // A shell has no JSON form.
            if json {
                return finish(
                    name,
                    Reply::failed(
                        Diagnostic::new(
                            &jadpo_diag::rule::CLI_SERVICES_ARGUMENTS,
                            "`jadpo services shell` opens a terminal, which has no `--json`",
                        )
                        .reason("A shell inside a service is typed into, and `--json` gives one document an agent reads.")
                        .next_for(
                            "Run `jadpo services shell` without `--json`, or `jadpo services logs --json` to read what it wrote",
                            jadpo_diag::Decider::Agent,
                        ),
                    ),
                    env,
                    json,
                    choice,
                    asked,
                );
            }
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::ServiceShell(args)),
            };
        }
        Reply::Session(Session::WatchCode(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::WatchCode(args)),
            };
        }
        Reply::Session(Session::Preview(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Preview(args)),
            };
        }
        Reply::Session(Session::Dev(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Dev(args)),
            };
        }
        Reply::Session(Session::Verifier(mut args)) => {
            args.json = json;
            args.choice = choice;
            return Output {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
                session: Some(Session::Verifier(args)),
            };
        }
        Reply::Session(session) => {
            // A person who starts it by hand learns what it is waiting for;
            // an editor, which pipes standard input, sees nothing.
            let stderr = if env.stdin_terminal {
                let header = Block::header(
                    format!("jadpo {}", name.unwrap_or("lsp")),
                    ["waiting for an editor on standard input", "ctrl-c stops it"],
                );
                Screen::new().with(header).render(&Style::detect(
                    env,
                    false,
                    choice,
                    Stream::Stderr,
                ))
            } else {
                String::new()
            };
            return Output {
                stdout: String::new(),
                stderr,
                code: 0,
                session: Some(session),
            };
        }
        Reply::Pipe(_) if json => {
            let refusal = Diagnostic::new(
                &rule::CLI_CONFIG_GENERATE_REFUSED,
                "`jadpo config generate` can't write JSON",
            )
            .reason("It writes a key and nothing else into a pipe, and a document wrapping one would be kept by whatever reads it.")
            .next_for(
                "Leave out `--json`, and pipe it into your secret manager",
                jadpo_diag::Decider::Human,
            );
            return Output {
                stdout: document(name, None, &[refusal], &(), asked),
                stderr: String::new(),
                code: 2,
                session: None,
            };
        }
        Reply::Pipe(text) => {
            return Output {
                stdout: text,
                stderr: String::new(),
                code: 0,
                session: None,
            };
        }
        Reply::Answered {
            stdout,
            stderr,
            data,
            failed,
        } => {
            let code = u8::from(failed);
            if json {
                return Output {
                    stdout: document(name, Some(data), &[], &(), asked),
                    stderr: String::new(),
                    code,
                    session: None,
                };
            }
            return Output {
                stdout,
                stderr: stderr.render(&Style::detect(env, false, choice, Stream::Stderr)),
                code,
                session: None,
            };
        }
        Reply::Done { text, data } => (Some(data), None, Some(text)),
        Reply::Failed(diagnostic) => (None, Some(*diagnostic), None),
        Reply::Report {
            screen,
            data,
            diagnostics,
            sources,
        } => {
            return finish_report(
                name,
                (screen, data, diagnostics, sources),
                env,
                json,
                choice,
                asked,
            );
        }
    };
    let code = diagnostic.as_ref().map_or(0, exit_code);
    if json {
        let diagnostics: Vec<Diagnostic> = diagnostic.into_iter().collect();
        return Output {
            stdout: document(name, data, &diagnostics, &(), asked),
            stderr: String::new(),
            code,
            session: None,
        };
    }
    let mut output = Output {
        stdout: String::new(),
        stderr: String::new(),
        code,
        session: None,
    };
    match text {
        Some(Text::Raw(text)) => output.stdout = text,
        Some(Text::Screen(screen)) => {
            output.stdout = screen.render(&Style::detect(env, false, choice, Stream::Stdout))
        }
        None => {}
    }
    if let Some(diagnostic) = diagnostic {
        // A command-line mistake is not a result, so it goes to stderr;
        // `--json` keeps everything on stdout.
        let screen = Screen::new().with(Block::diagnostic(&diagnostic, &()));
        output.stderr = screen.render(&Style::detect(env, false, choice, Stream::Stderr));
    }
    output
}

/// The live line a slow command shows on stderr while it works: `check`
/// and `test` (not `--watch`, which draws its own, nor `--help` or
/// `--json`), and only where stderr animates.
pub fn spinner(args: &[String], env: &Environment) -> jadpo_term::Spinner {
    let (json, choice) = presentation(args);
    let style = Style::detect(env, json, choice, Stream::Stderr);
    let mut words = args.iter().take_while(|arg| *arg != "--").peekable();
    let mut command = None;
    let mut action = None;
    let mut quiet = json;
    while let Some(arg) = words.next() {
        match arg.as_str() {
            "--color" => {
                words.next_if(|value| ColorChoice::parse(value).is_some());
            }
            "--watch" | "--help" | "-h" => quiet = true,
            word if !word.starts_with('-') && command.is_none() => {
                command = table::find(word).map(|command| command.name);
            }
            word if !word.starts_with('-') && action.is_none() => action = Some(word.to_string()),
            _ => {}
        }
    }
    let doing = match (command, action.as_deref()) {
        (Some("test"), _) => "Running tests",
        (Some("check"), _) => "Checking",
        // Each step in turn, which says its own words (chunk T5).
        (Some("ci"), None) => "Running CI",
        // Checking, then building the before side once per commit (chunk V2).
        (Some("approval"), _) => "Checking",
        // Then making the worktree and the report, which it says (chunk U2).
        (Some("review"), _) => "Fetching the pull request",
        // Checking, writing the Rust, then cargo (chunk 8.1o).
        (Some("build"), _) => "Building",
        // Rebuilding each event's commit once (chunk E0e); not while text
        // is pasted at its prompt.
        (Some("incident"), Some(_)) => "Reading the events",
        // A backfill's batches say how far they have got (chunk 5.6b).
        (Some("migrate"), Some("apply")) => "Applying migrations",
        // Against a deployment it waits for the app's tick (chunk 6.2d).
        (Some("schedules"), Some("run")) => "Running the schedule",
        // Each record sent says how far it has got (chunk C4b).
        (Some("search"), Some("reindex")) => "Rebuilding the index",
        // A schedule's run retried waits for the app's tick (chunk 6.12).
        (Some("deliveries"), Some("retry" | "resolve")) => "Acting on it",
        // Without a radio it looks for border routers, which it then says
        // (chunk MT15); `dataset fetch` has a line of its own.
        (Some("thread"), None) => "Asking the app",
        _ => "",
    };
    if quiet || doing.is_empty() {
        return jadpo_term::Spinner::start(&Style::new(jadpo_term::Mode::Plain), "");
    }
    let spinner = jadpo_term::Spinner::start(&style, doing);
    if let Ok(mut live) = LIVE.lock() {
        *live = Some(spinner.words());
    }
    if let Ok(mut far) = FAR.lock() {
        *far = Some(spinner.progress());
    }
    NOTED.store(!style.animate, std::sync::atomic::Ordering::Relaxed);
    spinner
}

/// How far the live line's step has got, when it shows one.
static FAR: std::sync::Mutex<Option<jadpo_term::Progress>> = std::sync::Mutex::new(None);

/// Whether the running command's long steps are each a line on stderr: a
/// command with a live line where stderr doesn't animate (piped, `CI`).
static NOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A long step starting that people waiting should know of (`jadpo build`
/// fetching its toolchain, chunk 9.2c): the live line's words where it
/// animates, else a line on stderr, as append-only output is; nothing
/// under `--json`.
pub(crate) fn announce(words: &str) {
    say(words);
    if NOTED.load(std::sync::atomic::Ordering::Relaxed) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "{words}");
    }
}

/// Shows how far the live line's step has got, `done` of `total`, as a
/// bar; `None` takes the bar away.
pub(crate) fn progress(far: Option<(u64, u64)>) {
    let shared = FAR.lock().ok().and_then(|shared| shared.clone());
    if let Some(shared) = shared
        && let Ok(mut now) = shared.lock()
    {
        *now = far;
    }
}

/// What the running command's live line says, when it shows one.
static LIVE: std::sync::Mutex<Option<std::sync::Arc<std::sync::Mutex<String>>>> =
    std::sync::Mutex::new(None);

/// Changes what the live line says, when there is one: how far a slow
/// step has got.
pub(crate) fn say(words: &str) {
    let live = LIVE.lock().ok().and_then(|live| live.clone());
    if let Some(live) = live
        && let Ok(mut now) = live.lock()
    {
        *now = words.to_string();
    }
}

/// `--json` and `--color` read before anything else, so even a mistake on
/// the command line is reported in the form that was asked for.
pub(crate) fn presentation(args: &[String]) -> (bool, ColorChoice) {
    let mut json = false;
    let mut choice = ColorChoice::Auto;
    let mut words = args.iter().take_while(|arg| *arg != "--").peekable();
    while let Some(arg) = words.next() {
        if arg == "--json" {
            json = true;
        } else if let Some(value) = arg.strip_prefix("--color=") {
            choice = ColorChoice::parse(value).unwrap_or(choice);
        } else if arg == "--color"
            && let Some(value) = words.peek().and_then(|value| ColorChoice::parse(value))
        {
            choice = value;
        }
    }
    (json, choice)
}

#[derive(Debug)]
struct Parsed {
    command: Option<&'static Command>,
    arguments: Vec<String>,
    flags: Vec<&'static str>,
    values: Vec<(&'static str, String)>,
    help: bool,
    version: bool,
}

/// The flag of `command` called `name` that takes a value.
fn value_flag(command: Option<&'static Command>, name: &str) -> Option<&'static Flag> {
    command?
        .flags
        .iter()
        .find(|flag| flag.name == name && flag.value.is_some())
}

fn parse(args: &[String]) -> Result<Parsed, Box<Diagnostic>> {
    let mut words: Vec<String> = Vec::new();
    let mut flags: Vec<(String, Option<String>)> = Vec::new();
    let mut rest = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if rest || !arg.starts_with('-') || arg == "-" {
            words.push(arg.clone());
        } else if arg == "--" {
            rest = true;
        } else {
            let (name, value) = match arg.split_once('=') {
                Some((name, value)) => (name.to_string(), Some(value.to_string())),
                None => (arg.clone(), None),
            };
            let name = if name == "-h" {
                "--help".to_string()
            } else {
                name
            };
            let current = words.first().and_then(|word| table::find(word));
            let value = match value {
                None if name == "--color"
                    && args.get(i).is_some_and(|next| !next.starts_with('-')) =>
                {
                    i += 1;
                    Some(args[i - 1].clone())
                }
                // A command's own flag that takes a value takes the next
                // word whatever it is, so `--name "-1 is rejected"` works.
                None if value_flag(current, &name).is_some() && i < args.len() => {
                    i += 1;
                    Some(args[i - 1].clone())
                }
                value => value,
            };
            flags.push((name, value));
        }
    }
    let command = match words.first() {
        Some(word) => Some(table::find(word).ok_or_else(|| Box::new(unknown_command(word)))?),
        None => None,
    };
    let mut parsed = Parsed {
        command,
        arguments: words.into_iter().skip(1).collect(),
        flags: Vec::new(),
        values: Vec::new(),
        help: false,
        version: false,
    };
    for (name, value) in flags {
        match (name.as_str(), value) {
            ("--json", None) => {}
            // Read by the commands that shorten what they report.
            ("--full", None) => parsed.flags.push("--full"),
            ("--help", None) => parsed.help = true,
            ("--version", None) if command.is_none() => parsed.version = true,
            ("--color", Some(value)) => {
                if ColorChoice::parse(&value).is_none() {
                    return Err(Box::new(bad_color(&value)));
                }
            }
            ("--color", None) => return Err(Box::new(missing_color())),
            (name, None)
                if let Some(flag) = command.and_then(|command| {
                    command
                        .flags
                        .iter()
                        .find(|flag| flag.name == name && flag.value.is_none())
                }) =>
            {
                parsed.flags.push(flag.name);
            }
            (name, Some(value)) if let Some(flag) = value_flag(command, name) => {
                if let (Some(command), Some((_, first))) = (
                    command,
                    parsed.values.iter().find(|(given, _)| *given == flag.name),
                ) && !REPEATABLE.contains(&(command.name, flag.name))
                {
                    return Err(Box::new(repeated_value(command, flag, first, &value)));
                }
                parsed.values.push((flag.name, value));
            }
            (name, None)
                if let (Some(command), Some(flag)) = (command, value_flag(command, name)) =>
            {
                return Err(Box::new(missing_value(command, flag, &parsed.arguments)));
            }
            (name, _)
                if let Some(planned) =
                    command.and_then(|command| table::planned(command.name, name)) =>
            {
                return Err(Box::new(not_built_flag(planned)));
            }
            (_, value) => {
                let written = value.map_or_else(|| name.clone(), |value| format!("{name}={value}"));
                return Err(Box::new(unknown_flag(&written, &name, command)));
            }
        }
    }
    Ok(parsed)
}

fn dispatch(parsed: Parsed, env: &Environment, json: bool) -> (Option<&'static str>, Reply) {
    let Some(command) = parsed.command else {
        if parsed.version && !parsed.help {
            let version = table::find("version").expect("version is built");
            return (
                Some(version.name),
                (version.run)(&Call {
                    arguments: Vec::new(),
                    flags: Vec::new(),
                    values: Vec::new(),
                    cwd: env.cwd.clone(),
                    environment: env.clone(),
                    json,
                }),
            );
        }
        return (Some("help"), help::reference());
    };
    if parsed.help {
        // `jadpo help <command> --help` explains the command it names.
        let target = match (command.name, parsed.arguments.first()) {
            ("help", Some(word)) => match (table::find(word), jadpo_diag::find(word)) {
                (Some(target), _) => target,
                (None, Some(rule)) => return (Some("help"), help::rule(rule)),
                (None, None) => return (Some("help"), Reply::failed(unknown_topic(word))),
            },
            _ => command,
        };
        return (Some("help"), help::command(target));
    }
    // `jadpo package search <words>` takes as many words as it is given,
    // `jadpo domain split` as many declarations, and `jadpo pages check` as
    // many addresses.
    let any_words = (command.name == "package"
        && parsed.arguments.first().map(String::as_str) == Some("search"))
        || (command.name == "domain"
            && parsed.arguments.first().map(String::as_str) == Some("split"))
        || (command.name == "pages"
            && parsed.arguments.first().map(String::as_str) == Some("check"))
        // `jadpo help topic <id>`: a topic, by its ID.
        || (command.name == "help"
            && parsed.arguments.first().map(String::as_str) == Some("topic")
            && parsed.arguments.len() == 2)
        // `jadpo thread` refuses a word too many itself, without repeating
        // it: it may be a one-time code.
        || command.name == "thread";
    // `jadpo dev` answers a word it doesn't have itself, however many follow
    // it: what would be kept of them here is no command.
    let unknown_dev_word =
        command.name == "dev" && parsed.arguments.first().map(String::as_str) != Some("token");
    if parsed.arguments.len() > command.arguments.len() && !any_words && !unknown_dev_word {
        return (
            Some(command.name),
            Reply::failed(too_many(command, &parsed.arguments)),
        );
    }
    (
        Some(command.name),
        (command.run)(&Call {
            arguments: parsed.arguments,
            flags: parsed.flags,
            values: parsed.values,
            cwd: env.cwd.clone(),
            environment: env.clone(),
            json,
        }),
    )
}

/// `a`, `a or b`, `a, b or c`.
pub fn either(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} or {last}", init.join(", ")),
    }
}

/// `a and b`, `a, b and c`.
pub fn both(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

pub fn quoted(items: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    items
        .into_iter()
        .map(|item| format!("`{}`", item.as_ref()))
        .collect()
}

pub fn unknown_command(word: &str) -> Diagnostic {
    let diagnostic = Diagnostic::new(
        &rule::CLI_UNKNOWN_COMMAND,
        format!("`{word}` isn't a jadpo command"),
    );
    match nearest(word, table::all_names()) {
        Some(near) => diagnostic
            .reason(format!(
                "Jadpo has no command with this name. Did you mean `{near}`?"
            ))
            .next(format!("Use `{near}` instead of `{word}`")),
        None => diagnostic
            .reason("Jadpo has no command with this name.")
            .next("Run `jadpo help` to see every command"),
    }
}

/// What `jadpo help <word>` explains: a command, or a rule by its id
/// (`import.unused`), whose page it prints. A word with a `.` is taken
/// for a rule.
pub fn unknown_topic(word: &str) -> Diagnostic {
    if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        return unknown_type(word);
    }
    if word.contains('-') {
        return unknown_docs_topic(word);
    }
    if !word.contains('.') {
        return unknown_command(word);
    }
    let diagnostic = Diagnostic::new(
        &rule::CLI_UNKNOWN_COMMAND,
        format!("`{word}` isn't a jadpo command or rule"),
    );
    match nearest(word, jadpo_diag::CATALOGUE.iter().map(|rule| rule.id)) {
        Some(near) => diagnostic
            .reason(format!(
                "`jadpo help` explains a command, or a rule by the id on an error's `rule:` line. Did you mean `{near}`?"
            ))
            .next(format!("Use `{near}` instead of `{word}`")),
        None => diagnostic
            .reason("`jadpo help` explains a command, or a rule by the id on an error's `rule:` line.")
            .next("Copy the id from the error's `rule:` line"),
    }
}

/// `jadpo help topic <id>` naming no topic of the area pages, or none.
pub fn unknown_docs_topic(id: &str) -> Diagnostic {
    let reason = "`jadpo help topic <id>` prints a topic of the language pages by its ID, as `jadpo explain` lists them and a topic's page declares it.";
    if id.is_empty() {
        return Diagnostic::new(
            &rule::CLI_HELP_ARGUMENTS,
            "`jadpo help topic` needs a topic's ID",
        )
        .reason(reason)
        .next("Add the topic's ID, such as `jadpo help topic lifecycle`");
    }
    let diagnostic = Diagnostic::new(
        &rule::CLI_HELP_ARGUMENTS,
        format!("`{id}` isn't a docs topic"),
    );
    let topics = crate::help::topics();
    match nearest(id, topics.iter().map(|topic| topic.id.as_str())) {
        Some(near) => diagnostic
            .reason(format!("{reason} Did you mean `{near}`?"))
            .next(format!("Run `jadpo help topic {near}`")),
        None => diagnostic
            .reason(reason)
            .next("Run `jadpo explain` in your app to see the topics it uses"),
    }
}

/// A word that looks like a type's name but isn't a standard type's.
fn unknown_type(word: &str) -> Diagnostic {
    let diagnostic = Diagnostic::new(
        &rule::CLI_UNKNOWN_COMMAND,
        format!("`{word}` isn't a jadpo command, rule or standard type"),
    );
    if matches!(word, "Bool" | "Int" | "Decimal" | "Text" | "Bytes") {
        return diagnostic
            .reason(format!(
                "`{word}` is built into the language and is what you build your own types from, so it has no page of its own."
            ))
            .next("Read https://jadpo.dev/docs/built-in-types");
    }
    let names = jadpo_std::standard::STANDARD_TYPES
        .iter()
        .map(|entry| entry.name);
    match nearest(word, names) {
        Some(near) => diagnostic
            .reason(format!(
                "`jadpo help` explains a command, a rule or a standard type. Did you mean `{near}`?"
            ))
            .next(format!("Use `{near}` instead of `{word}`")),
        None => diagnostic
            .reason("`jadpo help` explains a command, a rule or a standard type.")
            .next("Run `jadpo help types` to list every standard type"),
    }
}

fn unknown_flag(written: &str, name: &str, command: Option<&Command>) -> Diagnostic {
    let flags = GLOBAL_FLAGS
        .iter()
        .chain(command.map_or(&[][..], |command| command.flags))
        .map(|flag| flag.name);
    let (message, subject, help) = match command {
        Some(command) => (
            format!("`{written}` isn't a flag of `jadpo {}`", command.name),
            format!("`jadpo {}`", command.name),
            format!("Run `jadpo {} --help` to see every flag", command.name),
        ),
        None => (
            format!("`{written}` isn't a jadpo flag"),
            "Jadpo".to_string(),
            "Run `jadpo --help` to see every flag".to_string(),
        ),
    };
    let diagnostic = Diagnostic::new(&rule::CLI_UNKNOWN_FLAG, message);
    match nearest(name, flags) {
        Some(near) => diagnostic
            .reason(format!(
                "{subject} has no flag with this name. Did you mean `{near}`?"
            ))
            .next(format!("Use `{near}` instead of `{written}`")),
        None => diagnostic
            .reason(format!("{subject} has no flag with this name."))
            .next(help),
    }
}

/// A decided flag that isn't built yet.
fn not_built_flag(planned: &table::Planned) -> Diagnostic {
    Diagnostic::new(
        &rule::TOOLCHAIN_NOT_BUILT_YET,
        format!("{} aren't built yet", planned.what),
    )
    .reason(planned.reason)
    .next(format!(
        "Leave out `{}`; `jadpo {} --help` lists what is built",
        planned.name, planned.command
    ))
}

/// The flags that take a value and may be given again, each by its
/// command: every value counts ([`Call::all`]).
const REPEATABLE: &[(&str, &str)] = &[("config", "--reset"), ("config", "--set")];

/// A flag that takes one value, given more than once: which one was meant
/// can't be known, so neither is guessed.
fn repeated_value(command: &Command, flag: &Flag, first: &str, second: &str) -> Diagnostic {
    Diagnostic::new(
        command.arguments_rule,
        format!("`{}` is given more than once", flag.name),
    )
    .reason(format!(
        "`{}` takes one value, and this command line gives it `{first}` and then `{second}`.",
        flag.name
    ))
    .next(format!("Keep one `{}`", flag.name))
}

/// What a flag's value is called in a sentence: "some text", "a number".
fn value_noun(placeholder: &str) -> String {
    match placeholder {
        "text" => "some text".to_string(),
        "n" => "a number".to_string(),
        "url" => "a URL".to_string(),
        "json" => "some JSON".to_string(),
        word if word.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("an {word}"),
        word => format!("a {word}"),
    }
}

/// A flag that takes a value, last on the command line. The next step
/// repeats the words before it, so `jadpo migrate apply --url` is told to
/// run `jadpo migrate apply --url <url>`, not a command that has no
/// `apply`.
fn missing_value(command: &Command, flag: &Flag, arguments: &[String]) -> Diagnostic {
    let placeholder = flag.value.unwrap_or("value");
    let noun = value_noun(placeholder);
    let values: Vec<String> = flag
        .values
        .iter()
        .map(|value| value.name.to_string())
        .collect();
    let takes = if values.is_empty() {
        noun.clone()
    } else {
        either(&quoted(&values))
    };
    let reason = format!(
        "`{}` takes {takes} after it, and nothing follows it.",
        flag.name
    );
    let run = std::iter::once(format!("jadpo {}", command.name))
        .chain(arguments.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    Diagnostic::new(
        command.arguments_rule,
        format!("`{}` needs {noun}", flag.name),
    )
    .reason(reason)
    .next(format!(
        "Give it after the flag: `{run} {} <{placeholder}>`",
        flag.name
    ))
}

fn color_values() -> (String, String) {
    let names = quoted(COLORS.iter().map(|value| value.name));
    let flags = quoted(COLORS.iter().map(|value| format!("--color={}", value.name)));
    (either(&names), either(&flags))
}

fn bad_color(value: &str) -> Diagnostic {
    let (names, flags) = color_values();
    let diagnostic = Diagnostic::new(
        &rule::CLI_PRESENTATION_ARGUMENTS,
        format!("`{value}` isn't a colour setting"),
    );
    match nearest(value, COLORS.iter().map(|value| value.name)) {
        Some(near) => diagnostic
            .reason(format!("`--color` takes {names}. Did you mean `{near}`?"))
            .next(format!("Use `--color={near}`")),
        None => diagnostic
            .reason(format!("`--color` takes {names}."))
            .next(format!("Use {flags}")),
    }
}

fn missing_color() -> Diagnostic {
    let (names, flags) = color_values();
    Diagnostic::new(&rule::CLI_PRESENTATION_ARGUMENTS, "`--color` needs a value")
        .reason(format!("`--color` takes {names}."))
        .next(format!("Use {flags}"))
}

fn too_many(command: &Command, arguments: &[String]) -> Diagnostic {
    let takes = match command.arguments.len() {
        0 => "takes no arguments".to_string(),
        1 => "takes one argument".to_string(),
        n => format!("takes {n} arguments"),
    };
    let kept: Vec<&str> = arguments
        .iter()
        .take(command.arguments.len())
        .map(String::as_str)
        .collect();
    let run = std::iter::once(format!("jadpo {}", command.name))
        .chain(kept.iter().map(|word| word.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    Diagnostic::new(
        command.arguments_rule,
        format!("`jadpo {}` {takes}", command.name),
    )
    .reason(format!("It was given `{}`.", arguments.join(" ")))
    .next(format!("Run `{run}`"))
}
