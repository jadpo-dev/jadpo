---
title: Testing
area: 13
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Testing
<!-- topic: testing -->

A Jadpo test runs your real application against a real database. Only
the outside world and the clock are replaced: every call to an outside
service answers from a fake, and the clock stands still until the test
moves it. You don't mock your own actions, and there is no in-memory
stand-in for the database.

This page covers where tests live, the kinds of test, the settings a test
takes, acting as a user, controlling time, configuration and fakes in
tests, shared test data, assertions, running tests, the test database,
and how tests meet caches and events.

Most examples use a todo app's `planning` domain, the folder that holds
one business area of the app. It has `User` and `Todo` entities (kinds of
stored record), a `create_todo` action, a `TodoNotFound` failure, an
`overdue_reminders` schedule and a `ReminderMail` integration with an
outside email service.

## Where tests live
<!-- topic: where-tests-live -->

A test sits beside the file it tests, in a file named
`<name>.test.jadpo`. There is no folder per kind of test. Here the
`planning` domain's tests sit beside its action, route and schedule, and
one scenario that spans several domains sits in the root `tests/`
folder:

```text
domains/planning/
  actions/     create_todo.jadpo        create_todo.test.jadpo
  routes/      todos.jadpo              todos.test.jadpo
  schedules/   overdue_reminders.jadpo  overdue_reminders.test.jadpo
  fixtures/    alice_with_todos.jadpo
tests/         sign_up_to_first_reminder.test.jadpo
```

A test file holds only `test` declarations.

### A test beside its subject

