---
title: Review and records
area: 18
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Review and records
<!-- topic: records-and-manifest -->

Besides your running app, the compiler writes two kinds of file, and it
keeps them apart so that every change can be reviewed and every
production event traced back to its source.

- A **record** is a promise to the outside world: your public API, the
  history of your database, the packages you pinned, and decisions people
  made. You commit records, review them as diffs, and each is changed by
  one command.
- A **build output** is a fact about one build. It is written again on
  every build and never committed. The main one is the **manifest**, the
  compiler's graph of your application. Every report is a view of it.

Reviewing a change means comparing two manifests. Explaining a
production event means rebuilding the manifest of the build that raised
it.

| Name | Holds | Where | Committed | Written by | Read by |
|---|---|---|---|---|---|
| API record | Each API's routes, fields and failure codes | `api/<api>.jadpo_record` | Yes | `jadpo api update` | `check`, reviewers, client teams |
| Event record | Each domain's events, the fields they carry and the types those name ([The event record](12-jobs-and-events.md#the-event-record)) | `domains/<domain>/events/events.jadpo_record` | Yes | `jadpo records update` | `check`, reviewers |
| Access record | Who can do what: each entity's and field's grants, the scopes tokens are narrowed to and each effect's, where records belong, the actions and queries listed separately, the security rules declined, the sign-in settings that have a limit, whether each Matter connection lets in test devices, and your company's own git locations ([Acceptances](#acceptances)) | `access.jadpo_record` | Yes | `jadpo records update` | `check`, reviewers |
| Network record | Every outside host the app can reach, by connection ([The network report](11-integrations.md#the-network-report)) | `network.jadpo_record` | Yes | `jadpo records update` | `check`, reviewers |
| Migrations | Each step of the database, with a snapshot of the whole schema | `database/migrations/` | Yes | `jadpo migrate new` | `migrate apply`, `check` |
| Identity registry | What each renamed thing was born as | `database/identities.jadpo_record` | Yes | `jadpo fmt --layout`, `jadpo rename` and `jadpo domain …` | the compiler, `migrate`, `incident` |
| Translation sources | For each locale and message, a hash of the default wording it was translated from, and each acceptance ([Translations as messages](10-configuration-and-time.md#translations-as-messages)) | `translations/sources.jadpo_record` in each translations folder | Yes | `jadpo translations update`, `import`, `accept` | `check`, `translations missing`, `approval` |
| Package surface | An installed package's public surface, each entry pointing at its file ([External services](11-integrations.md)) | `packages/<name>/<version>/surface.jadpo_record` | Yes, with the package | `jadpo package check`; verified by `jadpo package add` and `update` | `check`, `package show`, reviewers, the registry |
| Lock | Each installed package's version, digest and source: `registry`, `git` (repository, tag and commit), `path`, `app` (another Jadpo app's folder or address) or `link`; and the Jadpo release the project runs with, when it is pinned | `jadpo.lock` | Yes | `jadpo package add`, `update`, `remove`, `link`, `unlink`; `jadpo toolchain pin`, `unpin` | `check`, `build`, and every command, to choose the Jadpo that runs it |
| Suggestions kept quiet and taught | The suggestions a team ignored, and the patterns it taught `jadpo suggest` ([Suggestions](14-tooling.md#suggestions)) | `ignored_suggestions.jadpo_record`, `taught_suggestions.jadpo_record` | Yes | `jadpo suggest ignore`, `jadpo suggest found` | `suggest` |
| Acceptances | A person's decision to allow listed changes | `acceptances/` | Yes | drafted by `jadpo acceptance new`; the reason by a person | `check`, `approval` |
| Manifest | The application graph: every node with its source place, edges, routes, schedules, hosts, policy, thresholds | `build/manifest.json` | No | `check` | every report, `approval`, `incident`, `inspect`, console, MCP |
| Reports | Views of the manifest: permissions, personal data, network, database, queries, catalogues, OpenAPI, monitoring rules | `build/report/`, `build/catalogue/`, `build/openapi/`, `build/monitoring/` | No | `check` | people, agents, monitoring tools |
| Review | The difference between two manifests, decisions first | `build/review/` | No | `jadpo approval` | reviewers, CI |
| Build stamp | Build id, commit, compiler, deployable, target | Inside each deployable; on every log event | No | `jadpo build` | logs, `incident` |

## What is committed, and why
<!-- topic: what-is-committed-and-why -->

You commit a file only if it **can't be worked out again from today's
source**, or if it is **a promise whose diff a person must read**.
Migrations, renames and the lock hold history that today's source no
longer has. The API record is a promise to your clients. Acceptances are
people's decisions. Anything else would go stale, conflict in merges and
tempt people to edit it by hand, so it is a build output instead.

### Record files

Every record but the lock is a `.jadpo_record` file, kept next to what
it describes:

- `api/main.jadpo_record`, the API record;
- `access.jadpo_record` and `network.jadpo_record` at the root, who can
  do what and the outside hosts ([Acceptances](#acceptances));
- `database/identities.jadpo_record`, the identity registry;
- each `translations/sources.jadpo_record`;
- each installed package's `surface.jadpo_record`;
- the root's `ignored_suggestions.jadpo_record`, the suggestions a team
  keeps quiet ([Suggestions](14-tooling.md#suggestions)), and
  `taught_suggestions.jadpo_record`, the patterns it taught
  `jadpo suggest`.

Each is in Jadpo's readable format, not JSON. Its first line says what
generated it and which command updates it, as the API record's does:

```text
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1
```

Every record but the migrations is written in the
[record format](#the-record-format): the header line, then
`record <kind> <format>`, then its entries. `jadpo.lock` keeps its name.
Files people write, such as acceptances, are not records. A migration's
folder keeps its own files ([Migrations](05-data.md#migrations)).

### How `jadpo check` keeps records up to date

You never edit a record by hand. `jadpo check` works out each record
again and, when one is missing, out of date or under its old name,
writes it itself, as `jadpo records update` would, and checks the
project again. So does the next migration when the entities have moved
on from the latest and the change needs no decision
([Migrations](#migrations)), once the project has no other errors; until
then the migration's error says that the next check writes it, since
`jadpo migrate new` would stop on them too. It says each file it wrote
before anything else, `✓ Wrote api/main.jadpo_record`, and in `--json`
lists each in `updated` with its `path` and `change`. Nothing is left for
a command to do, so an agent's next check passes, and the diff to commit
holds the record beside the code that changed it:

```text
$ jadpo check
✓ Wrote database/migrations/20261020T1401_add_pinned/

✓ Wrote api/main.jadpo_record

✓ checked  6 files

→ git diff  shows what it wrote, to commit with the code
```

With `CI` set, as every CI service sets it, `jadpo check` writes nothing
and fails while a record or migration disagrees with the source, naming
the command that brings it up to date: CI holds a commit to the records
it carries. A hand edit is an error naming that command everywhere, and
is never written over, since only a person can say why it was made.
There are three such errors:

- `record.out_of_date`: the record disagrees with the source.
- `record.edited`: Jadpo didn't write the record that way.
- `record.format_newer`: a newer Jadpo wrote it.

The API record is `api/<api>.jadpo_record`, a view rebuilt from the
routes, with no `version:` line. The OpenAPI document's version is the
first 12 hex digits of the SHA-256 of the record the routes give today,
which is the committed record whenever `jadpo check` passes. The
identity registry, the translation sources, the suggestion records and
`jadpo.lock` are ledgers of one-line entries
([Checking a record](#checking-a-record) explains views and ledgers).

### `jadpo records`

`jadpo records` lists every record, what writes it and whether it is up
to date, and names the command for any record that isn't. It groups
them by the command that writes them:

```text
$ jadpo records
jadpo api update
✗ api/main.jadpo_record             out of date

jadpo rename, jadpo domain or jadpo fmt --layout
✓ database/identities.jadpo_record  up to date

✗ records out of date  1 out of date · 2 records

→ jadpo api update  brings api/main.jadpo_record up to date
```

`jadpo records update` brings every record up to date at once. It is
also how a project moves a record from an older name (`api/<api>.api`,
`database/identities.json`) to its name now
([Checking a record](#checking-a-record)).

### Migrations

Migrations are records too. `jadpo migrate new` writes each folder in
`database/migrations/`: `snapshot.json`, `postgres.sql` and, when the
migration needs a person's decision, `changes.jadpo`. When the entities
and the latest snapshot disagree, `jadpo check` writes the next
migration itself, named after the purpose the changes suggest
(`add_pinned`, `initial` for the first), as long as the project has no
other errors, the latest migration waits for no decision and the next
needs none. Otherwise it fails, naming the command to run: while a
change needs a person's decision, while the latest migration waits for one, when a record can't be read,
and with `CI` set. Each folder is a `migration_snapshot` node in the
manifest.

### Folders at the root

[The root](01-project-layout-and-modules.md#the-root) of a project holds
`api/`, `acceptances/`, `packages/` and `jadpo.lock` beside the rest.
`packages/` holds the installed packages. They are committed, so every
upgrade is an ordinary diff. Each is checked against its digest in the
lock and is read-only, but only its `surface.jadpo_record` is a record.
Your app's own integrations, in `shared/providers/`, are source, written
like any other code ([External services](11-integrations.md)).

### Checking a record

A record is one of two shapes:

- A **view**, such as the API record or a package surface, is rebuilt
  from the source and compared with the committed file byte for byte.
- A **ledger**, such as the identity registry, the translation sources,
  the suggestion records or the lock, is a list of one-line entries that
  hold history.

**A hand edit of a view is told by its shape.** A view that differs from
what its writer gives today is `record.edited` when Jadpo couldn't have
written it: a comment, a fact outside the kind's closed list, a tab, a
trailing space, a layout Jadpo doesn't write, or a header other than the
one it writes.

Any other difference is `record.out_of_date`, whoever made it. A record
`jadpo check` wrote from an earlier state of a change, whose source has
moved on since, reads exactly like one edited with care, and both are put
right by writing the record again from the source. So outside CI
`jadpo check` writes it, and in CI it fails naming the command. Nothing
builds the base commit to judge a record.

**A ledger is checked against its own rewrite.** Each line must read,
each key must appear once, and the file must equal what Jadpo writes
from its lines: sorted, with the header in the newest format.

- Lines that git's `union` merge left out of order are `record.edited`,
  and `jadpo records update` puts them right.
- Two lines for one key, such as one thing renamed two ways or one
  package locked twice, are `record.edited` naming both lines, and are
  left for a person to settle.

**Each line added since the base is one its command could write.** A
line written by hand reads like any other, so the base commit tells them
apart. Only lines the base doesn't hold are judged:

- **The identity registry**, against the base commit's build, as
  `jadpo approval` builds the before side. A rename keeps what it renames
  born as it was, so a new line's born name is something the base held by
  that key, or something born since. A line naming a thing by a name the
  base knew it by while it was born another (a second rename changes the
  first one's line), giving something the base held another born name, or
  naming nothing the base had or the project has now is `record.edited`.
- **The lock.** A release never changes once it is installed, so a line
  for a registry or git release the base locked, at the same version from
  the same source, with another digest is `record.edited`: an installed
  package's file changed and its new digest copied into the lock. A
  package installed from a folder is installed again from what the folder
  holds now, so its digest may move.

Each names the line to remove or the files to restore. The translation
sources and the suggestion records hold hashes and people's reasons, which
no build can tell from a command's, so they are judged by their shape, as
every ledger is in `jadpo lsp`.

**`jadpo records update` brings every record up to date at once.** It
writes each view from the source, rewrites each ledger, and moves a
record under its old name. It is the command an error's `next:` line
names for a ledger, because a ledger's own commands (`jadpo rename`,
`jadpo translations update`, `jadpo suggest ignore`) need
arguments.

**Old names are moved, not read forever.** `api/<api>.api` and
`database/identities.json` are `record.out_of_date` ("the record's old
name"). `jadpo api update` and `jadpo records update` write the new file
and remove the old one. Until then the old registry's lines are still
read, so no key changes before the move.

**Older formats are read and rewritten.** `ignored_suggestions` and
`taught_suggestions` are at format 2, with the shared header. Their
format 1, with its own header line, is still read, and
`jadpo records update` rewrites it.

**Records don't stop a program running.** `jadpo test` and `jadpo dev`
write no record, and `record.out_of_date` and
`record.edited` are promises that `jadpo check` and CI hold you to, so
`jadpo test` and `jadpo dev` run past them. `record.format_newer` stops
them, because this Jadpo can't read what the project holds.

**`jadpo records` shows each record's state** as a symbol and a word
under the command that writes it: `✓ up to date`, `✗ out of date`,
`✗ edited by hand`, `✗ missing`, `✗ old name`, `✗ newer format`, or
`– not checked` while the source has errors. Like `jadpo check`, it fails
while any record needs its command.

What some entries hold:

- **The API record.** An `api <name>` entry carries one
  `authentication <method>` line per method, sorted, and
  `idempotency required`. The entry is left out when it has neither. A
  route's `generated` and `caller` facts come before `input`. Enum
  variants are sorted like fields, as `variant <name>`, and a variant's
  fields sit one indent deeper. Types sort by born name without their
  domain, then by name now. A failure's entry is its `status`, then its
  `message` as a Jadpo string, then its client fields.
- **The lock.** A `git` source records the repository, the tag and the
  tag's commit: `package AcmeCouriers.v1 version 1.4.0 git
  github.com/acme/acme-couriers tag v1.4.0 commit <40 hex> digest
  sha256:<64 hex>`. A `registry` source is
  `version <v> registry @<publisher>/<name> digest <d>`, a `path` source is
  `version <v> path <folder> digest <d>`, and an `app` source is `version <v> app <folder or
  address> digest <d>`, with `api <name>` before `digest` when `--api`
  named one. A `link` is a live folder, so
  it has no version or digest: `package AcmePricing.v2 link
  ../acme-pricing`. Versions are written like `1.4.0`, with an optional
  pre-release. A commit is 40 or 64 lower-case hex digits. Lines sort by
  name, then by major version as a number.
- A project that pins the Jadpo release it runs with has that pin as the
  lock's first line, `jadpo version 0.1.2`. The release has no
  pre-release, and it must be on the release line `app.jadpo` names, such
  as 0.1. A pin on another release line is `record.out_of_date`
  ([Which jadpo runs](14-tooling.md#which-jadpo-runs)).

### The record format

Every record is written in one small line format, an outline in Jadpo's
own words. A change touches only the lines of the fact that changed, and
git's hunk header names the entry the change is in.

**The header.** Line 1 is `// Generated by Jadpo from <what it
describes>; update it with <command>, never by hand.` Line 2 is `record
<kind> <format>`, where the kind is one of `api`, `events`, `access`,
`network`, `surface`, `identities`, `translations`,
`ignored_suggestions`, `taught_suggestions` and `lock`. Any other `//` line is a hand edit.
Nothing anywhere in a record changes on its own: it holds no timestamp,
compiler version, count, total, digest of the whole file or alignment.

**Entries.** A heading starts in column 0, with a word from the kind's
closed list (`POST /todos`, `operation bookings.create`). Its members
follow, indented four spaces, and a member's own fields, such as an enum
variant's, are indented eight. Nothing goes deeper. A member is one of
three things:

- a description, `/// text`;
- a field, `name: value`, written as in source;
- a fact, which starts with a lower-case word from the kind's closed
  list: `status 201`, `fails todo_not_found`, `file types/booking.jadpo`.

A list repeats its word, one item per line. A flag is a fact that is
present or absent (`changes`, `idempotent`, `accepted`), never
`changes: true`. A line's kind is known from its first characters, so a
tool can read a record without a Jadpo parser.

**Views and ledgers.** A view's entries are outlines. A ledger's entry
is its heading alone, one self-contained line, so git's `union` merge
can combine what two branches added. `jadpo check` then catches what that
merge gets wrong ([Checking a record](#checking-a-record)).

**Values are Jadpo**, written on one line as the formatter writes them in
source: names, dotted names, strings, numbers and type expressions
(`Text { min_length: 1, max_length: 200 }`). Paths and URLs are never
quoted, and a file path is relative to the record's folder. A digest is
`sha256:` and 64 lower-case hex digits. A hash is 12 hex digits, since it
isn't a security check.

**Layout.** UTF-8, LF line endings, a final newline, no trailing spaces,
no tabs, one space between tokens and no alignment, so a long new name
never re-indents its neighbours. One blank line follows the header and
separates entries that have members; one-line entries have no blank
lines between them. Strings use Jadpo's escapes and only those: `\"`,
`\\`, `\n`, `\r`, `\t`. A description is the declaration's first
paragraph joined onto one `///` line, so rewrapping the comment in source
changes nothing. Records are compared with CRLF read as LF.

**Order is by identity.** Everything is sorted; only a function's
parameters keep the order they are written in. Fields sort by name,
since field order is no part of a JSON contract. Repeated facts (`fails`,
`host`) sort by value. Where the identity registry has a line for a
thing, the thing sorts by its born name, so a rename changes lines in
place instead of moving a block.

| Record | Sections, in order | Within a section |
|---|---|---|
| `api` | `api`, routes, named types, failures | Routes by path, then method; types by born name; failures by code |
| `surface` | `package`, `provider`, `provides`, operations, actions, polls, events, functions, messages, types, failures, recipes | By born name; operations by `resource.operation` |
| `access` | `tenant`, entities each followed by their fields' rows, `action` lines, `query` lines, `decline` lines, `sign_in` | Entities and fields by qualified name; callers by name, under each effect in the order `create`, `read`, `update`, `delete` |
| `network` | One `connection` per connection | By connection; its `host` lines by value |
| `identities` | One | By born name, then kind |
| `translations` | One | By locale, then member |
| `lock` | One | The `jadpo` pin, then by package name, then major version |

**Versions.** Each kind has its own format number, starting at 1. Any
change to what a kind holds or how it is laid out raises it, additions
included, since a view is compared byte for byte. A view in an older
format is out of date, and its command rewrites it. A ledger holds
history, so Jadpo reads it in every format it has ever written for that
kind, and rewrites it in the newest. A record in a newer format than this
Jadpo writes is `record.format_newer`: Jadpo never guesses. The lock's
format 1 already holds the `jadpo version` pin, since no lock had shipped
before the pin was added.

The identity registry's lines are the kind, the born name, `->` and the
name now. A field, variant or rule follows what it belongs to, so its
line gives only its own new name, and renaming `Task` again never touches
it:

```text
entity Todo -> Task
field Todo.priority -> importance
```

A translation source's line holds three facts: the hash of the default
wording it was translated from (`from`), the hash of its own wording when
that was recorded (`wording`), and `accepted` once a person accepted it
([Translations as messages](10-configuration-and-time.md#translations-as-messages)).
Whether a translation is stale or changed is worked out from those, never
stored:

```text
translation de_de.order_shipped from 3f9a1c0e2b7d wording 77b2e1d4c8a9 accepted
translation fr_fr.order_shipped from 3f9a1c0e2b7d wording a01c9e44f3b8
```

### Records in git and in your editor

`jadpo new` writes these lines into a new project's `.gitattributes`.
`linguist-generated=false` keeps every record's diff expanded in a pull
request, since records are committed so that their diff is read.
`merge=union` is git's own merge driver for ledgers, and needs no set-up:

```text
*.jadpo_record                       text eol=lf linguist-generated=false
jadpo.lock                           text eol=lf linguist-generated=false merge=union
database/identities.jadpo_record     merge=union
**/translations/sources.jadpo_record merge=union
```

Editors get a record language. The VS Code extension gives `.jadpo_record`
files and `jadpo.lock` a TextMate grammar, `source.jadpo-record`, that
colours the header, each entry's heading word, facts, fields, strings,
digests and hashes. `jadpo lsp` serves records as it serves code:

- **Errors.** A record's `record.*` errors are shown on the record, and
  follow it as you edit it, before it is saved. The editor judges a view
  by its shape alone, since it doesn't build the base; `jadpo check` and
  CI judge it against the base too.
- **Outline.** Each entry is a symbol named by its heading, with its
  fields and enum variants beneath it.
- **Folding.** Each entry with members folds, and so does each member
  with fields of its own.
- **File links.** Each `file <path>` fact, such as a package surface's,
  links to the file it names, relative to the record's folder, when the
  file is there.

## The manifest
<!-- topic: the-manifest -->

`jadpo check` writes one manifest for your project,
`build/manifest.json`, whether the project has errors or not. It is the
compiler's graph as versioned JSON: every declaration and field with its
stable identity, source file and lines, content digest, `///`
description, calls, reads, writes, events and failures. It also holds the
routes, schedules, subscribers, connections and their hosts, policy
grants, personal fields, thresholds, the control flow that path numbers
are decoded against, and each deployable's build id.

```json
{
  "format": 2,
  "source": { "commit": "8d113e6", "modified": false },
  "compiler": "X.Y.Z",
  "deployables": { "api": { "target": "wasm", "build": "b_9a1f03c6d2e4" } },
  "nodes": [
    {
      "id": "action complete_todo",
      "kind": "action",
      "domain": "planning",
      "file": "domains/planning/actions/complete_todo.jadpo",
      "lines": [4, 22],
      "digest": "9f2c41d0",
      "calls": ["Todo.get", "Todo.update"],
      "fails": ["TodoNotFound", "TodoMutationConflict"]
    }
  ]
}
```

**Every report is a view of it.** The permissions, personal-data,
network, database and query reports, the catalogues, OpenAPI and the
monitoring rules are all made from the manifest, so they can't disagree
with each other.

**A build id is a digest** of everything that decides a deployable's
behaviour: the source it reaches, the compiler version, the target and
the locked packages. The same build id means the same build. The source
is the deployable's program as it is compiled from what it reaches: its
Rust and its plan, with its name and its stores' migrations. So a change
to what only another deployable reaches, or to a test, leaves its id
alone ([design notes](notes/18-records-and-manifest.md), "What a build id
digests"). A project with errors builds nothing, so the manifest gives
its deployables no `build`.

**The format.** The JSON is canonical: sorted, with relative paths and no
timestamps. The `format` number changes only when a field is removed or
changes meaning; additions keep the number. Manifests are never stored,
so no tool ever reads an old format. `jadpo help --json` documents the
schema, with every node and edge kind and whether it is built yet.

**Its size doesn't matter**, because it is never shipped. An agent asks
`jadpo inspect <name> --json` for one node rather than reading the whole
file, and `jadpo inspect --json` prints all of it
([`jadpo inspect`](14-tooling.md#jadpo-inspect)).

### What a node holds

The manifest is at `format` 2, with `compiler`, `errors` and `nodes`. A
node has `id`, `kind`, `name`, `file`, `lines` and `digest`. Where they
apply, it also has:

- `domain`, `parent`, `public` and `doc`;
- a type's `base`, `rules` and `failure`;
- a field's `type`;
- a callable's `signature`;
- an action's or fixture's `isolation`, `read_committed` or
  `repeatable_read` ([Isolation levels](06-reads-and-writes.md#isolation-levels));
- its edges, as sorted lists by kind: `calls`, `uses`, and `raises` for
  the failures that can leave a callable (the `fails` above).

The build stamp is in `source`, `deployables` and their build ids. A
deployable that reaches a store of files on the server's own disk lists
those stores, in name order, as its `one_server`, since a second server
wouldn't see their files
([The disk driver](16-built-in-services.md#the-disk-driver)):
`"app": { "target": "native", "build": "b_e20fc10f5474", "one_server": ["uploads"] }`.

Other parts of the language add their own nodes:

- **External services, identity, configuration, jobs and events** add a node
  for each connection, package, resource, operation, capability mapping,
  host and lock line, each kind of caller, sign-in method, way of signing
  in and route the runtime answers itself, each setting, the locale set,
  the rate limits, and each schedule and subscriber. Their edges are
  `emits`, `subscribes`, `runs` and `provides`.
- **[Policy](09-policy.md)** adds a `grant` node for each list an
  entity's `policy:` writes, and a `field_restriction` for each field's
  own policy (`serverOnly`, or `who`: each effect's list). It adds a
  `tenancy` for each entity that belongs to the tenant, and an
  `action_exception` for each line under root `policy { actions: }`.
  `grants` edges go to what each decides, and `scopes` edges go from each
  tenancy to its entity.
- **[Prompts](21-ai.md#prompts-as-files)** each add a `prompt` node,
  placed at its `.prompt` file, with its type as its parent and its
  `version`: its name and the first 8 hex characters of a SHA-256 over
  its two files, `answer_question@864ad76b`.

Which parts of the language have nodes so far is in
[What is built](#what-is-built).

## Stable identity
<!-- topic: stable-identity -->

Jadpo knows a declaration or field by **the name it was born with**, so a
rename never looks like something removed and something added. The
identity registry holds one line for each thing that has been renamed
since, mapping its name now to its born name, and nothing else: a line
for every declaration would grow with every new action. Children follow
their parent, so renaming a domain or an entity is one line.

Three things write the registry: [`jadpo rename`](14-tooling.md#jadpo-rename),
the [`jadpo domain`](14-tooling.md#jadpo-domain) commands, and promoting a
function or type declared in a domain to `shared/`.

```text
// Generated by Jadpo from renames and moves; update it with `jadpo rename`, `jadpo domain` or `jadpo fmt --layout`, never by hand.
record identities 1

entity Todo -> Task
field Todo.priority -> importance
subscriber send_reminder -> notify_owner
```

- **One registry for data and code.** Stored rows name code: outbox
  events, delivery records and schedule state in the
  [system tables](05-data.md#system-tables) refer to events, subscribers
  and schedules. Renaming a subscriber must not orphan its pending
  deliveries, any more than renaming a field may lose its column.
- **Physical names never change.** The table stays `todo` and the column
  `priority`. Migration snapshots hold the whole schema with physical
  names, so a rename made by hand shows as a removal and an addition, and
  `jadpo migrate new` refuses it, pointing you to `jadpo rename`
  ([Tools](14-tooling.md#jadpo-rename)).
- **A born name is in use.** A declaration or member written by hand with
  the name another of its kind was born with would take that one's key, so
  `jadpo check` refuses it as
  [`semantic.duplicate_declaration`](../errors/semantic.duplicate_declaration.md),
  as `jadpo rename` refuses that name: a new `greet` while `welcome` was
  born `greet`.
- **Inside a callable**, branches and fault sites are numbered afresh in
  each build. Only declarations and fields need to be recognised across
  builds.
- `jadpo incident`, [path keys](16-built-in-services.md#path-ids) and the
  review all compare through this registry, so a rename reads as
  "renamed", never as "removed and added".

### Keys

A key is the kind and the born name, in the registry's own form:
`action complete_todo`, `field Todo.title`,
`function rounding.half_even` (a library keeps its name in `shared/`).
Names are unique across the project and across kinds
([Names are unique](01-project-layout-and-modules.md#names-are-unique)),
so the domain is a field of the node, not part of the key.

The exception is a function or type declared in a domain, whose name
needs to be unique only within its domain. Its key carries the domain,
whether it is public or not: `type billing.Address`,
`function billing.format_address`. Its fields and variants follow it:
`field billing.Address.street`.

Adding `public`, or a route starting to return the type, never changes a
key. Promoting one to `shared/` does. So when a type moves to
`shared/types/`, the edits `layout.promotion_required` asks for add its
registry line, `type billing.Address -> Address`, which
`jadpo fmt --layout` writes. The key stays `type billing.Address`, and the
move reads as a move, not as a removal and an addition. That is why the
registry's header names `jadpo fmt --layout` beside `jadpo rename` and
`jadpo domain`.

A field's, variant's or rule's line gives only its own new name
(`field Todo.priority -> importance`), read back through its owner's
line. Every other line gives the whole name now.

A domain renamed is one line, `domain billing -> payments`: a function,
type or constant declared in it carries its domain in its key, and
follows that line, so `payments.Address` is still `type billing.Address`.
A declaration that moves to another domain, merged into it or split off
with part of its own, has a line of its own, `type reminders.Reminder ->
planning.Reminder`, since its domain no longer leads back to the one it
was born in; that is so of the failure the compiler provides for an
entity that moves, too. Everything else is unique across the project and
keeps its key wherever its domain goes. The registry is
`database/identities.jadpo_record`. Until a rename or a move writes a
line, every born name is the name now.

A test's key is the file it sits beside and its sentence, with no path:
`test create_todo "rejects a blank title"`. Moving its domain keeps the
key. Two tests with one sentence anywhere in the project are
`semantic.duplicate_declaration`.

Changing what a key holds is a new manifest `format`.

## Comparing two builds
<!-- topic: comparing-two-builds -->

Every review is a diff of two manifests. The **after** side is your
working tree. The **before** side is a git ref.

By default, the before side is the repository's default branch (`main`
or `master`, read from the git remote) at its merge base with your
current branch, as a pull request's diff is. So changes merged into the
default branch since you branched don't show as reversed. On the default
branch itself, the before side is the previous commit. Pass
`--before <branch or commit>` to compare with anything else. The same
default serves `check`, `jadpo approval` and the review web view.

The compiler reads that commit from git, builds it with the same
compiler, and caches its manifest in `build/before/<commit>/`, so this
costs one build per base commit.

- **`jadpo check`** uses the diff to fail on any change that needs a
  person and hasn't been accepted
  ([Review and sign-off](14-tooling.md#review-and-sign-off)). In CI, the
  base commit must be fetched: a full clone, not a depth-1 checkout.
- **`jadpo approval`** explains the same diff as Markdown and JSON in
  `build/review/`, decisions first, in the order
  [Reviewing a change](17-debugging-and-review.md#reviewing-a-change)
  gives. For production, pass the commit that the deployed build's events
  carry.
- **Records come with it.** The API record's diff, the migrations added,
  the lock changes and the acceptances added are part of the before and
  after trees, so the review lists them without a second mechanism.
- **A base that doesn't compile.** If the base doesn't compile with this
  compiler, for example after a language upgrade, `check` compares the
  records only and says so. Upgrade the compiler in its own change.
- **Nothing to compare with.** Outside a git repository, with no default
  branch, before the first commit, or for a project new since its base,
  there is no before side: nothing is compared and no acceptance is
  judged, and `jadpo check` says why in one line, `before  none, so
  acceptances aren't judged: …`. Outside git it says so only when the
  project holds acceptances. A record the before side doesn't have, such
  as `access.jadpo_record` arriving with this change, is compared with
  nothing, and `check` names it on the same line. So that an app's first
  outside host is still compared, an app with a `connections:` block keeps
  `network.jadpo_record` even while it reaches no host, with its header
  alone; and a before side with no network record whose
  `app.jadpo` has no `connections:` block reached no outside host, so its
  record is read as empty and the change that adds the block and a host
  needs `NetworkChange.host_added`. In the same way a before side with no
  `jadpo.lock` had no packages, and one with no `access.jadpo_record` no
  `own_sources:`, so the first package from git and the first entry are
  still compared. Only a before side with the block and
  no record, a project from before the record, is compared with nothing.
  A base commit the clone doesn't hold, as in a
  depth-1 checkout, is
  [`acceptance.base_missing`](../errors/acceptance.base_missing.md),
  naming `git fetch`.
  A migration that removes data is judged all the same: with no before
  side, it needs an acceptance with a reason anywhere in the project
  ([`migration.drop_not_accepted`](../errors/migration.drop_not_accepted.md)).
  What the first record holds that a person decides is said all the same
  ([What a first record holds](#what-a-first-record-holds)).

### What a first record holds

A first commit has nothing to compare with, so what would need a person on any
later change passes unseen. The first of all is a new project's public create,
update or delete, and personal data anyone may read. So `jadpo check` says what
such a first record holds, as a notice, and
[the approval report](17-debugging-and-review.md#reviewing-a-change) leads with
it as a decision marked `(human)`. A notice is not an error and not a stop:
`check` still passes, and an agent carries on, marked `(agent)`, and tells its
user what it said when it hands over. The decision is the person's, at review,
since an app may mean it.

```text
$ jadpo check
1 decision about the app as it stands
◆ anyone can create and change `lending.Book` records, with no sign-in  as it stands
    access.jadpo_record:12

◆ notice  this is the app as it stands, with no commit to compare it with, so a
          person reads it before it goes in
  next    Carry on: this passes, it describes the app rather than a change you
          made, and nothing here is yours to decide or to stop for. When you
          hand over, tell your user what it said, so they decide whether the app
          means it. It is compared as usual once a commit holds it. (agent)

  before    none, so acceptances aren't judged: no commit yet

checked: 14 files
```

A notice says how the app stands, never that something changed: a
connection "reaches" a host, where a later change's decision says it "can
now reach" one, since a first commit has nothing before it to change.

It is said while there is no before side (no commit yet, the first commit
itself, a project new since its base) and, for what a record holds, while the
before side has no such record, as when `access.jadpo_record` arrives with this
change. Outside git nothing is being reviewed, so nothing is said, as with
`before none`. It is said only once `check` otherwise passes, since an agent's
errors come first, and `--json` gives each in `notice_list`: its `subject`, its
`kind`, what it `said`, `decides: agent` (carry on and tell the user; the
approval report's copy says `human`), and its `file` and `line`. Once a
commit holds it, it goes: from then on it is compared.

| Said | Kind | Goes once |
|---|---|---|
| A create, update or delete anyone may make, or an action listed for anyone that creates, changes or deletes records, itself or through what it calls | `public_write` | A commit holds it |
| [Personal data](15-personal-data.md#marking-personal-fields) anyone may read, with no sign-in: a field marked `personal:`, or of a standard type that is personal data such as an `Email`, on an entity whose `read:` lists `Access.public`, unless its own `policy:` keeps it from them | `public_read` | A commit holds it |
| A connection that receives personal data and can't erase it ([Erasure at providers](15-personal-data.md#erasure-at-providers)) | `ErasureNotPossible.data_stays` | An acceptance lists it with a reason: the next change is refused until one does, since this kind says how things stand |
| A security rule declined | `PolicyChange.<rule>_declined` | A commit holds it |
| A sign-in setting past its limit | `PolicyChange.password_sent_to_provider_declined` | `accounts.check_password` | A new `decline type.password_sent_to_provider:`, on the action it sits above ([Sending a password to a provider](19-standard-library.md#sending-a-password-to-a-provider)) |
| `PolicyChange.sign_in_loosened` | A commit holds it |
| An entity shared by every tenant | `PolicyChange.shared_entity_added` | A commit holds it |
| An own source in `packages:` | `PolicyChange.own_source_added` | A commit holds it |
| A Matter connection that lets in test devices | `PolicyChange.matter_test_devices` | A commit holds it |
| A Matter connection that makes Jadpo a border router | `NetworkChange.border_router` | A commit holds it |
| A route or an API whose rate limits are off | `PolicyChange.rate_limit_removed` | A commit holds it |
| A third party's package from git | `PackageChange.git_source` | A commit holds it |
| A connection reaching a host someone else runs: not the app's own database or cache, which every app has | `NetworkChange.host_added` | A commit holds it |

A public write has no acceptance to write, since a new entity's grants need
none. So its notice is for the first record holding one, however old the
record: the change that adds the first entity anyone may write to says so, and
a later one is the diff's to show. A public read of personal data goes the same
way:

```text
◆ anyone can read `shop.Customer.email`, personal data, with no sign-in  as it stands
    access.jadpo_record:7
```

It is the grant that is said, whether or not a route reads it yet, since
[a public read](09-policy.md#anyone-signed-in-or-anyone) needs both and a route
added later is nothing new to anyone reading the record. Each field is named,
and which are personal data is what the
[report](15-personal-data.md#where-personal-data-goes) counts today. A widening
that lets anyone in is judged as
ever, as a decision rather than a notice. A reason already in the project for
one of the kinds in the table says it was decided, so it isn't said again.

The other kinds have no such gap. Removing or changing something (`ApiChange`,
`ThresholdChange`, an upgrade's `PackageChange`, `PolicyChange.route_public`,
`.confirmation_removed`, `.restriction_removed`, `.tenancy_loosened` and
`.listing_removed`) has nothing to remove or change in a first commit, and
`DataChange` is judged even so. The first grants, roles, listed actions and
domains (`PolicyChange.widened`, `.role_requirements_changed`,
`.listing_added`, `DomainChange.created`) are what a project is made of, so
listing them would list the whole project; a public write, and a public read of
personal data, are the ones among them that are said.

`jadpo check` reads the before side's records and acceptances from git,
and the names of its domains, and compares them with the records today's
source writes; it doesn't build the base. `jadpo approval` does, once per
base commit and per compiler: it reads every file of the commit from git
into memory, checks it with this compiler, and keeps its manifest, and the
declines the report compares, in `build/before/<commit>/`. A base that
doesn't compile is built as far as it reads, and the report says how many
errors it has.

## Acceptances
<!-- topic: acceptances -->

Some changes can break someone else, such as removing a field clients
read. `jadpo check` fails on them until a person accepts them. An
acceptance is one file per **decision**, listing every change it allows,
with the reason in a `///` line. This one allows removing the `priority`
field from what API `main` sends as a `TodoView`:

```jadpo check project=acceptance-first file=app.jadpo hidden
application {}
```

`acceptances/20261020T1400_remove_todo_priority.jadpo`:

```jadpo check project=acceptance-first file=acceptances/20261020T1400_remove_todo_priority.jadpo
/// Sam Okafor (product owner), in chat on 2026-10-20: "Drop priority: no client shows it, and the mobile app stopped sending it in 3.2."
acceptance {
    changes: {
        main.TodoView.priority: ApiChange.output_field_removed
    }
}
```

`acceptance`, `changes:` and `ApiChange` are built in. The rest of the entry
comes from the compiler: each entry is `subject: Kind.change`, with the
subject and the change copied from its message. A subject is a dotted name,
or, for a route, its API, method and path in quotes, since a route has no
name. You don't need to type one, since `jadpo acceptance new` drafts the
file (below).

- **It counts only in the change that adds it.** Acceptances already on
  the before side are history, and editing one is an error
  ([`acceptance.edited`](../errors/acceptance.edited.md)). `check` fails
  when a change needs a person and no added acceptance lists it
  ([`acceptance.missing`](../errors/acceptance.missing.md)), when a
  listed entry matches nothing
  ([`acceptance.unmatched`](../errors/acceptance.unmatched.md)), or when
  the reason is missing
  ([`acceptance.no_reason`](../errors/acceptance.no_reason.md)). A file
  that isn't one acceptance with its `changes:` is
  [`acceptance.invalid`](../errors/acceptance.invalid.md). A quoted key
  anywhere else is a syntax error.
- **A copy goes on being allowed.** An entry
  `"desk.Macro.body -> desk.Reply.body": PolicyChange.field_copied`
  approves storing that field in that field from any action, for as long
  as its file is kept, as a decline goes on declining while its line is
  there ([What else shows a field](09-policy.md#what-else-shows-a-field)).
  A guard's entry names the failure in place of a target field,
  `"desk.Customer.blocked -> desk.CustomerBlocked"`, and approves letting
  every caller learn whether a guard on that field raises it.
  `access.jadpo_record` keeps it as a `copy` line, which is the change the
  acceptance that adds it matches; one naming a field or a failure that
  isn't there approves nothing and matches nothing. Without it, the copy is
  `policy.output_field_unproved`, whose `next:` gives the entry, since
  `jadpo acceptance new` drafts only once the source checks.
- **Drafting is a command; the reason is the person's words.**
  `jadpo acceptance new <purpose>` writes a file listing every change not
  yet accepted, with no reason. Accepting is the person's decision, so an
  agent first asks them, saying what the change allows and for whom, and
  drafts the acceptance only once they agree to that change: in their
  answer, or in a request that asks in so many words for what the change
  allows. A request that widens who may do what in so many words, such
  as "let agents delete customers", rarely says how far, so the agent
  still asks for the widening's limits (who, which records, under what
  conditions) first, and the question `jadpo check` prints for such a
  change asks for them: `Who may do it, and to which records?`. A general
  go-ahead, such as "do whatever it needs", agrees to nothing that widens
  access or breaks a client. The agent then writes
  their own words as the reason, saying who gave them and where, as in
  the example above, and never a reason of its own. Without a reason,
  `check` fails. The errors' next steps say so.
- **The git host is the gate.** `acceptances/`, `api/`,
  `access.jadpo_record` and `network.jadpo_record` are owned in
  CODEOWNERS, so the owner's approval of the pull request is what lets a
  decision in, and the host records who gave it
  ([Review and sign-off](14-tooling.md#review-and-sign-off)). `jadpo new`
  writes a `CODEOWNERS` listing them, for the project to name its owners.

| Needs a person | Kind | Where it is described |
|---|---|---|
| A route removed, a required input field added, a rule tightened, an output field removed or retyped, a body sent as another media type, a failure code changed | `ApiChange` | [The public API record](07-http.md#the-public-api-record) |
| An event removed, or an event's field removed, retyped, newly required or its rule tightened | `ApiChange` | [The event record](12-jobs-and-events.md#the-event-record) |
| A column or table dropped, an entity removed, an entity moved to another store | `DataChange` | [Removing data](05-data.md#removing-data) |
| Any widening of who can do what, however it arises | `PolicyChange` | [Policy](09-policy.md) |
| A sign-in setting loosened past its limit | `PolicyChange` | [Magic links](08-identity.md#settings) |
| A bot check that lets requests through while its provider is down | `PolicyChange` | [Bot protection](16-built-in-services.md#bot-protection) |
| Any change to how a role must be signed in to, tighter or looser, or a role's line added or removed | `PolicyChange` | [Roles that need a way in](09-policy.md#roles-that-need-a-way-in) |
| A git location added to, or widened in, `packages:`'s `own_sources:` | `PolicyChange` | [Installing safely](11-integrations.md#installing-safely) |
| A domain created or renamed | `DomainChange` | [Domains](01-project-layout-and-modules.md#domains) |
| A risky package change ([Package upgrades](#package-upgrades)) | `PackageChange` | [External services](11-integrations.md) |
| A package's service: a new or changed container image, before it runs | `PackageChange` | [External services](11-integrations.md) |
| Installing a third party's package from git rather than the registry (an unverified publisher) | `PackageChange` | [External services](11-integrations.md) |
| A connection that receives personal data but can't erase it, with the reason the data stays | `ErasureNotPossible` | [External services](11-integrations.md), [Erasure](15-personal-data.md#erasure) |
| A threshold raised or removed | `ThresholdChange` | [Monitoring](16-built-in-services.md#monitoring) |
| Declining an error the compiler's catalogue marks as a security rule, such as `policy.call_ungranted` | `PolicyChange` | [Writing a decline](01-project-layout-and-modules.md#writing-a-decline) |
| A new outside host the app can send data to: a provider's host, a connection's `host:`, an `outbound:` grant or an email relay | `NetworkChange` | [External services](11-integrations.md) |
| A Matter connection that makes Jadpo a Thread network's border router, which changes how your network routes | `NetworkChange` | [Jadpo as a border router](11-integrations.md#jadpo-as-a-border-router) |

The before side's records are read in today's names, through the
identity registry: a domain renamed, split or merged keeps what its event
record, its grants in `access.jadpo_record` and its thresholds said, so the
move asks only for the `DomainChange` it is.

Changes that only add need no acceptance: a new route, even one anyone
may call, a new optional input field, a new output field, tightened
policy, listing a query, a new entity that belongs to a tenant. The diff
still shows them.

Each change the compiler reports, and the subject it names:

| Change | Subject | When |
|---|---|---|
| `ApiChange.route_removed` | `"main GET /todos/{todo_id: Uuid}"` | A route's entry in the API record is gone |
| `ApiChange.input_field_required` | `main.CreateTodo.due` | A field clients must send is new on a type they send, or on an event |
| `ApiChange.rule_tightened` | `main.CreateTodo.title` | A field clients send allows fewer values: a bound raised or lowered, a rule added, a type changed, `none` no longer allowed, or a field that could be left out no longer can; an enum variant gone from what clients send |
| `ApiChange.output_field_removed` | `main.TodoView.priority` | A field clients read is gone, from its type or from the type a route now answers with |
| `ApiChange.output_field_retyped` | `main.TodoView.priority` | A field clients read allows more or other values |
| `ApiChange.media_type_changed` | `"main GET /deeds/{deed_ref: Text}"` | A route's `sends` line in the API record is new, gone or names another media type ([Sending raw bytes](07-http.md#sending-raw-bytes)) |
| `ApiChange.failure_changed` | `main.todo_locked` | A failure code is gone, or its status changed |
| `ApiChange.event_removed` | `planning.TodoCompleted` | An event is gone from its domain's event record |
| `PolicyChange.route_public` | `"main GET /books"` | A route that needed a signed-in caller is open to anyone |
| `PolicyChange.confirmation_removed` | `"main POST /payouts/{payout_id: Uuid}/send"` | A route that needed the person's passkey no longer asks for it ([Confirm one request with a passkey](08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey)) |
| `PolicyChange.rate_limit_removed` | `"main POST /restocks"`, or `main` | A route's entry in the API record says `rate_limit none` where it didn't, or an API's `api main` entry does; a new route or API that says it too ([Turning a limit off](16-built-in-services.md#turning-a-limit-off-rate_limit-none)) |
| `PolicyChange.widened` | `library.Book.read`, `library.Book.cost.read`, `lending.borrow` | A caller is added to an entity's or a field's grant, or to a listed action's or query's line; or a field's own list now follows its record's |
| `PolicyChange.restriction_removed` | `library.Book.cost` | A field's own row, its `server_only`, or its `generated` or `immutable` is gone, from a field that is still there |
| `PolicyChange.tenancy_loosened` | `library.Book`, or `tenant` | An entity that belonged to the tenant is shared by every tenant, or the app's tenant is gone |
| `PolicyChange.shared_entity_added` | `library.Genre` | A new entity shared by every tenant |
| `PolicyChange.listing_added` | `lending.borrow` | An action is newly listed under `actions:`, which replaces its entities' grants |
| `PolicyChange.listing_removed` | `catalogue.staff_books` | An action's or a query's line under `actions:` is gone |
| `PolicyChange.field_copied` | `"desk.Macro.body -> desk.Reply.body"`, a guard's `"desk.Customer.blocked -> desk.CustomerBlocked"`, or a total's `"news.Cheer.story_id -> news.Story.cheers"` | An acceptance approves storing the first field in the second, which people may read who may not read the first, letting every caller learn whether a guard on the field raises the failure ([What else shows a field](09-policy.md#what-else-shows-a-field)), or a total showing the records its reference counts, or a field it tests or sums ([Totals the runtime keeps](05-data.md#totals-the-runtime-keeps)); a new `copy` line in the access record |
| `PolicyChange.call_ungranted_declined` | `lending.borrow` | A new `decline policy.call_ungranted:`, on the declaration it sits above |
| `PolicyChange.sign_in_loosened` | `magic_link.expires_after` | A setting past its limit and looser than before |
| `PolicyChange.bot_check_loosened` | `bot_check.pass_when_unreachable` | `bot_check:` now lets requests through while its provider can't be reached, which `access.jadpo_record`'s `bot_check <connection>` entry says |
| `PolicyChange.matter_test_devices` | `home` | A Matter connection now says `test_devices: true`, letting in devices whose certificates are the CSA's test authorities', which `access.jadpo_record`'s `matter <connection>` entry says ([Test devices](11-integrations.md#test-devices)) |
| `PolicyChange.scopes_loosened` | `external_token`, `OAuthScope.notes_read`, `notes.Note.read` | `external_token:`'s `scopes:` removed, a declared scope reading another scope-token, or an effect naming a scope it didn't, or another ([Scopes](09-policy.md#scopes)) |
| `PolicyChange.role_requirements_changed` | `desk.StaffRole.admin` | A role's `requires:` line changed, tighter or looser, or a role's line added or removed |
| `PolicyChange.own_source_added` | `"github.com/acme/"` | An entry in `packages:`'s `own_sources:` that wasn't there, or one that now covers more; not one below an entry already there, which lets nothing new in |
| `DomainChange.created` | `billing` | A folder under `domains/` that wasn't there |
| `DomainChange.renamed` | `payments` | A folder under `domains/` that wasn't there, whose born name, read through the identity registry, is a domain's on the before side |
| `NetworkChange.host_added` | `couriers` | A connection reaches a host it didn't, a new connection's included; one entry covers every new host of the connection |
| `NetworkChange.border_router` | `home` | A Matter connection now says `border_router: true`, making Jadpo its Thread network's border router, which its `border_router` line in `network.jadpo_record` says ([Jadpo as a border router](11-integrations.md#jadpo-as-a-border-router)) |
| `PackageChange.git_source` | `AcmeCouriers.v1` | A package locked from git that wasn't, or locked from another repository than it was, from a repository under none of `packages:`'s `own_sources:` |
| `PackageChange.service_image` | `pdfs` | A connection's `service` line in `network.jadpo_record` is new, or names another image: a service Jadpo runs from an image the before side didn't, a new connection's included. A host granted to it is `NetworkChange.host_added` beside it |
| `DataChange.column_dropped` | `Todo.legacy_flag` | A migration this change adds drops a retired column, by the field's born name, as `changes.jadpo` names it |
| `DataChange.table_dropped` | `Todo` | A migration this change adds drops a retired table, by its entity's born name |
| `DataChange.entity_removed` | `Todo` | A migration this change adds retires an entity's table, since the entity is gone |
| `DataChange.entity_moved` | `Todo` | A migration this change adds gives an entity a table in another store, leaving its records behind |
| `PackageChange.operation_removed` | `AcmeCouriers.bookings.get` | An operation, action or library function the app used is gone ([Package upgrades](#package-upgrades)) |
| `PackageChange.declaration_removed` | `Postcodes.UkPostcode` | A type, failure or message the app wrote is gone |
| `PackageChange.operation_changed` | `AcmeCouriers.bookings.get` | A used operation's request, input, output or what it changes, or a used function's or action's signature, is different |
| `PackageChange.field_removed` | `AcmeCouriers.Booking.driver_phone` | A field or enum variant of a type the app uses is gone |
| `PackageChange.field_retyped` | `AcmeCouriers.Booking.weight`, or `Postcodes.UkPostcode` | A field of a type the app uses has another type or rules; or a used refined type's base or rules, or a used failure's code or kind, changed |
| `PackageChange.failure_added` | `AcmeCouriers.bookings.create.address_unverifiable` | A used operation, action or function can fail in a new way, named by the failure's code |
| `PackageChange.host_changed` | `AcmeCouriers.host` | A connected provider package's `hosts:` changed; one entry covers them all |
| `PackageChange.credential_changed` | `AcmeCouriers.credential` | A connected provider package's credential scheme changed |
| `ErasureNotPossible.data_stays` | `couriers` | A connection receives personal data and can't erase it ([Erasure at providers](15-personal-data.md#erasure-at-providers)), with no acceptance on the before side listing it |
| `ThresholdChange.raised` | `planning.todo_list.p95`, `planning.todo_list.within` | A threshold's limit is higher than the same-named threshold's on the before side, or its `within:` longer |
| `ThresholdChange.removed` | `planning.todo_list.p95`, or `planning.todo_list` | A limit is gone from a threshold; or the threshold is gone, or watches something else |
| `ThresholdChange.lowered` | `uploads.free_space_floor` | A disk store's `free_space_floor:` is lower than it was |

Two records give these checks a before side, and put what changed in
front of the reviewer: `access.jadpo_record`, who can do what, from the
permissions report, and `network.jadpo_record`, every outside host the
app can reach, from the network report. `jadpo check` keeps them at the
root beside `api/`, as it keeps the API record, and `jadpo records update`
writes them. A project with nothing for one to hold has no such file,
except that an app with a `connections:` block keeps
`network.jadpo_record`, its header alone while it reaches no host.

```text
// Generated by Jadpo from who can do what; update it with `jadpo records update`, never by hand.
record access 1

tenant Company

entity work.Project
    create CompanyRole.editor
    read CompanyRole.editor
    read CompanyRole.viewer
    tenant company_id

field work.Project.budget
    read CompanyRole.editor

action todos.transfer_todo
    who Todo.owner_id

decline policy.call_ungranted lending.borrow

copy desk.Macro.body -> desk.Reply.body

sign_in magic_link
    code_attempts: 5
    expires_after: 15m
    failed_codes_per_day: 20
```

```text
// Generated by Jadpo from the hosts the app can reach; update it with `jadpo records update`, never by hand.
record network 1

connection couriers
    for AcmeCouriers.v1
    host https://api.acme-couriers.example
    host https://sandbox.acme-couriers.example

connection main
    for database
    host config.database_url

connection pdfs
    for Gotenberg.v9
    service gotenberg/gotenberg:9.12.0-chromium@sha256:…
    host fonts.googleapis.com
```

A connection to a package Jadpo runs has a `service` line with its image
and a `host` line for each host its `outbound:` grants the service; the
service itself is no outside host.

A field's own list that lets nobody in is written `read nobody`, so it
reads apart from a field that follows its record's list. A field only the
store sets says `generated`, and one no update changes says `immutable`,
since who may set a field is policy too
([Who may set a field](09-policy.md#who-may-set-a-field)). A route made
public is read from the API record, whose route entry says
`authentication none`.

## Package upgrades
<!-- topic: package-upgrades -->

An upgrade is a change to `jadpo.lock` and `packages/`, reviewed like any
other change, its `surface.jadpo_record` diff included. The review
compares the provider operations and library declarations your app uses,
matched by package, resource and operation with the version ignored. So a
call moved from one version's connection to the next is compared, not
listed as removed and added.

- **Needs a person:** a used operation removed; a used field removed or
  retyped; a new failure on a used operation; a host or credential scheme
  changed; a service's image new or changed; a package installed from a
  third party's git repository.
- **Doesn't need a person:** new operations or optional fields,
  documentation, and changes to operations your app never calls.
- **Shown, and needing a person as a new host:** a new `outbound:` grant
  to a service, and a new connection's hosts, each a `NetworkChange`.
- **A package from git** needs a person (`PackageChange.git_source`)
  unless its repository is under one of `packages:`'s `own_sources:`
  ([Installing safely](11-integrations.md#installing-safely)).

**What counts as used** is read on the before side, since the agent has
usually fixed the compile error by the time `jadpo check` is judged: the
app's code, outside tests and comments, writing a name through the package
(`Postcodes.uk.parse`) or through a connection to it
(`couriers.bookings.get`), and the types and failures those reach through
their inputs, outputs and fields. A connection the code never writes, or
that `application { }` names elsewhere (`email: { connection: mail }`),
serves the app through a capability, so all its operations count as used.
A provider's hosts and credential scheme count once a connection reaches
the package. A package removed altogether isn't an upgrade.

Each change has its entry in [Acceptances](#acceptances), its subject
without the version. A new required input field, a new enum variant, a
failure no longer listed and a changed failure message need nobody: the
compiler stops what they would break, or nothing relied on them.

`jadpo package update <name>` prints this part of the review, and the
[approval report](17-debugging-and-review.md#reviewing-a-change) says each
in plain words. `jadpo package update <name> --plan` is the upgrade plan
[External services](11-integrations.md) refers to: the same review before
anything is installed, beside what each change record entry reaches in the
app and the compile errors and migration that would follow
([How packages are installed and
linked](11-integrations.md#how-packages-are-installed-and-linked)).
With `--to <version>` it plans that release, an older one included: going
back reads `from 2.1.0 back to 2.0.0`, and its change record is worked out
from the two surfaces, since the registry's run forwards.

### Which packages have a newer release: `jadpo package outdated`

`jadpo package outdated` lists every package the app installs, one line
each, so you can choose which to move first:

- the release installed;
- the release `jadpo package update` would take: the newest of the same
  major version at least three days old, or one marked urgent;
- the newest release of a later major version, which `jadpo package add
  <name> --to <version>` installs beside it, since a new major is a new
  package;
- each advisory against the release installed. Whether the app reaches it
  is `jadpo package audit`'s to say, since working that out checks the app.

It asks the registry for registry packages and reads the `v<version>` tags
of a git package's repository by name, and says `not checked` for a folder
or a linked checkout. It reads only what they say: it changes nothing,
compiles nothing, runs no package code and downloads no package. `jadpo
package update <name> --plan` is the plan for one package, and with `--to
<version>` for a chosen release, an older one included. It passes whatever
it finds, since an update waiting is no fault, and a registry or repository
it can't reach is said on that package's line. It takes `--json`.

```text
  package                installed  update                new major  source
  AmazonSqs.v2012_11_05  1.0.0      1.1.0                 2.0.0      git
  Postcodes.v1           1.0.0      not checked           –          folder
  Postcodes.v2           2.0.0      not checked           –          folder
  Resend.v1              1.0.0      1.1.0  1.2.0 waiting  2.0.0      registry

Advisories
  ADV-3         Resend.v1, 1.0.0 to 1.0.0: Sends the reply-to header unescaped.

✓ 2 of 4 packages have a newer release  1 advisory · 2 not checked

→ jadpo package audit  says whether the app reaches each advisory
```

`update` is the release `jadpo package update` takes, `urgent` beside one
it takes before its three days are up, and the newest still waiting them
beside it as `waiting`; `--json` gives the day it is taken from. A source
it can't reach reads `can't be reached` under `update`.

## Production builds
<!-- topic: production-builds -->

A deployable carries a small **build stamp**, not its manifest. The stamp
holds the build id, the commit, whether the tree was modified, the
compiler version, the deployable and the target. Every log event carries
it. Each fault site carries its `.jadpo` file and line as a constant, so
events already show `.jadpo` frames
([Errors point at the `.jadpo` line](17-debugging-and-review.md#errors-point-at-the-jadpo-line)).

- **The manifest is rebuilt, not shipped.** Builds are deterministic
  ([Tools](14-tooling.md)), so `jadpo incident` builds the event's
  commit, checks that the build id matches, and caches the result in
  `build/incident/<commit>.json`. Nothing is archived. A build another
  release made is rebuilt with that release, which `jadpo incident`
  fetches and checks as the launcher fetches a pinned release
  ([Fetching a release](14-tooling.md#fetching-a-release)), so an old
  build can always be rebuilt. When that release can't be fetched, the
  build is rebuilt with this one to follow its line, and the command says
  its id can't be checked, and why.
- **A monitoring product is given it.** `jadpo manifest send`, run as you
  deploy, gives the product your telemetry goes to the part of each
  build's manifest that decodes it, through [the manifest
  protocol](16-built-in-services.md#the-manifest-protocol), with the
  roles that may read it and what each sees, worked out from the grants
  ([Who may read the telemetry](16-built-in-services.md#who-may-read-the-telemetry)).
  Nothing else is uploaded.
- **No endpoint.** The deployed app reveals nothing about its structure.
  This also works for a worker with no HTTP surface.
- **Native and Wasm alike.** Nothing depends on debug information or
  unwinding: Rust Workers abort on panic with no stack, so the path comes
  from the runtime's own spans. On Workers the stamp is logged beside
  `CF_VERSION_METADATA`, so the platform's version and the Jadpo build can
  be joined.
- **Deploy only commits that stay in history**, on the default branch or
  a tag. A build from a modified tree is marked as such, and can be
  explained only from that exact tree.

## What an agent runs
<!-- topic: what-an-agent-runs -->

Every command takes `--json`, and `jadpo help --json` describes them all
([Tools for agents](14-tooling.md#tools-for-agents)).

| Job | Command | Then |
|---|---|---|
| After any edit | `jadpo check --json` | Each error says who acts (`agent` or `human`) and the next command |
| A record or migration is out of date | Nothing: `jadpo check` writes it, and says so | Commit it with the code |
| A migration needs a decision | `jadpo migrate new <purpose>`, then the decisions in its `changes.jadpo` | Commit it with the code |
| Rename anything | `jadpo rename <old> <new>` | The registry gains one line |
| What did my change do? | `jadpo approval --json` | Decisions first |
| A change needs a person | Ask them; once they agree, `jadpo acceptance new <purpose>` | Their words, quoted, are the reason |
| A check passes with a `notice_list` | Tell a person what each says | They decide whether the app means it ([What a first record holds](#what-a-first-record-holds)) |
| Look something up | `jadpo inspect <name> --json` | One node from the manifest |
| Upgrade a package | `jadpo package update <name> --plan`, then without `--plan` | Fix compile errors, then as above |
| Explain a production event | `jadpo incident <event>` | `jadpo test new --from-event` |

## Examples: an API change, a package upgrade and an incident
<!-- topic: records-worked-examples (was three-journeys) -->

### An agent removes an API field, and a person accepts it

```text
$ jadpo check
error: `api/main.jadpo_record` is out of date
  …
  next: Run `jadpo api update`, and commit the record with the code (agent)

$ jadpo api update
$ jadpo check
error: removing an output field can break clients: main.TodoSummary.priority, main.TodoView.priority
 --> api/main.jadpo_record:31:1
  …
  next: Stop and ask your user whether to accept this, saying what it allows and for whom: the decision is theirs, and a general go-ahead isn't one. Once they agree to this change, `jadpo acceptance new <purpose>` writes it, and its reason quotes their words (human)

$ jadpo acceptance new remove_todo_priority
✓ Wrote acceptances/20261020T1400_remove_todo_priority.jadpo
    main.TodoSummary.priority  ApiChange.output_field_removed
    main.TodoView.priority     ApiChange.output_field_removed

◆ decision  2 changes wait for a person's reason
  at        acceptances/20261020T1400_remove_todo_priority.jadpo:1
  next      Write your user's own words agreeing to these changes on a `///`
            line above `acceptance`, with who said them and where; without
            their agreement, stop and ask them. (human)
```

Before drafting, the agent stopped and asked its user whether clients
may lose `priority`. The user answered in chat, "Drop priority: no client
shows it", so the agent wrote that as the reason, with who said it and
where, and `jadpo check` passed; without a reason it fails
([`acceptance.no_reason`](../errors/acceptance.no_reason.md)). The agent
commits and opens the pull request. The code owner reads the diff of
`api/main.jadpo_record` and the acceptance and approves. CI passes and
the change merges. On the default branch the acceptance is now history.

### A provider package upgrade

```text
$ jadpo package update acme_couriers
✓ Updated AcmeCouriers.v2 from 2.3.0 to 2.4.0
    folder   packages/acme_couriers/v2
    source   git github.com/acme/couriers tag v2.4.0
    surface  matches its code

Changes since 2.3.0
  ~ operation bookings.create  used by the app
  ~ type Booking               used by the app
  ~ provider

Needs a person
  + bookings.create  new failure    address_unverifiable
  - bookings.get     field removed  Booking.driver_phone
  ~ host             changed        https://api.acme.example → https://api.eu.acme.example

✓ package updated  AcmeCouriers.v2 2.4.0 · 3 changed · 3 need a person

→ jadpo acceptance new upgrade_acme_couriers  writes these up for a person's reason
```

The removed field is also a compile error in `delivery_view`, which the
agent fixes first. The agent then asks its user about the three
changes, and once they agree runs
`jadpo acceptance new upgrade_acme_couriers` and writes their words as
one reason covering all three. The owner approves.

A new major version is a new package beside the old one ([External services](11-integrations.md)),
so `update` refuses it: the agent adds it, moves the calls across and removes
the old one, and `jadpo check` compares what the app used of the old
version with the new one in the same way.

### A production incident traced to source

A Worker logs a fault carrying its stamp (`build b_9a1f…`,
`commit 8d113e6`) and its `.jadpo` frames. Someone pastes it into
`jadpo incident`:

```text
$ jadpo incident
? Paste the log text  then ctrl-d on a line of its own
✗ fault  int_overflow in action price_line
  build     b_9a1f03c6d2e4 from 8d113e6, rebuilt and it matches
  then      domains/ordering/actions/price_line.jadpo:6
         5 │     var each: Points = Points(order.quantity * order.points_each)
         6 │     return Points(each * 100)
           │     ^^^^^^^^^^^^^^^^^^^^^^^^^ int_overflow
         7 │ }
  now       domains/ordering/actions/line_price.jadpo:9
            changed in 2 commits since 8d113e6
            renamed from `price_line`
  path      POST /orders  path 682 · pk_cd259c91f08f6bb1
    route     domains/ordering/routes/orders.jadpo:8
    action    place_order             domains/ordering/actions/place_order.jadpo:10
      action    price_line              domains/ordering/actions/price_line.jadpo:4
        stopped   :6  arithmetic
      stopped   :11  action price_line
  request   req_0b1e5c

→ jadpo test new --from-event <file>  captures it, saved to a file, as a test
```

"Now" comes from the registry and the current manifest: the declaration
`price_line` was born as is `line_price` now. "Path" is the event's path
number read against the rebuilt build's manifest. If another release of
Jadpo made the build, that release is fetched and rebuilds it
(`rebuilt with jadpo 0.5.2 and it matches`). If it can't be fetched, the
frames and names are still exact, because they are in the event, and the
output says that the id can't be checked, and why.

## What is built
<!-- topic: records-and-manifest-built -->

| Feature | Status |
|---|---|
| Manifest | Built: `jadpo check` writes `build/manifest.json` at `format` 2, with nodes for [project layout and modules](01-project-layout-and-modules.md), [values and types](02-values-and-types.md), [logic](03-logic.md) and [failures](04-failures.md) and their `calls`, `uses` and `raises` edges, policy's grants, field restrictions, tenancies and listed actions with `grants` and `scopes` edges, prompts, and the connections, packages, operations, hosts, lock lines, principals, sign-in, generated routes, settings, locale set, rate limits, schedules and subscribers of [Sign-in and identity](08-identity.md), [Configuration](10-configuration-and-time.md), [External services](11-integrations.md) and [Background work](12-jobs-and-events.md), and the build stamp, a `person` node for each [person entity](15-personal-data.md#the-person), listing the references its records belong through and the fields erasure keeps of their record, a `retention` node for each [retention](15-personal-data.md#retention), under its field or entity, with its period and `since:` field, and a `cache` node for each [record cache](05-data.md#a-record-cache), under its entity, with its store and `keep:` and a `uses` edge to its connection. The graph's diff classifies their changes as [Package upgrades](#package-upgrades) and the [acceptances](#acceptances) table say (`PackageChange`, `PolicyChange`). Each threshold is a `threshold` node with what it watches and its limits, and each disk store's floor one too ([What Jadpo generates from thresholds](16-built-in-services.md#what-jadpo-generates-from-thresholds)). Personal fields join as their part of the language is built. |
| Views of it | Built: the library and failure catalogues, one OpenAPI document per API in `build/openapi/`, the monitoring rules in `build/monitoring/`, and the permissions, network, provider, personal-data, schema and query reports in `build/report/` ([The `build/` folder](14-tooling.md#the-build-folder)). |
| Migrations | Built: `jadpo migrate new` writes each folder, and `jadpo check` fails while the entities and the latest snapshot disagree. Each folder is a `migration_snapshot` node in the manifest. |
| Stable identity | Built: a key is the kind and the born name, a function or type declared in a domain carries its domain, and a test's key is the file it sits beside and its sentence. `jadpo check` reads the registry, and `jadpo rename`, the `jadpo domain` commands and promotion with `jadpo fmt --layout` write it ([Tools](14-tooling.md#jadpo-rename)); a domain's line carries the keys named after it. |
| API record | Built: `jadpo api update` writes `api/<api>.jadpo_record` for each API with routes; `jadpo check` writes one that disagrees with the routes itself, and with `CI` set fails with `record.out_of_date`, naming what changed; a breaking change needs an [acceptance](#acceptances). |
| `.jadpo_record` files | Built: `jadpo check` writing each view that is missing, out of date or under its old name, and the next migration that needs no decision, outside CI; every record in the record format, the API record without `version:`, the registry as `database/identities.jadpo_record`, the header check, `record.out_of_date`, `record.edited` and `record.format_newer`, a view Jadpo could have written judged out of date rather than edited, `jadpo records` and `jadpo records update`, the `.gitattributes` lines `jadpo new` writes, the record grammar in the VS Code extension, `jadpo lsp` serving a record's errors, outline, folding and file links, and each ledger line added since the base checked to be one its command could write: a registry line against the base commit's build, a lock line against the release the base locked ([Checking a record](#checking-a-record)). |
| Event records | Built: one view per domain with events, `domains/<domain>/events/events.jadpo_record`, written by `jadpo records update` and checked as the API record is; what [The event record](12-jobs-and-events.md#the-event-record) records, and its breaking changes need an [acceptance](#acceptances). |
| Access and network records | Built: `access.jadpo_record` and `network.jadpo_record` at the root, written by `jadpo records update` and checked as the API record is ([Acceptances](#acceptances)). |
| Acceptances | Built: `jadpo acceptance new <purpose>`, the before side read from git (`--before` on `jadpo check`), matching, the `///` reason and history, for `ApiChange` (the API and event records), `PolicyChange` (widenings, routes made public, security declines, sign-in settings past their limit), `PolicyChange.field_copied` (a field copy approved), `DomainChange.created` and `.renamed`, `NetworkChange.host_added` and `.border_router`, `PackageChange.git_source`, an upgrade's `PackageChange`s ([Package upgrades](#package-upgrades)), `ThresholdChange` (each domain's `monitoring.jadpo` and `app.jadpo`'s disk floors read from git) and `DataChange` (read from the migrations a change adds, [Removing data](05-data.md#removing-data)). And `ErasureNotPossible`, which says how things stand rather than what changed, read from [where personal data goes](15-personal-data.md#where-personal-data-goes). The before side's records are read in today's names, so a domain renamed, split or merged keeps its events, grants and thresholds. A service's image new or changed is `PackageChange.service_image`, read from `network.jadpo_record`'s `service` lines. |
| Lock and package surfaces | Built. The lock is a ledger read and checked like the others, and `jadpo check` holds each installed package to its line and digest ([External services](11-integrations.md) gives the digest), and its `jadpo version` pin to the line `app.jadpo` names. `jadpo toolchain pin` and `unpin` write the pin, and the package commands and `jadpo records update` keep it. `jadpo package add`, `update`, `remove`, `link` and `unlink` write it, each line through the ledger's writer, sorted; `git` lines record the repository as written, the tag and the tag's commit, `path` lines a folder relative to the root, and a `link` line replaces the package's line while the replaced one waits in `.jadpo/links` (git-ignored, in the lock's own format) for `unlink`. Two versions of one package are locked side by side, each on its own line, and `update` names the version while two are held. A package surface is `record surface 1`, a view written by `jadpo package check` in a package's own repository, verified at install against its package's code, and read by `jadpo package show`; installed, a surface is held by its package's digest rather than regenerated, so `jadpo records` doesn't list it, and an own integration's is written to `build/providers/` ([External services](11-integrations.md)). `jadpo package update` prints the surface's changes, each entry the app uses marked `used by the app`, and this page's review under `Needs a person`, the same list `jadpo check` asks an acceptance for; a package installed from git needs `PackageChange.git_source`. |
| Build stamp | Built for native and Workers deployables: `jadpo build` writes the build id (`b_` and twelve hex digits of a SHA-256 over the deployable's program digest, the compiler, the target and `jadpo.lock`), the commit, whether the tree was modified, the compiler, the deployable and the target into the binary or module as a constant, and every event it logs carries them ([A native deployable](14-tooling.md#a-native-deployable), [A Workers deployable](14-tooling.md#a-workers-deployable)). `jadpo check` writes the manifest's `source` (`commit`, left out when git doesn't track the project, and `modified`) and `deployables`, each deployable's target, build id and the disk stores that keep it on one server (`one_server`), which digests a declared deployable's declaration too, so two deployables of one app never share one ([Declared deployables](14-tooling.md#declared-deployables)); a project with errors has none. |
| Approval | Built: `jadpo approval` builds the before side, keeps its manifest and writes [the report](17-debugging-and-review.md#reviewing-a-change) to `build/review/`. |
| `jadpo inspect` | Built: the manifest from the graph `jadpo check` builds, or one node and its fields ([Tools](14-tooling.md#jadpo-inspect)). |
| Package upgrade plans | Built: `jadpo package update <name> --plan`, with `--to <version>` for a chosen release, an older one included ([Package upgrades](#package-upgrades)). |
| `jadpo package outdated` | Built: every installed package's newer releases and advisories, listed from the registry and git tags alone ([Which packages have a newer release](#which-packages-have-a-newer-release-jadpo-package-outdated)). |
| `jadpo incident` | Built: the event's commit rebuilt from git, with the release of Jadpo its stamp names, fetched as a pinned release is when it isn't this one, its build id checked and the result kept in `build/incident/<commit>.json`, the line followed to where it is now by its key, and the event's path drawn against the build ([Production incidents](17-debugging-and-review.md#production-incidents-after-the-code-has-changed)). |

## Errors

- [`acceptance.base_missing`](../errors/acceptance.base_missing.md)
- [`acceptance.edited`](../errors/acceptance.edited.md)
- [`acceptance.invalid`](../errors/acceptance.invalid.md)
- [`acceptance.missing`](../errors/acceptance.missing.md)
- [`acceptance.no_reason`](../errors/acceptance.no_reason.md)
- [`acceptance.unmatched`](../errors/acceptance.unmatched.md)
- [`migration.drop_not_accepted`](../errors/migration.drop_not_accepted.md)
- [`record.out_of_date`](../errors/record.out_of_date.md)
- [`record.edited`](../errors/record.edited.md)
- [`record.format_newer`](../errors/record.format_newer.md)
