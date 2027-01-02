# Build an API
<!-- topic: guide-build-an-api -->

By the end of this guide you'll have an API with three routes: one that says
hello, one that adds a book to a catalogue, and one that reads it back. Each route
says what it takes in, what it sends back and what it runs. Jadpo checks the
requests, turns failures into HTTP errors and writes the API's OpenAPI document.

The first route needs nothing but a project. For the other two you start from an app with a `Book` entity, an action `add_book` that
stores one, and a query `book_by_id` that reads one.
[Store and change a record](02-store-and-change-a-record.md) and
[Query records](03-query-records.md) show how to write those.

```jadpo check project=guide-api file=app.jadpo hidden
application {}
```

```jadpo check project=guide-api file=domains/books/entities/book.jadpo hidden
/// A book the library lends.
entity Book {
    id: Uuid
    title: Text {
        min_length: 1
        max_length: 200
    }
    author: Text {
        min_length: 1
        max_length: 100
    }
    added_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=guide-api file=domains/books/actions/add_book.jadpo hidden
use books/entities { Book }
use books/types { BookView, NewBook }

/// Adds a book to the catalogue.
action add_book(input: NewBook) -> BookView {
    var book: Book = Book.create {
        set: {
            title: input.title
            author: input.author
        }
    }
    return BookView {
        id: book.id
        title: book.title
        author: book.author
        added_at: book.added_at
    }
}
```

```jadpo check project=guide-api file=domains/books/queries/book_by_id.jadpo hidden
use books/entities { Book, BookNotFound }
use books/types { BookView }

/// One book.
query book_by_id(book_id: Book.id) fails BookNotFound -> BookView {
    from: Book
    where: Book.id == book_id
    missing: BookNotFound
}
```

## Start with one route

A route says what it sends back and what it runs. It goes in a route group, in a
domain's `routes/` folder, and the group's `prefix:` starts every path in it.

`domains/books/routes/greetings.jadpo`:

```jadpo check project=guide-api file=domains/books/routes/greetings.jadpo
use books/types { Greeting }
use books/actions { greet }

/// The catalogue's front door.
routes Greetings {
    prefix: /greetings

    /// Says hello.
    GET / {
        authentication: RouteAuthentication.none
        output: Greeting
        run: greet()
    }
}
```

| Line | What it does |
|---|---|
| `routes Greetings {` | Starts a group of routes, with a name you choose. |
| `prefix: /greetings` | Starts every path in the group with `/greetings`. |
| `GET / {` | Adds a route for `GET /greetings`. |
| `authentication: RouteAuthentication.none` | Lets anyone call it. Without this line, a route needs a signed-in caller. |
| `output: Greeting` | The type of what it sends back. |
| `run: greet()` | The action it runs. |

`RouteAuthentication` is built into Jadpo. `Greeting` and `greet` are yours, in the
files below.

What the route sends back is a type built on `Output`, which lists its fields.

`domains/books/types/greeting.jadpo`:

```jadpo check project=guide-api file=domains/books/types/greeting.jadpo
/// What the catalogue says to anyone who asks.
type Greeting = Output {
    message: Text
}
```

What it runs is an action.

`domains/books/actions/greet.jadpo`:

```jadpo check project=guide-api file=domains/books/actions/greet.jadpo
use books/types { Greeting }

/// Says hello.
action greet() -> Greeting {
    return Greeting {
        message: "Welcome to the catalogue"
    }
}
```

An action takes its permission from the stored records it touches. This one touches
none, so one line of `policy.jadpo`, at the root of the project, says who may run it.
`Access.public` means anyone.

`policy.jadpo`:

```jadpo check project=guide-api file=policy.jadpo
use books

policy {
    actions: {
        books.greet: [Access.public]
    }
}
```

## Say what comes in and what goes out

A book's routes take data in as well. A route's input is a type built on `Input`, and
its output a type built on `Output`. Each lists its fields; a field can take its type,
rules included, from an entity's field, so an input refuses the same values the
database would.

`domains/books/types/new_book.jadpo`:

```jadpo check project=guide-api file=domains/books/types/new_book.jadpo
use books/entities { Book }

/// What a caller sends to add a book.
type NewBook = Input {
    title: Book.title
    author: Book.author
}
```

`domains/books/types/book_view.jadpo`:

```jadpo check project=guide-api file=domains/books/types/book_view.jadpo
use books/entities { Book }

/// A book, as the API sends it.
type BookView = Output {
    pick: [Book.id, Book.title, Book.author, Book.added_at]
}
```

`pick:` sends exactly the entity's fields it names, with their types. A
field you add to `Book` later stays private until you pick it.

## Add the routes

`domains/books/routes/books.jadpo`:

```jadpo check project=guide-api file=domains/books/routes/books.jadpo
use books/entities { Book }
use books/types { BookView, NewBook }
use books/actions { add_book }
use books/queries { book_by_id }

/// The library's catalogue.
routes Books {
    prefix: /books

    /// Adds a book.
    POST / {
        authentication: RouteAuthentication.none
        input: NewBook
        output: BookView
        status: SuccessStatus.created
        run: add_book(input)
    }

    /// One book.
    GET /{book_id: Book.id} {
        authentication: RouteAuthentication.none
        output: BookView
        run: book_by_id(book_id)
    }
}
```

