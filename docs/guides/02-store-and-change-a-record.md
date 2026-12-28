# Store and change a record
<!-- topic: guide-store-and-change-a-record -->

By the end of this guide your app will store books, and have actions that
add, change and delete them. Jadpo writes the SQL and the migrations; you
write neither.

A record your app keeps is an entity. Think of a table, where each field
is a column with a Jadpo type. The entity also says who may create, read,
change and delete its records.

You start from an app with one domain, `books`, holding a type for a
book's title.

```jadpo check project=guide-store file=app.jadpo hidden
application {}
```

`domains/books/types/book_title.jadpo`:

```jadpo check project=guide-store file=domains/books/types/book_title.jadpo
/// What a book is called: at least one character, at most 200.
type BookTitle = Text {
    min_length: 1
    max_length: 200
}
```

## Declare the entity

Entities have their own folder in a domain, `entities/`:

`domains/books/entities/book.jadpo`:

```jadpo check project=guide-store file=domains/books/entities/book.jadpo
use books/types { BookTitle }

/// A book the library lends.
entity Book {
    id: Uuid
    title: BookTitle
    isbn: Text {
        min_length: 10
        max_length: 13
        unique: true
    }
    on_loan: Bool
    added_at: Instant {
        generated: Generated.on_create
    }
    changed_at: Instant {
        generated: Generated.on_change
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
```

| Line | What it does |
|---|---|
| `id: Uuid` | The record's key. Every entity has one, and Jadpo makes a new one for each record. |
| `title: BookTitle` | A field whose type carries its rules into the database. |
| `isbn: Text {` | Text with rules of its own: 10 to 13 characters. |
| `unique: true` | Makes the database refuse a second book with the same ISBN. |
| `on_loan: Bool` | `true` or `false`. |
| `generated: Generated.on_create` | Fills the field in once, when the record is made. Your code never sets it. |
| `generated: Generated.on_change` | Fills it in again on every update. |
| `policy: {` | Says who may do each thing to a book. |
| `create: [Access.public]` | Lets anyone create one. |

Letting anyone do everything keeps this guide short. A real app names its
signed-in people, as [Add sign-in](05-add-sign-in.md) shows.

## Write the migration

A migration is the SQL that changes the database to match your entities.
When they disagree, `jadpo check` writes the next one itself if it
needs no decision, and `jadpo migrate new` writes it on its own, comparing
the entities with the last migration:

```sh
jadpo migrate new initial
```

```text
  compared the entities with an empty database

  Book
    + table  book                      new entity

  System tables
    + table  jadpo_circuit_breakers    system table for circuit breakers
    + table  jadpo_deliveries          system table for deliveries
    + table  jadpo_handled_deliveries  system table for handled deliveries
    + table  jadpo_housekeeping        system table for housekeeping
    + table  jadpo_idempotency_keys    system table for idempotency keys
    + table  jadpo_operator_actions    system table for operator actions
    + table  jadpo_outbox              system table for outbox

Wrote database/migrations/20261020T1400_initial/
    snapshot.json  the whole schema at this point
    postgres.sql   15 statements: create table, add unique rule, add reference, create index

next: jadpo check  confirms the migration matches the entities
```

Commit the folder it writes, and never edit it; yours is named after
the time you ran it. The `jadpo_` tables are Jadpo's own bookkeeping,
kept in your database so that it commits or rolls back with your data.

## Add a record

Every entity gets `create`, `get`, `update` and `delete` without your
writing them.

The unique ISBN means a create can be refused. The compiler knows which
rules each write can break, and makes you map each one to a failure in
`conflict:`, so the caller gets a clear `409` rather than a database
error:

`domains/books/failures/isbn_taken.jadpo`:

```jadpo check project=guide-store file=domains/books/failures/isbn_taken.jadpo
/// Another book already has this ISBN.
type IsbnTaken = Failure {
    kind: FailureKind.conflict
    message: "A book with that ISBN is already in the catalogue."
}
```

`domains/books/actions/add_book.jadpo`:

```jadpo check project=guide-store file=domains/books/actions/add_book.jadpo
use books/entities { Book }
use books/types { BookTitle }
use books/failures { IsbnTaken }

/// Adds a book to the catalogue.
action add_book(title: BookTitle, isbn: Book.isbn) fails IsbnTaken -> Book {
    return attempt Book.create {
        set: {
            title: title
            isbn: isbn
            on_loan: false
        }
        conflict: {
            Book.isbn: IsbnTaken
        }
    }
}
```

| Line | What it does |
|---|---|
| `fails IsbnTaken -> Book {` | Says the action gives back a `Book`, or fails with `IsbnTaken`. |
| `return attempt Book.create {` | Creates the book and gives it back as stored. `attempt` passes a failure on to whoever called the action. |
| `set: {` | Gives every field but `id` and the generated ones. |
| `Book.isbn: IsbnTaken` | Fails with `IsbnTaken` when another book has this ISBN. |

