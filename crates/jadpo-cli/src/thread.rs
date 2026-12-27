//! `jadpo thread` (area 14, "`jadpo thread`"; area 11, "Through a border
//! router on your network"; chunk MT10): `dataset fetch <setting>` reads a
//! Thread network's dataset from its border router with the one-time code
//! its app shows ([`jadpo_matter::border_router`]). The rest, the running
//! app's radio and network, comes with the radio, and is
//! `toolchain.not_built_yet` until then.
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, run unattended, so its assumptions are marked):
//!
//! - *Job.* Someone standing by a border router, its app open on their
//!   phone at a code that lasts a few minutes, wants the network's
//!   credentials in one setting so new devices can join. Mode: set up,
//!   once a network. What keeps the network safe is that neither the code
//!   nor the dataset is on any screen, in any argument or in any log, and
//!   that one mistake costs one of the border router's few tries.
//! - *Refused before it looks:* no terminal, a setting that isn't a
//!   `Matter.ThreadDataset`, `--stdout` at a terminal or with `--json`, and
//!   a setting that has a value (`cli.config_generate_refused`, as
//!   `--generate` and `fabric new` refuse it: another dataset is another
//!   network), so a code is never spent on a run that can't end well.
//! - *Then* the command header, the search, a spinner while it lasts, and
//!   `✓ Found  <name>`; the hidden prompt, which collapses to `✓ One-time
//!   code  hidden`; the session, a spinner again; and the outcome. The
//!   search comes first because a border router is only there to be found
//!   while its app shows a code, so finding none says what to do before
//!   anything is typed (assumption). All of it is on stderr; stdout has the
//!   outcome, or with `--stdout` the setting's text alone.
//! - *Done* names the setting's variable and file, never the value, then
//!   `✓ fetched  home_thread_dataset · <name> · in 2.1 s`, and the one hint,
//!   `→ jadpo config check  says it is set`. Nothing of the dataset is
//!   shown, the network's name included (assumption: the setting is a
//!   secret, and which parts of one aren't is a judgement no screen should
//!   make).
//! - *States.* None found: turn the code on in the border router's app
//!   first. Several: their names, and `--border-router`; Jadpo never picks,
//!   since a code offered to the wrong one is a try lost. The one named
//!   isn't there: those that are. The code refused: once, by name, with
//!   nothing written. A code no border router shows, such as nine digits
//!   whose check digit is wrong: refused here, before it costs a try. The
//!   border router silent, gone, or answering what it shouldn't: which.
//!   A border router's name is a stranger's text: without control
//!   characters, and never in a command to copy.
//!
//! ```text
//! $ jadpo thread dataset fetch home_thread_dataset
//! jadpo thread dataset fetch · home_thread_dataset
//! ✓ Found Example Border Router #1A2B
//! ✓ One-time code  hidden
//!   setting   HOME_THREAD_DATASET in .env.local
//!
//! ✓ fetched  home_thread_dataset · Example Border Router #1A2B · in 2.1 s
//!
//! → jadpo config check  says it is set
//! ```

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_interp::Prepared;
use jadpo_matter::border_router::{self, CodeError, Found, OneTimeCode, Refusal};
use jadpo_runtime::config::Variables as _;
use jadpo_term::{
    Block, ColorChoice, Environment, Fact, Json, Outcome, Screen, Spinner, Stream, Style, Token,
};
use zeroize::Zeroizing;

use crate::config::{Layered, SetArgs};
use crate::fmt::project_not_found;
use crate::local;
use crate::matter_devices::{Ran, given_flags};
use crate::migrate::blocked;
use crate::run::{Call, Reply, Session};

/// What `jadpo thread` does.
pub const COMMANDS: &[crate::table::Value] = &[crate::table::Value {
    name: "dataset",
    description: "Read a border router's dataset",
}];

/// What a `jadpo thread dataset fetch` session works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchArgs {
    pub root: PathBuf,
    pub setting: String,
    pub variable: String,
    /// The border router `--border-router` names.
    pub router: Option<String>,
    /// Whether the dataset goes to stdout, for a pipe, and to no file.
    pub stdout: bool,
    pub json: bool,
    pub choice: ColorChoice,
}

