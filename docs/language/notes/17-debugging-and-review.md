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
| The review web view (built, chunk U1); interdiff between agent revisions | Product work |
| Breakpoints in `.jadpo` on the Rust and WebAssembly targets | Roadmap |
| Path IDs and per-path query counts | 16 |
| Path coverage in `jadpo test`; production counts as a test input | 13 |
| What a replay recording may hold | 15 |
| `jadpo watch`, `calls`, `traces`, `metrics` and `logs`, and `jadpo dev --export-telemetry`, `--fake`, `--sandbox` and `grants add`, in the command reference | 14 |
| Unfinished multi-step runs and `diverged` deliveries as operator items, in `jadpo deliveries` | 12, 14 |
| Unverified publishers and service approvals in the approval report | 11, 18 |

## How the review web view was designed (chunk U1)

Planned and designed by Claude at Richard's request, 2026-11-29, in his
place: he had kept U1's plan and design for himself, then handed both over
("it needs to be absolutely perfect"). Who it is for: a developer reviewing a
change a coding agent wrote to their app, often against time, who must find
the decisions only they can make, judge each from what changed and the path
that makes it true, and trust what they skip. It was shaped with the design
skills in `.agents/skills/`: seven structures ranked, three dealt by the
skills' roll (the walk, a dossier with places in the margin, lanes by
caller), the walk built, then two independent reviews (a design critique and
an audit of the rendered page in a browser) and one round of fixes. A
review of the first build's screenshots held the flow chart below the bar
the walk set, so the chart had a critique and audit of its own and was
rebuilt in one batch: the rows for the flow chart, its marks, lighting it
and names are that rebuild's.