[Handle failures](04-handle-failures.md) says more.

## Change a record

To change only the fields a caller sent, give `update` a patch: an
`Input` whose fields are all optional. A field the caller left out
keeps its value.

`domains/books/types/book_changes.jadpo`:

```jadpo check project=guide-store file=domains/books/types/book_changes.jadpo
use books/entities { Book }

/// What a caller may change about a book: any of these, or none.
type BookChanges = Input {
    pick: [Book.title, Book.on_loan]
    optional: all
}
```

`pick:` takes the fields from `Book`, with their types, and
`optional: all` lets the caller leave any of them out.

`domains/books/actions/change_book.jadpo`:

```jadpo check project=guide-store file=domains/books/actions/change_book.jadpo
use books/entities { Book, BookNotFound }
use books/types { BookChanges }

/// Changes the fields of a book that the caller sent.
action change_book(book_id: Book.id, changes: BookChanges) fails BookNotFound -> Book {
    var book: Book = attempt Book.get(book_id)
    return Book.update(book) {
        patch: changes
    }
}
```

`Book.get(book_id)` reads one record, or fails with `BookNotFound`, the
failure Jadpo declares for every entity. A route turns it into a `404`.

`Book.update(book)` changes the record that was read, and gives it back as
stored. `patch: changes` changes only the fields the caller sent. To set
fields from code rather than from a request, give `set:` in place of
`patch:`.

`jadpo sql` shows the SQL an action sends:

```sh
jadpo sql change_book
```

```text
write Book.update
  UPDATE "book"
  SET "title" = CASE WHEN $1 THEN $2 ELSE "title" END,
      "on_loan" = CASE WHEN $3 THEN $4 ELSE "on_loan" END,
      "changed_at" = CASE WHEN $6 THEN $5 ELSE "changed_at" END
  WHERE "id" = $7
    AND ($8::text IS NULL OR "xmin"::text = $8)
  RETURNING "id", "title", "isbn", "on_loan", "added_at", "changed_at"

  writes: updates the Book loaded earlier
  file: domains/books/actions/change_book.jadpo:7
  sends: 1 statement
  $1: whether changes supplies title · boolean
  $2: changes.title · text
  $3: whether changes supplies on_loan · boolean
  $4: changes.on_loan · boolean
  $5: clock.now · timestamptz
  $6: whether changes supplies any of title, on_loan · boolean
  $7: book.id · uuid
  $8: NULL::text · text
```

The `CASE` lines change a column only when the caller sent that field. The
last condition, on PostgreSQL's row version `xmin`, does nothing here,
where `$8` is `NULL`.

## Delete a record

Deleting is the same two steps: read the record, then delete it. `Unit` is
the result of an action that gives nothing back.

`domains/books/actions/remove_book.jadpo`:

```jadpo check project=guide-store file=domains/books/actions/remove_book.jadpo
use books/entities { Book, BookNotFound }

/// Takes a book out of the catalogue.
action remove_book(book_id: Book.id) fails BookNotFound -> Unit {
    var book: Book = attempt Book.get(book_id)
    Book.delete(book)
}
```

## All or nothing

Every action is all or nothing: its writes commit together, or none of
them do. Two people changing the same book at once don't overwrite each
other's changes either. A write to a record the action loaded checks
that nobody changed it in between, and if someone did, Jadpo runs the
whole action again with fresh reads. You write nothing for either.

## Change the entity later

Each time you add, change or remove a field, `jadpo check` fails until
you write the next migration, named for what it does. Here an optional
`author: Text?` field was added at the end of `Book`:

```sh
jadpo migrate new add_author
```

```text
  compared the entities with 20261020T1400_initial

  Book
    + author  text  new field

Wrote database/migrations/20261020T1500_add_author/
    snapshot.json  the whole schema at this point
    postgres.sql   1 statement: add column

next: jadpo check  confirms the migration matches the entities
```

## Read more

[Entities and the id](../language/05-data.md#entities-and-the-id),
[Fields and their settings](../language/05-data.md#fields-and-their-settings),
[Unique rules](../language/05-data.md#unique-rules),
[Migrations](../language/05-data.md#migrations),
[The operations every entity gets](../language/06-reads-and-writes.md#the-operations-every-entity-gets),
[When a write is refused](../language/06-reads-and-writes.md#when-a-write-is-refused) and
[All-or-nothing actions and concurrent changes](../language/06-reads-and-writes.md#all-or-nothing-actions-and-concurrent-changes).
To read records back, see [Query records](03-query-records.md).