/// `jadpo thread …`.
pub fn thread(call: &Call) -> Reply {
    let words: Vec<&str> = call.arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["dataset", "fetch", setting] => fetch(call, setting),
        ["dataset", "fetch"] => Reply::failed(arguments(
            "`jadpo thread dataset fetch` needs the setting",
            "It writes the network's dataset to one `Matter.ThreadDataset` setting of `config { }`, so it needs to know which.",
            "Run `jadpo thread dataset fetch <setting>`",
        )),
        ["dataset", "fetch", setting, ..] => Reply::failed(arguments(
            "`jadpo thread dataset fetch` takes one setting",
            "The one-time code is asked for at a hidden prompt, since a code in an argument stays in the shell's history.",
            &format!("Run `jadpo thread dataset fetch {setting}` and type the code when asked"),
        )),
        ["dataset"] => Reply::failed(arguments(
            "`jadpo thread dataset` needs an action",
            "It reads a border router's dataset, `fetch <setting>`.",
            "Run `jadpo thread dataset fetch <setting>`",
        )),
        ["dataset", other, ..] => Reply::failed(arguments(
            &format!("`{other}` isn't something `jadpo thread dataset` does"),
            "It reads a border router's dataset, `fetch <setting>`.",
            "Run `jadpo thread dataset fetch <setting>`",
        )),
        [] => Reply::failed(
            Diagnostic::new(
                &rule::TOOLCHAIN_NOT_BUILT_YET,
                "`jadpo thread` can't show the app's radio and network yet",
            )
            .reason("It comes with a Thread radio of Jadpo's own; `jadpo thread dataset fetch` is built.")
            .next_for(
                "Run `jadpo matter devices` to see the devices behind your border routers",
                Decider::Agent,
            ),
        ),
        [other, ..] => Reply::failed(arguments(
            &format!("`{other}` isn't something `jadpo thread` does"),
            "It reads a border router's dataset, `dataset fetch <setting>`.",
            "Run `jadpo thread dataset fetch <setting>`",
        )),
    }
}

fn arguments(message: &str, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::CLI_THREAD_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

/// `jadpo thread dataset fetch <setting>`: everything that can be refused
/// before a code is typed.
fn fetch(call: &Call, setting: &str) -> Reply {
    let command = format!("jadpo thread dataset fetch {setting}");
    if let Some(given) =
        given_flags(call).find(|given| !["--border-router", "--stdout"].contains(given))
    {
        return Reply::failed(arguments(
            &format!("`jadpo thread dataset fetch` takes no `{given}`"),
            "It takes `--border-router` and `--stdout`.",
            &format!("Run `{command}` without `{given}`"),
        ));
    }
    let stdout = call.flag("--stdout");
    if stdout && call.json {
        return Reply::failed(arguments(
            "`jadpo thread dataset fetch --stdout` can't write JSON",
            "It writes the dataset and nothing else into a pipe, and a document wrapping it would be kept by whatever reads it.",
            "Leave out `--json`, and pipe it into your secret manager",
        ));
    }
    if stdout && call.environment.stdout_terminal {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_GENERATE_REFUSED,
                "`jadpo thread dataset fetch --stdout` writes a network's key, and this is a terminal",
            )
            .reason("Whoever has the dataset can join the network; on a screen it reaches scrollback, screen shares and a coding agent's context, so `--stdout` writes it only into a pipe.")
            .next_for(
                format!(
                    "Pipe it into your secret manager, `{command} --stdout | <your secret manager>`, or leave out `--stdout` to keep it in `{}`",
                    local::FILE
                ),
                Decider::Human,
            ),
        );
    }
    let router = call.value("--border-router").map(str::to_string);
    if router.as_deref().is_some_and(|name| name.trim().is_empty()) {
        return Reply::failed(arguments(
            "`--border-router` names no border router",
            "It takes the name a border router gives itself on the network.",
            &format!("Run `{command}` alone, which lists those that take a code"),
        ));
    }
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("thread");
    };
    let loaded = jadpo_db::load(&root);
    if let Err(problems) = Prepared::load(&loaded.db, loaded.project) {
        return blocked(&loaded, &cwd, problems, "thread stopped");
    }
    let variable = match dataset_setting(&loaded, setting) {
        Ok(variable) => variable,
        Err(problem) => return Reply::failed(*problem),
    };
    if !stdout && let Err(problem) = unset(&root, &call.environment, &variable) {
        return Reply::failed(*problem);
    }
    if !call.environment.stdin_terminal {
        return Reply::failed(
            arguments(
                "`jadpo thread dataset fetch` needs a terminal",
                "The one-time code is typed at a hidden prompt, never given as an argument or piped in, so it can't land in shell history, a log or a chat.",
                "",
            )
            .next_for(
                format!("Run `{command}` yourself in a terminal"),
                Decider::Human,
            ),
        );
    }
    Reply::Session(Session::Thread(Box::new(FetchArgs {
        root,
        setting: setting.to_string(),
        variable,
        router,
        stdout,
        json: call.json,
        choice: ColorChoice::Auto,
    })))
}

