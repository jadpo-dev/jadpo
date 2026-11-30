# Jadpo roadmap

**Updated:** 2026-11-29. This page is the only list of outstanding work: the
delivery plan for building Jadpo from the decided language, one chunk per
session. Record language decisions on the [area pages](language/README.md)
and process rules in [AGENTS.md](../AGENTS.md), not here. A finished chunk
is deleted from this page: what it built is on the area pages and in
compiler-runtime, and its text is in git history. A dependency that is no
longer on this page is done.

## The direction

- **The language is specified** in [docs/language](language/README.md):
  twenty-one areas, all decided. Those pages are the specification and their
  examples become the tests.
- **A new compiler, built around one graph**
  ([compiler-runtime §1.1–1.2](compiler-runtime.md#11-graph-centred-compiler)).
  The first compiler (v0) was not reworked; it stays in git at the tag
  `archive/compiler-v0`.
- **Two ways to run the graph:** an interpreter inside `jadpo` for `dev`,
  `test` and `call`, and compiled Rust for deployables, native and
  WebAssembly (Cloudflare Workers), sharing one runtime crate. Every test runs
  both ways.
- **First build scope:** the graph core, both executors and what the golden
  todo uses. Everything else follows in the order below.

## How a session works

Saying **"continue the roadmap"** starts this routine; it runs unattended
and ends with one report of what was merged and anything that needs a
maintainer.

1. Take the first chunk below. Its tag (`opus · high`)
   is the model and effort it needs. Say in one line which chunk is next and
   its tag, then carry on without waiting. The building is done by a
   subagent started with exactly that model and effort, so the tag applies
   whatever the session itself runs on (setting the subagent's model and
   effort from the tag is authorised); the session plans, reviews the
   result, runs the gate and merges. Chunks marked **needs a
   maintainer** stop for one at the point named; every other chunk runs
   unattended.
2. Plan it in the session, not in a document: read its area pages, list the
   examples and errors it must make pass, and write those as failing tests
   first.
3. Build until its "done when" holds and the gate (`tools/verify.py`) passes.
   The full gate runs once, in the building subagent; when merging, the
   session runs `--profile quick` only if merging `main` brought in code,
   and leaves the full run to CI.
   Every chunk keeps the examples in `examples/` passing; each phase ends
   with an examples chunk that brings them up to date with everything the
   phase built.
4. Open a pull request from a branch named `chunk-<number>`, titled with the
   Conventional Commit for the whole chunk (the title is the commit on
   `main`), squash-merge it when CI passes, and delete it from this page in the same
   pull request; what it built is written in
   [compiler-runtime](compiler-runtime.md) and the area pages, which hold
   every fact, decision and measurement worth keeping.
   If the chunk needs a language decision that is not on the pages, stop and
   ask a maintainer with a recommendation; never special-case the compiler for an
   example.
5. Then take the next chunk the same way. Stop at the end of a phase, at a
   **needs a maintainer** point, when a language question needs one, or when
   the session's context is getting long; the next session picks up from the
   roadmap. Before starting a chunk, check that no other session is on it:
   skip it if an open pull request or a branch named `chunk-<number>` pushed
   in the last three hours exists.

A chunk is sized for one session. If one turns out larger, split it here
before starting the second half. Tags: `opus` or `sonnet`; effort `high`
or `xhigh`, never lower; the hardest chunks (graph,
interpreter, concurrency, policy, compiled targets, WebAssembly
optimisation) are `xhigh`.

## Phase 8 — Compiled deployables

Compiled native code (8.1) and WebAssembly on Cloudflare Workers (8.2),
every test passing interpreted and compiled.

- [ ] **8.2o What a deploy couldn't show** **needs a maintainer**, after 0.3.0
  (2026-11-04): two locations counting apart, from a second network;
  Hyperdrive's default TLS checking the database's certificate, which takes an
  origin with a bad one; the module's 8 MiB stack within an isolate's memory,
  from Cloudflare's logs; a message sent to the dead-letter queue parked
  (`jadpo deliveries`); why two deployables with one `namespace_id` didn't
  share their counts; a Hyperdrive configuration's caching (area 5,
  "PostgreSQL through Hyperdrive"); and the rate-limit binding's windows, the
  Wrangler entries and what its documentation says of locations and accuracy
  (area 16, "What the binding promises").

## Phase 9 — Performance

Developers won't touch Jadpo if it's slower.

- [ ] **9.1 Benchmarks:** `opus · high` the golden todo plus focused workloads (reads,
  writes, signed-in lists, large rows, cold start) on native, Wasm under
  workerd and on Workers, against an equivalent Bun and TypeScript app and
  Node; results published with the method. Full scope remains outstanding
  through 9.1a, 9.1d, 9.1b and 9.1c, in that order; the split changes sizing,
  not acceptance (2026-10-22). This is an umbrella: sessions take the first
  concrete subchunk below; delete 9.1 once all four are complete.
- [ ] **9.1c Workers benchmark results:** `opus · high` **needs a maintainer**
  after 9.1b: approve access and deployment before using the Cloudflare account. Run the
  golden todo plus focused workloads on Workers against the equivalent Bun and
  TypeScript app and Node; results published with the method. Include the
  10,000-delivery backlog and the runtime improvements' before/after results.
  Real edge measurement is required before Phase 9 finishes.

## Documentation and releases

What the jadpo.dev site, built in its own repository, needs from this one
([documentation](documentation.md)). Claude builds these beside Phase 9,
D1 first: the site starts once D1 has merged.

- [x] **D4 Issues triaged by an agent**: the agent, what it may do and how to turn it on are in [security](security.md#the-issue-agent).

## Phase 10 — Golden todo

- [x] **10.2 How easily agents write Jadpo**: the method, changes and harness are in [agent-changes](../benchmarks/agent-changes/README.md).
- [x] **10.3 Fix what the held-out runs found**: [Searching inside text](language/06-reads-and-writes.md#searching-inside-text), [Text](language/19-standard-library.md#text), and the decisions in the notes pages of areas 2, 9, 13 and 18.
- [x] **10.4 A fresh held-out comparison**: the fresh set and its method are in [agent-changes](../benchmarks/agent-changes/README.md).
- [x] **10.4a A bound for "all of them"**: [Every record that matches](language/06-reads-and-writes.md#every-record-that-matches) and its decision in [the notes](language/notes/06-reads-and-writes.md).
- [x] **10.4b Field writes the owner decides**: [Policy](language/09-policy.md) ("Who may set a field", "Copying a record the caller owns") and the decisions in [its notes](language/notes/09-policy.md).
- [x] **10.4c Errors that cost agents attempts**: [Statements](language/03-logic.md#statements) and its decision in [the notes](language/notes/03-logic.md), the [primer](primer.md), and the error pages of [`semantic.not_callable`](errors/semantic.not_callable.md), [`naming.folded_collision`](errors/naming.folded_collision.md) and [`migration.out_of_date`](errors/migration.out_of_date.md).
- [x] **10.4d Test data runs without policy**: [Data builders](language/13-testing.md#data-builders) and the [primer](primer.md).
- [x] **10.4e What stopped agents in 10.5's first round**: the [agent skill](agent-skill/SKILL.md) and the `jadpo new` AGENTS.md, [Acceptances](language/18-records-and-manifest.md#acceptances) and [Checking a record](language/18-records-and-manifest.md#checking-a-record), [Fields shown by role](language/09-policy.md#fields-shown-by-role), [A change that may match nothing](language/09-policy.md#a-change-that-may-match-nothing), [An import that skips duplicates](language/06-reads-and-writes.md#an-import-that-skips-duplicates), [A report of counts](language/06-reads-and-writes.md#a-report-of-counts), and the decisions in the notes of areas 3, 4, 14 and 18.
- [x] **10.5 A mid-size app where rules live elsewhere**: the helpdesk in both languages, its changes and sessions are in [agent-changes](../benchmarks/agent-changes/README.md).
- [x] **10.6 The helpdesk again, on today's Jadpo**: the fresh changes H11–H20 and the owner's acceptance line are in [agent-changes](../benchmarks/agent-changes/README.md); the report is in the results pull request.
- [x] **10.7a Bringing back a hidden record**: [Restoring a hidden record](language/05-data.md#restoring-a-hidden-record), [Transitions and deletes](language/09-policy.md#transitions-and-deletes), and the decisions in the notes of [area 5](language/notes/05-data.md) and [area 9](language/notes/09-policy.md).
- [x] **10.7b A request with no body**: [A request with no body](language/07-http.md#a-request-with-no-body) and [Breaking changes](language/07-http.md#breaking-changes), and its decision in [the notes](language/notes/07-http.md).
- [x] **10.7c Copying a restricted field**: [What else shows a field](language/09-policy.md#what-else-shows-a-field) and [Acceptances](language/18-records-and-manifest.md#acceptances), the decision in [the notes](language/notes/09-policy.md), and the error page of [`policy.output_field_unproved`](errors/policy.output_field_unproved.md).
- [x] **10.7d Batches and migrations**: [`policy.batch_tenant_missing`](errors/policy.batch_tenant_missing.md), [Which tenant a run reaches](language/12-jobs-and-events.md#which-tenant-a-run-reaches), [Batches in tests](language/13-testing.md#batches), [`jadpo acceptance new`](language/14-tooling.md#jadpo-acceptance-new) and [`migration.out_of_date`](errors/migration.out_of_date.md), and the decisions in the notes of [area 9](language/notes/09-policy.md) and [area 14](language/notes/14-tooling.md).
- [x] **10.7e Fewer docs reads and error loops**: the [primer](primer.md), the `jadpo new` AGENTS.md and [`jadpo new`](language/14-tooling.md#jadpo-new), [Files and names](language/01-project-layout-and-modules.md#files-and-names), and the error pages of [`type.mismatch`](errors/type.mismatch.md) and [`naming.folded_collision`](errors/naming.folded_collision.md).
- [x] **10.8 The final measurement, on changes nothing tuned on**: the held-out changes H21–H30 are in [agent-changes](../benchmarks/agent-changes/README.md); the report is in the results pull request.
- [x] **10.9a Shorter error loops**: [`jadpo fix`](language/14-tooling.md#jadpo-fix), [`jadpo check`](language/14-tooling.md#jadpo-check) and [Error messages](language/14-tooling.md#error-messages), the decisions in [the notes](language/notes/14-tooling.md), the [CLI design language](cli-design-language.md) and the error page of [`migration.out_of_date`](errors/migration.out_of_date.md).
- [x] **10.9b A digest of the app**: [`jadpo explain`](language/14-tooling.md#jadpo-explain) and `jadpo help topic <id>` ([Commands for debugging, editors and help](language/14-tooling.md#commands-for-debugging-editors-and-help)), the `jadpo new` AGENTS.md and the [agent skill](agent-skill/SKILL.md), and the decisions in [the notes](language/notes/14-tooling.md).
- [x] **10.9c A lookup isn't a copy**: [What else shows a field](language/09-policy.md#what-else-shows-a-field), the decision in [the notes](language/notes/09-policy.md), and the error page of [`policy.output_field_unproved`](errors/policy.output_field_unproved.md).
- [x] **10.9d A field on a page's items**: [A field from a related record on a page's items](language/06-reads-and-writes.md#a-field-from-a-related-record-on-a-pages-items), and the error pages of [`query.result_field`](errors/query.result_field.md) and [`type.missing_field`](errors/type.missing_field.md).
- [x] **10.9e Find-or-create and help fixes**: a find-or-create in [What else shows a field](language/09-policy.md#what-else-shows-a-field) and the decision in [the notes](language/notes/09-policy.md), records holding `none` under a unique rule in [Unique rules](language/05-data.md#unique-rules), the `jadpo fix` hint in [`jadpo check`](language/14-tooling.md#jadpo-check) and [the notes](language/notes/14-tooling.md), and the text form of a standard type built on `Text` in `jadpo help <Type>`.
- [x] **10.10 A second final measurement, on changes nothing tuned on**: the held-out changes H31–H40 are in [agent-changes](../benchmarks/agent-changes/README.md); the report is in the results pull request.
- [x] **10.11a Ask before choosing a rule**: the `jadpo new` AGENTS.md, the [agent skill](agent-skill/SKILL.md) and the [primer](primer.md), [`jadpo new`](language/14-tooling.md#jadpo-new), [`jadpo explain`](language/14-tooling.md#jadpo-explain) and [`jadpo fmt`](language/14-tooling.md#jadpo-fmt), [Acceptances](language/18-records-and-manifest.md#acceptances), the error page of [`format.changes_required`](errors/format.changes_required.md), and the decisions in [the notes](language/notes/14-tooling.md).
- [x] **10.11b A guard is one decision**: a guard in [What else shows a field](language/09-policy.md#what-else-shows-a-field) and [Acceptances](language/18-records-and-manifest.md#acceptances), the decision in [the notes](language/notes/09-policy.md), and the error pages of [`policy.output_field_unproved`](errors/policy.output_field_unproved.md) and [`acceptance.missing`](errors/acceptance.missing.md).
- [x] **10.11c Filter by a related record**: [Filtering by a related record](language/06-reads-and-writes.md#filtering-by-a-related-record) and its decision in [the notes](language/notes/06-reads-and-writes.md), [What else shows a field](language/09-policy.md#what-else-shows-a-field), the [agent skill](agent-skill/SKILL.md), and the error pages of [`query.unknown_field`](errors/query.unknown_field.md) and [`query.condition_unsupported`](errors/query.condition_unsupported.md).
- [x] **10.11d A query that sees the bin**: [Records a lifecycle hides](language/06-reads-and-writes.md#records-a-lifecycle-hides) and its decision in [the notes](language/notes/06-reads-and-writes.md), [Restoring a hidden record](language/05-data.md#restoring-a-hidden-record), [What else shows a field](language/09-policy.md#what-else-shows-a-field), the [agent skill](agent-skill/SKILL.md), and the error pages of [`query.include_hidden_unused`](errors/query.include_hidden_unused.md) and [`query.unknown_section`](errors/query.unknown_section.md).
- [x] **10.12 A third final measurement, on changes nothing tuned on**: the held-out changes H41–H50 are in [agent-changes](../benchmarks/agent-changes/README.md); the report is in the results pull request.
- [x] **10.13 What building Selling found**: [Tenant proof across actions](language/09-policy.md#tenant-proof-across-actions), signing out everywhere under [Starting and ending a session](language/08-identity.md#starting-and-ending-a-session) and its naming in [the notes](language/notes/08-identity.md), `text.from` under [Values as text](language/19-standard-library.md#values-as-text-from-parse-and-format), [What can be sorted](language/06-reads-and-writes.md#what-can-be-sorted) and [`query.order_field`](errors/query.order_field.md), and the baseline under [`jadpo check`](language/14-tooling.md#jadpo-check) and [`acceptance.unmatched`](errors/acceptance.unmatched.md).
- [x] **10.13b Exact-email lookup and scopes on issued tokens**: [Looking up one person by email](language/15-personal-data.md#looking-up-one-person-by-email) and [`policy.lookup_unchecked`](errors/policy.lookup_unchecked.md), [Narrowing an API token to scopes](language/08-identity.md#narrowing-an-api-token-to-scopes), [Deleting someone who signs in](language/08-identity.md#deleting-someone-who-signs-in), and their decisions in the notes of areas [8](language/notes/08-identity.md), [9](language/notes/09-policy.md) and [15](language/notes/15-personal-data.md).
- [x] **10.14 A final measurement anyone can rerun**: in [agent-changes](../benchmarks/agent-changes/README.md), `measure.py` runs a held-out set on several models and writes the report's tables, cost per correct change included, `writer-brief.md` briefs the next set's blind writer, Claude Code runs Opus 5.5 on the subscription in its own sandbox, and a run's PostgreSQL socket no longer depends on its label.
- [x] **10.15 Three models on a fresh held-out set**: the held-out changes H51–H60 are in [agent-changes](../benchmarks/agent-changes/README.md); the report is in the results pull request.
- [x] **10.15c Reading an Int in the form it is written**: [Numbers in JSON](language/02-values-and-types.md#numbers-in-json) and its decision in [the notes](language/notes/02-values-and-types.md).
- [ ] **10.16 A real product, grown large in both languages** `opus · high`
  after 10.15 (Richard, 2026-11-27): does TypeScript lose more than Jadpo as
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

## What the 0.2.0 run found

- [ ] **A16 Run the sign-in half again** **needs a maintainer** after 0.3.0: the
  same brief as 0.1's run, sign-in, roles and reminders included, the only way
  to judge A7, A10 and A11. Until then, no public claim that sign-in is fixed.

What the Reddit thread found (Richard, 2026-11-03):

- [x] **A19 Typed holes**: [Typed holes](language/02-values-and-types.md#typed-holes) and [`type.hole`](errors/type.hole.md).

Not scheduled: a way to write a query the language can't express. Richard
will work through it and other solutions later; don't design or build one
until then.

## The public registry

The registry at jadpo.dev ([External services](language/11-integrations.md#the-public-registry)).
The application itself is built in the jadpo.dev repository against
[the registry protocol](language/11-integrations.md#the-registry-protocol);
these chunks are what is left on either side.

- [x] **R10b What an app's contract run sends**: [Reporting what a package can't decode](language/11-integrations.md#reporting-what-a-package-cant-decode), [`package.decode_reports_invalid`](errors/package.decode_reports_invalid.md) and the decision in [the notes](language/notes/11-integrations.md).
- [ ] **R13 A provider's own package** `opus · high`: area 11, "Names and
  publishers" and "The registry protocol"; its notes, "A provider's own
  package". The package's answer saying it is the provider's own, `jadpo
  package add`, `show` and `search` printing it, and a reserved brand name
  allowed only to a publisher who proved its domain, against the local
  registry the tests use. Done when a proved publisher's package there
  prints as the provider's own, and an unproved one taking `Stripe` is
  refused.
- [ ] **R11 What the registry application has left** **needs a maintainer**
  to start the jadpo.dev session, after R10: area 14, "Suggestions" and "The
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
- [ ] **R12 Jadpo HQ** **needs a maintainer**: area 14, "HQ's agent" and
  "`jadpo suggest`". The service `jadpo suggest share` sends to, built against
  the protocol its local fake speaks today.

## Reviewing a change

What shows a developer why Jadpo is worth trying, so it comes ahead of the
work below (Richard, 2026-11-08).

- [ ] **U1 The review web view** **needs a maintainer**: Richard plans it and
  its design first (2026-11-08), then `opus · high`: area 17, "Reviewing a change"
  and "The web view". A static page in `build/review/` written by `jadpo
  approval`, from the report's JSON: decisions first, each with its state and
  the command that writes its acceptance, then the change in the report's
  order, the graph of the change as a flow chart, each path opened to see what
  surrounds it, what the change newly reaches, and links from every line to
  its source. A button copies the selected nodes' keys and the reviewer's
  request for a coding agent, and nothing written in the change. No accounts
  and no approvals; acceptances stay files. Done when a change to the golden
  todo opens as this page and CI can publish it beside the pull request.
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

## After the first build, in order

1. Personal data (area 15), with encrypted fields and keys held as data
   (area 19, "Encrypted fields" and "Language gaps this page depends on")
   and `crypto.verify_totp`: split by size (2026-10-31) into P1 to P12,
   taken in order.
   - [ ] **P10 What keys held as data allow** `opus · high` after P9:
     area 19, "Hashing and cryptography" and "Signed tokens".
     `crypto.verify_totp` (RFC 6238's vectors, one step either side),
     HS256 in `crypto.verify_jwt` with a shared secret held as data, and
     signatures with a key per device. To settle with a maintainer
     first: which HMAC `verify_totp` uses, since the page allows no
     SHA-1, RFC 6238's default, and points two-factor codes at a package.
     Done when each is checked against its standard's known answers on
     both executors and built for WebAssembly.
2. Remaining built-in services (area 16): files, flags, audit, search
   and monitoring thresholds, with the `ThresholdChange` acceptance for a
   threshold raised or removed: split by size (2026-10-31) into B1 to
   B13, taken in order. B1 to B8 build files outwards from what a field
   holds; B9 to B13 touch other crates and pages and may run beside them.
   The disk driver in production moved here from item 5; the `search`,
   `bot_check` and `scanning` capabilities and image variants stay under
   item 5; the `telemetry:` section and custom metrics are item 13.
   - [x] **B16 What the audit trail keeps**: area 16, "Personal data in a history" to "Erasure and the records it keeps", and its notes, "What the audit trail keeps, as built"; area 15, "What erasure reaches".
   - [ ] **B17 Flags for named tenants** `opus · high`: area 16, "A flag
     for each tenant", "Who gets which value", "Flag rules: declaring,
     reading, testing" and "Flag rules: changing, listing, removing"; area
     14, "`jadpo flags`". `by: FlagKey.tenant`, reads naming the tenant
     (`flag.tenant_read`), named tenants and a percentage of tenants,
     `jadpo flags set --tenants`, and `GET /flags?tenant=` for a member. Done
     when one company's users all get the flag set for it, in a route and a
     subscriber, on both executors, and a non-member's `GET /flags` leaves
     it out.
   - [ ] **B18 Turning a rate limit off** `opus · high`: area 16, "Turning a
     limit off: `rate_limit: none`"; area 7, "The public API record" and
     "OpenAPI"; area 18, "Acceptances". `rate_limit: none` on a route or an
     API, `PolicyChange.rate_limit_removed`, `rate_limit none` in the
     record, `x-jadpo-rate-limit` and `jadpo routes`, a refused credential
     still counted and generated routes kept. Done when a route with it
     takes a thousand requests a minute natively and on workerd, and
     `jadpo check` fails until its acceptance is there.
3. Debugging and review (area 17): `why` for anything but a schedule,
   `jadpo trace` and the timelines (the trace `--keep-failed` keeps, each
   step's state, an email's link to its trace), `test new --from` and
   `--from-event`, `call`, mapped `.jadpo` stacks and `jadpo incident`.
   - [x] **E0 The request timeline and `jadpo trace`**: area 17, "The request timeline in `jadpo dev`" and its "What is built", and its notes, "How the request timeline is kept and read"; area 13, "Keeping a failed test's database: `--keep-failed`"; area 16, "The inbox page".
   - [x] **E0b The other forms of `jadpo why`**: area 17, "`jadpo why`: why the language decided something" and its "What is built", and its notes, "How `jadpo why` reads its answers"; area 14, "Commands for debugging, editors and help"; `cli.why_arguments`.
   - [ ] **E0c `test new --from` and `--from-event`** `opus · high` after
     E0b: area 17, "Capturing a failing request as a test", "What the
     captured test holds" and "From a production event"; area 13, "Shared
     test data: fixtures". `jadpo dev`'s timeline keeping the full request
     for this alone, in `build/dev/`; a route test written beside the
     route, replaying it, the records it read as fixtures through the
     entities' generated operations, personal fields replaced with
     generated values, provider calls as `fakes:`, asserting what was
     observed; `--from-event <file>` writing the same without fixtures.
     Done when the page's captured test is written from a recorded
     request and fails until its assertion is changed, and no personal
     value reaches the test file.
   - [ ] **E0d `jadpo call`** `opus · high` after E0c: area 17, "Running a
     query or action: `jadpo call`", "Policy always applies" and "Writes,
     on your machine only". One query or action against the local
     database, `--input` JSON in and JSON out, `--as <user id>` through
     the generated principal, no caller otherwise, `--rollback`, refused
     against an environment marked production, each call recorded in the
     timeline so `jadpo trace` shows it. Done when the page's two examples
     run, a refused grant answers as through a route, and `--rollback`
     leaves the database as it was.
   - [ ] **E0e Mapped `.jadpo` stacks and `jadpo incident`** `opus · high`
     after E0d: area 17, "Errors point at the `.jadpo` line" and
     "Production incidents after the code has changed"; area 18,
     "Production builds" and "Stable identity"; area 14's paragraph on
     `jadpo incident`. The compiler's source map, every logged frame rewritten
     to `.jadpo` on the native target and WebAssembly alike, runtime
     frames as `runtime: <component>`; the commit in the build stamp;
     `jadpo incident [file | -]` finding the events in log text, naming
     the line then and now by stable identity, or saying it changed, was
     removed or split. Done when the page's fault event and incident
     screen come out of a compiled deployable on both targets.
   - [x] **E1 Path IDs on requests and `jadpo path`**: area 16, "Path IDs" and "The manifest protocol", and its notes, "How a request's path is written" to "`jadpo path`"; area 14, "`jadpo path`"; compiler-runtime §2.6, "Request paths".
   - [ ] **E1b Path coverage, production evidence and replay**
     `opus · xhigh` after E1, split from it (2026-11-29) once requests
     carried path IDs: area 16, "Setting and changing them"; area 17,
     "Coverage by path", "Production in review", "Replaying a production
     request" and "Query cost of a change". Path coverage in `jadpo
     test`, production path counts and query cost in review, metrics for
     each flag value's path, a webhook's request's path, and `jadpo
     replay`. Done when `jadpo test` reports which paths its tests ran
     and a replayed production request gives the same results.
4. Tooling completeness (area 14): interactive tests, full completion.
   - [ ] **T5 Generated CI** `opus · high`: area 14, "Generated CI" in
     "Tools for agents", and "`jadpo new`"; its notes, "What generates a
     project's CI". `jadpo ci` running check, `fmt --check`, every test,
     every deployable's build and, with a registry package, `package
     audit`, in order and stopping at the first failure, with `--json`;
     `jadpo ci init github` and `gitlab`; `jadpo new` writing GitHub's
     file, `--ci gitlab` and `--ci none`, and the scaffold's one hidden
     folder said on the page. "The `jadpo` command" is at its 3,000-word
     limit, so split it to list `ci`. Done when `jadpo ci` on the golden
     todo runs each step in order and stops at a check error before any
     test, and the written workflows pass `actionlint` with every action
     pinned to a commit.
5. Packages and capabilities after the first build (decided 2026-10-16):
   services run by Jadpo (`runs:`, Docker or Podman hidden behind
   `jadpo services`, and `jadpo dev` starting them); the `documents`
   capability, with its `Document` base and `documents/` folder; OAuth grants
   per owner (`grants:`, `on_behalf_of:`, `OAuthGrant`, `jadpo dev grants add`,
   grants as test fixtures, and calling an operation whose scope the grant
   doesn't request refused when compiling, area 11, "Mistakes not reported
   yet"); search (an engine's `store:` and `jadpo
   search reindex`), `bot_check` and `scanning` capabilities, with image
   variants, each with its fake; `jadpo watch`; a service's new or
   changed container image and its `outbound:` grants, each with a
   `PackageChange` acceptance; packages from other Jadpo
   apps (`jadpo package add` from a folder or a URL) and the cross-app break
   check; choosing a provider when deploying,
   when an app other people run needs it.
   - [x] **C1b Outgoing webhooks to customers' addresses**: area 16, "Outgoing webhooks", and its notes, "Addresses customers register, as built" and "Delivering to customers' addresses"; compiler-runtime, "Addresses customers register".
   - [ ] **K1 Importers other than OpenAPI** `opus · high`, when first
     needed: area 11, "An importer" and "Installing safely"; area 14,
     "Commands for packages". `smithy`, `postman`, `har` (a capture's
     operations) and `dts`.
   - [x] **K2 What else a provider call can be**: area 11, "How provider calls are made", "How connections to packages are read" and "How webhooks are received", and its notes.
   - [x] **K4 Capability mappings and conformance suites**: area 11, "How a package provides a capability" and "Proving a package works"; area 14, "`jadpo package conform`"; and the notes for area 11.
   - [x] **K4b The conformance run a release shows**: area 11, "Proving a package works", "What a release shows" and "The verifier"; area 14, "`jadpo package check`" and "`jadpo package verify`"; and the notes for area 11.
   - [x] **K5 Types from recordings and recipes' tests**: area 11, "Recordings" and "Package subscribers and recipes in `sample/`"; area 14, "`jadpo package record`"; and the notes for area 11.
   - [x] **K6 What's left of `ai`**: area 21, "Keeping prompts and answers" and "Streams, embeddings and the OpenAI and Anthropic packages"; and the notes for area 21.
   - [ ] **K7 What a package reads, and `jadpo package outdated`** `opus ·
     high`: area 11, "What package code may do"; area 18, "Which packages
     have a newer release"; area 14, "Commands for packages", at its
     3,000-word limit, so split it to list `outdated`. `package.reads_app`
     for a `use` line leaving a package, the app's own integration
     included; `outdated` over registry and git packages with `--json`;
     `update --to <version> --plan`, a downgrade included. Done when a
     package reading `shared/` is refused with its page, and `outdated`
     lists the delivery desk's packages against the local registry the tests use.
   - [ ] **K8 Personal-data labels on what a package sends** `opus · high`
     after K7: area 15, "What a package sends" and "What the compiler
     checks"; area 11, "Shape and name detection", "How the surface and
     the publishing bar work" and "How a release's facts, change record
     and fingerprints are worked out". `personal: none`,
     `package.personal_unlabelled` at the bar and in an app's own
     integration, `data.personal_into_unmarked`, the facts and change
     record, and every package in this repository's examples and fixtures
     labelled. Done when an unlabelled sent field fails `jadpo package
     check`, and an app sending an `Email` into a `none` field is refused
     naming its host.
6. Product work: the developer console and MCP, acting as an OAuth
   provider, D1 (area 5, "Actions on D1", with `jadpo sql` for SQLite) and
   row-level security (opt-in, design notes for area 6). The console holds
   telemetry, the schedules' timeline and the dev inbox's page, and `jadpo
   mcp` an agent's proposed thresholds (area 16, "Setting and changing
   them").
7. A versioned application contract for frontend clients: a public contract
   derived by the compiler, client consumption declarations and generated
   TypeScript bindings (a React example first); presentation stays in
   ordinary frontend code.
8. `jadpo docs` or `jadpo mcp` serving the bundle offline
   ([documentation](documentation.md), "Not decided yet").
9. [ ] **D18 Areas by name** `opus · medium`: command and error pages and CLI strings saying "Area 14" or "(area 12)" name the area instead, as the [writing guide](writing.md)'s "Link by name, never by number" says.

10. Data and queries (areas 5, 6, 19 and 20), added by the audit of
    2026-11-08. Each keeps every test passing on both executors.
    - [x] **Q2b A one-step update that refuses**: a construction over
      stored fields in an update by `id`'s `set:` mapping the rules it can
      break, checked by the statement's `WHERE`, in area 6, "A one-step
      update that refuses", and its notes.
    - [x] **Q3 What `jadpo migrate new` still refuses**: a new `pattern:` and
      a computed backfill for a field that allows less, in area 5, "Changing
      what a field allows", and its notes, "Refits".
    - [x] **Q3b The rest of what `jadpo migrate new` refuses**: a column
      type changed by the rename pattern, and backfills in Jadpo reading
      and filling values held in several columns or as JSON, in area 5,
      "Changing a column's type" and "How a backfill runs", and its notes.
    - [x] **Q3c `CHECK` constraints holding fields' rules**: area 5, "A field's rules in the database", and its notes, "When a refit's narrower rule becomes a check".
    - [x] **Q12 Unique values with an empty part**: area 5, "A value with
      an empty part", and its notes, "Unique over empty parts".
    - [x] **Q4 A `geo.` condition in an include or an aggregate**: an
      include's rows rechecked in code and an aggregate counting the
      records the code keeps, in area 20, "In an include or an aggregate",
      and its notes.
    - [x] **Q5 Reading a second store**: reads of another store in a
      read-only snapshot of its own, outside the action's transaction, in
      area 6, "One store per action" and "Which isolation level an action
      runs at", and its notes; compiler-runtime, "Isolation and migrations".
    - [ ] **Q6 A database only when something needs one** `opus · high`, with
      the first feature that can run without one: area 5, "Stores".
    - [x] **Q7 A standard type swapped under stored data**: the swap's
      records, migration and acceptances, in area 19, "Swap to the standard
      type", and its notes, "A swap under stored data".
    - [x] **Q11 Born names kept for every rename**: a variant and a field
      inside JSON stored by born name, and a born name written by hand
      refused, in area 5, "What a rename keeps", area 14, "`jadpo rename`",
      area 18, "Stable identity", and their notes.
    - [x] **Q8 The Redis driver**: `Driver.redis` natively and on Workers,
      and rate limits counted there, in area 16, "Where the counts are kept",
      "A Redis store on Workers" and "The Redis driver", and its notes; area
      11, "No presets, no dependencies"; compiler-runtime §2.6, "What both
      executors share, and round trips".
    - [x] **Q9 Caches**: a query's `cache:` in Redis or `Driver.memory`, the
      `Jadpo-Revision` header, caches in tests and erasure reaching every cache,
      in area 5, "Caches", and its notes; area 6, "Where a read comes from";
      area 7, "Write revisions"; area 16, "How a cache is kept"; compiler-runtime,
      "Caches".
    - [x] **Q10 Entities and geometries in Redis**: area 5, "Entities in Redis", and its notes; area 6, "Reading and writing entities in Redis"; area 16, "How an entity is kept"; area 20, "What is built"; compiler-runtime, "Entities in Redis".
    - [x] **Q9b Record caches**: area 5, "A record cache", and its notes, "Record caches, as built"; area 9, "Caches and personal data"; area 15, "Sensitive fields"; compiler-runtime, "Record caches".
    - [ ] **Q13 A map literal with entries** `opus · high`: area 2, "A map
      literal" and "Collections"; area 3, "Constants"; area 19, "Maps" and
      "`LocalisedText`". `["key": value]` where a map is expected, typed
      from its place, keys only literals and variants
      (`type.map_literal_key`), a repeated key `type.invalid_literal`, a
      named map's lengths checked while compiling, held by a constant,
      formatted as a list's items, on both executors. Done when the page's
      delivery charges are a `check` block whose tests pass interpreted
      and compiled, and area 19's notes on building maps with `map.with`
      say what is true.
    - [ ] **Q14 Rules across an entity's fields** `opus · high`: area 5,
      "Rules across an entity's fields" and "A field's rules in the
      database"; area 6, "When a write is refused" and "A one-step update
      that refuses"; area 2, "Rules across fields"; area 15, "What erasure
      reaches". `rule` on an entity, each write proved or mapped in
      `conflict:` keyed `Entity.rule`, an update by `id` checking it in its
      statement, `CHECK` constraints `<table>_<rule>_rule` through
      migrations, the check on read, and a rule reading an erased field
      refused. Done when the page's booking is a `check` block, and a write
      that breaks the rule is refused by the action on both executors and
      by PostgreSQL for a row written around Jadpo.
    - [ ] **Q16 A record's version and conditional headers** `opus · high`:
      area 6, "A change made from an old copy"; area 7, "Conditional
      headers" and "A `GET` that runs an action"; area 5, "Fields and their
      settings". `RecordVersion` kept in each change's statement, Redis's
      revision and D1's version column as it, `expected_version:` on
      updates, transitions and deletes mapped under `conflict:`, `If-Match`
      and `If-Unmodified-Since` answered 412, and a `HEAD` keeping no
      events. Done when two renames from one copy end in one
      `TodoChanged` on both executors, a counter beside them still
      commits, and a `HEAD` of area 7's dish route emits nothing.
    - [ ] **Q15 Clearing only the cache entries a change affects** `opus ·
      xhigh`: area 5, "What a change clears" and its notes; area 16, "How a
      cache is kept"; area 14, "The `build/` folder" (the query report);
      compiler-runtime, "Caches" and "Record caches". Entries kept apart by
      each `==` against an argument and by tenant, with a generation per
      value; a write's statement giving the old values of the fields that
      decide them; a record cache cleared by `id`; everything else by
      entity, as now. Done when, on both executors, a change to a product
      leaves another category's cached page served from the cache, moving
      it clears both categories, one tenant's change clears nothing of
      another's, and a cascade still clears the entity.
    - [ ] **Q17 Totals the runtime keeps** `opus · xhigh` after Q14 and Q15:
      area 5, "Totals the runtime keeps"; area 6, "Counters and other
      one-step updates" and "A one-step update that refuses"; area 9,
      "What else shows a field"; area 18, "Acceptances". `total: count(...)`
      and `sum(...)` with a condition, kept in each counted record's write
      (old values read in its statement, as Q15 reads them), a bound on the
      total's type refusing the write, cascades, purges and erasure kept,
      queries ordering by it, its proof as a stored copy, and its migration
      and the next working it out. Done when the page's cheer count holds
      through a create, a move, a delete, a cascade, a purge and an erasure
      on both executors, a bound refuses the second of two racing creates,
      and a public count over private cheers needs its acceptance.
11. Background work and tests (areas 12 and 13), added by the audit of
    2026-11-08.
    - [x] **J3 Delivery and operator gaps**: area 12, "How long between tries", "Running background work" and "Watching schedules", and its notes; `cli.signal_handler_failed`'s page.
    - [x] **J4 File writers over a provider's list**: area 19, "`json_lines`"; area 12, "How an export's run is kept", and its notes.
    - [x] **W1 Data builders and `assert emitted`**: area 13, "Data builders", "Events and query cost" and its notes; compiler-runtime §2.5, "Data builders and `assert emitted`".
    - [x] **W2 Generated tests**: area 13, "Tests generated for each route" and its notes; compiler-runtime §2.5, "Generated tests".
    - [x] **W2b The generated erasure test**: area 13, "Tests generated for each route" and its notes; area 15, "Export"; compiler-runtime §2.5, "The generated erasure test", and §2.6, "Route tests on workerd".
    - [x] **W3 What a failed test reports**: area 13, "What a failed test reports" and its notes; compiler-runtime §2.5, "What a failed test reports".
12. Sign-in and scopes (areas 8, 9 and 19), added by the audit of
    2026-11-08.
    - [x] **N1 GitHub sign-in**: area 8, "GitHub" and its notes; compiler-runtime, "Sign-in providers".
    - [x] **N1b Token subjects**: area 8, "`subject:`" and "`external_token`", and its notes; compiler-runtime, "Signed sessions".
    - [ ] **N1c Sign in with Apple** **needs a maintainer**: area 8,
      "Providers". `Driver.apple`, once a maintainer decides how its client
      secret is configured (an ES256 token the app signs with its private
      key, team ID and key ID) and how its `form_post` callback is taken,
      which needs a binding cookie a cross-site `POST` carries.
    - [x] **N2 Scopes**: area 9, "Scopes" and its notes; area 8, "`external_token`" and its notes; area 13, "Signing in for a route test"; compiler-runtime, "Scopes".
13. Telemetry other services can read (areas 16, 17 and 18), added
    2026-11-14. Apps chained across Jadpo and other services, traced end to
    end, with what a monitoring, analytics or backup service needs to read
    them, and nothing such a service gets that any other vendor couldn't
    use: a vendor stays an endpoint and a header. E1, in item 3, puts path
    IDs on requests.
    - [x] **O1 The `telemetry:` section**: area 16, "Telemetry", "Custom metrics" and its notes; area 17, "Traces, metrics and logs in development"; area 14, "`jadpo traces`, `jadpo metrics` and `jadpo logs`"; compiler-runtime §2.6, "Telemetry".
    - [x] **O2 Trace context and outside request IDs**: area 16, "Trace context and request IDs from outside" and its notes; area 11, "How the API is reached: `provider.jadpo`" and "How webhooks are received"; area 7, "How failures reach the client"; compiler-runtime §2.6, "Trace context from outside".
    - [x] **O3 The build manifest as an open protocol**: area 16, "The manifest protocol" and its notes; area 14, "`jadpo manifest`"; area 18, "Production builds"; compiler-runtime §2.6, "The manifest protocol".
    - [x] **O4 Who may read an app's telemetry**: area 16, "Who may read the telemetry" and its notes, "Roles in the manifest protocol"; area 9, "The permissions report", and its notes, "What a role sees, as built"; area 18, "Production builds", and its notes; compiler-runtime §2.6, "The manifest protocol".
    - [ ] **O5 What a backup service reads** **needs a maintainer**: area
      15, "What erasure doesn't rewrite"; area 19, "Encrypted fields". The
      erasure log's replay on restore is designed; how a service outside
      the app reads the log, and holds the keys a restore needs apart from
      the backups, isn't.
    - [x] **O6 When the collector can't be reached**: area 16, "When the collector can't be reached", and its notes; area 14, "What it logs"; compiler-runtime §2.6, "When the collector can't be reached".
14. What waits on someone else, added by the audit of 2026-11-08. These
    can't start until what each names has happened.
    - [ ] **L1 Lists that need a licence** **needs a maintainer**: area 19,
      "What is built". The UK modulus check in `BankAccount`, on Vocalink's
      permission to ship its tables; checking `UnLocode`, `IataAirport`,
      `IcaoAirport`, `IataAirline` and `Icd10Code` against their lists, on
      licences that allow shipping them.
    - [x] **L2a Age ratings, sizes and symbologies**: area 19, "Age ratings", "Sizes" and "Barcodes, amounts and ratings", and its notes' decisions "More age-rating bodies", "More size systems" and "More symbologies".
    - [ ] **L2b Legacy encodings in the file readers** `opus · high`: area 19,
      "`csv`" and "`json_lines`". Reading the legacy encodings a format
      declares.
    - [ ] **L2c A calendar file's writer** `opus · high`: area 19, "Calendar
      events" and "Storing an event". RFC 5545's line folding and carriage
      returns, and `UID` and `DTSTAMP` from the app's own identity and times.
    - [ ] **L2d An XML byte format** `opus · high`: area 11, "Webhooks that
      need a reply". Twilio's TwiML replies.
    - [ ] **L2e Two kinds of mail, and bulk mail** `opus · high`: area 11,
      "How a package provides a capability"; area 16, "The score's checks".
      Two kinds of mail through two connections; the unsubscribe check, with
      bulk mail.
    - [ ] **L2f A provider's own DNS records** `opus · high`: area 16, "`jadpo
      email check-domain`".
    - [ ] **L2g Kafka as a built-in driver** `opus · high`: area 11, "Queues".
    - [ ] **L2h Gemini's envelope** `opus · high`: area 21, "A package filling
      `ai`".
    - [x] **L3 Language questions the pages leave open**: each decision is written on its area page and as a row of its notes' Decisions: area 2, "A map literal"; area 5, "Rules across an entity's fields", "Totals the runtime keeps" and "What a change clears"; area 6, "A change made from an old copy"; area 7, "Conditional headers" and the notes' "A `GET` that counts what it serves"; area 4's notes, "A stream failing after its headers"; area 14, "Generated CI"; area 16, "A flag for each tenant", "Turning a limit off" and "What isn't built in"; area 11, "What package code may do" and "Names and publishers"; area 18, "Which packages have a newer release"; area 15, "What a package sends".

## How we work

- Branch from `main` for each chunk; commit and push often; squash-merge through a
  pull request, its title the Conventional Commit for the whole change.
  Never put a worktree under `/private/tmp`.
- `tools/verify.py` output and the tests are the evidence. No evidence
  packets, per-step reviews, timing logs or plan documents.
- One independent review per phase, not per chunk, by two reviewers:
  soundness, and architecture for the phases ahead.
- Update this page when a chunk finishes or the order changes, and nothing
  else.
