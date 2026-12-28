//! `jadpo config push --workers <program>` (area 10, "Values on Workers";
//! area 14, "`jadpo config push`"; chunk T9): stores on Cloudflare the
//! settings a Workers program lacks, asked for at a prompt, through
//! Wrangler, so nobody types a secret into a chat or one `wrangler secret
//! put` per setting.
//!
//! Design (impeccable's shape pass against the CLI design language, run
//! unattended, so its assumptions are marked):
//!
//! - *Job.* Before a Worker's first deploy, and when a key is rotated, a
//!   person gives Cloudflare every value the program needs, typed where no
//!   chat, shell history or log can hold it. Their coding agent sees how
//!   things stand (`--dry-run`) and hands the typing to them. Mode:
//!   operate. What makes it trustworthy: it asks only for what is missing,
//!   checks every value before anything leaves the machine, and never
//!   removes anything on Cloudflare.
//! - `--dry-run` is `jadpo config check`'s list for the Worker: a setting a
//!   row, the word for how it stands on Cloudflare (`set`, `missing`,
//!   `reset`, `default`) and its variable, then the variables Cloudflare
//!   holds that the app doesn't declare, each `left as it is`. It ends on
//!   one footer and, when anything would be asked for, the command that
//!   asks. It exits 0 either way, since it answered; `--json` says `ready`
//!   (assumption: a dry run reports, where `config check` judges).
//! - A push is one prompt per value, `? Enter MAIL_SENDER  visible`, hidden
//!   for a secret, as `jadpo config set` asks; a value that breaks its type
//!   is that setting's `configuration.value_invalid`, naming the rule and
//!   never the value, and the prompt asks again, three times at most. Then
//!   one status line, `✓ Stored 2 settings on <worker>`, with `stored`,
//!   `kept` and `default` rows naming variables, and one hint: deploying.
//! - Nothing to ask is a status line of its own, `✓ Nothing to push to
//!   <worker>`, which needs no terminal, so an agent can run it.
//! - *States.* All set; some missing; a reset; a Worker not on Cloudflare
//!   yet (storing creates it, as `wrangler secret bulk` does); variables
//!   the app no longer declares (listed, never touched); no terminal with
//!   something to ask (`cli.config_tty_required`, naming what); Wrangler
//!   absent, signed out or failing (`cli.config_push_failed`, with
//!   Wrangler's own reason, nothing uploaded); a reset of the field key
//!   with no `_PREVIOUS` on the Worker (`cli.config_reset_refused`).
//!
//! Wrangler, at the release Jadpo pins ([`WRANGLER_RELEASE`]), is asked
//! with `secret list --format json`, which gives names and never values,
//! and given the values with `secret bulk` reading JSON from its standard
//! input, so a value is never an argument, a file or an environment
//! variable. Every value goes up as a secret, a plain one too: a variable
//! set outside the Wrangler file is deleted by the next `wrangler deploy`
//! unless it keeps them (`keep_vars`), while a deploy never deletes a
//! secret.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

use jadpo_check::deployables::Deployables;
use jadpo_diag::{Decider, Diagnostic, nearest, rule};
use jadpo_interp::Prepared;
use jadpo_plan::Plan;
use jadpo_std::DeployTarget;
use jadpo_term::{
    Block, ColorChoice, Environment, Fact, Json, Outcome, Screen, Stream, Style, Token,
};

use crate::fmt::project_not_found;
use crate::migrate::blocked;
use crate::run::{Call, Reply, Session, both, quoted};

/// The Wrangler release Jadpo pins (`tools/fixtures/workers`), whose
/// `secret list` and `secret bulk` this command is written against. With
/// no `wrangler` on `PATH`, `npx` runs this release.
pub const WRANGLER_RELEASE: &str = "4.168.0";

/// The most secrets `wrangler secret bulk` takes at once.
const BULK_LIMIT: usize = 100;

/// How many times a value that breaks its type is asked for.
const ATTEMPTS: usize = 3;

/// How a setting stands on Cloudflare, and what a push does with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Cloudflare holds a value, which is kept.
    Set,
    /// Cloudflare holds none, and one is asked for.
    Missing,
    /// Cloudflare holds a value, and `--reset` asks for one to replace it.
    Reset,
    /// Cloudflare holds none, and the setting's `default:` stands.
    Default,
}

impl Standing {
    pub fn word(self) -> &'static str {
        match self {
            Standing::Set => "set",
            Standing::Missing => "missing",
            Standing::Reset => "reset",
            Standing::Default => "default",
        }
    }

    /// Whether a push asks for its value.
    pub fn asked(self) -> bool {
        matches!(self, Standing::Missing | Standing::Reset)
    }
}

