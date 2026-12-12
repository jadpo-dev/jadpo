# Jadpo roadmap

**Updated:** 2026-12-03. This page is the only list of outstanding work: the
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

An open chunk is one list item: its id and title in bold, its tag, and
**needs a maintainer** with what is to be decided where a decision comes
first, followed by a line "Recommended: …"; then the area sections it
touches, what it builds and "Done when". Its last line names the rows of
the area pages' "What is built" tables it builds, each by the start of the
row's first cell: `Rows: area 8, "Driver.apple"; area 11, "OAuth grants".`
Every row that isn't Built is named by an open chunk, and no open chunk
names a row that is. A chunk that builds only part of a row leaves the row
saying what is still missing. `tools/checks/roadmap_coverage.py`, in the
gate, holds the two in step, so a row that comes to say something isn't
built needs a chunk, or a line on one, in the same pull request.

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
  Rows: area 5, "PostgreSQL over TLS and through Hyperdrive"; area 16,
  "Rate limits".
- [x] **PQ1 Post-quantum key exchange for outbound TLS**: "TLS through the transport" in [compiler-runtime](compiler-runtime.md).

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

## What building an app on 0.7.0 found

Richard, 2026-12-12: gaps found while building an offline-first app with
web, iOS, Android and desktop clients. Taken in this order, before the
chunks below.

