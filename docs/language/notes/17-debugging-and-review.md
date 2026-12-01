---
title: Debugging and review, design notes
area: 17
---

# Debugging and review: design notes

Why [Debugging](../17-debugging-and-review.md) is the way it is: the decisions behind it, how it fits the rest of the language and what it carried to other areas. An app author reads the area page, not this one.

## Status

Build order: mapped stacks, the timeline and `trace`, `why`, `test new
--from`, `call`, the review report's order, MCP, the console, then the
review web view. See [the roadmap](../../roadmap.md).

## Why it works this way

- **`.jadpo` lines are always on, not behind a setting.** A language whose
  generated code nobody reads must name its own lines, as Rust names a
  panic's.
- **The runtime maps frames itself** rather than relying on the host,
  because WebAssembly hosts differ in how much debug information they
  keep. Mapping in the runtime works the same under any host.
- **Breakpoints.** Rust's and WebAssembly's debug information don't map
  generated code back to a source language they didn't compile, so
  stepping through `.jadpo` isn't offered. The timeline, `jadpo why` and
  captured tests answer the same questions in a form agents can read too.
  Stepping is revisited on the Rust and WebAssembly targets.
- **Models.** The request timeline is Laravel Telescope's request view and
  Rails' development log with the query's source line, built from the
  spans area 16 already generates. The developer console takes Encore's
  local dashboard as its model. The review web view's interdiff between
  an agent's successive revisions is as Revset does it.
- **A one-shot `jadpo call` rather than a console.** Rails has
  `rails console`; Jadpo has a one-shot command, which an agent can
  script. An interactive console can come later on the same mechanism.
- **Command line first.** The console and MCP are product work, after the
  evidence they read exists. Agents that can run commands (Claude Code,
  Codex, Cursor) use `jadpo` with `--json` and `jadpo help --json`, which
  is enough for building. Production monitoring, including any hosted
  service, is later product work and stays with OpenTelemetry tools; the
  local console comes first.
- **Production in review.** No other tool has both the meaning of a change
  and per-path traffic.
- **Screens.** The screens of `jadpo traces`, `metrics` and `logs` follow
  the CLI design language and are designed with the design skills before
  they are built, as `jadpo watch`'s and `jadpo calls`' are.
- **The contract.** The evidence is the contract: `.jadpo` locations,
  build and commit identity on every event, the versioned schemas, and the
  commands `why`, `trace`, `call` and `test new --from`. The console, MCP
  server, review web view and any breakpoints are product work built on
  it. A report is not one of area 19's boundaries because it is never read
  back as data.

## Consistency with the rest of the language

- **Values never, places always.** Stacks, timelines and `why` answers follow
  area 4's log rule and area 16's span rule. The exceptions are all local
  to `jadpo dev`: the timeline kept for `test new --from`, which holds the
  full request, and the development call log and `jadpo watch`, which show
  values in full. All live in `build/dev/` on the developer's machine,
  never logged, committed or exported, and never show secrets.
- **`jadpo call` and `jadpo calls`.** One runs a query or action; the other
  lists provider calls. The names are close; `jadpo help` gives both.
- **Concealment.** `jadpo why` says a record was concealed by policy, which
  the client must never learn (area 4). It reads local evidence or logs the
  operator already has, so this reveals nothing to a client.
- **A caller from outside a route.** `jadpo call --as` makes a principal
  outside a route, which area 8 keeps out of application code. Like tests
  and seeds, it is a tool, not code, and goes through the generated
  principal.
- **Read-only screens.** Area 16 leaves background job dashboards to area
  14's commands. The console shows deliveries but acts only through those
  commands, so there is one way to change them.
- **Sign-off.** Acceptances are files owned in CODEOWNERS (area 7) and
  there are no Jadpo accounts (area 14), so the review view only reads.
- **A new folder in `build/`.** `build/dev/` and `build/review/` join area
  14's list; `build/` stays generated and uncommitted.

## Carried to later areas

