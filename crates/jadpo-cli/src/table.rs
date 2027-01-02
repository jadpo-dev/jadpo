//! The declarative command table. Help screens, `jadpo help --json`, Tab
//! completion and suggestions are all generated from it, so a command
//! describes itself once. A command appears here only once it is built.

use jadpo_diag::{Rule, rule};

use crate::commands;
use crate::run::{Call, Reply};

/// The jobs commands are grouped by, in the order help lists them (the CLI
/// design language's `jadpo` screen). Groups with no built command are
/// left out.
pub const GROUPS: &[&str] = &[
    "Build and check",
    "Data",
    "Look things up",
    "Change safely",
    "Production",
    "Set up",
    "Help",
];

pub const TAGLINE: &str = "a programming environment for coding agents";

#[derive(Debug)]
pub struct Command {
    pub name: &'static str,
    /// Plain synonyms people reach for (area 14): run the same command; help
    /// shows the canonical name.
    pub synonyms: &'static [&'static str],
    pub group: &'static str,
    /// One line for lists and completion: a verb first, under 45 characters,
    /// no full stop.
    pub summary: &'static str,
    /// What `--help` says under the header.
    pub description: &'static str,
    pub arguments: &'static [Argument],
    /// Flags of this command only; [`GLOBAL_FLAGS`] apply to every command.
    pub flags: &'static [Flag],
    pub examples: &'static [Example],
    /// The rule for this command's own argument errors.
    pub arguments_rule: &'static Rule,
    /// Other rules a run of this command can end in, for `jadpo help
    /// --json`.
    pub raises: &'static [&'static Rule],
    pub run: fn(&Call) -> Reply,
}

impl Command {
    pub fn usage(&self) -> String {
        let mut usage = format!("jadpo {}", self.name);
        for argument in self.arguments {
            let (open, close) = if argument.required {
                ('<', '>')
            } else {
                ('[', ']')
            };
            usage.push_str(&format!(" {open}{}{close}", argument.name));
        }
        usage
    }
}

#[derive(Debug)]
pub struct Argument {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
    pub values: Values,
}

/// What an argument or flag accepts, for completion, help and errors.
#[derive(Debug)]
pub enum Values {
    /// One of a fixed list.
    Fixed(&'static [Value]),
    /// The name of a built command.
    Commands,
    /// A file or folder, completed from the folder the command runs in.
    Path,
    /// A test file or a folder: `.test.jadpo` files, and folders.
    TestPath,
    /// The name of one of the project's queries or actions.
    Query,
    /// The name of one of the project's schedules.
    Schedule,
    /// The name of one of the project's deployables (chunk 8.1o2).
    Deployable,
    /// The name of one of the project's feature flags (chunk B10).
    Flag,
    /// The name of one of the project's declarations (chunk A17).
    Declaration,
    /// The name of one of the project's domains.
    Domain,
    /// A delivery's or schedule run's id, which nothing completes: they
    /// are in a database, not the project (chunk 6.12).
    Id,
}

#[derive(Debug)]
pub struct Value {
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Debug)]
pub struct Flag {
    pub name: &'static str,
    /// The value's placeholder, for flags that take one (`--color <when>`).
    pub value: Option<&'static str>,
    pub description: &'static str,
    pub values: &'static [Value],
}

#[derive(Debug)]
pub struct Example {
    pub description: &'static str,
    pub command: &'static str,
}

pub const COLORS: &[Value] = &[
    Value {
        name: "auto",
        description: "Decide from the terminal",
    },
    Value {
        name: "always",
        description: "Always use colour",
    },
    Value {
        name: "never",
        description: "Never use colour",
    },
];

/// A flag a language page decides that isn't built yet. It is left out
/// of help and completion, like an unbuilt command, but using it says so
/// with `toolchain.not_built_yet`, rather than calling it unknown.
#[derive(Debug)]
pub struct Planned {
    pub command: &'static str,
    pub name: &'static str,
    /// What it does, as a plural noun phrase or a sentence subject:
    /// "Interactive tests".
    pub what: &'static str,
    /// Why it isn't here yet, as a sentence.
    pub reason: &'static str,
}

pub static PLANNED_FLAGS: &[Planned] = &[];

/// The planned flag of `command` called `name`.
pub fn planned(command: &str, name: &str) -> Option<&'static Planned> {
    PLANNED_FLAGS
        .iter()
        .find(|flag| flag.command == command && flag.name == name)
}

pub static GLOBAL_FLAGS: &[Flag] = &[
    Flag {
        name: "--json",
        value: None,
        description: "Print data for tools instead of text",
        values: &[],
    },
    Flag {
        name: "--full",
        value: None,
        description: "Show everything a report shortens",
        values: &[],
    },
    Flag {
        name: "--help",
        value: None,
        description: "Show every flag, with examples",
        values: &[],
    },
    Flag {
        name: "--color",
        value: Some("when"),
        description: "Choose when to use colour",
        values: COLORS,
    },
];

pub const SHELLS: &[Value] = &[
    Value {
        name: "zsh",
        description: "The Z shell, macOS's default",
    },
    Value {
        name: "bash",
        description: "The Bourne-again shell",
    },
    Value {
        name: "fish",
        description: "The friendly interactive shell",
    },
];

/// What `jadpo migrate` does (area 14, "`migrate` commands").
pub const MIGRATE_ACTIONS: &[Value] = &[
    Value {
        name: "new",
        description: "Write the next migration, or finish the latest",
    },
    Value {
        name: "apply",
        description: "Run a database's pending migrations",
    },
    Value {
        name: "status",
        description: "List the migrations and what a database has applied",
    },
];

/// What `jadpo ci` does besides running every step (area 14).
pub const CI_ACTIONS: &[Value] = &[Value {
    name: "init",
    description: "Write the file a CI service runs `jadpo ci` from",
}];

/// The CI services `jadpo ci init` and `jadpo new --ci` write for.
pub const CI_HOSTS: &[Value] = &[
    Value {
        name: "github",
        description: "GitHub Actions: .github/workflows/jadpo.yml",
    },
    Value {
        name: "gitlab",
        description: "GitLab CI: .gitlab-ci.yml",
    },
];

/// What `jadpo new --ci` takes: a host, or none.
pub const NEW_CI: &[Value] = &[
    Value {
        name: "github",
        description: "GitHub Actions: .github/workflows/jadpo.yml, the default",
    },
    Value {
        name: "gitlab",
        description: "GitLab CI: .gitlab-ci.yml",
    },
    Value {
        name: "none",
        description: "No CI file",
    },
];

/// What `jadpo api` does (HTTP; Review and records).
pub const API_ACTIONS: &[Value] = &[Value {
    name: "update",
    description: "Rewrite each API's record from the routes",
}];

/// The languages `jadpo client` writes a client in (area 7).
pub const CLIENT_LANGUAGES: &[Value] = &[Value {
    name: "ts",
    description: "TypeScript: plain JavaScript with its declarations",
}];

/// What `jadpo watch` watches (area 17).
pub const WATCH_KINDS: &[Value] = &[
    Value {
        name: "route",
        description: "A route, by its method and path: `POST /widgets`",
    },
    Value {
        name: "action",
        description: "An action: `widgets.make_widget`",
    },
    Value {
        name: "query",
        description: "A query: `widgets.find_widget`",
    },
    Value {
        name: "subscriber",
        description: "A subscriber's deliveries",
    },
    Value {
        name: "schedule",
        description: "A schedule's runs",
    },
    Value {
        name: "call",
        description: "A provider operation: `stripe.payment_intents.create`",
    },
    Value {
        name: "domain",
        description: "Everything a domain's code runs",
    },
    Value {
        name: "file",
        description: "Everything one file's code runs",
    },
];

/// The kinds of test (area 13, "Kinds of test"); route and schedule tests
/// come with their areas.
pub const KINDS: &[Value] = &[
    Value {
        name: "pure",
        description: "Tests that call functions only",
    },
    Value {
        name: "action",
        description: "Tests that call actions directly",
    },
    Value {
        name: "route",
        description: "Tests that send a request through a route",
    },
    Value {
        name: "schedule",
        description: "Tests that run a schedule",
    },
    Value {
        name: "recording",
        description: "Each recording of the app's own integrations, read by its decoders",
    },
    Value {
        name: "contract",
        description: "The tests that reach a provider, their unscripted calls sent to its sandbox",
    },
];

