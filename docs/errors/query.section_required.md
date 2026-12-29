# `query.section_required`

A query leaves out a section its result type needs, such as `from:`, or the `limit:` that bounds a list.

## Why Jadpo refuses it

A query's result type says how many records come back, and each kind of
result needs sections of its own. Every query names the entity it reads
in `from:`. A list also needs `order:` and `limit:`, because every list
is bounded. A query that could read a whole table would grow slower as
the table grows, with nothing in the code to show it. `limit: every`
bounds it at every record that matches, up to 10,000.

## What it looks like

main.jadpo:

```jadpo check project=e-section-required expect=query.section_required
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title) -> List<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
}
```

```text output
error: `books_titled` returns `List<Book>` but has no `limit:`
 --> main.jadpo:12:7
   |
12 | query books_titled(title: Book.title) -> List<Book> {
   |       ^^^^^^^^^^^^ no `limit:`
  reason: Every list is bounded: `limit:` is a number, a value whose type has a `max:`, or `every`, for every record that matches, up to 10,000.
  next: Add `limit: every` for every record that matches, `limit: <number>` for at most that many, or return `Page<T>` to read it a page at a time (agent)
  rule: query.section_required
  help: https://jadpo.dev/docs/errors/query.section_required

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A query with no `from:` is refused in the same way, since nothing says
which entity its conditions and order are about:

main.jadpo:

```jadpo check project=e-section-required-from expect=query.section_required
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title) -> List<Book> {
    where: Book.title == title
    order: [Book.id asc]
    limit: 20
}
```

```text output
error: `books_titled` doesn't say what it reads
 --> main.jadpo:12:7
   |
12 | query books_titled(title: Book.title) -> List<Book> {
   |       ^^^^^^^^^^^^ no `from:`
  reason: A query reads one entity, named in `from:`; its conditions, order and includes are about that entity's records.
  next: Add `from: <Entity>` as the query's first line (agent)
  rule: query.section_required
  help: https://jadpo.dev/docs/errors/query.section_required

check failed: 1 error, 1 file
```

## How to fix it

**If the caller wants every book with that title**, add `limit: every`:

```jadpo fragment
    order: [Book.id asc]
    limit: every
```

```jadpo check project=e-section-required-fix-every hidden
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title) -> List<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
    limit: every
}
```

The query gives every book with that title, up to 10,000. When more
match it gives none of them, and the action that called it stops with a
fault rather than give part of the list.

**If a fixed number of books is enough**, add `limit:`:

```jadpo fragment
    order: [Book.id asc]
    limit: 20
```

```jadpo check project=e-section-required-fix-1 hidden
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title) -> List<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
    limit: 20
}
```

The query gives up to 20 books with that title.

**If there can be more than 10,000**, return a `Page<Book>` and read it
a page at a time. The caller passes the page size and the
cursor from the page before:

```jadpo fragment
query books_titled(title: Book.title, size: PageSize, after: PageCursor?) -> Page<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
    page: {
        size: size
        after: after
    }
}
```

```jadpo check project=e-section-required-fix-2 hidden
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title, size: PageSize, after: PageCursor?) -> Page<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
    page: {
        size: size
        after: after
    }
}
```

Each call gives up to `size` books, at most 100, and a `next` cursor
while more remain. Passing that cursor back as `after` gives the next
page.

**If the query has no `from:`**, add it as the first line, naming the
entity it reads:

```jadpo fragment
    from: Book
```

```jadpo check project=e-section-required-from-fix-3 hidden
type Title = Text {
    max_length: 80
}

entity Book {
    id: Uuid
    title: Title
    subtitle: Title?
    available: Bool
}

query books_titled(title: Book.title) -> List<Book> {
    from: Book
    where: Book.title == title
    order: [Book.id asc]
    limit: 20
}
```

The query reads `Book` records, and its `where:` and `order:` test their
fields.

## Related

- [Named queries](../language/06-reads-and-writes.md#named-queries)
- [How many records come back](../language/06-reads-and-writes.md#how-many-records-come-back)
- [Order and pages](../language/06-reads-and-writes.md#order-and-pages)
- [Every record that matches](../language/06-reads-and-writes.md#every-record-that-matches)
- [Pages](../language/06-reads-and-writes.md#pages)
