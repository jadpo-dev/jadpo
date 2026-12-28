---
title: Values and types
area: 2
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Values and types
<!-- topic: values-and-types -->

What kinds of value a Jadpo program works with, how you give a value a
meaning in your business, and when one type can stand in for another.

The idea behind all of it: **how a value is stored is not what it means**. An
email address and a username are both text underneath, and an order ID and a
customer ID are both UUIDs, but Jadpo treats them as different types. A value
becomes a type only by being checked against that type's rules, and the
compiler never converts between types without being asked.

## Built-in types
<!-- topic: built-in-types -->

Jadpo comes with its types built in. You use them without declaring or
importing anything, and you can't reuse their names for your own types. There
are three groups: the six representation types, the standard types, and a few
types the language's own features need.

### Representation types

The representation types say how a value is held: as a number, as text, as
bytes. You build your own types from them. Here is one
in use. Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=built-in-types
type TodoTitle = Text {
    max_length: 200
}

test "a title is text up to its limit" {
    var title: TodoTitle = "Buy flour"
    assert title == "Buy flour"
}
```

`type TodoTitle = Text` declares a type of your own, built on the built-in
`Text`, and `max_length: 200` is the rule its values follow. The test makes
one, and the text is checked against the rule as the file is compiled.

The six representation types are:

| Type | What it holds |
|---|---|
| `Bool` | `true` or `false` |
| `Int` | An exact 64-bit integer |
| `Decimal` | An exact decimal with a required `scale`, the number of decimal places it keeps |
| `Text` | Unicode text |
| `Bytes` | A sequence of bytes |
| `Uuid` | A universally unique identifier |

There is no `Float`. Arithmetic on `Decimal` is exact, and its other
operations are under `decimal.` ([Numbers](19-standard-library.md#numbers)).

#### Numbers in JSON

An `Int` is a JSON number, `{"open": 3}`, whether it is a type's field, a
route's input or a count a query worked out. The one exception is a type
whose declared `min:` or `max:` goes past JavaScript's safe integers,
2^53 - 1 either side of zero: it is sent as a string, `"9007199254740993"`,
so a JavaScript client, which reads every JSON number as a double, reads it
exactly. A `Decimal` is always a string, `"12.50"`, since a double can't
hold one exactly.

Jadpo writes an `Int` exactly however large it is, but a JavaScript client
rounds a bare `Int` past 2^53 - 1. So give a field that can hold numbers that
large a declared range, which makes it a string. OpenAPI gives an `Int` that
is a number as `integer`, with `format: int64` when a side has no bound.

An `Int` is read in the form Jadpo writes it. In a request's body and in
`json.read`'s text, an `Int` is accepted only as a JSON number, and one of
the large types only as a string. The other form, `{"open": "3"}`, is
refused as the wrong type, `type`, as any wrongly typed value is: a
route's input gets a 422 naming the field, and `json.read` gives
`mismatch`. So what a route accepts matches what its OpenAPI publishes.
A query string, a path and a header carry only text, so an `Int` there
is its digits, `?limit=3`. JSON Jadpo kept itself, such as a JSON-held
column, reads back in either form.

```jadpo check project=int-forms
/// How many of one cake a till's line orders.
type CakeCount = Int {
    min: 1
    max: 500
}

/// A till's takings in pence, past what a JavaScript number holds
/// exactly, so it is sent as a string.
type TakingsPence = Int {
    min: 0
    max: 9000000000000000000
}

/// One line of an order, as a till sends it.
type TillLine = Input {
    cakes: CakeCount
    takings: TakingsPence
}

type TillText = Text {}

type NotALine = Failure {
    kind: FailureKind.invalid_value
}

/// A line a till sent as JSON.
function till_line(sent: TillText) fails NotALine -> TillLine {
    return attempt json.read(sent, as: TillLine) {
        malformed: NotALine
        mismatch: NotALine
    }
}
```

```jadpo check project=int-forms file=main.test.jadpo
test "an Int is read in the form Jadpo writes it" {
    var line: TillLine = attempt till_line("{\"cakes\": 24, \"takings\": \"9007199254740993\"}")
    assert line.cakes == 24
    assert line.takings == 9007199254740993
    assert till_line("{\"cakes\": \"24\", \"takings\": \"9007199254740993\"}") fails NotALine
    assert till_line("{\"cakes\": 24, \"takings\": 9007199254740993}") fails NotALine
}
```

| Line | What it does |
|---|---|
| `max: 500` | Keeps `CakeCount` well inside what JavaScript holds, so it is a JSON number. |
| `max: 9000000000000000000` | Takes `TakingsPence` past it, so it is a JSON string. |
| `return attempt json.read(sent, as: TillLine) {` | Reads the text as a `TillLine`, checking every field. |
| `malformed: NotALine` | Is the failure when the text isn't JSON. |
| `mismatch: NotALine` | Is the failure when a field has the wrong type or breaks a rule. |

The test's last two lines each send one field in the other form, and both are
refused.

Text that arrives from outside, such as a request body, is put into Unicode's
NFC form as it is read, before its rules are checked. NFC writes each
character one way, so the same text always compares equal.

By default a `Uuid` accepts any UUID version and is kept in lowercase. The IDs
Jadpo generates for new records are version 7. A named type can fix the
version, which decides both what it accepts and what it generates:

```jadpo check project=q13-uuid-versions
entity Order {
    id: Uuid  // generated as version 7
}

type PartnerRef = Uuid {
    version: UuidVersion.v4  // accepts and generates only version 4
}
```

### Standard types

The standard types are one shared definition each of the things most apps
need: a postal address, an amount of money, a length, a point on the earth.
Each has one way to build it that checks its rules, one JSON shape and one
storage shape. Its fields are named, never positional: `Point { latitude: ...
longitude: ... }`.

Their names are global, like `Int`, so you never import one. Their
operations are grouped under a prefix such as `money.`, `units.` or
`temporal.`. [Standard types](https://jadpo.dev/docs/types) lists every one, from
A to Z and by group, each with its own page.

The money types have a few rules of their own. `Money` holds a whole number of
a currency's minor units, such as pence or cents, and its `Currency`. It never
holds a decimal number of pounds. A type built on `Money` takes `currency:`,
`rounding:`, and `min:` and `max:` in minor units. The `money.` operations
(`money.from_minor`, `money.minor`, `money.sum`, `money.allocate`) build
amounts and work them out. A named type for an amount in pounds:

```jadpo check project=money-type
type Sterling = Money {
    currency: Currency.gbp
    min: 0
    rounding: Rounding.half_even
}
```

- `currency: Currency.gbp` fixes the currency.
- `min: 0` refuses a negative amount.
- `rounding: Rounding.half_even` says how a part of a penny is rounded: to the
  nearest penny, and a half to the even one.

An amount in another currency doesn't compile where a `Sterling` is wanted.
Use `Int` for counts and sizes, and `Money` for amounts of money.
[Money and payments](19-standard-library.md#money-and-payments) has the rest.

#### What every standard type does

Every standard type meets the same contract, so one operation works across all
of them:

- **Construct and validate.** From its parts (`PostalCode(raw)`, or
  `money.from_minor` for `Money`), and from text with
  `text.parse(raw, as: T)`. Each failure is named by the rule it breaks, and
  `malformed` means the text isn't that type at all.
- **Show and write.** `text.format(value, locale:)` gives text for people, and
  `text.from(value)` gives the canonical text (E.164, ISO codes, ISO 8601)
  that `text.parse` reads back. A type with no single text form, such as
  `PostalAddress`, can't be asked for one.
- **Storage.** One shape: a column, or named columns for an object (`Money`'s
  two).
- **JSON.** One shape, read and written by `json.read`, `json.write` and every
  route.
- **Equality and order.** `==` works on every type; `<` and `sort_by` work
  where order means something (quantities of one kind, `Money` of one
  currency, times, `SemanticVersion`, `Percentage`).

A type that copies a standard type under another name is the error
`type.standard_exists`. For example, a `Booking` with only a start and an
end, each an `Instant`, is an `InstantRange`. When the copy is deliberate,
you can [decline the error](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)
with a reason. A declaration with the same name
as a standard type is `type.standard_clash`. Both are explained under
[Packages use the standard types](19-standard-library.md#packages-use-the-standard-types) and
[A release that adds a standard type](19-standard-library.md#a-release-that-adds-a-standard-type).

### What the standard types do

You write a sum of standard types as you would on paper, and it is checked as
strictly as a call.
Which operators work on which types is set by the
[standard operator table](19-standard-library.md#the-standard-operator-table).

A sum of lengths can mix units, and the result is a `Length`. Metres are
written `metre`, since `m` means minutes:

```jadpo check project=std-length
type Shelf = Length {}

/// A metre, 2.3 inches and 3 centimetres, then 20% of that: a `Length`.
function fifth_of(base: Shelf) -> Shelf {
    return Shelf((base + 2.3inch + 3cm) * 20%)
}
```

```jadpo check project=std-length file=main.test.jadpo
test "units mix within a kind" {
    assert fifth_of(Shelf(1metre)) == Shelf((1metre + 2.3inch + 3cm) * 20%)
}
```

`* 20%` takes a fifth of the sum, and `Shelf(...)` makes the result a `Shelf`
again.

Mix up a unit and the compiler says so. Here `1m` is one minute, a
`Duration`, which can't be added to a `Length`:

```jadpo check project=std-length-minutes expect=type.arithmetic_operand
type Shelf = Length {}

/// `m` is minutes, so this adds a `Duration` to a `Length`.
function mistaken(base: Shelf) -> Shelf {
    return Shelf((1m + 2.3inch + 3cm) * 20%)
}
```

```text output
error: A duration and a quantity can't be added: a `Duration` and a `Length` are different kinds
 --> main.jadpo:5:19
  |
5 |     return Shelf((1m + 2.3inch + 3cm) * 20%)
  |                   ^^^^^^^^^^^^ different kinds
  reason: `+` works within one kind of quantity, in any of its units; a `Duration` and a `Length` are different kinds, so the sum means nothing.
  next: Use values of one kind, or a product or quotient the table defines (agent)
  rule: type.arithmetic_operand
  help: https://jadpo.dev/docs/errors/type.arithmetic_operand

check failed: 1 error, 1 file
```

The operator table allows less on money. A percentage scales it: `price *
120%` adds 20% VAT. To share an amount out, use `money.split`, which loses no
penny: £10.00 three ways is £3.34, £3.33 and £3.33. Dividing, as in `price /
3`, is refused with `type.money_split`, which suggests `money.split` ([Money
operations](19-standard-library.md#money-operations)):

```jadpo check project=std-money
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}

type Payment = Money {}

/// A price with 20% VAT added.
function with_vat(price: CakePrice) -> CakePrice {
    return CakePrice(price * 120%)
}

/// A bill shared three ways, every penny to someone.
function shares(total: CakePrice) -> List<Payment> {
    return list.map(money.split(total, 3), share -> Payment(share))
}
```

```jadpo check project=std-money file=main.test.jadpo
test "VAT and sharing lose nothing" {
    var price: CakePrice = CakePrice(money.from_minor(1000, Currency.gbp))
    assert with_vat(price) == money.from_minor(1200, Currency.gbp)
    assert shares(price) == [
        Payment(money.from_minor(334, Currency.gbp)),
        Payment(money.from_minor(333, Currency.gbp)),
        Payment(money.from_minor(333, Currency.gbp))
    ]
}
```

`price * 120%` is the price and 20% of it. `money.split(total, 3)` gives a list
of three amounts, and `list.map` makes each one a `Payment`.

`price + 20%` could mean two things, so it is refused. Write `price * 120%`
instead:

```jadpo check project=std-money-percent expect=type.arithmetic_operand
type CakePrice = Money {
    currency: Currency.gbp
}