pub static COMMANDS: &[Command] = &[
    Command {
        name: "check",
        synonyms: &[],
        group: "Build and check",
        summary: "Check the project for errors",
        description: "Check every Jadpo file in the project: where each file sits, how things are \
                      named, what each name refers to and who may use it, types, logic and failures. \
                      Then write the manifest and the catalogues to build/, errors or not. Without a \
                      path, the project is found by walking up to app.jadpo. A file or folder outside \
                      any project is checked on its own, with the layout rules off, and writes nothing.",
        arguments: &[Argument {
            name: "path",
            description: "A project, file or folder to check",
            required: false,
            values: Values::Path,
        }],
        flags: &[Flag {
            name: "--before",
            value: Some("ref"),
            description: "The branch or commit to compare with",
            values: &[],
        }],
        examples: &[
            Example {
                description: "Check the project you are in",
                command: "jadpo check",
            },
            Example {
                description: "Check one file on its own",
                command: "jadpo check main.jadpo",
            },
            Example {
                description: "Print the problems as data for tools",
                command: "jadpo check --json",
            },
            Example {
                description: "Compare with another branch to judge acceptances",
                command: "jadpo check --before release",
            },
        ],
        arguments_rule: &rule::CLI_CHECK_ARGUMENTS,
        raises: &[
            &rule::ACCEPTANCE_BASE_MISSING,
            &rule::ACCEPTANCE_EDITED,
            &rule::ACCEPTANCE_MISSING,
            &rule::ACCEPTANCE_NO_REASON,
            &rule::ACCEPTANCE_UNMATCHED,
            &rule::MIGRATION_DROP_NOT_ACCEPTED,
        ],
        run: commands::check,
    },
    Command {
        name: "test",
        synonyms: &[],
        group: "Build and check",
        summary: "Run tests",
        description: "Run the project's tests in the interpreter, in an order a seed decides, and report \
                      each failure with the values in its assertion, what happened instead and the \
                      command that reruns it. Without a path, the project is found by walking up to \
                      app.jadpo and every test runs; a file runs its tests, a folder the tests under it, \
                      and <file>:<line> the test at that line. The project must check without errors \
                      first. With --watch, it keeps running: each save reruns the tests the change \
                      reaches, through the compiler's graph, within the path, name and kind given; in \
                      a terminal, enter reruns the last run, a runs everything and f the failing tests. \
                      With --affected, only the tests that reach what changed since the merge base with \
                      the default branch run (on the default branch, since the previous commit), \
                      uncommitted changes included. --interactive opens a keyboard view of every test, \
                      grouped by domain and file with each one's last result, to search, run and read \
                      failures in; it needs a terminal. \
                      Every recording of the app's own integrations in shared/providers/ is read by its \
                      operation's decoders as a test of its own. --kind contract runs the tests that \
                      reach a provider operation with each call their fakes: doesn't script sent \
                      through its connection to the provider's sandbox, the connection's settings read \
                      as jadpo dev reads them, and each of the app's own integrations' conformance \
                      suites through --live; it fails when no case sends an unconfirmed operation \
                      written from the provider's documentation, and never calls a live API. \
                      jadpo test new --from <request id> writes a route test beside the route that \
                      replays a request jadpo dev kept: its clock, the records it read as fixtures \
                      made through their entities' builders, personal fields given generated values, \
                      its provider calls' answers as fakes: and assertions of what was observed; \
                      --from-event <file> writes the same from a production event, without fixtures. \
                      --production <file> reads production path counts exported from a monitoring \
                      tool and lists the paths production took that no test takes, the busiest first, \
                      and those it hasn't used for 90 days.",
        arguments: &[Argument {
            name: "path",
            description: "A test file, <file>:<line>, or a folder",
            required: false,
            values: Values::TestPath,
        }],
        flags: &[
            Flag {
                name: "--name",
                value: Some("text"),
                description: "Run tests whose names contain this text",
                values: &[],
            },
            Flag {
                name: "--kind",
                value: Some("kind"),
                description: "Run one kind, such as pure or recording",
                values: KINDS,
            },
            Flag {
                name: "--failed",
                value: None,
                description: "Rerun the tests that failed last time",
                values: &[],
            },
            Flag {
                name: "--seed",
                value: Some("n"),
                description: "Run in the order this seed gives",
                values: &[],
            },
            Flag {
                name: "--watch",
                value: None,
                description: "Rerun the tests each save reaches",
                values: &[],
            },
            Flag {
                name: "--affected",
                value: None,
                description: "Run the tests a change since main reaches",
                values: &[],
            },
            Flag {
                name: "--interactive",
                value: None,
                description: "Search and run tests from the keyboard",
                values: &[],
            },
            Flag {
                name: "--keep-failed",
                value: None,
                description: "Keep a failed test's database to inspect",
                values: &[],
            },
            Flag {
                name: "--production",
                value: Some("file"),
                description: "List the production paths no test takes",
                values: &[],
            },
            Flag {
                name: "--from",
                value: Some("request id"),
                description: "With new: replay a request jadpo dev kept",
                values: &[],
            },
            Flag {
                name: "--from-event",
                value: Some("file"),
                description: "With new: replay a logged event's request",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "With new: the database to read records from",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Run every test in the project you are in",
                command: "jadpo test",
            },
            Example {
                description: "Write a route test that replays a request jadpo dev answered, to reproduce a bug",
                command: "jadpo test new --from req_0b1e",
            },
            Example {
                description: "Run the test at line 12 of a file, in the order seed 48213 gives",
                command: "jadpo test domains/planning/libraries/dates.test.jadpo:12 --seed 48213",
            },
            Example {
                description: "Rerun the tests that failed last time",
                command: "jadpo test --failed",
            },
            Example {
                description: "Rerun the tests each save reaches, until ctrl-c",
                command: "jadpo test --watch",
            },
            Example {
                description: "Run the tests your branch's changes reach, before you push",
                command: "jadpo test --affected",
            },
            Example {
                description: "Search, run and rerun tests from the keyboard",
                command: "jadpo test --interactive",
            },
            Example {
                description: "Run the tests that reach a provider against its sandbox, as a scheduled job does",
                command: "jadpo test --kind contract",
            },
            Example {
                description: "List the paths production took that no test takes, from your monitoring tool's counts",
                command: "jadpo test --production paths.json",
            },
            Example {
                description: "Print the results as data for tools",
                command: "jadpo test --json",
            },
        ],
        arguments_rule: &rule::CLI_TEST_ARGUMENTS,
        raises: &[
            &rule::TEST_ASSERTION_FAILED,
            &rule::TEST_UNEXPECTED_FAILURE,
            &rule::TEST_FAULT,
            &rule::TEST_SUBSCRIBER_FAILED,
            &rule::TEST_FAILED,
            &rule::TEST_NO_TESTS,
            &rule::TEST_RUNTIME_START_FAILED,
            &rule::TEST_DATABASE_UNAVAILABLE,
            &rule::TEST_CONTRACT_REFUSED,
            &rule::TEST_CONTRACT_UNCOVERED,
            &rule::CONFORM_FAILED,
            &rule::CONFORM_REFUSED,
            &rule::MIGRATION_APPLY_FAILED,
            &rule::MIGRATION_EXTENSION_MISSING,
            &rule::MIGRATION_EXTENSION_OUTDATED,
            &rule::TOOLCHAIN_NOT_BUILT_YET,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::CLI_PRODUCTION_COUNTS,
        ],
        run: commands::test,
    },
    Command {
        name: "dev",
        synonyms: &[],
        group: "Build and check",
        summary: "Run the app and reload on every save",
        description: "Run the application in the interpreter and serve its routes on a local port \
                      (3000 unless --port says otherwise). Each save is checked again, and once it \
                      checks cleanly the new version serves the next request; while a save has \
                      errors, the last good version keeps serving. Each request is one line, with its \
                      request id. The database is the one --url names, or else a disposable \
                      PostgreSQL started for the session; pending migrations are applied as they \
                      appear. With --no-run it only checks on every save and writes build/. An app \
                      that signs in with external_token gets a local issuer in place of the \
                      configured one, and `jadpo dev token <user-id>`, beside a running session, \
                      prints a bearer token from it for that user. `jadpo dev grants add \
                      <connection> --owner <id>` gives that record a fake OAuth grant on the \
                      connection, which acts only with faked calls.",
        arguments: &[
            Argument {
                name: "action",
                description: "token, to print a bearer token for a user; grants, to add a fake grant; or nothing to serve",
                required: false,
                // Not a fixed list, which the command overview would show
                // beside `dev`'s summary, past the width the others fit in.
                values: Values::Id,
            },
            Argument {
                name: "user-id",
                description: "The user's id, for token; add, for grants",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "connection",
                description: "The grant connection, for grants add",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--port",
                value: Some("port"),
                description: "Listen on this port; 0 picks a free one",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "Use this database, not a disposable one",
                values: &[],
            },
            Flag {
                name: "--no-run",
                value: None,
                description: "Only check on every save; serve nothing",
                values: &[],
            },
            Flag {
                name: "--fake",
                value: Some("connection"),
                description: "Fake this connection for this session",
                values: &[],
            },
            Flag {
                name: "--sandbox",
                value: Some("operation"),
                description: "Let this operation through to its sandbox",
                values: &[],
            },
            Flag {
                name: "--export-telemetry",
                value: None,
                description: "Also send telemetry to the collector",
                values: &[],
            },
            Flag {
                name: "--owner",
                value: Some("id"),
                description: "The record a fake grant is for",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Serve the project you are in on http://localhost:3000",
                command: "jadpo dev",
            },
            Example {
                description: "Serve it on another port, with your own database",
                command: "jadpo dev --port 8080 --url postgresql://localhost/app_dev",
            },
            Example {
                description: "Print each request as a line of data for tools",
                command: "jadpo dev --json",
            },
            Example {
                description: "Call the running app as a user, with a token from its local issuer",
                command: "curl -H \"Authorization: Bearer $(jadpo dev token <user-id>)\" localhost:3000/me",
            },
            Example {
                description: "Give a user a fake grant on the calendar connection",
                command: "jadpo dev grants add calendar --owner <user-id>",
            },
        ],
        arguments_rule: &rule::CLI_DEV_ARGUMENTS,
        raises: &[
            &rule::CLI_DEV_PORT_INVALID,
            &rule::CLI_DEV_START_FAILED,
            &rule::MIGRATION_APPLY_FAILED,
            &rule::MIGRATION_DROP_NOT_ACCEPTED,
            &rule::MIGRATION_EXTENSION_MISSING,
            &rule::MIGRATION_EXTENSION_OUTDATED,
            &rule::MIGRATION_STORE_DIVERGED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::dev,
    },
    Command {
        name: "build",
        synonyms: &[],
        group: "Build and check",
        summary: "Build the app to deploy",
        description: "Check the project as `jadpo check` does, then compile each deployable into \
                      one native binary in build/target/<deployable>/, beside the OpenAPI documents \
                      of the APIs it serves and the failure texts their clients show. A binary \
                      reads its settings from the environment as it starts, refuses to start \
                      against a database that hasn't applied every migration, listens on PORT \
                      (8080 when unset), and drains on SIGTERM. Every event it logs carries its \
                      build stamp: the build id, the commit, whether the tree had changes, the \
                      compiler, the deployable and the target. `deployables:` in app.jadpo names \
                      each one, what it serves and runs and its target; with none declared there \
                      is one, `app`, which runs everything. One built for Target.wasm becomes a \
                      WebAssembly module for Cloudflare Workers instead, beside Jadpo's module \
                      shim and a wrangler.json naming the settings it needs, its size shown raw \
                      and gzipped; the Worker reads its settings from its bindings and serves \
                      once its database has every migration. It compiles \
                      offline in release with the toolchain and the runtime's lock this Jadpo was \
                      built with, keeping each one's Rust in build/rust/<deployable>/.",
        arguments: &[Argument {
            name: "deployable",
            description: "The deployable to build; every one when left out",
            required: false,
            values: Values::Deployable,
        }],
        flags: &[],
        examples: &[
            Example {
                description: "Build every deployable of the app you are in",
                command: "jadpo build",
            },
            Example {
                description: "Build one deployable",
                command: "jadpo build kiosk",
            },
            Example {
                description: "Print where it was written and its build stamp as data",
                command: "jadpo build --json",
            },
        ],
        arguments_rule: &rule::CLI_BUILD_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_BUILD_FAILED,
            &rule::TOOLCHAIN_FETCH_FAILED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::build,
    },
    Command {
        name: "ci",
        synonyms: &[],
        group: "Build and check",
        summary: "Run what a change must pass",
        description: "Run, in order and each with CI set, `jadpo check`, `jadpo fmt --check`, every \
                      test, every deployable's build and, when the app has a package from the \
                      registry, `jadpo package audit`, stopping at the first that fails. The screen \
                      is the failing step's findings, as that command shows them, then each step \
                      and its state; `--json` holds each step's result. `init github` writes \
                      .github/workflows/jadpo.yml and `init gitlab` .gitlab-ci.yml, which install \
                      jadpo, keep its cache, check out the whole history and run `jadpo ci` on every \
                      push and pull or merge request, with read access to the repository and no \
                      secrets. On GitHub, an app whose contract run sends through a connection also \
                      gets .github/workflows/jadpo-contract.yml, which runs `jadpo test --kind \
                      contract` every Monday and by hand, each setting it reads given from the \
                      repository secret of the same name; the command lists the secrets to add. The \
                      files are the project's once written: one already there is left as it is.",
        arguments: &[
            Argument {
                name: "action",
                description: "init, to write a CI service's file; every step when left out",
                required: false,
                values: Values::Fixed(CI_ACTIONS),
            },
            Argument {
                name: "host",
                description: "The CI service whose file init writes",
                required: false,
                values: Values::Fixed(CI_HOSTS),
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "Run everything CI runs, here",
                command: "jadpo ci",
            },
            Example {
                description: "Write the workflow GitHub runs it from",
                command: "jadpo ci init github",
            },
            Example {
                description: "Write the file GitLab runs it from",
                command: "jadpo ci init gitlab",
            },
        ],
        arguments_rule: &rule::CLI_CI_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_CI_FILE_EXISTS,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::ci,
    },
    Command {
        name: "fmt",
        synonyms: &["format"],
        group: "Build and check",
        summary: "Format source files",
        description: "Rewrite Jadpo files in the one layout the formatter owns: indentation, spacing, \
                      blank lines and one member per line. In a project it first fixes each file's \
                      `use` lines: adds a missing import, removes an unused one and sorts them. \
                      With --layout it also moves each declaration another file uses into a file \
                      of its own, as layout.promotion_required asks. With --check, change nothing \
                      and fail if any file would change. Without a path, the project is found by \
                      walking up to app.jadpo, and in a project with a commit only the files \
                      edited since it are formatted; --all, --check and --layout read every file.",
        arguments: &[Argument {
            name: "path",
            description: "A file or folder instead of the whole project",
            required: false,
            values: Values::Path,
        }],
        flags: &[
            Flag {
                name: "--all",
                value: None,
                description: "Format every file, not only edited ones",
                values: &[],
            },
            Flag {
                name: "--check",
                value: None,
                description: "Report unformatted files and change nothing",
                values: &[],
            },
            Flag {
                name: "--layout",
                value: None,
                description: "Also make the moves promotion asks for",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Format the files edited since the last commit",
                command: "jadpo fmt",
            },
            Example {
                description: "Format every file in the project",
                command: "jadpo fmt --all",
            },
            Example {
                description: "Make the moves layout.promotion_required asks for, then format",
                command: "jadpo fmt --layout",
            },
            Example {
                description: "Check formatting without changing anything, as CI does",
                command: "jadpo fmt --check",
            },
            Example {
                description: "Format one file",
                command: "jadpo fmt app.jadpo",
            },
        ],
        arguments_rule: &rule::CLI_FMT_ARGUMENTS,
        raises: &[
            &rule::FORMAT_CHANGES_REQUIRED,
            &rule::FORMAT_UNSAFE,
            &rule::FORMAT_WRITE_FAILED,
            &rule::LAYOUT_PROMOTION_REQUIRED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_SOURCE_READ_FAILED,
        ],
        run: commands::fmt,
    },
    Command {
        name: "migrate",
        synonyms: &[],
        group: "Data",
        summary: "Write and apply migrations",
        description: "Keep the database in step with the entities (Entities, stores and migrations). `new` compares the \
                      entities with the latest migration's snapshot and writes the next folder in \
                      database/migrations/: the whole schema as snapshot.json, the SQL that gets there \
                      as postgres.sql, and changes.jadpo when a change needs a decision, such as a \
                      value for existing rows; once the decisions are written, `new` again finishes \
                      it. With --drop it removes a retired field or entity for good, once a person \
                      accepts it. `apply` runs a database's pending migrations, each in a transaction, and a \
                      computed backfill in batches, each in its own, carrying on where a stopped run \
                      left off; `status` lists the migrations and, with --url, which a database has applied. \
                      Until configuration gives each connection its URL, --url names the database. A D1 \
                      store's database is the local D1 under .jadpo/d1/, or with --remote its database on \
                      Cloudflare, reached with CLOUDFLARE_API_TOKEN and the id JADPO_D1_<BINDING> gives.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do",
                required: true,
                values: Values::Fixed(MIGRATE_ACTIONS),
            },
            Argument {
                name: "purpose",
                description: "What a new migration does, in lower_snake_case",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The PostgreSQL database to apply to or read",
                values: &[],
            },
            Flag {
                name: "--store",
                value: Some("name"),
                description: "Which store that database is",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "The D1 database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--drop",
                value: Some("name"),
                description: "A retired field or entity, or jadpo_flags",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Write the migration for a new field",
                command: "jadpo migrate new add_rating",
            },
            Example {
                description: "Finish the latest migration once its decisions are written",
                command: "jadpo migrate new",
            },
            Example {
                description: "Remove a retired field and its data for good",
                command: "jadpo migrate new drop_rating --drop Review.rating",
            },
            Example {
                description: "Apply the pending migrations to a database",
                command: "jadpo migrate apply --url postgresql://localhost/shop",
            },
            Example {
                description: "List the migrations and which a database has applied",
                command: "jadpo migrate status --url postgresql://localhost/shop",
            },
            Example {
                description: "Apply the pending migrations to a D1 store's database on Cloudflare",
                command: "jadpo migrate apply --remote",
            },
        ],
        arguments_rule: &rule::CLI_MIGRATE_ARGUMENTS,
        raises: &[
            &rule::MIGRATION_APPLY_FAILED,
            &rule::MIGRATION_DROP_NOT_ACCEPTED,
            &rule::MIGRATION_STORE_DIVERGED,
            &rule::MIGRATION_EXTENSION_MISSING,
            &rule::MIGRATION_EXTENSION_OUTDATED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_NOT_BUILT_YET,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::migrate,
    },
    Command {
        name: "seed",
        synonyms: &[],
        group: "Data",
        summary: "Fill the development database from a seed",
        description: "Run a seed, `database/seeds/<name>.jadpo`, against the development database \
                      (Entities, stores and migrations): its calls go through the app's own actions, so validation, \
                      lifecycles and policy apply, and a call that passes a caller runs as them. \
                      The database is the one --url names, else the address its connection's \
                      setting gives, else the one a running `jadpo dev` started. It must be on this \
                      machine: a database anywhere else may be production, and is refused before \
                      anything runs. Pending migrations are applied first. Mail lands in the dev \
                      inbox and provider calls are faked, as under `jadpo dev`. A failure stops \
                      the seed, and what its earlier calls committed stays.",
        arguments: &[Argument {
            name: "name",
            description: "The seed's file name in database/seeds/, without .jadpo",
            required: false,
            values: Values::Fixed(&[]),
        }],
        flags: &[Flag {
            name: "--url",
            value: Some("url"),
            description: "The database to seed, on this machine",
            values: &[],
        }],
        examples: &[
            Example {
                description: "Give the development database its first users",
                command: "jadpo seed first_users",
            },
            Example {
                description: "Seed a database named directly",
                command: "jadpo seed local_demo --url postgresql://localhost/library_dev",
            },
        ],
        arguments_rule: &rule::CLI_SEED_ARGUMENTS,
        raises: &[
            &rule::SEED_FAILED,
            &rule::SEED_PRODUCTION_REFUSED,
            &rule::SEED_UNAVAILABLE,
            &rule::MIGRATION_APPLY_FAILED,
            &rule::MIGRATION_DROP_NOT_ACCEPTED,
            &rule::MIGRATION_EXTENSION_MISSING,
            &rule::MIGRATION_EXTENSION_OUTDATED,
            &rule::MIGRATION_STORE_DIVERGED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::seed,
    },
    Command {
        name: "call",
        synonyms: &[],
        group: "Data",
        summary: "Run one query or action on your machine",
        description: "Runs one query or action against the database on this machine (Debugging), \
                      its arguments from --input, one JSON object of the parameters by name, and \
                      prints what it answers as JSON: the value, or the failure's envelope as a \
                      route would send it. --as <user id> signs in as that user through the same \
                      principal a route builds; without it the caller isn't signed in. Policy \
                      always applies, so what works here works through a route. --rollback runs \
                      an action and rolls it back, leaving the database as it was. The database \
                      is found as `jadpo seed` finds it and must be on this machine: one anywhere \
                      else may be production, and is refused before anything runs. Every call is \
                      kept in `jadpo dev`'s timelines, so `jadpo trace` and `jadpo why` read it.",
        arguments: &[Argument {
            name: "name",
            description: "The query or action, with its domain when two share a name",
            required: true,
            values: Values::Fixed(&[]),
        }],
        flags: &[
            Flag {
                name: "--as",
                value: Some("user-id"),
                description: "Sign in as this user, by their id",
                values: &[],
            },
            Flag {
                name: "--input",
                value: Some("json"),
                description: "The arguments, one JSON object",
                values: &[],
            },
            Flag {
                name: "--rollback",
                value: None,
                description: "Roll back what an action writes",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database to run against, on this machine",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Run a query as a user",
                command: "jadpo call list_entries --as 0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7",
            },
            Example {
                description: "Try an action and roll it back",
                command: "jadpo call close_entry --as 0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7 --input '{\"entry_id\":\"0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8df1\"}' --rollback",
            },
        ],
        arguments_rule: &rule::CLI_CALL_ARGUMENTS,
        raises: &[
            &rule::CALL_PRODUCTION_REFUSED,
            &rule::CALL_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::call,
    },
    Command {
        name: "sql",
        synonyms: &[],
        group: "Data",
        summary: "Show the SQL a query or action sends",
        description: "Print the PostgreSQL a query compiles to (Reads and writes): its statement, then one more \
                      for each include, however many records it is included in, each with the \
                      parameters that fill it and where their values come from. Given an action, \
                      print the statement each of its writes sends, with what each refusal raises: \
                      the failure a conflict: arm names, the not-found failure or a fault. The \
                      statements are fixed when the project is compiled, so the same query always \
                      sends the same text. The project must check without errors first. --explain \
                      plans a query's statements on a disposable database at the latest migration \
                      and shows PostgreSQL's generic plan under each.",
        arguments: &[Argument {
            name: "name",
            description: "The query's or action's name",
            required: false,
            values: Values::Query,
        }],
        flags: &[Flag {
            name: "--explain",
            value: None,
            description: "Show PostgreSQL's plan for each statement",
            values: &[],
        }],
        examples: &[
            Example {
                description: "Show the statements a page query sends",
                command: "jadpo sql latest_entries",
            },
            Example {
                description: "Show the statements an action's writes send",
                command: "jadpo sql archive_entry",
            },
            Example {
                description: "Show how PostgreSQL plans a query's statements",
                command: "jadpo sql latest_entries --explain",
            },
        ],
        arguments_rule: &rule::CLI_SQL_ARGUMENTS,
        raises: &[
            &rule::CLI_SQL_EXPLAIN_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::sql,
    },
    Command {
        name: "routes",
        synonyms: &[],
        group: "Look things up",
        summary: "List every route",
        description: "List every route the project answers (HTTP), grouped by API: its method and \
                      full path, the query or action it runs, its authentication and the file it is \
                      written in. Authentication is required, none (anyone may call it) or fresh \
                      (the caller's record is read now).",
        arguments: &[],
        flags: &[],
        examples: &[
            Example {
                description: "List the routes of the project you are in",
                command: "jadpo routes",
            },
            Example {
                description: "Print them as data for tools",
                command: "jadpo routes --json",
            },
        ],
        arguments_rule: &rule::CLI_ROUTES_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::routes,
    },
    Command {
        name: "explain",
        synonyms: &[],
        group: "Look things up",
        summary: "Print a digest of the app",
        description: "Print a digest of the app (Tools), read from its checked code: who calls and \
                      what tenancy limits them to, each entity's fields, lifecycle and who may \
                      create, read, update and delete it, each route with its input, output and what \
                      it runs, the background work, the acceptances already given, and for each kind \
                      of construct the app uses the docs topic that explains it. Run it first in an \
                      existing app. The project must check without errors first.",
        arguments: &[],
        flags: &[],
        examples: &[
            Example {
                description: "Print the digest of the app you are in",
                command: "jadpo explain",
            },
            Example {
                description: "Print it as data for tools",
                command: "jadpo explain --json",
            },
        ],
        arguments_rule: &rule::CLI_EXPLAIN_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::explain,
    },
    Command {
        name: "inspect",
        synonyms: &[],
        group: "Look things up",
        summary: "Print the project map, or one node",
        description: "Print the project map (Tools; Review and records): each domain's declarations, where each \
                      is written, and what each calls, runs and raises, then a count. Given a name, \
                      print that one node: where it is, its description, its signature, a type's \
                      final fields with where each came from, and its edges both ways. --json \
                      prints the manifest, or the one node and its fields as the manifest has them. \
                      A name is a declaration's as code writes it, its domain first when two \
                      domains share it. The project must check without errors first.",
        arguments: &[Argument {
            name: "name",
            description: "A declaration's name",
            required: false,
            values: Values::Declaration,
        }],
        flags: &[],
        examples: &[
            Example {
                description: "Print the project map",
                command: "jadpo inspect",
            },
            Example {
                description: "Print one node as data",
                command: "jadpo inspect greet --json",
            },
        ],
        arguments_rule: &rule::CLI_INSPECT_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::inspect,
    },
    Command {
        name: "impact",
        synonyms: &[],
        group: "Look things up",
        summary: "List what a change to a name reaches",
        description: "List what a change to one declaration reaches (Project layout and modules; Tools): the domains \
                      that call it, with how many calls each makes, or that use it; the routes, \
                      schedules and subscribers it reaches through them; the test files that reach \
                      it; and whether it is public. Run it before changing or removing anything \
                      shared or public. The project must check without errors first.",
        arguments: &[Argument {
            name: "name",
            description: "A declaration's name",
            required: true,
            values: Values::Declaration,
        }],
        flags: &[],
        examples: &[Example {
            description: "See what changing a shared library function reaches",
            command: "jadpo impact rounding.half_even",
        }],
        arguments_rule: &rule::CLI_IMPACT_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::impact,
    },
    Command {
        name: "ai",
        synonyms: &[],
        group: "Look things up",
        summary: "Show prompts, record, usage",
        description: "`show` prints what a prompt sends a model (AI): its type, its file and its \
                      version, the first 8 hex characters of a SHA-256 over its two files, then the \
                      instructions as the system message, the conversation's turns, and the request \
                      as the user message. Placeholders are shown as the prompt's file writes them, \
                      each free-text one inside the tagged data block it is sent in. `record` asks the \
                      configured model the prompt once, with the values of its last `jadpo dev` call \
                      or a fixture's, and keeps the answer beside it as recordings/<prompt>/<name>.json \
                      for a test's recorded(\"<name>\"), its plain values placeholders; never through \
                      a live connection. `usage` shows the tokens the app's calls used today and \
                      this month (UTC) and their estimated cost, by prompt and model, against the \
                      daily limit, from the counts `ai: { limits: }` keeps; never a prompt or an \
                      answer. Its database is the one its store's connection's setting gives, or a \
                      running jadpo dev's, or the one --url names. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: show, record or usage",
                required: true,
                values: Values::Fixed(crate::ai::ACTIONS),
            },
            Argument {
                name: "prompt",
                description: "The prompt's name, such as summarise_ticket",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--as",
                value: Some("name"),
                description: "For record: the recording's name",
                values: &[],
            },
            Flag {
                name: "--fixture",
                value: Some("fixture"),
                description: "For record: a fixture to ask with",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "For usage: the database it reads",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See what the summarise_ticket prompt sends",
                command: "jadpo ai show summarise_ticket",
            },
            Example {
                description: "Print it as data for tools",
                command: "jadpo ai show summarise_ticket --json",
            },
            Example {
                description: "Record the model's answer to the last jadpo dev call",
                command: "jadpo ai record summarise_ticket --as long_thread",
            },
            Example {
                description: "See the tokens and cost models used today and this month",
                command: "jadpo ai usage",
            },
        ],
        arguments_rule: &rule::CLI_AI_ARGUMENTS,
        raises: &[
            &rule::AI_USAGE_UNAVAILABLE,
            &rule::RECORDING_FAILED,
            &rule::RECORDING_REFUSED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::ai,
    },
    Command {
        name: "analytics",
        synonyms: &["stats"],
        group: "Production",
        summary: "Show what people do",
        description: "Shows what the app answered (Built-in services, \"Analytics\"): how far people got \
                      in each journey, what they were refused and how often, which routes are slow, \
                      and which numbers really changed. It names the days, and says when visits are \
                      not exact. `--by release` holds one release against another, and `--by \
                      client` one kind of client. `visits` lists the latest visits, each thing in \
                      order, or with `--code` those that met one refusal. It only reads, and \
                      nothing it reads holds a name, an address or an answer. The database is \
                      the one the store's connection's setting gives, a running jadpo dev's, or \
                      the one --url names. Times are in UTC. A D1 store's database is the local \
                      D1 under .jadpo/d1/, or with --remote its database on Cloudflare.",
        arguments: &[Argument {
            name: "what",
            description: "visits, for the latest visits",
            required: false,
            values: Values::Fixed(&[Value {
                name: "visits",
                description: "The latest visits, each thing in order",
            }]),
        }],
        flags: &[
            Flag {
                name: "--days",
                value: Some("days"),
                description: "How many days, today the last (7)",
                values: &[],
            },
            Flag {
                name: "--by",
                value: Some("what"),
                description: "Split by release or by client",
                values: &[
                    Value {
                        name: "release",
                        description: "Each release beside the others",
                    },
                    Value {
                        name: "client",
                        description: "Each kind of client",
                    },
                ],
            },
            Flag {
                name: "--code",
                value: Some("code"),
                description: "For visits: those that met this refusal",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database they are in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See the last 7 days",
                command: "jadpo analytics",
            },
            Example {
                description: "Hold a release against the one before",
                command: "jadpo analytics --by release",
            },
            Example {
                description: "Follow the visits that met a refusal",
                command: "jadpo analytics visits --code rate_limited",
            },
        ],
        arguments_rule: &rule::CLI_ANALYTICS_ARGUMENTS,
        raises: &[
            &rule::ANALYTICS_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::analytics,
    },
    Command {
        name: "api",
        synonyms: &[],
        group: "Change safely",
        summary: "Rewrite the API records",
        description: "`update` rewrites each API's committed record, api/<api>.jadpo_record, from the \
                      routes (HTTP; Review and records): every route, the fields it takes and sends, and the \
                      failure codes it can answer with. The OpenAPI document's version is a hash of \
                      the record. jadpo check fails while a record disagrees with the routes, so \
                      every change to an API is a diff of one file to review and commit with the \
                      code. A record under its old name, api/<api>.api, is removed.",
        arguments: &[Argument {
            name: "action",
            description: "What to do: update",
            required: true,
            values: Values::Fixed(API_ACTIONS),
        }],
        flags: &[],
        examples: &[Example {
            description: "Bring every API record up to date with the routes",
            command: "jadpo api update",
        }],
        arguments_rule: &rule::CLI_API_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::api,
    },
    Command {
        name: "client",
        synonyms: &[],
        group: "Change safely",
        summary: "Write a client for an API",
        description: "`ts <folder | address>` writes a TypeScript client for one API of the Jadpo app \
                      in that folder, or served at that address, into the `--out` folder, for a \
                      frontend to commit (HTTP, A TypeScript client): package.json, index.js and \
                      index.d.ts with a function for every route, runtime.js and runtime.d.ts, \
                      failures/<locale>.json and jadpo-client.json, which records where it came from \
                      and each file's digest. It is read from the API's OpenAPI document alone, as \
                      `jadpo package add` reads it; `--api` names one of a folder's APIs. Running it \
                      again writes the client again; a folder holding other files is refused. \
                      jadpo check in the API's app says when a client in the same repository is out \
                      of date, and fails when one was edited by hand.",
        arguments: &[
            Argument {
                name: "language",
                description: "The language to write the client in: ts",
                required: true,
                values: Values::Fixed(CLIENT_LANGUAGES),
            },
            Argument {
                name: "source",
                description: "The app's folder, or its API's address",
                required: true,
                values: Values::Path,
            },
        ],
        flags: &[
            Flag {
                name: "--out",
                value: Some("folder"),
                description: "The folder the client is written into",
                values: &[],
            },
            Flag {
                name: "--api",
                value: Some("name"),
                description: "Which API, when a folder has more than one",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Write the client of the app in this folder for its web app",
                command: "jadpo client ts . --out web/src/api",
            },
            Example {
                description: "Write a client of one API of an app in another folder",
                command: "jadpo client ts ../shop --api admin --out src/shop-admin",
            },
            Example {
                description: "Write a client of an API from the document it serves",
                command: "jadpo client ts https://api.shop.example --out src/shop",
            },
        ],
        arguments_rule: &rule::CLI_CLIENT_ARGUMENTS,
        raises: &[
            &rule::INSTALL_FETCH_FAILED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
        ],
        run: commands::client,
    },
    Command {
        name: "package",
        synonyms: &["packages"],
        group: "Build and check",
        summary: "Show, check, import and install packages",
        description: "`new <Name> --library` or `--provider` starts a package in its own repository, \
                      in a folder named as the registry writes the name, and it passes `check` as written; \
                      `--publisher <handle>` names who publishes it, and without it the command asks on a \
                      terminal and leaves the key out elsewhere. \
                      `show <name>` prints a package's description, licence, version, kind and public \
                      surface (External services), installed in packages/ or the app's own in shared/providers/; \
                      `show <name> <declaration>` prints one operation, function, type or failure in \
                      full with its file, and `--guide` prints the package's GUIDE.md. `check`, run in \
                      a package's own repository, checks it as the app's own integration, runs the \
                      publishing bar (no errors, a description on every public declaration, the \
                      examples in its descriptions run as tests, its tests, a version its changes since \
                      the last tag allow, a changelog that says why), prints the release's facts and change \
                      record, and writes surface.jadpo_record and CHANGELOG.md's new section; \
                      `--previous <version>` compares with that tagged release rather than the last \
                      tag, and `--previous none` checks a first release, for a tag the registry never \
                      released. `verify \
                      <folder> [--previous <folder>] [--publisher <handle>]` runs the same bar as the registry's verifier does, on \
                      a commit as it stands, writing nothing, and `--json` gives all a release shows; \
                      `--serve` answers the registry, in a sandbox with no network. \
                      `import openapi <file>` reads an OpenAPI 3 document, \
                      as JSON, once and offline, into the app's own integration in \
                      shared/providers/<name>/<version>/: another Jadpo application's exactly, from its \
                      x-jadpo fields, any other's by its formats, with what it leaves out listed to \
                      check; importing again merges, keeping corrections. `protocol <document>` checks a \
                      registry's OpenAPI document, a file or an address, against the registry protocol \
                      (External services), exiting 1 if it differs. `record <connection> \
                      <resource>.<operation>` calls the provider's sandbox once, never live, with \
                      `--input` as the operation's input, checks the answer against the operation's \
                      types and keeps it in the package's recordings/ with its values as placeholders; \
                      `jadpo test` and `check` then decode it with every decoder. `add` installs a package from \
                      its folder or from a git repository at a release tag (`<repository>@v<version>`) \
                      into packages/ and jadpo.lock, once its surface matches its code, and makes \
                      another Jadpo app's package from its folder or its API's address, exactly from \
                      its OpenAPI document, with the events it publishes (`--api` picks one of a \
                      folder's APIs, `--as` names it, JADPO_PACKAGE_KEY reads a served document); `update` moves \
                      one to its newest release, listing what changed; `remove` takes out one the app no \
                      longer uses; `link` compiles the app against a package's live checkout, which CI \
                      refuses, and `unlink` goes back to the installed version. `recipe <package> \
                      <recipe> --into <domain>` copies one of a package's recipes into a domain, \
                      where it becomes the app's own code, never writing over a file it has. `add \
                      @<publisher>/<name>` installs that exact name from the registry, checked against \
                      its public log; `update` then takes the newest release at least three days old, \
                      or an urgent one at once, and `--to <version>` takes that release at once, \
                      an older one included; `--plan` shows what either would reach and changes nothing. \
                      `search <words>` finds packages and standard-library functions for a need, `audit` \
                      lists the advisories against the app's packages and whether the app reaches each, \
                      `outdated` lists each installed package's newer releases and advisories, reading \
                      only what the registry and git tags say, \
                      `publish [--dry-run]` asks the registry to release the package from its pushed tag, \
                      and `preview` serves the package's registry page on this machine.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: show, check, verify, import, record, conform, protocol, add, update, remove, link, unlink, recipe, search, audit, outdated, publish or preview",
                required: true,
                values: Values::Fixed(crate::package::ACTIONS),
            },
            Argument {
                name: "name",
                description: "The package, such as holidays; for check, verify, link and preview, its folder; for add, @<publisher>/<name>, its folder, <repository>@v<version>, or another app's folder or API address; for search, the words; for import, openapi; for record, the connection; for conform and recipe, the package; for protocol, the registry's OpenAPI document, a file or an address",
                required: false,
                values: Values::Path,
            },
            Argument {
                name: "declaration",
                description: "One of its declarations, such as uk.dates; for import, the file; for record, the operation, as <resource>.<operation>; for conform, the capability, ai; for recipe, the recipe",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--guide",
                value: None,
                description: "Print the package's GUIDE.md",
                values: &[],
            },
            Flag {
                name: "--as",
                value: Some("name"),
                description: "For import and add: its name, Tidepool.v1",
                values: &[],
            },
            Flag {
                name: "--api",
                value: Some("name"),
                description: "For add and update: which of an app's APIs",
                values: &[],
            },
            Flag {
                name: "--input",
                value: Some("json"),
                description: "For record: the operation's input as JSON",
                values: &[],
            },
            Flag {
                name: "--live",
                value: None,
                description: "For conform: run it against the real API",
                values: &[],
            },
            Flag {
                name: "--into",
                value: Some("domain"),
                description: "For recipe: the domain it is copied into",
                values: &[],
            },
            Flag {
                name: "--previous",
                value: Some("release"),
                description: "Last release: a folder, a version or none",
                values: &[],
            },
            Flag {
                name: "--publisher",
                value: Some("handle"),
                description: "For verify and new: who publishes it",
                values: &[],
            },
            Flag {
                name: "--library",
                value: None,
                description: "For new: a package of code an app calls",
                values: &[],
            },
            Flag {
                name: "--provider",
                value: None,
                description: "For new: a package that describes an API",
                values: &[],
            },
            Flag {
                name: "--serve",
                value: None,
                description: "For verify: answer the registry",
                values: &[],
            },
            Flag {
                name: "--listen",
                value: Some("address"),
                description: "For --serve: where to listen",
                values: &[],
            },
            Flag {
                name: "--registry",
                value: Some("url"),
                description: "For --serve: where old archives come from",
                values: &[],
            },
            Flag {
                name: "--no-run",
                value: None,
                description: "For verify: run none of the package's code",
                values: &[],
            },
            Flag {
                name: "--to",
                value: Some("version"),
                description: "The release to take; for search, a type",
                values: &[],
            },
            Flag {
                name: "--from",
                value: Some("type"),
                description: "For search: the type a function takes",
                values: &[],
            },
            Flag {
                name: "--kind",
                value: Some("kind"),
                description: "For search: library or provider",
                values: &[],
            },
            Flag {
                name: "--dry-run",
                value: None,
                description: "For publish: check, and publish nothing",
                values: &[],
            },
            Flag {
                name: "--plan",
                value: None,
                description: "For update: show its reach, change nothing",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Start a library package in its own repository",
                command: "jadpo package new TidePool --library --publisher @acme",
            },
            Example {
                description: "See what the holidays package offers",
                command: "jadpo package show holidays",
            },
            Example {
                description: "See one of its functions in full",
                command: "jadpo package show holidays uk.dates",
            },
            Example {
                description: "Run the publishing bar in a package's own repository",
                command: "jadpo package check",
            },
            Example {
                description: "Check a release as the registry does, against the one before it",
                command: "jadpo package verify ../holidays --previous ../holidays-2.0.0 --json",
            },
            Example {
                description: "Import another Jadpo application's API",
                command: "jadpo package import openapi ../orders/build/openapi/main.json",
            },
            Example {
                description: "Install a package from the registry",
                command: "jadpo package add @acme/holidays",
            },
            Example {
                description: "Take a release before its three days are up",
                command: "jadpo package update holidays --to 2.1.0",
            },
            Example {
                description: "See what an update would reach in the app before taking it",
                command: "jadpo package update holidays --plan",
            },
            Example {
                description: "Find what answers a need",
                command: "jadpo package search \"uk bank holidays\"",
            },
            Example {
                description: "See whether an advisory touches what the app reaches",
                command: "jadpo package audit",
            },
            Example {
                description: "See which packages have a newer release",
                command: "jadpo package outdated",
            },
            Example {
                description: "Run the registry's verifier on the pushed tag, publishing nothing",
                command: "jadpo package publish --dry-run",
            },
            Example {
                description: "See the package's registry page before publishing",
                command: "jadpo package preview",
            },
            Example {
                description: "Install a package from its git repository at a release",
                command: "jadpo package add github.com/acme/holidays@v2.1.0",
            },
            Example {
                description: "Try the app against a package's checkout before it is released",
                command: "jadpo package link ../holidays",
            },
            Example {
                description: "Copy a package's recipe into a domain",
                command: "jadpo package recipe holidays closures --into scheduling",
            },
            Example {
                description: "Record a sandbox's answer to confirm an operation",
                command: "jadpo package record holidays dates.list --input '{\"year\": 2027}'",
            },
        ],
        arguments_rule: &rule::CLI_PACKAGE_ARGUMENTS,
        raises: &[
            &rule::CLI_PACKAGE_NOT_OPENAPI,
            &rule::CLI_PACKAGE_UNREADABLE,
            &rule::RECORDING_FAILED,
            &rule::RECORDING_REFUSED,
            &rule::CONFORM_FAILED,
            &rule::CONFORM_REFUSED,
            &rule::INSTALL_FETCH_FAILED,
            &rule::INSTALL_IN_USE,
            &rule::INSTALL_NOT_IN_REGISTRY,
            &rule::INSTALL_NOT_PROVED,
            &rule::INSTALL_SURFACE_MISMATCH,
            &rule::INSTALL_YANKED,
            &rule::PACKAGE_ADVISORY,
            &rule::PACKAGE_NAME_TAKEN,
            &rule::PUBLISH_BEHAVIOUR_CHANGED,
            &rule::PUBLISH_BREAKING_CHANGE,
            &rule::PUBLISH_CHANGELOG_MISSING,
            &rule::PUBLISH_DESCRIPTION_MISSING,
            &rule::PUBLISH_EXAMPLE_FAILED,
            &rule::PUBLISH_EXAMPLE_MISSING,
            &rule::PUBLISH_FAILED,
            &rule::PUBLISH_LICENCE_PROPRIETARY,
            &rule::PUBLISH_NOT_AT_TAG,
            &rule::PUBLISH_PUBLISHER_MISMATCH,
            &rule::PUBLISH_PUBLISHER_MISSING,
            &rule::PUBLISH_REPOSITORY_REFUSED,
            &rule::PUBLISH_STALE_FILES,
            &rule::PUBLISH_TYPE_UNREVIEWED,
            &rule::REGISTRY_UNREACHABLE,
            &rule::RECORD_EDITED,
            &rule::TEST_FAILED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_NOT_BUILT_YET,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_SCAFFOLD_DESTINATION_EXISTS,
            &rule::TOOLCHAIN_SCAFFOLD_DESTINATION_NOT_EMPTY,
            &rule::TOOLCHAIN_SCAFFOLD_READ_FAILED,
            &rule::TOOLCHAIN_SCAFFOLD_WRITE_FAILED,
            &rule::TOOLCHAIN_SOURCE_READ_FAILED,
        ],
        run: commands::package,
    },
    Command {
        name: "pages",
        synonyms: &["page"],
        group: "Build and check",
        summary: "Check pages, make phone apps",
        description: "`check` opens the app's own pages in a headless Chrome and says what is slow \
                      to load, scrolls sideways or can't be used by everyone (Pages, \"Checking \
                      your own pages\"), naming the page and the element. It starts at every page \
                      whose address has no blank and follows their links, at most three addresses \
                      of each page; with addresses, it checks those. Each is opened at a phone's \
                      width in light and a desktop's in dark. --as <user id> opens them as that \
                      user, and keeps no session. The pages are drawn with the database on this \
                      machine, found as `jadpo seed` finds it, and a check changes nothing: no \
                      button is pressed and no form sent. axe-core, which checks accessibility, is \
                      fetched from npm once; AXE names a copy to use instead, and CHROME a browser. \
                      `android` writes the project of an app that draws the pages with an Android \
                      phone's own buttons and lists (Pages, \"An app for Android\") to \
                      build/android, which its own `./gradlew` builds. --site \
                      <address> is where the pages are served; without it the app reads them from \
                      `jadpo dev` on this machine.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: check or android",
                required: false,
                values: Values::Fixed(crate::pages::ACTIONS),
            },
            Argument {
                name: "address",
                description: "A page's own address, such as /orders; any number",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--as",
                value: Some("user-id"),
                description: "Open them as this user, by their id",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database to draw from, on this machine",
                values: &[],
            },
            Flag {
                name: "--site",
                value: Some("address"),
                description: "Where the Android app finds the pages",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Check every page that can be found",
                command: "jadpo pages check",
            },
            Example {
                description: "Check one page as someone signed in",
                command: "jadpo pages check /orders --as 0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7",
            },
            Example {
                description: "Make the app for your live site",
                command: "jadpo pages android --site https://shop.example.com",
            },
        ],
        arguments_rule: &rule::CLI_PAGES_ARGUMENTS,
        raises: &[
            &rule::PAGES_APP_NOT_WRITTEN,
            &rule::PAGES_AXE_UNAVAILABLE,
            &rule::PAGES_CHECK_FAILED,
            &rule::PAGES_NO_BROWSER,
            &rule::PAGES_PRODUCTION_REFUSED,
            &rule::PAGES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::pages,
    },
    Command {
        name: "records",
        synonyms: &[],
        group: "Change safely",
        summary: "List and update the records",
        description: "Every file Jadpo generates and the project commits is a record (Review and records): each \
                      API's api/<api>.jadpo_record, who can do what (access.jadpo_record), the outside \
                      hosts (network.jadpo_record), the identity registry, each translations \
                      folder's sources, the suggestions the project ignored or taught, and jadpo.lock. \
                      `jadpo records` lists them by the command that writes them, each with whether \
                      it is up to date, and fails while one is not, naming the command to run. \
                      `update` brings every record up to date at once: each API record written from \
                      the routes, each other record rewritten sorted and in the newest format, and a record \
                      under its old name moved.",
        arguments: &[Argument {
            name: "action",
            description: "What to do: update, or nothing to list them",
            required: false,
            values: Values::Fixed(crate::records::ACTIONS),
        }],
        flags: &[],
        examples: &[
            Example {
                description: "See every record and whether it is up to date",
                command: "jadpo records",
            },
            Example {
                description: "Bring every record up to date",
                command: "jadpo records update",
            },
        ],
        arguments_rule: &rule::CLI_RECORDS_ARGUMENTS,
        raises: &[
            &rule::RECORD_EDITED,
            &rule::RECORD_FORMAT_NEWER,
            &rule::RECORD_OUT_OF_DATE,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::records,
    },
    Command {
        name: "acceptance",
        synonyms: &[],
        group: "Change safely",
        summary: "Draft a person's acceptance",
        description: "Some changes need a person to accept them (Review and records): an API break, a widening of \
                      who can do what, a new outside host, a new domain, a package from git. `new` \
                      writes acceptances/<stamp>_<purpose>.jadpo listing every such change since the \
                      default branch at its merge base that no acceptance this change adds lists yet, \
                      with no reason. A person writes the reason on a /// line above `acceptance`; \
                      until then `jadpo check` fails. An agent asks its user first, runs it only \
                      once they agree, then stops and hands over.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do",
                required: true,
                values: Values::Fixed(crate::acceptance::ACTIONS),
            },
            Argument {
                name: "purpose",
                description: "The decision it records, in lower_snake_case",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[Flag {
            name: "--before",
            value: Some("ref"),
            description: "The branch or commit to compare with",
            values: &[],
        }],
        examples: &[Example {
            description: "Draft the acceptance of an API break",
            command: "jadpo acceptance new accept_the_api_break",
        }],
        arguments_rule: &rule::CLI_ACCEPTANCE_ARGUMENTS,
        raises: &[
            &rule::ACCEPTANCE_BASE_MISSING,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::acceptance,
    },
    Command {
        name: "approval",
        synonyms: &[],
        group: "Change safely",
        summary: "Explain a change, decisions first",
        description: "Writes the approval report a reviewer reads (Debugging): build/review/approval.md \
                      and approval.json, the difference between this change and its before side, the \
                      default branch at its merge base, or the branch or commit --before names. It \
                      builds the before side with this compiler and keeps its manifest in \
                      build/before/<commit>/, so each base is built once. First each change that \
                      needs a person, in plain words, with whether its acceptance exists and the path \
                      that makes it true; then the declarations newly reachable; then the other \
                      behaviour: the API record, schema and migrations, failures, events and \
                      subscribers, integrations, who can do what and wording not yet accepted; then \
                      the source by declaration. Beside them, the queries the change adds to each \
                      route, and with --production <file>, production path counts exported from a \
                      monitoring tool, how much of what production uses the change touches. `jadpo \
                      check` is what fails until each decision has its acceptance.",
        arguments: &[],
        flags: &[
            Flag {
                name: "--before",
                value: Some("ref"),
                description: "The branch or commit to compare with",
                values: &[],
            },
            Flag {
                name: "--production",
                value: Some("file"),
                description: "Say what share of production it touches",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Explain this branch's change against the default branch",
                command: "jadpo approval",
            },
            Example {
                description: "Explain what changed since a deployed commit",
                command: "jadpo approval --before 8d113e6",
            },
            Example {
                description: "Say how much of what production used last week the change touches",
                command: "jadpo approval --production paths.json",
            },
        ],
        arguments_rule: &rule::CLI_APPROVAL_ARGUMENTS,
        raises: &[
            &rule::ACCEPTANCE_BASE_MISSING,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::CLI_PRODUCTION_COUNTS,
        ],
        run: commands::approval,
    },
    Command {
        name: "review",
        synonyms: &[],
        group: "Change safely",
        summary: "Open a pull request's review page",
        description: "Fetches a pull request into a worktree of its own and opens the page that shows \
                      what it does, decisions first (Debugging). Your checkout, its branch and your \
                      uncommitted work are never touched. The report is jadpo approval's, compared \
                      with the commit the pull request left its base branch at, and written by the \
                      Jadpo release that commit runs with, since a pull request can change which \
                      release its project names; the page says when it does. Nothing in the pull \
                      request is run, no git hook or filter of yours runs on it, and one whose \
                      jadpo.lock links a package to a folder outside the worktree is refused. The \
                      page opens in your browser from a terminal; --no-open only writes it. <pr> is \
                      a number, looked for on origin, or the pull request's address, looked for on \
                      the remote it names.",
        arguments: &[Argument {
            name: "pr",
            description: "The pull request's number or address",
            required: true,
            values: Values::Id,
        }],
        flags: &[
            Flag {
                name: "--base",
                value: Some("branch"),
                description: "The branch it merges into, when not found",
                values: &[],
            },
            Flag {
                name: "--no-open",
                value: None,
                description: "Write the page without opening it",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Review pull request 41",
                command: "jadpo review 41",
            },
            Example {
                description: "Review one into a release branch, without opening the page",
                command: "jadpo review 41 --base release-2 --no-open",
            },
        ],
        arguments_rule: &rule::CLI_REVIEW_ARGUMENTS,
        raises: &[
            &rule::ACCEPTANCE_BASE_MISSING,
            &rule::REVIEW_FETCH_FAILED,
            &rule::REVIEW_LINK_OUTSIDE,
            &rule::REVIEW_NOT_WRITTEN,
            &rule::REVIEW_WORKTREE_CHANGED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_VERSION_NEWER,
            &rule::TOOLCHAIN_VERSION_OLDER,
        ],
        run: commands::review,
    },
    Command {
        name: "schedules",
        synonyms: &[],
        group: "Production",
        summary: "Watch and control schedules",
        description: "Every schedule's state and runs are recorded in the database its state is kept \
                      in (Background work). `jadpo schedules` lists each schedule with its last run, when it \
                      is next due or that it is paused, and the alerts that hold: no successful run \
                      within twice its interval, ticks no longer arriving, a run past 80% of the \
                      15-minute limit, three failures in a row, or a lease held past its expiry. \
                      `history` shows a schedule's runs and skipped ticks, newest first, 20 a page, \
                      and its metrics: runs, failures, skipped ticks, duration and delay. `pause` \
                      and `resume` stop and start its due ticks running it. `run` runs it now, under \
                      its lease, so it never runs twice at once: in this process against the \
                      database a running jadpo dev started, and otherwise by asking the app's own \
                      next tick, waiting for that run's record. The database \
                      is the one --url names, or the one its connection's setting gives, or the one \
                      a running jadpo dev started. Times are in UTC. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: run, pause, resume or history, or nothing to list them",
                required: false,
                values: Values::Fixed(crate::schedules::ACTIONS),
            },
            Argument {
                name: "name",
                description: "The schedule's name",
                required: false,
                values: Values::Schedule,
            },
        ],
        flags: &[
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the schedules' state is in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--page",
                value: Some("n"),
                description: "Which page of history, from 1, newest first",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See every schedule, its last run and what is next",
                command: "jadpo schedules",
            },
            Example {
                description: "See a schedule's past runs and its metrics",
                command: "jadpo schedules history nightly_digest",
            },
            Example {
                description: "Stop a schedule running until it is resumed",
                command: "jadpo schedules pause nightly_digest",
            },
            Example {
                description: "Run a schedule now",
                command: "jadpo schedules run nightly_digest",
            },
        ],
        arguments_rule: &rule::CLI_SCHEDULES_ARGUMENTS,
        raises: &[
            &rule::SCHEDULES_LEASE_HELD,
            &rule::SCHEDULES_NO_TICK,
            &rule::SCHEDULES_RUN_FAILED,
            &rule::SCHEDULES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::schedules,
    },
    Command {
        name: "files",
        synonyms: &["file"],
        group: "Production",
        summary: "Read and copy stored files",
        description: "A store of files is a connection with `Driver.disk` or `Driver.s3` (Built-in services). \
                      `jadpo files` lists the app's stores. `ls` lists the files a store keeps with \
                      their sizes, the erasure log's among them. `show` reads one file through and \
                      says its size, the type its first bytes look like and its hash. `get` writes \
                      a file's bytes to a local file it never overwrites. `put` puts a local file \
                      back under a file's key that holds nothing yet, since files never change. \
                      `copy` copies every file and the erasure log from one store into another, \
                      leaving those already there, so it can be run again to catch up: how an app \
                      moves off one server. A store is reached as the deployed app reaches it: a \
                      disk store at its `path:`, an S3 store with the settings the environment, then \
                      `.env.local`, gives. --dev reaches jadpo dev's copy instead. `copy` also takes \
                      a disk store's folder written in full.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do",
                required: false,
                values: Values::Fixed(crate::files::ACTIONS),
            },
            Argument {
                name: "store",
                description: "The store, by its connection; copy's from",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "key",
                description: "A file's key, as ls lists it; copy's to",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "path",
                description: "The local file get writes or put reads",
                required: false,
                values: Values::Path,
            },
        ],
        flags: &[Flag {
            name: "--dev",
            value: None,
            description: "Reach jadpo dev's copy of the store",
            values: &[],
        }],
        examples: &[
            Example {
                description: "See the app's stores of files",
                command: "jadpo files",
            },
            Example {
                description: "List the files a store keeps",
                command: "jadpo files ls uploads",
            },
            Example {
                description: "Save one file's bytes",
                command: "jadpo files get uploads 3f/a2/3fa2c1d0-0000-4000-8000-000000000001 copy.csv",
            },
            Example {
                description: "Move a disk store's files into the bucket its connection now names",
                command: "jadpo files copy /var/lib/acme/uploads uploads",
            },
        ],
        arguments_rule: &rule::CLI_FILES_ARGUMENTS,
        raises: &[&rule::FILES_UNAVAILABLE, &rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::files,
    },
    Command {
        name: "experiments",
        synonyms: &["experiment"],
        group: "Production",
        summary: "Try versions on visitors",
        description: "An experiment is a flag with `experiment: { goal: }` (Built-in services, \"Trying versions \
                      on visitors\"). `start` gives each version an even share of visitors, and the app's \
                      analytics count how many of each go on to reach the goal. On its own the command \
                      shows how each one stands. It is looked at after two, four and eight weeks, and \
                      ends at the first look where a version is likely enough to be better, so a site \
                      with few visitors gets an answer too: likely, and not proved. Nothing changes \
                      until someone runs `stop`, which gives everyone the version it names, or the one \
                      they had before. Each change is logged as `jadpo flags` logs one. The databases \
                      are found as `jadpo flags` finds its own.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, start or stop",
                required: false,
                values: Values::Fixed(crate::experiments::ACTIONS),
            },
            Argument {
                name: "flag",
                description: "The flag's name, as `flags.jadpo` declares it",
                required: false,
                values: Values::Flag,
            },
            Argument {
                name: "version",
                description: "For `stop`: the version everyone is to have",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the flags' state is in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See how each experiment stands",
                command: "jadpo experiments",
            },
            Example {
                description: "Try a flag's versions on visitors",
                command: "jadpo experiments start banner_style",
            },
            Example {
                description: "End one, giving everyone the new version",
                command: "jadpo experiments stop banner_style new",
            },
        ],
        arguments_rule: &rule::CLI_EXPERIMENTS_ARGUMENTS,
        raises: &[
            &rule::ANALYTICS_UNAVAILABLE,
            &rule::FLAGS_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::experiments,
    },
    Command {
        name: "flags",
        synonyms: &["flag"],
        group: "Production",
        summary: "Change and remove flags",
        description: "Each flag's state is kept in the database `flags: { store: }` names (Built-in services). \
                      `jadpo flags` lists each flag with everyone's value, how many users are named, \
                      its shares, when it last changed, and whether it is ready to remove: every \
                      caller has had one value for seven days. `set` changes one part: with no \
                      option, everyone's value; --users gives named users the value; --percent \
                      gives it to that share of users, 0 removing the shares; --split gives each \
                      value its share. A `Bool` flag's value is true when an option is given without \
                      one. `reset` gives everyone the default again, or with --users stops naming \
                      those users. Each change is logged with the operator's name and database role. \
                      `remove` rewrites the source as if the flag had always held --keep's value, \
                      and checks the result. The database is the one --url names, or the one its \
                      connection's setting gives, or the one a running jadpo dev started. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, set, reset or remove",
                required: false,
                values: Values::Fixed(crate::flags::ACTIONS),
            },
            Argument {
                name: "flag",
                description: "The flag's name, as `flags.jadpo` declares it",
                required: false,
                values: Values::Flag,
            },
            Argument {
                name: "value",
                description: "The value `set` gives: true or false, or a variant's name",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the flags' state is in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--users",
                value: Some("ids"),
                description: "Users, by `id`, separated by commas",
                values: &[],
            },
            Flag {
                name: "--tenants",
                value: Some("ids"),
                description: "Tenants, by `id`, separated by commas",
                values: &[],
            },
            Flag {
                name: "--percent",
                value: Some("n"),
                description: "The share of users or tenants, 0 to 100",
                values: &[],
            },
            Flag {
                name: "--split",
                value: Some("shares"),
                description: "Each value's share of users: old=50,new=50",
                values: &[],
            },
            Flag {
                name: "--keep",
                value: Some("value"),
                description: "The value `remove` keeps wherever it is read",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See every flag and who gets which value",
                command: "jadpo flags",
            },
            Example {
                description: "Turn a flag on for 10% of users",
                command: "jadpo flags set beta_banner --percent 10",
            },
            Example {
                description: "Compare two variants, half the users each",
                command: "jadpo flags set banner_style --split old=50,new=50",
            },
            Example {
                description: "Turn a flag decided by tenant on for one tenant",
                command: "jadpo flags set beta_banner --tenants 0192f1c4-7a3e-7c1d-9b2a-5e6f7a8b9c0d",
            },
            Example {
                description: "Remove a flag every user has had on for a week",
                command: "jadpo flags remove beta_banner --keep true",
            },
        ],
        arguments_rule: &rule::CLI_FLAGS_ARGUMENTS,
        raises: &[
            &rule::FLAGS_UNAVAILABLE,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::flags,
    },
    Command {
        name: "services",
        synonyms: &["service"],
        group: "Production",
        summary: "Show and manage the app's services",
        description: "Shows each container a package runs beside the app (External services): its package, \
                      image, state, health, CPU and memory, restarts and uptime. `start`, `stop` \
                      and `restart` manage one, `logs` prints what it wrote (`--since`, \
                      `--follow`) and `shell` opens a shell inside one, in development only. It \
                      asks the running app, never the container engine: the project's running \
                      `jadpo dev`, or with `--deployable` a native deployable running on this \
                      machine, which supervises its services itself.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, start, stop, restart, logs or shell",
                required: false,
                values: Values::Fixed(crate::services::ACTIONS),
            },
            Argument {
                name: "service",
                description: "The service, by its connection's name",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--deployable",
                value: Some("name"),
                description: "Ask this deployable running here",
                values: &[],
            },
            Flag {
                name: "--follow",
                value: None,
                description: "Keep printing what the service writes",
                values: &[],
            },
            Flag {
                name: "--since",
                value: Some("time"),
                description: "Only lines since 10m, 2h, 1d or a UTC time",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See how each service stands",
                command: "jadpo services",
            },
            Example {
                description: "Start a service afresh",
                command: "jadpo services restart renderer",
            },
            Example {
                description: "Follow what a production service writes",
                command: "jadpo services logs renderer --follow --deployable app",
            },
        ],
        arguments_rule: &rule::CLI_SERVICES_ARGUMENTS,
        raises: &[
            &rule::SERVICES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::services,
    },
    Command {
        name: "matter",
        synonyms: &[],
        group: "Production",
        summary: "Make the Matter fabric and pair devices",
        description: "Makes and shows the fabric of the app's Matter connection, and pairs, lists and \
                      removes its devices (External services, \"Matter devices\"). `fabric new \
                      <setting> --root-key <file>` makes its keys on this machine, with no network: \
                      the setting goes to `.env.local`, or with `--stdout` into a pipe, and the root \
                      key to its own file, readable by you only and never written over. \
                      `--vendor-id` gives your company's vendor ID. `fabric rotate <setting> \
                      --root-key <file>` gives the fabric a new intermediate key, signed by the root \
                      key in that file, and writes the setting again; its devices stay paired. The rest ask the running app, \
                      `jadpo dev` or with `--deployable` a native deployable on this machine: `fabric \
                      show` for the fabric's id, vendor, root fingerprint, next node id and devices, \
                      never a key; `pair` pairs a device on the network from the code it shows, typed \
                      at a hidden prompt, `--label` naming it; `devices` lists the fabric's devices \
                      and `devices show <device>` one's endpoints and clusters; `remove <device>` \
                      tells a device to forget the fabric, and `--forget` deletes the record of one \
                      that can't be reached, which asks first unless `--yes`; `share <device>` \
                      opens a device's pairing window for 15 minutes, or `--window`, and prints the \
                      code another app pairs it with; `read <device> <endpoint> <cluster>` asks a \
                      device for every attribute of any of its clusters, or for one named after \
                      them, and prints each as the device sends it; `log` lists the \
                      commands sent, newest first, the last day's unless `--since`, one device's \
                      with `--device`, one caller's with `--by`, and `--follow` each as it is \
                      written; `simulate <device type>` adds a simulated device to `jadpo dev`'s \
                      fabric, `--label` naming it.",
        arguments: &[
            Argument {
                name: "command",
                description: "What to do: fabric, devices, pair, remove, share, read, log or simulate",
                required: true,
                values: Values::Fixed(crate::matter::COMMANDS),
            },
            Argument {
                name: "action",
                description: "For fabric: new, rotate or show; for devices: list or show; for remove, share and read: the device",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "setting",
                description: "For fabric new and rotate: the Matter.Fabric setting to write; for devices show: the device; for read: the endpoint's number",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "cluster",
                description: "For read: the cluster, by name or number, such as on_off or 0x0006",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "attribute",
                description: "For read: one attribute, by name or number; every one without it",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--root-key",
                value: Some("file"),
                description: "The fabric's root key file, which new makes",
                values: &[],
            },
            Flag {
                name: "--vendor-id",
                value: Some("id"),
                description: "Your company's vendor ID, in place of 0xFFF1",
                values: &[],
            },
            Flag {
                name: "--stdout",
                value: None,
                description: "Write the setting to a pipe, not .env.local",
                values: &[],
            },
            Flag {
                name: "--deployable",
                value: Some("name"),
                description: "Ask this deployable running here",
                values: &[],
            },
            Flag {
                name: "--label",
                value: Some("label"),
                description: "For pair: a label of up to 32 characters",
                values: &[],
            },
            Flag {
                name: "--forget",
                value: None,
                description: "For remove: forget an unreachable device",
                values: &[],
            },
            Flag {
                name: "--yes",
                value: None,
                description: "For remove --forget: don't ask first",
                values: &[],
            },
            Flag {
                name: "--window",
                value: Some("minutes"),
                description: "For share: minutes open, 3 to 15",
                values: &[],
            },
            Flag {
                name: "--since",
                value: Some("when"),
                description: "For log: since 2h ago, or a UTC time",
                values: &[],
            },
            Flag {
                name: "--device",
                value: Some("device"),
                description: "For log: one device's entries",
                values: &[],
            },
            Flag {
                name: "--by",
                value: Some("id"),
                description: "For log: one person's or service's entries",
                values: &[],
            },
            Flag {
                name: "--follow",
                value: None,
                description: "For log: each entry as it is written",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Make a fabric's keys, keeping the root key apart",
                command: "jadpo matter fabric new home_fabric --root-key ~/keys/home-fabric-root.pem",
            },
            Example {
                description: "Show the fabric the running app holds",
                command: "jadpo matter fabric show",
            },
            Example {
                description: "Pair a device on the network, typing the code it shows",
                command: "jadpo matter pair --label \"Hall light\"",
            },
            Example {
                description: "List the fabric's devices",
                command: "jadpo matter devices",
            },
            Example {
                description: "Take a device off the fabric",
                command: "jadpo matter remove 4c1e77a0",
            },
            Example {
                description: "Let another app pair a device too",
                command: "jadpo matter share 4c1e77a0",
            },
            Example {
                description: "Read a cluster of a device, as the device sends it",
                command: "jadpo matter read 9b20d3f1 1 occupancy_sensing",
            },
            Example {
                description: "Give the fabric a new intermediate key",
                command: "jadpo matter fabric rotate home_fabric --root-key ~/keys/home-fabric-root.pem",
            },
            Example {
                description: "The commands sent to one device in the last two hours",
                command: "jadpo matter log --device 4c1e77a0 --since 2h",
            },
            Example {
                description: "Add a simulated light to jadpo dev's fabric",
                command: "jadpo matter simulate dimmable_light --label \"Hall light\"",
            },
        ],
        arguments_rule: &rule::CLI_MATTER_ARGUMENTS,
        raises: &[
            &rule::CLI_CONFIG_GENERATE_REFUSED,
            &rule::MATTER_REMOVE_UNREACHABLE,
            &rule::MATTER_UNAVAILABLE,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::matter,
    },
    Command {
        name: "thread",
        synonyms: &[],
        group: "Production",
        summary: "Show the Thread radio",
        description: "Shows the running app's own Thread radio (External services, \"Thread \
                      networks\"): its serial device and firmware, the network it is on, Jadpo's role \
                      there and how many devices are reached through it and through border routers, or \
                      why the radio isn't in use and what to do. It asks the running app, `jadpo dev` or \
                      with `--deployable` a native deployable on this machine, and never opens the \
                      radio itself; for an app without one it lists the border routers on this \
                      network. `dataset fetch <setting>` reads a Thread network's credentials, its \
                      dataset, from a border router on this network, so new Thread devices can join \
                      through the app's Matter connection. Ask the border router's own app for a \
                      one-time code, then run `dataset fetch <setting>` while it is shown: it finds \
                      the border router, asks for the code at a hidden prompt, reads the dataset over \
                      the secure session the code opens, and writes the setting to `.env.local`, or \
                      with `--stdout` into a pipe. `--border-router` names one when several take a \
                      code. A code is tried once, and nothing is written unless the dataset was read \
                      whole; a setting that has a value is left alone.",
        arguments: &[
            Argument {
                name: "command",
                description: "What to do: dataset",
                required: false,
                values: Values::Fixed(crate::thread::COMMANDS),
            },
            Argument {
                name: "action",
                description: "For dataset: fetch",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "setting",
                description: "For dataset fetch: the Matter.ThreadDataset setting to write",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--border-router",
                value: Some("name"),
                description: "Ask the border router with this name",
                values: &[],
            },
            Flag {
                name: "--deployable",
                value: Some("name"),
                description: "Ask this deployable running here",
                values: &[],
            },
            Flag {
                name: "--stdout",
                value: None,
                description: "Write the dataset to a pipe, not .env.local",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See whether the app's radio is on its network",
                command: "jadpo thread",
            },
            Example {
                description: "Read the dataset of the border router showing a code",
                command: "jadpo thread dataset fetch home_thread_dataset",
            },
            Example {
                description: "Name the border router, when several show one",
                command: "jadpo thread dataset fetch home_thread_dataset --border-router \"Hall hub\"",
            },
        ],
        arguments_rule: &rule::CLI_THREAD_ARGUMENTS,
        raises: &[
            &rule::CLI_CONFIG_GENERATE_REFUSED,
            &rule::MATTER_UNAVAILABLE,
            &rule::THREAD_BORDER_ROUTER_UNAVAILABLE,
            &rule::THREAD_CODE_REFUSED,
            &rule::THREAD_FETCH_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::thread,
    },
    Command {
        name: "deliveries",
        synonyms: &["delivery"],
        group: "Production",
        summary: "Retry, dismiss or cancel deliveries",
        description: "Lists the deliveries of events to subscribers, and the schedules' runs, that need \
                      an operator (Background work): those that failed, those whose outcome is unknown, and \
                      those whose action, with several changing calls, diverged from the record of \
                      its steps, newest first, 20 a page; a route's steps whose client didn't retry \
                      within a day are listed as unfinished. --state lists those pending, running, \
                      dismissed, cancelled or abandoned instead. `retry` sends a failed or diverged \
                      delivery again on the app's next tick, with a fresh retry budget, or asks the \
                      app's tick to run a schedule whose latest run failed and waits for it; with \
                      --not-done, a step in doubt or that failed goes again under a new key. \
                      `dismiss` sets a failed one aside, `cancel` stops a pending one, and `resolve` \
                      settles one whose outcome is unknown, once the provider shows whether it \
                      happened: --not-done retries it. `show` lists one's recorded steps, never a \
                      request or an answer, and `abandon` ends one with several changing calls for \
                      good, keeping that list 30 days. Each action is logged in the database with \
                      who did it, and runs none of the app's code. An id is the last 8 hex digits \
                      the list shows, or more. The databases are the ones the stores' connections' \
                      settings give, or a running jadpo dev's, or the one --url names (with --store \
                      when there are several). Times are in UTC. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, show, retry, dismiss, cancel, resolve or abandon",
                required: false,
                values: Values::Fixed(crate::deliveries::ACTIONS),
            },
            Argument {
                name: "id",
                description: "The delivery's or schedule run's id, as the list shows it",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--state",
                value: Some("state"),
                description: "List those in this state instead",
                values: crate::deliveries::STATES,
            },
            Flag {
                name: "--page",
                value: Some("n"),
                description: "Which page of the list, from 1, newest first",
                values: &[],
            },
            Flag {
                name: "--done",
                value: None,
                description: "Resolve as done: the outside call happened",
                values: &[],
            },
            Flag {
                name: "--not-done",
                value: None,
                description: "It didn't happen: send it again",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the deliveries are in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--store",
                value: Some("name"),
                description: "The store --url's database is",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See what failed or is in doubt",
                command: "jadpo deliveries",
            },
            Example {
                description: "Deliver a failed delivery again, once the cause is fixed",
                command: "jadpo deliveries retry 4fa2c09e",
            },
            Example {
                description: "Settle one whose outside call happened",
                command: "jadpo deliveries resolve 9b0d44a1 --done",
            },
            Example {
                description: "See what is waiting to run",
                command: "jadpo deliveries --state pending",
            },
            Example {
                description: "List the steps of one with several changing calls",
                command: "jadpo deliveries show 7c31e0b2",
            },
            Example {
                description: "Send its step in doubt again, once the provider shows it didn't happen",
                command: "jadpo deliveries retry 7c31e0b2 --not-done",
            },
        ],
        arguments_rule: &rule::CLI_DELIVERIES_ARGUMENTS,
        raises: &[
            &rule::DELIVERIES_NOT_FOUND,
            &rule::DELIVERIES_UNAVAILABLE,
            &rule::DELIVERIES_WRONG_STATE,
            &rule::SCHEDULES_LEASE_HELD,
            &rule::SCHEDULES_NO_TICK,
            &rule::SCHEDULES_RUN_FAILED,
            &rule::SCHEDULES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::deliveries,
    },
    Command {
        name: "batches",
        synonyms: &["batch"],
        group: "Production",
        summary: "Watch and stop batch runs",
        description: "Lists the app's batch runs (Background work): its file reads and writes and its \
                      `batches.each` runs, those running first, then those that ended, newest \
                      first, 20 a page, each with its state, how far it is against its estimated \
                      total, and its problems. --state lists one state's. `show` shows one run's \
                      progress, when it started and last moved, when it should finish at the rate \
                      so far, why it failed, and its problems by row, column and rule, never a \
                      value, 20 a page with --page. `cancel` stops a running one after the batch in \
                      hand, as `batches.cancel` does, logged in the database with who asked; one \
                      that has ended is left as it is. It runs none of the app's code. An id is the \
                      last 8 hex digits the list shows, or more. The databases are the ones the \
                      stores' connections' settings give, or a running jadpo dev's, or the one \
                      --url names (with --store when there are several). Times are in UTC. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, show or cancel",
                required: false,
                values: Values::Fixed(crate::batches::ACTIONS),
            },
            Argument {
                name: "id",
                description: "The batch run's id, as the list shows it",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--state",
                value: Some("state"),
                description: "List those in this state only",
                values: crate::batches::STATE_VALUES,
            },
            Flag {
                name: "--page",
                value: Some("n"),
                description: "Which page of the list or problems, from 1",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the batch runs are in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--store",
                value: Some("name"),
                description: "The store --url's database is",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See the batch runs and how far each is",
                command: "jadpo batches",
            },
            Example {
                description: "See one run's progress and problems",
                command: "jadpo batches show 4fa2c09e",
            },
            Example {
                description: "Stop a run after the batch in hand",
                command: "jadpo batches cancel 4fa2c09e",
            },
        ],
        arguments_rule: &rule::CLI_BATCHES_ARGUMENTS,
        raises: &[
            &rule::BATCHES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::batches,
    },
    Command {
        name: "privacy",
        synonyms: &[],
        group: "Production",
        summary: "List data requests",
        description: "Lists the data requests people have made (Personal data): `requests` shows those \
                      still to finish, the nearest legal deadline first, 20 a page, with what was \
                      asked, how it started and how it stands. --state lists those in one state and \
                      --all every request, newest first. An alert says how many are past their \
                      deadline or within a week of it. It shows no address, only each request's id. \
                      The database is the one the store's connection's setting gives, or a running \
                      jadpo dev's, or the one --url names. Times are in UTC. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[Argument {
            name: "action",
            description: "What to do: requests",
            required: false,
            values: Values::Fixed(crate::privacy::ACTIONS),
        }],
        flags: &[
            Flag {
                name: "--state",
                value: Some("state"),
                description: "List those in this state instead",
                values: crate::privacy::STATES,
            },
            Flag {
                name: "--all",
                value: None,
                description: "List every request, newest first",
                values: &[],
            },
            Flag {
                name: "--page",
                value: Some("n"),
                description: "Which page of the list, from 1",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the requests are in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See what is still to finish, and how close its deadline is",
                command: "jadpo privacy requests",
            },
            Example {
                description: "See every erasure a provider has held up",
                command: "jadpo privacy requests --state stalled",
            },
        ],
        arguments_rule: &rule::CLI_PRIVACY_ARGUMENTS,
        raises: &[
            &rule::PRIVACY_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::privacy,
    },
    Command {
        name: "manifest",
        synonyms: &[],
        group: "Production",
        summary: "Send manifests to monitoring",
        description: "The manifest protocol (Built-in services): `send`, run as a deploy happens, checks the \
                      project and gives the monitoring product at the app's telemetry endpoint each \
                      deployable's manifest, or the one deployable it names, which its telemetry's \
                      `jadpo.build`, `jadpo.identity` and `jadpo.source` decode against. It reads the \
                      endpoint and credential as the deployed app does, from the environment and \
                      then `.env.local`, and no other setting. A product keeps a build's first \
                      manifest, so sending again is safe. `protocol` is the conformance test a \
                      monitoring product's CI runs against its own endpoint, with \
                      OTEL_EXPORTER_OTLP_HEADERS as its credential; it needs no project.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: send or protocol",
                required: true,
                values: Values::Fixed(crate::manifest::ACTIONS),
            },
            Argument {
                name: "target",
                description: "send's deployable, or protocol's endpoint",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "Give the monitoring product the builds being deployed",
                command: "jadpo manifest send",
            },
            Example {
                description: "Check that a product follows the protocol",
                command: "jadpo manifest protocol https://collector.example",
            },
        ],
        arguments_rule: &rule::CLI_MANIFEST_ARGUMENTS,
        raises: &[
            &rule::MANIFEST_SEND_FAILED,
            &rule::MANIFEST_PROTOCOL_MISMATCH,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::manifest,
    },
    Command {
        name: "search",
        synonyms: &[],
        group: "Production",
        summary: "Rebuild a search index",
        description: "Rebuilds the index an engine keeps an entity's words in, from the entity's \
                      records (Built-in services, \"An engine instead of PostgreSQL\"): `reindex <Entity>` \
                      sends each record's document through the connection its `search:` names, as \
                      the app keeps it after each commit, its searched fields and tenancy \
                      reference and nothing else, and reads it again once the engine has answered, \
                      so a record that changed or was erased meanwhile is sent again or taken out. \
                      A record erased before is gone, so it is never sent. The engine's address \
                      and credential are the connection's settings, read as jadpo dev reads them; \
                      the database is the one --url names, else the store's connection's setting, \
                      else a running jadpo dev's. It stops at the first refusal, saying how many \
                      were sent; sending a record again changes nothing, so it can be run again.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: reindex",
                required: true,
                values: Values::Fixed(crate::search::ACTIONS),
            },
            Argument {
                name: "entity",
                description: "The entity whose index to rebuild",
                required: false,
                values: Values::Declaration,
            },
        ],
        flags: &[Flag {
            name: "--url",
            value: Some("url"),
            description: "The database the entity's records are in",
            values: &[],
        }],
        examples: &[Example {
            description: "Rebuild the products' index after emptying it",
            command: "jadpo search reindex Product",
        }],
        arguments_rule: &rule::CLI_SEARCH_ARGUMENTS,
        raises: &[
            &rule::SEARCH_REINDEX_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::search,
    },
    Command {
        name: "runs",
        synonyms: &[],
        group: "Production",
        summary: "Check runs before a deploy",
        description: "Run against production before a deploy (Background work, \"Deploys\"): `unfinished` \
                      lists the unfinished runs of actions with several changing calls, and the \
                      batch runs still going, that the build named by --build changes, so they can \
                      be let finish first. The build is the checkout's, which must make the build \
                      named. A record whose action's steps the build changes stops as diverged when \
                      it runs again, one whose action no longer keeps steps would send them again, \
                      and a batch run whose call the build changes fails; the others resume. It \
                      reads no request, answer or key, and none of the app's settings beyond its \
                      connections' addresses. The databases are the ones the stores' connections' \
                      settings give, or a running jadpo dev's, or the one --url names (with --store \
                      when there are several). Times are in UTC. \
                      A D1 store's database is the local D1 under .jadpo/d1/, or with --remote its \
                      database on Cloudflare.",
        arguments: &[Argument {
            name: "action",
            description: "What to list: unfinished",
            required: true,
            values: Values::Fixed(crate::runs::ACTIONS),
        }],
        flags: &[
            Flag {
                name: "--build",
                value: Some("build id"),
                description: "The build being deployed, the checkout's",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database the runs are in",
                values: &[],
            },
            Flag {
                name: "--remote",
                value: None,
                description: "A D1 store's database on Cloudflare",
                values: &[],
            },
            Flag {
                name: "--store",
                value: Some("name"),
                description: "The store --url's database is",
                values: &[],
            },
        ],
        examples: &[Example {
            description: "See what a deploy would change, before deploying",
            command: "jadpo runs unfinished --build b_e20fc10f5474",
        }],
        arguments_rule: &rule::CLI_RUNS_ARGUMENTS,
        raises: &[&rule::RUNS_UNAVAILABLE, &rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::runs,
    },
    Command {
        name: "calls",
        synonyms: &[],
        group: "Look things up",
        summary: "Show provider calls in dev",
        description: "Lists the provider calls `jadpo dev` made (Debugging), oldest first: each \
                      call's id, its operation, where its answer came from (generated, scripted or \
                      sandbox), how it ended, how long it took and its request. Calls are faked \
                      unless a connection's `development: { sandbox: }` lets them through to the \
                      provider's sandbox. `show` prints one call in full, what was sent and what \
                      came back, never a credential; `script` sets the next answer of an operation \
                      `jadpo dev` fakes: one of its failures by its code, or `unavailable`, \
                      `lost`, `in_use` or `misconfigured`. The log keeps the last 500 calls in \
                      build/dev/, which is never committed.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, show or script",
                required: false,
                values: Values::Fixed(crate::calls::ACTIONS),
            },
            Argument {
                name: "call",
                description: "The call's id for show; the operation for script",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "answer",
                description: "The next answer, for script",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--connection",
                value: Some("connection"),
                description: "List only this connection's calls",
                values: &[],
            },
            Flag {
                name: "--operation",
                value: Some("operation"),
                description: "List only this operation's calls",
                values: &[],
            },
            Flag {
                name: "--request",
                value: Some("id"),
                description: "List only the calls this request made",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See the calls the app made",
                command: "jadpo calls",
            },
            Example {
                description: "See what one call sent and what came back",
                command: "jadpo calls show call_31",
            },
            Example {
                description: "Make the next payment's card declined",
                command: "jadpo calls script stripe.payment_intents.create card_declined",
            },
        ],
        arguments_rule: &rule::CLI_CALLS_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
        ],
        run: commands::calls,
    },
    Command {
        name: "trace",
        synonyms: &[],
        group: "Look things up",
        summary: "Show what one request did",
        description: "Shows one request's timeline from what `jadpo dev` keeps on this machine \
                      (Debugging): the route and the caller, each action, query and write with its \
                      time, its rows and its SQL with placeholders, each provider call with what \
                      was sent and what came back, each step's state, the failure and where it \
                      was raised, and the outcome: committed or rolled back, the events emitted \
                      and the subscribers they ran. It takes any start of a request's id or its \
                      trace's id, or the id of a failed test's trace `jadpo test --keep-failed` \
                      kept. A parameter is shown as a value, or text as its keyed hash; \
                      `--full` shows each statement and value whole.",
        arguments: &[Argument {
            name: "id",
            description: "The request's id, its trace's, or a kept test trace's",
            required: true,
            values: Values::Fixed(&[]),
        }],
        flags: &[Flag {
            name: "--full",
            value: None,
            description: "Show each statement and value whole",
            values: &[],
        }],
        examples: &[
            Example {
                description: "See what a request did",
                command: "jadpo trace req_0b1e",
            },
            Example {
                description: "See a failed test's kept trace",
                command: "jadpo trace t-7f3a9c1e",
            },
        ],
        arguments_rule: &rule::CLI_TRACE_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::trace,
    },
    Command {
        name: "watch",
        synonyms: &[],
        group: "Look things up",
        summary: "Wait for code to run and show it",
        description: "Waits for one part of the code to run in `jadpo dev` on this machine and \
                      shows each run of it (Debugging): a route, action, query, subscriber, schedule, \
                      provider operation (`call`), domain or file, named as the compiler knows it. \
                      Each match shows the step that ran: its inputs, its output or failure, the \
                      queries, writes and calls inside it with their times and values, each step's \
                      state, the events it emitted and its request id, which `jadpo trace` opens. \
                      Values are shown in full, read from what `jadpo dev` keeps out of git, never a \
                      secret. It watches from the moment it is run, so start it in the background, \
                      trigger the flow, and wait for it to end: `--once` ends it after the first \
                      match, `--count` after that many, and `--timeout` when that long passes, \
                      which is an error when it saw too few. `--json` gives each match as a \
                      document on a line of its own.",
        arguments: &[
            Argument {
                name: "kind",
                description: "What to watch",
                required: true,
                values: Values::Fixed(WATCH_KINDS),
            },
            Argument {
                name: "name",
                description: "Its name as the compiler knows it",
                required: true,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--failed",
                value: None,
                description: "Show only runs that failed",
                values: &[],
            },
            Flag {
                name: "--faulted",
                value: None,
                description: "Show only runs that faulted",
                values: &[],
            },
            Flag {
                name: "--once",
                value: None,
                description: "Stop after the first match",
                values: &[],
            },
            Flag {
                name: "--count",
                value: Some("n"),
                description: "Stop after this many matches",
                values: &[],
            },
            Flag {
                name: "--timeout",
                value: Some("duration"),
                description: "Stop when this long has passed, as `30s`",
                values: &[],
            },
            Flag {
                name: "--full",
                value: None,
                description: "Show values whole, and what ran inside",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Wait for an action's next run, as data, then stop",
                command: "jadpo watch action widgets.make_widget --once --json",
            },
            Example {
                description: "Show everything a domain runs",
                command: "jadpo watch domain billing",
            },
            Example {
                description: "Show each failed call to a provider operation",
                command: "jadpo watch call stripe.payment_intents.create --failed",
            },
            Example {
                description: "Show what a file's code does when it runs",
                command: "jadpo watch file domains/widgets/actions/make_widget.jadpo",
            },
        ],
        arguments_rule: &rule::CLI_WATCH_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::CLI_WATCH_TIMED_OUT,
        ],
        run: commands::watch,
    },
    Command {
        name: "incident",
        synonyms: &[],
        group: "Look things up",
        summary: "Explain a production event",
        description: "Explains production events from log text (Debugging): a file, standard input \
                      (`-`), or, with no argument in a terminal, text given at its prompt. It finds \
                      each `operation.failed` and `failure.rejected` event inside whatever wraps it, \
                      keeps one a request, and puts the requests that ended at the same place \
                      in one block. For each it names the line in the build that ran, rebuilt from the \
                      commit the event's build stamp names, with the release of Jadpo that made it, \
                      fetched as a pinned release is, and checked against its build id, with \
                      the lines around it, then where that code is now, found by its stable \
                      identity, or says it changed, was removed or was split, and draws the event's \
                      path against that build as `jadpo path` does. The text is read as \
                      untrusted: nothing in it is run or followed.",
        arguments: &[Argument {
            name: "file",
            description: "The log text: a file, or `-` for standard input",
            required: false,
            values: Values::Path,
        }],
        flags: &[Flag {
            name: "--full",
            value: None,
            description: "List every place and request",
            values: &[],
        }],
        examples: &[
            Example {
                description: "Explain the events saved to a file",
                command: "jadpo incident event.json",
            },
            Example {
                description: "Explain what the clipboard holds",
                command: "pbpaste | jadpo incident -",
            },
        ],
        arguments_rule: &rule::CLI_INCIDENT_ARGUMENTS,
        raises: &[
            &rule::CLI_INCIDENT_INVALID,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::incident,
    },
    Command {
        name: "path",
        synonyms: &[],
        group: "Look things up",
        summary: "Draw the way a request went",
        description: "Draws the way one request went through the app from its path alone \
                      (Built-in services, \"Path IDs\"): the route, each action and function it ran, \
                      each choice and the line it took, the ways each loop's turns took, the \
                      queries and writes on the way, and where each returned or stopped. A \
                      request's telemetry carries its build as `jadpo.build` and its path as \
                      `jadpo.path`, and its failure's and fault's events `path`; `dev` is the \
                      build `jadpo dev` runs. It reads the path against that build's manifest, \
                      as the manifest protocol gives a monitoring product, so it draws what the \
                      product would; a build this source doesn't make can't be drawn.",
        arguments: &[
            Argument {
                name: "build",
                description: "The build the request ran: `dev`, or a build id",
                required: true,
                values: Values::Fixed(&[]),
            },
            Argument {
                name: "path",
                description: "The path the request carries, as `jadpo.path`",
                required: true,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "Draw a path `jadpo dev` recorded",
                command: "jadpo path dev 37",
            },
            Example {
                description: "Draw a path a deployed build recorded",
                command: "jadpo path b_9a1f03c6d2e4 4177",
            },
        ],
        arguments_rule: &rule::CLI_PATH_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::path,
    },
    Command {
        name: "replay",
        synonyms: &[],
        group: "Look things up",
        summary: "Replay a request a deployment recorded",
        description: "Runs on this machine a failing request a deployment recorded and says \
                      whether it gets the same results (Debugging, \"Replaying a production \
                      request\"): the same status, code and path. A deployment that sets \
                      JADPO_RECORD_FAILING_REQUESTS=true logs each failing request as a \
                      `request.recorded` event, its personal data as keyed hashes, and every \
                      deployment logs a page's fault as one. The command \
                      reads that event from a file of the deployment's log, or from standard \
                      input with `-`, and runs the request as a route test it never saves: the \
                      records it read made in a throwaway database, its providers' answers given \
                      by fakes, its clock and its random bytes as recorded, and personal data \
                      given generated values. Nothing reaches production or a provider, and \
                      nothing is written in the project.",
        arguments: &[Argument {
            name: "log",
            description: "The file the recording was saved to, or - for standard input",
            required: true,
            values: Values::Path,
        }],
        flags: &[Flag {
            name: "--request",
            value: Some("id"),
            description: "The request to replay: any start of its id",
            values: &[],
        }],
        examples: &[
            Example {
                description: "Replay the recording saved from the log",
                command: "jadpo replay recording.log",
            },
            Example {
                description: "Replay one of several, piped in",
                command: "pbpaste | jadpo replay - --request req_0b1e",
            },
        ],
        arguments_rule: &rule::CLI_REPLAY_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::REPLAY_DIFFERED,
            &rule::TEST_DATABASE_UNAVAILABLE,
        ],
        run: commands::replay,
    },
    Command {
        name: "console",
        synonyms: &["dashboard"],
        group: "Look things up",
        summary: "Open the developer console",
        description: "Opens the developer console `jadpo dev` serves while it runs (Debugging), in \
                      your browser: the requests it answered and each one's trace, errors by where \
                      they happened, the slowest routes and queries, the app's logs and metrics, \
                      the mail caught and the traces failed tests kept. It only reads. --no-open \
                      only prints its address, as --json and a run outside a terminal do.",
        arguments: &[],
        flags: &[Flag {
            name: "--no-open",
            value: None,
            description: "Print the address without opening it",
            values: &[],
        }],
        examples: &[Example {
            description: "See what your app just did",
            command: "jadpo console",
        }],
        arguments_rule: &rule::CLI_CONSOLE_ARGUMENTS,
        raises: &[
            &rule::CONSOLE_NOT_RUNNING,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::console,
    },
    Command {
        name: "traces",
        synonyms: &[],
        group: "Look things up",
        summary: "List the requests jadpo dev traced",
        description: "Lists the requests `jadpo dev` answered, from the traces it keeps on this \
                      machine (Debugging): each request's id, route, how it ended, how long it took, \
                      how many spans it has and its trace's id, oldest first. The filters choose \
                      requests by route, action, domain, failure, slowness and request id; \
                      `--follow` keeps printing as new ones arrive. `jadpo dev` keeps every \
                      trace, whatever `telemetry: { detail: }` sends, the last 500 in build/dev/, \
                      which is never committed.",
        arguments: &[],
        flags: TELEMETRY_FLAGS,
        examples: &[
            Example {
                description: "See the requests the app answered",
                command: "jadpo traces",
            },
            Example {
                description: "See the slow ones",
                command: "jadpo traces --slower-than 200ms",
            },
        ],
        arguments_rule: &rule::CLI_TRACES_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::traces,
    },
    Command {
        name: "metrics",
        synonyms: &[],
        group: "Look things up",
        summary: "Add up the metrics jadpo dev kept",
        description: "Adds up the metrics of the requests `jadpo dev` answered (Debugging): the \
                      runtime's own, per route, action, query and provider call, and the app's \
                      own from `monitoring.jadpo`, a line for each series, with how many values \
                      it has and what they come to. The filters choose which requests are added \
                      up; `--follow` adds them up again as new ones arrive.",
        arguments: &[],
        flags: TELEMETRY_FLAGS,
        examples: &[
            Example {
                description: "See every metric",
                command: "jadpo metrics",
            },
            Example {
                description: "See one route's",
                command: "jadpo metrics --route \"POST /greeting\"",
            },
        ],
        arguments_rule: &rule::CLI_METRICS_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::metrics,
    },
    Command {
        name: "logs",
        synonyms: &[],
        group: "Look things up",
        summary: "List the log events jadpo dev kept",
        description: "Lists the events the app logged under `jadpo dev` (Debugging), oldest first: \
                      each one's time, level, event, request and fields, which never hold a \
                      value the log's rules hash. `--level` lists events from that level up; \
                      the other filters choose the requests whose events are listed; \
                      `--follow` keeps printing as new ones arrive.",
        arguments: &[],
        flags: LOG_FLAGS,
        examples: &[
            Example {
                description: "See what the app logged",
                command: "jadpo logs",
            },
            Example {
                description: "See what should be looked at",
                command: "jadpo logs --level warn",
            },
        ],
        arguments_rule: &rule::CLI_LOGS_ARGUMENTS,
        raises: &[&rule::TOOLCHAIN_PROJECT_NOT_FOUND],
        run: commands::logs,
    },
    Command {
        name: "email",
        synonyms: &["mail"],
        group: "Look things up",
        summary: "Read the dev inbox and check mail",
        description: "Reads the inbox `jadpo dev` catches every mail in (Built-in services), so nothing \
                      leaves the machine: `list` shows each mail's id, email, address, subject and \
                      health, oldest first; `show` prints one with its text (`--html` for its \
                      HTML), its links numbered, its attachments and what Jadpo's health checks \
                      found, each with its fix; `links` lists its links; `open` opens one, by its \
                      number or written out, in the browser (`$BROWSER`, else the system's); \
                      `clear` empties the inbox. A health score is an early indication only: it \
                      can't predict whether any provider puts a mail in the inbox. `check-domain` \
                      reads the sending domain's SPF, DKIM (with `--selector`) and DMARC records, \
                      the domain given or `email: { from: }`'s, and the records the email \
                      connection's mail package says its provider needs. The inbox keeps the last 200 mails \
                      in build/dev/, which is never committed.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list, show, links, open, clear or check-domain",
                required: false,
                values: Values::Fixed(crate::email::ACTIONS),
            },
            Argument {
                name: "mail",
                description: "The mail's id for show, links and open; the domain for check-domain",
                required: false,
                values: Values::Id,
            },
            Argument {
                name: "link",
                description: "The link to open, by its number or written out",
                required: false,
                values: Values::Id,
            },
        ],
        flags: &[
            Flag {
                name: "--to",
                value: Some("address"),
                description: "List only the mail sent to this address",
                values: &[],
            },
            Flag {
                name: "--html",
                value: None,
                description: "Show the mail's HTML instead of its text",
                values: &[],
            },
            Flag {
                name: "--selector",
                value: Some("name"),
                description: "A DKIM selector check-domain reads",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See the mail the app sent",
                command: "jadpo email",
            },
            Example {
                description: "Read a sign-in email and its links",
                command: "jadpo email show mail_3",
            },
            Example {
                description: "Follow its first link in the browser",
                command: "jadpo email open mail_3 1",
            },
            Example {
                description: "Check the sending domain's records, the provider's own included",
                command: "jadpo email check-domain",
            },
        ],
        arguments_rule: &rule::CLI_EMAIL_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::EMAIL_BROWSER_FAILED,
        ],
        run: commands::email,
    },
    Command {
        name: "why",
        synonyms: &[],
        group: "Look things up",
        summary: "Explain a decision the language made",
        description: "Explains one decision the language made for you (Debugging), from what the \
                      compiler knows, what jadpo dev kept and the local database, saying so when it \
                      doesn't know, and ends with the .jadpo place that made it. A request's id \
                      (req_…) says whether policy concealed or refused a record, a lifecycle hid \
                      one, the route needed signing in, or the app's own code failed, and which \
                      reads a cache served and which events it emitted; --query says where one \
                      query's read came from. An event's id (evt_…) says which subscribers ran \
                      for it and why others didn't; a delivery's id, each attempt. A record and a \
                      caller (<Entity> <id> --as <user>) says whether normal reads see it and \
                      which grant lists were checked against which facts, and how the caller signed \
                      in when a role needs a way in. With --log, a request's id is read from \
                      production's log text instead, as jadpo incident reads it, explaining only \
                      what the log recorded. A schedule's name says why it didn't run, or how its \
                      last run went.",
        arguments: &[
            Argument {
                name: "subject",
                description: "A request, event or delivery id, an entity, or a schedule's name",
                required: true,
                values: Values::Schedule,
            },
            Argument {
                name: "id",
                description: "With an entity, the record's id",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--query",
                value: Some("name"),
                description: "Where a request's query read came from",
                values: &[],
            },
            Flag {
                name: "--as",
                value: Some("user"),
                description: "The user a record's grants are checked for",
                values: &[],
            },
            Flag {
                name: "--log",
                value: Some("file"),
                description: "A production log to read it from; - is stdin",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "The database to read from",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Find out why a request answered as it did",
                command: "jadpo why req_0b1e",
            },
            Example {
                description: "Find out where a query's read came from",
                command: "jadpo why req_5d3e --query open_notes",
            },
            Example {
                description: "Find out why a request failed in production",
                command: "jadpo why req_0b1e --log export.txt",
            },
            Example {
                description: "See which subscribers ran for an event",
                command: "jadpo why evt_7c21",
            },
            Example {
                description: "See why someone can't read a record",
                command: "jadpo why Invoice 0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1df1 --as 0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1da7",
            },
            Example {
                description: "Find out why a schedule hasn't run",
                command: "jadpo why nightly_digest",
            },
        ],
        arguments_rule: &rule::CLI_WHY_ARGUMENTS,
        raises: &[
            &rule::SCHEDULES_UNAVAILABLE,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::why,
    },
    Command {
        name: "declines",
        synonyms: &[],
        group: "Change safely",
        summary: "List or clear declines",
        description: "A judgement-call error, such as a helper like a library's, can be declined with \
                      a reason: a `decline <rule>: \"<reason>\"` line above the declaration it is \
                      on. `list` shows every decline with its rule, place and reason, so each can \
                      be reviewed. `clear` removes the decline lines, so each finding comes back and \
                      jadpo check fails until it is fixed or declined again: after a compiler \
                      upgrade, a new standard type, or as a periodic sweep. `--rule` and a path \
                      narrow both.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: list or clear",
                required: true,
                values: Values::Fixed(crate::declines::ACTIONS),
            },
            Argument {
                name: "path",
                description: "Only the declines in this file or folder",
                required: false,
                values: Values::Path,
            },
        ],
        flags: &[Flag {
            name: "--rule",
            value: Some("id"),
            description: "Only the declines of this rule",
            values: &[],
        }],
        examples: &[
            Example {
                description: "See every decline and its reason",
                command: "jadpo declines list",
            },
            Example {
                description: "Decide again every similar-helper decline",
                command: "jadpo declines clear --rule library.similar_exists",
            },
            Example {
                description: "List the declines in shared/ as data for tools",
                command: "jadpo declines list shared --json",
            },
        ],
        arguments_rule: &rule::CLI_DECLINES_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::declines,
    },
    Command {
        name: "domain",
        synonyms: &[],
        group: "Change safely",
        summary: "Rename or reshape a domain",
        description: "Move a domain's files and update every call into them (Project layout and modules; Tools; Review and records). \
                      `rename` moves the domain's folder and every place code names the domain; \
                      the identity registry (database/identities.jadpo_record) gets one line, \
                      which its types, functions and constants follow, so stored data, \
                      deliveries and the review still know each thing. `merge` moves every file \
                      of one domain to the same place in another, a call between the two losing \
                      its qualifier. `split` moves the declarations named, with their tests, \
                      templates and prompts, to a new domain, only along a seam: a reference \
                      across it is refused, naming the command that moves all it reaches. The \
                      records the move changes are written again, and `jadpo check` asks for \
                      the acceptance a renamed or new domain needs. A name that is taken or \
                      isn't one, two private names or files at one place, and a split across \
                      references are refused before anything changes; a move whose result \
                      would have an error the project didn't have changes nothing and shows \
                      that error.",
        arguments: &[
            Argument {
                name: "action",
                description: "Which move to make",
                required: true,
                values: Values::Fixed(crate::domain::ACTIONS),
            },
            Argument {
                name: "domain",
                description: "The domain to move",
                required: true,
                values: Values::Domain,
            },
            Argument {
                name: "to",
                description: "The new name, the new domain or the one to join",
                required: true,
                values: Values::Domain,
            },
            Argument {
                name: "names",
                description: "For split, the declarations that move",
                required: false,
                values: Values::Declaration,
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "Give a domain a new name, keeping every key",
                command: "jadpo domain rename planning plans",
            },
            Example {
                description: "Move the notes part of a domain to a new one",
                command: "jadpo domain split planning notes Note add_note list_notes",
            },
            Example {
                description: "Move one domain into another",
                command: "jadpo domain merge notes planning",
            },
        ],
        arguments_rule: &rule::CLI_DOMAIN_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::domain,
    },
    Command {
        name: "fix",
        synonyms: &[],
        group: "Change safely",
        summary: "Fix a standard type's finding",
        description: "When a Jadpo release adds a standard type the application already names \
                      for its own, jadpo check reports the clash (type.standard_clash), and a \
                      type with a standard type's shape under another name is \
                      type.standard_exists. With no arguments, fix lists each such finding and \
                      the fixes it takes. `swap` makes every reference use the standard type, \
                      reading each matched field by the standard field's name, and deletes the \
                      declaration. `rename` gives the application's declaration a new name, at \
                      the declaration, every reference that can see it and the file named after \
                      it. A fix whose result would have an error the project didn't have \
                      changes nothing and shows that error. The editor's quick fix makes the \
                      same swap.",
        arguments: &[
            Argument {
                name: "name",
                description: "The declaration to fix, as its finding names it",
                required: false,
                values: Values::Fixed(&[]),
            },
            Argument {
                name: "fix",
                description: "How to fix it: swap or rename",
                required: false,
                values: Values::Fixed(crate::fix::FIXES),
            },
            Argument {
                name: "new-name",
                description: "The new name, for rename",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "See what can be fixed after an upgrade",
                command: "jadpo fix",
            },
            Example {
                description: "Use the standard Uuid instead of the app's own",
                command: "jadpo fix Uuid swap",
            },
            Example {
                description: "Keep the app's own type under another name",
                command: "jadpo fix Uuid rename RoomReference",
            },
        ],
        arguments_rule: &rule::CLI_FIX_ARGUMENTS,
        raises: &[
            &rule::TYPE_STANDARD_CLASH,
            &rule::TYPE_STANDARD_EXISTS,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::fix,
    },
    Command {
        name: "rename",
        synonyms: &[],
        group: "Change safely",
        summary: "Rename a declaration or field everywhere",
        description: "Rename a declaration or a field (Tools; Review and records): at its declaration and \
                      every place code names it, the fields copied from it with `pick:` among \
                      them, moving the file named after it. The identity registry \
                      (database/identities.jadpo_record) records the name it was born with, so a \
                      stored field keeps its column and an entity its table, and the records the \
                      rename changes are written again. A new name already in use, or one that \
                      isn't a name for its kind, is refused before anything changes; a rename \
                      whose result would have an error the project didn't have changes nothing \
                      and shows that error. Name a field after its entity or type \
                      (`Invoice.amount`); its new name is its own (`total`).",
        arguments: &[
            Argument {
                name: "name",
                description: "The declaration or field to rename, as code writes it",
                required: true,
                values: Values::Declaration,
            },
            Argument {
                name: "new-name",
                description: "Its new name",
                required: true,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "Rename an action, its file and every call",
                command: "jadpo rename greet salute",
            },
            Example {
                description: "Rename a stored field, keeping its column",
                command: "jadpo rename Invoice.amount total",
            },
        ],
        arguments_rule: &rule::CLI_RENAME_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::rename,
    },
    Command {
        name: "suggest",
        synonyms: &[],
        group: "Change safely",
        summary: "Hint where a standard type or operation fits",
        description: "Formats, then scans the project for code that could use a standard type or \
                      operation: hand-rolled money, durations, quantities, points, validation \
                      patterns and loops, found by the signals each standard type's entry holds. \
                      It never edits: each finding is numbered (S1, S2...) for the agent to act on, \
                      and the report ends with the routine to follow. `ignore` keeps a finding \
                      quiet until its code changes, in the committed \
                      ignored_suggestions.jadpo_record. `found` records something the scan \
                      missed, before the code changes, and teaches it so the next scan finds the \
                      same pattern, in the committed taught_suggestions.jadpo_record. `share` \
                      sends the hashes of what was learned to Jadpo HQ at once, shows exactly \
                      what it would send of the snippets HQ asks for, and sends them only with \
                      `--approve`, after a person said yes; `suggestions { share: false }` in \
                      app.jadpo or JADPO_SUGGEST_SHARE=off turns sharing off. `--catalogue` \
                      lists every signal.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do besides scanning: ignore, found or share",
                required: false,
                values: Values::Fixed(crate::suggestions::ACTIONS),
            },
            Argument {
                name: "subject",
                description: "For ignore, the suggestion's number; for found, <file>:<line>",
                required: false,
                values: Values::Fixed(&[]),
            },
            Argument {
                name: "what",
                description: "For ignore, the reason; for found, the type or operation",
                required: false,
                values: Values::Fixed(&[]),
            },
            Argument {
                name: "why",
                description: "For found, the reason",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--catalogue",
                value: None,
                description: "List every signal the scan looks for",
                values: &[],
            },
            Flag {
                name: "--approve",
                value: None,
                description: "Send what HQ asked for, after a person's yes",
                values: &[],
            },
            Flag {
                name: "--decline",
                value: None,
                description: "Drop the snippets HQ asked for, sending none",
                values: &[],
            },
            Flag {
                name: "--new-token",
                value: None,
                description: "Replace the project token, then share",
                values: &[],
            },
            Flag {
                name: "--unattended",
                value: None,
                description: "Send only hashes; also when CI is set",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "Find where the code could use a standard type",
                command: "jadpo suggest",
            },
            Example {
                description: "Keep the first suggestion quiet, with the reason",
                command: "jadpo suggest ignore S1 \"Basis points, not money\"",
            },
            Example {
                description: "Record a miss before fixing it",
                command: "jadpo suggest found domains/shop/actions/pence_of.jadpo:5 Money \"Pence held as Int\"",
            },
            Example {
                description: "See every signal it looks for",
                command: "jadpo suggest --catalogue",
            },
            Example {
                description: "Send what was learned to Jadpo HQ",
                command: "jadpo suggest share",
            },
            Example {
                description: "Send the snippets HQ asked for, after the person said yes",
                command: "jadpo suggest share --approve",
            },
        ],
        arguments_rule: &rule::CLI_SUGGEST_ARGUMENTS,
        raises: &[
            &rule::SUGGEST_RECORD_INVALID,
            &rule::SUGGEST_SHARE_FAILED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
        ],
        run: commands::suggest,
    },
    Command {
        name: "translations",
        synonyms: &[],
        group: "Change safely",
        summary: "Keep translations up to date",
        description: "The text the server writes for its readers is translated in Jadpo itself (Configuration). \
                      `missing` lists, by language file, the wording a locale lacks (and what an \
                      in-progress locale falls back on), the translations made from default wording \
                      that has since changed, and, with `translations: { review: \
                      TranslationReview.required }`, the wording waiting for acceptance. `unused` \
                      lists the messages no code calls. `update` records, in each translations \
                      folder's sources.jadpo_record, which default wording each translation was \
                      made from. `accept` records a person's acceptance of a locale's changed \
                      wording, and never of a stale translation. `builtin` lists Jadpo's own \
                      messages the application can show, with their fields and the wording to \
                      translate from. `export` writes every message, its description and its \
                      wording for a locale as XLIFF 2.0 or JSON, for Crowdin, Lokalise or any \
                      service that reads them, and `import` reads the translations back, checks \
                      them as the language files are checked, and writes the language files and \
                      the record, or writes nothing.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: missing, unused, update, accept, builtin, export or import",
                required: true,
                values: Values::Fixed(crate::translations::ACTIONS),
            },
            Argument {
                name: "locale",
                description: "The locale to list, accept or export, such as fr_fr; for import, the file to read",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--format",
                value: Some("format"),
                description: "For export: xliff (default) or json",
                values: crate::exchange::command::FORMATS,
            },
            Flag {
                name: "--out",
                value: Some("folder"),
                description: "For export: the folder to write to",
                values: &[],
            },
            Flag {
                name: "--locale",
                value: Some("locale"),
                description: "For import: the locale of a JSON file",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See what is left to translate",
                command: "jadpo translations missing",
            },
            Example {
                description: "Write every locale's wording for a translation service",
                command: "jadpo translations export",
            },
            Example {
                description: "Read back what the service translated",
                command: "jadpo translations import build/translations/fr_fr.xlf",
            },
            Example {
                description: "Record the translations just written",
                command: "jadpo translations update",
            },
            Example {
                description: "Accept the French wording after reading it",
                command: "jadpo translations accept fr_fr",
            },
            Example {
                description: "List the messages nothing calls as data for tools",
                command: "jadpo translations unused --json",
            },
            Example {
                description: "See Jadpo's own messages to word for a new locale",
                command: "jadpo translations builtin",
            },
        ],
        arguments_rule: &rule::CLI_TRANSLATIONS_ARGUMENTS,
        raises: &[
            &rule::TRANSLATION_EXCHANGE_FILE_INVALID,
            &rule::TRANSLATION_EXCHANGE_UNIT_UNKNOWN,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_SOURCE_READ_FAILED,
        ],
        run: commands::translations,
    },
    Command {
        name: "new",
        synonyms: &[],
        group: "Set up",
        summary: "Start a project",
        description: "Write a new project into a folder that doesn't exist yet or is empty: \
                      app.jadpo on this jadpo's release line, config.jadpo, the domains/, \
                      database/ and tests/ folders, and one small domain with a route, \
                      the action it runs, its line in policy.jadpo, its API record and a route \
                      test. It passes `jadpo check`, `jadpo fmt --check` and `jadpo test` as \
                      written. Beside them: an AGENTS.md saying what Jadpo is and where its docs \
                      are, a .gitignore keeping build/ out of git, and a .gitattributes keeping \
                      record diffs readable. A folder that holds anything is refused, and nothing \
                      in it is changed. It writes GitHub's workflow running `jadpo ci`, \
                      .github/workflows/jadpo.yml, its one hidden folder; `--ci gitlab` writes \
                      .gitlab-ci.yml instead, and `--ci none` neither.",
        arguments: &[Argument {
            name: "name",
            description: "The project's folder, made if it doesn't exist",
            required: true,
            values: Values::Path,
        }],
        flags: &[Flag {
            name: "--ci",
            value: Some("<host>"),
            description: "The CI file to write: github, gitlab or none",
            values: NEW_CI,
        }],
        examples: &[
            Example {
                description: "Start a project in a new folder",
                command: "jadpo new my-app",
            },
            Example {
                description: "Start one in the empty folder you're in",
                command: "jadpo new .",
            },
            Example {
                description: "Start one that GitLab runs `jadpo ci` for",
                command: "jadpo new my-app --ci gitlab",
            },
        ],
        arguments_rule: &rule::CLI_NEW_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_SCAFFOLD_DESTINATION_EXISTS,
            &rule::TOOLCHAIN_SCAFFOLD_DESTINATION_NOT_EMPTY,
            &rule::TOOLCHAIN_SCAFFOLD_NAME_INVALID,
            &rule::TOOLCHAIN_SCAFFOLD_READ_FAILED,
            &rule::TOOLCHAIN_SCAFFOLD_WRITE_FAILED,
        ],
        run: commands::new,
    },
    Command {
        name: "config",
        synonyms: &[],
        group: "Set up",
        summary: "Check and set local settings",
        description: "Settings are what `config.jadpo` declares: values a deployment provides, \
                      each read from the environment variable named after it in capitals. `check` \
                      lists every setting as set, default, missing or invalid against this \
                      machine's values, the process's environment over `.env.local`, and shows \
                      each problem with the command that fixes it; it never prints a value. \
                      `set` asks for one setting's value at a prompt, hidden when it is secret, \
                      checks it against the setting's type and stores it in `.env.local`, which \
                      it keeps out of git. A value is never an argument, so it cannot reach a \
                      shell history, a log or a chat. `move` makes a constant a setting: a field \
                      of its name and type in `config { }` with its value as `default:`, the \
                      constant deleted and every read rewritten to `config.<name>`; it refuses, \
                      changing nothing, a type a setting can't hold, a name a setting has, and a \
                      read in a query, an update by `id`, a backfill or another constant. \
                      `set <key> --generate` stores a new key, 32 random bytes, in `.env.local` and \
                      prints nothing; `generate <key>` writes a new key into a pipe and refuses a \
                      terminal; for a `Matter.ThreadDataset` each makes a new Thread network's \
                      dataset. `rotation` counts the sealed rows still under \
                      `FIELD_ENCRYPTION_KEY_PREVIOUS`, so you know when it can go. `push \
                      --workers <program>` asks Cloudflare, through Wrangler, which of a Workers \
                      program's settings it already holds, asks at a prompt for each one it \
                      lacks, checks them and stores them all as the Worker's secrets; it never \
                      deletes anything there, and `--dry-run` shows how each stands.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do",
                required: true,
                values: Values::Fixed(crate::config::ACTIONS),
            },
            Argument {
                name: "field",
                description: "The setting to store a value for, or the constant to move",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[
            Flag {
                name: "--generate",
                value: None,
                description: "With `set`, make a value, printing nothing",
                values: &[],
            },
            Flag {
                name: "--url",
                value: Some("url"),
                description: "With `rotation`, the database to read",
                values: &[],
            },
            Flag {
                name: "--workers",
                value: Some("program"),
                description: "With `push`, the Workers program",
                values: &[],
            },
            Flag {
                name: "--env",
                value: Some("name"),
                description: "With `push`, the Wrangler environment",
                values: &[],
            },
            Flag {
                name: "--set",
                value: Some("setting"),
                description: "With `push`, also ask for this setting",
                values: &[],
            },
            Flag {
                name: "--reset",
                value: Some("setting"),
                description: "With `push`, ask again and replace it",
                values: &[],
            },
            Flag {
                name: "--dry-run",
                value: None,
                description: "With `push`, show how each stands",
                values: &[],
            },
        ],
        examples: &[
            Example {
                description: "See which settings still need a value",
                command: "jadpo config check",
            },
            Example {
                description: "Store the values a Worker lacks on Cloudflare, typed at a prompt",
                command: "jadpo config push --workers web",
            },
            Example {
                description: "Make the key encrypted fields are sealed with, seen by no one",
                command: "jadpo config set field_encryption_key --generate",
            },
            Example {
                description: "Send a new key straight to a secret manager",
                command: "jadpo config generate field_encryption_key | wrangler secret put FIELD_ENCRYPTION_KEY",
            },
            Example {
                description: "See when the previous field key can be removed",
                command: "jadpo config rotation",
            },
            Example {
                description: "Store a secret without typing it anywhere it is kept",
                command: "jadpo config set session_signing_key",
            },
            Example {
                description: "List the settings as data for tools",
                command: "jadpo config check --json",
            },
            Example {
                description: "Make a constant a value each deployment can set",
                command: "jadpo config move limits.max_retries",
            },
        ],
        arguments_rule: &rule::CLI_CONFIG_ARGUMENTS,
        raises: &[
            &rule::CONFIGURATION_MOVE_TYPE_UNSUPPORTED,
            &rule::CONFIGURATION_MOVE_NAME_TAKEN,
            &rule::CONFIGURATION_MOVE_READ_UNSUPPORTED,
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::CONFIGURATION_VALUE_MISSING,
            &rule::CONFIGURATION_VALUE_INVALID,
            &rule::CLI_CONFIG_TTY_REQUIRED,
            &rule::CLI_CONFIG_PROMPT_FAILED,
            &rule::CLI_CONFIG_PUSH_FAILED,
            &rule::CLI_CONFIG_RESET_REFUSED,
            &rule::CONFIGURATION_LOCAL_READ_FAILED,
            &rule::CONFIGURATION_LOCAL_INVALID_ENCODING,
            &rule::CONFIGURATION_LOCAL_SYNTAX,
            &rule::CONFIGURATION_LOCAL_UNSAFE_TARGET,
            &rule::CONFIGURATION_LOCAL_CHANGED,
            &rule::CONFIGURATION_LOCAL_WRITE_FAILED,
        ],
        run: commands::config,
    },
    Command {
        name: "completions",
        synonyms: &["completion"],
        group: "Set up",
        summary: "Turn on Tab completion",
        description: "Print the script that makes Tab complete jadpo's commands, flags and values, \
                      each with a one-line description. Load it from your shell's start-up file.",
        arguments: &[Argument {
            name: "shell",
            description: "The shell to complete in",
            required: true,
            values: Values::Fixed(SHELLS),
        }],
        flags: &[],
        examples: &[
            Example {
                description: "Turn on Tab completion in zsh",
                command: "echo 'source <(jadpo completions zsh)' >> ~/.zshrc",
            },
            Example {
                description: "Turn on Tab completion in bash",
                command: "echo 'eval \"$(jadpo completions bash)\"' >> ~/.bashrc",
            },
            Example {
                description: "Turn on Tab completion in fish",
                command: "jadpo completions fish > ~/.config/fish/completions/jadpo.fish",
            },
        ],
        arguments_rule: &rule::CLI_COMPLETIONS_ARGUMENTS,
        raises: &[],
        run: commands::completions,
    },
    Command {
        name: "toolchain",
        synonyms: &[],
        group: "Set up",
        summary: "Manage Jadpo releases",
        description: "The jadpo you install runs the Jadpo release line a project's app.jadpo names \
                      (`jadpo: \"0.1\"`): its newest release, or the one jadpo.lock pins, fetched \
                      once into your cache folder and checked against its SHA-256 and GitHub \
                      artifact attestation before it runs. `jadpo toolchain` lists the releases \
                      kept and `remove` deletes one; both always run with the jadpo you installed. \
                      `pin` writes the release a project runs with into jadpo.lock, so every run \
                      and build of it uses that release, and `unpin` takes it out. Set \
                      JADPO_TOOLCHAIN=local to run every command with the jadpo you started.",
        arguments: &[
            Argument {
                name: "action",
                description: "What to do: remove, pin or unpin, or nothing to list them",
                required: false,
                values: Values::Fixed(crate::toolchains::ACTIONS),
            },
            Argument {
                name: "version",
                description: "The release to remove",
                required: false,
                values: Values::Fixed(&[]),
            },
        ],
        flags: &[],
        examples: &[
            Example {
                description: "See the Jadpo releases kept for your projects",
                command: "jadpo toolchain",
            },
            Example {
                description: "Pin the release this project runs with",
                command: "jadpo toolchain pin",
            },
            Example {
                description: "Delete a release no project needs",
                command: "jadpo toolchain remove 0.1.2",
            },
        ],
        arguments_rule: &rule::CLI_TOOLCHAIN_ARGUMENTS,
        raises: &[
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            &rule::TOOLCHAIN_PROJECT_NOT_FOUND,
            &rule::TOOLCHAIN_VERSION_NEWER,
            &rule::TOOLCHAIN_VERSION_OLDER,
            &rule::RECORD_EDITED,
        ],
        run: crate::toolchains::toolchain,
    },
    Command {
        name: "lsp",
        synonyms: &[],
        group: "Set up",
        summary: "Run the language server for editors",
        description: "Run the language server on standard input and output, for an editor to start: \
                      the same errors as jadpo check while you type, hover with signatures, \
                      descriptions, the failures a call can produce and who calls it, and go to \
                      definition. The project is the one holding the editor's workspace folder.",
        arguments: &[],
        // Editors' language clients pass `--stdio`.
        flags: &[Flag {
            name: "--stdio",
            value: None,
            description: "Talk on standard input and output (default)",
            values: &[],
        }],
        examples: &[Example {
            description: "Start the language server, as an editor does",
            command: "jadpo lsp",
        }],
        arguments_rule: &rule::CLI_LSP_ARGUMENTS,
        raises: &[],
        run: commands::lsp,
    },
    Command {
        name: "help",
        synonyms: &[],
        group: "Help",
        summary: "Show commands, flags and examples",
        description: "Show every command grouped by job, or one command's arguments, flags and examples, \
                      a rule's page by the id on an error's rule: line, a standard type's page by its name, \
                      or a topic of the language pages by its ID, offline. `jadpo help types` lists every \
                      standard type, and `jadpo help topic <id>` reads a topic even where a command has its name. \
                      With --json, print the whole command reference and the rule catalogue as data, \
                      or one type's shape.",
        arguments: &[Argument {
            name: "command",
            description: "The command, rule, standard type or topic to explain",
            required: false,
            values: Values::Commands,
        }],
        flags: &[],
        examples: &[
            Example {
                description: "Show every command",
                command: "jadpo help",
            },
            Example {
                description: "Show one command's arguments, flags and examples",
                command: "jadpo help completions",
            },
            Example {
                description: "Read a rule's page, from an error's rule: line",
                command: "jadpo help import.unused",
            },
            Example {
                description: "Read a standard type's page: its shape and an example",
                command: "jadpo help PersonName",
            },
            Example {
                description: "List every standard type from A to Z",
                command: "jadpo help types",
            },
            Example {
                description: "Read a topic of the language pages, by the ID `jadpo explain` gives",
                command: "jadpo help topic lifecycle",
            },
            Example {
                description: "Print the command reference and rule catalogue for tools",
                command: "jadpo help --json",
            },
        ],
        arguments_rule: &rule::CLI_HELP_ARGUMENTS,
        raises: &[],
        run: commands::help,
    },
    Command {
        name: "version",
        synonyms: &[],
        group: "Help",
        summary: "Print the version",
        description: "Print the version of this jadpo. jadpo --version does the same.",
        arguments: &[],
        flags: &[],
        examples: &[
            Example {
                description: "Print the version",
                command: "jadpo version",
            },
            Example {
                description: "Print the version for tools",
                command: "jadpo version --json",
            },
        ],
        arguments_rule: &rule::CLI_VERSION_ARGUMENTS,
        raises: &[],
        run: commands::version,
    },
];

