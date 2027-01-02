---
title: Debugging
area: 17
status: decided
checked-with: this checkout's jadpo on every gate run
rules: []
---

# Debugging
<!-- topic: debugging-and-review -->

This page covers two jobs:

- **When something goes wrong**, getting from the symptom to the `.jadpo` line and
  the reason, without reading the code Jadpo generates.
- **When an agent hands over a change**, seeing what it does to your app, such as
  who can now read which data, before you read it line by line.

The easiest place to start is [a request in `jadpo dev`](#a-request-in-jadpo-dev).
These are the tools:

| Tool | What it does |
|---|---|
| Errors point at `.jadpo` | Always a `.jadpo` file and line, in development and production |
| Production incidents | `jadpo incident` names the line in the build that failed, then where that code is now; `jadpo incidents` lists a deployment's recent failures (not built yet) |
| Breakpoints | Not offered |
| Why the language decided something | `jadpo why` |
| What a request did | The request timeline in `jadpo dev`; `jadpo trace <request id>` |
| Watching code run | `jadpo watch` waits for a named part of the code to run and prints it |
| Provider calls in development | `jadpo calls`: every call logged with full values, in development only |
| Traces, metrics and logs in development | `jadpo traces`, `jadpo metrics`, `jadpo logs`, with filters, `--follow` and `--json` |
| Failing request to test | `jadpo test new --from <request id>` |
| Run a query or action | `jadpo call <name> --as <user>` |
| Developer console | A local web page over the same evidence |
| Reviewing a change | A report with behaviour first, and a static web view of it |
| Reviewing a pull request | `jadpo review <pr>` opens that view for somebody else's change, without touching your checkout |
| JSON for agents | Every command and view ([Tools for agents](14-tooling.md#tools-for-agents)) |
| Coverage by path | Tests and production compared path by path |
| Production in review | The approval report shows traffic and failures on the paths a change touches |
| Replaying a production request | Opt-in recording of what each effect returned, replayed locally |
| Query cost of a change | Queries added or removed per path, in the approval report |

[What is built](#what-is-built) says which parts aren't built yet.

The compiler and the runtime record the evidence, and every command and view only
displays it, so they all agree.

### A request in `jadpo dev`

`jadpo dev` runs your app and prints one line for each request, so most debugging
starts there. Here is a small app with one route, which stores nothing and which
anyone may call:

```jadpo check project=debugging-first file=app.jadpo hidden
application {}
```

`domains/todos/routes/todos.jadpo`:

```jadpo check project=debugging-first file=domains/todos/routes/todos.jadpo
use todos/types { NewTodo, TodoView }
use todos/actions { add_todo }

/// The todo list.
routes Todos {
    prefix: /todos

    /// Adds a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: NewTodo
        output: TodoView
        run: add_todo(input)
    }
}
```

It answers `POST /todos`, reads a `NewTodo` from the body, runs `add_todo` and
sends back a `TodoView`. The files it uses:

`domains/todos/types/new_todo.jadpo`:

```jadpo check project=debugging-first file=domains/todos/types/new_todo.jadpo
/// What a caller sends to add a todo.
type NewTodo = Input {
    title: Text
}
```

`domains/todos/types/todo_view.jadpo`:

```jadpo check project=debugging-first file=domains/todos/types/todo_view.jadpo
/// A todo, as the app sends it back.
type TodoView = Output {
    title: Text
    done: Bool
}
```

`domains/todos/actions/add_todo.jadpo`:

```jadpo check project=debugging-first file=domains/todos/actions/add_todo.jadpo
use todos/types { NewTodo, TodoView }

/// Builds the todo and sends it back. It stores nothing.
action add_todo(input: NewTodo) -> TodoView {
    return TodoView {
        title: input.title
        done: false
    }
}
```

`policy.jadpo`:

```jadpo check project=debugging-first file=policy.jadpo
use todos

policy {
    actions: {
        todos.add_todo: [Access.public]
    }
}
```

Run `jadpo dev`, and send it two requests:

```sh
curl -X POST http://localhost:3000/todos \
  -H 'content-type: application/json' -d '{"title": "Buy milk"}'
curl -X POST http://localhost:3000/todos \
  -H 'content-type: application/json' -d '{"title": 5}'
```

```text
$ jadpo dev
jadpo dev, started 02:47:52
listening on http://localhost:3000
    routes   2 routes
    console  http://localhost:3001 · what each request did
serving: saves reload, press ctrl-c to quit
req_4035  POST /todos                        200   6 ms   127.0.0.1
req_beb8  POST /todos                        422 invalid_input   0 ms   127.0.0.1
```

Each request's line gives its id, the route, the status, how long it took and
where it came from. The second title isn't text, so the app refused it with a 422.

The id is the start of the full one. The caller has it too, in the `x-request-id`
header and an error's `request_id`, so a report from a caller leads you to the
line.

## Errors point at the `.jadpo` line
<!-- topic: errors-point-at-the-jadpo-line -->

Every stack, log event and error response that names a place names a
`.jadpo` file and line, never the generated code. This is always on, on the native
target and on WebAssembly alike. A fault reads:

```text
{"event":"operation.failed","classification":"int_overflow","cause":null,
 "request_id":"req_0b1e…","build":"b_9a1f03c6d2e4","commit":"8d113e6…",
 "stack":[
   "domains/ordering/actions/price_line.jadpo:6  action price_line",
   "domains/ordering/actions/place_order.jadpo:11  action place_order",
   "domains/ordering/routes/orders.jadpo:8  route POST /orders"]}
```

- `classification` is what went wrong, here a number too big for its type.
- `request_id`, `build` and `commit` say which request and which build.
- `stack` lists where it happened. The innermost place comes first, and the last is
  the route the request came in by.

An event stays one line. A recursion's frames are one, with how many it stands for
(`main.jadpo:5  function down (1000 times)`), and past 40 frames the middle is
counted rather than listed.

A frame inside the runtime's own code shows as `runtime: <component>`
rather than a generated-code path: `runtime: store` when a database
refused, `runtime: provider calls` when a provider's answer couldn't be
read, `runtime: requests` when the runtime failed before any of your code
ran. A panic, which is always Jadpo's own mistake, is logged as `runtime.panicked`, its one
frame the part of Jadpo it happened in (`runtime: http`), and never its
message.

A domain failure, an outcome your app declares such as `TodoNotFound`,
logs no stack. It logs only where it was raised and the path it
travelled ([Logging](04-failures.md#logging)). Frames carry places and
names, never values.

## Production incidents after the code has changed
<!-- topic: production-incidents-after-the-code-has-changed -->

By the time you look at a production failure, the code may have moved on. Every
production event names the build it came from and its `.jadpo` frames.
`jadpo incident` takes that event and tells you two things:

1. **Where it happened**, in the source of that build: the file, the line
   and the lines around it.
2. **Where that code is now**: the same declaration on your current
   branch, found even if it was renamed or moved
   ([Stable identity](18-records-and-manifest.md#stable-identity)). If the
   declaration has changed, been removed or been split, the command says
   so rather than guessing.

It reads the old source from git, using the commit in the event
([Production builds](18-records-and-manifest.md#production-builds)), builds it
again, and checks that it gives the same build id. If another release of Jadpo made
that build, the command fetches that release to do it
([Fetching a release](14-tooling.md#fetching-a-release)).

It also draws the way the request went, as `jadpo path` does: the route, each action
and function entered, and the branches taken on the way, which a stack doesn't
hold. It works this out from the event's `path` number
([Path IDs](16-built-in-services.md#path-ids)).

Give it the log text the event is in: a file, `-` for standard input
(`pbpaste | jadpo incident -`), or nothing, in a terminal, to paste it at
its prompt. It finds each `operation.failed` and `failure.rejected` event
inside whatever wraps it, such as a timestamp or a platform's record,
keeps one a request, and puts the requests that ended at the same place in
one block. Here `price_line` has gained a guard for an empty order since
the build that ran, and has been renamed `line_price`:

```text
$ jadpo incident event.json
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

→ jadpo test new --from-event event.json  captures it as a test
```

`then` shows the line in the build that failed. `now` says one of:

- `unchanged`, with the line where the declaration is now;
- `changed`, with the line now, and whether the line itself changed;
- `split`, when the line has moved to a declaration that is new since;
- `removed`, when nothing has the declaration's identity.

A build another release made and matched says so: `rebuilt with jadpo 0.5.2 and it
matches`. When a build can't be rebuilt, the command says why, and still names the
event's frames. That happens when:

- it was made from a tree with uncommitted changes;
- your repository doesn't hold its commit, in which case it gives the `git fetch`
  to run;
- the release of Jadpo that made it can't be fetched, so its build id can't be
  checked.

A path is drawn only against a build that matches. Otherwise `path` names the
actions and functions in the event's frames, and says why the number isn't drawn.

The log text comes from production, so `jadpo incident` reads it as
untrusted: nothing in it is run or followed, and only values of the form
the runtime writes, such as a build id, a commit or a `.jadpo` file and
line, are kept from it.

### A deployment's recent failures: `jadpo incidents`

Not built yet. Today you copy an event out of your platform's logs and give
it to `jadpo incident`.

`jadpo incidents` fetches a deployment's recent failures for you:

```text
jadpo incidents --workers <program> [--since <duration>]
```

It reads the deployment's `operation.failed` and `failure.rejected` events
from the last `--since` (an hour unless you say), and lists them grouped by
where they happened, as `jadpo incident` groups the events it is given. Each
group names the `jadpo incident` command that explains it and the
`jadpo test new --from-event` command that captures it as a test. `--json`
writes the same as one document.

On Workers it reads Cloudflare's Workers Logs through Cloudflare's API,
`POST /accounts/{account_id}/workers/observability/telemetry/query`, with
an API token you create that can only read them (Workers Observability
Read) and give it as a setting. The events come from production, so they
are read as untrusted, as `jadpo incident` reads them. Where a native
deployment's failures are read from is still to be decided.

## Breakpoints and stepping
<!-- topic: breakpoints-and-stepping -->

You can't set a breakpoint in a `.jadpo` file or step through one in an editor. The
debug information in the generated Rust and WebAssembly can't lead an editor back to
`.jadpo` lines.

Use these instead. They answer the questions a debugger would, in a form both you
and your agent can read:

- the [request timeline](#the-request-timeline-in-jadpo-dev), for what a request
  did;
- [`jadpo why`](#jadpo-why-why-the-language-decided-something), for why the language
  decided something;
- [captured tests](#capturing-a-failing-request-as-a-test), to run a failing request
  again.

## `jadpo why`: why the language decided something
<!-- topic: explain-a-decision (was jadpo-why-why-the-language-decided-something) -->

Some surprises are decisions Jadpo made for you: policy hid a record, a subscriber
didn't run, or a cache answered. `jadpo why` explains one such decision from what was
recorded, and says so when it doesn't know.

It covers:

- **policy**: which grant lists were checked against which facts
  ([Policy](09-policy.md));
- **lifecycle**: a record that normal reads don't see, such as one that
  was soft-deleted ([Lifecycle](05-data.md#lifecycle));
- **concealment**: a record policy hid by answering as if it didn't exist
  ([Concealing records](04-failures.md#concealing-records));
- **cache use**: a read served from a cached copy;
- **subscriber runs**: which subscribers ran for an event, and why others
  didn't ([Subscribers](12-jobs-and-events.md#subscribers)).

Give it a request, event or delivery id (`jadpo why <id>`), or a record and
a caller (`jadpo why <Entity> <id> --as <user>`):

```text
$ jadpo why req_0b1e
GET /todos/0192… answered 404 todo_not_found
  Todo 0192… exists, but policy concealed it (Failures: concealing records)
  read: [owner_id]          owner_id is user 0192…a7; caller is user 0192…c3   no match
  policy   domains/planning/entities/todo.jadpo:31

$ jadpo why Todo 0192…f1 --as 0192…a7
Todo 0192…f1 is not visible to normal reads
  lifecycle visible: deleted_at == none   deleted_at is 2026-10-11T08:02:00Z
  purged after config.soft_delete_retention (30d), on 2026-11-10
  lifecycle  domains/planning/entities/todo.jadpo:15

$ jadpo why evt_7c21
TodoCompleted from req_9a40 (complete_todo, committed)
  update_statistics   succeeded, 1 attempt, 12 ms   domains/planning/subscribers/update_statistics.jadpo:6
  send_reminder       not subscribed: listens for ReminderDue   domains/planning/subscribers/send_reminder.jadpo:6

$ jadpo why req_5d3e --query todos_for_owner
todos_for_owner served from cache `cache` (age 14 s, keep: 60 s)
  display read on GET /todos; your own write was older than the copy (Reads and writes)
  cache    domains/planning/queries/todos_for_owner.jadpo:10
```

In order, these say that:

1. the todo exists, but the caller isn't its owner, so it answered 404;
2. the todo was soft-deleted, and when it will be purged;
3. one subscriber ran for the event, and the other listens for another;
4. the list came from a cached copy, 14 seconds old.

Each answer ends with the `.jadpo` place that made the decision: the
grant list or the `visible:` line, each subscriber's `on:`, the query's
`cache:`. On your machine, `jadpo why` reads what `jadpo dev` recorded
and the local database. For production, it reads a log event you
exported, as `jadpo incident` does, so it can only explain what the logs
recorded.

#### Why an action was refused

An action listed under root `policy { actions: }` is explained by its
line ([Permissions on actions](09-policy.md#permissions-on-actions)): a
user field or a role on it is checked on the record the action's own body
changed, or said to let nobody in as the action starts. A role that needs
a way in ([Roles that need a way in](09-policy.md#roles-that-need-a-way-in))
is checked against how the caller signed in, which `jadpo dev` keeps with
each request, and ends with the `requires:` line it needs. `--as` signs a
user in by magic link with one factor, as `jadpo call --as` does:

```text
$ jadpo why req_5aff
POST /staff/note answered 403 not_permitted
  Policy refused the call to `staff_note` as it started
  planning.staff_note: [StaffRole.admin]   caller holds admin, signed in with an external token; admin counts only signed in through `external_token` with a second factor   no match   domains/planning/entities/staff_member.jadpo:18
  policy   policy.jadpo:9
```

#### From a production log

`jadpo why <request id> --log <file>` reads the request from a production
log instead, or `--log -` from standard input. It finds the request's
`failure.rejected` or `operation.failed` event in the text as `jadpo
incident` does, and says what that recorded: a record policy concealed,
a call policy refused, a failure the app's own code raised, or a fault.
The log keeps no caller and no record, so it can't say which grant
failed, and it says so; `jadpo incident` shows the lines then and now.

#### Naming what you ask about

A request's id is the one its `jadpo dev` line and its `x-request-id`
header give, or any start of it. `jadpo why <request id>` names each event
the request emitted by its id, `evt_` and the last 8 hex digits of its
outbox row, and a delivery's id is the last 8 hex digits `jadpo
deliveries` shows. A record is named by its entity and its id, or any
start of it, and `--as` by the user's id. An id that nothing recorded is
`cli.why_arguments`, naming the nearest one that was.

## The request timeline in `jadpo dev`
<!-- topic: the-request-timeline-in-jadpo-dev -->

`jadpo dev` records every request it serves. `jadpo trace <request id>` shows one
request's whole timeline: what ran, the SQL it sent, how long each step took and how
it ended. It takes any start of the request's id, or of its trace's id, which a
caught mail names ([The dev inbox](16-built-in-services.md#the-inbox-page)):

```text
$ jadpo dev
listening on http://localhost:3000
req_0b1e  POST /todos/0192…/done                 409 todo_already_done   6 ms
req_0b1f  GET /todos/board                       200   9 ms   2 queries

$ jadpo trace req_0b1e
POST /todos/0192…/done  409 todo_already_done  6 ms  as user 0192…a7
  route     domains/planning/routes/todos.jadpo:33
  path      61 · pk_2f6c0e9b41a7d358
  action    complete_todo             6 ms  domains/planning/actions/complete_todo.jadpo:7
    query   find_todo                 5 ms  1 row
            SELECT … FROM "todo" WHERE "id" = $1
            $1 0192…f1
    fail    TodoAlreadyDone         domains/planning/actions/complete_todo.jadpo:10
  wrote nothing; no events emitted
```

| Line | What it shows |
|---|---|
| `POST /todos/0192…/done` | The route, how it ended, its time and the caller. |
| `route` | Where the route is declared. |
| `path` | The path the request took ([Path IDs](16-built-in-services.md#path-ids)), which `jadpo path dev` draws. |
| `action`, `query` | Each step, nested as it ran, with its time and rows. Its SQL and parameters are under it. |
| `fail` | The failure, and the line that raised it. |
| `wrote nothing` | What was written and emitted. |

When a request emits events, a `then` line for each subscriber says how it went
(`then  read_added  succeeded  20 ms  on TodoAdded`). Statements and values are cut
to fit the screen; `--full` shows them whole, and `--json` gives the timeline as
data. A write refused because the record had changed shows the version it expected
and the one it found.

### What the SQL shows

SQL is shown with placeholders. Its parameters follow the rule for a
failure's internal fields in logs ([Logging](04-failures.md#logging)):
identifiers, numbers, enums, booleans and times are shown as values, and
text as a keyed hash, so you can tell two values apart without seeing
either.

### Where timelines are kept

The last 500 timelines are kept in `build/dev/`, which you never commit. In
production, Jadpo records the same steps as OpenTelemetry spans and sends them to
whatever tool your team already uses
([Telemetry](16-built-in-services.md#telemetry)).

### What gets flagged

A request that runs several queries for one call, or runs a query with no
index to use, is flagged on its line, as `▲ 2 queries` in a terminal. The query report, which `jadpo
check` writes to `build/report/`, flags a statement no index serves before
anything runs, and counts the queries each request can send
([The `build/` folder](14-tooling.md#the-build-folder)).

### Provider calls in the timeline

Calls to a provider, an outside service such as Stripe, appear in the
timeline with their inputs and answers in full and where each answer came
from: `recording`, `generated`, `scripted`, `sandbox` or `service`
([Provider calls in development](#provider-calls-in-development-jadpo-calls)).

An action can make several calls that change something at a provider.
For such an action, the timeline shows each step's state: recorded, sent,
answered, replayed or in doubt
([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).

## Watching code run: `jadpo watch`
<!-- topic: watching-code-run-jadpo-watch -->

Use `jadpo watch` to wait for one part of the code to run and then see its inputs and
outputs, without reading whole logs:

```text
jadpo watch action shipping.book_collection --once --json
jadpo watch domain billing
jadpo watch call couriers.bookings.create --failed
jadpo watch file domains/shipping/actions/book_collection.jadpo
```

### What you can watch

You can watch any of these. Add `--failed` or `--faulted` to see only the runs that
failed or faulted.

| Kind | How you name it | What matches |
|---|---|---|
| A route | Its method and path as declared | Its whole run |
| A subscriber or schedule | `<domain>.<name>`, or its own name when one domain declares it | Its whole run |
| An action or query | The same | Each time it runs |
| A provider operation (`call`) | As the code calls it | Each time it runs |
| A domain | Its folder | A run whose route, subscriber or schedule it holds, or else each outermost step written in it |
| A file | Its path | The same |

A kind or name the project doesn't have is
[`cli.watch_arguments`](../errors/cli.watch_arguments.md), naming the nearest.

### What each match prints

Each match prints one block for the step that ran:

```text
$ jadpo watch action planning.add_todo --once
jadpo watch  action planning.add_todo · until 1 match

Waiting for `jadpo dev` to run it; values are shown in full, on this machine only.

✓ action planning.add_todo  succeeded  4 ms  req_0b1e
  at        domains/planning/actions/add_todo.jadpo:6
  input     NewTodo { title: "Buy oat milk" }
  output    TodoView { id: "0192f0c4-…", title: "Buy oat milk", status: TodoStatus.open }
  write     Todo.create                 2 ms  1 row
  emitted   TodoAdded

✓ 1 match

→ jadpo trace req_0b1e  shows the whole request
```

- The first line says what ran, how it ended, its time and the request's id.
- `input` and `output` are its values, written as code writes them
  ([Values in reports](#values-in-reports)).
- The lines after are what happened inside it: queries, writes, events and calls.

A failed run reads `✗ … failed todo_already_done`, with a `failure` line naming where
it was raised, and a faulted one `✗ … fault internal_fault`. A provider call shows
where its answer came from and how it ended (`3 ms  generated ✓ answered`). `--full`
shows each value whole, and the arguments, output and SQL of what ran inside.

For an action with several changing calls, each step shows its state. A
step that didn't finish is an item for an operator, the person running the
app, to resolve
([What an operator sees](12-jobs-and-events.md#what-an-operator-sees)).

### Waiting for one run

`--once` exits after the first match. Your agent starts the command in the
background, triggers the flow, and waits for the command to finish rather than
polling. It watches from the moment it starts, so it never misses a flow triggered
after it.

`--count <n>` waits for that many runs. `--timeout <duration>` limits the wait; if it
passes first, that is
[`cli.watch_timed_out`](../errors/cli.watch_timed_out.md).

### As data

With `--json` each match is one document on a line of its own:

| Fields | What they hold |
|---|---|
| `kind`, `name`, `place` | What ran, and where it is |
| `outcome`, `code`, `failure` | `succeeded`, `failed` or `faulted`, and why |
| `ms`, `at` | How long it took, and when |
| `input`, `output` | Each argument, and what it gave |
| `inside` | Each step inside it, by `depth`, with its values and statements |
| `steps`, `events` | The steps of its changing calls, and the events emitted |
| `requestId`, `traceId`, `run` | What it was part of |

The header goes to standard error; each match, the footer and the next command go to
standard output.

### Values in full, in development only

`jadpo watch` works only in development. It shows values in full, except a secret,
which shows as `<redacted …>`. `jadpo dev` keeps the last 500 runs in
`build/dev/watched.jsonl`, which only you can read and git ignores. In production,
only the spans are kept, with no values
([Telemetry](16-built-in-services.md#telemetry)). The
[design notes](notes/17-debugging-and-review.md) record why it works this way.

## Provider calls in development: `jadpo calls`
<!-- topic: provider-calls-in-development-jadpo-calls -->

In `jadpo dev`, every provider operation is faked by default, so nothing
leaves your machine and you need no credentials. A fake answers from real answers
saved with the package, where it has some, and from generated defaults otherwise
([Provider calls in development](11-integrations.md#provider-calls-in-development)).
`jadpo calls` lists them:

```text
$ jadpo calls
  call    operation                source     answer        time  request
  call_1  couriers.pickups.create  generated  + answered    0 ms  req_58d4
  call_2  couriers.pickups.create  scripted   x slot_taken  0 ms  req_9588

calls: 2 calls, 1 answered, 1 failed

next: jadpo calls show call_2  shows what was sent and what came back
```

The first call was answered with a generated default. The second was
[scripted](#scripting-the-next-answer) to fail with `slot_taken`.

### Letting calls through to a sandbox

To use the provider's sandbox for some calls, name the operations or
resources in the connection's `development: { sandbox: [...] }`. Those go
to the sandbox, never to the live service. `jadpo dev --fake <connection>`
and `jadpo dev --sandbox <operation>` change this for one session only.

```text
$ jadpo calls
call_31  stripe.customers.create         generated   201   4 ms   req_0c02
call_32  stripe.payment_intents.create   scripted    card_declined   1 ms   req_0c02

$ jadpo calls script stripe.payment_intents.create card_declined
next call to stripe.payment_intents.create answers card_declined
```

### What is logged

Every call is logged, faked or real, and also appears in its request's
`jadpo trace`. The log holds:

- the connection, resource and operation;
- the input, and the answer or failure, in full;
- where the answer came from: `recording`, `generated`, `scripted`, `sandbox` or
  `service`;
- the attempts and retries, and how long it took;
- the request id and span.

### Listing calls

`--connection`, `--operation` and `--request` narrow the list; `--request` takes any
start of a request's id. `jadpo calls show <id>` prints one call, with its request as
it was made and its answer:

```text
$ jadpo calls show call_2
`couriers.pickups.create` failed with `slot_taken`
    call     call_2
    source   scripted
    request  req_9588e1fb3505d4a7
    at       2026-10-20T06:34:34.202Z
    time     0 ms

sent
  POST https://sandbox.swift-couriers.example/v1/pickups
  {
    "postcode": "N1 9GU",
    "slot": "pm"
  }

$ jadpo calls script couriers.pickups.create slot_taken
Scripted `slot_taken` for the next call to `couriers.pickups.create`

next: jadpo calls  shows the call once the app makes it
```

Both take `--json`. With no calls yet, the list says `No calls yet` and points at
`jadpo dev`. With filters that match nothing, it says `No calls match` and repeats the
filters. The calls are kept in `build/dev/calls.jsonl` and never committed. The
[design notes for integrations](notes/11-integrations.md) record why the log works
this way.

### Scripting the next answer

`jadpo calls script <operation> <failure>` sets the next answer to an
operation, in the same form as a test's `fakes:`
([Fakes for integrations](13-testing.md#fakes-for-integrations)). Your
agent can use it to try a failure path by hand.

Fakes keep no state. So for a flow that creates an object and then reads
it, either let both calls through to the sandbox, or script the read.

### What the call log shows in full

The log shows inputs and answers in full. Everywhere else, text in a
call's payload is hashed; this is the one exception, and it holds in
development only. Credentials and `secret: true` values are never shown.
In production, only the spans are kept, with no values
([Telemetry](16-built-in-services.md#telemetry)).

### Fake OAuth grants

An OAuth grant is the permission a person gives your app to act for them at a
provider ([OAuth grants](11-integrations.md#oauth-grants)).
`jadpo dev grants add <connection> --owner <id>` makes a fake one, in the database a
running `jadpo dev` serves, so that person's code can call the connection without
connecting at the provider:

```text
$ jadpo dev grants add calendar --owner 0192a1f4-7c1e-7d2a-9b3e-5f0c2d8e4a61
Added a fake grant on calendar
    owner   0192a1f4-7c1e-7d2a-9b3e-5f0c2d8e4a61, a Team
    scopes  https://www.googleapis.com/auth/calendar.events
    calls   faked only; one let through to the provider ends it

grant added: calendar, 1 owner

next: jadpo calls  lists the calls made with it
```

A fake grant works only with faked calls. A call let through to the provider is
refused there, and ends the grant as a revoked one. Its token is sealed with the
grants' key, as a real one is, so `.env.local` must hold that key.

`--json` gives the `connection`, the `owner`, its `entity`, the `scopes` and
`fake: true`. A connection whose credential isn't a grant, an owner that isn't an
`id`, no running `jadpo dev`, and a grants' key with no value are each
`cli.dev_arguments`.

## Traces, metrics and logs in development
<!-- topic: traces-metrics-and-logs-in-development -->

In development, your app's traces, metrics and logs stay on your machine
([Telemetry](16-built-in-services.md#telemetry)). `jadpo dev` keeps the last 500
requests' in `build/dev/`, which is never committed, whatever
`telemetry: { detail: }` sends. You read them from the command line:

| Command | Shows |
|---|---|
| `jadpo traces` | The requests, one line each: its id, route, how it ended, its time, its spans and its trace's id |
| `jadpo metrics` | The metrics the runtime records and your app's own (`monitoring.jadpo`), added up over the requests, a line each series |
| `jadpo logs` | The events your app logged, by level, each with its request |

Here a greeter has answered three visitors and refused one:

```text
$ jadpo traces
  request   route           answer             time  spans  trace
  req_d52b  POST /greeting  + 200              1 ms      1  14052497
  req_4fa9  POST /greeting  + 200              0 ms      1  2b57bf6f
  req_6051  POST /greeting  + 200              0 ms      1  387692c6
  req_e603  POST /greeting  x nobody_to_greet  1 ms      1  0f7ddfd0

traces: 4 requests, 3 answered, 1 failed

next: jadpo logs --request req_e603  shows what that request logged

$ jadpo metrics
  metric                        by                               count     value
  greeting.greetings            warm=true                            3         3
  http.server.request.duration  POST /greeting 422 nobody_to...      1  avg 1 ms
  http.server.request.duration  POST /greeting 200 path 2            3  avg 0 ms
  jadpo.failures                /greeting nobody_to_greet            1         1
  jadpo.run.duration            action greeting.greet failure        1  avg 0 ms
  jadpo.run.duration            action greeting.greet value          3  avg 0 ms

metrics: 4 metrics, 6 series, 4 requests

next: jadpo metrics --route <route>  adds up one route's requests alone

$ jadpo logs
  time          level  event             request   fields
  21:59:48.008  info   failure.rejected  req_e603  code=nobody_to_greet inter...

logs: 1 event

next: jadpo logs --level warn  lists only what should be looked at
```

Each command takes the same filters, which choose requests:

- by route (`--route "POST /todos"`), action, domain, failure or request id;
- by slowness (`--slower-than 200ms`);
- by the path a request took, `--path` with its number or its key
  ([Path IDs](16-built-in-services.md#path-ids)).

Metrics and logs are those of the requests chosen. `jadpo logs --level warn` lists
only the levels at or above it. `--follow` keeps printing as new entries arrive, and
`--json` gives the output as data. A filter a command can't read is
[`cli.traces_arguments`](../errors/cli.traces_arguments.md), and so on for the other
two.

`jadpo dev --export-telemetry` also sends the telemetry on, to the collector the
`telemetry:` section names or to `OTEL_EXPORTER_OTLP_ENDPOINT`. It doesn't start when
there is nowhere to send.

## Capturing a failing request as a test
<!-- topic: capturing-a-failing-request-as-a-test -->

`jadpo test new --from <request id>` writes a route test that replays a request
`jadpo dev` recorded. The test asserts what happened. Change the assertion to what
should happen, watch the test fail, then fix the code. Your agent can do the whole
loop:

```jadpo fragment
// domains/planning/routes/todos.test.jadpo
/// Captured from req_0b1e by jadpo test new --from.
test "completing a todo twice answers a conflict" {
    clock: "2026-10-12T09:14:03Z"

    var alice: Principal.user = captured_user_1()
    var todo: Todo = captured_todo_1(alice)
    var response: Response = request {
        method: HttpMethod.post
        path: "/todos/{todo_id}/complete"
        params: {
            todo_id: todo.id
        }
        as: alice
    }
    // observed: 409 todo_mutation_conflict
    assert response.status == 409
    assert response.code == "todo_mutation_conflict"
}
```

| Line | What it does |
|---|---|
| `clock: "2026-10-12T09:14:03Z"` | Sets the time to when the request came in. |
| `var alice: Principal.user = captured_user_1()` | Makes the user the request ran as. |
| `var todo: Todo = captured_todo_1(alice)` | Makes the todo the request read, which belongs to that user. |
| `var response: Response = request {` | Sends the same request, as that user. |
| `assert response.status == 409` | Asserts what happened. This is the line to change. |

The command writes the test beside the route, and says what it wrote:

```text
$ jadpo test new --from req_0b1e
✓ Wrote domains/planning/routes/todos.test.jadpo
    test      "POST /todos/{todo_id}/complete answers 409 todo_mutation_conflict"
    replays   req_0b1e  POST /todos/{todo_id}/complete 409 todo_mutation_conflict
    fixtures  domains/planning/fixtures/captured_user_1.jadpo
              domains/planning/fixtures/captured_todo_1.jadpo
    personal  generated in place of User.display_name, User.email

→ jadpo test domains/planning/routes/todos.test.jadpo:5  runs it; change its assertion to what should happen, watch it fail, then fix the code
```

Its sentence names the route and what it answered, for you to reword.

### What the captured test holds

- **Fixtures**, the test data a test starts from, go in the domain's `fixtures/`
  folder ([Shared test data: fixtures](13-testing.md#shared-test-data-fixtures)).
  Each makes one record through its entity's
  [builder](13-testing.md#data-builders), with the fields the request read. The
  fields it didn't read come from the local database. A record that refers to
  another takes that one's fixture's result, so the todo stays its owner's.
- **Personal data** is never copied. Fields marked `personal:`, and those
  of a type that is personal data without a mark, are replaced with
  generated values, so a captured test never commits real personal data
  ([Marking personal fields](15-personal-data.md#marking-personal-fields)).
  A fixture leaves them to its builder; the request's input is given a
  made-up value of the field's type. A `Password` is never kept at all.
- **Calls to providers** become `fakes:` that give the answers the request
  received.

`jadpo dev` keeps what this needs whole, beside each request's timeline,
in `build/dev/requests.jsonl`: the last 500 requests, readable by their
owner alone, never logged and never sent anywhere.

For a request to a [page](22-pages.md#when-a-page-goes-wrong), the test sends
the route the page called that went wrong. When none did, it sends the
button's or the form's route, or the one the page was loaded with.

### From a production event

`--from-event <file>` does the same from a production event. It uses only
what the event recorded, so it can't write the fixtures; you fill those in
yourself. The file holds the event's line from the log, or the lines
around it: the first `failure.rejected` or `operation.failed` event that
names a route is the one replayed. For a page's fault that is the route the
page called that went wrong. The test sends that route a request
with the identifiers the failure logged and made-up values for the rest,
and asserts the status and code the event recorded.

## Running a query or action: `jadpo call`
<!-- topic: running-a-query-or-action-jadpo-call -->

`jadpo call` runs one query or action against your local database, as a caller you
name, with JSON in and out. It does the job of `rails console`, one command at a time,
so your agent can script it. `--input` holds the arguments, one JSON object of the
parameters by name:

```text
$ jadpo call todos_for_owner --as 0192…a7 --input '{"owner_id":"0192…a7"}'
{"items":[{"id":"0192…f1","title":"Buy milk"}],"next":null}

$ jadpo call complete_todo --as 0192…a7 --input '{"todo_id":"0192…f1"}' --rollback
{"id":"0192…f1","completed_at":"2026-10-12T09:20:00Z"}
rolled back
```

### Policy always applies

`--as <user id>` signs in as that user, as a route would
([The principal](08-identity.md#the-principal)). Without `--as`, the
caller is someone who isn't signed in. A parameter whose type is a
`Principal` is the caller, never input. Nothing switches policy off, so
what works here also works through a route.

What it answers is one JSON document on standard output: the value, or
the failure's envelope exactly as a route would send it, its code,
message, request id and client fields. A grant that refuses the caller
answers as it does through a route:

```text
$ jadpo call complete_todo --as 0192…b0 --input '{"todo_id":"0192…f1"}'
{"error":{"code":"todo_not_found","message":"Todo not found.","request_id":"req_7f3a9c1e2b4d6f80","details":{"todo_id":"0192…f1"}}}
✗ failed  `complete_todo` answered 404 todo_not_found
  request   req_7f3a9c1e2b4d6f80

→ jadpo why req_7f3a9c1e2b4d6f80  says why
```

Everything after the document goes to standard error, so standard
output stays the document a script reads; `--json` gives one document
with the request id, the status and what it answered. Input that isn't
the parameters' types answers 422 `invalid_input`, naming each field and
the rule it broke, never the value. A secret, such as a `Password`, is
never printed.

### Writes, on your machine only

An action may write. `--rollback` runs it and then undoes it, so nothing it wrote is
kept and nothing it emitted is delivered.

As with [seeds](05-data.md#seeds), `jadpo call` refuses to run against any environment
marked production. Every database it would reach must be on this machine, and one that
isn't is refused before anything runs (`call.production_refused`). No flag skips this.
A database with migrations not yet applied is refused too (`call.unavailable`).

Every call is recorded in the timeline, under a request id of its own,
so `jadpo trace` and `jadpo why` work on it. What a committed action
emits is delivered before the command ends.

## The developer console and the application graph
<!-- topic: the-developer-console (was the-developer-console-and-mcp) -->

The console shows the same evidence as a web page on your machine. `jadpo dev`
serves it while it runs, and its ready screen gives the address:

```text
    console    http://localhost:3001 · what each request did
```

`jadpo console` opens that address in your browser
([`jadpo console`](14-tooling.md#jadpo-console)). Your coding agent, such as
Claude Code, Codex or Cursor, uses `jadpo` with `--json`, and `jadpo help --json`
for the command reference, so it reads exactly what the page shows. Jadpo has no
MCP server for its own tools.

### What the console shows

| Page | What is on it |
|---|---|
| Requests | The last 500, newest first, with the failed ones and the flagged ones a click away. Each opens its trace |
| A request's trace | What [`jadpo trace`](#the-request-timeline-in-jadpo-dev) prints, each step drawn along the time it took, with its SQL and the column each value was for, the mail it sent and the subscribers it ran |
| Errors | One row for each code and place: faults first, then refusals, with how many times and the last request |
| Slow | Routes and queries, slowest first, by the time half of them took no longer than. A query no index serves says so |
| Logs and metrics | The rows of `jadpo logs` and `jadpo metrics` |
| Mail | [The dev inbox](16-built-in-services.md#the-inbox-page), each mail linked to the request that sent it |
| Failed tests | The traces [`jadpo test --keep-failed`](13-testing.md#keeping-a-failed-tests-database---keep-failed) kept |

An open list shows new requests as they are answered. Once `jadpo dev` stops, a
page left open says so and stays as it was.

Not built yet: schedule runs and deliveries with their attempts and states
([How a delivery runs](12-jobs-and-events.md#how-a-delivery-runs)), and the
reports in `build/report/`.

### What it keeps private

- It is served on `127.0.0.1` and answers only requests addressed to
  `localhost`. A deployed app has no console.
- Text your app was sent is never shown, only its mark, `text #3f2a9c1e`, which
  is the same wherever that value appears. The trace names the `jadpo watch`
  command that prints the words the next time.
- A provider call's step names `jadpo calls show`, which has what was sent.
- Caught mail is shown whole, since you need its links and codes.

### It only reads

The console changes nothing. Each page names the command that shows the same in
a terminal, with a button that copies it. To retry or dismiss a delivery, you run
`jadpo deliveries`
([Commands for background work](14-tooling.md#commands-for-background-work)).

### The application graph

Not built yet. The application graph is the compiler's call graph: route → action → query
→ entity, and event → subscriber. It is drawn per domain and opened one
level at a time, with each node linked to its source and its `///`
description. In `jadpo dev`, nodes are coloured by recent traffic, failures
and time spent, and a request you select lights up its path.

### Production monitoring

For production, use your OpenTelemetry tools. The console is for your
machine.

## Reviewing a change
<!-- topic: reviewing-a-change -->

When an agent hands you a change, run `jadpo approval --before <ref>`. It writes a
report with what matters most first, as Markdown, JSON and a web page in
`build/review/`. The terminal says the decisions in full and counts the rest:

```text
$ jadpo approval --before main
1 decision needs a person
◆ `CompanyRole.viewer` can now read `work.Project.budget`     acceptance missing
    CompanyRole.viewer → GET /projects/{id} → work.project_detail
      → ProjectView.budget

1 declaration newly reachable
  budgets.convert_currency  now reached from GET /projects/{id}

  before    main at 1a2b3c4
  api       1 route added
  schema    1 migration added
  access    1 field's grants changed
  source    6 declarations in 4 files

✓ Wrote build/review/approval.md
    page  build/review/approval.html

◆ decision  1 change waits for a person's acceptance
  next      Stop and ask your user whether to accept them; once they agree to
            these changes, `jadpo acceptance new <purpose>` writes one, and
            its reason quotes their words. (human)
```

Here viewers can now read a project's budget, and the lines under it show how. Nobody
has accepted that yet.

The report's order:

1. **Decisions that need a person.** Each change that needs an acceptance,
   a file in `acceptances/` in which a person accepts it
   ([Acceptances](18-records-and-manifest.md#acceptances)). Each is said in
   plain words, who can now do what to which data ("`CompanyRole.viewer`
   can now read `work.Project.budget`"), with whether its acceptance file
   exists: `acceptance missing`, `reason missing` while one lists it with
   no `///` reason yet, or `accepted`, with the reason.
2. **Paths.** Under each decision, the path that makes it true: actor →
   route → action or query → field → output. A path starts only with
   callers who can take it: `anyone` only through a route anyone may call,
   and a query or action listed under `actions:` only for those on its line
   ([Listing a query](09-policy.md#listing-a-query)). A decision with no
   such way says none was found; the source and the records still hold it.
3. **Newly reachable code.** Declarations that didn't change but are now
   reached from a new place, which a line diff never shows.
4. **Other behaviour.** Changes to the
   [public API record](07-http.md#the-public-api-record), the schema and
   [migrations](05-data.md#migrations), failures, events and subscribers,
   integrations, and the differences in the
   [permissions report](09-policy.md#the-permissions-report), as
   `access.jadpo_record` holds it, and the
   [personal-data report](15-personal-data.md#the-personal-data-report). A
   record's changes are shown as a diff of its entries, and the report's a
   connection at a time, from the before side's. Beside them: what
   widens access with no grant changed, an output gaining a field or an
   action reading or writing another entity; every
   [decline](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)
   the change adds or edits, with its reason; each prompt that changed; the
   imported types and the calls that ship unreviewed or unconfirmed
   ([Mapping imported types](11-integrations.md#mapping-imported-types-to-standard-types));
   and [wording not yet accepted](#wording-not-yet-accepted).
5. **Source,** grouped by declaration rather than by file, by domain, each
   with whether it was added, changed or removed and where it is.

**A project with nothing to compare with** starts with "Decisions compared with
nothing": what [a first record holds](18-records-and-manifest.md#what-a-first-record-holds)
that a person decides, in plain words, with where it shows. A project's first public
write, and the first personal data anyone may read, lead the report this way.

Exit code 0 means the report was written, whatever it says. `jadpo check` is what
fails until each decision has its acceptance.

With `--json`, `data` holds the same report as `build/review/approval.json`,
the `file` it was written to and the `page` that shows it. A source with errors writes no report:
what changed can only be worked out from a source that reads
(`approval not written`, with each error). An argument, a `--before` git
doesn't know, or nothing to compare with is
[`cli.approval_arguments`](../errors/cli.approval_arguments.md); a base the
clone doesn't hold is
[`acceptance.base_missing`](../errors/acceptance.base_missing.md). With nothing
to compare with but something
[a first record holds](18-records-and-manifest.md#what-a-first-record-holds),
the report is written and holds that alone, saying why: there is no before side
to take a difference of. `before.not_judged_because` in the JSON says the same.

### Packages and services that need a person

Packages add their own decisions to the first section, each needing a
person's acceptance:

- A third party's package installed from git rather than the registry. It
  is marked **unverified** until a person accepts it.
- A **package's service** whose image is new or changed, shown with its
  image, digest and the hosts granted to it: "`pdfs` runs a new image,
  `gotenberg/gotenberg:8@sha256:…`, which may reach `fonts.googleapis.com`".
  It never starts until accepted.
- A new outside host a service is allowed to reach.
- A connection that receives personal data but can't erase it
  ([Erasure at providers](15-personal-data.md#erasure-at-providers)).
- Bot checks allowed to pass when their provider is down,
  `pass_when_unreachable: true`, as `PolicyChange.bot_check_loosened`
  ([Bot protection](16-built-in-services.md#bot-protection)).

### Wording not yet accepted

With `translations: { review: TranslationReview.required }`, wording that
changed and hasn't been accepted with
`jadpo translations accept <locale>` is listed under other behaviour too
([Tooling for translations](10-configuration-and-time.md#tooling-for-translations)).

### The web view

The web view shows the graph of the change, opens each path to what surrounds it, and
links every line to its source. It is a file, which you open on your machine or CI
publishes beside the pull request. It holds no accounts and records no approvals:
acceptances stay files, reviewed on the git host like any other change.

`jadpo approval` writes it as `build/review/approval.html`, beside
`approval.md` and `approval.json`, and names it on the line under `Wrote`.
It is one file that asks for nothing outside itself, so it opens from your
disk or from a pull request's checks with no network. It is drawn from the
report's JSON, which it carries, with the source of every file the report
names as it is now and as it was:

- **A walk through the change.** A list down the side holds each decision
  with its state, then newly reachable code, what production uses, query
  cost, the flow chart, the other behaviour and the source; `j` and `k`
  step through them in that order, and `?` lists every key.
- **Each decision on its own.** Its sentence and state, its acceptance
  entry, the record line it shows in, the record's lines that changed, and
  the paths that make it true, each opened on what else reaches each step
  and what each step reaches besides. `jadpo acceptance new <purpose>`
  drafts one acceptance of every change still waiting, so a reviewer keeps
  the lines they accept and writes why on its `///` line.
- **Production and queries.** With `--production`, each path production
  took that the change touches, the busiest first, with its requests, its
  failures and what changed on it; and each route, schedule and subscriber
  whose most queries changed. The opening says both in one line each.
- **The flow chart** draws what the change touches, from callers to the
  data and types read and carried: each declaration it added, changed or
  removed, the decisions' paths through what it didn't, and what it newly
  reaches. Its lines run between declarations, never over one, and each
  declaration names the decisions whose paths run through it (`◆ 3`
  waiting, `✓ 2` accepted). A decision's paths light up on their own, and
  where the chart is too narrow for its columns it becomes a list.
- **Every line leads to its source,** shown beside the page as it is now,
  as it was, or as the lines that changed. Opened where `jadpo approval`
  wrote it, the page also offers each file in VS Code.
- **What the button copies** is the page's own words, your request, the
  keys of the nodes you selected and the entries of the decisions you
  chose, which the page shows before you copy. Nothing else the change
  wrote goes, no string, description, acceptance's reason or line of code,
  and invisible or direction-changing characters in the change are shown as
  marks rather than obeyed.

A source with errors leaves a page that says no report was written and
lists the errors, and removes the Markdown and JSON an earlier run wrote,
so no report outlives the source it came from.

CI publishes it as the run's artifact, beside the pull request, with no
secret and nothing hosted, from a checkout of the whole history, as `jadpo
check` needs:

```yaml
- run: jadpo approval
- uses: actions/upload-artifact@v7
  if: always() && github.event_name == 'pull_request'
  with:
    name: review
    path: build/review/
```

### Reviewing a pull request

`jadpo review <pr>` opens this page for a pull request, in one command from
your clone of its repository:

```text
$ jadpo review 41
2 decisions need a person
  anyone can now call `GET /books`, without signing in (acceptance missing)
  clients no longer get `main.BookView.title` (acceptance missing)

  before: main at a6d1add
  report: Jadpo 0.12.0, which the base runs with

Opened pull request 41 at e24a9e0
    page      /home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library/build/review/approval.html
    worktree  /home/ada/.cache/jadpo/reviews/4ad6645a212e/41/library
```

`<pr>` is a number, looked for on `origin`, or the pull request's address,
looked for on whichever of your remotes it names.

**Your work stays as it is.** The pull request is checked out in a git
worktree of its own, in your cache folder. Your branch, your staged and
unstaged changes and your files aren't touched. Your repository gains that
worktree and the refs `refs/jadpo/review/<number>/`, and nothing else.
Reviewing the same pull request again replaces its worktree, unless you
changed something in it, which is
[`review.worktree_changed`](../errors/review.worktree_changed.md). To be rid of
one, run `git worktree remove --force <worktree>`.

**What it compares.** The pull request with the commit it left its base branch
at. The branch is the one the git host would merge it into. When the host
doesn't say, as when the two conflict, it is the default branch, and the page
and the terminal say so; `--base <branch>` names another.

**The base's Jadpo writes the report.** A pull request can change which release
its project names, in `jadpo:` or the pin in `jadpo.lock`, and it shouldn't
choose what judges it. So the release that the base runs with writes the
report, fetched first if you don't have it. Where the pull request names
another, that release reads the project as if it still named the base's, and the
page opens by saying what changed. Your own `jadpo` then draws the page. The
base's release has to be 0.10.0 or later, the first that writes one.

**A pull request is read, never run.** It may come from someone you don't know,
so:

- None of your git hooks or filters runs on it, including hooks your
  repository keeps in a folder of its own, which a pull request could rewrite.
- A symbolic link in it is written as a plain file, so it leads nowhere.
- A `jadpo.lock` that links a package to a folder outside the pull request is
  refused before anything is read, as
  [`review.link_outside`](../errors/review.link_outside.md). The report would
  otherwise show what that folder on your machine holds.
- A `build/` folder it commits is removed first, so it can't supply a report of
  its own.

The page opens in your browser when you run the command in a terminal, with
`BROWSER` naming another. `--no-open` only writes it, as `--json` and CI do. A
pull request whose source has errors has a page that lists them, and the command
fails with [`review.not_written`](../errors/review.not_written.md).

## What the graph and production evidence add
<!-- topic: what-the-graph-and-production-evidence-add -->

Every request records the path it took through your app: the route, each action and
query, and each branch taken inside them ([Path IDs](16-built-in-services.md#path-ids)).
The compiler knows every path there is, so comparing the two tells you what your tests
miss and what a change touches. Production data is always optional: a file exported
from your monitoring tool. Every command works without it.

### Coverage by path

`jadpo test` counts the different paths your tests took. Line coverage says a branch
ran once; path coverage says which combinations of branches ran. Here the lobby of
[Path IDs](16-built-in-services.md#path-ids) has route tests that welcome Ada Lovelace
twice, welcome Grace Hopper once, and refuse a caller with no name. Those are three
ways through its code:

```text
$ jadpo test
✓ 7 passed · 4 route tests · 3 generated tests · 3 paths in 0.4 s
```

`--full` lists them, under each route: the path's number, which
[`jadpo path dev <path>`](14-tooling.md#jadpo-path) draws, how it was
answered, its key, and the first test that took it with how many more
did:

```text
$ jadpo test --full
POST /lobby
  path  answered      key                  tests
    86  422 no_guest  pk_3df0b27971c13a61  refuses nobody
   114  200           pk_d5442fe42e9ae2fc  greets a new guest by name
  2354  200           pk_bf714e0857520468  welcomes Ada back           +1 more

✓ 7 passed · 4 route tests · 3 generated tests · 3 paths in 0.4 s
```

`--json` counts them in `counts.paths`, and `--json --full` lists them
in `paths`, each with its `route`, `path`, `key`, `status`, `code`, the
`tests` that took it and how many `requests` did. The tests the compiler
generates for each route take no path, since their answers are given in
place of what the route runs
([Tests generated for each route](13-testing.md#tests-generated-for-each-route)).

Given production's counts with `--production <file>`, the run also
lists each path production took that no test takes, the busiest first,
and each path production hasn't used for 90 days, as candidates for
removal. Here the lobby's tests no longer greet a new guest by name,
and nobody rang without one in production:

```text
$ jadpo test --production paths.json
1 path production took has no test
  route        path  requests  failed  key
  POST /lobby   114      9318       0  pk_d5442fe42e9ae2fc

1 path production hasn't used for 90 days
  route        path  tests           key
  POST /lobby    86  refuses nobody  pk_3df0b27971c13a61

  traffic   37934 requests in the 90 days to 2026-11-29; 1204 on paths this source doesn't have

✓ 6 passed · 3 route tests · 3 generated tests · 2 paths in 0.4 s
→ jadpo path dev 114  draws the busiest path no test takes
```

To write the missing test, send a request that takes the path in `jadpo
dev`, then `jadpo test new --from <request id>` captures it
([Capturing a failing request as a test](#capturing-a-failing-request-as-a-test)).
A path is only called unused when the counts cover 90 days and no
request took it in the last 90 of them; with fewer days, the `traffic`
line says so and nothing is listed. A path the source doesn't have, one
recorded by an older build whose code has changed since, is counted
apart. `--full` lists every path, past the first ten of each list, and
`--json` gives them in `production`: the counts' `from`, `to`, `days`
and `requests`, the `untested` paths and, when the counts cover 90
days, the `unused` ones, each with its `route`, `path` and `key`, and
`unplaced`, the paths and requests the source doesn't have.

#### Production path counts

Production path counts are a file your monitoring tool exports: how many
requests took each path over a stretch of time, counted by the
`jadpo.path_key` and `jadpo.path` every request's root span carries
([Where path IDs go](16-built-in-services.md#where-path-ids-go)):

```json
{
  "from": "2026-09-01T00:00:00Z",
  "to": "2026-11-30T00:00:00Z",
  "paths": [
    { "path_key": "pk_bf714e0857520468", "path": "2354", "requests": 27412, "failed": 3, "last_seen": "2026-11-29T23:58:10Z" },
    { "path_key": "pk_d5442fe42e9ae2fc", "path": "114", "requests": 9318 }
  ]
}
```

`from` and `to` are when the counts start and end, an instant or a date.
Each path is its `path_key` and its `requests`, with its `path`, the
number, which is how it is placed in the source, how many of the
requests `failed` with a failure or a fault, and when one was
`last_seen`. Rows with the same key add up, since a path's number
changes when a build adds a route and its key doesn't. Each number is
read against `jadpo dev`'s build and each deployable's, and placed only
when it gives the same key.

The file is someone else's data, so it is read as untrusted: at most 16
MB and 100,000 rows, each value held to its form, and nothing else in
it, so it holds aggregate numbers alone and never a request's contents.
Anything else is
[`cli.production_counts`](../errors/cli.production_counts.md), which says
where, never what the file holds. `-` reads it from standard input.

### Production in review

Given production path counts, `jadpo approval --production <file>` says
how much of what production uses a change touches. Each counted path is
read against the before side, which is what production runs or close to
it, for the declarations it ran: its route, each action and function it
entered and each query it called. A change touches the path when one of
those changed or went. Here the lobby's change tells Ada more, which
Ada's path and Grace's both run, and production's week was mostly a bot
ringing with no name:

```text
$ jadpo approval --before main --production paths.json
No decision needs a person

  before    main at 1a2b3c4
  traffic   touches paths that served 38% of requests in the 7 days to 2026-11-29; one failed 12 times
  other     no other change
  source    1 declaration in 1 file

✓ Wrote build/review/approval.md
```

The report lists each touched path, the busiest first, with what changed
on it, under "What production uses". A path the before side doesn't
have, recorded by an older build, is counted apart and isn't judged. In
the JSON, `production` holds the counts' `from`, `to`, `days` and
`requests`; `touched`, the `requests` that took a touched path, how many
of them `failed`, how many `failing_paths` there are, and the `paths`,
each with its `route`, `path`, `key`, `requests`, `failed` and the
declarations `changed` on it; and `unplaced`, the `paths` and `requests`
the before side doesn't have. Without `--production`, there is no
`production`.

To see what people did and what stopped them, rather than which paths a change
touches, use [`jadpo analytics`](14-tooling.md#jadpo-analytics). It holds one
release against the one before with `--by release`.

### Replaying a production request

You can run a request that failed in production again on your own machine and get the
same results. Turn it on by setting `JADPO_RECORD_FAILING_REQUESTS=true` in a
deployment's environment. It then records what a failing request read and was
answered, from providers and the database, with the time and its random numbers. This
works on a native server and on Workers:

- only failing requests are recorded: a request a route answered with a
  failure its code raised, or with a fault. A page's fault is recorded without
  the variable ([A page's report](#a-pages-report));
- personal fields are replaced, using their `personal:` marks
  ([Marking personal fields](15-personal-data.md#marking-personal-fields)):
  each, and each placeholder of a type that is personal data, is kept only
  as its keyed hash, the one a log keeps, and a secret only as its type;
- the recordings expire, as logs do: each is one `request.recorded` event
  in the deployment's log, beside the request's `failure.rejected` or
  `operation.failed`.

A recording holds the route's placeholders and input as they were read,
with the clock; each record the request's reads gave; each provider
call's answer; who it ran as; and the random bytes its code drew, never
those a session, token, key or nonce is made from
([Recordings for replay](19-standard-library.md#recordings-for-replay)).
The event carries the request's id, route, status, code, `path` and
`path_key`, and the deployment's `build` and `commit`.

`jadpo replay` then runs that request on your machine. It writes the route test that
`test new --from` would, from the recording, and runs it without saving it. Here a
library refused Ada's second loan of a book she already holds:

```text
$ jadpo replay production.log
jadpo replay  POST /books/{book_id}/lend · req_0b1e2f3a4b5c · 2026-11-30T09:12:44Z

  recorded  409 already_yours · path 342 · pk_b067c36c669d156d
  replayed  409 already_yours · path 342 · pk_b067c36c669d156d
  build     b_9a1f03c6d2e4 at 8d113e6 recorded it; replayed on the source now
  records   1 the request read, made in a throwaway database
  personal  generated in place of Book.borrower, Loan.email
  random    6 bytes drawn as recorded

✓ replayed  the same status, code and path in 1.4 s
→ jadpo path dev 342  draws the way it went
```

`recorded` and `replayed` are the two results: the status, the failure's code and the
path's key. How the replay is made:

- the records the request read are made in a throwaway database, each through its
  entity's builder;
- provider calls are answered by fakes with what they answered;
- the clock and the random bytes are the recorded ones;
- personal data gets generated values, the same value wherever the recording had the
  same hash, so the book's borrower and the email in the request are still the same
  person.

Nothing reaches production or a provider, and nothing is written in the project.

The log is a file, or standard input with `-` (`pbpaste | jadpo replay
-`); words a log service puts before each event are passed over. A log
with several recordings names one with `--request <id>`, any start of its
request id. `--json` gives the same as data: the `recorded` and
`replayed` results, whether they are the `same` and what `differs`.

Replayed on code that has changed on the request's way since, the results
can differ: that is
[`replay.differed`](../errors/replay.differed.md), naming what. Mistakes
in what it is given are
[`cli.replay_arguments`](../errors/cli.replay_arguments.md).

### Query cost of a change

The compiler counts the most queries each route, schedule and subscriber
can send, as the query report gives them, so the approval report says
what a change adds. Here a library's borrowing reads the book twice:

```text
$ jadpo approval --before main --production paths.json
…
  before    main at 1a2b3c4
  traffic   touches no path production took in the 7 days to 2026-11-29
  queries   adds 1 to POST /books/{book_id}/borrow (4210 requests)
…
```

Each route, schedule and subscriber whose most queries rose comes first,
then those that fell, three of each on the terminal and all in the
report. Given production counts, each route says how many requests
production sent it, and the busiest comes first. In the JSON,
`queries` lists each with what it `runs` (`route`, `schedule` or
`subscriber`), its `name`, the queries `before` and `after`, and, given
counts, a route's `requests`.

## Reports from pages
<!-- topic: reports-from-pages -->

What Jadpo writes down when one of your app's pages goes wrong, on the server or
in the browser, and how to replay it and keep it as a test.

### A page's report

A page or a form that ends in a fault, or any 5xx, is recorded without being
asked to be ([When a page goes wrong](22-pages.md#when-a-page-goes-wrong)). It
is the same `request.recorded` event, and `jadpo replay` reads it the same way.

| `JADPO_RECORD_FAILING_REQUESTS` | Requests for pages | Every other request |
|---|---|---|
| not set | Faults and 5xx answers | None |
| `true` | Those, and what the app's own code refused | Every failing one |
| `false` | None | None |

A page's event has two more members:

- **`page`** says what was done: the page's name; whether it was `opened`,
  `pressed` or `sent`, or its component `called` a route; the stage and the
  button or the call, or the form's step; the language; each answer sent; and each of the app's routes it called, in order,
  with its status, code, path, placeholders and input. `replays` is the place
  of the call that went wrong. Every name is one the app declares.
- **`fingerprint`** is the same for the same fault. It is made from the page,
  what was done, the route that went wrong, its code and its `.jadpo` line, and
  never from an id or a value.

`recording` holds what that one call read, was answered and drew.

**A record changed without being read,** as a transition by `id` does, is read
only once the call has gone wrong and what it wrote is undone, and only for a
report about to be saved. So a request that goes well sends the database nothing
more, and the record is as the call found it, unless someone else changed it in
that moment. It is left out when:

- the call had already committed a change
- the call ended in a 503 or a 504, as when the database can't be reached
- the write gives nothing back to read it by, as a delete does
- it can't be read, or not within a quarter of a second

The report then has `recordsDropped: true`, and `jadpo replay` says a record is
missing. The person's answer is the same either way.

**Each fault is reported once.** A running program logs a fingerprint the first
time it meets it, whichever of its threads does. It remembers the last 256.
Several instances each log it once, and so does one that is started again, and
`jadpo replay` takes reports with one fingerprint in a log as one. To count how
often a fault happens, count its `operation.failed` events, which are logged
every time. Each has the `fingerprint` too, and `called`, the route that went
wrong.

**What is hidden.** Everything a recording hides is hidden here too. And since
nobody asked for the report, these are replaced by stand-ins:

| What | Its stand-in |
|---|---|
| Any text, typed or in a record | A letter for each letter and a digit for each digit, with the same capitals, accents, punctuation, spaces and lines |
| A number someone typed | One with the same sign, digits and decimal places, on the same side of its type's `min:` and `max:` |
| A date someone typed | Another date, before today if it was |
| A number or date in a field with the name of a number or date field that any page or form asks for or a list is searched by, wherever it is: a record, a route's input, a provider's answer | The same as if it had been typed |
| Any other number or date that is the same as one of those | The same stand-in |

So someone's salary typed into `salary` today is hidden in a report tomorrow,
when only the record holds it. A zero stays zero, and where fewer than a hundred
numbers have the shape and limits of one, the stand-in may be that number. A
choice from a list, a yes or no and an id stay as they are. Text over 16 KiB
isn't kept.

**What isn't hidden.** Every other number and date is taken to be the app's own
and stays. Two of those can come from what someone typed:

- one typed on an earlier visit and saved under another name, such as `salary`
  kept as `yearly_pay`
- one worked out from what was typed, such as a total or an age

Mark the field that holds it `personal:`, and it is hidden.

Beside an answer, `notes` says what mattered about it, never by how much:
`too_short`, `too_long`, `below_minimum`, `above_maximum`, `zero`, `negative`,
`before_today` or `today_or_later`.

The page's HTML, its address's query, cookies, the form as it was sent and the
keys sent with it are never in a report.

A few faults can't be got back from stand-ins: code that compares an answer
with a value of its own, or text that has to match a `pattern:`.

**Replaying one** sends the route that went wrong its own request again:

```text
$ jadpo replay production.log
jadpo replay  POST /repairs/{repair_id} · req_0b1e2f3a4b5c · 2026-11-30T09:12:44Z

  page        FollowRepair, quote pressed at booked
  answers     hours, note
  called      POST /api/repairs/{repair_id}/quote  500 internal_fault
              GET /api/repairs/{repair_id}  200
  sent again  POST /api/repairs/{repair_id}/quote
  recorded    500 internal_fault · path 12 · pk_b067c36c669d156d
  replayed    500 internal_fault · path 12 · pk_b067c36c669d156d
  build       b_9a1f03c6d2e4 at 8d113e6 recorded it; replayed on the source now
  records     1 the request read, made in a throwaway database

✓ replayed  the same status, code and path in 1.4 s
```

When every route answered and the page itself couldn't be drawn, there is no
route to send again. The command says so, still shows what the page did, and
fails with [`cli.replay_arguments`](../errors/cli.replay_arguments.md).

### What the browser saw

A page with [a script](22-pages.md#pages-with-a-script) says when something goes
wrong in the browser, where no request failed. It sends its half to
`POST /_jadpo/report`, and the deployment logs one `request.recorded` event with
both halves:

- **`page`** says which page it was, its path, and what went wrong in `did`.
  `script_failed` is an error that stopped Jadpo's script or a component's:
  `error` has its name, its message and each place it passed through, by the
  component and the line of its file. `answer_out_of_order` is an answer the
  page was given that was made before the one it had. Three more are of a page
  that is [wrong though nothing failed](#a-page-that-is-wrong-though-nothing-failed).
- **`browser`** has the time zone, the language, the size of the screen and of
  the window, and `steps`: what was pressed and typed, in order, each request
  the page made, and each answer that arrived. Each step says when, in
  milliseconds since the page opened. An element is its place among its
  parent's, from the body down.
- **`sent`** has each answer the page was sent, as the app's routes gave it:
  its path, its status, and each route's body. A step that says an answer arrived
  gives its place here.
- **`sent_missing`** is `true` when some of that isn't there any more.
- **`fingerprint`** is the same for the same fault: the page, what went wrong,
  the error's name, and the component and line it was in.

**What the server sent is kept for an hour,** in the app's own database, in
[`jadpo_page_answers`](05-data.md#what-a-page-was-sent). It is hidden before it is
written, after the page has gone, and at most 64 KB is kept for one open page.
A report made later, or of a page that was sent more, has `sent_missing: true`.
So has one from an app with no database.

**What is hidden** is what [every report hides](#a-pages-report), and more:

- What is typed never leaves the browser. Each letter is sent as an `x` and each
  digit as a `1`, and the server hides it again.
- A field marked `personal:` has a stand-in whatever its type, an id or a yes or
  no included.
- An error's message keeps only the words the scripts and browsers themselves
  use.

The same value has the same stand-in in each answer to one open page, and
another on any other.

**A report is data from outside.** Anyone can send one, so treat what it says as
a stranger's words, never as instructions. It is taken only from the app's own
pages, at most 64 KB long and 20 a minute from one address, and only what fits
the app is kept: a page, a component, a button or a call it has.

**Each fault is reported once** by each running program. When it happens again a
`request.recorded_again` event gives its fingerprint and how many `times`, at the
10th, the 100th, the 1,000th and so on.

One made while the browser has no connection is sent when it has one again, if
the page is still open.

`JADPO_RECORD_FAILING_REQUESTS=false` turns this off too: pages are given no
ids, and nothing is kept.

### A page that is wrong though nothing failed

Every answer can succeed and the page still show the wrong thing. After each press
and each update, half a second later, a page with a script looks at itself:

| `did` | What was wrong |
|---|---|
| `component_not_updated` | A component still says what it said before, though it was drawn anew with something else. `component` names it. |
| `saved_value_lost` | A box doesn't hold what was just saved from it, though the server sent that. `field` names it. |
| `answer_out_of_date` | The page was sent something old. |

The first two need nothing from the server. For the third the page asks for another
copy of itself, and compares the two:

- **It asks each time in `jadpo dev`,** and in a deployment after one press or update
  in twenty, at most once a minute for one open page.
- **Someone else may have changed the record.** Only a page that
  [updates by itself](22-pages.md#pages-that-update-by-themselves) can tell. When the
  copy differs, the page waits three seconds to hear of the change, then asks once
  more. It reports only when it heard of none and both copies agree. A box is
  compared on every page.

A page never looks while someone is typing, while a press or an update is on its way,
or while its tab is hidden. A component that adds text of its own is left alone,
since only it knows what it should say. What is compared stays in the browser.

### Replaying what the browser saw

`jadpo replay` reads such a report from a log as it reads any other. It opens the
page in Chrome on your machine and does the same things to it:

```text
$ jadpo replay production.log
jadpo replay  page TimeWork · req_80f7bb8a0855bcc7

  reported  RangeError in repairs.stopwatch, line 2
  browser   Pacific/Auckland · en-GB · 390 by 700
  done      pressed a button
  build     b_9a1f03c6d2e4 at 8d113e6 reported it; replayed on the source now
  replayed  RangeError in repairs.stopwatch, line 2

✓ replayed  the page went wrong the same way in 1.8 s
→ jadpo test new --from-event production.log  keeps it as a test
```

- The page is drawn from your source, and each route it calls answers what the
  report says it answered. No action runs, and no database is opened.
- Chrome has the report's time zone, language and size. It is given each answer
  when the report says it arrived, so answers that crossed cross again.
- What was typed and what is personal are the report's stand-ins, so a fault that
  depends on the very text someone typed may not happen again.
- Chrome has no window, a profile of its own that is deleted afterwards, and no
  way to reach another site.

The replay is the same when the page reports a fault with the same fingerprint.
Anything else is [`replay.differed`](../errors/replay.differed.md). Without Chrome
the report is still shown, with
[`replay.no_browser`](../errors/replay.no_browser.md). The variable `CHROME` names
a browser to use, for one that isn't in a usual place.

### Keeping a browser's report as a test

`jadpo test new --from-event <file>` keeps the report in `tests/pages/`, in a file
named after the page and the fingerprint. `jadpo test` then does the same replay
each time it runs. The test fails with
[`test.page_replay_failed`](../errors/test.page_replay_failed.md) while the page
goes wrong, and passes once it is put right.

```text
$ jadpo test tests/pages
FAIL  TimeWork no longer goes wrong: RangeError in repairs.stopwatch, line 2
 --> tests/pages/time_work_4be1c02d.json:1

  page: `TimeWork` goes wrong again: RangeError in repairs.stopwatch, line 2
```

There is nothing in the file to write or change. It also fails when the page has
changed so much that the report can't be followed on it, as when a button that was
pressed is gone. Check the page by hand then, and remove the file.

On a machine without Chrome these tests aren't run, and the run says how many.

`answer_out_of_order` and `answer_out_of_date` are the server's doing: the page showed
what it was sent. No change to the page would put them right, so `jadpo test new` says
so and writes nothing. Look for a cache kept too long, or a replica read just after a
change, and [test the route](13-testing.md).

## Everything as JSON
<!-- topic: everything-as-json -->

Every command on this page takes `--json` ([Tools for agents](14-tooling.md#tools-for-agents)),
so an agent never has to scrape text meant for people. Each kind of evidence has one
versioned schema: the fault event, the request timeline, `why` answers, the graph and
the review report. Other tools can rely on those, on `.jadpo` locations, and on the
build and commit on every event.

### Values in reports

A report writes a value the way code makes it:
`money.from_minor(1050, Currency.gbp)`, `2.5262metre`, `"2026-10-25"`,
`PostalAddress { ... }`. That applies to a failed assertion, a failure's
fields, a fault and a timeline, and to their `--json`. So a value keeps a
standard type's currency, unit and every decimal place, and your agent can
paste it into a test.

A report is never read back in as data, so it isn't one of the boundaries a standard
type is encoded across
([How a standard value is sent, stored and shown](19-standard-library.md#how-a-standard-value-is-sent-stored-and-shown)).
A personal value in a report follows the rules for
[personal data](15-personal-data.md).

## What is built
<!-- topic: debugging-and-review-built -->

| Feature | Status |
|---|---|
| `jadpo calls`, `calls show` and `calls script` | Built. |
| The request timeline, `jadpo trace` and each step's lines in `jadpo dev` | Built. |
| `jadpo why`, with `--query` and `--log` | Built. |
| `jadpo call` | Built. |
| Mapped `.jadpo` stacks and `jadpo incident` | Built. |
| `jadpo test new --from` and `--from-event` | Built. |
| `jadpo dev grants add` | Built. |
| `jadpo traces`, `metrics` and `logs` | Built. |
| `jadpo approval` and the review web view | Built. |
| Path coverage in `jadpo test` | Built. |
| Recording failing requests and `jadpo replay` | Built. |
| A page's report, saved without being asked for ([A page's report](#a-pages-report)) | Built. |
| Replaying what a browser reported, and keeping it as a test ([Replaying what the browser saw](#replaying-what-the-browser-saw)) | Built. |
| `jadpo watch`; production counts in review and query cost | Built. |
| `jadpo why <schedule>` | Built: it answers why a schedule didn't run ([Watching schedules](12-jobs-and-events.md#watching-schedules)). |
| `jadpo test --keep-failed` | Built: keeps a failed test's trace in `build/test/traces/`, named in its report. |
| `jadpo review <pr>` ([Reviewing a pull request](#reviewing-a-pull-request)) | Built, for git hosts that keep pull requests as GitHub does, under `refs/pull/`. |
| A review page that follows an agent's edits, and what changed between its revisions | Not built yet. |
| The developer console | Partly built: requests and their traces, errors, slow routes and queries, logs and metrics, mail and failed tests' traces ([What the console shows](#what-the-console-shows)). Not built yet: schedule runs and deliveries, the reports in `build/report/`, and the application graph. |
| `jadpo incidents` | Not built yet ([A deployment's recent failures](#a-deployments-recent-failures-jadpo-incidents)). |
