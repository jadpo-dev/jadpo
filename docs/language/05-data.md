---
title: Entities, stores and migrations
area: 5
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Entities, stores and migrations
<!-- topic: data -->

How you declare the records your app keeps, where they are stored, and how
their shape changes over time. If you are new to this, start with
[Entities and the `id`](#entities-and-the-id).

Reading and changing records is on [Reads and writes](06-reads-and-writes.md).
Who may read or change one is on [Policy](09-policy.md).

## Stores
<!-- topic: stores -->

A store is somewhere your app keeps records: a PostgreSQL database, a D1
database on Cloudflare, or a Redis server.

Most apps need only one, and you don't declare it: every entity lives in
`main`, a PostgreSQL database, unless you say otherwise.

To use others, declare each as a connection in `app.jadpo`
([External services](11-integrations.md) covers connections in general).
Here a shop keeps its orders in a database apart from its catalogue:

```jadpo check project=stores file=app.jadpo
// app.jadpo in a shop that keeps its orders apart from its catalogue
application {
    connections: {
        catalogue: {
            driver: Driver.postgres
        }
        orders: {
            driver: Driver.postgres
        }
    }
}
```

```jadpo check project=stores file=domains/shop/entities/product.jadpo
/// Something the shop sells.
entity Product {
    id: Uuid
    name: Text

    store: catalogue
}
```

```jadpo check project=stores file=domains/shop/entities/order.jadpo migrate=initial
/// A customer's order.
entity Order {
    id: Uuid
    ordered_at: Instant {
        generated: Generated.on_create
    }

    store: orders
}
```

| Line | What it does |
|---|---|
| `catalogue: {` | Declares a store, and names it. |
| `driver: Driver.postgres` | Says it is a PostgreSQL database. It is written in the source, so every environment, from your machine to production, runs the same engine. |
| `store: catalogue` | In an entity, says which store its records live in. An entity lives in exactly one. |
| `store: orders` | Puts orders in the other database. |

An action writes to at most one store, and may read others outside its
transaction ([One store per action](06-reads-and-writes.md#one-store-per-action)).
Work that writes two stores goes through an event and a subscriber
([Background work](12-jobs-and-events.md)).
An entity in Redis must say when its records expire
([Entities in Redis](#entities-in-redis)).

### When an app needs a database

An app that uses no database has none: no URL to configure, no migrations,
nothing for `jadpo dev` to start. `main` on PostgreSQL is there only once
something needs a database. These need one:

- any entity stored in a database;
- sign-in and sessions ([Sign-in and identity](08-identity.md));
- events and the outbox, the table that holds each event until it is
  delivered ([Background work](12-jobs-and-events.md));
- idempotency keys ([Idempotent writes](07-http.md#idempotent-writes));
- webhook de-duplication ([External services](11-integrations.md));
- flags and audit ([Built-in services](16-built-in-services.md)).

Sometimes something needs a database and no store can hold it: the app
declares databases but none called `main`, or names a Redis store for
something only a database can keep. Then `jadpo check` reports an error
naming the feature that needs one and the connection to add.

Not built yet: the "only once something needs one" part, which comes with
the first feature that can run without a database.

### The database's address

A database connection's address is a setting
of the type its driver needs: `url: config.database_url`, with
`database_url: PostgresUrl` in `config.jadpo`
([Database and other connection URLs](10-configuration-and-time.md#database-and-other-connection-urls)).
`jadpo migrate apply` and `jadpo migrate status` read it from the
environment, then `.env.local`, or take the URL with `--url`. A
connection's other settings are described under
[External services](11-integrations.md). A D1 store has no address
([Actions on D1](#actions-on-d1)).

### PostgreSQL over TLS

A database connection uses TLS by default. Jadpo checks the server's
certificate against Mozilla's root certificates, which are compiled into
Jadpo, and checks that it is for the host name in the address. The one
exception is this machine: a Unix socket, `localhost`, `127.0.0.1` or
`::1` is reached without TLS.

To change that, use one of two settings on the connection in `app.jadpo`,
where a review sees it. The address can't change it.

**Your own certificate authority: `authority:`.** Use it when your
database's certificate is signed by a private authority rather than a
public one, such as Amazon RDS's root for its region or Cloud SQL's server
CA. `authority: config.<name>` names a `Certificate` setting, read from
its PEM ([Standard library](19-standard-library.md)). Only that authority
is trusted, and the connection then uses TLS to this machine too, except
over a Unix socket, which PostgreSQL never secures.

**No TLS: `tls: false`.** Use it for a server elsewhere, on a private
network, that offers no TLS.
[The network report](11-integrations.md#the-network-report) lists the
connection as reached without TLS.

```jadpo check project=database-tls file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
            authority: config.database_authority
        }
        legacy: {
            driver: Driver.postgres
            url: config.legacy_url
            tls: false
        }
    }
}
```

```jadpo check project=database-tls file=config.jadpo
config {
    database_authority: Certificate
    database_url: PostgresUrl
    legacy_url: PostgresUrl
}
```

| Line | What it does |
|---|---|
| `url: config.database_url` | Reads the address from a setting. |
| `authority: config.database_authority` | Trusts only this certificate authority for `main`. |
| `tls: false` | Reaches `legacy` without TLS. |
| `database_authority: Certificate` | The setting that holds the authority's certificate. |

An address that sets TLS itself, with `sslmode`, `sslrootcert` or another
of libpq's `ssl…` settings, is refused as the app starts, by `jadpo config
check` and by `jadpo migrate`, with the error
`configuration.value_invalid`
([Checking values before the app starts](10-configuration-and-time.md#checking-values-before-the-app-starts)). A `Certificate`
setting that isn't the PEM of exactly one certificate is refused the same
way.

A server elsewhere that offers no TLS, or whose certificate the check
refuses, is a fault naming the server. It is never retried as if the
database were only down for now.

Each attempt at a server, from opening the socket to the server being
ready, waits at most the address's `connect_timeout`. When the address
sets none, or sets 0 (which libpq reads as "forever"), it waits 10
seconds. Then the next host is tried. A deployable (a program `jadpo
build` makes, such as a server or a Worker) that is waiting for its
database, or running a schedule, still stops when it is sent SIGTERM.

`jadpo migrate`, `jadpo schedules`, `jadpo runs`, `jadpo deliveries` and
`jadpo ai usage` reach a database the way its connection says, and take
`--url` too.

A database connection takes no setting other than `url:`, `authority:`
and `tls:` (`connection.key_invalid`):

```jadpo check project=e-database-key file=config.jadpo hidden
config {
    database_url: PostgresUrl
}
```

```jadpo check project=e-database-key file=app.jadpo expect=connection.key_invalid
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
            sslmode: "require"
        }
    }
}
```

```text output
error: A connection with `driver: Driver.postgres` takes no `sslmode:`
 --> app.jadpo:6:13
  |
6 |             sslmode: "require"
  |             ^^^^^^^ not a database setting
  reason: A connection to a PostgreSQL database gives `url:`, a `PostgresUrl` setting, and may give `authority:`, a `Certificate` setting its server's certificate is checked against, or `tls: false` for a server elsewhere that offers no TLS.
  next: Remove `sslmode:` (agent)
  rule: connection.key_invalid
  help: https://jadpo.dev/docs/errors/connection.key_invalid

check failed: 1 error, 2 files
```

`authority:` reads a `Certificate` setting (`connection.value_invalid`):

```jadpo check project=e-database-authority file=config.jadpo hidden
config {
    database_authority: Text
    database_url: PostgresUrl
}
```

```jadpo check project=e-database-authority file=app.jadpo expect=connection.value_invalid
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
            authority: config.database_authority
        }
    }
}
```

```text output
error: `main`'s `authority:` must be a `Certificate` setting
 --> app.jadpo:6:24
  |
6 |             authority: config.database_authority
  |                        ^^^^^^^^^^^^^^^^^^^^^^^^^ `database_authority` is `Text`
  reason: `authority:` is the authority its server's certificate is checked against, as PEM: a `Certificate` setting, `config.<name>`, read from each deployment's environment.
  next: Declare `database_authority: Certificate` in `config.jadpo` (agent)
  rule: connection.value_invalid
  help: https://jadpo.dev/docs/errors/connection.value_invalid

check failed: 1 error, 2 files
```

`tls:` is only ever written `false`, since TLS is already the default
(`connection.value_invalid`):

```jadpo check project=e-database-tls-true file=config.jadpo hidden
config {
    database_url: PostgresUrl
}
```

```jadpo check project=e-database-tls-true file=app.jadpo expect=connection.value_invalid
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
            tls: true
        }
    }
}
```

```text output
error: `main`'s `tls:` is written only as `false`
 --> app.jadpo:6:18
  |
6 |             tls: true
  |                  ^^^^ the default already
  reason: A database connection uses TLS unless it says `tls: false`, for a server elsewhere that offers none; it is decided in `app.jadpo`, where a review sees it, never by a setting.
  next: Remove `tls: true` (agent)
  rule: connection.value_invalid
  help: https://jadpo.dev/docs/errors/connection.value_invalid

check failed: 1 error, 2 files
```

An authority is never checked without TLS, so a connection can't have
both (`connection.key_invalid`):

```jadpo check project=e-database-both file=config.jadpo hidden
config {
    database_authority: Certificate
    database_url: PostgresUrl
}
```

```jadpo check project=e-database-both file=app.jadpo expect=connection.key_invalid
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
            authority: config.database_authority
            tls: false
        }
    }
}
```

```text output
error: `main` names an authority and goes without TLS
 --> app.jadpo:6:13
  |
6 |             authority: config.database_authority
  |             ^^^^^^^^^ never checked
  reason: `authority:` is what the server's certificate is checked against, and a connection with `tls: false` never asks for one.
  next: Remove `authority:`, or `tls: false` (human)
  rule: connection.key_invalid
  help: https://jadpo.dev/docs/errors/connection.key_invalid

check failed: 1 error, 2 files
```

### PostgreSQL through Hyperdrive

On Cloudflare Workers, your app reaches PostgreSQL through Cloudflare's
Hyperdrive, which keeps connections to the database open between requests.
A Worker can't do that itself. You add nothing to `app.jadpo` for it.

The connection's `url:` setting names the binding. On Workers, that
setting's variable (`DATABASE_URL`, or the setting's `binding:`) is a
Hyperdrive binding, so the same `app.jadpo` runs natively and on Workers.
`jadpo build` writes that binding into a Workers deployable's Wrangler
file in place of a secret. It takes the id of the Hyperdrive configuration
from `JADPO_HYPERDRIVE_<variable>`
([A Workers deployable](14-tooling.md#a-workers-deployable)).

- **The address is the binding's.** It holds the database's user,
  password and name at a host the Workers runtime makes for it, which
  `connect()` reaches inside Cloudflare. A text binding of that name is
  still an address the Worker reaches directly, as it would natively.
- **TLS is Hyperdrive's.** The Worker reaches Hyperdrive without TLS:
  Hyperdrive's own address for the binding says `sslmode=disable`, its
  socket offers no TLS, and the connection doesn't leave Cloudflare.
  Hyperdrive uses TLS to the database, checking the server's certificate
  against the public authorities by default, as Jadpo does. A connection
  whose `authority:` names a private authority needs that authority
  uploaded to Hyperdrive, and the configuration created with it
  (`--ca-certificate-id`, `--sslmode verify-full`).
- **A direct connection.** A connection a Worker makes directly, not
  through Hyperdrive, uses TLS through `startTls()`, checked against the
  platform's roots. A certificate refused there is the same fault naming
  the server as natively, though Workers reports it only once the first
  bytes go out.
- **Caching off.** Hyperdrive caches reads and doesn't clear them when a
  write changes the data, and Jadpo's reads are always current
  ([Reads and writes](06-reads-and-writes.md)). So the configuration must
  be created with caching off (`--caching-disabled`). A Worker can't see a
  configuration's caching, so `jadpo build` says so when it writes a
  binding with no id.
- **No session state.** Hyperdrive hands a Worker a connection for one
  transaction at a time, so Jadpo's statements there are unnamed, a column
  of an extension's type (`vector`, `geography`) included, each transaction
  sets its isolation level in its own `BEGIN`, and leases are rows, never
  advisory locks. A native server behind a pooler of your own (PgBouncer,
  Supavisor) keeps to the same, with nothing to set; one
  connected to PostgreSQL itself has it keep prepared the statements each
  connection uses again.

Not built yet: checking a configuration's caching on a real deploy.

## Actions on D1
<!-- topic: actions-on-d1 -->

D1 is Cloudflare's SQLite database. To keep a store's records in one, give
its connection `driver: Driver.d1`, and no other key:

```jadpo check project=d1-store file=app.jadpo
// app.jadpo in an app that keeps its records in D1
application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}
```

On Cloudflare the Worker reaches the database through a D1 binding named
after the connection in capitals, `MAIN` for `main`, which `jadpo build`
writes into the Wrangler file ([The Wrangler
file](14-tooling.md#the-wrangler-file)). Only a Worker can reach D1, so a
native deployable that keeps records in a D1 store is refused when it is
checked (`deployable.target_unsupported`).

### D1 on your machine

`jadpo dev`, `jadpo test` and `jadpo migrate` run a D1 store on a local D1.
It comes with workerd, Cloudflare's own runtime, which Jadpo already uses
for Workers tests, so there is nothing else to install. `jadpo dev` and `jadpo migrate` keep each store's database under
`.jadpo/d1/`, named after its connection. Each test gets a fresh database
of its own, removed when the run ends.

### The same statements, in SQLite

A D1 store runs the statements a
PostgreSQL store runs, translated to SQLite in one place, so a query reads
and writes the same on both, and [`jadpo sql`](14-tooling.md#jadpo-sql)
shows what D1 is sent. A refusal is named as on PostgreSQL, by the unique
rule, check or reference it broke. SQLite keeps fewer types:

| Field type | How D1 keeps it |
|---|---|
| `Bool` | 0 or 1 |
| `Uuid` | Its lower-case text |
| `Instant` | ISO text to the millisecond |
| A list | JSON text |
| `Bytes` | A blob |
| A `Decimal` or a structured value | Text |

### D1's migrations

`jadpo migrate new` writes a D1 store's statements in
SQLite to `sqlite.sql`, beside `snapshot.json`. A project whose stores
are all on D1 has no `postgres.sql`. A migration creates a table whole,
with its keys, references and checks, creates or drops an index, and adds
a column that may be empty or has a default as PostgreSQL would.

- **A table made again.** SQLite can't change anything else in a table it
  holds, such as a column that becomes required, a changed type or a check.
  So the migration makes the table again: it creates it under another name,
  copies every row with its row version, drops the old one, renames the new
  and makes its indexes again. A table whose references reach one made again is made again
  with it, so dropping the old one deletes none of its rows, and
  references are checked once the migration's statements have all run.
- **A backfill, in Jadpo.** A backfill is worked out in Jadpo, as on
  PostgreSQL when it has no SQL form
  ([How a backfill runs](#how-a-backfill-runs)): each row is read with
  its row version and its new value written in the migration's batch,
  held to the version it was read at. A changed type moves the field to
  a new column, filled this way before its table is made again with the
  column required.
- **One batch.** `jadpo migrate apply` applies each migration as one
  batch with its record in `jadpo_migrations`, so it is applied whole or
  not at all. A row another request changed while the batch was made
  makes it again, at most three times.
- **The checks SQLite can hold.** A table holds a column's variants, an
  integer's or a real's bounds, a text's or bytes' lengths, and a rule
  across fields with an exact SQL form
  ([Rules across an entity's fields](#rules-across-an-entitys-fields))
  that reads no decimal. A decimal is text on SQLite, which would compare
  it as text, so its bounds, and a rule that reads one, are the
  application's alone, as a pattern is.
- **A type that allows less, in Jadpo.** When a field's type allows
  less than it did, such as an `Int` whose `max:` is lowered, each
  stored value is read with its row version and checked in Jadpo with
  the field's rules now, since SQLite keeps a decimal as text and holds
  no pattern. Those it refuses get the decision's value
  ([Changing what a field allows](#changing-what-a-field-allows)),
  written in the migration's batch and held to the version each was read
  at; a row the field still allows is never touched.
- **A structured value that may not read.** When a structured field's
  type may no longer read every value stored, each one is read and
  checked with the type now. With no decision the migration is refused
  while one doesn't read, naming how many and the first rule broken but
  never a value, and nothing of it is applied; with a `backfill:`, those
  that don't read are rewritten with it and the rest left as they are
  ([Migrating structured values](#migrating-structured-values)).

### How an action runs on D1

D1 can't keep a transaction open while an action works: it refuses
`BEGIN TRANSACTION`. The one way to commit several statements together is a
batch, which runs them in order and undoes them all when any of them fails.
So an action on D1 runs its reads first and then sends all its writes at
once:

- **Reads first.** The action's reads run before any of its writes, each
  a statement of its own, and every record it loads is read with its row
  version, a number that changes whenever the row does. Reads go to the
  primary database, as D1's do outside its Sessions API, which an action
  doesn't use, so they are current
  ([Reads and writes](06-reads-and-writes.md)).
- **Writes as one batch.** The action's writes, those of the public
  actions it calls, and its outbox and delivery records go out together as
  one batch, so they commit together or not at all
  ([Logic](03-logic.md)).
- **Each write checked against the version it read.** On PostgreSQL a
  write compares the row version PostgreSQL keeps, `xmin`
  ([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
  SQLite has no `xmin`, so each entity's table on D1 keeps a row version
  of its own in a column, which every write to the row changes. An update,
  delete or transition compares the version the action read. A statement
  in a batch that changes no row isn't a failure, so the driver makes a
  version that doesn't match fail the batch, which then rolls back whole.
- **A conflict reruns the action.** A version that doesn't match is a
  concurrent change like any other. The whole action runs again with
  fresh reads, within the same budget of three attempts, and its keyed
  calls repeat under their keys
  ([All-or-nothing actions and concurrent changes](06-reads-and-writes.md#all-or-nothing-actions-and-concurrent-changes)).
- **What can't be written that way is refused.** For a D1 store only,
  `jadpo check` refuses an action whose writes can't all wait until the
  end, since a batch can only roll back whole. That is a write whose input
  depends on an earlier write in the same action, a read after a write,
  or a write refusal the action catches and carries on from. The same
  action on PostgreSQL is accepted.

A batch counts as one query against D1's limit per invocation, but each
statement in it keeps D1's own limits: 100 bound parameters and 100 KB of
SQL. The whole batch has 30 seconds.

### How each write is checked

The driver reads what each write would
do before it joins the batch: the rows it would change, with their
versions, what its `RETURNING` would give, and whether it would break a
unique rule, a reference or a restricted delete. A row an earlier
write in the batch adds counts as there, as an action's delivery
records refer to its events'. A refusal is given back then, as
PostgreSQL would give it, and what the write returns is known as the
action runs. In the batch each write follows a guard that reads
the same again and fails the batch unless it is unchanged, so a row
another request changed, or a refusal it brought, is a concurrent
change. A write to a row the action loaded is held to the version it
was loaded at. A write that would change no row joins the batch as its
guard alone.

### What D1 refuses

[`data.batch_write_order`](../errors/data.batch_write_order.md)
is the action whose writes can't all wait. A statement SQLite has no
form of yet, such as ordering by an enum's declared order, is
[`data.sqlite_unsupported`](../errors/data.sqlite_unsupported.md) at the query or
write that needs it, once the project has no other error.

### Fixtures, and running on Cloudflare

A fixture only sets up a test's database, so on D1 its
writes are sent as they come, each committed on its own, and it may
create records that refer to one another.

`jadpo migrate apply --remote` applies a D1 store's
migrations to its database on Cloudflare
([`jadpo migrate`](14-tooling.md#jadpo-migrate)), and the operator's
commands take `--remote` to read and change it there
([Commands for background work](14-tooling.md#commands-for-background-work)).

### Events, schedules and the rest of the runtime

A D1 store delivers its events and runs its
schedules as a PostgreSQL store does
([Delivery](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat),
[Schedules](12-jobs-and-events.md#schedules)): an action's events and
their deliveries go in its batch, and the tick claims a schedule's run,
holds and releases a connection's deliveries by its circuit breaker,
raises its alerts and sweeps the runtime's tables. Where PostgreSQL takes
one of those steps in a single statement that writes inside a `WITH`,
which SQLite can't run, D1 takes it in two or three, each as conditional
as the one.

Everything else the runtime keeps in a store runs on D1 too: a batch's run, a feature flag's change, AI
budgets, passkeys, a grant's revocation and privacy requests,
[acting as an OAuth provider](08-identity.md#acting-as-an-oauth-provider)
with its clients, requests, refresh tokens and a service's tokens, and
the operator's commands on deliveries, runs and batches
([`jadpo deliveries`](14-tooling.md#jadpo-deliveries)), on the local D1
or with `--remote` on Cloudflare. Where PostgreSQL
writes inside a `WITH`, D1 takes the steps apart in one batch, each as
conditional as the one statement, so a change and its log row commit
together. Deleting a record that signs in removes its sessions, keys,
OAuth requests and tokens and its grants after it, in the action's
batch, reading the `id`s of the records it deletes and of those it
reaches through their references
([Retention](15-personal-data.md#retention)). An action may start
several keyed batch runs: a start finds a run its key already started,
in this action or committed before it, and starts one otherwise
([Starting a run, and `key:`](12-jobs-and-events.md#starting-a-run-and-key)). Where PostgreSQL calls a function SQLite lacks, such as a
schedule's median duration, the runtime works it out from the rows. An
operator's log row holds the database role that made the change, which
D1 doesn't have, so on D1 it holds `d1`.

## Entities and the `id`
<!-- topic: entities-and-the-id -->

An entity is a kind of stored record, like a table with types. Each one is
declared in its own file under its domain's `entities/` folder. A domain is
one business area of your app, here `planning`.

`domains/planning/entities/project.jadpo`:

```jadpo check project=entities file=app.jadpo hidden
application {}
```

```jadpo check project=entities file=domains/planning/entities/project.jadpo migrate=initial
type ProjectName = Text {
    max_length: 80
}