/// One setting the Worker holds as a binding of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub variable: String,
    pub secret: bool,
    /// A key nobody types, an `EncryptionKey` or a `PrivateKey`: a push
    /// makes it, as `jadpo config set --generate` does, and asks nothing.
    pub made: bool,
    pub standing: Standing,
}

impl Setting {
    /// Whether a push asks for its value at a prompt.
    pub fn prompted(&self) -> bool {
        self.standing.asked() && !self.made
    }
}

/// What `jadpo config push` found, before it asks for anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushArgs {
    pub root: PathBuf,
    pub deployable: String,
    /// The Worker's name, `<app>-<deployable>`, as `jadpo build` writes it.
    pub worker: String,
    /// Wrangler's `--env`, which names the Worker `<worker>-<env>`.
    pub env: Option<String>,
    /// Whether Cloudflare has the Worker yet.
    pub exists: bool,
    pub settings: Vec<Setting>,
    /// The variables Cloudflare holds that the app doesn't declare.
    pub undeclared: Vec<String>,
    pub wrangler: Wrangler,
    pub choice: ColorChoice,
}

impl PushArgs {
    /// The Worker as Cloudflare names it.
    fn target(&self) -> String {
        match &self.env {
            Some(env) => format!("{}-{env}", self.worker),
            None => self.worker.clone(),
        }
    }
}

// --- Wrangler ------------------------------------------------------------------

/// How Wrangler is run: the `wrangler` on `PATH`, or the pinned release
/// through `npx`, with the command's environment and in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrangler {
    program: PathBuf,
    prefix: Vec<String>,
    variables: Vec<(String, String)>,
    cwd: PathBuf,
}

/// What one run of Wrangler gave back.
struct Ran {
    success: bool,
    output: String,
}

impl Wrangler {
    /// The Wrangler this environment has: `wrangler` on `PATH`, else `npx`
    /// running [`WRANGLER_RELEASE`]; `None` with neither.
    pub fn find(environment: &Environment, cwd: &Path) -> Option<Wrangler> {
        let path = environment.var("PATH").unwrap_or_default();
        let on_path = |name: &str| {
            std::env::split_paths(path)
                .map(|folder| folder.join(name))
                .find(|candidate| candidate.is_file())
        };
        let (program, prefix) = if let Some(program) = on_path("wrangler") {
            (program, Vec::new())
        } else {
            (
                on_path("npx")?,
                vec!["--yes".to_string(), format!("wrangler@{WRANGLER_RELEASE}")],
            )
        };
        Some(Wrangler {
            program,
            prefix,
            variables: environment
                .vars()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            cwd: cwd.to_path_buf(),
        })
    }

    /// How the command reads in a sentence: `wrangler secret list`.
    fn shown(&self, args: &[&str]) -> String {
        let mut words = vec![if self.prefix.is_empty() {
            "wrangler".to_string()
        } else {
            "npx wrangler".to_string()
        }];
        words.extend(args.iter().map(|arg| arg.to_string()));
        words.join(" ")
    }

