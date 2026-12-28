# Deploy to Cloudflare Workers
<!-- topic: guide-deploy-to-workers -->

This guide deploys a book catalogue to Cloudflare Workers, where it reaches
its PostgreSQL database through Hyperdrive, Cloudflare's service that keeps
database connections open. `jadpo build` builds the app as WebAssembly, with
everything Wrangler, Cloudflare's command-line tool, needs to deploy it.

You need:

- **A Cloudflare account.** Check Cloudflare's pricing for which plan
  includes Workers and Hyperdrive.
- **Wrangler.** It needs Node.js; run it with `npx wrangler`, which
  fetches it the first time. `npx wrangler login` opens your browser to
  sign in to Cloudflare.
- **A PostgreSQL database reachable from the internet**, such as one
  from a hosted PostgreSQL provider. One on your own machine won't do,
  since Cloudflare can't reach it.

You start from an app with a `Book` entity and routes that add a book and
read one back. [Build an API](01-build-an-api.md) shows how to write those.

```jadpo check project=guide-workers file=domains/books/entities/book.jadpo hidden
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

```jadpo check project=guide-workers file=domains/books/types/new_book.jadpo hidden
use books/entities { Book }

/// What a caller sends to add a book.
type NewBook = Input {
    title: Book.title
    author: Book.author
}
```

```jadpo check project=guide-workers file=domains/books/types/book_view.jadpo hidden
use books/entities { Book }

/// A book, as the API sends it.
type BookView = Output {
    pick: [Book.id, Book.title, Book.author, Book.added_at]
}
```

```jadpo check project=guide-workers file=domains/books/actions/add_book.jadpo hidden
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

```jadpo check project=guide-workers file=domains/books/queries/book_by_id.jadpo hidden
use books/entities { Book, BookNotFound }
use books/types { BookView }

/// One book.
query book_by_id(book_id: Book.id) fails BookNotFound -> BookView {
    from: Book
    where: Book.id == book_id
    missing: BookNotFound
}
```

```jadpo check project=guide-workers file=domains/books/routes/books.jadpo hidden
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

## Say what to build

The database's address is a setting, so it isn't written in your code.
`config { }` and `PostgresUrl`, a standard type, are built into Jadpo, and the
name `database_url` is yours.

`config.jadpo`:

```jadpo check project=guide-workers file=config.jadpo
config {
    /// The PostgreSQL database the app keeps its data in.
    database_url: PostgresUrl
}
```

`app.jadpo` names the database and the program to build. `main` and `limits` are
names you choose for its two connections, and `web` is a name you choose for the
program. `Driver`, `Target` and `rate_limits:` are built in.

`app.jadpo`:

```jadpo check project=guide-workers file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        limits: {
            driver: Driver.cloudflare_rate_limits
            namespace: 1001
        }
    }
    rate_limits: {
        store: limits
    }
    deployables: {
        web: {
            serves: [main]
            target: Target.wasm
        }
    }
}
```

| Line | What it does |
|---|---|
| `main: {` | Names the connection to your database. |
| `url: config.database_url` | Reads its address from the setting. |
| `limits: {` | Names a connection for counting requests. |
| `driver: Driver.cloudflare_rate_limits` | Has Cloudflare's rate-limiting binding keep the counts. |
| `namespace: 1001` | A number you choose. Cloudflare needs an id for each limit, and Jadpo numbers them from this one. |
| `store: limits` | Counts every route's requests through the `limits` connection. |
| `deployables: {` | Lists the programs the app is built into. Without it there is one, `app`, built as a server program. |
| `serves: [main]` | Makes `web` answer the routes of the API called `main`. |
| `target: Target.wasm` | Builds it for Workers. |

Every route is rate-limited. A server program counts requests in its own
memory, but a Worker runs in many places at once, so Cloudflare keeps the
counts.

An app that sends email or has subscribers or schedules also says the
Worker runs them: `runs: [Trigger.subscribers, Trigger.schedules]`.

## Build it

```sh
jadpo build
```

```text
  worker: build/target/web/wrangler.json
  module: build/target/web/web.wasm
  size: 7.2 MB, 2.7 MB gzipped
  database: DATABASE_URL through Hyperdrive, no id
  build: b_0ccbb5029fcf
  serves: main
  commit: none
  settings: DATABASE_URL

alert: `DATABASE_URL` has no Hyperdrive id: create one with caching off and build with it in `JADPO_HYPERDRIVE_DATABASE_URL`
alert: Built from files git doesn't track: no commit explains its events

built: web, wasm in 61.7 s

next: jadpo migrate apply  it starts only once its database has every migration
```

`build/target/web/` now holds the Worker: the WebAssembly module, the
JavaScript that loads it, and `wrangler.json`. It names the Worker after
your project's folder and lists the two limits Jadpo counts, numbered
from your `namespace:`. A secret setting with no default would be listed
there too, as one the Worker needs.

## Connect the database through Hyperdrive

A Worker keeps no connection to your database open between requests,
and opening one for each request is slow. Hyperdrive keeps connections
open and hands one to each request.
Create one for your database with caching off, since a cache could
answer a read with data that has since changed. Keep the database's
address in a file only you can read, such as `~/books-app.env`, holding
`DATABASE_URL=<your database's address>`, and load it from there so it isn't
typed into your shell:

```sh
(set -a; . ~/books-app.env; npx wrangler hyperdrive create books \
  --connection-string="$DATABASE_URL" --caching-disabled)
```

Wrangler prints the new Hyperdrive's id. Build again with it:

```sh
JADPO_HYPERDRIVE_DATABASE_URL=<the id Wrangler printed> jadpo build
```

## Deploy

Apply the migrations to the database first:

```sh
(set -a; . ~/books-app.env; jadpo migrate apply)
```

A hosted provider's address often ends in settings such as
`?sslmode=require`. Remove them: Jadpo refuses an address that sets TLS
itself, since its connection decides, and it always uses TLS to a database
on another machine. Use the provider's direct address, not its pooled one.

On Workers, settings are kept by Cloudflare, as the Worker's secrets.
`jadpo config push` stores them. It asks Cloudflare which settings the
Worker already has, then asks you, at a prompt, for each one it lacks:

```sh
jadpo config push --workers web
```

The database's address is the Hyperdrive binding, so this app has nothing
else to store and the command says so. An app with more settings is asked
for each one without a default. A secret is typed where it isn't shown, and
each value is checked before anything is stored. A setting with a default
keeps it; name it with `--set <setting>` to give it another value. Run
`jadpo config push --workers web --dry-run` to see how each setting stands
without being asked anything.

Then deploy from the Worker's folder:

```sh
cd build/target/web
npx wrangler deploy
```

Wrangler prints the Worker's address, which answers the same routes and
health check as the server program.

## Read more

[A Workers deployable](../language/14-tooling.md#a-workers-deployable),
[Declared deployables](../language/14-tooling.md#declared-deployables)
and [Rate limits on Workers](../language/16-built-in-services.md#rate-limits-on-workers).