/// A group of todos with a shared goal.
entity Project {
    id: Uuid  // version 7, generated on create
    name: ProjectName
}
```

| Line | What it does |
|---|---|
| `type ProjectName = Text {` | A type of your own: text of up to 80 characters. Only this file uses it, so it lives here. |
| `/// A group of todos with a shared goal.` | A comment that documents the entity. |
| `entity Project {` | Names the kind of record. Its table is called `project`. |
| `id: Uuid` | What identifies each record. Every entity has this field, and Jadpo fills it in. |
| `name: ProjectName` | A field every project must have. |

Jadpo makes the `id` as a version 7 UUID when the record is created, or as
the version its type names. Callers don't supply it, unless the entity says
they may ([Ids the client makes](#ids-the-client-makes)). Other code refers
to the field as `Project.id`.

An identity is always this one field. A link between two entities is an
entity of its own, with its own `id` and a unique rule over the two
references.

An entity value is a snapshot that never changes: reading one of its
fields never touches the database.

### Ids the client makes

A phone with no signal may need to create a record, show it and link to it
before it can reach the server. So the phone has to make the record's id
itself. To allow that, add `supplied: true` to the entity's `id`:

`domains/notes/entities/note.jadpo`:

```jadpo check project=supplied-ids file=app.jadpo hidden
application {}
```

```jadpo check project=supplied-ids file=domains/notes/entities/note.jadpo migrate=initial
type NoteBody = Text {
    max_length: 2000
}

/// A note, made on a phone that may be offline.
entity Note {
    id: Uuid {
        supplied: true  // a create may give it
    }
    body: NoteBody
}
```

The create gives the id in its `set:` like any other field, and maps a
taken one in `conflict:`
([A create that gives its `id`](06-reads-and-writes.md#a-create-that-gives-its-id)).

- **A version 7 UUID.** The client makes it from its clock and random
  bits, as RFC 9562 describes, so records sort by when they were made,
  as generated ones do. A create given another version is refused. An
  `id` whose type pins another version can't say `supplied: true`
  ([`data.identity_type`](../errors/data.identity_type.md)).
- **No more than a day ahead.** The time an id holds may be at most a day
  after the server's clock. A phone whose clock is a time zone or a few
  hours out still creates, while an id from far ahead, which would sort
  after every record made until then, is refused. An id made offline
  reaches the server after its time, so its age never matters.
- **Unique in the whole store.** A create is refused when another record
  holds its id, hidden or not, in any tenant, and an id of another
  version or from more than a day ahead is refused the same way. The refusal says nothing about the
  record that holds the id, and the random part of a version 7 UUID
  means nobody finds a taken id by guessing. Once a record is deleted,
  or purged after its lifecycle hid it, its id is free again.
- **Generated when left out.** A create that gives no `id` gets a
  generated one, as on any entity, so a client that is online can leave
  it to the server. An entity without `supplied: true` never takes one.
- **Never changed.** Only a create gives an id. An update, a patch, a
  lifecycle and a test's data builder never set one
  ([`data.set_generated_field`](../errors/data.set_generated_field.md)).
- **Who may choose it.** Whoever the entity's `create:` lets in. Saying
  `supplied: true` on an entity that already exists lets callers choose
  what only the store chose before, a widening a person accepts,
  `PolicyChange.restriction_removed`
  ([Protecting policy](09-policy.md#protecting-policy)).
- **What else stays the same.** The id is its table's primary key on
  PostgreSQL and on D1, so `supplied: true` changes no column and needs
  no migration. `Note.id` is still a `Uuid` to every route and `Input`
  that takes one, so the API record and OpenAPI don't change, and a
  route by id answers as before. An entity in Redis can't take a supplied id
  ([`data.redis_unsupported`](../errors/data.redis_unsupported.md)).

## Fields and their settings
<!-- topic: fields-and-their-settings -->

A field's settings, such as `generated:`, `unique:` and `on_delete:`, go
in a block after its type, one per line:

```jadpo check project=fields
entity Todo {
    id: Uuid
    due_at: Instant?
    created_at: Instant {
        generated: Generated.on_create  // set once, when the record is created
    }
    updated_at: Instant {
        generated: Generated.on_change  // set on create and on every change
    }
}
```

| Line | What it does |
|---|---|
| `due_at: Instant?` | A time that may be empty, as the `?` says. |
| `created_at: Instant {` | A time, with a block of settings. |
| `generated: Generated.on_create` | Jadpo sets it once, when the record is created. |
| `generated: Generated.on_change` | Jadpo sets it on create and on every change. |

A generated field is a required `Instant`. Code never assigns it, and it is
never in an `Input`. To let callers set one instead, such as an import that
keeps its original dates, remove `generated:`. That lets callers do more
than before, so a person must accept it
([Who may set a field](09-policy.md#who-may-set-a-field)).

Only an `Input` has `optional:` and `default:`. A starting value that Jadpo sets,
rather than the caller, is the lifecycle's `initial:`
([Lifecycle](#lifecycle)).

`encrypted: true` keeps a field sealed in one `bytea`, whatever its type,
which only the application can read
([Encrypted fields](15-personal-data.md#encrypted-fields)).

A field typed `RecordVersion` counts the changes to a record: 1 when it is
created, and one more after every change. With it, you can refuse a change
made from an old copy
([A change made from an old copy](06-reads-and-writes.md#a-change-made-from-an-old-copy)).
Jadpo keeps it, so code never sets it. An `Input` field typed `Todo.version`
takes the version a client read. An entity has at most one, never optional
([`data.record_version_invalid`](../errors/data.record_version_invalid.md)).
When you add one to an entity with records, each starts at 1. It is stored
as a `bigint`.

### Rules across an entity's fields

A rule can compare an entity's fields, as one can an object's
([Rules across fields](02-values-and-types.md#rules-across-fields)). Here a
booking must end after it starts, whichever action writes it:

```jadpo check project=entity-rules file=app.jadpo hidden
application {}
```

```jadpo check project=entity-rules file=domains/stays/types/moment.jadpo hidden
/// A moment a booking starts or ends.
type Moment = Instant {}
```

```jadpo check project=entity-rules file=domains/stays/failures/booking_backwards.jadpo hidden
/// The booking would end before it starts.
type BookingBackwards = Failure {
    kind: FailureKind.conflict
    message: "A booking ends after it starts."
}
```

```jadpo check project=entity-rules file=domains/stays/entities/booking.jadpo migrate=initial
use stays/types { Moment }

/// A room booked from one moment to another.
entity Booking {
    id: Uuid
    starts: Moment
    ends: Moment

    rule ends_after_start: ends > starts

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

`rule ends_after_start: ends > starts` names the rule, then gives the
condition every booking must meet.

An action that could break the rule says which failure to give. Creating a
booking could, and so could moving its end:

```jadpo check project=entity-rules file=domains/stays/actions/book.jadpo
use stays/entities { Booking }
use stays/types { Moment }
use stays/failures { BookingBackwards }

/// Books a room from `starts` to `ends`.
action book(starts: Moment, ends: Moment) fails BookingBackwards -> Booking {
    return attempt Booking.create {
        set: {
            starts: starts
            ends: ends
        }
        conflict: {
            Booking.ends_after_start: BookingBackwards
        }
    }
}
```

```jadpo check project=entity-rules file=domains/stays/actions/move_end.jadpo
use stays/entities { Booking, BookingNotFound }
use stays/types { Moment }
use stays/failures { BookingBackwards }

/// Moves a booking's end, leaving its start as it is stored.
action move_end(
    booking_id: Booking.id,
    ends: Moment
) fails BookingNotFound, BookingBackwards -> Booking {
    return attempt Booking.update(booking_id) {
        set: {
            ends: ends
        }
        conflict: {
            Booking.ends_after_start: BookingBackwards
        }
    }
}
```

`Booking.ends_after_start: BookingBackwards`, in each action, says that when
the booking would break the rule, the action fails with `BookingBackwards`.
`move_end` gives only the new end, so the database checks it against the
start it has stored.

These tests run on PostgreSQL:

```jadpo check project=entity-rules file=domains/stays/actions/book.test.jadpo
use stays/entities { Booking }
use stays/failures { BookingBackwards }

test "a booking that ends before it starts is refused" {
    assert book("2026-03-02T10:00:00Z", "2026-03-02T09:00:00Z") fails BookingBackwards
    var booking: Booking = attempt book("2026-03-02T09:00:00Z", "2026-03-02T10:00:00Z")
    assert booking.ends == "2026-03-02T10:00:00Z"
}
```

```jadpo check project=entity-rules file=domains/stays/actions/move_end.test.jadpo
use stays/entities { Booking }
use stays/failures { BookingBackwards }

test "a booking moved to end before it starts is refused" {
    var booking: Booking = make.Booking {
        starts: "2026-03-02T09:00:00Z"
        ends: "2026-03-02T10:00:00Z"
    }
    assert move_end(booking.id, "2026-03-02T08:00:00Z") fails BookingBackwards
    var moved: Booking = attempt move_end(booking.id, "2026-03-02T11:00:00Z")
    assert moved.ends == "2026-03-02T11:00:00Z"
}
```

The first migration adds the rule to the database, and the update checks it
in its statement:

```sql
ALTER TABLE "booking" ADD CONSTRAINT "booking_ends_after_start_rule" CHECK ("ends" > "starts");

UPDATE "booking"
SET "ends" = $1
WHERE "id" = $2
  AND $1 > "starts"
  ...
```

- **Written as an object's are.** `rule name: condition`, after the
  fields, names the entity's own stored fields bare and uses what an
  object's rule may use, and nothing else: no other record, not even
  through a reference, no caller and no clock. Its name is its own among
  the entity's fields, rules and unique rules (`type.rule_name_taken`).
- **Every write keeps it.** A create keeps every rule. An update, a patch,
  a counter and a transition keep every rule over the fields they write.
  Sometimes the compiler can tell that a write can't break the rule, from
  the values given, their declared ranges and the conditions around the
  write. Then there is nothing more to write. Otherwise the write names a
  failure of kind `conflict` for the rule in its `conflict:` block, keyed
  `Booking.ends_after_start`, with no catch-all, as it does for a unique
  rule
  ([When a write is refused](06-reads-and-writes.md#when-a-write-is-refused)).
  A data builder makes its record through the entity's create, so it is
  given every field a rule reads (`type.missing_field`), and a record it
  makes that breaks a rule fails the test. A migration's backfill keeps
  every rule that reads the field it fills, each record held to it
  before the batch writes
  ([How a backfill runs](#how-a-backfill-runs)), so it stops at a record
  that would break one, naming it.
- **Say it on the `Input` too.** `pick:` copies fields, never rules, so
  write the same rule on the `Input` a route takes, and a request that
  breaks it answers 422 before anything runs.
- **Checked in the write.** A create, a change to a record the action
  loaded, and a change by `id` that gives every field the rule reads are
  checked before anything is sent. A change by `id` that leaves a field
  the rule reads as it is, or works one out from what is stored, and a
  transition, check the rule in their statement, against the stored
  value, as [a one-step update that
  refuses](06-reads-and-writes.md#a-one-step-update-that-refuses) does:
  writing no row asks which it was, a missing record or the rule. A rule
  with no SQL form can't be checked there, so that write is refused while
  compiling (`data.stored_value_unproven`), and its next step loads the
  record first. An entity in Redis runs no statement, so every rule there
  is checked before the write, from a loaded record or the values given.
- **The database holds it.** A rule whose condition has an exact SQL
  form is also a `CHECK` constraint, `<table>_<rule>_rule`, added, proved
  and changed as a field's check is
  ([A field's rules in the database](#a-fields-rules-in-the-database)), so
  `jadpo migrate apply` won't add one while stored records break it, and
  says how many do. An exact SQL form reads only fields kept whole in one
  column that can't be `none` (numbers, durations, instants, dates,
  `Bool`, `Uuid`, text and enums without data), number and `Bool`
  literals and variants, with `and`, `or`, `not`, `+` and `-` of numbers
  and durations, `==` and `!=`, and the orderings of numbers, durations,
  instants and dates, never of text, which PostgreSQL orders by its
  collation. Any other rule is the application's alone, as a pattern is.
- **Checked when it is read.** A read that holds every field a rule
  reads holds each record to it, as it holds each field to its own
  rules: a stored record that breaks one is a defect, naming the rule and
  never a value: `` a stored `Booking` that breaks its rule
  `ends_after_start` ``.
- **Erasure never breaks one.** A rule may not read a field that erasure
  or retention clears, since erasing a person must always succeed
  (`data.rule_erased_field`;
  [What erasure reaches](15-personal-data.md#what-erasure-reaches)).

### Totals the runtime keeps

A record can keep a count or a sum of the records related to it, such as how
many readers cheered a story. Then a list can show the number, and sort by
it, without counting each time. You say what to total with `total:`, and
Jadpo keeps the number right:

```jadpo check project=totals file=app.jadpo hidden
use news/entities { Fan }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    schedules: {
        store: main
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}

principal {
    user: {
        subject: Fan.handle
    }
}

authentication {
    api_token: {}
}
```

```jadpo check project=totals file=domains/news/types/handle.jadpo hidden
/// The name a fan goes by.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=totals file=domains/news/types/headline.jadpo hidden
/// What a story is called.
type Headline = Text {
    max_length: 120
}
```

```jadpo check project=totals file=domains/news/types/cheer_count.jadpo
/// How many readers cheered a story.
type CheerCount = Int {
    min: 0
}
```

```jadpo check project=totals file=domains/news/entities/fan.jadpo hidden
use news/types { Handle }

/// Someone who follows the news, who may erase only themselves.
entity Fan {
    id: Uuid
    handle: Handle {
        unique: true
        personal: PersonalData.identifying
    }

    policy: {
        create: [Access.public]
        read: [id]
        delete: [id]
    }

    person: true
}
```

```jadpo check project=totals file=domains/news/entities/story.jadpo
use news/entities { Cheer }
use news/types { CheerCount, Headline }

/// A story anyone may read, with how many readers cheered it.
entity Story {
    id: Uuid
    headline: Headline
    cheers: CheerCount {
        total: count(Cheer.story_id)
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=totals file=domains/news/entities/cheer.jadpo
use news/entities { Fan, Story }

/// A fan's cheer for a story, which only they may see.
entity Cheer {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.cascade
    }
    fan_id: Fan.id {
        on_delete: OnDelete.cascade
        erase: Erasure.deleted
    }

    policy: {
        create: [fan_id]
        read: [fan_id]
        update: [fan_id]
        delete: [fan_id]
    }
}
```

`total: count(Cheer.story_id)` counts the cheers whose `story_id` names this
story.

Only the fan may see a cheer, but anyone may see the count. So the count
shows something the cheers' policy hides, and a person has to accept that,
once, in an acceptance (who may read a total is below):

```jadpo check project=totals file=acceptances/20261130T0900_public_cheer_count.jadpo
/// Sam Okafor (editor), in chat on 2026-11-30: "Show everyone how many cheers a story has; who cheered stays private."
acceptance {
    changes: {
        "news.Cheer.story_id -> news.Story.cheers": PolicyChange.field_copied
    }
}
```

The actions write cheers as any action writes records, and none of them
names the count:

```jadpo check project=totals file=domains/news/actions/cheer_story.jadpo
use news/entities { Cheer, Story, StoryNotFound }

/// The caller cheers a story.
action cheer_story(story_id: Story.id, me: Principal.user) fails StoryNotFound -> Cheer {
    return attempt Cheer.create {
        set: {
            story_id: story_id
            fan_id: me.id
        }
    }
}
```

```jadpo check project=totals file=domains/news/actions/move_cheer.jadpo hidden
use news/entities { Cheer, CheerNotFound, Story, StoryNotFound }

/// Moves one of the caller's cheers to another story.
action move_cheer(
    cheer_id: Cheer.id,
    story_id: Story.id,
    me: Principal.user
) fails CheerNotFound, StoryNotFound -> Cheer {
    return attempt Cheer.update(cheer_id) {
        set: {
            story_id: story_id
        }
    }
}
```

```jadpo check project=totals file=domains/news/actions/take_back.jadpo hidden
use news/entities { Cheer, CheerNotFound }

/// Takes one of the caller's cheers back.
action take_back(cheer_id: Cheer.id, me: Principal.user) fails CheerNotFound -> Unit {
    attempt Cheer.delete(cheer_id)
}
```

```jadpo check project=totals file=domains/news/actions/stop_following.jadpo hidden
use news/entities { Fan, FanNotFound }

/// The caller stops following: their account goes, and their cheers with it.
action stop_following(me: Principal.user) fails FanNotFound -> Unit {
    attempt Fan.delete(me.id)
}
```

```jadpo check project=totals file=domains/news/actions/forget_me.jadpo hidden
use news/entities { Fan, FanNotFound }

/// Erases the caller, and every cheer of theirs.
action forget_me(me: Principal.user) fails FanNotFound -> Unit {
    attempt Fan.erase(me.id)
}
```

A query orders and filters by a total as by any field:

```jadpo check project=totals file=domains/news/queries/most_cheered.jadpo migrate=initial
use news/entities { Story }

/// The stories readers cheered most.
query most_cheered() -> List<Story> {
    from: Story
    order: [Story.cheers desc]
    limit: 10
}
```

This test runs on PostgreSQL, interpreted and compiled. The count holds
through a create, a move, a delete, a cascade and an erasure:

```jadpo check project=totals file=domains/news/actions/cheer_story.test.jadpo
use news/entities { Cheer, Story }
use news/actions { forget_me, move_cheer, stop_following, take_back }
use news/queries { most_cheered }

test "the cheer count holds through every write to the cheers" {
    var ann: Principal.user = Principal.user(
        make.Fan {
            handle: "ann"
        }
    )
    var cyd: Principal.user = Principal.user(
        make.Fan {
            handle: "cyd"
        }
    )
    var harbour: Story = make.Story {
        headline: "The harbour reopens"
    }
    var comet: Story = make.Story {
        headline: "A comet returns"
    }
    attempt cheer_story(harbour.id, ann)
    var cyds: Cheer = attempt cheer_story(harbour.id, cyd)
    var anns: Cheer = attempt cheer_story(comet.id, ann)
    var cheered_twice: Story = attempt Story.get(harbour.id)
    assert cheered_twice.cheers == 2
    assert list.map(most_cheered(), story -> story.cheers) == [2, 1]

    // A move takes the cheer off one story and adds it to the other.
    attempt move_cheer(cyds.id, comet.id, cyd)
    var harbour_after: Story = attempt Story.get(harbour.id)
    var comet_after: Story = attempt Story.get(comet.id)
    assert harbour_after.cheers == 1
    assert comet_after.cheers == 2

    attempt take_back(anns.id, ann)
    var one_left: Story = attempt Story.get(comet.id)
    assert one_left.cheers == 1

    // Cyd's account goes, and their cheer with it, by its cascade.
    attempt stop_following(cyd)
    var after_leaving: Story = attempt Story.get(comet.id)
    assert after_leaving.cheers == 0

    // Erasing Ann deletes her last cheer.
    attempt forget_me(ann)
    var ann_erased: Story = attempt Story.get(harbour.id)
    assert ann_erased.cheers == 0
}
```

- **What it totals.** `count(Cheer.story_id)` counts the records whose
  reference names this one: a reference to this entity from another
  entity of the same domain and store. `sum(Pledge.appeal_id,
  Pledge.amount)` adds up a field of those records: a required `Int`, a
  `Decimal` with a `scale:`, or an amount of money whose type fixes its
  currency. Either takes a condition on the counted record's own stored
  fields last, `count(Comment.story_id, Comment.hidden == false)`, written
  as a lifecycle's `when:` is, each field named with its entity, but
  without `clock.now`, since a total changes only when a record does, and
  only as SQL can test it exactly. It counts every linked record its
  condition holds of, hidden ones included; a condition on the field a
  lifecycle sets leaves those out. Anything else is
  [`data.total_invalid`](../errors/data.total_invalid.md).
- **Its type.** A count's type is built on `Int` with `min: 0`, and a
  sum's on what it adds up, the same `Int`, `Decimal` places or currency,
  with bounds of its own; either allows 0, the total of nothing, and is
  never `none` ([`data.total_type`](../errors/data.total_type.md)). A
  bound on it is a limit: a write that would take the total past it is
  refused, so "at most 100 todos in a project" holds however many
  requests race. The write maps the refusal in its `conflict:` block,
  keyed by the total, as here, where an appeal never raises more than its
  target:

```jadpo check project=totals-limit file=app.jadpo hidden
application {}
```

```jadpo check project=totals-limit file=domains/appeals/types/appeal_name.jadpo hidden
/// What an appeal is called.
type AppealName = Text {
    max_length: 80
}
```

```jadpo check project=totals-limit file=domains/appeals/types/pledge_amount.jadpo hidden
/// What one supporter pledges: at least £1.
type PledgeAmount = Money {
    currency: Currency.gbp
    min: 100
}
```

```jadpo check project=totals-limit file=domains/appeals/types/pledged.jadpo
/// What an appeal has been pledged: never more than its target of £500.
type Pledged = Money {
    currency: Currency.gbp
    min: 0
    max: 50000
}
```

```jadpo check project=totals-limit file=domains/appeals/failures/target_reached.jadpo hidden
/// The pledge would take the appeal past its target.
type TargetReached = Failure {
    kind: FailureKind.conflict
    message: "That would take the appeal past its target."
}
```

```jadpo check project=totals-limit file=domains/appeals/entities/appeal.jadpo
use appeals/entities { Pledge }
use appeals/types { AppealName, Pledged }

/// An appeal for money, with what its pledges still standing add up to.
entity Appeal {
    id: Uuid
    name: AppealName
    pledged: Pledged {
        total: sum(Pledge.appeal_id, Pledge.amount, Pledge.withdrawn == false)
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=totals-limit file=domains/appeals/entities/pledge.jadpo hidden migrate=initial
use appeals/entities { Appeal }
use appeals/types { PledgeAmount }

/// A pledge to an appeal, which its supporter may withdraw.
entity Pledge {
    id: Uuid
    appeal_id: Appeal.id {
        on_delete: OnDelete.cascade
    }
    amount: PledgeAmount
    withdrawn: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=totals-limit file=domains/appeals/actions/make_pledge.jadpo
use appeals/entities { Appeal, AppealNotFound, Pledge }
use appeals/types { PledgeAmount }
use appeals/failures { TargetReached }

/// Pledges `amount` to an appeal, refused past its target.
action make_pledge(
    appeal_id: Appeal.id,
    amount: PledgeAmount
) fails AppealNotFound, TargetReached -> Pledge {
    return attempt Pledge.create {
        set: {
            appeal_id: appeal_id
            amount: amount
            withdrawn: false
        }
        conflict: {
            Appeal.pledged: TargetReached
        }
    }
}
```

  A write that can't take the total past its bound needs no line in
  `conflict:`. A delete only takes a part off, since a total with a bound
  adds parts of one sign. Withdrawing a pledge leaves it out of what the
  condition counts:

```jadpo check project=totals-limit file=domains/appeals/actions/withdraw_pledge.jadpo
use appeals/entities { Pledge, PledgeNotFound }

/// Withdraws a pledge, which no longer counts towards its appeal.
action withdraw_pledge(pledge_id: Pledge.id) fails PledgeNotFound -> Pledge {
    return attempt Pledge.update(pledge_id) {
        set: {
            withdrawn: true
        }
    }
}
```

```jadpo check project=totals-limit file=domains/appeals/actions/make_pledge.test.jadpo
use appeals/entities { Appeal, Pledge }
use appeals/types { PledgeAmount }
use appeals/failures { TargetReached }
use appeals/actions { withdraw_pledge }

test "pledges add up to the target and never past it" {
    var roof: Appeal = make.Appeal {
        name: "A new roof"
    }
    var first: Pledge = attempt make_pledge(
        roof.id,
        PledgeAmount(money.from_minor(30000, Currency.gbp))
    )
    attempt make_pledge(roof.id, PledgeAmount(money.from_minor(15000, Currency.gbp)))
    var pledged_so_far: Appeal = attempt Appeal.get(roof.id)
    assert pledged_so_far.pledged == money.from_minor(45000, Currency.gbp)
    assert make_pledge(
        roof.id,
        PledgeAmount(money.from_minor(10000, Currency.gbp))
    ) fails TargetReached
    attempt withdraw_pledge(first.id)
    attempt make_pledge(roof.id, PledgeAmount(money.from_minor(10000, Currency.gbp)))
    var after: Appeal = attempt Appeal.get(roof.id)
    assert after.pledged == money.from_minor(25000, Currency.gbp)
}
```

- **Kept in the same transaction, by the database.** Every statement
  that adds, removes or changes counted records moves the total by what
  they add and take off before it ends: a create; an update or
  transition that changes the reference, the summed field or what the
  condition reads, its old part taken off and its new part added; a
  delete, a cascade, a purge and an erasure. The database does it, with a
  trigger on the counted table that runs after each statement, so what
  the database changes by itself, a cascade among them, is kept as
  anything Jadpo writes, and a total never drifts. Two writes to one
  total race as two counters do: the second waits for the first, and a
  bound refuses the one that would pass it, whichever comes second.
- **Code never sets it.** It is in no `set:`, patch, lifecycle, data
  builder or seed ([`data.set_generated_field`](../errors/data.set_generated_field.md)),
  and a new record starts at 0. It reads as any field does, a query may
  order and filter by it, and an `Output` may pick it. It is a field of
  its own record without being a change to it: a total moving doesn't
  move the record's `RecordVersion` or a field generated on change, and
  isn't kept in its history. A rule across the entity's fields and a
  unique rule don't read one, since a write to another record moves it;
  its limit is its type's bound.

- **Who may read it.** A total shows what it counts to everyone who may
  read its field, so it is proved as a stored copy is
  ([What else shows a field](09-policy.md#what-else-shows-a-field)):
  everyone who may read it must be able to read the counted records and
  the fields it tests and sums, or `policy.output_field_unproved` names
  it. Only a person's approval lets a total show more,
  `"news.Cheer.story_id -> news.Story.cheers": PolicyChange.field_copied`
  ([Acceptances](18-records-and-manifest.md#acceptances)), as for any
  copy: a public count of cheers that only their authors may read is that
  approval, above. A field it tests or sums with a narrower `read:` of its
  own needs its own, `"appeals.Pledge.amount -> appeals.Appeal.pledged"`.
- **Added to stored records.** The migration that adds a total, or
  changes what one counts, works it out from the records there, in a step
  of its own with the counted table locked against writes, so no record
  is written between the count and the trigger that keeps it from then
  on; `jadpo migrate apply` is refused, by count, while a worked-out total
  would pass its bound. A server still on the build before adds records
  under the same trigger, and a record of the entity it is kept on starts
  at 0, so nothing is left to work out again.
- **Not across stores or domains**, and not on an entity in Redis. Count
  those with an event and a subscriber's counter.

## Unique rules
<!-- topic: unique-rules -->

`unique: true` in a field's block means no two records may hold the same
value in that field. A rule over several fields goes in the entity's
`unique: { }` section, with a name and its fields as a list:

```jadpo check project=unique
type ProjectName = Text {
    max_length: 80
}

entity User {
    id: Uuid
    email: Email {
        unique: true  // one user per address
    }
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName

    unique: {
        name_per_owner: [owner_id, name]
    }
}
```

`unique: true` lets only one user have each email address. `name_per_owner`
is the name of the second rule, and `[owner_id, name]` lists its fields: no
two projects may have both the same owner and the same name.

A rule's fields must exist, be different fields, and be required, so every engine agrees
on what a duplicate is. A write that could break the rule uses its name to
say which failure to give, as `Project.name_per_owner`
([Conflicts](06-reads-and-writes.md#conflicts)).

On a tenant's records, a rule holds within each tenant, so two companies can
each have a project of one name
([A unique rule holds within its tenant](09-policy.md#a-unique-rule-holds-within-its-tenant)).

### A value with an empty part

A value kept in several columns may leave a part empty: an
`EmailWithName` with no name, or a field of a choice's variant that
another variant doesn't have. Two values equal in every part, empty
parts included, are the same value, so a unique rule refuses the second,
whether it is a field's `unique: true` or a rule over several fields. Its
key counts the empty columns as equal, `UNIQUE NULLS NOT DISTINCT`, which
PostgreSQL has from version 15.

A field that may be `none` holds no value at all, so any number of
records may hold `none`. Its key holds only the records that hold a
value, a unique index
(`CREATE UNIQUE INDEX "contact_reserve_email_key" ON "contact" ("reserve_email_name", "reserve_email_address") NULLS NOT DISTINCT WHERE "reserve_email_address" IS NOT NULL`),
and a write's conflict names it as it names any rule. Here a contact's
address is held once, with or without a name:

```jadpo check project=unique-empty-part file=app.jadpo hidden
application {}
```

```jadpo check project=unique-empty-part file=domains/people/failures/address_taken.jadpo hidden
/// Another contact has this address.
type AddressTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=unique-empty-part file=domains/people/entities/contact.jadpo migrate=initial
/// Someone to write to.
entity Contact {
    id: Uuid
    email: EmailWithName {
        unique: true  // the address and its name, which may be none
    }
    reserve_email: EmailWithName? {
        unique: true  // any number of contacts have none
    }
}
```

```jadpo check project=unique-empty-part file=domains/people/actions/add_contact.jadpo hidden
use people/entities { Contact }
use people/failures { AddressTaken }

/// Adds a contact at `email`, and at `reserve_email` if they have one.
action add_contact(
    email: EmailWithName,
    reserve_email: EmailWithName?
) fails AddressTaken -> Contact {
    return attempt Contact.create {
        set: {
            email: email
            reserve_email: reserve_email
        }
        conflict: {
            Contact.email: AddressTaken
            Contact.reserve_email: AddressTaken
        }
    }
}
```

```jadpo check project=unique-empty-part file=domains/people/actions/add_contact.test.jadpo
use people/entities { Contact }
use people/failures { AddressTaken }

test "an address with no name is held once" {
    var ada: EmailWithName = EmailWithName {
        name: none
        address: "ada@example.com"
    }
    var first: Contact = attempt add_contact(ada, none)
    var second: Contact = attempt add_contact(
        EmailWithName {
            name: "Ada Lovelace"
            address: "ada@example.com"
        },
        none
    )
    assert first.reserve_email == none
    assert second.reserve_email == none
    assert add_contact(ada, none) fails AddressTaken
    var shared_reserve: EmailWithName = EmailWithName {
        name: none
        address: "shared@example.com"
    }
    var grace_contact: Contact = attempt add_contact(
        EmailWithName {
            name: none
            address: "grace@example.com"
        },
        shared_reserve
    )
    assert grace_contact.reserve_email == shared_reserve
    assert add_contact(
        EmailWithName {
            name: none
            address: "mary@example.com"
        },
        shared_reserve
    ) fails AddressTaken
}
```

**Adding a unique rule to a table that holds records.** The migration first
looks for records that hold the same value. While it finds any, `jadpo
migrate apply` refuses it with `migration.apply_failed`, naming the first
set's records by `id`, never their values. Change or delete all but one
record of each set, then apply it again. Records that hold `none` share no
value, so they never stop a rule. The search runs before the migration
changes anything, unless it reads a column the migration adds, and the step
that finds them rolls back. A key made before Jadpo counted empty parts as
equal is made again the same way, by the next migration.

### A unique rule over a structured value

A rule may cover a field kept whole as its JSON
([Structured values](#structured-values)). Here a shelf holds one parcel of
each label:

```jadpo check project=unique-structured file=app.jadpo hidden
application {}
```

```jadpo check project=unique-structured file=domains/shipping/types/tag.jadpo hidden
type Tag = Text {
    max_length: 20
}
```

```jadpo check project=unique-structured file=domains/shipping/types/label.jadpo hidden
use shipping/types { Tag }

/// What is printed on a parcel.
type Label = Object {
    line: Tag
    note: Tag?
}
```

```jadpo check project=unique-structured file=domains/shipping/failures/label_taken.jadpo hidden
/// Another parcel on the shelf has this label.
type LabelTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=unique-structured file=domains/shipping/failures/parcel_not_found.jadpo hidden
/// No parcel has this id.
type ParcelNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=unique-structured file=domains/shipping/entities/parcel.jadpo migrate=initial
use shipping/types { Label, Tag }

/// A parcel on a shelf.
entity Parcel {
    id: Uuid
    shelf: Tag
    label: Label
    previous_label: Label?

    unique: {
        label_per_shelf: [shelf, label]  // the shelf, and the label's digest
    }
}
```

```jadpo check project=unique-structured file=domains/shipping/actions/shelve.jadpo hidden
use shipping/entities { Parcel }
use shipping/types { Label, Tag }
use shipping/failures { LabelTaken }

/// Puts a parcel on `shelf` under `label`.
action shelve(shelf: Tag, label: Label) fails LabelTaken -> Parcel {
    return attempt Parcel.create {
        set: {
            shelf: shelf
            label: label
            previous_label: none
        }
        conflict: {
            Parcel.label_per_shelf: LabelTaken
        }
    }
}
```

```jadpo check project=unique-structured file=domains/shipping/actions/relabel.jadpo hidden
use shipping/entities { Parcel }
use shipping/types { Label }
use shipping/failures { LabelTaken, ParcelNotFound }

/// Gives a parcel a new label, keeping the one it had.
action relabel(parcel_id: Parcel.id, label: Label) fails ParcelNotFound, LabelTaken -> Parcel {
    return attempt Parcel.update(parcel_id) {
        set: {
            previous_label: Parcel.label  // the stored label, copied by the database
            label: label
        }
        conflict: {
            Parcel.label_per_shelf: LabelTaken
        }
    }
}
```

```jadpo check project=unique-structured file=domains/shipping/actions/shelve.test.jadpo
use shipping/entities { Parcel }
use shipping/types { Label }
use shipping/failures { LabelTaken }
use shipping/actions { relabel }

test "a shelf holds one parcel of each label" {
    var fragile: Label = Label {
        line: "Fragile"
        note: none
    }
    var upright: Label = Label {
        line: "This way up"
        note: "Glass"
    }
    var first: Parcel = attempt shelve("A1", fragile)
    var on_shelf_b2: Parcel = attempt shelve("B2", fragile)
    assert on_shelf_b2.label == first.label
    assert shelve("A1", fragile) fails LabelTaken
    var second: Parcel = attempt shelve("A1", upright)
    assert relabel(second.id, fragile) fails LabelTaken
    var relabelled: Parcel = attempt relabel(
        first.id,
        Label {
            line: "Keep dry"
            note: none
        }
    )
    assert relabelled.previous_label == fragile
}
```

The rule's key holds a digest of the JSON, `md5("label"::text)`, never the
value, since an index entry holds about 2.7 kB and a stored value may be
1 MiB. Jadpo writes one JSON for each value, so two values have one digest
exactly when they are `==`.

Such a key is a unique index rather than a constraint
(`CREATE UNIQUE INDEX "parcel_label_per_shelf_key" ON "parcel" ("shelf", (md5("label"::text)))`),
and a write's conflict names it as it names any rule. A field's own
`unique: true` works the same way.

A percentage keeps its places in its JSON, so `12.5%` and `12.50%` are
`==` but written differently. A rule over a value holding one anywhere,
or a standard type holding one, is `data.unique_decimal_places`: it would
let both in. A decimal's type fixes its `scale:`, so a decimal is written
one way.

## References and `on_delete`
<!-- topic: references-and-on-delete -->

A reference is a field that points at another record. You write it as a field
typed `X.id`, and its block must say what happens when the record it points
at is deleted. There is no default:

```jadpo check project=references
entity User {
    id: Uuid
}

entity Project {
    id: Uuid
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.restricted  // a user with todos cannot be deleted
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared  // the todo stays; it leaves the project
    }
}
```

The database gets a foreign key and an index for each reference. The one
exception is a reference to a person in another store. It says what erasure
does instead, and isn't a foreign key ([Records in another
store](15-personal-data.md#records-in-another-store)).

| `on_delete:` | When the referenced record is deleted | Allowed on |
|---|---|---|
| `OnDelete.restricted` | The delete fails with a conflict while any record refers to it | any reference |
| `OnDelete.cascade` | Records that refer to it are deleted in the same transaction | any reference |
| `OnDelete.cleared` | The reference is set to `none` | an optional reference (`Project.id?`) |

A cycle of required references is an error, because neither record could
be created first.

## Children
<!-- topic: children -->

A project has many todos, but `Project` doesn't say so. You state a
relationship once, on the child: `Todo.project_id`. A query that wants a
project's todos names that field, here in an `include:`:

```jadpo fragment
include: {
    todos: Todo.project_id
}
```

It gets a list, since `project_id` isn't unique. When the field is unique, it
gets at most one record. [Children and
parents](06-reads-and-writes.md#children-and-parents) covers how a query
includes records.

A many-to-many link, such as a project's members, is an entity with two
references and a unique rule over both.

## Lifecycle
<!-- topic: lifecycle -->

A lifecycle describes the stages a record goes through, and when it is
hidden. The common case is soft delete. Deleting a todo hides it everywhere
at once, but keeps it for 30 days so that it can be restored, and then
removes it for good:

```jadpo check project=lifecycle
type TodoTitle = Text {
    max_length: 200
}

entity Todo {
    id: Uuid
    title: TodoTitle
    deleted_at: Instant?

    lifecycle: {
        visible: deleted_at == none  // which records normal reads can see
        transitions: {
            delete: {  // a named, allowed stage change
                when: deleted_at == none  // only allowed when this is true
                set: {
                    deleted_at: clock.now  // what the change sets
                }
            }
        }
        purge: {  // permanent deletion of hidden records
            after: 30d  // how long a hidden record is kept
            since: deleted_at  // counted from when it was hidden
        }
    }
}
```

A lifecycle has three parts:

- **`visible:`** says which records normal reads can see. Every read, list
  and count leaves out records that aren't visible, and reading one by
  `id` reports `not_found`. You never have to filter them out yourself.
- **`transitions:`** are the changes of stage it allows, and the only way to
  change the fields a lifecycle owns. Each has a name, an optional `when:`
  that must be true for it to run, and a fixed `set:` saying what it
  changes. The operation `Todo.delete(todo_id)` runs the `delete`
  transition. One marked `reaches: hidden` changes hidden
  records instead, as a restore does
  ([Restoring a hidden record](#restoring-a-hidden-record)).
- **`purge:`** deletes hidden records for good once they have been hidden
  for `after:`, counted from the `since:` field. It runs in small, audited
  batches. Code can't hard-delete a record that has a lifecycle.

`visible:` and `when:` are conditions on the record's own fields. They may
use comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`), `and`, `or`, `none`
checks and `clock.now`. So you can publish something at a set time. Here a
story shows from its `published_at`, and every new one starts as a draft:

```jadpo check project=lifecycle-publishing
type HeadlineText = Text {
    max_length: 120
}

type ReviewStage = Enum {
    draft
    in_review
    approved
}

entity Story {
    id: Uuid
    headline: HeadlineText
    stage: ReviewStage
    published_at: Instant?

    lifecycle: {
        visible: published_at != none and published_at <= clock.now
        initial: {
            stage: ReviewStage.draft  // every new story starts as a draft
        }
        transitions: {
            submit: {
                when: stage == ReviewStage.draft
                set: {
                    stage: ReviewStage.in_review
                }
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `visible: published_at != none and published_at <= clock.now` | Shows a story once it has a publishing time and that time has come. |
| `initial: {` | Gives the values a new record starts with. |
| `stage: ReviewStage.draft` | Starts every story as a draft. |
| `submit: {` | Names a transition. You run it as `Story.submit(story_id)`. |
| `when: stage == ReviewStage.draft` | Lets it run only on a draft. |
| `stage: ReviewStage.in_review` | Moves the story to review. |

The conditions can't mention other records or who is asking.
[Policy](09-policy.md) does that. Keeping lifecycle conditions this simple
lets them become database indexes.

The details:

- **Bare fields.** A lifecycle's conditions name the record's fields bare,
  as above (`deleted_at`, not `Todo.deleted_at`); a qualified one is
  `data.lifecycle_condition`, with the fix. `in` and `not` aren't among
  the operators; the opposite comparison says the same.
- **What a lifecycle owns.** Every field a transition sets, and every
  field `initial:` gives, changes only through the transitions. A
  `create`, `update` or patch that gives one is
  `data.lifecycle_owned_field`
  ([Reads and writes](06-reads-and-writes.md)). A new record gets its
  `initial:` value, or `none`; so a required field a transition sets needs
  an `initial:` value (`data.lifecycle_initial_required`). Values in
  `set:` and `initial:` are fixed: literals, enum values, `none` and
  `clock.now`.
- **Delete.** `Todo.delete` runs the lifecycle's `delete` transition,
  which changes the record and keeps it. An entity with a lifecycle but no
  `delete` transition can't be deleted by code at all. Neither can a
  record whose removal would cascade to one with a lifecycle
  (`data.lifecycle_hard_delete`). Only purge, retention and erasing a
  person ([Erasure](15-personal-data.md#erasure)) remove such records.
- **Transitions see visible records, unless they reach hidden ones.** A
  transition is an update, so it reaches a record only while `visible:`
  holds, and a hidden record is the entity's not-found failure. One
  marked `reaches: hidden` is the other way round: it reaches a record
  only while `visible:` doesn't hold
  ([Restoring a hidden record](#restoring-a-hidden-record)). A `when:`
  that asks only what `visible:` asks can't refuse a visible record that
  is there. Any other `when:` can, as can any `when:` on a transition
  that reaches hidden records, and its callers map that refusal in
  `conflict:` ([Conflicts](06-reads-and-writes.md#conflicts)).
- **How long purge waits.** `after:` takes a duration written in place
  (`30d`) or a `Duration` setting (`config.soft_delete_retention`,
  [Settings](10-configuration-and-time.md#settings-configjadpo)), whose value is
  the one the app started with. A record is purged once `visible:`
  doesn't hold and its `since:` field is older than the run's time less
  `after:`.
- **How purge deletes.** Each batch deletes at most 500 records, oldest
  first, in its own transaction. References that `cascade` and those
  `cleared` do what they do for any delete. A record that a `restricted`
  reference holds stays until nothing holds it, and never stops the rest
  going. That includes a hold through any chain of cascades, even one that
  comes back to its own entity (a folder inside a folder), followed as
  deep as the data goes.
- **Who runs purge.** Purge is Jadpo's own operation, outside every action
  and policy. The runtime's purge entry point runs it, and the built-in
  hourly purge schedule calls it
  ([The purge schedule](12-jobs-and-events.md#the-purge-schedule)). Each
  run reports how many records each batch deleted, which the schedule
  logs.
- **Retention beside it.** A `retention:` on the entity, or on one of its
  fields, deletes records or clears a value once their time is up,
  whether `visible:` holds or not
  ([Retention](15-personal-data.md#retention)). The same schedule applies
  it, and a field a lifecycle owns or reads can't have one, since clearing
  it would change which records are hidden.

### Restoring a hidden record

To bring back a record a lifecycle hides, give it a transition marked
`reaches: hidden`, which sets the fields that make the record visible again:

```jadpo check project=lifecycle-restore
type NoteTitle = Text {
    max_length: 120
}

entity Note {
    id: Uuid
    title: NoteTitle
    deleted_at: Instant?

    lifecycle: {
        visible: deleted_at == none
        transitions: {
            delete: {
                when: deleted_at == none
                set: {
                    deleted_at: clock.now
                }
            }
            restore: {
                reaches: hidden  // finds the record only while it is hidden
                set: {
                    deleted_at: none
                }
            }
        }
        purge: {
            after: 30d
            since: deleted_at
        }
    }

    policy: {
        create: [Access.authenticated]
        read: [Access.authenticated]
        update: [Access.authenticated]
        delete: [Access.authenticated]
    }
}

/// Brings back a note deleted in the last 30 days.
action restore_note(note_id: Note.id) fails NoteNotFound -> Note {
    return attempt Note.restore(note_id)
}
```

| Line | What it does |
|---|---|
| `restore: {` | Names the transition, which you run as `Note.restore(note_id)`. |
| `reaches: hidden` | Finds the note only while it is hidden. |
| `deleted_at: none` | Empties the field, so `visible:` is true again. |
| `return attempt Note.restore(note_id)` | Brings the note back and gives it, or fails with `NoteNotFound`. |

- **Only hidden records.** `Note.restore(note_id)` finds the note only
  while `visible:` doesn't hold. A note that is visible, or that purge has
  removed, is `NoteNotFound`, so restoring a note that isn't deleted
  answers 404, as reading a deleted one does.
- **Only for those who could have hidden it.** A transition is an update,
  so it needs the entity's `update:` grants. One marked `reaches: hidden`
  in a lifecycle with a `delete` transition needs its `delete:` grants
  too, since deleting is how the record may have come to be hidden: nobody
  brings back a record they couldn't have deleted. Without a `delete`
  transition, records are hidden only by other transitions or by time,
  and `update:` alone decides
  ([Transitions and deletes](09-policy.md#transitions-and-deletes)). A
  record the caller may not restore is not found to them, as a record
  they may not change is, so one user can't restore another's, and a
  helpdesk agent who may edit tickets but not delete them can't take one
  out of the bin.
- **Nothing else changes them.** Every other transition still leaves
  hidden records out, and so do reads, lists, counts and includes, unless
  a query says `include_hidden: true`, as a bin view of what a restore
  can bring back does
  ([Records a lifecycle hides](06-reads-and-writes.md#records-a-lifecycle-hides)).
  A restore returns the record it brought back, now visible.
- **Said where it is written.** `reaches:` takes only `hidden`, and only in
  a lifecycle with `visible:`, since otherwise nothing is hidden
  (`data.lifecycle_section`). Its own `when:`, if it has one, can refuse a
  hidden record, and is mapped in `conflict:` as any guard is.

## Indexes
<!-- topic: indexes -->

You don't write the indexes your queries need. Jadpo sees every query and
creates them, including indexes over several columns and ones that hold only
visible records. A page of a user's visible todos, newest
first, gets `(owner_id, created_at desc, id desc)` where `deleted_at` is
empty. Every index change appears in its migration, and in the build's
schema report beside the query that needed it.

### Indexes for lookups from outside the app

Use an `indexes:` section for lookups made from outside the application,
such as a reporting export, that no query of yours needs:

```jadpo check project=indexes
entity Todo {
    id: Uuid
    due_at: Instant?

    indexes: {
        by_due_at: [due_at]  // for the reporting export; no query needs it
    }
}
```

An index is a list of fields, or a block of `fields:` and `kind:`. A
field kept whole as its JSON is held by the digest of its JSON, as a
unique rule holds one
([A unique rule over a structured value](#a-unique-rule-over-a-structured-value)),
so a lookup from outside compares `md5("label"::text)` with the digest
of the JSON it looks for.

### Special kinds of index

A special kind of index takes a `kind:` option, where the store supports
it:

- `kind: IndexKind.geographic` makes a GiST index on one geometry field
  ([Indexes](20-geospatial.md#indexes) under Geospatial).
- `kind: IndexKind.hnsw` makes pgvector's HNSW index on one vector field,
  with `m:` and `ef_construction:` for tuning
  ([The vector index](21-ai.md#the-vector-index) under AI).
- `kind: IndexKind.json` makes PostgreSQL's GIN index on one field kept
  whole as its JSON, with `jsonb`'s own operator class, `jsonb_ops`. It
  finds records by what the value holds, for a lookup made from outside
  that tests it with `@>`, `?`, `?|`, `?&`, `@?` or `@@`. A long text or
  key inside is held as its hash, so a value of any size fits.

A full-text index isn't a kind: it is the entity's `search:` section,
which gives the index, its column of words and its migration from one
declaration ([Search](16-built-in-services.md#search)), and
`kind: IndexKind.full_text` says so (`type.setting_value`).

```jadpo check project=json-index
type Tag = Text {
    max_length: 20
}

entity Parcel {
    id: Uuid
    tags: List<Tag>

    indexes: {
        by_tags: {
            fields: [tags]
            kind: IndexKind.json  // the warehouse's own lookups by tag
        }
    }
}
```

Its migration creates
`CREATE INDEX "parcel_by_tags_idx" ON "parcel" USING gin ("tags")`. A
JSON index on anything but one field kept as JSON is
`type.setting_value`.

### How the derived indexes are chosen

For each query, and each list it includes, an index holds the fields it
always tests with `==` or `in`, then its order's fields. Jadpo doesn't add
one when an index or unique key the table already has serves them. A
reference's own index goes once a query's index starts with its column.

- **Partial indexes.** The index a query needs on an entity with a
  lifecycle holds only the records `visible:` lets queries see
  (`WHERE "deleted_at" IS NULL`). The exceptions are a `visible:` that
  reads `clock.now`, which changes as time passes, and a query that says
  `include_hidden: true`, which reads every record. A reference's own index then
  stays, since deleting the record it points at still finds hidden
  records.
- **Sorted text.** A text field a query sorts by is indexed in code-point
  order (`"title" COLLATE "C"`), the order a query sorts text in
  ([Order and pages](06-reads-and-writes.md#order-and-pages)), so the
  sorted read uses the index. Its name ends `_sorted_idx`, to keep it apart
  from an index on the same columns that tests them with `==`.
- **Geometry.** A geometry field a `geo.` condition tests gets a GiST
  index, and a `Point` field a box filter tests gets one on the point cast
  to `geometry` ([Indexes](20-geospatial.md#indexes) under Geospatial).
- **Text searched inside.** A text field `text.contains_ignoring_case`
  searches gets a GIN index of its trigrams, `_trgm_idx`, and its
  migration creates PostgreSQL's `pg_trgm` extension
  ([Searching inside text](06-reads-and-writes.md#searching-inside-text)).
- **Values kept in several columns or as JSON.** A field stored in named
  columns that is tested with `==` or `in` puts each of them in the
  index, in its layout's order, and one it sorts by the columns it sorts
  by (an amount of money's minor units). One kept
  whole as its JSON puts none: a B-tree's entry holds about 2.7 kB, and a
  stored value may be 1 MiB, so such an index would refuse a large write.
  The other fields' index still serves the query.

A derived index records why it exists: the first query, alphabetically,
that needs it. The migration diff compares only what defines the index:
its table, columns or expression, kind, partial condition, operator class,
code-point columns and settings. So a query that sorts first needs no
migration, and `jadpo check` and `jadpo migrate new` find nothing to do.
The next migration written for another change records the new reason in
its snapshot, with no step for the index. Snapshots keep their format, so
every existing one reads.

## Caches
<!-- topic: caches -->

Nothing is cached unless you add it. A cache keeps a copy of data in a Redis
store, so busy pages read it quickly. To cache what a query gives, add
`cache:` to it. Here a shop's list of products is cached for ten minutes:

```jadpo check project=caches file=app.jadpo
application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
```

```jadpo check project=caches file=config.jadpo
config {
    redis_url: RedisUrl
}
```

```jadpo check project=caches file=domains/shop/types/stock.jadpo
/// How many of a product are on the shelf.
type Stock = Int {
    min: 0
    max: 100000
}
```

```jadpo check project=caches file=domains/shop/types/product_name.jadpo
type ProductName = Text {
    min_length: 1
    max_length: 100
}
```

```jadpo check project=caches file=domains/shop/entities/product.jadpo
use shop/types { ProductName, Stock }

/// Something the shop sells.
entity Product {
    id: Uuid
    name: ProductName
    stock: Stock

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=caches file=domains/shop/types/product_card.jadpo
use shop/entities { Product }

/// A product as a list shows it.
type ProductCard = Output {
    pick: [Product.id, Product.name, Product.stock]
}
```

```jadpo check project=caches file=domains/shop/queries/on_the_shelf.jadpo migrate=initial
use shop/entities { Product }
use shop/types { ProductCard }

/// Every product, by name: the shop's busiest page.
query on_the_shelf() -> List<ProductCard> {
    from: Product
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
```

| Line | What it does |
|---|---|
| `driver: Driver.redis` | In `app.jadpo`, declares a Redis store, here named `cache`. |
| `redis_url: RedisUrl` | In `config.jadpo`, the setting that holds its address. |
| `store: cache` | Says which store keeps the query's results. |
| `keep: 10m` | The oldest a kept result can be, here ten minutes. A change to a product clears it sooner. |

You can cache single records too, on an entity, looked up by `id`
([A record cache](#a-record-cache)):

```jadpo fragment
entity Product {
    ...
    caches: {
        records: {
            store: cache
            keep: 1h
        }
    }
}
```

- **Writes always go to the database**, never to the cache, and code never
  names cache keys.
- **The running app keeps caches current.** Jadpo generates the code that,
  after every committed change, clears each cached entry the change could
  affect. A change to a `Product` clears every cached result of a query
  that reads products and could hold it
  ([What a change clears](#what-a-change-clears)): some extra database
  reads, but never a stale list. A query reads its own entity, those it
  includes, and those its policy reads. Deleting a record changes the
  records that refer to it too, so it clears what reads them.
- **Only pages read caches.** Reads inside actions, policy checks and
  sign-in always read the database, so a decision is never made from a
  stale copy.
- **A cache that can't be reached never fails a request**, anywhere in the
  language. Reads go to the database after a short timeout, a clear that
  fails is retried in the background, and `keep:` bounds how stale an
  entry can get meanwhile. Readiness ([Health](07-http.md#health)) doesn't
  depend on a cache.
- **Permissions apply on every read.** Cached results are keyed by tenant
  and by the details policy depends on, so one user's results are never
  served to another, and a cached record is held to policy each time it is
  read. Erasing personal data clears cached copies at once.
- **Each entry is stored as one JSON value**, the same JSON the API sends,
  so every Jadpo type maps cleanly: money as `{"amount": 1250, "currency":
  "GBP"}`, large integers as strings, sets as arrays, enums tagged. Money
  has one shape, its minor units and its currency's code, here as on the
  wire ([Money and payments](19-standard-library.md#money-and-payments)).

A record that lives in Redis, rather than being copied there, such as a
cart or a sign-up in progress, is an entity in a Redis store instead
([Entities in Redis](#entities-in-redis)). Which services can hold a cache
(Redis-compatible ones, or `Driver.memory` with a warning), and what a
cache may and may never hold, are in
[Cache drivers and what a cache may hold](16-built-in-services.md#cache-drivers-and-what-a-cache-may-hold).

A query's results are kept per caller and per arguments, each entry
under a hash of them, never an argument as written. `keep:` is from `1s`
to `1d`. A query whose records give a sensitive field, whose every read is
recorded, or a `File`, which goes out as a link that lasts five minutes,
can't be cached (`query.cache_invalid`). A route that sends raw bytes reads
the store.

A test checks a cached read by reading, writing elsewhere and reading
again. Here a route runs `on_the_shelf`, and a product counted again shows
its new count on the next read:

```jadpo check project=caches file=domains/shop/routes/products.jadpo hidden
use shop/types { ProductCard }
use shop/queries { on_the_shelf }

routes Products {
    prefix: /products

    GET / {
        authentication: RouteAuthentication.none
        output: List<ProductCard>
        run: on_the_shelf()
    }
}
```

```jadpo check project=caches file=domains/shop/actions/restock.jadpo hidden
use shop/entities { Product, ProductNotFound }
use shop/types { Stock }

/// Counts a product's shelf again.
action restock(product_id: Product.id, stock: Stock) fails ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: stock
        }
    }
}
```

```jadpo check project=caches file=domains/shop/routes/products.test.jadpo
use shop/entities { Product }
use shop/types { ProductCard }
use shop/actions { restock }

test "a new count shows at once, though the list is cached" {
    var tea: Product = make.Product {
        name: "Tea"
        stock: 4
    }
    var before: Response = request {
        method: HttpMethod.get
        path: "/products"
    }
    assert before.output == [
        ProductCard {
            id: tea.id
            name: "Tea"
            stock: 4
        }
    ]
    var recounted: Product = attempt restock(tea.id, 12)
    assert recounted.stock == 12
    var after: Response = request {
        method: HttpMethod.get
        path: "/products"
    }
    assert after.output == [
        ProductCard {
            id: tea.id
            name: "Tea"
            stock: 12
        }
    ]
}
```

### What a change clears

A change clears the cached results it could have changed, and leaves the
rest. For example, a query that lists one category's products keeps a result
for each category, and a change to a product clears only its own category's.
What a result is kept apart by decides how much a change clears:

- **By a field tested against an argument.** A query with a `where:` line
  `Product.category_id == category_id`, a field of its own entity compared
  with `==` to an argument, keeps each category's entries apart. A change
  to a product clears the entries for the category it was in and the one
  it is in now, and no other category's. An update that moves a product
  finds out which category it was in within its own statement. Several
  such lines, or parts of one joined with `and`, keep entries apart by
  all their values together. The field is an id or a reference, text, an
  enum without data, a whole number, a duration or a `Bool`. A line with
  `in`, `or` or any other test, and a `where_present:` line, keep nothing
  apart.
- **By tenant.** On a tenant's records a query's entries are kept apart by
  tenant, since policy lets each caller read only their own company's
  records: a change in one company clears nothing of another's
  ([Tenancy](09-policy.md#tenancy)). A query that names its company by an
  argument is kept apart as above; one that reads every company its
  caller belongs to finds which those are as it keeps an entry.
- **By record.** A record cache clears only the copy of each record a
  change wrote ([A record cache](#a-record-cache)).
- **Everything else clears as before.** A query with no such line, the
  entities a query reads through an include or its policy, a query that
  reads its own entity again through an include, a change the database
  makes itself, such as a cascade or `OnDelete.cleared`, and anything an
  erasure clears, which is every cache.

Here each category's page of products is cached for ten minutes:

```jadpo check project=change-clears file=app.jadpo hidden
application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
```

```jadpo check project=change-clears file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=change-clears file=domains/shop/types/label.jadpo hidden
type Label = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=change-clears file=domains/shop/entities/category.jadpo hidden
use shop/types { Label }

/// A shelf of the shop.
entity Category {
    id: Uuid
    name: Label

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }
}
```

```jadpo check project=change-clears file=domains/shop/entities/product.jadpo hidden
use shop/entities { Category }
use shop/types { Label }

/// Something the shop sells, on one category's shelf.
entity Product {
    id: Uuid
    category_id: Category.id {
        on_delete: OnDelete.cascade
    }
    name: Label

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=change-clears file=domains/shop/types/product_card.jadpo hidden
use shop/entities { Product }

/// A product as a category's page shows it.
type ProductCard = Output {
    pick: [Product.id, Product.name]
}
```

```jadpo check project=change-clears file=domains/shop/queries/products_in.jadpo migrate=initial
use shop/entities { Category, Product }
use shop/types { ProductCard }

/// A category's products, by name.
query products_in(category_id: Category.id) -> List<ProductCard> {
    from: Product
    where: Product.category_id == category_id
    order: [Product.name asc]
    limit: 50
    cache: {
        store: cache
        keep: 10m
    }
}
```

```jadpo check project=change-clears file=domains/shop/actions/rename_product.jadpo hidden
use shop/entities { Product, ProductNotFound }
use shop/types { Label }

/// Gives a product a new name.
action rename_product(product_id: Product.id, name: Label) fails ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            name: name
        }
    }
}
```

```jadpo check project=change-clears file=domains/shop/actions/move_product.jadpo hidden
use shop/entities { Category, CategoryNotFound, Product, ProductNotFound }

/// Puts a product on another category's shelf.
action move_product(
    product_id: Product.id,
    category_id: Category.id
) fails CategoryNotFound, ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            category_id: category_id
        }
    }
}
```

```jadpo check project=change-clears file=domains/shop/actions/close_category.jadpo hidden
use shop/entities { Category, CategoryNotFound }

/// Closes a category, and with it every product on its shelf.
action close_category(category_id: Category.id) fails CategoryNotFound -> Unit {
    attempt Category.delete(category_id)
}
```

```jadpo check project=change-clears file=domains/shop/routes/categories.jadpo hidden
use shop/entities { Category }
use shop/types { ProductCard }
use shop/queries { products_in }

routes Categories {
    prefix: /categories

    GET /{category_id: Category.id}/products {
        authentication: RouteAuthentication.none
        output: List<ProductCard>
        run: products_in(category_id)
    }
}
```

Renaming tea clears the Drinks page alone, so the Snacks page is still
served from the cache; moving tea to Snacks clears both, and closing a
category clears its page through the cascade:

```jadpo check project=change-clears file=domains/shop/routes/categories.test.jadpo
use shop/entities { Category, Product }
use shop/types { ProductCard }
use shop/actions { close_category, move_product, rename_product }

test "a change clears its own category's page, and a move both" {
    var drinks: Category = make.Category {
        name: "Drinks"
    }
    var snacks: Category = make.Category {
        name: "Snacks"
    }
    var tea: Product = make.Product {
        category_id: drinks.id
        name: "Tea"
    }
    var crisps: Product = make.Product {
        category_id: snacks.id
        name: "Crisps"
    }
    var shelf: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: snacks.id
        }
    }
    assert shelf.output == [
        ProductCard {
            id: crisps.id
            name: "Crisps"
        }
    ]
    var green_tea: Product = attempt rename_product(tea.id, "Green tea")
    assert green_tea.name == "Green tea"
    var kept: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: snacks.id
        }
    }
    assert kept.output == shelf.output
    var tea_moved: Product = attempt move_product(tea.id, snacks.id)
    assert tea_moved.category_id == snacks.id
    var emptied: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: drinks.id
        }
    }
    assert emptied.output == []
    var snacks_after: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: snacks.id
        }
    }
    assert snacks_after.output == [
        ProductCard {
            id: crisps.id
            name: "Crisps"
        },
        ProductCard {
            id: tea.id
            name: "Green tea"
        }
    ]
}

test "closing a category clears its page through the cascade" {
    var drinks: Category = make.Category {
        name: "Drinks"
    }
    var tea: Product = make.Product {
        category_id: drinks.id
        name: "Tea"
    }
    var open: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: drinks.id
        }
    }
    assert open.output == [
        ProductCard {
            id: tea.id
            name: "Tea"
        }
    ]
    attempt close_category(drinks.id)
    var closed: Response = request {
        method: HttpMethod.get
        path: "/categories/{category_id}/products"
        params: {
            category_id: drinks.id
        }
    }
    assert closed.output == []
}
```

Here each member's chores, across every company they belong to, are
cached. A chore added at Contoso clears nothing Ada, who belongs to
Northwind alone, has kept, and Bob joining Northwind clears his own:

```jadpo check project=change-clears-tenants file=app.jadpo hidden
use work/entities { Member }

application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=change-clears-tenants file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "work_session"
    }
}
```

```jadpo check project=change-clears-tenants file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=change-clears-tenants file=policy.jadpo hidden
use work/entities { Company }
use work

policy {
    tenant: Company
    actions: {
        work.found_company: [Access.authenticated]
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/types/handle.jadpo hidden
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

```jadpo check project=change-clears-tenants file=domains/work/types/label.jadpo hidden
type Label = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=change-clears-tenants file=domains/work/types/company_role.jadpo hidden
/// What a member may do in a company.
type CompanyRole = Enum {
    owner
    viewer
}
```

```jadpo check project=change-clears-tenants file=domains/work/failures/handle_taken.jadpo hidden
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=change-clears-tenants file=domains/work/entities/member.jadpo hidden
use work/types { Handle }

/// Someone who signs in.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/entities/company.jadpo hidden
use work/types { CompanyRole, Label }

/// A customer: the tenant every other record belongs to.
entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/entities/company_membership.jadpo hidden
use work/entities { Company, Member }
use work/types { CompanyRole }

/// A member's role in a company.
entity CompanyMembership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    role: CompanyRole

    membership: {
        scope: company_id
        member: member_id
        role: role
    }

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, member_id]
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/entities/chore.jadpo hidden
use work/entities { Company }
use work/types { CompanyRole, Label }

/// Something a company has to do.
entity Chore {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    title: Label

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/types/chore_card.jadpo hidden
use work/entities { Chore }

/// A chore as a list shows it.
type ChoreCard = Output {
    pick: [Chore.id, Chore.title]
}
```

```jadpo check project=change-clears-tenants file=domains/work/actions/register.jadpo hidden
use work/entities { Member }
use work/types { Handle }
use work/failures { HandleTaken }

/// Signs a new member up; anyone may.
action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/actions/found_company.jadpo hidden
use work/entities { Company, CompanyMembership }
use work/types { CompanyRole, Label }

/// Starts a company with its founder as its owner.
action found_company(name: Label, founder: Principal.user) -> Company {
    var company: Company = Company.create {
        set: {
            name: name
        }
    }
    var owner: CompanyMembership = CompanyMembership.create {
        set: {
            company_id: company.id
            member_id: founder.id
            role: CompanyRole.owner
        }
    }
    assert owner.role == CompanyRole.owner
    return company
}
```

```jadpo check project=change-clears-tenants file=domains/work/actions/add_member.jadpo hidden
use work/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
use work/types { CompanyRole }

/// Gives a member a role in a company; only its owners may.
action add_member(
    company_id: Company.id,
    member_id: Member.id,
    role: CompanyRole
) fails CompanyNotFound, MemberNotFound -> CompanyMembership {
    return attempt CompanyMembership.create {
        set: {
            company_id: company_id
            member_id: member_id
            role: role
        }
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/actions/add_chore.jadpo hidden
use work/entities { Chore, Company, CompanyNotFound }
use work/types { ChoreCard, Label }

/// Adds a chore to a company's list.
action add_chore(company_id: Company.id, title: Label) fails CompanyNotFound -> ChoreCard {
    var chore: Chore = attempt Chore.create {
        set: {
            company_id: company_id
            title: title
        }
    }
    return ChoreCard {
        id: chore.id
        title: chore.title
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/queries/my_chores.jadpo migrate=initial
use work/entities { Chore }
use work/types { ChoreCard }

/// The chores of every company the caller belongs to, by title.
query my_chores() -> List<ChoreCard> {
    from: Chore
    order: [Chore.title asc]
    limit: 100
    cache: {
        store: cache
        keep: 10m
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/routes/chores.jadpo hidden
use work/types { ChoreCard }
use work/queries { my_chores }

/// The caller's chores.
routes Chores {
    prefix: /chores

    /// The chores of every company the caller belongs to.
    GET / {
        output: List<ChoreCard>
        run: my_chores()
    }
}
```

```jadpo check project=change-clears-tenants file=domains/work/routes/chores.test.jadpo hidden
use work/entities { Company, CompanyMembership, Member }
use work/types { ChoreCard, CompanyRole }
use work/actions { add_chore, add_member, found_company, register }

test "a chore added in one company clears nothing of another's" {
    var ada: Member = attempt register("ada")
    var bob: Member = attempt register("bob")
    var northwind: Company = found_company("Northwind", Principal.user(ada))
    var contoso: Company = found_company("Contoso", Principal.user(bob))
    var kickoff: ChoreCard = attempt add_chore(northwind.id, "Kickoff")
    var adas: Response = request {
        method: HttpMethod.get
        path: "/chores"
        as: Principal.user(ada)
    }
    assert adas.output == [kickoff]
    var bobs: Response = request {
        method: HttpMethod.get
        path: "/chores"
        as: Principal.user(bob)
    }
    assert bobs.output == []
    var hire: ChoreCard = attempt add_chore(contoso.id, "Hire")
    var kept: Response = request {
        method: HttpMethod.get
        path: "/chores"
        as: Principal.user(ada)
    }
    assert kept.output == [kickoff]
    var bobs_after: Response = request {
        method: HttpMethod.get
        path: "/chores"
        as: Principal.user(bob)
    }
    assert bobs_after.output == [hire]
    var seat: CompanyMembership = attempt add_member(northwind.id, bob.id, CompanyRole.viewer)
    assert seat.role == CompanyRole.viewer
    var bobs_joined: Response = request {
        method: HttpMethod.get
        path: "/chores"
        as: Principal.user(bob)
    }
    assert bobs_joined.output == [hire, kickoff]
}
```

The query report lists, for each cached query, what its entries are kept
apart by ([The `build/` folder](14-tooling.md#the-build-folder)).

### A record cache

To cache single records, add `caches: { records: }` to their entity. Jadpo
then keeps one copy of each record, by `id`, for every caller. It checks
policy each time a copy is read, so a record is still shown only to the
callers its `read:` lets in. Here each note is kept for an hour, and only its
owner may read it:

```jadpo check project=record-caches file=app.jadpo hidden
use notes/entities { User }

application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

```jadpo check project=record-caches file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=record-caches file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=record-caches file=domains/notes/entities/user.jadpo hidden
/// Someone who keeps notes.
entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=record-caches file=domains/notes/types/note_title.jadpo hidden
type NoteTitle = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=record-caches file=domains/notes/entities/note.jadpo
use notes/entities { User }
use notes/types { NoteTitle }

/// Something a user wrote down for themselves.
entity Note {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    title: NoteTitle

    policy: {
        create: [owner_id]
        read: [owner_id]
        update: [owner_id]
    }
    caches: {
        records: {
            store: cache
            keep: 1h
        }
    }
}
```

```jadpo check project=record-caches file=domains/notes/types/note_view.jadpo hidden
use notes/entities { Note }

/// A note as its owner sees it.
type NoteView = Output {
    pick: [Note.id, Note.title]
}
```

```jadpo check project=record-caches file=domains/notes/queries/find_note.jadpo migrate=initial
use notes/entities { Note, NoteNotFound }
use notes/types { NoteView }

/// One note, by its `id`.
query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
}
```

```jadpo check project=record-caches file=domains/notes/routes/notes.jadpo hidden
use notes/entities { Note }
use notes/types { NoteView }
use notes/queries { find_note }

routes Notes {
    prefix: /notes

    GET /{note_id: Note.id} {
        output: NoteView
        run: find_note(note_id)
    }
}
```

```jadpo check project=record-caches file=domains/notes/actions/write_note.jadpo hidden
use notes/entities { Note }
use notes/types { NoteTitle }

/// Writes a note for `me`.
action write_note(me: Principal.user, title: NoteTitle) -> Note {
    return Note.create {
        set: {
            owner_id: me.id
            title: title
        }
    }
}
```

```jadpo check project=record-caches file=domains/notes/actions/rename_note.jadpo hidden
use notes/entities { Note, NoteNotFound }
use notes/types { NoteTitle }

/// Gives a note a new title.
action rename_note(note_id: Note.id, title: NoteTitle) fails NoteNotFound -> Note {
    return attempt Note.update(note_id) {
        set: {
            title: title
        }
    }
}
```

`find_note` reads one note by `id`, so a route that runs it is served from
the cache. The first read keeps Ada's note, and Bob, asking for it next,
is refused it from that same copy:

```jadpo check project=record-caches file=domains/notes/routes/notes.test.jadpo
use notes/entities { Note, User }
use notes/types { NoteView }
use notes/actions { rename_note, write_note }

test "a cached note is shown only to its owner, and a new title at once" {
    var ada: User = make.User {
        email: "ada@example.com"
    }
    var bob: User = make.User {
        email: "bob@example.com"
    }
    var note: Note = write_note(Principal.user(ada), "Buy tea")
    var first: Response = request {
        method: HttpMethod.get
        path: "/notes/{note_id}"
        params: {
            note_id: note.id
        }
        as: Principal.user(ada)
    }
    assert first.output == NoteView {
        id: note.id
        title: "Buy tea"
    }
    var refused: Response = request {
        method: HttpMethod.get
        path: "/notes/{note_id}"
        params: {
            note_id: note.id
        }
        as: Principal.user(bob)
    }
    assert refused.status == 404
    var retitled: Note = attempt rename_note(note.id, "Buy green tea")
    assert retitled.title == "Buy green tea"
    var after: Response = request {
        method: HttpMethod.get
        path: "/notes/{note_id}"
        params: {
            note_id: note.id
        }
        as: Principal.user(ada)
    }
    assert after.output == NoteView {
        id: note.id
        title: "Buy green tea"
    }
}
```

- **What it serves.** A route's query that finds one record by `id`
  (`where: Note.id == note_id`), with no include, giving only fields the
  cache keeps. Any other read goes to the store, and so does a query with
  a `cache:` of its own, which keeps its own results. A listed query's
  line under `actions:` is checked first, as its statement would be.
- **What it leaves out.** A sensitive field, whose every read is recorded,
  an encrypted field and a `File`. A query that gives one reads the
  store.
- **What policy it applies.** Grants on what the record holds:
  `Access.public`, `Access.authenticated`, `Access.system` and a user
  field. A role or a tenant reads memberships from the database as policy
  is checked, so an entity with a role in its `read:` grants, or a tenant,
  is `data.cache_invalid`; a query's `cache:`, kept per caller, serves it
  instead.
- **What clears it.** A change to a record clears its own copy and no
  other, and a change the database makes itself, such as a cascade,
  clears every copy ([What a change clears](#what-a-change-clears)).

## Entities in Redis
<!-- topic: entities-in-redis -->

An entity may live in a Redis store, for data that is short-lived and
harmless to lose. Its records must expire. Here a sign-up in progress lives
in Redis for two hours after it last changed:

```jadpo check project=redis-drafts file=app.jadpo
application {
    connections: {
        drafts: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
```

```jadpo check project=redis-drafts file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=redis-drafts file=domains/accounts/types/sign_up_step.jadpo hidden
/// How far someone has got through signing up.
type SignUpStep = Enum {
    started
    email_confirmed
}
```

```jadpo check project=redis-drafts file=domains/accounts/types/attempts.jadpo hidden
/// How many codes someone has tried.
type Attempts = Int {
    min: 0
}
```

```jadpo check project=redis-drafts file=domains/accounts/entities/sign_up_draft.jadpo
use accounts/types { Attempts, SignUpStep }

/// A sign-up someone has started and not yet finished.
entity SignUpDraft {
    id: Uuid
    email: Email {
        unique: true
    }
    step: SignUpStep
    attempts: Attempts

    store: drafts
    expires_after: 2h
    indexes: {
        by_step: [step]
    }
}
```

| Line | What it does |
|---|---|
| `store: drafts` | Keeps the records in the Redis store declared in `app.jadpo`. |
| `expires_after: 2h` | How long a record lives, counted from its last write. The least is `1s`. |
| `unique: true` | Lets you look one up by its email address. |
| `by_step: [step]` | Lets you list and count records by their step. |

Expired records are hidden from every read and update, as records
`visible:` hides are
([Reading and writing entities in Redis](06-reads-and-writes.md#reading-and-writing-entities-in-redis) under
Reads and writes). A Redis entity without `expires_after:` is
`data.expiry_required`, and one on an entity in a database is
`data.expiry_unexpected`.

A Redis entity supports:

- **get, create, update and delete by `id`**, the generated operations
  every entity has. Counters are included: an update by `id` that adds to
  a stored whole number (`SignUpDraft.attempts + 1`) is worked out again
  against the record Redis holds as its action commits, so no increment
  is lost and counters on one record never run each other again.
- **lookup by a `unique:` field**, for which Jadpo keeps one key per
  unique field's value.
- **listing and counting by equality on one field** declared in
  `indexes:`, for which Jadpo keeps a set per value. Pages come in
  creation order: by `id`, whose first 48 bits are the millisecond it was
  made in.
- **concurrent-change checks**, through a revision Jadpo keeps on each
  record, as every write checks ([Logic](03-logic.md)).
- **grants that are equality on the record's own fields**:
  `Access.public`, `Access.authenticated`, `Access.system` and a user
  field, a reference to the principal's user or service entity, which
  keeps its `id` with no foreign key and no `on_delete:`.

Anything else is a compile error that names the reason and suggests
PostgreSQL instead: joins and `include`, ranges, ordering by any other
field, `matches`, an index or a unique rule over several fields, a role,
a tenant or a field's own `policy:`, any other reference, a `File` or a
sealed field, `retention:`, `audit:`, `search:`, `webhooks:` and
`person: true`. So is a `lifecycle:`, since expiry takes its place. On the
entity or a write it is `data.redis_unsupported`, and on a query
`query.redis_unsupported`.

A record is stored as one JSON value, the same JSON the API sends, like a
cache entry, with the names its fields and variants were born with, so a
rename keeps it. A record a later build can't read, such as one written
before a required field was added, is treated as expired. Each test keeps
every Redis store in memory of its own, empty at the start, and `jadpo
dev` keeps them in its memory. How the driver keeps them is in
[The Redis driver](16-built-in-services.md#how-an-entity-is-kept).

These actions start a sign-up and count a code someone tried:

```jadpo check project=redis-drafts file=domains/accounts/failures/sign_up_under_way.jadpo hidden
/// Someone is already signing up with this address.
type SignUpUnderWay = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=redis-drafts file=domains/accounts/actions/start_sign_up.jadpo
use accounts/entities { SignUpDraft }
use accounts/types { SignUpStep }
use accounts/failures { SignUpUnderWay }

/// Starts a sign-up with `email`.
action start_sign_up(email: Email) fails SignUpUnderWay -> SignUpDraft {
    return attempt SignUpDraft.create {
        set: {
            email: email
            step: SignUpStep.started
            attempts: 0
        }
        conflict: {
            SignUpDraft.email: SignUpUnderWay
        }
    }
}
```

```jadpo check project=redis-drafts file=domains/accounts/actions/try_code.jadpo
use accounts/entities { SignUpDraft, SignUpDraftNotFound }
use accounts/types { Attempts }

/// Counts a code tried against a sign-up.
action try_code(draft_id: SignUpDraft.id) fails SignUpDraftNotFound -> SignUpDraft {
    return attempt SignUpDraft.update(draft_id) {
        set: {
            attempts: Attempts(SignUpDraft.attempts + 1)
        }
    }
}
```

They are written as for any entity. `SignUpDraft.email: SignUpUnderWay` is
the failure when that address already has a sign-up under way, and
`SignUpDraft.attempts + 1` adds one to the stored count.

```jadpo check project=redis-drafts file=domains/accounts/queries/draft_for_email.jadpo hidden
use accounts/entities { SignUpDraft }

/// The sign-up under way with `email`, if there is one.
query draft_for_email(email: Email) -> SignUpDraft? {
    from: SignUpDraft
    where: SignUpDraft.email == email
}
```

```jadpo check project=redis-drafts file=domains/accounts/actions/start_sign_up.test.jadpo
use accounts/entities { SignUpDraft, SignUpDraftNotFound }
use accounts/failures { SignUpUnderWay }
use accounts/actions { try_code }
use accounts/queries { draft_for_email }

test "a sign-up is found by its address, and a second is refused" {
    var draft: SignUpDraft = attempt start_sign_up("ada@example.com")
    assert draft_for_email("ada@example.com") == draft
    assert start_sign_up("ada@example.com") fails SignUpUnderWay
}

test "each code tried is counted, until the sign-up expires" {
    clock: "2026-01-15T12:00:00Z"

    var draft: SignUpDraft = attempt start_sign_up("ada@example.com")
    var first_try: SignUpDraft = attempt try_code(draft.id)
    assert first_try.attempts == 1
    clock.advance(2h)
    assert try_code(draft.id) fails SignUpDraftNotFound
    assert draft_for_email("ada@example.com") == none
}
```

## Time-series entities on TimescaleDB
<!-- topic: time-series-entities -->

Some records arrive by the thousand and are read by time, such as a sensor's
readings. They rarely change, and old ones are dropped. For those, add a
`time_series:` section to the entity.

The database then keeps the records in partitions, one for each stretch of
time. It is still one table to your code. A read of the last day looks at
only the newest partitions, and old readings are dropped a partition at a
time rather than row by row. This uses TimescaleDB, an extension of
PostgreSQL, which calls such a table a hypertable.

Here each sensor's readings are kept in partitions of a day:

```jadpo check project=readings file=app.jadpo hidden
application {}
```

```jadpo check project=readings file=domains/sensing/types/sensor_name.jadpo hidden
/// What a sensor is called.
type SensorName = Text {
    max_length: 80
}
```

```jadpo check project=readings file=domains/sensing/entities/sensor.jadpo hidden
use sensing/types { SensorName }

/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    name: SensorName
}
```

`domains/sensing/entities/measurement.jadpo`:

```jadpo check project=readings file=domains/sensing/entities/measurement.jadpo
use sensing/entities { Sensor }

/// One temperature a sensor reported.
entity Measurement {
    id: Uuid
    sensor_id: Sensor.id {
        on_delete: OnDelete.cascade
    }
    sampled_at: Instant
    temperature: Temperature

    time_series: {
        time: sampled_at
        partition: 1d
    }
}
```

`time: sampled_at` names the field the readings are kept by, and
`partition: 1d` puts a day of them in each partition. Otherwise
`Measurement` is like any entity: you create, read, query, update and delete
it the same way.

### The settings

- **`time:`** names the field the records are kept by: a required
  `Instant`, or a `CalendarDate` for records kept by day. No update sets
  it, since a record's time decides its partition, so a write that would
  is refused where it is written. A `generated: Generated.on_create` field
  is the usual choice when the time is when the record arrived.
- **`partition:`** is how much time one partition holds, a duration
  written out, from `1h` to `365d`, 7 days when you leave it out. Pick one
  that keeps a partition's rows for its busiest span well within your
  database server's memory. A change to it applies to the partitions made
  after the migration that changes it, as TimescaleDB applies it.

### What the database holds

The entity's table is a hypertable, made by the migration that adds
`time_series:`. TimescaleDB needs every unique index of a hypertable to
hold its time column, so the table's primary key is `id` and the time
field together, and every unique rule on the entity names the time field
too. Its `id` is still the record's identity to your code, a version 7
UUID Jadpo makes, so it is unique all the same.

A time-series entity is refused where it can't be kept this way, each as
`data.time_series_invalid`, naming what to change:

- a store that isn't PostgreSQL, such as D1 or Redis;
- an `id` that callers supply ([Ids the client makes](#ids-the-client-makes)),
  since only the pair is unique in the database;
- a reference to it from another entity, since TimescaleDB drops whole
  partitions and a reference couldn't follow;
- a unique rule without the time field;
- a `File` field, an `audit:` section or a `total:` counting its records,
  since dropping a partition removes rows without the writes that keep
  those;
- the entity the principal's `user:` or `service:` names.

Here a sensor would keep its latest reading by reference:

```jadpo check project=e-series-referenced file=app.jadpo hidden
application {}
```

```jadpo check project=e-series-referenced file=domains/sensing/entities/measurement.jadpo hidden
use sensing/entities { Sensor }

/// One temperature a sensor reported.
entity Measurement {
    id: Uuid
    sensor_id: Sensor.id {
        on_delete: OnDelete.cascade
    }
    sampled_at: Instant
    temperature: Temperature

    time_series: {
        time: sampled_at
        partition: 1d
    }
}
```

```jadpo check project=e-series-referenced file=domains/sensing/entities/sensor.jadpo expect=data.time_series_invalid
use sensing/entities { Measurement }

/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    latest_id: Measurement.id? {
        on_delete: OnDelete.cleared
    }
}
```

```text output
error: `Sensor.latest_id` refers to `Measurement`, a time-series entity
 --> domains/sensing/entities/sensor.jadpo:6:5
  |
6 |     latest_id: Measurement.id? {
  |     ^^^^^^^^^ a reference to a time series
  reason: TimescaleDB drops old `Measurement` records a partition at a time, which a reference to one couldn't follow, so nothing may refer to a time-series entity.
  next: Keep what `latest_id` needs of the record on `Sensor` itself, or remove `time_series:` from `Measurement` (agent)
  rule: data.time_series_invalid
  help: https://jadpo.dev/docs/errors/data.time_series_invalid

check failed: 1 error, 3 files
```

The sensor keeps what it needs of its latest reading itself, such as its
temperature, or a query finds the newest reading when it is asked for.

### The extension

The first migration that adds a time-series entity starts with `CREATE
EXTENSION IF NOT EXISTS timescaledb;`, as the first geometry starts with
PostGIS's ([PostGIS, only when something needs
it](20-geospatial.md#postgis-only-when-something-needs-it)). TimescaleDB
must also be in the server's `shared_preload_libraries`, which only
whoever runs the server can set. A server without it, or a role that
can't create it, stops `jadpo migrate apply` before anything changes,
with `migration.extension_missing`, which says which of the two it is.
The compiler can't see a server, so `jadpo check` never refuses a
time-series entity for its server.

Jadpo uses only TimescaleDB's Apache-licensed part: hypertables,
`time_bucket` and dropping partitions with `drop_chunks`. So a server
with either of TimescaleDB's editions serves it. Which hosted PostgreSQL
services offer TimescaleDB, and which edition, differs from one to the
next and changes; check your provider's list of extensions.

`jadpo dev` and `jadpo test` start their disposable PostgreSQL with
TimescaleDB preloaded when the project has a time-series entity, which
needs TimescaleDB installed beside PostgreSQL on your machine. A server
you name in `JADPO_TEST_DATABASE_URL` needs it preloaded too. What
`jadpo migrate apply` prints for a server that has TimescaleDB and
doesn't preload it:

```text
error: `main`'s server doesn't preload `timescaledb`
  reason: `timescaledb` is TimescaleDB, which keeps the project's time-series entities in hypertables; there is no fallback, since their tables are made as hypertables. The project's migrations create it, and its database server offers it, but the server must load it when it starts, through `shared_preload_libraries`, which it doesn't name, so nothing was applied. Only whoever runs the server can set it.
  next: Add `timescaledb` to the server's `shared_preload_libraries` and restart it (on a hosted service, in its settings), then run the command again (human)
  rule: migration.extension_missing
  help: https://jadpo.dev/docs/errors/migration.extension_missing
```

### Changing a time-series entity

- **Adding `time_series:`** to an entity with records moves its rows into
  the hypertable in the migration, which holds the table locked while it
  copies them, so `jadpo migrate new` writes a comment saying so above
  the statement, and the migration is best applied when the table is
  quiet.
- **Removing it** is refused, as `data.time_series_invalid` on the entity
  and by `jadpo migrate new`, since TimescaleDB can't turn a hypertable
  back into a table: declare a new entity and copy the records across.
- **Changing `time:`** is refused the same way, since TimescaleDB can't
  partition a hypertable by another column.
- **Changing `partition:`** sets how much time each partition made from
  then on holds, `set_chunk_time_interval`; those already made keep
  theirs.

### Reading and dropping by time

A query on a time-series entity is written as any query is. One whose
condition bounds the time field, such as `Measurement.sampled_at >= since`,
lets PostgreSQL skip every partition outside it, and the index on the
time field the migration makes finds the rows within each:

```jadpo check project=readings file=domains/sensing/queries/measurements_since.jadpo
use sensing/entities { Measurement, Sensor }

/// A sensor's readings since a time, newest first.
query measurements_since(sensor_id: Sensor.id, since: Measurement.sampled_at) -> List<Measurement> {
    from: Measurement
    where: Measurement.sensor_id == sensor_id and Measurement.sampled_at >= since
    order: [Measurement.sampled_at desc]
    limit: 100
}
```

```jadpo check project=readings file=domains/sensing/actions/add_sensor.jadpo hidden
use sensing/entities { Sensor }

/// Adds a sensor.
action add_sensor(name: Sensor.name) -> Sensor {
    return Sensor.create {
        set: {
            name: name
        }
    }
}
```

```jadpo check project=readings file=domains/sensing/actions/record_measurement.jadpo migrate=initial
use sensing/entities { Measurement, Sensor }

/// Keeps one temperature a sensor reported.
action record_measurement(
    sensor: Sensor,
    sampled_at: Measurement.sampled_at,
    temperature: Measurement.temperature
) -> Measurement {
    return Measurement.create {
        set: {
            sensor_id: sensor.id
            sampled_at: sampled_at
            temperature: temperature
        }
    }
}
```

```jadpo check project=readings file=domains/sensing/actions/record_measurement.test.jadpo
use sensing/entities { Measurement, Sensor }
use sensing/actions { add_sensor }
use sensing/queries { measurements_since }

test "a sensor's readings are kept and read back by time" {
    var sensor: Sensor = add_sensor("Kitchen")
    var first: Measurement = record_measurement(sensor, "2026-12-20T08:00:00Z", 19.5degC)
    var second: Measurement = record_measurement(sensor, "2026-12-24T08:00:00Z", 21degC)
    var found: List<Measurement> = measurements_since(sensor.id, "2026-12-23T00:00:00Z")
    assert found == [second]
    var kept: Measurement = attempt Measurement.get(first.id)
    assert kept == first
}
```

The test runs against a database with TimescaleDB, as every test of a
project with a time-series entity does. Readings are counted by
the hour or by the minute with a [time bucket of an
instant](06-reads-and-writes.md#a-time-bucket-of-an-instant), and old ones
go a partition at a time through the entity's `retention:`
([On a time-series entity](15-personal-data.md#on-a-time-series-entity)).

Jadpo doesn't compress partitions, and keeps no continuous aggregates, the
totals TimescaleDB can keep up to date as rows arrive. A report over many
readings is an aggregate query, and a query's `cache:` keeps one that is
read often ([Caches](#caches)).

## Storage types
<!-- topic: storage-types -->

You never name a column type. Jadpo picks the database's own type for each
field's type. These are PostgreSQL's:

| Field type | PostgreSQL |
|---|---|
| `Uuid` and types based on it | `uuid` |
| `Int` | `smallint`, `integer` or `bigint`, from the declared range |
| `Decimal { scale: 2 }` | `numeric(p, 2)` |
| `Bool`, `Text`, `Bytes` | `boolean`, `text`, `bytea` |
| `Instant`, `CalendarDate` | `timestamptz(3)`, `date` |
| `Duration` | `bigint`, in milliseconds |
| `Enum` without data | `text` holding the name the variant was born with; a standard enum holds its code, `GBP`, `Europe/London` |
| `Money` ([Money and payments](19-standard-library.md#money-and-payments)) | two columns, always: `<field>_amount bigint` of minor units and `<field>_currency char(3)`, with a check constraint holding the currency to the one a type fixes |
| `ZonedTime` ([Zones and local times](10-configuration-and-time.md#zones-and-local-times)) | two columns: `<field>_instant timestamptz(3)` and `<field>_zone text` holding its zone's code |
| `Enum` with data, `Object`, `List`, `Set`, `Map` | `jsonb` |

Structured fields, recursive ones included, are stored whole as `jsonb`,
in the API's JSON, which caches and Redis entities hold too
([Structured values](#structured-values)).

The database enforces types, required fields, keys and references, and
holds each field's variants, bounds and lengths as a `CHECK` constraint
([A field's rules in the database](#a-fields-rules-in-the-database)).
The application checks every rule, those included. A variant, and a field or a
variant inside a value stored as JSON, is stored by the name it was born
with, so renaming one keeps what is stored
([What a rename keeps](#what-a-rename-keeps)).

### Standard types in columns

A standard type made of several parts is stored in a column for each part, as
`Money` is, rather than as `jsonb`
([How a standard value is sent, stored and shown](19-standard-library.md#how-a-standard-value-is-sent-stored-and-shown)).
Each column is named `<field>_<part>`:

- a part that may be `none` is a column that may be `NULL`;
- an amount of money takes two columns, and another standard object its
  own;
- a choice's variant's name goes in `<field>_kind`, then each part its
  variants hold;
- a `ZonedTime` goes in `<field>_instant` and `<field>_zone`.

A range is one column of PostgreSQL's range type of its ends, a
`LocalTime` is `time`, and a `LocalDateTime` is `timestamp` without a zone,
each named for the field. Every standard enum holds its code
(`Europe/London`, `GET`), as `Currency` does. A quantity's column carries
a comment naming its kind and SI unit (`Length in metres (m)`). A rate
type's fixed `from:` and `to:` get check constraints, as a `Money` type's
`currency:` does.

Only the standard collections (`RichText`, `RichTextBlock`,
`LocalisedText`) stay structured `jsonb`, holding their contract's JSON,
which the route codec writes and reads back.

A geometry (`Point` and the other five, or `Geometry`) is one PostGIS
`geography` column. It is untyped, and a check constraint holds it to its
geometry type and to WGS84. The first migration with one creates the
extension ([Storing geometries](20-geospatial.md#storing-geometries) under Geospatial).

### Changing what a field allows

When you change an enum's variants, or a field's bounds, lengths or pattern,
the database needs a migration, and `jadpo check` says so. What it takes
depends on the change:

- **A change that allows more**, such as a variant added or a longer
  `max_length`, is a migration with nothing to run.
- **A change that allows less**, such as a variant renamed or removed, a
  shorter `max_length` or a smaller range, needs a decision. `backfill:`
  gives the records already stored, whose value the field no longer
  allows, one it does. The migration's SQL replaces exactly those.

Here `large` is taken out of `BoxSize`, and parcels stored as large become
medium:

```jadpo check project=narrowing file=app.jadpo hidden
application {}
```

```jadpo check project=narrowing file=domains/shipping/types/box_size.jadpo hidden
type BoxSize = Enum {
    small
    medium
    large
}
```

```jadpo check project=narrowing file=domains/shipping/entities/parcel.jadpo hidden migrate=initial
use shipping/types { BoxSize }

entity Parcel {
    id: Uuid
    size: BoxSize
}
```

```jadpo check project=narrowing file=domains/shipping/types/box_size.jadpo migrate=drop_large
type BoxSize = Enum {
    small
    medium
}
```

database/migrations/20261020T1401_drop_large/changes.jadpo:

```jadpo check project=narrowing file=database/migrations/20261020T1401_drop_large/changes.jadpo migrate=finish
// changes.jadpo
/// Stops sending large boxes.
migration {
    Parcel.size: {
        backfill: BoxSize.medium  // parcels stored as large become medium
    }
}
```

The migration's SQL is `UPDATE "parcel" SET "size" = 'medium' WHERE
"size" NOT IN ('medium', 'small')`.

**A new `pattern:`** allows less too, and takes a `backfill:` the same
way. PostgreSQL's regular expressions aren't Jadpo's, so no SQL finds the
values it refuses: `jadpo migrate apply` reads every stored value in
batches, checks each with the field's rules now, and writes the
backfill's value back for those they refuse, worked out in Jadpo even when
it is written out. Here a code takes capital letters only:

```jadpo check project=new-pattern file=app.jadpo hidden
application {}
```

```jadpo check project=new-pattern file=domains/shop/entities/item.jadpo hidden migrate=initial
entity Item {
    id: Uuid
    code: Text
}
```

```jadpo check project=new-pattern file=domains/shop/entities/item.jadpo migrate=capital_codes
entity Item {
    id: Uuid
    code: Text {
        pattern: "[A-Z]+"
    }
}
```

database/migrations/20261020T1401_capital_codes/changes.jadpo:

```jadpo check project=new-pattern file=database/migrations/20261020T1401_capital_codes/changes.jadpo migrate=finish
/// Holds codes to capital letters.
migration {
    Item.code: {
        backfill: "UNKNOWN"  // codes stored with anything else
    }
}
```

The migration's SQL says how (`-- rewrite Item.code: in Jadpo, 1000 rows
a batch, …`), and `jadpo migrate apply` reports the values it replaced
(`3 rows rewritten in 2 batches in Jadpo`).

**A backfill worked out from each record** refits too
([Computed backfills](#computed-backfills)). It reads the field it refits,
and any other field its migration refits, as the built-in type its column
holds, as it reads a retired field, since a stored value may break the
rules the field has now; an enum's isn't offered. So a shorter `Name`
keeps the start of each name too long for it:
`backfill: Name(text.keep_first(Item.name, 5))`. With a SQL form, and no
new pattern, the rows breaking what the field allows now are replaced by
`UPDATE` in batches (`-- rewrite Item.name: by UPDATE, …`); otherwise in
Jadpo, as for a new pattern. A value the field allows is never touched.

As with any refit, a server still on the old build may write a value the
field no longer allows after its row was refitted; such a value is a
fault when read, as any stored value that breaks its rules is
([A stored value is checked when it is read](#a-stored-value-is-checked-when-it-is-read)).
The database's check keeps allowing it until the next migration
([A field's rules in the database](#a-fields-rules-in-the-database)).

An older snapshot that doesn't record what fields allow has it recorded by
the next migration, with nothing to decide.

### A field's rules in the database

The database checks some of a field's rules too, so it refuses a bad value
even when something other than Jadpo writes it. Here a tool's name has a
maximum length, and its `stars` go from 1 to 5:

```jadpo check project=rules-in-the-database file=app.jadpo hidden
application {}
```

```jadpo check project=rules-in-the-database file=domains/workshop/types/stars.jadpo hidden
/// How well a tool works.
type Stars = Int {
    min: 1
    max: 5
}
```

```jadpo check project=rules-in-the-database file=domains/workshop/entities/tool.jadpo migrate=initial
use workshop/types { Stars }

entity Tool {
    id: Uuid
    name: Text {
        max_length: 40
    }
    stars: Stars
}
```

The first migration makes the table with its checks:

```sql
ALTER TABLE "tool" ADD CONSTRAINT "tool_name_rules" CHECK (char_length("name") <= 40);
ALTER TABLE "tool" ADD CONSTRAINT "tool_stars_rules" CHECK ("stars" >= 1 AND "stars" <= 5);
```

Each field's rules go in one `CHECK` constraint, `<table>_<column>_rules`. It
holds what PostgreSQL can test: an enum's variants, a number's `min:` and
`max:`, and the `min_length:` and `max_length:` of text or bytes, counting
characters as Jadpo does. Only the application checks the rest: a pattern, a
format and a built-in type's own check (`Email`), since PostgreSQL's regular
expressions aren't Jadpo's, and every rule of a field kept as JSON or
encrypted. `none` breaks no check.

On a table that has rows, a check is added `NOT VALID`, which holds every
row written from then on without reading one. A step of its own then proves
it against the rows already there, and locks out neither reads nor writes. While stored values break it, `jadpo migrate apply` is
refused, naming how many and never a value. The check stays, holding
every new write, and the next run carries on from the proof once those
records are given values the field allows.

When what a field allows changes, its check changes so that neither
build has a write refused: the one still running while the migration is
applied, and the one deployed after it.

- **A change that allows more**, such as `max: 10`, widens the check in
  its own migration, before the new build runs, since every value the old
  build writes is allowed by both.
- **A change that allows less**, a refit, keeps the check it had in the
  refit's own migration, since a server still on the old build may write
  a value the narrower rule refuses. The next migration made after it
  carries the narrower check. So deploy the build carrying a refit before
  making the next migration. The check waiting is no drift: `jadpo check`
  doesn't report it, and it never makes a migration of its own.
- **A change both ways**, such as `min: 2` and `max: 10` from `min: 1`
  and `max: 5`, holds what either build allows, `min: 1` and `max: 10`,
  until the next migration.

A retired field's check stays while its column does, for servers still
on the old build. An older snapshot, written before the database held
fields' rules, has its checks added by the next migration, each added
`NOT VALID` and then proved.

### A stored value is checked when it is read

Every stored value is checked when it is read, by its field's validator:
the same check a write and a backfill use. That is the field's own rules,
then its type's along its chain, a built-in type's own check (`Email`,
`Url`), and a standard object's rules across its parts. Nothing checks a
value twice, and a value a write would keep is never refused on read.

Every read that makes a stored value checks it: a query's records, `get`,
each kind of include (a parent, a child, children), a nearest query's
records, a map layer's properties and geometry, a `geo.` condition's
recheck, and the record a `create` or an `update` gives back, with every
stored field it holds. So does each field a backfill worked out in Jadpo
reads.

An aggregate makes a stored value only for a group by a field and for
`min` and `max`, which are checked. A count, a sum, an average and a time
bucket are worked out, not stored, so a sum past a field's `max:` is no
defect. A field kept as JSON is read by its codec with its type's and the
field's rules ([Structured values](#structured-values)), and not checked
again. A field a migration retires has no declaration left, so a backfill
reads it as its built-in type alone.

**A row that breaks a rule.** A row written around Jadpo that breaks a
rule, a pattern or a format, or one PostgreSQL's check doesn't hold yet
([A field's rules in the database](#a-fields-rules-in-the-database)), is
a defect naming the field and the rule as written, never the
value: `` a stored `Tool.stars` that breaks `max: 5` ``. So the fault
behind a 500 or a stopped backfill names what to fix and leaks nothing.
`none` breaks no rule. A backfill stops as it does on any defect, naming
the record's key (`it read a stored …`).

`scale:` can't break on read. A decimal with `scale:` is kept in a
`numeric(p, s)` column, which rounds anything written into it to its
places, so ranges, lengths and patterns are the rules such a row can
break.

A query compares a stored value as code compares it, part for part in
named columns and as its JSON in a `jsonb` column
([Values kept in several columns or as JSON](06-reads-and-writes.md#values-kept-in-several-columns-or-as-json)).

## Structured values
<!-- topic: structured-values -->

A field can hold more than one simple value: an object, a list, a set, a map
or an enum with data. Each is kept whole, as JSON, in one `jsonb` column:

```jadpo check project=structured-fields
type Tag = Text {
    max_length: 20
}

type ParcelWeight = Mass {
    min: 0g
    max: 100kg
}

/// What is printed on a parcel.
type Label = Object {
    line: Tag
    note: Tag?
}

/// How a parcel leaves.
type Delivery = Enum {
    pickup
    courier: {
        company: Tag
        weight: ParcelWeight
    }
}

entity Parcel {
    id: Uuid
    label: Label
    tags: List<Tag>
    weights: Map<Tag, ParcelWeight>
    delivery: Delivery
    second_label: Label?  // `NULL` when it is `none`
}
```

The column holds exactly what `json.write` writes for the type. It is read
back as a request's body is, with every rule of its type and of the field.
`second_label` is `NULL` in the database when it is `none`.

A parcel going by courier keeps `{"tag": "courier", "company": "Swift", "weight":
{"value": "0.92", "unit": "kg"}}` in `delivery`, and one to be picked up
keeps `"pickup"`. Its `weights` are `{"box": {"value": "0.12", "unit":
"kg"}, "loaf": {"value": "0.8", "unit": "kg"}}`, the keys in their
canonical order.

A set, and a map's keys, are written in their canonical order, and a
variant without data as its name, as on the wire. PostgreSQL keeps
`jsonb` in its own key order and spacing, so the text isn't byte for byte
what was written, but it reads back `==`.

- **What a stored value may hold:** what that JSON holds. That is values
  built on the built-in and standard types, enums, and `Object`s made of
  them, in lists, sets and maps, a type that holds itself included.
- **What it may not hold.** An `Input`, an `Output`, an event, a failure,
  an email, a message or a prompt inside one, a map keyed by a type with
  no single text form, a format and a plural count are each
  `data.field_without_json` (under "Errors"). A secret value, an API token
  or a service key, an entity and text for people are refused inside a
  stored value as they are in a column of their own
  (`type.secret_exposed`, `type.auth_credential_stored`,
  `data.entity_in_field`, `type.presentation_text_persistence`). A
  `PasswordHash` is kept, as a field of its own is; every `Input` and
  `Output` that would carry one off the server is already refused
  ([Standard library](19-standard-library.md)).
- **A value that doesn't read is a fault.** A row edited outside Jadpo
  whose JSON breaks a rule, isn't its type, or is past the limits below,
  is a fault when it is read. The fault names the rule and where in the
  value it broke (`max` on `weight`), never the value.
- **`none` is the column's `NULL`,** never JSON's `null`. A JSON `null` in
  the column is a row written outside Jadpo, and a fault. Inside the
  value, a part that is `none` is JSON's `null`, as the wire writes it.
- **A query compares one as its JSON, and sorts by none.** `==`, `!=` and
  `in` compare the column with a parameter or an enum value, which the
  codec writes when the query runs as a write keeps it, so two values are
  equal exactly when their JSON is
  ([Values kept in several columns or as JSON](06-reads-and-writes.md#values-kept-in-several-columns-or-as-json)).
  A type holding a decimal without `scale:` isn't compared, since its JSON
  keeps the places `==` ignores. An order by one is `query.order_field`.
  The field is read whole wherever its record is.
- **A unique rule or an index holds its digest.** A unique rule or an
  index you declare may cover one: it holds the digest of the value's
  JSON
  ([A unique rule over a structured value](#a-unique-rule-over-a-structured-value)),
  and a `kind: IndexKind.json` index the value itself
  ([Special kinds of index](#special-kinds-of-index)).
- **An update by `id` copies one.** On the right of an update by `id`'s
  `set:`, `Parcel.label` is the stored value, which the database copies
  as it is (`SET "previous_label" = "label"`), so `relabel` above keeps
  the old label in the same statement that writes the new. The database
  works nothing else out from one
  ([Counters and other one-step updates](06-reads-and-writes.md#counters-and-other-one-step-updates)).
- **A lifecycle sets and tests one only as `none`.** A lifecycle tests one
  only with `== none` or `!= none`, and a transition or `initial:` sets
  one only to `none` (`data.lifecycle_condition`,
  `data.lifecycle_value`), since its conditions and values are written as
  SQL literals, which hold no JSON. Any other value is written by an
  action, through the codec.
- **An id inside is a value, not a reference.** A `User.id` inside a
  stored value has no foreign key and no `on_delete:`, as an event's
  payload has none ([Background work](12-jobs-and-events.md)). A link the
  database must keep is a field of its own, or a link entity.
- **Policy is the field's.** A field's `policy:` covers its whole stored
  value, as any field's does. A field of an `Object` takes no `policy:`
  (`type.unknown_setting`), and a part is read only by reading its field,
  so [Policy](09-policy.md)'s proofs hold it as they hold the field.
- **Limits.** A stored value is at most 1 MiB of JSON, the most a
  request's body may be ([HTTP](07-http.md)), nested at most 128 arrays and
  objects deep, the most a request's body is read to. So whatever is kept
  could have arrived in a request and always reads back. Writing a larger
  or deeper one is a fault naming the limit, as is reading one written
  outside Jadpo. PostgreSQL's own limit on `jsonb` is far above both.
- **Encodings.** The column holds the contract's JSON, so a standard type
  inside it is pinned by that type's golden file and the release's
  encoding
  ([Changing a standard type's encoding](19-standard-library.md#changing-a-standard-types-encoding)).
  Like an entity's columns, a JSON column records no encoding of its own:
  a release that changed what a standard type's JSON holds would come with
  the migration that rewrites stored values.
- **Event payloads use the same codec.** Every event type is numbered in
  the plan's JSON table, by the identity key the outbox's `event` column
  records, so the outbox writes and reads a payload through the one codec,
  with the type's rules applied on read
  ([Background work](12-jobs-and-events.md)). No job takes arguments yet
  (a schedule's `run:` takes none). A batch's saved values are numbered in
  the same table by their types.

### Migrating structured values

Each migration's snapshot records what a JSON column's type reads (its
`allows` holds `json`):

- the value's shape: a value built on a built-in or standard type, with
  the bounds, lengths, patterns and places along its chain and any other
  rule as text; a part that may be `none`; a list, a set or a map with its
  lengths;
- each of your app's objects and enums it names, by name, with an
  object's fields and rules across its fields, and an enum's variants and
  their fields.

The field's own settings count, as they do for any column. So changing the
stored type, or the field's own rules, is drift like any other.

**When a change runs nothing.** A change runs nothing only when the new
type can be shown to read every value the old one wrote: the same built-in
or standard type and places, every other rule the same, no bound or length
tighter or new, no pattern new, a part made optional but never required, a
list never made a set, rules across fields only removed, and variants only
added, each with the fields it had. An object's JSON is read member for
member, every field required and no other allowed, so adding a field (even
one that may be `none`) or removing one may read less. A type renamed
reads as its shape.

**Any other change may read less.** The migration checks every stored
value in batches, before anything else in the migration, and `jadpo
migrate apply` refuses it while any value doesn't read. A `backfill:`
rewrites those values instead; you need to write one only then. A type
`jadpo fix` swapped for a standard one inside such a value needs none:
the migration converts each where it is and rewrites the value
([Swap to the standard type](19-standard-library.md#swap-to-the-standard-type)). Here `Tag`
gets shorter, and parcels whose label no longer fits are relabelled:

```jadpo check project=structured-migration file=app.jadpo hidden
application {}
```

```jadpo check project=structured-migration file=domains/shipping/types/tag.jadpo hidden
type Tag = Text {
    max_length: 20
}
```

```jadpo check project=structured-migration file=domains/shipping/types/label.jadpo hidden
use shipping/types { Tag }

/// What is printed on a parcel.
type Label = Object {
    line: Tag
    note: Tag?
}
```

```jadpo check project=structured-migration file=domains/shipping/entities/parcel.jadpo hidden migrate=initial
use shipping/types { Label }

entity Parcel {
    id: Uuid
    label: Label
}
```

```jadpo check project=structured-migration file=domains/shipping/types/tag.jadpo migrate=shorten_tags
type Tag = Text {
    max_length: 12
}
```

database/migrations/20261020T1401_shorten_tags/changes.jadpo:

```jadpo check project=structured-migration file=database/migrations/20261020T1401_shorten_tags/changes.jadpo migrate=finish
// changes.jadpo
/// Shortens tags, relabelling parcels whose line no longer fits.
migration {
    Parcel.label: {
        backfill: Label {
            line: "Unlabelled"
            note: none
        }
    }
}
```

Without the decision, the migration's SQL reads each batch of labels
(`-- check Parcel.label: in Jadpo, 1000 rows a batch, …`). With it, it
rewrites those the new `Tag` doesn't read (`-- rewrite Parcel.label: …`)
and leaves the rest as they are.

- **The check** comes before anything else in the store's section, so a
  refusal applies nothing of the migration; the migrations before it stay.
  It reads the rows with a value (`NULL` is `none`), 1000 a batch in key
  order. Each batch is its own read-committed transaction under
  `jadpo_migrations`' lock, locking no row and changing nothing, and reads
  each value with the codec of the field's type now, as a query reads it.
  It records nothing as it goes: a run stopped during it starts it again,
  and a refusal clears the migration's progress, so the next run reads
  every value again. The refusal is `migration.apply_failed`, naming how
  many values don't read and the first rule broken and where (``
  `max_length` on `line` ``), never a value.
- **The decision may be left out.** No decision is required: `jadpo
  migrate new` finishes the migration and writes a `changes.jadpo` holding
  only a comment saying how to give one. Writing `backfill:` there and
  running `jadpo migrate new` again replaces that field's check with a
  rewrite.
- **The rewrite** runs in batches, as a backfill worked out in Jadpo does
  ([Computed backfills](#computed-backfills)), recorded in the resume
  marker. Each batch reads the rows with a value, locked `FOR NO KEY
  UPDATE`, reads each with the new type, works the backfill out for those
  that don't read, and writes them back through the codec, leaving the
  rest as they are. The backfill may be written out or worked out from the
  row, as any backfill in Jadpo may. A backfill still reads no
  field held as JSON, its own included, whose old type is gone.
- **Values written meanwhile.** A server still on the old build may write
  a value the new type doesn't read after the check or the rewrite has
  passed its row. As with a narrowed column's refit, no lock holds writes
  to the whole table out for that long, and such a value is a fault when
  read, as any stored value that doesn't read is.
- **A required structured field added to a table with rows** takes a
  `backfill:`, as any other field does. Its value, written out (a
  construction such as `Label { … }`, or a variant) or worked out from the
  row, has no SQL form. So it is always worked out in Jadpo and written by
  the codec of the field's type, as a write keeps it, then made required
  in the same last steps as any backfill.
- **Only the latest migration** is read with the project's code, as for
  backfills. An earlier migration's check or rewrite with rows to read
  stops `jadpo migrate apply` (`Checking Parcel.label for <migration>
  needs the build it was written in`).
- **An older snapshot** that recorded nothing of what a JSON column read
  has the next migration check its stored values, rather than recording
  the type with nothing to do, since nothing shows that the values stored
  then read now. On an empty table the check reads nothing.
- **Output.** `jadpo migrate new` lists "check stored values in batches in
  Jadpo" or "rewrite values no longer read in batches in Jadpo". The live
  line says `Checking Parcel.label in Jadpo  2000 of 5000 rows`. The
  result says `1200 rows checked in 2 batches in Jadpo` or `3 rows
  rewritten in 2 batches in Jadpo`, and `--json` gives each its `work`.

## Migrations
<!-- topic: migrations -->

When you change an entity, the database has to change too. A migration is
one step from one version of the database to the next, and Jadpo writes it
for you. `jadpo migrate new add_priority` compares the entities with the
previous migration's snapshot and writes the next folder:

```text
database/migrations/20261020T1400_add_priority/
  snapshot.json        generated: the whole schema at this point
  postgres.sql         generated: the difference from the previous snapshot
  changes.jadpo        only when a decision is needed
```

When no change needs a decision, `jadpo check` writes the next migration
itself, named after the purpose the changes suggest (`add_priority`), and
says so; with `CI` set it fails naming the command instead
([Migrations](18-records-and-manifest.md#migrations)).

When a change needs a decision, `jadpo migrate new` writes `changes.jadpo`
with a line to fill in for each one, such as `Todo.priority: {}`. `jadpo
check` names what is missing until it is written, and running `jadpo
migrate new` again finishes the migration, writing the decisions into its
SQL. Here a required `priority` is added, so existing rows need a value,
and the legacy flag is retired:

```jadpo check project=migrations file=app.jadpo hidden
application {}
```

```jadpo check project=migrations file=domains/planning/entities/todo.jadpo hidden migrate=initial
entity Todo {
    id: Uuid
    legacy_flag: Bool
}
```

```jadpo check project=migrations file=domains/planning/types/priority.jadpo hidden
type Priority = Enum {
    low
    normal
    high
}
```

```jadpo check project=migrations file=domains/planning/entities/todo.jadpo hidden migrate=add_priority
use planning/types { Priority }

entity Todo {
    id: Uuid
    priority: Priority
}
```

database/migrations/20261020T1401_add_priority/changes.jadpo:

```jadpo check project=migrations file=database/migrations/20261020T1401_add_priority/changes.jadpo migrate=finish
// changes.jadpo
/// Adds a priority to every todo and retires the legacy flag.
migration {
    Todo.priority: {
        backfill: Priority.normal  // existing rows need a value
    }
    Todo.legacy_flag: FieldChange.retired
}
```

| Line | What it does |
|---|---|
| `/// Adds a priority to every todo and retires the legacy flag.` | Says what the migration is for. |
| `Todo.priority: {` | The field this decision is about. |
| `backfill: Priority.normal` | The value every todo already stored gets. |
| `Todo.legacy_flag: FieldChange.retired` | Says code no longer uses the field. Its column stays, with its data. |

- **Forgetting is caught at once.** `jadpo check` fails while the entities
  and the latest snapshot disagree, naming what changed and the command to
  run, so the editor, the build and CI all stop. Loose files, with no
  `app.jadpo`, have no migrations, so the check is a project's.
- **Decisions only where needed:** a value for existing rows of a
  required field, or of a field whose column changes type
  ([Changing a column's type](#changing-a-columns-type)), or retiring a
  field or an entity.
- **Removing data takes two migrations**, and a person
  ([Removing data](#removing-data)).
- **Renames keep their data.** The identity registry, a file Jadpo keeps
  under `database/`, records what each renamed thing was born as
  ([Review and records](18-records-and-manifest.md)), and
  [`jadpo rename`](14-tooling.md#jadpo-rename) writes it. Tables and
  columns keep the names they were born with, so renaming a field keeps
  its column and its rows, and the next `jadpo migrate new` has nothing to
  migrate. A field renamed by hand, without the registry, reads as one
  removed and one added, and the removed one's decision says so, naming
  the `jadpo rename` that keeps its column.
- **Field order is no part of the schema.** PostgreSQL can't move a
  column, so each column keeps its place, a new field's column goes last
  wherever the field is written, and fields written in another order are
  nothing to migrate.
- **Backfills can be worked out** from each row's own fields, for a new
  field that reshapes data the entity already holds
  ([Computed backfills](#computed-backfills)).
- **`jadpo migrate apply`** runs pending migrations as a deploy step, each
  in a transaction, one per store, and records each in the store's
  `jadpo_migrations` table. It refuses a database that applied a
  migration the project doesn't have, or one that changed since. `jadpo
  migrate status` lists the migrations and which a database has applied.
- **A native deployable checks its database.** A native deployable built
  by `jadpo build` refuses to start against a database that hasn't applied
  every migration it was built with, or that applied one that changed
  since, naming the store and the migrations
  ([A native deployable](14-tooling.md#a-native-deployable)). It starts
  after a later one it doesn't have only when that one is safe for it
  ([Going back to the build before](#going-back-to-the-build-before)).
- **The test database.** `jadpo test` gives each action test its own copy
  of a template built from the migrations, on the server
  `JADPO_TEST_DATABASE_URL` names or a disposable one, with copies
  prepared in the background. `--keep-failed` keeps a failed test's copy.

A migration's `postgres.sql` holds a section per store, each opened by a
`-- store: <name>` line. It names every table, column, constraint and
index as the snapshot does: a table after its entity's born name in
`lower_snake_case` (`Todo` is `todo`), a column after its field, and keys
and indexes `<table>_<name>_key`, `_fkey` and `_idx`, cut short with a
digest past PostgreSQL's 63 bytes. Each store that holds an entity also
gets the runtime's [system tables](#system-tables), prefixed `jadpo_`.

### Going back to the build before

When a new version turns out wrong, you can go back by starting the build
before it. A migration is never undone, so the database keeps the new
version's. Whether the older build starts depends on what they did, which
`jadpo migrate apply` works out for each one and records in the store. The
older build starts when every later migration only adds:

- an entity whose fields hold nothing the runtime acts on, and whose
  references are `OnDelete.cascade` or `OnDelete.cleared`;
- an optional field that isn't unique, on an entity with no `lifecycle:`,
  `retention:`, `search:`, `audit:`, `time_series:` or cached records;
- an index.

An added field, in a new entity or an old one, that is personal data,
encrypted, a stored file, a total or has a `retention:` or `erase:` of its
own refuses the older build, which would neither erase it nor keep it up.
So does everything else: a required field, a unique rule, a type that
changed, a new variant, a field or entity retired, any migration with a
decision in `changes.jadpo`, and one whose SQL isn't what `jadpo migrate
new` writes. On D1 every later migration refuses it.

`jadpo migrate apply` says which migrations it applied are of that kind,
so you know before you deploy:

```text
Applied 1 migration to `main`
    20261027T0915_add_email  applied
      going back             a build made before it won't start
```

After one of those, fix the fault in a new version instead. To make a
risky release easy to take back, add an optional field in one version and
make it required in a later one.

An older build that starts beside later migrations logs
`runtime.store_ahead` with their names. Records it writes have `none` in
the fields it doesn't know. It follows its own code in everything else, so
if the new version tightened who may read a record, going back loosens it
again. `jadpo migrate apply`, `jadpo dev` and `jadpo
seed` still refuse a project that lacks a migration its database applied.

### Changing a column's type

Making a column wider, such as a whole number with a larger range or a
decimal with more digits, changes it in place. Any other change of type
can't, since servers still on the old build read and write the column. The
migration adds a second column instead:

1. it adds a new column of the new type, named after the field with
   `__2` (then `__3`), a name no field can take;
2. it fills it from the old column, through the conversion the field's
   `backfill:` gives;
3. the new build reads and writes the new column;
4. the old column stays, retired, until a later migration drops it with
   `--drop`, once no server reads it
   ([Removing data](#removing-data)).

The old column retires with nothing to decide. The field needs a
`backfill:` even when it may be `none`, since its stored values would
otherwise be lost. The backfill reads the field as the built-in type its
old column holds, as a refit does; an old column holding an enum's
variant, a structured value or a value in several columns isn't
offered, so such a field's value is worked out from the record's other
fields. A field whose type `jadpo fix` swapped for a standard type needs
no backfill: each value its old column holds as JSON is converted by its
shape, and each it holds as text is read by the standard type's own
reader
([Swap to the standard type](19-standard-library.md#swap-to-the-standard-type)).
A type that takes other columns, an `Int` becoming an amount of
money, moves the same way. Here a code held as a number becomes text:

```jadpo check project=retyping file=app.jadpo hidden
application {}
```

```jadpo check project=retyping file=domains/shop/entities/item.jadpo hidden migrate=initial
entity Item {
    id: Uuid
    code: Int
}
```

```jadpo check project=retyping file=domains/shop/entities/item.jadpo migrate=code_as_text
entity Item {
    id: Uuid
    code: Text
}
```

database/migrations/20261020T1401_code_as_text/changes.jadpo:

```jadpo check project=retyping file=database/migrations/20261020T1401_code_as_text/changes.jadpo migrate=finish
/// Keeps codes as text.
migration {
    Item.code: {
        backfill: text.from(Item.code)  // read as the number it was
    }
}
```

The migration's SQL adds `code__2` as `text`, fills it in batches by
`UPDATE` (`"code__2" = ("item"."code")::text`), as any computed backfill
is filled ([How a backfill runs](#how-a-backfill-runs)), and makes it
required; `code` stays, no longer required, with its values. A server
still on the old build may change `code` after its row was filled, and
that change doesn't reach `code__2`, so deploy the new build once the
migration has run.

### What a rename keeps

The database keeps the first name each thing had. That goes for tables,
columns, an enum's variants, and each type, field and variant inside a value
stored as JSON. So renaming a variant or a field with
[`jadpo rename`](14-tooling.md#jadpo-rename) keeps every stored value and
leaves nothing to migrate:

```text
variant planning.Status.open -> active
```

`Status.active` is still `open` in `todo.status`, and in each label stored
as JSON that holds one; a todo written after the rename is stored the same
way. The JSON a route sends, and an export's, use the names now. A rule
across an object's fields names them as written, so renaming a field that
such a rule names, inside a value stored as JSON, is a change to migrate.

### Removing data

Removing data takes two steps, and a person must accept it. When you
take a field or an entity out of the source, it is retired: code stops using
it, and its column or table stays with its data, for servers still running
the old build. Dropping it for good is a later migration of its own, which
`jadpo migrate new` writes only when you name what goes:

```jadpo check project=removing file=app.jadpo hidden
application {}
```

```jadpo check project=removing file=domains/planning/entities/todo.jadpo hidden migrate=initial
entity Todo {
    id: Uuid
    title: Text
    legacy_flag: Bool
}
```

```jadpo check project=removing file=domains/planning/entities/todo.jadpo hidden migrate=retire_legacy_flag
entity Todo {
    id: Uuid
    title: Text
}
```

```jadpo check project=removing file=database/migrations/20261020T1401_retire_legacy_flag/changes.jadpo hidden migrate=finish
migration {
    Todo.legacy_flag: FieldChange.retired
}
```

```sh run project=removing
jadpo migrate new drop_legacy_flag --drop Todo.legacy_flag
```

```text output
  compared the entities with 20261020T1401_retire_legacy_flag

  Todo
    - legacy_flag  boolean  dropped: the column and its data go for good

Wrote database/migrations/20261020T1402_drop_legacy_flag/
    snapshot.json  the whole schema at this point
    postgres.sql   1 statement: drop column
    changes.jadpo  every decision made

decision: 1 change waits for a person's acceptance
  next: Stop and ask your user whether to accept it; once they agree, `jadpo acceptance new <purpose>` writes one, and its reason quotes their words. (human)
```

Its `changes.jadpo` says the same, `Todo.legacy_flag: FieldChange.dropped`,
and `postgres.sql` holds the one statement. `jadpo check` then fails until
an acceptance this change adds lists `Todo.legacy_flag:
DataChange.column_dropped` with a person's reason
([Acceptances](18-records-and-manifest.md#acceptances)), and
`jadpo approval` says what goes in plain words: the store, the table, each
column and its type.

| What leaves | First step | Needs a person | Second step | Needs a person |
|---|---|---|---|---|
| A field | Its column retired, `Todo.legacy_flag: FieldChange.retired` | | `--drop Todo.legacy_flag`, `FieldChange.dropped` | `DataChange.column_dropped` |
| An entity | Its table retired, `Todo: EntityChange.retired` | `DataChange.entity_removed` | `--drop Todo`, `EntityChange.dropped` | `DataChange.table_dropped` |
| An entity moved to another store | A new table there, the old one retired, nothing to write | `DataChange.entity_moved` | `--drop Todo` | `DataChange.table_dropped` |

- **A retired entity is out of reach.** Its table keeps its keys and
  indexes for servers on the old build, but no code reads it, and erasure
  and retention no longer reach its records, which is why retiring an
  entity needs an acceptance when retiring a field doesn't. It refers to
  nothing any more, so its rows don't hold back a delete of what they
  named.
- **Land the two steps in separate deploys.** A drop in the same deploy as
  its retirement takes the column from servers still running the old
  build. Nothing checks this for you: the acceptance is where it is
  weighed.
- **What was retired stays retired.** An entity can't take back a retired
  table, nor a field a retired column, until a migration has dropped it. A
  field or entity renamed by hand reads as one removed and one added, so
  its decision says to give it back its name and run `jadpo rename`.
- **Moving copies nothing.** A migration runs against one store at a
  time, so an entity moved to another starts empty there and its records
  stay behind, retired, until you copy them across and drop them.
- **Files are let go of.** Dropping a `File` column or a table with one
  takes a holder from each file its rows hold, in the same transaction,
  and the file's bytes go as any file's do once no record holds them
  ([Deleting and erasing](16-built-in-services.md#deleting-and-erasing)),
  as long as a `File` field still names their store of files. While it is
  only retired, its rows still hold them.
- **The audit trail stays.** No migration removes an entry of
  `jadpo_audit`. A dropped field's values stay in its entries until their
  retention ends, where no caller is shown them
  ([Retention and erasure](16-built-in-services.md#retention-and-erasure)).
  Nothing purges the entries of an entity that is gone, and the report says
  so.
- **System tables stay.** A table of Jadpo's own that nothing asks for any
  more, such as the audit trail's once no entity is audited, stays, with
  nothing to decide and no migration written. It may hold what can't be
  got back. The one exception is the feature flags' two tables once no
  flag is declared: `jadpo migrate new <purpose> --drop jadpo_flags` drops
  both, with an acceptance listing each by its store
  (`main.jadpo_flags: DataChange.table_dropped`), and is refused while a
  flag is still declared
  ([Removing](16-built-in-services.md#removing)).
- **It can't run without its acceptance.** `jadpo migrate apply` refuses
  a project with a removal no acceptance lists with a reason
  ([`migration.drop_not_accepted`](../errors/migration.drop_not_accepted.md)),
  whatever git says, before it reaches a database. So do `jadpo seed` and
  `jadpo dev` on a database they didn't start themselves. A test's database
  and one `jadpo dev` starts are thrown away, so they run it. Editing a
  migration already on the before side so that it removes something needs
  an acceptance too, and a statement that removes what the snapshots keep
  is [`migration.record_invalid`](../errors/migration.record_invalid.md).

## Computed backfills
<!-- topic: computed-backfills -->

A backfill gives a value to the rows already stored. It can work that value
out from each row's own fields, rather than give every row the same one. Here
each todo's priority comes from its legacy flag, through a function in a
library:

```jadpo check project=computed-backfill file=app.jadpo hidden
application {}
```

```jadpo check project=computed-backfill file=domains/planning/entities/todo.jadpo hidden migrate=initial
entity Todo {
    id: Uuid
    legacy_flag: Bool
}
```

```jadpo check project=computed-backfill file=domains/planning/types/priority.jadpo hidden
type Priority = Enum {
    low
    normal
    high
}
```

```jadpo check project=computed-backfill file=domains/planning/entities/todo.jadpo hidden migrate=priority_from_flag
use planning/types { Priority }

entity Todo {
    id: Uuid
    priority: Priority
}
```

```jadpo check project=computed-backfill file=domains/planning/types/legacy_flag.jadpo hidden
type LegacyFlag = Bool {}
```

```jadpo check project=computed-backfill file=domains/planning/libraries/priorities.jadpo
// domains/planning/libraries/priorities.jadpo
use planning/types { LegacyFlag, Priority }

library priorities {
    function from_flag(legacy_flag: LegacyFlag) -> Priority {
        if (legacy_flag) {
            return Priority.high
        }
        return Priority.normal
    }
}
```

database/migrations/20261020T1401_priority_from_flag/changes.jadpo:

```jadpo check project=computed-backfill file=database/migrations/20261020T1401_priority_from_flag/changes.jadpo migrate=finish
// changes.jadpo
/// Replaces the legacy flag with a priority worked out from it.
migration {
    Todo.priority: {
        backfill: priorities.from_flag(LegacyFlag(Todo.legacy_flag))
    }
    Todo.legacy_flag: FieldChange.retired
}
```

### What a backfill may read

`backfill: priorities.from_flag(LegacyFlag(Todo.legacy_flag))` calls the
function for each row. `Todo.legacy_flag` means that row's stored value, as
on the right of an update's `set:` ([Reads and writes](06-reads-and-writes.md)). The
expression may use:

- the entity's fields as they stand before this migration, including one
  this migration retires;
- constants, a `constant` declaration read through its library
  (`priorities.default_priority`, [Constants](03-logic.md#constants));
- pure functions, such as those of the `priorities` library
  ([Project layout and modules](01-project-layout-and-modules.md)).

**What it may not read.** Another entity's field; a field the same
migration adds, which no stored record has a value for yet; and a setting,
directly or through a function it calls, a `crypto` operation's `key:`
included, since `jadpo migrate apply` is given none and each deployment
sets its own. Each is `migration.backfill_outside_row` (examples under
"Errors"). The clock, the random generator, queries and actions are
refused, as in any function.

**A retired field** is read as the built-in type its column holds
(`boolean`, `text`, `uuid`, a whole number, `numeric`, `timestamptz`,
`date`), since its declared type goes with it. So
`LegacyFlag(Todo.legacy_flag)` gives the function the named type it
takes. A retired enum or structured field isn't offered. A field the
migration refits is read the same way, since a stored value may break the
rules it has now
([Changing what a field allows](#changing-what-a-field-allows)).

**Its type** is the field's declared type, as for any value set on the
field ([Reads and writes](06-reads-and-writes.md)). A field with rules of
its own takes a construction, which is refused unless it is proven safe.

**Nothing in a backfill may fail,** since a row whose value failed would
have none. A call or construction nothing handles, or an `attempt` passing
a failure on, is `migration.backfill_can_fail`. A defect, such as an
overflow, still stops the batch: it rolls back, the column stays
consistent, the run stops at that row, and `jadpo migrate apply` names the
record's key and the fault, never the row's values.

**Only the latest migration's backfills are checked,** since `jadpo check`
reads only its decisions. What an earlier one calls ran with the code it
was written against.

There is no freeform SQL in migrations. A backfill is checked Jadpo, so a
migration can't write a value its field's rules forbid.

### How a backfill runs

A literal or an enum's variant (`Priority.normal`) is filled by one
statement in the migration's transaction. Any other value is computed: the
migration adds the column as optional and fills existing rows in batches,
each in its own transaction, so a large table is never locked for the
whole backfill. A last short step fills rows that servers still on the old
build wrote meanwhile, and makes the column required.

When every operation in the expression has a SQL form, each batch is one
`UPDATE`. Otherwise `jadpo migrate apply` reads each batch, works the
values out in Jadpo and writes them back. The generated SQL says which.

**By `UPDATE`.** For the example above, the migration's SQL adds
`priority` as optional, then a line saying how the backfill runs (`--
backfill Todo.priority: by UPDATE, 1000 rows a batch, each batch its own
transaction`), a statement counting the rows left, and one batch, whose
`UPDATE` sets `"priority" = (CASE WHEN "todo"."legacy_flag" THEN 'high'
ELSE 'normal' END)`.

Functions are written in place, up to 16 calls deep: their parameters are
replaced by their arguments' SQL and their `var`s by their values. An `if`
chain whose branches return becomes `CASE`, the last arm its `else`. So
does a `match` on a plain variant, `true` and `false`, a literal, `none` or
`some`. A `var mut`, a loop, or a statement that only runs for its effect
has no SQL form. Each standard operation's form is in
[SQL forms](19-standard-library.md#sql-forms): a whole number is always
`bigint`, a decimal keeps its places, and a defect fails the statement.
These forms, and those of the operators and conditionals, are tested
against the runtime on live PostgreSQL.

A construction keeps its value as the runtime keeps it. Building a type
with a fixed `scale` keeps exactly that many places, rounded half to even
(`decimal.round`'s form, then a cast to `numeric(38, scale)`, which stops
the statement past 38 digits where the runtime faults). So
`Amount(Whole(cost))`, with `Whole` at `scale: 0`, keeps 2.50 as 2 and
3.50 as 4, as `jadpo test` does, and a decimal is stored at its field's
places, rounded half to even, as the runtime stores one. No other rule
changes a value built on `Bool`, `Int`, `Decimal`, `Text`, `Bytes`,
`Uuid`, a date, an instant or a duration: ranges, lengths and patterns
only refuse, a backfill's constructions are proved not to, and text isn't
normalised as it is built. A standard type that changes a value as it is
built (`Html` made safe, a coordinate kept as its double, a secret) has no
SQL form, so a backfill building one runs in Jadpo.

**In Jadpo.** A backfill with an operation that has no SQL form
(`text.upper`, a `var mut`) is worked out by `jadpo migrate apply` in the
interpreter, with values identical to the runtime's. Its line in the
migration's SQL says so (`-- backfill Todo.priority: in Jadpo, 1000 rows a
batch, …`) and names a digest of the code it runs. The digest covers the
backfill's body, every function it reaches (where each is written left
out), the constants they read, every type they name along their chains
with its fields and variants (rules and scales included), and the
toolchain's version, whose runtime works the values out.

A change to any of them makes `jadpo check` ask for the migration to be
written again, as a change to a backfill by `UPDATE` does. A database that
ran the old code refuses the new one as changed, so a resumed backfill
can't fill some rows one way and the rest another. The code it runs is
the project's as `jadpo migrate apply` finds it, which must check without
errors once a row needs it.

Each batch reads up to 1000 rows still without a value, past where the
last ended, in key order, `FOR NO KEY UPDATE`, so a request on the old
build can't change a field the value is worked out from before the batch
commits. It writes the values back in one `UPDATE … FROM unnest($1, $2)`
filling only rows still without one. The step that locks the table reads
and fills the rows written meanwhile the same way. It reads and fills a
value as a query and a write do: one held in one column (the built-in
types, an enum without data, and a standard type held in one, such as a
percentage or a quantity), one held in several (an amount of money's
two, a standard object's parts), each column filled from an array of its
own, and a structured value held as JSON, through the codec. A sealed
value and a vector have no form a backfill reads or writes.

Only the latest migration's backfills are worked out with the project's
code. An earlier migration's backfill in Jadpo that has rows to fill stops
`jadpo migrate apply` (`Filling Todo.priority for <migration> needs the
build it was written in`), keeping every step that committed, so it is
applied with the build that wrote it and then this one. On an empty table
nothing needs working out, so a new database takes every migration at
once. `jadpo dev` applies migrations with the same interpreter; `jadpo
test` builds its database on empty tables, so nothing needs it there.

**Held to the entity's rules.** A backfill is a write, so it keeps every
[rule across the entity's fields](#rules-across-an-entitys-fields) that
reads the field it fills. Only Jadpo holds a record to every rule, so
such a backfill is always worked out in Jadpo, even one with a SQL form
or a value written out. Here each course gets the most seats it offers,
which may never be fewer than its least:

```jadpo check project=backfill-rules file=app.jadpo hidden
application {}
```

```jadpo check project=backfill-rules file=domains/school/types/seats.jadpo hidden
/// A number of seats on a course.
type Seats = Int {}
```

```jadpo check project=backfill-rules file=domains/school/entities/course.jadpo hidden migrate=initial
use school/types { Seats }

/// A course people book seats on.
entity Course {
    id: Uuid
    min_seats: Seats
}
```

```jadpo check project=backfill-rules file=domains/school/entities/course.jadpo migrate=max_seats
use school/types { Seats }

/// A course people book seats on.
entity Course {
    id: Uuid
    min_seats: Seats
    max_seats: Seats

    rule enough_seats: max_seats >= min_seats
}
```

database/migrations/20261020T1401_max_seats/changes.jadpo:

```jadpo check project=backfill-rules file=database/migrations/20261020T1401_max_seats/changes.jadpo migrate=finish
// changes.jadpo
/// Offers at least 12 seats on every course stored.
migration {
    Course.max_seats: {
        backfill: Seats(integer.max(Course.min_seats, 12))
    }
}
```

Its line in the migration's SQL says why it runs in Jadpo (`-- backfill
Course.max_seats: in Jadpo, …, slower than by UPDATE since each record
is first held to the rule Course.enough_seats`), and each batch reads
what the rule reads beside what the backfill reads, each column once
(`SELECT "id", "min_seats" FROM "course" …`). Before a batch writes,
each record is held to the rule as it would be once filled. One that
breaks it stops the run at that record, as a defect does: its batch rolls
back, every batch before it stays, and `jadpo migrate apply` names the
record's key and the rule, never a value (`` Working out
`Course.max_seats` in Jadpo stopped at record `…` ``, since `` the
`Course` it would write breaks its rule `enough_seats` ``). Had the
backfill been `12`, a course already stored with `min_seats` of 20
would stop it so. Once that record keeps the rule, the run carries on
from where it stopped.

A rule over two fields the same migration fills is held when the second
is filled, since until then the first has nothing to be held against:
each backfill passes over a rule reading a field still without a value,
or a stored value that field's own refit will replace, and that field's
backfill holds the record to it.

### Batches, locks and resuming

Every step of such a migration takes `jadpo_migrations`' lock first, as
every migration does. A batch is up to 1000 rows, its own transaction at
read committed, in key order from where the last ended (`"id" > $1 ORDER
BY "id" LIMIT 1000`). It fills only the rows still without a value, so a
batch run twice fills nothing twice, and it takes only its rows' locks.

No step of any migration waits long for a lock. While a step waits to
change a table, PostgreSQL makes every later read of that table wait
behind it, so one long query or a backup would hold up the running
application for as long as it lasts. A step therefore waits two seconds,
rolls back, lets the requests behind it run for a second and tries again,
as does a batch that meets a concurrent change (a deadlock with a request
writing the same rows). After ten tries the run stops, naming the
migration; what committed stays, and the next run carries on.

Every backfill fills before any column is required. A store's section that
fills a backfill in batches runs every backfill's batches first, in the
order their columns are added. One step then locks each table against
writes, never reads (`SHARE ROW EXCLUSIVE`), fills the rows written
meanwhile for each column, and adds a check per column that it has a
value. A backfill written out as one value beside them fills the existing
rows in the section's first step, and again in that step the rows written
meanwhile, and is required with the rest. Alone, it is one statement in
the migration's transaction.

The last steps lock out writes and make no read wait on a scan. The check
is added `NOT VALID`, reading no row, so every row written from then on is
held to it. The next step, a transaction of its own, proves it (`VALIDATE
CONSTRAINT`), reading every row under `SHARE UPDATE EXCLUSIVE`, which lets
reads and writes go on. The last makes each column required, which
PostgreSQL 12 and later do without reading a row once a proved check says
every row has a value, then drops the check and records the migration.
Adding the check, requiring the column and dropping the check each take
`ACCESS EXCLUSIVE` for a moment, which waits for reads already running,
two seconds at most, and holds new ones back meanwhile; no form of `SET NOT NULL` avoids that.
`postgres.sql` opens each such step with a `-- step:` line saying what it
does, and names the check `<table>_<column>_filled`.

The resume marker is a row in `jadpo_migration_steps`: the migration's
name and digest, its next step, and the key the last batch ended at. It is
written in the transaction of the step it records, so a run stopped
anywhere, killed included, leaves the column consistent and carries on
from the step after the last one committed. The table is the runtime's
own, made the first time such a migration runs. A migration's row goes in
the transaction that records it as applied; one whose digest changed
since is refused as changed.

**Progress.** On a terminal, the live line says how far each backfill has
got (`Filling Todo.priority  2000 of 5000 rows`, or `Filling Todo.priority
in Jadpo  2000 of 5000 rows`). In plain output and CI nothing is printed
while it runs, rather than a line per batch. The result lists each
backfill under its migration with the rows it filled, its batches and how
(`2500 rows filled in 3 batches by UPDATE`, or `2500 rows filled in 3
batches in Jadpo (slower than SQL)`), and whether it carried on from an
earlier run. `--json` gives them as `backfills`, each with its `how` (`"in
Jadpo"`). `jadpo migrate new` lists "fill existing rows in batches in
Jadpo" for one worked out in Jadpo.

## System tables
<!-- topic: system-tables -->

Jadpo needs tables of its own in your database, for example to hold events
until they are delivered. You don't write them. Their names start `jadpo_`,
and they go in your migrations like any entity's, so `jadpo check` also fails
when one is out of date.

### Tables in every store that holds an entity

The tables that must commit with an action's own writes go in each store
an action writes, so an action's outbox and
delivery records sit beside the writes they commit with. Jadpo gives them
to every store that holds an entity, since any of them can be written:

| Table | Holds | Described in |
|---|---|---|
| `jadpo_outbox` | Each event an action emitted, with its trace context and how deep in a chain it is | [Background work](12-jobs-and-events.md) |
| `jadpo_deliveries` | Each event's delivery to each subscriber: status, attempts, next attempt, last failure, and while a circuit breaker holds it, its connection and time held | [Background work](12-jobs-and-events.md) |
| `jadpo_handled_deliveries` | Each delivery a subscriber's action handled, committed with its writes in the store it writes | [Background work](12-jobs-and-events.md) |
| `jadpo_idempotency_keys` | Each idempotent request's key, digest and stored response | [Idempotent writes](07-http.md#idempotent-writes) |
| `jadpo_operator_actions` | What an operator did to a delivery with `jadpo deliveries`: when, which action, the item and its state then, the operator's name and the database role | [Background work](12-jobs-and-events.md) |
| `jadpo_circuit_breakers` | Each connection's circuit breaker over the deliveries beside it: its state, the run of failures, when it opened, its pauses and probe, and when its alert was raised | [Background work](12-jobs-and-events.md) |

A subscriber's record that it handled a delivery goes in the store the
subscriber writes, committing with its writes, and refers to no table in
another store
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).

An action with several changing calls keeps a record of them
([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)):

- `jadpo_step_records`: each run's key, action, build, step shape, first
  start, the generation of the runner holding it, whether it diverged,
  and when the alert on unfinished records was raised for it;
- `jadpo_steps`: each step's operation, its request's fingerprint, when it
  was sent and its sealed answer.

They go in the store such an action writes, or `events: { store: }`'s,
only where one is kept. A resumable single keyed changing call with an
existing record store uses these tables for dispatch details only, with
no request fingerprints or encrypted answers, so the provider's safe key
window also bounds its retries ([External services](11-integrations.md)).

### Tables for sign-in

Sign-in reads a credential with its caller's record in one statement, so
these tables go in the store of the entity they belong to
([Sign-in and identity](08-identity.md)). Secrets in them are kept only as verifiers:
a verifier is a one-way digest that Jadpo can check a secret against, but
can't turn back into the secret.

- `jadpo_sessions`, browser sessions and API tokens: each one's user, the
  verifiers of its token and a browser session's CSRF token, when it
  started and ends, and the scopes an API token was issued narrowed to;
  and, in an app that is an OAuth provider, the client an access token was
  given to. Only in the store the principal's user entity lives in.
- `jadpo_service_keys`: each key's service, its verifier, and when it was
  issued and expires. Only in the store its service entity lives in.
- `jadpo_passkeys`: each passkey's user, its credential ID, the user
  handle its device keeps and the `WebAuthnCredential` it is; and
  `jadpo_passkey_challenges`: each ceremony under way, by its challenge's
  verifier, with what it is bound to and when it expires. Beside the
  sessions they start.
- `jadpo_sign_in_requests`, for magic links: one row per address, by its
  digest, with the latest link's and code's verifiers and the counts the
  limits read. Beside the sessions they start.
- `jadpo_sign_in_links`: each way in and subject a first sign-in linked to
  a user, when `on_first_sign_in:` decides an external token's first
  sign-in ([A person the app has not seen](08-identity.md#a-person-the-app-has-not-seen)).
  Only in the store the principal's user entity lives in.
- `jadpo_oauth_clients`, `jadpo_oauth_requests`,
  `jadpo_oauth_refresh_tokens` and `jadpo_oauth_keys`, when the app is an
  OAuth provider: each client, with its secret's verifier; each request
  for access under way, with its code's verifier; each refresh token's
  verifier, with the approval it continues; and the key ID tokens are
  signed with, sealed
  ([Acting as an OAuth provider](08-identity.md#acting-as-an-oauth-provider)).
  With a service in `principal`, `jadpo_oauth_service_tokens` too: each
  [client credentials](08-identity.md#client-credentials) token's
  verifier, with the service it acts as and its client.
  Beside the sessions they start.
- `jadpo_ai_content`: each model call `ai: { keep_content: }` keeps, by
  the caller it was made for, with its messages and answer sealed and
  whether a streamed answer was given up before its end
  ([Keeping prompts and answers](21-ai.md#keeping-prompts-and-answers)).
  Beside the sessions, so it goes with them.

### What a page was sent

An app with a [page that has a script](22-pages.md#pages-with-a-script) has one
table more, in the database its sessions are in, or else the first by name that
holds any of its records:

- `jadpo_page_answers`: what each such page was sent, hidden as a report hides
  it and deleted after an hour, for [a report of what goes wrong in a
  browser](17-debugging-and-review.md#what-the-browser-saw).

### What people did

An app that says [`analytics: true`](16-built-in-services.md#analytics) has four
more, in the same database as those:

- `jadpo_analytics_events`: each thing that was answered lately, by name, with
  its visit's code, and each version of an
  [experiment](16-built-in-services.md#trying-versions-on-visitors) it was given.
- `jadpo_analytics_totals`: how many there were by the hour and by the day, and
  how long they took.
- `jadpo_analytics_days`: the key each day's visits are coded with, deleted when
  the day is over, and what share of its visits is kept.
- `jadpo_analytics_changes`: each number that really changed.

### The audit trail's table

An audited entity's history commits with the changes it records, so it
goes in the store the entity lives in, created when an entity there has
an `audit:` ([Audit trail](16-built-in-services.md#audit-trail)):

- `jadpo_audit`: each change to an audited record, by the entity's born
  name, the record's `id` and its place among the record's changes; when
  it was made, what kind of change, who made it, through which action,
  request and trace, the record whose delete's cascade made it, and each
  changed field before and after as text, with the encoding that was
  written in. Rows are only ever added, then deleted when the entity's
  audit retention ends, or with their record when erasure deletes it. A
  field's own retention and an erasure that keeps the record blank the
  values they reach
  ([Erasure and the records it keeps](16-built-in-services.md#erasure-and-the-records-it-keeps)).

### Tables for schedules and other state

Schedule state, each schedule's lease included, goes in the store
`schedules: { store: }` names in `app.jadpo`, or the only store when there
is one ([Schedules](12-jobs-and-events.md#schedules)):

- `jadpo_schedules`: each schedule's next due time, lease, the instance
  holding it, and last tick (a time the schedule was due to run);
- `jadpo_schedule_runs`: each run and skipped tick.

They are created when a schedule is declared, with
`jadpo_operator_actions` for what operators did to those runs.

Other features that only keep state name their store the same way
(`flags: { store: main }`), and with several stores a missing one is a
compile error naming the feature. The flags keep `jadpo_flags`, each
flag's state, and `jadpo_flag_changes`, each change `jadpo flags` made
and who made it ([Feature flags](16-built-in-services.md#feature-flags)). Other runtime state (multi-step call
records and batch runs beside the outbox, OAuth grants, poll state, and
webhook and queue de-duplication) follows the same rules and is always in
a database, never a cache
([Built-in services](16-built-in-services.md)).

Every store holding runtime state, including a store holding only AI
usage, also keeps `jadpo_housekeeping`: the owner, lease and last completed
hourly cleanup pass ([Background work](12-jobs-and-events.md)). It is
generated and migrated with the other system tables.

A store whose entities have `File` fields keeps `jadpo_files`, how many
fields hold each stored file, which a trigger on each table with a `File`
column keeps as rows change; it is how a file's bytes are deleted once no
record holds them ([Deleting and erasing](16-built-in-services.md#deleting-and-erasing)).
Its migration makes the trigger, and counts the files existing rows hold.

The manifest holds a `system_table` node for each.
`jadpo_migrations`, which `jadpo migrate apply` keeps, is the runtime's
own and in no snapshot.

### Encodings in system tables

A system table that keeps a value beyond a request records the encoding
it was written in, an `encoding` `smallint`, so a later release reads it
by the form it has
([Changing a standard type's encoding](19-standard-library.md#changing-a-standard-types-encoding)).
Those values are the outbox's payload, a passkey's credential, and a
batch run's saved values and `key:`.

The runtime always writes an encoding, but the column may be `NULL`, for a
row kept before encodings were recorded. A migration adds it to a table
that may hold rows already, with no default, so the same column is the
same everywhere. A passkey with none is read in the form passkeys were
first kept in. A project whose migrations predate the column takes one
migration adding it when `jadpo check` asks (`migration.out_of_date`).

## Seeds
<!-- topic: seeds -->

A seed creates data for development by calling your app's own actions, so
validation, lifecycle and policy apply to it. Each seed is a file in
`database/seeds/`.

database/seeds/local_demo.jadpo:

```jadpo fragment
/// A user with a few todos, for local development.
seed {
    var alice: User = attempt planning.register_user("alice@example.com")
    attempt planning.create_todo(alice.id, "Buy milk")
    attempt planning.create_todo(alice.id, "Book dentist")
}
```

Each line calls an action. The first makes a user and keeps it as `alice`,
and the other two add todos for that user.

A seed is named by its file: `seed { }` in `local_demo.jadpo` is
`local_demo`. It is checked like a test, and its calls run as a test's do
([Calls with no caller](13-testing.md#calls-with-no-caller)). A call that
passes a caller runs as them, under policy. One that passes none runs without
policy, which is how a seed makes the first user who holds a role.

`jadpo seed <name>` runs one
([`jadpo seed`](14-tooling.md#jadpo-seed)). It refuses a production
database: data production needs is a migration backfill. A production
database is any that isn't on this machine: every server the store's
address names must be a Unix socket, `localhost`, `127.0.0.1` or `::1`,
the ones [PostgreSQL over TLS](#postgresql-over-tls) also treats as this
machine. Nothing is run against any store until every store passes
(`seed.production_refused`).

Each run makes new identities. Each action a seed calls commits on its own, so a seed that stops at a failure or a fault
keeps what its earlier calls committed (`seed.failed`). Mail lands in the
dev inbox and provider calls are faked, as under `jadpo dev`, and what its
actions emit is delivered before the command ends.

## Where things live
<!-- topic: where-things-live -->

An entity's file holds only its data definition: its store, fields,
unique rules, indexes, lifecycle, policy and record cache. Every entity
gets generated operations: `Todo.get`, create, update and delete.

Everything else has a folder of its own in the domain, one declaration per
file: every query you write in `queries/`, every action in `actions/` and
every failure in `failures/`.

```jadpo fragment
// domains/planning/failures/todo_not_found.jadpo
type TodoNotFound = Failure {
    kind: FailureKind.not_found
    message: "Todo not found."
}

// domains/planning/actions/complete_todo.jadpo
action complete_todo(todo_id: Todo.id) fails TodoNotFound -> Todo {
    var todo: Todo = attempt Todo.get(todo_id)
    ...
}
```

`Todo.get(todo_id)` above is one of the generated operations. A written
action is called by its name, `complete_todo(todo_id)`, or
`planning.complete_todo(todo_id)` from another domain when it is public.

There is no `self`. A parameter `todo: Todo` is a snapshot of the record,
and `todo_id: Todo.id` is a reference to it.

## What is built
<!-- topic: data-built -->

Each feature not built yet is `toolchain.not_built_yet` where it is used.

| Feature | Status |
|---|---|
| Entities, their fields, references, unique rules, indexes and stores | Built. |
| Ids the client makes (`supplied: true`) | Built: a create's `id`, held to version 7 and to a day ahead of the clock, a taken one refused in any tenant, on PostgreSQL and D1 ([Ids the client makes](#ids-the-client-makes)). |
| Migrations, computed backfills and the test database | Built. |
| PostgreSQL over TLS and through Hyperdrive | Partly built: both connect. Not built yet: checking a Hyperdrive configuration's caching on a real deploy. |
| D1, and actions on it as reads first and one checked batch of writes | Built: a D1 store's actions as reads first and one checked batch of writes, on Cloudflare and on workerd's local D1, with `jadpo check` refusing what can't run that way, and its migrations in SQLite, applied on this machine or on Cloudflare, a table made again, a backfill worked out in Jadpo, and a type that allows less or may no longer read every value stored, each value checked in Jadpo and those it refuses replaced ([Actions on D1](#actions-on-d1), "D1's migrations"). Delivering events and running schedules on D1, the tick's sweep and a connection's circuit breaker among them, and the rest of the runtime: a batch's run, several keyed in one action, a feature flag's change, AI budgets, passkeys, privacy requests, a deleted record's sign-in state, acting as an OAuth provider, and the operator's commands, on the local D1 or with `--remote` on Cloudflare ([Actions on D1](#actions-on-d1), "Events, schedules and the rest of the runtime"). |
| Lifecycles | Built. |
| Structured values stored as JSON, and their migrations | Built: each is stored whole, read back, migrated, compared in a query, held by a unique rule or an index by its digest, and copied by an update by `id`. |
| The check of every stored value on read | Built. |
| `CHECK` constraints holding fields' rules in the database | Built: variants, bounds and lengths, widened at once and narrowed by the migration after a refit ([A field's rules in the database](#a-fields-rules-in-the-database)). |
| Rules across an entity's fields | Built: an entity's `rule`, kept by every create, update, patch, transition and backfill, checked before the write or in its statement, mapped in `conflict:`, held by a `CHECK` constraint where it has an exact SQL form, and checked on read ([Rules across an entity's fields](#rules-across-an-entitys-fields)); a backfill of a field a rule reads is worked out in Jadpo, each record held to the rule before its batch writes ([How a backfill runs](#how-a-backfill-runs)). |
| Totals the runtime keeps (`total:`) | Built: a `count` or `sum` of related records, with a condition, kept on a field by the database in the same statement as each write to them, cascades, purges and erasures among them, a bound on it refusing the write, proved as a stored copy, and worked out by the migration that adds it ([Totals the runtime keeps](#totals-the-runtime-keeps)). |
| Standard types stored in named columns, and the standard collections | Built: each is stored, read back, and compared and ordered in a query as code compares and orders it. |
| Manifest nodes | Built: a node for each entity's placement, unique rule, index and reference, with `references` edges between entities, one for each system table and migration snapshot, and one for each lifecycle and transition (`lifecycle Todo`, `transition Todo.delete`, with its `when:`, whether it can refuse a record and the fields it sets). |
| Removing data | Built: retiring a field or an entity, moving an entity to another store and `--drop`, each needing its [acceptance](18-records-and-manifest.md#acceptances) ([Removing data](#removing-data)). Copying an entity's records to its new store is yours to do. |
| Other schema changes in `jadpo migrate new` | Built: a new `pattern:` on a stored field, refitted in Jadpo, and a column type changed other than by widening, by the rename pattern ([Changing a column's type](#changing-a-columns-type)). Turning `encrypted:` on or off is refused for good: it needs a data migration ([Encrypted fields](15-personal-data.md#encrypted-fields)). |
| A worked-out backfill for a field that allows less | Built: by `UPDATE` in batches, or in Jadpo. |
| A backfill in Jadpo that fills a value held in several columns, or reads a field held so or as JSON | Built. |
| A query's `cache:` | Built: a route's display read served from the query's cache in Redis or `Driver.memory`, per caller and arguments, and every cached result a committed change could have changed cleared, an erasure's and a purge's included ([Caches](#caches)). |
| Entities in Redis | Built: `expires_after:`, get, create, update and delete by `id`, counters, lookup by a unique field, a page or a count by equality on an indexed field, revisions and grants checked after reading, natively and on Workers ([Entities in Redis](#entities-in-redis)). |
| Record caches (`caches:`) | Built: each record kept whole by `id` but for a sensitive, encrypted or `File` field, a route's read of one by `id` served from it and held to the entity's `read:` grants as it is read, and the copy of each record a change wrote cleared ([A record cache](#a-record-cache)). |
| Clearing only the cache entries a change affects | Built: entries kept apart by the fields a query compares with `==` to an argument and by tenant, the values a write held read in its own statement, and a record cache's copy by record, natively and on Workers, everything else cleared by entity ([What a change clears](#what-a-change-clears)). |
| Index kinds: geographic, HNSW and JSON | Built. |
| Time-series entities on TimescaleDB | Built: `time_series:` with `time:` and `partition:`, the hypertable, its primary key and the index on its time field made by the migration, the extension created as PostGIS is and refused unless the server preloads it, `data.time_series_invalid`, the migrations that add and change it and the changes refused, and `jadpo dev`'s and `jadpo test`'s databases with TimescaleDB preloaded ([Time-series entities on TimescaleDB](#time-series-entities-on-timescaledb)). |
| A database implied only when something needs one | Not built yet: it comes with the first feature that can run without one. |
| Seeds and `jadpo seed` | Built. |
| `jadpo rename` | Built: it writes the identity registry, so a renamed field keeps its column, a renamed entity its table, and a renamed variant or field of an object stored as JSON the name its stored values hold ([Tools](14-tooling.md#jadpo-rename)). |

## Errors

Every error this page's features can produce, with an example that
triggers it and the compiler's actual output. The errors of reading and
writing records, including a write to a field a lifecycle owns, are under
[Reads and writes](06-reads-and-writes.md). An example's hidden files and
the migrations its `jadpo migrate new` steps write are in the page's
source.

- [`data.identity_missing`](../errors/data.identity_missing.md)
- [`data.identity_type`](../errors/data.identity_type.md)
- [`data.entity_in_field`](../errors/data.entity_in_field.md)
- [`data.field_without_json`](../errors/data.field_without_json.md)
- [`data.generated_type`](../errors/data.generated_type.md)
- [`data.record_version_invalid`](../errors/data.record_version_invalid.md)
- [`data.on_delete_required`](../errors/data.on_delete_required.md)
- [`data.on_delete_not_reference`](../errors/data.on_delete_not_reference.md)
- [`data.cleared_required_reference`](../errors/data.cleared_required_reference.md)
- [`data.reference_cycle`](../errors/data.reference_cycle.md)
- [`data.reference_across_stores`](../errors/data.reference_across_stores.md)
- [`data.unknown_field`](../errors/data.unknown_field.md)
- [`data.repeated_field`](../errors/data.repeated_field.md)
- [`data.field_list_required`](../errors/data.field_list_required.md)
- [`data.unique_nullable_field`](../errors/data.unique_nullable_field.md)
- [`data.unique_decimal_places`](../errors/data.unique_decimal_places.md)
- [`data.unique_single_field`](../errors/data.unique_single_field.md)
- [`data.duplicate_rule`](../errors/data.duplicate_rule.md)
- [`data.store_unknown`](../errors/data.store_unknown.md)
- [`data.store_required`](../errors/data.store_required.md)
- [`data.expiry_required`](../errors/data.expiry_required.md)
- [`data.expiry_unexpected`](../errors/data.expiry_unexpected.md)
- [`data.redis_unsupported`](../errors/data.redis_unsupported.md)
- [`data.time_series_invalid`](../errors/data.time_series_invalid.md)
- [`data.unknown_section`](../errors/data.unknown_section.md)
- [`data.reserved_table_name`](../errors/data.reserved_table_name.md)
- [`data.name_too_long`](../errors/data.name_too_long.md)
- [`data.lifecycle_section`](../errors/data.lifecycle_section.md)
- [`data.lifecycle_condition`](../errors/data.lifecycle_condition.md)
- [`data.lifecycle_unknown_field`](../errors/data.lifecycle_unknown_field.md)
- [`data.lifecycle_value`](../errors/data.lifecycle_value.md)
- [`data.lifecycle_initial_required`](../errors/data.lifecycle_initial_required.md)
- [`data.lifecycle_transition_name`](../errors/data.lifecycle_transition_name.md)
- [`data.lifecycle_purge_visible`](../errors/data.lifecycle_purge_visible.md)
- [`data.lifecycle_purge_after`](../errors/data.lifecycle_purge_after.md)
- [`data.lifecycle_purge_since`](../errors/data.lifecycle_purge_since.md)
- [`data.cache_invalid`](../errors/data.cache_invalid.md)
- [`query.cache_invalid`](../errors/query.cache_invalid.md)
- [`migration.out_of_date`](../errors/migration.out_of_date.md)
- [`migration.record_invalid`](../errors/migration.record_invalid.md)
- [`migration.decision_required`](../errors/migration.decision_required.md)
- [`migration.decision_invalid`](../errors/migration.decision_invalid.md)
- [`migration.decision_unknown`](../errors/migration.decision_unknown.md)
- [`migration.drop_not_accepted`](../errors/migration.drop_not_accepted.md)
- [`migration.unfinished`](../errors/migration.unfinished.md)
- [`migration.backfill_can_fail`](../errors/migration.backfill_can_fail.md)
- [`migration.backfill_outside_row`](../errors/migration.backfill_outside_row.md)