    /// Runs `wrangler <args> --name <worker> [--env <env>]`, handing it
    /// `input` on its standard input, the only way a value reaches it.
    fn run(
        &self,
        args: &[&str],
        worker: &str,
        env: Option<&str>,
        input: Option<Vec<u8>>,
    ) -> Result<Ran, String> {
        let mut command = Process::new(&self.program);
        command
            .args(&self.prefix)
            .args(args)
            .args(["--name", worker]);
        if let Some(env) = env {
            command.args(["--env", env]);
        }
        command
            .env_clear()
            .envs(self.variables.iter().map(|(key, value)| (key, value)))
            // Wrangler's debug log leaves request bodies out unless this
            // is `false`, so a value can't reach its log file.
            .env("WRANGLER_LOG_SANITIZE", "true")
            .current_dir(&self.cwd)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("it couldn't be started: {error}"))?;
        // Written from a thread of its own, so a Wrangler that writes before
        // it has read everything can't leave both waiting.
        let writer = match (input, child.stdin.take()) {
            (Some(bytes), Some(mut stdin)) => Some(std::thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            })),
            _ => None,
        };
        let output = child
            .wait_with_output()
            .map_err(|error| format!("it couldn't be waited for: {error}"))?;
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        Ok(Ran {
            success: output.status.success(),
            output: without_escapes(&text),
        })
    }

    /// The names of the secrets the Worker holds; `None` when Cloudflare
    /// has no such Worker yet.
    fn list(
        &self,
        worker: &str,
        env: Option<&str>,
    ) -> Result<Option<Vec<String>>, Box<Diagnostic>> {
        let args = ["secret", "list", "--format", "json"];
        let ran = self
            .run(&args, worker, env, None)
            .map_err(|why| Box::new(self.failed_to_run(&args, &why)))?;
        if !ran.success {
            if ran.output.contains(&format!("\"{worker}\"")) && ran.output.contains("not found") {
                return Ok(None);
            }
            return Err(Box::new(listing_failed(&self.shown(&args), &ran.output)));
        }
        names(&ran.output)
            .map(Some)
            .ok_or_else(|| Box::new(listing_failed(&self.shown(&args), &ran.output)))
    }

    /// Stores `values`, variable and value, as the Worker's secrets, at
    /// most [`BULK_LIMIT`] to a run of `wrangler secret bulk`.
    fn bulk(
        &self,
        worker: &str,
        env: Option<&str>,
        values: &[(String, String)],
    ) -> Result<(), Box<Diagnostic>> {
        let args = ["secret", "bulk"];
        for (batch, chunk) in values.chunks(BULK_LIMIT).enumerate() {
            let document = serde_json::Value::Object(
                chunk
                    .iter()
                    .map(|(variable, value)| {
                        (variable.clone(), serde_json::Value::String(value.clone()))
                    })
                    .collect(),
            );
            let ran = self
                .run(&args, worker, env, Some(document.to_string().into_bytes()))
                .map_err(|why| Box::new(self.failed_to_run(&args, &why)))?;
            if !ran.success || ran.output.contains("No content found") {
                let stored = batch * BULK_LIMIT;
                return Err(Box::new(storing_failed(
                    &self.shown(&args),
                    &ran.output,
                    stored,
                )));
            }
        }
        Ok(())
    }

    fn failed_to_run(&self, args: &[&str], why: &str) -> Diagnostic {
        Diagnostic::new(
            &rule::CLI_CONFIG_PUSH_FAILED,
            format!("`{}` couldn't be run", self.shown(args)),
        )
        .reason(format!(
            "Jadpo found `{}`, but {why}. Nothing was stored.",
            self.program.display()
        ))
        .next_for(
            "Check that Wrangler runs on its own (`npx wrangler --version`), then run this again",
            Decider::Human,
        )
    }
}

/// The names in `wrangler secret list --format json`'s array, which gives
/// each secret's `name` and `type` and never its value.
fn names(output: &str) -> Option<Vec<String>> {
    let start = output.find('[')?;
    let end = output.rfind(']')?;
    let listed: serde_json::Value = serde_json::from_str(output.get(start..=end)?).ok()?;
    listed
        .as_array()?
        .iter()
        .map(|secret| secret.get("name")?.as_str().map(str::to_string))
        .collect()
}

/// `text` without terminal colour sequences.
fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The line of Wrangler's output that says why it stopped: its last
/// `[ERROR]`, else its last line, cut to fit a reason.
fn why_wrangler_stopped(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let line = lines
        .iter()
        .rev()
        .find_map(|line| line.split_once("[ERROR]").map(|(_, why)| why.trim()))
        .or_else(|| lines.last().copied())
        .unwrap_or("it said nothing");
    // Its first sentence: what follows is usually where to read more.
    let line = line.split_once(". ").map_or(line, |(first, _)| first);
    let mut cut: String = line.chars().take(200).collect();
    if line.chars().count() > 200 {
        cut.push('…');
    }
    cut.trim_end_matches('.').to_string()
}

fn listing_failed(command: &str, output: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::CLI_CONFIG_PUSH_FAILED,
        "Wrangler couldn't list the Worker's secrets",
    )
    .reason(format!(
        "`{command}` stopped: {}. Nothing was stored.",
        why_wrangler_stopped(output)
    ))
    .next_for(
        "Sign in with `npx wrangler login`, or set `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`, then run this again",
        Decider::Human,
    )
}

fn storing_failed(command: &str, output: &str, stored: usize) -> Diagnostic {
    Diagnostic::new(
        &rule::CLI_CONFIG_PUSH_FAILED,
        "Wrangler couldn't store the values",
    )
    .reason(format!(
        "`{command}` stopped: {}. {}",
        why_wrangler_stopped(output),
        if stored == 0 {
            "Nothing was stored.".to_string()
        } else {
            format!(
                "The first {stored} values were stored; `jadpo config push --dry-run` shows which."
            )
        }
    ))
    .next_for(
        "Fix what Wrangler says, then run this again; it asks only for what is still missing",
        Decider::Human,
    )
}

// --- finding what to push --------------------------------------------------------