/// The variable of `setting`, a `Matter.ThreadDataset` setting of the
/// project's, or why it isn't one.
fn dataset_setting(loaded: &jadpo_db::Loaded, setting: &str) -> Result<String, Box<Diagnostic>> {
    use jadpo_check::types::{Prim, TypeView};
    let lookup = jadpo_check::lookups::Lookup::new(&loaded.db, loaded.project);
    let model = jadpo_check::config::config(&loaded.db, loaded.project);
    let holds = |ty| lookup.base_prim(ty) == Some(Prim::MatterThreadDataset);
    if let Some(found) = model.setting(setting) {
        if holds(&found.ty) {
            return Ok(found.variable.clone());
        }
        return Err(Box::new(arguments(
            &format!("`{setting}` isn't a `Matter.ThreadDataset` setting"),
            &format!(
                "`jadpo thread dataset fetch` writes a network's dataset to a setting of type `Matter.ThreadDataset`; `{setting}` is `{}`.",
                found.ty
            ),
            "Name the setting the Matter connection's `thread:` reads its `dataset:` from",
        )));
    }
    let datasets: Vec<String> = model
        .settings
        .iter()
        .filter(|found| holds(&found.ty))
        .map(|found| found.name.clone())
        .collect();
    Err(Box::new(match datasets.first() {
        None => arguments(
            &format!("`{setting}` isn't a setting"),
            "The project declares no `Matter.ThreadDataset` setting.",
            "Declare one in `config.jadpo`, such as `home_thread_dataset: Matter.ThreadDataset`, and read it from the connection's `thread: { dataset: }`",
        ),
        Some(first) => arguments(
            &format!("`{setting}` isn't a setting"),
            &format!(
                "The project's `Matter.ThreadDataset` settings are {}.",
                crate::run::both(&crate::run::quoted(datasets.iter()))
            ),
            &format!("Use `{first}`"),
        ),
    }))
}

/// Refuses a setting that has a value: another dataset may be another
/// network, and its devices would stay on the one the value holds.
fn unset(root: &Path, env: &Environment, variable: &str) -> Result<(), Box<Diagnostic>> {
    if Layered::new(root, env)?.variable(variable).is_none() {
        return Ok(());
    }
    Err(Box::new(
        Diagnostic::new(
            &rule::CLI_CONFIG_GENERATE_REFUSED,
            format!(
                "`{variable}` already has a value, so `jadpo thread dataset fetch` leaves it alone"
            ),
        )
        .reason("Another dataset may be another Thread network: every device on the one this holds would stay on it, and a lost dataset can't be made again.")
        .next_for(
            format!(
                "Keep it to stay on its network; to read the dataset again, after its key or channel changed, move its value somewhere safe, remove `{variable}` from `{}`, and run this again",
                local::FILE
            ),
            Decider::Human,
        ),
    ))
}

