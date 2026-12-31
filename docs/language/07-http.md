---
title: HTTP
area: 7
status: decided
checked-with: this checkout's jadpo on every gate run
---

# HTTP
<!-- topic: http -->

A Jadpo app answers HTTP requests with routes. A route says which method
and URL it answers, what comes in, what goes out, and which action or query
runs. This route adds a todo:

```jadpo check project=http-first file=app.jadpo hidden
application {}
```

`domains/todos/routes/todos.jadpo`:

```jadpo check project=http-first file=domains/todos/routes/todos.jadpo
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

| Line | What it does |
|---|---|
| `use todos/types { NewTodo, TodoView }` | Brings in two types from other files of your app, shown below. |
| `use todos/actions { add_todo }` | Brings in the action the route runs. |
| `routes Todos {` | Names a group of routes. |
| `prefix: /todos` | Starts every path in the group. |
| `POST / {` | Answers `POST /todos`. |
| `authentication: RouteAuthentication.none` | Lets anyone call it. Without this line, a route needs a signed-in caller. |
| `input: NewTodo` | Reads a `NewTodo` from the JSON body, and checks it. |
| `output: TodoView` | Says what the route answers with. It answers 200 and sends the value as JSON. |
| `run: add_todo(input)` | Calls the action with what came in, and sends back what it returns. |

`NewTodo`, `TodoView` and `add_todo` are your app's own, and these are their
files:

`domains/todos/types/new_todo.jadpo`:

```jadpo check project=http-first file=domains/todos/types/new_todo.jadpo
/// What a caller sends to add a todo.
type NewTodo = Input {
    title: Text
}
```

`domains/todos/types/todo_view.jadpo`:

```jadpo check project=http-first file=domains/todos/types/todo_view.jadpo
/// A todo, as the app sends it back.
type TodoView = Output {
    title: Text
    done: Bool
}
```

`domains/todos/actions/add_todo.jadpo`:

```jadpo check project=http-first file=domains/todos/actions/add_todo.jadpo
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

```jadpo check project=http-first file=policy.jadpo
use todos

policy {
    actions: {
        todos.add_todo: [Access.public]
    }
}
```

`todos.add_todo: [Access.public]` lets anyone run the action. Most actions
don't need a line here, because they take their permission from the stored
records they reach ([Policy](09-policy.md)). `add_todo` reaches none.

`RouteAuthentication`, `Access`, `Text` and `Bool` are built into Jadpo, so
they need no `use` line. [Routes: signed in by
default](08-identity.md#routes-signed-in-by-default) covers `authentication:`.

Run `jadpo api update` once, which writes [the public API
record](#the-public-api-record), then `jadpo dev`, and send it a todo:

```sh
curl -X POST http://localhost:3000/todos \
  -H 'content-type: application/json' \
  -d '{"title": "Buy milk"}'
```

```text
{"title":"Buy milk","done":false}
```

A route holds no logic of its own. The work is in
[actions and queries](03-logic.md#functions-and-actions). When an action
fails, the HTTP status comes from the kind of failure, such as `not_found`
(404), never from the route ([Failure kinds](04-failures.md#failure-kinds)).

The topics of this page cover:

- how routes are grouped and matched: [Route groups](#route-groups) and
  [Paths and placeholders](#paths-and-placeholders);
- what a route reads and answers: [One input](#one-input) and
  [Output and status](#output-and-status);
- how long it may run: [Time limits](#time-limits);
- a connection that stays open, for messages both ways: [WebSockets](#websockets);
- what Jadpo writes for you: [Health](#health) checks,
  [Generated routes](#generated-routes), an [OpenAPI](#openapi) document
  for each API, and [The public API record](#the-public-api-record), a
  file in your project that lists each API's routes and fields, so every
  change to the API shows as a diff of that file.

## Route groups
<!-- topic: route-groups -->

Every route belongs to a route group, which has a name and a `prefix:`. Each
group has a file of its own in its domain's `routes/` folder:

```jadpo fragment
// domains/planning/routes/todos.jadpo
routes Todos {
    prefix: /todos

    GET / { ... }
    POST / { ... }
    GET /{todo_id: Todo.id} { ... }
    PATCH /{todo_id: Todo.id} { ... }
}
```

The prefix comes before every route's own path, so
`GET /{todo_id: Todo.id}` here answers `GET /todos/{todo_id}`.

The file is named after the prefix's fixed segments, joined with `_`:
`/todos` is `todos.jadpo`, and `/admin/orders` is `admin_orders.jadpo`.

A prefix may hold typed placeholders, which every route in the group can
use: `prefix: /projects/{project_id: Project.id}/todos`. That group's file is
`projects_todos.jadpo`. Two prefixes may start the same way, but the
compiler checks that every URL matches exactly one group, so a URL from a
log leads to one file.

A route starts with its method and path, `GET /path { }`, because that is how
HTTP, OpenAPI and logs name it. It is the one item in a declaration that isn't
written `name: value`.

A route is never marked `public`, the word that lets another domain use a
declaration. Who may call a route is decided by sign-in
([Routes: signed in by default](08-identity.md#routes-signed-in-by-default))
and by [policy](09-policy.md).

To see a route's full method and path, hover over it in the editor.
`jadpo routes` lists every route with its full path, file, API,
authentication and the query or action it runs.

## Paths and placeholders
<!-- topic: paths-and-placeholders -->

A placeholder reads one part of the path. You give it a name and a type where
it appears, and pass it to what the route runs by that name:

```jadpo fragment
PATCH /{todo_id: Todo.id} {
    input: PatchTodo
    output: TodoView
    run: patch_todo(todo_id, input, current_principal.user)
}
```

| Line | What it does |
|---|---|
| `PATCH /{todo_id: Todo.id} {` | Reads that part of the path as a todo's id, named `todo_id`. |
| `input: PatchTodo` | Reads the changes from the body. |
| `output: TodoView` | Answers with the changed todo. |
| `run: patch_todo(todo_id, input, current_principal.user)` | Passes the id, the changes and the signed-in user to the action. |

- A placeholder's type is a [named type](02-values-and-types.md#named-types)
  over a scalar, or an entity's id (`X.id`). It is never optional.
- The segment is decoded once and checked. A bad value is a 422, like any
  bad input.
- It is never a secret value, which would be written to access logs and
  browser history with the URL
  ([`route.secret_outside_body`](../errors/route.secret_outside_body.md);
  [Where a secret can go](19-standard-library.md#where-a-secret-can-go)).
- The methods are `GET`, `POST`, `PUT`, `PATCH` and `DELETE`. The runtime
  answers `HEAD` and `OPTIONS` itself.
- Two routes that could match the same request, such as
  `/{todo_id: Todo.id}` and `/{slug: Slug}`, are an error. A fixed segment
  wins over a placeholder, so `GET /archived` can sit beside
  `GET /{todo_id: Todo.id}`.

## One input
<!-- topic: one-input -->

Everything a client sends, apart from placeholders, is one `Input` type
([Values and types](02-values-and-types.md)), which the route names with
`input:`. The method decides where it is read from: the query string for
`GET` and `DELETE`, and the JSON body for `POST`, `PUT` and `PATCH`.

```jadpo fragment
type ListTodos = Input {
    status: TodoStatus {
        optional: true
    }
    limit: PageSize {
        default: 25
    }
    request_tag: RequestTag {
        header: "X-Request-Tag"
        optional: true
    }
}

GET / {
    input: ListTodos
    output: TodoPage
    run: todos_for_owner(input, current_principal.user)
}
```

| Line | What it does |
|---|---|
| `status: TodoStatus {` | Filled from the query string by `GET /?status=open`. `optional: true` lets a client leave it out. |
| `limit: PageSize {` | Is 25 when the request leaves it out, as `default: 25` says. |
| `header: "X-Request-Tag"` | Fills `request_tag` from this header instead of the query string. |
| `run: todos_for_owner(input, current_principal.user)` | Passes the whole input to the query, with the signed-in user. |

### The query string

A query-string field holds a single value, an enum or a list of them. To send
a list, repeat the key: `?status=open&status=done`. A nested object needs a
body. A secret value needs one too, since a query string is part of the URL
([`route.secret_outside_body`](../errors/route.secret_outside_body.md)).

### Headers

A field read from a header says so with `header:`. It holds a single value,
and each header is named once. A header field never reads a
credential (`Authorization`, cookies, `X-Jadpo-*`): those belong to
sign-in ([Sign-in and identity](08-identity.md)). Of the secret values, a
`BearerToken`, a `Jwt` and an `ApiKey` may come in a header of your own;
the rest come in the body
([`route.secret_outside_body`](../errors/route.secret_outside_body.md)).

### What is refused

- Unknown keys and fields are refused. A query string or a body that the
  route doesn't read counts as unknown input too.
- A `GET` or `DELETE` never reads a body.
- A body is at most 1 MB, and no setting changes that. A larger one
  answers 413. A file a client sends isn't a request's body to a route: it
  goes to a [slot's address](16-built-in-services.md#uploading), which holds
  it to the field's `max_size:`.
- A body is read only when it is sent as JSON (`Content-Type:
  application/json`, or another `application/…+json` type). Sent with
  another type, or with no `Content-Type` at all, it answers 400
  `invalid_request`. So a form that another site makes a browser post never
  reaches an action. A blank body is the one exception
  ([A request with no body](#a-request-with-no-body)), and a write a
  [browser session](08-identity.md#browser_session) signs in still needs
  its CSRF token.

### A request with no body

A client may send no body when nothing in it is required. Here an engineer may
close a callout with a note, or with no body at all:

```jadpo check project=close-callout file=app.jadpo hidden
application {}
```

```jadpo check project=close-callout file=domains/fieldwork/types/closing_note.jadpo hidden
/// What an engineer says about how a callout was closed.
type ClosingNote = Text {
    max_length: 500
}
```

```jadpo check project=close-callout file=domains/fieldwork/entities/callout.jadpo hidden migrate=initial
use fieldwork/types { ClosingNote }

/// A customer's callout.
entity Callout {
    id: Uuid
    closed: Bool
    note: ClosingNote?

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=close-callout file=domains/fieldwork/types/callout_view.jadpo hidden
use fieldwork/entities { Callout }

/// A callout as clients see it.
type CalloutView = Output {
    pick: [Callout.id, Callout.closed, Callout.note]
}
```

```jadpo check project=close-callout file=domains/fieldwork/actions/close_callout.jadpo
use fieldwork/entities { Callout, CalloutNotFound }
use fieldwork/types { CalloutView, ClosingNote }

/// What closing a callout may say.
type CloseCallout = Input {
    note: ClosingNote {
        optional: true
    }
}

/// Marks a callout closed, with the engineer's note when there is one.
action close_callout(
    callout_id: Callout.id,
    input: CloseCallout
) fails CalloutNotFound -> CalloutView {
    var callout: Callout = attempt Callout.update(callout_id) {
        set: {
            closed: true
            note: input.note
        }
    }
    return CalloutView {
        id: callout.id
        closed: callout.closed
        note: callout.note
    }
}
```

```jadpo check project=close-callout file=domains/fieldwork/routes/callouts.jadpo
use fieldwork/entities { Callout }
use fieldwork/types { CalloutView }
use fieldwork/actions { CloseCallout, close_callout }

/// Callouts.
routes Callouts {
    prefix: /callouts

    /// Closes a callout.
    POST /{callout_id: Callout.id}/close {
        authentication: RouteAuthentication.none
        input: CloseCallout
        output: CalloutView
        run: close_callout(callout_id, input)
    }
}
```

A client that sends nothing closes the callout with no note, as one that
sends `{}` does:

```text
POST /callouts/0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e/close HTTP/1.1
Content-Length: 0

HTTP/1.1 200 OK
content-type: application/json

{"id":"0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e","closed":true,"note":null}
```

An empty body, or one of only whitespace, reads as `{}` when each field of the
input is `optional: true`, has a `default:` or is read from a header. The
`Content-Type` doesn't matter. So you can add an optional field without
breaking a client that sends nothing, and no one has to accept the change
([Breaking changes](#breaking-changes)).

When the body must send a field, a blank body is refused as one that
can't be read: 400 `invalid_request`, "A request body is JSON, sent with
`Content-Type: application/json`." without a JSON `Content-Type`, and
"Request could not be read." with one.

### Text is normalised

Some characters, such as `é`, can be encoded in more than one way. Jadpo turns
all text in a request into one standard form, Unicode NFC, before it checks
the input's rules. So equal text compares equal, however the client encoded it
([Standard library](19-standard-library.md)). This covers the body, the path,
the query string and headers.

### Conditional headers

HTTP lets a client say "only do this if nothing has changed", by sending back
an entity tag (`ETag`) or a date. Jadpo sends neither, so it can't check such a
condition:

- **`If-Match` or `If-Unmodified-Since`** answers 412
  `precondition_failed` before anything runs, on any method. So a client that
  asked for the check never has its write go ahead without it.
- **`If-None-Match` and `If-Modified-Since`** change nothing: the route
  answers as it would without them.

The 412 comes once the route is found and its method allowed, before the
caller is signed in or the input read, as `precondition_failed` with the
message "This server sends no entity tags or dates, so the request's
condition can't hold." A path no route answers is still 404, and a method
it doesn't answer 405.

A client that must not write over someone else's change sends the
record's version in the body instead
([A change made from an old copy](06-reads-and-writes.md#a-change-made-from-an-old-copy)).

## Output and status
<!-- topic: output-and-status -->

`output:` names what the route answers with. It is an `Output` type, an object
made to be sent to clients, and must be exactly what the action returns. So
you can see what a route sends without opening its action.

A route that succeeds answers 200, unless `status:` says otherwise:

```jadpo fragment
POST / {
    input: CreateTodo
    output: TodoView
    status: SuccessStatus.created
    run: create_todo(input, current_principal.user)
}
```

`status: SuccessStatus.created` makes this route answer 201. These are the
choices:

| `status:` | HTTP | Needs |
|---|---|---|
| left out (`SuccessStatus.ok`) | 200 | `output:` |
| `SuccessStatus.created` | 201 | `output:` |
| `SuccessStatus.accepted` | 202 | `output:`; the work carries on in the background ([Background work](12-jobs-and-events.md)) |
| `SuccessStatus.no_content` | 204 | no `output:`; the action returns `Unit` |

Only the output's declared fields are sent. `IssuedToken` and `IssuedKey`,
the built-in types for an issued sign-in token and a service's key
([Sign-in and identity](08-identity.md)), are sent as the objects they are: an `id`,
`started_at` and `ends_at`.

A route never writes a failure's status. It comes from the kind of each
failure the action can produce ([Failures](04-failures.md)).

### Map layers

A route may also answer with a map layer: a `FeatureCollection<G, P>`, a
collection of shapes of geometry `G`, each with properties of type `P`
([Geospatial](20-geospatial.md)). The whole response is plain GeoJSON
(RFC 7946), so a mapping library can fetch it directly.
A `GET` gets one from a query ([Reads and writes](06-reads-and-writes.md),
"A query giving a map layer"); a route with another method gets one from
an action that builds it.

- **Only a collection, only bare.** A `List` or `Page` of layers, or a lone
  `Feature<G, P>`, is `route.output_not_output`. A mapping library takes a
  collection as its source, and nothing asks for the others.
- **What `P` may not hold** is what an `Output`'s fields may not: a caller,
  a password's hash or a secret value, however deep. `P` is an `Object`,
  which could hold any of them, so the route checks it: a layer whose
  properties hold one is `route.output_not_output` at `output:`, naming
  what and where. The same search looks inside a feature's properties
  wherever a layer appears, so an `Output` with a layer field whose
  properties hold a password's hash is refused at that field.
- **Field policy.** A layer an action returns is shown to its caller, just
  as an `Output` the action builds is. So every `return` of a
  `FeatureCollection` in an action carries only fields every caller of the
  action may read. Otherwise it is `policy.output_field_unproved` at the
  value returned ([Field restrictions](09-policy.md#field-restrictions)),
  whichever route or action calls it.
- **Sent as GeoJSON.** The response's body is the collection as
  `json.write` writes it, `{"type":"FeatureCollection","features":[...]}`.
  A route test reads it back through the same codec, so `response.output`
  is the layer the action returned.

### Sending raw bytes

A route can send a file's bytes, such as a PDF, instead of JSON. Here a land
registry keeps a scan of each deed, and sends it as a PDF:

```jadpo check project=raw-bytes file=app.jadpo hidden
application {}
```

```jadpo check project=raw-bytes file=domains/titles/types/deed_ref.jadpo hidden
/// A deed's reference.
type DeedRef = Text {
    pattern: "^D[0-9]{6}$"
}
```

```jadpo check project=raw-bytes file=domains/titles/entities/deed.jadpo hidden migrate=initial
use titles/types { DeedRef }

/// A deed the registry holds.
entity Deed {
    id: Uuid
    deed_ref: DeedRef {
        unique: true
    }
    pdf: Bytes

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=raw-bytes file=domains/titles/failures/deed_not_found.jadpo hidden
/// No deed has this reference.
type DeedNotFound = Failure {
    kind: FailureKind.not_found
    message: "No deed has this reference."
}
```

```jadpo check project=raw-bytes file=domains/titles/types/deed_scan.jadpo
/// A scan of a deed, as a PDF.
type DeedScan = Output {
    pdf: Bytes
}
```

```jadpo check project=raw-bytes file=domains/titles/queries/scan_of.jadpo
use titles/entities { Deed }
use titles/types { DeedRef, DeedScan }
use titles/failures { DeedNotFound }

/// A deed's scan.
query scan_of(deed_ref: DeedRef) fails DeedNotFound -> DeedScan {
    from: Deed
    where: Deed.deed_ref == deed_ref
    missing: DeedNotFound
}
```

```jadpo check project=raw-bytes file=domains/titles/routes/deeds.jadpo
use titles/types { DeedRef, DeedScan }
use titles/queries { scan_of }

/// Scans of deeds, by reference.
routes Deeds {
    prefix: /deeds

    /// A deed's scan, which never changes once it is made.
    GET /{deed_ref: DeedRef} {
        authentication: RouteAuthentication.none
        output: DeedScan
        sends: "application/pdf"
        cache: immutable
        run: scan_of(deed_ref)
    }
}
```

| Line | What it does |
|---|---|
| `pdf: Bytes` | The one field of the `Output`. Its bytes are the whole body, with nothing around them. |
| `missing: DeedNotFound` | What the query fails with when no deed has this reference. |
| `output: DeedScan` | Is still exactly what the query returns. |
| `sends: "application/pdf"` | Sends the bytes, not JSON, and says what kind of file they are. |
| `cache: immutable` | Lets browsers keep the answer ([Answers that never change](#answers-that-never-change)). |

In a route test, `response.output` is the `Output`, its field the bytes sent:

```jadpo check project=raw-bytes file=domains/titles/failures/deed_exists.jadpo hidden
/// A deed already has this reference.
type DeedExists = Failure {
    kind: FailureKind.conflict
    message: "A deed already has this reference."
}
```

```jadpo check project=raw-bytes file=domains/titles/actions/add_deed.jadpo hidden
use titles/entities { Deed }
use titles/failures { DeedExists }

/// Keeps a deed to read back.
action add_deed() fails DeedExists -> Deed {
    return attempt Deed.create {
        set: {
            deed_ref: "D000123"
            pdf: hash.sha256("the scan")
        }
        conflict: {
            Deed.deed_ref: DeedExists
        }
    }
}
```

```jadpo check project=raw-bytes file=domains/titles/routes/deeds.test.jadpo
use titles/entities { Deed }
use titles/types { DeedScan }
use titles/actions { add_deed }

test "a deed's scan is sent as it was kept" {
    var deed: Deed = attempt add_deed()
    var response: Response = request {
        method: HttpMethod.get
        path: "/deeds/{deed_ref}"
        params: {
            deed_ref: deed.deed_ref
        }
    }
    assert response.status == 200
    assert response.output == DeedScan {
        pdf: hash.sha256("the scan")
    }
}

test "a reference no deed has is not found" {
    var response: Response = request {
        method: HttpMethod.get
        path: "/deeds/{deed_ref}"
        params: {
            deed_ref: "D999999"
        }
    }
    assert response.status == 404
    assert response.code == "deed_not_found"
}
```

- **One field, always there.** An `Output` of any other shape is
  `route.sends_invalid`, and so is a `Bytes?` field, a `List` or `Page`, a map
  layer or an `AiStream`. A body has no room for anything else, and nothing
  to send for `none`.
- **A media type it can write in a header.** A lowercase `type/subtype`, with
  any parameters after a `;`, as in `text/csv; charset=utf-8`. JSON isn't one:
  JSON is what an `Output`'s own fields are sent as, so a route can't send a
  JSON body nothing declares. Nor is `text/event-stream`, which is what an
  `AiStream` is sent as.
- **What runs it is unchanged.** `output:` is still exactly what the route runs
  returns. A `GET` runs a query or an action the compiler proves only reads,
  and any other method an action.
- **The response.** The route's status, `Content-Type` as written,
  `Content-Length` and `X-Content-Type-Options: nosniff`, so a browser takes
  the body as what it says it is. A `HEAD` gets the same head, its length
  included, and no body.
- **Failures stay JSON.** Everything but the success answers as any route's
  does, in the failure envelope, with `Content-Type: application/json`.
- **Not with `settle:`.** That is `route.sends_invalid`: while the work carries
  on, `settle:` answers with how far it has got, which raw bytes can't say.
- **A repeat gets the same bytes.** Under an `Idempotency-Key`, a route of
  another method keeps what it sent as any route does, to the byte.
- **The field is read as any field is.** Policy and `personal:` marks apply
  whichever way it is sent: a field not every caller may read is
  `policy.output_field_unproved`, and a read of a marked field counts as one
  ([Field restrictions](09-policy.md#field-restrictions),
  [Marking personal fields](15-personal-data.md#marking-personal-fields)).
  Bodies are never logged.
- **OpenAPI** lists the success under the media type, with no schema, as
  OpenAPI 3.1 writes a binary body. `x-jadpo-sends` names the `Output` and the
  field, and `Content-Length` is one of its `headers`. Failures are listed as
  any route's are. An importer gives the operation no `output:`, since it reads
  only JSON.
- **The API record** says `sends application/pdf` under the route, and the
  `Output` keeps its entry. A route that starts or stops sending raw bytes, or
  sends another media type, breaks whoever reads it, so it needs an acceptance:
  `ApiChange.media_type_changed` ([Breaking changes](#breaking-changes)).

### Answers that never change

Browsers don't keep a route's answer unless the route says they may. Add
`cache: immutable` when the answer never changes, as a scan of a signed deed
doesn't.
The route's 200 then carries `Cache-Control: public, max-age=31536000,
immutable`, so a browser or a CDN keeps it for a year and doesn't ask again. It
goes with `sends:` or with JSON. A failure never carries the header, so a 404
for a deed not scanned yet isn't kept.

Anything else is `route.cache_invalid`:

- **Only `immutable`.** It is the one thing `cache:` says.
- **Only a `GET`.** No other method's answer can be kept.
- **Only a route anyone may call.** A public cache would hand what one caller
  was sent to anyone who asked, so a route needing a signed-in caller can't say
  it.
- **Only an answer of 200.** Any other `status:` is refused.
- **No personal data.** No erasure reaches a public cache, so what the route
  runs can't give any, directly or through what it calls, and its `output:`
  can't say it holds any. It counts as
  [the personal-data report](15-personal-data.md#where-personal-data-goes)
  counts: a field marked `personal:`, and a standard type that is personal data
  whatever holds it, such as `PhoneNumber` or `Email`, on a field with no mark as much as on its
  own ([What the compiler checks](15-personal-data.md#what-the-compiler-checks)).

OpenAPI says `x-jadpo-cache: immutable` on the operation and lists the header
on the 200, and the API record says `cache immutable` under the route, as the
record below shows. Adding it or taking it away breaks no client, so neither
needs an acceptance.

```jadpo check project=raw-bytes file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /deeds/{deed_ref: Text { pattern: "^D[0-9]{6}$" }}
    authentication none
    output DeedScan
    sends application/pdf
    status 200
    cache immutable
    fails deed_not_found

GET /openapi.json
    generated openapi
    authentication none
    status 200

output DeedScan
    pdf: Bytes

failure deed_not_found
    status 404
    message "No deed has this reference."
```

## What a route runs
<!-- topic: what-a-route-runs -->

`run:` calls one action, or, for a `GET`, usually a query:

```jadpo fragment
GET /{todo_id: Todo.id} {
    output: TodoView
    run: todo_view(todo_id)
}

POST /{todo_id: Todo.id}/complete {
    output: TodoView
    run: complete_todo(todo_id)
}
```

`todo_view` is a query, in its domain's `queries/` folder, and `complete_todo`
an action, in `actions/`. The placeholder `todo_id` is passed as an ordinary
argument, and so are `input` and the caller when a route needs them.

A `GET` can never write, as HTTP promises. So it calls a query, or an action
that only reads. Your own domain's actions and queries
are called by their names. Another domain's `public` ones are called
through that domain's name, as in `billing.charge(order)`
([Project layout and modules](01-project-layout-and-modules.md)). A route
can't hold an action of its own written inline.

### A `GET` that runs an action

Sometimes a `GET` has to do more than read: work a value out, raise more than
one failure or ask a model. Then it runs an action, as long as the compiler
can prove the action only reads. That means the action writes nothing, sends
no email and makes no call that changes something at a provider. The same goes
for every action it calls.

Here `GET /tanks/{tank_id}/left` works out whether a tank has room left. It
can fail two ways, so it answers 404 for a tank that isn't there and 422 for a
reading past the tank's end:

```jadpo check project=get-action file=app.jadpo hidden
application {}
```

```jadpo check project=get-action file=domains/storage/types/notches.jadpo hidden
type Notches = Int {
    min: 0
    max: 1000000
}
```

```jadpo check project=get-action file=domains/storage/entities/tank.jadpo hidden migrate=initial
use storage/types { Notches }

entity Tank {
    id: Uuid
    notches: Notches

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=get-action file=domains/storage/types/left_asked.jadpo hidden
use storage/types { Notches }

type LeftAsked = Input {
    used: Notches
}
```

```jadpo check project=get-action file=domains/storage/types/left_view.jadpo hidden
type LeftView = Output {
    has_room: Bool
}
```

```jadpo check project=get-action file=domains/storage/failures/past_the_end.jadpo hidden
type PastTheEnd = Failure {
    kind: FailureKind.rejected
    message: "That reading is past the end of the tank."
}
```

```jadpo check project=get-action file=domains/storage/actions/room_left.jadpo
use storage/entities { Tank, TankNotFound }
use storage/types { LeftAsked, LeftView }
use storage/failures { PastTheEnd }

action room_left(tank_id: Tank.id, asked: LeftAsked) fails TankNotFound, PastTheEnd -> LeftView {
    var tank: Tank = attempt Tank.get(tank_id)
    if (asked.used > tank.notches) {
        reject PastTheEnd {}
    }
    return LeftView {
        has_room: asked.used < tank.notches
    }
}
```

```jadpo check project=get-action file=domains/storage/routes/tanks.jadpo
use storage/entities { Tank }
use storage/types { LeftAsked, LeftView }
use storage/actions { room_left }

routes Tanks {
    prefix: /tanks

    GET /{tank_id: Tank.id}/left {
        authentication: RouteAuthentication.none
        input: LeftAsked
        output: LeftView
        run: room_left(tank_id, input)
    }
}
```

`Tank.get` reads the tank, `reject PastTheEnd {}` ends the action with a
failure, and the rest works out the answer. None of it writes, so the `GET`
may run it.

```jadpo check project=get-action file=domains/storage/fixtures/a_tank.jadpo hidden
use storage/entities { Tank }

fixture a_tank() -> Tank {
    return Tank.create {
        set: {
            notches: 10
        }
    }
}
```

```jadpo check project=get-action file=domains/storage/routes/tanks.test.jadpo hidden
use storage/entities { Tank }
use storage/types { LeftAsked, LeftView }
use storage/fixtures { a_tank }

test "a tank says what is left" {
    var tank: Tank = a_tank()
    var response: Response = request {
        method: HttpMethod.get
        path: "/tanks/{tank_id}/left"
        params: {
            tank_id: tank.id
        }
        input: LeftAsked {
            used: 4
        }
    }
    assert response.status == 200
    assert response.output == LeftView {
        has_room: true
    }
}

test "a reading past the end is rejected" {
    var tank: Tank = a_tank()
    var response: Response = request {
        method: HttpMethod.get
        path: "/tanks/{tank_id}/left"
        params: {
            tank_id: tank.id
        }
        input: LeftAsked {
            used: 11
        }
    }
    assert response.status == 422
    assert response.code == "past_the_end"
}

test "a tank that isn't there is not found" {
    var response: Response = request {
        method: HttpMethod.get
        path: "/tanks/{tank_id}/left"
        params: {
            tank_id: "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e"
        }
        input: LeftAsked {
            used: 1
        }
    }
    assert response.status == 404
    assert response.code == "tank_not_found"
}
```

A `GET` may emit an event, so a read can be counted. Here showing a dish
emits `DishShown`, and a subscriber notes when it was last shown:

```jadpo check project=get-emits file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=get-emits file=domains/menu/types/dish_title.jadpo hidden
type DishTitle = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=get-emits file=domains/menu/entities/dish.jadpo hidden
use menu/types { DishTitle }

/// A dish on the menu.
entity Dish {
    id: Uuid
    title: DishTitle
    last_shown_at: Instant?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=get-emits file=domains/menu/types/dish_card.jadpo hidden
use menu/types { DishTitle }

type DishCard = Output {
    title: DishTitle
}
```

```jadpo check project=get-emits file=domains/menu/events/dish_shown.jadpo
use menu/entities { Dish }

/// Someone was shown a dish.
type DishShown = Event {
    dish_id: Dish.id
}
```

```jadpo check project=get-emits file=domains/menu/events/events.jadpo_record hidden
// Generated by Jadpo from the events of domain menu; update it with `jadpo records update`, never by hand.
record events 1

event DishShown
    dish_id: Uuid
```

```jadpo check project=get-emits file=domains/menu/actions/show_dish.jadpo
use menu/entities { Dish, DishNotFound }
use menu/types { DishCard }
use menu/events { DishShown }

/// Shows a dish, and says it was shown.
action show_dish(dish_id: Dish.id) fails DishNotFound -> DishCard {
    var dish: Dish = attempt Dish.get(dish_id)
    emit DishShown {
        dish_id: dish.id
    }
    return DishCard {
        title: dish.title
    }
}
```

```jadpo check project=get-emits file=domains/menu/actions/note_shown.jadpo hidden
use menu/entities { Dish, DishNotFound }

/// Notes when a dish was last shown.
action note_shown(dish_id: Dish.id) fails DishNotFound -> Unit {
    attempt Dish.update(dish_id) {
        set: {
            last_shown_at: clock.now
        }
    }
}
```

```jadpo check project=get-emits file=domains/menu/subscribers/note_each_showing.jadpo hidden migrate=initial
use menu/actions { note_shown }
use menu/events { DishShown }

/// Notes each showing of a dish.
subscriber note_each_showing {
    on: DishShown
    run: note_shown(event.dish_id)
}
```

```jadpo check project=get-emits file=domains/menu/routes/dishes.jadpo
use menu/entities { Dish }
use menu/types { DishCard }
use menu/actions { show_dish }

routes Dishes {
    prefix: /dishes

    GET /{dish_id: Dish.id} {
        authentication: RouteAuthentication.none
        output: DishCard
        run: show_dish(dish_id)
    }
}
```

```jadpo check project=get-emits file=domains/menu/actions/add_dish.jadpo hidden
use menu/entities { Dish }

/// Puts a dish on the menu.
action add_dish() -> Dish {
    return Dish.create {
        set: {
            title: "Leek tart"
            last_shown_at: none
        }
    }
}
```

```jadpo check project=get-emits file=domains/menu/routes/dishes.test.jadpo hidden
use menu/entities { Dish }
use menu/actions { add_dish }

test "showing a dish is counted by its subscriber" {
    clock: "2026-11-07T12:00:00Z"
    var dish: Dish = add_dish()
    var response: Response = request {
        method: HttpMethod.get
        path: "/dishes/{dish_id}"
        params: {
            dish_id: dish.id
        }
    }
    assert response.status == 200
    var after_showing: Dish = attempt Dish.get(dish.id)
    assert after_showing.last_shown_at == "2026-11-07T12:00:00Z"
}
```

What the proof counts:

| It does | So |
|---|---|
| Works a value out, calls a function, raises any failure | Read-only |
| Reads with `get`, `history` or a query; `sessions.tokens`, `<Service>.keys`, `batches.status` | Read-only |
| Calls a provider's operation that changes nothing: `changes: false`, or a `GET` operation that doesn't say | Read-only |
| Asks a model: `ai.embed`, `ai.embed_all`, `ai.generate`, `ai.stream` ([Generating changes nothing at the provider](21-ai.md)) | Read-only |
| A store's `read` | Read-only |
| `create`, `update`, `delete`, a counter, a transition, `erase` or `export` | Not read-only |
| `sessions.start`, `sessions.end`, issuing or revoking a token or a key, a magic link's request or redemption | Not read-only |
| Starting or cancelling a run (`batches.each`, `batches.cancel`, a file helper) | Not read-only: each keeps a row |
| `emit` of an event | Read-only: the event is kept in a transaction of its own, after the action's reads, so a subscriber can count a read |
| `emit` of an email | Not read-only: an email is sent |
| A provider's operation with `changes: true`, even an idempotent one, or a store's `put` | Not read-only |
| Calls another action, a package's among them | Whatever that action does |

Anything the action might do counts, so one write in one branch of an `if` is
enough to stop a `GET` running it. A function needs no looking into, since a
function can't do any of these. Anything else makes the route `route.run_kind`,
whose message names what the action does and where, following the calls.

What Jadpo keeps for itself is not the action's doing, and a `GET` that
calls a model or a provider may still cause it: a model's use is counted
against `ai: { limits: }` ([Budgets](21-ai.md)), and a provider's circuit
breaker and the rate limits count their own. Each is done in a statement of
its own, or in memory, never in the action's transaction. Signing a caller
in reads and changes nothing. A `GET` keeps no `Idempotency-Key`, so a model
or a provider that changes nothing is sent none of the keys derived from
one. Reads leave no record: the audit trail only records changes, and the
[access records](15-personal-data.md#access-records) are log events, so
they go in no statement at all.

The runtime enforces the same rule as the compiler, for a query or an action.
Its transaction is begun `READ ONLY`, so PostgreSQL itself refuses a write.
The events it emits are kept in a transaction of their own once its body
succeeds, as a model's use is counted, and delivered as any action's are;
a body that fails keeps none. Asking to write, to send an email or to make
a changing call answers 500 `internal_fault` and keeps nothing. Code that
passes `jadpo check` never gets there, so reaching it is a bug in Jadpo.

`HEAD` runs the same action and
sends the same head with no body, so a `HEAD` of a route that calls a model
calls the model. Its input is its query string, there is no `settle:` to set,
since nothing was set off, and browsers and caches may repeat it. A `GET`
calling a model costs money each time it's repeated: `ai: { limits: }` caps
that, and a route that should not be open to the world says who may call it,
as any route does.

A `HEAD` keeps none of the events its action emits: it serves nothing, so
a count of what a `GET` serves, such as a download count, counts only the
`GET`s. A `HEAD` of `/dishes/{dish_id}` above runs `show_dish` and sends
its head, and `note_each_showing` notes nothing.

### Listing tokens and keys

A `GET` can also list a user's sign-in tokens or a service's keys, which Jadpo
keeps for you.
`sessions.tokens(user_id)` lists the tokens a user holds, and
`<Service>.keys(service_id)` the keys a service holds
([Service credentials](08-identity.md#service-credentials)). They read the
tokens and keys the runtime keeps, so a route lists them without an action
that copies each one into an `Output`.

The route passes the holder's `id`, from a placeholder or from
`current_principal`. Its `output:` is the `List<IssuedToken>` or
`List<IssuedKey>` the listing returns, exactly as for a named query:

```jadpo fragment
GET /devices {
    output: List<IssuedToken>
    run: sessions.tokens(current_principal.user.id)
}
```

## Time limits
<!-- topic: time-limits -->

Every route has a deadline, since a request that hangs holds a database
connection. It is 10 seconds unless `deadline:` sets another, and never more
than 60:

```jadpo fragment
POST /import {
    input: ImportTodos
    output: ImportResult
    deadline: 30s
    run: import_todos(input)
}
```

When the deadline passes, the runtime starts no new work, commits nothing
and answers 504 `deadline_exceeded`. A server also has PostgreSQL stop the
statement the route was waiting for, so a slow one doesn't work on for
nobody, holding its locks.

A long calculation is stopped too. The runtime checks the deadline as the work
runs, every 4,096 calls, loop turns and inline-function calls, and a body that
finishes past it commits nothing. Each time an action's loop checks, it lets
other requests run.

The deadline also covers calls to outside services, which have their own
shorter timeouts. Each call's `timeout:` times its attempts, summed along
the longest way through the route's action, must fit within the deadline,
or it is `route.calls_past_deadline`
([Calling](11-integrations.md#calling)).

Longer work answers `status: SuccessStatus.accepted` and carries on in a
subscriber, code that runs when an event is delivered
([Subscribers](12-jobs-and-events.md#subscribers)). Or the route waits for
it with `settle:` ([Waiting for follow-on work](#waiting-for-follow-on-work)).

## Waiting for follow-on work
<!-- topic: waiting-for-follow-on-work -->

An action often leaves some work for later, such as a second call to a
provider. It emits an event, and a subscriber does the work when the event is
delivered ([Subscribers](12-jobs-and-events.md#subscribers)). The route
usually answers without waiting for that. To wait for the finished result, add
`settle:`:

```jadpo fragment
POST /orders {
    input: PlaceOrder
    output: OrderView
    status: SuccessStatus.created
    run: place_order(input, current_principal.user)
    settle: {
        answer: order_view(result.id)
        within: 5s
    }
}
```

| Line | What it does |
|---|---|
| `run: place_order(input, current_principal.user)` | Places the order, as in any route. |
| `settle: {` | Then waits for the work the action set off. |
| `within: 5s` | Waits 5 seconds at most, counted from when the request came in. |
| `answer: order_view(result.id)` | A query that gives the answer. `result` is what the action returned. |
| `status: SuccessStatus.created` | Answers 201 if the work finished. If the time ran out first, it answers 202. |

The body is an `OrderView` either way.

### What the route waits for

After the action commits, the runtime delivers its events at once, while the
request waits. Then it delivers the events their subscribers emit, and so on.
They run in the request's own invocation, each delivery as any is
delivered
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)),
as the system limited to its event's tenant
([Policy and background work](09-policy.md#policy-and-background-work)). The request's caller is
given back before the answer runs.

The work has settled when every one of those deliveries has succeeded,
failed for good, or been parked as `outcome_unknown`. That covers a failure
that isn't retried, a defect (a bug in the code, such as an `Int`
overflow), a subscriber the build no longer has, and an event 16 deep in a
chain of events (`event_chain_limit`), so a loop of events settles too.

Some work can't be waited for:

- A delivery left to retry after a pause (`unavailable`, `rate_limited`,
  or a store that couldn't be reached) hasn't settled, so the route stops
  waiting at once and answers 202.
- So does a delivery the request couldn't claim.
- So does a batch run the action started. A batch is long work no route
  waits on, so a route whose action starts one answers 202
  ([Batches](12-jobs-and-events.md#batches)).

Waiting stops at the first of these. The rest is left for after the
response, and a retry is left to the outbox's sweep, the runtime's regular
pass over deliveries that are due
([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)).

### The answer

Then the route runs `answer:`. It is a named query, given `result` (what
the action returned) or fields read through it, and nothing else; the
query reads who is asking through its policy. It runs as the request's
caller and under the query's policy, as a `GET` running it would. The route
answers with its result and the route's `status:`.

If `within:` passes first, the route runs the same query and answers `202`. So
the client knows from the status whether the work finished. Unfinished work
carries on in the background, exactly as it would without `settle:`.

The query's failures are the route's too, beside the action's, in OpenAPI
and the record. A query that fails, through its `missing:` say, answers
with that failure, though the action committed.

### Rules

- With `settle:`, `output:` is the query's result type, not the action's.
- `within:` counts from when the request came in, as `deadline:` does. It
  must be shorter than the deadline, leaving the answer time to run, or it
  is `route.settle_invalid`. The answer isn't held to the deadline, because
  the action has already committed, so waiting never ends in a 504.
- When `within:` passes, the subscriber's action that is running is
  dropped and nothing it did is kept. Its delivery goes back to `pending`,
  due at once, and that attempt isn't counted. Only its body is cut short,
  never its commit, and the delivery's own statements are never cut short,
  so a claim is never left in doubt.
- `settle:` goes only on a route that runs an action and answers
  `SuccessStatus.ok` or `.created`, or it is `route.settle_invalid`. A
  `GET` sets off nothing to wait for, `.accepted` would make both answers
  202, and `.no_content` sends no answer.
- Only work this action set off is waited for, never other requests' work
  or published copies of events
  ([Where events travel](12-jobs-and-events.md#where-events-travel)).

### Repeats, OpenAPI and tests

- A repeat with the same `Idempotency-Key`
  ([Idempotent writes](#idempotent-writes)) runs the answer query again,
  rather than replaying a stored body, so it shows how far the work has
  got. The key keeps the query's arguments, each written by its
  parameter's codec. A repeat answers 202 until the work is known to have
  settled, and the route's status after that. So a process that stops
  between the commit and the answer never has a repeat say the work
  finished.
- OpenAPI lists the route's status, "once the work it set off has
  settled", and 202, each sending the query's result, and says a repeat
  runs the answer again. The API record adds a `settle within <duration>`
  line to the route.
- A route test's request waits in the same way. A test host's timers never
  go off, so `within:` never passes in a test, and a follow-on left to
  retry gives 202.

## Streaming a model's answer
<!-- topic: streaming-a-model-s-answer -->

A route can send a model's answer piece by piece, as the model writes it. The
action returns an `AiStream`, the text it asks a model for with `ai.stream`
([Streaming from a model](21-ai.md#streaming-from-a-model)). The route sends it
as server-sent events (`text/event-stream`), as OpenAI's and Anthropic's APIs
do. The answer only goes one way, so this needs no [WebSocket](#websockets).

```jadpo check project=ai-stream file=app.jadpo hidden
application {
    connections: {
        local_model: {
            driver: Driver.openai_compatible
            url: config.model_url
        }
    }
    ai: {
        connection: local_model
        models: {
            default: config.drafting_model
        }
        limits: {
            per_day: {
                tokens: 2000000
            }
        }
    }
}
```

```jadpo check project=ai-stream file=config.jadpo hidden migrate=initial
config {
    drafting_model: ModelId {
        default: "meta-llama/Llama-3.1-8B-Instruct"
    }
    model_url: Url {
        default: "http://localhost:8000/v1"
    }
}
```

```jadpo check project=ai-stream file=policy.jadpo hidden
use support

policy {
    actions: {
        support.stream_answer: [Access.public]
    }
}
```

```jadpo check project=ai-stream file=domains/support/types/customer_question.jadpo hidden
/// What a customer asked the help desk.
type CustomerQuestion = Text {
    max_length: 2000
}
```

```jadpo check project=ai-stream file=domains/support/types/asked.jadpo hidden
use support/types { CustomerQuestion }

/// A customer's question, as the help desk sends it.
type Asked = Input {
    customer_question: CustomerQuestion
}
```

```jadpo check project=ai-stream file=domains/support/failures/assistant_unavailable.jadpo hidden
/// The assistant can't answer now; a person will reply.
type AssistantUnavailable = Failure {
    kind: FailureKind.unavailable
    message: "The assistant can't answer now; a person will reply."
}
```

```jadpo check project=ai-stream file=domains/support/prompts/answer_question.jadpo hidden
use support/types { CustomerQuestion }

/// Answers a customer's question.
type AnswerQuestion = Prompt {
    question: CustomerQuestion
}
```

```jadpo check project=ai-stream file=domains/support/prompts/answer_question.prompt hidden
# Instructions

You answer questions from customers of an online bakery.

# Request

{question}
```

The action asks for the stream. As with any outside call, it maps each way
the call can fail before its first piece to one of its own failures:

```jadpo check project=ai-stream file=domains/support/actions/stream_answer.jadpo
use support/types { Asked }
use support/failures { AssistantUnavailable }
use support/prompts { AnswerQuestion }

/// Streams an answer to a customer's question as it is written.
action stream_answer(asked: Asked) fails AssistantUnavailable -> AiStream {
    return attempt ai.stream(
        AnswerQuestion {
            question: asked.customer_question
        },
        max_output: 600,
        timeout: 8s
    ) {
        refused: AssistantUnavailable
        timed_out: AssistantUnavailable
        over_budget: AssistantUnavailable
        too_long: AssistantUnavailable
    }
}
```

| Line | What it does |
|---|---|
| `action stream_answer(asked: Asked) fails AssistantUnavailable -> AiStream {` | Takes the question, and gives a stream. |
| `AnswerQuestion {` | The app's own prompt, given the customer's question. |
| `max_output: 600` | Stops the answer at this many tokens. |
| `timeout: 8s` | Stops waiting after 8 seconds. |
| `refused: AssistantUnavailable` | Says which failure to give when the model refuses. The three lines after it do the same for the other ways the call can fail. |

The route names `output: AiStream`, exactly what the action returns:

```jadpo check project=ai-stream file=domains/support/routes/help_desk.jadpo
use support/types { Asked }
use support/actions { stream_answer }

/// Customers' questions.
routes HelpDesk {
    prefix: /help_desk

    /// Streams the assistant's reply as it is written.
    POST / {
        authentication: RouteAuthentication.none
        input: Asked
        output: AiStream
        run: stream_answer(input)
    }
}
```

What a client reads, once the first piece has come:

```text
HTTP/1.1 200 OK
content-type: text/event-stream
cache-control: no-store
x-request-id: req_0b1e…

event: piece
data: {"text":"Our sourdough is "}

event: piece
data: {"text":"baked beside sesame."}

event: done
data: {}

```

A stream that stopped part-way ends like this:

```text
event: piece
data: {"text":"Our sourdough is "}

event: error
data: {"error":{"code":"unavailable","message":"A dependency is temporarily unavailable.","request_id":"req_0b1e…"}}

```

| Event | Data | When |
|---|---|---|
| `piece` | `{"text": "..."}`: the next part of the answer, as the model sent it | As each part comes; none for an empty answer |
| `done` | `{}` | The answer is whole; the last event |
| `error` | The failure envelope ([Failures](04-failures.md)), with `unavailable`, or `internal_fault` for a defect | The answer stopped before it was whole; the last event |

### Before and after the first piece

- **Before the first piece** nothing has been sent, so the route answers
  as any other does. A failure the action's `attempt` mapped from
  `ai.stream`'s `refused`, `timed_out`, `over_budget` or `too_long`
  answers with its envelope and its kind's status, and the deadline
  passing answers 504. The action has committed by the time the first
  piece goes out.
- **After it**, the 200 has been sent, so whatever stops the answer
  part-way ends the stream with an `error` event, `unavailable`. That
  covers the model declining to go on, a cut-off at `max_output:`, the
  call's `timeout:` or the route's deadline passing, and the provider's
  connection breaking or sending something that isn't a chat completion.
  The app's mapping can't run then, and the client only needs to know the
  answer is incomplete, so the code and its wording are the runtime's own.
- **Every stream ends** with exactly one `done` or `error`, and then the
  response ends.

### The events

- **Each event** is an `event:` line, one `data:` line of compact JSON and
  a blank line, in UTF-8. The JSON escapes the text's newlines, so they
  never split an event. A piece is what the provider sent, never cut or
  joined, and empty ones are left out.
- **No resuming.** A model's answer can't be asked for again from where it
  stopped, so events carry no `id:`, the server sends no `retry:` and
  `Last-Event-ID` isn't read. A client that loses a stream sends the
  request again.
- **Never a `GET`.** Only an action asks a model, so a streaming route is
  never a `GET`. A browser's `EventSource` only sends `GET` and reconnects
  by itself, so it can't call one. A client reads the stream with `fetch`
  and a stream reader, as it reads OpenAI's and Anthropic's.

### Time, and a client that goes away

- **Time.** The stream is held to whichever comes first: the call's
  `timeout:`, counted from when the action asked, or the route's deadline,
  counted from when the request was matched. Past it, the stream ends with
  `error`.
- **Its timeout inside the deadline.** The check that each `timeout:` an
  action reaches leaves room inside its route's deadline
  ([Time limits](#time-limits)) counts a stream once, since it asks once.
  A stream's timeout is 25 seconds by default, so a streaming route sets
  its own `deadline:`.
- **A client that goes away** stops the stream. The runtime stops reading
  the model's answer and closes its connection to the provider at once, so
  nothing more is spent. What the action committed stays committed. This
  holds on every host: natively, the body is chunked and fed as each event
  is read; on Workers, it is a `ReadableStream` pulled as the client
  reads, and a client that goes away ends the request, which ends the
  model's call with it.

### Status, repeats, OpenAPI and the record

- **It answers 200 and waits for nothing.** A streaming route takes no
  other `status:` and no `settle:` (`route.stream_invalid`).
- **A stream is never kept for a repeat.** An `Idempotency-Key` keeps a
  repeat from running alongside the first until its action has committed.
  A repeat after the stream has started runs again, as for a response that
  starts a session (`keeps: request` in `x-jadpo-idempotency`, see
  [OpenAPI](#openapi)).
- **OpenAPI** lists the 200 as `text/event-stream`, its schema a string,
  described with its events. Each event's data schema is in
  `x-jadpo-stream` (`events: { piece:, done:, error: }`), since plain
  OpenAPI 3.1 has no field for it. The failures before the first piece are
  listed as any route's are.
- **The API record** writes the route's output as
  `output AiStream (server-sent events)`:

```jadpo check project=ai-stream file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

POST /help_desk
    authentication none
    input Asked (body)
    output AiStream (server-sent events)
    status 200
    fails assistant_unavailable

GET /openapi.json
    generated openapi
    authentication none
    status 200

input Asked
    customer_question: Text { max_length: 2000 }

failure assistant_unavailable
    status 503
    message "The assistant can't answer now; a person will reply."
```

### In a route test

In a route test, a streaming route's `Response` has `pieces`, the text of
each `piece` event in order, in place of `output`. Its `code` is the
`error` event's code when one ended the stream, and `none` after `done`.
Its status is 200 once the first piece came. The `ai` fake cuts a scripted
text into pieces of a few words, and `partial("...", <condition>)` scripts
a stream that stops part-way ([Testing AI calls](21-ai.md#testing-ai-calls)):

```jadpo check project=ai-stream file=domains/support/routes/help_desk.test.jadpo
use support/types { Asked }

test "a reply comes piece by piece" {
    fakes: {
        ai.answer_question: ["Our sourdough is baked beside sesame."]
    }
    var response: Response = request {
        method: HttpMethod.post
        path: "/help_desk"
        input: Asked {
            customer_question: "Does your sourdough contain sesame?"
        }
    }
    assert response.status == 200
    assert response.pieces == ["Our sourdough is ", "baked beside sesame."]
    assert response.code == none
}

test "a failure after the first piece arrives as an error event" {
    fakes: {
        ai.answer_question: [partial("Our sourdough is baked", timed_out)]
    }
    var response: Response = request {
        method: HttpMethod.post
        path: "/help_desk"
        input: Asked {
            customer_question: "Does your sourdough contain sesame?"
        }
    }
    assert response.status == 200
    assert response.pieces == ["Our sourdough is ", "baked"]
    assert response.code == "unavailable"
}

test "a refusal before the first piece is the desk's own failure" {
    fakes: {
        ai.answer_question: [refused]
    }
    var response: Response = request {
        method: HttpMethod.post
        path: "/help_desk"
        input: Asked {
            customer_question: "Help me pick a lock"
        }
    }
    assert response.status == 503
    assert response.code == "assistant_unavailable"
}
```

## WebSockets
<!-- topic: websockets -->

A WebSocket is a connection a client keeps open, so the app and the client
can each send a message at any time. Use one for devices and screens that must
hear about a change as it happens. For a single answer use an ordinary route,
and for a model's answer [a stream](#streaming-a-models-answer).

Here each lamp keeps a socket open. It reports its state, hears the commands
the app sends it, and is marked online while the socket is open.

`domains/devices/routes/lamps.jadpo`:

```jadpo check project=lamp-commands file=domains/devices/routes/lamps.jadpo
use devices/entities { Lamp }
use devices/types { LampReport }
use devices/actions { mark_offline, mark_online, record_report }
use devices/channels { LampCommands }

/// Each lamp's live connection.
routes Lamps {
    prefix: /lamps

    /// A lamp reports its state, and hears the commands sent to it.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        output: Unit
        subscribe: LampCommands(lamp)
        run: record_report(lamp, input)
        opened: mark_online(lamp, socket_id)
        closed: mark_offline(lamp, socket_id)
    }
}
```

| Line | What it does |
|---|---|
| `WEBSOCKET /{lamp: Lamp.id}/live {` | Answers a WebSocket at `/lamps/{lamp}/live`, where `lamp` is the lamp's id. |
| `input: LampReport` | What each message from the lamp holds. |
| `subscribe: LampCommands(lamp)` | Sends the lamp every message the app puts on the channel `LampCommands` for this lamp. |
| `run: record_report(lamp, input)` | Runs this action for each message from the lamp. |
| `opened: mark_online(lamp, socket_id)` | Runs once, when the socket opens. |
| `closed: mark_offline(lamp, socket_id)` | Runs once, when the socket ends. |

A [channel](12-jobs-and-events.md#channels) is a named stream of messages from
the app. This one has a stream for each lamp:

`domains/devices/channels/lamp_commands.jadpo`:

```jadpo check project=lamp-commands file=domains/devices/channels/lamp_commands.jadpo
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
```

`key:` tells the streams apart, and `message:` is what each message holds. An
action sends one with `LampCommands.send`:

`domains/devices/actions/switch_lamp.jadpo`:

```jadpo check project=lamp-commands file=domains/devices/actions/switch_lamp.jadpo
use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand }
use devices/channels { LampCommands }

/// Turns a lamp on or off, and tells the lamp.
action switch_lamp(lamp_id: Lamp.id, next_state: LampCommand) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            wanted_on: next_state.on
        }
    }
    LampCommands.send(lamp.id, next_state)
}
```

The last line sends `next_state` to every socket open for that lamp, once the
action's change commits. The other two actions keep track of whether the lamp
is connected:

`domains/devices/actions/mark_online.jadpo`:

```jadpo check project=lamp-commands file=domains/devices/actions/mark_online.jadpo
use devices/entities { Lamp, LampNotFound }

/// Marks a lamp connected, through the socket it just opened.
action mark_online(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            online: true
            socket_id: socket_id
            reported_at: clock.now
        }
    }
}
```

`domains/devices/actions/mark_offline.jadpo`:

```jadpo check project=lamp-commands file=domains/devices/actions/mark_offline.jadpo
use devices/entities { Lamp, LampNotFound }

/// Marks a lamp gone, unless it has opened a newer socket since.
action mark_offline(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.get(lamp_id)
    if (lamp.socket_id == socket_id) {
        attempt Lamp.update(lamp.id) {
            set: {
                online: false
            }
        }
    }
}
```

```jadpo check project=lamp-commands file=app.jadpo hidden
use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
```

```jadpo check project=lamp-commands file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=lamp-commands file=domains/devices/types/hub_name.jadpo hidden
/// What a hub is called.
type HubName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=lamp-commands file=domains/devices/entities/hub.jadpo hidden
use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=lamp-commands file=domains/devices/entities/lamp.jadpo hidden
use devices/entities { Hub }

/// A lamp: whether it should be on, and whether it is connected.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    wanted_on: Bool
    online: Bool
    socket_id: SocketId?
    reported_at: Instant

    policy: {
        create: [hub_id]
        read: [hub_id]
        update: [hub_id]
    }
}
```

```jadpo check project=lamp-commands file=domains/devices/types/lamp_report.jadpo hidden
/// What a lamp reports.
type LampReport = Input {
    on: Bool
}
```

```jadpo check project=lamp-commands file=domains/devices/types/lamp_command.jadpo hidden
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

```jadpo check project=lamp-commands file=domains/devices/actions/record_report.jadpo hidden migrate=initial
use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport }

/// Keeps when a lamp last reported.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            online: true
            reported_at: clock.now
        }
    }
}
```

`mark_offline` changes the lamp only when `lamp.socket_id == socket_id`, so an
old socket that ends late can't mark a lamp that has reconnected as gone.

`Lamp` is an entity of your app's own, with `wanted_on: Bool`, `online: Bool`,
`socket_id: SocketId?` and `reported_at: Instant`, which `record_report` sets.
`LampReport` is an `Input` and `LampCommand` an `Output`. Any route, schedule
or subscriber can run `switch_lamp`.

### What a WebSocket route holds

- **`input:`** is the type of each message from the client, an `Input`,
  checked as a request's body is, as on a `POST`. A route the client only
  listens on, such as a household's panel, leaves it out, and then takes
  no `output:` or `run:`
  ([A channel for each tenant](12-jobs-and-events.md#a-channel-for-each-tenant)).
- **`output:`** is the type of the reply to each message, an `Output`, or
  `Unit` for none, as on a `POST`; what `run:` returns must match it
  (`route.output_mismatch`).
- **`run:`** names the action that runs for each message, as a `POST`'s
  does, with `input` the message and the path's placeholders. It runs with
  the caller signed in at the upgrade as `current_principal`, under its
  own policy, in a transaction of its own. Its result is sent back to the
  client as the message's reply, of the route's `output:` type.
- **`subscribe:`** names the channel whose messages go to the client, and
  its key, from a placeholder or the caller (`LampCommands(lamp)`). A
  socket subscribes to one channel and one key, fixed when it opens.
- **`opened:`** and **`closed:`** each name an action, run once as the
  socket opens and once as it ends
  ([When a socket opens and closes](#when-a-socket-opens-and-closes)). Both are
  optional.
- **`authentication:`**, `rate_limit:` and the route group's `api:` work as
  on any route.

Each of these is `route.websocket_invalid`:

- a route with neither `input:` nor `subscribe:`;
- an `input:` that isn't an `Input`, or that has no `output:` beside it;
- a `run:`, an `opened:` or a `closed:` that isn't an action;
- a `subscribe:` naming anything but a channel;
- an `opened:` or `closed:` that takes `input`, or an `opened:` that takes
  `close`.

A `WEBSOCKET` and a `GET` on the same path are `route.path_overlap`, since the
upgrade is a `GET`.

### Opening the socket

A client opens the socket with a `GET` asking to upgrade, as the
WebSocket standard (RFC 6455) says. Jadpo checks it first, as it checks any
request:

- **Sign-in.** The caller signs in as for any route
  ([Routes: signed in by default](08-identity.md#routes-signed-in-by-default)).
  A device usually signs in as a [service](08-identity.md#services), with a
  service key or an OAuth client credentials token in its `Authorization`
  header. A web page signs in with its browser session's cookie. Then its
  `Origin` must be the session's `origin:` or one its API lists in
  `allowed_origins:`, so another site can't open a socket in the person's name.
  A credential is never read from the URL or from `Sec-WebSocket-Protocol`.
- **Who may subscribe.** Policy decides whether the caller may hear the
  channel at that key ([Channels](12-jobs-and-events.md#channels)).
- **Limits.** The upgrade counts against the caller's rate limit as one
  request.

A refusal answers as an ordinary route does, with its failure envelope and
status (401, 403, 404, 429), and opens nothing. A plain `GET` to the path
answers 426 `upgrade_required`. Once it is open, the socket answers 101
and stays open until one side closes it.

### When a socket opens and closes

`opened:` and `closed:` let an app keep track of which clients are connected,
such as a lamp's `online` field. Each names an action, which can be given:

- **the path's placeholders;**
- **`socket_id`,** the socket's own id, which no other socket has. Its type is
  the built-in `SocketId`, a version 7 UUID. An entity keeps one as
  `SocketId?`, in a `uuid` column;
- **`close`,** in `closed:` only: a built-in `SocketClose`, which says why the
  socket ended. Its `code` is the close code, an `Int`. Its `reason` is a
  `Text`: Jadpo's reason from [the table](#closing) when Jadpo closed the
  socket, the client's own when the client did, and empty when the connection
  dropped (code 1006).

Each runs as `run:` does: with the caller signed in at the upgrade as
`current_principal`, under its own policy, in a transaction of its own.

- **`opened:`** runs once the socket is upgraded, before any message is
  read; messages wait until it commits. If it fails, Jadpo closes the
  socket with 1011 `open_failed`.
- **`closed:`** runs once the socket ends, for any reason in [the
  table](#closing) or a dropped connection. It waits for the last message's
  action to finish. It runs as the caller who opened the socket, even when
  their credential has lapsed, so a device whose key is revoked is still marked
  as gone. One that fails is logged with the route and the socket's id, and
  isn't run again.

Don't rely on `closed:` always running. A server that crashes, is killed or
loses its machine runs no `closed:` for its sockets. Nor does a Durable Object
that is lost, or that a deploy restarts while it is awake. A field it sets can
then say a client is connected when it isn't, until the client comes back:

- **The next `opened:` corrects it.** When the device reconnects, its new
  socket's `opened:` sets the field again, so it is right from then.
- **An old socket's `closed:` can't undo a new one.** A device that
  restarts may open its new socket before its old one is closed for
  silence, up to 90 seconds later. Keep the socket's id in `opened:`, and
  have `closed:` change the record only while it still holds that id, as
  `mark_offline` does.
- **Where it must be certain, check `reported_at`.** A lamp that reports every
  minute and hasn't for two is gone, whatever `online` says.

### The messages

Each message is one text frame of JSON, at most 64 KiB, as UTF-8.

From the client, a message is `{"id": "…", "data": {…}}`. `data` is the
`input:` type, and `id` names the message, 1 to 255 printable ASCII
characters, so a repeat can be told from a new one. It is optional unless
the route's API says `idempotency: Idempotency.required`.

To the client, every message says what it is in `type`:

- `{"type": "reply", "id": "…", "data": {…}}`: what the action returned
  for the message with that `id`. A `Unit` reply is sent with no `data`,
  so the client knows the message was taken.
- `{"type": "failure", "id": "…", "error": {…}}`: the message failed, and
  `error` is the [failure envelope](#how-failures-reach-the-client) a
  request would get, its `code`, `message` and `request_id`. Invalid
  input, `not_permitted`, `rate_limited` and the action's own failures all
  come this way, and the socket stays open.
- `{"type": "<the channel's wire name>", "id": "…", "data": {…}}`: a
  message sent to the channel, `id` its own, a version 7 UUID. The wire
  name is the channel's `wire_name:`, or its domain and name,
  `devices.LampCommands`.
- `{"type": "pong"}`, the answer to the client's `{"type": "ping"}`.

A socket the client only listens on takes no message but
`{"type": "ping"}`: one holding `data` is answered with a `failure`,
`invalid_request`, and the socket stays open.

Messages from one socket run one at a time, in the order they came: Jadpo
reads the next only once the last one's action has finished. A slow
action slows that socket only.

### Repeats

A message with an `id` is kept with its reply for 24 hours, under the
caller, as an [`Idempotency-Key`](#idempotent-writes) is. The same `id`
again, on this socket or another, is answered with the reply kept, and
nothing runs twice. The same `id` with other `data` is the failure
`idempotency_key_reused`. A device that resends what it isn't sure was
taken, after a reconnect, gives each message an `id`.

A channel's message is sent at most once to each socket. Each carries its
own `id`, so a client that keeps them can tell a message it has seen.

### Staying signed in

A socket can stay open for days, so Jadpo checks the caller again: at each
message, and once a minute for a socket that sends nothing. Each check
looks the caller's credential up as a request does, and asks policy again
whether it may still hear the channel. A credential that is revoked or
has expired, or a caller policy no longer lets in, closes the socket with
1008. With a [revocation delay](08-identity.md#fewer-database-reads-revocation_delay)
that can take as long as the delay.

### Keeping it open

The client keeps the socket alive. It sends a message, a WebSocket ping
or `{"type": "ping"}` at least every 60 seconds, and Jadpo closes a socket
it has heard nothing from for 90 seconds. Jadpo sends no pings of its own,
so a socket held on Workers costs nothing while it is quiet. A browser
can't send a WebSocket ping, so a page sends `{"type": "ping"}`, as the
generated TypeScript client does every 30 seconds.

On Workers, Cloudflare answers a WebSocket ping itself and doesn't tell
Jadpo, so there a ping doesn't count: a client served on Workers sends
`{"type": "ping"}` or a message.

### Closing

Jadpo closes a socket with one of the standard codes, and a reason that is
its own code:

| Code | Reason | When |
|---|---|---|
| 1000 | `idle` | Nothing came for 90 seconds |
| 1001 | `going_away` | The server is stopping, or a deploy replaced it |
| 1003 | `binary_unsupported` | The client sent a binary frame |
| 1007 | `invalid_message` | A frame wasn't UTF-8, or wasn't a JSON object holding `data` |
| 1008 | `not_signed_in`, `not_permitted` | The caller's credential lapsed, or policy no longer lets it hear the channel |
| 1009 | `message_too_large` | A frame was over 64 KiB |
| 1011 | `internal_fault`, `open_failed` | The server failed, or `opened:` failed |
| 1013 | `too_slow`, `messages_missed` | The client read too slowly, or [a channel's message may have been missed](#messages-a-socket-misses) |

A client that closes is let go: the message it was waiting on still
finishes, and its reply isn't sent.

### Where it runs

- **Natively**, the server holds each socket beside its HTTP connections,
  at most 10,000 sockets a server, past which an upgrade answers 503
  `unavailable` with `Retry-After`. A channel's message reaches every
  server of the deployable through the events store: it is sent with
  PostgreSQL's `NOTIFY` in the action's own transaction, so it is sent
  only if the action commits, and each server passes it to its own
  sockets. The server holding a socket runs its `opened:` and `closed:`.
- **On Workers**, each channel's key has a SQLite-backed Durable Object,
  named after the channel and the key, that holds its sockets with
  Cloudflare's WebSocket hibernation, so a quiet socket costs no running
  time. A socket whose route subscribes to nothing has an object of its
  own. The Worker checks the upgrade as it checks any request, then hands
  it to the object, which accepts the socket and answers 101. The object
  runs each socket's `opened:` before it answers, and runs its messages,
  its checks and its `closed:` as each wakes it. Once an action commits,
  each message it sent to a channel is handed to that key's object in
  `waitUntil`. A Worker hands messages only to its own objects, so a
  socket it holds hears what its own actions send and not what another
  deployable's do. On PostgreSQL the message is also sent with `NOTIFY`,
  as natively, for any native server of the app. Cloudflare answers
  `{"type":"ping"}`, written exactly so, without waking the object, and
  the object's alarm runs each minute's checks and closes a socket after
  90 seconds of silence.

  One object holds at most 32,768 sockets, Cloudflare's limit for
  hibernation, and fewer if their messages use up its CPU or memory.
  Past that limit an upgrade answers 503 `unavailable` with
  `Retry-After`. The object keeps each socket's upgrade with the socket,
  in what Cloudflare keeps for it through hibernation, 16 KiB at most: an
  upgrade whose headers don't fit answers 400 `invalid_request`. (Both
  limits are from Cloudflare's documentation, checked 2026-12-25.)
  `jadpo build` exports the object's class, `JadpoSockets`, from the
  Worker's shim, and writes the class's `durable_objects` binding and the
  `migrations` entry that creates it into the Wrangler file ([The Wrangler
  file](14-tooling.md#the-wrangler-file)).
- **In `jadpo dev`**, sockets are served beside the routes, and the
  request timeline shows each message as a request of its own.

### OpenAPI, the record and the client

- **OpenAPI** lists the route as a `GET` answering 101, its schemas for
  each way in `x-jadpo-websocket` (`input:`, `output:` and `channel:`),
  since OpenAPI 3.1 has no field for a socket's messages.
- **The API record** writes the route as `WEBSOCKET /lamps/{lamp}/live`,
  with its `input`, `output` and `channel` types, so a change to any of
  them is classified as a change to a route's input or output is
  ([Breaking changes](#breaking-changes)). Both give a socket the client
  only listens on its channel alone.
- **[`jadpo client ts`](#a-typescript-client)** writes a typed socket for
  each route, which opens it, sends a message and resolves with its reply,
  calls back for each channel message, sends the pings and reconnects,
  waiting longer after each failed try. A browser's WebSocket sends no
  `Authorization`, so there it signs in with the session's cookie;
  elsewhere a token goes as a header, which Bun's and Node's WebSocket
  send. A socket closed with 1008 isn't opened again, since its caller
  may no longer hold it.

## Messages a socket misses
<!-- topic: messages-a-socket-misses -->

A channel's message is sent once, to the sockets open then. Jadpo closes a
[socket](#websockets) that may have missed one, so its client knows to
reconnect and read the app's records.

### When the client reads slowly

Jadpo queues each socket's outgoing messages. When a client reads so
slowly that its queue holds more than 1 MiB, Jadpo closes the socket with
1013 rather than drop a message quietly or hold the server's memory. The
client reconnects and reads what it missed from the app's records. On
Workers, Cloudflare queues what is sent and doesn't say how much is
waiting, so there Jadpo closes no socket with 1013.

### When the server stops hearing channels

A native server hears channels on a PostgreSQL connection of its own. When
that connection drops, in a failover or a network fault, what is sent before
it is open again can't be heard. So Jadpo closes every socket that hears a
channel with 1013 `messages_missed` rather than leave a client believing it
missed nothing. The client reconnects and reads what it missed from the app's
records. A socket on a route without `subscribe:` stays open.

The server opens the connection again a second later, and again each second
until it can. An upgrade to a route with `subscribe:` waits for it, and
answers 503 `unavailable` with `Retry-After` after 5 seconds, so once a socket
is open it hears what is sent. A deployable logs
`channels.listen_failed`, naming the store, each time one of its worker
threads loses its connection.

On Workers a message goes to the channel's Durable Object without that
connection, so there Jadpo closes no socket with `messages_missed`.

### Deploys and restarts

Natively, a server told to stop accepts no new socket, lets each running
message's action finish, and closes every socket with 1001 within its
10-second drain, running each one's `closed:`; one not finished when the
drain ends is lost, as on a crash.

On Workers, a deploy leaves a socket open while its Durable Object is
hibernating, and the object runs the new version from the next time it
wakes. An object that is awake when the deploy comes keeps running the
old version until it hibernates or Cloudflare's wait for it ends, after
5 minutes by default, and then Cloudflare restarts it on the new
version, dropping its sockets with no close frame (the client sees
1006). Their `closed:` doesn't run, as on a crash. (Cloudflare's
documentation, checked 2026-12-25.)

When a socket is closed or dropped, the client reconnects, waiting longer
after each failed try, and a channel's messages sent while it was away
aren't sent again. A device
that must not miss a command reads the commands it missed when it
reconnects, from a query, so keep them as records.

## Sockets in a route test
<!-- topic: websocket-route-tests -->

To test a WebSocket route, open it with `socket { path: }` in a route test.
Here a lamp only reports, so its route subscribes to nothing. One test sends a
report as the lamp's hub, one opens the socket and closes it, and one opens it
with no one signed in:

```jadpo check project=websocket-lamps file=app.jadpo hidden
use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
```

```jadpo check project=websocket-lamps file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=websocket-lamps file=domains/devices/types/hub_name.jadpo hidden
/// What a hub is called.
type HubName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=websocket-lamps file=domains/devices/entities/hub.jadpo hidden
use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=websocket-lamps file=domains/devices/entities/lamp.jadpo hidden
use devices/entities { Hub }

/// A lamp, the state it last reported, and whether it is connected.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    on: Bool
    online: Bool
    socket_id: SocketId?

    policy: {
        create: [hub_id]
        read: [hub_id]
        update: [hub_id]
    }
}
```

```jadpo check project=websocket-lamps file=domains/devices/types/lamp_report.jadpo hidden
/// What a lamp reports.
type LampReport = Input {
    on: Bool
}
```

```jadpo check project=websocket-lamps file=domains/devices/types/lamp_state.jadpo hidden
/// A lamp's state, as kept.
type LampState = Output {
    on: Bool
}
```

```jadpo check project=websocket-lamps file=domains/devices/actions/record_report.jadpo hidden migrate=initial
use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport, LampState }

/// Keeps what a lamp reports.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> LampState {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
    return LampState {
        on: lamp.on
    }
}
```

```jadpo check project=websocket-lamps file=domains/devices/actions/mark_online.jadpo hidden
use devices/entities { Lamp, LampNotFound }

/// Marks a lamp connected, through the socket it just opened.
action mark_online(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            online: true
            socket_id: socket_id
        }
    }
}
```

```jadpo check project=websocket-lamps file=domains/devices/actions/mark_offline.jadpo hidden
use devices/entities { Lamp, LampNotFound }

/// Marks a lamp gone, unless it has opened a newer socket since.
action mark_offline(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.get(lamp_id)
    if (lamp.socket_id == socket_id) {
        attempt Lamp.update(lamp.id) {
            set: {
                online: false
            }
        }
    }
}
```

`domains/devices/routes/lamps.jadpo`:

```jadpo check project=websocket-lamps file=domains/devices/routes/lamps.jadpo
use devices/entities { Lamp }
use devices/types { LampReport, LampState }
use devices/actions { mark_offline, mark_online, record_report }

/// Each lamp's live connection.
routes Lamps {
    prefix: /lamps

    /// A lamp reports its state as it changes, and hears it kept; it is
    /// online while the socket is open.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        output: LampState
        run: record_report(lamp, input)
        opened: mark_online(lamp, socket_id)
        closed: mark_offline(lamp, socket_id)
    }
}
```

`domains/devices/routes/lamps.test.jadpo`:

```jadpo check project=websocket-lamps file=domains/devices/routes/lamps.test.jadpo
use devices/entities { Hub, Lamp }
use devices/types { LampReport, LampState }

test "a lamp's report is kept and answered" {
    var hub: Hub = make.Hub {
        name: "Hallway"
    }
    var lamp: Lamp = make.Lamp {
        hub_id: hub.id
        on: false
        online: false
    }
    var live: TestSocket = socket {
        path: "/lamps/{lamp}/live"
        params: {
            lamp: lamp.id
        }
        as: Principal.service(hub)
    }
    var replied: Response = live.send(
        LampReport {
            on: true
        }
    )
    assert replied.status == 200
    assert replied.output == LampState {
        on: true
    }
}

test "a lamp is online while its socket is open" {
    var hub: Hub = make.Hub {
        name: "Hallway"
    }
    var lamp: Lamp = make.Lamp {
        hub_id: hub.id
        on: false
        online: false
    }
    var live: TestSocket = socket {
        path: "/lamps/{lamp}/live"
        params: {
            lamp: lamp.id
        }
        as: Principal.service(hub)
    }
    var opened: Lamp = attempt Lamp.get(lamp.id)
    assert opened.online
    live.close()
    var closed: Lamp = attempt Lamp.get(lamp.id)
    assert not closed.online
}

test "a socket nobody signed in to is refused" {
    var hub: Hub = make.Hub {
        name: "Hallway"
    }
    var lamp: Lamp = make.Lamp {
        hub_id: hub.id
        on: false
        online: false
    }
    var live: TestSocket = socket {
        path: "/lamps/{lamp}/live"
        params: {
            lamp: lamp.id
        }
    }
    var refused: Response = live.send(
        LampReport {
            on: true
        }
    )
    assert refused.status == 401
    assert refused.code == "authentication_required"
}
```

| Line | What it does |
|---|---|
| `var live: TestSocket = socket {` | Opens the socket, which runs its `opened:`. |
| `path: "/lamps/{lamp}/live"` | The route's path. `params:` fills its placeholders. |
| `as: Principal.service(hub)` | Signs in as this hub. The last test leaves it out, so no one is signed in. |
| `var replied: Response = live.send(` | Sends one message, and gives what came back for it. |
| `live.close()` | Closes the socket as the client would, with 1000, and runs its `closed:`. |

- **`socket { }`** takes `path:`, `params:`, `as:`, `sign_in:`, `strength:` and
  `scopes:` as `request { }` does ([Route tests](13-testing.md#route-tests)).
  Anything a socket has no use for, such as `method:` or `input:`, is
  `semantic.request_invalid`.
- **`.send(message)`** takes a message of the route's `input:` type. Its
  `Response` holds the reply, `status` 200 and `output`, or the failure, its
  status and `code`. On a route the client only listens on, it is
  `semantic.request_invalid`. Each message gets an `id` of its own from the
  test's seed.
- **A refusal lasts.** When the upgrade is refused, or a message is refused at
  sign-in, which closes the socket, every message sent after it gets that
  refusal.
- **`.received`** lists every channel message the socket got, in order, after
  each action the test runs commits.
- **Without a socket,** a test can still check what an action sent, with
  `assert sent LampCommands(lamp.id)`, as `assert emitted` checks an event.

A socket whose route subscribes to a channel lists what it heard in
`.received`. In the lamps of [WebSockets](#websockets), a lamp's socket
hears the command `switch_lamp` sends it, and another lamp's socket
hears nothing:

```jadpo check project=lamp-commands file=domains/devices/routes/lamps.test.jadpo
use devices/entities { Hub, Lamp }
use devices/types { LampCommand }
use devices/actions { switch_lamp }

test "a lamp's socket hears its own commands" {
    var hub: Hub = make.Hub {
        name: "Hallway"
    }
    var lamp: Lamp = make.Lamp {
        hub_id: hub.id
        wanted_on: false
        online: false
    }
    var other: Lamp = make.Lamp {
        hub_id: hub.id
        wanted_on: false
        online: false
    }
    var live: TestSocket = socket {
        path: "/lamps/{lamp}/live"
        params: {
            lamp: lamp.id
        }
        as: Principal.service(hub)
    }
    var next_door: TestSocket = socket {
        path: "/lamps/{lamp}/live"
        params: {
            lamp: other.id
        }
        as: Principal.service(hub)
    }
    var next_state: LampCommand = LampCommand {
        on: true
    }
    attempt switch_lamp(lamp.id, next_state)
    assert live.received == [next_state]
    assert next_door.received == []
}
```

A socket the client only listens on is tested the same way, by what it
heard: [A channel for each tenant](12-jobs-and-events.md#a-channel-for-each-tenant)
opens a household's panels and reads their `.received`.

## Health
<!-- topic: health -->

Every app answers two health checks. You don't write them:

- `GET /health/live` says the process is running.
- `GET /health/ready` says every store declared in `app.jadpo` answers
  within two seconds. It lists each provider-package connection by name,
  sorted, as `unchecked`, without calling the provider, whether the stores
  are ready or unavailable.

Neither path is part of an API's OpenAPI document or record.

## APIs and versions
<!-- topic: apis-and-versions -->

Most apps have one API. With nothing declared, there is one API, `main`,
at `/`.

An app with several audiences, such as its own clients, an admin team,
partners and webhooks, declares its APIs in `app.jadpo`, as it declares
stores:

```jadpo fragment
// app.jadpo
application {
    apis: {
        main: {
            prefix: /v1
            authentication: [AuthenticationMethod.browser_session, AuthenticationMethod.api_token]
        }
        admin: {
            prefix: /admin
        }
        webhooks: {
            prefix: /webhooks
        }
    }
}

// domains/ordering/routes/admin_orders.jadpo
routes AdminOrders {
    prefix: /admin/orders
    api: admin
    ...
}
```

Each entry in `apis:` names an API and gives its prefix. A route group says
which API it is in with `api:`, and is in `main` when it says nothing. Its
prefix starts with its API's, as `/admin/orders` starts with `/admin`.

Each API has its own OpenAPI document, its own record and its own default
sign-in. Its entry lists the sign-in methods it accepts: here, a browser
session or an API token for `main`. A route group or a route can accept
fewer of them, but never add one
([Apps with more than one API](08-identity.md#apps-with-more-than-one-api)).
Each API serves its OpenAPI document at `<prefix>/openapi.json`, unless its
entry says `serve_openapi: false` ([OpenAPI](#openapi)).

### A new major version

A new major version is another API, `v2: { prefix: /v2 }`. Declare one only
when a breaking change must live beside the old version. When you delete
`v1`, the compiler reports every group and type left unused.

## Calls from another origin
<!-- topic: calls-from-another-origin -->

When your web app is at one address and your API at another, the browser stops
the page reading the API's answers unless the API allows it. To allow it, list
the page's origin in the API's `allowed_origins:`. An origin is a page's
scheme, host and port: `https://app.example.com`, or `http://localhost:5173`
for a development server on your machine. A desktop app's webview has an origin
too.

`app.jadpo`:

```jadpo check project=allowed-origins file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
            allowed_origins: [config.web_origin, "tauri://localhost"]
        }
    }
}
```

`config.jadpo`:

```jadpo check project=allowed-origins file=config.jadpo
config {
    web_origin: Url
}
```

`apis:` declares the app's one API, `main`, at `/`, so it can take a
setting ([APIs and versions](#apis-and-versions)). `allowed_origins:` is a
list, and each entry is one of two things:

- **A `Url` setting, `config.<name>`,** for a web app's origin, which
  differs between deployments: `WEB_ORIGIN=https://app.example.com` in
  production, and `http://localhost:5173` on your machine
  ([Values on your machine and in production](10-configuration-and-time.md#values-on-your-machine-and-in-production)).
  Jadpo uses the value's scheme, host and port, and ignores a path.
- **An origin written as text,** for a desktop or mobile shell whose
  origin is fixed and isn't `http` or `https`: `"tauri://localhost"`, or
  `"capacitor://localhost"`. It is the scheme, `://` and the host, with a
  port if it has one, in lower case.

An `http` or `https` origin written in source is refused, because it
differs between deployments, so it is a setting. So are `"*"`, which would
let every site call the API as a signed-in person, and `"null"`, the
origin a sandboxed frame or a local file sends, which any page can make
([`api.allowed_origins_invalid`](../errors/api.allowed_origins_invalid.md)).

### What Jadpo sends

The headers that let a page read an answer are CORS headers (Cross-Origin
Resource Sharing). Jadpo sends them on every route of the API, the routes
Jadpo writes for you included, and on every target, natively and on
Workers alike:

- **To a request from a listed origin,** `Access-Control-Allow-Origin`
  naming that origin, never `*`. When the API accepts browser sessions, it
  adds `Access-Control-Allow-Credentials: true`, so the page may send the
  session's cookie. `Access-Control-Expose-Headers` lets the page read the
  headers Jadpo sends: `x-request-id`, `x-jadpo-token`, `x-jadpo-csrf`,
  `jadpo-revision`, `retry-after`, `ratelimit`, `ratelimit-policy` and
  `location`.
- **To a preflight from a listed origin,** the `OPTIONS` request a browser
  sends before a write, or before a request with an `Authorization`
  header, Jadpo answers 204 when a route at that path answers the method
  the browser asks about. It adds `Access-Control-Allow-Methods`, the
  methods the path answers; `Access-Control-Allow-Headers`, the headers
  the browser asked to send; and `Access-Control-Max-Age: 600`, so the
  browser asks again after ten minutes.
- **To any other origin,** no CORS headers, so the browser keeps the
  answer from the page. Jadpo still answers the request as usual: the
  check is the browser's, and sign-in and policy still decide what any
  caller may do.
- **Every response of an API that lists origins** carries `Vary: Origin`,
  so a cache in between never hands one origin's answer to another.

A file's signed address, for an upload or a download
([Uploading](16-built-in-services.md#uploading)), answers to an origin any
of the app's APIs lists. Health checks and webhooks send no CORS headers.

An API with no `allowed_origins:` sends none, and is called only by pages
on its own origin, or by clients that aren't browsers, which CORS never
limits.

### Signing in from another origin

The browser session's cookie is `SameSite=Strict`
([`browser_session`](08-identity.md#browser_session)), so a browser sends
it only on a request from the same site: the same scheme and domain,
whatever the subdomain or port. A page at `https://app.example.com`
calling `https://api.example.com` is on the same site. So is a page at
`http://localhost:5173` calling `jadpo dev` at `http://localhost:3000`.
Such a page signs in with the browser session, and calls with
`credentials: "include"` so the cookie goes with each request:

```js
const answer = await fetch("https://api.example.com/notes", {
    method: "POST",
    credentials: "include",
    headers: { "content-type": "application/json", "x-jadpo-csrf": csrf },
    body: JSON.stringify({ text: "Buy milk" }),
});
```

A write with the cookie needs an `Origin` naming the browser session's own
origin or one its API lists, and the session's CSRF token in
`X-Jadpo-CSRF`. A page on another origin can't read the API's CSRF cookie,
so each response to a listed origin carries the token in its own
`X-Jadpo-CSRF` header: the new token on the response that starts the
session, and after that the one the request's cookie holds. The page
keeps it, as `csrf` above, and sends it back on each write.

A page on another site never gets the cookie, whatever it lists. A desktop
app's webview, at `tauri://localhost`, is always on another site. It signs
in with an API token, `Authorization: Bearer`, so its API must accept
`api_token` or `external_token`
([Ways to sign in](08-identity.md#ways-to-sign-in)). `jadpo check` refuses
an origin written as text on an API whose only way in for people is the
browser session
([`api.origin_cookie_only`](../errors/api.origin_cookie_only.md)).

## Webhooks
<!-- topic: webhooks -->

You don't write routes for a provider's webhooks: Jadpo generates them
from the provider's package
([Webhooks as events](11-integrations.md#webhooks-as-events)). A connection
with a webhook secret gets `POST /webhooks/<connection>` in the `webhooks`
API. For each request, the runtime:

- checks the provider's signature over the raw body;
- drops repeats, by the provider's event id;
- answers a handshake, where the package names one;
- writes each event to the outbox, where events wait to be delivered to
  subscribers ([Subscribers](12-jobs-and-events.md#subscribers)).

A webhook that needs a reply runs the app's answering action inside the
request
([Webhooks that need a reply](11-integrations.md#webhooks-that-need-a-reply)).
You can change a webhook route's path, but you can't switch it off.

The route is `<prefix>/<connection>` under the prefix of the `webhooks` API
the app declares, whose record and OpenAPI document list it. Outside every
declared API, it is `/webhooks/<connection>`. `jadpo routes` shows it as
`generated webhook`, with `signature` for its authentication. An app route
at the same path is `route.path_overlap`. Replies and
handshakes are in
[Webhook replies, handshakes and further signature schemes](11-integrations.md#webhook-replies-handshakes-and-further-signature-schemes).

Two kinds of sender have no provider package:

- A system that signs its webhooks but has no package gets the app's own
  integration in `shared/providers/`, whose webhooks are generated the
  same way ([Senders with no package](11-integrations.md#senders-with-no-package)).
- A partner with an agreement signs in as a `Service`, with a service key
  ([Service credentials](08-identity.md#service-credentials)), and calls an
  ordinary route.

## Idempotent writes
<!-- topic: idempotent-writes -->

A client that retries a write after a timeout can't tell whether the first try
worked. To make a retry safe, it sends an `Idempotency-Key` header, with the
same key on each try. The write runs once, and a repeat gets the first try's
answer. Every route but a `GET` supports this, and you write nothing for it.

HTTP already calls `PUT` and `DELETE` idempotent, but a retried `DELETE`
answers 404 where the first answered 204, and the action behind any write
may raise events or call providers. So the key covers them too.

- Before the action runs, the runtime claims the key, for this caller alone.
- Afterwards, it keeps the response with a digest (a hash) of the request,
  in the action's transaction, for 24 hours, or 8 days for a press a page may
  [keep for later](22-pages.md#pressing-with-no-connection).
- A repeat gets the kept response.
- The same key with a different request fails `idempotency_key_reused`
  (422). A repeat while the first is still running fails `conflict` (409).
- Successes and failures the action returns are kept. `unavailable` and
  internal failures are not, so a retry runs again.
- Calls to outside services in the action send keys derived from the
  client's key ([Calling](11-integrations.md#calling)).

An API can require the key with `idempotency: Idempotency.required`, and
OpenAPI lists the header. The default is `Idempotency.optional`. When a
repeat counts as the same request is under
[How failures reach the client](#how-failures-reach-the-client).

- **Whose keys they are.** A signed-in caller's keys are kept under their
  user id. A route anyone may call keeps its keys under `anonymous`.
- **A request that never finishes.** The claim holds no response and lasts
  only for the route's deadline and five seconds, so it lapses.
- **What a repeat answers with.** The kept status, body and code, under the
  repeat's own `x-request-id`.
- **Where keys are kept.** In the store the action writes. An action that
  writes no store but emits, or that makes a changing call, keeps them in
  the store `events: { store: }` names. One that does none of these keeps
  none, since running it again changes nothing.

## How failures reach the client
<!-- topic: how-failures-reach-the-client -->

Every failure reaches the client in one envelope: `code`, `message`,
`request_id`, and the failure's client fields under `details`
([Failures](04-failures.md)). The status comes from the failure's kind, and
the `x-request-id` header repeats the id.

The id is always Jadpo's own, on every response, never one a caller sent.
A request's `X-Request-Id` or `X-Correlation-Id` is kept on its trace
beside it
([Trace context and request IDs from outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)),
so a caller that reuses one can't make two requests share an id.

Bad input lists each problem without its value. It names the field by its
path in the `Input`, with list positions as numbers, the names the OpenAPI
schema uses:

```json
{
  "error": {
    "code": "invalid_input",
    "message": "Request input is invalid.",
    "request_id": "req_0b1e…",
    "details": {
      "problems": [
        { "field": "lines.2.quantity", "rule": "max" },
        { "field": "colour", "rule": "unknown_field" }
      ]
    }
  }
}
```

The runtime answers these itself, before or around what the route runs:

| Condition | Status and code |
|---|---|
| The body is not JSON, isn't sent as JSON (`Content-Type`), or the query string cannot be read | 400 `invalid_request` |
| A header's value isn't printable ASCII | 400 `invalid_request` |
| A field is missing, unknown or breaks a rule (body, query, header or placeholder), or the route reads no query string or body and one came | 422 `invalid_input` |
| No route matches | 404 `route_not_found` |
| An app asks for [a page as data](22-pages.md#a-page-as-data) in a version there isn't, or names no platform | 406 `invalid_request` |
| The path exists but not for this method | 405 `method_not_allowed`, with `Allow` |
| `If-Match` or `If-Unmodified-Since` is sent ([Conditional headers](#conditional-headers)) | 412 `precondition_failed` |
| The body is over the limit | 413 `request_too_large` |
| The deadline passed | 504 `deadline_exceeded` |
| An `Idempotency-Key` is missing where the API requires one, or isn't 1 to 255 printable ASCII characters | 400 `invalid_request` |
| An `Idempotency-Key` comes again with a different request | 422 `idempotency_key_reused` |
| An `Idempotency-Key` comes again while its first request is running | 409 `conflict` |

### When a repeat is the same request

Two requests with one key are the same request when they have the same route
(its method and declared path), the same placeholders and the same input, from
the query string, the headers it reads and the body. The runtime writes these
as JSON and keeps a digest of that. So spacing and the order of the JSON's
members make no difference.

That JSON writes every secret value (`Password`, `BearerToken` and the
rest, see [Standard library](19-standard-library.md)) as its kind alone. So
the digest the runtime keeps says nothing of a secret, whether it came in
the body or the path, and whoever can read the key table can't test
guessed passwords against it.

A repeat that differs in a secret is another request, refused with
`idempotency_key_reused`, so someone who learns another caller's key
can't send it with a wrong invite token or password and be answered
with the response the right one earned. The runtime folds the request's
secrets into the digest as their keyed hash (HMAC-SHA-256), under a key
derived from the application's `field_encryption_key:`, which the table
never holds, so the digest still can't be tested against a guess
([Encrypted fields](15-personal-data.md#encrypted-fields)); once that key
is rotated, a repeat of such a request kept before is refused as well. An app
without that setting folds them in under a key of each process's own
for a request no one signed in to, whose keys every such caller shares:
there a repeat another process answers is refused too. A signed-in
caller's keys are their own, so in such an app their secrets stay out
of the digest. A request that holds no secret has the same digest
either way.

A response that starts a session or carries a credential is never kept.

Apart from its secrets, the digest isn't keyed, since a key would need a
secret every deployment holds
([Secrets](10-configuration-and-time.md#secrets)). So a value that
isn't secret, sent and neither stored nor answered, can still be confirmed
by guessing, by whoever reads the table. That person reads the kept
responses and the application's own tables as well.

### When the host has no clock

A deployable, such as a native server `jadpo build` makes
([Declared deployables](14-tooling.md#declared-deployables)), uses its host's
clock. When the clock can't be read (the system clock is before 1970), every
request, health checks included, is 500
`internal_fault` and nothing runs. Its fault, for the host's log, says the
host has no clock. `jadpo dev` doesn't start (`cli.dev_start_failed`, "The
system clock can't be read").

### Wording for people

The envelope's `message` is always English. To show a failure to people in
their own language, a client app uses wording from the app's language files
([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)).
Every failure a route can produce has wording in every supported locale,
keyed by its code, with its client fields as placeholders. Client fields
that are dates or numbers stay values on the wire, for the client to
format in its own language.

## Generated routes
<!-- topic: generated-routes -->

Some features generate their routes for you:

- magic-link sign-in and passkeys ([Magic links](08-identity.md#magic-links),
  [Passkeys](08-identity.md#passkeys)), each sign-in provider's
  `POST /auth/<name>/start` and `GET /auth/<name>/callback`
  ([Providers](08-identity.md#providers)), and `POST /auth/exchange`
  ([Sign-in and identity](08-identity.md));
- the privacy requests ([Data requests](15-personal-data.md#data-requests));
- each API's `GET <prefix>/flags`, while a flag has `client: true`
  ([Flags in browsers and apps](16-built-in-services.md#flags-in-browsers-and-apps));
- a provider package's webhooks ([Webhooks](#webhooks));
- each API's `GET <prefix>/openapi.json` ([OpenAPI](#openapi));
- `<path>/confirmation` beside a route with `confirm:
  Confirmation.passkey`, asked with the route's method, with the options
  for confirming its request
  ([Confirm one request with a passkey](08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey));
- connecting and disconnecting an OAuth grant, and whether an owner is
  connected: `POST /connections/<name>/start`,
  `GET /connections/<name>/callback`, `POST /connections/<name>/complete`,
  `POST /connections/<name>/disconnect` and
  `GET /connections/<name>/status`
  ([OAuth grants](11-integrations.md#oauth-grants));
- each store of files' upload and download addresses,
  `PUT /files/<store>/uploads/<token>` and its parts, and
  `GET /files/<store>/<link>`
  ([Uploading](16-built-in-services.md#uploading)).

These features generate endpoints only, never pages. The app's frontend
owns those, or the app describes them itself ([Pages](22-pages.md)). Generated routes appear in `jadpo routes`, the API record and OpenAPI
like any route, marked generated. A store of files' addresses are the
store's own, so they appear in `jadpo routes` in a block of their own and in
every API's OpenAPI document, and not in any API record.

### Moving or replacing one

- A generated route takes a `path:` setting where its feature is
  configured (`magic_link: { path: "/login" }`).
- Or the feature takes `generate_routes: false`, and the app writes its own
  routes over the feature's generated operations (`magic_links.request`,
  `magic_links.redeem`, `sessions.start`), which keep every protection.
- Webhook routes, and passkeys' routes, whose bodies are WebAuthn's rather
  than the app's, can change path but can't be switched off
  ([Passkeys](08-identity.md#passkeys)).
- A generated route's response shape is fixed; only its path changes.

## Rate-limited requests
<!-- topic: rate-limited-requests -->

A request over a rate limit
([Rate limits](16-built-in-services.md#rate-limits)) gets `429` with the
usual envelope and the code `rate_limited`:

```text
HTTP/1.1 429 Too Many Requests
Retry-After: 42
RateLimit-Policy: "default";q=5;w=3600
RateLimit: "default";r=0;t=42

{ "error": { "code": "rate_limited", "message": "Too many requests.", "request_id": "req_0b1e…" } }
```

`Retry-After` gives the seconds to wait. `RateLimit` and `RateLimit-Policy`
are the standard headers of the IETF draft
`draft-ietf-httpapi-ratelimit-headers`: the limit's requests (`q`) and window
in seconds (`w`), and none left (`r=0`) until `t` seconds from now. The failure's wording for people
comes from translations, as every failure's does, and is in the per-locale
failure export ([OpenAPI](#openapi)).

## OpenAPI
<!-- topic: openapi -->

The compiler writes one OpenAPI 3.1 document per API into `build/openapi/`.
It lists every route with its input, output, success status and the
failures it can reach, the 400 and 422 responses for bad input, and the
`///` descriptions
([Project layout and modules](01-project-layout-and-modules.md)). The
document's title is the application's name, and its version the first 12
hex digits of the SHA-256 of the API's record
([The public API record](#the-public-api-record)).

Each route's responses follow from what it runs:

- 403 where policy can refuse what it does, or what an action it calls
  does;
- 503 where it uses a store;
- an `Idempotency-Key` that promises a repeat the first response, only
  where that response is kept.

Every route shows its security scheme.

### Failure wording for client apps

Beside each document, `jadpo check` writes
`<api>.failures.<locale>.json` for each supported locale. It maps each
failure code the API can reach to
`{ "text": "…{next_slot}…", "formats": { "next_slot": "date_time" } }`, the
same shape for every code. `formats` lists only the placeholders the
client must format, each `number`, `decimal`, `date`, `date_time` or
`duration`, decided by the client field's type
([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)).

### Serving the document

Every API serves its document at `<prefix>/openapi.json` by default:
`/v1/openapi.json`, or `/openapi.json` for `main` at `/`. Other Jadpo apps
read it to call this one
([Packages from other Jadpo apps](11-integrations.md#packages-from-other-jadpo-apps)).
`serve_openapi: false` in the API's entry in `apis: { }` turns it off.

The served route is listed like any generated route: in the API's own
OpenAPI document and in its API record, marked generated, and in
`jadpo routes`. Its record entry lists it as the runtime's:

```text
GET /v1/openapi.json
    generated openapi
    authentication none
    status 200
```

- **It needs the API's default sign-in:** a signed-in caller, by any
  method the API accepts, so an admin API's document needs sign-in, and
  the record leaves out the `authentication none` line. Where the API
  accepts no way to sign in that is built, every route it has lets anyone
  call it, so its document tells no one more than its routes do, and
  anyone may read it, as above.
- **An API that says `authentication: []` accepts no way to sign in,**
  whatever `authentication.jadpo` declares, so anyone may read its document
  and its record lists no `authentication` line. Every route in it says
  `authentication: RouteAuthentication.none`: one that needs a caller could
  never be reached, and is refused
  ([`api.route_needs_sign_in`](../errors/api.route_needs_sign_in.md)). Opening
  the document of an API that had a sign-in is `PolicyChange.route_public`, as
  opening any route is. An API with no `authentication:` line accepts every
  way the application declares.
- **It answers 200 with the document exactly as `jadpo check` writes it**
  to `build/openapi/<api>.json`, as `application/json`. Like any route that
  takes no input, it answers a query string or a body with 422
  `invalid_input`.
- A route the application writes at the same path is `route.path_overlap`.

### The `x-jadpo` fields

Jadpo's documents carry `x-jadpo` fields for what plain OpenAPI lacks.
Other tools ignore them. Jadpo's OpenAPI importer reads them whenever it
finds them, so another Jadpo app's document imports as an exact provider
package, with no corrections or recordings
([How the OpenAPI importer reads a document](11-integrations.md#how-the-openapi-importer-reads-a-document)).

| Field | On | Holds |
|---|---|---|
| `x-jadpo-changes` | Every operation | Whether the operation changes something: `true` for a route of any other method, `false` for a `GET`, whatever it runs, and for the runtime's own reads |
| `x-jadpo-rate-limit` | Every operation | What it is limited to, its own limit, its API's or the default: `requests`, `within` and `by`, as `rate_limit:` writes them ([Rate limits](16-built-in-services.md#rate-limits)), or the string `"none"` for a route whose limits are off ([Turning a limit off](16-built-in-services.md#turning-a-limit-off-rate_limit-none)). A generated route's other limits are in `also`, each with its own `requests`, `within` and `by: "email"` (one per email address), and `counts: "wrong_codes"` when what it counts isn't requests |
| `x-jadpo-confirm` | A route with `confirm:` | What the signed-in person presents before it runs, `passkey` ([Confirm one request with a passkey](08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey)); the operation lists the `X-Jadpo-Confirmation` header and the 403 `confirmation_required` |
| `x-jadpo-idempotency` | Every operation that reads an `Idempotency-Key` | Whether it takes `Idempotency-Key`, and whether the API requires it: `header`, `required` (the API's `idempotency:`), `keeps` (`response`: a repeat gets the first answer; `request`: a repeat waits for the first but runs again; `nothing`: running it again changes nothing, or no store keeps it), `window` (`1d`), `max_length` (255), and the codes a key's repeat answers with, `in_use` (`conflict`) and `reused` (`idempotency_key_reused`) |
| `x-jadpo-sends` | The media type of a route with `sends:` | The `output` and the `field` its body is ([Sending raw bytes](#sending-raw-bytes)) |
| `x-jadpo-cache` | A route with `cache:` | `immutable` ([Answers that never change](#answers-that-never-change)) |
| `x-jadpo-failure` | The schema of each failure the application declares | Its `code` and `kind` (`not_found`); sign-in's, policy's and the runtime's own codes carry none, since the caller's runtime handles them |
| `x-jadpo-constraints` | Every field's, placeholder's, failure detail's and success response's schema | Every field's rules: its type and rules as the API record writes them, `Text { min_length: 1, max_length: 200 }`, `List<TodoView>`, `Money?` |
| `x-jadpo-field` | A header an `Input` field is read from | The field's name, which a client takes as that field ([Headers](#headers)) |
| `x-jadpo-events` | The document, when the app publishes events | The events `publishing:` sends outward ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)): `signature`, `standard_webhooks`, the scheme each is signed with, and `events`, each by the type it is named by outside, its payload a component schema, `{"parcel.shipped": {"$ref": "#/components/schemas/ParcelShipped"}}`. An audit entry, the runtime's own event, is listed with an empty schema |

Each operation is tagged with its route group, and the group's `///`
description is the tag's, so an importer names a resource after it. The
importer reads `x-jadpo-events` as the events the package receives as
webhooks, signed with the scheme it names
([Receiving its events](11-integrations.md#receiving-its-events)).

## A TypeScript client
<!-- topic: a-typescript-client -->

`jadpo client ts` writes a TypeScript client for your API: a function for each
route, with its input, its answer and its failures typed. A web page, a React
Native app or a Tauri window then calls `api.todos.create({ input: { title } })`
instead of building a request by hand:

```sh
jadpo client ts ../todo-api --out src/api
```

```text
Wrote the TypeScript client to src/api
    from      ../../../todo-api
    api       main
    contract  d7acd63e4a6a
    wording   en_gb

client written: 8 routes, 6 files
```

It reads the API the way `jadpo package add` does: from an app's folder,
the document `jadpo check` would write, or from an address, the document
its API serves at `<address>/openapi.json`
([Serving the document](#serving-the-document)). `--api <name>` picks one
of a folder's APIs. It reads nothing else, so everything a client needs is
in the document and its `x-jadpo` fields, and every other OpenAPI tool
sees the same API ([The `x-jadpo` fields](#the-x-jadpo-fields)).
Writing a client isn't part of `jadpo build`: the frontend commits it, and
runs the command again when the API changes.

### What it writes

The `--out` folder is the client's own, a package with no dependencies
that any bundler or runtime reads:

```text
src/api/
  package.json           "type": "module", no dependencies
  index.js               createClient and a function for each route
  index.d.ts             their types, with each route's description
  runtime.js             what every client shares: requests, retries, sign-in, streams, uploads
  runtime.d.ts
  failures/en_gb.json    each failure's wording, one file per locale
  jadpo-client.json      where it came from, the API's contract and each file's digest
```

The JavaScript is plain ES2020 and uses only `fetch`, `TextDecoder` and
`AbortSignal`, so it runs in browsers, Node, Bun, Deno, React Native and
Workers. `runtime.js` is the same file for every client one release of
Jadpo writes. The client exports `contract`, the API's version from its
document, which is the hash of its record
([The public API record](#the-public-api-record)).

A folder holding files no client wrote is refused, since writing a client
replaces what its folder holds
([`cli.client_arguments`](../errors/cli.client_arguments.md)). Run again,
the command writes every file afresh and removes the ones it no longer
writes.

### Calling it

`createClient` takes the API's address and how the client signs in, and
gives an object with a function for each route, grouped as the OpenAPI
importer names operations
([How the OpenAPI importer reads a document](11-integrations.md#how-the-openapi-importer-reads-a-document)):
`todos.list`, `todos.create`, `todos.get`, and `post_close` for
`POST /stalls/{id}/close`. A function's argument is what a route test
sends, `params:` for the path's placeholders and `input:` for the input
([Route tests](13-testing.md#route-tests)):

```ts
import { apiToken, createClient } from "./api/index.js";

const api = createClient({
  baseUrl: "https://api.example.com/",
  signIn: apiToken({ get: () => token, set: (renewed) => (token = renewed) }),
});

const made = await api.todos.create({ input: { title: "Buy milk" } });
if (made.ok) {
  show(made.value.id);
} else if (made.failure.code === "invalid_input") {
  mark(made.failure.details.problems);
}
```

| Line | What it does |
|---|---|
| `const api = createClient({` | Makes the client. |
| `baseUrl: "https://api.example.com/"` | The API's address. |
| `signIn: apiToken({ get: () => token, set: (renewed) => (token = renewed) })` | Signs in with a token, and keeps each renewed one. |
| `const made = await api.todos.create({ input: { title: "Buy milk" } });` | Calls `POST /todos` and waits for the answer. |
| `if (made.ok) {` | Is true when it worked, and then `made.value` is the answer. |
| `} else if (made.failure.code === "invalid_input") {` | Checks which failure it was, and then `details` has the type for that failure. |

Every call resolves to `{ ok: true, value }` or `{ ok: false, failure }`,
and never throws. A failure is one of:

- a code the route can fail with, as its OpenAPI responses list them, with
  its `details` typed, and the HTTP `status` it came with;
- `invalid_input`, with each problem's `field` and `rule`;
- `network`, the client's own, when no answer came, with `aborted` when the
  caller's `signal` stopped it;
- `unexpected`, the client's own, for an answer it can't read: a proxy's
  HTML page, a code the route doesn't list, or a call missing a
  placeholder. It carries the `status` and the start of the body.

Only `createClient` throws, for a client set up wrongly: no absolute
`baseUrl`, or a way of signing in the API doesn't accept. `wordFailure`
words a failure for a person from `failures/<locale>.json`, formatting
its numbers and dates for the locale
([Failure wording for client apps](#failure-wording-for-client-apps)).

### Types

| In the API | In the client |
|---|---|
| An enum | A union of its values as strings, `"open" \| "done"` |
| An enum whose values have fields | A union told apart by `tag`, `{ tag: "pop_up", until: string }` |
| `Decimal`, and an `Int` past JavaScript's safe range | `Decimal` and `LargeInt`, strings branded so a number can't be passed; `decimal("7.50")` and `largeInt(…)` check and make one |
| A page's cursor | `PageCursor<"todos.list">`, branded for its route, so only a page's own `next` is accepted |
| A `FileUpload` | `FileUpload`, which only `uploadFile` gives |
| A header field of an `Input` | A field of `input`, sent as its header |

A route that sends pages answers `{ items, next }`, and its function has
`.pages()`, which follows `next` until there is none:

```ts
for await (const page of api.todos.list.pages({ input: { status: "open" } })) {
  if (!page.ok) break;
  render(page.value.items);
}
```

### What it does for you

- **Writes are safe to repeat.** Each call of a route that reads an
  `Idempotency-Key` sends a new one, and a retry sends the same one
  ([Idempotent writes](#idempotent-writes)). An offline queue passes its own,
  `idempotencyKey:`, so a write sent again after a restart is still one
  write.
- **It retries what can't do harm twice.** A `GET`, or a write whose key
  keeps its response or changes nothing run again, is sent again when its
  answer is lost, is a 503, or is its key still in use. It waits 250
  milliseconds, doubling each time, or what `Retry-After` says up to five
  seconds, and tries twice more by default (`retries:`). It never retries
  a stream.
- **Required headers are options.** A route confirmed with a passkey needs
  `confirmation:` ([Confirm one request with a passkey](08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey)),
  and one behind a bot check `botCheck:`
  ([Bot protection](16-built-in-services.md#bot-protection)), each typed
  as required.
- **A model's answer streams.** A route sending an `AiStream` answers an
  async iterator of `piece`, `done` and `error` events, and leaving the loop
  or calling `abort()` stops the request, and with it the model
  ([Streaming a model's answer](#streaming-a-models-answer)). A `fetch`
  that can't stream gives the same events once the answer ends.
- **Files go straight to their store.** `api.uploadFile(slot, file)` sends
  a file to the slot a route gave, in parts when the slot asks, with no
  credentials, and gives the `FileUpload` to pass back
  ([Uploading](16-built-in-services.md#uploading)).

### Signing in

A client signs in one way, the one its app uses:

- **`browserSession()`** for a web page: the browser sends the session's
  cookie, and the client adds the CSRF token to every write, from the
  session's CSRF cookie on the API's own site or from the `X-Jadpo-CSRF`
  header a listed origin is sent
  ([Signing in from another origin](#signing-in-from-another-origin)).
- **`apiToken({ get, set })`** for a desktop or mobile app: the client
  sends the token as a bearer, calls `set` with each renewed token the API
  sends in `X-Jadpo-Token`, and sends back the newest `Jadpo-Revision` it
  saw ([How a delayed session is renewed](08-identity.md#how-a-delayed-session-is-renewed);
  [Write revisions](#write-revisions)).

There is no refresh token. A 401 is a failure like any other, and
`onSignedOut` hears of it, so the app can send the person to sign in.
`fetch:` and `createKey:` replace the global `fetch` and the key generator,
for React Native's, `expo/fetch`, Tauri's HTTP plugin or a test.

### Keeping it current

`jadpo-client.json` records the client's source, relative to its folder,
the API, the contract and each file's digest. When the client is in the
same repository as its API, `jadpo check` in the API's app finds it:

- a client the API has changed since is out of date, an alert naming the
  command that writes it again;
- a file of the client changed by hand, or missing, is
  [`client.edited`](../errors/client.edited.md), as a record edited by hand
  is. Change the API, or wrap the client in code of your own.

A client written from an address has no source to compare with, and no
failure wording, since the served document has none.

## The public API record
<!-- topic: the-public-api-record -->

The public API record is a file in your project that lists each route, field
and failure code of an API: `api/main.jadpo_record` for `main`. `jadpo api
update` writes it from the source, you commit it, and `jadpo check` fails while
the two disagree. So every change to the API shows in a review as a diff of
one file, and a breaking change is caught there, not by a client in
production.

The record is written in the
[record format](18-records-and-manifest.md#what-is-committed-and-why). Its
first line says what generated it and which command updates it. A hand
edit is `record.edited`, and a record out of date is `record.out_of_date`.

Here is a whole route group, with what it runs, and the record
`jadpo api update` writes for it:

```jadpo check project=todos file=app.jadpo hidden
application {}
```

```jadpo check project=todos file=domains/planning/types/todo_title.jadpo hidden
type TodoTitle = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=todos file=domains/planning/entities/todo.jadpo hidden migrate=initial
use planning/types { TodoTitle }

entity Todo {
    id: Uuid
    title: TodoTitle
    done: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=todos file=domains/planning/types/todo_view.jadpo hidden
use planning/entities { Todo }

/// A todo as clients see it.
type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.done]
}
```

```jadpo check project=todos file=domains/planning/failures/todo_not_found.jadpo hidden
use planning/entities { Todo }

type TodoNotFound = Failure {
    kind: FailureKind.not_found
    message: "Todo not found."
    client: {
        todo_id: Todo.id
    }
}
```

```jadpo check project=todos file=domains/planning/queries/find_todo.jadpo hidden
use planning/entities { Todo }
use planning/types { TodoView }
use planning/failures { TodoNotFound }

query find_todo(todo_id: Todo.id) fails TodoNotFound -> TodoView {
    from: Todo
    where: Todo.id == todo_id
    missing: TodoNotFound {
        todo_id: todo_id
    }
}
```

```jadpo check project=todos file=domains/planning/actions/create_todo.jadpo hidden
use planning/entities { Todo }
use planning/types { TodoTitle, TodoView }

/// What creating a todo takes.
type CreateTodo = Input {
    title: TodoTitle
}

action create_todo(input: CreateTodo) -> TodoView {
    var todo: Todo = Todo.create {
        set: {
            title: input.title
            done: false
        }
    }
    return TodoView {
        id: todo.id
        title: todo.title
        done: todo.done
    }
}
```

```jadpo check project=todos file=domains/planning/routes/todos.jadpo
use planning/entities { Todo }
use planning/types { TodoView }
use planning/actions { CreateTodo, create_todo }
use planning/queries { find_todo }

/// Todos: making one and reading one back.
routes Todos {
    prefix: /todos

    /// Creates a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: CreateTodo
        output: TodoView
        status: SuccessStatus.created
        run: create_todo(input)
    }

    /// One todo.
    GET /{todo_id: Todo.id} {
        authentication: RouteAuthentication.none
        output: TodoView
        run: find_todo(todo_id)
    }
}
```

```jadpo check project=todos file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /openapi.json
    generated openapi
    authentication none
    status 200

POST /todos
    authentication none
    input CreateTodo (body)
    output TodoView
    status 201

GET /todos/{todo_id: Uuid}
    authentication none
    output TodoView
    status 200
    fails todo_not_found

input CreateTodo
    title: Text { min_length: 1, max_length: 200 }

output TodoView
    done: Bool
    id: Uuid
    title: Text { min_length: 1, max_length: 200 }

failure todo_not_found
    status 404
    message "Todo not found."
    todo_id: Uuid
```

| Line | What it does |
|---|---|
| `GET /openapi.json` | A route Jadpo generates, which serves the API's OpenAPI document. |
| `POST /todos` | The first route of the group, with its full path. The lines under it say how a client calls it and what it gets. |
| `fails todo_not_found` | A failure code the route can answer with. |
| `input CreateTodo` | What a client sends, field by field, with each rule. |
| `failure todo_not_found` | The failure's status, its message and the fields sent with it. |

```jadpo check project=todos file=domains/planning/routes/todos.test.jadpo hidden
use planning/types { TodoView }
use planning/actions { CreateTodo, create_todo }

test "a todo is created" {
    var response: Response = request {
        method: HttpMethod.post
        path: "/todos"
        input: CreateTodo {
            title: "Buy oat milk"
        }
    }
    assert response.status == 201
    assert response.code == none
}

test "a todo is read back by its id" {
    var basil: TodoView = create_todo(
        CreateTodo {
            title: "Water the basil"
        }
    )
    var response: Response = request {
        method: HttpMethod.get
        path: "/todos/{todo_id}"
        params: {
            todo_id: basil.id
        }
    }
    assert response.status == 200
    assert response.output == basil
}

test "a todo that isn't there is not found" {
    var response: Response = request {
        method: HttpMethod.get
        path: "/todos/{todo_id}"
        params: {
            todo_id: "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e"
        }
    }
    assert response.status == 404
    assert response.code == "todo_not_found"
}
```

### What the record holds

- **The wire contract.** A field shows what a client sends or reads.
  Objects and enums have an entry of their own, and each failure code has
  an entry with its status, message and client fields.
- **How clients sign in.** An API that signs clients in says how in an
  `api main` entry, one line per method (`authentication
  browser_session`). A route for one kind of caller says which
  (`caller user`). So switching an API from bearer tokens to cookies is a
  diff of the record.
- **Rate limits turned off.** A route whose limits are off says
  `rate_limit none`, and an API whose routes' limits are off says it in
  its `api main` entry, so turning one off is a diff a person accepts.
- **A fixed order.** Everything is sorted: routes by path, then method;
  types, fields and variants by name; failures by code. Reordering the
  source changes nothing.
- **No version.** Two branches that both changed the API would always
  conflict on one. The OpenAPI document's version is the first 12 hex
  digits of the record's SHA-256, computed at build and never stored.

### Breaking changes

A change that can break a client needs a person to accept it, in a file in
`acceptances/` ([Acceptances](18-records-and-manifest.md#acceptances)). `jadpo
check` compares each API's record with the one on the default branch at its
merge base. It names each break with the entry the acceptance lists:

| What changed | The entry |
|---|---|
| A route is removed | `"main GET /todos/{todo_id: Uuid}": ApiChange.route_removed` |
| An input has a new field clients must send | `main.CreateTodo.due: ApiChange.input_field_required` |
| An input accepts less: a bound raised or lowered, a rule added, a type changed, `none` no longer allowed, an enum variant gone, or an optional field now one clients must send | `main.CreateTodo.title: ApiChange.rule_tightened` |
| An output field is removed, or its type changed | `main.TodoView.priority: ApiChange.output_field_removed`, or `.output_field_retyped` |
| A failure code is gone, or its status changed | `main.todo_locked: ApiChange.failure_changed` |
| A route sends another media type, or starts or stops sending raw bytes ([Sending raw bytes](#sending-raw-bytes)) | `"main GET /deeds/{deed_ref: Text}": ApiChange.media_type_changed` |

A field clients must send has neither `optional: true` nor a `default:`, even
one that may be `none`, which is then sent as `null`. A route that had no input
and now has one with such a field breaks too, since its clients send no body. A
new optional field, or an input of only optional fields where there was none,
breaks no one ([A request with no body](#a-request-with-no-body)). A route that
now takes or answers with another type is compared field by field with the one
it had.

Every change that needs a person uses the same form, such as a database drop, a
policy weakening or a new domain: one file per decision, listing the changes it
allows, counted only in the change that adds it. A route made open to anyone is
`PolicyChange.route_public` ([Protecting
policy](09-policy.md#protecting-policy)), and a route whose rate limits are
turned off, whose entry says `rate_limit none`, is `"main POST /restocks":
PolicyChange.rate_limit_removed`, or `main: PolicyChange.rate_limit_removed`
where the `api main` entry says it ([Turning a limit
off](16-built-in-services.md#turning-a-limit-off-rate_limit-none)).

`acceptances/` and `api/` are owned in CODEOWNERS, the file a code host
reads to know who must approve changes to a path, so the host's review
shows who approved it. `jadpo new` writes one listing them.

## Write revisions
<!-- topic: write-revisions -->

After a write, a client may still be sent an older, cached copy. To make sure
its next read sees the write, it sends back the `Jadpo-Revision` header the
write answered with. Browsers do this by themselves, since they get the same
value as a cookie. A read that carries it skips older cached copies
([Reads and writes](06-reads-and-writes.md)). One that doesn't may see a copy
as old as the cache's `keep:`.

The revision is the server's clock, in milliseconds, as the write
answered. Each successful write of an app that declares a cache carries
it: `Jadpo-Revision: 1792504800000`, and
`Set-Cookie: jadpo_revision=1792504800000; Path=/; Max-Age=<s>; HttpOnly; Secure; SameSite=Strict`,
lasting the app's longest `keep:`, after which no entry it could skip is
left. A request carrying a revision skips each entry whose read began
before it, and keeps what it reads instead. A read carries none, and nor
does a write's repeat answered from its `Idempotency-Key`.

## Actions as tools for agents
<!-- topic: actions-as-tools-for-agents -->

An app can let AI agents run its actions. It serves the ones you choose as
tools over MCP, the protocol coding agents and chat assistants use to call
tools. You list them in a `tools` declaration:

`domains/journal/tools/note_tools.jadpo`:

```jadpo check project=mcp-tools file=domains/journal/tools/note_tools.jadpo
use journal/actions { keep_note }
use journal/queries { notes_page }

/// Notes an agent can keep for the member who signed it in.
tools NoteTools {
    actions: [keep_note, notes_page]
}
```

| Line | What it does |
|---|---|
| `/// Notes an agent can keep for the member who signed it in.` | Describes the server to the agent. |
| `tools NoteTools {` | Names the declaration. It has a file of its own, named after it, in a domain's `tools/` folder. |
| `actions: [keep_note, notes_page]` | Lists the tools: here an action and a query. |

This is separate from `routes`, so an action can be reached over HTTP, over MCP,
both or neither. `api:` names the API that serves the tools, and is needed only
when the app declares more than one. Its name is UpperCamelCase and shares the
domain's names with its types and route groups, so `NoteTools` beside a `Notes`
route group.

You write nothing more for each tool. What the agent sees comes from the
action, as the [OpenAPI](#openapi) document comes from routes:

`domains/journal/actions/keep_note.jadpo`:

```jadpo check project=mcp-tools file=domains/journal/actions/keep_note.jadpo
use journal/entities { Note }
use journal/types { NewNote, NoteView }

/// Keeps a note for the member.
action keep_note(input: NewNote, caller: Principal.user) -> NoteView {
    var note: Note = Note.create {
        set: {
            member_id: caller.id
            text: input.text
        }
    }
    return NoteView {
        id: note.id
        text: note.text
    }
}
```

```jadpo check project=mcp-tools file=domains/journal/queries/notes_page.jadpo hidden
use journal/entities { Note }
use journal/types { NoteListing, NoteView }

/// The member's notes, newest first.
query notes_page(input: NoteListing) -> Page<NoteView> {
    from: Note
    order: [Note.id desc]
    page: {
        size: input.page_size
        after: input.after
    }
}
```

```jadpo check project=mcp-tools file=config.jadpo hidden
config {
    browser_origin: Url {
        test: "https://notes.example"
    }
    field_encryption_key: EncryptionKey
    oauth_issuer: Url {
        test: "https://notes.example"
    }
}
```

```jadpo check project=mcp-tools file=app.jadpo hidden
use journal/entities { Member }

application {
    field_encryption_key: config.field_encryption_key
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=mcp-tools file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "notes_session"
        origin: config.browser_origin
    }
    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            notes_read: {
                token: "notes:read"
                description: "See your notes"
            }
            notes_write: {
                token: "notes:write"
                description: "Write notes for you"
            }
        }
    }
}
```

```jadpo check project=mcp-tools file=domains/journal/entities/member.jadpo hidden
use journal/types { Handle }

/// Someone who keeps notes.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

```jadpo check project=mcp-tools file=domains/journal/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=mcp-tools file=domains/journal/types/note_text.jadpo hidden
/// A note's text.
type NoteText = Text {
    max_length: 2000
}
```

```jadpo check project=mcp-tools file=domains/journal/types/new_note.jadpo hidden
use journal/types { NoteText }

/// A note to keep.
type NewNote = Input {
    text: NoteText
}
```

```jadpo check project=mcp-tools file=domains/journal/types/note_view.jadpo hidden
use journal/entities { Note }

/// A note as its member sees it.
type NoteView = Output {
    pick: [Note.id, Note.text]
}
```

```jadpo check project=mcp-tools file=domains/journal/types/note_listing.jadpo hidden
/// Which page of notes.
type NoteListing = Input {
    page_size: PageSize {
        default: 25
    }
    after: PageCursor {
        optional: true
    }
}
```

```jadpo check project=mcp-tools file=domains/journal/entities/note.jadpo hidden migrate=initial
use journal/entities { Member }
use journal/types { NoteText }

/// A note only its member reads.
entity Note {
    id: Uuid
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    text: NoteText

    policy: {
        create: [member_id]
        read: [member_id]
        update: [member_id]
        delete: [member_id]
        scopes: {
            create: OAuthScope.notes_write
            read: OAuthScope.notes_read
            update: OAuthScope.notes_write
        }
    }
}
```

| What the agent sees | Where it comes from |
|---|---|
| The tool's name | The action's name, `keep_note` |
| Its description | The action's `///` comment, then each failure it declares, by code and kind |
| Its input schema | One property for each parameter, named as the parameter and described by its type's JSON Schema 2020-12, written as OpenAPI's are, its types under `$defs`; a parameter that may be left out isn't required |
| `readOnlyHint` | Given to a query |
| The server's instructions | The `tools` declaration's `///` comment |

A `Principal` parameter isn't an argument: it is the person the agent
acts for, as `current_principal` is in a route. `tools/list` gives every
tool, in the order `actions:` lists them, whatever the token's scopes.

A call runs its action as a route would, with the arguments as its input,
so policy, validation and failures are a route's
([Policy](09-policy.md)). Its answer is the value's JSON as text and, when
it is an object, as `structuredContent`. A failure is a result with
`isError: true` whose text is the envelope a route would send, so an
agent reads `due_date_in_past`, `invalid_input` with its problems, or
`not_permitted` as a client app does. A tool the server doesn't have is
JSON-RPC's `-32602`.

An action a route confirms with a passkey (`confirm:
Confirmation.passkey`) or holds to a bot check (`bot_check: true`) can't
be a tool: an agent's call carries its access token alone, so as a tool
it would run without what the route asks for, and a stolen token would
be enough ([Confirm one request with a passkey](08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey)).
`jadpo check` refuses it with
[`tools.action_confirmed`](../errors/tools.action_confirmed.md), and a
tool's call that reached such an action anyway would be refused as the
route's request without its confirmation is.

### The endpoint

The API serves MCP's Streamable HTTP transport at `<prefix>/mcp`: here
`POST /mcp`, listed by `jadpo routes` and in the API's record. Each
request is one JSON-RPC message and each answer one JSON object, never a
stream; no session is kept. The server speaks MCP's 2026-07-28 revision,
whose requests carry their version and are held to their
`MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers, and the
`initialize` revisions 2025-11-25, 2025-06-18 and 2025-03-26 for older
clients; a request without the header is read as 2025-03-26.

| Request | Answer |
|---|---|
| Headers that don't match the body | `400`, JSON-RPC error `-32020` |
| A version the server doesn't speak | `400`, `-32022`, with the versions it does |
| A method it doesn't have | `404`, `-32601` |
| A notification | `202`, no body |
| `GET` or `DELETE` | `405` |
| An `Origin` other than the issuer's, the browser session's or one `allowed_origins:` lists | `403` |

### Signing in

An agent signs in as an OAuth client of the app, which acts as an OAuth
provider ([Acting as an OAuth provider](08-identity.md#acting-as-an-oauth-provider)),
since MCP's authorization uses OAuth, so an app that serves tools declares
`oauth_provider:`; without it, it is
[`tools.provider_required`](../errors/tools.provider_required.md).

1. A request without a token is `401`, its `WWW-Authenticate: Bearer`
   naming the endpoint's metadata and every scope:
   `resource_metadata="https://notes.example/.well-known/oauth-protected-resource/mcp", scope="notes:read notes:write"`.
2. The metadata (RFC 9728) at
   `/.well-known/oauth-protected-resource<prefix>/mcp` names the endpoint
   as `resource`, the issuer as its authorization server, and the scopes.
3. The agent names itself by the address of a metadata document it
   publishes
   ([Clients named by a metadata document](08-identity.md#clients-named-by-a-metadata-document)),
   or registers itself at `POST /oauth/register`
   ([Clients that register themselves](08-identity.md#clients-that-register-themselves)).
4. It asks the person for a token with RFC 8707's `resource`, the issuer's
   origin with the endpoint's path: `https://notes.example/mcp`. An
   unknown `resource` is `invalid_target`.
5. Its access token is `jadpo_mcp_` and 64 hexadecimal digits, for the
   endpoint alone: the app's routes refuse it, as the endpoint refuses a
   token issued for the routes. Each call reads its row, so a revoked
   token stops at once. A refresh gives the next for the same endpoint.

The token's scopes narrow what policy allows, as any token's do
([Scopes](09-policy.md#scopes)): a `notes:read` token lists notes and is
refused `keep_note` with `not_permitted`.

### Limits and the log

A tool's calls are counted against the strictest limit its action's
routes count (the fewest requests a minute), its API's when no route runs
it, or the default, for each pair of OAuth client and person, apart from
the person's own requests, so one agent can't use up a person's limit.
The endpoint's other requests count against the same pair's default
limit, and a request that doesn't sign in against its address
([Rate limits](16-built-in-services.md#rate-limits)).

Each call writes `mcp.tool_called` to the log, kept for a long time as an
access record is: `at`, `by`, `user_id`, the `client_id` that called,
`api`, `tool`, `outcome` (`ok` or the failure's code) and `request_id`,
never an argument. An app serves tools only, not MCP's resources or
prompts.

## What is built
<!-- topic: http-built -->

A feature that isn't built yet is the error `toolchain.not_built_yet`
where an app uses it.

| Feature | Status |
|---|---|
| Checking routes | Built: `jadpo check` checks route groups, their prefixes and APIs (with `idempotency:`), methods and typed placeholders, the one input (from the query string for `GET` and `DELETE`, the JSON body otherwise, and `header:` fields), `output:` and `status:`, `deadline:`'s range and what `run:` calls, every route of the project against the others and the health paths, and each API's record. |
| OpenAPI | Built: `jadpo check` writes one OpenAPI document per API to `build/openapi/`, and the failure wording for client apps beside it. Each API serves its own document at `<prefix>/openapi.json` (`serve_openapi: false` turns it off, `authentication: []` opens it to anyone), listed in its record, its document and `jadpo routes`, and the documents carry the `x-jadpo` fields the OpenAPI importer reads ([OpenAPI](#openapi)). OpenAPI derives each route's responses from what it runs and shows `ZonedTime`, `Zone` and a mixed enum as they are sent. |
| Serving a request | Built: the runtime's HTTP component routes a request, decodes and checks its input (each problem as `{ field, rule }`), runs the action or query, and answers with the output or the failure envelope, its `request_id` and `x-request-id`, with the status the failure's kind sets; it answers `HEAD` and `OPTIONS` itself and counts the default rate limits. It reads a body only as JSON, a blank one as `{}` where no field must be sent, interpreted and compiled alike, and refuses a query string or body a route doesn't read, a header it can't read and a body over 1 MB. |
| Deadlines and concurrent changes | Built: the runtime stops a route at its deadline without committing, even work that never waits, and runs an action again on a concurrent change found as it commits. |
| Health endpoints | Built: `/health/live` and `/health/ready`. |
| File downloads | Built: `GET /files/<store>/<link>` for a store of files whose driver has no links of its own, answered ahead of any route ([Downloading](16-built-in-services.md#downloading)); a route whose path it would answer is `route.path_overlap`. |
| Idempotent writes | Built: the runtime keeps each write's `Idempotency-Key` with its response. |
| Commands | Built: `jadpo dev` serves the routes and reloads on save, `jadpo routes` lists them and `jadpo api update` writes the records, each `api/<api>.jadpo_record` in the record format with no `version:` line; the OpenAPI version is a hash of it. |
| Native connection limits | Built: natively, a client has 10 seconds for its headers and 30 for its body, a write waits at most 30 seconds for it to read, and the server holds at most 1,024 connections and 80 database connections, or as many as `JADPO_DATABASE_CONNECTIONS` says ([How a server shares its connections](14-tooling.md#how-a-server-shares-its-connections)). |
| Sign-in | Built: every route needs a signed-in caller unless it says `authentication: RouteAuthentication.none`; each API lists the sign-in methods it accepts, named in its record; a route passes `current_principal` to what it runs; a signed-in caller's requests count against its own rate limit, and its idempotency keys are its own; a request with a credential on a route anyone may call counts against its address before it runs ([Sign-in and identity](08-identity.md)). |
| Policy | Built: policy decides what each route reaches, and OpenAPI lists the 403 `not_permitted` on every route that runs an action that writes or is listed under `actions:` ([Policy](09-policy.md)). |
| A `GET` that runs an action | Built: the proof over every action it calls, `route.run_kind` naming what breaks it and where, a `READ ONLY` transaction and the faults beside it, for a `GET`'s query and action alike. |
| Issued tokens and keys | Built: a `GET` runs `sessions.tokens` and `<Service>.keys` itself, and the record and OpenAPI describe the `IssuedToken` and `IssuedKey` it sends ([Service credentials](08-identity.md#service-credentials)). |
| Map layers | Built: a route may send a `FeatureCollection<G, P>` bare, its properties held to what an `Output` may hold and, where an action returns it, to the fields every caller may read ([Field restrictions](09-policy.md#field-restrictions)); OpenAPI describes RFC 7946's object and the record names it with its type arguments. A `GET` sends one a query gives ([Reads and writes](06-reads-and-writes.md), "A query giving a map layer"), held to field policy where the query is declared. |
| Sending raw bytes | Built: `sends:` on an `Output` of one `Bytes` field, on the native and Workers hosts and in the interpreter, with `Content-Length`, `HEAD`, repeats under a key, OpenAPI and the record ([Sending raw bytes](#sending-raw-bytes), and `route.sends_invalid`). |
| Answers that never change | Built: `cache: immutable` writes `Cache-Control` on a 200 ([Answers that never change](#answers-that-never-change), and `route.cache_invalid`). |
| `settle:` | Built: a route waits for the work its action set off ([Waiting for follow-on work](#waiting-for-follow-on-work), and `route.settle_invalid`). |
| Streaming | Built: a route whose action returns an `AiStream` sends a model's answer as server-sent events ([Streaming a model's answer](#streaming-a-models-answer), and `route.stream_invalid`). |
| Failure wording from a build | Built: `jadpo check` writes `<api>.failures.<locale>.json` beside each OpenAPI document, and `jadpo build` copies each served API's beside its deployable, in `build/target/<deployable>/openapi/` ([`jadpo build`](14-tooling.md#jadpo-build)). |
| `x-jadpo-events` | Built: each API's document carries it ([The `x-jadpo` fields](#the-x-jadpo-fields)), and the OpenAPI importer reads it into the package's `webhooks:` and its events, each holding its payload as `data` ([Receiving its events](11-integrations.md#receiving-its-events)). |
| Rate limits | Built: a route's own `rate_limit:` and an API's, counted in the Redis store `rate_limits:` names, natively and on Workers ([Rate limits](16-built-in-services.md#rate-limits)). |
| Classifying breaking changes and their acceptances | Built ([Acceptances](18-records-and-manifest.md#acceptances)). |
| Conditional headers | Built: `If-Match` and `If-Unmodified-Since` answered 412 `precondition_failed` by the runtime's HTTP component once the route is found, before anything runs, on any method; `If-None-Match` and `If-Modified-Since` change nothing ([Conditional headers](#conditional-headers)). |
| A `HEAD` keeping no events | Built: a `HEAD` of a `GET` that runs an action runs it and sends its head, keeping none of the events it emits ([A `GET` that runs an action](#a-get-that-runs-an-action)). |
| The `Jadpo-Revision` header | Built: each successful write of an app with a cache answers with its revision as a header and a cookie, which a later read sends back to skip what a cache kept before it ([Write revisions](#write-revisions)). |
| Calls from another origin | Built: an API's `allowed_origins:` lists `Url` settings and fixed origins of other schemes; the runtime answers a listed origin's requests and preflights with CORS headers, never `*`, sends `Vary: Origin` on every response of such an API, accepts a listed origin's cookie writes and sends it the session's CSRF token, natively and on Workers ([Calls from another origin](#calls-from-another-origin)). |
| A TypeScript client | Built: `jadpo client ts` writes a client from an API's document, and `jadpo check` finds one in the same repository out of date or edited ([A TypeScript client](#a-typescript-client)). Ids aren't typed per entity: every id is a `string`. |
| WebSocket routes | Built: `WEBSOCKET` entries, their checks (`route.websocket_invalid`), the upgrade signed in and held to policy, each message's action and its reply or failure, the `opened:` and `closed:` actions, repeats by `id`, the checks each minute, the limits and close codes, the drain, OpenAPI's `x-jadpo-websocket`, the record and `socket { }` in tests, natively, interpreted and compiled, and in `jadpo dev` ([WebSockets](#websockets)). A socket's channel, `subscribe:`, `.received` and a refusal to hear it are [Channels](12-jobs-and-events.md#channels)' row. |
| Sockets the client only listens on | Built: a `WEBSOCKET` route with `subscribe:` and no `input:`, its `opened:` and `closed:`, a message holding `data` answered with a `failure`, `invalid_request`, OpenAPI's and the record's `channel` alone, and `.send` in a route test `semantic.request_invalid`; interpreted, compiled, in `jadpo dev` and on Workers ([What a WebSocket route holds](#what-a-websocket-route-holds)). |
| WebSockets on Workers | Built: a SQLite-backed Durable Object for each channel's key, by name, holding its sockets with hibernation, the upgrade handed to it, `{"type":"ping"}` answered by its auto-response, the minute's checks and the silence closing from its alarm, `opened:` and `closed:` run in it, a channel's messages handed to it in `waitUntil` once the action commits, and the Wrangler file's `durable_objects` binding and `migrations` entry ([Where it runs](#where-it-runs)). |
| Typed sockets in the TypeScript client | Built: `jadpo client ts` writes a socket for each `WEBSOCKET` route, typed by its input, its reply and its channel's message, which sends each message with an `id` and resolves with its reply or failure, calls back for each channel message, pings every 30 seconds and opens again after a drop, but not after 1008 ([OpenAPI, the record and the client](#openapi-the-record-and-the-client)). |
| Actions as tools for agents | Built: a `tools` declaration serves actions and queries as MCP tools at `<prefix>/mcp`, signed in by OAuth tokens issued for the endpoint, with protected-resource metadata, self-registering clients and clients named by a metadata document, per-client limits and the `mcp.tool_called` log, interpreted and compiled ([Actions as tools for agents](#actions-as-tools-for-agents)). |

## Errors

Every error this page's routes and APIs can produce, with an example that
triggers it and the compiler's real output. Most examples are one loose
file, checked without a project's layout rules, so the route sits beside
what it runs; in a project each lives in its own folder.

- [`syntax.expected_http_method`](../errors/syntax.expected_http_method.md)
- [`route.item_unknown`](../errors/route.item_unknown.md)
- [`route.item_duplicate`](../errors/route.item_duplicate.md)
- [`route.run_required`](../errors/route.run_required.md)
- [`route.run_invalid`](../errors/route.run_invalid.md)
- [`route.run_kind`](../errors/route.run_kind.md)
- [`route.argument_invalid`](../errors/route.argument_invalid.md)
- [`route.binding_unused`](../errors/route.binding_unused.md)
- [`route.output_required`](../errors/route.output_required.md)
- [`route.output_mismatch`](../errors/route.output_mismatch.md)
- [`route.output_not_output`](../errors/route.output_not_output.md)
- [`route.output_unexpected`](../errors/route.output_unexpected.md)
- [`route.input_not_input`](../errors/route.input_not_input.md)
- [`route.query_field_unsupported`](../errors/route.query_field_unsupported.md)
- [`route.status_invalid`](../errors/route.status_invalid.md)
- [`route.deadline_invalid`](../errors/route.deadline_invalid.md)
- [`route.sends_invalid`](../errors/route.sends_invalid.md)
- [`route.cache_invalid`](../errors/route.cache_invalid.md)
- [`route.settle_invalid`](../errors/route.settle_invalid.md)
- [`route.stream_invalid`](../errors/route.stream_invalid.md)
- [`route.websocket_invalid`](../errors/route.websocket_invalid.md)
- [`route.authentication_invalid`](../errors/route.authentication_invalid.md)
- [`route.placeholder_type`](../errors/route.placeholder_type.md)
- [`route.placeholder_duplicate`](../errors/route.placeholder_duplicate.md)
- [`route.path_overlap`](../errors/route.path_overlap.md)
- [`route.prefix_required`](../errors/route.prefix_required.md)
- [`route.api_unknown`](../errors/route.api_unknown.md)
- [`route.header_name_invalid`](../errors/route.header_name_invalid.md)
- [`route.header_credential`](../errors/route.header_credential.md)
- [`route.header_duplicate`](../errors/route.header_duplicate.md)
- [`route.header_not_scalar`](../errors/route.header_not_scalar.md)
- [`route.secret_outside_body`](../errors/route.secret_outside_body.md)
- [`route.prefix_api`](../errors/route.prefix_api.md)
- [`api.prefix_required`](../errors/api.prefix_required.md)
- [`tools.item_invalid`](../errors/tools.item_invalid.md)
- [`tools.action_invalid`](../errors/tools.action_invalid.md)
- [`tools.action_confirmed`](../errors/tools.action_confirmed.md)
- [`tools.signature_invalid`](../errors/tools.signature_invalid.md)
- [`tools.api_invalid`](../errors/tools.api_invalid.md)
- [`tools.provider_required`](../errors/tools.provider_required.md)
- [`api.prefix_overlap`](../errors/api.prefix_overlap.md)
- [`api.idempotency_invalid`](../errors/api.idempotency_invalid.md)
- [`api.authentication_invalid`](../errors/api.authentication_invalid.md)
- [`api.route_needs_sign_in`](../errors/api.route_needs_sign_in.md)
- [`api.serve_openapi_invalid`](../errors/api.serve_openapi_invalid.md)
- [`api.allowed_origins_invalid`](../errors/api.allowed_origins_invalid.md)
- [`api.origin_cookie_only`](../errors/api.origin_cookie_only.md)
- [`api.setting_unknown`](../errors/api.setting_unknown.md)