/// `jadpo config push`: how each setting the Worker needs stands on
/// Cloudflare, and the prompts for those it lacks.
pub(crate) fn push(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(program) = call.value("--workers") else {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_ARGUMENTS,
                "`jadpo config push` needs `--workers <program>`",
            )
            .reason("It stores the values one Workers program needs on Cloudflare, so it needs to know which program.")
            .next("Run `jadpo config push --workers <program>`, naming a deployable with `target: Target.wasm`"),
        );
    };
    if let Some(extra) = call.arguments.get(1) {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_ARGUMENTS,
                format!("`jadpo config push` doesn't take `{extra}`"),
            )
            .reason("It works out the settings from `config.jadpo`; `--set` and `--reset` name the ones to ask for besides.")
            .next(format!("Leave out `{extra}`")),
        );
    }
    let env = call.value("--env").map(str::to_string);
    if let Some(env) = &env
        && (env.is_empty()
            || !env
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_ARGUMENTS,
                format!("`{env}` isn't a Wrangler environment's name"),
            )
            .reason("`--env` is handed to Wrangler, which names the Worker `<worker>-<env>`, and a Worker's name holds only letters, digits and dashes.")
            .next("Use the name you give `wrangler deploy --env`"),
        );
    }
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("config");
    };
    let loaded = jadpo_db::load(&root);
    let prepared = match Prepared::load(&loaded.db, loaded.project) {
        Ok(prepared) => prepared,
        Err(problems) => return blocked(&loaded, &cwd, problems, "config stopped"),
    };
    let db = &loaded.db;
    let declared = jadpo_check::deployables::deployables(db, loaded.project);
    let Some(deployable) = declared.get(program) else {
        return Reply::failed(unknown_program(program, declared));
    };
    if deployable.builds_for() != DeployTarget::Wasm {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_ARGUMENTS,
                format!("`{program}` isn't built for Workers"),
            )
            .reason(format!(
                "`{program}` is built as a server program, which reads its settings from the environment it runs in; `jadpo config push` stores them on Cloudflare, for a deployable with `target: Target.wasm`."
            ))
            .next(match declared.list.iter().find(|d| d.builds_for() == DeployTarget::Wasm) {
                Some(worker) => format!("Run `jadpo config push --workers {}`", worker.name),
                None => "Set its values in the environment it runs in".to_string(),
            }),
        );
    }
    let plan = match Plan::for_deployable(db, loaded.project, deployable) {
        Ok(plan) => plan,
        Err(unkept) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::CLI_CONFIG_PUSH_FAILED,
                    format!("`{program}`'s settings couldn't be worked out"),
                )
                .reason(format!(
                    "Jadpo plans a deployable from what it reaches, and that went wrong, which is Jadpo's own mistake: {unkept}."
                ))
                .next_for(
                    "Run it again; if it fails the same way, report it with this output",
                    Decider::Human,
                ),
            );
        }
    };
    let fields = crate::build::worker_settings(&plan);
    let resets = call.all("--reset");
    let sets = call.all("--set");
    for (flag, named) in resets
        .iter()
        .map(|name| ("--reset", *name))
        .chain(sets.iter().map(|name| ("--set", *name)))
    {
        if !fields.iter().any(|field| field.name == named) {
            return Reply::failed(not_held(
                flag,
                named,
                program,
                &fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
                prepared.plan().config().field(named).is_some(),
            ));
        }
    }
    let worker = jadpo_codegen::workers::worker_name(loaded.project.name(db), program);
    let target = match &env {
        Some(env) => format!("{worker}-{env}"),
        None => worker.clone(),
    };
    let Some(wrangler) = Wrangler::find(&call.environment, &root) else {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_PUSH_FAILED,
                "`jadpo config push` needs Wrangler",
            )
            .reason(format!(
                "It stores the values through Wrangler, Cloudflare's command line, and finds neither `wrangler` nor `npx`, which would run Wrangler {WRANGLER_RELEASE}, on `PATH`. Nothing was stored."
            ))
            .next_for(
                "Install Node.js, which brings `npx`, sign in with `npx wrangler login`, and run this again",
                Decider::Human,
            ),
        );
    };
    let listed = match wrangler.list(&worker, env.as_deref()) {
        Ok(listed) => listed,
        Err(problem) => return Reply::failed(*problem),
    };
    let exists = listed.is_some();
    let listed = listed.unwrap_or_default();
    let settings: Vec<Setting> = fields
        .iter()
        .map(|field| {
            let on = listed.contains(&field.variable);
            let standing = if resets.contains(&field.name.as_str()) {
                if on {
                    Standing::Reset
                } else {
                    Standing::Missing
                }
            } else if on {
                Standing::Set
            } else if field.default.is_none() || sets.contains(&field.name.as_str()) {
                Standing::Missing
            } else {
                Standing::Default
            };
            Setting {
                name: field.name.clone(),
                variable: field.variable.clone(),
                secret: field.secret,
                made: matches!(field.generated, Some(jadpo_std::config::TestSecret::Key)),
                standing,
            }
        })
        .collect();
    // Replacing the key sealed fields are read with strands every value
    // sealed under it, and Cloudflare never gives the old one back, so a
    // reset waits until the Worker holds it as `_PREVIOUS` (area 15,
    // "Rotating the key").
    if let Some(field) = fields.iter().find(|field| {
        field.rotates
            && matches!(field.generated, Some(jadpo_std::config::TestSecret::Key))
            && listed.contains(&field.variable)
            && resets.contains(&field.name.as_str())
            && !listed.contains(&jadpo_std::config::previous_variable(&field.variable))
    }) {
        let previous = jadpo_std::config::previous_variable(&field.variable);
        let mut shown = format!("npx wrangler secret put {previous} --name {worker}");
        if let Some(env) = &env {
            shown.push_str(&format!(" --env {env}"));
        }
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_RESET_REFUSED,
                format!("`{}` would be replaced with no `{previous}` on `{target}`", field.variable),
            )
            .reason(format!(
                "The Worker reads every sealed value with `{}`, or with `{previous}` while a rotation is under way, and Cloudflare never gives a secret back, so replacing it now leaves everything sealed under it unreadable, for good. Nothing was stored.",
                field.variable
            ))
            .next_for(
                format!(
                    "Store the current key as `{previous}` first, with `{shown}`, then run this again"
                ),
                Decider::Human,
            ),
        );
    }
    let mut known: Vec<String> = settings.iter().map(|s| s.variable.clone()).collect();
    known.extend(
        fields
            .iter()
            .filter(|field| field.rotates)
            .map(|field| jadpo_std::config::previous_variable(&field.variable)),
    );
    let undeclared: Vec<String> = listed
        .into_iter()
        .filter(|name| !known.contains(name))
        .collect();
    let args = PushArgs {
        root,
        deployable: program.to_string(),
        worker,
        env,
        exists,
        settings,
        undeclared,
        wrangler,
        choice: ColorChoice::Auto,
    };
    if call.flag("--dry-run") {
        return dry_run(&args, call);
    }
    if !args.settings.iter().any(|setting| setting.standing.asked()) {
        return Reply::screen(nothing_to_push(&args), data(&args));
    }
    let asked: Vec<&Setting> = args
        .settings
        .iter()
        .filter(|setting| setting.prompted())
        .collect();
    if asked.is_empty() {
        // Only keys to make: nothing is typed, so it runs here, terminal
        // or not, and an agent can rotate a key.
        let mut answer =
            |_: &Setting, _: &mut dyn FnMut()| Err("Nothing is asked for here.".to_string());
        let style = Style::new(jadpo_term::Mode::Plain);
        return match push_with(&args, &mut answer, &mut std::io::sink(), &style) {
            Ok(screen) => Reply::screen(screen, data(&args)),
            Err(problem) => Reply::failed(*problem),
        };
    }
    if !call.environment.stdin_terminal {
        let variables: Vec<String> = asked.iter().map(|s| s.variable.clone()).collect();
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_TTY_REQUIRED,
                "`jadpo config push` needs a terminal",
            )
            .reason(format!(
                "`{}` needs {} typed at a prompt, never given as an argument or piped in, so no value can land in shell history, a log or a chat. `jadpo config push --dry-run` works without a terminal.",
                args.target(),
                both(&quoted(&variables))
            ))
            .next_for(
                format!("Ask the person to run `{}` themselves in a terminal", command_line(&args, call)),
                Decider::Human,
            ),
        );
    }
    Reply::Session(Session::ConfigPush(Box::new(args)))
}