/// Runs a `jadpo thread dataset fetch` session: the search, the prompt and
/// the reading; the exit code.
pub fn serve(args: &FetchArgs, env: &Environment) -> u8 {
    let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
    let mut err = std::io::stderr();
    let end = |ran: Ran| {
        // With `--stdout` this is the dataset.
        let stdout = Zeroizing::new(ran.stdout);
        let _ = std::io::stderr().write_all(ran.stderr.as_bytes());
        let _ = std::io::stdout().write_all(stdout.as_bytes());
        ran.code
    };
    let header = Screen::new().with(Block::header(
        "jadpo thread dataset fetch",
        [args.setting.clone()],
    ));
    let _ = err.write_all(header.render(&err_style).as_bytes());

    let spinner = Spinner::start(&err_style, "Looking for border routers that take a code");
    let found = border_router::find(args.router.as_deref());
    spinner.finish();
    let router = match chosen(args, found) {
        Ok(router) => router,
        Err(problem) => return end(failed(args, env, &problem)),
    };
    let _ = err.write_all(status(&err_style, format!("Found {}", router.name)).as_bytes());

    let paint = |token: Token, text: &str| token.painted(text, &err_style);
    let typed = crate::config::read_value(true, || {
        let _ = write!(
            err,
            "{} One-time code {}  ",
            paint(Token::Accent, "?"),
            paint(Token::Muted, "hidden")
        );
        let _ = err.flush();
    })
    .map(Zeroizing::new);
    let _ = writeln!(err);
    let typed = match typed {
        Ok(typed) => typed,
        Err(why) => {
            let problem = Diagnostic::new(
                &rule::THREAD_FETCH_FAILED,
                "The prompt for the one-time code failed",
            )
            .reason(why)
            .next_for(
                format!(
                    "Run `jadpo thread dataset fetch {}` again in a terminal that can hide what you type",
                    args.setting
                ),
                Decider::Human,
            );
            return end(failed(args, env, &problem));
        }
    };
    let _ = err.write_all(status(&err_style, "One-time code  hidden".to_string()).as_bytes());

    let spinner = Spinner::start(&err_style, "Reading its dataset");
    let ran = fetch_with(args, &router, &typed, env);
    spinner.finish();
    end(ran)
}

fn status(style: &Style, text: String) -> String {
    Screen::new()
        .with(Block::Status {
            outcome: Outcome::Success,
            text,
            rows: Vec::new(),
        })
        .render(style)
}

/// The border router to ask: the one named, or the one there is.
pub fn chosen(
    args: &FetchArgs,
    found: Result<Vec<Found>, String>,
) -> Result<Found, Box<Diagnostic>> {
    let command = format!("jadpo thread dataset fetch {}", args.setting);
    let unavailable = |message: String, reason: String, next: String| {
        Box::new(
            Diagnostic::new(&rule::THREAD_BORDER_ROUTER_UNAVAILABLE, message)
                .reason(reason)
                .next_for(next, Decider::Human),
        )
    };
    let mut found = found.map_err(|why| {
        unavailable(
            "Jadpo couldn't look for border routers on this machine's network".to_string(),
            format!("{why}."),
            format!(
                "Connect this machine to the border router's network, then run `{command}` again"
            ),
        )
    })?;
    let show = "Ask for a one-time code in the border router's own app";
    if found.is_empty() {
        return Err(unavailable(
            "No border router on this network takes a one-time code now".to_string(),
            "A border router is only there to be found while its own app shows a code, which lasts a few minutes, and only on the network it is on.".to_string(),
            format!("{show}, then run `{command}` on the same network while the code is shown"),
        ));
    }
    let names: Vec<&str> = found.iter().map(|one| one.name.as_str()).collect();
    let listed = listed(&names);
    if let Some(named) = &args.router {
        return match found.iter().position(|one| one.is(named)) {
            Some(at) => Ok(found.swap_remove(at)),
            None => Err(unavailable(
                "No border router with that name takes a one-time code now".to_string(),
                format!("Those that do are {listed}, by the names they give themselves."),
                format!("{show}, then run `{command}` again, naming it as it is named here"),
            )),
        };
    }
    if found.len() > 1 {
        return Err(unavailable(
            format!("{} border routers take a one-time code now", found.len()),
            format!(
                "They are {listed}, and only one of them shows your code. Each takes only a few tries, so Jadpo doesn't guess."
            ),
            format!(
                "Run `{command} --border-router <name>`, naming the one whose app shows the code"
            ),
        ));
    }
    Ok(found.swap_remove(0))
}

