# Deploy to your own server
<!-- topic: guide-deploy-natively -->

This guide builds a book catalogue into one program, applies its migrations
to a real database and runs it. The program needs nothing else installed
beside it, and runs on any Linux or macOS server with a PostgreSQL database.

You need PostgreSQL that the server can reach, and `jadpo` on the
machine you build on. You start from an app with a `Book` entity and routes
that add a book and read one back.
[Build an API](01-build-an-api.md) shows how to write those.

```jadpo check project=guide-native file=domains/books/entities/book.jadpo hidden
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

```jadpo check project=guide-native file=domains/books/types/new_book.jadpo hidden
use books/entities { Book }

/// What a caller sends to add a book.
type NewBook = Input {
    title: Book.title
    author: Book.author
}
```

```jadpo check project=guide-native file=domains/books/types/book_view.jadpo hidden
use books/entities { Book }

/// A book, as the API sends it.
type BookView = Output {
    pick: [Book.id, Book.title, Book.author, Book.added_at]
}
```

```jadpo check project=guide-native file=domains/books/actions/add_book.jadpo hidden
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

```jadpo check project=guide-native file=domains/books/queries/book_by_id.jadpo hidden
use books/entities { Book, BookNotFound }
use books/types { BookView }

/// One book.
query book_by_id(book_id: Book.id) fails BookNotFound -> BookView {
    from: Book
    where: Book.id == book_id
    missing: BookNotFound
}
```

```jadpo check project=guide-native file=domains/books/routes/books.jadpo hidden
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

## Name the database

`jadpo dev` and `jadpo test` start databases of their own. A deployed
app is told where its database is, through a connection called `main`,
the store every entity is kept in unless it says otherwise:

`app.jadpo`, changed. The `main` connection is new.

```jadpo check project=guide-native file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}
```

`driver: Driver.postgres` says it's a PostgreSQL database, and
`url: config.database_url` reads its address from a setting.

`config.jadpo`. The `database_url` setting is new.

```jadpo check project=guide-native file=config.jadpo
config {
    /// The PostgreSQL database the app keeps its data in.
    database_url: PostgresUrl
}
```

`PostgresUrl` is a database address, such as
`postgres://user:password@host:5432/books`. It holds a password, so it
is always a secret, and it has no default, so the program won't start
without it. On your machine, `jadpo dev` and `jadpo test` still start
their own database while `DATABASE_URL` isn't set.

## Build the program

```sh
jadpo build
```

```text
  binary: build/target/app/app
  build: b_bd8f8b62b3ed
  commit: none
  settings: DATABASE_URL

alert: Built from files git doesn't track: no commit explains its events

built: app, native in 101.0 s

next: jadpo migrate apply  it starts only once its database has every migration
```

The program is `build/target/app/app`. The first build fetches the Rust
compiler it needs, so it takes a few minutes. `build:` is an id for this
exact build, which every line the program logs carries. The alert says
the project isn't in git, so the build can't name its commit; commit
your project and it will. `settings:` lists the variables the program
reads.

## Put the settings in a file

The program reads its settings from its environment, never from
`.env.local`. Don't type them on the command line, where your shell's
history keeps them: put them in a file outside your project that only
you can read, with your editor.

`~/books-app.env`:

```text
DATABASE_URL=postgres://postgres@localhost:5433/books
```

```sh
chmod 600 ~/books-app.env
```

Use your own database's address. On a real server, set the same
variables wherever your host keeps secrets.

## Apply the migrations

Before the program first runs, and before each new build that brings
new migrations, apply them. This loads the file into the environment of
one command:

```sh
(set -a; . ~/books-app.env; jadpo migrate apply)
```

```text
Applied 1 migration to `main`
    20261020T1400_initial  applied
```

The program refuses to start against a database that is missing one of
its migrations.

## Run it

```sh
(set -a; . ~/books-app.env; build/target/app/app)
```

```text
{"address":"0.0.0.0:8080","build":"b_bd8f8b62b3ed","commit":null,"compiler":"X.Y.Z","database_connections":80,"deployable":"app","event":"runtime.started","modified":true,"target":"native","trigger":"native","unbuilt":[],"workers":10}
```

It writes one line of JSON for each thing worth logging, and listens on
port 8080; the variables `PORT` and `HOST` change that. A setting it
needs and doesn't have stops it at once, naming the setting but never
printing a value:

```text
{"build":"b_bd8f8b62b3ed","commit":null,"compiler":"X.Y.Z","deployable":"app","event":"runtime.startup_failed","modified":true,"problems":[{"message":"`DATABASE_URL` isn't set: `database_url` is required, so the app can't start without it.","problem":"setting_missing","setting":"database_url","variable":"DATABASE_URL"}],"target":"native"}
```

Every deployed app answers a health check, for your load balancer or
host to poll:

```sh
curl -i http://localhost:8080/health/live
```

```text
HTTP/1.1 200 OK
content-type: application/json
cache-control: no-store
x-request-id: req_d246e6a6b13b1c94
content-length: 17
date: Sat, 31 Oct 2026 11:03:38 GMT

{"status":"live"}
```

The routes answer as they do under `jadpo dev`. Ctrl-c, or the `SIGTERM`
a service manager sends, stops it cleanly: it finishes the requests it
has, then exits. The program runs the app's schedules and delivers its
events itself; [Run background work](07-run-background-work.md) covers
those.

## Keep it running on a server