/// The command line that pushes what `args` found, as typed.
fn command_line(args: &PushArgs, call: &Call) -> String {
    let mut line = format!("jadpo config push --workers {}", args.deployable);
    if let Some(env) = &args.env {
        line.push_str(&format!(" --env {env}"));
    }
    for name in call.all("--set") {
        line.push_str(&format!(" --set {name}"));
    }
    for name in call.all("--reset") {
        line.push_str(&format!(" --reset {name}"));
    }
    line
}

fn unknown_program(name: &str, declared: &Deployables) -> Diagnostic {
    let problem = Diagnostic::new(
        &rule::CLI_CONFIG_ARGUMENTS,
        format!("`{name}` isn't one of the app's deployables"),
    );
    if !declared.declared {
        return problem
            .reason(format!(
                "The app declares no `deployables:` in `app.jadpo`, so it has one, `{}`, built as a server program; `jadpo config push` is for one with `target: Target.wasm`.",
                jadpo_check::deployables::APP
            ))
            .next("Declare the Workers program under `deployables:` in `app.jadpo`");
    }
    let names = declared.names();
    let near = nearest(name, names.iter().copied());
    problem
        .reason(format!(
            "`app.jadpo` declares {}.{}",
            both(&quoted(&names)),
            near.map_or_else(String::new, |near| format!(" Did you mean `{near}`?"))
        ))
        .next(match near {
            Some(near) => format!("Use `{near}` instead of `{name}`"),
            None => "Name one of them".to_string(),
        })
}