| Item | Area |
|---|---|
| Compiler writes a source map; runtime logs `.jadpo` frames | 4 |
| Stable identity for actions, queries and routes, beside the schema identity registry | 5 |
| Commit recorded in the build stamp; `jadpo why`, `trace`, `call`, `test new --from`, `mcp`; `build/dev/` and `build/review/` | 14 |
| The approval report's order and format | 14 |
| Captured tests: fixtures, `fakes:`, personal fields replaced | 13 |
| The developer console and MCP server; application graph and overlays; production monitoring | Product work |
| The review web view; interdiff between agent revisions | Product work |
| Breakpoints in `.jadpo` on the Rust and WebAssembly targets | Roadmap |
| Path IDs and per-path query counts | 16 |
| Path coverage in `jadpo test`; production counts as a test input | 13 |
| What a replay recording may hold | 15 |
| `jadpo watch`, `calls`, `traces`, `metrics` and `logs`, and `jadpo dev --export-telemetry`, `--fake`, `--sandbox` and `grants add`, in the command reference | 14 |
| Unfinished multi-step runs and `diverged` deliveries as operator items, in `jadpo deliveries` | 12, 14 |
| Unverified publishers and service approvals in the approval report | 11, 18 |

## Decisions

| Topic | Decision |
|---|---|
| Logging | Carried from area 4: one structured event per failure or fault; internal values by area 4's rule; no stack for domain failures |
| Request id | Carried from area 4: every error response and every failure log carries `request_id` |
| Acceptances | Carried from area 7: breaking changes, drops, policy weakening and new domains need a person-written file in `acceptances/`, owned in CODEOWNERS |
| Reading the caller | Carried from area 8: `current_principal` in routes only |
| Permissions report | Carried from area 9: `build/report/permissions.md` and `.json`, shown in the approval review |
| `.jadpo` locations | Always `.jadpo` file and line on every target; the runtime maps its own frames; internal frames as `runtime: <component>` |
| Production incidents | Events carry build and commit; `jadpo incident` shows the line then and now, or changed, removed or split |
| Breakpoints | Not now; revisit on the Rust and WebAssembly targets |
| `jadpo why` | One command explaining policy, lifecycle, concealment, cache use and subscriber runs, ending at the responsible `.jadpo` line |
| Request timeline | Last 500 requests in `jadpo dev`; `jadpo trace <id>`; provider calls with full inputs and answers in development only |
| Tests from requests | `jadpo test new --from <request id>` writes a replay test |
| `jadpo call` | One-shot `jadpo call <name> --as <user>`, JSON in and out, local writes with `--rollback`, production refused, policy always applies |
| Developer console and MCP | Local, read-only console in `jadpo dev`; CLI first for agents; MCP later for agents without a shell, generated from the command reference, read-only, OAuth-protected |
| Review report and view | `jadpo approval` ordered decisions first; Markdown and JSON; the graph web view later; acceptances stay files |
| Review, in order | Richard, 2026-11-08: a static page opening on the decisions, with a button copying node keys and the reviewer's request; then `jadpo review <pr>`, the report from the base branch's release; then following an agent's edits; then agent adapters; a launcher only if people ask, on the scheme `jadpo-review://`. Open: whether the view stays a file once it follows edits, and whether Jadpo launches agents at all |
| Contract and order | The evidence and commands are decided; console, MCP, review view and breakpoints are product work; build order as listed under Status |
| Coverage by path | Paths run by tests, untested production paths by traffic, paths unseen for 90 days |
| Production in review | Optional production counts in the approval report |
| Production replay | Opt-in per deployment, failing requests only, personal fields replaced, recordings expire |
| Query cost of a change | Queries per path computed by the compiler in the approval report |
| Unaccepted translations | With `TranslationReview.required`, changed wording not yet accepted appears in the approval report (area 10) |
| Watching code run | `jadpo watch` on a named route, action, query, subscriber, schedule, provider operation, domain or file, optionally failures or faults only; prints inputs, outputs, what ran inside and the request id; `--once`, `--count`, `--timeout`, `--json`; development only, values in full, secrets never |
| Development call log | Provider calls faked by default, let through to the sandbox by name; every call logged with full inputs and answers in development only, its source, attempts, duration and request; `jadpo calls`, `calls show`, `calls script`, `--json` |
| Telemetry in development | Nothing exported unless `--export-telemetry`; `jadpo traces`, `metrics` and `logs`, filterable by route, action, domain, path, failure and slowness, `--follow`, `--json` |
| How `jadpo traces`, `metrics` and `logs` read (chunk O1; 2026-11-14) | Each reads the OTLP payloads `jadpo dev` keeps, the same bytes a collector is sent, rather than a format of its own. Their filters choose requests, and a metric or a log is shown with its request: a log by the trace it is tied to or the request id it names. `jadpo metrics` adds up each series, a histogram as its mean, a counter as its total and a gauge as its last value; `jadpo logs` takes `--level`. `--follow` prints the rows that arrive, polling the files, and `jadpo metrics --follow` adds them up again. The screens are `jadpo calls`' list: a table, a footer and one hint |
| How the request timeline is kept and read (chunk E0; 2026-11-27) | Built from the spans area 16 already records, with what `jadpo dev`'s host keeps beside them, its transactions wrapped as they begin so neither executor adds anything: each statement under the span it ran in, with its SQL and its parameters by area 4's log rule, each transaction's end, each event the outbox was written, the caller and the failure that ended it with where it was raised. One document a line in `build/dev/timelines.jsonl`, the last 500, `schemaVersion` 1; each attempt at a delivery in `build/dev/deliveries.jsonl`, joined to its request by its trace's id; each provider call joined from the call log by request. A statement's parameters carry only their SQL types, so an enum's variant is hashed as text is, which shows less, never more. The runtime's own statements (an idempotency key, the outbox) stay in the document but off the screen. `jadpo trace <id>` takes any start of a request's id or of its trace's id, so a caught mail's trace leads to its request; the inbox page and `jadpo email show` name the command rather than link to a page, which the console will have. A request is flagged for more than one statement its reads sent, an include's counting, or for a query the query report finds no index for; writes aren't counted, as in the query report. `--keep-failed` keeps a failed test's timeline, the same document with the test's name, in `build/test/traces/t-<8 hex>.json`, the newest 500, its report's `trace` line naming it. The screen: the headline, then the route and each span nested as it ran at the grid's columns, a statement and its parameters muted under its read or write, cut to fit with `--full` giving them whole, only a failure and its place in the failure colour, then the outcome line and a `then` line per subscriber run, and one hint when anything was cut |
| How `jadpo why` reads its answers (chunk E0b; decided by Richard, who accepted Claude's recommendation, 2026-11-27) | Each form reads what `jadpo dev` keeps, the compiler's view of the project now and the local database, and says what it can't tell rather than guess. The timeline keeps three more things for it, which neither executor adds: whether policy concealed the record a not-found failure was raised for (area 4's `concealed_by`), each event's outbox id, and what a cache did for each display read (served, with the copy's age; no copy; cleared; skipped for a newer revision; a secret argument; or no answer), which a test's record keeps too, so the differential holds both executors to it; each delivery attempt keeps its event's outbox id and its failure's code. The caller is kept as they sign in, since a request's caller is cleared before its timeline is handed on. An event's id is `evt_` and the last 8 hex digits of its outbox id, a delivery's the last 8 `jadpo deliveries` shows, a record's and a request's any start. A record is read without policy, its fields and whether `visible:` holds, and each grant of the list its read, change or delete needs is checked against them and the caller: a field against the caller's id, a role against the memberships the caller holds where the record's reference points, the tenant against the caller's memberships, `Access.*` against whether the caller signed in; a role's `requires:` can't be judged, since how the caller signed in isn't kept, and is said so. An event's answer lists each subscriber that listens for it, with its attempts, then the other subscribers of its domain and what each listens for, each line ending with its `on:`; the page's third and fourth examples gained their places, as every answer ends with one. The screen: the headline in bold, the answer, each check with its facts from column 28 (a subscriber's from 22) and its verdict, then the place under its label |
| How a captured test is written (chunk E0c; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | `jadpo dev` keeps what a replay needs apart from the timeline, which stays hashed: one document a line in `build/dev/requests.jsonl`, the last 500 as the timelines are, created readable by its owner alone, each value tagged with its kind, a secret as only its type. The runtime keeps it beside the timeline, so neither executor adds anything: the route's placeholders and input as they were read, with the clock then; each record a read gave, by the table its statement reads, at most 200; and each provider call's answer, a value or the code of the condition it gave. A read's output is taken as its entity's record by its fields of the same names; a field no read gave, such as the owner a policy checks in its statement, is filled from the local database when `test new` runs (the one `jadpo dev` keeps, or `--url`'s), as is the caller's record, which no read gives. Each record is a fixture of its own in the route's domain, `captured_<entity>_<n>` numbered after those there, returning what `make.<Entity>` builds (the caller a `Principal.user`) and taking the records it refers to, so the test calls them in order and sends the request `as:` the caller; a fixture for an entity another domain keeps private goes in that domain, `public`. Personal fields are left out of a builder, which makes its own, and given generated values in an input or a fake's answer: an `Email` `person-<n>@example.test`, a `PhoneNumber` from the drama range, a name `Person <n>`, text cut or filled to its lengths; text with a `pattern:` can't be made and is left for the reader with a comment. The test's sentence is the route and its answer (`POST /todos/{todo_id}/complete answers 409 todo_mutation_conflict`), the request's id added when the file holds it already; its doc line names the request; it asserts the status and the code, `none` on success, under an `// observed:` line, not the body, whose ids differ on a replay. A test file beside the route gains the test, its `use` lines joined. What the files don't check for is printed as `jadpo check` prints it, and the command fails. `--from-event` reads the first `failure.rejected` or `operation.failed` line naming a route, its status from the failure's kind, its placeholders from the internal fields of the same name logged as values (never a hash), the rest made up, and says in comments that the records, and the caller when the route needs one, are the reader's |
| How `jadpo call` runs (chunk E0d; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | The runtime's `call` module runs it with either executor; the CLI runs it in the interpreter, as `jadpo dev` and `jadpo seed` do. Its plan, built for it alone, numbers each query's and action's parameters and result in the JSON table, so `--input` is read and the answer written by the codecs a request's body and a route's output use; `--input` is one object of the parameters by name, a missing nullable one `none`, a missing other one `required`, an unknown member `unknown_field`, answered 422 `invalid_input` without running. `--as <user id>` reads the user's record through its entity's `get` without policy, in a context of its own so the look-up isn't in the timeline, and makes the caller as `Principal.user(user)` does, signed in by magic link with one factor, as a test's `as:` is; a user the lifecycle hides can't be called as. A `Principal` parameter is the caller. Without `--as` the caller isn't signed in, and policy applies, unlike a seed's call with no caller. An action runs in a boundary of its own; a query is read as a route's display read is. `--rollback` is a context flag the action boundary reads: the action runs up to its commit, outbox written, and rolls back there, in Redis and the database alike; a query has nothing to roll back. A value is written as JSON on stdout; a failure is the route's envelope with its status from its kind, exit 1; a fault is `internal_fault`. `rolled back`, and a failure's headline with `jadpo why <id>` as its hint, go to stderr, so stdout stays the document; `--json` gives the request id, caller, status, code, output or error and `rolledBack`. The database is found as `jadpo seed` finds it, every one must be on this machine (`call.production_refused`, no flag skips it), and one with migrations pending is refused (`call.unavailable`) rather than migrated. Each call's timeline joins `build/dev/timelines.jsonl` with a `req_` id and a `call` member naming it, which `jadpo trace` heads `call <name>`; a committed action's deliveries run before the command ends |
| How a stack is mapped and `jadpo incident` explains an event (chunk E0e; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | The source map is the frame table the plan gives both executors, a static array in compiled code, so the runtime maps a frame the same on native and WebAssembly and nothing depends on debug information. A request's `operation.failed` lists the fault's frames innermost first and then its route's, `<file>:<line>  route POST /orders`, the line the route is declared on; a run of one frame is one with `(N times)`, and past 40 the middle is `… N more frames`. A runtime frame comes from the fault's kind, not from tagging each place the runtime raises one: `runtime: store` for a store that refused, `runtime: provider calls` for an answer that couldn't be read, `runtime: steps` for a rerun that diverged, and `runtime: requests` for a fault with no frame of the app's; every other fault happened at the app's line. Each host's panic hook logs `runtime.panicked` with one frame named from the panic's Rust file (a runtime module by its name, another Jadpo crate's as `crate/module`, the generated crates as `compiled program`, Rust's library as `rust std`, a package by its name), never the file, the line or the message, which may hold a value. `jadpo incident` reads at most 64 MB, finds `operation.failed` and `failure.rejected` objects wherever they sit (a line, after a prefix, nested in a platform's record, as a JSON string, or escaped in a line that isn't JSON), at most 10,000, each once, and keeps from each only values of the runtime's form (a build id, a hex commit, a version, a project-relative `.jadpo` path of plain parts and a line, a label of a known kind in printable ASCII, a word for a code), so no escape sequence reaches the terminal and nothing reaches git but a commit's hex name and a project path; what it prints of a file is cleaned of control characters too. It keeps one event a request, a fault before a failure, and groups requests by kind, code, place, route, build and commit, ten places shown before `--full`, three requests a place. Each commit is built once with this compiler from `git` (`before::tree`), judged on the commit's day, its deployables' build ids worked out as `jadpo build` does without rustc, and kept in `build/incident/<commit>.json`; the build matches, differs, came from another version, a modified tree, no commit, or a commit the repository doesn't hold, and only the first two are followed. The event's innermost `.jadpo` frame names the declaration of that build containing its line, of its kind, preferring its name; its node's id, the key, finds it in today's manifest. Unchanged means the same lines once the old name is replaced by the new; otherwise the line is followed by the lines the two share in order (their longest common subsequence), `changed` counts the commits since by `git log -L` on the declaration's lines and says when the working tree changes it, and a line that changed itself points at the declaration's first line and says so. `split` is a line that left the declaration for exactly one callable new since, its text at least 8 characters; `removed` is no node with the key. A rename is said beside the place, and a move only when the folder differs, since a declaration's file follows its name. The screen: the headline (`fault` or `failed`, the code and the label), `runtime` when the fault is Jadpo's, `build` with the check in one line when it matches and on a second when it doesn't, `then` with the line and one either side from the commit, underlined with the code, `now` and its state, `path` from the route by name, the requests, and `jadpo test new --from-event` as the hint |
| How path coverage is counted (chunk E1b; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | A path is a request's: each route test's request keeps its path, its status and its code, and the run counts each route and key once, with the tests that took it, by route and then by number. The tests the compiler generates for a route take none, since their answers are given in place of what the route runs. The footer counts them (`3 paths`), a passing run staying one line; `--full` lists them under each route, which is how the design language gives back what a screen leaves out, rather than a flag of its own; `--json` counts them in `counts.paths` and `--full` lists them in `paths`. Production counts as an input, the untested production paths and the 90-day candidates for removal wait for production counts in review, which reads the same input |
| How a deployment records its failing requests (chunk E1b; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | By `JADPO_RECORD_FAILING_REQUESTS=true` in the deployment's environment, read once by each worker, so staging can record while production doesn't, as "a deployment can opt in" says; over a field in source, which would hold for every deployment of the app. A recording is one `request.recorded` log event, so it goes wherever the deployment's logs go and expires as they do, with or without a `telemetry:` section. It is kept for a request a route answered with a failure its code raised, a fault or a 5xx the runtime gave, beside its `failure.rejected` or `operation.failed`: `request_id`, `route`, `status`, `code`, `path`, `path_key`, and a `recording` holding `jadpo dev`'s kept request's values (clock, caller, placeholders, input, at most 200 records, provider answers) and the random bytes the request drew, in base64. The plan gives each type's fields holding personal data, marked or of a standard type that is, and each route's such placeholders (`RouteTable::personal`), each kept as `{ "personal": <the log's keyed hash> }`; a secret as its type; the bytes a credential or nonce is made of are never on the tape |
| How `jadpo replay` runs (chunk E1b; decided by Richard, who accepted Claude's recommendation, 2026-11-30) | It writes the route test `jadpo test new --from` writes, from the recording, and runs it with `jadpo test`'s runner on the interpreter with the test beside the project's files, never saving it nor the run's record: records made through builders in the run's throwaway database, provider answers as `fakes:`, the recorded clock, and the recorded random bytes drawn from once the request's route is found, so fixtures draw as any test's. Each keyed hash gets one generated value of its field's type, so data the request compared stays equal. The results are the status, the code and the path's key: the same three are `✓ replayed` and exit 0; any difference is `replay.differed`, exit 1, naming what differs and the commit to replay on. A log is a file or standard input, one JSON event a line, words before it passed over; several recordings need `--request`, any start of an id. Mistakes are `cli.replay_arguments` |
| Packages in the approval report | Unverified third-party packages from git, new or changed service images, outbound grants for services, connections that cannot erase and fail-open bot checks need a person's acceptance |