/// Twenty percent added to a price: ambiguous, so refused.
function more(price: CakePrice) -> CakePrice {
    return CakePrice(price + 20%)
}
```

```text output
error: `CakePrice` and a percentage can't be added: it could mean two things
 --> main.jadpo:7:22
  |
7 |     return CakePrice(price + 20%)
  |                      ^^^^^^^^^^^ an amount and a percentage
  reason: `price + 20%` could mean the amount raised by 20% of itself, or 20% of some other amount; the standard operator table refuses it rather than guess. A percentage scales money by `*`.
  next: Write `price * 120%`, or `price + price * 20%`, whichever is meant (agent)
  rule: type.arithmetic_operand
  help: https://jadpo.dev/docs/errors/type.arithmetic_operand

check failed: 1 error, 1 file
```

Adding two amounts whose types are in different currencies is a compile
error:

```jadpo check project=std-money-currency expect=type.arithmetic_operand
type CakePrice = Money {
    currency: Currency.gbp
}

type EuroPrice = Money {
    currency: Currency.eur
}

/// A cake in pounds and a delivery charged in euros.
function delivered(price: CakePrice, delivery: EuroPrice) -> CakePrice {
    return CakePrice(price + delivery)
}
```

```text output
error: `CakePrice` and `EuroPrice` can't be added: they're in different currencies
 --> main.jadpo:11:22
   |
11 |     return CakePrice(price + delivery)
   |                      ^^^^^^^^^^^^^^^^ GBP and EUR
  reason: `CakePrice` is in GBP and `EuroPrice` in EUR, as their types or the calls that made them fix; amounts are added only in one currency.
  next: Use two amounts in the same currency (agent)
  rule: type.arithmetic_operand
  help: https://jadpo.dev/docs/errors/type.arithmetic_operand

check failed: 1 error, 1 file
```

Dates, times and temperatures work the same way. A `CalendarDate` plus a
one-month `CalendarPeriod` stops at the last day of the month when the day
doesn't exist there. `Instant - Instant` gives a `Duration`. Subtracting one
temperature from another gives a `TemperatureDifference`:

```jadpo check project=std-time
type DeliveryDay = CalendarDate {}

type SeenAt = Instant {}

type Gap = Duration {}

/// A day a month on: the 31st of January gives the last day of February.
function month_on(day: DeliveryDay) -> DeliveryDay {
    return DeliveryDay(
        day + CalendarPeriod {
            years: 0
            months: 1
            days: 0
        }
    )
}

/// How long between two moments.
function between(start: SeenAt, end: SeenAt) -> Gap {
    return Gap(end - start)
}
```

```jadpo check project=std-time file=main.test.jadpo
test "calendar and clock arithmetic" {
    assert month_on(DeliveryDay("2026-01-31")) == DeliveryDay("2026-02-28")
    assert between(SeenAt("2026-10-25T09:00:00Z"), SeenAt("2026-10-25T11:30:00Z")) == Gap(150m)
    assert 25degC - 20degC == units.of(5, TemperatureDifferenceUnit.kelvin)
}
```

`day + CalendarPeriod { ... }` moves the date on by the years, months and days
given, here one month. `end - start` is the time between the two moments, and
`150m` in the test is 150 minutes.

### Other built-in types

These types belong to features of the language. Each row links the page
that covers the feature.

| Kind | Types | Notes |
|---|---|---|
| Containers | `List<T>`, `Set<T>`, `Map<K, V>` | Described below. |
| Translation | `PluralCount`, `TextDirection`, `TranslationReview` | `PluralCount` is a whole number that picks a message's plural form, used directly as a `Message` field; `TextDirection` is a locale's direction, `.left_to_right` or `.right_to_left`, which `locale.direction(value)` gives; `TranslationReview` is `.none` or `.required`, the `review:` of `translations:` in `application { }` ([What the compiler checks of translations](10-configuration-and-time.md#what-the-compiler-checks-of-translations)). |
| Data | `RecordVersion` | A record's version, a whole number from 1 that Jadpo keeps on an entity declaring a field of it and moves on with every change; an `Output` sends it as a JSON number and an `Input` field typed `Todo.version` takes it back ([A change made from an old copy](06-reads-and-writes.md#a-change-made-from-an-old-copy)). |
| WebSockets | `SocketId`, `SocketClose` | `SocketId` is a socket's own id, built on `Uuid` and holding a version 7 UUID no other socket has, which a `WEBSOCKET` route's `opened:` and `closed:` pass as `socket_id`; an entity keeps one as `SocketId?`, in a `uuid` column. `SocketClose` is how a socket ended, `code: Int` and `reason: Text`, which `closed:` passes as `close`; only the runtime builds one, and a test builds one to call that action directly ([When a socket opens and closes](07-http.md#when-a-socket-opens-and-closes)). |
| Files | `File`, `FileUpload`, `UploadSlot`, `FileContents` | A stored file (its key, name, size and type) as an entity field; the token of a finished upload in an `Input`; the signed address, or addresses for each part, an upload goes to; and what `store.read` returns, a file's bytes for passing on to a provider, which the format helpers do not accept ([Files](16-built-in-services.md#files)). |
| Batches | `BatchRun`, `BatchProgress`, `RowProblem`, `ImportSummary`, `ExportSummary`, `CsvFormat`, `TextEncoding` | A batch run, as the batch helpers return it and as an entity field can store it; its progress from `batches.status`; one bad row or failed item, without its value; what `finished:` receives after reading (or `batches.each`) and after writing, the latter holding the stored `File`; who a CSV is written for, `CsvFormat.spreadsheet` or `.standard`; and the legacy encoding a file a reader reads is in, such as `TextEncoding.windows_1252` ([Batches](12-jobs-and-events.md#batches), [A file in a legacy encoding](19-standard-library.md#a-file-in-a-legacy-encoding)). |
| Services | `SearchText`, `OAuthGrant`, `AnyObject` | What people type into a search box, 1 to 200 characters with no line breaks, tabs or other control characters, which a query's `matches` reads as words, quoted phrases and `-word` ([Search](16-built-in-services.md#search)); a connection's credential held for each owner record, `OAuthGrant { owner: ... }`, written only in a connection's `credential:` and never readable by code ([OAuth grants](11-integrations.md#oauth-grants)); and, only as a field of a provider package's object type an operation's `input:` takes, any of the app's own object types, sent in its JSON form (Postmark's template variables, Stripe's metadata; [Types](11-integrations.md#types)), anywhere else being [`type.any_object_outside_input`](../errors/type.any_object_outside_input.md). |
| Bases | `Object`, `Enum`, `Input`, `Output` | Used only after `=` in a `type` declaration. Other features add bases the same way: `Failure` ([Failures](04-failures.md)), `Event` ([Declaring an event](12-jobs-and-events.md#declaring-an-event)), `EmailMessage` ([Email](16-built-in-services.md#email)), `Document`, a template rendered to HTML or PDF ([Documents](16-built-in-services.md#documents)), and `Message`, a translated message whose fields are its placeholders ([Translations as messages](10-configuration-and-time.md#translations-as-messages)). |
| Decoding | `DecodeProblem` | `field: Text`, a field's path with list positions as numbers, and `rule: Text`; never the value. It is what a failure mapped from `json.read`'s `mismatch` receives in its `problem` field, and only the runtime builds one. |
| Nothing | `Unit` | What an action returns when it returns nothing. |

The batch types' fields, as [Batches](12-jobs-and-events.md#batches)
uses them:

| Type | Fields |
|---|---|
| `BatchRun` | `id: Uuid`; storable in an entity field, so an app can keep the run on its own import record |
| `BatchProgress` | `items_done: Int`, `estimated_total: Int?` (from the file's size or the query's count), `problems: Int` (so far), `state: BatchState` (`.running`, `.finished`, `.failed`, `.cancelled`) |
| `RowProblem` | `row: Int` (as a spreadsheet numbers it), `column: Text`, `rule: Text` (the rule's code, as a refused request's problems give it, [HTTP](07-http.md)); never the value |
| `ImportSummary` | `items: Int`, `items_with_problems: Int`, `problems: List<RowProblem>` |
| `ExportSummary` | The same three fields, and `file: File`, the file written |

The literals, values written straight into code, are `true` and `false`,
whole numbers (`25`, `-3`), decimals (`1.25`), strings (`"Hello"`, with
`\"`, `\\`, `\n`, `\r` and `\t` escapes) and `none`.

## Named types
<!-- topic: named-types -->

Most of a program's types are named types: a built-in representation, a name
that says what the value means, and the rules a valid value must follow.

```jadpo check project=shop
type Stock = Int {
    min: 0
}

type Quantity = Int {
    min: 1
    max: 1000
}

type ProductName = Text {
    min_length: 1
    max_length: 120
}

type OrderId = Uuid {}
```

- `Stock` is a whole number that is never below 0.
- `Quantity` is one from 1 to 1000.
- `ProductName` is text of 1 to 120 characters.
- `OrderId` is a `Uuid`.

`OrderId` has no rules, but it is still its own type: an `OrderId` can't be
passed where another UUID-based type is expected. Every `type` declaration
creates a new type. There are no aliases, names that are just another way of
writing an existing type.

A named type can build on another named type and add rules. The new type
keeps every rule of the one it builds on, so it can be used wherever that
type is expected. The other way round needs a construction, which checks the
extra rules.

```jadpo check project=refine
type ProductName = Text {
    min_length: 1
    max_length: 120
}

type ShortProductName = ProductName {
    max_length: 40
}

function catalogue_name(name: ShortProductName) -> ProductName {
    return name
}
```

`ShortProductName` keeps `min_length: 1` and tightens the maximum to 40.
`catalogue_name` returns one as a `ProductName` with no construction, since
every short name follows the longer type's rules.

### Constraints

