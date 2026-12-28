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
- [ ] **MT20 Security review of Thread and the border router** `opus ·
  xhigh`, **needs a maintainer** at the end, with a real radio
  and devices: area 11, "Pairing a new device", "Thread networks", "Jadpo
  as a border router". Two
  reviewers go over all of it against the pages: Wi-Fi and Thread
  credentials (settings, memory, logs, Bluetooth), the dataset fetch's
  session, the Spinel parser with a fuzz target, service registration,
  what forwarding lets through and what the border router exposes, and the
  permissions it holds. Fixes go in the same pull request. Then a
  maintainer runs Jadpo on Linux with an nRF52840 or ESP32-H2 radio on
  OpenThread's co-processor firmware, pairs a Thread device out of its box
  over Bluetooth onto Jadpo's own network and a Wi-Fi device the same
  way, and reaches the Thread device from a phone through Jadpo as the
  border router. Done when both reviews' findings are fixed or written on
  the pages, and the maintainer's devices work as the pages say.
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
- [ ] **9.3 Database connections kept across requests on Workers:** `opus · xhigh`
  `host-workers` opens a PostgreSQL pool or Redis connection per request
  (`host-workers/src/lib.rs`); keep them for the isolate's life where the
  platform allows, and run cold start's database steps
  (`host-workers/src/deployable.rs`) together rather than one after another.
  Done when CPU time per request and cold start under workerd fall, measured
  against the reference.
- [ ] **9.4 Reads: includes and statements:** `opus · high` includes run one
  after another and dedupe their keys in O(n²) (`jadpo-runtime/src/read.rs`);
  PostgreSQL statements aren't prepared once and reused
  (`jadpo-drivers/src/postgres/driver.rs`); rows allocate a name per field.
  Done when the signed-in list and large-rows workloads improve with no
  change in results.
- [ ] **9.5 Incremental checking in `jadpo dev` and the LSP:** `opus · xhigh`
  every save re-checks the project from scratch (`jadpo-cli/src/dev.rs`), a
  node's byte offsets invalidate the whole graph (`jadpo-graph/src/node.rs`),
  `Graph::children` is O(n), and the LSP checks synchronously. Done when an
  edit to one file in the golden todo re-checks in a fraction of a full check,
  measured.
- [ ] **9.6 Smaller costs per request:** `sonnet · high` regexes compiled at
  startup or on request paths (`jadpo-check/src/rules.rs` and the runtime's
  callers), the per-request extension-type lookup on Workers, the native
  pool's `MAX_OPEN` per thread, and the Wasm module's size. Done when each is
  measured and the ones that pay are kept.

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
from the one before. After PG6 a maintainer looks at one real journey, drawn, before PG7
starts.

- [ ] **PG1 A journey's address, route and stages** `opus · xhigh`: area 22,
  "Journeys". `journey` parses, has a place (`journeys/`, one to a file), a
  name and a formatted form; `GET /<path>` is a value that names a route.
  `jadpo check` finds the route, matches the address, and holds the stages to
  the entity's lifecycle. Nothing is drawn, and a member of a later chunk is
  `toolchain.not_built_yet`. Done when each rule under "What the compiler
  checks" has an error page and a test, and every existing project checks as
  before.
  Rows: area 22, "`journey`, its address, its route and its stages".
- [ ] **PG2 A journey's words** `opus · high`: areas 10 and 22. Each stage's
  title and text sit in the domain's language files, nested under the
  journey's name, checked in every supported locale as a message is, with the
  loaded route's fields as placeholders. Exchange with a translation service
  carries them. Done when a stage with no words, words for no stage and an
  unknown placeholder are each refused.
  Rows: area 22, "A journey's words, in each language".
- [ ] **PG3 A journey's form** `opus · xhigh`: area 22. `form:` with
  `on_submit:`, `steps:`, `fields:` and `if_refused:`. Every answer the route
  needs is asked for once, nothing else is, and each refusal the person can
  put right says which answer to go back to. Choices come from an enum or
  another route. Done when the store's order form is checked whole.
  Rows: area 22, "A journey's form".
- [ ] **PG4 A journey's buttons** `opus · xhigh`: area 22. `actions:` with
  `on_press:`, `button:` and `needs:`. The graph gains which transition an
  action makes, so a button is refused at a stage it can't run from, a move
  no page offers is found, and a refusal the page could have prevented is
  said. Done when the mistake reviewers missed in the prototype ("Ready to
  collect" with items unpacked) is an error.
  Rows: area 22, "A journey's buttons".
- [ ] **PG5 Pages that know who is looking** `opus · xhigh`: area 22, with
  areas 8 and 9. Whether a page needs sign-in comes from its routes; `only:`
  narrows it; a stage may read differently to the person it is waiting for,
  and a button shows only to someone its route lets in. The route still decides. Done when
  the expense claim is right for each of its three kinds of people, and a page
  that would show a button to nobody is refused.
  Rows: area 22, "Who may open a page, and who sees what".
- [ ] **PG6 Draw a journey** `opus · xhigh`, **needs a maintainer** before the
  styling, to decide whether a colour or size outside the design is refused
  (Recommended: yes) and how a change to Jadpo's look reaches an app that
  restyled it (Recommended: only when the app takes the new version), and at
  the end, to look at one real journey: area 22 and area 14, "Declared deployables".
  The page and its form as finished HTML from the app's own program, in
  `jadpo dev` and `jadpo build`, working without JavaScript, with sign-in,
  escaped text, a content security policy and pages no shared cache keeps.
  Jadpo's look sits apart from the HTML, in a CSS layer; an app changes its
  settings, adds CSS or replaces a component. If it outgrows a session,
  signing in is split off first. Done when the store's journey passes the
  prototype's checks in the interpreter, natively and on Workers.
  Rows: area 22, "Drawing pages".
- [ ] **PG7 General pages** `opus · xhigh`: `page`, for a search, a list with
  more to load, or one record that has no stages. Names to confirm.
- [ ] **PG8 An app's own components** `opus · xhigh`: `component`, with what it
  is given, the routes it may call and its settings. Its script can reach the
  app only through those. Names to confirm.
- [ ] **PG9 Boards** `opus · xhigh`: `board`, a live list staff work from, with
  `load_one:`. Changes reach open pages through channels (area 12), and a
  press made offline is kept or refused as the page says.
- [ ] **PG10 Baskets** `opus · high`: something kept between visits with nobody
  signed in, choices that depend on each other, and stock or a price that
  changes before paying. Names to confirm.
- [ ] **PG11 Paying on another site** `opus · xhigh`: a button that leaves for
  one named site, and coming back paid, refused, given up or before the
  payment is known. Pressing twice pays once. Stock held by an order nobody
  pays for goes back. Names to confirm.
- [ ] **PG12 Reports of what went wrong** `opus · high`: a page that goes wrong
  saves a report that replays it, with personal data left out.

## Without a chunk yet

- **Phone apps from the same pages**, with `supported_platforms:` and
  `platform_overrides:`, and a website built apart from its backend.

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