- [ ] **F5 Two small fixes** `sonnet · high`: a sign-in send limit
  (area 8, the magic-link table's `resend_after:` and `codes_per_hour:`)
  follows `jadpo test`'s clock (area 13, "Controlling time"), so a test
  that signs in twice advances the clock instead of waiting; and `order:`
  by a `Uuid` is allowed, as `query.order_field` and area 6, "Order and
  pages", already say (`<` and `>` on a `Uuid` stay refused). Done when a
  test signs in twice with no wait and a query ordered by a `Uuid` field
  runs on both executors and PostgreSQL.
- [ ] **F1 Calls from another origin** `opus · high`: area 7 and area 8,
  "`browser_session`". An API's `allowed_origins:` lists the origins a
  browser may call it from; Jadpo answers preflight requests and sends
  the CORS headers, with `Vary: Origin`, only to a listed origin, and
  never a wildcard with credentials. The `browser_session` cookie stays
  `SameSite=Strict`: an origin on the same site (`app.example.com` calling
  `api.example.com`) sends it; an origin on another site (a desktop
  webview's `tauri://localhost`) signs in with a token instead, and
  `jadpo check` says so when it lists one with `browser_session` as the
  only sign-in. Record the setting's exact shape on area 7. Done when a
  same-site page signed in by cookie, and a cross-site origin with a
  token, each call the API from a browser test, and an unlisted origin
  gets no CORS headers.
- [ ] **F2 An id the caller supplies** `opus · xhigh`: reopens area 5's
  notes, "Identity" question 1, for offline-first clients that must know
  a new record's id before they reach the server. An entity opts in; the
  id is a UUID v7, refused when its time is far in the future (record the
  window); a taken id fails as a conflict, the same failure whether the
  row is in this tenant or another, so it reveals nothing; generated ids
  stay the default. Update area 5, area 6 and their notes. Done when a
  record created with a supplied id is then updated by that id, and a
  second create with the same id is refused, on both executors.
- [ ] **F3 Joining by an invitation** `opus · high` **needs a maintainer**,
  parked by Richard on 2026-12-12: no area page says how someone who isn't
  a member joins a tenant (area 9 lets a non-member's membership in only
  when founding, or through the system where someone belongs already, and
  no read reaches a tenant's invitation before joining). Recommended: an
  `invitation:` section on an app-written entity, as `membership:` is,
  naming its scope, a unique hashed token, a role and an expiry, and a
  generated `<Entity>.redeem(token)` that deletes the matching unexpired
  invitation and lets the caller's membership with its role join, the same
  failure for a wrong, used or expired token. Rejected for now: three
  narrower rules (a `lookup` on a hashed field, a delete under the listed
  line, a membership scoped from it), which leave expiry and role to the
  app. Area 8, "Starting
  and ending a session", and area 11, "What isn't a package". An
  invitation stays app-written, so this chunk writes it as a guide: an
  owner makes a link or a code with a role, and the person holding it
  joins the tenant. Whatever stops that being written today (someone who
  isn't a member can't read the invitation under tenancy) is fixed in
  the smallest way the pages allow; if that needs a language choice they
  don't make, stop and ask with a recommendation. Done when the guide's
  code passes `jadpo test`, including an expired, used and wrong-tenant
  invitation.
- [ ] **F4 A generated TypeScript client** `opus · xhigh` **needs a
  maintainer** to approve the design first: the first chunk of item 7
  below. The app's public contract as the compiler derives it, and a
  TypeScript client generated from it (types for inputs, outputs and
  failures, one function per route, sign-in by cookie or token), with a
  React example. Done when the golden todo's web client is written
  against the generated client and its tests pass.
- [ ] **F6 Readers chosen per record** `opus · xhigh` **needs a
  maintainer** to approve the design first: area 9, "Grants" and "How
  roles combine". Grants only add up, so an app can't say "everyone in
  the household, unless this list is private, then only the people it
  names", nor give an item that sits on several lists the readers of all
  of them. Design, for approval: a role grant that holds only when the
  record's own fields say so; a grant naming a list of accounts the record
  holds; and readers reached through a link to other records (an item's
  lists), without copying readers onto each record. Proved as every grant
  is (what reaches an output, a stored copy, a query's `where:`), on both
  executors and in the SQL a read becomes. Done when a list shared with
  chosen people, and an item on two such lists, are read only by the
  people they name, in a test on PostgreSQL.
- [ ] **F7 Pointing to the right name** `sonnet · high`: when a name isn't
  declared but a standard operation means the same (`list.length` for
  `list.count`), `semantic.unknown_name` says which, from a list of the
  common names from other languages kept beside the standard library
  (area 19), and Jadpo keeps one name per operation. And the warning that
  a driver connection keeps a person's data after erasure (area 15,
  "Erasure at providers") names the acceptance that allows it,
  `ErasureNotPossible.data_stays`. Done when both show in `jadpo check`'s
  output and their error pages' examples.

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
     Rows: area 19, "What keys held as data allow".
   - [x] **P13 Retention on an event's or an email's field**: area 15, "On an event's or an email's field" and "When it runs", and its notes, "Retention on an event's or an email's field (chunk P13)"; area 12, "Where the event is kept" and "The purge schedule"; area 16, "Email and personal data".
2. Remaining built-in services (area 16): files, flags, audit, search
   and monitoring thresholds, with the `ThresholdChange` acceptance for a
   threshold raised or removed: split by size (2026-10-31) into B1 to
   B13, taken in order. B1 to B8 build files outwards from what a field
   holds; B9 to B13 touch other crates and pages and may run beside them.
   The disk driver in production moved here from item 5; the `search`,
   `bot_check` and `scanning` capabilities and image variants stay under
   item 5; the `telemetry:` section and custom metrics are item 13.
   - [x] **B16 What the audit trail keeps**: area 16, "Personal data in a history" to "Erasure and the records it keeps", and its notes, "What the audit trail keeps, as built"; area 15, "What erasure reaches".
   - [x] **B17 Flags for named tenants**: area 16, "A flag for each tenant", "Flag rules: declaring, reading, testing" and "Flag rules: changing, listing, removing", and its notes, "Where named tenants are kept" to "`jadpo flags list` with tenants"; area 14, "`jadpo flags`"; [`flag.tenant_read`](errors/flag.tenant_read.md).
   - [x] **B18 Turning a rate limit off**: area 16, "Turning a limit off: `rate_limit: none`", and its notes, "Turning a rate limit off, as built"; area 7, "The `x-jadpo` fields" and "Breaking changes"; area 18, "Acceptances" and "What a first record holds".
3. Debugging and review (area 17): `why` for anything but a schedule,
   `jadpo trace` and the timelines (the trace `--keep-failed` keeps, each
   step's state, an email's link to its trace), `test new --from` and
   `--from-event`, `call`, mapped `.jadpo` stacks and `jadpo incident`;
   `jadpo watch`, from item 5.
   - [x] **E0 The request timeline and `jadpo trace`**: area 17, "The request timeline in `jadpo dev`" and its "What is built", and its notes, "How the request timeline is kept and read"; area 13, "Keeping a failed test's database: `--keep-failed`"; area 16, "The inbox page".
   - [x] **E0b The other forms of `jadpo why`**: area 17, "`jadpo why`: why the language decided something" and its "What is built", and its notes, "How `jadpo why` reads its answers"; area 14, "Commands for debugging, editors and help"; `cli.why_arguments`.
   - [x] **E0c `test new --from` and `--from-event`**: area 17, "Capturing a failing request as a test" and its "What is built", and its notes, "How a captured test is written"; `cli.test_arguments`.
   - [x] **E0d `jadpo call`**: area 17, "Running a query or action: `jadpo call`", "Policy always applies" and "Writes, on your machine only", and its notes, "How `jadpo call` runs"; area 14, "`jadpo call`".
   - [x] **E0e Mapped `.jadpo` stacks and `jadpo incident`**: area 17, "Errors point at the `.jadpo` line" and "Production incidents after the code has changed", and its notes, "How a stack is mapped and `jadpo incident` explains an event"; area 18, "Production builds" and "A production incident traced to source"; area 14, "Commands for debugging, editors and help".
   - [x] **E1 Path IDs on requests and `jadpo path`**: area 16, "Path IDs" and "The manifest protocol", and its notes, "How a request's path is written" to "`jadpo path`"; area 14, "`jadpo path`"; compiler-runtime §2.6, "Request paths".
   - [x] **E1b Path coverage in `jadpo test` and `jadpo replay`**: area 17, "Coverage by path" and "Replaying a production request", and its notes, "How path coverage is counted" to "How `jadpo replay` runs"; area 14, "`jadpo replay`"; compiler-runtime §2.6, "Path coverage and recorded requests".
   - [x] **E1c Production evidence in review**: area 17, "Coverage by path", "Production in review" and "Query cost of a change", and its notes, "Production path counts as an input" to "Metrics for each flag value's path"; area 16, "Where path IDs go"; area 14, "`jadpo test`" and "`jadpo approval`"; compiler-runtime §2.6, "Webhook paths, per-path metrics and production counts"; `cli.production_counts`.
   - [x] **E2 What a timeline doesn't show yet**: area 17, "What is built", and its notes, "What a timeline shows, as built"; compiler-runtime, "Request timelines".
   - [x] **E3 The rest of `jadpo why`**: area 17, "`jadpo why`: why the language decided something" and its "What is built", and its notes, "How `jadpo why` explains action lines, sign-in and production"; area 14, "Commands for debugging, editors and help"; `cli.why_arguments`.
   - [x] **E4 `jadpo incident` for another release's build**: area 17, "Production incidents after the code has changed" and its "What is built", and its notes, "How `jadpo incident` rebuilds another release's build and draws its path"; area 18, "Production builds" and "A production incident traced to source"; area 14, "Fetching a release".
   - [x] **E5 Kept traces from compiled and workerd test runs**: area 13, "Keeping a failed test's database: `--keep-failed`" and its "What is built", and its notes, "Traces kept from compiled runs and runs with a crash"; compiler-runtime §2.5, "Differential test".
   - [x] **E6 `jadpo watch`**: area 17, "Watching code run: `jadpo watch`"; its notes, "`jadpo watch`"; area 14, "Commands for debugging, editors and help".
4. Tooling completeness (area 14): interactive tests, full completion.
   - [x] **T5 Generated CI**: area 14, "Generated CI" and "Building, running and CI"; its notes, "What generates a project's CI" to "Where `jadpo ci` is written".
   - [x] **T6 Ledger lines checked against the base**: area 18, "Checking a record"; its notes, "Which ledger lines the base can judge".
   - [x] **T7 A domain split that moves its thresholds and wording**: area 14, "`jadpo domain`", and its notes, "How a split divides a domain's thresholds and wording"; area 16, "Writing a threshold"; area 10, "Where translations live".
   - [x] **T9 Values on Workers**: [Values on Workers: `jadpo config push`](language/10-configuration-and-time.md#values-on-workers-jadpo-config-push) and its decision in [the notes](language/notes/10-configuration-and-time.md), [`jadpo config push`](language/14-tooling.md#jadpo-config-push), the [Workers guide](guides/11-deploy-to-workers.md), and the error pages of [`cli.config_push_failed`](errors/cli.config_push_failed.md) and [`cli.config_reset_refused`](errors/cli.config_reset_refused.md).
   - [ ] **T8 A scheduled contract run in generated CI** `opus · high`
     **needs a maintainer** to decide what the generated workflow holds,
     since today it holds no secrets: area 14, "Generated CI"; area 11,
     "Against the sandbox: the contract run"; area 21, "The conformance
     suite". The app's own integrations' conformance suites run on a
     schedule against their sandboxes. Done when `jadpo ci init github`
     writes it for a project with an own integration and actionlint passes
     it.
     Recommended: a second file, `jadpo-contract.yml`, written only when the
     app has a provider package or an own integration: weekly and by hand,
     never on a pull request, read-only permissions, running `jadpo test
     --kind contract --live` with each connection's sandbox settings read
     from repository secrets named as `jadpo config` names them.
     Rows: area 21, "Running the conformance suite"; area 19, "The rest of
     geospatial and AI".
5. Packages and capabilities after the first build (decided 2026-10-16),
   each capability with its fake and its conformance suite: services run
   by Jadpo, the `search`, `bot_check`, `documents` and `scanning`
   capabilities, image variants, OAuth grants per owner, packages from
   other Jadpo apps and choosing a provider when deploying, split by size
   (2026-12-01) into the chunks below. `jadpo watch` moved to item 3.
   - [x] **C1b Outgoing webhooks to customers' addresses**: area 16, "Outgoing webhooks", and its notes, "Addresses customers register, as built" and "Delivering to customers' addresses"; compiler-runtime, "Addresses customers register".
   - [ ] **K1 Importers other than OpenAPI** `opus · high`, when first
     needed: area 11, "An importer" and "Installing safely"; area 14,
     "Commands for packages". `smithy`, `postman`, `har` (a capture's
     operations) and `dts`.
     Rows: area 11, "Importers other than OpenAPI"; area 14, "Commands".
   - [x] **K2 What else a provider call can be**: area 11, "How provider calls are made", "How connections to packages are read" and "How webhooks are received", and its notes.
   - [x] **K4 Capability mappings and conformance suites**: area 11, "How a package provides a capability" and "Proving a package works"; area 14, "`jadpo package conform`"; and the notes for area 11.
   - [x] **K4b The conformance run a release shows**: area 11, "Proving a package works", "What a release shows" and "The verifier"; area 14, "`jadpo package check`" and "`jadpo package verify`"; and the notes for area 11.
   - [x] **K5 Types from recordings and recipes' tests**: area 11, "Recordings" and "Package subscribers and recipes in `sample/`"; area 14, "`jadpo package record`"; and the notes for area 11.
   - [x] **K6 What's left of `ai`**: area 21, "Keeping prompts and answers" and "Streams, embeddings and the OpenAI and Anthropic packages"; and the notes for area 21.
   - [x] **K7 What a package reads, and `jadpo package outdated`**: area 11, "What package code may do" and its notes, "What `package.reads_app` covers, as built" to "Planning a downgrade"; area 18, "Which packages have a newer release"; area 14, "Commands for packages" and "Commands for making and publishing packages".
   - [x] **K8 Personal-data labels on what a package sends**: area 15, "What a package sends" and "What the compiler checks", and its notes, "Personal-data labels on what a package sends, as built"; area 11, "How a release's facts, change record and fingerprints are worked out".
   - [x] **C1c Webhook addresses on a second entity**: area 16, "Outgoing webhooks" and "Addresses customers register", and its notes, "Addresses on more than one entity"; compiler-runtime, "Addresses customers register".
   - [x] **C4 Search in an engine**: area 16, "An engine instead of PostgreSQL" and its notes, "What an engine holds and is asked" to "`provide search`, as built"; area 11, "How a package provides a capability" and "Proving a package works"; area 13, "Search"; compiler-runtime, "Search in an engine".
   - [x] **C4b `jadpo search reindex`**: area 16, "An engine instead of PostgreSQL" and its notes, "`jadpo search reindex`, as built"; area 14, "`jadpo search reindex`"; compiler-runtime, "Search in an engine".
   - [x] **C5 Bot protection**: area 16, "Bot protection" and "How a package checks a token", and its notes, "Bot protection, as built"; area 13, "Bot checks"; area 18, "Acceptances"; compiler-runtime, "Bot checks".
   - [x] **C6 Documents rendered to HTML**: area 16, "Documents", and its notes, "Documents rendered to HTML, as built"; area 1, "Domains"; area 2, "Other built-in types"; compiler-runtime, "Documents rendered to HTML".
   - [x] **C6b Documents as PDFs**: area 16, "PDFs", and its notes, "Documents as PDFs, as built"; area 11, "How a package provides a capability" and "Proving a package works"; area 13, "Documents"; compiler-runtime, "Documents as PDFs".
   - [x] **K9 Another Jadpo app's package in one step**: area 11, "Packages from other Jadpo apps" and "How the OpenAPI importer reads a document", and its notes' decisions of 2026-12-02; area 7, "The `x-jadpo` fields"; area 14, "`jadpo package add`"; area 18, "Checking a record".
   - [x] **K10 Breaks across apps**: [When the other app changes](language/11-integrations.md#when-the-other-app-changes), `jadpo package update` made again from another app's API, an out-of-date alert and [`install.call_broken`](errors/install.call_broken.md), with the decisions in [area 11's notes](language/notes/11-integrations.md).
   - [x] **K11 Services run by Jadpo**: [Running a service in a container](language/11-integrations.md#running-a-service-in-a-container) and [how `jadpo dev` runs one](language/11-integrations.md#how-jadpo-dev-runs-a-service), [Acceptances](language/18-records-and-manifest.md#acceptances), [`connection.asks_not_granted`](errors/connection.asks_not_granted.md), and the decisions in [area 11's notes](language/notes/11-integrations.md).
   - [x] **K11b `jadpo services` and services in production**: [How a native deployable runs its services](language/11-integrations.md#how-a-native-deployable-runs-its-services), [Services on Workers](language/11-integrations.md#services-on-workers), [`jadpo services`](language/14-tooling.md#jadpo-services), [A native deployable](language/14-tooling.md#a-native-deployable), and the decisions of 2026-12-03 in [area 11's notes](language/notes/11-integrations.md).
   - [x] **C6c PDFs answered whole, and Gotenberg**: [An answer read whole](language/11-integrations.md#an-answer-read-whole), Gotenberg's package in [Running a service in a container](language/11-integrations.md#running-a-service-in-a-container) and [PDFs](language/16-built-in-services.md#pdfs), the decisions of 2026-12-03 in [area 11's notes](language/notes/11-integrations.md) and [area 16's](language/notes/16-built-in-services.md), and compiler-runtime, "PDFs answered whole".
   - [x] **K11c A service reaching the hosts it is granted**: [How a service reaches the hosts it is granted](language/11-integrations.md#how-a-service-reaches-the-hosts-it-is-granted), the decisions of 2026-12-03 in [area 11's notes](language/notes/11-integrations.md), `deploy/gateway/` and compiler-runtime, "A service's granted hosts".
   - [x] **K12 OAuth grants: the credential and connecting**: [OAuth grants](language/11-integrations.md#oauth-grants), its decisions in [the notes](language/notes/11-integrations.md), and compiler-runtime §2.6, "OAuth grants".
   - [x] **K12b Calling with a grant**: [Calling with a grant](language/11-integrations.md#calling-with-a-grant), [Disconnecting](language/11-integrations.md#disconnecting) and [In development and tests](language/11-integrations.md#in-development-and-tests), area 13's [OAuth grants in tests](language/13-testing.md#oauth-grants-in-tests), area 17's [Fake OAuth grants](language/17-debugging-and-review.md#fake-oauth-grants), their decisions in [area 11's notes](language/notes/11-integrations.md), and compiler-runtime §2.6, "Calling with a grant".
   - [x] **K12c A grant's status, and a grant that follows its owner**: [Disconnecting](language/11-integrations.md#disconnecting) and [Whether an owner is connected](language/11-integrations.md#whether-an-owner-is-connected), their decisions in [area 11's notes](language/notes/11-integrations.md), and compiler-runtime §2.6, "OAuth grants".
   - [x] **C5b A credential sent in the request body**: [A credential in the body](language/11-integrations.md#a-credential-in-the-body), [Jadpo's bot-check packages](language/16-built-in-services.md#jadpos-bot-check-packages), their decisions in the notes of areas 11 and 16, and compiler-runtime §2.6, "Bot checks".
   - [ ] **K12d Walking a list through a grant** `opus · high`, when an app
     needs it: area 11, "Calling with a grant"; area 12, "Batches".
     `batches.each` whose `from:` is a provider's list operation called
     through a grant, the owner `on_behalf_of:` names saved with the run as
     the input is, and each page asked for with that owner's grant. Done
     when a run walks a provider's list for an organisation through its
     grant on both executors.
     Rows: area 11, "OAuth grants".
   - [ ] **K14 Keeping a streamed prompt's calls** `opus · high`
     **needs a maintainer** to decide when a stream's call is written, since
     the route reads the stream after its action has ended: area 21,
     "Keeping prompts and answers" and the notes' "A streamed prompt in
     `keep_content:`". `keep_content:` listing a prompt `ai.stream` asks.
     Done when a streamed answer is kept as a whole one is, on both
     executors.
     Recommended: write the kept call in a transaction of its own once the
     stream ends, holding what was streamed and how it ended (finished, cut
     off by the client, failed), retried as a delivery is, and leave the
     budget charged when the stream opens, as now.
     Rows: area 21, "Keeping a streamed prompt's calls"; area 19, "The rest
     of geospatial and AI".
   - [ ] **C7 Image variants** `opus · high`, when an app needs them: area
     16, "Image variants and scanning". `variants: { thumb: 200x200 }` on a
     `File` field, made by the runtime over any store, an image's pixel
     dimensions checked before it is decoded, and
     `user.avatar.variants.thumb` a `File` sent as a signed link. Done when
     an uploaded image's variant is made and served on both executors.
     Rows: area 16, "Files".
   - [ ] **C8 Scanning uploads** `opus · high`, when an app needs it: area
     16, "Image variants and scanning"; area 1, "What `application { }`
     holds". The `scanning` capability and `application { scanning: }`,
     every upload held in a scanning state until it passes, an infected file
     refused as one of the wrong type is and deleted, and the capability's
     fake. A scanning API's package fills it; ClamAV as a container waits on
     K11. Done when an infected test file is refused and deleted through the
     fake on both executors.
     Rows: area 16, "Files"; area 1, "`application { }`'s sections"; area
     13, "Integration fakes".
   - [ ] **K13 Choosing a provider when deploying** `opus · high`, when the
     first app other people run needs it: area 11, "Choosing a provider when
     deploying". A setting choosing one of the connections an app declares,
     every candidate compiled, checked and reported, and one not chosen
     needing no credential. Done when one build sends mail through either of
     two providers by setting.
     Rows: area 11, "Choosing a provider when deploying".
6. Product work: the developer console, reading a deployment's failures,
   apps serving actions to agents over MCP, D1 (area 5, "Actions on D1",
   with `jadpo sql` for SQLite) and row-level security (opt-in, design
   notes for area 6), which has no chunk until its design is written.
   Acting as an OAuth provider is in item 12. Jadpo's own debugging tools
   have no MCP server: coding agents run the CLI's `--json` commands
   (area 17's notes, "Decisions").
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
   - [ ] **V9 An app's actions as MCP tools** **needs a maintainer**:
     Richard plans it and its design first, then `opus · high`: area 7,
     "Actions as tools for agents". An app serves chosen actions as an MCP
     server, so people can build apps for agents. Decided: a declaration
     separate from `routes` lists which actions are MCP tools, so an action
     is reachable over HTTP, over MCP, both or neither; a tool's name,
     description, input schema and failures come from the action's name,
     doc comment, input type and declared failures, as OpenAPI comes from
     routes; policy always applies as it does for a route. Open: how an
     agent signs in and which scopes it gets (MCP's authorization uses
     OAuth, so it likely depends on N3, acting as an OAuth provider); rate
     limits; auditing what an agent did; and resources and prompts beyond
     tools. Done when an agent calls a golden todo action as an MCP tool,
     under policy.
     Rows: area 7, "Actions as tools for agents".
   - [ ] **Q20 The D1 driver** `opus · xhigh` **needs a maintainer** to
     decide how D1 runs off Cloudflare: area 5, "Stores" and "Actions on
     D1"; area 14, "`jadpo sql`" and "`jadpo migrate`". `Driver.d1`,
     SQLite's SQL and migrations, the row version column each entity's table
     keeps, and `jadpo sql` for SQLite. Done when the golden todo's reads
     and single writes run on D1 under workerd and on the local form.
     Recommended: `Driver.d1` names a Workers D1 binding and runs only in a
     Workers deployable; `jadpo dev`, `jadpo test` and the interpreter run
     it on a local SQLite file with the same SQL and migrations, as
     Wrangler's local D1 does; a native deployable naming one is refused
     when compiling.
     Rows: area 5, "D1"; area 14, "Commands".
   - [ ] **Q20b Actions on D1** `opus · xhigh` after Q20: area 5, "Actions
     on D1"; area 6, "All-or-nothing actions and concurrent changes". An
     action's reads first, then its writes, its callees', its outbox and its
     deliveries as one batch, each write checked against the row version it
     read and a mismatch failing the batch whole, a conflict rerunning the
     action within its three attempts, and `jadpo check` refusing, for D1
     only, an action whose writes can't all wait until the end. Done when
     the golden todo passes on D1 under workerd.
     Rows: area 5, "D1".
7. A versioned application contract for frontend clients: a public contract
   derived by the compiler, client consumption declarations and generated
   TypeScript bindings (a React example first); presentation stays in
   ordinary frontend code.
8. `jadpo docs` serving the bundle offline
   ([documentation](documentation.md), "Not decided yet").
9. [x] **D18 Areas by name**: the compiler and its pages name areas as the [language index](language/README.md) does; `tools/docs/language_docs.py` fails an error page or `jadpo help --json` text that names one by number.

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
      Rows: area 5, "A database implied only when something needs one".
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
    - [x] **Q13 A map literal with entries**: area 2, "A map literal", and its notes, "A map literal as built"; area 19, "Maps" and "`LocalisedText`"; `docs/errors/type.map_literal_key.md`.
    - [x] **Q14 Rules across an entity's fields**: area 5, "Rules across an entity's fields", and its notes, "Rules across an entity's fields, as built"; area 6, "When a write is refused" and "A one-step update that refuses"; area 2, "Rules across fields"; area 15, "What erasure reaches"; compiler-runtime §2.6, "The runtime".
    - [x] **Q16 A record's version and conditional headers**: area 6, "A change made from an old copy", and its notes, "A record's version, as built"; area 7, "Conditional headers" and "A `GET` that runs an action", and its notes; area 5, "Fields and their settings", and its notes; area 2, "Other built-in types"; compiler-runtime, §2.5 and §2.6; `docs/errors/data.record_version_invalid.md` and `docs/errors/data.expected_version_unversioned.md`.
    - [x] **Q15 Clearing only the cache entries a change affects**: area 5, "What a change clears", and its notes, "What a change clears, as built"; area 16, "How a cache is kept"; area 14, "The `build/` folder"; compiler-runtime, "Caches" and "Record caches".
    - [x] **Q17 Totals the runtime keeps**: area 5, "Totals the runtime keeps", and its notes, "Totals the runtime keeps, as built"; area 6, "A one-step update that refuses"; area 9, "What else shows a field"; area 18, "Acceptances"; compiler-runtime §2.6, "The runtime"; `docs/errors/data.total_invalid.md` and `docs/errors/data.total_type.md`.
    - [x] **Q18 Backfills held to rules, and money backfilled**: area 5, "Rules across an entity's fields" and "How a backfill runs", and its notes, "Backfills held to rules across an entity's fields, as built"; area 19, "Storing money", and its notes, "A new required amount of money, as built".
    - [x] **Q19 The rest of a swap under stored data**: area 19, "Swap to the standard type", and its notes, "The rest of a swap under stored data"; area 5, "Changing a column's type" and "Migrating structured values".
    - [x] **T10 A phone number's calling code, region and kind, and the numbers a type takes**: [A number's country and kind](language/19-standard-library.md#a-numbers-country-and-kind), `PhoneKind` in the standard types, the decisions of 2026-12-11 in [area 19's notes](language/notes/19-standard-library.md), and `countries` and `kinds` in [Constraints](language/02-values-and-types.md#constraints).
11. Background work and tests (areas 12 and 13), added by the audit of
    2026-11-08.
    - [x] **J3 Delivery and operator gaps**: area 12, "How long between tries", "Running background work" and "Watching schedules", and its notes; `cli.signal_handler_failed`'s page.
    - [x] **J4 File writers over a provider's list**: area 19, "`json_lines`"; area 12, "How an export's run is kept", and its notes.
    - [x] **W1 Data builders and `assert emitted`**: area 13, "Data builders", "Events and query cost" and its notes; compiler-runtime §2.5, "Data builders and `assert emitted`".
    - [x] **W2 Generated tests**: area 13, "Tests generated for each route" and its notes; compiler-runtime §2.5, "Generated tests".
    - [x] **W2b The generated erasure test**: area 13, "Tests generated for each route" and its notes; area 15, "Export"; compiler-runtime §2.5, "The generated erasure test", and §2.6, "Route tests on workerd".
    - [x] **W3 What a failed test reports**: area 13, "What a failed test reports" and its notes; compiler-runtime §2.5, "What a failed test reports".
    - [x] **J5 Publishing to Cloudflare Queues**: area 12, "Publishing events outward", and its notes; area 11, "The Cloudflare Queues driver"; area 14, "The Wrangler file"; compiler-runtime, "Publishing to Cloudflare Queues".
    - [x] **J5b Publishing through a package**: area 12, "Publishing events outward", and its notes, "Publishing through a package: the connection" and "How a package's send ends a delivery"; area 11, "How a package provides a capability" and "Proving a package works", and its notes, "`provide publishing`"; compiler-runtime, "Publishing through a package".
    - [ ] **J6 A provider's list walked by an action that calls out**
      `opus · xhigh` **needs a maintainer** to decide how one item at a time
      is read from a list that comes a page at a time: area 12, "Items that
      make outside calls" and "Walking records or a provider's list:
      `batches.each`"; area 11, "Pages of results". A `batches.each` over a
      provider's list operation whose `each:` action makes outside calls,
      each item a batch of its own with its calls keyed from the run and its
      place. Done when such a run resumes after a crash at each item
      boundary with no call sent twice under a new key.
      Recommended: keep the page being walked in the run's saved state, take
      its items one batch each at the place (the page's cursor and the
      item's position) their keys are made from, and fetch the next page
      only once its last item commits.
      Rows: area 12, "`batches.each`"; area 11, "Walking a list operation's
      pages".
12. Sign-in and scopes (areas 8, 9 and 19), added by the audit of
    2026-11-08.
    - [x] **N1 GitHub sign-in**: area 8, "GitHub" and its notes; compiler-runtime, "Sign-in providers".
    - [x] **N1b Token subjects**: area 8, "`subject:`" and "`external_token`", and its notes; compiler-runtime, "Signed sessions".
    - [ ] **N1c Sign in with Apple** **needs a maintainer**: area 8,
      "Providers". `Driver.apple`, once a maintainer decides how its client
      secret is configured (an ES256 token the app signs with its private
      key, team ID and key ID) and how its `form_post` callback is taken,
      which needs a binding cookie a cross-site `POST` carries.
      Rows: area 8, "`Driver.apple` and `oauth_provider:`".
    - [x] **N2 Scopes**: area 9, "Scopes" and its notes; area 8, "`external_token`" and its notes; area 13, "Signing in for a route test"; compiler-runtime, "Scopes".
    - [ ] **N3 Acting as an OAuth provider** `opus · xhigh`
      **needs a maintainer** to approve the area 8 topic it is built from,
      which only the notes' question 13 describes now: area 8, "Ways to sign
      in" and its notes, question 13; area 9, "Scopes". `oauth_provider: {
      scopes: }` in `authentication.jadpo`, the authorization-code flow with
      PKCE, the token, discovery and key-set endpoints,
      `OAuthClient.register`, `list` and `revoke`, a consent route the app
      writes calling `oauth.approve`, and
      `AuthenticationMethod.oauth_token`. Done when a test client signs in
      through the golden todo with PKCE and calls a route with its token, on
      both executors.
      Recommended: access and refresh tokens opaque and kept as API tokens
      are, so revocation and `revocation_delay:` apply unchanged; ID tokens
      signed with a key held as data and published in the key set; an hour's
      access token and a 30-day refresh token that rotates; dynamic client
      registration, which MCP clients use, only with V9, an app's actions as
      MCP tools.
      Rows: area 8, "`Driver.apple` and `oauth_provider:`"; area 10, "Other
      members".
    - [ ] **N3b Refresh, revocation and scopes for OAuth clients**
      `opus · high` after N3: area 8, "Narrowing an API token to scopes";
      area 9, "Scopes". Refresh tokens that rotate, the revocation endpoint,
      client credentials for server-to-server clients, and scopes on
      `oauth_token` narrowing policy as an `external_token`'s do. Done when
      a refreshed token keeps its scopes and a revoked one is refused, on
      both executors.
      Rows: area 8, "Scopes on `oauth_token`"; area 9, "Scopes on
      `oauth_token` tokens".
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
    - [x] **O5 What a backup service reads**: area 15, "What a backup service reads" and "What a restore needs", and its notes; area 19, "Encrypted fields"; area 14, "Starting".
    - [x] **O6 When the collector can't be reached**: area 16, "When the collector can't be reached", and its notes; area 14, "What it logs"; compiler-runtime §2.6, "When the collector can't be reached".
    - [x] **O7 Background work in telemetry**: area 16, "What is sent" and its notes, "Background work in telemetry, as built"; area 12, "Watching schedules" and "How a delivery runs"; compiler-runtime §2.6, "Background work in telemetry".
    - [x] **O8 Trace context on Jadpo's own calls**: area 16, "Jadpo's own calls to the apps it trusts" and its notes' decisions of 2026-12-12; area 11, "How provider calls are made"; compiler-runtime §2.6, "Trace context on Jadpo's own calls".
14. What waits on someone else, added by the audit of 2026-11-08. These
    can't start until what each names has happened.
    - [x] **L1 Lists that need a licence**: area 19, "Checking a code against its list", "Bank accounts" and "UN/LOCODEs", and its notes, Decisions ("Lists Jadpo doesn't ship") and "The published forms the unlisted codes are checked by"; area 11, "Capabilities".
    - [x] **L2a Age ratings, sizes and symbologies**: area 19, "Age ratings", "Sizes" and "Barcodes, amounts and ratings", and its notes' decisions "More age-rating bodies", "More size systems" and "More symbologies".
    - [x] **L2b Legacy encodings in the file readers**: area 19, "A file in a legacy encoding", and its notes' decision "Legacy encodings in the file readers"; area 12, "Encodings"; compiler-runtime, "Legacy encodings".
    - [x] **L2c A calendar file's writer**: area 19, "Calendar files", and its notes' decisions "A calendar file's writer" and "A calendar file's zones".
    - [x] **L2d An XML byte format**: area 11, "Replies in XML" and its notes' decisions "Replies in XML" and "What a reply in XML refuses, and reading XML"; compiler-runtime, "Replies in XML".
    - [x] **L2e Two kinds of mail, and bulk mail**: area 16, "Bulk mail" and "The score's checks", and its notes' decisions of 2026-12-01; area 11, "How a package provides a capability"; area 15, "What erasure reaches"; compiler-runtime, "Bulk mail".
    - [x] **L2f A provider's own DNS records**: area 16, "`jadpo email check-domain`", and its notes' decision "A mail provider's own DNS records"; area 11, "How a package provides a capability"; area 14, "`jadpo email`".
    - [ ] **L2g Kafka as a built-in driver** `opus · high`: area 11, "Queues".
    - [x] **L2h Gemini's envelope**: area 21, "A package filling `ai`" and "Streams, embeddings and the model packages", and its notes' decisions "Gemini through `generateContent`" to "Gemini's embeddings and tools"; area 11, "How provider calls are made".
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
