# Jadpo compiler and runtime architecture

How the compiler and runtime are built: the decisions, the reasons that
stop the obvious alternative being proposed again, and the invariants the
gate holds. What the language means is in [the area
pages](language/README.md); where they disagree, the area page wins.

## 1. Architecture follows the semantic model

The pipeline is conceptually:

```text
source
  -> parser
  -> syntax tree
  -> semantic model
  -> type and boundary validation
  -> policy checker
  -> effect/audit graph
  -> generated artifacts
  -> executable target
```

The valuable component is the semantic model and its checks. The parser and
target are replaceable implementation choices.

### 1.1 Graph-centred compiler

Parse, resolve and type-check into one typed graph of declarations, edges
and per-callable control flow, each node with a stable identity; code
generation, reports, the language service, source maps and path numbering
all read it. What the review shows is what runs, by construction, and each
new feature is written once.

*Rejected:* the graph as a by-product beside a generator that reads the
syntax tree (the first compiler, tag `archive/compiler-v0`), because the
graph can disagree with what runs and every graph feature is written twice;
and the graph as the source (Unison's content-addressed code), because
models, git and reviewers work in text.

How it is built, so it stays honest:

1. Feature by feature from the area specifications; each area's examples
   and errors (`tools/docs/language_docs.py`) are its feature tests. The golden
   todo is the final integration check, not the target being steered
   towards.
2. A verifier check fails when compiler source contains identifiers from
   the example applications, catching special cases mechanically.
3. The graph is the spine: parse, resolve and type-check into the graph
   with stable identities; everything else reads the graph.

**Features the graph is designed for,** including those not built yet:

| Feature | Needs from the graph | Where |
|---|---|---|
| `.jadpo` source maps and mapped stacks | Source range per node, generated line per node | Area 17, "`.jadpo` locations" |
| Incidents across builds | Stable identity for actions, queries, routes | Area 17, "Production incidents" |
| Spans named by declaration | Node per route, action, query, integration call, delivery | Area 16, "Tracing and metrics" |
| Path IDs | Control flow inside callables; stable branch identity; loop and recursion rule | Area 16, "Path IDs" |
| Threshold-driven telemetry and generated monitoring rules | Thresholds attached to nodes and paths; build manifest | Area 16, "Detail by threshold", "Thresholds in source" and "Loosening thresholds" |
| `jadpo why` | Policy, lifecycle, concealment and cache decisions as nodes with sources | Area 17, "`jadpo why`" |
| Path coverage, production in review, query cost per path | Path enumeration; queries per path | Area 17, "Coverage by path", "Production in review" and "Query cost of a change" |
| Production replay | Every effect boundary (clock, random, integration, store read) as a node | Area 17, "Production replay" |
| Exact review paths | Branch-level reachability instead of may-call | Area 17, "Review report and view" |
| Application graph and console | The graph itself as versioned JSON | Area 17, "The developer console and the application graph" |
| More than one target (native, Wasm) | A target-independent graph | §1.2 |

| From | Needs in the graph |
|---|---|
| Area 9 policy | Grants per effect and field, the kinds of "who", a grant's `when:` and another record's grant, tenancy reach, OAuth scopes; compiled into each query's conditions |
| Area 5 data | Lifecycle conditions, cache entries and which writes invalidate them, stores per entity, system-table placement by the stores actions write |
| Area 15 personal data | Marks, the person tree through references, erasure outcomes per reference and field, retention, unreachable-data errors |
| Area 12 events | Emit, subscriber and schedule edges, trace propagation, `Access.system` |
| Area 11 packages | Provider packages and capability mappings as lazily loaded subgraphs, cached per package digest; connections; hosts for the network report |
| Area 14 deployables | Reachability per deployable and its target; drivers checked against targets |
| Area 16 services | Flag reads as branch points (tests must cover each value), email templates and translation keys as typed nodes, rate limits, thresholds |
| Area 18 records | Stable identity (born name plus renames), canonical JSON, graph diff as a first-class operation |

**Properties the graph has.**

- **Stable identity** from the born name and the rename registry (area 18),
  so incidents, coverage, acceptances and stored deliveries survive renames.
- **Deterministic, canonical serialisation,** because incidents rebuild a
  deployed build's manifest from its commit (area 18).
- **Incremental, query-based checking** (rust-analyzer's model) for the
  editor, `--watch` and `--affected`.
- **Lazy subgraphs** for packages, so a large provider costs only what is
  called (area 11).
- **Diff** as one operation feeding the approval report, acceptances,
  package upgrade plans, `check`'s gate and the review view.
- **Per-callable control flow** for path IDs, path coverage and exact review
  paths; a concrete syntax tree kept beside it for the formatter.

**What else it enables during development:**

- **Context for agents.** The exact declarations a task touches, from the
  graph rather than a text search: smaller prompts and fewer wrong edits.
- **Test selection.** Run only the tests whose paths reach changed nodes.
- **Incremental checking.** Recheck only affected nodes, for a faster
  editor and agent loop.
- **Compiler-performed refactors.** Rename, move and split as graph
  operations that are correct by construction.
- **Merging parallel agents' work** by declaration identity rather than
  lines; disjoint subgraphs cannot conflict.
- **Exact review paths.** With control flow, the approval report can name
  the branch that reaches a field instead of "may-call".

### 1.2 Two executors over one graph

Development needs a watch-mode rerun in under a second, and compiling
generated Rust can't meet it (an 816-line generated fixture took a median
8.61 s to recompile with cached dependencies). So one graph has two
executors:

- **Interpreted** inside `jadpo` for `dev`, `test`, `call`, `test new
  --from` and replay: the graph runs directly, so a save is rechecked and
  rerun in milliseconds, and the timeline, `why` and traces come from the
  interpreter's own record of what it did.
- **Compiled** for deployables: graph to Rust, then native or `wasm32`
  through rustc. Targets are native Rust for long-running servers and
  WebAssembly for hosts such as Cloudflare Workers; every language feature
  works on both. Where a host supplies a mechanism (scheduling, for
  example), Jadpo offers its own by default and the host's as an option.
- **One shared runtime crate** both use, so only callable bodies differ:
  HTTP, sessions and OAuth, policy evaluation, store drivers, the outbox,
  scheduler and leases, idempotency, rate limits, telemetry, frame mapping,
  email rendering, flags and the privacy flows.
- **Divergence is the risk,** and the guard is mechanical: CI runs every
  test in both modes and fails on any difference. *Rejected:* a debug-mode
  Cranelift backend, still seconds per change.

## 2. Architecture

Each subsection gives the decision, the reason and the main alternative
rejected. Where an area page's body and the Decisions table of its design
notes differ, the table wins: `connections:` replaces area 5's `stores:` (area 11), email
types and templates live in `emails/` (area 16), and tests use an
in-memory cache (area 13).

### 2.1 Workspace and crates

One Cargo workspace at the repository root (`Cargo.toml`, `crates/`), where
`tools/verify.py` already runs `cargo test --workspace`. Edition 2024, with
an exact stable toolchain pinned in `rust-toolchain.toml` (salsa 0.28 needs
Rust 1.88 or later).

| Crate | Responsibility | wasm32 |
|---|---|---|
| `jadpo-std` | Shared leaf: built-in types, exact numbers, value rules and their validators, the standard types' data entries and storage codec, the standard library's enums Rust interprets, the typed operation table; the plans both executors run, as plain data (type and failure plans, constants, read, write and purge plans, the route, settings, JSON, translation and prompt tables), and the runtime's plan as one value with its canonical byte encoding | yes |
| `jadpo-std-data` | The committed data tables `jadpo-std` reads and re-exports, each generated once from its source: time zones and locales, countries, subdivisions, languages and scripts, phone numbering plans, address formats, postal codes, emoji and person-name formats, and Matter 1.6's clusters and device types; a crate of its own so editing `jadpo-std` doesn't compile them again | yes |
| `jadpo-std-derive` | The derives that write how each of the runtime plan's types is read from its canonical bytes; a crate of its own because derives need one, and it depends on nothing, since every deployable compiles it | runs in the compiler |
| `jadpo-diag` | Rule catalogue, diagnostic model, edits | |
| `jadpo-syntax` | Lexer, parser, lossless syntax tree, typed AST, `jadpo.ungram` | |
| `jadpo-fmt` | Formatter | |
| `jadpo-sql` | Every PostgreSQL text the compiler writes: conditions and their one lowering (an exact SQL form, or an index search the runtime rechecks), statements, aggregates, identity lookups and table definitions, rendered from what the graph, the checker and the plan decide | |
| `jadpo-graph` | Node and edge model, identity keys, canonical JSON, diff; the physical schema, its snapshots and migration diffs | |
| `jadpo-db` | Incremental database: source inputs, project layout, the lock and the identity registry; the only compiler crate that does I/O, reading a project's files from disk for rules that read none (§2.2, "Loading") | |
| `jadpo-check` | Resolution, types, failures, effects, policy, data and layout rules, as queries that build the graph | |
| `jadpo-plan` | What both executors need besides control flow: numbered callables and their frame tables, type and failure plans, constants, each read and write site's statements with policy compiled in (written by `jadpo-sql`), codecs per type, and the route, settings, JSON, translation and prompt tables; schedule and subscriber tables come with area 12 | |
| `jadpo-interp` | The interpreter | |
| `jadpo-codegen` | Rust source from graph and plan, one crate per project (§2.5, "Compiled code"); drives cargo | |
| `jadpo-value` | Runtime values, operators, JSON codecs, validation, standard-library implementations | yes |
| `jadpo-runtime` | Everything in §2.6, behind a `Host` trait | yes |
| `jadpo-drivers` | Capability drivers over a host-supplied transport, a cargo feature each: PostgreSQL, the package driver (JSON over HTTP), the S3 driver over the same HTTP, SMTP, and Redis | yes |
| `jadpo-host-native` | tokio and hyper: the HTTP listener, timers, the background work a response leaves, the disk driver `jadpo dev` keeps files with, HTTP for the package driver, the container engine's client for services run by Jadpo; the inbox with email | |
| `jadpo-matter` | The Matter controller (area 11), native only, on rs-matter: a fabric's keys and certificates, made, issued again and read from its setting, and the root key kept apart; device attestation against the trust store each release carries, and making that store from a reading of the CSA's ledger; the controller on a thread of its own, pairing a device on the network, or out of its box over Bluetooth, step by step, commanding, watching, sharing and removing one, with a bound on everything a device sends; with its feature `border-router`, which only `jadpo` turns on, reading a Thread border router's dataset; and the test rig's virtual devices, an example built on rs-matter's device side | |
| `jadpo-thread` | A Thread radio of Jadpo's own (area 11), native only, on Linux and macOS: a dongle's serial device, Spinel's framing and the questions that tell its firmware; and, with the feature `openthread`, OpenThread over it on a thread of its own, through the `openthread` crate, with the server its network's devices register with and Matter's messages to and from them; and, on Linux, the network interface Jadpo routes that network through as its border router, what it announces of it on the home's network, and the devices it publishes there |
| `jadpo-host-workers` | wasm-bindgen and Jadpo's own bindings to Workers: `connect()` sockets, `fetch()`, timers, `waitUntil`, bindings (§2.6, "The Workers host"); with `testing`, a test Worker's handler (§2.6, "Route tests on workerd") | yes |
| `jadpo-term` | The [CLI design language](cli-design-language.md): rich, plain and JSON output | |
| `jadpo-test` | Test runner, PostgreSQL harness, field-by-field value diffs; the differential comparison with compiled code, natively and inside workerd | |
| `jadpo-lsp` | Language server | |
| `jadpo-cldr` | The CLDR data a deployable carries: ICU4X's compiled data baked again for the app's supported locales | |
| `jadpo-registry` | The registry protocol (area 11): its table, requests and answers, the RFC 6962 log and its proofs, release archives, a local registry served on this machine and the conformance test of a served OpenAPI document | |
| `jadpo-verifier` | The registry's verifier (area 11): which of a commit's files a release may hold, fetching one commit with `git` at a checked address, the sandbox, the two runs of `jadpo package verify` and the service that answers the registry | |
| `jadpo-gateway` | The egress gateway a service run by Jadpo reaches its granted hosts through (area 11): DNS for the granted names, and their TCP 80 and 443 passed through by name, std-only, the one program in its image | |
| `jadpo-cli` | The `jadpo` binary: commands, help, completion | |

**`jadpo-std`** decides once what both sides need: what a valid value is
(`Rules` and the validators the checker runs on literals and the runtime on
values), what each standard-library operation takes and gives
(`OPERATIONS`), and each standard type's data entry (`standard`, area 19:
its text form, JSON shape, storage and validator), with the storage codec
that binds a value to its column (`standard::storage::bind`). The plans the
runtime runs are its plain data, so compiled code needs nothing from a
compiler crate. What the runtime reads of a program is
one owned value, `RuntimePlan` (§2.5, "The plan compiled code holds"),
written in `canonical`, the canonical byte encoding: a format of its own
on serde's data model, so a plan type takes part by deriving serde's
`Serialize` and `jadpo-std-derive`'s `Decode`, which reads it back (§2.5,
"The plan compiled code holds"); numbers in LEB128, as short as they can be (signed
ones zigzagged), text and lists after their lengths, a struct's fields in
order with no names, an enum's variant by its place, a map's entries in
the order of their keys' bytes whatever order the map holds them in, no
floats, and nesting held to 256 levels, so a value has exactly one
encoding and a reader refuses any other. What a plan points at in the
standard library's tables rather than holds (a standard type's name, a
standard enum's codes, an array's inner column type) is written by name
and read back as the table's own (`standard::named`).

**`jadpo-sql`** writes every PostgreSQL text, each a function given the
columns, conditions and values its caller chose, so the graph, the checker
and the plan keep no SQL of their own. A condition becomes SQL in one place
(`condition`), which the plan's statements and the checker's partial indexes
both use; `literal` writes a value as SQL text where a statement takes no
parameters (a partial index's predicate, a backfill), as the storage codec
made it.

**`jadpo-graph`** holds the application graph (§2.3) and the physical
schema (`schema`: stores, tables, columns, keys, constraints and indexes,
each with its database name and born name), a migration's `snapshot.json`
and the structural diff between two schemas; `migration` works out which
changes need a person's decision and writes each store's SQL. The schema
sits here, not in `jadpo-plan`, because `jadpo check` and `jadpo migrate
new` both read it.

**`jadpo-db` and `jadpo-check`** are the incremental compiler (§2.2, §2.4),
the only crates that use salsa. `jadpo-check` builds the schema the
entities ask for, system tables included, and compares it with the latest
snapshot. The standard library is declared for programs in Jadpo stubs
embedded in `jadpo-check` (`std/`), which a test holds to `jadpo-std`'s
operation table on arity and kinds; a namespace the compiler fills
(`clock`, `sessions`, `oauth`) lists its built members in `std/names.txt`,
and any other member is `toolchain.not_built_yet`.

**`jadpo-plan`** reads a checked project once and numbers what both
executors run (§2.5): each callable and site, each type's validator chain
and codecs, each statement, and the tables above. A rule across an object's
fields lowers to a `CrossRule`, which `jadpo-value` runs, so builds, codecs
and compiled code check one implementation.

**`jadpo-value`** implements each standard-library operation once, as one
Rust function both executors call; `run` matches on the table's `Op`
exhaustively. Its pure-Rust dependencies build for wasm32 with their data
compiled in (jiff with its bundled IANA zones, ICU4X with Unicode CLDR), so
every target reads the same zones and locale data and none reads the
platform's; a deployable's CLDR data is its supported locales' only,
which write the same text. Operations that read the generator or the clock run only in
actions and tests, given the invocation's random bytes or clock.

**`jadpo-runtime`, `jadpo-drivers` and the hosts** are §2.6: the runtime
owns the action boundary and the components, a driver implements one
capability over a transport the host supplies, and a host is the only code
that knows its platform. The runtime keeps its central modules (the
host seam, the per-invocation context, the action boundary, the runner,
the capability seam and the effect and call entry points) at the top of
its `src/`, and the rest in folders by concern: `program/`, `errors/`,
`data/`, `background/`, `access/`, `llm/`, `integrations/`,
`observability/`, `testing/` and `http/`; its `lib.rs` re-exports each
module at the crate root, so `jadpo_runtime::outbox` names the outbox
wherever its file is. The PostgreSQL driver sends pgvector and PostGIS
values in their binary forms with no type number, knowing those columns by
their type's name, and refuses to encode a geometry whose positions mix
with and without altitude, since EWKB flags a third coordinate once for the
whole geometry; storage itself binds a geometry without asking, because the
checker and every reader refuse such a mix (area 20, "Altitudes are all or
nothing").

**`jadpo-term`, `jadpo-test`, `jadpo-lsp`, `jadpo-cldr`, `jadpo-registry`,
`jadpo-verifier` and `jadpo-cli`** are tooling: the CLI design language's
screens, the test runner (§2.5, §2.7), the language server, the locale data
`jadpo build` exports for a deployable (§2.6, "The locale data a deployable
carries"), the registry protocol, the verifier, and the binary that nothing
depends on.

**`jadpo-verifier`** runs nothing of a package itself and links no compiler:
it starts `jadpo` in a sandbox and reads what comes back, so a bug a
package's code can reach is in a process that has nothing to take. The
sandbox is bubblewrap under `prlimit`, started as programs, since the
workspace forbids `unsafe`; a Mac's `sandbox-exec` lets a contributor run the
same isolation tests, and is never served with. No seccomp filter is set:
what limits a package's code that got out of the interpreter is the
namespaces, and the container Cloudflare runs the verifier in, which holds
nothing else. CI's `tests`
job installs bubblewrap and sets `JADPO_REQUIRE_SANDBOX`, so those tests, and
`jadpo-thread`'s in a network of their own, can't silently skip, and `.github/workflows/verifier-image.yml` starts the image
and uses it before anything is published (`deploy/verifier/smoke.py`).

**`jadpo-registry`** is what the `jadpo` tool and the registry
application at jadpo.dev are each built against (area 11, "The registry
protocol"). The table is `protocol::ENDPOINTS`, one row per request with
its placeholders, query, body, status, answer and failures, and
`shape::named` gives each answer's and body's JSON; the request and
answer types, the local registry's router, its OpenAPI document and the
conformance test are all read from them, and a test holds every answer
the local registry gives to its shape. The log keeps each release's leaf
hash; proofs are made by RFC 6962 §2.1's recursive definitions and
verified by RFC 9162 §2.1.3.2 and §2.1.4.2, with SHA-256 from the `sha2`
the lock uses, and are tested against RFC 6962's vectors, against a
second recursive implementation for every pair of sizes up to 40, and
with every byte of every hash changed and hashes dropped, added or
swapped. An archive is ustar of regular files only, unpacked within a
size limit and refusing links, extensions, hidden files and any path
outside the package; its digest is `jadpo_db::package_digest`, the
lock's. The local registry serves the table from memory over plain HTTP
on `127.0.0.1` (`local::LocalRegistry::serve`), with its own log, for
the `jadpo` tool's tests; its client, `http::fetch`, reaches only this
machine. The registry application is built in another repository, so its
CI runs the conformance test with the `jadpo` release it targets, against
its own document, and needs no Rust: `jadpo package protocol
build/openapi/main.json`, or the address it is served at. That command reads
an `https://` address through the tool's own download path, since `http::fetch`
stays on this machine.

**Dependency direction.** Compiler crates never depend on runtime crates,
except `jadpo-interp`, which links the runtime it shares with compiled
code. Runtime crates never depend on compiler crates, and a generated
application depends only on runtime crates and the shared crates. The
shared crates, `jadpo-std`, the tables it reads (`jadpo-std-data`) and its
derives (`jadpo-std-derive`), reach
no other workspace crate, so both sides may depend on them: what a valid
value is, and what each standard-library operation takes and gives, is
decided once. The layers are a table in the root `Cargo.toml`
(`[workspace.metadata.layers]`: shared, compiler, runtime and tooling, with
every workspace crate in one). A workspace test
(`crates/jadpo-cli/tests/crate_graph.rs`) reads it and `cargo metadata` and
fails on anything a crate reaches, directly or through other crates,
against these rules: compiler crates reach no tooling crate either, nothing
depends on `jadpo-cli`, salsa is confined to `jadpo-db` and `jadpo-check`,
and `jadpo-sql` is a leaf that reaches only the shared crate.
Dev-dependencies are not part of the graph. *Rejected:* a single `core`
crate, which grows to everything and lets the generator read the syntax tree.

**wasm32.** The runtime crates and the shared leaf build for
`wasm32-unknown-unknown`, checked by the gate, which reads the list from
the layer table, less the crates `[workspace.metadata.targets]` lists as
`native_only` (the native host); `jadpo-drivers` builds with every driver
feature on. `jadpo-host-workers` builds natively too, where its bindings
compile but are never called, and runs under workerd in the gate's
`wasm32` group (§2.6, "The Workers host").
`rust-toolchain.toml` pins the target with the toolchain. The maths on `Decimal` runs there too, not only builds:
the gate builds `jadpo-value`'s `decimal_maths` example for wasm32 and runs
it under Node (`tools/checks/run_wasm.mjs`), holding it to the reference values the
native test checks. Compiler crates do no I/O below `jadpo-db`, which keeps
a browser playground possible.

### 2.2 Source to graph

**Loading.** A project is loaded in two steps. `jadpo_db::read` finds it
on disk (up to `app.jadpo`, or loose files) and reads every file it could
hold into a `FileSet`: each path, relative to the root with `/`, with its
text or why it couldn't be read, a folder that couldn't be listed as its
path and a trailing `/`, and each checkout `jadpo.lock` links a package to
under the checkout's path as the lock writes it (`../acme-pricing/...`).
Only regular files are read, and a link only to a file inside the folder
being read: one to a file elsewhere on the machine is unreadable ("it
links to a file outside the project"), so a package or an example can't
make a check print, or a build carry, someone's other files.
`jadpo_db::assemble` then makes the set a project by every rule, reading
nothing: a set with `app.jadpo` at its root is a project, otherwise loose
files; which paths a project holds (`role`: nothing hidden, nothing in a
root `build/`, outside a project's code folders and records only source,
and loose files a prompt's text beside its type); which of those are
source, records or other files; which installed package resources wait
until the app calls into them; the identity registry's lines; and which
package folders a link replaces with its checkout's files (a link whose
checkout has no index in the set is unreadable). `load_files` loads a set read from
anywhere, so a base commit read from git loads by the same rules as the
working tree; a test holds every example to the same graph and problems
either way. The watcher's `Loaded::refresh` reads one path from disk and
applies the same `role`.

**Lexer and parser.** Hand-written. The lexer has modes for route paths
(`GET /todos/{todo_id}`), durations (`15m`) and template text (`{{ }}`).
The recursive-descent parser emits start, finish and token events that a
sink builds into a [rowan](https://crates.io/crates/rowan) green tree, as
rust-analyzer does: lossless, comments and whitespace included, for the
formatter and the language server. The sink attaches each comment to a
token by one rule (leading to the next token, trailing to the last token
on its line), as [Biome](https://biomejs.dev/internals/architecture) does,
so the formatter needs none of the comment-placement repairs Ruff's
AST-based formatter carries. The parser recovers at declaration and member
boundaries, never panics, and is fuzzed. An `if` with its `else if`s and
`else` is one flat list of branches in the tree and in the typed body, so a
chain's length is unlimited and never nests; real nesting (brackets,
blocks, template tags) is limited to 96 levels, past which the rest is
skipped with one error rather than recursing; a byte-order mark opening a
file is whitespace, and a line ended by a carriage return alone is an error.
The grammar is one
`jadpo.ungram`; the typed AST is generated from it and committed, with a
test that fails when they drift. *Rejected:* tree-sitter or LALR
generators, with weaker recovery and messages, and a second lossless tree
still needed.

**Habits from other languages.** `jadpo_syntax::habits` is the catalogue of constructs
carried over from TypeScript and JavaScript, Python, Rust, Go, Java and
C#, Kotlin and Swift, and SQL (`let`, `fn`, `&&`, `===`, `;`, `#`, `T[]`,
`??`, `switch`, `import … from` and the rest), each with its rule, where
it is found and the words of its error; what it leaves out, and why, is
in its module comment. The lexer and the parser report each with its edit
and carry on as if the Jadpo form were written: a word Jadpo spells
differently is read as Jadpo's word, and one it doesn't have is kept in
the tree as `SKIPPED` trivia, read as nothing. When that is all the Jadpo
form changes, the error is clean, and a project whose syntax errors are
all clean (`Parse::checkable`) is checked too, leaving out other problems
on those lines; any other syntax error still comes alone. Names another
language gives a type or a value (`string`, `Vec`, `null`, `None`) are
the checker's, when they resolve to nothing (`type.foreign_type`,
`type.foreign_value`). Behind it all, a syntax error never brings a
second on its line: a parse keeps the first error a line. A corpus of
broken files (`crates/jadpo-syntax/tests/broken/`), the parser's fuzz
test, which also checks that clean edits converge on a file with no
errors, and a jadpo-check test that checks each clean habit against its
edited source hold it. The language server shows these errors and their
edits like any other, offering no quick fix for them; its code
actions are "Make this a setting" and the swap for a standard type's
finding (below), and the declines.

**Formatter.** Syntax tree to a document algebra to a printer, owning
indentation, blank lines and member order (areas 1 and 14). Every example
is checked to be idempotent and to parse to the same AST after formatting.
The formatter also reads its own output back: when it
doesn't parse to the same tokens, nodes and comments, or doesn't format to
itself, it writes nothing and reports `format.unsafe`, a formatter mistake;
a fuzz test feeds it the parser fuzz test's edits of every example. It
moves `use` lines to the top of the file and sorts them and
their names (`jadpo_fmt::imports`), reading the path alone; the canonical
form sorts them the same way, so the self-check and the digests take their
order for layout. Adding or removing an import needs the project's names,
which the formatter doesn't have, so `jadpo fmt` first applies the edits
of the file's import problems against a loaded project, round by round
until none is left (`jadpo_check::fix_imports`, where the language server
can reuse it), then formats. It writes a file's declarations before their
use (area 1, "Files and names"): `jadpo fmt` reads
which declaration is the primary from the file's path and item tree
(`jadpo_db::primary`, the same answer the layout rules use) and passes its
name to `format_file_in_order`. That orders the declarations
(`jadpo_fmt::order`) by the names each writes: a declaration goes after
every one it uses, a group that uses each other stays in written order, and
among what is ready the choice is by kind and then by the order a walk from
the primary first reaches them, the primary's group last. Each moves with
the comments the formatter prints with it, below the opening comments and
`use` lines, before formatting, so the self-check compares the moved text
with its formatted form.

**Item trees.** Each file is summarised into its declarations and
signatures without bodies (rust-analyzer's `ItemTree`), so editing a body
never invalidates another file's resolution.

**Constants** (area 3). A `constant` is an item like
a helper function, in the item tree with its type as its signature's
result and, in a library, among the library's members in source order. Its
name follows a helper function's scope and identity (a private one beside
its use is unique within its domain and keyed `constant billing.name`; a
library's is keyed `constant library.name` under its library). It is a
callable with a body: `typed_body` types its value as a `return` of its
type (`Context::Constant`, pure, where a construction never needs
`attempt`), and lowers it to a body of one `return`. A read is its own
graph expression, `Expr::Constant`, decoded to the constant's callable, so
both executors run that body where it is read; it can't fail. The value
itself is worked out once for the whole project while compiling
(`jadpo_check::constants::constant_table`), in exact arithmetic that
follows `jadpo-value`'s, from literals, enum values, other constants,
constructions, objects, lists and operators: every construction is
checked against its type's rules there, a call, `config` or `clock` is
`constant.value_not_fixed`, a loop is `constant.cycle`, and two constants
of one type holding one value are `constant.similar_exists`, a
declinable error (area 1, question 11). A query
reads the worked-out value as a literal (or a plain variant, or a list of
them), and the graph's constant node, the manifest and the library
catalogue carry it as Jadpo writes it.

**Resolution.** One project-wide name table, because names are unique
across the project and across kinds (area 1), except a private function or
type, which is unique only within its domain. The table holds every declaration of a name with the scope
it is unique in (`Symbol::scope`), and a name resolves among its file's
domain's private names and the project-wide ones, which never overlap: a
`Lookup` made for a file (`Lookup::for_file`) reads names as that file
writes them. A private name declared in more than one scope is
*contested* (`jadpo_db::contested`, usually empty, so what reads it is
rarely recomputed), and the type and signature tables know it as
`<domain>.<name>`, which no declaration can be called: each file's shapes
and signatures are read through it before the tables are built, so a
`Ty::Named` always names one type, even one that reaches another domain
through a public signature, and is shown as written. Duplicates and folded
names are checked within a scope (`naming.rs`); a private type an API's
record names (`routes::api_named`) stays unique across the project. A
key carries the domain of a function or type declared in one (area 18,
"Stable identity"), and lookups read such an identity, `billing.Address`, as
the name it is. A dotted prefix resolves to
its owner: domain, library, entity, connection, package or standard
namespace. Visibility is the domain unless `public`. Layout rules (folder,
kind, file name, promotion) are checked from paths. A
file's resolution query resolves its declarations only (types, fields,
signatures, a query's parameters); a body's names are resolved by the walk
that types it (`typed_body`), at each node it checks and over the same
scopes, so name errors and unused-variable errors come from one walk, and
a changed signature doesn't re-resolve the files that call it. A call
names one owner (a call through three names is reported, except a
connection's, which is not built yet), a collection type is never
a constructor, and a call that reaches nothing is always reported, so no
call checks clean and then faults as something that can't be called.

**Imports** (area 1). `imports::import_problems`, a query per
file, compares the names a file writes with its `use` lines. What a name
can be is read from where it stands, as written: an upper-case name first
in a path or chain is a type, entity, failure or event; a bare call's
callee is a function, action, query or fixture of the file's own domain;
the name before a dot is a domain, library or connection. So it reads only
its own tree and, through the per-name lookups, the entries of the names it
writes and imports: no other file's text, and no typed body. A name is
brought in from the folder its symbol's file is in (`<domain>/<folder>`,
`shared/<folder>`, a root file), a domain by `use <domain>`. What
resolution reports (an unknown name, a private one, domain code in
`shared/`, a bare call into another domain) is never asked for as an
import, so one mistake gives one error. Each problem carries its edit;
`import_edits` gathers the ones that don't overlap for `jadpo fmt`.
`usage_problems` also reports each type or helper
function beside a file's primary declaration that the primary doesn't
reach through the names its declarations write, `layout.unused_declaration`;
it reads the file's own tree and, per supporting declaration, the per-name
users, so one another file uses is left to `layout.promotion_required`;
while what the primary reaches writes a name that names nothing (an
unknown type, or an unknown callee in its typed body), it reports none.
`layout.promotion_required` on a type carries the edits that move it
(`imports::move_edits`): out of its file with its attached comments, into
a new file below the `use` lines it needs, and imported back into the old
file when that still uses it. On a message, `translations::moving` adds
the edits that take its wording with it: each language file's member into
the shared file of the same locale, its `sources.jadpo_record` lines into
the shared record, and every call's domain, found in each file's tokens
and in email templates' text, as `shared`. `jadpo fmt --layout` applies
them one move at a time, checking again after each, and removes a file a
move empties. The language server's lookup reads a `use` line's names as
the declarations they bring in. `assets::asset_problems` reads the
project's other files and its prompts' recordings against what refers to
them, `layout.asset_unreferenced` (area 1).

**Making a constant a setting.** `jadpo_check::setting_move` (area 10) is the code `jadpo config move` and the editor's "Make this a
setting" share: `plan` reads the checked project and decides the setting,
its `default:`, every read (from each body's resolved names, and the
syntax outside bodies) and every refusal, editing nothing; `apply` edits
the loaded texts, fixes imports, formats what was formatted and checks
the result, undoing a move whose result wouldn't check. The command
writes the files it gives back; the language server sends them as one
workspace edit and puts its own texts back with `restore`.

**Fixing a standard type's finding.** `jadpo_check::fixes` (area 19's
"A release adding a standard type") is the code `jadpo fix` and the editor's
"Swap for the standard ..." share, built as `setting_move` is: `findings`
reads `type.standard_clash` and `type.standard_exists` from the check,
`plan` decides each edit (a reference by its name in the files that can
see the declaration, a matched field by what each body name resolved to
and by `Type.field` as written, a `use` line, the declaration's file
moved for a rename) and every refusal, and `apply` makes them, fixes
imports, formats what was formatted and checks the result, undoing a fix
that adds an error by rule and headline. A swap under stored data or on
the wire (chunk Q7) also writes, in `apply`, each record it puts out of
date, and leaves two errors uncounted: `acceptance.missing`, a person's,
and `migration.out_of_date` where none was due, which sets `migrates`.
`jadpo fix` then plans the migration from the edited texts with `migrate
new`'s writer (`plan_swap`) before writing anything. `Decide::swapped`
reads the conversion from the snapshots: an old `jsonb` column recorded
as one of the app's objects, a field now of a standard object, and the
shape match on the recorded fields. It decides the field as a backfill in
Jadpo whose code digest is the conversion's, so the SQL is an ordinary
one, and the plan carries the `Swap` in place of a callable; the runner
reads each part from its member by the part's text reader and writes it
as any backfill's value. The `Swap`'s `held` says where the old column
holds it (chunk Q19): the object itself; text, read whole by the
standard type's reader; or inside a structured value kept as JSON, at
the places a `Within` names, found by walking the old and new recorded
shapes together. That last is decided as the rewrite a `backfill:` gives
a structured field, and the plan numbers the standard type's codec in
the JSON table, so the runner converts each object where it is, writes
it by that codec, and reads the whole value by the field's codec before
it is kept. Each standard type's data entry carries the
`release` that added it, which the clash names.

**Renaming.** `jadpo_check::rename` is `jadpo rename`'s code and the
editor's rename's (`at` resolves the name under the cursor as go to
definition does, and `not_renamed` and `unparsed` are the refusals both
make first), built as `fixes` is: `plan` takes the
node's key and the new name, refuses what can't be (a name in use among
the owner's members, the domain or the project, or one another node of
its kind was born with), finds every place through
`graph::node_references` (the resolution find references uses, which now
also reaches a constant's declaration and a root `policy { actions: }`
line), a field's `pick:` copies through the graph's `copied_from`, and
works out the registry's lines; `apply` makes the edits and moves in the
loaded project, writes the registry and the view records the rename put
out of date into it (`Loaded::set_record`), fixes imports, formats and
checks, undoing a rename that adds an error. A listed action's policy
line is found by its born name as well as its name now, since routes and
callers name it by key.

**Moving a domain.** `jadpo_check::domain_move` is `jadpo domain`'s code,
built on `rename`'s steps (`format_as_before`, `rewrite_records`,
`added_errors`): `plan` reads every place the domain's node is written
through `graph::node_references` (a `use` path, a qualifier in a body, a
root policy line, and now a bare name in a list, `domains: [planning]`),
decides each edit by where the file ends up and what the qualified name
refers to, the files that move (sources, records and other files, by
role) and the registry's lines; a split's seam is read from each file's
`file_part` edges. `apply` edits, moves, fixes imports, drops `public`
from what a merge leaves offered to no one, writes the registry and the
view records and checks, undoing a move that adds an error;
`Loaded::set_other` moves a file held by its presence alone. The graph's
`Registry::born` follows a `domain` line for a name that carries its
domain, so a renamed domain is one line. `acceptances::moves` reads the
before side's access record, event records and thresholds in today's
names, so a move asks only for the `DomainChange` it is.

**Types.** Nominal and bidirectional: the expected type flows into
literals (area 2). Widening is the only implicit conversion; the standard
library's signatures are the only generics. An `Error` type absorbs
anything built from it, so one mistake gives one error. Body checks
follow: definite assignment, unused variables, `attempt` placement, failure
sets, effect rules per callable kind, reads in loops, one store per action,
calls before writes.

**Diagnostics.** The catalogue is a `rules!` table in `jadpo-diag` (rule
id, owning area, whether it is declinable, summary, who decides, help
anchor; every finding is an error, area 1's question 11), used through
typed constants, so a misspelt rule does not compile. A diagnostic carries
the rule, primary and secondary spans, reason, next step with optional
edits, and who decides (`agent` or `human`). `jadpo-term` renders it rich
or plain per the design language, writing control characters and
bidirectional overrides from source as `\u{...}` so they can't restyle the
terminal or reorder code; `--json` carries `schemaVersion`, `durationMs`,
project-relative paths, and line and column beside byte offsets, short
unless `--full` asks for everything
([design language](cli-design-language.md#repeats-and---full)). The
catalogue is part of `jadpo help --json`, which the docs check reads.
*Rejected:* a `build.rs` scan of emitter strings, which lets codes drift.

### 2.3 The graph

**Representation.** Per-kind arenas with typed `u32` ids
([la-arena](https://docs.rs/la-arena/latest/la_arena/)) and interned names,
rebuilt rather than mutated and shared behind `Arc`; nothing is deleted in
place, so generational keys would be wasted. In-memory ids are never
serialised. *Rejected:* a general property graph with string labels, which
loses the typed shape every consumer relies on. The graph is one
key-sorted node list with typed `NodeId`s and a typed detail per kind; a
detail's types and rules are typed too (`TypeRef` names declared types,
entities, fields and variants by identity key; rules are `jadpo-std`'s
`Rules`), and the manifest prints them as Jadpo writes them. Each field
records its place among its owner's fields (`order`), copied fields where
the line that copied them stands, and every reader takes fields in that
order rather than by key or source offset.
Each callable's typed body (below) is its own arena, which both executors
walk (§2.5).

| Node group | Kinds |
|---|---|
| Structure | domain, library, file, deployable |
| Types | type (base `Object`, `Enum`, `Input`, `Output`, `Failure`, `Event`, `EmailMessage`, `EmailPartial` or a scalar refinement), field, variant, constraint |
| Data | entity, unique rule, index, reference, lifecycle (visible, transition, purge), cache, store placement, system table, personal mark, retention, person |
| Behaviour | function, action, query, fixture, seed, test, site, branch |
| Triggers | API, route group, route, schedule, subscriber, generated route (sign-in, webhooks, health, privacy) |
| Access | principal, authentication method, sign-in provider, grant (entity, effect, who), field restriction, tenancy, action exception, OAuth scope |
| Outside | connection, package, resource, operation, capability mapping, host |
| Services | config field, locale set, translation key, email template, flag, rate limit, threshold |
| Records | API record, migration snapshot, registry entry, acceptance, lock entry |

**Edges:** calls, reads and writes (entity, fields, operation), emits,
subscribes, runs (trigger to action or query), raises, maps (failure to
failure), references, includes, grants, scopes (tenancy), invalidates
(write to cache), uses (type, config, connection, translation key, flag),
provides (package to capability), reaches (deployable to node) and covers
(test to node).

**Bodies.** Each callable has a typed body: an arena of statements and
expressions, each with a site number and source range. Effects are their
own expression kinds (store read, store write, emit, integration call,
clock, new identity, flag read), which replay, `why` and coverage need.
Queries are declarative nodes, not bodies. Executors walk the structured
body, and each way through it is numbered from the same structure
("Path numbers" below), which a request's path is written from (§2.6,
"Request paths") and `jadpo test` counts its paths by; branch coverage
and review paths are not built yet.

Typed bodies (`jadpo_graph::body`) cover functions, actions,
fixtures, library functions, tests and seeds: one salsa query per callable
(`typed_body`) checks it and lowers what the check decided, so the body,
the diagnostics and everything read from the body agree. Sites are numbered
in source order (a site's number is its index), each with its range, line
and type; a literal's type is the type it goes into. A call names what it
reaches: a function, action, query, fixture or library function by key, a
standard-library operation by the operation table's `Op`, a constructor by
its type, an object or variant by key, or an entity operation (area 6). A
construction lists the rules it can break, its `attempt` the failure each
rule maps to (an arm per rule, `invalid:` for the rest), and the body lists the failures that can leave it.
A construction's proof reads the declared ranges and what
the `if` conditions around it say (area 2, "Conditions as proof"): the
walk keeps a bound per compared number as it goes, from each branch's
condition and from what holds after an `if` whose other branches leave,
forgetting a `var mut`'s bounds where it is assigned and around a loop
that assigns it. The bounds live only in the walk, so `typed_body` still
depends only on the names it reads, and the body lists each construction
a condition proves with the comparisons that prove it, which the errors at
a site that flips point at. A target with a fixed `scale` has its proven
range rounded as the value will be. Locals are
numbered with parameters first, and a table records what every name in the
body refers to. Every reader goes through it: the graph's `calls`, `uses`
and `raises` edges, usage and promotion (area 1), action cycles (area 3)
and the language server's hover and definition, so a name means one thing
everywhere. The graph's `site` nodes are the sites the runtime can name in
a frame, a failure or a fault (calls, constructions that can fail,
`reject`, `propagate`, arithmetic); its `branch` nodes are each way through
an `if` chain (each condition's block, and the `else` or the way past it,
written or not) and each arm of a `match`. Both are keyed
`<kind> <callable>.<number>` under their callable and numbered per build,
so a diff leaves them to the callable's own change (area 18).

**Path numbers.** `jadpo_graph::paths::number` numbers each way through
a typed body, Ball–Larus style, when the plan is made
(`CallablePlan::paths`), so an executor adds a known increment as it
takes a branch and a run ends with its way's number. A body is cut into
regions: the body itself, region 0, and the body of each `for` and each
inline function, keyed by its site plus one (the `for` statement's, the
inline function's body's), numbered per turn, so a loop counts which ways
its turns took rather than one number per count of turns (area 16, "Path
IDs"); within its region a `for` or an inline function is one step. The
ways are numbered from the last statement back: at each choice the first
way adds nothing and each later way adds how many ways run through those
before it (`Edge`). The choices are an `if` chain's conditions (the
`else`, or the way past the chain, adding nothing), a `match`'s arms, an
`and` or `or` whose right side holds a choice of its own (`Paths::rights`,
worked out or not), and, for each region a `return` leaves, the way out
through the `for` or inline function it sits in (`Paths::returns`). A run
a failure, a fault or an assertion cuts short keeps the sum so far, which
names the way it went up to its stop, every way to that site having its
own sum. A region with more ways than a `u64` holds is cut after a
statement (`Paths::cuts`): its way so far ends there as a segment, and
the rest is numbered from 0 again; a region that can't be numbered even
so, one statement holding that many ways, has no increments. A region
with one way and no cut opens no turns (`Paths::turns`). Proved by
`crates/jadpo-check/tests/paths.rs`, which walks every choice of a body
and finds each way's number its own, from 0 to how many there are.

The data nodes (area 5): an entity carries its
store and table; under it sit a `store_placement` node, a `unique_rule`
node for each compound rule and an `index` node for each declared index
(each with its fields and the name the database knows it by, keyed
`unique_rule Todo.name_per_owner`), and under each reference field a
`reference` node with its target and `on_delete`, beside a `references`
edge from the entity to the one it points at. The project's
`system_table` nodes (`system_table main.jadpo_outbox`) and its
`migration_snapshot` nodes, one per migration folder with the digest of
its `snapshot.json`, come from no source file and are added when the graph
is assembled (`graph::records`).

An entity's lifecycle is read once into a
`LifecycleModel` on its `EntityModel` (`jadpo_check::data::lifecycle`):
`visible:` and each transition's `when:` as the queries' `Condition`s on
the record's own fields, `initial:` and each transition's `set:` as fixed
values, whether a `when:` can refuse a visible record, the fields the
lifecycle owns, and `purge:`'s period and field. Under the entity sit a
`lifecycle Todo` node (its `visible:` and purge, as written) and a
`transition Todo.delete` node for each transition (its `when:`, whether
it is guarded, and the fields it sets), which a `conflict:` arm mapping a
transition's refusal names. `data::write_rules` adds what a body's writes
need: whether the entity has a lifecycle, the fields it owns, its
transitions, and a reference through which removing a record would
cascade to an entity with a lifecycle.

**A person's records** (area 15). An entity's `person: true` is read
onto its `EntityModel` (`person`), and `jadpo_check::persons::persons`
works out, once for the project from the models without positions, each
person entity's records: every entity holding a reference to the person.
A record referring to two people belongs to both. Each person keeps the
references its records belong through, and a `person User` node, keyed by
the entity's born name, placed at its `person:` and under its entity,
lists them as `through` (`Todo.owner_id`), with the fields erasure keeps of
their record as `retained`, so a reference that starts or stops making
records a person's, or a field kept or no longer kept, changes the node's
digest and shows in a diff. `persons::personal_problems` reports, at an
entity's first field marked `personal:`, an entity erasure never reaches
(`data.personal_unreachable`, from `Erasures::reaches`), read from the
marks area 21's check reads (`ai_personal::marks`).

**Where personal data goes** (area 15; chunk V5). The walk for what
reaches a model (`policy::flow`'s `models`) also keeps what leaves through
each connection (`policy::flow::exits`), so there is one flow analysis.
Each outside call a body makes, and each email and prompt, is an `Exit`: a
connection and how it leaves. `Walk::sends` records each holder of personal
data at an exit, and each part of a parameter, in the summary (`left`,
`left_params`), for callers to follow as `prompted` is. A package's own
operation leaves through `OWN_CONNECTION` until an app's call of its action
names the connection; everything an action is passed counts as leaving,
under the action's name, whatever its summary says, since the package may
be installed and cached. A package's subscribers go through each connection
to the package. `exits::left` gathers the project's: every action's and
function's summary, what each subscriber passes from its event, each reply
and a magic link's address. `exits::package_left` gathers one package's for
`jadpo package check`: its operations' declared inputs and its own
callables' summaries.

Two sources count only here, so neither changes area 21's checks:
`Src::Declared`, a marked field the value's type says it is or was read from,
and `Src::Answered`, what a provider was sent, in every part of its answer.
`holders` ignores both, and `exits::hold_for_exits` reads them. A local's read
is typed by the local (`Walk::value_type`), and a field copied from another
counts as the one it copies (`exits::field_origin`), so `card.notes` of an
output picking `User.notes` is `User.notes`. The marks are `ai_personal::marks`,
which now reads a package's own object, input and output types and an email's
as well as entities and events, by the name the tables know them by
(`AcmePay.CustomerRequest`), so a package's mark never lands on an entity of the
same bare name.

`personal_data::report` writes the report from `sent`, naming each holder as
it is declared; the CLI writes it only for a project with no errors and
removes an old one otherwise. P8 adds its sections to `report` and its JSON
beside `connections`. Marks and exits aren't graph nodes yet: the report is
worked out from the analysis directly, and the approval review compares the
JSON twins (`personal_data::entries`), the before side's kept beside its
manifest in `build/before/<commit>/`.

`exits::How` keeps, with each row, whether the holder only decided what was
sent and whether it counts only as what a provider's answer may hold. A row a
stronger one of the same exit and holder covers is dropped
(`exits::strongest`).

**Export** (area 15, "Export"). `jadpo_plan::export` writes one
`ExportPlan` per person entity, read rather than deleted from the same
`Erasure`s: `jadpo_sql::statement::export_records` reuses erasure's walk,
each `ExportPart` reading one entity's records in one store (the person
store first, a kept entity's records by its references, not another
person's own), with `exported_fields`, those with a JSON form, so a
credential never reaches it. It runs through `StoreOp::Export` on both
executors: `jadpo_runtime::export` asks the person's record under `read`
policy first, then reads each part with `read::read_detached`, a
read-only transaction of its own per store, and writes the JSON document
with each field's own codec. `erasure.export_unbuilt` refuses it where it
is written (`Body::export`) while a `File` field has no link to give. The
runtime's check after a test (`test_run`'s `export_after_erasure`) asks an
export of everyone the test erased, once deliveries are done.

**Erasure at providers** (area 15; chunk V6). `provider_erasure::declared`
reads each package's `erasure:` and `key_problems` each connection's `key:`
against the data model, so a connection is let off only by what can be carried
out. `of_connection` says what becomes of what `sent` takes through a
connection, and `unerased` lists those whose copy stays, which
`acceptances::needs` turns into `ErasureNotPossible.data_stays` unless an
acceptance on the before side, still in the project, lists it with a reason.
So unlike every other kind it reads no record: it says how things stand, and a
body with errors (`provider_erasure::clean`) leaves it unjudged, since nothing
can say what such a body sends.

**Retention** (area 15). An entity's `retention:` and each field's are
read by `data::retention::read` once the entity's fields and lifecycle
are, onto `EntityModel::retention` and `FieldModel::retention` (a
`RetentionModel`: the `Duration` setting `after:` names and the `Instant`
field `since:` names), with where each is written in `EntitySpans`.
`retention::field_problems` refuses, as the field is read, a field that
can't be `none` and one the lifecycle owns or reads;
`retention::retention_problems` works out from the whole data model what
deleting one of the entity's records reaches (`retention::reach`: every
entity through cascades and the `restricted` references holding one of
them) and refuses a retention something holds (`data.retention_held`).
A `File` it clears or deletes needs nothing of its own: area 16's
trigger counts the change, and the tick's sweep deletes the bytes. A
retention gives its entity the built-in
purge schedule (`schedules::purge_place`), and the graph a `retention`
node, keyed `retention Visitor.signup_ip` or `retention Invoice` by born
names, under its field or entity, its digest over its period, `since:`
and whether it clears. An event's or an email's field's `retention:`
(chunk P13) is read by `data::event_retention` through the same
`retention::read`, over a `retention::Holder` of the type's fields, so
`since:` names one of the event's own `Instant` fields, and a field that
can't be `none` is `data.retention_field_required`. Each type with one
gets a purge schedule of its own, `VisitorArrived.purge`, run by the
type's identity, and its field a `retention` node; a package's event's
`retention:` is `type.unknown_setting`.
On a time-series entity (chunk TS2), `time_series::retention_since`
holds `since:` to the `time:` field (`data.retention_since`), and the
plan's retention is a `PurgeKind::Partitions`: `drop_chunks` of every
partition whose span ends by the cutoff, with `counted`, the records
those partitions hold, which `show_chunks` names for the same cutoff;
the runtime runs both in one transaction as one batch, and the run's
record keeps the partitions in `jadpo_schedule_runs.partitions` beside
`items`.

**Erasure** (area 15). A field's `erase:` is read onto `FieldModel::erase`
(an `Erasure`, with where it is written in `EntitySpans::field_erasures`),
and `jadpo_check::erasure::outcome` gives what erasure does to a record
holding a reference: its `erase:`, or `Erasure.deleted` for
`OnDelete.cascade` and `Erasure.anonymised` for `OnDelete.cleared`, none
for a `restricted` reference that doesn't say. `erasure::erasures` works
out, once for the project, each person entity's `Erasure`: the entities
whose records it deletes, the person's own first (`deleted`, each
record's number its entity's place there), each reference with
`Erasure.deleted` it follows from one of them to the records referring
to it (`follows`), each entity it keeps while it refers to one
(`kept`, with its references and the marked fields an anonymising one
clears, none on another person's own record). A kept entity's own
references to a person are listed too (`Kept::through`) when it could
belong to someone erasure keeps: its marked fields are cleared only on a
record none of them holds such a person. A kept record's own children stay
with it, so the walk goes on only through what erasure deletes; a `File`
it deletes or clears is counted by area 16's trigger like any change.
`Erasure::reach` is the same walk counting a `restricted` reference that
doesn't say as one that deletes, so one missing `erase:` is reported once,
and `Erasures::reaches` is what `personal_problems` asks. A reference to a
person may cross stores when it says `erase:` and no `on_delete:`
(`Reference::crosses_for_erasure`): `entity_links` lists it as `erased_across`
on the person rather than among `referrers`, so nothing treats it as a foreign
key, and `table_of` indexes it with no key. The walk counts it like any other,
for the checks, and `Erasure::stores` holds the walk again for each store, one
that stays in it, the person's place always first, which is what a statement
is written from. `erasure::removal_problems` and `write_rules`'
`removes_across` refuse whatever else would delete such a person
(`data.person_removal_across_stores`). `jadpo_check::privacy` reads `privacy:
{ erasure_log: }` (`data.erasure_log_store`), `Body::erase` asks that it is
written (`data.erasure_log_required`), and `schema` adds `jadpo_erasure_log` to
a database it names, one that may hold no entity. A subscriber's `on:
PersonErased` is the built-in event's key, its fields in
`jadpo_std::erasure`. A data request's work, past the routes
(`jadpo_runtime::http::privacy`), is `http::privacy_steps`: each piece is an
outbox row for `jadpo_std::privacy::STEP_EVENT` with one delivery to the
generated subscriber `privacy requests`, emitted at the time the step is due,
so an export runs at once, an erasure when its cooling-off ends, the
deadline's alert and event at their times, and each is retried, shown and
given up as any delivery is, with no schedule of its own. An erasure runs
`erasure::apply_in`, the statement `User.erase` runs, in the transaction that
also moves the request on and writes the step that waits for the erasure's
generated deliveries, and reads what the email needs first, since nothing can
say it after. A person entity
one of whose fields that isn't a reference says `Erasure.retained`
(`EntityModel::keeps_erased`) is listed in `Erasure::own` with the fields it
keeps and the marked fields it clears, and its table has a column for
when each was erased (`jadpo_std::ERASED_AT`).
`erasure::erasure_problems` reports where each field is written: an
`erase:` on a field that is no reference or on a reference to records
erasure never deletes (`data.erase_unreached`), a person's own field's
that says anything but `Erasure.retained` or isn't marked
(`data.erase_own_field`), a `restricted` reference into records erasure
deletes with no `erase:` (`data.erase_required`), a reference or marked
field it clears that can't be `none` (`data.erase_field_required`), and
`Erasure.retained` on an entity with no `retention:`
(`data.erase_retention_required`). `User.erase(user_id)` is typed by
`Body::erase`, for an entity whose `WriteRules::person` holds: one `id`
argument, no block and the person's not-found failure. It lowers to the
body's `Write` with `erase` set, a `delete` by `id` of the person's record,
so policy needs `delete` on it and the isolation decision reads it as
loading a record (`Loads::Erases`), at repeatable read. A query's
`include_erased: true` is read onto `QueryModel::include_erased`, and
`Reader::include_erased` refuses what it may not read
(`query.include_erased_reads`, `query.include_erased_unused`). A query's
`include_hidden: true` is read onto `QueryModel::include_hidden`, and one
last inside `exists(...)` onto `Related::hidden` (area 6, "Records a
lifecycle hides"); `Reach::Every` leaves the lifecycle's `visible:` out of
`Planner::access` and keeps the policy and the erased-record test, and
`Reach::EveryErased` is both settings. Such a read's derived index holds
every record, and `report::serving` doesn't count a partial index for it.

A query is a node (area 6): `jadpo_check::data::queries`
reads each declaration once into a `QueryModel` (its entity, parameters,
how many records it returns, the record's fields from the entity's fields
and its includes, its conditions, its order with `id` added as the
tie-break, its limit or page and its `missing:` failure), which the
checks, the derived indexes, the graph and `jadpo-plan` all read. The
graph gives a query a `reads` edge to its entity, an `includes` edge to
each entity it includes and a `raises` edge to its `missing:` failure; a
body calling `Entity.get` gets a `reads` edge too.

**The schema and query reports** (areas 5, 6 and 14). The index a read
needs and the key or index that serves it come from one rule in
`jadpo_check::data::report` (`wanted_columns`, `serving`), which the
derived indexes and the reports both call, so a report never names an
index the schema doesn't hold. `report::reads` gives each statement each
query sends with its rows and index, and `report::database` the schema
report. The query report (`jadpo-cli`'s `query_report`) adds what only
the plan knows: each action's query calls, by site, and the reads a
request sends, summed through the actions it calls. `jadpo_graph::views`
writes `inventory/`, `audit/` and `compatibility/` from the manifest's
own entries (`node_json`). `jadpo sql --explain` plans each statement on
a copy `jadpo_test::database::TestDatabases` makes, through
`Postgres::explain` (generic plan, no costs).

**Outside, access and services** (areas 8, 10, 11 and 12). A package's
declarations are its files' parts: a `package` node for its index, keyed
by the name its declarations are written through (`package SwiftSenders`,
`package Postcodes.v2` while two versions are held), with its version
folder, whether it is a library or provider and whether it is installed;
a `resource` and an `operation` for each of a provider's resources and
operations (`operation SwiftSenders.pickups.create`, under its resource,
with its method, path, input and output, `raises` edges to its failures);
and a `capability_mapping` for each `provide <capability>`, which its
package `provides` and which `calls` each operation a `call:` in it names.
A body's call through a connection `calls` the operation and `uses` the
connection, as a package's own action calls its own operations; a body
`uses` each setting it reads and `emits` each event type it emits. A
schedule `runs` its action and a subscriber `runs` its action and
`subscribes` to its event, each with its every or retry, and a package's
own subscriber is keyed with its package's name as its model is; an
entity's built-in purge schedule is placed at its `purge:` and `writes`
the entity. What a declaration existing once holds is three queries of
its own (`graph::areas`): `outside_nodes`, a `connection` for each entry of
`connections:` and the implied `main` while something is stored there
(what its driver serves, its package, domains and credential scheme, and
`uses` edges to its package and the settings it reads), a `host` for each
row of the network report (one list, `connections::hosts`, so the report
and the graph never disagree), keyed by its connection and, where a
setting chooses one, the environment (`host senders.live`), so a changed
address reads as a change, not a new host, and a `lock_entry` for each line
of `jadpo.lock` under its package; `access_nodes`, a `principal` for each
kind of caller (using its entity and subject field), an
`authentication_method` for each sign-in method (using the settings it
reads), a `sign_in_provider` for each way `sign_in:` checks a person that
is built (`magic_link`, `passkey`), and a `generated_route` for each route
the runtime answers itself, keyed by its method and path and placed under
what generates it, from the one list the API record also reads
(`routes::generated`), each connection's webhook whether or not the app
declares the `webhooks` API, and health beside any API; and
`service_nodes`, a `config_field` for each setting, a `flag` for each
feature flag (using the enum it holds), the `locale_set application`,
and, beside any API, `rate_limit address` and `rate_limit
caller`, using the connection they are counted in; and an `oauth_scope`
for each scope `external_token:` declares, with a `scopes` edge to each
grant whose effect needs it. A `cache` node is an entity's record cache
(`graph::cache_nodes`, chunk Q9b), placed at its `caches:` under its
entity, holding its store and `keep:`, with a `uses` edge to its
connection.

Each site says whether it can pause (§2.5): an effect (a
store read or write, `emit`, an integration call, `clock.now`, a new
identity) or a call to an action, query or fixture, which the runtime
enters through its action boundary; the body says whether any site does.
Functions never pause (area 3). A construction's rules and its `attempt`'s
arms name rules by `jadpo_std::RuleKey`, which a broken rule carries too,
so nothing reads a rule back out of its text. Each variant records its
place among its enum's variants (`order`, printed in the manifest), which
sets order variants by. `typed_body` returns its body behind `Arc`, and the
graph query its graph, so a reader keeps a reference, never a copy.

**Identity.** A node's key is its kind and born name through the registry
(`action complete_todo`, `field Todo.title`), not qualified by domain, so
promotion to `shared/` keeps it (area 18, "Stable identity").
The registry's lines are a field of the project's salsa input, so a rename
it records re-keys exactly what it touches. Its digest is BLAKE3 over its canonical
form without positions or comments, so moving code changes neither. Sites
and branches are numbered per build in source order (area 18). Every node
records its project-relative file and byte range; the manifest prints
lines.

**Canonical JSON.** A dedicated writer rather than `serde_json`'s map
order: sorted keys, nodes sorted by key, edges as sorted lists, two-space
indent, LF, no floats or timestamps, a top-level `format` (area 18), its
schema in `jadpo help --json`.

**Diff.** One operation: match nodes by key, compare digests, then let each
kind classify its change into the decided kinds (`ApiChange`, `DataChange`,
`PolicyChange`, `DomainChange`, `PackageChange`, `ThresholdChange`), other
behaviour, and newly reachable nodes. Built so far: `DomainChange.created`
and `.renamed`; `PackageChange.operation_removed`, `.operation_changed`
and `.failure_added` for an operation something other than a test calls,
`.host_changed` for a host's address changed or one added to a connection
the app already had, `.service_image` for a service's image new or
changed, `.credential_changed` for a connection's credential scheme, and
`.git_source` for a package newly locked from a git repository whose lock
entry names no own source; `PolicyChange.principal_added`,
`.principal_changed`, `.sign_in_method_added` and `.sign_in_added`. A new
connection's hosts are `NetworkChange.host_added` (area 18, 2026-10-30),
and an entry of `packages:`'s `own_sources:` added or widened is
`PolicyChange.own_source_added`, which the record comparison below gives.
A lock entry's `own_source` (`ownSource` in the manifest) is the entry its
repository is under, read by `jadpo_check::own_sources`, which fails
closed: by exact host and whole path parts, with an address it can't tell
apart from someone else's under nothing (area 11, "Installing safely").
This graph diff runs in tests.

**Contact details and names need no mark** (chunks A20 and A21, area 15). `Email` is in
`contact::PERSONAL`, and `ai_personal::builtin_category` reads a built-in type's
category where `deep` and `shallow` walk, so every check that follows a standard
type that is personal data follows it. `ai_personal::counts_as_marked` is what
erasure adds to `personal:` for what it clears, the types in
`ai_personal::CLEARED_WITH_NO_MARK`, and `counted_as_marked` says what one is in a
refusal; `persons::personal_problems` still reads only `personal:`. `personal_data::sent` names a standard type with a field of
that type at the same exit, through `Holding::of_types`.

**What a first record holds** (chunk A15, area 18). `acceptances::first::notice_list`
runs the record comparisons against an empty before side while nothing compares
them, keeping the kinds that are a decision even as a project's first, adds each
public write read from today's access record (an action's through
`policy::reach::writes`, which follows its calls), each entity whose personal data
anyone may read (`first::public_reads`, chunk A20, by `compare::public_reads` and
`ai_personal::field_holding`) and each connection
`provider_erasure::unerased` lists, and drops what is judged anyway or a reasoned
acceptance names. `jadpo check` shows them through `check::notice_blocks` once it
otherwise passes, with `notice_list` in its `--json`, and `approval::Report` leads
with them; `approval::first_report` is the report of them alone when there is no
before side to build.

**The approval report** (chunk V2, areas 17 and 18) builds the base: `jadpo
approval` reads the commit through `git cat-file --batch` into an in-memory
file set (`jadpo_db::FileSet`, loaded by `load_files`, §2.2, "Loading"),
checks it with the same compiler and keeps its manifest, its declines and its
personal-data report in `build/before/<commit>/`, used again while this
compiler wrote them: its version and the size and modification time of
its binary, since two `jadpo`s of one version can build differently.
`jadpo_check::approval` then reads both sides as manifests, the graph's
canonical JSON, rather than as `Graph`s, since a kept manifest is all the
before side has: it compares their nodes and edges for the source, the
newly reachable callables and the other behaviour, and walks today's edges
(else the before side's, for something gone) for each decision's path. The
decisions themselves are `acceptances::needs`, the same list `check` judges,
each carrying its plain words and the callers it lets in from where its
record is read.

**The review page** (chunk U1, area 17, "The web view") is
`jadpo-cli`'s `review_page`. `jadpo approval` writes it beside the report
from the report's JSON, which now carries `graph`
(`jadpo_check::approval::graph`): each node a changed declaration, a
decision's path or newly reached code touches, with one step around each,
its edges and what the change did to them, and each path step's, source
change's and newly reached declaration's key. The page carries that JSON,
the report's other parts with the terminal's counts, and the source of
each file the report names, read from disk and, for the base, through
`before::texts_at`'s `git cat-file --batch`, within a budget. Its style and
script (`review_page/page.css`, `request.js`, `route.js` and `page.js`) are
inline, pinned by SHA-256 in its policy with Trusted Types, and the data's
`<`, `>`, `&` and line separators are escaped. `request.js`, what the copy
button may copy, and `route.js`, which lays the flow chart's lines in the
gutters between its columns and the gaps between its declarations, have
their own tests in Node (`request.test.mjs`, and `route.test.mjs`, which
checks that no line passes over a declaration across random charts), and
the page's script starts with both, which the Rust tests check. A source with
errors writes the page from its diagnostics instead and removes the
report an earlier run left.

**`jadpo review <pr>`** (chunk U2, area 17, "Reviewing a pull request") is
`jadpo-cli`'s `review`. It runs in the installed `jadpo`, whatever the
checkout names, as `jadpo toolchain` does. git fetches
`refs/pull/<number>/head`, and `merge` beside it, whose first parent is the
tip of the branch the host merges into, so no host's API and no token of
Jadpo's is needed. `launcher::reporting` then finds the release the merge
base's `app.jadpo` and `jadpo.lock` ask for, by the same rules as any
command, and that binary runs `jadpo approval --before
jadpo/review/<number>/base` in the worktree. Since a release refuses a
project naming another line, the worktree's `jadpo:` and pin name the
release's while it runs and are put back after. `review_page::reviewing`
takes the data out of the page that release wrote, adds `pull_request`, and
draws it with this `jadpo`'s own page, so a later page must go on reading
data of `schema` 1. Every git it runs, and every one the release runs, has
`core.hooksPath`, `core.symlinks`, `core.fsmonitor` and each `filter.*`
overridden, through `GIT_CONFIG_COUNT`. The lock's links are read by words
as well as by `parse_lock`, since the release that reads the lock may accept
a line this one refuses.

Records are never judged against the base (area 18, "Checking a
record"): a view Jadpo could have written that disagrees with the source
is out of date, whatever the base says, so `jadpo check` builds no base
for them.

**The registry commands** (chunk R5, area 11, "How the registry commands
work") are `jadpo-cli`'s `registry` (asking the protocol over `download`,
each answer held to the table's shapes; the log check; which release `update`
takes), `install` (where a release from the registry joins `add` and `update`
at the same `verify`), `package_search`, `package_audit`, `package_publish` and
`package_preview`. `jadpo_check::release::reached` follows the graph's calls,
uses and raises from the app's own code, and `type_shape` reduces a type as a
fingerprint does. Tests run them against `jadpo-registry`'s local registry, and
a stand-in in front of it that changes its answers.

**The TypeScript client** (chunk F4, area 7, "A TypeScript client") is
`jadpo-cli`'s `client_ts`. It reads one API's OpenAPI document through
`package_app::folder_api` or `served_document`, as `jadpo package add` does,
and names operations with `package_import::openapi::client_operations`, the
importer's own names. `client_ts::emit` writes `index.js`, `index.d.ts`,
`package.json`, `failures/<locale>.json` and `jadpo-client.json` from the
document; `runtime.js` and `runtime.d.ts` are fixed files compiled in with
`include_str!`, one per release, numbered by `PROTOCOL`. `jadpo check`'s
`across_apps` runs `client_ts::in_repository`, which finds each
`jadpo-client.json` git lists, compares its digests, and writes the client
again in memory to say whether it is out of date. Tests are
`crates/jadpo-cli/tests/client_ts.rs`: the market fixture's golden copy and
its injected-fetch test on Node and Bun, and the golden todo's web client
against `jadpo dev`; `cross_origin.rs` runs the client in Chrome with a
browser session, and `benchmarks/harness/check_web_client.py` checks the
types in the gate's `lint` group.

**Suggestions from the registry** (chunk R8, area 14, "Functions that
already exist") are `jadpo_check::suggest::functions`: `own_functions`
works out each own function's and action's source fingerprint with
`release::digest_of`, as `verify` does, and `prefixes` gives what is sent.
`jadpo-cli`'s `suggestions` asks `POST fingerprints/query` through
`registry::Client::ask_if_served`, a thousand prefixes a request, and hands
the answer to `suggest::scan`; the `function` signal reads `OPERATIONS`.
Tests run against the local registry, which answers each prefix's bucket
from `LocalRegistry::fingerprint`.

**A package's publisher** (chunk G6, area 11, "Names and publishers") is read
by `jadpo_check::packages`, kept on the `Surface` (one line of its text, loose
to the version) and carried by `release::Facts`. `package::bar` adds the
`publisher` row: `check` leaves a package with none alone, and `verify` refuses
it, or one naming another handle than `--publisher`. `jadpo-verifier` passes a
request's `publisher` to both of its runs of `verify`, never to the run with the
release a package declares, which may not know the flag. `LocalRegistry::checked`
is the registry's own check, which R7 builds in the application: a repository's
earlier releases, and where the name it would take is released from.
`package_publish` shows that row as `publish.publisher_mismatch`, and
`registry::holds` compares the scope of the name asked for with the surface.

**What a release shows** (chunk R3, area 11) is worked out by
`jadpo_check::release`, not held in the graph, since it describes a package's
release rather than an app. `facts` reads the surface,
`surface::all_operations` (every resource's operations, public or not),
`personal_data::package_sends` and the candidates `types::type_problems`
finds. `surface_changes` and `personal_data_changes` compare a release with
the last. `fingerprints` digests `graph::similar::normalised`, the
similar-helper check's tokens, for each public declaration, and reduces each
callable's types through the graph for its `Shape`. `jadpo package check` and
`verify` are both `package::bar`, which writes in the one and compares in the
other, and `package_release::run_previous` runs the last release's examples
and tests in a scratch app beside the new code. The registry's `Facts` and
`ChangeEntry` are the same shapes: `jadpo-cli`'s tests check `verify --json`
against them.

**Removals** (chunk V3, areas 5 and 18) are worked out from the snapshots
alone: `jadpo_graph::migration::removals` compares a migration's snapshot with
the one before it, and `next_snapshot` keeps a table whose entity is gone,
flagged `retired`, without its references, as it keeps a retired column;
a system table nothing asks for it keeps as it is. `acceptances::data` turns
each removal into a `Need`, for a migration the before side's folder names
don't list, and `acceptances::data::unaccepted`, which reads no git, is what
`jadpo migrate apply`, `seed` and `dev` refuse on. A drop's statements run
last in its store's section, so a migration that stops elsewhere has lost
nothing, and its files are let go of after the trigger is made again, which
holds the table against writes until they commit; for a table there is no
trigger to touch, so it is locked first. `unexplained_removals` reads each
migration's SQL for a `DROP` its snapshots don't show, since only the latest
migration's SQL can be written again and compared. A deployable compares only
the stores it has a connection to, so a store left behind with retired tables
doesn't stop it starting.

**Acceptances** (chunk A8, area 18) don't build the base. `jadpo check`
reads the before side from git (`jadpo-cli`'s `before`): the default
branch from the remote at its merge base, the previous commit on the
default branch itself, or `--before`; `git ls-tree` lists the project's
domains and `git cat-file --batch` reads its records and `acceptances/`
there, into the project's `before` input (`jadpo_db::Before`). A project
git ignores, such as a test's under `target/`, isn't looked for.
`jadpo_check::acceptances` then compares those records with the ones
today's source writes, entry by entry: the API and event records for
`ApiChange` (each type's fields as sent, read or both, by what reaches
them from a route's input, output or failures), `access.jadpo_record`
for `PolicyChange` (its `own_source` lines read as empty when the before
side has no record), `network.jadpo_record` for `NetworkChange`,
`jadpo.lock` for `PackageChange.git_source` (read as empty when the before
side has none), the domain folders for
`DomainChange.created`. When the lock moved, the before side also reads the
app's source and the installed surfaces, and `acceptances::upgrades`
compares what the app wrote there with the packages now, matched with the
version ignored, for an upgrade's `PackageChange`s; `jadpo package update`
prints the same review from the tree. Each acceptance a change adds is
matched against that list; one the before side has is history, compared
byte for byte.
The acceptance rules don't stop `jadpo test` or `jadpo dev`, as records
out of date don't.

**Packages.** A package's index is always parsed, a resource file only when
the app calls into it. A checked package subgraph is cached on disk by
package digest and compiler version (`~/.cache/jadpo/packages/`), so an
unchanged package costs nothing after its first check (area 11). An
installed package's resources wait in the project's
`lazy` input until the app writes `<connection>.<resource>`, and the cache
holds the package files `jadpo check` found clean, which it then skips.

**The built-in `Matter` package.** The Matter types (area 19) are Jadpo
source generated from Matter 1.6's data model by
`crates/jadpo-std-data/tests/matter_model.rs`, committed in
`crates/jadpo-std-data/src/matter/jadpo/` with the Rust tables they come from
(`jadpo_std_data::matter`). `jadpo-db` holds them as an installed package
at `@jadpo/matter/`, a path no project can have: the controller's types in
`types.jadpo` written through `Matter`, each cluster's in its own folder
written through `Matter.<Cluster>`, as a package held in two versions is
written through its version. They wait in the `lazy` input until the app
writes `Matter.<Cluster>`, so an app that names no Matter type compiles
none; they need no `use` line, lock entry or index, and are never counted,
formatted or listed as the app's. The generator's test fails when the
committed source differs from what it writes.

### 2.4 Incremental engine

**Decision:** [salsa](https://github.com/salsa-rs/salsa) 0.28, pinned
exactly and confined to `jadpo-db` and `jadpo-check`. It gives early
cut-off (a recomputed result equal to the old one stops invalidation),
durability levels, and the cancellation the language server needs when a
keystroke arrives mid-check; rust-analyzer and Astral's ty run on it. Its
costs are heavy macros, breaking releases and
[cancellation by unwinding](https://docs.rs/salsa/latest/salsa/enum.Cancelled.html),
so the `jadpo` binary keeps `panic = "unwind"`. *Rejected:* a hand-rolled
per-module cache, as
[Gleam](https://gleam.run/news/v0.26-incremental-compilation-and-deno/)
keeps by modification time: enough for `check`, too coarse for the editor,
and invalidation is where hand-rolled caches go wrong.

| Query | Keyed by | Recomputed when |
|---|---|---|
| `parse` | file | its text changes |
| `item_tree` | file | its declarations or signatures change, not bodies |
| `symbols` | project | an item tree changes |
| `signature`, `type_def`, `name_facts`, `failure_info` (per-name lookups) | name | that name's entry in its project table changes |
| `typed_body` (resolved, typed, diagnostics) | callable | its file's text, or a name it reads, changes |
| `body_facts` (records it reads, creates, changes and deletes, fields set, calls, queries, session operations; no positions) | callable | what its typed body does past its own values changes; never for a comment |
| `import_problems` | file | its text, or the entry of a name it writes or imports, changes |
| `effects` | callable | its body or a callee's effects change |
| `entity_read`, `query_read` (model, positions, problems) | entity, query | its file's text, or a name it reads, changes |
| `entity_model`, `query_model`, `write_rules` (no positions) | entity, query | that model, or a model it reads, changes; never for a comment |
| `data_problems`, `query_problems` | file | a read of what the file declares changes |
| `schema`, `migration_problems` | project | any entity's or query's model changes |
| `identity`, `api_table` | project | `app.jadpo`'s or `authentication.jadpo`'s declarations change |
| `group_read` (model, positions, problems), `groups`, `group_names` | route group, project | the group's file, or a name it reads, changes |
| `route_at` (what a test's `request` reads of its route) | route, by label | that route's key, placeholders, input, output or need of a caller changes |
| `route_problems`, `table_problems`, `signin_problems`, `record_bodies`, `record_problems` | file, project | a group's model, the identity, or a type a route sends changes; the record waits on every route reading cleanly |
| `policy_read`, `membership_read` | entity | that entity's `policy:` or `membership:`, or a name it reads, changes |
| `entity_policy` (no positions) | entity | that entity's resolved policy changes; never for a comment |
| `root_read`, `root_policy`, `memberships`, `access`, `policy_clean` | project | root `policy { }`, or any entity's policy or membership, changes; `root_policy` holds no positions |
| `policy_problems`, `query_policy_problems` | file | a read of what the file declares, or the policy of an entity its queries read, changes |
| `hop_problems` | entity | its policy, or the policy of an entity another record's grant of its names, changes |
| `linking_fields` | link entity | any entity's policy changes (it reads `access`) |
| `linked_records` | link entity | any entity's policy changes (it reads `access`); what reads it runs again only when its answer changes |
| `grant_conditions` | entity | its policy's `when:` entries, or where they are written, change |
| `acts_of` | action, by name | the `body_facts` of its declarations change |
| `reach_problems` | file | its route groups, the `acts_of` of an action they reach, or the policy of an entity they reach, changes |
| `flow_summary` (what flows to its result and its outputs, by parameter; no positions) | callable | its typed body, a callee's summary, or the policy of an entity it reaches, changes; calls that go round are a cycle, solved by fixpoint iteration |
| `flow_problems` | file | its bodies, a summary they call, or the policy of an entity they reach, changes |
| `client_fields` | failure | that failure's `client:` block changes |
| `graph`, `diagnostics` | project, file | anything above; assembly only |

The plan (SQL, codecs, sites; `Plan::build` in `jadpo-plan`) is not a
query: it is built whole from these results each time a run needs it
(see "The plan is built whole" below).

**Per-name lookups.** The project tables (symbols, types,
signatures, failures, who uses what) are rebuilt whenever any declaration
changes, which is cheap; nothing that checks a file reads them whole.
Each check reads them through per-name queries that copy one name's entry
out, so when a table is rebuilt and the entry comes out equal, salsa's
early cut-off stops there and the check depends only on the names it reads.
Suggestions on a mistake ("did you mean") read a table whole, so only code
that already found a mistake depends on every name. The naming rules
never compare every pair of declarations. The scale test
(`crates/jadpo-check/tests/scale.rs`, a generated project of some 2,400
files) asserts what each edit rechecks, not the times: a rule on a type
one file uses rechecks that file; an uncalled function's signature
rechecks its own file; a new file nothing reads checks only itself; a body
edit, a rule on a type one file uses and a new file each recheck one
file's imports, and a rule on a type every file imports rechecks the
imports of its own file only, since its entry in the name table doesn't
change.

**Entities and queries by name.** Areas 5 and 6 are read
the same way. `entity_read` and `query_read` read one declaration, by
name, into its model and its problems; `entity_model` and `query_model`
copy the model out, and the model holds no positions (where each part is
written is kept beside it, for the problems), so a comment or a blank
line changes the read but not the model, and early cut-off stops there.
Each file's `data_problems` and `query_problems` collect the problems of
what it declares. What crosses entities (references to another store,
cycles of required references, the references a delete reaches) is
worked out from the models (`entity_links`, read per entity through
`links_of`), and the graph's parts, the one-store rule, the write rules
and the migration check read the models by name too. The schema, the
migration check and the plan read every model, so only a change to a
model reruns them. Each file's one-store check reads its own actions'
entries, not the whole table of what each action writes. In the scale
test's 100 entities, each with a query and an action creating its
records: a comment above an entity or a query rechecks its own file only;
a rule on one of an entity's fields rechecks the three files that name the
entity (it, its query and the action that creates it, whose signatures
read its fields), the one body that writes it, its write rules and the
schema; a body edit in an action that writes rechecks its own file; a new
file nothing reads is the only one checked. The test asserts the counts.

**Readers chosen per record (chunk F6).** A grant entry is one of
`jadpo_check::policy::Grant`'s kinds, two of them depending on the record
beyond who the caller is: `Grant::When` wraps an entry with the condition
its `when:` reads, through the lifecycle's condition reader in grant mode,
and `Grant::Through` names another entity's effect and the `Hop` to it, a
reference the record holds or a link entity's two references. Resolving
an entry never reads another entity's policy, so two entities naming each
other's grants don't read in a circle; `hop_problems` reads the far policy
after, for `policy.grant_chained`. The fields a `when:` tests and a hop's
reference are fixed as a user field is, with a reason of their own
(`EntityPolicy::decides`), and a link entity's references through
`linking_fields`. The proofs keep a `when:` with its grant, so it proves
what the grant proves on that record and only who the caller is on any
other (`proof::caller_facts`); following a hop's reference proves the far
record's own list (`Fact::Passed`), and a link's record reached that way
proves the record it links. Route and background checks read the far
list through the hop (`Policies::reaching`). `jadpo-plan` writes a
`when:` as its condition beside the grant, over a row of the new values on
a create, and a hop as an `EXISTS` of the far record with its `visible:`
and grants inside and no second tenancy test (`jadpo_sql::policy::when`,
`of_new`, `record_where`); a new link record's statement also tests the
caller's `update` on the record it links (`Planner::links_updated`).

**Policy, routes and flow by name.** Areas 7 to 9's checks
read what they need the same way. What a body does past its own values
(the records it reads with `get`, creates, changes and deletes, the fields
each write sets, the queries, actions, fixtures and functions it calls
and its session operations) is one query per callable, `body_facts`,
holding no positions; isolation (`file_loading`), the one-store rule
(`store_reaches`), policy's reach (`acts_of`) and the lines the flow
check reads under `actions:` all build on it. Each entity's policy is read by name (`entity_policy`,
through the `Policies` view, which the proofs' `Prover` reads lazily, an
entity and a membership's roles at a time), so a check depends on the
entities it proves against, not on `access` whole. Each route group's
file checks its own routes (`reach_problems`, from the project-wide
`policy::reach::route_problems`). The flow check is a summary per action
and function (`flow_summary`), in terms of its parameters, which a caller
reads, and each file's problems walk that file's bodies (`flow_problems`).
Calls that go round (a function calling itself, or functions calling
each other) are a cycle of summaries, which salsa solves by fixpoint
iteration: a summary starts empty, each round is joined with the last, so
it only grows, and a part followed deeper than eight fields, which only a
recursive type gives, is widened to everything inside it, so the rounds
end. The summary a caller then reads holds everything that may flow
through the cycle, never less: `pick(first, second, swap)`, giving back
`second` only through its call to itself, gives back what it was passed
second (crates/jadpo-check/tests/policy.rs). A test body reads the route a
`request` names, by label (`route_at`), and the whole table only to list
the paths when there is none. A test file checks that its subject is
beside it by reading its subject's path alone. In the scale test's ten
entities with policies, each with a field only its owner reads, a query,
an action, a route group and two tests: a comment above an action that
writes a note checks its own file, its flow included, and nothing else; a
field's own policy on one entity rechecks the four files that read that
entity's policy (its own, its query's, the action creating its records
and its routes'); a route no test sends a request to rechecks no test
body; a route one test requests rechecks that test's body alone. The
test asserts the counts.

**The plan is built whole.** `Plan::build` is not incremental: each run
that executes the project (`jadpo test`, and each good save under
`--watch`) builds the plan again from the checker's memoised results
(the typed bodies, the graph, the models), numbering callables,
constants and type plans and decoding every site in one pass. Reusing an
unchanged callable's or entity's piece would need those numbers to stay
the same from one build to the next, since a decoded site names its
callee, constants and type plans by number: a plan relinked from
memoised pieces, in `jadpo-plan` and the interpreter that reads it. For
the scale test's project, after a body edit, building the plan costs about
half of checking, spread across its parts with none worth memoising
alone. It is worth revisiting if watch-mode timings show it.

Inputs carry durability: standard library and packages high, root files
medium, domain files low, so a keystroke never revalidates packages.
`jadpo lsp`, `jadpo dev` and `jadpo test --watch` keep one database for
their lifetime; `jadpo check` starts cold with only the package cache.
Affected tests are those that reach a node whose digest changed, by
reverse reachability over `calls`, `runs`, `reads`, `uses` and `covers`:
changing a type's rule re-runs the tests that reach code using the type.

**A kept database gives what a fresh one gives.** On each save `jadpo dev`
reads the project from disk as a cold start does and sets only the inputs
that came out different (`Loaded::catch_up`, `jadpo_db`), so a save its
watcher half saw, a file read while it was being written or a folder that
couldn't be read is put right by the next one. A package's resource the
app stops calling waits again, as it would after a cold start. A file that
leaves keeps its input for when its path returns, since salsa frees none;
once more than 64 have left, the project is loaded afresh. What a query
reads past its inputs (where a disk store's link leads) it reports to
salsa, which reads it again on each save.
Functions that call each other are solved from whichever an edit reaches
first, so each has its flow summary put in one form that doesn't depend on
which that was (`policy/flow/rounds.rs`).
`crates/jadpo-codegen/tests/kept_project.rs` makes long runs of seeded random
edits to real projects (syntax broken and repaired, code moved, names
changed across files, files added, moved and deleted) and after each one
compares the inputs, errors, graph, manifest, plan and generated code with
a fresh load's.

The check after a one-file edit, in millions of instructions (chunk 9.5):

| Edit | Golden todo, 46 files | Helpdesk, 117 files |
|---|---|---|
| None: the whole project from nothing | 219 | 731 |
| A comment above everything, or a body | 34 | 89 |
| A type's field | 42 | 144 |
| A declaration added or removed | 84 | 177 |

The rest of a save costs more than the check does. The API documents, the
database report and the comparison of the last two migrations are queries,
so a save that changes nothing they read keeps them. The query report reads
the same plan the app runs, and a deployable's plan is built a second time,
without the settings nothing it holds asks for, only when there are any.
The files, the plan and the build ids are worked out on each save: a plan
holds each file's text, which its reports quote, and each callable's lines,
so almost any edit changes it. A save of the kind above, over all of them,
takes 146 million instructions in the golden todo and 364 in helpdesk, 18%
fewer than before those were kept (chunk 9.5b).

Git is asked for the manifest's commit while the project is read and
checked (`stamp::Asked`), since starting its processes takes longer than
the check. Whether the project has a commit, which decides how a name's
change is read, is asked again only when `HEAD` is at another commit, which
is read from git's own files (`head`, `jadpo_db::load`); where they don't
plainly say, git is asked.

**Checking behind the editor.** `jadpo lsp` checks on a thread of its own,
on a second handle of the database, and goes on answering
(`jadpo_lsp::serve`). A request that reads what the check is working out
at that moment waits for that query alone: a hover or a definition for the
graph, some 3 to 6 ms after an edit to helpdesk and 32 when it is first
opened, on a busy machine. An edit stops the check that is running, by salsa's
cancellation, before it is made: what the check had finished stays
memoised and what it was part of the way through leaves nothing. Each
check carries the version it read, and only the current version's errors
are published. A request that needs every error (a code action, the hover
of a query or a typed hole) waits for the check, and is answered
`ContentModified` when an edit comes first.

**Watch mode.** `jadpo test --watch` (`jadpo_test::watch`)
keeps one database and compares each good check's node digests with the
last run's; reachability also climbs from a field, variant or site to what
holds it, since what uses a record uses its fields. A broken build runs
nothing and keeps the last run as the baseline, so the next good save runs
everything changed since. Saves are found by polling modification times
and sizes (every 40 ms, or ten times a look's cost) and gathered until the
files are quiet for 50 ms: no platform file-event API or dependency, and
the same on every file system. On a generated project of 230 files and
312 tests in 12 domains (`crates/jadpo-cli/tests/watch.rs`), saving a
library's first step rechecks that file's 10 bodies and resolves 1 file,
and reruns the 26 tests that reach it. The target is under a second from
the save on disk to the results written, poll and quiet period included;
the gate asserts the counts and a 1.25-second ceiling, the target plus
250 ms for a loaded CI machine.

The session keeps the last run's graph, shared rather than
copied, and `watch::follow` classifies every edge kind: followed backwards
where the source depends on the target (`calls`, `reads`, `writes`,
`emits`, `runs`, `raises`, `references`, `includes`, `uses`, `covers`), so
a change climbs to whatever reaches the source; attached forwards where the
source changes how the target behaves (`subscribes`, `maps`, `grants`,
`scopes`, `invalidates`, `provides`), so a changed or removed source counts
as a change to its target; and irrelevant (`reaches`). A changed subscriber
is thereby a change to its event, which reaches the actions that emit it
and their tests. The match names every kind, and a test runs each through
a small graph, so a kind added later can't be left out.

### 2.5 Executors

**One contract.** Both executors consume the graph's typed bodies plus
`jadpo-plan`, and every effect and standard-library operation goes through
one per-invocation context in `jadpo-runtime`:

| `Ctx` operation | Used for |
|---|---|
| `read`, `write` (plan, parameters) | Queries and entity operations; SQL, policy and lifecycle come from the plan |
| `emit(event)` | Outbox row in the action's transaction |
| `call(operation, input)` | Integration call with idempotency key, retries and failure mapping |
| `now`, `new_id`, `flag`, `config` | Effects with one source each, recorded for replay |
| `enter(callable, site)`, `leave` | Frames, and each body's region of its path |
| `branch(region, increment)`, `turn(region)`, `turned(region)`, `cut(region, site)` | Path numbers, kept for a test's record (§2.3, "Path numbers") |
| `fail(failure)`, `fault(kind, site)` | Failures and defects with their `.jadpo` place |
| `assertion_begin`, `record(site, value)`, `assertion_end` | A failed `assert`'s parts, recorded the same way by either executor |
| `effects::run(ctx, effects, effect, values)` | `clock.now`, `random`, `crypto` with its key, `json.read` and `json.write` with the plan's codec, and `emit` |
| `effects::call(ctx, call)` | Every call that leaves the process, through the capability seam (§2.6) |

**Operations with effects.** Everything a body does that
reads the invocation rather than only its values runs in one runtime
function, `jadpo_runtime::effects::run`, which both executors call, so
the interpreter keeps no copy and compiled code re-implements
none of it. The effect is named, never told by its source text:
`Effect::Now` for `clock.now`, which the graph lowers to its own
`Expr::Now` (a site that pauses); `Effect::Std { op, json }`
for the standard operations `effects::is_effect` names, which
`jadpo_value::run` refuses: `random`'s, from the invocation's random
bytes, kept on a recording's tape; `crypto`'s but `read_certificate`,
given the key ring its `key:` stands for, its random bytes (secret for
an encryption's nonce) and, for `verify_jwt` and `verify_totp`, its clock; and `json.read`, `json.write` and `verify_jwt`'s
`as:` claims, through the codec the plan numbers for their site (`json`).
`verify_jwt` checks against its `keys:` or its `secret:`
(`jadpo_value::jwt::Trusted`), a `SecretText`'s UTF-8 checking HS256
alone, and `verify_totp` reads its `TotpSecret`'s Base32 and works out the
three steps' codes around the clock's (chunk P10);
and `Effect::Emit { event }`, whose payload is written as its type's
contract JSON and kept, with its subscribers, in the running action's
outbox.

**A key as a value.** A `crypto` call's key reaches the runtime as one
opaque value, `Value::Key(jadpo_value::crypto::Key)`, the only value
that stands for a key; no number or text does. Where it comes from the
plan decides once, on the `key:` argument's site
(`Decoded::Key(Option<KeySource>)`): `KeySource::Setting(n)` for `key:
config.<name>`, which each executor passes as `Key::Setting(n)` without
reading the setting, and `KeySource::Field { name }` for a field whose
type is a key type, which each executor reads as it reads any field,
the field holding a `Key::Held`, and `KeySource::Local` for a `var` or a name
a `match` bound, read as any local is. `None` (anything else, which the checker refuses as
`type.mismatch`) is a defect at the call. `effects::crypto` builds the
operation's key ring from either: a setting's from the keys the program
started with (`effects::Keys`, read from the settings, with its
`_PREVIOUS`), a held key's from its own bytes, with no previous key, since a
key held as data rotates by being replaced; any other value in the key's
place is a defect. A key prints as `<key>`, has no JSON form, and orders after
every other kind (a setting's by number, then held keys in constant time), so
the canonical order stays total although code never compares one. A held key
is made by `crypto.new_key` from the invocation's secret random bytes, never
on a recording's tape, and leaves `jadpo_value::crypto` only as `seal_key`'s
sealed bytes, which `open_key` turns back into one (chunk P9).

**Sealed fields (chunk P9).** A field the data model marks sealed
(`FieldModel::sealed`: `encrypted: true`, a key type, a `TotpSecret` or a
`SecretText`) has one `bytea` column, recorded in the snapshot
(`Column::sealed`) because a `Bytes` field's type wouldn't show the change. A
write's parameter is `WriteSource::Sealed` and a read's column
`Column::Sealed`, both naming a `SealedForm` (a codec's JSON, a secret's text
or a key's bytes) and what the value is bound to, `table.column` by the names
they were born with, with the record's `id`. `read::Columns` adds the `id` to
any statement reading a sealed column, whatever its projection keeps, and a
create seals against the one identity it draws. `jadpo_runtime::sealed` is the
only code that seals or opens one; it uses the ring `Started::field_ring`
derives once from `application { field_encryption_key: }`, so a setting's own
key never serves two uses. A value that won't open is a defect naming the
column, never its bytes. `field_encryption.reseal`
(`ScheduleRun::Reseal`, `RuntimePlan::reseals`) moves rows sealed with the
previous key by their identity bytes, each batch one `UPDATE` comparing each
row's bytes, so a request that changed one since keeps its change, and
`sealed::standing` counts them for `jadpo config rotation`. A move sets no
`Generated.on_change` field, since nothing in the record changed; an action
holding the row across an outside call sees a concurrent change, as for any
write.

What effects need of the program comes as `Effects` (the plan's JSON
table with the program's validators and shapes, the events' numbers and
subscribers, and the settings), which the interpreter builds from its plan
and compiled code holds as statics, and the keys as the program
started with them, which the context reaches (`Ctx::started`). A refusal comes
back as `Refused::Broke` (a condition the call's `attempt` maps, with how
a report names it and, for `mismatch`, its `DecodeProblem`),
`Refused::Fault` or `Refused::Defect`, which the executor raises at its
site. `the_interpreter_runs_effects_only_through_the_runtime` holds the
interpreter to it: none of its sources may name what runs an effect (the
clock, random bytes, `crypto::run`, a key ring, the JSON reader, the
outbox), and each such name must still be the entry point's. An
outside call is another effect, run by `effects::call`,
asynchronous since it waits on the outside (§2.6, "The capability
seam"); the interpreter may not reach a driver (`.capability(`) of its
own either.

**The context's parts.** `Ctx`'s fields are private and
reached through methods. Its background-run state is one struct,
`Background` (the system and its tenant, the subscriber's delivery whose
handled record commits with the action, the chain and the trace, the
work left for after the response, and the events kept), which the
runner and the boundary set through `Ctx::background_mut`; its
capabilities another, `Capabilities` (the host, through which its stores,
passkey ceremonies and random bytes are reached, the identities made from
them and the recording tape), reached through `Ctx::capabilities` and the
methods that draw on them (`random_bytes`, `secret_random_bytes`,
`new_id`, `transaction`); it also keeps the log of the
invocation's outside calls and what a recording keeps of their answers
(§2.6, "The capability seam"). The action boundary's own state is
`boundary::Boundary`, read and written field by field only in
`boundary.rs`; the runner's batches use its methods. The request's own state (its caller, client address, deadline
and a test's settings), the frames and the assertion being recorded stay
on `Ctx`.

The runtime, not the executor, owns the action boundary: it opens the
transaction at the first store operation (and again after an outside call
closed what the action had only read; §2.6), runs the
body (a closure either executor supplies), reruns it on a concurrent
change within the budget (area 6), commits, then leaves the outbox for
the runner (§2.6) and clears caches. Limits
(recursion depth, events per action, event size, chain depth) are runtime
constants. Only control flow and value representation differ between the
executors, so divergence can only come from those.

`jadpo_runtime::action` runs an `ActionBody` either
executor supplies, inside the running action's boundary when there is one
(an action another action calls joins its transaction, area 1), otherwise
in a boundary of its own, one per action or fixture a test calls (a fixture
is a test-only action, area 13). The transaction begins at the body's first
store operation (`Ctx::transaction`); a concurrent change runs the whole
body again, up to `RERUN_ATTEMPTS` (3) times, then fails `unavailable`; a
body that fails rolls back; and what it emitted is delivered only after it
commits. The second of area 6's budget isn't built: the boundary counts
attempts only. Once it commits, what its writes may have changed in a
cache is cleared before the response goes (`boundary::cleared`, the
`WritePlan::clears` each write it ran gathered; caches, below). An action called inside another whose failure the caller
handles (`ActionBody::caught`: the call is an outcome `match`'s subject or
an `assert … fails`'s) runs inside a savepoint: when it fails, the
transaction returns to it, undoing its writes, a refused statement among
them, and its events; when it began the transaction itself, the
transaction is rolled back and the caller's next store operation begins
another. A savepoint per refusable write alone would keep a failed
action's earlier writes.

The boundary begins its transaction at the isolation level
the body names (`ActionBody::isolation`), which both executors take from
the plan: an action or fixture that loads no record, itself or through any
action it calls, runs at read committed, and every other at repeatable
read (area 6, "Counters and other one-step updates"). `jadpo-check` decides
it: each file's actions and fixtures are read once from what their bodies
do, without positions (`file_loading`, from `body_facts`:
whether one reads a record with
`get` or a query, is handed one in a parameter, writes one back rather than
by `id`, or runs a transition whose `when:` can refuse a visible record,
and which actions and fixtures it calls), and the project's decision closes
that over the calls (`isolation`), as `written_stores` does for stores. The
graph carries it on each action and fixture node, the manifest writes it as
`isolation`, and `CallablePlan::isolation` hands it to the executors, so
the interpreter and compiled code begin the same transaction. An action
called inside another joins its boundary at the caller's level, which
already counts the callee; a read or write run outside any action (a test's
own read, or a route's display read) runs at repeatable read, since a
read loads what it reads and its includes need one snapshot, which the
runtime's store entry point decides.

**Interpreter.** Functions are pure (area 3) and run synchronously. Only
actions, queries and tests are `async`, and the checker knows which
expressions can suspend, so only those frames are boxed futures
(`Box::pin`, allowed for recursive `async fn` since
[Rust 1.77](https://blog.rust-lang.org/2024/03/21/Rust-1.77.0/)). Values
are an `Rc`-shared `Value` enum, read and written by codecs driven by the
same type plans the generator uses. It runs on `jadpo-host-native`, so
`dev` and `test` exercise the real HTTP, driver and outbox code.
*Rejected:* compiling to bytecode first; a tree walker over checked bodies
is fast enough when the real cost is I/O.

`jadpo-interp`'s `Program::load` reads
a project that checked without errors (each callable's typed body, the
graph's types, fields, variants and failures, and the places of every
site), and `Program::call` runs one callable with argument values,
synchronously, giving its value, the declared failure that left it, a
fault, or a test's failed assertion. Operators and the standard library
run through `jadpo-value`'s one implementation: arithmetic is checked, so
overflow is the `int_overflow` or `decimal_overflow` fault; `Int` `/`
drops the remainder; a `Decimal` `/` is exact to 18 places past its
operands and, like any computed decimal, is rounded half to even where a
type with a fixed `scale` stores it (the scaled dividend is
worked out as wide as it needs, so large operands keep all 18 places, and
a quotient is `decimal_overflow` only when it is itself past 38 digits or
38 places; decimals compare exactly whatever their scales, through the one
comparison `jadpo-std` gives the checker's bounds too); constructions run their rules only
where the checker couldn't prove them from the declared ranges and the
conditions around them, and a broken one becomes the
failure its arm names, or `invalid:`'s (a validated built-in type's own
check, such as `Email`'s, is the `format` rule); an object literal never
fails. An outcome `match` and `assert … fails` work out their call's
arguments first, so only the call's own failures reach their arms. An
effect that isn't built ends in the `not_built_yet` fault where it is
reached. A lifecycle's transitions lower to the same `Write` node as
`create`, `update` and `delete`, with the transition's key, and
`clock.now` in an action reads the invocation's clock (`Ctx::now`), the
one generated fields and a query's `clock.now` read.

One walker runs every body
(`jadpo_interp`'s machine): it keeps its own stacks of tasks, values and
activations instead of recursing on Rust's, so it can stop at any site the
typed body says pauses and carry on from exactly there. Functions run on it
synchronously; a call to an action or fixture hands back to a small async
driver, which enters the runtime's action boundary with the callee's body,
run on a fresh machine, and resumes the caller with the result. Only that
nested call's future is boxed, so a body that never pauses allocates none,
and a recursion reaches the depth limit without growing the thread's stack
(only an inline function inside a collection operation recurses on it, so
`on_large_stack` gives 64 MiB). The context is handed to each step and
never kept. Everything the walk needs besides control flow comes from
`jadpo-plan`: callables numbered with their labels, files and lines; every
site decoded once (a literal's constant, a call's callee, the shape and
slots a build fills, the failure a `reject` or an arm raises, where a
report hangs the site's value); type plans with declared field order,
validator chains, field defaults, set and list kinds and each variant's
place; and failure shapes with their sections. `Prepared` (the plan, its
validators compiled and the frame table) is shared by every thread behind
`Arc`; a `Program` is one thread's view, with the plan's constants and
shapes decoded into `Rc` values, and `Program::codec` builds a value of a
type from its parts the way a body does. Sets and maps keep the one
canonical order area 2 decides ("Set order"), which is `Value`'s `Ord` in
`jadpo-value`: by value, numbers numerically, text by code point, variants
in declared order, objects and tagged unions field by field.

A site that pauses names its target: a callable, a
query's plan, an entity's `get` or a write's plan. A
write (one typed `Write` node for `create`, `update` and `delete`) works
out its inputs first, in the order its plan lists them (its record, then
the values its block gives, each kept the way its field's type keeps it),
then pauses. The runtime has one entry point for both,
`jadpo_runtime::store(ctx, StoreOp::Read | StoreOp::Write, failures,
args, site)`: inside the running action's transaction, or, called outside
any action (by a test, or by a route's display read), in a boundary of
its own, as a one-statement action. It gives back `Stored::Value` (what
it read, or the record written), `Stored::Failed` (the failure the plan
names when a read for exactly one record finds none, `missing:` or
`<Entity>NotFound` for `get`, or a write by `id` finds no record, its
fields from the arguments; a reference's not-found failure with the
store's refusal as its cause; `unavailable` or an invalid cursor),
`Stored::Conflict { arm, cause }` (a refusal the site's `conflict:` arm
maps), or `Stored::Fault`. The executor is left the arm dispatch: it
raises the arm's failure, working out that arm's fields only then, with
the store's refusal as its internal cause.

**Code generation.** `quote!` into a `syn` tree, printed with
[prettyplease](https://github.com/dtolnay/prettyplease): deterministic,
never fails to format, about twenty times faster than rustfmt, and
readable when the executors differ. One module per domain; each route's
codecs generated from the type plan ("A typed per-route entry" below);
functions as `fn`; actions, fixtures, tests and seeds as
`async fn(&mut Ctx, &Program, …)`;
checked arithmetic that returns a fault, never panics. *Rejected:* string templates, whose malformed output
only rustc catches.

**Keeping rustc time down.** The runtime crates are compiled once per
Jadpo version, target and locale set and cached, so a build compiles
only the thin application crate. `jadpo build` compiles every project's deployables into
cargo targets shared by them all, in `jadpo/builds/<version>-<copy>/`
of the user's cache folder (`$XDG_CACHE_HOME`, else `~/.cache`, where
the package cache is; the project's `build/rust/cache/` with neither),
`<copy>` a digest of where the running `jadpo` is, so two copies of
Jadpo of one version never share one, and one copy keeps its target
however often it is rebuilt. A copy that is upgraded, moved or removed
leaves its target, about 2 GB, so each build that succeeds removes those,
and their source in `jadpo/runtime/`, that no build has used for 14 days;
`<version>-<copy>.lock` beside each says when it last was, and is held
while a build uses it. Its `locales/<digest>/` holds the
CLDR data a locale set carries, named by a digest of the exported
files, written under another name and renamed into place, so no build
reads it half written and identical sets share it. Each build verifies the
expected exported files, not only the directory's name: a restored or
pruned cache may keep an empty digest directory. Verification and repair hold a
per-digest filesystem lock (`locales/.<digest>.lock`); incomplete or corrupt
entries are written under a unique staging name and published whole, while
complete entries are untouched. Export and cargo run outside that lock.
This recovers the empty directories left by the pinned CI cache action's
[recursive target cleanup](https://github.com/Swatinem/rust-cache/blob/6323deb102c322ba6fcbdcafc7e3dddab59af2b6/src/cleanup.ts#L9-L33),
without clearing valid build artifacts or changing cache keys. Its
`targets/<host>-<locales>[-<overrides>]/` is a cargo target for each
host (`native`, `wasm`), locale data and set of cargo's
`CARGO_PROFILE_RELEASE_*` overrides (the gate builds its test
deployables without link-time optimisation): ICU4X's data crates read
the data through `ICU4X_DATA_DIR`, whose change cargo rebuilds them and
everything above them for, so two sets in one target would undo each
other's build, as two profiles would. A workspace's own paths reach
rustc relative to it, and the cache, the runtime's source and cargo's
home are remapped alike for every project, so the shared units are the
same for each and the checkout's path never reaches a binary. A
native binary still holds some machine paths that the remapping doesn't
reach (cargo's registry, the cache's target folder, the toolchain's
libraries); removing them is not built yet. A build holds the
target's lock (`jadpo-build.lock`) from `cargo update` until it has
copied what it built into its workspace: cargo's own lock keeps two
builds from writing at once, not a second from replacing the first's
binary before it is copied out. Cargo names a path package's unit by
its name and its path within its workspace, so two projects'
deployables of one name build the same units; the target records the
workspace that last built each deployable name
(`jadpo-built-by/<name>`), and a build from another marks its own
files changed first, since cargo, going by the files' times, would
otherwise take the other project's program as up to date. Nothing
prunes the cache yet; deleting it costs a rebuild. The tests build into
one cache, `target/jadpo-compiled/cache/`, so the four Workers
scenarios compile the runtime once, and wasm-bindgen's library and the
gzip that sizes a module are optimised in test builds (the root
`Cargo.toml`). *Rejected:* one target for every locale set or profile,
for the rebuilds above; a version for each project's packages, which
would keep their units apart without marking files, but would make what
a build gives depend on the folder it is built in, against reproducible
builds (§2.8); and a target in each project, which made every app's
first build a cold release build. Generated code has no generics, because monomorphised
copies drive the LLVM IR rustc must optimise
([compile-time guide](https://nnethercote.github.io/perf-book/compile-times.html)).
Tests run interpreted; compiled builds happen only in the differential
run (dev profile) and for deployment (release). The differential run
compiles every corpus project as a module of one crate: one rustc
invocation for the corpus.

**The plan compiled code holds.** Everything the runtime reads of a program besides its
callables' bodies is one owned value, `jadpo_std::RuntimePlan`: the
validator, shape and failure plans, the JSON table, the route table with
its codecs, the settings, subscribers, batches, schedules, purges, the
connections table (§2.6), providers' operations, `ai:`,
prompts, each callable's number by its identity key but a test's
(`RuntimePlan::callables`), and, with the `testing` feature,
its dev and test section (§2.6, "The `testing` feature"). `jadpo-plan`
builds it as a section of its plan (`Plan::runtime`, the type table's
numbered plans moved into it as the plan is finished), and an executor
hands the runtime a view of it, `jadpo_runtime::Plan`, through
`Executor::plan`. Each thread loads it once (`jadpo_runtime::Loaded`):
its validators compiled once for the process and shared behind an `Arc`
(`Loaded::compile`, so a project's patterns are compiled once: natively
as it loads, on Workers when a value is first checked against one, since
every isolate loads its own), its shapes made per thread, since values
never cross threads (§2.6). The patterns written in the standard types
(phone and postal metadata, object parts) are compiled once too, and each
thread matches with a clone of its own, at most 128 of them (`jadpo-std`'s
`patterns`; chunk 9.6): about 7 MB a thread at most, beside up to 170 MB
of compiled patterns should phone numbers reach every region. The
interpreter's `Program` is such a thread, and reads its own validators
and shapes from the same `Loaded`. Compiled code holds the plan as a
constant in its canonical bytes (`RuntimePlan::encode`: a header naming
the Jadpo that wrote it, then the plan in `jadpo_std::canonical`, §2.1),
decodes it once as it starts (`RuntimePlan::decode`) and loads it on each
worker the same way; the site plans its generated code names (each read's, write's
and call's) are in the same plan ("Compiled code" below). The header is
`jadpo runtime plan <version>`, the version of the Jadpo whose compiler
wrote it: a plan is only ever read by the program it was compiled
into, built from that same Jadpo's runtime crates, so nothing else
guards compatibility, and a change to the plan's shape bumps no number
by hand.
The same project always gives the same bytes, and the bytes always read
back to an equal plan that writes them again: a test plans every page's
project and every teaching example, and plans each example twice from a
fresh database, so a plan holding anything in hash order would show
(`crates/jadpo-plan/tests/runtime_plan.rs`).

Reading those bytes takes little time but, on Workers, much code: V8
compiles each function of a module the first time a start calls it, so a
first decode costs what the decoder weighs and hardly what the plan does.
So the plan's types are written with serde and read by
`jadpo_std_derive::Decode`, whose reader (`jadpo_std::canonical`) keeps the
first refusal itself and gives blank values after it. A field is then one
call with nothing to check or to drop after it, and what a plan doesn't
hold isn't compiled. The whole plan is still read before a program starts,
and the reader's one way out is a `Result`, so a plan it refuses is
`plan_unreadable` at start and no part of it is ever used. Lists and maps
stop at the first refusal, reserve no more than 64 KB before their items
are read, and nesting stops at 256 levels. The derive refuses to compile a
type, or a `serde` attribute, it doesn't know how to read. The tests keep
serde's reader (`crates/jadpo-plan/tests/serde_reader.rs`) and hold the two
to one answer, an equal plan or the same refusal, for every example's and
benchmark's plan, those plans cut short, and thousands of seeded changes
to them. *Rejected:* generating the
plan as Rust literals, which multiplies the code rustc compiles for every
application against "Keeping rustc time down"; rebuilding it at start
from the project, which needs the compiler a deployable doesn't carry;
reading a section when it is first needed, which would find a spoiled one
in the middle of a request and make the first request pay for the rest;
a decoder driven by tables, which needs `unsafe` to fill a struct's fields
or a second tree of the plan to read them from; and serde's derive with a
smaller error, which still compiles over three times as much.

**Compiled code.**
`jadpo-codegen` writes a checked project as one Rust crate from its plan
(`jadpo_plan::Plan`: each callable's typed body and decoded sites, and
the runtime plan), its Rust built with `quote!`, parsed into a
`syn::File` and printed by prettyplease (`jadpo_codegen::generate`), so a
file that doesn't parse is the generator's error and never rustc's. The
crate is its `Cargo.toml`, a library depending on `jadpo-std`,
`jadpo-value` and `jadpo-runtime` only, by a path its caller gives, with a
`testing` feature turning on theirs; `plan.bin` and `plan-testing.bin`,
the runtime plan's bytes from `encode_deployable` and `encode`, held as
`const PLAN: &[u8] = include_bytes!(…)`, the second under `testing`;
`src/lib.rs`, with the frame table (each callable's label, file and line,
and each site's line, start, end and anchor: plain data in a `const`
array, "Frames" below), the callables by number (a `match` giving each
one's function, tests, fixtures and seeds under `testing`) and
`program()`; a module per domain (`domains/<domain>/`), per other top
folder (`shared/`, `tests/`) and `app` for the root's files; and
`entries`, each route's typed entry ("A typed per-route
entry" below). Each
callable is a function named by its number and label,
`c3_action_make_thing`: a function, a library function and a constant's
body a plain `fn(&mut Ctx, &Program, Value…) -> Ran`, and an action,
fixture, test or seed an `async fn` of the same shape, every value the
interpreter's `jadpo_value::Value` (why not a struct per type: "A typed
per-route entry" below). A program decodes its plan once per process, on
the first thread that asks, and loads it on each thread as the
interpreter does
(`Loaded::sharing`: validators compiled once, shapes and constants per
thread).

Generated code holds control flow and numbers; everything else goes
through the entry points the interpreter uses (§2.6, "The start-up state
and the runtime's plan"): `Ctx` for frames, faults, failures and an
assertion's parts, `store` for reads and writes, `action` for the
boundary, `effects::run`, `http::route_test`, `call_as` and
`test_steps::after_step`. What every compiled program shares is
`jadpo_runtime::compiled`: `Program`, the compiled `Executor`; the action
body it gives the boundary, its isolation, gate, outbox and record read
from the plan; `invoke`, a call by number, through the boundary for an
action or fixture, its future boxed so a body that calls itself through
an action has a size; `Stop`, what ends a body early (a failure, a fault,
an assertion, a broken rule for an `attempt`, a refusal for a `conflict:`
arm); and a function per kind of site (`binary`, `truth`, `field`,
`given` and `build`, `kept`, `query`, `get`, `write`, `request`,
`setting`, `now`, `failure` and `raised`, `assert_true`,
`assert_compare` and `assertion_end`, `enter` and `left`, `step`;
`construct`, `mapped`, `broke` and `rule_arm` for an
`attempt`, `is_variant` and `items` for a `match` arm and a `for`,
`standard` and `standard_each`, `emit`, `sent_emails` and
`assert_fails`; `caller`, `session`, `batch`, `advance`
and `schedule`; `translate`, `render_prompt`, `escape`,
`files`, `provider`, `provider_maps` and `mapped_code`, `ai`, `package`,
`fake`, `ai_fake`, `ai_requests` and `operation_requests`), each turning what the runtime or `jadpo-value` gives
into the stop the interpreter's walker raises at the same site, with the
same words. The operators are one implementation both executors call,
`jadpo_runtime::operators::operate`, and so is the standard library:
every standard operation goes through `jadpo_runtime::effects::standard`,
which runs one with effects as `effects::run` does and any
other through `jadpo_value::run` with the plan's locales, an inline
function a closure it calls per item, its values kept from an assertion's
report; the test that holds the interpreter to `effects::run` holds it to
this entry point too (`jadpo_value::run` may not appear in its sources).
So are area 8's operations and area 12's batches:
`jadpo_runtime::http::session` runs `sessions.*`, a token's or a key's
operation, magic links' and a test's passkeys', `http::caller_from` makes
a caller from its record (`Principal.user(user)`), and `batches::call`
starts a run (`batches.each` and a file helper's read or write), reads it
or cancels it, each giving a store's refusal as the failure it raised;
the interpreter keeps no copies, and
`the_interpreter_runs_identity_and_batches_only_through_the_runtime`
holds it to that. So are a body's sites of areas 10,
11, 16 and 21: `jadpo_runtime::calls` has one entry point each, giving a
`Called` (a value, a condition for the `attempt`, a failure or a fault)
that each executor turns into its stop: `translate` (a
`translations.<message>` call, and an email template's wordings),
`render_prompt`, `escape` (a value an email's HTML template writes out),
`files` (a store's `put` and `read`), `provider` (a provider package's
operation, its package's functions run by the executor), `ai`
(`ai.generate`, `ai.stream`, `ai.embed` and `ai.embed_all`, by the site the
plan decodes, `calls::Asked`), and with the `testing` feature `fake` (a
test's `fakes:`), `ai_fake` (its `fakes: { ai: }`, a recording's answer
among them), `ai_requests` and `operation_requests` (a provider fake's `.requests`). An `attempt` over a provider's operation or
a package's action maps a failure of the operation's, its package's or
`timed_out` by its code (`calls::provider_maps`, and `calls::mapped`,
which faults on one no arm maps); compiled code writes that arm into the
`attempt`'s `match`, the package action's failures listed from its body,
and calls a package's action through the connection named
(`compiled::package`, `Ctx::enter_package`). The interpreter keeps no
copies, and
`the_interpreter_runs_translations_providers_files_and_models_only_through_the_runtime`
holds it to that. `clock.advance` is `test_steps::advance_clock`, a step
after which what came due is delivered, and a test's `<schedule>.run()`
its action invoked as the system between `schedules::test_run` and
`test_run_ended`, as the interpreter has it. A file helper's write's row, the inline function the runner works out per item, apart
from its action's body, is a function of its own in its action's module
(`row<callable>_<site>`), every local of the action declared and those
the run saved set by number (`batches::row_locals`, which the interpreter
uses too), reached by its callable and site through the crate's `row`
table (`Code::row`), which the compiled `Executor::row` runs in a frame of
its action.
An `attempt`'s arm is found by `jadpo_std::arm_for`, which the checker's
`RuleArm` uses too. None of it is generic, so a generated crate
monomorphises nothing of the runtime's.

What compiled code reads of the plan besides the frame table joins the
runtime plan: `RuntimePlan::sites` (`jadpo_std::compiled::SitesPlan`:
every constant, each query's and entity `get`'s read, each write site's
plan, and each outside call's site, a provider operation's,
`ai.generate`'s, `ai.stream`'s or `ai.embed`'s, numbered in callable and
site order, `Plan::call_number`), `RuntimePlan::actions` (what the
boundary needs of each action and fixture), the build id and the steps
key. The interpreter reads the same plans from the
compiler's `Plan`, built in the same pass. The application's locales
(`RuntimePlan::locales`, which the compiler's `Plan::locales` reads) and
translations (`RuntimePlan::translations`) are in the runtime plan too,
and the runtime's view of the plan carries them, the
locales and the outside calls' sites (`Plan::translations`, `locales` and
`calls`, whose first `ai.generate` of a prompt `Plan::generate_site` finds
for a test's scripted answer to it).

A body's sites are numbered as its typed body numbers them (§2.3), and
generated code passes those numbers, as literals, wherever the
interpreter passes its own: `Ctx::enter(callee, site)`, `fault`, `fail`,
`record` and `assertion_failed`, and the store's and the HTTP component's
site. So a fault, a failure or a failed assertion names the same frames,
and a record the same sites, whichever executor ran it. Arithmetic is
`operate` over `jadpo_value::ops`' checked operators: an overflow comes
back as a value and is raised as `int_overflow` or `decimal_overflow` at
the operator's site, never a panic.

A body is straight Rust: a local is a `Value` variable, an expression
that can stop is `?` on a `Ran`, an `if` a Rust `if` whose condition
`truth` reads, and `and` and `or` stop as soon as their answer is known.
An `assert` is a labelled block between `assertion_begin` and
`assertion_end`: a stop in its condition breaks out of the block, so the
recording always ends, and each value its condition works out, but a
literal, is recorded as the interpreter records it. An `attempt`'s construction and an
outcome `match`'s subject other than a call are labelled blocks too,
giving their `Ran` to a Rust `match` that raises the arm's failure (at
the construction's site, its fields worked out only then) or runs the
arm, and passes any other stop on; a call that is a subject has its
arguments' stops leave as anywhere else and only its own outcome caught,
an action through the boundary with `caught` set. The failure an arm
handles is a variable while the arm runs, which `propagate` passes on
and a `reject` inside it keeps as its cause. A value `match` is an `if`
chain over its patterns, a `for` a Rust loop over the items `items`
gives, a construction `construct`, checked only where the checker
couldn't prove its rules, and `assert … fails` `assert_fails` on what its
subject gave. An inline function is a closure `standard_each` calls per
item, setting its parameters, which are the callable's locals, and
working its body out with `?` going out of the closure, never to a label
outside it; a site that waits there is the interpreter's defect, which
the checker rules out. A `return` there (the checker allows one in a
`match` arm's block) or inside a labelled block leaves as a stop,
`Stop::Returned`, ending what it passes through as any stop does, and
the callable's end (`left`) gives its value, as the interpreter's
`return` unwinds to its frame's end. A call to a function
enters its frame, runs it and leaves the frame whatever it gave (`left`
turns a broken rule no `attempt` caught into the interpreter's defect at
the callee's entry); a call that pauses goes through `invoke`. In a test,
fixture or seed each call runs as the caller it passes, and after each
step of a test what it emitted is delivered (`step`), as in the
interpreter. A function's recursion runs on the thread's stack, to the
runtime's depth limit. Work that never waits looks at the request's
deadline every 4,096 calls, the interpreter's interval in tasks: an
`async` body gives the thread back there when a request is waiting on
one, and a function, which can't, stops with `deadline_exceeded` once it
has passed.

A function that reaches a password operation (`Op::runs_aside`), itself or
through one it calls, is written twice: as the plain `fn` that an inline
function, a policy and everything else that can't wait calls, and as an
`async fn`, `c12_function_signs_in_aside`, that a body that can wait calls
(`body::asides`). So an action gives its thread back for a password
wherever its code keeps the call (§2.6, "Passwords off the worker's
thread"). The interpreter needs no second form: its machine pauses there
(`Target::Aside`) when whoever runs it can wait.

What isn't compiled is refused by name: `generate` gives every
`Refusal` (the form, `` `for` ``, `` `list.count` ``, `` `Type(value)` ``,
and where it is written) rather than a crate that faults where a test
happens to reach it. `crates/jadpo-codegen/tests/corpus.rs` holds every
crate the generator writes over the corpus to parsing as Rust and to
refusing none; what it still refuses, a site that waits in a function, is
a body the checker refuses. Every corpus project and every teaching
example compiles.

The differential harness is `jadpo_test::compiled`:
`differential_all(projects, folder)` compiles each project into a
workspace kept at `folder`, all of them modules of one crate
(`compiled/`, named `jadpo-compiled`): `jadpo_codegen::module`
writes a project as `src/p<n>/`, by its place, its root `mod.rs` with its
plan's bytes beside it, and `jadpo_codegen::holding` the crate's manifest
and `src/lib.rs`, declaring each module and listing each `program` in
`PROGRAMS`; generated code names its callables from its project's root
(`super::<module>::<function>`), so a project reads the same as a crate
of its own or as a module. Beside it is `harness/`, one binary depending
on that crate and on `jadpo-test`, whose `main` hands `PROGRAMS` to
`compiled::harness`, with the repository's `Cargo.lock` and
`[profile.*]` tables copied in. It builds the harness with `cargo build
--offline` into a target folder of its own there, once, so the whole
corpus is one rustc invocation in the dev profile, and runs it on each
project in turn, a few at a time (`differential` does it for one). The
harness
(`compiled::harness`, given the program's place and the project's
folder) runs every test with records, seed 1, on the interpreter and
then on that compiled program (`jadpo_test::run_with` runs tests on any
executor), in one process and on one PostgreSQL server, and compares the
two runs (`jadpo_test::differential`), printing how many it compared and
how many passed, or the first line that differs with both sides; a
project with no tests compares none, its program still made. The batch
runs a test's steps start run between them, their pages, their
`each:` and `finished:` calls and an export's rows kept in the test's
record, so compiled code's runs are compared too. Its files
are written only when they change, a module of a project no longer
given is removed, and the folder is kept
(`target/jadpo-compiled/corpus/` in the gate), so the runtime crates and
`jadpo-test` are compiled once, and a later run with nothing changed
compiles nothing and one with any change compiles the corpus's crate
again and links the harness once. The gate's compiled step
(`crates/jadpo-cli/tests/compiled.rs`) runs every project of the corpus
that checks, the pages' and the teaching examples' (each example copied
whole, with its migrations, prompts, templates, recordings and lock), and
requires every one to compile and give the same records both ways, and
every teaching example's tests to pass both ways; beside them run a
project of its own whose `return` inside an inline function leaves its
function, and area 19's export with a test that starts it, run to its
end. A project whose
migrations need an extension the server lacks or has too old a version
of (`jadpo_test::compiled::Problem::Unserved`) is skipped on a
developer's machine, saying so, and fails under CI, whose image has them
all (`jadpo_test::skip_for_version`): example 22's pgvector 0.8 on a
server with 0.7. The corpus's crate starts as soon as the runtime
crates' metadata is ready and ends before `jadpo-check`, the longest of
the compiler crates `jadpo-test` needs. The gate runs it as a group
of its own, `compiled`, which CI runs as a job of its own (§2.7, "The
differential run").
*Rejected:* a crate per project, which starts
rustc once per project, each loading the runtime crates' metadata again, and
the harness's `main` in the corpus's crate, which would wait for all of
`jadpo-test` before rustc starts on the corpus, rather than building it
beside the compiler crates.

The first route is area 7's `todos` project: `POST /todos` creates a
record through an action and `GET /todos/{todo_id}` reads it through a
query, with three route tests on the page (created, read back by its id,
not found). They pass compiled and interpreted with the same records
(`crates/jadpo-cli/tests/compiled.rs`); a value the compiled action
writes, changed by hand, shows as the first row that differs.
*Rejected:* a runtime fault for a form not compiled (`not_built_yet`), so
a partly compiled project runs, which hides what is left until a test
reaches it; generated code doing what the runtime's site functions do at
each site, which multiplies what rustc compiles and gives two copies to
keep in step; the generated crate as a member of the repository's
workspace, which needs the root manifest changed for each project, or
built into the workspace's own target folder, where it waits on the
gate's clippy and wasm32 builds for cargo's lock; and loading compiled
code into the test's own process, which a separately compiled crate
can't share values with.

**Native accept and one rate-limit count.** A native server is an acceptor and one worker thread per core,
each worker a current-thread tokio runtime with its own handler, program,
stores and connections (§2.6, "Single-threaded by design"). The acceptor
is a thread of its own whose current-thread runtime awaits the listener,
so a connection is taken as it arrives rather than at the next poll, and
it hands each one, with its peer's address and its place under
`http::MAX_CONNECTIONS`, to the next worker in turn over that worker's
channel. A worker whose thread has ended is passed over, and with none
left the connection is closed. A connection, and every request on it,
stays on the worker it was handed to. *Rejected:* the worker its
peer's address hashes to, which puts every connection from one proxy or
balancer on one worker; each worker accepting from the listener itself
(`SO_REUSEPORT`), since Linux shares connections out by a hash of their
addresses and macOS not at all, so neither spreads one balancer's
connections; and a worker chosen by the fewest open connections, which
reads every worker's count on each accept to correct an imbalance the
deadline checks already bound (§2.6).

The workers share the rate-limit table and nothing else: one
`jadpo_runtime::RateLimits` per server, which `http::WorkerThread::host`
gives each worker's `NativeHost`, so a caller or an address has one
allowance a window whichever workers its requests reach. It is plain data
(keys, window starts, counts), behind one lock per shard, held only to
find and bump one counter and never across an await; values, futures,
stores and connections still never cross threads, and it is the one lock
on the request path. It is bounded for the server, not each worker:
`RATE_LIMIT_MEMORY` (16 MB, area 16) in all, split into
16 shards with an equal share, a key's shard chosen by a hash with keys
random per process, so no client can aim its keys at one shard to push
another's counter out sooner than any other. When a shard is full, the
counter whose window started longest ago goes first, which is one whose
window has ended whenever there is one, so a client still being counted
isn't given a fresh allowance while a stale counter is kept: a key whose
window starts again joins the back of its shard's order, and the order is
compacted once it holds twice the shard's counters, so it is bounded too.
Workers read the clock apart, so a time up to a window before a counter's
start counts in that window rather than starting another; one further back
means the clock went back, and the window starts again. *Rejected:* a
thread of its own that every worker sends each request's key to, which
adds a round trip between threads to every request, and a fixed table of
atomic counts indexed by a hash, which lets two clients share a count.

Under overload, past `MAX_CONNECTIONS` (1,024) open across the workers a
connection is closed as it is accepted; an accept that fails
for want of descriptors or memory waits 100 ms, the connection left in the
system's queue, and one the client abandoned is skipped at once; each
worker's channel holds no more than the cap. On `Server::stop` the
acceptor takes what the system has already accepted for it, hands it out
and closes the listener, so nothing the system accepted is dropped unread.
Each worker then shuts its connections down as hyper's graceful shutdown
does: one kept open with no request in it closes at once, and one
mid-request finishes its answer and closes. One that has sent nothing yet
is given a second for its first request (`http::FIRST_REQUEST`), which is
answered before it closes, since hyper would close it at once and cut off
a request on its way; one opened ahead of need closes after that second.
It waits for them at
most `DRAIN_GRACE` (10 seconds), then drains its handler's background
work for at most `DRAIN_GRACE` again; what is still open after
that closes as the thread ends.

**The route trie.** The HTTP
component finds a request's path in a trie, `jadpo_runtime::http::Routes`,
built once as a plan is loaded (`Loaded`, beside its validators and
shapes) from the route table, health's two paths and the program's
webhooks, and handed to the component on `App::routes`. A node's
children are its fixed segments in byte order, searched by halving, and
one placeholder. A path is walked fixed child first and every match
visited, so the first route found for the method is the one with fixed
text earliest, as the table's search chose it, and each route the path
matches adds its method to `Allow`, for 405 and `OPTIONS`.
Health's paths and each webhook's are entries of the trie
(`Found::Health`, `Found::Webhook`) on paths of fixed segments only, which
the walk reaches first, so they answer whatever the method and
ahead of a placeholder route there, and a webhook is counted
against its address before anything in it is read. A request's routing
allocates nothing: segments are slices of the path, compared
percent-decoded byte by byte and checked as UTF-8 a few bytes at a time,
a placeholder decoded only when its route reads it; each route's,
webhook's and health path's label (`POST /todos`) is made once and a
response shares it (`Response::route` an `Arc<str>`); and a page cursor's
failure is recognised by its key rather than by making one. A dedicated
test binary counts allocations with a counting global allocator
(`crates/jadpo-runtime/tests/route_allocations/main.rs`, through `stats_alloc`,
since the workspace forbids `unsafe`), and a unit test checks the trie
against the table's search on every method and a spread of paths.
*Rejected:* a `Run::Webhook` in the route table itself, which would put
the runtime's own receiving into the plan's routes, the API listing and
`jadpo dev`'s count and into code generation's per-route entry points,
when a webhook's plan already lives with its provider and its secrets
with what the program started with; and a map from whole paths, which
can't hold placeholders.

**A typed per-route entry.** Compiled code reads each route's request and
writes its answer with code generated from the route's types' plans,
rather than walking the codec table as the interpreter does
(`jadpo_value::json::Codecs::read` and `write`, "the codec walk"). A
project's crate holds `entries.rs`: a reader, `r<codec>`, for each codec
a route reads (a placeholder's, its input's, and each codec they reach
through fields, items, payloads and `T?`) and a writer, `w<codec>`, for
each codec it writes (its output's, the same way), each written from the
codec, its shape and its validator's number; and each route's entry,
`jadpo_runtime::http::Entry`: a reader per placeholder, the input's
reader and the output's writer. The crate gives the entries by route
number (`Code::routes`), compiled code's `Executor::app` hands them to
the HTTP component (`App::entries`), and the interpreter's app, the
trait's default, has none, so the interpreter walks the codec table and
stays the reference. `Serving::handle` answers with the executor's
`app()`, so a native or Workers deployable reads and writes through the
entries as its compiled route tests do.

Everything around the codecs stays the runtime's, in one function both
executors go through, `http::read_request`: a placeholder's text
percent-decoded, a query string or a body the route doesn't read refused
as an unknown field, a body refused when it isn't sent as JSON or is
empty, the header fields put in place of any member of their names, and
what was found answered `invalid_input`. So a request is refused for the
same reasons, in the same order, with the same body, whichever executor
reads it; the arguments made from what was read, idempotency, the
boundary, the envelope and the status are the same for both.

*Reading.* A body is read in place: `jadpo_value::json::Doc` parses it
once into a flat list of nodes over its bytes, a string or a number a span
of the text and a string decoded only when it holds an escape. It accepts
exactly what `json::parse` accepts (RFC 8259 as `serde_json` reads it, no
member named twice, looked for by a set past 16 members so no body is read
in quadratic time, 128 levels deep, a number only when it is finite),
which a seeded comparison of the two over generated documents holds it to.
A generated reader walks it in the codec walk's order and calls the codec
walk's own rules for everything but the order: whether a field is missing,
`null` or read (`json::presence`), a scalar read by `json::scalar`, the
one reader of scalars both call, and checked by the program's validator
by number (`Codecs::check`), a list's or a set's items
(`json::collected`), the members an object doesn't declare, in name
order, and the value built by the type's shape (`Shape::build_slots`,
which `Shape::build` calls too). Members are found by their names as
literals, a plain variant by its wire name and a payload variant by its
`tag`. A problem's place is a chain of borrowed steps on the stack
(`json::reading::At`), written out only when a problem is reported, so a
request with none makes no path at all. What a reader builds is the
interpreter's `Value`, so an action is given the same arguments.

*Writing.* A writer writes the `Value` the action or query gave: an
object's members in declared order, their names as literals, an `Input`'s
field left out and a standard problem's `none` member left out as the
codec walk leaves them; a variant by its wire name, a payload variant with
its `tag`; a list's items; a scalar by `json::write_scalar`, the codec
walk's. Anything but the record of its own type with one value per field,
the variant or the list its type expects is handed to the codec walk, so
a writer never has to agree with it about a value the program didn't
give.

*Where the boundary to `Value` sits.* Bodies stay over `Value`, and
so do the store, the boundary, effects and the standard library, so a
reader's result is the `Value` an action is called with and a writer
reads the `Value` it returns. A codec the generator doesn't walk itself is
read and written by the codec walk at that place, from a `serde_json`
value made of that part of the document alone, with its path and the
document's numbers: a map, a standard type sent as its parts (`Money`,
`ZonedTime`), a geometry, a feature, a vector's float, a page, a standard
enum read ignoring case (`Currency`, `Locale`), a `Jwk`, and a placeholder
of a type that is neither a scalar nor a plain enum.

*No Rust struct per type.* A struct read from a request would be
turned into a `Value` at once, since everything that takes it is over
`Value`: a conversion added, and nothing reading the struct. A struct
pays once bodies are typed (locals and parameters of a type's struct, a
field read a Rust field read, a `Value` made only at the runtime's entry
points), which is a second representation of every value to keep in step
through every site function; it is worth building only if profiling
shows a body's own work matters beside the request's edge and the store.

*Kept in step.* The differential run sends every compiled route test's
request through the entries. Beside it, the harness reads a seeded set of
requests for every route of every project with the entries and with the
codec walk (`Executor::app`, called as any executor's, which a route
the program answers without its entry fails, and `Program::walked_app`),
and writes a set of
values both ways (`jadpo_test::entries`): each value the input's type
holds, written by the codec walk, then each place in the first two
removed, given again, or set to other kinds and edge values; members the
type doesn't declare; bodies that aren't JSON or an object; other content
types; query strings with keys given twice; header fields left in the
body; and each placeholder given its type's text and other text. The
first difference fails the compiled step with the request and both
results.

*Strings.* Both write text through one function
(`jadpo_value::json::write_string`), which finds what JSON must escape
eight bytes at a time and copies what lies between whole. Pushed a
character at a time, a 64 KB text took over half the CPU of the request
that read it. It uses ordinary arithmetic rather than vector
instructions, so a Worker's Wasm gains too, and writes a word with three
or more characters to escape byte by byte, since the runs in JSON or CSV
held as text are too short to be worth copying. The one realistic text
known to lose is CSV of short fields, all quoted, where about half the
characters are escaped: as Wasm it takes some 15% longer than a character
at a time. Finding such stretches and writing each whole byte by byte won
back up to 10%, but the check cost prose, code and ordinary CSV about as
much, so it was left out. A UUID's and an
instant's digits likewise go straight into the text they are part of
(`uuid_text`, `jadpo_std::format_instant`): formatted a part at a time,
they were about a quarter of the CPU of a request that lists 50 rows. A
text's characters are counted for its length rules only when its number
of bytes leaves the answer open (`Rules::length_holds`).

*Why:* reading a request by its entry makes about a third of the codec
walk's allocations and takes under half its time; writing gains less,
since both share each scalar's canonical text and the body's growth.

*Rejected:* a Rust struct per type (above); one walk over a document
read in place for both executors, which would speed `jadpo dev` too but
change the reference the differential compares against in the same step,
and still looks each field's codec, shape and member name up as it reads
(`Shape::json_name` and `standard_type` are a hash lookup each);
generating each scalar's reading and rules as well, a second copy of
every type's rules; and a reader per route rather than per codec, which
writes a type's walk again for each route that reads it.

**Frames.** Both executors keep a shadow stack of `(callable, site)` in
the context; each site maps to a `.jadpo` file and line through a table
from the graph (a static array in compiled code). A fault renders its
frames from that stack, with `runtime: <component>` for the runtime's own
work, so nothing depends on unwinding or debug information, which Workers
does not keep (area 18). A request's `operation.failed` adds its route's
frame last (`deployable::request_stack`), names the component from the
fault's kind (`FaultKind::component`), counts a recursion once and cuts
past 40 frames; each host's panic hook logs `runtime.panicked` with the
component its Rust file is, never the file or the message (chunk E0e). Path numbers come from the same branch increments
in both. `jadpo-runtime`'s `Ctx` keeps the stack
(`enter(callable, site)`, `leave`), `fault` and `fail` capture it, and
`Places` turns a frame into `file:line  label`; past `MAX_DEPTH` (1,000)
frames a call is the `recursion_limit` fault at its site. A failure keeps
the stack where it was raised, so the path it travelled, and the failure
it was mapped from as its cause (area 4). A `Report` renders a fault, a
failure or a failed assertion in the shape compiler errors have: the
headline (`fault` or `failed`), the `.jadpo` site with its code frame, then
`reason`, `next` and the frames, or a failure's code, kind, fields, cause
and path. Outcomes and reports live in `jadpo-runtime`,
and a report is read from `Places` (each site's line, bytes and anchor)
and the sources alone, so it is the same whichever executor ran the call;
`Places::collapse` counts a recursion once for every stack a person reads.

**The test runner** (`jadpo-test`, `jadpo test`). It
finds the tests through the graph, takes a test's kind from its `calls`
edges (an action, query or fixture makes it an action test, and so does a
`reads` edge, an entity's `get` called straight from the test), picks
them by
file, `<file>:<line>`, `--name`, `--kind` and `--failed`, and runs them
through `Program::call` in a Fisher–Yates order from a SplitMix64 order
seed, so `--seed` reproduces a run. A failed `assert` keeps the value of
each sub-expression its frame worked out (the interpreter records them while
the condition runs, leaving out literals, callees and inline functions),
each anchored at its operator, field name or start, so the report hangs
them under the source power-assert style; `==` on records, lists, sets and
maps adds a diff by field, index or key. A failure or fault that ends a
test is reported with its `.jadpo` site, frames and path. Each outcome has
a stable code (`test.assertion_failed`, `test.unexpected_failure`,
`test.fault`, `test.subscriber_failed`) and a rerun command with the seed; the run is `test.failed`,
and nothing to run is `test.no_tests`. A project keeps its last run's
failures in `build/test/last-run.json` for `--failed`. The
runner calls the runtime's `Executor` trait (the interpreter or compiled
code) and gives each test its own environment (`TestEnv`: a
seed from the order seed and the test's key, the test clock, and the
places of the test database and fakes) in a context it makes; tests run on
a thread per core, each with its own view of the one prepared program, and
their results come back in the seed's order. An action test
in a project with tables runs on `jadpo_test::database::TestHost`, driven by
the native host's runtime on its thread, and gets its own copy of the test
database the first time it uses a store (§2.7). A test that sends a
`request` through a route is a route test (`--kind route`): the typed
body's `Request` site pauses like a call into the boundary, and the
interpreter builds the request a client would send from the route table
(`jadpo_runtime::http::test_request`), hands it to the runtime's HTTP
component in the test's own context and database, and reads the response
back as a `Response` value (`response_value`); a defect behind a 500 ends
the test with that fault. All of that is the runtime's
`http::route_test`, which takes the test's `Idempotency-Key` and caller
too, so the interpreter only hands over the site's values. A test that
runs a schedule, `schedule.run()`, is a schedule test
(`--kind schedule`): its `Schedule` site pauses like a call into the
boundary, and the interpreter calls the schedule's action through it as
the system with no tenant (`jadpo_runtime::schedules::test_run`), at the
test's clock. What a test's step emits is delivered
before its next statement: the runner turns it on for a test with a
database (`Ctx::deliver_between_steps`, with an order from the run's seed
and the test's key), `clock.advance` pauses like a step, and after each
step the executor calls `jadpo_runtime::test_steps::after_step`, which
draws each delivery due in the outbox at the test's clock from all those
due, delivers it as the runner does, and ends the test with the failure
of one that failed for good, `Ctx::undelivered` naming it for the
report's `test.subscriber_failed` (area 13, "Events and caches in tests"). A batch
run the step, a delivery or an item starts is drawn among the
deliveries, a batch at a time (`batches::run_a_batch`): each by a fresh
runner, which claims the run, reads its saved values again and gives its
lease back after the one batch, as after a restart, at the test's clock
and with random bytes counted on from the last batch
(`test_run::AtClock`), until the run ends; a test's host gives two items
a batch, a query's page cut to that (area 13, "Batches"). A run whose
batch couldn't commit gives its lease back (`batches::give_back`), and a
step that moves the clock picks up the runs with no lease, as the tick
does (`batches::waiting`). A run over a provider's list asks for each
page as the system before its batch's transaction opens, then holds its
row to the position the page was asked after (`batches::listed`), and a
file helper's write over one asks for each page the same way once the
transaction that read its position has ended, writing it as a piece of
the file (`batches::export`); with
runs kept in several stores, a runner copies a cancel an action kept in
another store beside its run before each batch (`batches::copy_cancel`),
and `batches.status` asks each store in turn.

**Data builders and `assert emitted`** (area 13; chunk W1).
`make.Entity { ... }` is checked by `Body::make`
(`jadpo_check::types::body::builders`), which decides what fills each field
left out (`MakeFact`), and lowered to an ordinary `Expr::Write` create whose
`set:` holds the fields given and then a site for each it fills: a `none`
literal, `Expr::Made { distinct }`, or the `id` of a nested create for a
reference that can't be absent; a field a lifecycle owns is left to its
`initial:` value, and the plan writes one a builder gives in its place. So a
builder's create is planned, run and compared as any other, and in a test it
is a step; a test whose body writes is an action test. `Expr::Made` runs
`Effect::Made`, which makes what a fake's generated default would for the
field's type through the codec the plan numbers for it (`Decoded::Made`,
`fakes::generated_marked`), with part of a new identity in its text when a
unique rule holds the field, and reads it back as that type. In a test each
boundary that seals events keeps them (`Boundary::emitted`), and its commit
adds them to `Ctx::emitted` by type key; `assert emitted` is an `assert`
whose value is `Expr::Emitted { event, fields }`, its fields' values handed
to `test_steps::emitted`, which compares them with `==` and otherwise gives
`AssertionDetail::Emitted`: the event wanted and each of its type kept.

**Generated tests** (area 13, "Tests generated for each route"; chunk W2).
`jadpo_test::generated::discover` reads each API's OpenAPI document
(`jadpo_check::routes::openapi::documents`) and, for each route the
application declares, plans up to three tests from it and the route's
codecs, the values made by `fakes::generated`: requests each making one
problem for the bad-input test, and the route's valid request answered
with each failure the document lists, and with a value of its output.
Each is a route `Test` keyed `generated <check> <route key>` at the
route's place. A run sends its requests through `test_run::once`, whose
`Once::exchanges` stand in for a callable: each `test_run::Exchange` goes
through `http::handle` in the test's context with a `Generated` on the
`Ctx` (only with `testing`), whose caller `run_route` takes in place of
authenticating and whose `Forced` outcome `run_with_caller` answers with
once the key is claimed, in place of what the route runs. A forced failure
is made by `Failure::of` from the program's `FailurePlan`, as the program
raises one, and a forced output is read through the program's codecs, so
each executor writes the envelope and the output as a client gets them.
Each `Answer` comes back in `Ran::answers`, and `generated::judge` holds
it to the document. The requests are plain data, `test_run::Requested`
with its `Forcing`, made into exchanges by `test_run::exchanges` on the
program that runs them, so a test Worker makes its own. The compiled run
and the workerd comparison compare their records with the interpreter's
as any test's.

**The generated erasure test** (area 13, "Tests generated for each route";
area 15, "Export"; chunk W2b). For each person entity, `jadpo-plan`'s
`writes::erasure_tests` plans the records a builder the runner can call
makes, into the plan's test section (`TestingPlan::erasures`): the
person's create, one create of each kind that belongs to them
(`persons::Person::records`), each of its references to the person filled
by theirs, and the creates of the records those need, each filled as
`make` fills it (`jadpo_check::types::builder_fills`, the generator `make`
itself runs) and planned by `Planner::write` as a body of one site would
be, then the person's `erase`. Each is kept without policy, since it runs
with no caller, and each made value as a `Fill::Made` naming its type in
the JSON table. `jadpo_test::generated::erasures` gives a test, keyed
`generated erasure <entity key>`, to each person no test reaches an
erasure of over the graph's `calls`, `runs`, `emits` and `subscribes`
edges, with the records `test_run::erasure_makes` finds a value can be
made for. `test_run::once` runs it given `Once::erasing`: each create a
step through `store` with its deliveries after (`test_steps::after_step`),
the export read for at least the person and each record of theirs, the
erasure a step, and then the check every test that erases runs
(`export_after_erasure`). It runs on a database as an action test does,
once, with no crash runs.

**What a failed test reports** (area 13, "What a failed test reports";
chunk W3). `test_run::once` hands back `Ran::what_ran`
(`test_run::WhatRan`): the run's spans, taken from its `Ctx`; each event
`Ctx::emitted` holds with the span it was emitted in, the innermost open
when its step committed (`Ctx::emitted_in`); each delivery
`test_steps::after_step` attempted between the steps
(`test_steps::Attempted`: its event and subscriber as written, the spans
its run began, how it ended and, for one to be tried again, its attempt and
when, read back from `jadpo_deliveries`); and the clock at the start and at
the end. `jadpo_test::what_ran::tell` makes the report's lines from it on a
failed test, whichever executor ran it: each span a line, nested by its
parents, a read or write named from its site's source as `jadpo trace`
names one, and each delivery a `then` line with its subscriber's spans
under it; a run of the same line with nothing under it is told once, with
how many times. `screen.rs` shows them as `what ran`, `clock` and `fakes`
before `data`, `trace`, `rule` and `rerun`, the last 20 lines of what ran
without `--full`; `--json` has them as `ran`, `clock` and `fakes`. A
record keeps each delivery and the clock (`record::Entry::Delivery` and
`Entry::Clock`), so the differential run, the workerd comparison's
included, holds every executor to what the report is made from, and
`compiled::compare` also holds each test that failed both ways to the same
`what ran`.

**Differential test.** Every test runs interpreted and compiled, as Gleam
runs one
[language test project](https://raw.githubusercontent.com/gleam-lang/gleam/main/test/language/Makefile)
on every target. Per test it compares outcome, failure code and internal
fields, assertion values, the effect sequence (SQL and row counts, events,
provider calls), the spans of what it did (§2.6, "What an invocation
did"), the paths each body took and the final database diff;
any difference fails the gate and prints both sides. Fuzzed function
bodies are compared too, as Cranelift compares its own generated
functions against its interpreter (below, "Fuzzed bodies"). A test that
fails compiled keeps its trace in its project's `build/test/traces/` for
`jadpo trace`, saying it ran natively compiled or inside workerd, whose
test Worker sends the run's timeline back with its answer
(`jadpo_test::kept_trace`; chunk E5).

The record each run is compared by is
`jadpo_runtime::record::Record`, written by the runtime whichever
executor runs the test, in the order things happened. A test's stores are
wrapped (`record::Recorded`) so every statement is kept with its SQL
text, its parameters' types (never their values) and the rows it read or
changed, or its refusal's classification, with each transaction's end;
an outbox row written keeps each event's type and payload; the capability
seam keeps each outside call's connection, operation and answer through
`Host::record`, which only a test's `Faked` host answers, so a deployable
pays one `None` per outside call and nothing per statement; and the
runner adds the outcome (`record::outcome`: a value, a failure's code,
fields and causes, a fault's classification and site, a failed
assertion's site, comparison and parts). With `Options::record`, `jadpo
test` keeps each test's `TestRecord` in canonical form: those lines, how
the test ended, then every row its database holds when it ends (each
table but the migrations' and extensions', in name order, rows in text
order, times in UTC, a `bytea` by its length), each identity written
`id#1`, `id#2`… in the order it first appears.
`jadpo_test::differential` compares two runs test by test and names the
first line that differs, with the line before it and both sides, and,
when that line isn't a path's, the first path line that differs too.

*Paths.* A test's run keeps the paths its bodies took
(`Ctx::track_paths`, which `test_run::once` turns on with the record):
each executor calls `Ctx::branch` with a branch's region and increment as
it takes it (an `if` arm's block, a `match` arm, an `and`'s right side
worked out, a `return` leaving the regions around it), `Ctx::turn` and
`Ctx::turned` around each turn of a region that opens them, and
`Ctx::cut` after a statement a region is cut at, every number from the
plan's numbering; compiled code holds them as literals, and since chunk
E1 makes the calls in every build, where a request's path is kept from
them (§2.6, "Request paths"). `Ctx::enter` opens
the body's region 0 and `Ctx::leave` closes every region its frame has
open, so a run a stop cuts short is counted with the number it reached; a
turn a stop cuts short is closed when its frame next adds to a region
around it, or as the frame is left, which doesn't change what is
counted, so the executors count alike whichever stops catch where
(`jadpo_runtime::paths`). After the outcome, the record keeps a line per
body region and segment (`record::paths`), with each path number taken
and how many times: `path main.jadpo:4  function graded body | 1×1`, a
loop's or inline function's turns as `… turn` from its line, a segment
begun after a cut `… after line 40`. *Why* counted rather than a line
per call: a loop calling a function, or a recursion a thousand frames
deep, stays a few lines, and when a cut-short turn is closed doesn't
change the count. Only the test's own context keeps
them: work the runtime runs in a context of its own, a delivery between
steps or a batch run, keeps none, on either executor. Proved by
`crates/jadpo-test/tests/records.rs`, a branch taken another way with the
same outcome named by its body and path, and by the differential run,
which compares every corpus project's paths and a project of each kind of
choice, a body cut into segments among them.

*Fuzzed bodies.* `jadpo_test::fuzz` generates well-typed function bodies
from the language's own constructs, from a seed: named numbers, booleans,
text, an enum and lists of numbers; `var`, `var mut` and assignment, `if`
chains, `for`, `match` on values and on a call's outcome, an early
`return`, `reject`, `attempt` and `propagate`; the operators, among them
those that overflow (a divisor is a literal that isn't zero, since a
divisor's type excludes zero, `type.divisor_zero`); inline functions given
to `list.map`, `list.filter`, `list.any` and `list.all`; and calls to the
bodies made before, some of which fail. Each body is called by two tests
with generated inputs, each comparing its value with one it is unlikely
to be, so a failed assertion's report keeps the value. A project holds 40
bodies; a run of more makes several, the `n`th from the seed plus `n`.
The differential run compares them by the same records as the corpus
(§2.7). The generator keeps the language's rules (every value of a
declared type, every variable read, nothing after a `return`), and
`crates/jadpo-test/tests/fuzz.rs` checks what twenty seeds make, more
with a longer run, without a diagnostic. Only the
test's seed and clock decide a record, so the corpus run twice gives the
same records (`crates/jadpo-test/tests/records.rs`); the test
authenticator's passkeys are drawn from its device number for it
(`TestAuthenticator::seeded`).
`jadpo_test::compiled` runs a project's tests both ways and compares
their records this way (above, "Compiled code").

A test's run is one function whichever executor runs it
and on whichever host, `jadpo_runtime::test_run::once` (the `testing`
feature): the test's seed from its key and its clock from its `clock:`,
every provider connection answered by the package fake and the `ai:`
connection by the `ai` fake, each outside call kept in the record, its
settings, and for a test with a database the delivery between its steps
and its crash points; then its outcome kept, and the batch runs it
started run to their end at its clock (`test_run::AtClock`). What a
test's host gives besides its stores (`test_run::Caught`: every store of
files in memory, the email connection's mail caught), the rows its
database holds when it ends (`test_run::rows`), and its seed and delivery
order are there too. The runner keeps choosing the tests, making
their databases, crashing a run at each step it reached
(`run::crash_runs`) and judging it (`outcome::Ending` and `fake_rule`),
so a run made elsewhere is judged as one made here: `jadpo_test::workerd`
runs a project's route tests that way inside workerd (§2.6, "Route tests
on workerd").

A failure's outcome names the site it was raised at, and each
cause its own; a fault's names its site and its stack, innermost first, a
run of one site written once with how many (`main.jadpo:8  function down
×999`). Each read's bound values (a `SELECT`'s; a write's show in the
rows the test leaves) and each outside call's input are kept as a keyed
digest, `#` and sixteen hex digits of an HMAC-SHA-256 under the
record's key, each identity in the value numbered in the order the record
first met one, so a value is compared without being kept: the key is the
process's own (`jadpo_test::differential::digest_key`), drawn at random
and never shown, and handed to a test Worker with each run it asks for,
so a guessable password in a difference's printout says nothing. A
recording's test keeps the value the package's decoders read it as, so
compiled decoders are compared on what they decode. Compiled code catches
a package action's failure as the interpreter's `Task::Catch` does, in a
savepoint (`jadpo-codegen`'s outcome subject), and counts each loop turn
and inline-function call toward the deadline's next look as the
interpreter counts tasks (`compiled::pace`), an action's loop giving the
thread back. Both executors count the inline functions running at once
in `effects::standard`, past 400 the `recursion_limit` fault (area 3,
"Recursion"). Proved by corpus projects in the differential run (a
package's action caught after a read; a recursion to each limit and one
past), records perturbed one change at a time (`tests/records.rs`), and
the probes of `crates/jadpo-cli/tests/support/probes.rs` on both targets'
own stacks.

### 2.6 The runtime

`jadpo-runtime` holds what execution needs from the context (frames,
failures, faults, limits); `jadpo-value`'s values are `Rc`-shared, with
time values held as numbers. The context carries its host and its
environment (`Env`: seed and clock); `Host` gives each capability as a
trait (a `Database` and its `Transaction` among them) and the delivery of
a committed action's events, with `MemoryHost`, which holds no store; the
action boundary (§2.5); and `block_on`, which drives one invocation's
non-`Send` future on its own thread where the native host's
current-thread runtime doesn't.

A store's transaction runs SQL (`query`, `execute`,
`batch`) with `SqlValue` parameters and rows. `jadpo-drivers` reaches a
server through a `Transport` the host supplies (open a stream to an
`Endpoint`, TCP or a Unix socket; spawn a connection's task on the same
thread), so one driver serves both targets. Its `postgres` feature gives
`Postgres`, a `Database` over tokio-postgres: its idle connections kept
between transactions, each transaction at the isolation level it is
asked for, set in the transaction's own `BEGIN` and never for the
session, each parameter's type taken from its value, and
its own binary codecs for the runtime's types. Reads that need nothing of
each other go together (`Transaction::query_each`, which runs them one
after another unless a store overrides it): one round trip on PostgreSQL,
the first refused giving the reason, not the `25P02` of those after it.
One function classifies errors by SQLSTATE: unique, foreign-key and exclusion violations are a
conflict with the server's constraint name; serialisation failures and
deadlocks a concurrent change; connection exceptions (class 08), shutdowns
(57P01–57P03), too many connections, a closed connection and any I/O
failure unavailable; a statement the server finds
malformed or out of its rules (class 42 but for a missing privilege, table
or column, class 22, class 0A, a not-null or check violation) a
`Statement` error, which the runtime reports as a defect in Jadpo rather
than asking a person to check the database; anything else a fault with its
SQLSTATE and message.
Its connections use TLS as their connection says
("PostgreSQL over TLS", below).
`jadpo-host-native` gives `Runtime` (one current-thread tokio runtime
with a `LocalSet`), `NativeTransport` over tokio's TCP and Unix sockets,
and `postgres(url)`.

**Prepared statements.** A statement is unnamed (`query_typed`) until a
connection, past its first transaction, uses it a second time; it is then prepared beside that use, in
the same round trip, and named from the third (`postgres::statements`). A
connection keeps the 64 it used last, closing on the server the one it
used longest ago. A name needs a server session of the connection's own,
which a pooler that lends sessions a transaction at a time doesn't give,
and natively nobody tells the driver of one. So a new connection asks,
beside its first statement, which process serves it (`pg_backend_pid`)
and when that started, and names statements only when the process is the
one its `BackendKeyData` gave and started no earlier than the connection.
A pooler makes that key up, since the process behind it changes:
PgBouncer's, PgCat's and Odyssey's are random, and Supavisor's counts up
from 1, which could meet a real process's number but not its age as well.
Hyperdrive is never asked. Nor are named: a statement with a parameter
whose type only the database can number (`vector`, `geography`), which
tokio-postgres would look up by name; anything in a transaction that ran a
batch, as a migration does; and the batch. PostgreSQL may settle on one
plan for every value of a named statement, which a `where_present:`
condition or skewed data makes far worse than a plan for the values, so a
proven connection sets `plan_cache_mode = force_custom_plan` for its
session before it names anything. A prepared statement whose columns' types
have changed is refused for as long as it is prepared (`0A000`): every
connection of the pool forgets what it prepared, and the transaction
begins again unnamed when that was its first statement, or is a concurrent
change, which reruns the action. One that isn't there (`26000`) means the
session wasn't the connection's after all: the pool names none again.
Held by `crates/jadpo-test/tests/statements.rs`, which reads what is sent.

**TLS through the transport.** A host secures a driver's
connection and the driver keeps its protocol: `Transport::upgrade` turns
a stream the transport opened into TLS, as its client, checking the
server's certificate and that it was issued for the name given, at the
point the protocol says (SMTP's `STARTTLS`, PostgreSQL's answer to its
SSL request), or before anything is written for a protocol that
speaks TLS from the start. A check that fails is `InvalidData`, a name
that can't be checked `InvalidInput`, a host without TLS `Unsupported`
(the trait's default); anything else is the connection's. The transport
also gives the driver its timer (`sleep`, which `jadpo_drivers::within`
bounds a wait with), the clock (`now_ms`) and the local address of a
stream it opened (`local_address`, reading `Stream`'s `Any`). The SMTP
conversation (`EHLO`, `STARTTLS`, `AUTH PLAIN`, the message, area 16's
rules) is `jadpo_drivers::smtp::relay` over it, every line read a byte
at a time so nothing sent after `STARTTLS`'s reply is read as the
conversation; a TLS check that fails is `misconfigured`, a handshake the
connection broke off `unavailable`. Natively it is rustls
(`jadpo_host_native::tls`), the one TLS stack on the request path, the
package driver's HTTPS and the runtime's own outward fetches included.
No deployable links OpenSSL: it stays only in `jadpo`'s own client for
HQ and in the passkey tests, beside `webauthn-rs`, their reference
("Passkeys", below). `crate_graph.rs` holds a native deployable's crates
to it through `cargo tree` (normal and build edges, default features),
and `tools/checks/deployable.py` reads a deployable's symbols for OpenSSL's and
`webauthn-rs`'s.

Its cryptography is aws-lc-rs, rustls's default provider, chosen for its
post-quantum key exchange. Every connection offers the hybrid
X25519MLKEM768 first (rustls's `prefer-post-quantum`), so traffic
recorded today can't be read later by a quantum computer that breaks
X25519 alone, and falls back to X25519, P-256 or P-384 for a server that
doesn't offer it (`crates/jadpo-host-native/tests/key_exchange.rs` holds
both, against a server on this machine). `ring`, which has no ML-KEM,
isn't linked. AWS-LC builds from C with the C compiler a native build
already needs, through `aws-lc-sys`'s `cc` builder with pregenerated
bindings and Windows's assembly prebuilt: no CMake, Go, NASM or Clang on
any target `jadpo` is released for. It is compiled from source and
linked statically, never a copy the build machine has installed (`jadpo
build` sets `AWS_LC_SYS_USE_SYSTEM=0`). A Worker doesn't link rustls:
its `fetch` and its sockets' `startTls()` are the platform's TLS, which
Jadpo doesn't configure. `jadpo`'s own client for HQ is OpenSSL, and a
release's, built in (`vendored-openssl`, OpenSSL 3.6), also offers
X25519MLKEM768 first. What this doesn't cover: signatures stay
classical, the certificates servers present and the RS256 and ES256 a
deployable verifies (provider tokens, passkeys), and a native deployable
serves plain HTTP, so TLS to it is whatever the deployment puts in front
of it.

Servers are checked
against Mozilla's roots compiled in (`webpki-roots`), not the platform's
verifier: a deployable trusts the same servers on every machine,
container images without a CA bundle included, and a test can't pass on
what a developer's keychain trusts; new roots come with a rebuild.
`tls::trusting` builds a configuration trusting one authority, what a
test's server on this machine is checked with. The
upgrade takes whom it trusts (`Trust`): the host's roots, or only the
authorities a database connection names (`Trust::Authorities`, natively
`tls::trusting_all`).

**PostgreSQL over TLS** (area 5, "PostgreSQL over TLS"). How
a store's connections are secured is its connection's in `app.jadpo`,
carried in the plan as `ConnectionDriver::Postgres { url, tls }`
(`jadpo_std::connections::DatabaseTls`: `Roots`, `Authority` with its
`Certificate` setting's number, or `Off` for `tls: false`), which the
factory builds into the driver's `jadpo_drivers::postgres::Security`
(`Postgres::secured`; `Postgres::new` is `Security::Roots`). For each
endpoint the driver decides: a Unix socket, and with `Roots` a host that
is this machine (`jadpo_std::database_tls::is_this_machine`), plain;
otherwise PostgreSQL's SSL request (eight bytes, then one byte read, so
nothing past the answer is read as anything but TLS) and, on `S`, the
transport's upgrade for the host's name, within ten seconds; then
tokio-postgres's startup over the secured stream with its own TLS off
(`SslMode::Disable`), so the one TLS stack stays the host's and the driver
needs no `TlsConnect`. A server elsewhere answering anything but `S`, and
an upgrade that fails its check (`InvalidData`, `InvalidInput`,
`Unsupported`), are `StoreError::Fault` naming the server, since trying
again changes nothing; a connection that broke off is `Unavailable`. An
address with `sslmode` or another `ssl…` setting
(`jadpo_std::database_tls::tls_parameter`) is refused by the driver, by
`PostgresUrl`'s check (`configuration.value_invalid` with
`config::TLS_RULE`, as the app starts and in `jadpo config check`) and by
`jadpo migrate`. The CLI's commands that open a database (`jadpo
migrate`, `schedules`, `runs`, `deliveries`, `batches`, `ai usage`,
`jadpo dev`)
open it as its connection says (`jadpo_cli`'s `database::Address`),
reading the authority's setting as they read the address. SCRAM's channel
binding is left off, as tokio-postgres never sees the TLS; the
certificate check is what binds the session to the server. Proved by the
driver against a scripted server (the request sent or not, the name and
trust upgraded with, each refusal) and live against servers the harness
starts on `127.0.0.1` (`Server::start_on_tcp`), one with `ssl = on` and a
certificate an authority the test makes signed
(`crates/jadpo-test/tests/postgres_tls.rs`): a plain server elsewhere
refused and reached with `tls: false`, this machine reached without TLS,
the private authority trusted (`pg_stat_ssl` says so) and Mozilla's roots,
another authority and another name refused.

**Reads.** The runtime runs a read plan (one statement,
then one per include, each with the keys of the records it is included in
as one array parameter, so never a statement per record; the includes of
one level together, then those of the next, and the records then made one
include after another, each with all below it), decodes each
column into a value and each row into a record, and for a page fetches one
more row than its size and writes the next cursor: the query's tag and the
last record's order values, as URL-safe base64, which a query refuses
(422 `invalid_input`) unless it made it. `create` inserts a record with a
new version 7 identity (`Ctx::new_id`) and the clock for generated fields,
and builds the record from the values it sent. An
identity's random bits come from the host (`Host::random`, the platform's
secure source: the operating system's, or the Web Crypto API on Workers)
when the invocation has no seed, as in a deployable; a test's environment
keeps its seed (`Env::seed`), whose SplitMix generator makes the same
identities on every run but can be run backwards, so it serves tests
only. A host with no randomness asked for an identity without a seed is a
defect at the write. A test's seed comes from its key
alone, not the run's order seed, so a rerun gives it the same values
whatever order it runs in (area 19, "Randomness"); every other random byte
an invocation is given (`random`'s values, the tokens signing in makes)
comes through `Ctx::random_bytes`: a replayed run's recorded bytes
(`Ctx::replay_random`), else the host's, else the seed's, kept while
recording (`Ctx::record_random`), and none at all, never a weaker source,
when there is neither a generator nor a seed. The native host reads the
operating system's generator through `getrandom`. A store's refusal becomes what the
runtime raises: `unavailable`, a rerun after a concurrent change, and
otherwise the `Store` fault with the driver's reason. An
aggregate query (area 6, "Counts, sums and groups") is read into a
`QueryModel` whose `grouping` holds its groups and aggregates, and
`jadpo-plan` writes it as one statement (`jadpo_sql::statement::grouped`):
a grouped subquery selecting each entry, then an outer one that orders,
limits and works out what needs several totals (an average from its sum
and count, through `decimal.divide`'s SQL form). Its rows are ordinary
read-plan records, so the runtime reads them as it reads any query's.
A query's condition on a standard operation of a field
is one model, `jadpo_sql::Condition::Call` (the operation, the field it
is called on, its other arguments and how its result is held, and what
the condition asks of the result), lowered one way for every operation
by `jadpo_sql::condition::lowering`: `Exact`, its SQL form
(`jadpo_sql::form`) compared in the statement, for area 19's exact forms
(area 6, "Operations in conditions") and `ai.distance` as pgvector works
it out (area 21); or `Search`, a search an index serves a margin wider
than the condition, for the `geo.` tests (area 20), whose rows the
runtime holds to the operation. The read plan says what it holds them to
as `jadpo_std::read::Recheck`: each `Check` an operation and its operands
(a column of the row, a value from the read's arguments, a constant), run
by `jadpo_value::run`, the code a function body's call runs, and an order
by an operation's result (`geo.distance`), with the refetch-when-short
loop `jadpo_runtime::read` keeps for any of them. An include holds its
own (`IncludeRead::recheck`), refetching while one record's list comes
out short; an aggregate query's are `ReadPlan::decided`, a statement
finding the records before the grouped one, whose kept ids the totals
read as `Source::Kept` (chunk Q4). An exact operation's
other arguments are written into its expression, so
`jadpo_sql::condition::index_expression` gives the same text for the
B-tree the checker derives on it (`jadpo_graph::schema::Index::expression`,
`jadpo_sql::table::create_expression_index`), and
`jadpo_sql::form::indexable` says which forms PostgreSQL can index.
A field kept in several columns or as JSON (area 6, "Values kept in
several columns or as JSON") is said by `jadpo_sql::Kept` on its column:
the condition compares each column of a standard type's layout, its order
those `jadpo_sql::ordered_parts` names, and a `jsonb` column as JSON. The
value it is compared with is a parameter `jadpo_std::read::Source::Laid`,
which the runtime lays out when the read runs as a write keeps it, by
`jadpo_value::standard::to_parts` or the field's own JSON codec, so
neither the compiler nor the plan encodes a value of its own; the checker
(`jadpo_check::data::queries`'s `kept`) allows only what that comparison
decides as code's `==` and `<` do.
`jadpo-plan` decides each statement's parts and where each value comes
from, and writes no SQL text of its own: the vector distances and
`hnsw.` settings, `ST_Distance`, an aggregate's parts
(`jadpo_sql::aggregate`), the identity lookups (`jadpo_sql::identity`)
and the policy joins are `jadpo-sql`'s, which `jadpo-plan`'s `sql_text`
test holds it to. The checker's query reader is split by concern under
`jadpo_check::data::queries`: reading a declaration, conditions, values,
operations, order and pages, includes, `missing:`, vectors, geospatial
conditions and aggregates.

**Search on PostgreSQL** (area 16, "Search"; chunk B12). An entity's
`search:` is read by `jadpo_check::data::search` into a `SearchModel`
(its fields in order and a `jadpo_std::SearchLanguage`), and the schema
gives its table one more column, `jadpo_search`, with no field: a
`tsvector` whose `jadpo_graph::schema::Column::generated` expression
(`jadpo_sql::search::document`) PostgreSQL works out on every write,
each field weighted `A` to `D` by its place; and a GIN index on it,
partial as the lifecycle says. A generated column holds nothing of its
own, so `jadpo_graph::migration` adds it with no backfill, drops it
rather than retiring it, and makes it again, with its indexes, when its
expression changes. `where: Entity matches phrase` is
`jadpo_sql::Condition::Matches`, whose fields are the condition's for
policy's proof, rendered as `"jadpo_search" @@ websearch_to_tsquery(...)`
with the phrase bound from `Source::SearchPhrase`, which the runtime
turns into what `websearch_to_tsquery` reads with each `or` quoted
(`jadpo_std::search::phrase`). With no `order:`, `jadpo-plan` selects
`ts_rank(...)::float8` as `jadpo_rank` (`Column::Rank`), orders by it and
the `id`, and pages after both (`jadpo_sql::statement::after_rank`): the
cursor carries the rank's bits (a `float8` is the cursor's eighth kind),
so the next page starts exactly after it. `ts_rank` reads only the row's
own words, so policy's conditions in the same `WHERE` are all a search
needs to keep hidden records out of every result, rank and page.

**Search in an engine** (area 16, "An engine instead of PostgreSQL";
chunk C4). `search: { store: }` is read into `SearchModel::store`;
`jadpo_check::search_engines` checks it names a package connection whose
`provides/search.jadpo` `jadpo_check::search_mapping` reads (`upsert:`,
`remove:` with `gone:`, `find:` with `hits:` and `id:`, inputs given
`record.id`, `record.document`, `search.phrase`, `search.filters`,
`search.limit` and `search.offset`), one entity a connection and a
`Uuid` id, and that a `matches` query on it filters only by `==` on a
searched field or the tenancy reference, with no `order:`.
`jadpo-plan`'s `search::engines` makes each `jadpo_std::search::EnginePlan`
(the mapping's calls by operation number, the document's columns and a
statement reading them by `id`) in the events plan, with the generated
subscriber `search <Entity>` (`Target::Search`). A query is planned by
`Planner::engine_query` as its own statement without the `matches` and
reading `"id" = ANY($n)` of `Source::SearchIds`, the record's `id`
selected, with a `ReadPlan::engine` (`EngineRead`) holding the phrase's
and filters' sources, the page's or list's size and
`jadpo_sql::search::on_postgres`, PostgreSQL's ranked ids of the same
records with no policy. `jadpo_runtime::read::engine_read` asks
`jadpo_runtime::search::ask` for at least 20 ids at a time from the
page's cursor (an `int8` count of the engine's best passed), reads them
through the statement, keeps the engine's order, and asks again while
policy leaves the page short, up to 1,000. `ask` calls the mapped query
through `provider::call`, its encoders run by the executor the `Ctx` was
made for (`Ctx::executor`), or, where the host's capability for the
connection `searches_on_postgres` (`search::PostgresSearch`, which `jadpo
test` and `jadpo dev` put in the connection's place over the package's
fake), runs `on_postgres` instead. The schema marks each kept column
`searched`; `jadpo_graph::migration` gives such a table the trigger
`jadpo_search` running `jadpo_search_changed`, which notes the row in the
system table `jadpo_search_pending`; `boundary::seal` takes the rows of a
store that wrote (`TAKE_PENDING`) into `jadpo.SearchChanged` events in the
same commit, and `search::sweep`, on the tick beside the files' sweep,
takes those a statement outside an action left. `search::deliver` hands
the record to `search::keep`, which reads it by `id` and sends the upsert,
or the remove once it is gone, a `gone:` failure counting as done, then
reads it again and sends again while it changed meanwhile, at most
`KEEP_ROUNDS` (3) sends (chunk C4b), so an erasure committed while a
document was out is never left in the engine. `jadpo search reindex
<Entity>` (`jadpo-cli`'s `search`) builds the app's host with only the
entity's connection and store, reads the store's records' ids 100 at a
time (`jadpo_sql::search::ids_after`, counted first by
`count_records`), and calls `keep` for each, stopping at the first
failure as `search.reindex_failed`. `jadpo package conform <package> search`
runs `upsert`, `query` and `remove` against the recordings and a local
fake. `crates/jadpo-cli/tests/search_engines.rs` runs area 16's search
under policy through `jadpo test`, compiled too in the gate's compiled
step, and OpenSearch's package against a provider on this machine;
`search_reindex.rs` rebuilds an emptied index against an OpenSearch
stand-in that keeps what it is sent.

**Writes.** The runtime runs a write plan
(`jadpo_std::write`, one per write site, planned in `jadpo-plan`'s
`writes`). A create inserts every column, with a new identity and the
clock in its generated fields; an update sets what `set:` gives and every
`on_change` field, on the loaded record's `id` or the `id` it is given;
both return the row (`RETURNING`), decoded with the read plans' codecs. A
patch writes each field of its input as `CASE WHEN <supplied> THEN <value>
ELSE <column> END`, so its text is fixed and a field left out keeps its
value (a record built without an optional `Input` field remembers it,
`Record::omitted`; `none` given to one whose type isn't
nullable counts as left out, `FieldPlan::none_left_out`, so a patch never
sends `NULL` to a required column). An update by `id` works out a stored field
(`Post.view_count + 1`) in the statement, with `+` and `-` only (`+` on
text is `||`); a value kept in several columns or as JSON is copied
column by column, and an amount of money's `+` and `-` add its minor
units under `jadpo_sql::statement::money_minor`, which fails the
statement past 2^53 - 1 (`writes::stored_parts`). A unique rule or a
declared B-tree over a value kept as JSON holds `md5("<column>"::text)`
(`Unique::digest`, `Index::digest`), so a rule holding one is a unique
index, created and dropped as one. A delete
removes the row; by `id`, no row is `Missing`, and of a loaded record it is
a fault, since a record changed by another transaction is a concurrent
change and one this transaction can't see was deleted by it, or loaded
outside it. The plan lists the constraints a refusal can name: each
`conflict:` arm's rule (a unique field's or named rule's key, or a
restricting reference's foreign key, reached through every `cascade`), and
each reference the write sets, which raises that entity's not-found failure
unless its value was read from a record loaded earlier, when the record
deleted since is a fault. `Transaction` has `savepoint`,
`release_savepoint` and `rollback_to_savepoint`, with no default bodies,
so a wrapper around a store's transaction forwards them rather than
running the statements itself and skipping the store's bookkeeping; the
PostgreSQL driver forgets a refused statement's error once the
transaction returns to its savepoint, so the transaction can still commit. Every action that loads
a record runs at repeatable read, so an update or delete of a row another transaction
changed since the first statement is PostgreSQL's serialisation failure,
classified as a concurrent change: the boundary rolls back and runs the
whole action again. A live test forces one from a second connection and
proves the rerun reads afresh, keeps only the second attempt's rows and
loses no counter increment (`crates/jadpo-cli/tests/writes.rs`).

**Isolation and migrations.** `Database::begin_at(isolation)` begins a transaction
at the action's level (`begin` stays repeatable read, for migrations,
purge and tools), and the PostgreSQL driver sends `BEGIN ISOLATION LEVEL
READ COMMITTED` or `REPEATABLE READ`, so no session state outlives the
transaction (Hyperdrive pools by transaction). At read committed a
counter that is its action's first statement waits for another
transaction's lock on its row, then adds to the committed count, so two
at once both commit at their first attempt; a deadlock is still a
concurrent change. A live test races two requests on one row, each on its
own connection, holding the first's lock until the second is seen waiting
for it: the counter commits twice with one attempt each, and a counter
after a read reruns the second (`crates/jadpo-cli/tests/writes.rs`).
The driver also sends `time` values and one-dimensional arrays.
`Host::database(store)` gives each store by its connection's name. An
action's transaction is in its own store, which its plan names
(`CallablePlan::store`, `ActionPlan::store`, through `ActionBody::store`):
the one it writes, counting the actions it calls, else the one its outbox
or its record of steps is kept in; a body with no plan, and a batch,
begins it in the first store it uses, or the batch's. Asking to write
another store is a fault, since an action writes one store (area 5) and
the checker refuses two (`store.action_spans_stores`). A read of another
store runs outside the transaction (area 6, "One store per action"; chunk
Q5): `Boundary::outside` begins a read-only snapshot of that store at
repeatable read at its first read there, every later read of it shares
it, and it is rolled back as the action ends (`Boundary::end_outside`)
and before an outside call goes out, with the action's own snapshot. Its
rows are never held to their versions (`Ctx::loaded` keeps only the
action's own store's), and the isolation level counts only the records an
action that writes loads in its own store (`types::loading`), since no
level of its transaction holds a read of another. `jadpo_runtime::migrate` and `standing` apply a
store's pending migrations (each `jadpo_std::Migration`, as the checker
reads it from the migration folders) and say where it stands, recording each in the
store's `jadpo_migrations` table under the table's lock (a row lock, never
an advisory one) and refusing a store that applied a migration the project
doesn't have, one that changed since, or one out of order; `jadpo migrate
apply` and the test database both run them. After applying, `jadpo migrate
apply` calls `mark_older_builds` with the migrations a build made before
them can start after (`jadpo_check::data::older`, over
`jadpo_graph::older`, which takes away what it knows to be safe and
refuses unless the snapshot before is left exactly), and a deployable's
`starting` reads them (`older_builds` in `jadpo_migrations`). `starting`
asks for the names and digests in one statement first, which answers for
a store holding exactly the build's migrations, as almost every start
finds; anything else it finds or is refused is looked at again in one
transaction, except a store it can't reach, which it would wait for
twice. An isolate asks the store that holds the erasure log whether
anyone is in it in that same statement (`Starting::nobody_erased`), so
only a log with someone in it takes a round trip of its own. A
snapshot's
column also records what its field allows beyond the column type
(`Column::allows`: an enum's variants, the field's bounds, lengths and
patterns), so allowing less is a migration whose `backfill:` decision
replaces the stored values no longer allowed (`NeededKind::Refit`), and
an index keeps the text columns a query sorts by in code-point order
(`Index::collate`). A computed backfill (area 5) is
checked as a body of its own (`types::backfill_callables`, the latest
migration's `changes.jadpo` only), written as SQL from its typed body by
`data::backfill`, through `jadpo_sql::form`'s operation, operator and
`case` forms, and decided as `Decided::Computed`: `migration_sql` writes a
`-- backfill <field>: by UPDATE` line, a count and one batch, then the
last step's lock, fill and `SET NOT NULL`. `jadpo_std::Migration::steps`
splits a section there, and `jadpo_runtime::migrate_reporting` runs each
step in its own read-committed transaction under `jadpo_migrations`'
lock, recording how far it got in `jadpo_migration_steps` in the same
transaction, so a stopped run carries on; `Progress` tells `jadpo migrate
apply` each batch. A computed backfill with no SQL form
is decided as `Decided::InJadpo` (`data::backfill::InJadpo`: its body as
a function of the stored fields it reads, `as_function`, and the digest
of the code it runs, `fingerprint`): its marker says `in Jadpo` and is
followed by a count, a locked read and a write, and the last step holds
a `-- fill` read and write (`Step::Mixed`). `Plan::with_backfills`
plans the latest migration's as callables of their own, and `jadpo
migrate apply` hands `jadpo_runtime::migrate_with` a `Backfills`, the
runtime's own (`runner::InJadpo`, built from `Program::backfills`),
reading and binding through the storage codec: each batch's rows run on
the runner's per-item mode through the `Executor`, and each value is
kept and checked by its field's validator (`BackfillPlan::validator`)
rather than rounded by the command, so either executor runs them the
same way. A JSON column's `Allows::json` records what its
type reads (`jadpo_graph::stored_json::Reads`, built by
`data::columns::json_reads`), and `stored_json::reads_every` decides
whether a change only widens it; one that may not is
`NeededKind::Unreadable`, a decision that may be left out:
`migration_sql` writes a `-- check` step first in the section, or, with
a backfill, a `-- rewrite` step (`jadpo_std::Work`). The plan numbers
each such field's type (`Plan::migration_json`), and `Backfills::unreadable`
reads each stored value with its codec; a refused check is
`MigrateError::Unreadable`. A structured field's backfill is always
`Decided::InJadpo`, its value written through the codec. A snapshot's
unique key records whether it counts `NULL`s as equal
(`Unique::nulls_not_distinct`, a key over a value kept in several
columns with a part that may be empty) and, for a field that may be
`none`, the condition it holds a row under (`Unique::predicate`, which
makes it a partial unique index). A unique rule added to an existing
table is preceded by a `-- duplicates <Rule>:` line and one query
(`jadpo_sql::table::duplicates`), first in the section when the table
had its columns; `jadpo_runtime` runs it where it stands
(`jadpo_std::migration::split_at_searches`) and refuses with
`MigrateError::Duplicates` while it finds records holding one value.

**A person's erasure.** `jadpo-plan`'s `Planner::erase` writes
`User.erase` as one statement (`jadpo_sql::statement::erase`, from
`writes::erase_parts` of `Erasure::stores`' share for their store), so it is
all or nothing, in the action's transaction, which runs at repeatable
read. A recursive `WITH` finds the person's record by its `id` under the
`delete` policy, whether its lifecycle hides it or not, and every record
each followed reference leads to from one found, tagging each with its
entity's number; one data-modifying part per kept entity clears its
references to the records found (a `CASE` each when it has several) and,
where an anonymising one matched, its marked fields' columns, setting
each `Generated.on_change` field to the operation's time, on records not
deleted themselves. For a kept entity whose records may belong to
someone else too, a part before it (`"last1"`) selects the records whose
marked fields go: those an anonymising reference matched whose own
references to a person (`Kept::through`) each hold none or one found.
One deletes the sign-in state (§2.6's
`SIGN_IN_STATE`, `purge::sign_in_state`) of each record found of an
entity someone signs in as; and one deletes every record found of each
entity, whatever its lifecycle, or, of an entity `Erasure::own` names,
an `UPDATE` clearing its marked fields, setting `jadpo_erased_at` to the
operation's time unless it holds one, and each `Generated.on_change` field
to that time (`"own0"`). Clearing marked fields clears the table's retired
columns too, read from the latest migration's snapshot. All the parts see one snapshot, and the foreign
keys are checked at the statement's end, when nothing refers to a deleted
record. It returns a row for each person it erased, their entity's number and
their `id`; no row is the person's
not-found failure, asked without policy as a delete's probe asks. It is
a `WritePlan` of `WriteOp::Delete` by `id`, with no refusals, so both
executors run it through the runtime's one write path, where
`WritePlan::erased` says what its rows name and `jadpo_runtime::erasure::emit`
queues a `PersonErased` for each, its payload the runtime's JSON (`entity`,
`id`, `erased_at`), which commits with it.

An audited entity among those it deletes adds a part deleting the
`jadpo_audit` rows of the records found of it, by its born name
(`text::erase`'s `audited`), and one among those it keeps a part
erasing the person's values in theirs (`text::KeptHistory`). The commit of an erasure that deleted or
cleared a `File` releases its bytes through area 16's count of holders
(§2.6, "Files and a file's run"). `crates/jadpo-cli/tests/erasure.rs`
runs a library's erasure through `jadpo test` and reads the rows and the
bytes it leaves; its tests run compiled with the interpreter's records
in the gate's compiled step.

**A delete of someone who signs in** (area 8, "Deleting someone who
signs in"; chunk 10.13b). A delete that removes records for good, by
`id` or of a loaded record, wraps its `DELETE ... RETURNING "id"` in
`jadpo_sql::statement::with_removed`, as retention does
(`purge::signing_out`), when it or a cascade from it deletes a record of
an entity someone signs in as: one statement deletes their
`SIGN_IN_STATE` rows (sessions and tokens, kept AI calls, service keys,
passkeys and ceremonies, sign-in links) beside them, following only the
cascades that lead to such an entity. `WritePlan::signs_out` says its
rows are read rather than counted, so a refused delete still asks its
probe. A lifecycle's `delete` transition keeps the record and is
unchanged. `crates/jadpo-cli/tests/signing_out_on_delete.rs` reads the
rows after a delete and a cascade, and signs a deleted member in again
through Google, interpreted and compiled.

**Past the person's transaction** (area 15, "Records in another store" and
"What erasure doesn't rewrite"; chunk P4c). `writes::erasure_plan` gives
`EventsPlan::erasure`: for each person entity a `StoreErasure` for their own
store, without policy, and one for each other store with a record that refers
to them, whose statement starts from the `id` as a parameter
(`EraseRoot::Given`) and whose first table names nothing, each with `present`,
which of an array of `id`s that store holds anything of; and the log. Each
such store has a generated subscriber, `erasure in <store>`
(`Target::ErasureIn`), the log one, `erasure log` (`Target::ErasureLog`), each
connection with a key one, `erasure at <connection>` (`Target::ErasureAt`),
tried for a month (`jadpo_std::erasure::{ATTEMPTS, WITHIN_MS}`), then `failed`,
so `jadpo deliveries` shows them as any other. `erasure::apply_delivery` runs
the statement in a transaction of its own at repeatable read, at the time the
person was erased, with the `PersonErased` of anyone else it erased and the
`FileReleased` of each file it let go of in that store's outbox; finding nothing
on a repeat, it keeps no handled record. A store it can't work in is
`unavailable`, which the delivery settles as `pending` with its backoff.

The log's entry is `INSERT_LOG` in `jadpo_erasure_log`, or a file in a store of
files under `jadpo_std::erasure::log_key` (`erasure-log/<born>/<id>`), which a
driver takes beside the keys `files::key_for` makes for `put` and `read` only,
and a new operation of the capability, `files::LIST`, finds. Each keeps the
entity's born name. `erasure::replay` reads the log a page at a time
(`LOG_PAGE`, `REPLAY_PAGE`), asks each store it has a database for which of each
person entity's entries it holds anything of (`present`), and runs `apply` for
those, at the time logged, leaving what that emits for the sweep; an entity no
longer declared has nothing to erase. `deployable::replay_erasures` calls it and
logs `runtime.erasures_replayed` when it found anyone. It runs before anything
is served: in `jadpo_host_native::deployable::start` after `check_stores`,
waiting for a store that can't be reached and stopping the start on anything
else, in its `tick`, in `jadpo dev` after its migrations, and on Workers in
`ready`, each isolate once, answering 503 until it has, unless comparing the
stores already found nobody in a log kept in PostgreSQL. `deployables::reach`
counts the log's connection as reached by every deployable (`Via::ErasureLog`),
so one on `Driver.disk` is refused on Workers.
`crates/jadpo-cli/tests/erasure_stores.rs` runs a club's erasure across stores
through `jadpo test`, reads the rows it leaves, keeps a store down to see the
delivery retried, shown and retried by an operator, and restores each store to
see the replay erase again and a second one find nothing; its tests run compiled
with the interpreter's records in the gate's compiled step, and a deployable's
start in `deployable.rs`.

**What a backup service reads, and what a restore needs (chunk O5).**
`erasure_log: { reader: }` is checked in `jadpo_check::privacy` (a
`SigningKey` setting no other `config.<name>` in the project reads,
`data.erasure_log_reader_invalid`), and the plan gives `ErasurePlan::reader`
its path (`Privacy::reader_path`, the privacy path and
`erasure::READER_SEGMENT`) and the setting's number. The route trie takes the
path as one of the runtime's own (`Routes::with_erasure_log`,
`Found::ErasureLog`), answered in `http::respond` after health and the
webhooks, counted by address first; `http::erasure_log` checks the bearer
key against the ring `Keys` holds for that setting, `_PREVIOUS` included, as
`verify_hmac` of a fixed label under the key sent, so the comparison takes
the same time whatever it finds, and reads a page through
`erasure::log_page` (`READER_PAGE`, a store of files' times read from each
entry's file). `routes::table_problems` refuses a route of the app's own at
the path. Each `ResealPlan` carries `probe`, `jadpo_sql::reseal_probe`: the
first and last `write::KEY_PROBE` values by `id` against the current and
previous key's identities. `deployable::check_field_keys` runs it after the
replay, natively in `start`, on Workers in `ready` and in `jadpo dev`, and a
value under neither key is the problem `field_key_missing`.

**Logs and access records.** `jadpo_runtime::logging` writes what the
runtime records about a person's data through `Host::log`: a deployable's
standard output or console, or a test's record so the two executors'
events are compared line by line. `Hasher` keys a value's hash with the
record's key in a test, else the run's own (`test_run::HashKey`, which
`jadpo-test` draws once a process and gives every run, record or not, and
a test Worker with each test), else `JADPO_LOG_HASH_KEY`, else one drawn
per process.
A plan's `FailurePlan` field says it is `hashed` when the flow walk finds
personal data reaches it, by the same walk that follows values to a
connection (`exits::failure_fields_holding`); a `Select` carries
`SensitiveRead` for a sensitive field it selects or searches, with the
columns that name the record and its person, and an access record is one
event per row.

**The audit trail.** `jadpo-plan`'s `Planner::audit` gives each write of
an audited entity a `jadpo_std::audit::AuditPlan`: the fields an entry
records (every field but `id` and the server-only ones, each with its
JSON codec when it is JSON-held), and, for an update or a delete, a
`SELECT` of every column by the `id` its `RowCheck` names, `FOR NO KEY
UPDATE`, or `FOR UPDATE` before a delete (`text::audit_before`), decoded
as the write's own returned row; a lifecycle's `delete` transition, which
returns no row, reads the record again after it. `jadpo_runtime::write`
runs that read after the transaction opens and before the write, so the
row it locks is the one the write changes at either isolation level, and
once the write has changed the row `audit::record` adds the entry with
`INSERT_AUDIT`, its `seq` one past its record's last, in the same
transaction: each field's value before and after as canonical text
(`jadpo_value::standard::from`, a variant's name, or the field's JSON),
only those that differ; who from the caller's parts; the outermost
action from the frames; the request's id and the trace's. With
subscribers, which the plan lists from `jadpo_check::events::subscribers`,
it emits `AuditEntryRecorded` into the action's outbox, its payload the
runtime's JSON, read back by `audit::read_payload`. `Planner::history`
plans each audited entity's `HistoryPlan`: one `SELECT TRUE` of the
record by `id` under its lifecycle and `read` grant, with a `Bool` per
field whose own `policy:` narrows reading (`text::history_access`); the
sites decode `Decoded::History`, which the interpreter's
`Target::History` and the compiled `rt::history` run through
`StoreOp::History`. `audit::history` asks that unless the call has no
caller, gives an empty page with no row, then reads 26 entries newest
first with `HISTORY_ENTRIES`, after the cursor's `seq`, the page's tag
the entity's born name's, leaving out the fields the caller may not
read. The retention is a `PurgeKind::Audit` plan of the entity's, after
its others (`text::audit_purge`, by born name and `at`).
`crates/jadpo-cli/tests/audit.rs` runs the trail through `jadpo test` and
reads its rows, its erasure and its retention's batches; its tests run
compiled with the interpreter's records in the gate's compiled step.

What a history keeps (chunk B16). An `AuditedField`'s JSON codec is its
field's wrapped in `files_as_audited`, so `audit::text_of` writes each
`File` the value holds, however deep, as an `AuditedFile` (`id` from its
key, `name`, `size`, `digest` from its hash), after `audited_files` turns
each `File` record into one; a field holding a `PasswordHash`
(`jadpo_check::types::holds_password_hash`) is `sealed`, kept as changed
with no value. A field with its own `retention:` names its `since:`, and
`audit::record` writes the earlier of that field's values before and after
into its change's JSON as `since`. Its `PurgeKind::FieldRetention` plan
clears the record's value inside `text::with_history_copies_blanked`,
which blanks every copy those records' entries hold in the same statement,
and a `PurgeKind::AuditField` plan after it blanks, in batches, each copy
whose `since` is before the cutoff (`text::audit_field_expiry`). A delete
of a record whose cascade reaches audited records carries a
`CascadePlan` (`Planner::cascades`): for each audited entity it deletes
records of, or whose `OnDelete.cleared` reference it clears, a
`text::cascade_reach` query walking the cascades from the record's `id`
(the purge's `cascades_from` numbering), read and locked before the
delete by `audit::cascade_before`; once it has run, `audit::record_cascade`
writes each as `.deleted` or, read again, `.updated`, with `cause_entity`
(born name) and `cause_id` columns, which `history` gives by the entity's
name now. An erasure's statement rewrites the history of each audited
record it keeps (`text::KeptHistory` on a `Keeps` or an `Own`): each value
of a reference naming a record it deletes, and of each marked field it
clears there, becomes `<erased>` (`jadpo_std::audit::ERASED`), from the
same snapshot; a person's own record kept field by field keeps its
history rather than having it deleted. `crates/jadpo-cli/tests/audit_kept.rs`
runs these through `jadpo test`, compiled too, and reads the rows, the
erased values and the field's retention's batches.

**Lifecycles and purge.** `jadpo-plan`'s `Planner::access` adds an entity's
`visible:` to every query, `get`, child include, update, delete and
transition, never to the parent an include reads, which stays readable
while hidden (area 6, "Children and parents"), and `"jadpo_erased_at" IS
NULL` on an entity that keeps an erased person's record to all of those,
the parent included, and every sign-in lookup, unless a query says
`include_erased: true` (`Reach::Erased`); `clock.now` in it is the operation's
clock, sent as a parameter. A transition's statement is an `UPDATE` of the
fields its `set:` gives (fixed values and `clock.now` parameters) and every `on_change` field, with its `when:` in the `WHERE`
when it can refuse a visible record; a create fills each owned field from
`initial:`, or `NULL`. A guarded transition's plan carries a `Guard`: when
the update changes no row, the runtime asks with its `SELECT 1`
whether the record is there and visible, and a row is the refusal its
`conflict:` arm maps (listed among the plan's refusals as `when:
Entity.transition`), otherwise the not-found failure or the fault as for
any write. An update by `id` whose `set:` maps the rules a construction
over stored fields can break (area 6, "A one-step update that refuses";
chunk Q2b) has them as `ConflictArm`s after its `conflict:` arms, each
with a `StoredRule` naming its construction and rule; its statement's
`WHERE` holds the worked-out value to each bound
(`Planner::rule_holds`), and its `Guard` selects whether each rule holds
now, a column each (`Guard::rules`, listed among the refusals as `min:
Product.stock`): the first that doesn't is that arm's refusal, and a row
whose every rule holds is a concurrent change. The probe asks afresh, so
the update loads no record. An entity's `RecordVersion` field (area 6, "A
change made from an old copy"; chunk Q16) is written `1` by a create and
`"version" + 1` by every update, transition and erasure that changes the
record (a patch only when it supplies a field), and by each backfill and
refit's `UPDATE` (`table::with_bump`); a migration adds one to a table
`NOT NULL DEFAULT 1` and drops the default. `expected_version:` adds
`"version" = $n` to the `WHERE`, and its plan's `VersionCheck`, asked when
the write changes no row and before any `Guard`, selects the record under
its lifecycle and policy with another version: a row is the refusal mapped
under the version (`version: Todo.version`), and none leaves the write to
be classified as without it. In Redis the version is read from the
record's revision (`redis::versioned`), and a write with `expected_version:`
compares it where it is made and is held to that revision at the commit.
A rule across an entity's fields (area 5,
"Rules across an entity's fields"; chunk Q14) is a `Kind::Rule` node under
its entity with a typed body, as an object's is, lowered to a
`CrossRule`; an arm mapping it is keyed by that node and listed among the
refusals by its check's name, `<table>_<rule>_rule`. A create, a change
to a loaded record and a change by `id` giving every field the rule
reads carry a `KeptRule` (`WritePlan::rules`): each field's value as
the record would be written, from the write's inputs, the loaded record,
the clock or a lifecycle's `initial:`, run by
`jadpo_runtime::write::rules_kept` before the statement on both
executors. A create that gives a supplied `id` (area 5, "Ids the client
makes"; chunk F2) carries a `SuppliedId` (`WritePlan::supplied`): where
the id comes from and the position of its identity's refusal, the
table's primary key `<table>_pkey`, which `rules_kept` raises first for
an id that isn't version 7 or whose time is more than
`SUPPLIED_ID_AHEAD_MS` after the clock. Any other change by `id`, and a transition, hold the rule's
exact SQL form (`jadpo_check::data::entity_rules::rule_sql`, each field
the write sets replaced by its new value) in the `WHERE`, and the `Guard`
selects it after a one-step update's rules and a guarded transition's
`when:`, rebuilt in the probe's own numbering (`How`). Each read holding
every field a rule reads carries a `ReadCheck` (`Select::rules`,
`Returned::rules`), run by `jadpo_runtime::read::rules_held` on each row.
The source schema holds each rule with an exact SQL form as a `Check`
whose `RuleHeld` keeps its conditions; `set_rule_checks` makes a new
table's at once, records one added to a table with rows `waiting` until
the next migration, and joins a changed rule's old and new conditions
with `OR` until the next migration, which `Schema::same_but_deferred`
counts as no drift. A total (area 5, "Totals the runtime keeps"; chunk
Q17) is read with its entity as names (`data::totals::written`) and
checked once every entity is read (`data::totals::totals_read`, a
`Total` each: the counted entity, its reference, the summed field, the
condition as a lifecycle condition on the counted record, and whether a
record added can pass its bound). Executors never move one: the database
does. The source schema records it on its column (`Column::total`, a
`TotalHeld` of the counted table, its reference column, the summed
column and the condition as SQL) with `DEFAULT 0`, and its bound in a
check named `<table>_<column>_total`; `jadpo_sql::totals` writes one
function per counted table and three statement-level triggers that run
it after each `INSERT`, `UPDATE` and `DELETE` with the statement's rows
as transition tables, moving each total by what they add and take off, a
row at a time in key order. `migration_sql` makes a new counted table's
with it, and an existing one's in a step of its own at read committed
with the table locked against writes, working each new or changed total
out from the rows there after a `-- breaks` count of those its bound
refuses. A create leaves a total's column out; the classifier makes a
`23514` on a `_total` check a conflict, which the write's refusals map by
that name (`Kind::Field` of a total), its arm required by
`Breach::Total` on a create or a change to what moves a record into a
total with a bound, unless the write's fixed values leave the record out.
A write to counted records, its cascade and a purge clear the caches of
the entities their totals are kept on, whole (`Tables::totals_of`).
`policy::outputs` proves a total as a stored copy, carrying what is known
of its readers down to the records it counts (`Prover::down`).
`jadpo_runtime::purge(host, plan, now, batches)` is purge's
entry point, outside every action: batch after batch, each its own transaction, one
`WITH "jadpo_due" AS (SELECT ... LIMIT 500 FOR UPDATE SKIP LOCKED) DELETE
... WHERE "id" IN (SELECT "id" FROM "jadpo_due") RETURNING "id"` (a `WITH`,
since PostgreSQL may run a locking query inside the `IN` again for each row,
and pick more than 500) of hidden records whose `since:` field is older than `now`
less `after:` (strict `<`, for literal and configured retention
alike), oldest first, leaving out with `NOT EXISTS` any a
`restricted` reference holds, directly or through a cascade, until a batch
comes back short (through every chain of cascades, and,
when one leads back to an entity already on it, such as a folder inside a
folder, through a recursive query that follows the cascades as deep as
the data goes); it returns each batch's count (`Purged`). A run stops after `batches` batches (`PURGE_BATCHES`, 20, for the
schedule) and says whether it `finished`, so a Workers cron run can't
overrun however much is due, and the next run carries on; the budget is a
batch count. Retention (area 15) is planned beside it as more
`PurgePlan`s of the entity's, each with its `PurgeKind`: an entity's
`Retention`, the same `DELETE` of records, hidden or not, whose `since:`
is older than the cutoff, wrapped, when it or an entity it cascades to
is one `principal { }` names, in a `WITH` (`statement::with_removed`)
that deletes the rows of `jadpo_sessions`, `jadpo_service_keys`,
`jadpo_passkeys`, `jadpo_passkey_challenges` and `jadpo_sign_in_links`
its store holds for the records it deleted, and, for those reached
through a cascade (chunk P4), for the records a recursive part finds by
following the cascades that lead to them from the records deleted, in
the statement's snapshot; and a
field's `FieldRetention`, an `UPDATE` setting every column of the field
to `NULL`, and each `Generated.on_change` field to the run's time, on the
oldest records holding a value whose `since:` is older than the cutoff.
An event's or an email's field's is an `EventField` plan for each store
whose schema holds the outbox, and a `ParkedField` plan beside it where
the store holds parked queue messages: an `UPDATE` of the oldest 500
rows of the event whose payload, or whose body read as a JSON object,
holds a value at the field's name and whose `since:` reads as a time
before the cutoff, `jsonb_set` putting JSON `null` there, the event's
identity key and both names bound, and `pg_input_is_valid` keeping a
body or a time that doesn't read from failing the batch.
The plan holds an entity's in the order a run applies them, its
retention, its purge, then its fields'. Area 12's hourly purge schedule
calls `jadpo_runtime::purge_all` with them and their periods as the
program started with them (`Plan::purges_of`, from `Started`), which
runs each in turn, sharing the run's batches, until each comes back
short or the budget is spent; `items` counts the records deleted and
the values cleared. A live test calls purge directly
(`crates/jadpo-cli/tests/lifecycle.rs`), stopping one run at its budget,
another runs it on the tick (`crates/jadpo-cli/tests/purge_schedule.rs`),
and `crates/jadpo-cli/tests/retention.rs` runs retention on the tick
twice, by the interpreter and by the compiled executor on the plan's
canonical bytes, and shares one run's batches.

**The HTTP component** (`jadpo_runtime::http`). A host
hands it a `Request` (method, path, query string, headers, body, the
client's address) and sends the `Response` it gives. It counts the request
against the default rate limits (`RateLimits`: 120 a minute per address
and 600 a minute per signed-in caller, fixed windows in a bounded amount
of memory, the oldest counters dropped first; the host counts them,
`Host::rate_limit`), routes by the route table (a fixed segment beats
a placeholder, found in the route trie, §2.5; 404 `route_not_found`, 405 `method_not_allowed` with
`Allow`; `HEAD` as `GET` without the body, keeping none of the events its
action emits (`Ctx::set_serves_nothing`, chunk Q16), `OPTIONS` with
`Allow`; then 412 `precondition_failed` for `If-Match` or
`If-Unmodified-Since`, before anything runs),
decodes each placeholder and the input with the route's codecs
(`jadpo_value::json`: each problem as `{ field, rule }` by its path in the
input, 422 `invalid_input`; a body that isn't JSON, 400
`invalid_request`), runs the action through the executor, inside the
runtime's action boundary, or the query through `store`, and writes the
output, or the failure envelope with the client fields' codecs, the status
the failure's kind sets and `request_id`, which `x-request-id` repeats; a
fault is 500 `internal_fault` and travels on the response for the host's
log. An API that lists origins (`allowed_origins:`, area 7) gets its CORS
headers from `http::cors` as the answer leaves the component: the
request's scope (its route's API, else the longest prefix's; a store of
files' address any API's; none for the runtime's own paths) is found before
it runs, each API's origins are read from their settings once as the
program starts (`Started::origins`), and a listed origin's preflight is the
`OPTIONS` answer with the CORS headers added from its `Allow`. The
component is the same for both executors and every host; route
tests (§2.5) drive it with a request built from typed values.
`jadpo-host-native` serves it (`http::serve`): one listener whose thread
hands each connection to a worker, and one current-thread tokio runtime
per worker, each with its own handler and stores; hyper reads and writes
HTTP/1.1. The acceptor awaits the listener, hands connections
out in turn, and the workers share one rate-limit table (§2.5, "Native
accept and one rate-limit count"). `NativeHost` gives each store by name,
the operating system's randomness and tokio's timer. What a host does with a request and a tick is the runtime's
(`jadpo_runtime::serve::Serving`, over any executor, whose plan gives
the route table and codecs, `Plan::app`): it answers with `serve_request`,
hands what the response left to `runner::after_response`, runs the tick,
and tells an `Observer` of each request and tick. The native server's
handler that serves an application is `jadpo_host_native::http::AppHandler`,
`Serving` on a `NativeHost` with that host's deferred work, tracked ticks
and drain; Workers' fetch event calls the same `Serving`, one a request
on that invocation's host sharing the isolate's `http::Worker`
(`Serving::sharing`), and its scheduled event ticks
through it ("The cron on Workers"). `jadpo dev` runs the interpreter on it, swapping in each
save that checks cleanly, and only observes it to print its lines. A
stopped server drains (`Server::stop`): it accepts nothing more,
its timer starts no more ticks, and each worker waits, at most
`DRAIN_GRACE` (10 seconds), for its handler's background work
(`Handler::drain`, `NativeHost::drain`, which counts what it runs with
`NativeHost::track`) to stop and give back what it holds, its budget
ended through `Host::stopping`; it first waits as long
for its connections to give the answers they owe (§2.5). `stop_signals`
turns SIGTERM and SIGINT into that stop, a second ending the process at
once; `jadpo dev` stops on them, and where they can't be watched says so
once (`cli.signal_handler_failed`) and serves without them.
`name_instance` names the process for the leases it takes, its host name
and process id, as each `jadpo` command and native deployable starts
(`jadpo_runtime::instance`); `WorkersHost::new` names its isolate at
random. A schedule's claim writes the name to
`jadpo_schedules.lease_holder`, and its release clears it.

**What an invocation did** (area 16, "Telemetry"). `Ctx` keeps one
list of spans for the invocation it runs (`jadpo_runtime::spans`), in
the order each started: a span for each action, read, write and outside
call, with its kind (`Action`, `Read`, `Write`, `Call` with its
connection and operation), where it is as a frame of the program
(`callable` and `site`: an action at its declaration, anything else at
its own site in the callable on top; none for what the runtime does on
its own behalf, as a route's query), its start and end on
`Host::monotonic_ms` (`None` on a host without one), the records a read
gave or a write wrote, and how it ended (`Ended`: a value, a failure's
code, a fault's classification, or `Open` for work its invocation
abandoned, as a route past its deadline does). Each kind is appended in
one place, so neither executor adds any: an action in `action` at the
boundary, from its first run to its last (`ActionBody::callable`, which
only a program's own action gives, so a store operation's boundary of
its own or the request guarantees' keep none), a read or a write in
`store`, and an outside call in `outside::send`, the one seam
`effects::call` and every provider, model and file call goes through,
its retries inside it; an executor's call site sets its frame's site
first (`calls`). Past `MAX_SPANS` (10,000) an invocation counts the
spans it doesn't keep (`Spans::dropped`), so long background work holds
a bounded list. `serve_request` hands a request's spans on its
`Response`, and `Serving` gives them to its `Observer` through
`Answered::spans`; a test's run adds them to its record
(`record::Entry::Span`, without their times), so the differential run
holds both executors, natively and inside workerd, to the same spans.
They carry places and codes, never values. Timelines, telemetry's
spans, `watch` and access records read them rather than keeping lists
of their own; the development call log (`Host::call_log`) and a
record's steps (`Ctx::steps_reached`, `Response::steps`) stay for what
a span leaves out, a call's request and answer and a step's place in
its record.

**Services run by Jadpo** (area 11, "Services"; chunk K11). A
connection to a package with `runs:` and no `host:` is planned as
`Address::Service`, with its `ServicePlan` (image, port, granted hosts)
on the `ConnectionPlan`. The runtime asks the host for its address
(`Host::service_address`), which nothing a setting holds can move, and
with none sends to `http://<connection>.service.invalid`, so the call is
the provider down and a test's fake answers it as any other.
`jadpo_host_native::services` is the engine's client, std-only HTTP/1.1
over its Unix socket: it finds the engine, makes the app's network with
address translation off, pulls by digest and creates each container with
the four settings. `jadpo dev` (`dev_services`) starts each accepted
service, keeps `NativeHost::with_services`' addresses current on every
reload and removes what it started when it stops; its call log names
the source `service`. Its tests run against an engine double on a Unix
socket (`jadpo-cli`'s `services`).

**Services in production** (area 11, "How a native deployable runs its
services"; area 14, "`jadpo services`"; chunk K11b).
`jadpo_host_native::supervisor` supervises one process's services:
`want` starts one (or uses one already running its image under its
name), a thread checks each every second and starts afresh one that
stopped or turned unhealthy, waiting a second doubling to a minute,
`start`, `stop` and `restart` act for `jadpo services`, and `shutdown`
removes what it started; with `relay`, a thread per service follows its
output through the engine (`Engine::logs`, which reads the engine's
framed stream as it comes). `jadpo_host_native::control` is the control
socket `jadpo services` asks, a `Controlled` behind a Unix socket of one
JSON line a request. A native deployable's
`deployable_services` names its services from `Deployable::qualified`,
the app's and the deployable's names the generated crate carries, starts
them before it listens, hands every worker's host their addresses, logs
each event and sends it with its OpenTelemetry logs from a thread with
its own program, and drops them after serving stops. `jadpo dev`'s
`dev_services` keeps its acceptance rules and asks the same supervisor.
`jadpo build` writes `compose.yaml` (`jadpo-cli`'s `compose`). The
deployable's test runs a built binary against the engine double
(`deployable::a_deployable_runs_restarts_and_removes_its_service`).

**A service's granted hosts** (area 11, "How a service reaches the hosts
it is granted"; chunk K11c). `jadpo-gateway` is the egress gateway's one
program, std-only: DNS answers (`dns`), the server name of a TLS
ClientHello (`tls`) and a request's `Host` (`http`), which addresses are
public (`address`), and `Gateway`, run as the gateway (`pass`,
`answer_dns`, connecting `Through` its way out) or the way out
(`way_out`), each connection's service found by looking its container up
by name (`Peers`). `deploy/gateway/Dockerfile` compiles it with `rustc`
alone into an image with nothing else, and `gateway-image.yml` tests it
with `deploy/gateway/smoke.py` before publishing it.
`jadpo_host_native::services::GatewaySpec` names the two containers, the
egress network and their commands; `Engine::run_gateway` creates them and
gives the gateway's address, which `run` sets as a service's DNS. The
supervisor keeps one gateway for the services held (`gateway_up`, every
pass and before a service granted hosts starts), and `want_all` holds
every service before starting any, so the gateway starts once with every
grant. Its tests are the crate's own, against listeners on this machine,
and `jadpo-cli`'s `services` and `deployable` against the engine double.

**Request timelines** (area 17, "The request timeline in `jadpo dev`";
chunk E0). `jadpo_runtime::timeline` keeps what a span leaves out, for a
host that asks (`Host::keeps_timelines`, `jadpo dev`'s native host) or a
test that keeps its trace (`Ctx::keep_timeline`, `--keep-failed`). Its
`Watch` rides on the context's `Capabilities`, which wraps each
transaction the boundary begins (`Capabilities::watched`), so every
statement either executor runs is kept, under the innermost span open
(`Spans::innermost`, set as each span begins and ends), with its SQL, its
parameters shown by area 4's rule (`Hasher`), the rows it gave or
changed, and each transaction's end; an outbox insert is kept as the
events it writes. `store` names a read or write span not inside a query
(`Todo.get`, `Todo.update`), and `logging::rejected` keeps the failure
that ended the invocation with its frame. Each hook is a cold call out
of line behind one check (`Capabilities::watching`), so a deployable's
stack, which a WebAssembly module has little of, keeps no room for it.
`serve_request` hands the timeline, with the caller, to its host
(`Host::timeline_kept`, by request id), which `jadpo dev`'s gives the
request's line; `timeline::document` makes the
versioned document of spans and what was kept, which `jadpo dev` (with
the request, its route's place, calls, steps, fault and flags) and
`jadpo test` (`jadpo_test::kept_trace`, with the test) keep and `jadpo
trace` reads. Every delivery attempt reaches the call log
(`DeliveryAttempt`, with its event, trace and time), which `jadpo dev`
keeps for the timeline of the request whose trace it carries.

The developer console (area 17, "The developer console"; chunk V1) is
`jadpo-cli`'s `console`, which `jadpo dev` serves on a thread of its own.
Each page is drawn whole from the files when it is asked for, through the
readers `jadpo trace`, `logs`, `metrics` and `email` use; its script asks
`/state.json` for a stamp of those files every two seconds, and fetches
the page again when it changes. A span's `startMs`, its offset from the
first, places each step along its request's time.

What else the timeline shows (chunk E2). A statement's parameters carry
only SQL types, so the store's caller says which hold an enum's variant:
the plan marks a variant a condition compares with
(`Source::StoredVariant`, `WriteSource::StoredVariant`, through
`jadpo_sql::Bind::variant`), and a read or a write tells a transaction
that is watched (`Transaction::watched`) which parameters, those or an
argument or input that is a variant, before it runs the statement
(`Transaction::variants`), which only `Watched` keeps; a store ignores
both. A change made from an old copy's probe selects the version the
record holds (`VersionCheck::expected` names the parameter holding the
one expected), and both are kept under the write's span
(`Ctx::timeline_version`, on PostgreSQL and Redis). A step's record
notes `recorded` as its row is written and `sent` as it goes out, each
kept on the step's trail as a later state replaces it
(`steps::Shown::trail`). A delivery attempt carries its run's spans
(`timeline::attempt_spans`, from the span it began at), and `jadpo
call` gives its invocation a trace of its own and keeps each attempt it
set off, as `jadpo dev` does, so its timeline lists them.

**`jadpo why`** (area 17; chunk E0b) reads those documents, the compiler's
view of the project and the local database, in the CLI alone. The
timeline keeps three more things for it: whether the failure that ended
an invocation was concealed by policy (its `concealed_by` field), each
event's outbox id from the outbox insert's parameters, and what a cache
did for each display read (`Ctx::cache_seen`, out of line, called where
`caches::read` and a record cache decide), which a test's record also
keeps as a `cache` line, so the differential holds both executors to
it. `Ctx::set_caller` keeps the caller as they sign in, since a request's
caller is cleared before its timeline is handed on. A delivery attempt
carries its outbox id and its failure's code.

**Telemetry** (area 16, "Telemetry"; chunk O1). `jadpo_runtime::
telemetry` sends what an invocation did over OTLP as JSON, built
entirely from what the runtime already keeps: a span's parent is the
innermost span open when it began (`Span::parent`), and what code
records through `telemetry.` is kept on `Ctx` (`Recorded`, at most 64
notes and 1,000 points) by `telemetry::record`, the one entry point
the interpreter's `Task::Record` and compiled code's `rt::telemetry`
call, its `Recording` carried at the call's site by the graph's
`Callee::Telemetry`. A host holds a `Telemetry` (`Host::telemetry`):
natively one a worker, built by `deployable::telemetry` from the plan's
`TelemetryPlan`, the settings and the standard `OTEL_*` variables over
`NativeFetch`; on Workers one an isolate over `WorkersFetch`; under
`jadpo dev` one a worker that keeps every payload in
`build/dev/telemetry/` (`Keep`) and sends only with
`--export-telemetry`. `Serving::handle` hands it each request but a
health check (`Telemetry::answered`), which decides from `detail:`
whether the whole trace goes (failure, fault, a threshold's
per-request limit, a route new to the thread, or within its samples),
encodes the trace, the request's metrics with delta temporality and
the log events kept since the last send (`otlp`), and defers each
`POST` through the host's `Transport` (`Host::defer`, `waitUntil` on
Workers). The host's log hands it each event (`Telemetry::log`), at
the level `level_of` gives; a tick sends what was logged since. Every
duration a threshold names is a histogram bucket (`RuntimePlan::
buckets`). A start with nowhere to send fails
(`deployable::start`).

**Background work in telemetry** (area 16, "What is sent"; area 12,
"Watching schedules"; chunk O7). A schedule's run and a delivery's
attempt are `telemetry::What::Schedule` and `What::Delivery`, encoded
by the same `otlp::traces` and `otlp::metrics` as a request: a run's
root span is `INTERNAL` in its own trace, a delivery's `CONSUMER` under
the span its event carried. `schedules::run_claimed` and the runner's
`drive` hand each to `Telemetry::ran` from the fresh `Ctx` it ran in,
the delivery's span the one `run_job` (or a publish) made, kept on
`Background::delivery_span`; `ran` keeps the payloads as pending rather
than deferring them, since a native host's deferred work is taken only
after a response. `Serving::tick` waits for `Telemetry::ticked`, which
logs each alert the tick raised, adds `otlp::ticked` (skipped ticks,
`Ticked::waiting` from `schedules::WAITING` across the stores, measured
only when the program has telemetry, and the unfinished-record gauges)
and sends it with what is pending and the logs; the runner's
`invocation` waits for `Telemetry::left` before it ends. A native
deployable's `tick` command builds its host's `Telemetry` as a server's
workers do.

**When the collector can't be reached** (area 16, "When the collector
can't be reached"; chunk O6). `Telemetry::answered` and `flush` hand
one `Sender` to the host's deferred work: it sends what is new while
nothing waits, and keeps it in the program's `telemetry::unsent::Unsent`
while something does or the collector can't be reached
(`Delivery::of`: no answer, 429, 502, 503 or 504), then sends what
waits, oldest first, `MOST_A_SEND` at a time, holding the buffer's
`claim` so one sender at a time takes it. `Retry`, one a program thread,
waits 1 s doubling to 60 s between tries. What was dropped is kept as
counts (`Dropped`) and posted as `otlp::dropped`, a metrics payload of
its own, once the collector has taken something, counted off when it is
taken. Workers keep the default, `InMemory` (4 MiB); a native
deployable makes one `jadpo_host_native::unsent::OnDisk` as it starts
(`telemetry_unsent`), shared by every worker as `Arc`, in the folder
`unsent::folder` names below `JADPO_TELEMETRY_BUFFER`, each change made
holding the folder's `.lock` and each sender holding `.sending`
(`File::lock`), so processes sharing it never take one payload twice;
`jadpo dev --export-telemetry` makes one in `build/dev/telemetry/
unsent/`.

**Trace context from outside** (area 16, "Trace context and request IDs
from outside"; chunk O2). `telemetry::incoming` reads what a request
brings, each header one line within 256 bytes in its own format or not
at all: the HTTP component keeps it on `Ctx` (`Outside`) and starts the
request's own trace whatever it names; once its caller signs in,
`Ctx::continue_trusted` makes the trace a span of the named one when
`TelemetryPlan::trusted_apps` lists the service's subject. The
response carries the trace, the parent it continued or the link it
didn't (`Response::link`), and the root span's outside attributes: each
`jadpo.external_id.<source>`, and a signed webhook's
`jadpo.provider.request_id`. A package call's answer has its provider's
request ID read by the package driver into `provider::Answered`, a slot
its request's clones share, from the header `Reading::request_id` names,
and `outside::send` moves it onto the call's span (`Span::request_id`).
Both executors go through the one component, so neither does anything
of its own.

**Trace context on Jadpo's own calls** (area 16, "Jadpo's own calls to
the apps it trusts"; chunk O8). The plan marks a package connection
`ConnectionPlan::trace_context` when `trusted_apps:` names it, and
`outside::Sending::provider` carries the mark to `outside::send`, which,
with the work's trace on `Ctx`, draws a span id for the call's span,
keeps it there (`Span::sent_as`) and sends `traceparent` naming it on a
copy of the request; no other call, an `ai` call's among them, carries
one, and `tracestate` is never sent. `telemetry::otlp::traces` sends
that span under the id it was named by, so the called app's spans nest
beneath it. A published event follows the same list (chunk O9): the plan
marks `Target::Publish`'s `trace_context` when `trusted_apps:` names its
connection, and the runner hands `publishing::published` the delivery's
`traceparent` only then, so a webhook's header and a queue message's
member are left out for any other destination; `Target::Webhooks`, a
customer's address, is never handed one. The delivery's span is drawn
either way. `trusted_callers:`, the list's old name, is
`telemetry.settings_invalid` with the edit to `trusted_apps:`
(`telemetry::Reader::renamed`).

**The manifest protocol** (area 16, "The manifest protocol"; chunk O3).
`jadpo_graph::manifest::build_manifest` is the build manifest's view for
one deployable, the nodes `Reached::callables` holds that have a place,
without descriptions, digests or edges, and `roles` (chunk O4):
`jadpo_check::policy::sight::sights` takes each role held across the
whole application and asks of each action and query reached, and each
route served, what route checking asks (`reach::reached`, `line_gate`,
`query_gate`), counting a grant only when it names the role,
`Access.authenticated` or `Access.public` and the effect isn't on a
tenant's records. `jadpo manifest send` makes each
deployable's program as `jadpo build` does (`stamp::program`) for its
build id, reads the endpoint and credential with `telemetry::
destination_by_variable`, which reads only those two settings, and
`PUT`s it through the HQ client (`hq::request_retrying`), which takes
plain `http://` to any host for a telemetry endpoint, as the runtime
does. `manifest_protocol` holds what a manifest must be
(`check_manifest`), the sample build and the conformance test `jadpo
manifest protocol` runs, request by request against a live endpoint;
the CLI's tests run both against a product double
(`tests/support/fake_product.rs`), one switch for each way a product can
differ. Each callable's node carries its `flow` and the manifest the
build's `routes`, in table order (chunk E1, below).

**Request paths** (area 16, "Path IDs"; chunk E1). The plan holds each
callable's `jadpo_std::path_ids::Shape` (`RuntimePlan::paths`, made by
`jadpo_graph::flow::shape` from the body and its numbering, which an
executor gives through `Executor::path_shapes`): the radix of each digit
its frame writes, its calls to bodies by site with their callees, and its
identity, a hash of its key and content digest. The HTTP
component starts a request's `path_ids::RequestPath` once its route is
found (`Ctx::record_path`), and every `Ctx::enter`, `leave`,
`leave_stopped`, `branch`, `turn`, `turned` and `cut` both executors
already make adds to it, kept by frame: compiled code now makes those
calls in every build, not only a test's. A frame left by a stop is left
with `leave_stopped`, which keeps the site the frame stood at. The path
is written once the action ends (`Ctx::finish_path`, in the route's run),
before its failure's event, as a mixed-radix number in decimal and a key,
`jadpo_std::path_ids::write`, and carried with what the root span keeps
from outside (`Response::path`) to the root span, `operation.failed` and
the timeline. Its state is one box on `Ctx` with a test's paths
(`path_ids::Tracked`), its hooks are out of line, and nothing answering a
request holds across a wait grows for it: in a WebAssembly module's debug
build every such word is held once for each future around it, and the
guest house's route tests on workerd come within its stack's reserve.
A test keeps each request's path in its record (`Entry::RequestPath`),
so the differential run compares every route test's paths across the
executors. `jadpo_graph::flow::Flow` is a callable's shape with its
steps, which the manifest protocol carries; `flow::read` and `flow::draw`
read a number back against it, and `jadpo path` draws what they give
from the manifest's own JSON. Proved by `crates/jadpo-check/tests/flows.rs`,
every way of a body drawn back from its number, and by
`crates/jadpo-cli/tests/path_ids.rs` and `deployable.rs`, each request's
path drawn from `jadpo dev` and a native deployable alike.

**Path coverage and recorded requests** (area 17, "Coverage by path" and
"Replaying a production request"; chunk E1b). A test's context keeps each
request its routes answer with its path, status and code
(`Ctx::keep_requests`, `path_ids::RequestRun`), which `test_run::Ran`
hands to `jadpo-test`, whose `Run::paths` counts each route and key once
for the footer, `--full` and `--json`. A deployment whose environment sets
`JADPO_RECORD_FAILING_REQUESTS=true` (`recording::wanted`, read once per
`Worker`) keeps a timeline and a tape of random bytes for each request
(`recording::start`) and logs `request.recorded` for one a route answered
with a failure, a fault or a 5xx (`recording::finish`): its values tagged
as `jadpo dev`'s kept requests are, but each field and placeholder the
plan's `RouteTable::personal` names as holding personal data written as
the log's keyed hash. A request for a page or a form is followed without
the variable (`http/reports.rs`, unless it is `false`): `limited_request`
hands each call of the app's routes to the request's `Trail`, whose watch
keeps no statements (`timeline::Watch::lean`), `reports::settle` finds the
call that went wrong once the page is answered, and `reports::log` writes
that call's values with stand-ins (`observability/standins.rs`), once for
each fingerprint (`Host::reported`). `jadpo replay` writes the test `jadpo test new
--from` would from it (`capture::replaying`) and runs it through
`jadpo_test::Options::replay`: the project loaded with the test beside its
files (`jadpo_db::load_with`), no record of the run written, and the
recorded bytes given by `Ctx::replay_random_on_request` once the request's
route is found. Proved by `crates/jadpo-cli/tests/path_coverage.rs` and
`replay.rs`, and in `deployable.rs` from a native deployable.

**What a page's browser reports** (area 17; chunks PG16 to PG18).
`page.js` notes what is done on the page and sends it when a script fails or
the page is wrong (`check`). `http/browser.rs` keeps what each answer was drawn
from (`Drawing`, written by `runner::Deferred::Page` once the response has gone)
and reads a report against the plan, so nothing the app doesn't have is logged.
`jadpo_test::pages` replays one: `served.rs` serves the project's pages on a
`Harness` whose `Host::stands_in` answers each of the page's calls, and
`chrome.rs` drives Chrome over `--remote-debugging-pipe`. Proved by
`crates/jadpo-runtime/tests/page_script/page.test.mjs` and
`crates/jadpo-cli/tests/page_reports.rs`.

**Speed and accessibility of pages** (area 22, "Made for everyone"; chunk
PG19). `crates/jadpo-cli/tests/page_quality.rs` keeps each page a test is sent
(`drawn`) and has `page_quality/check.mjs` open them all in Chrome at the
test's end (`hold`); one of its tests plants a fault of each kind. What a page is
held to is in `crates/jadpo-test/src/pages/quality.js`, which runs in the page, for
those tests and for `jadpo pages check` alike. That command is `jadpo-cli`'s
`pages.rs`, and `axe.rs` fetches axe-core. `jadpo_test::pages::check` serves the
project's pages to Chrome from the local database and finds the addresses to open.
Its host gives a `Looking` (`Host::looking`, in a build with `testing` alone, so in
no deployable, whose symbols `tools/checks/deployable.py` reads for it): who the
pages are opened as, with no session kept, and stores that roll back every
transaction. `seed::dev_host` with `Runs::Pages` gives no driver a way to connect, and stores of
files that are only read. The server answers only the browser the check opened.
Proved by `crates/jadpo-cli/tests/pages_check.rs`. In a
component's template, `journeys/components/read_aloud.rs` finds what has no words
among the elements `template.rs` reads.

**A result shown at once** (area 22, "Showing the result at once"; chunk PG20).
`journeys/at_once.rs` holds `show_at_once:` to the fields of the page's output.
`http/pages.rs` (`after`, `record_after`) changes those fields in the route's
answer and draws the row, card or record from it once more, in a
`<template data-then="<button>">` beside it. `page.js` puts that in place as the
button is pressed (`foretell`), over `latest`, the page as the server last drew
it, so every answer starts again from what the server says and puts back only
the presses still on their way. These share the queue of presses kept offline.
A press of a `keep_offline:` button has its key kept for 8 days (`Guard::keep_ms`),
chosen from the plan and never by what a client sends. Proved by
`crates/jadpo-runtime/tests/page_script/page.test.mjs`, and in
`crates/jadpo-cli/tests/` by `drawn_board.rs`, `drawn_rows.rs` and
`drawn_lists.rs`.

**Maps** (area 22, "A map on a page"; chunk PG15). `http/map.rs` turns each
`Point` a page maps into a `parts::Map`, which `html.rs` writes as links and
`data.rs` as places. `map.js` puts those links on a map, drawn by MapLibre, which a
program holds only when one of its pages `has_map`. A feature's `begin` in
`page.js` may return `renew` beside `stop`: a live page then keeps that element,
and hands it the newer one, as long as its `data-given` is the same. The map uses
it to move its pins. `jadpo_check::maps` reads `application { maps: }` and takes an
address only when it is made of characters that can end no directive, tag or
attribute; `RouteTable::maps` carries it, and with none the policies name
OpenFreeMap. A browser keeps the library's worker, with the worker's own policy,
for a year, so the address of the worker for a named service holds a hash of that
policy. Proved by `crates/jadpo-runtime/tests/page_script/map.test.mjs`, with a
stand-in for the library, and by `drawn_maps.rs` and `drawn_own_maps.rs` in
`crates/jadpo-cli/tests/`. None asks a map service for anything.

**Drawing a page** (area 22, "Drawing pages"). A page is described before it is
drawn. `http/parts.rs` holds what one can say and ask: its words in the reader's
language, its records as they are shown, its questions, buttons and links, none
of it HTML. `pages.rs`, `front.rs` and `forms.rs` make those from the plan and
what the route answered, with `listing.rs`, `board.rs`, `table.rs` and one file
for each of the smaller parts, and `html.rs` alone writes them as HTML and
escapes them. An app's own template goes with the part it draws, and `html.rs`
puts Jadpo's pieces at its marks. `frame.rs` does both for what every page has
around it. The sign-in page alone is written as HTML, in `sign_in_page.rs`.

**A page as data** (area 22, "A page as data"; chunk PG22). `http/data.rs` writes
the same description as JSON for an app that asks, so neither can say what the
other doesn't know. `data::asked` reads the `Accept`, `Around::data` carries the
answer to where a page is finished, and a component's template isn't run. In
`crates/jadpo-cli/tests/`, `page_quality.rs` asks again as an app for every page a
test is sent, and `page_quality/check.mjs` holds the words, links and answers of
the two to each other. `RouteTable::apps` holds the pages as each platform has
them, when they differ from the web's, and `App::answering` answers an app's
request from those, so nothing past it knows of platforms.

**Signing in and sending from an app** (area 22, "Signing in from an app",
"Sending from an app"; chunk PG23). `sign_in_page.rs` answers an app's steps as
data and trades the code through the redeem route, which is there only with
`api_token:`, so `for_app` also decides whether a 401 names a page to sign in at.
`data::onward` wraps whatever answers a press, a form, a language or a button on
every page: it takes off the session's cookies and turns a 303 into `goes_to` or
`leaves_for`. `identity::sent_from_here` lets a request with no `Origin` through
only for an app, and a route's own check of a cookie session is untouched. In
`crates/jadpo-cli/tests/`, `phone_apps.rs` is such an app: it sends only what it
was told to, and does all a shop's customer does. A provider's sign-in (chunk PG25)
runs through its own two routes: a `state` that starts with `app-` was begun by an
app, which is given the binding a browser has as a cookie. The callback in a browser
then only leads to the app (`back_in_app`), and `ended` runs it again as the app, for
a token. `dev_provider_sign_in.rs` is the app there. A passkey runs through its
own two routes too: `PasskeyPlan::app_certificates` says whose answers are taken from
an app, by the origin Android gives one (`ANDROID_ORIGIN`), and `phone_apps.rs` signs
in with one.

**An app for Android** (area 22, "An app for Android"; chunk PG24).
`crates/jadpo-cli/android/` is a whole Android project that draws any page from its
data, and `build.rs` carries it in the binary. In its Kotlin, `Page.kt` holds what is
read and sent and `Site.kt` the requests, neither knowing of Android; `Pages.kt`
is what is open and where each answer leads; the rest draws. `phone_apps.rs` in
`jadpo-check` reads `phone_apps:`, `phone_app.rs` in `jadpo-plan` gathers what is the
app's own (in no plan, so no server carries it), and `phone_app.rs` in `jadpo-cli`
writes both to `build/android`. Jadpo's words for it are the messages of
`Feature::PhoneApp`. Proved by the project's own unit tests, which
`.github/workflows/android.yml` runs when it changes, and by
`crates/jadpo-cli/tests/pages_android.rs`. What an app sends and is told is proved
by `phone_apps.rs` there. Links that open in the app (chunk PG27) are
`RouteTable::android`, an `AppLinks` of `jadpo-std`: each page's address in the order
routes are matched, and whether the app has it. The server answers `ASSET_LINKS` from
it and its sign-in page offers the app, and the same list goes in the app's manifest
and to `hasPage` in `Links.kt`. A component goes to an app as a document of its own,
which `inside.rs` draws, with `inside.js` in place of the page's script: `Own.kt` shows
it and sends its calls. What is pressed with no connection is `Waiting.kt`'s, and
`SendService` has the phone send it.

**Pages on a platform** (area 22, "On phones and the web"; chunk PG21).
`journeys/platforms.rs` reads both items into changes to blocks, each a place in
the file, and the page `Reader` applies them whenever it reads a block, so a
problem in what differs is where it is written. `pages_on`, `journeys_on` and
`site_on` read a page as one platform has it, and `merged` says each problem once.
`pages_in`, `journeys_in` and `site` are the web's, and `models` and
`every_journey` are every platform's, for what an app has once, such as its words
and pictures.

**Words on a platform** (area 22, "Words that differ on a platform"; chunk PG26). A
language file's words are members by their dotted keys, so
`visit.platform_overrides.android.links.book` is one like any other.
`translations/pages.rs` gives a page a subject of the kind `PageOverride` for each one
a language file writes, and for no other, so a page that differs nowhere costs
nothing. `words_on` is a scope's words with one platform's put in place of the page's
own, each language by itself, and the plan reads only that. So nothing that draws or
sends a page knows of it.

**Analytics** (area 16, "Analytics"; chunks AN1 to AN5).
`observability/analytics/` holds all of it. A request's `Ctx` carries what was
seen (`Seen`): `limited_request` notes each route it calls, `http/forms.rs` each
step it draws and `http/reports.rs` each page and press, all by the plan's own
names, so a name nobody declared can't be written. `served` hands them to the
host's buffer (`Started::analytics`) once the response has gone, and
`write_soon` writes a second's worth together through `Store`, the one interface
to the four `jadpo_analytics_*` tables. `InDatabase` is PostgreSQL and D1,
`InMemory` the tests' second store, and `conformance::holds` what every store
must do. The housekeeping schedule calls `hourly`, which clears, thins a day past
its part of the events and looks for changes (`changes.rs`). Proved by
`observability/analytics/tests.rs`, `crates/jadpo-cli/tests/analytics.rs`, and in
`deployable.rs` and `workers/pages.rs` from both kinds of deployable.

**Experiments** (area 16, "Trying versions on visitors"). `Ctx::flag_for` gives
a flag with `experiment:` by the visit's code (`State::try_out`), whose key
`flags::refresh` has read before the request is answered, and notes the version
in `Seen`. `note` keeps it as an event of its own, and another for a route that
runs the goal, so `Store` counts both by name with no plan. `clear` counts the
visits that met a goal after their version as a day's visits of the kind `met`.
`analytics/experiments.rs` judges those days (`read`), for `jadpo experiments`
and, in `hourly`, for the log. Proved by its own tests, `conformance::holds` and
`crates/jadpo-cli/tests/experiments.rs`.

**Webhook paths, per-path metrics and production counts** (area 16,
"Path IDs"; area 17, "Coverage by path", "Production in review" and
"Query cost of a change"; chunk E1c). A path's first digit is a place in
the route table followed by the webhooks' places
(`jadpo_std::path_ids::webhook_places`: one a connection, then one an
action its `replies:` names), whose count the trie keeps
(`Routes::path_places`); the HTTP component starts a webhook's path once
its address is counted, and a reply's action restarts it at its own
place, as its root, before it runs (`webhooks::replies`). The plan's
`flow_routes` gives the same table to the manifest. The OTLP writer puts
the request's path on `http.server.request.duration` beside its root
span. `jadpo_graph::production` reads production path counts as
untrusted data and places each counted key against a build's `Tables`
(its control flow, and `jadpo dev`'s and each deployable's route
tables), trying each number a key was counted under until one gives its
key. `jadpo test --production` compares the placed paths with
`Run::paths`; `jadpo approval` keeps the before side's tables and query
report in `build/before/<commit>/` and `jadpo_check::approval::evidence`
works out what a change touches, by the digests of what each path ran,
and what it adds to each route's queries. Proved by
`crates/jadpo-cli/tests/production_counts.rs`, `webhooks.rs`,
`webhook_replies.rs` and `telemetry.rs`, the last from `jadpo dev` and a
native deployable alike.

**The request guarantees,** in the same component. A body
over `BODY_LIMIT` (1 MB) is 413 before routing; the native host stops
holding a body there and marks the request `too_large`. Health
(`/health/live`, `/health/ready`) is answered before the rate limits, the
readiness check racing `SELECT 1` on each store against `Host::sleep`.
Each route races what it runs against `Host::sleep(deadline)`: when the
timer wins, the work is dropped with its open transaction (`Ctx::abandon`;
a dropped transaction closes its connection, which aborts it) and the
answer is 504. So that a request that committed is never answered 504, the
route asks the boundary to hold an action's commit (`Ctx::hold`): the
boundary leaves a succeeding body's transaction and outbox open, and the
component commits them (`commit_held`) after the race, first writing the
request's idempotency key into the same transaction. Keys
(`http::idempotency`) are claimed before the action runs, in one
statement, and kept
in the `jadpo_idempotency_keys` table of
the store the action writes, as the plan's `RoutePlan::keys` names it; the
SQL for that table is the runtime's own, like `jadpo_migrations`'.

**Sign-in** (area 8). `jadpo-check`'s `identity` module
reads `application { }`, `principal { }` and `authentication { }` once per
project into an `Identity` (each variant's entity, subject and `active:`
condition, each declared method), read lazily by the route groups and the
bodies that name a caller, so an edit to it checks again only those. The
route model says whether a route needs a caller (`Authentication`) and
which kind it selects; `Principal`, `Principal.user` and
`Principal.service` are types whose fields (`id`, `subject`, `strength`)
the identity gives; `Principal.user(record)` and `sessions.start` and
`.end` are callees of their own (`Callee::Caller`, `Callee::Session`) and
a request's `as:` is the last value of `Expr::Request`. `jadpo-plan`
writes the one statement each kind of caller is looked up with: the
session by its token's verifier, joined laterally to the user's record
with its `active:` and lifecycle's `visible:`, into the route table's
`IdentityPlan`. The HTTP component (`http::identity`) authenticates a
route's request after routing and before its input, inside the deadline:
one credential, the session's lookup, the CSRF check on a cookie write,
the kind the route selects; the caller rides on `Ctx` for what the route
runs and for `sessions.end`. `sessions.start` writes `jadpo_sessions` in
the action's transaction and records a `SessionEffect` on the boundary,
which a held commit hands back so the response sets or clears the cookies
once the action commits. A signed-in caller counts against a caller's
limit (`Host::rate_limit` with `CALLER_LIMIT`), and keys its idempotency as `user <id>`.

**API tokens and service keys** (area 8). The identity
reads `api_token:` and `service_key:`, and `jadpo_std::http::SessionOp`
names every generated credential operation: `sessions.start`, `.end`,
`.issue_token`, `.tokens`, `.revoke_token`, `.browser_sessions` and
`.revoke_browser_session`, and the service entity's
`issue_key`, `keys` and `revoke_key`, each a `Callee::Session` that only
an action calls and that reads or writes the store its table lives in
(`jadpo_sessions` beside the users, `jadpo_service_keys` beside the
services, each a system table in that store's schema). `ApiToken` and
`ServiceKey` are built-in text types no entity may store; `IssuedToken`
and `IssuedKey` are built-in values whose fields (`jadpo_std::http::
ISSUED_FIELDS`) code reads. `jadpo-plan` writes each kind of caller's
lookup (`PrincipalPlan::lookup`: a session or token with its user, a key
with its service), and the HTTP component reads a bearer credential by
its prefix (`jadpo_token_`, `jadpo_key_`), where the route's API accepts
its method, refusing a disabled service with `service_disabled` and the
wrong kind for the route with `not_permitted`; a service caller is keyed
`service <id>`. An action that issues a token or key marks its boundary
(`Ctx::issued`), and its response is never stored for an idempotent
repeat. A route test's `as:` keeps a real credential of the kind the
route's API accepts (`http::identity::test_credentials`).

**Looking a person up by email** (area 15, "Looking up one person by
email"; chunk 10.13b). The checker types `<Entity>.lookup(<field>: x)`
in `Body::entity_lookup` as `<Entity>?`, reached as
`Callee::Entity` with the operation `lookup:<field>`
(`jadpo_std::read::lookup_operation`), and refuses it outside an action,
on a field not built on `Email` or not `unique: true`. Its fact,
`Fact::LooksUp`, places the action's store and its loading, and is no
`Act`, so no `read:` grant is reached. `policy::lookups::lookup_check`
says what checks the action before the lookup: its line as it starts, or
for a line naming roles held in a record, each in the record its one
parameter of that `<Scope>.id` type names (`ScopedRole`); the flow walk
reports `policy.lookup_unchecked`, and a tenant's entity
`data.lookup_not_unique`, and gives the found record the facts that line
shows, anyone signed in when it depends on a record, so its `id` is free
and its other fields are proved as any output's. The plan writes each
lookup the program makes as a query keyed `<Entity>.lookup:<field>`
(`queries::lookup_plans`): every field by an exact match, the entity's
lifecycle and erasure conditions and no `read:`, `Cardinality::Optional`,
with a gate refusing a narrowed token. An action looking someone up whose
line names roles held in a record gets a start gate
(`policy::lookup_gate`) of `Callers::Roles` whose scope is
`Source::Arg`, which `policy::admit_with` binds from the action's own
arguments (`ActionBody::args`). `crates/jadpo-cli/tests/lookup_by_email.rs`
runs the helpdesk's add-a-member-by-email both ways.

**Joining by an invitation** (area 9, "Joining by an invitation"; chunk
F3). `policy::invitations` reads an entity's `invitation:` section
(`invitation_read`) into an `Invitation`: its scope, token, role and
expires fields, and the role enum and tenant it joins. It reports
`policy.invitation_invalid` and, for a D1 or Redis store,
`policy.invitation_store_unsupported`. The schema keys the token
across the application, not within the tenant (`data::table_of`). The
checker types `<Entity>.redeem(text)` in `Body::entity_redeem` as the
entity, failing with its not-found failure, and refuses it outside an
action (`type.redeem_context`). Its fact, `Fact::Redeems`, writes the
entity's store but reaches no grant, and the flow walk gives the
redeemed record every field as its caller's own. The plan writes each
redeem as a query keyed `<Entity>.redeem` (`queries::redeem_plans`): a
`DELETE ... RETURNING` matching `sha256(convert_to($1, 'UTF8'))` and
an expiry after the clock's now, behind a signed-in caller condition,
`Cardinality::One` and `ReadPlan::writes`, so the runtime runs it in the
action's transaction. `writes::joins` marks a membership create whose
scope and role are fields of a variable holding a redeem of a matching
invitation (`Row::New { joins }`), and `policy::in_tenant` lets its
caller in when the membership names them as its member.
`crates/jadpo-cli/tests/invitations.rs` runs the guide's project, and
`compiled.rs` runs it compiled.

**Provisioned external JWT subjects** (area 8).
`Identity::external_token` reads the issuer's `Url` setting and audience's
`Text` setting into `ExternalTokenPlan`, together with the subject's JSON
codec, SQL parameter type and current-user lookup. Deployable pruning
keeps these settings only where a served API accepts the method. The
runtime's `AuthSettings` owns one resolver cache per application startup;
`http::external_token` obtains discovery from the configured issuer path,
requires its exact issuer identity, and obtains keys only from that
trusted document's HTTPS `jwks_uri`. It uses area 19's duplicate-refusing
JSON parser, strict public `Jwk` import and shared JWT verification
(EdDSA, RS256, ES256). Explicit encryption entries are skipped; invalid
signing entries refuse the provider configuration. Only the verified
subject reaches the user's typed field decoder and parameterized
current-user query; every request reads that authority. It never imports
provider profile fields or permission claims.

Discovery and key endpoints must be public HTTPS, including
cross-authority keys named by exact trusted metadata, with no redirects. Native `Outward` filters DNS answers and connects only to
public addresses with normal TLS verification. Workers' Rust outbound
code rejects private literal addresses and local names; its platform
network filters DNS answers ([workerd Network configuration](https://github.com/cloudflare/workerd/blob/main/src/workerd/server/workerd.capnp)).
Generated Wrangler configuration enables
[`global_fetch_strictly_public`](https://developers.cloudflare.com/workers/configuration/compatibility-flags/#global-fetch-strictly-public)
where the method is reached, avoiding same-zone origin routing.
The test harness maps exactly two public fixture authorities to a local
HTTPS server through transports trusted by that test's generated CA;
its explicitly private/local test network is separate from production
public-network enforcement. No production TLS or address guard is weakened.

Compiler-owned bounds are 64 KiB discovery, 256 KiB JWKS, 64 keys,
3 seconds per fetch, a 5-minute key cache and one refresh per 30 seconds.
A generation-owned refresh lease reserves cooldown before awaiting and
survives cancellation without clearing a newer owner. Typed retained
failures preserve configuration (500) versus provider availability (503)
classification during cooldown; shared strict JWT structural preflight rejects
unsupported algorithms and malformed/duplicate JSON before provider I/O; known-invalid claims remain 401 without
refreshing valid cached keys. Outer HTTP deadlines drop native fetches
and abort Workers fetches through an `AbortController` drop guard.
Generated API/OpenAPI metadata, redacted failure wording and the network
inventory expose the method's runtime-owned egress. A subject field kept
in several columns is read from the token's text as its type reads text
and matched on every column (`jadpo_sql::identity::subject_is`: its first
`$1`, the others after the statement's fixed parameters); one whose type
has no text form is `type.principal_subject_invalid` (chunk N1b).
Without `on_first_sign_in:` an unknown subject is 403
`sign_in_refused`. Scope declarations are not built yet; area 9 says an
external method narrows only when it declares the scopes it reads.

**First sign-in by external token** (area 8, "A person the app has not
seen"; chunk A7). With `on_first_sign_in:` and `external_token:`, the
schema adds `jadpo_sign_in_links` (`jadpo_std::system::SIGN_IN_LINKS`,
keyed by way in and subject) beside the users, and the plan gives
`ExternalTokenPlan::first_sign_in`: the action's callable number and one
statement (`jadpo_sql::identity::linked_user`) reading the user by the
subject field, else through its link, so a linked user costs one
authority read as a provisioned one does; a subject that isn't the
field's type is looked up through links only. On a miss,
`http::sign_in_links::external` begins a read-committed transaction,
takes `pg_advisory_xact_lock` keyed by BLAKE3 of the way in and subject,
reads again, then runs the action as the system with no tenant, as magic
links do, giving it the subject alone. It reads the user the action gave
under the lifecycle, keeps the link with `SignedIn` and commits; requests
that arrive together wait on the lock and sign in through that link, so
the action runs once per subject. A refusal is `sign_in_refused`,
logged with the failure and published as `SignInRefused`; an action's
fault is a 500 whose fault the host logs.

**Sign-in providers** (area 8, "Providers"; chunk A7b). The checker
reads each `Driver.oidc` connection in `jadpo_check::sign_in_providers`
(`issuer:` a `Url`, `client_id:` a `Text`, `credential:` a secret
setting), and each `Driver.github` one (chunk N1) with no `issuer:`,
`Provider::driver` saying which, and `sign_in: { providers: }` into `Identity::providers`, once
a browser session's origin and `on_first_sign_in:` hold; the type table
gives `SignInMethod` a value per provider after the language's own, read
from the syntax alone (`sign_in_providers::declared`) so it needs no
identity, and `jadpo-plan`'s `Types` and JSON codec give them their
ordinals. `Generating::Provider` puts `POST /auth/<name>/start` and
`GET /auth/<name>/callback` in the first API that takes browser sessions:
the record, OpenAPI, the graph and `jadpo routes`. The plan's
`ProvidersPlan` holds each provider's setting names and ordinal and the
link-only lookup; `Run::Provider(at, step)` is answered by
`http::provider_sign_in`. The start keeps `jadpo_provider_sign_ins` (the
`state`'s and binding cookie's digests, `return_to`, ten minutes); PKCE
and the nonce are keyed BLAKE3 of the cookie and `state`, never stored.
Discovery, keys and the authorization and token endpoints come from
`external_token::Settings`, one cache per provider at startup with
external tokens' bounds; the code goes to the token endpoint through
`Outbound::post_form` (native `Outward`, never repeated; Workers' fetch,
`global_fetch_strictly_public` set where providers are served). The ID
token is checked by `id_token` (signature, exact `iss`, `aud`, `azp`,
times, `nonce`) and only `sub`, `email`, `email_verified` and `name`
reach `FirstSignIn`. A GitHub provider (`ProviderDriver::Github`,
chunk N1) has no discovery or keys (`ProviderSettings::keys` is `None`):
its start goes to `GITHUB_AUTHORIZE` without a nonce, and its callback
exchanges the code at `GITHUB_TOKEN` through `post_form`, then reads
`GITHUB_USER` and `GITHUB_EMAILS` through `Outbound::get_with` (native
`Outward` and Workers' fetch both send the runtime's headers, a header
value that can't be sent refusing the request unnamed) with the access
token, which only that call holds; `github_account` reads the numeric
`id`, `name` and the primary address and its `verified`. The network
report lists `github.com` and `api.github.com` for it. The account's
user comes from
`sign_in_links::first`, then a session starts with `SignedIn`, whose way
in carries a provider's ordinal (`sign_in_events::Way`). In tests the
local issuer is the provider: its `authorize` and `redeem` answer in
process, and `test_providers.sign_in` (`SessionOp::TestProviderSignIn`,
the `testing` feature only) drives both routes through the HTTP component.
In `jadpo dev` (chunk A7c) the start's address is the local issuer's
account-chooser page (`LocalIssuer::with_page`), which `jadpo dev` serves
on its own port: `http::account_chooser` checks the provider, client ID
and return address against `registrations` (the program's own), answers a
choice only from its own origin on a `localhost` name, and gives the code
through `LocalIssuer::authorize`; the workers redeem it from the same
`Codes`, shared across threads. The test accounts are kept in
`build/dev/accounts.json` (`dev_accounts`), and a provider's settings that
nothing gives get stand-ins. The module is in the `testing` feature, which
`tools/checks/deployable.py` holds out of a deployable.

**OAuth grants** (area 11, "OAuth grants" to "Whether an owner is connected"; chunks K12 and K12c).
`jadpo_check::connections` reads a provider's `oauth:` into `Reach::oauth`
and a connection's `credential: OAuthGrant { }` into `WrittenGrant`
(`packages::oauth` checks the addresses and the bearer scheme,
`providers` each operation's `scope:`); `jadpo_check::grants` holds each
to the app (an owner in a database, `grants: { encryption_key: }`, the
browser session's `origin:`) as `Grants`, which the routes
(`Generating::Grant`, in `served::grants_api`, the first API taking browser
sessions), the API record, OpenAPI, `jadpo routes`, the schema
(`jadpo_grants`, `jadpo_grant_starts`, `jadpo_grant_completions` and
`jadpo_grant_revocations` beside the owner's records), the network report (the token and revocation
origins) and the personal-data report (`personal_held::oauth_grants`, the
review's `grants <connection>` headings) read. A call through a grant
connection is `body::provider::grant_call`: the operation's scope against
`scopes:`, then `on_behalf_of:`, checked as the owner's `id`. The plan's `IdentityPlan::grants` (`GrantsPlan`) holds each
connection's addresses, scopes, client settings by name and `may_update`,
`SELECT 1 WHERE $1::uuid IN (...)` with the owner entity's `update` policy
(`Planner::gated`), and the key's setting number, given once
`routes.identity` is set; `Run::Grant(at, GrantStep)` routes reach
`http::grants`, which both executors share. The start runs `may_update`
as the caller and keeps the start (the `state`'s digest, the owner, the
caller's key and session, for a caller who came with the browser
session's cookie the digest of the binding cookie `__Host-<cookie>_grant`
it sets, and the PKCE verifier sealed under a key derived from the
setting); the callback takes it once and checks its time, the binding
cookie and the session. A browser's start then exchanges the code through
`Outbound::post_form_with` (native `Outward` and Workers' fetch, HTTP
Basic for the client, never repeated) and keeps the grant with `KEEP`
(`Site::keep`). Any other start's callback exchanges nothing: it seals
the code and the verifier into `jadpo_grant_completions` under a
completion code's digest (`PUT_COMPLETION`) and redirects with the code,
which `GrantStep::Complete` takes once (`TAKE_COMPLETION`) and completes
with `Site::keep` only for the same caller key and session; the disconnection moves it to
`jadpo_grant_revocations` with `END_REVOKING` and sends the revocation at
once. `grants::revoke_due` sends the rest on the tick
(`schedules::tick`, `Ticked::revoked`), claiming each for five minutes and
waiting longer after each refusal. An erasure's statement deletes the
grants of each record it deletes and moves the revocable ones
(`jadpo_sql::statement::Granted`, from `writes::grant_owners`, only in a
store whose latest migration holds the tables). Any other deletion of an
owner's record does the same in its own statement (chunk K12c):
`purge::signing_out` wraps an action's `delete`, a retention's and a
lifecycle `purge:`'s statement in `jadpo_sql::statement::with_removed_granted`,
which follows the cascades from the deleted records to every one owning
grants (`purge::grants_reached`, from `writes::granting_entities`) and
deletes and moves their grants with a `Now` parameter, so the tick revokes
them. `GrantStep::Status` is `GET /connections/<name>/status`: the plan's
`may_read`, the owner entity's `read` policy as `may_update` is its
`update`, then `http::grants::STATUS`, which selects only `scopes` and
`connected_at`, answered as `GrantStatus`. Tokens are sealed bound to
their connection, owner and column, never logged, and held unsealed only
while sent. `crates/jadpo-cli/tests/oauth_grants.rs` connects, lists and
disconnects a grant against a fake provider on the interpreter and on
compiled code from the plan's bytes, and erases an owner;
`crates/jadpo-cli/tests/grant_owners.rs` reads an organisation's status
on both, as its owner, a caller who may only read it and one who may
not, and deletes an organisation whose team cascades with it.

**Calling with a grant** (area 11, "Calling with a grant",
"Disconnecting" and "In development and tests"; area 13, "OAuth grants";
area 17, "Fake OAuth grants"; chunk K12b). The checker records each call
naming its owner in `Facts::grant_calls`, which lowering gives the owner
as its last argument, and `provider_arms` takes `grant_missing:` and
`grant_revoked:` (the plan's `CallSite::grant`). A grant connection's
`CredentialPlan` has `CredentialSource::Grant { grant }`, its place among
`GrantsPlan::connections`. `calls::provider` takes the owner off the
arguments for such a connection (`calls::owner_taken`), a package action's
call through one hands it to `Ctx::enter_package_for`, and
`provider::call_for` reads the token through `grant_calls::token`: the
grant read from `jadpo_grants` outside the action's transaction, renewed
within a minute of expiring, or once a `401` (read as `grant_revoked` by
`classify` under `Rejected::Grant`) refuses it, holding the row with `FOR
UPDATE` in a transaction of its own while the token address answers, so
racing calls renew once, the new tokens sealed and written in that
transaction. A grant that can act no longer is ended there
(`grant_calls::end`): deleted, moved for revocation, and `GrantRevoked`
written by `sign_in_events::commit_with`, the call failing
`provider::grant_revoked`, or faulting where its `attempt` maps neither
condition. `Callee::GrantDisconnect` runs `grant_calls::disconnect` in
the action's transaction; `Callee::FakeGrant`, which lowering wraps round
each test call of a fixture `grants:` names, runs `grant_calls::fake`;
`jadpo dev grants add` (`crates/jadpo-cli/src/dev_grants.rs`) writes
`grant_calls::fake_row`. `crates/jadpo-cli/tests/grant_calls.rs` calls a
fake API and token address over real PostgreSQL: renewal under racing
calls, a rotated refresh token kept, a `401` renewed once, a revoked grant
ended with its event, the token sent to the connection's own address and
never through a redirect, and never in a log, an answer or a stored row
but sealed.

**Calling with a grant** (area 11, "Calling with a grant",
"Disconnecting" and "In development and tests"; area 13, "OAuth grants";
area 17, "Fake OAuth grants"; chunk K12b). The checker records each call
naming its owner in `Facts::grant_calls`, which lowering gives the owner
as its last argument, and `provider_arms` takes `grant_missing:` and
`grant_revoked:` (the plan's `CallSite::grant`). A grant connection's
`CredentialPlan` has `CredentialSource::Grant { grant }`, its place among
`GrantsPlan::connections`. `calls::provider` takes the owner off the
arguments for such a connection (`calls::owner_taken`), a package action's
call through one hands it to `Ctx::enter_package_for`, and
`provider::call_for` reads the token through `grant_calls::token`: the
grant read from `jadpo_grants` outside the action's transaction, renewed
within a minute of expiring, or once a `401` (read as `grant_revoked` by
`classify` under `Rejected::Grant`) refuses it, holding the row with `FOR
UPDATE` in a transaction of its own while the token address answers, so
racing calls renew once, the new tokens sealed and written in that
transaction. A grant that can act no longer is ended there
(`grant_calls::end`): deleted, moved for revocation, and `GrantRevoked`
written by `sign_in_events::commit_with`, the call failing
`provider::grant_revoked`, or faulting where its `attempt` maps neither
condition. `Callee::GrantDisconnect` runs `grant_calls::disconnect` in
the action's transaction; `Callee::FakeGrant`, which lowering wraps round
each test call of a fixture `grants:` names, runs `grant_calls::fake`;
`jadpo dev grants add` (`crates/jadpo-cli/src/dev_grants.rs`) writes
`grant_calls::fake_row`. `crates/jadpo-cli/tests/grant_calls.rs` calls a
fake API and token address over real PostgreSQL: renewal under racing
calls, a rotated refresh token kept, a `401` renewed once, a revoked grant
ended with its event, the token sent to the connection's own address and
never through a redirect, and never in a log, an answer or a stored row
but sealed.

**Roles that need a way in** (area 9, "Roles that need a way in"; area
8, "How a session started" and "Company accounts"; chunk A10). The
checker reads a membership's `requires:` in `policy::requires` into
`Membership::requires`, each role's `Requirement` (its ways in by
`SignInMethod` name, and whether it needs a second factor), and
`policy::reach` refuses a route whose API can't carry the sign-in every
letting-in role needs. `jadpo_sessions` keeps each session's
`sign_in_method` and `strength`, which `http::identity::START` writes
from the way in (`SignedInBy`), the caller lookup reads back and a signed
part carries (`w`, `f`); an external token signs in through
`external_token` each request. The `Caller` holds them, bound as
`CallerPart::SignInMethod` and `CallerPart::MultiFactor`, and the plan's
membership `EXISTS` counts a restricted role only when they meet its
requirement (`jadpo_sql::policy::Membership::counts`), in grants, gates
and tenancy alike, so a role that doesn't count makes no one a member of
its tenant. A provider any requirement names gets `ProviderPlan::session_ms`
of a day and, where one needs a second factor, `asks_amr`, which adds the
`claims` parameter to its start; its `organisation:` is checked at the
callback against `hd` or `tid` by the issuer (`jadpo_std::http::organisation_claim`).
`amr` is read by `external_token::second_factor`. In tests a request's
`sign_in:` and `strength:` follow its caller in its site's values
(`http::RequestValues`) and reach `test_credentials`; the local issuer
writes a `TestAccount`'s company as `hd` and `tid` and its strength as
`amr`, and `jadpo dev`'s chooser gives each account the connection's
company and a second factor.

**Scopes** (area 9, "Scopes"; area 8, "`external_token`"; chunk N2).
The checker reads `external_token: { scopes: }` into `Identity::scopes`
(`identity::Scope`: a name and its scope-token), and an entity's
`scopes:` into `EntityPolicy::scopes`, each effect's `ScopeNeed` with the
token resolved; `Access::narrows` says whether any way in narrows. The
plan's `Planner::granted` ANDs `Planner::scoped` after the tenancy, for
every effect whatever grants decide it: `jadpo_sql::policy::scope_held`
over `CallerPart::Scopes` and the effect's token bound as a literal, so
the condition is in each statement's `WHERE` and a single record's
`permitted` column, and nothing changes in an app that narrows nothing. A
`Gate` carries `scopes`: none for a listed action's (refusing a narrowed
caller, with `Callers::Anyone` for a line anyone may call), its entity's
`create` and `update` tokens for an upload slot's, and `None` for a
listed query's. `ExternalTokenPlan::scopes` gives the runtime the
declared tokens; `external_token::check_token` reads the `scope` claim
into `Checked::scopes` (`scopes_carried`), which `authenticate` puts on
the `Caller`, bound as a space-joined text and read by
`policy::admit`; `http::session` refuses `sessions.start` and
`sessions.issue_token` to a narrowed caller. An app's own API tokens
are narrowed too (chunk 10.13b): `api_token: { scopes: }` reads into
`Identity::issued_scopes`, merged with the external token's into
`Identity::scopes` by `merge_scopes`, one scope-token per name, and
`Identity::narrows` is either way's. `sessions.issue_token(user_id,
scopes: [...])` lowers each `OAuthScope.<name>` to its scope-token
(`BodyFacts::scope_tokens`), a second argument the runtime's
`identity::issue_token` keeps space-joined in `jadpo_sessions.scopes`
(`ISSUE_SCOPED`); `caller_lookup` reads the column into
`SignedInBy::scopes`, and so `Caller::scopes`, and a signed part carries
it as `o`. `IssuedToken`'s fourth field, `scopes`, is the one
`jadpo_std::http::listed_field`, a `List<Text>?` the checker, the plan's
shapes and codecs, the API record and OpenAPI each widen. A route test's `scopes:` is
one text site after `strength:` (`Expr::Request::scopes`, the fifth
`given` flag), which `test_credentials_scoped` signs into the local
issuer's token (`LocalIssuer::token_scoped`); `jadpo dev token` signs in
every declared scope. The report, the access record
(`acceptances::access`) and `compare::access_needs`'s
`PolicyChange.scopes_loosened` read the same models, and the graph has an
`oauth_scope` node per declared scope with a `scopes` edge to each grant
that needs it.

**Acting as an OAuth provider** (area 8, "Acting as an OAuth
provider"). The checker reads `oauth_provider:` into
`identity::OAuthProvider` (issuer setting, consent path, scopes with
descriptions), `Identity::oauth` filtering it to an app whose sessions have
a store, and adds `AuthenticationMethod.oauth_token` to the methods, signed
with the browser session's key; its scopes merge into `Identity::scopes`
by `merge_scopes`, one scope-token per name, and `Identity::narrows`
includes it. The schema adds `client_id` to `jadpo_sessions` and the
`jadpo_oauth_clients`, `jadpo_oauth_requests`,
`jadpo_oauth_refresh_tokens` and `jadpo_oauth_keys` system tables only
when it is declared, and `sealed::any_sealed` holds so
the field key is kept. `oauth.request`, `.approve`, `.deny` and
`OAuthClient.register`, `.list`, `.revoke` are `SessionOp`s typed by
`oauth_call` and run by `http::session`, as `magic_links.*` are; the
client operations are `Act::KeepsClients`, which `policy::reach` refuses
to a route unless the action has its own root `actions:` line. The plan
appends a `RoutePlan` with `Run::OAuth(OAuthStep)` for each endpoint in the
first API that takes browser sessions, and `IdentityPlan::oauth`
(`jadpo_std::oauth::OAuthProviderPlan`) carries the issuer's setting name,
which `RuntimePlan::setting_names` keeps in a deployable, the consent path
and the scopes. `http::oauth_provider` answers the endpoints with no
idempotency key: `/oauth/authorize` keeps the request, its state, S256
challenge and nonce in `jadpo_oauth_requests` with the BLAKE3 digest of a
binding token the `<cookie>_oauth` cookie holds; `oauth.approve` checks the
caller's own browser session row (`CONSENTING`), the binding cookie
(`Ctx::oauth_cookie`) and expiry, and stores the code's digest once
(`APPROVE`); `/oauth/token` reads a form, authenticates the client (Basic
or form, a secret's digest compared in constant time), takes the code with
`DELETE … RETURNING` so it works once, checks PKCE, and inserts the access
token's `jadpo_sessions` row (`ISSUE`) with its client and scopes, and a
refresh token's `jadpo_oauth_refresh_tokens` row (`PUT_REFRESH`) under a
new grant id, in one transaction. The `refresh_token` grant marks its row
used with `UPDATE … RETURNING` for its own client while it is unused and
unexpired (`USE_REFRESH`), and in the same transaction issues the next
pair under the same grant id, an asked `scope` only narrowing the access
token's; when nothing is returned and the token's row is marked used
(`REPLACED_REFRESH`), the grant's access tokens, found by the `access_id`
each refresh row keeps, and its refresh rows are deleted
(`END_GRANT_TOKENS`, `END_GRANT`). `/oauth/revoke` authenticates the client
as `/oauth/token` does and tells the token's kind by its prefix, refusing
one given to another client. Refresh rows go with their person through
`purge::SIGN_IN_STATE` and with their client in `OAuthClient.revoke`.
`identity::authenticate` takes a `jadpo_oauth_` bearer as `oauth_token`,
through `user_credential` with that prefix, so `revocation_delay:` and
scope narrowing hold unchanged; `TOKENS_NO_CLIENT` and
`REVOKE_TOKEN_NO_CLIENT` keep client tokens out of `sessions.tokens`. ID
tokens are signed by `jadpo_value::jwt::Es256Key` from a 32-byte secret the
runtime makes once (`PUT_KEY … ON CONFLICT DO NOTHING`), sealed with the
field ring's `jadpo oauth key v1` key, its `kid` from the public point.
Client credentials need `Identity::oauth_service`, the principal's service
kept in the user entity's store: only then does the schema add
`jadpo_oauth_service_tokens` (and `jadpo_oauth_clients.service_id`
always), and `IdentityPlan::oauth.service` (`OAuthServicePlan`) carry the
token `lookup`, which joins the token's row to the service's record under
its `active:` and read access, the service `check`, and `register`, the
gated `INSERT` (`Planner::gated` with `Effect::Update`) that
`OAuthClient.register(…, service:)`, `SessionOp::RegisterServiceClient`,
runs through `identity::policed`, as `issue_key` does; `policy::reach`
adds the service's `update` act to `Act::KeepsClients`. The
`client_credentials` grant checks the client is confidential and tied to
an active service, inserts the token (`PUT_SERVICE_TOKEN`) and sweeps
ended ones. `identity::authenticate` falls back to `service_token` when a
`jadpo_oauth_` bearer with no signed part matches no session row, making a
`PrincipalKind::Service` caller whose `SignedInBy::scopes` are the ones
asked for, so policy narrows it as any token. Service tokens go with their
service through `purge::SIGN_IN_STATE`, with their client in
`OAuthClient.revoke` (`REVOKE_SERVICE_TOKENS`), and one at a time at
`/oauth/revoke` (`SERVICE_ACCESS_OF`, `REVOKE_SERVICE_ACCESS`).
`crates/jadpo-cli/tests/oauth_provider.rs` signs a test client in through
a copy of the golden todo with PKCE, refreshes and revokes its tokens, and
has a client tied to a service file and list that service's reports,
refused beyond its scopes and once revoked, on the interpreter and on a
native deployable `jadpo build` compiles.

**Actions as tools for agents** (area 7, "Actions as tools for agents").
`tools <Name> { actions: [...], api: <name> }` is a `ToolsDecl`, the
contextual keyword `tools` before a name and a brace, `ItemKind::Tools`
in `Folder::Tools` (`domains/<d>/tools/`); `imports` gives a name in its
`actions:` list `Role::Call`, so it needs its `use` line as a route's
`run:` does. `tools::tools_read` reads each declaration into a `ToolSet`
of `Tool`s: the action or query, its parameters (a `Principal` one marked
as the caller, refused when it names a service), each held to what an
`Input` field may hold, its result to an `Output`, a list or page of one,
or nothing; `tools::tools_problems` runs `policy::reach::route_reach` for
each tool as for a route, labelled `tool <name>`, and
`tools::table_problems` refuses a tool an API serves twice and tools
without `oauth_provider:`. `tools::listing` writes an API's `tools/list`
array once, at check time: each tool's name, description (the `///`
comment, then each declared failure's code and kind), `inputSchema` from
`ai::object_schema` over the wire's JSON Schema with its types under
`$defs`, and `readOnlyHint` for a query. `routes::generated` adds
`Generating::Mcp(prefix)` for each API that serves tools and
`OAuthStep::Register` to the provider's routes; the record, `jadpo
routes`, OpenAPI's registration operation and `route.path_overlap` read
the same. The plan appends, per API, `RouteTable::mcp`'s `McpPlan` (the
endpoint, the server's name and instructions, the listing, and each tool's
route number), a `Run::Mcp` route at `<prefix>/mcp` and a
`Run::McpMetadata` one at `/.well-known/oauth-protected-resource<prefix>/mcp`,
and one `RoutePlan` per tool keyed `tool <api> <name>`: `POST`, its input
an object codec of its parameters (`Codecs::arguments`, `absent: none` for
an optional one), its args `ArgRoot::Input` by name and `ArgRoot::Caller`,
`caller: User`, and `rate_limit` from `tools::tool_limit` (the fewest
requests a minute among the action's routes' own limits, else the API's,
else the default, counted by caller). `RouteTable::is_tool` keeps those
routes out of the trie and out of the API's required `Idempotency-Key`.
`http::mcp` answers the endpoint: an `Origin` check; the bearer through
`identity::mcp_caller`, which accepts only `jadpo_mcp_` and 64 hex digits
whose `jadpo_sessions` row has a `resource` equal to the endpoint's
address (`MCP_TOKEN`), then reads the person as `user_credential` does,
with no signed part; the caller's key extended with `client <id>` so every
count is the pair's; JSON-RPC over the 2026-07-28 revision (headers held
to the body, `server/discover`, `resultType`) and the `initialize` ones; and
`tools/call`, which admits the caller through `Ctx::admit` and runs the
tool's route through `route_request` with the arguments as a JSON body,
turning its response into a `CallToolResult`, carrying its deferred work,
calls and failure code on, and writing `logging::tool_called`
(`mcp.tool_called`, long-kept, never an argument). `http::oauth_provider`
takes `resource` on `/oauth/authorize` (kept in `jadpo_oauth_requests`)
and the token requests, issues `jadpo_mcp_` access tokens with the
resource in `jadpo_sessions` and `jadpo_oauth_refresh_tokens`, refuses
another `invalid_target`, revokes either prefix, names
`registration_endpoint` while the app serves tools, and answers
`POST /oauth/register` (RFC 7591, public clients only, a `client_id` and
no secret, `REGISTER_LIMIT` by address). Because a token's verifier is the
digest of its whole text, prefix and all, a route token can't sign in at
the endpoint, nor an endpoint token at a route. `crates/jadpo-cli/tests/mcp_tools.rs`
has an agent register, sign in for the endpoint and call the golden
todo's `add_todo`, `edit_todo` and `todos_page` on both eras, under policy
and a narrower token's scopes, on the interpreter and on a native
deployable, whose log records each call.

**Clients named by a metadata document** (area 8, "Clients named by a
metadata document"). While the app serves tools, `Site::asking` takes a
`client_id` that `http::client_metadata::is_address` accepts (`https`, a
path, no userinfo, query, fragment or dot segment, not the issuer's
origin) as a document's address. `Site::document` finds its row by
`metadata_address` (`CLIENT_AT`) and uses it while `fresh_until` is
ahead; otherwise it counts the read under the registration route's own
key (`route POST /oauth/register address <ip>`, `REGISTER_LIMIT`), and
reads it through `Outbound::get_document`: natively `fetch::Outward`'s
guarded client (HTTPS, public addresses only, checked per connection on
the resolved address, no redirect), on Workers `WorkersOutbound`, with
`global_fetch_strictly_public` in the Wrangler file while the plan has an
MCP endpoint; `client_metadata::FETCH_MS` and `MOST_BYTES` bound it.
`client_metadata::described` checks the document, `fresh_for` reads
`Cache-Control` and `Age` into a duration held between five minutes and a
day, and `KEEP_DOCUMENT` (`INSERT … ON CONFLICT ("metadata_address") DO
UPDATE … RETURNING "id"`) keeps it as a public client whose `name` carries
the host. A document read that no longer checks, or `404`/`410`, ends the
client through `forget`, the statements `OAuthClient.revoke` runs; a read
that fails otherwise keeps the row. `Site::client` finds such a client at
the token and revocation endpoints by its address, never reading it, and
`Client::named` is what an ID token's `aud` says. `jadpo_oauth_clients`
gains `metadata_address` (unique) and `fresh_until`.
`crates/jadpo-cli/tests/client_metadata.rs` has an agent named by its
document sign in, call the golden todo's tools, refresh and sign in again
on one read, on the interpreter through `Outward::reaching` (the native
guard with one stand-in host), with each refusal and a document that
changes ending its client; and on a native deployable for a document it
holds, refusing loopback addresses without connecting and counting reads
against the address.

**Signed sessions** (area 8). The identity reads
`revocation_delay:`, each method's `signing_key:` (a `SigningKey`
setting) and a browser session's `origin:` (a `Url` setting) into the
`IdentityPlan` by setting name, and each lookup returns when its session
or key ends. `http::signed` is the runtime's host-agnostic signing:
`Settings::read` derives each method's key (BLAKE3 `derive_key`) from the
values the application started with, current and `_PREVIOUS`, held by the
program's `Started`, which the HTTP
component reaches through the request's context, never in a value code
reads; a signed part is base64url JSON `Claims` and a keyed BLAKE3
tag, compared in constant time, the same natively and on wasm32. With a
delay, `http::identity::authenticate` signs a request in from a good
signed part without a statement, unless the route is `fresh`; otherwise it
runs the lookup and returns a `Renewed` credential, which the response
carries in `Set-Cookie` or `X-Jadpo-Token` unless the action started or
ended the session. A caller's lookup gives the subject's columns last
(`PrincipalPlan::subject_sql`, one or a standard type's several, or one
holding JSON), read whole by the field's `Column`, and a part keeps each
(`s`, a list when there are several or the one holds JSON); a cookie whose
part would pass 3,584 bytes isn't renewed, so its requests read the record
(chunk N1b). The plan appends a `RoutePlan` with `Run::Exchange` for
`POST /auth/exchange` in the first API that accepts service keys, whose
sign-in signs the token the response gives; the API record, OpenAPI and
`jadpo routes` list it from `Identity::exchanges`.

**Passkeys** (area 8, "Passkeys"). The identity reads
`sign_in: { passkey: }` into `Identity::passkey`, kept only with a browser
session and its `origin:`; the schema adds `jadpo_passkeys` and
`jadpo_passkey_challenges` beside `jadpo_sessions`. The plan appends one
`RoutePlan` per `jadpo_std::http::PasskeyStep` under `path:`, with
`Run::Passkey`, in the first API that accepts browser sessions, and writes
`PasskeyPlan::lookup`, a passkey by its credential ID joined laterally to
its user's record and `active:`. The HTTP component answers them in
`http::passkeys`, after signing in and with no idempotency key: it keeps
each challenge server-side by its BLAKE3 verifier, bound to a
`<cookie>_passkey` cookie's verifier or the session, takes it once with
`DELETE … RETURNING` before the answer is checked, and starts the session
in the transaction that writes the passkey's new counter, only if the
counter is still the one read. The ceremonies are one implementation
every host carries, `jadpo_runtime::webauthn::WebAuthn`, pure Rust, so
no deployable links OpenSSL; a host gives it the generator its
challenges are drawn from (the operating system's natively, Web
Crypto's `getRandomValues` on Workers) and hands it to the runtime as
`Host::passkeys` (`jadpo_runtime::Passkeys`), with the configured origin
and plain data across it. Each check is the one `webauthn-rs` 0.5.5
makes in its passkey ceremonies. The options are its own member for
member, the challenge 32 bytes; an answer is read as it reads one
(client data's type, challenge, origin and, when registering,
`crossOrigin`; the authenticator data's relying party, presence,
verification, backup flags and counter; byte strings in the four base64
forms it reads, CBOR through the same `serde_cbor_2`) and its signature
checked with `jadpo_value::public_key`'s ES256, its DER read strictly,
and RS256 on RustCrypto's `p256` and `rsa`. A key is kept as COSE in
CBOR. Attestation must be `none` or packed self-attestation (area 8).
Its state is JSON of its own, the challenge and the passkeys excluded.
`webauthn-rs` is a dev-dependency only, the reference
(`crates/jadpo-runtime/tests/webauthn_reference.rs`, behind the same
trait): `tests/passkeys.rs` runs each ceremony on both, with the test
authenticator and with answers made by hand to break one check at a time
(about sixty cases: origins, types, challenges, relying parties, flags,
keys off the curve or of other kinds, attestation, counters, user
handles, a high S), each kept or refused the same on both, and a
statement signed by a certificate refused, which `webauthn-rs` would
check against its chain. `jadpo_runtime::test_authenticator` (the
`testing` feature, so no deployable holds it) is the software device a
test signs in with, on `p256`, its keys and ids drawn from its seed and
its signatures RFC 6979's, so it needs no generator:
`SoftwareAuthenticators` is `jadpo test`'s host's and a test Worker's.

**Confirming one request with a passkey** (area 8, "Confirm one request
with a passkey"; chunk R1). `RouteModel::confirm` becomes `RoutePlan::confirm`,
and the plan appends a `RoutePlan` with `Run::Confirmation(<route>)` at
`<path>/confirmation` for each, with the route's method
(`http::confirmation_method`); `routes::generated` lists it, so the
record, the graph (`generated_route`, parented on the route) and OpenAPI
agree, and `jadpo routes` shows it. `http::confirmation` answers it after
signing in, reading the request with `read_request` under the confirmed
route's number, and keeps the challenge through `http::passkeys` for two
minutes, bound to the person and `idempotency::digest` of the route and
input. `run_with_caller` calls `confirmation::check` after reading the
input and before the idempotency claim, so a replay under a key confirms
again and nothing runs unconfirmed. The ceremony is `Passkeys::start_confirmation`
and `finish_confirmation`, `webauthn-rs`'s passkey authentication behind the
same seam on every host, native and Workers alike. A route test arms
`Ctx::confirming` with `test_passkeys.confirm`; `http::route_test` takes it
for the next request to a confirmed route and answers through the route's
`…/confirmation` with the test host's authenticator.

**Magic links** (area 8, "Magic links"). The identity
reads `sign_in: { magic_link: }` into `Identity::magic_link` and
`on_first_sign_in:` into `Identity::first_sign_in`, whose action
`first_sign_in_action` checks once every signature is known; the schema
adds `jadpo_sign_in_requests` beside `jadpo_sessions`. The plan appends a
`RoutePlan` per `jadpo_std::http::MagicLinkStep` with `Run::MagicLink`
in the first API that accepts browser sessions, writes
`MagicLinkPlan::lookup` and `lookup_id` (a user by its address or `id`,
with its `active:`), numbers the first sign-in's callable, and adds
Jadpo's own email to the email plan (`EmailPlan::builtin`) with its
subscriber. The HTTP component answers the routes in
`http::magic_links`, with no idempotency key; the email's delivery makes
the link and the code (`magic_links::mint`) and `email::message` writes
it from Jadpo's messages, wrapped in the app's layout.

**The app's own sign-in email and sending** (area 16, levels 4 and 5). `MagicLink::email` and `send` are read as written and
checked by `sign_in_email` and `sign_in_send_action`; `MagicLinkEmail`'s
fields come from `jadpo_std::email` (`types::builtin_fields`, which
`pick:` copies from), and `SignInCode` is a `Builtin`. The plan sets
`MagicLinkEmailPlan::own` (the app email's key) and `send` (the action's
callable); with `send` the email's subscriber targets the action, with or
without an email connection. `email::message` fills the app's email from
the minted link and code and renders it as any email; the runner gives a
`send` action the `MagicLinkRequest` `magic_links::request_value` makes
for each attempt (`runner::run_job` runs it as a subscriber's action).

**Mail packages, partials and `email.sent`** (area 16). `jadpo_check::mail` reads each package's
`provides/email.jadpo` into a `Mapping` (`mail::mappings`) and checks
each email's `File` fields' sizes against it
(`mail::attachment_problems`); `emails::settings` takes a package's
connection that has one, and the plan carries it as
`EmailsPlan::package` (`PackageEmail`, its input as `MailInput`). The
runner's email delivery calls `email::send_package`, which builds the
operation's input as the provider's JSON, reads it with the input's
codec and makes the call through `provider::call`, unless the host's
driver for the connection `catches_mail()`, as a test's `Fake` does. A
partial (`Base::EmailPartial`, `emails::PartialFacts`) has template
callables keyed `email partial <name> html|text`; `{{ include }}` is
checked by `Body::include` (`IncludeFact`) and lowered to a
`Callee::Function` call given the including template's `locale` first,
its output joined unescaped; `emails::include_cycles` refuses a cycle.
`email.sent` is the generated namespace `email`'s member, checked by
`Body::sent_emails` and lowered to `Expr::SentEmails`, which
`Effect::SentEmails` answers from the email connection's
`Capability::caught()` as `SentEmail` records (`email::sent_email`).

**Documents rendered to HTML** (area 16, "Documents"; chunk C6). A
document (`Base::Document`, `FieldsBase::Document`) sits in a domain's
`Folder::Documents`, its `.html` read as a record
(`jadpo_db::is_document_template`); `documents::analysis` pairs each with
its template and picks the layout (`documents: { layout: }`'s, or
`shared/documents/layout.html`), and `documents::template_host` gives a
document's template its `locale` and fields under the email template
checks, with a `DocumentShape`. Its callable, keyed `document
<domain>.<Type>`, takes the document and the locale: `lower_template`
binds each field from the document with a `Var` of a `Field` read, and
returns what it writes through the layout's callable, `document layout
html`, given `content` and `locale`. `documents.html(document, locale:)`
is `Body::document_html`, `Reach::Document`, lowered to a plain
`Callee::Function` call of that callable, so both executors run it as
any function and deployables reach it through `reachable_bodies`;
nothing in the runtime is new.

**Documents as PDFs** (area 16, "Documents"; area 11, "How a package
provides a capability"; chunk C6b). `documents_mapping::mappings` reads
each package's `provide documents { pdf: { call: input: pdf: } }` against
its operations and settings, and `documents::connection` is the one
`documents: { connection: }` names once its package's mapping reads
(`documents.settings_invalid` otherwise, the connection needing no
`domains:`). `documents.pdf(document, locale:)` is `Body::document_pdf`,
`Reach::Pdf`, an effect typed `Bytes` whose one condition is
`timed_out`, mapped as an `ai` call's are; lowering makes its one
argument a `Callee::Function` call of the document's template, so each
executor renders the HTML as `documents.html` does, and the site is
`Callee::Pdf { connection }`. `documents::route_problems` follows each
route's `Runs` and `Calls` edges and reports every `documents.pdf` it
reaches (`documents.pdf_in_route`); personal data leaves through
`Through::Document`. The plan's `DocumentsPlan` holds the connection,
the mapped operation's number, its input mapping (`PdfInput`) and where
the PDF is in the answer; `calls::documents_pdf`, which the interpreter's
`Target::Pdf` and compiled code's `rt::documents_pdf` call, builds the
input and calls the operation through `provider::call`, so the call is
logged, retried, timed and held to `max_concurrent:`, its answer's
`Bytes` read where `pdf:` says. A test's host and `jadpo dev` give the
connection `PlaceholderDocuments`, whose `renders_placeholder_documents` sends the
render through `effects::call` as the capability's own `pdf` operation
and answers `jadpo_std::documents::placeholder()`. `jadpo package
conform <package> documents` runs *render* and *unavailable*.

**PDFs answered whole** (area 11, "Decoding"; area 16, "PDFs"; chunk
C6c). `providers::reads_whole` marks an operation whose `output:` is
`Bytes`, or a type built on it, and the plan carries it as
`OperationPlan::whole`; the operation may give no `output_at:`,
`failed_when:`, `wire_output:` or `decode:`, and `Bytes?` is refused
(`package.operation_invalid`). Its request asks `Accept: */*`, and
`provider::classify` reads a success's body whole as `whole_answer`, the
JSON text of its Base64, so the step record, the development call log,
`jadpo package record` (which keeps it as sent, not as a placeholder),
recordings and fakes all carry it as any answer and the contract's
`Bytes` codec decodes it. An answer longer than `MOST_ANSWER` (10 MB, the
whole-read limit `store.read` has) is `Answer::TooLong`: the hosts'
`whole` stops at the limit with `package::TOO_LONG`, the package driver
maps that to `TooLong` for a whole read, and the call's site faults
naming the operation, never trying again. A mapping's `pdf: response` is
the whole answer (an empty `DocumentsPlan::pdf`), and `document.html`
given to a `Bytes` field is `PdfInput::HtmlBytes`, its UTF-8, sent as a
file part. In `jadpo dev` a documents connection to a running service
isn't given `PlaceholderDocuments`, so the render goes to the service;
`--fake` keeps the placeholder. Gotenberg's package is the test fixture
`crates/jadpo-cli/tests/fixtures/packages/gotenberg`.

**Bulk mail** (area 16, "Bulk mail"; chunk L2e). `BulkEmailMessage` is
read as `Base::EmailMessage` everywhere but the graph, whose
`Base::BulkEmailMessage` keeps the kind in a type's identity;
`emails::EmailFacts::bulk` says which an email is, and a bulk email's
template host gives `unsubscribe_link` after its fields.
`emails::settings` reads `email: { bulk: }` into `emails::Bulk`, and the
plan carries it as `EmailsPlan::bulk` (`BulkPlan`: connection, sender,
package, store, key and origin settings, page), each bulk email's
subscriber targeting its connection; `EmailsPlan::package_of` picks a
connection's package and `connections()` both, which a test's host, `jadpo
dev` and a seed catch. `email::message` checks `jadpo_unsubscribes` in the
bulk store, mints the token (`http::unsubscribe::token`: the address
digest and its HMAC under the key ring), renders with the link and adds
`list_unsubscribe` and `list_unsubscribe_post` to the message, which the
SMTP driver writes as headers and a mapping gives as message parts.
`Run::Unsubscribe` answers `POST /email/unsubscribe`
(`http::unsubscribe::answer`) in the first API that accepts browser
sessions. `bulk_sends::sent_in_bulk` walks each body for an emit of a
transactional email in a loop, or in an action a batch's `each:` calls,
whose fields read nothing that varies by item. The health score's
`Check::Unsubscribe` reads the headers the dev inbox keeps.

**The app's own magic-link routes.** `MagicLink::
generate_routes` is read, and `Identity::magic_link_routes` is what the
generated routes, the API record, OpenAPI and `jadpo routes` list.
`magic_links.request`, `.redeem` and `.redeem_code` are `SessionOp`s
(`magic_link_op`), checked by `magic_link_call`; `SignInToken` is a
`Builtin` and `MagicLinkRedeemed` a built-in object. The interpreter's
`session` hands them to `http::magic_links::{request, redeem,
redeem_code}`, which run the generated routes' own `Site` steps: `ask`
in the action's transaction with the email as the action's event, and
`by_token`, `by_code` and `person` in transactions of their own, with
`on_first_sign_in:`'s action run outside the waiting boundary
(`Ctx::take_boundary`). A `Refused` becomes the route's response or the
operation's failure (`Failure::retry_after` gives `Retry-After`); the
binding cookie travels as `Ctx::sign_in_cookie` in and `Binding` out
(`Held::binding`).

**Policy** (area 9). `jadpo_check::policy` reads each
entity's `policy:` and `membership:` by name (`policy_read`,
`membership_read`) and root `policy { }` once (`root_read`), resolving
every entry of a grant list into a `Grant` (a field pointing at the
caller, a membership role through the reference it applies through, or
`Access`), each entity's tenancy and the fields only a listed action
changes; `access` gathers them for the plan and the report, and
`policy::reach` follows what each action and query reaches (`acts_of`,
by name from `body_facts`, like the store rules) to check each route
group's file (`reach_problems`). `jadpo-plan`'s `policy`
module compiles the grants into every statement at the one place
`Planner::access` already joined the lifecycle: a read's and an
update's or delete's `WHERE`, and a create's `INSERT ... SELECT ...
WHERE` over the new record's values (`jadpo_sql::policy`), with the
caller as parameters (`jadpo_std::policy::CallerPart`, `Source::Caller`,
`WriteSource::Caller`); each statement policy limits also keeps its text
without policy (`unpoliced`), which a test's call without a caller runs
(`Ctx::set_unpoliced`) and which tells a hidden record from a missing
one (a read of one record selects its grant instead). A
write's `PolicyRefusal` says what writing no row means, a listed
action's record-free line becomes a `Gate` checked as it starts
(`jadpo_runtime::admit`, by the action boundary), a listed query's line
the `gate` of its `ReadPlan`, which the store admits before the
statement runs, wherever the read comes from, and the identity plan's `GatedStatements` limit
listing, issuing and revoking credentials by the holder's grants. The
runtime raises `not_permitted` (`jadpo_runtime::not_permitted`) and marks
a concealed not-found failure `concealed_by: policy`; the interpreter sets
the caller of each call a test, fixture or seed makes from the
`Principal` it passes (the runtime's `call_as`, with the
parameter the plan names). `jadpo check` writes `build/report/permissions.md`
and `.json` (`policy::report`).

**Field restrictions** (area 9). `policy_read` also reads
each field's own `policy:` into `EntityPolicy::fields` (`FieldPolicy`:
`FieldAccess.server_only`, or the lists it narrows), refusing one that
widens its record (`policy.field_widens_entity`). `policy::proof` decides
who may read what from the grants alone: what is known of a caller on a
record (`Fact`: a grant they pass, a membership held in the record, the
tenant), moved along a reference (`Prover::along`), for each check they
passed to reach it (`Reached`). `policy::outputs` proves each query's
output fields and the parent every include reads; `policy::flow` walks
every action's typed body for where each value came from (`Prov`, flow-
insensitive per local, with a summary per action of what its result carries
and which parameters reach an output it builds) and checks every `Output`
and failure `client:` field it builds and every create's user fields
(`policy.role_field_create_forbidden`); `policy::reach` refuses a route
whose action always sets a field nobody may change; and `policy::calls`
holds each person a listed action's line names to every write, field
grant and listed line of each action it calls, through what that one
calls (`policy.call_ungranted`). A listed query's line joins its records'
`read:` in the proof (`Prover::lined`), as a role and the tenant
together. The plan adds each
restricted field's grants to the statement that changes it
(`Planner::field_policy`, beside `granted`, whose tenancy is
`in_tenant`), and an update's `PolicyRefusal::Probe` asks again under the
record's grants (`FieldProbe`) to tell a field's refusal, 403
`not_permitted`, from a hidden record. The report gives each restricted
field a row and `fields` in its JSON, and `graph::policy_nodes` adds
`grant`, `field_restriction`, `tenancy` and `action_exception` nodes with
`grants` and `scopes` edges.

**A route that sends raw bytes** (area 7, "Sending raw bytes" and "Answers that
never change"; chunk G3). `routes::Reader::sends` and `cache` read the two items
into `RoutePlan::sends` and `immutable`, and `RoutePlan::output` stays the
`Output`'s codec. `http::answer` is the one place a success is made, for either
executor, so both hosts and both executors send it alike: `sent_raw` takes the
field, and sets `Content-Length` itself because a `HEAD` clears the body after
that. Compiled code gets no writer for the route. A route test wraps the body in
the field's JSON and reads it through the codec. `idempotency::store_params`
keeps a body whose type isn't JSON as base64 with its type, since a kept
response is a JSON column. `policy::flow::cached_personal_problems` reports a
marked field in a kept answer once the routes are read, for the reason the
proof below does, walking in the mode that follows values to a model.

**An action on a `GET`** (area 7, "A `GET` that runs an action"; chunk G2).
`routes::Reader::run` lets a `GET` name an action, and
`types::read_only_problems` reports `route.run_kind` once the routes are read,
so the proof never sits inside `routes::groups`, which a route test's body
reads. `not_read_only` walks the graph from the action: `outside::does` says
what a site writes and which actions it joins, `steps::Calls` says whether an
outside call changes anything, and `emit` is read off the statement, an
email's counting and an event's not, over every site of a body, so a write on
one way through or in an inline function counts.
It keeps positions only in `own_changes`, which nothing but this check reads.
At run time `Ctx::read_only` marks the next boundary. It begins with
`Database::begin_read_only` (`BEGIN ... READ ONLY` on PostgreSQL, an ordinary
`begin_at` on a store with no such mode), `Boundary::transaction` refuses
`writes`, and a provider's changing call and a store's `put` are faults. `seal`
keeps the events it emitted in a transaction of their own, begun at the
boundary's isolation in the outbox's store, once the body has succeeded. A `GET`'s query and listing run the same way, and a
`HEAD` drops the stream as it drops the body.

**Listing tokens and keys from a `GET`** (area 8). A
route's `Run` has a `generated` field: `sessions.tokens` or the service
entity's `keys`, which no declaration holds, so it has no `Runs` edge. The
checker reads the call in `routes::Reader::generated_run` (one argument,
the holder's `id`; any other method is `route.run_kind`, a write is
`route.run_invalid`), types it `List<IssuedToken>` or `List<IssuedKey>`,
and `policy::reach` gives the route the holder's `read`
(`session_act`). `IssuedToken` and `IssuedKey` are `routes::wire::Shape::
Issued`: an object of `ISSUED_FIELDS` with no node in the graph, which the
record and OpenAPI write as a section and a schema of their own and
`jadpo-plan` gives a shape (`Types::issued_shape`) and an object codec.
The table's `Run::Listing { keys }` is run by `http::identity::list`, a
one-statement read in a boundary of its own at repeatable read that calls
the same `issued` an action does, so the plan's policy-limited statement
(`GatedStatements`) decides the list.

**Tenancy along references, and a test's idempotency key** (areas 9 and 13).
`jadpo_check::policy::Access::kept_in_tenant` says when a reference stays
inside the tenant; `Prover::along` moves the tenant, and a role held
through the record's tenancy, along it, so an include of a tenant's parent
proves. `Planner::kept_in_tenant` compiles each such reference a write sets
into its own statement as `jadpo_sql::policy::outside_tenant` (`NOT
EXISTS` a record with that `id` in another tenant), in the policed and the
unpoliced text alike, and `WritePlan::kept_in_tenant` tells the runtime
that writing no row without policy is `not_permitted` too, a create's or a
found record's. `policy::outputs` proves each field a query's or an
include's `where:`, `where_present:` and `order:` tests, and
`policy::flow` a `get`'s `id` and a transition's `when:`, like an output.
A route test's `request { }` takes `idempotency_key:` (graph
`Expr::Request::idempotency_key`), and the interpreter's `request` sends it,
or a fresh one from the test's seed, with every request but a `GET` (the
runtime's `http::test_request`).

**Line gates and what the flow check follows** (areas 8 and 9).
`ActionGrants::gate` decides who a listed line lets call its action as it
starts (`LineGate`), from the entities its own body writes
(`policy::reach::own_writes`, `line_gate`): the checker refuses a route
whose line lets nobody in, `policy::flow` counts on it, and the plan's
`gates` compiles it, refusing every caller when it can't build one, as
`http::identity::policed` refuses a credential statement with no policed
twin. `policy::flow` walks functions as well as actions; `Src::Decided`
carries what an `if`, a `match`, a loop or a filter tested into every value
made under it (`Walk::pc`), `Src::Record::given` keeps what a write set
in the record it gives back, `Src::Param` names the part of a parameter a
summary sends, and each value that finds a record is checked like an
output (`Walk::lookup`). `Prover::field_readable` asks the record's `read:`
too, except of a created record (`Fact::Fresh`) or its `id`; an update's
record is proved once for each record its target may be (`targets`);
`Fact::MaybeHidden` keeps a membership read as a parent from proving a
role, `Prover::proves_on` proves a list naming every role held in the
tenant from the tenant alone, and an optional `role:` proves none.
`policy::outputs` checks each include's reference (`Unproved::Via`). The
plan founds a tenant only at a membership's create whose scope is the `id`
of the tenant record the same body created (`Planner::founds`), while
`jadpo_sql::policy::unheld` holds for every membership held in it
(`Planner::nobody_in`); a tenant's unique keys end with the tenancy
column (`data::key_columns`, from `policy::unique_within`), and
`Entities::key_decides` says when tested fields find one record. It adds the caller's membership
in the new tenant to a move (`Planner::moved_to`), and asks a guarded
transition's probe with its fields' grants, so a field's refusal is 403
before the condition's 409. `types::decl::holds_principal` follows named
types.

**Deadlines and request limits** (areas 6, 7, 8 and 13), each in the
runtime or the native host. A route sets the
request's deadline on `Ctx` (`set_deadline`, read from
`Host::monotonic_ms`, which a test's host leaves `None`); the
interpreter's machine checks `Ctx::out_of_time` once every 4,096 tasks and
stops with `FaultKind::DeadlineExceeded`, and the component answers any
body that finished past the deadline as one the timer stopped: abandoned,
its claim given up, 504. A held commit that finds a concurrent change runs
the action again within `RERUN_ATTEMPTS` and the same deadline; a claim
that lapsed before the commit is `unavailable`. A route anyone may call
counts a request with a credential against its address before it runs;
`boundary::caught` restores the session effect and `issued` with the
outbox when a handled action fails. Before routing, a header value that
isn't printable ASCII is 400 (the native host passes every value, as
`from_utf8_lossy` reads it); a route refuses a query string or a body it
doesn't read as `unknown_field`, and reads a body only with a JSON
`Content-Type`. `jadpo_value::json` leaves an omitted `Input` field out
when it writes one, so a route test's body is the one a client sends. A
page's bad cursor answers `invalid_input` naming its field
(`http::cursor_field`). Natively, hyper has tokio's timer and a 10-second
header timeout, a body has 30 seconds, a write waits at most 30 seconds
for the client to read (`http::WRITE_TIMEOUT`, so a client that never
reads its answers doesn't keep its connection), the listener holds at
most 1,024 connections (`http::MAX_CONNECTIONS`), and its workers open at
most 80 PostgreSQL connections between them ("Database connections",
below), a transaction past its worker's part waiting for one to go idle or
close. A statement whose caller gave up on it (a request past its
deadline, a run stopped) has the server asked to stop it
(`postgres::driver::Running`), over a connection of its own, and its place
in the worker's part goes back once the server was asked. The request
stops whatever the session is at, so one in a transaction is sent only
once the server says the transaction has begun: stopping the `BEGIN`
would leave the statement sent with it to commit alone. A `COMMIT` is left
to finish. On Workers nothing is asked, since a socket there ends with its
request. `jadpo-check` derives each route's OpenAPI
responses from what it runs (`openapi::facts`: policy reach through calls,
`types::used_stores` for 503, `types::written_stores` and
`types::unkept_responses` for what an `Idempotency-Key` keeps), writes
`Time` and a mixed enum's plain variants as they are sent, and puts each
API's sign-in methods (`apis::accepted_methods`) and each route's caller
kind in the record.

**Database connections** (area 14, "How a server shares its connections";
chunk 9.8). `connections::Shares` (`jadpo-host-native`) divides a native
server's total, `JADPO_DATABASE_CONNECTIONS` or 80, before a worker starts:
`serve::standing` counts what stays open outside any transaction (each
worker's `LISTEN`, the first worker's advisory locks), and the rest is
divided evenly, the first workers taking the remainder. The parts are fixed
rather than borrowed from one pool. HTTP connections are handed to the
workers in turn, so their loads are close, while a pool would have workers
closing each other's idle connections across threads. Each part is a
`postgres::Share`, which all of a worker's stores draw on, so it needs no
lock.

Work that may need several connections at once, in one store or over
several, is given its next only while as many would be left as it may still
ask for (`Share::turn`), so work that needs two never waits for itself.
`serve::at_once` says the most any of a program's work needs, which is one
in most: then nothing is kept back or counted. `Holding` counts what each
piece of work has open. A debug build refuses work that asks for more than
was said, or gives back a connection before a later one, and names where it
asked. A release build ends such a wait after 30 seconds, or at the
request's deadline.

A full share's idle connection makes way for another store only when that
store has at least two fewer, or once it has been idle for a second, so two
busy stores don't close and reopen each other's. Work that has a connection
already doesn't wait for either, since it keeps others waiting.

A store keeps every connection it is given back, so work that comes after as
much as before opens none. In a server's total, one idle for 5 minutes
(`IDLE_FOR`) is closed (`Pool::close_when_idle`), but never the last idle one
its store has in that worker, so the first request after a quiet spell opens
none. Another store can still take that one's place. One task does this for
each store in each worker, and ends once at most one is idle. Work takes the
connection used last, so the others rest while there is less of it.

The workers open at most 64 connections between them at the same moment
(`connections::OPENING`, chunk 9.9), so that a cold server doesn't fill the
queue the system keeps for PostgreSQL. Each worker's `Share` counts those it is
opening (`Opening`) until the server has answered to begin TLS, or without TLS
until the connection is ready. `Share::turn` has other work wait for one, but
never work that has a connection already, or a store that is opening none. A
store that draws on no share has no such limit.

A connection keeps its place until its socket has closed, for 5 seconds at
most. A store drawing on no share, as on Workers, in `jadpo dev` and in
tools, has `MAX_OPEN` (10) of its own, as each store of a server that sets no
total does within its worker's part.

**What both executors share, and round trips.** What compiled code must
share is the runtime's or the plan's, as reads and writes are. The action boundary checks an action's gate before its body
runs, whichever executor supplies the body (`ActionBody::gate` and
`site`, from `CallablePlan::gate`); a test's, fixture's or seed's call
runs as the argument the callee's plan names as its caller, the parameter
typed `Principal`, `Principal.user` or `Principal.service`
(`CallablePlan::caller`, `QueryPlan::caller`, run by `jadpo_runtime::
call_as`), never a value's type name; a route test's request, its
`Idempotency-Key` and its credentials are built by `http::test_request`
and sent by `http::route_test`; and a deployable hands each request to
`http::serve_request(app, executor, host, worker, request)`, which makes
the context under the host's wall clock (`Host::now_ms`), the request id
and the answer, as `jadpo dev` does (`http::Worker` is what the
component keeps between one worker's requests). Rate limits are a host
capability (`Host::rate_limit(key, limit, now)`, a future, as Redis or a
Workers binding needs): natively `NativeHost` counts in bounded memory,
`RateLimits`, one table for all of a server's workers, unless a
deployable's worker is told to count in the Redis store `rate_limits:`
names (`NativeHost::counting_in`), and a test's host counts nothing. On
Workers there is no native default: area 16 keeps counts in memory only
where memory lasts, and its "Rate limits" decision requires a Redis
connection or Cloudflare's rate-limiting binding there, with the isolate's
memory counting only while that can't be reached, which is the one reading
both give: the plan's route table carries the store
`rate_limits:` names (`RateLimitStore`, with a binding for each limit
on Cloudflare's), the Workers host counts in it, and `jadpo check`
refuses a Workers deployable that serves an API without one. Both hosts
ask a Redis store the same way (chunk Q8): `ratelimit::counted_by_store` asks the
factory's driver (`Drivers::counting_store`, a `ratelimit::CountingStore`)
unless the server's or isolate's `StoreHealth` says it failed in the last
`STORE_PAUSE_MS`, and gives `None`, for the host's memory, when it can't
count, logging `rate_limits.fallback` once an outage. The driver
(`jadpo_drivers::redis`) speaks RESP over the host's `Transport`: one
connection a driver, run by a task the transport spawns, every caller's
commands queued to it and their replies handed back in order, so a native
worker pipelines its requests' counts on one connection while a Worker
opens one an invocation, ended by the driver's drop as 8.4e asks. A count
is one `MULTI` (`SET <key> 0 PX <window> NX`, `INCR`, `PTTL`) under
`redis::rate_limit_key`, BLAKE3 of the key, bounded by `redis::ASK_MS`,
after which the connection is broken so the next ask opens another.
`redis::testing`, behind the `redis-testing` feature that only tests
turn on, is the double they count in, in-process or on a port, and the
run's real server when it has one (`JADPO_TEST_REDIS_URL`, as CI's
jobs set). A route's or an
API's own `rate_limit:` reaches the runtime on its `RoutePlan`
(`RouteLimit::Own` of a `RouteRateLimit`, its count's key starting with
the route's key or `api <name>`), counted in place of the defaults through
the same capability; `rate_limit: none` is `RouteLimit::Off`, which counts
nothing but a credential the route refuses, against the address's default
(chunk B18). The API record's `rate_limit none` is what
`acceptances::compare::rate_limits` compares, a new route or API included. A
route the runtime answers has no `rate_limit:`: `limit::generated`,
`limit::magic_link` and `limit::privacy` say what it is limited to, for
OpenAPI and `jadpo routes`, and a magic link's or an address check's
refusal gives the limit it was over in the `RateLimit` headers (`Refused::Limited`,
carried on a raised `Failure` as `rate_limit` for a route of the app's own). The
store's bindings are numbered from every limit the app writes, and the
in-memory table drops the counter whose window ends soonest whatever its
length. Round trips: the sign-in lookup, an idempotency key's claim (one
`INSERT ... ON CONFLICT` that also gives back what the key is kept with)
and its release, the response a failed action keeps, and `SELECT 1` each
run as one statement on their own (`Database::query_once`, autocommit),
and the PostgreSQL driver sends a transaction's `BEGIN` with its first
statement, both written before either answer is read. A `GET`'s query or
`get` that is one statement whatever it finds (`read::one_statement`: no
includes, search settings or recheck) is its transaction's last
(`ActionBody::one_read`, `Transaction::last`), and the driver sends the
`COMMIT` behind it too, so the read waits on the store once: a
transaction begun `READ ONLY` has nothing a later rollback would undo, and
PostgreSQL answers the `COMMIT` after a refused statement by rolling back.
A transaction that may write never does this, since what it wrote is
judged before it is kept, nor does one held open for another to end, and a
statement after the last is a fault. On Workers, where each socket write
and read costs more than the work around it, the messages saved are CPU as
well as waiting. An idle connection
found closed at that first round trip ran nothing, so it is sent again on
another, but an autocommitted statement only when none of
its bytes were written, since once it left the server may have committed
it. Each attempt at a server, from the socket to its being
ready, is bounded by the address's `connect_timeout`, or 10 seconds, and
the native transport gives up on a socket that hasn't opened in 10
seconds. A `get` or a query for one record that policy
limits selects its grant as a column (`Select::permitted`) and filters
only on what it asks and the record's visibility, so one statement tells
a hidden record (`concealed_by: policy`) from one that isn't there; rows
the caller may not read are dropped before its includes run. Counted at
the transport against live PostgreSQL once connections are open
(`crates/jadpo-cli/tests/round_trips.rs`): a signed-in write with an
`Idempotency-Key` takes 5 round trips (the lookup, the claim,
`BEGIN` with the insert, the response kept, `COMMIT`), and a signed-in
`GET` policy hides takes 2 (the lookup, and the read with its `BEGIN` and
`COMMIT`); the write's repeat takes 2.
`/health/ready` is answered from the worker's last check for a second
(`Host::monotonic_ms`), so probes cost each store at most one statement a
second per worker. An isolate's start has just compared every store, so it
counts as a check made when it began to ask (`Worker::stores_answered`):
a check within a second of that asks nothing. The interpreter's machine gives the thread back each
time it checks a request's deadline (`Step::Yield`,
`jadpo_runtime::yield_now`), so a route that computes without waiting
doesn't hold the requests its worker serves until its deadline; an inline
function inside a collection operation still only stops there.

**Caches** (area 5, "Caches" and "What a change clears"; chunks Q9 and
Q15). A route whose `run:` is a query with `cache:` carries a
`RouteCache` on its `RoutePlan`: the cache connection, `keep:` in
milliseconds, the entities its statements name
(`jadpo_plan::caches::Tables::read_by` over `ReadPlan::statements`, each
entity's table as `jadpo_sql::ident` writes it, so policy's subqueries
count), the query's key with a digest of its read plan, and `apart`, how
its own entity's entries are kept apart (`jadpo_std::caches::Apart`):
by the fields its `where:` compares with `==` to an argument, each with
the `Param` its statement binds (`By::Arguments`), else by tenant, with
the read of the caller's tenants (`By::Tenants`), as
`jadpo_plan::caches::kept_apart` decides from the query's model and
`Tables::reads_again` allows, its own entity then left out of the
entities read whole. Every `WritePlan` carries its `entity` and `apart`,
where its row holds each such field's value before and after
(`HeldApart`), which `writes.rs` makes its statement give back (a
create's `RETURNING`, a delete's, and an update's own `FROM (SELECT ...
FOR NO KEY UPDATE) AS "jadpo before"`, `jadpo_sql::statement::from_before`),
for every field `caches::apart_columns` finds; and `clears`, by cache,
its entity's own tag and, for each set of fields its entries are kept
apart by, a `ClearApart`, or its entity's whole (`whole_tag`) where the
row can't give them, and for a delete each entity its cascade may reach,
whole. A `PurgePlan`'s clears are its entity and its referrers, whole,
and the `ErasurePlan` and an erasure's write clear everything every
cache holds; the plan works them out from every cached query, a
deployable's pruned plan planning those it doesn't serve apart, since
its writes still clear them. `RouteTable::revisions` is the longest `keep:`, `None` with no
cache. The runtime's `caches::read`, which both executors reach through
the HTTP component, keys an entry by BLAKE3 of the route cache's key, the
arguments (a secret among them reads the store) and every caller part
(`read::callers`), asks `Cache::look` for the entry and the entities'
generations in one round trip, and on a miss, or an entry under other
generations or read before the request's revision, reads the store and
`keep`s the answer as `{"generations", "filled", "value"}`, the value in
the route's output codec, deleting it when the generations moved while it
read. An entry kept apart (`caches::Tagged`) asks its entity's own
generation and its fields' covered tag beside each value's and holds
their difference, and is listed under each value's tag and its entity's
whole; one kept apart by tenant runs the tenants' read and asks their
generations before it reads the store, keeping their digests in the
entry. Each statement's write works its clears out from its row
(`caches::resolved`), the boundary gathers them and, once it commits,
`caches::clear` adds one to each tag's generation and deletes the
entries each tag's list names; a cache that can't answer is owed the clear in
`CacheHealth` (the process's, so a server's workers share it), left alone
for `STORE_PAUSE_MS`, tried once more through `Host::defer` and before its
next use, and no entry reading what it owes is served meanwhile. Hosts give
the cache by connection (`Host::cache`): natively and on Workers the
factory's driver, a Redis connection (`jadpo_drivers::redis`'s `look`,
`keep`, `forget`, `clear`) or `MemoryCache::process` for `Driver.memory`;
`NativeHost::caching_in_memory`, `jadpo dev`'s, every cache in the
process's memory; and `test_run::once` each cache a test's own
`MemoryCache`, through `Faked::with_caches`, so both executors and
workerd run the same code. A successful write route's response carries
`Jadpo-Revision` and its cookie when `revisions` is set
(`caches::revision_headers`). Proved against the in-process double and,
when the run has one, a real Redis (`jadpo-host-native`'s
`redis_caches`), and end to end under `jadpo dev` against live
PostgreSQL (`jadpo-cli`'s `caches`): a change behind the app's back unseen,
a later revision skipping, a write clearing, and an erasure leaving no
copy; for entries kept apart, a change to a product leaving another
category's page served, a move clearing both, a rolled-back action
clearing nothing, a cascade clearing every page, and two moves racing
each reading in its own statement the category the other left, at read
committed and at repeatable read; area 5's projects show the same in
each test's record, which the differential run holds compiled code to.

**Record caches** (area 5, "A record cache"; chunk Q9b). The checker
reads an entity's `caches: { records: }` with its store
(`EntityModel::records_cache`, `jadpo_check::caches::records_read`, the
same settings a query's `cache:` takes, as `data.cache_invalid`), and
`caches::record_cache_read` decides what a copy keeps (every field but
those `caches::left_out` names: sensitive, sealed, a `File`) and whether
the entity's `read:` grants can be held to it, refusing a role, a tenant
and a user field it leaves out. `caches::record_lookup` decides which
queries a route's display read of is served from it: at most one record
by `Entity.id == <argument>` alone, giving only kept fields, with no
`cache:` of its own; the plan, the query report and the deployables'
reach all read it. The plan gives such a query a `RecordRead`
(`jadpo_std::caches`) on its `QueryPlan`, which a route running it
carries in its `RouteCache::records`, its copies kept apart by `id`
(`By::Record`, chunk Q15) and its key the entity's name with a digest
of what a copy keeps: the
`id`'s `redis::Given`, each kept field's born name and codec, the
entity's `read:` grants as `RecordGrants`, the query's own type as a
`redis::Element`, and `fill`, a read of the record by `id` with no
policy, as `visible:` lets reads see it. Every entity's record cache joins
`Caching`, so each write of the entity clears the copy of the record it
wrote whether or not this deployable serves a route reading it. The runtime's `caches::records`
checks a listed query's line, keys the copy by BLAKE3 of the cache's key
and the `id`, looks for it and the entity's generation in one ask, and on
a miss runs `fill` and keeps the record by its born names, as `read`
keeps a query's answer; then it holds the record to
`jadpo_runtime::policy::permits`, a record the caller may not read being
the query's not-found failure, concealed (`store::not_found`), and makes
the query's type of it (`redis::element`). Where a route runs it, its
future is boxed, so a Worker's request frame, which every route's shares,
grows by a pointer alone. Proved in the runtime's own
tests over `MemoryCache` (one copy for every caller, a change behind the
app's back unseen, someone else refused from it, a later revision
skipping, a clear emptying it), the plan's and the checker's
`record_caches`, the area page's project under `jadpo test`, and end to
end under `jadpo dev` against live PostgreSQL (`jadpo-cli`'s `caches`).

**Entities in Redis** (area 5, "Entities in Redis"; area 6, "Reading and
writing entities in Redis"; chunk Q10). The checker marks an entity whose
`store:` is a Redis connection (`EntityModel::redis`, with
`expires_after_ms`), leaves it out of every schema, migration and foreign
key, and refuses what only a database keeps where it is written
(`data.redis_unsupported`, `query.redis_unsupported`,
`jadpo_check::redis`); `jadpo_check::redis::lookup_of` decides how a query
finds its records, which the plan reads too. The plan gives each read and
write of one a `RedisRead` or `RedisWrite` (`jadpo_std::redis`) on its
`ReadPlan` or `WritePlan`, whose statement is then empty: the entity's
keyspace, its record's codec by born names, its expiry, its unique and
indexed fields' codecs, and its grants as `jadpo_std::policy::RecordGrants`;
a write's `set:` as `Kept` values, the inputs its site works out or what
is stored, added and taken away. `store` sends them to
`jadpo_runtime::redis`, which works each write out where it is made and
keeps it in the action's boundary (`Pending`), where later reads see it,
and holds each record to the policy `jadpo_runtime::policy::permits`
applies to a record read whole, the seam a record cache will use. As the
action commits, `redis::commit` sends one `Commit` of checks (each record
at the revision read, each unique value free) and changes; a check that
fails on an update by `id` that read nothing is worked out again against
what is stored then, and any other is a concurrent change, so the action
reruns. A savepoint keeps a copy of what is pending. The store is a
`redis::Records`, from `Host::records`: natively and on Workers the
factory's Redis driver (`jadpo_drivers::redis::entities`, an `MGET`, a
`ZCOUNT` and two Lua scripts sent with `EVAL`), `jadpo dev`'s
`MemoryRecords::process`, and in a test, through `Faked::with_records`,
one `MemoryRecords` per Redis connection, empty at its start, which
behaves as the driver does: every store asks a check through
`redis::holds`, and the RESP double runs the scripts by it. Proved against
the double and, when the run has one, a real Redis (`jadpo-host-native`'s
`redis_entities`), and through `jadpo test` both ways by the area pages'
projects.

**The client's address.** The address a request counts as,
for the default rate limits, `jadpo dev`'s request lines and the request
timeline, is chosen in the runtime from plan data and not by a host:
`application { client_address: }` is `RouteTable::client_address`, read
with the settings the app started with into `http::address::ClientAddress`
(`ClientAddress::read(plan, values, Target)`), which the program's
`Started` holds and the context reaches.
`serve_request` sets the chosen address on the context (`Ctx::client`) and on
the response (`Response::client`) before anything else runs, and
`by_address` counts that. A host only gives the connection's address
(`Request::address`; natively the peer's), so the Workers host uses the same
code with `Target::Workers`, where the default is `cloudflare`
(`CF-Connecting-IP`) and `read` refuses every other source (`NotAccepted`)
for the deployable to report as a start-up problem, which a Workers
deployable does (`client_address_refused`). With
`hops: N` the client is the N-th address from the right of `X-Forwarded-For`
(every line joined) or of `Forwarded`'s `for` parameters; a header that is
short, invalid or missing gives the connection's address, never a guess, and
addresses are kept in one spelling. Natively the workers share one
rate-limit table, so a client is counted once whichever workers its
connections reach.

**Configuration.** Starting is one function, `jadpo_runtime::
config::load`, given the plan's settings, their compiled validators and a
source of variables (`Variables`, a host capability: `Host::variable` is the
process's environment natively and the Worker's bindings on
Workers). It reads only the variables the settings name, decodes each with
the setting's codec, and gives the checked values or every setting that
stops the start, as the setting, its variable and the rule it breaks, never
the value; `check` gives the same readings as `set`, `default`, `missing`
or `invalid` for `jadpo config check`. A test run reads `test:` values,
defaults and secrets it makes at random (`Mode::Test`). The checked values
are text, `Send`, so every worker thread decodes them into its own values
(`Started::new`, which `Program::with_config` calls), and a
secret's text is held there and nowhere
else (its `Debug` leaves it out); the interpreter reads a setting like a
constant. Nothing here is interpreter-only, so the compiled deployables
call the same function, on Workers with the Worker's bindings.

**The system caller and the runner.** Background work,
area 12's schedules and subscribers, acts as the system (area 9,
`Access.system`): `Ctx::system` holds it, with the tenant a subscriber's
event came from, and only the runner sets it (`Ctx::become_system` is
the crate's own); `set_caller`, `set_unpoliced` and every request the
HTTP component answers clear it. Policy binds it as two caller parts,
`CallerPart::System` (whether the system runs the statement) and
`CallerPart::SystemTenant` (its tenant or `NULL`): the plan compiles
`Access.system` to the first, and on a tenant's records adds
`jadpo_sql::policy::system_in_tenant` beside the memberships, so a
request, for which they are `false` and `NULL`, is never let in by
them. A listed action's `Gate` says whether its line names the system
(`Gate::system`) beside the callers it lets in (`Callers`).
`jadpo_runtime::runner` drives an `Executor` for work no request waits
on, each `Job` (a callable, its arguments and the system it runs as) in
a boundary of its own:

- **deferred**: a committed action's outbox is left on the context as
  `Deferred::Deliveries` (`Ctx::defer`), and a batch run it started as
  `Deferred::Batch`, never run in the request; `serve_request` moves what a request left
  to `Response::deferred`, and the host hands it to `runner::after_response`,
  which gives `Host::defer` a future running it once the
  response has been handed back: natively the HTTP worker takes it
  (`Handler::take_deferred`, `NativeHost::take_deferred`) and spawns it
  on its own thread's `LocalSet`, where it shares the worker's program,
  so no background thread needs a program of its own; on Workers,
  `waitUntil`. Each piece gets its own context under the
  host's clock and no seed, as the system; what it sets off runs after
  it;
- **while a route waits**: `runner::settle_within` runs a route's
  follow-on work before it answers (`settle:`), then gives the
  context back to its caller;
- **per item**: `runner::items` runs a callable once per item, and
  inside a `runner::Batch` (a transaction of its own, begun as it opens)
  each item's action joins it in a savepoint and is undone alone when it
  fails, as `boundary::Undo` undoes a caught call; the run writes its
  position in `Batch::transaction` before `Batch::commit`, so a stopped
  run resumes after the last committed batch.

A host with nothing to run deferred work on (a test's, a tool's) drops
it, and the outbox keeps what it held. Schedules run their actions
through the same runner.

**Within a host's budget** (area 12's "Running background work").
Each invocation of background work (`budget::Invocation`: after a
response, the tick, or work handed on) runs within the budget its host
gives it (`Host::budget_ms`, at most `RUN_LIMIT_MS`, 15 minutes; the
runtime's default and the native host's is all of it, a test's host may
give less, and Workers' are 30 seconds after a response and for work
handed on, 15 minutes for the cron). `budget::Budget` measures it on the
host's monotonic clock and keeps a tenth back, at most 5 seconds, for
giving claims back: `runner::drive` takes a piece only while it isn't
`spent`, and what it doesn't reach stays in the store (a delivery
`pending`, a batch run on its row), handed on by `after_response` to a
fresh invocation (`Host::hand_on`, given a `runner::HandOn`: natively a
task of its own running it, on Workers a request to the Worker itself
naming each piece by its record) when the invocation ran
something, else left for the tick. One helper runs an
action within it, `runner::within_budget`: the body raced against
`Budget::cut` (the run limit or what is left before the time kept back,
whichever is sooner, or the host shutting down, `Host::stopping`),
never the commit (`held`), with the interpreter's deadline
set to the same limit; work that isn't an action (a purge, a batch's
page) runs within it through `Budget::run`. A delivery or a schedule's
run the limit stops ran out of time (`deadline_exceeded`), settled
against its budget; one the host's shutdown stops is given back as it
was. One lease helper, `lease::{claim, release, until}`, serves the
three kinds of claimed row (`outbox::Leased`, `schedules::Leased`,
`batches`' own), each lease lasting what is left of the claimer's
budget and `lease::MARGIN_MS`, a minute; a batch run renews its own with
each page's commit.

**Events.** The checker reads each subscriber
(`jadpo_check::events`: `subscribers_in` per file, `subscribers` for
the plan; `on:` an event type, `run:` an action of its own domain with
`event` paths as its arguments, `retry:`, and the event's field holding
the tenant's id), which actions emit through what they call
(`emitting`, from a `Fact::Emits` in each body's facts) and where each
keeps its outbox (`outbox_store`: the store it writes, else
`events: { store: }`, else `event.store_required`; nothing defaults to a
store called `main`, §2.10; the schema gives that store its outbox
tables even when it holds no entity); a subscriber whose
action reaches a list that doesn't name `Access.system` is
`policy.system_grant_missing` (`policy::reach::system_refused`). The
plan holds the subscriber table (`jadpo_std::subscriber::EventsPlan`,
`Plan::events`) and each emitting action's `CallablePlan::outbox`. The
interpreter's `emit` writes the event's payload through the JSON table
and hands the runtime an `Event` with its subscribers' keys
(`Ctx::emit`, refusing past 1,000 events or 64 KB). The boundary seals
a succeeding body (`boundary::seal`): in its transaction, beginning one
in `ActionBody::outbox` when it has none, it writes one `jadpo_outbox`
row per event and one `jadpo_deliveries` row per subscriber (two
statements, `unnest`ed arrays), and for a subscriber's delivery its
handled record (`jadpo_handled_deliveries`); once it commits, the
deliveries are `Deferred::Deliveries`. `runner::deliver` claims a
delivery's record in one statement, finds its handled record or runs
the subscriber's action as the system limited to the event's tenant,
in a new span of the event's trace (`outbox::Trace`, `Ctx::trace`,
which the HTTP component starts, continuing a trusted caller's
`traceparent`), and
records `succeeded`, `pending` with a backoff (`outbox::backoff`, full
jitter, lengthened by `outbox::wait` to a provider's `Retry-After`, which
`boundary::refused` keeps on the `unavailable` it raises as
`Failure::wait_asked`) or `failed`; `runner::sweep` delivers what is due in a store,
for the minute tick. The statements are `jadpo_runtime::outbox`'s,
on its own system tables, as the idempotency keys' are.

**Delivering once, within limits.** `boundary::seal`
writes a delivery's handled record after the outbox rows, in whichever
store the transaction is in by then, and a subscriber's plan names the
store its action writes or else its outbox store, so an action that
only emits keeps one. `runner::attempt_delivery` claims at the host's
time (a lost lease's last failure becoming `lease_expired`), gives up
without running a delivery claimed over its budget or past `within:`
(`outbox::GIVE_UP`), and runs the action within the invocation's budget,
or, while a route waits, against its `within:`, which
gives the delivery back. Either races only the action's body
(`runner::held`, `Ctx::hold` and `commit_held`, as a route does), never
its commit.
`runner::drive` reads the host's clock per piece, so the sweep never
runs late work at the tick's time. A batch run's row keeps the chain
depth it started at (`depth`), which each page's context takes; each
item resets the boundary's event allowance (`Boundary::allowance`); and
hourly housekeeping deletes runs that ended 30 days ago with their problems
and cancels.

**Bounded delivery sweeps.** A sweep reads at most 100
oldest due deliveries, waking breakers and parking lost/unreadable work first.
It partitions that selection round-robin into four static lanes and drains
them with the same local `race::join_all` schedules use. Every lane calls the
ordinary serial `runner::drive`: each piece gets its own context and current
host time; descendants and a batch run's own batches remain sequential. Four
is an implementation bound, shared by both targets, below Workers'
six connection-opening slots; every actual connection/provider call retains
its host guard. Lanes share the invocation's host and budget, and stop
admission when spent or shutting down while draining admitted work through
the usual claim, body-only timeout, held commit, retry/release and
handled-record paths. Unstarted work remains durable for the tick. Static lanes do not steal
work, so one slow lane may outlive the others; completion order is unspecified.
After-response work and route settlement use the serial driver.
Real PostgreSQL regressions rendezvous four subscriber bodies, enforce 100
selected deliveries including sequential descendants, race duplicate sweeps,
and advance shutdown/monotonic expiry after four claims, proving settlement
without assuming a fast machine. The focused 10,000-delivery method and
comparator boundaries are in `benchmarks/README.md`.

**Fast ticks and hourly housekeeping.** Prompt work stays on
ordinary ticks: due schedules, delivery sweeps and breaker alerts, queue
receiving, polls, unfinished-work metrics/alerts and expired batch-lease
recovery. Retention runs afterwards, once an hour per successfully completed
store, in `schedules::housekeeping`. The generated `jadpo_housekeeping` table
holds a singleton slot, random `lease_id`, `lease_until` and `last_cleaned_at`.
It is part of physical schema snapshots, generated migrations, drift checking
and prepared-statement coverage, including schedule-only and AI-usage-only
stores. There is no runtime DDL or state hidden in application rows.

One conditional upsert claims a due store. The lease uses the remaining tick
budget plus the existing minute margin; release/completion matches its random
identity, fencing a former owner. Stores contend independently: a successful
store is not suppressed by another store's failure. Completion requires every
eligible delete to finish; failure, a 10,000-row cap, exhausted budget or
shutdown leaves the previous completion unchanged, so the next tick may
resume. A crash leaves a lease that expires. Every delete admits at most
1,000 rows per batch and ten batches, checking budget/shutdown between batches.
The retention windows and event/delivery/handled ordering are fixed: local
handled deletion commits atomically with its event, remote handled deletion
follows that commit; interruption can retain a safe orphan, never remove a
replay guard early. Expired auth and idempotency reads enforce expiry
independently of cleanup.

`SchedulesPlan.cleanup_schedules` and `.cleanup_batches` come from whole-schema
`SCHEDULE_RUNS`/`BATCH_RUNS` holdings, separately from runnable schedules and
batch bodies. `ticks()` includes those holdings. A web role can therefore win
cleanup for a shared store without omitting history that only the jobs role
executes. Every role keeps all PostgreSQL and Redis connection settings;
providers and unreachable bodies are pruned. Pruned-plan
and native two-role regressions cover a state-only schedule store, batch
history/problems/cancels in another store, no web runners, and the jobs tick
skipping completed cleanup while retaining prompt work. Live contention,
failed/partial/crashed retry, stale-owner fencing, independent stores, retention,
budget/shutdown and cross-store handled safety run in the gate.

**Schedules and the tick.** The checker reads each schedule
(`jadpo_check::schedules`: `every:` and `run:`, an action of its own
domain taking nothing) and where their state is kept
(`schedules_settings`: `schedules: { store: }` or the only database, else
`schedule.store_required`); the plan holds the schedule table
(`jadpo_std::schedule::SchedulesPlan`, `Plan::schedules`, which the
runtime reads from `Executor::plan`) with the stores holding the
runtime's own tables, and the stores sessions and service keys are kept
in. `jadpo_runtime::schedules::tick(executor, host,
now)` is the one entry point every host calls: it makes and touches each
schedule's state row (`jadpo_schedules`), takes the lease of each one due
in one conditional statement, runs them side by side as the system with
no tenant under the tick's clock and a new trace, records each run and
skipped tick (`jadpo_schedule_runs`) and delivers what they emitted; then
in each store it calls `runner::sweep`. Queue receiving, polls and
unfinished-work observation remain prompt, followed by `schedules::HOOKS`,
which picks up batch runs whose lease lapsed (`batches::resume`). Hourly
housekeeping then sweeps expired keys, retained events/deliveries/handled
records and ended sessions, tokens, service keys and other runtime history
in their stores, as described above. The
whole tick runs within the budget its host gives a tick,
each step starting only while it isn't spent, its runs' actions through
`runner::within_budget`. Natively the HTTP server's first
worker runs a timer that starts the tick at each whole minute of UTC, or
each shortest `every:` (`Handler::tick`, `schedules::tick_every_ms`);
`jadpo dev` ticks. The tick raises the alerts too
(`watch::raise`): once its schedules have run, it works out which hold
for each schedule and records them on its state row (`alerts`, each id
with when it was raised) in one conditional statement, so of several
instances' ticks, or Workers invocations, the one that changed the
record raises what newly holds (`Ticked::raised`), once until it stops
holding. Readers (`jadpo schedules`, `jadpo why`) work the alerts
out from the rows when they read, since a stopped application raises
nothing; `jadpo why`'s answer is decided by the runtime as data
(`schedules::why`), which the CLI says in words. On Workers the minute's
cron trigger calls the same function ("The cron on Workers").

**Calendar schedules, schedules over records and later runs** (area 12,
"At a time of day", "At times kept in records" and "Running an action
later"). The checker reads `at:`, `on:` and `zone:` into
`jadpo_std::schedule::Calendar`, and `each:` into `Each`, the entity's
read of every record in `id` order (`Planner::every_record`, at most
10,000) with each argument's path in the record and its tenant. A
calendar schedule's `next_run_at` is its next time from
`jadpo_value::temporal::next_calendar`, which runs a time in a
spring-forward gap at the gap's end and a repeated one at its first
occurrence; a changed time moves a run not yet due (`records::RETIME`).
A schedule over records keeps `next_run_at` as the moment its runs are
covered to: each tick reads the records as the system, takes the lease
for the window up to now when any record's time falls in it, and runs
each such record's action side by side, each recorded on its own
(`schedules::records`). The tick runs every 15 minutes for `at:`, or as
its minutes need, and every minute over records
(`Calendar::tick_ms`). `later.run(after:, key:, run:)` lowers to
`Callee::Later`; the plan gives each action it runs a subscriber keyed
`later <domain>.<action>` and a `LaterPlan` of its parameters' JSON
numbers. The asking action keeps each run and cancel on its boundary
until it commits, then, in the store its events are kept in, withdraws
the pending delivery under the key (`later::WITHDRAW`), writes an outbox
row of the arguments and a pending delivery both due at the commit plus
`after:`, and keeps the delivery under its key in `jadpo_later`. The
tick's sweep finds it due as it finds a retry, natively on the server's
timer and on Workers on the minute's cron, which a later run keeps at a
minute since it is a subscriber.

**Batch runs** (area 12's "How a run is kept"). The
checker reads `batches.each(from:, each:, finished:, key:)`
(`types::body::batches`) into a `Callee::Batch` call whose `from:` is
its query's call and whose `each:` and `finished:` are inline functions
calling an action; the facts give the action a `Fact::Batch` in place of
those calls, which are the run's, so the one-store rule counts the
query's store and the actions' writes and policy reaches nothing for the
caller. `jadpo-plan` decodes each such site into
`jadpo_std::batch::BatchPlan` (`Plan::batches`): the query's read plan,
the store, the batch's isolation, the JSON-table number of each value
the run saves and where each argument of `each:`'s and `finished:`'s
action comes from (`BatchArg::Item(path)` or `Captured`), and the sites
the executor works out to start it (`Decoded::Batch`). The runtime's
`batches` module keeps runs in the query's store (`jadpo_batch_runs`,
`_problems`, `_cancels`, placed by `data::schema` beside a store some
batch walks): `start` writes the run's row in the action's transaction
and leaves `Deferred::Batch` for after the response; `run` claims the
run with a lease and walks it a page at a time on `runner::Batch`, each
page's items through `runner::items` (an item undone alone on a failure
or a fault, `boundary::Undo`), then `finished:`, while its invocation's
budget lasts; once that is spent it gives its lease back and is handed
on to a fresh invocation (`run_within`, `Ran::HandedOn`);
`resume` picks up runs whose lease lapsed, for the minute tick; `status` and `cancel` read the
row and keep a cancel. The runner reads the batches from the executor's
plan (`Plan::batches`), so compiled code runs the same runner. In an
application with a tenant the plan's `BatchTenant` names which saved
values hold the tenant's id, and each page runs as the system limited to
the one tenant they name, or to none (`outbox::named_tenant`, shared
with a subscriber's delivery). `start` keeps that tenant on
the run's row, and a `key:` is unique per call, tenant and key. The checker proves each value naming the tenant came from a record
of it the action reached (`policy::flow::tenants`, as an event's tenant
field is), so a caller never aims a run or a delivery at a tenant they
don't belong to.

**Single-threaded by design.** Runtime futures need not be `Send`. A
Workers isolate is single-threaded anyway; natively, `jadpo-host-native`
runs one current-thread tokio runtime per core, each with its own
handler, program and connection pools, behind one acceptor that awaits
the listener and hands connections to the workers in turn (§2.5,
"Native accept and one rate-limit count"). A connection and
every request on it stay on one worker, so the runtime's values never
cross threads. The one thing the workers share is the rate-limit table,
plain counters behind a lock per shard held only to bump one count, so a
caller or an address is counted once whichever workers it reaches. Work
that never waits gives its thread back as it checks the deadline, so one
request can't hold the others a worker serves. One code path serves both
targets, with `Rc` instead of `Arc` and no other lock on the request
path. *Rejected:*
multi-threaded tokio with `Send` bounds switched off on wasm32, which
doubles the async signatures and lets bugs hide on one target.

**Passwords off the worker's thread** (chunk 9.2). Argon2id holds a core
for its whole cost, so `crypto.hash_password` and `crypto.verify_password`
don't run on the worker that asks. `effects::aside` draws a new hash's salt
from the invocation, copies the password into work that wipes its copy when
dropped (`crypto::PasswordWork`), and awaits `Host::aside`. The native host
runs the work on tokio's blocking pool, at most one a core at once for the
whole process, which bounds its memory at 19 MiB a core for the release's
hashes; the rest wait in order without a thread. A request that runs out of
time while its password waits gives its place up, and one already running
finishes and keeps its place until then. `effects::aside` first closes what
the action has only read (`Ctx::close_snapshot`, as before an outside call;
chunk 9.2b), so a sign-in waiting its turn holds no database connection. A
transaction that has written stays open, as does a batch's page, which its
run opened to write. Every other host runs
the work where it is: a Worker's isolate has one thread. So does an inline
function, a policy or anything else that can't wait, natively too.

| Component | Does | On Workers |
|---|---|---|
| HTTP | Router from the route table, input decoding, body limit, deadline, health, idempotency keys, failure envelope, `request_id` | fetch event |
| Identity | Sessions, CSRF, API tokens, service keys, OIDC sign-in, revocation delay | same |
| Policy | Principal, tenancy and memberships; predicates arrive compiled in the plan's SQL and the runtime binds the caller | same |
| Transactions | Read committed or repeatable read by what the action does, a snapshot closed before each outside call or password and row versions checked after it, a batch's item that calls a batch of its own, rerun within the budget | same |
| Idempotency | A key claimed in one statement before the action; its response stored in the action's transaction, or in one statement for a failure | same |
| Outbox | Delivery, retries, dead letters and a circuit breaker, run by the runner after the response, natively as a task on the worker's thread | `waitUntil` after the response, what one invocation leaves handed on to a fresh one, swept by the minute tick |
| Scheduler | Due times in the schedule's state row from its first tick, leases, run records; native timer, and tick adapters | Cloudflare cron |
| Rate limits, caches | Rate limits through `Host::rate_limit`: the Redis store `rate_limits:` names, through `ratelimit::counted_by_store`, otherwise, or while it can't count, one bounded table in memory for all of a server's workers; a route's display read through `caches::read`, the cache `Host::cache` gives, cleared after each commit | Redis or Cloudflare's rate-limiting binding required (area 16, "Rate limits"); the isolate's memory only while it can't be reached; caches in Redis only |
| Telemetry | Spans per declaration, metrics, threshold sampling, OTLP as JSON | export in `waitUntil` |
| Email | Templates, translations, the `email` capability | SMTP on 587 or a package |
| AI | `ai.generate`: the prompt rendered, the schema, decoding and repair; the built-in `Driver.openai_compatible` and the `ai` fake; `ai.embed` and `ai.embed_all`, the fake's embeddings and prompts' recordings; `ai.stream` read piece by piece and sent as server-sent events | same, through Workers' `fetch` |
| Receiving | Queues fetched on the tick through a package, each message kept once as its event | Cloudflare Queues' consumer, the Worker's `queue`, hands each batch to `receiving::consume`, which answers each message |
| Flags, privacy | Evaluation; export and erasure flows | same |
| Development | Request timeline, local inbox and disk, published-event log | none |

**Capability drivers.** `Database` (begin, query, execute, commit,
rollback, and one statement on its own) and `Passkeys` are traits of
their own, and so is `caches::Cache` (look, keep, forget, clear); every outside capability's driver,
`files`', `email`'s, `publishing`'s and a package's alike, is one trait,
`capability::Capability`, named by its connection, so the capability
seam logs, records, guards and fakes them all one way (below). Rate
limits and the wall clock, and deferring work, its budget, handing it on
and shutting down, are `Host` methods. A schedule's tick is no trait:
every host calls `schedules::tick`, natively from a timer and on Workers
from the cron trigger, and the `trigger:` adapter lets another source
call it. Drivers classify their own errors into the runtime's fixed set
(conflict with the constraint name, serialisation failure, unavailable,
fault), so executors and targets agree; classification left to each
adapter drifts between them.
Package-backed capabilities use one generic driver, the package driver
(below), over the `Fetch` the host gives, as the PostgreSQL
driver runs over its `Transport`; packages never generate driver code. Drivers
list their targets for `jadpo check` (area 11), and test fakes implement
the same traits.

**Feature flags** (area 16, "Feature flags"). `jadpo_check::flags`
reads `flags { }` once per project into each flag's type, values,
`default:`, owner and date, and `application { flags: { store: } }` into
the store `jadpo_flags` goes in, the only database when none is named;
`flag_type` gives a body or a route the type of one flag, so a read
depends on that flag alone. A read lowers to `Expr::Flag`, a `Uses` edge
to the flag's node, and a route's `run:` argument to `ArgRoot::Flag`; the
plan numbers the flags in name order (`jadpo_std::flags::FlagsPlan`),
each enum flag with the type its values carry, and a test's `flags:` as
`TestSetup::flags`. Both executors read a flag through `Ctx::flag`, as
the HTTP component reads a route's argument: a test's value, else the
state the operation's first read fixed, worked out for the signed-in
user and kept for the rest of the operation. `Started` holds the state
(`jadpo_runtime::flags::Held`), which `Serving` reads again with
`flags::refresh` as a request or a tick begins, at most every
`REFRESH_MS`, marking the read before it waits and keeping the old state
when it fails. `flag.expired` is judged at `Project::judged_on`, which
`jadpo check` sets to today and `jadpo build` to the commit's date, or
`SOURCE_DATE_EPOCH`'s; nothing else sets it, so no run judges a date.
`flags::untested` walks each test's reach, as `config::test_values`
does, through the callables it calls and the routes its `request`s go
through (their `run:` arguments, found by `routes::flag_arguments`, and
the action each runs, by the graph's `Runs` edge), and reports each read
outside tests whose reaching tests leave a value out. `jadpo flags`
(`jadpo-cli/src/flags.rs`) reads and writes `jadpo_flags` through
`jadpo_runtime::flags::{stored, change}`: values by name, each change
one statement that writes the row (an `INSERT … ON CONFLICT DO NOTHING`,
or an `UPDATE` or `DELETE` held to the `set_at` it read) and its
`jadpo_flag_changes` row, `session_user` read by the statement.
`jadpo_check::flag_remove` rewrites the source as `setting_move` does,
one read at a time with the file parsed again after each, the tests it
deletes chosen from `flags::tests_reaching` and the branches their other
flags take; then imports, formatting and `check`, undone on any error.
`GET <prefix>/flags` is `Generating::Flags` beside the API's OpenAPI
document (record, graph node, OpenAPI operation and `routes` listing from
`served::flags_served`), planned as `Run::Flags` of the `client: true`
flags' numbers and answered by the HTTP component through `Ctx::flag`.
A person's erasure reaches the two tables where the latest migration holds
them (`writes::stores_holding_flags`), whether or not a flag is still
declared: `jadpo_sql::statement::erase`'s `flags_state` and `flags_log`
parts in each statement of that store, keyed by the people its walk found,
and otherwise `PersonPlan::flags`, a statement of those two parts alone,
which `erasure in <store>` runs when the flags are the only thing of theirs
in that store and the replay always runs (`flags_naming` is its `present`,
so a person whose record is gone is still found). `jadpo_check::flags::store`
is `None` with no flag declared, so the schema stops asking for the tables,
which `next_snapshot` keeps as any system table; `migrate new --drop
jadpo_flags` (`jadpo_graph::migration::without_flag_tables`) drops both.
A flag decided by tenant (chunk B17) carries `by_tenant` from
`by: FlagKey.tenant` to `FlagPlan`; `flags.<name>(<id>)` is typed in
`dotted_call` (`Reach::Flag`, the argument checked against the tenant's
`id` type, `flag.tenant_read` otherwise) and lowers to `Expr::Flag` with
its `tenant` site, which each executor works out first and passes to
`Ctx::flag_for` (`rt::flag_for` compiled), keyed per tenant for the
operation; `State::choose` takes the tenant's `id` in place of the
user's, against `jadpo_flags.tenants`. `Run::Flags` carries a
`TenantMember` statement, planned by `policy::tenant_member` as an
`EXISTS` of the caller's membership in each membership held in the
tenant, its tenant argument 0, which `GET /flags?tenant=` runs before it
answers a tenant's flags.

**Monitoring thresholds** (area 16, "What Jadpo generates from
thresholds"). `jadpo_check::thresholds` reads each domain's `thresholds {
}` twice: `written` as text alone, which the before side's monitoring
files from git are read with too, and `thresholds` against the project,
resolving each subject to its node's key. The acceptances compare the
two readings by threshold name (`loosened`), and `app.jadpo`'s disk
floors (`floors_lowered`), into `ThresholdChange` needs. The graph gets a
`threshold` node for each threshold and floor; the plan carries the
per-request limits as `RuntimePlan::thresholds`
(`jadpo_std::thresholds::ThresholdPlan`, keyed by what each watches, with
`limits_exceeded` for the telemetry that will judge requests by them); and `jadpo
check` and `jadpo dev` write `rules`' Prometheus and OpenSLO files to
`build/monitoring/`, removing one that has nothing left to say.

**The capability seam** (area 16). Every call that leaves the
process goes through one exchange, `jadpo_runtime::outside::exchange`
("One outside-call path" below), which
`effects::call(ctx, call)`, what both executors call for a store's file,
an email or a capability's delivery, reaches as every other call kind
does: a `capability::Call` (its connection, operation,
input, and `Repeat`: `Safe`, `Keyed` or `Unkeyed`) is refused with
`FaultKind::CallInTransaction` while a transaction that has written is
open (`Ctx::transaction_open`), having first closed one that has only
read ("Snapshots before calls" below); in a replayed run it
is answered from the recording
(`capability::Recording`, the random bytes and each call's answer, which
`Ctx::record_run`, `recorded_run` and `replay_run` keep and give back),
a call the recording doesn't have next refused; otherwise it is sent
through the driver `Host::capability(connection)` gives, `misconfigured`
when there is none. The invocation's `Capabilities` log each call as it
goes out and when it is answered (`capability::Logged`: connection,
operation, `Repeat`, `Source`, when, how long on the monotonic clock,
`Ended`), never its input or answer; `Ctx::take_calls` takes it, and
`serve_request` leaves a request's on `Response::calls`, which `jadpo
dev` lists under the request's line (full values in development are the
host's call log, below). A
driver's `Answer` decides what the call gives: its value, its
operation's own failure for the site to map (`effects::Unanswered::
Failed`), or the runtime's `unavailable`, `misconfigured` or, for an
unkeyed call that may have acted, `outcome_unknown` (`boundary::
outcome_unknown`). A subscriber's plan names its `Target`: an action,
or a capability's operation handed the event whole
(`Target::Capability`), or an email (`Target::Email`),
rendered whole by `email::message` (its templates' callables run by the
executor) and sent unkeyed, and `runner::attempt_delivery` runs each
within the same budget.
`Logged::may_have_acted` (an unkeyed call answered or still out) turns
what would be a retry into `After::Park`: the delivery record becomes
`outcome_unknown`, never claimed again. An unkeyed capability send marks
its record `sending` first (`outbox::MARK_SENDING`), so one whose worker
was lost is parked by the sweep (`outbox::PARK_LOST`) rather than sent
again; a subscriber's action lost mid-call is settled by its record of
steps ("The record of several changing calls" below). Fakes are host wrappers: `capability::Faked` gives a
`capability::Fake` (scripted answers per operation, a `Hang`, and what
it was sent) in some connections' place, everything else the wrapped
host's, through `Host` for `&H`. The runtime's Rust tests share one host,
`jadpo_test::host::Harness` (one store for every name, a clock the test
moves, randomness from a counter, timers that pass when told, a budget,
and the work it is given kept); the live tests of
`capability_deliveries.rs` prove the seam with a test capability, the
`mail` connection's fake.

**One outside-call path** (area 12). Every
call kind (a provider's operation, `ai.generate`, `ai.embed`,
`ai.stream`, a store's file, an email, a capability's delivery) is
decided and sent by `jadpo_runtime::outside`, and each kind's module
only builds its request and decodes its answer. `outside::comes_from`
says, before anything is sent, where the answer comes from
(`outside::Comes`): the action's record of its steps (`steps::step`
with the call's `steps::Proposed`; `Comes::Recorded`, logged as the step
it is), an `ai` call's answer kept by an earlier run for area 6's rerun
(`Rerun::Answer`, by `Ctx::next_step` and the request's digest;
`Comes::Reused`), an `ai.stream`'s open stream (`Rerun::Stream`;
`Comes::Opened`), or a send at its `outside::Place` (its step of the
record, its place for a rerun); `outside::given_back` logs a call answered
without going out, from any of them or a replayed run's tape, and
`outside::keep` keeps an `ai` call's answer where it is given back
from. `outside::send` is the one retrying send: each send through
`outside::exchange`, and again while that is safe (one that never left or
that the provider said did nothing; one that may have acted only when it
isn't `Unkeyed`) and its `outside::Retry` allows: a provider's `retry:`
(`Retry::of`), an `ai` call's `jadpo_std::ai::SENDS` within its
`timeout:`, each send given what is left of it as its timeout and none
made once none is (`Retry::timed`), or once (`Retry::ONCE`, a store's
file, an email, a capability's delivery). Its waits are
`provider::retry_wait`'s, never past what is left of the window nor of
the invocation's time, `Ctx::deadline_at` (the route's deadline, or
background work's budget less what it keeps back, as
`Ctx::set_deadline` set it): a wait that wouldn't end within both ends
the sending and the last answer stands. An `ai` call's send again first
takes what it sends from its limits (`Sending::resend`), and
each of its sends goes to the development call log as it is answered
(`Sending::log`). `outside::exchange` is one send, its answer asked for
whole or as it comes (`outside::Form`, `Capability::call` or
`Capability::stream`): the snapshot closed and an open transaction
refused, a replayed run's tape read, the driver found, then one of the
connection's `max_concurrent:` slots taken (`Host::slots`), the step
written (`steps::sending`), the driver asked, the call logged, the slot
given back once answered (a stream's once its answer starts to come), and
`jadpo test`'s crash after a step's send. The cap is the provider plan's
`ConnectionPlan::max_concurrent`, for a provider operation's call and, where
a package fills `ai`, for the `ai` calls through its connection
(`ai::max_concurrent_of`).

**The start-up state and the runtime's plan.** What a program started with is one runtime
value, `jadpo_runtime::Started`, made on each thread by
`Started::new(plan, values, target)` from the plan, the checked settings
(`config::load`'s `ConfigValues`, or none) and the target it runs on:
each setting's value decoded (never a secret's), the key settings' keys
(`effects::Keys`), each connection's credential and each webhook's secret
(`provider::Credentials`), what signing in reads
(`http::signed::AuthSettings`), how a client's address is chosen on that
target (`http::address::ClientAddress`; the interpreter runs on
`Target::Native`, and the Workers host makes its own with
`Program::with_config_on(values, Target::Workers)`) and how
long each purge waits. The context reaches it (`Ctx::started`): the
runtime gives it to every context it makes for a program
(`Ctx::of(executor, host, env)`: a request's, a delivery's, a tick's, a
batch's), and every context an executor runs in is made from
it that way, a test's harness's and the record tools' too, so nothing
gives a context its start-up state later. So
a setting is read one way wherever it is read: `Ctx::setting`, a test's
own value (its `config:`, `Ctx::set_settings`) or else the one the
program started with, for `config.<name>`, a call's address and model,
an email's sender and a mail package's mapping, a queue's mapping and a
magic link's origin, since area 13 says the code a test calls reads a
test's `config:` too. The plan the runtime reads
is one borrowed view (`jadpo_runtime::Plan`, borrowed
from the one owned `RuntimePlan`, §2.5: the JSON table with the
program's validators and shapes, the failures, settings, routes,
subscribers and event numbers, batches, schedules, purges, file stores,
providers, `ai:`, prompts and prompt recordings), from which the runtime
builds what each of its parts runs with (`Plan::events`, `batches`,
`providers`, `webhooks`, `receiving`, `polls`, `ai`, `purge` and
the HTTP component's `app`, given the `Started` their
credentials and periods come from).
The `Executor` is left with its places, its plan, what it started with
and running a callable (`places`, `plan`, `started`, `run`, `function`
and `row`); the plan's parts, the JSON codecs and the credentials are
the runtime's. The runtime
finds a callable by its key through the plan (`Plan::callable`: a
webhook reply's action, a package's own `decode:` or `encode:`, a test),
reads a test's `config:` and `clock:` from the plan's dev and test
section (`Plan::test_settings`, `Plan::test_clock`), and checks a
recording of the app's own integrations itself (`recorded::run`), the
package's functions reached through the executor: `Executor::function`
runs one by its number, and `provider::Functions`, what a call's site
runs them through, is implemented for every executor by finding the
function's key in its plan. Each
call kind's site is one entry point taking the context, the site and the
input: `provider::call(ctx, provider::Calling { plan, site }, input)`
(its site naming its operation by number, "Provider call sites by
number" below), and `ai::generate`, `stream::stream` and
`embed::embed(ctx, ai::Calling { plan, site }, input)`, each finding the
plan's connection or `ai:`, the settings it reads (its `settings_read`,
their values through `Ctx::setting`) and the credentials before it builds
its request, so an executor only maps what comes back to its own stop.
The runtime's own calls (an email through a mail package, a queue's
receive and acknowledgement, a poll) go through the same entry point.
That view's plan is one owned value with a canonical byte encoding, which
compiled code holds as a constant (§2.5); each connection's driver is
built from it and `Started` ("One connections table and the driver
factory" below).

**The `testing` feature.** What only `jadpo test` and `jadpo dev` run is behind a cargo
feature, `testing`, on `jadpo-std`, `jadpo-runtime` and
`jadpo-host-native`: the fakes (`fakes`, `capability::Faked`, the `ai`
fake, a fake's `Answer::Generated` and `Answer::Recorded`), the recordings
(`recorded`, `prompt_recordings`), the crash points (`crashes`), the
outcome-and-effect record (`record`, `Host::record`), the delivery
between a test's steps (`test_steps`), and the plan's dev and test
section, `jadpo_std::testing::TestingPlan` (each test's identity key,
what its `config:` and `clock:` give it, each provider operation's
recording by its number, the recordings of the app's own integrations
and of prompts' answers). The section is `RuntimePlan::testing`, written
after the rest of the plan's bytes and only when it holds something
(`RuntimePlan::encode`); `RuntimePlan::encode_deployable` leaves it out,
and a build without the feature refuses bytes that hold one
(`Unreadable::Testing`). The tools (`jadpo-plan`, `jadpo-interp`,
`jadpo-test`, `jadpo-cli`) turn it on, each runtime crate's own tests
through a dev-dependency on itself, and no shared or runtime crate turns
it on by default or for another (`no_runtime_crate_turns_on_testing`).
`jadpo-host-workers` has one too, its test Worker's
handler (§2.6, "Route tests on workerd"), which only `jadpo-test` turns
on.
The gate builds the native host's deployable example
(`crates/jadpo-host-native/examples/deployable.rs`: a plan read from its
bytes, its drivers built by the factory, served through `Serving` on
`NativeHost`) on its own, so without the feature, and reads its symbols
for any of the above (`tools/checks/deployable.py`); its wasm32 build of the
runtime crates is without it too. The binary `jadpo build` writes is
read the same way, in the live test that runs it. What the feature buys
is that a deployable reaches no fake, crash point or test section at
all; it is a small part of a native binary, most of which is the
standard library's locale and time-zone data, and a larger part of a
Workers module ("A Workers deployable" below), which is built without
it the same way.

**One connections table and the driver factory** (area 11, "Connecting in `app.jadpo`" and
"Targets"). The plan lists every connection `connections:` declares
once, in name order, `RuntimePlan::connections`
(`jadpo_std::connections::Connection`: its name, its driver with the
settings that driver is built from, by number, and the targets it runs
on); the provider plan, the email plan's SMTP servers, `ai:`'s model
connection, the stores of files and the Cloudflare queues name
connections from it. A connection's number is its
place there: an `OperationPlan` names its connection by it, and
`provider::Credentials` keeps each credential by it. `ConnectionDriver`
is `Postgres { url }`, `Redis { url }`, `Disk { path }`, `Smtp` (its
server, port and sign-in settings), `OpenAiCompatible { url }`,
`CloudflareQueues` (its queue and dead-letter queue) or `Package` (how
each call through it is made). Each driver's targets are recorded
(`ConnectionDriver::targets`: the disk and a service Jadpo runs, `runs:`,
natively only; Cloudflare's queues on Workers only; every network driver
and an HTTP package everywhere); `jadpo check` refuses a declared
deployable's mismatch ("Declared deployables" below). The parts of the plan that use a
connection keep only what is their own and name it: `ai:` how it fills
`ai` (an `AiPlan`, whose built-in driver's `url:` its requests are
built from, so it is kept there too), `receiving:` how a queue's messages
become events (the Wrangler consumer is written from its
`QueuePlan`), `email:` which connection sends. The target (native or
Workers) is `jadpo_std::connections::Target`.
`Started` holds, beside the credentials, the text each connection's
driver is built from (`Started::driver_setting`: a database's address,
an SMTP server's name and sign-in, secrets included, never printed).
`jadpo_drivers::factory` builds every connection's driver from the table
and `Started` (`Drivers::build`) over what the host supplies
(`factory::Supplies`: the target, the `Transport`, HTTP as a
`package::Fetch`, a `factory::Disk`): PostgreSQL over the transport, one
package driver over HTTP shared by every package and
`Driver.openai_compatible` connection, the SMTP driver for its server
over the transport, the Redis driver for its address over the transport
(chunk Q8), the disk's store, and nothing for a Cloudflare
queue, whose batches come to the Workers consumer. A connection it can't
build (a target its driver doesn't run on, a part the host doesn't
supply, a setting with no value, a driver this build lacks) is kept as
`factory::Unbuilt` with why, for the deployable to report as it starts
(in its `runtime.started` event); its driver is then
none, which the runtime answers `misconfigured`. Natively `jadpo_host_native::supplies()` gives tokio's
sockets with rustls and `NativeFetch` (no disk: a deployable's disk at
`path:` is not built yet), and `NativeHost::with_drivers` takes what it
builds; `with_store` and `with_files` are for a store or a disk given in the factory's place
(`jadpo dev`'s own databases and `.jadpo/files/`, a test's). `jadpo dev`
builds each worker's drivers from the program it starts with and puts
its fakes in front with `capability::Faked::choosing`, which picks a
fake as each connection is asked for from the program running now (the
inbox for `email:`'s connection, `DevProviders` for a package's), since
saving the project changes them; `AppHandler` serves any
`http::Served` host, the native host or it faked. The model's built-in
driver is the factory's, so a model connection added while `jadpo dev`
runs is reached from its next start. `jadpo package record`, `jadpo ai
record` and `jadpo package conform` build their one connection's driver
the same way (`Drivers::keeping`); against its local fake the suite's is
built over a fetch that sends every request there (`conform_fake::ToFake`),
so a package with fixed `hosts:` runs as one given `host:` does. `jadpo
package check` and `verify` run each suite as that command runs it, in the
scratch app the package is compiled in (`package_conform::release_runs`),
and the verifier's service writes the release's digest into each run it
hands back. `jadpo test` builds none: a test
reaches no real driver, so its host gives each connection's stand-in by
kind from the table (the in-memory files, the mail fake, a package's and
`ai`'s fakes through `Faked`). *Rejected:* a closure per
driver kind on the host, which multiplies; building drivers
inside the runtime, which would tie it to the transports the hosts own.

**A native deployable** (area 14, "A native deployable").
`jadpo build` checks the project as `jadpo check` does and, with no
errors, builds the plan (`jadpo_plan::Plan::with_build` giving the
runtime plan area 18's build id in place of the graph's digest) and
writes a cargo workspace into `build/rust/`
(`jadpo_codegen::deployable::workspace`): the program's crate as
`generate` writes it (`jadpo-program`), a binary package
(`jadpo-deployable`) whose binary is named after the deployable and
depends on it and on `jadpo-host-native` without the `testing` feature
(with its `matter` feature only when the plan keeps the Matter
connection, so no other deployable compiles rs-matter),
the toolchain file and the runtime crates' `Cargo.lock` this Jadpo
pins. Its `main` is one call, `jadpo_host_native::deployable::run`,
given the program, the build stamp and each store's migrations (their
names and digests) as constants. `jadpo_codegen::deployable::build` adds
the two packages to the lock (`cargo update --workspace`) and builds in
release, `--locked` and offline (the crates fetched first when the
cargo cache lacks them; §2.8, "What a released `jadpo` builds with"), with `--remap-path-prefix` for the
workspace, the runtime crates and cargo's home, and `SOURCE_DATE_EPOCH`
fixed; the binary is copied to `build/target/<deployable>/` beside the
APIs' documents and failure files. The runtime's half is
`jadpo_host_native::deployable`: `config::load` over the process's
environment (`Mode::Environment`, with the program's compiled
validators, `compiled::Program::validators`), every problem logged as
`runtime.startup_failed` before anything listens; the factory's drivers
built once on the main thread to compare each store with its migrations
(`migrate::standing`), a pending, unknown, changed or out-of-order
migration stopping the start and an unreachable database waited for;
then `http::serve` with a worker per core (each with 64 MiB of stack,
`jadpo_runtime::STACK_BYTES`), each making the program on
its thread with the settings read (`Program::with_config`) and its own
drivers, served through `AppHandler`, so the tick runs on the first
worker's timer as `jadpo dev`'s does; `stop_signals` turns SIGTERM into
`Server::stop`'s drain. Its events are JSON lines on standard output,
each carrying the stamp; a fault behind a 500 is logged through an
`Observer` with its `.jadpo` frames (`Fault::stack`). Proved live
(`crates/jadpo-cli/tests/deployable.rs`): teaching example 23 built,
its binary holding none of the `testing` symbols, refusing to start
without `DATABASE_URL` and with its last migration not applied, then
booking a repair, answering its readiness check, answering a request
whose body arrived after SIGTERM, and ending with code 0. The build is
kept under `target/jadpo-compiled/deployable/`; the gate runs it in the
`compiled` group. *Rejected:* the runtime's own entry point reading `PORT` and the
stores generated into the program's crate, which would put a
deployment's concerns in every compiled program the differential run
builds; and checking migrations once the port is open, which serves
requests against a schema nobody confirmed.

**Declared deployables** (area 14, "Declared deployables").
`jadpo_check::deployables` reads `application { deployables: { } }`
(each deployable's `serves:`, `runs:` and `target:`, or `app` alone,
serving every API and running everything, with no target, when none is
declared) and follows what each reaches (`reaches`): from the `runs`
edges of the graph's routes in the APIs it serves, the webhooks' replies,
and, as it runs them, the schedules' and subscribers' actions and the
callables that start batch runs, through each typed body's calls, to the
connections they use (a store of files, a provider's operation, a
package's action, `ai:`'s model) and those its polls, webhooks, queues
and email go through. A deployable that declares a target is refused
each one `ConnectionDriver::targets` and the SMTP port rule it can't run
(`deployable.target_unsupported`). The plan a deployable runs holds
only what it reaches (below), and `RuntimePlan::runs` says whether
it runs `Trigger.schedules` and `Trigger.subscribers`. The runtime holds to it
where work joins a runner (`runner::split` drops a delivery or a batch
run the program doesn't run, which waits, committed, for a deployable
that runs it) and on the tick (the schedules, polls and batch runs, or
the outbox's sweep, its breakers' alerts and the queues); every tick
deletes what has expired. `jadpo build` builds each deployable's
workspace in `build/rust/<deployable>/`, its program the package
`jadpo-program-<deployable>` (cargo names a path package's unit by its
name and its path in its workspace, so several workspaces' `program`
would share one), all into the target §2.5's "Keeping rustc time down"
shares with every project for the host and locale set, so
the runtime crates compile once; it places each binary as a
new file, since macOS kills a binary copied over one it has run.
`jadpo check` writes each deployable's target and build id in the
manifest (§2.8). Proved live
(`crates/jadpo-cli/tests/deployable.rs`): teaching example 23 declared as
a kiosk serving `main` and running the subscribers and an office serving
a `staff` API and running a schedule each second, both built by `jadpo
build`; the kiosk books a repair and answers 404 for the staff's route,
and runs no schedule while it ticks; the office lists the repair's notes,
answers 404 for a booking, and runs its schedule. *Rejected:* filtering
the routes in the trie with the whole table kept, which leaves a route
nobody serves in the binary.

**A deployable compiled from what it reaches** (area 14,
"Declared deployables"; area 18, "A build id is a digest").
`Plan::for_deployable` plans the project from what the deployable
reaches (`jadpo_plan::Keep`): the callables
`jadpo_check::deployables::reached` follows, including those the
runtime runs by key or number rather than because a body
calls them (the action `on_first_sign_in:` names wherever an API is
served; where subscribers run, the action `magic_link: { send: }` names
and every email template; and every provider package's `decode:` and
`encode:`, kept whole); the queries they reach and the entities whose
`get` they call; the routes of the APIs it serves, those APIs alone and
numbered among themselves, the runtime's own routes only in the API that
holds them; the schedules, purges and polls only where it runs
schedules; the queues and the emails' templates, sender and mail package
only where it runs subscribers, every subscriber still listed, without
its action (`Target::Elsewhere`), since an action that
emits writes a delivery for each subscriber that hears it; the webhooks
where it serves `webhooks`; the connections it reaches and every
database and Redis connection, which every tick sweeps; `ai:` where it
reaches the model; the prompts its callables ask for; the event types
they emit and those of the subscribers it runs; the steps' key where it
keeps an action with several changing calls; and the settings what it
keeps reads. Each table is built from what is kept, so its numbers
depend on nothing else. The settings are found by planning twice: once
with every setting, noting each one a kept part asks for, with those the
runtime reads by name (signing in's keys and origin, a `client_address:`
setting; `RuntimePlan::setting_names`), then with only those. What a
kept part names that isn't kept, a callable, a query, a setting, an
operation's connection or a prompt, or by key a package's function or a
webhook's reply action, is noted and the plan refused
(`jadpo_plan::Unkept`), which `jadpo build` reports as
`toolchain.build_failed`: a gap between what the checker follows and
what the plan holds is Jadpo's own mistake, never a program that faults
where it reaches the gap. Kept whole: the app's translations, since any
enum value formatted may read its wording, its identity, its locales and
its stores; its identity without a method's signing key
where no API it serves takes the method, and without the browser
session's origin where none takes browser sessions, so a deployable that
serves no such API reads neither setting (the magic-link email still
asks for the origin where subscribers run). A Worker links SMTP's driver when its plan holds an SMTP
connection, which it does only where it reaches one. The build id
(`jadpo_cli::stamp::program`) digests the program as compiled: the Rust
its callables become, as the text of its tokens
(`jadpo_codegen::unprinted`, the files `generate` writes but unprinted,
since printing is a function of the tokens), its plan's deployable
bytes, its name and each store's migrations, with the compiler, the
target and `jadpo.lock`; `jadpo check` works it out for each
deployable, none for a project with errors, which builds nothing, and
`jadpo build` from the plan it compiles. So a change it doesn't reach
leaves it alone, and one that moves what it reaches to other lines
doesn't, since its frames name them; the application's name, its
folder's unless `app.jadpo` gives one, is part of the program (its
OpenAPI title), so a build is explained from a folder of the same name.
Proved by `crates/jadpo-plan/tests/deployable.rs` (a café's kiosk and
office each holding only its own callables, routes, schedules, settings
and connections, the office listing the kiosk's subscriber without its
action; and every project of the corpus, each deployable naming nothing
it doesn't hold and an app that declares none running everything the
whole plan runs), `crates/jadpo-cli/tests/manifest.rs` (an office's
action, route and setting and a test leaving a kiosk's id alone, its own
action changing it) and live (`deployable.rs`: the kiosk's binary holds
no sweeping, the office's no booking). A program is a small part of a
deployable beside the runtime and its locale data, so the gain is in
what a deployable can reach and what its id depends on, not its size.
*Rejected:* keeping the whole plan
and leaving out only the code of the callables a deployable doesn't
reach, whose sites, settings and tables would still be in every
deployable and in its id; digesting the graph's nodes it reaches, which
hold nothing of what `app.jadpo` says of connections and settings; and
digesting the printed Rust, which costs every `jadpo check` the printing,
several times what the tokens cost.

**A Workers deployable** (area 14, "A Workers deployable").
`jadpo build` builds a deployable with `target: Target.wasm` the way it
builds a native one, into the shared target for wasm, with the same lock,
toolchain, remapped paths and `SOURCE_DATE_EPOCH`: its workspace
(`jadpo_codegen::deployable::workspace` with `Host::Workers`) holds the
program's crate and a `cdylib`, `jadpo-worker-<deployable>`, which
exports the Worker's `fetch` with `#[wasm_bindgen(wasm_bindgen =
jadpo_host_workers::wasm_bindgen)]`, so it depends on the Workers host
alone, and hands it the same `jadpo_runtime::deployable::Deployable` the
native host's `main` is given (the program, the stamp and each store's
migrations, in the runtime for both).
The Workers host's features are the drivers the deployable reaches
(`Drivers`): `postgres` when the project keeps a database, since every
deployable's tick reaches each store, and `smtp` when `reaches`
finds an SMTP connection; the package driver always. It is built
`--target wasm32-unknown-unknown --lib` in release, linked with 8 MiB of
its own stack by a build script (`jadpo_std::compiled::WASM_STACK_BYTES`),
and
`jadpo_codegen::workers::bind` runs wasm-bindgen's library
(`wasm-bindgen-cli-support` at the lock's release, as the host's tests
do) in its `web` form, refusing a module that carries JavaScript of its
own, which no Worker file would upload. `build/target/<deployable>/`,
cleared first, gets the module, its JavaScript, Jadpo's shim
(`worker.mjs`, which instantiates the module once per isolate with
`initSync` and hands `fetch` its request, `env` and `ctx`) and
`wrangler.json` (`workers::wrangler`: the Worker's name, "Before the
real deploy" below, the
shim as `main`, the compatibility date 2026-10-01, `no_bundle` with a rule
per kind, and each setting without a default as a required secret).
The screen gives the module's size raw and gzipped (miniz_oxide's deflate
at level 6 and gzip's 18 bytes). Proved
(`crates/jadpo-cli/tests/workers/kiosk.rs`, the gate's `wasm32` group):
teaching example 23 declared as a kiosk on Workers, built, its files and
Wrangler file as above, its stamp's target `wasm` in the manifest, its
module linking PostgreSQL's driver and naming none of the `testing`
symbols, then run by the pinned workerd from the files as the Wrangler
file names them ("Serving on Workers", below). *Rejected:* exports defined in the
Workers host, which can't name the program without the generated crate
registering it through an export of its own anyway; a direct dependency
on `wasm-bindgen`, at a version the generator would have to know; `wasm-opt`, which `binaryen`
would have to be downloaded for; and
`vars` for settings, which take a value the build doesn't have.

**Serving on Workers** (area 14, "A Workers deployable").
`jadpo_host_workers::deployable::fetch` is the native deployable's
handler for an isolate, returning a promise of the `Response`
(`wasm_bindgen_futures::future_to_promise`). The parts both hosts share
are in `jadpo_runtime::deployable`: the log (`Log`, one sorted JSON object a
line with the stamp, given a sink: standard output natively, the
console's `log` on Workers), the start-up problems (`setting_problem`,
`unaddressed`, `client_address_refused`, `pending`, `diverged`), each
store compared with the build's migrations (`compare`: `Current`,
`Refused` with its problem, or `Unreachable`, which the native host waits
for) and `Logged`, the observer logging `operation.failed`, and the
start itself ("One start for both hosts" below). An isolate
starts at its first request (a thread-local `OnceCell`): the program
made, `config::load` over the bindings (`HostVariables` of that
request's `WorkersHost`), `ClientAddress::read` with `Target::Workers`,
whose refusal is a problem, and `Program::with_config_on(values,
Target::Workers)`; a failure is logged once and the isolate answers each
request `http::unavailable` (503 with a request id, as the runtime
answers). Each request then has its drivers built through the factory
over `supplies()` on a `WorkersHost` of its own, when it first reaches a
connection, and, until the isolate has
found every store current, compares them first through that host's
databases, answering 503 with `runtime.startup_failed` or
`runtime.waiting` while one isn't, so a migration applied after a
deploy is picked up at the next request; the first request to find them
current logs `runtime.started`. The request is read from Workers'
`Request` (its path and query as the URL gives them, every header, the
body read through its stream up to `BODY_LIMIT` or marked too large, and
no connection address, so the client is `CF-Connecting-IP`) and served
by `Serving` on that host, sharing the isolate's `http::Worker`, its
deferred work run through `waitUntil`; the `Response` is built with each
header appended, no body for a status that has none, and a streamed
answer sent as a `ReadableStream` (below). Proved under workerd
(`crates/jadpo-cli/tests/workers/kiosk.rs`, the gate's `wasm32` group,
given the run's PostgreSQL, which CI's `wasm32` job starts as the others
do; a local run's listens on a Unix socket, which `connect()` can't
open, so the test starts one of its own on `127.0.0.1`): teaching
example 23's kiosk without `DATABASE_URL` answering 503 and logging the
variable once; against a database missing its last migration answering
503 and naming it, then, the migration applied, the same isolate booking
a repair whose subscribers find it a bench and print its ticket while the
request waits (`settle:`), the ticket read back, a thank-you's note
pinned up after its 202 in `waitUntil`, its readiness check reaching the
database, and 120 requests a minute for each `CF-Connecting-IP`, the
121st 429 while another address is answered; every line one JSON object
with the stamp, the database's address in none; checked locally against
a server asking for a SCRAM password too. *Rejected:* reading
the settings at each request, which a Worker's fixed bindings don't
need; keeping a failed migration check for the isolate's life, which
would leave a deploy made before `jadpo migrate apply` refusing until
its isolates were recycled; and one `Serving` an isolate over a host
standing for whichever request is current, which an isolate serving
requests at once would mix up.

**Release profile, names and the Wrangler file** (area 14, "What `jadpo
build` writes", "The Wrangler file" and Decisions, "A deployable's release
profile and its Worker's name"). Each deployable's workspace
`Cargo.toml` gives its release profile (`deployable::release_profile`):
`lto = "fat"` and `codegen-units = 1` for both hosts, `opt-level = 3`
natively and `opt-level = "s"` for Workers; cargo's own
`CARGO_PROFILE_RELEASE_*` variables still override it. `workers::bind`
takes `Names`: a deployable's module is bound with wasm-bindgen's
`remove_name_section` and `remove_producers_section`
(`Names::Removed`), a test Worker's keeps its names (`Names::Kept`, so
a trap names the Rust it was in), and a native binary keeps its symbols.
The Wrangler file is one ordered value, `workers::Wrangler` written by
`workers::wrangler` (a small `Json` of its own, since `serde_json`'s map
sorts its keys without its `preserve_order` feature, which the whole
workspace would share): every part is a field, so no binding can be
dropped as `rate_limited` and `queued` could drop theirs by splicing
text that didn't end as they expected. Its `name` is `worker_name(app,
deployable)`, the project's name (its folder's) and the deployable's,
each lower-cased with each run of anything but a letter or digit one
dash, at most 63 with the deployable's kept whole, as the pinned
Wrangler checks a Worker's name; `observability: { enabled: true }` is
written because Wrangler 4.149.0's upload sends `observability` only
when the file has it (its config's default is `undefined`), and Workers
Logs keeps nothing for a Worker without it. The pinned Wrangler's
`deploy --dry-run`, network refused, accepts example 23's kiosk file
given a Hyperdrive id without a warning.

**What a Worker leaves out** (chunk 9.7). A module carries only the parts
of Jadpo its app uses. `jadpo_std::parts` lists the parts that can go:
pages, each way of signing in, grants, data requests, an app's own OAuth
provider, MCP, emails, batches, receiving, files, erasure, search, caches,
Redis, telemetry, analytics, `geo` and rich text. Each is a constant, true
unless `jadpo-std` is built with the part's `without-…` feature. Only a
Worker's own `deployable/Cargo.toml` turns those on, so everything else,
tests and native deployables among it, carries every part.
`Part::named_by` says whether a plan uses a part. The generator
(`left_out`) adds what only a body or a type's name says, by looking for
the name in the plan and the program's Rust, so a chance match keeps a part
and never loses one.

A gate is `if parts::X` around one `crate::boxed(|| …)`. The future is then
behind a pointer made inside the branch, and goes with it. A plain
`.await` of the part's own future stays in the caller's state whatever the
constant says, and keeps the part. A part left out never lets a check pass:
a route wanting a passkey's confirmation answers a fault, `Html` is escaped
whole, and a queue's messages are retried. A Worker whose plan names a part
it was built without refuses to start (`part_missing`).

The todo app's module went from 9.8 MB, 3.7 MB gzipped, to 6.6 MB, 2.4 MB
gzipped, and a start takes 19% less CPU, which is why it matters:
Cloudflare's own limit has been 64 MiB uncompressed since September 2026.
*Cost:* apps that use different parts compile the runtime's crates
apart, about 40 seconds the first time for each set, and so does an app
that starts using another part. *Rejected:* features that add a part, since
a crate forgetting one would lose it; and leaving parts out of a native
binary, which no isolate has to load before it answers.

*Why this profile:* fat link-time optimisation in one codegen unit makes
the Workers module about 40% smaller and a native binary about 30%
smaller, and costs a booking no CPU. Thin link-time optimisation in 16 units gives a larger binary and
module. The cost is the rebuild, a minute natively and half a minute for
Workers where it took seconds, which `jadpo dev` never pays, since it
interprets. The gate
builds its test deployables with cargo's codegen units and no
link-time optimisation (`TEST_RELEASE_PROFILE` in tools/verify.py, set
for the `compiled` and `wasm32` steps that run `jadpo build`), so its
CI jobs keep their time; the profile itself is checked as written
(jadpo-codegen's tests) and the module's names gone (the kiosk's test).
*Rejected:* stripping a native binary's symbols, which have no upload
limit to meet and which a backtrace and a profiler read; `strip` in cargo's profile for
Workers, which would take the names from cargo's module too, which the
tests read for what a module links; and thin link-time optimisation,
above.

**Route tests on workerd.**
`jadpo_test::workerd::differential_all` runs a project's route tests, its
schedule tests (chunk Q20c) and its generated tests, a route's and a
person's (§2.5, "Generated tests"),
on its compiled program inside workerd and compares each test's record
with the interpreter's, as `jadpo_test::compiled` compares compiled code's run
natively (§2.5, "Differential test"). It writes each project as a module
of one crate with the `testing` feature, as the native harness does,
beside a test Worker's crate, `jadpo-test-worker`, a `cdylib` whose
`fetch` is `jadpo_host_workers::testing::fetch` over the crate's
`PROGRAMS` (the Workers host's `testing` feature, which turns the
runtime's on; only `jadpo-test` turns it on, and no deployable), builds
it for `wasm32-unknown-unknown` in the dev profile without debug
information (`jadpo_codegen::cargo::build_module`), offline, in a
workspace kept under `target/jadpo-compiled/workerd/`, linked with a
deployable's stack by the same build script
(`jadpo_codegen::deployable::stack_script`, writing
`jadpo_std::compiled::WASM_STACK_BYTES`), binds it with
`jadpo_codegen::workers::bind`, and serves it under the pinned workerd
with a shim of its own, its outbound network `local` alone. Every test
that runs a Worker finds workerd through one installer,
`jadpo_test::workerd_install` (the Workers host's tests include it by
its path): the pinned release, installed by `npm ci` under a lock across
processes (`tools/fixtures/workers/.install.lock`) only when it isn't there, and
tried again when npm leaves no binary, as it does without a word when it
couldn't fetch the platform's package, an optional dependency. Each request
is one run of one test, `Asked` posted as JSON: the program, the test's
key, the run's order seed for a test with a database, a copy of each
store's database by its address over TCP, a crash to make, whether
to run the batches it started and keep a record, and for a generated
test what it runs in place of a body, a route test's `Requested`s or the
person whose erasure it runs. The Worker makes the
program once per isolate with the settings a test run reads (`test:`
values, defaults, throwaway secrets from Web Crypto) on
`Target::Workers`, and runs the test through `test_run::once` on a host
of its own: each copy reached over `connect()` by the PostgreSQL driver,
its statements kept in the record; `test_run::Caught`; the passkey
ceremonies, their challenges from Web Crypto, and the test
authenticators (`SoftwareAuthenticators`), as natively; no randomness,
timer or clock, as a test's host has none.
It answers `Answered`: the record's lines, the rows its stores held when
it used one (`test_run::rows`, over the same connections), how the run
ended, whether a delivery between its steps failed for good, the fakes'
use, the steps it reached, what its keyed calls did, a generated
route test's answers, and the most of the module's stack in use as a
callable was entered (`jadpo_runtime::deepest_stack`, the low-water mark
of the address `Ctx::enter` already reads to refuse a callable with under
`WASM_STACK_RESERVE` left, reset as each run starts). The runner judges that as it judges a run of its
own (`outcome::Ending`, `fake_rule`, and `generated::judge` for a route's
generated test), crashes a test the project writes again at each step it
reached (`run::crash_runs`), each run on a fresh copy, and builds the record
(`TestRecord::of_lines`), which `differential::compare` holds to the
interpreter's. The copies are made on the run's server when it is named
by a URL, as CI's is, and otherwise on one the process starts on
`127.0.0.1` (`Server::tcp_url`; `TestDatabases::on`, its templates kept
per server), since a local run's listens on a Unix socket, which
`connect()` can't open. Proved (`crates/jadpo-cli/tests/compiled.rs`, a
step of the `wasm32` group, whose job builds for wasm32 already): area 7's
`todos` (3 route tests and 5 generated), teaching example 23's repair café
(4, through `settle:`'s subscribers, a request's work after its answer
delivered before the next line, and its fixtures, and 4 generated), a
write after an outside call (1 and 3 generated), teaching example 27's
guest house (5, a passkey registered and signed in with, lost, and
replaced after a magic link, and 7 generated), the golden todo (a route
test of the harness's own, a todo added, edited, read and listed by its
owner, and 18 generated), the golden todo with its `main` store on D1
(its schedule run and its subscribers' deliveries made between the
test's steps, on the local D1, among its tests) and a person no test
erases (the test generated for them), every test passing with the interpreter's
records, statements, events and rows among them. Nearly
all of the step's time is building and binding the module, which is kept
warm between runs.

*The test Worker's stack* (decided by Richard, who accepted Claude's
recommendation, 2026-11-28). The test Worker runs on the stack a
deployable is linked with, from the one constant, so a test runs what
production runs: on WebAssembly's default megabyte, less the reserve, a
route had 768 KiB, the guest house's first sign-in reached it, and chunk
after chunk boxed its own futures to fit. Growth is caught instead by a
headroom check in the same step: each project's deepest use across its
runs (`Compared::stack`) must stay within half of `WASM_STACK_BYTES`,
4 MiB. Measured on 2026-11-28 in the dev profile, whose frames are larger
than a release build's: the guest house's first sign-in 767 KiB, the
golden todo's adding and editing 715 KiB, every other project between
524 and 712 KiB. Half leaves today's heaviest route five times its use
before the check fails, and when it does, the other half is still there
for what a route test doesn't reach: a recursion to `MAX_DEPTH` through
the route's functions, which takes a few megabytes of large frames, and
the reserve. The boxed futures stay, since each keeps a request's frame
small in production too. *Rejected:* keeping the default stack as the
check, which tested a limit no deployable has and made every frame that
grew a test failure in a chunk that didn't cause it; a second literal
for the test Worker's stack, which could drift from the deployable's.

*Rejected:* the release profile,
which would build every runtime crate optimised for tests that run in
seconds unoptimised; one target folder with
the native harness, whose builds would then wait on each other's lock;
and a test Worker's run of its own beside `jadpo test`'s, which would be
a second copy of what a test runs under.

*A route's stack, natively.* Unoptimised, each future an async function
makes takes room of its own in that function's frame for as long as
anything below it runs, so a function with many awaits, such as a
delivery's attempt with a branch per kind of work, would have a frame of
a third of a megabyte. The route path, from `serve_request` through
`run_route` and `settle:`'s deliveries to the interpreter's body and the
store, makes each large future it awaits in a frame of its own and boxes
it (`jadpo_runtime::boxed`, and `runner::cut_short` for work raced
against a delivery's limit); `Box::pin(f(..))` in an async function
doesn't do it, as `f(..)`'s future is made in the caller's frame first.
`crates/jadpo-cli/tests/settle.rs` serves its shop, a route waiting for
two deliveries, on a thread with 1 MiB of stack, half of a test
thread's, so growth on that path fails a test; it takes about 0.41 MB of
it in the dev profile. A native deployable's HTTP workers
have `STACK_BYTES` (64 MiB) each; its `tick` runs on the process's main
thread, with the stack the system gives it (`ulimit -s`, commonly 8 MiB
on Linux and macOS).

**The cron on Workers** (area 12, "The tick"; area 14, "A
Workers deployable"). `jadpo check` refuses, for a Workers deployable
that runs `Trigger.schedules`, each schedule whose `every:` is under a
minute (`deployable.target_unsupported` at its `every:`, naming it,
beside the other target refusals in `jadpo_check::deployables::target_problems`),
since a cron can't run it. `jadpo build` writes the cron,
`triggers: { crons: [...] }`, into a Workers deployable's Wrangler file
when its tick has a store to keep or sweep (`SchedulesPlan::ticks`), as
every native deployable ticks, from the period every host ticks at,
`SchedulesPlan::tick_every_ms` (`jadpo_codegen::workers::cron`): every
minute while the plan has work that can't wait (`SchedulesPlan::unhurried`
false: deliveries or grants to revoke where the deployable runs the
subscribers, batch runs or polls where it runs the schedules), otherwise
the longest whole number of minutes dividing an hour and every `every:`,
an hour with no schedule (jadpo-dev/jadpo#768). The CLI's readers,
`jadpo schedules`, `jadpo why` and `jadpo deliveries`, time the
ticks-stopped alert and a run by hand from the same period, the plan's
of the deployable that runs the schedules; the
generated crate exports `scheduled` beside `fetch` and the shim hands
it the controller, `env` and `ctx`.
`jadpo_host_workers::deployable::scheduled` starts the isolate as
`fetch` does and, once its stores are current (out of date, logging
why as a request does and ticking nothing), runs `Serving::tick` on a
`WorkersHost` of its own made `for_cron`, whose tick budget is what is
left of the cron's 15 minutes (`cron_left`). While the program ticks
more often than once a minute (`Serving::tick_every_ms`: every 10
seconds while it receives a queue, as the native timer does) it ticks
again at each such mark of the cron's minute, from its
`scheduledTime`, one tick after the last ends (`next_tick`), so an
invocation holds no more connections than one tick does and a mark a
long tick passed isn't made up; it ends with the minute. Proved under
workerd (`crates/jadpo-cli/tests/workers/depot.rs`, the `wasm32` group): a
depot built for Workers that serves nothing, reads a local SQS through
the SQS package and takes stock every minute, its Wrangler file naming
the cron and `jadpo check` refusing the schedule at `every: 30s`; its
`scheduled` run as the cron trigger runs it, through a service
binding's `scheduled()` (workerd's `service_binding_extra_handlers`,
`--experimental`, in the test alone): out of date, logging the
migration and leaving the queue alone; then, current, a cron 40
seconds into its minute keeping the queue's message as its event and
delivering it, then ticking again at the 50-second mark and receiving
a message sent between the two, the schedule's first run due a minute
after the first tick; and, the schedule due, a cron at the end of its
minute running it once. *Rejected:* a tick at each mark started
whether or not the last had ended, as the native timer starts one,
which on Workers would hold the connections of several ticks in one
invocation; and a schedule refused in `jadpo build` rather than by
`jadpo check`, where an agent sees it as it writes the schedule.

**The `trigger:` adapter** (area 12, question 16 and "The
tick"; area 14, "A native deployable"). `jadpo_check::schedules::
schedules_settings` reads `schedules: { trigger: }`, a `ScheduleTrigger`
(`jadpo_std::ScheduleTrigger`: `native`, the default, or `external`),
anything else `schedule.settings_invalid` with the nearest, and the plan
carries it (`SchedulesPlan::trigger`). It changes only a
native deployable: `jadpo_host_native::deployable::run` reads its one
argument (`Command::read`: none or `serve`, `tick`, anything else
`command_unknown` and code 2), and serving with `external` makes each
worker's `AppHandler::untimed`, whose `Handler::tick` is `None`, so the
first worker's timer ends at its first wake and the server never ticks.
`tick` starts as serving does (`configured`: the plan, `config::load`,
the factory's drivers, each store compared with `Then::NextTick`) but
waits for no database, an unreachable one `store_unreachable`; then one
`Serving::tick` on a `NativeHost`, spawned as the host's tracked work so
the first SIGTERM drains it (`NativeHost::drain`) as a server drains its
background work, logged as `runtime.ticked` (`ticked_fields`: each run
by its schedule's name, the deliveries, what was received and polled,
the rows deleted, the alerts as their own events, each store it couldn't
work in and the unbuilt connections), code 1 when a store couldn't be
worked in, or when the tick didn't finish, having panicked or outlasted
the drain. `jadpo dev` keeps its timer and a Worker its cron whichever
is written. `jadpo build` gives a native deployable whose ticks another
scheduler starts a `tick` line, the command and how often to run it
(`tick_every_ms`), and `--json` its `tick`. Proved live
(`crates/jadpo-cli/tests/deployable.rs`): example 23's office, once
`trigger: ScheduleTrigger.external`, serving for 2.5 s without running
its every-second schedule, `office tick` refusing to start without
`DATABASE_URL`, then running the schedule once, logging it by name and
ending with code 0, and `office ticks` ending with code 2. *Rejected:*
an HTTP endpoint for the tick and its secret; a
`tick` that waits for its database, which stacks a scheduler's runs up
behind an outage that the next minute's run would see past; and
`ScheduleTrigger.native` refused for a Worker, which would bar an app
with a server and a Worker from writing the default down.

**One start for both hosts** (area 14, "A native
deployable" and "A Workers deployable"). How a deployable starts, compares
its stores and logs its ticks is `jadpo_runtime::deployable`'s, for both
hosts: `start` (the plan read, `config::load` over the host's
variables, `ClientAddress::read` for the target, `Program::with_config_on`;
the values given back for a native server's workers), `compare_store`
(a store with no driver `store_unbuilt`, naming the factory's reason
through `NotBuilt`, which `jadpo_drivers::factory::Unbuilt` implements,
since the runtime can't name the drivers' crate), `compare_stores`
(`Stores`: the problems, and the stores out of reach, which a tick,
`Then::NextTick`, makes `store_unreachable` problems; the stores
compared together, `COMPARED_AT_ONCE` at a time, and what was found
listed in the build's order: six, as many as an invocation may be opening
connections for, since a seventh would spend its connection's timeout
waiting for a place and be called out of reach when it isn't), `waiting`
(`runtime.waiting`'s words by what follows), `unbuilt` (the list
`runtime.started` and `runtime.ticked` give) and `Logged`, the observer
both hosts serve through: `operation.failed`, and each tick's result as
`runtime.ticked` (`ticked_fields`), given its duration by `Serving::tick`
(`Observer::ticked` takes the milliseconds the host's monotonic clock
counted) and the connections the serving host's factory didn't build.
So a native server's timer and a Worker's cron log each tick as `tick`
does, a store a tick can't work in among it. Proved by the runtime's own
tests (a tick on a host whose store can't be reached logged with its
`store_failed` problem; each store compared alike), live by example 23's
office logging its every-second ticks with a table it sweeps renamed for
a moment, and under workerd by the depot's cron logging each of its
ticks and the same failure. *Rejected:* a duration kept on `Ticked`,
which every tick's caller would then fill; and logging only a tick that
did something or failed, which a quiet log can't tell from a server that
stopped ticking.

**PostgreSQL through Hyperdrive** (area 5, "PostgreSQL
through Hyperdrive"). A database connection's address on Workers is its
`url:` setting's binding, which `jadpo build` writes into the Wrangler
file as a Hyperdrive binding (`jadpo_codegen::workers::Hyperdrive`, its
`id` from `JADPO_HYPERDRIVE_<variable>` in the build's environment, or
none, which the screen alerts and `wrangler deploy` refuses) in place of
a required secret. `WorkersHost::variable` reads a Hyperdrive binding (an
object with a `connectionString` and a `connect` function) as an address
of its parts, its user, password and database percent-encoded, at the
host and port the binding names (`<hex>.hyperdrive.local:5432`), never
the binding's own `connectionString`, which carries `sslmode=disable`
and the password unencoded; reading the host registers the Workers
runtime's route to Hyperdrive for the isolate, and the host keeps it as
the platform's pooler (`jadpo_host_workers::hyperdrive`). The drivers'
`Transport` has `is_pooler`, false natively and true on Workers for a
host and port a Hyperdrive binding gave, and PostgreSQL's driver reaches
a pooler without its SSL request whatever its connection's security,
since the binding's socket offers no TLS and its address says
`sslmode=disable` (workerd's `api/hyperdrive.c++`): the connection stays
inside Cloudflare, and TLS to the database, with its certificate's
check, is Hyperdrive's, configured on it (`--sslmode`,
`--ca-certificate-id`); this is not yet checked on a real account. A text binding of the same
name stays an address the Worker reaches directly, over TLS through
`startTls()` after the SSL request; Workers checks the certificate as the
first bytes go out and reports only a broken socket then, so the driver
wraps an upgraded stream (`Checked`), keeping an `InvalidData` failure of
its first read or write, and a startup that fails with one is the fault
naming the server and whom it was checked against (`failed_check`), as
an upgrade refused natively is, never unavailable. Hyperdrive's caching
must be off (`--caching-disabled`), since it doesn't invalidate reads on
a write and Jadpo's reads are current; nothing a Worker sees tells it, so
it is stated where the binding is written. Through a pooler the driver
keeps no session state: statements unnamed (`query_typed`), each
transaction's level in its own `BEGIN`, held by live tests that find a
reused connection at the server's level after a repeatable read
transaction, and nothing named or set through a pooler. A column of an
extension's type (pgvector's `vector`, PostGIS's `geography`) would make tokio-postgres describe the type
through a named statement, a `Parse` and later a `Bind`, and it has no way to
be told a type or to skip that; through Hyperdrive to Neon, `vector` answered
`internal_fault` in 8 of 12 runs of 2026-11-04, and against a stand-in pooler
that moves between statements (`crates/jadpo-cli/tests/pooled_statements.rs`,
which deallocates each time the connection goes idle) it fails with `26000`,
`prepared statement "s0" does not exist`. So `postgres::extension_types`'s
`Described`, in the connection's stream (`Counted`), marks such a column in
each `RowDescription` as the built-in `unknown`, with its real number in the
column's table number, tokio-postgres then looks nothing up, and the driver
asks for the types' names itself in one unnamed statement (`names_of`, kept
for the store's life) and reads those columns by name. A Worker's store
lasts one request, so a thread remembers which statements needed a name,
and a later store asks in such a statement's own round trip
(`send_asking`); it keeps no name or number between stores, so an
extension made again, or another database, is read right at once (chunk
9.6). The test holds that no statement is named. That this ends the failures on Hyperdrive itself awaits a
redeploy (the roadmap's 8.2n). *Rejected:* a patched copy of tokio-postgres,
which every deployable's workspace would have to carry and follow upstream;
casting such columns in the generated SQL, at each of the runtime's and the
compiler's many `SELECT`s and `RETURNING`s; and describing a type inside a
transaction, which holds the two messages to one server connection but leaves
the statement behind on it for the next client. Proved under workerd (`crates/jadpo-host-workers/tests/workerd.rs`):
a Hyperdrive binding read as its address, its host the pooler and
`connect()` to it reaching the binding's service in a later request; a
store reaching a scripted PostgreSQL elsewhere over TLS through
`startTls()`, and one signed by an authority workerd doesn't trust
refused as the fault (without `Checked`, unavailable); and
(`crates/jadpo-cli/tests/workers/kiosk.rs`) example 23's kiosk built with its
Wrangler file's Hyperdrive binding, with and without an id, then served
through workerd's Hyperdrive binding to the run's PostgreSQL: the
migrations compared, a repair booked, its thank-you pinned up after the
answer, the readiness check reaching the database, the log holding no
address. *Rejected:* TLS from the Worker to Hyperdrive through
`startTls()`, which the binding's socket doesn't offer and its address
turns off; a key of its own on the connection (`hyperdrive:`), which
would put a target's detail in `app.jadpo` both targets read; telling a
pooler by its name's `.hyperdrive.local` suffix, which natively is an
mDNS name like any other; and the binding's own `connect()`, which the
transport would have to hold the binding for when the host's name
reaches it already.

**D1** (area 5, "Actions on D1"; area 14, "The Wrangler file"). A
connection with `driver: Driver.d1` is `ConnectionDriver::D1`, holding
the store's `jadpo_std::sqlite::Tables` (each table's columns with the
type each is read as, its unique constraints and its foreign keys, from
`jadpo_graph::sqlite::tables`), since SQLite's rows don't say their types.
Every statement Jadpo writes, `jadpo-sql`'s and the runtime's own, is
PostgreSQL text; `jadpo_std::sqlite::translate` rewrites it for SQLite in
one place (`$n` as `?n`, `xmin` as the `jadpo_version` column every
entity's table keeps and every `UPDATE` moves on, an array parameter read
through `json_each`, PostgreSQL's functions as SQLite's, `jsonb_set` as
`json_set` and `#-` as `json_remove`, `cardinality` as
`json_array_length`, `session_user` as `'d1'` since D1 has no roles, a
lateral join as a plain one), and refuses what it can't
(`Untranslatable`). The D1 driver
(`jadpo_drivers::d1`) translates each statement once and caches it, binds
each value as SQLite keeps it (`jadpo_std::sqlite::value`: a boolean 0 or
1, a uuid its text, an instant ISO text to the millisecond, a list JSON
text) and reads each column back by the type the translation gave it. It
talks to a `Client`: on Workers the D1 binding named after the connection
(`jadpo_host_workers::d1`, through `prepare().bind().raw()` and
`batch()`), off Cloudflare an HTTP client posting what D1's own binding
posts (`Http`). It names a refusal as PostgreSQL's driver does, a unique
constraint by its columns, a check by its name and a reference by the one
the statement could break, and a busy or unreachable database as
unavailable. D1 has no interactive transaction, so a transaction sends
each read as it runs and holds each write for its commit, which sends them
all, the runtime's own among them (the outbox, its deliveries, the
response kept for an idempotency key), as one `batch()` (chunk Q20b).
`translate` gives each write its `Preview` (`jadpo_std::sqlite::preview`):
a `SELECT` worked out from the write's own text that gives the rows it
would change, each column of its `RETURNING` as the write would give it,
each row's `id` and version, a flag per unique rule, reference or
restricted delete it would break, and a fingerprint of it all
(`json_group_array` of each column's `quote`). The driver runs it as the
write comes: a flag is the refusal PostgreSQL would give, a version that
isn't the one the row was loaded at is a concurrent change, and the rows
are what the write gives back. In the batch each write follows its guard,
the preview again compared with its fingerprint, which names an invalid
JSON path when they differ, so SQLite fails the batch and rolls it back;
the driver reads the preview again on its own to tell another request's
change (a concurrent change) from one by the action's own earlier write (a
fault). A reference's flag counts as there the rows the transaction's
held inserts add, whose ids the preview and its guard take as one more
parameter (`Preview::held`), so a delivery record refers to its event's
in the same batch (chunk Q20c). A row's version is read with the read that loads it
(`Transaction::query_loading`) and kept for its writes and for an outside
call (`Transaction::version_read`). A read of a table a held write
changes, or a second write to one row, is a fault that `data.batch_write_order`
rules out before it runs. A fixture's transaction (`Database::begin_each_alone`)
sends each write as it comes. On a store that
`speaks_sqlite`, which runs no write inside a `WITH`, an idempotency key
is claimed by its upsert alone (`CLAIM_ALONE`) and, only for a key another
request holds, a read of what it is kept with (`KEPT`), where
PostgreSQL's claim is one statement. Delivery, the tick and the circuit
breaker do the same (chunk Q20c): a delivery that calls through
connections is claimed (`outbox::CLAIM`) and then its breakers read
(`breaker::READ`), where `outbox::claim_breakers_sql` does both; a call
its provider answered closes the breaker (`breaker::CLOSE`) and then
releases what it held (`breaker::release_held_sql`), where
`succeeded_sql` does both, the sweep's `wake_sql` releasing what a crash
between them leaves; the tick's settled events are read
(`schedules::SETTLED_FOUND`), deleted with the condition checked again
(`SETTLED_EVENTS`) and their handled records with them (`HANDLED`), in
one transaction, so one guarded D1 batch, as are an operator's settled
deliveries (`BY_HAND_DELIVERIES`); the record of an action's changing
calls is taken over (`steps::TAKE_TO_SEND`, `TAKE`) and then its step
written only while the run's generation still holds it (`SEND_TAKEN`,
`ANSWER_TAKEN`, `NEW_KEY_TAKEN`), where `SEND`, `ANSWER` and `NEW_KEY`
do both; and the unfinished-records alert is counted
(`unfinished::MARKED_BEFORE`) and then marked (`MARK`). The rest of the
runtime does the same (chunk Q20d), each change and its log row in one
transaction through `apart::in_one`, which commits what its steps give
and makes a concurrent change found at the commit no change: an
operator's command on a delivery reads its event (`DELIVERY_EVENT`),
moves it (`MOVE_DELIVERY`), retries or abandons its record
(`unfinished::change_in`) and logs it (`LOG_ITEM`), where
`ACT_DELIVERY` and its `_WITH_RECORD` forms are one statement, as a
message (`MOVE_MESSAGE`), a schedule's run (`WITHDRAW_REQUEST`), a
request's record (`ABANDON_TAKEN`) and a batch run's cancel
(`RUNNING_RUN`, `ASK_CANCEL`) are logged; a flag's change and its row of
`jadpo_flag_changes` (`INSERT_ALONE`, `UPDATE_ALONE`, `DELETE_ALONE`,
`LOG_CHANGE`); a batch's start reads a keyed run first (`STARTED`), then
inserts (`START_ALONE`) in the action's transaction, and the sweep
deletes ended runs and then their cancels (`ENDED_RUNS`,
`ENDED_CANCELS`); a grant ended for revoking is deleted and then kept
(`ENDED_ALONE`, `KEEP_REVOKING`); and an AI call's windows are taken by
one upsert that writes only while neither is over its limit
(`TAKE_SQLITE`), since D1 runs one statement at a time. A schedule's
metrics read its records (`watch::METRICS_ROWS`) and work the medians out
as `percentile_cont` does. The rest
of those paths is one text for both engines: `wake_sql` and
`watch::latest_runs_sql` take each breaker's earliest held delivery and
each schedule's latest run by a subquery that orders and takes one, not
`DISTINCT ON`; `outbox::DUE` and `HANDED_ON` give the milliseconds a
breaker held a delivery as their last column, which `runner::deliveries`
adds, not an interval; and `translate` writes `extract(epoch FROM x)` as
`((julianday(x) - 2440587.5) * 86400.0)` and the epoch of a difference
as the difference of two `julianday`s, rounded to the millisecond where
`HELD_MS` makes it whole, and a write's `RETURNING` with the written
table's name in place of its alias, the only name SQLite reads there. A
unit test holds every system statement to a translation, but those
written for PostgreSQL alone, each listed with the statements a D1 store
sends in its place, and each one a D1 transaction holds to a preview
(`statements::on_d1`). Migrations are
written per store engine (`jadpo_graph::sqlite::migration_sql`, the
section `sqlite.sql` holds). A table SQLite's `ALTER TABLE` can't change
is made again (`rebuild`): `PRAGMA defer_foreign_keys`, the table created
as `<table>__new` with every table whose references reach it, each row
copied with its version, the old ones dropped and the new renamed, then
their indexes. A D1 store's backfill is always worked out in Jadpo
(`jadpo_check::data::migrations` gives it `Decided::InJadpo`), written
as a `-- fill` part: the rows read with their versions and the `UPDATE`
each new value goes through. A check is held where SQLite compares
exactly (`check_condition`), a decimal's bounds and a rule reading a
decimal left to the application, and a table is made again only when
what SQLite holds changes. `jadpo_runtime::migrate` applies each migration
to a store that `speaks_sqlite` as one D1 batch with its row in
`jadpo_migrations`, a fill's values worked out before it is sent and
written as literals after guards holding each row read to its version
(`fill_sqlite`), the batch made again on a concurrent change at most
three times; with `--remote`, through Cloudflare's D1 HTTP API
(`jadpo_drivers::d1::Cloudflare`, posting to the database's `raw`
endpoint with the API token, a batch as one `sql` text). What a D1
store's queries and writes would send is translated by `jadpo check`
once the project has no other error (`data.sqlite_unsupported`), from the
plan. Off Cloudflare D1 runs on workerd's local D1
(`jadpo_test::local_d1`): a workerd with `local_d1.mjs`, each database a
SQLite-backed Durable Object answering D1's HTTP protocol, kept under
`.jadpo/d1/` for `jadpo dev` and `jadpo migrate`, and for a run of tests
in a folder of its own, removed when it ends, each test's database made
and migrated for it (a Durable Object keeps SQLite only on disk). On
D1 every refit is worked out in Jadpo (`Needed::in_jadpo`, chunk Q20e),
since SQLite keeps a decimal as text and holds no pattern: its `-- fill`
part is `rewritten in Jadpo` (`Work::Rewrite`), each stored value read
with its version, checked with the rules now through
`Backfills::unreadable`, and only those refused worked out and written; a
structured field that may not read with no decision is `checked in Jadpo`
(`Work::Check`), a read alone that refuses the migration while a value
doesn't read (`MigrateError::Unreadable`). A delete that goes with a
principal's sign-in state and grants, one statement writing inside a
`WITH` on PostgreSQL (`with_removed_granted`), is taken apart by
`translate` (`sqlite::Apart`): the delete, then each removal reading the
deleted `id`s, and those a recursive read finds it reaches, from JSON
array parameters after the statement's own, a grant's revocation before
the grant's delete; the D1 transaction sends them after the delete in
the action's batch, behind its guard. `string_to_array(x, ' ')`, a
narrowed token's scopes, is the JSON array of `x`'s words. A keyed batch
start in an action that already holds a write to `jadpo_batch_runs` finds
a run the action started itself in the boundary (`KeyedRun`, undone with
a failed call's savepoint), and otherwise reads committed runs through
`Transaction::query_beside_held`, a read the D1 transaction lets past its
reads-first check. The operator's commands resolve a D1 store's database
through `migrate::operated_d1`: the local D1, or with `--remote` the
database on Cloudflare, where a batch goes as one `sql` text with each
parameter written in as a SQLite literal. *Rejected:* SQLite linked
into Jadpo for the local form, which would be a second engine beside the
one D1 runs; and a second set of SQL written for SQLite by `jadpo-sql`,
which every query and write would have to keep in step with PostgreSQL's.

**After the response on Workers** (area 12, "Running
background work"; area 7, "Streaming a model's answer"). Work an
invocation's 30 seconds didn't reach goes on in a fresh invocation of the
Worker. `Host::hand_on` is given a `runner::HandOn` (the executor, the
host and the pieces left), which natively runs on the host that handed it
on (`HandOn::run`) and on Workers is sent as its message
(`HandOn::message`): JSON naming each delivery by its id and each batch
run by its run's, with its store, never an event's value.
`WorkersHost::hand_on` calls `handOn(message)` on `ctx.exports.JadpoHandOn`,
the loopback binding Workers gives the Worker's own `JadpoHandOn`
entrypoint, a `WorkerEntrypoint` class the shim exports beside the
default export, so no request from outside reaches it. No binding in
the Wrangler file names the Worker, so a Worker deployed with `wrangler
deploy --name` or `--env` hands work to itself, not to the one the file
names; a service binding naming the Worker would do the latter.
The calling invocation keeps itself alive with `waitUntil` until the call
returns. `jadpo_host_workers::deployable::hand_on`, which the generated
crate exports as `hand_on`, starts the isolate as `fetch` does, builds
its drivers on a host of its own (`for_hand_on`, whose background work
has what is left of the invocation's 30 seconds counted from its start,
`hand_on_left`) and, in that invocation's `waitUntil`,
once its stores are current, calls `runner::carry_on`: each delivery is
read back from its record in one statement a store (`outbox::HANDED_ON`,
`DUE`'s columns for the ids given, still `pending` or `running`), so one
run or given up meanwhile is left out, each batch run taken from its row,
and the pieces run as an invocation of kind `HandedOn`, handing on in turn
what they don't reach. A call that fails, as past the platform's limit on
invocations one request chains, leaves the work in the store for the
minute's cron. A streamed answer is the `Response`'s body as a
`ReadableStream` over an underlying source of the host's own
(`streamed::body`): each `pull` reads the next event through
`EventStream::next_written`, on the host the request was served on and
held to its times as natively, and enqueues its bytes, closing after the
last; the source's callbacks are let go once it ends. A client that goes
away ends the request, and Workers ends its `fetch()` to the model with
it: workerd finds the client gone when it next sends it a piece, rather
than calling the source's `cancel`, which, when a platform does call it,
stops the read in hand and drops the stream, aborting that `fetch()`
itself. On Cloudflare's edge, with a stand-in model on another Worker, 4 pieces
came over 2.98 seconds, and a client leaving after 2 of 25 ended the model's
call with its next piece (2026-11-04, from LHR).
Proved under workerd (`crates/jadpo-cli/tests/workers/newsroom.rs`) by a news desk
of its own whose model is a server the test starts: a draft's first piece
reaching the client before the model writes the rest, a client that goes
away closing the model's connection once the model writes again,
eighteen stories filed in one request each summarised
by a subscriber in two seconds, and a batch run over eighteen clippings
the same, both past one invocation's budget and finished by the
invocation each handed on to, then the minute's cron telling the at most one summary the budget's end cut short; natively, `tests/background_budget.rs` carries
work on from its message alone, a delivery run meanwhile left out.
*Rejected:* a queue (area 12's notes, Decisions, "Work handed on, on Workers");
a request to the Worker's own URL, which reaches its public `fetch`; and a
`TransformStream` written by a task of its own, which would read the
model's answer ahead of the client rather than as it is taken.

**Six connections an invocation** (area 14, "A Workers
deployable"; area 11, `max_concurrent:`). Cloudflare lets a Worker's
invocation have six connections waiting for their answer's head at once,
a `fetch()` until its status and headers come and a `connect()` until its
socket opens, and queues a seventh until one of them gets there; a
connection whose head has come doesn't count, and the platform doesn't
cancel a connection it finds idle (Cloudflare's limits page and its
changelog, "Relaxed simultaneous connection limiting"). workerd enforces no such limit: its server's limit enforcer
enforces none (`src/workerd/server/server.c++` at the pinned release), so
the runtime counts them itself. Each invocation's `WorkersHost` holds its
six places (`jadpo_host_workers::Opening`), and everything the invocation
opens takes one: the drivers' `WorkersTransport` and the package driver's
`WorkersFetch`, built over `WorkersHost::supplies`, and the runtime's own
`WorkersOutbound`, the work it leaves in `waitUntil` included, since that
runs on the same host. A `fetch()` gives its place back once its head has
come or it failed, a `connect()` once its socket opened or failed; a
seventh waits, in the order asked, woken by the place given back, which is
safe since an invocation's work all runs in its own context. Asking for
a place first hands any free place to the longest waiter
(`Placing::poll` calling `hand()`): otherwise a place given
back while a waiter handed one hadn't yet taken it would sit free while
the newcomer waited behind it. A request
waits within its own timeout, and one whose timeout passes before it went
out is `NotSent`, safe to send again, rather than an abort that Workers'
`fetch()` can't tell from a request that left. Not counted, since
Cloudflare's list leaves them out: the service binding work is handed on
through (whose callee shares the top-level request's six, a call that
overlaps its caller only as the caller ends) and the rate-limiting
binding; nor `startTls()`, an upgrade of a socket already open.
`max_concurrent:`'s slots are the isolate's (area 11), shared by its invocations, and a slot one gives back is
handed to a call of another without the first waking it: wasm-bindgen's
executor polls every woken task from one queue in a microtask of the
waker's (`js-sys` 0.3.106, `futures/queue.rs`), so a task woken from
another invocation runs in that one's context, and its I/O with it; and
a call waiting on nothing of its own is ended by workerd as hung, as a
woken set does to the second of two invocations sharing one slot. So the
Workers host's set is a looking one
(`Slots::looking`, `jadpo_runtime::slots`): a slot given back is handed
to the call that has waited longest, which finds it when it next looks,
every 10 ms on its own invocation's timer (`slots::wait`, which
`outside::exchange` calls); and since Cloudflare cancels a request whose
client went away before its response, and work in `waitUntil` past its
30 seconds, without dropping what it held (its context and errors
pages), a call holding a slot says so every second (`slots::keeping`),
and a holder or a waiter not heard from for five seconds is forgotten,
its slot handed on. Natively
the set is the process's, its waiters woken. Proved under
workerd (`crates/jadpo-host-workers/tests/connections.rs`, the `wasm32`
group): eight requests sent at once without counting all reaching the
server together, and counted never more than six waiting for their heads,
one whose timeout passed while it waited `NotSent` and never seen by the
server; an echo's `connect()` waiting behind six requests until a head
came; four requests from a response and four from the work it left in
`waitUntil`, never more than six waiting at once; a call of one
invocation taking up the slot another gave back, its own request sent
and answered; and a slot taken and never given back, as an invocation
cancelled mid-call leaves it, taken back once its holder had been quiet
for five seconds (workerd itself lets a request whose client left run on
until it answers, so the probe leaves its slot as a cancelled one
would). *Rejected:* counting the connections an invocation holds
open, which would hold a seventh
behind a store's idle connections and need them closed to make room;
leaving the seventh to the platform's queue, where its timer runs unseen
and workerd, which queues nothing, never shows it; a promise of the
waiting call's settled from the giving invocation, which the decision
rules out; and a slot taken back after its call's own timeout, which
would cut short a call legitimately slow before its request went out.
On Cloudflare's edge, without the runtime's counting (a plain Worker), eight
`fetch()`es at once, each held 3 seconds for its head, arrived at 0, 0, 0, 0, 0,
0, 3 and 3 seconds, so its limit is what the runtime assumes (2026-11-04, from
LHR).

**Cloudflare Queues' consumer** (area 11; area 14, "A Workers deployable"). The generated crate exports
`queue` beside `fetch` and `scheduled`, and the shim hands it the batch,
`env` and `ctx`. `jadpo_host_workers::deployable::queue` (its own module,
`deployable/queue.rs`) starts the isolate as `fetch` does and, once its
stores are current, hands `receiving::consume` the batch's `queue` and
each message's body as text (a string as sent, an `ArrayBuffer` or view
as UTF-8, any other value through `JSON.stringify`, `undefined` as
nothing, which parks as unreadable) with its `attempts`; it answers each
message on its own, `ack()` or `retry({ delaySeconds })` as `consume`
says, and only then gives the kept events' deliveries to
`runner::after_response`, so they run in `waitUntil` and what its 30
seconds don't reach is handed on. An isolate that can't
start or whose stores aren't current retries every message after the
delay its attempts give (`receiving::retry_delay`) and keeps nothing; a
batch with a message retried logs `queue.retried` (the queue, how many,
`not_started`, `not_received` or `store_unavailable`), never a body.
The delay doubles up to an hour over 30 retries
(`receiving::RETRY_DELAY_MAX_SECONDS`, `CONSUMER_RETRIES`), about 22
hours, so a message outlasts a deploy's migration; each queue's
dead-letter queue is a consumer too (`DEAD_LETTER_RETRIES`, 100), and
`consume` given a batch from it parks each message as `dead_lettered`
(`receiving::dead_lettered`), its id and event when they can be read;
and `answer_messages` reports a message whose `ack()` or `retry()` was
missing or threw, so the handler's promise rejects once every message is
answered and Cloudflare hands again each one not acknowledged, rather
than acknowledging it as a handler that ends well does.
`jadpo build` adds `queues: { consumers: [ ] }` to the Wrangler file from
the deployable's plan (one part of `workers::wrangler`, through `jadpo_std::receiving::wrangler_queues`), which keeps the queues only
where subscribers run. The file is checked against Wrangler itself:
Wrangler 4.168.0 is pinned in `tools/fixtures/workers/` beside workerd, whose
release it is held to by an npm override, and installed with it by the
shared installer (`jadpo_test::workerd_install::wrangler`), about 70 MB
more in `tools/fixtures/workers/`; the test runs
its `deploy --dry-run` with no account, its banner's update check,
telemetry and error reports off, a home of its own, and
`tools/fixtures/workers/offline.mjs` preloaded through `--import`, which refuses
and reports every DNS lookup and outbound connection, so a run that
reached for the network fails (Wrangler's update check reaches npm's
registry when it warns of an unexpected field). Wrangler validates a
consumer's setting names and types but no queue name; the `.wasm` rule
has `fallthrough: false`, so it doesn't hide Wrangler's own default. Proved under
workerd (`crates/jadpo-cli/tests/workers/queues.rs`, the `wasm32` group)
through a service binding's `queue()` on the test's helper Worker: a
warehouse whose Wrangler file Wrangler accepts without a warning; out of
date, a message retried after 20 seconds on its second attempt; current,
a batch of a text body, a JSON body, a repeat, an unlisted type and one
that isn't JSON each acknowledged, two events kept and delivered after
the answers, two messages parked; and a batch from a queue it doesn't
receive retried whole. *Rejected:* answering the batch whole
(`ackAll`/`retryAll`), which would retry kept messages with a failed one;
throwing from the handler while the stores aren't current, which
Cloudflare counts as a failed attempt with no delay of Jadpo's; and
checking the Wrangler file against Wrangler's JSON schema alone, which
says nothing of what `wrangler deploy` warns of.

**The locale data a deployable carries** (area 10,
"Locales"). `jadpo test`, `jadpo dev` and the compiled step run with
ICU4X's compiled data for every locale `Locale` lists; a deployable
carries its supported locales' only, native and Workers alike.
`jadpo build` hands `jadpo_cldr::export` the supported locales' tags,
which bakes again, from the data compiled into this Jadpo
(`jadpo_cldr::Compiled`, every marker of the ICU4X data crates in the
lock, each implemented by its own crate's macro), each marker's entries
for the locales a supported locale's lookups walk through (the locale,
then each its fallback gives for that marker's configuration, down to
`und`, which is always kept), collation among them (an app with no
`locales { }` can't sort by a locale), and every
marker with one entry, through
icu_provider_export's `ExportDriver` and baked writer. The files go into
a folder of the build cache named by their digest (§2.5, "Keeping rustc
time down"), written whole and renamed into place, one
folder for every project whose locales give the same files, so their
shared target compiles the runtime crates once; `deployable::build` runs
cargo with `ICU4X_DATA_DIR` naming it (`Release::cldr`), so each ICU4X
data crate compiles them in place of its own: every `compiled_data` constructor is the same call,
and each lookup in a supported locale finds the entry the full data
gives (`jadpo-cldr`'s tests walk every marker's fallback for six locales
to hold it). A `Locale` the app doesn't support reaching formatting,
a message or `list.sort_by` is written in, or sorts by, the supported
one a header naming it would get (`jadpo_value::locale::written_in`) on
every target, so `jadpo test` and the deployable write the same text
and the same order. Proved live (`deployable.rs`): a
shop supporting `en_gb` and `fr_fr`, built, holds no German or Spanish
weekday and answers what `jadpo dev` answers. Carrying only the
supported locales takes about a third off a native binary; the sizes are
in area 10's decisions.
*Rejected:* ICU4X's blob provider read at run time, which would put a
second constructor beside every compiled-data one and deserialise as the
app runs; data filtered by marker as well as by locale, whose savings
the linker already makes.

**Provider call sites by number.** A
provider call's site plan (`jadpo_std::provider::CallSite`) names the
operation it calls by its number in the plan's provider operations
(`CallSite::called`, `Called::Operation`), so `provider::call` finds it
there (`Providers::numbered`) rather than scanning for the connection's
and the operation's names. A package action's own operation is
`Called::Own`, its place among its package's operations: the runtime
adds it to the first operation of the connection the action was called
through (`ProviderPlan::first`, by the connection's number;
`ProviderPlan::called`), since one action serves every connection to its
package. `jadpo-plan` numbers the operations before it decodes any site
(`providers::Numbering`, in the order the provider plan lists them, a
connection's together in its package's order), and the runtime's own
calls carry their operations' numbers in their plans the same way
(`PackageEmail::called`, `ReceivePlan::called`,
`AcknowledgePlan::called`, `PollPlan::called`), each sent through a site
that reads the whole answer (`provider::whole_site`). The names stay
where they are read: in what is logged and faked, a fault's words, and
the record tools, which name a call from outside the plan
(`ProviderPlan::number_of`). `ai:`'s calls through a
package find theirs by number too: a package's `generate:`, `stream:` and
`embed:` mappings carry their operation's number (`PackageAi::called`,
`PackageStream::called`, `PackageEmbed::called`), its name kept for
what is logged, recorded and faked.

**Snapshots before calls** (area 6, "Outside calls hold no
transaction"). The seam closes what the running action has only read
before a call goes out (`Ctx::close_snapshot`), so no transaction is
open while any call is out. The boundary keeps whether its transaction
has run anything but reads: reads (`read::read`, a gate's roles, a
batch's status, the token lists) take it through
`Ctx::read_transaction`, everything else through `Ctx::transaction`,
which marks it as written. A plan's `Select` that reads an entity's `id`
carries `RowVersions` (its table, the `id` column and
`jadpo_sql::statement::row_versions`), and each read in a transaction
that has only read keeps the ids it loaded (`Ctx::loaded`); closing it
reads their `xmin` by table, one statement each, keeps each row's first
version on the boundary, and rolls back. The next store operation begins
a new transaction at the same level in the same store, counted by a
generation `boundary::Undo` compares, so a caught action whose call
closed the snapshot its savepoint was in has its own transaction rolled
back whole instead. Every update and delete plan carries a `RowCheck`
(its table, where its `id` comes from, its expected-version parameter and
`row_version`'s failure-only `FOR NO KEY UPDATE` statement). The write's own
`WHERE` compares `xmin::text` with that parameter
(`jadpo-sql::statement::holds_row_version`); a typed NULL bypasses it for an
untracked row or a row this transaction already checked and locked. Only a
mutation changing no row runs the probe, before policy, field,
lifecycle-condition and missing-row classification. Another version, or none,
is `StoreError::ConcurrentChange`, which reruns the action within
`RERUN_ATTEMPTS`; the rerun takes the same steps, so a keyed call repeats
under its key. The write transaction opens before checked keys are consulted,
and `Undo` restores the pre-savepoint set on rollback (clearing it when the
callee's whole transaction ends), so a released lock never leaves a stale
bypass. A successful tracked write marks its row checked, so a later update or
delete in the transaction does not reject our own new `xmin`. A reference's
refusal planned as `Raises::Gone` is a concurrent change too once rows were
loaded before a call. The SQL goldens show the predicate and the probe.

**Breaker snapshots in delivery claims.** A subscriber with connections
uses `outbox::claim_breakers_sql`: the conditional claim is a CTE left-joined
to all its connection breaker rows. `outbox::claim` consumes every joined row,
keeps one claim when breaker rows are absent, and distinguishes a lost claim
from a query error. Connectionless subscribers use the four-parameter
`CLAIM`, with no join. Schedule and batch leases don't join breakers.
`runner::attempt` keeps the missing-subscriber, depth, handled-record,
retry-budget and slot priorities before `breaker::gate_snapshot`. The joined
rows stand in for a separate breaker read: the snapshot never grants a
probe or holds a delivery. The conditional `HOLD`, `TAKE_PROBE` and
`PROBE_UNUSED` arbitrate the current state, so multiple-connection holds, the
one-probe lease, returned unused probes and hold/release races keep their
rules. A breaker that opens after the claim statement is seen by the next
delivery's claim. A failed combined claim leaves
the delivery unclaimed for a later retry and never runs its provider.

**Calls before writes, checked** (area 6, "Several outside
calls"). `jadpo_check::types::outside_calls` works out, once per project,
the outside call (`Callee::Provider`, `Callee::Files`) and the write
(`Expr::Write`, an entity's other operations, a session or key operation
that isn't `reads_only`, a batch operation other than `status`) each
action and fixture makes, itself or through the actions it calls
(`file_outside` per file), never through a run's `each:` and
`finished:`. `call_order_problems` walks each body in the order it runs
(`Walk`: each way through an `if` or a `match` on its own, a `return`,
`reject` or `propagate` ending its way, a loop's body twice) and reports
each write some way runs before a call as `data.write_before_call`, at
the write and naming the last such call, not declinable. The seam's
`call_in_transaction` stays as the guard.

**Several changing calls, checked** (area 12, "Several
changing calls in one action"). `jadpo_check::types::action_steps` works
out, once per project, what each action's and fixture's outside calls
come to (`Steps`): the most changing calls one way through it makes (a
provider operation with `changes: true`, a store's `put`), counted as
`call_order_problems` walks a body, an action called adding its own
longest way; how many it can make on every way; and the first call, the
first with no key and the first `large_output: true` one, each named as
written where it is made. `step_problems` reads it per file:
`effect.call_in_loop` for an outside call in a `for` body, made there or
by an action called there; `step.too_many` past 8 on one way;
`step.unkeyed` for a call with no key in an action that can make another
changing call; `step.large_output`; `step.context` where an action making
several on one way is run by a schedule, a route whose API doesn't
require `Idempotency-Key`, or a run's `each:` or `finished:`; and
`step.store_required` for one a subscriber, or a route whose API requires
the key (`resumable_runs`), runs with no store for its record. The
record itself is below.

**The record of several changing calls** (area 12, "Several
changing calls in one action"). `jadpo_check::types::record_plans` plans
a `jadpo_std::steps::RecordPlan` (its store and a digest of its step
shape) for each action `resumable_runs` names whose longest way makes
several changing calls, on its `CallablePlan::record`, with the plan's
`steps_key` (the `SigningKey` setting `application { steps: {
encryption_key: } }` names, read by `steps_settings`) and `build_id`;
the schema puts `jadpo_std::system::STEP_TABLES` in that store.
`ActionBody::record` gives the runtime a `steps::Spec`, and an outermost
boundary opens the record (`steps::open`) only when its runner set
`Ctx::set_resumable` with its generation: the runner's delivery attempt,
or a route's claim under a required `Idempotency-Key`. Opening takes the
record over for that generation, loads its steps (answers opened with a
ring `KeyRing::derived` from the steps key) and fixes the invocation's
clock at the record's first start; each rerun of the body rewinds it
(`steps::rewind`). A provider call and a store's `put` ask
`steps::step` with their operation and each top-level field of the
request: untracked, a recorded answer to replay (logged as
`Source::Replayed`), or a place to send at, whose row
`outside::exchange` writes (`steps::sending`) before the driver is
asked; the answer is kept sealed after (`steps::answered`), the
provider's `reused:` code and a request that differs are
`FaultKind::Diverged`, and a step in doubt goes again under its key only
within the provider's `window:` less its margin. A body that ends before
replaying every recorded step diverges (`steps::finished`), and
`boundary::seal` deletes the record in the commit transaction. Every
record write is one statement that takes the record over only from an
equal or older generation (`steps::SEND`, `ANSWER`, `DIVERGE`,
`DELETE`). The runner holds a diverged delivery as `outbox::DIVERGED`.

**Single changing calls and safe key windows** (areas 11,
"Keys and windows", and 12, "A step in doubt"). A resumable action reaching
a keyed changing provider call, with a store already available for its writes
or events, also has a `RecordPlan`, with `replay: false`. It uses the
step tables only for operation, first dispatch time, key generation and runner
generation: no request fingerprint or answer is kept, and no steps encryption
setting is required. Code keeps a fresh `clock.now`; provider keys are
derived as for any keyed call. A retry at or beyond the provider window less the smaller
of 10% and one hour parks as `outcome_unknown` before another send. Every
physical send checks this horizon on the host clock and fences the runner's
generation, including retries of a previously written step. Operator retry,
abandon, visibility and 30-day cleanup use the record's paths; a
successful action deletes the metadata in its commit. Metadata-only
shapes carry a `dispatch-v1:` prefix in `RecordPlan.shape` and in the stored
shape; an untagged shape is encrypted replay.
Opening an incompatible mode persists a `diverged` problem for operators
before decoding answers or sending anything, including records with no answer
and an empty request. This mode check does not compare whole shape digests.
The operator build comparison reads the same tagged plan shape, so
unchanged metadata records stay compatible across builds. A storeless
route has no durable claim or historical window across independent
requests, and needs no configuration for one.

**Connection URL structure** (area 10, "Database and other
connection URLs").
`jadpo_std::connection_url` checks PostgreSQL and Redis URI structure without
network I/O, through the built-in validator shared by literals, startup and
`config check`. PostgreSQL multi-host and explicit socket forms need their own
URI handling rather than a web URL parser. A hostless database path is
accepted by the type; the host driver adds no implicit socket or user
default for it. TLS-parameter checks run after structure checks, and configuration reports all invalid
settings without their values.

**A batch's items that make calls** (area 12, "How a run is
kept"). The plan marks a `BatchCall` whose action makes outside calls
(`calls`, from `outside_calls`), and the runner runs each of its items
as a batch of its own (`batches::calling`): where the run is read in a
statement of its own (`PEEK`); a query's next item read in a snapshot as
a page of one, giving its own cursor (`read::read_as` with
`PageCursor::Last`), or a file's next row read first (one row a page);
the item's action run in a boundary opened without a transaction
(`runner::Batch::open_for_calls`), its calls keyed from the run and the
item's place (`Ctx::set_call_key("batch", …)`: the run's id and the
item's cursor, or where its row begins); then, in the transaction its
writes are in or one begun now (`Batch::writing`), the run's row locked
and held to the position read, the item's problem and the run's next
position, committed with its writes. A query's run is then at the item's
cursor; once a page of one finds none, the run is `read_all`. A
`finished:` whose action makes outside calls runs the same way
(`calling::finished`), keyed `finished`, the run's end committed with its
writes, for a query's, a file's and an export's run alike. A provider's
list's items (`batches::listed::item`; chunk J6) are taken from the page
the runner asked for once with no transaction open and holds across its
items (`listed::InHand`), each item's `id` read as its canonical text
by `jadpo_value::standard::from` (the checker holds the item type to a
required `id` of text, a whole number or a `Uuid`,
`Checked::unkeyed_lists` keeping a list without one for
`file_run_problems`, which knows whether `each:` calls out). The run's
position is the JSON triple of the cursor the page in hand was asked
with, the `id`s of its items done so far and the item started and not
committed, `[cursor, [id, ...], started]`; each item's calls are keyed
`id <id>`. The item is the started one if there is one, from the page
while it lists it and otherwise from its copy, read by the item type's
JSON codec (`Listed::item`); else the page's first whose `id` isn't
among those done (`listed::left`). A new item's first outside call
writes `started`, its `id` and its copy as that codec writes it, in a
statement of its own held to the position the item was read at
(`ctx::ItemStart`, from `outside::exchange`), and the item's commit is
then held to that position. An item started before writes nothing, and
the same seam refuses its changing calls with no key
(`Repeat::Unkeyed`) as `outcome_unknown` without sending them. Once no
other item is left, the commit moves the position to the next page's
cursor with no `id`s, or sets `read_all`. A runner that doesn't hold the
page asks for it again and does what is left of it the same way; a page
with an item lacking its `id`, or one `id` twice, ends the run
`failed`. Such an item's commit is `Step::Item`,
which a test's runner, stopping after a page (`run_a_batch`), doesn't
count, so a page's scripted answer is asked for once. The plan adds
`item by id` to such a run's shape, so a deploy that makes `each:` start
or stop calling out ends a run started the other way rather than reading
its position as the other kind.

**Provider calls** (area 11). A
provider operation's call is `Callee::Provider` (its connection and
`resource.operation`), which the interpreter runs through
`jadpo_runtime::provider::call` with the plan's `ProviderPlan`
(`jadpo_std::provider`: each connection's address, credential,
timeout, `idempotency:` and `error_code:`, and each public operation's
method, path, input and output numbered in the JSON table, `output_at:`,
`failed_when:`, `Repeat` and failures), the credentials the program
started with, held apart as the keys are (`provider::Credentials`, in
`Started`), and the values of the settings its address reads, as its
context reads them. The runtime writes the input with the
JSON table's codec, a provider package's `wire_name:` spellings
included (`FieldPlan::wire`, a variant's codec's `wire`), fills the
path, the query or the body, adds the credential and, for a keyed call,
the derived key (`provider::key`, from the invocation's `CallKey`, which
the HTTP component and the runner set, and its step, counted across the
invocation and taken again by a rerun), and sends a `Call` carrying the
`provider::Request` through `outside::send`. The package driver
(`jadpo_drivers::package::JsonHttp`, feature `package`) sends it through
its host's `Fetch` and classifies the answer (`provider::classify`):
`Answer::Wire`, the answer as sent, which a recording keeps, or the
seam's failures. The call's site decodes a wire answer from
`output_at:` with the output's codec, a provider type's shape open to
members it doesn't declare (`ShapePlan::open`), or raises the package
failure the provider's code names, which the interpreter maps by code
at the call's `attempt` (`RuleArm::named`, `Task::RaiseMapped`) or ends
in `FaultKind::Provider`. Natively the host's `Fetch` is
`jadpo_host_native::fetch::NativeFetch`: HTTPS through rustls, or plain HTTP to this machine, over a connection kept for
its host ("A pooled HTTP client" below).

**Where a connection's credential comes from** (area 11, `credential:`
and "Acting for each user: OAuth grants"). A connection's credential in
the plan is a `CredentialPlan`: the scheme its package sends it with
(`CredentialScheme`: bearer, basic, a named header, AWS Signature
Version 4, or a form field, `FormField`, which `provider::request` adds
last to the form-encoded body that goes out and to nothing it shows, so
the call log, a recording and a step's fingerprint never hold it; chunk
C5b) and its source (`CredentialSource`). The one source built is
`Setting { secret, key_id }`, one credential for the whole connection:
the secret setting's number, and an AWS key's id beside it, so the
scheme says only how a credential is sent and the source every setting
it is read from (`CredentialSource::settings`, which a driver's
settings, `jadpo dev`'s stand-ins and the conformance suite's `--live`
read). The values are read at start-up into `provider::Credentials`, by
connection. A call's asynchronous caller resolves the credential before
its request is made (`provider::credential`, a `provider::Credential`
whose `Debug` never shows its secret): `provider::call` for every
operation, the runtime's own calls included, and `ai`, `stream` and
`embed` through a package once per call, before any attempt
(`provider::credential_of`). A source holding nothing is
`misconfigured`, logged as refused and sent to nobody; the request only
sends what it is given as its scheme says. The source also decides what
a provider rejecting it means: the request's `Reading::rejected`, which
`provider::classify` reads for a `401` and a `403` alike, is
`Rejected::Misconfigured` for a setting's credential and for a call that
sends none, since the connection's configuration is what is wrong. A
grant owned by one of the app's records, `CredentialSource::Grant`, is
resolved in the same caller from its owner's store and renewed there, a
`401` meaning `grant_revoked` (`Rejected::Grant`; "Calling with a grant"
above).

**A pooled HTTP client.** Natively
every request that leaves the process, a provider's call
(`fetch::NativeFetch`) and the runtime's own fetch (`fetch::Outward`),
goes through one client, `fetch::Client`, of which each worker has its
own (`supplies()` is called per worker): hyper's HTTP/1.1 client
connection (`hyper::client::conn::http1`) over tokio's sockets, its task
spawned on the worker's runtime, and rustls's connector made once from
Mozilla's roots. An answer read to its end gives its connection back to
a pool held in an `Rc` on the worker, keyed by the runtime driving it,
the scheme, the host and the port; the next call to that host takes the
newest one kept, at most `fetch::MOST_IDLE` (8) waiting per host, none
older than `fetch::IDLE` (30 seconds), looked at as connections are
taken and kept. A kept connection the server has closed since is let go
before anything is written on it (hyper's `ready` fails), and a request
one hands back unwritten (`try_send_request`) goes out on a fresh one,
so keeping connections never turns a call that never left into one that
may have acted; one whose answer says `Connection: close` is never kept.
A server may still close or reset a kept connection as a request reaches
it, after the request is written and before any answer: no client can
see that coming. The request goes out once more, on a
fresh connection, only when `provider::Request::repeatable` says it may
be sent again once it has left, which `Call::with_request` sets from the
call's `Repeat` (`Safe` or `Keyed`; `Outward`'s `GET`s always); a change
with no key is `NoAnswer`, as any call that may have acted.
Requests go out with hyper's title-cased header names, `Host` first and
no `Connection: close`. A call's timeout bounds the whole exchange: a
connection not made within it, or within five seconds, is `NotSent`, an
answer not whole within it `TimedOut`. Dropping a call's future, or a
streamed answer's body before its end, drops its connection, whose
drop aborts the connection's task and so closes its socket at once. A
streamed answer is hyper's body read frame by frame, each
waited for at most the call's timeout. A name is looked up with tokio's
`lookup_host`, the system's resolver on tokio's blocking pool, only when
a connection is opened, so the platform's own configuration
(`/etc/hosts`, a VPN's resolvers) counts and a kept connection asks for
none. `Outward` is the same client with a guard: HTTPS only, connected
only to the public addresses the name gave (`fetch::public`), its pool
apart from `NativeFetch`'s, no redirect followed (hyper's client follows
none), at most the bytes asked for. A test reaches a server on this
machine through `NativeFetch::trusting`, given a configuration that
trusts the test's authority, and through `Outward::reaching`.
*Rejected:* hyper-util's pooled
`legacy::Client`, whose pool sits behind a lock shared across threads,
the one kind §2.6 keeps off the request path, and whose connector must
be `Send`; reqwest, which wraps that client and brings its own
configuration of TLS and redirects to turn off; and a resolver of our
own or a resolver crate, which would read `resolv.conf` and skip the
platform's configuration, for a lookup a kept connection rarely makes.

**Fakes and the call log** (area 11;
area 13, "Fakes for integrations"). A package's fake is a capability,
`jadpo_runtime::fakes::ProviderFake`: each call of an operation a test
scripted takes its next scripted `Answer`, and any other call is
answered `Answer::Generated`, which the call's site turns into the
operation's generated default (`fakes::default_answer`: `fakes::generated`
walks the output's codec, trying values that keep its rules and reading
each back, then `fakes::enveloped` puts it where `output_at:` reads it)
and decodes as any wire answer; `Capability::source_of` tells the log a
scripted answer from a generated one (`Source::Scripted`,
`Source::Generated`, `Source::Sandbox`). A test's `fakes:` is checked by
`types::body::fakes` (each answer a value of the output type, one of the
operation's failures' codes or a `FakeCondition`) and lowered to a
statement per answer, `Callee::Fake`, before the test's first statement;
the interpreter runs it through `fakes::script`, which writes a value as
the provider sends it (`fakes::as_sent`) and hands it to the fake its host
gives for the connection (`Capability::script`). `jadpo test`'s runner
wraps each test's host in `capability::Faked` with one fake in every
connection the plan names (`Plan::provider_connections`), and after the run
reports a script the calls ran past or left answers in
(`fakes::Usage`; `test.fake_exhausted`, `test.fake_unused`). `jadpo dev`
puts one fake in front of every provider connection (chosen through
`Faked::choosing`), `jadpo_cli::dev_calls::DevProviders`: the
package driver for the operations the plan's `ConnectionPlan::sandbox`
(the connection's `development: { sandbox: }`) or `--sandbox` lets
through, the fake otherwise, answering what `jadpo calls script` left
in `build/dev/script/`. A host may keep a development call log
(`Host::call_log`, `call_log::CallLog`): a provider call's site hands it
each call as it ends, with the request as made but its headers and the
answer as sent or generated (`call_log::Seen`), and the request's id
(`Ctx::request_id`, which the HTTP component sets); only `jadpo dev`'s
host has one, writing `build/dev/calls.jsonl` for `jadpo calls`.

**A package's recordings** (area 11, "Provenance and
confirmation"): `recordings/<resource>.<operation>.json` in a package is
a package record (`jadpo_db::Record`), and the plan's dev and test
section carries each operation's text by its number
(`TestingPlan::operation_recordings`) and every recording of the app's
own integrations as a `RecordedPlan` (its operation planned whether or
not a connection calls it). `jadpo_runtime::recorded` keeps an
answer as a recording (`recorded::kept`: the path to `output_at:` and
the members the output type declares, each plain text or number a
placeholder naming its built-in type, `"{Text}"`, where a generated value
reads back; what the package's own encodings and decoders read kept as
sent, digits included) and fills one back (`recorded::filled`, from
`fakes::generated`). `recorded::check` reads a recording whole through
the package's functions at the call's site, a `RoundTrip` coder checking
each field's `encode:` gives back what its `decode:` read; it is
`recorded::run`, which `jadpo test` runs for each `RecordedPlan` as
a test of kind `recording` (`test.recording_undecodable`,
`test.round_trip_failed`), and the publishing bar counts as its
`decoders` row. `jadpo dev`'s fake answers an operation that has one
`Answer::Recorded` (`Source::Recording`), which the call's site fills
before decoding. `jadpo package record` calls the sandbox through
`Program::call_provider` on a `NativeHost` with the package driver, its
keyed call given a step outside an action (`Ctx::allow_standalone_calls`),
and keeps the answer the call log hands it.

**Asking a model** (area 21). The
checker reads `application { ai: }` and each `Driver.openai_compatible`
connection (`jadpo_check::ai`), and checks `ai.generate` in a body
(`types::body::generate`) as an outside call whose five conditions are
construction-style `RuleKey`s an `attempt` maps (`refused`, `malformed`,
`timed_out`, `over_budget`, `too_long`), lowered to `Callee::Generate`
with its options; the plan decodes its site to a
`jadpo_std::ai::GenerateSite` (the prompt's entry and fields, the answer
type's JSON-table number, and the type's schema from
`jadpo_check::ai::schema`, OpenAPI's `Wire` with `$defs`) and carries the
connection and models as `Plan::ai`. `jadpo_runtime::ai::generate`, which
both executors call, renders the prompt as `prompts.render` does, builds
OpenAI's Chat Completions request with the schema cut for a strict mode
(`ai::strict`) or added to the instructions (`ai::with_schema`), sends
each attempt through `outside::send` as a `Call` whose `attempt`
counts its repairs, reads the completion, decodes the content through the
answer's codec (`Codecs::read_member` for a wrapped one), and gives
`Done::Broke` for a condition, which the interpreter raises as a
construction's broken rule. A call takes `Ctx::next_step`, and its answer
is kept with a digest of its request (`Ctx::keep_reused`) for area 6's
rerun, or, after an action's first changing call, it is a step of the
record (`steps::step` with `changes: false`). The native host gives
`JsonHttp` for the model connection, built by the driver factory;
`ai::AiFake` is in its place in every test, scripted by
`Callee::AiFake` and read by `Callee::AiRequests` through
`Capability::requests`.

**Streaming a model's answer** (area 7, "Streaming a model's
answer"; area 21). `ai.stream` is checked in
`types::body::stream` (four conditions, `AiStream` an opaque built-in),
lowered to `Callee::Stream` and decoded to a `jadpo_std::ai::StreamSite`;
a route whose output is an `AiStream` (`routes::streams`) is planned with
`RoutePlan::stream` and no output codec. `jadpo_runtime::stream::stream`
sends the request through the one exchange, asked for as it comes
(`outside::Form::Streamed`: `Capability::stream`, which gives
`Streamed::Whole` or `Streamed::Coming`, a body read a `Chunk` at a time),
reads OpenAI's `chat.completion.chunk` events until the first piece, and
keeps the open answer on the invocation (`Ctx::keep_stream`), the
`AiStream` value naming its number; a rerun is given it back by step and
digest. Once the action commits, the HTTP component takes it into
`Response::stream`, an `EventStream` of `ServerEvent`s held to the call's
`timeout:` and the route's deadline on the host's monotonic clock, which
`Serving` attaches its host to. The native host sends it as a chunked body
fed by a task on the worker's thread, which stops when hyper drops the body
for a client that went away, and the Workers host as a `ReadableStream`
read as the client takes it; `NativeFetch::open` reads the provider's
answer as it comes on the worker's thread and closes its connection when
the body is dropped. `JsonHttp::stream` hands over a success's body as it comes;
`Fetch::open` defaults to the whole body. A route test reads every event
(`http::route_test`), giving `pieces` and `code`. The `ai` fake answers a
stream from its script in the driver's own form (`stream::faked`).

**WebSocket routes** (area 7, "WebSockets"; area 8, "A WebSocket stays
signed in"). The checker reads a `WEBSOCKET` entry in `routes::socket` into
a `RouteModel` with `method: Get` and `socket: true`, its `input:` and
`output:` each message's and its reply's, `None` for `Unit`, so the trie,
the overlap check, the record (`WEBSOCKET /path` with its `input` and
`output`), the acceptances and OpenAPI (`x-jadpo-websocket`, a `GET`
answering 101) read it as a route; `RoutePlan::socket` carries it to the
runtime. The protocol is
`jadpo_runtime::socket`, free of any host: the handshake
(`handshake`, `accept`, SHA-1 from `jadpo_value::hash`), what a message
reads as (`read`: `{"id", "data"}` or `{"type": "ping"}`), the request a
message becomes (`request`: the upgrade's headers less the handshake's,
`Idempotency-Key` its `id`, its `data` the body, `Request::socket` set to
`Socket::Message`), the frame a response becomes (`reply`) and the close
codes (`Close`). The HTTP component answers an upgrade in `route_request`
before anything else (426, 400, or 503 when the host found no place,
`Socket::Full`), then signs it in, limits it and reads its placeholders
as a `GET`'s, and answers 101 with `Response::socket` holding
`Socketed::Opened`, the route and the request each message is made from.
Each message then goes through `route_request` again: a write's
idempotency, its own sign-in (a cookie's `Origin` checked by
`identity::origin_holds` at the upgrade and each message), its rate limit
and its action; a refusal at sign-in carries the close it gives
(`Close::for_refusal`). `http::socket_check` is the minute's lookup, the
credential alone, under the route's deadline. The native host holds the
socket (`jadpo_host_native::socket`): hyper's upgrade hands the
connection to `hold`, a task on the worker's thread tracked with the
connection, which reads frames (`Reader`: the 64 KiB limit read from each
frame's head before its payload, masks, fragments and control frames),
runs one message at a time through the handler while it writes, queues
what it sends (`Outgoing`, past 1 MiB a 1013), runs `Handler::check` a
minute after the last lookup, closes after 90 seconds of silence, and on
the server's stop lets the running message finish and closes with 1001
within the drain. `Sockets` counts them across the workers, 10,000 at
most. A route test's `socket { }` is checked in `types::body::request`
and gives an opaque `TestSocket`; `.send` is `Callee::SocketSend`,
`http::socket_test` and `http::socket_send` in both executors, the second
making a message's request from the socket's record. `opened:` and
`closed:` are read as `run:` is, with `ArgRoot::SocketId` and
`ArgRoot::Close` for `socket_id` and `close`, typed `Builtin::SocketId`
(a meaning built on `Uuid`, held as `Value::Uuid` and kept in a `uuid`
column) and the built-in record `SocketClose`, into `RouteModel::opened`
and `closed`, and lowered to `RoutePlan::opened` and `closed`
(`SocketHook`). The upgrade gives the socket an id from `Ctx::new_id`
and keeps the caller it signed in (`Opened::caller`); the host runs
`opened:` before reading any message and `closed:` once `hold` has ended,
whatever ended it, each as a request marked `Socket::Opened` or
`Socket::Closed` whose body only the host writes
(`socket::hook_request`), answered through `Handler::hook` as the kept
caller (`Serving::hook`, `Ctx::admit`), so `closed:` runs for a credential
that has lapsed; `run_route` runs the hook's action through a route of
its own (`hook_route`). A route test's `socket { }` runs `opened:` as it
opens, and `.close()` (`Callee::SocketClose`, `http::socket_close`) runs
`closed:` with 1000. A socket the client only listens on, `subscribe:`
with no `input:`, `output:` or `run:`, is read by
`routes::socket::listening_route` into a `RouteModel` whose `run` is
`None` (`RouteModel::listens`), so every pass that reads a route's
action skips it, and lowered to `Run::Listens`, which `route_request`
answers with a 400 `invalid_request` failure frame for each message
holding `data`, the socket staying open; its `TestSocket` takes `Unit`
for its message, so `.send` is `semantic.request_invalid`.

**Channels** (area 12, "Channels"; area 9, "Who may subscribe to a
channel"). `type X = Channel { }` is `Base::Channel` in `channels/`;
`jadpo_check::channels` reads its `key:`, `message:` and `wire_name:`
(`ChannelFacts`, `channel.settings_invalid`, which a channel without a
key is in an app with a `tenant:`) and who may hear it
(`hearers`: a key's record's `read:` grants, or its line under the root
policy's `channels:`, `policy.channel_ungranted`). The flow analysis
walks a send as a store (`Walk::sent`): `Dest::channel`, its key's
entity and the record its key names, whose readers are who may subscribe
(`stores::channel_readers`), so the message and what decided the send
are held to them by `Walk::store` (`policy.output_field_unproved`,
`Walk::unsent`), a value read from a record whose reference is the key
moved to it by `Rel::Down`, and a parameter's part checked at each call
as a stored one is. `<Channel>.send` is
checked in `types::body::calls` (`channel.send_invalid`, actions only),
lowered to `Callee::ChannelSend`, an `EdgeKind::Sends` edge to the
channel's `Kind::Channel` node, and counted as a write: a `GET` that
sends is `route.run_kind`, and an action that sends keeps its message in
the store `sending_stores` names (`event.store_required` with none).
`subscribe:` is `RouteModel::subscribe`, lowered to the
`jadpo_std::channel::ChannelsPlan` on `EventsPlan::channels`: each
channel's key and how it is heard (`Hears::Record`, the key's record read
as the caller through a `ReadPlan`, or `Hears::Gate`), each socket
route's subscription, and the stores to listen on. Both executors run a
send as `Effect::Send`, which `Boundary::send` keeps until the boundary
seals: the seal writes each message as a `NOTIFY jadpo_channels` in the
action's own transaction (`channel::notify`, a `Notice`), so it goes only
if the transaction commits, and a frame past 7,999 bytes as a
`jadpo_channel_messages` row the notice names, which the tick deletes
after five minutes (`sweep_channel_messages`). D1 has no `NOTIFY`, so
there the seal writes nothing. On Workers each message is also handed to
its key's Durable Object once the action commits (`Host::channel_sent`,
from `Ctx::note_sent`; "WebSockets on Workers" below). The native host's
`channels::Hub` keeps, per worker, a `LISTEN` connection on each sending
store (`Postgres::listen`, read from `Connection::poll_message`) opened
as the worker starts and again a second after it drops (each `Heard` ends,
a 1013 `messages_missed`, and an upgrade waits on `Host::channels_heard`,
503 after five seconds), and hands each
notice to the sockets heard for its channel and key (`Hub::hear`, a
`Heard` the socket's `hold` drains into its `Outgoing`, a 1013 when that
is full). `http::may_hear` asks who may hear at the upgrade (403
`not_permitted`), at each message and in `socket_checked` each minute
(1008 `not_permitted`). In tests `Ctx::note_sent` keeps what committed:
`assert sent` is `Effect::Sent` and a test socket's `.received`
`Effect::Received`, the messages sent to its channel and key while it was
open. OpenAPI's `x-jadpo-websocket.channel` and the record's `channel`
line carry the message type, the permissions report's `## Channels`
(`policy::report::channel_rows`) who may hear each, and `jadpo client ts`
a `runtime.socket` per `WEBSOCKET` route.

**WebSockets on Workers** (area 7, "Where it runs"; chunk WS3). A
deployable whose plan serves a `WEBSOCKET` route
(`workers::holds_sockets`) has a Durable Object class, `JadpoSockets`,
which `workers::shim` exports from the Worker's shim, handing each of its
events (`fetch`, `webSocketMessage`, `webSocketClose`, `webSocketError`,
`alarm`) to the `socket_*` exports `deployable::worker_rs` writes, which
call `jadpo_host_workers::deployable::sockets`; `workers::wrangler` writes
its `durable_objects` binding, `JADPO_SOCKETS`, and the migration
`jadpo-sockets-1` that creates it SQLite-backed. The Worker's `read`
gives an upgrade `Socket::Room` when `env` has the binding, so
`route_request` answers it as natively, signed in, held to policy and
limited, with `Socketed::Opened`; `respond` then hands it over
(`sockets::hand_over`): the `Opened` as `socket::keep` writes it (its
route's path, the upgrade's headers, the caller with each `Value`
tagged by its variant in `socket::kept`, its id and what it hears), in base64 in the
`x-jadpo-socket` header, to the object `socket::object_name` names
(`channel <channel> <key>`, or `socket <id>` for a socket that hears
none) through `idFromName`, and the Worker answers with the object's
101. The object accepts the server end with `acceptWebSocket` (503 with
`Retry-After` when it throws, past 32,768), sets
`setWebSocketAutoResponse` for `{"type":"ping"}`, keeps a `Held` with the
socket in `serializeAttachment` (the kept `Opened`, when it last heard
from the client, when it last looked the caller up, and whether it has
ended; 400 when that won't fit 16 KiB, `sockets::fits`), runs `opened:`
and answers 101 with the client end. Each event runs through the
runtime's `Serving` on a host of its own, as an invocation does: a
message as `socket::read` and `socket::request` make it, `closed:` from
`webSocketClose` or `webSocketError` unless `Held::ended` says Jadpo
already ended it. `sockets::in_turn` chains each socket's work, by its
id, on a promise, so its `opened:`, messages, channel messages and
`closed:` run one at a time in order although the object takes the next
event while one waits on the network. The alarm (`sockets::due`,
`next_alarm`) closes each socket heard from nothing for 90 seconds,
counting `getWebSocketAutoResponseTimestamp`, with 1000 and runs
`Serving::check` for each a minute past its last lookup (1008), then sets
itself for the soonest that is due. `WorkersHost::channel_sent` groups
what committed by object (`sockets::deliver`) and posts each object's
frames to its `/send` in `waitUntil`, which sends them to each socket
it holds that hasn't ended, in that socket's turn; a Worker without the
binding, serving no `WEBSOCKET` route, hands them to none. The workerd tests
(`crates/jadpo-cli/tests/workers/sockets.rs`) run WS1's and WS2's
scenarios against the built Worker, its object on workerd's local disk.

**The WebSocket driver** (area 11, "The WebSocket driver"). The checker
reads each `driver: Driver.websocket` connection in
`websocket::socket_connections` (its address, `private_network:`, TLS,
credential and `protocol:`), which `receiving` reads as a queue whose
`id_at:` may be left out (an empty `QueuePlan::id_at`, each message then
taking a new id in `receiving::take`) and `published` as a device's
connection (`Reader::device`): `expires_after:` required, at most 24
hours, into `Target::Publish::expires_ms`, and a package's public event
taken, named by its text `wire_name:`. The plan carries it as
`ConnectionDriver::WebSocket` (`jadpo_std::websocket::WebSocketPlan`),
native only, and lists it among the readiness check's integrations. The
driver is `jadpo_drivers::websocket` (feature `websocket`): `Settings`,
the guard (`reachable`: this machine, then private or public addresses
only, never link-local, the host looked up through `Transport::resolve`
and connected to by address), the upgrade, `wire`'s frames and the
reconnecting, pinging and silence in `WebSocket::next`; it is the
`publishing` capability, which writes a delivery's body as one frame,
and the runtime's `sockets::Socket`. `jadpo_runtime::sockets::hold`, which
`Serving::hold_sockets` starts on a native server's first worker
(`Handler::hold`), takes `Database::hold`'s lock for each connection (on
PostgreSQL `pg_try_advisory_lock` on a connection of its own, checked
every five seconds), keeps each frame through `receiving::take` or
`park_binary`, logs `websocket.connected` and `websocket.closed`, and
every second while open runs the deliveries due through the connection
(`runner::sweep_through`, `outbox::DUE_THROUGH`). The runner fails a
delivery past `expires_ms` as `expired` and gives back, uncounted, one
whose capability is `elsewhere`, held by another worker or server.
`SocketStates`, shared by a server's workers, answers `/health/ready`.

**The MQTT driver** (area 11, "The MQTT driver"). The checker reads each
`driver: Driver.mqtt` connection in `mqtt::broker_connections` (its
address, `private_network:`, TLS, `client_id:`, credential and
`version:`). `receiving` reads its `topics:` (`receiving::topics`) into
one queue for each filter, `SourceModel::Mqtt`, the filter's levels read
by `jadpo_std::mqtt::levels` and checked for overlap with
`mqtt::overlap`, each `{name}` and `payload_field:` checked against every
event's fields; `published` reads its `topics:` (`published::topics`)
into `PublishedTopic`s, a broker being a device's connection for
`expires_after:`. Quoted keys are taken in `app.jadpo` only under a
broker's `topics:`. The plan carries it as `ConnectionDriver::Mqtt`
(`jadpo_std::mqtt::MqttPlan`, each publishing `TopicPlan` with the
members its events are written with) and each filter as
`QueueSource::Mqtt` (`FilterPlan`, with what each `{name}` level and the
payload give, and whether the contract sends each as text,
`jadpo_plan::mqtt::sent_as_text`). The driver is `jadpo_drivers::mqtt`
(feature `mqtt`): `wire`'s packets for MQTT 5 and 3.1.1, `Settings`, the
WebSocket driver's guard, connecting with a session expiry of an hour and
falling back to 3.1.1 unless `version:` pins one, Receive Maximum 10 and
a Maximum Packet Size of 1 MiB (3.1.1's larger packets read past), the
keep-alive and the 90-second silence, and the `publishing` capability,
which fills the topic and payload from the delivery's body, sends MQTT
5's user properties and message expiry, and ends at the broker's
acknowledgement; `mqtt::testing::Server` is the in-process broker the
tests use, sessions, retained messages and resends included.
`jadpo_runtime::brokers::hold`, started beside `sockets::hold` by
`Serving::hold_sockets`, takes the same lock, subscribes only when the
broker has no session or the filters in `jadpo_mqtt_sessions` changed,
keeps each message through `receiving::take_claimed` with its packet's
record in `jadpo_mqtt_packets` (`brokers::PACKET`, or `brokers::MARKED_REPEAT`
for a DUP-marked one, which keeps it only if its digest differs), parks
what can't be read with `receiving::park_as`, acknowledges after the
commit, and sends what is due every second. `BrokerStates` answers
`/health/ready`.

**The Matter connection and its fabric** (area 11, "Matter devices").
The checker reads the one `driver: Driver.matter` connection in
`matter::matter_connections` (`fabric:`, a `Matter.Fabric` setting,
`domains:`, `label:`, `interface:`, `wifi:`'s two settings, `thread:`'s
one; the keys later chunks build are `toolchain.not_built_yet`), refuses a
second (`connection.matter_repeated`) and one with no events store, puts the
`jadpo_matter_*` tables (`jadpo_std::system::MATTER`) in that store, lists
the connection in the network report as reaching `the local network`, and
refuses it on Workers in `deployables::target_problems`. The plan carries
it as `ConnectionDriver::Matter` (`jadpo_std::matter::MatterPlan`), native
only, among the readiness check's integrations. `jadpo-matter`, native
only, makes and reads a fabric on rs-matter's certificate, crypto and TLV
crates: `new_fabric` makes the root, intermediate and operational keys and
certificates and the group key, and `Fabric::from_setting` reads a setting
and checks it whole (roles, fabric ids, the chain's signatures, each key
against its certificate); the root key is a `RootKey`, written once as a
`0600` PKCS #8 file and never into the setting, and every key is zeroed
when dropped. A native server reads the fabric as it starts
(`jadpo_host_native::matter::fabric`) into one `MatterFabric` its workers
share, which is the runtime's `fabric::Controller` (`Host::matter`).
`jadpo_runtime::fabric::hold`, which `Serving::holding` starts on the
first worker beside `Serving::hold_sockets`, takes `Database::hold`'s lock on
`jadpo_std::matter::lock_key`, makes and reads the fabric's row and checks
the lock every `LOCK_CHECK_MS`, an answer later than `LOCK_ANSWER_MS`
counting as a lost lock. What the holder does is pieces of work
(`background::holding`): what the controller says happened, what an
operator asks and what each check finds, those about one device or pairing
in order and the rest beside each other (`crew`), and the deliveries of
the events they write in tasks of their own (`Lanes`), so nothing a device
or a subscriber does delays the check. The check also starts a controller
that stopped again, ends log entries left `sending`
(`commands::settle`), and finishes or puts back removals whose caller is
gone (`devices::Work::check`). While another server holds the lock,
`fabric::standby` answers every request but the health checks 503
`unavailable` and skips the tick, and `/health/ready` is `not_ready`.
`jadpo dev` runs the same, or an empty stand-in while no fabric is set;
`jadpo matter fabric show` asks the server over a socket of its own
(`jadpo_host_native::matter::listen`, on `control::Control::answering`).
All of that is behind `jadpo-host-native`'s `matter` feature, which `jadpo`
itself is built with and `jadpo build` turns on only for a deployable whose
plan keeps the connection; built without it, the host's `matter` module is
`matter_absent.rs`, which holds no fabric and stops a start whose plan does
keep one (`matter_unbuilt`).

**Device attestation and the trust store** (area 11, "Attestation" and
"The trust store"). `jadpo_matter::attestation::verify` takes what a
device answered (its certificates, attestation elements and signature,
with the session's challenge, the nonce sent, and its basic
information's vendor and product ids), the `TrustStore`, the
connection's `test_devices` and the time, and gives `Attested` or the
first `Refusal`, whose `reason()` is the pairing failure's. Certificates
are read twice, by rs-matter-cert's Matter profiles (`DacCert`,
`PaiCert`, `PaaCert`) and by RustCrypto's `x509-cert` (`x509::Cert`,
whose signed bytes must re-encode exactly), and the two must agree on
keys and key ids; signatures are P-256 ECDSA with SHA-256 through `p256`.
The certification declaration is rs-matter-cert's CMS reader, its
signature checked against the store's certification keys, then matched
by `attestation::matches` and again by rs-matter-cert's `validate`. The
store is two JSON files compiled in, `src/trust/production.json` and
`src/trust/test.json` (`trust_store::StoreFile`): each authority and
certification key as DER, checked again as it is read, and the revoked
serial numbers under each issuer's key id and name; `TrustStore::read`
refuses a production half sharing a key with the test half.
`jadpo_matter::dcl::make` turns a reading of the ledger (`DclRead`) into one
half, checking every revocation list's signer chain and signature,
naming one that can't be read or is past its `nextUpdate`, and keeping
every serial an earlier half had revoked. A list not read is kept with its
issuer's key id (`trust_store::Unread`), and one read past its `nextUpdate`
too, marked `out_of_date`, which `Authorities` passes over.
`Attested::unread` gives the others that may name a certificate of a device
that passed every check, by either
certificate's issuer or, with no key id, by vendor; the runtime logs them as
`matter.revocation_unknown` once the device is kept (`devices::paired`).
`Attested::certificates`, the issuer's key id and name and the serial number
of both certificates, is written as JSON to `jadpo_matter_devices`'s
`attested_by`, `NULL` for a simulated device and for one paired before the
column was added. `fabric::holding` asks about each of them before it starts
the controller (`devices::Work::recheck`), every time it has the lock, since
the store is read for the controller anyway and a device is a few lookups:
`Controller::revocations`, which is `TrustStore::revocation`, the same check
of both certificates against both halves, `Unknown` when a list not read may
name one or `attested_by` is `NULL` or doesn't read. A store that doesn't
read ends `holding`, logged as `matter.controller_failed` once for each
reason, and the lock is given up and tried for again. A revoked device's
`revoked_at` is set where it was `NULL`, and only that logs
`matter.device_revoked`; nothing sets it back. `commands::call` refuses by the
column, and `reports::WATCHED`, `LOCK` and `LEFT` pass such a row over, so a
server that has just lost the fabric keeps nothing either;
`Controller::is_revoked`, the node ids marked as the fabric was taken, is
asked again as a command goes out and as a device is subscribed to.
`devices::remove` asks neither;
`tools/release/matter_trust_store.py` does the reading, from the CSA's
ledger's REST API or the pinned connectedhomeip commit's test files, and
runs the `trust_store` example, and `--check`, the gate's release-group
step, says how old the production half is, offline, failing only on
release-please's pull request. The connection's `test_devices:` is
`MatterConnection::test_devices` and `MatterPlan::test_devices`, and the
access record's `matter <connection>` entry, compared for
`PolicyChange.matter_test_devices`.

**A device out of its box** (area 11, "Pairing a new device"). `wifi:` is
`MatterPlan::wifi`, two setting numbers, and `thread:` `MatterPlan::thread`,
one, read as the server starts into a `jadpo_matter::Wifi` and a
`jadpo_matter::ThreadDataset`, wiped when dropped and redacted in `Debug`.
`jadpo_std::matter::dataset` is the one reader of a dataset, for the checker's
test values, `jadpo config`, the server's start and the controller: it holds a
dataset to OpenThread's own rules (`ValidateTlvs`), allows the parts a device
can join without to be left out, and keeps every byte. It also makes one for
`--generate`, from randomness its caller gives it. Beside a pairing's steps
`bluetooth::Nearby` runs what they last asked of the radio: to look for the
code's discriminator, to talk to the device found, or to rest.
`bluetooth::Machine` is the system's: `bluez` over D-Bus in Rust on Linux
(rs-matter's `zbus` feature, no C library), `mac` through btleplug on a thread
with a Tokio runtime of its own, and `rig`, a TCP stand-in only tests name
(`Config::bluetooth`). Each gives a `Link`, two characteristics to write to and
hear, over which `bluetooth::carry` runs rs-matter's `Btp`; `bluetooth::Radio`
joins it to the controller's network beside its UDP socket, dropping at once
what is for a device no connection is open to, so one that takes nothing holds
up no other. BlueZ remembers devices, so `bluez` has it forget the new Matter
devices nothing uses before a search and the one it talked to after, and a
search finds only what it hears. `controller::joining` opens the PASE session
over it, asks what network the device needs, and gives it the credentials
(`Step::Joining`, which says which kind): a Wi-Fi network by its name, a Thread
one by its extended PAN ID. A device that joined and is found only at addresses
this machine has no route to fails saying so. On Linux `mdns::Mdns::run` runs
one of rs-matter's responders on each eligible interface, a question going out
on all of them. On a Mac `mdns::bonjour` browses with the system's Bonjour,
which lists devices that are gone and takes up to five seconds over each before
the next, so `mdns::asking` asks the network beside it on each eligible
interface, for a device by its name or for those ready to pair, from a port of
its own that the answers come back to (RFC 6762, section 6.7). The first answer
to a search is taken, one of Bonjour's only after half a second; the next search
for the same device prefers an answer other than the last, so a wrong one costs
a try.

Where `interface:` names an interface, `mdns::Mdns::place` holds each address
found to it, as a device is paired and each time a session is opened after
(`Node::over_ip`). One on the interface's own networks is tried. Any other IPv6
address, as a Thread device's behind a border router, is tried when the
machine's route to it leaves by the interface, which `route::leaves_by` asks of
the kernel (`RTM_GETROUTE` over netlink on Linux, `RTM_GET` on a routing socket
on a Mac). When the kernel doesn't say, it isn't tried.

**A border router's dataset** (area 11, "Through a border router on your
network"). `jadpo thread dataset fetch` (`jadpo_cli::thread`) is
`jadpo_matter::border_router`, behind the feature `border-router`, which
`jadpo` and the fuzz crate turn on and no deployable does
(`crate_graph.rs`). `find` looks for `_meshcop-e._udp`, which a border router
advertises while it shows a code: on Linux it asks on `mdns::socket` for each
eligible interface and reads the answers with the `domain` crate, on a Mac
through Bonjour. `dataset` opens the session and makes one request in it.
The session is a DTLS 1.2 client of one cipher suite,
`TLS_ECJPAKE_WITH_AES_128_CCM_8`, **hand-written** because the one pure Rust
crate found with the suite calls itself early, and Mbed TLS would bring CMake
and Clang to every build of `jadpo` (area 11's notes): `ecjpake` is the key exchange on RustCrypto's
`p256` and `sha2`, `dtls` the records, the handshake and the keys on `aes`,
`ccm` and `hmac`, `coap` the request (`MGMT_ACTIVE_GET`, a `POST` to `/c/ag`)
and its answer. `dtls::Client` does no I/O of its own, so the tests and the
fuzz target drive it without a network: against the reference handshake Mbed
TLS checks itself with, and against a border router of the tests' own that
does each thing wrong in turn (`crates/jadpo-matter/tests/border_router/`).
`tools/checks/border_router.py` runs the whole command against OpenThread's
own border agent: its POSIX daemon over a simulated radio, in a container
built from its pinned commit
(`tools/fixtures/openthread/Dockerfile`).

**A Thread radio of Jadpo's own** (area 11, "Through a radio of Jadpo's
own"). `jadpo-thread` runs OpenThread in-process over a dongle on its radio
co-processor firmware. OpenThread is C++, which the `openthread-sys` crate
carries and compiles with CMake, a C++ compiler and libclang, so it is
behind features no build turns on by default: `openthread` of
`jadpo-thread`, `radio` of `jadpo-host-native`, which `jadpo build` writes
into the manifest of a deployable whose connection names a radio, and
`radio` of `jadpo-cli`, on in the Release builds (`crate_graph.rs`). A host
without it has `radio_absent.rs`, and refuses a plan that names a radio
(`radio_unbuilt`). `jadpo_std::matter::OPENTHREAD_FLAGS` says how it is
compiled: `jadpo build` adds it to `CXXFLAGS`, and `.cargo/config.toml` sets
it here. One flag marks OpenThread's version text, by which `stack` refuses a
build the flags didn't reach.

`port` holds the serial device alone (`flock` and `TIOCEXCL`) and wipes each
frame it encoded once it is written or isn't, since one gives the radio its
keys, `hdlc` cuts its line into frames, and `probe::opened` asks it, at each speed, to reset and
say Spinel's version, its firmware's name and its capabilities; a device
that doesn't answer is asked what Silicon Labs' ASH and CPC and Texas
Instruments' ZNP each answer, to be refused by name (`Refusal`). `stack`
then runs OpenThread, whose state is one a process and no other thread may
touch, in one future on a thread named `jadpo-thread`, and tells its owner
what `Happened`; nothing of OpenThread's leaves it. `link` stands between
the two. The `openthread` crate unwraps an error its radio gives and doesn't
notice one that reset by itself, so `link::Guard` gives it none: it marks
the radio `Broken`, which ends the future, and `link::Line` watches for a
reset nobody asked for. OpenThread starts again over the same `kept::Kept`,
its settings in memory wiped as they go, as it would after a restart of its
own: its frame counters are stored ahead of those it has used, so none is
used twice under one key. A radio may count from nothing again as it takes
its keys, which the crate gives it after the counter, so the `Guard` gives
the counter once more after them. A new process keeps nothing and has a new
random address, with which the same counters make other nonces. The server
that holds the fabric starts and stops the radio with the controller
(`host-native`'s `radio.rs`), and what happens to it comes to the same
worker as `fabric::Happening::Radio`, for the log.

How the radio is now is a `Status` its thread keeps and `Radio::status`
reads: its state, its firmware, and its network's name, channel and PAN id.
`/health/ready` gives the state's one word (`Controller::radio`). `jadpo
thread` (`jadpo_cli::thread_radio`) asks `{"do": "thread"}` of the socket
`jadpo matter` uses, and never opens the serial device; the answer has the
status and how many Thread devices are reached which way, never which.
`matter.rs` counts them from the records and from what the controller says
at once, sending nothing (`Handle::on_radio`): each device on the radio's
network, and whether the session its next request would go on, or the way
one would be opened first, is through the radio. With no radio the command looks for
`_meshcop._udp` itself (`border_router::networks`). Between tries `stack`
looks at the device's name every two seconds without opening it, so one
plugged in again is taken up at once; `probe::look` does the same for a
server waiting as a standby (`Controller::radio_refused`), which logs what it
finds once each time it begins to wait.

`srp` is the network's registration server (RFC 9665), in Rust over the
`openthread` crate's UDP socket: a device's DNS Update read with `domain`,
its SIG(0) signature checked with `p256`, and what it said kept in a
`Registry` until its lease ends, as strictly as OpenThread's own server
reads one. An address it gives is left out while another key's lease holds
it, once four other names have it, or where it is Jadpo's own; with none left
the update is refused. That server isn't used: the crate has no safe calls for it, and
it would check strangers' signatures with the Mbed TLS OpenThread carries.
`advert` says in the network data that the server is here, unless another
is there, and takes it back as the app stops. The crate has no call for that
either, so `advert.rs` makes four of `openthread-sys`'s through
`OpenThread::with_instance`. It, and `given.rs` and `border/tun.rs`, below,
are the workspace's only files with `unsafe`, which the crate's own `[lints]`
denies elsewhere.

`border` is Jadpo as its Thread network's border router (`border_router:
true`, `MatterThread::border_router`), on Linux alone; it needs no
OpenThread, so the workspace's lint and tests build it. First its own
network interface. `border::open` reads the process's effective capabilities
and opens `/dev/net/tun`, giving every `Missing` thing at once, each with what was
found and its fix. `border/tun.rs` then makes the interface with the one
`ioctl` Linux has for that (`TUNSETIFF`), and `border/netlink.rs` sets its
MTU to 1,280, turns off the address the kernel would give it, and brings it
up. `host-native`'s `matter::border_router` opens it as a deployable starts,
after the fabric's settings are read, and the `MatterFabric` keeps it until
the process ends; nothing makes it persist, so the kernel removes it as its
descriptor closes, a killed process's too, and it is closed in the programs
the server starts. Linux keeps a process's capabilities for each thread, which
hands its own to the threads and programs it starts. So `deployable::start`
calls `border::keep_permissions` first, while the server has one thread. It
starts one thread that keeps them (`border/permitted.rs`), then gives up
`CAP_NET_ADMIN` and `CAP_NET_RAW` in the calling one, from every set and, with
`CAP_SETPCAP`, the bounding one, and starts async-io's thread, which is the
whole process's and would be the border router's otherwise. The interface and
the border router's own thread are then started from the one that kept them,
which ends. `jadpo dev` never opens an interface. Nothing reads or writes the descriptor: what
passes doesn't go by it. `stack` leaves that
interface's addresses out of the machine's own networks, by its number, or
`Prefixes` would refuse the network's own prefix; and `jadpo-matter`'s mDNS
leaves out every interface named `jadpo`. `jadpo build` asks
`jadpo_check::deployables::border_router_refused` before it fetches or
compiles anything. The network record's `border_router true` line, under the
connection, is compared for `NetworkChange.border_router`.

Then what is announced on the home's network. `BorderRouter::start` runs a
thread (`border/run.rs`), which the radio's thread tells what network there
is through a `Side`: Jadpo's own to announce, another border router's, or
none. It wakes for a message, a change of network or something due, and
every two seconds looks at the machine's interfaces.

- `nd` reads router solicitations and advertisements (RFC 4861) and writes
  Jadpo's, with RFC 4191's routes. `read` takes one only with a hop limit of
  255, from a link-local address, at most 2,048 bytes, and keeps eight
  ranges of it, eight that are on the link and eight `/64`s it leads to. `advertisement` has no argument for a router lifetime, so
  Jadpo's is always 0.
- `announce` decides: an `Announcer` is one link's, with no socket and no
  clock of its own, so its tests run hours in no time and the fuzz target
  `router` runs it over anything. It asks what routers there are three
  times, four seconds apart, before it says anything; gives a range only
  when none it heard works; says what changed three times, 16 seconds
  apart, and all of it every 154 to 206 seconds; and speaks at most once in
  three seconds. It keeps 16 routers. `Ranges::of` derives both ranges from
  the extended PAN ID. `leads_to` says whether a range another border router
  gives the Thread network is one a router here leads to, without which `run`
  gives `publish` no devices.
- `links` chooses the interface, from `getifaddrs` and the kernel's lists of
  routes.
- The socket is a raw ICMPv6 one, bound to the machine's link-local address
  there. It reads at most 32 messages before it pauses for 50 ms. `nix`
  gives the hop limit a message came with, which rustix has no safe call
  for.
- `netlink` gives Jadpo's own interface one address in the Thread network's
  range, a `/128`, and the home's interface one in
  the range Jadpo gives, with that range's own lifetimes: Linux doesn't
  hear its own advertisements, so without it the machine couldn't answer.
  The kernel answers neighbour discovery for both. A route to the Thread
  range by Jadpo's own interface has the kernel drop what `relay` takes. A
  second socket hears of each address the machine gains or loses. `run` reads
  them all again then, before `relay` takes another packet, and passes nothing
  while they can't be read. `relay` also asks the kernel for its route to each
  new host, 256 of them remembered until an address changes, and sends
  nothing to one that is local. The machine can gain an address between that
  and the packet's leaving, so `relay` also sends only to a host the kernel has
  heard from (`RTM_GETNEIGH`), which it asks about again each second. For any
  other it has the kernel look (`NTF_USE`), and holds what is to it for up to
  three seconds, three packets a host and 32 in all. An address nobody had is
  then never sent to as the machine gains it. One another machine had until
  seconds before can still be, by one packet.
- `publish` says which Matter devices are registered, over mDNS: a
  `Publisher` is one link's, again with no socket and no clock, which the
  fuzz target `publisher` runs. It asks for each name three times, 250 ms
  apart, before it says it, twice; leaves one that is another's; and gives up
  one that another asks for. `mdns` reads and writes its messages with
  `domain`, as `srp` does a registration's. `port` has its two sockets, bound
  to mDNS's group addresses on the one interface, so that what is sent to
  the machine alone goes to whatever else has the port.
- `gate` decides what passes between the two networks: a `Gate` takes a
  packet of either side's and says what to send, with no socket and no
  clock, which the fuzz target `forwarder` runs. It keeps the home's ranges
  it already passes between, three at most, as long as the machine has them. `packet` reads and writes
  IPv6, UDP and ICMPv6 whole and by their lengths, and refuses any other
  header; `nat64` keeps the sessions with hosts that have no IPv6. `relay`
  has the gate's sockets, open only while the Thread network has its range
  by Jadpo: a packet socket on the one interface with a filter in the
  kernel, a raw one held to that interface to send by, and one for each
  session, watched together by an epoll. `Side` has a queue of 64 packets
  each way between that thread and OpenThread's, where `stack` gives
  OpenThread one only while half its buffers are free, which leaves Jadpo's
  own messages room.

`given` puts the Thread network's range in its network data, which devices
make their addresses from, unless another border router's is there; the
crate has no call for that, so it makes three of `openthread-sys`'s, as
`advert` does, and three more for the routes to the home's own ranges and
to its hosts with no IPv6. It needs OpenThread's `border-router` and not
`border-routing`: OpenThread announces nothing and reads nothing of the
home's. `BorderRouter::doing` is what `jadpo thread` shows, as
`radio.border_router`, and each change comes to the log as the radio's own
do. As a server stops it calls `MatterFabric::stop_routing` before it
drains, so what was announced is taken back while the radio still runs.

`Mesh` is what the rest of Jadpo holds of the network: two bounded queues of
datagrams, what is registered now, and whether an address is reached through
the radio, which outlast a radio lost and found, and a controller started
again. `jadpo-matter`'s `mesh.rs` takes one as a trait, which `host-native`
gives it: it stands beside the UDP socket and Bluetooth in rs-matter's
`ChainedNetwork`, and gives each search rs-matter has under way the devices
registered, as mDNS gives those it finds, a little after it. `Mesh::is_own`
tells the addresses Jadpo publishes itself, which the controller, hearing
them over mDNS, leaves out of its ways over IP.

Without `openthread` the crate is Rust alone, which the workspace's lint and
tests and the fuzz targets `radio` and `registry` build.
`tools/checks/thread_radio.py` lints and tests the rest: processes that form
and join a network, each over `ot-rcp`, OpenThread's simulated radio, built
from the sources the crate carries, on a pseudo-terminal; radios that hang,
reset or send nonsense; and the virtual device paired onto Jadpo's network,
with an OpenThread of its own (`jadpo-thread`'s `testing`) that registers it
by OpenThread's client and carries its messages, commanded and reporting
through a radio that is lost and found, and shared with another machine's
controller, which pairs and commands it through Jadpo as the border router
(`host-native`'s `tests/radio.rs`);
and `jadpo thread` asked of a running `jadpo dev` as its radio comes and goes
(`jadpo-cli`'s `tests/thread_radio.rs`). The `jadpo` that needs goes to
`target/thread-radio/`, beside the one without a radio that other tests run,
and the two share cargo's build folder.

**Commands, reads and writes** (area 11, "Commands, reads and writes").
The checker reads `home.<cluster>.<call>` against the generated data
model (`types::body::clusters`) into a `jadpo_std::matter::ClusterCall`,
lowered to `Callee::MatterCall` with the record the endpoint was read from
as its subject, which policy counts as an update of that record
(`Fact::Commands`); a command marked repeatable in the model is safe to
send again, and any other is an unkeyed changing call.
`jadpo_runtime::commands::call` checks the endpoint against the device's
record and the caller against the record's update grant, takes a place in
the device's rate window, writes the log entry as `sending`, asks the
`fabric::Controller` (`jadpo_host_native::matter` turns the ask into
`jadpo_matter` TLV), writes the outcome and emits `Matter.CommandRecorded`;
a lost answer to a repeatable command is `unreachable`, to any other
`outcome_unknown`, and so is an outcome the log couldn't be given.
Before a command that isn't repeatable goes out, `Ctx::delivery_sending`
marks the delivery it runs for `sending`, in the store, as an unkeyed
send's is, so the sweep parks it when its worker is lost
(`outbox::RELEASE`, `runner::run_job`), and the call counts among those
that may have acted, so a run cut off or started again at a commit is
`outcome_unknown`. An answer's values are read against the model's types
and bounds (`commands::decode`), and a state holding one the
specification doesn't allow for an attribute the cluster must have is
none. Each tick deletes entries past the connection's
`audit:` retention (`commands::sweep`). A test's fabric is
`fabric::SimulatedFabric`, whose devices `make.Matter.Device` pairs and
whose answers the connection's fake scripts; `jadpo dev`'s simulated
devices are rows with no certificate, answered by
`background::simulated`, which keeps their attributes in the process.

**Reports** (area 11, "What devices report" and "Subscriptions"). The
checker reads a Matter connection's entry in `receiving:`
(`receiving::matter`) into `MatterPlan`'s `events` and its two intervals.
The server holding the fabric asks its controller to watch each paired
device (`background::reports::watch`, `fabric::Controller::watch`), and
`jadpo_matter::controller::subscriptions` keeps one task for each, on the
controller's thread: a subscription over the clusters listed that the
device has, its descriptor and its basic information, whose reports are
gathered whole before they are told, within the limits of
`controller::answers` and of its own, and told no sooner than
`min_interval:` after the last, the ones between put together; opened
again, with a new session, after a wait drawn from a second doubling to a
minute; and `Happening::Unreachable` once the interval the device granted
has passed with no report and it can't be reached. What waits for the
runtime is one report for each device, later ones merged into it
(`controller::happenings`). `Happening::Left` is a device that
said it was leaving this fabric and then refused a new session, or that
answers over an authenticated session that it doesn't hold it; one that
says so unsigned is only marked (`Controller::disowned`).
`reports::reported` locks the device's
row, passes over an endpoint or a cluster its record lacks and a value the
specification doesn't allow, compares each attribute with
`jadpo_matter_state` and writes the
state, the reachability and the events in one transaction, each event's
outbox id a version 8 UUID of the device, endpoint, cluster and data
version; `reports::described` rewrites the device's record. A write that
fails leaves the device to be watched afresh, so its whole state is
compared again. A simulated device's calls report through the same
`reports::reported` (`reports::simulated`). The rig,
`crates/jadpo-matter/examples/virtual_device.rs`, stands in for devices,
one out of its box among them, over the `rig` radio or a Linux Bluetooth
adapter: `crates/jadpo-cli/tests/matter_bluetooth.rs` pairs it over the
kernel's virtual controllers, ignored where there are none.

**Embeddings and recordings** (area 21). The checker reads `embedding_dimensions:` into
`ai::AiSettings` and checks `ai.embed` and `ai.embed_all`
(`types::body::embed`) as outside calls with three construction-style
conditions, lowered to `Callee::Embed` with the model, timeout and the
vector type's dimensions; the plan decodes the site to a
`jadpo_std::embed::EmbedSite` (the vector type's JSON-table number).
`jadpo_runtime::embed::embed` sends OpenAI's embeddings request through
`outside::send`, as `generate` sends its attempts, reads each vector through
the type's codec, and keeps the answer for a rerun and as a step as
`generate` does; on `Answer::Generated`, the `ai` fake's default, it makes
each vector from the text's SHA-256 and `Env::seed` (`embed::seeded`).
Recordings of a prompt's answer are records (`jadpo_db::is_prompt_recording`)
found by `jadpo_check::prompt_recordings` and planned as
`Plan::prompt_recordings`, in the dev and test section, each with the JSON-table numbers of the types
its prompt's `ai.generate` sites decode into; `recorded(...)` lowers to
`AiFakeAnswer::Recorded`, which the interpreter scripts with the answer
`prompt_recordings::answer` fills (area 11's `recorded::filled_value`),
and `jadpo test` runs `prompt_recordings::check_file` for each as a
`recording` test, listing stale ones as `Run::alerts`. A package's
`embed:` splits an `ai.embed_all` into requests of its `batch:`
(`embed::batches`), sent one after another under one `Retry::timed`
window, each answer placed among every text (`embed::placed`) and joined
(`embed::joined`), so the step, the rerun digest (every body, a line
each) and the budget's charge stay the call's own.

**Kept prompts and answers** (area 21, "Keeping prompts and answers").
`jadpo_check::ai_keep` reads `ai: { keep_content: }` into
`AiSettings::keep` and checks it once the rest reads (`keep_problems`);
`jadpo_std::system::AI_CONTENT` joins its store's schema, and the plan
carries `AiPlan::keep`. After an `ai.generate` call a model answered,
`jadpo_runtime::ai_keep::keep` writes one row with `KEEP`, its messages
and answer sealed with `Started::field_ring` under
`KEPT_MESSAGES_BOUND` and `KEPT_ANSWER_BOUND`, and the caller's record by
its principal's `id`. An `ai.stream` call seals its messages as it opens
(`ai_keep::pending`, drawing the answer's nonce then, since the rest runs
with no invocation) and its `stream::Reply` adds up the pieces it reads;
the reply writes the row (`Pending::write`) before its last event, or,
given up, through `Events::abandon`, with `partial` set. A stream is
given up by the native host's `pump` once the client has gone, by
`EventStream`'s drop in the host's deferred work (`waitUntil` on
Workers), and by `stream::abandon_left` for one its action opened and
never returned; `EventStream::next_on` puts the reply back when a read
is dropped unfinished, so a client leaving mid-read loses nothing. The
`partial` column (`SystemColumn::default`, `false`) is added `NOT NULL
DEFAULT false` to a table that already holds rows. The table is one of `purge::SIGN_IN_STATE`, so
erasure and retention delete it with the caller's sessions; the export
plan reads it as an `AiContent` part (`export::kept_part`, two
`Column::Sealed` columns and `partial`); `purge::reseals` re-seals both columns; the
tick deletes rows past `keep:` (`SchedulesPlan::ai_content`,
`ai_keep::OLD_CONTENT`); and `personal_held::kept_prompts` adds the
report's section. `crates/jadpo-cli/tests/kept_ai_calls.rs` runs it
through `jadpo test` and reads the rows erasure and the tick leave; its
tests run compiled in the gate's compiled step.

**Webhooks as events** (area 11). The
checker reads a provider's `webhooks:` into `connections::WebhookReach`
(checked by `packages`), a connection's `webhooks: { secret: }`, and each
event of a package with webhooks (`webhooks::package_events`: its
`wire_name:` and `occurred_at: Instant`), gathering every connection
given a secret into a `webhooks::WebhookModel`: its route under the
`webhooks` API's prefix, its scheme, the places of the event's id, type
and time, its store and its events by key. The plan holds each as a
`jadpo_std::provider::WebhookPlan` on `ProviderPlan::webhooks`, its events
numbered in the JSON table as every event is, and `jadpo_std::system::
RECEIVED_EVENTS` joins that store's schema. The runtime reads them from
the plan with the secrets the program started with (`Plan::webhooks`,
`provider::Credentials` in `Started`), and the
HTTP component answers a request at a webhook's path, an entry of the
route trie (§2.5, "The route trie"), with
`jadpo_runtime::webhooks::answer`, after its address's rate limit:
`webhooks::check` reads the scheme's signature (pure, over the raw body,
every candidate compared in constant time through
`jadpo_value::crypto::signed_by` and `same_secret`), the body is read
with the event's codec on the provider's wire (a `Coder` that runs the
built-in encodings and no package function), `occurred_at` set first,
and one read-committed transaction records the provider's id (`RECEIVE`,
`ON CONFLICT DO NOTHING`) and writes the outbox row and deliveries with
`outbox::write`, the deliveries deferred as an action's are. The tick
deletes ids received 30 days before (`OLD_RECEIVED`, the plan's
`SchedulesPlan::received`). Live tests in `crates/jadpo-cli/tests/webhooks.rs`.

**Webhook replies and handshakes** (area 11). `SignatureScheme` includes
`twilio`, `slack` and `sns`, and `WebhookPlan` has a `WebhookHandshake`; each `WebhookEvent` whose package
event names a `reply:` carries a `WebhookReply`, the answering action's
key (from `webhooks::WebhookModel::replies`, checked against the action's
signature) and the reply type's number in the JSON table. The checker
reads `reply:` as a setting of an `Event`, never a field
(`types::shape::REPLY`). In the runtime, `webhooks::check` stays pure for
every scheme but SNS's, whose `webhooks::sns::check` fetches the signing
certificate through the host's `Outbound` (`Host::outbound`; natively
`jadpo_host_native::fetch::Outward`: HTTPS only, public addresses only,
no redirect, through the pooled client) and keeps it per thread for a day, verified with
`jadpo_value::certificate::rsa_signed`. `webhooks::handshake` answers
Graph's validation before the signature, Slack's challenge and SNS's
confirmation after it, and `webhooks::replies::answer` claims the id in
`jadpo_received_events` (its `reply` column), runs the action as the
system and keeps its reply. A test reaches a server on its own machine in
AWS's place through `Outward::reaching`, built only with
`jadpo-host-native`'s `test-outbound` feature, given to the harness with
`Harness::outbound`.

**Replies in XML** (area 11). `webhooks: { reply_format: ReplyFormat.xml }`
(`connections::WebhookReach::reply_format`) gives each `WebhookReply` its
root element's name, `xml`; `jadpo_check::xml_replies::check` holds the
reply type to what XML can say and `stray` refuses `Wire.xml_text`
(`WireEncoding::XmlText`, the contract's on JSON) and an object's own
`wire_name:` where no XML reply reaches. `Codecs::write_xml`
(`jadpo_value::json`'s `xml` module) walks the same codecs as the JSON
writer, writing each single value through it, so spellings and built-in
encodings match, and escapes every value; a value XML can't carry is a
`FaultKind::Provider`, its claim given back. `jadpo_std::provider::xml_name`
is the name rule both use. Nothing reads XML. Live tests in
`crates/jadpo-cli/tests/webhook_replies.rs`.

**Quantities and money sent as bare numbers** (area 11). The checker
reads a provider field's `unit:` beside its `wire:`
(`types::shape::UNIT`, `WrittenCoding::Encoding`'s `unit`), holds it to
its quantity's own unit enum, and the graph's `FieldCoding::Encoding`
keeps the unit's name. `jadpo-plan` gives each `WireCoding::Encoding` a
`jadpo_std::provider::WireHeld`: `Quantity` with its kind and unit,
`Money` with its type's one currency, `Bool`, or `Own`, so
`jadpo_value::json`'s `wire` module, which turns the provider's JSON
into the contract's and back, reads `Wire.number` and `Wire.text` by
what the field holds: a quantity through `quantity::to_base` and back
through `quantity::shown_in`, money by its currency's exponent (more
places is `too_many_places`), a `Bool` from `1` and `0`. The field's
contract codec then checks its type's rules. A number is read from the
digits the document wrote (`Path::written_number`), never a float. Tests
in `crates/jadpo-cli/tests/provider_bare_numbers.rs`, the webhook's live.

**Publishing events outward** (area 12, "Where events travel"; area 16,
"Outgoing webhooks"). `jadpo_check::published` reads each connection
with `driver: Driver.webhook` (`webhook_connections`: `url:`, a `Url`
setting or a sendable address, and `secret:`, a secret setting) and
`application { publishing: }` (`publishing`: each connection's events,
a domain's `public` event or `AuditEntryRecorded` while an entity is
audited, with no file held, each named outside by its `wire_name:` or
`jadpo_std::publishing::default_type`, its key without the kind). The
plan's connections table holds the connection as
`ConnectionDriver::Webhook(WebhookTarget)`, and the events plan a
generated subscriber for each event and connection
(`jadpo_std::publishing::subscriber`, `publish <connection> <event key>`)
whose target is `Target::Publish`, with the subscriber defaults' retry
budget and no store, its record alone saying it was sent; an audited
entity's `HistoryPlan` lists the ones that hear `AuditEntryRecorded`, so
an entry is emitted when only publishing listens. `runner::attempt`
makes a `jadpo_runtime::publishing::Published` from the delivery: the
outbox row's id, the type, `jadpo_std::publishing::body` around the
payload written again with the event's codec (an audit entry's by
`audit::published_data`), and a new span of the event's trace; and sends
it as one keyed `publish` call through the seam, so a retry is safe and
an answer that may have acted is retried rather than parked. The driver,
`jadpo_drivers::webhook::Webhook`, built by the factory over the host's
`Fetch` and clock natively and on Workers, posts it signed as Standard
Webhooks signs (`publishing::signature`, the HMAC of
`<id>.<seconds>.<body>`) and classifies the answer: a `2xx` delivered;
`408`, `429`, a `5xx`, a request that never left or whose answer never
came, `unavailable`; a redirect, `401` or `403`, `misconfigured`; any other
refusal the failure `refused`. A test's host catches each event
(`test_run::Caught`), and `jadpo dev` logs it (`PublishLog`) and gives
the connection's settings stand-ins, so neither sends. The flow's walk
records an `emit` of a published event as an exit through each
connection (`Through::Published`), so personal data in it reaches the
personal-data report and needs `ErasureNotPossible`; a deployable that
runs subscribers reaches the connection (`Via::Publishing`) and keeps
each published event's codec. Each API's OpenAPI document carries
`x-jadpo-events` (`openapi::published_events`).

**Publishing to Cloudflare Queues** (area 12, "Publishing events
outward"; area 11, "The Cloudflare Queues driver"; chunk J5). A
`Driver.cloudflare_queues` connection `publishing:` names is read by
`receiving::cloudflare_queues` with no dead-letter queue
(`CloudflareQueueModel::dead_letter_queue` is `None`), and planned as
`ConnectionDriver::CloudflareQueueProducer(QueueProducer)`: its queue and
its producer binding, the connection's name in capitals
(`publishing::producer_binding`). `jadpo build` writes each into the
Wrangler file under `queues: { producers }`
(`publishing::wrangler_producers`), beside the consumers. The delivery
is the webhook's, `Target::Publish`; the factory builds
`jadpo_drivers::cloudflare_queues::Producer` over `Supplies::queues`,
which only the Workers host gives (`queues::WorkersQueues`, the Worker's
`env`): it sends `publishing::queue_message`, the body with the
delivery's `traceparent` as a member for a trusted app (chunk O9), through the binding's
`send(body, { contentType: "json" })`, bounded by the webhook's 15
seconds, and reads the result as `Value` when it settles,
`Misconfigured` without the binding, `Unavailable` when refused and
`TimedOut` unsettled. A test's host and `jadpo dev` catch it as any
published event (`connections::publishers`). Live under workerd in
`crates/jadpo-cli/tests/workers/publishing.rs`, the producer binding a
queue binding to the test's own Worker.

**Publishing through a package** (area 12, "Publishing events
outward"; area 11, "How a package provides a capability"; chunk J5b).
`jadpo_check::publish_mapping::mappings` reads each package's
`provides/publishing.jadpo` against its operation (`Mapped`: an event
part with its `Form`, a setting, a value, an object or a list's one
item), and `published::publishing` accepts a connection to a package
whose mapping reads, giving each setting as the connection does
(`Published::package`). The plan puts the mapping on the delivery's
target, `Target::Publish { package: Some(PackagePublish) }`, its
operation numbered as every provider operation is. The runner asks the
host's driver for the connection whether it `catches_published` (a
test's `Caught` and `jadpo dev`'s `PublishLog` do, so the connection is
left out of the package fakes, as a mail package's is); otherwise
`publishing::send_package` builds the input from the event, with
`event.message` as `jadpo_std::publishing::queue_message` and a `Bytes`
field given its Base64, reads it with the operation's codec and calls
it through `provider::call` with `CallSite::again`, which sends an
unkeyed operation as safe to repeat. The answer delivers it, and a
failure settles the delivery as a subscriber's call's does
(`outbox::after`). `jadpo package conform <package> publishing`
(`conform_suites::publishing`) runs its three cases against the local
fake. Live against a local SQS in
`crates/jadpo-cli/tests/publishing_packages.rs`, interpreted and as a
native deployable.

**Addresses customers register** (area 16, "Outgoing webhooks"; chunks
C1b and C1c). `jadpo_check::outgoing::webhooks` reads every entity whose
`webhooks:` lists events (`EntityModel::webhooks`), in name order, each
event read by `published::Reader` as `publishing:`'s are and given the
one field typed `<Entity>.id` that names its record
(`WebhookEvent::holder`); `Webhooks::of_event` gives each entity an event
goes to. The generated operations are `SessionOp::RegisterWebhook`,
`Webhooks` and `RemoveWebhook`, typed by
`types::body::identity::webhook_call` and lowered to
`Callee::Webhooks { entity, op }` (`Fact::Webhooks`), reaching that
entity's store (`stores::Reach::Addresses`) and its `update` or `read`
grant (`policy::reach`); `register_webhook`'s response is never kept for
a repeat (`unkept_responses`). The plan's
`jadpo_std::outgoing::WebhooksPlan`s (`EventsPlan::webhooks`, one an
entity) hold the statements of `jadpo_sql::outgoing`, gated by the
entity's grants as a service's keys are (`Planner::gated`), and those
without policy scoped to the entity's own records
(`jadpo_sql::outgoing::own`), since the entities of one store share its
`jadpo_webhook_addresses`: `register_webhook` first holds the record
`FOR NO KEY UPDATE` and counts its addresses, and each event has a
subscriber `webhooks <Entity> <event>` whose target is
`Target::Webhooks` naming the entity. Both executors reach
`jadpo_runtime::outgoing` through `http::webhooks`, given the entity
from the call's site: an address `address_problem` refuses is
`webhook_address_invalid`, an eleventh `webhook_addresses_full`, and a
kept one is sealed with `Started::field_ring` bound to
`jadpo_webhook_addresses.secret` and its `id`, the secret made from the
invocation's secret randomness. `runner::to_addresses` reads the
record's addresses (`outgoing::due`, skipping those in
`jadpo_webhook_sends`), opens each secret, signs the event as
`publishing::signature` does at the host's time, and sends one keyed
`post` of `outgoing::Outgoing` through the seam to
`jadpo_std::outgoing::CONNECTION`, so the secret never reaches the seam;
a `2xx` is kept as reached (`outgoing::reached`), and the delivery ends
as the first answer worth retrying, else the first refusal. The driver
factory builds `jadpo_drivers::webhook::Outgoing` for that connection
only over `Supplies::outward`, which a deployable's host alone gives:
natively `fetch::Outward`, whose `Fetch` refuses anything but HTTPS and
connects only to a public address the name resolves to at that
connection; on Workers `WorkersOutbound`'s, with
`global_fetch_strictly_public` in the generated Wrangler file. `jadpo
dev` logs it (`PublishLog`), a test's host catches it
(`Plan::publishing_connections`), and each entity's secrets are
re-sealed and counted with the sealed fields (`purge::reseals`). The
network report's row and `network.jadpo_record`'s host, one an entity,
come from `connections::Row::registered`.

**Bot checks** (area 16, "Bot protection"; chunk C5).
`jadpo_check::bot_check` reads `application { bot_check: }` and each
package's `provides/bot_check.jadpo`, and `model` resolves the mapping for
the connection; `jadpo_plan` makes it the route table's
`bot_check: Option<BotCheckPlan>` (each setting and the operation by
number) once a route checks, and sets `RoutePlan::bot_check` on routes with
`bot_check: true` and on the generated magic-link and data requests. The
runtime's HTTP component checks before dispatch in `run_route`, raced with
the deadline: `jadpo_runtime::bot_check::check` asks the host's driver for
the connection, and where it `checks_bots()`, the local driver of tests and
`jadpo dev` (`LocalBotChecks`, which a test's `fakes: { bot_check: }`
scripts through `calls::fake`), answers there; otherwise the package's
operation is called as `provider::call` calls any, its input built from the
token, `Ctx::client` and settings and read back through its codec, and the
verdict and score read from the answer. Both executors share it, the
compiled corpus's "bot checks" project proving the same records.
`jadpo package conform <package> bot_check` (`conform_suites::bot_check`,
chunk C5b) calls `bot_check::check` in a scratch app with a checked
route, against the local fake answering the package's recording with
the verdict and score put where the mapping reads them; Jadpo's Turnstile,
hCaptcha and reCAPTCHA packages, in `crates/jadpo-cli/tests/fixtures/packages/`,
pass it.

**Files and a file's run** (area 16; area 12, "How a file's run is kept"). The `files` capability's
first part is on the seam: `jadpo_runtime::files` sends a store's `put`
(a keyed call, its key `jadpo_std::files::key_for` made from the
invocation's randomness) and a ranged `read` through
`effects::call`, and gives the `File` (`files::file_value`, a record the
plan's JSON table writes as `jadpo_std::files::FILE_FIELDS`, kept in a
`jsonb` column as a `BatchRun` is) or `FileContents` (`read_whole`, at
most `WHOLE_READ_LIMIT`); a put's `storage_full` comes back as the call's
condition (`files::Done::Broke`), which the interpreter raises at its
site as a construction's broken rule. The checker reads a `File` field's
settings into `FieldModel::file`, and a store's call is `Callee::Files`.
Each write that sets a `File` field carries a `jadpo_std::write::FileCheck`
for it in `WritePlan::files` (the planner's `field_columns`, for a create,
a `set:`, a patch and `when_supplied:` alike), and the runtime's `write`
holds the value to it before the statement is sent
(`write::refused_file`: store, then type, then size), a mismatch the
fault `FaultKind::FileRefused`, classified `file_refused`, the
program's own (chunk B1).
Drivers: `jadpo_host_native::files::DiskStore`, one store over one
folder, which a native deployable keeps at its connection's `path:`
(`files::ServerDisk`, the `Disk` that `deployable_supplies` gives the
driver factory; `DiskStore::at` makes the folder `0700`, or refuses one
other users can write to, which the factory lists as `Why::Invalid`) and
`files::DiskFiles` keeps each of `jadpo dev`'s under `.jadpo/files/`,
with the floors the plan's `ConnectionDriver::Disk { floor }` gives;
and `files::MemoryFiles`, the fake `jadpo test`'s host and the Rust
tests give. On Unix `DiskStore` opens every folder and file relative to
the one above with `openat` and `O_NOFOLLOW` (through `rustix`, since
the workspace forbids `unsafe`), and reads `fstatvfs` for the floor,
held in millionths of the disk, which a put or a join checks against
its own bytes before it makes a folder. `jadpo_check::disk` checks a
store's keys, `path:` against `Project::folder` (the project's folder
with links resolved) and `free_space_floor:`; `jadpo_cli::stamp` lists
each deployable's reached disk stores as the manifest's `one_server`
(chunk B2).
A test's files (chunk B8): `fixture_file("<name>", store:)` is
`Callee::FixtureFile` (the store, the path below the test's domain's
`fixtures/files/`, its `FileType` from its name, its name), found as the
test is checked (`jadpo_check::types::body::files`, against
`Project::other_files`), and `jadpo_runtime::calls::fixture_file`, which
both executors call, has the store's `Capability::fixture` keep it:
`MemoryFiles` reads it from the project's folder `jadpo test` gives
(`Caught::fixtures_under`, from `Rerun::project`), only a regular file
inside it. `fakes: { <store>: unavailable }` or `storage_full` is a
`Callee::Fake` whose operation is `jadpo_std::files::WHOLE_STORE`;
`calls::fake` hands it to the store's `Capability::script`, and
`MemoryFiles` answers that connection's every call `unavailable`, or
every write `storage_full`, from then on. `jadpo files`
(`jadpo_cli::files`) builds a store's driver from the plan's connection,
`DiskStore::at`, `DiskFiles` for `--dev` or `S3Store` with the settings
the environment and `.env.local` give, and lists it through the
capability's `jadpo_std::files::KEYS`, a page of keys and sizes after a
key, which `MemoryFiles`, `DiskStore` (walking its shards in order) and
`S3Store` (`ListObjectsV2` with `start-after`) answer; `copy` puts a file
over 8 MB in pieces joined with `JOIN`.
Downloading a file (chunk B4, `jadpo_runtime::http::downloads`): a
`File` an `Output` holds is written as a `jadpo_std::files::FILE_LINK`
through the route table's codecs (`Codecs::sending_links`), the value
rewritten by `downloads::Linker` before writing for a route whose plan
says it holds one (`RoutePlan::links`) and for each failure's client
fields; a person's export writes its `File` fields through the link's
own codec. `GET /files/<store>/<link>` is answered ahead of the route
trie for a store whose driver gives a key
(`Capability::link_key`), the link signed with BLAKE3 under a key
derived from the store's own (`link-key` in its folder, made with
`linkat` so concurrent workers agree) and the store's name; a `File`'s
hash comes from its put or the join an export ends with. The bytes are
sent as a body of `stream::ServerEvent::Bytes` chunks, each a capability
`read` of a 64 KiB window on the host the stream is attached to, the
first read before the answer begins so a file gone is a 404. A route
test follows a link with `request { link: }`
(`body::Expr::Download`, `downloads::link_test`).
Uploading a file (chunk B5, `jadpo_runtime::http::uploads`): `Entity.field_upload()`
is a `Callee::Entity` whose operation `jadpo_std::files::upload_field` names
a `File` field, planned as `jadpo_std::files::UploadPlan` (`policy::uploads`,
the entity's `create` and `update` grants as a `Gate`), and signed with no
store call into a slot's `url` and `token` under a key derived from the
store's `link_key` apart from its downloads'. `PUT
/files/<store>/uploads/<token>` is answered ahead of the route trie, its
body a `Request::stream` the native host (`Handler::streams`) hands over
unread; counted, hashed and sniffed in the runtime (`jadpo_std::files::type_of`),
then written through `Capability::receive`'s `Receiving`. A `FileUpload` is a
`Value::Text`, its codec a `Text`'s; a write's `FileCheck` that finds one
calls `crate::files::attach`, one `STAT` capability call before the statement,
which `body::Expr::Write::attaches` makes an outside call to the checker
(`data.write_before_call`), and rewrites the input to the `File` it makes. A
route test sends one with `request { upload: }` (`body::Expr::Upload`,
`uploads::upload_test`).
A field over 100 MB gets a slot in parts: the token says `part_size`
(`jadpo_std::files::part_size_for`, 16 MiB, larger only past 10,000 parts),
`PUT /files/<store>/uploads/<token>/parts/<n>` goes through
`Capability::receive_part`, whose `Receiving` replaces any part of that
number, and `attach` sends the capability's `COMPLETE`, safe to repeat,
before its `STAT`: the disk driver joins the parts (`DiskStore::complete`) by
copying them in order into a temporary file linked into place. The disk
driver's `delete` takes an unjoined upload's parts with it, and
`UPLOAD_SLOT_FIELDS`' `omitted` places keep what doesn't apply to a slot out
of its JSON.
Deleting a file's bytes (chunk B3): `jadpo_check::data::held::counters`
gives each store of files the database whose entities' `File` fields
name it, which the schema gives `jadpo_std::system::FILES`
(`jadpo_files`: store, key, holders, since) and the plan carries as
`EventsPlan::files` (`FilesPlan`, also on `Started`); fields naming it
from a second database are `toolchain.not_built_yet`
(`counting_problems`). `jadpo_graph::migration::held_files` derives each
table's columns holding files (`jadpo_sql::table::Held`: a `File` column,
or a structured value's with `jadpo_graph::stored_json::files_within`,
where in its JSON each `File` is, however deep) while the store keeps
`jadpo_files`, and `migration_sql` writes, after the indexes, the
functions `jadpo_files_within` (which walks a value for its files) and
`jadpo_files_held` once, and again when a structured value's files are
counted, a `jadpo_files` trigger on each such table (`AFTER INSERT OR
UPDATE OF <columns> OR DELETE`, each `File` column's name or a
structured value's `{"column", "at", "types"}` as arguments) and a count
of the files rows already hold (`jadpo_sql::table::count_held_files`).
`held::counters` adds a database whose entities' structured fields hold a
`File` to every store of files' counters, since such a field names no
store. The function counts, across the row's columns, as many holders
more for a file the row now holds more often as it does, refusing a file
whose holders are `-1` (being deleted) or `-2` (gone), and as many fewer
for one it holds less often, clearing `since`, in key order. A file of a
store of files no `File` field names is taken out of what `RELEASED` and
`DUE` release, its row deleted (`UNMARK`). `files::put` records its file at none
(`KEEP_PUT`) before sending. A write that updates or deletes marks the
boundary (`Boundary::may_release`), and `boundary::seal` then runs
`files::RELEASED` in the transaction, marking each file held by none and
not yet seen as `-1` and adding a `jadpo.FileReleased` event for the
generated subscriber `files <store>` (`Target::Files`; its payload read
by `files::read_released`). `runner::attempt_delivery` sends that
subscriber's keyed `delete` through the seam, then `GONE` marks it `-2`.
`files::sweep`, on the tick where subscribers run, takes at most 100 due
files a store (`DUE`: held by none since a day ago, released by a commit
that left no event, or being deleted for a day), marks them and keeps
their events in one transaction. `MemoryFiles` and `DiskStore` answer
`delete` (`unlinkat` on the name under the key, then `fsync` of its
folder); a test's record keeps the bytes each store of files holds after
its rows (`test_run::Caught::files_kept`), so the compiled run is seen to
keep and delete the same bytes. A file helper's read
is `BatchOp::Read(RowFormat)`, planned as a `BatchPlan` whose `from` is
`BatchFrom::File` (the row type's JSON-table number and each field's
column) and whose store is `jadpo_check::types::file_run_stores`'s; the
runner's page for it (`batches::file`) reads the run's place in a
statement of its own (`PLACE`), reads the page's rows from the store
through the seam, a window at a time, decodes them (`jadpo_runtime::rows`
for CSV, TSV and JSON Lines; `Codecs::read_cells` and `read_value`), and
only then opens the page's transaction, holds the run to the same place
under its lock, and commits the items' writes, the problems and the next
place (byte, row and line) together. `Host::rows_per_batch` says how many
rows a batch holds: 100, two on `jadpo test`'s host, which cuts a query's
page to two items as well.

**An export's run** (area 12, "How an export's run is
kept"; area 16). A file helper's write is
`BatchOp::Write(RowFormat)`, its store lowered to the connection's name
as a text literal, planned as a `BatchPlan` over its query whose `each`
is `BatchEach::Row` (the inline function's body in the starting action's
body, its parameter's local and each local of the action it reads, by
`Body::outer_reads`, with the place of the value the run saved for it)
and whose `to` is a `FileWrite` (format, store, the row type's
JSON-table number and columns, and the places of `name:` and
`format:`). The runner's page for it (`batches::export`) reads the page
in a transaction that commits having written nothing, works out each
row through `Executor::row` (the interpreter's `Machine::row`, a frame
of the starting action holding only those locals), encodes the page
(`Codecs::write_cells` for CSV and TSV, `Codecs::write` for JSON), puts
it as a piece through `files::put_piece`, then commits the problems and
the next place (cursor, pieces, bytes, rows) in a second transaction
held to the place it read from; once every page is written,
`files::join` joins the pieces and `finished:` gets the `ExportSummary`.

**JSON lists, gzip and estimates** (area 12, "How a file's
run is kept" and "How a run is kept"; area 16;
area 19, "How a JSON file's list is read"). `json.read` given `each:` is
`BatchOp::Read(RowFormat::Json)`; its `items_at:` and any read's
`max_unpacked_size:` are written out, lower to text literals, and the
plan puts them in `FileRows` (`items_at`, `max_unpacked`), `items_at:`
in the run's shape too. `jadpo_runtime::rows::json::Walker` walks a
document pure, a window at a time, to the list (`Walked::Opened`), then
item by item and on to the document's end, holding only its frames and
the item in hand; `Opened` keeps the walk that opened the list and each
page starts a copy at its position (`Walker::at_item`), each item read by
`Codecs::read_value` as a JSON Lines line is. A file's text comes through
`batches::file::Source`: its stored bytes, or `Unpacking`, which feeds
`rows::gzip::Unpacker` (RFC 1952 members over miniz_oxide's inflate,
each header and trailer checked) the packed windows and serves the text
up to the limit, again from the start when a position is behind what it
holds. `jadpo_batch_runs.estimated_total` is written by `ADVANCE` (a
`NULL` keeps the last): a query's run's from `read::count`, its first
page's statement under `count(*)` with its limit `NULL`, behind a
savepoint; a file's from its items over how far into its text they end.

**Legacy encodings** (area 19, "A file in a legacy encoding"; chunk
L2b). A reader's `encoding:` is `READ_PARAMS`' last, a `TextEncoding`
saved with the run right after the file, its place `FileRows::encoding`
and its type in the run's shape. `batches::file::open` reads it from the
saved values and `rows::read_in` takes it when the file has no
byte-order mark; `rows::Encoding::Legacy` decodes a character at a time
through encoding_rs's decoder for the WHATWG encoding `rows::whatwg`
names, a byte at a time and without replacement, so a character a window
cuts waits for the next window and a byte the index doesn't map is
`RowFault::NotText`. Big5's four two-code-point sequences are
`Next::Two`, which the CSV reader and the JSON walker read as two
characters. Both executors reach it the same way, through the plan.
`batches.status` gives it, and the items done once finished. `jadpo
batches` reads the same rows through `batches::operator` (its list, a
run by its id's last digits, a page of problems), works the estimated
finish out from the run's rate between `started_at` and `stepped_at`,
and cancels with one statement that writes the cancel row and its
`jadpo_operator_actions` row (kind `batch_run`) together, only while the
run is `running` and no cancel is asked; `jadpo deliveries` lists the
runs as `Kind::Batch` items, a failed one until its `dismiss` log row.
`type.batch_order_updatable` is the checker's, at `from:`'s query
(`Body::batch_order`), declinable.

**The Workers host.** `jadpo-host-workers` is the
runtime's host on Cloudflare Workers, over wasm-bindgen 0.2.129, js-sys
and web-sys 0.3.106 and wasm-bindgen-futures 0.4.79 (the releases
tokio-postgres's `js` feature puts in the lock), with bindings
of Jadpo's own to what Workers gives a Worker beyond the Web platform
(`connect()` from `cloudflare:sockets`, `ctx.waitUntil`, and the globals
`fetch`, `setTimeout` and `crypto`), each bound with `catch`, so a
JavaScript exception comes back as an error rather than unwinding through
the module. It builds natively too, where the bindings compile but are
never called, so the workspace builds, lints and tests as one.

- **`WorkersHost`** is one invocation's `Host`, made from its `env` and
  `ctx`: the drivers the factory built over `supplies()`
  (`Target::Workers`, `WorkersTransport`, `WorkersFetch`, no disk), for
  each invocation, since a socket belongs to the request that opened it,
  built when it first reaches a connection, so one that reaches none (a
  readiness check answered from its last second's) builds none, and the
  connections that can't be built found once an isolate, at its start;
  randomness from `crypto.getRandomValues`, 65,536 bytes a
  call; the wall clock, `Date.now()`, and a monotonic clock made from it
  that never goes back past an earlier reading (Workers moves both on
  only while an invocation waits, never while it computes); timers on
  `setTimeout`, cleared when a wait is dropped, its promise then settled
  by hand, so nothing is left waiting on it; settings from
  the bindings, a text
  binding being a variable or a secret; `defer` through `ctx.waitUntil`;
  rate limits in Cloudflare's rate-limiting binding when the plan's store
  (`RouteTable::rate_limits`, `rate_limits: { store: }`) is one, each
  limit in the binding of its own the store names (`limit({ key })`, a
  refusal waiting the window's length), and in the isolate's memory, one
  table an isolate, while it can't be asked, the fallback area 16 allows,
  a binding that doesn't answer within 500 ms not waited
  for and each binding's fallback logged once an isolate as
  `rate_limits.fallback`; and Workers' budgets
  (`budget_for`): 30 seconds after a response
  and for work handed on, 15 minutes for the cron. Work handed on starts
  a fresh invocation of the Worker through the loopback `ctx.exports`
  gives its `JadpoHandOn` ("After the response on Workers"); a database needs the crate's `postgres`
  feature, so a deployable that keeps none links no driver for one; the
  passkey ceremonies are the runtime's `WebAuthn`, their challenges from
  `getRandomValues`.
- **`WorkersTransport`** opens every connection with `secureTransport:
  "starttls"`, since a driver says it will upgrade only once its
  conversation has begun, waits for it to open, and upgrades with
  `startTls()`, passing `expectedServerHostname` when the name to check
  isn't the one connected to. `startTls()` takes no authority of a
  connection's own, so `Trust::Authorities` is `InvalidInput`. Workers
  opens the upgraded socket at once and checks the certificate as the
  first bytes go out, telling JavaScript only that the socket broke, so a
  failure before anything has gone through over TLS is `InvalidData`, as
  a check that fails is natively; a driver that judges a failed check
  only by the upgrade's own answer (PostgreSQL's) learns it
  at its first write instead, which PostgreSQL's driver keeps
  ("PostgreSQL through Hyperdrive", above). A stream reads and
  writes through one reader and one writer for its socket's life, each
  taken at its first read or write and released only to upgrade it,
  between them (one of each for every read and write costs about half of
  workerd's time on a booking), and closes its socket when dropped; a
  Unix socket is `Unsupported`. **A connection ends within the invocation
  that opened it:** workerd never
  settles a promise of an invocation that has ended, and whatever waits
  on one is kept for the isolate's life. So the transport counts the
  tasks it starts for its connections (`Tasks`), and an invocation's
  `WorkersHost`, once dropped (after its response, with the work that
  left, or with the answer it streams), keeps the invocation through
  `waitUntil` until they have ended: dropping its drivers is what starts
  each connection's goodbye. Shutting a stream down closes its writable
  side after the driver's goodbye (PostgreSQL's `Terminate`), then, with
  a read still waiting, the socket, waiting for that read to settle. An
  invocation therefore lasts a round trip past its host. *Rejected:*
  closing without the goodbye, which ends it sooner but leaves the server
  or Hyperdrive a connection broken off; and holding the invocation from
  a connection's start, which keeps it alive while a streamed answer's
  host lives, so a client going away doesn't end the model's call. A
  connection left waiting keeps some 20 KB of the module's memory for the
  isolate's life. **No connection outlives its invocation**, PostgreSQL's
  or Redis's: an isolate serves many, but Workers ties what does I/O to
  the request that opened it. `connect()` is
  [refused in global scope](https://developers.cloudflare.com/workers/runtime-apis/tcp-sockets/),
  and a socket one request opened throws "Cannot perform I/O on behalf of
  a different request" when another uses it (workerd's
  `io/io-context.c++`; held by
  `a_socket_one_request_opened_is_refused_to_the_next`). What PostgreSQL
  keeps between requests is Hyperdrive's: it answers a new client's
  start-up near the Worker and lends it a connection already open to the
  database, and Cloudflare says to
  [make a client in each handler](https://developers.cloudflare.com/hyperdrive/concepts/connection-lifecycle/).
  Redis has nothing of the kind, so an invocation that counts or caches
  there opens a connection to the server itself. *Rejected:* a pool in
  the isolate, which the platform refuses; and a Durable Object holding
  the connections, which sends every statement through one more place,
  one thread for all that share it, to do what Hyperdrive already does.
- **`WorkersFetch`** sends through `fetch()` with `redirect: "manual"`,
  so a `3xx` is an answer, races the whole exchange (or a streamed
  answer's head, then each piece) against a timer, and when the timer
  wins aborts the request through its `AbortController`'s signal, so its
  connection is let go while the invocation carries on; it reads at most
  `MOST_ANSWER`. Workers' `fetch()` rejects with the same `TypeError`
  whether or not the request left, so every rejection is `NoAnswer`, a
  call that may have acted: a keyed or safe call is sent again, a change
  with no key never twice. Natively a refused connection is `NotSent`.
- **`WorkersOutbound`**, the runtime's own fetch, sends a `GET` over HTTPS
  only, never to an address written as one that isn't public
  (`jadpo_runtime::public_address`, the native guard's check, in the
  runtime so both ask one question) nor to `localhost`, follows no
  redirect and reads at most the bytes asked for. A name isn't looked up
  first, since a Worker has no resolver; on Cloudflare's network each name
  tried that resolves to a private address (`10.0.0.1.nip.io`,
  `192.168.1.1.nip.io`, `172.16.0.1.nip.io`, `127.0.0.1.nip.io`,
  `169.254.169.254.nip.io`, `localtest.me`) answered 530, error 1016, over both
  schemes, not reaching it (2026-11-04, from LHR).

Every Workers test runs on this machine under the pinned workerd, with
no Cloudflare account and no network past the machine; only a real
deploy needs an account. Proved under workerd, Cloudflare's
own Workers runtime (`crates/jadpo-host-workers/tests/workerd.rs`): a probe Worker
(`examples/probe.rs`) built for wasm32 by the test, bound by wasm-bindgen's
library (`wasm-bindgen-cli-support` at the lock's release, so nothing is
downloaded and no command-line tool has to match the crate), with a module
of Jadpo's own that instantiates it once per isolate, and run by workerd
1.20261023.1, pinned in `tools/fixtures/workers/package-lock.json` and installed
there by `npm ci --ignore-scripts` the first time a test needs it (never
globally; `JADPO_WORKERD` names another), against servers the test starts
on this machine: an echo over TCP, the same behind TLS signed by an
authority workerd's network is told to trust and by one it isn't, and
HTTP. Its tests cover randomness, the clocks and the timer,
bindings, budgets, TCP, TLS checked for the name and refused for another
name and another authority, a Unix socket and a connection's own
authority refused, a request's method, headers and body sent and its
answer read, no redirect followed, a call past its timeout ended then and
its connection let go within 1.5 seconds while the probe goes on for two
more (without the abort it is held until the invocation ends), a streamed answer read piece by piece and
stopped at a piece's timeout the same way, the outbound guard, work run
after the response through `waitUntil`, rate limits kept across an
isolate's requests, a connection's task run (one still running when its
host is dropped ending after the answer), the drivers built only once a
connection is reached, and the factory's supplies; and one registers a
passkey made by the test
authenticator and signs in with it twice, keeping what the same
ceremonies keep natively of the same device's passkey, an answer from
another site and a counter gone back refused.
The gate runs them as a step of its `wasm32` group, in cargo's lane since
the test builds the probe; `compiler tests` leaves them out. *Rejected:*
workers-rs, whose `Socket::start_tls` unwraps (a panic aborts the
instance) and takes no options, whose event macros need its build tool's
shim, and whose `worker-build` downloads esbuild, binaryen and
wasm-bindgen, unpinned, as it builds; Node with Workers' APIs stood in
for, which tests the stand-in; and wasmtime, which runs no JavaScript.

**What differs on Workers.**

- No threads, no timers between requests, no disk: delivery runs in
  `waitUntil`, and the minute cron calls `schedules::tick`, which runs
  the schedules due and sweeps each store's outbox,
  each within the budget the host gives it (30 seconds after a response,
  15 minutes for the cron; `Host::budget_ms`), and what one leaves goes on
  in a fresh invocation (`Host::hand_on`), a request to the Worker itself
  through `ctx.exports` to its own `JadpoHandOn`.
- PostgreSQL goes through Hyperdrive over `connect()` sockets with
  tokio-postgres, as in workers-rs's
  [example](https://raw.githubusercontent.com/cloudflare/workers-rs/main/examples/tokio-postgres/src/lib.rs),
  one connection per request, its address the binding's and reached
  without TLS ("PostgreSQL through Hyperdrive", above).
  Hyperdrive
  [pools by transaction and caches reads](https://developers.cloudflare.com/hyperdrive/concepts/how-hyperdrive-works/)
  without invalidating them on writes, so Jadpo requires its caching off
  (reads are current, area 6), uses unnamed statements (`query_typed`),
  keeps no session state outside a transaction and takes leases with rows,
  never advisory locks. Rows reach the module as wire bytes rather than
  JavaScript values (§2.11 has what that costs against Bun).
- Six connections waiting for their answer's head at once per
  invocation
  ([limits](https://developers.cloudflare.com/workers/platform/limits/)),
  counted by the runtime across database, providers, SMTP and its own
  fetches, the work left in `waitUntil` included ("Six connections an
  invocation", above).
- A panic aborts the instance, so runtime crates deny `unwrap`, `expect`
  and `panic!` by lint, and faults are values; the crate-graph test holds
  every shared and runtime crate to the lint and to clippy's
  `indexing_slicing`, `unreachable` and `unimplemented`.
- `wasm32-unknown-unknown` with wasm-bindgen; Cloudflare documents no
  component-model support and only experimental WASI. Each deployable links only the drivers it reaches, which keeps
  start-up inside the one-second limit.
- Application and runtime are one trusted module, the "trusted
  first-party" mode.

### 2.7 Tests and the gate

**Specification examples become tests.** An area's `fragment` blocks
become `check` blocks as it is built; `check` blocks are compiled by
`jadpo`. An `expect=rule.id` block must give exactly
one diagnostic, with that rule, as `jadpo check --json` reports it, and exit
1 (0 for a warning); it is followed by a ` ```text output ` block holding the
exact plain output, compared byte for byte and rewritten by
`language_docs.py --bless`, so each `## Errors` entry shows the
compiler's real output. A page of a built area owns exactly the rules
whose catalogue entry names its area, and each needs a `check` block.
Projects with `test`
declarations also run under `jadpo test --json` and are exported to
`build/spec-corpus/` for the differential run: a `check` project with
tests must pass them, and one marked `expect=test.<code>` must fail
exactly one test with that code and show `jadpo test`'s plain output,
both with `--seed 1`. Each project runs `jadpo test --json` once, and only
one that shows a failure also runs the plain command for its output
block; `language_docs.py --export-corpus` writes each project and its
`test.json`, and `build/` is not committed.

**Command examples.** An error only a command raises is shown by a
` ```sh run ` block, whose lines `language_docs.py` runs with `sh -e` in a
fresh copy of its project (the `check` blocks with its `project=`), with
this checkout's `jadpo` first on `PATH`, `JADPO_PLAIN`, an empty `HOME`,
a fixed `SOURCE_DATE_EPOCH` and no other variable of the machine's. What
they print, stdout and stderr in the order written, is compared with the
` ```text output ` block after it once the project's folder is printed as
`.`, `HOME` as `~` and a run's duration, and the clock time in `jadpo
dev`'s `started` header, are dropped; `expect=<rule>` needs
that rule's diagnostic and no other and a failing exit, and `tty` runs it
in a pseudo-terminal, typing `typed=<value>` and Enter at the first prompt
once the terminal stops echoing (docs/writing.md, "How an error page
reads"). `database` puts a new, empty database's `postgresql://` URL in
`DATABASE_URL`: `jadpo-test-server`, started the first time a block asks
and kept for the run, creates one for each line it reads, on the server
`JADPO_TEST_DATABASE_URL` names or a disposable one (the PostgreSQL
harness below); under `JADPO_SKIP_POSTGRES` the block is reported as
skipped. As root, a block with a `chmod` line is refused rather than
run, since root ignores the permissions it takes away and the block
would pass wrongly.

**Teaching examples** (decision "Examples teach every feature"). Each project in `examples/` (a folder holding `app.jadpo`),
and the golden todo (`benchmarks/golden-todo/`), is copied to a temporary
folder by `tools/docs/examples.py`, which fails unless `jadpo check --json`
reports no diagnostics at all, `jadpo fmt --check` passes, `jadpo
suggest --json` finds nothing in a teaching example (each finding taken,
or ignored with its reason in the example's
`ignored_suggestions.jadpo_record`), and `jadpo test --json --seed 1`
runs at least one test with every test passing; each
project also needs its own `README.md`, and each teaching example a line in
`examples/README.md`.
`--export-corpus` writes each project and its `test.json` to
`build/spec-corpus/examples/<project>/`, beside the pages' projects, and
the determinism test and format idempotence cover the examples too. The
coverage test (`crates/jadpo-check/tests/examples.rs`) loads each project,
reads its parse trees, graph and typed bodies, and names any built
feature no example uses. The features come from the compiler's own tables
(the grammar's node kinds, graph node and edge kinds by status and area,
type bases, constraints, input field settings, failure members and
declarable kinds, the copying lines, the operation table and the enums its
operations take, the generated namespaces' built members, the layout's
root files and folders) and from exhaustive matches over the typed body;
an exemption names a feature that can't appear in runnable code yet, with
its reason, and fails once an example uses that feature. By default a
built feature no example uses is printed as a `note:` under the step and
the step passes; `python3 tools/verify.py --require-examples`
(`JADPO_REQUIRE_EXAMPLES=1` for the test alone) fails on it, and so does
a CI run started by hand with `require-examples` ticked. Everything else
about the examples always blocks: each still checks, formats, passes
its tests and its README's Try-next edits, and the coverage test's own
lists (exemptions, built features) must stay in step with the compiler.

**Proof holes.** Compiled code never checks a construction
the checker proved follows its type's rules, so a hole in a proof would
pass an invalid value silently. `Program::with_proof_checks` checks every
proven construction again as it runs (`Type(value)`, an object literal's
fields, a list written into a type with lengths) and turns a broken rule
into a defect; `crates/jadpo-interp/tests/proofs.rs` runs every project of
the specification corpus that checks clean that way, its tests as written
and every callable whose parameters are numbers, text, UUIDs or flags, or
lists and sets of them, with values its types allow at and near the edges
of their rules
(`Program::probe_arguments`), and fails on any defect. The gate runs it as
its own step.

**PostgreSQL harness.** `JADPO_TEST_DATABASE_URL`, or a disposable server
from the local tools (`initdb`, `pg_ctl`) on a Unix socket with `fsync`
off. `jadpo_test::postgres::Server` finds the tools on
`PATH`, then where `pg_config --bindir` says, then in the newest of the
usual installs (Postgres.app, `/usr/lib/postgresql/*` on Debian and
Ubuntu, Homebrew's `postgresql@*`, `/usr/local/pgsql`), and fails saying
how to get a server when there is none. It makes a cluster in a new
temporary folder (user `jadpo`, trust authentication, UTF-8, C locale),
listening only on a socket in that folder with durability off and 300
connections, and stops it and removes the folder when dropped or, failing
that, once the process that started it ends.
`Server::start_on_tcp` starts one listening on `127.0.0.1` too, at a free
port, offering TLS when given a certificate and key as PEM. The driver's live tests
(`crates/jadpo-test/tests/postgres.rs`) share one server per process and
create a database each; `JADPO_SKIP_POSTGRES=1` skips them, as the
quick gate's `compiler tests` step does, and the `live PostgreSQL` step runs
them. Migrations build one template per migration digest; per-test copies
(`CREATE DATABASE … TEMPLATE`) are prepared in the background (area 13).
In `jadpo_test::database` the server is started the first time a test uses a store and kept for the
process; each store's template is named after the digest of its
migrations' names and digests (`jadpo_tpl_<store>_<digest>`), built under
a name of its own and renamed, so processes sharing a server, at once or
one after another, build it once and never see half of one. Four worker
threads keep copies ready, four beyond those tests hold but never more
than the run's action tests can use. A copy a test gives back is put back
as the template has it, with its tables truncated (all but
`jadpo_migrations`) and its sequences restarted, and used again; a
template whose migrations left rows in a table or moved a sequence can't
be put back that way, so its used copies are dropped instead, sixteen at
a time or when the run ends, since every drop waits for a checkpoint of
the whole server. When a run ends its copies are not dropped but left,
emptied, under `jadpo_free_<template hash>_…` names, and a later run on
the same server (a later `jadpo test`, or the next test binary) takes one
by renaming it to a name of its own before it makes a new one. A copy its
test never gave back is left the same way. Every
database a process creates is named with a tag of its own (its
start time, and a digest of that and its id), so names never collide and
say how old they are. On a server that outlives the run, the first store a
process uses starts a sweep in the background (`jadpo_test::leftovers`),
one process at a time: it drops emptied copies made, and templates last
used, over a day ago, and anything else of a run's after a week, unless
somebody is connected to it. Beyond 256 emptied copies, and 256
templates, those unused longest go however new they are, for up to five
seconds a sweep, but for a template used in the last two hours, which a
process may still be copying. A template's last use is in its database
comment, since its name is a digest. A name with no time in it, as an
older Jadpo gave, is left alone, but for a template, whose day starts
when a sweep first sees it. A test whose database couldn't be
made faults at the store operation with the reason. `--keep-failed` keeps
a failed test's copy and names it in the report (`data: kept as …`).
Reusing emptied copies makes each further copy cost milliseconds rather
than a `CREATE DATABASE`. Copies are made only for action
tests in a project with tables, and a test that never uses a store starts
nothing.

**One server per gate run.** `tools/verify.py` starts
`jadpo-test-server` (a binary of `jadpo-test` that starts the disposable
server above, prints its admin URL and keeps it until its input closes),
beside the steps that don't need it, and gives every step that uses
PostgreSQL that URL as `JADPO_TEST_DATABASE_URL`: the live steps and, in
the full profile, the language pages and the teaching examples. So no test
binary and no `jadpo test` call starts a server of its own, and the live
steps run at once rather than taking turns. When `JADPO_TEST_DATABASE_URL`
is already set (CI) that server is used instead. Under `--profile quick`
nothing starts PostgreSQL: the pages and `tools/docs/examples.py` get
`JADPO_SKIP_POSTGRES=1`, check and format a project with migrations as
usual, and print `skipped: jadpo test for …` instead of running its
tests, which the gate shows under the step.

**No live test skips unseen.** Every Rust test with a live
PostgreSQL part asks one helper whether it runs, `jadpo_test::live()`
(`crates/jadpo-test/src/live.rs`), and the gate finds those test files by
that call: each gets the run's server, in a step of the `POSTGRES` table
in `tools/verify.py` or, if the table leaves it out, a step of its own, so
no list can be forgotten. `JADPO_SKIP_POSTGRES=1` skips a live part with a
`skipped:` line; the full profile's `compiler tests` step also sets
`JADPO_REQUIRE_LIVE=1`, so a live test that reaches it, one the gate failed
to give a server, fails rather than skipping. A server too old for one
test (Postgres.app's pgvector 0.7.0 for a nearest query) is
`jadpo_test::skip_for_version`: skipped and shown under its step on a
developer's machine. Under CI (`CI` set) both panic, and any step whose
output has a `skipped:` line fails, since CI's image has every extension
and version the tests need. `tools/verify.py` checks these promises
itself before it runs (`self_test`). A test whose subject isn't a
timeout gives each call seconds, not milliseconds, since under a loaded
gate a short timeout sends a call again into a fake's unscripted answer:
`provider_wire`'s connections wait 5 s, and `quick`, whose timeout is the
subject, 1 s against answers held 1.5 s.

**Teaching examples and pages with migrations.** A teaching example
commits its migrations like any project. A language page's `check`
project can carry `migrate=<purpose>` on a block: once the blocks up to it
are written, `tools/docs/language_docs.py` runs `jadpo migrate new <purpose>`
with `SOURCE_DATE_EPOCH` fixed per step (the reproducible-builds variable,
which `jadpo migrate new` names folders by), so a page shows projects with
migrations without holding their generated files.

**Example-name ban.** `tools/checks/example_names.py` extracts every declared name
from the language pages' code blocks and from `examples/` each time it
runs, minus the committed allowlist of generic words
(`tools/checks/example-identifiers-allowed.txt`: `id`, `status`); the extracted
lists are never committed, and `--list` prints them. The gate
fails if a banned name appears in any case style as an identifier or string
in `crates/*/src/`. An example entity whose name is an allowed word (`Order`,
`Session`) is banned as a type name instead, and may not stand
as a name in a string literal without spaces (`"Order"`), the sign of
special-casing, while the word stays usable in identifiers and prose.
That holds for every example type, not only entities, except the few the language itself also names
(`tools/checks/example-type-names-allowed.txt`), and the standard library's Jadpo
stubs and names list are scanned too. Tests, including inline
`#[cfg(test)] mod` blocks (the attribute itself, not a comment mentioning
it), may use them.

**The roadmap covers what isn't built** (decided by Richard, who accepted
Claude's recommendation, 2026-12-01). `tools/checks/roadmap_coverage.py`,
in the `docs` group with its tests, reads each area page's "What is built"
table, the first table under that heading, as the status page and the
primer do. Every row whose status starts Not built or Partly built must be
named by an open chunk of `docs/roadmap.md`, a list item starting `[ ]`
and its bold id, on the `Rows:` line that ends it: `area <n>, "<the start
of the row's first cell>"`, more rows of one area as more quoted starts,
entries separated by `;`. Backticks, links and line breaks are ignored,
and a start names the row it matches whole or the one row it begins. It
also fails when an open chunk names a row that says Built, a row its table
lacks, a start two rows share, or an area with no table, so a chunk that
finishes a row takes it off its `Rows:` as the row turns Built. Each
failure names the page, the row, what the row says is missing and the
entry to add. Coverage is by row, not by each thing a row lists: a row
several chunks build is named by each, and stays Partly built, saying what
is left, until the last of them. *Rejected:* matching a chunk's area
sections to the rows, since a section and a row don't map one to one and a
renamed heading would pass unseen; a marker on the area pages, which say
only what is true of the language now, never which chunk builds it.

| What | `tools/verify.py` runs |
|---|---|
| Code | `cargo fmt --check`, `clippy -D warnings`, `cargo test`, the dependency test, the name ban, docs `check` blocks, format idempotence over every example, wasm32 build of the runtime crates |
| Tests | `jadpo test` over the spec corpus; a watch-mode latency test with a ceiling of the 1-second target plus a CI allowance; the teaching examples checked, formatted and tested, and the coverage test; every proved construction in the corpus checked again as it runs |
| Live PostgreSQL (`--profile quick` skips it, and starts no server) | The driver, the test database and `jadpo migrate apply` and `status`; queries, writes, conflicts, counters, lifecycles and transitions through `jadpo test`; a concurrent change forced from a second connection; purge through its entry point; retention on the tick; a person's erasure, through `jadpo test` and in the rows it leaves. A golden SQL file per query and write shape (`crates/jadpo-plan/tests/sql/`) holds the statements for review |
| Compiled | The differential run, the `compiled` group; the Workers host's probe under workerd, in the `wasm32` group; a teaching example built for Workers by `jadpo build` and served by workerd against the run's PostgreSQL over `connect()`, in the `wasm32` group |
| Golden todo | Every golden contract case interpreted and on native (`compiled`) and on compiled workerd (`wasm32`), plus verifier negative controls (`lint`); the strong TypeScript implementation's static and integration checks and its shared contract on Node, Bun and workerd in `tests` |

**The golden todo's contract.** `benchmarks/contract/run.py` runs the 44
cases of `benchmarks/golden-todo/acceptance-v0.2.json` interpreted, on
generated native code and on generated Wasm under workerd, built by this
checkout's own compiler and runtime, against the gate's shared PostgreSQL
server. The interpreted and native targets share one controller binary:
with `GOLDEN_EXECUTOR=interpreted` it loads the project and runs the
interpreter's program instead of the generated one, through the same
runtime, host and requests, and reads its settings as a deployable does,
refusing to start on a missing or invalid one (`jadpo dev`'s stand-ins
for unset provider settings, area 11, are a development convenience and
not what CONFIG-001 asks of a start). Its
private host controls supply clocks, provisioned signed credentials, SQL
fixtures and deterministic provider responses; raw malformed inputs still
cross the production request decoder. `record::Recorded` observes
physical SQL calls, transaction starts reported separately, and the
harness classifies each statement once as principal authority,
credential authority, business, runtime or transaction. A missing target,
control or failed case fails visibly; completion needs all 44 on all three
targets, no case filter and fresh source-stamped builds, and a preview
against another checkout never counts. Interpreted and native run in one
step of the `compiled` group and workerd in `wasm32`, sharing compiled-test caches under
`target/jadpo-compiled/golden-todo`. The fixture that intercepts public
hosts is not evidence about production DNS or TLS filtering.

**Strong TypeScript golden verification.** The full profile's
`tests` group runs `benchmarks/golden-todo/typescript/adapter/verify.py` once.
It holds an OS file lock across `npm ci --ignore-scripts --no-audit --no-fund`,
type-aware lint, typecheck, formatting, verifier controls, Vitest and the shared
contract. The lock covers execution as well as installation, since a second
`npm ci` removes the first run's dependencies. The runtime declarations are
`.node-version` and `.bun-version`; CI installs those exact versions. Vitest
uses two workers; the cold type-aware ESLint rejection control has a 15-second
tool-startup allowance, independent of application request and fetch deadlines.

The private runner uses `JADPO_TEST_DATABASE_URL` from the gate, creates
randomly named databases, applies the Drizzle migrations, and drops only its
own databases even when migration or testing fails. Standalone runs instead
own a disposable PostgreSQL 16 cluster on `127.0.0.1`. Child shutdown and
transaction cleanup are awaited. Controls exercise real process lock
exclusion and release after failure, failed-migration cleanup with an unrelated
database retained, and continued shared-server availability.

The shared 44-case registry is loaded from this checkout by default. Every
case crosses raw HTTP through the production Node adapter and `Bun.serve`;
private controls invoke production authentication, application and jobs code,
with actual PostgreSQL and injected issuer/mail transports. SQL observation
records physical statements and transaction boundaries. Missing sources,
runtimes or controls fail visible obligations. A full successful run using the
same checkout may report `completeContract: true`; an explicit different
checkout always reports a preview. Reports identify both revisions, dirty
states, runtime versions and before/after source, schema, migration, lock and
contract fingerprints. These results describe the exercised contract, not an
independent review or comparative performance measurement.

**How the gate runs.** `tools/verify.py` builds the workspace
and every test binary once (`cargo test --workspace --no-run`, which also
builds `jadpo` and `jadpo-test-server`), starts the run's PostgreSQL
server (above), then runs the steps concurrently: each test binary
straight from that build, from its package's folder, a processor's worth
at a time; the Python checks beside them, given that `jadpo` through
`JADPO_BIN` and checking their projects concurrently; cargo's own steps
(clippy and the wasm32 build) one after another (there is no
documentation-test step: no crate has a documentation example); and
the watch-mode latency test last, alone, since it measures time. Each
crate's integration tests are one binary (`autotests = false`, one `[[test]]` called `integration`, and `tests/main.rs` declaring
each test file as a module, which the crate-graph test checks, so no file
is left out), so the workspace links eleven integration binaries rather
than fifty-odd; jadpo-runtime has one more, `route_allocations` (its own
folder under `tests/`), with no harness, so the counting
allocator it installs sees no other test's work; a named step runs its test files by name
filter (`proofs::`), fails if a filter matches no test, and `compiler
tests` skips those files, so no test runs twice. Each step prints `ok` or
`FAILED` as it finishes, then the failures' output with a command that
reruns each failing binary or file (`cargo test -p jadpo-cli --test
integration queries::`). `--profile quick` leaves out the live PostgreSQL
steps and the wasm32 build and skips `jadpo test` for projects with
migrations, so it starts no PostgreSQL. The live PostgreSQL steps,
twenty-odd processes of `jadpo-cli`'s integration binary, run their
tests on two threads each (`RUST_TEST_THREADS`, from the core count and
the binaries run at once), so together they keep about two per core;
every other binary keeps libtest's default, since `compiler tests` is the
longest step and mostly waits on the processes its tests start, and
capping it as well makes the whole gate slower. The gate finds what cargo built, and the wasm32
examples, where cargo says they are, so `CARGO_TARGET_DIR` holds.
`--group lint|docs|tests|live|compiled|deployables|wasm32|release` runs one
CI job's share (a run
whose steps need fewer packages' tests than the workspace's builds only
those: `--group compiled` builds `jadpo-cli`'s, and `jadpo-test`'s when
it starts the server), and
`--require-examples` makes the coverage test fail on a feature no
example uses (above).

**The differential run.** The compiled step (§2.5,
"Compiled code") is the gate's `compiled` group, a step of its own using
the run's server: every project of the corpus that checks compiled as
modules of one crate, one rustc invocation in the dev profile, every
test run interpreted and compiled with the same records, every route's
typed entry reading a seeded set of requests and writing a set of values
as the codec walk does (§2.5's "A typed per-route entry"),
the paths each test's bodies took compared with the rest of its record,
and 40 fuzzed function bodies from seed 1 compared the same way (§2.5,
"Differential test"), and its counts shown under the step. A longer
fuzzed run is `python3 tools/verify.py --group compiled --fuzz <bodies>
--fuzz-seed <seed>` (`JADPO_FUZZ_BODIES` and `JADPO_FUZZ_SEED`), which
names the seed and the body of any difference it finds. It builds the compiler a second time, into the
harness's own target folder, so CI runs it as a job of its own,
`compiled`, rather than inside `tests`, where it would share a four-core
runner with every other step; its budget is its job's timeout. The
projects the step writes into `target/tmp/` are removed before the cache is saved,
since the cache action takes their `tests` folders for cargo's own and
fails on each. Locally, `python3 tools/verify.py` runs every group,
this one among them, since a change that breaks compiled code costs less
to find before its pull request than after; it is the longest step.
`--profile quick` leaves it out, as it leaves out every live step, and
`--group compiled` runs it alone, as CI does. Area 7's `todos` and
teaching example 23's route tests inside workerd (§2.6, "Route tests on
workerd") share the step's test file but are a step of the `wasm32`
group, skipped by this one, since the `wasm32` job builds the runtime
crates for wasm32 already.

**CI.** GitHub Actions on Linux runs the gate's eight groups as parallel
jobs, each with the pinned toolchain and a cargo cache, and the gate
refuses to run if one of its groups has no job: `lint`
(formatting, clippy, the name ban, the editor grammar), `docs` (the pages
and the teaching examples), `tests` (every test but the live PostgreSQL
steps), `live` (those steps, running at once on one PostgreSQL container
named by `JADPO_TEST_DATABASE_URL`), `compiled` (the differential run
above), `deployables` (the golden todo's cases interpreted and native, and
a released `jadpo` building outside the checkout), `wasm32` (the runtime crates for wasm32, their checks under Node, the
Workers host, a Workers deployable and the route tests under workerd,
which its tests install into `tools/fixtures/workers/` with `npm ci` the runner's
Node provides) and `release` (the next release rehearsed:
`tools/release/rehearsal.py` copies the checkout, moves it to the next
minor version as release-please would, brings the lock files into step
as `release-please.yml` does, then builds `jadpo` with `--locked` and runs
the docs check and the teaching examples without PostgreSQL, reusing the
build folder's dependencies; [documentation](documentation.md),
"Versions and releases"); `docs`, `tests`, `live`, `compiled`, `deployables`
and `wasm32` each build and start their own container from `tools/fixtures/postgres/Dockerfile`, PostgreSQL 16
with pgvector, PostGIS and TimescaleDB (Apache edition, preloaded) at
pinned versions (area 21, "Without pgvector"), while the toolchain
installs. `tests` builds a second image in the background,
`tools/fixtures/openthread/Dockerfile`, OpenThread's border router at a pinned
commit, for the check of `jadpo thread dataset fetch` against it, which needs
Linux and says it was skipped elsewhere. It also compiles OpenThread for
`tools/checks/thread_radio.py`, which says it was skipped on a machine
without CMake and libclang. A local run's disposable server comes from the machine's own
PostgreSQL tools, which need pgvector for the vector tests and PostGIS
for the geography tests (Postgres.app ships both); it preloads
TimescaleDB where it is installed beside them, and the time-series tests
and examples are skipped, saying so, where it isn't. The harness's workspace is kept under
`target/`, so the `compiled` job's cache keeps the registry crates built
in its target folder as well as the workspace's: the cache action keeps
every registry crate's build in each target folder it finds there. `live`
reads the `tests` job's cache and `deployables` the `compiled` job's, since
a cache of their own would pass the 10 GB GitHub keeps. The
`supported-language` job needs all of them and passes only when each did; it
is the check branch protection requires, on a pull request and again on
what the merge queue would make of `main`. release-please's own pull
request, rewritten at every merge, runs only `lint`, `docs` and `release`
until it is queued, when every job runs. `main` itself runs them only when
a change gives the build caches new keys, since the queue tested that very
commit, and builds from nothing there: a cache restored, added to and saved
again only grows, until GitHub drops the others to keep to its 10 GB. Beside
the gate, the
`commit-type` workflow checks a pull request's Conventional Commit title
against what it changes, rerunning alone when the title is edited, and
release-please's and dist's workflows make releases
([documentation](documentation.md), "Versions and releases"). Benchmarks
(§2.11) are a separate command, not the gate.

### 2.8 Determinism and the build stamp

- **Same source, same bytes** in `build/`: no hash-map order in output,
  project-relative paths, no timestamps, per-build numbering in source
  order. A gate test checks each corpus project twice and compares.
- **The build id digests inputs, not the binary:** the deployable's
  program as compiled from what it reaches (its Rust and its plan's bytes,
  with its name, its declaration and its stores' migrations; §2.6, "A
  deployable compiled from what it reaches"), the compiler version, the
  target and the lock (area 18). The id is `b_` and the first twelve hex
  digits of a SHA-256 over them, so two deployables of one app never share
  an id. `jadpo check` writes each deployable's target and build id, with
  the commit and whether the tree was modified, in the manifest. `jadpo
  incident` therefore needs only `check` of the stamped commit with the
  stamped compiler, not rustc, fetching that release when it isn't the
  one running: it keeps each commit's build ids, placed declarations and
  decoded paths in `build/incident/<commit>.json` (chunks E0e and E4),
  taken again only by the compiler that kept them: this binary (its
  version, size and modification time), or the fetched release.
- **Toolchain pinning.** Each Jadpo release pins one Rust toolchain and
  ships the runtime crates' `Cargo.lock`. `jadpo build` writes a
  `rust-toolchain.toml` into the generated crate, builds `--locked` and
  offline with `--remap-path-prefix` and a fixed `SOURCE_DATE_EPOCH`
  ([reproducible Rust](https://reproducible-builds.org/docs/rust/)), and
  binds a Workers module with wasm-bindgen's own library at the release
  Jadpo's lock holds, never `worker-build`, which downloads wasm-bindgen,
  binaryen and esbuild, unpinned, as it builds. No `wasm-opt` pass runs.
  Bit-identical binaries are a goal, not checked yet, and not a
  dependency of incidents.
- **What a released `jadpo` builds with** (area 14, "A native
  deployable", and its design notes, "Building outside this checkout"). Nothing
  is read from where `jadpo` was compiled. jadpo-cli's build script packs
  the shared and runtime layers' crates (each `Cargo.toml`, without the
  sections only its own tests read, and its `src/`), with a workspace
  manifest of their own, into the binary, deflated and named by its
  digest; `runtime_source::written` writes them into
  `jadpo/runtime/<version>-<copy>/` of the cache, leaving a file whose
  bytes are unchanged alone, so cargo's fingerprints keep, and the lock
  and toolchain file are constants. Unless `CARGO` names a cargo (cargo
  sets it for what it runs, and `tools/verify.py` sets it to the one on
  its `PATH`, which `rust-toolchain.toml` pins, for the test binaries and
  tools it runs), the cargo is `toolchain::ensure`'s: `rustc`, `cargo` and the host's `rust-std`, and
  wasm32's once a Worker is built, each fetched once into
  `jadpo/toolchains/<version>-<host>/` from
  `dist/channel-rust-<version>.toml`'s `.tar.gz` (Rust's own dist server,
  or `JADPO_RUST_DIST_SERVER`'s). The manifest's SHA-256 is pinned for
  the default server (`toolchain::MANIFEST_SHA256`, held by a test to the
  release `rust-toolchain.toml` names) and read from the `.sha256` beside
  it on another; each archive is hashed as it downloads and checked
  against the manifest before it is unpacked, through the runtime's gzip
  reader, each component's files placed as rustup places them, none
  outside the folder; `.jadpo/<package>-<target>` marks a component
  unpacked whole, and the folder's lock is held throughout. cargo runs
  with `RUSTC`, `PATH` and `CARGO_HOME` (the environment's, else
  `jadpo/cargo/`) pointing there, and the toolchain's `lib/` on the
  library path (`DYLD_FALLBACK_LIBRARY_PATH` on macOS, `LD_LIBRARY_PATH`
  elsewhere), as rustup sets it, since the `rust-lld` that links a
  Worker finds LLVM's library only through it. `deployable::build` tries `cargo update
  --workspace` and `cargo fetch --locked` for the host's target (and
  wasm32's) offline first, and only when either fails runs it online,
  announcing `Fetching the runtime's crates` and counting what cargo
  downloads, each crate checked against the lock's checksum; the build
  itself stays offline. Before the online update it runs `cargo metadata
  --no-deps --offline`, so a cargo that can't read the workspace fails as
  `toolchain.build_failed`, and only what cargo then can't do online is
  `cargo::Failed::Fetch`, `toolchain.fetch_failed` (proved in
  `crates/jadpo-cli/tests/build.rs`, against a registry nothing answers
  at and a cargo that reads nothing). Proved (`crates/jadpo-cli/tests/released.rs`, a
  step of the gate's `compiled` group): the built `jadpo` copied out of
  the checkout and run with no Rust on `PATH`, no `CARGO` or
  `CARGO_HOME` and an empty home and cache, against a stand-in dist
  server (the gate's own pinned toolchain packed as a release, with its
  manifest and `.sha256`) and a stand-in crates.io (a sparse registry of
  the lock's crates from the gate's cargo cache, put in crates.io's place
  by a `.cargo/config.toml` above the projects), both on the loopback
  address, each project a copy of the golden todo: built natively as it
  is written, it fetches the host's toolchain and the crates, names no
  path of the checkout and runs; built for Workers, with the rate-limit
  store and deployable area 16's "Rate limits on Workers" gives a Worker,
  it fetches wasm32's library alone and writes its module, shim and
  Wrangler file; a second build fetches nothing and says nothing of
  fetching. jadpo-cli's own tests check the carried crates are the
  layers' and nothing else, an archive or manifest whose digest is wrong
  is refused with nothing installed, and a name leaving the folder or an
  archive cut short is refused.
- **The stamp** (build id, commit, modified flag, compiler version,
  deployable, target) is a constant in the binary and on every log event
  (§2.6, "A native deployable").

### 2.9 Risks

| Risk | Guard |
|---|---|
| Interpreter and compiled code diverge | One plan, one runtime, codecs from the same type plans, the differential run |
| The runtime grows without seams | Components behind traits; capability features per deployable |
| salsa's breaking releases and advisories | Exact pin, two crates, upgraded in its own change |
| Workers' JavaScript APIs move | Only `jadpo-host-workers` binds them, through wasm-bindgen at the lock's release, proved under a pinned workerd |
| PostgreSQL from Workers, Wasm slower than Bun | Hyperdrive with caching off, unnamed statements and each transaction's isolation level set in its own `BEGIN`, and typed codecs; measured (§2.11) |
| Graph shape fixed too early | Kinds for later areas reserved now; `format` changes only on removals or changed meaning |

### 2.10 Where outbox rows and root files go

- **An action's outbox rows,** delivery records and idempotency keys go in
  each store the action writes, because an outbox row must commit with the
  writes it announces; the build report shows where. Nothing defaults to
  a store called `main` or any other. An action that writes no store but
  emits or takes an idempotency key needs the store named in `events: {
  store: <connection> }`; without it, `event.store_required` names the
  action and the setting (§2.6, "Events"). The runtime sweeps every store
  holding an outbox.
- **`flags.jadpo`** is one of area 1's fixed root files, and a domain may
  hold one `monitoring.jadpo` directly in its folder.

### 2.11 Performance

How each comparison is run, what it measures and how it is kept fair are
in [benchmarks/README.md](../benchmarks/README.md); timed runs are not
in the gate. Each optimisation's pull request carries its full results,
run variation and adverse cells. The latest result for each comparison,
medians of three rounds on one Apple M1 Pro unless the row says
otherwise, each machine shared with PostgreSQL, the load generator and
other work:

| Comparison | Workload | Result | Where |
|---|---|---|---|
| Native against Bun and Node | Golden todo read / write / signed 50-row list, 64 connections, 2,048 owners (`golden.py`) | CPU a request: native 0.11 / 0.12 / 0.35 ms, Bun 0.19 / 0.47 / 1.06, Node 0.20 / 0.39 / 2.18; p95: native 4.5 / 6.4 / 11.3 ms, Bun 13.2 / 26.5 / 65.1, Node 14.1 / 24.4 / 97.4; native 34,141 / 25,295 / 13,656 req/s, Bun 5,751 / 2,756 / 1,063, Node 5,606 / 3,051 / 707 | Local |
| Wasm on workerd against TypeScript on workerd | The same, 16 connections, both through the stand-in pool; on an Apple M6, six rounds of Jadpo and three of TypeScript | CPU a request, pool included: Jadpo 0.25 / 0.31 / 0.46 ms, TypeScript 0.49 / 0.74 / 1.25; p95: Jadpo 3.4 / 4.3 / 5.6 ms, TypeScript 10.3 / 14.0 / 20.2; Jadpo 5,363 / 4,182 / 3,296 req/s, TypeScript 2,724 / 1,926 / 1,071 | Local workerd |
| Native against Bun and Node, large rows | Focused todo `large`, one row holding a 64 KB text, 1 / 64 connections; on an Apple M6, medians of four 6-second samples of Jadpo and two of Bun and Node (`todo.py`) | CPU a request: native 0.048 / 0.115 ms, Bun 0.086 / 0.081, Node 0.073 at 64; p95: native 0.11 / 2.6 ms, Bun 0.18 / 6.2, Node 5.2 at 64; native 10,130 / 39,210 req/s, Bun 7,382 / 14,230, Node 13,880 at 64 | Local |
| Cold start | Spawn to first valid readiness answer | Native 21 ms, Bun 109 ms, Node 419 ms; on an Apple M6, medians of 100 starts each taken in turn, Jadpo on workerd 33 ms, TypeScript on workerd 35 ms | Local |
| Wasm on workerd against Bun, background | 10,000 durable deliveries in 100 ticks, four lanes, warm services (`deliveries.py --mode warm`) | workerd 2,239 deliveries/s, tick p95 55 ms; Bun 4,017/s, 29 ms | Local workerd |
| Wasm on workerd against Bun, connected subscriber | 10,000 deliveries, each one HTTP call (`connected_deliveries.py`) | workerd 1,435 deliveries/s, 63% of Bun's | Local workerd |
| Idle tick | Completed-hour tick, empty store (`idle_ticks.py`) | 5 runtime statements; workerd p95 2.9 ms | Local workerd |
| AI accounting | `ai::generate`, app / app and caller / caller with one retry (`ai_accounting.py`) | 2 / 2 / 3 statements a call, p95 0.29 / 0.43 / 0.64 ms | Local native runtime, fake provider |
| Outside-call write | Read, keyed provider call, update (`version_writes.py runtime`) | 3 data statements, p95 0.61 ms | Local native runtime, fake provider |

Read them with their limits: local workerd is one isolate on one thread
with a stand-in pooler, not Cloudflare's edge; native serves on a worker
thread per core while workerd, Bun and Node serve on one, so CPU a
request matters as well as throughput; the load is closed loop, so these
are not open-loop latency targets or production capacity; the host was
not isolated. Native is ahead of Bun and Node on CPU a request, p95 and
cold start in every golden cell. On large rows at 64 connections it uses
more CPU a request than either, 42% more than Bun and 57% more than
Node, while serving about 2.8 times as many requests a second. That
isn't more work (chunk 9.6, on the M6): flat out, native runs half of
Bun's instructions a request and two fifths of Node's, and with all
three held to 8,000 requests a second each uses 0.082 to 0.086 ms of CPU
in the same cycles. The difference flat out is where and how it runs:
the kernel counts only a tenth of native's CPU time as on performance
cores there, against 87 to 97% of Bun's and Node's, and about half of
native's time is the kernel's own, moving the rows through sockets.
Node's two samples at 1 connection were too far apart to give. Jadpo's
Wasm build is ahead of TypeScript on workerd on CPU a request and p95 in
every cell. It starts in about the same time, 2 ms sooner in the table's
run and level at 35 ms in chunk 9.4d's, though a start takes more CPU: 57
ms against 35, of which V8's check of all the module's code is about 25. The
TypeScript side of the workerd rows is partial: 5
of its 14 runs failed, three for reasons not found, and were run again.
A start's wait on the database grows with the distance to it: with a 20
ms round trip added, a fresh Worker's readiness answer takes one trip, and
65 ms on Jadpo and on TypeScript (100 starts each). A signed-in list as
the first request takes both two trips, and Jadpo 105 ms against 100;
beside the database it is 43 against 39. The benchmark has one store, so comparing several
together isn't measured. Reproduce a row with its harness's commands in
`benchmarks/README.md`, from a clean checkout with nothing else
building.
