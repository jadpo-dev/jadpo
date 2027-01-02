//! The `jadpo` command shell: help generated from the command table, JSON
//! help, synonyms, nearest-command suggestions, command errors and `--json`.

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

fn piped() -> Environment {
    Environment::empty()
}

fn terminal() -> Environment {
    Environment::empty()
        .with_terminals(true, true, true)
        .with_var("TERM", "xterm-256color")
}

fn jadpo_in(env: &Environment, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, env)
}

fn jadpo(args: &[&str]) -> Output {
    jadpo_in(&piped(), args)
}

fn json(output: &Output) -> serde_json::Value {
    assert!(
        output.stderr.is_empty(),
        "--json writes nothing on stderr: {}",
        output.stderr
    );
    assert!(output.stdout.ends_with('\n'));
    serde_json::from_str(&output.stdout).expect("one JSON document")
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn top_level_plain() -> String {
    format!(
        "jadpo {VERSION}, a programming environment for coding agents

Build and check
  check         Check the project for errors
  test          Run tests
  dev           Run the app and reload on every save
  build         Build the app to deploy
  ci            Run what a change must pass   init
  fmt           Format source files
  package       Show, check, import and install packages
  pages         Check pages, make phone apps  check, android

Data
  migrate       Write and apply migrations    new, apply, status
  seed          Fill the development database from a seed
  call          Run one query or action on your machine
  sql           Show the SQL a query or action sends

Look things up
  routes        List every route
  explain       Print a digest of the app
  inspect       Print the project map, or one node
  impact        List what a change to a name reaches
  ai            Show prompts, record, usage   show, record, usage
  calls         Show provider calls in dev    list, show, script
  trace         Show what one request did
  watch         Wait for code to run and show it
  incident      Explain a production event
  path          Draw the way a request went
  replay        Replay a request a deployment recorded
  console       Open the developer console
  traces        List the requests jadpo dev traced
  metrics       Add up the metrics jadpo dev kept
  logs          List the log events jadpo dev kept
  email         Read the dev inbox and check mail
  why           Explain a decision the language made

Change safely
  api           Rewrite the API records       update
  client        Write a client for an API     ts
  records       List and update the records   update
  acceptance    Draft a person's acceptance   new
  approval      Explain a change, decisions first
  review        Open a pull request's review page
  declines      List or clear declines        list, clear
  domain        Rename or reshape a domain    rename, split, merge
  fix           Fix a standard type's finding
  rename        Rename a declaration or field everywhere
  suggest       Hint where a standard type or operation fits
  translations  Keep translations up to date

Production
  analytics     Show what people do           visits
  schedules     Watch and control schedules   run, pause, resume, history
  files         Read and copy stored files    ls, show, get, put, copy
  experiments   Try versions on visitors      list, start, stop
  flags         Change and remove flags       list, set, reset, remove
  services      Show and manage the app's services
  matter        Make the Matter fabric and pair devices
  thread        Show the Thread radio         dataset
  deliveries    Retry, dismiss or cancel deliveries
  batches       Watch and stop batch runs     list, show, cancel
  privacy       List data requests            requests
  manifest      Send manifests to monitoring  send, protocol
  search        Rebuild a search index        reindex
  runs          Check runs before a deploy    unfinished

Set up
  new           Start a project
  config        Check and set local settings
  completions   Turn on Tab completion        zsh, bash, fish
  toolchain     Manage Jadpo releases         list, remove, pin, unpin
  lsp           Run the language server for editors

Help
  help          Show commands, flags and examples
  version       Print the version

On every command
  --json        Print data for tools instead of text
  --full        Show everything a report shortens
  --help        Show every flag, with examples
  --color       Choose when to use colour     auto, always, never

next: jadpo help completions  shows how to turn on Tab completion
"
    )
}

#[test]
fn jadpo_alone_lists_every_built_command_by_job() {
    let output = jadpo(&[]);
    assert_eq!(output.code, 0);
    assert_eq!(output.stderr, "");
    assert_eq!(output.stdout, top_level_plain());
}

#[test]
fn help_and_dash_dash_help_print_the_same_screen() {
    assert_eq!(jadpo(&["help"]).stdout, top_level_plain());
    assert_eq!(jadpo(&["--help"]).stdout, top_level_plain());
    assert_eq!(jadpo(&["-h"]).stdout, top_level_plain());
}

#[test]
fn rich_help_uses_symbols_and_the_same_grid() {
    let output = jadpo_in(&terminal(), &[]);
    assert!(output.stdout.contains("\x1b["), "a terminal gets colour");
    assert_eq!(
        strip_ansi(&output.stdout),
        format!(
            "jadpo {VERSION} · a programming environment for coding agents

Build and check
  check         Check the project for errors
  test          Run tests
  dev           Run the app and reload on every save
  build         Build the app to deploy
  ci            Run what a change must pass   init
  fmt           Format source files
  package       Show, check, import and install packages
  pages         Check pages, make phone apps  check · android

Data
  migrate       Write and apply migrations    new · apply · status
  seed          Fill the development database from a seed
  call          Run one query or action on your machine
  sql           Show the SQL a query or action sends

Look things up
  routes        List every route
  explain       Print a digest of the app
  inspect       Print the project map, or one node
  impact        List what a change to a name reaches
  ai            Show prompts, record, usage   show · record · usage
  calls         Show provider calls in dev    list · show · script
  trace         Show what one request did
  watch         Wait for code to run and show it
  incident      Explain a production event
  path          Draw the way a request went
  replay        Replay a request a deployment recorded
  console       Open the developer console
  traces        List the requests jadpo dev traced
  metrics       Add up the metrics jadpo dev kept
  logs          List the log events jadpo dev kept
  email         Read the dev inbox and check mail
  why           Explain a decision the language made

Change safely
  api           Rewrite the API records       update
  client        Write a client for an API     ts
  records       List and update the records   update
  acceptance    Draft a person's acceptance   new
  approval      Explain a change, decisions first
  review        Open a pull request's review page
  declines      List or clear declines        list · clear
  domain        Rename or reshape a domain    rename · split · merge
  fix           Fix a standard type's finding
  rename        Rename a declaration or field everywhere
  suggest       Hint where a standard type or operation fits
  translations  Keep translations up to date

Production
  analytics     Show what people do           visits
  schedules     Watch and control schedules   run · pause · resume · history
  files         Read and copy stored files    ls · show · get · put · copy
  experiments   Try versions on visitors      list · start · stop
  flags         Change and remove flags       list · set · reset · remove
  services      Show and manage the app's services
  matter        Make the Matter fabric and pair devices
  thread        Show the Thread radio         dataset
  deliveries    Retry, dismiss or cancel deliveries
  batches       Watch and stop batch runs     list · show · cancel
  privacy       List data requests            requests
  manifest      Send manifests to monitoring  send · protocol
  search        Rebuild a search index        reindex
  runs          Check runs before a deploy    unfinished

Set up
  new           Start a project
  config        Check and set local settings
  completions   Turn on Tab completion        zsh · bash · fish
  toolchain     Manage Jadpo releases         list · remove · pin · unpin
  lsp           Run the language server for editors

Help
  help          Show commands, flags and examples
  version       Print the version

On every command
  --json        Print data for tools instead of text
  --full        Show everything a report shortens
  --help        Show every flag, with examples
  --color       Choose when to use colour     auto · always · never

→ jadpo help completions  shows how to turn on Tab completion
"
        )
    );
}

#[test]
fn no_color_keeps_symbols_and_drops_colour() {
    let output = jadpo_in(&terminal().with_var("NO_COLOR", "1"), &[]);
    assert!(
        !output.stdout.contains("\x1b[3"),
        "no colour codes: {:?}",
        output.stdout
    );
    assert!(output.stdout.contains("→ jadpo help completions"));
    let output = jadpo_in(&terminal(), &["--color=never"]);
    assert!(
        !output.stdout.contains("\x1b[3"),
        "no colour codes: {:?}",
        output.stdout
    );
}

#[test]
fn color_always_colours_a_pipe() {
    let output = jadpo(&["--color", "always"]);
    assert!(
        output.stdout.contains("\x1b[36m→ jadpo help completions"),
        "{:?}",
        output.stdout
    );
}

fn completions_plain() -> &'static str {
    r#"jadpo completions, also called completion
Print the script that makes Tab complete jadpo's commands, flags and values,
each with a one-line description. Load it from your shell's start-up file.

Usage
  jadpo completions <shell>

Arguments
  <shell>       The shell to complete in      zsh, bash, fish

On every command
  --json        Print data for tools instead of text
  --full        Show everything a report shortens
  --help        Show every flag, with examples
  --color       Choose when to use colour     auto, always, never

Examples
  Turn on Tab completion in zsh
    echo 'source <(jadpo completions zsh)' >> ~/.zshrc

  Turn on Tab completion in bash
    echo 'eval "$(jadpo completions bash)"' >> ~/.bashrc

  Turn on Tab completion in fish
    jadpo completions fish > ~/.config/fish/completions/jadpo.fish
"#
}

