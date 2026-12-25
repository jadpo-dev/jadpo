---
title: External services, design notes
area: 11
---

# External services: design notes

Why [External services](../11-integrations.md) is the way it is: the decisions behind it, how it fits the rest of the language and what it carried to other areas. An app author reads the area page, not this one.

## Status

The area page's sections from "How the package format is read" to "Enum
values and failures through a package" settle what the topic sections
leave open, taking the most conservative reading.

## Consistency with the rest of the language

What this area sets in other areas:

| Area | Rule |
|---|---|
| 1 | Connections are in `app.jadpo`; installed packages in a root `packages/` folder and `jadpo.lock`, the app's own integrations in `shared/providers/`; a domain's ownership of a provider is the connection's `domains:` list. There is no `integration` keyword or `integrations/` folder |
| 1 | A package's public members are its interface, so area 1's error for a `public` declaration nothing outside uses doesn't apply to them; everything reachable from a public declaration must be public, in packages and domains alike |
| 5 | `connections:` holds every store and provider, each `driver: Driver.x` or `package: X.vN`; the cache runs in memory in development |
| 7 | Webhook routes are generated from the package, never written by hand, and the runtime drops repeats |
| 7 | Each API's OpenAPI document is also served at `<prefix>/openapi.json` with `x-jadpo` fields, which the importer reads |
| 7 | Readiness doesn't probe providers, so a provider outage doesn't take the app out of service |
| 8 | The generated webhook route checks the signature, so no route names a signature as its authentication; another Jadpo app is called with a service key |
| 8 | Google, Microsoft and other OpenID Connect providers are `Driver.oidc` with an issuer; GitHub and Apple are the built-in `Driver.github` and `Driver.apple` |
| 6, 10 | Once a multi-step record exists, every rerun uses the time stored in it |
| 12 | Up to 8 keyed changing calls in subscribers and keyed routes; a run cut off with a record resumes |
| 13 | Unscripted calls answer from the generated fake, or in a contract run go to the sandbox; scripted lists keep area 13's leftover check; fakes keep keys and take `lost` and `in_use`; crash-point reruns |
| 17 | Provider call payloads are shown in full in development only |

Other points:

- **Two dots in a call.** `couriers.bookings.create` is the first call with
  two dots. The dot still names the owner: the connection owns its
  resources and actions, a resource its operations. A library package is
  called through its own name (`Postcodes.uk.parse`), as the standard
  library is.
- **No anonymous objects** (area 2). A call's input is a named package
  type, `AcmeCouriers.CreateBooking { ... }`.
- **Area 4's mapping form** holds: `condition: Failure` in the call's block,
  kind checked, the provider failure kept as the internal cause.
- **Areas 3, 9 and 12 hold:** calls only from actions, the changing calls
  before the writes (area 3 cites question 7), whoever may run the action
  may call (area 9).
- **Area 16** sends email through the `email` capability: SMTP is one
  built-in driver, a mail package another. There are no `EmailBounced` or
  `EmailComplained` events: bounces are the package's own events.
- **`public` on libraries.** Area 1 makes a library public as a whole and
  refuses `public` on a function; packages follow it, so a package's public
  functions are its public libraries' functions, and its decoders live in
  a library that is not public.
- **Twilio** signs webhooks with its own HMAC-SHA1 scheme, not Standard
  Webhooks (question 25).
- **Mail templates** read `translations.<domain>.<message>` (areas 10
  and 16).

## Decisions

Numbered as the questions they settled, which other pages cite.

1. **Request and response types** come from the package, namespaced
   (`Stripe.PaymentIntent`), and are usable anywhere in code; the app
   writes none and needs no narrowed or derived types, as with TypeScript
   SDKs and Smithy clients. A provider package's object and enum types, its
   library types included, can't be an entity field (that would tie stored
   data to the provider's version) or part of a route's `Input` or
   `Output` (that would make the provider's schema part of the app's API);
   its ids and plain values can. A library package's types may be stored
   and used in route inputs and outputs, and a changed stored type appears
   in the upgrade plan and the migration. A package input may take any of
   the app's object types, sent as JSON. At runtime a response is checked
   only for the fields the code reads.
2. **An operation is called** as `connection.resource.operation(input)`,
   only from actions, with `attempt` or `match`, reading like the
   provider's own SDK, so agents already know it. A provider package's
   public actions are called the same way, `connection.action(input)`,
   sharing the connection's namespace with its resources; a library
   package's functions through the package's name
   (`Postcodes.uk.parse(text)`), with no connection.
3. **Provider versions.** One package per version; two versions are two
   connections run side by side; an upgrade adds the next, moves callers
   and deletes the old, as Stripe advises. Two versions of a library
   package can also sit side by side while callers move, as can a
   candidate version while the upgrade plan compiles against it; the
   approval report shows the surface diff.
4. **Pinning.** Installed packages are committed under
   `packages/<name>/<version>/`, read-only and checked against their
   digest in `jadpo.lock`, which records each one's source (`registry`,
   `git`, `path` or `link`); nothing is fetched during a build, as with
   Cargo's and npm's lock files. `jadpo package add` and `update`
   regenerate the surface and refuse one that differs from the committed
   `surface.jadpo_record`. The app's own integrations live in
   `shared/providers/` with no lock entry.
5. **Failures.** A package's failures are mapped by code at the call to
   any declarable failure of a fitting kind; `timed_out` maps to an
   `unavailable` failure only on idempotent operations; anything unmapped
   is a fault. A package failure is never in an app's `fails`, so a
   provider's codes never become part of the app's API. The provider's
   "different request" answer to a key is `diverged`, never
   `misconfigured`, and its "key in use" answer is waited on and retried,
   never a failure; a package action's failures are mapped twice, by the
   package and then at the app's call, and replayed failures are mapped
   again by the current code.
6. **The idempotency key** is the runtime's; the operation only says where
   it goes. Its inputs are the delivery key in subscribers and schedules
   and the client's key or request id in routes, never sent as they are:
   the key sent is `jd1_` and 32 base32 characters of a SHA-256 over the
   application, environment, connection, caller scope, action key, step
   number and key generation, cut to the package's `max_length:`, because
   Stripe and others scope keys to the account, not the caller. The
   package gives its key's `window:`.
7. **A call and a write in one action.** Allowed when the call comes first:
   the writes commit after it returns, and a failed commit retries the
   call with the same key. A write before the call is an error; that case
   emits an event. An action may make up to 8 changing calls, each keyed or
   safe to repeat, only where its key survives a retry (subscribers, and
   routes whose API requires `Idempotency-Key`), recorded step by step and
   replayed on a rerun; a changing call with no key stays the only one in
   its action ("Several changing calls through a package").
8. **Retry settings.** `timeout:` (default 3s) and `retry: { attempts:
   within: }` (default 3 within 30s), the same words as area 12's
   subscriber retry, with exponential backoff and full jitter fixed;
   Temporal's five knobs are mostly left at their defaults. A call's 3
   attempts of 3 seconds fit a route's 10-second default deadline; at 10
   seconds a call could take 30, and the deadline sum
   (`route.calls_past_deadline`) would refuse almost every route that
   calls out. `ai.generate`'s timeout defaults to 25s and `ai.embed`'s to
   5s (area 21). `max_concurrent:` in `provider.jadpo` caps calls at once
   per app instance, and a connection may lower it; a step in doubt is
   sent again only within the provider's key window.
