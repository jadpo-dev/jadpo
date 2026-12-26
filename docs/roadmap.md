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

## Phase 9: Performance

Developers won't touch Jadpo if it's slower.

- [ ] **9.1c Workers benchmark results:** `opus · high` **needs a maintainer**
  to approve access and deployment before using the Cloudflare account. Run the
  golden todo plus focused workloads (reads, writes, signed-in lists, large
  rows, cold start) on Workers against the equivalent Bun and
  TypeScript app and Node; results published with the method. Include the
  10,000-delivery backlog and the runtime improvements' before/after results.
  Real edge measurement is required before Phase 9 finishes.
- [ ] **9.2 Password hashing off the request's core:** `opus · high` Argon2
  verification and hashing (`jadpo-value/src/crypto.rs`) run inline and hold
  the request's core for their whole cost; move them to a blocking pool on
  native and measure sign-in throughput and p95 under concurrent sign-ins
  before and after. Done when a sign-in burst no longer stalls other requests
  on the same core and the measurement is in the pull request.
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
datasets (MT8 to MT11), a radio of Jadpo's own (MT12 to MT15), and Jadpo
as a border router (MT16 to MT20). Each
chunk turns the fragments of the topics it builds into checked examples,
and designs each CLI screen it builds with the design skills first.
Stage one covers the devices most homes have: lights, plug sockets with
and without metering, thermostats, radiator valves, temperature and
humidity sensors, and the batteries they run on. CI pairs virtual
devices built on rs-matter's own device side, a plug, a metering plug, a
thermostat and a radiator valve among them, and OpenThread's simulated
radios.

- [ ] **MT6 Device reports as events** `opus · xhigh` after MT5: area 11,
  "What devices report" and "Subscriptions"; area 12, "Matter devices".
  `receiving:` for a Matter connection and `receiving.invalid` for an
  event that isn't one of its own; one subscription for each device,
  over the clusters listed and its descriptor and basic information;
  `min_interval:`, `max_interval:` and the device's own choice; the state
  kept and the event written only on a change, in one transaction, its id
  from the data version; subscribing again with a new session;
  reachability, the backoff and its jitter, a fresh read when the device
  returns, `ReachabilityChanged`; `DeviceChanged`. Done when the virtual
  plug, switched by another controller, emits one `Matter.OnOff.Changed`;
  the metering plug's power and energy, the thermostat's and radiator
  valve's local temperature, the sensor's temperature and humidity and
  the valve's battery each arrive as their cluster's `Changed`, and a
  power reading is kept in a time-series entity; a renewed subscription
  emits none; and a device stopped past its maximum interval emits
  `ReachabilityChanged` and, started again in another state, emits the
  change, natively.
  Rows: area 11, "Matter device reports"; area 12, "Events from Matter
  devices".
- [ ] **MT7 Security review of the Matter controller** `opus · xhigh`
  after MT6, **needs a maintainer** at the end, with real certified
  devices: area 11, "Matter devices", "Pairing Matter devices" and
  "Controlling Matter devices". Two reviewers go over MT1 to MT6 against
  the pages: where the fabric's keys go and never go (the setting, memory,
  logs, crash reports, `--json`), every attestation check and refusal,
  the setup code's path, policy on every path to a command, the log's
  completeness, the rate limit, node ids, removal, and the session and
  subscription code against malformed and hostile messages, with a fuzz
  target for the message decoder; and rs-matter's pinned version against
  its advisories. Fixes go in the same pull request. Then a maintainer
  shares certified devices from Apple Home or Google Home: a plug socket,
  a metering one if they have it, on Wi-Fi, and a thermostat or radiator
  valve on Thread behind a border router. They pair each, switch the plug,
  set the thermostat's setpoint, hear the reports, and remove one. Done
  when both reviews' findings are fixed or written on the pages, and the
  maintainer's devices pair with production attestation, answer commands,
  report, and stay in the other app's control.
  Rows: area 11, "Pairing and removing a Matter device on the network",
  "Matter device attestation".
- [ ] **MT8 Bluetooth pairing, and Wi-Fi credentials** `opus · xhigh`
  after MT7: area 11, "Pairing a new device". `wifi:` and its checks;
  finding a device by its discriminator over Bluetooth through BlueZ on
  Linux, Matter's transport over Bluetooth, the network commissioning
  cluster's Wi-Fi commands, then finding the device on the network;
  `no_network`; macOS's refusal named. Check what rs-matter's Bluetooth
  transport gives a controller, and build the central's side through
  `bluer` where it doesn't. Done when a device simulated over Linux's
  virtual Bluetooth controller pairs from its code to `DeviceAdded` and
  is handed the credentials `wifi:` gives, and a connection without
  `wifi:` fails `no_network`, natively on Linux.
  Rows: area 11, "Pairing a new Matter device over Bluetooth".
