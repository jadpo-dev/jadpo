# Jadpo's documentation

How Jadpo's documentation is written, built and delivered, to people and to
coding agents. The site at jadpo.dev is built in its own repository from
the docs bundle this one publishes; this page is the contract between the
two. How the pages themselves are written is the
[writing guide](writing.md). Releases are switched off until the steps
under [Versions and releases](#versions-and-releases) are done.

## Who reads it

- **Agents writing Jadpo apps.** They read the least they can: a primer,
  then the few sections a task needs, then an error's page when the
  compiler reports one. No model has seen Jadpo, so the docs are their
  only source.
- **People new to Jadpo.** They start on the [Learn path](learn/README.md),
  which builds one app a page at a time in the order its ideas depend on
  each other, never on the area pages.
- **People writing Jadpo apps.** The same content as pages: the Learn
  path, then the reference by topic.
- **People and agents changing the language.** The area pages in full,
  with their design notes.

## Where the content lives

In this repository, versioned with the compiler. The gate compiles every
example on every page, a future `jadpo docs` ships exactly its own
version's docs, and compiler errors name rule IDs that must match the error
pages; none of that holds if the content lives anywhere else. The site
repository renders and hosts; it never edits content.

An area page keeps every rule an app author needs, and a short "What is
built" table near its end; its notes hold the Decisions table, how the area
fits the rest of the language, what it carried to other areas and the
questions still open. Every compiler rule has its page, one only a command
raises saying "No example yet." until it has one, and a diagnostic's
`help:` line is that page's address on the site
(`https://jadpo.dev/docs/errors/failure.kind_required`); its
area page lists it under `## Errors`.

| Content | Source |
|---|---|
| Primer: layout, syntax essentials, the constructs nearly every app uses, a project to run, where to look next; about 3,000 to 5,000 tokens | `docs/primer.md` |
| The Learn path: its outline, then one page per step of one app | `docs/learn/README.md`, `docs/learn/NN-*.md` |
| Guides: their index, then one page per common job, each its own project | `docs/guides/README.md`, `docs/guides/NN-*.md` |
| How user pages are written | `docs/writing.md` |
| The language, by topic | the area pages, `docs/language/NN-*.md` |
| How the reference is grouped for a reader | `docs/reference.toml`, under [The reference's manifest](#the-references-manifest) |
| One page per compiler error | `docs/errors/<rule.id>.md` (examples), with the rule's summary from the compiler's catalogue (`jadpo help --json`) |
| Why the language is the way it is | each area's design notes, `docs/language/notes/NN-*.md`, kept apart from what an app author reads |
| Commands | generated from `jadpo help --json` |
| Standard types | each type's own words in `crates/jadpo-std/src/standard/pages/`, with its shape, JSON, storage and operations from the compiler's data and its golden file, rendered by the compiler (`jadpo help <Type>`, `jadpo help types --json`) |
| Teaching projects | `examples/` |
| The agent skill: how a coding agent writes Jadpo apps | `docs/agent-skill/skills/jadpo/SKILL.md` |
| The Claude Code and Codex plugin that holds the skill, and the marketplaces that list it | `docs/agent-skill/.claude-plugin/plugin.json`, `docs/agent-skill/plugin.json`, `docs/agent-skill/README.md`, `.claude-plugin/marketplace.json`, `.agents/plugins/marketplace.json` |

## Topic IDs

Every section an app author reads has a topic ID: lowercase kebab case,
unique across the docs, independent of the area that holds it
(`translations`, `migrations`, `passkeys`). An ID is declared in the source
next to its heading and is never reused. Moving a section to another area,
or regrouping the areas, changes no ID and breaks no link. An ID changes
only when it reads badly, and then the old one stays in the declaration,
reaching the same page for good:

```markdown
## Capabilities the built-in services use
<!-- topic: built-in-service-capabilities (was capabilities-on-this-page) -->
```

Error pages use the rule ID itself (`data.migration_missing`), commands
`jadpo-<command>` (`jadpo-check`) and the primer `primer`. A Learn page
is one topic: its ID stands on the line after its `#` heading
(`learn-first-route`), and the outline's is `learn`. A guide is one
topic too, `guide-` and the job (`guide-add-sign-in`), and the guides'
index is `guides`; the prefix keeps a guide's ID clear of any reference
topic's. A standard type's page is `type-` and its name in kebab case,
a capital after a lower-case letter or a digit starting a word
(`type-money`, `type-uk-sort-code`, `type-h3-cell`), and their index is
`types`. The docs check fails a type's ID that clashes with any other.

The declaration is an HTML comment on the line after the heading, which
GitHub doesn't show and which leaves the heading's own anchor alone:

```markdown
## Declaring a failure
<!-- topic: declaring-a-failure -->
```

Each `#` and `##` heading of an area page is a topic, but `## Errors`,
which only lists the area's error pages; a topic runs to the next. The
docs check (`tools/docs/language_docs.py`) fails on a topic with no ID, an ID
or old ID that isn't kebab case or is used twice, an ID line anywhere else,
and a topic over 3,000 words as the bundle gives it, which is split. It
also fails an area page that names an area or a question by number, as
in "(area 8)", "area 8's" or "question 2", outside code. The design notes
are exempt, since that is where question numbers belong. A new topic also
adds its line to [the reference's manifest](#the-references-manifest), and the
check says so until it does.

## The bundle

Each release, and each merge to `main`, produces a docs bundle: the
built form the site and `jadpo docs` both read, so neither parses the area
pages.

```text
bundle/
  index.json                   one entry per page
  nav.json                     how the reference is grouped, as a tree
  primer.md
  learn/<id>.md                the Learn path: the outline, then each page
  guides/<id>.md               the guides: their index, then each guide
  topics/<id>.md               one per topic ID
  types/<id>.md                the standard types: their index, then one per type
  errors/<rule.id>.md          one per catalogue rule, example or not
  commands/jadpo-<command>.md  generated from jadpo help --json
  landings/<id>.md             one per node of the manifest with no page of its own
  skills/jadpo/SKILL.md        the agent skill, outside index.json
  releases/<X.Y.Z>.md          each release's notes, outside index.json
```

The release notes are `docs/releases/`, copied byte for byte. The site shows
them at `/changelog`, newest first, reading each file's `# Jadpo X.Y.Z` heading
and its `Released D Month YYYY.` line.

`index.json` is `{ "version": "<jadpo's version>", "pages": [...] }`, in
the order above: the primer, the Learn path in reading order, the
guides in their index's order, topics in the areas' order, the standard
types' index then each type from A to Z, errors, commands, landing pages. Each
entry has `id`, `kind`
(`primer`, `learn`, `guide`, `topic`, `type`, `error`, `command`, `landing`), `title`, a one-line
`summary` (a page's first sentence, or the manifest's line for it, a rule's
catalogue summary, a command's own), `tokens` (an estimate: a quarter of the page's
characters), `hash` (`sha256:` and the hex digest of the page's
markdown), the `area` it comes from (`null` for the primer, the Learn
path, the guides and a landing page, 14 for a command, and for a standard type
the area its description cites, 19 for most), and the IDs its own text `links`
to: a topic's contents and status line, which the manifest writes, don't count,
and a landing page's rows do. A renamed topic's
entry also has `aliases`, its old IDs; no other entry has the field. A
page the [reference's manifest](#the-references-manifest) places (a topic, a
standard type, a command) also has its `group` and its `page`, each a title,
`page` being `null` directly under a group, and its `status`; no other entry
has those, but for a guide's `group`, the heading it sits under on the guides'
index. A
page's path follows
from its kind and ID. `learn` and `guide` pages are the user layer, and `topic`
pages the reference; each area's "What is built" topic is titled
`What is built: <area>`.

Pages are plain markdown. A topic's heading is its page's `#`, its hidden
blocks (`hidden`, the support code its examples compile with) are left
out, a Learn page's front matter too, each code fence keeps only its
language (`jadpo`, `text`), the docs check's attributes after it
(`check project=… file=…`, `fragment`, `output`) left out, so the site
shows the fence as it is, and its relative links are by ID (`passkeys.md`,
`../errors/failure.kind_required.md`), keeping an anchor within the page;
a link to anything else, design notes included, names the file on GitHub's
`main`. The docs check holds every relative link to a page in the bundle and
its anchor to a heading of that page; a link into a section no page keeps,
such as `## Errors`, goes to the page. The site's build fails on any internal
link that doesn't resolve, so a broken link stops a build on either side. An error page leads with its rule's summary, area and who usually
decides the next step, and leaves out the page's first sentence when it is
that summary; a command's page is its usage, arguments, flags,
examples, the flags every command takes and what `--json` gives (the
same on each page), and errors. The primer is `docs/primer.md` with its hidden blocks
left out; the docs check compiles its every example, refuses a `fragment`
in it and keeps it to 3,000 to 5,000 tokens, its words times 1.3. What
a release ships isn't prose on these pages: `tools/docs/agent_guidance.py`
writes the primer's `## Not built yet` from the areas' "What is built"
tables, and the first Learn page's `## Install it` from
`dist-workspace.toml`, and the gate fails when they are stale or when
another line of either says how to get `jadpo` by hand. A
Learn page shows only the files it adds or changes; the docs check
compiles and tests its project as the pages before it built it, less
what its front matter `removes:`, making the migrations and the API
record as the reader's commands do. A guide's project is its own blocks
alone, the `hidden` ones among them, checked and tested the same way.
The primer, the Learn path and the guides also keep the
[writing guide](writing.md)'s mechanical rules.

A standard type's page is generated on every docs build, so it lists
exactly what is built. The compiler renders it, and `jadpo help <Type>` prints
the same page offline, so the two can't differ (`crates/jadpo-cli/src/type_page.rs`).
What a person wrote is in `crates/jadpo-std/src/standard/pages/`, one file for
each type group: what it is, when to use it and what to use instead, a working
example, and what is good to know. The rest comes from the compiler: each
type's entry under `jadpo help --json`'s `types` (its group, what it holds, its
fields or variants with which are required, its rules across parts, its text
form, its JSON and storage, the options `text.format` takes, whether `<` takes
it, the release that added it), the operations that take or give one under
`operations`, and each form its examples take from its golden file in
`crates/jadpo-interp/tests/goldens/standard/`, which the golden test holds to
the codecs. Its parts are in the order [the writing
guide](writing.md#how-a-standard-types-page-reads) sets. A test in `jadpo-std`
fails when a type has no entry, and the docs check compiles and runs every
example with `jadpo test`, and fails a page using a word the writing guide
rules out.

The index lists every type from A to Z, with its group as a column and the
line saying what it is, since a reader looks for a name. It is the only list
of the types: `jadpo help types` is the same list, and with `--json` each
type's page, which the bundle publishes. The groups are the compiler's
(`crates/jadpo-std/src/standard/groups.rs`), and each has a landing page holding
its types. A type's `links` in `index.json` hold that page too, so its page can
point to its group. Every type's name in the guides, the Learn path, the primer,
[How standard types are named, and what is left
out](language/19-standard-library.md#how-standard-types-are-named-and-what-is-left-out)
and [Built-in types](language/02-values-and-types.md#built-in-types) links its
page in the bundle.

No page lists the types by hand. The docs check fails a table headed by group
and types, a table naming more than 40 of them, and a page saying how many there
are (`hand_type_table_problems`). The one exception is the record of which
release added each, `| Release | Standard types it adds |`, which a compiler test
reads.

`python3 tools/docs/language_docs.py --bundle <dir>` builds it; the gate builds
it into `build/docs-bundle/`, and every push to `main` builds it again and
keeps it as the `docs-bundle` artifact (`.github/workflows/docs-bundle.yml`). A release attaches the bundle to its GitHub
Release.

## The reference's manifest

The area pages are the language's order, which is how the people changing it
read it. A reader looks by subject, so `docs/reference.toml` says how the
reference is grouped: ten groups, each with its pages and sections, placing
every topic exactly once. Text stays on its area page, and files, area numbers
and `area` in the index don't change. A topic's title is its heading's, so a
page has one name wherever it shows.

A node (a group, a page or a section) has a `title`, and any of these:

| Key | What it does |
|---|---|
| `id` | Its landing page. A topic of that ID is placed by it. An ID no page has is a landing page the bundle makes, which needs a `summary`, and it can't be a renamed topic's old ID, which already redirects |
| `summary` | One line on the node; without it, its landing's or its first topic's |
| `topics` | Its topics in reading order |
| `details` | Its exact rules and internals, listed after its usage |
| `built` | Its "What is built" topics, which stay out of the sidebar |
| `types` | One of the compiler's groups of standard types, listed after its topics |
| `commands` | The commands it lists, by name, after its topics. A command is in one place, the heading it is most used under, whichever other topics mention it |
| `status` | The "What is built" rows it reports, each `<area file>: <the start of the row's first cell>` |
| `missing` | What a partly built node lacks, in a short phrase |
| `status_column` | The word for its rows, on the one landing whose table has a column for each row's status |
| `href` | Only for a page the site writes itself: `/docs/errors` |

`[topic_summary]` gives a topic the line its first sentence doesn't manage, and
every list of pages shows it. `[topic_status]` gives a topic rows of its own, in
the same form. A status is
never written here: it comes from the first words of the row, `built`, `partly
built` or `not built`, several rows saying `partly built` unless they agree. A
topic's status is its own rows'. Without any, a node not built passes that on to
everything under it, and otherwise its status goes on its landing or its first
topic only, since the rest of a partly built page may be wholly built.

The docs check fails a topic in no place or in two, an ID no topic has (saying
the new ID when a renamed topic's old one is named), a status row that is gone
or matches two, a row whose status starts with anything else, a partly built
node with no `missing`, a "What is built" topic outside `built` or anything else
in it, a compiler group of types in no place or two, a command in no place or
two, a key nothing reads, and a node placing nothing.

### Landing pages and status lines

The bundle writes these from the tree below, so a page's contents can't drift
from the sidebar, and nothing goes into a topic's source.

A node's page is its `id`'s, or without one its first topic. Under that page's
intro, before its first `##`, is a table of what the node holds: its topics and
its pages or sections, each with its summary, and a line linking its "What is
built". A status shows as `▲ partly` or `○ not built` beside the name, or in a
column with what's missing on a node with `status_column`. A group's row for a
page with sections of its own also links those. A node's `details` come last, in
a `## Details` block. A group of types has `## Topics` and `## Types`, the types'
index adds `## By group` and `## About standard types` above `## A to Z`, and
Commands has a `##` for each of its sections with its commands under it.

A page not wholly built opens with one line straight under its title, in its
Markdown as on the site, and a page wholly built has none:

```markdown
**Partly built.** Missing: `bot_check:`. See [What is built](built-in-services-built.md).

**Not built.** This page is the design; Jadpo doesn't do this yet. See [What is built](built-in-services-built.md).
```

`missing` goes on the page that opens the node. Elsewhere on a partly built node
a page with rows of its own says "Some of this isn't built yet."

The docs check fails a node with no page, a node's page not linking something
directly in the node (`landing_problems`), a page not wholly built without its
line straight under its title, and a line on a page wholly built
(`status_line_problems`). A summary is always of what a person wrote, never of
what the bundle added.

`nav.json` is the manifest worked out, so the site reads neither the manifest
nor the tables:

```json
{
  "version": "<jadpo's version>",
  "groups": [
    {
      "id": "built-in-services",
      "title": "Built-in services",
      "summary": "…",
      "href": "/docs/built-in-services",
      "status": null,
      "missing": null,
      "status_column": "Service",
      "topics": [],
      "details": [],
      "built": [
        { "id": "built-in-services-built", "kind": "topic", "title": "…", "summary": "…",
          "href": "/docs/built-in-services-built", "status": null }
      ],
      "children": []
    }
  ]
}
```

Every node has those keys, `children` holding its pages or sections in the same
shape, to any depth; `topics`, `details` and `built` hold entries in the shape
shown. A `kind` is `topic`, `type` or `command`. A node's `id` is `null` when it
has no landing of its own. `href` is always a page that exists: its landing, or
without one its first entry. A node's own landing topic isn't in its `topics`.
`missing` is `null` unless `status` is `partly built`, and `status_column` is
`null` unless the manifest gives it.

A bundle from before this has no `nav.json`, no `landings/`, no status lines and
no `group`, `page` or `status`.

## What the site serves

| Path | What |
|---|---|
| `/llms.txt` | A short index: what Jadpo is, the primer's URL, the guides, the reference's groups, how to find a page by rule, the version |
| `/docs/primer`, `/docs/primer.md` | The primer, as HTML and as markdown |
| `/learn`, `/learn/<id>`, `.md` | The Learn path: the outline, then each page, with previous and next in the index's order |
| `/guides`, `/guides/<id>`, `.md` | The guides: their index, then each guide |
| `/docs/<id>`, `/docs/<id>.md` | A topic, a command or a landing page |
| `/docs/<old-id>`, `.md` | A permanent redirect to the topic whose `aliases` hold it |
| `/docs/types`, `/docs/types/<id>`, `.md` | The standard types: their index, then each type |
| `/docs/errors/<rule.id>`, `.md` | An error's page; reached from a compiler error, not listed in navigation |
| `/docs/index.json` | The bundle's index, for tools |
| `/.well-known/agent-skills/jadpo/SKILL.md`, `/.well-known/agent-skills/index.json` | The agent skill, and the index that lists it |
| `/v/<version>/…` | The same paths for one release, its links staying under `/v/<version>/`; immutable, cached for good |
| `/…` without `/v/` | The latest release; short cache, `ETag` from the page's hash |

The markdown copy is the bundle's file served as `text/markdown`, with its
relative links written as the site's addresses (`/docs/passkeys.md`), as the
HTML's are, so each resolves from where the copy is served. A page's `hash`
is of the bundle's file. There is
no single file of all the docs: no agent can use a million tokens. A
newcomer is sent to the Learn path first; the area pages are the
reference, in the areas' order. The guides come from the bundle too,
as pages of kind `guide`, so the site keeps no task list of its own.

## The agent skill

`docs/agent-skill/skills/jadpo/SKILL.md` is a skill in the standard `SKILL.md` format,
for a coding agent that writes Jadpo apps (it does not cover changing
Jadpo). Its front matter has a `name`, `jadpo`, and a one-line
`description`. Its body tells the agent to read the primer and `llms.txt`
first and find pages through a guide or a group of the reference; to read
the catalogues before adding code and run `jadpo impact` before changing
anything shared; to run `jadpo check --json` and `jadpo test --json` and
read the error document and what `(agent)` and `(human)` mean; to stop
for the owner only at a `(human)` step or an acceptance, choosing and
writing down a reading of whatever else a request leaves open, and leaving
the project passing `check` and `test` before a stop; to ask
before an acceptance and write the owner's own words as its reason; to make a
fixed value a constant or a setting, never both; to merge `main` and check
before pushing when agents work in parallel; and to report a bug in Jadpo
through the user, as "Using Jadpo" in `AGENTS.md` says ([Tools for
agents](language/14-tooling.md#tools-for-agents)).

Every `jadpo` command the skill names is one `jadpo help --json` lists,
and so is the action it names of a command that takes one: the docs check
confirms both. The skill is versioned with the language: a release's
bundle holds the skill of that release. Its links are full URLs, because
the bundle's text is served as it is.

The bundle holds it at `skills/jadpo/SKILL.md`, with no entry in the
bundle's index. It is the file as written, but for its links to the site:
each one to the newest copy, such as `https://jadpo.dev/docs/primer.md`, is
put under the release's own `https://jadpo.dev/v/<major>.<minor>/`, so a
release's skill sends an agent to that release's primer, `llms.txt` and
topics. A link already under `/v/` stays as written. The site serves that
file as it is (the `ETag` from its hash) at
`/.well-known/agent-skills/jadpo/SKILL.md`, and
builds `/.well-known/agent-skills/index.json` from the front matter: for
each skill its `name`, `description`, `type` (`skill-md`), `url` and
`digest` (`sha256:` and the hex digest of the file). `/v/<version>/…`
serves the release's own copy. The site's `llms.txt` links the skill.

So each link of the skill goes to a release's page: one to the newest
copy, to the latest release's, and one under `/v/X.Y/` to the newest
release of that line. The docs check refuses a link to a topic, guide,
Learn page, landing page, error page or the primer that the release has
no page for, reading the release's pages from its tag's own files, so a
topic added on `main` is linked only once a release has it. On the
release pull request the release is the bundle being built, which the
check already holds, and a clone without the tags checks nothing. A
command's or a standard type's page comes from the release's compiler,
which the check doesn't have, so it doesn't hold those.

### The plugin

`docs/agent-skill/` is also a plugin, `jadpo`, for Claude Code and for
Codex, holding the skill as written: both tools load a plugin's skills
from `skills/<name>/SKILL.md`, so the one file is the skill of both and
there is no copy to keep in step. `.claude-plugin/plugin.json` is its
Claude Code manifest, and `plugin.json` at the folder's root its Codex
manifest, in the Agent Plugins format (its `$schema` is
`https://agent-plugins.org/schemas/1.0.0/plugin.schema.json`, which
makes Codex read it). Its `README.md` says what the plugin does and how
to install it.

The repository is the plugin's marketplace, also `jadpo`, for each tool:
`.claude-plugin/marketplace.json` for Claude Code and
`.agents/plugins/marketplace.json` for Codex both list the plugin with
the source `./docs/agent-skill`, so an install copies that folder alone.
`claude plugin marketplace add jadpo-dev/jadpo` adds it and
`claude plugin install jadpo@jadpo` installs it; in Codex it is `codex
plugin marketplace add jadpo-dev/jadpo` and `codex plugin add
jadpo@jadpo`. The repository's own `.agents/skills/`, the design skills
its contributors use, is outside the plugin's folder, so no install
holds them. Each manifest's `version` is Jadpo's: release-please writes
them with the others (`release-please-config.json`), and
`tools/release/versions.py --check` fails while one differs from
`Cargo.toml`'s, so an installed plugin is offered an update at each
release. The docs check holds the rest: each manifest names the plugin
as the skill is named, and each marketplace lists it at its folder.

## How an agent uses it

1. A project made by `jadpo new` holds a short `AGENTS.md`: what Jadpo
   is, the version the app declares in `app.jadpo`, where the docs are, a
   working method, the closest example for each feature at that `jadpo`'s
   own release and what isn't built yet
   ([`jadpo new`](language/14-tooling.md#jadpo-new)). Agents
   load that file on their own.
2. The agent reads the primer and `llms.txt` once per session. They are the
   same every time, so prompt caching keeps them cheap.
3. For a task it follows the guide for that job, if there is one. Otherwise
   it opens the page of the task's group in `llms.txt`, which lists what is
   in the group, and fetches only the topics it needs.
4. A compiler error names its rule; the agent reads that rule's page only if
   the error's own reason and fix are not enough.
5. It reads the version its app declares, under `/v/<version>/`.

An agent's first read stays small: the primer and `llms.txt` together are at
most 9,000 tokens, a quarter of their characters as the bundle's index counts
them. The docs check holds the primer and this repository's `llms.txt` to that,
and the site's build holds the `llms.txt` it writes. Each counts the primer as
it serves it.

`index.json` is for tools, and an agent never reads it whole: it is about 190,000
tokens. The docs check fails anything that tells an agent what to read and sends
it to the whole file, and the site's build does the same for its own pages. 0.1's
and 0.2's released `AGENTS.md` files still name the file, so it stays served.

`llms.txt` in this repository links the raw files on GitHub, for an agent
working from a checkout; some agents cannot fetch from GitHub, which is
why the site serves the bundle.

### An assistant that cannot fetch the site

In the Gemini web app on a computer, use **Add file, More uploads, Import
code** and enter `https://github.com/richardwillars/jadpo`. Google's
[GitHub import documentation](https://support.google.com/gemini/answer/16176929?hl=en)
says the GitHub app cannot read a repository merely from a URL in the
prompt. An import takes one repository per chat, up to 5,000 files and
100 MB, and is a snapshot that does not sync later changes.

The Gemini API's [URL context tool](https://ai.google.dev/gemini-api/docs/url-context)
fetches the public URLs you supply but does not follow their nested links.
Supply the individual pages the task needs and check that they were
retrieved. If neither works, attach the primer and the pages the task
needs, or use a local clone with a file-reading coding agent.

## Versions and releases

- One version for the language, compiler and runtime, in semantic
  versioning from 0.1.0: until 1.0, a breaking change raises the minor
  number.
- Each pull request's Conventional Commit type sets the change: `fix` a
  patch, `feat` a minor, `feat!` a breaking change. Claude chooses it and
  writes it as the pull request's title. A pull request merges with
  squash: one commit on `main`, its message the
  title, which is what release-please reads. CI
  (`tools/checks/commit_type.py`, in `.github/workflows/commit-type.yml`) fails a
  title that isn't a Conventional Commit and a language change under a title other than `feat` or `feat!`: a spec
  example giving a different result for the same source (its `expect=` or
  its output block, on any page under `docs/` or in `README.md`), or a
  rule entering or leaving the catalogue.
- release-please (`release-please-config.json`,
  `.github/workflows/release-please.yml`) keeps a release pull request with
  the next version and its notes; merging it tags `vX.Y.Z` and makes a
  draft GitHub Release holding the notes. Claude merges it, except 0.1.0,
  which a maintainer checks first. Release notes live on the Release, not in a
  changelog file.
- release-please writes the version into `Cargo.toml` and the extension's
  `package.json`. The workflow then runs `tools/release/versions.py` on
  the pull request's branch, which brings the files that repeat it into
  step, each workspace crate's entry in `Cargo.lock` (by
  `cargo update --workspace`, nothing else moving) and the extension's
  `package-lock.json`, and pushes them, so the release pull request
  passes CI with no hand edits.
- Every pull request rehearses the next release: CI's `release` job
  (`tools/release/rehearsal.py`) moves a copy of the checkout to the next
  minor version as release-please would, runs the same
  `tools/release/versions.py`, builds `jadpo` with `--locked`, and runs
  the docs check and the teaching examples with it. A change that would
  break the release pull request fails on its own. No page names the
  release line, so moving it breaks none ([docs/writing.md](writing.md),
  "The release line").
- The rehearsal also holds the next version's `jadpo` to what is already
  published (`tools/release/packages.py`, in CI only): each `package-*`
  repository of `jadpo-dev` passes `jadpo package check`, and each package
  installs from jadpo.dev. A problem is a warning on an ordinary pull
  request, which shows the change that breaks a package, and fails the
  release pull request. A fix that only the next version accepts can't
  merge in the package's repository before the release, so push it to a
  `next-jadpo` branch there, which is checked instead of the default one,
  and publish it once the release is out.
- An app's data moves to the next release with nothing for a person to
  decide. `crates/jadpo-cli/tests/released_data.rs` holds every change to
  databases earlier releases left: each folder
  `crates/jadpo-cli/tests/fixtures/released-<version>/` is a small app and
  a dump of its database, both written by that release. The current
  `jadpo` checks the app, migrates the database, reads every record as the
  release did, handles the event it stopped in the middle of, and writes
  on. A release that changes what a database holds adds a folder, made
  with the released binary, and none is edited: a change that needs one
  edited breaks someone's app.
- jadpo.dev has to be ready before a release goes out
  (`tools/release/site_rehearsal.py`). When the release pull request is in
  the merge queue, CI's `website` job has the website's
  `release-rehearsal.yml` build the site from this release's docs, hold the
  code and compiler output on its own pages to this release's `jadpo`, and
  check that those pages have been read against the release. A maintainer
  can release anyway by putting the label `website-can-wait` on the release
  pull request; the problem is then a warning.
- The registry behind jadpo.dev is a Jadpo app, `registry/` in
  `jadpo-dev/jadpo-website`, and moves to each release
  (`tools/release/registry.py`). When the release pull request is in the
  merge queue, CI's `website` job builds this release's `jadpo` and has
  the website's `registry-upgrade.yml` move the registry to it, test it and
  build it, keeping nothing. When the registry needs a change to its code or a
  person's acceptance, make it on that repository's `registry-next-jadpo`
  branch. Once the release is out, the same workflow moves the registry on
  staging, then in production, and puts back the version before if either
  deploy fails.
- A release carries the Matter trust store (area 11, "The trust store"),
  whose production half is read from the CSA's ledger by
  `python3 tools/release/matter_trust_store.py`, run and merged in a
  pull request of its own before the release pull request merges;
  `--test` reads the test half from connectedhomeip's
  commit the script pins. The gate never reads the ledger: its release
  step (`--check`) says how old the store is, and fails on
  release-please's pull request (`JADPO_RELEASE_PULL_REQUEST`, set by
  CI's `release` job) once it was read more than 30 days ago.
- The release then gets the docs bundle as `docs-bundle.tar.gz`, and
  dist's workflow (`.github/workflows/release.yml`) builds the installers,
  attaches them, publishes the release, then the Homebrew formula and the
  npm package.
- jadpo.dev is built and deployed as soon as the release is published
  (`.github/workflows/website.yml`), and the workflow fails if the site
  doesn't offer the new version within ten minutes. The site then has the
  release's own docs at `/v/X.Y/`. If it fails, fix the site and run the
  workflow again for the tag. The same workflow moves the registry to the
  release.
- The VS Code extension (`editors/vscode`) is packaged at the release's
  version and attached to the release, then published to the VS Code
  Marketplace and Open VSX once the release is out
  (`.github/workflows/vscode-extension.yml`); release-please keeps its
  `package.json` version in step.
- An app declares the release line it is written for in `app.jadpo`, as
  `application { jadpo: "X.Y" }`; the installed `jadpo` runs that line's
  release, and a `jadpo` that can't refuses an app on another line (area
  1, "The root"; area 14, "Which jadpo runs").
- Releases need these, set by a maintainer; each part is off until its
  switch is set:
  - release-please runs only when the repository variable `JADPO_RELEASES`
    is `on`, with a `RELEASE_PLEASE_TOKEN` secret, so its pull requests run
    CI.
  - dist's workflow publishes the Homebrew formula (`jadpo.rb`) to the
    `jadpo-dev/homebrew-tap` repository with a `HOMEBREW_TAP_TOKEN`
    secret that can write to it (users run `brew install jadpo-dev/tap/jadpo`),
    and the npm package `@jadpo/jadpo` to npmjs.com
    through trusted publishing (OIDC), which needs no token: npmjs.com is
    configured to trust `jadpo-dev/jadpo`'s `release.yml` for the package.
    Both run after the release is published and skip prereleases.
  - The extension is published while the repository variable
    `JADPO_VSCODE_PUBLISH` is `on`, through trusted publishing on both
    stores, which needs no token: the Marketplace publisher `jadpo` has a
    trusted publishing policy for `vscode-extension.yml`, and the Open VSX
    namespace `jadpo` a trusted publisher for it.
  - The site's deploy needs a `WEBSITE_DEPLOY_TOKEN` secret: a
    fine-grained token for `jadpo-dev/jadpo-website` alone, with Actions
    read and write and nothing else, so it can start the site's build and
    can't change its code.
  - The egress gateway's container image (`deploy/gateway/`), which a
    service run by Jadpo reaches its granted hosts through, is built for
    amd64 and arm64 and tested with the release's own `jadpo` on each
    release and on each pre-release's tag, and pushed to
    `ghcr.io/jadpo-dev/gateway` at the release's version, the one that
    `jadpo` runs, while the repository variable `JADPO_GATEWAY_PUBLISH` is
    `on`, with the workflow's own token.
  - The verifier's container image (`deploy/verifier/`) is built and tested
    on each release and on each pre-release's tag (`v0.5.0-rc.1`), and
    pushed to `ghcr.io/jadpo-dev/verifier` while the repository variable
    `JADPO_VERIFIER_IMAGE` is `on`, with the workflow's own token, a
    pre-release also moving the image's `pre-release` tag. The registry runs the verifier on Cloudflare Containers, from
    the jadpo.dev repository: its CI builds the image from
    `deploy/verifier/Dockerfile` with the newest release's own `jadpo`, checked
    against its attestation, and deploys it behind a small Worker at
    `verifier.jadpo.dev`, whose secret `JADPO_VERIFIER_TOKEN` is the credential
    the registry also holds. A container sleeps when nothing asks it anything,
    and the registry's polling, once a minute while a verification runs, keeps
    it awake until the verification ends.

## Fixing an earlier line

[SECURITY.md](../SECURITY.md) promises security fixes for the minor version
before the newest, for 30 days. release-please only works on `main`, so a
fix for that version is released by hand. For 0.9, once 0.10.0 is out:

1. Fix `main` first, and release it.
2. Make the branch `line-0.9` from the newest `v0.9.Z` tag, or use it if
   it's there. On a branch from it, cherry-pick the fix, write `0.9.1`
   into the files `release-please-config.json` names, and run
   `python3 tools/release/versions.py`. Open a pull request into
   `line-0.9` titled as the fix is, and merge it when CI passes.
3. Tag the merged commit `v0.9.1`, push the tag, and make a draft release
   for it that holds the notes. Attach `docs-bundle.tar.gz` to it, as the
   `bundle` job of `release-please.yml` does.
4. Start `release.yml`, then `gateway-image.yml`, each with
   `--ref v0.9.1 -f tag=v0.9.1`. Don't start the website's, the
   extension's or the verifier's: those follow the newest release.
5. Publish the security advisory with both fixed versions.

`release.yml` sees that a newer release is out
(`tools/release/newest.py`), so GitHub keeps the newer one as its latest,
Homebrew stays on it, and npm gets the fix under the tag `line-0.9` in place
of `latest`. A project on 0.9 gets it as it would any patch: `jadpo` runs
the newest release of the project's line
([Which jadpo runs](language/14-tooling.md#which-jadpo-runs)).

0.9.0 predates that check in `release.yml`, so `line-0.9` needs that
commit cherry-picked as well. No release has gone out this way yet.

## Installing

Each release carries prebuilt `jadpo` binaries for macOS (arm64 and
x86_64), Linux (x86_64 and arm64, glibc) and Windows (x86_64), built by
dist (`dist-workspace.toml`, its version pinned there) with OpenSSL
compiled in, so nobody installs Rust to check, test or run an app. Beside
them: a shell installer (`jadpo-cli-installer.sh`, for `curl | sh`), a
PowerShell one (`jadpo-cli-installer.ps1`), a Homebrew formula
(`jadpo.rb`) and an npm package (`@jadpo/jadpo`, for `npx @jadpo/jadpo`). `jadpo build`
fetches its own pinned Rust toolchain into its cache on first use.

Every installed `jadpo` runs the release line a project's `app.jadpo`
names, from 0.1.0 on, so one install serves projects on different lines
(Tools, "Which jadpo runs"). In a project on another line, or one whose
`jadpo.lock` pins another release, it runs that release instead: one it
keeps in `jadpo/releases/` in the user's cache folder, or the newest of
the line on this repository's Releases, fetched once. It fetches the
archive dist built for its own target and the `.sha256` beside it from
`github.com` over HTTPS, refuses an archive whose SHA-256 differs, and
verifies the archive's GitHub artifact attestation with Sigstore's
verifier before it runs anything in it. `JADPO_TOOLCHAIN=local` makes it
run every command itself. A first install starts a project with `jadpo new <name>`,
which writes the installed `jadpo`'s own line into the new `app.jadpo`.

The archives are `.tar.gz`, and `.zip` on Windows (`unix-archive` in
`dist-workspace.toml`), which `jadpo` unpacks with the gzip reader it
already has. Each has a SHA-256 beside it, and each of those files, like
the VS Code extension's `.vsix`, has a GitHub artifact attestation saying
which workflow run in `jadpo-dev/jadpo` built it, from which commit. Check
one by hand with the GitHub CLI:

```sh
gh attestation verify jadpo-cli-aarch64-apple-darwin.tar.gz --repo jadpo-dev/jadpo
```

## Not decided yet

- How `jadpo` serves the bundle itself, as `jadpo docs <id>` and
  `jadpo docs search`. It serves the bundle above, so the site doesn't
  wait on it.