/// `--set` or `--reset` naming something the Worker doesn't hold.
fn not_held(flag: &str, named: &str, program: &str, held: &[&str], declared: bool) -> Diagnostic {
    let problem = Diagnostic::new(
        &rule::CLI_CONFIG_ARGUMENTS,
        format!("`{named}` isn't a setting `{program}` holds"),
    );
    if declared {
        return problem
            .reason(format!(
                "`config.jadpo` declares `{named}`, but `{program}` doesn't hold it as a value of its own: it doesn't reach it, or it is a database's address, which the Worker reaches through Hyperdrive."
            ))
            .next(format!("Leave out `{flag} {named}`"));
    }
    match nearest(named, held.iter().copied()) {
        Some(near) => problem
            .reason(format!(
                "`config.jadpo` declares no setting called `{named}`. Did you mean `{near}`?"
            ))
            .next(format!("Use `{near}` instead of `{named}`")),
        None if held.is_empty() => problem
            .reason(format!("`{program}` holds no settings of its own."))
            .next(format!("Leave out `{flag} {named}`")),
        None => problem
            .reason(format!("`{program}` holds {}.", both(&quoted(held))))
            .next("Name one of them"),
    }
}

// --- screens ---------------------------------------------------------------------

fn data(args: &PushArgs) -> Json {
    Json::object([
        ("worker", Json::from(args.target().as_str())),
        ("exists", Json::from(args.exists)),
        (
            "ready",
            Json::from(
                args.settings
                    .iter()
                    .all(|setting| setting.standing != Standing::Missing),
            ),
        ),
        (
            "settings",
            Json::array(
                args.settings
                    .iter()
                    .map(|setting| {
                        Json::object([
                            ("name", Json::from(setting.name.as_str())),
                            ("variable", Json::from(setting.variable.as_str())),
                            ("secret", Json::from(setting.secret)),
                            ("state", Json::from(setting.standing.word())),
                        ])
                    })
                    .collect::<Vec<_>>(),
            ),
        ),
        (
            "undeclared",
            Json::array(
                args.undeclared
                    .iter()
                    .map(|name| Json::from(name.as_str()))
                    .collect::<Vec<_>>(),
            ),
        ),
    ])
}