#[test]
fn command_help_shows_usage_arguments_flags_and_examples() {
    assert_eq!(jadpo(&["help", "completions"]).stdout, completions_plain());
    assert_eq!(
        jadpo(&["completions", "--help"]).stdout,
        completions_plain()
    );
    assert_eq!(
        jadpo(&["help", "completion"]).stdout,
        completions_plain(),
        "synonyms reach the same help"
    );
}

#[test]
fn every_command_has_help_with_an_example() {
    for command in ["help", "version", "completions", "fmt"] {
        let output = jadpo(&["help", command]);
        assert_eq!(output.code, 0, "{command}");
        assert!(
            output.stdout.starts_with(&format!("jadpo {command}")),
            "{command}: {}",
            output.stdout
        );
        assert!(output.stdout.contains("\nUsage\n"), "{command}");
        assert!(output.stdout.contains("\nExamples\n"), "{command}");
        assert!(
            output
                .stdout
                .lines()
                .all(|line| line.chars().count() <= 80 || line.starts_with("    ")),
            "{command}"
        );
    }
}

#[test]
fn synonyms_run_the_canonical_command() {
    assert_eq!(
        jadpo(&["completion", "zsh"]).stdout,
        jadpo(&["completions", "zsh"]).stdout
    );
}

#[test]
fn version_prints_the_version() {
    assert_eq!(jadpo(&["version"]).stdout, format!("jadpo {VERSION}\n"));
    assert_eq!(jadpo(&["--version"]).stdout, format!("jadpo {VERSION}\n"));
    let document = json(&jadpo(&["version", "--json"]));
    assert_eq!(document["command"], "version");
    assert_eq!(document["data"], serde_json::json!({ "version": VERSION }));
}

