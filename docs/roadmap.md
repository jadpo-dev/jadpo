# Jadpo roadmap

The only list of outstanding work, in order, one chunk per session. A
finished chunk is deleted: what it built is on the
[area pages](language/README.md) and in
[compiler-runtime](compiler-runtime.md), and its text is in git history. A
dependency that is no longer here is done. Language decisions go on the area
pages and process rules in [AGENTS.md](../AGENTS.md), never here.

## How a session works

Saying **"continue the roadmap"** starts this routine. It runs unattended
and ends with one report of what was merged and anything that needs a
maintainer. The [working rules](../AGENTS.md#working-rules) hold throughout.

1. Take the first chunk below that isn't parked or waiting on something. Skip
   one another session is on: it has an open pull request, or a branch named
   `chunk-<number>` pushed in the last three hours. Say in one line which
   chunk is next and its tag, then carry on without waiting. A chunk marked
   **needs a maintainer** stops for one at the point it names; every other
   chunk runs unattended.
2. Start a subagent to build it, with exactly the model and effort in the
   chunk's tag (`opus · high`), whatever the session itself runs on; this
   page authorises that. The session plans, reviews the result and merges.
3. Read the chunk's area pages, list the examples and errors it must make
   pass, and write those as failing tests first. Build until its "Done when"
   holds and the gate passes.
4. Open a pull request from a branch named `chunk-<number>` that also deletes
   the chunk from this page and writes what it built, with every decision and
   measurement worth keeping, in compiler-runtime and the area pages. Merge
   it when CI passes.
5. Take the next chunk the same way. Stop at the end of a phase (a
   section of this page), when a chunk or a language question needs a
   maintainer, or when the session's context is getting long.

### How a chunk is written

A chunk is sized for one session. If one turns out larger, split it here
before starting the second half. It is one list item, holding in order:

- its id and title in bold, and its tag: `opus` or `sonnet`, then `high` or
  `xhigh`, never lower. The hardest work (graph, interpreter, concurrency,
  policy, compiled targets, WebAssembly optimisation) is `xhigh`;
- **needs a maintainer** where a decision comes first, with what is to be
  decided and a line "Recommended: …";
- the area sections it touches, what it builds and "Done when";
- last, the rows it builds of the area pages' "What is built" tables, each by
  the start of the row's first cell:
  `Rows: area 8, "Driver.apple"; area 11, "OAuth grants".`

Every row that isn't Built is named by an open chunk, and no open chunk names
a row that is. `tools/checks/roadmap_coverage.py`, in the gate, holds the two
in step, so a pull request that leaves a row partly built also adds the chunk
that finishes it.

## Compiled deployables

- [ ] **8.2o What a deploy couldn't show** **needs a maintainer**: two
  locations counting apart, from a second network; Hyperdrive's default TLS
  checking the database's certificate, which takes an origin with a bad one;
  the module's 8 MiB stack within an isolate's memory, from Cloudflare's logs;
  a message sent to the dead-letter queue parked (`jadpo deliveries`); why two
  deployables with one `namespace_id` didn't share their counts; a Hyperdrive
  configuration's caching (area 5, "PostgreSQL through Hyperdrive"); and the
  rate-limit binding's windows, the Wrangler entries and what its
  documentation says of locations and accuracy (area 16, "What the binding
  promises").
  Rows: area 5, "PostgreSQL over TLS and through Hyperdrive"; area 16,
  "Rate limits".

## Matter and Thread

Apps that control devices need a Matter controller
built into Jadpo, with no Home Assistant, Matter server or other program
between the app and its devices. It reaches Thread devices both through a
border router already on the network and through a USB radio of Jadpo's
own, as a Thread router and a border router. Device attestation is
verified, never skipped outside tests. The controller is rs-matter,
pinned, wrapped in a native-only crate behind Jadpo's own types; Jadpo's
own Thread radio is OpenThread, embedded through esp-rs/openthread over
Spinel. Neither the C++ SDK nor ot-br-posix is used. The stages are taken
in order: devices on the network (to MT7), Bluetooth and Thread
datasets (MT8 to MT11), a radio of Jadpo's own, and Jadpo
as a border router (MT20). Each
chunk turns the fragments of the topics it builds into checked examples,
and designs each CLI screen it builds with the design skills first.
Stage one covers the devices most homes have: lights, plug sockets with
and without metering, thermostats, radiator valves, temperature and
humidity sensors, and the batteries they run on. CI pairs virtual
devices built on rs-matter's own device side, a plug, a metering plug, a
thermostat and a radiator valve among them, and OpenThread's simulated
radios.

- [ ] **MT7 The Matter controller against real certified devices**
  `opus · xhigh`, **needs a maintainer**: area 11, "Matter devices", "Pairing Matter
  devices" and "Controlling Matter devices". A maintainer shares certified
  devices from Apple Home or Google Home: a plug socket, a metering one if
  they have it, on Wi-Fi, and a thermostat or radiator valve on Thread
  behind a border router. They pair each, switch the plug, set the
  thermostat's setpoint, hear the reports, and remove one. Done when the
  devices pair with production attestation, answer commands, report, and
  stay in the other app's control.
  Rows: area 11, "Matter device attestation".
- [ ] **MT8 Bluetooth pairing with a real device on a Mac** `opus · high`,
  **needs a maintainer**: area 11, "Pairing a new device". On a Mac with
  Apple's "Bluetooth Central Matter Client Developer Mode" profile
  installed and the terminal allowed Bluetooth, a maintainer pairs a
  certified Wi-Fi device out of its box from the code on its label; then,
  with the profile removed, tries another and reads what the failure says.
  Done when the device pairs onto the network `wifi:` names and answers a
  command, and the failure without the profile names it.
  Rows: area 11, "Pairing a new Matter device over Bluetooth".
- [ ] **MT20 Thread and the border router with a real radio** `opus · high`,
  **needs a maintainer**: area 11, "Pairing a new device", "Thread networks",
  "Jadpo as a border router". A maintainer runs Jadpo on Linux with an
  nRF52840 or ESP32-H2 radio, or another on OpenThread's co-processor
  firmware, pairs a Thread device out of its box over Bluetooth onto Jadpo's
  own network and a Wi-Fi device the same way, and reaches the Thread device
  from a phone through Jadpo as the border router. Done when the
  maintainer's devices work as the pages say.
  Rows: area 11, "Pairing a new Matter device over Bluetooth", "Jadpo as a
  Thread border router".

## Phase 9: Performance

Developers won't touch Jadpo if it's slower.

- [ ] **9.1c Workers benchmark results:** `opus · high` **needs a maintainer**
  to approve access and deployment before using the Cloudflare account. Run the
  golden todo plus focused workloads (reads, writes, signed-in lists, large
  rows, cold start) on Workers against the equivalent Bun and
  TypeScript app and Node; results published with the method. Include the
  10,000-delivery backlog and the runtime improvements' before/after results.
  Real edge measurement is required before Phase 9 finishes.
- [ ] **9.4d Workers cold start: round trips and CPU:** `opus · high` beside
  its database a Worker starts 1 to 2 ms sooner than TypeScript on workerd,
  but with a 20 ms round trip added it takes about 90 ms against 63: the
  round trip adds 57 ms to Jadpo's start and 29 to TypeScript's. A start
  also takes 54 ms of CPU against 35. V8's compiling of the module's
  functions is about 6.6 ms of it, 1.4 of that the plan's decoder; find out
  what the rest is. Done when the start with 20 ms added falls, measured
  against the reference.
- [ ] **9.5b What a save does besides the check:** `opus · high` a comment
  added in the golden todo costs `jadpo dev` 34 million instructions to
  check and 150 million on work it does afresh each time, and in helpdesk 89
  and 390. In helpdesk the largest part is the build ids, which generate each
  deployable's code only to digest it (`stamp::program` in `jadpo-cli`): 153
  million, and 41 in the golden todo. The rest, golden todo then helpdesk:
  reading the project and Jadpo's own files again (44 and 70), writing
  `build/` (23 and 41), the database and query reports (16 and 48) and the
  plan (14 and 42). Starting `git log` (`has_a_commit` in `jadpo-db`) takes
  about 10 ms of a save's 25. Done when a save that changes none of a part's
  inputs doesn't work it out again, measured, with the same ids and files.
- [ ] **9.7 Leave out what a program doesn't use:** `opus · xhigh` the todo
  apps' Worker modules are 8.9 MB, 3.4 MB gzipped, over the 3 MB Cloudflare's
  free plan takes (the paid one takes 10 MB). About 5.9 MB is code, three
  fifths of it the runtime, value and standard-type crates, and 3.0 MB data,
  among it 900 KB of Jadpo's own tables, 300 KB of the regular expressions'
  Unicode tables, 270 KB of HTML entities and 225 KB of time zone data.
  `opt-level = "z"` gives 3.0 MB gzipped, but a request then costs 11 to 13%
  more instructions, so it isn't used. Done when a program that uses none of
  a feature doesn't carry it, and the todo's module is under 3 MB gzipped
  with no more CPU a request, measured.
- [ ] **9.8 A native server's total of database connections:** `opus · high`
  **needs a maintainer**: each worker keeps up to 10 connections (`MAX_OPEN`)
  to each PostgreSQL store, and there is a worker a core, so on 12 cores a
  server opens up to 120 and keeps 96 idle, against PostgreSQL's default
  `max_connections` of 100. Against that default, at 256 HTTP connections
  0.86% of requests answered 503 (1,516 of 177,000, "too many clients"); at
  64 there were 64 backends and no errors. To be decided: the server's total,
  and whether `app.jadpo` can set it. Recommended: 80, shared out among the
  workers, which changes nothing on 8 cores or fewer; its cost is that a
  server far from its database serves fewer requests at once (6 a worker on
  12 cores, not 10). A total per server doesn't protect the database from
  several servers, which together can still pass its limit. Done when a
  server under load stays within its total, measured.

## Jadpo and TypeScript as an app grows

- [ ] **10.16 A real product, grown large in both languages** `opus · high`,
  **parked**: does TypeScript lose more than Jadpo as
  an app grows past what an agent can read at once? The app is a private
  product of Richard's, already about 4,400 lines of Jadpo, grown along its
  own feature plan. An agent builds its TypeScript twin from the same spec,
  and a parity check proves both answer every route the same at every
  step. The product's code, spec and twin stay outside this repository,
  like the held-out sets, and nothing public names it; results describe
  the changes only. Blind modification sets at two sizes, sessions long
  enough to fill and compact the context, and changes chosen for where
  agents break: a new path to data a rule protects, a rule kept in several
  places, counts kept in step, coupling by name, a field whose shape
  changes, work that runs with no user, a rule learned many changes
  earlier, and stale hints. Roughly half the set where the checker could
  help and half pure business logic, each pattern reported on its own.
  Each change scores four counts: correct (its hidden tests), unsafe (a
  safety rule broken anywhere, by probes over every route), broke something
  (an earlier feature now failing, by the full regression suite) and, for
  changes that need edits elsewhere, how many of those places it fixed.
  The headline is correct and harmless: correct, nothing unsafe, nothing
  broken, rechecked at the end of the session. Each count by app size and
  by pattern, with cost per correct-and-harmless change. Stop at the size
  that answers it. Codex usage isn't capped for this round. The report says
  the language was tuned on this product's gaps.

## Sign-in, measured again

- [ ] **A16 Run the sign-in half again** **needs a maintainer**: the same
  brief as 0.1's run, sign-in, roles and reminders included, the only way to
  judge the sign-in fixes made since. Until then, no public claim that sign-in
  is fixed.

## The public registry

The registry at jadpo.dev ([External
services](language/11-integrations.md#the-public-registry)). The application
itself is built in the jadpo.dev repository against [the registry
protocol](language/11-integrations.md#the-registry-protocol); these chunks are
what is left on either side. R13 to R15 are **parked**.

- [ ] **R13 A provider's own package** `opus · high`: area 11, "Names and
  publishers" and "The registry protocol"; its notes, "A provider's own
  package". The package's answer saying it is the provider's own, `jadpo
  package add`, `show` and `search` printing it, and a reserved brand name
  allowed only to a publisher who proved its domain, against the local
  registry the tests use. Done when a proved publisher's package there
  prints as the provider's own, and an unproved one taking `Stripe` is
  refused.
- [ ] **R11 What the registry application has left** **needs a maintainer**
  to start the jadpo.dev session: area 14, "Suggestions" and "The
  suggestions report"; `docs/registry/tasks.md`. `POST fingerprints/query`
  served, so `jadpo suggest`'s scan stops saying `registry not reached`;
  `GET log/signed-head`, signing with a key held as data, its public key added
  to `protocol::PUBLIC_KEYS`; `POST decode-failures` kept and shown; `fixes`
  and the `pre-release` verifier image used in compatibility runs;
  REG-35 (publishers verified by a domain they prove, shown by `jadpo package
  add`); REG-36 (the last contract run on a package's page); a
  capability's listing holding only releases whose verification's
  `conformance` passed, pinned to their digest; and the provider's-own
  mark R13 adds to the protocol, from REG-35's proved domains. Sign-up beyond
  the short list waits on terms and a privacy notice.
  Rows: area 11, "The registry at jadpo.dev"; area 14, "Suggestions".
- [ ] **R12 Jadpo HQ** **needs a maintainer**: area 14, "HQ's agent" and
  "`jadpo suggest`". The service `jadpo suggest share` sends to, built against
  the protocol its local fake speaks today.
  Rows: area 14, "Suggestions".
- [ ] **R14 `@jadpo/gemini` on the registry** `sonnet · high`, once the
  registry takes releases again: area 21, "A package filling `ai`" and
  "Streams, embeddings and the model packages". `Gemini.v1` moved from
  Jadpo's tests to a repository of its own under jadpo-dev and released as
  the other model packages are, the tests keeping their own server. Done
  when `jadpo package add @jadpo/gemini` installs it.
  Rows: area 21, "The Gemini package"; area 19, "The rest of AI".
- [ ] **R15 The bot-check packages on the registry** `sonnet · high`, once
  the registry takes releases again: area 16, "Jadpo's bot-check
  packages". `Turnstile.v0`, `Hcaptcha.v1` and `Recaptcha.v1` moved from
  Jadpo's tests to repositories of their own under jadpo-dev and released
  as `@jadpo/turnstile`, `@jadpo/hcaptcha` and `@jadpo/recaptcha`, the
  tests keeping their own copies. Done when `jadpo package add
  @jadpo/turnstile` installs it.
  Rows: area 16, "The bot-check packages on the registry".

## Reviewing a change

This shows a developer why Jadpo is worth trying, so it comes ahead of the
work below.

- [ ] **U2 `jadpo review <pr>`** `opus · high`: area 17, "The web
  view". Fetches a pull request into a worktree of its own, never touching
  the developer's checkout or uncommitted work, runs the report and opens the
  page. The base branch's `jadpo` release produces the report, since a pull
  request can change its project's `jadpo:` line and `jadpo.lock`, and the
  page says when it does. First check that a pull request's `jadpo.lock`
  live-checkout link can't read outside the worktree.
  Rows: area 17, "jadpo review <pr>".
- [ ] **U3 Watching a change, and what changed between revisions** **needs a
  maintainer** to decide whether the view stays a file or gains a small local
  server, after U2: area 17, "The web view". The page follows the worktree
  while an agent edits it: the report re-run when edits go quiet, the last
  good report kept with "source has errors" over it, and what changed since
  you last looked between an agent's successive revisions.
  Rows: area 17, "jadpo review <pr>".
- [ ] **U4 Handing a question to a coding agent** **needs a maintainer** to
  decide whether Jadpo launches agents at all, after U3: an agent adapter per
  tool, carrying node keys and the reviewer's words only, and copy-only for a
  pull request from a fork, since descriptions, pull request text and code are
  written by whoever opened it.
- [ ] **U5 A review link from GitHub** **needs a maintainer**, only if people
  ask for it, after U4: a launcher registered for `jadpo-review://` that
  treats every link as untrusted, and how GitHub reaches it, which may need an
  https page on jadpo.dev because GitHub may not link a custom scheme.

## Packages and capabilities

Each capability comes with its fake and its conformance suite.

- [ ] **K1 Importers other than OpenAPI** `opus · high`, when first
  needed: area 11, "An importer" and "Installing safely"; area 14,
  "Commands for packages". `smithy`, `postman`, `har` (a capture's
  operations) and `dts`.
  Rows: area 11, "Importers other than OpenAPI"; area 14, "Commands".
- [ ] **K12d Walking a list through a grant** `opus · high`, when an app
  needs it: area 11, "Calling with a grant"; area 12, "Batches".
  `batches.each` whose `from:` is a provider's list operation called
  through a grant, the owner `on_behalf_of:` names saved with the run as
  the input is, and each page asked for with that owner's grant. Done
  when a run walks a provider's list for an organisation through its
  grant on both executors.
  Rows: area 11, "OAuth grants".
- [ ] **C7 Image variants** `opus · high`, when an app needs them: area
  16, "Image variants and scanning". `variants: { thumb: 200x200 }` on a
  `File` field, made by the runtime over any store, an image's pixel
  dimensions checked before it is decoded, and
  `user.avatar.variants.thumb` a `File` sent as a signed link. Done when
  an uploaded image's variant is made and served on both executors.
  Rows: area 16, "Files".
- [ ] **C8 Scanning uploads** `opus · high`, when an app needs it: area 16,
  "Image variants and scanning"; area 1, "What `application { }` holds". The
  `scanning` capability and `application { scanning: }`, every upload held in
  a scanning state until it passes, an infected file refused as one of the
  wrong type is and deleted, and the capability's fake. A scanning API's
  package fills it; ClamAV can run as a container package. Done when an
  infected test file is refused and deleted through the fake on both
  executors.
  Rows: area 16, "Files"; area 1, "`application { }`'s sections"; area
  13, "Integration fakes".
- [ ] **K13 Choosing a provider when deploying** `opus · high`, when the
  first app other people run needs it: area 11, "Choosing a provider when
  deploying". A setting choosing one of the connections an app declares,
  every candidate compiled, checked and reported, and one not chosen
  needing no credential. Done when one build sends mail through either of
  two providers by setting.
  Rows: area 11, "Choosing a provider when deploying".

## The console and production

- [ ] **V1 The developer console** `opus · high` **needs a maintainer**
  to approve its design first: area 17, "The developer
  console" and "The request timeline in `jadpo dev`"; area 16, "The inbox
  page" and "In development"; area 13, "Keeping a failed test's database:
  `--keep-failed`". The local page: recent requests and their timelines,
  each with a trace page, errors grouped by place, slow routes and
  queries, `jadpo dev`'s telemetry, a failed test's kept trace, and the
  dev inbox moved into it, each mail linking to its trace page. It only
  reads. Done when a request to the golden todo opens from the console's
  list to its trace.
  Recommended: `jadpo dev` serves it on a port of its own and prints the
  address, `jadpo console` opens that address in the browser, and it
  reads only what `jadpo dev` keeps in `build/dev/` and the reports in
  `build/report/`, acting through the commands it names.
  Rows: area 17, "The developer console"; area 16, "The dev inbox", "The
  `telemetry:` section"; area 13, "The trace `--keep-failed` keeps"; area
  14, "Commands".
- [ ] **V2 Background work and reports in the console** `opus · high`
  after V1: area 17, "The developer console"; area 12, "Watching
  schedules" and "How a delivery runs"; area 15, "Deadlines and events".
  Each schedule's timeline of runs and ticks, deliveries with their
  attempts and states, the privacy requests, and the reports in
  `build/report/`. Done when a schedule's failed run and a parked
  delivery show with the command that acts on each.
  Rows: area 12, "The console's timeline"; area 17, "The developer
  console".
- [ ] **V3 The application graph** `opus · high` after V1: area 17, "The
  application graph". Route to action to query to entity, and event to
  subscriber, drawn per domain and opened a level at a time, each node
  linked to its source and its `///` line, coloured by recent traffic,
  failures and time, and a selected request's path lit. Done when the
  golden todo's graph shows a request's path.
  Rows: area 17, "The developer console".
- [ ] **V5 Starting thresholds from production** `opus · high`
  **needs a maintainer** to decide where production's values come from:
  area 16, "Setting and changing them" and "Thresholds across requests";
  area 17, "Production in review". Starting values for a domain's
  thresholds worked out from production. Done when `jadpo check` suggests
  a limit for each route a production input covers.
  Recommended: read them from the production input `jadpo approval
  --production` takes, extended with each route's, action's and query's
  p95 and failure rate, and print each as a suggested limit beside the
  threshold, never written into source, as the query report suggests
  `queries:`.
  Rows: area 16, "Monitoring thresholds".
- [ ] **V6 Thresholds an agent proposes** `opus · high` after V5:
  area 16, "Setting and changing them". A `--json` command giving the
  thresholds production's values contradict and the change each needs;
  the agent writes the change, and loosening still needs its
  `ThresholdChange` acceptance. Done when an agent's proposal from that
  command's JSON becomes a reviewed change.
  Rows: area 16, "Monitoring thresholds".
- [ ] **V7 A deployment's recent failures: `jadpo incidents`**
  `opus · high` **needs a maintainer** to settle where a native
  deployment's failures are read from: area 17, "A deployment's recent
  failures". `jadpo incidents --workers <program> [--since <duration>]`
  fetches a deployment's recent `operation.failed` and
  `failure.rejected` events and lists them grouped by where they
  happened, each with the `jadpo incident` and `jadpo test new
  --from-event` commands for it, and `--json`. On Workers it reads
  Workers Logs through Cloudflare's telemetry query API (`POST
  /accounts/{account_id}/workers/observability/telemetry/query`) with a
  read-only API token (Workers Observability Read) the developer gives as
  a setting. Events are read as untrusted, as `jadpo incident` reads
  them. Done when the command lists a Workers deployment's failures and
  each group's `jadpo incident` command explains it.
  Rows: area 17, "`jadpo incidents`".

## Data and sign-in

- [ ] **N3c Client credentials for a service in another database**
  `opus · high`, when an app needs it: area 8, "Client credentials".
  A service whose records are kept in another database than the
  person's record, with a client tied to it getting tokens by the
  `client_credentials` grant: the client and its tokens kept beside the
  service, the service's deletion ending them. Done when a client tied
  to a service in a second store files and lists its reports on both
  executors.
  Rows: area 8, "Acting as an OAuth provider".
- [ ] **Q6 A database only when something needs one** `opus · high`, with
  the first feature that can run without one: area 5, "Stores".
  Rows: area 5, "A database implied only when something needs one".
- [ ] **N1c Sign in with Apple** **needs a maintainer**: area 8,
  "Providers". `Driver.apple`, once a maintainer decides how its client
  secret is configured (an ES256 token the app signs with its private
  key, team ID and key ID) and how its `form_post` callback is taken,
  which needs a binding cookie a cross-site `POST` carries.
  Rows: area 8, "`Driver.apple`".

## Pages

An app may describe its web pages, and Jadpo draws them
([area 22](language/22-pages.md)). Pages call the app's own routes, hold no
words, and are optional: each chunk leaves an app without them exactly as it
was. The prototype these follow has been tried on two shops, an expense claim
and copies of four well-known kinds of page, and each chunk carries the cases
it needs as failing tests first. A name marked "to confirm" hasn't been agreed
by a maintainer.

The chunks are taken in order, each its own pull request. None merges into
`main` before the release now being prepared is out: until then each branches
from the one before. Richard asked for
them to be built without waiting for a look at each (2026-12-28).

- [ ] **PG6c An app's own look** `opus · xhigh`, **needs a maintainer** at the
  end, to look at one real journey. Its brand colour, its own
  colours and sizes and its own CSS are built (`theme: { }`, names to confirm,
  and `app.css`). An app draws the cards of a list itself with `replaces:
  Part.card`. Left: replacing other parts, and a change to Jadpo's look
  reaches an app that changed its own only when the app takes the new version. The look so far
  covers what pages draw; the rest of the agreed component set, such as a
  record's stages and what it has cost, comes with the pages that need it.
  Names to confirm. Done when the store's journey passes the prototype's
  checks.
  Rows: area 22, "Replacing other parts of a page, and keeping a look until
  you choose the new one".
- [ ] **PG15 A map on a page** `opus · high`: `map:` draws where a record is, or
  a pin for each row of a list. The pictures of a map come from a service, so
  the app names one it has chosen, with its key when it needs one, and a page's
  policy lets in that one address. A page has a link to a map until then
  (area 22, "Files and places"). Done when a page shows its place and a list its
  pins, each can be reached by keyboard, and with no script or no answer from
  the service the link is still there.
  Rows: area 22, "A map drawn on a page".

- [ ] **PG16 What the browser saw when a page fails** `opus · xhigh`: area 22,
  "When a page goes wrong" and "Pages with a script"; area 17, "A page's
  report". A fault on the server is already reported once, with typed text
  hidden. This adds the faults only the browser knows, with nothing to turn on:
  Jadpo's script or a component's failing, and answers that arrive out of
  order. Each open page has an id. When something fails, the page sends its own
  half under that id: what was pressed, in order, which answers arrived and
  when, its time zone, language and screen size. The server adds what it had
  sent to that page and saves one report, with a count when it happens again.
  A page with no connection sends its half once it is back.
  Defaults, each to change in one place: typed text becomes a stand-in of the
  same shape in the browser, and is checked again on the server; what the
  server sent is kept for an hour, already hidden, in the app's own database,
  up to 64 KB a page, and a report made later says that part is missing; a
  page that has no script is not sent one for this; the script grows by at most
  3 KB compressed; a report is taken only from the app's own pages, up to 64 KB
  and 20 a minute from one address, and is data, never instructions to an
  agent; and `JADPO_RECORD_FAILING_REQUESTS=false` turns this off too.
  Done when a component's failed script and an answer that arrived out of order
  each give one report with both halves, however many visitors met it; a test
  types a name, an email address and a card number and finds none of them in
  the request, the database or the log; and a browser extension's own error
  gives no report.
- [ ] **PG17 Replaying what the browser saw** `opus · xhigh` after PG16: area
  17, "A page's report" and "Capturing a failing request as a test".
  `jadpo replay` opens the page in a local browser with what the server had
  sent, the same time zone, language and screen size, and does the same presses
  with the answers in the same order. `jadpo test new --from` writes the test.
  Defaults: it runs only on the developer's machine, against stand-in data, and
  calls no outside service; with no browser installed it says so and still
  shows the report.
  Done when a failed component, an answer out of order and a date that is wrong
  in one time zone each happen again from their report alone, and the test
  written from each fails, then passes once the code is fixed.
- [ ] **PG18 A page that is wrong though nothing failed** `opus · xhigh` after
  PG17: area 22, "When a page goes wrong". Every answer succeeded, but the page
  shows the wrong thing. After a press or an update, the page is compared with
  a fresh copy from the server, and a box with the value that was saved. A
  difference saves the same report as PG16.
  Defaults: every time in `jadpo dev` and tests, and after one press in twenty
  in production, at most once a minute for each page; never while someone is
  typing; only pages that already have a script; and a page whose record has
  changed since is compared again before anything is reported. A button for
  people to say that something is wrong is left out until a maintainer agrees
  its name and look.
  Done when a page showing a record's old stage and a box that lost what was
  saved each give a report whose test fails, then passes once fixed, and an
  hour of two people changing the same records gives none.

## Analytics

What people do in an app and what the app answers, in one place, for its pages,
its API and its other clients, working without being set up. Jadpo already knows
every route, journey and way to refuse, so it counts them without an app naming
events. AN1 to AN5 add no syntax: their settings are environment variables. The
defaults are chosen to collect little and to be easy to change, and a
maintainer confirms them before a release says anything about consent.

- [ ] **AN1 One record of what the app answered** `opus · xhigh`: area 16, "What
  isn't built in", which lists product analytics and changes with this; area
  15, "Marking personal fields". Each request to a route, its action, whether
  it worked or which refusal it met, how long it took, the release, the flags
  that were on and the kind of client. The app answers first and records
  afterwards, in batches.
  Defaults: on, in the app's own database, and nothing goes to another service;
  `JADPO_ANALYTICS=false` turns it off, and an app with no database has none;
  names, contact details, typed text, record ids, network addresses and whole
  web addresses are never recorded; a choice or an amount is recorded only from
  a field marked `personal: none`, and otherwise only whether it was filled in.
  What is kept goes through one small interface, to add events, add to totals,
  ask a question and clear, so that another store can replace this one; nothing
  else reads its tables. When the store is slow or down, requests carry on and
  the events that were dropped are counted.
  Done when the store example's orders, refusals and timings are recorded in
  `jadpo dev`, a native deployable and Workers with nothing written in the app;
  a test sends personal values through every kind of field and finds none kept;
  a second, in-memory store passes the same tests; and the cost to a request is
  measured and within a limit agreed first.
- [ ] **AN2 A visit, from its pages to its answers** `opus · xhigh` after AN1
  and PG16: area 22, "Pages with a script" and "Asking about cookies". Which
  page and step of a journey someone reached, where they stopped, and the
  requests they made, read together in order.
  Defaults: nothing is stored on the visitor's device. A visit has a code made
  from the address, the browser and a random key that is replaced each day
  and then deleted, so one day's visits can't be joined to the next's; the
  address itself isn't kept. No person's id is recorded, only whether they were
  signed in. A browser that sends Global Privacy Control or Do Not Track is
  counted without a code. Steps are recorded by the server as it draws them, so
  a page with no script still has none.
  Done when one visit to the store reads as one list in order, with and without
  JavaScript; the same browser has a different code the next day, and no key
  from the day before is left; and a browser sending either signal has no code.
- [ ] **AN3 Totals, and clearing the detail** `opus · xhigh` after AN2: area 15,
  "Retention". Totals by the hour and the day, for each route, step, refusal,
  release and kind of client, added to as events arrive, so an ordinary
  question reads totals and never the events.
  Defaults: events are kept until the end of the next day, then deleted
  (`JADPO_ANALYTICS_EVENT_DAYS`, up to 30); hours for 90 days and days for three
  years. PostgreSQL was slow to explore a lot of detail, 31 seconds for the
  slowest of nine questions on 106 million events, but not at one million. So
  an app holds at most one million events; past that it keeps a share of whole
  visits, and says so beside any answer that used them. Totals still count
  everything, except visits, which are then marked as an estimate. A question
  that totals don't answer can look back only as far as the events go. AN7 is
  the way past that.
  Done when totals match the events they were made from, including after a
  restart and with two instances; clearing runs by itself and is shown to have
  run; and with a year of totals and a million events, each question AN4 asks
  meets a limit agreed first, on PostgreSQL and D1.
- [ ] **AN4 Asking questions of it** `opus · high` after AN3: area 14,
  "Commands"; area 17, "Production in review". `jadpo analytics` shows how far
  people get in each journey, what they are refused and how often, what is slow,
  and how a release compares with the one before, split by one thing at a time.
  Defaults: a command, with `--json` for an agent, that only reads, over the
  database connection the other production commands use; no page anyone can open
  on the web; it names the days and the share of visits behind each answer.
  Done when an agent given only this command and the source finds a fault
  planted in the store.
- [ ] **AN5 Being told what changed** `opus · high` after AN4. A note when a
  main number really changes, with the refusal, release or kind of client
  behind it. Finishing a journey is a goal without being named as one.
  Defaults: statistics find the change, over at most 50 main numbers, compared
  with the same hours of earlier weeks; nothing is said until there are four
  weeks to compare; the note is a line in the log and in `jadpo analytics`, and
  is sent nowhere; no AI model is called and nothing in the app is changed.
  Done when a fault planted in the store is noticed and traced to its refusal,
  and a year of made-up ordinary ups and downs raises about one false alarm a
  month or fewer.
- [ ] **AN6 A page to explore it** `opus · high` **needs a maintainer** to
  approve its design first, after AN4 and V1: area 17, "The developer console".
  The same questions as AN4, by hand, split and filtered as someone looks.
  Recommended: a part of the developer console, reading only through AN4.
- [ ] **AN7 Other places to keep it** `opus · xhigh` **needs a maintainer** to
  choose them, after AN4: the interface AN1 made. For apps that want to explore
  months of detail. On the questions AN3 names, TimescaleDB took 12 seconds,
  DuckDB 1.3 and ClickHouse 1.0. Done when an app changes where its data goes
  in one setting and takes its totals along, and AN4 answers the same from
  each.
  Recommended: DuckDB inside the app first, once it is tried with several
  instances and on a host with no disk, then ClickHouse. Whether to keep detail
  for longer also depends on legal advice about consent.

## Without a chunk yet

- **Phone apps from the same pages**, with `supported_platforms:` and
  `platform_overrides:`, and a website built apart from its backend.
- **A database swapped behind a running native server.** A store keeps the
  name of each extension's type (`vector`, `geography`) by its number for as
  long as it lives, natively the life of the process. If its address comes to
  reach another database, where a number means another type (a restore, a
  failover to a copy loaded from a dump), reading such a column fails until
  the server restarts. An extension dropped and created again is unaffected,
  since it gets a new number, and so are Workers, whose stores last one
  request.
- **Client consumption declarations.** A frontend says which routes and fields
  it uses, so a change to the API knows which clients it breaks. The contract
  and the generated TypeScript client are built ([A TypeScript
  client](language/07-http.md#a-typescript-client)), for an app whose pages
  Jadpo doesn't draw.
- **`jadpo docs` serving the bundle offline**
  ([documentation](documentation.md), "Not decided yet").
- **Row-level security**, opt-in, once its design is written ([area 6's
  notes](language/notes/06-reads-and-writes.md)).
- **A query the language can't express.** Richard will work through a way to
  write one, and other solutions, later. Don't design or build one until then.