| Constraint | For | Value | Meaning |
|---|---|---|---|
| `min`, `max` | `Int`, `Decimal` | number | Inclusive bounds |
| `min_length`, `max_length` | `Text`, `Bytes`, `List<T>`, `Set<T>`, `Map<K, V>` | whole number | Inclusive bounds; text counts Unicode characters, collections count items |
| `pattern` | `Text` | string | A regular expression the text must match |
| `format` | `Text` | `email` | The text must be an email address |
| `dimensions` | a type built on `Vector` | whole number, 1 to 16,000 | Exactly that many items ([AI types](19-standard-library.md#ai-types)) |
| `distance` | a type built on `Vector` | a `VectorDistance`: `cosine` (the default), `euclidean` or `inner_product` | How its vectors are compared: `ai.distance` and its index follow it ([Storing a vector](21-ai.md#storing-a-vector)) |
| `countries` | a type built on `PhoneNumber` | a list of one or more `Country` values | The regions its numbers may be from, as `phones.region` gives them ([A number's country and kind](19-standard-library.md#a-numbers-country-and-kind)) |
| `kinds` | a type built on `PhoneNumber` | a list of one or more `PhoneKind` values | The kinds its numbers may be, as `phones.kind` gives them |

Each constraint is written `name: value`, one per line. There are no other
constraints and no custom validation functions.

A refinement, a type that builds on another, can only add to the rules it
inherits. These are errors:

- `type.constraint_contradiction`: a `max` below an inherited `min`, or the
  other way round, and the same for lengths and durations. It is also a
  `Decimal` refinement whose `scale` differs from the one it inherits, since
  the scale decides how the value is stored and sent; a currency other than
  the one it inherits, in a `Money` type's `currency:` or a rate type's
  `from:` and `to:`; and a vector type's `dimensions:` other than the one it
  inherits or outside its lengths.
- `type.constraint_loosened`: a bound looser than the one it inherits, such
  as `max_length: 50` on a type with `max_length: 40`.

The same rules hold for the settings on the fields of every type with
fields, entities and events included. The settings that only an entity's or
an event's fields take (`generated`, `on_delete`, `unique`, `immutable`,
`role`, `personal`, `erase`, `retention`) are described with those
features, starting at [Entities, stores and migrations](05-data.md).

An exact number holds at most 38 digits, and a number literal with more is
`type.invalid_literal`.

### Units and money in plain numbers

A type named for a unit but built on a plain number, such as
`type Grams = Int {}`, holds a weight that nothing knows is a weight: a
value in kilograms passes for one in grams, and it adds to a price. The
standard types keep the unit with the number: `Mass`, `Length` and the
other [physical quantities](19-standard-library.md#physical-quantities),
`Duration`, `Money` and `Percentage`. So a type built on `Int` or
`Decimal`, directly or through another type, whose whole name is one of
their units is `type.unit_as_number`, which names the standard type:

| The whole name is | It holds |
|---|---|
| A quantity's unit, by its name or a code of two letters or more: `Grams`, `Metres`, `NauticalMiles`, `Kg`, `Kwh` | That quantity: `Mass`, `Length`, `Energy` |
| `Ms`, `Millis`, `Milliseconds`, `Seconds`, `Secs`, `Minutes`, `Mins` or `Hours` | `Duration` |
| A currency's minor unit: `Pence`, `Penny` or `Cents` | `Money` |
| `Percent` or `Pct` | `Percentage` |

A plural matches as its singular. The words are the data `jadpo
suggest`'s `name` signal reads ([Signals](14-tooling.md#signals)), so the
two never disagree. A unit that is also a currency's name, `Pounds`, names
both types: `Mass` for a weight, `Money` for an amount of money. A
currency's other major units (`Dollars`, `Euros`) are no unit, so they
are left alone. A name with more in it, such as `PricePence` or
`WeightGrams`, is left to `jadpo suggest`, which reports it as a `name`
finding. Build the type on the standard type instead, named for what it
holds:

```jadpo check project=parcel-weight
/// What a parcel weighs, up to the courier's limit.
type ParcelWeight = Mass {
    max: 30kg
}
```

A name can be a unit by chance: the `Knots` scouts tie are no speed. The
rule is a judgement call, so you can decline it on the type with a reason
([Keeping code as it is, with a reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)):

```jadpo check project=scout-knots
/// Knots the scouts can tie.
decline type.unit_as_number: "Knots the scouts can tie, not a speed"
type Knots = Int {
    min: 0
}
```

## Creating values
<!-- topic: creating-values -->

Applying a type to a value, `Type(value)`, creates a value of that type by
checking every rule on it and on the types it builds on. It is validation,
never a cast.

```jadpo check project=literals
type Quantity = Int {
    min: 1
    max: 1000
}

type ItemPrice = Decimal {
    scale: 2
    min: 0.00
}

function starting_quantity() -> Quantity {
    return 1
}

function free() -> ItemPrice {
    return 0.00
}
```

`return 1` gives a `Quantity` and `return 0.00` an `ItemPrice`. A literal
takes the type its place expects, so you needn't write `Quantity(1)`.

When the value is a literal, the compiler checks it while compiling:
`Quantity(0)` is a compile error,
[`type.invalid_literal`](../errors/type.invalid_literal.md). When the value is
computed, the check runs when the program runs.

A constructor accepts a value with the same representation as the type:
`Int` or any `Int`-based type for `Quantity`, and a decimal literal such as
`0.0`, not `0`, for a `Decimal`-based type. This is also how you convert
between two named types on purpose: the value is checked again against the
target's rules.

A value that may be `none` builds nothing. `Quantity(maybe)` with
`maybe: Count?` is `type.constructor_input`: handle the absent case first,
with `match` ([Values that may be missing](#values-that-may-be-missing)).

```jadpo check project=convert
type Stock = Int {
    min: 0
}

type Quantity = Int {
    min: 1
    max: 1000
}

function stock_needed(per_pack: Stock, packs: Quantity) -> Stock {
    return Stock(per_pack * packs)
}
```

Arithmetic works on the representation, so `per_pack * packs` is a plain `Int`
and has to be turned back into `Stock`. A plain `Int` can never be returned
where `Stock` is expected.

Here `Stock(per_pack * packs)` can't fail. `per_pack` and `packs` are never
below zero and `Stock` has no maximum, so the ranges their types declare
prove the product always follows `Stock`'s rules. These declared ranges are
one of the two kinds of proof the compiler reads; the other is the
conditions around a construction ([Conditions as proof](#conditions-as-proof)).

### Construction failures by rule

Building a value from a computed one can fail when nothing proves it
follows the target's rules: neither the declared ranges nor the conditions
around it. Then the statement starts with `attempt`, and a block after the
call maps each rule that can break to the failure the caller gets, one arm
per line. Writes and calls to outside services use the same block
([Failures](04-failures.md)).

```jadpo check project=by-rule file=types.jadpo hidden
type Count = Int {}

type CakeCount = Int {
    min: 1
    max: 12
}

type OrderEmpty = Failure {
    kind: FailureKind.invalid_value
}

type OrderTooLarge = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=by-rule
function doubled(count: CakeCount) fails OrderTooLarge -> CakeCount {
    var result: CakeCount = attempt CakeCount(count * 2) {  // at least 2, so only `max` can break
        max: OrderTooLarge
    }
    return result
}

function from_count(n: Count) fails OrderEmpty, OrderTooLarge -> CakeCount {
    var result: CakeCount = attempt CakeCount(n) {  // anything, so both can break
        max: OrderTooLarge
        invalid: OrderEmpty
    }
    return result
}
```

In `doubled`, `count` is at least 1, so `count * 2` can break only `max`, and
`max: OrderTooLarge` is the one arm. In `from_count`, `n` can be any number.
`max:` maps one rule, and `invalid: OrderEmpty` covers the other, `min`.

- **The keys are rules.** Each key names a rule of the type, or of a type it
  builds on, that neither the declared ranges nor a condition proves holds: `min`, `max`,
  `min_length`, `max_length`, `pattern`, `format`, `version`, a `Money`
  type's `currency`, a `PhoneNumber` type's `countries` and `kinds`, or,
  for an object literal, a rule the object's type
  names ([Rules across fields](#rules-across-fields)). Each such rule needs
  exactly one arm.
- **`invalid:` is the catch-all.** It covers every rule that can break and
  has no arm of its own, so `{ invalid: OrderTooLarge }` alone covers them
  all. It covers only a construction's rules. A write's conditions
  (`missing:` and `conflict:`, [Reads and writes](06-reads-and-writes.md))
  and a call to an outside service's ([Calling](11-integrations.md#calling))
  each still need their own arm, and `invalid:` on them is an error.
- **Every arm can run.** An arm for a rule that can't break, an `invalid:`
  left covering nothing, a key that isn't one of the type's rules and a
  key given twice are errors ([Failures](04-failures.md)).
- **What the compiler can't reason about can always break.** A `pattern`
  other than the one the value already has always counts as able to break.
  `scale` never does: it rounds the value as it is kept.
- **A built-in type's own check is `format`.** A type built on `Email`,
  `Url` or `IpAddress` checks its text. When the value isn't already built
  on the same type, that check is the `format` rule and can break. An
  `Email` already is an address, and so is text whose own type has
  `format: TextFormat.email`, which is the same check.
- **Every failure is `invalid_value`.** At runtime the failure records the
  rule that broke, such as `max: 12`, or the built-in type whose check
  refused the text, such as `Email`, for the log, never the value.

```jadpo check project=by-rule-format
type ContactText = Text {
    max_length: 200
}

type WorkEmail = Email {
    pattern: ".*@acme[.]com"
}

type NotAnAddress = Failure {
    kind: FailureKind.invalid_value
}

type NotWork = Failure {
    kind: FailureKind.invalid_value
}

function work_email(contact: ContactText) fails NotAnAddress, NotWork -> WorkEmail {
    var email: WorkEmail = attempt WorkEmail(contact) {  // any text, so the address check can break
        format: NotAnAddress
        pattern: NotWork
    }
    return email
}

function work_address(address: Email) fails NotWork -> WorkEmail {
    var email: WorkEmail = attempt WorkEmail(address) {  // already an address: only the pattern
        pattern: NotWork
    }
    return email
}
```

`work_email` starts from any text, so it needs an arm for the address check,
`format:`, and one for the type's own `pattern:`. `work_address` starts from
an `Email`, which is already an address, so only `pattern:` can break.

### Conditions as proof

An `if` condition counts as proof. After a check that leaves the function
when the value is out of range, the construction after it is plain: it takes
no `attempt`.

```jadpo check project=conditions file=types.jadpo hidden
type Count = Int {}

type CakeCount = Int {
    min: 1
    max: 12
}

type OrderEmpty = Failure {
    kind: FailureKind.invalid_value
}

type OrderTooLarge = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=conditions
function doubled_checked(count: CakeCount) fails OrderTooLarge -> CakeCount {
    if (count * 2 > 12) {
        reject OrderTooLarge
    }
    return CakeCount(count * 2)  // at most 12 here, and at least 2
}

function from_count(n: Count) fails OrderEmpty, OrderTooLarge -> CakeCount {
    if (n < 1) {
        reject OrderEmpty
    } else if (n > 12) {
        reject OrderTooLarge
    }
    return CakeCount(n)  // neither condition held, so 1 to 12
}

function inside_range(n: Count) fails OrderTooLarge -> CakeCount {
    if (n >= 1 and n <= 12) {
        return CakeCount(n)  // both hold here
    }
    reject OrderTooLarge
}
```

`doubled_checked` leaves when `count * 2` is over 12, so what follows is at
most 12. `from_count` leaves when `n` is too small and when it is too large.
`inside_range` builds the value inside the `if`, where both comparisons hold.

What counts as proof, exactly:

- **A comparison bounds a number.** `<`, `<=`, `>`, `>=`, `==` and `!=`
  between two numbers bound each side by the other side's range: a
  literal's value, or the range another value has at that point. A side is
  bounded when it is made of locals (parameters, `var` and `var mut`
  variables, loop items, names a `match` arm binds), number literals, their
  fields (`line.quantity`), standard-library calls on them
  (`list.count(items)`) and arithmetic. A bound on `list.count`
  of a list bounds that list's `min_length` and `max_length` too.
- **The same number is written the same way.** A bound on `count * 2`
  proves `CakeCount(count * 2)`, brackets aside, and a bound on `count`
  carries through arithmetic: after `count > 6` leaves, `count * 2` is at
  most 12. A bound on `2 * count` says nothing about `count * 2`, and one
  on `count * 2` says nothing about `count` alone.
- **Whole numbers step.** Between two `Int`-based values, `n > 12` leaves
  `n` at least 13 where it holds and at most 12 where it doesn't, and after
  `n == 0` leaves, a range starting at 0 starts at 1. A `Decimal` can come
  as close to a value as it likes, so `!=` bounds no decimal.
- **`and`, `or` and `not` combine.** Inside `if (a and b)` both hold, and
  after `if (a or b) { reject ... }` neither does; `not` turns a condition
  round. Where only one of two may hold, as inside `if (a or b)`, a bound
  survives only when both give one, widened to cover both. The right side
  of `and` is read knowing its left side holds, and the right side of `or`
  knowing its left side doesn't, so `n >= 1 and is_small(CakeCount(n))` is
  plain too.
- **Where it holds.** A condition holds inside the branch it guards. An
  `else if` and the `else` know every earlier condition is false. After the
  `if`, what is known is what holds at the end of every branch that can
  reach the next line. A branch ending in `return` or `reject`, or in a
  `match` whose every arm leaves, never reaches it. With no `else`, the way
  past the chain knows every condition is false.
- **What ends a bound.** Assigning a `var mut` ends every bound that
  mentions it. A `for` loop ends the bounds of every `var mut` it assigns,
  before it and after it, since a later pass sees what an earlier one
  assigned. What a block finds out ends with the block, so a check inside a
  `match` arm, a loop or a branch that goes on proves nothing after it.
- **Nothing else is proof.** A variable's starting value is not:
  `var doubled: Int = count * 2` is an `Int` with no range, until a
  condition bounds `doubled` itself. Nor is an assignment, a `match`
  pattern, an `assert`, or a call to your own function.
- **It proves every construction.** `Type(value)`, `Owner.field(value)`
  and an object literal's field (`type.field_unproved`) all read it. A
  divisor still needs a type that excludes zero ([Logic](03-logic.md)),
  which a condition can prove by building that type first.
- **A fixed `scale` rounds first.** A type with a fixed `scale` keeps a
  value rounded half to even (a half goes to the even digit, so 0.125 is
  kept as 0.12), and its bounds are compared after rounding: a
  value of at most 10.004 fits `max: 10.00` with `scale: 2`, and one of at
  most 10.07 doesn't fit `max: 10.07` with `scale: 1`, since 10.07 is kept
  as 10.1. A constant's construction rounds the same way, as the runtime
  builds it: `constant rate: Rate = Rate(0.10 * 1.25)` with `scale: 2` is
  0.12, not an error. A literal written with more places than its type
  keeps is still refused where it is written, and a computed constant kept
  past 38 digits is `type.invalid_literal`, as arithmetic past them is.

When you change a range or a condition, constructions elsewhere can start
or stop being able to fail, and the compiler reports each one where it is
written:

- A construction that can now fail needs `attempt` and an arm for each rule
  that can break (`failure.attempt_required`, `failure.rule_unmapped`).
- One that no longer can takes no `attempt` and no arm for that rule
  (`failure.attempt_infallible`, `failure.rule_cannot_break`,
  `failure.invalid_covers_nothing`).

When a condition is what proves it, the error points at the comparison:

```jadpo check project=e-condition-proves expect=failure.attempt_infallible
type CakeCount = Int {
    min: 1
    max: 12
}

type OrderTooLarge = Failure {
    kind: FailureKind.invalid_value
}

function doubled_checked(count: CakeCount) fails OrderTooLarge -> CakeCount {
    if (count * 2 > 12) {
        reject OrderTooLarge
    }
    var doubled: CakeCount = attempt CakeCount(count * 2) {
        max: OrderTooLarge
    }
    return doubled
}
```

```text output
error: `CakeCount(...)` can't fail, so it takes no `attempt`
 --> main.jadpo:14:30
   |
11 |     if (count * 2 > 12) {
   |         -------------- checked here
14 |     var doubled: CakeCount = attempt CakeCount(count * 2) {
   |                              ^^^^^^^ nothing to pass on
  reason: The declared ranges and the condition `count * 2 > 12` prove `CakeCount(...)` always follows its type's rules, so building it never fails; `attempt` marks only what can.
  next: Remove `attempt` (agent)
  fix:
    14 - var doubled: CakeCount = attempt CakeCount(count * 2) {
    15 -     max: OrderTooLarge
    16 - }
    14 + var doubled: CakeCount = CakeCount(count * 2)
  rule: failure.attempt_infallible
  help: https://jadpo.dev/docs/errors/failure.attempt_infallible

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

```jadpo check project=e-condition-proves-rule expect=failure.rule_cannot_break
type Count = Int {}

type CakeCount = Int {
    min: 1
    max: 12
}

type OrderEmpty = Failure {
    kind: FailureKind.invalid_value
}

type OrderTooLarge = Failure {
    kind: FailureKind.invalid_value
}

function from_count(n: Count) fails OrderEmpty, OrderTooLarge -> CakeCount {
    if (n > 12) {
        reject OrderTooLarge
    }
    var count: CakeCount = attempt CakeCount(n) {
        min: OrderEmpty
        max: OrderTooLarge
    }
    return count
}
```

```text output
error: `CakeCount(...)` can't break `max`, so it takes no arm
 --> main.jadpo:22:9
   |
17 |     if (n > 12) {
   |         ------ checked here
22 |         max: OrderTooLarge
   |         ^^^ never runs
  reason: The declared ranges and the condition `n > 12` prove the value always follows `max: 12`, so this arm could never run.
  next: Remove `max: ...` (agent)
  fix:
    22 - max: OrderTooLarge
  rule: failure.rule_cannot_break
  help: https://jadpo.dev/docs/errors/failure.rule_cannot_break

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

## Signatures use named types
<!-- topic: signatures-use-named-types -->

A function, action or query can't take or return a built-in representation
type directly. `Text`, `Int`, `Bool`, `Uuid`, the time types, and the forms
of them that may be `none`, are each wrapped in a named type that says what
the value means.

```jadpo check project=signature
type CustomerNote = Text {
    max_length: 500
}

type NoteWasEdited = Bool {}

function edited(before: CustomerNote, after: CustomerNote) -> NoteWasEdited {
    return NoteWasEdited(before != after)
}
```

`edited` takes two `CustomerNote`s and returns a `NoteWasEdited`, so its
signature says what each value means. `before != after` gives a plain `Bool`,
which `NoteWasEdited(...)` turns into the named type.

`Email`, `Url`, `IpAddress`, objects, enums, field types and `Unit` are
allowed. Inside a body, local variables can still hold built-in types.

## One form for every type
<!-- topic: one-form-for-every-type -->

Every type is declared the same way, `type Name = Base { ... }`. The base
says what the type is built from, and the block holds the details: rules for
a number or text, fields for an object, variants for an enum. An `entity` is
declared on its own, because it is more than a type: it is stored, and it has
actions, queries and policy ([Entities, stores and migrations](05-data.md)).

```jadpo check project=one-form file=names.jadpo hidden
type ReceiptId = Uuid {}

type DeclineReason = Text {
    max_length: 200
}

type OrderNote = Text {
    max_length: 500
}

type OrderLineRequest = Input {
    sku: StockCode
}

entity Order {
    id: Uuid
    total: ItemPrice
}
```

```jadpo check project=one-form file=main.jadpo
type ItemPrice = Decimal {  // rules on a number
    scale: 2
    min: 0.00
}

type StockCode = Text {  // rules on text
    pattern: "[A-Z]{3}-[0-9]{4}"
}

type OrderId = Uuid {}  // a new identity type with no extra rules

type OrderLine = Object {  // fields
    sku: StockCode
    price: ItemPrice
}

type OrderStatus = Enum {  // variants
    pending
    paid
    shipped
}

type PaymentOutcome = Enum {  // variants that carry fields
    pending
    paid: {
        receipt_id: ReceiptId
    }
    declined: {
        reason: DeclineReason
    }
}

type CreateOrder = Input {  // an object arriving from outside
    lines: List<OrderLineRequest>
    note: OrderNote {
        optional: true
    }
}

type OrderView = Output {  // an object sent back
    id: Order.id
    total: ItemPrice
}
```

- `Object`, `Enum`, `Input` and `Output` are only ever used as a base here.
  There is no anonymous object written inline; every shape has a name.
- `Input` objects may have `optional` and `default` fields and are the only
  objects a route accepts. `Output` objects are the only objects a route
  returns.
- There are no `value`, `enum`, `input` or `output` keywords, and the
  `types/` folder holds only `type` declarations.

## Objects
<!-- topic: objects -->

An object is a fixed set of named fields. The base after `=` says what the
object is for:

```jadpo check project=objects file=names.jadpo hidden
type ProductName = Text {
    min_length: 1
    max_length: 120
}

type Stock = Int {
    min: 0
}
```

```jadpo check project=objects file=main.jadpo
type StockTag = Object {  // used inside the application
    amount: Stock
}

type CreateProduct = Input {  // arrives from outside, such as a request body
    name: ProductName
    stock: Stock
}

type ProductView = Output {  // sent back, such as a response
    name: ProductName
    stock: StockTag
}
```

Only an `Input` may leave fields out or give them defaults. A route accepts
only an `Input` and returns only an `Output`. There is no unnamed object: a
nested shape is declared once, with a name, and used by that name.

An object value is written with its type name and every field:

```jadpo check project=objects file=view.jadpo
function view(name: ProductName, stock: Stock) -> ProductView {
    return ProductView {
        name: name
        stock: StockTag {
            amount: stock
        }
    }
}
```

`name: name` gives the field `name` the value of the parameter `name`.
`stock: StockTag { ... }` builds the nested object in place.

Every declared field must be given, and unknown fields are errors. Fields can
hold other objects and lists, nested as deeply as needed.

An object literal never fails on a field. A field accepts its declared type or anything
that widens to it, and when the field adds rules of its own, the declared
ranges must prove the value follows them (`type.field_unproved`). A value
that might break them is built first, on its own line, as the field's type
(below), where its failure is mapped. Only a rule the type writes across
its fields can make a literal fail ("Rules across fields", below):

```jadpo check project=field-first file=profiles.jadpo hidden
type Profile = Object {
    display_name: Text {
        max_length: 80
    }
}

type BadgeNameTooLong = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=field-first
type Badge = Object {
    name: Text {
        max_length: 12
    }
}

function make_badge(profile: Profile) fails BadgeNameTooLong -> Badge {
    var name: Badge.name = attempt Badge.name(profile.display_name) {
        max_length: BadgeNameTooLong
    }
    return Badge {
        name: name
    }
}
```

- `max_length: 12` is a rule on this one field, so its type, `Badge.name`,
  allows less than the profile's name does.
- `attempt Badge.name(profile.display_name)` builds the field's value, and
  `max_length: BadgeNameTooLong` is the failure when the name is too long.
- `name: name` then fits, because the value is already a `Badge.name`.

### Names from reserved words

A reserved word ([Reserved words](01-project-layout-and-modules.md#reserved-words))
may name a field in the body of a type or entity, and a variant in the body
of an enum. Other languages' data is full of a field called `type`, and
nothing here can be misread: a field is declared as `word: Type`, set as
`word: value` and read as `thing.word`, and a variant is always written
after its enum's name.

```jadpo check project=reserved-names file=app.jadpo hidden
application {}
```

```jadpo check project=reserved-names file=domains/depot/types/parcel_name.jadpo hidden
type ParcelName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=reserved-names file=domains/depot/types/kind.jadpo
type Kind = Enum {
    library
    package
    type
}
```

```jadpo check project=reserved-names file=domains/depot/types/haulier.jadpo
use depot/types { ParcelName }

type Haulier = Enum {
    public
    test: {
        for: ParcelName
    }
}
```

```jadpo check project=reserved-names file=domains/depot/entities/parcel.jadpo
use depot/types { Kind, ParcelName }

entity Parcel {
    id: Uuid
    package: ParcelName
    type: Kind
    in: ParcelName?

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=reserved-names file=domains/depot/types/parcel_view.jadpo
use depot/entities { Parcel }
use depot/types { Kind }

/// A parcel as clients see it.
type ParcelView = Output {
    pick: [Parcel.package, Parcel.in]
    type: Kind
}
```

```jadpo check project=reserved-names file=domains/depot/queries/parcels_of.jadpo
use depot/entities { Parcel }
use depot/types { Kind, ParcelView }

query parcels_of(name: Parcel.package, asked: Kind) -> List<ParcelView> {
    from: Parcel
    where: Parcel.package == name
    where: Parcel.type == asked
    order: [Parcel.in asc]
    limit: 20
}
```

```jadpo check project=reserved-names file=domains/depot/actions/ship_parcel.jadpo
use depot/entities { Parcel }
use depot/types { Haulier, Kind, ParcelView, Waybill }
use depot/libraries { notices }

/// What shipping a parcel takes.
type ShipParcel = Input {
    package: Parcel.package
    type: Kind
}

action ship_parcel(input: ShipParcel) -> ParcelView {
    var parcel: Parcel = Parcel.create {
        set: {
            package: input.package
            type: input.type
            in: notices.label(
                Waybill {
                    if: input.package
                    haulier: Haulier.public
                }
            )
        }
    }
    return ParcelView {
        package: parcel.package
        type: parcel.type
        in: parcel.in
    }
}
```

```jadpo check project=reserved-names file=domains/depot/types/waybill.jadpo
use depot/types { Haulier, ParcelName }

type Waybill = Object {
    if: ParcelName
    haulier: Haulier
}
```

```jadpo check project=reserved-names file=domains/depot/libraries/notices.jadpo
use depot/types { Haulier, ParcelName, Waybill }

library notices {
    /// Who a parcel is for.
    function label(waybill: Waybill) -> ParcelName {
        return match waybill.haulier {
            Haulier.public -> waybill.if
            Haulier.test(details) -> details.for
        }
    }
}
```

```jadpo check project=reserved-names file=domains/depot/routes/parcels.jadpo migrate=initial
use depot/types { ParcelView }
use depot/actions { ShipParcel, ship_parcel }

routes Parcels {
    prefix: /parcels

    /// Ships a parcel.
    POST / {
        authentication: RouteAuthentication.none
        input: ShipParcel
        output: ParcelView
        status: SuccessStatus.created
        run: ship_parcel(input)
    }
}
```

```jadpo check project=reserved-names file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /openapi.json
    generated openapi
    authentication none
    status 200

POST /parcels
    authentication none
    input ShipParcel (body)
    output ParcelView
    status 201

enum Kind
    variant library
    variant package
    variant type

output ParcelView
    in: Text { min_length: 1, max_length: 80 }?
    package: Text { min_length: 1, max_length: 80 }
    type: Kind

input ShipParcel
    package: Text { min_length: 1, max_length: 80 }
    type: Kind
```

```jadpo check project=reserved-names file=domains/depot/routes/parcels.test.jadpo hidden
use depot/types { Haulier, Kind, ParcelView, Waybill }
use depot/actions { ShipParcel, ship_parcel }
use depot/queries { parcels_of }
use depot/libraries { notices }

test "a parcel goes over the wire with the names it was given" {
    var response: Response = request {
        method: HttpMethod.post
        path: "/parcels"
        input: ShipParcel {
            package: "left-pad"
            type: Kind.package
        }
    }
    assert response.status == 201
    assert response.output == ParcelView {
        package: "left-pad"
        type: Kind.package
        in: "left-pad"
    }
}

test "a query filters on a field named with a reserved word" {
    var first: ParcelView = ship_parcel(
        ShipParcel {
            package: "left-pad"
            type: Kind.library
        }
    )
    var other: ParcelView = ship_parcel(
        ShipParcel {
            package: "left-pad"
            type: Kind.type
        }
    )
    var shelf: List<ParcelView> = parcels_of("left-pad", Kind.library)
    assert shelf == [first]
    assert other.type == Kind.type
}

test "a variant named with a reserved word is matched" {
    var waybill: Waybill = Waybill {
        if: "left-pad"
        haulier: Haulier.test {
            for: "the depot"
        }
    }
    assert notices.label(waybill) == "the depot"
}
```

- **What holds it says what it is.** A field is read as `thing.type`, a
  query's condition names it as `Parcel.type`, and a wording or a `match`
  arm names a variant as `Kind.library`.
- **A list of fields may name it alone**, as `unique: { both: [package, type]
  }`, a policy's `read: [for]` and `order: [type desc]` do, since nothing
  else a list holds is one word and nothing more.
- **Elsewhere, alone, the word is still the word.** A rule across fields names
  fields alone, so it can't read one named with a reserved word: `rule r:
  type == kind` is `syntax.expected_name`, and the field is renamed or the
  rule moved into a function. A field called `none` or `true` is the value
  wherever it stands alone, in a list too.
- **Only fields and variants.** A parameter, a path parameter, a `match`
  binding, a variable, a declaration, a
  rule, a `unique:` entry and a setting the language doesn't define still
  can't be named with one.
- **No enum has a `true`, `false` or `none`.** `Kind.none` beside a `Kind?`
  would read as the `none` it isn't, so a variant called one of these is
  `type.reserved_variant_name`, as `all` is. A field may be called one.
- **The wire has the name as written.** Records, OpenAPI and JSON all say
  `type`, with no spelling of their own, and a column is quoted like any
  other. `wire_name:` stays for provider packages, where the provider's
  spelling isn't the Jadpo name
  ([Spellings](11-integrations.md#spellings-wire_name)).
- `include`, `pick`, `omit` and `optional`, which aren't reserved words,
  build a type's fields and stay `type.reserved_field_name`.

### Field types

Every field of an object, entity or enum variant is a type of its own, written
`Owner.field`. `Customer.email` is a refinement of `Email`: it can be used
wherever an `Email` is expected, but an `Email` is not automatically a
`Customer.email`, and `Supplier.email` is never one.

```jadpo check project=fields
entity Customer {
    id: Uuid
    email: Email
}

entity Supplier {
    id: Uuid
    email: Email
}

function contact_address(email: Email) -> Email {
    return email
}

function customer_contact(customer: Customer) -> Email {
    return contact_address(customer.email)
}

function supplier_contact(supplier: Supplier) -> Email {
    return contact_address(supplier.email)
}
```

`customer_contact` passes a `Customer.email` and `supplier_contact` a
`Supplier.email`. `contact_address` takes both, because each can be used as an
`Email`.

Field types are how identifiers stay apart: `Customer.id` and `Supplier.id`
are both UUIDs, and passing one where the other is expected is
`type.sibling_mismatch`. To move a value into a field type on purpose, use the
field as a constructor, as in `Customer.email(email)`. A field whose type is an
enum is built the same way from a variant: `Ticket.status(Status.closed)`,
which is also how a variant goes into an input or output that picks the field.

A field can add rules of its own in a block after its type:

```jadpo check project=badge file=names.jadpo hidden
type ProductName = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=badge file=main.jadpo
type Badge = Object {
    label: ProductName {
        max_length: 12
    }
}
```

A `Badge.label` follows `ProductName`'s rules and is at most 12 characters.

Reading through a nested object gives the inner object's field type:
`customer.billing_address.postal_code` has type `Address.postal_code`, whether
it came from the billing or the shipping address.

A field's type is always a type: a type's name, a field type such as
`Customer.email`, a package's type, `List<T>`, `T?`, or a type with rules in
a block. A value written there, whether a call (`TicketStatus("open")`), a
literal or an enum's variant (`TicketStatus.open`), is `type.not_a_type`,
naming the field, in every block of fields: an object's, an input's, an
event's, a failure's, a variant's, an entity's and `config { }`'s settings.

### Rules across fields

A field's rules say what one value may be. A rule across fields says how
the values of one object relate: a booking ends after it starts, a
discount is below the price. An `Object`, `Input` or `Output` names each
such rule in its block, and the rule is checked whenever a value of the
type is made. An entity names rules across its stored fields the same
way, and every write keeps them
([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)).

```jadpo check project=across-fields file=types.jadpo hidden
type Moment = Instant {}

type BookingBackwards = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=across-fields
type Booking = Object {
    starts: Moment
    ends: Moment
    rule ends_after_start: ends > starts
}

function book(starts: Moment, ends: Moment) fails BookingBackwards -> Booking {
    var booking: Booking = attempt Booking {  // nothing proves the rule
        starts: starts
        ends: ends
    } {
        ends_after_start: BookingBackwards
    }
    return booking
}

function book_checked(starts: Moment, ends: Moment) fails BookingBackwards -> Booking {
    if (ends <= starts) {
        reject BookingBackwards
    }
    return Booking {  // the condition proves `ends_after_start`
        starts: starts
        ends: ends
    }
}

test "a booking that ends before it starts is refused" {
    assert book("2026-03-02T10:00:00Z", "2026-03-02T09:00:00Z") fails BookingBackwards
    assert book_checked("2026-03-02T10:00:00Z", "2026-03-02T09:00:00Z") fails BookingBackwards
}
```

| Line | What it does |
|---|---|
| `rule ends_after_start: ends > starts` | Names the rule, and says what has to be true of the fields. |
| `var booking: Booking = attempt Booking {` | Builds a booking. `attempt` is there because nothing says which moment is later. |
| `ends_after_start: BookingBackwards` | Is the failure when the rule breaks, keyed by the rule's name. |
| `if (ends <= starts) {` | Checks the same thing first, so the booking after it can't break the rule and takes no `attempt`. |
| `assert book_checked("2026-03-02T10:00:00Z", "2026-03-02T09:00:00Z") fails BookingBackwards` | Checks that a booking that ends before it starts is refused. |

- **Written in the type's block.** `rule name: condition`, one per line,
  usually after the fields. A rule's name is lower_snake_case and its own:
  no field or other rule of the type has it, and it is never `invalid`,
  which an `attempt` keeps for every rule (`type.rule_name_taken`). `rule`
  isn't reserved: a field may still be called `rule`.
- **A condition over the type's own fields.** It names the fields bare
  (`ends`) and reads through them (`stay.ends`); it uses literals,
  variants, operators, `match` and the standard operations that always
  give a result from their arguments alone. Nothing else: no function or
  action of the application, constant, setting, clock, random value, key or
  record (`type.rule_outside_fields`). Not even a constant: a rule means
  the same wherever its type is read. It is a `Bool`
  (`type.rule_not_condition`). A field that may be `none` is read with
  `match`, as anywhere else.
- **Checked whenever a value is made,** once every field has its value,
  whether the object stands alone, as a list's item or as a map's entry. A
  value is made by an object literal, a construction, `json.read`, a
  request's body or query string, the output a route test reads,
  `text.parse` of a standard type's text, and a read from the store. Jadpo
  never stores a value that breaks a rule, so one read back from the store
  is a defect ([Entities, stores and migrations](05-data.md)).
- **One rule is reported.** The field rules run first, then each rule in the
  order written, and the first one broken is the one reported, so a report
  never depends on more than one rule.
- **A setting never holds an object,** so never one with rules
  (`configuration.type_unsupported`).
- **A query's result type has none** (`query.result_rule`,
  [Reads and writes](06-reads-and-writes.md)). A read has no `attempt` to
  map a broken rule, so the type is refused rather than each row checked as
  it is read. An entity's own rules are kept by every write, so a stored
  record that breaks one is a defect when it is read.
- **An object literal can break one.** Building a type with rules is a
  construction, mapped as `Type(value)` is
  ([Construction failures by rule](#construction-failures-by-rule)). Each
  rule that neither the declared ranges nor a condition proves needs an arm
  keyed by its name, or `invalid:` covers it.
- **A literal is checked while compiling, or refused.** One whose values
  are all literals is worked out while compiling, so a booking written
  backwards is `type.invalid_literal`. A literal is never kept unchecked:
  text where a standard object type with rules across its parts goes is
  `type.invalid_literal`, since the compiler can't read its text, and any
  other literal a standard object can't be is `type.mismatch`
  ([Rules across a type's parts](19-standard-library.md#rules-across-a-types-parts)).
- **Proof reads the values given.** A rule is read with each field
  replaced by the value given for it, so `ends > starts`, built with
  `starts: begin` and `ends: finish`, is proved after `if (finish <= begin)
  { reject ... }` leaves, or inside `if (finish > begin)`. A comparison
  proves itself between any two values written the same way, instants and
  dates as well as numbers ([Conditions as proof](#conditions-as-proof)); numbers are proved by
  their declared ranges too, and `and`, `or` and `not` combine as they do
  in a condition. A rule that calls a standard operation or uses `match`
  is never proved this way, so a literal that may break it is always
  attempted.
- **Every failure is `invalid_value`.** The report names the rule
  (`ends_after_start`), never the values. JSON that breaks one, in a
  request or `json.read`, is a problem at the object's path, empty for the
  whole input, whose rule is the rule's name
  ([Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines)).
- **OpenAPI says them in words.** OpenAPI can't express most rules, so each
  object's schema description lists its rules as written ([HTTP](07-http.md)).
- **A rule belongs to the type that writes it.** `include` and `pick` copy
  fields, never rules: a type built from `Booking` writes the rule again if
  it holds there too. Only an `Object`, `Input` or `Output` has rules
  (`type.rule_outside_object`); events, failures, messages, enums and
  refinements have none. An entity names rules across its stored fields
  in the same form, which its writes map and the database holds
  ([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)).
- **The standard object types have rules too:** an `InstantRange`'s
  `start_not_after_end`, a `PostalAddress`'s `postal_code_of_country`. Each
  is named, proved, attempted and reported as a rule written here is.
  [Rules across a type's parts](19-standard-library.md#rules-across-a-types-parts)
  lists them.

In a rule, numbers are proved by their declared ranges as a field's rules
are, and a field that may be `none` is read with `match`:

```jadpo check project=across-fields-input file=types.jadpo hidden
type StayDate = CalendarDate {}

type GuestCount = Int {
    min: 1
    max: 12
}

type ChildCount = Int {
    min: 0
    max: 6
}
```

```jadpo check project=across-fields-input
type StaySearch = Input {
    arrives: StayDate
    leaves: StayDate
    adults: GuestCount
    children: ChildCount {
        optional: true
    }
    rule leaves_after_arrival: leaves > arrives
    rule children_with_adults: match children {
        some(count) -> count <= adults * 2
        none -> true
    }
}

type Party = Object {
    adults: GuestCount
    children: ChildCount
    rule not_crowded: children <= adults * 6
}

function party(adults: GuestCount, children: ChildCount) -> Party {
    return Party {  // at most 6 children, and at least 6 places: always holds
        adults: adults
        children: children
    }
}
```

`children` is optional, so `children_with_adults` reads it with `match`:
`some(count)` compares the number, and `none -> true` lets a search without
children pass. In `Party`, `not_crowded` always holds, because the types allow
at most 6 children and at least 1 adult.

A construction whose every rule is proved can't fail, so it takes no
`attempt`, and the error points at the condition that proves it, as it
does for any other construction:

```jadpo check project=e-across-fields-proved expect=failure.attempt_infallible
type Moment = Instant {}

type BookingBackwards = Failure {
    kind: FailureKind.invalid_value
}

type Booking = Object {
    starts: Moment
    ends: Moment
    rule ends_after_start: ends > starts
}

function book(starts: Moment, ends: Moment) fails BookingBackwards -> Booking {
    if (ends <= starts) {
        reject BookingBackwards
    }
    var booking: Booking = attempt Booking {
        starts: starts
        ends: ends
    } {
        ends_after_start: BookingBackwards
    }
    return booking
}
```

```text output
error: `Booking { ... }` can't fail, so it takes no `attempt`
 --> main.jadpo:17:28
   |
14 |     if (ends <= starts) {
   |         -------------- checked here
17 |     var booking: Booking = attempt Booking {
   |                            ^^^^^^^ nothing to pass on
  reason: The declared ranges and the condition `ends <= starts` prove `Booking { ... }` always follows its type's rules, so building it never fails; `attempt` marks only what can.
  next: Remove `attempt` (agent)
  fix:
    17 - var booking: Booking = attempt Booking {
    18 -     starts: starts
    19 -     ends: ends
    20 - } {
    21 -     ends_after_start: BookingBackwards
    17 + var booking: Booking = Booking {
    18 +     starts: starts
    19 +     ends: ends
  rule: failure.attempt_infallible
  help: https://jadpo.dev/docs/errors/failure.attempt_infallible

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

### A record names its type alone

A record's head is its type's name, never type arguments. `Range { ... }`,
`Feature { ... }` and `FeatureCollection { ... }`, the standard types that take
them, get them from the type the record's place expects, or else from its
values, so `Feature<Point, Pin> { ... }` is
[`type.record_type_arguments`](../errors/type.record_type_arguments.md).

## Building a type from other types
<!-- topic: building-a-type-from-other-types -->

Most object types in a real application are slices of an entity or of another
object: a create input, a patch input where every field is optional, a public
view, a list summary, a v2 response that adds a field. Instead of writing
each field out (`title: Todo.title`), a type's body can copy fields from
other types. The body keeps its ordinary `Output { }` form. Four kinds of
line build it. They are **read from top to bottom**, and each changes the
result of the lines above it:

| Line | Does |
|---|---|
| `include: [Todo]` | adds every field of each listed type (types only; never on an `Input`) |
| `pick: [Todo.id, Todo.title]` | adds just the listed fields, each keeping its own name |
| `omit: [Todo.internal_note]` | removes fields present at that point |
| `bar: User.bar` | a written field: replaces a field of the same name above, or adds a new one |

```jadpo check project=building file=names.jadpo hidden
type TodoTitle = Text {
    max_length: 200
}

type TodoStatus = Enum {
    open
    done
}

type DayCount = Int {
    min: 0
}

type Quantity = Int {
    min: 1
}

entity User {
    id: Uuid
    email: Email
}

entity Todo {
    id: Uuid
    title: TodoTitle
    status: TodoStatus
    due_at: Instant?
    deleted_at: Instant?
}

type OrderLineView = Output {
    quantity: Quantity
}

type Order = Object {
    id: Uuid
    lines: List<OrderLineView>
}
```

```jadpo check project=building file=main.jadpo
type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.status, Todo.due_at]
}

type TodoDetail = Output {
    include: [Todo]
    omit: [Todo.deleted_at]
    owner_email: User.email
}

type PatchTodo = Input {
    pick: [Todo.title, Todo.due_at]
    optional: all
}

type OrderView = Output {
    include: [Order]
    lines: List<OrderLineView>  // replaces Order.lines with a view of each line
}

type TodoReminder = Object {
    pick: [Todo.id, Todo.title, Todo.due_at]
    owner_email: User.email
    days_overdue: DayCount
}
```

| Line | What it does |
|---|---|
| `pick: [Todo.id, Todo.title, Todo.status, Todo.due_at]` | Gives `TodoView` these four fields of `Todo`. |
| `include: [Todo]` | Gives `TodoDetail` every field of `Todo`. |
| `omit: [Todo.deleted_at]` | Takes one of them out again. |
| `owner_email: User.email` | Adds a field, with the type of the user's `email`. |
| `optional: all` | Lets a `PatchTodo` leave out any of its fields. |
| `lines: List<OrderLineView>` | Replaces the `lines` that `include: [Order]` brought in. |

Rules:

- **Top to bottom.** The same kind of line may appear more than once, and the
  formatter keeps the order written, because order matters here.
- **Fields keep their declared order.** Copied fields stand where their
  `include` or `pick` line is, an `include`'s in the order its type
  declares them and a `pick`'s in the order listed; a written field that
  replaces a copied one takes its place. Values, hover and the manifest
  (each field's `order`) follow it.
- **Lists are always in brackets**, even with one entry: `include: [Todo]`.
- **`omit` removes only what is there.** Omitting a field that is not present
  at that point is an error, which catches typos and fields since removed.
- **Written fields win.** A field you write replaces any field of the same
  name above it, visibly; otherwise it is added.
- **Copied fields never silently replace copied fields.** An `include` or
  `pick` that would replace a field brought in by an earlier `include` or
  `pick` is an error: resolve it with `omit` or by writing the field. Copied
  fields are not visible in the declaration, so a clash there would change a
  type unseen when a source type gains a field.
- **No `include` on an `Input`.** Taking every field of `User` would accept
  any field added to `User` later, so a client could set a field it was
  never meant to (the mass-assignment bug). Inputs `pick` or write their
  fields. Generated fields such as `id` and `created_at` can never
  appear in an `Input`.
- **`optional`** makes the listed fields, or `all`, optional, only on an
  `Input`.
- **Copied fields follow their source.** Renaming `Todo.title` renames it in
  every type that copies it, and its validation rules come with it.
- **No type includes itself.** An `include` that leads back to its own type,
  directly or through another, is `type.copy_cycle`.
- **Every built type has a name;** there are no inline types in signatures.
  Hover in your editor shows the final fields and where each came from
  (`title ← Todo.title`, `lines ← written, replaces Order.lines`), and so
  does `jadpo inspect <type>` ([`jadpo inspect`](14-tooling.md#jadpo-inspect)).
- **Outputs may `include`.** A field added to `Todo` later reaches
  `TodoDetail`, and the committed API record shows the addition in review
  ([HTTP](07-http.md)). Fields that policy hides from clients stay hidden
  when the app runs ([Field restrictions](09-policy.md#field-restrictions)).
- `include`, `pick`, `omit` and `optional` are reserved and cannot be field
  names.

## Values that may be missing
<!-- topic: absent-values -->

There is no `null` or `undefined`. A type followed by `?` may hold `none`,
and reading it means handling both cases, usually with
[`match`](03-logic.md).

Writing another language's form is an error with an edit that writes the
Jadpo form: `null`, `nil`, `undefined` and `None` are each
`type.foreign_value`, and `??` and `?.` are `syntax.null_coalescing` and
`syntax.optional_chaining`, whose edits write the `match`. A value that may
be missing takes the value itself, so `some(title)` written to make one is
`semantic.not_callable`, whose edit writes `title`: `some(name)` is only a
`match` pattern.

```jadpo check project=absent file=names.jadpo hidden
type ProductName = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=absent file=main.jadpo
type Listing = Object {
    name: ProductName
    subtitle: ProductName?
}

function headline(listing: Listing) -> ProductName {
    return match listing.subtitle {
        some(subtitle) -> subtitle
        none -> listing.name
    }
}
```

`subtitle: ProductName?` may hold a name or `none`. `headline` handles both:
`some(subtitle)` gives the subtitle, and `none` falls back to the name.

A field that may be `none` must still be given: a `Listing` must say
`subtitle: none` explicitly. Being allowed to leave a field out is a separate
idea, and only an `Input` has it:

```jadpo check project=input-settings file=names.jadpo hidden
type ProductName = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=input-settings file=main.jadpo
type ListProducts = Input {
    name: ProductName {
        optional: true
    }
    page_size: PageSize {
        default: 25
    }
}

type RenameProduct = Input {
    name: ProductName
    subtitle: ProductName? {
        default: none
    }
}
```

- `optional: true` lets the request leave the field out. Reading it gives
  `T?`, and a field left out reads as `none`. Only an update's `patch:` tells
  "left out" apart from "sent as `none`"
  ([Reads and writes](06-reads-and-writes.md)).
- `default: 25` fills in a value when the request leaves the field out,
  checked against the field's rules while compiling.
- `default: none` fills in `none` for a field that may be `none`.

A value that may be `none` widens as the value itself does: a
`Customer.email?` can be used where an `Email?` is expected.

## Enums
<!-- topic: enums -->

An enum is a closed list of named alternatives. Variants are always written
with their enum's name, so a reserved word may name one, other than `true`,
`false` and `none` ([Names from reserved words](#names-from-reserved-words)).

```jadpo check project=enum-values
type TicketStatus = Enum {
    open
    waiting
    closed
}

function reopen() -> TicketStatus {
    return TicketStatus.open
}
```

The three lines inside `Enum { }` are the variants. `TicketStatus.open` is a
value of the enum, written with the enum's name.

A variant can carry its own fields, which makes an enum a tagged union: each
value is exactly one variant and has only that variant's fields.

```jadpo check project=tagged-values file=names.jadpo hidden
type ReceiptId = Uuid {}

type DeclineReason = Text {
    min_length: 1
    max_length: 200
}

type OutcomeLabel = Text {
    max_length: 20
}
```

```jadpo check project=tagged-values file=main.jadpo
type PaymentOutcome = Enum {
    pending
    paid: {
        receipt_id: ReceiptId
        paid_at: Instant
    }
    declined: {
        reason: DeclineReason
    }
}

function declined_payment(reason: DeclineReason) -> PaymentOutcome {
    return PaymentOutcome.declined {
        reason: reason
    }
}

function label(outcome: PaymentOutcome) -> OutcomeLabel {
    return match outcome {
        PaymentOutcome.pending -> "pending"
        PaymentOutcome.paid -> "paid"
        PaymentOutcome.declined -> "declined"
    }
}
```

- `paid: { ... }` is a variant with two fields, and `pending` one with none.
- `PaymentOutcome.declined { reason: reason }` builds a declined payment, with
  its field.
- `label` gives each variant an arm. It doesn't read their fields, so no arm
  names them.

The only way to read a variant's fields is to `match` on it. Payload fields
have field types too, written `PaymentOutcome.declined.reason`.

An enum can't be created from text: `TicketStatus("open")` is an error.
Text from outside, such as a request body, becomes a variant only as it is
read and checked on the way in. In JSON a plain variant is its name as a
string (`"open"`), and a variant with fields is an object with a `tag`
naming the variant, plus its fields.

Enums have no methods or display labels. A variant is a name, or a name with
a block of its fields; one given a label, `open: "Open"`, is
`type.enum_label`. Wording for people comes from translations: a domain's
language files can give each value of an enum a wording, which a template
then writes out ([Enums with wording](10-configuration-and-time.md#enums-with-wording)).

## Collections
<!-- topic: collections -->

`List<T>`, `Set<T>` and `Map<K, V>` can be used as field types, parameter
types and boundary types, nested in each other or holding objects.

```jadpo check project=lists file=names.jadpo hidden
type Tag = Text {
    min_length: 1
    max_length: 30
}

type Stock = Int {
    min: 0
}
```

```jadpo check project=lists file=main.jadpo
type BasketLine = Object {
    tag: Tag
    stock: Stock
}

type Basket = Output {
    lines: List<BasketLine>
    tags: List<Tag> {
        max_length: 10
    }
}
```

A `Basket` has any number of lines, each a `BasketLine`. `max_length: 10`
allows at most 10 tags.

A collection keeps its element type: a `List<Customer.email>` is not a
`List<Email>`. Nothing converts one collection into another:
`List<Tag>(names)` is `type.constructor_input`, since only a named type is
built from a value. A named collection type is a named type, so it can be
built from a collection of its items ([Named collection construction](#named-collection-construction)).

How you build and walk them:

- **A list literal** is written in square brackets, its items taking the
  list's element type: `["urgent", "home"]`. Written where a set is
  expected, it is a set.
- **`for` walks a list** ([Logic](03-logic.md)). It walks a set too, in the
  set order below, and a map through its keys:
  `for key in map.keys(prices)`.
- **Operations.** `list.count`, `list.contains`, `list.map` and
  `list.filter` take a list. The `set.` and `map.` operations search and
  rebuild sets and maps ([Sets](19-standard-library.md#sets),
  [Maps](19-standard-library.md#maps)).
- **A map literal** is its entries in square brackets, each `key: value`,
  written where a map is expected: `["urgent": 3, "home": 1]`. `[]` there
  is the empty map, and `map.with` adds an entry to a map
  ([A map literal](#a-map-literal)).

In JSON, a `Set<T>` is an array and a `Map<K, V>` an object:

```text
{ "tags": ["urgent", "home"], "weights": { "urgent": 3, "home": 1 } }
```

- An array that repeats a value is refused where a set is expected.
- A map in an `Input` or `Output`, however deeply nested, is keyed by a type
  built on `Text` or `Uuid`, because JSON object keys are text
  (`type.map_key_boundary`). A standard named collection such as
  `LocalisedText` is sent as its own entry in the standard library says.

Sets have rules of their own:

- A set literal that repeats a value is `type.invalid_literal`.
- A list written where a named set type is expected
  (`type Tags = Set<TagName> {}`) is a set, so `[b, a]` equals `[a, b]`.
- Equal computed items collapse into one, so the compiler can't count them
  ahead of time. A set literal's `min_length` counts only its distinct
  literals, or one value when it has any items: `[a, b]` into a set type
  with `min_length: 2` is `type.invalid_literal`.

**Set order.** A set has no order your code can use: no index and no first
item. Where order matters, sort it or use a `List`. Everything that shows a
set (JSON, reports, `for`) uses one fixed order, the same in interpreted and
compiled code: by value, numbers numerically, text by Unicode code point,
enum variants in declaration order, and objects and tagged unions field by
field in declared order.

### Named collection construction

A named list, set or map type is built from a collection whose items are
already its item type. It is an ordinary construction, `Type(value)`, that
checks only the collection's own rules: the `min_length` and `max_length` of
the type and of the types it builds on. When one of them can break, the
construction takes `attempt` and an arm for each, or `invalid:` for all of
them. The declared lengths and the conditions around it prove it as they
prove any construction, and a proven one is plain.

```jadpo check project=named-collections file=types.jadpo hidden
type GuestName = Text {
    min_length: 1
    max_length: 40
}

type NoGuests = Failure {
    kind: FailureKind.invalid_value
}

type TooManyGuests = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=named-collections
type Guests = List<GuestName> {
    min_length: 1
    max_length: 12
}

type GuestBook = Set<GuestName> {
    min_length: 1
}

function guest_list(invited: List<GuestName>) fails NoGuests, TooManyGuests -> Guests {
    var guests: Guests = attempt Guests(invited) {  // any list, so both can break
        min_length: NoGuests
        max_length: TooManyGuests
    }
    return guests
}

function seated(invited: List<GuestName>) fails NoGuests, TooManyGuests -> Guests {
    if (list.count(invited) == 0) {
        reject NoGuests
    } else if (list.count(invited) > 12) {
        reject TooManyGuests
    }
    return Guests(invited)  // 1 to 12 names here
}

function signed_in(guests: Guests) -> GuestBook {
    return GuestBook(guests)  // at least one name, each kept once
}
```

- `guest_list` takes a list of any length, so both rules can break and each has
  an arm.
- `seated` checks the length with `list.count` first, so `Guests(invited)` can't
  fail.
- `signed_in` makes a set from a list that has at least one name, so
  `min_length: 1` always holds.

What each kind of construction allows:

- **The items already are the item type.** Building the collection never
  converts its items: a `Text` becomes a `GuestName` where it is built,
  each with its own arms. A collection type never stands in for another,
  so a list of a type built on `GuestName` doesn't fit either.
- **A list from a list, a map from a map.** A map's keys and values must
  both already be its own. A list is never built from a set, since a set
  has no order a list could keep.
- **A set from a set or a list.** A list's repeats collapse, and the set
  keeps the set order ([Collections](#collections)). It holds at most as many items
  as the list, so the list's length proves the set's `max_length`, and at
  least one when the list has any, so the list proves a `min_length` of 1
  and no more: two of its items might be equal.
- **From another named collection.** A narrower named collection widens
  to the one it builds on with no construction at all. One of the same
  item type that doesn't build on it is built like any value, its own
  declared lengths proving what they can.
- **Field types too.** A field type with collection rules is built the
  same way: `Party.guests(invited)`.
- **A list written in the construction** takes the collection's type and
  its length is checked while compiling, as a literal's is:
  `Guests([])` is `type.invalid_literal`.
- **Only a named type.** `List<GuestName>(invited)` stays
  `type.constructor_input`: a collection type that isn't named is never
  built from a value.

Passing a collection whose items aren't the item type yet is
`type.constructor_input`, and its `next` says where to build them:

```jadpo check project=e-named-collection-items expect=type.constructor_input
type GuestName = Text {
    min_length: 1
}

type Guests = List<GuestName> {
    min_length: 1
}

type RawName = Text {}

type NoGuests = Failure {
    kind: FailureKind.invalid_value
}

function guest_list(invited: List<RawName>) fails NoGuests -> Guests {
    var guests: Guests = attempt Guests(invited) {
        min_length: NoGuests
    }
    return guests
}
```

```text output
error: `Guests` can't be built from `List<RawName>`
 --> main.jadpo:16:41
   |
16 |     var guests: Guests = attempt Guests(invited) {
   |                                         ^^^^^^^ this is `List<RawName>`
  reason: `Guests` is a list of `GuestName`, and this is a list of `RawName`. Building a `Guests` checks only the list's own rules; it never converts the items.
  next: Build each item as a `GuestName` where it is made, so the list is a `List<GuestName>` (agent)
  rule: type.constructor_input
  help: https://jadpo.dev/docs/errors/type.constructor_input

check failed: 1 error, 1 file
```

A set where a named list is needed is the same error:

```jadpo check project=e-named-collection-set expect=type.constructor_input
type GuestName = Text {
    min_length: 1
}

type Guests = List<GuestName> {
    min_length: 1
}

type NoGuests = Failure {
    kind: FailureKind.invalid_value
}

function guest_list(invited: Set<GuestName>) fails NoGuests -> Guests {
    var guests: Guests = attempt Guests(invited) {
        min_length: NoGuests
    }
    return guests
}
```

```text output
error: `Guests` can't be built from `Set<GuestName>`
 --> main.jadpo:14:41
   |
14 |     var guests: Guests = attempt Guests(invited) {
   |                                         ^^^^^^^ this is `Set<GuestName>`
  reason: `Guests` is a list of `GuestName`, and this is a set. A set has no order a list could keep, so a list is built only from a list.
  next: Keep the items in a `List<GuestName>` where they are collected (agent)
  rule: type.constructor_input
  help: https://jadpo.dev/docs/errors/type.constructor_input

check failed: 1 error, 1 file
```

### A map literal

A fixed table, such as the surcharge delivery to each region adds to an
order, is a map written out in the code. Its entries go in square
brackets, each a key, a colon and a value, separated by commas as a list's
items are. Here a constant holds the surcharges, read through a library
function:

```jadpo check project=map-literal
type DeliverySurcharge = Percentage {
    min: 0%
}

type Region = Enum {
    mainland
    islands
    overseas
}

type Surcharges = Map<Region, DeliverySurcharge> {
    min_length: 1
}

library delivery {
    constant surcharges: Surcharges = [
        Region.mainland: 0%,
        Region.islands: 15%,
        Region.overseas: 40%
    ]

    /// What delivery to a region adds to an order.
    function surcharge(region: Region) -> DeliverySurcharge {
        var found: DeliverySurcharge = match map.get(surcharges, region) {
            some(surcharge) -> surcharge
            none -> 0%
        }
        return found
    }
}
```

```jadpo check project=map-literal file=main.test.jadpo
test "each region's delivery surcharge" {
    assert delivery.surcharge(Region.mainland) == 0%
    assert delivery.surcharge(Region.islands) == 15%
    assert delivery.surcharge(Region.overseas) == 40%
    assert delivery.surcharges == [Region.overseas: 40%, Region.islands: 15%, Region.mainland: 0%]  // in any order
}
```

- `Map<Region, DeliverySurcharge>` maps each region to its surcharge.
- `Region.mainland: 0%` is one entry, its key and its value.
- `map.get(surcharges, region)` looks a region up. A map may not hold the key,
  so the `match` handles `some(surcharge)` and `none`.

The rules of a map literal:

- **Where a map is expected.** A map literal takes the map type its place
  expects, as a list literal takes a list's: a `var`'s or constant's
  declared type, a field, an argument or a `return`. Its keys and values
  are typed as the map's, so `"rye": 450` where a `Map<Loaf, Stock>` goes
  checks `"rye"` against `Loaf`'s rules while compiling.
- **Each key is written out.** A key is a literal of the key type, such as
  `"rye"`, `12` or a `Uuid`'s text, or an enum variant, `Region.islands`.
  A variable, a parameter, a constant or a call as a key is refused
  (`type.map_literal_key`), and its next step writes `map.with` instead:
  `[loaf: 3]` would read as the text `"loaf"`. So every key is known while
  compiling.
- **Each key once.** A key written twice, or two keys that are one value
  of the key type, such as a `Uuid` written in capitals and in small
  letters, is `type.invalid_literal`, as a set literal's repeat is. No
  entry silently replaces another.
- **A value is any expression** of the value type, worked out in the
  order written, and broken onto lines of its own as a list's items are.
- **A named map's rules.** A literal written where a named map type is
  expected is checked against its `min_length` and `max_length` while
  compiling, as `[]` is.
- **Nothing else changes.** A map literal is a `Map` like any other: its
  order is the canonical order of its keys, whatever order it is written
  in, and it is sent as a JSON object ([Collections](#collections)).

A key that isn't written out is refused, and its edit starts from the
entries that are and adds it with `map.with`:

```jadpo check project=e-map-literal-key expect=type.map_literal_key
type Loaf = Text {
    min_length: 1
}

type Stock = Int {
    min: 0
}

function first_delivery(loaf: Loaf) -> Map<Loaf, Stock> {
    return ["rye": 12, loaf: 3]
}
```

```text output
error: `loaf` can't be a map literal's key
 --> main.jadpo:10:24
   |
10 |     return ["rye": 12, loaf: 3]
   |                        ^^^^ not a literal or a variant
  reason: A map literal's keys are written out, each a literal of the key type or an enum variant, so every key is known while compiling and none can repeat another. Written as a key, `loaf` could be read as the text `"loaf"`.
  next: Add this entry with `map.with` instead (agent)
  fix:
    10 - return ["rye": 12, loaf: 3]
    10 + return map.with(["rye": 12], loaf, 3)
  rule: type.map_literal_key
  help: https://jadpo.dev/docs/errors/type.map_literal_key

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

## When one type can stand in for another
<!-- topic: when-one-type-can-stand-in-for-another -->

A value can be used where its own type is expected, and where a type it
widens to is expected. Widening means stepping from a type to the more
general one it was declared from. Going the other way always goes through a
constructor. With `Customer` and `Supplier` entities that each have an
`email: Email` field:

| You have | Where `Customer.email` is expected | Where `Email` is expected | Where `Text` is expected |
|---|---|---|---|
| `Customer.email` | yes | yes, it widens | no |
| `Supplier.email` | no | yes, it widens | no |
| `Email` | only through `Customer.email(...)` | yes | no |
| `Text` | only through `Customer.email(...)` | only through `Email(...)` | yes |

- **Widening** follows declared steps only: a field type to its declared type,
  a named type to the named type it builds on.
- **No silent narrowing.** Going from a general type to a specific one always
  goes through a constructor, which re-checks the rules.
- **Same shape is not same type.** Two objects with identical fields are still
  different types.
- **Nothing unwraps.** A named type never becomes its built-in
  representation, except where arithmetic and comparison operators work on
  it.

`Customer.id` and `Supplier.id` stay distinct even when both are version 4
UUIDs. A function that genuinely accepts either takes an enum whose
variants carry each one, which keeps the choice explicit. Your own code has
no generics or unions ([Generic code](03-logic.md#generic-code)).

## Values never change
<!-- topic: values-never-change -->

Every value is immutable. Passing a value to a function or returning it never
lets anyone else change it. A local declared with `var mut` can be pointed at a
new value of the same type, but fields cannot be assigned: to change an object,
build a new one.

```jadpo check project=values file=names.jadpo hidden
type ProductName = Text {
    min_length: 1
    max_length: 120
}

type Stock = Int {
    min: 0
}
```

```jadpo check project=values file=main.jadpo
type Product = Object {
    name: ProductName
    stock: Stock
}

function restock(product: Product, stock: Stock) -> Product {
    return Product {
        name: product.name
        stock: stock
    }
}
```

## Typed holes
<!-- topic: typed-holes -->

Where you don't know which value goes in a place, write `_` there and run
`jadpo check`. The answer is the error `type.hole`: the type the place
requires, written as the code would write it, and up to five values that
fit, closest first, with the edit that writes the closest.

```jadpo check project=typed-holes expect=type.hole
type BookTitle = Text {
    max_length: 200
}

type Book = Object {
    title: BookTitle
    author: PersonName
}

function shelve(title: BookTitle, author: PersonName) -> Book {
    return Book {
        title: title
        author: _
    }
}
```

```text output
error: `_` stands for a `PersonName`
 --> main.jadpo:13:17
   |
13 |         author: _
   |                 ^ a `PersonName` goes here
  reason: `PersonName` is an object: `PersonName { given: GivenName, family: FamilyName? }`. In scope, `author` fits.
  next: Write `author` (agent)
  fix:
    13 - author: _
    13 + author: author
  rule: type.hole
  help: https://jadpo.dev/docs/errors/type.hole

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

- **Where it goes.** `_` stands where a value goes: an argument, a field
  of an object being built, a `return`, a `var`'s value or a `set:` line.
  It is never a type or a pattern; in a `match` arm's pattern `_` is the
  wildcard, as before.
- **What fits, closest first.** The locals and parameters in scope,
  nearest first; their fields, one level down (`input.name`); the
  constants the code can read; `clock.now` where the code may read the
  clock; then a standard operation or a library function whose result
  fits and whose every argument is a value in scope, written with them,
  fewest arguments first. An operation that can fail needs `attempt`, so
  it isn't offered.
- **When nothing fits.** An object is written out with a `_` for each
  field that can't be `none` and `none` for the rest, so the next check
  answers each of those holes in turn; a standard type's next step names
  `jadpo help <Type>`.
- **Where nothing says the type**, as in `_ + 1` or `_.count`, the error
  says so: declare the value with its type first, `var name: Type = _`.
- **It can never ship.** A hole is an error like every other finding and
  can't be declined, so a project holding one never checks, runs its
  tests or builds, and the code around it isn't reported unused while it
  is there.

`jadpo check --json` gives the type as `expected` and the values as
`fits`, each with its text, its type and the edit that writes it, and
hovering over the `_` in the editor shows the same.

## What is built
<!-- topic: values-and-types-built -->

| Feature | Status |
|---|---|
| Everything else on this page | Built. |
| `OAuthGrant` and the `Document` base | Built: `OAuthGrant`, written only in a connection's `credential:` ([OAuth grants](11-integrations.md#oauth-grants)); and the `Document` base, `type X = Document { ... }` in a domain's `documents/`, rendered by `documents.html` ([Documents](16-built-in-services.md#documents)). |
| `FileUpload` and `UploadSlot` | Built: only the runtime makes an `UploadSlot`, which an action gives a client and a program reads as `token` and `max_size`, and as optional `url` on a plain slot or `part_size` and `parts_url` on one in parts. A `FileUpload` is text on the wire, sent in an `Input` and set on a `File` field by a write ([Uploading](16-built-in-services.md#uploading)). |
| `BatchRun`, `BatchProgress`, `RowProblem`, `ImportSummary`, `ExportSummary`, `File` and `FileContents` | Built: only the runtime builds one. A program reads the batch types' fields, and an entity field keeps a `BatchRun` or a `File` as its JSON; a program reads no part of a `File` or a `FileContents`, which is `type.field_on_non_record`, and a `File` a route sends goes out as a signed link ([Downloading](16-built-in-services.md#downloading)). |

## Errors

Every error this page's rules produce. Each page has an example that
triggers it and the compiler's actual output.

- [`type.mismatch`](../errors/type.mismatch.md)
- [`type.hole`](../errors/type.hole.md)
- [`type.sibling_mismatch`](../errors/type.sibling_mismatch.md)
- [`type.primitive_signature`](../errors/type.primitive_signature.md)
- [`type.invalid_literal`](../errors/type.invalid_literal.md)
- [`type.constructor_input`](../errors/type.constructor_input.md)
- [`type.constructor_argument_count`](../errors/type.constructor_argument_count.md)
- [`type.missing_field`](../errors/type.missing_field.md)
- [`type.field_unproved`](../errors/type.field_unproved.md)
- [`type.rule_outside_object`](../errors/type.rule_outside_object.md)
- [`type.rule_name_taken`](../errors/type.rule_name_taken.md)
- [`type.rule_not_condition`](../errors/type.rule_not_condition.md)
- [`type.rule_outside_fields`](../errors/type.rule_outside_fields.md)
- [`type.unknown_field`](../errors/type.unknown_field.md)
- [`type.duplicate_field`](../errors/type.duplicate_field.md)
- [`type.not_record`](../errors/type.not_record.md)
- [`type.field_on_non_record`](../errors/type.field_on_non_record.md)
- [`type.nullable_selection`](../errors/type.nullable_selection.md)
- [`type.redundant_nullability`](../errors/type.redundant_nullability.md)
- [`type.unknown_enum_variant`](../errors/type.unknown_enum_variant.md)
- [`type.missing_variant_field`](../errors/type.missing_variant_field.md)
- [`type.unknown_variant_field`](../errors/type.unknown_variant_field.md)
- [`type.duplicate_variant_field`](../errors/type.duplicate_variant_field.md)
- [`type.enum_empty`](../errors/type.enum_empty.md)
- [`type.enum_label`](../errors/type.enum_label.md)
- [`type.duplicate_variant`](../errors/type.duplicate_variant.md)
- [`type.unknown_setting`](../errors/type.unknown_setting.md)
- [`type.setting_value`](../errors/type.setting_value.md)
- [`type.constraint_base`](../errors/type.constraint_base.md)
- [`type.constraint_repeated`](../errors/type.constraint_repeated.md)
- [`type.constraint_contradiction`](../errors/type.constraint_contradiction.md)
- [`type.constraint_loosened`](../errors/type.constraint_loosened.md)
- [`type.invalid_pattern`](../errors/type.invalid_pattern.md)
- [`type.decimal_scale_required`](../errors/type.decimal_scale_required.md)
- [`type.unit_as_number`](../errors/type.unit_as_number.md)
- [`type.optional_outside_input`](../errors/type.optional_outside_input.md)
- [`type.any_object_outside_input`](../errors/type.any_object_outside_input.md)
- [`type.reserved_field_name`](../errors/type.reserved_field_name.md)
- [`type.reserved_variant_name`](../errors/type.reserved_variant_name.md)
- [`type.base_outside_declaration`](../errors/type.base_outside_declaration.md)
- [`type.not_a_type`](../errors/type.not_a_type.md)
- [`type.type_argument_count`](../errors/type.type_argument_count.md)
- [`type.copy_into_input`](../errors/type.copy_into_input.md)
- [`type.absent_field`](../errors/type.absent_field.md)
- [`type.copy_clash`](../errors/type.copy_clash.md)
- [`type.copy_cycle`](../errors/type.copy_cycle.md)
- [`type.map_key_boundary`](../errors/type.map_key_boundary.md)
- [`type.map_literal_key`](../errors/type.map_literal_key.md)
- [`syntax.type_parent_required`](../errors/syntax.type_parent_required.md)
- [`syntax.type_block_required`](../errors/syntax.type_block_required.md)
- [`syntax.variable_type_required`](../errors/syntax.variable_type_required.md)

### Habits from other languages

People and agents write constructs from other languages out of habit. Each
has an error of its own that names the habit and the Jadpo form, with an
edit. Parsing carries on as if the Jadpo form had been written, so a line
gives one error. When the Jadpo form only renames or drops words, the rest
of the project is checked too. The list of habits is
`jadpo_syntax::habits`, and
[Habits from other languages](03-logic.md#habits-from-other-languages) on
the Logic page explains how a line shows one error at a time.

- [`syntax.string_quotes`](../errors/syntax.string_quotes.md)
- [`syntax.type_keyword`](../errors/syntax.type_keyword.md)
- [`syntax.collection_type`](../errors/syntax.collection_type.md)
- [`syntax.nullable_type`](../errors/syntax.nullable_type.md)
- [`syntax.null_coalescing`](../errors/syntax.null_coalescing.md)
- [`syntax.optional_chaining`](../errors/syntax.optional_chaining.md)
- [`syntax.new_keyword`](../errors/syntax.new_keyword.md)
- [`type.foreign_type`](../errors/type.foreign_type.md)
- [`type.foreign_value`](../errors/type.foreign_value.md)