/// The variables of the settings that stand as `standing`, joined.
fn variables(args: &PushArgs, standing: Standing) -> Option<String> {
    let names: Vec<&str> = args
        .settings
        .iter()
        .filter(|setting| setting.standing == standing)
        .map(|setting| setting.variable.as_str())
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// The variables Cloudflare holds that the app doesn't declare, which a
/// push leaves as they are.
fn undeclared_block(args: &PushArgs) -> Option<Block> {
    (!args.undeclared.is_empty()).then(|| Block::Section {
        heading: "Not declared by the app".to_string(),
        lines: args
            .undeclared
            .iter()
            .map(|name| format!("{name}  left as it is"))
            .collect(),
    })
}

/// The worker row: its name, and whether storing creates it.
fn worker_row(args: &PushArgs) -> (String, String) {
    (
        "worker".to_string(),
        if args.exists {
            args.target()
        } else {
            format!(
                "{}, not on Cloudflare yet; storing creates it",
                args.target()
            )
        },
    )
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn dry_run(args: &PushArgs, call: &Call) -> Reply {
    let widest = args
        .settings
        .iter()
        .map(|setting| setting.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut screen = Screen::new();
    if args.settings.is_empty() {
        screen.push(Block::Status {
            outcome: Outcome::Success,
            text: format!("`{}` holds no settings of its own", args.deployable),
            rows: vec![worker_row(args)],
        });
    } else {
        screen.push(Block::Section {
            heading: format!("Settings for {}", args.target()),
            lines: args
                .settings
                .iter()
                .map(|setting| {
                    format!(
                        "{:widest$}  {:7}  {}",
                        setting.name,
                        setting.standing.word(),
                        setting.variable
                    )
                })
                .collect(),
        });
    }
    if let Some(block) = undeclared_block(args) {
        screen.push(block);
    }
    let asked = args.settings.iter().filter(|s| s.prompted()).count();
    let made = args
        .settings
        .iter()
        .filter(|s| s.standing.asked() && s.made)
        .count();
    let mut facts = vec![Fact::plain(format!("{asked} to ask for"))];
    if made > 0 {
        facts.push(Fact::plain(format!("{made} to make")));
    }
    for standing in [Standing::Set, Standing::Default] {
        let n = args
            .settings
            .iter()
            .filter(|s| s.standing == standing)
            .count();
        if n > 0 {
            facts.push(Fact::plain(format!("{n} {}", standing.word())));
        }
    }
    if !args.exists {
        facts.push(Fact::plain("no Worker yet"));
    }
    screen.push(Block::summary(Outcome::Success, "dry run", facts));
    if asked + made > 0 {
        screen.push(Block::hint(
            command_line(args, call),
            match (asked, made) {
                (0, 1) => "makes it and stores it",
                (0, _) => "makes them and stores them",
                (1, 0) => "asks for it and stores it",
                _ => "asks for them and stores them",
            },
        ));
    }
    Reply::screen(screen, data(args))
}

fn nothing_to_push(args: &PushArgs) -> Screen {
    let mut rows = vec![worker_row(args)];
    if let Some(kept) = variables(args, Standing::Set) {
        rows.push(("kept".to_string(), kept));
    }
    if let Some(default) = variables(args, Standing::Default) {
        rows.push(("default".to_string(), default));
    }
    let mut screen = Screen::new();
    if let Some(block) = undeclared_block(args) {
        screen.push(block);
    }
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!("Nothing to push to {}", args.target()),
        rows,
    });
    screen
}

fn stored_screen(args: &PushArgs) -> Screen {
    let stored = args.settings.iter().filter(|s| s.standing.asked()).count();
    let mut rows = vec![worker_row(args)];
    for (label, made) in [("stored", false), ("made", true)] {
        let names: Vec<&str> = args
            .settings
            .iter()
            .filter(|s| s.standing.asked() && s.made == made)
            .map(|s| s.variable.as_str())
            .collect();
        if !names.is_empty() {
            rows.push((
                label.to_string(),
                if made {
                    format!(
                        "{}, {} no one has seen",
                        names.join(", "),
                        if names.len() == 1 {
                            "a new key"
                        } else {
                            "new keys"
                        }
                    )
                } else {
                    names.join(", ")
                },
            ));
        }
    }
    if let Some(kept) = variables(args, Standing::Set) {
        rows.push(("kept".to_string(), kept));
    }
    if let Some(default) = variables(args, Standing::Default) {
        rows.push(("default".to_string(), default));
    }
    let mut screen = Screen::new();
    if let Some(block) = undeclared_block(args) {
        screen.push(block);
    }
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!(
            "Stored {} on {}",
            count(stored, "setting", "settings"),
            args.target()
        ),
        rows,
    });
    let deploy = match &args.env {
        Some(env) => format!("npx wrangler deploy --env {env}"),
        None => "npx wrangler deploy".to_string(),
    };
    screen.push(Block::hint(
        deploy,
        format!(
            "from build/target/{}, so the Worker runs with them",
            args.deployable
        ),
    ));
    screen
}

// --- asking and storing ------------------------------------------------------------

/// Shows the prompt it is handed, and gives what was typed for a setting.
pub type Answer<'a> = dyn FnMut(&Setting, &mut dyn FnMut()) -> Result<String, String> + 'a;