- [ ] **MT9 Thread datasets, and pairing a Thread device** `opus · xhigh`
  after MT8: area 11, "Through a border router on your network" and
  "Pairing a new device" (`thread:`). `Matter.ThreadDataset`, read from
  its hexadecimal TLVs and checked; `jadpo config set` and `--generate`,
  a network key, ids, mesh-local prefix, key and channel of its own; the
  network commissioning cluster's Thread commands over Bluetooth;
  reaching the device once it joins. Done when a pasted dataset is
  written back byte for byte, a generated one passes OpenThread's own
  dataset check, and a Thread device simulated over the virtual
  Bluetooth controller is given the dataset and then reached on the
  address it advertises, natively on Linux.
  Rows: area 11, "Thread through a border router on the network".
- [ ] **MT10 Reading a border router's dataset** `opus · xhigh` after MT9:
  area 11, "Through a border router on your network"; area 14, `jadpo
  thread dataset fetch`. Finding border routers by mDNS; the secure session
  a border router's one-time code opens, and reading its active dataset;
  refusals named; the setting written only on success. Done when the
  dataset is read from OpenThread's border agent, running simulated on
  the CI machine, and a wrong code is refused without a setting written.
  Rows: area 11, "Thread through a border router on the network"; area
  14, "jadpo matter and jadpo thread".
- [ ] **MT11 Sharing a device, and a fabric's new intermediate key**
  `opus · xhigh` after MT10: area 11, "Sharing a device, and its access";
  area 14, `jadpo matter share` and `fabric rotate`. Opening a device's
  pairing window with a new passcode and its verifier, the code and the QR
  code's text; `fabric rotate`'s new intermediate and operational
  certificates, the setting written again, and every device still
  answering. Done when a device Jadpo shares with a second Jadpo app is
  commanded by both and removing it from one leaves it in the other, and
  every device answers after `fabric rotate`, natively.
  Rows: area 11, "Sharing a Matter device"; area 14, "jadpo matter and
  jadpo thread".
- [ ] **MT12 OpenThread over a dongle** `opus · xhigh` after MT11: area
  11, "Through a radio of Jadpo's own" and "Radios Jadpo works with".
  OpenThread in the native crate on a host platform layer: Spinel over USB
  serial, its framing, the radio's capabilities and protocol version
  checked, resets and recovery, timers and randomness from the host;
  `thread: { radio: }` and its checks; forming a network from a dataset,
  and joining one as a router. Before building, check that
  esp-rs/openthread and what it needs are on crates.io under licences
  `deny.toml` takes and run on a host with a Spinel radio; if not, stop and
  ask with a recommendation. Done when two Jadpo processes, each on
  OpenThread's simulated radio, form and join one network from one
  dataset, and a radio on other firmware is refused naming what it found,
  natively on Linux and macOS.
  Rows: area 11, "A Thread radio of Jadpo's own".
- [ ] **MT13 Matter over Jadpo's own Thread network** `opus · xhigh` after
  MT12: area 11, "Through a radio of Jadpo's own". A service registration
  server in-process, so devices register their Matter service with
  Jadpo; Matter's messages over OpenThread's own UDP, so Jadpo needs no
  network interface of the host for its own devices; pairing a Thread
  device out of its box onto Jadpo's network over Bluetooth. Done when a
  Matter device on OpenThread's simulated radio pairs onto Jadpo's
  network, registers with it, answers commands and reports through the
  radio, natively on Linux.
  Rows: area 11, "A Thread radio of Jadpo's own".
- [ ] **MT14 Reaching Thread devices both ways** `opus · high` after MT13:
  area 11, "Both at once". Each device's route: the radio for one on
  Jadpo's network, IP for the rest, and IP when the radio can't reach a
  device found both ways. Done when one app reaches a device over IP and
  another through its radio, and a device found both ways is reached over
  IP once its radio route goes.
  Rows: area 11, "A Thread radio of Jadpo's own".
- [ ] **MT15 Radio checks, and `jadpo thread`** `opus · high` after MT14:
  area 11, "Radios Jadpo works with" and "Where Thread runs"; area 14,
  "`jadpo thread`". `jadpo thread` and its `--json`; the serial device
  checked as the app starts (present, readable and writable, with the
  `dialout` hint), its firmware named; a radio unplugged and plugged in
  again recovered; `/health/ready`'s line for the radio. Done when each
  refusal names its fix, a radio that returns is in use again within a
  minute with no restart, and `jadpo thread` shows the simulated network.
  Rows: area 11, "A Thread radio of Jadpo's own"; area 14, "jadpo matter
  and jadpo thread".