#[test]
fn help_json_is_the_whole_command_reference() {
    let output = jadpo(&["help", "--json"]);
    assert_eq!(output.code, 0);
    let document = json(&output);
    assert_eq!(document["schemaVersion"], 3);
    assert_eq!(document["command"], "help");
    assert_eq!(document["ok"], true);
    let data = &document["data"];
    assert_eq!(data["name"], "jadpo");
    assert_eq!(data["version"], VERSION);
    let names: Vec<&str> = data["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(|c| c["name"].as_str().expect("name"))
        .collect();
    assert_eq!(
        names,
        [
            "check",
            "test",
            "dev",
            "build",
            "ci",
            "fmt",
            "package",
            "pages",
            "migrate",
            "seed",
            "call",
            "sql",
            "routes",
            "explain",
            "inspect",
            "impact",
            "ai",
            "calls",
            "trace",
            "watch",
            "incident",
            "path",
            "replay",
            "console",
            "traces",
            "metrics",
            "logs",
            "email",
            "why",
            "api",
            "client",
            "records",
            "acceptance",
            "approval",
            "review",
            "declines",
            "domain",
            "fix",
            "rename",
            "suggest",
            "translations",
            "analytics",
            "schedules",
            "files",
            "experiments",
            "flags",
            "services",
            "matter",
            "thread",
            "deliveries",
            "batches",
            "privacy",
            "manifest",
            "search",
            "runs",
            "new",
            "config",
            "completions",
            "toolchain",
            "lsp",
            "help",
            "version"
        ]
    );
    let completions = data["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .find(|command| command["name"] == "completions")
        .expect("completions");
    assert_eq!(completions["synonyms"], serde_json::json!(["completion"]));
    assert_eq!(completions["group"], "Set up");
    assert_eq!(completions["usage"], "jadpo completions <shell>");
    assert_eq!(completions["arguments"][0]["name"], "shell");
    assert_eq!(completions["arguments"][0]["required"], true);
    let shells: Vec<&str> = completions["arguments"][0]["values"]
        .as_array()
        .expect("values")
        .iter()
        .map(|v| v["name"].as_str().expect("name"))
        .collect();
    assert_eq!(shells, ["zsh", "bash", "fish"]);
    assert!(
        completions["examples"]
            .as_array()
            .expect("examples")
            .iter()
            .all(|e| e["command"].is_string() && e["description"].is_string())
    );
    assert_eq!(
        completions["rules"],
        serde_json::json!(["cli.completions_arguments"])
    );
    let flags: Vec<&str> = data["flags"]
        .as_array()
        .expect("flags")
        .iter()
        .map(|f| f["name"].as_str().expect("name"))
        .collect();
    assert_eq!(flags, ["--json", "--full", "--help", "--color"]);
    assert_eq!(data["flags"][3]["value"], "when");
    let rules = data["rules"].as_array().expect("rules");
    assert!(rules.iter().any(|rule| rule["id"] == "cli.unknown_command"
        && rule["area"] == 14
        && rule["severity"] == "error"
        && rule["decides"] == "agent"));
    assert_eq!(rules.len(), jadpo_diag::CATALOGUE.len());
    // `jadpo test` lists every code a run can end in, beside its own
    // argument errors.
    let test = &data["commands"][1];
    assert_eq!(test["usage"], "jadpo test [path]");
    assert_eq!(
        test["rules"],
        serde_json::json!([
            "cli.test_arguments",
            "test.assertion_failed",
            "test.unexpected_failure",
            "test.fault",
            "test.subscriber_failed",
            "test.failed",
            "test.no_tests",
            "test.runtime_start_failed",
            "test.database_unavailable",
            "test.contract_refused",
            "test.contract_uncovered",
            "conform.failed",
            "conform.refused",
            "migration.apply_failed",
            "migration.extension_missing",
            "migration.extension_outdated",
            "toolchain.not_built_yet",
            "toolchain.project_not_found",
            "cli.production_counts"
        ])
    );
    // So does `jadpo fmt`, its formatter's own refusal among them.
    let fmt = data["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .find(|command| command["name"] == "fmt")
        .expect("fmt");
    assert_eq!(
        fmt["rules"],
        serde_json::json!([
            "cli.fmt_arguments",
            "format.changes_required",
            "format.unsafe",
            "format.write_failed",
            "layout.promotion_required",
            "toolchain.project_not_found",
            "toolchain.source_read_failed"
        ])
    );
    let flags: Vec<(&str, &serde_json::Value)> = test["flags"]
        .as_array()
        .expect("flags")
        .iter()
        .map(|f| (f["name"].as_str().expect("name"), &f["value"]))
        .collect();
    assert_eq!(
        flags,
        [
            ("--name", &serde_json::json!("text")),
            ("--kind", &serde_json::json!("kind")),
            ("--failed", &serde_json::Value::Null),
            ("--seed", &serde_json::json!("n")),
            ("--watch", &serde_json::Value::Null),
            ("--affected", &serde_json::Value::Null),
            ("--interactive", &serde_json::Value::Null),
            ("--keep-failed", &serde_json::Value::Null),
            ("--production", &serde_json::json!("file")),
            ("--from", &serde_json::json!("request id")),
            ("--from-event", &serde_json::json!("file")),
            ("--url", &serde_json::json!("url")),
        ]
    );
}

#[test]
fn help_json_for_one_command_is_that_command() {
    // The same but for how long each took.
    let timeless = |args: &[&str]| {
        let mut document = json(&jadpo(args));
        document
            .as_object_mut()
            .expect("an object")
            .remove("durationMs")
            .expect("its duration");
        document
    };
    let document = timeless(&["help", "completions", "--json"]);
    assert_eq!(document["data"]["name"], "completions");
    assert_eq!(timeless(&["completions", "--help", "--json"]), document);
    assert_eq!(timeless(&["--json"]), timeless(&["help", "--json"]));
}

#[test]
fn hidden_commands_never_appear_in_help() {
    let reference = json(&jadpo(&["help", "--json"]));
    assert!(!reference.to_string().contains("__complete"));
    assert!(!jadpo(&[]).stdout.contains("__complete"));
}

fn unknown_command_plain(word: &str, reason: &str, next: &str) -> String {
    format!(
        "error: `{word}` isn't a jadpo command
  reason: {reason}
  next: {next} (agent)
  rule: cli.unknown_command
  help: https://jadpo.dev/docs/errors/cli.unknown_command
"
    )
}

#[test]
fn an_unknown_command_suggests_the_nearest_one() {
    let output = jadpo(&["hlep"]);
    assert_eq!(output.code, 2);
    assert_eq!(output.stdout, "");
    assert_eq!(
        output.stderr,
        unknown_command_plain(
            "hlep",
            "Jadpo has no command with this name. Did you mean `help`?",
            "Use `help` instead of `hlep`"
        )
    );
    assert!(
        jadpo(&["verison"])
            .stderr
            .contains("Did you mean `version`?")
    );
    assert!(
        jadpo(&["complet"])
            .stderr
            .contains("Did you mean `completion`?")
    );
    assert!(
        jadpo(&["completoin"])
            .stderr
            .contains("Did you mean `completion`?"),
        "synonyms are suggested as written"
    );
}

#[test]
fn an_unknown_command_with_nothing_near_points_at_help() {
    let output = jadpo(&["frobnicate"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        unknown_command_plain(
            "frobnicate",
            "Jadpo has no command with this name.",
            "Run `jadpo help` to see every command"
        )
    );
}

#[test]
fn commands_that_are_not_built_yet_are_unknown() {
    let output = jadpo(&["mcp"]);
    assert_eq!(output.code, 2);
    assert!(
        output
            .stderr
            .starts_with("error: `mcp` isn't a jadpo command"),
        "{}",
        output.stderr
    );
}

#[test]
fn help_for_an_unknown_command_is_the_same_error() {
    let output = jadpo(&["help", "hlep"]);
    assert_eq!(output.code, 2);
    assert!(
        output
            .stderr
            .starts_with("error: `hlep` isn't a jadpo command\n"),
        "{}",
        output.stderr
    );
}

#[test]
fn errors_in_a_terminal_are_rich() {
    let output = jadpo_in(&terminal().with_var("NO_COLOR", "1"), &["hlep"]);
    assert_eq!(
        strip_ansi(&output.stderr),
        "✗ error  `hlep` isn't a jadpo command
  reason    Jadpo has no command with this name. Did you mean `help`?
  next      Use `help` instead of `hlep` (agent)
  rule      cli.unknown_command
  help      https://jadpo.dev/docs/errors/cli.unknown_command
"
    );
}

#[test]
fn json_errors_go_to_stdout_with_the_same_exit_code() {
    let output = jadpo(&["hlep", "--json"]);
    assert_eq!(output.code, 2);
    let document = json(&output);
    assert_eq!(document["ok"], false);
    assert_eq!(document["command"], serde_json::Value::Null);
    assert_eq!(document["data"], serde_json::Value::Null);
    assert_eq!(document["diagnostics"][0]["rule"], "cli.unknown_command");
    assert_eq!(
        document["diagnostics"][0]["reason"],
        "Jadpo has no command with this name. Did you mean `help`?"
    );
}

#[test]
fn an_unknown_flag_suggests_the_nearest_flag() {
    let output = jadpo(&["help", "--jsno"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `--jsno` isn't a flag of `jadpo help`
  reason: `jadpo help` has no flag with this name. Did you mean `--json`?
  next: Use `--json` instead of `--jsno` (agent)
  rule: cli.unknown_flag
  help: https://jadpo.dev/docs/errors/cli.unknown_flag
"
    );
    let output = jadpo(&["--frob"]);
    assert_eq!(
        output.stderr,
        "error: `--frob` isn't a jadpo flag
  reason: Jadpo has no flag with this name.
  next: Run `jadpo --help` to see every flag (agent)
  rule: cli.unknown_flag
  help: https://jadpo.dev/docs/errors/cli.unknown_flag
"
    );
}

#[test]
fn a_bad_color_value_lists_the_valid_ones() {
    let output = jadpo(&["--color=sometimes"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `sometimes` isn't a colour setting
  reason: `--color` takes `auto`, `always` or `never`.
  next: Use `--color=auto`, `--color=always` or `--color=never` (agent)
  rule: cli.presentation_arguments
  help: https://jadpo.dev/docs/errors/cli.presentation_arguments
"
    );
    assert!(
        jadpo(&["--color=alway"])
            .stderr
            .contains("Did you mean `always`?")
    );
    let output = jadpo(&["--color"]);
    assert!(
        output
            .stderr
            .starts_with("error: `--color` needs a value\n"),
        "{}",
        output.stderr
    );
}

#[test]
fn completions_without_a_shell_lists_the_shells() {
    let output = jadpo(&["completions"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `jadpo completions` needs a shell
  reason: Each shell gets its own script: zsh, bash or fish.
  next: Add the shell, for example `jadpo completions zsh` (agent)
  rule: cli.completions_arguments
  help: https://jadpo.dev/docs/errors/cli.completions_arguments
"
    );
}

#[test]
fn completions_for_an_unknown_shell_suggests_one() {
    let output = jadpo(&["completions", "zhs"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `zhs` isn't a shell jadpo completes
  reason: Jadpo writes completion scripts for zsh, bash and fish. Did you mean `zsh`?
  next: Use `zsh` instead of `zhs` (agent)
  rule: cli.completions_arguments
  help: https://jadpo.dev/docs/errors/cli.completions_arguments
"
    );
    assert!(
        jadpo(&["completions", "tcsh"])
            .stderr
            .contains("next: Use `zsh`, `bash` or `fish` (agent)")
    );
}

/// `jadpo dev` answers a word it doesn't have however many follow it, so its
/// `next:` never names a command that doesn't exist.
#[test]
fn a_word_jadpo_dev_doesnt_have_is_answered_with_a_command_that_works() {
    let output = jadpo(&["dev", "serve", "the", "app"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `jadpo dev` has no `serve`
  reason: `jadpo dev` serves the app; `jadpo dev token <user-id>` signs a token from its local issuer, and `jadpo dev grants add <connection> --owner <id>` gives a record a fake OAuth grant.
  next: Run `jadpo dev`, `jadpo dev token <user-id>` or `jadpo dev grants add <connection> --owner <id>` (agent)
  rule: cli.dev_arguments
  help: https://jadpo.dev/docs/errors/cli.dev_arguments
"
    );
    // `token` keeps the count: what it is told to keep is a command.
    let output = jadpo(&["dev", "token", "a", "b"]);
    assert_eq!(output.code, 2);
    assert!(
        output
            .stderr
            .contains("next: Run `jadpo dev token a` (agent)"),
        "{}",
        output.stderr
    );
}

#[test]
fn extra_arguments_are_refused() {
    let output = jadpo(&["version", "extra"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: `jadpo version` takes no arguments
  reason: It was given `extra`.
  next: Run `jadpo version` (agent)
  rule: cli.version_arguments
  help: https://jadpo.dev/docs/errors/cli.version_arguments
"
    );
    let output = jadpo(&["completions", "zsh", "bash"]);
    assert!(
        output
            .stderr
            .starts_with("error: `jadpo completions` takes one argument\n"),
        "{}",
        output.stderr
    );
    assert!(
        output
            .stderr
            .contains("next: Run `jadpo completions zsh` (agent)"),
        "{}",
        output.stderr
    );
    let output = jadpo(&["help", "version", "help"]);
    assert!(
        output.stderr.contains("rule: cli.help_arguments"),
        "{}",
        output.stderr
    );
}

#[test]
fn completions_print_a_script_for_each_shell() {
    for shell in ["zsh", "bash", "fish"] {
        let output = jadpo(&["completions", shell]);
        assert_eq!(output.code, 0, "{shell}");
        assert!(
            output.stdout.contains("jadpo __complete --"),
            "{shell}: {}",
            output.stdout
        );
        let document = json(&jadpo(&["completions", shell, "--json"]));
        assert_eq!(document["data"]["shell"], shell);
        assert_eq!(document["data"]["script"], output.stdout);
    }
    assert!(
        jadpo(&["completions", "zsh"])
            .stdout
            .starts_with("#compdef jadpo\n")
    );
    assert!(
        jadpo(&["completions", "bash"])
            .stdout
            .contains("complete -o default -F _jadpo jadpo")
    );
    assert!(
        jadpo(&["completions", "fish"])
            .stdout
            .contains("complete -c jadpo -f -a '(__jadpo_complete)'")
    );
}

fn complete(words: &[&str]) -> Vec<String> {
    let mut args = vec!["__complete", "--"];
    args.extend_from_slice(words);
    let output = jadpo(&args);
    assert_eq!(output.code, 0);
    output.stdout.lines().map(str::to_string).collect()
}

#[test]
fn tab_at_the_top_level_lists_every_command_with_its_description() {
    assert_eq!(
        complete(&[""]),
        [
            "check\tCheck the project for errors",
            "test\tRun tests",
            "dev\tRun the app and reload on every save",
            "build\tBuild the app to deploy",
            "ci\tRun what a change must pass",
            "fmt\tFormat source files",
            "package\tShow, check, import and install packages",
            "pages\tCheck pages, make phone apps",
            "migrate\tWrite and apply migrations",
            "seed\tFill the development database from a seed",
            "call\tRun one query or action on your machine",
            "sql\tShow the SQL a query or action sends",
            "routes\tList every route",
            "explain\tPrint a digest of the app",
            "inspect\tPrint the project map, or one node",
            "impact\tList what a change to a name reaches",
            "ai\tShow prompts, record, usage",
            "calls\tShow provider calls in dev",
            "trace\tShow what one request did",
            "watch\tWait for code to run and show it",
            "incident\tExplain a production event",
            "path\tDraw the way a request went",
            "replay\tReplay a request a deployment recorded",
            "console\tOpen the developer console",
            "traces\tList the requests jadpo dev traced",
            "metrics\tAdd up the metrics jadpo dev kept",
            "logs\tList the log events jadpo dev kept",
            "email\tRead the dev inbox and check mail",
            "why\tExplain a decision the language made",
            "api\tRewrite the API records",
            "client\tWrite a client for an API",
            "records\tList and update the records",
            "acceptance\tDraft a person's acceptance",
            "approval\tExplain a change, decisions first",
            "review\tOpen a pull request's review page",
            "declines\tList or clear declines",
            "domain\tRename or reshape a domain",
            "fix\tFix a standard type's finding",
            "rename\tRename a declaration or field everywhere",
            "suggest\tHint where a standard type or operation fits",
            "translations\tKeep translations up to date",
            "analytics\tShow what people do",
            "schedules\tWatch and control schedules",
            "files\tRead and copy stored files",
            "experiments\tTry versions on visitors",
            "flags\tChange and remove flags",
            "services\tShow and manage the app's services",
            "matter\tMake the Matter fabric and pair devices",
            "thread\tShow the Thread radio",
            "deliveries\tRetry, dismiss or cancel deliveries",
            "batches\tWatch and stop batch runs",
            "privacy\tList data requests",
            "manifest\tSend manifests to monitoring",
            "search\tRebuild a search index",
            "runs\tCheck runs before a deploy",
            "new\tStart a project",
            "config\tCheck and set local settings",
            "completions\tTurn on Tab completion",
            "toolchain\tManage Jadpo releases",
            "lsp\tRun the language server for editors",
            "help\tShow commands, flags and examples",
            "version\tPrint the version",
        ]
    );
    assert_eq!(complete(&["ver"]), ["version\tPrint the version"]);
}

#[test]
fn tab_completes_flags_with_descriptions_and_values() {
    assert_eq!(
        complete(&["help", "--"]),
        [
            "--json\tPrint data for tools instead of text",
            "--full\tShow everything a report shortens",
            "--help\tShow every flag, with examples",
            "--color\tChoose when to use colour",
        ]
    );
    assert_eq!(
        complete(&["--color="]),
        [
            "--color=auto\tDecide from the terminal",
            "--color=always\tAlways use colour",
            "--color=never\tNever use colour"
        ]
    );
    assert_eq!(
        complete(&["--color", "a"]),
        [
            "auto\tDecide from the terminal",
            "always\tAlways use colour"
        ]
    );
}

#[test]
fn tab_completes_argument_values() {
    assert_eq!(
        complete(&["completions", ""]),
        [
            "zsh\tThe Z shell, macOS's default",
            "bash\tThe Bourne-again shell",
            "fish\tThe friendly interactive shell"
        ]
    );
    assert_eq!(
        complete(&["completion", "f"]),
        ["fish\tThe friendly interactive shell"]
    );
    assert_eq!(
        complete(&["help", "c"]),
        [
            "check\tCheck the project for errors",
            "ci\tRun what a change must pass",
            "call\tRun one query or action on your machine",
            "calls\tShow provider calls in dev",
            "console\tOpen the developer console",
            "client\tWrite a client for an API",
            "config\tCheck and set local settings",
            "completions\tTurn on Tab completion"
        ]
    );
    assert!(complete(&["version", ""]).is_empty());
    assert!(complete(&["completions", "zsh", ""]).is_empty());
}

#[test]
fn help_with_a_rule_prints_its_page_offline() {
    let output = jadpo(&["help", "import.unused"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(
        output
            .stdout
            .starts_with("import.unused, Project layout and modules, an agent can fix it\nA `use` line brings in something the file doesn't use.\n\nWhy Jadpo refuses it\n"),
        "the rule, its facts and summary, then the page's reason: {}",
        output.stdout
    );
    assert!(
        output.stdout.contains(
            "\ndomains/bakery/actions/stock_loaf.jadpo\n  use shared/types { Percent, Stock }\n"
        ),
        "then the page's example: {}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("\nOutput\n  error: `Percent` is imported but not used\n"),
        "then what `jadpo check` printed: {}",
        output.stdout
    );
    assert!(
        !output.stdout.contains("shared/types/percent.jadpo"),
        "the files the site hides are left out: {}",
        output.stdout
    );
    let document = json(&jadpo(&["help", "import.unused", "--json"]));
    assert_eq!(document["data"]["id"], "import.unused");
    assert!(
        document["data"]["page"]
            .as_str()
            .is_some_and(|page| page.starts_with("# `import.unused`")),
        "{document}"
    );
}

#[test]
fn help_with_a_misspelt_rule_names_the_nearest() {
    let output = jadpo(&["help", "impot.unused"]);
    assert_eq!(output.code, 2);
    assert!(
        output
            .stderr
            .contains("error: `impot.unused` isn't a jadpo command or rule"),
        "{}",
        output.stderr
    );
    assert!(
        output
            .stderr
            .contains("next: Use `import.unused` instead of `impot.unused`"),
        "{}",
        output.stderr
    );
}

/// A flag that needs a value, given last: the value is named in plain
/// words ("a URL", not "an url"), and the next step repeats the action
/// before the flag, so it names a command that exists.
#[test]
fn a_flag_without_its_value_names_the_whole_command() {
    let output = jadpo(&["migrate", "apply", "--url"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "\
error: `--url` needs a URL
  reason: `--url` takes a URL after it, and nothing follows it.
  next: Give it after the flag: `jadpo migrate apply --url <url>` (agent)
  rule: cli.migrate_arguments
  help: https://jadpo.dev/docs/errors/cli.migrate_arguments
"
    );
}

/// A port given with its host, as an address is written, is refused with
/// the port alone to give instead.
#[test]
fn a_port_with_its_host_names_the_port_alone() {
    let output = jadpo(&["dev", "--port", "localhost:8080"]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "\
error: `localhost:8080` isn't a port
  reason: A port is a whole number from 0 to 65535; 0 lets the system choose a free one.
  next: Give the port alone: `--port 8080` (agent)
  rule: cli.dev_port_invalid
  help: https://jadpo.dev/docs/errors/cli.dev_port_invalid
"
    );
}