/// `names` in a sentence, eight of them at most.
fn listed(names: &[&str]) -> String {
    const SHOWN: usize = 8;
    let mut quoted = crate::run::quoted(names.iter().take(SHOWN));
    if let Some(more) = names.len().checked_sub(SHOWN).filter(|more| *more > 0) {
        quoted.push(format!("{more} more"));
    }
    crate::run::both(&quoted)
}

/// Reads `router`'s dataset with the code `typed` and keeps it: what a
/// session runs once the code is typed, and what a test runs with a border
/// router of its own. The code goes to the border router's secure session
/// and nowhere else, and the dataset to the setting, or with `--stdout` to
/// stdout.
pub fn fetch_with(args: &FetchArgs, router: &Found, typed: &str, env: &Environment) -> Ran {
    let started = Instant::now();
    let read = OneTimeCode::read(typed)
        .map_err(|error| Box::new(mistyped(args, error)))
        .and_then(|code| {
            border_router::dataset(router, &code)
                .map_err(|why| Box::new(refused(args, router, why)))
        });
    let text = match read.and_then(|tlvs| checked(args, router, &tlvs)) {
        Ok(text) => text,
        Err(problem) => return failed(args, env, &problem),
    };
    if !args.stdout {
        // Asked again, since the code may have been typed minutes after
        // the first time.
        let kept = unset(&args.root, env, &args.variable).and_then(|()| {
            crate::config::store(
                &SetArgs {
                    root: args.root.clone(),
                    field: args.setting.clone(),
                    choice: args.choice,
                },
                &text,
            )
        });
        if let Err(problem) = kept {
            return failed(args, env, &problem);
        }
    }
    let footer = Block::summary(
        Outcome::Success,
        "fetched",
        vec![
            Fact::plain(args.setting.clone()),
            Fact::plain(router.name.clone()),
            Fact::plain(format!("in {:.1} s", started.elapsed().as_secs_f64())),
        ],
    );
    if args.stdout {
        let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
        return Ran {
            stdout: format!("{}\n", text.as_str()),
            stderr: Screen::new().with(footer).render(&err_style),
            code: 0,
        };
    }
    let stdout = if args.json {
        document(
            Some(Json::object([
                ("setting", Json::from(args.setting.as_str())),
                ("variable", Json::from(args.variable.as_str())),
                ("file", Json::from(local::FILE)),
                ("border_router", Json::from(router.name.as_str())),
            ])),
            &[],
        )
    } else {
        Screen::new()
            .with(Block::fields(vec![(
                "setting",
                format!("{} in {}", args.variable, local::FILE),
            )]))
            .with(footer)
            .with(Block::hint("jadpo config check", "says it is set"))
            .render(&Style::detect(env, false, args.choice, Stream::Stdout))
    };
    Ran {
        stdout,
        stderr: String::new(),
        code: 0,
    }
}

/// The dataset as a setting holds it, once the reader every other dataset
/// goes through has taken it.
fn checked(
    args: &FetchArgs,
    router: &Found,
    tlvs: &[u8],
) -> Result<Zeroizing<String>, Box<Diagnostic>> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = Zeroizing::new(String::with_capacity(2 * tlvs.len()));
    for byte in tlvs {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    match jadpo_std::matter::dataset::check_text(&text) {
        Ok(()) => Ok(text),
        Err(problem) => Err(Box::new(unread(
            args,
            format!("The dataset `{}` gave can't be used", router.name),
            format!("What it gave {problem}. Nothing was written, and it isn't shown, as it is secret."),
            "Copy the network's active dataset from another of its border routers, or from the app that made it, and paste it with".to_string(),
        ))),
    }
}

fn unread(args: &FetchArgs, message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::THREAD_FETCH_FAILED, message)
        .reason(reason)
        .next_for(
            format!("{next} `jadpo config set {}`", args.setting),
            Decider::Human,
        )
}