/// Finds a command by its name or a synonym.
pub fn find(word: &str) -> Option<&'static Command> {
    COMMANDS
        .iter()
        .find(|command| command.name == word || command.synonyms.contains(&word))
}

/// Every name a command answers to, canonical names first.
pub fn all_names() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().map(|command| command.name).chain(
        COMMANDS
            .iter()
            .flat_map(|command| command.synonyms.iter().copied()),
    )
}

/// Commands in help order: by group, then as listed.
pub fn in_help_order() -> Vec<&'static Command> {
    let mut commands: Vec<&Command> = COMMANDS.iter().collect();
    commands.sort_by_key(|command| {
        GROUPS
            .iter()
            .position(|group| *group == command.group)
            .unwrap_or(GROUPS.len())
    });
    commands
}

/// The filters `jadpo traces`, `metrics` and `logs` share (area 17).
const ROUTE_FLAG: Flag = Flag {
    name: "--route",
    value: Some("route"),
    description: "Only this route's requests",
    values: &[],
};
const ACTION_FLAG: Flag = Flag {
    name: "--action",
    value: Some("action"),
    description: "Only the requests that ran this action",
    values: &[],
};
const DOMAIN_FLAG: Flag = Flag {
    name: "--domain",
    value: Some("domain"),
    description: "Only those that ran this domain's code",
    values: &[],
};
const FAILURE_FLAG: Flag = Flag {
    name: "--failure",
    value: Some("code"),
    description: "Only those that failed with this code",
    values: &[],
};
const SLOWER_FLAG: Flag = Flag {
    name: "--slower-than",
    value: Some("duration"),
    description: "Only those slower than this, such as 200ms",
    values: &[],
};
const REQUEST_FLAG: Flag = Flag {
    name: "--request",
    value: Some("id"),
    description: "Only the request whose id starts so",
    values: &[],
};
const PATH_FLAG: Flag = Flag {
    name: "--path",
    value: Some("path"),
    description: "Only requests that took this path or key",
    values: &[],
};
const FOLLOW_FLAG: Flag = Flag {
    name: "--follow",
    value: None,
    description: "Keep printing as new ones arrive",
    values: &[],
};