A test beside the file it tests can call anything in its own domain,
private or not. It sees everything its subject declares without importing
it, and brings in anything else it uses on `use` lines, as any file does
([Imports](01-project-layout-and-modules.md#imports)).

### A scenario in `tests/`

A test that spans several domains, called a scenario, goes in the root
`tests/` folder. It sees only what another domain would see: public
declarations and routes. It imports everything it uses. So unit tests stay
close to their code, and scenarios can't depend on a domain's internals.

## Writing a test
<!-- topic: writing-a-test -->

A test is a sentence that names it, then a body of ordinary code. In the
body, `assert` fails the test when its condition is false. Here a test
checks an action that says whether a todo is overdue:

```jadpo check project=writing-a-test file=app.jadpo hidden
application {}
```

`domains/planning/actions/is_overdue.test.jadpo`:

```jadpo check project=writing-a-test file=domains/planning/actions/is_overdue.test.jadpo
use planning/types { DueAt }

test "a todo due yesterday is overdue" {
    var due: DueAt = "2026-01-14T12:00:00Z"
    var now: DueAt = "2026-01-15T12:00:00Z"
    assert is_overdue(due, now)
}
```

The test sits beside the action's file, so it calls `is_overdue` without
importing it. `test` and `assert` are built in. `DueAt` and `Overdue` are
your app's own types, each brought in by a `use` line from its file, and
here is everything the test uses:

`domains/planning/actions/is_overdue.jadpo`:

```jadpo check project=writing-a-test file=domains/planning/actions/is_overdue.jadpo
use planning/types { DueAt, Overdue }

/// Whether a todo due at `due` is overdue at `now`.
action is_overdue(due: DueAt, now: DueAt) -> Overdue {
    return Overdue(due < now)
}
```

`domains/planning/types/due_at.jadpo`:

```jadpo check project=writing-a-test file=domains/planning/types/due_at.jadpo
/// When a todo is due.
type DueAt = Instant {}
```

`domains/planning/types/overdue.jadpo`:

```jadpo check project=writing-a-test file=domains/planning/types/overdue.jadpo
/// Whether a todo is past its due time.
type Overdue = Bool {}
```

`jadpo test` runs it.

### The sentence names the test

A test's sentence is its name, and it is used once in the whole project.
A second test with the same sentence is `semantic.duplicate_declaration`.
Jadpo's records know a test by the file it sits beside and its sentence
([Stable identity](18-records-and-manifest.md#stable-identity)).

### Each test starts from nothing

Each test gets its own empty database, its own clock and its own fakes.
So tests never depend on each other, and they can run in any order.

## Kinds of test
<!-- topic: kinds-of-test -->

Jadpo works out a test's kind from what it calls, so you don't declare it.
The report counts each kind separately, because each proves something
different: an action test doesn't prove that the route decodes input or
checks who is signed in. `jadpo test --kind route` runs one kind.

| Kind | The test calls | It proves |
|---|---|---|
| pure | functions only | the calculation |
| action | actions and queries directly | the behaviour and the data it writes |
| route | a route, through `request` | the whole HTTP boundary: input, sign-in, policy, failures, output |
| schedule | a schedule, through `.run()` | what one run of the schedule does |

A test that calls actions to set up its data and then makes a request is a
route test. A fifth kind, recording tests, has no `test` declaration; it
is described at the end of this topic.

`jadpo test --kind contract` picks no kind of its own: it runs the tests
of any kind that reach a provider operation, with each call their
`fakes:` doesn't script sent to the provider's sandbox
([Tests and fakes](11-integrations.md#tests-and-fakes)).

`jadpo test` also writes route tests of its own for every route, with
nothing for you to write: one sends bad input, including one past each
`min:`, `max:`, `min_length:` and `max_length:` of the input, and checks
the 422 answer; one sends each failure the route declares; one checks the
output has only its declared fields
([Tests generated for each route](#tests-generated-for-each-route)). So
a new field's limits are tested once the route takes it; a test of your
own covers what the route does with the value.

### Action tests

An action test calls actions and queries directly. Calling an action is an
ordinary call, with no `call` word.

Only actions write records
([The operations every entity gets](06-reads-and-writes.md#the-operations-every-entity-gets)).
So a test changes data through the action that does it, which is what an
action test proves, and a fixture or a data builder builds the data it
starts from ([Shared test data: fixtures](#shared-test-data-fixtures)). A test may
read straight from an entity with `get`, as it may call a query, and
either makes it an action test with its own database. A write straight to
an entity is `semantic.not_callable`:

```jadpo check project=e-test-writes file=app.jadpo hidden
application {}
```

```jadpo check project=e-test-writes file=domains/shop/types/count.jadpo hidden
type Count = Int {
    min: 0
}
```

```jadpo check project=e-test-writes file=domains/shop/entities/shelf.jadpo hidden migrate=initial
use shop/types { Count }

entity Shelf {
    id: Uuid
    visits: Count
}
```

```jadpo check project=e-test-writes file=domains/shop/entities/shelf.test.jadpo expect=semantic.not_callable
test "a shelf counts its visits" {
    var shelf: Shelf = attempt Shelf.update("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e") {
        set: {
            visits: 3
        }
    }
    assert shelf.visits == 3
}
```

```text output
error: A test can't call `Shelf.update`
 --> domains/shop/entities/shelf.test.jadpo:2:32
  |
2 |     var shelf: Shelf = attempt Shelf.update("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e") {
  |                                ^^^^^^^^^^^^ writes a record
  reason: Only actions write records (Reads and writes), so a test changes data through the action that does it, which is what it proves; a fixture, a test-only action, or a data builder, `make.Shelf { ... }`, builds the data a test starts from. A test may still read, with `Shelf.get` and queries.
  next: Call the action that writes `Shelf`, or make the record it starts from with `make.Shelf { ... }` (agent)
  rule: semantic.not_callable
  help: https://jadpo.dev/docs/errors/semantic.not_callable

check failed: 1 error, 4 files
```

### Route tests

A route test sends a typed request with `request { }`. The request goes
through the real HTTP layer Jadpo generates for your routes, without a
network:

```jadpo fragment
// domains/planning/routes/todos.test.jadpo
test "a due date in the past is rejected" {
    clock: "2026-01-15T12:00:00Z"

    var alice: Principal.user = alice_with_todos()
    var response: Response = request {
        method: HttpMethod.post
        path: "/todos"
        as: alice
        input: CreateTodo {
            title: "Late"
            due_at: "2026-01-15T11:59:59Z"
        }
    }
    assert response.status == 422
    assert response.code == "due_date_in_past"
}
```

The request names its route by `method:` and by its path as
`jadpo routes` prints it. Each placeholder in the path gets its value in
`params:`, as in `path: "/todos/{todo_id}"` with
`params: { todo_id: todo.id }`. `input:` is the route's `Input`. A
generated magic-link route takes the built-in input the API record names
([Magic links in tests](08-identity.md#magic-links-in-tests)). The
request goes through the runtime's HTTP component exactly as a client's
would, and carries your app's own `Origin`, as a browser's does.

`as:` signs someone in for the request, through the application's real
authentication: a browser session, an API token, an external token from
the test run's local issuer
([External tokens in tests](08-identity.md#external-tokens-in-tests-and-jadpo-dev))
or, for `Principal.service(service)`, a service key
([Signing in, end to end](08-identity.md#signing-in-end-to-end)). Leave
it out and the request is sent with no one signed in. `sign_in:` and
`strength:` say how a user signed in
([Signing in for a route test](#signing-in-for-a-route-test)).
Each item is given once, and each placeholder in `params:`; one given
twice is `semantic.request_item_duplicate`.

`request` gives a `Response`, which has:

- `status`, the HTTP status;
- `code`, the failure's code, or `none` on success;
- `output`, the route's typed output, or `none` unless it succeeded.

The output is read back from the body as it was sent, and the body must
be exactly the JSON the output's type writes for it, each member in its
form: an `Int` a number, a `Decimal` a string
([Numbers in JSON](02-values-and-types.md#numbers-in-json)). A body that
isn't ends the test as `test.fault`, naming the member. So
`json.write(response.output)` is the body a client got, and a test
compares it with the JSON a client expects:

```jadpo fragment
assert json.write(summary.output) == "{\"open\":3,\"done\":1,\"overdue\":1}"
```

A route that streams a model's answer gives `pieces`, the text of each
event in order, in place of `output`. Its `code` is that of the error
event that ended the stream, if one did
([Streaming a model's answer](07-http.md#streaming-a-models-answer)). A
defect behind the response, which is a bug such as an overflow, ends the
test as `test.fault`, with its frames.

A [WebSocket route](07-http.md#websockets) is opened with `socket { }`
rather than sent a request: it takes the same `path:`, `params:` and
`as:`, and gives a `TestSocket`, whose `.send(message)` gives each
message's reply or failure as a `Response`
([Sockets in a route test](07-http.md#sockets-in-a-route-test)).

`request { }` also follows a file's [signed link](16-built-in-services.md#downloading)
as a client does. `link:` takes the `File` a response's output holds, or a
link written as text, to test one that was altered, and `range:` the `Range`
header's value. It gives a `Response` with `status`, `code` and `body`, the
bytes it read (`none` unless it succeeded), in place of `output`:

```jadpo fragment
var sheet_answer: Response = request {
    method: HttpMethod.post
    path: "/sheets"
    input: new_sheet
}
var sheet: File? = match sheet_answer.output {
    some(view) -> view.sheet
    none -> none
}
var first: Response = request {
    method: HttpMethod.get
    link: sheet
    range: "bytes=0-4"
}
assert first.status == 206
assert first.body == encoding.to_utf8("flour")
```

`request { }` also sends a file to a [slot's address](16-built-in-services.md#uploading)
as a client does. `upload:` takes the `UploadSlot` a response gave, or an
address written as text, to test one that was altered; `method:` is
`HttpMethod.put` and `body:` the bytes. `content_type:`, `content_encoding:`
and `file_name:` are what the upload says of itself, each left out when it
says nothing. A slot in parts ([Large uploads go in
parts](16-built-in-services.md#large-uploads-go-in-parts)) takes `part:`, the
part's number, and `dropped: true` ends the connection before its last byte
arrives, so a test can send a part again. It gives a `Response` with `status`
and `code`. A test sends a
slot's `token` in an `Input`'s `FileUpload` field as text, as a client does,
or as text it altered, to test the refusal:

```jadpo fragment
var asked: Response = request {
    method: HttpMethod.post
    path: "/sheets/slot"
}
var sent: Response = request {
    method: HttpMethod.put
    upload: asked.output
    body: encoding.to_utf8("flour,1.20\n")
    content_type: "text/csv"
    file_name: "prices.csv"
}
assert sent.status == 204
```

In this example the route lets anyone call it, so the test signs no one
in. `add_memo` reaches no entity, so the root `policy { }` says who may
call it ([Permissions on actions](09-policy.md#permissions-on-actions)):

```jadpo check project=route-test
type Memo = Text {
    max_length: 200
}

type AddMemo = Input {
    text: Memo
}

type MemoView = Output {
    text: Memo
}

action add_memo(input: AddMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}

routes Memos {
    prefix: /memos

    POST / {
        authentication: RouteAuthentication.none
        input: AddMemo
        output: MemoView
        status: SuccessStatus.created
        run: add_memo(input)
    }
}

policy {
    actions: {
        add_memo: [Access.public]
    }
}

test "a memo comes back as it was sent" {
    var response: Response = request {
        method: HttpMethod.post
        path: "/memos"
        input: AddMemo {
            text: "Call the plumber"
        }
    }
    assert response.status == 201
    assert response.code == none
    assert response.output == MemoView {
        text: "Call the plumber"
    }
}
```

### Idempotency keys

An idempotency key is a value a client sends with a write so that, if the
request is sent again, the write happens once. A route test sends a fresh
`Idempotency-Key` with every request but a `GET`, as a real client would.
So a route on an API with `idempotency: Idempotency.required`, which
refuses a write without a key, is tested through its success like any
other ([Idempotent writes](07-http.md#idempotent-writes)).

To test what a repeat gets back, or how reusing a key for another request
is refused, give the key yourself with `idempotency_key:`. The request
sends that key instead of a fresh one.

This API refuses a write without a key:

```jadpo check project=route-idempotency file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
            idempotency: Idempotency.required
        }
    }
}
```

```jadpo check project=route-idempotency file=domains/notes/types/memo_text.jadpo hidden
type MemoText = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=route-idempotency file=domains/notes/types/memo_view.jadpo hidden
use notes/entities { Memo }

/// A memo as anyone sees it.
type MemoView = Output {
    pick: [Memo.id, Memo.text]
}
```

```jadpo check project=route-idempotency file=domains/notes/entities/memo.jadpo hidden
use notes/types { MemoText }

/// A note anyone may leave.
entity Memo {
    id: Uuid
    text: MemoText

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=route-idempotency file=domains/notes/actions/add_memo.jadpo hidden
use notes/entities { Memo }
use notes/types { MemoText, MemoView }

/// What leaving a memo takes.
type AddMemo = Input {
    text: MemoText
}

/// Leaves a memo.
action add_memo(input: AddMemo) -> MemoView {
    var memo: Memo = Memo.create {
        set: {
            text: input.text
        }
    }
    return MemoView {
        id: memo.id
        text: memo.text
    }
}
```

```jadpo check project=route-idempotency file=domains/notes/queries/all_memos.jadpo hidden
use notes/entities { Memo }
use notes/types { MemoView }

/// Every memo, by text.
query all_memos() -> List<MemoView> {
    from: Memo
    order: [Memo.text asc]
    limit: 50
}
```

```jadpo check project=route-idempotency file=domains/notes/routes/memos.jadpo migrate=initial hidden
use notes/types { MemoView }
use notes/actions { AddMemo, add_memo }
use notes/queries { all_memos }

/// Memos anyone may leave and read.
routes Memos {
    prefix: /memos

    /// Leaves a memo.
    POST / {
        authentication: RouteAuthentication.none
        input: AddMemo
        output: MemoView
        status: SuccessStatus.created
        run: add_memo(input)
    }

    /// Every memo.
    GET / {
        authentication: RouteAuthentication.none
        output: List<MemoView>
        run: all_memos()
    }
}
```

```jadpo check project=route-idempotency file=api/main.jadpo_record hidden
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

api main
    idempotency required

GET /memos
    authentication none
    output List<MemoView>
    status 200

POST /memos
    authentication none
    input AddMemo (body)
    output MemoView
    status 201

GET /openapi.json
    generated openapi
    authentication none
    status 200

input AddMemo
    text: Text { min_length: 1, max_length: 200 }

output MemoView
    id: Uuid
    text: Text { min_length: 1, max_length: 200 }
```

The first test sends no key of its own and is answered as any client
would be. The other two send `memo-1` twice. A repeat gets the first
answer back and leaves no second memo. The same key with another memo is
a 422 with the code `idempotency_key_reused`:

```jadpo check project=route-idempotency file=domains/notes/routes/memos.test.jadpo
use notes/actions { AddMemo }

test "a memo is left through its route, with a fresh key" {
    var response: Response = request {
        method: HttpMethod.post
        path: "/memos"
        input: AddMemo {
            text: "Call the plumber"
        }
    }
    assert response.status == 201
}

test "a memo sent again with its key is left once" {
    var first: Response = request {
        method: HttpMethod.post
        path: "/memos"
        idempotency_key: "memo-1"
        input: AddMemo {
            text: "Call the plumber"
        }
    }
    var resent: Response = request {
        method: HttpMethod.post
        path: "/memos"
        idempotency_key: "memo-1"
        input: AddMemo {
            text: "Call the plumber"
        }
    }
    assert resent.status == 201
    assert resent.output == first.output
    var on_file: Response = request {
        method: HttpMethod.get
        path: "/memos"
    }
    match first.output {
        some(memo) -> {
            assert on_file.output == [memo]
        }
        none -> {
            assert first.output != none
        }
    }
}

test "a key sent again with another memo is refused" {
    var first: Response = request {
        method: HttpMethod.post
        path: "/memos"
        idempotency_key: "memo-1"
        input: AddMemo {
            text: "Call the plumber"
        }
    }
    assert first.status == 201
    var other: Response = request {
        method: HttpMethod.post
        path: "/memos"
        idempotency_key: "memo-1"
        input: AddMemo {
            text: "Fix the tap"
        }
    }
    assert other.status == 422
    assert other.code == "idempotency_key_reused"
}
```

`idempotency_key:` takes text. The runtime checks it as it checks a
client's, so a key that isn't 1 to 255 printable characters is a 400 with
the code `invalid_request`. A `GET` reads no key, so a request to one that
gives `idempotency_key:` is `semantic.request_invalid`.

### Schedule tests

A schedule is work Jadpo runs on a timetable, such as sending reminders
every hour ([Schedules](12-jobs-and-events.md#schedules)). A schedule test
runs one with `.run()`, once, at the test's clock:

```jadpo check project=overdue-reminders file=app.jadpo hidden
application {
    connections: {
        reminder_mail: {
            package: ReminderMail.v1
            domains: [planning]
            environment: config.reminder_mail_environment
        }
    }
}
```

```jadpo check project=overdue-reminders file=config.jadpo hidden
config {
    reminder_mail_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=overdue-reminders file=shared/providers/reminder_mail/v1/package.jadpo hidden
/// An outside email service's reminders.
package ReminderMail.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=overdue-reminders file=shared/providers/reminder_mail/v1/provider.jadpo hidden
/// An outside email service.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.reminder-mail.example"
        sandbox: "https://sandbox.reminder-mail.example"
    }
    error_code: "error.code"
}
```

```jadpo check project=overdue-reminders file=shared/providers/reminder_mail/v1/resources/reminders.jadpo hidden
public resource reminders {
    send_overdue_reminder: {
        method: HttpMethod.post
        path: "/v1/reminders"
        input: ReminderMessage
        output: ReminderReceipt
        changes: true
        idempotent: true
        source: PackageSource.written
        docs: "https://docs.reminder-mail.example/reminders"
    }
}
```

```jadpo check project=overdue-reminders file=shared/providers/reminder_mail/v1/types/reminder_message.jadpo hidden
/// One reminder, addressed to whoever owns the todo.
public type ReminderMessage = Object {
    to: Email
    todo_title: Text {
        max_length: 200
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=overdue-reminders file=shared/providers/reminder_mail/v1/types/reminder_receipt.jadpo hidden
/// The service's receipt for a reminder.
public type ReminderReceipt = Object {
    accepted_at: Instant
}
```

```jadpo check project=overdue-reminders file=domains/planning/types/due_time.jadpo hidden
/// When a todo counts as overdue from.
type DueTime = Instant {}
```

```jadpo check project=overdue-reminders file=domains/planning/actions/remind_overdue.jadpo hidden
use app { reminder_mail }
use planning/types { DueTime }
use planning/queries { overdue_todos }
use shared/providers/reminder_mail

/// Sends the reminder for the todo longest overdue, if one is.
action remind_overdue() -> ReminderMail.ReminderReceipt? {
    match list.first(overdue_todos(DueTime(clock.now))) {
        some(todo) -> {
            return reminder_mail.reminders.send_overdue_reminder(
                ReminderMail.ReminderMessage {
                    to: todo.owner
                    todo_title: todo.title
                }
            )
        }
        none -> {
            return none
        }
    }
}
```

```jadpo check project=overdue-reminders file=domains/planning/queries/overdue_todos.jadpo hidden
use planning/entities { Todo }
use planning/types { DueTime }

/// Todos past `now`.
query overdue_todos(now: DueTime) -> List<Todo> {
    from: Todo
    where: Todo.due_at < now
    order: [Todo.id asc]
    limit: 100
}
```

```jadpo check project=overdue-reminders file=domains/planning/schedules/overdue_reminders.jadpo hidden
use planning/actions { remind_overdue }

/// Reminds owners of overdue todos every hour.
schedule overdue_reminders {
    every: 1h
    run: remind_overdue()
}
```

```jadpo check project=overdue-reminders file=domains/planning/fixtures/one_overdue_todo.jadpo hidden
use planning/entities { Todo }

/// One todo already past its due time.
fixture one_overdue_todo() {
    var todo: Todo = Todo.create {
        set: {
            title: "Buy milk"
            owner: "alice@example.test"
            due_at: "2026-01-15T11:00:00Z"
        }
    }
    assert todo.title == "Buy milk"
}
```

```jadpo check project=overdue-reminders file=domains/planning/entities/todo.jadpo migrate=initial hidden
use planning/types { DueTime }

/// A task with a due date.
entity Todo {
    id: Uuid
    title: Text {
        max_length: 200
    }
    owner: Email
    due_at: DueTime

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

`domains/planning/schedules/overdue_reminders.test.jadpo`:

```jadpo check project=overdue-reminders file=domains/planning/schedules/overdue_reminders.test.jadpo
use app { reminder_mail }
use planning/fixtures { one_overdue_todo }
use shared/providers/reminder_mail

test "an overdue todo gets one reminder" {
    clock: "2026-01-15T12:00:00Z"
    fakes: {
        reminder_mail.reminders.send_overdue_reminder: [
            ReminderMail.ReminderReceipt {
                accepted_at: "2026-01-15T12:00:00Z"
            }
        ]
    }

    one_overdue_todo()
    overdue_reminders.run()
    var sent: List<ReminderMail.ReminderMessage> = reminder_mail.reminders.send_overdue_reminder.requests
    assert list.count(sent) == 1
    assert list.map(sent, message -> message.to) == ["alice@example.test"]
    assert list.map(sent, message -> message.todo_title) == ["Buy milk"]
}
```

The run calls the schedule's action as the tick does. The tick is the
runtime's regular pass that runs each schedule when it is due
([How a schedule runs](12-jobs-and-events.md#how-a-schedule-runs)). So the
action gets no arguments, and runs as the system, with no signed-in
caller, reaching every tenant (each customer organisation whose data the
app keeps apart). It runs through the runtime's action boundary at the
test's clock, which stays fixed through the run.

`.run()` gives `Unit` whatever the action returns, since a tick keeps no
value. It fails with the action's failures, so a bare call of a schedule
that can fail takes `attempt`, and
`assert overdue_reminders.run() fails ReminderFailed` checks a failing
run.

A schedule over records ([At times kept in
records](12-jobs-and-events.md#at-times-kept-in-records-each)) runs its
action once for each record, in the order of their `id`s, whatever their
times, each reaching its record's tenant.

`.run()` takes no arguments (`type.argument_count`). It writes no run
record and takes no lease, as the tick does: a schedule test proves what
one run does, and the compiler's own live tests prove the tick's records.
What the run emits is delivered once it comes back, and a batch it starts
runs to its end, as any step's do
([Events and caches in tests](#events-and-caches-in-tests),
[Batches](#batches)).

A test that runs a schedule is a schedule test, whatever it calls to set
up its data, a `request` included. `--kind schedule` runs only those.

An entity's built-in purge schedule has no name a test can write, so no
test runs it, and so none runs the
[retention](15-personal-data.md#retention) it applies either. Purge and
retention are the compiler's own operations, proven by the compiler's
live tests rather than each application's
([The purge schedule](12-jobs-and-events.md#the-purge-schedule)).

Only a test runs a schedule by hand. In the application the tick runs it
when it is due, and an operator runs it with `jadpo schedules run`. A test
runs a schedule it can see, as it calls an action, and anything else that
runs one is `semantic.not_callable`:

```jadpo check project=e-schedule-run-outside-test file=app.jadpo hidden
application {}
```

```jadpo check project=e-schedule-run-outside-test file=domains/planning/actions/tidy.jadpo hidden
/// Tidies up.
action tidy() -> Unit {}
```

```jadpo check project=e-schedule-run-outside-test file=domains/planning/schedules/tidy_up.jadpo hidden migrate=initial
use planning/actions { tidy }

/// Tidies up every quarter of an hour.
schedule tidy_up {
    every: 15m
    run: tidy()
}
```

```jadpo check project=e-schedule-run-outside-test file=domains/planning/actions/tidy_now.jadpo expect=semantic.not_callable
/// Tidies up at once.
action tidy_now() -> Unit {
    tidy_up.run()
}
```

```text output
error: An action can't run schedule `tidy_up`
 --> domains/planning/actions/tidy_now.jadpo:3:5
  |
3 |     tidy_up.run()
  |     ^^^^^^^^^^^ runs a schedule
  reason: Only a test runs a schedule by hand, with `.run()`, to prove what one run does; in the application the tick runs it when it is due, and an operator runs it now with `jadpo schedules run`.
  next: Call the action `tidy_up` runs, or move this into the schedule's test (agent)
  rule: semantic.not_callable
  help: https://jadpo.dev/docs/errors/semantic.not_callable

check failed: 1 error, 4 files
```

### Recording tests

A recording is a saved answer from an outside service, kept so the app's
code can be checked against what the service really sends
([Recordings](11-integrations.md#recordings)). Each recording of the app's
own integrations,
`shared/providers/<name>/<version>/recordings/<resource>.<operation>.json`,
is a test of kind `recording`. It is named
`<resource>.<operation>'s recording decodes`, and it reads the recording
as its operation's output through the package's decoders. You don't write
a `test` declaration for it.

`jadpo test --kind recording` runs only these, and giving a recording's
file runs it alone. A recording that doesn't decode is
`test.recording_undecodable` or `test.round_trip_failed`.

Each recording of a prompt's answer,
`prompts/recordings/<prompt>/<name>.json`, is a test of the same kind,
named `<prompt>'s <name> recording decodes`. It is read through each type
the prompt is asked for as ([Testing AI calls](21-ai.md#testing-ai-calls)). A recording made
from an older version of its prompt passes, with an alert on the report.

## Test settings
<!-- topic: test-settings -->

A test needs no settings. Without them, its clock is fixed at
2000-01-01T00:00:00Z, never the real time; each configuration field
has its `test:` or `default:` value from `config.jadpo`; each call to a
provider answers with its fake's generated default; and each feature flag
has its `default:`.

To change any of these, write a `name: value` setting at the top of the
test's body, before its first statement. There are five, and all are
optional.

### `clock:`

The instant the test starts at, written out: `"2026-01-15T12:00:00Z"`
([Controlling time](#controlling-time)).

### `config:`

Configuration values that differ from the test values in `config.jadpo`
([Configuration in tests](#configuration-in-tests)).

### `fakes:`

The responses each integration operation gives, in order
([Fakes for integrations](#fakes-for-integrations)).

### `flags:`

The value each feature flag it names has for every caller in the test,
`flags: { new_checkout: true }`, written as the flag's `default:` is: `true`
or `false`, or the enum's variant
([What the compiler checks](16-built-in-services.md#what-the-compiler-checks)).
A flag it doesn't name has its `default:`, never a value an environment
holds.

### `grants:`

The fixtures whose records own a fake OAuth grant on each connection,
`grants: { calendar: [platform_team] }`
([OAuth grants in tests](#oauth-grants-in-tests)).

### Everything in the test itself

Settings are written once per test, so a reader sees everything that
shapes the result in the test itself; one written twice is
`semantic.test_setting_duplicate`. Shared data isn't a setting: it
comes from fixtures ([Shared test data: fixtures](#shared-test-data-fixtures)).

## Acting as a user
<!-- topic: acting-as-a-user -->

An action receives its caller, the person or service signed in, as a
typed parameter ([The principal](08-identity.md#the-principal)). So a test
passes one in:

```jadpo fragment
test "bob cannot complete alice's todo" {
    var alice: Principal.user = alice_with_todos()
    var bob: Principal.user = bob_with_no_todos()
    var todo: Todo = first_todo(alice)
    assert complete_todo(todo.id, bob) fails TodoNotFound
}
```

Here Bob tries to complete one of Alice's todos. Policy reports a record
the caller may not see as the same not-found failure as a record that
doesn't exist ([Concealing records](04-failures.md#concealing-records)),
so the test checks exactly what Bob would see.

### Making a caller

Tests, fixtures and seeds make a user caller with `Principal.user(user)`,
and a service caller with `Principal.service(service)`. Application code
can't, because there a caller only comes from signing in.

### Signing in for a route test

A route test signs in with `as:`, which goes through the application's
real authentication. A service signs in with a key from
`Service.issue_key`. So a disabled user is refused exactly as in
production, and the sign-in checks are tested too. To test signing in
itself, `test_passkeys` signs in with a passkey and `test_providers`
through a sign-in provider, with the test run's local issuer as the
provider ([Providers](08-identity.md#providers)). A route that asks the
signed-in person for a passkey is confirmed with
`test_passkeys.confirm(passkey)`
([Passkeys in tests](08-identity.md#passkeys-in-tests)).

A role can count only for someone who signed in a particular way
([Roles that need a way in](09-policy.md#roles-that-need-a-way-in)), so
a user's request says how they did, beside `as:`:

```jadpo fragment
var stock: Response = request {
    method: HttpMethod.get
    path: "/staff/stock"
    as: Principal.user(ann)
    sign_in: SignInMethod.google
    strength: AuthenticationStrength.multi_factor
}
```

- `sign_in:` is a `SignInMethod`, and `strength:` an
  `AuthenticationStrength`. The session is kept as one started that way
  is, a provider's lasting a day where a role's requirement names it,
  without the round trip to the provider.
- Without them, `as:` is someone who signed in by magic link with one
  factor. So a test of an admin's route fails until it says how the
  admin signed in, as the admin's own request would.
- Either without `as:` naming a user is `semantic.request_invalid`.

A token issued to another application is narrowed to the scopes it
carries ([Scopes](09-policy.md#scopes)), so a request says which, with
`scopes:` beside `as:`:

```jadpo fragment
var scoped_note: Response = request {
    method: HttpMethod.get
    path: "/notebook/{note_id}"
    params: {
        note_id: note.id
    }
    as: Principal.user(ann)
    scopes: [OAuthScope.notes_read]
}
```

- `scopes:` lists scopes `external_token:` declares, each once, as
  `OAuthScope.<name>`; `[]` is a token carrying none. The user signs in
  with a token from the local issuer whose `scope` claim holds exactly
  those, even on an API that takes browser sessions too.
- Without `scopes:`, a request on an API that takes only external tokens
  carries none, so a test says what its token may do.
- `scopes:` without `as:` naming a user, a scope the app doesn't declare,
  and `scopes:` in an app whose `external_token:` declares none are
  `semantic.request_invalid`.

A call with a caller, outside a request, runs as someone signed in by
magic link with one factor too, so a role that needs a way in is tested
through a route.

A caller signs in once in a test, as a browser keeps its cookie. The first request `as:` a person signs them in, and each
later request by the same caller with the same `sign_in:` and
`strength:` sends that session again. So the session behaves as a real
one does across the test:

- After `clock.advance(24h)`, a session through a provider that a
  role's requirement names has ended, and the next request is 401
  `invalid_credentials`. A magic-link session ends after its 30 days.
- A role taken away, or a person made inactive, is refused on the next
  request, as the session's next read finds it.
- A different caller, or the same caller with a different `sign_in:`
  or `strength:`, starts a session of its own, as a second browser
  would.

A service keeps its key the same way. A user on an API that takes only
external tokens gets a fresh token from the local issuer for each
request, as a client refreshes its provider's token, since no session
keeps it. A request keeps the credential it signed in with, not a
signed part a response renews, so each request reads the caller's
record.

```jadpo fragment
test "a Google session ends after a day" {
    var ann: Patron = staff_at("ann@lending.example", StaffRole.front_desk)
    var signed_in: Response = request {
        method: HttpMethod.get
        path: "/staff/stock"
        as: Principal.user(ann)
        sign_in: SignInMethod.google
    }
    assert signed_in.status == 200
    clock.advance(24h)
    var a_day_later: Response = request {
        method: HttpMethod.get
        path: "/staff/stock"
        as: Principal.user(ann)
        sign_in: SignInMethod.google
    }
    assert a_day_later.status == 401
}
```

### Calls with no caller

A call a test, fixture or seed makes runs as the caller it passes, as
`complete_todo` runs as Bob here. A call that passes none, such as one
setting up data, runs without policy. So a call with no caller proves
behaviour and data, and a route test or a call with a caller proves
[policy](09-policy.md).

## Controlling time
<!-- topic: controlling-time -->

A test never waits for real time. Its clock starts at `clock:` and moves
only when the test moves it, with `clock.advance`:

```jadpo fragment
// domains/planning/queries/overdue_todos.test.jadpo
test "a todo due in an hour becomes overdue" {
    clock: "2026-01-15T12:00:00Z"

    var alice: Principal.user = alice_with_todos()
    attempt create_todo(CreateTodo {
        title: "Pay rent"
        due_at: "2026-01-15T13:00:00Z"
    }, alice)
    assert list.count(overdue_todos(alice)) == 0
    clock.advance(1h)
    assert list.count(overdue_todos(alice)) == 1
}
```

`clock.advance(1h)` moves the clock on by a duration. It belongs to
`clock`, like `clock.now`
([The current time: `clock.now`](10-configuration-and-time.md#the-current-time-clocknow)).
An action reads one time for its whole run, so advancing changes what the
next call sees, not a call already running.

Everything that reads the time follows it, a sign-in's send limits
(`resend_after:` and `codes_per_hour:`, [Magic links in
tests](08-identity.md#magic-links-in-tests)) among it, so a test that
signs in twice moves the clock past the wait and never waits in real time.

The clock only moves forward: a negative duration is the fault
`clock_backward` ([Faults](04-failures.md#faults)). `clock.advance` is an error
anywhere but a test, in a fixture or a seed too
(`type.test_clock_context`).

### Schedules don't run by themselves

Advancing the clock doesn't run schedules, so adding a schedule never
changes an unrelated test. A schedule test runs one with `.run()`
([Schedule tests](#schedule-tests)).

### Randomness

The standard library's `random` namespace
([Standard library](19-standard-library.md)) is fixed in tests, as the
clock is. It is seeded per test, from the test alone, never from the run's
order seed. So a rerun gives the same tokens, codes and shuffles, and a
test may name the exact code it expects. New identities share the seed.

## Configuration in tests
<!-- topic: configuration-in-tests -->

A test never reads your machine's environment. Each configuration field
gets its value in a test from `config.jadpo`: its `test:` value, or else
its `default:` ([Defaults and test values](10-configuration-and-time.md#defaults-and-test-values)).
So a test gives the same answer everywhere. A test changes a field for
itself, and the code it calls, with its `config:` setting:

```jadpo check project=test-config
type FromAddress = Email {}

config {
    mail_api_key: Text {
        secret: true
    }
    mail_sender: FromAddress {
        test: "reminders@example.test"
    }
}

function address() -> FromAddress {
    return config.mail_sender
}

test "reminders come from the test sender" {
    assert address() == "reminders@example.test"
}

test "a test can change the sender" {
    config: {
        mail_sender: "planning@example.test"
    }
    assert address() == "planning@example.test"
}
```

### Secrets

Secrets never appear in test source. Each test run gets a generated
throwaway value for each one. That is enough, because a secret can only
reach places the compiler owns, such as signing and integration
credentials, and integrations are faked in tests. A secret in a test's
`config:` is `configuration.secret_default`.

### What the compiler checks

A field that tested code reads with no `test:`, `default:` or `config:`
value is a compile error, `configuration.test_value_missing`. The compiler
follows the functions, actions and fixtures a test calls to find these
reads. A name in a test's `config:` that is no field is
`configuration.field_unknown`. A value in `config:` is checked as a
`default:` is.

## Fakes for integrations
<!-- topic: fakes-for-integrations -->

A test never reaches a real provider, the outside service an integration
talks to. Each provider is described to your app by a package
([External services](11-integrations.md)). Every provider call a test reaches
answers through its package's fake, with the operation's generated
default, unless the test's `fakes:` scripts it.

### Scripting answers: `fakes:`

A script lists the responses an operation gives, in order. Each is a value
of the operation's output type, or one of the provider conditions the
integration maps, such as `unavailable`
([Calling](11-integrations.md#calling)). The response still goes through
the integration's real code: input checks, retries, time limits and
failure mapping. So a test proves how your code handles each outcome.

```jadpo fragment
test "a reminder the service couldn't take is retried" {
    fakes: {
        reminder_mail.reminders.send_overdue_reminder: [unavailable, ReminderMail.ReminderReceipt { accepted_at: "2026-01-15T12:00:00Z" }]
    }
    ...
    var sent: List<ReminderMail.ReminderMessage> = reminder_mail.reminders.send_overdue_reminder.requests
    assert list.count(sent) == 2
}
```

Here the first send did nothing and the retry is accepted, so the code
sent two requests.

### What the code sent: `.requests`

`<connection>.<resource>.<operation>.requests` lists what the code sent
that operation, in the order it sent it. It is typed as the operation's
input, `List<AcmeCouriers.CreateBooking>` here, so a test reads a sent
field as it reads any other value:

```jadpo fragment
var sent: List<AcmeCouriers.CreateBooking> = couriers.bookings.create.requests
assert list.count(sent) == 1
assert list.map(sent, booking -> booking.postcode) == ["N1 9GU"]
```

- **Each request is what the package encoded before it went out**, so an
  input that doesn't encode, which never leaves, isn't listed. Each
  connection keeps its own list, for the operation as the code called it
  through that connection.
- **Each send is one request.** A send a provider answered `unavailable`,
  which did nothing, is sent again and listed again. The same request sent
  again under a key the provider keeps, as a crash's rerun or a retry after
  `lost` sends it, is the one request and is listed once, so a crash
  doesn't change what the test reads.
- **A secret reads as redacted, never as its value.** A field of the input
  typed as a secret value, such as `ApiKey`, shows as `<redacted ApiKey>`
  and equals nothing the code holds. The connection's credential isn't part
  of a request a test can read. A prompt's fields, kept by the `ai` fake,
  are read from `ai.<prompt>.requests` ([Testing AI calls](21-ai.md#testing-ai-calls)).
- **A test reads it, and nothing else does.** Anywhere else it is
  `semantic.not_callable`; an operation its connection doesn't have is
  `semantic.unknown_name`.

An operation with no `input:` lists one `Unit` for each send, which
`list.count` counts.

### What can't be faked

A fake can't run code of its own, and nothing else in the application can
be faked. A package's action runs its real code in a test, and `fakes:`
scripts the operations it calls, its own package's included.

### The number of answers

If the code calls an operation more times than the fake has responses, or
fewer, the test fails and says so (`test.fake_exhausted` or
`test.fake_unused`). A wrong count is a mistake in the test or the code,
not a provider outcome.

### An example

Here a courier's booking is faked three ways: with a scripted
`AcmeCouriers.Booking`, with the operation's `slot_taken`, which the
action maps to its own failure, and unscripted, with the generated
default:

```jadpo check project=fakes-in-tests file=app.jadpo hidden
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            environment: config.couriers_environment
        }
    }
}
```

```jadpo check project=fakes-in-tests file=config.jadpo hidden
config {
    couriers_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' booking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    error_code: "error.code"
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/resources/bookings.jadpo hidden
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/bookings"
    }
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/types/postcode.jadpo hidden
/// Where a collection is.
public type Postcode = Text {
    max_length: 8
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/types/booking_id.jadpo hidden
/// The courier's reference for a booking.
public type BookingId = Text {
    max_length: 40
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/types/create_booking.jadpo hidden
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Postcode {
        personal: PersonalData.contact
    }
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/types/booking.jadpo hidden
/// A booked collection.
public type Booking = Object {
    id: BookingId
}
```

```jadpo check project=fakes-in-tests file=shared/providers/acme_couriers/v1/failures/slot_taken.jadpo hidden
/// The slot went before the booking arrived.
public type SlotTaken = Failure {
    kind: FailureKind.conflict
    message: "That slot is taken."
}
```

```jadpo check project=fakes-in-tests file=domains/shipping/failures/slot_gone.jadpo hidden
/// The slot the customer chose has gone.
type SlotGone = Failure {
    kind: FailureKind.conflict
    message: "That slot has gone; choose another."
}
```

```jadpo check project=fakes-in-tests file=domains/shipping/actions/book.jadpo hidden
use app { couriers }
use shipping/failures { SlotGone }
use shared/providers/acme_couriers

/// Books a collection with the courier.
action book(postcode: AcmeCouriers.Postcode) fails SlotGone -> AcmeCouriers.Booking {
    return attempt couriers.bookings.create(
        AcmeCouriers.CreateBooking {
            postcode: postcode
        }
    ) {
        slot_taken: SlotGone
    }
}
```

```jadpo check project=fakes-in-tests file=domains/shipping/actions/book.test.jadpo
use app { couriers }
use shipping/failures { SlotGone }
use shared/providers/acme_couriers

test "the courier's reference is kept" {
    fakes: {
        couriers.bookings.create: [
            AcmeCouriers.Booking {
                id: "b-17"
            }
        ]
    }
    var booking: AcmeCouriers.Booking = attempt book("N1 9GU")
    assert booking.id == "b-17"
    assert list.map(couriers.bookings.create.requests, sent -> sent.postcode) == ["N1 9GU"]
}

test "a taken slot is the app's own failure" {
    fakes: {
        couriers.bookings.create: [slot_taken]
    }
    assert book("N1 9GU") fails SlotGone
}

test "an unscripted call answers with the generated default" {
    var booking: AcmeCouriers.Booking = attempt book("N1 9GU")
    assert booking.id == "example"
}
```

### Values a fake answers with

A test scripts a value of the operation's output type, as Jadpo code
sees it. A list operation's answer is a page,
`Page { items: [...], next: "page-2" }`, which a test builds only to
script one; elsewhere a page comes from a query or a provider. The fake then encodes it as the provider would send it, with the
package's `wire_name:` spellings and `output_at:` envelope, and reads it
back through the operation's real decoding, as a real answer is. So a
scripted answer exercises the package's encoders and decoders too.

So is a generated default. It is a value of the output type that keeps
the type's rules:

- text of its least length, `example` where that fits;
- a number at its least;
- an enum's first plain variant;
- empty lists and maps;
- `none` for what is optional;
- the test's clock for an instant;
- a fresh UUID.

A type whose rules no such value keeps, such as one with a pattern,
faults where the answer is read, naming the field and the rule. The test
then scripts that operation instead.

### Provider calls and capabilities in tests

Every provider call in a test is faked, as in `jadpo dev`. Nothing can be
let through to a provider's sandbox from a test.

#### Provider operations

A provider operation answers with its package fake's valid defaults
unless the test scripts it:
`fakes: { stripe.payment_intents.create: [card_declined, ...] }`. A
fake's `lost` answers as a call that may have acted, and its `in_use` as
`unavailable`. Each keeps keys as the next section says.

A scripted answer is a value of the clean output type or one of the
operation's provider failures. The test never writes the wire shape: the
fake encodes the value and decodes it, as "Values a fake answers with"
says. `jadpo calls script` sets the same answers by hand in
`jadpo dev` ([Debugging](17-debugging-and-review.md)).

#### Several changing calls

An action can make more than one outside call that changes something,
such as creating a customer and then charging them. Jadpo keeps a record
of its steps, and each call carries an idempotency key, so a rerun after a
crash picks up where it stopped
([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).

In a test, fakes honour those keys. A repeated step under the same key
gets the stored answer. A script can also answer `lost`, meaning the
request went and no answer came back, or `in_use`, meaning another runner
holds the key.

`jadpo test` reruns every test that reaches such an action, once with a
crash at each step boundary: before the send, after the send, and after
the answer is recorded. This is on by default, and the test must pass
every time. The report names the boundary of any run that fails.

A keyed call's answer is kept under its key:

- The same key and request get the first answer again, without using up a
  scripted one.
- A different request under the same key gets the package's `reused:`
  answer.
- A failure is kept as the provider keeps it, unless its kind is
  `unavailable` or `rate_limited`.
- `lost` acted, so what it did, the generated default, answers the next
  call under its key.
- `in_use`, `unavailable` and `misconfigured` did nothing, and keep
  nothing.

A test that passes, and reached steps under a record, runs again once for
each boundary of each step it reached. Each run uses its own copy of the
database and a fresh fake. The crash stops the run with nothing it wrote
kept. The delivery is given back and runs again at once from its record,
and the crash doesn't count as an attempt. A route's request is sent
again under its key.

A delivery stops as `diverged` when a rerun doesn't match the steps its
record holds. One that stops as `diverged` between a test's steps ends the
test as [`test.subscriber_failed`](../errors/test.subscriber_failed.md). A
crash's failure begins with a `crash` line, also in `--json`:

```text
FAIL  a chosen plan starts one subscription
 --> domains/billing/actions/choose.test.jadpo:3

  crash: before step 1 of `subscribe`, `pay.customers.create`, went out; then it ran again
  delivery: `PlanChosen` to subscriber `start_subscription` stopped as diverged on attempt 1 of 10
```

If a crash leaves the fake's effects different from the run without one,
for example a call that acted under a new key, that is a fault in Jadpo,
`test.fault`.

A crash sends its step again. The `ai` fake, or a call with no key,
answers that with the next scripted answer, as a model or provider asked
again would answer afresh. So `test.fake_exhausted` and `test.fake_unused`
are judged on the run without a crash only.

A request or delivery that a crash sends again keeps none of the `ai`
answers the crashed run was given, as a restarted runner keeps none. So a
model asked before the steps is asked again, and a different answer
diverges there, as it would in production. Why it works this way is in
the [Jobs and events design notes](notes/12-jobs-and-events.md).

#### One fake per capability

A capability is a service Jadpo provides itself, such as email, which a
package can fill ([Email](16-built-in-services.md#email)). `email.sent`
lists the mail the code sent. There is no `sms.sent`, since SMS is a
package whose calls are faked like any other. A package that fills a
capability isn't faked separately: the capability's fake stands in for
every connection that fills it.

#### Documents

`documents.pdf` returns a placeholder PDF, and `documents.html` the real
rendered HTML, which a test can assert on
([Documents](16-built-in-services.md#documents)). The placeholder is one
page, the same bytes every time, so a test can keep it with `put` as a
PDF and read the record that holds it. The connection `documents:` names
is asked nothing for a render, though the document's HTML is still
rendered and the render is still an outside call, so a template's
fault, or a render inside an open transaction, fails the test as it
would fail in production. The package's own operations, called from
code, are faked as any package's.

#### Bot checks

Bot checks pass through a local driver, whether or not a request
carries a token. A test scripts a failure with
`fakes: { bot_check: [bot_check_failed] }`, and the request is refused
with `403 bot_check_failed` before the action runs
([Bot protection](16-built-in-services.md#bot-protection)).

Each answer is taken by the next request the test checks: `passed`,
`bot_check_failed`, or `unavailable`, a provider that can't be reached,
which refuses the request `503 unavailable` unless the application lets
it through. Once a test scripts the check, it scripts every check its
requests make, as it scripts an operation's calls
([The number of answers](#the-number-of-answers)):

```jadpo fragment
test "a request whose token fails is refused before it runs" {
    fakes: {
        bot_check: [bot_check_failed, passed]
    }
    var refused: Response = request {
        method: HttpMethod.post
        path: "/demo-requests"
        input: DemoForm {
            company: "Acme"
        }
    }
    assert refused.code == "bot_check_failed"
    var taken: Response = request {
        method: HttpMethod.post
        path: "/demo-requests"
        input: DemoForm {
            company: "Acme"
        }
    }
    assert taken.status == 201
}
```

#### Search

Search uses PostgreSQL's full-text search, whatever engine production
names ([Search](16-built-in-services.md#search)). An entity whose words
an engine keeps is searched through the `search` capability's fake: it
answers with PostgreSQL's ranked ids of the same records under the
query's equality filters, and those records are read back through the
query and its policy as an engine's are, a page at a time
([An engine instead of PostgreSQL](16-built-in-services.md#an-engine-instead-of-postgresql)).
Nothing is sent to keep the engine up to date. The package's own
operations, called from code, are faked as any package's.

#### Files

In a test, an in-memory store takes the place of every `files`
connection ([Files](16-built-in-services.md#files)), so nothing touches a
disk or a bucket.

- **A real file.** A file a test needs sits in its domain's
  `fixtures/files/` folder, such as
  `domains/crm/fixtures/files/customers.csv`.
  `fixture_file("customers.csv", store: imports)` keeps it in the test's
  store for `imports` and gives the stored `File`, named as the file is.
  Its `FileType` is what its name ends in: `.csv`, `.tsv`, `.json`,
  `.jsonl`, `.pdf`, `.png`, `.jpeg` or `.jpg`, or `.webp`. Only a test calls
  it, and only for a file its own domain's folder holds
  ([`semantic.fixture_file_invalid`](../errors/semantic.fixture_file_invalid.md)).
- **A store that fails.** `fakes: { imports: unavailable }` makes every
  read and write of `imports` answer `unavailable`, as a store that can't
  be reached does. `fakes: { imports: storage_full }` makes every write
  answer `storage_full`, as a store with no room does, and reads go on.
  Either holds for the rest of the test, and `fixture_file` still keeps
  its file, since the file is the test's own and not the code's.

A shop adds customers from a sheet it is sent. `app.jadpo` names the
store the sheets are kept in:

```jadpo check project=fixture-files file=app.jadpo
application {
    connections: {
        imports: {
            driver: Driver.disk
            path: "/var/lib/shop/imports"
        }
    }
}
```

```jadpo check project=fixture-files file=domains/crm/types/customer_name.jadpo hidden
/// A customer's name, as a sheet gives it.
type CustomerName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=fixture-files file=domains/crm/types/customer_row.jadpo hidden
use crm/types { CustomerName }

/// One row of a sheet of customers.
type CustomerRow = Input {
    name: CustomerName {
        column: "Name"
    }
}
```

```jadpo check project=fixture-files file=domains/crm/types/sheet_text.jadpo hidden
/// A sheet of customers, typed in rather than sent as a file.
type SheetText = Text {
    min_length: 1
    max_length: 10000
}
```

```jadpo check project=fixture-files file=domains/crm/failures/sheet_not_kept.jadpo hidden
/// The store had no room for a sheet of customers.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

```jadpo check project=fixture-files file=domains/crm/entities/customer.jadpo hidden
use crm/types { CustomerName }

/// A customer.
entity Customer {
    id: Uuid
    name: CustomerName

    policy: {
        create: [Access.system]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=fixture-files file=domains/crm/entities/customer_sheet.jadpo hidden
/// A sheet of customers to add, and how reading it went.
entity CustomerSheet {
    id: Uuid
    sheet: File {
        store: imports
        max_size: 1mb
        types: [FileType.csv]
    }
    sheet_run: BatchRun?
    customers_added: Int?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.public, Access.system]
    }
}
```

```jadpo check project=fixture-files file=domains/crm/actions/add_customer.jadpo hidden
use crm/entities { Customer }
use crm/types { CustomerRow }

/// Adds the customer one row of a sheet names.
action add_customer(sheet_row: CustomerRow) -> Customer {
    return Customer.create {
        set: {
            name: sheet_row.name
        }
    }
}
```

```jadpo check project=fixture-files file=domains/crm/actions/sheet_read.jadpo hidden
use crm/entities { CustomerSheet, CustomerSheetNotFound }

/// Keeps how many customers a sheet added.
action sheet_read(
    summary: ImportSummary,
    sheet_id: CustomerSheet.id
) fails CustomerSheetNotFound -> Unit {
    attempt CustomerSheet.update(sheet_id) {
        set: {
            customers_added: summary.items - summary.items_with_problems
        }
    }
}
```

```jadpo check project=fixture-files file=domains/crm/queries/customers_by_name.jadpo hidden
use crm/entities { Customer }

/// The first customers, by name.
query customers_by_name() -> List<Customer> {
    from: Customer
    order: [Customer.name asc]
    limit: 50
}
```

`domains/crm/actions/add_customers.jadpo` keeps a sheet and reads it a
row at a time ([Batches over files](12-jobs-and-events.md#batches-over-files)):

```jadpo check project=fixture-files file=domains/crm/actions/add_customers.jadpo
use crm/entities { CustomerSheet }
use crm/types { CustomerRow }
use crm/actions { add_customer, sheet_read }

/// Keeps a sheet of customers and starts adding each one it lists.
action add_customers(sheet: File) -> CustomerSheet {
    var sheet_kept: CustomerSheet = CustomerSheet.create {
        set: {
            sheet: sheet
            sheet_run: none
            customers_added: none
        }
    }
    var sheet_run: BatchRun = csv.read(
        sheet_kept.sheet,
        as: CustomerRow,
        each: sheet_row -> add_customer(sheet_row),
        finished: summary -> sheet_read(summary, sheet_kept.id),
        key: sheet_kept.id
    )
    return CustomerSheet.update(sheet_kept) {
        set: {
            sheet_run: sheet_run
        }
    }
}
```

`domains/crm/actions/keep_typed_sheet.jadpo` keeps a sheet someone typed
in, with `put`:

```jadpo check project=fixture-files file=domains/crm/actions/keep_typed_sheet.jadpo migrate=initial
use app { imports }
use crm/entities { CustomerSheet }
use crm/types { SheetText }
use crm/failures { SheetNotKept }

/// Keeps a sheet of customers typed in rather than sent as a file.
action keep_typed_sheet(typed_in: SheetText) fails SheetNotKept -> CustomerSheet {
    var sheet: File = attempt imports.put(encoding.to_utf8(typed_in), FileType.csv) {
        storage_full: SheetNotKept
    }
    return CustomerSheet.create {
        set: {
            sheet: sheet
            sheet_run: none
            customers_added: none
        }
    }
}
```

The sheet a supplier sent is kept beside the tests, in
`domains/crm/fixtures/files/customers.csv`:

```jadpo check project=fixture-files file=domains/crm/fixtures/files/customers.csv
Name
Ada Lovelace
Grace Hopper
```

`domains/crm/actions/add_customers.test.jadpo` reads it, then reads it
from a store that can't be reached. A batch whose file can't be read
waits for the store, as it would for the tick, so no one is added yet
([Batches](#batches)):

```jadpo check project=fixture-files file=domains/crm/actions/add_customers.test.jadpo
use app { imports }
use crm/entities { CustomerSheet }
use crm/queries { customers_by_name }

test "each customer a sheet lists is added" {
    var sheet: CustomerSheet = add_customers(fixture_file("customers.csv", store: imports))
    var read_back: CustomerSheet = attempt CustomerSheet.get(sheet.id)
    assert read_back.customers_added == 2
    assert list.map(customers_by_name(), customer -> customer.name) == [
        "Ada Lovelace",
        "Grace Hopper"
    ]
}

test "a sheet the store can't read adds no one yet" {
    fakes: {
        imports: unavailable
    }
    var sheet: CustomerSheet = add_customers(fixture_file("customers.csv", store: imports))
    var read_back: CustomerSheet = attempt CustomerSheet.get(sheet.id)
    assert read_back.customers_added == none
    assert customers_by_name() == []
}
```

`domains/crm/actions/keep_typed_sheet.test.jadpo` writes to a store with
no room, and sees the action's own failure:

```jadpo check project=fixture-files file=domains/crm/actions/keep_typed_sheet.test.jadpo
use app { imports }
use crm/failures { SheetNotKept }

test "a sheet the store has no room for isn't kept" {
    fakes: {
        imports: storage_full
    }
    assert keep_typed_sheet("Name\nAda Lovelace\n") fails SheetNotKept
}
```

#### Batches

A batch run works through many items, such as the rows of a file, a few
at a time ([Batches](12-jobs-and-events.md#batches)).
In a test, batches run to the end within the test, after the action that
started them commits, like events: one a step starts, a schedule's
`.run()` included, or a delivery or an item starts in turn. `jadpo test`
runs them in batches of two items and simulates a restart between every
batch, so every import or export test also tests resuming. A test asserts
on what the app recorded and on the summary `finished:` received, and
reads `batches.status` through an action of its app, since only an action
reads a run ([`type.batch_context`](../errors/type.batch_context.md)). A
batch whose run would reach nothing because it names no tenant is refused
before any test runs
([`policy.batch_tenant_missing`](../errors/policy.batch_tenant_missing.md)).
A run whose batch couldn't commit, such as one whose item's call a fake
answers `unavailable`, gives its lease back and waits, as it would for
the tick, and the test's next `clock.advance`, of any length, carries it
on.

#### Not built yet

These parts of fakes aren't built yet:

- The capabilities' fakes, apart from `email.sent`, the store of files'
  ([Files](#files)), `search`'s ([Search](#search)), `documents`'
  ([Documents](#documents)) and the `ai` capability's: its fake,
  `fakes: { ai.<prompt>: }`, `ai.<prompt>.requests`, `recorded("<name>")`,
  the fake's embeddings and `fakes: { ai.embed: }`
  ([Testing AI calls](21-ai.md#testing-ai-calls)).

What is built is every call a test reaches answering through its
package's fake, a test's `fakes:` scripting an operation's answers in
order, each a value of its output type, one of its failures by its code,
or a condition, a store of files told to fail and its fixture files, and
batch runs going to their end within the test, two items a batch with a
restart between batches. Why fakes work this way is in the
[External services design notes](notes/11-integrations.md).

## OAuth grants in tests
<!-- topic: oauth-grants-in-tests -->

An OAuth grant lets the app call another service on a user's or a
team's behalf ([OAuth grants](11-integrations.md#oauth-grants)).
A test declares its grants at the top, beside `fakes:`, as
`grants: { calendar: [platform_team] }`: the connection's name, and the
fixtures whose records own a grant. Each time the test calls one of those
fixtures, the record it gives, or the record a caller or an `id` it gives
names, gets a fake grant, as `jadpo dev grants add` makes one in
development. A call on behalf of an owner with no grant fails
`grant_missing`, and a script can answer `grant_revoked`, which ends the
grant and publishes `GrantRevoked` as a provider's refusal does.

Here the platform team's stand-up is booked through its grant, the team
asked to connect again once its grant is revoked, and a team that never
connected is told to:

```jadpo check project=grant-tests file=domains/teams/schedules/standups.test.jadpo
use app { calendar }
use teams/entities { ReconnectRequest }
use teams/failures { CalendarNotConnected }
use teams/queries { reconnect_requests }
use teams/fixtures { platform_team }
use shared/providers/google_calendar

test "each morning the platform team's stand-up is booked through its grant" {
    grants: {
        calendar: [platform_team]
    }
    platform_team()
    attempt standups.run()
    var sent: List<GoogleCalendar.NewEvent> = calendar.events.insert.requests
    assert list.map(sent, event -> event.summary) == ["Stand-up"]
}

test "a grant the provider no longer honours is ended and the team asked again" {
    grants: {
        calendar: [platform_team]
    }
    fakes: {
        calendar.events.insert: [grant_revoked]
    }
    platform_team()
    assert standups.run() fails CalendarNotConnected
    var asked: List<ReconnectRequest> = reconnect_requests()
    assert list.map(asked, request -> request.reconnect_to) == ["calendar"]
}
```

```jadpo check project=grant-tests file=domains/teams/actions/add_standup.test.jadpo
use app { calendar }
use teams/entities { Team }
use teams/failures { CalendarNotConnected }
use teams/fixtures { platform_team }

test "a connected team's stand-up goes into its calendar" {
    grants: {
        calendar: [platform_team]
    }
    var team: Team = platform_team()
    attempt add_standup(team.id)
    assert list.count(calendar.events.insert.requests) == 1
}

test "a team that hasn't connected is told to" {
    var team: Team = platform_team()
    assert add_standup(team.id) fails CalendarNotConnected
}
```

```jadpo check project=grant-tests file=domains/teams/fixtures/platform_team.jadpo hidden
use teams/entities { Team }

/// The platform team.
fixture platform_team() -> Team {
    return make.Team {
        name: "Platform"
    }
}
```

```jadpo check project=grant-tests file=domains/teams/subscribers/reconnections.jadpo hidden
use teams/actions { ask_to_reconnect }

/// Asks each team whose calendar grant was revoked to connect again.
subscriber reconnections {
    on: GrantRevoked
    run: ask_to_reconnect(event)
}
```

```jadpo check project=grant-tests file=domains/teams/actions/ask_to_reconnect.jadpo hidden
use teams/entities { ReconnectRequest }

/// Asks the team whose grant was revoked to connect again.
action ask_to_reconnect(event: GrantRevoked) -> ReconnectRequest {
    return ReconnectRequest.create {
        set: {
            team_id: event.owner_id
            reconnect_to: event.connection
        }
    }
}
```

```jadpo check project=grant-tests file=domains/teams/entities/reconnect_request.jadpo hidden
entity ReconnectRequest {
    id: Uuid
    team_id: Uuid
    reconnect_to: Text

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=grant-tests file=domains/teams/queries/reconnect_requests.jadpo hidden
use teams/entities { ReconnectRequest }

/// The requests asking teams to connect again.
query reconnect_requests() -> List<ReconnectRequest> {
    from: ReconnectRequest
    order: [ReconnectRequest.id asc]
    limit: 10
}
```

```jadpo check project=grant-tests file=domains/teams/schedules/standups.jadpo hidden
use teams/actions { book_platform_standup }

/// Books the platform team's stand-up each morning.
schedule standups {
    every: 1d
    run: book_platform_standup()
}
```

```jadpo check project=grant-tests file=domains/teams/actions/add_standup.jadpo hidden
use app { calendar }
use teams/entities { Team }
use teams/failures { CalendarNotConnected }
use shared/providers/google_calendar

/// Adds tomorrow's stand-up to the team's calendar, through its grant.
action add_standup(team_id: Team.id) fails CalendarNotConnected -> GoogleCalendar.AddedEvent {
    var event: GoogleCalendar.NewEvent = GoogleCalendar.NewEvent {
        summary: "Stand-up"
    }
    return attempt calendar.events.insert(event, on_behalf_of: team_id) {
        grant_missing: CalendarNotConnected
        grant_revoked: CalendarNotConnected
    }
}
```

```jadpo check project=grant-tests file=app.jadpo hidden
use teams/entities { Member, Team }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [teams]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: Team
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```jadpo check project=grant-tests file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-standups.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://standups.example"
    }
}
```

```jadpo check project=grant-tests file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "standups_session"
        origin: config.site
    }
}
```

```jadpo check project=grant-tests file=domains/teams/entities/member.jadpo hidden
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=grant-tests file=domains/teams/types/team_name.jadpo hidden
/// What a team is called.
type TeamName = Text {
    max_length: 80
}
```

```jadpo check project=grant-tests file=domains/teams/entities/team.jadpo hidden
use teams/types { TeamName }

entity Team {
    id: Uuid
    name: TeamName {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=grant-tests file=domains/teams/failures/calendar_not_connected.jadpo hidden
/// The team hasn't connected its calendar, or has to connect it again.
type CalendarNotConnected = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=grant-tests file=domains/teams/failures/team_not_found.jadpo hidden
/// No team has that name.
type TeamNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=grant-tests file=domains/teams/queries/team_named.jadpo hidden
use teams/entities { Team }
use teams/types { TeamName }
use teams/failures { TeamNotFound }

/// The team with this name.
query team_named(name: TeamName) fails TeamNotFound -> Team {
    from: Team
    where: Team.name == name
    missing: TeamNotFound
}
```

```jadpo check project=grant-tests file=domains/teams/actions/book_platform_standup.jadpo hidden
use teams/entities { Team }
use teams/failures { CalendarNotConnected, TeamNotFound }
use teams/actions { add_standup }
use teams/queries { team_named }

/// Books the platform team's stand-up, for the schedule.
action book_platform_standup() fails CalendarNotConnected, TeamNotFound -> Unit {
    var team: Team = attempt team_named("Platform")
    attempt add_standup(team.id)
}
```

```jadpo check project=grant-tests file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=grant-tests file=shared/providers/google_calendar/v3/provider.jadpo hidden
/// Google Calendar's API, which each team connects its calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

```jadpo check project=grant-tests file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "calendar.events"
        source: PackageSource.written
    }
}
```

```jadpo check project=grant-tests file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the team's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=grant-tests file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden migrate=initial
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

## Shared test data: fixtures
<!-- topic: shared-test-data-fixtures -->

When several test files need the same data, write a fixture. A fixture is
a test-only action, in the domain's `fixtures/` folder, that creates data
by calling the application's own actions and returns what the tests need:

```jadpo fragment
// domains/planning/fixtures/alice_with_todos.jadpo
/// Alice, signed up, with two open todos.
fixture alice_with_todos() -> Principal.user {
    var user: User = attempt register_user("alice@example.test")
    var alice: Principal.user = Principal.user(user)
    attempt create_todo(CreateTodo { title: "Buy milk" }, alice)
    attempt create_todo(CreateTodo { title: "Book dentist" }, alice)
    return alice
}
```

A test calls a fixture by name, like any action. Because the fixture goes
through the real actions, validation, lifecycle and policy apply exactly
as they do for a user. Seeds build their data the same way
([Seeds](05-data.md#seeds)). A failure inside a fixture fails the test
that called it, so a fixture has no `fails` list.

### Who can call a fixture

Only tests, other fixtures and seeds can call a fixture. An action that
calls one is `semantic.not_callable`.

### A fixture for other domains: `public`

A fixture is private to its domain unless it is marked `public`. Another
domain's tests, fixtures and seeds, and a scenario in root `tests/`, call
a public fixture through its domain, like an action:
`planning.alice_with_todos()`. Calling a private one from outside its
domain is `visibility.private_cross_domain`. `public` offers a fixture to
tests, fixtures and seeds only: application code still never calls it.

Here `planning` offers a public fixture, and both a `reminders` test and a
scenario call it:

```jadpo check project=public-fixture file=app.jadpo hidden
application {}
```

```jadpo check project=public-fixture file=domains/planning/types/todo_count.jadpo hidden
/// How many todos are open.
public type TodoCount = Int {
    min: 0
}
```

```jadpo check project=public-fixture file=domains/planning/actions/add_todo.jadpo hidden
use planning/types { TodoCount }

/// The open todos once one more is added.
action add_todo(open: TodoCount) -> TodoCount {
    return TodoCount(open + 1)
}
```

```jadpo check project=public-fixture file=domains/planning/fixtures/two_open_todos.jadpo
// domains/planning/fixtures/two_open_todos.jadpo
use planning/types { TodoCount }
use planning/actions { add_todo }

/// Two open todos, added the way a user adds them.
public fixture two_open_todos() -> TodoCount {
    var one: TodoCount = add_todo(0)
    return add_todo(one)
}
```

```jadpo check project=public-fixture file=domains/reminders/actions/send_reminders.jadpo hidden
/// Sends a reminder for each open todo.
action send_reminders() -> Unit {}
```

```jadpo check project=public-fixture file=domains/reminders/actions/send_reminders.test.jadpo
// domains/reminders/actions/send_reminders.test.jadpo
use planning

test "reminders start from planning's open todos" {
    send_reminders()
    assert planning.two_open_todos() == 2
}
```

```jadpo check project=public-fixture file=tests/a_plan_starts_with_two_todos.test.jadpo
// tests/a_plan_starts_with_two_todos.test.jadpo
use planning

test "a plan starts with two open todos" {
    assert planning.two_open_todos() == 2
}
```

### Seeds and fixtures

A seed is data for local development and demos, made the same way:

| | Seed | Fixture |
|---|---|---|
| Lives in | `database/seeds/` | a domain's `fixtures/` |
| Used by | `jadpo seed <name>`, for local development and demos | tests |
| Creates data by | calling actions | calling actions |
| Data lasts | until you reset the local database | until the test ends |
| In production | refused | never compiled in |

A seed may call fixtures, so demo data and test data share their builders.
A test never loads a seed: seeds change whenever the demo changes.

### Data builders

A data builder makes one record with valid defaults, for a test that
needs a record in a particular state. The compiler generates one for each
entity: `make.Loan { title: "Middlemarch" }` fills every other field and
goes through the real create operation, so the store's rules apply as for
any create. It runs as the code around it: in a test with no caller, so
without policy ([Calls with no caller](#calls-with-no-caller)), even on
an entity whose `create:` grants no one, and in a fixture called with a
caller, as that caller. A builder may set any field that isn't
generated, including ones ordinary inputs don't accept, such as a field
only a lifecycle's transitions change, so hard-to-reach states are easy
to build.

Each field a builder isn't given is filled with a valid value:

- A field a lifecycle owns starts at its `initial:` value, as on any new
  record; a builder given one starts the record in that state instead.
- A field that may be absent (`T?`) is `none`.
- A reference that can't be absent names a record its entity's own
  builder makes, with every field filled.
- Any other field holds a value of its type that keeps its rules, as a
  fake's generated default does
  ([Values a fake answers with](#values-a-fake-answers-with)): the
  shortest text its rules allow, a number at its least, the first plain
  variant, an empty list, the test's clock for an instant, a new
  identity for a `Uuid`. A field a unique rule holds gets a different
  value each time, so two records made the same way don't collide.

No value can be made for a `File`, a key, or text that must match a
`pattern:`, and none is made for a field a rule across the entity's
fields reads, which a made value may break
([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)):
a builder is given those, and one that would have to fill one is
`type.missing_field`. Only tests, fixtures and seeds use builders;
anywhere else `make` is `semantic.not_callable`. A builder has no `fails`
list: a failure inside one fails the test, as a fixture's does. What it
makes commits as a step of its own, as a fixture call does.

Here a lending desk's loan belongs to a member, whose email is unique:

```jadpo check project=lending file=app.jadpo hidden
application {}
```

```jadpo check project=lending file=domains/lending/types/borrower_name.jadpo hidden
/// What a member is called.
type BorrowerName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=lending file=domains/lending/types/book_title.jadpo hidden
/// A book's title.
type BookTitle = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=lending file=domains/lending/types/loan_state.jadpo hidden
/// Where a borrowed book is.
type LoanState = Enum {
    out
    returned
}
```

```jadpo check project=lending file=domains/lending/entities/member.jadpo hidden
use lending/types { BorrowerName }

/// Someone who borrows books.
entity Member {
    id: Uuid
    name: BorrowerName
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=lending file=domains/lending/entities/loan.jadpo migrate=initial
use lending/entities { Member }
use lending/types { BookTitle, LoanState }

/// A book a member has borrowed.
entity Loan {
    id: Uuid
    member: Member.id {
        on_delete: OnDelete.cascade
    }
    title: BookTitle
    state: LoanState
    due: CalendarDate?

    lifecycle: {
        initial: {
            state: LoanState.out
        }
        transitions: {
            hand_in: {
                when: state == LoanState.out
                set: {
                    state: LoanState.returned
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=lending file=domains/lending/failures/already_returned.jadpo hidden
/// The loan was returned already.
type AlreadyReturned = Failure {
    kind: FailureKind.conflict
    message: "That book is shelved already."
}
```

```jadpo check project=lending file=domains/lending/events/loan_returned.jadpo hidden
use lending/entities { Loan }

/// A member brought a book shelved.
type LoanReturned = Event {
    loan_id: Loan.id
}
```

```jadpo check project=lending file=domains/lending/actions/return_loan.jadpo hidden
use lending/entities { Loan, LoanNotFound }
use lending/failures { AlreadyReturned }
use lending/events { LoanReturned }

/// Takes a book shelved.
action return_loan(loan_id: Loan.id) fails LoanNotFound, AlreadyReturned -> Loan {
    var shelved: Loan = attempt Loan.hand_in(loan_id) {
        conflict: {
            Loan.hand_in: AlreadyReturned
        }
    }
    emit LoanReturned {
        loan_id: shelved.id
    }
    return shelved
}
```

```jadpo check project=lending file=domains/lending/actions/return_loan.test.jadpo
use lending/entities { Loan, Member }
use lending/types { LoanState }
use lending/failures { AlreadyReturned }

test "a loan a builder makes is out" {
    var loan: Loan = make.Loan {
        title: "Middlemarch"
    }
    assert loan.title == "Middlemarch"
    assert loan.state == LoanState.out
    assert loan.due == none
}

test "a loan returned already can't be returned again" {
    var loan: Loan = make.Loan {
        state: LoanState.returned
    }
    assert return_loan(loan.id) fails AlreadyReturned
}

test "two members made the same way have their own emails" {
    var alba: Member = make.Member {}
    var bryn: Member = make.Member {}
    assert alba.email != bryn.email
}
```

The first test gives only the title: the builder makes the member the
loan belongs to, starts the loan at its lifecycle's `initial:` state and
leaves `due` as `none`. The second builds a loan already returned, a
state only the `hand_in` transition reaches, to test what happens next.

With builders, fixtures remain for meaningful scenarios. A fixture
returns a named object holding what it made, an `Object` type declared
for it, so a test never has to look its own data up again:

```jadpo check project=lending file=domains/lending/types/loans_out.jadpo
use lending/entities { Loan, Member }

/// What `two_loans_out` made: a member and the books they have out.
type LoansOut = Object {
    member: Member
    loans: List<Loan>
}
```

```jadpo check project=lending file=domains/lending/fixtures/two_loans_out.jadpo
use lending/entities { Loan, Member }
use lending/types { LoansOut }

/// Alba, with two books out.
fixture two_loans_out() -> LoansOut {
    var alba: Member = make.Member {
        name: "Alba"
    }
    var first: Loan = make.Loan {
        member: alba.id
        title: "Middlemarch"
    }
    var second: Loan = make.Loan {
        member: alba.id
        title: "Persuasion"
    }
    return LoansOut {
        member: alba
        loans: [first, second]
    }
}
```

```jadpo check project=lending file=domains/lending/fixtures/two_loans_out.test.jadpo
use lending/types { LoansOut }

test "a member's loans are all theirs" {
    var setup: LoansOut = two_loans_out()
    assert list.count(setup.loans) == 2
    assert list.all(setup.loans, loan -> loan.member == setup.member.id)
}
```

## Assertions
<!-- topic: assertions -->

`assert condition` fails the test when the condition is false. On failure,
the report shows the file, the line, the source of the condition, and the
value of each side of a comparison.

### Checking that a call fails

To check that a call fails, name the failure with `fails`:

```jadpo fragment
test "completing a missing todo fails" {
    var alice: Principal.user = alice_with_todos()
    var missing: Todo.id = "01908f6e-1c2a-7b3c-9d4e-5f6a7b8c9d0e"
    assert complete_todo(missing, alice) fails TodoNotFound
}
```

`assert … fails` checks the call itself. A failure that leaves while the
call's arguments are worked out ends the test, like any other unhandled
failure.

### Calls that can fail

A call that can fail still needs `attempt`, `match` or `assert … fails`,
as everywhere else
([Passing a failure on: `attempt`](04-failures.md#passing-a-failure-on-attempt)).
A call with `attempt` that fails ends the test as failed, and names the
failure.

### Comparing values

Whole values are compared with `==`. On failure, records and lists show a
field-by-field diff. A route test checks `response.status`,
`response.code` and the typed output, read from the body as it was sent
([Route tests](#route-tests)).

There are no snapshot assertions, and no mocks of your own code.

### Events and query cost

`assert emitted LoanReturned { loan_id: loan.id }` checks that an event
was emitted, as the fakes' `.requests` checks provider calls. It holds
when an event of that type, emitted by a step of the test that committed
or by a subscriber delivered since, has the fields it gives at those
values; the fields it leaves out aren't compared. An event an action
emitted and then rolled shelved was never emitted. A type that isn't an
event is `event.emit_invalid`.

```jadpo check project=lending file=domains/lending/events/loan_returned.test.jadpo
use lending/entities { Loan }
use lending/types { LoanState }
use lending/actions { return_loan }

test "returning a loan says it came shelved" {
    var loan: Loan = make.Loan {}
    var shelved: Loan = attempt return_loan(loan.id)
    assert shelved.state == LoanState.returned
    assert emitted LoanReturned {
        loan_id: loan.id
    }
}
```

When none matches, the report shows the event it wanted and each event of
that type that was emitted, and with one, how its fields differ.

A test doesn't assert what a query costs. The compiler reports each
query's cost in the build report, and a change shows in the approval
review.

### What a failed test reports

A failed test gives a person or an agent everything needed to fix it
without rerunning it, the same standard as the application's own
[failures](04-failures.md). It is shown readably in a terminal, and as
versioned JSON with `--json`.

Here an order is placed before any chef is on shift, as in the example
under [Events and caches in tests](#events-and-caches-in-tests), and the
test expects it cooked at once:

```jadpo check project=failed-test-report file=app.jadpo hidden
application {}
```

```jadpo check project=failed-test-report file=domains/kitchen/entities/order.jadpo hidden
/// A dinner order.
entity Order {
    id: Uuid
    cooked_at: Instant?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=failed-test-report file=domains/kitchen/entities/chef.jadpo hidden
/// A chef on shift.
entity Chef {
    id: Uuid
    on_shift: Bool

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=failed-test-report file=domains/kitchen/events/order_placed.jadpo hidden
use kitchen/entities { Order }

/// Someone placed an order.
type OrderPlaced = Event {
    order_id: Order.id
}
```

```jadpo check project=failed-test-report file=domains/kitchen/events/events.jadpo_record hidden
// Generated by Jadpo from the events of domain kitchen; update it with `jadpo records update`, never by hand.
record events 1

event OrderPlaced
    order_id: Uuid
```

```jadpo check project=failed-test-report file=domains/kitchen/failures/no_chef.jadpo hidden
/// Nobody is on shift to cook.
type NoChef = Failure {
    kind: FailureKind.unavailable
    message: "Nobody is cooking yet."
}
```

```jadpo check project=failed-test-report file=domains/kitchen/queries/chefs.jadpo hidden
use kitchen/entities { Chef }

/// The chefs on shift.
query chefs() -> List<Chef> {
    from: Chef
    where: Chef.on_shift == true
    order: [Chef.id asc]
    limit: 10
}
```

```jadpo check project=failed-test-report file=domains/kitchen/actions/place_order.jadpo hidden
use kitchen/entities { Order }
use kitchen/events { OrderPlaced }

/// Places an order; cooking it follows in a subscriber.
action place_order() -> Order {
    var order: Order = Order.create {
        set: {
            cooked_at: none
        }
    }
    emit OrderPlaced {
        order_id: order.id
    }
    return order
}
```

```jadpo check project=failed-test-report file=domains/kitchen/actions/start_shift.jadpo hidden
use kitchen/entities { Chef }

/// Puts a chef on shift.
action start_shift() -> Chef {
    return Chef.create {
        set: {
            on_shift: true
        }
    }
}
```

```jadpo check project=failed-test-report file=domains/kitchen/actions/cook.jadpo hidden
use kitchen/entities { Order, OrderNotFound }
use kitchen/failures { NoChef }
use kitchen/queries { chefs }

/// Cooks an order, once a chef is on shift.
action cook(order_id: Order.id) fails OrderNotFound, NoChef -> Unit {
    if (list.count(chefs()) == 0) {
        reject NoChef {}
    }
    attempt Order.update(order_id) {
        set: {
            cooked_at: clock.now
        }
    }
}
```

```jadpo check project=failed-test-report file=domains/kitchen/subscribers/cook_placed.jadpo migrate=initial hidden
use kitchen/actions { cook }
use kitchen/events { OrderPlaced }

/// Cooks each order placed.
subscriber cook_placed {
    on: OrderPlaced
    run: cook(event.order_id)
}
```

```jadpo check project=failed-test-report file=domains/kitchen/actions/place_order.test.jadpo expect=test.assertion_failed
use kitchen/entities { Chef, Order }
use kitchen/actions { start_shift }

test "an order placed before the shift is cooked at once" {
    clock: "2026-10-20T18:00:00Z"
    var order: Order = place_order()
    var chef: Chef = start_shift()
    assert chef.on_shift
    var cooked: Order = attempt Order.get(order.id)
    assert cooked.cooked_at == "2026-10-20T18:00:00Z"
}
```

```text output
FAIL  an order placed before the shift is cooked at once
 --> domains/kitchen/actions/place_order.test.jadpo:10

  assert cooked.cooked_at == "2026-10-20T18:00:00Z"
         |      |
         |      none
         Order { id: "01a15a78-5d00-7635-8fde-ae0955721d7a", cooked_at: none }

  expected: "2026-10-20T18:00:00Z"
  actual: none

  what ran: action place_order    1 OrderPlaced emitted
              write Order.create  1 row
            then cook_placed      on OrderPlaced, retry at 18:00:30
              action cook         failed no_chef
                query chefs       0 rows
            action start_shift
              write Chef.create   1 row
            query Order.get       1 row
  clock: 2026-10-20T18:00:00Z
  rule: test.assertion_failed
  rerun: jadpo test domains/kitchen/actions/place_order.test.jadpo:10 --seed 1

test failed: 1 failed, 1 action test
```

`what ran` shows why: `cook_placed` ran before the shift started, failed
with `no_chef`, which is worth retrying, and waits until 18:00:30, which
the test's clock hasn't reached. `clock.advance(30s)` before reading the
order makes the test pass.

- **The assertion broken into parts:** every sub-expression's value, with
  records compared field by field in a diff.
- **For `assert … fails X`:** the failure that happened instead, with its
  internal fields, or the value the call returned.
- **`what ran`:** the test's trace in short
  ([Debugging](17-debugging-and-review.md)), a line for each action,
  fixture, query, write and provider call, nested as they ran, with the
  rows each query gave and each write wrote, the events each step
  emitted, and how each failed; each delivery between the test's steps is a
  `then` line, naming its event and how it went: succeeded, a retry and
  when, or failed for good. A line that ran several times in a row is shown
  once with how many times. Without `--full`, the last 20 lines, the ones
  nearest the failure.
- **How to reproduce it:** `clock`, the test's clock when it failed and,
  once `clock.advance` moved it, where it started, for every test but a
  pure one; `fakes`, each operation the test's `fakes:` scripts, with how
  many answers it scripted and how many calls took one; `data`, the kept
  database, and `trace`, the kept trace, with `--keep-failed`; and
  `rerun`, the exact command, with the order seed.
- Every failure has a stable code (`test.assertion_failed`,
  `test.fake_unused`, `test.fake_exhausted`, `test.unexpected_failure`,
  `test.fault` for a fault such as an overflow, and
  `test.subscriber_failed` for a subscriber's delivery that failed for
  good between the test's steps) so an agent can act on it
  without parsing text. Each is shown with its real report under
  [Errors](#errors).

#### As JSON

`jadpo test --json` prints one document in the envelope every command
shares (`schemaVersion` 3, `command`, `ok`, `durationMs`, `data`,
`diagnostics`), and `jadpo help --json` describes every field under
`testReport`. `data` holds the order `seed`; `root`, the project folder as
seen from where the command ran (`"."` from inside it), which every path is
relative to; the `selection`, what was asked for; the `counts`; and the
`tests` that failed, in the order they ran, since one that passed is counted
rather than listed. A failed test's `failure` has its `code` and `help`, its
`location` in the test, one of `assertion`, `failure` or `fault`, for
`test.subscriber_failed` the `delivery` it happened in (its `event`,
`subscriber`, `attempt` and `attempts`), `ran`, `clock` and `fakes`, what
the report shows as `what ran`, `clock` and `fakes`, each line of `ran`
whole and every line kept, and the `rerun` command, which works from where
the command ran. `counts.paths` counts the paths through the app the
tests' requests took, and `--full` lists them in `paths`
([Coverage by path](17-debugging-and-review.md#coverage-by-path)); with
`--production <file>`, `production` holds the paths production took that
no test takes and those it hasn't used for 90 days. A fault with the same kind, reason and
next step as an earlier test's has `sameAs`, that test's `order`, in place
of its `reason`, `next` and `stack`. `--full` lists every test, gives each
fault whole, and keeps the fields that are `null` or empty. Part of the
document for the `test.fault` example under [Errors](#errors):

```json
{
  "code": "test.fault",
  "location": { "path": "plans.test.jadpo", "start": 93, "end": 117, "line": 3, "column": 12, "endLine": 3, "endColumn": 36, "label": "" },
  "fault": {
    "kind": "int_overflow",
    "at": { "path": "plans.jadpo", "start": 118, "end": 134, "line": 6, "column": 19, "endLine": 6, "endColumn": 35, "label": "out of range" },
    "stack": [
      { "location": { "path": "plans.jadpo", "start": 118, "end": 134, "line": 6, "column": 19, "endLine": 6, "endColumn": 35, "label": "" }, "callable": "function plan_effort", "repeats": 1 },
      { "location": { "path": "plans.test.jadpo", "start": 93, "end": 117, "line": 3, "column": 12, "endLine": 3, "endColumn": 36, "label": "" }, "callable": "test \"a long plan still adds up\"", "repeats": 1 }
    ]
  },
  "rerun": "jadpo test plans.test.jadpo:3 --seed 1"
}
```

Every location, a test's, a failure's `at`, a stack frame's and a
diagnostic's, has the one shape `path`, `start`, `end`, `line`, `column`,
`endLine`, `endColumn`, `label`, with an empty `label` left out unless
`--full` is given. A stack frame is `{ location, callable,
repeats }`, a recursion counted once. A project with errors runs nothing:
`data` is `{ ran: false, root, fileCount, errors, warnings }` and the errors
are the diagnostics. `--failed` with nothing to rerun gives `{ selection,
gone, tests: [] }`, where `gone` counts the tests that failed last time and
are no longer in the project. `--watch --json` writes one document per
line, its `data` with a `watch` object (`event`, `changed`, `reached`,
`failing`, `files`, `fixed`).

## Running tests
<!-- topic: running-tests (was running-tests-from-the-command-line) -->

`jadpo test` runs every test in the project, and owns everything a run
needs, so nothing about it appears in your source. It starts a disposable
local PostgreSQL, from the PostgreSQL programs installed on your machine, or
uses `JADPO_TEST_DATABASE_URL` in CI. It builds one template database from
the migrations and copies it for each test, so tests run in parallel
([The test database](#the-test-database)). `--keep-failed` keeps a failed
test's database. The report lists each failed test with the failure it got
and the one it expected.

To run fewer, name them:

- `jadpo test <file>` runs one file;
- `jadpo test <file>:<line>` runs the test at that line;
- `--name <text>` runs the tests whose names match;
- `--kind route` runs one kind;
- `--failed` runs the tests that failed last time. When every test that
  failed last time is gone, there is nothing to rerun and the run passes.

There is no `test.only` in source: focusing is a command-line choice, so
a focused test is never committed by accident.

### Watch mode: `--watch`

`jadpo test --watch` reruns, on every save, the tests the change reaches.
It finds them with the compiler's own dependency graph
([`jadpo test`](14-tooling.md#jadpo-test)). In a terminal, keys run tests
between saves: `enter` reruns the tests the last run ran, `a` runs every
test asked for, `f` the tests failing now, and `q` or ctrl-c quits.

### The tests a change reaches: `--affected`

`jadpo test --affected` runs the tests that reach what changed since the
merge base with the default branch, the same base a pull request's diff
uses; on the default branch itself, since the previous commit. Changes not
yet committed count. It narrows whatever else is asked for: a path,
`--name`, `--kind`, `--failed`. When no test reaches the change, nothing
runs and the run passes. Outside git, or before the first commit, there is
nothing to compare with, and the command says so.

### Interactive mode: `--interactive`

`jadpo test --interactive` opens a keyboard-driven view of every test in
the app, grouped by domain and file, with each test's last result. You
type to search files and tests; run a file, a single test or everything;
rerun failures; open a failure's full report; and turn watch mode on and
off. It needs a terminal, so agents use the flags above and `--json`.

The keys are the ones every view uses: `/` searches, `enter` runs the
selected file or test, `a` runs everything, `f` the failing tests, `o`
opens the selected test's report, `w` turns watching on and off, `esc`
goes back and `q` quits. `--interactive --watch` opens with watching on.

### Paths in the output

A failed test's rerun command, and every path a run prints, work from the
folder the command ran in. Run from outside the project, they start with
the project as it was typed (`examples/07-testing/domains/…`).

### In the editor

The editor shows a run button above each test and the last result beside
it, through the language server.

### Tests generated for each route

`jadpo test` also runs tests it writes itself for every route the
application declares, from what the route's
[OpenAPI document](07-http.md#openapi) says a client gets. You write
nothing for them. Each is named after its route and sits at the route's
lines, so the report shows it under the route it tests, and a file, a
line, `--name` and `--kind route` pick it as they pick any test:

- **`POST /items refuses bad input with { field, rule }`** sends a member
  the input doesn't declare, in the query string and in the body; leaves
  out each required member; gives each member of the body a value of
  another kind, and one past its `min:`, `max:`, `min_length:` or
  `max_length:`; and gives each placeholder or query member that is a
  number, a yes-or-no or a `Uuid` text it can't read. Each answer is 422
  `invalid_input` with the problem it made among `details.problems`, every
  problem `{ field, rule }` alone, and nothing it sent sent back.
- **`POST /items sends each failure it declares in its envelope`** has the
  route answer with each failure its document lists, a value made for
  each client field. Each reaches the client with the status the document
  gives, its `code`, a `message`, the `request_id` the `x-request-id`
  header repeats, and `details` holding exactly its client fields.
- **`POST /items sends its output as its schema says`** has the route
  answer with a value made for its output. The answer has the success
  status, no member its schema doesn't declare, however deep, and each
  member in the JSON form its schema gives: a number where it says
  `integer`, a string where it says `string`.

A `WEBSOCKET` route gets none, since its messages aren't requests and its
document describes them only in `x-jadpo-websocket`; a route test's
`socket { }` tests it.

A generated test's request is answered as a caller of the kind the route
takes, without signing in, since what it checks comes after sign-in. The
failure and the output are given in place of what the route runs, so no
data is needed. Values are made as a fake's defaults are
([Values a fake answers with](#values-a-fake-answers-with)), so a route
whose placeholders, input or output hold something no value can be made
for, such as text with a `pattern:`, gets only its bad-input test.

The footer counts them apart, `tested: 7 passed, 1 route test, 6
generated tests`. The screen counts the tests that pass and never lists
them, `--full` included. `jadpo test --json --full` lists each, marked
`generated: true` and counted in `counts.generated`, with the requests it
sent and what each answer was to be. One that fails is `test.assertion_failed` at
the route, with the request, what it was to be answered with and what it
was. The route and its document are both the compiler's work, so such a
failure is a fault in Jadpo to report, never one in your code.

`jadpo test` writes one more for each
[person entity](15-personal-data.md#the-person) no test erases, through
what it calls, the routes it sends requests through, the schedules it
runs or the subscribers of what those emit. **`User.erase leaves nothing
in User.export`** sits at the entity's lines and is an action test.
[Data builders](#data-builders) the runner calls make the person, one
record of each kind that belongs to them, each of its references to the
person naming them, and the records those can't be without. Then the
person is erased, with no caller, as a builder's create runs:

- Before the erasure, their export holds the person and each record of
  theirs it made, so the test proves something.
- Once the erasure's deliveries are done, the export holds nothing
  ([Export](15-personal-data.md#export)).

A kind no builder can make a record of, such as one holding text with a
`pattern:`, is left out, and a person no builder can make gets no test.
With `--full`, `--json` lists the entity of each record it makes in
`makes`. One that fails is `test.fault` at the entity, naming the entity
and how many records were left, never a value.

These tests run interpreted, natively compiled and inside workerd.

## The test database
<!-- topic: the-test-database -->

Each test gets its own database at the latest migration, empty except for
what its fixtures create. You write nothing for this; `jadpo test` does
it.

Tests run on PostgreSQL, because every environment runs the same engine:
PostgreSQL, unless the application declares otherwise
([Stores](05-data.md#stores)).

### Where the server comes from

`jadpo test` starts a disposable local PostgreSQL server for the run, from
the PostgreSQL tools on your machine. To use a server of your own, in CI
for example, name it in `JADPO_TEST_DATABASE_URL`.

When the tests need a database and there is none to be had, because
PostgreSQL isn't installed, can't start (a sandbox with no shared memory,
say) or the named server can't be used, no test runs. The run ends in one
error, [`test.database_unavailable`](../errors/test.database_unavailable.md),
marked `(human)`, with the line that says why; `--full` shows all PostgreSQL
said. Nothing in the project is wrong, so no test is reported as failing and
the last run's failures stay what `--failed` reruns. Tests that need no
database still run under `jadpo test --kind pure`.

### A copy for each test

`jadpo test` builds one template database from the migrations, and copies
it for each test (`CREATE DATABASE … TEMPLATE`). A copy takes tens of
milliseconds, and lets tests run in parallel. Copies are prepared in the
background while tests run.

On a server `JADPO_TEST_DATABASE_URL` names, a run leaves the template and
its emptied copies, so the next run starts sooner. A later `jadpo test`
drops them, in the background, once they have gone a day unused.

### Real commits

Each test's actions commit for real. So work that runs after a commit,
such as delivering events, and the checks for concurrent changes behave
as in production.

### Keeping a failed test's database: `--keep-failed`

`--keep-failed` keeps a failed test's database and its trace, both named
in the report: `trace  jadpo trace t-7f3a9c1e` shows exactly what the test
did, as `jadpo trace` shows a request `jadpo dev` answered
([The request timeline](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).
The database stays on the server `JADPO_TEST_DATABASE_URL` names, until a
`jadpo test` more than a week later drops it.
The newest 500 traces are kept, in `build/test/traces/`. A test that fails
when it runs again with a crash at a step boundary keeps the trace of the
run that crashed, and `jadpo trace` shows the crash under the test's line.
A test that fails compiled, natively or inside workerd, keeps its trace
there too, saying how it ran (`ran  natively compiled`). Not built yet:
the trace in the developer console.

## Events and caches in tests
<!-- topic: caches-and-events -->

An event is a fact an action records, such as "an order was placed",
and a subscriber is code that runs when one is delivered
([Subscribers](12-jobs-and-events.md#subscribers)). Events run after the
action that emits them commits. In a test, what a step emits is delivered
before the next line runs, so a test checks an event's effects on the
line after the call:

- **Events** are delivered after each step of the test commits and before
  the next statement runs, at the test's clock, until no events are left.
  A test checks their effects, such as a sent reminder in `requests`. A
  subscriber that fails fails the test, as below.
- **Caches** are copies used only by display reads from routes
  ([Caches](05-data.md#caches)). In a test they are on and start empty,
  in an in-memory cache that behaves like Redis, so a route test sees the
  same invalidation as production. Tests can't read, fill or clear a
  cache directly. Actions never read caches, so only route tests meet
  them.
- **Entities in Redis** ([Entities in Redis](05-data.md#entities-in-redis))
  are kept in an in-memory store of the test's own, empty at its start,
  that behaves as the Redis driver does, records expiring by the test's
  clock.

### Steps and delivery

A step is a call of an action or fixture, a route test's request, a
schedule's `.run()` or `clock.advance(...)`. Once a step comes back, what
is due in the test's outbox, the list of events waiting to be delivered,
is delivered as the runner delivers it anywhere: as the system, limited
to its event's tenant. Then what those subscribers emit is delivered in
turn, until nothing is due.

### The order subscribers run in

Subscribers run in an order shuffled by the run's seed, the one the
report prints and `--seed` gives again, mixed with the test's own
identity. Each delivery is drawn from all those due at that moment. So a
test that relies on the order its subscribers run in fails under some
seed, and rerunning it with that seed fails the same way.

### Retries

A delivery whose subscriber fails in a way worth trying again waits its
full backoff: 30 seconds, and then twice as long each time. There is no
random jitter, since a test has no randomness to draw it from
([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)).
The test's clock moves only when the test moves it, so the retry runs
once `clock.advance` reaches it.

A run asked for with `later.run` waits the same way: it is due at its
time, so it runs once `clock.advance` reaches it, before the test's next
statement ([Running an action later](12-jobs-and-events.md#running-an-action-later-laterrun)).

A fake failing a subscriber's call to a provider is retried and given up
the same way, and a test scripts it with `fakes:`. A subscriber's own
failure worth retrying tests its retries too.

### A delivery that fails for good

A delivery fails for good when its failure isn't worth retrying, when it
fails on its last attempt, or when it hits a fault. It ends the test there
as [`test.subscriber_failed`](../errors/test.subscriber_failed.md), naming
the event, the subscriber and the attempt.

What a route's `settle:` delivers while its request waits belongs to the
request, and the response says how it ended
([Waiting for follow-on work](07-http.md#waiting-for-follow-on-work)).

### An example

Here placing an order emits `OrderPlaced`, and `cook_placed` cooks it
once a chef is on shift:

```jadpo check project=events-in-tests file=app.jadpo hidden
application {}
```

```jadpo check project=events-in-tests file=domains/kitchen/entities/order.jadpo hidden
/// A dinner order.
entity Order {
    id: Uuid
    cooked_at: Instant?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=events-in-tests file=domains/kitchen/entities/chef.jadpo hidden
/// A chef on shift.
entity Chef {
    id: Uuid
    on_shift: Bool

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=events-in-tests file=domains/kitchen/events/order_placed.jadpo hidden
use kitchen/entities { Order }

/// Someone placed an order.
type OrderPlaced = Event {
    order_id: Order.id
}
```

```jadpo check project=events-in-tests file=domains/kitchen/events/events.jadpo_record hidden
// Generated by Jadpo from the events of domain kitchen; update it with `jadpo records update`, never by hand.
record events 1

event OrderPlaced
    order_id: Uuid
```

```jadpo check project=events-in-tests file=domains/kitchen/failures/no_chef.jadpo hidden
/// Nobody is on shift to cook.
type NoChef = Failure {
    kind: FailureKind.unavailable
    message: "Nobody is cooking yet."
}
```

```jadpo check project=events-in-tests file=domains/kitchen/queries/chefs.jadpo hidden
use kitchen/entities { Chef }

/// The chefs on shift.
query chefs() -> List<Chef> {
    from: Chef
    where: Chef.on_shift == true
    order: [Chef.id asc]
    limit: 10
}
```

```jadpo check project=events-in-tests file=domains/kitchen/actions/place_order.jadpo hidden
use kitchen/entities { Order }
use kitchen/events { OrderPlaced }

/// Places an order; cooking it follows in a subscriber.
action place_order() -> Order {
    var order: Order = Order.create {
        set: {
            cooked_at: none
        }
    }
    emit OrderPlaced {
        order_id: order.id
    }
    return order
}
```

```jadpo check project=events-in-tests file=domains/kitchen/actions/start_shift.jadpo hidden
use kitchen/entities { Chef }

/// Puts a chef on shift.
action start_shift() -> Chef {
    return Chef.create {
        set: {
            on_shift: true
        }
    }
}
```

```jadpo check project=events-in-tests file=domains/kitchen/actions/cook.jadpo
use kitchen/entities { Order, OrderNotFound }
use kitchen/failures { NoChef }
use kitchen/queries { chefs }

/// Cooks an order, once a chef is on shift.
action cook(order_id: Order.id) fails OrderNotFound, NoChef -> Unit {
    if (list.count(chefs()) == 0) {
        reject NoChef {}
    }
    attempt Order.update(order_id) {
        set: {
            cooked_at: clock.now
        }
    }
}
```

```jadpo check project=events-in-tests file=domains/kitchen/subscribers/cook_placed.jadpo migrate=initial
use kitchen/actions { cook }
use kitchen/events { OrderPlaced }

/// Cooks each order placed.
subscriber cook_placed {
    on: OrderPlaced
    run: cook(event.order_id)
}
```

```jadpo check project=events-in-tests file=domains/kitchen/actions/place_order.test.jadpo
use kitchen/entities { Chef, Order }
use kitchen/actions { start_shift }

test "an order is cooked before the next line" {
    clock: "2026-10-20T18:00:00Z"
    var chef: Chef = start_shift()
    assert chef.on_shift
    var order: Order = place_order()
    var cooked: Order = attempt Order.get(order.id)
    assert cooked.cooked_at == "2026-10-20T18:00:00Z"
}

test "an order placed before the shift is cooked when its retry comes round" {
    clock: "2026-10-20T18:00:00Z"
    var order: Order = place_order()
    var chef: Chef = start_shift()
    assert chef.on_shift
    var waiting: Order = attempt Order.get(order.id)
    assert waiting.cooked_at == none
    clock.advance(30s)
    var cooked: Order = attempt Order.get(order.id)
    assert cooked.cooked_at == "2026-10-20T18:00:30Z"
}
```

The first test reads the order cooked on the line after placing it.
In the second, the delivery fails with `NoChef`, which is worth
retrying, so it waits 30 seconds. Starting the shift doesn't move the
clock, and the retry runs once `clock.advance(30s)` reaches it.

A test's caches expire by its clock, so `clock.advance` past a query's
`keep:` empties its entries ([Caches](05-data.md#caches) has a test of a
cached read).

## What is built
<!-- topic: testing-built -->

| Feature | Status |
|---|---|
| Pure and action tests | Built: `jadpo test` runs `test "…" { }` and `assert` in the interpreter, for tests that call functions and actions. Each test gets its own environment (its seed and clock, its database and fakes), tests run on a thread per core, and the results are reported in the order seed's order. Each action or fixture a test calls commits on its own, through the runtime's action boundary; an action it calls joins its transaction. |
| Kind of test | Built: the kind comes from what a test calls (an action, query or fixture makes it an action test, a `request` a route test, a schedule's `.run()` a schedule test), and the footer and `--json` count each kind. |
| Schedule tests | Built: `schedule.run()` in a test runs the schedule once at the test's clock, its action called as the system with no tenant, with its own database like an action test; `--kind schedule` runs only these; anywhere but a test it is `semantic.not_callable`. |
| Route tests | Built: `request { method: path: params: input: }` sends a request through the runtime's HTTP component and gives a `Response` with `status`, `code` and the route's typed `output`, read from the body as sent, which must be exactly what the output's type writes or the test ends as `test.fault`; a route test gets its own database like an action test, and a defect behind a 500 ends it as `test.fault`. `as:` signs in a user through a real browser session or API token, and a service through a real service key; `sign_in:` and `strength:` record how the user signed in, by magic link with one factor when left out, and `scopes:` the scopes the user's external token carries; a caller signs in once per test, and its later requests signed in the same way send the same session or key. Every request but a `GET` sends a fresh `Idempotency-Key`, or the one `idempotency_key:` gives ([Idempotency keys](#idempotency-keys)). An optional field the `input:` leaves out is left out of the body, so a `patch:` keeps it. A streaming route's `Response` has `pieces` in place of `output`, its events read to the last. A route with `sends:` has the body in its `Output`'s field. `request { link: range: }` follows a file's signed link, whole or by range, and gives `status`, `code` and `body`, and `request { upload: body: }` sends a file to a slot's address, or a part with `part:` and optionally `dropped:`, giving `status` and `code` ([Route tests](#route-tests)). |
| Assertion messages | Built: a failed `assert` reports its file and line, its source with each part's value hung beneath it, expected and actual, a field-by-field diff for records, lists, sets and maps, a stable code and the rerun command with the order seed (see [Errors](#errors)). A statement over several lines shows its first line; `--json` has all of it. |
| What a failed test reports | Built: every failed test's report has `what ran`, its trace in short, each delivery between its steps a `then` line, the last 20 lines without `--full`; `clock`, for every test but a pure one; `fakes`, each operation its `fakes:` scripts but the one a fake's failure names; and with `--keep-failed`, `data` and `trace`; `--json` has `ran`, `clock` and `fakes`. The same interpreted and compiled, natively and inside workerd, whose records keep each delivery and the clock ("What a failed test reports"). |
| Checking a failure | Built: `assert call(…) fails Failure`; when the call returns or fails differently, the report shows the value, or the other failure with its code, kind, fields and where it was raised. A failure under `attempt` ends the test as `test.unexpected_failure`, and a fault as `test.fault`, each with its `.jadpo` frames. |
| Events | Built: what each step emits is delivered once it comes back and before the next statement, at the test's clock, until nothing is due, in an order the run's seed shuffles; a retry waits its full backoff until `clock.advance` reaches it, and a delivery that fails for good, or stops as `diverged`, ends the test as `test.subscriber_failed` ("Caches and events"). |
| Batches | Built: a batch run a step starts, or a delivery or an item starts in turn, runs to its end before the test's next statement, drawn among the deliveries a batch at a time, at the test's clock, two items a batch with a fresh runner claiming each, as after a restart. An item that fails is the run's problem, and a `finished:` that fails leaves the run `failed`, which `batches.status` reads; the test goes on. A run whose batch couldn't commit, such as one whose item's call a fake answers `unavailable`, gives its runner's lease back and waits, as for the tick, until the next `clock.advance`, of any length ("Batches"). |
| Clock | Built: a test's clock starts at its `clock:`, or at 2000-01-01T00:00:00Z without one, and `clock.advance(...)` moves it on for the calls after it; only a test moves it (`type.test_clock_context`, a fixture and a seed included), and a move backwards is the fault `clock_backward`. |
| Configuration | Built: `test:` values on fields, defaults, generated secrets and a test's own `config:`; a request sent through a route is not followed for the compile-time check that every setting a test reads has a value, and a read with none then ends the test as a fault naming the setting. |
| Integration fakes | Partly built: for provider packages, every provider call a test reaches answers through its package's fake, with the operation's generated default unless the test's `fakes:` scripts its answers, each checked against the package (`semantic.fake_invalid`); a script the calls run past is `test.fake_exhausted`, one with answers left `test.fake_unused` ("Fakes for integrations"). Package fakes keep keys, and a test that reaches an action with several changing calls runs again with a crash at each step boundary ("Provider calls and capabilities in tests"). `email.sent` ([Email](16-built-in-services.md#email)): every email a test sends is caught, rendered whole, a mail package's included, and read as a `List<SentEmail>`. `.requests` lists what the code sent an operation, typed as its input, with secrets redacted, as the `ai` fake's `ai.<prompt>.requests` does. In a test, `fixture_file` keeps a file from the test's domain's `fixtures/files/` in the in-memory store as a stored `File`, and `fakes: { <store>: unavailable }` or `storage_full` makes the store fail every call, or every write, for the rest of the test ("Files"). The `search` capability's fake: PostgreSQL's search in an engine's place, its ids read back through the query and its policy ("Search"). The `documents` capability's fake: the placeholder PDF for every render, the HTML still rendered and the render still an outside call ("Documents"). A test's `grants:`: a fake OAuth grant for the record each fixture it names gives, made as the test calls it, and `grant_revoked` scripted as an answer, which ends the grant and publishes `GrantRevoked` ("OAuth grants in tests"). `fakes: { bot_check: }` scripts the bot check's local driver, which passes every check unless told otherwise ("Bot checks"). Not built yet: the capability fakes but the store of files', `ai`'s, `search`'s, `documents`' and the bot check's. |
| Contract runs | Built: `jadpo test --kind contract` runs the tests that reach a provider operation, each call their `fakes:` doesn't script sent through the connection to the provider's sandbox, the connection's settings read as `jadpo dev` reads them ([Tests and fakes](11-integrations.md#tests-and-fakes)). |
| Database | Built: `jadpo test` gives each action test in a project with tables its own copy of a template built from the migrations, on the server `JADPO_TEST_DATABASE_URL` names or a disposable one started from the machine's PostgreSQL tools; copies are prepared in the background, and a test gets its copy the first time it uses a store. `--keep-failed` keeps a failed test's database and names it in the report. Tests read and write records through actions, queries and fixtures; a concurrent change, which needs a second connection, is shown by the runtime's own tests. |
| Caller | Built: `Principal.user(user)` and `Principal.service(service)` in tests, fixtures and seeds; a call passing a caller runs as that caller, one passing none runs without policy. |
| Placement | Built: a test sits in `<name>.test.jadpo` beside its subject, or in root `tests/`; a test elsewhere is `layout.wrong_folder`, which names the `.test.jadpo` file beside it, and a test file with nothing beside it is `layout.test_without_subject`. |
| Watch mode | Built: `jadpo test --watch` runs the tests asked for, then on every save the ones that reach what changed, through the graph's digests and `calls` and `uses` edges, on one long-lived database; a save no test reaches says `nothing to rerun`, a broken build shows its errors, and the next good save runs everything changed since the last run, or says `errors fixed` when no test reaches it; a removed file is a change like any other. Run from outside the project, its paths start with the project as typed. It ends when nothing reads its output any more, as when piped into `head`. A save shows its results in about 0.1 s on a 230-file project, and the gate fails above 1.25 s. In a terminal, `enter` reruns the last run's tests, `a` runs every test asked for and `f` the failing ones, each under a rule naming the key, and `q` or ctrl-c quits; with `--json` or no terminal on standard input, no key is read. |
| `--affected` | Built: the tests that reach any node whose digest differs from the base commit's, found through the same before side as `jadpo check`'s diffs: the merge base with the default branch, or on it the previous commit. Uncommitted changes count, a project new since the base runs every test, and no test reached is `nothing to run`, which passes. With no base commit (outside git, no commit yet, no default branch) it is `cli.test_arguments`; a base the clone doesn't hold names `git fetch --unshallow`. With `--watch`, the first run is what the branch changed reaches. |
| Fixtures | Built: a fixture is checked like an action and called by name from tests, fixtures and seeds; an action calling one is `semantic.not_callable`. A `public` fixture is called through its domain from other domains' tests, fixtures and seeds and from root `tests/`; a private one from there is `visibility.private_cross_domain`. Seeds are checked like tests and run with `jadpo seed` ([Seeds](05-data.md#seeds)). |
| Data builders | Built: `make.Entity { ... }` in tests, fixtures and seeds creates a record through the entity's create, given any field the store doesn't generate, one a lifecycle owns included; a field left out starts at its lifecycle's `initial:` value when the lifecycle owns it, and otherwise is `none` when it may be absent, a record its reference's own builder makes, or a value of its type keeping its rules, a different one each time for a field a unique rule holds. A `File`, a key, text with a `pattern:` and a field an entity's rule reads are given (`type.missing_field`); elsewhere `make` is `semantic.not_callable`. A fixture returns a named object holding what it made ("Data builders"). |
| `assert emitted` | Built: `assert emitted Event { ... }` holds when an event of that type the test's committed steps or their deliveries emitted has the fields it gives; the report shows each emitted event of that type, and with one, a diff of the fields given. A batch's items run on their own runner, and the events they emit aren't listed. |
| The trace `--keep-failed` keeps, for `jadpo trace` | Partly built: a failed test keeps its timeline in `build/test/traces/<id>.json`, the report's `trace` line and its JSON's `trace` naming it; a test failed by a run with a crash at a step boundary keeps that run's, its `crash` line under the test's; and the differential run keeps the trace of each test that fails compiled, natively or inside workerd, its `ran` line saying which ("Keeping a failed test's database: `--keep-failed`"). Not built yet: the trace in the developer console, which comes with the console. |
| Interactive mode | Built: `jadpo test --interactive` opens the keyboard view on the alternate screen: each domain and file with its tests and their last results (the project's record keeps passes as well as failures), search as you type, `enter` on a file or test, `a`, `f`, `o` for a failure's report as `jadpo test` prints it, `w` to watch, on the same long-lived session as `--watch`. A build with errors shows them in the view. On quit, the last run's footer is left in the scrollback. It refuses `--json`, a missing terminal, and a path, `--name`, `--kind`, `--failed` or `--affected`, as `cli.test_arguments`. |
| Generated tests | Built: for every route the application declares, `jadpo test` runs a test that it refuses bad input with `{ field, rule }`, one that each failure its OpenAPI document lists reaches the client in its envelope with its status, and one that its output sends no member its schema doesn't declare and each in the JSON form its schema gives, each at the route's lines and counted apart. Every person a test erases is checked once its deliveries are done, and an [`export`](15-personal-data.md#export) of them that holds anything ends the test as a fault; for each person entity no test erases, a test at the entity makes them and a record of each kind of theirs through builders the runner calls, erases them and holds their export to that. Each runs interpreted, natively compiled and inside workerd ("Tests generated for each route"). |
| Caches in tests | Built: each cache a route's query keeps is the test's own, in memory, behaving as Redis does, empty at the start of each test and expiring by its clock, interpreted and compiled, natively and inside workerd ("Caches and events"). |
| Golden application contract | Built: the shared black-box harness in `benchmarks/contract/` executes all 44 versioned application cases interpreted, on generated native code and on compiled workerd, with real credential verification, raw invalid inputs, physical SQL observation, persisted-state assertions, controlled clocks and provider faults. These checks supplement authored Jadpo tests; they add no application-facing test controls. Full-gate ownership is interpreted and native in `compiled`, workerd in `wasm32`, and verifier negative controls in `lint`. |
| `test.no_tests` | Built: raised by `jadpo test` only ([Tools](14-tooling.md)), when the project has no tests or a file, line, name, kind or `--failed` picks none. |

## Errors

Every error that testing can produce, each with an example that triggers
it: first the six codes a failed test gets from `jadpo test`, each with
its report (run with `--seed 1`), then the `jadpo check` errors.

- [`test.assertion_failed`](../errors/test.assertion_failed.md)
- [`test.unexpected_failure`](../errors/test.unexpected_failure.md)
- [`test.fault`](../errors/test.fault.md)
- [`test.subscriber_failed`](../errors/test.subscriber_failed.md)
- [`test.fake_exhausted`](../errors/test.fake_exhausted.md)
- [`test.fake_unused`](../errors/test.fake_unused.md)
- [`semantic.fake_invalid`](../errors/semantic.fake_invalid.md)
- [`semantic.fixture_file_invalid`](../errors/semantic.fixture_file_invalid.md)
- [`semantic.request_route_unknown`](../errors/semantic.request_route_unknown.md)
- [`semantic.request_invalid`](../errors/semantic.request_invalid.md)
- [`type.test_clock_context`](../errors/type.test_clock_context.md)
- [`configuration.field_unknown`](../errors/configuration.field_unknown.md)
- [`syntax.assertion_form`](../errors/syntax.assertion_form.md)
