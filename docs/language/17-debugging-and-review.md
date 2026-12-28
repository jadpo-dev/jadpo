---
title: Debugging
area: 17
status: decided
checked-with: this checkout's jadpo on every gate run
rules: []
---

# Debugging
<!-- topic: debugging-and-review -->

Jadpo code is written mainly by coding agents and read by people, so two
jobs matter most. When something goes wrong, you or your agent need to get
from the symptom to the `.jadpo` line and the reason, without reading the
code Jadpo generates. And when an agent hands over a large change, you need
to see what it does to your app, such as who can now read which data,
before you read it line by line. This page covers both: where errors
point, how to see what a request did and why, and how to review a change.

The command line and the developer console show the same evidence. The compiler and the runtime record that evidence, and
each view only displays it. If the console shows why a caller was refused,
that's because the compiler and the runtime recorded the reason, not
because the console worked it out.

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
| JSON for agents | Every command and view ([Tools for agents](14-tooling.md#tools-for-agents)) |
| Coverage by path | Tests and production compared path by path |
| Production in review | The approval report shows traffic and failures on the paths a change touches |
| Replaying a production request | Opt-in recording of what each effect returned, replayed locally |
| Query cost of a change | Queries added or removed per path, in the approval report |

Most of this isn't built yet; [What is built](#what-is-built) says which
parts are.

### A request in `jadpo dev`

`jadpo dev` runs your app and prints one line for each request, with its
request id, its status and how long it took, so it is where most debugging
starts. Here is a small app with one route, which stores nothing and which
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

`RouteAuthentication`, `Access`, `Text` and `Bool` are built into Jadpo, and
every other name is declared here. Run `jadpo api update` once, then
`jadpo dev`, and send it two requests:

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
    routes  2 routes
serving: saves reload, press ctrl-c to quit
req_4035  POST /todos                        200   6 ms   127.0.0.1
req_beb8  POST /todos                        422 invalid_input   0 ms   127.0.0.1
```

The second title isn't text, so the app refused it with a 422 and said why.
Its line shows the start of the request's id, which the caller also has in
the `x-request-id` header and an error's `request_id`, so a report from a
caller leads to the line.

## Errors point at the `.jadpo` line
<!-- topic: errors-point-at-the-jadpo-line -->

Every stack, log event and error response that names a place names a
`.jadpo` file and line, never the generated code. You don't turn this on;
it is always the case. The compiler writes a source map, a record of which
`.jadpo` line each piece of generated code came from. Before a frame is
logged, the runtime uses that map to rewrite it, on the native target and
on WebAssembly alike. A fault reads:

```text
{"event":"operation.failed","classification":"int_overflow","cause":null,
 "request_id":"req_0b1e…","build":"b_9a1f03c6d2e4","commit":"8d113e6…",
 "stack":[
   "domains/ordering/actions/price_line.jadpo:6  action price_line",
   "domains/ordering/actions/place_order.jadpo:11  action place_order",
   "domains/ordering/routes/orders.jadpo:8  route POST /orders"]}
```

The innermost frame comes first, and the last is the route the request
came in by. A recursion's frames are one, with how many it stands for
(`main.jadpo:5  function down (1000 times)`), and past 40 frames the
middle is counted rather than listed, so an event stays one line.

A frame inside the runtime's own code shows as `runtime: <component>`
rather than a generated-code path: `runtime: store` when a database
refused, `runtime: provider calls` when a provider's answer couldn't be
read, `runtime: requests` when the runtime failed before any of your code
ran. That tells you the fault is in Jadpo, not in your app. A panic, which
is always Jadpo's own mistake, is logged as `runtime.panicked`, its one
frame the part of Jadpo it happened in (`runtime: http`), and never its
message.

A domain failure, an outcome your app declares such as `TodoNotFound`,
still logs no stack. It logs only where it was raised and the path it
travelled ([Logging](04-failures.md#logging)). Frames carry places and
names, never values.

## Production incidents after the code has changed
<!-- topic: production-incidents-after-the-code-has-changed -->

By the time you look at a production failure, the code may have moved on.
Every production event names the build it came from and its `.jadpo`
frames, and `jadpo incident` takes that event and tells you two things:

1. **Where it happened**, in the source of that build: the file, the line
   and the lines around it. `jadpo build` records the git commit in the
   deployable's build stamp, the small record of what was built
   ([Production builds](18-records-and-manifest.md#production-builds)).
   The runtime logs the stamp with every event, so the command can read
   the old source from git, build it again, and check that it builds to
   the same build id. A build another release of Jadpo made is built
   again with that release, which the command fetches and checks as the
   launcher fetches a pinned one
   ([Fetching a release](14-tooling.md#fetching-a-release)).
2. **Where that code is now**: the same declaration on your current
   branch. Jadpo finds it by its stable identity, an ID that follows a
   declaration through renames and moves
   ([Stable identity](18-records-and-manifest.md#stable-identity)). If the
   declaration has changed, been removed or been split, the command says
   so rather than guessing.

It also draws the way the request went, from the `path` number the event
carries ([Path IDs](16-built-in-services.md#path-ids)), against the build
that ran, as `jadpo path` draws it: the route, each action and function
entered, and the branches taken on the way, which a stack no longer
holds, each with its line as that build had it.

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

`now` says `unchanged`, with the line where the declaration is now; or
`changed`, following the line past the lines added and removed around
it, and saying so when the line itself changed; or `split`, when the line
has moved to a declaration that is new since; or `removed`, when nothing
has the declaration's identity. A build that can't be rebuilt says why,
and its frames are still named, since the event carries them: one made
from a tree with uncommitted changes, which only that tree explains; one
whose commit the repository doesn't hold, with `git fetch` to run; or one
made by a release of Jadpo that can't be fetched, which says why, whose
build id can't be checked. A path is drawn only against a build that
matches; otherwise `path` names the callables the event's frames name,
and says why the number isn't drawn. A build another release made and
matched says so: `rebuilt with jadpo 0.5.2 and it matches`.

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

You can't set a breakpoint in a `.jadpo` file or step through one in an
editor. An editor's debugger would need to map the generated Rust or
WebAssembly back to `.jadpo` lines, and their debug information can't do
that for a language they didn't compile.

Use the [request timeline](#the-request-timeline-in-jadpo-dev),
[`jadpo why`](#jadpo-why-why-the-language-decided-something) and
[captured tests](#capturing-a-failing-request-as-a-test) instead. They
answer the questions a debugger would, in a form both you and your agent
can read. Agents can't use breakpoints anyway.

## `jadpo why`: why the language decided something
<!-- topic: explain-a-decision (was jadpo-why-why-the-language-decided-something) -->

Much of what surprises people in Jadpo is a decision the language made for
them: policy hid a record, a lifecycle filtered it out, a subscriber didn't
run, or a cache answered. `jadpo why` explains one such decision from what
the compiler knows and what was recorded, and it says so when it doesn't
know.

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

Each answer ends with the `.jadpo` place that made the decision: the
grant list or the `visible:` line, each subscriber's `on:`, the query's
`cache:`. On your machine, `jadpo why` reads what `jadpo dev` recorded
and the local database. For production, it reads a log event you
exported, as `jadpo incident` does, so it can only explain what the logs
recorded.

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

`jadpo why <request id> --log <file>` reads the request from a production
log instead, or `--log -` from standard input. It finds the request's
`failure.rejected` or `operation.failed` event in the text as `jadpo
incident` does, and says what that recorded: a record policy concealed,
a call policy refused, a failure the app's own code raised, or a fault.
The log keeps no caller and no record, so it can't say which grant
failed, and it says so; `jadpo incident` shows the lines then and now.

A request's id is the one its `jadpo dev` line and its `x-request-id`
header give, or any start of it. `jadpo why <request id>` names each event
the request emitted by its id, `evt_` and the last 8 hex digits of its
outbox row, and a delivery's id is the last 8 hex digits `jadpo
deliveries` shows. A record is named by its entity and its id, or any
start of it, and `--as` by the user's id. An id nothing kept is
`cli.why_arguments`, naming the nearest that is.

## The request timeline in `jadpo dev`
<!-- topic: the-request-timeline-in-jadpo-dev -->

`jadpo dev` records every request it serves and prints one line for each,
with its request id. `jadpo trace <request id>` shows that request's whole
timeline: the route, the caller, the actions and queries with their SQL,
rows and timings, the writes, the events emitted, the subscribers run, the
calls to outside services, and the outcome. It takes any start of the
request's id, or of its trace's id, which a caught mail names
([The dev inbox](16-built-in-services.md#the-inbox-page)). It is like a development log
that also gives each query's source line. It is built from the spans, the
timed steps of a trace, that Jadpo already records
([Telemetry](16-built-in-services.md#telemetry)).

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

The line gives the route, the caller, the path the request took
([Path IDs](16-built-in-services.md#path-ids)), which `jadpo path dev`
draws, and each action, query and write nested as it ran, with its
time, its rows and each statement it sent, its parameters under it. A
write that committed and the events it emitted end it, with a `then`
line for each subscriber the events ran and how it went
(`then  read_added  succeeded  20 ms  on TodoAdded`). Statements and
values are cut to fit the screen: `--full` shows them whole, and
`--json` gives the timeline's document. In a terminal, `2 queries` on the
request's line is `▲ 2 queries` in the warning colour, and the failure
and its place are in the failure colour.

### What the SQL shows

SQL is shown with placeholders. Its parameters follow the rule for a
failure's internal fields in logs ([Logging](04-failures.md#logging)):
identifiers, numbers, enums, booleans and times are shown as values, and
text as a keyed hash, so you can tell two values apart without seeing
either.

### Where timelines are kept

The last 500 timelines are kept in `build/dev/`, which Jadpo generates and
you never commit. Production records the same spans and sends them through
OpenTelemetry ([Telemetry](16-built-in-services.md#telemetry)), so you
view them in whatever tool your team already uses.

### What gets flagged

A request that runs several queries for one call, or runs a query with no
index to use, is flagged on its line. The query report, which `jadpo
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

Your agent can wait for one part of the code to run and then see its
inputs and outputs, without reading whole logs.

```text
jadpo watch action shipping.book_collection --once --json
jadpo watch domain billing
jadpo watch call couriers.bookings.create --failed
jadpo watch file domains/shipping/actions/book_collection.jadpo
```

### What you can watch

You name the code as the compiler knows it: a route, action, query,
subscriber, schedule, provider operation, domain or file. Add `--failed` or
`--faulted` to see only the runs that failed or faulted. A name the
compiler doesn't know is an error that names the nearest match, as
everywhere else in Jadpo.

### What each match prints

Each match prints the step that ran: its inputs, its output or failure, the
queries, writes, events and calls inside it, its timings, and the request
id, so `jadpo trace <request id>` opens the whole request.

For an action with several changing calls, each step shows its state. A
step that didn't finish is an item for an operator, the person running the
app, to resolve
([What an operator sees](12-jobs-and-events.md#what-an-operator-sees)).

### Waiting for one run

`--once` exits after the first match. Your agent starts the command in the
background, triggers the flow, and waits for the command to finish rather
than polling. `--count <n>` and `--timeout <duration>` limit how long it
waits, and `--json` gives the same output as data.

### Values in full, in development only

`jadpo watch` works only in development. It shows values in full, as the
[development call log](#provider-calls-in-development-jadpo-calls) shows
what was sent to providers, read from data that `jadpo dev` keeps out of
git. Secrets are never shown. In production, only the spans are kept, with
no values ([Telemetry](16-built-in-services.md#telemetry)).

> **Built.** `jadpo dev` keeps each request, each attempt at a delivery
> and each schedule's run whole in `build/dev/watched.jsonl`, the last
> 500, readable by its owner alone: its timeline with each action's,
> query's, write's and provider call's arguments and what it gave,
> written as code writes a value ([Values in reports](#values-in-reports)),
> a secret as `<redacted …>`. `jadpo watch <kind> <name>` watches from
> the moment it starts, so a flow triggered after it is never missed.
> An action, query, subscriber or schedule is named `<domain>.<name>`, or
> by its own name when one domain declares it; a route by its method and
> path as declared; a provider operation as the code calls it; a domain
> by its folder; a file by its path. A route, subscriber or schedule
> matches its whole run; an action, query or call each time it runs;
> and a domain or file the run whose route, subscriber or schedule it
> holds, or else each outermost step written in it. Each match prints
> one block:
>
> ```text
> $ jadpo watch action planning.add_todo --once
> jadpo watch  action planning.add_todo · until 1 match
>
> Waiting for `jadpo dev` to run it; values are shown in full, on this machine only.
>
> ✓ action planning.add_todo  succeeded  4 ms  req_0b1e
>   at        domains/planning/actions/add_todo.jadpo:6
>   input     NewTodo { title: "Buy oat milk" }
>   output    TodoView { id: "0192f0c4-…", title: "Buy oat milk", status: TodoStatus.open }
>   write     Todo.create                 2 ms  1 row
>   emitted   TodoAdded
>
> ✓ 1 match
>
> → jadpo trace req_0b1e  shows the whole request
> ```
>
> The header goes to standard error; each match, the footer and the
> next command to standard output. A failed run reads `✗ … failed
> todo_already_done` with a `failure` line naming where it was raised,
> a faulted one `✗ … fault internal_fault`, and a provider call inside
> shows where its answer came from and how it ended (`3 ms  generated
> ✓ answered`), each step its action reached under a record following
> with its state. `--full` shows each value whole, and the arguments,
> output and SQL of what ran inside. With `--json` each match is one
> document on a line of its own: `kind`, `name`, `place`, `outcome`
> (`succeeded`, `failed` or `faulted`), `code`, `failure`, `ms`, `input`
> (each argument), `output`, `inside` (each step inside it, by `depth`,
> with its values and statements), `steps`, `events`, `requestId`,
> `traceId`, `at` and `run`, what the run was. A kind or name the
> project doesn't have is
> [`cli.watch_arguments`](../errors/cli.watch_arguments.md), naming the
> nearest; a `--timeout` that passes before enough runs is
> [`cli.watch_timed_out`](../errors/cli.watch_timed_out.md). The
> [design notes](notes/17-debugging-and-review.md) record the choices
> behind it.

## Provider calls in development: `jadpo calls`
<!-- topic: provider-calls-in-development-jadpo-calls -->

In `jadpo dev`, every provider operation is faked by default, so nothing
leaves your machine and you need no credentials. A fake answers from the
package's recordings, real answers saved with the package, where it has
some, and from generated defaults otherwise
([Provider calls in development](11-integrations.md#provider-calls-in-development)).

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

Every call is logged, faked or real. The log holds the connection,
resource and operation, the input, the answer or failure in full, where the
answer came from (`recording`, `generated`, `scripted`, `sandbox` or
`service`), the
attempts and retries, how long it took, and the request id and span. So
each call appears in `jadpo trace` beside the queries.

### Listing calls

`jadpo calls` lists the calls, and `--connection`, `--operation` and
`--request` narrow the list. `jadpo calls show <id>` prints one call. Both
take `--json`. The calls are kept with the last 500 timelines in
`build/dev/` and never committed.

### Scripting the next answer

`jadpo calls script <operation> <failure>` sets the next answer to an
operation, in the same form as a test's `fakes:`
([Fakes for integrations](13-testing.md#fakes-for-integrations)). Your
agent can use it to walk through a failure path by hand.

Fakes keep no state. So for a flow that creates an object and then reads
it, either let both calls through to the sandbox, or script the read.

### What the call log shows in full

The log shows inputs and answers in full. Everywhere else, text in a
call's payload is hashed; this is the one exception, and it holds in
development only. Credentials and `secret: true` values are never shown.
In production, only the spans are kept, with no values
([Telemetry](16-built-in-services.md#telemetry)).

### Fake OAuth grants

`jadpo dev grants add <connection> --owner <id>` makes a fake OAuth
grant, the permission a person gives your app to act for them at a
provider, for that owner
([OAuth grants](11-integrations.md#oauth-grants)), in the database a
running `jadpo dev` serves. The owner's code then calls the connection on
its behalf without connecting at the provider. Its token is sealed with the
grants' key as a real one is, which `.env.local` gives `jadpo dev` and the
command alike. A fake grant acts only with faked calls: one let through to
the provider is refused there, and ends the grant as a revoked one.

```text
$ jadpo dev grants add calendar --owner 0192a1f4-7c1e-7d2a-9b3e-5f0c2d8e4a61
Added a fake grant on calendar
    owner   0192a1f4-7c1e-7d2a-9b3e-5f0c2d8e4a61, a Team
    scopes  https://www.googleapis.com/auth/calendar.events
    calls   faked only; one let through to the provider ends it

grant added: calendar, 1 owner

next: jadpo calls  lists the calls made with it
```

In a terminal the first line reads `✓ Added a fake grant on calendar` and
the footer `✓ grant added  calendar · 1 owner`. `--json` gives the
`connection`, the `owner`, its `entity`, the `scopes` and `fake: true`. A
connection whose credential isn't a grant, an owner that isn't an `id`, no
running `jadpo dev`, and a grants' key with no value are each
`cli.dev_arguments`.

> **Built**. Each
> call also appears in its request's `jadpo trace`. `jadpo dev` logs each provider call as it ends in
> `build/dev/calls.jsonl`, and logs an answer from a recording as
> `recording`. `jadpo calls` reads that file. Here is the plain list after
> one booking answered with the generated default and one scripted to find
> its slot taken:
>
> ```text
> $ jadpo calls
>   call    operation                source     answer        time  request
>   call_1  couriers.pickups.create  generated  + answered    0 ms  req_58d4
>   call_2  couriers.pickups.create  scripted   x slot_taken  0 ms  req_9588
>
> calls: 2 calls, 1 answered, 1 failed
>
> next: jadpo calls show call_2  shows what was sent and what came back
> ```
>
> In a terminal, the answers are `✓ answered` and `✗ slot_taken` in their
> colours, and the footer reads `✓ 2 calls  1 answered · 1 failed`. One
> call shown in full, with its request as made and its answer laid out one
> member to a line:
>
> ```text
> $ jadpo calls show call_2
> `couriers.pickups.create` failed with `slot_taken`
>     call     call_2
>     source   scripted
>     request  req_9588e1fb3505d4a7
>     at       2026-10-20T06:34:34.202Z
>     time     0 ms
>
> sent
>   POST https://sandbox.swift-couriers.example/v1/pickups
>   {
>     "postcode": "N1 9GU",
>     "slot": "pm"
>   }
>
> $ jadpo calls script couriers.pickups.create slot_taken
> Scripted `slot_taken` for the next call to `couriers.pickups.create`
>
> next: jadpo calls  shows the call once the app makes it
> ```
>
> The request id in the list is shortened as `jadpo dev`'s request lines
> shorten it, and `--request` takes any start of it. With no calls yet,
> the list says `No calls yet` and points at `jadpo dev`. With filters
> that match nothing, it says `No calls match` and repeats the filters.
> The [design notes for integrations](notes/11-integrations.md) record the
> choices behind the development call log.

## Traces, metrics and logs in development
<!-- topic: traces-metrics-and-logs-in-development -->

In development, your app's telemetry, its traces, metrics and logs, stays
on your machine ([Telemetry](16-built-in-services.md#telemetry)): `jadpo
dev` keeps every request's, whatever `telemetry: { detail: }` sends, the
last 500 in `build/dev/`, which is never committed. `jadpo dev
--export-telemetry` also sends it on to the collector the `telemetry:`
section names, or `OTEL_EXPORTER_OTLP_ENDPOINT`, and doesn't start when
there is nowhere to send. You read it from the command line, as you read
the call log:

| Command | Shows |
|---|---|
| `jadpo traces` | The requests, one line each: its id, route, how it ended, its time, its spans and its trace's id |
| `jadpo metrics` | The metrics the runtime records and your app's own (`monitoring.jadpo`), added up over the requests, a line each series |
| `jadpo logs` | The events your app logged, by level, each with its request |

Each command takes the same filters, which choose requests: by route
(`--route "POST /todos"`), action, domain, failure, slowness
(`--slower-than 200ms`), request id and the path a request took,
`--path` with its number or its key
([Path IDs](16-built-in-services.md#path-ids)), which a request's
duration is measured by. Metrics and logs are those of the
requests chosen, and `jadpo logs --level warn` lists only the levels at
or above. `--follow` keeps printing as new entries arrive, and `--json`
gives the output as data. Here a greeter has answered three visitors and
refused one:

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

In a terminal, how each request ended is `✓ 200` or `✗ nobody_to_greet`
in their colours, and a warning or an error is drawn in its own. With
nothing kept yet, each says `No traces yet` and points at `jadpo dev`;
with filters that match nothing, `No traces match` and the filters. A
filter it can't read is
[`cli.traces_arguments`](../errors/cli.traces_arguments.md), and so on for the
other two. The developer console will show the same data.

## Capturing a failing request as a test
<!-- topic: capturing-a-failing-request-as-a-test -->

The quickest reliable fix starts by reproducing the bug.
`jadpo test new --from <request id>` writes a route test that replays a
request `jadpo dev` recorded, with the data the request read written as
fixtures, the test data a test starts from. The test asserts what was
observed. You change the assertion to what should happen, watch the test
fail, then fix the code. Your agent can do the whole loop.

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

Its sentence names the route and what it answered, for you to reword;
its `clock:` is the time the request came in.

### What the captured test holds

- **Fixtures** go in the domain's `fixtures/` folder and create records
  through the entity's generated operations, each fixture one record made
  by its entity's [builder](13-testing.md#data-builders) with the fields
  the request read, and the fields it didn't from the local database
  ([Shared test data: fixtures](13-testing.md#shared-test-data-fixtures)).
  A record that refers to another the request read takes that one's
  fixture's result, so the todo stays its owner's. The user the request
  ran as is one of them, made as a `Principal.user` the request is sent
  `as:`.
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

### From a production event

`--from-event <file>` does the same from a production event. It uses only
what the event recorded, so it can't write the fixtures; you fill those in
yourself. The file holds the event's line from the log, or the lines
around it: the first `failure.rejected` or `operation.failed` event that
names a route is the one replayed. The test sends that route a request
with the identifiers the failure logged and made-up values for the rest,
and asserts the status and code the event recorded.

## Running a query or action: `jadpo call`
<!-- topic: running-a-query-or-action-jadpo-call -->

Where Rails has an interactive `rails console`, Jadpo has a one-shot
command. `jadpo call` runs one query or action against your local
database as a caller you name, with JSON in and out, so your agent can
script it. `--input` holds the arguments, one JSON object of the
parameters by name, read as a request's body is.

```text
$ jadpo call todos_for_owner --as 0192…a7 --input '{"owner_id":"0192…a7"}'
{"items":[{"id":"0192…f1","title":"Buy milk"}],"next":null}

$ jadpo call complete_todo --as 0192…a7 --input '{"todo_id":"0192…f1"}' --rollback
{"id":"0192…f1","completed_at":"2026-10-12T09:20:00Z"}
rolled back
```

### Policy always applies

`--as <user id>` signs in as that user, through the same principal, the
record of who is calling, that a route would build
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

An action may write. `--rollback` runs it inside a transaction and then
rolls the transaction back, like Rails' `--sandbox`: the action runs up
to its commit, its events written in its transaction, and rolls back
there, so nothing it wrote is kept and nothing it emitted is delivered.
As with [seeds](05-data.md#seeds), `jadpo call` refuses to run against
any environment marked production: every database it would reach must
be on this machine, and one that isn't is refused before anything runs
(`call.production_refused`). No flag skips this. A database with
migrations not yet applied is refused too (`call.unavailable`), since a
call changes nothing it wasn't asked to.

Every call is recorded in the timeline, under a request id of its own,
so `jadpo trace` and `jadpo why` work on it. What a committed action
emits is delivered before the command ends.

## The developer console and the application graph
<!-- topic: the-developer-console (was the-developer-console-and-mcp) -->

The same evidence is also there as a web page. Your coding agent, such as
Claude Code, Codex or Cursor, uses `jadpo` with `--json`, and `jadpo help
--json` for the command reference, so it reads exactly what the page
shows. Jadpo has no MCP server for its own tools.

### What the console shows

`jadpo dev` serves a local page on its own port. It shows recent requests
and their timelines, errors grouped by place, slow routes and queries,
schedule runs and deliveries with their attempts and states
([How a delivery runs](12-jobs-and-events.md#how-a-delivery-runs)), and
the reports in `build/report/`: permissions, personal data, schema and
queries.

The console only reads. To retry or dismiss a delivery, you run
`jadpo deliveries`
([Commands for background work](14-tooling.md#commands-for-background-work)),
and the console shows you how.

### The application graph

The application graph is the compiler's call graph: route → action → query
→ entity, and event → subscriber. It is drawn per domain and opened one
level at a time, with each node linked to its source and its `///`
description. In `jadpo dev`, nodes are coloured by recent traffic, failures
and time spent, and a request you select lights up its path.

### Production monitoring

For production, use your OpenTelemetry tools. The console is for your
machine.

## Reviewing a change
<!-- topic: reviewing-a-change -->

When an agent hands you a change, you should see it in the order it
matters. `jadpo approval --before <ref>` writes a report in that order, as
Markdown and JSON in `build/review/`, and a static web view of the same
report:

What [a first record holds](18-records-and-manifest.md#what-a-first-record-holds)
that a person decides comes before all of it, under "Decisions compared with
nothing": each thing `jadpo check` couldn't compare, in plain words, with where
it shows. A project's first public write, and the first personal data anyone may
read, lead the report this way.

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

The terminal says the decisions in full, with each one's first path, and
counts the rest. Exit code 0 means the report was written, whatever it
says: `jadpo check` is what fails until each decision has its acceptance.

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

The web view adds what text can't: the graph of the change, the
differences between an agent's successive revisions of it, each path opened
to see what surrounds it, and links from every line to its source. It is a file in `build/review/`, which you open
on your machine or CI publishes beside the pull request. It holds no
accounts and records no approvals. Acceptances stay files, reviewed on the
git host like any other change.

It opens on the decisions that need a person, each with its state and the
command that writes its acceptance, then follows the report's order. A
button copies the selected nodes' keys and your request for a coding agent,
and nothing written in the change, since descriptions and code are written
by whoever opened the pull request.

`jadpo approval` writes it as `build/review/approval.html`, beside
`approval.md` and `approval.json`, and names it on the line under `Wrote`.
It is one file that asks for nothing outside itself, so it opens from your
disk or from a pull request's checks with no network. It is drawn from the
report's JSON, which it carries, with the source of every file the report
names as it is now and as it was:

- **A walk through the change.** A route down the side lists each decision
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

`jadpo review <pr>` fetches a pull request into a worktree of its own, runs
the report and opens this page. The base branch's `jadpo` release produces
the report, because a pull request can change which release its project
names, and the page says when it does.

## What the graph and production evidence add
<!-- topic: what-the-graph-and-production-evidence-add -->

Each of these joins the compiler's graph to path IDs. Every request
records the path it took through your app, the route, each action and
query, and each branch taken inside them, as a number the graph can
decode ([Path IDs](16-built-in-services.md#path-ids)). Production data is always
an optional input: a file exported from your monitoring tool, or a service
that holds it. Every command works without it.

### Coverage by path

`jadpo test` reports which paths your tests ran, not which lines. Line
coverage says a branch ran once; path coverage says which combinations of
branches ran.

Each request a test sends through a route takes a path, and the footer
counts the different ones the run's tests took. Here the lobby of
[Path IDs](16-built-in-services.md#path-ids) has route tests welcoming
Ada Lovelace twice, Grace Hopper once and refusing nobody, three ways
through its code:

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

### Replaying a production request

Time, randomness, calls to providers and the database are all declared
effects, so the runtime knows every source of results that can differ from
one run to the next. A deployment can opt in to recording what each effect
returned for a failing request, by setting
`JADPO_RECORD_FAILING_REQUESTS=true` in its environment:

- only failing requests are recorded: a request a route answered with a
  failure its code raised, or with a fault;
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

`jadpo replay` then runs that request on your machine and gets the same
results. It extends `test new --from` from `jadpo dev` to production: it
writes the route test `test new --from` would, from the recording, and
runs it without saving it. Here a library refused Ada's second loan of a
book, which she holds already:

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

The results are the status, the failure's code and the path's key. The
records the request read are made in a throwaway database of the test
run's, each through its entity's builder; its provider calls are answered
by fakes with what they answered; its clock is the recorded one; and its
code draws the recorded random bytes. Personal data is given generated
values, the same value wherever the recording kept the same hash, so the
book's borrower and the email in the request are still the same person.
Nothing reaches production or a provider, and nothing is written in the
project.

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

## Everything as JSON
<!-- topic: everything-as-json -->

Every command on this page takes `--json`
([Tools for agents](14-tooling.md#tools-for-agents)), and each kind of
evidence has one versioned schema: the fault event, the request timeline,
`why` answers, the graph and the review report. The console reads those
same files, so an agent never has to scrape text meant for people.

That evidence is what other tools can rely on: `.jadpo` locations, the
build and commit on every event, these schemas, and the commands `why`,
`trace`, `call` and `test new --from`. The console and the review web
view are built on top of it.

### Values in reports

A report writes a value the way code makes it:
`money.from_minor(1050, Currency.gbp)`, `2.5262metre`, `"2026-10-25"`,
`PostalAddress { ... }`. That applies to a failed assertion, a failure's
fields, a fault and a timeline, and to their `--json`. So a value keeps a
standard type's currency, unit and every decimal place, and your agent can
paste it into a test.

A report is read by people and agents and never read back in as data, so
it isn't one of the boundaries a standard type is encoded across
([How a standard value is sent, stored and shown](19-standard-library.md#how-a-standard-value-is-sent-stored-and-shown)).
Still, no standard type loses its currency, unit or precision in one. A
personal value in a report follows the rules for
[personal data](15-personal-data.md).

## What is built
<!-- topic: debugging-and-review-built -->

| Feature | Status |
|---|---|
| `jadpo calls`, `calls show` and `calls script` | Built. |
| Each step a request's action reached, as a trace line in `jadpo dev` | Built: each step is a line under its request's line in `jadpo dev`, and a delivery whose action reached steps gets a line of its own. |
| `jadpo why <schedule>` | Built: it answers why a schedule didn't run ([Watching schedules](12-jobs-and-events.md#watching-schedules)). |
| `jadpo approval` | Built: the report in `build/review/` in [this page's order](#reviewing-a-change), the before side built from git and its manifest kept in `build/before/<commit>/`, and the personal-data report's difference, a connection at a time, the connections holding OAuth grants among them. A package's service whose image is new or changed is a decision, said with its image and the hosts granted to it, and so is a bot check let through while its provider is down, `PolicyChange.bot_check_loosened`. |
| The request timeline and `jadpo trace` | Built: `jadpo dev` keeps each request's timeline, the last 500 in `build/dev/timelines.jsonl`, and each attempt at a delivery it set off in `build/dev/deliveries.jsonl`; a request that ran more than one query, or a query no index serves, is flagged on its line (`▲ 2 queries · no index`); `jadpo trace <id>` shows the route, the caller, each action, query and write with its time, rows, SQL and parameters, each provider call with what was sent and answered and where the answer came from, each step's state, the failure and where it was raised, the outcome and the events emitted, and each subscriber run with its state, from any start of a request's or trace's id; `--full` and `--json`; `jadpo test --keep-failed` keeps a failed test's trace in `build/test/traces/`, named in its report; a caught mail names the `jadpo trace` command for the request that sent it; an enum's variant among a statement's parameters is shown as its variant; each step shows the states its record kept while it was under way, `recorded` and `sent`, then its last; a write refused for a changed version shows the version it expected and the one found; and each subscriber run lists its own action, queries and writes under its `then` line. |
| The other forms of `jadpo why` | Built: `jadpo why <request id>` (policy concealing or refusing a record, a line under root `policy { actions: }` deciding an action's writes or refusing it as it starts, a role checked against how its holder signed in, a lifecycle hiding a record, a route that needs signing in, a failure the app's own code raised, the reads a cache served and the events emitted), `--query`, `<event id>`, `<delivery id>` and `<Entity> <id> --as <user>`, read from what `jadpo dev` keeps and the local database; and `--log`, a request read from a production log as `jadpo incident` reads one. |
| `jadpo call` | Built: one query or action against the database on this machine, `--input` read as a request's body, `--as <user id>` through the principal a route builds or no caller, policy always applied, a failure answered as a route's envelope, `--rollback` rolling back at the commit, a database elsewhere or with migrations pending refused, and each call kept in the timeline for `jadpo trace` and `jadpo why`, with the subscribers a committed call's events ran listed under it. |
| Mapped `.jadpo` stacks and `jadpo incident` | Built: every fault a request logs names its `.jadpo` frames and its route's, on native and WebAssembly, the runtime's own as `runtime: <component>`, and a panic is `runtime.panicked`, never its message; `jadpo incident`, given a file, `-` or pasted text, finds the events in log text, rebuilds each commit once into `build/incident/<commit>.json`, with the release of Jadpo that made the build, fetched and checked as the launcher fetches a pinned release, checks the build id, shows the line and the lines around it, follows the declaration by its stable identity, or says it changed, was removed or was split, and draws the event's path against the build as `jadpo path` draws it. |
| `jadpo test new --from` and `--from-event` | Built: `jadpo dev` keeps each request a route ran whole in `build/dev/requests.jsonl`, the last 500, readable by its owner alone; `jadpo test new --from <request id>` writes a route test beside the route with its clock, the caller and the records its reads gave as fixtures made through their builders, the fields a read left out filled from the local database, personal fields given generated values, its provider calls' answers as `fakes:`, and its observed status and code asserted; `--from-event <file>` writes the same from a `failure.rejected` or `operation.failed` event, without fixtures. |
| `jadpo dev grants add` | Built: a fake OAuth grant for an owner in the database a running `jadpo dev` serves, sealed with the grants' key, acting only with faked calls ("Fake OAuth grants"). |
| The review web view | Built: `build/review/approval.html`, written by `jadpo approval` beside the report and drawn from its JSON, with the source of every file it names, and the page a source with errors leaves. |
| `jadpo review <pr>`, a page that follows an agent's edits, and what changed between its revisions | Not built yet. |
| The developer console | Not built yet. |
| `jadpo incidents` | Not built yet: listing a deployment's recent failures, read from its platform's logs ([A deployment's recent failures](#a-deployments-recent-failures-jadpo-incidents)). |
| `jadpo traces`, `metrics` and `logs` | Built: what `jadpo dev` keeps of each request's telemetry, filtered by route, action, domain, failure, slowness, request and path, and followed ([Traces, metrics and logs in development](#traces-metrics-and-logs-in-development)). |
| Path coverage in `jadpo test` | Built: the footer counts the paths the run's tests took, `--full` lists each under its route with how it was answered, the tests that took it and its key, and `--json` gives the same; with `--production`, production path counts as an input, the paths production took that no test takes and those it hasn't used for 90 days. |
| Recording failing requests and `jadpo replay` | Built: `JADPO_RECORD_FAILING_REQUESTS=true` logs each failing request as `request.recorded`, its personal data as keyed hashes, from either executor on a native server or on Workers; `jadpo replay` reads it from a log file or standard input and runs it as a route test it never saves, on a throwaway database with fakes, its clock and random bytes, and compares the status, code and path. |
| `jadpo watch`; production counts in review and query cost | Built: `jadpo watch` waits for a route, action, query, subscriber, schedule, provider operation, domain or file to run in `jadpo dev` and shows each run with its values in full ([Watching code run](#watching-code-run-jadpo-watch)); the approval report says the queries a change adds to each route, schedule and subscriber, and with `--production` how much of what production uses the change touches ([Production in review](#production-in-review), [Query cost of a change](#query-cost-of-a-change)). |