/// `jadpo traces`' and `jadpo metrics`' flags: the shared filters, the
/// path a request took, which its root span and its duration's metric
/// carry (chunks E1 and E1c), and following.
const TELEMETRY_FLAGS: &[Flag] = &[
    ROUTE_FLAG,
    ACTION_FLAG,
    DOMAIN_FLAG,
    FAILURE_FLAG,
    SLOWER_FLAG,
    REQUEST_FLAG,
    PATH_FLAG,
    FOLLOW_FLAG,
];

/// `jadpo logs`' flags: the shared filters and the lowest level listed.
const LOG_FLAGS: &[Flag] = &[
    ROUTE_FLAG,
    ACTION_FLAG,
    DOMAIN_FLAG,
    FAILURE_FLAG,
    SLOWER_FLAG,
    REQUEST_FLAG,
    PATH_FLAG,
    FOLLOW_FLAG,
    Flag {
        name: "--level",
        value: Some("level"),
        description: "Only events at this level up, such as warn",
        values: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_synonyms_are_unique_and_plain() {
        let mut names: Vec<&str> = all_names().collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a name or synonym is used twice");
        for name in names {
            assert!(
                name.len() > 1 && name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "`{name}`: no single letters"
            );
        }
    }

    #[test]
    fn every_command_describes_itself() {
        for command in COMMANDS {
            assert!(
                GROUPS.contains(&command.group),
                "{}: unknown group",
                command.name
            );
            assert!(
                command.summary.len() < 45 && !command.summary.ends_with('.'),
                "{}: summary",
                command.name
            );
            assert!(
                command.description.ends_with('.'),
                "{}: description is sentences",
                command.name
            );
            assert!(
                !command.examples.is_empty(),
                "{}: needs an example",
                command.name
            );
            for example in command.examples {
                assert!(
                    example.command.contains(&format!("jadpo {}", command.name)),
                    "{}: {}",
                    command.name,
                    example.command
                );
            }
            assert!(
                command
                    .arguments_rule
                    .id
                    .starts_with(&format!("cli.{}_", command.name)),
                "{}",
                command.name
            );
        }
        for flag in GLOBAL_FLAGS
            .iter()
            .chain(COMMANDS.iter().flat_map(|command| command.flags))
        {
            assert!(
                flag.name.starts_with("--") && flag.description.len() < 45,
                "{}",
                flag.name
            );
            assert!(
                flag.values.is_empty() || flag.value.is_some(),
                "{}: values need a placeholder",
                flag.name
            );
        }
    }
}
