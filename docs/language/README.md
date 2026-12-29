# Jadpo language specification

Jadpo is an experimental, statically typed language for web backends written
mainly by LLMs and reviewed by people. These 22 decided areas define the
language. They take precedence over introductions and teaching examples.
The [project README](../../README.md) explains the purpose, capabilities,
current maturity and how to build the compiler.

**Decided does not mean implemented.** Each page's status notes and
status table say what is built. A
` ```jadpo check ` block is checked with this checkout's compiler; a
`fragment` illustrates a rule the compiler doesn't check yet.

## Read by task

- **Learn the language:** read the [primer](../primer.md), then areas 1–4 and the
  [first nine teaching projects](../../examples/README.md).
- **Build a data-backed HTTP API:** add areas 5–9 and 13; the
  [cake shop](../../examples/11-cake-shop/README.md) and
  [recipe book](../../examples/12-recipe-book/README.md) put these together.
- **Add providers or background work:** start with
  [how packages, connections, capabilities and services fit together](11-integrations.md#how-packages-connections-capabilities-and-services-fit-together)
  (where Docker comes in, and what is built), then read 10–12, 13 and the
  relevant parts of 16; see the [delivery desk](../../examples/26-delivery-desk/README.md).
- **Use AI or vector search:** read 21, plus the data, policy, integration
  and testing rules it links; see [lost property](../../examples/28-lost-property/README.md).
- **Review the design:** read [why Jadpo exists](../vision.md), then 9 and
  15–18. Several review and personal-data capabilities remain planned.
- **Contribute to the compiler:** read [AGENTS.md](../../AGENTS.md),
  [contributing](../../CONTRIBUTING.md) and the
  [compiler architecture](../compiler-runtime.md).

## All 22 areas

| Area | Specification | What it defines |
|---|---|---|
| 1 | [Project layout and modules](01-project-layout-and-modules.md) | Domains, file paths, visibility, imports and naming |
| 2 | [Values and types](02-values-and-types.md) | Named types, validation, refinements, objects, enums and collections |
| 3 | [Logic](03-logic.md) | Functions, actions, expressions, control flow and effects |
| 4 | [Failures](04-failures.md) | Declared domain failures, handling, propagation and runtime faults |
| 5 | [Entities, stores and migrations](05-data.md) | Entities, relationships, storage, schema history and migrations |
| 6 | [Reads and writes](06-reads-and-writes.md) | Queries, pagination, aggregates, transactions and concurrency |
| 7 | [HTTP](07-http.md) | Routes, boundary contracts, API records and OpenAPI |
| 8 | [Sign-in and identity](08-identity.md) | Principals, sessions, tokens, keys, magic links and passkeys |
| 9 | [Policy](09-policy.md) | Ownership, grants, roles, tenancy and field-level access |
| 10 | [Configuration](10-configuration-and-time.md) | Settings, secrets, connections, clocks, calendars and translations |
| 11 | [External services](11-integrations.md) | Provider packages, capabilities, connections, webhooks and recordings |
| 12 | [Background work](12-jobs-and-events.md) | Events, outbox delivery, subscribers, schedules and batches |
| 13 | [Testing](13-testing.md) | Test kinds, fixtures, real databases, fakes and controlled clocks |
| 14 | [Tools](14-tooling.md) | CLI commands and their status, formatter, editor support and deployables |
| 15 | [Personal data](15-personal-data.md) | Marking, export, erasure, retention and privacy reporting; largely planned |
| 16 | [Built-in services](16-built-in-services.md) | Email, files, rate limits, search, audit and telemetry; status varies |
| 17 | [Debugging](17-debugging-and-review.md) | Source-level evidence, request explanations and behaviour review; mostly planned |
| 18 | [Review and records](18-records-and-manifest.md) | Committed contracts, generated manifests and planned approval records |
| 19 | [Standard library](19-standard-library.md) | Standard vocabulary types and operations, money, units, text and formats |
| 20 | [Geospatial](20-geospatial.md) | Geometry, geodesic operations, PostGIS and map layers |
| 21 | [AI](21-ai.md) | Prompts, model calls, streaming, embeddings, budgets and personal-data flow |
| 22 | [Pages](22-pages.md) | Web pages an app describes and Jadpo draws: journeys, forms, lists, boards, baskets, components, and how they look |

## Reading with an agent

Give the agent this index and the actual area files needed for its task.
An index is not a substitute for their rules, and some URL tools do not
follow links. The root [llms.txt](../../llms.txt) lists absolute plain-text
URLs for the reference's groups; the [documentation guide](../documentation.md#how-an-agent-uses-it)
explains how an agent reads the docs, including Gemini import.

Ask the agent to cite the sections it read and distinguish implemented
behaviour from decided future work. For code changes, use the compiler's
structured diagnostics and tests to check the result.

## Maintaining the specification

`tools/docs/language_docs.py` checks these pages, their design notes in
[`notes/`](notes/) and the error pages in [`docs/errors/`](../errors/),
renders them into `build/language-site/`, and builds the docs bundle
([documentation](../documentation.md), "The bundle"). The rendered decision
log collects the decisions from every area's notes.

```sh
python3 tools/docs/language_docs.py --check
python3 tools/docs/language_docs.py
python3 tools/docs/language_docs.py --bundle build/docs-bundle
```

## Writing a page

- Front matter gives `title`, `area`, `status` and `checked-with` (what
  checks its examples: this checkout's `jadpo`).
- An area page holds what an app author reads. Each `#` and `##` heading
  but `## Errors` is a topic, with its ID on the next line (`<!-- topic:
  <id> -->`, [documentation](../documentation.md), "Topic IDs"); a topic
  stays under 3,000 words. Near its end, `## What is built` is a short
  table of each feature and its status.