| Line | What it does |
|---|---|
| `POST / {` | Adds a route for `POST /books`. |
| `input: NewBook` | Checks the request's JSON body against `NewBook` before the action runs. |
| `status: SuccessStatus.created` | Answers `201`. Without it a route answers `200`. |
| `run: add_book(input)` | Runs the action with the checked body. |
| `GET /{book_id: Book.id} {` | Adds a route whose path ends in an id. `{book_id: Book.id}` is a placeholder with its type. |
| `run: book_by_id(book_id)` | Runs the query with the id from the path. |

A body that doesn't fit `NewBook` is answered `422 invalid_input`, listing each
field's problem, and never reaches the action. A path value that isn't a valid id is
a `422` too.

Anyone can call these two routes for now. [Add sign-in](05-add-sign-in.md) takes
`authentication: RouteAuthentication.none` away again.

`book_by_id` can fail with `BookNotFound`, the failure Jadpo declares
for every entity, so the route answers `404 book_not_found` for a book
that isn't there. [Handle failures](04-handle-failures.md) declares
failures of your own.

## Write the API record

Each API keeps a committed record of its routes, fields and failure
codes, so every change a client would notice shows as a diff of one
file. You never write it: `jadpo check` writes it whenever it disagrees
with the routes (in CI it fails instead), and `jadpo api update` writes
it on its own.

```sh
jadpo api update
```

```text
Wrote api/main.jadpo_record
    version  030840e864d3

next: git diff api/  shows what changed for the API's clients
```

`api/main.jadpo_record` (written by `jadpo api update`, never edited by
hand):

```text
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

POST /books
    authentication none
    input NewBook (body)
    output BookView
    status 201

GET /books/{book_id: Uuid}
    authentication none
    output BookView
    status 200
    fails book_not_found

GET /greetings
    authentication none
    output Greeting
    status 200

GET /openapi.json
    generated openapi
    authentication none
    status 200

output BookView
    added_at: Instant
    author: Text { min_length: 1, max_length: 100 }
    id: Uuid
    title: Text { min_length: 1, max_length: 200 }

output Greeting
    message: Text

input NewBook
    author: Text { min_length: 1, max_length: 100 }
    title: Text { min_length: 1, max_length: 200 }

failure book_not_found
    status 404
```

The app declares no API of its own, so it has one, called `main`.
`GET /openapi.json` is Jadpo's: it serves the API's OpenAPI document.
After every change to a route or a type it uses, `jadpo check` writes it
again; commit the record with the code. A change that breaks
clients, such as removing a field, also needs a person's sign-off;
[Approve a risky change](09-get-a-sign-off.md) covers that.

## Call it

```sh
jadpo dev
```

```text
jadpo dev, started 10:46:31
listening on http://localhost:3000
    routes    4 routes
    database  disposable PostgreSQL, gone when dev stops
    console   http://localhost:3001 · what each request did
serving: saves reload, press ctrl-c to quit
```

In another terminal, call the first route:

```sh
curl http://localhost:3000/greetings
```

```text
{"message":"Welcome to the catalogue"}
```

Add a book:

```sh
curl -i -X POST http://localhost:3000/books \
  -H 'content-type: application/json' \
  -d '{"title": "Middlemarch", "author": "George Eliot"}'
```

```text
HTTP/1.1 201 Created
content-type: application/json
x-request-id: req_449f27296665cedd
content-length: 129
date: Sat, 31 Oct 2026 10:46:33 GMT

{"id":"01a19191-7b3e-7b55-a9a4-9b723e457c37","title":"Middlemarch","author":"George Eliot","added_at":"2026-10-31T10:46:33.022Z"}
```

Read it back with the id it gave you; yours differs:

```sh
curl http://localhost:3000/books/01a19191-7b3e-7b55-a9a4-9b723e457c37
```

```text
{"id":"01a19191-7b3e-7b55-a9a4-9b723e457c37","title":"Middlemarch","author":"George Eliot","added_at":"2026-10-31T10:46:33.022Z"}
```

A book that isn't there is a `404`, in the error body every client
gets:

```text
{"error":{"code":"book_not_found","message":"Not found.","request_id":"req_0ba7b3845b9a0a4d"}}
```

## The OpenAPI document

`jadpo check` writes the API's OpenAPI 3.1 document to
`build/openapi/main.json`, and the app serves the same document at
`/openapi.json`. It lists every route with its input, its output, its
success status and the failures it can reach, and each `///` comment
becomes a description. Write a typed client from it
([Call your API from a web app](25-call-your-api-from-a-web-app.md)), or
open it in any OpenAPI viewer.

## Read more

[Route groups](../language/07-http.md#route-groups),
[Paths and placeholders](../language/07-http.md#paths-and-placeholders),
[One input](../language/07-http.md#one-input),
[Output and status](../language/07-http.md#output-and-status),
[How failures reach the client](../language/07-http.md#how-failures-reach-the-client),
[The public API record](../language/07-http.md#the-public-api-record) and
[OpenAPI](../language/07-http.md#openapi).
