---
title: Tools
area: 14
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Tools
<!-- topic: tooling -->

You do everything in Jadpo with one command, `jadpo`: start a project, check
it, test it, run it and build it. In a new folder:

- `jadpo new todo-app` starts a project that already works.
- `jadpo dev` runs it at `http://localhost:3000`, rebuilding on every save.
- `jadpo check` says what is wrong with it.
- `jadpo test` runs its tests.

This page also covers the formatter, the editor support, how errors are shown,
the generated `build/` folder, the tools agents use to look things up, and how
an app is built into the programs you deploy.

The editor, the agent skill and every generated file are made by the same
check as `jadpo check`, so they can't disagree with it.

## The `jadpo` command
<!-- topic: the-jadpo-command -->

The commands you use every day:

| Command | Does |
|---|---|
| `jadpo new <name>` | Starts a project |
| `jadpo check` | Checks everything and writes the derived files in `build/` |
| `jadpo fmt` | Formats your code |
| `jadpo test` | Runs your tests |
| `jadpo build [<deployable>]` | Builds the programs you deploy, into `build/target/` |
| `jadpo dev` | Runs the app locally, rebuilding it on every save |
| `jadpo ci` | Runs everything a change must pass before it merges, as CI does |

`jadpo build`, `jadpo dev` and `jadpo ci` are described in [Building,
running and CI](#building-running-and-ci). These hold for every command:

- **Run it anywhere inside your project.** It finds the project by walking up
  from the current folder to `app.jadpo`, so you only give a path to work on
  another project.
- **`--json`** gives output for an agent to read instead of prose, and says how
  long the command took, in `durationMs`. The interactive modes, which need a
  terminal, don't take it.
- **`--full`** shows whole what a report shortens, on the screen or under
  `--json`. A report that counts what passed, such as `jadpo test`'s, lists it
  only under `--json --full`.
- **Synonyms and help.** Where people reach for either word, both work, such as
  `fmt` and `format`. An unknown command suggests the nearest. Tab completes
  commands, flags and your project's own names, and a command missing an
  argument asks for it from a searchable list.

Without `--full`, a report leaves out what an agent has already read:

- A diagnostic or a failed test that repeats an earlier one keeps its headline
  and its place, and its `reason` points back at the first (`sameAs` under
  `--json`).
- Long output from another program is cut to the line that says why.
- `--json` leaves out `null` and empty lists and objects, counts the tests that
  passed, and `jadpo check` counts its files.

### `jadpo new`

`jadpo new <name>` starts a project in a folder that doesn't exist yet or
is empty, and the project passes `jadpo check`, `jadpo fmt --check` and
`jadpo test` as soon as it is written. It writes the fixed root
([The root](01-project-layout-and-modules.md#the-root)) and one small
domain, `hello`:

```text
todo-app/
  app.jadpo        application { jadpo: "X.Y" analytics: true } and the project token
  config.jadpo     config {}, with no settings yet
  policy.jadpo     who may run greet: Access.public
  access.jadpo_record    as jadpo records update writes it
  CODEOWNERS       the paths a person approves, for the project's owners
  api/
    main.jadpo_record    as jadpo api update writes it
  domains/
    hello/
      types/       visitor.jadpo  greeting.jadpo
      actions/     greet.jadpo
      routes/      hello.jadpo  hello.test.jadpo
  database/        empty
  tests/           empty
  AGENTS.md  .gitignore  .gitattributes
  .github/
    workflows/     jadpo.yml, which runs jadpo ci
```

- `app.jadpo` names the release line of the `jadpo` that ran `new`, so
  `jadpo new` from X.Y.Z writes `jadpo: "X.Y"`
  ([Which jadpo runs](#which-jadpo-runs)). It also holds the project's
  `suggestions { project_token: }`, 32 random hex digits from the
  operating system's generator ([Sharing with Jadpo
  HQ](#sharing-with-jadpo-hq)); when the generator fails it leaves the
  block out, and `share` writes it later.
- The `hello` domain is one route, `POST /hello`, with
  `authentication: RouteAuthentication.none`. It takes a `Visitor` and
  runs `greet`, which returns a `Greeting`. Because `greet` reaches no
  entity, root policy grants it with `hello.greet: [Access.public]`. The
  route's test, beside it, posts a visitor and checks the status and the
  greeting. The API record is written by the code `jadpo api update`
  runs, from these routes, and `access.jadpo_record`, who may run
  `greet`, by the code `jadpo records update` runs.
- `AGENTS.md` tells an agent how to work on the app. It holds:
  - what Jadpo is, the release line `app.jadpo` names, where the docs are, and
    which commands to run after a change;
  - a working method: one concern at a time, `jadpo check` after each connected
    change, one topic read rather than a whole page, a feature declared and
    checked before it is designed around, and `jadpo help <rule>` for an error.
    A connected change is a declaration and the first thing that uses it, since
    a supporting type alone is `layout.unused_declaration`;
  - to run `jadpo explain` first in an app that has code, and to read the app's
    code before the docs;
  - the closest teaching example for each feature, for a new app with no code
    yet, linked at this `jadpo`'s own release, and what isn't built yet. Both
    are written from the docs.
- `AGENTS.md` also says when an agent must stop and ask a person:
  - for a change that needs a person's agreement. Once they agree, it runs
    `jadpo acceptance new` with their words as the reason
    ([Acceptances](18-records-and-manifest.md#acceptances)). A request that
    widens a written rule in so many words still needs the owner to say the
    widening's limits: who, which records and under what conditions;
  - once, with every open point in one question, when a request changes or
    contradicts a rule the project writes down (the README's rules, an entity's
    policy or `about:`), or leaves open a case the rules would decide. Such
    cases are who may do it and to which records, whether a time boundary is
    inclusive, what happens when related data is missing, and whether a limit
    can move.

  It chooses a reasonable reading only of presentation, such as wording, names
  and order, and writes it down where the owner will see it. Before a stop it
  leaves the project passing `jadpo check` and `jadpo test`, with the part that
  waits on the owner backed out.
- `.gitignore` holds `build/`, and `.gitattributes` holds the lines that keep
  records readable in a diff ([Review and records](18-records-and-manifest.md)).
- `.github/workflows/jadpo.yml` is the workflow `jadpo ci init github`
  writes, which runs `jadpo ci` on every push and pull request ([Generated
  CI](#generated-ci)). `.github/` is the one hidden folder, since GitHub
  reads workflows only from there. `--ci gitlab` writes GitLab's
  `.gitlab-ci.yml` in its place, and `--ci none` neither; any other
  value is `cli.new_arguments`.

The project is named after the folder: the last part of `<name>`, or the
folder it runs in for `jadpo new .`. When it can't be made:

| Error | When |
|---|---|
| `toolchain.scaffold_destination_not_empty` | The folder holds anything, hidden files included. It is left as it was |
| `toolchain.scaffold_destination_exists` | There is a file of that name |
| `toolchain.scaffold_name_invalid` | `<name>` ends in no folder's name, such as `..` |
| `toolchain.scaffold_write_failed` | A write failed partway. `jadpo new` removes what it wrote |

The screen is one status line, then the command to run next:

```text
Created todo-app
    jadpo  X.Y
    route  POST /hello
    files  15 written

next: cd todo-app && jadpo dev  serves it on http://localhost:3000
```

With `--json`, `data` holds the `path` as typed, the `root`, the `jadpo`
line, the `routes` and the `files` it wrote.

### `jadpo check`

`jadpo check` checks the whole project and writes the files derived from
it: `build/manifest.json` and the catalogues in `build/catalogue/`
([The `build/` folder](#the-build-folder)).

**Records and migrations.** Outside CI it also writes each committed record
that is out of date, and the next migration when it needs no decision. It says
each file it wrote, and checks again. With `CI` set it fails on them instead,
naming the command
([How `jadpo check` keeps records up to date](18-records-and-manifest.md#how-jadpo-check-keeps-records-up-to-date)).

**Changes that need a person.** In a git repository it compares the change with
the default branch at its merge base. It fails on each change that needs a
person's acceptance and has none ([Review and sign-off](#review-and-sign-off)).

- `--before <branch or commit>` compares with another.
- The default branch is the one a remote's `HEAD` names, else a remote's `main`
  or `master`, else a local `main` or `master`. On the default branch itself the
  change is its last commit.
- An acceptance entry that matches no change says what was compared, and why.
  While other errors stand, it also says which records weren't compared, since
  a change in them isn't seen until those are fixed.

**What to ask the person.** Errors that need a person's agreement,
`acceptance.missing` and a copy of a restricted field among them, are said
together once, before the summary: a `decision` with an `ask` line for each
question, the `accept` entries their agreement writes, ready to paste, and the
next step, theirs. Each such error's own `next:` points there, so an agent asks
the owner once.

**What to fix.** When some errors carry an automatic fix, the last line names
it: `next: jadpo fix  fixes 3 of these 5 errors for you, then checks again`. A
migration the next check writes itself once the other errors are fixed isn't
reported beside them.

**A first commit.** What it holds that nothing can compare, such as a new
project's public write or personal data anyone may read, passes and is said as
a notice for a person
([What a first record holds](18-records-and-manifest.md#what-a-first-record-holds)).

With `--json`, `data` holds:

| Key | Holds |
|---|---|
| `layout`, `root`, `fileCount`, `errors` | Always there |
| `notice_list` | The notices for a person |
| `providers`, `per_instance`, `before` | When there are any |
| `sign_off` | Each question for a person, with its `rule`, `question` and `entries`. Every error's `next` is kept whole |
| `automatic_fixes` | How many errors `jadpo fix` can fix |
| `files`, `build` | With `--full`: the files checked, and what it wrote |

### `jadpo fmt`

`jadpo fmt` formats the files edited since the last commit: staged,
unstaged and new ones git doesn't ignore. It fixes each file's imports, writes
its declarations before their use with the primary declaration last, and lays
it out ([Formatting](#formatting)).

- `jadpo fmt --all` formats every file. So does `jadpo fmt` in a project outside
  git, or with nothing committed yet.
- `jadpo fmt <path>` formats the file or folder named.
- `--check` only reports what it would change, and reads every file, as CI runs
  it.
- `--layout` also makes promotion moves, across every file.

Its summary says which files it read, as `formatted: 2 files edited since the
last commit, 1 changed`.

### `jadpo test`

`jadpo test` runs every test ([Kinds of test](13-testing.md#kinds-of-test)):

- pure and action tests, in the interpreter;
- route tests, and the tests it generates for each route, counted apart
  ([Tests generated for each route](13-testing.md#tests-generated-for-each-route));
- schedule tests (`--kind schedule`);
- each recording of the app's own integrations, read through its operation's
  decoders (`--kind recording`), and each recorded answer to a prompt. A
  recording made from an older version of the prompt is an alert on the report
  and in `data.alerts`.

To run fewer tests:

- `jadpo test <file>` runs one test file, and `<file>:<line>` the test at
  that line. A folder runs the tests under it.
- `--name <text>` runs the tests whose names match, `--kind route` one
  kind of test, and `--failed` the last run's failures.
- `--seed <n>` reruns the tests in the order a given seed sets.

`jadpo test --watch` reruns on every save the tests that reach something you
changed, within the path, name and kind you gave. While the build is broken it
shows the errors and runs nothing. With `--json` it writes one envelope per
line. In a terminal, `enter` reruns the last run's tests, `a` runs them all and
`f` the failing ones; `q` or ctrl-c quits.

`jadpo test --affected` runs the tests that reach what changed since the merge
base with `main`, found as [`jadpo check`](#jadpo-check) finds it. On `main`
itself, that is since the previous commit. Run it before pushing, or in CI.

`jadpo test --interactive` opens a keyboard view of every test: search,
move between tests, run a file, one test or all, rerun failures, read a
failure's report and turn watching on and off
([Running tests](13-testing.md#running-tests)). It needs a terminal.

`--keep-failed` keeps a failed test's database and its trace, and names
both in the report; `jadpo trace <id>` shows the trace.

The footer counts the paths through the app the tests' requests took,
and `--full` lists them under each route
([Coverage by path](17-debugging-and-review.md#coverage-by-path)).
`--production <file>` reads path counts exported from your monitoring tool. It
lists the paths production took that no test takes, the busiest first, and those
it hasn't used for 90 days, as candidates for removal. A file that isn't path
counts is [`cli.production_counts`](../errors/cli.production_counts.md).

`jadpo test --kind contract` runs the tests that reach a provider against the
provider's sandbox, as a scheduled job does
([Tests and fakes](11-integrations.md#tests-and-fakes)). It doesn't watch.

- **What goes out.** Each call the tests' `fakes:` don't script goes through
  the connection, with the credential, environment and address `jadpo dev`
  reads. Every call to a live API is refused
  ([`test.contract_refused`](../errors/test.contract_refused.md)).
- **When it fails for want of a test.** An operation the app calls was written
  from the provider's documentation, no recording confirms it, and no case sends
  it ([`test.contract_uncovered`](../errors/test.contract_uncovered.md)).
- **The app's own integrations** have their conformance suites run through
  `jadpo package conform --live`.

When the tests need a database and none can be had, no test runs and the
one error is [`test.database_unavailable`](../errors/test.database_unavailable.md),
marked `(human)` ([The test database](13-testing.md#the-test-database)).

## Building, running and CI
<!-- topic: building-running-and-ci -->

Three everyday commands go past checking the code: `jadpo build` writes
the programs you deploy, `jadpo dev` runs the app on your machine, and
`jadpo ci` runs everything a change must pass before it merges. A fourth,
`jadpo pages check`, opens your pages in a browser.

### `jadpo build`

`jadpo build` writes the runnable app into `build/target/`, with each
API's `<api>.failures.<locale>.json` beside its OpenAPI document
([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)). It takes
`--json`. It first checks as `jadpo check` does, writing the same files,
and stops at the errors.

- An app that declares no deployables builds its one deployable, `app`,
  natively: the binary `build/target/app/app`, and `build/target/app/openapi/`
  with each API's document and failure files. It is built with the
  toolchain and lock this Jadpo pins ([A native
  deployable](#a-native-deployable)).
- An app that declares deployables builds every one, or the one you name,
  each into `build/target/<deployable>/` beside only its own APIs'
  documents ([Declared deployables](#declared-deployables)).
- A deployable built for `Target.wasm` is a WebAssembly module with
  Jadpo's module shim and a Wrangler file, and the screen gives the
  module's size ([A Workers deployable](#a-workers-deployable)).

### `jadpo dev`

`jadpo dev` runs your app locally and keeps it up to date as you edit. It
runs the app in the interpreter at `http://localhost:3000` (`--port`
changes it) and prints one line per request with its request id.

Each save that checks cleanly serves the next request. While a save has
errors, the last good version keeps serving. `--no-run` only checks on
every save and writes `build/`, and `--json` writes one envelope per line.

A save that empties a file that had text is taken as half-finished, since some
editors empty a file before writing it. The reload waits up to 2 seconds for the
text, then takes the file as saved. `jadpo test --watch` waits the same way.

**Settings.** The settings `config.jadpo` declares are read from the
environment, then `.env.local`, and checked before the app starts. A
missing or invalid value stops it starting, and the screen names the
setting and its variable, never the value. A save of `.env.local` is
checked like a save of source, so the last good version keeps serving.

**Databases.** Each database opens at the address its connection's `url:`
setting holds, or the one `--url` names. A store whose address no variable
gives gets a disposable PostgreSQL for the session, so you don't create a
database or set a password. Jadpo starts it from PostgreSQL's own programs
(`initdb`, `pg_ctl` and `postgres`), which have to be installed on your machine.
Pending migrations are applied as they appear, and the erasure log is replayed
as it starts
([What erasure doesn't rewrite](15-personal-data.md#what-erasure-doesnt-rewrite)).
While it runs, the address of each database it started is in
`build/dev/stores.json`, for `jadpo schedules` and `jadpo why`.

**External tokens.** An app that signs in with `external_token` gets a
local issuer in place of the configured one, and `jadpo dev token
<user-id>` prints a bearer token for that user from it
([External tokens in tests and `jadpo dev`](08-identity.md#external-tokens-in-tests-and-jadpo-dev)).
The ready screen says so on its `tokens` line. The token is printed alone,
so it goes straight into a header, and signs in for an hour:

```sh
curl -H "Authorization: Bearer $(jadpo dev token <user-id>)" localhost:3000/staff/me
```

With `--json` it gives the token, its `subject` and `expiresAt`. It needs a
running `jadpo dev`, whose key it signs with. The key is made for the session,
kept in `build/dev/issuer.json`, readable only by you, and removed when the
session stops.

**OAuth grants.** `jadpo dev grants add <connection> --owner <id>`, beside
a running session, gives that record a fake OAuth grant on a connection whose
credential is a grant. Code calling the connection on its behalf then runs
without connecting at the provider
([Fake OAuth grants](17-debugging-and-review.md#fake-oauth-grants)).

**Sign-in providers.** An app that signs in through a provider
([Providers](08-identity.md#providers)) gets a local stand-in, so you need none
of the provider's settings. Its start route sends the browser to an
account-chooser page, whose address the ready screen gives on its `sign-in`
line (`signIn` with `--json`). There you choose a test account or add one
(subject, email, whether it is verified, name) and come back signed in, or
cancel and come back refused
([In `jadpo dev`](08-identity.md#in-jadpo-dev)). The accounts are kept in
`build/dev/accounts.json` for the next session.

**Background work.** The screen gets a line for:

- each schedule run and each skipped tick (a paused schedule's, once), with its
  trace's id, its outcome, what it emitted or its failure, and its time;
- each alert, when it starts;
- each step reached by an action with several changing calls, under its
  request's line;
- each delivery whose action reached steps, with `jadpo deliveries show <id>`
  when it needs an operator ([Background work](12-jobs-and-events.md)).

**Provider calls.** Every call to an outside provider is faked by default,
so you need no credential. A connection's `development: { sandbox: }`
lets calls through to the provider's sandbox, never to its live service.
`--fake <connection>` and `--sandbox <operation>` change which for one
session only. Each request's line lists its calls, and each call is logged
for `jadpo calls` ([Provider calls in
development](11-integrations.md#provider-calls-in-development)).

**Telemetry.** Every request's trace, metrics and log events are kept on
your machine for `jadpo traces`, `jadpo metrics` and `jadpo logs`.
`--export-telemetry` also sends them where the `telemetry:` section
says, and stops the start when it has nowhere to send
([Telemetry](16-built-in-services.md#telemetry)).

**Stopping.** Ctrl-c or SIGTERM stops it cleanly: the server finishes the
requests it has, its background work gives back what it holds, and it
exits 0. A second signal ends it at once ([Running background
work](12-jobs-and-events.md#running-background-work)).

**Timelines.** Each request's timeline is kept in
`build/dev/timelines.jsonl`, the last 500, for `jadpo trace`, and a request
that ran more than one query, or a query no index serves, is flagged on
its line ([The request timeline in
`jadpo dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).

**Services.** Each connection to a package Jadpo runs as a container
(`runs:`) gets its service, once its image is accepted, and its calls go to it
rather than a fake. `--fake <connection>` keeps them faked and starts nothing.
The ready screen's `services` row gives each one's address on this machine, or
why it isn't running and what to do: accept its image, or install and start
Docker Desktop or Podman. Saves keep the services in step, and stopping removes
them ([How `jadpo dev` runs a
service](11-integrations.md#how-jadpo-dev-runs-a-service)).

### `jadpo ci`

`jadpo ci` runs these in order, each with `CI` set, and stops at the first
that fails ([Generated CI](#generated-ci)):

1. `jadpo check`
2. `jadpo fmt --check`
3. every test
4. every deployable's build
5. `jadpo package audit`, when the app has a package from the registry

Run it before you push, or in the job of any CI service. `jadpo ci init github`
and `jadpo ci init gitlab` write the file that runs it on GitHub or GitLab.

The screen is the failing step's own findings, as that command shows
them, then each step and its state, the footer, and the failing step's
own hint, if it has one. A step that passes keeps only its notices and
alerts:

```text
✗ error  This file isn't formatted
  domains/hello/actions/greet.jadpo:5:7
  …

Steps
  step         state
  check        ✓ passed   8 files
  fmt --check  ✗ failed   1 not formatted · 7 already formatted
  test         – not run
  build        – not run

✗ ci stopped  fmt --check failed · 1 of 4 steps passed in 0.4 s
```

A run that passes is the table and `✓ ci passed  4 steps in 41.2 s`.
Where stderr doesn't animate, as in CI, each step says it is starting
there (`Running jadpo test`), so a long run shows how far it has got.

With `--json`, `data.steps` holds each step in order: its `step`,
`command` and `state` (`passed`, `failed` or `skipped`), and for each
step that ran its `durationMs` and its own `data`. `data.failed` names
the step that failed, and the document's `diagnostics` are that step's.
It exits as the failing step does.

### `jadpo pages check`

Opens the app's own pages in Chrome, and says what is slow to load, scrolls
sideways or can't be used by everyone
([Checking your own pages](22-pages.md#checking-your-own-pages)).

- `jadpo pages check` finds the pages itself, and `jadpo pages check /orders
  /about` checks the addresses you give.
- `--as <user id>` opens them as that user, and keeps no session.
- `--url` names the database to draw them from, which is otherwise found as
  `jadpo seed` finds it.

It exits 1 when something is wrong, and 0 when nothing is, whatever it lists as
not checked.

| Error | When |
|---|---|
| [`pages.check_failed`](../errors/pages.check_failed.md) | Something is wrong with a page |
| [`pages.no_browser`](../errors/pages.no_browser.md) | This machine has no Chrome, and `CHROME` names none |
| [`pages.axe_unavailable`](../errors/pages.axe_unavailable.md) | axe-core can't be fetched, and `AXE` names no copy |
| [`pages.production_refused`](../errors/pages.production_refused.md) | A database isn't on this machine |
| [`pages.unavailable`](../errors/pages.unavailable.md) | A database can't be reached or is behind, or the browser stopped |
| [`cli.pages_arguments`](../errors/cli.pages_arguments.md) | An address isn't one of the app's pages, or `--as` names nobody |

With `--json`, `data.faults` holds each fault: its `check`, `what` is wrong in
words, the `elements`, the `screens` and the `pages`, each with its `address`. One
about colours has `colours`, with the `text`, what is `behind` it, their `ratio`
and the one `needed`. `data.pages` holds every address checked, and
`data.notChecked` each page that wasn't, with its `path` and the `reason`.
`data.stopped` says which limit stopped it, when one did.

### `jadpo pages android`

Writes the project of an app for Android that draws your pages to `build/android`
([An app for Android](22-pages.md#an-app-for-android)).

- `--site https://shop.example.com` is where your pages are served. Without it the
  app reads them from `jadpo dev`, at `http://localhost:3000`.

It builds nothing itself: Android Studio, or `./gradlew` in that folder, does that.
What an earlier build left there is kept, so the next one is quicker.

| Error | When |
|---|---|
| [`page.phone_app_invalid`](../errors/page.phone_app_invalid.md) | `phone_apps:` can't be made into an app as it is |
| [`pages.app_not_written`](../errors/pages.app_not_written.md) | The project couldn't be written |
| [`cli.pages_arguments`](../errors/cli.pages_arguments.md) | The application has no `phone_apps:`, or `--site` isn't a site's address |

With `--json`, `data` holds the `folder`, the `application_id`, the `name`, the
`site`, the page it opens on as `start`, and how many files `changed`.

## Commands for looking into and changing code
<!-- topic: commands-for-looking-into-and-changing-code -->

These commands show you what your code does: a digest of the app, the
project map, what a change to a name reaches, its routes, the SQL its
queries send, and what a prompt sends a model. Two change it: a rename,
and a domain's move.

| Command | Does |
|---|---|
| `jadpo explain` | Prints a digest of the app: its access, entities, routes, background work, acceptances and the docs topics it needs |
| `jadpo inspect` | Prints the project map |
| `jadpo inspect <name>` | Prints one declaration: where it is, its fields or signature, and its edges |
| `jadpo impact <name>` | Lists what a change to a declaration reaches |
| `jadpo rename <name> <new-name>` | Renames a declaration or field everywhere, keeping its stored data |
| `jadpo domain rename`, `split`, `merge` | Renames, splits or merges a domain, moving its files and every call into them |
| `jadpo routes` | Lists every route |
| `jadpo sql <query>`, `jadpo sql <action>` | Prints the SQL a query or an action's writes send |
| `jadpo ai show <prompt>` | Prints what a prompt sends a model |
| `jadpo ai record <prompt> --as <name>` | Records the model's answer to a prompt, for tests |
| `jadpo ai usage` | Shows the tokens and cost of the app's model calls |
| `jadpo analytics` | Shows how far people get in the app, what they are refused and what is slow |
| `jadpo experiments` | Tries a flag's versions on visitors, and says which one to keep |

### `jadpo explain`

Prints a digest of the app: a map to read before changing an app that has
code, in place of every file and many pages. It is read from the graph `jadpo
check` builds, so it can't drift from the code. In order:

- **Rules**: where the product's rules are written, the project's
  `README.md` and its sections on rules, policy or who may do what, with
  each entity's policy and `about:` below; and that a rule not written down
  is the owner's to decide, so an agent asks before choosing one.
- **Access**: each kind of caller, the ways to sign in, the tenant and
  the entities it scopes, those it doesn't, the membership roles, and the
  actions root policy lists.
- **Each entity**, with where it is written:
  - its description's first line, its fields, with what deleting a referenced
    record does, and its unique rules;
  - its lifecycle (`visible`, each transition as a `change`, and `purge`);
  - who may create, read, update and delete it, as written, and each field's own
    policy.
- **Routes**, under their API: method and path, input `->` output (or the
  status of a route with no output), what it runs, and `no sign-in` or
  `fresh sign-in` where the route says so.
- **Background work**: each schedule you write, each event with what
  emits it and its subscribers, and each batch an action starts, with what
  it walks and the actions `each:` and `finished:` call.
- **Acceptances** already given: each file's entries and its reason.
- **Docs**: for each kind of construct the app uses, the one topic that
  explains it, as the command that prints it offline.

```jadpo check project=explain-notes file=app.jadpo hidden
application {}
```

```jadpo check project=explain-notes file=policy.jadpo hidden
use notes

policy {
    actions: {
        notes.leave_note: [Access.public]
    }
}
```

```jadpo check project=explain-notes file=domains/notes/types/note_text.jadpo hidden
/// What a note says.
type NoteText = Text {
    max_length: 500
}
```

```jadpo check project=explain-notes file=domains/notes/types/new_note.jadpo hidden
use notes/types { NoteText }

/// A note to write.
type NewNote = Input {
    text: NoteText
}
```

```jadpo check project=explain-notes file=domains/notes/entities/note.jadpo hidden
use notes/types { NoteText }

/// A note anyone may leave, kept 30 days once deleted.
entity Note {
    id: Uuid
    text: NoteText
    deleted_at: Instant?

    lifecycle: {
        visible: deleted_at == none
        transitions: {
            delete: {
                when: deleted_at == none
                set: {
                    deleted_at: clock.now
                }
            }
        }
        purge: {
            after: 30d
            since: deleted_at
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: []
        delete: [Access.public]
    }
}
```

```jadpo check project=explain-notes file=domains/notes/types/note_view.jadpo hidden
use notes/entities { Note }

/// A note as it is shown.
type NoteView = Output {
    pick: [Note.id, Note.text]
}
```

```jadpo check project=explain-notes file=domains/notes/actions/leave_note.jadpo hidden
use notes/entities { Note }
use notes/types { NewNote, NoteView }

/// Leaves a note.
action leave_note(input: NewNote) -> NoteView {
    var saved: Note = Note.create {
        set: {
            text: input.text
        }
    }
    return NoteView {
        id: saved.id
        text: saved.text
    }
}
```

```jadpo check project=explain-notes file=domains/notes/routes/notes.jadpo hidden migrate=initial
use notes/types { NewNote, NoteView }
use notes/actions { leave_note }

/// Notes.
routes Notes {
    prefix: /notes

    /// Leaves a note, for anyone.
    POST / {
        authentication: RouteAuthentication.none
        input: NewNote
        output: NoteView
        status: SuccessStatus.created
        run: leave_note(input)
    }
}
```

```sh run project=explain-notes
jadpo explain
```

```text output
Rules
  written: each entity's policy and about: below; the project has no README
  unwritten: the owner's to decide; ask them before choosing one

Access
  listed: notes.leave_note: Access.public

Note domains/notes/entities/note.jadpo:4
  about: A note anyone may leave, kept 30 days once deleted.
  fields: id: Uuid, text: NoteText, deleted_at: Instant?
  visible: deleted_at == none
  change: delete when deleted_at == none, sets deleted_at
  purge: after 30d since deleted_at
  create: Access.public
  read: Access.public
  update: nobody
  delete: Access.public

Routes  main  /
  POST /notes NewNote -> NoteView 201  runs leave_note  no sign-in

Docs
  listed     jadpo help topic action-permissions
  entities   jadpo help topic entities-and-the-id
  lifecycle  jadpo help topic lifecycle
  policy     jadpo help topic grants
  routes     jadpo help topic route-groups
  actions    jadpo help topic functions-and-actions

1 entity: 1 route, 1 action

next: jadpo inspect <name>  shows one declaration's fields, signature and edges
```

The same source gives the same digest. `--json` gives each part as data:
`rules`, `access`, `entities`, `routes`, `background`, `acceptances` and
`docs`.
Like `jadpo inspect`, it refuses a project with errors and shows them
instead, and it takes no argument (`cli.explain_arguments`).

### `jadpo inspect`

Prints the project map: each domain's declarations, `shared` last, with
where each is written and what each calls, runs and raises, then a count.
It reads the graph `jadpo check` builds, so an agent asks for the map
rather than reading files to work it out. `--json` prints the manifest
itself ([The manifest](18-records-and-manifest.md#the-manifest)). A shop
whose `ordering` and `payments` domains share a library function:

```jadpo check project=shop file=app.jadpo hidden
application {}
```

```jadpo check project=shop file=policy.jadpo hidden
use ordering
use payments

policy {
    actions: {
        ordering.place_order: [Access.public]
        payments.refund: [Access.public]
    }
}
```

```jadpo check project=shop file=shared/types/quantity.jadpo hidden
/// How many of one item.
type Quantity = Int {
    min: 0
    max: 1000
}
```

```jadpo check project=shop file=shared/libraries/tallies.jadpo hidden
use shared/types { Quantity }

library tallies {
    /// The larger of two tallies.
    function larger(first: Quantity, second: Quantity) -> Quantity {
        if (first > second) {
            return first
        }
        return second
    }
}
```

```jadpo check project=shop file=domains/ordering/types/new_order.jadpo hidden
use shared/types { Quantity }

/// What a customer asks for, and how many a box holds.
type NewOrder = Input {
    asked: Quantity
    per_box: Quantity
}
```

```jadpo check project=shop file=domains/ordering/types/order_total.jadpo hidden
use shared/types { Quantity }
use ordering/types { NewOrder }

/// What an order sends, with what was asked for.
type OrderTotal = Output {
    include: [NewOrder]
    per_box: Quantity
    sent: Quantity
}
```

```jadpo check project=shop file=domains/ordering/actions/place_order.jadpo hidden
use shared/types { Quantity }
use shared/libraries { tallies }
use ordering/types { NewOrder, OrderTotal }

/// Sends at least a box, and a box holds one at least.
action place_order(input: NewOrder) -> OrderTotal {
    var per_box: Quantity = tallies.larger(input.per_box, 1)
    return OrderTotal {
        asked: input.asked
        per_box: per_box
        sent: tallies.larger(input.asked, per_box)
    }
}
```

```jadpo check project=shop file=domains/ordering/actions/place_order.test.jadpo hidden
use ordering/types { NewOrder, OrderTotal }

test "an order sends at least a box" {
    var total: OrderTotal = place_order(
        NewOrder {
            asked: 2
            per_box: 6
        }
    )
    assert total.sent == 6
}
```

```jadpo check project=shop file=domains/ordering/actions/send_invoices.jadpo hidden
use shared/types { Quantity }
use shared/libraries { tallies }

/// Counts the night's invoices, one at least.
action send_invoices() -> Quantity {
    return tallies.larger(0, 1)
}
```

```jadpo check project=shop file=domains/ordering/schedules/nightly_invoices.jadpo hidden
use ordering/actions { send_invoices }

/// Sends the day's invoices each night.
schedule nightly_invoices {
    every: 1d
    run: send_invoices()
}
```

```jadpo check project=shop file=domains/ordering/routes/basket.jadpo hidden
use ordering/types { NewOrder, OrderTotal }
use ordering/actions { place_order }

/// Basket.
routes Basket {
    prefix: /basket

    /// Prices an order, for anyone.
    POST / {
        authentication: RouteAuthentication.none
        input: NewOrder
        output: OrderTotal
        run: place_order(input)
    }
}
```

```jadpo check project=shop file=domains/payments/types/refund_request.jadpo hidden
use shared/types { Quantity }

/// The items a customer sends back.
type RefundRequest = Input {
    returned: Quantity
}
```

```jadpo check project=shop file=domains/payments/types/refund_view.jadpo hidden
use shared/types { Quantity }

/// The items a refund pays for.
type RefundView = Output {
    paid_for: Quantity
}
```

```jadpo check project=shop file=domains/payments/actions/refund.jadpo hidden
use shared/libraries { tallies }
use payments/types { RefundRequest, RefundView }

/// Refunds the items sent back, one at least.
action refund(input: RefundRequest) -> RefundView {
    return RefundView {
        paid_for: tallies.larger(input.returned, 1)
    }
}
```

```jadpo check project=shop file=domains/payments/actions/refund.test.jadpo hidden
use payments/types { RefundRequest, RefundView }

test "a refund pays for at least one item" {
    var sent: RefundView = refund(
        RefundRequest {
            returned: 0
        }
    )
    assert sent.paid_for == 1
}
```

```jadpo check project=shop file=domains/payments/routes/payments.jadpo hidden migrate=initial
use payments/types { RefundRequest, RefundView }
use payments/actions { refund }

/// Payments.
routes Payments {
    prefix: /payments

    /// Sends a refund, for anyone.
    POST /refunds {
        authentication: RouteAuthentication.none
        input: RefundRequest
        output: RefundView
        run: refund(input)
    }
}
```

```sh run project=shop
jadpo inspect
```

```text output
ordering
  type NewOrder                 domains/ordering/types/new_order.jadpo:4
  type OrderTotal               domains/ordering/types/order_total.jadpo:5
  action place_order            domains/ordering/actions/place_order.jadpo:6
    calls    tallies.larger
  action send_invoices          domains/ordering/actions/send_invoices.jadpo:5
    calls    tallies.larger
  route POST /basket            domains/ordering/routes/basket.jadpo:9
    runs     place_order
  schedule nightly_invoices     domains/ordering/schedules/nightly_invoices.jadpo:4
    runs     send_invoices

payments
  type RefundRequest            domains/payments/types/refund_request.jadpo:4
  type RefundView               domains/payments/types/refund_view.jadpo:4
  action refund                 domains/payments/actions/refund.jadpo:5
    calls    tallies.larger
  route POST /payments/refunds  domains/payments/routes/payments.jadpo:9
    runs     refund

shared
  type Quantity                 shared/types/quantity.jadpo:2
  function tallies.larger       shared/libraries/tallies.jadpo:5

12 declarations: 2 domains, 2 tests
```

`jadpo inspect <name>` prints one declaration: where it is, its
description, its type or signature, and its edges both ways, each by its
name now.
A built type shows its final fields in order, each with where it came from:
`from` the field an `include` or `pick` copied, or `written`, with the
copied field a written one replaces ([Building a type from other
types](02-values-and-types.md#building-a-type-from-other-types)):

```sh run project=shop
jadpo inspect OrderTotal
```

```text output
type OrderTotal
  at: domains/ordering/types/order_total.jadpo:5
  about: What an order sends, with what was asked for.
  base: Output
  fields: asked  from NewOrder.asked
          per_box: Quantity  written, replaces NewOrder.per_box
          sent: Quantity  written
  uses: NewOrder
  used by: place_order, POST /basket
```

With `--json` it prints the node as the manifest has it, and its fields'
nodes.

- **Naming a declaration.** Write it as code does: `place_order`,
  `tallies.larger`, `NewOrder.per_box`, `"POST /basket"`. Its whole key works
  too, `"type ordering.OrderTotal"`. When two domains each keep a private one of
  that name, add the domain, `ordering.at_least_one`.
- **A name the project doesn't have** is `cli.inspect_arguments`, with the
  nearest. Tab completes the project's declarations.
- **A project with errors** is refused by `jadpo inspect` and `jadpo impact`,
  which show the errors instead: a map built from one would be missing whatever
  couldn't be resolved.

### `jadpo impact`

Run it before changing or removing anything shared or public. It lists what a
change to one declaration reaches
([Seeing a change's reach](01-project-layout-and-modules.md#seeing-a-changes-reach)):

- the domains that call it, with how many calls each makes (`callers`);
- the entry points that reach it: its routes, schedules and subscribers
  (`triggers`);
- the test files that reach it, calling it themselves or through a route;
- whether it is public.

```sh run project=shop
jadpo impact tallies.larger
```

```text output
function tallies.larger
  at: shared/libraries/tallies.jadpo:5
  callers: ordering (3 calls), payments (1 call)
  triggers: POST /basket, POST /payments/refunds, schedule nightly_invoices
  tests: domains/ordering/actions/place_order.test.jadpo
         domains/payments/actions/refund.test.jadpo
  public: no
```

Each line says `none` when nothing is reached.

- **For a type, a field, a constant or an entity,** the domains are those that
  use it (`used in`), each with how many of its declarations do.
- **A field** belongs to its type, so a change to it reaches what uses the type
  too. **A library** reaches what calls any of its functions.
- **`--json`** names each caller, with its calls, each trigger and each test.
- **A name the project doesn't have** is `cli.impact_arguments`, with the
  nearest.

### `jadpo rename`

Renames a declaration or a field: where it is declared and every place
code names it, including the fields copied from it with `pick:`. A
declaration in the file named after it moves to the new name's file,
with the test file beside it. Name it as code writes it, a field after its
entity or type (`Todo.priority`); a field's new name is its own
(`importance`).

```sh run project=renaming
jadpo new todo > /dev/null
cd todo
jadpo rename greet welcome
```

```text output
  domains/hello/actions/greet.jadpo
    - greet.jadpo    file, renamed welcome.jadpo

  domains/hello/actions/welcome.jadpo
    + welcome.jadpo  file, was greet.jadpo
    ~ line 4         welcome, was greet

  domains/hello/routes/hello.jadpo
    ~ line 13        welcome, was greet

  policy.jadpo
    ~ line 5         welcome, was greet

  access.jadpo_record
    ~ record         brought up to date

  database/identities.jadpo_record
    + action greet   now welcome

Renamed greet to welcome

next: jadpo check  says whether the change needs an acceptance
```

**Stored data is kept.** A rename adds a line to the identity registry, mapping
the name now to the name it was born with
([Stable identity](18-records-and-manifest.md#stable-identity)). So a stored
field keeps its column and its rows, an entity keeps its table, and `jadpo
migrate new` finds nothing to migrate.

- A variant of an enum a column stores, and a field of an object stored as JSON,
  keep the name they were stored by
  ([What a rename keeps](05-data.md#what-a-rename-keeps)). The screen says what
  was `kept`, such as `value open in todo.status, todo.label` or `member line in
  todo.label`.
- A second rename changes the line, and a rename back to the born name removes
  it.
- The records the rename changes, such as `access.jadpo_record` here, are
  written again. `jadpo check` says whether the change needs a person's
  [acceptance](18-records-and-manifest.md#acceptances).

**What it renames.** Entities, types, functions, constants, actions, queries,
fixtures, seeds, schedules, subscribers and libraries, and their fields and
variants. With these limits:

- `<Entity>NotFound` follows its entity: renaming `Book` to `Copy` renames
  `BookNotFound` to `CopyNotFound` wherever it is named, and moves its file when
  the project declares it. Named alone, it is refused, pointing at the entity.
- A field copied with `pick:` or `include:` has the name of the field it copies,
  so naming the copy is refused, pointing at that field. A written field that
  replaces a copy is renamed with the copy, never alone.
- An entity's `id` keeps its name.
- A migration's folder, which is history, is never edited, and renaming a
  package's declaration is refused.

**What it refuses.** Each of these is `cli.rename_arguments`, before anything
changes:

- a new name already in use. The error names what holds it and its file, and
  lists the names in use that share its words, as
  [`semantic.duplicate_declaration`](../errors/semantic.duplicate_declaration.md)
  does;
- a name another declaration of its kind was born with, which stored records
  still know it by. `jadpo check` refuses a declaration written by hand with such
  a name too;
- a name that isn't one for its kind, or the name it has;
- a domain, a route or a test.

A name is in use where the new one has to be unique: among its owner's fields
and variants, in its library, in its domain for a private function or type, and
across the project for everything else. A rename whose result would have an error
the project didn't have changes nothing and shows the error. It takes `--json`.

### `jadpo domain`

Renames, splits or merges a domain
([Domains](01-project-layout-and-modules.md#domains)). It moves the files and
updates every place code names the domain: its `use` lines, the calls made
through it, its lines in `policy { actions: }` and the settings that list it.

Every declaration keeps its key
([Stable identity](18-records-and-manifest.md#stable-identity)), so stored data,
deliveries and the review still know each thing. `jadpo migrate new` finds
nothing to migrate, and the app's tests pass as they did.

```sh run project=domain-renaming
jadpo new todo > /dev/null
cd todo
jadpo domain rename hello greetings
```

```text output
  domains/hello
    - hello         folder of 5 files, renamed greetings

  domains/greetings
    + greetings     folder, was hello

  policy.jadpo
    ~ line 5        greetings, was hello

  access.jadpo_record
    ~ record        brought up to date

  database/identities.jadpo_record
    + domain hello  now greetings

Renamed domain hello to greetings

next: jadpo check  says whether the change needs an acceptance
```

A folder that moves whole is one line; the change list shows each other
line that changed, and the screen says which stored tables stay where they
are (`kept`).

- **`jadpo domain rename <domain> <new-name>`** moves the domain's folder.
  The identity registry gets one line, `domain hello -> greetings`, which
  the domain's types, functions and constants follow, since their keys
  carry their domain.
- **`jadpo domain merge <domain> <into>`** moves every file of one domain
  to the same place in another. A call between the two loses its
  qualifier, since a domain calls its own declarations by name, and what
  was `public` only for the other domain no longer is. Each type, function
  and constant that moves gets a line keeping the key it was born with,
  `type reminders.Reminder -> planning.Reminder`. Two files at one place,
  or a private name declared in both, is refused: combine or rename one
  first.
- **`jadpo domain split <domain> <new-domain> <name>...`** moves the
  declarations named to a new domain, with their files, the tests beside them
  and their templates and prompts.
  - **It splits only along a seam.** A reference between what moves and what
    stays is refused, naming each, with the command that moves all they reach
    when that still leaves something behind. The screen says `moved 4
    declarations`, `stayed 5, with no reference across`.
  - **What names them follows.** Calls into what moved name the new domain, and a
    setting that lists the domain lists the new one beside it.
  - **Thresholds and wording move too,** to the new domain's files of the same
    name, keeping their keys: each threshold in `monitoring.jadpo` watching what
    moves, and the wording of each message, email, enum and failure that moves,
    with its `sources.jadpo_record` lines. Each part leaving a file is its own
    row, `- keeping_notes  threshold, moved to notes`.

The records the move changes are written again. A renamed domain needs a
person's [acceptance](18-records-and-manifest.md#acceptances),
`greetings: DomainChange.renamed`, and the domain a split makes is
`DomainChange.created`. A merge needs none. In the review, the domain's events,
grants and thresholds read as kept, not as removed and added.

These are `cli.domain_arguments`, refused before anything changes: a domain the
project doesn't have, with the nearest; a new name that is a domain already,
isn't one for a domain, or is generic, reserved or declared; and the merges and
splits above. A move whose result would have an error the project didn't have
changes nothing and shows the error. It takes `--json`.

### `jadpo routes`

Lists every route with its full method and path, its file, its API, its
authentication, the query or action it runs and, for a route you write, its rate
limit.

- **Authentication** is `required`, `none` or `fresh`
  ([Routes: signed in by default](08-identity.md#routes-signed-in-by-default)). A
  connection's generated webhook shows `signature`
  ([External services](11-integrations.md)), and is listed under `webhooks
  /webhooks` when the app declares no `webhooks` API.
- **A rate limit** of `5/1h ip` is five an hour for each address, and `600/1m
  caller` is 600 a minute for each caller
  ([Rate limits](16-built-in-services.md#rate-limits)). `--json` gives it as
  `rate_limit`, `null` for a route the runtime answers.

### `jadpo sql`

Prints the SQL a query sends to PostgreSQL: each statement, one for each
include too, with the parameters that fill it. It takes `--json`. Tab completes
the project's queries and actions, and run without one, it fails and lists them.

- **For an action,** it prints each `create`, `update`, `delete` and transition
  the action writes, in order, with its parameters. With each, it says what a
  refusal raises: the constraint and the failure its `conflict:` arm names, the
  not-found failure, or a fault. For a transition whose `when:` can refuse a
  record, it also prints the statement that asks when no row changed.
- **`--explain`** also shows PostgreSQL's plan for each statement of a query. It
  is the generic plan, made for any values, without costs. The statements are
  planned on a disposable database at the latest migration, never on your app's
  own, so the plan is for an empty table. A database it can't make is
  [`cli.sql_explain_unavailable`](../errors/cli.sql_explain_unavailable.md). An
  action's writes find their record by a key, so they have no plan to show.
- **For a D1 store** it prints the SQLite D1 is sent
  ([Actions on D1](05-data.md#actions-on-d1)), each parameter `?1` with its type
  and the one SQLite keeps it as, `uuid as TEXT`. `--json` adds `"engine":
  "sqlite"`, and `--explain` refuses it.

### `jadpo ai show` and `jadpo ai record`

`jadpo ai show <prompt>` prints what a prompt sends a model: its type,
file and version, the instructions as the system message, the
conversation's turns, and the request as the user message, with each
placeholder as the file writes it ([AI](21-ai.md)). It takes `--json`, and
the prompt's name or its type's. A misspelt action or prompt is
`cli.ai_arguments` with the nearest name. A prompt with errors shows them
instead.

`jadpo ai record <prompt> --as <name>` asks the configured model once, as
the prompt's first `ai.generate` call does. It uses the values of the
prompt's last `jadpo dev` call, or those of `--fixture <fixture>`. It
keeps the answer, with the prompt's version, as
`recordings/<prompt>/<name>.json` beside the prompt, its plain values
replaced by placeholders.

Through a package's connection it never asks the live service and never
uses a stand-in credential. With nothing to ask with, it is refused
(`recording.refused`). A refusal, no answer, or an answer that doesn't
decode keeps nothing (`recording.failed`).

### `jadpo ai usage`

Shows the tokens the app's `ai` calls used today and this month (UTC) and
their estimated cost, by prompt and model, against
`ai: { limits: { per_day: } }`. It reads the counts in the limits' store,
and never a prompt or an answer ([AI](21-ai.md)).

It takes `--json`. It shows the day's tokens, calls and cost, a table of
each prompt and model, and a footer that fails once the day's tokens are
spent. The database is the one its connection's setting names, a running
`jadpo dev`'s, or `--url`'s. One it can't read is `ai.usage_unavailable`.

## Commands for the database, settings and translations
<!-- topic: commands-for-the-database-settings-and-translations -->

These commands change what sits beside your code: the database's
migrations, your local settings, and the wording of your app in each
language.

| Command | Does |
|---|---|
| `jadpo migrate new <purpose>` / `apply` / `status` | Writes, runs and lists migrations |
| `jadpo seed <name>` | Fills the development database from a seed |
| `jadpo call <name>` | Runs one query or action on your machine, JSON in and out |
| `jadpo config move <constant>` | Makes a constant a setting |
| `jadpo config set <field>` / `check` | Sets or checks your local settings in `.env.local` |
| `jadpo config generate <field>` | Writes a new key into a pipe, never to a terminal |
| `jadpo config push --workers <program>` | Stores the values a Workers program lacks on Cloudflare |
| `jadpo config rotation` | Counts the sealed rows still under the previous field key |
| `jadpo translations missing` / `unused` / `update` / `accept` | Shows and records the state of each language's wording |
| `jadpo translations builtin` | Lists Jadpo's own messages your app can show |
| `jadpo translations export` / `import` | Exchanges wording with translation services |

### `jadpo migrate`

- **`new <purpose>`** writes the next migration, or finishes the latest once its
  decisions are written ([Migrations](05-data.md#migrations)). You run it for a
  change that needs a decision, or to choose the purpose yourself: outside CI,
  `jadpo check` writes any other migration for you. An error waiting for a
  person's acceptance (`acceptance.missing`, `acceptance.no_reason`) stops
  neither.
- **`apply` and `status`** take the database's URL with `--url`, and `--store`
  when there are several. Otherwise they read it from the connection's setting,
  in the environment and then `.env.local`.
- **A D1 store** has no address, and refuses `--url`. `apply` and `status` use its
  database on this machine, workerd's local D1 kept under `.jadpo/d1/`, which
  `jadpo dev` runs too ([Actions on D1](05-data.md#actions-on-d1)).

With `--remote`, `apply` and `status` use a D1 store's database on
Cloudflare instead, through Cloudflare's D1 HTTP API. They read these from the
environment and then `.env.local`:

| Variable | Holds |
|---|---|
| `CLOUDFLARE_API_TOKEN` | The API token, never shown. A global API key, `CLOUDFLARE_API_KEY`, is refused, since a token can be limited to D1 |
| `CLOUDFLARE_ACCOUNT_ID` | The account. Without it, Jadpo uses the only account the token reaches, and refuses when there are several |
| `CLOUDFLARE_API_BASE_URL` | The API's address, when it is elsewhere |
| `JADPO_D1_<binding>` | The database, as `jadpo build` writes it into the Wrangler file |

Each migration goes as one request, its statements and its record together, which
D1 runs as one batch.

```sh
CLOUDFLARE_API_TOKEN=… JADPO_D1_MAIN=… jadpo migrate apply --remote
```

**Removing data for good.** `new <purpose> --drop <name>` also removes a retired
field or entity, named as `changes.jadpo` names it, `Todo.legacy_flag` or
`Todo`, one to a migration ([Removing data](05-data.md#removing-data)). It takes
`jadpo_flags` too, the feature flags' two tables, once no flag is declared. It
refuses anything not retired, and while the latest migration waits for its
decisions. With nothing to migrate, `new` lists what is still retired. `apply`
lists what each migration it ran removed, and refuses a project with a removal
nobody accepted
([`migration.drop_not_accepted`](../errors/migration.drop_not_accepted.md)).

**A missing purpose** is asked for at a prompt, `? What does this migration
do?`, offering the purpose the changes suggest (`initial` for the first
migration), which enter takes. An answer no folder can be named after is asked
again, naming the lower_snake_case form to write. Without a terminal, with
`--json`, or when the input ends, it is `cli.migrate_arguments`, naming the
purpose to use.

### `jadpo seed`

`jadpo seed <name>` runs `database/seeds/<name>.jadpo`
([Seeds](05-data.md#seeds)) against the development database. Each
store's database is the one `--url` names, for a project with one store,
else the address its connection's setting gives, else the one a running
`jadpo dev` started. Pending migrations are applied first.

```text
$ jadpo seed first_staff
✓ Applied 1 migration to `main`

✓ Seeded `first_staff` in 154 ms
    main  localhost:5432/library_dev
```

The address is shown without its credentials. A seed that stops shows
where, as a test's failure does: the failure or fault, its code, the
calls that led there, and that what its earlier calls committed stays
(`seed.failed`). A database that isn't on this machine is refused before
anything runs (`seed.production_refused`).

### `jadpo call`

`jadpo call <name>` runs one query or action against the database on
this machine and prints what it answers as JSON
([Running a query or action](17-debugging-and-review.md#running-a-query-or-action-jadpo-call)).
`--input` holds its arguments, one JSON object of its parameters by
name; `--as <user id>` signs in as that user, and without it the caller
isn't signed in; `--rollback` rolls back what an action writes. The
database is found as `jadpo seed` finds it, and one that isn't on this
machine is refused before anything runs (`call.production_refused`), as
is one with migrations not yet applied (`call.unavailable`).

### `jadpo config move`

`jadpo config move <constant>` turns a constant into a setting: a
`config` field of its name and type, with its value as `default:`. It
deletes the constant and rewrites every read to `config.<name>`
([Making a constant a setting](10-configuration-and-time.md#making-a-constant-a-setting)).

Name the constant as code reads it (`security.max_login_attempts`), or
after its domain. It lists what changed, file by file, then the setting
and its variable. It refuses with `configuration.move_type_unsupported`,
`configuration.move_name_taken` and `configuration.move_read_unsupported`,
every reason at once, and changes nothing. A move whose result wouldn't
check is undone. It takes `--json`.

### `jadpo config set` and `jadpo config check`

**`check`** lists each setting as `set`, `default`, `missing` or `invalid`,
with its variable, against the environment and then `.env.local`. It
reports each problem as `configuration.value_missing` or
`configuration.value_invalid` and never prints a value. It takes `--json`.

**`set <field>`** asks for one value at a prompt, hidden for a secret, so the
value never goes on the command line. It checks the value against the setting's
type, writes it to `.env.local`, and adds `.env.local` to `.gitignore`. It writes
only an ordinary file, and only if the file hasn't changed since it was read. It
refuses `--json` and a missing terminal.

**Making a key.** Two forms write a new key and never show it:

- `set <field> --generate` writes it to `.env.local`, with no prompt and no
  terminal, and prints nothing. With `--json` it gives a document naming the
  setting, never the value.
- `generate <field>` writes it alone to its output, for a pipe into a secret
  manager, and keeps nothing. At a terminal, or with `--json`, it is
  `cli.config_generate_refused`.

For a `Matter.ThreadDataset`, each writes a new Thread network's dataset
([Thread networks](11-integrations.md#thread-networks)). With `set`, a setting
that isn't of a key type is `cli.config_arguments`, and one that already has a
value, in the environment or the file, is `cli.config_generate_refused`.

**`rotation`** says whether an old field key can go
([Rotating the key](15-personal-data.md#rotating-the-key)). It counts, for each
sealed field, how many rows hold a value, and how many of them the
application's `field_encryption_key:`, its `_PREVIOUS` and neither sealed. It
reads the connection's database, or the one `--url` names, and never prints a
key. It ends on one of:

- `FIELD_ENCRYPTION_KEY_PREVIOUS can go`
- `Rotation under way`
- `No rotation under way`
- `Rows no key opens`, the only one it colours as a problem

It exits 0 whichever it is, and its `--json` holds `can_remove_previous`. A
database it can't read is `cli.config_rotation_unavailable`.

### `jadpo config push`

`push --workers <program>` stores a Workers program's values on Cloudflare
([Values on Workers](10-configuration-and-time.md#values-on-workers-jadpo-config-push)):

1. It lists the Worker's secrets with `wrangler secret list`, which gives no
   values.
2. It asks, as `set` asks, for each setting with no default that Cloudflare
   lacks. It makes a key, an `EncryptionKey` or a `PrivateKey`, itself.
3. It checks each value against its type, asking again up to three times.
4. It stores them all as secrets with one `wrangler secret bulk`, reading JSON
   from its standard input, and lists again to check they arrived.

It covers each setting the program reads, except a database's address, which is a
Hyperdrive binding. It deletes nothing, and lists a secret the app doesn't
declare as `left as it is`. The Worker is `<app>-<deployable>`, as `jadpo build`
names it. Wrangler is the `wrangler` on `PATH`, else 4.168.0 through `npx`.

- `--set <setting>` also asks for a setting with a default that Cloudflare
  lacks, and `--reset <setting>` for one Cloudflare holds, replacing it.
  Each may be given more than once.
- `--env <name>` is handed to Wrangler, which names the Worker
  `<worker>-<name>`.
- `--dry-run` lists each setting as `set`, `missing`, `reset` or `default`,
  with its variable, and asks nothing. It takes `--json`, whose `ready`
  says whether nothing is missing.

With nothing to ask for it needs no terminal and takes `--json`. Its errors:

| Error | When |
|---|---|
| `cli.config_tty_required` | There is something to ask for, and no terminal. It refuses `--json` then too |
| `cli.config_push_failed` | Wrangler is absent, signed out or failed. It gives Wrangler's own reason |
| `cli.config_reset_refused` | `--reset` of the field key while the Worker holds no `FIELD_ENCRYPTION_KEY_PREVIOUS` |
| `cli.config_arguments` | A program not built for Workers, or a `--set` or `--reset` naming a setting it doesn't hold |

### `jadpo translations`

Each of these takes `--json` ([Tooling for
translations](10-configuration-and-time.md#tooling-for-translations)).

- `missing [<locale>]` lists, under the language file each is in, the
  wording a locale lacks and what a locale still in progress falls back
  on. It also lists translations made from wording that has since changed,
  and wording not yet accepted.
- `unused` lists the messages no code calls, and the app's wording of
  library packages' text that shows nothing.
- `update` records each translation's source in
  `translations/sources.jadpo_record`.
- `accept <locale>` accepts a locale's changed wording.

`missing` and `unused` succeed whatever they list. `update` and `accept`
stop on syntax errors, write one status line for each record, and say
`still stale` of a translation nobody redid. A misspelt action or locale is
`cli.translations_arguments`, with the nearest name.

`jadpo translations builtin` lists Jadpo's own messages your app can
show, by feature: their fields, the wording Jadpo ships and the locales
that still need it. It lists only the messages of features your app has
on, takes `--json` and succeeds whatever it lists. `missing`, `update` and
`accept` take the root `translations/` folder's wording of these messages
in with the rest ([Jadpo's and packages'
text](10-configuration-and-time.md#jadpos-and-packages-text)).

`jadpo translations export [<locale>]` and `import <file>` exchange
messages, their descriptions and their wording with translation services,
as XLIFF 2.0 or JSON. Each takes `--json`.

- `export` writes `build/translations/<locale>.xlf` for each translated
  locale, or the default locale's source file. `--format json` and
  `--out <folder>` change the format and the folder.
- `import` checks what comes back as `jadpo check` would. It writes the
  language files and the record, or nothing. It refuses with the language
  files' own rules, at the unit of the file, or with
  `translation.exchange_unit_unknown` or
  `translation.exchange_file_invalid`.

Library packages' text is exchanged under each package's folder name, and
written back as the app's, in the root file.

## Commands for records, findings and review
<!-- topic: commands-for-records-findings-and-review -->

Some files in your project are records: files Jadpo writes for you to
commit, such as the record of your public API, which a reviewer reads in a
pull request ([Review and records](18-records-and-manifest.md)). These
commands keep them current, and deal with the findings `jadpo check`
leaves for a person or an agent to settle.

| Command | Does |
|---|---|
| `jadpo api update` | Rewrites the committed record of each public API |
| `jadpo client ts <folder \| address> --out <folder>` | Writes a TypeScript client of an app's API, for a frontend to commit |
| `jadpo records` | Lists every committed record and flags any out of date |
| `jadpo acceptance new` | Drafts a person's acceptance of the changes that need one |
| `jadpo approval` | Writes the report a reviewer reads: what a change does, decisions first |
| `jadpo review <pr>` | Opens that report for a pull request, without touching your checkout |
| `jadpo declines list` / `clear` | Lists or removes your declines |
| `jadpo fix` | Applies every automatic fix, or the one you pick for a finding |
| `jadpo suggest` | Hints where code could use a standard type or operation |

### `jadpo api update`

Rewrites the committed record of the public API, `api/main.jadpo_record`,
from the source. It writes one record per API with routes, as
`api/<api>.jadpo_record` in [the record
format](18-records-and-manifest.md#the-record-format), and removes the
record of an API that has no routes. A record has no `version:`: the
OpenAPI version is a hash of it.

You rarely run it: outside CI, `jadpo check` writes a record that disagrees with
the source itself. With `CI` set it fails on one (`record.out_of_date`), and it
fails everywhere on one edited by hand (`record.edited`). A record under its old
name, `api/<api>.api`, is removed.

### `jadpo client`

`jadpo client ts <folder | address> --out <folder>` writes a TypeScript
client of one app's API into the `--out` folder, for a frontend to commit
([A TypeScript client](07-http.md#a-typescript-client)). It finds the API
as `jadpo package add` does: from the app's folder, the OpenAPI document
`jadpo check` would write, or from an address, the document its API serves.
`--api <name>` picks one of a folder's APIs.

```text
$ jadpo client ts ../todo-api --out src/api
Wrote the TypeScript client to src/api
    from      ../../../todo-api
    api       main
    contract  d7acd63e4a6a
    wording   en_gb

client written: 8 routes, 6 files
```

It writes `package.json`, `index.js` and `index.d.ts`, `runtime.js` and
`runtime.d.ts`, `failures/<locale>.json`, and `jadpo-client.json`, which
records the source, the API, its contract and each file's digest. Running
it again writes every file afresh and removes any it no longer writes. A
folder holding files no client wrote, a language other than `ts`, or a
missing app or `--out` is `cli.client_arguments`. It isn't part of
`jadpo build`, since the client belongs to the frontend.

`jadpo check` in the API's app finds every client in the same repository
written from it. One whose API has changed since is an alert naming the
command that writes it again; one with a file changed by hand or missing
is `client.edited`, as a record edited by hand is `record.edited`.

### `jadpo records`

Lists every committed record (the `.jadpo_record` files and `jadpo.lock`)
grouped by the command that writes it, each with its state. It fails while
one needs its command. `jadpo records update` brings every record up to
date at once and moves records from their old names.

### `jadpo acceptance new`

`jadpo acceptance new <purpose>` writes
`acceptances/<stamp>_<purpose>.jadpo`, listing every change since the
default branch at its merge base that needs a person and that no
acceptance this change adds lists yet, with no reason
([Acceptances](18-records-and-manifest.md#acceptances)). The stamp is the
minute in UTC, as a migration's is. Accepting is the person's decision,
so an agent asks them first and runs it only once they agree to the
change, then writes their own words as the reason on a `///` line above
`acceptance`, with who said them and where; `jadpo check` fails until a
reason is there.

```text
$ jadpo acceptance new open_the_catalogue
✓ Wrote acceptances/20261030T1400_open_the_catalogue.jadpo
    "main GET /books"    PolicyChange.route_public
    lending.Book.read    PolicyChange.widened

◆ decision  2 changes wait for a person's reason
  at        acceptances/20261030T1400_open_the_catalogue.jadpo:1
  next      Write your user's own words agreeing to these changes on a `///`
            line above `acceptance`, with who said them and where; without
            their agreement, stop and ask them. (human)
```

A migration still to write doesn't stop it: what needs a person is read
from the source and its records, and a data change's acceptance is
drafted once the migration making it is written, so neither ever waits
for the other. Other errors in the source stop it, as they stop `jadpo
check`. With `--json`, `data` holds the `file`, each change's `subject` and
`change`, and `reason: false`. `--before <branch or commit>` compares with another base, as `jadpo check`'s
does.

A purpose that isn't lower_snake_case, nothing waiting for an acceptance, or
nothing to compare with (outside git, before the first commit) is
`cli.acceptance_arguments`. A base the clone doesn't hold is
`acceptance.base_missing`.

### `jadpo approval`

`jadpo approval` writes what a change does, for a reviewer to read:
`build/review/approval.md` and `.json`, and a page that shows it,
`approval.html` ([The web view](17-debugging-and-review.md#the-web-view)).
[Reviewing a change](17-debugging-and-review.md#reviewing-a-change) gives what it
says, in order, and what it prints.

- **What it compares.** This change and the default branch at its merge base, or
  the branch or commit `--before <ref>` names, as `jadpo check`'s does. It builds
  that side with this compiler, once per commit, keeping its manifest in
  `build/before/<commit>/`
  ([Comparing two builds](18-records-and-manifest.md#comparing-two-builds)). With
  nothing before it, the report holds only what
  [a first record holds](18-records-and-manifest.md#what-a-first-record-holds).
- **Queries.** The report says the queries the change adds to each route, schedule
  and subscriber.
- **`--production <file>`** takes path counts exported from your monitoring tool,
  and says how much of what production uses the change touches
  ([Production in review](17-debugging-and-review.md#production-in-review)). A
  file that isn't them is
  [`cli.production_counts`](../errors/cli.production_counts.md).
- **It fails only when it can't write the report:** a source with errors
  (`approval not written`, each error shown), `cli.approval_arguments` for an
  argument, a `--before` git doesn't know or nothing to compare with, and
  `acceptance.base_missing` for a base the clone doesn't hold.

### `jadpo review`

`jadpo review <pr>` fetches a pull request, writes `jadpo approval`'s report of
it and opens the page. `<pr>` is its number or its address.
[Reviewing a pull request](17-debugging-and-review.md#reviewing-a-pull-request)
says what it compares, which release writes the report and what a pull request
can't do to you.

- **Where.** In a git worktree of its own in the user's cache folder,
  `jadpo/reviews/<repository>/<number>/`. Your checkout is never changed.
- **`--base <branch>`** names the branch the pull request merges into, for when
  the git host doesn't say.
- **`--no-open`** writes the page without opening it. It opens only from a
  terminal, never with `--json` or in CI.
- **`--json`** gives the pull request's `number`, `head`, `base` and `onto`, the
  `release` that wrote the report, `release_changes` when the pull request
  changes that, the `page`, the `worktree`, and the `report` itself.
- **It fails when there is no report to show:**

| Error | When |
|---|---|
| [`cli.review_arguments`](../errors/cli.review_arguments.md) | What was given isn't a pull request, or is on no remote of this repository |
| [`review.fetch_failed`](../errors/review.fetch_failed.md) | git couldn't fetch it, or the remote has none of that number |
| [`review.link_outside`](../errors/review.link_outside.md) | Its `jadpo.lock` links a package to a folder outside it |
| [`review.not_written`](../errors/review.not_written.md) | Its source has errors, or the base's release writes no page |
| [`review.worktree_changed`](../errors/review.worktree_changed.md) | You changed something in the worktree of an earlier review |

A clone without the commit it left its base at is `acceptance.base_missing`, and
a base whose release can't be fetched is
[`toolchain.version_newer` or `toolchain.version_older`](#when-the-release-cant-be-run).

### `jadpo declines list` and `clear`

A decline is a line in your code that answers a judgement-call finding
with a reason, `decline <rule>: "<reason>"` ([Declining a judgement
call](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

`list` shows every decline with its rule, place and reason, as one list in
file order. A reason too long for its row goes on the lines under it.
`clear` removes the matching decline lines, so each finding comes back. It
stops on syntax errors and points at `jadpo check` afterwards. Both take
`--rule <id>`, a path and `--json`. An unknown action or rule, or a path
outside the project, is `cli.declines_arguments`.

### `jadpo fix`

Applies fixes through the same code as the editor's quick fix.

- Alone, it applies every edit `jadpo check`'s errors carry that is an
  agent's to make and leaves no choice, the ones each error shows under
  `fix`. It checks again after each round, since one fix can bring the
  next to light: `attempt` written in front of a call, then the `fails`
  list it needs. It lists what it changed, file by file, a row per error
  with its line and the step it made, then `✓ Fixed 3 errors in 2 files`,
  and names `jadpo check` while errors are left. A round that would stop
  a file parsing is put back. With nothing to apply, it lists each
  `type.standard_clash` and `type.standard_exists` finding with the fixes
  it takes.
- A real choice stays a command of its own: `jadpo fix <name> swap` and
  `jadpo fix <name> rename <NewName>`, for a release of Jadpo that adds a
  standard type your app already names ([A release that adds a standard
  type](19-standard-library.md#a-release-that-adds-a-standard-type)), list
  what changed, file by file.

**`jadpo fix` never applies anything that needs a person.** It never
writes an acceptance or a decline, never widens who can read or write
anything, and never settles a migration's decision, such as a backfill or
a drop that loses data. However mechanical its edit looks, it leaves:

- an error whose next step is `(human)`, every `acceptance.*` error and a
  security rule's;
- every edit of a `policy.`, `privacy.`, `visibility.`, `identity.`,
  `migration.`, `record.` or `decline.` rule;
- every edit of a file in `acceptances/`, `database/` or a `.jadpo_record`.

`jadpo check` never counts them in its hint.

A fix whose result would add an error changes nothing and shows the
error. A swap of a type already stored or on the wire also brings the
records it changes up to date and writes its data migration, then names
`jadpo acceptance new` for the acceptances a person gives
([Swap to the standard type](19-standard-library.md#swap-to-the-standard-type)).
A name with nothing to fix, a fix it doesn't take, or a name already
taken is `cli.fix_arguments`. It takes `--json`: alone, `data` holds
`fixed`, each with its `path`, `line`, `rule` and `change`, and
`errorsLeft`. Its rename isn't `jadpo rename`: it writes no identity line.

### `jadpo suggest`

Hints where code could use a standard type or operation, and never edits
([Suggestions](#suggestions)). It takes `--json`.

| Form | Does |
|---|---|
| `jadpo suggest` | Formats, then reports numbered findings and ends with the agent's instruction |
| `--catalogue` | Lists every signal |
| `ignore <number> "<why>"` | Keeps a suggestion quiet, in `ignored_suggestions.jadpo_record` |
| `found <file>:<line> <Type or operation> "<why>"` | Teaches a miss, in `taught_suggestions.jadpo_record` |
| `share`, `share --approve`, `--decline`, `--new-token` | Sends what was learned to Jadpo HQ |

The findings come from the signals on the standard types' entries, the
loop and operation tables, and the registry's fingerprints of published
functions ([Functions that already exist](#functions-that-already-exist)).
`ignore` and `found` also add to `.jadpo/suggest_pending`. A
wrong number, place, type or operation is `cli.suggest_arguments`.

`share` sends the pending hashes and shows the snippets HQ asks for, with
the exact payload. It sends those only with `--approve`. It stops at once
when sharing is turned off, and an HQ that can't be reached or refuses is
`suggest.share_failed` ([Sharing with Jadpo HQ](#sharing-with-jadpo-hq)).

Not built yet: Jadpo HQ itself: `share` is built against a fake of it.

## Commands for background work
<!-- topic: commands-for-background-work -->

These commands are for an operator: the person who looks after a running
app. They show what the app's schedules and event deliveries did, and let
you retry or stop what went wrong ([What an operator
sees](12-jobs-and-events.md#what-an-operator-sees)).

| Command | Does |
|---|---|
| `jadpo deliveries` | Lists, retries, dismisses, cancels and resolves schedule runs and event deliveries |
| `jadpo schedules` | Lists schedules; `run`, `pause`, `resume`, `history` |
| `jadpo privacy` | Lists a person's data requests |

**A D1 store's database.** For a store on D1, these commands, and
`jadpo flags`, `jadpo batches`, `jadpo runs`, `jadpo ai usage`,
`jadpo analytics` and `jadpo experiments`, read
and change its database on this machine, workerd's local D1 under
`.jadpo/d1/`. With `--remote` they use its database on Cloudflare
instead, reached as [`jadpo migrate apply --remote`](#jadpo-migrate)
reaches it, with the same settings, and each change and its log row go
as one request, which D1 runs as one batch
([Actions on D1](05-data.md#actions-on-d1)). `--remote` is refused beside
`--url`, which names a database too, and for a store that isn't on D1.

```sh
CLOUDFLARE_API_TOKEN=… JADPO_D1_MAIN=… jadpo deliveries --remote
```

### `jadpo deliveries`

`delivery` is a synonym, and it takes `--json`.

**What it lists.** A table of what is `failed` or `outcome_unknown`,
newest first, 20 to a page (`--page`), with a footer and one hint. Diverged
deliveries and a route's unfinished steps are listed too. A delivery is
`diverged` when a deploy changed the steps of the action it was part way through.
`--state` lists those `pending`, `running`, `held`, `dismissed`, `cancelled`,
`diverged`, `unfinished` or `abandoned` instead.

- **Alerts** are above the table. There is one for each connection whose circuit
  breaker is holding deliveries: it stops calls to a provider that keeps failing,
  for a time. There is one for a multi-step run unfinished for a day, and `--json`
  gives the metric on unfinished records.
- **Parked queue messages** are listed as `failed`, as `queue <connection> ·
  <Event>` with their reason as the code.
- **A batch run that failed** is listed as `batch <action>`, with when it ended
  and how far it got, until `dismiss` sets it aside. `--state running` and
  `--state cancelled` list those going and those stopped. `show <id>` shows one
  as [`jadpo batches show`](#jadpo-batches) does, and `cancel <id>` stops a
  running one.

**Acting on one.** `retry`, `dismiss`, `cancel` and `resolve <id> --done`
or `--not-done` take an id's last 8 hex digits. Each works only from the
states it applies to (`deliveries.wrong_state`, `deliveries.not_found`),
and each is logged with the operator's name and database role. A
schedule's failed run is retried through the app's tick, as
`jadpo schedules run` retries it. A parked queue message is retried
through the app's next tick, or dismissed.

**An action with several changing calls.** `show <id>` lists each step an
unfinished multi-step action recorded, never a request, an answer or a
key, and the one thing to do. `retry <id> --not-done` sends again a step
that is in doubt or failed, under its next key generation. `abandon <id>`
gives the run up ([Several changing calls through a package](11-integrations.md#several-changing-calls-through-a-package)).

### `jadpo schedules`

Takes `--json`. Alone, it shows a table of each schedule's last run and
next due time, or `‖ paused`, the alerts that hold, and a footer. A
schedule over records has no one next due time, so it shows `per
record`, and `run` runs it for every record. Each
entity's built-in purge schedule is listed too, as `Member.purge`, its
runs showing the records they purged ([Watching
schedules](12-jobs-and-events.md#watching-schedules)).

- `history <name>` shows 20 records a page (`--page`), grouped by day,
  then the metrics.
- `pause` and `resume` set the schedule's state.
- `run` runs it now in this process under its lease (`schedules.lease_held`,
  `schedules.run_failed`), but only against a running `jadpo dev`'s own
  database. Against a deployment it asks the deployment's own tick to run
  it and waits for its record (`schedules.no_tick`; [Running a schedule by
  hand](12-jobs-and-events.md#running-a-schedule-by-hand)).

The database is `--url`'s, the connection's setting's, or a running
`jadpo dev`'s. An unknown name is `cli.schedules_arguments`, with the
nearest.

### `jadpo privacy`

`jadpo privacy requests` lists the data requests people have made
([Data requests](15-personal-data.md#data-requests)). It takes `--json`.

Alone, it lists those still to finish, the nearest legal deadline first, 20
to a page (`--page`): each request's id, whether it is an export or an
erasure, how it started (`email`, `signed in` or `staff`), how it stands
and when it is due. `--state` lists those in one state, and `--all` every
request, newest first. An export's states are `received`, `ready`,
`downloaded` and `expired`, an erasure's `received`, `erasing`, `stalled`,
`completed` and `cancelled`. `stalled` means a provider gave up, and the
request is waiting for an operator: `jadpo deliveries` shows what it is
waiting for.

Above the footer an alert line says how many are past their deadline or
within a week of it. The list shows no address, only each request's id;
`--json` adds who made it, how their identity was checked and the person's
`id`.

The database is `--url`'s, the connection's setting's, or a running
`jadpo dev`'s. A database it can't read is `privacy.unavailable`, and an
unknown state or action `cli.privacy_arguments`.

## Commands for packages
<!-- topic: commands-for-packages -->

A package is code you install rather than write: a library, or a provider
package that calls an outside service such as Stripe ([External
services](11-integrations.md)). These commands install, inspect and change
the packages an app uses; making and publishing one is [Commands for making
and publishing packages](#commands-for-making-and-publishing-packages). Each
built one takes `--json`, and an unknown package, connection or operation is
`cli.package_arguments`, with the nearest.

| Command | Does |
|---|---|
| `jadpo package add <name or source>` | Installs a package |
| `jadpo package import <format> <file>` | Turns a published API description into the app's own integration |
| `jadpo package update <name> [--to <version>] [--plan]` / `remove <name>` | Moves a package to a new version, shows what moving it would reach, or removes it |
| `jadpo package outdated` | Lists each installed package's newer releases and advisories |
| `jadpo package show <name> [<declaration>]` | Prints a package's description and public surface |
| `jadpo package link <path>` / `unlink <name>` | Compiles the app against a package's live checkout |
| `jadpo package recipe <package> <recipe> --into <domain>` | Copies a package's recipe into your code |
| `jadpo package search <words> [--from <type>] [--to <type>] [--kind <kind>]` | Finds packages and standard-library functions for a need |
| `jadpo package audit` | Lists the advisories against the app's packages, and whether the app reaches each |

### `jadpo package add`

Installs a package into `packages/<name>/<version>/` and `jadpo.lock`. It
installs from the registry by its exact name, `@acme/postcodes`, from a
folder, or from a git repository's tag, such as
`github.com/acme/acme-pricing@v2.1.0` ([Where packages come
from](11-integrations.md#where-packages-come-from)). A bare name means Jadpo's
own package: `jadpo package add resend` is `@jadpo/resend`.

From the registry it takes the newest release that isn't yanked or a
pre-release, or the one `--to <version>` names, once the registry's public log
proves it (`install.not_proved`). It shows the publisher, whether they are
verified, the package's age and its facts. A name or release the registry
doesn't have is `install.not_in_registry`, a yanked release `install.yanked`,
and a registry it can't read `registry.unreachable` ([How the registry commands
work](11-integrations.md#how-the-registry-commands-work)).

The package is compiled as the app's own integration, copied without hidden
files, and locked with its version, digest and source. Its surface (the names it
makes public) must match its committed `surface.jadpo_record` byte for byte
(`install.surface_mismatch`). A repository or tag that can't be read is
`install.fetch_failed`. An install that adds a name the app already uses is
undone.

**From another Jadpo app.** Give its folder, `jadpo package add ../depot`, or the
address its API is called at, `jadpo package add https://api.depot.example`. It
makes that API's package in one step, with the events the app publishes, then
verifies, installs and locks it as `app`
([Packages from other Jadpo apps](11-integrations.md#packages-from-other-jadpo-apps)).

- It reads the OpenAPI document the app's `jadpo check` would write, or the one
  its API serves at `<address>/openapi.json`, exactly.
- `--api <name>` picks one of a folder's APIs, and `--as <Name.vN>` names the
  package.
- `JADPO_PACKAGE_KEY` holds the service key an address's document is read with.
- A document that isn't a Jadpo application's is `cli.package_arguments`: import
  it with `jadpo package import`.

### `jadpo package import`

Turns a published description of an API into the app's own integration,
in `shared/providers/<name>/<version>/`, merging your corrections.
`--as <Name.vN>` names it. It reads `openapi`.

### `jadpo package update` and `remove`

What `update` moves a package to depends on where it came from:

| From | Moves to |
|---|---|
| A folder | What the folder holds |
| Git | Its newest release of the same major version |
| The registry | Its newest release of that major version at least three days old, or one marked urgent, naming the newer ones it skipped |
| Another Jadpo app's API | The package made again from the folder or address its lock line names ([When the other app changes](11-integrations.md#when-the-other-app-changes)) |

- **`--to <version>`** takes that release at once.
- **Another app's API.** An additive change is the package's next minor version.
  A breaking one is a new major version installed beside it, listing each of the
  app's calls it breaks. `--api <name>` picks the API of a folder whose app has
  several.
- **An installed folder changed by hand** (`package.digest_mismatch`) is installed
  again from its source, even when its release is the newest.
- **What it lists.** Each surface entry added, changed or removed, marked `used by
  the app`. Then, under `Needs a person`, each change of what the app uses that an
  acceptance must list
  ([Records and manifest](18-records-and-manifest.md#package-upgrades)).
- **A package from git** needs a person's acceptance once installed
  (`PackageChange.git_source`), unless its repository is under one of
  `packages:`'s `own_sources:`.

`remove` is refused while the app's code has `use packages/<name>`
(`install.in_use`).

**Plan an update first.** `update <name> --plan` takes the same release and
changes nothing. It compiles the app against the release in a scratch copy, and
lists:

- each change, with the actions, routes, jobs and stored fields it reaches, found
  as [`jadpo impact`](#jadpo-impact) finds them;
- the compile errors, out-of-date records, schema changes and `Needs a person`
  review that would follow.

With `--to <version>` it plans that release, an older one included: going back
says `back to`. Its screen and its `--json` are in [How packages are installed and
linked](11-integrations.md#how-packages-are-installed-and-linked).

### `jadpo package outdated`

Lists every package the app installs, one line each: the release
installed, the one `update` would take, the newest of a later major, and
each advisory against the release installed ([Which packages have a newer
release](18-records-and-manifest.md#which-packages-have-a-newer-release-jadpo-package-outdated)).
It compiles nothing, runs no package code and changes nothing, so it passes
whatever it finds. It asks the registry, and reads a git repository's
`v<version>` tags by name. It says `not checked` for a folder or a link, and a
source it can't reach is said on its line.

For whether the app reaches an advisory, run `audit`, which the hint names. For
one package's plan, run `update <name> --plan`: a package name given to
`outdated` is `cli.package_arguments`.

### `jadpo package show`

Prints a package's description, licence, version, kind and public
surface, or one declaration with its file. It takes the package's folder
name, its name in code, or, for one from the registry, the registry name
`jadpo package add` took (`@acme/postcodes`), which `add`'s hint names.
`packages` is a synonym ([A package's surface](11-integrations.md#a-packages-surface)).

It shows the description, the package's facts, its version and source from its
lock line (or "the app's own"), [what a release
shows](11-integrations.md#what-a-release-shows), a list per section and a footer
counting them. What a release shows is left out while the app's own integration
has errors. Given a declaration, it prints that in full with its file and line and
its whole description. `--guide` prints the package's `GUIDE.md`.

### `jadpo package link` and `unlink`

`link <path>` compiles the app against a package's live checkout: the
lock's line becomes `link <path>`, and the line it replaced is kept in
`.jadpo/links`. Every check reads the checkout in place of the installed
folder and shows its problems there. `unlink <name>` restores the
installed version.

A link is for development only. With `CI` set, `jadpo check` and
`jadpo test` refuse it (`install.link_refused`), and `jadpo build` always
does.

### `jadpo package recipe`

Copies a package's recipe into a domain, where it becomes the app's own
code. Every file under the package's `recipes/<recipe>/` is copied to the
same path under `domains/<domain>/`, all or nothing, and never over a file
the app has. The screen lists each file written, then `jadpo check` as
the hint. `jadpo package check` compiles each recipe in the package's
`sample/` app and runs the recipe's own tests there.

### `jadpo package search`

`search <words> [--from <type>] [--to <type>] [--kind <library or provider>]`
asks the registry for what answers a need, the standard library's first, each
result naming the function and why it matched ([Search](11-integrations.md#search)).
`--from` and `--to` read a standard type, or a type of the app here, and send
its shape, never its name or source.

### `jadpo package audit`

Lists the advisories against the app's packages from the registry, and says
whether the app reaches each declaration they name. One it reaches is
`package.advisory`, which fails the command, so CI stops on it; one it doesn't
is listed, and the command passes. It is the one check that goes online
([Yanks, takedowns and advisories](11-integrations.md#yanks-takedowns-and-advisories)).

Not built yet:

- `jadpo package import` for `smithy`, `postman`, `har` and `dts`. They
  are `toolchain.not_built_yet` until first needed.

## Commands for making and publishing packages
<!-- topic: commands-for-making-and-publishing-packages -->

These commands start a package in its own repository, confirm it against
its API, hold it to the publishing bar and release it on the registry
([Developing and publishing a
package](11-integrations.md#developing-and-publishing-a-package)). Using
the packages an app installs is [Commands for
packages](#commands-for-packages). Each takes `--json`.

| Command | Does |
|---|---|
| `jadpo package new <Name> --library` or `--provider` `[--publisher <handle>]` | Starts a package in its own repository |
| `jadpo package record <connection> <operation>` | Confirms an operation against the sandbox and saves the recording |
| `jadpo package conform <package> <capability>` | Runs a capability's conformance suite |
| `jadpo package protocol <document>` | Checks a registry's OpenAPI document against the registry protocol |
| `jadpo package check` | Runs the publishing bar on a package |
| `jadpo package publish [--dry-run]` | Asks the registry to release the package from a tag |
| `jadpo package preview [<folder>]` | Serves the package's registry page locally |
| `jadpo package verify <folder> [--previous <folder>] [--publisher <handle>] [--no-run]`, `jadpo package verify --serve` | The registry's verifier: the bar, facts, change record and fingerprints, and the service that answers the registry |

### `jadpo package new`

Starts a package in its own repository ([Developing and publishing a
package](11-integrations.md#developing-and-publishing-a-package)): `new <Name>
--library` for code an app calls, or `--provider` for a package that describes
an API. `<Name>` is its name in code, in UpperCamelCase and without a version,
since it starts at `v1`. The folder is made where the command runs and named as
the registry writes the name: `AcmeCouriers` goes in `acme-couriers/`.

It writes the package format, `recipes/`, a `sample/` app and `GUIDE.md`, with a
small example of each kind of file to replace, and the `CHANGELOG.md` and
`surface.jadpo_record` of its first release. So it passes `jadpo package check`
as written. `.gitignore` and `.gitattributes` sit beside them. Git isn't run:
making the repository is yours.

- **A library** starts with the `starter` library, a recipe and a test.
- **A provider** starts with the `account` resource, its two types listed in
  `reviewed:`, a recipe and hosts ending `.example`. It has no recording, so its
  contract says nothing is confirmed until `jadpo package record` has called the
  API. Add a type of your own to `reviewed:` once you have gone through it against
  the API's documentation.
- `--publisher <handle>` writes the index's `publisher:`. Without it the command
  asks on a terminal, where enter leaves the key out, and leaves it out
  everywhere else, `--json` included.
- The licence is `Licence.proprietary` until you choose another, because which
  rights to give others is yours to say. `check` passes it, and `verify` and
  `publish` refuse it (`publish.licence_proprietary`).
- A name that isn't one, or that a package can't compile under, is
  `cli.package_arguments`. A folder that holds anything, or a file of that name,
  is refused as `jadpo new` refuses it, and if a write fails partway the command
  removes what it wrote.

The screen is one status line, then the command to run next:

```text
Created acme-couriers
    package    AcmeCouriers.v1, provider
    publisher  @acme
    licence    proprietary, publishing needs an open one
    jadpo      X.Y
    files      15 written

next: cd acme-couriers && jadpo package check  runs the publishing bar on it
```

With `--json`, `data` holds the `path`, the `root`, the `package`, its `kind`,
`publisher` and `licence`, the `jadpo` line and the `files` it wrote.

### `jadpo package record`

Confirms an operation against the provider's sandbox and saves the
answer as a recording, for tests ([Provenance and
confirmation](11-integrations.md#provenance-and-confirmation)).

`--input` gives the operation's input as JSON, written as a route's body
is. A missing or wrong one is `cli.package_arguments`.

1. It calls the sandbox once through the connection, never the live service and
   never with a stand-in credential (`recording.refused`).
2. It checks the answer against the operation's output type. An operation with no
   `output:` gets its output type from the answer first, with its guesses listed
   to check ([Recordings](11-integrations.md#recordings)).
3. It keeps the answer as `recordings/<resource>.<operation>.json`, in the app's
   own integration or a linked checkout, its plain values replaced by
   placeholders.
4. It writes when it was made, `recorded <resource>.<operation> <instant>`, in
   `recordings/recorded.jadpo_record`, which the package's facts read as its last
   contract run.

A refusal, no answer, or an answer that doesn't decode or yield a type keeps
nothing (`recording.failed`).

### `jadpo package conform`

`conform <package> <capability>` runs a capability's conformance suite
([Proving a package works](11-integrations.md#proving-a-package-works))
in a scratch app holding the package as installed. By default it uses the
package's recordings and a local fake, so nothing leaves your machine. `ai` runs six cases ([AI](21-ai.md)), `email` four,
`receiving` three, `search` four, `publishing` three, `documents` two and
`bot_check` four.

`--live` runs them against the provider's API through the app's
connection to the package, and is refused without it, its credential or
address, or `ai:` or `email:` through it (`conform.refused`). `receiving`,
`search`, `publishing` and `bot_check` have no live run. A case that fails is `conform.failed`.

### `jadpo package protocol`

`protocol <document>` is [the registry protocol](11-integrations.md#the-registry-protocol)'s
conformance test: it checks a registry application's OpenAPI document against
the protocol's table, so that application's CI needs only `jadpo`, at the
release it targets. The document is a file, such as `jadpo check`'s
`build/openapi/main.json`, an `https://` address, or a local `http://` one. It needs no project.

A document that conforms is one line:

```text
✓ Conforms to the registry protocol  build/openapi/main.json · 13 requests
```

Outside a terminal, as in CI, it is plain text:

```text
Conforms to the registry protocol: build/openapi/main.json, 13 requests
```

One that differs is `protocol.mismatch` with each difference under its request,
and exits 1; `--json` gives `document`, `conforms`, `requests` and
`mismatches`, each with its `operation` and `problem`. An unreadable document is
`protocol.unreadable`, not a difference.

### `jadpo package check`

Runs the publishing bar, the checks a package passes before it is
released, in a package's own repository or the folder given ([Developing
and publishing a package](11-integrations.md#developing-and-publishing-a-package)).

- The package is checked as the app's own integration, each problem shown
  at its place in the package.
- The examples in its descriptions run as tests (`publish.example_missing`,
  `publish.example_failed`).
- The new version's section of `CHANGELOG.md` is written, and needs your
  reason for the release (`publish.changelog_missing`).
- The version is worked out from the surface at the last `v<version>` tag,
  and a breaking change is refused (`publish.breaking_change`).
- `--previous <version>` compares with that tagged release instead, and
  `--previous none` checks a first release whatever the tags say. You need it when
  a tag names a release the registry never took, such as one its verifier refused:
  `check` stays offline, so it can't know. A version no tag the checkout grew from
  holds is `cli.package_arguments`.
- A `recipes` row compiles each recipe in the one domain of the package's
  `sample/` app (`publish.sample_missing` without one).
- A `publisher` row shows who `package.jadpo` names, and says `left out` when
  it names no one: a package only used by path or from git may, and only `verify`
  and `publish` refuse it.
- A `licence` row shows the licence and the lowest Jadpo version it declares. A
  `Licence.proprietary` package passes it, as a private package may, and the row
  says the registry refuses it; only `verify` and `publish` do.

- A `behaviour` row runs the last release's examples and tests against the
  new code. One that fails is a change the types don't show, refused within
  a major version unless the new version's section marks it a fix
  (`publish.behaviour_changed`).
- Each capability the package fills runs its conformance suite on its
  recordings, shown as a fact that refuses nothing (`conformance  email:
  conforms, 4 passed`; [Proving a package
  works](11-integrations.md#proving-a-package-works)); `--json` has
  `conformance`, `null` where nothing ran.

The bar is shown a row per item: passed, failed or not checked yet. When
the package compiles and its version is allowed, `surface.jadpo_record` is
written, to be compared with the previous tag's.

Above the bar, once the package compiles, come the release's
[facts](11-integrations.md#what-a-release-shows) and its [change
record](11-integrations.md#the-changelog), exactly as the registry will show
them. `--json` gives the same as `facts` and `change_record`, and what the
last release's examples and tests gave as `previous`:

```text
Facts
  kind      library, pure
  storable  OutwardCode, UkPostcode, WrittenPostcode
  failures  uk.tidy: InvalidPostcode

Changes since 2.0.0
  + added  type OutwardCode
```

When the package compiles and sends personal data, a section before the bar
says where: each host, then each operation with what it sends and its
category ([Where personal data goes](15-personal-data.md#where-personal-data-goes)),
then each field it labels `personal: none`
([What a package sends](15-personal-data.md#what-a-package-sends)).
`--json` gives the same as `personal_data`, `null` for a package with errors,
the `none` fields as its `not_personal`:

```text
Personal data sent
  to https://api.acme-pay.example
  to https://sandbox.acme-pay.example
  customers.create  CustomerRequest.notes  health, sensitive
  customers.create  CustomerRequest.plan   personal: none
```

A field an operation sends with no label fails the `compiles` row
([`package.personal_unlabelled`](../errors/package.personal_unlabelled.md)).

### `jadpo package publish`

Asks the registry to release the package in this repository from its tag. It
sends the repository, the tag and the publisher `package.jadpo` names, with no
sign-in. It holds the package to the bar here first, then shows what the
registry's verifier found. `--dry-run` runs the verifier and publishes nothing.

| Error | When |
|---|---|
| `publish.not_at_tag` | The tag isn't pushed, or the checkout isn't that commit, unchanged |
| `publish.repository_refused` | The repository can't be reached over HTTPS |
| `publish.publisher_missing` | The package's index names no publisher. Nothing is asked of the registry |
| `publish.publisher_mismatch` | The release isn't its publisher's to make ([Names and publishers](11-integrations.md#names-and-publishers)) |
| `publish.licence_proprietary` | The package's licence is `Licence.proprietary`. Nothing is asked of the registry |
| `publish.failed` | The verifier refused it |

A release that passes is pending: it ends `release pending: <package>
<version>, a releaser confirms it with a passkey on jadpo.dev`. It is listed
under "Ready to publish" on your account page there, and goes live once a
releaser publishes it with their passkey
([Releasing](11-integrations.md#releasing); [Publish a
package](../guides/23-publish-a-package.md)).

### `jadpo package preview`

Serves the package's registry page on this machine, read-only, until it is
stopped: `preview [<folder>]`. It runs the bar as `verify` does and writes
nothing ([Developing for the registry](11-integrations.md#developing-for-the-registry)).

### `jadpo package verify`

The registry's verifier, which you can run yourself ([The
verifier](11-integrations.md#the-verifier)). `verify <folder> --previous
<folder>` runs `check`'s bar on a package as it stands, against the release
in the second folder, and writes nothing. With no `--previous` it is a first
release.

The commit has to carry what its code gives: its `surface.jadpo_record` and
the new version's list in `CHANGELOG.md` are compared rather than written
(`publish.stale_files`).

`--json` writes everything a release shows: the bar's rows, the surface,
facts, change record, each public declaration's fingerprints, what the
previous release's examples and tests gave, `conformance`, and the Jadpo release it was
checked with and the one its `jadpo:` declares ([How they are worked
out](11-integrations.md#how-a-releases-facts-change-record-and-fingerprints-are-worked-out)).

Its first row, `files`, holds a commit to what a release may hold: only Jadpo
source and the package's text files, within the size limit
(`publish.file_not_allowed`, `publish.too_large`).

Its `publisher` row needs `package.jadpo` to name one
(`publish.publisher_missing`); `check`'s only says `left out`, since a package
used by path or from git may. `--publisher <handle>` says who the release is
for, and a package naming anyone else fails it (`publish.publisher_mismatch`).

Its `licence` row refuses `Licence.proprietary`, which the public registry
doesn't carry (`publish.licence_proprietary`); `check`'s passes it, since a
private package may be.

`--no-run` runs none of the package's code: the rows that need it say
`not run`, and everything worked out from its source is as it would be. It is
how the verifier gets a release's facts from a process the package's code
never ran in.

`--serve` is that verifier, answering the registry: `--listen` says where,
`127.0.0.1:8080` unless given, and `--registry` where previous releases'
archives come from. It needs `JADPO_VERIFIER_TOKEN` and a sandbox, and serves
only on Linux, from its container image (`cli.verifier_start_failed`; [The
verifier](11-integrations.md#the-verifier)).

Not built yet: `jadpo package conform` for a capability whose mapping isn't
read yet (`toolchain.not_built_yet`).

## Commands for services, calls, email and stored data
<!-- topic: commands-for-services-calls-email-and-stored-data -->

These commands change a feature flag while your app runs, show what your app
sent outside while you develop it, the provider calls and the email, and
reach the files it keeps.

| Command | Does |
|---|---|
| `jadpo flags` | Lists feature flags; `set`, `reset`, `remove` |
| `jadpo calls` | The development call log |
| `jadpo trace` | What one request did, or a failed test's kept trace |
| `jadpo path` | The way a request went, drawn from its path |
| `jadpo replay` | Runs a failing request a deployment recorded, on your machine |
| `jadpo console` | The developer console, in your browser |
| `jadpo traces` | The requests `jadpo dev` traced |
| `jadpo metrics` | The metrics of those requests, added up |
| `jadpo logs` | The events the app logged under `jadpo dev` |
| `jadpo email` | The dev inbox and the sending domain's records |
| `jadpo files` | Lists, reads and copies a store's files |
| `jadpo manifest send` | Gives the monitoring product each build's manifest |

### `jadpo flags`

Changes who gets which value of a feature flag while the app runs, and
removes a flag from the source
([Feature flags](16-built-in-services.md#feature-flags)). `flag` is a
synonym, and it takes `--json`.

**`jadpo flags`, or `list`,** is a table of each flag: everyone's value, how many
users are named (tenants, on a flag decided by tenant), its shares, the day it
last changed and its state. A footer and, for the first flag ready to remove, its
`remove` command follow. It succeeds whatever it lists. The states are:

| State | Means |
|---|---|
| `○ default` | Never changed |
| `● rolling out` | Callers get different values |
| `● true for everyone` | One value holds |
| `✓ ready to remove` | One value has held for seven days |

**`set <flag> [<value>]`** changes one part of the state and leaves the rest. A
`Bool` flag's value is `true` when an option is given without one. It shows what
the flag gave before and gives now, who made the change, and that every server has
it within ten seconds.

| Option | Changes |
|---|---|
| None | Everyone's value |
| `--users <id>,…` | The named users', or with `--tenants <id>,…` the named tenants' on a flag decided by tenant |
| `--percent <n>` | One share, of users or tenants. `0` removes the shares |
| `--split <value>=<n>,…` | A share for each value |

**`reset <flag>`** gives everyone the `default:` again. With `--users` or
`--tenants` it stops naming those users or tenants.

**`remove <flag> --keep <value>`** rewrites the source as if the flag had always
held that value, lists every change file by file, and checks the result, undoing it
when it doesn't check
([Flag rules: changing, listing, removing](16-built-in-services.md#flag-rules-changing-listing-removing)).

```text
$ jadpo flags set new_checkout --percent 10
✓ Set `new_checkout`
    was       false for everyone (the default)
    now       true for 10% of users; false (the default) for everyone else
    logged    sam · role app_owner
    applies   within 10 s, on every server
```

Each change writes a row of `jadpo_flag_changes` in the same statement,
with the operator's name and the database role. The database is `--url`'s, the
connection's setting's, or a running `jadpo dev`'s; there is no `--env` flag.

An unknown action, flag, value, user, tenant or share is `cli.flags_arguments`,
with the nearest. So is `--tenants` on a flag decided by user, or `--users` on one
decided by tenant. A database it can't read, or a flag that changed meanwhile, is
`flags.unavailable`.

### `jadpo calls`

Shows the provider calls `jadpo dev` made, faked or real. It takes
`--json`. `--connection`, `--operation` and `--request` filter it.

- `jadpo calls` is a table of the last 500 calls, oldest first, each with
  its id, operation, source (`generated`, `scripted`, `sandbox`,
  `recording`, `service`), how it ended, its time and its request, then a footer and
  one hint.
- `calls show <id>` prints one call in full, laid out: what was sent,
  never its headers, and what came back.
- `calls script <operation> <answer>` sets the next answer for an
  operation: one of its failures' codes, or `unavailable`, `lost`,
  `in_use` or `misconfigured`. It checks the operation and the answer
  against the project first. `calls script ai.<prompt> <condition>` sets
  the next answer of a prompt asked through a package that fills `ai`, as
  one of `ai.generate`'s five conditions ([AI](21-ai.md)).

An unknown action, call, operation or answer is `cli.calls_arguments`,
with the nearest ([Debugging](17-debugging-and-review.md)).

### `jadpo trace`

Shows one request's timeline from what `jadpo dev` keeps on your machine
([The request timeline in
`jadpo dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)):

- the route and the caller;
- each action, query and write, with its time, rows and SQL;
- each provider call, with what was sent and answered, and each step's state;
- the failure and where it was raised;
- the outcome, with the events emitted and the subscribers they ran;
- the path the request took and its key
  ([Path IDs](16-built-in-services.md#path-ids)), which `jadpo path dev` draws.

It takes any start of a request's id or of its trace's id, or the id of a failed
test's trace `jadpo test --keep-failed` kept (`t-7f3a9c1e`). An id nothing kept, or
the start of several requests' ids, is
[`cli.trace_arguments`](../errors/cli.trace_arguments.md). Statements and values are
cut to fit; `--full` gives them whole, and `--json` gives the timeline's document.

### `jadpo path`

Draws the way one request went from its path alone
([Path IDs](16-built-in-services.md#path-ids)). `jadpo path <build> <path>` takes
the two a request carries: `jadpo.build` and `jadpo.path` on its root span, `build`
and `path` on its failure's and fault's events. `dev` is the build `jadpo dev` runs.

It draws the route, each action and function entered, each choice with the line it
took, each loop's ways, the queries and writes on the way, and where each frame
returned or stopped, each with its line of source. It reads the path against the
build's manifest, as a monitoring product does
([the manifest protocol](16-built-in-services.md#the-manifest-protocol)). `--json`
gives the same as a tree.

A build this source doesn't make, or a number that isn't one of its paths, is
[`cli.path_arguments`](../errors/cli.path_arguments.md).

### `jadpo replay`

Runs on your machine a failing request a deployment recorded, and says
whether it gets the same results: the same status, code and path
([Replaying a production request](17-debugging-and-review.md#replaying-a-production-request)).
Nothing reaches production or a provider, and nothing is written in the project.

A deployment that sets `JADPO_RECORD_FAILING_REQUESTS=true` logs each failing
request as a `request.recorded` event, and every deployment logs a page's fault
as one ([A page's report](17-debugging-and-review.md#a-pages-report)).
`jadpo replay <file>` reads that event from a
file of the deployment's log, and `jadpo replay -` from standard input. `--request
<id>` names one of several by any start of its request id.

It runs the request as the route test `jadpo test new --from` would write. The
records it read are made in a throwaway database, its provider calls are answered by
fakes, its clock and random bytes are as recorded, and its personal data is given
generated values.

What a browser reported of a page is done again in Chrome instead
([Replaying what the browser saw](17-debugging-and-review.md#replaying-what-the-browser-saw)).

| Error | When |
|---|---|
| [`replay.differed`](../errors/replay.differed.md) | The results differ |
| [`replay.no_browser`](../errors/replay.no_browser.md) | A browser's report needs Chrome, and this machine has none |
| [`cli.replay_arguments`](../errors/cli.replay_arguments.md) | The log can't be read, holds no recording or doesn't hold the one named |
| [`test.database_unavailable`](../errors/test.database_unavailable.md) | The request needs a database and none can be had |

`--json` gives the `recorded` and `replayed` results, whether they are the `same`,
what `differs`, and what the replay gave the request.

### `jadpo console`

Opens the developer console `jadpo dev` is serving for this project in
`$BROWSER` or the system's browser, and prints its address
([The developer
console](17-debugging-and-review.md#the-developer-console-and-the-application-graph)).
`dashboard` is a synonym.

It only prints the address with `--no-open` or `--json`, in CI, or where there is
no terminal. With no `jadpo dev` running it is
[`console.not_running`](../errors/console.not_running.md).

### `jadpo traces`, `jadpo metrics` and `jadpo logs`

Read the traces, metrics and logs `jadpo dev` keeps on your machine, the
last 500 requests' worth in `build/dev/telemetry/`
([Traces, metrics and logs in development](17-debugging-and-review.md#traces-metrics-and-logs-in-development)).
Each takes `--json` and the same filters, which choose requests:
`--route`, `--action`, `--domain`, `--failure`, `--slower-than` and
`--request` and `--path`, a path's number or its key ([Path
IDs](16-built-in-services.md#path-ids)).
`--follow` keeps printing as new ones arrive.

- `jadpo traces` is a table of the requests, oldest first: each one's id,
  route, how it ended, its time, its spans and its trace's id.
- `jadpo metrics` adds up the metrics of the requests chosen, a line for
  each series, with how many values it has and what they come to.
- `jadpo logs` lists the events those requests logged, each with its
  time, level, request and fields; `--level` chooses the lowest level.

A filter it can't read is `cli.traces_arguments`, `cli.metrics_arguments` or
`cli.logs_arguments`.

### `jadpo manifest`

`jadpo manifest send [<deployable>]` gives the monitoring product your
telemetry goes to each deployable's manifest, or the one it names,
through [the manifest protocol](16-built-in-services.md#the-manifest-protocol).
Run it as you deploy, beside `jadpo build`. It checks the project as
`jadpo build` does and stops at its errors. It reads the endpoint and
credential as the deployed app does, from the environment and then
`.env.local`, so no other setting needs to be set where it runs:

```text
✓ Sent 2 build manifests to https://api.honeycomb.io
    api     b_9a1f03c6d2e4 · new
    worker  b_77c0e1d2a3b4 · already held
```

A product keeps the first manifest it is sent for a build, so sending
one again is safe and says `already held`. The endpoint is named by its origin, and
the credential never.

These are `manifest.send_failed`, which exits 1 so the deploy stops there: an app
with no `telemetry:` section, an endpoint no variable gives, a product that can't be
reached, or one that refuses a manifest. A deployable the app doesn't declare is
`cli.manifest_arguments`.

`jadpo manifest protocol <endpoint>` is the protocol's conformance test,
run by a monitoring product's CI against its own endpoint. It needs no
project. With `OTEL_EXPORTER_OTLP_HEADERS` set, it sends that credential
and checks that a request without it is refused. A product that conforms
is one line:

```text
✓ Conforms to the manifest protocol  https://collector.example · 8 checks
```

One that differs is `manifest.protocol_mismatch`, with each difference
under the request it is in.

### `jadpo email`

`jadpo dev` catches every email your app sends in a dev inbox, so nothing
reaches a real address ([Email](16-built-in-services.md#email)). It takes
`--json`.

- `jadpo email` is a table of the mail caught, oldest first, each with its
  id, email, address, subject and health. `--to` narrows it.
- `email show <id>` prints one with its text (`--html` for its HTML), its
  links numbered, its attachments, and each health problem with its fix.
- `email links <id>` numbers its links, and `email open <id> <link>` opens
  one in `$BROWSER` or the system's browser.
- `email clear` empties the inbox.
- `email check-domain [<domain>]` reads SPF, DKIM (`--selector`) and DMARC
  for the domain given, or for `email: { from: }`'s, and, when the email
  connection's mail package declares them, the provider's own records:
  its SPF include, DKIM selectors, return path and DMARC alignment.

An unknown action, mail or link is `cli.email_arguments`, with the
nearest. A browser that can't be started is `email.browser_failed`, with
the link to open yourself.

### `jadpo files`

Reaches a store of files, a connection with `Driver.disk` or `Driver.s3`
([Files](16-built-in-services.md#files)), in production or in
development. `file` is a synonym, and it takes `--json`.

- `jadpo files` is a table of the app's stores: each one's driver and
  where it keeps its files.
- `files ls <store>` is a table of the files the store keeps, each with
  its key, its size and its kind, `file` or `erasure log`, then a footer
  and one hint. An upload still waiting for its attach isn't listed.
- `files show <store> <key>` reads one file through and shows its size,
  the `FileType` its first bytes look like and its hash, the one a
  download's ETag is made from.
- `files get <store> <key> <path>` writes the file's bytes to a local file,
  and never over one that is there.
- `files put <store> <key> <path>` puts a local file's bytes back under a
  file's key, such as one whose bytes were lost. A file never changes, so a
  key that holds one is refused.
- `files copy <from> <to>` copies every file and the erasure log from one
  store into another, leaving each one already there of the same size, so
  running it again catches up with what the app kept since. A file over
  8 MB goes in pieces joined in the store, so the command holds no more
  than a piece in memory. A person's export waiting to be downloaded isn't
  copied, and they ask for it again.

A store is named by its connection and reached as the deployed app
reaches it: a disk store at its `path:`, and an S3 store with the settings
the environment gives, then `.env.local`. `--dev` reaches `jadpo dev`'s
copy under `.jadpo/files/<store>/` instead. `copy` also takes a disk
store's folder written in full, `/var/lib/acme/uploads`, which is how an
app moves off one server: change the connection to `Driver.s3`, copy the
old folder into it from the server, deploy, then copy again to catch up
with what was kept in between.

```text
$ jadpo files copy /var/lib/acme/uploads uploads
✓ Copied 312 files · 2.3 GB
    from  the folder /var/lib/acme/uploads
    to    uploads on S3, bucket acme-uploads at https://acme.r2.cloudflarestorage.com
```

A credential is never printed. An unknown action, store, key or local
file is `cli.files_arguments`, with the nearest, and a store that can't be
reached, read or written, or whose settings have no value here, is
`files.unavailable`.

## Commands for batches, deploys and search indexes
<!-- topic: commands-for-batches-deploys-and-search-indexes -->

These commands act on what a running app keeps in its database: its batch
runs, the runs a deploy would stop, and the index a search engine keeps
an entity's words in.

| Command | Does |
|---|---|
| `jadpo batches` | Lists batch runs; `show`, `cancel` |
| `jadpo runs unfinished --build <build id>` | Lists the multi-step runs a deploy would stop |
| `jadpo search reindex <Entity>` | Rebuilds an entity's index in its search engine |

### `jadpo batches`

Shows the app's batch runs, its file reads and writes and its
`batches.each` runs, and stops one
([Batches](12-jobs-and-events.md#batches)). `batch`
is a synonym, and it takes `--json`.

- `jadpo batches`, or `list`, is a table of the runs kept, those running
  first, then those that ended, newest first, 20 to a page (`--page`).
  Each row has the run's id, the action that started it and the helper
  (`batches.each`, `csv.read`, `json_lines.write`), its state, its
  progress against its estimated total, and how many problems it has.
  `--state` lists one state's: `running`, `finished`, `failed` or
  `cancelled`. A footer and one hint follow.
- `batches show <id>` shows one run: its progress, when it started and
  last moved or ended, when it should finish at the rate it has gone so
  far, why it failed, and its problems by row, column and rule, never a
  value, 20 to a page (`--page`).
- `batches cancel <id>` stops a running run after the batch in hand, as
  `batches.cancel` does, and logs it with the operator's name and
  database role, as `jadpo deliveries` does. A run that has ended, or
  was already asked to stop, is left as it is, and the command says so.

```text
$ jadpo batches
  id        batch                        state       progress          problems
  4fa2c09e  import_prices  csv.read      ● running   412 of about 900         3
  9b1e77d2  check_stock    batches.each  ✓ finished  21 of 21                 0

● 1 running  1 finished

→ jadpo batches show 4fa2c09e  lists its problems
```

An id is the last 8 hex digits the list shows, or more. Each run's
counts and state are what `batches.status` gives the app; the command
runs none of the app's code and reads nothing a run saved. The database
is `--url`'s, with `--store` when several stores keep runs, the
connection's setting's, or a running `jadpo dev`'s. An unknown action,
state, page or id is `cli.batches_arguments`, with the nearest, and a
database it can't reach or read is `batches.unavailable`.

### `jadpo runs unfinished`

Run it against production before a deploy. It lists the unfinished
multi-step runs and batches whose recorded path the new build changes, so
an operator knows what will stop as `diverged`
([Deploys](12-jobs-and-events.md#deploys)). It takes `--json`.

`--build` takes the new build's id, `b_` and twelve hex digits, as its
stamp carries it ([The build stamp](#the-build-stamp)) and the manifest lists it for
each deployable. It must be the id of a build the checkout makes; otherwise
`cli.runs_arguments` names the ones it does.

It lists:

- each record that will stop as diverged, because the build changes its action's
  steps;
- each record whose steps the build no longer keeps, so they are sent again;
- each running batch run whose call the build changes, which fails.

A footer and one hint follow. `--url` and `--store` work as for `jadpo deliveries`
(`runs.unavailable`).

### `jadpo search reindex`

Rebuilds the index a search engine keeps an entity's words in, from the
entity's records ([An engine instead of PostgreSQL](16-built-in-services.md#an-engine-instead-of-postgresql)):
after the index was emptied, on a new index, or when it fell out of step.
It takes `--json`.

- **What it sends** is each record's document, a page at a time in `id` order,
  through the connection the entity's `search:` names: the searched fields and the
  tenancy reference, never another field.
- **Records that change meanwhile** are read and sent again, and one that went, an
  erasure among them, is taken out. A record erased before is gone, so it is never
  sent.
- The engine's address and credential are the connection's settings, read
  as `jadpo dev` reads them, the environment over `.env.local`; the
  database is `--url`'s, the store's connection's setting's, or a running
  `jadpo dev`'s.
- It never empties the index first: the `search` capability has no
  operation to list or clear one, and the document of a record deleted
  was taken out by the delivery its deletion made. To start from nothing,
  empty or make the index with the engine's own tools first.

```text
$ jadpo search reindex Product
✓ Rebuilt the index of `Product`  1,204 records sent to `products_index`
```

Records that went while it ran are counted after the records sent, as gone since
and taken out. An entity the project doesn't declare, or doesn't search in an
engine, is `cli.search_arguments`, with the nearest.

It is `search.reindex_failed` when a setting the connection reads has no value, a
database can't be reached or read, or an engine refuses or can't be reached. It
stops at the first refusal, saying how many records were sent. Sending a record
again changes nothing, so you can run it again from the start.

### `jadpo analytics`

Shows what people did in the app and what it answered, from its
[analytics](16-built-in-services.md#analytics):

- how many times, and in how many visits, each step of each journey was reached;
- what each route refused, how often, and out of how many;
- the slowest routes, with their average and how many took over a second;
- the numbers that really changed.

It names the days, and says so when visits are an estimate or events were
missed. It only reads.

| Option | What it does |
|---|---|
| `--days 30` | Reads that many days, today the last. Without it, 7 |
| `--by release` | Splits every line by release, to hold one against the one before |
| `--by client` | Splits every line by kind of client |
| `--json` | Gives every line as data, for an agent |

`jadpo analytics visits` lists the five latest visits, with each thing they did
in order, and `--code card_declined` those that met that refusal. It can look
back only as far as the events are kept.

The database is the one its connection's setting names, a running `jadpo dev`'s,
or `--url`'s. One it can't read is `analytics.unavailable`.

### `jadpo experiments`

Starts and stops [trying a flag's versions on
visitors](16-built-in-services.md#trying-versions-on-visitors), and says which one
to keep. `experiment` is a synonym, and it takes `--json`.

**`jadpo experiments`, or `list`,** has each flag with `experiment:`. For one that
is running, a table gives each version's visits and how many met the goal, then
what to do:

| It says | Means |
|---|---|
| `checkout_layout isn't started` | The flag has no shares |
| `too early to say for checkout_layout` | It gives the day it is looked at next |
| `switch checkout_layout to single_column` | That version is likely enough to be better |
| `keep checkout_layout at classic` | No other version is |
| `too few visits to compare checkout_layout` | A version was seen by nobody |

`likely better` is how likely each version is to be better than the one everyone
had. It is there only once the experiment has ended.

**`start <flag>`** gives each version an even share. Starting one that is running
changes nothing. **`stop <flag> [<version>]`** takes the shares away and gives
everyone that version, or what they had before. Its numbers aren't shown after
that, so read them first.

`jadpo flags set <flag> --split` gives uneven shares. Changing the shares begins
the experiment again from the next day.

```text
$ jadpo experiments
  checkout_layout  visits  met the goal  share  likely better
  classic             280            56    20%              –
  single_column       280           112    40%           >99%

switch checkout_layout to single_column: counted from 2026-12-01 until 2026-12-15

next: jadpo experiments stop checkout_layout single_column  to give it to everyone
```

## Commands for services run beside the app
<!-- topic: commands-for-services-run-beside-the-app -->

These commands show and manage the containers the app's packages run
beside it, in `jadpo dev` and in a native deployable.

| Command | Does |
|---|---|
| `jadpo services` | The services the app runs; `start`, `stop`, `restart`, `logs`, `shell` |

### `jadpo services`

Shows and manages the containers the app's packages run beside it
([Running a service in a
container](11-integrations.md#running-a-service-in-a-container)). It asks
the running app, never the container engine: the project's running `jadpo
dev`, or with `--deployable <name>` that native deployable running on this
machine, which supervises its services itself. `service` is a synonym, and
each action takes `--json`.

- `jadpo services`, or `list`, is a table of each service: its connection,
  package, image, state (`● running`, `‖ stopped`, `○ starting` or
  `restarting`, `✗ failed`, and in `jadpo dev` `◆ waiting` for a person to
  accept its image, `▲ no engine` or `– faked`), health, CPU as a share of
  one core, memory, restarts and uptime, then each alert, a footer and one
  hint. An app whose packages run nothing says `No services`.
- `start <service>` starts one that is stopped, `stop <service>` stops one
  until it is started, its calls answering meanwhile as a provider that is
  down, and `restart <service>` starts one afresh, counting a restart.
- `logs <service>` prints what it wrote, a line each, `--since` a while
  ago (`30s`, `10m`, `2h`, `1d`) or a time in UTC
  (`2026-12-03T09:30:00Z`), and with `--follow` each line as it is written,
  until the service stops or ctrl-c; under `--json`, each line's `stream`,
  `at` and `line`, one envelope a line when following.
- `shell <service>` opens a shell inside one, in development only, through
  the engine's own command line, `docker exec -it` or `podman exec -it`,
  found on `PATH`. It takes no `--deployable` and no `--json`.

```text
$ jadpo services
  service  package     image                  state      health  cpu   memory  restarts   up
  pdfs     AcmePdf.v1  acme/pdf:1@sha256:4a…  ● running  –       0.4%  48.0 MB        0  2 h

✓ 1 service  1 running
→ jadpo services logs pdfs  shows what it wrote
```

With `--json`, `services` lists each one's `service`, `package`, `image`,
`state`, `health`, `cpu_percent`, `memory_bytes`, `restarts`, `uptime_s`,
`address` and `alert`; `start`, `stop` and `restart` give the one
`service`.

A deployable is asked through the Unix socket it listens on while it runs
services, in the folder `JADPO_SERVICES_SOCKETS` names, else
`jadpo-services` in the system's temporary folder, so run it on the
deployable's machine with the same variable. `jadpo dev`'s socket is in
the same folder. An action, service or option it doesn't take is
`cli.services_arguments`, naming the services there are; a running app
that can't be reached, or can't do what was asked, is
`services.unavailable`.

## Commands for Matter devices and Thread
<!-- topic: commands-for-matter-devices-and-thread -->

These commands make a Matter connection's fabric, pair, list and remove
its devices, read its command log, and show the Thread network
([Matter devices](11-integrations.md#matter-devices)).

| Command | Does |
|---|---|
| `jadpo matter fabric` | Makes a fabric's keys, `new`, gives it a new intermediate key, `rotate`, and shows it, `show` |
| `jadpo matter devices` | The fabric's devices; `show <device>` one of them, with its endpoints and clusters |
| `jadpo matter pair` | Pairs a device from its pairing code, asked at a hidden prompt |
| `jadpo matter remove <device>` | Takes a device off the fabric; `--forget` for one that can't be reached |
| `jadpo matter share <device>` | Opens a device's pairing window and prints a code, for another app |
| `jadpo matter read <device> <endpoint> <cluster>` | What a device holds of any of its clusters now, as the device sends it |
| `jadpo matter log` | The command log, newest first |
| `jadpo matter simulate <device type>` | Adds a simulated device to `jadpo dev`'s fabric |
| `jadpo thread` | The Thread radio and network; `dataset fetch <setting>` reads a border router's dataset |

### `jadpo matter`

Most actions ask the running app, never the devices themselves: the project's
running `jadpo dev`, or with `--deployable <name>` that native deployable running on
this machine. `fabric new` and `fabric rotate` work on your machine alone, with no
network. Each action takes `--json`.

The app listens on a socket in the folder `JADPO_MATTER_SOCKETS` names, else
`jadpo-matter` in the system's temporary folder. The folder must belong to the user
who runs the app and the command, with no one else able to change it, since whoever
answered could take a pairing code. Otherwise the app doesn't listen there and the
command sends nothing.

- `fabric new <setting> --root-key <file>` makes a fabric's keys and
  writes the setting to `.env.local`, or with `--stdout` to its output
  for a pipe, and the root key to `<file>`
  ([Making a fabric](11-integrations.md#making-a-fabric)). `--vendor-id`
  gives your company's vendor ID in place of the test one, in hex
  (`0x130D`) or decimal. With `--stdout` it writes the setting alone,
  never to a terminal and never with `--json`. A root key written inside
  the project's folder is made all the same, with an alert to move it out,
  so it is never committed.
- `fabric rotate <setting> --root-key <file>` gives the fabric a new
  intermediate key and Jadpo a new certificate, signed by the root key, and
  writes the setting again, or with `--stdout` to its output for a pipe
  ([A new intermediate key](11-integrations.md#a-new-intermediate-key)). It
  is refused, and the setting left as it was, when the file isn't that
  fabric's root key, or without `--stdout` when the environment sets the
  setting, since the app reads that value before `.env.local`'s.
- `fabric show` gives the fabric's id, vendor ID, the root certificate's
  SHA-256 fingerprint, the next node id and how many devices it holds,
  then whether the server asked holds the fabric or waits as a standby.
  It never prints a key. `jadpo dev` with no fabric set says so, with the
  command that makes one.
- `devices`, or `devices list`, is a table of each device, newest first:
  its short id, label, product, network, state (`● reachable`, `▲
  unreachable`, `✗ revoked`, `○ pairing` or `– removing`), endpoints and
  when it was paired, a device with test certificates marked `test` after its
  product. `devices show <device>` gives one device's record and when it
  last answered, whether it is
  [revoked](11-integrations.md#attestation), `no`, `unknown` or since when,
  then a table of its endpoints with their device types and
  clusters. An unreachable device that says it no longer holds the fabric,
  which nothing proves, is still listed: `devices show` says so, with the
  command that removes it if it was reset. A device is named
  by its id, the first eight characters of it, or its label when one
  device has it.
- `pair` asks for the pairing code at a hidden prompt, and refuses to run
  without a terminal, since a code in an argument stays in the shell's
  history. `--label` names the device. It prints each step as it finishes
  and ends with the device's id, or the step that failed, the
  `Matter.PairingRefusal` and what exactly was wrong, such as which check
  of its attestation failed.
- `remove <device>` asks the device to forget the fabric, then deletes its
  record. `--forget` deletes the record of one that can't be reached,
  after a prompt that says the device keeps your certificate until it is
  reset; `--yes` answers it, for a script.
- `share <device>` opens the device's pairing window for 15 minutes,
  `--window` from 3 to 15, and prints the pairing code and its QR code's
  text, the one time either is shown
  ([Sharing a device, and its access](11-integrations.md#sharing-a-device-and-its-access)).
  A simulated device can't be shared, nor can a revoked one.
- `read <device> <endpoint> <cluster>` asks the device for every attribute it
  has of a cluster, or for one named after them, and changes nothing. A cluster
  or attribute is given by its name, `occupancy_sensing`, or its number in
  Matter, `0x0406` or `1030`, so it reads one Jadpo doesn't know too, such as
  a maker's own. Each value is as the device sends it, a number in the
  specification's own unit. A battery device may be asleep, so it waits up to
  30 seconds. It can't read a simulated device or a revoked one.
- `log` lists the command log's entries, newest first, the last day's by
  default: `--since` a while ago or a time in UTC, `--device` one
  device's, `--by` one person's id, `--follow` each entry once it has
  ended, as one line that never changes. It gives at most the newest 1,000,
  and says `the newest of more` when there are others.
- `simulate <device type>` adds a simulated device of a `Matter.DeviceType`
  to `jadpo dev`'s fabric, with `--label`. It takes no `--deployable`.

```text
$ jadpo matter fabric show
  fabric    5A3C9E01D2F4B687
  vendor    0xFFF1, a test vendor ID
  root      9c41e07b2d5a8f36c0e1b74a2f9d6385e7b0c4a1d29f8e6b3c57a0d4f1e8b263
  next id   1798340400005
  devices   3

✓ fabric home  held · 3 devices
```

```text
$ jadpo matter devices
  device    label        product               network  state          endpoints  paired
  4c1e77a0  Desk lamp    Example Lighting A19  wifi     ● reachable            2  3 d
  9b20d3f1  Hall sensor  Example Sensors TH1   thread   ● reachable            1  12 d
  e7a5c044  Radiator     Example Heating TRV   thread   ▲ unreachable          1  40 d

▲ 3 devices  2 reachable · 1 unreachable

→ jadpo matter devices show e7a5c044  says when it last answered
```

```text
$ jadpo matter log --device 4c1e77a0
  sent      by             action                        endpoint  command                      outcome
  18:22:04  user 0b3e91c2  lighting.switch_lamp                 1  on_off.on                    ✓ done
  18:20:51  system         climate.heat_when_cold               1  on_off.off                   ✓ done
  18:02:13  user 0b3e91c2  lighting.dim_lamp                    1  level_control.move_to_level  ▲ unreachable

✓ 3 commands  Desk lamp · since 24 h ago
```

```text
$ jadpo matter read 9b20d3f1 1 occupancy_sensing
  attribute  name                    value
  0x0000     occupancy               1
  0x0001     occupancy_sensor_type   0
  0x0002     occupancy_sensor_types  1
  0x0003     hold_time               10
  0x0004     hold_time_limits        {"0":10,"1":300,"2":10}
  0xFFF8     generated_command_list  []
  0xFFF9     accepted_command_list   []
  0xFFFB     attribute_list          [0,1,2,3,4,65528,65529,65531,65532,65533]
  0xFFFC     feature_map             32
  0xFFFD     cluster_revision        5

✓ Hall sensor  endpoint 1 · occupancy_sensing 0x0406 · 10 attributes
```

With `--json`:

| Action | Gives |
|---|---|
| `read` | The `device`'s record, the `endpoint` and `cluster` by number, and `attributes`, each with its `id`, its `name`, `null` when it has none, and its `value`. A structure is an object by its fields' numbers, and bytes are in hexadecimal after `0x` |
| `share` | The `code`, `qr_code`, `window_minutes` and whether it `replaced` an earlier code |
| `devices` | Each device's record as `Matter.Device` gives it in JSON, with `reachable`, `last_report_at`, `disowned`, whether it says it no longer holds the fabric, `revocation`, `clear`, `unknown` or `revoked`, or `null` for one with no certificates, and `revoked_at` |
| `log` | Each entry's `id`, `sent_at`, `principal`, `action`, `request_id`, `device_id`, `endpoint`, `cluster`, `command`, `fields` and `outcome`, with `more` when there are older ones |

Its errors:

| Error | When |
|---|---|
| `cli.matter_arguments` | An action or option it doesn't take |
| `matter.unavailable` | A running app that can't be reached, has no Matter connection, is answering as many requests as it takes at once, or can't do what was asked |
| `matter.remove_unreachable` | Removing a device that can't be reached without `--forget` |

### `jadpo thread`

Asks the running app, as `jadpo matter` does, `jadpo dev` or with
`--deployable <name>` a native deployable on this machine, and shows its
Thread radio and the network it is on: the radio's serial device and
firmware, the network's name, channel and PAN id, Jadpo's role on it
(`child`, `router` or `leader`), and how many devices it reaches through
the radio and through border routers. A device on the radio's network that
is reached over IP just now counts as through a border router
([Both at once](11-integrations.md#both-at-once)).

```text
$ jadpo thread
  radio     /dev/serial/by-id/usb-Nordic_Semiconductor_nRF52840-if00
  firmware  OPENTHREAD/20261201; NRF52840
  network   jadpo-4f1e · channel 15 · PAN 0x4f1e
  role      router
  devices   6 reached · 4 through the radio · 2 through a border router

✓ thread up  router · 6 devices
```

Where Jadpo is the network's [border
router](11-integrations.md#jadpo-as-a-border-router), its role says so, and
the route it announces is shown, with the address range it gives your
network when it gives one, how many Thread devices it publishes there, and
what it passes on between the two:

```text
$ jadpo thread
  radio      /dev/serial/by-id/usb-Nordic_Semiconductor_nRF52840-if00
  firmware   OPENTHREAD/20261201; NRF52840
  network    jadpo-4f1e · channel 15 · PAN 0x4f1e
  role       leader · border router
  route      fded:1e33:f167:1::/64 · announced on eth0
  range      fd01:2345:6789:cdef::/64 · given to eth0
  published  2 devices on eth0
  passed     214 to devices · 198 from them
  refused    12 not Matter's
  nat64      fd12:3456:789a:64::/96 · 1 session
  devices    2 reached · 2 through the radio

✓ thread up  leader · 2 devices
```

What each line can say:

- **`route  by another border router`**: that one gives the Thread network its range,
  and Jadpo leaves the route to it.
- **`published  1 device on eth0 · 1 by another machine`**: something else on your
  network answers for one of them, as a hub does once the device registers there. A
  device shared with other apps counts once for each
  ([Which devices it publishes](11-integrations.md#which-devices-it-publishes)).
- **`passed`** counts the packets since the app started, and **`refused`** those that
  weren't passed on, by why. [What passes between the
  networks](11-integrations.md#what-passes-between-the-networks) says what they tell
  you about a device that is found and doesn't answer.
- **`nat64`** is where Thread devices reach the machines on your network that have no
  IPv6. It says `by another border router` where one does that.

When something doesn't work, `reason` and `next` say why, and the footer is one of:

| Footer | Means |
|---|---|
| `▲ border router waiting` | Jadpo should announce the route and can't. Its `role` is the plain one |
| `▲ devices not published` | Jadpo can publish none |
| `▲ nothing passed on` | Nothing can pass between the two networks |
| `▲ not every machine reached` | Some of the machines on your network can't be reached |

It never opens the radio itself, so it takes nothing from the app that has it. When
the radio isn't in use, `reason` and `next` say why and what to do, and the footer
says how it stands. Each exits 0, since the app runs on:

| Footer | Means |
|---|---|
| `radio opening`, then `thread joining` | The app is still finding out |
| `radio refused` | The app can't use this device |
| `radio lost` | It was in use, and the app is looking for it |
| `radio stopped` | The app has given it up until it is started again |

```text
$ jadpo thread
  radio     /dev/ttyACM0
  reason    Another program is using it.
  next      Stop that program, or give Jadpo a radio of its own
  devices   none on Thread yet

▲ radio refused  home · no devices
```

For an app without a radio it looks for the border routers on the network
over mDNS, for three seconds at most, and shows each with the name of its
Thread network, and how many Thread devices the app has:

```text
$ jadpo thread
  border router                network
  Example Border Router #1A2B  Example

✓ 1 border router  home has no radio · 3 devices
```

`--json` gives the same as data:

| Key | Holds |
|---|---|
| `connection` | The Matter connection |
| `radio` | `null`, or its `device`, `state`, `firmware`, `network`, `role`, `reason` and `next`, and the three below |
| `border_router`, in `radio` | `null` where Jadpo is to be none, or its `state` (`idle`, `looking`, `announcing`, `another` or `waiting`), `interface`, `route`, `range`, `reason` and `next` |
| `published`, in `radio` | The `devices` published, those `elsewhere`, `reason` and `next` |
| `passing`, in `radio` | Whether it is `open`, the packets `to_devices` and `from_devices`, those `refused` by why (`elsewhere`, `not_matter`, `here`, `too_many`, `broken`), the `nat64` range and its `sessions` or `nat64_elsewhere`, `reason` and `next` |
| `devices` | How many there are |
| `border_routers` | Those found, or why the search failed, `search_failed` |

Neither the screen nor `--json` shows a key, the dataset or which devices they are;
`jadpo matter devices` shows the devices. With no app running, and on a server that
waits as a standby, it is `matter.unavailable`.

**Joining a network you already have.** `dataset fetch <setting>` finds a
border router on the network, or the one `--border-router <name>` names,
asks for the one-time code its own app shows at a hidden prompt, reads
the network's dataset and writes the setting to `.env.local`, or with
`--stdout` to its output
([Through a border router on your network](11-integrations.md#through-a-border-router-on-your-network)).

```text
$ jadpo thread dataset fetch home_thread_dataset
jadpo thread dataset fetch · home_thread_dataset
✓ Found Example Border Router #1A2B
✓ One-time code  hidden
  setting   HOME_THREAD_DATASET in .env.local

✓ fetched  home_thread_dataset · Example Border Router #1A2B · in 2.1 s

→ jadpo config check  says it is set
```

`dataset fetch` asks no running app: it needs only the project and the network the
border router is on.

- **The code.** A border router can be found only while its app shows a code. You type
  the code at a terminal, never as an argument or piped in (`cli.thread_arguments`).
  Nine digits are checked by their last before they are sent, and a code is sent once.
- **What it writes.** Nothing, unless the whole dataset was read and passes the checks
  a pasted one does. `--stdout` writes only into a pipe. Neither the code nor anything
  of the dataset is shown, and `--json` gives the setting, its variable, the file and
  the border router's name.

| Error | When |
|---|---|
| `thread.border_router_unavailable` | No border router is showing a code, or several are and `--border-router` names none. It stops before it asks |
| `cli.config_generate_refused` | The setting already has a value. It is refused before the code is asked for |
| `thread.code_refused` | The border router refuses the code |
| `thread.fetch_failed` | Anything else went wrong once it was found |

## Commands for debugging, editors and help
<!-- topic: commands-for-debugging-editors-and-help -->

These commands say why something happened, connect your editor to Jadpo, and print
the docs offline.

| Command | Does |
|---|---|
| `jadpo why <id>` | Says why the language decided something for a request, an event, a delivery or a record, or why a schedule didn't run |
| `jadpo watch <kind> <name>` | Waits for a route, action, query, subscriber, schedule, provider operation, domain or file to run in `jadpo dev`, and shows each run with its values |
| `jadpo lsp` | Runs the language server for editors |
| `jadpo help [command]` | Help for one command; `--help` works everywhere |
| `jadpo help <rule>` | A rule's page, offline, by the id on an error's `rule:` line |
| `jadpo help <Type>` | A standard type's page, offline: what it is, its shape and an example. `--json` gives its shape as data |
| `jadpo help types` | Every standard type from A to Z |
| `jadpo help topic <id>` | A topic of the language pages, offline, by its ID, as `jadpo explain` names it |
| `jadpo completions <shell>` | Prints the Tab-completion script for zsh, bash or fish |
| `jadpo version` | Prints the version |
| `jadpo toolchain` | Lists, removes and pins the Jadpo releases kept for projects |

**`jadpo why`** explains one decision and ends with the `.jadpo` place that
made it
([`jadpo why`](17-debugging-and-review.md#jadpo-why-why-the-language-decided-something)).
It takes `--json`, and one of:

- a request's id (`req_…`), with `--query <name>` for where one query's read came
  from, or `--log <file>` (`-` for standard input) to read the request from a
  production log;
- an event's id (`evt_…`), or a delivery's;
- a record and a caller, `<Entity> <id> --as <user>`;
- a schedule's name ([Watching schedules](12-jobs-and-events.md#watching-schedules)).

An id nothing kept, or a name nothing declares, is `cli.why_arguments`, naming the
nearest.

**`jadpo lsp`** is what your editor runs ([Editor support](#editor-support)).

**`jadpo toolchain`** lists the releases kept for projects, `remove <version>` deletes
one, and `pin` and `unpin` write the release a project runs with into `jadpo.lock`.
Each takes `--json` ([Which jadpo runs](#which-jadpo-runs)).

**`jadpo help`** prints these offline, the same as on the site:

| Command | Prints |
|---|---|
| `jadpo help [command]` | One command, with examples, as `--help` does |
| `jadpo help <Type>` | A standard type's page: what it is, when to use it and what to use instead, its shape, an example, its JSON and its details. Any spelling finds it: `PersonName`, `personname` or `person_name` |
| `jadpo help types` | Every standard type from A to Z |
| `jadpo help topic <id>` | One topic of the language pages: its prose, its tables a row to a line, and each example that isn't hidden, under the file it is in |
| `jadpo help <rule>` | The page an error's `help:` link opens, by the id on its `rule:` line (`jadpo help import.unused`): the rule, its area, whether it is declinable and who decides, then the page, with what `jadpo check` printed for each example |

- **A topic's ID** is the one `jadpo explain` names, or one the topic had before it was
  renamed. `jadpo help <id>` works too when no command has that name; `topic` reads one
  that shares a command's name, such as `schedules`.
- **`--json`** gives the type's fields, which are required, and the page; the topic's
  `id`, `area`, `title` and Markdown; or the rule's facts and the page's Markdown.
- **`jadpo help --json`** gives the rule catalogue, every standard type's contract under
  `types`, every standard-library operation under `operations`, and the schemas of the
  manifest and of `jadpo test --json`.
- **An unknown one** is named with the nearest: `cli.help_arguments` for a topic, and
  `cli.unknown_command` for a word with a `.` that is no rule.

**`jadpo incident [file | -]`** explains a runtime event from a deployment's log
([Production incidents](17-debugging-and-review.md#production-incidents-after-the-code-has-changed)).
Give it a file, standard input (`pbpaste | jadpo incident -`, or a log stream piped
in), or, with no argument in a terminal, text pasted at a prompt.

It finds the Jadpo events inside the surrounding log text and groups them by request.
It names each one's line in the build that ran, rebuilt with the release that made it,
and where that code is now, and draws its path as `jadpo path` does. `--full` lists
every place and request.

**`jadpo watch <kind> <name>`** waits for one part of the code to run in
`jadpo dev` and shows each run: its inputs, its output or failure, what
ran inside it, each step's state, the events it emitted and its request
id, with values in full
([Watching code run](17-debugging-and-review.md#watching-code-run-jadpo-watch)).

| Option | Does |
|---|---|
| `--failed`, `--faulted` | Keeps the runs that failed or faulted |
| `--once`, `--count <n>`, `--timeout <duration>` | Ends it |
| `--full` | Shows each value whole, and what ran inside with its values and SQL |
| `--json` | Writes each match as one document on a line |

A kind or a name the project doesn't have is
[`cli.watch_arguments`](../errors/cli.watch_arguments.md), naming the
nearest, and a timeout before enough runs is
[`cli.watch_timed_out`](../errors/cli.watch_timed_out.md).

Not built yet: `jadpo incidents`, which [Debugging and
review](17-debugging-and-review.md) proposes.

## Formatting
<!-- topic: formatting -->

`jadpo fmt` lays out your code, so you never choose a style. Equivalent
code always looks the same, and a diff only ever shows real changes
([Project layout and modules](01-project-layout-and-modules.md)). The
editor formats on save, and `jadpo fmt --check` fails when a file differs
from what the formatter would write.

Here is what it writes for two types, however you typed them:

```jadpo check project=formatter-first
type Flags = Object {
    done: Bool
    pinned: Bool
}

type Count = Int {
    min: 0
}
```

### Layout

The formatter decides indentation, spacing and blank lines: one between
declarations, never two. It writes one member per line, as above. A short
list such as `pick: [Todo.id, Todo.title]` stays on one line.

### The order of sections

The sections inside a declaration go in one order:

- a failure's `kind`, `code`, `message`, `client`, `internal`;
- a route's `authentication`, `confirm`, `rate_limit`, `input`, `output`,
  `subscribe`, `sends`, `status`, `cache`, `deadline`, `run`, `opened`,
  `closed`;
- an entity's fields, then `identity`, `persistence`, `lifecycle`,
  `membership`, `policy`, `freshness`, `guard`, `person`.

Any other section keeps its written order after these. Fields are never
reordered, and a section's comments move with it.

The one exception is `config { }`: its fields are sorted by name, each
with its comments, so two workspaces that each add a setting rarely touch
the same lines ([Fields in name
order](10-configuration-and-time.md#fields-in-name-order)).

### Imports

Inside a project, `jadpo fmt` fixes each file's `use` lines before it lays the file
out ([Imports](01-project-layout-and-modules.md#imports)). It adds a missing import,
removes an unused one, moves a name imported from the wrong folder, and sorts the
lines. It needs to know every name in the project, so it waits until every file parses.
`jadpo fmt --check` fails on a file whose imports it would change.

### The order of declarations

Inside a project, `jadpo fmt` also writes each file's declarations in
definition-before-use order, below its opening comments and `use` lines
([Files and names](01-project-layout-and-modules.md#files-and-names)):

- each declaration comes before the first that uses it, so the primary
  declaration, the one the file is named after, comes last;
- ties are broken by kind, then by the order the primary first reaches
  them;
- declarations that use each other keep the order they were written in;
- each keeps the comments written above it and after it on its line.

Test files and loose files have no primary declaration and keep their
order. `jadpo fmt --check` fails on a file out of order.

### Promotion

Promotion is the one layout change that moves code between files. When a
second file uses a type or helper, `jadpo check` reports
`layout.promotion_required` with a one-step fix. You apply it with the
editor's quick fix or `jadpo fmt --layout`, never on save, so a move is
always a visible, separate change.

`jadpo fmt --layout` makes every move a type needs: out of its file with
its comments, into a file of its own below the `use` lines it needs. A
message moves with its wording, its record lines and its calls
([Where translations live](10-configuration-and-time.md#where-translations-live)),
and a file a move empties is removed. Then it fixes the imports the moves
touched. Moving a helper function into a
library changes its calls, so that stays a change you make by hand.

## Which jadpo runs
<!-- topic: which-jadpo-runs -->

A project is written for one release line of Jadpo, such as 0.1, and
while Jadpo is at 0.x a minor release may break an app. So the `jadpo`
that runs a command is the one the project names, whatever you have
installed. You don't do anything for that.

The `jadpo` you install (Homebrew, the npm package `@jadpo/jadpo`, or the
shell or PowerShell installer) can also start another release, as the `go` command
does. Before a command runs, it finds the project: the folder you run it from, walked up
to `app.jadpo`, or else the first argument that names a file or folder in a project. It
reads the line from `application { jadpo: "X.Y" }`
([The root](01-project-layout-and-modules.md#the-root)).

When the project is on the installed `jadpo`'s own line, or names no
line, the installed `jadpo` runs the command. Otherwise it runs the
release the project needs, in the same folder and with the same
arguments, and exits as that release does. It picks:

1. the release `jadpo.lock` pins, if there is one (see "Pin a release"
   below);
2. else the newest release of the line it already keeps;
3. else the newest release of the line published on GitHub, which it
   fetches once.

A project on the installed `jadpo`'s own line runs with that `jadpo`, so
a newer patch of the line is used once you install it, or pin it.

Outside a project there is no line to read, so `jadpo new`,
`jadpo --version`, `jadpo help` and every other command run with the
installed version. `jadpo review` does too, wherever it runs: it has the
pull request's base's release write the report. The VS Code extension runs `jadpo lsp` from the
project's folder, so it gets the project's release with no setting.

### Fetching a release

A release comes from `github.com/jadpo-dev/jadpo`'s releases, and is kept
in `jadpo/releases/<version>/` in your cache folder: `$XDG_CACHE_HOME`,
else `~/.cache`, else `%LOCALAPPDATA%` on Windows. Nothing is written
anywhere else, and two commands that need the same release at once fetch
it once.

Nothing in a download runs until it passes two checks. A download that fails
either is refused, and nothing is kept.

- **Its SHA-256** has to be the one the release publishes beside it.
- **Its GitHub artifact attestation** has to verify. That is a signed record, kept by
  GitHub and Sigstore's public log, saying this repository's `release.yml` built that
  archive at the release's tag.

`jadpo incident` fetches a release the same way when a production event's build was made
by another release, so it can rebuild that build
([Production incidents](17-debugging-and-review.md#production-incidents-after-the-code-has-changed)).
It fetches at most three a run, however many the log text names.

While it fetches, stderr shows a live line, `Fetching Jadpo 0.2.3 for
aarch64-apple-darwin`, with a bar once the archive's size is known, or
that line once where stderr doesn't animate. Then it says what it got,
and the command's own output follows:

```text
✓ Fetched Jadpo 0.2.3 (24.1 MB) and checked its SHA-256 and attestation in 2.3 s
```

Under `--json`, nothing is written but the command's own document.

### The releases kept

| Command | Does |
|---|---|
| `jadpo toolchain` (or `list`) | Lists the releases kept, newest first, with each one's size |
| `jadpo toolchain remove <version>` | Deletes a kept release |

Both take `--json`, and both always run with the `jadpo` you installed,
since they look after its cache. A release you remove is fetched again
the next time a project needs it.

### Pin a release

Pin the exact release a project runs with when its builds must be
reproducible:

| Command | Does |
|---|---|
| `jadpo toolchain pin` | Writes the release the project runs with into `jadpo.lock` |
| `jadpo toolchain unpin` | Takes the pin out again |

The pin is the lock's first line, `jadpo version 0.1.2`
([What is committed](18-records-and-manifest.md#what-is-committed-and-why)).
`pin` runs as the project's release, so that is the release it writes.
Commit the lock with the code. A pin on another line than `jadpo:` names
is out of date, `record.out_of_date`, until `jadpo toolchain pin` writes
it again.

### Run your own build on every project

People working on the compiler set `JADPO_TOOLCHAIN=local`, so the
`jadpo` they start runs every command itself, whatever line the project
names. A project on another line is then refused by `jadpo check`, with
the errors below.

### When the release can't be run

When `jadpo` can't run the release a project needs, because it is offline
with nothing kept, the line has no release yet, or a download fails its
checks, it stops. It never compiles the project itself. The error names
the release to install, says why it couldn't be fetched, and gives the
next step for that cause. It is `toolchain.version_newer` when the
project needs a later release than this one, and
`toolchain.version_older` when it needs an earlier one.

### What a release must keep, for older launchers

You need this only if you change how Jadpo is released. Every `jadpo` ever installed goes
on fetching the releases later projects name, by what it was built knowing. So these are a
contract with every installed `jadpo`, and changing any of them breaks all of them. A test
pins each (`crates/jadpo-cli/src/launcher.rs`, `contract`), so a change fails the gate
pointing here.

- **The line.** `application { jadpo: "X.Y" }` in `app.jadpo`, the
  `jadpo:` member of the `application` singleton with its value a string
  of two numbers, read on its own without the rest of the project
  (`jadpo_check::jadpo_version::declared`). Any `app.jadpo` a later
  release accepts must still put the line there in that form.
- **The pin.** A `jadpo version X.Y.Z` line in `jadpo.lock`, a release
  with no pre-release, read without the rest of the lock.
- **Where releases are.** GitHub Releases of `jadpo-dev/jadpo`, tagged
  `vX.Y.Z`, each archive at
  `https://github.com/jadpo-dev/jadpo/releases/download/vX.Y.Z/jadpo-cli-<target>.tar.gz`,
  `.zip` for `x86_64-pc-windows-msvc`, for each target `dist-workspace.toml`
  names; a target dropped from it can never run a later release.
- **The SHA-256 and the archive.** `<archive>.sha256` beside it, its first
  word the archive's SHA-256 in hex (`sha256sum`'s form); inside the
  archive, `jadpo` (`jadpo.exe` on Windows) at its top or in its one
  folder, `jadpo-cli-<target>/`. Nothing else in the archive is used.
- **The attestation.** A GitHub artifact attestation of the archive's
  digest on Sigstore's public-good instance, whose certificate GitHub
  Actions issued to
  `https://github.com/jadpo-dev/jadpo/.github/workflows/release.yml@refs/tags/vX.Y.Z`:
  the repository, the workflow's path and its run at the tag
  (release-please starts it with `--ref "$TAG"`). Renaming the
  repository or the workflow, or running it on a branch, makes every
  installed `jadpo` refuse the release.
- **Finding a line's newest release.** GitHub's API without signing in,
  `https://api.github.com/repos/jadpo-dev/jadpo/releases?per_page=100`,
  pages of 100 up to ten, reading each release's `tag_name`, `draft` and
  `prerelease`; and `/attestations/sha256:<digest>` for the attestation,
  its `attestations[].bundle`.
- **GitHub's limit** is 60 such requests an hour from one address. A fetch takes two or
  three, and a kept release none, so it is met only on a shared address such as CI's. The
  error then says so, and to run the command again in an hour; nothing is fetched or kept.
- **The handshake.** A release a `jadpo` starts gets
  `JADPO_TOOLCHAIN_LAUNCHED` set to its own version and runs the command
  itself when that is its version, so it never hands the command on
  again; `JADPO_TOOLCHAIN=local` runs everything with the `jadpo` started.
  The command line reaches the release whole, before any of it is read,
  so a command or flag a later release adds works through any launcher.
- **The cache.** `jadpo/releases/<X.Y.Z>/jadpo` in the user's cache
  folder, written whole by a rename under `.<X.Y.Z>.lock`; a folder there
  is a release that was checked.
- **The trusted root.** Each `jadpo` checks attestations against the Sigstore trusted root
  it was built with, without refreshing it. After Sigstore rotates a key that signs
  GitHub's attestations, older launchers refuse releases signed with the new key. The error
  says the attestation doesn't verify, and to run again, then to install the newest
  `jadpo`. Installing one built after the rotation is the fix, and its release notes say so.

## Editor support
<!-- topic: editor-support -->

Your editor gets the compiler's own view of your code through the language
server, `jadpo lsp`: errors while you type, hover, go to definition, find
references, rename, completion, formatting and quick fixes. It has no
parser of its own, so it never disagrees with `jadpo check`.

### The VS Code extension

The VS Code extension starts `jadpo lsp` for `.jadpo` files, so everything
the server gives works in VS Code. It formats `.jadpo` files on save by
default. It highlights keywords, declarations, types, strings, numbers and
quantities, comments, operators, route paths and `use` lines. Records
(`.jadpo_record` files and `jadpo.lock`) have their own language, with
their errors, outline, folding and file links from `jadpo lsp`
([Records in git and in your editor](18-records-and-manifest.md#records-in-git-and-in-your-editor)).

The `jadpo.server.path` setting names the binary: `jadpo` on your `PATH`
by default, where the installers put it. A language status item names the
`jadpo` running and its version. When none is found, or it didn't start,
the item and a notification say so, with the one step to take.

"Jadpo: Open Generated File" lists the readable files `jadpo check` wrote
in `build/`, grouped by folder, leaving out `build/rust/` and
`build/target/`. It opens the one you choose, and its refresh button runs
`jadpo check` again. The extension's README covers installing it, its
settings and its commands.

Each release packages the extension at the release's version and
publishes it to the VS Code Marketplace and Open VSX once the release's
installers are out.

### Errors and hover

`jadpo lsp` gives the errors `jadpo check` gives while you type. It keeps
one database of the project for its whole life, so an edit rechecks only
what it changes. Checking runs in the background: hover, completion and
going to a definition wait only for the part of it they use.

Hovering over a name shows:

- its declaration, written as Jadpo, and its `///` description;
- for anything you can call, the failures it can produce;
- for a failure, its code, kind and status;
- who calls or uses it;
- for a route, its full method and path ([HTTP](07-http.md));
- for a typed hole, `_`, the type that goes there and the values in scope
  that fit, closest first, each with its type ([Typed
  holes](02-values-and-types.md#typed-holes)).

Hovering over a query, where it is declared or called, shows its
generated SQL once the project has no errors: the statements `jadpo sql`
prints from the same plan, one block for the query and one for each
include ([Reads and writes](06-reads-and-writes.md)). The SQL is never
written into your source as a comment.

### Go to definition and find references

Go to definition works from every use of a name: in a body, a signature or
a `use` line ([Imports](01-project-layout-and-modules.md#imports)). From a
`translations.<domain>.<message>(...)` call it goes to the message's type
and to its wording in each language file ([Configuration and
time](10-configuration-and-time.md)).

Find references lists every name in the project that the checker resolves
to the same declaration, or to the same parameter or variable in its body.
A private name of the same spelling in another domain is never counted.

### Rename

Rename in the editor makes the edits [`jadpo rename`](#jadpo-rename) makes, so an entity
field renamed in the editor keeps its column and its rows
([Stable identity](18-records-and-manifest.md#stable-identity)). It works from the
declaration or any place its name is written, and the new name is the name's own part
(`importance` for `Todo.priority`).

- **It refuses what the command refuses,** with the command's own words. A parameter, a
  variable, a route or a test is refused before you type a name, and a name that can't be,
  or is in use, when you give it.
- **Errors stop it.** A file that doesn't parse does, and so does a rename whose result would
  have an error the project didn't have.
- **A moved file is renamed,** rather than deleted and created again, so a tab open on it
  follows it.

### Formatting and quick fixes

Formatting in the editor runs `jadpo fmt`'s own code on the text the
editor holds, saved or not. When every file parses it fixes the imports,
then lays the file out, as one edit of the whole document. A file that
doesn't parse gets no edit.

Every error whose next step carries edits is a quick fix, named after that
step. It makes the same edits `jadpo check --json` gives an agent. Promotion is one of
them, made as `jadpo fmt --layout` makes it: the move, every file's imports fixed, and each
file the move touched laid out if it was laid out before.

### Code actions

A code action is something the editor offers on a piece of code, which you
choose to apply. Each goes through the same code as a command, so the two
never behave differently.

- **"Make this a setting"**, on a constant's declaration or any read of
  it, works as `jadpo config move <constant>` does and refuses what it
  refuses. A move it can't make is offered as unavailable, with its
  reasons. Its edit replaces each changed file, creates `config.jadpo`
  when there is none, and deletes a file the move empties. It is offered,
  not a fix for an error, so `jadpo fmt --layout`, which makes only the
  moves errors ask for, never makes it ([Making a constant a
  setting](10-configuration-and-time.md#making-a-constant-a-setting)).
- **"Decline with a reason"**, a quick fix on a finding you can decline,
  writes `decline <rule>: ""` above the declaration the finding is on.
  `decline.no_reason` asks for the reason until you write it. **"Remove
  decline"**, on a `decline` line, removes the line. Both work as
  `jadpo declines clear` does ([Declining a judgement
  call](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).
- **"Swap for the standard ..."**, a quick fix on `type.standard_clash` and
  `type.standard_exists`, works as `jadpo fix <name> swap` does. Where the
  command stops, it is unavailable and shows the error it would add, and
  where the swap changes stored data it is unavailable too, since only
  the command writes the migration.
  Renaming instead needs a new name, so it is the editor's
  [rename](#rename) on the declaration's name ([A release that adds a
  standard type](19-standard-library.md#a-release-that-adds-a-standard-type)).

### Completion

The editor offers completion as you type. It comes from the same declarations and
data the compiler uses, so every type, unit and operation added to Jadpo is offered.

Where the position needs a value of a known type (an argument, a field, a
variable's declared type, a `return`), what fits comes first, and a unit or
a variant that can't go there isn't offered. What it offers:

- **Names in scope** in a body: locals and parameters, the file's
  constants and its domain's callables, types, libraries, the domains it
  may call into and the standard namespaces. A project name the file
  doesn't import yet comes with its `use` line, the edit `jadpo fmt`
  would make. Another domain's private name isn't offered.
- **Members after a value**: `note.` offers the fields the checker reads
  from its type.
- **Operations after a namespace**: `list.`, `text.`, `temporal.` and the
  rest offer each operation with its signature, the failures it can raise
  and its description, from its stub.
- **Variants after a type**: `Shade.` offers the enum's variants. A
  standard type's are shown with the name its data entry gives people
  (`Locale.en_gb` is "British English").
- **Units straight after a number**, narrowed to the type it goes into:
  after `2` where a `Duration` is required, `d`, `h`, `m`, `s` and `ms`;
  none where an `Int` is. The units come from the standard library's own
  table, so quantity types offer theirs once they have units.
- **Named arguments** of the standard-library call being written, those
  not given yet, the required ones first; and the fields not given yet of
  a record being built.
- **Type names**, the application's and the standard ones, wherever a type
  is written.
- **Rule ids after `decline`**: only the rules you can decline.
- **`config.`**: the settings. **`translations.<domain>.`**: the messages.
- **Keywords** where a declaration or a statement may start.

Choosing a call with required arguments inserts it as a snippet, with a
placeholder for each argument. For a standard-library operation the first
is in its place and the rest are named
(`temporal.resolve(${1:date}, at: ${2:at}, zone: ${3:zone})`). For the
application's own callables every one is in its place.

The server offers what the compiler knows and nothing else. Suggestions
written by a model come from your agent, never from `jadpo lsp`.

## Error messages
<!-- topic: error-messages (was every-error-has-the-same-shape) -->

Every error has one shape, in the terminal, in the editor and as JSON: what
is wrong, where, why, the recommended next step, who decides, the rule ID
and a help link. One mistake gives one error: the compiler doesn't report
the errors that follow from it. An error reads:

```text
error: `titel` isn't defined in this scope
 --> domains/planning/libraries/titles.jadpo:6:12
  |
6 |     return titel
  |            ^^^^^
  reason: Jadpo could not find this name. Did you mean `title`?
  next: Use `title` instead of `titel` (agent)
  rule: type.unknown_value
  help: https://jadpo.dev/docs/errors/type.unknown_value
```

| Line | Says |
|---|---|
| `error:` | What is wrong |
| `-->` and the code under it | Where |
| `reason:` | Why |
| `next:` | The recommended next step, and who decides |
| `rule:` | The rule's ID, which `jadpo help <rule>` takes |
| `help:` | The address of the error's own page, which has an example |

**Who decides.** `(agent)` means your coding agent can make the fix itself. `(human)` tells
it to stop and ask you which fix you want, because the choice is yours to make (who can see
data, what a setting holds). Before stopping, the agent backs out the part that waits on you,
so the project it leaves passes `jadpo check` and `jadpo test`.

A `(human)` step and an acceptance are the only decisions Jadpo names as yours. A product
detail a request leaves open is the agent's to choose, write down and carry on from. A
`notice:` on a check that passes
([what a first record holds](18-records-and-manifest.md#what-a-first-record-holds)) is not an
error: its `next:` is `(agent)`, meaning carry on and tell you.

There is no warning severity. Every finding is an error, and it stops
`check` and the build until it is answered: fixed or, for the few rules
that allow it, [declined](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason).

- Paths are relative to the project.
- The two impact lines appear only when they say something.
- An obvious repair carries its edit, so the editor and agents can apply
  it. The terminal shows an agent's edit under `fix`, after `next`, as the
  lines it changes, `-` as they were and `+` as they become, and `jadpo
  fix` applies them all ([`jadpo fix`](#jadpo-fix)).
- A next step of more than a line that the same rule gave an earlier
  error, word for word, reads ``As the first `rule` above``, as a repeated
  reason does; `--full` and `--json` give it whole.
- Tools read the same fields as JSON with `jadpo check --json`, which gives
  line and column as well as byte offsets, and uses one naming style for
  its keys. A `type.hole` adds `expected`, the type as code writes it, and
  `fits`, each value that fits with its `text`, `type` and `edit`
  ([Typed holes](02-values-and-types.md#typed-holes)).
- A reason that quotes another tool's lines, as `toolchain.build_failed`
  quotes cargo's, prints each as a line of its own under the reason, its
  indent kept and blank lines left out; JSON keeps them in the one
  string, each break a `\n`.

### When Jadpo itself fails

Sometimes the fault is Jadpo's. If `jadpo` panics, including while `jadpo dev` or
`jadpo test` runs your code, it says so first, so you don't hunt for a mistake in your own
code:

```text
✗ failed  This is a bug in Jadpo, not in your code
  ran       jadpo check
  version   jadpo 0.1.0 · aarch64-macos
  in        crates/jadpo-check/src/lib.rs:12

What to do next
  1. Read the crash file. It can quote your project.
     /Users/ada/.cache/jadpo/crashes/2026-10-30T14-02-31Z.txt
  2. Report it with this link, attaching the file.
     https://github.com/jadpo-dev/jadpo/issues/new?template=bug.yml&title=Internal%20error%20in%20jadpo%20check&version=0.1.0%20aarch64-macos
```

The crash file can quote your project, so read it before you attach it. Jadpo sends nothing
anywhere, and the screen names only the command word, never an argument or the panic message.

The file holds the version, the platform, the arguments (`jadpo config` keeps only its
subcommand), the panic message and a backtrace. Jadpo writes it under
`$XDG_CACHE_HOME/jadpo/crashes/`, or `~/.cache/jadpo/crashes/`, and keeps the newest 20.

A deployed app is different: the client sees only `500 internal_fault`, and
the log says more ([What it logs](#what-it-logs); [Failures](04-failures.md#a-bug-in-jadpo)).

## The `build/` folder
<!-- topic: the-build-folder -->

`build/` holds only generated files. It is never edited, never committed
and never read as input, and the same source always produces the same
bytes. Anything a person reviews and keeps lives outside it, such as the
record of the public API ([The public API
record](07-http.md#the-public-api-record)) or the identity registry
([Stable identity](18-records-and-manifest.md#stable-identity)).

```text
build/
  manifest.json               the application's manifest (Review and records)
  catalogue/
    libraries.md              every library function and constant: signature or type and value, description, callers or readers
    failures.md               every failure: code, kind, status, client fields
  report/
    database.md               every table, column and index, with the queries that read it
    queries.md                each statement's rows and index, each query call, queries per request
    permissions.md            who can do what to every entity and field, and the actions listed apart
  diagnostics/errors.json     the error catalogue: every error the last check found
  inventory/                  routes.json and callables.json
  audit/                      failures, entities, transactions, configuration and policy, as .json
  openapi/                    <api>.json, each API's OpenAPI document, and <api>.failures.<locale>.json beside it
  monitoring/
    prometheus.yaml           alerting rules for each threshold judged across requests, and each disk floor
    openslo.yaml              an OpenSLO objective for each percentile and server-failure limit
  compatibility/              public-failure-codes.json
  before/<commit>/            the before side's manifest and declines (jadpo approval only)
  review/                     approval.md, approval.json and the page approval.html (jadpo approval only)
  rust/                       a deployable's Rust and cargo's builds of it (jadpo build only)
  target/                     the runnable app (jadpo build only)
```

For a project, `jadpo check` writes `build/manifest.json`
([Records and manifest](18-records-and-manifest.md)) and the catalogues whether or not there
are errors, so what an agent looks up is never stale. A file is rewritten only when its bytes
change. Loose files, outside any project, write nothing.

Each catalogue and report is written as Markdown, which an agent can search, with a `.json`
twin for tools. The two reports, on the schema and on the queries, are written once the
project checks without errors, and removed while it has some:

- **The schema report** (`database.md`) lists each store's tables, each
  with its columns (type, whether it may be empty, and the field it
  holds) and its keys and indexes, each saying why it exists and which
  statements it serves. Jadpo's own tables are named in one line; their
  columns are in `database.json`.
- **The query report** (`queries.md`, specified with [Reads and
  writes](06-reads-and-writes.md)) lists, in order:
  - any statement no key or index serves, which reads every record of its table;
  - each statement a query sends, with the entity it reads, its store, the most rows it
    returns and the key or index it reads;
  - each place a query is called, with where it reads from;
  - the most queries one request or run of each route, action, schedule and subscriber sends;
  - for each cached query, what its entries are kept apart by, and the entities whose every
    change clears them ([What a change clears](05-data.md#what-a-change-clears)).
- **How the most queries are counted.** Each query, with one more for each include, and each
  `get` and `history`, along every branch and through every action it calls. No read sits in a
  loop, so a request never sends more. Writes aren't counted. It is where a threshold's
  `queries:` starts
  ([Setting and changing them](16-built-in-services.md#setting-and-changing-them)).

The folders beside them are JSON for tools, each made of the manifest's
own entries, and written whether or not there are errors:

- `diagnostics/errors.json`: every error the last check found, each as
  `jadpo check --json --full` gives it, so an agent reads them without
  running the check again.
- `inventory/`: `routes.json`, every API, route and generated route, and
  `callables.json`, every function, action, query, fixture, schedule and
  subscriber.
- `audit/`: `failures.json`, each failure with its fields and what
  raises it; `entities.json`, each entity with everything declared under
  it; `transactions.json`, each action's isolation level, writes, events
  and calls; `configuration.json`, each setting and connection with what
  uses it; and `policy.json`, who can sign in, tenancy, grants and the
  actions listed apart.
- `compatibility/public-failure-codes.json`: each failure a route can
  answer with, by code, with its status, message, client fields and the
  routes ([Failures](04-failures.md)). Jadpo's own codes, such as
  `invalid_input`, are the language's and aren't listed.

`jadpo check` also writes the monitoring rules to `build/monitoring/`
once the thresholds read cleanly
([Monitoring](16-built-in-services.md#monitoring)).

## Tools for agents
<!-- topic: tools-for-agents -->

Coding agents look things up through the compiler rather than by browsing
folders. Before an agent writes a helper, it reads what already exists;
before it changes something shared, it asks what the change reaches.

What an agent looks up, and when:

| Before | It reads |
|---|---|
| Working on an app that has code | [`jadpo explain`](#jadpo-explain), a digest of about 1,000 to 3,000 tokens for a mid-size app. It names a topic for each kind of construct the app uses, which `jadpo help topic <id>` prints offline |
| Writing a helper or a constant | The library catalogue (`build/catalogue/libraries.md`): every library function with its signature, `///` description and callers, and every library constant with its type, value, description and readers ([Logic](03-logic.md)) |
| Adding or mapping a failure | The failure catalogue (`build/catalogue/failures.md`): every failure with its code, kind, status and client fields |
| Changing data or a query | The schema and query reports (`build/report/`) |
| Reading one declaration | [`jadpo inspect`](#jadpo-inspect): the project map, or one declaration with its fields, signature and edges |
| Changing anything shared | [`jadpo impact <name>`](#jadpo-impact): the domains that call it, the entry points and the tests |

To change a name or a domain, it uses [`jadpo rename`](#jadpo-rename) or
[`jadpo domain`](#jadpo-domain), which keep stored data. A new or renamed domain needs a
person's acceptance.

- **The similar-helper check.** When a new helper looks like an existing one, `jadpo check`
  reports `library.similar_exists` and names it. Two constants of the same type holding the
  same value are `constant.similar_exists`
  ([Two constants holding one value](03-logic.md#two-constants-holding-one-value)). Make the
  fix, or write a `decline <rule>: "<reason>"` line above the declaration
  ([Declining a judgement call](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).
- **The Jadpo agent skill** tells an agent to read the primer, find the page for its task, run
  `jadpo check --json` and `jadpo test --json` after each connected change, and report a bug in
  Jadpo through you. It is:
  - in Claude Code and Codex, the plugin `jadpo` from the marketplace `jadpo-dev/jadpo`
    (`claude plugin install jadpo@jadpo` or `codex plugin add jadpo@jadpo`);
  - `skills/jadpo/SKILL.md` in the docs bundle;
  - `https://jadpo.dev/.well-known/agent-skills/jadpo/SKILL.md`, which
    `https://jadpo.dev/llms.txt` links.

  It also tells the agent to:
  - Read the catalogues before adding code, running `jadpo check` once first in a fresh
    workspace, since `build/` isn't committed. Run `jadpo impact <name>` before changing or
    removing anything shared or public, while the project still checks.
  - When agents work in parallel workspaces, merge `main` before pushing, run `jadpo check`
    (it builds nothing), fix any clash, then push. Private functions and types need only be
    unique within their domain, so two domains' helpers don't clash. A name another agent took
    in the same domain, or across the project, does.
  - Make a fixed value a setting in `config.jadpo` if a deployment could ever need a different
    one, otherwise a `constant`
    ([A constant or a setting](03-logic.md#a-constant-or-a-setting)). Never both, so a
    `default:` never names a constant. Move a constant that turns out to need a value per
    deployment with `jadpo config move <constant>`, not by hand.
- **Generated CI runs `jadpo check` first**, so a name clash or any other
  check error fails in seconds, before tests or a build
  ([Generated CI](#generated-ci)).

### Generated CI

`jadpo ci` runs everything a change must pass before it merges, in this
order, and stops at the first step that fails:

1. `jadpo check`, so a name clash, a missing acceptance or an out-of-date
   record fails in seconds;
2. `jadpo fmt --check`;
3. `jadpo test`, every test, on a disposable PostgreSQL started from the
   machine's tools or the server `JADPO_TEST_DATABASE_URL` names
   ([The test database](13-testing.md#the-test-database));
4. `jadpo build`, every deployable;
5. `jadpo package audit`, when the app has a package from the registry, so
   an advisory the app reaches stops the merge.

Each step runs with `CI` set, so nothing is written for you and
acceptances are judged against the base branch, as `jadpo check` judges
them there. With `--json`, `jadpo ci` prints one envelope holding each
step's result.

`jadpo ci init github` writes `.github/workflows/jadpo.yml`, and
`jadpo ci init gitlab` writes `.gitlab-ci.yml`. Each runs `jadpo ci` on
every push and pull request and holds no steps of its own, so a release of
Jadpo that adds a step needs no change to the file. What it does:

- installs `jadpo` with the shell installer of the release that wrote the
  file, whose launcher runs the release the project names ([Which jadpo
  runs](#which-jadpo-runs)), so moving the project to another release
  needs no change to the file;
- checks out the whole history, so the base commit is there to compare
  with;
- keeps Jadpo's cache folder between runs, so releases, the Rust toolchain
  and crates are fetched once;
- asks for read access to the repository and nothing else, pins each
  action it uses to a commit, and gives no secret to a pull request from a
  fork, since `jadpo ci` needs none;
- gives `jadpo test` its PostgreSQL: on GitHub the runner's own
  PostgreSQL, which `jadpo test` starts, and on GitLab a PostgreSQL
  service that lives as long as the job, named by
  `JADPO_TEST_DATABASE_URL`. GitLab's images are pinned by digest.

**The scheduled contract run.** On GitHub, an app whose contract run sends calls through a
connection also gets `.github/workflows/jadpo-contract.yml`
([Against the sandbox: the contract run](11-integrations.md#against-the-sandbox-the-contract-run)).
That is an app with a test that reaches a provider, a conformance suite, or an operation that
needs a case. The file:

- runs `jadpo test --kind contract` every Monday at 06:00 UTC, and when started by hand from
  the Actions tab. It never runs on a push or a pull request, so a provider's change shows as a
  failed run before it reaches your users;
- gives each setting the run reads for its connections, the credential and the address, from the
  repository secret of the same name, `COURIERS_API_KEY: ${{ secrets.COURIERS_API_KEY }}`, set on
  that one step. No value is ever written in the file;
- installs `jadpo`, keeps its cache and asks for read access as `jadpo.yml` does, and checks out
  only the commit it runs.

You add each secret in GitHub, under Settings → Secrets and variables →
Actions, with the sandbox's value. A secret you haven't added reaches the
run empty, which counts as unset: the setting's `default:` is used, and a
setting with no default refuses the run naming its variable
([`test.contract_refused`](../errors/test.contract_refused.md)), before
anything is sent. `jadpo ci init github` lists the secrets to add:

```text
$ jadpo ci init github
✓ Wrote .github/workflows/jadpo.yml and .github/workflows/jadpo-contract.yml
    runs      jadpo ci on every push and pull request
    contract  jadpo test --kind contract every Monday and by hand

Secrets to add under Settings → Secrets and variables → Actions
  COURIERS_API_KEY      couriers
  COURIERS_ENVIRONMENT  couriers  optional, has a default

→ git add .github/workflows  GitHub runs them from the next push
```

The settings come from the program, so a project with check errors shows
them and writes nothing. GitLab gets no scheduled file.

The files are yours once they are written: add a job that deploys beside them.

- **Running it again.** `jadpo ci init` writes each file that isn't there yet and leaves one that
  is as it is. So after the app gains an integration, it adds the contract file beside your
  `jadpo.yml`. A secret for a connection added after the file was written is a line you add to it.
  When every file is there it writes nothing, with `toolchain.ci_file_exists`.
- **Other hosts.** A host it doesn't write for is `cli.ci_arguments`. There, run `jadpo ci`.
- **`jadpo new`** writes GitHub's file too. `jadpo new --ci gitlab` writes GitLab's, and
  `--ci none` neither.

## Suggestions
<!-- topic: suggestions -->

`jadpo suggest` finds code that could use a standard type or a standard
operation, such as money held as a whole number of pence, or a loop that
adds up a list. It never edits: the edits stay with your agent, and, for
type clashes only, with `jadpo fix`. An agent runs it after writing code,
to catch hand-rolled money, durations, points and loops. It is also how
Jadpo learns which of its signals are right.

It formats first, as `jadpo fmt` does; a file with syntax errors stops it,
as it stops every command that writes source. Then it scans the program
graph: every type, field and entity, and every function, action and
constant body. Tests, fixtures and seeds are left out, since they follow
the code they test.

## Signals
<!-- topic: signals -->

A signal is a pattern `jadpo suggest` looks for. Signals are data on each
standard type's contract entry ([Standard
library](19-standard-library.md)), never code of their own, so a type
adds signals by adding data. Each kind of signal has one engine that reads
every entry.

| Signal | Data on the entry | Fires on | Example |
|---|---|---|---|
| `shape` | The fields `type.standard_exists` matches ([Standard library](19-standard-library.md)) | A type or entity holding all of a shape's fields among others of its own; exactly the shape is `type.standard_exists`, a `jadpo check` error | `latitude` and `longitude` in `Shop` → `Point` |
| `conversion` | Constants code multiplies or divides by, and the words of names a value of the type goes by; a quantity's factors between its units and its units' names and codes | A multiplication or division by one of the constants whose other side has a name with one of the words, unless it already is the type | `total_price * 100` → `Money` |
| `name` | The same words, and the built-in types a hinted name is built on | A field, parameter or type built on one of those types whose name has one of the words | `timeout_ms: Int` → `Duration` |
| `format` | Text that formats a value by hand: a currency symbol, a unit's symbol | A text literal holding it, joined with `+` to a value | `"£" + text.from(pence)` → `Money` |
| `validation` | Texts the type's validation accepts and texts it refuses | A regular expression, in `matches` or a `pattern:` rule, that accepts every one and refuses every one | `pattern: "[^@]+@[^@]+\\.[a-z]+"` → `Email` |
| `loop` | A table beside the operation table, since operations have no contract entry: the loop each operation replaces | A `for` loop whose only statement is that loop's | `total = total + item.price` → `list.sum` |
| `taught` | A snippet `jadpo suggest found` recorded, in this checkout | The same canonical form anywhere | as recorded |
| `published` | The registry's source fingerprints of the functions and actions its packages publish ([The registry protocol](11-integrations.md#the-registry-protocol)) | An app's own function or action whose source fingerprint is one of them: a copy, renamed or reformatted | `function read_postcode(…)` → `@acme/postcodes uk.parse` |
| `function` | The operation table: each standard operation's name, parameters and result | An app's own function whose name is an operation's, with or without its namespace, and whose parameters and result each fit the operation's | `function slug(title: Title) -> Title` → `text.slug` |

The entries with signals so far:

- `Money`: × or ÷ 100 and 1000, the minor units of two- and three-place
  currencies; `price`, `pence`, `cents`, `cost`; `£`, `$`, `€`, `¥`.
- Every quantity: its units.
- `Percentage`: `percent`, `percentage`, `pct`.
- `Duration`: 1000, 60, 3600, 86400; `ms`, `millis`, `seconds`,
  `minutes`, `hours`, `timeout`.
- `Instant`: 1000; `epoch`, `timestamp`, `unix`.
- `Point`: its shape.
- `Email`, `Url` and `Uuid`: their validation texts, and `email`, `url`,
  `uuid` as names on `Text`.
- The loops of `list.sum`, `list.min_by` and `list.max_by`.

`list.group_by`'s loop has no signal yet.

A snippet gives one finding:

- Where signals for two types fire on one snippet, the type whose words more of its names hold
  wins, then the first in the entries' order.
- Where a snippet holds a smaller one that fires the same way, only the smaller is reported.
- A type with `decline type.standard_exists` gives no `shape` finding.
- A type whose whole name is one of a type's units, such as `type Pence = Int {}`, gives no `name`
  finding: it is `type.unit_as_number`, a `jadpo check` error
  ([Units and money in plain numbers](02-values-and-types.md#units-and-money-in-plain-numbers)),
  declined or not.

## Functions that already exist
<!-- topic: functions-that-already-exist -->

Two signals read whole functions: a copy of one a package publishes, and
one the standard library already has. Each finding's snippet is the
declaration, shown as its first line; installed packages under `packages/`,
tests, fixtures and seeds are left out.

**`published`: a copy of a package's function.** A copy never gets the package's fixes or
advisories. So the finding suggests the package and the declaration, `@acme/postcodes uk.parse`,
and says the release.

Copies are found by a source fingerprint, worked out as a release's is
([How a release's facts, change record and fingerprints are worked out](11-integrations.md#how-a-releases-facts-change-record-and-fingerprints-are-worked-out)).
It leaves out the function's description, comments, visibility, `decline` lines and own name, and
names its parameters and variables by position. So a copy of `uk.parse` renamed `read_postcode`,
its variables renamed too and reformatted, has `uk.parse`'s fingerprint.

**What the registry learns.** `jadpo suggest` sends it the first five hex digits of each
fingerprint, each once, and never the fingerprints, names or source (`POST fingerprints/query`,
[The registry protocol](11-integrations.md#the-registry-protocol)). The registry answers every
published fingerprint starting with one of them, and the scan compares them itself.

- `JADPO_SUGGEST_REGISTRY` set to anything but `on` stops it asking, on a machine or in CI.
- `JADPO_REGISTRY` names a stand-in to ask, as for the package commands.
- A registry that can't be reached, or answers what can't be read, never stops the scan. Its other
  findings are listed, and its summary says `registry not reached`.
- A package of the app's own is never told about its own publisher's releases.

**`function`: one the standard library has.** A function fires when all of these hold:

- its own name is the operation's, with or without the operation's namespace (`slug` or
  `text_slug` for `text.slug`);
- every parameter the operation needs is there, and each fits the operation's in order: built on
  the type it takes, or the list, set or map it takes;
- its result fits the operation's.

A function named for an operation that takes something else, or with more in its name (`slug_of`),
is left alone.

**Ignoring one.** An ignore of a `published` finding lasts until the function's code changes. An
ignore of a `function` finding lasts until its name, its parameters' types or its result do.

## Snippets and their canonical form
<!-- topic: snippets-and-their-canonical-form -->

A finding is about a snippet: the smallest expression, or member of a
declaration, that holds the signal. Each snippet has two forms.

### Its canonical form

Signals, ignores and taught snippets match on the canonical form: the
graph fragment with its structure normalised and its names kept. So
`total_price * 100`, `100 * total_price`, and `var factor = 100` then
`total_price * factor` are one pattern. To get there:

- Operands of `+`, `*`, `==`, `!=`, `and` and `or` are sorted, and chains
  of one of them flattened, so grouping doesn't matter.
- `>` and `>=` become `<` and `<=` with the sides swapped.
- Numbers lose their spelling (`100`, `100.0`, `1_00`), and constants
  folded together are one.
- A named constant is its value, and a variable that is never reassigned
  is followed to its value.
- Exactly equivalent forms are one, so `x / 0.01` is `x * 100` and
  `x * 0.01` is `x / 100`.

A BLAKE3 hash of the canonical form, 16 hex digits, is its index, and the
canonical form itself confirms a match.

### Its text

The snippet's text is the source as `jadpo fmt` writes it, comments
removed. Its hash, 16 hex digits of BLAKE3 too, is what `jadpo suggest
share` sends. It never depends on the version of the code that makes the
canonical form, and only lines written the same way in many projects reach
HQ's threshold.

## The suggestions report
<!-- topic: suggestions-report (was the-report) -->

```text
$ jadpo suggest
Suggestions
  S1  domains/shop/libraries/pricing.jadpo:6  Money     conversion
      total_price * 100
  S2  domains/shop/entities/shop.jadpo:2      Point     shape
      latitude, longitude
  S3  domains/shop/types/delivery.jadpo:3     Duration  name
      timeout_ms: Int

What to do
  Review the rest of the code against `jadpo suggest --catalogue`.
  Before changing code for something it missed, run
  `jadpo suggest found <file>:<line> <Type or operation> "<why>"`.
  To keep one quiet, run `jadpo suggest ignore <number> "<why>"`.
  When done, run `jadpo suggest share`.

✓ 3 suggestions  3 files
```

Findings are numbered S1, S2… in file order, each with its place, what it
suggests, the signal and the snippet. A copy of a published function
suggests its package and declaration, and the routine gains a line:

```text
Suggestions
  S1  domains/shop/libraries/addresses.jadpo:7  @acme/postcodes uk.parse  published
      function read_postcode(typed: WrittenPostcode) fails InvalidPostcode -> U…

What to do
  Review the rest of the code against `jadpo suggest --catalogue`.
  Before changing code for something it missed, run
  `jadpo suggest found <file>:<line> <Type or operation> "<why>"`.
  To keep one quiet, run `jadpo suggest ignore <number> "<why>"`.
  To use a published one, run `jadpo package add <package>` and call it.

✓ 1 suggestion  1 file
```

When the registry can't be reached, the summary ends `registry not
reached` in the warning colour. A snippet goes beside its row when
every one fits in 80 columns. Otherwise every snippet goes on the line
under its row, cut with `…` only if it is longer than that line.

With no findings it says `✓ No suggestions`, and the instruction stays,
since reviewing the rest still applies. The last line, to run
`jadpo suggest share`, shows only while sharing is on and an HQ address is
configured ([Sharing with Jadpo HQ](#sharing-with-jadpo-hq)).

`--json` gives each finding's number, place, range, suggestion, signal,
package and version (`null` but for `published`), reason, text, canonical
form and both hashes, the instruction's lines, and `registry`: its `state`
(`answered`, `not_asked` when the app has no functions of its own, `off`
or `unreachable`) and, when off or unreachable, its `reason`.
`jadpo suggest --catalogue` lists every signal, generated from the entries
and the loop table, as text or `--json`.

**What counts as taken.** A finding that is gone at the next scan, and wasn't ignored meanwhile,
was taken. It becomes an `accepted` entry to share, and the summary counts them. The scan compares
with its last findings, kept in `.jadpo/suggest_last`, which is local and not committed. A scan the
registry didn't answer can't tell a copy from code that changed, so a `published` finding missing
from it isn't taken, and an ignore of one isn't dropped as stale.

## Ignoring a suggestion
<!-- topic: ignoring-a-suggestion -->

When a finding is wrong for your code, keep it quiet with a reason:

```text
$ jadpo suggest ignore S1 "Basis points, not money"
✓ Ignored S1, Money conversion
  snippet  total_price * 100
  place    domains/shop/libraries/pricing.jadpo:6
  reason   Basis points, not money
```

This writes the snippet's canonical hash, its signal and the reason to
`ignored_suggestions.jadpo_record` at the project root. The file is
committed, so the whole team shares the ignores ([The
root](01-project-layout-and-modules.md#the-root) lists it, in [the record
format](18-records-and-manifest.md#the-record-format)):

```text
// Generated by Jadpo from the suggestions this project ignores; update it with `jadpo suggest ignore`, never by hand.
record ignored_suggestions 2

ignore 3f9a1c0e2b7d4a51 conversion Money "Basis points, not money"
```

The snippet, and every variant with the same canonical form, stays quiet
until its code changes. Each scan drops an entry no snippet has any more.
Ignoring also adds an `ignored` entry (the text, both hashes, the signal
and the reason) to `.jadpo/suggest_pending`. It sends nothing.

## Teaching a miss
<!-- topic: teaching-a-miss -->

When the scan missed something, record it before you change the code:

```text
$ jadpo suggest found domains/shop/actions/pence_of.jadpo:5 Money "Pence held as Int"
✓ Recorded a missed Money at domains/shop/actions/pence_of.jadpo:5
  snippet  subtotal + delivery_pence
  reason   Pence held as Int

→ jadpo suggest  finds the same pattern elsewhere
```

`jadpo suggest found <file>:<line> <Type or operation> "<why>"` records the
snippet at that line, its text, both hashes, its canonical form, the
suggestion and the reason. It adds a `found` entry to
`.jadpo/suggest_pending`, so the text survives the fix.

It also teaches the canonical form as a signal of the project's own, in
`taught_suggestions.jadpo_record` at the project root. Like the ignores,
it is committed and shared by the team ([The
root](01-project-layout-and-modules.md#the-root) lists it, in [the record
format](18-records-and-manifest.md#the-record-format)). So the next scan,
in this checkout or a teammate's, finds the same pattern anywhere as a
`taught` finding.

```text
// Generated by Jadpo from the patterns this project taught `jadpo suggest`; update it with `jadpo suggest found`, never by hand.
record taught_suggestions 2

taught 8c1d0e5a4f3b2a19 Money "Pence held as Int" "(+ delivery subtotal)"
```

Each line holds the canonical form's hash, the suggestion, the reason and
the canonical form, which confirms a match. The snippet's text stays out
of the record. `.jadpo/suggest_signals` is only a cache of it: a pattern
found only in the cache moves into the record at the next scan.

The snippet at a line is the value of the first statement that starts
there (a `return`'s, a variable's, an assignment's), or the statement
itself when it has none, or else the field or parameter declared there. A
line with none of them is `cli.suggest_arguments`.

## What is kept, and where
<!-- topic: what-is-kept-and-where -->

Every entry to share goes to `.jadpo/suggest_pending` with its kind:
`found`, `accepted` or `ignored`. The kind lets HQ tell a signal that was
right from one that fired wrongly. `jadpo suggest share` sends them
([Sharing with Jadpo HQ](#sharing-with-jadpo-hq)).

Everything in `.jadpo/` is local, and the first command that writes there
adds `.jadpo/` to `.gitignore`. `.jadpo/suggest_last`,
`.jadpo/suggest_pending` and `.jadpo/suggest_signals` hold one JSON object
per line, since they hold source text. Only the committed records are in
Jadpo's readable format. Those are written at format 2, with the shared
header ([The record format](18-records-and-manifest.md#the-record-format)),
as shown above. Files at format 1 are still read, and
`jadpo records update` rewrites them.

| File | Committed | Holds |
|---|---|---|
| `ignored_suggestions.jadpo_record` | yes | The team's ignores: hash, signal, suggestion, reason |
| `taught_suggestions.jadpo_record` | yes | The team's taught patterns: hash, suggestion, reason, canonical form |
| `.jadpo/suggest_last` | no | The last scan's findings, so a vanished one counts as accepted |
| `.jadpo/suggest_pending` | no | The entries waiting for `share` |
| `.jadpo/suggest_wanted` | no | The exact payload `share --approve` sends, until it is approved or declined |
| `.jadpo/suggest_shared` | no | That this checkout has shared once, so the first-share line shows once |
| `.jadpo/suggest_signals` | no | A cache of the taught record |

## Sharing with Jadpo HQ
<!-- topic: sharing-with-jadpo-hq -->

Sharing is how Jadpo learns which signals are right: which findings people
take, which they ignore and why, and what the scan missed. Jadpo HQ is the
service that collects them.

**Sharing is on unless it is turned off, and nothing goes unless someone
runs `share`.** Only hashes go without a person's approval; a snippet's
text never does.

```text
$ jadpo suggest share
✓ Sent 3 hashes to Jadpo HQ
    kinds  1 accepted, 1 found, 1 ignored
    asked  nothing more
    token  new, in app.jadpo: commit it so every copy counts as one project

Sharing is on
  Only hashes went. To stop sharing, add `share: false` to `suggestions { }`.
```

### The project token

`app.jadpo` holds `suggestions { project_token: "…" }`: 32 random hex
digits tied to nothing, no repository, person or machine. It is committed,
so a team counts as one project, and HQ counts distinct projects without
knowing which they are.

Whenever it is missing, `share` writes it before sending, made from the
operating system's random generator. With nothing pending it writes none.
`share --new-token` replaces it and sends nothing. A fork shares its
parent's token until it does. Only 32 lower-case hex digits read as a
token: any other value is `type.suggestions_value_invalid`, so a
repository's name can't be used as one.

### Turning it off

`suggestions { share: false }` turns sharing off for the project.
`JADPO_SUGGEST_SHARE=off` in the environment turns it off for a whole
machine or organisation; any value but `on` or empty turns it off, so a
misspelling never sends. `share: false` counts in whichever file the
`suggestions { }` is in. Neither can turn sharing back on over the other.

Either way, every form of `share`, `--approve` and `--new-token` included,
stops at once. It sends nothing, writes nothing, keeps the pending
entries and says where sharing was turned off. The scan's report drops its
instruction to share. The scan, `ignore` and `found` still record entries.
A `suggestions { }` block with a problem stops `share` too.

### What `share` sends

`share` sends the token and, for every pending entry, its text hash, its kind (`found`,
`accepted` or `ignored`), its signal and its suggestion. Nothing else goes, not even Jadpo's
version. It does so at once, with no prompt: the agent runs it at the end of a suggest session, as
the report's instruction says. The signal and suggestion go because HQ reassesses a signal by how
often it is ignored.

HQ replies with the hashes whose text it wants: those seen from enough
distinct projects. The command writes the request's address and body to
`.jadpo/suggest_wanted`, shows exactly what `share --approve` would send,
and stops.

```text
$ jadpo suggest share
✓ Sent 3 hashes to Jadpo HQ
    kinds  1 accepted, 1 found, 1 ignored
    asked  1 snippet

What `jadpo suggest share --approve` sends
  POST https://hq.example.test/v1/suggestions/snippets
  {
    "snippets": [
      {
        "kind": "ignored",
        "reason": "Basis points, not money",
        "signal": "conversion",
        "suggestion": "Money",
        "text": "total_price * 100"
      }
    ]
  }

◆ decision  Jadpo HQ asks for 1 snippet of this project's code
  next      Ask the person whether to send it, showing them the payload above.
            Run `jadpo suggest share --approve` only after they say yes;
            otherwise run `jadpo suggest share --decline`. (human)
```

Here `(human)` means the choice is yours: whether a snippet of your code
leaves your machine.

### Approving or declining

A person approves, directly or through the agent asking them in its
conversation. Only then does `share --approve` send those bytes to that
address, whatever `JADPO_SUGGEST_HQ` says by then. It sends the snippets,
each with its kind, signal and suggestion and, for an ignored one, its
reason; a `found` entry's reason stays local. HQ recomputes their hashes.

`share --decline` drops them and sends nothing. The next `share` replaces
what waits, unsent.

```text
$ jadpo suggest share --approve
✓ Sent 1 snippet to Jadpo HQ

$ JADPO_SUGGEST_SHARE=off jadpo suggest share
✓ Sent nothing: sharing is turned off
    where  JADPO_SUGGEST_SHARE=off in the environment
```

`--json` gives the counts, the hashes HQ asked for, the payload, the
address it goes to, and an `approval` object an agent relays: the
question, the payload, the two commands, and the rule that `--approve` is
only valid after the person said yes. The command can't check that they
did, so asking is the agent's job, written into the decision's `next`.

### Unattended runs

An unattended run (`--unattended`, or `CI` set to anything) sends only
hashes and skips HQ's request for text. HQ asks the next project that
sends that hash, and the next `share` drops a request left waiting. An
unattended run can't `--approve` (`cli.suggest_arguments`), and `share`'s
flags given without `share` are refused rather than ignored.

### Afterwards

The pending file is wiped, whether HQ wanted anything or not; a send that
fails keeps it. The first time a checkout sends hashes, `share` says so in
one line, with how to turn sharing off. That first time is noted in
`.jadpo/suggest_shared`, so nothing is written outside the project.

### While HQ isn't running

No HQ address is configured by default, so a suggest session never ends
in a failure while HQ doesn't exist. `share` says
`Sharing isn't available yet: Jadpo HQ isn't running. Nothing was sent;
your entries are kept.`, sends nothing, keeps the entries and succeeds.
The scan's report leaves out its instruction to share, as it does when
sharing is off ([The protocol](#the-protocol)).

### The protocol

This is the contract the real HQ implements unchanged: HTTPS and JSON,
UTF-8, under a versioned path.

- **Address.** `JADPO_SUGGEST_HQ` in the environment. There is no default
  yet: the release that launches HQ sets the real address as the default. `http://` is accepted only for a loopback host
  (`localhost`, `127.0.0.1`, `[::1]`), which is how the tests reach the
  fake. Anything else must be `https://`, through OpenSSL, with the
  platform's certificate store and the host name checked. Only the
  `jadpo` tool links OpenSSL; no deployable does.
- **Headers.** `Content-Type: application/json`, `Accept:
  application/json`, `User-Agent: jadpo`, without a version, and
  `Connection: close`: the client is a small HTTP/1.1 one of `jadpo`'s
  own. The token in the body is the only identifier the client sends. The
  client logs nothing about a request: no repository name, user, machine
  or address.
- **`POST /v1/suggestions/hashes`** sends at most 500 entries; `share`
  sends more in several requests.

  ```json
  {
    "token": "5f0c2a9e7b1d4c38a6e2f9b0d7c4a1e3",
    "entries": [
      { "hash": "8c1d0e5a4f3b2a19", "kind": "ignored", "signal": "conversion", "suggestion": "Money" }
    ]
  }
  ```

  `hash` is the text hash (16 hex digits of BLAKE3 of the snippet's text
  after `jadpo fmt`, comments removed). `kind` is `found`, `accepted` or
  `ignored`. `signal` is a signal's word (`taught` for a `found` entry).
  `suggestion` is a standard type or operation. HQ answers `200` with the
  entries whose text it wants, each a hash and kind it was sent, so an
  ignored entry's reason can be asked for without the accepted ones'
  texts. It names at most 20, so an approval stays readable:

  ```json
  { "wanted": [ { "hash": "8c1d0e5a4f3b2a19", "kind": "ignored" } ] }
  ```

  For each hash, kind, signal and suggestion, HQ counts the distinct
  tokens it has seen it from, so sending the same entry twice changes
  nothing and a retry is safe. It wants a hash's text once that count
  reaches its threshold and it doesn't hold the text yet; for an ignored
  entry, until it holds a few reasons. A hash below the threshold is never
  asked for.
- **`POST /v1/suggestions/snippets`**, only after approval, carries no
  token: a snippet is never tied to a project.

  ```json
  { "snippets": [ { "kind": "ignored", "reason": "Basis points, not money", "signal": "conversion", "suggestion": "Money", "text": "total_price * 100" } ] }
  ```

  `text` is the snippet's text without comments, whose hash is the one HQ
  asked for. `reason` is sent only for an ignored snippet. HQ recomputes
  each hash, keeps the snippets it asked for and refuses the rest,
  answering `200` with `{ "received": 1, "refused": 0 }`.
- **Errors.** Any other status has the body
  `{ "error": { "code": "…", "message": "…" } }`: `400 invalid_request`
  (with the field), `413 too_large` (a body over 1 MiB), `410
  version_retired` (this Jadpo is too old to share; update it), `429
  rate_limited` with `Retry-After` in seconds, and `500`, `502`, `503` or
  `504` for HQ's own trouble.
- **Timeouts and retries.** 5 seconds to connect and 15 for each answer.
  - A failed connection, a timeout, `429`, and `500`, `502`, `503` and `504` are tried again up to
    three times: after half a second, 1 and 2 seconds, or after `Retry-After` when HQ gives one.
    Nothing else is retried.
  - A `Retry-After` over 60 seconds ends the attempt.
  - When the last try fails, `share` fails with `suggest.share_failed`, sends nothing more and keeps
    the pending entries for the next run.
- **What HQ keeps.** For each hash, the set of tokens it came from and its
  kinds, signals and suggestions; and the texts and reasons it asked for,
  without a token. Nothing else: addresses are used only to rate-limit, in
  memory, and never written down.

### HQ's agent

HQ is planned to run an agent over what is shared. It turns shared patterns into signal data for
the next release: new constants, words and validation texts on a type's entry, the tests each new
signal is generated with, and the release notes saying what changed.

It narrows or removes a signal that is ignored often across distinct projects, tested against the
accepted snippets so it keeps catching what it got right. Where a pattern points at something the
language lacks, it proposes a language feature for a person to decide on, and never builds one.

Not built yet: Jadpo HQ itself, which comes later.
Sharing is built against a local fake of HQ that speaks the protocol
above. `jadpo new` writes the project token; for a project without one,
`share` writes it.

## Review and sign-off
<!-- topic: review-and-sign-off -->

Some changes need a person to accept them before they ship: a change that
can break an API client ([Breaking changes](07-http.md#breaking-changes)),
dropping something from the database ([Entities, stores and migrations](05-data.md)), a weaker policy
([Policy](09-policy.md)), and a new or renamed domain ([Project layout and
modules](01-project-layout-and-modules.md)). They all use one form of
acceptance, a file a person writes saying they accept the change
([Acceptances](18-records-and-manifest.md#acceptances)).

`jadpo check` fails until each such change has its acceptance. Review happens where it already
does, on your git host:

- Acceptances are files in one folder that your git host protects, with GitHub's code owners and
  branch protection or the equivalent.
- CI runs `jadpo check`, which fails without them. It checks out the whole history, so the base
  commit is there to compare with.
- `jadpo new` writes a `CODEOWNERS` listing `acceptances/`, `api/`, `access.jadpo_record` and
  `network.jadpo_record`, for the project to put its owners after.

Jadpo has no signing or user accounts of its own.

[`jadpo approval --before <ref>`](#jadpo-approval) writes the report a
reviewer reads: what changed in routes, policy, failures and data, with
each decision that needs a person first. It records nothing: the
acceptance and the owner's approval of the pull request stay the decision.

## What the running app logs
<!-- topic: what-the-running-app-logs (was errors-only-the-running-app-or-a-build-raises) -->

A running app never reports a compiler error. When something goes wrong while
it runs, it writes a line to its log, and these three are the ones to watch
for:

- `runtime.unhandled_fault`: a defect or fault reached the boundary, and
  the client gets `internal_fault`;
- `runtime.outcome_unknown`: a change may or may not have been saved;
- `runtime.startup_failed`: the app couldn't start, with every problem that
  stopped it.

They are events in the log, not errors with a page of their own. Every error
that `jadpo check`, `jadpo build` and the other commands report has its page,
`https://jadpo.dev/docs/errors/<rule>`, which its `help:` line gives.
[Logging](04-failures.md#logging) says what a failure logs, and [A native
deployable](#a-native-deployable) what the program logs as it starts.

`jadpo check` reports what a deployable's target can't run
([`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)),
and a protected route in an app with no sign-in set up
([Sign-in and identity](08-identity.md)), so a project that passes `check`
builds. What only `jadpo build` meets is the machine it builds on: a Rust
toolchain it can't fetch (`toolchain.fetch_failed`), or a compile that fails
(`toolchain.build_failed`).

## A native deployable
<!-- topic: a-native-deployable -->

A deployable is one program your app is built into. An app that declares
no `deployables:` has exactly one, `app`: a native server binary that
serves every API and runs all the background work. An app that declares
them is built as [Declared deployables](#declared-deployables) says.

```text
$ jadpo build
  binary    build/target/app/app
  build     b_e20fc10f5474
  commit    8d113e6
  settings  DATABASE_URL

✓ built  app · native in 49.1 s
→ jadpo migrate apply  it starts only once its database has every migration
```

`jadpo build` and `jadpo build app` build it. Any other name is
`cli.build_arguments`.

### What `jadpo build` writes

It checks as `jadpo check` does, writing the same files in `build/`. At
the first error it stops with the same screen, ending `✗ build stopped`.

Otherwise it writes:

- **the binary,** `build/target/app/app`;
- **each API's OpenAPI document** and `<api>.failures.<locale>.json`, in
  `build/target/app/openapi/`;
- **the Rust it is compiled from,** in `build/rust/app/`: the program's crate,
  `jadpo-program-app`, with the toolchain this Jadpo pins in `rust-toolchain.toml` and the runtime
  crates' `Cargo.lock`.

It compiles in release, offline and `--locked`, for speed: fat link-time optimisation in one
codegen unit at `opt-level = 3`, its symbols kept. The paths it was built from are remapped and
`SOURCE_DATE_EPOCH` is fixed: the variable's value when it is set, else the commit's time. The
runtime's `testing` feature is left out.

A deployable whose connections run services gets `compose.yaml` beside
its binary too: each service as the deployable starts it, and the egress
gateway when one is granted hosts, for an operator
who runs containers with Compose ([How a native deployable runs its
services](11-integrations.md#how-a-native-deployable-runs-its-services)).
The screen's `services` line names them and `compose` gives the file;
`--json` gives each deployable's `compose`, the file or null, and
`services`, each one's `service` and `image`.

One that is a Thread network's border router needs two of Linux's permissions and a device, which
its service manager gives it
([Jadpo as a border router](11-integrations.md#jadpo-as-a-border-router)). The screen's `needs` line
lists them (`CAP_NET_ADMIN, CAP_NET_RAW, /dev/net/tun`), and `--json` gives each deployable's
`needs`, its `capabilities` and `devices`. On another system than Linux the build stops before it
compiles anything (`deployable.target_unsupported`).

cargo failing to compile it is `toolchain.build_failed`, since the Rust
Jadpo writes always compiles; crates it can't fetch first are
`toolchain.fetch_failed`. A file it can't write is `toolchain.artifact_write_failed`.

### What it compiles with

You don't install Rust: everything a build needs comes with `jadpo` or is fetched by it, apart
from two things on your machine.

- **A C compiler,** which links the binary and compiles AWS-LC, the cryptography its TLS uses.
- **CMake, a C++ compiler and libclang,** only when a Matter connection names a Thread radio of its
  own, since it compiles OpenThread too. Without them the build stops, naming them
  (`toolchain.build_failed`).

What Jadpo brings:

- **The runtime crates' source** is carried in the `jadpo` binary, with
  their `Cargo.lock` and the toolchain file.
- **The Rust toolchain** that file pins (`rustc`, `cargo` and the
  standard library for your machine, and wasm32's once a Worker is built)
  is fetched from Rust's download server the first time a build needs it,
  into `jadpo/toolchains/<version>-<host>/` of your cache folder. Each
  archive is checked against the SHA-256 the release's manifest gives, and
  the manifest against the digest this Jadpo pins.
  `JADPO_RUST_DIST_SERVER` names a mirror, whose manifest is checked
  against the `.sha256` beside it.
- **The crates the lock names** come from crates.io, or whatever cargo's
  own configuration puts in its place. cargo fetches them only when its
  cache can't build offline, into `CARGO_HOME` when that is set, else the
  cache folder's `jadpo/cargo/`, each checked against the lock's
  checksum.

Each fetch says what it is fetching (`Fetching Rust 1.99.0 for aarch64-apple-darwin`, `Fetching the
runtime's crates`), and under `--json` nothing. The screen's `fetched` line, and `--json`'s
`fetched`, say what came (`Rust 1.99.0 (146.9 MB) and 292 crates`). A toolchain or crates that can't
be fetched are `toolchain.fetch_failed`, with cargo's own lines.

With `CARGO` naming a cargo, that cargo builds instead and nothing is fetched.

### The build stamp

Every build carries a stamp saying what it is ([Records and
manifest](18-records-and-manifest.md)):

- the build id: `b_` and the first twelve hex digits of a SHA-256 over the
  deployable's program (what it is compiled from: its Rust and its plan,
  its name and its stores' migrations), the compiler's version, the target
  and `jadpo.lock`;
- the commit `git` says the project is at, and whether its tree holds
  changes the commit doesn't (`build/` and `.jadpo/` aside); a project git
  doesn't track has no commit and counts as changed;
- the compiler, the deployable and the target.

The binary holds the stamp as a constant. The runtime plan it holds
records the build id where `jadpo dev` records the graph's digest
([Several changing calls through a package](11-integrations.md#several-changing-calls-through-a-package)).

### Starting

The binary starts in this order:

1. **Settings.** It reads only the variables its settings name, and refuses to start when one is
   missing or invalid. It names each setting and its variable, never the value
   ([Configuration and time](10-configuration-and-time.md)).
2. **Connections.** It builds each connection's driver. One it can't build is listed as it starts,
   and answered `misconfigured` when used. A store of files on the server's own disk is kept at its
   `path:`, which it makes, readable by the app's user only, when it is missing. One with no
   `path:`, or whose folder other users can write to, isn't built
   ([The disk driver](16-built-in-services.md#the-disk-driver)). A database whose connection names no
   `url:` stops the start.
3. **Migrations.** Each database is compared with the migrations the build holds. One not applied,
   or one that changed since, stops the start ([Migrations](05-data.md#migrations)). So does a later
   one the build doesn't have, unless it only added what an older build can leave alone
   ([Going back to the build before](05-data.md#going-back-to-the-build-before)). A database it
   can't reach yet is waited for, trying again after 1 second and doubling to 10.
4. **Erasures.** It replays the erasure log, so a restored backup is erased before it serves
   anything ([What erasure doesn't rewrite](15-personal-data.md#what-erasure-doesnt-rewrite)),
   waiting the same way for a store that can't be reached. One it can't finish stops the start. So
   does a sealed field holding a value sealed with a key it wasn't given, the problem
   `field_key_missing` naming the field
   ([What a restore needs](15-personal-data.md#what-a-restore-needs)).
5. **Matter and Thread.** It reads a Matter connection's settings. A Thread network's border router
   checks its permissions and brings up its network interface, stopping when it can't, each thing it
   lacks named with its fix
   ([Jadpo as a border router](11-integrations.md#jadpo-as-a-border-router)).
6. **Services.** It starts the services its connections run, through the machine's container engine,
   using one already running its image under its name. It listens for `jadpo services` on its control
   socket
   ([How a native deployable runs its services](11-integrations.md#how-a-native-deployable-runs-its-services)).
   A service that can't start yet doesn't stop the start.
7. **Listening.** It listens on `PORT` (8080 when unset) on `HOST` (every IPv4 interface when unset),
   with a worker per core, or fewer when its database connections don't go round
   ([How a server shares its connections](#how-a-server-shares-its-connections)).

### How a server shares its connections

A server opens at most 80 connections to PostgreSQL, or as many as
`JADPO_DATABASE_CONNECTIONS` says, a whole number from 1 to 1000. Anything else in it
stops the start as `database_connections_invalid`. Unset or empty, it is 80.

The total is the server's, not each database's, because PostgreSQL's `max_connections` counts
every database on it and two connections in `app.jadpo` may name the same one. Each server has its
own total, so several servers of one database need a part of its limit each.

It is shared out as the server starts:

1. **What stays open** comes off first. A server with
   [channels](12-jobs-and-events.md#sending-to-a-channel) keeps a connection in each worker for
   each database they are sent from. It also keeps one for each WebSocket device and MQTT broker,
   and one for a Matter fabric.
2. **The rest is divided** between the workers, the first of them taking what is left over: on 12
   cores, 80 is 7 for eight workers and 6 for four. A worker's part is for all its databases. When
   the variable isn't set, no database has more than 10 of it to begin work on.

A worker needs one connection for each database, since an action may read them all at once. It
needs one more where a request may take one beside its action's: to sign someone in with a magic
link, a provider or a first sign-in action, to count a limited `ai` call, or to store a file. An
app whose magic links have a first sign-in action needs two for each database. When
the total can't give every core's worker that many, the server starts fewer workers and logs
`runtime.workers_limited`. When it isn't enough for one worker, the start stops, saying how many
the app needs.

A request with no connection free waits until its route's deadline, then answers 504
`deadline_exceeded` ([Time limits](07-http.md#time-limits)). Background work waits until one is
free, or for 30 seconds when it already has one, and then runs again.

The workers open at most 64 connections between them at the same moment, each always at least one,
and a request that would open one more waits its turn, or for a connection another request has done
with. The system PostgreSQL runs on queues new connections, at most 128 of them on macOS. When the
queue is full, macOS refuses more, and Linux has them wait about a second. A request that has a
connection already, and one to a database its worker is opening no other to, never waits its turn.

A connection stays open for the next request, and is closed once nothing has used it for 5
minutes. Each worker keeps the last one it has to each database, so the first request after a
quiet spell needn't open one. A quiet server then keeps at most one connection for each worker and
database, beside those that always stay open.

Up to Jadpo 0.10 each worker opened 10 connections to each database, whatever that came to. With one
database and 8 cores or fewer, nothing changes. An app with several databases, channels or devices
has fewer at a time in each worker, most of all on 8 cores:

| App, on 8 cores | Up to 0.10, in each worker | Now, in each worker |
|---|---|---|
| One database | 10 (80 in all) | 10 (80 in all) |
| Two databases | 10 for each (160 in all) | 10 between them (80 in all) |
| One database, with channels | 10, and one that listens (88 in all) | 9, and one that listens (80 in all) |
| Two databases, with channels sent from one | 10 for each, and one that listens (168 in all) | 9 between them, and one that listens (80 in all) |
| One database and four devices | 10, and four for the devices in the first (84 in all) | 10 in four and 9 in four, and four for the devices in the first (80 in all) |

On 4 cores only the fourth of these changes, to 19 between its databases, and an app with more
than two databases does. To have as many as before, set the variable to the number the server
had in all.

These aren't counted: the request that asks PostgreSQL to stop a statement, which takes no place
in its limit, and other programs, such as `jadpo migrate`. `<deployable> tick` has a total of its
own, set the same way. `jadpo dev` doesn't read the variable: it opens up to 10 connections to each
database in each of at most 8 workers.

### Running and stopping

Each worker serves requests and runs the tick, the runtime's regular
pass over background work. The first SIGTERM or ctrl-c stops it: it
accepts nothing more, answers the requests it is reading, lets its
background work give back what it holds, removes the services it started,
and ends with code 0. A second ends it at once. A start that fails ends
with code 1.

### Running one tick

The binary takes one command. None, or `serve`, serves as above.
`<deployable> tick` runs one tick and ends ([The
tick](12-jobs-and-events.md#the-tick)). Another scheduler runs it when
`schedules: { trigger: ScheduleTrigger.external }` says the server's own
timer never ticks.

`tick` reads its settings, builds its drivers and compares its stores'
migrations as serving does, but waits for no database: one it can't reach
ends it with code 1, `store_unreachable`. It ends with code 0, or with 1
when the tick couldn't work in a store or didn't finish, having panicked
or outlasted the drain. The first SIGTERM or ctrl-c drains it, giving back
what it holds. Any other command ends with code 2, `command_unknown`,
without repeating what was given.

`jadpo build` gives such a deployable a `tick` line, with the command and
how often to run it (`build/target/app/app tick · each minute`), and
`--json` a `tick` (`command`, `every_ms`).

### What it logs

It logs one JSON object a line on standard output, its keys sorted, each
with the stamp's fields (`build`, `commit`, `modified`, `compiler`,
`deployable`, `target`):

- `runtime.startup_failed`, with every problem that stopped the start
  (`problems`, each with a `problem` code, the setting, variable or store
  it is about, and a `message`);
- `runtime.waiting`, while a database can't be reached;
- for a Thread network's border router:
  - `matter.border_router_opened`, with the name of the network interface it brought up
    (`interface`);
  - `matter.border_router_announced` and `matter.border_router_unannounced`: what it announces, or
    why it announces nothing
    ([What it announces on your network](11-integrations.md#what-it-announces-on-your-network));
  - `matter.border_router_unpublished`: why it can publish no device there
    ([Which devices it publishes](11-integrations.md#which-devices-it-publishes));
  - `matter.border_router_unreached`: why it can pass nothing on, or not to every machine there
    ([What passes between the networks](11-integrations.md#what-passes-between-the-networks));
- `runtime.store_ahead`, when a database applied later migrations that the
  build can start after, with the store and their names (`migrations`);
- `runtime.erasures_replayed`, with how many entries the erasure log holds and
  how many times the replay found someone still there, only when it did;
- `telemetry.unsent_in_memory`, when the folder its telemetry would wait
  in while the collector can't be reached can't be used, with why
  ([When the collector can't be reached](16-built-in-services.md#when-the-collector-cant-be-reached));
- `request.recorded`, a failing request's recording, once
  `JADPO_RECORD_FAILING_REQUESTS=true` asks for them
  ([Replaying a production request](17-debugging-and-review.md#replaying-a-production-request)),
  and a page's fault without being asked, unless it is `false`
  ([A page's report](17-debugging-and-review.md#a-pages-report));
- `runtime.workers_limited`, when its database connections leave it fewer workers than cores:
  `workers`, `cores`, `database_connections` and a `message`;
- `runtime.started`, with the address, workers, the most database connections it opens
  (`database_connections`, `null` with no PostgreSQL database), `trigger` (`native` or
  `external`), each connection whose driver wasn't built (`unbuilt`), where
  the log's hashes get their key (`log_hash_key`, `variable` or
  `per_process`) and each service it started (`services`: its `service`,
  `image`, `state` and `address`);
- `service.started`, `service.restarted`, `service.failed`,
  `service.stopped` and `service.output`, what it does with its services
  and each line one writes, and `services.control_failed` when `jadpo
  services` can't reach it ([How a native deployable runs its
  services](11-integrations.md#how-a-native-deployable-runs-its-services));
- `runtime.ticked`, after each tick, the server's own timer's as well as a
  `tick` command's: `ran`, each schedule it ran or skipped by name with
  its outcome, `deliveries`, `received`, `polled`, `deleted`, `alerts`,
  `problems`, each store it couldn't work in, `unbuilt` and `ms`;
- `operation.failed`, for a fault behind a 500 ([Failures](04-failures.md),
  [Debugging](17-debugging-and-review.md)), with:
  - its classification, route, `request_id` and `.jadpo` frames;
  - `cause`, what the runtime or a driver said went wrong, naming a field or a statement's problem and
    never a value, or `null` when the classification says it all;
  - `bug_in_jadpo` and `report`: `true` and the issue form's address when the fault is a bug in Jadpo,
    otherwise `false` and `null`.

  A 500 with no fault behind it, such as `misconfigured`, is logged too, with its code as its
  classification and the connection whose call failed;
- `failure.rejected`, for each failure ([Logging](04-failures.md#logging));
- `privacy.exported`, `privacy.erased`, `privacy.read`, `privacy.request_asked`, `privacy.request_received` and `privacy.request_cancelled`, the
  [access records](15-personal-data.md#access-records);
- `runtime.stopped`.

The rest of a deployable's log comes with telemetry ([Built-in
services](16-built-in-services.md)).

## Declared deployables
<!-- topic: declared-deployables -->

An app can be built into several programs, for example one server that
serves its public API and another that runs its back office.
`application { deployables: { } }` in `app.jadpo` names each one, what it
serves, what it runs and what it is built for:

`app.jadpo`:

```jadpo check project=deployables file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
        }
        backstage: {
            prefix: /backstage
        }
    }
    deployables: {
        web: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.native
        }
        back_office: {
            serves: [backstage]
            runs: [Trigger.schedules]
            target: Target.native
        }
    }
}
```

| Line | What it does |
|---|---|
| `backstage: {` | Declares a second API, whose routes are all under `/backstage`. `main` is the API every app has. |
| `web: {` | Names a program. You choose the names of deployables and of APIs. |
| `serves: [main]` | The APIs this program answers. |
| `runs: [Trigger.subscribers]` | The background work it runs. |
| `target: Target.native` | Builds it as a server. |

`jadpo build` builds both:

```text
$ jadpo build
  binary    build/target/back_office/back_office
  build     b_6c016d57e7c3
  serves    backstage
  runs      schedules

  binary    build/target/web/web
  build     b_0e9644cb2148
  serves    main
  runs      subscribers

  commit    8d113e6

✓ built  back_office and web · native in 61.3 s
→ ./build/target/back_office/back_office  runs it, reading its settings from the environment
```

### `serves:`, the APIs it answers

`serves:` lists APIs by name: those `apis:` declares, or `main`, and
`webhooks` once a connection receives webhooks. A deployable answers only
those APIs' routes, each API's `openapi.json` among them, and a webhook
only when it serves `webhooks`. Every deployable answers its health
checks. Two deployables may serve one API.

### `runs:`, the background work it runs

`runs:` lists the background work it runs:

- `Trigger.schedules`: the app's schedules, each entity's purge, each
  poll, and a batch run picked up again;
- `Trigger.subscribers`: each delivery of an event or an email, after its
  action commits and from the outbox, and the queues `receiving:` reads.

An action it serves still writes its events to the outbox, for a
deployable that runs them. A delivery in a deployable that doesn't run
subscribers, or a batch run in one that doesn't run schedules, waits for
one that does. Every deployable's tick deletes what has expired, which
any instance may.

A package's `provider.jadpo` has a `runs:` of its own, for a container, which
[is a different thing](11-integrations.md#two-words-that-mean-two-things).

### `target:`, what it is built for

`target:` is `Target.native`, a server, or `Target.wasm`, WebAssembly on
Cloudflare Workers. A deployable with no `target:` has none, like the
`app` of an app that declares no deployables, and is built natively
([design notes](notes/14-tooling.md), "A deployable's target when none is
declared").

### What each reaches

A deployable reaches everything its work can lead to. Its work starts from:

- the routes of the APIs it serves, and the webhooks' replies;
- the actions its schedules and subscribers run, and the batch runs it carries on;
- its polls, the webhooks it receives and the queues `receiving:` reads.

From there Jadpo follows every callable they call to the connections they use: a store of files, a
provider's operation, a package's action, `ai:`'s model. It also reaches what Jadpo runs by name:

- where it serves an API, the action `on_first_sign_in:` names;
- where it runs subscribers, the action `magic_link: { send: }` names, every email's templates, and
  `email:`'s connection, unless `magic_link: { send: }` names an action that sends the sign-in email;
- every provider package's `decode:` and `encode:`.

### What each holds

A deployable's program holds only what it reaches, so it reads no other setting as it starts:

- those callables, and the routes of the APIs it serves;
- its schedules and the subscribers' actions, only where it runs them. A subscriber it doesn't run is
  still listed, so what it emits waits for the deployable that does;
- the connections it reaches, with every database, and the settings those read.

An app's wording, its stores and who signs in are kept whole. But a sign-in method's `signing_key:`
is kept only where the deployable serves an API that takes that method, and `origin:` only where it
serves one that takes browser sessions. So a Worker that only runs the subscribers starts without
either.

### Its target, checked

A deployable that declares a target is refused each connection it reaches
whose driver that target can't run, and the error names the alternative
(`deployable.target_unsupported`; [External
services](11-integrations.md)):

| Target | Refused | Use instead |
|---|---|---|
| Workers | The disk | `Driver.s3`, such as Cloudflare R2 |
| Workers | A service Jadpo runs without `host:` | `host:`, with where it is hosted |
| Workers | SMTP on port 25 | Port 587 |
| Workers | Kafka, whose consumer stays in its group between reads | A native deployable, or a Cloudflare queue the topic is brought to |
| Workers | A Matter connection, which holds sessions with devices on a local network | A native deployable on the devices' network |
| Native | A Cloudflare queue, which only a Worker receives | A package over Cloudflare's HTTP pull API |
| Native | Cloudflare's rate-limiting binding as the store of its rate limits | Redis |

A deployable built for Workers that serves an API needs a store for its
rate limits, `rate_limits: { store: }` ([Rate
limits](16-built-in-services.md#rate-limits); `rate_limits.store_required`):
Redis, which counts there as natively, or Cloudflare's rate-limiting binding.
Here `web` is a Worker. `rate_limits: { store: cache }` has it count in Redis, with `back_office`:

`app.jadpo`:

```jadpo check project=deployables-worker file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
        }
        backstage: {
            prefix: /backstage
        }
    }
    connections: {
        cache: {
            driver: Driver.redis
        }
    }
    rate_limits: {
        store: cache
    }
    deployables: {
        web: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.wasm
        }
        back_office: {
            serves: [backstage]
            runs: [Trigger.schedules]
            target: Target.native
        }
    }
}
```

A deployable built for Workers is refused a `client_address:` source other
than `cloudflare`, at its `source:` ([Client
addresses](10-configuration-and-time.md#client-addresses)).

A deployable built for Workers that reaches a connection with
`max_concurrent:` is listed under "On Workers" once `jadpo check` passes,
and `jadpo build` says so on the Worker's `calls` line. Workers runs as
many instances as traffic needs, and each counts the cap on its own.

### Nothing left unserved

Once `deployables:` is declared, every API with routes needs a deployable
that serves it, and the app's schedules and subscribers need one that runs
them (`deployable.unserved`). A route with `settle:` is served only where
subscribers run (`deployable.settle_unrun`).

### The build

`jadpo build` builds every deployable, and `jadpo build <deployable>` one.
Each goes into `build/target/<deployable>/` with the documents of the APIs
it serves, and its Rust into `build/rust/<deployable>/`. They are all
compiled into a cargo target in your cache folder, shared by every project
built for the same host and set of locales, so the runtime crates compile
once for them all ([design notes](notes/14-tooling.md), "Where
deployables are compiled").

Each copy of Jadpo has a target of its own, about 2 GB. A build that
succeeds removes the targets of other copies, such as one you upgraded
from, that no build has used for 14 days.

A name the app doesn't declare is `cli.build_arguments`, with the nearest.
A deployable built for `Target.wasm` is built for Workers ([A Workers
deployable](#a-workers-deployable)).

Each binary's stamp names it, and its build id is its own. The id digests
the deployable's program, so a change it doesn't reach leaves it alone
([Review and records](18-records-and-manifest.md)). `jadpo check` writes
each deployable's target and build id in the manifest, with no build id
while the project has errors. `settings` lists the variables the
deployables read, each once.

## A Workers deployable
<!-- topic: a-workers-deployable -->

A deployable with `target: Target.wasm` runs on Cloudflare Workers.
`jadpo build` writes it as a WebAssembly module, Jadpo's JavaScript shim
and a Wrangler file, ready for `wrangler deploy`:

```text
$ jadpo build kiosk
  worker    build/target/kiosk/wrangler.json
  module    build/target/kiosk/kiosk.wasm
  size      8.1 MB, 2.9 MB gzipped
  database  DATABASE_URL through Hyperdrive c020574a5623407bbe0ccd192bab9545
  build     b_1c5e09d2a7f3
  serves    main
  runs      schedules, subscribers
  commit    8d113e6
  settings  DATABASE_URL

✓ built  kiosk · wasm in 42.3 s
→ jadpo migrate apply  it starts only once its database has every migration
```

### What `jadpo build` writes

Its Rust goes in `build/rust/<deployable>/`: the program's crate and a
`cdylib`, `jadpo-worker-<deployable>`. It is given the program, its build stamp and
each store's migrations, as a native binary is.

- **What it exports.** The Worker's `fetch`, `scheduled` and `queue`, and `hand_on` for work handed
  on. A Worker serving a `WEBSOCKET` route also exports the handlers of its sockets' Durable Object:
  `fetch`, `webSocketMessage`, `webSocketClose`, `webSocketError` and `alarm`.
- **What it links.** The package driver, which every Worker has; PostgreSQL's when the project keeps a
  database, since every deployable's tick reaches each store; SMTP's when the deployable reaches an
  SMTP connection; and no other.
- **What it leaves out.** The parts of Jadpo the app uses none of, such as pages, passkeys, emails and
  files, so an app pays in size only for what it uses. The first build after it starts using another
  part takes about 40 seconds longer.
- **Services.** It runs none and writes no `compose.yaml`. A connection to a package with `runs:` that
  it calls gives `host:`, where the service is hosted
  ([Services on Workers](11-integrations.md#services-on-workers)).
- **How it is compiled.** For `wasm32-unknown-unknown` in release, offline and `--locked`, for size
  (`opt-level = "s"`), since a Cloudflare plan limits what a Worker uploads. The runtime's `testing`
  feature, and the module's name and `producers` sections, are left out. wasm-bindgen is built in, so
  nothing more is downloaded.

Into `build/target/<deployable>/`, over what an earlier build left there,
go:

- `<deployable>.wasm`, the module;
- `<deployable>.js`, wasm-bindgen's JavaScript for it;
- `worker.mjs`, Jadpo's module shim, which instantiates the module once
  per isolate and hands it each request, the Worker's `env` and the
  invocation's `ctx`. It exports `JadpoHandOn`, a named entrypoint whose
  `handOn` takes on work another invocation handed on. A Worker serving a
  `WEBSOCKET` route exports `JadpoSockets` too, the Durable Object class
  that holds its sockets, which hands each of its events to the module
  ([Where it runs](07-http.md#where-it-runs));
- `wrangler.json`;
- the documents of the APIs it serves.

### The Wrangler file

Here is the Wrangler file for the kiosk above:

```json
{
  "name": "repair-cafe-kiosk",
  "main": "worker.mjs",
  "compatibility_date": "2026-10-01",
  "no_bundle": true,
  "find_additional_modules": true,
  "rules": [
    { "type": "ESModule", "globs": ["**/*.mjs", "**/*.js"] },
    { "type": "CompiledWasm", "globs": ["**/*.wasm"], "fallthrough": false }
  ],
  "observability": { "enabled": true },
  "hyperdrive": [
    { "binding": "DATABASE_URL", "id": "c020574a5623407bbe0ccd192bab9545" }
  ],
  "triggers": { "crons": ["* * * * *"] }
}
```

A kiosk whose `main` store is on D1 has a `d1_databases` entry in place
of the Hyperdrive binding:

```json
  "d1_databases": [
    {
      "binding": "MAIN",
      "database_name": "repair-cafe-main",
      "database_id": "8a2f7c1e-5b0d-4e2a-9f3c-6d1e0b7a4c55"
    }
  ],
```

It is built as one value and written out once, so no binding is left out
for another. Its fields:

- **`name`**: the app's name and the deployable's, `<app>-<deployable>`,
  so two apps' `kiosk`s are two Workers in one account. The app's name is
  its folder's until `app.jadpo` gives one ([OpenAPI](07-http.md#openapi)).
  Each is lower-cased, and each run of anything but an ASCII letter or
  digit becomes one `-`, since Cloudflare takes letters, digits and
  dashes. It is at most 63 characters, with the deployable's name kept
  whole (`23-repair-cafe-kiosk`).
- **`main`**: the shim.
- **`compatibility_date`**: the date the Workers host is tested at, under
  the workerd Jadpo pins (2026-10-01).
- **`no_bundle` and `find_additional_modules`**, with a rule for each
  kind of file, so the files are uploaded as they are written: `.mjs` and
  `.js` as ES modules, and `.wasm` as compiled WebAssembly. The latter has
  `fallthrough: false`, since Wrangler warns of a rule that hides its own
  default without saying so.
- **`observability: { enabled: true }`**: Workers Logs keeps the lines the
  Worker logs only when it is enabled, and the Wrangler Jadpo pins leaves
  it off when the file doesn't say so.
- **`secrets: { required: [ ] }`**: the variable of each setting without a
  `default:`. `wrangler deploy` refuses until each is set, which
  [`jadpo config push`](#jadpo-config-push) does. A required secret is Wrangler's one way to name a
  binding that must be set without giving its value. A setting with a default is left to
  it.
- **`hyperdrive: [ ]`**: each database's address setting as a Hyperdrive
  binding by its variable. Hyperdrive is Cloudflare's connection pool in
  front of your database ([PostgreSQL through
  Hyperdrive](05-data.md#postgresql-through-hyperdrive)). The binding has
  its configuration's `id` when the build's environment gives one in
  `JADPO_HYPERDRIVE_<variable>` (`JADPO_HYPERDRIVE_DATABASE_URL`), and
  none otherwise, which `wrangler deploy` refuses.
- **`d1_databases: [ ]`**: each D1 store, a binding named after its
  connection in capitals, `MAIN` for `main`, which is how the Worker
  finds it ([Actions on D1](05-data.md#actions-on-d1)). Its
  `database_name` is the app's name and the connection's,
  `<app>-<connection>`, written as the Worker's `name` is. Its
  `database_id` is the D1 database's id when the build's environment gives
  one in `JADPO_D1_<binding>` (`JADPO_D1_MAIN`), and left out otherwise,
  which `wrangler deploy` refuses. Create the database with `wrangler d1
  create <database_name>`, which prints its id.
- **`triggers: { crons: ["* * * * *"] }`**: the cron trigger, which runs
  the tick when the tick has a store to keep or sweep, as often as the
  app ticks ([The tick](12-jobs-and-events.md#the-tick)): every minute
  while it has work that can't wait, such as deliveries, otherwise as
  often as its schedules fall due (`*/15 * * * *` for a `15m` schedule),
  and `0 * * * *` with no schedule. The app may change it, and
  [Changing a Worker's cron](12-jobs-and-events.md#changing-a-workers-cron)
  says what slows down when it ticks less often.
- **`ratelimits`**, with rate limits counted in Cloudflare's binding: a
  binding for each limit, with its name, its `namespace_id` and
  `simple: { limit, period }` ([Rate
  limits](16-built-in-services.md#rate-limits)).
- **`queues: { producers: [ ], consumers: [ ] }`**: each queue on
  Cloudflare Queues the Worker publishes to, a producer with its `queue`
  and its `binding`, the connection's name in capitals
  ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward));
  and each queue it receives, a consumer with its `queue`,
  `max_batch_size` 10, `max_batch_timeout` 5, `max_retries` 30 and its
  `dead_letter_queue`. The dead-letter queue is a consumer too, with
  `max_retries` 100 and no dead-letter queue of its own; the Worker parks
  its messages for an operator ([External services](11-integrations.md)).
- **`durable_objects` and `migrations`**, for a Worker serving a
  `WEBSOCKET` route: the binding `JADPO_SOCKETS` to the shim's
  `JadpoSockets` class, and the migration `jadpo-sockets-1`, which
  creates the class SQLite-backed ([Where it
  runs](07-http.md#where-it-runs)):

  ```json
  "durable_objects": {
    "bindings": [{ "name": "JADPO_SOCKETS", "class_name": "JadpoSockets" }]
  },
  "migrations": [{ "tag": "jadpo-sockets-1", "new_sqlite_classes": ["JadpoSockets"] }]
  ```

  Cloudflare deletes a class, and its objects, only through a migration
  that names it, so a deployable that stops serving every `WEBSOCKET`
  route needs one deleting `JadpoSockets`, which `jadpo build` doesn't
  write: add a `deleted_classes` entry to the file by hand for that
  deploy.

No binding names the Worker itself. What one invocation's 30 seconds
didn't reach is handed on to a fresh one through the loopback binding
`ctx.exports` gives its `JadpoHandOn` entrypoint ([Running background
work](12-jobs-and-events.md#running-background-work)). That reaches the
Worker that handed it on, whatever name `wrangler deploy --name` or
`--env` gave it.

Tests run Wrangler's own `deploy --dry-run`, at the version Jadpo pins, on this file, and it accepts
it with no warning.

**Deploying a second Worker.** `wrangler deploy --env <name>` deploys this file as a Worker named `<name
in the file>-<name given>`, keeping the file's bindings, and warns that the file has no such section.
That Worker also claims the file's queues, and a queue has one consumer. So take the `queues` out of a
copy of the file before deploying a second Worker beside the first.

**Calling a Worker in the same account.** A call from a Worker to another Worker's `workers.dev` address
in the same account is refused unless the calling Worker has Cloudflare's `global_fetch_strictly_public`
compatibility flag, which the file doesn't set. A model reached this way answers `500 misconfigured`, and
`operation.failed` logs it. A provider outside the account isn't affected.

### The build stamp

The module holds the same stamp a binary does, with the target `wasm`.

### The screen

For each Worker, `jadpo build` shows:

- `worker`, its Wrangler file;
- `module`, the module;
- `size`, the module's bytes raw and gzipped at zlib's default level, as
  Wrangler reports an upload, in decimal units, as Cloudflare states its
  limits;
- `database`, each database's address binding through Hyperdrive with its
  id, or `no id`, with an alert saying how to give one and that its
  Hyperdrive must keep no cache; and each D1 store's binding, `MAIN on D1`
  with its database's id, or `no id`, with an alert naming the database to
  create and the variable to give its id in;
- its build id, and what it serves and runs;
- `calls`, each connection's `max_concurrent:` it reaches, counted in each
  instance (`pdf 2 and ocr 4 at once in each instance`).

Built with no id in `JADPO_HYPERDRIVE_DATABASE_URL`, its database line
says so, and an alert says what to do:

```text
  database  DATABASE_URL through Hyperdrive, no id
  …
▲ alert  `DATABASE_URL` has no Hyperdrive id: create one with caching off and
  build with it in `JADPO_HYPERDRIVE_DATABASE_URL`
```

The `--json` data gives `wrangler`; the module's `path`, `bytes` and
`gzip_bytes`; `hyperdrive`, each binding and its `id` or null; `d1`, each
`binding`, its `database_name` and its `id` or null; `binary`
null; and every deployable's `per_instance`, each `connection` and its
`max_concurrent`, empty except on a Worker that reaches a cap.

Cloudflare's limits are 64 MiB uncompressed, on its free and paid plans alike, and 1 second to
start. These were measured
once, from one location, on 2026-11-04:

| Worker | Upload | Gzipped | Start |
|---|---|---|---|
| A teaching project with a cron and a queue | 7,577 KiB | 2,818 KiB | 7 ms |
| The same with an AI connection and more routes | 7,828 KiB | 2,903 KiB | 7 ms |
| A Worker that only serves a few routes | 7,283 KiB | 2,728 KiB | 4 ms |

### Starting

A Worker has no start of its own, so an isolate starts at its first
request, as a native binary starts when its process does. It makes its
program once, and reads only the variables its settings name, from the
Worker's bindings. It refuses a `client_address:` source other than
`cloudflare` ([Client
addresses](10-configuration-and-time.md#client-addresses)).

A problem there is logged once, as `runtime.startup_failed` naming each
setting by its variable and never its value. The isolate then answers
every request `503` with `unavailable` and a request id, until a new
version with other bindings replaces it.

### Its database

Each request builds its connections' drivers, over `connect()` and
`fetch()`, since a socket belongs to the request that opened it. A
database's address is its Hyperdrive binding's, reached without TLS inside
Cloudflare, with Hyperdrive using TLS to the database ([PostgreSQL through
Hyperdrive](05-data.md#postgresql-through-hyperdrive)). A text binding of
that name is reached directly, over TLS through `startTls()`. A D1 store
is its D1 binding's database.

Before it serves anything, an isolate:

1. **Compares each database's migrations** with the build's, on each request until they are current. It
   logs `runtime.startup_failed` for a migration not applied, one that changed since, or one the build
   doesn't have that [an older build can't start
   after](05-data.md#going-back-to-the-build-before). It logs `runtime.waiting` for a database it can't
   reach yet. Either way the request is answered `503`. So a migration applied after the Worker is
   deployed is picked up by its next request, with no restart.
2. **Replays the erasure log,** answering `503` until it has
   ([What erasure doesn't rewrite](15-personal-data.md#what-erasure-doesnt-rewrite)).
3. **Logs `runtime.started`,** with each connection whose driver wasn't built. It doesn't compare again.

### Serving

Each request goes through the runtime as a native one does: the route
table, input, policy, transactions, `settle:`, rate limits and the
failure envelope. The client's address is `CF-Connecting-IP`, which
Cloudflare sets on every request ([Configuration and
time](10-configuration-and-time.md)).

The work a response leaves runs after it in `waitUntil`, within its 30
seconds. What that doesn't reach is handed on to a fresh invocation of the
Worker through the loopback `ctx.exports` gives its `JadpoHandOn`, which
carries it on within what is left of its own 30 seconds, counted from its
start.

Rate limits are counted in the store `rate_limits:` names, Cloudflare's
rate-limiting binding. They are counted in the isolate's memory only while
the binding can't be asked: missing, failing, or not answering within 500
ms. Each binding's fallback is logged once an isolate, as
`rate_limits.fallback` ([Rate limits](16-built-in-services.md#rate-limits)).

A streamed answer (`ai.stream`) is a `ReadableStream`, each event sent as
it is read. A client that goes away ends the request, and with it the
model's call.

**Calls at once.** Cloudflare lets an invocation have at most six connections waiting for the start of
their answer. The runtime counts them across its database, its providers, SMTP and its own fetches, the
work it leaves in `waitUntil` included. A seventh waits within its own timeout. One whose timeout passes
first never went out, so it is sent again where a call may be. `max_concurrent:` caps a connection's calls
per isolate.

### The tick

Each run of the cron trigger calls the Worker's `scheduled`. That
starts the isolate as a request does and, once its databases are current and
the erasure log replayed,
runs the runtime's tick ([The tick](12-jobs-and-events.md#the-tick)): the
schedules due, the outbox's sweep and the deletions, and the queues
`receiving:` reads through a package. Out of date, it logs why as a
request does and ticks nothing.

While the app receives a queue, it ticks again at each 10-second mark of
the cron's minute, one tick after another, so a queue is read as often as
natively. The invocation ends with the minute, and its ticks share the
cron's 15 minutes.

Each tick is logged as `runtime.ticked`, as a native server logs its own,
with each store it couldn't work in. An `every:` under a minute is refused
for a Worker that runs the schedules
([`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)).

### A queue

Each batch Cloudflare Queues hands the Worker's `queue` starts the isolate
as a request does. Once its databases are current, the batch goes through
the runtime's consumer, each message on its own:

- a message is kept once, as its event;
- a repeat, and a message parked for an operator, are acknowledged
  (`ack()`);
- a message the store can't take now is retried after 10 seconds, doubled
  for each attempt up to an hour (`retry({ delaySeconds })`).

Then the kept events' deliveries run in `waitUntil`, handed on past its 30
seconds as a response's work is.

Out of date, or for a batch from a queue it doesn't receive, every message
is retried the same way, and `queue.retried` is logged with the queue, how
many and why. With 30 retries, a message waits out about 22 hours of a
deploy's migration before Cloudflare moves it to the dead-letter queue.

A batch from that dead-letter queue, its messages' retries spent, has
each message parked whole for an operator as `dead_lettered`, with its id
and event when they can be read, and acknowledged. So `jadpo deliveries`
lists it, and a retry has the tick read it again.

A message Cloudflare isn't told is done is handed over again, even when its `retry()` throws.

### What it logs

It logs one JSON object a line on the console, which Workers Logs and
`wrangler tail` read, with the same events and stamp fields as a native
binary's: `runtime.startup_failed`, `runtime.waiting`,
`runtime.store_ahead`,
`runtime.erasures_replayed`, `runtime.started`,
`runtime.ticked` after each tick of its cron, `operation.failed` for a
fault behind a 500 with its `.jadpo` frames, `failure.rejected`,
`privacy.exported`, `privacy.erased`, `privacy.read`, `privacy.request_asked`, `privacy.request_received`, `privacy.request_cancelled`, and `queue.retried`
for a batch with a message retried. A Worker and a native binary start, compare
their stores and log through the same code, so they say the same things
alike.

## Command errors
<!-- topic: command-errors -->

These are the errors only a command raises, so `jadpo check` can't show
them with a source example; the command line's own are under
[Command-line errors](#command-line-errors). Some rows belong to commands that other
commands replace (`schema`, `artifacts`, `watch`).

| Rule | Raised by | What it means |
|---|---|---|
| `acceptance.base_missing` | `check`, `build`, `acceptance new` | Base commit the change is compared with isn't in this clone |
| `acceptance.edited` | `check`, `build` | Acceptance already on the before side was edited |
| `acceptance.invalid` | `check`, `build` | Acceptance file isn't written as an acceptance |
| `acceptance.missing` | `check`, `build` | A change could break someone else or widen who can do what, and no acceptance this change adds says a person agreed to it |
| `acceptance.no_reason` | `check`, `build` | An acceptance this change adds has no `///` line above `acceptance` saying why a person accepted the changes it lists |
| `acceptance.unmatched` | `check`, `build` | Acceptance lists a change this change doesn't make |
| `client.edited` | `check` | A file of a TypeScript client that `jadpo client ts` writes was changed by hand, or is missing |
| `conform.failed` | `package conform`, `test` | A package's answers to `jadpo package conform` don't fit the capability it fills, or the suite couldn't run |
| `conform.refused` | `package conform`, `test` | The conformance suite wasn't sent to the provider's live API, because the app has no connection to the package, nothing sets the connection's credential or address, `ai:` or `email:` doesn't go through it, or the capability is `receiving`, `search`, `publishing` or `bot_check`, which have no live run |
| `protocol.mismatch` | `package protocol` | A registry's OpenAPI document differs from the registry protocol |
| `protocol.unreadable` | `package protocol` | The document given to `jadpo package protocol` couldn't be read as OpenAPI's JSON |
| `recording.failed` | `package record`, `ai record` | A recording by `jadpo package record` or `jadpo ai record` got no answer worth keeping from the sandbox or the model, or its call couldn't be made |
| `recording.refused` | `package record`, `ai record` | A recording was refused before anything was sent, because its connection would call a live API or has nothing set for its sandbox, its package is installed, or there is nothing to ask its prompt with |
| `replay.no_browser` | `replay` | What a browser reported of a page couldn't be done again, because this machine has no Chrome to open the page in |
| `configuration.local_changed` | `config` | Something else saved `.env.local` while `jadpo config set` was saving a value in it |
| `configuration.local_invalid_encoding` | `config` | The `.env.local` file holds bytes that aren't UTF-8 text |
| `configuration.local_read_failed` | `config` | The `.env.local` file is there, but it couldn't be read: it is a folder, or you aren't allowed to read it |
| `configuration.local_syntax` | `config` | A line of `.env.local` isn't blank, a `#` comment or `NAME=value`, or it sets a variable a line above it already sets |
| `configuration.local_unsafe_target` | `config` | The `.env.local` file that `jadpo config set` would save a value in is a link, not an ordinary file |
| `configuration.local_write_failed` | `config` | Saving a value in `.env.local` failed, usually because the project's folder can't be written |
| `configuration.move_name_taken` | `config move`, the editor | A constant `jadpo config move` was asked to make a setting has the name of a setting `config { }` already declares |
| `configuration.move_read_unsupported` | `config move`, the editor | A constant `jadpo config move` was asked to make a setting is read where a setting can't be: in a query, an update by `id`, a backfill or another constant's value |
| `configuration.move_type_unsupported` | `config move`, the editor | A constant `jadpo config move` was asked to make a setting has a type one environment variable can't hold, such as a list or an object |
| `configuration.value_invalid` | `config`, `dev` | A setting's value on this machine, from the environment or `.env.local`, or one typed for `jadpo config push`, doesn't fit the type `config.jadpo` gives it |
| `configuration.value_missing` | `config`, `dev` | A setting `config.jadpo` declares without a `default:` has no value on this machine, in the environment or `.env.local` |
| `email.browser_failed` | `email open` | A `jadpo email open` command couldn't start the browser to open a mail's link |
| `format.changes_required` | `fmt` | A file `jadpo fmt --check` read isn't laid out as `jadpo fmt` would write it |
| `format.unsafe` | `fmt` | A file was left as it was, because what the formatter made of it didn't read back as the same code, which is a mistake in Jadpo's formatter |
| `format.write_failed` | `fmt` | A file `jadpo fmt` formatted couldn't be written, usually because it is read-only |
| `index.accept_check_failed` | `schema index-accept` | Index edit did not pass project checks |
| `index.accept_identity_count` | `schema index-accept` | Index acceptance changed an unexpected number of schema identities |
| `index.accept_range_invalid` | `schema index-accept` | Recommended index insertion point is no longer valid |
| `index.accept_registry_missing` | `schema index-accept` | Schema identity registry is required before accepting an index |
| `index.accept_rollback_failed` | `schema index-accept` | Failed index edit could not be rolled back |
| `index.accept_source_read_failed` | `schema index-accept` | Source file for the recommended index could not be read |
| `index.accept_source_write_failed` | `schema index-accept` | Recommended index could not be written to source |
| `index.recommendation_field_missing` | `schema index-accept` | Recommended field no longer exists |
| `index.recommendation_unknown` | `schema index-accept` | Index recommendation is not current |
| `install.call_broken` | `check` | A change to the app's API breaks a call another app in the same repository makes through the package it made from that API ([Installing errors](11-integrations.md#installing-errors)) |
| `install.fetch_failed` | `package add`, `update` | Installing a package couldn't read its git repository, or found no release there at the tag you gave, or couldn't read another Jadpo app's API ([Installing errors](11-integrations.md#installing-errors)) |
| `install.in_use` | `package remove` | A package `jadpo package remove` was asked to remove is still brought in by the app's code ([Installing errors](11-integrations.md#installing-errors)) |
| `install.link_refused` | `check`, `test` in CI | A package is linked to a checkout in a CI run or a production build ([Installing errors](11-integrations.md#installing-errors)) |
| `install.surface_mismatch` | `package add`, `update` | The package you are installing has code that offers something different from its committed `surface.jadpo_record` ([Installing errors](11-integrations.md#installing-errors)) |
| `lsp.content_length_missing` | `lsp` | Language-server message has no Content-Length header |
| `lsp.json_invalid` | `lsp` | Language-server message is not valid JSON |
| `lsp.json_write_failed` | `lsp` | Language-server response could not be encoded |
| `lsp.read_failed` | `lsp` | Language-server input could not be read |
| `lsp.root_missing` | `lsp` | Language server has no workspace root |
| `lsp.write_failed` | `lsp` | Language-server response could not be written |
| `manifest.protocol_mismatch` | `manifest protocol` | A monitoring product's endpoint answers the manifest protocol's requests differently from the protocol |
| `manifest.send_failed` | `manifest send` | A build's manifest had nowhere to go, or the endpoint `jadpo manifest send` gives it to couldn't be reached or refused it |
| `migration.decision_artifact_exists` | `schema` | Migration decision file already exists |
| `migration.decision_artifact_invalid` | `schema` | Migration decision file is invalid |
| `migration.decision_artifact_read_failed` | `schema` | Migration decision file could not be read |
| `migration.decision_artifact_write_failed` | `schema` | Migration decision template could not be written |
| `migration.decision_change_set_stale` | `schema` | Migration decisions refer to a different change set |
| `migration.decision_duplicate` | `schema` | Schema change has more than one migration decision |
| `migration.decision_evidence_duplicate` | `schema` | Migration decision repeats an evidence kind |
| `migration.decision_evidence_empty` | `schema` | Migration decision contains empty evidence |
| `migration.decision_evidence_missing` | `schema` | Migration decision is missing required evidence |
| `migration.decision_evidence_unexpected` | `schema` | Migration decision contains unsupported evidence |
| `migration.decision_missing` | `schema` | Schema change has no migration decision |
| `migration.decision_strategy_invalid` | `schema` | Migration strategy is not valid for this change |
| `migration.decision_unexpected` | `schema` | Decision file contains an unrelated schema change |
| `migration.decision_unresolved` | `schema` | Migration decision still needs a strategy |
| `migration.identity_additions_have_removal` | `schema` | Schema additions cannot be registered while identities are missing |
| `migration.identity_registry_exists` | `schema` | Schema identity registry already exists |
| `migration.identity_registry_missing` | `schema` | Schema identity registry is missing |
| `migration.identity_registry_read_failed` | `schema` | Schema identity file could not be read |
| `migration.identity_registry_write_failed` | `schema` | Schema identity registry could not be written |
| `migration.identity_rename_kind` | `schema` | Schema rename kind is not supported |
| `migration.identity_rename_source_unknown` | `schema` | Schema rename source identity does not exist |
| `migration.identity_rename_target_exists` | `schema` | Schema rename target already has an identity |
| `migration.identity_rename_target_unknown` | `schema` | Schema rename target is absent from checked source |
| `migration.identity_snapshot_exists` | `schema` | Schema snapshot output already exists |
| `migration.identity_snapshot_invalid` | `schema` | Schema snapshot is invalid |
| `migration.identity_snapshot_missing` | `schema` | Previous schema snapshot is missing |
| `migration.identity_snapshot_not_canonical` | `schema` | Previous schema snapshot is not canonical |
| `migration.identity_snapshot_shape_missing` | `schema` | Snapshot entry is missing its saved definition |
| `migration.identity_snapshot_write_failed` | `schema` | Schema snapshot could not be written |
| `migration.plan_adapter_invalid` | `schema` | Migration adapter is not supported |
| `migration.plan_decision_rejects_change` | `schema` | Reviewed decision rejects this schema change |
| `migration.plan_exists` | `schema` | Migration plan output already exists |
| `migration.plan_write_failed` | `schema` | Migration plan could not be written |
| `migration.sql_change_unsupported` | `schema` | Schema change has no SQL review generator |
| `migration.sql_expression_unsupported` | `schema` | Backfill expression cannot be compiled to SQL |
| `migration.sql_field_owner_missing` | `schema` | Migration field has no resolvable owning table |
| `migration.sql_field_shape_invalid` | `schema` | Saved field definition is incomplete |
| `migration.sql_literal_invalid` | `schema` | Backfill literal is invalid for the field type |
| `migration.sql_predicate_unsupported` | `schema` | Validation check cannot be compiled to SQL |
| `migration.sql_review_exists` | `schema` | Migration SQL review output already exists |
| `migration.sql_review_write_failed` | `schema` | Migration SQL review could not be written |
| `migration.sql_sqlite_constraint_missing` | `schema` | SQLite rebuild cannot resolve a constraint identity |
| `migration.sql_sqlite_entity_missing` | `schema` | SQLite rebuild cannot find the current entity |
| `migration.sql_sqlite_field_identity_missing` | `schema` | SQLite rebuild cannot resolve a field identity |
| `migration.sql_sqlite_field_missing` | `schema` | SQLite rebuild cannot find the current field |
| `migration.sql_sqlite_index_missing` | `schema` | SQLite rebuild cannot resolve an index identity |
| `migration.sql_sqlite_rebuild_required` | `schema` | SQLite change requires a table rebuild |
| `migration.sql_sqlite_rebuild_unsupported` | `schema` | This combination of SQLite table changes is not supported |
| `migration.sql_sqlite_reference_missing` | `schema` | SQLite rebuild cannot resolve a reference target |
| `migration.sql_sqlite_renamed_table_unsupported` | `schema` | SQLite rebuild cannot target a logically renamed table |
| `migration.sql_strategy_unsupported` | `schema` | Reviewed migration strategy has no SQL implementation |
| `migration.sql_type_unsupported` | `schema` | Field type has no migration SQL mapping |
| `publish.behaviour_changed` | `package check`, `package verify` | An example or test of a package's last release fails against its new version, and the change isn't marked a fix ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.breaking_change` | `package check` | A package's new version changes or removes something its last release offered, within the same major version ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.changelog_missing` | `package check` | The new version's section of a package's `CHANGELOG.md` doesn't say why it is released ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.description_missing` | `package check` | A public type, failure, library or library function of a package has no `///` description ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.example_failed` | `package check` | An example in a package's `///` description doesn't compile, or doesn't hold when it runs as a test ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.example_missing` | `package check` | A function of a package's public library has no example in its description, or can fail in a way no example or test shows ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.file_not_allowed` | `package verify` | A commit holds a file a release can't: anything but Jadpo source and the package's text files ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.licence_proprietary` | `package verify`, `package publish` | A package's licence is `Licence.proprietary`, which the public registry refuses ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.publisher_mismatch` | `package verify`, `package publish` | A release names another publisher than the one asked to publish it ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.publisher_missing` | `package verify`, `package publish` | A package's index names no publisher, and it has to for the registry ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.sample_missing` | `package check` | A package with recipes has no sample app with one domain to compile them in ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.stale_files` | `package verify` | A commit's `surface.jadpo_record` or changelog list isn't what the package's code gives ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.too_large` | `package verify` | A commit's release is past the size limit ([Publishing errors](11-integrations.md#publishing-errors)) |
| `publish.type_unreviewed` | `package check`, `package verify` | A provider package's public type isn't in its `reviewed:` list ([Publishing errors](11-integrations.md#publishing-errors)) |
| `services.unavailable` | `services` | The running app couldn't be asked about its services, because it isn't running on this machine, or couldn't do what was asked of one |
| `suggest.record_invalid` | `suggest` | A suggestions record `jadpo suggest` reads, `ignored_suggestions.jadpo_record` or `taught_suggestions.jadpo_record`, isn't as Jadpo writes it |
| `suggest.share_failed` | `suggest share` | Jadpo HQ couldn't be reached, or refused what `jadpo suggest share` sent, so the entries wait to be shared again |
| `test.contract_refused` | `test` | A contract run sent nothing to the provider's sandbox, because a connection it goes through has nothing set, or nothing valid, for its credential or address, or its environment chooses `live` |
| `test.failed` | `test`, `package check` | A test failed under `jadpo test`, or among a package's own tests under `jadpo package check` |
| `test.no_tests` | `test` | A `jadpo test` command found no test to run: the project has none, or none matches the path, line, name, kind or `--failed` it gives |
| `test.page_replay_failed` | `test` | A page goes wrong again as a browser reported it, or the report can't be followed on the page as it is now |
| `test.runtime_start_failed` | `test` | The tests couldn't start, because the machine couldn't give `jadpo test` the thread with a large stack they run on, usually for lack of memory |
| `toolchain.artifact_cleanup_failed` | `artifacts`, `build` | Previous build backup could not be removed |
| `toolchain.artifact_promote_failed` | `artifacts`, `build` | Staged build artifacts could not be promoted |
| `toolchain.artifact_stage_failed` | `artifacts`, `build` | Build staging directory could not be created |
| `toolchain.artifact_write_failed` | `check`, `build` | A file Jadpo writes for you, such as a record, couldn't be written, usually because it or its folder is read-only |
| `toolchain.build_failed` | `build` | The Rust `jadpo build` wrote for a deployable didn't compile, because the machine lacks something the build runs, such as a C compiler, or because of a mistake in Jadpo |
| `toolchain.ci_file_exists` | `ci init` | You ran `jadpo ci init` in a project that already has the CI file it writes |
| `toolchain.fetch_failed` | `build` | The Rust toolchain or the crates `jadpo build` compiles with couldn't be fetched, usually because the server they come from, or the mirror in its place, can't be reached |
| `toolchain.project_not_found` | any command | You ran a command that works on a project in a folder with no `app.jadpo`, in it or in any folder above it |
| `toolchain.project_read_failed` | any command | Project directory could not be read |
| `toolchain.scaffold_destination_exists` | `new`, `package new` | You ran `jadpo new` or `jadpo package new` with the name of a file that already exists |
| `toolchain.scaffold_destination_not_empty` | `new`, `package new` | You ran `jadpo new` or `jadpo package new` on a folder that already has files in it, hidden files included |
| `toolchain.scaffold_name_invalid` | `new` | You ran `jadpo new` with a path that doesn't end in a folder's name, such as `..` or `/` |
| `toolchain.scaffold_read_failed` | `new`, `package new` | You ran `jadpo new` or `jadpo package new` on a path Jadpo can't look into, such as a folder you can't read or a path through a file |
| `toolchain.scaffold_write_failed` | `new`, `package new` | You ran `jadpo new` or `jadpo package new`, and writing its files failed, usually because the folder they go in can't be written |
| `toolchain.source_read_failed` | any command | A `.jadpo` file in the project couldn't be read, because it isn't UTF-8 text or you aren't allowed to read it |
| `translation.exchange_file_invalid` | `translations export`, `translations import` | A file given to `jadpo translations import` isn't XLIFF 2.x or JSON in the shape `export` writes, or can't be read as one |
| `translation.exchange_unit_unknown` | `translations import` | A file given to `jadpo translations import` holds a unit of wording the project doesn't have |

Three errors can't be reached at all: `type.job_delivery_selector_invalid`
(Delivery selector does not match its entity types),
`type.job_delivery_service_invalid` (Delivery service does not match its
closed payload types) and `type.job_delivery_sealed_use` (Compiler-owned
delivery value cannot be authored or exposed). They belong to a job
delivery descriptor, which the language doesn't have.

## Command-line errors
<!-- topic: command-line-errors -->

These are the errors about the command line itself: a command, an action
or a flag Jadpo doesn't have, or an argument or a value a command can't
use. Each names what the command takes, and its page shows a run. The
rows for `schema`, and the `watch` rows other than `cli.watch_arguments`
and `cli.watch_timed_out`, belong to commands not built yet, or that
other commands replace.

| Rule | Raised by | What it means |
|---|---|---|
| `cli.acceptance_arguments` | `acceptance` | A `jadpo acceptance` command names no action, one it doesn't have, or no purpose for `new` |
| `cli.ai_arguments` | `ai` | A `jadpo ai` command names no action, one it doesn't have, or a prompt the project doesn't declare |
| `cli.analytics_arguments` | `analytics` | A `jadpo analytics` command names something it can't show, or is run in an app that keeps no analytics |
| `cli.api_arguments` | `api` | A `jadpo api` command names no action, one it doesn't have, or more than `update` |
| `cli.approval_arguments` | `approval` | A `jadpo approval` command is given an argument it doesn't take, names a `--before` git doesn't know, or has nothing to compare with |
| `cli.batches_arguments` | `batches` | A `jadpo batches` command names an action it doesn't have, no id or an id no batch run has, or a state or page it doesn't list |
| `cli.build_arguments` | `build` | A `jadpo build` command names a deployable the app doesn't have, or more than one |
| `cli.call_arguments` | `call` | A `jadpo call` command names no query or action, one the project doesn't declare, input that isn't a JSON object, or a user `--as` can't sign in as |
| `cli.calls_arguments` | `calls` | A `jadpo calls` command names an action it doesn't have, a call the log doesn't hold, or an answer without its operation |
| `cli.check_arguments` | `check` | A `jadpo check` command names a path that isn't there or isn't a `.jadpo` file, or a `--before` git doesn't know |
| `cli.ci_arguments` | `ci` | A `jadpo ci` command names an action other than `init`, or `init` names no host or one it doesn't write for |
| `cli.client_arguments` | `client` | A `jadpo client` command names no language or one it doesn't write, no app or API to read, or no `--out` folder, or one holding files no client wrote |
| `cli.completions_arguments` | `completions` | A `jadpo completions` command names no shell, or one Jadpo writes no completions for |
| `cli.config_arguments` | `config` | A `jadpo config` command names no action, an action it doesn't have, a setting `config.jadpo` doesn't declare, or a program `config push` can't store values for |
| `cli.config_generate_refused` | `config` | A new key would be written where a person could read it, by `jadpo config generate`, or `--generate` would replace a key already set |
| `cli.config_prompt_failed` | `config` | Nothing was typed at the prompt of `jadpo config set` or `jadpo config push`, or the terminal couldn't hide what you type there |
| `cli.config_push_failed` | `config` | Wrangler couldn't be run for `jadpo config push`, or couldn't list the Worker's secrets or store the values typed |
| `cli.config_reset_refused` | `config` | A `jadpo config push --reset` would replace the key sealed fields are read with while the Worker holds no `_PREVIOUS` key to read them by |
| `cli.config_rotation_unavailable` | `config` | The sealed rows `jadpo config rotation` counts couldn't be counted, because their database can't be reached or has no table for them yet |
| `cli.config_tty_required` | `config` | You ran `jadpo config set`, or `jadpo config push` with values to ask for, where there is no terminal to type them at, such as from a coding agent or a script |
| `cli.console_arguments` | `console` | A `jadpo console` command is given an argument, which it doesn't take |
| `cli.declines_arguments` | `declines` | A `jadpo declines` command names no action, one it doesn't have, or a rule or path that isn't the project's |
| `cli.deliveries_arguments` | `deliveries` | A `jadpo deliveries` command names an action it doesn't have, no id for one that needs it, or a state or page it doesn't list |
| `cli.dev_arguments` | `dev` | A `jadpo dev` command names an action it doesn't have, `token` without a user's id, or a `--url` the project's several stores can't share |
| `cli.dev_port_invalid` | `dev` | A `jadpo dev --port` flag holds something other than a whole number from 0 to 65535 |
| `cli.dev_start_failed` | `dev` | The app couldn't start under `jadpo dev`, usually because another program is using its port, it has no database to run on, or a connection would call a provider's live API |
| `cli.domain_arguments` | `domain` | A `jadpo domain` command names a move it doesn't make, a domain the project doesn't have, a new name that is taken or isn't one, or a split or merge the domains can't take |
| `cli.email_arguments` | `email` | A `jadpo email` command names an action it doesn't have, or a mail or link the dev inbox doesn't hold |
| `cli.experiments_arguments` | `experiments` | A `jadpo experiments` command names something that isn't an experiment, or asks for something it doesn't do |
| `cli.explain_arguments` | `explain` | A `jadpo explain` command is given an argument, which it doesn't take |
| `cli.fix_arguments` | `fix` | A `jadpo fix` command names a declaration with nothing to fix, or a fix it doesn't have |
| `cli.flags_arguments` | `flags` | A `jadpo flags` command names an action it doesn't have, a flag the project doesn't declare, or a value, user or share the flag can't take |
| `cli.fmt_arguments` | `fmt` | A `jadpo fmt` command names a path that isn't there or isn't a `.jadpo` file |
| `cli.help_arguments` | `help` | A `jadpo help` command names more than one command or rule, or a topic the docs don't have |
| `cli.impact_arguments` | `impact` | A `jadpo impact` command names no declaration, one the project doesn't have, or a name two domains share |
| `cli.incident_arguments` | `incident` | A `jadpo incident` command is given more than one file, one it can't read, or nothing where there is no terminal to give text at |
| `cli.incident_invalid` | `incident` | The log text `jadpo incident` was given holds no deployable's `operation.failed` or `failure.rejected` event |
| `cli.inspect_arguments` | `inspect` | A `jadpo inspect` command names a declaration the project doesn't have, or a name two domains share |
| `cli.logs_arguments` | `logs` | A `jadpo logs` command is given something it doesn't take, or a filter or level it can't read |
| `cli.lsp_arguments` | `lsp` | A `jadpo lsp` command is given an argument, which it doesn't take |
| `cli.manifest_arguments` | `manifest` | A `jadpo manifest` command names no action, one it doesn't have, a deployable the app doesn't declare, or no address to check |
| `cli.metrics_arguments` | `metrics` | A `jadpo metrics` command is given something it doesn't take, or a filter it can't read |
| `cli.migrate_arguments` | `migrate` | A `jadpo migrate` command names no action, one it doesn't have, a purpose for an action that takes none, a `--drop` of what isn't retired, or a `--drop` of the flags' tables while a flag is declared |
| `cli.new_arguments` | `new` | A `jadpo new` command names no project, more than one, or a `--ci` host it doesn't write for |
| `cli.package_arguments` | `package` | A `jadpo package` command names no action, one it doesn't have, or a package the project doesn't hold |
| `cli.package_not_openapi` | `package import` | A file given to `jadpo package import` is JSON but not an OpenAPI 3.0 or 3.1 document |
| `cli.package_unreadable` | `package import` | A file given to `jadpo package import` isn't there, can't be read, or isn't JSON |
| `cli.pages_arguments` | `pages` | A `jadpo pages` command names something other than `check` or `android`, an address that isn't one of the app's pages, a user `--as` can't sign in as, or a `--site` no app can be of |
| `cli.presentation_arguments` | any command | A `--color` flag holds something other than `auto`, `always` or `never`, or nothing |
| `cli.privacy_arguments` | `privacy` | A `jadpo privacy` command names an action it doesn't have, or a state or page `requests` doesn't list |
| `cli.project_required` | any command | Command requires a project path |
| `cli.records_arguments` | `records` | A `jadpo records` command names an action other than `update` |
| `cli.rename_arguments` | `rename` | A `jadpo rename` command names a declaration or field the project doesn't have, one it doesn't rename, or a new name that is taken or isn't one |
| `cli.review_arguments` | `review` | A `jadpo review` command names no pull request, or one no remote of this repository has an address for |
| `cli.routes_arguments` | `routes` | A `jadpo routes` command is given an argument, which it doesn't take |
| `cli.runs_arguments` | `runs` | A `jadpo runs` command names an action other than `unfinished`, or leaves out its `--build` |
| `cli.schedules_arguments` | `schedules` | A `jadpo schedules` command names an action it doesn't have, or a schedule the project doesn't declare |
| `cli.schema_command_required` | `schema` | Schema command requires a subcommand |
| `cli.schema_decision_arguments` | `schema` | Schema decision command has invalid arguments |
| `cli.schema_diff_arguments` | `schema` | Schema diff command has invalid arguments |
| `cli.schema_index_accept_arguments` | `schema` | Index acceptance requires a recommendation path |
| `cli.schema_plan_arguments` | `schema` | Schema plan command has invalid arguments |
| `cli.schema_rename_arguments` | `schema` | Schema rename command has invalid arguments |
| `cli.schema_snapshot_arguments` | `schema` | Schema snapshot command requires an output path |
| `cli.schema_sql_arguments` | `schema` | Schema SQL command has invalid arguments |
| `cli.search_arguments` | `search` | A `jadpo search` command names no action or one it doesn't have, or an entity the project doesn't declare or doesn't search in an engine |
| `cli.seed_arguments` | `seed` | A `jadpo seed` command names no seed, one the project doesn't have, or more than one |
| `cli.services_arguments` | `services` | A `jadpo services` command names an action it doesn't have, a service the app doesn't run, or an option its action doesn't take |
| `cli.signal_handler_failed` | `dev` | SIGTERM and ctrl-c couldn't be watched, so `jadpo dev` runs without them, and a signal ends it at once |
| `cli.sql_arguments` | `sql` | A `jadpo sql` command names no query or action, one the project doesn't declare, or an action that writes nothing |
| `cli.sql_explain_unavailable` | `sql --explain` | A `jadpo sql --explain` command can't make the disposable database it plans a query's statements on |
| `cli.suggest_arguments` | `suggest` | A `jadpo suggest` command names an action it doesn't have, or a suggestion the last scan didn't find |
| `cli.test_arguments` | `test` | A `jadpo test` command names a path that isn't there, or a seed, a kind or a `--name` it can't use, or asks for `--affected` with nothing to compare with or `--interactive` where it can't open |
| `cli.toolchain_arguments` | `toolchain` | A `jadpo toolchain` command names an action it doesn't have, or a release that isn't kept |
| `cli.traces_arguments` | `traces` | A `jadpo traces` command is given something it doesn't take, or a filter it can't read |
| `cli.translations_arguments` | `translations` | A `jadpo translations` command names no action, one it doesn't have, or a locale the project doesn't translate into |
| `cli.unknown_command` | any command | A `jadpo` command line starts with a command Jadpo doesn't have, or asks `jadpo help` about a command or rule it doesn't have |
| `cli.unknown_flag` | any command | A `jadpo` command line has a flag the command doesn't take |
| `cli.unknown_schema_command` | `schema` | Unknown schema subcommand |
| `cli.version_arguments` | `version` | A `jadpo version` command is given an argument, which it doesn't take |
| `cli.watch_arguments` | `watch` | A `jadpo watch` command names a kind of code it can't watch, or a route, action, query, subscriber, schedule, provider operation, domain or file the project doesn't have |
| `cli.watch_input_read_failed` | `watch` | Watched project inputs could not be read |
| `cli.watch_output_failed` | `watch` | Watch lifecycle event could not be written |
| `cli.watch_timed_out` | `watch` | A `jadpo watch` command's `--timeout` passed before `jadpo dev` ran what it watches as often as it waited for |
| `cli.verifier_start_failed` | `package verify` | The verifier won't start, for want of its credential or a sandbox to run packages in, or because it can't listen |
| `cli.why_arguments` | `why` | A `jadpo why` command names nothing to explain, an id nothing kept, an entity or schedule the project doesn't declare, a production log that doesn't hold the request, or more than one thing |
| `review.fetch_failed` | `review` | The pull request `jadpo review` names couldn't be fetched, or its remote has none of that number |
| `review.link_outside` | `review` | A pull request's `jadpo.lock` links a package to a folder outside the pull request, which its review would read |
| `review.not_written` | `review` | No report could be written for a pull request: its source has errors, it removes the project, or its base's release writes no review page |
| `review.worktree_changed` | `review` | The worktree an earlier `jadpo review` of this pull request made holds edits or commits made since |

## Database command errors
<!-- topic: database-command-errors -->

These are the errors of the commands that reach a database: applying
migrations, seeding, and reading or acting on background work. Each
needs a database the command can reach, so their pages show a run
against one.

| Rule | Raised by | What it means |
|---|---|---|
| `ai.usage_unavailable` | `ai usage` | The app's AI usage couldn't be read from its database, because it can't be reached or has no table for it yet |
| `analytics.unavailable` | `analytics` | The app's analytics couldn't be read from its database, because it can't be reached or has no table for them yet |
| `batches.unavailable` | `batches` | The app's batch runs couldn't be read or cancelled in their database, because it can't be reached or has no table for them yet |
| `call.production_refused` | `call` | A query or action was run with `jadpo call` against a database that isn't on this machine, which may be production |
| `call.unavailable` | `call` | The database `jadpo call` runs against couldn't be reached or has migrations not yet applied, so nothing was run |
| `deliveries.not_found` | `deliveries` | The id given to `jadpo deliveries` matches no delivery or schedule run in the database |
| `deliveries.unavailable` | `deliveries` | The app's deliveries couldn't be read from their database, because it can't be reached or has no table for them yet |
| `deliveries.wrong_state` | `deliveries` | A delivery or schedule run was asked to do something its state rules out, such as cancelling one that has already failed |
| `flags.unavailable` | `flags` | The flags' state couldn't be read or changed in their database, because it can't be reached, has no table for them yet, or changed while the command ran |
| `migration.apply_failed` | `migrate apply`, `seed`, `dev`, `test` | Applying the project's migrations to a database stopped at a step that failed |
| `migration.drop_not_accepted` | `check`, `build`, `migrate apply`, `seed`, `dev` | A migration removes data, and no acceptance in the project says a person agreed to it |
| `migration.extension_missing` | `migrate apply`, `seed`, `dev`, `test` | The project's migrations need a PostgreSQL extension, such as pgvector, that the database server doesn't offer or preload, or that the role applying them can't create |
| `migration.extension_outdated` | `migrate apply`, `seed`, `dev`, `test` | The database server's PostgreSQL extension, such as pgvector, is older than the project's migrations and queries need |
| `migration.store_diverged` | `migrate apply`, `seed`, `dev` | The migrations a database has applied don't match the project's: one has changed since it ran, the project doesn't have one, or one comes out of order |
| `pages.app_not_written` | `pages android` | You ran `jadpo pages android`, and writing the app's project into `build/android` failed |
| `pages.axe_unavailable` | `pages check` | The copy of axe-core that `jadpo pages check` checks accessibility with couldn't be fetched or read |
| `pages.check_failed` | `pages check` | One of the app's pages is slow to load, or can't be used by everyone |
| `pages.no_browser` | `pages check` | The app's pages couldn't be checked, because this machine has no Chrome to open them in |
| `pages.production_refused` | `pages check` | The app's pages were to be checked with a database that isn't on this machine, which may be production |
| `pages.unavailable` | `pages check` | The database the app's pages are checked with couldn't be reached or has migrations not yet applied, or the browser stopped |
| `privacy.unavailable` | `privacy` | The app's data requests couldn't be read from their database, because it can't be reached or has no table for them yet |
| `runs.unavailable` | `runs unfinished` | The app's unfinished runs couldn't be read from their database, because it can't be reached or has no table for them yet |
| `schedules.lease_held` | `schedules run`, `deliveries retry` | A schedule was run by hand while another run of it still holds its lease, so it wasn't run again |
| `schedules.no_tick` | `schedules run`, `deliveries retry` | A schedule was run by hand against a deployment, and no tick of the app picked the run up in time, so nothing ran |
| `schedules.run_failed` | `schedules run`, `deliveries retry` | A schedule run by hand ended in a failure, or its run on the app never ended |
| `schedules.unavailable` | `schedules`, `deliveries retry`, `why` | The app's schedules couldn't be read from their database, because it can't be reached or has no table for them yet |
| `search.reindex_failed` | `search reindex` | An entity's index couldn't be rebuilt in its engine, because nothing sets the engine's settings, the database or the engine can't be reached, or the engine refused a record |
| `seed.failed` | `seed` | A seed `jadpo seed` ran stopped at a call that failed or faulted, and the calls before it stay in the database |
| `seed.production_refused` | `seed` | A seed was run against a database that isn't on this machine, which may be production |
| `seed.unavailable` | `seed` | The database a seed runs against couldn't be reached, so nothing was run |

## What is built
<!-- topic: tooling-built -->

Each row says what is built and what is specified but not built yet.

| Feature | Status |
|---|---|
| Command help | Built: every command has `--help` with examples, `jadpo help [command]` explains one, `jadpo help <rule>` prints a rule's page offline, and `jadpo help --json` describes them all. |
| Project path | Built: every command finds the project by walking up to `app.jadpo`, so a path is optional; run from outside the project, printed paths start with the project as typed. |
| Scaffold | Built: `jadpo new <name>` writes the fixed root on this `jadpo`'s release line with its project token, the `hello` domain (one route, its action, its policy line, its API record and a route test), `AGENTS.md`, `.gitignore`, `.gitattributes` and GitHub's workflow running `jadpo ci` (`--ci gitlab` or `none` otherwise), passing `check`, `fmt --check` and `test` as written, and refuses a folder that holds anything, with `--json`. The line an app declares is checked: `application { jadpo: "X.Y" }`, with `toolchain.version_newer`, `toolchain.version_older` and `toolchain.version_invalid` ([The root](01-project-layout-and-modules.md#the-root)). |
| Which jadpo runs | Built: every `jadpo` runs the release a project's line or `jadpo.lock` pin names, kept in the cache or fetched from GitHub's releases, its archive checked against its published SHA-256 and its GitHub artifact attestation (Sigstore's verifier, with the public-good trusted root carried in the binary) before it runs, and refuses with `toolchain.version_newer` or `toolchain.version_older` when it can't; `jadpo toolchain` lists, removes, pins and unpins, and `JADPO_TOOLCHAIN=local` runs everything with the `jadpo` started. The trusted root is the one this release was built with: no TUF refresh. |
| Formatter | Built: one member per line, one blank line between declarations, and `fmt --check` counts the files it read; it keeps `use` lines at the top, sorted, fixes imports inside a project, `--layout` makes promotion moves, and it writes each file's declarations before their use, the primary declaration last. |
| Error messages | Built: one error per mistake, in the field order [Error messages](#error-messages) gives, `impact` only when it says something, edits on the next step where one exists, and help links to each error's page on the site. |
| JSON output | Built: every command takes `--json` and prints one envelope (`schemaVersion` 3) with `durationMs`, project-relative paths and `data.root`, line and column beside byte offsets, and camelCase keys, shortened unless `--full` is given; `jadpo test --json` is described in [Testing](13-testing.md) and under `testReport` in `jadpo help --json`. |
| `build/` | Built: `jadpo check` writes `build/manifest.json`, the catalogues in `build/catalogue/`, the permissions, network, provider, personal-data, schema and query reports in `build/report/`, `diagnostics/`, `inventory/`, `audit/` and `compatibility/`, and the monitoring rules in `build/monitoring/`; `jadpo test` keeps its last run in `build/test/`. |
| Commands | Partly built: each command [The `jadpo` command](#the-jadpo-command) and the topics after it describe. Not built yet: those in their "Not built yet" notes, and `incidents`. |
| `jadpo matter` and `jadpo thread` | Built: `matter fabric new` and `fabric rotate`, and `fabric show`, `devices`, `devices show`, `pair` and `remove` with `--forget` and `--yes`, `log` with `--since`, `--device`, `--by` and `--follow`, `share` with `--window`, and `simulate` on `jadpo dev`, asking the running app over its socket, `pair` the code at a hidden prompt that goes nowhere but the socket, in a folder that is the user's alone; and `thread dataset fetch`, with `--border-router`, `--stdout` and `--json`, its code at a hidden prompt too; and `thread` on its own, with `--deployable` and `--json`, which shows the radio, the network and what Jadpo announces and publishes of it as its border router, or the border routers there are ([Commands for Matter devices and Thread](#commands-for-matter-devices-and-thread)). |
| Language server | Built: diagnostics; hover, with a query's SQL and a route's full path; go to definition, from a `use` line too; find references; completion; formatting as `jadpo fmt`; quick fixes from each error's edit, promotion among them; the code actions under [Editor support](#editor-support); rename, running [`jadpo rename`](#jadpo-rename)'s code; and records' errors, outline, folding and file links. |
| VS Code extension | Built: starts `jadpo lsp`, formats on save, highlights code and records, a status item naming the `jadpo` running, "Open Generated File", and packaging and publishing on each release to the VS Code Marketplace and Open VSX, which publishes through trusted publishing. |
| Agent tools | Built: the catalogues and the similar-helper check, a declinable error; `migrate`; the agent skill, with every part [Tools for agents](#tools-for-agents) lists; `jadpo inspect`, `impact`, `rename` and `domain`; and generated CI, `jadpo ci` and `jadpo ci init`, with GitHub's weekly contract run for an app whose contract run sends through a connection, its settings named as repository secrets ([Generated CI](#generated-ci)). GitLab's file has no scheduled contract run. |
| Suggestions | Partly built: `jadpo suggest` with its eight signal kinds and taught signals, `published` asking the registry by fingerprint prefix and `function` reading the operation table, the catalogue, accepted findings, `ignore`, `found`, `share`, `suggestions { }` and the committed taught record, `share` against a fake of Jadpo HQ. Not built yet: HQ itself, so a real `share` has nowhere to go; the public registry's `POST fingerprints/query`, so until jadpo.dev serves it a scan says `registry not reached`. |
| Review and sign-off | Built: `jadpo check` judging acceptances against the default branch at its merge base, `--before`, `jadpo acceptance new` ([Acceptances](18-records-and-manifest.md#acceptances)) [`jadpo approval`](#jadpo-approval), and [`jadpo review`](#jadpo-review) for a pull request. |
| Build-only errors | Built: `jadpo build` for the one deployable an app that declares none has and for declared deployables, what a target can't run reported by `jadpo check` as `deployable.target_unsupported`; its `settings` line, and a Worker's `secrets: { required: [ ] }`, name every setting a deployable reads, its connections' included. |

## Errors

Every error this area can produce from source, with an example that
triggers it.

- [`syntax.suggestions_unknown_option`](../errors/syntax.suggestions_unknown_option.md)
- [`syntax.suggestions_duplicate_option`](../errors/syntax.suggestions_duplicate_option.md)
- [`type.suggestions_value_invalid`](../errors/type.suggestions_value_invalid.md)
- [`semantic.multiple_suggestions`](../errors/semantic.multiple_suggestions.md)
- [`deployable.invalid`](../errors/deployable.invalid.md)
- [`deployable.api_unknown`](../errors/deployable.api_unknown.md)
- [`deployable.trigger_unknown`](../errors/deployable.trigger_unknown.md)
- [`deployable.target_unknown`](../errors/deployable.target_unknown.md)
- [`deployable.empty`](../errors/deployable.empty.md)
- [`deployable.unserved`](../errors/deployable.unserved.md)
- [`deployable.settle_unrun`](../errors/deployable.settle_unrun.md)
- [`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)