/// What was typed can't be a code: nothing was sent.
fn mistyped(args: &FetchArgs, error: CodeError) -> Diagnostic {
    let why = match error {
        CodeError::Length => format!(
            "A one-time code is {} to {} characters.",
            OneTimeCode::LENGTHS.start(),
            OneTimeCode::LENGTHS.end()
        ),
        CodeError::Character => {
            "A one-time code is digits, or for some border routers letters and signs, with no other characters.".to_string()
        }
        CodeError::Mistyped => {
            "The last digit of a code is worked out from the eight before it, and here it doesn't follow from them, so a digit was mistyped.".to_string()
        }
    };
    Diagnostic::new(
        &rule::THREAD_CODE_REFUSED,
        "What was typed isn't a one-time code",
    )
    .reason(format!(
        "{why} Nothing was sent to the border router, so none of its few tries was used, and nothing was written."
    ))
    .next_for(
        format!(
            "Run `jadpo thread dataset fetch {}` again and type the code as the border router's app shows it",
            args.setting
        ),
        Decider::Human,
    )
}

/// Why the border router's dataset wasn't read.
fn refused(args: &FetchArgs, router: &Found, why: Refusal) -> Diagnostic {
    let name = format!("`{}`", router.name);
    let again = format!("`jadpo thread dataset fetch {}`", args.setting);
    let new_code = format!("Ask for a new code in the border router's own app, then run {again}");
    let failed = |message: String, reason: String, next: String| {
        Diagnostic::new(&rule::THREAD_FETCH_FAILED, message)
            .reason(reason)
            .next_for(next, Decider::Human)
    };
    match why {
        Refusal::Code => Diagnostic::new(
            &rule::THREAD_CODE_REFUSED,
            format!("{name} refused the one-time code"),
        )
        .reason("The code typed isn't the one it shows. A border router stops taking a code after a few wrong ones, so Jadpo tried it once, and nothing was written.")
        .next_for(
            format!("Check the code in the border router's own app, or ask it for a new one, then run {again}"),
            Decider::Human,
        ),
        Refusal::Silent => failed(
            format!("{name} didn't answer"),
            "It was found on the network, but nothing answered where it says it takes a code. Its code may have just run out, or a firewall between the two may drop UDP.".to_string(),
            new_code,
        ),
        Refusal::Stopped => failed(
            format!("{name} stopped answering once the code was used"),
            "Some border routers say nothing of a wrong code; its code may also have just run out. Jadpo tried it once, and nothing was written.".to_string(),
            new_code,
        ),
        Refusal::Ended => failed(
            format!("{name} ended the session before it gave its dataset"),
            "A border router takes a code for a few minutes, from one app at a time, and only a few times. Nothing was written.".to_string(),
            new_code,
        ),
        Refusal::Unreadable(what) => failed(
            format!("{name} didn't answer as a border router does"),
            format!("It {what}, so Jadpo ended the session. Nothing was written."),
            format!("Update the border router's software and run {again}, or paste the dataset its app shows with `jadpo config set {}`", args.setting),
        ),
        Refusal::Refused => unread(
            args,
            format!("{name} won't give its dataset"),
            "It took the code and refused the request. Nothing was written.".to_string(),
            "Paste the dataset its own app shows with".to_string(),
        ),
        Refusal::Empty => failed(
            format!("{name} has no Thread network"),
            "It took the code, and has no active dataset to give. Nothing was written.".to_string(),
            format!("Set up its Thread network in its own app, then run {again}"),
        ),
        Refusal::Network(error) => failed(
            format!("This machine couldn't reach {name}"),
            format!("Sending to it failed: {error}. Nothing was written."),
            format!("Connect this machine to the border router's network, then run {again}"),
        ),
        Refusal::Machine(what) => failed(
            "This machine couldn't open a secure session".to_string(),
            format!("It gave no random bytes, so {what}. Nothing was written."),
            format!("Check the operating system's random source, then run {again}"),
        ),
    }
}

/// The screen of a fetch that failed, or its document.
fn failed(args: &FetchArgs, env: &Environment, problem: &Diagnostic) -> Ran {
    let style = Style::detect(env, false, args.choice, Stream::Stderr);
    Ran {
        stdout: if args.json {
            document(None, std::slice::from_ref(problem))
        } else {
            String::new()
        },
        stderr: Screen::new()
            .with(Block::diagnostic(problem, &()))
            .render(&style),
        code: 1,
    }
}

fn document(data: Option<Json>, diagnostics: &[Diagnostic]) -> String {
    jadpo_term::short_envelope(Some("thread"), data, diagnostics, &()).to_document()
}