- The page's design notes, `notes/NN-<page>.md`, hold why: the Decisions
  table of topic and decision, how the area fits the rest of the language,
  what it carried to other areas and the questions still open (a numbered
  list of `**Question?** context *Recommendation:* …`). A decided question
  is written as the rule it settled, in its topic on the area page, and as
  a row of Decisions. A rule an author needs is on the area page, never only
  in the notes. `area N, "X"` cites a heading of area N's page or notes, or
  a row of its Decisions.
- Every rule in the compiler's catalogue (`jadpo help --json`) has a page,
  `docs/errors/<rule.id>.md`, headed `` # `rule.id` ``, with its `check`
  example and the compiler's real output; the area whose catalogue entry
  names it lists it, linked, under `## Errors`. The check fails on a rule
  with no page, a page for no rule, and a rule with no `check` example
  failing with it, but for one only a command raises (area 14), whose page
  says `No example yet.` until it has one.
- Every ` ```jadpo ` block is either `check`, compiled by the gate, or
  `fragment`, shown and not compiled: code the compiler doesn't check yet.
  A block that is neither fails the check. On areas 1 to 9 a `fragment`
  that checks cleanly fails too, since it should be a `check` block.
- A ` ```jadpo check ` block is checked by `jadpo`, built from this
  checkout, with `jadpo check`: the block must check cleanly and be
  canonically formatted (`jadpo fmt --check`), or, with `expect=rule.id`,
  fail with that rule and be followed by a ` ```text output ` block holding
  the exact plain output (`python3 tools/docs/language_docs.py --bless` rewrites
  it). A project with an `app.jadpo` block is checked as a project, with
  the layout rules on; without one, its blocks are loose files. Attributes
  after the language name:
  - `project=name` groups blocks into one multi-file project;
  - `file=path` sets the file's path inside it (default `main.jadpo`);
  - `expect=rule.id` means the project must fail with that error; otherwise it
    must compile and be canonically formatted;
  - `hidden` compiles the block without showing it.
- A line starting with `>` renders as a note.
- The rendered site shows each page's design notes collapsed under it; the
  bundle leaves them out.
- Every relative link resolves, to a file and to a heading GitHub gives
  that anchor.