The program runs on the kind of machine it was built on, so build on the
server itself, or on another with the same system and processor. A
program built on a Mac doesn't run on Linux.

On a Linux server with systemd, copy the program to `/opt/books/app` and
the settings to `/etc/books-app.env`, readable by root alone, and add two
lines to the settings, so only this machine can reach the program:

```text
HOST=127.0.0.1
PORT=8080
```

`/etc/systemd/system/books.service`:

```text
[Unit]
Description=The book catalogue
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/opt/books/app
EnvironmentFile=/etc/books-app.env
DynamicUser=yes
Restart=always
RestartSec=2

[Install]
WantedBy=multi-user.target
```

```sh
sudo systemctl enable --now books
journalctl --unit books --follow
```

It starts with the server, restarts if it stops, and `journalctl` shows
its log. People reach it through a proxy that serves HTTPS, which an app
with sign-in needs, since its session cookie is sent only over HTTPS.
[Caddy](https://caddyserver.com) gets and renews the certificate itself,
with this as its whole `/etc/caddy/Caddyfile`:

```text
books.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

Behind a proxy every request comes from the proxy's address, so say how to
find the client's, or they all share one rate limit
([Count clients behind a proxy](14-limit-how-often-a-route-is-called.md#count-clients-behind-a-proxy)).

To release a new version, keep the old program beside it, apply the new
one's migrations, replace `/opt/books/app` and run `sudo systemctl restart
books`. If the new version turns out wrong, put the old program back and
restart: it starts unless `jadpo migrate apply` said a build made before a
migration won't
([Going back to the build before](../language/05-data.md#going-back-to-the-build-before)).

## Give the database enough connections

The program opens at most 80 database connections, shared between its
workers. PostgreSQL allows 100 in all unless its `max_connections` says
otherwise, and keeps 3 of those for superusers. That leaves 17 for
migrations, `psql` and anything else you connect.

You need to change the number when:

- **You run more than one copy.** Each copy has a total of its own, and
  none knows of the others. Two copies can open 160, and so can the old
  and new version while a deploy overlaps them. Give each its part: for
  three copies on a database that allows 100, 30 each.
- **The database is far away.** A request holds its connection for every
  round trip it makes, so a long trip needs more connections for the same
  number of requests. Raise it, and `max_connections` with it.
- **The server has many cores.** 80 then leaves each worker one or two, or
  starts fewer workers, as the table below shows.

Set it in the program's environment, here in `/etc/books-app.env`:

```text
JADPO_DATABASE_CONNECTIONS=30
```

It is a whole number from 1 to 1000, and anything else stops the program as
it starts. `runtime.started` logs the number it uses as
`database_connections`.

The program opens connections as it needs them, and closes one that nothing
has used for 5 minutes. Each worker keeps one to each database, so the first
request after a quiet spell doesn't wait for a new one.

When every connection is in use, a request waits for one. It waits until
its route's deadline, 10 seconds unless the route sets another, and then
answers 504 `deadline_exceeded`. If you see those while the database is
idle, the number is too low. If you see 503 `unavailable` and PostgreSQL
logs `too many clients`, everything that connects to it together opens
too many.

Most requests use one connection at a time. In some programs one can need
a second beside it: a program with two PostgreSQL stores, or one that has a
first sign-in action, signs people in with magic links or a provider, limits
`ai` use or stores files. Each worker then keeps one of its connections for
work that already has one, so one request fewer starts there at once. A
program with more PostgreSQL stores keeps more.

A worker that can't have as many as one request may need isn't started.
This is what 80 gives, worked out rather than measured, as workers x
connections for each:

| Program | 12 cores | 16 cores | 32 cores | 64 cores |
|---|---|---|---|---|
| One store | 12 x 6 | 16 x 5 | 32 x 2 | 64 x 1 |
| One store, with one of those features | 12 x 6 | 16 x 5 | 32 x 2 | 40 x 2 |
| Two stores | 12 x 6 | 16 x 5 | 32 x 2 | 40 x 2 |
| Two stores, with one of those features | 12 x 6 | 16 x 5 | 26 x 3 | 26 x 3 |
| Two stores, and a first sign-in by magic link | 12 x 6 | 16 x 5 | 20 x 4 | 20 x 4 |

Some workers have one more, where 80 doesn't divide evenly. When it starts
fewer workers than the server has cores, the program logs
`runtime.workers_limited`, which names the number to raise.

[How a server shares its connections](../language/14-tooling.md#how-a-server-shares-its-connections)
has the rest.

## Run more than one copy

Each copy of the program counts rate limits in its own memory, so two copies
let a client through twice as often. To share one count, name a Redis store in
`rate_limits: { store: }`
([Where the counts are kept](../language/16-built-in-services.md#where-the-counts-are-kept-rate_limits--store-)).

Each copy also has its own total of database connections, so
[give each its part](#give-the-database-enough-connections) of what the
database allows.

## Read more

[A native deployable](../language/14-tooling.md#a-native-deployable),
[Declared deployables](../language/14-tooling.md#declared-deployables),
[Database and other connection URLs](../language/10-configuration-and-time.md#database-and-other-connection-urls),
[Values on your machine and in production](../language/10-configuration-and-time.md#values-on-your-machine-and-in-production)
and [Health](../language/07-http.md#health). To run on Cloudflare
instead, see [Deploy to Cloudflare Workers](11-deploy-to-workers.md).