| Decision | Chosen | Rejected, and why |
|---|---|---|
| Structure | A walk through the report's order: a route down the side, then a stop per decision and one each for newly reachable code, the flow chart, the other behaviour and the source, `j` and `k` between them | A dashboard of counts (hides what needs a person behind numbers); the chart as the page (decisions are sentences first); a pull request's file view with decisions as comments (a line diff is what hides reach); lanes by caller (API, package and event decisions have no caller, and the order is the report's); one decision at a time with no overview (the area page opens on all of them) |
| What it is | One file, drawn by its script from the report's JSON carried in it, the same JSON as `approval.json` | Markup written in Rust (a second renderer of one report); a local server (U3 decides that); anything fetched (it must open offline, from a pull request's checks) |
| Safety | Inline style and script pinned by SHA-256 in a strict policy with Trusted Types, text nodes only, the data block's `<`, `>` and `&` escaped, invisible and direction-changing characters shown as marks | Escaping alone (one slip is a script); a nonce (a file has nothing to keep it secret); framing the code (still markup) |
| Source | Every file the report names, now and at the base, in the page, shown beside it as now, before or the lines that changed; VS Code offered only where `jadpo approval` wrote the page | Links to files (browsers download unknown types); links to the git host (no host or head commit the source decides, and an artifact has no tree); an editor link everywhere (only true in place) |
| The graph | `graph` in the report's JSON: each node a change, a path or newly reached code touches, and one step around each, with edges and what the change did to them | The page reading the manifest (two files to keep in step); the whole app (too large); working neighbours out in the page (the compiler already has them) |
| Flow chart | Four columns inside the page's reading column, callers to data and types; lines for what runs, calls, reads, writes, emits and hears what, run down the gutters between the columns and through the gaps between declarations (`review_page/route.js`, whose tests check across random charts that no line passes over a declaration), each with an arrowhead where it arrives and spread along the side it meets; columns ordered so each declaration sits near its callers; a decision's paths lit on demand, everything else stepping back by colour; a frame too narrow for the columns, a phone's or one beside the source, makes it a list per column naming where each declaration leads | Lines straight from box to box (they ran under the declarations between, seeming to join them); a chart wider than the reading column (half in it and half out); a full-bleed band (a third ground, and still too narrow beside the source); five columns (didn't fit beside the route); uses edges (a tangle); every path always violet (the colour stopped meaning anything); a zoomable canvas (no text a screen reader can read) |
| The chart's marks | Each declaration names the decisions whose paths run through it, `◆ 3` waiting and `✓ 2` accepted, as the decision rows above the chart mark them, and a key before the chart says what every mark and line means | A count, `◆ 2` (it read as decision 2, and ◆ said "waiting" of an accepted decision); a key under the chart (out of sight) |
| Lighting the chart | A row per decision with its mark, number and sentence; a line above the chart, kept two lines high so lighting never moves the chart, saying how to use it, what a lit decision's paths run through and which decision takes the same path, or a lit declaration's connections, source and select toggle; on a list, a lit decision shows only its path and a lit declaration opens its details under itself; pointing at a declaration previews its connections only while nothing is lit; the arrows move between declarations and `esc` puts out what is lit | Bare numbered chips (which decision is 3?); a caption pinned over the chart (it hid declarations); details under a long list (off the screen) |
| Names | A name wraps only after a dot or before a slash, a route's method kept with its path; in the chart, one too long for its declaration ends in an ellipsis and shows whole when pointed at or focused, and in the line above | Breaking at underscores (`overdue_` / `candidates`); breaking anywhere (a name read as two) |
| What surrounds a path | Per step, by verb, what else reaches it and what it reaches; a type's fields as what it carries, other uses of fields left out | Every edge (a callable's fields are how it filters, which drowned the rest) |
| The copy | The page's own words, the reviewer's request, keys (area 18) and acceptance entries of the compiler's form, checked in `review_page/request.js`, whose tests run in Node; the exact text shown before copying; each toggle says `select`, then `selected` | Sentences, reasons, descriptions or paths (written in the change); a test's key, which holds its sentence; bare checkboxes, which read as "seen" on an approval page |
| Accepting | Each decision gives its entry and `jadpo acceptance new <purpose>`, copied without the placeholder, saying it drafts every waiting change so a reviewer keeps the lines they accept; the page never writes an acceptance | A draft acceptance per decision, or a button that records one (acceptances stay files, approved on the git host) |
| The close | The CLI's own `◆ decision` block: an `ask` per decision waiting, a `reason` per one missing its reason, the `accept` entries and `next` | A summary of counts (a checklist ends a review better) |
| Look | The CLI design language's tokens and symbols, drawn; the dev inbox's grounds, solid; system sans for sentences and mono for names; `›` where the reader is; colour only for meaning, code set apart by weight, a diff's faint washes the one fill; light and dark by the system, kept per viewer | A palette of its own; web fonts (a request); coloured syntax (colour already means added, removed, a decision); glass panels and a coloured side stripe on the linked line (decoration) |
| A source with errors | A page saying no report was written, with the errors; the Markdown and JSON an earlier run wrote removed | Leaving them (a reviewer could act on a report of other source); keeping the last good one, marked (U3) |
| Publishing | The run's artifact from the existing workflow, no secret, nothing hosted; this repository's docs job publishes the golden todo's page on each pull request | Pages or another host (a place to keep and secure); a bot commenting on the pull request (a token that writes) |
| Keys | `j` `k` walk, `o` source, `x` select, `r` request, `c` copy, `/` filter, `?` keys, `esc` close; in the flow chart the arrows move between declarations; never animated | Arrows to walk (they scroll the page); `a` (the CLI's run all) |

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
| Packages in the approval report | Unverified third-party packages from git, new or changed service images, outbound grants for services, connections that cannot erase and fail-open bot checks need a person's acceptance |
| The review web view (chunk U1; 2026-11-29) | Planned and designed by Claude at Richard's request: `build/review/approval.html`, a walk through the report's order drawn from its JSON, with the change's graph and the source of every file it names, a copy of keys, entries and the reviewer's words only, and the page a source with errors leaves; see "How the review web view was designed" above |
