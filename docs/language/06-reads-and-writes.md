---
title: Reads and writes
area: 6
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Reads and writes
<!-- topic: reads-and-writes -->

How a program reads and changes stored records. You read them with a named
query, and change them in an action, through operations every entity gets.

Where records are stored, and how caches copy them, is on
[Entities, stores and migrations](05-data.md). Who may read or change them
is on [Policy](09-policy.md).

Many of the examples come from a todo app, with a `User`, a `Project` and a
`Todo` in its `planning` domain. [What is built](#what-is-built) lists what
is built.

## Named queries
<!-- topic: named-queries -->

To read stored records, you write a query and give it a name. Here is a
small one: an entity, which is a kind of stored record, like a table with
types ([Entities](05-data.md#entities-and-the-id)), and a query that reads
its ten newest records.

`domains/planning/entities/todo.jadpo`:

```jadpo check project=named-first file=app.jadpo hidden
application {}
```

```jadpo check project=named-first file=domains/planning/entities/todo.jadpo
type TodoTitle = Text {
    max_length: 200
}

entity Todo {
    id: Uuid
    title: TodoTitle
    created_at: Instant {
        generated: Generated.on_create
    }
}
```

`domains/planning/queries/newest_todos.jadpo`:

```jadpo check project=named-first file=domains/planning/queries/newest_todos.jadpo migrate=initial
use planning/entities { Todo }

/// The ten newest todos.
query newest_todos() -> List<Todo> {
    from: Todo
    order: [Todo.created_at desc]
    limit: 10
}
```

| Line | What it does |
|---|---|
| `use planning/entities { Todo }` | Brings `Todo` in from the other file. `List` is built in, so it needs no `use` line. |
| `query newest_todos() -> List<Todo> {` | Names the query. It takes nothing, and gives a list of `Todo` records. |
| `from: Todo` | Reads records of the entity `Todo`. |
| `order: [Todo.created_at desc]` | Puts the newest first. `desc` means from the latest to the earliest. |
| `limit: 10` | Returns 10 at most. |

Each query lives in a file of its own in its domain's `queries/` folder
([Files and names](01-project-layout-and-modules.md#files-and-names)). You
call it by name, `newest_todos()`, as you call an action, the function that
changes records ([Functions and actions](03-logic.md#functions-and-actions)).

The next query gives an owner's todos a page at a time. Here `Todo` also has
an owner, a status and a due date. The `filter` parameter holds what the
request asked for. It is a `ListTodos`, an `Input` type with an optional
`status`, an optional `due_before`, a `page_size` that defaults to 25, and
an optional `after`:

```jadpo check project=named file=planning.jadpo hidden
type UserName = Text {
    max_length: 80
}

type ProjectName = Text {
    max_length: 80
}

type TodoTitle = Text {
    max_length: 200
}

type TodoStatus = Enum {
    open
    waiting
    done
}

entity User {
    id: Uuid
    name: UserName
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared
    }
    title: TodoTitle
    status: TodoStatus
    due_at: Instant?
    created_at: Instant {
        generated: Generated.on_create
    }
}

type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status]
}

type UserView = Output {
    pick: [User.id, User.name]
}
```

```jadpo check project=named file=list_todos.jadpo hidden
type ListTodos = Input {
    status: TodoStatus {
        optional: true
    }
    due_before: Instant {
        optional: true
    }
    page_size: PageSize {
        default: 25
    }
    after: PageCursor {
        optional: true
    }
}
```

```jadpo check project=named file=todos_for_owner.jadpo
// domains/planning/queries/todos_for_owner.jadpo
/// The owner's visible todos, newest first, one page at a time.
query todos_for_owner(owner_id: User.id, filter: ListTodos) -> Page<TodoView> {
    from: Todo
    where: Todo.owner_id == owner_id
    where_present: Todo.status == filter.status
    order: [Todo.created_at desc]
    page: {
        size: filter.page_size
        after: filter.after
    }
}
```

| Line | What it does |
|---|---|
| `query todos_for_owner(owner_id: User.id, filter: ListTodos) -> Page<TodoView> {` | Takes the owner's `id` and the request's filter, and gives one page of `TodoView`. |
| `where: Todo.owner_id == owner_id` | Keeps only this owner's todos. |
| `where_present: Todo.status == filter.status` | Keeps only one status, when the request gave one. When it left out `status`, every status comes back. |
| `size: filter.page_size` | How many todos come back at once. |
| `after: filter.after` | Where the page starts: the cursor the previous page returned, or nothing for the first page. |

[Filters](#filters) and [Order and pages](#order-and-pages) cover each
section in full.

### How many records come back

The result type says how many records come back. A query for exactly one
record also needs `missing:`, which names the failure it gives when no
record matches
([`missing:`](04-failures.md#a-read-that-finds-nothing-missing)):

| Result type | Returns | Needs |
|---|---|---|
| `TodoView` | exactly one record | a `where:` on a unique field, and `missing:` |
| `TodoView?` | zero or one | a `where:` on a unique field |
| `List<TodoView>` | up to the number `limit:` sets, or every record that matches with `limit: every` | `order:` and `limit:` |
| `Page<TodoView>` | one page and a cursor for the next | `order:` and `page:` |
| `FeatureCollection<Point, TodoPin>` | a map layer of up to the number `limit:` sets, each record a point on the map ([A query giving a map layer](#a-query-giving-a-map-layer)) | `geometry:`, `order:` and `limit:` |

Some apps are shared by several tenants, such as companies, whose records
are kept apart ([Tenancy](09-policy.md#tenancy)). There a `unique:` rule
holds within each tenant: two companies can each have a project called
Launch ([A unique rule holds within its tenant](09-policy.md#a-unique-rule-holds-within-its-tenant)).
So a unique field alone doesn't pick one record. The query's `where:` must
also compare the field that says which tenant the record belongs to. It can
leave that out when it compares a reference to another record of the same
tenant, which already picks the tenant.

### What a result holds

A result's element type is the entity, or a type built from its fields.
`type TodoView = Output { pick: [Todo.id, Todo.title] }` is a type for
output that picks two of `Todo`'s fields
([Building a type from other types](02-values-and-types.md#building-a-type-from-other-types)).
The compiler reads only the fields that type needs.

That type can't have a rule across its fields, such as "`ends_at` is
after `starts_at`" ([Rules across fields](02-values-and-types.md#rules-across-fields)).
One that does is the error
[`query.result_rule`](../errors/query.result_rule.md). Instead, read into a
type with the same fields and no rule. Then build the type with the rule
from it in code, inside an `attempt`.

The reason is that Jadpo checks a rule whenever a value is made, and a
broken rule is a failure your code handles with `attempt`
([Passing a failure on](04-failures.md#passing-a-failure-on-attempt)). A
read has no `attempt` around it, and the database can't check the rule as
it reads. So a stored record that broke the rule could only be a
[defect](04-failures.md#defects), a bug rather than a failure the caller
handles.

This holds even when each field's own limits would make the rule always
true. It also holds for every other type that holds a query's records: a
`Nearest<T>`'s item ([Nearest first](#nearest-first)), a map layer's
properties, an aggregate's rows and the related records a query brings with
it.

Every query leaves out two kinds of record unless it asks for them:

- **Records the entity's [lifecycle](05-data.md#lifecycle) hides,** such as
  todos in the bin. `include_hidden: true` reads them too
  ([Records a lifecycle hides](#records-a-lifecycle-hides)).
- **The record kept of a person who has been erased.** `include_erased:
  true` reads it too
  ([The person's own record](15-personal-data.md#the-persons-own-record)).

A query writes nothing and calls no actions
([Functions and actions](03-logic.md#functions-and-actions)). Call it by
its bare name in its own domain. From another domain, put the domain's
name first, `planning.todos_for_owner(...)`, which works when the query
is `public`.

### The statement it sends

`jadpo sql todos_for_owner` prints the SQL statement the query sends. It is
one `SELECT` with the query's conditions and an `ORDER BY`. Its `LIMIT` is
one more than the page's size, so Jadpo knows whether there is a next page.
It selects only the columns the result type needs, plus the
`order:` fields a page cursor needs and any field a
[policy](09-policy.md) condition checks outside the database.

The statement's text is fixed when the project is compiled. A
`where_present:` condition and the cursor are written
`($n IS NULL OR ...)`, so the same query always sends the same statement.

A query called inside an action reads in the action's transaction. Called
from a test, it runs in a short transaction of its own.

## Filters
<!-- topic: filters -->

Each `where:` line is one condition, and a record must meet all of them.
This query keeps an owner's todos that aren't overdue and aren't finished:

```jadpo check project=filters file=planning.jadpo hidden
type UserName = Text {
    max_length: 80
}

type ProjectName = Text {
    max_length: 80
}

type TodoTitle = Text {
    max_length: 200
}

type TodoStatus = Enum {
    open
    waiting
    done
}

entity User {
    id: Uuid
    name: UserName
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared
    }
    title: TodoTitle
    status: TodoStatus
    due_at: Instant?
    created_at: Instant {
        generated: Generated.on_create
    }
}

type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status]
}

type UserView = Output {
    pick: [User.id, User.name]
}
```

```jadpo check project=filters file=list_todos.jadpo hidden
type ListTodos = Input {
    status: TodoStatus {
        optional: true
    }
    due_before: Instant {
        optional: true
    }
    page_size: PageSize {
        default: 25
    }
    after: PageCursor {
        optional: true
    }
}
```

```jadpo check project=filters file=due_todos.jadpo
query due_todos(owner_id: User.id, filter: ListTodos) -> List<TodoView> {
    from: Todo
    where: Todo.owner_id == owner_id
    where: Todo.due_at == none or Todo.due_at > clock.now
    where: Todo.status in [TodoStatus.open, TodoStatus.waiting]
    where_present: Todo.due_at <= filter.due_before
    order: [Todo.created_at desc]
    limit: 50
}
```

| Line | What it does |
|---|---|
| `where: Todo.owner_id == owner_id` | The todo belongs to this owner. |
| `where: Todo.due_at == none or Todo.due_at > clock.now` | It has no due date, or the date is still to come. `== none` tests for an empty field. |
| `where: Todo.status in [TodoStatus.open, TodoStatus.waiting]` | Its status is one of the two in the list. |
| `where_present: Todo.due_at <= filter.due_before` | It is due by a given time. This applies only when the request gave `due_before`. |

A condition can use comparisons, `and`, `or`, `not`, `== none`, and `in`
with a list. You name a field with its entity, as `Todo.status`, so
`where: Todo.id == todo_id` can't be misread as comparing a value with
itself.

`where_present:` applies its condition only when the value on the right is
present. Use it for a request's optional filters.

### What a condition can compare

A condition must be one the database can use an index for: a field, named
first, compared with a value. So a condition can't compare two fields,
compare with a value worked out in the query, or apply a function to a
field, except for the operations below.

The values a condition compares with are parameters and their fields,
literals, enum values, lists of those, and `clock.now`. A
[constant](03-logic.md#constants) works wherever a literal does, since its
value is fixed when the project is compiled. `<` and the other orderings
take numbers, times, dates and durations, as they do in code, and the
standard types and amounts of money the next section orders.

A search by words is a condition of its own, `where: Todo matches
phrase`, on an entity with a `search:` section; with no `order:` it gives
the best matches first ([Search](16-built-in-services.md#search)).

A field may be passed to four kinds of operation:

- **`ai.distance`**, compared with a bound
  ([The nearest-neighbour query](21-ai.md#the-nearest-neighbour-query)).
- **`text.contains_ignoring_case`**, a search inside text for a value
  given when the query runs, which a trigram index finds and Jadpo's own
  code decides ([Searching inside text](#searching-inside-text)).
- **A `geo.` test**, `geo.within`, `geo.contains` or `geo.intersects`. It
  takes a geometry field first and a parameter after, on a `where:` line
  of its own or joined by `and`. A GiST index, PostgreSQL's index for
  shapes, finds the records, and Jadpo's own code decides each one, so the
  query gives the same answer as code
  ([Finding records by place](20-geospatial.md#finding-records-by-place)).
- **A standard operation with an exact SQL form**, which stands where the
  field would ([Operations in conditions](#operations-in-conditions),
  below).

A field that is `none` meets no comparison except `!=`. `not` keeps that
meaning, so conditions don't behave like SQL's `NULL`. A `where:` line can't
compare with a value that may be absent: use `where_present:` for that.

The compiler creates the indexes the conditions and order need
([Indexes](05-data.md#indexes)).

### Values kept in several columns or as JSON

Some values take more than one column. An amount of money is stored as an
amount and a currency ([Standard types in columns](05-data.md#standard-types-in-columns)),
and a list is kept whole as JSON
([Structured values](05-data.md#structured-values)). A condition compares
such a field as code does:

- **In named columns, part by part.** Two values are equal when every column
  is equal, so an amount of money in another currency is never equal. A
  part that is `none` equals only `none`. A type whose order goes part by
  part, and whose columns are all numbers, dates and times, is ordered the
  same way: a `YearMonth` by its year, then its month. A `ZonedTime`, a
  range or a `CalendarPeriod` has no order, and a `SemanticVersion`'s
  columns don't sort in version order, so `<` on one is
  `query.condition_unsupported`.
- **Money in one currency.** An amount of money is ordered by its minor
  units, such as pence. That needs the field's type to fix the currency, and
  the value to be of that type, since a query can't handle
  `currency_mismatch` for a record. Anything else is
  `query.condition_unsupported`. `money.minor` and `money.currency` of the
  field can stand where the field does, as other operations can (below).
- **As JSON, by the JSON.** A structured value or a standard collection is
  compared with `==`, `!=` and `in`, and never ordered. The value is a
  parameter, a field of one, or an enum value. Jadpo writes it as JSON
  exactly as a write stores it, one spelling for each value, so the database
  finds the same records code's `==` would. Two things can't be compared
  this way, and each is `query.condition_unsupported`: a list written out in
  the query, and a type holding a decimal without `scale:`, whose JSON keeps
  its places (`1.5` and `1.50` are `==` in code). `list.count` tests a
  list's length.
- **What has no exact `=`.** PostGIS compares geometries by their
  bounding boxes, so a type holding one (`Circle`) isn't compared. `in` a
  list given as a parameter sends each column as an array, which holds no
  `NULL`, so it takes a type whose parts are always there; a list written
  out takes any.

Such a field is compared with a parameter, a field of one, or `none`. The
parameter is sent as a write stores it
([SQL literals](19-standard-library.md#sql-literals)). `none` is every
column `NULL`, and meets no comparison but `!=`, as for any field. Text
isn't a `YearMonth` in a condition, as it isn't in code.

A bakery's orders have all three kinds of field:

```jadpo check project=held-conditions file=app.jadpo hidden
application {}
```

```jadpo check project=held-conditions file=domains/bakery/types/cake_price.jadpo hidden
/// What a cake costs, in pounds.
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}
```

```jadpo check project=held-conditions file=domains/bakery/types/tag.jadpo hidden
/// A word an order is filed under.
type Tag = Text {
    max_length: 20
}
```

```jadpo check project=held-conditions file=domains/bakery/entities/order.jadpo
use bakery/types { CakePrice, Tag }

/// A cake ordered for the month it is baked in.
entity Order {
    id: Uuid
    total: CakePrice  // `total_amount` and `total_currency`
    bake_month: YearMonth  // `bake_month_year` and `bake_month_month`
    tags: List<Tag>  // one `jsonb` column
}
```

The first query compares and sorts by money:

```jadpo check project=held-conditions file=domains/bakery/types/order_card.jadpo hidden
use bakery/entities { Order }

/// An order in a list.
type OrderCard = Output {
    pick: [Order.id, Order.total, Order.bake_month]
}
```

```jadpo check project=held-conditions file=domains/bakery/actions/place_order.jadpo hidden
use bakery/entities { Order }
use bakery/types { CakePrice, Tag }

/// Takes an order for the month a cake is baked in.
action place_order(total: CakePrice, bake_month: YearMonth, tags: List<Tag>) -> Order {
    return Order.create {
        set: {
            total: total
            bake_month: bake_month
            tags: tags
        }
    }
}
```

```jadpo check project=held-conditions file=domains/bakery/queries/dearer_than.jadpo
use bakery/entities { Order }
use bakery/types { CakePrice, OrderCard }

/// The orders costing more than `price`, dearest first.
query dearer_than(price: CakePrice) -> List<OrderCard> {
    from: Order
    where: Order.total > price
    order: [Order.total desc]
    limit: 50
}
```

`Order.total > price` works because `CakePrice` fixes one currency, and both
sides are a `CakePrice`. The next two compare a month and a list:

```jadpo check project=held-conditions file=domains/bakery/queries/baked_from.jadpo
use bakery/entities { Order }
use bakery/types { OrderCard }

/// The orders baked in `opening_month` and after, soonest first.
query baked_from(opening_month: YearMonth) -> List<OrderCard> {
    from: Order
    where: Order.bake_month >= opening_month
    order: [Order.bake_month asc]
    limit: 50
}
```

```jadpo check project=held-conditions file=domains/bakery/queries/tagged_exactly.jadpo migrate=initial
use bakery/entities { Order }
use bakery/types { OrderCard, Tag }

/// The orders filed under exactly `tags`, in that order.
query tagged_exactly(tags: List<Tag>) -> List<OrderCard> {
    from: Order
    where: Order.tags == tags
    order: [Order.bake_month asc]
    limit: 50
}
```

| Line | What it does |
|---|---|
| `where: Order.bake_month >= opening_month` | Compares the year, then the month. |
| `where: Order.tags == tags` | Keeps an order with the same tags in the same order. |
| `order: [Order.bake_month asc]` | Sorts by the year, then the month, soonest first. |

This test runs on PostgreSQL. A year's last month comes before the next
year's first, a list keeps its order, and £42.49 is not more than
£42.50:

```jadpo check project=held-conditions file=domains/bakery/actions/place_order.test.jadpo
use bakery/entities { Order }
use bakery/types { CakePrice, OrderCard, Tag }
use bakery/queries { baked_from, dearer_than, tagged_exactly }

test "a query compares money, months and lists as code does" {
    var birthday: Tag = "birthday"
    var chocolate: Tag = "chocolate"
    var first_cake: Order = place_order(
        CakePrice(money.from_minor(4250, Currency.gbp)),
        "2026-12",
        [birthday]
    )
    var second_cake: Order = place_order(
        CakePrice(money.from_minor(4249, Currency.gbp)),
        "2027-01",
        [birthday, chocolate]
    )
    var third_cake: Order = place_order(
        CakePrice(money.from_minor(9900, Currency.gbp)),
        "2027-03",
        [chocolate, birthday]
    )
    var dearer: List<OrderCard> = dearer_than(second_cake.total)
    assert list.map(dearer, card -> text.from(card.bake_month)) == ["2027-03", "2026-12"]
    var baked_later: List<OrderCard> = baked_from(second_cake.bake_month)
    assert list.map(baked_later, card -> text.from(card.bake_month)) == ["2027-01", "2027-03"]
    var both: List<OrderCard> = tagged_exactly([birthday, chocolate])
    assert list.map(both, card -> text.from(card.bake_month)) == ["2027-01"]
    var one: List<OrderCard> = tagged_exactly(first_cake.tags)
    assert list.map(one, card -> text.from(card.bake_month)) == ["2026-12"]
    assert third_cake.tags != second_cake.tags
}
```

These are the statements, and the indexes the compiler creates for them. A
value kept in several columns is indexed by the ones it is compared or
sorted by. One kept as JSON has no index ([Indexes](05-data.md#indexes)):

```sql
-- dearer_than
SELECT "id", "total_amount", "total_currency", "bake_month_year", "bake_month_month"
FROM "order"
WHERE "total_amount" > $1
ORDER BY "total_amount" DESC, "id" DESC
LIMIT 50

-- baked_from
SELECT "id", "total_amount", "total_currency", "bake_month_year", "bake_month_month"
FROM "order"
WHERE ("bake_month_year", "bake_month_month") >= ($1, $2)
ORDER BY "bake_month_year" ASC, "bake_month_month" ASC, "id" ASC
LIMIT 50

-- tagged_exactly
SELECT "id", "total_amount", "total_currency", "bake_month_year", "bake_month_month"
FROM "order"
WHERE "tags" = $1
ORDER BY "bake_month_year" ASC, "bake_month_month" ASC, "id" ASC
LIMIT 50

CREATE INDEX "order_bake_month_year_bake_month_month_id_idx" ON "order" ("bake_month_year", "bake_month_month", "id");
CREATE INDEX "order_total_amount_id_idx" ON "order" ("total_amount", "id");
```

### Operations in conditions

A condition can test a standard operation on a field, such as the length of
a title. This works when the operation has an exact SQL form
([SQL forms](19-standard-library.md#sql-forms)), one that gives exactly what
the operation gives in code. So the query keeps the same records
`list.filter` would keep with the same operation.

Here a library keeps books, and asks two questions of them:

```jadpo check project=operation-conditions file=app.jadpo hidden
application {}
```

```jadpo check project=operation-conditions file=domains/catalogue/types/book_title.jadpo hidden
/// A book's title, as printed on its cover.
type BookTitle = Text {
    max_length: 200
}
```

```jadpo check project=operation-conditions file=domains/catalogue/types/publication_year.jadpo hidden
/// A year a book can have been first published in.
type PublicationYear = Int {
    min: 1450
    max: 2100
}
```

```jadpo check project=operation-conditions file=domains/catalogue/types/publication_day.jadpo hidden
/// The day a book was first published.
type PublicationDay = CalendarDate {}
```

```jadpo check project=operation-conditions file=domains/catalogue/entities/book.jadpo
use catalogue/types { BookTitle, PublicationDay }

/// A book in the catalogue.
entity Book {
    id: Uuid
    title: BookTitle
    published_on: PublicationDay
}
```

```jadpo check project=operation-conditions file=domains/catalogue/types/book_card.jadpo hidden
use catalogue/entities { Book }

/// A book in a list.
type BookCard = Output {
    pick: [Book.id, Book.title]
}
```

```jadpo check project=operation-conditions file=domains/catalogue/actions/add_book.jadpo hidden
use catalogue/entities { Book }
use catalogue/types { BookTitle, PublicationDay }

/// Adds a book to the catalogue.
action add_book(title: BookTitle, published_on: PublicationDay) -> Book {
    return Book.create {
        set: {
            title: title
            published_on: published_on
        }
    }
}
```

```jadpo check project=operation-conditions file=domains/catalogue/queries/spine_titles.jadpo
use catalogue/entities { Book }
use catalogue/types { BookCard }

/// The books whose title fits on a spine label.
query spine_titles() -> List<BookCard> {
    from: Book
    where: text.length(Book.title) <= 24
    order: [Book.title asc]
    limit: 50
}
```

```jadpo check project=operation-conditions file=domains/catalogue/queries/published_in.jadpo migrate=initial
use catalogue/entities { Book }
use catalogue/types { BookCard, PublicationYear }

/// The books first published in a year.
query published_in(year_published: PublicationYear) -> List<BookCard> {
    from: Book
    where: temporal.year(Book.published_on) == year_published
    order: [Book.title asc]
    limit: 100
}
```

| Line | What it does |
|---|---|
| `where: text.length(Book.title) <= 24` | Keeps a title of 24 characters or fewer. |
| `where: temporal.year(Book.published_on) == year_published` | Keeps a book whose publication day falls in the year asked for. |

The field is the operation's first argument. Every other argument is written
out: a literal, a constant, or an enum value such as `Rounding.half_even`.

You compare the operation's result as you compare a field: with `==`, `!=`,
`in` and, for numbers, times, dates and durations, `<` and the other
orderings. An operation that gives a `Bool` is the condition on its own.

This test runs on PostgreSQL and shows the database agreeing with code. A
title is counted in code points, as `text.length` counts it, however many
bytes it takes, and a year ends where `temporal.year` says it does:

```jadpo check project=operation-conditions file=domains/catalogue/queries/spine_titles.test.jadpo
use catalogue/entities { Book }
use catalogue/types { BookCard, BookTitle }
use catalogue/actions { add_book }
use catalogue/queries { published_in }

test "a query keeps the books its operation keeps in code" {
    var dune: Book = add_book(BookTitle("Dune"), "1965-08-01")
    var cafe: Book = add_book(BookTitle("Café Society à la Plage!"), "1965-12-31")
    var left_hand: Book = add_book(BookTitle("The Left Hand of Darkness"), "1969-03-01")
    var spine: List<BookCard> = spine_titles()
    assert text.join(list.map(spine, card -> card.title), ", ") == text.join(
        [cafe.title, dune.title],
        ", "
    )
    assert text.length(cafe.title) == 24
    assert text.length(left_hand.title) == 25
    var sixty_five: List<BookCard> = published_in(1965)
    assert list.count(sixty_five) == 2
    assert list.count(published_in(1969)) == 1
}
```

The rules for an operation in a condition:

- **Every other argument is written out:** a literal, a constant, an enum
  value, a rounding mode, `decimal.round`'s `scale:` or
  `text.pad_start`'s `fill:`. The compiler checks each as it would in code
  (a zero divisor, a negative count, empty text to find). It then writes it
  into the statement, so the index and the statement hold the same
  expression and PostgreSQL can match them. A parameter as another argument
  is `query.condition_unsupported`, since its value would change what the
  index holds. The exception is `text.contains_ignoring_case`, whose index
  holds the field alone
  ([Searching inside text](#searching-inside-text)).
- **Only an exact form, and one an index can hold.** An operation without
  a SQL form is `query.condition_unsupported`: `text.lower`, for example,
  whose result PostgreSQL's collation would decide. So is an operation
  whose form an index can't hold. `map.count` and
  `temporal.period_between` read a subquery, and `hash.sha256` and
  `encoding.to_utf8` of text call `convert_to`, which PostgreSQL marks as
  stable rather than fixed, since it reads the database's encoding. A
  range's operations take a range written out, which a query can't write.
- **The field first, once.** The field is the operation's first argument,
  given as it is. An operation of another operation's result, or with the
  field anywhere else, is `query.condition_unsupported`.
- **Compared as a field is.** A literal the result is compared with is
  read as a value of the result's type. The `not` of an operation that
  gives a `Bool` is written `IS FALSE`, since PostgreSQL turns
  `NOT (a = b)` into `a <> b` before it looks for an index. `== none` is
  `type.incomparable`, since an operation always gives a value. One that
  may give `none`, as `text.index_of` does, is `query.condition_unsupported`,
  since `!=` and `not` would keep its `none` in code and not in SQL.
- **`none`.** A record whose field is `none` meets no condition on an
  operation of that field, `not` included (the SQL is
  `"field" IS NOT NULL AND ...`), since code can't call the operation on
  `none`. `ai.distance` keeps its plain statement, since pgvector's
  operators give `NULL` for `NULL`.
- **Anywhere a comparison stands:** under `not` and `or`, on a
  `where_present:` line, in an include's `where:` and in an aggregate
  query, since the database works the operation out exactly. `order:`
  still takes fields only. A `geo.` test, which an index finds and code
  decides, still stands on its own line or under `and`, in an include and
  an aggregate query too
  ([In an include or an aggregate](20-geospatial.md#in-an-include-or-an-aggregate)).
- **The index.** The compiler derives one B-tree index on each
  expression, however many queries and includes compare it, as it derives
  one for a field's test ([Indexes](05-data.md#indexes)). It is named
  `<table>_<column>_<operation>_idx`, with its digest added when another
  expression of the same operation and field needs a different name. Like
  every derived index, it is partial, holding only the records
  `visible:` keeps. The schema keeps it as an index's `expression`,
  beside the column it reads, and a migration creates it with
  `CREATE INDEX ... ((expression))`.

An amount of money is given to an operation as its two columns, so
`money.minor(Order.deposit) >= 1000` and `money.currency(Order.deposit) ==
Currency.eur` index its minor units and its currency's code; a list kept
as JSON is given as its `jsonb`, so `list.count(Order.tags) >= 2` indexes
its length.

The statements (`jadpo sql`) and the indexes derived for them:

```sql
-- spine_titles
SELECT "id", "title"
FROM "book"
WHERE char_length("title")::bigint <= $1
ORDER BY "title" COLLATE "C" ASC, "id" ASC
LIMIT 50

-- published_in
SELECT "id", "title"
FROM "book"
WHERE (CASE WHEN extract(year FROM "published_on") < 0 THEN extract(year FROM "published_on") + 1 ELSE extract(year FROM "published_on") END)::bigint = $1
ORDER BY "title" COLLATE "C" ASC, "id" ASC
LIMIT 100

CREATE INDEX "book_published_on_year_idx" ON "book" (((CASE WHEN extract(year FROM "published_on") < 0 THEN extract(year FROM "published_on") + 1 ELSE extract(year FROM "published_on") END)::bigint));
CREATE INDEX "book_title_length_idx" ON "book" ((char_length("title")::bigint));
```

## Searching inside text
<!-- topic: searching-inside-text -->

To find the records whose text contains what someone typed, ignoring case,
call `text.contains_ignoring_case` on the field. Here each user has notes of
their own, and a search box to find them by title:

```jadpo check project=text-search file=app.jadpo hidden
use notes/entities { User }

application {}

principal {
    user: {
        subject: User.email
    }
}
```

```jadpo check project=text-search file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=text-search file=domains/notes/entities/user.jadpo hidden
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

```jadpo check project=text-search file=domains/notes/types/note_title.jadpo hidden
type NoteTitle = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=text-search file=domains/notes/entities/note.jadpo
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
    }
}
```

```jadpo check project=text-search file=domains/notes/types/note_view.jadpo hidden
use notes/entities { Note }

/// A note in a list.
type NoteView = Output {
    pick: [Note.id, Note.title]
}
```

```jadpo check project=text-search file=domains/notes/types/find_notes.jadpo
use notes/types { NoteTitle }

/// What a list of notes is narrowed to: the text someone typed, if any.
type FindNotes = Input {
    q: NoteTitle {
        optional: true
    }
}
```

```jadpo check project=text-search file=domains/notes/queries/my_notes.jadpo migrate=initial
use notes/entities { Note }
use notes/types { FindNotes, NoteView }

/// The caller's notes, those whose title holds the text when one is given.
query my_notes(asked: FindNotes) -> List<NoteView> {
    from: Note
    where_present: text.contains_ignoring_case(Note.title, asked.q)
    order: [Note.title asc]
    limit: 50
}
```

| Line | What it does |
|---|---|
| `query my_notes(asked: FindNotes) -> List<NoteView> {` | Takes the search, whose text `q` is optional. |
| `where_present: text.contains_ignoring_case(Note.title, asked.q)` | Keeps a note whose title contains the text. It applies only when there is some, so an empty search lists every note. |

The text comes from the request and goes straight in. This is the one
operation whose second argument may be a value given when the query runs.

```jadpo check project=text-search file=domains/notes/routes/notes.jadpo hidden
use notes/types { FindNotes, NoteView }
use notes/queries { my_notes }

routes Notes {
    prefix: /notes

    GET / {
        input: FindNotes
        output: List<NoteView>
        run: my_notes(input)
    }
}
```

```jadpo check project=text-search file=domains/notes/actions/write_note.jadpo hidden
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

The search ignores case, reads `%` as a percent sign, and finds only the
caller's own notes, since the read's policy still applies:

```jadpo check project=text-search file=domains/notes/routes/notes.test.jadpo
use notes/entities { Note, User }
use notes/types { FindNotes, NoteView }
use notes/actions { write_note }

/// What the list shows of a note.
function card_of_note(note: Note) -> NoteView {
    return NoteView {
        id: note.id
        title: note.title
    }
}

test "a search ignores case, reads its text literally and finds only the caller's notes" {
    var ada: User = make.User {
        email: "ada@example.com"
    }
    var bob: User = make.User {
        email: "bob@example.com"
    }
    var milk: Note = write_note(Principal.user(ada), "Buy MILK")
    var oat: Note = write_note(Principal.user(ada), "oat milk")
    var half_price: Note = write_note(Principal.user(ada), "50% off")
    var stock: Note = write_note(Principal.user(ada), "5000 items")
    var eclairs: Note = write_note(Principal.user(ada), "ÉCLAIRS for Friday")
    var bobs: Note = write_note(Principal.user(bob), "Bob's milk")
    var with_milk: Response = request {
        method: HttpMethod.get
        path: "/notes"
        as: Principal.user(ada)
        input: FindNotes {
            q: "milk"
        }
    }
    assert with_milk.output == [card_of_note(milk), card_of_note(oat)]
    var with_percent: Response = request {
        method: HttpMethod.get
        path: "/notes"
        as: Principal.user(ada)
        input: FindNotes {
            q: "50%"
        }
    }
    assert with_percent.output == [card_of_note(half_price)]
    var with_eclair: Response = request {
        method: HttpMethod.get
        path: "/notes"
        as: Principal.user(ada)
        input: FindNotes {
            q: "éclair"
        }
    }
    assert with_eclair.output == [card_of_note(eclairs)]
    var all_of_adas: Response = request {
        method: HttpMethod.get
        path: "/notes"
        as: Principal.user(ada)
        input: FindNotes {}
    }
    assert all_of_adas.output == [
        card_of_note(half_price),
        card_of_note(stock),
        card_of_note(milk),
        card_of_note(oat),
        card_of_note(eclairs)
    ]  // by code point
    var for_bob: Response = request {
        method: HttpMethod.get
        path: "/notes"
        as: Principal.user(bob)
        input: FindNotes {
            q: "MILK"
        }
    }
    assert for_bob.output == [card_of_note(bobs)]
}
```

- **What it finds.** The same records `text.contains_ignoring_case` finds in
  code: those where the field holds the text somewhere. Case is ignored by
  Unicode's simple case folding
  ([Case and sorting in a locale](19-standard-library.md#case-and-sorting-in-a-locale)),
  so `milk` finds `Buy MILK` and `éclair` finds `ÉCLAIRS`. The text is
  literal: `%`, `_` and `\` are themselves, never a pattern, so `50%`
  doesn't find `5000`. Empty text is in every text.
- **The value.** A parameter, a field of one, or text written out. The
  index holds the field's text, never the search's, so a value given
  when the query runs changes nothing the index holds.
- **Where it stands.** On a `where:` line of its own or joined by `and`,
  in an include's `where:` and in an aggregate query, as a `geo.` test
  does. On a `where_present:` line it applies only when the text is
  there, as `asked.q` is above. Not under `not` or `or`, and not compared
  with `== true` (`query.condition_unsupported`): the index finds every
  record the search may keep, never those it doesn't.
- **How the database finds them.** A trigram index finds the records that
  may match, and Jadpo's own code then decides each one, as it does for a
  `geo.` test. The statement searches the field's text with its ASCII
  letters lowered, `lower("title" COLLATE "C") LIKE $2 ESCAPE E'\\'`. `$2`
  is the text made into a pattern: `%`, `_` and `\` are escaped, ASCII
  letters are lowered, and `_` matches every other code point, and `k` and
  `s`, which `K` (the Kelvin sign) and `ſ` fold to. So the pattern finds
  every record the code keeps, whatever the database's collation, and
  perhaps a few more, which the code leaves out.
- **The index.** The compiler derives one GIN index of trigrams,
  PostgreSQL's `pg_trgm`, on each field searched this way, however many
  queries search it: `<table>_<column>_trgm_idx`, partial with `visible:`
  as every derived index is. The migration first creates the `pg_trgm`
  extension, which ships with PostgreSQL and which the database's owner
  may create. Text of fewer than three characters holds no trigram, so a
  search that short reads every record the other conditions leave.
- **Other operations.** Every other operation's arguments are still
  written out ([Operations in conditions](#operations-in-conditions)), so
  `text.contains(Note.title, asked.q)` is `query.condition_unsupported`,
  its `next:` naming `text.contains_ignoring_case`. Words, stems and
  ranking are `matches` ([Search](16-built-in-services.md#search)).
- **Redis.** An entity kept in Redis isn't searched this way
  (`query.redis_unsupported`), since Redis keeps no index of trigrams.

The statement (`jadpo sql`) and the index derived for it:

```sql
-- my_notes
SELECT "id", "title"
FROM "note"
WHERE ($1 IS NULL OR lower("title" COLLATE "C") LIKE $2 ESCAPE E'\\')
  AND "note"."owner_id" = $3
ORDER BY "title" COLLATE "C" ASC, "id" ASC
LIMIT $4

CREATE EXTENSION IF NOT EXISTS "pg_trgm";
CREATE INDEX "note_title_trgm_idx" ON "note" USING gin ((lower("title" COLLATE "C")) gin_trgm_ops);
```

## Filtering by a related record
<!-- topic: filtering-by-a-related-record -->

A condition can ask whether a related record exists. Here a help desk puts
tags on enquiries. Each tag on an enquiry is a record of its own, an
`EnquiryTag`, which links the two. The query lists the enquiries with a
given tag:

```jadpo check project=related-filter file=app.jadpo hidden
use desk/entities { Deskhand }

application {}

principal {
    user: {
        subject: Deskhand.handle
    }
}
```

```jadpo check project=related-filter file=domains/desk/entities/deskhand.jadpo hidden
type Handle = Text {
    min_length: 1
    max_length: 40
}

/// Someone who answers enquiries.
entity Deskhand {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

```jadpo check project=related-filter file=domains/desk/entities/enquiry.jadpo hidden
type EnquiryTitle = Text {
    min_length: 1
    max_length: 200
}

/// Something a customer asked for.
entity Enquiry {
    id: Uuid
    title: EnquiryTitle

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=related-filter file=domains/desk/entities/tag.jadpo hidden
type TagName = Text {
    min_length: 1
    max_length: 40
}

/// A label enquiries are sorted by.
entity Tag {
    id: Uuid
    name: TagName

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=related-filter file=domains/desk/entities/enquiry_tag.jadpo
use desk/entities { Deskhand, Enquiry, Tag }

/// A tag a deskhand put on an enquiry, which only they see, until they take
/// it off.
entity EnquiryTag {
    id: Uuid
    enquiry_id: Enquiry.id {
        on_delete: OnDelete.cascade
    }
    tag_id: Tag.id {
        on_delete: OnDelete.cascade
    }
    deskhand_id: Deskhand.id {
        on_delete: OnDelete.cascade
    }
    removed_at: Instant?

    lifecycle: {
        visible: removed_at == none
    }

    policy: {
        read: [deskhand_id]
    }
}
```

```jadpo check project=related-filter file=domains/desk/types/enquiry_row.jadpo hidden
use desk/entities { Enquiry }

/// An enquiry as a list shows it.
type EnquiryRow = Output {
    pick: [Enquiry.id, Enquiry.title]
}
```

```jadpo check project=related-filter file=domains/desk/queries/enquiries_tagged.jadpo migrate=initial
use desk/entities { Enquiry, EnquiryTag, Tag }
use desk/types { EnquiryRow }

/// The enquiries the caller tagged `tag_id`, a page at a time, by title.
query enquiries_tagged(
    tag_id: Tag.id,
    after: PageCursor?,
    caller: Principal.user
) -> Page<EnquiryRow> {
    from: Enquiry
    where: exists(EnquiryTag.enquiry_id, EnquiryTag.tag_id == tag_id)
    order: [Enquiry.title asc]
    page: {
        size: 2
        after: after
    }
}
```

| Line | What it does |
|---|---|
| `from: Enquiry` | Reads enquiries. |
| `where: exists(EnquiryTag.enquiry_id, EnquiryTag.tag_id == tag_id)` | Keeps an enquiry when some `EnquiryTag` points at it through `enquiry_id` and has this `tag_id`. |
| `size: 2` | Two to a page, so the test below needs only a few records. |

The form is `exists(<Entity>.<reference>, <condition>)`. The reference links
the two entities, and the condition tests the related record's own fields.

```jadpo check project=related-filter file=domains/desk/queries/enquiries_tagged.test.jadpo
use desk/entities { Deskhand, Enquiry, EnquiryTag, Tag }
use desk/types { EnquiryRow }

/// `enquiry` tagged `tag` by `deskhand`.
fixture tag_enquiry(enquiry: Enquiry, tag: Tag, deskhand: Deskhand) -> EnquiryTag {
    return make.EnquiryTag {
        enquiry_id: enquiry.id
        tag_id: tag.id
        deskhand_id: deskhand.id
    }
}

test "a page of the enquiries a deskhand tagged, in title order" {
    var ann: Deskhand = make.Deskhand {
        handle: "ann"
    }
    var bob: Deskhand = make.Deskhand {
        handle: "bob"
    }
    var pressing: Tag = make.Tag {
        name: "pressing"
    }
    var someday: Tag = make.Tag {
        name: "someday"
    }
    var boiler: Enquiry = make.Enquiry {
        title: "Fix the boiler"
    }
    var chimney: Enquiry = make.Enquiry {
        title: "Sweep the chimney"
    }
    var hedge: Enquiry = make.Enquiry {
        title: "Trim the hedge"
    }
    var porch: Enquiry = make.Enquiry {
        title: "Paint the porch"
    }
    tag_enquiry(boiler, pressing, ann)
    tag_enquiry(chimney, pressing, ann)
    tag_enquiry(hedge, pressing, ann)
    tag_enquiry(porch, someday, ann)
    tag_enquiry(porch, pressing, bob)
    var first: Page<EnquiryRow> = enquiries_tagged(pressing.id, none, Principal.user(ann))
    assert list.map(first.items, t -> t.title) == ["Fix the boiler", "Sweep the chimney"]
    var second: Page<EnquiryRow> = enquiries_tagged(pressing.id, first.next, Principal.user(ann))
    assert list.map(second.items, t -> t.title) == ["Trim the hedge"]
    assert second.next == none
    var bobs: Page<EnquiryRow> = enquiries_tagged(pressing.id, none, Principal.user(bob))
    assert list.map(bobs.items, t -> t.title) == ["Paint the porch"]
}
```

- **The reference.** It can go either way. `EnquiryTag.enquiry_id` is another
  entity's reference to the one the query reads, so it asks for a record
  that points here. One of the query's own entity's references asks for the
  record it points at: todos in a project called `name` are
  `exists(Todo.project_id, Project.name == name)`. Only a reference links
  two records, so `exists(Enquiry.title, ...)` is
  `query.condition_unsupported`, naming the references there are.
- **The condition.** Any condition a query's `where:` takes, on the
  related entity's fields: comparisons, `in`, `== none`, `and`, `or` and
  `not`, and the [operations](#operations-in-conditions) with an exact SQL
  form. Leave it out when any related record will do:
  `exists(EnquiryTag.enquiry_id)` is an enquiry with a tag. A `geo.` test, a
  search inside text and `matches` stay in a query of their own, since
  Jadpo's code works them out again on the rows a query reads.
- **None of them.** `not exists(EnquiryTag.enquiry_id)` keeps the enquiries
  with no tag. `exists` stands anywhere a condition does, under `not`,
  `or` and `and` too, on a query's own `where:` lines and an aggregate
  query's, so a count of the enquiries with a tag is one statement. An
  include's `where:` and `exists`'s own condition don't take another.
- **Who sees the related records.** A related record the caller may not
  read, or that the related entity's `visible:` hides, isn't there for
  `exists`, as it isn't for any read, unless `include_hidden: true` comes
  last inside it, which counts the hidden ones too
  ([Records a lifecycle hides](#records-a-lifecycle-hides)). So above, Ann's page holds only the
  enquiries she tagged, and a tag she took off counts for nothing. A call
  with no caller, a test's or a seed's, runs without policy
  ([Calls with no caller](13-testing.md#calls-with-no-caller)), so it
  sees every link `visible:` lets through. The fields `exists` tests
  show their values, as any condition's do, so each must be one everyone
  the related entity's `read:` lets in may read
  ([What else shows a field](09-policy.md#what-else-shows-a-field)):
  otherwise `policy.output_field_unproved` names it.
- **What it can't link.** An entity with itself, another store's or a
  Redis entity, and another domain's, whose records come from its public
  queries (`query.condition_unsupported`).
- **Paging and order.** `exists` decides which records a query reads,
  before its order and its page, so a page holds as many as it can and
  its cursor walks every match once. Don't read the related records
  first and filter with `Enquiry.id in` a list of their references: that
  reads every link, and stops at `limit: every`'s 10,000
  ([Every record that matches](#every-record-that-matches)).

The statement (`jadpo sql`) is one `EXISTS` holding the link, the
condition, the related entity's `visible:` and its policy, and the index
derived for it starts with the reference, then the fields the condition
tests with `==` or `in`, as an include's children's does:

```sql
-- enquiries_tagged
SELECT "id", "title"
FROM "enquiry"
WHERE ($4 IS NULL OR ("title" COLLATE "C", "id") > ($4 COLLATE "C", $5))
  AND EXISTS (SELECT 1 FROM "enquiry_tag" WHERE "enquiry_tag"."enquiry_id" = "enquiry"."id" AND "tag_id" = $1 AND "removed_at" IS NULL AND "enquiry_tag"."deskhand_id" = $2)
  AND $3
ORDER BY "title" COLLATE "C" ASC, "id" ASC
LIMIT 3

CREATE INDEX "enquiry_tag_enquiry_id_tag_id_idx" ON "enquiry_tag" ("enquiry_id", "tag_id") WHERE "removed_at" IS NULL;
```

## Records a lifecycle hides
<!-- topic: records-a-lifecycle-hides -->

A query leaves out the records its entity's
[lifecycle](05-data.md#lifecycle) hides, such as enquiries in the bin. Add
`include_hidden: true` to read them too, beside the visible ones.

This `Enquiry` has a bin. Its `visible:` line hides a record once
`binned_at` is set:

```jadpo check project=binned-records file=app.jadpo hidden
use desk/entities { Deskhand }

application {}

principal {
    user: {
        subject: Deskhand.handle
    }
}
```

```jadpo check project=binned-records file=domains/desk/entities/deskhand.jadpo hidden
type Handle = Text {
    min_length: 1
    max_length: 40
}

/// Someone who answers enquiries.
entity Deskhand {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

```jadpo check project=binned-records file=domains/desk/entities/customer.jadpo hidden
type CustomerName = Text {
    min_length: 1
    max_length: 80
}

/// Someone the desk answers.
entity Customer {
    id: Uuid
    name: CustomerName

    policy: {
        create: [Access.authenticated]
        read: [Access.authenticated]
        delete: [Access.authenticated]
    }
}
```

```jadpo check project=binned-records file=domains/desk/entities/enquiry.jadpo
use desk/entities { Customer, Deskhand }

type EnquiryTitle = Text {
    min_length: 1
    max_length: 200
}

/// Something a customer asked for, kept in the bin for 30 days.
entity Enquiry {
    id: Uuid
    title: EnquiryTitle
    customer_id: Customer.id {
        on_delete: OnDelete.restricted
    }
    deskhand_id: Deskhand.id {
        on_delete: OnDelete.restricted
    }
    binned_at: Instant?

    lifecycle: {
        visible: binned_at == none
        transitions: {
            delete: {
                when: binned_at == none
                set: {
                    binned_at: clock.now
                }
            }
            restore: {
                reaches: hidden
                set: {
                    binned_at: none
                }
            }
        }
        purge: {
            after: 30d
            since: binned_at
        }
    }

    policy: {
        create: [Access.authenticated]
        read: [deskhand_id]
        update: [deskhand_id]
        delete: [deskhand_id]
    }
}
```

The first query lists the bin. The second gives a customer only when they
have no enquiries at all, which an action can ask before it deletes them:

```jadpo check project=binned-records file=domains/desk/types/enquiry_row.jadpo hidden
use desk/entities { Enquiry }

/// An enquiry as a list shows it.
type EnquiryRow = Output {
    pick: [Enquiry.id, Enquiry.title]
}
```

```jadpo check project=binned-records file=domains/desk/types/customer_row.jadpo hidden
use desk/entities { Customer }

/// A customer as a list shows them.
type CustomerRow = Output {
    pick: [Customer.id, Customer.name]
}
```

```jadpo check project=binned-records file=domains/desk/queries/binned_enquiries.jadpo
use desk/entities { Enquiry }
use desk/types { EnquiryRow }

/// The caller's enquiries in the bin, which `Enquiry.restore` brings back.
query binned_enquiries(caller: Principal.user) -> List<EnquiryRow> {
    from: Enquiry
    where: Enquiry.binned_at != none
    order: [Enquiry.title asc]
    limit: 50
    include_hidden: true
}
```

```jadpo check project=binned-records file=domains/desk/queries/without_enquiries.jadpo migrate=initial
use desk/entities { Customer, Enquiry }
use desk/types { CustomerRow }

/// The customer, while they have no enquiries at all, binned ones included.
query without_enquiries(customer_id: Customer.id) -> CustomerRow? {
    from: Customer
    where: Customer.id == customer_id
    where: not exists(Enquiry.customer_id, include_hidden: true)
}
```

| Line | What it does |
|---|---|
| `where: Enquiry.binned_at != none` | Keeps only the enquiries in the bin, since the next line lets in both kinds. |
| `include_hidden: true` | Reads the records the lifecycle hides, as well as the visible ones. |
| `where: not exists(Enquiry.customer_id, include_hidden: true)` | Keeps the customer only when no enquiry points at them, and counts the ones in the bin. |

- **Only what the lifecycle hides.** `include_hidden: true` leaves out
  the entity's `visible:` and nothing else. Its read policy still holds
  in full, so above, a deskhand's bin holds only their own enquiries, and a
  call with no caller runs without policy, as every read does
  ([Calls with no caller](13-testing.md#calls-with-no-caller)). A
  person's record that erasure kept stays out: only `include_erased:
  true` reaches that ([The person's own record](15-personal-data.md#the-persons-own-record)),
  and a query may say both.
- **Where it is said.** On a query, for the records `from:` reads, a
  list's, a page's, one record's or an aggregate's; and last inside
  `exists(...)`, for the related records:
  `exists(Enquiry.customer_id, include_hidden: true)`. An include's
  children still leave hidden records out, and a parent is read whether
  its lifecycle hides it or not
  ([Children and parents](#children-and-parents)). It takes only `true`
  (`type.setting_value`), and only for an entity whose lifecycle has a
  `visible:` ([`query.include_hidden_unused`](../errors/query.include_hidden_unused.md)).
- **Bringing one back.** A query reads hidden records; only a transition
  marked `reaches: hidden` changes one
  ([Restoring a hidden record](05-data.md#restoring-a-hidden-record)), so
  a bin view lists what `Enquiry.restore` can bring back.
- **A delete a binned record blocks.** A `restricted` reference holds
  whether the record holding it is hidden or not, so above, deleting a
  customer with only binned enquiries is refused with the conflict its
  `conflict:` maps, until purge removes them
  ([Conflicts](#conflicts)). The guard query says the same thing first,
  so an action can answer before it tries.
- **Shown where it is read.** `jadpo explain` lists, beside the entity's
  lifecycle, each query that reads its hidden records, and marks each
  route that runs one.
- **Its index.** The index a query saying `include_hidden: true` needs
  holds every record, not only those `visible:` lets through
  ([How the derived indexes are chosen](05-data.md#how-the-derived-indexes-are-chosen)).

A guess at another spelling, `include_deleted:` or `include_binned:`, is
`query.unknown_section`, whose `next:` names `include_hidden:`.

## Order and pages
<!-- topic: order-and-pages -->

`order:` lists fields, each with `asc`, smallest or earliest first, or
`desc`, the other way round: `order: [Todo.created_at desc]`. When two
records could tie, the compiler adds `id` as the last field, so records with
equal values never swap places between pages.

Every list has a bound: `limit:` is a number, a value whose type has a
`max:`, or `every`, for every record that matches, up to 10,000
([Every record that matches](#every-record-that-matches)).

### Pages

A query that returns a `Page<T>` gives one page of records in `items`, and a
cursor in `next`. The client sends that cursor back as `after:` to get the
next page. On the last page, `next` is `none`. A request's input for a page
looks like this:

```jadpo check project=page-input file=types.jadpo hidden
type TodoStatus = Enum {
    open
    done
}
```

```jadpo check project=page-input
type ListTodos = Input {
    status: TodoStatus {
        optional: true
    }
    due_before: Instant {
        optional: true
    }
    page_size: PageSize {
        default: 25
    }
    after: PageCursor {
        optional: true
    }
}
```

| Line | What it does |
|---|---|
| `status: TodoStatus {` | A filter the client may leave out, as `optional: true` says. |
| `page_size: PageSize {` | How many records a page holds: 25 unless the client says. |
| `after: PageCursor {` | The cursor from the page before. The client leaves it out for the first page. |

`Page<T>`, `PageCursor` and `PageSize` (an `Int` from 1 to 100) are built
in. A page size must have an upper limit, so an app that needs a different
maximum declares its own `Int` type with a `max:`.

Each page starts after the last record of the page before, by its `order:`
values. This is called keyset pagination. There is no offset, because a
large offset is slow, and it skips or repeats records when rows are added.

A cursor records which query made it, so a cursor from another query is
refused as invalid input: the runtime's 422 `invalid_input`. A page may be
ordered by an optional field: records without a value come after every
record with one, and the cursor holds `none` for them, so paging walks
through them too, each once. `order: [Todo.due_at asc]` gives the soonest
due first and undated todos last, then by `id`.

### A field from a related record on a page's items

To show something from a related record, such as a todo's project, add the
record to the page's item type and fill it with `include:`. It is always a
nested field, `project: ProjectLabel?`, never a flat one such as
`project_name:`. This page of todos shows each one's project:

```jadpo check project=page-items file=planning.jadpo hidden
type ProjectName = Text {
    max_length: 80
}

type TodoTitle = Text {
    max_length: 200
}

entity User {
    id: Uuid
}

entity Project {
    id: Uuid
    name: ProjectName
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared
    }
    title: TodoTitle
    created_at: Instant {
        generated: Generated.on_create
    }
}
```

```jadpo check project=page-items file=project_label.jadpo
// domains/planning/types/project_label.jadpo
type ProjectLabel = Output {
    pick: [Project.id, Project.name]
}
```

```jadpo check project=page-items file=todo_row.jadpo
// domains/planning/types/todo_row.jadpo
type TodoRow = Output {
    pick: [Todo.id, Todo.title]
    project: ProjectLabel?  // the included project, none when it has none
}
```

```jadpo check project=page-items file=todo_page.jadpo
// domains/planning/queries/todo_page.jadpo
query todo_page(owner_id: User.id, after: PageCursor?) -> Page<TodoRow> {
    from: Todo
    where: Todo.owner_id == owner_id
    order: [Todo.created_at desc]
    page: {
        size: 25
        after: after
    }
    include: {
        project: Todo.project_id
    }
}
```

`project: ProjectLabel?` in the result type is filled by
`project: Todo.project_id` under `include:`, which follows the todo's
reference to its project.

An optional reference gives an optional record. The include costs one more database query for the whole page, not one per
item ([Children and parents](#children-and-parents)). Every query that
returns the item type needs the same include, and an action that builds
the type gives the field too, so when only the page should show the
project, give the page its own item type. Who may read the included
record is checked as for any output: a role its `read:` doesn't let in
gets a type without it ([Fields shown by role](09-policy.md#fields-shown-by-role)).

### What can be sorted

| Field | How it sorts |
|---|---|
| Numbers, quantities, percentages, times, dates and durations | By value |
| Text | By code point, as Jadpo compares it, whatever the database's collation |
| An enum whose variants carry nothing | In its declared order: `open` before `done` for `Status { open done }` |
| A standard type kept in named columns, such as a `YearMonth` or a `LocalTime` | By its columns in turn, where the type is ordered that way ([Values kept in several columns or as JSON](#values-kept-in-several-columns-or-as-json)) |
| An amount of money | By its minor units, where its type fixes its currency |
| An identity: `id`, a `Uuid` field, a reference such as `Todo.owner_id`, a type built on `Uuid` | By its bytes, as the database does |
| Any other, such as a `Bool`, an enum with data or a structured field | It can't be sorted by: `query.order_field` |

An optional field's `none` sorts after every value, in `asc` and in `desc`
alike, so "sorted by due date" always ends with the undated ones. A page's
cursor holds one value for each column it sorts by, so a page can't be
ordered by an optional value kept in several columns.

Sorting by an identity is a way to group records. `<`, `<=`, `>` and `>=` on
an identity are refused in `where:`, since an identity has an order, not a
size
([`query.condition_unsupported`](../errors/query.condition_unsupported.md)).
This query lists scans grouped by device, and this one pages through them,
the highest device first:

```jadpo check project=order-by-uuid file=app.jadpo hidden
application {}
```

```jadpo check project=order-by-uuid file=domains/tracking/types/device_id.jadpo hidden
/// Which device made a scan.
type DeviceId = Uuid {}
```

```jadpo check project=order-by-uuid file=domains/tracking/entities/scan.jadpo hidden
use tracking/types { DeviceId }

/// One reading from a device.
entity Scan {
    id: Uuid
    scanner_ref: DeviceId
}
```

```jadpo check project=order-by-uuid file=domains/tracking/queries/scans_by_device.jadpo
use tracking/entities { Scan }

/// Every scan, grouped by the device that made it.
query scans_by_device() -> List<Scan> {
    from: Scan
    order: [Scan.scanner_ref asc]
    limit: 100
}
```

```jadpo check project=order-by-uuid file=domains/tracking/queries/scan_page.jadpo
use tracking/entities { Scan }

/// The scans a page at a time, the highest device first.
query scan_page(after: PageCursor?) -> Page<Scan> {
    from: Scan
    order: [Scan.scanner_ref desc]
    page: {
        size: 1
        after: after
    }
}
```

```jadpo check project=order-by-uuid file=domains/tracking/actions/add_scan.jadpo hidden migrate=initial
use tracking/entities { Scan }
use tracking/types { DeviceId }

/// Records a scan from `scanner_ref`.
action add_scan(scanner_ref: DeviceId) -> Scan {
    return Scan.create {
        set: {
            scanner_ref: scanner_ref
        }
    }
}
```

```jadpo check project=order-by-uuid file=domains/tracking/actions/add_scan.test.jadpo
use tracking/entities { Scan }
use tracking/types { DeviceId }
use tracking/queries { scan_page, scans_by_device }

test "scans sort by device, in a list and on a page" {
    var late: Scan = add_scan(DeviceId("0190a000-0000-7000-8000-000000000002"))
    var first_scan: Scan = add_scan(DeviceId("0190a000-0000-7000-8000-000000000001"))
    assert list.map(scans_by_device(), scan -> scan.id) == [first_scan.id, late.id]
    var first: Page<Scan> = scan_page(none)
    assert list.map(first.items, scan -> scan.id) == [late.id]
    match first.next {
        none -> {
            assert false
        }
        some(cursor) -> {
            var second: Page<Scan> = scan_page(cursor)
            assert list.map(second.items, scan -> scan.id) == [first_scan.id]
            assert second.next == none
        }
    }
}
```

### Nearest first

A vector field is ordered by nearness instead: `order: [F nearest v]`.
That is the only order of a query returning `List<Nearest<T>>`, and it
goes with `ai.distance(F, v)` compared with a bound in `where:`
([The nearest-neighbour query](21-ai.md#the-nearest-neighbour-query)).

A point field is ordered by distance, nearest first, with
`order: [geo.distance(F, p) asc]`. That must be the list's only order, and
it goes with `where: geo.within(F, p, distance: d)` on the same field and
point, which bounds what is sorted. Records are sorted by the distance
`geo.distance` gives, then by `id` ([Finding records by place](20-geospatial.md#finding-records-by-place)).

## Every record that matches
<!-- topic: every-record-that-matches -->

`limit: every` reads every record that matches, up to 10,000. Use it when a
request means all of them: "export all my todos", "clear all my completed
todos". If more than 10,000 match, the query gives back none of them and the
action stops, so you never get a list that was cut short without knowing.

```jadpo check project=every-record file=app.jadpo hidden
application {}
```

```jadpo check project=every-record file=domains/planning/entities/user.jadpo hidden
type UserName = Text {
    max_length: 80
}

entity User {
    id: Uuid
    name: UserName
}
```

```jadpo check project=every-record file=domains/planning/types/todo_status.jadpo hidden
/// Whether a todo is still to do.
type TodoStatus = Enum {
    open
    done
}
```

```jadpo check project=every-record file=domains/planning/entities/todo.jadpo hidden
use planning/entities { User }
use planning/types { TodoStatus }

type TodoTitle = Text {
    max_length: 200
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    title: TodoTitle
    status: TodoStatus
    created_at: Instant {
        generated: Generated.on_create
    }
}
```

`domains/planning/queries/done_todos.jadpo`:

```jadpo check project=every-record file=domains/planning/queries/done_todos.jadpo
use planning/entities { Todo, User }
use planning/types { TodoStatus }

/// Every one of the owner's todos that is done, oldest first.
query done_todos(owner_id: User.id) -> List<Todo> {
    from: Todo
    where: Todo.owner_id == owner_id
    where: Todo.status == TodoStatus.done
    order: [Todo.created_at asc]
    limit: every
}
```

To change every record that matches, run that query in an action and write
in a loop. `clear_done` deletes all of the owner's done todos and says how
many it deleted:

`domains/planning/actions/clear_done.jadpo`:

```jadpo check project=every-record file=domains/planning/actions/clear_done.jadpo migrate=initial
use planning/entities { Todo, User }
use planning/queries { done_todos }

/// How many todos a clear deleted.
type ClearedCount = Int {}

/// Deletes every one of the owner's done todos, and gives how many.
action clear_done(owner_id: User.id) -> ClearedCount {
    var done: List<Todo> = done_todos(owner_id)
    for todo in done {
        Todo.delete(todo)
    }
    return ClearedCount(list.count(done))
}
```

| Line | What it does |
|---|---|
| `var done: List<Todo> = done_todos(owner_id)` | Runs the query above, and keeps the owner's done todos in `done`. |
| `for todo in done {` | Repeats the next line for each one. |
| `Todo.delete(todo)` | Deletes it. |
| `return ClearedCount(list.count(done))` | Gives back how many there were. |

The query runs before anything is written, and the action is all-or-nothing.
So when too many match, nothing is deleted.

```jadpo check project=every-record file=domains/planning/actions/add_user.jadpo hidden
use planning/entities { User }

/// Adds a user called `name`.
action add_user(name: User.name) -> User {
    return User.create {
        set: {
            name: name
        }
    }
}
```

```jadpo check project=every-record file=domains/planning/actions/add_todo.jadpo hidden
use planning/entities { Todo, User }
use planning/types { TodoStatus }

/// Adds a todo for `owner`.
action add_todo(owner: User, title: Todo.title, status: TodoStatus) -> Todo {
    return Todo.create {
        set: {
            owner_id: owner.id
            title: title
            status: status
        }
    }
}
```

```jadpo check project=every-record file=domains/planning/actions/clear_done.test.jadpo
use planning/entities { Todo, User }
use planning/types { TodoStatus }
use planning/actions { add_todo, add_user }
use planning/queries { done_todos }

test "clearing deletes every done todo of the owner's, and nobody else's" {
    var ada: User = add_user("Ada")
    var bob: User = add_user("Bob")
    var milk: Todo = add_todo(ada, "Buy milk", TodoStatus.done)
    var bread: Todo = add_todo(ada, "Buy bread", TodoStatus.done)
    var bins: Todo = add_todo(ada, "Put the bins out", TodoStatus.open)
    var bobs: Todo = add_todo(bob, "Walk the dog", TodoStatus.done)
    assert list.map(done_todos(ada.id), todo -> todo.id) == [milk.id, bread.id]
    assert clear_done(ada.id) == 2
    assert done_todos(ada.id) == []
    assert list.map(done_todos(bob.id), todo -> todo.id) == [bobs.id]
    assert bins.status == TodoStatus.open
}
```

The statement asks for one more than 10,000, so the runtime knows when
more match:

```sql
-- done_todos
SELECT "id", "owner_id", "title", "status", "created_at"
FROM "todo"
WHERE "owner_id" = $1
  AND "status" = $2
ORDER BY "created_at" ASC, "id" ASC
LIMIT 10001
```

When more than 10,000 match, the action ends as a
[defect](04-failures.md#defects) does: the client gets 500
`internal_fault`, nothing the action wrote is kept, and the log names the
query's call with the classification `too_many_records`. It isn't a failure
in `fails`, so a call of the query takes no `attempt`.

The maximum isn't a setting. It is the same in every app and every
deployment, so an action behaves the same in tests as in production. Where
there may be more records than that, read the records a page at a time
([Pages](#pages)), or walk them in a [batch](12-jobs-and-events.md#batches),
which a large export is.

`limit: every` goes on a query that returns a `List<T>`, a map layer or a
list of groups. A page's `size:`, an include's `limit:` and a list ordered
by `nearest` each take a number
([`query.every_unsupported`](../errors/query.every_unsupported.md)).

## Counts, sums and groups
<!-- topic: counts-sums-and-groups -->

A query can count and add up the records it finds instead of returning
them. `aggregate:` names each total the database works out, and `group:`
splits the records into groups, giving one row per group.

Here a service keeps a record of each call made to its API. Three queries
report on them: by month, by how they were answered, and all together. First
the entity, and a type for the rows of each report:

```jadpo check project=aggregates file=app.jadpo hidden
application {}
```

```jadpo check project=aggregates file=domains/metering/types/call_day.jadpo hidden
/// The day a call was made, in the account's own zone.
type CallDay = CalendarDate {}
```

```jadpo check project=aggregates file=domains/metering/types/spent_tokens.jadpo hidden
/// The tokens a call spent.
type SpentTokens = Int {
    min: 0
}
```

```jadpo check project=aggregates file=domains/metering/types/call_charge.jadpo hidden
/// What a call was charged, in pounds.
type CallCharge = Money {
    currency: Currency.gbp
}
```

```jadpo check project=aggregates file=domains/metering/types/call_wait.jadpo hidden
/// How long a caller waited for an answer.
type CallWait = Duration {}
```

```jadpo check project=aggregates file=domains/metering/types/reply_kind.jadpo hidden
/// How a call was replied.
type ReplyKind = Enum {
    replied
    throttled
    refused
}
```

```jadpo check project=aggregates file=domains/metering/entities/api_call.jadpo migrate=initial
use metering/types { CallCharge, CallDay, CallWait, ReplyKind, SpentTokens }

/// One call an account made to the API.
entity ApiCall {
    id: Uuid
    made_on: CallDay
    tokens_spent: SpentTokens
    charge: CallCharge
    reply: ReplyKind
    wait: CallWait?
}
```

```jadpo check project=aggregates file=domains/metering/types/month_of_calls.jadpo
use metering/entities { ApiCall }

/// A month of calls on an invoice.
type MonthOfCalls = Output {
    call_year: Int
    call_month: Int
    calls_made: Int
    tokens_billed: Int
    amount_billed: Money
    largest_call: ApiCall.tokens_spent
    mean_tokens: Decimal
}
```

```jadpo check project=aggregates file=domains/metering/types/reply_tally.jadpo
use metering/types { ReplyKind }

/// How many calls were replied one way.
type ReplyTally = Output {
    reply: ReplyKind
    calls_made: Int
}
```

```jadpo check project=aggregates file=domains/metering/types/call_summary.jadpo
use metering/entities { ApiCall }

/// An account's calls since a day, all together.
type CallSummary = Output {
    calls_made: Int
    amount_billed: Money
    slowest_wait: ApiCall.wait
    mean_tokens: Decimal?
}
```

Then the three queries:

```jadpo check project=aggregates file=domains/metering/queries/monthly_calls.jadpo
use metering/entities { ApiCall }
use metering/types { CallDay, MonthOfCalls }

/// Calls made since `from_day`, by month, the latest month first.
query monthly_calls(from_day: CallDay) -> List<MonthOfCalls> {
    from: ApiCall
    where: ApiCall.made_on >= from_day
    group: {
        call_year: temporal.year(ApiCall.made_on)
        call_month: temporal.month(ApiCall.made_on)
    }
    aggregate: {
        calls_made: count()
        tokens_billed: sum(ApiCall.tokens_spent)
        amount_billed: sum(ApiCall.charge)
        largest_call: max(ApiCall.tokens_spent)
        mean_tokens: average(ApiCall.tokens_spent, scale: 2, rounding: Rounding.half_even)
    }
    order: [call_year desc, call_month desc]
    limit: 24
}
```

```jadpo check project=aggregates file=domains/metering/queries/reply_tallies.jadpo
use metering/entities { ApiCall }
use metering/types { CallDay, ReplyTally }

/// How many calls since `from_day` were answered each way, the most first.
query reply_tallies(from_day: CallDay) -> List<ReplyTally> {
    from: ApiCall
    where: ApiCall.made_on >= from_day
    group: {
        reply: ApiCall.reply
    }
    aggregate: {
        calls_made: count()
    }
    order: [calls_made desc]
    limit: 3
}
```

```jadpo check project=aggregates file=domains/metering/queries/totals_since.jadpo
use metering/entities { ApiCall }
use metering/types { CallDay, CallSummary }

/// Every call since `from_day`, all together.
query totals_since(from_day: CallDay) -> CallSummary {
    from: ApiCall
    where: ApiCall.made_on >= from_day
    aggregate: {
        calls_made: count()
        amount_billed: sum(ApiCall.charge)
        slowest_wait: max(ApiCall.wait)
        mean_tokens: average(ApiCall.tokens_spent, scale: 2, rounding: Rounding.half_even)
    }
}
```

```jadpo check project=aggregates file=domains/metering/actions/record_call.jadpo hidden
use metering/entities { ApiCall }
use metering/types { CallCharge, CallDay, CallWait, ReplyKind, SpentTokens }

/// Records a call the API replied.
action record_call(
    made_on: CallDay,
    tokens_spent: SpentTokens,
    charge: CallCharge,
    reply: ReplyKind,
    wait: CallWait?
) -> ApiCall {
    return ApiCall.create {
        set: {
            made_on: made_on
            tokens_spent: tokens_spent
            charge: charge
            reply: reply
            wait: wait
        }
    }
}
```

```jadpo check project=aggregates file=domains/metering/actions/record_call.test.jadpo
use metering/entities { ApiCall }
use metering/types { CallCharge, CallSummary, MonthOfCalls, ReplyKind, ReplyTally }
use metering/queries { monthly_calls, reply_tallies, totals_since }

test "calls add up by month, and each reply is counted" {
    var one_penny: CallCharge = CallCharge(money.from_minor(1, Currency.gbp))
    var calls_recorded: List<ApiCall> = [
        record_call("2026-08-31", 120, one_penny, ReplyKind.replied, 2s),
        record_call("2026-09-01", 100, one_penny, ReplyKind.replied, none),
        record_call("2026-09-30", 41, one_penny, ReplyKind.throttled, 5s),
        record_call("2026-09-30", 0, one_penny, ReplyKind.replied, none)
    ]
    assert list.count(calls_recorded) == 4
    var by_month: List<MonthOfCalls> = monthly_calls("2026-08-01")
    assert list.map(by_month, month -> month.call_month) == [9, 8]
    assert list.map(by_month, month -> month.calls_made) == [3, 1]
    assert list.map(by_month, month -> month.tokens_billed) == [141, 120]
    assert list.map(by_month, month -> money.minor(month.amount_billed)) == [3, 1]
    assert list.map(by_month, month -> month.largest_call) == [100, 120]
    assert list.map(by_month, month -> month.mean_tokens) == [47.00, 120.00]
    var tallies: List<ReplyTally> = reply_tallies("2026-08-01")
    assert list.map(tallies, tally -> tally.reply == ReplyKind.replied) == [true, false]
    assert list.map(tallies, tally -> tally.calls_made) == [3, 1]
    var since_september: CallSummary = totals_since("2026-09-01")
    assert since_september.calls_made == 3
    assert since_september.slowest_wait == 5s
    assert since_september.mean_tokens == 47.00
}

test "a summary of no calls counts nothing" {
    var nothing: CallSummary = totals_since("2026-01-01")
    assert nothing.calls_made == 0
    assert nothing.amount_billed == money.from_minor(0, Currency.gbp)
    assert nothing.slowest_wait == none
    assert nothing.mean_tokens == none
}
```

| Line | What it does |
|---|---|
| `where: ApiCall.made_on >= from_day` | Counts only the calls made on or after this day. |
| `call_year: temporal.year(ApiCall.made_on)` | Groups the calls by the year they were made. With the line below it, that is one group for each month. |
| `calls_made: count()` | How many calls are in the group. |
| `tokens_billed: sum(ApiCall.tokens_spent)` | All their tokens added up. |
| `largest_call: max(ApiCall.tokens_spent)` | The most tokens any one of them used. |
| `mean_tokens: average(ApiCall.tokens_spent, scale: 2, rounding: Rounding.half_even)` | The average, to 2 decimal places. An exact half rounds to the even digit. |
| `order: [call_year desc, call_month desc]` | Puts the latest month first. A grouped query sorts by its groups and totals, not by the entity's fields. |
| `reply: ApiCall.reply` | In `reply_tallies`, groups the calls by how they were answered. |

`monthly_calls` gives one row for each month that has calls.
`reply_tallies` gives one for each reply that some call got, so `refused`
appears only once a call is refused. `totals_since` has no `group:`, so it
gives one result for all the calls.

Each entry in `group:` and `aggregate:` is named after the result field it
fills. Each row is a value of an `Output` (or `Object`)
type. Every field of that type is a group or an aggregate of the same
name, and every group and aggregate is a field of it. Nothing else of the
entity is read, since the records in a group have no one value of any
other field. `count`, `sum`, `min`, `max` and `average` are words of
`aggregate:` only, so they take no namespace and mean nothing elsewhere.

`jadpo sql monthly_calls` prints the one statement it sends, on two
levels. A grouped subquery works out the groups and totals: its `SELECT`
of each group and aggregate, the conditions, and `GROUP BY` the groups.
The outer statement selects, orders and limits them, so an average names
its sum and its count once. A `Money` sum's currency is the one its type
fixes, sent as a parameter.

A time bucket and an average are written with their standard operations'
[SQL forms](19-standard-library.md#sql-forms), and the rest are
PostgreSQL's `count`, `sum`, `min` and `max`. So an aggregate query is
one statement, however many records it counts. With a `geo.` condition
it is two: the records first, for Jadpo's own code to decide, then the
totals of those it kept
([In an include or an aggregate](20-geospatial.md#in-an-include-or-an-aggregate)).

### The aggregates

- **`count()`** is how many records there are, an `Int`.
- **`sum(F)`** adds up a field built on `Int`, `Decimal` or `Duration`, a
  quantity, or `Money` whose type fixes `currency:`. Two currencies can't
  be added, and a sum of nothing needs a currency for its zero. A
  percentage isn't summed. A sum gives what `+` gives: the field's
  representation (`Int`, `Decimal`, `Duration`, the quantity or `Money`),
  so a money or quantity sum keeps its kind.
- **`min(F)` and `max(F)`** give the smallest and largest value of a field,
  as the field's own type. The field is one a query can sort by (numbers,
  times, dates, durations, quantities, percentages, and text by code
  point), other than an identity, since PostgreSQL has no `min` of a
  `uuid`.
- **`average(F, scale:, rounding:)`** of a field built on `Int`, or on
  `Decimal` with at most `scale:` places, is a `Decimal` with exactly
  `scale:` places: the exact mean, rounded once as `rounding:` says. Both
  are written out, a whole number from 0 to 38 and a `Rounding`, as
  `decimal.round`'s are, since an average rarely comes out exact and the
  rounding is part of what the report says. An average of durations,
  quantities or money isn't offered until an application needs one.

Each aggregate gives exactly what code working from the records gives:

- `count()` is `list.count`.
- `sum` is `list.sum`, `+` for durations and quantities, or `money.sum`
  with the type's currency.
- `min` and `max` are the values `list.min_by` and `list.max_by` find.
- `average` is `decimal.divide` of the sum by the count, at `scale:`
  places, with `rounding:`. It goes through `decimal.divide`'s SQL form,
  which works the quotient out exactly as the runtime does, where
  PostgreSQL's own `avg` and `/` round to places they choose.

Whole numbers, durations and money's minor units are summed exactly. A sum
past 64 bits stops the read, and so does a decimal past 38 digits. Both are
defects, as they are in code.

`sum`, `min`, `max` and `average` skip a field's `none` values, as a list
of the values that are there would be summed. `count()` counts records,
whatever their fields hold; to count a field's values, add a condition
(`where: ApiCall.wait != none`). A group whose values are all `none` sums
to zero, and its `min`, `max` and `average` are `none`.

### A count on the wire

How a total is written in a response's JSON follows from its type
([Numbers in JSON](02-values-and-types.md#numbers-in-json)):

- **A number:** a count, a sum of whole numbers, and a group by
  `temporal.year` or `temporal.month`. Each is an `Int`.
- **A string:** a `Decimal` sum and an average, as every `Decimal` is.
- **As its field is sent:** a `min` or a `max`.

This route sends a count of open todos:

```jadpo check project=open-count file=app.jadpo hidden
application {}
```

```jadpo check project=open-count file=domains/planning/types/todo_title.jadpo hidden
/// What a todo says.
type TodoTitle = Text {
    max_length: 200
}
```

```jadpo check project=open-count file=domains/planning/entities/todo.jadpo hidden
use planning/types { TodoTitle }

/// Something to do.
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

```jadpo check project=open-count file=domains/planning/actions/add_todo.jadpo hidden
use planning/entities { Todo }
use planning/types { TodoTitle }

/// A new todo's title.
type NewTodo = Input {
    title: TodoTitle
}

/// Adds a todo, not done yet.
action add_todo(input: NewTodo) -> Todo {
    return Todo.create {
        set: {
            title: input.title
            done: false
        }
    }
}
```

```jadpo check project=open-count file=domains/planning/types/open_todos.jadpo
/// How many todos are still to do.
type OpenTodos = Output {
    open: Int
}
```

```jadpo check project=open-count file=domains/planning/queries/count_open.jadpo migrate=initial
use planning/entities { Todo }
use planning/types { OpenTodos }

/// Counts the todos not done yet.
query count_open() -> OpenTodos {
    from: Todo
    where: Todo.done == false
    aggregate: {
        open: count()
    }
}
```

```jadpo check project=open-count file=domains/planning/routes/todos.jadpo
use planning/types { OpenTodos }
use planning/queries { count_open }

/// The todo list.
routes Todos {
    prefix: /todos

    /// How many todos are still to do.
    GET /open {
        authentication: RouteAuthentication.none
        output: OpenTodos
        run: count_open()
    }
}
```

A route test reads its output from the body as sent, so `json.write` of it
is what the client got:

```jadpo check project=open-count file=domains/planning/routes/todos.test.jadpo
use planning/entities { Todo }
use planning/actions { NewTodo, add_todo }

test "the open count reaches a client as a number" {
    var flour: Todo = add_todo(
        NewTodo {
            title: "Buy flour"
        }
    )
    var eggs: Todo = add_todo(
        NewTodo {
            title: "Buy eggs"
        }
    )
    assert flour.id != eggs.id
    var open_count: Response = request {
        method: HttpMethod.get
        path: "/todos/open"
    }
    assert open_count.status == 200
    assert json.write(open_count.output) == "{\"open\":2}"
}
```

### The groups

A group is a field, or a time bucket: `temporal.year`, `temporal.month` or
`temporal.day` of a field built on `CalendarDate`, each an `Int`
([SQL forms](19-standard-library.md#sql-forms)). To group by month, use the
year and the month together. To group by day, use the field itself.

A group field is built on `Bool`, `Int`, `Text`, `Uuid` (a reference among
them), `CalendarDate` or a plain enum, types whose stored values are equal
exactly when Jadpo's are. A field that may be `none` puts its records
without a value in a group of their own, `none`.

These can't be groups:

- **Decimals, quantities and percentages**, since `numeric` equality puts
  `1.0` and `1.00` in one group, and only one of them could be shown.
- **Instants, durations, money and structured values.** An instant has no
  bucket either: its day needs a zone, and PostgreSQL's time zone database
  can differ from the one built into every Jadpo build
  ([Zones and local times](10-configuration-and-time.md#zones-and-local-times)).
  So keep the day as a `CalendarDate` field and group by that. A span of a
  fixed length needs no zone, so you can group an instant by the minute or
  the hour with `temporal.bucket` ([A time bucket of an
  instant](#a-time-bucket-of-an-instant)).

### A time bucket of an instant

`temporal.bucket(F, every:)` groups an `Instant` field by spans of a fixed
length, such as an hour. Use it to count or average readings by the minute
or the hour. Here a sensor's readings, kept in a
[time-series entity](05-data.md#time-series-entities-on-timescaledb), are
reported by the hour:

```jadpo check project=hourly-readings file=app.jadpo hidden
application {}
```

```jadpo check project=hourly-readings file=domains/sensing/types/sensor_name.jadpo hidden
/// What a sensor is called.
type SensorName = Text {
    max_length: 80
}
```

```jadpo check project=hourly-readings file=domains/sensing/entities/sensor.jadpo hidden
use sensing/types { SensorName }

/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    name: SensorName
}
```

```jadpo check project=hourly-readings file=domains/sensing/entities/measurement.jadpo hidden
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

```jadpo check project=hourly-readings file=domains/sensing/types/hourly_temperature.jadpo hidden
/// One hour of a sensor's readings.
type HourlyTemperature = Output {
    hour: Instant
    count: Int
    warmest: Temperature
}
```

`domains/sensing/queries/hourly_temperatures.jadpo`:

```jadpo check project=hourly-readings file=domains/sensing/queries/hourly_temperatures.jadpo
use sensing/entities { Measurement, Sensor }
use sensing/types { HourlyTemperature }

/// A sensor's readings since a time, by the hour, newest first.
query hourly_temperatures(
    sensor_id: Sensor.id,
    since: Measurement.sampled_at
) -> List<HourlyTemperature> {
    from: Measurement
    where: Measurement.sensor_id == sensor_id
    where: Measurement.sampled_at >= since
    group: {
        hour: temporal.bucket(Measurement.sampled_at, every: 1h)
    }
    aggregate: {
        count: count()
        warmest: max(Measurement.temperature)
    }
    order: [hour desc]
    limit: 48
}
```

`hour: temporal.bucket(Measurement.sampled_at, every: 1h)` puts each reading
in the hour it was taken, and gives the start of that hour. So a reading at
08:05 and one at 08:40 are both in the group 08:00. `limit: 48` gives the 48
latest hours that have readings.

- **`every:`** is a duration written out that divides a day exactly: `1s`
  up to `1d`, such as `5m`, `15m`, `1h` or `6h`. Each span starts at a
  whole multiple of it since midnight UTC, so the spans of a day line up
  with its UTC midnight, and every target gives the same starts. A
  duration that doesn't divide a day, or isn't whole seconds, is
  [`query.bucket_invalid`](../errors/query.bucket_invalid.md). A day in a
  zone is a `CalendarDate` field, grouped by itself, and its month or year
  is `temporal.month` or `temporal.year` of it, as above.
- **It is an operation.** `temporal.bucket(instant, every:)` gives the same
  start in code, so a test can work out what a report should say. Its
  `every:` is written out there too.
- **Its SQL form** is `date_bin(every, F, '1970-01-01 00:00:00+00')`, and
  on a time-series entity TimescaleDB's `time_bucket(every, F, origin =>
  '1970-01-01 00:00:00+00')`. Both start the spans where the runtime does,
  since the origin is written out, and both are one statement.

A test records three readings across two hours and checks each hour the
report gives against `temporal.bucket` in code:

```jadpo check project=hourly-readings file=domains/sensing/actions/add_sensor.jadpo hidden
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

```jadpo check project=hourly-readings file=domains/sensing/actions/record_measurement.jadpo hidden migrate=initial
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

```jadpo check project=hourly-readings file=domains/sensing/queries/hourly_temperatures.test.jadpo
use sensing/entities { Measurement, Sensor }
use sensing/types { HourlyTemperature }
use sensing/actions { add_sensor, record_measurement }

test "each hour of the report starts where temporal.bucket does" {
    var sensor: Sensor = add_sensor("Kitchen")
    var first: Measurement = record_measurement(sensor, "2026-12-24T08:05:00Z", 19.5degC)
    var second: Measurement = record_measurement(sensor, "2026-12-24T08:40:00Z", 20degC)
    var next: Measurement = record_measurement(sensor, "2026-12-24T09:10:00Z", 21degC)
    var hours: List<HourlyTemperature> = hourly_temperatures(sensor.id, "2026-12-24T00:00:00Z")
    assert hours == [
        HourlyTemperature {
            hour: temporal.bucket(next.sampled_at, every: 1h)
            count: 1
            warmest: 21degC
        },
        HourlyTemperature {
            hour: temporal.bucket(first.sampled_at, every: 1h)
            count: 2
            warmest: 20degC
        }
    ]
    var first_hour: Instant = temporal.bucket(first.sampled_at, every: 1h)
    assert temporal.bucket(second.sampled_at, every: 1h) == first_hour
}
```

`jadpo sql hourly_temperatures` prints the statement, with
`time_bucket(INTERVAL '3600 seconds', "sampled_at", origin => TIMESTAMPTZ
'1970-01-01 00:00:00+00')` as its group.

### The result

Each group and aggregate fills the result's field of its name. That field
takes its type, or one it widens to, as a stored value fills a field
(`calls_made: Int`, `largest_call: ApiCall.tokens_spent`). A field that can
be `none` needs a `T?`: a group of a field that may be `none`, and `min`,
`max` and `average` of such a field or with no `group:`.

**With `group:`,** the query returns `List<T>` with `order:` and `limit:`,
one row per group that has records. So no group is empty: a month without
calls gives no row, as SQL's `GROUP BY` gives none, and filling the gaps
is up to the caller.

`order:` names groups and aggregates by their own names, never the
entity's fields. The compiler adds each group `order:` doesn't name as a
tie-break, ascending, since the groups tell the rows apart. A group sorts
in Jadpo's own order ([Values and types](02-values-and-types.md)): numbers
by value, text by code point (`COLLATE "C"`), days in time order, `false`
before `true`, and an enum's variants in their declared order
(`array_position` of the codes it is stored as). An aggregate sorts when
its type is ordered, which a `Money` sum isn't. A total that may be `none`
sorts where PostgreSQL puts `NULL`, as a list query's order field that
may be `none` does.

**Without `group:`,** the query returns `T`, one row over every record it
finds, and takes no `order:`, `limit:` or `missing:`, since there is
always one row. When nothing matches, `count()` is 0, a sum is zero (in
the type's currency for `Money`, at its scale for a `Decimal`), and `min`,
`max` and `average` are `none`.

### What an aggregate query doesn't take

An aggregate query returns `List<T>` or `T`, never `T?` or `Page<T>`, and
reads one entity. It takes no `include:`, no `page:`, no `missing:` and no
`nearest` order, since a page of groups would need a cursor over groups
and nothing has asked for one.

Its conditions are a query's usual `where:` and `where_present:` lines.
Policy and the lifecycle's `visible:` limit the records it counts, as they
limit any query's. Every field a group or an aggregate reads must be one
every caller may read, as an output's fields must be
([Field restrictions](09-policy.md#field-restrictions),
`policy.output_field_unproved`).

## A report of counts
<!-- topic: a-report-of-counts -->

To report several counts, write a query for each one and an action that puts
them together. Each query has `aggregate:` and no `group:`, so it gives one
row, whose count is 0 when nothing matches
([Counts, sums and groups](#counts-sums-and-groups)).

Here a help desk reports, for the past 7 days, how many enquiries were
opened and solved, and how many are open now. The request didn't say what
"the past 7 days" means, so the action reads it one reasonable way and
says so in its `///` line, where the app's owner sees it:

```jadpo check project=enquiry-report file=app.jadpo hidden
application {}
```

```jadpo check project=enquiry-report file=domains/desk/types/enquiry_status.jadpo hidden
/// Where a enquiry is.
type EnquiryStatus = Enum {
    open
    pending
    solved
}
```

```jadpo check project=enquiry-report file=domains/desk/types/enquiry_subject.jadpo hidden
/// What a enquiry is about.
type EnquirySubject = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=enquiry-report file=domains/desk/types/enquiry_time.jadpo hidden
/// A moment in a enquiry's life.
type EnquiryTime = Instant {}
```

```jadpo check project=enquiry-report file=domains/desk/entities/enquiry.jadpo hidden
use desk/types { EnquiryStatus, EnquirySubject, EnquiryTime }

/// A customer's request for help.
entity Enquiry {
    id: Uuid
    subject: EnquirySubject
    status: EnquiryStatus
    raised_at: EnquiryTime {
        generated: Generated.on_create
    }
    solved_at: EnquiryTime?
}
```

```jadpo check project=enquiry-report file=domains/desk/types/enquiry_count.jadpo hidden
/// How many enquiries a count found.
type EnquiryCount = Output {
    enquiries: Int
}
```

```jadpo check project=enquiry-report file=domains/desk/types/week_of_enquiries.jadpo
/// The desk's last seven days, and how it stands now.
type WeekOfEnquiries = Output {
    opened: Int
    solved: Int
    open_now: Int
}
```

```jadpo check project=enquiry-report file=domains/desk/queries/opened_since.jadpo
use desk/entities { Enquiry }
use desk/types { EnquiryCount, EnquiryTime }

/// How many enquiries were opened at or after `since`.
query opened_since(since: EnquiryTime) -> EnquiryCount {
    from: Enquiry
    where: Enquiry.raised_at >= since
    aggregate: {
        enquiries: count()
    }
}
```

```jadpo check project=enquiry-report file=domains/desk/queries/solved_since.jadpo
use desk/entities { Enquiry }
use desk/types { EnquiryCount, EnquiryStatus, EnquiryTime }

/// How many enquiries are solved and were solved at or after `since`.
/// Reopening a enquiry clears `solved_at`, so a enquiry solved and reopened
/// since isn't counted.
query solved_since(since: EnquiryTime) -> EnquiryCount {
    from: Enquiry
    where: Enquiry.status == EnquiryStatus.solved
    where: Enquiry.solved_at >= since
    aggregate: {
        enquiries: count()
    }
}
```

```jadpo check project=enquiry-report file=domains/desk/queries/open_now.jadpo
use desk/entities { Enquiry }
use desk/types { EnquiryCount, EnquiryStatus }

/// How many enquiries aren't solved: open or pending.
query open_now() -> EnquiryCount {
    from: Enquiry
    where: Enquiry.status != EnquiryStatus.solved
    aggregate: {
        enquiries: count()
    }
}
```

```jadpo check project=enquiry-report file=domains/desk/actions/weekly_report.jadpo
use desk/types { EnquiryCount, EnquiryTime, WeekOfEnquiries }
use desk/queries { open_now, opened_since, solved_since }

/// The report for the past 7 days. The request said only "the past 7
/// days", so this reads it as the 7 × 24 hours before the report is made
/// (a rolling week, in UTC as every `Instant` is), not 7 calendar days.
action weekly_report() -> WeekOfEnquiries {
    var since: EnquiryTime = EnquiryTime(clock.now - 7d)
    var opened: EnquiryCount = opened_since(since)
    var solved: EnquiryCount = solved_since(since)
    var open: EnquiryCount = open_now()
    return WeekOfEnquiries {
        opened: opened.enquiries
        solved: solved.enquiries
        open_now: open.enquiries
    }
}
```

| Line | What it does |
|---|---|
| `var since: EnquiryTime = EnquiryTime(clock.now - 7d)` | The moment 7 days before now. |
| `var opened: EnquiryCount = opened_since(since)` | Runs the first query. `opened.enquiries` is its count. |
| `return WeekOfEnquiries {` | Builds the report from the three counts. |

```jadpo check project=enquiry-report file=domains/desk/actions/open_enquiry.jadpo hidden
use desk/entities { Enquiry }
use desk/types { EnquiryStatus }

/// Opens a enquiry.
action open_enquiry(subject: Enquiry.subject) -> Enquiry {
    return Enquiry.create {
        set: {
            subject: subject
            status: EnquiryStatus.open
            solved_at: none
        }
    }
}
```

```jadpo check project=enquiry-report file=domains/desk/actions/solve_enquiry.jadpo hidden migrate=initial
use desk/entities { Enquiry }
use desk/types { EnquiryStatus, EnquiryTime }

/// Solves a enquiry now.
action solve_enquiry(enquiry: Enquiry) -> Enquiry {
    return Enquiry.update(enquiry) {
        set: {
            status: EnquiryStatus.solved
            solved_at: EnquiryTime(clock.now)
        }
    }
}
```

```jadpo check project=enquiry-report file=domains/desk/actions/weekly_report.test.jadpo
use desk/entities { Enquiry }
use desk/types { WeekOfEnquiries }
use desk/actions { open_enquiry, solve_enquiry }

test "the report counts the last 7 × 24 hours, and what is open now" {
    clock: "2026-11-01T09:00:00Z"

    var old: Enquiry = open_enquiry("Printer jammed")
    clock.advance(3d)
    var login: Enquiry = open_enquiry("Can't sign in")
    var refund: Enquiry = open_enquiry("Refund, please")
    var solved: Enquiry = solve_enquiry(refund)
    assert solved.solved_at == clock.now
    clock.advance(5d)
    assert weekly_report() == WeekOfEnquiries {
        opened: 2
        solved: 1
        open_now: 2
    }
    assert login.status == old.status
}
```

A report kept for each day is the same action run by a
[schedule](12-jobs-and-events.md#schedules), its counts stored in a record
of their own.

## A query giving a map layer
<!-- topic: a-query-giving-a-map-layer -->

A query can return its records as a layer for a map, in GeoJSON (RFC 7946),
the format mapping libraries fetch. Its result type is a
`FeatureCollection<G, P>`
([GeoJSON and other formats](20-geospatial.md#geojson-and-other-formats)).
`G` is the kind of shape each record is on the map, such as a `Point`, and
`P` is the type of the details sent with it. A `GET` route can then send the
layer ([Output and status](07-http.md#output-and-status)).

Here are a layer of every bakery, and one of the bakeries within reach of a
door:

```jadpo check project=layers file=app.jadpo hidden
application {}
```

```jadpo check project=layers file=domains/baking/types/bakery_name.jadpo hidden
/// A bakery's name on its sign.
type BakeryName = Text {
    max_length: 80
}
```

```jadpo check project=layers file=domains/baking/types/search_reach.jadpo hidden
/// How far a customer looks for a bakery.
type SearchReach = Length {
    min: 0metre
    max: 50km
}
```

```jadpo check project=layers file=domains/baking/entities/bakery.jadpo hidden
use baking/types { BakeryName }

/// A shop that bakes and delivers.
entity Bakery {
    id: Uuid
    name: BakeryName
    spot: Point

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=layers file=domains/baking/actions/open_bakery.jadpo hidden
use baking/entities { Bakery }
use baking/types { BakeryName }

/// Opens a bakery at a spot.
action open_bakery(name: BakeryName, spot: Point) -> Bakery {
    return Bakery.create {
        set: {
            name: name
            spot: spot
        }
    }
}
```

```jadpo check project=layers file=domains/baking/types/bakery_pin.jadpo
use baking/entities { Bakery }
use baking/types { BakeryName }

/// What a bakery's pin on the map says: its identity goes in its
/// properties.
type BakeryPin = Object {
    id: Bakery.id
    name: BakeryName
}
```

```jadpo check project=layers file=domains/baking/queries/bakery_map.jadpo
use baking/entities { Bakery }
use baking/types { BakeryPin }

/// Every bakery, as the map's layer.
query bakery_map() -> FeatureCollection<Point, BakeryPin> {
    from: Bakery
    geometry: Bakery.spot
    order: [Bakery.name asc]
    limit: 500
}
```

```jadpo check project=layers file=domains/baking/queries/bakeries_near_map.jadpo
use baking/entities { Bakery }
use baking/types { BakeryPin, SearchReach }

/// The bakeries within reach of a door, nearest first, as a layer.
query bakeries_near_map(
    doorstep: Point,
    max_trip: SearchReach
) -> FeatureCollection<Point, BakeryPin> {
    from: Bakery
    geometry: Bakery.spot
    where: geo.within(Bakery.spot, doorstep, distance: max_trip)
    order: [geo.distance(Bakery.spot, doorstep) asc]
    limit: 20
}
```

```jadpo check project=layers file=domains/baking/routes/bakeries.jadpo
use baking/types { BakeryPin }
use baking/queries { bakery_map }

/// Bakeries, for the map.
routes Bakeries {
    prefix: /bakeries

    /// Every bakery, as GeoJSON.
    GET / {
        authentication: RouteAuthentication.none
        output: FeatureCollection<Point, BakeryPin>
        run: bakery_map()
    }
}
```

```jadpo check project=layers file=domains/baking/routes/bakeries.test.jadpo
use baking/entities { Bakery }
use baking/types { BakeryPin }
use baking/actions { open_bakery }
use baking/queries { bakeries_near_map, bakery_map }

test "the map fetches the bakeries as GeoJSON" {
    var soho: Bakery = open_bakery(
        "Soho",
        Point {
            latitude: 51.5136
            longitude: -0.1365
            altitude: none
        }
    )
    var bermondsey: Bakery = open_bakery(
        "Bermondsey",
        Point {
            latitude: 51.4979
            longitude: -0.0637
            altitude: none
        }
    )
    var response: Response = request {
        method: HttpMethod.get
        path: "/bakeries"
    }
    assert response.status == 200
    assert response.output == bakery_map()
    assert response.output == FeatureCollection {
        features: [
            Feature {
                geometry: bermondsey.spot
                properties: BakeryPin {
                    id: bermondsey.id
                    name: bermondsey.name
                }
            },
            Feature {
                geometry: soho.spot
                properties: BakeryPin {
                    id: soho.id
                    name: soho.name
                }
            }
        ]
    }
    var near_soho: FeatureCollection<Point, BakeryPin> = bakeries_near_map(soho.spot, 2km)
    assert list.map(near_soho.features, pin -> pin.properties.name) == ["Soho"]
}
```

```jadpo check project=layers file=api/main.jadpo_record hidden migrate=initial
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /bakeries
    authentication none
    output FeatureCollection<Point, BakeryPin>
    status 200

GET /openapi.json
    generated openapi
    authentication none
    status 200

object BakeryPin
    id: Uuid
    name: Text { max_length: 80 }
```

| Line | What it does |
|---|---|
| `query bakery_map() -> FeatureCollection<Point, BakeryPin> {` | Each bakery is a point on the map, sent with a `BakeryPin`: its `id` and name. |
| `geometry: Bakery.spot` | The stored field that says where the point is. |
| `where: geo.within(Bakery.spot, doorstep, distance: max_trip)` | In the second query, keeps the bakeries no further than `max_trip` from the door. |
| `order: [geo.distance(Bakery.spot, doorstep) asc]` | Puts the nearest first. |
| `output: FeatureCollection<Point, BakeryPin>` | The route sends the layer as it is. |

`GET /bakeries` answers `{"type":"FeatureCollection","features":[...]}`,
each feature `{"type":"Feature","geometry":{"type":"Point","coordinates":[-0.0637,51.4979]},"properties":{"id":"...","name":"Bermondsey"}}`.
`jadpo sql bakery_map` prints its one statement, a `SELECT` of the
properties' columns and the geometry's.

`geometry:` names the stored field that is each feature's geometry, a `G`
every record has. You name it because an entity may hold several geometry
fields. `P` must be an `Object` type, as a feature's properties always are
([GeoJSON and other formats](20-geospatial.md#geojson-and-other-formats)). Its fields are filled from the
record's fields of the same names, as any result type's are.

Otherwise it is a list with a limit, like any other: `order:` and `limit:`, with `geo.` conditions and an order by
`geo.distance` if it needs them ([Finding records by place](20-geospatial.md#finding-records-by-place)).

- **`geometry:`** names a field of the entity read, of exactly the layer's
  own geometry type, and never `none`, since a feature always has a
  geometry. So a `Point?` field, a `Polygon` field in a layer of `Point`s,
  or any field in a layer of `Geometry` (which would be a value built from
  it) is `query.geometry_field`. A field the entity doesn't have is
  `query.unknown_field`, as in a condition.
- **One bounded list.** `order:` and `limit:` are required. `page:` is
  refused, since a `FeatureCollection` has no cursor, and so are
  `missing:`, `include:`, `group:` and `aggregate:`, since a layer's
  properties are each record's own fields, one feature to a record.
- **Its properties.** Each field of `P` must be the record's field of that
  name, or the query is `query.result_field`. A feature's identity goes in
  its properties, so `P` picks `id` where the map needs it.
- **Field policy.** A layer is sent as it is, so it is held to what an
  `Output` is held to
  ([Field restrictions](09-policy.md#field-restrictions)). Every caller who
  may read the records must be allowed to read each property, the
  geometry, and every field the conditions and order test, or the query is
  `policy.output_field_unproved`. This is proved where the query is
  declared, so an action returning the layer carries nothing more.
- **Only what a `GET` can ask for.** A `GET`'s input is its query string
  ([One input](07-http.md#one-input)), which can't hold a `BoundingBox`.
  So a layer of only what is in view would still need a body. The teaching
  example `21-veg-box-rounds` sends its whole drop point layer with
  `GET /drop-points`.

A property the record has no field for:

```jadpo check project=e-layer-properties expect=query.result_field
type BakeryName = Text {
    max_length: 80
}

entity Bakery {
    id: Uuid
    name: BakeryName
    spot: Point
}

type BakeryPin = Object {
    bakery_id: Bakery.id
    name: BakeryName
}

query bakery_map() -> FeatureCollection<Point, BakeryPin> {
    from: Bakery
    geometry: Bakery.spot
    order: [Bakery.name asc]
    limit: 500
}
```

```text output
error: `BakeryPin.bakery_id` isn't a field of `Bakery`
 --> main.jadpo:16:23
   |
16 | query bakery_map() -> FeatureCollection<Point, BakeryPin> {
   |                       ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ `bakery_id` can't be filled
  reason: A map layer fills its features' properties from `Bakery`'s fields of the same name (`id`, `name` and `spot`); nothing gives `bakery_id`.
  next: Remove `bakery_id` from `BakeryPin`, or name it after a field of `Bakery` (agent)
  rule: query.result_field
  help: https://jadpo.dev/docs/errors/query.result_field

check failed: 1 error, 1 file
```

A property only the server may read:

```jadpo check project=e-layer-restricted expect=policy.output_field_unproved
type BakeryName = Text {
    max_length: 80
}

type PhoneText = Text {
    max_length: 20
}

entity Bakery {
    id: Uuid
    name: BakeryName
    spot: Point
    owner_phone: PhoneText {
        policy: FieldAccess.server_only
    }

    policy: {
        read: [Access.public]
    }
}

type BakeryPin = Object {
    name: BakeryName
    owner_phone: PhoneText
}

query bakery_map() -> FeatureCollection<Point, BakeryPin> {
    from: Bakery
    geometry: Bakery.spot
    order: [Bakery.name asc]
    limit: 500
}
```

```text output
error: `bakery_map` sends `Bakery.owner_phone`, which not every caller may read
 --> main.jadpo:27:23
   |
27 | query bakery_map() -> FeatureCollection<Point, BakeryPin> {
   |                       ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ carries `owner_phone`
  reason: Anyone `Bakery`'s `read:` lets in may call `bakery_map`, anyone at all among them, and no client may read it, as it is `FieldAccess.server_only` `owner_phone`. An output has one shape for everyone, so a field some callers may not read can't be in it.
  next: Leave `owner_phone` out of `BakeryPin`, the features' properties (agent)
  rule: policy.output_field_unproved
  help: https://jadpo.dev/docs/errors/policy.output_field_unproved

check failed: 1 error, 1 file
```

## Children and parents
<!-- topic: children-and-parents -->

An `include:` section adds related records to the result, each under a
field of the result type. This board shows a project with its owner and
its open todos:

```jadpo check project=board file=planning.jadpo hidden
type UserName = Text {
    max_length: 80
}

type ProjectName = Text {
    max_length: 80
}

type TodoTitle = Text {
    max_length: 200
}

type TodoStatus = Enum {
    open
    waiting
    done
}

entity User {
    id: Uuid
    name: UserName
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared
    }
    title: TodoTitle
    status: TodoStatus
    due_at: Instant?
    created_at: Instant {
        generated: Generated.on_create
    }
}

type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status]
}

type UserView = Output {
    pick: [User.id, User.name]
}
```

```jadpo check project=board file=failures.jadpo hidden
type BoardNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=board file=project_board.jadpo
// domains/planning/queries/project_board.jadpo
query project_board(project_id: Project.id) fails BoardNotFound -> ProjectBoardView {
    from: Project
    where: Project.id == project_id
    missing: BoardNotFound
    include: {
        owner: Project.owner_id
        todos: {
            via: Todo.project_id
            where: Todo.status == TodoStatus.open
            order: [Todo.created_at asc]
            limit: 50
        }
    }
}

type ProjectBoardView = Output {
    pick: [Project.id, Project.name]
    owner: UserView
    todos: List<TodoView>
}
```

| Line | What it does |
|---|---|
| `missing: BoardNotFound` | What the query fails with when no project has this `id`. |
| `owner: Project.owner_id` | Follows the project's own reference, and puts the user it points to in the field `owner`. |
| `via: Todo.project_id` | For the field `todos`, finds the todos that point at this project. |
| `where: Todo.status == TodoStatus.open` | Keeps only the open ones. |
| `limit: 50` | Gives 50 of them at most. |
| `todos: List<TodoView>` | The field of the result that the `todos:` block fills. |

An include can go two ways:

- **To a parent.** Name one of this entity's own references, such as
  `Project.owner_id`, to include the record it points to.
- **To children.** Name another entity's reference to this one, such as
  `Todo.project_id`, to include the records that point here. Children are a
  list, which needs `order:` and `limit:` in a block. When that reference is
  unique, there is at most one record. A parent never declares its children
  ([Children](05-data.md#children)).

Each include costs one more database query, however many records the
result holds, never one per record. A parent or a unique child is read by
`= ANY` of the keys the records hold. A list is read through a `LATERAL`
subquery that orders and limits each record's list on its own.

Includes nest up to two levels and stay inside the domain. They reach
another [store](05-data.md#stores) only to fetch records by `id`. A parent
is included even when its lifecycle hides it, because the reference still
points at it.

## The operations every entity gets
<!-- topic: the-operations-every-entity-gets -->

Every entity comes with operations to read and change its records. You call
them through the entity's name. In this action, `User.get` reads a user and
`Project.create` adds a project:

```jadpo check project=operations file=planning.jadpo hidden
type ProjectName = Text {
    max_length: 80
}

entity User {
    id: Uuid
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName
}

type UserNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=operations file=start_project.jadpo
// domains/planning/actions/start_project.jadpo
action start_project(owner_id: User.id, name: Project.name) fails UserNotFound -> Project {
    var owner: User = attempt User.get(owner_id)  // the user, or UserNotFound
    return Project.create {
        set: {
            owner_id: owner.id  // every field but `id` and the generated ones
            name: name
        }
    }
}
```

| Line | What it does |
|---|---|
| `var owner: User = attempt User.get(owner_id)` | Reads the user with this `id`. If there is none, `attempt` ends the action with `UserNotFound`. |
| `return Project.create {` | Adds a project, and gives it back as stored. |
| `set: {` | Gives every field but `id` and the generated ones, which the store fills in. |
| `owner_id: owner.id` | Uses the loaded user's `id`, so the owner is surely there. |

Only actions in the entity's own domain may call the operations that write.
Other domains call that domain's public actions instead. These are all of
them:

| Operation | Does |
|---|---|
| `Todo.get(todo_id)` | reads one visible record, or fails `TodoNotFound` |
| `Todo.create { set: { ... } }` | adds a record |
| `Todo.update(todo) { set: { ... } }` | changes fields of a record loaded earlier in the action |
| `Todo.update(todo) { patch: input }` | changes only the fields a request supplied |
| `Todo.update(todo_id) { set: { ... } }` | changes the record with that `id` in one step (counters, below) |
| `Todo.delete(todo)` | removes the record, or runs the lifecycle's `delete` transition |
| `User.disable(user)` | runs a lifecycle transition, named after it |
| `PriceSheet.sheet_upload()` | for a `File` field, gives an `UploadSlot` a client sends a file to ([Uploading](16-built-in-services.md#uploading)) |

An `update`, `delete` or transition takes either the record the action
loaded earlier or its `id`. By `id`, it fails with the entity's not-found
failure when no record has that `id`.

An update gives its fields in `set:`, or the request's changes with
`patch:`, never both. `when_supplied:` goes with `patch:` (both are below).

A create and an update give back the record as stored. A delete gives
nothing. Jadpo fills some fields itself:

- **`id`,** on a create: a new version 7 UUID, unless the create gives one
  its entity takes
  ([A create that gives its `id`](#a-create-that-gives-its-id)).
- **Generated fields:** the operation's time, once for `on_create` and on
  every update for `on_change`.

Every write joins the action's transaction.

### Transitions

A transition is a named change an entity's
[lifecycle](05-data.md#lifecycle) declares, such as `disable` for a user.
You call it by that name. Here `disable` works only on a user who is active,
and the action fails with `UserDisabled` for one who isn't:

```jadpo check project=transition file=planning.jadpo hidden
type UserName = Text {
    max_length: 80
}

type UserStage = Enum {
    active
    disabled
}

entity User {
    id: Uuid
    name: UserName
    stage: UserStage
    disabled_at: Instant?

    lifecycle: {
        initial: {
            stage: UserStage.active
        }
        transitions: {
            disable: {
                when: stage == UserStage.active
                set: {
                    stage: UserStage.disabled
                    disabled_at: clock.now
                }
            }
        }
    }
}

type UserDisabled = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=transition file=disable_user.jadpo
// domains/planning/actions/disable_user.jadpo
action disable_user(user_id: User.id) fails UserNotFound, UserDisabled -> User {
    return attempt User.disable(user_id) {
        conflict: {
            User.disable: UserDisabled  // its `when:` doesn't hold
        }
    }
}
```

`User.disable: UserDisabled` says what to fail with when the transition's
`when:` doesn't hold.

- **What it changes** is the fields the transition's `set:` gives. It runs on
  the record loaded earlier or by `id`, and gives back the record as stored.
  A `delete` transition gives nothing.
- **Its block takes only `conflict:`,** since what it changes is fixed in the
  lifecycle.
- **A hidden record isn't found.** Like every update and delete, a
  transition reaches only a record that `visible:` lets through, so a hidden
  one is the entity's not-found failure.
- **A record that is there can be refused,** when `when:` asks more than
  `visible:` does. You map that in `conflict:`, keyed by the transition, as
  above.

The statement is `UPDATE "user" SET "stage" = $1, "disabled_at" = $2
WHERE "id" = $3 AND "stage" = $4`, with the stages bound as their column
holds them, `'disabled'` and `'active'`
([How a standard value is sent, stored and shown](19-standard-library.md#how-a-standard-value-is-sent-stored-and-shown)).
When it changes no row, a second statement asks whether the user is there
and visible, which tells `UserDisabled` from `UserNotFound`.
`jadpo sql disable_user` shows both.

### The not-found failure

`Todo.get` fails with `TodoNotFound` when no record has the `id`. You don't
have to declare that failure. This domain doesn't, so the compiler provides
it:

```jadpo check project=reschedule file=planning.jadpo hidden
type TodoTitle = Text {
    max_length: 200
}

type DueAt = Instant {}

entity Todo {
    id: Uuid
    title: TodoTitle
    due_at: DueAt?
    reminder_sent_at: Instant?
}

type DueDateInPast = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=reschedule file=reschedule_todo.jadpo
// domains/planning/actions/reschedule_todo.jadpo
action reschedule_todo(todo_id: Todo.id, due_at: DueAt) fails TodoNotFound, DueDateInPast -> Todo {
    var todo: Todo = attempt Todo.get(todo_id)  // TodoNotFound: provided
    if (due_at <= clock.now) {
        reject DueDateInPast
    }
    return Todo.update(todo) {
        set: {
            due_at: due_at
            reminder_sent_at: none
        }
    }
}
```

| Line | What it does |
|---|---|
| `var todo: Todo = attempt Todo.get(todo_id)` | Reads the todo, or ends the action with `TodoNotFound`. |
| `reject DueDateInPast` | Ends the action with that failure when the new date has passed. |
| `return Todo.update(todo) {` | Changes the todo it loaded. This needs no `attempt`, since nothing here can make it fail. |
| `reminder_sent_at: none` | Empties the field, so a reminder is sent for the new date. |

The failure it provides has the kind `not_found`, is public and has no
fields. To choose those yourself, declare a `TodoNotFound` in the domain's
`failures/`. If yours has a field typed `Todo.id`, a read or write that
fails fills it with the `id` it looked for. A write that can't fail needs no
`attempt` ([Attempt](03-logic.md#attempt)).

There are no other entity operations: `Todo.fetch(todo_id)` is
`semantic.unknown_callee`. `Todo.title(value)` still builds a value of the
field's type ([Creating values](02-values-and-types.md#creating-values)).

### Patches from a request

A patch changes only the fields a request sent. It takes an `Input` whose
fields are optional and match the entity's:

```jadpo check project=patch file=planning.jadpo hidden
type TodoTitle = Text {
    max_length: 200
}

entity Todo {
    id: Uuid
    title: TodoTitle
    due_at: Instant?
    reminder_sent_at: Instant?
}
```

```jadpo check project=patch file=edit_todo.jadpo
type TodoChanges = Input {
    pick: [Todo.title, Todo.due_at]
    optional: all
}

action edit_todo(todo: Todo, amendment: TodoChanges) -> Todo {
    return Todo.update(todo) {
        patch: amendment
        when_supplied: {
            due_at: {
                reminder_sent_at: none
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `pick: [Todo.title, Todo.due_at]` | The two fields a request may change. |
| `optional: all` | Lets it leave out either one. |
| `patch: amendment` | Changes the fields the request sent, and leaves the rest as they are. |
| `when_supplied: {` | Sets other fields when a given field was sent. Here a new `due_at` also clears `reminder_sent_at`. |

A field the request left out keeps its value, and one sent as `none` is
cleared ([Values that may be missing](02-values-and-types.md#values-that-may-be-missing)).
A patch with no fields changes nothing and succeeds, as a JSON Merge Patch
does.

The statement's text is fixed: each field of the input is written
`CASE WHEN <supplied> THEN <value> ELSE <column> END`, and an `on_change`
field changes only when a field was supplied.

A value built without one of its optional `Input` fields remembers that
the field was left out. Only a patch reads that, and the value still
equals one given `none`.

A field whose type can't be `none` (`title` above) can't be cleared, so
`none` given to it is the same as leaving it out, and the patch keeps the
stored value. That isn't an error, since passing an optional value on
into an optional field, such as a page's `next` cursor, is ordinary code.

## When a write is refused
<!-- topic: when-a-write-is-refused -->

A write can be refused for three reasons, and a lifecycle transition for a
fourth, when its `when:` doesn't hold ([Transitions](#transitions), above):

- **The record isn't there.** That reports the entity's not-found
  failure, `TodoNotFound`. It includes a reference that names a missing
  record: a bad `project_id` is `ProjectNotFound`.
- **A database rule refuses it:** a unique rule, or a `restricted`
  reference blocking a delete.
- **A rule across the entity's fields refuses it,** such as one that says a
  booking ends after it starts
  ([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)).

For the last two, the write's `conflict:` block says which failure each rule
gives. Here an owner can't have two projects with one name, and a project
can't be closed while todos still point at it:

```jadpo check project=refused file=planning.jadpo hidden
type ProjectName = Text {
    max_length: 80
}

entity User {
    id: Uuid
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

entity Todo {
    id: Uuid
    project_id: Project.id {
        on_delete: OnDelete.restricted
    }
}

type ProjectNameTaken = Failure {
    kind: FailureKind.conflict
}

type ProjectHasTodos = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=refused file=start_project.jadpo
action start_project(owner: User, name: Project.name) fails ProjectNameTaken -> Project {
    return attempt Project.create {
        set: {
            owner_id: owner.id  // a loaded record's id: the owner is there
            name: name
        }
        conflict: {
            Project.name_per_owner: ProjectNameTaken
        }
    }
}
```

```jadpo check project=refused file=close_project.jadpo
action close_project(project: Project) fails ProjectHasTodos -> Unit {
    attempt Project.delete(project) {
        conflict: {
            Todo.project_id: ProjectHasTodos
        }
    }
}
```

| Line | What it does |
|---|---|
| `return attempt Project.create {` | Creates the project, or ends the action with the failure `conflict:` names. |
| `owner_id: owner.id` | Comes from a loaded record, so the owner is surely there. The create can't fail with `UserNotFound`. |
| `Project.name_per_owner: ProjectNameTaken` | When the unique rule `name_per_owner` refuses the create, the failure is `ProjectNameTaken`. |
| `Todo.project_id: ProjectHasTodos` | When a todo still points at the project, the delete fails with `ProjectHasTodos`. |

Each line is keyed by the rule:

| Key | The rule |
|---|---|
| `Project.name_per_owner` | A named unique rule |
| `User.email` | A unique field |
| `Booking.ends_after_start` | A rule across the entity's fields |
| `Todo.project_id` | A reference that blocks deleting a project |
| `Note.id` | The identity, when a create gives it |

The compiler knows which rules every write can break, so leaving one out is
a compile error, and there is no catch-all. The database's own error is kept
as the failure's internal cause ([Failures](04-failures.md)).

What a write can break follows from what it writes:

- a create: every unique rule of its entity, its identity when it gives
  the `id` ([A create that gives its `id`](#a-create-that-gives-its-id)),
  and every rule across its fields that the values it gives don't prove;
- an update: the unique rules over the fields it sets, and each rule
  across the entity's fields over a field it writes that the values it
  gives don't prove;
- a delete: each `restricted` reference to the record, or to a record its
  delete cascades to.

A reference's value surely names a record that is there when it is read
from a record loaded earlier in the action (`owner.id`, or a loaded
record's own reference to that entity), or when it is `none`. Any other
value may name a record that isn't there, so the write can fail with that
entity's not-found failure, which `attempt` passes on. A loaded record is
surely there because the transaction's snapshot holds it, and a
concurrent delete of it is a concurrent change
([All-or-nothing actions and concurrent changes](#all-or-nothing-actions-and-concurrent-changes)).

The runtime maps the store's constraint name back to the rule, since
Jadpo names every constraint itself ([Entities, stores and migrations](05-data.md)).

### A create that gives its `id`

A phone may make a note while it is offline. It gives the note an id there,
and sends that id with the create when it is back online
([Ids the client makes](05-data.md#ids-the-client-makes)). The create gives
`id` in `set:` like any other field:

```jadpo check project=supplied-id file=app.jadpo hidden
application {}
```

```jadpo check project=supplied-id file=domains/notes/types/note_body.jadpo hidden
type NoteBody = Text {
    min_length: 1
    max_length: 2000
}
```

`domains/notes/entities/note.jadpo`:

```jadpo check project=supplied-id file=domains/notes/entities/note.jadpo
use notes/types { NoteBody }

/// A note, made on a phone that may be offline.
entity Note {
    id: Uuid {
        supplied: true
    }
    body: NoteBody

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

`domains/notes/failures/note_id_taken.jadpo`:

```jadpo check project=supplied-id file=domains/notes/failures/note_id_taken.jadpo
type NoteIdTaken = Failure {
    kind: FailureKind.conflict
    message: "That id is taken."
}
```

`domains/notes/types/new_note.jadpo`:

```jadpo check project=supplied-id file=domains/notes/types/new_note.jadpo
use notes/entities { Note }

/// A note as the phone made it, with its id.
type NewNote = Input {
    pick: [Note.id, Note.body]
}
```

`domains/notes/actions/save_note.jadpo`:

```jadpo check project=supplied-id file=domains/notes/actions/save_note.jadpo
use notes/entities { Note }
use notes/types { NewNote }
use notes/failures { NoteIdTaken }

action save_note(note: NewNote) fails NoteIdTaken -> Note {
    return attempt Note.create {
        set: {
            id: note.id  // the id the phone made
            body: note.body
        }
        conflict: {
            Note.id: NoteIdTaken  // another record holds it
        }
    }
}
```

| Line | What it does |
|---|---|
| `supplied: true` | In the entity, lets a create give the `id`. |
| `pick: [Note.id, Note.body]` | The phone sends both. |
| `id: note.id` | Stores the note under the id the phone made. |
| `Note.id: NoteIdTaken` | What to fail with when another record already has that id. |

```jadpo check project=supplied-id file=domains/notes/actions/edit_note.jadpo hidden
use notes/entities { Note, NoteNotFound }

action edit_note(note_id: Note.id, body: Note.body) fails NoteNotFound -> Note {
    return attempt Note.update(note_id) {
        set: {
            body: body
        }
    }
}
```

```jadpo check project=supplied-id file=domains/notes/types/note_view.jadpo hidden
use notes/entities { Note }

/// A note as anyone sees it.
type NoteView = Output {
    pick: [Note.id, Note.body]
}
```

```jadpo check project=supplied-id file=domains/notes/actions/send_note.jadpo hidden
use notes/entities { Note }
use notes/types { NewNote, NoteView }
use notes/failures { NoteIdTaken }
use notes/actions { save_note }

action send_note(note: NewNote) fails NoteIdTaken -> NoteView {
    var saved: Note = attempt save_note(note)
    return NoteView {
        id: saved.id
        body: saved.body
    }
}
```

```jadpo check project=supplied-id file=domains/notes/routes/notes.jadpo migrate=initial hidden
use notes/types { NewNote, NoteView }
use notes/actions { send_note }

/// Notes a phone sends once it is online.
routes Notes {
    prefix: /notes

    /// Adds a note with the id the phone made.
    POST / {
        authentication: RouteAuthentication.none
        input: NewNote
        output: NoteView
        status: SuccessStatus.created
        run: send_note(input)
    }
}
```

The phone's note is then changed by the id it gave, and a second create
with that id is refused:

`domains/notes/actions/save_note.test.jadpo`:

```jadpo check project=supplied-id file=domains/notes/actions/save_note.test.jadpo
use notes/entities { Note }
use notes/types { NewNote }
use notes/failures { NoteIdTaken }
use notes/actions { edit_note }

test "a note keeps the id its phone made" {
    clock: "2026-12-12T12:00:00Z"
    var made_offline: NewNote = NewNote {
        id: "01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e"  // made at 09:30
        body: "Buy milk"
    }
    var saved: Note = attempt save_note(made_offline)
    assert saved.id == "01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e"
    var edited: Note = attempt edit_note(saved.id, "Buy oat milk")
    assert edited.body == "Buy oat milk"
    assert save_note(made_offline) fails NoteIdTaken
    var kept: Note = attempt Note.get(saved.id)
    assert kept.body == "Buy oat milk"
}

test "an id from more than a day ahead, or of another version, is refused" {
    clock: "2026-12-12T12:00:00Z"
    var within_a_day: NewNote = NewNote {
        id: "01a26f0f-3f80-7c1a-9d2e-4f6a8b0c1d2e"  // 23 hours ahead
        body: "Water the plants"
    }
    var early_note: Note = attempt save_note(within_a_day)
    assert early_note.body == "Water the plants"
    var two_days_ahead: NewNote = NewNote {
        id: "01a2746c-8a00-7c1a-9d2e-4f6a8b0c1d2e"
        body: "Pay rent"
    }
    assert save_note(two_days_ahead) fails NoteIdTaken
    var version_4: NewNote = NewNote {
        id: "0b9a5f8e-3c1d-4e2f-8a7b-6c5d4e3f2a1b"
        body: "Pay rent"
    }
    assert save_note(version_4) fails NoteIdTaken
}
```

- **A taken id is the create's conflict, wherever the record is.** The
  identity is unique across the whole store, so the create is refused
  whether the record holding the id is in this tenant or another, and
  whether its lifecycle hides it or not. The refusal is the same each
  time and says nothing about that record. It is mapped under `Note.id`
  with no catch-all, and a create that gives no `id` can't break it
  ([`data.conflict_cannot_break`](../errors/data.conflict_cannot_break.md)).
- **An id from more than a day ahead, or of a version other than 7,** is
  refused with the same failure, before anything is sent to the
  database. The trace of the request says which it was, and the client
  is told only that it can't use the id.
- **The same create sent again is refused too,** even with the same
  body: a create never answers with a record it didn't make. A phone that
  sends a create again because it never got the answer sends the same
  `Idempotency-Key` with it ([Idempotent writes](07-http.md#idempotent-writes)),
  so for 24 hours a repeat gets the first answer: 201 and the note. After
  that a repeat is refused, and the phone reads the note by its id.

Over HTTP, the repeat sent with its key gets the first answer, and a
create with the id but without the key is a 409:

```jadpo check project=supplied-id file=domains/notes/routes/notes.test.jadpo hidden
use notes/types { NewNote }

test "a note sent again with its key is saved once" {
    clock: "2026-12-12T12:00:00Z"
    var first: Response = request {
        method: HttpMethod.post
        path: "/notes"
        idempotency_key: "note-01a26996"
        input: NewNote {
            id: "01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e"
            body: "Buy milk"
        }
    }
    assert first.status == 201
    var resent: Response = request {
        method: HttpMethod.post
        path: "/notes"
        idempotency_key: "note-01a26996"
        input: NewNote {
            id: "01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e"
            body: "Buy milk"
        }
    }
    assert resent.status == 201
    assert resent.output == first.output
    var second_try: Response = request {
        method: HttpMethod.post
        path: "/notes"
        input: NewNote {
            id: "01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e"
            body: "Buy milk"
        }
    }
    assert second_try.status == 409
    assert second_try.code == "note_id_taken"
}
```

### A failed action inside another

An action is all-or-nothing whoever calls it. When one action calls another
and that one fails, what happens depends on how the caller handles it:

- **With `match`,** everything the failed action wrote is undone, and the
  caller carries on. The database does this with a savepoint, a point in the
  transaction it can go back to.
- **With `attempt`,** the failure ends the caller too. That goes on up to a
  `match`, which undoes both, or to the outermost action, which rolls back.

[An import that skips duplicates](#an-import-that-skips-duplicates) uses
`match` to carry on past each create a unique rule refuses.

### A change made from an old copy

Someone opens a todo to edit it, and before they save, someone else changes
it. Without a check, their save writes over that change and nobody is told.
To prevent this, give the entity a version, and have each change say which
version it was made from:

```jadpo check project=old-copy file=app.jadpo hidden
application {}
```

```jadpo check project=old-copy file=domains/planning/types/todo_title.jadpo hidden
type TodoTitle = Text {
    min_length: 1
    max_length: 200
}
```

```jadpo check project=old-copy file=domains/planning/types/times_viewed.jadpo hidden
type TimesViewed = Int {
    min: 0
}
```

```jadpo check project=old-copy file=domains/planning/entities/todo.jadpo migrate=initial
use planning/types { TimesViewed, TodoTitle }

entity Todo {
    id: Uuid
    title: TodoTitle
    times_viewed: TimesViewed
    version: RecordVersion

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=old-copy file=domains/planning/failures/todo_changed.jadpo
type TodoChanged = Failure {
    kind: FailureKind.conflict
    message: "Someone changed this todo since you opened it."
}
```

```jadpo check project=old-copy file=domains/planning/types/new_title.jadpo
use planning/entities { Todo }

type NewTitle = Input {
    title: Todo.title
    version: Todo.version
}
```

```jadpo check project=old-copy file=domains/planning/actions/rename_todo.jadpo
use planning/entities { Todo, TodoNotFound }
use planning/types { NewTitle }
use planning/failures { TodoChanged }

action rename_todo(todo_id: Todo.id, input: NewTitle) fails TodoNotFound, TodoChanged -> Todo {
    return attempt Todo.update(todo_id) {
        expected_version: input.version
        set: {
            title: input.title
        }
        conflict: {
            Todo.version: TodoChanged
        }
    }
}
```

```jadpo check project=old-copy file=domains/planning/actions/view_todo.jadpo
use planning/entities { Todo, TodoNotFound }
use planning/types { TimesViewed }

action view_todo(todo_id: Todo.id) fails TodoNotFound -> Todo {
    return attempt Todo.update(todo_id) {
        set: {
            times_viewed: TimesViewed(Todo.times_viewed + 1)
        }
    }
}
```

| Line | What it does |
|---|---|
| `version: RecordVersion` | In the entity, a number Jadpo raises by one on every change. |
| `version: Todo.version` | In the request, the version the person was looking at when they made the change. |
| `expected_version: input.version` | Goes ahead only if the stored todo is still at that version. |
| `Todo.version: TodoChanged` | What to fail with when it isn't. The client can read the todo again. |
| `times_viewed: TimesViewed(Todo.times_viewed + 1)` | A counter, in an update with no `expected_version:`, so it works whatever the version. |

```jadpo check project=old-copy file=domains/planning/actions/add_todo.jadpo hidden
use planning/entities { Todo }

action add_todo(title: Todo.title) -> Todo {
    return Todo.create {
        set: {
            title: title
            times_viewed: 0
        }
    }
}
```

```jadpo check project=old-copy file=domains/planning/types/todo_view.jadpo hidden
use planning/entities { Todo }

type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.version]
}
```

```jadpo check project=old-copy file=domains/planning/actions/retitle.jadpo hidden
use planning/entities { Todo, TodoNotFound }
use planning/types { NewTitle, TodoView }
use planning/failures { TodoChanged }
use planning/actions { rename_todo }

action retitle(todo_id: Todo.id, input: NewTitle) fails TodoNotFound, TodoChanged -> TodoView {
    var todo: Todo = attempt rename_todo(todo_id, input)
    return TodoView {
        id: todo.id
        title: todo.title
        version: todo.version
    }
}
```

```jadpo check project=old-copy file=domains/planning/routes/todos.jadpo hidden
use planning/entities { Todo }
use planning/types { NewTitle, TodoView }
use planning/actions { retitle }

routes Todos {
    prefix: /todos

    PUT /{todo_id: Todo.id}/title {
        authentication: RouteAuthentication.none
        input: NewTitle
        output: TodoView
        run: retitle(todo_id, input)
    }
}
```

```jadpo check project=old-copy file=domains/planning/actions/rename_todo.test.jadpo hidden
use planning/entities { Todo, TodoNotFound }
use planning/types { NewTitle }
use planning/failures { TodoChanged }
use planning/actions { add_todo, view_todo }

test "two renames from one read_copy end in one TodoChanged" {
    var read_copy: Todo = add_todo("Buy milk")
    assert read_copy.version == 1
    var renamed_todo: Todo = attempt rename_todo(
        read_copy.id,
        NewTitle {
            title: "Buy oat milk"
            version: read_copy.version
        }
    )
    assert renamed_todo.version == 2
    assert rename_todo(
        read_copy.id,
        NewTitle {
            title: "Buy soy milk"
            version: read_copy.version
        }
    ) fails TodoChanged
    var kept: Todo = attempt Todo.get(read_copy.id)
    assert kept.title == "Buy oat milk"
}

test "a counter beside them still commits" {
    var read_copy: Todo = add_todo("Buy milk")
    var viewed: Todo = attempt view_todo(read_copy.id)
    assert viewed.times_viewed == 1
    assert viewed.version == 2
    assert rename_todo(
        read_copy.id,
        NewTitle {
            title: "Buy oat milk"
            version: read_copy.version
        }
    ) fails TodoChanged
    var renamed_todo: Todo = attempt rename_todo(
        read_copy.id,
        NewTitle {
            title: "Buy oat milk"
            version: viewed.version
        }
    )
    assert renamed_todo.version == 3
    assert renamed_todo.times_viewed == 1
}

test "a todo that isn't there is not found, whatever version is sent" {
    assert rename_todo(
        "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e",
        NewTitle {
            title: "Buy milk"
            version: 1
        }
    ) fails TodoNotFound
}
```

```jadpo check project=old-copy file=domains/planning/routes/todos.test.jadpo hidden
use planning/entities { Todo }
use planning/types { NewTitle, TodoView }
use planning/actions { add_todo }

test "the second rename from one read_copy answers 409" {
    var read_copy: Todo = add_todo("Buy milk")
    var first: Response = request {
        method: HttpMethod.put
        path: "/todos/{todo_id}/title"
        params: {
            todo_id: read_copy.id
        }
        input: NewTitle {
            title: "Buy oat milk"
            version: read_copy.version
        }
    }
    assert first.status == 200
    assert first.output == TodoView {
        id: read_copy.id
        title: "Buy oat milk"
        version: 2
    }
    var second: Response = request {
        method: HttpMethod.put
        path: "/todos/{todo_id}/title"
        params: {
            todo_id: read_copy.id
        }
        input: NewTitle {
            title: "Buy soy milk"
            version: read_copy.version
        }
    }
    assert second.status == 409
    assert second.code == "todo_changed"
}
```

- **`RecordVersion` is kept by Jadpo.** It is 1 when the record is
  created, and one more after every change Jadpo makes to it, in that
  change's own statement: an update, a patch, a transition, a counter, a
  backfill and an erasure. Code never sets it, and an entity has at most
  one ([`data.record_version_invalid`](../errors/data.record_version_invalid.md)).
- **The client keeps the version it read.** An `Output` picks it, so the
  client gets it with the record, and sends it back in the body of its
  change, in an `Input` field typed `Todo.version`.
- **`expected_version:`** on an update, a transition or a delete, by `id`
  or of a loaded record, lets the write go ahead only while the stored
  version is that one. It is checked in the write's own statement, so two
  changes made from one copy can't both win. Another version is the
  conflict the write maps under `Todo.version` in `conflict:`, a 409, with
  no catch-all; a record that isn't there is still its not-found failure.
  An entity without a version has nothing to expect
  ([`data.expected_version_unversioned`](../errors/data.expected_version_unversioned.md)).
- **Only where you ask.** A write without `expected_version:` changes the
  record whatever version it holds, as a counter, a job or an import
  should. Only the writes a person makes from a copy say which one they
  saw: above, the counter commits from any copy, and moves the version on.
- **In the body, not a header.** Jadpo sends no `ETag` and reads no
  `If-Match` ([Conditional headers](07-http.md#conditional-headers)), so
  the version is a field like any other, in OpenAPI, the API record and a
  route test.
- **A stale version beside a broken rule.** A rule across the entity's
  fields that the change's own values break
  ([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields))
  is refused before anything is sent, whatever version the copy was
  made from, since the change is wrong from any copy. A rule checked in
  the statement, against fields the change leaves as stored, comes after
  the version: those stored values may be the ones someone else saved,
  so the client reads the record again first.

```jadpo check project=old-copy-rules file=app.jadpo hidden
application {}
```

```jadpo check project=old-copy-rules file=domains/stays/types/moment.jadpo hidden
/// A moment a booking starts or ends.
type Moment = Instant {}
```

```jadpo check project=old-copy-rules file=domains/stays/failures/booking_backwards.jadpo hidden
/// The booking would end before it starts.
type BookingBackwards = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=old-copy-rules file=domains/stays/failures/booking_changed.jadpo hidden
/// Someone changed the booking since this copy was read.
type BookingChanged = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=old-copy-rules file=domains/stays/entities/booking.jadpo hidden migrate=initial
use stays/types { Moment }

/// A room booked from one moment to another.
entity Booking {
    id: Uuid
    starts: Moment
    ends: Moment
    version: RecordVersion

    rule ends_after_start: ends > starts

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=old-copy-rules file=domains/stays/actions/rebook.jadpo hidden
use stays/entities { Booking, BookingNotFound }
use stays/types { Moment }
use stays/failures { BookingBackwards, BookingChanged }

/// Moves a booking to new times, from the copy at `version`.
action rebook(
    booking_id: Booking.id,
    starts: Moment,
    ends: Moment,
    version: Booking.version
) fails BookingNotFound, BookingBackwards, BookingChanged -> Booking {
    return attempt Booking.update(booking_id) {
        expected_version: version
        set: {
            starts: starts
            ends: ends
        }
        conflict: {
            Booking.ends_after_start: BookingBackwards
            Booking.version: BookingChanged
        }
    }
}
```

```jadpo check project=old-copy-rules file=domains/stays/actions/move_end.jadpo hidden
use stays/entities { Booking, BookingNotFound }
use stays/types { Moment }
use stays/failures { BookingBackwards, BookingChanged }

/// Moves a booking's end, leaving its start as it is stored.
action move_end(
    booking_id: Booking.id,
    ends: Moment,
    version: Booking.version
) fails BookingNotFound, BookingBackwards, BookingChanged -> Booking {
    return attempt Booking.update(booking_id) {
        expected_version: version
        set: {
            ends: ends
        }
        conflict: {
            Booking.ends_after_start: BookingBackwards
            Booking.version: BookingChanged
        }
    }
}
```

```jadpo check project=old-copy-rules file=domains/stays/actions/rebook.test.jadpo hidden
use stays/entities { Booking }
use stays/failures { BookingBackwards, BookingChanged }
use stays/actions { move_end }

test "a rule the change's own times break comes before a stale version" {
    var opened: Booking = make.Booking {
        starts: "2026-03-02T09:00:00Z"
        ends: "2026-03-02T10:00:00Z"
    }
    var rebooked: Booking = attempt move_end(opened.id, "2026-03-02T11:00:00Z", opened.version)
    assert rebooked.version == 2
    assert rebook(
        opened.id,
        "2026-03-02T12:00:00Z",
        "2026-03-02T08:00:00Z",
        opened.version
    ) fails BookingBackwards
    assert rebook(
        opened.id,
        "2026-03-02T12:00:00Z",
        "2026-03-02T13:00:00Z",
        opened.version
    ) fails BookingChanged
}

test "a rule checked against the stored start comes after a stale version" {
    var opened: Booking = make.Booking {
        starts: "2026-03-02T09:00:00Z"
        ends: "2026-03-02T10:00:00Z"
    }
    var rebooked: Booking = attempt rebook(
        opened.id,
        "2026-03-02T09:30:00Z",
        "2026-03-02T10:00:00Z",
        opened.version
    )
    assert rebooked.version == 2
    assert move_end(opened.id, "2026-03-02T09:15:00Z", opened.version) fails BookingChanged
    assert move_end(opened.id, "2026-03-02T09:15:00Z", rebooked.version) fails BookingBackwards
}
```

- **In Redis it is the record's revision**, which Jadpo keeps on every
  record there ([Reading and writing entities in Redis](#reading-and-writing-entities-in-redis)):
  it moves on once each time an action that changed the record commits,
  however many writes the action made to it, and a write with
  `expected_version:` is held to the revision it saw when its action
  commits.

```jadpo check project=old-copy-redis file=app.jadpo hidden
application {
    connections: {
        drafts: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
```

```jadpo check project=old-copy-redis file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=old-copy-redis file=domains/writing/types/draft_text.jadpo hidden
/// What a draft says.
type DraftText = Text {
    max_length: 2000
}
```

```jadpo check project=old-copy-redis file=domains/writing/types/times_saved.jadpo hidden
/// How many times a draft was saved.
type TimesSaved = Int {
    min: 0
}
```

```jadpo check project=old-copy-redis file=domains/writing/entities/draft.jadpo hidden
use writing/types { DraftText, TimesSaved }

/// A draft someone is writing, kept a day after it last changed.
entity Draft {
    id: Uuid
    text: DraftText
    times_saved: TimesSaved
    version: RecordVersion

    store: drafts
    expires_after: 1d

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=old-copy-redis file=domains/writing/failures/draft_changed.jadpo hidden
/// Someone saved the draft since this read_copy was read.
type DraftChanged = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=old-copy-redis file=domains/writing/actions/save_draft.jadpo hidden
use writing/entities { Draft, DraftNotFound }
use writing/failures { DraftChanged }

/// TimesSaved a draft's text from the read_copy at `version`.
action save_draft(
    draft_id: Draft.id,
    draft_words: Draft.text,
    version: Draft.version
) fails DraftNotFound, DraftChanged -> Draft {
    return attempt Draft.update(draft_id) {
        expected_version: version
        set: {
            text: draft_words
        }
        conflict: {
            Draft.version: DraftChanged
        }
    }
}
```

```jadpo check project=old-copy-redis file=domains/writing/actions/count_save.jadpo hidden
use writing/entities { Draft, DraftNotFound }
use writing/types { TimesSaved }

/// Counts a save, whatever version the draft is at.
action count_save(draft_id: Draft.id) fails DraftNotFound -> Draft {
    return attempt Draft.update(draft_id) {
        set: {
            times_saved: TimesSaved(Draft.times_saved + 1)
        }
    }
}
```

```jadpo check project=old-copy-redis file=domains/writing/actions/start_draft.jadpo hidden
use writing/entities { Draft }

/// Starts a draft.
action start_draft(draft_words: Draft.text) -> Draft {
    return Draft.create {
        set: {
            text: draft_words
            times_saved: 0
        }
    }
}
```

```jadpo check project=old-copy-redis file=domains/writing/actions/save_draft.test.jadpo hidden
use writing/entities { Draft }
use writing/failures { DraftChanged }
use writing/actions { count_save, start_draft }

test "two times_saved from one read_copy of a draft in Redis end in one DraftChanged" {
    var read_copy: Draft = start_draft("Dear Sam")
    assert read_copy.version == 1
    var saved: Draft = attempt save_draft(read_copy.id, "Dear Sam,", read_copy.version)
    assert saved.version == 2
    assert save_draft(read_copy.id, "Hello Sam", read_copy.version) fails DraftChanged
    var counted_draft: Draft = attempt count_save(read_copy.id)
    assert counted_draft.times_saved == 1
    assert counted_draft.version == 3
    var kept: Draft = attempt Draft.get(read_copy.id)
    assert kept.text == "Dear Sam,"
    assert kept.version == 3
}
```

## An import that skips duplicates
<!-- topic: an-import-that-skips-duplicates -->

An import often has to skip a record that is already there and carry on with
the rest. Put the create in an action of its own, and have the import call
it with `match`.

Here contacts come over from an old system, and two contacts never share
an email:

```jadpo check project=skipping-duplicates file=app.jadpo hidden
application {}
```

```jadpo check project=skipping-duplicates file=domains/contacts/types/contact_name.jadpo hidden
/// What a contact is called.
type ContactName = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=skipping-duplicates file=domains/contacts/entities/contact.jadpo migrate=initial
use contacts/types { ContactName }

/// Someone in the address book. Two contacts never share an email.
entity Contact {
    id: Uuid
    name: ContactName
    email: Email {
        unique: true
    }
}
```

```jadpo check project=skipping-duplicates file=domains/contacts/failures/email_taken.jadpo hidden
/// Another contact has this email.
type EmailTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=skipping-duplicates file=domains/contacts/types/contact_row.jadpo hidden
use contacts/entities { Contact }

/// One contact from an old system's export.
type ContactRow = Input {
    pick: [Contact.name, Contact.email]
}
```

```jadpo check project=skipping-duplicates file=domains/contacts/types/contact_import.jadpo hidden
use contacts/types { ContactRow }

/// Contacts brought over from an old system, up to 500 at a time.
type ContactImport = Input {
    contacts: List<ContactRow> {
        max_length: 500
    }
}
```

```jadpo check project=skipping-duplicates file=domains/contacts/types/import_counts.jadpo hidden
/// How many contacts an import added, and how many it skipped.
type ImportCounts = Output {
    imported: Int
    skipped: Int
}
```

`add_contact` makes one contact and fails with `EmailTaken` when the email
is there:

```jadpo check project=skipping-duplicates file=domains/contacts/actions/add_contact.jadpo
use contacts/entities { Contact }
use contacts/types { ContactRow }
use contacts/failures { EmailTaken }

/// Adds one contact, failing if its email is taken.
action add_contact(row: ContactRow) fails EmailTaken -> Contact {
    return attempt Contact.create {
        set: {
            name: row.name
            email: row.email
        }
        conflict: {
            Contact.email: EmailTaken
        }
    }
}
```

The import calls it for each row, and counts what each call gave:

```jadpo check project=skipping-duplicates file=domains/contacts/actions/import_contacts.jadpo
use contacts/types { ContactImport, ImportCounts }
use contacts/failures { EmailTaken }
use contacts/actions { add_contact }

/// Adds each contact whose email isn't taken yet, and skips the rest,
/// including a second row with an email the import already added.
action import_contacts(input: ContactImport) -> ImportCounts {
    var mut imported: Int = 0
    var mut skipped: Int = 0
    for row in input.contacts {
        match add_contact(row) {
            success -> {
                imported = imported + 1
            }
            EmailTaken -> {
                skipped = skipped + 1
            }
        }
    }
    return ImportCounts {
        imported: imported
        skipped: skipped
    }
}
```

| Line | What it does |
|---|---|
| `var mut imported: Int = 0` | A count that starts at 0. `mut` lets the loop change it. |
| `for row in input.contacts {` | Repeats what follows for each contact in the import. |
| `match add_contact(row) {` | Calls the action, and chooses a branch by what it gave. |
| `success -> {` | The contact was added, so `imported` goes up by one. |
| `EmailTaken -> {` | The email was there already, so `skipped` goes up and the loop carries on. |

Each call can fail on its own: a refused create is undone, and the import
carries on
([A failed action inside another](#a-failed-action-inside-another)). A row
whose email an earlier row of the same import added is skipped too, since
that contact is there by then.

The create needs its own action because `match` handles a call's failures,
and a write isn't a call. A `match` around the create itself is
`failure.attempt_required`, whose next step says the same.

```jadpo check project=skipping-duplicates file=domains/contacts/actions/import_contacts.test.jadpo
use contacts/entities { Contact }
use contacts/types { ContactImport, ContactRow, ImportCounts }
use contacts/actions { add_contact }

test "an import skips an email already there, and a repeat of its own" {
    var ada: Contact = attempt add_contact(
        ContactRow {
            name: "Ada"
            email: "ada@example.com"
        }
    )
    var counts: ImportCounts = import_contacts(
        ContactImport {
            contacts: [
                ContactRow {
                    name: "Ada Lovelace"
                    email: "ada@example.com"
                },
                ContactRow {
                    name: "Bo"
                    email: "bo@example.com"
                },
                ContactRow {
                    name: "Bo again"
                    email: "bo@example.com"
                }
            ]
        }
    )
    assert counts == ImportCounts {
        imported: 1
        skipped: 2
    }
    var kept: Contact = attempt Contact.get(ada.id)
    assert kept.name == "Ada"
}
```

`attempt add_contact(row)` in the loop would pass `EmailTaken` on instead,
ending the import and undoing every contact it had added.

## All-or-nothing actions and concurrent changes
<!-- topic: all-or-nothing-actions-and-concurrent-changes -->

Every action is all-or-nothing
([Functions and actions](03-logic.md#functions-and-actions)): its writes,
and those of the public actions it calls, commit together or not at all.
You write nothing for this.

Two requests may change one record at the same time. When an action writes to
a record it loaded earlier, Jadpo checks that nobody changed the record in
between. If someone did, Jadpo undoes what this attempt did and runs the
whole action again, with fresh reads and a fresh `clock.now`:

```text
request A: loads todo 7                 request B: loads todo 7
request A: updates todo 7, commits
                                        request B: updates todo 7: changed since loaded
                                        request B: runs again, loads the new todo 7, updates
```

Running it again is safe because an action's outside call comes before its
writes and carries an idempotency key, a value that lets the provider
recognise a repeat. So a rerun repeats the call harmlessly
([External services](11-integrations.md)). There are two exceptions:

- **A changing call with no key.** Once it has gone out, the action isn't
  run again. It stops as `outcome_unknown`, for an operator to look at,
  since sending it again could act twice (see "Parked, never sent again
  blindly" in
  [How every outside call is made safe](16-built-in-services.md#how-every-outside-call-is-made-safe)).
- **An action with several changing calls.** Once its record of the calls
  exists, a rerun replays the recorded calls and keeps the record's
  `clock.now` ([Several outside calls](#several-outside-calls), below).

An action runs three times at most, and not again once a second has passed
since the first attempt began. After that the request fails with
`unavailable`, and the client may try again. In a test, only the limit of
three applies.

This check covers one request. To catch someone saving from an old copy they
read in an earlier request, use `expected_version:`
([A change made from an old copy](#a-change-made-from-an-old-copy)).

### Isolation levels

An isolation level says how much of other requests' changes a transaction
sees. On PostgreSQL, an action that loads a record runs at repeatable read,
where the whole transaction sees one snapshot of the database. An action
that loads no record runs at read committed, where each statement sees what
was committed before it began
([Counters and other one-step updates](#counters-and-other-one-step-updates),
below).

At repeatable read, the snapshot is taken at the action's first
statement, and a record it loaded is the record as of then. An `update`
or `delete` of a row another transaction changed since then is
PostgreSQL's serialisation failure, which the driver reports as a
concurrent change.

The runtime then rolls the transaction back, throws away the attempt's
events, and runs the whole action again from its first line. Its reads
see the other transaction's change, and its new records get new
identities. The budget is three attempts.

A record handed to an action from outside its transaction, as when a test
passes in one an earlier action returned, is checked only for its row
still being there.


### Outside calls hold no transaction

No transaction is open while an action waits on a provider. What an
action reads before its outside call runs in a short read-only snapshot,
which closes before the call goes out. The transaction opens after the
call returns, and the action's writes and any later reads run in it.
Reads between two outside calls get a snapshot of their own.

A write to a record loaded before the call checks that its row is
unchanged since it was loaded, by comparing PostgreSQL's row version,
`xmin`. A change is a concurrent change like any other: the whole action
runs again, and the call repeats harmlessly under its idempotency key.

So a slow provider holds no database connection. The guarantee is still the
one repeatable read gives: every record the action writes is checked against
the copy it loaded.

This is done where every outside call goes through Jadpo's runtime
([How every outside call is made safe](16-built-in-services.md#how-every-outside-call-is-made-safe)):

- **Reads before a call are a snapshot.** An action's transaction still
  begins at its first store operation, at its isolation level. If the
  action has run only reads when a call goes out, that transaction is the
  snapshot. It reads the row versions of the records it loaded (one
  statement per table, `xmin` by `id`) and rolls back, before the call is
  sent. Once the action has written, a call is refused
  (`call_in_transaction`), so no transaction is ever open while a call is
  out. An action with no call keeps its one transaction.
- **The transaction after the call.** The next store operation begins a
  new transaction at the same level, in the same store. Reads after a call
  run in it. If another call comes before any write, those reads were a
  snapshot of their own, and it closes the same way.
- **The row version check.** An update, delete or transition of a row
  loaded in a snapshot that a call closed compares the row's version in
  the write's own `WHERE`. A successful write locks the row and checks it
  in one statement, once per transaction. When no row is changed, a
  `FOR NO KEY UPDATE` probe, run only on that failure, tells whether the
  row has a different version or is gone, which is a concurrent change.
  It runs before the usual refusals for policy, a field, a lifecycle
  condition or a missing row.
- **Nested actions and writes by `id`.** A failed nested action's
  savepoint restores only the version checks whose locks survive its
  rollback. A write by `id` is checked too when the action loaded that row
  before the call, as repeatable read checks any write to a row changed
  since the snapshot. A row is held to the version the action first
  loaded, so a row read again after the call, or in a second snapshot, is
  still checked against that first version.
- **A change reruns the action.** A concurrent change throws the attempt
  away and runs the action again, within the budget of three attempts. Its
  keyed calls take the same steps again, so each repeats under the key it
  was first sent with ([External services](11-integrations.md)). A change found
  at the commit of a route's or a delivery's held transaction does the
  same. A changing call without a key that went out stops the action as
  `outcome_unknown` instead. A reference to a record loaded before a call,
  deleted while the call was out, is a concurrent change too, so the
  rerun's fresh read finds the record gone.
- **A batch's items.** An item of a run whose `each:` action makes outside
  calls is a batch of its own
  ([How a run is kept](12-jobs-and-events.md#how-a-run-is-kept)). Its
  calls go out with no transaction open, as any action's do, and its
  writes and the run's position commit after them under these rules. A
  write placed before a later call is refused at compile time
  ([Several outside calls](#several-outside-calls), below).

### Passwords hold no snapshot

`crypto.hash_password` and `crypto.verify_password` take tens of
milliseconds, and longer when many people sign in at once. So they hold no
database connection when the action has only read so far. Its snapshot closes
before either one runs, as it does before an outside call:

- A write to a record loaded before the password checks its row version.
  A record changed or deleted meanwhile reruns the action, which checks
  the password again.
- A read after the password gets a new snapshot, so it can see changes
  the reads before it didn't.

Unlike an outside call, a password may come after a write. It then runs
inside the transaction, which stays open and keeps its connection, so
hash or check the password before the action's first write when you can.
The snapshot of any other store the action read stays open too, and a
later read of that store sees what the first one did.
A password inside an inline function, such as a `list.filter`'s, or in a
batch whose items make no outside calls keeps the connection too.

### Several outside calls

An action may make up to 8 changing calls, one after another
([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
For reads and writes this changes three things and keeps the rest:

- **Writes come after the last call.** The action's transaction opens only
  once its last outside call has returned; a write placed before a later
  call is a compile error naming the call it must follow. No transaction
  is open during any call, as above, and reads between two calls each get
  a snapshot of their own.
- **The runtime keeps its record apart from the action's transaction.**
  Each step is
  recorded before it is sent and its answer after, each in a short
  transaction of the runtime's own in the store the action writes; the
  record is deleted in the action's commit, so a committed action leaves
  none behind.
- **A rerun replays, with the record's time.** When a concurrent change
  reruns the action, recorded steps are replayed without being sent and
  `clock.now` is the time the record holds, not a fresh one; the reads are
  fresh. If a fresh read changes a request the action would send, the
  rerun stops as `diverged` before sending anything, held for an operator
  ([Background work](12-jobs-and-events.md)), rather than sending a
  different request under a used key.
  Database reads are never recorded, so this check is what keeps a rerun
  honest.

The writes still commit together after every call has answered. So a write
could be refused for good, by a unique rule or a restricted reference, after
a call has already taken effect. The compiler reports that, and names the
fixes: check with a read before the first call, record what happened and
finish in a subscriber, or undo it as another step
([Background work](12-jobs-and-events.md)).

### A write before a call

A write placed before a later outside call is
[`data.write_before_call`](../errors/data.write_before_call.md). It is
reported at the write and names the last call the write comes before, so
checked code never reaches the runtime's `call_in_transaction` refusal,
which stays as a second check. This is what counts:

- **What writes.** An entity's write; a session or key operation that
  changes one; starting a run (`batches.each` and the file helpers keep
  its row) or cancelling one; and calling an action or fixture that does
  any of these, itself or through an action it calls, since it joins the
  caller's transaction. `emit` writes nothing until the action commits,
  and `batches.status` only reads.
- **What calls.** A provider's operation, a store's `put` or `read`, and
  calling an action or fixture that makes one, itself or through an action
  it calls. A run's `each:` and `finished:` are the run's, never the
  action that starts it.
- **Each way through on its own.** A write on one way through an `if` or
  a `match` and a call on another never meet, and a `return`, `reject` or
  `propagate` ends its way; a loop's body counts as running more than
  once, so a write in it comes before a call after the loop or in its next
  turn.
- **Not declinable.** The order is never a judgement call
  ([Keeping code as it is, with a reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)):
  run as written, the call would be refused.

A bakery keeps the price sheet a supplier sends again, marking it
checked: the call first, then one write after it.

```jadpo check project=write-after-call file=app.jadpo hidden
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

```jadpo check project=write-after-call file=domains/bakery/types/sheet_text.jadpo hidden
/// A price sheet as a supplier sends it.
type SheetText = Text {
    min_length: 1
    max_length: 100000
}
```

```jadpo check project=write-after-call file=domains/bakery/failures/sheet_not_kept.jadpo hidden
/// The sheets store had no room for a sheet.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

```jadpo check project=write-after-call file=domains/bakery/entities/price_sheet.jadpo hidden
/// A supplier's price sheet, kept as it was sent, and whether it was
/// checked.
entity PriceSheet {
    id: Uuid
    sheet: File {
        store: sheets
        max_size: 5mb
        types: [FileType.csv]
    }
    checked: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=write-after-call file=domains/bakery/actions/recheck_prices.jadpo migrate=initial
use app { sheets }
use bakery/entities { PriceSheet }
use bakery/types { SheetText }
use bakery/failures { SheetNotKept }

/// Keeps the sheet a supplier sent again, then marks it checked: the
/// call first, the write after it.
action recheck_prices(
    price_sheet: PriceSheet,
    sheet_text: SheetText
) fails SheetNotKept -> PriceSheet {
    var sheet: File = attempt sheets.put(encoding.to_utf8(sheet_text), FileType.csv) {
        storage_full: SheetNotKept
    }
    return PriceSheet.update(price_sheet) {
        set: {
            sheet: sheet
            checked: true
        }
    }
}
```

`attempt sheets.put(...)` is the outside call, which stores the file. The
update comes after it, so it is allowed.

## Counters and other one-step updates
<!-- topic: counters-and-other-one-step-updates -->

When a new value depends only on the stored one, the database can work it
out in one step, without the action loading the record first. A view counter
is the usual case:

```jadpo check project=counter file=video.jadpo hidden
type ViewCount = Int {
    min: 0
}

entity Video {
    id: Uuid
    view_count: ViewCount
    last_viewed_at: Instant?
}
```

```jadpo check project=counter file=view_video.jadpo
action view_video(video_id: Video.id) fails VideoNotFound -> Video {
    return attempt Video.update(video_id) {
        set: {
            view_count: ViewCount(Video.view_count + 1)
            last_viewed_at: clock.now
        }
    }
}
```

| Line | What it does |
|---|---|
| `return attempt Video.update(video_id) {` | Takes the record's `id` instead of a loaded record. It fails with `VideoNotFound` when there is none. |
| `view_count: ViewCount(Video.view_count + 1)` | Adds 1 to the count stored at the moment of the write, so no view is ever lost. |
| `last_viewed_at: clock.now` | Sets the time of the last view. |

`Video.view_count`, with a capital, is the stored value. `video.view_count`
would be the copy loaded earlier. The values may use only parameters,
constants ([Constants](03-logic.md#constants)), `clock.now` and the record's
stored fields.

The statement is `UPDATE "video" SET "view_count" = ("view_count" + $1), ...`,
and no row is `VideoNotFound`. A count or a sum of other records that
only their writes change needs no counter at all: the runtime keeps it
([Totals the runtime keeps](05-data.md#totals-the-runtime-keeps)).

Only `+` and `-` work on a stored field, since they give the same result in
SQL as in Jadpo (`+` joining text is written `||`). Anything else needs the
record loaded first. The result must also fit its type:

- **When it always fits,** nothing more is needed. `ViewCount(...)` here is
  at least 0, since a count of at least 0 plus 1 is.
- **When it might not,** say which failure each rule gives, and the statement
  checks them
  ([A one-step update that refuses](#a-one-step-update-that-refuses)).

Both sides must be of one kind, though a whole number may be added to a
decimal. An `Instant` moved by a `Duration`, which SQL keeps in columns of
two types, is `data.update_by_id_value`.

- **Money** adds and subtracts its minor units, where both amounts'
  types fix one currency, which the stored amount keeps
  (`SET "total_amount" = ...`). Past 2^53 - 1 minor units either side,
  the most an amount holds, the statement fails, as working the amount
  out in code is overflow
  ([Money in a translated message](19-standard-library.md#money-in-a-translated-message)).
  Where only the running program knows a currency, `+` can fail with
  `currency_mismatch`, which needs the record loaded.
- **A value kept in several columns, or whole as its JSON,** may be
  copied from another stored field, column by column or as its JSON
  ([Structured values](05-data.md#structured-values)). The database
  works nothing else out from one.

A decimal added to a stored field may not have more decimal places than
the field's `scale`, since PostgreSQL would round the sum its own way
(half away from zero) rather than Jadpo's. A literal counts by its own
places and any other value by its type's `scale`. A value whose type sets
no `scale` is refused (`data.stored_decimal_scale`).

### A one-step update that refuses

Taking stock could leave less than none, which `Stock` doesn't allow. So the
update says which failure to give when that rule is broken, in a block after
the value
([Construction failures by rule](02-values-and-types.md#construction-failures-by-rule)):

```jadpo check project=refusing file=app.jadpo hidden
application {}
```

```jadpo check project=refusing file=domains/shop/types/stock.jadpo hidden
/// How many of a product are on the shelves.
type Stock = Int {
    min: 0
}
```

```jadpo check project=refusing file=domains/shop/entities/product.jadpo hidden
use shop/types { Stock }

/// A product on sale.
entity Product {
    id: Uuid
    stock: Stock

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=refusing file=domains/shop/failures/out_of_stock.jadpo
/// There isn't enough stock to fill the order.
type OutOfStock = Failure {
    kind: FailureKind.conflict
    message: "There isn't enough stock."
}
```

```jadpo check project=refusing file=domains/shop/actions/take_stock.jadpo migrate=initial
use shop/entities { Product, ProductNotFound }
use shop/types { Stock }
use shop/failures { OutOfStock }

/// Takes what was ordered from a product's stock, in one step.
action take_stock(
    product_id: Product.id,
    ordered: Stock
) fails ProductNotFound, OutOfStock -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: Stock(Product.stock - ordered) {
                min: OutOfStock
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `stock: Stock(Product.stock - ordered) {` | Takes the order from the stock stored now. |
| `min: OutOfStock` | When the result would be below `Stock`'s minimum, changes nothing and fails with `OutOfStock`. |

The database checks the rule in the statement that works the value out. If
no row is updated, the product isn't there or the rule refused it:

```sql
UPDATE "product"
SET "stock" = ("stock" - $1)
WHERE "id" = $2
  AND ("stock" - $1) >= 0
  ...
```

When it changes no row, the runtime asks once more which it was,
`SELECT ("stock" - $2) >= 0 FROM "product" WHERE "id" = $1`: no row is
`ProductNotFound`, and a row whose rule doesn't hold is `OutOfStock`.
`jadpo sql take_stock` shows both statements. The update stays one step,
and the action loads no record, so it runs at read committed
([Which isolation level an action runs at](#which-isolation-level-an-action-runs-at)).
Two buyers taking the last one at once never rerun each other: the second
waits for the first's lock, finds none left and fails with `OutOfStock`.
A row that changed between the two statements so that every rule holds,
restocked meanwhile, runs the action again, as any concurrent change
does.

These tests run on PostgreSQL:

```jadpo check project=refusing file=domains/shop/actions/take_stock.test.jadpo
use shop/entities { Product, ProductNotFound }
use shop/failures { OutOfStock }

test "stock is taken down to none, and never below" {
    var product: Product = make.Product {
        stock: 3
    }
    var left: Product = attempt take_stock(product.id, 2)
    assert left.stock == 1
    assert take_stock(product.id, 2) fails OutOfStock
    var emptied: Product = attempt take_stock(product.id, 1)
    assert emptied.stock == 0
}

test "a product that isn't there is not found, not out of stock" {
    assert take_stock("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e", 1) fails ProductNotFound
}
```

- **Each arm names a `conflict` failure,** since what refuses the update
  is the value stored, not the request
  ([Turning one failure into another](04-failures.md#turning-one-failure-into-another)).
  `invalid:` covers every rule without an arm of its own, and the write
  fails with each failure the arms name, so `fails` lists them.
- **The database checks `min` and `max`** of a number, of an amount of
  money in its minor units and of a duration, and **`min_length` and
  `max_length` of text**, which it counts in characters as Jadpo does. A
  rule it can't check as Jadpo does, a `pattern` or a `format`, is
  `data.stored_value_unproven`, as is a rule no arm maps.
- **An arm for a rule that can't break** is `failure.rule_cannot_break`,
  as on any construction.
- **A rule across the entity's fields** is checked the same way when an
  update by `id` leaves a field it reads as stored, or works one out:
  its condition joins the `WHERE`, each field the update sets replaced
  by its new value, and the probe asks it after the others, in the order
  the entity names its rules, a guarded transition's `when:` first. Its arm is
  in the write's `conflict:` block, keyed by the rule
  ([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)).
- **A total's bound** refuses a write to the records it counts in its
  statement too: the database moves the total as the statement adds,
  changes or removes them, and the check holding its bound refuses the
  statement that would pass it, the second of two racing writes waiting
  for the first. Its arm is in the write's `conflict:` block, keyed by
  the total, `Appeal.pledged: TargetReached`
  ([Totals the runtime keeps](05-data.md#totals-the-runtime-keeps)).

### Which isolation level an action runs at

You don't choose an action's isolation level. The compiler works it out from
what the action does.

An action that loads no record, neither itself nor through any action it
calls, runs at PostgreSQL's read committed level. Of two requests counting
the same row at once, the second waits for the first, adds to its count
and commits, and neither reruns.

An action that loads a record runs at repeatable read
([Isolation levels](#isolation-levels)). So a counter racing another
request on a row it loaded reruns the action, as any concurrent change
does.

An action loads a record when it:

- reads one: `get`, or a query, with what it includes;
- is handed one: a parameter whose type holds a record, such as
  `video: Video`, or a list or object holding one;
- writes one back: an `update`, `delete` or transition of a record, rather
  than of its `id`;
- runs a transition whose `when:` can refuse a visible record, since
  telling that refusal from a missing record takes a second statement,
  which must see the first one's snapshot;
- erases a person with `User.erase`, whose statement reaches every
  record of theirs, so a record added since its snapshot must rerun or
  fail it rather than be left behind
  ([Erasure](15-personal-data.md#erasure)).

A create, and an update, delete or other transition by `id`, counters
and updates that refuse among them, loads nothing: the store checks a
reference a create sets in the same statement, and a refused update asks
afresh which rule refused it. Calling a function never loads a record.

An action that writes a store counts only the records it loads in that
store, itself or through the actions it calls. A record of another store
is read outside its transaction
([One store per action](#one-store-per-action)), where no isolation level
of the transaction holds it. An action that writes no store counts every
record it loads.

`jadpo check` decides each action and fixture from these and the actions
and fixtures it calls. It writes the level into the manifest as
`isolation` (`read_committed` or `repeatable_read`), and the runtime
begins the transaction at it (`BEGIN ISOLATION LEVEL READ COMMITTED` or
`REPEATABLE READ`). An action another action calls joins that action's
transaction at its level, which already counts what the callee does. Each
action a test calls begins its own.

What a `GET` runs, a query or an
[action that only reads](07-http.md#a-get-that-runs-an-action), begins its
transaction at the same levels with `READ ONLY` added, so PostgreSQL refuses a
write there too.

So `view_video` above runs at read committed. Two requests counting one
video at once both commit at their first attempt, the second waiting for
the first's lock and adding to its count. A counter in an action that
read the video first still reruns the second.

What runs outside an action, such as a read a test makes itself,
migrations and purge, runs at repeatable read.

## Reading in a loop
<!-- topic: reading-in-a-loop -->

A query or `Todo.get` inside a `for` loop is a compile error, because it
would read once per item. Read the whole set with one query using `in`
instead:

```jadpo check project=by-ids file=planning.jadpo hidden
type UserName = Text {
    max_length: 80
}

type ProjectName = Text {
    max_length: 80
}

type TodoTitle = Text {
    max_length: 200
}

type TodoStatus = Enum {
    open
    waiting
    done
}

entity User {
    id: Uuid
    name: UserName
}

entity Project {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    name: ProjectName
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.cascade
    }
    project_id: Project.id? {
        on_delete: OnDelete.cleared
    }
    title: TodoTitle
    status: TodoStatus
    due_at: Instant?
    created_at: Instant {
        generated: Generated.on_create
    }
}

type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status]
}

type UserView = Output {
    pick: [User.id, User.name]
}
```

```jadpo check project=by-ids file=todos_by_ids.jadpo
// domains/planning/queries/todos_by_ids.jadpo
query todos_by_ids(todo_ids: List<Todo.id>) -> List<TodoView> {
    from: Todo
    where: Todo.id in todo_ids
    order: [Todo.created_at asc]
    limit: 100
}
```

`where: Todo.id in todo_ids` keeps each todo whose `id` is in the list, so
one read gets them all.

Writes inside a loop are allowed: the list is bounded, and every write
joins the action's transaction. A change to every record that matches is
a query with `limit: every` and a loop of writes
([Every record that matches](#every-record-that-matches)).

An outside call inside a loop isn't allowed ([Loops](03-logic.md#loops)).
A loop of calls is `batches.each`
([How a run is kept](12-jobs-and-events.md#how-a-run-is-kept)). A batch
that should keep its partial progress is a schedule or subscriber
handling one item per action.

## One store per action
<!-- topic: one-store-per-action -->

An action writes to at most one [store](05-data.md#stores), counting the
public actions it calls. It may read other stores, but those reads are
outside its transaction. A read that decides a write (a policy, lifecycle
or invariant check) must come from the store being written.

Across stores there are no joins, filters or ordering. An include reaches
another store only to fetch records by `id`.

Moving an entity to another store can break an action that never names
it, so the error names the cause:
[`store.action_spans_stores`](../errors/store.action_spans_stores.md)
points at the write or the call that brings in the second store.

Here a shop keeps its products in a database of their own, `catalogue`,
and an order copies the name of the product it is for:

```jadpo check project=second-store-read file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        catalogue: {
            driver: Driver.postgres
        }
    }
}
```

```jadpo check project=second-store-read file=domains/ordering/types/product_name.jadpo hidden
type ProductName = Text {
    max_length: 80
}
```

```jadpo check project=second-store-read file=domains/ordering/entities/product.jadpo hidden
use ordering/types { ProductName }

entity Product {
    id: Uuid
    name: ProductName

    store: catalogue

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=second-store-read file=domains/ordering/entities/order.jadpo hidden migrate=initial
use ordering/types { ProductName }

entity Order {
    id: Uuid
    product_name: ProductName

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=second-store-read file=domains/ordering/actions/order_product.jadpo
use ordering/entities { Order, Product, ProductNotFound }

action order_product(product_id: Product.id) fails ProductNotFound -> Order {
    var product: Product = attempt Product.get(product_id)
    return Order.create {
        set: {
            product_name: product.name
        }
    }
}
```

`Product.get` reads from `catalogue`, and `Order.create` writes to `main`.
That is allowed, because the action writes to only one store.

An action's transaction is in the store it writes, itself or through the
actions it calls. An action that writes no store has its transaction
where its events are kept, or else in the first store it reads.

So `order_product`'s transaction is in `main`, and its read of `Product`
runs in `catalogue`, in a read-only snapshot of its own. Each read of
another store in the action sees that store's one snapshot, which closes
when the action ends, before an outside call goes out
([Outside calls hold no transaction](#outside-calls-hold-no-transaction)),
or before a password when the action has written nothing yet
([Passwords hold no snapshot](#passwords-hold-no-snapshot)).

Nothing holds what was read there. A product renamed between the read
and the commit is not a concurrent change, and the order keeps the name
it read. A record read from another store doesn't count towards the
action's isolation level either
([Which isolation level an action runs at](#which-isolation-level-an-action-runs-at)):
`order_product` loads nothing in `main`, so it runs at read committed.

These tests run on PostgreSQL:

```jadpo check project=second-store-read file=domains/ordering/actions/order_product.test.jadpo
use ordering/entities { Order, Product, ProductNotFound }

test "an order copies the name of a product in the catalogue" {
    var product: Product = make.Product {
        name: "Teapot"
    }
    var order: Order = attempt order_product(product.id)
    assert order.product_name == "Teapot"
}

test "a product the catalogue doesn't hold is not found" {
    assert order_product("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e") fails ProductNotFound
}
```

## Where a read comes from
<!-- topic: where-a-read-comes-from -->

Reads inside an action, policy and authentication always read the store,
inside the action's transaction, so they are current.

A display read is a query a route runs directly to show data
([What a route runs](07-http.md#what-a-route-runs)). It may be served from
the cache its query file declares ([Caches](05-data.md#caches)), or, for a
query that reads one record by `id`, from its entity's record cache
([A record cache](05-data.md#a-record-cache)). A client still sees its own
writes: every write response carries a revision, and a
request carrying a revision newer than the cache skips it. The build lists
every query call with where it reads from.

| Call | Reads from |
|---|---|
| Inside an action, policy or authentication | the store, in the action's transaction |
| A route's display read, after this client wrote | the store |
| A route's display read, otherwise | the query's cache when declared, else its entity's record cache for one record by `id`, up to its `keep:` |

```jadpo fragment
route GET /todos {
    input: ListTodos
    output: Page<TodoView>
    run: todos_for_owner(current_principal.user_id, input)
}
```

This route runs a query directly, so it is a display read.

A request skips an entry read before the revision it carries, by its
`Jadpo-Revision` header or its cookie ([Write revisions](07-http.md#write-revisions)),
and keeps what it reads from the store for the requests after it.

## Reading and writing entities in Redis
<!-- topic: queries-on-entities-in-redis -->

An entity in a Redis store
([Entities in Redis](05-data.md#entities-in-redis)) is read and written
through the same queries and operations as any entity. Redis keeps no
indexes of its own, though. So you can find records only by the values Jadpo
keeps a key or a set for:

| Read or write | Allowed on a Redis entity |
|---|---|
| `get`, `create`, `update` and `delete` by `id` | Yes |
| An update by `id` adding to a stored whole number (`Counter.views + 1`) | Yes, worked out again against the stored record as the action commits |
| A lifecycle and its transitions | No: a compile error; `expires_after:` takes its place |
| A query whose `where:` is equality on `id` or a `unique:` field | Yes: one record, from the key Jadpo keeps per unique value |
| A query whose `where:` is equality on one field in `indexes:` | Yes: a page, in creation order, from the set Jadpo keeps per value; `count()` the same |
| Policy grants that are equality on the record's own fields | Yes, checked after reading |
| Joins, `include`, ranges (`<`, `>`), `in`, `or`, ordering by any other field, `matches`, `text.contains_ignoring_case`, grants beyond simple equality | No: `query.redis_unsupported` or `data.redis_unsupported`, naming the reason and PostgreSQL as the alternative |

Here a shop keeps each basket in Redis for a day after it last changed,
pages through the open ones and counts them by state:

```jadpo check project=redis-baskets file=app.jadpo hidden
application {
    connections: {
        baskets: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}
```

```jadpo check project=redis-baskets file=config.jadpo hidden
config {
    redis_url: RedisUrl
}
```

```jadpo check project=redis-baskets file=domains/shop/types/basket_state.jadpo hidden
/// Whether a basket is still being filled.
type BasketState = Enum {
    open
    paid
}
```

```jadpo check project=redis-baskets file=domains/shop/types/item_count.jadpo hidden
/// How many items a basket holds.
type ItemCount = Int {
    min: 0
}
```

```jadpo check project=redis-baskets file=domains/shop/types/basket_tally.jadpo hidden
/// How many baskets are in one state.
type BasketTally = Output {
    baskets: Int
}
```

```jadpo check project=redis-baskets file=domains/shop/entities/basket.jadpo hidden
use shop/types { BasketState, ItemCount }

/// A shopper's basket, kept a day after it last changed.
entity Basket {
    id: Uuid
    state: BasketState
    items: ItemCount

    store: baskets
    expires_after: 1d

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
    indexes: {
        by_state: [state]
    }
}
```

```jadpo check project=redis-baskets file=domains/shop/queries/open_baskets.jadpo
use shop/entities { Basket }
use shop/types { BasketState }

/// The open baskets, a page at a time, in the order they were made.
query open_baskets(after: PageCursor?) -> Page<Basket> {
    from: Basket
    where: Basket.state == BasketState.open
    page: {
        size: 2
        after: after
    }
}
```

```jadpo check project=redis-baskets file=domains/shop/queries/baskets_in.jadpo
use shop/entities { Basket }
use shop/types { BasketState, BasketTally }

/// How many baskets are in `state`.
query baskets_in(state: BasketState) -> BasketTally {
    from: Basket
    where: Basket.state == state
    aggregate: {
        baskets: count()
    }
}
```

Both queries compare one field, `state`, with `==`, which works because the
entity lists it in `indexes:`. A page of a Redis entity needs no `order:`:
its records come in the order they were made.

```jadpo check project=redis-baskets file=domains/shop/actions/check_out.jadpo hidden
use shop/entities { Basket, BasketNotFound }
use shop/types { BasketState }

/// Pays for a basket.
action check_out(basket_id: Basket.id) fails BasketNotFound -> Basket {
    var basket: Basket = attempt Basket.get(basket_id)
    return Basket.update(basket) {
        set: {
            state: BasketState.paid
        }
    }
}
```

```jadpo check project=redis-baskets file=domains/shop/actions/check_out.test.jadpo
use shop/entities { Basket }
use shop/types { BasketState }
use shop/queries { baskets_in, open_baskets }

test "open baskets come a page at a time, and a paid one leaves them" {
    var breakfast: Basket = make.Basket {
        state: BasketState.open
        items: 1
    }
    var elevenses: Basket = make.Basket {
        state: BasketState.open
        items: 2
    }
    var supper: Basket = make.Basket {
        state: BasketState.open
        items: 3
    }
    var page: Page<Basket> = open_baskets(none)
    assert list.count(page.items) == 2
    var later_page: Page<Basket> = open_baskets(page.next)
    assert list.count(later_page.items) == 1
    assert later_page.next == none
    attempt check_out(breakfast.id)
    attempt check_out(elevenses.id)
    assert baskets_in(BasketState.open).baskets == 1
    assert baskets_in(BasketState.paid).baskets == 2
    assert open_baskets(none).items == [supper]
}
```

- **Expired records are hidden** from every read and update, as
  `visible:` hides records: a record past its `expires_after:` (counted
  from its last write) is not found, even in the moment before Redis
  removes it.
- **An action's writes commit together.** Each write is worked out where
  it is made, and a later read in the action sees it. As the action
  commits, Jadpo checks in one step that every record it read and wrote
  is still at the revision it read, and that every unique value it takes
  is free, then makes all its changes, or none.
- **Concurrent change** is checked through that revision: a write to a
  record loaded earlier fails as a concurrent change if the revision
  moved, and the action reruns as any action does. An update by `id` that
  loaded nothing is worked out again against the record as stored then,
  without a rerun; the record it gave back is the one it worked out.
- **Policy is applied in Jadpo's own code.** A record the caller may not
  read is not found, and a page leaves it out and fetches on, so a page
  is as full as policy allows.
- **One store per action** applies as everywhere: an action writing a Redis
  entity writes nothing in another store. Nor does it emit an event, keep
  a record of several changing calls or start a batch over a query of a
  Redis entity, each of which a database keeps beside the writes. A route
  running it keeps its `Idempotency-Key` in a database: the one `events:
  { store: }` names, else `main`.

## Reads across domains
<!-- topic: reads-across-domains -->

A query reads its own domain's entities only, and includes follow
references inside the domain. Another domain's data comes from its public
queries, called through that domain like its public actions. Reading a
list by ids keeps it to one query:

```jadpo fragment
var owners: List<OwnerView> = identity.users_by_ids(owner_ids)
```

`identity` is the other domain, and `users_by_ids` is its public query. It
takes the whole list of ids, so this is one read.

## What is built
<!-- topic: reads-and-writes-built -->

| Feature | Status |
|---|---|
| Everything else on this page | Built. |
| Where a read comes from | Built: a route's display read of a query with `cache:` comes from its cache, and one of a record by `id` from its entity's record cache, each skipped by a later revision ("Where a read comes from"). |
| Time buckets of an instant | Built: `temporal.bucket(F, every:)` as a group and as an operation, `query.bucket_invalid`, and its SQL forms, `date_bin` and, on a time-series entity, `time_bucket` ([A time bucket of an instant](#a-time-bucket-of-an-instant)). |
| Entities in Redis | Built: every read and write the table in "Reading and writing entities in Redis" allows, natively and on Workers. |
| A record's version (`RecordVersion`, `expected_version:`) | Built: a version kept in each change's statement and in Redis as the record's revision, and a change made from an old copy refused as the conflict mapped under the version, on PostgreSQL and Redis ([A change made from an old copy](#a-change-made-from-an-old-copy)). |

## Errors

Every error reads and writes can produce, each with an example that
triggers it and the compiler's actual output.

### Queries

- [`query.unknown_section`](../errors/query.unknown_section.md)
- [`query.repeated_section`](../errors/query.repeated_section.md)
- [`query.section_required`](../errors/query.section_required.md)
- [`query.section_unexpected`](../errors/query.section_unexpected.md)
- [`query.from_not_entity`](../errors/query.from_not_entity.md)
- [`query.other_domain`](../errors/query.other_domain.md)
- [`query.result_type`](../errors/query.result_type.md)
- [`query.result_field`](../errors/query.result_field.md)
- [`query.result_rule`](../errors/query.result_rule.md)
- [`query.geometry_field`](../errors/query.geometry_field.md)
### Conditions

- [`query.unknown_field`](../errors/query.unknown_field.md)
- [`query.condition_unsupported`](../errors/query.condition_unsupported.md)
- [`query.value_unsupported`](../errors/query.value_unsupported.md)
- [`query.optional_value`](../errors/query.optional_value.md)
- [`query.not_unique`](../errors/query.not_unique.md)
### Order, limits and pages

- [`query.order_direction`](../errors/query.order_direction.md)
- [`query.order_field`](../errors/query.order_field.md)
- [`query.limit_range`](../errors/query.limit_range.md)
- [`query.limit_unbounded`](../errors/query.limit_unbounded.md)
- [`query.every_unsupported`](../errors/query.every_unsupported.md)
- [`query.page_setting`](../errors/query.page_setting.md)
### Includes

- [`query.include_unknown`](../errors/query.include_unknown.md)
- [`query.include_result`](../errors/query.include_result.md)
- [`query.include_depth`](../errors/query.include_depth.md)
- [`query.include_hidden_unused`](../errors/query.include_hidden_unused.md)
### Groups and aggregates

- [`query.group_key`](../errors/query.group_key.md)
- [`query.aggregate_unknown`](../errors/query.aggregate_unknown.md)
- [`query.aggregate_argument`](../errors/query.aggregate_argument.md)
- [`query.aggregate_field`](../errors/query.aggregate_field.md)
### Entity operations

- [`data.read_in_loop`](../errors/data.read_in_loop.md)
- [`data.lifecycle_owned_field`](../errors/data.lifecycle_owned_field.md)
- [`data.lifecycle_hard_delete`](../errors/data.lifecycle_hard_delete.md)
- [`data.set_generated_field`](../errors/data.set_generated_field.md)
### Writes

A write that isn't an entity's is `data.write_not_entity`. A section a
write doesn't take (`missing:`, `where:`, `empty:`) is
`data.write_section_unexpected`, and an update with nothing to change is
`data.write_section_required`. A field given twice or unknown in `set:` is
`type.duplicate_field` or `type.unknown_field`, from
[Values and types](02-values-and-types.md). The conflict mappings are
below. A write placed before a later outside call is
`data.write_before_call`.

- [`data.write_before_call`](../errors/data.write_before_call.md)
- [`data.write_not_entity`](../errors/data.write_not_entity.md)
- [`data.write_section_unexpected`](../errors/data.write_section_unexpected.md)
- [`data.write_section_required`](../errors/data.write_section_required.md)
- [`data.update_by_id_value`](../errors/data.update_by_id_value.md)
- [`data.stored_value_outside_update`](../errors/data.stored_value_outside_update.md)
- [`data.stored_decimal_scale`](../errors/data.stored_decimal_scale.md)
- [`data.stored_value_unproven`](../errors/data.stored_value_unproven.md)
### Conflicts

- [`data.conflict_unmapped`](../errors/data.conflict_unmapped.md)
- [`data.conflict_unknown`](../errors/data.conflict_unknown.md)
- [`data.conflict_cannot_break`](../errors/data.conflict_cannot_break.md)
- [`data.expected_version_unversioned`](../errors/data.expected_version_unversioned.md)
### Patches

- [`data.patch_not_input`](../errors/data.patch_not_input.md)
- [`data.patch_field_unknown`](../errors/data.patch_field_unknown.md)
- [`data.patch_field_required`](../errors/data.patch_field_required.md)
- [`data.patch_overlap`](../errors/data.patch_overlap.md)
### Stores

- [`store.action_spans_stores`](../errors/store.action_spans_stores.md)
- [`query.redis_unsupported`](../errors/query.redis_unsupported.md)