/// Asks for each value `args` found missing or to reset, checks each
/// against its setting's type, asking again when it breaks it, then
/// stores them all on Cloudflare at once. `answer` shows the prompt it is
/// handed and gives what was typed for a setting; `prompts` is where the
/// prompts and refusals go. The
/// screen that says what was stored; never a value.
pub fn push_with(
    args: &PushArgs,
    answer: &mut Answer<'_>,
    prompts: &mut dyn Write,
    style: &Style,
) -> Result<Screen, Box<Diagnostic>> {
    let loaded = jadpo_db::load(&args.root);
    let prepared = Prepared::load(&loaded.db, loaded.project)
        .map_err(|problems| Box::new(problems.into_iter().next().expect("an error")))?;
    let plan = prepared.plan().config();
    let model = jadpo_check::config::config(&loaded.db, loaded.project);
    let paint = |token: Token, text: &str| token.painted(text, style);
    let mut values: Vec<(String, String)> = Vec::new();
    for setting in args.settings.iter().filter(|s| s.standing.asked()) {
        let Some((_, field)) = plan.field(&setting.name) else {
            return Err(Box::new(Diagnostic::new(
                &rule::CLI_CONFIG_ARGUMENTS,
                format!("`{}` isn't a setting", setting.name),
            )));
        };
        if setting.made {
            let Some(key) = crate::config::new_key_text() else {
                return Err(Box::new(crate::config::no_randomness()));
            };
            values.push((setting.variable.clone(), key));
            continue;
        }
        let mut attempt = 0;
        let typed = loop {
            attempt += 1;
            let mut prompt = || {
                let _ = write!(
                    prompts,
                    "{} Enter {}  {}  ",
                    paint(Token::Accent, "?"),
                    setting.variable,
                    paint(
                        Token::Muted,
                        if setting.secret { "hidden" } else { "visible" }
                    )
                );
                let _ = prompts.flush();
            };
            let typed = answer(setting, &mut prompt).map_err(|why| {
                let _ = writeln!(prompts);
                Box::new(
                    Diagnostic::new(
                        &rule::CLI_CONFIG_PROMPT_FAILED,
                        format!("The prompt for `{}` failed", setting.variable),
                    )
                    .reason(format!("{why} Nothing was stored."))
                    .next_for(
                        "Run the command again in a terminal that can hide what you type",
                        Decider::Human,
                    ),
                )
            })?;
            // A visible answer's Enter is echoed; a hidden one's isn't.
            if setting.secret {
                let _ = writeln!(prompts);
            }
            let problem = if typed.is_empty() {
                Diagnostic::new(
                    &rule::CLI_CONFIG_PROMPT_FAILED,
                    format!("Nothing was typed for `{}`", setting.variable),
                )
                .reason(format!(
                    "`{}` needs a value on `{}`.",
                    setting.name,
                    args.target()
                ))
                .next_for("Type the value", Decider::Human)
            } else {
                match jadpo_runtime::config::decode(plan, prepared.validators(), field, &typed) {
                    Ok(_) => break typed,
                    Err(rule) => {
                        let ty = model
                            .setting(&field.name)
                            .map_or_else(String::new, |s| s.ty.to_string());
                        let of = if ty.is_empty() {
                            String::new()
                        } else {
                            format!(" of type `{ty}`")
                        };
                        Diagnostic::new(
                            &rule::CONFIGURATION_VALUE_INVALID,
                            format!("That isn't a valid value for `{}`", setting.name),
                        )
                        .reason(format!(
                            "`{}`{of} reads `{}`, and what was typed breaks `{rule}`. It isn't shown{}.",
                            setting.name,
                            setting.variable,
                            if setting.secret { ", as it is secret" } else { ", so it can't leak into a log" }
                        ))
                        .next_for("Type a valid value", Decider::Human)
                    }
                }
            };
            if attempt >= ATTEMPTS {
                let problem = problem.reason(format!(
                    "{} asked {ATTEMPTS} times, and none was valid. Nothing was stored.",
                    setting.variable
                ));
                return Err(Box::new(problem.next_for(
                    format!(
                        "Run `jadpo config push --workers {}` again with the value to hand",
                        args.deployable
                    ),
                    Decider::Human,
                )));
            }
            let screen = Screen::new().with(Block::diagnostic(&problem, &()));
            let _ = writeln!(prompts);
            let _ = prompts.write_all(screen.render(style).as_bytes());
            let _ = writeln!(prompts);
        };
        values.push((setting.variable.clone(), typed));
    }
    args.wrangler
        .bulk(&args.worker, args.env.as_deref(), &values)?;
    drop(values);
    // `wrangler secret bulk` can end well having stored nothing, so what
    // Cloudflare holds afterwards is the answer.
    let listed = args
        .wrangler
        .list(&args.worker, args.env.as_deref())?
        .unwrap_or_default();
    let absent: Vec<String> = args
        .settings
        .iter()
        .filter(|s| s.standing.asked() && !listed.contains(&s.variable))
        .map(|s| s.variable.clone())
        .collect();
    if !absent.is_empty() {
        return Err(Box::new(
            Diagnostic::new(
                &rule::CLI_CONFIG_PUSH_FAILED,
                "Wrangler didn't store every value",
            )
            .reason(format!(
                "`wrangler secret bulk` ended without an error, but `{}` still lacks {}.",
                args.target(),
                both(&quoted(&absent))
            ))
            .next_for(
                format!(
                    "Run `jadpo config push --workers {}` again; it asks only for what is still missing",
                    args.deployable
                ),
                Decider::Human,
            ),
        ));
    }
    Ok(stored_screen(args))
}

/// Runs the prompts at the terminal; the exit code.
pub fn serve(args: &PushArgs, env: &Environment) -> u8 {
    let style = Style::detect(env, false, args.choice, Stream::Stdout);
    let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
    let mut err = std::io::stderr();
    let mut answer = |setting: &Setting, prompt: &mut dyn FnMut()| {
        crate::config::read_value(setting.secret, prompt)
            .map(|mut typed| std::mem::take(&mut *typed))
    };
    match push_with(args, &mut answer, &mut err, &err_style) {
        Ok(screen) => {
            let _ = std::io::stdout().write_all(screen.render(&style).as_bytes());
            0
        }
        Err(problem) => {
            let screen = Screen::new().with(Block::diagnostic(&problem, &()));
            let _ = err.write_all(screen.render(&err_style).as_bytes());
            1
        }
    }
}
