# Call an outside API
<!-- topic: guide-call-an-outside-api -->

This guide looks up a book's details, by its ISBN, at a book-data service
called Open Shelf.

Jadpo calls another service through two things: a typed description of its
API, called a provider package, and a connection that says where to reach
it and with which key. Your code then calls the service like any other
function, and each way it can fail is a failure you handle.

You start from an app with one domain, `books`. Open Shelf is made up
for this guide; for a real service, use its documentation, or import its
OpenAPI document (below).

## Describe the service

The app's own description of a service is a package in
`shared/providers/<name>/v<version>/`, one folder per version of the
service's API.

`shared/providers/open_shelf/v1/package.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/package.jadpo
/// Details of published books, from Open Shelf.
package OpenShelf.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

`OpenShelf` is the name your code uses for the service, and `v1` the version
of its API. `licence:` is the licence the package is under, and `jadpo:` the Jadpo
release line it is written for.

`provider.jadpo` says how the API is reached:

`shared/providers/open_shelf/v1/provider.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/provider.jadpo
/// How Open Shelf's API is reached and called.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.open-shelf.example"
        sandbox: "https://sandbox.open-shelf.example"
    }
    credential: CredentialScheme.bearer
    error_code: "error.code"
}
```

| Line | What it does |
|---|---|
| `protocol: Protocol.json_http` | The API takes and gives JSON over HTTP. |
| `live:` | The service's real address. |
| `sandbox:` | The address of its test copy. |
| `credential: CredentialScheme.bearer` | Sends the key as a bearer token. |
| `error_code: "error.code"` | Where a refusal's code is in the error body the service sends back. |

Next come the types the API takes and gives, each `public` so the app can use
them. Every field the package sends says whether it can hold personal
data: a category such as `personal: PersonalData.contact` where it may, or
`personal: none` where it never does, as a book's ISBN never does
([What a package sends](../language/15-personal-data.md#what-a-package-sends)):

`shared/providers/open_shelf/v1/types/isbn_lookup.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/types/isbn_lookup.jadpo
/// Which book to look up.
public type IsbnLookup = Object {
    isbn: Text {
        min_length: 10
        max_length: 13
        personal: none
    }
}
```

`shared/providers/open_shelf/v1/types/published_book.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/types/published_book.jadpo
/// A published book, as Open Shelf describes it.
public type PublishedBook = Object {
    title: Text {
        max_length: 500
    }
    author: Text {
        max_length: 200
    }
    pages: Int? {
        min: 1
    }
}
```

Each error code the service documents is a failure, named so that its
code, `not_published`, is the one the service sends:

`shared/providers/open_shelf/v1/failures/not_published.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/failures/not_published.jadpo
/// Open Shelf knows no book with that ISBN.
public type NotPublished = Failure {
    kind: FailureKind.not_found
    message: "No book has that ISBN."
}
```

An operation is one call: its method and path, its input and output,
and the failures it can give. `{isbn}` in the path is filled from the
input's field of that name.

`shared/providers/open_shelf/v1/resources/books.jadpo`:

```jadpo check project=guide-outside-api file=shared/providers/open_shelf/v1/resources/books.jadpo
public resource books {
    /// One book, by its ISBN.
    retrieve: {
        method: HttpMethod.get
        path: "/v1/books/{isbn}"
        input: IsbnLookup
        output: PublishedBook
        failures: [NotPublished]
        source: PackageSource.written
        docs: "https://docs.open-shelf.example/books"
    }
}
```

| Line | What it does |
|---|---|
| `public resource books {` | Names a group of operations, `books`. |
| `retrieve: {` | Names the operation, so code calls `books.retrieve`. |
| `path: "/v1/books/{isbn}"` | The path, with `{isbn}` filled from the input. |
| `input: IsbnLookup` | What the call takes. |
| `output: PublishedBook` | What it gives back. |
| `failures: [NotPublished]` | The ways it can fail. |
| `source: PackageSource.written` | Says a person or an agent wrote this from the service's documentation. |
| `docs:` | Where that documentation is, so a reviewer can check it. |

An operation that changes something at the service also says
`changes: true`, and whether it is safe to repeat.

## Connect to it

`app.jadpo`:

```jadpo check project=guide-outside-api file=app.jadpo
application {
    connections: {
        shelf: {
            package: OpenShelf.v1
            domains: [books]
            credential: config.open_shelf_api_key
            environment: config.open_shelf_environment
        }
    }
}
```

| Line | What it does |
|---|---|
| `shelf: {` | Names the connection, for code to call. |
| `package: OpenShelf.v1` | The description it uses. |
| `domains: [books]` | The domains that may call it. |
| `credential: config.open_shelf_api_key` | The key, from a setting. |
| `environment: config.open_shelf_environment` | Whether to use the sandbox or the live service, from a setting. |

Both settings go in `config.jadpo`:

`config.jadpo`:

```jadpo check project=guide-outside-api file=config.jadpo
config {
    /// Open Shelf's API key.
    open_shelf_api_key: Text {
        secret: true
    }
    /// Open Shelf's sandbox or its live API.
    open_shelf_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

The key is a secret: only the connection reads it, and it never appears
in a log or an error. On your machine, `jadpo config set
open_shelf_api_key` asks for it at a prompt.

## Call it

`domains/books/failures/unknown_isbn.jadpo`:

```jadpo check project=guide-outside-api file=domains/books/failures/unknown_isbn.jadpo
/// No published book has the ISBN given.
type UnknownIsbn = Failure {
    kind: FailureKind.not_found
    message: "No published book has that ISBN."
}
```

`domains/books/types/book_details.jadpo`:

```jadpo check project=guide-outside-api file=domains/books/types/book_details.jadpo
/// What the library shows about a book before adding it.
type BookDetails = Output {
    title: Text {
        max_length: 500
    }
    author: Text {
        max_length: 200
    }
}
```

`domains/books/actions/look_up_book.jadpo`:

```jadpo check project=guide-outside-api file=domains/books/actions/look_up_book.jadpo
use app { shelf }
use books/types { BookDetails }
use books/failures { UnknownIsbn }
use shared/providers/open_shelf

/// Looks a book up by its ISBN, to fill in the form for adding it.
action look_up_book(isbn: OpenShelf.IsbnLookup.isbn) fails UnknownIsbn -> BookDetails {
    var found: OpenShelf.PublishedBook = attempt shelf.books.retrieve(
        OpenShelf.IsbnLookup {
            isbn: isbn
        }
    ) {
        not_published: UnknownIsbn
    }
    return BookDetails {
        title: found.title
        author: found.author
    }
}
```

| Line | What it does |
|---|---|
| `use app { shelf }` | Brings in the connection. |
| `use shared/providers/open_shelf` | Brings in the package, for its types. |
| `var found: OpenShelf.PublishedBook = attempt shelf.books.retrieve(` | Calls the service, and names its answer `found`. |
| `OpenShelf.IsbnLookup {` | Builds the operation's input. |
| `not_published: UnknownIsbn` | Turns the service's failure, named by its code, into your own. |
| `return BookDetails {` | Answers with only what the library shows. |

The compiler makes you handle every failure the operation gives, so a
refusal you didn't plan for can't reach a caller by accident.

A read like this one is retried for you when the service is briefly
unavailable, and no call is made while the action holds a database
transaction open.

Run `jadpo records update`. It writes `network.jadpo_record`, the
committed list of every outside address the app can reach, so adding a
host shows in review:

`network.jadpo_record` (written by `jadpo records update`):

```text
// Generated by Jadpo from the hosts the app can reach; update it with `jadpo records update`, never by hand.
record network 1

connection shelf
    for OpenShelf.v1
    host https://api.open-shelf.example
    host https://sandbox.open-shelf.example
```

Then check:

```sh
jadpo check
```

```text
Not yet confirmed
  Record each with `jadpo package record`, which checks a sandbox answer
  against its types (agent)
    shelf.books.retrieve
checked: 1 unconfirmed, 12 files
```

The check passes. "Not yet confirmed" means no real answer from the
service has been checked against the types you wrote. With a sandbox key
in `.env.local`, `jadpo package record shelf books.retrieve --input
'{"isbn": "9780141439549"}'` calls the sandbox once, checks the answer,
and keeps it, with its values replaced by placeholders, as a recording
in the package. It refuses a connection whose environment is live.

## Test it

A test never calls the service. `fakes:` gives the answers each call
gets, in order: a value of the operation's output type, or a failure's
code:

`domains/books/actions/look_up_book.test.jadpo`:

```jadpo check project=guide-outside-api file=domains/books/actions/look_up_book.test.jadpo
use app { shelf }
use books/types { BookDetails }
use books/failures { UnknownIsbn }
use shared/providers/open_shelf

test "a published book's details come back" {
    fakes: {
        shelf.books.retrieve: [
            OpenShelf.PublishedBook {
                title: "Middlemarch"
                author: "George Eliot"
                pages: 880
            }
        ]
    }
    var details: BookDetails = attempt look_up_book("9780141439549")
    assert details.title == "Middlemarch"
}

test "an ISBN nobody published is the library's own failure" {
    fakes: {
        shelf.books.retrieve: [not_published]
    }
    assert look_up_book("9780000000000") fails UnknownIsbn
}
```

```sh
jadpo test
```

```text
tested: 2 passed, 2 action tests
```

In `jadpo dev`, every call is faked too, so nothing leaves your machine
and you need no key: a call gets its recording, or else a made-up value
of its output type. List operations in `development: { sandbox: [...] }`
on the connection to send them to the service's sandbox instead.

## Check it against the sandbox on a schedule

A fake answers as your types say the service answers, so it can't show
the day the service changes. `jadpo test --kind contract` runs the same
tests against the sandbox: each test that reaches `shelf` sends every
call its `fakes:` doesn't script through the connection, with the key
and environment `jadpo dev` reads, and the scripted calls stay scripted.
So "a published book's details come back" would need its `fakes:`
removed to reach the sandbox. A connection whose environment is `live`
is refused, and so is one whose key nothing sets.

`books.retrieve` was written from Open Shelf's documentation and no
recording confirms it yet, so the run also fails if no test sends it to
the sandbox. A recording, or a test that calls it unscripted, settles
that.

`jadpo ci init github` writes the scheduled job for you, beside the
workflow that runs your checks on every push:
`.github/workflows/jadpo-contract.yml` runs the contract run every Monday
and when you start it by hand, never on a pull request. It names the
sandbox key as a repository secret and holds no value itself:

```yaml
      - name: Run the tests against the sandboxes
        run: jadpo test --kind contract
        env:
          OPEN_SHELF_API_KEY: ${{ secrets.OPEN_SHELF_API_KEY }}
          OPEN_SHELF_ENVIRONMENT: ${{ secrets.OPEN_SHELF_ENVIRONMENT }}
```

The command lists each secret to add, under Settings → Secrets and
variables → Actions in GitHub. Add `OPEN_SHELF_API_KEY` with the sandbox
key; the environment has a default, so its secret can be left out. A run
with the key's secret missing fails, naming `OPEN_SHELF_API_KEY`, and
sends nothing. On another CI service, run `jadpo test --kind contract` on
a schedule with the same variables set from its secrets.

A failed run is a failed job, so the service's change reaches you as a
failing check rather than as your users' errors. An app with tables
needs PostgreSQL in the job too, as its other test jobs do
([The test database](../language/13-testing.md#the-test-database)).

## When the service publishes an OpenAPI document

`jadpo package import openapi <file> --as OpenShelf.v1` writes the
package from it, mapping fields to Jadpo's standard types where they
fit. `jadpo check` then lists each type the app's calls reach for you
to review against the service's documentation, and you mark each one
reviewed in `provider.jadpo`.

## Read more

[Kinds of package](../language/11-integrations.md#kinds-of-package),
[Connecting in app.jadpo](../language/11-integrations.md#connecting-in-appjadpo),
[Calling](../language/11-integrations.md#calling),
[Tests and fakes](../language/11-integrations.md#tests-and-fakes),
[Against the sandbox: the contract run](../language/11-integrations.md#against-the-sandbox-the-contract-run),
[Provider calls in development](../language/11-integrations.md#provider-calls-in-development)
and [Several changing calls through a package](../language/11-integrations.md#several-changing-calls-through-a-package).
To call the service from a route, see [Build an API](01-build-an-api.md);
an action that reads no stored record needs a line in `policy.jadpo`
saying who may run it.