- [ ] **MT16 OpenThread's border router, built in** `opus · xhigh` after
  MT15: area 11, "Jadpo as a border router". OpenThread's border-routing
  features in the native crate; `border_router: true` and its checks;
  `NetworkChange.border_router`; `CAP_NET_ADMIN`, `CAP_NET_RAW` and a TUN
  device checked as the deployable starts and listed by `jadpo build`;
  refused where it is written for a deployable that isn't Linux. Done
  when a deployable lacking a permission stops naming it, one with them
  brings up its interface, and a macOS build with `border_router: true` is
  refused.
  Rows: area 11, "Jadpo as a Thread border router".
- [ ] **MT17 Router advertisements on the infrastructure link** `opus ·
  xhigh` after MT16: area 11, "Jadpo as a border router". Announcing
  routes to the Thread network and an address range when none exists,
  neighbour discovery, and sharing one network with other border routers.
  Done when another host in a Linux network namespace takes Jadpo's route
  and reaches the Thread network's prefix, and two Jadpo border routers on
  one network settle on one prefix.
  Rows: area 11, "Jadpo as a Thread border router".
- [ ] **MT18 The advertising proxy** `opus · xhigh` after MT17: area 11,
  "Jadpo as a border router". Each Thread device's registration published
  on the infrastructure link's mDNS, updated and withdrawn. Done when a
  host on the link finds a Thread device's Matter service and loses it
  when the device leaves.
  Rows: area 11, "Jadpo as a Thread border router".
- [ ] **MT19 Forwarding and NAT64** `opus · xhigh` after MT18: area 11,
  "Jadpo as a border router". Packets between the Thread network and the
  infrastructure link, held to the network's prefixes; NAT64 for an
  address with no IPv6. Done when a host on the link commands a Matter
  device on Jadpo's Thread network over IP, and a Thread device reaches an
  IPv4-only host.
  Rows: area 11, "Jadpo as a Thread border router".
- [ ] **MT20 Security review of Thread and the border router** `opus ·
  xhigh` after MT19, **needs a maintainer** at the end, with a real radio
  and devices: area 11, "Pairing a new device", "Thread networks". Two
  reviewers go over MT8 to MT19 against the pages: Wi-Fi and Thread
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
  Rows: area 11, "Pairing a new Matter device over Bluetooth", "A Thread
  radio of Jadpo's own", "Jadpo as a Thread border router".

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
  Rows: area 21, "The Gemini package"; area 19, "The rest of geospatial and
  AI".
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

- [ ] **U1 The review web view** **needs a maintainer**: built and designed in
  pull request 804, which waits for Richard's review. Area 17, "Reviewing a
  change" and "The web view". A static page in `build/review/` written by
  `jadpo approval`, from the report's JSON: decisions first, each with its
  state and the command that writes its acceptance, then the change in the
  report's order, the graph of the change as a flow chart, each path opened to
  see what surrounds it, what the change newly reaches, and links from every
  line to its source. A button copies the selected nodes' keys and the
  reviewer's request for a coding agent, and nothing written in the change. No
  accounts and no approvals; acceptances stay files. Done when a change to the
  golden todo opens as this page and CI can publish it beside the pull
  request.
  Rows: area 17, "The developer console".
- [ ] **U2 `jadpo review <pr>`** `opus · high` after U1: area 17, "The web
  view". Fetches a pull request into a worktree of its own, never touching
  the developer's checkout or uncommitted work, runs the report and opens the
  page. The base branch's `jadpo` release produces the report, since a pull
  request can change its project's `jadpo:` line and `jadpo.lock`, and the
  page says when it does. First check that a pull request's `jadpo.lock`
  live-checkout link can't read outside the worktree.
- [ ] **U3 Watching a change, and what changed between revisions** **needs a
  maintainer** to decide whether the view stays a file or gains a small local
  server, after U2: area 17, "The web view". The page follows the worktree
  while an agent edits it: the report re-run when edits go quiet, the last
  good report kept with "source has errors" over it, and what changed since
  you last looked between an agent's successive revisions.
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
  to approve its design first, as U1's: area 17, "The developer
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

## Without a chunk yet

- **Client consumption declarations.** A frontend says which routes and fields
  it uses, so a change to the API knows which clients it breaks. The contract
  and the generated TypeScript client are built ([A TypeScript
  client](language/07-http.md#a-typescript-client)); presentation stays in
  ordinary frontend code.
- **`jadpo docs` serving the bundle offline**
  ([documentation](documentation.md), "Not decided yet").
- **Row-level security**, opt-in, once its design is written ([area 6's
  notes](language/notes/06-reads-and-writes.md)).
- **A query the language can't express.** Richard will work through a way to
  write one, and other solutions, later. Don't design or build one until then.