9. **The outbound host.** Outbound network access is denied by default, as
   Deno's permissions are: Jadpo code has no raw `fetch`, and the runtime
   refuses any host not listed by a declared connection's package. Where an
   API is comes from exactly one place: `hosts:` (live and sandbox, the
   connection's `environment:` picking one), `runs:`, or the connection's
   `host:`. HTTPS only, with no redirects or proxies. The build writes a
   network report of every reachable host, its connection and the domains
   using it; a new connection, a changed host or a new `outbound:` grant to
   a service appears in the approval report. Connections are the
   permission list, with no second list of hosts. Outgoing webhooks are the
   one runtime-owned network exception (area 16).
10. **Credentials.** The package declares the scheme and the connection
    gives only `credential: config.x`: bearer, named header and basic;
    AWS signing with the first AWS package; OAuth client credentials when a
    real app needs them. A connection's credential may also be an
    `OAuthGrant` owned by one of the app's records, with the provider's
    addresses in `oauth:` and every call naming its owner with
    `on_behalf_of:` ("Acting for each user").
11. **Webhooks** are received by a route generated from the package when
    the connection has a webhook secret: the signature checked with a
    five-minute tolerance, repeats dropped by event id, each event written
    to the outbox, public or not as the package marks it, with the
    provider's `occurred_at`. No webhook route is written by hand, and
    area 7 follows this. A package may subscribe to and enrich its own
    webhooks; webhooks that need a reply name the app's answering action;
    handshakes are built-in rules; queues arrive through `receiving`
    ("Receiving from outside").
12. **Fakes.** A fake generated per package answers with valid defaults; a
    test scripts answers with `fakes:`, checked against the package's
    types; `jadpo test --kind contract` runs against the sandbox in
    scheduled CI and covers every unconfirmed written operation. Fakes
    keep idempotency keys as the provider does and take `lost` and
    `in_use`; `jadpo test` reruns multi-step tests with a crash at each
    step boundary; `jadpo dev` fakes every provider call by default.
13. **Where a package comes from.** `jadpo package add` follows a fixed
    order and records which step it used, so an agent never improvises
    where to look: the registry, official package first; the provider's
    published specification (OpenAPI, Smithy, GraphQL), given a URL or
    found in its known places; an importer from the official SDK's type
    definitions, a Postman collection or a HAR capture; or written from
    the provider's documentation, in exactly the format an importer
    produces, with only the operations the app uses. The project's agent
    instructions (generated by `jadpo new`) say the same. It also takes a
    git repository and another Jadpo app's OpenAPI. Imports and
    hand-written packages are the app's own integrations in
    `shared/providers/`. One format means one compiler path and one
    review.
14. **Provenance and confirmation.** Every operation has `source:
    PackageSource.imported` or `.written` (with `docs:`); `jadpo package
    record` saves a sandbox answer with its values replaced by
    placeholders, which the output type is checked against, and every
    decoder must decode every recording. Unconfirmed written operations
    are flagged in the approval report and need a passing scheduled
    contract run, but don't block a build: a sandbox outage shouldn't stop
    a release.
15. **The registry** is Jadpo's own. It holds Jadpo packages of both kinds
    as Jadpo source, never native code or install scripts, pinned by
    digest and never fetched during a build; it repeats the install checks
    on upload and adds discovery, curated packages marked official,
    publisher verification, signing and a documentation website rendered
    from surfaces. Curated packages (Stripe, Twilio, GitHub) start in the
    Jadpo repository; the hosted registry, and opening publishing with
    verified namespaces, come when outside demand appears. Private
    packages come from git, with no private registry. Another Jadpo app's
    package is imported from its served OpenAPI. Upgrade plans are area
    18's review of the surface diff. The importers other than OpenAPI come
    each when first needed: Smithy with the first AWS package, then the
    SDK-types, Postman and HAR importers. Registry names are scoped by
    publisher, `@publisher/name`, with the code name unchanged (Richard,
    2026-10-31): every registry with flat names has fought squatting and
    typosquats, and a scope tells a reader who stands behind a package.
    Releases need a releaser's passkey by default, with an opt-in 24-hour
    automatic release for routine releases, a seven-day wait for a new
    releaser and successors named in advance (Richard, 2026-10-31).
    Publishing whenever a tag appears would make a package as safe as the
    weakest credential with write access to its repository, which is what
    the 2025 and 2026 npm worms stole; a passkey can't be phished or copied
    off a disk. The wait for a new releaser answers the xz-utils takeover,
    where a stranger earned release rights; refusing to hand over a package
    with no named successor answers event-stream.
    The rest of the registry was decided the same day (Richard, "I agree
    with all of the suggestions"), from a review of registry incidents
    (left-pad, event-stream, ua-parser-js, colors and node-ipc, manifest
    confusion, xz-utils, Ultralytics, tj-actions, polyfill.io, revival
    hijacking, boltdb-go, the Shai-Hulud and ChainDrop worms, axios and the
    2026 crates.io compromise, slopsquatting) and of what developers like
    and dislike in npm, crates.io, PyPI, Go and JSR. Releases are pulled
    from a tag, never uploaded, so nothing a publisher sends can disagree
    with the source. Facts from the graph replace a score, because one
    number hides what a reviewer needs and invites gaming; there are no
    ratings for the same reason. The three-day wait is in the client, not
    the registry, because every hijacked release in that review was found
    within hours, and an urgent fix must never wait. Search reads text
    first because people describe a need in words without knowing its
    types. Copies are tracked because packages copy instead of depending,
    so a fix would otherwise never reach them. The verifier is the `jadpo`
    tool in a container, reached as a provider, so the registry is an
    ordinary Jadpo application.
    Where the pages left the commands open (chunk R5): `add` takes the newest
    release at once, since the page gives the wait to `update` and a new
    dependency is read by a person, and `--to` works there too so an older
    major can be added; a bare name is `@jadpo/<name>` or nothing, never the
    first match. `update` follows a package's `successor`, with its wait
    counted from each release's own time there, and ignores an urgent mark
    under a new publisher, so a package hijacked by succession can't mark
    itself past the wait. `audit` fails only on what the app reaches, because
    a CI step that fails on code the app can't run gets switched off; an app
    with errors counts everything as reached. `publish` needs the checkout
    at the tag's commit, unchanged, so the bar it runs here is on what the
    registry fetches. A dry run has no state of its own in the protocol, so
    it passes in any state but `failed` or `cancelled`. `JADPO_REGISTRY`
    names a stand-in as `JADPO_RUST_DIST_SERVER` does; it isn't a private
    registry, which stays ruled out.
    Where the pages left a package's publisher open (chunk G6): the key is
    `publisher: "@acme"`, text as `jadpo:` is. A package with none is
    fine for `jadpo package check`, which says `left out` and passes, because a
    private package's CI runs it before a tag; `verify` and `publish` refuse it.
    That is the line between "only used by path or from git" and "published"
    (Richard, 2026-11-04). `POST releases` still sends only a repository and a
    tag, because nothing a publisher sends may disagree with the source: the
    publisher is read from the release. "The one asked" is then what the
    registry already holds, the package a repository releases or the name a
    release would take, and on jadpo.dev the publisher a signed-in member asks
    as, which it passes the verifier as `publisher`. Comparing with the previous
    tag was rejected: a fork's history holds the original's tags, and a fork
    naming its own handle has to pass. A package moves repository by its owner's
    passkey, since refusing a release from elsewhere is what stops a fork, and a
    package that genuinely moved needs a way on. The registry's own part of a
    name comes from the name in code, the only thing a release says of it.
    A new package and the licence bar (chunk G7): `jadpo package new` writes
    `Licence.proprietary`, and has no flag for another, because a licence gives
    people rights and a tool that chose `mit` would give them on the author's
    behalf; the same keeps a new package from being published before someone has
    looked at it, since `verify` and `publish` refuse it. Its folder is the name
    as the registry writes it, so the repository and the registry's name agree.
    It runs no git, as `jadpo new` runs none. `<Name>` takes no version, since
    the pages give `<Name>` and a dated API version is one edit to the index.
    `CHANGELOG.md` is written with a first reason, since the command has to pass
    `check` as written; `GUIDE.md` says to replace it. The licence is refused as
    the publisher is, by the bar in `verify`, so `publish`, the verifier and
    `preview` all hold to it, and `check` passes it for a private package's CI.
    Your own company's git repositories are listed in `packages:`'s
    `own_sources:` (Richard, 2026-10-31), so they install without
    `PackageChange.git_source`; adding one is itself a `PolicyChange`,
    because a list an agent could extend freely would let any repository
    in. Matching fails closed, since a wrong "yes" lets a stranger's code
    in and a wrong "no" costs one acceptance: by a host's name (no case)
    and whole path parts (exact case, as many servers tell them apart),
    strictly below the entry; a port is part of the server; only
    `https://`, `ssh://` with no account or `git`, `git@host:` and a bare
    address count, and any other account, an escape or a `..` makes an
    address under nothing. An entry below one already there lets nothing
    new in, so it needs no acceptance, and narrowing is the same. A
    package moved to another repository is new code from someone new, so
    it needs `PackageChange.git_source` unless the new one is under an
    entry; and a before side with no `jadpo.lock` or no
    `access.jadpo_record` had no packages or no list, so its first of
    either needs a person like any other (2026-11-01).
16. **Package names** are UpperCamelCase with the package's own version
    label: `Stripe.v2024_06_20`, `AcmeCouriers.v1`, `Postcodes.v2`. Types,
    failures and events are named through the package without the version
    (`Stripe.PaymentIntent`, `Postcodes.UkPostcode`), so two connections to
    one version share types; while two versions are held, names carry the
    version (`Stripe.v2025_01_01.PaymentIntent`). Curated provider brand
    names are reserved, and installing a package whose name the app's own
    code uses stops until the app's own is renamed.
17. **Connection names** are lower_snake_case, chosen by the app (`stripe`,
    `couriers`), sharing one namespace with domains and libraries, so a
    clash is a compile error. Resource and operation names come from the
    package, following the provider's SDK where the importer can map them.
    A package's resources and public actions share the connection's
    namespace, so a clash between them is an error in the package.
18. **Calling domains.** Each connection lists them, `domains: [payments]`,
    required; other domains go through that domain's public actions. It
    keeps area 1's ownership, and a new caller is a one-line diff in
    review. The list covers the package's own operations on a connection a
    capability uses too (`email:` uses the connection; only the listed
    domains call it); a library package needs no connection and any domain
    may use it.
19. **Capabilities.** A capability exists only for a job Jadpo performs
    itself and covers it whole, with no optional parts: `database`,
    `cache`, `files`, `email`, `publishing`, `receiving`, `schedules`,
    `search`, `bot_check`, `documents`, and `scanning` when an app needs
    it. Nothing in the language sends SMS, so there is no `sms`; Twilio is
    a package. Event delivery stays in the runtime; telemetry is
    OpenTelemetry; push notifications come later. Adding a capability is a
    language change, always with the same parts: a native API, standard
    types, a local driver, a fake and a conformance suite. Packages can't
    invent capabilities: Dapr and Encore own a fixed list too, and Dapr's
    generic "bindings" show that an escape hatch undoes the point.
    Everything provider-specific (hosted templates, bounces, suppression
    lists) is the package's own operations and events.
20. **One `connections:` block.** Each entry is `driver: Driver.x` (built
    in) or `package: X.vN`, with typed settings the driver or package
    declares, and the use site says which capability it serves. One
    connection is one resource (a bucket, a queue), not one vendor
    account, as Cloudflare's bindings are: R2 and Queues need different
    credentials, and cron none. There are no presets as packages: anything
    Jadpo has a built-in driver for is configured in `app.jadpo` (R2 is
    `Driver.s3` with its host and `region: "auto"`), with vendor settings
    documented on each driver's page; a vendor with storage and an API is a
    driver connection plus a package.
21. **Providing a capability.** A file `provides/<capability>.jadpo`, found
    by name, maps each standard operation onto the package's own
    operations, as data only: field paths, literals, lists, nested blocks,
    enum tables, and `each:` with `as:`. Provider features come through
    typed connection settings and the package's own API, never through the
    capability. Protocol drivers, signing and webhook checks are built into
    the runtime. Bounces are the package's own events, and erasure is
    `erasure:` in `provider.jadpo` with the connection's key.
22. **Proving and faking a capability package.** One conformance suite per
    capability, run by `jadpo package conform` against the sandbox or an
    emulator; the registry lists a capability only with a passing run
    pinned to the digest, and the app's own integrations run it in
    scheduled CI. Tests get one fake per capability (`email.sent`,
    `published`), whatever the provider; a package's own operations keep
    their generated fake.
23. **Development.** Nothing leaves the machine: mail to the local inbox,
    files to local disk with local signed links, published events to a log
    in the dev console, schedules on the local timer, search on
    PostgreSQL, and every provider operation faked from recordings and
    generated defaults unless `development: { sandbox: [...] }` lets it
    through to the sandbox, every call logged with its payload in full.
    The database runs its real engine; the cache runs in memory, which
    narrows area 5's "Stores" (every environment runs the same engine) safely, since a
    cache can't change what a request returns (Encore and Rails do the
    same). `jadpo dev` starts the declared services.
24. **Targets.** Every driver and package lists the targets it runs on;
    `jadpo check` refuses a deployable that uses one elsewhere and names
    the alternative ("Targets"). The schedule tick is the target's: an
    in-process timer natively, Cloudflare cron on Workers (generated into
    the Wrangler configuration, also sweeping the outbox), or an external
    tick. A package that calls an HTTP API runs everywhere; a service
    (`runs:`) runs only beside a native deployable, so on Workers the
    connection gives its `host:`. On Workers, TCP works but port 25 is
    blocked, so SMTP needs port 587; there is no local disk; and an
    in-memory cache is an error.
25. **Gaps the modelled packages found**, each closed when the first
    package needs it: a sandbox that is a test credential is the same host
    twice in `hosts:` (Postmark, Twilio); a package host may hold one
    placeholder filled from a typed setting (a Supabase project's), shown
    as a pattern in the network report and checked at runtime; the
    credential scheme decides the credential's shape (SigV4 takes a key id
    and a secret); the webhook checks include basic authentication
    (Postmark, which signs nothing), Twilio's HMAC-SHA1, AWS SNS
    certificates and `handshake:`; and `connection.webhook_url` is a
    mapping value (Twilio's status callback).
26. **A write refused after the call took effect.** The call comes before
    the writes, so a write refused afterwards for good (a unique rule, a
    restricted reference) would roll back the database's only record of a
    change the provider kept. `jadpo check` warns at every point after the
    first changing step that can end the action for good ("Ending for good
    after a step took effect", under "Several changing calls in one action"
    in Background work), for single calls too.
    The run ends with its record kept, so an operator can retry once the
    cause is fixed, replaying every answer without contacting the
    provider.
27. **An example in a description** is a ```` ```jadpo ```` block in the
    `///` description, holding statements as a test's body does (`assert
    uk.parse("sw1a1aa") == "SW1A 1AA"`, `assert uk.parse("x") fails
    InvalidPostcode`). `jadpo package check` runs each as a test of the
    package, named after its function, and a failure counts as shown when
    an example or a test asserts it with `fails`. It reads as Markdown in
    the registry's page and `jadpo package show`, and uses nothing new.
28. **The changelog.** `jadpo package check` writes a `## <version>`
    section at the top of `CHANGELOG.md` for a new version, its list of the
    surface's changes under it (`added type OutwardCode`), and keeps the
    author's text beneath; the bar refuses a release whose section has no
    text of the author's.
29. **A provider's failures by status and text** (Richard, 2026-11-07).
    A provider package's failure may give `wire_status:`, the `4xx` its
    provider refuses with, and `wire_name:`, the provider's own text at
    `error_code:` exactly as written, kept apart from its Jadpo `code:`,
    which stays lower_snake_case and is what an app maps and a test
    scripts. A refusal is the operation's most specific failure: status and
    text, then text (a failure's code where it gives neither), then status
    alone. Found building postcodes.io's package, whose errors are a status
    and a sentence (`{"status": 404, "error": "Postcode not found"}`), so it
    could declare no failure and every refusal faulted. The keys follow
    `wire_name:` on fields and events, the provider's spelling beside
    Jadpo's name; `status:` was not used, because area 4 says a failure
    never states its status, the one its kind gives the app's clients.

Carried from other areas, and the runtime's own limits:

| Topic | Decision |
|---|---|
| Mapping form | From area 4: `condition: Failure`, such as `timed_out: ChargeUnavailable`; time limits are connection settings |
| Faults | From area 4: faults are never listed in `fails`; provider problems are mapped to declared failures at the call |
| Calls | From areas 1 and 3: the dot names the owner; `attempt` only on calls that can fail; actions have no settings |
| Setting options | From area 2: fixed options are enum values written `Type.value`; every member in braces is `name: value` |
| Calling providers | From area 9: whoever may run the action may call; there is no separate grant |
| Third-party services | From area 8: the language owns a feature rather than relying on a third-party service where it reasonably can |
| SMTP to this machine | The SMTP driver speaks to a server on this machine (`localhost`, `127.0.0.1`, `::1`) without `STARTTLS`, whether it offers it or not, as PostgreSQL's driver does, since a stock Postfix offers it with a self-signed certificate. A server elsewhere is upgraded and its certificate checked, and port 465 speaks TLS from the start |
| A package's publishing-bar findings in an app | Decided 2026-11-07 (Richard): a finding a newer Jadpo makes in an installed package's own code that is the publisher's to answer, a judgement call (a declinable, non-security rule) or a `publish.` rule, is an alert about the package in `jadpo check`, `add` and `update`, never an error refusing the app; anything else still refuses, as a package that doesn't compile. A stricter Jadpo must not break apps that use packages already published, and the registry's compatibility runs tell the owner. The alert's files aren't cached as checked, so it keeps being shown |
| A package's last contract run | Decided 2026-11-07 (Richard): the verifier's `facts.last_contract_run` is the date of the package's newest recording, as `jadpo package record` made it. Decided 2026-11-11, Richard accepting the recommendation, since a recording carries no date and the verifier fetches one commit with no history: `jadpo package record` writes `recorded <resource>.<operation> <instant>` lines in `recordings/recorded.jadpo_record`, one per operation, and the facts take the newest. A date inside each recording's JSON was rejected, because a decoder reading the whole answer would read it too |
| Re-import keeps renames | Decided 2026-11-07 (Richard): `provider.jadpo`'s `imported:` takes `renamed: { <name in the description>: <name in code> }`, and importing again applies it rather than bringing the old name back; a type the description adds whose file is missing, matching an orphaned type member for member and nothing else, is written as a rename by the importer itself. Matching is by member names only and only one to one, and failures aren't matched, since every failure has the same keys |
| What `jadpo fix` would change, in the verifier's answer | Chosen 2026-11-08, the page being silent on its form: `result.fixes`, one row a finding `jadpo fix` answers, with `swap` the files a swap changes (as `jadpo fix --json` lists them), worked out on a copy of the source in the verifier's first run, and `null` when a swap isn't offered or would add an error. A rename isn't previewed: it needs a name only the author can pick |
| A verifier image for a pre-release | Chosen 2026-11-08: a tag such as `v0.5.0-rc.1` starts the image's workflow, since release-please only starts it for releases. The image is pushed under its version and moves `pre-release`, the name a compatibility run asks for. Publishing still needs `JADPO_VERIFIER_IMAGE` on, and nothing here has been run for a real pre-release, none having been cut |
| Signing a log's head | Chosen 2026-11-08, the pages saying only that heads are signed with keys held as data and `crypto.sign`: a row of its own, `GET log/signed-head`, rather than a field on `GET log/head`, since a head's answer is read strictly and every `jadpo` already released would refuse a new field. It signs one line, `jadpo-log-head {size} {root}`, which no log leaf can be (a leaf starts with a package's `@`). `signature` is written as a `Bytes` is and `key` as a `PublicKey` is, so a Jadpo application writes both from `crypto.sign` and `crypto.public_key` directly. `jadpo` holds the public registry's keys in `protocol::PUBLIC_KEYS`, empty until jadpo.dev has a key, and `JADPO_REGISTRY_KEY` gives a stand-in's. It trusts no key the registry sends: `key` only says which held key signed. A head isn't asked to be signed while no key is held, so nothing changes until one ships |
| A contract run's report of a shape | Chosen 2026-11-08, the page saying only that it sends the shape and never the values: `POST decode-failures`, a flat list of `path` and `kind`, since a Jadpo application can't declare a recursive JSON shape. A member name is kept only when it reads as a field's name, or a map keyed by something personal would leave as names; `*` otherwise. No sign-in, as the protocol's other rows. The row and the shape are built; `jadpo test --kind contract` is built, and the app's opt-in and its send aren't yet |
| A `NOTICE` in a release | Decided 2026-11-07 (Richard): a repository's root `NOTICE`, which Apache-2.0 asks a work to carry beside its licence, is a repository's own file as `LICENSE` is: allowed, and left out of the archive and the digest |
| Naming a package from the registry | Decided 2026-11-07 (Richard): `jadpo package add` from the registry ends with `jadpo package show <registry name>`, the name as it was typed, and `show`, `update` and `remove` take that name (and a bare one for Jadpo's own) beside the folder's and the code's, so the hint and the command agree |
| Addresses the runtime reaches | Plain HTTP's "this machine" is the host read as an address (`127.0.0.0/8`, `::1`) or `localhost`, never a name's first label; the runtime's own fetches judge an IPv4 address inside NAT64's `64:ff9b::/96`, 6to4's `2002::/16` or Teredo's `2001::/32` (its server's and its client's) as itself, and refuse site-local `fec0::/10`, NAT64's local-use `64:ff9b:1::/48` and the rest of `2001::/23` |
| A `File` sent to a provider (2026-11-11) | As its bytes, Base64 in the JSON as `Bytes` and `FileContents` are, since a provider can do nothing with a store and key: every `File` an operation's input or a webhook's reply holds, however deep, read whole with `store.read`'s reading and its 10 MB limit, a file over it or whose bytes are gone a fault before anything is sent. An input's files are read as the call is made, before its request is built, so a step answered from its record reads them again; a reply's once its action has committed, outside its transaction, and the reply kept for a repeat holds the bytes too. A file reached only through a parameter can't be held to its field's `max_size:` at compile time, so the limit is the runtime's. |
| A form-encoded body (2026-11-12, the obvious recommendation) | `Protocol.form_http` writes the input's JSON members as pairs: text as it is, a number as written, a flag as `true` or `false`, `null` left out, an object's members as `name[member]` and a list's items as `name[0]`, at any depth, each escaped as RFC 3986 escapes a component. That is how Stripe, the API the protocol exists for, and every Rack, PHP and `qs` reader read nested values; repeating a key, as an HTML form sends a multi-select, would lose nesting and Stripe reads only the last. A provider that needs repeated keys (Twilio's lists) waits for a page saying how a package asks for them. The answer is JSON, as Stripe's and Twilio's are |
| A body of parts (2026-11-12, the obvious recommendation) | `Protocol.multipart_http` sends a top-level field holding `Bytes`, `FileContents` or a `File` as a file part of its bytes, `filename` its spelling and `application/octet-stream`, and every other member as text parts written as a form's pairs are; names escape `"` and line breaks as the HTML standard does. The boundary is `jadpo-` and 32 hex digits of a SHA-256 over the parts, so a call is the same bytes each time; content can't hold a boundary drawn from itself. The development call log shows no body for it, since a part may hold a file |
| A host's placeholder (2026-11-12, the obvious recommendation) | One `{setting}` in a host's name, naming a `Text` setting of the provider, filled from the connection's value or the setting's `default:`. The value must be one DNS label (letters, digits and hyphens, 1 to 63, no hyphen first or last), or the call is `misconfigured` and sent nowhere, so a setting can't move a call to another host, port or path. The network report fills the host when `app.jadpo` writes the value and shows the pattern with `setting` naming what fills it otherwise |
| A package setting's default (2026-11-12, the obvious recommendation) | Written as a configuration setting's is, `message_stream: Text { default: "outbound" }`: a literal of the setting's type and the block's only key. A connection that leaves the setting out is given it, so mappings, queue inputs and host placeholders read it as if written |
| Credential schemes (2026-11-12) | The language's schemes are the five the table names, `bearer`, `header`, `basic`, `aws_sigv4` and `form_field`; any other `CredentialScheme.` is `package.provider_invalid` in `provider.jadpo`, so nothing is left "not built" at the call. OAuth client credentials (question 10) is a security decision, a client secret sent to a token address and a token kept and renewed, and waits for an app that needs it and a page that decides it |
| A webhook event's decoders (2026-11-12) | A field the package's own `decode:` reads is decoded by the executor as the request is answered, outside any transaction, with no caller; a value it refuses is the field's `decode` problem in the `422`, so the provider sends it again once the package is fixed. A reply's field its `encode:` writes is written the same way |
| An output type written from one answer (2026-11-14, chunk K5, the obvious recommendation) | `jadpo package record` reads the sandbox's answer along `output_at:` as the JSON Schema it shows and hands it to the OpenAPI importer's reading of an operation's answer, so names, `wire_name:`, exact mappings, shapes and findings are the importer's: `<Resource><Operation>Output`, `<Parent><Field>`, `<Parent>Element`, each type `public` in its own file, `output:` after `input:` or `path:`, no name the package has taken. What one answer only suggests is written the safe way and listed to check: text written as an instant, a date or a UUID read as that type, `null` as optional `Text`, an empty list's items as `Text`, a member some items lack as optional, a list of several kinds left out. Nothing written stays when the answer isn't recorded. The page says only that `record` writes the type; the importer's reading is the one the area already decides |
| A recipe's tests in `sample/` (2026-11-14, chunk K5, the obvious recommendation) | Each `.test.jadpo` file of a recipe that compiles runs in the scratch app it compiled in, as `jadpo test <file>` would, so neither the sample's own tests nor generated ones run; a recipe needing tables gets `jadpo migrate new <recipe>` there first. The `recipes` row reads `1 recipe, N tests pass` or `F of N recipe tests failed` (`--json` whole: `1 recipe compiles in sample/, N tests pass`), failures shown at `recipes/<recipe>/<file>` with `rerun: jadpo package check`; no test database makes the row wait, as the `tests` row does |
| `email`'s conformance suite (2026-11-13, chunk K4, the obvious recommendation) | Four cases, one for each part of `provide email`: a whole message, its parts found in the request and the receipt read where `receipt:` says; text only, the missing HTML left out rather than sent as `null`; one attachment, its name and Base64 bytes sent; and a rejection, each failure `failures:` maps answered as the provider refuses it (its `wire_status:`, else 422, and its text at `error_code:`) and read as its `EmailFailure`. The live run goes through the connection `email:` names, to the app's own sender address, so no one else gets mail, and skips the rejection, which a provider can't be made to give |
| `receiving`'s conformance suite (2026-11-13, chunk K4, the obvious recommendation) | Three cases, the mapping's two operations: a batch of two messages made from the recording's first, each body and handle read where `body:` and `handle:` say; an answer with an empty list read as no messages; one message acknowledged with its handle in the request. No live run, refused as `conform.refused`: receiving through the app's connection would take the app's own messages off its queue |
| A suite against a package with fixed `hosts:` (2026-11-13, chunk K4, the obvious recommendation) | Against the recordings, the scratch app's connection gives `environment:` (the sandbox when the package has one) and every request goes to the local fake, its path and query kept, whatever host the package names; the live run calls the host the app's connection's `environment:` chooses |
| Mappings of other capabilities (2026-11-13, chunk K4, the obvious recommendation) | `provide` names a capability a package may fill (area 11's table: not `database`, `cache` or `schedules`), else `package.provider_invalid`; every mapping is checked to be data, a call or expression anywhere being `package.provider_invalid`; and one for a capability whose mapping isn't read yet (`files`, `publishing`, `search`, `bot_check`, `documents`, `scanning`) is `toolchain.not_built_yet`, its suite coming with it |
| `provide publishing` (chunk J5b, decided by Richard, who accepted Claude's recommendation, 2026-12-02) | The page let a package fill `publishing` and said nothing of its mapping. Decided: one operation, `publish: { call: input: }`, its `input:` keyed by the operation's input field names as `provide receiving`'s are. A field is given `event.id`, `event.type` or `event.message`, `settings.<name>`, a value written there, or a nested block: an object's fields, or the fields of the one item of a list of objects, since each delivery publishes one event, as Pub/Sub's `messages: [...]` takes it. `event.message` is the JSON a queue is sent (area 12's "On a queue, one message", the trace as its `traceparent` member), sent to a text field as text or to a `Bytes` field as its UTF-8 bytes, which the wire carries in Base64; `event.id` and `event.type` go only to text fields. `event.message` is sent somewhere, and every required field is mapped; anything else is `package.provider_invalid` in the mapping's file. The answer is never read. Rejected: an `each:` over a list of one, more to write for the same thing; and a `failures:` table mapping the package's failures onto the capability's, since publishing has no failures of its own to map onto (area 12 settles a delivery by its failure's kind) |
| What each queue's HTTP API takes, as checked (chunk J5b, 2026-12-02) | Checked against the vendors' current references: SQS's `SendMessage` in AWS's JSON protocol (`X-Amz-Target: AmazonSQS.SendMessage`, `QueueUrl` and `MessageBody`, a string of at most 1 MiB, required); Pub/Sub's `POST https://pubsub.googleapis.com/v1/{topic}:publish` with `messages`, each `data` Base64 bytes; and Cloudflare Queues' `POST /accounts/{account_id}/queues/{queue_id}/messages` with `body` and `content_type` `text` or `json`. A package field can't yet hold raw JSON (an `AnyObject` is the app's own object type, never read), so a Cloudflare Queues package sends `event.message` as `body` with `content_type: "text"`, and a Worker consuming it reads the text as JSON; the producer binding on Workers still sends `json` |
| `publishing`'s conformance suite (chunk J5b, decided by Richard, who accepted Claude's recommendation, 2026-12-02) | Three cases: *message*, an event published through the mapping and its message found in the request, as text or as its Base64; *unavailable*, an answer of `503` read as a failure a delivery tries again; *refusal*, each failure the operation declares answered as the provider refuses it (its `wire_status:`, else 422, and its text at `error_code:`) and read as itself, skipped when it declares none. No live run, refused as `conform.refused`: it would put a message on the queue or topic the app's connection names, which whatever consumes it would act on. The SQS package (the repository's fixture, `jadpo-dev/package-amazon-sqs`) maps `SendMessage` and records its answer |
| The run a release shows (2026-11-14, chunk K4b, the obvious recommendation) | `jadpo package check` and the verifier run the suite of each capability a package fills whose suite is built, against its recordings and the local fake, in the pass that runs its code (never under `--no-run`). A suite that fails is a fact on the facts' grid and not a row of the bar, since the page has the registry leave the package out of that capability's listing rather than refuse the release, and a newer Jadpo's suite may add a case an older release can't pass. The verifier's answer holds each run as `conformance` with the release's digest, the pin. It stays out of `facts`, which the protocol's `Facts` mirrors and every released `jadpo` reads strictly, and the protocol's release answer is unchanged: the registry keeps it from the verifier's answer, read leniently by its provider package, as it keeps `fixes` |
| What a contract case is (2026-11-27, decided by Richard; built in chunk K4c) | A case is one of the app's tests that reaches a provider operation: through its calls, the triggers it runs and the subscribers its events reach, by a connection other than the ones `email:` and `ai:` name, whose calls a test answers otherwise. `jadpo test --kind contract` runs each with every call its `fakes:` doesn't script sent through the connection to the provider's sandbox, by the package driver as `jadpo dev` sends one, and the scripted ones still scripted. The connection's settings, its credential, environment and address, are read from the environment as `jadpo dev` reads them, the environment over `.env.local`, and every other setting as a test run reads it; one that nothing sets or that holds nothing valid, or whose environment chooses `live`, refuses the run before anything is sent (`test.contract_refused`). An operation of the app's own integrations that the app calls, written from the provider's documentation (`source: PackageSource.written`, the provenance table's word) and confirmed by no recording, that no case sent to the sandbox fails the run (`test.contract_uncovered`): a case that scripts it doesn't count, and an imported operation, whose shape came from the provider's own description, needs none. The run also takes the suite of each capability one of the app's own integrations fills and the app uses through it, by `ai:` or `email:`, through `jadpo package conform --live` once the cases have run, its connection held to the sandbox as theirs are; `receiving`, which has no live run, isn't taken. A path, line, name, `--failed` or `--affected` runs those cases alone, judging no operation and taking no suite. A case runs once, without the crash reruns `jadpo test` makes, each of which would send its calls again; the run keeps no record for `--failed`, and `--watch` refuses it. Jadpo generates no CI: the guide shows a scheduled job that runs `jadpo test --kind contract` |
| What `runs:` and `outbound:` take (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | `image:` is the image with its sha256 digest, `<name>[:<tag>]@sha256:<64 hex digits>`, the tag kept for the reader and the digest deciding what runs; `port:` a whole number from 1 to 65535; both required. `asks:` and `outbound:` hold hosts' names alone, lower-case DNS labels with no scheme, port, path or wildcard, since a grant is to a host and a wildcard would let a service reach hosts nobody reviewed. A connection grants only hosts its package asks for (`connection.value_invalid` otherwise), so the package says why each is needed; only a package with `runs:` takes `outbound:`. Rejected: an image by tag alone, which an upgrade or a registry could swap unseen |
| An asked host not granted (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | `connection.asks_not_granted`, a judgement call decided by a person: granting is the fix, and a decline with a reason above the connection keeps the service from a host it can work without (Gotenberg renders with the fonts it carries). Rejected: a plain error, which would force every asked host to be granted and leave the app no say; a notice, which a reviewer would never see before the service ran short of a host |
| A service in the network record (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | A connection to a package Jadpo runs has a `service <image>` line and a `host <name>` line for each host granted to it; the service is no outside host, so a new service alone isn't `NetworkChange.host_added`. A `service` line new on its connection or naming another image is `PackageChange.service_image`, its subject the connection, as `NetworkChange.host_added`'s is, since the image runs per connection and an own integration has no lock line to name. The report's granted rows are for "`Gotenberg.v8`'s service", and their JSON gives `granted_to` with the image. Before this chunk the record wrote `host service <image>`; such a before side reads as a service new on the connection |
| How `jadpo dev` runs a service (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | Through the Docker-compatible API over the engine's socket (`DOCKER_HOST`, else Docker's, Docker Desktop's, Podman's, Colima's and OrbStack's), with a client of Jadpo's own on the standard library, one connection per request. The app's network is a bridge with address translation off (`com.docker.network.bridge.enable_ip_masquerade=false`): checked on Docker Desktop 24, a container on it reaches no address or name beyond the machine while its port published on `127.0.0.1` answers there; an `Internal` network publishes no port, so the app as a plain process couldn't reach the service. On Linux the machine's own addresses stay reachable from it. Each container is created afresh with `Privileged: false`, `no-new-privileges`, no binds, mounts, volumes from elsewhere, devices or added capabilities, and restart policy `no`; removed, with the network, when the session ends. Calls to it go over plain HTTP to the address the host hands over, which no setting can move, and the call log names their source `service` |
| When `jadpo dev` starts a service (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | Once its image is accepted: the default branch's network record runs it, or an acceptance in `acceptances/` lists `<connection>: PackageChange.service_image`. With no before side nothing is judged and it starts, as `jadpo check` judges nothing then. A service waiting, or with no engine, answers its calls as a provider that is down, and the ready screen's alert says what to do; the session goes on serving the rest. `--fake <connection>` keeps it faked and starts nothing. A save that changes the image replaces its container; one that removes the connection stops it |
| A service and erasure (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | A connection to a service Jadpo runs, with no `host:`, needs no `erasure:` and no `ErasureNotPossible` acceptance: the service is stateless, with no volume, so it keeps nothing it is sent; the personal-data report says so. One the connection gives `host:` for runs elsewhere, under someone else's care, and is judged as any provider |
| A service's granted hosts, until they are routed (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K11) | Granted hosts are checked, reported, recorded and accepted, but no service reaches them yet: the Docker API can't let a container reach some hosts and not others, so the service reaches nothing beyond the machine, and `jadpo dev`'s alert says so. Failing closed keeps the grant from meaning more than it says. How a grant is routed is chunk K11c's maintainer decision |
| How a native deployable runs its services (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11b) | The deployable starts them itself, through the engine the machine has as `jadpo dev` finds one, after its stores are checked and before it listens, on a network `jadpo-<app>-<deployable>` and as containers `jadpo-<app>-<deployable>-<connection>`, the names a Worker's are built from, with the three settings. It supervises them: each checked every second, one that stopped by itself or whose health check failed started again afresh after a second, doubling to a minute, back to a second after a minute's running; the engine's restart policy stays `no`, so each restart is the deployable's, counted and logged (`service.restarted`), and a stop an operator asked for holds. A service that can't start doesn't stop the deployable, whose calls to it answer as a provider that is down while it keeps trying, so an engine that comes up after the app at boot is found. Once serving has stopped it removes what it started. `jadpo dev` supervises the same way. Rejected: the engine's restart policy, whose restarts the app would only notice by polling, which keeps containers going after the app has gone and undoes an operator's stop; refusing to start without an engine, which would make the boot order of the engine and the app matter |
| The Compose file `jadpo build` writes (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11b) | `build/target/<deployable>/compose.yaml`, beside a native binary whose connections run services: each service exactly as the deployable starts it (names, network with address translation off, the three settings, its port on `127.0.0.1` at a port the engine picks, restart `no`), so an operator who runs containers with Compose starts the same ones. A container the deployable finds running its image under the service's name is used as it is and supervised, and left running when the deployable stops, since it didn't start it. The app itself isn't in the file: a native deployable is one binary, not an image, and putting it in a container would need a base image Jadpo chose for every app. Rejected: services named for each process, which a Compose file can't name; a file the deployable reads to start them, which would be configuration to audit beside the code |
| How `jadpo services` reaches the running app (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11b) | Through a Unix socket the running app listens on, `jadpo dev` and a deployable alike, named by a digest of its services' network in the folder `JADPO_SERVICES_SOCKETS` names, else `jadpo-services` in the system's temporary folder, made the app's user's alone (0700, the socket 0600) and refused when other users can change it: as private as the engine's own socket, with no port and no credential. One JSON request a line and its answer a line. `--deployable <name>` names a deployable of the project in the working folder; without it, the project's `jadpo dev`. `shell` runs the engine's own command line, `docker exec -it` or `podman exec -it`, in the container `jadpo dev` names, and a deployable refuses it, development only. Rejected: an HTTP endpoint on the app, which would need its own authentication and could be reached from elsewhere; the commands reading the engine themselves, which area 11 rules out in production and which would undo the supervisor's state |
| A service's output in the logs (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11b) | A deployable follows each service's output through the engine and logs each line as `service.output` with `service`, `stream` and `line`, as it logs `service.started`, `service.restarted`, `service.failed` and `service.stopped`, and sends them all with the app's OpenTelemetry logs when `telemetry:` sends logs, from a thread with its own program and telemetry, a second's worth at a time. `jadpo dev` doesn't copy them into its session's telemetry; `jadpo services logs` reads them. A call to a service is a provider call span named by its connection and operation, as any provider's |
| What an app's contract run sends (decided by Richard, who accepted Claude's recommendation, 2026-11-27; built in chunk R10b) | The app opts in with `report_decode_failures: true` in `application { }`'s `packages:`, the section that already says where its packages come from; left out or `false`, nothing is sent, and anything else, or the setting written twice, is `package.decode_reports_invalid` and sends nothing. Opted in, each answer from the sandbox that an operation of a package installed from the registry couldn't decode, the call's own fault that its answer doesn't decode, is cut to `jadpo_registry::report::shape_of` as its case ends and sent to `POST decode-failures` with the lock's scoped name and version and the operation once the cases have run, once per package, operation and shape. A package from git or a folder, or the app's own integration, has no page at the registry and sends nothing, nor does an answer that isn't JSON. A registry that can't be told, or that answers 404 or 405 for the row, is one `alert` line and stops the rest, and the run's result stands. Turning it on needs no acceptance: a shape holds no value of the answer, a member name that isn't a field's being `*`. Rejected: a `jadpo test --kind contract --report` flag, since what leaves an app belongs in its committed settings, where a reviewer reads it, and not in a CI job's command line; and a key on each connection, since the choice is the app's, the shape carries nothing to choose between packages for, and one setting is one place to read. |
| What a package reads (decided by Richard, who accepted Claude's recommendation, 2026-11-29) | A package's `use` lines name only its own folders; it may use the built-in types and the standard library, and nothing of the app that installs it: not `shared/`, a domain, a root file or another package (`package.reads_app`). The app's own integration in `shared/providers/` follows the same rule, so it can be published unchanged. A value of the app's reaches a package only as an argument of the package's own types or an `AnyObject` (area 2). Rejected: reading `shared/`, which would make a package mean something different in each app, leave the verifier, which checks a package with no app, checking something no app runs, and let a provider package name the app's types, which `AnyObject`'s rules rest on it never doing; and reading `shared/` in the app's own integration only, which would have to be undone before it could be published |
| A provider's own package (decided by Richard, who accepted Claude's recommendation, 2026-11-29) | A publisher may prove it holds a domain, with a DNS record the registry checks (REG-35's verification). A provider package whose every host, its `hosts:` and each `asks` host, is under a domain its publisher proved is marked the provider's own: the registry's answer for the package says so, `jadpo package add`, `show` and `search` print it beside the publisher, and its page shows it. A reserved brand name (`Stripe`, `Twilio`, `GitHub`) goes only to a publisher who proved the brand's domain, or to `@jadpo`. The cached, digest-pinned copy is what the registry already serves for every release, the archive its verifier checked at the tag, so the provider publishes from its own repository like anyone and an app installs from the registry, needing no `PackageChange.git_source`. `official` stays the mark of Jadpo's own `@jadpo/…` packages, which Jadpo curates. Rejected: Jadpo marking a provider's package official by hand, a judgement no one can check, where a proved domain is a fact; a separate mirror of providers' repositories, when every release is already served from the registry's archive by digest; and installing a provider's package from its git repository without an acceptance, which would make "from the provider" a claim about a URL rather than a proof |
| Checking for updates (decided by Richard, who accepted Claude's recommendation, 2026-11-29) | `jadpo package outdated`, in the `package` family as every package command is (the question's `jadpo packages outdated` was a placeholder), lists every installed package: the release installed, the one `update` would take (the newest of the same major at least three days old, or one marked urgent), the newest of a later major (`update --to`), and each advisory against the installed release and whether the app reaches it, as `audit` says. It asks the registry for registry packages and the repository's tags for git ones, says `not checked` for a folder or a link, changes and compiles nothing, passes whatever it finds, says on a package's line when its source can't be reached, and takes `--json`. The plan for one package stays `update <name> --plan`, which compiles the app against the release, and with `--to <version>` plans a chosen release, a downgrade included. Rejected: compiling the app against every package's next release, a plan per package each run, which is slow and noisy where most of a list needs nothing; failing when an update waits, which would fail every CI run for news, where `audit` already fails on an advisory the app reaches; and a plan for a chosen version or a downgrade in `outdated`, which is `update --to <version> --plan`'s job |
| What `package.reads_app` covers, as built (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | In a package's code, installed or the app's own integration, any `use` line but one naming the package itself is refused at its path, its braces' names counted as brought in so nothing else is said of them; a name only the app declares, or a package name other than its own, is refused where it is written, naming the file that declares it. Package code writes its own names bare, so it never needs a `use` line. Neither carries an edit: removing the line leaves the need, which only declaring the type in the package meets. Recipes and `sample/` are data, which an app copies in, so their `use` lines are untouched. Rejected: refusing only the `use` line, which left the name itself as `semantic.unknown_name` suggesting the very name written; and an automatic fix |
| How `outdated` reads each source (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | A registry package is one `GET packages/...` (two once handed to a successor, whose releases `update` takes) and one `POST advisories/query` for all of them; once the registry is out of reach, every registry line says so without asking again. A git package's repository is read with `git ls-remote --tags`: the `v<version>` tags by name, pre-releases left out, the newest of the installed major as what `update` takes and the newest of a later one as the new major; nothing is downloaded. `update` itself still reads each tag's `surface.jadpo_record`. Rejected: cloning each repository to read its surfaces, which downloads every git package's code on every run for a list |
| Whether the app reaches an advisory, in `outdated` (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | `outdated` lists each advisory against the release installed, with its range and summary, and its hint is `jadpo package audit`, which says whether the app reaches each; this amends "Checking for updates" above, since working reach out builds the app's graph, which is compiling, and `outdated` compiles nothing. Rejected: checking the app, as `audit` does, which makes a metadata list as slow as a check; and reading reach from `build/manifest.json`, since `build/` is never read as input |
| A package's next major, in `outdated` (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | Shown as `new major`; it is taken with `jadpo package add <name> --to <version>`, beside the installed one, since a new major is a new package and `update --to` refuses it. Area 18's "which `update --to` takes" said otherwise and is corrected |
| `outdated`'s screen (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | A table of every lock line: `package`, `installed`, `update` (the release `update` takes, `urgent` beside one taken before its three days, or the newest still waiting as `<version> waiting`, its day in `--json`), `new major` and `source`; a folder or link reads `not checked` under `update`, and a source out of reach `can't be reached`, its `source` marked `▲`. Advisories follow as a list, then the footer, `N of M packages have a newer release` or `nothing newer`, with advisories, not checked and unreachable counted, then one hint: `jadpo package audit` when there are advisories, otherwise `jadpo package update <name> --plan` for the first package with an update. It always exits 0, and a package name is `cli.package_arguments` pointing at `update <name> --plan`. `--json` gives each line's `package`, `source`, `from`, `installed`, `update`, `urgent`, `waiting`, `later_major`, `successor`, `advisories`, `checked` and `unreachable`, and the counts `newer`, `not_checked` and `unreachable` |
| Planning a downgrade (decided by Richard, who accepted Claude's recommendation, 2026-11-30; built in chunk K7) | `update <name> --to <older version> --plan` plans going back as it plans going forward: its status line says `from 2.1.0 back to 2.0.0`, its footer `downgrade planned`, and `--json` has `downgrade: true`. The registry's change records run forwards, so a downgrade's change record is worked out from the installed and the older surfaces, as for a package from a folder or git. Rejected: refusing a downgrade, which an app rolling back a bad release needs |
| Personal-data labels on every field a package sends (decided by Richard, who accepted Claude's recommendation, 2026-11-29) | A category, a standard personal type or `personal: none` on every field an operation sends, refused without one at the publishing bar (`package.personal_unlabelled`), and an app's personal value given to a `none` field refused (`data.personal_into_unmarked`, declinable); area 15's notes, "Personal-data labels on every field a package sends", has the decision |
| Replies in XML (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2d) | A provider says it takes its replies as XML with `reply_format: ReplyFormat.xml` in `provider.jadpo`'s `webhooks:`, `ReplyFormat.json` when left out, since a provider replies in one format (Twilio's calls and messages both take TwiML). The reply is written from its type's codec by fixed rules, so spellings and built-in encodings are the JSON's: the reply type is the root element, named by its own `wire_name:` or its name; a field of one value an attribute; the one field marked `wire: Wire.xml_text` the element's text; an object a child element by its field's spelling; an enum any of whose variants carries fields a child element by its variant's spelling; a list one element per item. The document is the declaration and the root, compact, sent as `text/xml`, the type Twilio's documentation names; checked against Twilio's `<Say>` and `<Gather>` examples. Rejected: a `Protocol.` variant, since `protocol:` is how calls' bodies go and Twilio's calls are forms while its replies are XML; the format on each event or reply type, which says once per event what is true of the provider; a field setting naming each field's place (`xml: attribute`, `element`, `text`), more to write than TwiML needs when types already decide all but the text; BadgerFish-style spellings (`@voice`, `$`), which would make the spellings wrong on JSON; and naming the root by the type's name alone, which would force every TwiML type to be called `Response` |
| What a reply in XML refuses, and reading XML (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2d) | Every value is escaped (`&amp;`, `&lt;`, `&gt;`, a carriage return `&#13;`; in an attribute also `&quot;`, `&#9;`, `&#10;`), so no value adds markup, and the writer emits no document type, entity declaration, comment or processing instruction. Spellings must be XML names without `:` or a leading `xml`, checked by the checker and again by the writer. A value holding a character XML 1.0 can't carry is a fault answered `500`, its claim given back, rather than dropped or replaced, so the provider never acts on altered text. Maps, lists of lists, multi-member standard types, `decode:`/`encode:`, `wire_parts:`, two text fields and text beside elements are refused, as is `Wire.xml_text` or an object's own `wire_name:` where no XML reply reaches. Nothing reads XML: Twilio's webhooks are forms. A later XML reader refuses any document type outright, so no external entity, DTD or entity expansion is ever read. Rejected: mixed content, which TwiML needs only for SSML inside `<Say>`, left for when a package needs it |
| Kafka's connection (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | `driver: Driver.kafka` takes `brokers:` (`host:port` separated by commas, the port 9092 when one gives none), `topic:`, the one topic it reads and publishes to, and `group:`, the consumer group `receiving:` needs, each text or a `Text` setting, a topic or group named as Kafka names a topic; `credential: { mechanism: SaslMechanism.<plain, scram_sha_256 or scram_sha_512>  username:  password: }`, the password a secret setting; and `authority:` or `tls: false`, read as a database connection's. One topic per connection, as a Cloudflare queue is one queue, so `receiving:` and `publishing:` name connections, not topics. A client certificate, OAUTHBEARER and Amazon MSK's IAM sign-in wait for an app that needs them |
| How the driver speaks Kafka (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | Kafka's protocol written in `jadpo-drivers` over the host's `Transport`, as Redis's and PostgreSQL's are, at one fixed version of each API, every one taken by Kafka 2.1 and later, Kafka 4's among them, and none of the flexible versions. No client crate: rskafka, the pure-Rust client, has no consumer groups and opens its own sockets; librdkafka is C; `kafka-protocol` brings a crate per codec and a generated surface far past the thirteen requests the driver makes. Batches are read in every codec Kafka names, gzip through `miniz_oxide`, Snappy, LZ4 and Zstandard through `snap`, `lz4_flex` and `ruzstd`, all pure Rust and permissively licensed, since a consumer that couldn't read a producer's codec would stall its partition |
| How a topic is received (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | Each server is one member of the group, kept by its host between ticks and heartbeating on each poll, its session Kafka's default 45 seconds; partitions are handed out with Kafka's own `range` assignor, so a broker's tools describe the group; a partition the group has never committed starts at the earliest offset Kafka keeps, as a queue delivers what was sent before its consumer existed; only committed transactions are read. A partition's offset is committed past each message kept, a repeat or parked; a message the store can't take stops its partition there and is read again, with all after it, next tick. No dead-letter topic: Kafka keeps the topic for its retention whatever happens, so parking in `jadpo_parked_messages` is the dead letter, as on every queue, and nothing is retried on a timer. A member that stops isn't removed with LeaveGroup; its session lapses |
| How an event is published to Kafka (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | One record per event: keyed by the event's id and placed by Kafka's default partitioner (murmur2), so another client agrees where an id goes; its value the same `{"id", "type", "data"}` body a webhook posts; `content-type` and `traceparent` headers; uncompressed, acknowledged by every replica in sync. The producer isn't idempotent or transactional: a receiver drops a repeat by the event's id, as for webhooks. A Jadpo app receiving another's Kafka events reads them from the body's root, so the `data` envelope needs `receiving:` to read an event from a member, which isn't built |
| Kafka on Workers (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | Refused for both directions (`deployable.target_unsupported`): a consumer stays a member of its group between reads, which a Worker's isolate can't, and publishing alone would open a connection, sign in and look up leaders for every event. A Worker receives a topic through a Cloudflare queue the topic is brought to |
| Kafka in development and tests (decided by Richard, who accepted Claude's recommendation, 2026-12-01; built in chunk L2g) | `jadpo dev` reads no topic and logs each event it would publish; a test's host catches published events and reads a topic only through a consumer the test gives it. The driver is tested against an in-process Kafka double, on a pipe and on a port, and against a real broker when `JADPO_TEST_KAFKA_URL` names one, a run without it printing a `skipped:` line |
| Where `jadpo package add` reads another app's API (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K9) | From a folder holding `app.jadpo`, the app compiled as it stands and its document worked out as its `jadpo check` would write it, never read from `build/`, which may be stale or missing, and nothing written in the other app; the app must check cleanly, and one with several APIs needs `--api <name>`. From an address, the API's address as a client calls it, the document fetched from `<address>/openapi.json`, where every API serves it, or from the address itself when it ends in `.json`. Rejected: requiring `jadpo check` in the other app first, one more step that can go stale; and a document's own URL only, when the page's example gives the API's address |
| Fetching another app's document (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K9) | Once, over HTTPS or HTTP to this machine, never following a redirect, so a key is never sent anywhere but the address given, at most 8 MB; the key in `JADPO_PACKAGE_KEY`, sent as `Authorization: Bearer`, since a served document needs its API's sign-in, an environment variable as `JADPO_REGISTRY_KEY` is, so it never sits in shell history. The document is untrusted: read only as JSON, by the importer, and refused unless it is a Jadpo application's (`cli.package_arguments`, pointing to `jadpo package import`), since an installed package can't take the corrections a plain document needs. A 401 or 403 says whether the key was set; everything that can't be read is `install.fetch_failed` |
| An `app` source in the lock (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K9) | `package Depot.v1 version 1.0.0 app <folder or address> [api <name>] digest <d>`: the folder relative to the project, as a `path` source is, or the address as given, so `update` can read the same API again. Shown as `app ../depot`, or `app ../orders, its \`partners\` API`. A package made this way may be `Licence.proprietary`, as one from git may, since another app of your own company or a partner's is private code; `package.licence_not_allowed` now names both |
| A package made from another app's API (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K9) | Named from the document as the importer names it, `v1` for any Jadpo application whatever its version hash (which can be all digits), or `--as`; version 1.0.0, its surface written at that version, then verified, installed and locked as any package. Its fields carry no personal-data labels, which only the other app could give, so `package.personal_unlabelled` in the scratch app it is verified in doesn't refuse it, and installed its fields count as ones that may hold personal data, as any installed package's unlabelled fields do. The screen is `add`'s, with `read` and `events` rows in place of `surface`, and a footer counting operations, types, failures and events as the import's does. `update` makes one again (chunk K10, below) |
| The events in a package made from a Jadpo app (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K9) | `x-jadpo-events` gives the provider `webhooks: { check: SignatureScheme.standard_webhooks event_id: "id" event_type: "type" }` and one `public` event in `events/` for each event with a component schema, named after the schema, `wire_name:` the type it is named by outside, `occurred_at: Instant`, and `data:`, the payload as a type `<Event>Data`. A package's event is read from the body's root and a Jadpo app posts `{"id", "type", "data"}`, so the payload is a field rather than a new `webhooks:` key saying where the fields are, which would be a language change; `occurred_at` is the signature's time, since the body gives none. An event with no schema of its own (the audit entry) is left out and listed, and every event is when the scheme is one the importer doesn't know |
| How `update` makes a package from another app's API again (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K10) | From the folder or address and the API its lock line names, `--api <name>` picking one when the lock names none and the app now has several. It is up to date while the document's digest is the one its `provider.jadpo` records. Otherwise it is made again and its surface compared with the installed one as the depot's `jadpo check` compares its API record (area 7, "Breaking changes"), each operation read as its route, each object as an object with its refined types written out, each failure by its code; a package's `?` field, which may be left out or be `none`, counts as one callers may leave out, since the package can't tell the two apart; and a type no operation reaches is an event's payload, which subscribers read. No break is the next minor version in place, or the next patch when no surface entry changed; a break is a new major version, `<Name>.v<newest held + 1>` at `<major>.0.0`, installed beside the old one from the same source, as `add` installs a second major, its screen listing each break and each of the app's calls it breaks, and `--plan` showing the same while changing nothing. Rejected: the publishing bar's version rule, which calls any field added a break and so would make a new optional field a new major; and a flag to allow a major, since the page says a break becomes one |
| Saying a package made from another app is out of date (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K10) | `jadpo check` compiles each app a package was made from by folder, once, and compares the document it gives now with the digest the package records; one that differs is an alert naming `jadpo package update <name>`, never an error, since what was installed still compiles and an additive change breaks nothing. An app that doesn't check says nothing here, its own check saying why; an address isn't read, since `check` never goes online; and an older major held beside a newer one from the same source is meant to be behind. Rejected: an error, which would fail every caller's CI on any change to the other app |
| Reporting breaks across apps (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K10) | "One repository" is the called app's git repository: every `jadpo.lock` git lists there, tracked or not and not ignored, is read, and each line made from this app's folder whose document is out of date is compared with the package the API makes now, as `update` compares them. Each call the other app's code writes through a connection to that package, outside tests, to an operation a break reaches is `install.call_broken`, an error in the called app at the other app's call, run once the called app's own errors are only acceptances, since its API is read from code that checks. It is cleared by keeping the API or by making the other app's package again and moving its calls in the same change; an acceptance doesn't clear it, since it accepts breaking clients nobody can see, and these can be seen and moved. The installed package is compared, not the default branch's record, so a caller that has already moved has nothing broken. Only calls are named: a subscriber to an event whose payload breaks finds it when its package is made again. The rule is in the `install` family and area 14, beside `install.link_refused`, since only `jadpo check` reading other apps raises it. Rejected: comparing with the merge base's record, which can't tell a caller that has moved from one that hasn't; and listing the calls on the acceptance's error, which an acceptance would then let through to a caller broken in production |
| The WebSocket driver (decided by Richard, 2026-12-24, for apps that control devices: subscribing to the events hardware sends, and sending it events; the details chosen by Claude where the pages didn't say) | `driver: Driver.websocket`, a built-in driver like Kafka's, since a socket stays open between calls, and native only: a Worker's isolate can't hold a socket between invocations or reach a private network (`deployable.target_unsupported`). `address:` is `wss://`; `ws://` only to this machine or with `tls: false`. **Private addresses:** the outbound guard stays public-only by default, as for providers; `private_network: true` flips it to private-only (IPv4 private and shared ranges, IPv6 unique local), never link-local, where metadata services answer, and never public, so DNS can't move the socket either way; this machine either way. `tls: false` needs `private_network: true` and is listed `without TLS`; a credential then crosses the network as it is, which the report shows a reviewer, unlike Kafka's PLAIN, which is refused without TLS, because devices on a house's network commonly offer a token over plain `ws://` and have no SCRAM-like alternative. TLS otherwise as a database's, `authority:` for a device's own certificate. `credential:` is `bearer:` or `username:`/`password:` on the upgrade; a credential in a first message or the URL is a package's job. `receiving:` reads text frames as a queue's messages (`type_at:`, `id_at:`, optional here since devices often send no id); unreadable frames, binary ones included, are parked; a store that can't take one stops reading the socket, and what was read but not kept is lost on a crash (at most once, since a socket has no acknowledgement). `publishing:` sends each delivery as one frame of the webhook body; written is sent; deliveries wait while the socket is down and retry as webhooks do; `expires_after:` (at most 24 hours) is required on a WebSocket publishing entry (`publishing.invalid` without it), since a stale device command can do harm. `publishing:` may list a package's public event in the device's spelling, as the MQTT driver's row says. One server of a deployable holds each socket, by an advisory lock in the events store, another taking over within ten seconds. Reconnect from 1 s doubling to 60 s with full jitter, forever, refusals at the longest wait; Jadpo pings every 30 s and reconnects after 90 s of silence; frames at most 64 KiB, as a WebSocket route's. `/health/ready` lists it as `connected` or `reconnecting` and never fails for it. How it runs (chosen by Claude, 2026-12-24): the lock is PostgreSQL's session advisory lock, on a connection of its own, so a lost server's ends with its session; the holder checks that session every five seconds and a server without it tries again as often. The holding server's first worker holds the socket; a delivery attempted on any other worker or server is given back without counting an attempt, and the holder sends what is due through its socket every second, expiry checked before that. An address off the network the connection says, a public one with `private_network: true` or a private one without it, is refused before connecting and logged `misconfigured`, at the longest wait. `ws://` to this machine needs no `tls: false` |
| A built-in Matter controller (decided by Richard, 2026-12-24, for apps that control devices: a Matter controller built in, with no Home Assistant, Matter server or other program, using a Thread network through a border router and acting as a Thread router and border router through a USB radio, device attestation always verified; the details chosen by Claude where the pages didn't say) | `driver: Driver.matter`, a built-in driver, native only (`deployable.target_unsupported` on Workers), at most one an app (`connection.matter_repeated`) since one fabric is one controller identity and two in one app would split its devices. Built in, not a package, because Matter is its own protocol over UDP, mDNS and Bluetooth, holds sessions and subscriptions open, and needs attestation, which a package's HTTP operations can't express; and not a program beside the app, because each device's state, command log and policy belong to the app's own store and checks. The implementation is rs-matter (Apache-2.0, on crates.io) wrapped in a native-only crate and pinned, its protocol behind Jadpo's own types so it can be replaced; no C++ SDK. The alternative, a WebSocket driver to an outside Matter server, stays possible through `Driver.websocket` and was refused as the way in, since it puts another program between the app and its devices |
| The fabric's keys (2026-12-24, Claude's choice under the decision above) | `fabric: config.x`, a `Matter.Fabric` setting, always secret, made by `jadpo matter fabric new <setting> --root-key <file>` (or `--stdout` for a pipe), never by hand. It holds the fabric id, the root certificate, an intermediate key and certificate, Jadpo's own operational certificate and key, and the IPK; the root key goes to an operator-only file and never into the running app, needed only by `fabric rotate`. The test vendor ID `0xFFF1` by default, `--vendor-id` for a company's own. Devices, their certificates and the next node id live in the events store (`jadpo_matter_*` tables), so a database backup holds them and a replica takes over. Alternatives: keys in the database (refused: a dump would leak the fabric), or the root key in the app (refused: a compromised server could mint fabrics' worth of identities and could never be rotated away from) |
| How devices reach an app's records (2026-12-24, Claude's choice under the decision above) | A built-in `Matter.Device` record per device, and `Matter.Endpoint` (device id and endpoint number) as the address every command takes. An app keeps `Matter.Endpoint` in its own entities' fields and maps devices to its records in a subscriber to `Matter.DeviceAdded`; Jadpo never creates app records. A `Matter.Endpoint` is made only by Jadpo, never by a request, setting, constant or code (`type.matter_endpoint_made`), so a caller can only reach a device through a record or the device store, and policy follows the record. Alternative: an app entity marked as a device (`device: Matter`), refused since the mapping of endpoints to app concepts (one lamp, a socket of a strip, a sensor in a lamp) is the app's |
| Commands as calls (2026-12-24, Claude's choice under the decision above) | Each cluster is a call group on the connection, `home.on_off.toggle(endpoint)`, its fields as named arguments, `write_<attribute>` for writes and `read` for a state now. Outside calls as any provider's: actions only, the listed domains, never in a loop, failures mapped at the call (`unreachable`, `unsupported`, `refused` with its `Matter.Status`, `device_gone`). Absolute commands and writes are marked safe to repeat; relative ones (`toggle`, `step`, `setpoint_raise_lower`) are unkeyed changing calls, one an action and `outcome_unknown` when the answer is lost, so a lost toggle is parked rather than sent twice. `timeout:` 5 s by default, at most 30; `rate_limit:` 10 commands a second for each device by default, failing `rate_limited` unsent. Alternatives: one generic `invoke(endpoint, command)` (refused: untyped), or an input object for each command (refused: commands have few fields and the named-argument form already exists, as `on_behalf_of:`) |
| The command log (2026-12-24, Claude's choice under the decision above) | Every command and write is logged in `jadpo_matter_log`, written as `sending` before it goes out and completed with its outcome, with principal, action, request, device, endpoint, cluster, command, fields and outcome; reads aren't logged. `audit: { retention: { after: } }`, a year by default; erasure writes `<erased>`; `Matter.CommandRecorded` emitted only when something listens, as `AuditEntryRecorded` is. Alternative: logging through the audit trail of the app's entities, refused because a command changes no row |
| Reports as events (2026-12-24, Claude's choice under the decision above) | `receiving: { <conn>: { events: [...] min_interval: max_interval: } }`, as a queue is received: each `Matter.<Cluster>.Changed` listed is a subscription Jadpo holds on every endpoint that has the cluster, one subscription for each device. An event is emitted only when a report changes the state Jadpo keeps, in the same transaction, its id from the device's data version; at least once and unordered, as every delivery. Device events (`DeviceAdded`, `PairingFailed`, `DeviceChanged`, `DeviceRemoved`, `ReachabilityChanged`) are emitted by Jadpo. Defaults 1 s and 1 min, each at most an hour. Alternative: subscriptions declared per entity, refused since the clusters an app hears are app-wide and a device's subscription holds them all |
| Pairing and removal (2026-12-24, Claude's choice under the decision above) | Stage one pairs a device on the network from its pairing code, as a second admin from Apple Home, Google Home or a maker's app, or from its label on Ethernet; Bluetooth pairing with `wifi:` and `thread:` credentials later, on Linux through BlueZ (macOS keeps Matter's Bluetooth service for its own apps). `home.devices.pair(code, label:)` returns a `Matter.PairingId` and pairs in the background, one at a time, reporting `DeviceAdded` or `PairingFailed` with a closed `Matter.PairingRefusal`; `jadpo matter pair` prompts for the code hidden. The code is a `Matter.SetupCode`, a secret value, never stored or logged. Removal sends RemoveFabric and deletes the record; `forget:`/`--forget` for an unreachable device; a device that drops the fabric itself leaves with reason `left`. Node ids are never reused. Jadpo writes only its own fabric's access-list entry |
| Device attestation (decided by Richard, 2026-12-24: verified, never skipped outside tests; the details chosen by Claude) | Every pairing checks the DAC chain through its PAI to a PAA the CSA lists, the Certification Declaration's signature and its vendor and product, the nonce signature and the revocation list, with the PAAs, CD signing keys and revocations shipped in each release from the DCL. A failed check refuses the device whatever the connection says. Test PAAs only with `test_devices: true`, which needs `PolicyChange.matter_test_devices`, and the device is marked `test`. There is no setting that skips attestation. Alternative: fetching the DCL at run time, refused for stage one since a pairing would then depend on a network service; refreshing between releases can be added |
| Thread (decided by Richard, 2026-12-24: both an existing Thread network through a border router on the LAN, and Jadpo's own radio as a controller; the details chosen by Claude) | Through a border router, Thread devices are IP devices; Jadpo needs only the host to accept the border router's route information, and says which sysctl when a device is unroutable. `thread: { dataset: }`, a `Matter.ThreadDataset` setting (always secret), pasted, made with `--generate`, or read from a border router by `jadpo thread dataset fetch` over ePSKc. `thread: { radio: }`, a `FilePath` to a Spinel RCP dongle, runs OpenThread in-process through esp-rs/openthread (crates.io only, or stop and ask), joining the dataset's network as a router or forming one, with an in-process SRP server so devices register with Jadpo. `border_router: true` makes Jadpo the border router (RA/RIO, the mDNS advertising proxy, forwarding and NAT64), Linux only with `CAP_NET_ADMIN`, `CAP_NET_RAW` and a TUN device checked at start, and `NetworkChange.border_router` to accept. Alternatives: ot-br-posix beside the app (refused: another program), or a radio only through a border router's REST API (refused: vendor-specific) |
| Where the controller runs (2026-12-24, Claude's choice under the decisions above) | One deployable reaches the Matter connection (`deployable.matter_shared`), and one server of it holds the fabric by a lock in the events store, a second waiting not ready and taking over within ten seconds, as a WebSocket driver's socket. Linux and macOS natively; Bluetooth and the border router on Linux only; containers need host networking |
| How the fabric is kept and held (2026-12-25, Claude's choices in chunk MT1, under the decisions above) | The controller is `jadpo-matter`, native only, on rs-matter's own crates at 0.5.1 (`rs-matter-cert`, `-crypto` with RustCrypto, `-tlv`, `-utils`), not its whole stack, which holds a device's side Jadpo doesn't need yet; its one unmaintained dependency, `paste`, a build-time macro, is an advisory ignored with its reason. The setting is `jadpo-matter-fabric:1:` and unpadded Base64url of a versioned record: the fabric id, vendor ID, Jadpo's node id (1), the group key, the intermediate and operational private keys, then the root, intermediate and operational certificates in Matter's TLV. It is checked whole as a server starts: each certificate's role and fabric id, the chain's signatures from Jadpo's certificate to the root, and each key against its certificate; a setting that fails stops the start, naming the setting, never its value. Certificates are valid from a day before they are made and never expire, as Matter's operational certificates usually are. The root key is a PKCS #8 PEM file, made `0600` and never written over; it is removed again when the setting can't then be written. Devices' node ids start at 2. The lock is a PostgreSQL advisory lock in the events store on a connection of its own, as a WebSocket's socket, its key from the connection's name, checked every five seconds. `/health/ready` lists the connection as `{"fabric": "held" \| "standby" \| "no_fabric", "reachable": n, "devices": n}`, a standby `not_ready`; a standby answers everything else 503 `unavailable` and runs no tick. `jadpo dev` with no fabric set runs an empty stand-in. `jadpo matter` asks a running app over a socket in `JADPO_MATTER_SOCKETS`, else `jadpo-matter` in the temporary folder, named as `jadpo services`'s are; the server that opens it first answers. The root fingerprint is the SHA-256 of the root certificate's X.509 form, 64 hexadecimal digits, so it fits a line. Until a deployable can reach the connection, with the `home.devices` calls, `deployable.matter_shared` isn't in the catalogue and a built deployable's plan keeps no Matter connection, so `jadpo dev` runs the controller and a build doesn't yet |
| Encodings for quantities, decimal money, `Bool`, durations, percentages and times (decided by Richard, 2026-12-24, because devices and integrations send bare numbers, such as a thermostat's `{"ts": 1792400400, "temp_c": 21.5}`, and the same holds for money, time and weights; outside wire shapes stay in packages, never the app's own types; the details chosen by Claude where the pages didn't say) | Sixteen encodings, from eleven. **Quantities:** `Wire.number` or `Wire.text` with `unit:`, a unit of the field's kind (`unit: TemperatureUnit.celsius`), written on the field beside `wire:` as `currency:` is beside `Wire.minor_units`, and named as `text.format`'s `unit:` is, which means the same thing; `unit:` is required, since a bare number with no unit is what a quantity exists to prevent. Read as `units.of` converts, exactly to the base unit and rounded half to even to the kind's scale, so a measurement finer than the kind keeps is rounded, not refused; written as `text.format` works out the number in that unit, so 70.1 °F, held as 294.317 K, goes back as `70.1`, not `70.101`. Out of the type's `min:`/`max:` is the fault `min`/`max`; past the kind's range the fault `max`, not the defect an overflow in code is. **Money in major units:** `Wire.number` or `Wire.text` on `Money` whose type fixes its currency, the places from the currency; fewer places exact (`12.5`), since JSON writers drop trailing zeros; more places, `12.500` included, the fault `too_many_places`, `money.of`'s failure for the same amount, since rounding money a provider sent changes what was charged; written with exactly the currency's places. Money in major units whose currency is another member is an operation's `decode:`, since `wire_parts:` reads the contract's minor units. **Added from the audit:** `Wire.number`/`Wire.text` on `Bool` (`0`/`1`, `"true"`/`"false"` in any case), common in device payloads and older APIs; `Wire.seconds` and `Wire.milliseconds` on `Duration` (OAuth's `expires_in`, timeouts, call lengths), own names because a `Duration` isn't a quantity and has no unit enum for `unit:`; `Wire.percent` (`85`) and `Wire.decimal_fraction` (`0.85`) on `Percentage` (battery, humidity, progress; confidences), two names because a bare number where a percentage goes is the 0.2-or-20 confusion the type ends, and not `proportion` or `fraction`, which are a `Ratio`'s folded name and a standard type; `Wire.hours_minutes` on `LocalTime` (`"07:30"`, schedules and opening times), which the contract refuses since it writes seconds, a time with seconds failing `hours_minutes` when sent; and a fraction read by `Wire.unix_seconds` (`1792400400.25`, as Python clients and many devices send), kept to the millisecond and finer places dropped toward the earlier time, as an `Instant` can't hold them, while writing stays whole seconds so no provider that takes them changes. Left out: `CalendarDate` as `YYYYMMDD`, mostly fixed-width files and EDI rather than providers' JSON, and a `decode:` pair covers it; a quantity with its unit in the text (`"21.5 °C"`), whose spellings vary by provider, a `decode:` pair; a `Percentage` or a `Duration` as text, a `Bool` as `"1"`/`"yes"`, and durations in minutes or hours, each rare enough for a `decode:` pair; writing a fraction of a second, until a provider needs it. Rejected: inferring a quantity's unit from the member's name (`temp_c`), which a reviewer can't see; a unit on the type rather than the field, since the unit is how one provider sends it, not what the type is; and rounding money to the currency's places |
| The MQTT driver (decided by Richard, 2026-12-24, for home automation devices and bridges: most off-the-shelf devices and bridges, such as Zigbee2MQTT, Shelly, Tasmota and ESPHome, publish to an MQTT broker on the local network; the details chosen by Claude where the pages didn't say) | `driver: Driver.mqtt`, a built-in driver, since MQTT is its own protocol and holds a session, and native only (`deployable.target_unsupported`). **The connection** follows the WebSocket driver's: `address:` `mqtts://` (8883), `mqtt://` (1883) only to this machine or with `tls: false`, which needs `private_network: true` and is listed `without TLS`; `authority:` for a broker's own certificate; `credential:` `username:`/`password:` (secret), optional for an open broker. No client certificate, as for Kafka, since the pages have no setting for a private key; a broker that needs one (AWS IoT Core) waits for one. `client_id:` is required rather than derived, since a broker closes the older of two connections with one id and a made-up one could be another deployment's or another app's. `version:` pins `MqttVersion.v5` or `v3_1_1`; without it 5, falling back to 3.1.1 on its 'unacceptable protocol version', since Mosquitto, EMQX and HiveMQ speak both and some devices' brokers only 3.1.1. **Receiving:** `topics:` maps MQTT filters (`+`, `#`) to events, each entry a queue's (`events:`, `type_at:`, `id_at:`), so the event is chosen per filter, one event and no `type_at:` the common case. `{name}` is a `+` level put into that field, like a route's path parameter; the topic's value beats a payload member of the same name, since brokers' access rules are about topics. Alternatives rejected: positional captures (`$1`), which a reviewer can't read; a `topic` field holding the whole topic for code to split, which puts parsing in every app. A JSON object is read from the root as a queue's body; a bare payload needs `payload_field:`, naming the field it is, with every other required field from the topic. One rule reads both a topic level and a bare payload: text as it is to a field the contract sends as text (Text, enum, `Wire.text`), JSON otherwise (`21.5`, `true`); so `ON` needs a package enum with `wire_name:`, and a device package's `wire:` encodings read bare numbers. Alternatives rejected: wrapping a bare payload in an implied one-field object chosen by the event's shape, which hides which field it fills; and trying JSON then text, under which `"21"` and `21` would read differently for a `Text` field. An empty payload, MQTT's deletion of a retained message, is acknowledged and nothing kept. Overlapping filters are `receiving.invalid`, so each message has one filter and brokers that send one copy per matching subscription can't make two events; most-specific-wins was the alternative, rejected because on 3.1.1 copies can't be told apart. **QoS:** `qos:` 0, 1 or 2, 1 by default: acknowledged after the event's transaction commits, so at least once while the session lasts; 2 adds two packets for nothing the dedupe doesn't already give. **Repeats with no id:** MQTT has no message id, so without `id_at:` Jadpo records each kept message's packet identifier with a digest of topic and payload until an unmarked message reuses the identifier; a DUP-marked message matching a record is dropped. A digest of the payload alone was rejected, since a device sending the same reading twice means two events. **Session:** clean start off, a session expiry of one hour (long enough for a deploy, not a key, to keep the knobs few; a longer outage recovers through retained state); subscriptions sent only when the broker has no session or the build's filters changed (kept in the events store), with MQTT 5's retain handling 'only if new' and on 3.1.1 the retain flag, so retained messages come once per subscription; `retained: false` asks for none; Receive Maximum 10; Maximum Packet Size 1 MiB, payloads over 64 KiB parked `too_large`; a store that can't take a message closes the connection unacknowledged so the broker resends. **Publishing:** `topics:` maps a topic with `{field}` levels, no wildcards, to events, each event under one topic; a value empty or holding `/`, `+` or `#` fails as `refused`. The payload is the event's contract JSON minus the topic's fields, or `payload_field:` alone, every field then in topic or payload; MQTT 5 user properties `id` and `type`. **A device's spelling** (chosen by Claude, 2026-12-24, since outside wire shapes live in packages): the app's own events keep Jadpo's spelling; a device needing another (upper-case `ON`) takes commands declared as public events of a device package, whose enums and fields carry `wire_name:` and `wire:`, and `publishing:` on a device connection (MQTT and the WebSocket driver) lists them as `Package.Event`, as `receiving:` does, the app's action emitting them; such an event gives a text `wire_name:`, sent as MQTT 5's `type` property and the WebSocket frame's `type`. Other publishing connections still take only the app's own public events, since what leaves there is the app's contract. Alternative rejected: `wire_name:` on the app's own enums, which would put an outside spelling into the app's contract. `qos:` 1 by default, ending at the broker's acknowledgement; `retain:` false by default, for state, never commands; `expires_after:` required as on WebSocket publishing, and sent as MQTT 5 Message Expiry for a message not retained, a retained one being state that stays. A publishing topic a receiving filter of the connection matches is `publishing.invalid`, as a queue received is never published to, instead of relying on MQTT 5's No Local. **One server** holds each connection's session by an advisory lock in the events store, as the WebSocket driver's socket; `$share` shared subscriptions on MQTT 5 were rejected for now, since a broker sends no retained messages to them and order across servers is lost, which home automation's volumes don't need. Keep-alive 30 s (or the broker's), reconnect after 90 s of silence, 1 s doubling to 60 s with full jitter; refusals and a session taken over by another client with the same id at the longest wait, logged `misconfigured`; `/health/ready` lists `connected` or `reconnecting` and never fails for it. Left out: MQTT over WebSockets, a will message, MQTT 5 enhanced authentication, and a `#` level captured into a field. How it runs (chosen by Claude, 2026-12-25): each filter is a queue of its own, its parked messages listed by connection and filter (`house zigbee2mqtt/{device}`); the lock, the holding worker and the sends every second are the WebSocket driver's. A kept message is acknowledged after its transaction commits; a repeat, a parked message, an empty payload and a retained one under `retained: false` are acknowledged as well. A packet's record is written in the event's own transaction: an unmarked message always takes the identifier over, and a DUP-marked one is kept only if its digest differs. A parked message holds the body built from its topic and payload, so a retry reads it as it would have been kept, or the payload as it came when it couldn't be read. The filters a session was subscribed with are kept one line each (`filter|qos|retained`), and subscribing again unsubscribes what was dropped. A message over 1 MiB on 3.1.1, which has no Maximum Packet Size, is read past without being kept, logged `mqtt.skipped`. A broker refusing an MQTT 5 publish as not authorized fails the delivery as `misconfigured`, one too large, or whose topic or payload format the broker refuses, as `refused`, and any other refusal, a quota exceeded among them, leaves it to be tried again. A package's event published is matched to its topic by type. `retained: true` and `retain: false`, the defaults already, are refused as written for nothing. Quoted keys, refused elsewhere in `app.jadpo`, are taken for the topics under an MQTT connection's `topics:` |

| A provider's `oauth:` (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | Three keys, `authorize:`, `token:` (both required) and `revoke:`, each an HTTPS address with a host, no credentials and no fragment, else `package.provider_invalid`; beside them the package names `credential: CredentialScheme.bearer`, the scheme a grant's access token is sent with (RFC 6750). An `authorize:` address may carry its own query, which is kept and the OAuth parameters added after it, so a provider's own needs, such as Google's `access_type=offline` for a refresh token, need no further key. Every operation of a package with `oauth:` gives `scope:`, one scope-token, else `package.operation_invalid` |
| A grant connection's `credential:` (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | `OAuthGrant { owner: client_id: client_secret: scopes: return_to: }`, each key once and each required (`connection.key_invalid`, `connection.key_missing`): `owner:` an entity kept in a PostgreSQL store, `client_id:` a `Text` setting, `client_secret:` a secret setting (a place the compiler owns, as a credential's parts are), `scopes:` at least one scope-token as RFC 6749 §3.3 writes one, `return_to:` a path on the app's own site; anything else `connection.value_invalid`. A package with `oauth:` takes only a grant, and a grant needs a package with `oauth:`. A grant connection needs `application { grants: { encryption_key: } }` (`connection.key_missing`, a `SigningKey` setting or `connection.value_invalid`) and the browser session's `origin:` (`semantic.auth_setting_required`), since the callback is `<origin>/connections/<name>/callback` |
| The grant routes' shapes (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | In the first API that takes browser sessions, as sign-in's are. The start and the disconnection need a signed-in user and take `{ "owner": "<id>" }` always, the owner named even when it is the caller, so one shape serves `User` and `Organisation` alike (`GrantOwner` in the API record); the start answers `{ "address": "<consent address>" }` (`GrantAddress`) and the disconnection `204`, whether there was a grant or not. A caller who may not update the owner, or an owner that isn't there, is `403 not_permitted` alike. The callback redirects to `return_to`, or to it with `?error=grant_declined` when the provider says `access_denied` and `?error=grant_failed` for anything else, with `Referrer-Policy: no-referrer`, since its address holds the code; a consent that came back to another browser, and the completion of a start made with an API token, are below ("A grant completes only for the caller who started it") |
| How the client authenticates (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | HTTP Basic at the token and revocation addresses, its id and secret each form-encoded first, which RFC 6749 §2.3.1 says every provider must take; the secret is never in a form, an address or a log. The token answer must be `200` with a bearer `access_token` of printable characters; `refresh_token`, `expires_in` and `scope` are read when given, the scopes asked for kept when it gives none (RFC 6749 §5.1). A provider that takes its client only in the form waits for a package fact of its own |
| Where a connection under way is kept (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | `jadpo_grant_starts`, beside the owner's records, for ten minutes: the `state`, 32 random bytes, kept only as its BLAKE3 digest and taken once by it and its connection, so a state from one connection never completes another's (RFC 9700 §4.4.2.2); the owner; the caller and the session or API token they came with, which must still be going when the person comes back (a caller with neither, an external token, is bound by the caller alone, "A grant completes only for the caller who started it" below); and the PKCE verifier, 32 random bytes as Base64url, sealed with the grants' key and bound to its connection and state's digest, so a key rotated between start and callback still opens it |
| How tokens are sealed (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | With a key derived from the `grants: { encryption_key: }` setting and its `_PREVIOUS` under its own label, as the field key is, each token bound to its connection, owner and column, so one copied to another row or column opens for no one. Connecting again keeps the owner's grant row and replaces its tokens, keeping the refresh token when the provider gives none, as Google does after the first consent |
| Revocation (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | A disconnection, and an erasure in its own statement, move the grant to `jadpo_grant_revocations` with its deletion, still sealed, when the package gives `revoke:`; without it the grant is only deleted. The disconnection sends it at once; the tick sends any the provider hasn't taken, a claim held five minutes so two instances don't both send it. It sends the refresh token where there is one, else the access token, with `token_type_hint` (RFC 7009 §2.1); `200` and a `400 unsupported_token_type` delete the row, anything else waits two minutes, doubling up to six hours, and after twenty attempts the row and its tokens are deleted and `grant.revocation_given_up` logged with the connection alone |
| The two mistakes at a call (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | `connection.scope_not_requested` (a person's to decide, since a new scope asks every owner for more) for an operation whose `scope:` the connection's `scopes:` doesn't list, reported alone; then `connection.on_behalf_of_missing` for a call that names no owner. |
| Grants in the reports (decided by Richard, who accepted Claude's recommendation, 2026-12-02; built in chunk K12) | The network record lists a grant connection's token and revocation origins beside its API's hosts, since the app reaches them; the consent address is the browser's. The personal-data report lists each grant connection with its package, owner, store, scopes and what erasing the owner does, as `oauth_grants` in its twin, and the approval review compares them as `grants <connection>` |
| Naming the owner (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | `on_behalf_of:` is an argument of the call beside its input, an `id` of the connection's owner entity (`Team.id`, a field declared as one, or a caller's `id` when the owner is its entity), checked as that type; it is the owner the call's grant is read by, whoever runs the action. A package's action called through a grant connection takes it too, and its own operations use that grant. Rejected: the owner taken from the caller, which a schedule and a subscriber don't have |
| `grant_missing` and `grant_revoked` (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | Conditions of the call, mapped by its `attempt` as `timed_out:` is, to an app failure of whatever kind the app chooses, since what a missing grant means to a client is the app's to say (the examples use a `conflict`); a call that maps neither faults naming the call when one comes, as a package failure no arm maps does. Rejected: requiring both mapped, which the pages don't say and which every call through a grant would then repeat |
| Renewing a grant's token (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | Renewed before the call when it expires within a minute, and once when the provider refuses the call with `401` (RFC 6750 §3.1), the call then sent again, which is safe because a refused call did nothing. The renewal (RFC 6749 §6) sends `grant_type=refresh_token` and the refresh token, no `scope`, the client authenticating with HTTP Basic as at the callback. It holds the grant's row with `FOR UPDATE` in a transaction of its own while the token address answers, so racing calls renew once: a call that waited and finds the token changed, or fresh again, uses it. The new tokens replace the old in that transaction, sealed as the callback seals them; a refresh token the answer rotates is kept, one it leaves out keeps the old, and `scope` when given replaces the scopes. A token address that answers anything but `200` or a `400`/`401` naming the error is `unavailable`, the stored token still sent while it hasn't expired; `invalid_client` or `unauthorized_client` is `misconfigured`. A `403` stays `misconfigured`, since it says nothing about the grant |
| Ending a grant that can act no longer (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | A refresh token refused as `invalid_grant` (RFC 6749 §5.2), an access token expired with no refresh token, and a call refused again with `401` once its token is new end the grant: it is deleted, moved to `jadpo_grant_revocations` where the package gives `revoke:` so the tick revokes it, and `GrantRevoked` published, in one transaction, by the one call whose statement deleted the row; that call fails `grant_revoked` and later ones `grant_missing`. `grant.revoked` is logged with the connection alone. A test's scripted `grant_revoked` takes the same path. Rejected: keeping a dead grant, whose every later call would renew it in vain and publish the event again |
| `GrantRevoked` (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | A built-in event, `jadpo.GrantRevoked`, with `connection: Text`, the connection's name, and `owner_id: Uuid`, the owner's `id`, never a token; kept in the outbox of the store the grant was in. A subscriber of it in an app with no grant connection is `subscriber.event_invalid`, and code never emits it (`event.emit_invalid`), as with the sign-in events |
| The disconnection's operation (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | `<connection>.disconnect(on_behalf_of: id)` in an action, giving `Unit` whether or not there was a grant: the grant deleted in the action's transaction, and moved to `jadpo_grant_revocations` where the package gives `revoke:`, so the tick revokes it once the action commits, as an erasure's are. It checks no `update` grant, since whoever may run the action may call through its connection ("Calling providers" above). `disconnect` is the connection's own name, ahead of a package action of that name. Rejected: `owner:` as the argument, which would name the owner differently from every other call through the connection |
| A test's fake grants (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | `grants: { <connection>: [<fixture>, ...] }` names fixtures, as area 13 says: each of the test's own calls of one gives the record it returns, a caller whose entity is the owner, or an `id` of it, a fake grant, sealed with the test's grants key, whose token never expires and has nothing to renew it, so the call's fake answers. A name that isn't a fixture giving the owner is `semantic.fake_invalid`. `fakes:` may answer a call through a grant `grant_revoked` |
| `jadpo dev grants add` (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | `jadpo dev grants add <connection> --owner <id>` keeps a fake grant in the database a running `jadpo dev` serves (`build/dev/stores.json`, or `--url`), sealed with the grants' key as the environment over `.env.local` gives it, so `jadpo dev` opens it; it replaces any grant the owner had. Its screen is a status line with `owner`, `scopes` and `calls` rows, a `grant added` footer and the hint `jadpo calls`; every mistake is `cli.dev_arguments`. It checks no record exists, since a grant for no record does nothing in development |
| Walking a list through a grant (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12b) | `batches.each` whose `from:` calls through a grant is `toolchain.not_built_yet`: a run asks for later pages after the action and keeps no owner yet (chunk K12d) |
| A credential sent in the request body (decided by Richard, 2026-12-03; built in chunk C5b) | `CredentialScheme.form_field`, with `credential_field:` in `provider.jadpo` naming the field, sends a connection's secret as a field of a form-encoded request body, because Cloudflare Turnstile, hCaptcha and Google reCAPTCHA take their secret there and no other scheme can. The secret is never logged, traced or recorded, as with every other scheme. |
| A credential in the body, as built (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C5b) | `credential_field:` is required with `CredentialScheme.form_field` and given with nothing else: 1 to 64 letters, digits, `_`, `-` and `.`, so it is one field to every form reader and never brackets read as an object's member. The scheme needs `protocol: Protocol.form_http`, since the field goes in a form-encoded body; every operation of such a package sends a body, so a `GET` or `DELETE` is `package.operation_invalid`, as the credential would otherwise go in the address, which is logged; and no operation's input has a field of that spelling (`package.operation_invalid`), which would send two values under one name. The field goes last in the body that goes out. What shows of the request, the call log's body, a recording, a step's fingerprint and a trace, is the body without it, as no header credential shows, and an operation with no input sends the field alone |
| A service reaching the hosts it is granted (decided by Richard, 2026-12-03; built in chunk K11c) | An egress gateway image Jadpo builds and pins in each release, as it does the verifier's, sits on the app's network and on one with a way out. It answers DNS for the granted names only and passes their TCP 80 and 443 through by name, so a service reaches the hosts its connection's `outbound:` grants and nothing else, with no proxy setting. |
| The gateway as two containers (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | The gateway, `<network>--gateway`, is on the app's network, holding each granted name there as an alias, and on `<network>--egress`, a plain bridge; its way out, `<network>--way-out`, is on `<network>--egress` alone and is the only container that connects beyond the machine, taking connections from the gateway only, each led by `<host>:<port>`. Checked on Docker Desktop 24: a container holding a name as its alias gets its own address when it looks the name up, so a single gateway couldn't find the hosts it holds; and a container on two bridges takes its default route from the network whose name sorts first, which the split also makes irrelevant. Rejected: one container, for those reasons; a proxy setting, which Gotenberg's Chromium doesn't read |
| Which service may reach which host (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | The gateway takes `<container>=<host>[,<host>...]` for each service granted hosts and, for each connection, looks those containers up by name on the app's network, as the engine's DNS answers, so a connection is passed on only from the address of a service granted the host it names; looked up afresh each time, so an address a restarted service gave up isn't trusted. Its DNS, like the aliases, answers every granted name for any service, since the engine's DNS can't answer per service: another service learns only that the name leads to the gateway, which refuses it. Rejected: a gateway per service, whose aliases would clash when two services are granted one host |
| Where the gateway connects (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | Only to a granted host's public addresses: never loopback, private, shared, link-local (a cloud's metadata), documentation, benchmarking, multicast or reserved ranges, IPv4 or IPv6, since a grant is to an outside host and a name's owner could otherwise point it back inside. Only ports 80 and 443, by the TLS ClientHello's server name or the request's one `Host`; a connection naming no host, another port or an address is closed. A host's name in `asks:` and `outbound:` may no longer end in a label of digits alone, so an address can't pass for one |
| The gateway's image (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | `crates/jadpo-gateway`, std-only, compiled by `rustc` in the official Rust Alpine image pinned by its digest into a static binary on an empty base (`deploy/gateway/Dockerfile`), with no shell. `gateway-image.yml` builds it for amd64 and arm64 on each release, as the verifier's is, tests it with a service granted one host, and pushes `ghcr.io/jadpo-dev/gateway:<version>` while the repository variable `JADPO_GATEWAY_PUBLISH` is `on`. Jadpo names it by its own version, since the release's binary is built before its image; `JADPO_GATEWAY_IMAGE` in the environment names another. Both containers run as an unprivileged user with every capability dropped, a read-only disk, no new privileges and `net.ipv4.ip_forward` off; the gateway alone gets `net.ipv4.ip_unprivileged_port_start` 0 for ports 53, 80 and 443 |
| No raw sockets in a service (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | A service's container is created with `NET_RAW` dropped, a fourth setting beside the three Jadpo always applied, in `jadpo dev`, a deployable and the Compose file. The gateway tells services apart by their addresses on the app's network, and Docker's default capabilities let a container send raw packets, so a service could fake another's address and borrow its grants; without `NET_RAW` it can't. The services Jadpo runs (Gotenberg, ClamAV) open no raw sockets. Rejected: leaving Docker's default, which left the grants only as strong as the least trustworthy image an app runs |
| A service's DNS, and a gateway that stops (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K11c) | A service granted hosts is started after the gateway with the gateway's address as its DNS, which the engine's DNS asks for every name it doesn't know, so no other name is looked up beyond the machine. A gateway started again at another address doesn't restart the services: their granted names still lead to it through the aliases, and only other names, which fail anyway, go unanswered rather than refused. A gateway that can't start leaves its services running, reaching nothing beyond the machine, said by `jadpo dev`'s alert and the deployable's `gateway.failed`, and is tried again as a service is. The Compose file runs the gateway and its way out as the deployable does, but can't give a service the gateway's address, which the engine chooses |
| An answer read whole as `Bytes` (decided by Richard, 2026-12-03; built in chunk C6c) | An operation whose `output:` is `Bytes` reads its answer's whole body, recorded and faked as Base64, so a provider that answers with a file itself, as Gotenberg answers with a PDF, can fill a capability; `pdf: response` reads it. |
| Which operations read their answer whole (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | One whose `output:` is `Bytes` or a type built on it, never `Bytes?`, since a body is always there, if empty. It gives no `output_at:`, `failed_when:`, `wire_output:` or `decode:`, each `package.operation_invalid`, since there is no JSON to look into; a provider that answers JSON holding bytes gives an object type with a `Bytes` field. Its request asks `Accept: */*`, since the answer may be any type. A refusal is read as any refusal is, so a text refusal with no code, as Gotenberg's `400` is, is a fault, and a `503` the runtime's `unavailable` |
| How big an answer read whole may be (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | 10 MB, the most of any answer the hosts read and the limit `store.read` reads a file whole to, so a PDF read whole can be kept with `put` and read back. A longer one is a fault naming the operation (`` `pdfs.chromium.convert_html` answered more than the 10 MB an answer read whole may hold, so it wasn't read ``), never sent again, since it would only be as long again. An answer read as JSON past the limit stays one that may have acted, as before |
| An answer read whole in a recording (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | Kept as sent, the JSON text of its Base64, not a `{Bytes}` placeholder, since no generated value stands in for a file's bytes, as the whole answer of an operation with `wire_output:` is kept as sent; so `jadpo dev`'s fake answers from a real file |
| `document.html` given to a `Bytes` field (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | Its UTF-8, as `provide publishing` gives `event.message` to a `Bytes` field; a body of parts sends it as a file, so Gotenberg's `index_html` field, spelt `index.html`, carries the HTML as the file Gotenberg looks for. Any other type is `package.provider_invalid` |
| Gotenberg's package (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | `Gotenberg.v9`, Gotenberg's current major (its `/forms/chromium/convert/html` route, a body of parts, answering `application/pdf`), checked against its API documentation of 2026-12-03 rather than the `v8` the page's sketch named. It runs the official `gotenberg/gotenberg:9.12.0-chromium` image pinned by its index digest, the Chromium-only image being all HTML needs; it asks for no host, since the HTML it prints is sent whole; `max_concurrent: 6`, the conversions Gotenberg's Chromium shares; one `paper: Text` setting sent as `paperSize` (`A4`, `Letter`); `printBackground: true`; and `failures: []`, Gotenberg's refusals being plain text. It is held as a test fixture, `crates/jadpo-cli/tests/fixtures/packages/gotenberg`, as Resend's is |
| The documents suite for an answer read whole (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk C6c) | Against the local fake, *render* answers with a PDF as Gotenberg sends one, `application/pdf`, once the recording is found, and finds the HTML in the fake's copy of the body of parts, which the call log doesn't show; `--live` against a provider, which can't show it either, takes the PDF it answered as the proof |
| Whether an owner is connected (decided by Richard, 2026-12-03; built in chunk K12c) | A grant connection generates a read of one owner's grant, giving its scopes and when it connected and never its tokens, under the owner's grants, so an app can show "Connected". |
| A grant follows its owner's record (decided by Richard, 2026-12-03; built in chunk K12c) | Deleting an owner's record deletes its grants and queues their revocation at the provider, as a disconnection does, not only an erasure, so no sealed tokens outlive the record they belong to. |
| The status read's shape (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12c) | `GET /connections/<name>/status?owner=<id>`, generated beside the start, the callback and the disconnection in the same API, for a signed-in caller, taking `GrantOwner` from the query string as a `GET` does; the API record shows it as `generated grant status`. It answers `200` with `GrantStatus { connected: Bool, scopes: List<Text>, connected_at: Instant? }`, `connected_at` the owner's latest consent, which the scopes come from; an owner with no grant is `connected: false`, no scopes and `connected_at: null`, not a 404, so not being connected is an ordinary answer. It needs the owner's `read` grant: a caller who may not read the owner, and an owner that isn't there, are `403 not_permitted` alike, as the start's and the disconnection's `update` are. Nothing in it is read from a token column. Rejected for now: an operation `<connection>.status(on_behalf_of:)` in code, which would take a second name ahead of a package's operations, as `disconnect` does, and, like the disconnection's operation, check no grant; it comes when an app needs the status inside its own query |
| Which deletions a grant follows (decided by Richard, who accepted Claude's recommendation, 2026-12-03; built in chunk K12c) | Any deletion of the owner's row, in the deleting statement itself: a `delete` in an action, a retention's or a lifecycle `purge:`'s removal, and every record a cascade reaches from one of those, however deep, each grant deleted and, where the package gives `revoke:`, moved to `jadpo_grant_revocations` for the tick, as the disconnection's operation does. A lifecycle's `delete` transition keeps the record and so its grants, as it keeps sign-in state. Rejected: a sweep for grants whose owner is gone, which would leave sealed tokens in place until it ran |
| A grant completes only for the caller who started it (decided by Richard, 2026-12-24) | A consent completes only for the caller who started it. A start made in a browser sets a binding cookie, and the callback completes it only when that cookie comes back and the session that started it is still signed in. A start made with an API token, or any other credential, stores nothing at the callback: the callback redirects with a one-time completion code, and the starter completes the grant by posting that code with the same credential. Context: a security audit found the callback matched a consent to its start by the `state` alone, checking only that the starter's session was still live, so a person could start a connection for their own record, send the consent address to someone else, and have that person's refresh token kept under their own record. The page had also said both that the callback needs no cookie and that it completes for the caller who started it, which contradicted each other |
| How a grant is bound to its caller (the option most consistent with the pages, 2026-12-24) | The binding cookie is `__Host-<cookie>_grant`, after the browser session's `cookie:`, as `<cookie>_provider` binds a sign-in through a provider: `HttpOnly`, `Secure`, `SameSite=Lax` so it comes back with the provider's top-level redirect, `Path=/`, ten minutes, 32 random bytes kept as their BLAKE3 digest in `jadpo_grant_starts.binding`. A browser holding one keeps it, so two connections started there at once both complete; the callback leaves it to expire. A start counts as a browser's when it came with the browser session's cookie. A consent that comes back without the cookie is `?error=grant_other_browser`, as a magic link opened elsewhere is `sign_in_link_other_browser`. Any other start's callback seals the provider's code and the PKCE verifier into `jadpo_grant_completions` under a completion code of 32 random bytes, kept as its digest, for five minutes, and redirects to `return_to?completion=<code>`; nothing is exchanged until the completion, so no token is ever issued for a consent nobody completes. `POST /connections/<name>/complete` takes `{ "completion": "<code>" }` (`GrantCompletion` in the API record), takes the row once, whatever comes of it, and completes it only for the caller's key and the same session or API token the start kept (both `None` for an external token, whose caller's key alone binds it), answering `204`; every refusal, including a provider that refused the code, is `403 grant_failed`, one answer so a caller learns nothing of a connection that isn't theirs. Rejected: exchanging at the callback and holding the tokens until the completion, which would keep tokens nobody may yet use and leave unrevoked ones behind every consent never completed; and a cookie per connection, which still strands an earlier start of the same connection |

## Moved from the area page

When [External services](../11-integrations.md) was rewritten to the
[writing guide](../../writing.md), its references to the questions above,
its comparisons with other tools and the details of how some rules are
kept moved here. Nothing in this list changed a rule.

- **No feature packages**: where agents keep getting a feature wrong, the
  fix is a worked reference in `examples/`, not a package.
- **Provider types stay out of stored data and route contracts** (question
  1), because the next version of the API is a new package.
- **The golden rule is kept by process.** Every future package feature is
  designed with how the app writes it, and a proposal that only works
  inside a package is rejected. The gate checks it: each package example on
  the area page also compiles placed as the app's own integration in
  `shared/providers/`.
- **No `emails/` folder in a package** is consistent with the golden rule,
  which runs one way: a package doing less than the app is allowed.
- **The declaration is called `provider`**, matching provider packages and
  `shared/providers/`.
- **Names through the package**, `AcmeCouriers.Booking`, are question 16.
- **A vendor with storage and an API** is a driver connection plus a
  package, so there is no hybrid case.
- **No dependencies removes** version resolution, clashes between
  packages, "required by" tracking and clean-up on removal. It is also the
  reversible choice: requirements can be added later without breaking
  anything published, if real packages keep copying something substantial
  that doesn't belong in the standard library.
- **The surface's screens** (`jadpo package show`) follow the CLI design
  language and are designed before they are built.
- **The surface decides the version** as Elm's package manager does: a
  breaking change needs a new major version.
- **Private packages from git, with no private registry**: packages are
  committed into apps, so a registry's caching adds nothing; Go is the
  precedent. The lock's source field leaves room for a private registry
  later.
- **Descriptions alone are not the publishing bar**, because the compiler
  can't judge whether one says anything; examples are, because they must
  run.
- **Examples in descriptions run as tests** (question 27), and **the
  changelog's list is written from the surface diff** (question 28).
- **Where `jadpo package add` looks** follows a fixed order and records the
  step it used (question 13).
- **The registry is Jadpo's own**, in line with Identity's rule that the
  language owns a feature where it reasonably can. The hosted registry is
  question 15.
- **Operation provenance** (`source:`) is question 14.
- **Connections are infrastructure, declared once** in `connections:`
  (question 20), and name the domains that may call them (question 18).
  HTTPS only, redirects and proxies refused, is question 9; code never
  reading the credential is question 10; the default timeout and retries
  are question 8; two versions side by side is question 3; a connection's
  name sharing the domains' namespace is question 17.
- **Calling.** Types coming from the package, the app writing none, is
  question 1; a package input taking any of the app's object types is a
  general addition Values and types designs. Mapping failures at the call
  is question 5, idempotency keys question 6, retries question 8, and the
  order of calls and writes question 7.
- **Package subscribers are tested against live PostgreSQL** in
  `crates/jadpo-cli/tests/package_subscribers.rs`: a signed `invoice.paid`
  reaches the package's subscriber once and the renewal it emits reaches
  the app's subscriber through the outbox.
- **Full package permissions wait**: a package that owns tables or runs
  its own schedules waits until a real app needs package-owned data;
  adding grants later breaks nothing.
- **Package polls are tested against live PostgreSQL** in
  `crates/jadpo-cli/tests/package_polls.rs`, `max_concurrent: 1` included.
- **Services and published ports**: whether a network that blocks
  outbound traffic can publish a port to the machine is checked when
  services are built. Services come in stages, each useful alone.
- **Several changing calls.** The warning holding for single calls is
  question 26, and the deadline sum checking a single call is question 8.
  The 8-step limit is confirmed by measurement, like Jobs and events'
  other limits.
- **No webhook route is written by hand** (question 11): a connection's
  webhook secret generates `POST /webhooks/<connection>`, and the package
  declares the events and how they are signed.
- **The built-in signature schemes** (Stripe, Standard Webhooks, HMAC-SHA256
  with a named header, basic authentication, Twilio's HMAC-SHA1 and AWS SNS
  certificates) are question 25's.
- **Where receiving is proved.** `crates/jadpo-cli/tests/webhooks.rs` shows
  a webhook event reaching an app's subscriber, and
  `crates/jadpo-cli/tests/webhook_replies.rs` a reply and its repeat, both
  against live PostgreSQL. `crates/jadpo-cli/tests/receiving.rs` runs the
  SQS package, which has its own repository, `jadpo-dev/package-amazon-sqs`,
  against a local fake of SQS's JSON API that checks each signature.
- **One `connections:` block**, where each connection's use says which
  capability it serves, is question 20's decision.
- **`provides/<capability>.jadpo`**, a data-only mapping of each standard
  operation onto one of the package's, is question 21's.
- **One fake per capability**, whatever the provider (`email.sent`,
  `published`), is question 22's.
- **Nothing leaves the machine in `jadpo dev`**: published events to a log,
  search to PostgreSQL, the cache in memory (question 23).
- **Each driver and package says which targets it runs on**, and
  `jadpo check` refuses a deployable that uses one elsewhere (question 24).
- **Every written operation that isn't confirmed** must have a case in the
  contract run (question 12).
- **A package's examples** in its `///` descriptions, run as tests in the
  scratch app, are question 27's; its `CHANGELOG.md` is question 28's.
- **`domains:` is always required** on a connection to a package
  (question 18).
- **A connection named like a domain or library** is
  `semantic.duplicate_declaration` (question 17).
- **How a version is worked out** compares a package's surface with its
  newest release's entry by entry, as Elm's `bump` does.
- **Marking a fix** is a line in the new version's section of `CHANGELOG.md`,
  ``Fix `uk.parse`: why``, rather than a `decline` in the source: it belongs
  to one release and says why, which is the only thing the author writes
  there, while a `decline` would stay in the code after the release it
  answered.
- **A previous example or test that no longer compiles has failed.** Only
  counting those that run would let a release hide a change by removing a
  helper an old test leans on. The cost is one `Fix` line for a harmless
  removal.
- **A new host is a new minor version.** The pages let a release add a host
  without being a new major ("Routine releases may release themselves"), and
  an app's calls keep working; it is reviewed as a `NetworkChange` in the app.
  Moving or dropping a host still breaks.
- **`kind` and `detail` on a change record's entry.** The page's entries name
  a declaration and what happened to it. `detail` holds the rest, the failure,
  the host or the old and new facts, which `CHANGELOG.md` and `jadpo package
  update --plan` both need. A package's or provider's own entry changing, such
  as a raised `jadpo`, is `retyped`, written "changed package" in the list,
  rather than an eighth kind of change.
- **Why the importer writes `wire_name:` per field** rather than a
  provider-wide naming setting: most APIs other than Stripe's are
  camelCase, and a provider-wide setting would hide the exceptions.
- **A package action calls no other action.** The pages let a package
  action call its operations and its pure functions, and keeping it to one
  body keeps each way through it one sequence of steps. This can be
  loosened later without breaking a package.
- **How the runtime is built for provider calls.** The package driver is
  `jadpo_drivers::package::JsonHttp`, over the `Fetch` its host gives:
  natively `jadpo_host_native::fetch::NativeFetch`, hyper's HTTP/1.1
  client on the worker's thread, with rustls checking certificates. The
  executor runs a package's decoders at the call's site through
  `provider::Functions`; the driver tells a timeout apart with
  `Answer::TimedOut`; the test host's fake is
  `jadpo_runtime::fakes::ProviderFake`.
- **How the Cloudflare Queues driver is built.** The Workers host hands
  each batch to the runtime's seam, `receiving::consume`; the Wrangler
  consumers are written by `jadpo_std::receiving::wrangler_queues`, and
  Wrangler's `deploy --dry-run`, pinned in `tools/fixtures/workers/`,
  accepts them without a warning. A queue the app publishes to (chunk J5)
  is `ConnectionDriver::CloudflareQueueProducer` in the connections table,
  its producer written by `jadpo_std::publishing::wrangler_producers`, and
  `jadpo_drivers::cloudflare_queues::Producer` sends through the
  `QueueSend` the Workers host gives over the Worker's `env`.
- **How the Kafka driver is built.** `jadpo_drivers::kafka`: `wire`
  writes and reads each request and record batch, `codec` each batch
  codec, `sasl` PLAIN and SCRAM, and `Kafka` is both `publishing`'s
  driver and the `receiving::Consumer` a native host gives the tick
  (`Host::consumer`). `kafka::testing` holds the double, which
  `crates/jadpo-host-native/tests/kafka.rs` reaches on a port alongside
  a real broker when the run names one.
- **Lazy loading** of an installed package's resources is
  docs/compiler-runtime.md §2.3; how a process wakes the calls waiting for
  a `max_concurrent:` slot is §2.6, "Six connections an invocation".
- **Cross-references the area page dropped.** A queue message whose event
  the store refuses as a statement is parked `unreadable`; the page used
  to point at area 12's "Queue messages the store refuses", which is no
  longer a heading there. `Wire.day_month_year` is the encoding areas 12
  and 19 name for file rows, here built for providers.
- **"Errors still to build"** is now the "Mistakes not reported yet"
  section of the area page's "What is built", and its topic ID,
  `errors-still-to-build`, an old ID of `external-services-built`.

## The verifier

Decided while building it (chunk R6), on recommendations Richard authorised:

- **A verification is started and asked after,** since a connection's call
  has seconds and a run has minutes.
- **The tag is resolved by the verifier** (`POST /v1/resolve`): the registry
  is a Worker and can't run git, and "a tag that moves" needs asking again.
- **The answer carries the archive.** The registry can't fetch the commit, and
  it has to come to hold what it serves.
- **7 MB of archive and 10,000 files** is the size limit. The registry is a
  Jadpo application and receives the archive in base64 in a provider's answer,
  capped at 10 MiB (`MOST_ANSWER`): tested, 7,000,000 bytes was stored and
  served, and 7,900,000 answered 503 and was never stored, so a release past it
  would pass verification and never go live. Raising it later, with S3 or a
  larger cap, breaks nobody.
- **The source and the diff come on their own requests,** since the registry
  writes a package's account from them and neither fits beside the archive.
  Base64 and tar aren't things a Jadpo application can read.
- **A repository's own files are left out, not refused.** Read literally,
  "only Jadpo source and text files" would refuse every repository with a
  `.gitignore` or a `LICENSE`. Leaving them out keeps the guarantee, since no
  one receives them and they aren't in the digest.
- **Two runs rather than one.** A single process running the package's code
  could write any report it liked, were the interpreter ever got out of. A
  report from a process that ran none of it costs a second compile.
- **The previous release comes from the registry by digest,** not from its
  repository: the digest proves it, and a repository can change.
- **HTTPS ends at Fly's edge,** rather than the process holding a certificate.
- **Bubblewrap rather than our own namespace code,** since the workspace
  forbids `unsafe` and it is far better reviewed.
- **No seccomp filter yet.** Worth adding if a package's code is ever found to
  have left the interpreter: the namespaces and Fly's per-app machine are what
  hold today.
