---
title: Standard library
area: 19
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Standard library
<!-- topic: standard-library (was language-gaps-this-page-depends-on, scenario-applications) -->

The standard library is what every program can use without declaring or
importing it: types such as `Money`, and operations on them such as
`list.count(items)`. [Standard types](https://jadpo.dev/docs/types) lists every
type. This page lists the operations, and explains the types that need more
than their own page.

You call an operation through its namespace, which is named for what it works
on: `list.count(items)`, never `count(items)`. The operations on geometry and
AI are on the [Geospatial](20-geospatial.md) and [AI](21-ai.md) pages. If
something you expect isn't here, [What's left out on
purpose](#whats-left-out-on-purpose) says what to use instead.

| Namespace | Holds | Operations | Defined in |
|---|---|---|---|
| `list` | Operations on `List<T>` | 26 (4 from Values and types) | This page and [Collections](02-values-and-types.md#collections); inline functions in [Passing functions](03-logic.md#passing-functions) |
| `set` | Operations on `Set<T>` | 7 | This page |
| `map` | Operations on `Map<K, V>` | 10 | This page |
| `range` | Operations on `Range<T>` and the ranges built on it | 3 | This page |
| `integer` | Operations on values built on `Int` | 5 (1 from Logic) | This page and [Logic](03-logic.md) |
| `decimal` | Operations on values built on `Decimal` | 13 (1 from Logic) | This page and [Logic](03-logic.md) |
| `money` | `Money`, its rates and discounts | 10 | This page |
| `postal` | A UK postcode's parts | 7 | This page |
| `phones` | A phone number's region, calling code and kind | 3 | This page |
| `units` | Physical quantities, `DataSize` and `Bitrate` | 3 | This page |
| `text` | Operations on text, and `parse`, `format` and `from` for every standard type | 30 | This page |
| `bytes` | Joining bytes | 1 | This page |
| `hash` | SHA-256 digests | 1 | This page |
| `encoding` | Bytes as text and back | 9 | This page |
| `crypto` | Encryption, passwords, signatures, message authentication | 13 | This page |
| `random` | Tokens, codes, shuffles; actions only | 5 | This page |
| `json` | One JSON document in memory, and large JSON lists through batches | 4 | This page; the batch forms in [Batches](12-jobs-and-events.md#batches) |
| `csv` | CSV files, read and written through batches | 2 | [Batches](12-jobs-and-events.md#batches) |
| `tsv` | TSV files, CSV's tab-separated form | 2 | [Batches](12-jobs-and-events.md#batches) |
| `json_lines` | JSON Lines files, one value per line | 2 | [Batches](12-jobs-and-events.md#batches) |
| `icalendar` | Calendar files of `CalendarEvent`s | 1 | This page |
| `temporal` | Instants, dates, local times, zones, formats, recurrence | 24 (21 from Dates and times) | [Zones and local times](10-configuration-and-time.md#zones-and-local-times) and this page |
| `locale` | Choosing a supported locale, and which way its text runs | 2 | [Choosing a locale from a request](10-configuration-and-time.md#choosing-a-locale-from-a-request) and [Text direction](10-configuration-and-time.md#text-direction) |
| `colour` | Converting `Colour` between spaces, contrast | 5 | This page |
| `web` | Building URLs, address blocks | 3 | This page |
| `semver` | Version ranges | 1 | This page |
| `names` | A name as the public registry writes it | 1 | This page |
| `media` | Fitting dimensions | 1 | This page |
| `markup` | Markdown and HTML, made safe | 3 | This page |

There are 197 operations in all. Operators are counted apart, in [the standard
operator table](#the-standard-operator-table).

Every standard type also has the same small set of operations for reading,
showing, sending and storing it, which isn't counted for each type ([What every
standard type can do](#what-every-standard-type-can-do)).

[What is built](#what-is-built) says which parts work today, and the [design
notes](notes/19-standard-library.md) say why each part of this page is the way
it is.

## How standard types are named, and what is left out
<!-- topic: the-standard-types (was shared-vocabulary-types) -->

[Standard types](https://jadpo.dev/docs/types) lists every standard type, from
A to Z and by group. Each has a page saying what it is and how to make one, and
so does each part it names, such as `IdentityDocument`'s
`IdentityDocumentKind`. GeoJSON's `Feature` and `FeatureCollection` are
explained on the [Geospatial](20-geospatial.md) page.

If the type you want isn't there, it may be part of another type, or left for
your app to define. Three things are worth knowing before you look:

- **Identifiers from one country are ordinary standard types.** Their names say
  the country, as in `UkSortCode`, `UsSsn` and `NhsNumber`, so they don't
  clash.
- **Gender and sex at birth are left out.** They are contested, and they are
  personal data, so your app models them deliberately. [Personal
  data](15-personal-data.md) treats them as sensitive.
- **A quantity is stored in its SI base unit.** You choose a unit when you make
  the value and when you show it. `units.of(5, LengthUnit.mile)` holds metres,
  and `text.format(distance, locale:, unit: LengthUnit.mile)` shows miles. So
  two lengths compare correctly whatever units they were made in, and each
  takes one `numeric` column.

The [design notes](notes/19-standard-library.md#shared-vocabulary-types) say
why Jadpo defines these types itself.

### How standard types are named

A standard type's name says exactly what it is, so it doesn't take a word your
app needs for something else. The name is the first of these that fits:

1. The defining standard's own term, qualified until only one meaning is left:
   `PostalAddress`, `RecurrenceRule`, `ProblemDetails`.
2. The noun, qualified by what it holds: `DateRange`, `DataSize`, `ImageDimensions`.

A bare word is used only when an app that uses it means the standard thing, as
with `Price`, `Area`, `Mass` and `Currency`, or for a container that takes a
type, such as `Range<T>`. So it is `CountrySubdivision`, because `Subdivision`
could be a housing subdivision, and `UnitQuantity`, because `Quantity` could be
an order line's count. The same rule gives `SecretText`, `NetworkPort`,
`WritingScript` and `WebOrigin`. A time interval is `InstantRange`.

`Point` and `Length` are two exceptions, so that geography and quantities read
naturally (`var shelf: Length = 2metre`). A few built-in names older than the
rule also stay: `File`, `Page` and `Access`.

### Types that aren't on the list

Some types you might look for are part of another type. A unit belongs to its
quantity type, a type named for one use is the general type, and duplicates are
one type. Formats, and records that belong to an app, are left out:

| What | Became |
|---|---|
| Units (`Metre`, `Mile`, `Kilogram`, `Pound`, `Celsius`, `Litre`, `KilowattHour`, every `...Unit` enum and 17 more) | The quantity type, with a unit at construction and display |
| Roles: `Height`, `GeoDistance` · `FloorArea` · `WindSpeed` · `BodyTemperature` · `BarometricPressure` · `MediaDuration` · `DateOfBirth`, `ExpiryDate` · `CountryOfOrigin` · `UsState`, `Region` · `Salary` | `Length` · `Area` · `Speed` · `Temperature` · `Pressure` · `Duration` · `CalendarDate` · `Country` · `CountrySubdivision` · `Money`: a field of the general type |
| Duplicates: `Timestamp`, `Uri`, `Ipv4Address`, `Ipv6Address`, `HexColour`, `HslColour`, `Sha256`, `UuidV7`, `Point3D`, `CountryAlpha3`, `LanguageAlpha3`, `UkPostcode`, `UsZipCode`, `UkNumberPlate`, `EuVatNumber`, `UkVatNumber`, `TimeRange`, `MinorUnits`, `MediaType`, `ImageFormat` | The one standard type each duplicates |
| Also folded in review: `AddressLine`, `BarcodeSymbology`, `DoseFrequency`, `FlightDesignator`, `GitSha`, `Gtin`, `HttpHeaders`, `Humidity`, `PackageDimensions`, `PackageName`, `PhysicalQuantity`, `UnitOfMeasure`, `Ucum`, `Proportion`, `QueryString`, `SubtitleTrack`, `UkBankAccount`, `WebhookSignature`, `WindDirection`, `CarbonDioxideEquivalent` | `PostalAddress`, `Barcode`, `DosageInstruction`, `FlightNumber`, `GitRef`, `Ean13`, `HttpHeaderName`, `Percentage`, `Dimensions`, `PackageUrl`, `UnitQuantity` (three), `Ratio`, `Url`, `SubtitleCue`, `BankAccount`, `Hmac`, `Bearing`, `Mass` |
| Formats: `Hex`, `Base64`, `Wkt`, `Json`, `CsvDialect`, `MessageFormat`, `VCard`, `OtpAuthUri`, `CssLength` | Out: `encoding.` and `json.` operations |
| Application entities: `Recipe`, `HotelStay`, `OrderStatus`, `PaymentStatus`, `Consent`, `SensorReading`, `StoredFile`, `UserId`, `Allergy` and 31 more | Out: an application's own records |
| `Gender`, `SexAtBirth`, `Cvv` | Out: sensitive (a CVV is never stored) |
| `HashAlgorithm`, `KeyAlgorithm`; `SessionId`; `AcceptLanguage` | Out: no algorithm choices; the runtime's ([Sign-in and identity](08-identity.md)); a call, `locale.from_accept_language` |
| Niche, silly, or a maybe with no published standard | Out: 729 entries, a package's to define |

### What's left out on purpose

Some things you might reach for aren't in the standard library. Each has a
reason, and something to use instead:

| Left out | Why | Instead |
|---|---|---|
| Generic functions in your own code | They bring type-parameter errors for agents to fight | The standard library stays generic |
| `reduce`, `fold` | A second way to accumulate | `for` with `var mut`; `list.sum` |
| Comparators | A key expresses every order, and an inconsistent comparator differs by target | `sort_by`, `reverse` |
| `items[i]` | Out of range needs an arm or a defect | `list.at` gives `T?` |
| Regular expressions as calls | A pattern is a type's rule, in linear time | `pattern:` and construction ([Values and types](02-values-and-types.md)) |
| Graphemes | They'd disagree with `max_length` and PostgreSQL, and change with each Unicode version | Code points |
| Dynamic keys on records | A field is its own type and carries its own policy and marks | `Map` |
| A dynamic JSON value | Nothing Jadpo is meant for needs one | `json.read(..., as:)`; `Text` to pass on |
| CSV in memory | One way to read rows | `csv.read` through a store |
| MD5, SHA-1 | Broken | A package |
| Bitwise operations | Flags read better as a set; device formats belong in their package | `Set<Enum>` |
| Fetching exchange rates | Outside data with a time and a source | A provider package; `money.convert` applies a rate the app holds |
| Gender, sex at birth | Contested, and personal data | The app's own type, marked sensitive ([Personal data](15-personal-data.md)) |
| CMYK and print colour | Needs a colour profile | A package on the standard `Colour` |
| Training models | Needs GPUs, datasets and long jobs | A package or an outside service |
| Aliases (`size` for `count`) | One obvious name each | The name this page gives |

## What every standard type can do
<!-- topic: every-standard-type-meets-one-contract -->

Every standard type is made, read from text, sent, stored and shown in the same
way. Once you know how one works, you know them all. Some types have operations
of their own as well ([Extras beyond the
baseline](#extras-beyond-the-baseline)).

Here is a time zone, read from text, written back and shown to a person.
Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=contract-first
type NotAZone = Failure {
    kind: FailureKind.invalid_value
}

test "a zone is read, written and shown one way" {
    var zone: Zone = attempt text.parse("Europe/London", as: Zone) {
        malformed: NotAZone
    }
    assert zone == Zone.europe_london
    assert text.from(zone) == "Europe/London"
    assert text.format(zone, locale: Locale.en_gb) == "UK Time"
}
```

`Zone`, `Locale` and `text.` are built in, so nothing is imported.

| Line | What it does |
|---|---|
| `type NotAZone = Failure {` | Declares the failure this example uses for text that isn't a zone |
| `var zone: Zone = attempt text.parse("Europe/London", as: Zone) {` | Reads the text as a `Zone`. Reading can fail, so it needs `attempt` |
| `malformed: NotAZone` | Says which failure to give when the text isn't a zone |
| `assert zone == Zone.europe_london` | The value read is the same one you would write in code |
| `assert text.from(zone) == "Europe/London"` | `text.from` writes the form `text.parse` reads back |
| `assert text.format(zone, locale: Locale.en_gb) == "UK Time"` | `text.format` writes what a person in that locale expects to see |

These are the operations every standard type has. The rest of this page calls
them the baseline:

| Baseline | What it is | Where a type has none |
|---|---|---|
| Construct and validate | From its parts (`PostalCode(raw)`, `Money` from `money.from_minor`), and from text with `text.parse(raw, as: T)`; each failure named by the rule it breaks, `malformed` for text that isn't the type at all | Never: every type has both |
| `format` for people | `text.format(value, locale:)`, giving `PresentationText`, through CLDR where the locale matters (an address's line order, a name's order, a quantity's unit) | Every type has one |
| Canonical text | `text.from(value)`: E.164, ISO codes, `#rrggbb`, ISO 8601, `pkg:` URLs; the form `text.parse` reads back | Types with no single text form (`PostalAddress`, `PersonName`); asking is a compile error |
| JSON | One shape, read and written by `json.read`, `json.write` and every route | Never |
| Storage | One shape: a column type, or named columns for an object (`Money`'s two) | Never |
| `==`, and order | `==` on every type; `<` and `sort_by` where the type is ordered (quantities of one kind, `Money` of one currency, times, `SemanticVersion`, `Percentage`) | Order only where it means something |
| Conversions at named edges | `geo.from_lng_lat`, `units.in`, `Isbn` 10 to 13, `MaskedCardNumber` from a `PaymentCardNumber` | Only where the type has another form |

Some standard types take another type (`Range<T>`), or are a choice between
types (`Discount`, an [enum with data](02-values-and-types.md#enums)), a
built-in type with limits of its own (`TaxRate`), or a named collection
(`RichText` is a list, `LocalisedText` a map). A named collection is built,
sent and read as one your app declares is. An object or a choice is stored in
named columns, one or more for each part ([How a standard value is sent, stored
and shown](#how-a-standard-value-is-sent-stored-and-shown)).

`jadpo suggest` finds code that does by hand what a standard type already does
([Suggestions](14-tooling.md#suggestions)).

The same operations work on your own types. Here a form sends a quantity as
text, and the time of an order goes into a log line:

```jadpo check project=contract
type OrderedAt = Instant {}

type LogText = Text {}

type FormText = Text {}

type Quantity = Int {
    min: 1
    max: 12
}

type QuantityUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type QuantityTooLarge = Failure {
    kind: FailureKind.invalid_value
}

/// The quantity a form sent: text that may not be a number at all
/// (`malformed`), or a number outside `Quantity`'s rules.
function quantity_from(raw: FormText) fails QuantityUnreadable, QuantityTooLarge -> Quantity {
    var quantity: Quantity = attempt text.parse(raw, as: Quantity) {
        malformed: QuantityUnreadable
        invalid: QuantityTooLarge
    }
    return quantity
}

/// When an order was placed, as a log line writes it.
function placed_text(at: OrderedAt) -> LogText {
    return LogText(text.from(at))
}
```

`quantity_from` names two failures, because text can be wrong in two ways:
`malformed` when it isn't a number at all, and `invalid` when it is a number
outside `Quantity`'s limits. `placed_text` can't fail, since every `Instant`
has a text form.

The tests show both failures, then some values as people read them:

```jadpo check project=contract file=main.test.jadpo
test "standard values are read, written and shown one way" {
    var ordered_quantity: Quantity = attempt quantity_from("4")
    assert ordered_quantity == 4
    assert quantity_from("13") fails QuantityTooLarge
    assert quantity_from("four") fails QuantityUnreadable
    assert placed_text("2026-10-25T09:30:00Z") == "2026-10-25T09:30:00Z"
    assert text.from(Zone.europe_london) == "Europe/London"
    assert text.format(Weekday.monday, locale: Locale.fr_fr) == "lundi"
    assert text.format(90m, locale: Locale.en_gb) == "1 hour, 30 minutes"
    assert text.format(Locale.fr_fr, locale: Locale.en_gb) == "French (France)"
}
```

### Extras beyond the baseline

Many groups of types have more operations than the baseline. Each has its full
table further down this page ([All operations](#all-operations)):

| Group | Extras | Count |
|---|---|---|
| Money and payments | `money.from_minor`, `of`, `minor`, `currency`, `sum`, `allocate`, `split`, `convert` (with a given `ExchangeRate`, never fetched), `mask` (a `MaskedCardNumber` from a `PaymentCardNumber`), `apply_discount` (a `Discount` off a `Price`) | 10; arithmetic by the operator table |
| Physical quantities, `DataSize`, `Bitrate` | `units.of`, `in`, `sum`; operators within a kind and the defined products and quotients | 3 |
| Time and calendar | The 21 from [Dates and times](10-configuration-and-time.md#time-types), plus `temporal.occurrences`, `temporal.open_at` and `temporal.period_between`; `CalendarPeriod` arithmetic by the operator table | 3 new |
| Ranges (`Range<T>`, `DateRange`, `InstantRange`) | `range.contains`, `range.overlaps`, `range.intersection` | 3 |
| Colour | `colour.from_hsl`, `from_oklch`, `mix`, `with_lightness`, `contrast` (WCAG 2) | 5 |
| Security | `crypto`, with `sign`, `verify_signature`, `verify_jwt` and `verify_totp` | 13 |
| Web | `web.with_query(url, entries)`, `web.resolve(base, relative)`, `web.cidr_contains(range, address)` | 3 |
| Software | `semver.satisfies(version, range)`, `names.registry_part(name)` | 2 |
| Media | `media.fit(dimensions, within:)`, keeping the aspect ratio | 1 |
| Postal codes | `postal.outward_code`, `inward_code`, `area`, `district`, `sub_district`, `sector` and `unit`: a UK postcode's parts by Royal Mail's format | 7 |
| Phone numbers | `phones.region`, `calling_code` and `kind` | 3 |
| Text formats | `markup.to_html`, `rich_to_html`, `to_plain_text`; `text.pick` with fallback. `Html` is always safe: its construction sanitises | 4 |
| Geometry | `geo.distance`, `length`, `bearing`, `area`, `intersects`, `contains`, `within`, `centroid`, `bounding_box`, the constructions and WKT's two | [Geospatial](20-geospatial.md) |
| AI (`Vector`, `Embedding`, `ChatMessage`) | `ai.generate`, `stream`, `embed`, `embed_all`, `distance` | [AI](21-ai.md) |
| Other people and places types, identity numbers, commerce codes, health, travel, other | Baseline only: each identifier's check digit or pattern is its construction | |

### Rules across a type's parts

Some standard types have parts that limit each other: a range can't start after
it ends. Each limit is a named rule, exactly as on an object type you declare
([Rules across fields](02-values-and-types.md#rules-across-fields)). When you
build such a value, either the compiler can see that the rule holds, or you
write an `attempt` that says what happens when it doesn't.

These are the rules, in the order they are checked, which is also the order
OpenAPI lists them in:

| Type | Rule | What it holds |
|---|---|---|
| `InstantRange`, `DateRange`, `Range<T>` | `start_not_after_end` | `start <= end`; an open end of a `Range<T>` keeps it |
| `IsoWeek` | `week_in_year` | week 53 only in a year with 53 ISO weeks |
| `CalendarEvent` | `days_or_times` | both days and no start, end or zone, or all three and no days |
| | `last_day_not_before_first` | `last_day >= first_day` |
| | `end_after_start` | `end > start` |
| | `recurrence_from_start` | the recurrence starts on `first_day`, or at `start` in `zone` |
| `PostalAddress` | `postal_code_of_country` | `postal_code`, where it has one, in its `country`'s form |
| `IdentityDocument` | `number_of_kind_and_country` | `number` in the form of its `kind` from its `country` |
| `PassportNumber`, `DrivingLicenceNumber`, `TaxId`, `VatNumber` | `number_of_country` | `number` in its `country`'s form |
| `ContentRating` | `rating_of_scheme` | `rating` one of its `scheme`'s categories |
| `Timecode` | `frames_within_rate` | `frames` below the rate's whole frames a second |
| | `drop_frame_rate` | drop-frame only at 30000/1001 and 60000/1001 |
| | `frame_not_dropped` | never a label drop-frame counting skips |
| `SubtitleCue` | `start_not_negative` | `start >= 0ms` |
| | `end_after_start` | `end > start` |
| | `text_without_arrow` | `text` holds no `-->` |
| `Rating` | `best_above_worst` | `best > worst` |
| | `value_on_scale` | `worst <= value and value <= best` |
| `BloodPressure` | `diastolic_below_systolic` | `diastolic < systolic` |
| `MapTile` | `within_zoom` | `x` and `y` each below 2 to the `zoom` |
| `TokenUsage` | `cached_within_input` | `cached <= input`, where it is given |
| `PasswordPolicy` | `min_not_above_max` | `min_length <= max_length` |
| `BoundingBox` | `south_not_above_north` | `south <= north` |
| `Polygon` | `rings_valid` | each ring closed and simple, no rings touching, holes inside the outer ring, every edge under half the globe ([Polygons are valid when built](20-geospatial.md#polygons-are-valid-when-built)) |
| | `altitudes_agree` | every position with an altitude, or none ([Altitudes are all or nothing](20-geospatial.md#altitudes-are-all-or-nothing)) |
| `LineString`, `MultiPoint`, `MultiLineString`, `MultiPolygon` | `altitudes_agree` | every position with an altitude, or none, a multi-geometry's parts with each other ([Altitudes are all or nothing](20-geospatial.md#altitudes-are-all-or-nothing)) |

Here are both ways to build a slot from the times of two bookings:

```jadpo check project=standard-rules
type SlotBackwards = Failure {
    kind: FailureKind.invalid_value
}

/// A slot from one booking's start to another's end.
function combined_slot(
    earlier_booking: InstantRange,
    later_booking: InstantRange
) fails SlotBackwards -> InstantRange {
    return attempt InstantRange {
        start: earlier_booking.start
        end: later_booking.end
    } {
        start_not_after_end: SlotBackwards
    }
}

/// The same, refused before it is built.
function combined_slot_checked(
    earlier_booking: InstantRange,
    later_booking: InstantRange
) fails SlotBackwards -> InstantRange {
    if (later_booking.end < earlier_booking.start) {
        reject SlotBackwards
    }
    return InstantRange {  // the condition proves `start_not_after_end`
        start: earlier_booking.start
        end: later_booking.end
    }
}
```

- `combined_slot` can't know which booking is later, so it uses `attempt` and
  maps the rule `start_not_after_end` to the failure `SlotBackwards`.
- `combined_slot_checked` refuses backwards times with an `if` first. After
  that the compiler knows the rule holds, so building the range needs no
  `attempt`.

```jadpo check project=standard-rules file=main.test.jadpo
test "a slot never ends before it starts" {
    var morning_slot: InstantRange = InstantRange {
        start: "2026-10-26T09:00:00Z"
        end: "2026-10-26T12:00:00Z"
    }
    var afternoon_slot: InstantRange = InstantRange {
        start: "2026-10-26T13:00:00Z"
        end: "2026-10-26T17:00:00Z"
    }
    var whole_day: InstantRange = attempt combined_slot(morning_slot, afternoon_slot)
    assert whole_day.end == afternoon_slot.end
    assert combined_slot(afternoon_slot, morning_slot) fails SlotBackwards
    assert combined_slot_checked(afternoon_slot, morning_slot) fails SlotBackwards
}
```

#### When a rule is checked

A rule runs on every value made, however it is made: an object literal,
`text.parse`, a request's JSON or `json.read`.

A value read from the store is checked too. Jadpo never writes a value that
breaks a rule, so a row that does was written by something else. Reading it is
a defect that names the rule and never the values. A rule that can't be
decided, such as one on a part of the wrong kind, counts as broken.

#### When you need `attempt`

- **A value written out in full** needs none. The compiler checks it, and a
  value that breaks a rule is the error `type.invalid_literal`, naming the
  rule. A part written `none` counts as absent, and a part whose type can't be
  `none` counts as given.
- **A rule that puts two parts in order**, such as a range's ends, a rating's,
  or a password policy's lengths, needs none when a comparison before it, or
  the types' own limits, show that it holds. A password policy's minimum length
  of 8, for example, is never above its maximum, which is at least 64.
- **Any other rule** on a value built from other values needs `attempt`.

A rule can also be about one part: a subtitle cue starts at 0 or later, and its
text has no `-->`. And one rule can cover a whole statement: `value_on_scale`
holds a rating's value between its worst and its best, and `within_zoom` holds
both a map tile's column and its row below 2 to the power of its zoom.

#### In text and JSON

Text in the type's form that breaks a rule, such as week 53 of 2027, a cue
ending before it starts, or `PEGI 12A`, is read and then breaks the rule. Only
text that isn't the type at all is `malformed`. So `attempt text.parse(raw, as:
T)` maps each of `T`'s rules, or `invalid:` for all of them.

JSON reports the rule at the object's path, or at the field's path for a type
sent as text. OpenAPI lists the rules in the schema's description, after "Rules
across its parts:". `Range<T>` is an object of `start` and `end`, each its item
or `null`, with its rule in its description.

#### Text can't stand for these types in code

The compiler can't read a date range out of text, so it couldn't check the
rules. Text written where a type with rules goes is therefore
`type.invalid_literal`. Write the value as an object, or read the text with
`text.parse` and `attempt`. A type with one text form and no such rules
(`SemanticVersion`, `CardExpiry`, `Colour`) still takes its text.

Any other literal where a standard object goes is `type.mismatch`: a number, a
`Bool`, or text for a type with no single text form (`PostalAddress`, or WKT
where a geometry goes, mixed altitudes included).

So this range, written as text, is refused:

```jadpo check project=e-unread-text expect=type.invalid_literal
/// When the shop's winter sale runs.
function winter_sale() -> DateRange {
    return "2026-12-27/2027-01-03"
}
```

```text output
error: `"2026-12-27/2027-01-03"` can't be checked as a `DateRange` while compiling
 --> main.jadpo:3:12
  |
3 |     return "2026-12-27/2027-01-03"
  |            ^^^^^^^^^^^^^^^^^^^^^^^ canonical text
  reason: A `DateRange` has rules across its parts, which every literal is checked against while compiling; text written where one goes is its canonical text, which isn't read until the program runs, so its rules can't be checked.
  next: Write it out as `DateRange { ... }`, or read the text with `text.parse(..., as: DateRange)` and `attempt` (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

Written as an object, it is checked while compiling:

```jadpo check project=unread-text-written
/// When the shop's winter sale runs.
function winter_sale() -> DateRange {
    return DateRange {
        start: "2026-12-27"
        end: "2027-01-03"
    }
}
```

## How a standard value is sent, stored and shown
<!-- topic: every-boundary-through-the-contract -->

You don't choose how a standard value is sent or stored. Each type has one JSON
form, one stored form and one text form, and Jadpo uses those everywhere, so a
value never loses its currency, unit or precision on the way. Read this topic
when you need to know exactly what a client receives or what a column holds.

| Boundary | Encoding | Specified in |
|---|---|---|
| HTTP requests and responses, OpenAPI | The contract's JSON, through the route codec | [HTTP](07-http.md), this page |
| Storage and migrations | The contract's storage: one column, named columns laid out from the type's parts, or a native PostgreSQL type (a range, `time`, `timestamp`); a quantity's column carries a comment naming its SI unit; a fixed currency or rate a check constraint | [Entities, stores and migrations](05-data.md), this page |
| SQL literals: a query's or a lifecycle's condition, a transition's `set:`, a backfill | The value the storage codec makes, which the runtime binds: a parameter wherever the statement takes one, otherwise that value written as SQL text | [Entities, stores and migrations](05-data.md) and [Reads and writes](06-reads-and-writes.md), this page |
| Caches and Redis entities | The contract's JSON, as [Caches](05-data.md#caches) holds the API's JSON there | [Entities, stores and migrations](05-data.md) |
| Event, job and batch payloads | The contract's JSON of the event's or the job's type, written and read by the route codec, and a batch's captured values the same; read with the type as it is when delivered, so a change an API record would call breaking needs an [acceptance](18-records-and-manifest.md#acceptances), and a payload that no longer reads is parked, never dropped | [Background work](12-jobs-and-events.md) |
| CSV and TSV cells | A standard type's canonical text (`text.from`), read by `text.parse`; a type with no single text form (`PostalAddress`, `Price`, a choice) is the compile error naming JSON Lines that a list or an object is | This page, [Data formats](#data-formats-json-csv-tsv-and-json-lines) |
| JSON Lines rows, `json.read` and `json.write` | The contract's JSON | This page |
| Logs and traces | Values as [Logging](04-failures.md#logging) and [Personal data](15-personal-data.md) allow; a personal value's keyed hash covers the UTF-8 of its canonical text, or of its contract JSON where it has no single text form | [Personal data](15-personal-data.md) |
| Settings | `text.parse`'s canonical text, with the source spellings a setting also takes (`5m`) | [Settings](10-configuration-and-time.md#settings-configjadpo) |
| Translation placeholders and email | Shown to people by `text.format` (`PresentationText`), never read back | [Translations as messages](10-configuration-and-time.md#translations-as-messages) and [Built-in services](16-built-in-services.md) |
| Outbound provider calls and webhooks | The contract's JSON for a field without `wire:`; `wire:` only names another encoding a provider uses | [External services](11-integrations.md) |
| Records and the manifest | Types and defaults as source writes them; no runtime values | [Review and records](18-records-and-manifest.md) |
| Test fixtures and seeds | Written through the actions they call, so through storage | [Entities, stores and migrations](05-data.md) and [Testing](13-testing.md) |
| Files | Bytes; the format namespaces above turn them into values | [Files](16-built-in-services.md#files) |
| Developer reports | A value as code makes one (`money.from_minor(1050, Currency.gbp)`), which keeps its currency, unit and places and is never read back | [Debugging](17-debugging-and-review.md) |
| The interpreter and compiled code, native and wasm32 | One runtime crate, so one codec for each shape | This page |

Your app's own structured values are stored as JSON too ([Structured
values](05-data.md#structured-values)).

### Storage layout

How a value is stored follows from its parts:

| Value | How it is stored |
|---|---|
| An object | Its parts in order, each in as many columns as it needs. `Money` takes two, its minor units and its currency's code. A `ZonedTime` takes two, its instant and its zone. A list of text or codes takes one `text[]` column |
| A choice | The variant's name in a `kind` column, then each field its variants use, once, in the order they first appear. Variants that use one field name share its column (a `UnitQuantity`'s `amount`, at the finest scale any kind keeps). A column is `NULL` where the stored variant doesn't have that field |
| An enum | Its code, as `Currency` is: `Zone` as `Europe/London`, `Locale` as `en-GB`, `HttpMethod` as `GET`, `FileType` as `image/png` |
| A range | One column of PostgreSQL's own type: `daterange`, `tstzrange` (an `InstantRange`), `numrange` or `int8range` (a `Range<Duration>` in milliseconds) |
| A time without a zone | `time` for a `LocalTime`; `timestamp` for a `LocalDateTime` and an event's local times |
| A `Year` or a `UtcOffset` | `smallint` |
| A `CalendarPeriod` | Three `integer` columns, never an `interval` ([Time and calendar additions](#time-and-calendar-additions)) |
| `RichText`, `RichTextBlock` or `LocalisedText` | One `jsonb` column, as your app's [structured values](05-data.md#structured-values) are |

A value in one column has the field's own name, with no suffix. A part that is
a built-in type but means a standard type is read as the standard type, as
`OidcClaims`' `email` is read as an `Email`.

#### What the database checks and says

- **A quantity's column has a comment** giving its kind and SI unit, such as
  `Length in metres (m)`. A column that a choice's variants share names the
  unit of each. A migration sets the comment with the column and changes it
  with the type, and the migration snapshot records it.
- **A fixed currency is a check constraint.** Where a `Money` type sets
  `currency:`, or a rate type sets `from:` and `to:`, the column accepts only
  that currency (`<table>_<column>_from_check`).

#### Empty values

- **A range that holds nothing can't be stored.** PostgreSQL would keep it as
  `empty`, without its ends, so it couldn't be read back. Storing one is a
  fault that says so, and so is reading `empty`. A `DateRange` of one day holds
  that day, so it is stored. The compiler doesn't check this for you.
- **An object whose parts are all `none`** is read back as that object where
  the field can't be `none`: an empty `ProblemDetails` comes back empty. Where
  the field can be `none`, every column `NULL` means `none`, so it reads back
  as `none`.

#### Values kept as JSON

The column holds what `json.write` writes, and is read back as `json.read`
reads it, with an `Input`'s rules. PostgreSQL keeps `jsonb` in its own key
order and spacing, so the stored text differs, but the value reads back `==`. A
query can't be ordered by a field held as JSON.

#### When a value can't be read or written

A column that doesn't make its type is a fault, named by its field's path and
the rule it broke.

**Faults and errors never include the value.** They say what the value is and
which rule it broke. That covers a value a column can't hold, a stored code
that isn't in its enum, a decimal or a time PostgreSQL can't carry, and
PostgreSQL's own message, which may quote the value. A fault about a
statement's parameter doesn't name the field, because a parameter doesn't know
it.

### Text at a boundary

Text is read by the same rules wherever it arrives: `text.parse`, a JSON
string, a path, a query string, a header, a setting or a map's key. It is
composed to NFC first.

| Type | What is read | What is refused |
|---|---|---|
| `Instant`, also inside a `ZonedTime` or an `InstantRange` | A time ending in `Z`: `"2026-01-15T12:00:00Z"` | An offset: `2026-10-25T10:30:00+01:00` breaks `format` |
| `Int` | Digits, with a `-` when negative | `"+5"` |
| `Decimal` | Digits on both sides of the point | `1_000`, `.5`, `--5` |
| `Duration` | Days written as digits | `P+1D` |
| A whole-number standard type (`HttpStatus`, `BasisPoints`) | As `text.parse` reads it | `-0` |

You can write an offset in an `Instant` literal in code, but never in a
request, a setting or JSON ([HTTP](07-http.md), [Time
types](10-configuration-and-time.md#time-types)).

- **A map's key** can be any standard type that has a text form, including
  `Money`, a quantity, a `ZonedTime` or a `Range`. It is written as `text.from`
  writes it.
- **A URL holds no objects.** `Money`, a quantity and a `ZonedTime` are sent as
  objects, so each is `route.query_field_unsupported` in a query string ([The
  query string](07-http.md#the-query-string)) and `route.placeholder_type` in a
  path ([Paths and placeholders](07-http.md#paths-and-placeholders)). A query
  string takes only single values and enums, so it refuses a standard object
  that has a text form too.
- **A setting** holds only the types in [What a setting can
  hold](10-configuration-and-time.md#what-a-setting-can-hold). A `Duration`
  setting reads `5m` and `PT5M` alike.
- **A `LocalisedText`,** whose keys are locales' tags, is allowed in an `Input`
  or an `Output`: `type.map_key_boundary` doesn't refuse it.

### JSON at a boundary

A type's JSON, and its description in OpenAPI, come from one definition, so
they always agree.

- **`Money`, `ZonedTime` and every quantity are objects.** Their members are
  whole numbers of minor units, an enum's code, an instant, a decimal written
  as text, or a unit.
- **A part is described as its type.** In OpenAPI, `OidcClaims`' `email` is a
  string of `format: email` and its `picture` one of `format: uri`. A
  `WebAuthnCredential`'s `sign_count` is a JSON number.
- **A zone's name is read ignoring case,** also inside a `ZonedTime`, and
  OpenAPI lists the zones by name.
- **An object that names a member twice is refused.** Another reader might keep
  the other value, so the one read could be one the sender didn't mean.
  `json.read` gives `malformed`, a request's body is refused as any body that
  isn't JSON is, and `crypto.verify_jwt` refuses a token whose claims do the
  same. A set with a repeated item is JSON, so that stays a `duplicate`
  problem.
- **JSON can be nested up to 128 levels deep.** Its grammar is RFC 8259's.
  Numbers are correctly rounded.

### SQL literals

When you write a value in a query's condition or a backfill, Jadpo turns it
into what the field's column holds. You need this section only when you read
the SQL Jadpo writes.

**A literal is read for its field first,** as a value in a request body is.
`"2026-10-25"` compared with a `CalendarDate` is the date, `5` where `scale: 2`
goes is `5.00`, `20%` is the fraction `0.20`, `2.5km` is its metres, and
`Currency.gbp` is the code `GBP`.

**It is then sent as a parameter,** wherever the statement takes one. That
covers the conditions of a query, a `get` and an include, a lifecycle's
`visible:` and `when:`, a transition's `set:`, a create's `initial:`, a purge,
and the roles in a policy. PostgreSQL plans each run with its parameters'
values, so a `visible:` sent this way can still use a partial index. `jadpo
sql` shows the value: `$3: 'live' · text`.

**It is written into the SQL only where a statement takes no parameters:**

- a partial index's predicate;
- a migration's backfill, whose `postgres.sql` runs as written;
- the lookups of a passkey, a session and a service key, for the caller's
  `active:` and its policy.

Values written into SQL are escaped so that no session setting can change what
they mean:

- text is quoted, with each `'` doubled. Text with a backslash or an ASCII
  control character is written as an escape string (`E'...'`), which also keeps
  it on one line, since a migration is read line by line;
- an instant is written in UTC with `+00`;
- a number is written only when it is digits, a sign and a point.

A column's comment and the codes in a check constraint are escaped the same way.

Some cases to know about:

- **Text holding the NUL character can't be stored,** because PostgreSQL text
  can't hold it. A backfill with one is `migration.decision_invalid`. An index
  leaves the predicate out and holds every row. A condition sends it, and the
  store refuses it as it refuses any value holding one.
- **A backfill takes every literal its field's type has,** including an
  instant, a date, a duration, a quantity and a percentage. Each is checked by
  the type's own rules, so a bad email address is refused.
- **A literal is never `none`.** So you can compare an optional field with a
  literal in a `where:` line, or test it `in` a list of literals, without
  `query.optional_value`.
- **A value held in several columns, or as JSON,** is compared column by
  column, or as its JSON, and so is each item of a list given for `in`. An
  index's predicate takes no parameters, so a lifecycle's condition can test
  such a field only for `none`.

## Changing a standard type's encoding
<!-- topic: standard-type-encodings (was changing-a-standard-type-s-encoding) -->

Upgrading Jadpo never makes your stored data unreadable. An encoding is how a
standard type is written as text, as JSON and in a column. When a release
changes one, it says so in its release notes and still reads the old form.

This matters because values outlive the release that wrote them: an event
waiting to be delivered, a passkey, a signed session cookie. Each of those
records which encoding wrote it, so a later release knows how to read it. You
don't have to do anything.

The encodings each release writes, as its release notes list them:

| Encoding | Release | What it changed |
|---|---|---|
| 1 | 0.1.0 | The first: every standard type's forms as its golden file holds them |
| 2 | the next | `Jwk` holds `key_ops`, sent as RFC 7517's member and stored in a `text[]` column of its own; encoding 1's `Jwk` reads as `none` there; `PhoneKind` is new, written as its variant's name; `Matter.SetupCode` is new, a secret value written only redacted and never stored |

### Where the encoding is recorded

One number covers a whole release, currently 2, because one row or token holds
values of many types.

| What is kept | Where its encoding is |
|---|---|
| A signed part, such as a session cookie | `enc`, in its payload |
| An event's payload | `jadpo_outbox.encoding` |
| A batch run's saved values and `key:` | `jadpo_batch_runs.encoding` |
| A passkey, kept as `WebAuthnCredential`'s JSON | `jadpo_passkeys.encoding` ([Encodings in system tables](05-data.md#encodings-in-system-tables)) |

Two things don't record it. An encrypted value keeps a version byte of its own,
which says how it is sealed and not how its contents are written. An
idempotency key's stored response is the bytes that were sent.

A signed part without `enc`, or a passkey whose `encoding` is `NULL`, was kept
before encodings were recorded, and is read as encoding 1 wrote it.

### An encoding from a later release

If you go back to an older release, it may meet an encoding it doesn't know. It
never guesses. A signed part opens nothing and the record is read instead, a
passkey is refused, an event's delivery is parked, and a batch run ends
`failed`.

### Your entities' columns

A table's own columns record no encoding. If a release changes a type's
columns, the migration snapshot shows it and `jadpo check` asks for a
migration. If a release changes what a column holds without changing its type,
the release has to provide the migration that rewrites the values. No release
has needed one yet.

### How a change is caught

Each type has a golden file: a record of the text, the JSON and the column
values its examples give, with each column's suffix, PostgreSQL type and
comment. A test compares them on every change to Jadpo, so a form can't change
without a new encoding number and a line in the table above. A secret value's
file holds the redaction and says it is `never` stored. What `text.format`
shows people isn't pinned, since its wording comes from CLDR and is never
stored.

## Packages use the standard types
<!-- topic: packages-use-the-standard-types -->

If you declare a type with the same shape as a standard type, the compiler
reports the error `type.standard_exists` and names the standard type to use. A
`Location { lat, lng }` in your app would reach its API and its tables, where
every other program expects a `Point`. The check covers your app's own code and
the types a package makes public (the ones `surface.jadpo_record` lists).

If your type really means something different, keep it with a reason on its
declaration
([decline](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

### What matches

The check looks at an object's fields and at the common names for each, not at
the type's name. An `Object` matches when its fields are exactly those in this
table, in any order, with none of them optional (`T?`):

| Standard type | Matches an `Object` whose only fields are |
|---|---|
| `Point` | a latitude (`latitude`, `lat`) and a longitude (`longitude`, `lng`, `lon`, `long`), both built on `Int` or `Decimal` |
| `Money` | an amount (`amount`, `value`, `amount_minor`, `minor`, `cents`, `pence`) built on `Int` or `Decimal`, and a currency (`currency`, `currency_code`) built on `Text` or an enum |
| `InstantRange` | a start (`start`, `starts_at`, `start_at`) and an end (`end`, `ends_at`, `end_at`), each built on `Instant` |
| `Colour` | `r`, `g`, `b` and optionally `a`, or `red`, `green`, `blue` and optionally `alpha`, built on `Int` or `Decimal` |
| `LineString`, `Polygon` | a list of a type that itself matches `Point` (`points`, `coordinates`), and nothing else |

Only distinctive shapes are in the table, so false matches are rare. Each has
at least two fields, or a list of points, and at least one field name that
belongs to its subject, such as `latitude` or `currency`. Names like `name`,
`value`, `id`, `code`, `type` and `text` don't count.

A type that holds a single value, such as `Email`, `Country` or `PhoneNumber`,
never matches by shape: a package's `type Iso2 = Text { pattern: "[A-Z]{2}" }`
isn't flagged. Giving a type of your own a standard type's name is always an
error.

Here is the error for a package that declares its own point:

```text
error: `GeoPoint` is the standard `Point` under another name
 --> types/geo_point.jadpo:3:13
  |
3 | public type GeoPoint = Object {
  |             ^^^^^^^^ a latitude and a longitude
  reason: `GeoPoint` has only a latitude (`lat`) and a longitude (`lng`), which is the standard `Point`. Packages that each declare their own disagree on order and on names, and an app has to convert between them.
  next: Use `Point` in the package's public types, converting at the edge with `geo.from_lat_lng` or `geo.from_lng_lat` where the provider sends a pair, or write `decline type.standard_exists: "<why>"` above it if this is deliberate (agent)
  rule: type.standard_exists
  help: https://jadpo.dev/docs/errors/type.standard_exists
```

The error stops `check` and the build until you do one of two things.

### Swap to the standard type

If the type isn't stored or sent yet, the fix changes your code in one step,
and an agent may apply it: `jadpo fix <name> swap`, or the editor's quick fix
([A release that adds a standard type](#a-release-that-adds-a-standard-type)).
Where a provider sends another form, convert it where it arrives, in a
package's `wire:` or `decode:`.

If the type is already stored or in an API record, the fix also updates the
records it changes and writes the data migration, as `jadpo migrate new
swap_<name>` would. A person then accepts the change, through the usual
`ApiChange` and `DataChange`
[acceptances](18-records-and-manifest.md#acceptances): the fix ends by naming
`jadpo acceptance new swap_<name>`.

The migration converts the stored values for you:

- **A field of the type** moves to the standard type's columns, as any field
  whose column changes type does ([Changing a column's
  type](05-data.md#changing-a-columns-type)). Each part is read from the old
  column's JSON, by the name the swap renamed, and checked by the field's
  rules. There is nothing to decide, and a comment in `changes.jadpo` says so.
- **Inside a value kept as JSON,** such as a `List<Slot>` or an object holding
  a `Slot`, the value stays in its column. Each such object in it is converted,
  then the whole value is read by the field's new type and written back. A
  value the new type already reads is left as it is.
- **A type that held text** in a column of its own, as a `type.standard_clash`
  on a `Text` does, has each stored text read by the standard type.
- **A value that doesn't convert** stops the migration at its record. The
  message names the record's key and the rule, never the value. To decide such
  values yourself, write a `backfill:` for the field, which replaces the
  conversion.
- **If the project already needed a migration,** the fix writes none. The
  `jadpo migrate new` you run next converts the swapped fields with the rest,
  as it does after a swap made by hand.

### Decline, with a reason, on the type itself

Write a [decline line](01-project-layout-and-modules.md#writing-a-decline)
directly above the declaration: `decline type.standard_exists: "Grid squares,
not WGS84 degrees"`. An agent or a person may decline. `jadpo approval` lists
every decline with its reason, so a careless one shows in review.

### False matches

A shape can match when the meaning differs, such as an `amount` and `currency`
that are a quote and not money. Decline it, and the reason you write is what a
reviewer sees.

### Where the error is reported

The error above is a package's. `jadpo package check` reports it in the
package's own repository, and `jadpo check` reports it for an installed package
or your app's own integration. Both look only at `public` types, since a type a
package keeps to itself is the shape it decodes from
([Decoding](11-integrations.md#decoding)). On your app's code the error reads
as under [Errors](#errors).

`LineString` and `Polygon` have the same shape, a list of points, so the error
names both ([GeoJSON and other
formats](20-geospatial.md#geojson-and-other-formats)). Its example is under
[Errors](#errors).

### Reference lists ship with Jadpo

The lists behind `Country`, `Language` and `PhoneNumber` come with each Jadpo
release, as the time-zone database does. Your app doesn't declare them.

## A release that adds a standard type
<!-- topic: standard-type-clashes (was a-release-that-adds-a-standard-type) -->

A Jadpo upgrade may add a standard type with a name your app already uses. Your
code never changes meaning silently: `jadpo check` reports the error
`type.standard_clash`, naming the standard type and the release that added it,
until you fix it. There are two ways:

- **Swap to the standard type,** when yours means the same thing. Every
  reference to your type becomes a reference to the standard one, each matched
  field is read by the standard field's name, and your declaration goes. This
  is the swap `type.standard_exists` offers.
- **Rename your type,** when it means something of its own.

You can't decline this error, since two declarations can't share a name. While
it stands, the name means the standard type, so you may see other errors as
well. The rename clears them.

A type named like one of the language's own types, such as `Text` or `Int`, is
`semantic.duplicate_declaration` instead. A declaration reported as a clash is
never also reported as `type.standard_exists`.

### Running the fix

`jadpo fix` on its own lists each finding it can fix. `jadpo fix <name> swap`
or `jadpo fix <name> rename <NewName>` makes the change, and lists what changed
file by file. The editor's quick fix does the same swap ([Editor
support](14-tooling.md#editor-support)):

```text
  domains/rooms/types/slot.jadpo
    - Slot        type, the standard InstantRange replaces it
    - slot.jadpo  file, nothing left in it

  domains/rooms/actions/slot_of.jadpo
    ~ line 4      InstantRange, was Slot
    ~ line 5      InstantRange, was Slot
    ~ line 6      start, was starts_at
    ~ line 7      end, was ends_at

✓ Swapped Slot for the standard InstantRange

→ jadpo check  shows the error the project still has
```

### The swap

Only a type can be swapped. A failure, an event, an email or an entity named
like a standard type is renamed instead.

The swap deletes your declaration, with its comments and its `decline` line,
and the file when nothing else is in it. It then writes the standard type's
name at each reference, renames the matched fields where they are read, and
takes the old name out of `use` lines. Whether the standard type fits is
decided by checking the result.

### The rename

The rename writes the new name at the declaration and at every reference, `use`
lines included, and renames the declaration's file to match. The new name must
be an unused `UpperCamelCase` name that reads back from its file name, or
`jadpo fix` refuses it with `cli.fix_arguments`.

Only `jadpo fix` renames. The editor offers just the swap, since a quick fix
can't ask for a name. The rename writes no identity line
(`database/identities.json`), so one that would change stored data or an API
record stops on that error.

### Naming what to fix

Give `jadpo fix` the declaration's name, as the error shows it. If two domains
each declare that name privately, the fix is refused and names both places.

### A fix never adds an error

Each fix is checked before it is kept. If the result has an error the project
didn't have, nothing changes and you see that error. A swap to a standard enum
that lacks a variant your code names is refused this way.

Errors you already had stay, so you can fix one finding at a time. `jadpo
check` shows them, and `jadpo fix` says how many findings are left. A swap of a
type already stored or in an API record leaves two things for you, which don't
count as added errors: running the migration it writes, and the acceptances a
person gives ([Swap to the standard type](#swap-to-the-standard-type)).

### Names each release adds

These are the names each release added. Every type built before Jadpo's first
release is under `0.1.0`:

| Release | Standard types it adds |
|---|---|
| 0.1.0 | `AbaRoutingNumber`, `Allergen`, `AltText`, `Angle`, `ApiKey`, `Area`, `AspectRatio`, `AudioCodec`, `BankAccount`, `Barcode`, `BasisPoints`, `BearerToken`, `Bearing`, `Bic`, `Bitrate`, `BloodGlucose`, `BloodPressure`, `BloodType`, `BookingReference`, `BoundingBox`, `CabinClass`, `CalendarDate`, `CalendarEvent`, `CalendarPeriod`, `CallingCode`, `CardBin`, `CardBrand`, `CardExpiry`, `Carrier`, `CefrLevel`, `Certificate`, `ChatMessage`, `ChatRole`, `Cidr`, `Circle`, `ClothingSize`, `ClothingSizeSystem`, `Colour`, `Concentration`, `ContainerImage`, `ContainerNumber`, `ContentRating`, `ContentRatingScheme`, `Continent`, `Cookie`, `Country`, `CountrySubdivision`, `Crs`, `Currency`, `Current`, `Cve`, `DataSize`, `DateRange`, `Digest`, `Dimensions`, `Discount`, `Doi`, `DomainName`, `DosageInstruction`, `Dose`, `DrivingLicenceNumber`, `Duration`, `Ean13`, `EastingNorthing`, `Email`, `EmailWithName`, `Embedding`, `Emoji`, `EncryptedValue`, `Energy`, `EpcRating`, `ExchangeRate`, `ExifOrientation`, `FamilyName`, `Feature`, `FeatureCollection`, `FileName`, `FilePath`, `FileType`, `FlightNumber`, `Fraction`, `FrameRate`, `Frequency`, `Geohash`, `Geometry`, `GitRef`, `GivenName`, `H3Cell`, `Hash`, `HeartRate`, `Hmac`, `Hostname`, `HsCode`, `Html`, `HttpHeaderName`, `HttpMethod`, `HttpStatus`, `IataAirline`, `IataAirport`, `Iban`, `IcaoAirport`, `Icd10Code`, `IdempotencyKey`, `IdentityDocument`, `IdentityDocumentKind`, `Illuminance`, `ImageDimensions`, `Imei`, `Incoterm`, `Insets`, `Instant`, `InstantRange`, `InterestRate`, `InterestRateBasis`, `InvoiceNumber`, `IpAddress`, `Isbn`, `Isin`, `IsoWeek`, `JsonPointer`, `Jurisdiction`, `Jwk`, `Jwt`, `JwtClaims`, `Language`, `Latitude`, `LawfulBasis`, `Lei`, `Length`, `LineString`, `LocalDateTime`, `LocalTime`, `Locale`, `LocalisedText`, `LogLevel`, `Longitude`, `LotNumber`, `MacAddress`, `MapTile`, `Markdown`, `MaskedCardNumber`, `Mass`, `ModelId`, `Money`, `Month`, `Mpan`, `Mprn`, `MultiLineString`, `MultiPoint`, `MultiPolygon`, `Nationality`, `NetworkPort`, `NhsNumber`, `OAuthScope`, `OidcClaims`, `OneTimeCode`, `OpeningHours`, `Orcid`, `PackageUrl`, `PaperSize`, `PassportNumber`, `Password`, `PasswordCheck`, `PasswordHash`, `PasswordPolicy`, `PaymentCardNumber`, `PaymentReference`, `Percentage`, `PersonName`, `PhoneExtension`, `PhoneNumber`, `Point`, `Polygon`, `PostalAddress`, `PostalCode`, `Power`, `Pressure`, `Price`, `ProblemDetails`, `PublicKey`, `PushToken`, `Quarter`, `Range`, `Rating`, `Ratio`, `Rect`, `RecurrenceRule`, `RegularExpression`, `RelativeUrl`, `RichText`, `RichTextBlock`, `RichTextMark`, `RichTextSpan`, `RouteOfAdministration`, `SecretText`, `SemanticVersion`, `SerialNumber`, `ShoeSize`, `ShoeSizeSystem`, `Sku`, `Slug`, `SnomedConcept`, `SoundLevel`, `SpanId`, `SpdxLicence`, `Speed`, `Sscc`, `SubtitleCue`, `TaxId`, `TaxRate`, `Temperature`, `TemperatureDifference`, `Tenure`, `TextDirection`, `Timecode`, `TokenCount`, `TokenUsage`, `TotpSecret`, `TraceId`, `TraceParent`, `TrackingNumber`, `UkAccountNumber`, `UkCompanyNumber`, `UkNationalInsuranceNumber`, `UkSortCode`, `UkUtr`, `Ulid`, `UnLocode`, `UnNumber`, `UnitPrice`, `UnitQuantity`, `UpcA`, `Uprn`, `Url`, `UrlPath`, `UsEin`, `UsSsn`, `UserAgent`, `Username`, `UtcOffset`, `UtmParameters`, `Uuid`, `VatNumber`, `Vector`, `VehicleRegistration`, `VersionRange`, `VideoCodec`, `VideoResolution`, `Vin`, `Voltage`, `Volume`, `WebAuthnCredential`, `WebOrigin`, `Weekday`, `WritingScript`, `Year`, `YearMonth`, `Zone`, `ZonedTime` |
| 0.8.0 | `PhoneKind` |
| 0.10.0 | `Matter.SetupCode` |

[Errors](#errors) has an example of `type.standard_clash`. In the editor the
quick fix is called "Swap for the standard ...". It isn't offered where the
swap changes stored data, since only `jadpo fix` writes the migration.

## What every operation follows
<!-- topic: what-every-operation-follows -->

Every namespace follows the same rules, so a call you haven't seen before reads
like one you have. Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=every-operation
test "calls through the standard library" {
    assert text.trim("  Rye loaf ") == "Rye loaf"
    assert text.split("flour,sugar,,eggs", ",") == ["flour", "sugar", "", "eggs"]
    assert text.pad_start(text.from(42), 6, fill: "0") == "000042"
    assert list.sum([3, 4, 5]) == 12
}
```

| Line | What it does |
|---|---|
| `assert text.trim("  Rye loaf ") == "Rye loaf"` | `text.trim` takes the spaces off both ends |
| `assert text.split("flour,sugar,,eggs", ",") == ["flour", "sugar", "", "eggs"]` | `text.split` cuts at each comma. The empty part between two commas is kept |
| `assert text.pad_start(text.from(42), 6, fill: "0") == "000042"` | `text.pad_start` fills with zeros up to 6 characters. `text.from` makes the number text first |
| `assert list.sum([3, 4, 5]) == 12` | `list.sum` adds the items |

`text.` and `list.` are built in, so nothing is imported.

### Names and namespaces

There is one namespace for each kind of value: `list.`, `set.` and `map.` for
collections, `text.` for text, `money.` for `Money`. The namespace says what
the first argument is, so `set.contains` and `list.contains` can behave
differently.

You always write the namespace: `text.trim(name)`, never `trim(name)` ([Project
layout and modules](01-project-layout-and-modules.md)). You can't use a
namespace's name for a declaration, domain, library, parameter or variable. A
field or a named argument can still be called `text`, since `note.text` and
`set:` are never read as the namespace.

Each operation has one name. If you use the name another language gives it, the
compiler tells you the right one:

- **A name from another language,** as in `list.length(items)`, is
  [`semantic.unknown_callee`](../errors/semantic.unknown_callee.md), with an
  edit that writes `list.count`. The same goes for another spelling of the
  right name (`groupBy` for `group_by`). There is no edit where the operation
  needs more than you wrote, as `list.sort_by` needs a key.
- **A bare name** that several namespaces could mean, such as `length`, is
  [`semantic.standard_operation_qualification`](../errors/semantic.standard_operation_qualification.md).
  It points to the one that fits the call's first value, or names each where
  that value's type isn't known.
- **An operation that has moved** is `semantic.standard_operation_moved`, with
  an edit to the new name.

### Arguments and results

- **An operation takes any type built on the one it names** ([Expressions and
  operators](03-logic.md#expressions-and-operators)). A `Text` parameter takes
  an `Email` or a `Url`, and a `Bytes` parameter takes any type built on
  `Bytes`.
- **The result is usually a plain type.** A `Text` result is plain text, which
  you make into your own type by constructing it. The named type is kept only
  where the operation returns an argument, or its items, unchanged
  (`integer.max`, `list.filter`, `set.union`), since then no rule can break.
- **The first arguments go by position, and options by name**
  ([Calling](03-logic.md#calling)), as `rounding:` does.

### When an operation can fail

An operation that can fail names each way it can, and you map each to a failure
in the call's `attempt` ([Failures](04-failures.md)), as `dst:` and
`invalid_day:` are in [Zones and local
times](10-configuration-and-time.md#zones-and-local-times). `invalid:` covers
every way that has no line of its own. The failure's kind is `invalid_value`.
Overflow is a defect, as it is for `+`.

Some mistakes are caught while compiling, as division by zero is. An
operation's argument can be marked:

| Mark | What the compiler accepts |
|---|---|
| `never_zero` | A value that can't be 0 |
| `never_empty` | Text that isn't `""`, or a type whose `min_length` is at least 1 |
| `never_negative` | A number of at least 0, or a type whose `min` is at least 0 |

The compiler also remembers what it knows of a result, so you write fewer
`attempt`s. `list.count` is never below 0, and `text.trim` and
`text.keep_first` never give text longer than they were given. So
`Title(text.trim(title))` can't break `Title`'s `max_length`, though it can
still break `min_length` or a `pattern`.

### The same result every time

An operation gives the same result for the same arguments, in development and
in every build, so you can call it in a function. The exception is anything
random: `random.*`, `crypto.encrypt` and `crypto.hash_password`. As with
`clock.now`, you call those only in actions, and tests fix their results.

Unicode data, CLDR formats and ISO lists are fixed versions that come with
Jadpo, as the time-zone database is, so results change only when you upgrade.

## Validating in the middle of a program
<!-- topic: validating-in-the-middle-of-a-program -->

To check a value partway through a program, construct it. `Type(value)` checks
every rule on the type and on the types it is built on, and an `attempt` maps
each rule that can break to a failure ([Construction failures by
rule](02-values-and-types.md#construction-failures-by-rule)). It makes no
difference where the value came from.

For one value, name the rule that can break. Here the quantity is refused when
it is above `Quantity`'s `max`:

```jadpo fragment
var quantity: Quantity = attempt Quantity(line.count * 2) {
    max: OrderTooLarge
}
```

For a whole record, build each part first, as its field's type. The object at
the end then can't fail, because each part has been checked
([Objects](02-values-and-types.md#objects)):

```jadpo fragment
var name: Badge.name = attempt Badge.name(text.trim(profile.display_name)) {
    max_length: BadgeNameTooLong
}
return Badge {
    name: name
    colour: profile.colour
}
```

For data that arrives as text, `json.read` reads it and checks every field's
rules in one step. `malformed` is text that isn't JSON, and `mismatch` is JSON
that doesn't fit the type:

```jadpo fragment
var order: OrderImport = attempt json.read(message.body, as: OrderImport) {
    malformed: ImportUnreadable
    mismatch: ImportInvalid
}
```

A rule across fields, such as "ends after it starts", is a named rule on
the object type
([Rules across fields](02-values-and-types.md#rules-across-fields)),
checked by the same construction.

## All operations
<!-- topic: standard-library-operations -->

The rest of this page has one topic for each namespace or group of types. Each
lists its operations, what they give, how they can fail, and their [SQL
form](#sql-forms). The operations every standard type has aren't repeated: they
are under [What every standard type can do](#what-every-standard-type-can-do).

| Section | Namespace | Operations |
|---|---|---|
| The standard operator table | | Operators, not counted |
| Lists | `list` | 26 |
| Sets | `set` | 7 |
| Maps | `map` | 10 |
| Ranges | `range` | 3 |
| Numbers | `integer`, `decimal` | 18 |
| Money and payments | `money` | 10 |
| Physical quantities | `units` | 3 |
| Time and calendar additions | `temporal` | 24 (21 from Dates and times) |
| Calendar files | `icalendar` | 1 |
| Text | `text` | 30 |
| Text formats | `markup` | 3 |
| Bytes | `bytes` | 1 |
| Hashing and cryptography | `hash`, `crypto` | 14 |
| Randomness | `random` | 5 |
| Encodings | `encoding` | 9 |
| Data formats | `json`, `csv`, `tsv`, `json_lines` | 10 |
| Colour | `colour` | 5 |
| Media | `media` | 1 |
| Web and software | `web`, `semver`, `names` | 5 |
| Groups with the baseline only | | 0 |
| Phone numbers and postal codes | `phones`, `postal` | 10 |
| Locale | `locale` | 2 ([Locales](10-configuration-and-time.md#locales)) |

## The standard operator table
<!-- topic: the-standard-operator-table -->

Operators work on standard types as they do on paper: `price * 20%`, `distance
/ 2h`. This table lists every combination. Anything else is a compile error
naming the two types.

Numbers, and `+` on text, are in [Expressions and
operators](03-logic.md#expressions-and-operators). Times are explained in
[Arithmetic and
comparison](10-configuration-and-time.md#arithmetic-and-comparison).

| Left | Operator | Right | Gives | Notes |
|---|---|---|---|---|
| `Instant` | `+`, `-` | `Duration` | `Instant` | [Time](10-configuration-and-time.md#arithmetic-and-comparison) |
| `Instant` | `-` | `Instant` | `Duration` | [Time](10-configuration-and-time.md#arithmetic-and-comparison) |
| `Duration` | `+`, `-` | `Duration` | `Duration` | [Time](10-configuration-and-time.md#arithmetic-and-comparison) |
| `CalendarDate` | `+`, `-` | `CalendarPeriod` | `CalendarDate` | Years, then months, then days; a day past the month's end clamps to its last day |
| `CalendarPeriod` | `+`, `-` | `CalendarPeriod` | `CalendarPeriod` | Part by part (`P1M + P10D` is `P1M10D`) |
| `CalendarPeriod` | `*` | `Int` | `CalendarPeriod` | Each part multiplied |
| A quantity | `+`, `-`, `*`, `/` | as tabled | as tabled | "Physical quantities" below |
| `Money` | `+`, `-`, `<` ... | `Money` | `Money`, `Bool` | One currency (below) |
| `Money` | `*` | a number or `Percentage` | `Money` | Rounded by the type's `rounding:` |
| `Money` | `/` | `Decimal` | `Money` | A rate (`/ 1.20` takes VAT off), rounded by the type's `rounding:` |
| `Money` | `/` | `Money` | `Decimal` | One currency; as `/` gives for `Decimal` ([Logic](03-logic.md#expressions-and-operators)) |
| `Money` | `/` | `Int` | refused | `type.money_split`: use `money.split` or `money.allocate` |
| `Money` | `+`, `-` | `Percentage` | refused | Ambiguous: write `price * 120%` or `price + price * 20%` |
| `Percentage` | `+`, `-` | `Percentage` | `Percentage` | `20% + 5%` is `25%` |
| `Percentage` | `*` | a number or `Percentage` | `Percentage` | `50% * 20%` is `10%` |
| A number or quantity | `*` | `Percentage` | the same kind | `distance * 10%` |

### Money

`price * 2` multiplies, `price * 20%` takes a percentage, and `subtotal +
delivery` adds. The amount is written first: `2 * price` is
`type.arithmetic_operand`, and the error writes it the other way. `%`, `-price`
and `price * price` are refused.

#### Two currencies

Where both types fix the currency, as `type CakePrice = Money { currency:
Currency.gbp }` does, adding two different currencies is a compile error
(`type.arithmetic_operand`, or `type.ordering_operand` for a comparison).

Where the currency is known only while the program runs, as in an app that
bills each customer in their own, `+`, `-`, `<`, `<=`, `>` and `>=` can fail
with `currency_mismatch`. You map it like any other failure: `attempt
subtotal + line.amount { currency_mismatch: InvoiceCurrencyMismatch }`. Inside
`if (money.currency(a) == money.currency(b))` the compiler knows the currencies
match, so no `attempt` is needed ([Conditions as
proof](02-values-and-types.md#conditions-as-proof)). It also remembers a
currency written out in `money.from_minor`, `of` or `sum`, and one carried
through `+`, `-`, `*` and `/`.

`==` and `!=` never fail. Two amounts in different currencies are unequal.

One `attempt` covers a whole chain, as in `attempt a + b + c {
currency_mismatch: ... }`, but not an operator inside a call. `attempt` starts
a statement, so give a comparison that can fail a `var` of its own.

#### Named types

`+`, `-` and `/` take two amounts of one named type, or one of them and a plain
amount that an operator or a `money` operation made ([Expressions and
operators](03-logic.md#expressions-and-operators)). The result is a plain
`Money`, which you construct into your own type.

#### Rounding

`*` and `/` round to a whole minor unit, such as a penny. They use the
`rounding:` of the left amount's type, as in `type CakePrice = Money {
currency: Currency.gbp  rounding: Rounding.half_up }`, or `half_even` when it
has none ([Values and types](02-values-and-types.md)). So there is no
`money.multiply` or `money.divide`.

#### Dividing

| You write | What happens |
|---|---|
| `gross / 1.20` | Allowed: a `Decimal` is a rate, and this one takes VAT off |
| `total / 3` | Refused, with a fix to `money.split` or `money.allocate` |
| `price / other_price` | Gives a `Decimal`. The divisor's type needs a `min` of at least 1 |
| `price * 50%` | Halves a price |

Dividing by a count is refused because it is almost always sharing money out,
and rounding loses some. `£10.00 / 3` is `£3.33`, and three of those make
`£9.99`. `split` gives every penny to someone.

### Percentages

Write a percentage as digits and `%` with nothing between: `20%`, `12.5%`,
`-5%`. For your own type, build on `Percentage`, with limits written the same
way: `type VatRate = Percentage { min: 0%  max: 100% }`. As with `Money`, a
signature names a type like that, while a `var` may be a plain `Percentage`.
Percentages can be compared and sorted.

A `Percentage` is held as the exact fraction, with every place you wrote:
`12.5%` is 0.125.

#### Calculating with a percentage

The percentage goes after the thing it scales: `price * 20%`, never `20% *
price`. Only `20% * 3` works that way round, and gives a percentage.

| You write | What you get |
|---|---|
| `price * 20%` | Money, rounded by the type's `rounding:` |
| `count * 20%`, where `count` is an `Int` | A `Decimal`, so nothing is rounded away |
| `length * 15%` | A quantity, rounded half to even to its kind's scale |
| `20% + 5%` | `25%`. Two percentages follow the named-type rule |
| `rate * 50%` | Half the rate. `rate / 2` is refused |
| `price + 20%` | Refused as `type.arithmetic_operand`. The error writes both readings: `price * 120%`, or `price + price * 20%`. For a value it suggests `price * (100% + rate)` |

You can't add a percentage to a number or a quantity, or negate a percentage
value (`-rate`).

#### Percentages and plain numbers

`0.25` might mean 25% or 0.25%, so a bare number is refused wherever a
percentage goes. The error names both readings and makes no edit. It is
`type.mismatch`, or `type.incomparable`, `type.ordering_operand`,
`type.arithmetic_operand` or `type.setting_value`, depending on where the
number stands.

To make a percentage from a ratio, construct it. Dividing two quantities gives
a `Decimal`, and `Percentage(lip / total)` turns `0.25` into `25%`. It takes a
`Decimal`, never a whole number: `VatRate(20)` is `type.constructor_input`. A
named percentage never becomes the plain `Percentage` ([Values and
types](02-values-and-types.md)).

`%` is also the remainder operator, which is written with spaces ([Expressions
and operators](03-logic.md#expressions-and-operators)). With no spaces, `20%3`
or `20%rate` is `syntax.percent_ambiguous`.

#### Reading, sending and showing a percentage

| Where | What it looks like |
|---|---|
| As text, `text.from` | `20%`, `12.5%`: no trailing zeros |
| Read by `text.parse` | A number, one optional space and `%`, since French and German write `20 %`. Anything else is `malformed` |
| In JSON | `"20%"`, so no client takes 0.2 for 0.2%. A JSON number is the problem `type`, and text without `%` is `format` |
| In the database | One `numeric` column holding the fraction, 0.15 for 15% |
| Shown to people, `text.format` | The locale's digits, separators and sign: `12.5%`, or `20 %` in `de_de` with a no-break space. It takes no options |
| In a message's wording | `{rate, number, percent}`, as `{price, number, currency}` is for money |

A provider that sends a bare number says what it means in its package's
`wire:`: `Wire.percent` for `85`, or `Wire.decimal_fraction` for `0.85` ([The
built-in encodings](11-integrations.md#the-built-in-encodings-wire)).

In a message, `{rate}` alone for a percentage, or a style on a field of another
kind, is `translation.placeholder_style`, and its edit writes the right one.
Any other style is `translation.wording_invalid`.

### Ratios and fractions

A `Ratio` is written `16:9`, and a `Fraction` `3/4`. Both have a `numerator`
and a `denominator`. A `Ratio`'s are `Decimal`s of any value. A `Fraction`'s
are whole numbers, with a `denominator` of at least 1.

Each is kept as written, so `16:9` and `32:18` are two different values, and so
are `1/2` and `2/4`. Nothing reduces them, and they have no order.

They are sent, and shown in every locale, as that text, with no spaces. They
are read back exactly so, and a denominator below 1 is `malformed`. Each part
has its own column: `numeric` for a `Ratio`, `bigint` for a `Fraction`. An
object of your own with just a `numerator` and a `denominator` is
`type.standard_exists`.

### No user-defined operators

Your app's types can't declare operators. `a + b` always means a row of this
table or of [Expressions and operators](03-logic.md#expressions-and-operators),
so a reviewer never has to look up what an operator does.

### VAT, offcuts and pass rates

A bakery adds VAT to its cakes, trims its shelves and reports how much of
a batch passed, each with a percentage:

```jadpo check project=percentages
type CakePrice = Money {
    currency: Currency.gbp
}

type VatRate = Percentage {
    min: 0%
    max: 100%
}

type PassRate = Percentage {}

type Offcut = Length {}

type Share = Decimal {
    scale: 4
}

/// The VAT on a cake's price at `rate`, rounded half to even to a penny.
function vat_on(price: CakePrice, rate: VatRate) -> CakePrice {
    return CakePrice(price * rate)
}

/// A cake's price with VAT added: the whole price and the rate on top.
function with_vat(price: CakePrice, rate: VatRate) -> CakePrice {
    return CakePrice(price * (100% + rate))
}

/// What is trimmed off a shelf cut from a 2.5262 m board: 15% of it.
function offcut() -> Offcut {
    var total: Length = 2metre + 45cm + 3inch
    var trim: Length = total * 15%
    return Offcut(trim)
}

/// The offcut for the customer, in centimetres.
function offcut_label(customer: Locale) -> PresentationText {
    return text.format(offcut(), locale: customer, unit: LengthUnit.centimetre)
}

/// How much of a batch passed, from the share that did.
function pass_rate(good_share: Share) -> PassRate {
    return PassRate(good_share)
}

/// A rate for the customer, as their locale writes a percentage.
function rate_label(rate: PassRate, customer: Locale) -> PresentationText {
    return text.format(rate, locale: customer)
}

/// Each of four people's share of a cake.
function cake_share() -> Fraction {
    return Fraction {
        numerator: 1
        denominator: 4
    }
}
```

| Line | What it does |
|---|---|
| `type VatRate = Percentage {` | A percentage with limits, here `0%` to `100%` |
| `return CakePrice(price * rate)` | Works out the VAT, rounds it to a penny, and makes it a `CakePrice` again |
| `return CakePrice(price * (100% + rate))` | Adds the rate to `100%` first, so the price is rounded once |
| `var total: Length = 2metre + 45cm + 3inch` | Adds lengths written in different units |
| `var trim: Length = total * 15%` | Takes 15% of the length |
| `return PassRate(good_share)` | Makes a percentage from a `Decimal`: `0.25` is `25%` |
| `return Fraction {` | Builds a fraction from its two parts |

The tests show what each gives:

```jadpo check project=percentages file=main.test.jadpo
test "a percentage scales money, numbers and quantities" {
    var cake: CakePrice = CakePrice(money.from_minor(1250, Currency.gbp))
    assert vat_on(cake, 20%) == money.from_minor(250, Currency.gbp)
    assert with_vat(cake, 20%) == money.from_minor(1500, Currency.gbp)
    var penny_cake: CakePrice = CakePrice(money.from_minor(100, Currency.gbp))
    assert vat_on(penny_cake, 12.5%) == money.from_minor(12, Currency.gbp)
    assert 50% * 20% == 10%
    assert 20% + 5% == 25%
}

test "the offcut is exact in metres and shown in centimetres" {
    assert offcut() == 0.37893metre
    assert offcut_label(Locale.en_gb) == "37.893 cm"
    assert offcut_label(Locale.de_de) == "37,893 cm"
}

test "a ratio becomes a percentage, and fractions are written as people write them" {
    assert pass_rate(0.25) == 25%
    assert rate_label(pass_rate(0.175), Locale.en_gb) == "17.5%"
    assert text.from(pass_rate(0.175)) == "17.5%"
    assert text.from(cake_share()) == "1/4"
    assert cake_share().denominator == 4
}
```

A percentage in an entity takes one `numeric` column, holding the fraction.
Here `Voucher` is an [entity](05-data.md#entities-and-the-id), a kind of stored
record:

```jadpo check project=percentage-vouchers file=app.jadpo hidden
application {}
```

```jadpo check project=percentage-vouchers file=domains/bakery/types/discount_rate.jadpo hidden
/// A discount off a cake, as a percentage of its price.
type DiscountRate = Percentage {
    min: 0%
    max: 100%
}
```

```jadpo check project=percentage-vouchers file=domains/bakery/entities/voucher.jadpo migrate=initial
use bakery/types { DiscountRate }

/// A voucher a customer brings to the counter.
entity Voucher {
    id: Uuid
    reduction: DiscountRate  // one `numeric` column: 0.15 for 15%
}
```

```jadpo check project=percentage-vouchers file=domains/bakery/actions/issue_voucher.jadpo hidden
use bakery/entities { Voucher }
use bakery/types { DiscountRate }

/// Issues a voucher taking `reduction` off a cake's price.
action issue_voucher(reduction: DiscountRate) -> Voucher {
    return Voucher.create {
        set: {
            reduction: reduction
        }
    }
}
```

```jadpo check project=percentage-vouchers file=domains/bakery/actions/issue_voucher.test.jadpo
use bakery/entities { Voucher }

test "a voucher keeps its discount as it was issued" {
    var voucher_made: Voucher = issue_voucher(15%)
    var voucher_on_file: Voucher = attempt Voucher.get(voucher_made.id)
    assert voucher_on_file.reduction == 15%
    assert text.from(voucher_on_file.reduction) == "15%"
}
```

## SQL forms
<!-- topic: sql-forms -->

Many operations have a **SQL form**: a PostgreSQL 16 expression that gives
exactly the result the operation gives. Jadpo uses it to do the work in the
database instead of reading every row into your app. You never write one. The
tables on this page list them so you can tell which operations work in these
three places:

- **Computed backfills.** A backfill whose every operation has a SQL form runs
  as one `UPDATE` for each batch. Any other runs through `jadpo migrate apply`,
  which reads and writes each batch ([Computed
  backfills](05-data.md#computed-backfills)). Both are correct, and the first
  is faster.
- **Aggregate queries.** A query that counts or sums is always one statement
  ([Counts, sums and groups](06-reads-and-writes.md#counts-sums-and-groups)).
  It uses the SQL forms of its time buckets (`temporal.year`, `temporal.month`
  and `temporal.day` of a date, and `temporal.bucket` of an instant) and its
  averages (`decimal.divide`).
- **Conditions.** A query's condition may compare an operation of a field, with
  its other arguments written out, through an index on the form ([Operations in
  conditions](06-reads-and-writes.md#operations-in-conditions)). Otherwise
  conditions compute nothing. A one-step update's `set:` works out a stored
  field only with `+` and `-` ([Counters and other one-step
  updates](06-reads-and-writes.md#counters-and-other-one-step-updates)).

### What has no SQL form

- **An operation that can fail,** since a statement can't map a failure to a row.
- **Some arguments.** Examples are a rounding mode that isn't written out,
  `text.from` with `form:` or of a time, and `hash.sha256` of a secret value. A
  form takes columns of built-in types, JSON, ranges of built-in types and
  money's two columns, or values the call writes out, such as `decimal.round`'s
  `scale:` or `text.pad_start`'s `fill:`.
- **`lower` and `upper`.** PostgreSQL 16's follow the database's collation, so
  they could differ from Jadpo's.
- **Anything about a list, set or map except `count`.**

### How the results stay the same

You need these details only when you read the SQL. Each form in the tables is
tested against the operation itself over a hundred thousand inputs on live
PostgreSQL, on the same columns a backfill reads. The results must match,
places and widths included, and an input the operation stops on must fail the
statement.

- **`none`.** Your code handles `none` before calling an operation, so a form
  never sees it. `range.intersection`, whose result may be `none`, gives `NULL`
  for it.
- **Whole numbers are `bigint`.** A field with a narrow range is stored in a
  `smallint` or an `integer` ([Storage types](05-data.md#storage-types)), which
  would overflow sooner than an `Int`. So arguments are widened first,
  `char_length` and `jsonb_array_length` are cast, and a value tested against a
  range is cast to the range's end type.
- **Decimals keep their places.** A `numeric` carries its places as a `Decimal`
  does. `decimal.round` leaves a value with at most `scale:` places as it is,
  where PostgreSQL's `round(x, s)` would add zeros (`1.5` to two places stays
  `1.5`). `decimal.divide` works the quotient out exactly with `div` and `mod`,
  never with PostgreSQL's `/`, which chooses its own places.
- **Overflow stops the statement.** A whole number past 64 bits or a decimal
  past 38 digits is a defect in Jadpo, and the form fails there too. So a
  backfill stops at the same row.
- **`temporal.period_between` doesn't use `age`.** It counts the months between
  the two dates, one fewer when the end's day of the month hasn't reached the
  start's (one more going back). It steps once toward zero where adding them to
  the start, years first and then months, each clamped to a month's last day,
  would pass the end. The days are what is left. Year 0 is PostgreSQL's 1 BC,
  whose `extract` gives -1, and the form counts from year 0 as Jadpo does. The
  result is the three columns a `CalendarPeriod` is stored in.
- **Large counts are clamped.** `left`, `right`, `substr`, `lpad` and `rpad`
  take a 32-bit `integer`. Text is never longer than a gigabyte, so a larger
  count means the same as the largest.
- **Text is compared in code points,** as queries sort it ([What can be
  sorted](06-reads-and-writes.md#what-can-be-sorted)), with `COLLATE "C"`
  indexes ([Indexes](05-data.md#indexes)). The database's collation makes no
  difference.
- **Trimming** removes Unicode's 25 `White_Space` characters, in SQL as in Jadpo.
- **Session settings change nothing.** Dates are added without a zone and
  escapes are written `E'...'`, so the session's time zone, date style,
  interval style and `standard_conforming_strings` have no effect.
- **A list or set is a `jsonb` array and a map a `jsonb` object** ([Entities,
  stores and migrations](05-data.md)), which is how `count` reads them.

### Operators in a backfill

A backfill's operators and conditions have SQL forms too. Here `a` and `b` are
the operands:

| Operator | Operands | SQL form |
|---|---|---|
| `and`, `or` | `Bool` | `CASE WHEN a THEN b ELSE FALSE END`, `CASE WHEN a THEN TRUE ELSE b END`, so they stop early as the runtime does |
| `not` | `Bool` | `NOT a` |
| `==`, `!=` | two of one kind: whole numbers and decimals, text and enums, `Bool`, `Uuid`, `Bytes`, dates, instants, durations | `a = b`, `a <> b`, text `COLLATE "C"`, whole numbers as `bigint` |
| `<`, `<=`, `>`, `>=` | numbers, dates, instants, durations | `a < b` |
| `+`, `-`, `*`, `/`, `%`, unary `-` | whole numbers | each as `bigint`, so it overflows where an `Int` does; `/` and `%` drop the remainder toward zero |
| `+`, `-` | decimals, or a decimal and a whole number | the sum at the larger scale, stopping where the runtime's 128-bit mantissas or 38 digits would |
| unary `-` | decimals | `-a` |
| `+`, `-` | durations | as `bigint` milliseconds |
| `+` | text | `a \|\| b` |
| `x == none`, `x != none` | a value that may be `none` | `x IS NULL`, `x IS NOT NULL` |
| `if` chains, `match` | a function's `if`s whose branches return; a `match` on a plain variant, `true`, `false`, a literal, `none` or `some` | `CASE`, which works out only the branch it takes |

A decimal's `*` and `/`, `in`, `matches`, and the operators on money,
quantities, percentages, periods and times moved by a duration have no
form yet.

In the tables below, `x` is the first argument and `a`, `b` the others.

## Lists
<!-- topic: lists -->

A list holds items of one type in order, like an array in TypeScript,
except that it never changes: every operation that changes a list gives
you a new one. Each operation is called through the `list` namespace, as
`list.<name>`. In the table below, `T` is the item type.

The list fixes the item type. A list written out of values fixes it for
the call it is passed to, as in `list.sort_by([oat, zopf], product ->
...)`. A list with a literal in it takes the parameter's type.

Some operations take a function, written inline as `item -> expression`
([Passing functions](03-logic.md#passing-functions)): `list.filter(loaves, loaf
-> loaf.stale)`. `list.zip_with` gives its function two values, an item from
each list, so you write two parameters in parentheses: `(loaf, goal) -> ...`.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `count(items)` | `Int`, at least 0 | | `jsonb_array_length(x)::bigint` |
| `contains(items, item)` | `Bool`: an item `==` `item` | | none |
| `map(items, each)` | `List<U>`, in order | | none |
| `filter(items, keep)` | `List<T>`, the items `keep` accepts, in order | | none |
| `sum(items)` | `Int` or `Decimal`, the items added; `0` for none. Items built on `Int` or `Decimal`; `Money` uses `money.sum` | overflow is a defect | none |
| `any(items, check)` | `Bool`: `check` accepts at least one; `false` for none | | none |
| `all(items, check)` | `Bool`: `check` accepts every one; `true` for none | | none |
| `find(items, check)` | `T?`, the first item `check` accepts | | none |
| `first(items)`, `last(items)` | `T?` | | none |
| `at(items, position)` | `T?`, the item at `position` (0 is the first); `position` never negative | | none |
| `min_by(items, key)`, `max_by(items, key)` | `T?`, the item with the smallest or largest key; the first of equal ones | | none |
| `sort_by(items, key, locale:)` | `List<T>`, ordered by `key` ascending; equal keys keep their order. `key` gives a number, a time, a date, a duration, text or a standard type the contract orders (`Money` of one currency): text in code points as queries sort it, or by a locale's rules with `locale:` | | none |
| `reverse(items)` | `List<T>`, last item first | | none |
| `distinct(items)` | `List<T>`, each item's first occurrence, by `==` | | none |
| `slice(items, from, count)` | `List<T>`, up to `count` items from position `from`, cut short at the end; both never negative | | none |
| `keep_first(items, n)`, `keep_last(items, n)` | `List<T>`, at most `n` items from that end; `n` never negative | | none |
| `drop_first(items, n)`, `drop_last(items, n)` | `List<T>` without `n` items from that end; all gone when `n` is longer; `n` never negative | | none |
| `append(items, item)` | `List<T>`, `item` added at the end | | none |
| `concat(first, second)` | `List<T>`, `first`'s items then `second`'s | | none |
| `flatten(lists)` | `List<T>` from a `List<List<T>>`, in order | | none |
| `group_by(items, key)` | `Map<K, List<T>>`: each key with its items in order | | none |
| `zip_with(first, second, (a, b) -> ...)` | `List<U>`, pairing items by position, as long as the shorter | | none |

### Adding and removing items

A list never changes ([Values never
change](02-values-and-types.md#values-never-change)), so there is no push or
pop. `list.append(items, item)` gives a new list with the item added. To take
the last item off, read it with `list.last`, and `list.drop_last(items, 1)`
gives the rest.

`keep_first`, `keep_last`, `drop_first` and `drop_last` cut from either end,
and text has the same four. `slice` takes a part from the middle.

### Reading one item

There is no `items[i]`, because the position might be past the end. `list.at`
gives `T?`, and you handle the missing case with `match`.

A count or a position can never be negative, so no position counts back from
the end. A literal below `0`, or a value whose type has no `min` of at least
`0`, is `type.argument_negative`. A call's result is a plain `Int`,
`list.count`'s included, so build it into a type with `min: 0` first.

### Sorting, smallest and largest

Give `sort_by` a key, and `reverse` the result for the other direction. For the
largest item use `max_by`, which reads each item once. In a query, use `order:`
and `limit:` instead.

A key must be something with an order: a number, `Text`, `Instant`,
`CalendarDate`, `Duration`, a type built on one of them, or a standard type
that is ordered. It can't be `none`. Any other key is `type.ordering_operand`.
A `ZonedTime` has no order, so sort by its instant (`temporal.instant`)
([Expressions and operators](03-logic.md#expressions-and-operators)).

Text sorts by code point, or by a language's rules with `locale:`
([Text](#text)). Every type has one fixed order
([Collections](02-values-and-types.md#collections), "Set order").

### Adding up

`sum` gives an `Int` or a `Decimal`, whichever the items are built on, and `0`
or `0.00` for an empty list. Construct the result into your own type:
`Stock(list.sum(counts))`. When the items can't be negative, the compiler knows
the sum isn't either, so you need no `attempt` for `min`. You still need one
for `max`.

There is no `reduce` or `fold`. For anything else, use a `for` loop with a `var
mut`.

### Types of the results

- **Items keep their named type,** such as `Batch`. The list doesn't keep a
  named list type, because `filter` or `drop_first` could break its
  `min_length`. Construct the result back into it ([Named collection
  construction](02-values-and-types.md#named-collection-construction)).
- **`flatten` takes a `List<List<T>>`,** and a list of a named list type
  doesn't count as one.
- **The list fixes the item type.** In a list written out for a call, as in
  `list.sort_by([oat, zopf], product -> ...)`, the values fix it. A list with a
  literal in it takes the parameter's type.
- **`group_by` and `distinct` compare with `==`,** so a key may be of any type.
  `group_by` gives its keys in their type's fixed order.

### Functions with two parameters

Only three operations give their function two values: `list.zip_with`,
`map.filter` and `map.map_values`. The last two give an entry's key and its
value. The parentheses are required for two parameters and not allowed for one:
never `(item) ->`. You don't have to use both. The operations' declarations
write such a function as `Function<K, V, U>`, the last type being its result.

The wrong number of parameters is `type.inline_function_parameters` ([Two
parameters](03-logic.md#two-parameters)). Two parameters anywhere else is
`type.inline_function_placement`, which names the three operations.

### `collection` has moved

`collection` is a reserved namespace with no operations. A call through it is
`semantic.standard_operation_moved`, and its edit writes `list.`, `set.` or
`map.`, by the type of the call's first value where that is a name or a field,
and `list.` otherwise.

### A day's baking

This example works out figures for a day's baking. Each function calls one or
two list operations:

```jadpo check project=list-operations
type BatchName = Text {
    min_length: 1
    max_length: 40
}

type BatchWeight = Mass {}

type Shelf = Int {
    min: 1
    max: 6
}

type LoafPrice = Decimal {
    scale: 2
    min: 0.00
}

type Batch = Object {
    name: BatchName
    weight: BatchWeight
    shelf: Shelf
    price: LoafPrice
}

type OverPlan = Bool {}

/// The flour a day's batches take: `list.sum` adds numbers, and
/// `units.sum` adds quantities of one kind.
function flour_needed(bakings: List<Batch>) -> BatchWeight {
    return BatchWeight(units.sum(list.map(bakings, batch -> batch.weight)))
}

/// The day's takings at full price.
function takings(bakings: List<Batch>) -> LoafPrice {
    return LoafPrice(list.sum(list.map(bakings, batch -> batch.price)))
}

/// The heaviest batch, if there is one: `max_by` reads each batch once,
/// where sorting would order them all to read one.
function heaviest(bakings: List<Batch>) -> Batch? {
    return list.max_by(bakings, batch -> batch.weight)
}

/// The batches on each shelf, in baking order.
function by_shelf(bakings: List<Batch>) -> Map<Shelf, List<Batch>> {
    return list.group_by(bakings, batch -> batch.shelf)
}

/// Whether each batch came out heavier than planned, batch by batch: a
/// two-parameter inline function is given one item from each list.
function over_plan(bakings: List<Batch>, goals: List<BatchWeight>) -> List<OverPlan> {
    return list.zip_with(bakings, goals, (batch, goal) -> OverPlan(batch.weight > goal))
}
```

| Line | What it does |
|---|---|
| `return BatchWeight(units.sum(list.map(bakings, batch -> batch.weight)))` | Takes the weight of each batch, then adds the weights. `units.sum` adds quantities, where `list.sum` adds numbers |
| `return LoafPrice(list.sum(list.map(bakings, batch -> batch.price)))` | Adds the prices. For an empty day it is `0.00` |
| `return list.max_by(bakings, batch -> batch.weight)` | Finds the heaviest batch, or `none` when there are no batches |
| `return list.group_by(bakings, batch -> batch.shelf)` | Gives a map from each shelf to its batches. You read it with `map.get` and `map.keys` ([Maps](#maps)) |
| `return list.zip_with(bakings, goals, (batch, goal) -> OverPlan(batch.weight > goal))` | Pairs each batch with its goal by position |

The tests call every other operation as well:

```jadpo check project=list-operations file=main.test.jadpo
test "list operations give new lists and keep the items as they are" {
    var rye: Batch = Batch {
        name: "Rye"
        weight: 800g
        shelf: 2
        price: 4.20
    }
    var bap: Batch = Batch {
        name: "Bap"
        weight: 90g
        shelf: 1
        price: 0.60
    }
    var spelt: Batch = Batch {
        name: "Spelt"
        weight: 800g
        shelf: 2
        price: 3.80
    }
    var day: List<Batch> = [rye, bap, spelt]
    var weights: List<BatchWeight> = [800g, 90g, 800g]
    assert flour_needed(day) == 1690g
    assert takings(day) == 8.60
    assert takings([]) == 0.00
    assert list.any(day, batch -> batch.shelf == 1)
    assert not list.all(day, batch -> batch.weight > 100g)
    assert list.find(day, batch -> batch.shelf == 2) == rye
    assert list.first(day) == rye
    assert list.last(day) == spelt
    assert list.at(day, 1) == bap
    assert list.at(day, 3) == none
    assert heaviest(day) == rye  // the first of equal keys
    assert list.min_by(day, batch -> batch.price) == bap
    assert list.sort_by(day, batch -> batch.name) == [bap, rye, spelt]
    assert list.sort_by(day, batch -> batch.weight) == [bap, rye, spelt]  // equal keys keep their order
    assert list.reverse(day) == [spelt, bap, rye]
    assert list.distinct(weights) == [800g, 90g]
    assert list.slice(day, 1, 5) == [bap, spelt]
    assert list.keep_first(day, 2) == [rye, bap]
    assert list.keep_last(day, 2) == [bap, spelt]
    assert list.drop_first(day, 1) == [bap, spelt]
    assert list.drop_last(day, 5) == []
    assert list.append([rye], bap) == [rye, bap]
    assert list.concat([rye], [bap, spelt]) == day
    assert list.flatten([[rye], [], [bap, spelt]]) == day
    assert over_plan(day, [700g, 100g, 800g]) == [true, false, false]
    assert over_plan(day, [700g]) == [true]  // as long as the shorter
}

test "group_by keeps each shelf's batches in baking order" {
    var rye: Batch = Batch {
        name: "Rye"
        weight: 800g
        shelf: 2
        price: 4.20
    }
    var bap: Batch = Batch {
        name: "Bap"
        weight: 90g
        shelf: 1
        price: 0.60
    }
    var spelt: Batch = Batch {
        name: "Spelt"
        weight: 800g
        shelf: 2
        price: 3.80
    }
    var shelves: Map<Shelf, List<Batch>> = by_shelf([rye, bap, spelt])
    assert map.keys(shelves) == [1, 2]
    assert map.get(shelves, 2) == [rye, spelt]
    assert map.get(shelves, 1) == [bap]
    assert map.get(shelves, 3) == none
    assert map.count(by_shelf([])) == 0
}
```

A count or a position that might be negative is `type.argument_negative`
([Errors](#errors)), and a key that gives something with no order, such
as a `Bool`, is `type.ordering_operand`.

## Sets
<!-- topic: sets -->

A set holds items of one type, each only once. Use one when you only care
whether something is there, such as the allergens in a recipe. A set never
changes: `set.with(items, item)` gives you a new one.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `count(items)` | `Int`, at least 0 | | `jsonb_array_length(x)::bigint` |
| `contains(items, item)` | `Bool` | | none |
| `with(items, item)` | `Set<T>` with `item`; the same set if already there | | none |
| `without(items, item)` | `Set<T>` without `item` | | none |
| `union(a, b)` | `Set<T>`, items in either | | none |
| `intersection(a, b)` | `Set<T>`, items in both | | none |
| `difference(a, b)` | `Set<T>`, items in `a` and not in `b` | | none |

- **To go through a set,** use `for`. There is no `filter`, `any`, `all` or
  `map` on a set, and no first item. The loop visits the items in their type's
  fixed order ([Collections](02-values-and-types.md#collections)), which for an
  enum is the order its variants are declared in.
- **The items keep their named type.** The set doesn't keep a named set type,
  because `without` could break its `min_length`. Construct the result back
  into it ([Named collection
  construction](02-values-and-types.md#named-collection-construction)).

This example checks recipes against the things a customer can't eat, and lists
the warnings for a label:

```jadpo check project=set-operations
type RecipeName = Text {
    min_length: 1
    max_length: 40
}

type Hazard = Enum {
    gluten
    milk
    nuts
    sesame
}

type Recipe = Object {
    name: RecipeName
    warnings: Set<Hazard>
}

type SafeToEat = Bool {}

/// Whether `recipe` carries none of the warnings in `avoid`.
function safe_for(recipe: Recipe, avoid: Set<Hazard>) -> SafeToEat {
    return SafeToEat(set.count(set.intersection(recipe.warnings, avoid)) == 0)
}

/// Every warning a tray of recipes carries, each once.
function tray_warnings(recipes: List<Recipe>) -> Set<Hazard> {
    var mut found: Set<Hazard> = []
    for recipe in recipes {
        found = set.union(found, recipe.warnings)
    }
    return found
}

/// The warnings as a label prints them: a set is walked in its canonical
/// order, which for an enum is the order its variants are declared in.
function label(warnings: Set<Hazard>) -> List<Hazard> {
    var mut shown: List<Hazard> = []
    for hazard in warnings {
        shown = list.append(shown, hazard)
    }
    return shown
}
```

| Line | What it does |
|---|---|
| `return SafeToEat(set.count(set.intersection(recipe.warnings, avoid)) == 0)` | Finds the warnings in both sets. The recipe is safe when there are none |
| `var mut found: Set<Hazard> = []` | Starts with an empty set. `[]` is a set here because the type says so |
| `found = set.union(found, recipe.warnings)` | Adds this recipe's warnings. One already there isn't added twice |
| `for hazard in warnings {` | Goes through the set in its fixed order |

```jadpo check project=set-operations file=main.test.jadpo
test "set operations give new sets" {
    var loaf: Recipe = Recipe {
        name: "Seeded loaf"
        warnings: [Hazard.sesame, Hazard.gluten]
    }
    var flapjack: Recipe = Recipe {
        name: "Flapjack"
        warnings: [Hazard.milk]
    }
    assert set.count(loaf.warnings) == 2
    assert set.contains(loaf.warnings, Hazard.sesame)
    assert not set.contains(flapjack.warnings, Hazard.nuts)
    assert set.with(loaf.warnings, Hazard.gluten) == loaf.warnings  // already there
    assert set.with(flapjack.warnings, Hazard.nuts) == [Hazard.milk, Hazard.nuts]
    assert set.without(loaf.warnings, Hazard.sesame) == [Hazard.gluten]
    var in_either: Set<Hazard> = set.union(loaf.warnings, flapjack.warnings)
    assert in_either == [Hazard.gluten, Hazard.milk, Hazard.sesame]
    assert set.intersection(loaf.warnings, [Hazard.sesame, Hazard.nuts]) == [Hazard.sesame]
    assert set.difference(loaf.warnings, [Hazard.sesame]) == [Hazard.gluten]
    assert safe_for(flapjack, [Hazard.nuts])
    assert not safe_for(loaf, [Hazard.nuts, Hazard.sesame])
    assert tray_warnings([loaf, flapjack]) == [Hazard.milk, Hazard.sesame, Hazard.gluten]
    assert label(loaf.warnings) == [Hazard.gluten, Hazard.sesame]
}
```

Two sets are equal when they hold the same items, so you can write the literal
on the right of `==` in any order.

## Maps
<!-- topic: maps -->

A map holds values by key, like a `Map` in TypeScript, except that it never
changes: `map.with(entries, key, value)` gives you a new one. Write one as
`["rye": 450]`, and an empty one as `[]`.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `count(entries)` | `Int`, at least 0 | | `(SELECT count(*) FROM jsonb_object_keys(x))` |
| `get(entries, key)` | `V?` | | none |
| `has(entries, key)` | `Bool` | | none |
| `keys(entries)` | `Set<K>` | | none |
| `values(entries)` | `List<V>`, in the canonical order of their keys | | none |
| `with(entries, key, value)` | `Map<K, V>` with `key` set to `value`, added or replaced | | none |
| `without(entries, key)` | `Map<K, V>` without `key` | | none |
| `merge(first, second)` | `Map<K, V>` with both; `second` wins where both have a key | | none |
| `filter(entries, (key, value) -> ...)` | `Map<K, V>`, the entries accepted | | none |
| `map_values(entries, (key, value) -> ...)` | `Map<K, U>`, each key with the value given for it | | none |

- **To read a value,** use `map.get`, which gives `V?`, so you handle a missing
  key with `match`. `map.has` says whether a key is there.
- **To go through a map,** loop over its keys: `for key in map.keys(prices)`.
  They come in their type's fixed order. `for` over the map itself is
  `type.mismatch`, and its edit writes `map.keys(<the map>)`.
- **To write a map out,** use a map literal where a map is expected ([A map
  literal](02-values-and-types.md#a-map-literal)). A named map type's
  `min_length` and `max_length` are checked while compiling
  (`type.invalid_literal`). A list with items in it is `type.mismatch`. Add a
  key known only while the program runs with `map.with`.
- **Keys and values keep their named types.** The map doesn't keep a named map
  type, because `without` could break its `min_length`.
- **A record isn't a map.** There is no `record[name]`: a record's fields are
  fixed, and each has its own type, such as `Customer.email`. Use a `Map` for
  keys known only while the program runs.

This example keeps a shop's stock as a map from each loaf to how many are left:

```jadpo check project=map-operations
type Loaf = Text {
    min_length: 1
    max_length: 40
}

type Stock = Int {
    min: 0
}

/// The stock after `count` more of `loaf` arrive.
function delivered(stock: Map<Loaf, Stock>, loaf: Loaf, count: Stock) -> Map<Loaf, Stock> {
    var on_hand: Stock = match map.get(stock, loaf) {
        some(found) -> found
        none -> 0
    }
    return map.with(stock, loaf, Stock(on_hand + count))
}

/// The loaves with none left, in the canonical order of their names: a
/// map is walked through its keys.
function sold_out(stock: Map<Loaf, Stock>) -> List<Loaf> {
    var mut out: List<Loaf> = []
    for loaf in map.keys(stock) {
        if (map.get(stock, loaf) == 0) {
            out = list.append(out, loaf)
        }
    }
    return out
}

/// How many loaves are on the shelves altogether.
function on_shelves(stock: Map<Loaf, Stock>) -> Stock {
    return Stock(list.sum(map.values(stock)))
}

/// The loaves to put out: any with some left, but never `withdrawn`.
function on_show(stock: Map<Loaf, Stock>, withdrawn: Loaf) -> Map<Loaf, Stock> {
    return map.filter(stock, (loaf, count) -> count > 0 and loaf != withdrawn)
}

/// Each loaf's stock once a tray of `per_tray` more arrives for it.
function restocked(stock: Map<Loaf, Stock>, per_tray: Stock) -> Map<Loaf, Stock> {
    return map.map_values(stock, (loaf, count) -> Stock(count + per_tray))
}
```

| Line | What it does |
|---|---|
| `var on_hand: Stock = match map.get(stock, loaf) {` | Reads the count for this loaf. `some(found)` is the count, and `none` becomes 0 |
| `return map.with(stock, loaf, Stock(on_hand + count))` | Gives a new map with the new count |
| `for loaf in map.keys(stock) {` | Goes through the loaves in order of name |
| `return Stock(list.sum(map.values(stock)))` | Adds up every count |
| `return map.filter(stock, (loaf, count) -> count > 0 and loaf != withdrawn)` | Keeps the entries that pass the test. The function gets the key and the value |
| `return map.map_values(stock, (loaf, count) -> Stock(count + per_tray))` | Gives each key a new value |

```jadpo check project=map-operations file=main.test.jadpo
test "map operations give new maps" {
    var no_stock: Map<Loaf, Stock> = []
    var stock: Map<Loaf, Stock> = ["Rye": 4, "Bap": 0]
    assert map.count(no_stock) == 0
    assert map.count(stock) == 2
    assert map.get(stock, "Rye") == 4
    assert map.get(stock, "Spelt") == none
    assert map.has(stock, "Bap")
    assert not map.has(stock, "Spelt")
    assert map.keys(stock) == ["Bap", "Rye"]
    assert map.values(stock) == [0, 4]  // in the canonical order of their keys
    assert map.with(stock, "Rye", 6) == ["Bap": 0, "Rye": 6]
    assert map.with(no_stock, "Rye", 4) == ["Rye": 4]
    assert map.without(stock, "Bap") == ["Rye": 4]
    assert map.without(stock, "Spelt") == stock
    var fresh: Map<Loaf, Stock> = ["Rye": 9]
    assert map.merge(stock, fresh) == ["Bap": 0, "Rye": 9]
    assert delivered(stock, "Bap", 12) == ["Bap": 12, "Rye": 4]
    assert delivered(stock, "Spelt", 3) == ["Bap": 0, "Rye": 4, "Spelt": 3]
    assert sold_out(stock) == ["Bap"]
    assert on_shelves(stock) == 4
    var three: Map<Loaf, Stock> = map.with(stock, "Spelt", 2)
    assert on_show(three, "Spelt") == ["Rye": 4]
    assert restocked(stock, 6) == ["Bap": 6, "Rye": 10]
}
```

## Ranges
<!-- topic: ranges -->

A range is everything between a start and an end, such as a booking's hours or
a band of cake sizes. There are three range types:

| Type | Holds | Its end |
|---|---|---|
| `InstantRange` | Two instants, such as a meeting | Not included, so two meetings that meet at noon don't overlap |
| `DateRange` | Two dates, such as a holiday | Included |
| `Range<T>` | Two values of any ordered type. Either can be `none`, for no limit on that side | Not included |

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `range.contains(range, value)` | `Bool`: `value` is inside, by the range's own end rule | | `x @> a` |
| `range.overlaps(a, b)` | `Bool`: the two share at least one value | | `a && b` |
| `range.intersection(a, b)` | `Range<T>?`, the shared part; `none` when they don't overlap | | `NULLIF(a * b, 'empty')` |

Both ranges in a call must be the same range type, and the result is that type
too. An `InstantRange` and a `Range<Instant>` don't mix (`type.mismatch`),
since each has its own rule for its end.

A range can't start after it ends. This is the rule `start_not_after_end`, so
building a range from values needs either a condition that shows the order or
an `attempt` ([Rules across a type's parts](#rules-across-a-types-parts)).

### Checking bookings for a clash

Here a bakery's bench is booked by the hour:

```jadpo check project=range-operations
type Booking = Object {
    bench: BenchName
    slot: InstantRange
}

type BenchName = Text {
    min_length: 1
}

type BookingTime = Instant {}

type Booked = Bool {}

type DoubleBooked = Bool {}

/// Whether the bench is booked at `at`.
function booked_at(booking: Booking, at: BookingTime) -> Booked {
    return Booked(range.contains(booking.slot, at))
}

/// Whether two bookings of one bench double_booked.
function double_booked(first: Booking, second: Booking) -> DoubleBooked {
    return DoubleBooked(first.bench == second.bench and range.overlaps(first.slot, second.slot))
}

/// The time two bookings share, if any.
function common_time(first: Booking, second: Booking) -> InstantRange? {
    return range.intersection(first.slot, second.slot)
}
```

- `range.contains` says whether an instant is inside the slot.
- `range.overlaps` says whether two slots share any time.
- `range.intersection` gives the time they share, or `none`.

You read a slot's ends as `booking.slot.start` and `booking.slot.end`.

```jadpo check project=range-operations file=main.test.jadpo
test "ranges include their start and exclude their end" {
    var morning: Booking = Booking {
        bench: "Oven bench"
        slot: InstantRange {
            start: "2026-10-26T09:00:00Z"
            end: "2026-10-26T12:00:00Z"
        }
    }
    var lunch: Booking = Booking {
        bench: "Oven bench"
        slot: InstantRange {
            start: "2026-10-26T11:00:00Z"
            end: "2026-10-26T13:00:00Z"
        }
    }
    var afternoon: Booking = Booking {
        bench: "Oven bench"
        slot: InstantRange {
            start: "2026-10-26T12:00:00Z"
            end: "2026-10-26T17:00:00Z"
        }
    }
    var nothing: Booking = Booking {
        bench: "Oven bench"
        slot: InstantRange {
            start: "2026-10-26T10:00:00Z"
            end: "2026-10-26T10:00:00Z"
        }
    }
    var lunch_overlap: InstantRange = InstantRange {
        start: "2026-10-26T11:00:00Z"
        end: "2026-10-26T12:00:00Z"
    }
    assert booked_at(morning, "2026-10-26T09:00:00Z")
    assert not booked_at(morning, "2026-10-26T12:00:00Z")
    assert double_booked(morning, lunch)
    assert not double_booked(morning, afternoon)  // they meet at noon
    assert not double_booked(morning, nothing)
    assert common_time(morning, lunch) == lunch_overlap
    assert common_time(morning, afternoon) == none
}
```

A range whose start is its end holds nothing, like the 10:00 booking in the
test. It overlaps nothing, and its intersection with anything is `none`. You
can't store one: PostgreSQL would lose its start and end, so storing it is a
fault.

When you write an `InstantRange` out, its two ends must be plain `Instant`s. A
value of your own type, such as `Moment`, is a mismatch there.

### A range of your own type

Write a `Range<T>` as `Range { start: ..., end: ... }`, giving both ends, with
`none` for no limit. A range with no limits holds every value. Reading
`range.start` or `range.end` gives a `T?`.

These are bands of cake sizes, counted in slices:

```jadpo check project=generic-ranges
type SliceCount = Int {
    min: 0
}

type CakeName = Text {
    min_length: 1
}

type Cake = Object {
    name: CakeName
    slices: SliceCount
}

type InBand = Bool {}

/// The cakes sold as large: 16 slices and up, with no upper limit.
function large() -> Range<SliceCount> {
    return Range {
        start: 16
        end: none
    }
}

/// Whether a cake's slice count is in `band`.
function in_band(cake: Cake, band: Range<SliceCount>) -> InBand {
    return InBand(range.contains(band, cake.slices))
}

/// The slice counts two bands share, if any.
function common_weights(first: Range<SliceCount>, second: Range<SliceCount>) -> Range<SliceCount>? {
    return range.intersection(first, second)
}
```

`large` has no upper limit, so its `end` is `none`. `range.contains` and
`range.intersection` work as they do for times.

```jadpo check project=generic-ranges file=main.test.jadpo
test "a range of any ordered type, either end open" {
    var medium: Range<SliceCount> = Range {
        start: 8
        end: 16
    }
    var small: Range<SliceCount> = Range {
        start: none
        end: 10
    }
    var both: Range<SliceCount> = Range {
        start: 8
        end: 10
    }
    var rye: Cake = Cake {
        name: "Rye"
        slices: 16
    }
    assert in_band(rye, large())
    assert not in_band(rye, medium)  // a range doesn't hold its end
    assert common_weights(medium, large()) == none  // they meet at 16
    assert common_weights(medium, small) == both
    assert range.overlaps(small, medium)
    assert text.from(large()) == "16/.."
}
```

### What `T` can be

`T` must be a type that `<` can compare: one built on `Int`, `Decimal`,
`Instant`, `CalendarDate` or `Duration`. Any other, `Text` included, is
`type.ordering_operand`. `Range` with no type is `type.type_argument_count`.
Where nothing says what `T` is, the first end that isn't `none` decides.

### Sending, storing and showing a range

| Where | What it looks like |
|---|---|
| As text | Each end's own text joined by `/`, with `..` for no limit: `2026-10-01/..`, as ISO 8601-2 writes it |
| In JSON | An object of `start` and `end`, with `null` for no limit |
| In the database | One column of PostgreSQL's own range type: `daterange`, `tstzrange`, `numrange`, or `int8range` for whole numbers and durations |
| Shown to people | Each end as its own type is shown, joined by ` – `, with `…` for no limit. It takes the item type's options, and none for a range of numbers ([Numbers](#numbers)) |

`text.parse(raw, as: Range<T>)` reads a range of a standard or built-in type,
such as `Range<Int>` or `Range<CalendarDate>`. A range of your own type with
rules, such as `Range<LoafWeight>`, is `type.mismatch`, since nothing would
check those rules on its ends.

Ranges have no order. An object of your own with a start and an end matches
`InstantRange`, never `Range<T>`, for `type.standard_exists`.

## Numbers
<!-- topic: numbers -->

`integer` operations work on types built on `Int`, and `decimal` operations on
types built on `Decimal`. Use them for what the operators can't do, such as
choosing how to round. `/` and `%` are in [Expressions and
operators](03-logic.md#expressions-and-operators).

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `integer.divide(dividend, divisor, rounding:)` | `Int` ([Expressions and operators](03-logic.md#expressions-and-operators)) | | every mode: `div` and `mod` with a `CASE` |
| `integer.abs(value)` | `Int`, at least 0 | overflow on the smallest `Int` is a defect | `abs(x)` |
| `integer.min(a, b)`, `integer.max(a, b)` | the smaller or larger, keeping their named type (both the same, as `+` needs) | | `LEAST(a, b)`, `GREATEST(a, b)` |
| `integer.from_decimal(value, rounding:)` | `Int`, `value` rounded to a whole number | overflow is a defect | `round(x)::bigint` for `half_up`; a `CASE` on the dropped digits for the others |
| `decimal.divide(dividend, divisor, rounding:)` | `Decimal` ([Expressions and operators](03-logic.md#expressions-and-operators)) | | every mode: as `integer.divide`, on the values scaled to the dividend's places |
| `decimal.abs(value)` | `Decimal`, at least 0, the same scale | | `abs(x)` |
| `decimal.min(a, b)`, `decimal.max(a, b)` | as for `integer` | | `LEAST(a, b)`, `GREATEST(a, b)` |
| `decimal.round(value, scale:, rounding:)` | `Decimal` with at most `scale` places; `scale:` a whole number written out, at least 0 | | `x` when it has at most `s` places, where `round` would add zeros; otherwise `round(x, s)` for `half_up`, `trunc(x, s)` for `down` and a `CASE` on the dropped digits for the others |
| `decimal.sqrt(value, scale:, rounding:)` | `Decimal`; `value` never negative | | none |
| `decimal.power(value, exponent)` | `Decimal`, exact; `exponent` a whole number, never negative | overflow is a defect | none |
| `decimal.exp(value, scale:, rounding:)`, `decimal.ln(value, scale:, rounding:)` | `Decimal`; `ln`'s `value` above 0 | `ln`: `out_of_range` | none |
| `decimal.sin(radians, scale:, rounding:)`, `decimal.cos(radians, scale:, rounding:)` | `Decimal` | | none |
| `decimal.atan2(y, x, scale:, rounding:)` | `Decimal`, radians | | none |
| `decimal.pi(scale:, rounding:)` | `Decimal` | | none |

### Rounding

You often need no call. Building a value of a type with a fixed `scale` rounds
it, with a half going to the even digit ([Conditions as
proof](02-values-and-types.md#conditions-as-proof)). Use `decimal.round` for
another way of rounding, or for fewer places than the type keeps.

| `Rounding` | What it does | 2.25 to one place |
|---|---|---|
| `half_even` | A half goes to the even digit | 2.2 |
| `half_up` | A half goes away from zero | 2.3 |
| `up` | Always away from zero | 2.3 |
| `down` | Always toward zero | 2.2 |

There is no `floor`, `ceiling` or `half_down`. In SQL, `half_up` is
PostgreSQL's `round` and `down` is `trunc`. The others are written with a
`CASE`.

`scale:` is a whole number from 0 to 18, written out at the call, as a type's
`scale` is ([Representation
types](02-values-and-types.md#representation-types)). `decimal.round` gives at
most that many places, and leaves a value with fewer as it is. The maths
operations give exactly that many: `decimal.sqrt(4.00, scale: 2, ...)` is
`2.00`.

### An `Int` and a `Decimal`

To make a `Decimal` from an `Int`, multiply: `count * 1.00` ([Expressions and
operators](03-logic.md#expressions-and-operators)). To go the other way, use
`integer.from_decimal`, which asks how to round.

### The smaller or larger of two

`min` and `max` take two values of one type and give one of them as it is.

- A literal takes the other value's type and must fit all its rules, since it
  may be the result.
- A plain number, such as `requested + 1`, makes the result plain, and so do
  two literals.
- Where one type can stand in for the other, the result has the wider type
  ([When one type can stand in for
  another](02-values-and-types.md#when-one-type-can-stand-in-for-another)). Any
  other two types are `type.mismatch`.
- Of two equal values you get the first, so `decimal.min(1.50, 1.5)` keeps
  `1.50`'s places.

### Reading and showing numbers

`text.parse(raw, as: Quantity)` reads a number, and `text.format(n, locale:)`
shows one ([What every standard type can
do](#what-every-standard-type-can-do)).

Reading accepts only plain digits with a point: no grouping, no decimal comma,
no exponent. For a spreadsheet's `1.234,50`, use a package's `decode:`.

Showing uses the locale's digits, grouping and decimal separator, and keeps
every place, as a translation's `{n}` does ([Using a
message](10-configuration-and-time.md#using-a-message)): `1234.50` is
`1,234.50` in `en_gb` and `1.234,50` in `de_de`. It takes no options, so
`zone:` or `format:` is `type.temporal_option_unused`. A `Bool` can't be shown
this way.

### Counts, weights and prices

Here a bakery rounds and compares its counts, weights and prices:

```jadpo check project=number-operations
type Portions = Int {
    min: 0
}

type TrayCount = Int {
    min: 1
    max: 12
}

type LoafCount = Int {}

type FlourWeight = Mass {
    min: 0g
}

type Hydration = Decimal {
    scale: 3
    min: 0.000
}

type LoafPrice = Decimal {
    scale: 2
    min: 0.00
}

/// How far a counted batch is from its recipe, either way. `abs` is never
/// below 0, so building `Portions` from it needs no arm.
function drift(in_batch: Portions, recipe: Portions) -> Portions {
    return Portions(integer.abs(in_batch - recipe))
}

/// The trays to bake: what was ordered, but never more than the oven
/// holds. `min` gives one of its two values as it is, still a `TrayCount`.
function trays_to_bake(requested: TrayCount, oven: TrayCount) -> TrayCount {
    return integer.min(requested, oven)
}

/// Whole loaves a sack of flour makes at 450g each: part of a loaf isn't
/// one, so the count rounds down, toward zero. Dividing a weight by a weight
/// gives a plain `Decimal`.
function loaves_from(flour: FlourWeight) -> LoafCount {
    return LoafCount(integer.from_decimal(flour / 450g, rounding: Rounding.down))
}

/// A loaf's price at a fifth off, never below the lowest price.
function sale_price(price: LoafPrice, lowest: LoafPrice) -> LoafPrice {
    return decimal.max(LoafPrice(price * 0.80), lowest)
}

/// A dough's hydration to one place, for its label.
function label_hydration(hydration: Hydration) -> Hydration {
    return Hydration(decimal.round(hydration, scale: 1, rounding: Rounding.half_up))
}

/// The price as a customer reads it, in their own locale.
function price_label(price: LoafPrice, customer: Locale) -> PresentationText {
    return text.format(price, locale: customer)
}
```

| Line | What it does |
|---|---|
| `return Portions(integer.abs(in_batch - recipe))` | Gives the difference without its sign. It is never below 0, so it always fits `Portions` |
| `return integer.min(requested, oven)` | Gives the smaller of the two, still a `TrayCount`. Writing `20` here would be an error, because `TrayCount` stops at 12 |
| `return LoafCount(integer.from_decimal(flour / 450g, rounding: Rounding.down))` | Dividing two weights gives a `Decimal`. Rounding down leaves whole loaves |
| `return decimal.max(LoafPrice(price * 0.80), lowest)` | Takes a fifth off, but never goes below `lowest` |
| `return Hydration(decimal.round(hydration, scale: 1, rounding: Rounding.half_up))` | Rounds to one place, with a half going up |

The tests check these functions, and each way of rounding to one place:

```jadpo check project=number-operations file=main.test.jadpo
test "number operations give what the page says" {
    assert drift(980, 1000) == 20
    assert drift(1020, 1000) == 20
    assert trays_to_bake(10, 8) == 8
    assert trays_to_bake(3, 8) == 3
    assert loaves_from(10kg) == 22
    assert loaves_from(449g) == 0
    assert sale_price(4.20, 3.50) == 3.50
    assert sale_price(5.00, 3.50) == 4.00
    assert label_hydration(1.250) == 1.3
    assert label_hydration(1.249) == 1.2
    assert integer.max(3, 8) == 8
    assert decimal.abs(-2.50) == 2.50
    assert decimal.min(4.20, 3.80) == 3.80
    assert price_label(1234.50, Locale.en_gb) == "1,234.50"
    assert price_label(1234.50, Locale.de_de) == "1.234,50"
}

test "every rounding mode, to one place" {
    assert decimal.round(2.25, scale: 1, rounding: Rounding.half_even) == 2.2
    assert decimal.round(2.35, scale: 1, rounding: Rounding.half_even) == 2.4
    assert decimal.round(2.25, scale: 1, rounding: Rounding.half_up) == 2.3
    assert decimal.round(-2.25, scale: 1, rounding: Rounding.half_up) == -2.3
    assert decimal.round(2.21, scale: 1, rounding: Rounding.up) == 2.3
    assert decimal.round(-2.21, scale: 1, rounding: Rounding.up) == -2.3
    assert decimal.round(2.29, scale: 1, rounding: Rounding.down) == 2.2
    assert decimal.round(-2.29, scale: 1, rounding: Rounding.down) == -2.2
    assert integer.from_decimal(2.5, rounding: Rounding.half_even) == 2
    assert integer.from_decimal(-2.5, rounding: Rounding.half_up) == -3
    assert integer.divide(7, 2, rounding: Rounding.down) == 3
}
```

A `scale:` that isn't a whole number from 0 to 18 written out at the call is
`type.mismatch`, and one below 0 is `type.argument_negative`
([Errors](#errors)).

### Roots, powers and angles

These work on `Decimal`, as there is no `Float` ([Representation
types](02-values-and-types.md#representation-types)). Each result is the true
value rounded the way you ask, so it is the same wherever the program runs.
Here they are on a bakery's tins, starters and deliveries:

```jadpo check project=number-maths
type TinSize = Decimal {
    scale: 2
    min: 0.00
}

type TinSurface = Decimal {
    scale: 2
    min: 0.00
}

type Tier = Int {
    min: 0
    max: 6
}

type RecipeScale = Decimal {
    scale: 4
}

type Growth = Decimal {
    scale: 4
    min: 0.0000
}

type Rise = Decimal {
    scale: 6
}

type ProvingTime = Decimal {
    scale: 1
    min: 0.0
}

type RoundDistance = Decimal {
    scale: 1
}

type Course = Decimal {
    scale: 6
}

type NeverRose = Failure {
    kind: FailureKind.invalid_value
}

/// The surface of a round tin, π r².
function tin_area(radius: TinSize) -> TinSurface {
    return TinSurface(decimal.pi(scale: 6, rounding: Rounding.half_even) * radius * radius)
}

/// The side of a square tin the same size, rounded down so the cake
/// fits. A size is never negative, so its square root needs no check.
function square_side(surface: TinSurface) -> TinSize {
    return TinSize(decimal.sqrt(surface, scale: 2, rounding: Rounding.down))
}

/// How much more each tier below the surface needs, at half again a tier:
/// exact, as `1.5 * 1.5 * 1.5` is.
function tier_scale(tier: Tier) -> RecipeScale {
    return RecipeScale(decimal.power(1.5, tier))
}

/// How much a starter grows over `proving`, rising all the while by
/// `rise` an hour. `e` to any power is never below 0, so `Growth` needs no arm.
function risen(rise: Rise, proving: ProvingTime) -> Growth {
    return Growth(decimal.exp(rise * proving, scale: 4, rounding: Rounding.half_even))
}

/// How fast a starter rose an hour, from how much bigger it had `grown`
/// in a day. Growth of 0 has no logarithm: a starter that shrank to
/// nothing never rose.
function hourly_rise(grown: Growth) fails NeverRose -> Rise {
    var daily: Decimal = attempt decimal.ln(grown, scale: 6, rounding: Rounding.half_even) {
        out_of_range: NeverRose
    }
    return Rise(daily / 24.0)
}

/// The direction of a customer at `northing` and `easting` from the
/// bakery, in radians clockwise from north.
function course(northing: RoundDistance, easting: RoundDistance) -> Course {
    return Course(decimal.atan2(easting, northing, scale: 6, rounding: Rounding.half_even))
}

/// Where a van is, east and north of the bakery, `driven` metres on
/// `course`.
function easting_after(driven: RoundDistance, course: Course) -> RoundDistance {
    return RoundDistance(driven * decimal.sin(course, scale: 6, rounding: Rounding.half_even))
}

function northing_after(driven: RoundDistance, course: Course) -> RoundDistance {
    return RoundDistance(driven * decimal.cos(course, scale: 6, rounding: Rounding.half_even))
}
```

| Line | What it does |
|---|---|
| `return TinSurface(decimal.pi(scale: 6, rounding: Rounding.half_even) * radius * radius)` | Works out π r², with π to 6 places |
| `return TinSize(decimal.sqrt(surface, scale: 2, rounding: Rounding.down))` | Needs no `attempt`, because `TinSurface`'s `min` rules out a negative |
| `return RecipeScale(decimal.power(1.5, tier))` | Multiplies 1.5 by itself `tier` times, exactly |
| `return Growth(decimal.exp(rise * proving, scale: 4, rounding: Rounding.half_even))` | Raises e to a power. The result is never below 0 |
| `var daily: Decimal = attempt decimal.ln(grown, scale: 6, rounding: Rounding.half_even) {` | Takes the natural logarithm. `Growth` allows 0, which has none, so the call can fail |
| `return Course(decimal.atan2(easting, northing, scale: 6, rounding: Rounding.half_even))` | Gives the angle of a direction, in radians |
| `return RoundDistance(driven * decimal.sin(course, scale: 6, rounding: Rounding.half_even))` | Turns the angle back into a distance |

Some of these have limits on what they take:

- **`sqrt`'s value and `power`'s exponent** can never be negative. The type has
  to show it, or the call is `type.argument_negative`.
- **`ln`** fails with `out_of_range` unless its value is above 0. With a
  literal above 0, or a type whose `min` is above 0, it can't fail, and an
  `attempt` there is `failure.attempt_infallible`.
- **A result past 38 digits,** such as `decimal.exp(100.0, ...)`, is a defect,
  as overflow is for `*`. So is a `power` past 38 places.

And some have results worth knowing:

- `atan2(0, 0)` is 0. `atan2(0, x)` for `x` below 0 is π.
- `power(value, 0)` is 1, with `value`'s places, and that includes `0^0`. Any
  other power keeps the places that repeated `*` keeps: `1.50` squared is
  `2.25`.
- An `exp` of a number so far below 0 that it is under half of 10^-18 gives 0,
  or, with `up`, one unit of the last place.

The compiler remembers some limits of a result, so building your own type from
it may need no `attempt` ([Conditions as
proof](02-values-and-types.md#conditions-as-proof)). `abs`, `sqrt` and `exp`
are at least 0, and `pi` is at least 3. `min` and `max` keep their arguments'
limits, and rounding never changes a value's sign. It knows nothing about `sin`
and `cos`, or a rounded value's other limits.

The tests check the functions, then each way of rounding:

```jadpo check project=number-maths file=main.test.jadpo
test "the maths gives what the page says" {
    assert tin_area(10.00) == 314.16
    assert square_side(314.16) == 17.72
    assert tier_scale(3) == 3.375
    assert tier_scale(0) == 1.0
    assert risen(0.100000, 6.0) == 1.8221
    var rise: Rise = attempt hourly_rise(2.0000)
    assert rise == 0.028881
    assert hourly_rise(0.0000) fails NeverRose
    assert course(100.0, 100.0) == 0.785398
    assert course(-100.0, 0.0) == 3.141593
    assert easting_after(1000.0, 0.523599) == 500.0
    assert northing_after(1000.0, 0.523599) == 866.0
}

test "each mode rounds the true value" {
    assert decimal.sqrt(2.0, scale: 3, rounding: Rounding.down) == 1.414
    assert decimal.sqrt(2.0, scale: 3, rounding: Rounding.up) == 1.415
    assert decimal.pi(scale: 4, rounding: Rounding.half_even) == 3.1416
    assert decimal.pi(scale: 4, rounding: Rounding.down) == 3.1415
    assert decimal.exp(1.0, scale: 5, rounding: Rounding.half_up) == 2.71828
    assert decimal.ln(10.0, scale: 5, rounding: Rounding.up) == 2.30259
}
```

## Money and payments
<!-- topic: money-and-payments -->

Use `Money` for an amount of money. It holds a whole number of the currency's
smallest units, such as pence or cents, together with the `Currency`. It is
never a decimal of pounds, so nothing is lost to rounding.

Here is a price in pounds. Save this as `main.jadpo` and run `jadpo test
main.jadpo`:

```jadpo check project=money-first
type CakePrice = Money {
    currency: Currency.gbp
}

test "a price is held in pence and shown in pounds" {
    var cake: CakePrice = CakePrice(money.from_minor(1050, Currency.gbp))
    assert text.format(cake, locale: Locale.en_gb) == "£10.50"
}
```

| Line | What it does |
|---|---|
| `type CakePrice = Money {` | Defines your own type for a price, built on `Money` |
| `currency: Currency.gbp` | Fixes its currency, so adding euros to it doesn't compile |
| `var cake: CakePrice = CakePrice(money.from_minor(1050, Currency.gbp))` | Makes £10.50 from 1050 pence |
| `assert text.format(cake, locale: Locale.en_gb) == "£10.50"` | Shows it as someone in Britain would read it |

`Money`, `Currency`, `Locale`, `money.` and `text.` are built in.

### Your own money types

A signature names a type built on `Money`, never `Money` itself ([Signatures
use named types](02-values-and-types.md#signatures-use-named-types)). The type
can set:

| Setting | What it does |
|---|---|
| `currency:` | Fixes the currency, as a `Currency` variant |
| `rounding:` | How `*` and `/` round to a whole minor unit, as a `Rounding` variant |
| `min:` and `max:` | Limits, as whole numbers of minor units |

An amount has no fields. `money.minor` and `money.currency` read its two parts.
It holds at most 2^53 - 1 minor units either side of zero, the largest whole
number JavaScript reads exactly. Going past that is overflow, a defect, as it
is for `+` on `Int`.

### Currencies

`Currency` lists the active ISO 4217 codes, 164 of them, written
`Currency.gbp`. Each knows how many digits its amounts have after the point:
`jpy` 0, `gbp` 2, `bhd` 3. Codes with no minor unit are left out: the precious
metals, the SDR, the bond-market units, `XSU`, `XUA`, `XTS` and `XXX`.

It is sent and stored as its code, `GBP`, and `text.format` gives its name,
such as "Japanese Yen". Albania's lek is `Currency.all_`, because `.all` lists
an enum's variants. Its code is still `ALL`.

Codes withdrawn since 2021 (`ANG`, `BGN`, `CUC`, `HRK`, `SLL`, `ZWL`) can be
read but not written in your code (`type.variant_retired`).

### Adding, taxing and sharing amounts

A bakery prices its cakes in pounds, takes orders from abroad in the
customer's currency, and shares a bill between friends:

```jadpo check project=money
type CakePrice = Money {
    currency: Currency.gbp  // fixed: adding another currency doesn't compile
    min: 0  // in minor units: pence
    rounding: Rounding.half_up  // how `*` and `/` round to a penny
}

type Payment = Money {}  // any currency, known only while running

type EnteredAmount = Decimal {
    scale: 2
}

type Guests = Int {
    min: 1
    max: 12
}

type AmountTooPrecise = Failure {
    kind: FailureKind.invalid_value
}

type MixedCurrencies = Failure {
    kind: FailureKind.invalid_value
}

/// A cake's price, written in pence.
function list_price() -> CakePrice {
    return CakePrice(money.from_minor(1050, Currency.gbp))  // £10.50
}

/// An amount a customer typed, in major units of their currency.
function entered(amount: EnteredAmount, currency: Currency) fails AmountTooPrecise -> Payment {
    var entered_amount: Money = attempt money.of(amount, currency) {
        too_many_places: AmountTooPrecise  // 10.50 in yen
    }
    return Payment(entered_amount)
}

/// A cake delivered: one currency, so a plain `+`.
function delivered(cake: CakePrice, delivery: CakePrice) -> CakePrice {
    return CakePrice(cake + delivery)
}

/// The VAT in a price at 20%, rounded half up to a penny.
function vat_in(total: CakePrice) -> CakePrice {
    return CakePrice(total * 0.2)
}

/// A price before VAT: dividing by a rate.
function before_vat(gross: CakePrice) -> CakePrice {
    return CakePrice(gross / 1.20)
}

/// A bill shared between friends, every penny to someone.
function bill_shares(total: CakePrice, guests: Guests) -> List<Payment> {
    return list.map(money.split(total, guests), share -> Payment(share))
}

/// Payments added up, in whatever currency they share.
function received(first: Payment, second: Payment) fails MixedCurrencies -> Payment {
    var total: Money = attempt first + second {
        currency_mismatch: MixedCurrencies  // a pound and a euro
    }
    return Payment(total)
}

/// A price for people in the reader's locale.
function price_label(cake: CakePrice, customer: Locale) -> PresentationText {
    return text.format(cake, locale: customer)
}
```

| Line | What it does |
|---|---|
| `type Payment = Money {}` | An amount in any currency, known only while the program runs |
| `var entered_amount: Money = attempt money.of(amount, currency) {` | Makes an amount from pounds and not pence. It fails when the currency has fewer places, as yen do |
| `return CakePrice(cake + delivery)` | Adds two amounts of one currency, which can't fail |
| `return CakePrice(total * 0.2)` | Multiplies, and rounds by the type's `rounding:` |
| `return CakePrice(gross / 1.20)` | Divides by a rate, to take VAT off |
| `return list.map(money.split(total, guests), share -> Payment(share))` | Shares the bill so that every penny goes to someone |
| `var total: Money = attempt first + second {` | Adds amounts whose currencies might differ, so it can fail with `currency_mismatch` |
| `return text.format(cake, locale: customer)` | Shows the price in the customer's locale |

```jadpo check project=money file=main.test.jadpo
test "amounts add, round and share in minor units" {
    var delivery: CakePrice = CakePrice(money.from_minor(250, Currency.gbp))
    var gross: CakePrice = CakePrice(money.from_minor(1200, Currency.gbp))
    var bill: CakePrice = CakePrice(money.from_minor(1000, Currency.gbp))
    assert list_price() == money.from_minor(1050, Currency.gbp)
    assert delivered(list_price(), delivery) == money.from_minor(1300, Currency.gbp)
    assert vat_in(list_price()) == money.from_minor(210, Currency.gbp)
    assert before_vat(gross) == money.from_minor(1000, Currency.gbp)
    var pence: List<Int> = list.map(bill_shares(bill, 3), share -> money.minor(share))
    assert pence == [334, 333, 333]
}

test "a currency known only while running is checked as it runs" {
    var in_yen: Payment = attempt entered(500.00, Currency.jpy)
    assert in_yen == money.from_minor(500, Currency.jpy)
    assert entered(10.50, Currency.jpy) fails AmountTooPrecise
    var euros: Payment = Payment(money.from_minor(500, Currency.eur))
    var pounds: Payment = Payment(money.from_minor(250, Currency.gbp))
    var both: Payment = attempt received(euros, euros)
    assert both == money.from_minor(1000, Currency.eur)
    assert received(euros, pounds) fails MixedCurrencies
}

test "an amount is shown, written and read one way" {
    var large: CakePrice = CakePrice(money.from_minor(123450, Currency.gbp))
    var abroad: Payment = Payment(money.from_minor(123450, Currency.eur))
    assert price_label(large, Locale.en_gb) == "£1,234.50"
    assert text.format(abroad, locale: Locale.en_us) == "€1,234.50"
    assert text.format(list_price(), locale: Locale.en_gb, precision: MoneyPrecision.whole) == "£11"
    assert text.from(list_price()) == "GBP 10.50"
    assert text.format(Currency.jpy, locale: Locale.en_gb) == "Japanese Yen"
}
```

### Checking the currency first

If you compare the currencies in an `if`, the compiler knows the answer inside
it, and `+` needs no `attempt`. Comparing with a currency written out, as in
`money.currency(paid) == Currency.gbp`, also lets you build a type that fixes
that currency:

```jadpo check project=money-proved
type Payment = Money {}

type SterlingPayment = Money {
    currency: Currency.gbp
}

/// Two payments added when they share a currency, the first otherwise.
function sum_if_shared(a: Payment, b: Payment) -> Payment {
    if (money.currency(a) == money.currency(b)) {
        return Payment(a + b)
    }
    return a
}

/// A payment in pounds, when it is one.
function sterling(paid: Payment) -> SterlingPayment? {
    if (money.currency(paid) == Currency.gbp) {
        return SterlingPayment(paid)
    }
    return none
}
```

## Exchange rates
<!-- topic: exchange-rates -->

An `ExchangeRate` says how much one currency is worth in another at a moment.
Jadpo never fetches rates: you get one from a provider, and `money.convert`
applies it.

It is an object with four fields: `from` and `to`, each a `Currency`; `rate`, a
`Decimal`; and `at`, the `Instant` it was quoted. One unit of `from` is `rate`
of `to`, so `GBP/EUR 1.17` means £1 is €1.17.

A rate isn't checked to be above 0, and a rate between a currency and itself is
allowed.

### Converting an amount

`money.convert` takes a rate only from the amount's own currency. Here a shop
prices a cake in a customer's currency, at a rate it was given that morning:

```jadpo check project=money-rates
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}

type Payment = Money {}

type WrongRate = Failure {
    kind: FailureKind.invalid_value
}

/// A cake's price in the rate's other currency, at a rate the shop was
/// given; a rate from any other currency fails.
function priced_abroad(cake: CakePrice, rate: ExchangeRate) fails WrongRate -> Payment {
    var charged: Money = attempt money.convert(cake, rate) {
        currency_mismatch: WrongRate  // a rate from euros, the wrong way round
    }
    return Payment(charged)
}

/// The same, with the rate's currency checked first, so it needs no
/// `attempt`.
function priced_if_from_pounds(cake: CakePrice, rate: ExchangeRate) -> Payment? {
    if (rate.from == Currency.gbp) {
        return Payment(money.convert(cake, rate))
    }
    return none
}
```

The first function can't tell which way round the rate is, so the call can fail
with `currency_mismatch`, and `attempt` maps it to `WrongRate`. The second
checks `rate.from` first. After that the compiler knows the rate is from
pounds, so `money.convert` needs no `attempt`.

```jadpo check project=money-rates file=main.test.jadpo
test "a rate converts from its own currency only" {
    var pounds_to_euros: ExchangeRate = ExchangeRate {
        from: Currency.gbp
        to: Currency.eur
        rate: 1.17
        at: "2026-10-18T09:00:00Z"
    }
    var euros_to_pounds: ExchangeRate = ExchangeRate {
        from: Currency.eur
        to: Currency.gbp
        rate: 0.85
        at: "2026-10-18T09:00:00Z"
    }
    var cake: CakePrice = CakePrice(money.from_minor(1050, Currency.gbp))
    var in_euros: Payment = attempt priced_abroad(cake, pounds_to_euros)
    assert in_euros == money.from_minor(1228, Currency.eur)  // €12.285, half to even
    assert priced_abroad(cake, euros_to_pounds) fails WrongRate
    assert priced_if_from_pounds(cake, pounds_to_euros) == money.from_minor(1228, Currency.eur)
    assert priced_if_from_pounds(cake, euros_to_pounds) == none
    assert text.from(pounds_to_euros) == "GBP/EUR 1.17 2026-10-18T09:00:00Z"
}
```

The compiler learns an amount's currency from its type or from how it was made.
It learns a rate's from a rate written out, or from a condition such as
`rate.from == Currency.gbp` or `rate.from == money.currency(price)`. When it
knows both and they differ, the call is `type.mismatch`. When it knows the
rate's `to`, you can build a type that fixes that currency without an
`attempt`.

Here the condition says the rate is from euros, and the cake is in
pounds:

```jadpo check project=money-rate-inverted expect=type.mismatch
type CakePrice = Money {
    currency: Currency.gbp
}

type Payment = Money {}

/// A cake's price at a rate quoted from euros.
function priced_abroad(cake: CakePrice, rate: ExchangeRate) -> Payment? {
    if (rate.from == Currency.eur) {
        return Payment(money.convert(cake, rate))
    }
    return none
}
```

```text output
error: `rate` converts from EUR, and `cake` is in GBP
 --> main.jadpo:10:44
   |
10 |         return Payment(money.convert(cake, rate))
   |                                            ^^^^ a rate from EUR
  reason: `money.convert` applies a rate to an amount in the rate's `from` currency. `cake` is in GBP and `rate` converts from EUR, as their types, how they were made or a condition around the call fix, so the rate is the wrong way round or for another currency.
  next: Pass a rate from GBP, or an amount in EUR (agent)
  rule: type.mismatch
  help: https://jadpo.dev/docs/errors/type.mismatch

check failed: 1 error, 1 file
```

### A type for one pair of currencies

If your app always converts the same way, say so in a type: `type PoundsToEuros
= ExchangeRate { from: Currency.gbp, to: Currency.eur }`. You check a rate
once, where it arrives. After that no conversion needs an `attempt`, and a rate
the wrong way round doesn't compile. You can also fix just one side, as in
`type FromPounds = ExchangeRate { from: Currency.gbp }`:

```jadpo check project=money-rate-types
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}

type EuroPrice = Money {
    currency: Currency.eur
}

/// The rate a shop is given each morning for pricing in euros.
type PoundsToEuros = ExchangeRate {
    from: Currency.gbp  // fixed: a rate from euros doesn't compile
    to: Currency.eur
}

type QuoteJson = Text {}

type WrongRate = Failure {
    kind: FailureKind.invalid_value
}

type NotARate = Failure {
    kind: FailureKind.invalid_value
}

/// A cake's price in euros: the rate's type fixes both currencies, so
/// the call needs no `attempt` and the result is in euros.
function priced_in_euros(cake: CakePrice, rate: PoundsToEuros) -> EuroPrice {
    return EuroPrice(money.convert(cake, rate))
}

/// The morning's rate, checked once, where it arrives.
function morning_rate(todays_quote: ExchangeRate) fails WrongRate -> PoundsToEuros {
    return attempt PoundsToEuros(todays_quote) {
        from: WrongRate  // a rate from euros, the wrong way round
        to: WrongRate  // a rate to dollars
    }
}

/// A rate a provider sent as JSON.
function sent_rate(sent: QuoteJson) fails NotARate -> PoundsToEuros {
    return attempt json.read(sent, as: PoundsToEuros) {
        malformed: NotARate
        mismatch: NotARate  // other currencies
    }
}
```

| Line | What it does |
|---|---|
| `from: Currency.gbp` | Fixes what the rate converts from |
| `return EuroPrice(money.convert(cake, rate))` | Needs no `attempt`: both currencies are known, and the result is in euros |
| `return attempt PoundsToEuros(todays_quote) {` | Checks an `ExchangeRate` and makes it the narrower type |
| `from: WrongRate` | The failure when the rate converts from another currency. `to:` is the same for the other side |
| `return attempt json.read(sent, as: PoundsToEuros) {` | Reads a rate from JSON and checks its currencies in the same step |

- **You build a rate type from an `ExchangeRate`** ([Representation
  types](02-values-and-types.md#representation-types)): `PoundsToEuros(rate)`,
  or `PoundsToEuros(ExchangeRate { ... })` for one written out. `PoundsToEuros
  { ... }` is `type.not_record`.
- **`from` and `to` need no line in the `attempt`** when the compiler already
  knows them, from the value's type, a rate written out, or a condition on
  `rate.from` and `rate.to`. A line for a currency the type leaves open is
  `failure.unknown_mapping`.
- **An amount in another currency** is `type.mismatch`, with both currencies in
  its label (`a rate from EUR to GBP`). An amount whose currency is known only
  while running can still fail with `currency_mismatch`.
- **When it is read,** a wrong currency is `mismatch` in `json.read` and a
  request body, with the rule `from` or `to` in its `DecodeProblem`.
  `text.parse` fails with `from` or `to`, beside `malformed`.
- **In your API,** OpenAPI shows a fixed currency as an `enum` of one code, as
  it does for a `Money` type. The API record writes `ExchangeRate { from: GBP,
  to: EUR }`, so changing either shows as an API change.
- **`from:` and `to:` on any other type** are `type.constraint_base`, and so is
  `currency:` on a rate type.

```jadpo check project=money-rate-types file=main.test.jadpo
test "a rate type converts from its own currency only" {
    var todays_quote: ExchangeRate = ExchangeRate {
        from: Currency.gbp
        to: Currency.eur
        rate: 1.17
        at: "2026-10-18T09:00:00Z"
    }
    var backwards_quote: ExchangeRate = ExchangeRate {
        from: Currency.eur
        to: Currency.gbp
        rate: 0.85
        at: "2026-10-18T09:00:00Z"
    }
    var rate: PoundsToEuros = attempt morning_rate(todays_quote)
    var cake: CakePrice = CakePrice(money.from_minor(1050, Currency.gbp))
    assert priced_in_euros(cake, rate) == money.from_minor(1228, Currency.eur)
    assert morning_rate(backwards_quote) fails WrongRate
    var sent: PoundsToEuros = attempt sent_rate(
        "{\"from\":\"GBP\",\"to\":\"EUR\",\"rate\":\"1.17\",\"at\":\"2026-10-18T09:00:00Z\"}"
    )
    assert sent == rate
    assert sent_rate(
        "{\"from\":\"EUR\",\"to\":\"GBP\",\"rate\":\"0.85\",\"at\":\"2026-10-18T09:00:00Z\"}"
    ) fails NotARate
}
```

Pass a rate whose type is the wrong way round, and the call doesn't compile:

```jadpo check project=money-rate-type-inverted expect=type.mismatch
type CakePrice = Money {
    currency: Currency.gbp
}

type Payment = Money {}

type EurosToPounds = ExchangeRate {
    from: Currency.eur
    to: Currency.gbp
}

/// A cake's price, at a rate whose type is the wrong way round.
function priced_abroad(cake: CakePrice, rate: EurosToPounds) -> Payment {
    return Payment(money.convert(cake, rate))
}
```

```text output
error: `rate` converts from EUR, and `cake` is in GBP
 --> main.jadpo:14:40
   |
14 |     return Payment(money.convert(cake, rate))
   |                                        ^^^^ a rate from EUR to GBP
  reason: `money.convert` applies a rate to an amount in the rate's `from` currency. `cake` is in GBP and `rate` converts from EUR, as their types, how they were made or a condition around the call fix, so the rate is the wrong way round or for another currency.
  next: Pass a rate from GBP, or an amount in EUR (agent)
  rule: type.mismatch
  help: https://jadpo.dev/docs/errors/type.mismatch

check failed: 1 error, 1 file
```

A type built on another can only narrow it
([Constraints](02-values-and-types.md#constraints)). So it can repeat a fixed
currency, leave it out, or fix one the parent leaves open, such as `to:` on a
type built on `FromPounds`. A different currency, in an amount's `currency:` or
a rate's `from:` and `to:`, is `type.constraint_contradiction`, and its fix
removes the setting:

```jadpo check project=money-currency-kept expect=type.constraint_contradiction
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}

/// A cake's price for the shop in Paris.
type ParisPrice = CakePrice {
    currency: Currency.eur
}
```

```text output
error: `currency: Currency.eur` is different from `CakePrice`'s `currency: Currency.gbp`
 --> main.jadpo:8:15
  |
8 |     currency: Currency.eur
  |               ^^^^^^^^^^^^ different from `CakePrice`'s `currency: Currency.gbp`
  reason: `CakePrice` fixes the currency at GBP, and a type built on another only narrows it, so it repeats that currency or leaves it out; with another one no value could follow both, and the type could never be built.
  next: Remove `currency:`, so the type keeps `CakePrice`'s GBP (agent)
  fix:
    8 - currency: Currency.eur
  rule: type.constraint_contradiction
  help: https://jadpo.dev/docs/errors/type.constraint_contradiction

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

## Money operations
<!-- topic: money-operations -->

These operations make, take apart, add up, share out and convert amounts of
[`Money`](#money-and-payments). To add, subtract, multiply or compare amounts,
use the ordinary operators. The "Fails" column names the failure you map in an
`attempt` ([Attempt](03-logic.md#attempt)).

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `money.from_minor(amount, currency)` | `Money` of `amount` minor units | | none |
| `money.of(amount, currency)` | `Money` from a `Decimal` in major units | `too_many_places` (more places than the currency has) | none |
| `money.minor(value)` | `Int`, the minor units | | the amount column |
| `money.currency(value)` | `Currency` | | the currency column |
| `money.sum(items, currency:)` | `Money`; `currency:` gives the zero for an empty list | `currency_mismatch` | none |
| `money.allocate(total, ratios)` | `List<Money>` in proportion to `ratios` (whole numbers), adding up to `total` exactly: leftover minor units go one each to the first shares | | none |
| `money.split(total, parts)` | `List<Money>`, `parts` near-equal shares adding up to `total`; `parts` at least 1 | | none |
| `money.mask(card)` | `MaskedCardNumber` of a `PaymentCardNumber`: its brand by its issuer range (`none` for a range no listed scheme issues) and its last four | | none |
| `money.convert(value, rate)` | `Money` in the rate's other currency, rounded half to even to its minor unit; `rate` an `ExchangeRate` the app was given | `currency_mismatch` (the rate is for another currency) | none |
| `money.apply_discount(price, discount)` | `Price`, `discount` taken off its amount and `includes_tax` kept: an amount off, or that percentage of the amount rounded half to even to a minor unit; more off than the price leaves nothing | `currency_mismatch` (an amount off in another currency) | none |

### Money arithmetic

`+`, `-` and comparisons need one currency. You can multiply money by a number
or a `Percentage`, and divide it by a `Decimal`. Dividing by an `Int` is
refused: use `money.split`. Rounding, and what happens when currencies differ,
are in [The standard operator table](#the-standard-operator-table).

### Sharing money out

`money.split` and `money.allocate` never round: every minor unit goes to
some share, so the shares always add up to the total.

- `money.split`'s `parts` must be at least 1, which the compiler checks from
  its type.
- `money.allocate`'s ratios are whole numbers. The list can't be empty
  (`type.argument_empty`) and no ratio can be negative
  (`type.argument_negative`). Ratios that are all 0 are a defect, as dividing
  by zero would be.
- Leftover minor units go one each to the first shares whose ratio isn't
  0, so a share whose ratio is 0 always gets nothing.
- A negative total, such as a refund, shares out as a payment does, and
  every share is negative.

### Calls that need no arm

Some calls can't fail, so they need no `attempt`:

- **`money.sum`,** when the items' type fixes the currency you give as
  `currency:`. That currency is also the total of an empty list.
- **`money.of`,** when the currency is written out and the amount can't have
  too many places: an `Int`, a literal with few enough, or a type whose `scale`
  is no more than the currency's.

### Converting between currencies

`money.convert` applies an `ExchangeRate` your app already has. Jadpo doesn't
fetch rates, so use a provider package for that ([Exchange
rates](#exchange-rates)).

The result is rounded half to even to the target currency's minor unit,
whatever the amount type's `rounding:` says: £10.50 at 1.17 is €12.285,
so €12.28.

### Money as text

As text, money is the currency code, a space, and the amount with exactly the
currency's number of places: `GBP 10.50`, `JPY 500`, `BHD 1.250`. `text.parse`
reads the code in any case. Any other number of places, or an amount past
[`Money`'s limit](#money-and-payments), is `malformed`.

You can't write money as a literal in code. Test reports and failed assertions
show an amount as the code that makes it: `money.from_minor(1050,
Currency.gbp)`.

### Storing money

A money field takes two columns: a `bigint` of minor units named
`<column>_amount`, and a `char(3)` named `<column>_currency` with the ISO 4217
code. It uses both even when the type fixes the currency, so you can allow
other currencies later without a migration, and a query can group by currency.

A type that fixes the currency also adds a check constraint,
`<table>_<column>_currency_check`, which holds the column to that code. A
migration adds or drops it as the type changes.

#### Adding a required amount to an existing table

A new required field needs a value for the rows already there ([Computed
backfills](05-data.md#computed-backfills)). `0` alone is refused, since money
has no literal, so construct the amount. Where the type fixes the currency,
`jadpo migrate new` suggests one: the amount nearest zero that its limits
allow. Here the orders taken before delivery was offered are recorded as
delivered free:

```jadpo check project=money-backfill file=app.jadpo hidden
application {}
```

```jadpo check project=money-backfill file=domains/bakery/types/cake_price.jadpo hidden
/// What a cake costs, in pounds.
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}
```

```jadpo check project=money-backfill file=domains/bakery/entities/order.jadpo hidden migrate=initial
use bakery/types { CakePrice }

/// A cake ordered for collection.
entity Order {
    id: Uuid
    total: CakePrice
}
```

```jadpo check project=money-backfill file=domains/bakery/entities/order.jadpo migrate=delivery
use bakery/types { CakePrice }

/// A cake ordered for collection or delivery.
entity Order {
    id: Uuid
    total: CakePrice
    delivery: CakePrice  // columns `delivery_amount` and `delivery_currency`
}
```

database/migrations/20261020T1401_delivery/changes.jadpo:

```jadpo check project=money-backfill file=database/migrations/20261020T1401_delivery/changes.jadpo migrate=finish
// changes.jadpo
/// Records the orders taken before delivery as delivered free.
migration {
    Order.delivery: {
        backfill: CakePrice(money.from_minor(0, Currency.gbp))
    }
}
```

Jadpo works out the amount and fills both columns, a batch at a time, before it
makes either required. An amount worked out from a stored one, such as
`CakePrice(Order.total * 2.5%)`, is rounded exactly as in your code: 2.5% of
£11.00 is 27.5p, kept as 28p.

### Money in JSON

Money is sent as whole minor units and a code, as Stripe sends it: `{"amount":
1050, "currency": "GBP"}`. `json.read` and `json.write` use the same shape.

- The amount is always a JSON number. It is never sent as a string,
  which is how [Values and types](02-values-and-types.md#numbers-in-json)
  sends an `Int` whose range goes past 2^53 - 1.
- JSON past `Money`'s limit is refused as `max`.
- The currency is read in any case and written in capitals.
- OpenAPI describes an object of `amount`, with the type's limits, and
  `currency`, an `enum` of one code when the type fixes it.

A provider that uses another shape is mapped in its package's `wire:`:
`Wire.minor_units` for a bare `1050`, and `Wire.number` or `Wire.text`
for `10.50` or `"10.50"` in major units
([Money in major units](11-integrations.md#money-in-major-units)).

### Showing money to people

`text.format` shows money as people in a locale write it, such as `£1,234.50`
or `1 234,50 €`. The symbol, its place, the separators and the number of places
come from CLDR. It takes three options:

| Option | Values | Default |
|---|---|---|
| `precision:` | `MoneyPrecision.minor`, or `MoneyPrecision.whole` for `£1,235`, with a half rounded away from zero | `minor` |
| `display:` | `MoneyDisplay.symbol`, `code` or `name` | `symbol` |
| `sign:` | `MoneySign.standard`, or `accounting` for `(£5.00)` | `standard` |

### Money in a translated message

Inside a [translated
message](10-configuration-and-time.md#translations-as-messages) or an email's
subject, write a money field as `{price, number, currency}`. It shows the
amount as `text.format` does with no options, in the message's locale. This is
the only style for money, and its spelling is exact:

- `{price}` for an amount, or this style on any other field, is
  `translation.placeholder_style`, whose edit writes the right one.
- Any other spelling, such as `{price,number,currency}`, is
  `translation.wording_invalid`.

A failure's `client:` fields can't be money. The client app formats those
itself, and the export has no money format yet.

### Keeping amounts in an entity

An order keeps its total in pounds, and a deposit in the customer's currency.
Each takes two columns:

```jadpo check project=money-orders file=app.jadpo hidden
application {}
```

```jadpo check project=money-orders file=domains/bakery/types/cake_price.jadpo hidden
/// What a cake costs, in pounds.
type CakePrice = Money {
    currency: Currency.gbp
    min: 0
}
```

```jadpo check project=money-orders file=domains/bakery/types/deposit.jadpo hidden
/// Money paid ahead, in the customer's currency.
type Deposit = Money {}
```

```jadpo check project=money-orders file=domains/bakery/entities/order.jadpo migrate=initial
use bakery/types { CakePrice, Deposit }

/// A cake ordered for collection.
entity Order {
    id: Uuid
    total: CakePrice  // columns `total_amount` and `total_currency`
    deposit: Deposit?
}
```

```jadpo check project=money-orders file=domains/bakery/actions/place_order.jadpo hidden
use bakery/entities { Order }
use bakery/types { CakePrice }

/// Takes an order for a cake at `total`, with nothing paid yet.
action place_order(total: CakePrice) -> Order {
    return Order.create {
        set: {
            total: total
            deposit: none
        }
    }
}
```

```jadpo check project=money-orders file=domains/bakery/actions/pay_deposit.jadpo hidden
use bakery/entities { Order }
use bakery/types { Deposit }

/// Records a deposit paid on `order`.
action pay_deposit(order: Order, paid: Deposit) -> Order {
    return Order.update(order) {
        set: {
            deposit: paid
        }
    }
}
```

```jadpo check project=money-orders file=domains/bakery/failures/order_not_found.jadpo hidden
/// No order has this id.
type OrderNotFound = Failure {
    kind: FailureKind.not_found
}
```

An update by `id` can add to a stored amount in one step, as it can add to a
count ([Counters and other one-step
updates](06-reads-and-writes.md#counters-and-other-one-step-updates)). The
database does the adding, so a surcharge another request adds at the same
moment is never lost:

```jadpo check project=money-orders file=domains/bakery/actions/add_surcharge.jadpo
use bakery/entities { Order }
use bakery/types { CakePrice }
use bakery/failures { OrderNotFound }

/// Adds `surcharge`, such as candles, to an order's total.
action add_surcharge(order_id: Order.id, surcharge: CakePrice) fails OrderNotFound -> Order {
    return attempt Order.update(order_id) {
        set: {
            total: CakePrice(Order.total + surcharge)
        }
    }
}
```

```jadpo check project=money-orders file=domains/bakery/actions/place_order.test.jadpo
use bakery/entities { Order }
use bakery/types { CakePrice, Deposit }
use bakery/actions { add_surcharge, pay_deposit }

test "an order keeps its amounts as they were written" {
    var placed: Order = place_order(CakePrice(money.from_minor(4250, Currency.gbp)))
    var order_on_file: Order = attempt Order.get(placed.id)
    assert order_on_file.total == money.from_minor(4250, Currency.gbp)
    assert order_on_file.deposit == none
    var paid: Order = pay_deposit(order_on_file, Deposit(money.from_minor(2000, Currency.eur)))
    var order_after_deposit: Order = attempt Order.get(placed.id)
    assert order_after_deposit.deposit == paid.deposit
    assert order_after_deposit.deposit == Deposit(money.from_minor(2000, Currency.eur))
}

test "the database adds a surcharge to the stored total" {
    var placed: Order = place_order(CakePrice(money.from_minor(4250, Currency.gbp)))
    var candles: Order = attempt add_surcharge(
        placed.id,
        CakePrice(money.from_minor(350, Currency.gbp))
    )
    assert candles.total == money.from_minor(4600, Currency.gbp)
    var card: Order = attempt add_surcharge(
        placed.id,
        CakePrice(money.from_minor(125, Currency.gbp))
    )
    assert card.total == money.from_minor(4725, Currency.gbp)
}
```

This works because both types fix pounds. Where only the running program knows
a currency, as with `Deposit`, `+` can fail with `currency_mismatch`, which a
statement can't map for a row, so load the record first. An amount past
`Money`'s limit fails the statement.

A query compares an amount by both its columns, so £10 and €10 are unequal, and
orders amounts by their minor units only where the field's type fixes its
currency ([Values kept in several columns or as
JSON](06-reads-and-writes.md#values-kept-in-several-columns-or-as-json)).

## Prices, discounts and rates
<!-- topic: prices-discounts-and-rates -->

Use these types for a price, an offer, a price per kilogram or litre, and the
rates a business quotes: tax, basis points and interest. They are built from
`Money`, `Percentage` and the [quantities](#physical-quantities):

| Type | What it holds | Sent as | Shown as |
|---|---|---|---|
| `Price` | `amount`, a `Money` never below 0, and `includes_tax`, a `Bool`, so a gross price is never taken for a net one | `{"amount": {"amount": 1050, "currency": "GBP"}, "includes_tax": true}` | Its amount, `£10.50` |
| `Discount` | A choice: `amount_off { amount }`, a `Money` never below 0, or `percentage_off { percentage }`, from 0% to 100% | `{"tag": "percentage_off", "percentage": "20%"}` | Its part, `£5.00` or `20%` |
| `UnitPrice` | A choice by the quantity's kind, as the UK's Price Marking Order prices goods: `per_mass`, `per_volume`, `per_length` or `per_area`, each a `price` and the amount it is `per` | `{"tag": "per_mass", "price": {...}, "per": {"value": "1", "unit": "kg"}}` | `£2.50/1 kg` |
| `TaxRate` | A `Percentage` never below 0% | `"20%"` | `20%` |
| `BasisPoints` | A whole number of hundredths of a percent, of any sign | `25`, a JSON number | `25 bp` |
| `InterestRate` | `rate`, a `Percentage` a year that may be below 0%, and `basis`, an `InterestRateBasis`: `aer`, `apr` or `flat` | `{"rate": "5.5%", "basis": "apr"}` | `5.5% APR` |

### Offers, VAT and shelf labels

Here a bakery puts offers on its cakes, works out VAT, and labels its apples
and its loan as the law and the lender write them:

```jadpo check project=prices
type WrongCurrency = Failure {
    kind: FailureKind.invalid_value
}

type ShareOff = Percentage {}

type CakeAmount = Money {}

type FormText = Text {}

type NotARate = Failure {
    kind: FailureKind.invalid_value
}

/// A cake's price with a deal taken off it; an amount off in another
/// currency fails.
function with_deal(price: Price, deal: Discount) fails WrongCurrency -> Price {
    var reduced: Price = attempt money.apply_discount(price, deal) {
        currency_mismatch: WrongCurrency
    }
    return reduced
}

/// A deal as the shop's window shows it.
function deal_label(deal: Discount, customer: Locale) -> PresentationText {
    return text.format(deal, locale: customer)
}

/// The share of the price a deal takes off, where it names one.
function share_off(deal: Discount) -> ShareOff? {
    return match deal {
        Discount.amount_off -> none
        Discount.percentage_off(off) -> ShareOff(off.percentage)
    }
}

/// The VAT on a price before tax at `rate`, rounded half to even to a
/// penny.
function vat_on(untaxed: Price, rate: TaxRate) -> CakeAmount {
    return CakeAmount(untaxed.amount * rate)
}

/// A VAT rate typed into the till's settings.
function vat_rate_from(raw: FormText) fails NotARate -> TaxRate {
    var rate: TaxRate = attempt text.parse(raw, as: TaxRate) {
        malformed: NotARate
        invalid: NotARate
    }
    return rate
}

/// Apples, priced by the kilogram as the shelf label must show them.
function apples() -> UnitPrice {
    return UnitPrice.per_mass {
        price: money.from_minor(250, Currency.gbp)
        per: 1kg
    }
}

/// The rate on the bakery's loan, as the lender quotes it.
function loan_rate() -> InterestRate {
    return InterestRate {
        rate: 6.9%
        basis: InterestRateBasis.apr
    }
}
```

| Line | What it does |
|---|---|
| `var reduced: Price = attempt money.apply_discount(price, deal) {` | Takes the offer off the price. An amount off might be in another currency, so it can fail |
| `Discount.percentage_off(off) -> ShareOff(off.percentage)` | Reads the percentage, when the offer is a percentage |
| `return CakeAmount(untaxed.amount * rate)` | Multiplies the price by the tax rate, rounded to a penny |
| `var rate: TaxRate = attempt text.parse(raw, as: TaxRate) {` | Reads `20%`. `malformed` is text that isn't a percentage, and `invalid` is one below 0% |
| `return UnitPrice.per_mass {` | Builds a price for an amount of mass: £2.50 for `1kg` |
| `return InterestRate {` | Builds a yearly rate and says how the lender works it out |

```jadpo check project=prices file=main.test.jadpo
test "a deal comes off a price either way" {
    var cake: Price = Price {
        amount: money.from_minor(1250, Currency.gbp)
        includes_tax: true
    }
    var five_off: Discount = Discount.amount_off {
        amount: money.from_minor(500, Currency.gbp)
    }
    var fifth_off: Discount = Discount.percentage_off {
        percentage: 20%
    }
    var after_five: Price = attempt with_deal(cake, five_off)
    assert after_five.amount == money.from_minor(750, Currency.gbp)
    assert after_five.includes_tax
    var after_fifth: Price = attempt with_deal(cake, fifth_off)
    assert after_fifth.amount == money.from_minor(1000, Currency.gbp)
    var in_euros: Discount = Discount.amount_off {
        amount: money.from_minor(500, Currency.eur)
    }
    assert with_deal(cake, in_euros) fails WrongCurrency
    assert deal_label(five_off, Locale.en_gb) == "£5.00"
    assert deal_label(fifth_off, Locale.en_gb) == "20%"
    assert share_off(fifth_off) == 20%
    assert share_off(five_off) == none
}

test "more off than the price leaves nothing" {
    var bun: Price = Price {
        amount: money.from_minor(300, Currency.gbp)
        includes_tax: true
    }
    var five_off: Discount = Discount.amount_off {
        amount: money.from_minor(500, Currency.gbp)
    }
    var after: Price = attempt with_deal(bun, five_off)
    assert after.amount == money.from_minor(0, Currency.gbp)
}

test "rates are shown as they are quoted" {
    var untaxed: Price = Price {
        amount: money.from_minor(1000, Currency.gbp)
        includes_tax: false
    }
    var vat: TaxRate = attempt vat_rate_from("20%")
    assert vat_on(untaxed, vat) == money.from_minor(200, Currency.gbp)
    assert vat_rate_from("-5%") fails NotARate
    assert vat_rate_from("20") fails NotARate
    assert text.format(apples(), locale: Locale.en_gb) == "£2.50/1 kg"
    assert text.format(loan_rate(), locale: Locale.en_gb) == "6.9% APR"
    var over_base: BasisPoints = 25
    assert text.format(over_base, locale: Locale.en_gb) == "25 bp"
    assert text.from(over_base) == "25"
}
```

A percentage off can't be more than 100%, and the compiler checks one you write out:

```jadpo check project=discount-past-whole expect=type.invalid_literal
/// Everything off, and more.
function clearance() -> Discount {
    return Discount.percentage_off {
        percentage: 120%
    }
}
```

```text output
error: `120%` isn't a valid `Discount.percentage_off.percentage`
 --> main.jadpo:4:21
  |
4 |         percentage: 120%
  |                     ^^^^ breaks `max: 100%`
  reason: `Discount.percentage_off.percentage` declares `max: 100%`, and the value is above 100%. A literal is checked against every rule while compiling.
  next: Use a value that `Discount.percentage_off.percentage` allows (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

### Applying a discount

`money.apply_discount(price, discount)` takes a `Price` and gives one, keeping
`includes_tax`.

- A percentage is worked out and rounded half to even to a penny before it
  comes off, so a receipt's discount line and its total agree.
- More off than the price leaves nothing, never less.
- An amount off in another currency fails with `currency_mismatch`. The program
  learns which kind of discount it has only while running, so every call needs
  an `attempt`.

### `Price`

`includes_tax` says whether the amount includes tax, so a price with tax is
never taken for one without. It is shown as its amount alone. Your app writes
"inc. VAT" itself.

### Choices: `Discount` and `UnitPrice`

Each is a choice between variants that carry their own fields, an [enum with
data](02-values-and-types.md#enums). You build one with
`Discount.percentage_off { percentage: 20% }`, read it with `match`, and it is
sent in JSON as your own enums are. `.all` refuses it, as it refuses any enum
with data.

A `UnitPrice` is what a shelf label shows. Its kinds are those UK law prices
goods by: mass, volume, length and area. It is shown over the amount in the
kind's base unit, `£2.50/1 kg`.

### `TaxRate`

A `TaxRate` is a `Percentage` that can't be below 0%. Building one below 0%
breaks `min`. It has no maximum, because some duties are above 100%. It is
written, sent and stored as a `Percentage`.

### `BasisPoints`

A `BasisPoints` is a whole number of hundredths of a percent, and may be
negative. Its text is its digits, `-25`, and it is shown with `bp` in every
locale. Nothing converts it to a `Percentage`. It stays within the whole
numbers JavaScript reads exactly.

### `InterestRate`

The `rate` is for a year, and may be below 0%. The `basis` is an
`InterestRateBasis`: `aer`, `apr` or `flat`, shown in every locale as lenders
write them, `AER`, `APR` and `flat`.

### Limits these types share

- `Price`, `Discount`, `UnitPrice` and `InterestRate` have no single text form,
  so `text.from` and `text.parse` refuse them. They have no order.
- An object of your own like one of these types isn't reported as
  `type.standard_exists`.
- None is personal data.

### Storing prices and rates

A `TaxRate` takes one `numeric` column and a `BasisPoints` one `bigint`. The
others take a column for each part. A `Price` uses `amount`, `currency` and
`includes_tax`. A choice such as `Discount` stores its variant's name in
`kind`, then a column for each part its variants hold, `NULL` where the stored
variant doesn't have it:

```jadpo check project=loan-rates file=app.jadpo hidden
application {}
```

```jadpo check project=loan-rates file=domains/bakery/entities/loan.jadpo migrate=initial
/// A loan the bakery took out, at a rate above the base rate.
entity Loan {
    id: Uuid
    over_base: BasisPoints  // one `bigint` column: 25 for 0.25%
    vat_rate: TaxRate  // one `numeric` column: 0.2 for 20%
}
```

```jadpo check project=loan-rates file=domains/bakery/actions/take_loan.jadpo hidden
use bakery/entities { Loan }

/// Records a loan at `over_base` above the base rate.
action take_loan(over_base: BasisPoints, vat_rate: TaxRate) -> Loan {
    return Loan.create {
        set: {
            over_base: over_base
            vat_rate: vat_rate
        }
    }
}
```

```jadpo check project=loan-rates file=domains/bakery/actions/take_loan.test.jadpo
use bakery/entities { Loan }

test "a loan keeps its rate over base as it was written" {
    var taken: Loan = take_loan(25, 20%)
    var on_file: Loan = attempt Loan.get(taken.id)
    assert on_file.over_base == 25
    assert on_file.vat_rate == 20%
}
```

## Bank accounts
<!-- topic: bank-accounts -->

A `BankAccount` holds the details a payment to a bank account needs. It
is a choice of the three ways an account is written down:

| Variant | What it holds | Sent as |
|---|---|---|
| `uk` | `sort_code`, a `UkSortCode`, and `account_number`, a `UkAccountNumber` | `{"tag": "uk", "sort_code": "089999", "account_number": "66374958"}` |
| `iban` | `iban`, an `Iban` | `{"tag": "iban", "iban": "GB29NWBK60161331926819"}` |
| `other` | `country`, a `Country`; `bank_code`, its bank's code where the country uses one (a US routing number, an Indian IFSC), or `none`; and `account_number`, each up to ISO 20022's lengths in capital letters and digits | `{"tag": "other", "country": "US", "bank_code": "021000021", "account_number": "123456789"}` |

Each part of `uk` and `iban` is checked: a sort code's six digits, and an
IBAN's check digits and its country's length ([Groups with the baseline
only](#groups-with-the-baseline-only)).

Use `other` for every other country. Set `bank_code` to `none` where the bank
is part of the account number, as in New Zealand. Both numbers are capital
letters and digits with no spaces or punctuation, up to 35 characters for
`bank_code` and 34 for `account_number`. Jadpo doesn't check a country's own
form there yet, and `other` doesn't refuse a country that uses IBANs.

### Paying suppliers

Here a business builds a supplier's account from an invoice, reads a payee's
from a payments form, and shows each by its last four digits:

```jadpo check project=bank-accounts
type FormText = Text {}

type NotAnAccount = Failure {
    kind: FailureKind.invalid_value
}

type ByFasterPayments = Bool {}

/// A supplier's UK account, from the sort code and number on its invoice.
function supplier_account(
    printed_code: UkSortCode,
    printed_number: UkAccountNumber
) -> BankAccount {
    return BankAccount.uk {
        sort_code: printed_code
        account_number: printed_number
    }
}

/// A payee's account as the payments form sends it.
function payee_account(sent: FormText) fails NotAnAccount -> BankAccount {
    return attempt json.read(sent, as: BankAccount) {
        malformed: NotAnAccount
        mismatch: NotAnAccount
    }
}

/// Whether a payment to the account goes by Faster Payments, which takes
/// a UK sort code and account number.
function paid_by_faster_payments(account: BankAccount) -> ByFasterPayments {
    return match account {
        BankAccount.uk -> true
        BankAccount.iban -> false
        BankAccount.other -> false
    }
}

/// An account as a payment's confirmation shows it.
function account_label(account: BankAccount, viewer: Locale) -> PresentationText {
    return text.format(account, locale: viewer)
}
```

- `BankAccount.uk { ... }` builds an account from its parts. Each part has
  already been checked by its own type.
- `json.read(sent, as: BankAccount)` reads any of the three kinds, and fails
  when a part breaks its rules.
- The `match` picks the UK accounts, which are the ones Faster Payments can pay.

```jadpo check project=bank-accounts file=main.test.jadpo
test "an account is paid by its kind and shown by its last four" {
    var supplier: BankAccount = supplier_account("089999", "66374958")
    assert paid_by_faster_payments(supplier)
    assert account_label(supplier, Locale.en_gb) == "•••• 4958"
    var abroad: BankAccount = attempt payee_account(
        "{\"tag\":\"iban\",\"iban\":\"DE89370400440532013000\"}"
    )
    assert not paid_by_faster_payments(abroad)
    assert account_label(abroad, Locale.de_de) == "•••• 3000"
    var in_dollars: BankAccount = attempt payee_account(
        "{\"tag\":\"other\",\"country\":\"US\",\"bank_code\":\"021000021\",\"account_number\":\"123456789\"}"
    )
    assert account_label(in_dollars, Locale.en_us) == "•••• 6789"
}

test "an account whose parts break their rules isn't read" {
    assert payee_account(
        "{\"tag\":\"iban\",\"iban\":\"DE89370400440532013001\"}"
    ) fails NotAnAccount
    assert payee_account(
        "{\"tag\":\"uk\",\"sort_code\":\"08-99-99\",\"account_number\":\"66374958\"}"
    ) fails NotAnAccount
    assert payee_account(
        "{\"tag\":\"other\",\"country\":\"US\",\"bank_code\":\"021000021\",\"account_number\":\"1234-5678\"}"
    ) fails NotAnAccount
}
```

A sort code you write out is checked while compiling:

```jadpo check project=bank-account-literal expect=type.invalid_literal
/// The account the business's own payments go out from.
function paying_account() -> BankAccount {
    return BankAccount.uk {
        sort_code: "08-99-99"
        account_number: "66374958"
    }
}
```

```text output
error: `"08-99-99"` isn't a valid `BankAccount.uk.sort_code`
 --> main.jadpo:4:20
  |
4 |         sort_code: "08-99-99"
  |                    ^^^^^^^^^^ not a valid `UkSortCode`
  reason: The value isn't a valid `UkSortCode`: its pattern accepts only `UkSortCode`'s canonical text, and a literal is checked while compiling.
  next: Write a valid `UkSortCode` in its canonical text (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

### Showing and storing an account

`text.format` shows only the last four characters of the account number, or of
the IBAN: `•••• 4958`. The sort code isn't shown. A `BankAccount` is
`financial` [personal data](15-personal-data.md#marking-personal-fields).

It has no single text form. It is stored as its variant's name in `kind`, then
a column for each part: `sort_code`, `account_number`, `iban`, `country` and
`bank_code`. An object of your own with a `sort_code` and an `account_number`
isn't reported as `type.standard_exists`.

### UK account numbers and the modulus check

A `BankAccount.uk` checks that a sort code is six digits and an account number
eight. It doesn't check that the two belong together. That check, called the
modulus check, needs tables that Vocalink publishes for Pay.UK, and Jadpo
includes no list its owner licenses. If your app needs the check, use a package
that includes the tables, as [Checking a code against its
list](#checking-a-code-against-its-list) shows for an airport's code. The
[design notes](notes/19-standard-library.md#uk-modulus-checking) say why.

## Physical quantities
<!-- topic: physical-quantities -->

Use a quantity type for a measured amount, such as a length, a mass, a
temperature or a file's size. The value always knows what it measures, so you
can't add a length to a mass, or mistake feet for metres.

Here is a length with limits. Save this as `main.jadpo` and run `jadpo
test main.jadpo`:

```jadpo check project=quantities-first
type ShelfLength = Length {
    min: 10cm
    max: 3metre
}

test "a length is a length, whatever unit made it" {
    var shelf: ShelfLength = 90cm
    assert shelf == 900mm
    assert text.format(shelf, locale: Locale.en_gb) == "0.9 m"
}
```

| Line | What it does |
|---|---|
| `type ShelfLength = Length {` | Defines your own type for a length |
| `min: 10cm` | Sets its limits, in any units you like |
| `var shelf: ShelfLength = 90cm` | Makes a length. The number and its unit touch |
| `assert shelf == 900mm` | The same length in another unit is equal |
| `assert text.format(shelf, locale: Locale.en_gb) == "0.9 m"` | Shows it, in metres unless you ask for another unit |

`Length`, `Locale`, `text.` and units such as `cm` are built in.

You choose a unit when you make a value and when you show one. In between, a
quantity has no unit: it is an exact `Decimal` in the kind's SI base unit. So
`1km == 1000metre`, and metres plus centimetres is just a length plus a length.

As with `Money`, a signature names a type built on a quantity, while a `var`
may be a plain `Length` ([Signatures use named
types](02-values-and-types.md#signatures-use-named-types)). All kinds can be
compared and sorted. These are the kinds, with how finely each is held:

| Kind | Base unit | Scale (smallest step) |
|---|---|---|
| `Length` | metre | 6 (a micrometre) |
| `Area` | square metre | 6 |
| `Volume` | cubic metre | 9 (a cubic millimetre) |
| `Angle` | radian | 9 |
| `Mass` | kilogram | 9 (a microgram) |
| `Pressure` | pascal | 3 |
| `Energy` | joule | 3 |
| `Power` | watt | 3 |
| `Temperature`, `TemperatureDifference` | kelvin | 3 |
| `Speed` | metre per second | 6 |
| `Frequency` | hertz | 3 |
| `Voltage` | volt | 6 |
| `Current` | ampere | 6 |
| `Illuminance` | lux | 3 |
| `SoundLevel` | decibel | 2 |
| `Concentration` | kilogram per cubic metre | 9 |
| `DataSize` | byte | 0 |
| `Bitrate` | bit per second | 0 |

### Making a quantity

You always give a unit. There are four ways to make a quantity:

| Way | Example |
|---|---|
| A literal with a unit after it | `5km`, `250g`, `2.5kg` ([Suffixed literals](#suffixed-literals)) |
| From a number and a unit | `units.of(5, LengthUnit.kilometre)` |
| From text | `text.parse("5 km", as: Length)` |
| From another value of the same kind | `RoomWidth(length)`, which checks your type's limits |

A bare number where a quantity goes is `type.unit_required`, and the error asks
for the unit. You can never decline it ([Keeping code as it is, with a
reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)),
because a number without its unit is the mistake the type exists to prevent.

A suffix that names no unit, or misses one only by case (`5mw`, between
`mW` and `MW`), is `type.unit_unknown`, which names each unit it was
near.

### Units

Each kind has an enum of its units, such as `LengthUnit`, with `millimetre`,
`centimetre`, `metre`, `kilometre`, `inch`, `foot`, `yard`, `mile` and
`nautical_mile`. There is one for each suffix under [Suffixed
literals](#suffixed-literals). A few units have no suffix: the cubic metre
(`VolumeUnit.cubic_metre`), and a `TemperatureDifference`'s `celsius`,
`fahrenheit` and `kelvin`.

A unit's code, in text and JSON, is its suffix. The cubic metre's is `cubic_metre`.

### What the suffixes mean

- `floz` is the US fluid ounce (29.5735295625 ml), since UK labels give
  millilitres.
- A degree of angle is π / 180 radians, to 30 digits.
- `psi` is a pound-force on a square inch, `kcal` the thermochemical
  4,184 J, `t` the tonne and `knot` 1,852 m an hour.

A value is converted exactly, then rounded half to even to its kind's scale. A
`Mass` is held to 9 places of a kilogram, `numeric(38, 9)`, so `1mcg` is exact,
as a medicine's dose needs. No other kind has a suffix finer than its scale.

### A literal's suffix decides its kind

A duration's suffix (`ms`, `s`, `m`, `h`, `d`) makes a `Duration`, and
any other suffix makes a quantity, matched exactly. A quantity literal
may be negative (`-40degC`); a duration literal may not.

`-` on a quantity value is refused, as it is on any value but a number
([Expressions and operators](03-logic.md#expressions-and-operators)).
Write the quantity first when you multiply: `bracket * 2`, never
`2 * bracket`, as for money.

### Quantities as text

As text, a quantity is its number in the base unit, a space, and the unit's
code: `2.5 kg`, `1000 metre`.

`text.parse` reads a number, an optional space, and any of the kind's units,
matching case exactly. Text with no number or no unit is `malformed`. Another
kind's unit, or a word that is no unit, is `unknown_unit`.

### Showing quantities to people

`text.format(value, locale:, unit:)` shows a quantity in the unit you ask for,
or in the base unit when you leave `unit:` out. It uses the locale's digits and
separators.

The number is exact where the conversion ends within the places the kind keeps.
Otherwise it is rounded to one place fewer, so `1oz`, held as 0.028349523 kg,
is shown as `1 oz`.

Lengths, areas, volumes and masses use the locale's own short name for the unit
(`252,62 cm`). The other kinds show the number, a space and the SI symbol (`21
°C`, but `90°`).

Test reports show a quantity as code writes it: `2.5262metre`, or
`units.of(0.001, VolumeUnit.cubic_metre)` for a kind whose base unit has no
suffix.

### Suffixed literals

Durations have suffixes too: `500ms`, `30s`, `5m`, `2h` and `30d`
([Durations](10-configuration-and-time.md#durations)). So `5m` is always five
minutes, and five metres is `5metre`. What a suffix means never depends on the
type expected there.

Suffixes are case-sensitive, and the longest match wins (`dB` before `d`,
`mmHg` before `mm`). The last column says why some are spelt as they are:

| Kind | Suffixes | Clash avoided |
|---|---|---|
| `Length` | `mm`, `cm`, `metre`, `km`, `inch`, `ft`, `yd`, `mi`, `nmi` | `m` is minutes; `in` is a keyword (`for x in`) |
| `Mass` | `mcg`, `mg`, `g`, `kg`, `t`, `oz`, `lb` | `µg` isn't typeable everywhere |
| `Volume` | `ml`, `litre`, `floz`, `ukgal`, `usgal` | `l` reads as `1`; `gal` alone is ambiguous |
| `Area` | `sqmm`, `sqm`, `sqkm`, `ha`, `sqft`, `acre` | `m2` puts a digit in a suffix |
| `Angle` | `deg`, `rad` | `d` is days; longest wins |
| `Temperature` | `degC`, `degF`, `kelvin` | `K` reads as thousands ("5K") |
| `Speed` | `mps`, `kmh`, `mph`, `knot` | `ms` is milliseconds |
| `Pressure` | `Pa`, `hPa`, `kPa`, `bar`, `mbar`, `psi`, `mmHg` | `h` is hours; longest wins (`mmHg` before `mm`) |
| `Energy` | `J`, `kJ`, `Wh`, `kWh`, `kcal` | `cal` refused: food labels mean `kcal` |
| `Power` | `mW`, `W`, `kW`, `MW` | `mW` and `MW` differ only by case |
| `Frequency` | `Hz`, `kHz`, `MHz`, `GHz`, `bpm` | `bps` is bits a second |
| `Voltage`, `Current` | `mV`, `V`, `kV`; `mA`, `A` | |
| `Illuminance`, `SoundLevel` | `lx`; `dB` | `d` is days; longest wins |
| `Concentration` | `mgL`, `gL` | |
| `DataSize` | `B`, `kB`, `MB`, `GB`, `TB`, `KiB`, `MiB`, `GiB`, `TiB` | `b` (bits) refused, so bytes and bits can't be confused |
| `Bitrate` | `bps`, `kbps`, `Mbps`, `Gbps` | |

`TemperatureDifference` has no suffix of its own: you get one by
subtracting two temperatures, or from `units.of`. The clinical units,
`mmHg` and `bpm` among them, are under
[Groups with the baseline only](#groups-with-the-baseline-only).

### Shelves, floors and walks

Here a joinery cuts shelves to a length the customer types, and works out
floors and walking speeds:

```jadpo check project=quantities
type ShelfLength = Length {
    min: 10cm  // a bound written with its unit, held in metres
    max: 3metre
}

type Plank = Length {}

type RoomFloor = Area {}

type WalkingPace = Speed {}

type WalkTime = Duration {
    min: 1s
}

type MilesWalked = Decimal {
    scale: 2
}

type FormText = Text {}

type ShelfUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type ShelfUnitWrong = Failure {
    kind: FailureKind.invalid_value
}

type ShelfOutOfRange = Failure {
    kind: FailureKind.invalid_value
}

/// A shelf with a bracket at each end: lengths add, whatever unit made
/// them.
function with_brackets(shelf: ShelfLength, end_block: Plank) -> Plank {
    return Plank(shelf + end_block * 2)
}

/// A shelf length a customer typed, with its unit: `90 cm`, `3 ft`.
function typed_shelf(
    raw: FormText
) fails ShelfUnreadable, ShelfUnitWrong, ShelfOutOfRange -> ShelfLength {
    var shelf: ShelfLength = attempt text.parse(raw, as: ShelfLength) {
        malformed: ShelfUnreadable  // no number, or no unit
        unknown_unit: ShelfUnitWrong  // `90 kg`
        min: ShelfOutOfRange
        max: ShelfOutOfRange
    }
    return shelf
}

/// A room's floor: a length times a length is an area.
function floor_of(width: Plank, room_depth: Plank) -> RoomFloor {
    return RoomFloor(width * room_depth)
}

/// How fast a walk went: a length over a duration is a speed.
function pace_of(stroll: Plank, stroll_time: WalkTime) -> WalkingPace {
    return WalkingPace(stroll / stroll_time)
}

/// A distance in miles, to two places.
function in_miles(stroll: Plank) -> MilesWalked {
    return MilesWalked(units.in(stroll, LengthUnit.mile, scale: 2, rounding: Rounding.half_even))
}

/// A plank's length for the reader, in centimetres.
function plank_label(plank: Plank, customer: Locale) -> PresentationText {
    return text.format(plank, locale: customer, unit: LengthUnit.centimetre)
}
```

| Line | What it does |
|---|---|
| `return Plank(shelf + end_block * 2)` | Adds two brackets to the shelf. The quantity comes before the number |
| `var shelf: ShelfLength = attempt text.parse(raw, as: ShelfLength) {` | Reads text such as `90 cm`, and names each way it can be wrong |
| `return RoomFloor(width * room_depth)` | A length times a length is an area |
| `return WalkingPace(stroll / stroll_time)` | A length divided by a duration is a speed |
| `return MilesWalked(units.in(stroll, LengthUnit.mile, scale: 2, rounding: Rounding.half_even))` | Gives the plain number of miles, to 2 places |
| `return text.format(plank, locale: customer, unit: LengthUnit.centimetre)` | Shows the length in centimetres |

```jadpo check project=quantities file=main.test.jadpo
test "lengths add across units and are shown in any" {
    var fitted: Length = 2metre + 45cm + 3inch
    assert fitted == 2.5262metre
    assert 1km == 1000metre
    assert units.of(5, LengthUnit.kilometre) == 5km
    assert plank_label(Plank(fitted), Locale.en_gb) == "252.62 cm"
    assert plank_label(Plank(fitted), Locale.de_de) == "252,62 cm"
    assert text.format(fitted, locale: Locale.en_gb) == "2.5262 m"
    assert text.from(2.5kg) == "2.5 kg"
    assert in_miles(5km) == 3.11
}

test "kinds multiply and divide as the table says" {
    assert with_brackets(90cm, 2cm) == 94cm
    assert floor_of(3metre, 2metre) == 6sqm
    assert pace_of(100metre, 8s) == 12.5mps
    assert 25degC - 20degC == units.of(5, TemperatureDifferenceUnit.kelvin)
    assert units.sum([1km, 500metre]) == 1.5km
}

test "text is read with its kind's units" {
    var shelf: ShelfLength = attempt typed_shelf("90 cm")
    assert shelf == 0.9metre
    var in_feet: ShelfLength = attempt typed_shelf("3 ft")
    assert in_feet == 0.9144metre
    assert typed_shelf("90") fails ShelfUnreadable
    assert typed_shelf("90 kg") fails ShelfUnitWrong
    assert typed_shelf("5 metre") fails ShelfOutOfRange
}
```

### Quantity arithmetic

`+` and `-` need two quantities of one kind. `*` and `/` by a plain number keep
the kind. A quantity divided by one of the same kind is a plain `Decimal`. A
divisor's type must rule out zero, and for a duration its type's `min:` does.

Two named types don't mix: `+`, `-` and `/` take two values of one named type,
or one and a plain quantity that an operator or a `units` operation made
([Expressions and operators](03-logic.md#expressions-and-operators)).

These products and quotients are defined, and any other mix is a compile
error naming the two kinds:

| Left | Operator | Right | Gives |
|---|---|---|---|
| `Length` | `*` | `Length` | `Area` |
| `Area` | `*` | `Length` | `Volume` |
| `Area` | `/` | `Length` | `Length` |
| `Volume` | `/` | `Area` | `Length` |
| `Volume` | `/` | `Length` | `Area` |
| `Length` | `/` | `Duration` | `Speed` |
| `Speed` | `*` | `Duration` | `Length` |
| `Length` | `/` | `Speed` | `Duration` |
| `Energy` | `/` | `Duration` | `Power` |
| `Power` | `*` | `Duration` | `Energy` |
| `Voltage` | `*` | `Current` | `Power` |
| `Power` | `/` | `Voltage` | `Current` |
| `Power` | `/` | `Current` | `Voltage` |
| `Mass` | `/` | `Volume` | `Concentration` |
| `Concentration` | `*` | `Volume` | `Mass` |
| `DataSize` | `/` | `Duration` | `Bitrate` |
| `Bitrate` | `*` | `Duration` | `DataSize` |
| `Temperature` | `-` | `Temperature` | `TemperatureDifference` |
| `Temperature` | `+` or `-` | `TemperatureDifference` | `Temperature` |

- **Rounding.** The result is rounded half to even to its kind's scale
  ([Creating values](02-values-and-types.md#creating-values)). For another
  rounding, use `units.in` with `rounding:`.
- **`Temperature` doesn't add to itself:** 20 °C plus 20 °C isn't 40 °C.
  It adds only a `TemperatureDifference`. `SoundLevel` is logarithmic, so
  it compares but has no `+` or `-`.
- **`Duration`** takes part in the table, but it isn't a quantity. It is
  described under [Durations](10-configuration-and-time.md#durations).

### Storing quantities

A quantity takes one `numeric` column, in the base unit at the scale in the
table above: `numeric(38, 6)` for a `Length`. The column has a comment naming
its kind and unit, `Length in metres (m)`. A query compares and orders it as a
number.

### Quantities in JSON

A quantity is sent with its unit: `{ "value": "2.5", "unit": "kg" }`. The
number is decimal text, as every `Decimal` is ([Values and
types](02-values-and-types.md)).

Jadpo writes the base unit, and reads any of the kind's units. A JSON number
for `value` fails as `type`, and another kind's unit as `unknown_unit`. OpenAPI
lists the units as an `enum`.

A provider or a device that sends a bare number, `21.5` for degrees
Celsius, is read by its package's `wire:` with the unit the number is in
named by `unit:`
([A quantity in a named unit](11-integrations.md#a-quantity-in-a-named-unit-unit)).

### `units` operations

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `units.of(value, unit)` | The quantity of `unit`'s kind: `value`, an `Int` or `Decimal`, converted exactly to the base unit and rounded half to even to the kind's scale | overflow is a defect | none |
| `units.in(value, unit, scale:, rounding:)` | `Decimal`, the quantity in `unit`, rounded | | none |
| `units.sum(items)` | The total of one kind; zero for none | overflow is a defect | none |

`units.in` needs both `scale:` and `rounding:`, as `decimal.round` does.
`units.sum` refuses a list of temperatures or sound levels
(`type.arithmetic_operand`), which don't add. A list written out takes
its first item's kind.

An entity keeps a length in metres, in one column, whatever unit it was given in:

```jadpo check project=quantity-shelves file=app.jadpo hidden
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.de_de]
}
```

```jadpo check project=quantity-shelves file=domains/joinery/types/cut_length.jadpo hidden
/// How long a shelf is cut, held in metres whatever unit it was given in.
type CutLength = Length {
    min: 10cm
    max: 3metre
}
```

```jadpo check project=quantity-shelves file=domains/joinery/entities/cut_shelf.jadpo migrate=initial
use joinery/types { CutLength }

/// A shelf cut to order.
entity CutShelf {
    id: Uuid
    cut_to: CutLength  // one `numeric(38, 6)` column, in metres
}
```

```jadpo check project=quantity-shelves file=domains/joinery/actions/cut_to_order.jadpo hidden
use joinery/entities { CutShelf }
use joinery/types { CutLength }

/// Records a shelf cut to `cut_to`.
action cut_to_order(cut_to: CutLength) -> CutShelf {
    return CutShelf.create {
        set: {
            cut_to: cut_to
        }
    }
}
```

```jadpo check project=quantity-shelves file=domains/joinery/actions/cut_to_order.test.jadpo
use joinery/entities { CutShelf }
use joinery/types { CutLength }

test "a shelf keeps its length as it was cut" {
    var shelf_made: CutShelf = cut_to_order(CutLength(2.5262metre))
    var shelf_on_file: CutShelf = attempt CutShelf.get(shelf_made.id)
    assert shelf_on_file.cut_to == 2metre + 45cm + 3inch
    assert text.format(
        shelf_on_file.cut_to,
        locale: Locale.en_gb,
        unit: LengthUnit.centimetre
    ) == "252.62 cm"
    assert text.format(
        shelf_on_file.cut_to,
        locale: Locale.de_de,
        unit: LengthUnit.centimetre
    ) == "252,62 cm"
}
```

`Percentage`, `Ratio`, `Fraction` and the `%` literal are under
[The standard operator table](#the-standard-operator-table).

## Time and calendar additions
<!-- topic: time-and-calendar-additions -->

The [time types](10-configuration-and-time.md#time-types) cover instants,
dates, durations and zones. These types add a time of day, a month, a week, a
range of dates, and an amount of calendar time such as "one month".
Recurrences, opening hours and calendar events are types too, and follow under
their own headings.

Here a month is added to a date. Save this as
`main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=calendar-first
type RentalDay = CalendarDate {}

test "a month on from the 31st is the month's last day" {
    var first_day: RentalDay = "2026-01-31"
    var one_month: CalendarPeriod = CalendarPeriod {
        years: 0
        months: 1
        days: 0
    }
    assert first_day + one_month == RentalDay("2026-02-28")
}
```

| Line | What it does |
|---|---|
| `type RentalDay = CalendarDate {}` | Defines your own type for a day |
| `var first_day: RentalDay = "2026-01-31"` | A date is written as text |
| `var one_month: CalendarPeriod = CalendarPeriod {` | Builds an amount of calendar time from its three parts |
| `assert first_day + one_month == RentalDay("2026-02-28")` | February has no 31st, so the result is its last day |

`CalendarDate` and `CalendarPeriod` are built in.

These are the operations this topic adds to `temporal`, with the ones that have
SQL forms ([A time bucket of an
instant](06-reads-and-writes.md#a-time-bucket-of-an-instant)):

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `temporal.year(value)`, `temporal.month(value)`, `temporal.day(value)` | `Int`, of a date or a local time's date ([Zones and local times](10-configuration-and-time.md#zones-and-local-times)) | | of a date: `extract`, as `bigint`, with PostgreSQL's 1 BC counted as the year 0; none of a local time, whose zone PostgreSQL's time zone database may not see as Jadpo's does |
| `temporal.bucket(instant, every:)` | `Instant`, the start of the span of `every:` that `instant` falls in, the spans counted from 1970-01-01 00:00 UTC; `every:` is a duration written out that divides a day exactly, `1s` to `1d` | | `date_bin(every, instant, '1970-01-01 00:00:00+00')`, and on a [time-series entity](05-data.md#time-series-entities-on-timescaledb) TimescaleDB's `time_bucket(every, instant, origin => '1970-01-01 00:00:00+00')`, each `every` in seconds |
| `temporal.occurrences(rule, from:, count:)` | `List<ZonedTime>`, the next `count` occurrences of a `RecurrenceRule` (RFC 5545) at or after `from`, an `Instant`, in the rule's zone; from a `CalendarDate`, `List<CalendarDate>`, the days they fall on, which a rule on dates gives; `count` 1 to 1000 | | none |
| `temporal.open_at(hours, at)` | `Bool`: an `OpeningHours` is open at the `Instant`, in its zone, across midnight and its exceptions | | none |
| `temporal.period_between(start, end)` | `CalendarPeriod` in whole years, months and days from one `CalendarDate` to another, so adding it to `start` gives `end`; negative parts when `end` is earlier | | the months between the two months, one fewer or more by the day of the month, stepped once toward zero where adding them clamps past the end, and the days left; not `age`, which borrows days from the start's month |

### `CalendarPeriod`

A `CalendarPeriod` is whole years, months and days, written `P1Y2M10D`. Use it
for "a month from now", where a `Duration` is an exact length of time and a
`DateRange` is the days between two dates.

It has no order, because a month and 30 days can't be compared. `==` compares
it part by part. It is stored in three `integer` columns. PostgreSQL's
`interval` would give `P12M` back as `P1Y`.

### Moving a date by a period

`date + period` adds the years, then the months, then the days ([The standard
operator table](#the-standard-operator-table)). `date - period` does the same
with every part negated. A day past the month's end becomes its last day, so 31
January plus a month is 28 or 29 February, and 31 March less a month is 28
February. The result keeps the date's own named type ([Arithmetic and
comparison](10-configuration-and-time.md#arithmetic-and-comparison)).

If your app must refuse such a date, call `temporal.add_months` with
`InvalidDay.reject` ([Zones and local
times](10-configuration-and-time.md#zones-and-local-times)).

A `ZonedTime` needs a `dst:` choice as well, so an operator can't move one. Use
`temporal.add_months` and its siblings.

The date comes first. `Int * period`, a `Decimal` factor and `<` on periods are
refused, as `type.arithmetic_operand` or `type.ordering_operand`. Going past
the years a date can hold is the fault `time_out_of_range`, and a part past 64
bits is an overflow, a defect.

### The period between two dates

`temporal.period_between(start, end)` gives the period to add to `start` to get
`end`. That holds for every pair of dates, and all its parts have one sign.

It counts a month once the end's day of the month reaches the start's: 30
January to 28 February is `P29D`. Going backwards it counts from the end, so
the result isn't always the forward one negated: 29 March to 25 October is
`P6M26D`, and back again is `P-6M-27D`.

It doesn't always agree with PostgreSQL's `age`, which can go past the end. For
29 January to 1 March 2028, `age` gives 1 month 3 days, and this gives `P1M1D`.

### The calendar types

| Type | Fields | Canonical text and JSON | Shown in `en_gb` |
|---|---|---|---|
| `LocalTime` | `hour` (0 to 23), `minute`, `second` (0 to 59) | `09:30:00` | by `format:`, a time format: "09:30" |
| `LocalDateTime` | `date: CalendarDate`, `time: LocalTime` | `2026-10-25T09:30:00` | by `format:`, with no zone: "25 Oct 2026, 09:30:00" |
| `Month` (enum) | `january` to `december` | `october` | "October" |
| `YearMonth` | `year` (0 to 9999), `month` (1 to 12) | `2026-10` | "October 2026" |
| `Year` | `year` (0 to 9999) | `2026` | "2026" |
| `Quarter` | `year`, `quarter` (1 to 4) | `2026-Q4` | its canonical text |
| `IsoWeek` | `year`, `week` (1 to 52, or 53) | `2026-W43` | its canonical text |
| `UtcOffset` | `minutes` (-1080 to 1080) | `+05:30` | "GMT+05:30" |
| `DateRange` | `start`, `end`, both `CalendarDate`, the end included | `2026-10-01/2026-10-31`; JSON `{ "start", "end" }` | each end by `format:`, a date format |
| `CalendarPeriod` | `years`, `months`, `days` | `P1Y2M10D` | "1 year, 2 months, 10 days" |
| `RecurrenceRule` | held as its text (RFC 5545): the first occurrence as a local time in its zone, or a date alone, a line feed, the rule | `DTSTART;TZID=Europe/London:20261026T093000` and `RRULE:FREQ=WEEKLY;BYDAY=MO`, on two lines; on dates, `DTSTART;VALUE=DATE:20240229` and `RRULE:FREQ=YEARLY` | as written |
| `OpeningHours` | held as its text (OpenStreetMap's `opening_hours`) and its zone | `Mo-Fr 09:00-17:30; Sa 10:00-16:00 [Europe/London]` | as written |
| `CalendarEvent` | `summary`; an all-day event's `first_day` and `last_day`, both included, or a timed one's `start` and `end` (`LocalDateTime`) and `zone`; `location`, `description` and `recurrence` (`RecurrenceRule`, on dates for an all-day event), each may be `none` | an RFC 5545 `VEVENT`, an all-day `DTEND` the day after the last; JSON its parts | as written |

### Calendar types are records of their parts

The types from `LocalTime` to `CalendarPeriod`, except the enum `Month`, are
records, so you read their parts: `at.hour`, `week.year`.

A part written out of range is `type.invalid_literal`, and a value that might
be out of range is `type.field_unproved`
([Objects](02-values-and-types.md#objects)). `LocalTime.hour(raw)` checks one
part. An `IsoWeek`'s week 53 in a year with 52 weeks breaks the rule
`week_in_year`, in text too.

### Calendar types as text

Each type has one text form, from ISO 8601, written in full. Only that form is read:

- `09:30:00` for a `LocalTime`, never `09:30`, `24:00:00` or a leap
  second.
- `2026-10-25T09:30:00` for a `LocalDateTime`, with no offset.
- `2026-10` for a `YearMonth`, and `2026`, in four digits, for a `Year`.
- `2026-W43` for an `IsoWeek`, with week 53 only in a year that has one.
- `+05:30` for a `UtcOffset`. UTC is `+00:00`, never `Z` or `-00:00`.
- `2026-10-01/2026-10-31` for a `DateRange`.
- `2026-Q4`, upper case, for a `Quarter`, which has no ISO 8601 form.
- `october` for a `Month`: its code is its own name, as `Weekday`'s is.

A `CalendarPeriod` writes each part that isn't zero, in the order years,
months, days, each with its own sign when negative (`P1Y-2M3D`). A period of
nothing is `P0D`. Weeks (`P1W`), a `+` and a part written as zero are refused.

### Calendar types in JSON and storage

In JSON each type is its text, except a `DateRange`, which is an object of its
two dates. A provider that sends a time without seconds, `"07:30"`, is read by
its package's `wire: Wire.hours_minutes` ([The built-in
encodings](11-integrations.md#the-built-in-encodings-wire)).

| Type | Stored in |
|---|---|
| `LocalTime` | `time` |
| `LocalDateTime` | `timestamp`, without a zone |
| `Year`, and `UtcOffset` as its minutes | one `smallint` |
| `DateRange` | `daterange` |
| `YearMonth`, `Quarter`, `IsoWeek` | a `smallint` for each part |
| `CalendarPeriod` | three `integer` columns |
| `Month` | its code |

### Which calendar types are ordered

You can compare and sort `LocalTime`, `LocalDateTime`, `YearMonth`, `Year`,
`Quarter` and `IsoWeek`. `UtcOffset`, `Month`, `Weekday`, `DateRange` and
`CalendarPeriod` have no order.

### Showing calendar types to people

`LocalTime` and `LocalDateTime` take `format:`, as the time types do,
and only a format of the parts they have. A date in a `LocalTime`'s
format, or a zone in either's, is
`type.temporal_format_part_missing` ([Errors](#errors)), and `zone:` is
`type.temporal_option_unused`. A `DateRange` shows each date by a date
format, and a clock time in it is `type.temporal_format_requires_time`.

The others take no format:

- `Month`, `YearMonth` and `Year` are written as the locale writes them:
  "October", "October 2026".
- `UtcOffset` is "GMT+05:30".
- `CalendarPeriod` is "1 year, 2 months, 10 days", with a sign on each negative
  part, and "0 days" when it is empty.
- `Quarter` and `IsoWeek` are shown as their text, `2026-Q4`, because Jadpo has
  no locale patterns for them yet.

### `DateRange`

A `DateRange` includes its last day. So a range whose start is its end holds
that one day, and two ranges that meet on a day overlap ([Ranges](#ranges)).

When you write one out, its ends must be plain `CalendarDate`s, so a named date
type is a mismatch there. An object of your own is reported as
`type.standard_exists` when it has just a first day (`start`, `starts_on` or
`start_date`) and a last day (`end`, `ends_on` or `end_date`).

### Rentals and stays

Here a rental runs for a period from its first day, and a stay is counted
between two days:

```jadpo check project=calendar
type RentalDay = CalendarDate {}

type SeenAt = Instant {}

type Rental = Object {
    first_day: RentalDay
    rental_term: CalendarPeriod
}

/// The day a rental ends: its rental_term on from the day it first_day, a day past
/// a month's end becoming that month's last day.
function rental_end(rental: Rental) -> RentalDay {
    return rental.first_day + rental.rental_term
}

/// The day it is in `zone` at `at`.
function local_day(at: SeenAt, zone: Zone) -> RentalDay {
    return RentalDay(temporal.date(temporal.in_zone(at, zone)))
}

/// How long someone has lived somewhere, in whole years, months and
/// days, from the day they moved in to `checked_on`.
function time_lived(moved_in: RentalDay, checked_on: RentalDay) -> CalendarPeriod {
    return temporal.period_between(moved_in, checked_on)
}

type InRental = Bool {}

/// Whether `day` is one of the days a rental in_rental, its last included.
function in_rental(days: DateRange, day: RentalDay) -> InRental {
    return InRental(range.contains(days, day))
}
```

| Line | What it does |
|---|---|
| `return rental.first_day + rental.rental_term` | Adds the period to the first day |
| `return RentalDay(temporal.date(temporal.in_zone(at, zone)))` | Finds which day it is in a zone at an instant |
| `return temporal.period_between(moved_in, checked_on)` | Counts the years, months and days between two dates |
| `return InRental(range.contains(days, day))` | Says whether a day is in the range, its last day included |

```jadpo check project=calendar file=main.test.jadpo
test "a period counts calendar days, whatever the clocks do" {
    var london_spring: RentalDay = local_day("2026-03-29T00:30:00Z", Zone.europe_london)
    var london_autumn: RentalDay = local_day("2026-10-25T23:30:00Z", Zone.europe_london)
    assert london_spring == RentalDay("2026-03-29")
    assert london_autumn == RentalDay("2026-10-25")
    assert time_lived(london_spring, london_autumn) == CalendarPeriod {
        years: 0
        months: 6
        days: 26
    }
    assert rental_end(
        Rental {
            first_day: london_spring
            rental_term: time_lived(london_spring, london_autumn)
        }
    ) == london_autumn
    var new_york_spring: RentalDay = local_day("2026-03-08T07:30:00Z", Zone.america_new_york)
    var new_york_autumn: RentalDay = local_day("2026-11-02T03:30:00Z", Zone.america_new_york)
    assert new_york_autumn == RentalDay("2026-11-01")
    assert text.from(time_lived(new_york_spring, new_york_autumn)) == "P7M24D"
    assert text.from(time_lived(new_york_autumn, new_york_spring)) == "P-7M-24D"
}

test "a month on from the 31st is the month's last day" {
    var rental: Rental = Rental {
        first_day: "2026-01-31"
        rental_term: CalendarPeriod {
            years: 0
            months: 1
            days: 0
        }
    }
    assert rental_end(rental) == "2026-02-28"
    assert rental.rental_term * 12 + rental.rental_term == CalendarPeriod {
        years: 0
        months: 13
        days: 0
    }
    var days: DateRange = DateRange {
        start: "2026-01-31"
        end: "2026-02-28"
    }
    assert in_rental(days, "2026-02-28")
    assert not in_rental(days, "2026-03-01")
    assert text.format(rental.rental_term * 3, locale: Locale.en_gb) == "3 months"
}
```

## Recurrences and opening hours
<!-- topic: recurrences-and-opening-hours -->

A `RecurrenceRule` says when something repeats, such as a class every Monday at
09:30. An `OpeningHours` says when a place is open, such as `Mo-Fr
09:00-17:30`. Each is held as the text that calendars and maps already use for
it.

### Classes and a bar's nights

Here `next_classes` lists the next times of a class, and `is_open` says whether
a bar is open:

```jadpo check project=schedules
type BarHours = OpeningHours {}

type CheckedAt = Instant {}

type ClassCount = Int {
    min: 1
    max: 10
}

type ClassSchedule = RecurrenceRule {}

type ClassTime = ZonedTime {}

type IsOpen = Bool {}

type SearchFrom = Instant {}

/// Whether a bar is open at `at`, by the clock in its zone.
function is_open(hours: BarHours, at: CheckedAt) -> IsOpen {
    return IsOpen(temporal.open_at(hours, at))
}

/// The next `count` classes on a timetable from `from`, each at its local
/// time in the timetable's zone.
function next_classes(
    timetable: ClassSchedule,
    from: SearchFrom,
    count: ClassCount
) -> List<ClassTime> {
    return list.map(temporal.occurrences(timetable, from: from, count: count), at -> ClassTime(at))
}
```

- `temporal.occurrences` gives the next times a rule makes, as `ZonedTime`s in
  the rule's zone.
- `temporal.open_at` reads the clock on the wall in the place's zone.

The tests show both across the nights the clocks change. The class stays at
09:30 local time, and the bar's Friday and Saturday nights run past midnight:

```jadpo check project=schedules file=main.test.jadpo
test "a class keeps its local time when the clocks change" {
    var monday_classes: List<ClassTime> = next_classes(
        "DTSTART;TZID=Europe/London:20261019T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO",
        "2026-10-19T00:00:00Z",
        3
    )
    assert list.map(monday_classes, at -> temporal.instant(at)) == [
        Instant("2026-10-19T08:30:00Z"),
        Instant("2026-10-26T09:30:00Z"),
        Instant("2026-11-02T09:30:00Z")
    ]
    var gap_days: List<ClassTime> = next_classes(
        "DTSTART;TZID=America/New_York:20260307T023000\nRRULE:FREQ=DAILY;COUNT=3",
        "2026-03-01T00:00:00Z",
        10
    )
    assert list.map(gap_days, at -> temporal.instant(at)) == [
        Instant("2026-03-07T07:30:00Z"),
        Instant("2026-03-09T06:30:00Z"),
        Instant("2026-03-10T06:30:00Z")
    ]
    var fold_days: List<ClassTime> = next_classes(
        "DTSTART;TZID=America/New_York:20261101T013000\nRRULE:FREQ=DAILY",
        "2026-11-01T00:00:00Z",
        2
    )
    assert list.map(fold_days, at -> temporal.instant(at)) == [
        Instant("2026-11-01T05:30:00Z"),
        Instant("2026-11-02T06:30:00Z")
    ]
}

test "a night past midnight is open by the clock on the wall" {
    var pub_hours: BarHours = "Mo-Th 17:00-23:00; Fr,Sa 17:00-02:00; 2026 Dec 25 off [Europe/London]"
    assert is_open(pub_hours, "2026-10-25T00:30:00Z")
    assert is_open(pub_hours, "2026-10-25T01:30:00Z")
    assert not is_open(pub_hours, "2026-10-25T02:00:00Z")
    assert is_open(pub_hours, "2026-03-29T00:59:00Z")
    assert not is_open(pub_hours, "2026-03-29T01:00:00Z")
    assert not is_open(pub_hours, "2026-12-25T18:00:00Z")
    var club_hours: BarHours = "Mo-Th 17:00-23:00; Fr,Sa 17:00-02:00 [America/New_York]"
    assert is_open(club_hours, "2026-03-08T06:30:00Z")
    assert not is_open(club_hours, "2026-03-08T07:00:00Z")
    assert is_open(club_hours, "2026-11-01T06:30:00Z")
    assert not is_open(club_hours, "2026-11-01T07:00:00Z")
}
```

You can build your own type on either. The text is checked when you construct
one, or while compiling when you write it out, and text that isn't valid breaks
`format`. In JSON it is a string, and in the database one `text` column.

You can't read a rule's parts in code. `==` compares the text, so two rules
written differently are different even when they give the same times. Neither
type has an order, and `text.format` shows each as written.

### A recurrence's text

A recurrence is two lines joined by a line feed, the form `rrule.js` and
`python-dateutil` write:

| Line | What it holds |
|---|---|
| The start | `DTSTART;TZID=`, a zone, `:` and the first local date and time: `DTSTART;TZID=Europe/London:20261026T093000`. For a rule on whole days, `DTSTART;VALUE=DATE:` and a date |
| The rule | `RRULE:` and the rule as RFC 5545 writes it, its parts in any order, each once: `RRULE:FREQ=WEEKLY;BYDAY=MO` |

These aren't read: a start in UTC or with no zone (floating), a carriage
return, a folded line, `RDATE` and `EXDATE`. The rule itself has these
limits:

- `FREQ` is daily, weekly, monthly or yearly. `SECONDLY`, `MINUTELY` and
  `HOURLY` are refused.
- `UNTIL` is included. It is a UTC time with a zoned start, and a date
  with a date start, as RFC 5545 requires; the other kind is refused.
- `COUNT` and `UNTIL` aren't both given.
- A part RFC 5545's table rules out for the frequency is refused:
  `BYMONTHDAY` on a weekly rule, `BYWEEKNO` on any but a yearly one, and
  an ordinal on `BYDAY` on any but a monthly or yearly one.
- `BYSETPOS` with no other `BY` part is refused.
- `BYHOUR`, `BYMINUTE` and `BYSECOND` with a date start are refused, as
  RFC 5545 forbids them.
- **The start must be the rule's first occurrence.** Calendars disagree
  about any other start.

### How a rule expands

A rule is worked out in local time, as `python-dateutil` does. What the rule
leaves out comes from the start: a yearly rule takes the start's month and day,
a monthly one its day, a weekly one its weekday, and every rule its clock time.
The `BY` parts pick days within each year, month, week (from `WKST`) or day.

An ordinal on `BYDAY` counts within the month for a monthly rule or one
with `BYMONTH`, and within the year otherwise. `BYSETPOS` picks from the
period's set.

A day a month doesn't have, such as the 31st of June or 29 February, is skipped
and not counted. A yearly rule from 29 February 2024 gives 2028, 2032 and so
on.

### Recurrences and daylight saving

Each occurrence is at its local time in the rule's zone, as RFC 5545 says.

- A time the clocks skip is left out and not counted. The one exception is the
  start: it takes place an hour on (`Dst.compatible`), and is still the first
  occurrence.
- A time the clocks show twice is the first of the two.
- A rule on dates has no zone. Its occurrences are days.

### `temporal.occurrences`

`temporal.occurrences(rule, from:, count:)` gives the next `count`
occurrences at or after `from:`, or fewer when the rule ends first.
`COUNT` counts from the rule's start, not from `from:`.

What you get depends on what you pass as `from:`:

- An `Instant` gives `List<ZonedTime>`, in the rule's zone.
- A `CalendarDate` gives `List<CalendarDate>`, the days of the next
  `count` occurrences on or after it. A rule on dates gives its own
  days. A timed rule gives the local date of each occurrence in its
  zone, one for each, from the first instant of `from` there.

A rule on dates has no zone, so asking it for instants is a defect. If your
code may hold either kind of rule, ask for days. Text written out for `from:`
is an `Instant` or a date by how it is written.

`count` must be from 1 to 1000, which the compiler checks from the literal or
from the type's `min` and `max`. Anything else is `type.mismatch`.

### Opening hours' text

Opening hours are written in the part of OpenStreetMap's
`opening_hours` syntax that every reader agrees on, then a space and the
zone in brackets, as RFC 9557 writes one:
`Mo-Fr 09:00-17:30; Sa 10:00-16:00 [Europe/London]`.

- Rules are joined by `; `. Each is weekdays (`Mo-Fr`, `Sa,Su`, or
  `Fr-Mo` across the week's end) or one date (`2026 Dec 25`), a space,
  and `HH:MM-HH:MM` spans joined by commas, or `off`.
- An end is up to `24:00`. An end at or before its start runs past
  midnight.
- A later rule replaces an earlier one on the days both select.
- A night past midnight belongs to the day it opens, so a day marked
  `off` doesn't cut short the night before.
- A day no rule selects is closed.

These aren't read: `closed`, `24/7`, public holidays (`PH`), months,
weeks, ranges of dates, sunrise and sunset, comments, and hours past
`24:00`.

### `temporal.open_at`

`temporal.open_at(hours, at)` reads the clock on the wall in the hours'
zone. A span holds the minute it opens, not the minute it closes. On
the night the clocks go back, a bar open to 02:00 is open both times
01:30 comes round, and on the night they go forward the skipped hour
never comes.

## Calendar events
<!-- topic: calendar-events -->

A `CalendarEvent` is an entry in a calendar: a holiday, a booking, a shift.
There are two kinds:

- **An all-day event** has a first and a last day, both included, and no zone.
  A holiday on 25 December is on 25 December wherever it is read.
- **A timed event** has a local start and end, and the zone they are in. A
  shift that starts at 22:00 keeps starting at 22:00 when the clocks change.

Either can repeat, with a [recurrence](#recurrences-and-opening-hours) as one
of its parts.

### Reading and placing an event

Here a diary reads events from text and JSON, and works out when each happens:

```jadpo check project=calendar-events
type DiaryText = Text {}

type DiaryJson = Text {}

type DiaryUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type ReaderDay = CalendarDate {}

type SeenAt = Instant {}

type CoversReaderDay = Bool {}

type SearchFrom = Instant {}

type ShiftCount = Int {
    min: 1
    max: 10
}

/// An event read back from the text calendars exchange.
function diary_entry_from_text(calendar_text: DiaryText) fails DiaryUnreadable -> CalendarEvent {
    return attempt text.parse(calendar_text, as: CalendarEvent) {
        malformed: DiaryUnreadable
        invalid: DiaryUnreadable
    }
}

/// An event read back from its JSON.
function diary_entry_from_json(sent: DiaryJson) fails DiaryUnreadable -> CalendarEvent {
    return attempt json.read(sent, as: CalendarEvent) {
        malformed: DiaryUnreadable
        mismatch: DiaryUnreadable
    }
}

/// Whether an all-day event covers the day it is for someone in `zone` at
/// `at`: its own days, whichever zone they are read in. A timed event has
/// no days of its own.
function covers_reader_day(event: CalendarEvent, at: SeenAt, zone: Zone) -> CoversReaderDay {
    var reader_local_day: ReaderDay = ReaderDay(temporal.date(temporal.in_zone(at, zone)))
    return match event.first_day {
        some(first) -> match event.last_day {
            some(last) -> CoversReaderDay(
                ReaderDay(first) <= reader_local_day and reader_local_day <= ReaderDay(last)
            )
            none -> CoversReaderDay(false)
        }
        none -> CoversReaderDay(false)
    }
}

/// When a timed event starts: its local start in its zone, the earlier of
/// the two on the night the clocks go back and an hour on in the hour they
/// skip; none for an all-day event.
function event_start(event: CalendarEvent) -> SeenAt? {
    return match event.start {
        some(start) -> match event.zone {
            some(zone) -> SeenAt(
                temporal.instant(temporal.resolve(start, zone: zone, dst: Dst.compatible))
            )
            none -> none
        }
        none -> none
    }
}

type StartUnclear = Failure {
    kind: FailureKind.invalid_value
}

/// Where a local time lands in `zone` under each `dst:` choice: the earlier
/// instant, the later, and the compatible one, earlier of two and later in
/// a gap.
function landings(at: LocalDateTime, zone: Zone) -> List<SeenAt> {
    return [
        SeenAt(temporal.instant(temporal.resolve(at, zone: zone, dst: Dst.earlier))),
        SeenAt(temporal.instant(temporal.resolve(at, zone: zone, dst: Dst.later))),
        SeenAt(temporal.instant(temporal.resolve(at, zone: zone, dst: Dst.compatible)))
    ]
}

/// Where a local time lands in `zone` when it must be clear: one the
/// clocks skip or show twice fails.
function clear_landing(at: LocalDateTime, zone: Zone) fails StartUnclear -> SeenAt {
    var landed: ZonedTime = attempt temporal.resolve(at, zone: zone) {
        dst: StartUnclear
    }
    return SeenAt(temporal.instant(landed))
}

/// The days the next `count` of a repeating event fall on, from `from`; an
/// all-day event's are its own days, whichever zone they are read in.
function next_days(event: CalendarEvent, from: ReaderDay, count: ShiftCount) -> List<ReaderDay> {
    return match event.recurrence {
        some(rule) -> list.map(
            temporal.occurrences(rule, from: from, count: count),
            day -> ReaderDay(day)
        )
        none -> []
    }
}

/// When the next `count` of a repeating event start, at its local time in
/// its zone; none for one that doesn't repeat.
function next_shift_starts(
    event: CalendarEvent,
    from: SearchFrom,
    count: ShiftCount
) -> List<SeenAt> {
    return match event.recurrence {
        some(rule) -> list.map(
            temporal.occurrences(rule, from: from, count: count),
            at -> SeenAt(temporal.instant(at))
        )
        none -> []
    }
}
```

| Line | What it does |
|---|---|
| `return attempt text.parse(calendar_text, as: CalendarEvent) {` | Reads the text calendars exchange |
| `return attempt json.read(sent, as: CalendarEvent) {` | Reads the same event from JSON |
| `var reader_local_day: ReaderDay = ReaderDay(temporal.date(temporal.in_zone(at, zone)))` | Finds which day it is for the reader |
| `return match event.first_day {` | An all-day event has days, and a timed one has `none` here |
| `temporal.instant(temporal.resolve(start, zone: zone, dst: Dst.compatible))` | Turns a local start into an instant. `dst:` says what to do on the nights the clocks change |
| `var landed: ZonedTime = attempt temporal.resolve(at, zone: zone) {` | Without `dst:`, a time the clocks skip or show twice is a failure |
| `temporal.occurrences(rule, from: from, count: count),` | Lists the next times, or days, a repeating event happens |

The tests build each kind of event and check them across the clock changes in
London and New York:

```jadpo check project=calendar-events file=main.test.jadpo
test "an all-day event keeps its days, wherever and whenever it is read" {
    var half_term: CalendarEvent = CalendarEvent {
        summary: "Half-term walk"
        first_day: "2026-10-24"
        last_day: "2026-10-26"
        start: none
        end: none
        zone: none
        location: "Keswick, Cumbria"
        description: none
        recurrence: none
    }
    var half_term_vevent: DiaryText = DiaryText(text.from(half_term))
    assert half_term_vevent == "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261024\nDTEND;VALUE=DATE:20261027\nSUMMARY:Half-term walk\nLOCATION:Keswick\\, Cumbria\nEND:VEVENT"
    var half_term_from_text: CalendarEvent = attempt diary_entry_from_text(half_term_vevent)
    assert half_term_from_text == half_term
    var half_term_json: DiaryJson = DiaryJson(json.write(half_term))
    assert half_term_json == "{\"summary\":\"Half-term walk\",\"first_day\":\"2026-10-24\",\"last_day\":\"2026-10-26\",\"start\":null,\"end\":null,\"zone\":null,\"location\":\"Keswick, Cumbria\",\"description\":null,\"recurrence\":null}"
    var half_term_from_json: CalendarEvent = attempt diary_entry_from_json(half_term_json)
    assert half_term_from_json == half_term
    assert covers_reader_day(half_term, "2026-10-26T10:30:00Z", Zone.pacific_pago_pago)
    assert not covers_reader_day(half_term, "2026-10-26T10:30:00Z", Zone.pacific_kiritimati)
    assert covers_reader_day(half_term, "2026-10-23T10:30:00Z", Zone.pacific_kiritimati)
    assert not covers_reader_day(half_term, "2026-10-23T10:30:00Z", Zone.pacific_pago_pago)
    assert covers_reader_day(half_term, "2026-10-25T01:30:00Z", Zone.europe_london)
}

test "a timed event runs past midnight and repeats at its local time" {
    var night_shift: CalendarEvent = CalendarEvent {
        summary: "Night shift"
        first_day: none
        last_day: none
        start: LocalDateTime {
            date: "2026-10-24"
            time: LocalTime {
                hour: 22
                minute: 0
                second: 0
            }
        }
        end: LocalDateTime {
            date: "2026-10-25"
            time: LocalTime {
                hour: 2
                minute: 0
                second: 0
            }
        }
        zone: Zone.europe_london
        location: none
        description: "Keys at the front desk; sign in, then out"
        recurrence: "DTSTART;TZID=Europe/London:20261024T220000\nRRULE:FREQ=WEEKLY;COUNT=4"
    }
    var shift_vevent: DiaryText = DiaryText(text.from(night_shift))
    assert shift_vevent == "BEGIN:VEVENT\nDTSTART;TZID=Europe/London:20261024T220000\nDTEND;TZID=Europe/London:20261025T020000\nSUMMARY:Night shift\nDESCRIPTION:Keys at the front desk\\; sign in\\, then out\nRRULE:FREQ=WEEKLY;COUNT=4\nEND:VEVENT"
    var shift_from_text: CalendarEvent = attempt diary_entry_from_text(shift_vevent)
    assert shift_from_text == night_shift
    var shift_from_json: CalendarEvent = attempt diary_entry_from_json(
        DiaryJson(json.write(night_shift))
    )
    assert shift_from_json == night_shift
    assert next_shift_starts(night_shift, "2026-10-01T00:00:00Z", 3) == [
        SeenAt("2026-10-24T21:00:00Z"),
        SeenAt("2026-10-31T22:00:00Z"),
        SeenAt("2026-11-07T22:00:00Z")
    ]
    assert diary_entry_from_text(
        "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261024\nDTEND;VALUE=DATE:20261024\nSUMMARY:Half-term walk\nEND:VEVENT"
    ) fails DiaryUnreadable
    assert diary_entry_from_json(
        "{\"summary\":\"Night shift\",\"first_day\":\"2026-10-24\",\"last_day\":\"2026-10-26\",\"start\":null,\"end\":null,\"zone\":\"Europe/London\",\"location\":null,\"description\":null,\"recurrence\":null}"
    ) fails DiaryUnreadable
    assert event_start(night_shift) == SeenAt("2026-10-24T21:00:00Z")
}

test "a start resolves across both clock changes as `dst:` chooses" {
    // London's clocks go forward at 01:00 on 29 March 2026, so 01:30 never
    // comes, and back at 02:00 on 25 October, so it comes twice.
    var london_gap: LocalDateTime = LocalDateTime {
        date: "2026-03-29"
        time: LocalTime {
            hour: 1
            minute: 30
            second: 0
        }
    }
    var london_overlap: LocalDateTime = LocalDateTime {
        date: "2026-10-25"
        time: LocalTime {
            hour: 1
            minute: 30
            second: 0
        }
    }
    assert landings(london_gap, Zone.europe_london) == [
        SeenAt("2026-03-29T00:30:00Z"),
        SeenAt("2026-03-29T01:30:00Z"),
        SeenAt("2026-03-29T01:30:00Z")
    ]
    assert landings(london_overlap, Zone.europe_london) == [
        SeenAt("2026-10-25T00:30:00Z"),
        SeenAt("2026-10-25T01:30:00Z"),
        SeenAt("2026-10-25T00:30:00Z")
    ]
    assert clear_landing(london_gap, Zone.europe_london) fails StartUnclear
    assert clear_landing(london_overlap, Zone.europe_london) fails StartUnclear
    // New York's go forward at 02:00 on 8 March and back at 02:00 on 1
    // November.
    var new_york_gap: LocalDateTime = LocalDateTime {
        date: "2026-03-08"
        time: LocalTime {
            hour: 2
            minute: 30
            second: 0
        }
    }
    var new_york_overlap: LocalDateTime = LocalDateTime {
        date: "2026-11-01"
        time: LocalTime {
            hour: 1
            minute: 30
            second: 0
        }
    }
    assert landings(new_york_gap, Zone.america_new_york) == [
        SeenAt("2026-03-08T06:30:00Z"),
        SeenAt("2026-03-08T07:30:00Z"),
        SeenAt("2026-03-08T07:30:00Z")
    ]
    assert landings(new_york_overlap, Zone.america_new_york) == [
        SeenAt("2026-11-01T05:30:00Z"),
        SeenAt("2026-11-01T06:30:00Z"),
        SeenAt("2026-11-01T05:30:00Z")
    ]
    assert clear_landing(new_york_gap, Zone.america_new_york) fails StartUnclear
    assert clear_landing(new_york_overlap, Zone.america_new_york) fails StartUnclear
    var shift_start: LocalDateTime = LocalDateTime {
        date: "2026-10-24"
        time: LocalTime {
            hour: 22
            minute: 0
            second: 0
        }
    }
    var shift_landed: SeenAt = attempt clear_landing(shift_start, Zone.europe_london)
    assert shift_landed == SeenAt("2026-10-24T21:00:00Z")
}

test "a birthday on 29 February comes round in leap years" {
    var birthday: CalendarEvent = CalendarEvent {
        summary: "Sam's birthday"
        first_day: "2024-02-29"
        last_day: "2024-02-29"
        start: none
        end: none
        zone: none
        location: none
        description: none
        recurrence: "DTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY"
    }
    assert next_days(birthday, "2024-03-01", 2) == [
        ReaderDay("2028-02-29"),
        ReaderDay("2032-02-29")
    ]
    assert event_start(birthday) == none
    var birthday_vevent: DiaryText = DiaryText(text.from(birthday))
    assert birthday_vevent == "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20240229\nDTEND;VALUE=DATE:20240301\nSUMMARY:Sam's birthday\nRRULE:FREQ=YEARLY\nEND:VEVENT"
    var birthday_from_text: CalendarEvent = attempt diary_entry_from_text(birthday_vevent)
    assert birthday_from_text == birthday
    var birthday_from_json: CalendarEvent = attempt diary_entry_from_json(
        DiaryJson(json.write(birthday))
    )
    assert birthday_from_json == birthday
}
```

### An event's parts

A `CalendarEvent` has these parts, in order:

- `summary`, one line of text.
- For an all-day event, `first_day` and `last_day`, each a
  `CalendarDate`. The last day is included, as a `DateRange`'s end is.
- For a timed event, `start` and `end`, each a `LocalDateTime`, and its
  `zone`.
- `location`, one line of text.
- `description`, text over several lines. It holds no control character
  but a tab or a line feed, because RFC 5545 text can't hold one.
- `recurrence`, a `RecurrenceRule`.

Every part but `summary` may be `none`. Its rules across parts say which
go together:

- `days_or_times`: an all-day event has both days and none of `start`,
  `end` and `zone`; a timed one has all three and neither day. A timed
  event's start and end are in its one zone: a flight between zones is
  two local times in one of them. A floating time (no zone) and a time
  in UTC aren't read.
- `last_day_not_before_first`: an all-day event's last day is on or
  after its first.
- `end_after_start`: a timed event's end is later than its start, as RFC
  5545 requires.
- `recurrence_from_start`: an all-day event's recurrence is a rule on
  dates whose start is its `first_day`, and a timed event's is a zoned
  rule from its `start` in its `zone`, because a `VEVENT` writes one
  `DTSTART` for both.

A literal that breaks one of these rules is `type.invalid_literal`. In a
literal, a part written `none` is known to be absent, and one written
out (text, a variant, an object) is known to be given. A part built from
a value is proved or attempted by the rule, and text or JSON that breaks
a rule breaks it by name.

### No `UID` or `DTSTAMP`

A calendar file gives each event a `UID`, its identity, and a `DTSTAMP`, when
it last changed. A `CalendarEvent` holds neither, and text with either is
`malformed`. Your app keeps its own identity and times, such as an entity's
`id`, and `icalendar.write` writes them from those ([A calendar
file](#calendar-files)).

### An event as text

An event's text is the `VEVENT`'s lines joined by line feeds, as a
`RecurrenceRule`'s are, in one order: `BEGIN:VEVENT`, `DTSTART`,
`DTEND`, `SUMMARY`, then `LOCATION`, `DESCRIPTION` and `RRULE` where it
has them, and `END:VEVENT`.

- An all-day event's start and end are dates, `DTSTART;VALUE=DATE:`, and
  its `DTEND` is the day after its last, as RFC 5545 writes it.
- A timed event's are local times with the zone,
  `DTSTART;TZID=Europe/London:`, as a recurrence's start is.
- Its `RRULE` is the recurrence's rule line. It is read with the event's
  `DTSTART` line as the rule's start, and written back the same way.
- Text values escape `\`, `;`, `,` and a line feed as RFC 5545 3.3.11
  does (`\n`, never `\N`).

Only that form is read: no carriage return, folded line, other property
or parameter, or `DURATION` for an end. RFC 5545 asks a calendar file
for carriage returns and folded lines, which `icalendar.write` adds
([A calendar file](#calendar-files)). An event whose last day is 31
December 9999 has no day after it to write, so it is the fault
`time_out_of_range`.

### An event in JSON

An event's JSON is its parts, each in its own canonical text and `null`
where it is `none`: `{"summary": "Half-term walk", "first_day":
"2026-10-24", "last_day": "2026-10-26", "start": null, ...}`. A local
time is `"2026-10-24T22:00:00"`, the zone `"Europe/London"`, and the
recurrence its two lines.

`text.format` shows an event as its text, so in your app show the parts you
want, each with its own format, such as `event.first_day` with a date format.

Events have no order, and `==` compares them part by part. An event type of
your own isn't reported as `type.standard_exists`. An event isn't personal data
of itself.

### Local times and `temporal.resolve`

`temporal.resolve` places a local date and time in a zone. Its first argument
is a `LocalDateTime`, or a date with its clock time given as `at:`. `at:` is a
clock time written out, or a `LocalTime`.

`dst:` says what to do on the nights the clocks change ([Zones and local
times](10-configuration-and-time.md#zones-and-local-times)):

- In a gap, `Dst.earlier` moves it back by the gap, and `Dst.later` and
  `Dst.compatible` move it forward.
- In an overlap, `Dst.earlier` and `Dst.compatible` take the first
  instant, and `Dst.later` the second.
- Left out, or `Dst.reject`, the call fails and its `attempt` maps
  `dst:`.

A date with no `at:` is `type.argument_count`, and `at:` beside a
`LocalDateTime` is `type.temporal_option_unused`. A value that is
neither a `LocalTime` nor a clock time written out is
`type.temporal_clock_invalid`.

### Storing an event

An event takes a column for each part, `NULL` where the part is `none`. Its
days are in `date` columns, a local time in a `timestamp` without a zone, the
zone as its IANA name and the recurrence as its text:

```jadpo check project=diary-bookings file=app.jadpo hidden
application {}
```

```jadpo check project=diary-bookings file=domains/diary/entities/booking.jadpo migrate=initial
/// A slot in someone's diary: a day off or a shift.
entity Booking {
    id: Uuid
    slot: CalendarEvent  // a column per part, its days `date`s
}
```

```jadpo check project=diary-bookings file=domains/diary/actions/book.jadpo hidden
use diary/entities { Booking }

/// Books a slot in the diary.
action book(slot: CalendarEvent) -> Booking {
    return Booking.create {
        set: {
            slot: slot
        }
    }
}
```

```jadpo check project=diary-bookings file=domains/diary/actions/book.test.jadpo
use diary/entities { Booking }

test "an event is kept part by part" {
    var half_term: CalendarEvent = CalendarEvent {
        summary: "Half-term walk"
        first_day: "2026-10-24"
        last_day: "2026-10-26"
        start: none
        end: none
        zone: none
        location: "Keswick, Cumbria"
        description: none
        recurrence: none
    }
    var half_term_booked: Booking = book(half_term)
    var half_term_kept: Booking = attempt Booking.get(half_term_booked.id)
    assert half_term_kept.slot == half_term
    assert text.from(half_term_kept.slot) == text.from(half_term)
    var night_shift: CalendarEvent = CalendarEvent {
        summary: "Night shift"
        first_day: none
        last_day: none
        start: LocalDateTime {
            date: "2026-10-24"
            time: LocalTime {
                hour: 22
                minute: 0
                second: 0
            }
        }
        end: LocalDateTime {
            date: "2026-10-25"
            time: LocalTime {
                hour: 2
                minute: 0
                second: 0
            }
        }
        zone: Zone.europe_london
        location: none
        description: "Keys at the front desk"
        recurrence: "DTSTART;TZID=Europe/London:20261024T220000\nRRULE:FREQ=WEEKLY;COUNT=4"
    }
    var shift_booked: Booking = book(night_shift)
    var shift_kept: Booking = attempt Booking.get(shift_booked.id)
    assert shift_kept.slot == night_shift
}
```

## Calendar files
<!-- topic: calendar-files -->

`icalendar.write(events, stamp:)` writes a calendar file that people can open
in their own calendar. It gives `Bytes`, which a route sends as `text/calendar`
([Sending raw bytes](07-http.md#sending-raw-bytes)), or a store keeps for an
email to attach.

- **`events`** is a map of `CalendarEvent`s, each under the `Uuid` your app
  knows it by, such as a booking's `id`. The file writes that as the event's
  `UID`, so a calendar that reads the file again changes the event it has and
  doesn't add it twice.
- **`stamp:`** is when the events last changed: the latest `updated_at` of
  their records, or `clock.now`. The file writes it as each event's `DTSTAMP`.

The same events and stamp always give the same bytes.

### A diary's file

Here a diary writes its slots, each under its booking:

```jadpo check project=calendar-file
type BookingId = Uuid {}

type DiaryFile = Bytes {}

type DiaryChanged = Instant {}

/// A diary's calendar file: each slot under the booking it is, stamped
/// when the diary last changed.
function diary_file(
    diary_slots: Map<BookingId, CalendarEvent>,
    changed: DiaryChanged
) -> DiaryFile {
    return DiaryFile(icalendar.write(diary_slots, stamp: changed))
}
```

The first test writes a half-term walk and a weekly night shift. The shift is
in London, so the file includes how London's clocks change:

```jadpo check project=calendar-file file=main.test.jadpo
test "a calendar file has each event once, its zone's clocks and its stamp" {
    var half_term: CalendarEvent = CalendarEvent {
        summary: "Half-term walk"
        first_day: "2026-10-24"
        last_day: "2026-10-26"
        start: none
        end: none
        zone: none
        location: "Keswick, Cumbria"
        description: none
        recurrence: none
    }
    var night_shift: CalendarEvent = CalendarEvent {
        summary: "Night shift"
        first_day: none
        last_day: none
        start: LocalDateTime {
            date: "2026-10-24"
            time: LocalTime {
                hour: 22
                minute: 0
                second: 0
            }
        }
        end: LocalDateTime {
            date: "2026-10-25"
            time: LocalTime {
                hour: 2
                minute: 0
                second: 0
            }
        }
        zone: Zone.europe_london
        location: none
        description: "Keys at the front desk; sign in, then out"
        recurrence: "DTSTART;TZID=Europe/London:20261024T220000\nRRULE:FREQ=WEEKLY;COUNT=4"
    }
    var diary: DiaryFile = diary_file(
        [
            "6f2d9c84-1e3b-4a7d-8c55-9b0e7a2f3d18": night_shift,
            "0b7c6f1e-5d0a-4c39-9a52-3f1d2e8a4b61": half_term
        ],
        "2026-10-20T18:00:00.750Z"
    )
    assert diary == encoding.to_utf8(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Jadpo//Jadpo//EN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/London\r\nBEGIN:DAYLIGHT\r\nDTSTART:20260329T010000\r\nTZOFFSETFROM:+0000\r\nTZOFFSETTO:+0100\r\nTZNAME:BST\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nDTSTART:20261025T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0000\r\nTZNAME:GMT\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:0b7c6f1e-5d0a-4c39-9a52-3f1d2e8a4b61\r\nDTSTAMP:20261020T180000Z\r\nDTSTART;VALUE=DATE:20261024\r\nDTEND;VALUE=DATE:20261027\r\nSUMMARY:Half-term walk\r\nLOCATION:Keswick\\, Cumbria\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:6f2d9c84-1e3b-4a7d-8c55-9b0e7a2f3d18\r\nDTSTAMP:20261020T180000Z\r\nDTSTART;TZID=Europe/London:20261024T220000\r\nDTEND;TZID=Europe/London:20261025T020000\r\nSUMMARY:Night shift\r\nDESCRIPTION:Keys at the front desk\\; sign in\\, then out\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

test "a long line is folded between characters, never inside one" {
    var lakeside_tea: CalendarEvent = CalendarEvent {
        summary: "Lakeside tea"
        first_day: "2026-08-01"
        last_day: "2026-08-01"
        start: none
        end: none
        zone: none
        location: none
        description: "Tea on the terrace, then round the lake to the little old café for crème brûlée and a long sit in the sun by the water"
        recurrence: none
    }
    var diary: DiaryFile = diary_file(
        ["9c1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6": lakeside_tea],
        "2026-07-20T09:00:00Z"
    )
    // `é` is two octets, the 75th and 76th, so its line breaks before it.
    assert diary == encoding.to_utf8(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Jadpo//Jadpo//EN\r\nBEGIN:VEVENT\r\nUID:9c1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6\r\nDTSTAMP:20260720T090000Z\r\nDTSTART;VALUE=DATE:20260801\r\nDTEND;VALUE=DATE:20260802\r\nSUMMARY:Lakeside tea\r\nDESCRIPTION:Tea on the terrace\\, then round the lake to the little old caf\r\n é for crème brûlée and a long sit in the sun by the water\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

test "a diary with nothing in it is a calendar with no events" {
    assert diary_file([], "2026-10-20T18:00:00Z") == encoding.to_utf8(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Jadpo//Jadpo//EN\r\nEND:VCALENDAR\r\n"
    )
}
```

An invite is a file with one event. This one goes under the booking's `id`, and
is stamped with the time the action runs:

```jadpo check project=diary-bookings file=domains/diary/types/invite_file.jadpo
/// A booking's invite, as a calendar file.
type InviteFile = Output {
    ics: Bytes
}
```

```jadpo check project=diary-bookings file=domains/diary/actions/invite.jadpo
use diary/entities { Booking, BookingNotFound }
use diary/types { InviteFile }

/// A booking's invite: its slot under the booking's `id`, stamped now.
action invite(booking_id: Booking.id) fails BookingNotFound -> InviteFile {
    var booking: Booking = attempt Booking.get(booking_id)
    var no_slots: Map<Uuid, CalendarEvent> = []
    return InviteFile {
        ics: icalendar.write(map.with(no_slots, booking.id, booking.slot), stamp: clock.now)
    }
}
```

`map.with` makes a map holding just this booking's slot. `clock.now` is the
action's clock, which the test fixes with `clock:`.

```jadpo check project=diary-bookings file=domains/diary/actions/invite.test.jadpo
use diary/entities { Booking }
use diary/types { InviteFile }
use diary/actions { book }

test "an invite is stamped by the test's clock" {
    clock: "2026-10-20T18:00:00Z"

    var half_term: CalendarEvent = CalendarEvent {
        summary: "Half-term walk"
        first_day: "2026-10-24"
        last_day: "2026-10-26"
        start: none
        end: none
        zone: none
        location: "Keswick, Cumbria"
        description: none
        recurrence: none
    }
    var booked: Booking = book(half_term)
    var sent: InviteFile = attempt invite(booked.id)
    var before_uid: Text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Jadpo//Jadpo//EN\r\nBEGIN:VEVENT\r\nUID:"
    var after_uid: Text = "\r\nDTSTAMP:20261020T180000Z\r\nDTSTART;VALUE=DATE:20261024\r\nDTEND;VALUE=DATE:20261027\r\nSUMMARY:Half-term walk\r\nLOCATION:Keswick\\, Cumbria\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    assert sent.ics == encoding.to_utf8(before_uid + text.from(booked.id) + after_uid)
}
```

### What the file holds

- **Its parts** are `BEGIN:VCALENDAR`, `VERSION:2.0` and
  `PRODID:-//Jadpo//Jadpo//EN`; a `VTIMEZONE` for each zone a timed
  event is in, by its IANA name; each event's text, in the map's order,
  with its `UID` and `DTSTAMP` after `BEGIN:VEVENT`; and
  `END:VCALENDAR`. An empty map is a calendar with no events, which a
  feed with nothing in it serves.
- **Every line ends with a carriage return and a line feed,** and a line
  longer than 75 octets is folded, as RFC 5545 3.1 asks: broken before
  its 76th octet, or before the character that octet is part of, so a
  character's UTF-8 is never split, and carried on after one space on
  the next line.
- **A zone's `VTIMEZONE`** comes from the time zone database Jadpo
  bundles: the offset in effect when its first event starts, and each
  change of its clocks until its last event ends. For a recurrence that
  is its last occurrence's end, or, for one that never ends, the end of
  2037. Calendars that know a zone by its IANA name, as the common ones
  do, use their own rules for it; RFC 5545 asks for the `VTIMEZONE` for
  those that don't.

An event whose last day is 31 December 9999 has no day after it to
write, so the file is the fault `time_out_of_range`, as the event's text
is. The call fails no other way.

## Text
<!-- topic: text -->

The `text` operations count, search, cut, pad and change the case of text, and
turn other values into text and back. You call each as `text.<name>`:
`text.trim(name)`.

Lengths and positions count Unicode code points, as `max_length` does
([Constraints](02-values-and-types.md#constraints)). Most letters are one code
point. Some things a person sees as one character are more: an emoji with a
skin tone is two.

These operations don't take a `PresentationText`, the text Jadpo formats for
people ([Showing dates and times to
people](10-configuration-and-time.md#showing-dates-and-times-to-people)).

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `length(value)` | `Int`, at least 0, in code points | | `char_length(x)::bigint` |
| `trim(value)` | `Text` without Unicode white space at either end; never longer | | `btrim(x, chars)`, `chars` the Unicode `White_Space` characters |
| `trim_start(value)`, `trim_end(value)` | `Text` without Unicode white space at that end; never longer | | `ltrim(x, chars)`; `rtrim(x, chars)` |
| `lower(value, locale:)`, `upper(value, locale:)` | `Text` in Unicode's default case mapping, or a locale's (`İ` in Turkish) with `locale:` | | none |
| `contains(value, part)` | `Bool` | | `strpos(x, a) > 0` |
| `contains_ignoring_case(value, part)` | `Bool`, whether `part` is in `value` when each code point of both is simply case-folded; a query searches a trigram index for it ([Searching inside text](06-reads-and-writes.md#searching-inside-text)) | | none |
| `equals_ignoring_case(value, other)` | `Bool`, whether the two are equal when each code point of both is simply case-folded | | none |
| `index_of(value, part)`, `last_index_of(value, part)` | `Int?`, the position in code points where `part` first or last starts, from 0, or `none` when it isn't there; `""` is at 0, and last at the length | | `NULLIF(strpos(x, a), 0) - 1`; `CASE` on `strpos(reverse(x), reverse(a))` |
| `starts_with(value, prefix)`, `ends_with(value, suffix)` | `Bool` | | `starts_with(x, a)`; `right(x, char_length(a)) = a COLLATE "C"` |
| `replace(value, find, with)` | `Text` with every `find` replaced, left to right; `find` never empty | | `replace(x, a, b)` |
| `split(value, separator)` | `List<Text>`, at least one item; `separator` never empty; `""` gives `[""]`, and separators side by side give `""` between them | | none |
| `join(items, separator)` | `Text`, the items with `separator` between them | | none |
| `slice(value, from, count)` | `Text`, up to `count` code points from position `from`, cut short at the end; both never negative; never longer | | `substr(x, a + 1, b)` |
| `keep_first(value, n)`, `keep_last(value, n)` | `Text`, at most `n` code points from that end; `n` never negative; never longer | | `left(x, n)`; `right(x, n)` |
| `drop_first(value, n)`, `drop_last(value, n)` | `Text` without `n` code points from that end; never longer | | `substr(x, n + 1)`; `CASE WHEN n = 0 THEN x ELSE left(x, -n) END` |
| `pad_start(value, length, fill:)` | `Text` of at least `length` code points, `fill` added at the start; never cut; `fill:` one code point written out | | `CASE` on `char_length(x)` with `lpad` |
| `pad_end(value, length, fill:)` | `Text` of at least `length` code points, `fill` added at the end; never cut; `fill:` one code point written out | | `CASE` on `char_length(x)` with `rpad` |
| `truncate(value, length)` | `Text` of at most `length` code points: `value` itself when it fits, else its first `length - 1` and `…`, or `""` for a `length` of 0; `length` never negative; never longer than `value` or than `length` | | `CASE` on `char_length(x)` with `left(x, n - 1) \|\| '…'` |
| `normalise(value, form:)` | `Text` in Unicode's normalisation form `NormalForm.nfc` or `NormalForm.nfkc` | | none |
| `from(value)` | `Text`, the value as JSON carries it: an `Int`'s digits, a `Decimal` with its scale's places, a `Uuid` in lowercase, `true` or `false`, a time in its wire form | | `x::text` for `Int`, `Decimal`, `Uuid` and `Bool`; times none |
| `parse(raw, as: T)` | `T`, any standard type or type built on a representation, from its canonical text ([the contract](#what-every-standard-type-can-do)) | `malformed`, or the rule it breaks | none |
| `format(value, locale:)` | `PresentationText` for people, any standard type, with the type's own options (`unit:`, `precision:`) ([the contract](#what-every-standard-type-can-do)) | | none |
| `pick(value, locale:)` | `Text` from a `LocalisedText`: the locale's entry, else its language's, else the default | | none |
| `slug(value)` | `Text` of lowercase ASCII letters, digits and single `-`: accents dropped, every other run of characters one `-`, none at either end; may be empty | | none |

### A bakery's product names

Here a bakery tidies, cuts and sorts its product names. It sorts in German and
Swedish, so it declares those locales:

```jadpo check project=text-operations
locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.de_de, Locale.sv_se]
}

type ProductName = Text {
    min_length: 1
    max_length: 60
}

type Caption = Text {
    max_length: 60
}

type TagName = Text {
    min_length: 1
    max_length: 20
}

type Divider = Text {
    min_length: 1
    max_length: 3
}

type ProductSlug = Text {}

type ShelfLabel = Text {}

type TagLine = Text {}

type OrderReference = Text {}

type OrderNumber = Int {
    min: 0
}

type PieceCount = Int {
    min: 0
}

type Product = Object {
    name: ProductName
    tags: List<TagName>
}

type NameBlank = Failure {
    kind: FailureKind.invalid_value
}

/// A product name as it was typed, without the spaces around it. Trimming
/// never lengthens text, so `max_length` can't break; it can leave
/// nothing, so `min_length` can.
function tidy(typed_name: ProductName) fails NameBlank -> ProductName {
    return attempt ProductName(text.trim(typed_name)) {
        min_length: NameBlank
    }
}

/// The first twelve code points of a name, for a narrow card: never
/// longer than the name, so building `Caption` needs no arm.
function caption(name: ProductName) -> Caption {
    return Caption(text.keep_first(name, 12))
}

/// The name in a web address: lowercase ASCII letters, digits and `-`.
function product_slug(name: ProductName) -> ProductSlug {
    return ProductSlug(text.slug(name))
}

/// The name for a shelf edge, in capitals by the shopper's own rules.
function shelf_label(name: ProductName, shopper: Locale) -> ShelfLabel {
    return ShelfLabel(text.upper(name, locale: shopper))
}

/// An order's number as six digits, `42` written `000042`.
function order_reference(number: OrderNumber) -> OrderReference {
    return OrderReference(text.pad_start(text.from(number), 6, fill: "0"))
}

/// A product's tags on one line.
function tag_line(product: Product) -> TagLine {
    return TagLine(text.join(product.tags, ", "))
}

/// How many pieces a line holds between separators. A separator is
/// never empty, which its type's `min_length` proves.
function count_pieces(line: ProductName, spacer: Divider) -> PieceCount {
    return PieceCount(list.count(text.split(line, spacer)))
}

/// The products in the order the shopper's alphabet puts their names.
function in_name_order(products: List<Product>, shopper: Locale) -> List<Product> {
    return list.sort_by(products, product -> product.name, locale: shopper)
}
```

| Line | What it does |
|---|---|
| `return attempt ProductName(text.trim(typed_name)) {` | Takes the spaces off both ends. Trimming could leave nothing, so the rule `min_length` can break |
| `return Caption(text.keep_first(name, 12))` | Keeps the first 12 code points. The result is never longer than the name, so it needs no `attempt` |
| `return ProductSlug(text.slug(name))` | Makes a name for a web address: lowercase letters, digits and `-` |
| `return ShelfLabel(text.upper(name, locale: shopper))` | Writes capitals by the rules of the shopper's language |
| `return OrderReference(text.pad_start(text.from(number), 6, fill: "0"))` | Turns the number into text, then adds zeros up to 6 digits |
| `return TagLine(text.join(product.tags, ", "))` | Joins a list with a separator between the items |
| `return PieceCount(list.count(text.split(line, spacer)))` | Cuts text at each separator and counts the pieces |
| `return list.sort_by(products, product -> product.name, locale: shopper)` | Sorts names by the shopper's alphabet |

The tests call every operation, and show how code points are counted:

```jadpo check project=text-operations file=main.test.jadpo
test "text operations give what the page says" {
    var tidied: ProductName = attempt tidy("  Rye loaf ")
    assert tidied == "Rye loaf"
    assert tidy("   ") fails NameBlank
    assert caption("Seeded sourdough boule") == "Seeded sourd"
    assert product_slug("Crème Brûlée & Co.") == "creme-brulee-co"
    assert order_reference(42) == "000042"
    assert order_reference(1234567) == "1234567"  // never cut
    assert text.length("Rye") == 3
    assert text.lower("RYE Loaf") == "rye loaf"
    assert text.contains("Rye loaf", "loaf")
    assert text.starts_with("Rye loaf", "Rye")
    assert text.ends_with("Rye loaf", "loaf")
    assert not text.ends_with("Rye loaf", "Rye")
    assert text.replace("salt & pepper & oil", " & ", ", ") == "salt, pepper, oil"
    assert text.split("flour,sugar,,eggs", ",") == ["flour", "sugar", "", "eggs"]
    assert text.split("", ",") == [""]
    assert text.join(["flour", "sugar"], " and ") == "flour and sugar"
    assert text.slice("sourdough", 4, 3) == "dou"
    assert text.slice("sourdough", 7, 10) == "gh"  // cut short at the end
    assert text.keep_last("sourdough", 5) == "dough"
    assert text.drop_first("sourdough", 4) == "dough"
    assert text.drop_last("sourdough", 5) == "sour"
    assert text.drop_last("rye", 9) == ""
}

test "text is counted and cut in code points" {
    assert text.length("café") == 4  // é as one code point
    assert text.length("café") == 5  // e and a combining acute: two
    assert text.drop_last("café", 1) == "cafe"  // the mark goes on its own
    assert text.length("面包") == 2
    assert text.keep_first("面包店", 2) == "面包"
    assert text.length("👍🏽") == 2  // a thumb and a skin tone
    assert text.keep_first("👍🏽", 1) == "👍"
    assert text.trim("\t rye\n") == "rye"
    assert text.upper("straße") == "STRASSE"  // longer than it was
    assert product_slug("面包 Bakery") == "bakery"
}

test "a locale's case and order" {
    assert text.upper("istanbul") == "ISTANBUL"
    assert text.upper("istanbul", locale: Locale.tr_tr) == "İSTANBUL"
    assert text.lower("DİYARBAKIR", locale: Locale.tr_tr) == "diyarbakır"
    assert shelf_label("içli köfte", Locale.tr_tr) == "İÇLİ KÖFTE"
    var oat: Product = Product {
        name: "Oat"
        tags: []
    }
    var zopf: Product = Product {
        name: "Zopf"
        tags: ["Swiss", "plaited"]
    }
    var oland: Product = Product {
        name: "Ölandsbröd"
        tags: []
    }
    assert list.sort_by([zopf, oland, oat], product -> product.name) == [oat, zopf, oland]  // by code point
    assert in_name_order([zopf, oland, oat], Locale.de_de) == [oat, oland, zopf]
    assert in_name_order([zopf, oland, oat], Locale.sv_se) == [oat, zopf, oland]
    assert tag_line(zopf) == "Swiss, plaited"
    assert count_pieces("Swiss,plaited", ",") == 2
}

test "finding, trimming one end, padding the other and cutting a preview" {
    assert text.contains_ignoring_case("Buy OAT milk", "oat Milk")
    assert text.contains_ignoring_case("ÉCLAIR", "éclair")
    assert not text.contains_ignoring_case("Straße", "STRASSE")  // ß folds to itself
    assert text.equals_ignoring_case("Rye Loaf", "rye loaf")
    assert text.index_of("rye and more rye", "rye") == 0
    assert text.last_index_of("rye and more rye", "rye") == 13
    assert text.index_of("面包店", "店") == 2  // in code points
    assert text.index_of("rye", "oat") == none
    assert text.trim_start("  rye  ") == "rye  "
    assert text.trim_end("  rye  ") == "  rye"
    assert text.pad_end("rye", 6, fill: ".") == "rye..."
    assert text.pad_end("sourdough", 3, fill: ".") == "sourdough"  // never cut
    assert text.truncate("Seeded sourdough boule", 10) == "Seeded so…"
    assert text.truncate("Rye", 10) == "Rye"
    assert text.length(text.truncate("Seeded sourdough boule", 10)) == 10
    assert text.normalise("café", form: NormalForm.nfc) == "café"
    assert text.normalise("ﬁne", form: NormalForm.nfkc) == "fine"
}
```

### Checking text against a pattern

To check whether text looks like a postcode, build a type whose `pattern` says
what a postcode is: `attempt Postcode(raw) { pattern: ... }` ([Creating
values](02-values-and-types.md#creating-values)). There is no `text.matches`,
and no replacing or capturing by regular expression.

### Joining text

To join two pieces of text, use `+` ([Expressions and
operators](03-logic.md#expressions-and-operators)). To join a list, use
`text.join`, which takes a list of any type built on `Text`, such as
`List<TagName>`.

### Cutting and padding

**Cutting never makes text longer.** The compiler knows this about `trim`,
`trim_start`, `trim_end`, `slice`, `truncate`, `keep_first`, `keep_last`,
`drop_first` and `drop_last`. So building a type from the result needs no
`attempt` for `max_length` when the text you started with already fits. It
doesn't use the count you write, as in `keep_first(name, 12)`. And it doesn't
use `split` giving at least one item to prove a `min_length`.

**Changing case can make text longer.** `ß` becomes `SS` with `upper`.
`normalise` can too: `ﬁ` becomes `fi` in NFKC. Those need the `attempt`.

**A cut can split one visible character.** `keep_first` and `truncate` may cut
an emoji from its skin tone. The result is still valid text.

**`truncate` makes a preview that fits.** Text that is short enough comes back
whole. Longer text keeps its first `length - 1` code points and ends in `…`.

**Padding never cuts.** Text already at least `length` long comes back as it
is. `fill:` is required, and is one code point written as a literal. Anything
else is `type.mismatch`.

**Positions work together.** `index_of` and `last_index_of` count as `slice`
does, so `text.slice(value, at, n)` cuts from the position one gives. They give
`none` when the text isn't there. A query's condition can't compare an
operation that may give `none` ([Operations in
conditions](06-reads-and-writes.md#operations-in-conditions)).

White space is Unicode's `White_Space` property. There is no way to go through
text one character at a time.

### Arguments checked while compiling

`replace`'s `find` and `split`'s `separator` can't be empty: a literal can't be
`""`, and a value's type needs a `min_length` of at least 1. Otherwise the call
is `type.argument_empty` ([Errors](#errors)). Counts and positions can't be
negative, as for lists.

### Text from outside is NFC

The same character can be written in two ways: `é` as one code point, or as `e`
followed by a combining accent. Jadpo turns all text in a request into the
first form, called NFC, before checking its rules. That covers the body, path,
query string and headers. So `café` typed either way is the same text, and
`max_length` counts it the same way
([Constraints](02-values-and-types.md#constraints), [Text is
normalised](07-http.md#text-is-normalised)).

Text written in code, or read back from the database, is kept as it is. For
text from elsewhere, such as a file's lines or a provider's answer, call
`text.normalise(value, form:)`:

- `NormalForm.nfc` does what a request does.
- `NormalForm.nfkc` also turns look-alike characters into their plain forms, so
  `ﬁ` becomes `fi` and a full-width `Ａ` becomes `A`. Use it before comparing
  text or keeping it as a key.

It has no SQL form, since PostgreSQL's `normalize` may use another version of
Unicode.

### Values as text: `from`, `parse` and `format`

**`text.from(value)`** gives a value as JSON carries it ([Built-in
types](02-values-and-types.md#built-in-types), [Time
types](10-configuration-and-time.md#time-types)). It takes any standard type
with a text form, `Int`, `Decimal`, `Bool`, and any type built on `Text`, whose
text it gives as it is. Anything else is `type.mismatch`. That includes your
own enums, which have no text for people
([Enums](02-values-and-types.md#enums)), so show one with a `match`. A secret
is `type.secret_exposed` ([What may read a secret](#what-may-read-a-secret)).

These are the forms it writes:

- A standard enum is its code: a `Country`'s `GB`, a `Zone`'s IANA name, a
  `Locale`'s BCP 47 tag, a `FileType`'s media type, and a `Weekday`'s own name
  (`monday`). `FileType`'s variants are `png`, `jpeg`, `webp`, `pdf`, `csv`,
  `tsv` and `json`.
- An `Instant` ends in `Z`.
- A `ZonedTime` is RFC 9557
  (`2026-10-25T09:30:00+00:00[Europe/London]`), and is read only with the
  offset its zone has then.
- An `InstantRange` is ISO 8601's interval, `<start>/<end>`, its start
  not after its end (`start_not_after_end`).
- A `Duration` is the ISO 8601 form JSON already carries, in hours
  (`PT26H`).

**`text.parse(raw, as: T)`** reads a value back from that text. `as:` is a
standard type, or a type built on one or on `Text`, `Int`, `Decimal` or `Bool`.
Your own enum or object is `type.mismatch`. Text that isn't the type at all is
`malformed`, including an `Email` that isn't an address. A rule of the type
breaks by its own name. Text read as text is never `malformed`.

**`text.format(value, locale:)`** gives text for people:

- `Email`, `Url`, `IpAddress`, `Uuid` and `FileType` as their canonical
  text.
- A `Weekday` by its name in the locale.
- A `Locale` by its name: "British English".
- A `Zone` as "UK Time".
- A `Duration` in words: "1 hour, 30 minutes".
- An `InstantRange` as its two ends, joined by ` – `.

`zone:` and `format:` are options of the time types only, as their
entries say. A missing `format:` is `type.temporal_format_invalid`, and
an option a type doesn't take is `type.temporal_option_unused`. How a
number is formatted is under [Numbers](#numbers).

### Slugs

`text.slug` drops accents, so `é` becomes `e`. Every other run of characters
that aren't ASCII letters or digits becomes one `-`, and that includes `ﬁ` and
a full-width `Ａ`.

### `text` is a reserved name

You can't name a variable, parameter or declaration `text`, so `text.` always
means the standard library. A field or a named argument can still be called
`text`:

```jadpo check project=e-text-reserved expect=semantic.standard_namespace_reserved
type Title = Text {
    min_length: 1
    max_length: 80
}

type PosterLine = Text {}

/// A recipe's title, kept for the poster.
function poster_line(title: Title) -> PosterLine {
    var text: PosterLine = PosterLine(title)
    return text
}
```

```text output
error: `text` is a standard-library namespace
 --> main.jadpo:10:9
   |
10 |     var text: PosterLine = PosterLine(title)
   |         ^^^^ reserved
  reason: Standard-library namespaces can't name a declaration, domain, library or variable, so `text.` always means the standard library.
  next: Choose another name than `text` (agent)
  rule: semantic.standard_namespace_reserved
  help: https://jadpo.dev/docs/errors/semantic.standard_namespace_reserved

check failed: 1 error, 1 file
```

## Case and sorting in a locale
<!-- topic: case-and-sorting-in-a-locale -->

Capitals and alphabetical order differ between languages. In Turkish, `i`
becomes `İ`. In Swedish, `Ö` comes after `Z`, and in German it sits beside `O`.
Pass `locale:` to follow a language's rules.

| Operation | Without `locale:` | With `locale:` |
|---|---|---|
| `text.upper`, `text.lower` | Unicode's default rules: `ß` becomes `SS`, and `İ` becomes `i` and a combining dot | That locale's rules. Any `Locale` works, declared or not |
| `list.sort_by` with a text key | By code point, as queries sort | By that locale's alphabet. Names that are equal by its rules keep their order |

### Ignoring case

`contains_ignoring_case` and `equals_ignoring_case` compare one code point with
another, the same in every locale. `É` matches `é`, `Σ`, `σ` and `ς` match each
other, and `K` (the Kelvin sign) matches `k`. Nothing that changes the length
matches, so `ß` doesn't match `ss`, and `İ` matches only itself. A query's
search follows the same rule ([Searching inside
text](06-reads-and-writes.md#searching-inside-text)).

### Which locales you can sort by

Sorting uses only the locales `locales { }` declares. Any other sorts as the
supported locale a header asking for it would get, or as `default:`, the same
way text for people is written
([Locales](10-configuration-and-time.md#locales)). A project that sorts by a
locale and declares none is `type.temporal_locales_required`. Files you pass to
the compiler on their own have no app to declare locales, so they sort by the
`Locale` they are given.

`locale:` on `list.sort_by` orders text keys only. With any other key it is
`type.temporal_option_unused`, and its edit removes it.

Here a shop supports British English and Swedish:

```jadpo check project=sorting-supported-locales file=app.jadpo
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.sv_se]
}
```

```jadpo check project=sorting-supported-locales file=domains/shop/types/product_name.jadpo
type ProductName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=sorting-supported-locales file=domains/shop/actions/in_name_order.jadpo
use shop/types { ProductName }

/// The loaves in the order the shopper's alphabet puts their names, of the
/// alphabets the shop supports.
action in_name_order(loaves: List<ProductName>, shopper: Locale) -> List<ProductName> {
    return list.sort_by(loaves, loaf -> loaf, locale: shopper)
}
```

A shopper writing Swedish in Finland gets Swedish order, since the shop
supports their language. One writing Finnish gets British English order, the
shop's default:

```jadpo check project=sorting-supported-locales file=domains/shop/actions/in_name_order.test.jadpo
use shop/types { ProductName }

test "a locale the shop doesn't support sorts in one it does" {
    var loaves: List<ProductName> = ["Zopf", "Ölandsbröd", "Oat"]
    assert in_name_order(loaves, Locale.sv_se) == ["Oat", "Zopf", "Ölandsbröd"]
    assert in_name_order(loaves, Locale.sv_fi) == ["Oat", "Zopf", "Ölandsbröd"]
    assert in_name_order(loaves, Locale.fi_fi) == ["Oat", "Ölandsbröd", "Zopf"]
}
```

## Text formats
<!-- topic: text-formats -->

Four standard types hold text with structure:

- `Html` is HTML that is always safe to put in a page.
- `Markdown` is CommonMark text.
- `RichText` is a structured document of blocks and marks, as a rich
  text editor holds one.
- `LocalisedText` maps locales to text, and is read with `text.pick`.

Here is Markdown made into a page's HTML. Save this as `main.jadpo` and
run `jadpo test main.jadpo`:

```jadpo check project=text-formats-first
test "Markdown becomes safe HTML" {
    var post_markdown: Markdown = "Rye *loaf*"
    assert markup.to_html(post_markdown) == "<p>Rye <em>loaf</em></p>\n"
}
```

`markup.to_html` turns the Markdown into HTML, where `*loaf*` becomes
`<em>loaf</em>`. `Markdown` and `markup.` are built in.

None of the four types is personal data, and an object of your own like one
isn't reported as `type.standard_exists`. These are the operations:

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `markup.to_html(markdown)` | `Html`, the CommonMark rendered, then made safe as any `Html` is | | none |
| `markup.rich_to_html(rich)` | `Html` from a `RichText` | | none |
| `markup.to_plain_text(html)` | `Text`, the text content, with a new line between blocks | | none |

### Posts, profiles and previews

Here a food blog makes a post's page, cleans up a profile pasted from an
editor, and takes the plain words for a notification:

```jadpo check project=text-formats
type FormText = Text {}

type PreviewText = Text {}

/// A post's body as its author wrote it, made into the page's HTML.
function post_body(post_markdown: Markdown) -> Html {
    return markup.to_html(post_markdown)
}

/// A profile's about section, pasted from a rich text editor: whatever it
/// holds, only the safe part is kept.
function about_section(pasted_about: FormText) -> Html {
    return Html(pasted_about)
}

/// The words a notification shows from a post, without its markup.
function preview(post_page: Html) -> PreviewText {
    return PreviewText(markup.to_plain_text(post_page))
}
```

`Html(pasted_about)` is all it takes to make text safe: whatever the text
holds, only the safe part is kept. The tests show a script, a click handler and
a `javascript:` link being removed:

```jadpo check project=text-formats file=main.test.jadpo
test "a post's Markdown becomes safe HTML" {
    assert post_body("Soup of the **day**") == "<p>Soup of the <strong>day</strong></p>\n"
    assert post_body(
        "[menu](https://example.com/menu) or [prize](javascript:steal())"
    ) == "<p><a href=\"https://example.com/menu\" rel=\"noopener noreferrer nofollow\">menu</a> or <a rel=\"noopener noreferrer nofollow\">prize</a></p>\n"
}

test "pasted HTML keeps only what is safe" {
    assert about_section("<p onclick=\"steal()\">Chef</p><script>steal()</script>") == "<p>Chef</p>"
    assert preview(
        about_section("<h2>Menu</h2><ul><li>Soup</li><li>Bread</li></ul>")
    ) == "Menu\nSoup\nBread"
}
```

### `Html` is safe whatever it is built from

An `Html` value never holds scripts or event handlers, and its links go only to
`https:` and `mailto:`. Every way of making one cleans the text first:
`Html(raw)`, `text.parse(raw, as: Html)`, a request's JSON and
`markup.to_html`. The step that does this is called the sanitiser. It never
fails, so none of these needs an `attempt`.

A type built on `Html` keeps its own rules, counted on what is kept: its
`max_length` counts the text once the script is gone. Naming `format` in
its `attempt` is `failure.rule_cannot_break`.

HTML you write out in code must already be exactly what the sanitiser keeps, so
what you read in the code is what the page shows. Anything else is
`type.invalid_literal`, and the error gives the form to write: `"Tom & Jerry"`
becomes `"Tom &amp; Jerry"`.

A plain `Text` becomes `Html` only through `Html(...)`, and text operations on
an `Html` give plain `Text`. So the only HTML a template can write out
unescaped has been made safe ([Email](16-built-in-services.md#email)). `Html`
and `Markdown` are sent and stored as their text.

### What the sanitiser keeps

The sanitiser keeps only these elements, with only the attributes in brackets:
`a` (`href`, `title`), `abbr` (`title`), `b`, `blockquote`, `br`, `code`,
`del`, `em`, `h1` to `h6`, `hr`, `i`, `ins`, `kbd`, `li`, `mark`, `ol`
(`start`), `p`, `pre`, `q`, `s`, `small`, `strong`, `sub`, `sup`, `u` and `ul`.
So there are no images, since a remote image tells its server who read the
page, and no tables, forms, frames, media, styles, classes or ids.

A link without its own `https:` or `mailto:` scheme loses its `href`:
a relative link, a protocol-relative `//host`, `http:`, and `javascript:`
however it is encoded. Every link gets `rel="noopener noreferrer
nofollow"`, whatever it was written with. Comments go.

A `script`, `style`, `svg`, `math`, `template`, `iframe`, `object`,
`embed`, `noscript`, `noembed`, `noframes`, `textarea`, `title`, `xmp`,
`plaintext`, `select`, `applet`, `frame` or `frameset` goes with
everything inside it. Any other element the sanitiser doesn't allow goes
but leaves its text.

As a guard against HTML that changes meaning when a browser reads it, the
result is cleaned a second time and must come back the same. If it doesn't, it
is kept as escaped text, and as nothing when even that changes. Markup nested
more than 512 elements deep is kept as text too. The sanitiser is the ammonia
library, which reads HTML as browsers do.

### Markdown

A `Markdown` value is CommonMark 0.31.2, with no tables, strikethrough, task
lists or footnotes. It can be any text with no control character but a tab, a
line feed or a carriage return, so a form's text area sends it as it is.

`markup.to_html` cleans the whole result, including any raw HTML inside the
Markdown. An image is shown as its description, since `Html` keeps no images.

### Plain text from HTML

`markup.to_plain_text` sanitises, then puts each block (a paragraph, a
heading, a list item, a quote, a code block, a rule) on its own line and
turns `<br>` into a line break. It runs white space together as a
browser shows it, trims each line and leaves out empty ones. Inside
`<pre>` it keeps the lines as written, less blank ones at either end. A
list item gets no bullet or number.

`text.format` shows the text people read: an `Html` value's
`markup.to_plain_text`, and a `Markdown` text's once rendered. An `Html`
value's `text.from` is the HTML itself.

### `RichText`

A `RichText` is a document as a rich text editor holds one: a list of blocks,
each holding spans of text. It has the flat shape of Portable Text's default
schema.

| Part | Type | What it can be |
|---|---|---|
| A block | `RichTextBlock`, a choice | A paragraph, a heading of level 1 to 6, a quote, or a bulleted or numbered list item with its level, 1 to 9 |
| A span | `RichTextSpan`, an object | Some `text`, its `marks`, and at most one `link` |
| A mark | `RichTextMark`, an enum | `strong`, `emphasis`, `code`, `underline` or `strike_through` |

Nothing nests. A list item's level says how deep it sits. There is no code
block, rule, image or table.

Here a recipe site reads a method as its editor sends it, and makes its page:

```jadpo check project=rich-text
type EditorJson = Text {}

type MethodUnreadable = Failure {
    kind: FailureKind.invalid_value
}

/// A recipe's method as the editor sent it: its blocks and marks, with
/// links only to `https:` and `mailto:` addresses.
function method_from(sent: EditorJson) fails MethodUnreadable -> RichText {
    return attempt json.read(sent, as: RichText) {
        malformed: MethodUnreadable
        mismatch: MethodUnreadable
    }
}

/// The method on the recipe's page.
function method_page(recipe_method: RichText) -> Html {
    return markup.rich_to_html(recipe_method)
}
```

`json.read` checks the blocks, marks and links. `markup.rich_to_html` writes
them as HTML.

```jadpo check project=rich-text file=main.test.jadpo
test "a recipe's method becomes safe HTML" {
    var oat_method: RichText = attempt method_from(
        "[{\"tag\":\"heading\",\"level\":2,\"spans\":[{\"text\":\"Method\",\"marks\":[]}]},{\"tag\":\"numbered_item\",\"level\":1,\"spans\":[{\"text\":\"Soak the oats\",\"marks\":[]}]},{\"tag\":\"numbered_item\",\"level\":1,\"spans\":[{\"text\":\"Bake for \",\"marks\":[]},{\"text\":\"40 minutes\",\"marks\":[\"strong\"]}]},{\"tag\":\"paragraph\",\"spans\":[{\"text\":\"Flour from \",\"marks\":[]},{\"text\":\"our mill\",\"marks\":[\"emphasis\"],\"link\":\"https://example.com/mill\"}]}]"
    )
    assert method_page(
        oat_method
    ) == "<h2>Method</h2><ol><li>Soak the oats</li><li>Bake for <strong>40 minutes</strong></li></ol><p>Flour from <a href=\"https://example.com/mill\" rel=\"noopener noreferrer nofollow\"><em>our mill</em></a></p>"
    assert text.format(
        oat_method,
        locale: Locale.en_gb
    ) == "Method\nSoak the oats\nBake for 40 minutes\nFlour from our mill"
}

test "a link goes only to https: and mailto:" {
    assert method_from(
        "[{\"tag\":\"paragraph\",\"spans\":[{\"text\":\"prize\",\"marks\":[],\"link\":\"javascript:steal()\"}]}]"
    ) fails MethodUnreadable
    var note: RichText = RichText(
        [
            RichTextBlock.paragraph {
                spans: [
                    RichTextSpan {
                        text: "Write to us"
                        marks: []
                        link: "mailto:hello@example.com"
                    }
                ]
            }
        ]
    )
    assert method_page(
        note
    ) == "<p><a href=\"mailto:hello@example.com\" rel=\"noopener noreferrer nofollow\">Write to us</a></p>"
}
```

#### `RichText` in JSON

It is sent as an array of its blocks, each in the tagged form an enum with data
takes ([Enums](02-values-and-types.md#enums)). A span leaves out `link` when it
has none. Portable Text's `_type`, `_key`, `children` and `markDefs` aren't
used:

```json
[
  {"tag": "heading", "level": 2, "spans": [{"text": "Method", "marks": []}]},
  {"tag": "paragraph", "spans": [{"text": "our mill", "marks": ["emphasis"], "link": "https://example.com/mill"}]}
]
```

#### Links

A link is one of these, in the characters a URL writes unescaped:

- an `https:` URL whose host is ASCII labels of letters, digits and
  single hyphens, the last beginning with a letter (never an IP address
  or punycode), with a port up to 65535; or
- a `mailto:` address.

Any other link breaks `pattern` where the document is built or read, and in a
literal it is `type.invalid_literal`. This refuses a few links that would be
safe, such as a host written in Unicode, and none that wouldn't. A span's text
is never empty, and has no control character but a tab or a line feed.

#### `RichText` as HTML

`markup.rich_to_html` writes `<p>`, `<h1>` to `<h6>`, `<blockquote>`, and list
items in `<ul>` or `<ol>`, with a deeper item in a list inside the item before
it. Marks are `<strong>`, `<em>`, `<code>`, `<u>` and `<s>`, each written once
and in one order, `strong` outermost, inside the link. Links get `rel="noopener
noreferrer nofollow"`. A line feed is `<br>`, text is escaped, and there is no
white space between elements.

### `LocalisedText`

A `LocalisedText` holds one text in several languages, such as a product's name
in each language a shop sells in. Write one as a map, `[Locale.en_gb: "Rye
loaf"]` ([A map literal](02-values-and-types.md#a-map-literal)), or build it
from a map with `LocalisedText(names)` ([Named collection
construction](02-values-and-types.md#named-collection-construction)). It may be
empty.

In JSON it is an object keyed by each locale's tag: `{"en-GB": "Rye loaf",
"fr-FR": "Pain de seigle"}`.

One read from a request or from JSON may only use locales your app supports:
any other tag breaks `variant`, and OpenAPI lists the supported ones. One
written in code may use any locale.

`text.pick` chooses the entry to show, in this order
([Locales](10-configuration-and-time.md#locales)):

1. The locale's own entry.
2. One in the same language, starting with the language's most likely locale.
3. The entry for the app's default locale.
4. The first entry there is.

So text with any entry always shows one, and an empty one gives `""`.

A locale you write out in `locale:` must be one the app supports
(`type.locale_unsupported`), and the app must declare `locales { }`
(`type.temporal_locales_required`):

```jadpo check project=localised-text file=app.jadpo
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.en_us, Locale.fr_fr, Locale.fr_ca, Locale.de_de]
}
```

```jadpo check project=localised-text file=domains/catalogue/actions/shelf_name.jadpo
type ShelfName = Text {}

/// A loaf's name in the shopper's language: their locale's entry, else
/// one in their language, else the shop's default locale's.
action shelf_name(name: LocalisedText, shopper: Locale) -> ShelfName {
    return ShelfName(text.pick(name, locale: shopper))
}
```

```jadpo check project=localised-text file=domains/catalogue/actions/shelf_name.test.jadpo
test "a loaf's name in the shopper's language" {
    var rye: LocalisedText = [Locale.fr_fr: "Pain de seigle", Locale.en_gb: "Rye loaf"]
    assert shelf_name(rye, Locale.fr_fr) == "Pain de seigle"  // its own entry
    assert shelf_name(rye, Locale.fr_ca) == "Pain de seigle"  // its language's
    assert shelf_name(rye, Locale.de_de) == "Rye loaf"  // the default locale's
    var roggen: LocalisedText = [Locale.de_de: "Roggenbrot"]
    assert shelf_name(roggen, Locale.fr_fr) == "Roggenbrot"  // the only one it has
}
```

### Showing, sending and storing rich and localised text

`text.format` shows a `RichText`, a block or a span as its plain words, each
block on its own line, and a `LocalisedText` as `text.pick` gives it. Neither
has a single text form, so `text.from` and `text.parse` refuse them, and
neither has an order. A `RichText`, a `RichTextBlock` and a `LocalisedText` are
each stored as their JSON in one `jsonb` column.

## Bytes
<!-- topic: bytes -->

`Bytes` holds raw bytes, such as a file or a hash. `bytes.concat` joins two of
them. To write bytes as text and read them back, use [`encoding`](#encodings),
and to hash them, [`hash`](#hashing-and-cryptography). `bytes` is a reserved
name, so call a variable `raw` or `body`.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `concat(first, second)` | `Bytes`, `first`'s bytes then `second`'s; any value built on `Bytes` goes in, and what comes out is plain `Bytes` | | none |

Here two hashes are joined to make the hash above them in a Merkle tree, which
RFC 6962 defines as `SHA-256(0x01 || left || right)`:

```jadpo check project=bytes-concat
type TreeHash = Bytes {}

type HexDigits = Text {}

type BadHexDigits = Failure {
    kind: FailureKind.invalid_value
}

/// The bytes hexadecimal text holds.
function read_tree_hash(hex_text: HexDigits) fails BadHexDigits -> TreeHash {
    var raw: Bytes = attempt encoding.from_hex(hex_text) {
        malformed: BadHexDigits
    }
    return TreeHash(raw)
}

/// A node's hash, from its two children's: a `01` byte says it is a node's.
function join_children(left: TreeHash, right: TreeHash) fails BadHexDigits -> TreeHash {
    var prefix: TreeHash = attempt read_tree_hash("01")
    return TreeHash(hash.sha256(bytes.concat(bytes.concat(prefix, left), right)))
}
```

`bytes.concat` is called twice: once to put the `01` byte in front of the left
hash, and once to add the right. The test uses RFC 6962's first two test
leaves:

```jadpo check project=bytes-concat file=main.test.jadpo
test "two joins make a node's input" {
    var left: TreeHash = attempt read_tree_hash(
        "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d"
    )
    var right: TreeHash = attempt read_tree_hash(
        "96a296d224f285c67bee93c30f8a309157f0daa35dc5b87e410b78630a09cfc7"
    )
    var joined_hash: TreeHash = attempt join_children(left, right)
    assert encoding.to_hex(
        joined_hash
    ) == "fac54203e7cc696cf0dfcb42c92a1d9dbaf70ad9e621f4bd8d98662f00e3c125"
    var no_bytes: Bytes = encoding.to_utf8("")
    assert encoding.to_hex(bytes.concat(no_bytes, left)) == encoding.to_hex(left)
    assert encoding.to_hex(bytes.concat(left, no_bytes)) == encoding.to_hex(left)
}
```

## Hashing and cryptography
<!-- topic: hashing-and-cryptography -->

Use these operations to encrypt data, hash passwords, sign messages, and check
signatures and tokens. There is one way to do each job, chosen to be safe, so
you never pick an algorithm:

| To | Use | Key |
|---|---|---|
| Keep data that only your app can read | `crypto.encrypt` and `crypto.decrypt` | An `EncryptionKey` |
| Store and check a password | `crypto.hash_password` and `crypto.verify_password` | None |
| Prove a message came from someone who shares a secret, such as a webhook | `crypto.hmac` and `crypto.verify_hmac` | A `SigningKey` |
| Sign something anyone can check | `crypto.sign` and `crypto.verify_signature` | A `PrivateKey`, checked with its `PublicKey` |
| Check a token from a sign-in provider | `crypto.verify_jwt` ([Signed tokens](#signed-tokens)) | The provider's keys |
| Check a code from an authenticator app | `crypto.verify_totp` ([One-time codes](#one-time-codes)) | A `TotpSecret` |
| Get a fingerprint of some data | `hash.sha256` | None |

The operations in full:

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `hash.sha256(value)` | `Bytes`, the 32-byte SHA-256 digest of a value built on `Bytes`, or of a `Text`'s UTF-8 bytes | | `sha256(x)`, or `sha256(convert_to(x, 'UTF8'))` for text |
| `crypto.encrypt(value, key:, context:)` | `Bytes`: XChaCha20-Poly1305 with a fresh random nonce, the format's version and the key's identity in front. `value` is `Bytes` or a `Text`'s UTF-8; `context:` text bound to the result (a record's id), so a sealed value can't be moved to another row. Actions only | | none |
| `crypto.decrypt(sealed, key:, context:)` | `Bytes`, trying the current key, then `_PREVIOUS` | `unreadable` (wrong key or context, or altered) | none |
| `crypto.hash_password(password)` | `PasswordHash` of a `Password`, a built-in text type holding the PHC string: Argon2id at the parameters fixed for the release (OWASP's: 19 MiB, 2 passes, 1 lane). Actions only | | none |
| `crypto.verify_password(password, hash)` | `PasswordCheck` for a `Password`: `wrong`, `correct`, or `correct_outdated` (store a fresh hash) | | none |
| `crypto.hmac(value, key:)` | `Bytes`, HMAC-SHA-256 with the current key | | none |
| `crypto.verify_hmac(value, mac, key:)` | `Bool`, in constant time, against the current or previous key | | none |
| `crypto.sign(value, key:)` | `Bytes`, an Ed25519 signature; `key:` a `PrivateKey` setting | | none |
| `crypto.new_key(as:)` | A new key of the key type `as:` names, 32 bytes from the host's generator, opaque: it goes only into a key-type field, kept sealed, or a `key:` ([A key is never a value](#a-key-is-never-a-value)). Actions only | | none |
| `crypto.public_key(key:)` | `PublicKey`, the Ed25519 public half of a `PrivateKey` setting, which the app may publish so others can check what it signs | | none |
| `crypto.verify_signature(value, signature, key)` | `Bool`; `key` a `PublicKey`, which is not secret and may be read | | none |
| `crypto.verify_jwt(token, keys:, issuer:, audience:, as:)` | `JwtClaims`, checked against a set of `Jwk`s, each key's own algorithm only (never `none`, never chosen by the token): Ed25519, RS256 for an RSA key and ES256 for a P-256 key; or, with `secret:` in place of `keys:`, against a `SecretText` the issuer shares, with HS256 alone ([A shared secret](#a-shared-secret-hs256)); with expiry, not-before and issued-at against `clock.now`, and the issuer and audience the call names, each optional; with `as:`, an `Object` of the application's, the claims it names instead, read as `json.read` reads them, a registered one as `JwtClaims` holds it; it reads the clock, so actions call it | `invalid_signature`, `expired`, `not_yet_valid`, `malformed`, `wrong_audience`, `wrong_issuer` when `issuer:` is given, and `mismatch` when `as:` is | none |
| `crypto.read_certificate(der)` | `Certificate`, read from its DER `Bytes` as its PEM's DER is: a key set's `x5c` after `encoding.from_base64`, or a file's bytes. It needs no key, so a function may call it | `malformed` | none |
| `crypto.verify_totp(code, secret, algorithm:, digits:)` | `Bool`: whether a `OneTimeCode` is the code RFC 6238 gives a `TotpSecret` at the clock's 30-second step, or one step either side, compared in constant time. HMAC-SHA-1 unless `algorithm:` names `TotpAlgorithm.sha256` or `sha512`, and six digits unless `digits:` is 7 or 8 ([One-time codes](#one-time-codes)); it reads the clock, so actions call it | | none |

### A clinic's notes, passwords and receipts

Keys are settings. Here a clinic has three, one for each job:

```jadpo check project=cryptography file=config.jadpo
config {
    notes_key: EncryptionKey
    payments_webhook_secret: SigningKey
    receipt_key: PrivateKey
}
```

Its code encrypts clinical notes, hashes passwords, checks webhooks from its
payment provider, and signs receipts:

```jadpo check project=cryptography
type ClinicalNote = Text {
    max_length: 4000
}

type NoteId = Text {}

type SealedNote = Bytes {}

type StaffPassword = Password {
    min_length: 12
    max_length: 128
}

type WebhookBody = Text {
    max_length: 100000
}

type WebhookSignature = Bytes {}

type Receipt = Text {
    max_length: 2000
}

type ReceiptSignature = Bytes {}

type Genuine = Bool {}

type NoteUnreadable = Failure {
    kind: FailureKind.invalid_value
}

/// A clinical note sealed to its own record, so it can't be moved to
/// another.
action seal_note(note: ClinicalNote, record: NoteId) -> SealedNote {
    return SealedNote(crypto.encrypt(note, key: config.notes_key, context: record))
}

/// A sealed note's text: another record's id, an altered note or another
/// key can't open it.
function open_note(sealed_note: SealedNote, record: NoteId) fails NoteUnreadable -> ClinicalNote {
    var note_bytes: Bytes = attempt crypto.decrypt(
        sealed_note,
        key: config.notes_key,
        context: record
    ) {
        unreadable: NoteUnreadable
    }
    var note_text: Text = attempt encoding.from_utf8(note_bytes) {
        malformed: NoteUnreadable
    }
    return attempt ClinicalNote(note_text) {
        max_length: NoteUnreadable
    }
}

/// The hash a member of staff's password is stored as.
action stored_password(staff_password: StaffPassword) -> PasswordHash {
    return crypto.hash_password(staff_password)
}

/// Whether a password signs in; `correct_outdated` asks for a fresh hash.
function sign_in_check(staff_password: StaffPassword, stored_hash: PasswordHash) -> PasswordCheck {
    return crypto.verify_password(staff_password, stored_hash)
}

/// The signature on a webhook the clinic sends to the payment provider.
function webhook_signature(body: WebhookBody) -> WebhookSignature {
    return WebhookSignature(crypto.hmac(body, key: config.payments_webhook_secret))
}

/// Whether a webhook came from the payment provider, which shares the
/// secret.
function from_provider(body: WebhookBody, provider_signature: WebhookSignature) -> Genuine {
    return Genuine(
        crypto.verify_hmac(body, provider_signature, key: config.payments_webhook_secret)
    )
}

/// A receipt's signature, which anyone with the clinic's public key can
/// check.
function receipt_signature(receipt: Receipt) -> ReceiptSignature {
    return ReceiptSignature(crypto.sign(receipt, key: config.receipt_key))
}

/// The clinic's public key, which it publishes so anyone can check its
/// receipts.
function clinic_public_key() -> PublicKey {
    return crypto.public_key(key: config.receipt_key)
}

/// Whether a receipt was signed with the private half of `issuer_key`.
function receipt_from(
    receipt: Receipt,
    claimed_signature: ReceiptSignature,
    issuer_key: PublicKey
) -> Genuine {
    return Genuine(crypto.verify_signature(receipt, claimed_signature, issuer_key))
}
```

| Line | What it does |
|---|---|
| `return SealedNote(crypto.encrypt(note, key: config.notes_key, context: record))` | Encrypts the note. `context:` ties it to this record, so it can't be moved to another |
| `var note_bytes: Bytes = attempt crypto.decrypt(` | Decrypts it. A wrong key, another record or an altered note is `unreadable` |
| `return crypto.hash_password(staff_password)` | Hashes a password. Store the hash, never the password |
| `return crypto.verify_password(staff_password, stored_hash)` | Says `correct`, `wrong`, or `correct_outdated`, which means you should store a fresh hash |
| `return WebhookSignature(crypto.hmac(body, key: config.payments_webhook_secret))` | Signs a message with a secret both sides share |
| `crypto.verify_hmac(body, provider_signature, key: config.payments_webhook_secret)` | Checks a message signed with that secret |
| `return ReceiptSignature(crypto.sign(receipt, key: config.receipt_key))` | Signs with the private key, so anyone with the public key can check it |
| `return crypto.public_key(key: config.receipt_key)` | Gives the public key, which is safe to publish |

A test run makes its own throwaway keys, and its random values come from the
test's seed. In these tests the older hash is the same password with weaker
settings, and one signature is RFC 8032's second test vector:

```jadpo check project=cryptography file=main.test.jadpo
test "a sealed note opens only for its own record" {
    var sealed_copy: SealedNote = seal_note("Allergic to penicillin.", "note-1")
    var read_back: ClinicalNote = attempt open_note(sealed_copy, "note-1")
    assert read_back == "Allergic to penicillin."
    assert open_note(sealed_copy, "note-2") fails NoteUnreadable
    assert seal_note("Allergic to penicillin.", "note-1") != sealed_copy
}

test "a password signs in, and an older hash asks for a fresh one" {
    var stored_hash: PasswordHash = stored_password("correct horse battery staple")
    assert sign_in_check("correct horse battery staple", stored_hash) == PasswordCheck.correct
    assert sign_in_check("correct horse battery stapler", stored_hash) == PasswordCheck.wrong
    assert sign_in_check(
        "correct horse battery staple",
        "$argon2id$v=19$m=4096,t=3,p=1$AAECAwQFBgcICQoLDA0ODw$VTsSHiMxkq48zEo8LUSymjr7JjaRSgsxGX2Z8HQE9Cw"
    ) == PasswordCheck.correct_outdated
}

test "a webhook is checked against its signature" {
    var body: WebhookBody = "{\"paid\": true}"
    assert from_provider(body, webhook_signature(body))
    assert not from_provider("{\"paid\": false}", webhook_signature(body))
}

test "a receipt's signature checks with its issuer's public key" {
    var rfc_signature_bytes: Bytes = attempt encoding.from_hex(
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
    ) {
        malformed: NoteUnreadable
    }
    var rfc_signature: ReceiptSignature = ReceiptSignature(rfc_signature_bytes)
    assert receipt_from("r", rfc_signature, "PUAXw-hDiVqStwqnTRt-vJyYLM8uxJaMwM1V8Sr0Zgw")
    assert not receipt_from("R", rfc_signature, "PUAXw-hDiVqStwqnTRt-vJyYLM8uxJaMwM1V8Sr0Zgw")
    assert text.length(encoding.to_hex(receipt_signature("r"))) == 128
}

test "what the clinic signs checks with the key it publishes" {
    var paid_signature: ReceiptSignature = receipt_signature("Paid in full.")
    assert receipt_from("Paid in full.", paid_signature, clinic_public_key())
    assert not receipt_from("Paid in part.", paid_signature, clinic_public_key())
}
```

### One construction for each job

If a release changes how a job is done, it still reads what earlier releases
wrote. For passwords, `correct_outdated` tells your app to hash the password
again when its owner signs in. If you use Jadpo's own sign-in, your app still
checks the password itself ([Sign-in and identity](08-identity.md)).

### Keys are settings that code never reads

Your code can use a key but never read it
([Secrets](10-configuration-and-time.md#secrets)). A key is held in a setting,
or [as data](#a-key-is-never-a-value):

| Setting | What it is | Used by |
|---|---|---|
| `EncryptionKey` | 32 random bytes | `encrypt`, `decrypt` |
| `SigningKey` | A shared secret ([Signing keys](10-configuration-and-time.md#signing-keys)) | `hmac`, `verify_hmac` |
| `PrivateKey` | An Ed25519 key's 32 bytes | `sign`, `public_key` |

You give a key only by name, as `key: config.<name>`. A key given by position
or read anywhere else is `configuration.secret_flow`, and the message names the
place it goes. A `key:` given a parameter or text is `type.mismatch`.

Even taking a fingerprint of a key is refused:

```jadpo check project=e-key-read expect=configuration.secret_flow
type KeyFingerprint = Bytes {}

config {
    notes_key: EncryptionKey
}

/// A fingerprint of the notes key, to tell in a log which key is in use.
function key_fingerprint() -> KeyFingerprint {
    return KeyFingerprint(hash.sha256(config.notes_key))
}
```

```text output
error: `config.notes_key` is a key
 --> main.jadpo:9:39
  |
9 |     return KeyFingerprint(hash.sha256(config.notes_key))
  |                                       ^^^^^^^^^^^^^^^^ a key, read here
  reason: An `EncryptionKey` is opaque: code never reads, prints, stores, compares or passes on a key, so the one place it goes is a `crypto` call's `key:`, which the compiler owns.
  next: Give `config.notes_key` only as a `crypto` call's `key:`, written `key: config.notes_key` (agent)
  rule: configuration.secret_flow
  help: https://jadpo.dev/docs/errors/configuration.secret_flow

check failed: 1 error, 1 file
```

To change an `EncryptionKey` or a `SigningKey`, put the old one in the
setting's `NAME_PREVIOUS`, and both are tried. A `PrivateKey` has no previous
one: whoever checks your signatures holds the public key, so they need the new
one.

An `EncryptionKey` or `PrivateKey` setting's environment variable holds its 32
bytes as unpadded Base64url, 43 characters. Anything else is refused at
startup, by the check before the app starts ([Checking values before the app
starts](10-configuration-and-time.md#checking-values-before-the-app-starts)).
`hmac` and `verify_hmac` use a `SigningKey`'s text bytes directly as the HMAC
key, so an outside system that shares the secret can check what your app signs.

### A key is never a value

`EncryptionKey`, `PrivateKey` and `SigningKey` have no text and no JSON form.
You can't build one from a value: that is `type.constructor_input`.

Most keys are settings, but you can also keep a key for each device or person.
`crypto.new_key(as: EncryptionKey)` makes one in an action. You can do two
things with it: store it in a field of a key type, which keeps it
[encrypted](#encrypted-fields), or pass it as a `key:`, from a record's field,
a `var` or a name a `match` binds:

```jadpo check project=keys-as-data file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=keys-as-data file=config.jadpo hidden
config {
    database_url: PostgresUrl
    field_encryption_key: EncryptionKey
}
```

```jadpo check project=keys-as-data file=domains/field/types/patient_note.jadpo hidden
/// A note a device keeps.
type PatientNote = Text {
    max_length: 2000
}
```

```jadpo check project=keys-as-data file=domains/field/types/sealed_note.jadpo hidden
/// A note sealed for one tablet.
type SealedNote = Bytes {}
```

```jadpo check project=keys-as-data file=domains/field/types/opened_note.jadpo hidden
/// A note a device's key opened.
type OpenedNote = Bytes {}
```

```jadpo check project=keys-as-data file=domains/field/failures/not_for_this_device.jadpo hidden
/// The note wasn't sealed for this tablet.
type NotForThisDevice = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=keys-as-data file=domains/field/types/device_signature.jadpo hidden
/// What a tablet signs with its own key.
type DeviceSignature = Bytes {}
```

```jadpo check project=keys-as-data file=domains/field/types/round_entry.jadpo hidden
/// An entry a clinician makes on a ward round.
type RoundEntry = Text {
    max_length: 2000
}
```

```jadpo check project=keys-as-data file=domains/field/entities/tablet.jadpo
/// A clinician's tablet, with keys of its own.
entity Tablet {
    id: Uuid
    device_key: EncryptionKey
    signing_key: PrivateKey

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=keys-as-data file=domains/field/actions/enrol_device.jadpo
use field/entities { Tablet }

/// Enrols a tablet, making its keys, which are stored sealed.
action enrol_device() -> Tablet {
    return Tablet.create {
        set: {
            device_key: crypto.new_key(as: EncryptionKey)
            signing_key: crypto.new_key(as: PrivateKey)
        }
    }
}
```

```jadpo check project=keys-as-data file=domains/field/actions/seal_for_device.jadpo
use field/entities { Tablet }
use field/types { PatientNote, SealedNote }

/// A note sealed with the device's own key.
action seal_for_device(tablet: Tablet, note: PatientNote) -> SealedNote {
    return SealedNote(crypto.encrypt(note, key: tablet.device_key, context: "note"))
}
```

```jadpo check project=keys-as-data file=domains/field/actions/open_for_device.jadpo hidden
use field/entities { Tablet }
use field/types { OpenedNote, SealedNote }
use field/failures { NotForThisDevice }

/// What the device's own key opens.
action open_for_device(
    tablet: Tablet,
    sealed_note: SealedNote
) fails NotForThisDevice -> OpenedNote {
    var note_bytes: Bytes = attempt crypto.decrypt(
        sealed_note,
        key: tablet.device_key,
        context: "note"
    ) {
        unreadable: NotForThisDevice
    }
    return OpenedNote(note_bytes)
}
```

`enrol_device` makes both of a tablet's keys. `seal_for_device` reads one
straight from the record, as `tablet.device_key`. The other key signs, and only
that tablet's public key checks what it signs:

```jadpo check project=keys-as-data file=domains/field/actions/signed_on_device.jadpo
use field/entities { Tablet }
use field/types { DeviceSignature, RoundEntry }

/// A ward round's entry, signed with the tablet's own key.
action signed_on_device(tablet: Tablet, round_entry: RoundEntry) -> DeviceSignature {
    return DeviceSignature(crypto.sign(round_entry, key: tablet.signing_key))
}
```

```jadpo check project=keys-as-data file=domains/field/actions/device_public_key.jadpo
use field/entities { Tablet }

/// The tablet's public key, which checks what it signs.
action device_public_key(tablet: Tablet) -> PublicKey {
    return crypto.public_key(key: tablet.signing_key)
}
```

```jadpo check project=keys-as-data file=domains/field/actions/seal_for_device.test.jadpo migrate=initial
use field/entities { Tablet }
use field/types { OpenedNote, SealedNote }
use field/failures { NotForThisDevice }
use field/actions { enrol_device, open_for_device }

test "a note opens for its own device and no other" {
    var clinic_tablet: Tablet = enrol_device()
    var ward_tablet: Tablet = enrol_device()
    var sealed_note: SealedNote = seal_for_device(clinic_tablet, "Allergic to penicillin.")
    var note_read: OpenedNote = attempt open_for_device(clinic_tablet, sealed_note)
    assert note_read == encoding.to_utf8("Allergic to penicillin.")
    assert open_for_device(ward_tablet, sealed_note) fails NotForThisDevice
}
```

```jadpo check project=keys-as-data file=domains/field/actions/signed_on_device.test.jadpo
use field/entities { Tablet }
use field/types { DeviceSignature }
use field/actions { device_public_key, enrol_device }

test "what a tablet signs checks with its own public key and no other" {
    var clinic_tablet: Tablet = enrol_device()
    var ward_tablet: Tablet = enrol_device()
    var entry_signature: DeviceSignature = signed_on_device(clinic_tablet, "Seen at 09:00.")
    var clinic_key: PublicKey = device_public_key(clinic_tablet)
    var ward_key: PublicKey = device_public_key(ward_tablet)
    assert crypto.verify_signature("Seen at 09:00.", entry_signature, clinic_key)
    assert not crypto.verify_signature("Seen at 09:30.", entry_signature, clinic_key)
    assert not crypto.verify_signature("Seen at 09:00.", entry_signature, ward_key)
}
```

Using a key anywhere else is `type.key_as_value`: returning it, passing it to
code of your own, comparing it with anything but `none`, reading it as text or
bytes, or putting it in another value. It prints as `<key>`, and no recording
or replay holds one. A key held as data has no previous key, so to change it
you replace it.

### The sealed format

You need this only to read an encrypted value outside Jadpo. `crypto.encrypt`
writes, in order:

| Part | Size |
|---|---|
| Version, 1 | 1 byte |
| Algorithm, 1 for XChaCha20-Poly1305 | 1 byte |
| The key's identity: the first bytes of HMAC-SHA-256 of a fixed label under the key | 4 bytes |
| A random nonce | 24 bytes |
| The encrypted data | |
| Its tag | 16 bytes |

The associated data is the first six bytes and the call's `context:` as UTF-8,
so altering any of it is detected.

`decrypt` tries the current key, then the previous one, where the value names
it. Anything else is `unreadable`, and it never says why. An empty value can be
encrypted too.

### Password hashes

`crypto.hash_password` uses Argon2id with OWASP's first choice of settings:
19,456 KiB, 2 passes, 1 lane, version 19, a 16-byte salt and a 32-byte hash. It
writes the standard text for one, a PHC string:
`$argon2id$v=19$m=19456,t=2,p=1$<salt>$<hash>`, in Base64 without padding. A
hash made with other settings checks as `correct_outdated`.

A `PasswordHash` accepts only Argon2id at version 19, with at most 2 GiB, 16
passes and 16 lanes, a salt of 8 to 64 bytes and a hash of 16 to 64. So a hash
from elsewhere can't make a sign-in use unlimited memory. `verify_password`
gives `wrong` for anything else. It is stored as its text and never leaves the
server (`type.password_hash_exposed`).

`PasswordCheck` is a standard enum, written and stored as its variant's
name.

Hashing and checking each take a processor core tens of milliseconds, on
purpose. On a native server they run on another thread, so other requests don't
wait. Inside an inline function, such as a `list.filter`'s, and on Cloudflare
Workers, they run where they are. An action's reads [close
first](06-reads-and-writes.md#passwords-hold-no-snapshot).

### Signatures

Signatures are Ed25519, checked strictly by RFC 8032's rules. A `PublicKey` is
its 32 bytes as Base64url without padding, as a `PrivateKey` setting is. A key
or a signature that isn't well formed gives `false`.

`verify_hmac` takes the same time whether the message is genuine or not, and
whichever key matches.

### Keys and nonces in tests

A test run makes a random key for each `EncryptionKey`, `PrivateKey` and
`SigningKey`, while nonces and salts come from the test's seed. A deployed app
takes them all from the machine's secure generator.

### Digests

A digest is `Bytes`. To write it as text, for an ETag or a content key, use
`encoding.to_hex`.

There is no MD5 or SHA-1, since both are broken. If an outside system still
asks for one, use a package ([External services](11-integrations.md)). One-time
codes use SHA-1 inside an HMAC, where its weakness doesn't matter ([One-time
codes](#one-time-codes)).

### Encrypted fields

You often don't need these operations to keep data encrypted. Write `notes:
ClinicalNote { encrypted: true }` on an entity, and Jadpo encrypts the field
when it stores it and decrypts it when it loads, with the app's
`field_encryption_key:`. You can't filter, order, search, index or make unique
by such a field, and it is kept out of logs ([Built-in
services](16-built-in-services.md)).

Each value is tied to its column and its record's `id`. There is one key for
the app, never one for each person. [Encrypted
fields](15-personal-data.md#encrypted-fields) says how to change it, and what
losing it costs. Keep the key in your secret store, never beside your backups:
a restored database doesn't serve without it ([What a restore
needs](15-personal-data.md#what-a-restore-needs)).

> Every operation in this topic is built, and encrypted fields are too. Each
> is checked against its standard's published answers.

## One-time codes
<!-- topic: one-time-codes -->

`crypto.verify_totp` checks the six-digit code a person types from an
authenticator app. You keep the secret the app was set up with, as a
`TotpSecret`, and the code arrives as a `OneTimeCode`. Only this operation can
read either.

### Checking a code at sign-in

Here a clinic keeps each member's secret in an encrypted field, which needs a
`field_encryption_key:`:

```jadpo check project=one-time-codes file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=one-time-codes file=config.jadpo hidden
config {
    database_url: PostgresUrl
    field_encryption_key: EncryptionKey
}
```

```jadpo check project=one-time-codes file=domains/members/types/code_accepted.jadpo hidden
/// Whether a code a member typed signs them in.
type CodeAccepted = Bool {}
```

```jadpo check project=one-time-codes file=domains/members/entities/member.jadpo
/// A member, with the secret their authenticator app was set up with,
/// which is stored sealed.
entity Member {
    id: Uuid
    app_secret: TotpSecret

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

One action keeps the secret:

```jadpo check project=one-time-codes file=domains/members/actions/set_up_authenticator.jadpo
use members/entities { Member }

/// Keeps the secret a member's authenticator app was set up with.
action set_up_authenticator(app_secret: TotpSecret) -> Member {
    return Member.create {
        set: {
            app_secret: app_secret
        }
    }
}
```

Another checks a code. It has to be an action, because `verify_totp` reads the
clock:

```jadpo check project=one-time-codes file=domains/members/actions/code_signs_in.jadpo
use members/entities { Member }
use members/types { CodeAccepted }

/// Whether the code a member typed is the one their app shows now.
action code_signs_in(member: Member, code: OneTimeCode) -> CodeAccepted {
    return CodeAccepted(crypto.verify_totp(code, member.app_secret))
}
```

The tests use RFC 6238's test secret and its Appendix B codes, whose last
six digits are what an app shows. `07081804` is the code until
2005-03-18T01:58:29Z and `14050471` the one after it:

```jadpo check project=one-time-codes file=domains/members/actions/code_signs_in.test.jadpo migrate=initial
use members/entities { Member }
use members/actions { set_up_authenticator }

test "a code signs in at its step and one either side" {
    clock: "2005-03-18T01:58:31Z"

    var member: Member = set_up_authenticator("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")
    assert code_signs_in(member, "050471")
    assert code_signs_in(member, "081804")
    assert not code_signs_in(member, "050472")
    assert not code_signs_in(member, "14050471")
    clock.advance(30s)
    assert code_signs_in(member, "050471")
    assert not code_signs_in(member, "081804")
}

test "RFC 6238's eight-digit codes under each algorithm" {
    clock: "2009-02-13T23:31:30Z"

    assert crypto.verify_totp("89005924", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", digits: 8)
    assert crypto.verify_totp(
        "91819424",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA",
        algorithm: TotpAlgorithm.sha256,
        digits: 8
    )
    assert crypto.verify_totp(
        "93441116",
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA",
        algorithm: TotpAlgorithm.sha512,
        digits: 8
    )
    assert not crypto.verify_totp("89005924", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")
}
```

### Which codes are accepted

A code changes every 30 seconds (RFC 6238). The current one is accepted, and so
are the one before and the one after, for a phone whose clock is a little out.
How long the check takes says nothing about which matched.

That means a code works for up to a minute and a half. If your app must refuse
the same code twice, keep the time it was used ([How a secret is
kept](#how-a-secret-is-kept)) and refuse a code from the same step.

Authenticator apps make six digits with SHA-1, so that is what a call checks.
For anything else, pass `algorithm:`, a `TotpAlgorithm` of `sha1`, `sha256` or
`sha512`, and `digits:`, from 6 to 8. A code of any other length is refused, so
the last six digits of an eight-digit code don't work.

> `verify_totp` is built, and checked against all eighteen of RFC 6238's codes.

## Signed tokens
<!-- topic: signed-tokens -->

`crypto.verify_jwt` checks a JSON Web Token (JWT) that another service signed,
such as the one a partner's sign-in service gives a person. You pass the
service's public keys. You get the token's claims back only if its signature,
times, issuer and audience are all right.

### Checking a partner's token

Here a clinic lets members sign in through a partner. The partner publishes its
public keys as a key set, a JSON document that `Jwk` can read:

```jadpo check project=tokens
type PartnerKeySet = Object {
    keys: List<Jwk>
}

type KeySetText = Text {
    max_length: 100000
}

type KeySetUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type PartnerTokenRefused = Failure {
    kind: FailureKind.invalid_value
}

type PartnerTokenExpired = Failure {
    kind: FailureKind.invalid_value
}

/// The partner's public keys, from the key set it publishes (RFC 7517).
function partner_keys(published_key_set: KeySetText) fails KeySetUnreadable -> List<Jwk> {
    var partner_key_set: PartnerKeySet = attempt json.read(published_key_set, as: PartnerKeySet) {
        malformed: KeySetUnreadable
        mismatch: KeySetUnreadable
    }
    return partner_key_set.keys
}

/// What a token from the partner's sign-in service says, once its
/// signature, its times, its issuer and its audience hold.
action partner_sign_in(
    partner_token: Jwt,
    partner_signing_keys: List<Jwk>
) fails PartnerTokenRefused, PartnerTokenExpired -> JwtClaims {
    return attempt crypto.verify_jwt(
        partner_token,
        keys: partner_signing_keys,
        issuer: "https://id.example.com",
        audience: "clinic"
    ) {
        invalid_signature: PartnerTokenRefused
        expired: PartnerTokenExpired
        not_yet_valid: PartnerTokenRefused
        malformed: PartnerTokenRefused
        wrong_audience: PartnerTokenRefused
        wrong_issuer: PartnerTokenRefused
    }
}
```

| Line | What it does |
|---|---|
| `keys: List<Jwk>` | A key set is an object with a list of public keys |
| `var partner_key_set: PartnerKeySet = attempt json.read(published_key_set, as: PartnerKeySet) {` | Reads the published keys from JSON |
| `return attempt crypto.verify_jwt(` | Checks the token. It reads the clock, so it is called in an action |
| `issuer: "https://id.example.com"` | Refuses a token from any other service |
| `audience: "clinic"` | Refuses a token meant for another app |
| `expired: PartnerTokenExpired` | Maps each reason for refusal to a failure. Here only an expired token has its own |

The test tries the usual attacks. In order, the refused tokens are past their
expiry, name `alg: none`, use the public key as if it were a shared secret,
were changed after signing, and were meant for another app:

```jadpo check project=tokens file=main.test.jadpo
test "a partner's token signs in only while it holds" {
    clock: "2026-10-18T09:00:00Z"

    var partner_signing_keys: List<Jwk> = attempt partner_keys(
        "{\"keys\": [{\"kty\": \"OKP\", \"crv\": \"Ed25519\", \"x\": \"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo\", \"kid\": \"2026-10\"}]}"
    )
    var genuine: Jwt = "eyJhbGciOiJFZERTQSIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoiY2xpbmljIiwiZXhwIjoxNzkyMzE3NjAwLCJuYmYiOjE3OTIzMTM5NDAsImlhdCI6MTc5MjMxMzk0MCwianRpIjoiYTFiMmMzIn0.nOqN7320O3T8e_AyF7XNt32jmgjE8VCU7GVHL89ZUeiRcU3gGM3EgiNxVp3_y422De1PZWd2tZ0LuSqdfm6QCg"
    var partner_claims: JwtClaims = attempt partner_sign_in(genuine, partner_signing_keys)
    assert partner_claims.sub == "member-42"
    assert partner_claims.aud == ["clinic"]
    var past_expiry: Jwt = "eyJhbGciOiJFZERTQSIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoiY2xpbmljIiwiZXhwIjoxNzkyMzEzOTY5LCJqdGkiOiJhMWIyYzMifQ.0XDMfIlEkopB8bJAJCe95i2zQMGu9mbv_kUtc1QC0xMm5wxmsS9munCCG36_4NkaNcfDKNgaGpswq5QNuh_KDw"
    assert partner_sign_in(past_expiry, partner_signing_keys) fails PartnerTokenExpired
    var alg_none_token: Jwt = "eyJhbGciOiJub25lIiwia2lkIjoiMjAyNi0xMCJ9.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoiY2xpbmljIiwiZXhwIjoxNzkyMzE3NjAwLCJuYmYiOjE3OTIzMTM5NDAsImlhdCI6MTc5MjMxMzk0MCwianRpIjoiYTFiMmMzIn0.bUBJ-HYfcv-x-XVebqotpXUryxrUsu15W2sejqXFebmY2OB3-XXAQIWG71XLjOBQDrJnDyfN4RTsPW20OqqBDA"
    assert partner_sign_in(alg_none_token, partner_signing_keys) fails PartnerTokenRefused
    var shared_secret_forgery: Jwt = "eyJhbGciOiJIUzI1NiIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoiY2xpbmljIiwiZXhwIjoxNzkyMzE3NjAwLCJuYmYiOjE3OTIzMTM5NDAsImlhdCI6MTc5MjMxMzk0MCwianRpIjoiYTFiMmMzIn0.LEqGD4Thr8CB21DsacQjPDe-b_CRUkja0n3gjc6sT7M"
    assert partner_sign_in(shared_secret_forgery, partner_signing_keys) fails PartnerTokenRefused
    var altered: Jwt = "eyJhbGciOiJFZERTQSIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTEiLCJhdWQiOiJjbGluaWMiLCJleHAiOjE3OTIzMTc2MDAsIm5iZiI6MTc5MjMxMzk0MCwiaWF0IjoxNzkyMzEzOTQwLCJqdGkiOiJhMWIyYzMifQ.nOqN7320O3T8e_AyF7XNt32jmgjE8VCU7GVHL89ZUeiRcU3gGM3EgiNxVp3_y422De1PZWd2tZ0LuSqdfm6QCg"
    assert partner_sign_in(altered, partner_signing_keys) fails PartnerTokenRefused
    var for_the_pharmacy: Jwt = "eyJhbGciOiJFZERTQSIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoicGhhcm1hY3kiLCJleHAiOjE3OTIzMTc2MDAsIm5iZiI6MTc5MjMxMzk0MCwiaWF0IjoxNzkyMzEzOTQwLCJqdGkiOiJhMWIyYzMifQ.ysn61bX4ZDaJ7OCiuPNtYwJ1POMD7b1tVLIfZsDS1oimtwY3XgyhZDpLSkDph6j3fol8nv4KPZQ0g7Ai9pd4Bw"
    assert partner_sign_in(for_the_pharmacy, partner_signing_keys) fails PartnerTokenRefused
}
```

### Three kinds of key, one algorithm each

| `kty` | Key | Algorithm |
|---|---|---|
| `OKP` | Ed25519 (`crv` and `x`) | `EdDSA` |
| `RSA` | RSA (`n` and `e`) | `RS256` |
| `EC` | P-256 (`crv`, `x` and `y`) | `ES256` |

The key decides the algorithm, never the token. A token is tried only against
keys of the algorithm its header names. So a token that names `none`, `HS256`,
or an id belonging to another kind of key fails with `invalid_signature` before
any key is tried. A key whose own `alg` names another algorithm isn't tried
either.

A key set naming any other algorithm, such as RS384, RS512, PS256 or ES384,
can't be read. A key set never checks HS256, since a `Jwk` never holds a
secret. For that, use `secret:` ([A shared secret:
HS256](#a-shared-secret-hs256)).

### A shared secret: HS256

Some services sign with a secret they share with your app: HS256. Pass it as
`secret:`, a `SecretText`, in place of `keys:`. Then only HS256 is accepted,
and any other token fails with `invalid_signature`. The times, issuer and
audience are checked as before. Passing both `keys:` and `secret:` is
`type.argument_count`.

The secret must be at least 32 bytes long (RFC 7518 §3.2), and a shorter one
accepts no token. Give your type `min_length: 32` to refuse one where it
arrives. The key is the secret's text as UTF-8.

Here each of a clinic's partners has its own secret, kept encrypted in the
partner's record ([How a secret is kept](#how-a-secret-is-kept)):

```jadpo check project=shared-secret-tokens file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=shared-secret-tokens file=config.jadpo hidden
config {
    database_url: PostgresUrl
    field_encryption_key: EncryptionKey
}
```

```jadpo check project=shared-secret-tokens file=domains/partners/types/partner_secret.jadpo
/// The secret a partner signs its tokens with, at least as long as
/// HS256's hash.
type PartnerSecret = SecretText {
    min_length: 32
}
```

```jadpo check project=shared-secret-tokens file=domains/partners/failures/partner_token_refused.jadpo hidden
/// A token the partner's secret doesn't check, or that doesn't hold.
type PartnerTokenRefused = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=shared-secret-tokens file=domains/partners/entities/partner.jadpo
use partners/types { PartnerSecret }

/// A partner whose sign-in service signs tokens with a secret it shares.
entity Partner {
    id: Uuid
    token_secret: PartnerSecret

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=shared-secret-tokens file=domains/partners/actions/add_partner.jadpo hidden
use partners/entities { Partner }
use partners/types { PartnerSecret }

/// Keeps the secret a partner gave.
action add_partner(token_secret: PartnerSecret) -> Partner {
    return Partner.create {
        set: {
            token_secret: token_secret
        }
    }
}
```

The action passes the secret straight from the record. It gives no `issuer:`,
so there is no `wrong_issuer` line:

```jadpo check project=shared-secret-tokens file=domains/partners/actions/partner_member.jadpo
use partners/entities { Partner }
use partners/failures { PartnerTokenRefused }

/// What a token from a partner says, once its secret checks it.
action partner_member(partner: Partner, token: Jwt) fails PartnerTokenRefused -> JwtClaims {
    return attempt crypto.verify_jwt(token, secret: partner.token_secret, audience: "clinic") {
        invalid_signature: PartnerTokenRefused
        expired: PartnerTokenRefused
        not_yet_valid: PartnerTokenRefused
        malformed: PartnerTokenRefused
        wrong_audience: PartnerTokenRefused
    }
}
```

In the test, the first token is genuine. The others were signed with another
partner's secret, changed after signing, and signed with an Ed25519 key:

```jadpo check project=shared-secret-tokens file=domains/partners/actions/partner_member.test.jadpo migrate=initial
use partners/entities { Partner }
use partners/failures { PartnerTokenRefused }
use partners/actions { add_partner }

test "a partner's token holds only under its own secret" {
    clock: "2026-10-18T09:00:00Z"

    var partner: Partner = add_partner("partner-shared-secret-0123456789abcdef")
    var other_partner: Partner = add_partner("another-partner-secret-0123456789abcdef")
    var genuine: Jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL3BhcnRuZXIuZXhhbXBsZS5jb20iLCJzdWIiOiJtZW1iZXItNDIiLCJhdWQiOiJjbGluaWMiLCJleHAiOjE3OTIzMTc2MDAsImlhdCI6MTc5MjMxMzk0MH0.hQgXwdqilL7b7BMq-GBfhIqitrZS75ZoKmdreJS0ZV8"
    var member_claims: JwtClaims = attempt partner_member(partner, genuine)
    assert member_claims.sub == "member-42"
    assert partner_member(other_partner, genuine) fails PartnerTokenRefused
    var other_secret: Jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL3BhcnRuZXIuZXhhbXBsZS5jb20iLCJzdWIiOiJtZW1iZXItNDIiLCJhdWQiOiJjbGluaWMiLCJleHAiOjE3OTIzMTc2MDAsImlhdCI6MTc5MjMxMzk0MH0.z20GOIzmY72iv-fjsvnt2Q9oZ151MUXUyxQN3QnoVZM"
    assert partner_member(partner, other_secret) fails PartnerTokenRefused
    var altered: Jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL3BhcnRuZXIuZXhhbXBsZS5jb20iLCJzdWIiOiJtZW1iZXItMSIsImF1ZCI6ImNsaW5pYyIsImV4cCI6MTc5MjMxNzYwMCwiaWF0IjoxNzkyMzEzOTQwfQ.hQgXwdqilL7b7BMq-GBfhIqitrZS75ZoKmdreJS0ZV8"
    assert partner_member(partner, altered) fails PartnerTokenRefused
    var signed_with_a_key: Jwt = "eyJhbGciOiJFZERTQSIsImtpZCI6IjIwMjYtMTAiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkLmV4YW1wbGUuY29tIiwic3ViIjoibWVtYmVyLTQyIiwiYXVkIjoiY2xpbmljIiwiZXhwIjoxNzkyMzE3NjAwLCJuYmYiOjE3OTIzMTM5NDAsImlhdCI6MTc5MjMxMzk0MCwianRpIjoiYTFiMmMzIn0.nOqN7320O3T8e_AyF7XNt32jmgjE8VCU7GVHL89ZUeiRcU3gGM3EgiNxVp3_y422De1PZWd2tZ0LuSqdfm6QCg"
    assert partner_member(partner, signed_with_a_key) fails PartnerTokenRefused
}
```

### Keys come only from the call

A token can't bring its own key: a header's `jwk`, `jku`, `x5u` and `x5c` are
never read. A header's `kid` narrows the keys tried to those with that id. With
none, every key is tried. A header with `crit` fails with `invalid_signature`,
and a token inside a token (`cty: JWT`) is `malformed`.

### The signature first

Nothing in the claims is read until a key has verified the signature. Then come
the times, the issuer and the audience, in that order. An ES256 signature with
a high S is accepted, as RFC 7518 allows.

### Times

A token must not have expired (`exp`) or start later than now (`nbf` and
`iat`), with 30 seconds' leeway. One that breaks this fails with `expired` or
`not_yet_valid`. A token with no `exp` is `malformed`, and so is a time that
isn't a whole number of seconds an `Instant` can hold.

Calling `verify_jwt` in a function is `type.clock_context`, since it reads the
clock. In a test it reads the test's fixed clock.

### Issuer and audience

Both are optional, and both compare exactly.

- **`issuer:`** is checked only when you give one.
- **`audience:`** is always checked. A token that names an audience is refused
  unless you name one of them, and a token without one is refused when you do.

### One reading of the JSON

The header and the claims must each be one JSON object that names no member
twice, at any depth. Otherwise the token is `malformed`, so no two readers can
take different values from it.

### Refused tokens

A refused token is an `invalid_value` failure. It is never `unauthenticated` on
its own, so map it to a failure of that kind if that is what your route should
answer.

### Your own claims: `as:`

To read claims of your own, such as a role, pass `as:` with an `Object` your
app declares. Its fields are read as `json.read` reads them, once every other
check has passed.

A claim that is missing, of the wrong kind or breaks a rule is `mismatch`,
which needs a line only when you give `as:`. Its first problem fills a
`problem: DecodeProblem` field. Claims your type doesn't name are ignored,
though an object nested inside one is read strictly. Anything but an `Object`
of your own (`Text`, `JwtClaims`, a list) is `type.mismatch`.

Your type can also have fields for the standard claims: `iss`, `sub` and `jti`
as text, `aud` as a list of text, and `exp`, `nbf` and `iat` as an `Instant`.
So one call gives a token's subject and its own claims. A field declared as
another type (`sub: Int`, `exp: Text`) is `type.mismatch`. One built on the
right type (`sub: MemberId`) keeps its own rules. One without `?` that the
token leaves out is `mismatch` (`required`).

### The token types

**`Jwt`** is a signed token as text: three parts of Base64url without padding,
none empty, and at most 8,192 characters. A token lets whoever holds it in, so
it is a [secret value](#secret-values) and never shown.

**`Jwk`** holds one public key and never a secret. Its parts are `kty`, `crv`,
`x`, `y`, `n`, `e`, `kid` (1 to 256 printable ASCII characters), `alg`, `use`
(`sig`), `key_ops` and `x5c`, each but `kty` optional. Three rules across them
are checked: `parts_of_its_kty` (it has its kind's parts and no other's),
`algorithm_of_its_kty` (an `alg`, where given, is its kind's) and
`a_usable_key`:

- An Ed25519 `x` is 32 bytes as Base64url without padding.
- An RSA modulus is 2,048 to 4,096 bits and odd. A shorter one can be broken,
  and a longer one would make checking slow. The exponent is odd, from 3 to
  2^32 - 1. Neither has extra zeros in front.
- A P-256 point is on the curve, each coordinate 32 bytes in full.

A `Jwk` is shown by its key id, else its `x`, else its `n`.

Members a `Jwk` doesn't know are ignored, since providers add their own:
Microsoft's key set sends `issuer` and `cloud_instance_name`, and Microsoft's
and Auth0's send `x5t`. It is the one standard object that does this. But JSON
with a private or shared key's members (`d`, `p`, `q`, `dp`, `dq`, `qi`, `oth`,
`k`) isn't a `Jwk`, so a key set can't bring a secret into your program. If any
key in a set can't be read, the whole set is `mismatch`.

`key_ops`, which browsers always write, is a `Set<Text>`, or `none` when left
out. A key whose `key_ops` leaves out `"verify"` isn't tried. Each is 1 to 64
printable ASCII characters, and one named twice makes the JSON not a `Jwk`.

`x5c` holds the key's certificates, as Base64 of their DER. You read one with
`encoding.from_base64` and `crypto.read_certificate`. A key with certificates
is tried only when its first certificate holds the same public key. Nothing
checks who issued the certificates, so `x5c` doesn't make a key trusted.

**`JwtClaims`** holds the seven standard claims by their own names. `aud` is a
list, `exp` is always there, and each text claim is one line of 1 to 1,024
characters. It is sent with those names, with its times as instants, and leaves
out the claims it doesn't have. It takes a column for each claim. It is shown
by its subject, else its issuer, its id or its expiry. For other claims
(`scope`, `email`), use `as:`.

**`OAuthScope`** is one permission an OAuth token carries: 1 to 256 printable
ASCII characters other than a space, `"` and `\`. In a policy, only the scopes
`authentication.jadpo` declares are allowed, written `OAuthScope.notes_read`
([Policy's scopes](09-policy.md#scopes)).

**`OidcClaims`** holds what a sign-in through OpenID Connect needs: the subject
(1 to 255 printable ASCII characters), `name`, `preferred_username`,
`given_name`, `family_name`, `email`, `email_verified`, `phone_number`,
`phone_number_verified` and `picture`. `gender` is left out on purpose ([How
standard types are named, and what is left
out](#how-standard-types-are-named-and-what-is-left-out)), and `birthdate`,
`address`, `locale`, `zoneinfo` and `updated_at` because a sign-in doesn't need
them. JSON naming a claim it doesn't hold isn't an `OidcClaims`. It is shown by
its name, else its email or its subject.

> `crypto.verify_jwt` and `crypto.read_certificate` are built, and tested
> with Google's, Microsoft's and Auth0's key sets and tokens, the standards'
> own examples, and the usual attacks. RS384, RS512, PS256, ES384 and the
> other algorithms aren't built.

## Secret values
<!-- topic: secret-values -->

A secret value is a password, key, token or code that your app receives
and checks, but never sends, logs, stores or shows. It arrives in a
request's `Input`, or through `text.parse` or `json.read`, and the
compiler keeps it from going any further. There are eight types:

| Type | What it holds |
|---|---|
| `Password` | 8 to 256 characters with no control character; any other Unicode and spaces are allowed. 8 is NIST SP 800-63B's minimum. Raise it with `min_length:`; NIST asks for 15 where a password is the only factor |
| `ApiKey` | 1 to 512 printable ASCII characters with no spaces, whatever prefix the provider uses |
| `BearerToken` | RFC 6750's `b64token`, at most 8,192 characters |
| `Jwt` | A JSON Web Token, which `crypto.verify_jwt` checks. Its text is RFC 6750's `b64token`, at most 8,192 characters |
| `TotpSecret` | RFC 4648 Base32 in upper case without padding, in its one spelling, holding 16 to 64 bytes (at least RFC 4226's 128 bits) |
| `SecretText` | 1 to 8,192 characters of anything, line breaks included, so it has room for a PEM key |
| `OneTimeCode` | The code a person types: six to eight ASCII digits (at least RFC 4226's six, at most RFC 6238's eight), a leading zero kept |
| `Matter.SetupCode` | A Matter device's pairing code: its 11- or 21-digit manual code, plain or with spaces or hyphens between its groups and its check digit right, or its QR code's text, `MT:` and Base38 ([Pairing a device](11-integrations.md#pairing-a-device)) |

### Signing up, and recognising a key

Here a password goes no further than its hash, and a partner's API key is
recognised by a fingerprint of it:

```jadpo check project=secret-values
type MemberHandle = Text {
    max_length: 40
}

type ChosenPassword = Password {
    min_length: 15
}

/// What the sign-up form sends: the password arrives, and goes no further
/// than its hash.
type SignUpForm = Input {
    handle: MemberHandle
    chosen_password: ChosenPassword
}

type KeyVerifier = Bytes {}

type Recognised = Bool {}

/// The hash a new member's password is kept as.
action password_to_keep(sign_up: SignUpForm) -> PasswordHash {
    return crypto.hash_password(sign_up.chosen_password)
}

/// What is kept of a partner's API key: its SHA-256, which signs no one
/// in.
function key_verifier(partner_key: ApiKey) -> KeyVerifier {
    return KeyVerifier(hash.sha256(partner_key))
}

/// Whether a key a partner sends is the one it was issued.
function recognised(offered_key: ApiKey, kept_verifier: KeyVerifier) -> Recognised {
    return Recognised(key_verifier(offered_key) == kept_verifier)
}
```

- `chosen_password` is in an `Input`, so it can arrive but can't be sent back.
- `crypto.hash_password` is the one thing that reads the password. The hash is
  what you store.
- `hash.sha256` makes a fingerprint of the API key. To check a key later, hash
  it again and compare.

```jadpo check project=secret-values file=main.test.jadpo
test "a password is kept as its hash" {
    var sign_up: SignUpForm = SignUpForm {
        handle: "ada"
        chosen_password: "correct horse battery staple"
    }
    var kept_hash: PasswordHash = password_to_keep(sign_up)
    assert crypto.verify_password(sign_up.chosen_password, kept_hash) == PasswordCheck.correct
}

test "a partner's key is recognised by its verifier" {
    var kept_verifier: KeyVerifier = key_verifier("example_key_0123456789abcdef")
    assert recognised("example_key_0123456789abcdef", kept_verifier)
    assert not recognised("example_key_0123456789abcdeX", kept_verifier)
}
```

### Where a secret can go

A secret stays on the server. An `Input`, an `Object`, a variable and a
parameter may hold one, because none of them is written out of the program.

Anything written out can't hold one, however deeply it is nested. The compiler
refuses a secret in each of these with `type.secret_exposed`:

- an `Output`, which is every way a route answers: JSON, a list or a page
  of them, a map layer's properties, the raw bytes of `sends:`;
- a failure's `client` or `internal` fields. A failure's fields are
  logged, so this keeps secrets out of the logs too;
- an event, which is kept in the outbox and handed on;
- an email, a message or a prompt;
- a webhook's `reply:`, which goes back to whoever sent the webhook and is
  kept to answer a repeat.

`json.write` can't write one either (`type.mismatch`). A `PasswordHash` has a
rule of its own, `type.password_hash_exposed`, because you do store a hash.

A route answers only with an `Output`, so returning a bare `Password`, a
`List<Password>` or an `Object` holding one is `route.output_not_output`. Nor
does Jadpo repeat one back: a request refused for a bad secret names the field
and the rule ([How failures reach the
client](07-http.md#how-failures-reach-the-client)), and logs, traces and `jadpo
dev` never show a value.

### How a secret arrives

Send a secret in a request's JSON body. A URL ends up in access logs, browser
histories and `Referer` headers, so a secret in a path or a query string is
[`route.secret_outside_body`](../errors/route.secret_outside_body.md).

A header can carry only the secrets sent on every request: a `BearerToken`, a
`Jwt` and an `ApiKey`. A `Password`, a `TotpSecret`, a `SecretText` and a
`OneTimeCode` are typed into a form, so they come in the body. This `GET` would
read a password from its query string:

```jadpo check project=e-secret-query expect=route.secret_outside_body
type LoginAccepted = Bool {}

type SignInForm = Input {
    account_password: Password
}

type SignInAnswer = Output {
    accepted: LoginAccepted
}

action sign_in(login_attempt: SignInForm) -> SignInAnswer {
    return SignInAnswer {
        accepted: LoginAccepted(login_attempt.account_password == "correct horse battery staple")
    }
}

policy {
    actions: {
        sign_in: [Access.public]
    }
}

routes Logins {
    prefix: /logins

    GET / {
        authentication: RouteAuthentication.none
        input: SignInForm
        output: SignInAnswer
        run: sign_in(input)
    }
}
```

```text output
error: `SignInForm.account_password` reads a `Password` from the query string
 --> main.jadpo:28:16
   |
28 |         input: SignInForm
   |                ^^^^^^^^^^ a secret, in the query string
  reason: A URL is written to access logs and proxies' logs, kept in a browser's history and passed on in a `Referer` header, so a `Password` in one is read by people it was never meant for.
  next: Take `SignInForm.account_password` in the JSON body of a `POST`, `PUT` or `PATCH`, in the route's `input:` (agent)
  rule: route.secret_outside_body
  help: https://jadpo.dev/docs/errors/route.secret_outside_body

check failed: 1 error, 1 file
```

### Sending a password to a provider

Calling a provider is the one way a secret leaves the server. An `ApiKey`,
`BearerToken`, `Jwt`, `TotpSecret`, `SecretText` or `OneTimeCode` can be sent
to a provider's operation that takes one. Each was made for a machine to pass
on, and can be replaced.

A `Password` can't. People use the same one on many sites, so a call whose
input holds one, however deep, is
[`type.password_sent_to_provider`](../errors/type.password_sent_to_provider.md).
The same goes for one inside an object given to an `AnyObject`
([Types](11-integrations.md#types)).

A `Matter.SetupCode` lets whoever holds it pair the device and control it,
so it is refused in the same places, as
[`type.setup_code_sent_to_provider`](../errors/type.setup_code_sent_to_provider.md),
and no `decline` allows it.

```jadpo check project=e-password-to-provider-area file=app.jadpo hidden
application {
    connections: {
        directory: {
            package: OldDirectory.v1
            domains: [accounts]
            credential: config.directory_key
            environment: config.directory_environment
        }
    }
}
```

```jadpo check project=e-password-to-provider-area file=config.jadpo hidden
config {
    directory_environment: ProviderEnvironment
    directory_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-password-to-provider-area file=shared/providers/old_directory/v1/package.jadpo hidden
/// The directory the company is moving off.
package OldDirectory.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-password-to-provider-area file=shared/providers/old_directory/v1/provider.jadpo hidden
/// How the old directory is reached.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://directory.example"
        sandbox: "https://sandbox.directory.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=e-password-to-provider-area file=shared/providers/old_directory/v1/types/bind_result.jadpo hidden
/// What the directory says of it.
public type BindResult = Object {
    match_found: Bool
}
```

```jadpo check project=e-password-to-provider-area file=shared/providers/old_directory/v1/resources/sign_ons.jadpo hidden
public resource sign_ons {
    create: {
        method: HttpMethod.post
        path: "/v1/sign_ons"
        input: BindRequest
        output: BindResult
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=e-password-to-provider-area file=shared/providers/old_directory/v1/types/bind_request.jadpo
/// A sign-in to check against the directory.
public type BindRequest = Object {
    user: Text {
        personal: PersonalData.identifying
    }
    account_password: Password {
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=e-password-to-provider-area file=domains/accounts/actions/check_password.jadpo expect=type.password_sent_to_provider
use app { directory }
use shared/providers/old_directory

/// Whether a person's password is the one the old directory has.
action check_password(request: OldDirectory.BindRequest) -> OldDirectory.BindResult {
    return directory.sign_ons.create(request)
}
```

```text output
error: `directory.sign_ons.create` sends a `Password` to a provider
 --> domains/accounts/actions/check_password.jadpo:6:12
  |
6 |     return directory.sign_ons.create(request)
  |            ^^^^^^^^^^^^^^^^^^^^^^^^^ a password, sent out
  reason: `OldDirectory.BindRequest` holds a `Password`. A password goes no further than its hash, because anyone holding one can sign in with it; sent to a provider, it is in the hands of a system you don't run, and of whatever that system logs or keeps.
  next: Send what the provider needs instead, such as a token issued for this, and keep the password's hash here, or write `decline type.password_sent_to_provider: "<why>"` above the action if this is deliberate, which a person then accepts (human)
  rule: type.password_sent_to_provider
  help: https://jadpo.dev/docs/errors/type.password_sent_to_provider

check failed: 1 error, 8 files
```

Sometimes a password really has to go out: to sign in to an LDAP or Active
Directory server, to check it against an old system while people move off it,
or to set a person's first password at an identity provider. Then write
`decline type.password_sent_to_provider: "<why>"` above the action, and a
person accepts it in an [acceptance](18-records-and-manifest.md#acceptances)
(`PolicyChange.password_sent_to_provider_declined`). The decline is listed in
`access.jadpo_record`:

```jadpo check project=e-password-to-provider-signed file=app.jadpo hidden
application {
    connections: {
        directory: {
            package: OldDirectory.v1
            domains: [accounts]
            credential: config.directory_key
            environment: config.directory_environment
        }
    }
}
```

```jadpo check project=e-password-to-provider-signed file=config.jadpo hidden
config {
    directory_environment: ProviderEnvironment
    directory_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-password-to-provider-signed file=shared/providers/old_directory/v1/package.jadpo hidden
/// The directory the company is moving off.
package OldDirectory.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-password-to-provider-signed file=shared/providers/old_directory/v1/provider.jadpo hidden
/// How the old directory is reached.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://directory.example"
        sandbox: "https://sandbox.directory.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=e-password-to-provider-signed file=shared/providers/old_directory/v1/types/bind_result.jadpo hidden
/// What the directory says of it.
public type BindResult = Object {
    match_found: Bool
}
```

```jadpo check project=e-password-to-provider-signed file=shared/providers/old_directory/v1/types/bind_request.jadpo hidden
/// A sign-in to check against the directory.
public type BindRequest = Object {
    user: Text {
        personal: PersonalData.identifying
    }
    account_password: Password {
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=e-password-to-provider-signed file=shared/providers/old_directory/v1/resources/sign_ons.jadpo hidden
public resource sign_ons {
    create: {
        method: HttpMethod.post
        path: "/v1/sign_ons"
        input: BindRequest
        output: BindResult
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=e-password-to-provider-signed file=domains/accounts/actions/check_password.jadpo
use app { directory }
use shared/providers/old_directory

/// Whether a person's password is the one the old directory has.
decline type.password_sent_to_provider: "Binds against the directory we are moving off, until the migration ends"
action check_password(request: OldDirectory.BindRequest) -> OldDirectory.BindResult {
    return directory.sign_ons.create(request)
}
```

The app has to decline, not the package. A package may describe an operation
that takes a `Password`, and `jadpo package check` passes it. The error comes
at your app's call, whether it calls the operation or a public action of the
package that sends the password on. A `decline` in a package's own code does
nothing (`decline.unused`).

The password then goes into that one request and nowhere else. `jadpo calls`
and the development call log show `<redacted Password>`, and a step's
fingerprint leaves it out.

### How a secret is kept

You don't store a secret as it is. Keep something that does the same job:

| Secret | What to keep |
|---|---|
| `Password` | Its `PasswordHash` |
| `ApiKey`, `BearerToken` | Its `hash.sha256`, as [Identity](08-identity.md#api-tokens) does |
| `Jwt` | Nothing. It is checked when it arrives |
| `OneTimeCode` | The time it was used |
| `TotpSecret`, `SecretText` | The value itself, in a field of its own. Jadpo encrypts it with the app's `field_encryption_key:`, whether or not you write `encrypted: true` ([Encrypted fields](15-personal-data.md#encrypted-fields)). Inside another value it is refused |
| A key type | The same ([A key is never a value](#a-key-is-never-a-value)) |

Any other secret in an entity is `type.secret_exposed`, and the error says what
to keep instead:

```jadpo check project=e-password-stored expect=type.secret_exposed
type MemberHandle = Text {
    max_length: 40
}

entity Member {
    id: Uuid
    handle: MemberHandle {
        unique: true
    }
    chosen_password: Password
}
```

```text output
error: `Member.chosen_password` keeps a `Password`
 --> main.jadpo:10:22
   |
10 |     chosen_password: Password
   |                      ^^^^^^^^ a secret, stored
  reason: A `Password` is never stored as itself, so a copy of the database holds none. A password is hashed with `crypto.hash_password` and checked with `crypto.verify_password`.
  next: Store `crypto.hash_password(...)` of it in a `PasswordHash` field in `chosen_password`'s place (agent)
  rule: type.secret_exposed
  help: https://jadpo.dev/docs/errors/type.secret_exposed

check failed: 1 error, 1 file
```

### What may read a secret

Only the operation made for a secret reads it:

- `crypto.hash_password` and `crypto.verify_password` take a `Password`.
- `crypto.verify_jwt` takes a `Jwt`, and its `secret:` a `SecretText`.
- `crypto.verify_totp` takes a `OneTimeCode` and a `TotpSecret`.
- `hash.sha256` takes an `ApiKey` or a `BearerToken`. It never takes a
  `Password`, whose only hash is Argon2id's, nor a `OneTimeCode`, since
  the digest of a six-digit code is found in a million tries.

Everything else is `type.secret_exposed`:

- any other operation, including one on a collection of secrets, such as
  `text.join`;
- any operator but `==` and `!=`, so you can't sort by a secret;
- `text.from` and `text.format`;
- building any type except one built on the same secret.

Building a type that is built on it is allowed, as in
`StaffPassword(password)`.

### Comparing secrets

Comparing secrets with `==` or `!=` always looks at every byte. The time it
takes depends only on the two lengths, so an attacker can't learn where two
values differ. [Identity](08-identity.md#api-tokens) compares its tokens the
same way.

A secret equals the same text wherever they meet, however deep inside a list, a
set, a map, an object or an enum's data (`[p] == ["hunter2hunter2"]`). Sets and
maps can hold secrets. They compare every byte too, and `set.contains` finds a
secret by its text.

### Reports show a secret redacted

Wherever Jadpo shows a value, a secret appears as `<redacted Password>`, naming
its type. That covers failed tests, `jadpo test --json`, failures, faults and
`jadpo watch`.

A failed test still says which field differs:

```jadpo check project=secret-redacted
type CustomerName = Text {
    max_length: 100
}

type CustomerLogin = Object {
    name: CustomerName
    chosen_password: Password
}

/// A customer, signing in with the password they typed.
function login(name: CustomerName, typed_password: Password) -> CustomerLogin {
    return CustomerLogin {
        name: name
        chosen_password: typed_password
    }
}
```

```jadpo check project=secret-redacted file=main.test.jadpo expect=test.assertion_failed
test "a login holds the password the customer typed" {
    var typed_password: Password = "made up for this test"
    assert login("Sam", typed_password) == CustomerLogin {
        name: "Sam"
        chosen_password: "another made up one"
    }
}
```

```text output
FAIL  a login holds the password the customer typed
 --> main.test.jadpo:3

  assert login("Sam", typed_password) == CustomerLogin { ...
         |            |                  |
         |            |                  CustomerLogin { name: "Sam", chosen_password: <redacted Password> }
         |            <redacted Password>
         CustomerLogin { name: "Sam", chosen_password: <redacted Password> }

  expected: CustomerLogin { name: "Sam", chosen_password: <redacted Password> }
  actual: CustomerLogin { name: "Sam", chosen_password: <redacted Password> }
  diff: ~ chosen_password: expected <redacted Password>, actual <redacted Password>

  rule: test.assertion_failed
  rerun: jadpo test main.test.jadpo:3 --seed 1

test failed: 1 failed, 1 pure test
```

### A setting that holds a secret

A setting of a secret type follows its `secret:` flag
([Secrets](10-configuration-and-time.md#secrets)). With `secret: true`, only
the places Jadpo owns can use it. Without it, your code gets it as a secret
value, and every rule above applies.

### Recordings for replay

A recording of a request, kept so you can replay it ([What the graph and
production evidence
add](17-debugging-and-review.md#what-the-graph-and-production-evidence-add)),
holds none of the credentials Jadpo makes: a session, an API token, a service
key or a CSRF token. A replay makes new ones. Your program's own
[`random`](#randomness) values replay as they were.

The random part of `crypto.encrypt` isn't kept either, so a replay never
repeats one a real run used. A password's salt isn't secret and is kept, so a
replayed `hash_password` gives the same hash.

### OpenAPI

OpenAPI marks a secret as a `writeOnly` string, and a `Password` with `format:
password` as well, so generated clients hide it as it is typed.

## Security records
<!-- topic: security-records -->

These are the types for what security code keeps and checks: digests,
signatures and sealed values, a password policy, passkeys and
certificates.

Here is a digest. Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=security-first
test "a digest is written as its Base64" {
    var abc_digest: Hash = Hash(hash.sha256("abc"))
    assert text.from(abc_digest) == "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
}
```

`hash.sha256` gives the digest as `Bytes`, and `Hash(...)` makes it a type of
its own. `text.from` writes it as Base64. `Hash`, `hash.` and `text.` are built
in.

### `Hash`, `Hmac` and `EncryptedValue`

These hold what `hash.sha256`, `crypto.hmac` and `crypto.encrypt` give. With a
type for each, you can't pass a digest where a signature goes. Here a clinic
uses all three:

It keeps a digest of a partner's API key, signs the webhooks it sends, and
encrypts each referral letter for its own record:

```jadpo check project=security-records file=config.jadpo
config {
    letters_key: EncryptionKey
    outbound_webhook_secret: SigningKey
}
```

```jadpo check project=security-records
type ReferralText = Text {
    max_length: 4000
}

type ReferralId = Text {}

type PartnerKeyDigest = Hash {}

type OutboundSignature = Hmac {}

type KeyRecognised = Bool {}

type ReferralUnreadable = Failure {
    kind: FailureKind.invalid_value
}

/// What is kept of a partner's API key: its SHA-256, which signs no one
/// in.
function partner_key_digest(partner_key: ApiKey) -> PartnerKeyDigest {
    return PartnerKeyDigest(hash.sha256(partner_key))
}

/// Whether a key a partner sends is the one it was issued; the digests
/// compare in constant time.
function partner_key_recognised(
    offered_key: ApiKey,
    kept_digest: PartnerKeyDigest
) -> KeyRecognised {
    return KeyRecognised(partner_key_digest(offered_key) == kept_digest)
}

/// The signature on a webhook the clinic sends.
function outbound_signature(outgoing_body: ReferralText) -> OutboundSignature {
    return OutboundSignature(crypto.hmac(outgoing_body, key: config.outbound_webhook_secret))
}

/// A referral letter sealed to its own record, which may be stored and
/// sent as it is.
action sealed_referral(referral_letter: ReferralText, referral: ReferralId) -> EncryptedValue {
    return EncryptedValue(
        crypto.encrypt(referral_letter, key: config.letters_key, context: referral)
    )
}

/// A sealed referral's text, for its own record only.
function opened_referral(
    kept_letter: EncryptedValue,
    referral: ReferralId
) fails ReferralUnreadable -> ReferralText {
    var letter_bytes: Bytes = attempt crypto.decrypt(
        kept_letter,
        key: config.letters_key,
        context: referral
    ) {
        unreadable: ReferralUnreadable
    }
    var letter_text: Text = attempt encoding.from_utf8(letter_bytes) {
        malformed: ReferralUnreadable
    }
    return attempt ReferralText(letter_text) {
        max_length: ReferralUnreadable
    }
}
```

The digest of `abc` is FIPS 180-4's own example:

```jadpo check project=security-records file=main.test.jadpo
test "a partner's key is recognised by its digest" {
    var kept_digest: PartnerKeyDigest = partner_key_digest("example_key_0123456789abcdef")
    assert partner_key_recognised("example_key_0123456789abcdef", kept_digest)
    assert not partner_key_recognised("example_key_0123456789abcdeX", kept_digest)
    assert text.from(partner_key_digest("abc")) == "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
}

test "a sealed referral opens only for its own record" {
    var kept_letter: EncryptedValue = sealed_referral("Please see Ms Okafor.", "referral-7")
    var read_back: ReferralText = attempt opened_referral(kept_letter, "referral-7")
    assert read_back == "Please see Ms Okafor."
    assert opened_referral(kept_letter, "referral-8") fails ReferralUnreadable
}
```

| Type | What it accepts |
|---|---|
| `Hash` | 32 bytes, a SHA-256 digest |
| `Hmac` | 32 bytes, an HMAC-SHA-256 tag |
| `EncryptedValue` | What `crypto.encrypt` writes: its version and algorithm, then at least enough bytes for the rest, 46 in all. Only `crypto.decrypt`, with the key, says whether it opens |

Building each from its own operation needs no `attempt`, as in
`Hash(hash.sha256(x))`. Any other bytes need one, and bytes that don't fit
break `format`. An `EncryptedValue` is safe to store and send, and
`crypto.decrypt` takes it as it is.

Each is written as padded Base64, in text, in JSON and for people, as any
`Bytes` value is sent. So changing a field from `Bytes {}` to `Hash` changes
nothing for your clients. For hexadecimal, use `encoding.to_hex`. Each is
stored as `bytea` and has no order.

Comparing any two `Bytes` values looks at every byte, so comparing a signature
you received with the one you expect gives nothing away.

### `PasswordPolicy`

A `PasswordPolicy` holds the rules your app sets for a password. They follow
NIST SP 800-63B, which advises against rules about which characters to use,
expiry dates and hints, so it has none of those.

| Part | What it holds |
|---|---|
| `min_length` | The fewest characters, from 8 to 256. NIST asks for 15 where a password is the only factor |
| `max_length` | The most, from 64 to 256, and never below `min_length` |
| `check_breached` | Whether your app checks a new password against a list of breached ones, as NIST requires. Jadpo has no such list, so your app does the check |

It is sent as an object, stored in a column for each part, and shown as its
lengths, `15–64`.

### `WebAuthnCredential`

A `WebAuthnCredential` is a passkey as the server keeps it
([Passkeys](08-identity.md#passkeys)). It never holds a fingerprint or a face.

| Part | What it holds |
|---|---|
| `credential_id` | Its ID, 1 to 1,023 bytes |
| `public_key` | Its public key, as a COSE_Key (RFC 9052 §7) in CBOR, 1 to 2,048 bytes |
| `sign_count` | How many times it has signed, 0 to 4,294,967,295 |
| `transports` | How a browser can reach it: `usb`, `nfc`, `ble`, `internal` or `hybrid` |
| `backup_eligible` | Whether it may be backed up or synced |
| `backed_up` | Whether it is |
| `name` | The person's name for it, one line |
| `registered_at`, `last_used_at` | When it was registered, and last used (`none` until then) |

It is sent with those names, its bytes as Base64. It is stored in a column for
each part, and shown by its name.

Two things it doesn't keep are the same for every passkey Jadpo registers: the
person is always verified, and attestation, a statement of who made the device,
is never requested.

### `Certificate`

A `Certificate` is an X.509 certificate, read from its PEM text. Use it to read
a certificate a partner sends, recognise it by its fingerprint and check its
dates.

| Part | What it holds |
|---|---|
| `subject`, `issuer` | Who it is for and who issued it, each a full name such as `CN=lab.example,O=Lab,C=GB`. There is no separate common name |
| `serial_number` | Its number, in hexadecimal |
| `not_before`, `not_after` | The first and last instants it is valid at |
| `fingerprint` | The SHA-256 of the certificate, as a `Hash` |
| `der` | The certificate's bytes, to pass on |

Jadpo reads the parts and never checks the certificate's signature, who issued
it, its extensions or whether it was revoked. A certificate isn't secret. A
key's PEM isn't a certificate, and reading one is `malformed`.

Here a clinic reads the certificate its lab signs results with, checks it is
the one it expects, and checks its dates:

```jadpo check project=certificates
type PartnerPem = Text {
    max_length: 100000
}

type CertificateRefused = Failure {
    kind: FailureKind.invalid_value
}

type CheckedAt = Instant {}

type CertificateHolds = Bool {}

/// The certificate a partner sent, read from its PEM.
function partner_certificate(sent_pem: PartnerPem) fails CertificateRefused -> Certificate {
    return attempt text.parse(sent_pem, as: Certificate) {
        malformed: CertificateRefused
    }
}

/// Whether a certificate is the one pinned for the partner: its SHA-256
/// fingerprint, compared in constant time.
function is_pinned(presented: Certificate, pinned_fingerprint: Hash) -> CertificateHolds {
    return CertificateHolds(presented.fingerprint == pinned_fingerprint)
}

/// Whether a certificate is in date: its first and last instants are both
/// included.
function in_date(presented: Certificate, checked_at: CheckedAt) -> CertificateHolds {
    return CertificateHolds(
        presented.not_before <= checked_at and checked_at <= presented.not_after
    )
}
```

| Line | What it does |
|---|---|
| `return attempt text.parse(sent_pem, as: Certificate) {` | Reads the PEM. Anything that isn't one certificate is `malformed` |
| `return CertificateHolds(presented.fingerprint == pinned_fingerprint)` | Compares the fingerprint with the one the clinic keeps |
| `presented.not_before <= checked_at and checked_at <= presented.not_after` | Checks the dates, both ends included |

```jadpo check project=certificates file=main.test.jadpo
test "a partner's certificate is read, pinned and dated" {
    var lab_certificate: Certificate = attempt partner_certificate(
        "-----BEGIN CERTIFICATE-----\nMIIBljCCAUigAwIBAgIIHy49TFtqeYgwBQYDK2VwMEgxCzAJBgNVBAYTAkdCMRww\nGgYDVQQKDBNKYWRwbyBUZXN0LCBTaWduaW5nMRswGQYDVQQDDBJqYWRwby10ZXN0\nLmV4YW1wbGUwHhcNMjYxMDAxMDAwMDAwWhcNMzYxMDAxMDAwMDAwWjBIMQswCQYD\nVQQGEwJHQjEcMBoGA1UECgwTSmFkcG8gVGVzdCwgU2lnbmluZzEbMBkGA1UEAwwS\namFkcG8tdGVzdC5leGFtcGxlMCowBQYDK2VwAyEAAJyTOxfkgCmTOYhl/AXEMRpT\n07QqDzpBZIRCSESxhYejUDBOMB0GA1UdDgQWBBTH4Arltue6aEupl+oqXRoIZos6\nLTAfBgNVHSMEGDAWgBTH4Arltue6aEupl+oqXRoIZos6LTAMBgNVHRMBAf8EAjAA\nMAUGAytlcANBAHkV9ilHQ5TVpSZyPobRcjo9bERYbugOAsKXD4ZJjCRPqpyK+aDc\n+FxV2FFnXI2UQxnYsieWNSclooiCSIuDmwA=\n-----END CERTIFICATE-----\n"
    )
    assert lab_certificate.subject == "CN=jadpo-test.example,O=Jadpo Test\\, Signing,C=GB"
    assert lab_certificate.issuer == lab_certificate.subject
    assert lab_certificate.serial_number == "1f2e3d4c5b6a7988"
    var pinned: Hash = lab_certificate.fingerprint
    assert text.from(pinned) == "18Ma3EAjFJeXynaXWJODAHbnCHr90gDsttEzYJqXWg0="
    assert is_pinned(lab_certificate, pinned)
    assert in_date(lab_certificate, "2026-10-18T09:00:00Z")
    assert in_date(lab_certificate, "2036-10-01T00:00:00Z")
    assert not in_date(lab_certificate, "2036-10-01T00:00:01Z")
    assert partner_certificate(
        "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAGb9ECWmEzf6FQbrBZ9w7lshQhqowtrbLDFw4rXAxZuE=\n-----END PUBLIC KEY-----\n"
    ) fails CertificateRefused
}
```

You can't build a certificate from parts of your own, since nobody would have
signed them. Nothing can change a part later either, because [values never
change](02-values-and-types.md#values-never-change):

```jadpo check project=e-certificate-made-up expect=type.constructor_input
type CertificateDer = Bytes {}

type IssuedAt = Instant {}

/// A certificate made up in code, its parts chosen rather than signed.
function made_up(
    chosen_der: CertificateDer,
    chosen_digest: Hash,
    issued_at: IssuedAt
) -> Certificate {
    return Certificate {
        subject: "CN=bank.example"
        issuer: "CN=Trusted Root"
        serial_number: "01"
        not_before: issued_at
        not_after: issued_at
        fingerprint: chosen_digest
        der: chosen_der
    }
}
```

```text output
error: `Certificate` isn't built from its parts
 --> main.jadpo:11:12
   |
11 |     return Certificate {
   |            ^^^^^^^^^^^ parts set in code
  reason: A `Certificate`'s subject, issuer, serial number, validity and fingerprint are read from the DER its issuer signed, so code reads them and never sets them.
  next: Read the `Certificate` from its PEM with `text.parse(..., as: Certificate)`, or from JSON with `json.read` (agent)
  rule: type.constructor_input
  help: https://jadpo.dev/docs/errors/type.constructor_input

check failed: 1 error, 1 file
```

#### How a certificate is read

- **Its text and its JSON are its PEM:** one `CERTIFICATE` block, its Base64 in
  lines of 64 characters, each line ending in a line feed. It can also be read
  with a carriage return and a line feed throughout, and the last line's ending
  is optional. Text before or after the block, headers, white space, a second
  block or any other label is `malformed`. It is stored in a column for each
  part.
- **The bytes must be strict DER,** at most 64 KiB, whether they are in a PEM
  or given to `crypto.read_certificate`. Every length and number is in its
  shortest form, every time in RFC 5280's form, and nothing follows the
  certificate. The algorithm named outside the signed part must be the one
  inside.
- **The serial number** is positive and at most 20 bytes, sign included, or the
  certificate is `malformed`. It is written in lowercase hexadecimal with no
  separators: `8210cfb0d240e3594463e0bb63828b00`.
- **Names are written as RFC 4514 writes them:** the last part first, joined by
  `,`, or by `+` within one part. Nine kinds go by their short names (`CN`,
  `L`, `ST`, `O`, `OU`, `C`, `STREET`, `DC`, `UID`), and any other by its
  dotted number. Control characters are escaped, so a name shows on one line. A
  value of a kind that isn't ordinary text is written as `#` and its
  hexadecimal. Text that isn't valid for its kind makes the certificate
  `malformed`.
- **A certificate with no expiry** is written with the time `99991231235959Z`,
  which reads as the latest instant Jadpo holds. One whose last instant is
  before its first can be read, and is never valid.
- **It is shown by its subject,** or by its serial number when the subject is
  empty. It has no order, and `==` compares every part.

## Randomness
<!-- topic: randomness -->

`random` gives your app random tokens, codes, whole numbers, shuffles and
samples. They are safe for security: they come from the operating system's
secure generator. In a test they are the same on every run, so a test can name
the values it expects.

Call it only in actions, tests and fixtures. A function always gives the same
result for the same arguments, so calling `random` in one is
`type.random_context`.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `random.token()` | `Text`, 32 random bytes as Base64url, 43 characters: for links and keys a person never types | | none |
| `random.code(length)` | `Text` of `length` characters from Crockford's Base32 (digits and capitals without `I`, `L`, `O`, `U`): booking and order references a person reads out; `length` 4 to 32 | | none |
| `random.integer(min, max)` | `Int`, uniformly from `min` to `max`, both included; `min` at most `max` | | none |
| `random.shuffle(items)` | `List<T>`, the items in random order | | none |
| `random.sample(items, count)` | `List<T>`, `count` items from different positions, in random order; all of them when `count` is larger | | none |

### References, dice and prize draws

Here are all five operations at work in a shop, a board game, a quiz and a
prize draw:

```jadpo check project=randomness
type OrderReference = Text {}

type CancelToken = Text {}

type DiceRoll = Int {
    min: 1
    max: 6
}

type Entrant = Text {
    max_length: 40
}

type WinnerCount = Int {
    min: 0
    max: 10
}

/// An order's reference, which a customer reads out on the phone.
action new_order_reference() -> OrderReference {
    return OrderReference(random.code(8))
}

/// The token in a booking's cancel link, which no one types.
action new_cancel_token() -> CancelToken {
    return CancelToken(random.token())
}

/// A die's throw in a board game.
action throw_die() -> DiceRoll {
    return DiceRoll(random.integer(1, 6))
}

/// The order a quiz asks its rounds in.
action round_order(quiz_rounds: List<Entrant>) -> List<Entrant> {
    return random.shuffle(quiz_rounds)
}

/// A prize draw's winners, each entrant at most once.
action prize_winners(entrants: List<Entrant>, count: WinnerCount) -> List<Entrant> {
    return random.sample(entrants, count)
}
```

| Line | What it does |
|---|---|
| `return OrderReference(random.code(8))` | 8 characters that are easy to read out: no `I`, `L`, `O` or `U` |
| `return CancelToken(random.token())` | A long token for a link nobody types |
| `return DiceRoll(random.integer(1, 6))` | A whole number from 1 to 6, both included. It always fits `DiceRoll`, so it needs no `attempt` |
| `return random.shuffle(quiz_rounds)` | The same items in a random order |
| `return random.sample(entrants, count)` | That many different entrants, or all of them when there are fewer |

```jadpo check project=randomness file=main.test.jadpo
test "an order's reference is the same on every run" {
    var reference: OrderReference = new_order_reference()
    assert reference == "QHSF1J29"
    assert text.length(new_cancel_token()) == 43
}

test "a prize draw picks different entrants" {
    var winners: List<Entrant> = prize_winners(["Ada", "Grace", "Alan", "Edsger"], 2)
    assert winners == ["Alan", "Edsger"]
    assert list.count(round_order(["Ada", "Grace", "Alan"])) == 3
}
```

### Every value is as likely as every other

No token, code, number, order or sample is more likely than another. A sample
takes different positions, so an item listed twice can be picked twice.

### Where the random bytes come from

On a native server the values come from the operating system's generator, and
on Cloudflare Workers from the Web Crypto API. If neither is available, the
call is a fault (`internal_fault`), never a weaker value.

### The same values on every test run

Each test has a seed of its own, made from the test's own name and file and not
from the run. So a test gets the same values every time, in whatever order
tests run. `--seed` changes only the order.

### Replaying a recorded run

A recording of a request keeps the random values it drew, so a replay makes the
same tokens, codes and shuffles ([What the graph and production evidence
add](17-debugging-and-review.md#what-the-graph-and-production-evidence-add)).
The ones Jadpo makes credentials from aren't kept ([Recordings for
replay](#recordings-for-replay)). `jadpo replay` gives them back to a
production request you replay ([Replaying a production
request](17-debugging-and-review.md#replaying-a-production-request)).

### What the checker proves

The compiler knows the limits of `random.integer` from its arguments, so
building a type that allows them needs no `attempt`. It doesn't compare the
two: `min` above `max` is a defect while running. `random.code`'s `length` must
be from 4 to 32, and `random.sample`'s `count` can't be negative.

## Encodings
<!-- topic: encodings -->

The `encoding` operations turn bytes into text and back. You call each as
`encoding.<name>`:

- **Base64 and Base64url** for bytes sent as text, such as an attachment.
- **Hexadecimal** for digests.
- **UTF-8** for text as bytes.
- **Percent-encoding** for a part of a link.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `to_base64(bytes)` | `Text`, standard alphabet, padded | | `translate(encode(x, 'base64'), E'\n', '')` |
| `from_base64(text)` | `Bytes` | `malformed` | none |
| `to_base64url(bytes)` | `Text`, URL alphabet, unpadded, as [Sign-in and identity](08-identity.md)'s signed parts are | | `rtrim(translate(encode(x, 'base64'), E'+/\n', '-_'), '=')` |
| `from_base64url(text)` | `Bytes`; padding refused | `malformed` | none |
| `to_hex(bytes)` | `Text`, lowercase | | `encode(x, 'hex')` |
| `from_hex(text)` | `Bytes`; either case | `malformed` | none |
| `to_utf8(text)` | `Bytes` | | `convert_to(x, 'UTF8')` |
| `from_utf8(bytes)` | `Text`; invalid UTF-8 refused, never replaced | `malformed` | none |
| `to_url_component(text)` | `Text` with everything but RFC 3986's unreserved characters percent-encoded as UTF-8 | | none |

Writing never fails. Reading fails with `malformed`, so it always needs an
`attempt`.

### Photos, attachments and links

Here a bakery makes keys for its photos, reads attachments and builds links:

```jadpo check project=hashing-encodings
type PhotoBytes = Bytes {
    max_length: 5000000
}

type PhotoKey = Text {}

type ShareCode = Text {}

type SentAttachment = Text {
    max_length: 7000000
}

type RecipeTitle = Text {
    max_length: 100
}

type LinkPart = Text {}

type AttachmentUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type AttachmentTooLarge = Failure {
    kind: FailureKind.invalid_value
}

/// A photo's content key: the same bytes always give the same 64
/// lowercase hexadecimal digits.
function photo_key(photo: PhotoBytes) -> PhotoKey {
    return PhotoKey(encoding.to_hex(hash.sha256(photo)))
}

/// A short code for a recipe, from its title's UTF-8, safe in a URL.
function share_code(title: RecipeTitle) -> ShareCode {
    return ShareCode(encoding.to_base64url(hash.sha256(title)))
}

/// An attachment a client sends as Base64 text, as its bytes.
function attachment(
    sent: SentAttachment
) fails AttachmentUnreadable, AttachmentTooLarge -> PhotoBytes {
    var sent_bytes: Bytes = attempt encoding.from_base64(sent) {
        malformed: AttachmentUnreadable
    }
    return attempt PhotoBytes(sent_bytes) {
        max_length: AttachmentTooLarge
    }
}

/// A photo sent back as Base64 text.
function sent_photo(photo: PhotoBytes) -> LinkPart {
    return LinkPart(encoding.to_base64(photo))
}

/// A photo's key read back as its 32 bytes, in either case.
function key_bytes(key: PhotoKey) fails AttachmentUnreadable, AttachmentTooLarge -> PhotoBytes {
    var sent_bytes: Bytes = attempt encoding.from_hex(key) {
        malformed: AttachmentUnreadable
    }
    return attempt PhotoBytes(sent_bytes) {
        max_length: AttachmentTooLarge
    }
}

/// A share code read back as the digest it was written from.
function code_digest(code: ShareCode) fails AttachmentUnreadable, AttachmentTooLarge -> PhotoBytes {
    var sent_bytes: Bytes = attempt encoding.from_base64url(code) {
        malformed: AttachmentUnreadable
    }
    return attempt PhotoBytes(sent_bytes) {
        max_length: AttachmentTooLarge
    }
}

/// A title through its UTF-8 bytes and back; bytes that aren't UTF-8 are
/// refused, never replaced.
function title_again(title: RecipeTitle) fails AttachmentUnreadable -> LinkPart {
    var title_back: Text = attempt encoding.from_utf8(encoding.to_utf8(title)) {
        malformed: AttachmentUnreadable
    }
    return LinkPart(title_back)
}

/// A title as it goes in a link a sign-in email carries.
function link_part(title: RecipeTitle) -> LinkPart {
    return LinkPart(encoding.to_url_component(title))
}
```

| Line | What it does |
|---|---|
| `return PhotoKey(encoding.to_hex(hash.sha256(photo)))` | Hashes the photo, then writes the digest as 64 hexadecimal digits |
| `return ShareCode(encoding.to_base64url(hash.sha256(title)))` | Hashes text, and writes the digest in characters that are safe in a URL |
| `var sent_bytes: Bytes = attempt encoding.from_base64(sent) {` | Reads Base64 a client sent, which might not be valid |
| `return attempt PhotoBytes(sent_bytes) {` | Checks the size, as the type's `max_length` |
| `return LinkPart(encoding.to_url_component(title))` | Makes text safe to put in a link |

The tests use published values, from FIPS 180-4 and RFC 4648:

```jadpo check project=hashing-encodings file=main.test.jadpo
test "hashing and the encodings give what the page says" {
    var abc_photo: PhotoBytes = attempt attachment("YWJj")
    assert photo_key(
        abc_photo
    ) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    assert sent_photo(abc_photo) == "YWJj"
    var f: PhotoBytes = attempt attachment("Zg==")
    assert sent_photo(f) == "Zg=="
    var fo: PhotoBytes = attempt attachment("Zm8=")
    assert sent_photo(fo) == "Zm8="
    assert attachment("Zg") fails AttachmentUnreadable
    assert attachment("Zm9v YmFy") fails AttachmentUnreadable
    var key: PhotoBytes = attempt key_bytes(
        "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
    )
    assert sent_photo(key) == "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
    assert key_bytes("ba78z6") fails AttachmentUnreadable
    assert share_code("Rye loaf") == "_Hbznn1YqQK2jbbPF34hJmf_7AY2WLJKH4ZE68W-z_I"
    var code_bytes: PhotoBytes = attempt code_digest("_Hbznn1YqQK2jbbPF34hJmf_7AY2WLJKH4ZE68W-z_I")
    assert sent_photo(code_bytes) == "/Hbznn1YqQK2jbbPF34hJmf/7AY2WLJKH4ZE68W+z/I="
    assert code_digest("_Hbznn1YqQK2jbbPF34hJmf_7AY2WLJKH4ZE68W-z_I=") fails AttachmentUnreadable
    var title_back: LinkPart = attempt title_again("Crème brûlée")
    assert title_back == "Crème brûlée"
    assert link_part("Crème brûlée & rye") == "Cr%C3%A8me%20br%C3%BBl%C3%A9e%20%26%20rye"
}
```

### `malformed`

`malformed` is the only way reading can fail. The compiler can't rule it out,
so only an `attempt` handles it.

### One text for each value

Reading accepts only the form that writing gives, so no two texts read as the
same bytes:

- `from_base64` takes standard Base64 with its padding, and `from_base64url`
  takes Base64url without. Both refuse white space, the other alphabet's
  characters, and stray bits at the end.
- `from_hex` takes an even number of digits in either case, though `to_hex`
  writes lowercase. `to_url_component` writes its escapes in capitals.
- `Bytes` in a request or in `json.read` is read the same way as `from_base64`,
  so Base64 without its padding breaks `format`.

### Links

Use `to_url_component` for a link your code builds, such as one in a sign-in
email. There is no `from_url_component`, because Jadpo decodes paths and query
strings before your code sees them ([Paths and
placeholders](07-http.md#paths-and-placeholders)).

### No base32 and no compression

There is no base32 operation and no compression. gzip is read only by the file
readers, with `max_unpacked_size:` ([Data
formats](#data-formats-json-csv-tsv-and-json-lines)).

## Data formats: JSON, CSV, TSV and JSON Lines
<!-- topic: data-formats-json-csv-tsv-and-json-lines -->

Use these to import a spreadsheet, export a price list, or read and write JSON.
Each turns data into your app's types and back:

| Namespace | Use it for |
|---|---|
| `csv` | Spreadsheets, and files of rows with single values |
| `tsv` | The same, with tabs between cells |
| `json_lines` | Files of rows that hold lists or objects, one JSON value on each line |
| `json` | One JSON document in memory, or one large JSON list in a file ([`json`](#json)) |

They only turn bytes into values and back. A store moves the bytes, with
`store.read` and `store.put` ([Files](16-built-in-services.md#files)).

### Reading and writing a file's rows

A file is read or written as a [batch](12-jobs-and-events.md#batches):
background work that goes through many items and keeps its progress. You can't
loop over a file's rows or read a whole file into a list. How a batch runs,
resumes and reports problems is on that page. The parts you write are:

- **The call,** in an action. It gives a `BatchRun` at once, and the work
  starts after the action commits. If the action rolls back, it never starts.
- **`key:`** makes a repeated call return the same run and not start another.
- **`each:`** is an inline function ([Passing
  functions](03-logic.md#passing-functions)). When reading, it calls one action
  for each row. When writing, it gives the row for each item.
- **`finished:`** is called at the end, with an `ImportSummary` after a read or
  an `ExportSummary` after a write, which holds the stored `File` ([Other
  built-in types](02-values-and-types.md#other-built-in-types)).
- **To write,** you also give the store, the file's `name:`, and `from:`, where
  the items come from. That is a named query that returns a `Page`
  ([Pages](06-reads-and-writes.md#pages)), or a provider's list operation
  ([Calling](11-integrations.md#calling)).

`each:` and `finished:` may use values from the action around them. Those are
saved with the run, so they must be values that can be stored.

### `csv`

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `csv.read(file, as:, each:, finished:, key:, max_unpacked_size:, encoding:)` | `BatchRun`: each row of a stored `File` decoded as an `Input` of `as:` and handed to `each:`; `finished:` receives an `ImportSummary`; a gzip file unpacked up to `max_unpacked_size:`; a file with no byte-order mark read in the `TextEncoding` `encoding:` gives, else UTF-8 | Never as a call: a row that can't be decoded, or whose action fails, is a `RowProblem` and the rest carry on; a file-level fault (a missing required column, an unterminated quote named by the line where it opened, bytes that aren't text in the file's encoding) stops the run | none |
| `csv.write(store, name:, format:, from:, each:, finished:, key:)` | `BatchRun`: each item of `from:` turned into an `Output` row by `each:` and written to `name:` in `store`; `format:` a `CsvFormat`, required; `finished:` receives an `ExportSummary` | Never as a call: an item whose action fails is a `RowProblem` | none |

#### Writing a spreadsheet

Here a bakery writes its price list for a spreadsheet. The file goes into a
store, here a folder on disk:

```jadpo check project=csv-export file=app.jadpo
application {
    connections: {
        price_lists: {
            driver: Driver.disk
            path: "/var/lib/bakery/price-lists"
        }
    }
}
```

```jadpo check project=csv-export file=domains/bakery/types/loaf_code.jadpo hidden
/// A loaf's code on the bakery's lists.
type LoafCode = Text {
    min_length: 1
    max_length: 20
}
```

```jadpo check project=csv-export file=domains/bakery/types/loaf_price.jadpo hidden
/// What a loaf costs.
type LoafPrice = Decimal {
    scale: 2
    min: 0.00
}
```

```jadpo check project=csv-export file=domains/bakery/types/loaf_page.jadpo hidden
/// Where a walk over the loaves has got to.
type LoafPage = Input {
    page_size: PageSize {
        default: 100
    }
    after: PageCursor {
        optional: true
    }
}
```

A row you write is an `Output`. `column:` gives a column a name that isn't the
field's:

```jadpo check project=csv-export file=domains/bakery/types/price_line.jadpo
use bakery/types { LoafCode, LoafPrice }

/// One line of the price list a spreadsheet reads.
type PriceLine = Output {
    code: LoafCode {
        column: "Loaf code"
    }
    price: LoafPrice {
        column: "Price"
    }
}
```

```jadpo check project=csv-export file=domains/bakery/entities/loaf.jadpo hidden
use bakery/types { LoafCode, LoafPrice }

/// A loaf the bakery sells.
entity Loaf {
    id: Uuid
    code: LoafCode
    price: LoafPrice

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-export file=domains/bakery/entities/price_list.jadpo hidden
/// A price list written for the shop, and how writing it went.
entity PriceList {
    id: Uuid
    list_file: File? {
        store: price_lists
        max_size: 20mb
        types: [FileType.csv]
    }
    list_run: BatchRun?
    loaves_listed: Int?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-export file=domains/bakery/queries/loaves_by_id.jadpo hidden
use bakery/entities { Loaf }
use bakery/types { LoafPage }

/// Every loaf, a page at a time, in an order no change moves.
query loaves_by_id(page: LoafPage) -> Page<Loaf> {
    from: Loaf
    order: [Loaf.id asc]
    page: {
        size: page.page_size
        after: page.after
    }
}
```

```jadpo check project=csv-export file=domains/bakery/actions/prices_listed.jadpo hidden
use bakery/entities { PriceList, PriceListNotFound }

/// Keeps the written price list, and how many loaves it lists.
action prices_listed(done: ExportSummary, list_id: PriceList.id) fails PriceListNotFound -> Unit {
    attempt PriceList.update(list_id) {
        set: {
            list_file: done.file
            loaves_listed: done.items
        }
    }
}
```

The action starts the export:

```jadpo check project=csv-export file=domains/bakery/actions/list_prices.jadpo migrate=initial
use app { price_lists }
use bakery/entities { PriceList, PriceListNotFound }
use bakery/types { LoafPage, PriceLine }
use bakery/actions { prices_listed }
use bakery/queries { loaves_by_id }

/// Starts writing every loaf's price into a spreadsheet, once.
action list_prices(list_id: PriceList.id) fails PriceListNotFound -> PriceList {
    var price_list: PriceList = attempt PriceList.get(list_id)
    var list_run: BatchRun = csv.write(
        price_lists,
        name: "prices.csv",
        format: CsvFormat.spreadsheet,
        from: loaves_by_id(LoafPage {}),
        each: loaf -> PriceLine {
            code: loaf.code
            price: loaf.price
        },
        finished: done -> prices_listed(done, price_list.id),
        key: price_list.id
    )
    return PriceList.update(price_list) {
        set: {
            list_run: list_run
        }
    }
}
```

| Line | What it does |
|---|---|
| `var list_run: BatchRun = csv.write(` | Starts the export, and gives a run you can follow |
| `name: "prices.csv"` | The file's name |
| `format: CsvFormat.spreadsheet` | Writes the file for a spreadsheet and not for another program |
| `from: loaves_by_id(LoafPage {})` | Reads the loaves a page at a time |
| `each: loaf -> PriceLine {` | Turns each loaf into a row |
| `finished: done -> prices_listed(done, price_list.id)` | Calls an action when the file is ready |
| `key: price_list.id` | Makes a second call for the same list return the same run |

With three loaves, this is the file. `CsvFormat.spreadsheet` put a `'` before
`=sour`, so the spreadsheet doesn't read it as a formula:

```text
Loaf code,Price
rye,3.50
spelt,4.20
'=sour,5.00
```

#### Reading a spreadsheet

Here the bakery reads a supplier's price sheet into its loaves:

```jadpo check project=csv-prices file=app.jadpo
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

```jadpo check project=csv-prices file=domains/bakery/types/loaf_code.jadpo hidden
/// A loaf's code on the bakery's lists.
type LoafCode = Text {
    min_length: 1
    max_length: 20
}
```

```jadpo check project=csv-prices file=domains/bakery/types/loaf_price.jadpo hidden
/// What a loaf costs.
type LoafPrice = Decimal {
    scale: 2
    min: 0.00
}
```

A row you read is an `Input`, so every rule of its types is checked:

```jadpo check project=csv-prices file=domains/bakery/types/price_row.jadpo
use bakery/types { LoafCode, LoafPrice }

/// One sheet_line of a supplier's price sheet.
type PriceRow = Input {
    code: LoafCode {
        column: "Loaf code"
    }
    price: LoafPrice {
        column: "Price"
    }
}
```

```jadpo check project=csv-prices file=domains/bakery/failures/code_taken.jadpo hidden
/// Another loaf has that code.
type CodeTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=csv-prices file=domains/bakery/entities/loaf.jadpo hidden
use bakery/types { LoafCode, LoafPrice }

/// A loaf the bakery sells.
entity Loaf {
    id: Uuid
    code: LoafCode {
        unique: true
    }
    price: LoafPrice

    policy: {
        create: [Access.system]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-prices file=domains/bakery/entities/price_sheet.jadpo hidden
/// A supplier's price sheet, and how loaf_run it went.
entity PriceSheet {
    id: Uuid
    sheet: File {
        store: sheets
        max_size: 5mb
        types: [FileType.csv]
    }
    loaf_run: BatchRun?
    priced: Int?
    refused: Int?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-prices file=domains/bakery/actions/add_loaf.jadpo hidden
use bakery/entities { Loaf }
use bakery/types { PriceRow }
use bakery/failures { CodeTaken }

/// Adds the loaf one sheet_line of a price sheet lists.
action add_loaf(sheet_line: PriceRow) fails CodeTaken -> Unit {
    attempt Loaf.create {
        set: {
            code: sheet_line.code
            price: sheet_line.price
        }
        conflict: {
            Loaf.code: CodeTaken
        }
    }
}
```

```jadpo check project=csv-prices file=domains/bakery/actions/prices_read.jadpo hidden
use bakery/entities { PriceSheet, PriceSheetNotFound }

/// Keeps how loaf_run a price sheet went.
action prices_read(
    summary: ImportSummary,
    sheet_id: PriceSheet.id
) fails PriceSheetNotFound -> Unit {
    attempt PriceSheet.update(sheet_id) {
        set: {
            priced: summary.items - summary.items_with_problems
            refused: summary.items_with_problems
        }
    }
}
```

The action starts the import. `each:` calls `add_loaf` for every row:

```jadpo check project=csv-prices file=domains/bakery/actions/read_prices.jadpo migrate=initial
use bakery/entities { PriceSheet, PriceSheetNotFound }
use bakery/types { PriceRow }
use bakery/actions { add_loaf, prices_read }

/// Starts loaf_run a kept price sheet into the loaves, once.
action read_prices(sheet_id: PriceSheet.id) fails PriceSheetNotFound -> PriceSheet {
    var supplier_sheet: PriceSheet = attempt PriceSheet.get(sheet_id)
    var loaf_run: BatchRun = csv.read(
        supplier_sheet.sheet,
        as: PriceRow,
        each: sheet_line -> add_loaf(sheet_line),
        finished: summary -> prices_read(summary, supplier_sheet.id),
        key: supplier_sheet.id
    )
    return PriceSheet.update(supplier_sheet) {
        set: {
            loaf_run: loaf_run
        }
    }
}
```

This sheet adds two loaves. Row 3's price isn't a price, and row 4's code is
already taken. Each is a problem, `(3, "Price", "type")` and `(4, "",
"code_taken")`, and the other rows carry on. `finished:` hears of four rows,
two of them with problems:

```text
Loaf code,Price
rye,3.50
spelt,cheap
rye,3.80
oat,2.95
```

#### What a cell holds

A cell holds one value. A list or an object in a CSV row is a compile error
that points you to JSON Lines.

- **The column** is found by the field's name, or by `column: "Email address"`.
  The header is written in the order the fields are declared.
- **A cell's text** is the same as in a query string. An enum is its variant's
  name, and `none` is an empty cell.
- **A standard type** is its own text (`GBP 10.50`, `2.5 kg`,
  `2026-10-25T09:30:00Z`), so a cell keeps its currency, unit and decimal
  places. One with no single text form (`PostalAddress`, `PersonName`, `Price`,
  a choice such as `Discount`) counts as an object, so use JSON Lines ([How a
  standard value is sent, stored and
  shown](#how-a-standard-value-is-sent-stored-and-shown)).
- **Cells written another way,** such as a day before a month, use a `wire:`
  encoding like `Wire.day_month_year`, or a `decode:` function. The rules for
  rows are those of an `Input` and an `Output` ([HTTP](07-http.md)).

#### Problems in a file

A row that can't be read, or whose action fails, is a `RowProblem`. It holds
the row as a spreadsheet numbers it (the header is row 1), the column, the
field and the rule. It never holds the value, so personal data stays out of
lists and logs.

A problem with the whole file, such as a missing column or a quote that never
closes, stops the run.

#### Choosing a format

`format:` is required when you write CSV or TSV:

| Format | What it writes |
|---|---|
| `CsvFormat.spreadsheet` | A byte-order mark first, so the spreadsheet reads accents correctly. `'` before a cell of text that starts with `=`, `+`, `-`, `@`, a tab or a carriage return, so it isn't read as a formula. Numbers are never changed |
| `CsvFormat.standard` | Neither of those, for another program |

Both write UTF-8 with CRLF after every line. A cell holding the delimiter, a
double quote or a line break is quoted, with its quotes doubled (RFC 4180).

An export of no items is its header alone, an empty JSON Lines file, or `[]`.
The file's type is `csv`, `tsv`, `json_lines` (`application/jsonl`) or `json`.
A JSON row uses the fields' names, since `column:` names only CSV columns.

#### Compressed files

A gzip file (`.csv.gz`) is read only when you give `max_unpacked_size:`, a size
written as `200mb`. Every reader takes it, and a file that isn't gzip is read
as it is ([How a file's run is
kept](12-jobs-and-events.md#how-a-files-run-is-kept)). Archives such as zip
aren't opened.

There is no CSV in memory. Put a provider's CSV answer into a store, and read
it with `csv.read`.

#### A file in a legacy encoding

A file without a byte-order mark is read as UTF-8. If a supplier's system
writes something older, name it with `encoding:`. Jadpo never guesses. The
value can come from a record, so you can keep one for each supplier:

| `TextEncoding` | What writes it |
|---|---|
| `windows_1252` | Excel on Windows in the Americas and Western Europe; a file labelled ISO-8859-1, Latin-1 or ASCII is read as this |
| `windows_1250`, `windows_1251`, `windows_1253`, `windows_1254`, `windows_1255`, `windows_1256`, `windows_1257`, `windows_1258`, `windows_874` | Excel on Windows in Central Europe, and for Cyrillic, Greek, Turkish, Hebrew, Arabic, Baltic, Vietnamese and Thai |
| `iso_8859_15` | Unix systems in Western Europe, with the euro sign |
| `macintosh` | Excel for Mac before 2016 |
| `shift_jis`, `euc_jp` | Excel on Windows in Japan; Japanese Unix systems |
| `euc_kr` | Excel on Windows in Korea |
| `gb18030` | Excel on Windows in mainland China, GBK among it |
| `big5` | Excel on Windows in Taiwan and Hong Kong |

- **Each is decoded as browsers decode it,** by the WHATWG Encoding Standard.
- **A byte the encoding doesn't have stops the run,** named by its line
  and the encoding ("line 3 of its file isn't windows-1253 text"), with
  the rows before it done. Nothing is replaced with `�`.
- **A byte-order mark wins.** A file that starts with UTF-8's or UTF-16's mark
  is read that way, whatever `encoding:` says. So a supplier who moves to UTF-8
  is still read correctly.
- **Every reader takes it:** `csv.read`, `tsv.read`, `json_lines.read`
  and `json.read`'s file form.

Here each product sheet is kept with the encoding its supplier uses:

```jadpo check project=csv-legacy file=app.jadpo hidden
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/types/product_name.jadpo hidden
/// A product's name, as a supplier's sheet gives it.
type ProductName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=csv-legacy file=domains/bakery/types/supply_row.jadpo hidden
use bakery/types { ProductName }

/// One row of a supplier's product sheet.
type SupplyRow = Input {
    name: ProductName {
        column: "Product"
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/failures/sheet_not_kept.jadpo hidden
/// The sheets store had no room for a sheet.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

```jadpo check project=csv-legacy file=domains/bakery/failures/not_base64.jadpo hidden
/// A sheet sent as Base64 isn't.
type NotBase64 = Failure {
    kind: FailureKind.invalid_value
    message: "The sheet isn't Base64."
}
```

```jadpo check project=csv-legacy file=domains/bakery/types/sheet_base64.jadpo hidden
/// A supplier's sheet as its system sends it, its bytes in Base64.
type SheetBase64 = Text {
    min_length: 1
    max_length: 7000000
}
```

```jadpo check project=csv-legacy file=domains/bakery/entities/product.jadpo hidden
use bakery/types { ProductName }

/// A product the bakery buys in.
entity Product {
    id: Uuid
    name: ProductName

    policy: {
        create: [Access.system]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/entities/product_sheet.jadpo
/// A supplier's product sheet, and the encoding its system writes.
entity ProductSheet {
    id: Uuid
    sheet: File {
        store: sheets
        max_size: 5mb
        types: [FileType.csv]
    }
    exported_in: TextEncoding

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/actions/add_product.jadpo hidden
use bakery/entities { Product }
use bakery/types { SupplyRow }

/// Adds the product one row of a sheet names.
action add_product(sheet_row: SupplyRow) -> Product {
    return Product.create {
        set: {
            name: sheet_row.name
        }
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/actions/keep_sheet.jadpo hidden
use app { sheets }
use bakery/entities { ProductSheet }
use bakery/types { SheetBase64 }
use bakery/failures { NotBase64, SheetNotKept }

/// Keeps a sheet a supplier's system sent, as it was sent, with its
/// encoding.
action keep_sheet(
    sent: SheetBase64,
    exported_in: TextEncoding
) fails NotBase64, SheetNotKept -> ProductSheet {
    var sheet_bytes: Bytes = attempt encoding.from_base64(sent) {
        malformed: NotBase64
    }
    var sheet: File = attempt sheets.put(sheet_bytes, FileType.csv) {
        storage_full: SheetNotKept
    }
    return ProductSheet.create {
        set: {
            sheet: sheet
            exported_in: exported_in
        }
    }
}
```

```jadpo check project=csv-legacy file=domains/bakery/actions/products_progress.jadpo hidden
/// How a run reading a sheet's products is going.
action products_progress(product_run: BatchRun) -> BatchProgress {
    return batches.status(product_run)
}
```

```jadpo check project=csv-legacy file=domains/bakery/queries/products_by_name.jadpo hidden
use bakery/entities { Product }

/// The first products, by name.
query products_by_name() -> List<Product> {
    from: Product
    order: [Product.name asc]
    limit: 50
}
```

The action passes that encoding on:

```jadpo check project=csv-legacy file=domains/bakery/actions/read_products.jadpo migrate=initial
use bakery/entities { ProductSheet, ProductSheetNotFound }
use bakery/types { SupplyRow }
use bakery/actions { add_product }

/// Starts adding the products a kept sheet lists, once.
action read_products(sheet_id: ProductSheet.id) fails ProductSheetNotFound -> BatchRun {
    var product_sheet: ProductSheet = attempt ProductSheet.get(sheet_id)
    return csv.read(
        product_sheet.sheet,
        as: SupplyRow,
        each: sheet_row -> add_product(sheet_row),
        key: product_sheet.id,
        encoding: product_sheet.exported_in
    )
}
```

Each test sends a sheet as the bytes its supplier's system wrote, in
Base64. The first is `Crème brûlée` and `Pain d'épices` in
windows-1252, where `e8` is `è`, `fb` `û` and `e9` `é`. The second's
third line holds `aa`, which windows-1253 has no character at, so its
run stops after its first product. The third starts with UTF-8's mark:

```jadpo check project=csv-legacy file=domains/bakery/actions/read_products.test.jadpo
use bakery/entities { ProductSheet }
use bakery/actions { keep_sheet, products_progress }
use bakery/queries { products_by_name }

test "a sheet in windows-1252 is read as the text it holds" {
    var sheet: ProductSheet = attempt keep_sheet(
        "UHJvZHVjdA0KQ3LobWUgYnL7bOllDQpQYWluIGQn6XBpY2VzDQo=",
        TextEncoding.windows_1252
    )
    var product_run: BatchRun = attempt read_products(sheet.id)
    assert products_progress(product_run).state == BatchState.finished
    assert list.map(products_by_name(), product -> product.name) == [
        "Crème brûlée",
        "Pain d'épices"
    ]
}

test "a byte its encoding doesn't have stops the run" {
    var sheet: ProductSheet = attempt keep_sheet(
        "UHJvZHVjdA0KzPDh6uvh4tzyDQqqDQo=",
        TextEncoding.windows_1253
    )
    var product_run: BatchRun = attempt read_products(sheet.id)
    assert products_progress(product_run).state == BatchState.failed
    assert list.map(products_by_name(), product -> product.name) == ["Μπακλαβάς"]
}

test "a byte-order mark wins over the encoding kept" {
    var sheet: ProductSheet = attempt keep_sheet(
        "77u/UHJvZHVjdA0Kw4ljaGF1ZGUNCg==",
        TextEncoding.windows_1252
    )
    var product_run: BatchRun = attempt read_products(sheet.id)
    assert products_progress(product_run).state == BatchState.finished
    assert list.map(products_by_name(), product -> product.name) == ["Échaude"]
}
```

### `tsv`

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `tsv.read(file, as:, each:, finished:, key:, max_unpacked_size:, encoding:)` | As `csv.read`, with a tab between cells | As `csv.read` | none |
| `tsv.write(store, name:, format:, from:, each:, finished:, key:)` | As `csv.write`, with a tab between cells | As `csv.write` | none |

TSV is CSV with a tab between cells, so every rule under `csv` applies.

### `json_lines`

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `json_lines.read(file, as:, each:, finished:, key:, max_unpacked_size:, encoding:)` | `BatchRun`: each line of a stored `File` decoded as one JSON value, an `Input` of `as:`, and handed to `each:`; `finished:` receives an `ImportSummary` | As `csv.read`: a line that can't be decoded is a `RowProblem`; text that isn't text stops the run | none |
| `json_lines.write(store, name:, from:, each:, finished:, key:)` | `BatchRun`: each item of `from:` turned into an `Output` by `each:` and written as one line; `finished:` receives an `ExportSummary` | As `csv.write` | none |

A JSON Lines row can hold lists and objects. [Older
encodings](#a-file-in-a-legacy-encoding) and gzip work as for `csv`, and there
is no `format:`.

#### Exporting from a provider

`from:` can be a provider's list operation ([Walking records or a provider's
list](12-jobs-and-events.md#walking-records-or-a-providers-list-batcheseach)).
Jadpo asks for a page, writes it to the store, then asks for the next. Here a
club writes every member its provider lists into a file:

```jadpo check project=json-lines-provider-export file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        clubs: {
            package: AcmeClubs.v1
            domains: [club]
            environment: config.clubs_environment
        }
        member_files: {
            driver: Driver.disk
            path: "/var/lib/club/members"
        }
    }
}
```

```jadpo check project=json-lines-provider-export file=config.jadpo hidden
config {
    clubs_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/package.jadpo hidden
/// Acme Clubs' membership API.
package AcmeClubs.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/provider.jadpo hidden
/// Acme Clubs' membership API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-clubs.example"
        sandbox: "https://sandbox.acme-clubs.example"
    }
    error_code: "error.code"
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/resources/members.jadpo hidden
public resource members {
    list: {
        method: HttpMethod.get
        path: "/v1/members"
        input: MembersAsked
        output: Page<Member>
        changes: false
        source: PackageSource.written
        docs: "https://docs.acme-clubs.example/members"
    }
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/types/member_id.jadpo hidden
/// The club's reference for a member.
public type MemberId = Text {
    max_length: 40
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/types/member.jadpo hidden
/// One member of the club.
public type Member = Object {
    id: MemberId
}
```

```jadpo check project=json-lines-provider-export file=shared/providers/acme_clubs/v1/types/members_asked.jadpo hidden
/// Which page of the club's members to list.
public type MembersAsked = Object {
    after: PageCursor? {
        personal: none
    }
}
```

```jadpo check project=json-lines-provider-export file=domains/club/types/member_line.jadpo hidden
use shared/providers/acme_clubs

/// One member's line in the club's file.
type MemberLine = Output {
    member: AcmeClubs.MemberId
}
```

```jadpo check project=json-lines-provider-export file=domains/club/entities/member_roll.jadpo hidden
/// One file of the club's members.
entity MemberRoll {
    id: Uuid
    members_file: File? {
        store: member_files
        max_size: 20mb
        types: [FileType.json_lines]
    }
    members_listed: Int?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=json-lines-provider-export file=domains/club/actions/open_member_roll.jadpo hidden
use club/entities { MemberRoll }

/// Opens a list of the members, its file still to come.
action open_member_roll() -> MemberRoll {
    return MemberRoll.create {
        set: {
            members_file: none
            members_listed: none
        }
    }
}
```

```jadpo check project=json-lines-provider-export file=domains/club/actions/members_listed.jadpo hidden
use club/entities { MemberRoll, MemberRollNotFound }

/// Keeps the written file, and how many members it lists.
action members_listed(
    done: ExportSummary,
    list_id: MemberRoll.id
) fails MemberRollNotFound -> Unit {
    attempt MemberRoll.update(list_id) {
        set: {
            members_file: done.file
            members_listed: done.items
        }
    }
}
```

```jadpo check project=json-lines-provider-export file=domains/club/actions/listing_progress.jadpo hidden
/// How far a listing's walk has got.
action listing_progress(listing: BatchRun) -> BatchProgress {
    return batches.status(listing)
}
```

`domains/club/actions/list_members.jadpo`:

```jadpo check project=json-lines-provider-export file=domains/club/actions/list_members.jadpo migrate=initial
use app { clubs, member_files }
use club/entities { MemberRoll }
use club/types { MemberLine }
use club/actions { members_listed }
use shared/providers/acme_clubs

/// Starts writing every member of the club into a file, once.
action list_members(list_id: MemberRoll.id) -> BatchRun {
    var asked_for: AcmeClubs.MembersAsked = AcmeClubs.MembersAsked {
        after: none
    }
    return json_lines.write(
        member_files,
        name: "members.jsonl",
        from: clubs.members.list(asked_for),
        each: member -> MemberLine {
            member: member.id
        },
        finished: done -> members_listed(done, list_id),
        key: list_id
    )
}
```

`domains/club/actions/list_members.test.jadpo`:

```jadpo check project=json-lines-provider-export file=domains/club/actions/list_members.test.jadpo
use app { clubs }
use club/entities { MemberRoll }
use club/actions { listing_progress, open_member_roll }
use shared/providers/acme_clubs

test "every page of the club's members is written" {
    fakes: {
        clubs.members.list: [
            Page {
                items: [
                    AcmeClubs.Member {
                        id: "m-1"
                    },
                    AcmeClubs.Member {
                        id: "m-2"
                    }
                ]
                next: "page-2"
            },
            Page {
                items: [
                    AcmeClubs.Member {
                        id: "m-3"
                    }
                ]
                next: none
            }
        ]
    }
    var roll_file: MemberRoll = open_member_roll()
    var listing: BatchRun = list_members(roll_file.id)
    var listing_state: BatchProgress = listing_progress(listing)
    assert listing_state.state == BatchState.finished
    var filed_roll: MemberRoll = attempt MemberRoll.get(roll_file.id)
    assert filed_roll.members_listed == 3
    assert filed_roll.members_file != none
    assert list.map(clubs.members.list.requests, sent -> sent.after) == [none, "page-2"]
}

test "a page the club can't give yet is asked for again" {
    fakes: {
        clubs.members.list: [
            unavailable,
            unavailable,
            unavailable,
            Page {
                items: [
                    AcmeClubs.Member {
                        id: "m-1"
                    }
                ]
                next: none
            }
        ]
    }
    var roll_file: MemberRoll = open_member_roll()
    var listing: BatchRun = list_members(roll_file.id)
    var waiting: BatchProgress = listing_progress(listing)
    assert waiting.state == BatchState.running
    clock.advance(1m)
    var walk_end: BatchProgress = listing_progress(listing)
    assert walk_end.state == BatchState.finished
    assert walk_end.items_done == 1
    assert list.map(clubs.members.list.requests, sent -> sent.after) == [none, none, none, none]
}
```

The first test gives two pages. The second page is asked for with the first
one's `next`, `"page-2"`. In the second test the provider fails three times,
which uses up the call's tries ([Time limits and
retries](11-integrations.md#time-limits-and-retries)). The run waits a minute,
then asks for the same page again.

> Reading and writing files are both built. [How a file's run is
> kept](12-jobs-and-events.md#how-a-files-run-is-kept) and [How an export's
> run is kept](12-jobs-and-events.md#how-an-exports-run-is-kept) say what
> each run stores.

## `json`
<!-- topic: json -->

`json.read` reads JSON as one of your types, checking every rule of the type.
`json.write` writes a value as compact text. Given a stored file, the same two
names read and write a large JSON list as a
[batch](#reading-and-writing-a-files-rows).

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `json.read(text, as: T)` | `T`, decoded and checked against every rule of `T`; `text` is a value built on `Text`, or on `Bytes` in UTF-8 | `malformed` (not JSON, or an object naming a member twice), `mismatch` (a field missing, unknown or breaking a rule) | none |
| `json.write(value)` | `Text`, compact; fields in declared order, sets and map keys in canonical order, so the same value always gives the same text | | none |
| `json.read(file, items_at:, as:, each:, finished:, key:, max_unpacked_size:, encoding:)` | `BatchRun` over a large JSON list in a stored `File`, `items_at:` naming where the list sits in the document, or left out when the document is the list; each item an `Input` of `as:`, handed to `each:` | As `csv.read` | none |
| `json.write(store, name:, from:, each:, finished:, key:)` | `BatchRun` writing a large JSON list, each item of `from:` turned into an `Output` by `each:` | As `csv.write` | none |

### Reading an order

Here a bakery reads an order its supplier sent as JSON, and writes it back:

```jadpo check project=json-in-memory
type SupplierCode = Text {
    max_length: 20
}

type LineCount = Int {
    min: 1
    max: 1000
}

type LinePrice = Decimal {
    scale: 2
    min: 0.00
}

type ImportedLine = Input {
    sku: SupplierCode
    count: LineCount
    price: LinePrice
}

type SupplierOrder = Input {
    reference: SupplierCode
    lines: List<ImportedLine>
    rush: Bool {
        default: false
    }
    note: SupplierCode {
        optional: true
    }
}

type SupplierMessage = Text {
    max_length: 100000
}

type OrderJson = Text {}

type ImportUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type ImportInvalid = Failure {
    kind: FailureKind.invalid_value
}

/// The order a supplier's message holds, checked against every rule of
/// `SupplierOrder` in one step.
function supplier_order(
    sent_order: SupplierMessage
) fails ImportUnreadable, ImportInvalid -> SupplierOrder {
    return attempt json.read(sent_order, as: SupplierOrder) {
        malformed: ImportUnreadable
        mismatch: ImportInvalid
    }
}

/// The same order, as the one text `json.write` gives it.
function order_json(
    sent_order: SupplierMessage
) fails ImportUnreadable, ImportInvalid -> OrderJson {
    var order: SupplierOrder = attempt supplier_order(sent_order)
    return OrderJson(json.write(order))
}
```

| Line | What it does |
|---|---|
| `type SupplierOrder = Input {` | The shape and rules of the JSON |
| `default: false` | Used when the JSON leaves `rush` out |
| `return attempt json.read(sent_order, as: SupplierOrder) {` | Reads and checks the whole document in one step |
| `malformed: ImportUnreadable` | The text isn't JSON |
| `mismatch: ImportInvalid` | It is JSON, but not a `SupplierOrder`: a `count` of 0, an unknown field, a missing `lines` |
| `return OrderJson(json.write(order))` | Writes the order as text, its fields in the order they are declared, with no white space |

```jadpo check project=json-in-memory file=main.test.jadpo
test "json reads and writes what the page says" {
    var order_text: OrderJson = attempt order_json(
        "{\"lines\": [{\"price\": \"3.5\", \"count\": 2, \"sku\": \"rye\"}], \"reference\": \"A-12\"}"
    )
    assert order_text == "{\"reference\":\"A-12\",\"lines\":[{\"sku\":\"rye\",\"count\":2,\"price\":\"3.50\"}],\"rush\":false}"
    var order_back: OrderJson = attempt order_json(
        "{\"reference\":\"A-12\",\"lines\":[{\"sku\":\"rye\",\"count\":2,\"price\":\"3.50\"}],\"rush\":false}"
    )
    assert order_back == order_text
    assert supplier_order("{\"reference\": ") fails ImportUnreadable
    assert supplier_order(
        "{\"reference\": \"A-12\", \"lines\": [{\"sku\": \"rye\", \"count\": 0, \"price\": \"3.50\"}]}"
    ) fails ImportInvalid
    assert supplier_order(
        "{\"reference\": \"A-12\", \"lines\": [], \"colour\": \"red\"}"
    ) fails ImportInvalid
    assert supplier_order("{\"reference\": \"A-12\"}") fails ImportInvalid
}
```

### One name for each direction

You use the same names for one document and for a large file:

| You give | You get |
|---|---|
| `json.read` some text or bytes | The value |
| `json.read` a stored `File`, with `each:` | A `BatchRun` |
| `json.write` a value | Text |
| `json.write` a store, with named arguments | A `BatchRun` |

Using one where the other is expected is a type error. There is no `json.decode`.

### What JSON can hold

`json.read` can read any type an `Input` may hold, by an `Input`'s rules:
unknown fields are refused, and `optional` and `default` apply. `json.write`
can write any type an `Output` may hold. Values look as they do in requests and
responses ([Values and types](02-values-and-types.md), [HTTP](07-http.md) and
[Dates and times](10-configuration-and-time.md#time-types)).

That covers built-in and standard types, enums, and `Object`, `Input` and
`Output` types made of them, in lists, sets and maps, to any depth.

Everything else is `type.mismatch`, and the error names the part that can't be JSON:

- a failure, an event, an email, a message or `Unit`;
- an entity, which reaches a client only through an `Output` that picks what to
  send;
- a secret (`ApiToken`, `ServiceKey`, `PostgresUrl`, `RedisUrl`, `SigningKey`),
  or a magic link's `SignInCode` or `SignInToken` ([Magic
  links](08-identity.md#magic-links));
- `PluralCount`, `Page`, `File`, `IssuedToken`, `DecodeProblem` and `SocketClose`.

`as:` can't be `T?`. If a document may be missing, keep it as a `Text?`, and
read it when it is there.

### Reading one document

`json.read` works as reading a request's body does. The text must be one JSON
document, with white space allowed around it. Anything else, or bytes that
aren't UTF-8, is `malformed`. Where several things are wrong, you get the
first: an object's fields in declared order, then its unknown ones. A problem
with the whole document has an empty path.

### Writing one document

`json.write` gives compact UTF-8. Only `"`, `\` and the characters below U+0020
are escaped. The same value always gives exactly the same text, wherever the
program runs.

### Map keys

A map's key is written as `text.from` writes it, a date as `2026-10-25` and an
amount of money as `GBP 10.50`, and read back as `text.parse` does. A map keyed
by something with no single text form, such as an object or a collection, is
`type.mismatch`.

### No JSON value of no type

There is no type for "any JSON". If you don't know a payload's shape, keep it
as `Text` and pass it on.

### What `mismatch` tells you

`mismatch` names the first problem the way HTTP's `invalid_input` does
([How failures reach the client](07-http.md#how-failures-reach-the-client)):

- **The field's path,** with list positions as numbers (`lines.2.quantity`). A
  map's entry is always `<key>`, at any depth (`scores.<key>.<key>`), since the
  key itself is a value. An unknown field's name is in the path.
- **The rule** (`max`), never the value.

The failure's report names both beside its caret: "breaks `mismatch`
(`min` on `lines.0.count`)".

### A failure that says what was wrong: `DecodeProblem`

To tell the caller which field was wrong, add a field `problem: DecodeProblem`
to the failure you map `mismatch` to, in its `client` or its `internal` block.
Jadpo fills it in. A `DecodeProblem` has two fields of text: `field`, the path,
and `rule`. It never holds the value.

The field must have exactly that name and type (not `DecodeProblem?`). The rest
of the rules follow from Jadpo filling it in:

- Your mapping line gives any other fields, never `problem`
  (`failure.duplicate_context_field`).
- Only `mismatch` fills it, or `invalid:` when that covers `mismatch` alone.
  Mapping `malformed:`, a construction's rule or a `reject` to such a failure
  is `failure.missing_context_field`.
- You can't build one yourself: `DecodeProblem { ... }` is `type.not_record`,
  as it is for `IssuedToken` and `IssuedKey`.
- The API record and OpenAPI list it under its own name, with its two fields
  required.

Here `order_problem` reads the two fields with a `match`:

```jadpo check project=json-decode-problem
type ProductCode = Text {
    max_length: 20
}

type LineQuantity = Int {
    min: 1
    max: 1000
}

type SupplierLine = Input {
    sku: ProductCode
    quantity: LineQuantity
}

type SupplierOrder = Input {
    reference: ProductCode
    lines: List<SupplierLine>
}

type SupplierMessage = Text {
    max_length: 100000
}

type ProblemPart = Text {}

type OrderUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type OrderInvalid = Failure {
    kind: FailureKind.invalid_value
    message: "The order breaks a rule."
    client: {
        problem: DecodeProblem
    }
}

/// The order a supplier's message holds; one that isn't a
/// `SupplierOrder` fails `OrderInvalid` with its first problem.
function supplier_order(
    sent_order: SupplierMessage
) fails OrderUnreadable, OrderInvalid -> SupplierOrder {
    return attempt json.read(sent_order, as: SupplierOrder) {
        malformed: OrderUnreadable
        mismatch: OrderInvalid
    }
}

/// What is wrong with a message that isn't an order: the field's path
/// and the rule.
function order_problem(sent_order: SupplierMessage) -> List<ProblemPart> {
    return match supplier_order(sent_order) {
        success -> []
        OrderUnreadable -> []
        OrderInvalid(invalid) -> [
            ProblemPart(invalid.problem.field),
            ProblemPart(invalid.problem.rule)
        ]
    }
}
```

The first test reads the field and the rule, even where the value is a secret.
The second lets the failure through, so you can see its report, which shows the
problem and nothing the document held:

```jadpo check project=json-decode-problem file=main.test.jadpo expect=test.unexpected_failure
test "the problem names the field and the rule, never the value" {
    assert order_problem(
        "{\"reference\": \"A-12\", \"lines\": [{\"sku\": \"rye\", \"quantity\": 2}, {\"sku\": \"spelt\", \"quantity\": 1}, {\"sku\": \"oat\", \"quantity\": 1001}]}"
    ) == ["lines.2.quantity", "max"]
    assert order_problem("{\"reference\": \"sk_live_51HxQ9eSECRETv4lue\", \"lines\": []}") == [
        "reference",
        "max_length"
    ]
}

test "an order whose third line is over the maximum" {
    var order: SupplierOrder = attempt supplier_order(
        "{\"reference\": \"A-12\", \"lines\": [{\"sku\": \"rye\", \"quantity\": 2}, {\"sku\": \"spelt\", \"quantity\": 1}, {\"sku\": \"oat\", \"quantity\": 1001}]}"
    )
    assert order.reference == "A-12"
}
```

```text output
FAIL  an order whose third line is over the maximum
 --> main.test.jadpo:12

  failure: `OrderInvalid` from function supplier_order
  at: main.jadpo:43:20
   |
43 |     return attempt json.read(sent_order, as: SupplierOrder) {
   |                    ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ breaks `mismatch` (`max` on `lines.2.quantity`)
  reason: The value built here breaks `mismatch` (`max` on `lines.2.quantity`), so `attempt` raises the failure its block maps that rule to.
  code: order_invalid
  kind: FailureKind.invalid_value
  message: The order breaks a rule.
  client: { problem: DecodeProblem { field: "lines.2.quantity", rule: "max" } }
  path: test "an order whose third line is over the maximum" -> function supplier_order

  rule: test.unexpected_failure
  rerun: jadpo test main.test.jadpo:12 --seed 1

test failed: 1 failed, 1 passed, 2 pure tests
```

When a route's action fails this way, the problem goes to the client in the
failure's `details` ([How failures reach the
client](07-http.md#how-failures-reach-the-client)). It uses the same names as
HTTP's own input problems. A `problem` declared in `internal` stays on the
server:

```json
{
  "error": {
    "code": "order_invalid",
    "message": "The order breaks a rule.",
    "request_id": "req_0b1e…",
    "details": {
      "problem": { "field": "lines.2.quantity", "rule": "max" }
    }
  }
}
```

### A large JSON list in a file

Given a stored `File`, `json.read` reads a large JSON list one item at a time,
as `csv.read` does. [How a file's run is
kept](12-jobs-and-events.md#how-a-files-run-is-kept) says how the run goes.

Here a seed library reads a catalogue that a partner exports. The packets are a
list at `catalogue.packets`, each packet has a list of sowing months, and the
file arrives gzipped:

```jadpo check project=json-file file=app.jadpo
application {
    connections: {
        catalogues: {
            driver: Driver.disk
            path: "/var/lib/seeds/catalogues"
        }
    }
}
```

```jadpo check project=json-file file=domains/seeds/types/packet_code.jadpo hidden
/// A packet's code in a catalogue.
type PacketCode = Text {
    min_length: 1
    max_length: 20
}
```

```jadpo check project=json-file file=domains/seeds/types/sowing_month.jadpo hidden
/// A month to sow in, January as 1.
type SowingMonth = Int {
    min: 1
    max: 12
}
```

```jadpo check project=json-file file=domains/seeds/types/packet_entry.jadpo
use seeds/types { PacketCode, SowingMonth }

/// One packet a partner's catalogue lists.
type PacketEntry = Input {
    code: PacketCode
    sow_in: List<SowingMonth>
}
```

```jadpo check project=json-file file=domains/seeds/entities/packet.jadpo hidden
use seeds/types { PacketCode }

/// A packet the library lends.
entity Packet {
    id: Uuid
    code: PacketCode
    sowing_months: Int

    policy: {
        create: [Access.system]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=json-file file=domains/seeds/entities/partner_catalogue.jadpo hidden
/// A partner library's catalogue, kept as it arrived.
entity PartnerCatalogue {
    id: Uuid
    catalogue_file: File {
        store: catalogues
        max_size: 20mb
        types: [FileType.json]
    }
    catalogue_run: BatchRun?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.public, Access.system]
    }
}
```

```jadpo check project=json-file file=domains/seeds/actions/add_packet.jadpo hidden
use seeds/entities { Packet }
use seeds/types { PacketEntry }

/// Adds the packet one catalogue entry lists.
action add_packet(listed_packet: PacketEntry) -> Unit {
    var packet: Packet = Packet.create {
        set: {
            code: listed_packet.code
            sowing_months: list.count(listed_packet.sow_in)
        }
    }
    assert packet.sowing_months >= 0
}
```

```jadpo check project=json-file file=domains/seeds/actions/read_catalogue.jadpo migrate=initial
use seeds/entities { PartnerCatalogue, PartnerCatalogueNotFound }
use seeds/types { PacketEntry }
use seeds/actions { add_packet }

/// Starts reading a kept catalogue's packets, once, unpacking it to at
/// most 200 MB.
action read_catalogue(
    catalogue_id: PartnerCatalogue.id
) fails PartnerCatalogueNotFound -> PartnerCatalogue {
    var partner: PartnerCatalogue = attempt PartnerCatalogue.get(catalogue_id)
    var catalogue_run: BatchRun = json.read(
        partner.catalogue_file,
        items_at: "catalogue.packets",
        as: PacketEntry,
        each: listed_packet -> add_packet(listed_packet),
        key: partner.id,
        max_unpacked_size: 200mb
    )
    return PartnerCatalogue.update(partner) {
        set: {
            catalogue_run: catalogue_run
        }
    }
}
```

| Line | What it does |
|---|---|
| `var catalogue_run: BatchRun = json.read(` | Starts the run. Giving `each:` is what makes this the file form |
| `items_at: "catalogue.packets"` | Where the list is in the document |
| `as: PacketEntry` | The type of each item, an `Input` |
| `each: listed_packet -> add_packet(listed_packet)` | Calls an action for each item |
| `key: partner.id` | Makes a second call for the same partner return the same run |
| `max_unpacked_size: 200mb` | Accepts a gzip file, up to this size once unpacked |

This document, gzipped or not, adds two packets. The second item's month is a
problem, `(2, "sow_in.1", "max")`, and the rest carry on:

```json
{
  "partner": "Hilltop Seed Swap",
  "catalogue": {
    "packets": [
      {"code": "PEA-01", "sow_in": [3, 4]},
      {"code": "BEAN-02", "sow_in": [5, 13]},
      {"code": "KALE-03", "sow_in": [6]}
    ]
  }
}
```

The rules:

- **Which form you get.** `each:`, `items_at:`, `finished:`, `key:`,
  `max_unpacked_size:` or `encoding:` makes the call the file form, whose first
  argument is a stored `File`. With only text and `as:`, it reads one document
  in memory.
- **`items_at:`** is text written out in the call: the names that lead from the
  top object to the list, with dots between. It can't reach a list inside a
  list, or a name that has a dot in it. Leave it out when the document is
  itself the list, as `json.write` writes one. Text that isn't written out, or
  that has an empty name, is `type.batch_row_invalid`.
- **Each item is a row,** and may hold lists and objects. Its row number is its
  place in the list, from 1. A problem's column is the field's path
  (`lines.0.count`), never the value. An item that isn't JSON is a `malformed`
  problem. One that isn't the row type has the rule `mismatch` would give, and
  one that isn't an object has the rule `type`.
- **The rest of the document must be sound.** The objects on the way to the
  list name each member once. Anything the reader can't read past stops the
  run, and the items before it stay done
  ([Batches](12-jobs-and-events.md#batches)).

> The runtime's `failure.rejected` log event shows a `DecodeProblem` as it is
> and not as a keyed hash, since a problem never holds a value
> ([Logging](04-failures.md#logging)). There is no XML namespace yet.

## Colour
<!-- topic: colour -->

Use `Colour` for a brand colour, a theme, or a check that text is readable on
its background. It is written as CSS writes a hex colour, `#1e6fd9`.

Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=colour-first
test "a colour is written as CSS writes it" {
    var brand_colour: Colour = "#1E6FD9"
    assert text.from(brand_colour) == "#1e6fd9"
    assert brand_colour.blue == 217
}
```

| Line | What it does |
|---|---|
| `var brand_colour: Colour = "#1E6FD9"` | Writes a colour as text. Either case is read |
| `assert text.from(brand_colour) == "#1e6fd9"` | Its text is always in lower case |
| `assert brand_colour.blue == 217` | Reads one channel, a number from 0 to 255 |

### A theme from one colour

Here a design system reads its brand colour from a form, checks that text is
readable, and works out a hover colour and a tint:

```jadpo check project=colour
type FormText = Text {}

type YesNo = Bool {}

type SwatchHue = Angle {}

type SwatchShare = Percentage {
    min: 0%
    max: 100%
}

type SwatchChroma = Decimal {
    scale: 4
    min: 0.0000
}

type NotAColour = Failure {
    kind: FailureKind.invalid_value
}

/// The brand colour a settings form names.
function settings_colour(raw: FormText) fails NotAColour -> Colour {
    var typed_colour: Colour = attempt text.parse(raw, as: Colour) {
        malformed: NotAColour
    }
    return typed_colour
}

/// A colour as a style sheet writes it.
function css_colour(swatch: Colour) -> FormText {
    return FormText(text.from(swatch))
}

/// Whether body text in `text_colour` on `page_colour` meets WCAG 2's AA.
function body_text_passes(text_colour: Colour, page_colour: Colour) -> YesNo {
    return YesNo(colour.contrast(text_colour, page_colour) >= 4.5)
}

/// A button's hover colour: its hue, lighter.
function hover_colour(button_colour: Colour) -> Colour {
    return colour.with_lightness(button_colour, 75%)
}

/// A tint of a colour: a fifth of the way to white.
function tint(swatch: Colour) -> Colour {
    var white: Colour = Colour {
        red: 255
        green: 255
        blue: 255
        alpha: 255
    }
    return colour.mix(swatch, white, 20%)
}

/// A designer's HSL swatch.
function hsl_swatch(
    swatch_hue: SwatchHue,
    swatch_saturation: SwatchShare,
    swatch_lightness: SwatchShare
) -> Colour {
    return colour.from_hsl(swatch_hue, swatch_saturation, swatch_lightness)
}

/// A designer's OKLCH swatch.
function oklch_swatch(
    swatch_lightness: SwatchShare,
    swatch_chroma: SwatchChroma,
    swatch_hue: SwatchHue
) -> Colour {
    return colour.from_oklch(swatch_lightness, swatch_chroma, swatch_hue)
}
```

| Line | What it does |
|---|---|
| `var typed_colour: Colour = attempt text.parse(raw, as: Colour) {` | Reads a colour someone typed. Anything else is `malformed` |
| `return YesNo(colour.contrast(text_colour, page_colour) >= 4.5)` | Checks readability. 4.5 is the ratio WCAG asks for in body text |
| `return colour.with_lightness(button_colour, 75%)` | The same hue, lighter |
| `return colour.mix(swatch, white, 20%)` | Mixes in 20% white |
| `return colour.from_hsl(swatch_hue, swatch_saturation, swatch_lightness)` | Turns a designer's HSL values into a colour |
| `return colour.from_oklch(swatch_lightness, swatch_chroma, swatch_hue)` | The same for OKLCH |

```jadpo check project=colour file=main.test.jadpo
test "a colour is read and written as CSS writes it" {
    var house_colour: Colour = attempt settings_colour("#1E6FD9")
    assert css_colour(house_colour) == "#1e6fd9"
    assert house_colour.blue == 217
    assert settings_colour("#1e6") fails NotAColour
    assert settings_colour("rgb(30 111 217)") fails NotAColour
}

test "contrast is WCAG 2's ratio, never rounded up" {
    var black: Colour = attempt settings_colour("#000000")
    var white: Colour = attempt settings_colour("#ffffff")
    var mid_grey: Colour = attempt settings_colour("#767676")
    var light_grey: Colour = attempt settings_colour("#777777")
    assert colour.contrast(black, white) == 21.00
    assert colour.contrast(white, white) == 1.00
    assert colour.contrast(mid_grey, white) == 4.54
    assert body_text_passes(mid_grey, white)
    assert not body_text_passes(light_grey, white)
}

test "lightness, mixes, HSL and OKLCH give sRGB colours" {
    var house_colour: Colour = attempt settings_colour("#1e6fd9")
    assert css_colour(hover_colour(house_colour)) == "#5fadff"
    assert css_colour(tint(house_colour)) == "#518de3"
    assert css_colour(hsl_swatch(120deg, 100%, 25%)) == "#008000"
    assert css_colour(hsl_swatch(210deg, 75%, 45%)) == "#1d73c9"
    assert css_colour(oklch_swatch(62.8%, 0.2577, 29.23deg)) == "#ff0000"
}
```

### The value

A `Colour` has four channels, `red`, `green`, `blue` and `alpha`, each a whole
number from 0 to 255, in sRGB, the colour space web pages use. Alpha is how
opaque it is: 255 is fully opaque.

Its text is `#1e6fd9`, or `#1e6fd980` when it isn't opaque. `#1e6fd9ff` is read
as the same colour as `#1e6fd9`. CSS's short forms, such as `#1e6`, are
refused.

A colour is sent as that text and stored as one `smallint` column for each
channel. It is shown as its text in every locale. It has no order, and isn't
personal data.

CMYK, the colours a printer uses, needs a colour profile, so that is left to
packages.

### Colour operations

HSL and OKLCH appear only as arguments: every colour you get back is sRGB. No
operation fails. A value out of range is brought into range, and a colour sRGB
can't show is clipped to one it can.

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `colour.from_hsl(hue, saturation, lightness)` | `Colour`; `hue` an `Angle`, the others `Percentage` | | none |
| `colour.from_oklch(lightness, chroma, hue)` | `Colour`, clipped into sRGB; `lightness` a `Percentage`, `chroma` a `Decimal`, `hue` an `Angle` | | none |
| `colour.mix(a, b, ratio)` | `Colour`, mixed in OKLCH as CSS's `color-mix()` mixes; `ratio` a `Percentage` of `b` | | none |
| `colour.with_lightness(value, lightness)` | `Colour` with its OKLCH lightness set, chroma, hue and alpha kept | | none |
| `colour.contrast(a, b)` | `Decimal`, WCAG 2's contrast ratio, 1.00 to 21.00, rounded down to 2 places | | none |

You can pass your own types built on `Percentage` or `Angle`. A bare number is
`type.mismatch`, or `type.unit_required` where an `Angle` is expected.

### Values out of range

As in CSS, saturation, lightness and a mix's ratio are held to 0% to 100%, and
a hue wraps round the circle. An OKLCH chroma is held to 0 to 1. CSS sets no
upper limit there, but 1 is past what any display can show.

An `Angle` is held in radians to 9 places, so its degrees are rounded to 6
places before use. A whole number of degrees, such as `120deg`, is exact.

### How the conversions are worked out

The conversions are CSS Color 4's, with its published matrices. Every target
gives the same channels, because the arithmetic is decimal and not floating
point.

- **Clipping** holds each channel to its range. It doesn't use CSS Color 4's
  gamut mapping, which reduces chroma instead.
- **Rounding** takes each channel to the nearest whole number, a half going up.
  So `hsl(120deg 100% 25%)`, whose green is 127.5, is `#008000`.
- **`mix`** is CSS Color 5's `color-mix(in oklch, a, b ratio)`. The hue goes
  the shorter way round, and alpha is mixed too.
- **`with_lightness`** keeps the chroma, hue and alpha, then clips.
- **A grey has no hue.** At a chroma of 0.000004 or less the hue is ignored,
  and in a mix it takes the other colour's.

### Contrast

`colour.contrast` gives WCAG 2's contrast ratio, which says whether text is
readable on its background. For body text, WCAG asks for 4.5 (criterion 1.4.3)
or, more strictly, 7 (1.4.6). The order of the two colours doesn't matter.

The ratio is rounded down to 2 places, so `>= 4.5` never passes a pair just
below it: `#777777` on white is 4.47 and fails, and red on white is 3.99.

It is `(L1 + 0.05) / (L2 + 0.05)`, where `L1` and `L2` are the relative
luminances of the lighter and the darker colour. Alpha isn't read, because WCAG
2 defines contrast only for opaque colours. WCAG 3's draft method, APCA, isn't
used.

### Your own colour types

If you declare a type with a colour's shape, `type.standard_exists` tells you
to use `Colour`. The shape is a red, a green and a blue, named in full or by
their initials and built on `Int` or `Decimal`, with or without an alpha
(`alpha` or `a`).

The swap renames the fields. A literal that had three channels then needs an
`alpha`, which `check` asks for.

## Media
<!-- topic: media -->

Use the media types for images, video, audio and captions: an image's size, a
frame rate, a timecode, a subtitle, a film's age rating. Each is read only in
its canonical text. None has an order, and none is personal data.

Here a video library makes thumbnails, reads a film's age rating, shows where
an edit starts and writes captions:

```jadpo check project=media
type FormText = Text {}

type NotARating = Failure {
    kind: FailureKind.invalid_value
}

/// A still's thumbnail: scaled to fit a 320-pixel square, never enlarged.
function thumbnail(video_still: ImageDimensions) -> ImageDimensions {
    var tile: ImageDimensions = ImageDimensions {
        width: 320
        height: 320
    }
    return media.fit(video_still, within: tile)
}

/// The age rating a film's form names.
function film_rating(raw: FormText) fails NotARating -> ContentRating {
    var typed_rating: ContentRating = attempt text.parse(raw, as: ContentRating) {
        malformed: NotARating
        rating_of_scheme: NotARating
    }
    return typed_rating
}

/// Where an edit starts, as the edit list shows it.
function edit_start(edit_point: Timecode) -> PresentationText {
    return text.format(edit_point, locale: Locale.en_gb)
}

/// A caption as a WebVTT file writes it.
function caption_text(opening_caption: SubtitleCue) -> FormText {
    return FormText(text.from(opening_caption))
}
```

| Line | What it does |
|---|---|
| `return media.fit(video_still, within: tile)` | Gives the size that fits a 320-pixel square |
| `malformed: NotARating` | The text isn't a rating at all |
| `rating_of_scheme: NotARating` | The body has no such category, as in `BBFC PG-13` |
| `return text.format(edit_point, locale: Locale.en_gb)` | Shows a timecode in the notation editors use |
| `return FormText(text.from(opening_caption))` | Writes a caption as a WebVTT file does |

```jadpo check project=media file=main.test.jadpo
test "a thumbnail fits its tile and is never enlarged" {
    var landscape: ImageDimensions = ImageDimensions {
        width: 4000
        height: 3000
    }
    var wide_still: ImageDimensions = ImageDimensions {
        width: 1000
        height: 333
    }
    var small_still: ImageDimensions = ImageDimensions {
        width: 200
        height: 100
    }
    assert text.from(thumbnail(landscape)) == "320x240"
    assert text.from(thumbnail(wide_still)) == "320x106"
    assert thumbnail(small_still) == small_still
}

test "a rating is one of its body's categories" {
    var given_rating: ContentRating = attempt film_rating("BBFC 12A")
    assert given_rating.scheme == ContentRatingScheme.bbfc
    assert film_rating("BBFC PG-13") fails NotARating
    assert film_rating("12A") fails NotARating
    var australian_rating: ContentRating = attempt film_rating("ACB MA 15+")
    assert australian_rating.scheme == ContentRatingScheme.acb
    assert australian_rating.rating == "MA 15+"
    var series_rating: ContentRating = attempt film_rating("US-TV TV-14")
    assert series_rating.scheme == ContentRatingScheme.us_tv
    assert film_rating("ACB MA15+") fails NotARating
    assert film_rating("USK 15") fails NotARating
}

test "a timecode is shown in SMPTE's notation, a cue as WebVTT writes it" {
    var edit_point: Timecode = Timecode {
        hours: 1
        minutes: 10
        seconds: 0
        frames: 0
        rate: FrameRate {
            numerator: 30000
            denominator: 1001
        }
        drop_frame: true
    }
    assert edit_start(edit_point) == "01:10:00;00"
    var opening_caption: SubtitleCue = SubtitleCue {
        start: 1s
        end: 4s
        text: "Mind the gap."
    }
    assert caption_text(opening_caption) == "00:00:01.000 --> 00:00:04.000\nMind the gap."
}
```

### Fitting an image into a box

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `media.fit(dimensions, within:)` | `ImageDimensions` scaled to fit inside `within`, keeping the aspect ratio, never larger than the original, rounded down to whole pixels and never below 1 | | none |

It works as CSS's `object-fit: scale-down` does. The side that limits the fit
becomes exactly the box's size, and the other is scaled with it.

### Sizes, ratios and frame rates

| Type | What it holds | Written |
|---|---|---|
| `ImageDimensions` | A `width` and a `height` in whole pixels, from 1 to 2,147,483,647, which is PNG's limit | `1920x1080`, width first, a lower-case `x` |
| `VideoResolution` | The same. It never takes a name like "4K", which means both 3840 and 4096 pixels across | `1920x1080` |
| `AspectRatio` | A `width` and a `height`, whole numbers from 1. A cinema's 2.39:1 is `239:100` | `16:9` |
| `FrameRate` | A `numerator` and a `denominator`, each from 1 to 2,147,483,647 | `30000/1001`, `25/1` |

An `AspectRatio` and a `FrameRate` are kept as you wrote them, so `16:9` and
`32:18` are two different values. They are sent as their text. The two sizes
are sent as named fields, so nothing reads them the wrong way round. All four
are stored as a column for each part.

### Boxes, paper and orientation

| Type | What it holds | Written |
|---|---|---|
| `Rect` | An `x` and a `y`, any `Decimal`, and a `width` and a `height`, never below 0 | As SVG's `viewBox`: `0 0 300 200` |
| `Insets` | A `top`, `right`, `bottom` and `left`, never below 0, so a negative margin is refused | In CSS's order: `8 16 8 16` |
| `PaperSize` | ISO 216's A0 to A10 and B0 to B10, or US letter, legal and tabloid. Envelope sizes and ledger (tabloid on its side) are left out | `A4`, `Letter` |
| `ExifOrientation` | How to turn a stored image to show it upright. The variants, `top_left` to `left_bottom`, say where the stored image's first row and column are seen | `1` to `8` |
| `AltText` | One line describing an image, 1 to 1,000 characters, no space at either end. For an image with nothing to say, use `none` in a field that may be empty, never empty text | As it is |

In a `Rect`'s or an `Insets`'s text every part is written, one space apart,
with the decimal places it was given and no leading zero. Both are sent as
named fields and stored as a column for each part. An `ExifOrientation` is sent
as its code, in text, as every enum is.

### Codecs

A `VideoCodec` and an `AudioCodec` are codec strings as browsers name them,
such as `avc1.42001E` or `opus`. They come from the W3C WebCodecs Codec
Registry:

- video: `av01`, `avc1`, `avc3`, `hev1`, `hvc1` and `vp09`, each with its
  elements, and `vp8`;
- audio: `mp4a` with its elements, `flac`, `mp3`, `opus`, `vorbis`,
  `ulaw`, `alaw` and the five `pcm-` forms.

The elements after the first aren't checked further. Case is kept.

### Timecodes and subtitles

A `Timecode` is a position in a video, counted in frames (SMPTE ST 12-1). It
holds `hours` (0 to 23), `minutes` and `seconds` (0 to 59), `frames` (0 to
119), its `rate`, and whether it counts `drop_frame`. Drop-frame timecode skips
some frame numbers so that the clock keeps time with a video of 29.97 frames a
second.

| Rule | What it checks |
|---|---|
| `frames_within_rate` | Its frames are below its rate, rounded up to a whole number |
| `drop_frame_rate` | Drop-frame is used only at 30000/1001 and 60000/1001 frames a second, compared by value |
| `frame_not_dropped` | A drop-frame timecode never names a number that is skipped: frames 0 and 1 (0 to 3 at the higher rate) at the start of each minute except every tenth |

It is shown as `01:00:00;00`. That doesn't say its rate, so a timecode has no
single text form. It is sent as its parts, and stored as a column for each, its
rate in two.

A `SubtitleCue` is one WebVTT caption: a `start` and an `end`, each a
`Duration` from the start to the millisecond, and its `text`, which has no
control character and no blank line. Its rules are `start_not_negative`,
`end_after_start` and `text_without_arrow`, which refuses `-->` in the text.

Its canonical text is the timings (`00:00:01.000 --> 00:00:04.000`, the hours
in two digits or more), a line feed, then its text. It has no identifier or
settings. It is sent as named fields and stored as a column for each part.

The rules of a `Timecode` or a `SubtitleCue` written out as a literal are
checked when you compile. One from JSON is checked as it is read. One built in
code from other values needs `attempt`, and fails by the rule it breaks.

### Age ratings

A `ContentRating` is a `scheme`, the body that gives the rating, and a
`rating`, one of its categories. The rule `rating_of_scheme` checks that the
category is that body's.

It is written `BBFC 12A` or `PEGI 16`. The body's code is read in any case, and
the category only as the body writes it. It is sent as that text and stored as
a column for each.

| `ContentRatingScheme` | Categories |
|---|---|
| BBFC (UK films) | U, PG, 12A, 12, 15, 18, R18 |
| MPA (US films, the MPAA until 2019) | G, PG, PG-13, R, NC-17 |
| PEGI (games in Europe) | 3, 7, 12, 16, 18 |
| ESRB (games in North America) | E, E10+, T, M, AO, RP |
| USK (games in Germany) | 0, 6, 12, 16, 18 |
| ACB (Australian films and games) | G, PG, M, MA 15+, R 18+, X 18+ (films only), RC. An age comes after a space: `ACB MA 15+` |
| US television, coded `US-TV` | TV-Y, TV-Y7, TV-G, TV-PG, TV-14, TV-MA. Content descriptors aren't taken, so `TV-Y7-FV` is refused |

Other bodies, such as Germany's FSK for films and Japan's CERO, come with a
later release.

## Web and software
<!-- topic: web-and-software -->

Use the web types for URLs and paths, domain names, HTTP statuses and headers,
cookies, IP ranges, and the problem documents an API reports failures with.
Each is read only in its canonical text.

Here a link on a page is followed to its address. Save this as `main.jadpo` and
run `jadpo test main.jadpo`:

```jadpo check project=web-first
test "a link on a page leads to an address" {
    var page: Url = "https://example.com/shop/teas"
    var page_link: RelativeUrl = "../basket"
    assert web.resolve(page, page_link) == "https://example.com/basket"
}
```

`web.resolve` works out where a link leads from the page it is on. `Url`,
`RelativeUrl` and `web.` are built in, so there is nothing to declare.

### Links, addresses and API problems

Here a shop builds its search links, checks whether a caller is on its office's
network, reads the domain a seller types, and reports a sold-out item:

```jadpo check project=web-and-network
type ShopLink = Url {}

type SearchTerm = Text {
    min_length: 1
    max_length: 100
}

type CallerAddress = IpAddress {}

type FormText = Text {}

type YesNo = Bool {}

type NotADomain = Failure {
    kind: FailureKind.invalid_value
}

/// A search page's link for a term, on its first page.
function search_link(catalogue_page: ShopLink, tea_term: SearchTerm) -> ShopLink {
    var none_yet: Map<Text, Text> = []
    var tea_query: Map<Text, Text> = map.with(map.with(none_yet, "q", tea_term), "page", "1")
    return ShopLink(web.with_query(catalogue_page, tea_query))
}

/// Where a link on `page` leads.
function link_target(page: ShopLink, page_link: RelativeUrl) -> ShopLink {
    return ShopLink(web.resolve(page, page_link))
}

/// The basket's address from any page: a path is a relative URL too.
function basket_from(page: ShopLink, basket: UrlPath) -> ShopLink {
    return ShopLink(web.resolve(page, basket))
}

/// Whether a caller is on the office's network.
function from_office(office_network: Cidr, caller: CallerAddress) -> YesNo {
    return YesNo(web.cidr_contains(office_network, caller))
}

/// The domain a seller typed for their shop.
function shop_domain(raw: FormText) fails NotADomain -> DomainName {
    var typed_domain: DomainName = attempt text.parse(raw, as: DomainName) {
        malformed: NotADomain
    }
    return typed_domain
}

/// Whether a failed call is worth trying again: the server's fault, not
/// the request's.
function worth_retrying(status: HttpStatus) -> YesNo {
    return YesNo(status >= 500)
}

/// The problem a sold-out item is reported with.
function sold_out(item_page: ShopLink) -> ProblemDetails {
    return ProblemDetails {
        type: "https://tea.example/problems/sold-out"
        status: 409
        title: "Sold out"
        detail: "Nothing is left of this item."
        instance: item_page
    }
}

/// A problem as a person reads it.
function problem_shown(problem: ProblemDetails, customer_locale: Locale) -> PresentationText {
    return text.format(problem, locale: customer_locale)
}

/// A problem as it is sent.
function problem_sent(problem: ProblemDetails) -> FormText {
    return FormText(json.write(problem))
}
```

| Line | What it does |
|---|---|
| `return ShopLink(web.with_query(catalogue_page, tea_query))` | Adds `page` and `q` to the link, encoding what needs it |
| `return ShopLink(web.resolve(page, page_link))` | Works out where a link on a page leads |
| `return ShopLink(web.resolve(page, basket))` | The same for a path: every `UrlPath` is a `RelativeUrl` too |
| `return YesNo(web.cidr_contains(office_network, caller))` | Whether an address is in a range |
| `return YesNo(status >= 500)` | A status is a number, so its class is a comparison |
| `return ProblemDetails {` | Describes a failure in the standard form of RFC 9457 |
| `return FormText(json.write(problem))` | Writes it as it is sent |

```jadpo check project=web-and-network file=main.test.jadpo
test "links follow RFC 3986" {
    var search_page: ShopLink = "https://tea.example/search"
    var searched: ShopLink = "https://tea.example/search?page=1&q=tea%20%26%20cake"
    assert search_link(search_page, "tea & cake") == searched
    var sencha: ShopLink = "https://tea.example/teas/green/sencha"
    assert link_target(sencha, "../black/assam") == "https://tea.example/teas/black/assam"
    assert link_target(sencha, "#reviews") == "https://tea.example/teas/green/sencha#reviews"
    assert basket_from(sencha, "/basket") == "https://tea.example/basket"
}

test "an address is inside a range of its own family only" {
    assert from_office("192.0.2.0/24", "192.0.2.77")
    assert not from_office("192.0.2.0/24", "198.51.100.1")
    assert from_office("2001:db8::/32", "2001:db8:1::5")
    assert not from_office("::/0", "192.0.2.77")
}

test "a domain name is read in its ASCII form only" {
    var typed_domain: DomainName = attempt shop_domain("xn--mnchen-3ya.de")
    assert typed_domain == "xn--mnchen-3ya.de"
    assert shop_domain("München.de") fails NotADomain
    assert shop_domain("example.com.") fails NotADomain
}

test "a status's class is a comparison, and a problem is sent as RFC 9457 has it" {
    assert worth_retrying(503)
    assert not worth_retrying(404)
    var problem: ProblemDetails = sold_out("https://tea.example/items/assam")
    assert problem_shown(problem, Locale.en_gb) == "Sold out\nNothing is left of this item."
    var sent: FormText = "{\"type\":\"https://tea.example/problems/sold-out\",\"status\":409,\"title\":\"Sold out\",\"detail\":\"Nothing is left of this item.\",\"instance\":\"https://tea.example/items/assam\"}"
    assert problem_sent(problem) == sent
}
```

### Web operations

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `web.with_query(url, entries)` | `Url` with each of `entries` (a `Map<Text, Text>`) added to its query, percent-encoded, in key order | | none |
| `web.resolve(base, relative)` | `Url`: a `RelativeUrl` or `UrlPath` resolved against `base` by RFC 3986 | | none |
| `web.cidr_contains(range, address)` | `Bool`: the `IpAddress` is inside the `Cidr` | | `x >>= a` |
| `semver.satisfies(version, range)` | `Bool`: a `SemanticVersion` is inside a `VersionRange` | | none |
| `names.registry_part(name)` | `Text`: a name in code as the registry writes it, `AcmeCouriers` as `acme-couriers` | | none |

`web`'s operations never fail, because their arguments were checked when they
were built.

- **`web.with_query`** adds its entries in key order, by code point, after any
  query the URL already has and before its fragment. An empty map leaves the
  URL as it was. The map is called `entries` because `query` is a reserved
  word.
- **`web.resolve`** follows RFC 3986 §5.2 strictly. It tidies nothing but `.`
  and `..` segments.
- **`web.cidr_contains`** never matches an IPv4 address with an IPv6 range, or
  the other way round, just as PostgreSQL's `>>=` doesn't. An IPv4-mapped IPv6
  address isn't inside an IPv4 range.

`semver.satisfies` is under [Software types](#software-types), and
`names.registry_part` under [Registry names](#registry-names).

### Which standard each type follows

| Type | Standard |
|---|---|
| `RelativeUrl`, `UrlPath` | RFC 3986's relative reference and absolute path |
| `DomainName` | UTS 46's ASCII form, `xn--mnchen-3ya.de` |
| `HttpStatus` | RFC 9110's three digits |
| `ProblemDetails` | RFC 9457's object |
| `JsonPointer` | RFC 6901 |
| `Cookie` | RFC 6265's `Set-Cookie` value |
| `Cidr` | RFC 4632's range, with its host bits zero |
| `MacAddress` | IEEE 802's form, `AC-DE-48-00-00-80` |
| `Imei` | 3GPP's 15 digits, with their Luhn check digit |
| `Emoji` | one of Unicode's fully-qualified emoji |

Every `UrlPath` is a `RelativeUrl`, and every `DomainName` is a `Hostname`. The
first of each pair is built on the second (`public type UrlPath = RelativeUrl
{}`), so you can pass a path to `web.resolve`. It doesn't work the other way
round.

### Registry names

Use `names.registry_part` in an app that lists or links packages. It gives a
name in code as the public registry writes it: `AcmeCouriers` is
`acme-couriers`, and `OpenAi` is `open-ai`.

```jadpo check project=registry-part
type WrittenInCode = Text {
    min_length: 1
    max_length: 64
}

type ScopedPart = Text {}

/// The part of a package's registry name its name in code gives.
function scoped_part(code: WrittenInCode) -> ScopedPart {
    return ScopedPart(names.registry_part(code))
}

test "a name in code is written as the registry writes it" {
    assert scoped_part("AcmeCouriers") == "acme-couriers"
    assert scoped_part("OpenAi") == "open-ai"
    assert scoped_part("Postcodes") == "postcodes"
}
```

It lower-cases the name and puts a `-` before each capital but the first. It
changes nothing else and never fails, so the result may still be a name the
registry refuses. The registry takes at most 39 characters: a lower-case
letter, then lower-case letters, digits and single `-`.

### Types held as text

`UrlPath`, `RelativeUrl`, `Slug`, `DomainName`, `Hostname`, `WebOrigin`,
`HttpHeaderName`, `UserAgent`, `JsonPointer`, `Cookie`, `Cidr`, `MacAddress`,
`Imei`, `Emoji` and `PushToken` are held as text and checked as they are built.
Only the canonical text is read, none has an order, `text.from` gives the text
as it is, and `text.parse` fails only as `malformed`.

#### URLs and paths

- **`RelativeUrl`** is a link without its scheme (RFC 3986 §4.2): a path of any
  kind, a query and a fragment, or `//`, a host and then those. It is never
  empty.
  - The host is a `DomainName` or an IP address in its canonical text, IPv6 in
    brackets, and a port is from 1 to 65535. A user name before the host is
    refused.
  - It is ASCII, with percent-encodings in upper case. Encode other characters
    first, with `encoding.to_url_component`.
- **`UrlPath`** is a path that starts with `/`, with no query or fragment.
- **`WebOrigin`** is `http` or `https` only, with the default port left out. A
  page's `Origin` header doesn't carry `ws`, `wss` or `ftp`.

#### Domain names

A **`DomainName`** is in lower-case letters, digits and hyphens, with no dot at
the end, and its last label isn't all digits. A label with other characters is
in its ASCII form (`xn--...`). The rules are UTS 46's strict processing of IDNA
2008, with STD3's rules, `CheckHyphens` and the DNS lengths.

- `localhost`, a single label, is a domain name.
- `_` is refused, so a DNS record's name such as `_dmarc` isn't one. So is `--`
  in the third and fourth places of a label that isn't `xn--`, which some CDNs'
  host names have.
- It is shown in its ASCII form. Showing the original letters safely needs
  rules for characters that look alike, which aren't decided.

#### Headers and cookies

- **`HttpHeaderName`** is in lower case, as HTTP/2 and HTTP/3 send names. So
  `==` works whatever case a client used.
- **`UserAgent`** is RFC 9110's grammar in ASCII, with one space between
  products and comments.
- **`Cookie`** is a server's `Set-Cookie` value in RFC 6265's strict syntax,
  with RFC 6265bis's `SameSite` and name prefixes.
  - Its attributes come after `; `, in the RFC's order and spelling, each at
    most once. One the RFCs don't define, such as `Partitioned` or `Priority`,
    is refused.
  - `Max-Age` is never 0. To remove a cookie, give an `Expires` in the past.
    Its weekday must match its date.
  - `SameSite=None` needs `Secure`. The `__Secure-` and `__Host-` prefixes, in
    any case, need what they promise.

#### Networks and devices

- **`Cidr`** is a range of IP addresses. Its address is written as `IpAddress`
  writes it, with every host bit zero.
- **`MacAddress`** is upper-case pairs joined by `-`, for the 48-bit kind only.
- **`Imei`** identifies a phone: 15 digits, the last a check digit. The form
  with a software version, an IMEISV, isn't one.
- **`PushToken`** is what a phone gives an app so that it can be sent
  notifications: up to 4096 of the characters Apple's and Google's tokens use.
  It doesn't say which platform it is for, so keep that beside it. A Web Push
  subscription isn't a token.

#### Other text

- **`JsonPointer`** is RFC 6901's string form, not its URL fragment form. The
  empty pointer means the whole document.
- **`Emoji`** is one of Emoji 18.0's 3,963 fully-qualified emoji. An emoji
  missing its presentation characters is refused, and so is a skin tone on its
  own.

### Types held as numbers, enums and objects

#### Statuses and ports

An **`HttpStatus`** is a whole number from 100 to 599, whether or not a status
is registered under it. A **`NetworkPort`** is one from 1 to 65535.

Both are built on `Int`, so `<` orders them. They are sent as numbers, stored
in an `integer` column, and shown without grouping: `8080`, not `8,080`.
`text.parse` reads only digits within the range, with no sign or leading zero,
and anything else is `malformed`. A type of your own with a narrower range,
such as `type HighPort = NetworkPort { min: 1024 }`, fails by `min` or `max`.

#### HTTP methods

**`HttpMethod`** is the enum that [HTTP](07-http.md), [External
services](11-integrations.md) and [Testing](13-testing.md) use. Its variants
are `get`, `post`, `put`, `patch` and `delete`. It is sent and stored by its
code, such as `GET`, which is read in any case.

`HEAD`, `OPTIONS`, `CONNECT` and `TRACE` aren't variants, because no route is
written with them: Jadpo answers `HEAD` and `OPTIONS` itself. A proxy that must
name them keeps the method as text.

#### Problem details

A **`ProblemDetails`** reports an API failure in RFC 9457's form. Any of its
five members may be `none`.

- `type` and `instance` are full `Url`s. Resolve a relative one with
  `web.resolve` first. `title` is a line and `detail` a paragraph.
- A member the RFC doesn't define is refused. If yours has more, declare your
  own type.
- It is sent with its `none` members left out, and read with missing members as
  `none`.
- It is stored as a column for each member. A row whose columns are all `NULL`
  reads back as `none` where the field may be `none`, and otherwise as a
  problem that says nothing.
- It has no single text form. `text.format` shows its title and detail on their
  own lines. With neither, it shows the status, then the type, then
  `about:blank`.

#### Campaign tags

**`UtmParameters`** is the tags a marketing link carries: `source`, `medium`
and `campaign`, each a line, and `term` and `content`, which may be `none`.
GA4's `utm_id` and other later tags aren't parts.

Its text is the query that carries them, in that order and percent-encoded:
`utm_source=mailing&utm_medium=email&utm_campaign=autumn_sale`. It is sent as
its parts and stored as a column for each.

### Personal data and shapes

A user agent, a cookie, a MAC address, an IMEI and a push token are
`online` [personal data](15-personal-data.md#marking-personal-fields).
The other web types aren't personal data.

`type.standard_exists` matches none of these types. A type of yours can't have
a field called `type`, as `ProblemDetails` does, and the names of
`UtmParameters`' parts are too common to be a sign.

## Software types
<!-- topic: software-types -->

Use the software types for version numbers and ranges, git refs, package and
container names, licences, trace IDs, file names and paths. Each follows its
standard.

Here two version numbers are compared. Save this as `main.jadpo` and run `jadpo
test main.jadpo`:

```jadpo check project=software-first
test "versions compare by SemVer's rules, not by their text" {
    var installed_release: SemanticVersion = "1.9.0"
    var offered_release: SemanticVersion = "1.10.0"
    assert offered_release > installed_release
}
```

As text, `1.9.0` would come after `1.10.0`. As versions, 10 is more than 9.

### Offering a release

Here a plugin registry reads a release's version, and offers it only to shops
whose range it fits:

```jadpo check project=software
type FormText = Text {}

type YesNo = Bool {}

type NotAVersion = Failure {
    kind: FailureKind.invalid_value
}

/// The version a plugin's release form names.
function plugin_version(raw: FormText) fails NotAVersion -> SemanticVersion {
    var typed_version: SemanticVersion = attempt text.parse(raw, as: SemanticVersion) {
        malformed: NotAVersion
    }
    return typed_version
}

/// Whether a plugin's release fits the range a shop asks for.
function fits_shop(plugin_release: SemanticVersion, shop_wants: VersionRange) -> YesNo {
    return YesNo(semver.satisfies(plugin_release, shop_wants))
}

/// Whether an offered release is newer than the one installed.
function newer_than(installed_release: SemanticVersion, offered_release: SemanticVersion) -> YesNo {
    return YesNo(offered_release > installed_release)
}

/// Whether a release is offered to every shop: it has no pre-release.
function generally_available(plugin_release: SemanticVersion) -> YesNo {
    return YesNo(plugin_release.pre_release == none)
}

/// A release's version as its tag writes it.
function release_tag(plugin_release: SemanticVersion) -> FormText {
    return FormText(text.from(plugin_release))
}
```

| Line | What it does |
|---|---|
| `var typed_version: SemanticVersion = attempt text.parse(raw, as: SemanticVersion) {` | Reads a version someone typed. `v1.10.0` is `malformed` |
| `return YesNo(semver.satisfies(plugin_release, shop_wants))` | Whether the version is in the range, such as `^1.2.3` |
| `return YesNo(offered_release > installed_release)` | Whether it is newer |
| `return YesNo(plugin_release.pre_release == none)` | Reads one part: a full release has no pre-release |

```jadpo check project=software file=main.test.jadpo
test "versions follow SemVer's precedence, not their text" {
    var nine: SemanticVersion = attempt plugin_version("1.9.0")
    var ten: SemanticVersion = attempt plugin_version("1.10.0")
    var release_candidate: SemanticVersion = attempt plugin_version("1.10.0-rc.1")
    assert newer_than(nine, ten)
    assert newer_than(release_candidate, ten)
    assert not generally_available(release_candidate)
    assert release_tag(release_candidate) == "1.10.0-rc.1"
    assert plugin_version("v1.10.0") fails NotAVersion
}

test "a range takes a pre-release only where it names one" {
    var patch_release: SemanticVersion = attempt plugin_version("1.4.2")
    var beta_release: SemanticVersion = attempt plugin_version("2.0.0-beta.1")
    assert fits_shop(patch_release, "^1.2.3")
    assert not fits_shop(patch_release, "~1.2.3")
    assert not fits_shop(beta_release, "^1.2.3")
    assert not fits_shop(beta_release, ">=1.0.0")
    assert fits_shop(beta_release, ">=2.0.0-beta.0 <3.0.0")
}
```

### Which standard each type follows

| Type | Standard |
|---|---|
| `SemanticVersion` | SemVer 2.0.0, `1.2.3-alpha.1+build.5` |
| `VersionRange` | npm's range grammar, written one way: `^1.2.3`, `>=1.0.0 <2.0.0`, `1.2.x \|\| >=2.5.0-beta.1` |
| `GitRef` | what `git check-ref-format` accepts |
| `PackageUrl` | ECMA-427's canonical `pkg:` URL |
| `Cve` | the CVE programme's id |
| `SpdxLicence` | an SPDX expression over the SPDX licence list |
| `TraceId`, `SpanId`, `TraceParent` | W3C Trace Context |
| `LogLevel` | OpenTelemetry's six severities |
| `FileName`, `FilePath` | names and paths every common file system takes, written with `/` |
| `RegularExpression` | a pattern that `pattern:`'s linear-time engine takes |
| `ContainerImage` | the OCI distribution reference, with its registry and a tag or a digest |
| `Digest` | the OCI image specification |
| `Ulid` | the ULID specification's 26 characters |
| `IdempotencyKey` | what the `Idempotency-Key` header carries |
| `Doi` | the DOI Handbook's name |

None of them is personal data, and `type.standard_exists` matches none of them,
so a `{ major, minor, patch }` type of your own can stay.

### Versions

A `SemanticVersion` has a `major`, a `minor` and a `patch`, each a whole number
from 0 up, and a `pre_release` and a `build`, each text or `none`.

Its text has no `v` before it, and a number too large for an `Int` is
`malformed`. It is sent and shown as that text. It is stored as a column for
each part: `bigint` for the numbers, `text` or `NULL` for the rest.

`<` follows SemVer 2.0.0's precedence (§11):

- The numbers compare as numbers, so `1.10.0` comes after `1.9.0`.
- A pre-release comes before its release.
- The parts of a pre-release compare as numbers when they are numbers and in
  ASCII order when they aren't, numbers first.
- Build metadata is ignored, so neither of `1.0.0+a` and `1.0.0+b` is below the
  other. They still aren't equal, because `==` compares every part. Sorting,
  and a set's order, put them in order of that text.

A query can't order by a version, because its columns don't sort that way.

### Version ranges

A `VersionRange` is the range a package asks for, in npm's grammar, because
SemVer defines none. These are the forms it takes:

- comparisons: `<`, `<=`, `>`, `>=`, one space apart when all must hold;
- `~1.2.3` and `^1.2.3`;
- partial versions: `1.2`, `1.2.x`;
- hyphen ranges: `1.0.0 - 1.4.2`;
- `*` for any version;
- ` || ` between ranges, when either will do.

Each means what npm expands it to: `^0.2.3` is `>=0.2.3 <0.3.0-0`.

A range is read in one spelling only: no `v` or `=` before a version, no space
after an operator, `x` inside a version and `*` only on its own, and no build
metadata. It is held as its text, so two spellings of the same range, such as
`1.2` and `1.2.x`, are different values.

`semver.satisfies(version, range)` says whether a version is inside a range,
and never fails. As in npm and Cargo, a pre-release is inside only where the
range names a pre-release of the same major, minor and patch, among the
comparisons that must hold together. So `^1.2.3` never takes `2.0.0-beta.1`,
and `*` takes no pre-release.

### Types held as text

The other software types are held as text.

#### Source and packages

- **`GitRef`** is any name `git check-ref-format --allow-onelevel` accepts: a
  branch (`main`), a tag, a full ref (`refs/heads/main`) or a commit's full
  hash. A leading `/` or a `//` is refused. There is no limit on its length, as
  in git.
- **`PackageUrl`** is ECMA-427's canonical form: `pkg:` with no `//`, then a
  lower-case type.
  - Parts are percent-encoded only where §5.4 says, in upper-case hex, with
    none of `A-Z a-z 0-9 . - _ ~ :` encoded.
  - Qualifier keys are lower case and sorted, each once and with a value. A
    subpath has no `.`, `..` or empty segment.
  - A package type's own rules, such as npm's lower-case names, aren't checked.
- **`SpdxLicence`** is an SPDX 2.3 licence expression over the SPDX License
  List 3.29.0.
  - It takes each identifier as the list spells it, deprecated ones included,
    with `+`, `WITH` an exception on the list, `AND`, `OR`, parentheses, and
    `LicenseRef-` and `DocumentRef-` references.
  - Operators are upper case, words are one space apart, and there is no space
    inside parentheses.
  - `NONE` and `NOASSERTION` aren't expressions, and are refused.
- **`Cve`** is `CVE-`, a year from 1999, `-`, and a number of four digits, or
  of five to nineteen with no leading zero, in upper case.

#### Files and patterns

- **`FileName`** is a name every common file system takes:
  - 1 to 255 bytes of UTF-8;
  - no `/`, `\`, NUL or other control character, and none of Windows' `< > : "
    | ? *`;
  - not `.` or `..`, and no space or dot at the end, which Windows drops;
  - not a Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0` to `COM9`,
    `LPT0` to `LPT9`, with `¹²³`), in any case and with any extension, so
    `nul.txt` is refused.
- **`FilePath`** is `/` alone, or `FileName`s joined by `/`, with a leading `/`
  if it is absolute. A Windows path such as `C:\Users` is refused.
  - It is in its shortest form: no `.` or empty segment, `..` only at the start
    of a relative path, and no `/` at the end. It is at most 4096 bytes.
  - It says nothing about where files are kept: the [file
    stores](16-built-in-services.md#files) never make a key from a name.
- **`RegularExpression`** is a pattern that a type's `pattern:` takes
  ([Constraints](02-values-and-types.md#constraints)). So backreferences and
  lookaround are refused. It is matched against the whole text, and isn't
  empty.

#### Containers

- **`ContainerImage`** is an image's full reference, so each image has one text:
  - first a registry: a lower-case domain with a `.` or a port, an IP address,
    or `localhost`;
  - then the repository, in lower case;
  - then a tag, a digest or both.

  `nginx:1.27`, short for `docker.io/library/nginx:1.27`, is refused. So is a
  reference with neither a tag nor a digest, which would mean `latest`.
- **`Digest`** follows the OCI image specification. `sha256` and `blake3` are
  64 lower-case hex digits, and `sha512` is 128. Another algorithm passes when
  it fits the grammar.

#### Identifiers

- **`TraceId`** and **`SpanId`** are W3C Trace Context's IDs, in lower-case
  hexadecimal, never all zeros.
- **`TraceParent`** is the header that carries a trace from one service to the
  next. Only version `00` is read, the one version defined. Its flags are any
  two hex digits.
- **`Ulid`** is in upper case only, its first character at most `7`. Like every
  type held as text, it has no order.
- **`IdempotencyKey`** is what a client sends so that a repeated request isn't
  carried out twice. It is 1 to 255 printable ASCII characters, with no `"` or
  `\` and no space at either end. A UUID is recommended, not required.
- **`Doi`** identifies a paper or data set: `10.`, a registrant code of four to
  nine digits with any subdivisions, `/`, and a suffix of printable characters,
  its ASCII letters in lower case. `doi:` and resolver URLs are refused.

### Log levels

A **`LogLevel`** is an enum of OpenTelemetry's six severities: `trace`,
`debug`, `info`, `warn`, `error` and `fatal`. Its codes are their short names,
such as `INFO`, read in any case. It is stored by its code.

It has no order, because no enum has one yet.
[Telemetry](16-built-in-services.md#telemetry) knows the order itself when it
keeps "logs from `LogLevel.warn`".

## Groups with the baseline only
<!-- topic: groups-with-the-baseline-only -->

Many standard types are a value with a check and nothing more: an IBAN, a card
number, a barcode, an NHS number. They have no operations of their own. They
are built, checked, sent, stored and shown as every standard type is ([What
every standard type can do](#what-every-standard-type-can-do)).

Here a marketplace reads the account a seller types and a patient's NHS number
from a referral, and shows a card by its last four digits:

```jadpo check project=payment-numbers
type FormText = Text {}

type NotAnIban = Failure {
    kind: FailureKind.invalid_value
}

type NotAnNhsNumber = Failure {
    kind: FailureKind.invalid_value
}

/// The account a seller is paid into, as they typed it: checked by its
/// country's length and its mod-97 check digits.
function payout_account(raw: FormText) fails NotAnIban -> Iban {
    var account: Iban = attempt Iban(raw) {
        format: NotAnIban
    }
    return account
}

/// A patient's NHS number, as a referral sends it.
function patient_number(raw: FormText) fails NotAnNhsNumber -> NhsNumber {
    var number: NhsNumber = attempt text.parse(raw, as: NhsNumber) {
        malformed: NotAnNhsNumber
    }
    return number
}

/// An account as a statement prints it.
function account_label(account: Iban, viewer: Locale) -> PresentationText {
    return text.format(account, locale: viewer)
}

/// A card on file as a receipt shows it: its last four only.
function card_label(card: PaymentCardNumber, viewer: Locale) -> PresentationText {
    return text.format(card, locale: viewer)
}
```

| Line | What it does |
|---|---|
| `var account: Iban = attempt Iban(raw) {` | Checks an account's length for its country, and its check digits |
| `format: NotAnIban` | Building one fails by the rule `format` |
| `var number: NhsNumber = attempt text.parse(raw, as: NhsNumber) {` | Reads and checks a number |
| `malformed: NotAnNhsNumber` | Reading one fails with `malformed` |
| `return text.format(account, locale: viewer)` | Shows the account in groups of four |
| `return text.format(card, locale: viewer)` | Shows only the last four digits of a card |

```jadpo check project=payment-numbers file=main.test.jadpo
test "payment and identity numbers are checked as they are built" {
    var account: Iban = attempt payout_account("GB29NWBK60161331926819")
    assert account == Iban("GB29NWBK60161331926819")
    assert payout_account("GB29NWBK60161331926818") fails NotAnIban
    assert payout_account("GB29 NWBK 6016 1331 9268 19") fails NotAnIban
    var patient: NhsNumber = attempt patient_number("9434765919")
    assert patient == NhsNumber("9434765919")
    assert patient_number("9434765918") fails NotAnNhsNumber
}

test "they are shown as they are printed" {
    var account: Iban = Iban("GB29NWBK60161331926819")
    assert account_label(account, Locale.en_gb) == "GB29 NWBK 6016 1331 9268 19"
    assert card_label(PaymentCardNumber("4242424242424242"), Locale.en_gb) == "•••• 4242"
    assert text.format(NhsNumber("9434765919"), locale: Locale.en_gb) == "943 476 5919"
}
```

### Checks beyond a pattern

Most of these types are checked against a pattern alone. These check something
a pattern can't, such as a check digit:

| Group | Validators beyond a pattern |
|---|---|
| People and contact | `PhoneNumber` (E.164 per country), `PostalCode` (per country), `PostalAddress` and `PersonName` (CLDR order for `text.format`) |
| Places | `CountrySubdivision` against ISO 3166-2, `UnLocode` by its pattern and its country, not against its list |
| Payment and identity numbers | `Iban` (mod-97), `PaymentCardNumber` (Luhn), `UkSortCode` and `UkAccountNumber` (patterns, not Vocalink's modulus check), `AbaRoutingNumber`, `Lei`, `Isin`, `NhsNumber` (mod-11), `UkNationalInsuranceNumber` (prefix rules) |
| Tax and identity documents | `VatNumber`, `TaxId`, `PassportNumber`, `DrivingLicenceNumber` and `IdentityDocument`, each number by its country's published form and check digit (VIES, the OECD's and the EU's TIN pages, each issuer's own), by length where a country publishes none |
| Commerce and logistics | `Ean13`, `UpcA`, `Isbn`, `Sscc` (GS1 check digits), `Vin` (check digit, for North American manufacturers), `ContainerNumber` (ISO 6346) |
| Health | `SnomedConcept` (Verhoeff); `Icd10Code` by pattern, not against the classification |
| Travel | `IataAirport`, `IcaoAirport`, `IataAirline` by pattern, not against their lists |
| Other | `Orcid` (ISO 7064 MOD 11-2), `Mpan` (Elexon's check digit) |

### Payment and identity numbers

Seventeen payment and identity numbers are held as text: `PaymentCardNumber`,
`CardBin`, `PaymentReference`, `InvoiceNumber`, `Iban`, `Bic`, `UkSortCode`,
`UkAccountNumber`, `AbaRoutingNumber`, `Lei`, `Isin`, `UkUtr`,
`UkCompanyNumber`, `UkNationalInsuranceNumber`, `UsSsn`, `UsEin` and
`NhsNumber`.

#### Reading and building one

Only the electronic form is read: upper case, with no spaces or dashes. That is
`GB29NWBK60161331926819` for an IBAN, `089999` for a sort code and `123456789`
for an SSN or an EIN. A form or a printed page often has spaces, so take them
out first, with `text.replace`.

Each is a type built on `Text`, so everything [Values and
types](02-values-and-types.md) says of text applies. It is sent as a string,
stored in a `text` column, compared with `==`, and checked when you compile if
you write it out. You can build a type of your own on one: `type SterlingIban =
Iban { pattern: "GB.*" }`.

Text that isn't valid breaks the rule `format`, as text that isn't an `Email`
does. `text.parse` fails only as `malformed`. `text.from` is `type.mismatch`,
because the value is text already. None has an order.

#### Showing one to people

`text.format` gives the printed form, the same in every locale:

| Type | Shown as |
|---|---|
| `Iban` | Groups of four: `GB29 NWBK 6016 1331 9268 19` |
| `UkSortCode` | Pairs with dashes: `08-99-99` |
| `UkNationalInsuranceNumber` | Pairs: `AB 12 34 56 C` |
| `NhsNumber` | Groups of 3, 3 and 4: `943 476 5919` |
| `UsEin` | 2 digits, then 7 |
| `PaymentCardNumber` | Its last four only: `•••• 4242` |
| `UsSsn` | Its last four only: `•••-••-6789` |
| The others | As they are |

The last four digits are as much of a card number as PCI DSS lets a page show.
Code that must show the whole number already has it as text.

#### Personal data

These types carry a [personal data
category](15-personal-data.md#marking-personal-fields), whatever field holds
them:

- `financial` for a card number, an IBAN and a UK account number;
- `government_id` for a National Insurance number, an SSN and a UTR;
- `health` for an NHS number.

A field of such a type is treated as marked with that category. It is hashed in
logs, and when the category is sensitive it is kept out of caches and its reads
are recorded ([Personal data](15-personal-data.md#what-is-built)). The [check
of what reaches a model](21-ai.md#personal-data-sent-to-a-model) reads the
category too. A failed assertion in `jadpo test` does show the value it
compared, which is test data.

#### What each check covers

| Type | What is checked |
|---|---|
| `Iban` | Its check digits (mod 97), and its length for its country, from SWIFT's registry. A country the registry adds later is refused until a release adds it |
| `Lei` | Its check digits (ISO 7064 mod 97-10) |
| `PaymentCardNumber` | Its check digit (Luhn) |
| `Isin` | Its check digit (Luhn, with letters as numbers) |
| `AbaRoutingNumber` | Its 3-7-1 checksum |
| `NhsNumber` | Its check digit (mod 11). A check digit of 10 is never issued |
| `UkNationalInsuranceNumber` | HMRC's rules for the prefix, and a suffix of A to D |
| `Bic` | Its country, the fifth and sixth letters: a current ISO 3166-1 code, or Kosovo's `XK`, which SWIFT uses. So `YU`, which was withdrawn, is refused |

The rest are patterns:

- a card BIN of 6 or 8 digits;
- a payment reference of up to 18 of the characters Bacs allows;
- an invoice number of 1 to 200 characters, with no control character and no
  space at either end;
- a sort code, an account number, a UTR, a company number and an EIN;
- an SSN, except the areas, groups and serials the SSA never issues.

The UK's modulus check needs a sort code and an account number together, so
`BankAccount` makes it ([Bank accounts](#bank-accounts)).

#### Values to test with

For your own tests, use values a scheme publishes: SWIFT's registry IBANs,
Stripe's test cards, the NHS Number standard's example and its 999 range,
Vocalink's modulus test cases and GLEIF's LEIs. Each type's page says whether
its example is published or made up to the rules.

## Cards and identity documents
<!-- topic: cards-and-identity-documents -->

Use these types for a card's brand and last four digits, its expiry, a VAT
number or tax ID, a passport or a driving licence. Each number is checked
against its country's published form. The ones that identify a person are shown
masked.

Here a card number is cut down to its brand and last four digits. Save this as
`main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=cards-first
test "a card is kept as its brand and last four digits" {
    var card: PaymentCardNumber = "4242424242424242"
    assert text.format(money.mask(card), locale: Locale.en_gb) == "Visa •••• 4242"
}
```

`money.mask` works the brand out from the number's first digits.
`PaymentCardNumber`, `Locale`, `money.` and `text.` are built in, so there is
nothing to declare.

### A card, a VAT number and a passport

Here a shop keeps the part of a card it is allowed to, checks a supplier's VAT
number, and shows a traveller's document:

```jadpo check project=cards-and-documents
type FormText = Text {}

type NotAVatNumber = Failure {
    kind: FailureKind.invalid_value
}

/// What the shop keeps of a card: its brand and last four.
function card_on_file(card: PaymentCardNumber) -> MaskedCardNumber {
    return money.mask(card)
}

/// A supplier's VAT number as its invoice prints it, with its country's
/// code.
function supplier_vat(raw: FormText) fails NotAVatNumber -> VatNumber {
    var number: VatNumber = attempt text.parse(raw, as: VatNumber) {
        malformed: NotAVatNumber
        number_of_country: NotAVatNumber
    }
    return number
}

/// A card on file as a receipt shows it.
function card_label(card: MaskedCardNumber, viewer: Locale) -> PresentationText {
    return text.format(card, locale: viewer)
}

/// A document as a booking shows it: its number's last four.
function document_label(held_document: IdentityDocument, viewer: Locale) -> PresentationText {
    return text.format(held_document, locale: viewer)
}
```

| Line | What it does |
|---|---|
| `return money.mask(card)` | Gives a `MaskedCardNumber`, safe to keep |
| `var number: VatNumber = attempt text.parse(raw, as: VatNumber) {` | Reads a VAT number, its country's code first |
| `malformed: NotAVatNumber` | The text isn't a VAT number at all |
| `number_of_country: NotAVatNumber` | It doesn't fit its country's form |
| `return text.format(held_document, locale: viewer)` | Shows only the last four of the document's number |

```jadpo check project=cards-and-documents file=main.test.jadpo
test "a card is kept as its brand and last four" {
    var stored_card: MaskedCardNumber = card_on_file(PaymentCardNumber("4242424242424242"))
    assert stored_card == MaskedCardNumber {
        brand: CardBrand.visa
        last_four: "4242"
    }
    assert card_label(stored_card, Locale.en_gb) == "Visa •••• 4242"
    var charge_card: MaskedCardNumber = card_on_file(PaymentCardNumber("378282246310005"))
    assert charge_card.brand == CardBrand.american_express
    var runs_until: CardExpiry = CardExpiry {
        year: 2028
        month: 12
    }
    assert text.from(runs_until) == "2028-12"
    assert text.format(runs_until, locale: Locale.en_gb) == "12/28"
}

test "a VAT number fits its country's form" {
    var supplier: VatNumber = attempt supplier_vat("DE143454214")
    assert supplier.country == Country.de
    assert supplier_vat("DE143454215") fails NotAVatNumber
    var greek_supplier: VatNumber = attempt supplier_vat("EL094259216")
    assert greek_supplier.country == Country.gr
    assert supplier_vat("GR094259216") fails NotAVatNumber
}

test "an identity document is shown by its number's last four" {
    var passport: IdentityDocument = IdentityDocument {
        kind: IdentityDocumentKind.passport
        country: Country.fr
        number: "12AB34567"
        expires: "2031-05-31"
    }
    assert document_label(passport, Locale.fr_fr) == "•••• 4567"
}
```

A number written out with its country is checked when you compile. A French
passport number is two digits, two letters and five digits, so this one is
refused:

```jadpo check project=passport-form expect=type.invalid_literal
/// The passport a traveller showed at the desk.
function shown_at_desk() -> PassportNumber {
    return PassportNumber {
        country: Country.fr
        number: "123456789"
    }
}
```

```text output
error: This `PassportNumber` breaks its rule `number_of_country`
 --> main.jadpo:5:17
  |
5 |         number: "123456789"
  |                 ^^^^^^^^^^^ not a number of the document's country
  reason: A `PassportNumber`'s `number` is in the form its `country`'s passport office writes. A literal is checked while compiling.
  next: Write a number in the country's form, or change `country` (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

### Cards

- **`MaskedCardNumber`** is what a shop may keep of a card once its payment
  provider has the number: `last_four`, and `brand`, which is `none` for a card
  no listed scheme issued. It is shown as `Visa •••• 4242`, or `•••• 1234` with
  no brand. It has no single text form. It is sent as its parts and stored as a
  column for each. It is `financial` personal data.
- **`money.mask(card)` makes one.** You can't write `MaskedCardNumber(card)`,
  because that form converts only between types held the same way ([Creating
  values](02-values-and-types.md#creating-values)). The brand comes from the
  longest issuer range the number starts with.
- **`CardBrand`** is American Express, Diners Club, Discover, JCB, Maestro,
  Mastercard, UnionPay or Visa. Its code is its own name, `american_express`,
  and it is shown by the scheme's name in every locale. It isn't personal data.
- **`CardExpiry`** is a `year` from 2000 to 2099 and a `month`. Its text is
  `2028-12`, the only form read, and it is shown as the card prints it,
  `12/28`. It is sent as its text and stored in two `integer` columns. It is
  `financial` personal data. No operation says whether a card has expired on a
  given day.

### Document numbers

A document's number is in upper case with no spaces or punctuation, and fits
its country's published form. The rule is `number_of_country`, or
`number_of_kind_and_country` for an `IdentityDocument`:

- A literal that writes the kind and the country is checked when you compile.
- One built from other values needs `attempt`.
- In text and JSON, a number that doesn't fit breaks the rule by name.

Where a country publishes no form, any number within the type's bounds is
taken: 1 to 25 capitals and digits, or 2 to 15 for a VAT number. So a number is
never refused for its country alone. Later releases add countries as they
publish their forms.

### VAT numbers and tax ids

**`VatNumber`** is a `Country` and its number, written with the country's code
first: `GB980780684`. Greece's code here is `EL`, so `GR...` is malformed.
Northern Ireland's `XI` isn't a country code, so a trader there uses its `GB`
number.

It is sent as that text, stored as a column for each part, and shown as it is,
because a business prints it on its invoices. It isn't personal data.

| Countries | What is checked |
|---|---|
| The 27 EU members | The form in the table of VIES, the EU's checking service. Germany's and France's check digits and Ireland's check letter are checked too. The other countries' aren't, because the Commission doesn't publish how. A French key with a letter is unchecked, and Ireland's old numbers with `+` or `*` aren't read |
| United Kingdom | HMRC's form and check digits, the newer 9755 kind included. A branch's three digits are unchecked |
| Norway, Switzerland | The organisation number's check digit, with the suffix `MVA` or `MWST` |
| Australia | The ABN and its check |

**`TaxId`** is a `Country` and its number, and doesn't say which scheme it is
from. If your code needs one scheme, use that scheme's type: `UkUtr`, `UsSsn`
or `UsEin`. A number fits any of its country's forms:

| Country | Takes |
|---|---|
| United Kingdom | A UTR, unchecked because HMRC publishes no check, or a National Insurance number |
| Germany | The tax identification number, with its rule on repeated digits |
| France | The numéro fiscal |
| Ireland | The PPS number |
| United States | An SSN, ITIN or EIN, by the prefixes the IRS assigns |
| India | The PAN |
| Australia | The tax file number. The older eight-digit kind is checked only for its length |
| Canada | The SIN, with its Luhn check |

### Passports, licences and identity documents

**`PassportNumber`** and **`DrivingLicenceNumber`** are each a `Country` and a
number.

| Country | Passport | Driving licence |
|---|---|---|
| United Kingdom | Nine digits | Great Britain's by DVLA's pattern, Northern Ireland's eight digits |
| Germany | Nine of its 26 allowed characters | Eleven characters, the check digit unchecked |
| United States | Nine digits, or a letter and eight | No national form, so the bounds above |
| France, Ireland | The form their offices state | None published, so the bounds above |
| India | The form its office states | Fifteen characters |
| Canada, Japan | The form their offices state | The bounds above |

**`IdentityDocument`** has a `kind`, a `country`, a `number`, and the day it
`expires`, which may be `none`: Spain's identity card for someone over 70 never
expires. The kind is an `IdentityDocumentKind`: `passport`, `identity_card`,
`driving_licence` or `residence_permit`, shown as its code.

Its number is checked by its kind and country. That covers the passports and
licences above, Germany's identity card, Ireland's Passport Card, and India's
Aadhaar number with its check digit. The United Kingdom, the United States and
France publish no form for an identity card, and no country does for a
residence permit.

### Masking, test values and shapes

**Masking.** `text.format` shows only the last four of a `TaxId`, a
`PassportNumber`, a `DrivingLicenceNumber` and an `IdentityDocument`: `••••
6789`. Each is `government_id` personal data. Code that must show the whole
number reads `number`.

**Values to test with.** Use ones an issuer publishes: DVLA's licence examples,
the EU's TIN samples, the OECD's PAN, the ATO's own ABN and Stripe's test
cards.

**No shapes.** `type.standard_exists` matches none of these types, because `{
country, number }` is too common in an app's own types.

The other money types are under [Money and payments](#money-and-payments), and
`BankAccount` under [Bank accounts](#bank-accounts).

## Names, addresses and countries
<!-- topic: names-addresses-and-countries -->

Use these types for people's names, postal addresses and email addresses, and
for lists every app needs, such as countries and languages. Each list is a
built-in enum. You read it by its code and show it by its name in the reader's
language.

Here is a country. Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=people-first
test "a country is written by its code and shown by its name" {
    assert text.from(Country.de) == "DE"
    assert text.format(Country.de, locale: Locale.en_gb) == "Germany"
    assert text.format(Country.de, locale: Locale.de_de) == "Deutschland"
}
```

`text.from` gives the code, and `text.format` gives the name in the reader's
language. `Country`, `Locale` and `text.` are built in, so there is nothing to
declare.

### Labels, greetings and country codes

Here a shop prints a parcel's label for the person who packs it, greets
customers by name, and reads three-letter country codes from a supplier's file:

```jadpo check project=people-and-places
type FileText = Text {}

type UnknownCountry = Failure {
    kind: FailureKind.invalid_value
}

/// A parcel's label, as its packer reads an address: in the order of the
/// parcel's country for the packer's language.
function parcel_label(parcel_to: PostalAddress, packer: Locale) -> PresentationText {
    return text.format(parcel_to, locale: packer)
}

/// A customer's name as a greeting writes it in the reader's language.
function greeting_name(customer: PersonName, viewer: Locale) -> PresentationText {
    return text.format(customer, locale: viewer)
}

/// The country a supplier's file gives by its three-letter code.
function supplier_country(raw: FileText) fails UnknownCountry -> Country {
    var made_in: Country = attempt text.parse(raw, as: Country, form: CodeForm.alpha3) {
        malformed: UnknownCountry
    }
    return made_in
}
```

| Line | What it does |
|---|---|
| `return text.format(parcel_to, locale: packer)` | Lays the address out in its country's order |
| `return text.format(customer, locale: viewer)` | Puts the name in the order the reader's language uses |
| `var made_in: Country = attempt text.parse(raw, as: Country, form: CodeForm.alpha3) {` | Reads a three-letter code. Without `form:` it reads the two-letter one |
| `malformed: UnknownCountry` | No country has that code |

```jadpo check project=people-and-places file=main.test.jadpo
test "an address is in its country's order for the reader" {
    var jp_parcel: PostalAddress = PostalAddress {
        lines: ["丸の内2-7-2"]
        locality: "千代田区"
        region: "東京都"
        postal_code: "100-8994"
        country: Country.jp
    }
    assert parcel_label(jp_parcel, Locale.ja_jp) == "〒100-8994\n東京都千代田区\n丸の内2-7-2"
    assert parcel_label(jp_parcel, Locale.en_gb) == "丸の内2-7-2\n千代田区, 東京都\n100-8994\nJapan"
    var de_parcel: PostalAddress = PostalAddress {
        lines: ["Platz der Republik 1"]
        locality: "Berlin"
        region: none
        postal_code: "11011"
        country: Country.de
    }
    assert parcel_label(de_parcel, Locale.de_de) == "Platz der Republik 1\n11011 Berlin"
    assert parcel_label(de_parcel, Locale.en_us) == "Platz der Republik 1\n11011 Berlin\nGermany"
}

test "a name is in the order the reader's language gives" {
    var countess: PersonName = PersonName {
        given: "Ada"
        family: "Lovelace"
    }
    assert greeting_name(countess, Locale.en_gb) == "Ada Lovelace"
    assert greeting_name(countess, Locale.hu_hu) == "Lovelace Ada"
    var yamada: PersonName = PersonName {
        given: "太郎"
        family: "山田"
    }
    assert greeting_name(yamada, Locale.en_gb) == "山田太郎"
}

test "a closed list reads its codes and its other code systems" {
    var made_in: Country = attempt supplier_country("gbr")
    assert made_in == Country.gb
    assert supplier_country("UK") fails UnknownCountry
    assert text.from(Country.in) == "IN"
    assert text.from(Country.gb, form: CodeForm.numeric) == "826"
    assert text.format(Country.gb, locale: Locale.fr_fr) == "Royaume-Uni"
    assert text.format(Language.ja, locale: Locale.en_gb) == "Japanese"
    assert list.count(Country.all) == 249
}
```

### Storing a name and an address

A name and an address are stored as a column for each part, so a query can read
a town or a country as it reads any column:

```jadpo check project=recipient-addresses file=app.jadpo hidden
application {}
```

```jadpo check project=recipient-addresses file=domains/mailroom/entities/recipient.jadpo migrate=initial
/// Someone the mailroom sends parcels to.
entity Recipient {
    id: Uuid
    name: PersonName  // columns `name_given` and `name_family`
    ship_to: PostalAddress  // a column per part, its lines a `text[]`
    citizen_of: Nationality?  // its code, `IN`
}
```

```jadpo check project=recipient-addresses file=domains/mailroom/actions/enrol.jadpo hidden
use mailroom/entities { Recipient }

/// Enrols a recipient with the address the mailroom sends to.
action enrol(name: PersonName, ship_to: PostalAddress, citizen_of: Nationality?) -> Recipient {
    return Recipient.create {
        set: {
            name: name
            ship_to: ship_to
            citizen_of: citizen_of
        }
    }
}
```

```jadpo check project=recipient-addresses file=domains/mailroom/actions/readdress.jadpo hidden
use mailroom/entities { Recipient }

/// Sends a recipient's parcels to a new address.
action readdress(recipient: Recipient, new_address: PostalAddress) -> Recipient {
    return Recipient.update(recipient) {
        set: {
            ship_to: new_address
        }
    }
}
```

```jadpo check project=recipient-addresses file=domains/mailroom/actions/enrol.test.jadpo
use mailroom/entities { Recipient }
use mailroom/actions { readdress }

test "a name and an address are kept part by part" {
    var enrolled: Recipient = enrol(
        PersonName {
            given: "Mary"
            family: none
        },
        PostalAddress {
            lines: ["Flat 2", "14 Rue de Rivoli"]
            locality: "Paris"
            region: none
            postal_code: "75004"
            country: Country.fr
        },
        Nationality.in
    )
    var read_back: Recipient = attempt Recipient.get(enrolled.id)
    assert read_back.name == enrolled.name
    assert read_back.ship_to == enrolled.ship_to
    assert read_back.citizen_of == Nationality.in
    var readdressed: Recipient = readdress(
        read_back,
        PostalAddress {
            lines: ["2-7-2 Marunouchi"]
            locality: "Chiyoda-ku"
            region: "Tokyo"
            postal_code: "100-8994"
            country: Country.jp
        }
    )
    var kept_after: Recipient = attempt Recipient.get(enrolled.id)
    assert kept_after.ship_to == readdressed.ship_to
}
```

### The lists, and where they come from

Each list comes with the release:

| List | What it holds |
|---|---|
| `Country` | ISO 3166-1's 249 assigned codes, with their three-letter and numeric codes. Reserved and user-assigned codes (`AC`, `CP`, `CQ`, `DG`, `EA`, `IC`, `TA`, `XK`) are left out. Eleven are retired: `AN`, `BU`, `CS`, `DD`, `FX`, `NT`, `SU`, `TP`, `YD`, `YU`, `ZR` |
| `CountrySubdivision` | ISO 3166-2's 5,027 codes, 626 of them retired |
| `Language` | ISO 639-1's 183 codes, with their three-letter ISO 639-2/T codes. `in`, `iw`, `ji`, `jw` and `mo` are retired. A language with only a three-letter code isn't in the list |
| `WritingScript` | ISO 15924's 224 codes, without the private-use ones, and their numbers |
| `Continent` | UN M49's five regions, and Antarctica. The Americas are one region. Its code is its own name, and M49's number is its numeric form |
| `TextDirection` | What `locale.direction` gives: `ltr` or `rtl`, as in HTML's `dir` |
| `Nationality` | `Country`'s codes and names, as a passport names a nationality by its country |
| `Currency` | Also holds the six codes withdrawn since 2021, retired: `ANG`, `BGN`, `CUC`, `HRK`, `SLL`, `ZWL` |

Countries, their subdivisions and the names of both come from CLDR 48.2.
Languages and scripts are as published on 2026-10-18.

### Closed lists are enums

A standard type is an enum when an authority publishes its list, the list is
closed, and it rarely changes, as with `Locale`, `Zone` and `Weekday`. A huge
or fast-changing list stays text with a pattern: `IataAirport`, `PostalCode`,
`HsCode`, `UnLocode`, `Icd10Code`, `SpdxLicence`, `Emoji`. Some of those are
also checked against their list, where this page says so. A list its owner
licenses never is ([Checking a code against its
list](#checking-a-code-against-its-list)).

- `HttpStatus` stays a number, because an unknown code is still a status.
- `CallingCode` stays text, because its codes are digits.

Jadpo doesn't match names such as "England" or "UK" to codes. Which name means
which code is a judgement, and it differs by language: England is
`CountrySubdivision.gb_eng`, not a country. For a form, offer a dropdown built
from `.all`. If an import needs to match names, a package can.

### Variants and `.all`

A variant is its code in lower case with `_` for `-`:
`CountrySubdivision.gb_eng`. A code that is `all` takes a `_` at the end:
`Currency.all_`. Any other reserved word is a variant as it is: `Country.in`,
`Language.or`.

**`.all`** gives an enum's variants as a `List`, in the enum's order, which for
these lists is by code. Retired codes are left out, so a dropdown never offers
Yugoslavia. On an enum whose variants carry data, `.all` is
`type.unknown_enum_variant`. An enum of yours can't have a variant called `all`
(`type.reserved_variant_name`).

### Retired codes

Writing a retired code as a value, in a comparison too, is
`type.variant_retired`. If your code still needs one, decline the rule, and
give the reason. A `match` arm on a retired code is fine, because it only
reads, and a `match` lists every variant anyway ([Match](03-logic.md#match)).

### Reading codes: `form:`

`form:` picks which of a list's kinds of code to read or write:
`CodeForm.alpha3` for three letters, `CodeForm.numeric` for digits. Write it
out in the call. A variable there is `type.mismatch`, and a form the type has
no codes in is `type.temporal_option_unused`.

`text.parse` reads a code in any case. Where a retired code and a current one
are the same in that form, you get the current one: `ind` is `Language.id`, not
`Language.in`.

In a request, JSON, a CSV cell or a setting, a standard enum's code is also
read in any case, and written back in its proper case. An unknown code is
`invalid_value` naming the field, with the rule `variant`. Spaces and other
spellings are refused.

### Stored and shown

**Stored:** a list's column holds its code, such as `GB`. An object is stored
as a column for each part, named `<field>_<part>`, which may be `NULL` where
the part may be `none`. A `PostalAddress`'s lines are a `text[]` column, and
its country is its code.

**Shown:** a country, a continent, a language and a script are shown by their
name in the reader's language. A subdivision and a retired code are shown by
their English name in every locale.

### People's names

**`PersonName`** is a `given` name and, where the person has one, a `family`
name. A single name is a given name. It has no single text form, and is sent as
its parts.

`text.format` puts the name in the right order, by CLDR's formal pattern:

- When the name is in the reader's script, it follows the reader's language.
  Otherwise it follows the likeliest language for the name's script.
- The reader's language decides which part comes first.
- The name's own language decides the space between them: none in Japanese.

### Addresses

**`PostalAddress`** has its `lines` as written, then a `locality`, a `region`
and a `postal_code`, each one line that may be `none`, and a `country`. The
region is text as the envelope writes it, not a `CountrySubdivision`. Put
anything smaller than a locality, or a sorting code, in the lines. Keep the
recipient's name in a field of your own.

`text.format` lays it out in its country's format, from the data behind
Google's libaddressinput:

- A reader of one of the country's languages gets the country's own format, and
  anyone else its Latin-script format.
- Text between two fields appears only where the fields beside it are there.
- The country's name comes last, for a reader in another country.
- Nothing is put in capitals.

**`EmailWithName`** is a name, which may be `none`, and an `Email`. Its text is
`Ada Lovelace <ada@example.com>`, as RFC 5322 and RFC 6532 write it, and only
that is read. The name is quoted only where it must be, and an address with no
name is written alone. It is sent as its parts.

### Lines and other text

**A line** is 1 to 200 characters with no control character and no space at
either end. A literal is checked when you compile.

These are held as text:

- `GivenName` and `FamilyName` are a line;
- `Username` is `[a-z0-9_.-]{1,64}`;
- `PhoneExtension` is up to 20 digits;
- `Uprn`, a UK property's reference number, is 1 to 12 digits with no leading zero.

### Personal data and shapes

| Category | Types |
|---|---|
| `identifying` | A name, a given or family name, a username |
| `contact` | An email address, with or without a name, a postal address, a phone extension, a UPRN |
| `demographic` | A nationality |

The lists of places aren't personal data. Erasure clears a name, a given or
family name, an email address with or without a name, a phone number and a
postal address even with no `personal:` ([Contact details and names need no
mark](15-personal-data.md#contact-details-and-names-need-no-mark)). It clears
the others only when you mark them.

**No shapes:** `type.standard_exists` matches none of the objects, because `{
name, email }` and `{ first_name, last_name }` are too common in an app's own
types.

## Phone numbers and postal codes
<!-- topic: phone-numbers-and-postal-codes -->

People type phone numbers and postcodes in many ways. These types read what
they type, given the country they typed it in, and keep it in one form.

Here a shop reads a customer's phone number and postcode, and shows the number
to its staff as they would dial it:

```jadpo check project=phones-and-postcodes
type TypedText = Text {}

type PhoneUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type PostcodeUnreadable = Failure {
    kind: FailureKind.invalid_value
}

/// A customer's phone number as they typed it in their country: national
/// or international, with any spaces and brackets.
function typed_phone(raw: TypedText, typed_in: Country) fails PhoneUnreadable -> PhoneNumber {
    var phone: PhoneNumber = attempt text.parse(raw, as: PhoneNumber, country: typed_in) {
        malformed: PhoneUnreadable
    }
    return phone
}

/// A customer's postcode as they typed it, in their country's own form.
function typed_postcode(raw: TypedText, typed_in: Country) fails PostcodeUnreadable -> PostalCode {
    var postcode: PostalCode = attempt text.parse(raw, as: PostalCode, country: typed_in) {
        malformed: PostcodeUnreadable
    }
    return postcode
}

/// A number as someone in the staff_locale's region dials it.
function dialled_as(phone: PhoneNumber, staff_locale: Locale) -> PresentationText {
    return text.format(phone, locale: staff_locale)
}
```

| Line | What it does |
|---|---|
| `var phone: PhoneNumber = attempt text.parse(raw, as: PhoneNumber, country: typed_in) {` | Reads a number as people write it in that country |
| `var postcode: PostalCode = attempt text.parse(raw, as: PostalCode, country: typed_in) {` | Reads a postcode in that country's form |
| `return text.format(phone, locale: staff_locale)` | Shows the number as it is dialled from the reader's region |

```jadpo check project=phones-and-postcodes file=main.test.jadpo
test "a phone number is read as it is typed and kept in E.164" {
    var mobile: PhoneNumber = attempt typed_phone("07400 123456", Country.gb)
    assert mobile == PhoneNumber("+447400123456")
    var from_abroad: PhoneNumber = attempt typed_phone("+44 (0)7400 123456", Country.fr)
    assert from_abroad == mobile
    assert typed_phone("07400 12345", Country.gb) fails PhoneUnreadable
    assert typed_phone("07400 123456", Country.us) fails PhoneUnreadable
}

test "a phone number is shown as the staff_locale's region dials it" {
    var mobile: PhoneNumber = PhoneNumber("+447400123456")
    assert dialled_as(mobile, Locale.en_gb) == "07400 123456"
    assert dialled_as(mobile, Locale.fr_fr) == "+44 7400 123456"
    assert dialled_as(PhoneNumber("+12015550123"), Locale.en_us) == "(201) 555-0123"
}

test "a postcode is in its country's form" {
    var royal_code: PostalCode = attempt typed_postcode("sw1a1aa", Country.gb)
    assert royal_code == PostalCode("SW1A 1AA")
    var us_code: PostalCode = attempt typed_postcode("221621010", Country.us)
    assert us_code == PostalCode("22162-1010")
    assert typed_postcode("75004", Country.gb) fails PostcodeUnreadable
    assert typed_postcode("2A004", Country.fr) fails PostcodeUnreadable
}
```

`PhoneNumber`, `CallingCode`, `PostalCode` and `UnLocode` are held as text and
checked as they are built. None has an order.

### Phone numbers

A **`PhoneNumber`** is kept in E.164, the international form with no spaces:
`+447400123456`. It must be a number its region really uses, of the right
length for its kind (fixed line, mobile, freephone and so on). It is `contact`
personal data.

The data is from libphonenumber v9.0.41 (2026-10-08), and the check is its
`isValidNumber`. A range a regulator opens later is refused until a release
brings newer data.

#### Reading a number

On its own, `text.parse` reads only E.164. To read a number as people write it,
give **`country:`**, the `Country` it was typed in. Then it reads:

- a national number, `07400 123456`;
- an international number after `+` or the prefix dialled from that country,
  `00 44 ...` or `011 44 ...`;
- a national prefix written after the country code, `+44 (0)7400 ...`, which it
  leaves out;
- spaces, dashes, dots, slashes and brackets anywhere.

A number from another region with the same calling code is taken, such as a
Jersey number typed in Britain. Text with an extension is `malformed`: keep
that in a `PhoneExtension`. `country:` on a type other than `PhoneNumber` and
`PostalCode` is `type.temporal_option_unused`.

#### Showing a number

`text.format` picks the form from the locale. A reader whose region has the
number's calling code gets the national form, `07400 123456`. Anyone else gets
the international one, `+44 7400 123456`.

A **`CallingCode`** is a code with its `+`: `+44`, `+1` for the whole North
American plan, or a code no country has, such as `+800`. It isn't personal
data.

### A number's country and kind

A type built on `PhoneNumber` can take only some numbers. Here a shop texts
only UK mobiles, and calls any UK number:

```jadpo check project=phone-kinds
type TypedText = Text {}

/// Any number in the UK and the Crown Dependencies.
type UkPhone = PhoneNumber {
    countries: [Country.gb, Country.je, Country.gg, Country.im]
}

/// A mobile in Great Britain and Northern Ireland, the only numbers the
/// shop texts.
type UkMobile = PhoneNumber {
    countries: [Country.gb]
    kinds: [PhoneKind.mobile]
}

type PhoneUnreadable = Failure {
    kind: FailureKind.invalid_value
}

type NotAUkMobile = Failure {
    kind: FailureKind.invalid_value
}

type NotAUkNumber = Failure {
    kind: FailureKind.invalid_value
}

/// A mobile number as a customer typed it in the UK.
function typed_mobile(raw: TypedText) fails PhoneUnreadable, NotAUkMobile -> UkMobile {
    var texted: UkMobile = attempt text.parse(raw, as: UkMobile, country: Country.gb) {
        malformed: PhoneUnreadable
        countries: NotAUkMobile
        kinds: NotAUkMobile
    }
    return texted
}

/// A number the shop already holds, as one it may call.
function uk_number_of(number: PhoneNumber) fails NotAUkNumber -> UkPhone {
    var uk: UkPhone = attempt UkPhone(number) {
        countries: NotAUkNumber
    }
    return uk
}
```

| Line | What it does |
|---|---|
| `countries: [Country.gb, Country.je, Country.gg, Country.im]` | Takes only numbers of these countries |
| `kinds: [PhoneKind.mobile]` | Takes only these kinds of number |
| `var texted: UkMobile = attempt text.parse(raw, as: UkMobile, country: Country.gb) {` | Reads the number, then checks the type's rules |
| `countries: NotAUkMobile` | It is a phone number, but another country's |
| `kinds: NotAUkMobile` | It is a phone number, but not a mobile |
| `var uk: UkPhone = attempt UkPhone(number) {` | Narrows a number the shop already holds |

```jadpo check project=phone-kinds file=main.test.jadpo
test "a number's calling code, country and kind" {
    var island_number: PhoneNumber = PhoneNumber("+447797712345")
    assert phones.calling_code(island_number) == CallingCode("+44")
    assert phones.region(island_number) == Country.je
    assert phones.kind(island_number) == PhoneKind.mobile
    assert phones.region(PhoneNumber("+80012345678")) == none
    assert phones.kind(PhoneNumber("+80012345678")) == PhoneKind.toll_free
    assert phones.kind(PhoneNumber("+12015550123")) == PhoneKind.fixed_line_or_mobile
}

test "a narrowed type takes only its numbers" {
    var texted: UkMobile = attempt typed_mobile("07400 123456")
    assert texted == UkMobile("+447400123456")
    assert typed_mobile("0121 234 5678") fails NotAUkMobile
    assert typed_mobile("07797 712345") fails NotAUkMobile
    assert typed_mobile("07400 12345") fails PhoneUnreadable
    var island_number: UkPhone = attempt uk_number_of(PhoneNumber("+447797712345"))
    assert island_number == UkPhone("+447797712345")
    assert uk_number_of(PhoneNumber("+33612345678")) fails NotAUkNumber
}
```

#### What a number is

Three `phones` operations say what a number is. None fails, since a
`PhoneNumber` is always valid:

- **`phones.calling_code(number)`** gives its `CallingCode`, `+44`.
- **`phones.region(number)`** gives its `Country?`. A Jersey number is
  `Country.je`, though `+44` is the UK's.
  - A number of a kind that every region sharing a code uses belongs to the
    code's main region, so `+1 800 ...` is `Country.us`.
  - A number of a code no country has, such as `+800`, is `none`. So are
    Kosovo's, since `Country` has no variant for it.
  - Ascension's and Tristan da Cunha's numbers are `Country.sh`, the country
    they belong to.
- **`phones.kind(number)`** gives its `PhoneKind`.

A **`PhoneKind`** is `fixed_line`, `mobile`, `fixed_line_or_mobile`,
`toll_free`, `premium_rate`, `shared_cost`, `voip`, `personal_number`, `pager`,
`voicemail`, or `universal_access`, a number a business uses across a country.

A number is `fixed_line_or_mobile` where the two can't be told apart, as for
every US and Canadian number. It is a kind of its own, and such a number is
never also `mobile` or `fixed_line`. A `PhoneKind` is shown by its English
name, "Toll-free", and isn't personal data.

#### Taking only some numbers

A type built on `PhoneNumber` can have either or both of two constraints:

- **`countries:`** takes a number whose `phones.region` is one of the
  countries. No territory is implied: for Jersey, Guernsey or the Isle of Man,
  list `Country.je`, `Country.gg` or `Country.im` beside `Country.gb`. A number
  with no region is never taken.
- **`kinds:`** takes a number whose `phones.kind` is one of the kinds. For US
  mobiles, list `PhoneKind.fixed_line_or_mobile`.

They are checked as every rule is:

- **A literal is checked when you compile.** `UkMobile("+441212345678")`, a
  fixed line, is `type.invalid_literal`.
- **A value is checked as it is built.** From a request, `json.read` or
  `text.parse`, a number that breaks one is `invalid_value` naming the rule,
  `countries` or `kinds`. It never shows the number, which is personal data.
- **Narrowing a wider number** takes `attempt`, with an arm for each rule
  ([Construction failures by
  rule](02-values-and-types.md#construction-failures-by-rule)). It needs none
  when the number's own type lists no more than the target does. Testing
  `phones.region` or `phones.kind` in a condition first doesn't remove the
  need.
- **OpenAPI and JSON Schema** say them in the field's description, "A phone
  number whose region is GB, JE, GG or IM, as libphonenumber's data says.",
  since no pattern can. The API record writes them as the type does.

An empty list, a value listed twice, or a country with no numbers, such as
`Country.aq`, is `type.setting_value`. On a type not built on `PhoneNumber`
they are `type.constraint_base`. A type built on a narrowed one may list only
values that one lists, or it is `type.constraint_loosened`.

This literal is a landline:

```jadpo check project=e-phone-literal expect=type.invalid_literal
type UkMobile = PhoneNumber {
    countries: [Country.gb]
    kinds: [PhoneKind.mobile]
}

/// The shop's own number, which is a landline.
function shop_number() -> UkMobile {
    return UkMobile("+441212345678")
}
```

```text output
error: `"+441212345678"` isn't a valid `UkMobile`
 --> main.jadpo:8:21
  |
8 |     return UkMobile("+441212345678")
  |                     ^^^^^^^^^^^^^^^ breaks `kinds: [PhoneKind.mobile]`
  reason: `UkMobile` declares `kinds: [PhoneKind.mobile]`, and the value is of a kind its type's `kinds:` doesn't list. A literal is checked against every rule while compiling.
  next: Use a value that `UkMobile` allows (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

This list has a country twice:

```jadpo check project=e-phone-twice expect=type.setting_value
type UkPhone = PhoneNumber {
    countries: [Country.gb, Country.je, Country.gb]
}
```

```text output
error: `countries` takes each `Country` once; `Country.gb` is listed twice
 --> main.jadpo:2:16
  |
2 |     countries: [Country.gb, Country.je, Country.gb]
  |                ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ a list here
  reason: `countries` is a constraint, and its value must be each `Country` once; `Country.gb` is listed twice.
  next: Write `[Country.gb, Country.je]` (agent)
  fix:
    2 - countries: [Country.gb, Country.je, Country.gb]
    2 + countries: [Country.gb, Country.je]
  rule: type.setting_value
  help: https://jadpo.dev/docs/errors/type.setting_value

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

### Postal codes

A **`PostalCode`** on its own is text that could be any country's: 1 to 12
capitals, digits, spaces and dashes, with a letter or digit at each end. Its
country's rule applies where the country is known, in a `PostalAddress` and in
`text.parse(raw, as: PostalCode, country:)`. It is `contact` personal data.

With `country:`, a postal code is read as people type it, and kept in one form.
`sw1a1aa` is `SW1A 1AA`, with the space or dash where the country writes it:
`154-0023`, `22162-1010`, `75004`. Text that could be read two ways is refused.

The patterns are libaddressinput's. A country it has none for, such as Ireland,
takes any postal code.

**A `PostalAddress`'s postal code must fit its country.** The rule is
`postal_code_of_country`:

- A literal that writes both is checked when you compile
  (`type.invalid_literal`), since an object literal never fails while running
  ([Objects](02-values-and-types.md#objects)).
- An address built from other values needs `attempt`.
- JSON, in a request or through `json.read`, breaks the rule by name at the
  address's path.
- A stored address is read as it was written.

### A UK postcode's parts

Sorting, delivery and statistics use parts of a UK postcode on their own. The
seven `postal` operations each give one part.

Here a courier reads the postcode on a label, picks the depot for its district
and the round for its sector:

```jadpo check project=uk-postcode-parts
type LabelText = Text {}

type NotAPostcode = Failure {
    kind: FailureKind.invalid_value
}

/// A depot's code: one depot serves each postcode district.
type DepotCode = Text {}

/// A driver's round: one round covers each postcode sector.
type RoundCode = Text {}

/// The postcode a sender wrote on a label, in any case, with or without
/// its space.
function label_postcode(raw: LabelText) fails NotAPostcode -> PostalCode {
    var postcode: PostalCode = attempt text.parse(raw, as: PostalCode, country: Country.gb) {
        malformed: NotAPostcode
    }
    return postcode
}

/// The depot a parcel goes to: its postcode's district, `SW1` for
/// `SW1A 1AA`.
function depot_for(postcode: PostalCode) fails NotAPostcode -> DepotCode {
    var district: Text = attempt postal.district(postcode) {
        not_uk_format: NotAPostcode
    }
    return DepotCode(district)
}

/// The round a parcel goes on: its postcode's sector, `SW1A 1` for
/// `SW1A 1AA`.
function driver_round_for(postcode: PostalCode) fails NotAPostcode -> RoundCode {
    var sector: Text = attempt postal.sector(postcode) {
        not_uk_format: NotAPostcode
    }
    return RoundCode(sector)
}
```

| Line | What it does |
|---|---|
| `var district: Text = attempt postal.district(postcode) {` | Gives `SW1` for `SW1A 1AA` |
| `not_uk_format: NotAPostcode` | The postal code isn't in the UK's form |
| `var sector: Text = attempt postal.sector(postcode) {` | Gives `SW1A 1` |

```jadpo check project=uk-postcode-parts file=main.test.jadpo
test "a parcel goes to its district's depot and its sector's round" {
    var labelled: PostalCode = attempt label_postcode("sw1a1aa")
    var depot: DepotCode = attempt depot_for(labelled)
    assert depot == "SW1"
    var sorted_round: RoundCode = attempt driver_round_for(labelled)
    assert sorted_round == "SW1A 1"
    var norwich: PostalCode = attempt label_postcode("NR10 3EZ")
    var norwich_depot: DepotCode = attempt depot_for(norwich)
    assert norwich_depot == "NR10"
}

test "a postcode written out has its parts with no arm" {
    assert postal.outward_code("SW1A 1AA") == "SW1A"
    assert postal.inward_code("SW1A 1AA") == "1AA"
    assert postal.area("SW1A 1AA") == "SW"
    assert postal.district("SW1A 1AA") == "SW1"
    assert postal.sub_district("SW1A 1AA") == "SW1A"
    assert postal.sub_district("M2 5BQ") == none
    assert postal.sector("SW1A 1AA") == "SW1A 1"
    assert postal.unit("SW1A 1AA") == "AA"
}

test "only a postcode in Royal Mail's format has these parts" {
    assert depot_for(PostalCode("75004")) fails NotAPostcode
    assert depot_for(PostalCode("GIR 0AA")) fails NotAPostcode
    assert driver_round_for(PostalCode("BFPO 61")) fails NotAPostcode
    assert label_postcode("SW1A 2A0") fails NotAPostcode
}
```

```jadpo check project=uk-postcode-parts file=tests/royal_mail_format.test.jadpo hidden
test "each part of each shape of postcode" {
    assert postal.outward_code("L27 8XY") == "L27"
    assert postal.inward_code("L27 8XY") == "8XY"
    assert postal.area("L27 8XY") == "L"
    assert postal.district("L27 8XY") == "L27"
    assert postal.sub_district("L27 8XY") == none
    assert postal.sector("L27 8XY") == "L27 8"
    assert postal.unit("L27 8XY") == "XY"
    assert postal.outward_code("NR10 3EZ") == "NR10"
    assert postal.inward_code("NR10 3EZ") == "3EZ"
    assert postal.area("NR10 3EZ") == "NR"
    assert postal.district("NR10 3EZ") == "NR10"
    assert postal.sub_district("NR10 3EZ") == none
    assert postal.sector("NR10 3EZ") == "NR10 3"
    assert postal.unit("NR10 3EZ") == "EZ"
    assert postal.outward_code("RG4 5AY") == "RG4"
    assert postal.area("RG4 5AY") == "RG"
    assert postal.sector("RG4 5AY") == "RG4 5"
    assert postal.outward_code("NE69 7AW") == "NE69"
    assert postal.sector("NE69 7AW") == "NE69 7"
    assert postal.outward_code("SE23 2NF") == "SE23"
    assert postal.unit("SE23 2NF") == "NF"
    assert postal.outward_code("BT35 8GE") == "BT35"
    assert postal.area("BT35 8GE") == "BT"
    assert postal.district("BT35 8GE") == "BT35"
    assert postal.sub_district("BT35 8GE") == none
    assert postal.sector("BT35 8GE") == "BT35 8"
}

test "a postcode with no space has the same parts" {
    assert postal.outward_code("L278XY") == "L27"
    assert postal.inward_code("L278XY") == "8XY"
    assert postal.sector("L278XY") == "L27 8"
    assert postal.outward_code("NR103EZ") == "NR10"
    assert postal.district("NR103EZ") == "NR10"
    assert postal.outward_code("RG45AY") == "RG4"
    assert postal.unit("RG45AY") == "AY"
    assert postal.outward_code("NE697AW") == "NE69"
    assert postal.outward_code("SE232NF") == "SE23"
    assert postal.sector("BT358GE") == "BT35 8"
    assert postal.sub_district("BT358GE") == none
    assert postal.outward_code("SW1A   1AA") == "SW1A"
}

test "a sub-district is an outward code ending in a letter after one digit" {
    assert postal.district("EC1A 1BB") == "EC1"
    assert postal.sub_district("EC1A 1BB") == "EC1A"
    assert postal.district("W1A0AX") == "W1"
    assert postal.sub_district("W1A0AX") == "W1A"
    assert postal.district("NW1W1AA") == "NW1"
    assert postal.sub_district("NW1W1AA") == "NW1W"
    assert postal.district("N1C 0AB") == "N1"
    assert postal.sub_district("N1C 0AB") == "N1C"
}

test "every shape of outward code, whatever its letters" {
    assert postal.outward_code("AA9A 9AA") == "AA9A"
    assert postal.area("AA9A 9AA") == "AA"
    assert postal.district("AA9A 9AA") == "AA9"
    assert postal.sub_district("AA9A 9AA") == "AA9A"
    assert postal.sector("AA9A 9AA") == "AA9A 9"
    assert postal.outward_code("A9A 9AA") == "A9A"
    assert postal.area("A9A 9AA") == "A"
    assert postal.district("A9A 9AA") == "A9"
    assert postal.sub_district("A9A 9AA") == "A9A"
    assert postal.outward_code("A9 9AA") == "A9"
    assert postal.district("A9 9AA") == "A9"
    assert postal.sub_district("A9 9AA") == none
    assert postal.outward_code("A99 9AA") == "A99"
    assert postal.district("A99 9AA") == "A99"
    assert postal.sub_district("A99 9AA") == none
    assert postal.outward_code("AA9 9AA") == "AA9"
    assert postal.sub_district("AA9 9AA") == none
    assert postal.outward_code("AA99 9AA") == "AA99"
    assert postal.district("AA99 9AA") == "AA99"
    assert postal.sub_district("AA99 9AA") == none
    assert postal.outward_code("AA9A9AA") == "AA9A"
    assert postal.outward_code("A9A9AA") == "A9A"
    assert postal.outward_code("A99AA") == "A9"
    assert postal.sector("A99AA") == "A9 9"
    assert postal.outward_code("A999AA") == "A99"
    assert postal.sector("A999AA") == "A99 9"
    assert postal.outward_code("AA99AA") == "AA9"
    assert postal.outward_code("AA999AA") == "AA99"
    assert postal.unit("AA999AA") == "AA"
    assert postal.area("MA1 1AA") == "MA"
    assert label_postcode("MA1 1AA") fails NotAPostcode
}

test "text not in the format has no parts" {
    assert depot_for(PostalCode("12FSSD")) fails NotAPostcode
    assert depot_for(PostalCode("1A1 1AA")) fails NotAPostcode
    assert depot_for(PostalCode("EH1 JS")) fails NotAPostcode
    assert depot_for(PostalCode("EH1JS")) fails NotAPostcode
    assert depot_for(PostalCode("EH 1JS")) fails NotAPostcode
    assert depot_for(PostalCode("SW 1A1AA")) fails NotAPostcode
    assert depot_for(PostalCode("SW1A-1AA")) fails NotAPostcode
    assert driver_round_for(PostalCode("SWIA 2AA")) fails NotAPostcode
    assert driver_round_for(PostalCode("22162-1010")) fails NotAPostcode
}

test "a label is read in Royal Mail's own spacing" {
    var liverpool: PostalCode = attempt label_postcode("L278XY")
    assert liverpool == PostalCode("L27 8XY")
    var norwich: PostalCode = attempt label_postcode("NR103EZ")
    assert norwich == PostalCode("NR10 3EZ")
    var lerwick: PostalCode = attempt label_postcode("ZE10AA")
    assert lerwick == PostalCode("ZE1 0AA")
    var morpeth: PostalCode = attempt label_postcode("NE697AW")
    assert morpeth == PostalCode("NE69 7AW")
    var forest_hill: PostalCode = attempt label_postcode("SE232NF")
    assert forest_hill == PostalCode("SE23 2NF")
    assert label_postcode("Definitely wrong") fails NotAPostcode
}
```

| Operation | Gives | Fails | SQL form |
|---|---|---|---|
| `postal.outward_code(postcode)` | `Text`, the outward code: `SW1A` in `SW1A 1AA` | `not_uk_format` | none |
| `postal.inward_code(postcode)` | `Text`, the inward code, its last three characters: `1AA` | `not_uk_format` | none |
| `postal.area(postcode)` | `Text`, the letters it starts with: `SW` | `not_uk_format` | none |
| `postal.district(postcode)` | `Text`, the outward code without a sub-district's letter: `SW1` | `not_uk_format` | none |
| `postal.sub_district(postcode)` | `Text?`, the outward code where it ends in a letter after one digit, `SW1A`; `none` where it doesn't, as in `M2 5BQ` | `not_uk_format` | none |
| `postal.sector(postcode)` | `Text`, the outward code, a space and the inward code's digit: `SW1A 1` | `not_uk_format` | none |
| `postal.unit(postcode)` | `Text`, the inward code's two letters: `AA` | `not_uk_format` | none |

**The format** is an outward code then an inward code. The outward code is one
or two letters, a digit, and maybe a letter or a digit: `A9`, `A99`, `A9A`,
`AA9`, `AA99` or `AA9A`. The inward code is a digit and two letters. Any number
of spaces may come between, so `PostalCode("SW1A1AA")` has the same parts as
`SW1A 1AA`. Each part is in capitals.

**Anything else fails `not_uk_format`:** another country's code, such as
`75004`, and two kinds of UK code, `GIR 0AA` and `BFPO` numbers. A postcode
written out in the call needs no `attempt`.

**The letters aren't checked.** `MA1 1AA` has parts, though no area is `MA`. To
check that a postcode could be real, use `text.parse` with `country:
Country.gb`, which refuses it.

**Nothing is corrected.** A `0` typed for an `O`, or a `1` for an `I`, is read
as it is written, so `SW1A 2A0` has no parts and `text.parse` refuses it.

### UN/LOCODEs

A **`UnLocode`** is a UN code for a trade or transport location: five
characters with no space, `GBLON`. The first two are a current ISO 3166-1
country code, and the last three are letters or the digits 2 to 9. It is
printed with a space, `GB LON`.

It isn't checked against the UN's list, which Jadpo doesn't ship, so `GBZZZ` is
a `UnLocode` too. A package that ships the list can check it ([Checking a code
against its list](#checking-a-code-against-its-list)).

`type.standard_exists` matches none of these four types, because each is a
single value.

## Commerce, travel and health codes
<!-- topic: commerce-travel-and-health-codes -->

Use these types for barcodes, ISBNs, container numbers, delivery terms, airport
codes, blood types and diagnosis codes. Each code is checked by its standard's
pattern or check digit, and each closed list is an enum.

Here is a barcode. Save this as `main.jadpo` and run `jadpo test main.jadpo`:

```jadpo check project=codes-first
test "a barcode holds its 13 digits" {
    var scanned: Ean13 = "4006381333931"
    assert scanned == "4006381333931"
}
```

A code you write out is checked when you compile. `"4006381333932"`, with the
wrong last digit, doesn't compile.

### At a till and on a dock

Here a till scans a barcode, an order names its delivery term, and a dock
prints a container's number:

```jadpo check project=codes-and-lists
type ScannedText = Text {}

type NotAProductCode = Failure {
    kind: FailureKind.invalid_value
}

type UnknownTradeTerm = Failure {
    kind: FailureKind.invalid_value
}

/// The product a till's scanner read: 13 digits, the last GS1's check
/// digit.
function scanned_product(raw: ScannedText) fails NotAProductCode -> Ean13 {
    var till_scan: Ean13 = attempt Ean13(raw) {
        format: NotAProductCode
    }
    return till_scan
}

/// The delivery term a supplier's order names, by its Incoterms code.
function agreed_term(raw: ScannedText) fails UnknownTradeTerm -> Incoterm {
    var trade_term: Incoterm = attempt text.parse(raw, as: Incoterm) {
        malformed: UnknownTradeTerm
    }
    return trade_term
}

/// A container on the dock's manifest, as its side is painted.
function container_label(shipped_in: ContainerNumber, viewer: Locale) -> PresentationText {
    return text.format(shipped_in, locale: viewer)
}
```

| Line | What it does |
|---|---|
| `var till_scan: Ean13 = attempt Ean13(raw) {` | Checks the scanned digits. The last is a check digit |
| `format: NotAProductCode` | The one way building it can fail |
| `var trade_term: Incoterm = attempt text.parse(raw, as: Incoterm) {` | Reads a code from a closed list, in any case |
| `return text.format(shipped_in, locale: viewer)` | Shows the number as it is painted on the container |

```jadpo check project=codes-and-lists file=main.test.jadpo
test "a code is checked by its check digit as it is built" {
    var till_scan: Ean13 = attempt scanned_product("4006381333931")
    assert till_scan == Ean13("4006381333931")
    assert scanned_product("4006381333932") fails NotAProductCode
    assert scanned_product("400638133393") fails NotAProductCode
    assert container_label(ContainerNumber("CSQU3054383"), Locale.en_gb) == "CSQU 305438 3"
    assert text.format(UnNumber("UN1203"), locale: Locale.en_gb) == "UN 1203"
}

test "a closed list reads its codes in either case" {
    var trade_term: Incoterm = attempt agreed_term("fob")
    assert trade_term == Incoterm.fob
    assert agreed_term("Free On Board") fails UnknownTradeTerm
    assert text.from(BloodType.o_negative) == "O-"
    assert text.format(CabinClass.premium_economy, locale: Locale.fr_fr) == "Premium economy"
    assert list.count(Incoterm.all) == 11
    assert list.count(Allergen.all) == 14
}
```

### Codes held as text

The codes are held as text and checked as they are built. Letters are in upper
case where the standard writes them so, and lower case is refused. None has an
order.

### Check digits

| Type | What is checked |
|---|---|
| `Ean13`, `UpcA`, `Sscc`, `Isbn` | GS1's check digit. An ISBN is its 13 digits, starting 978 or 979, with no hyphens |
| `ContainerNumber` | ISO 6346's check digit |
| `Orcid` | ISO 7064 MOD 11-2 |
| `SnomedConcept` | Verhoeff's check digit, and that it identifies a concept and not a description |
| `Mpan` | Elexon's check digit, on the 13-digit core |
| `Vin` | Its check digit, for a maker whose identifier starts 1 to 5, in North America. Other makers often don't use one, so checking theirs would refuse real numbers |

### Patterns only

| Type | What it takes |
|---|---|
| `Sku` | 1 to 64 characters with no space or control character, kept as written |
| `LotNumber`, `SerialNumber` | 1 to 20 of the characters GS1 allows (its set 82) |
| `HsCode`, a customs tariff code | Six to ten digits from chapter 01, without dots |
| `Carrier` | A Standard Carrier Alpha Code, two to four capitals |
| `Icd10Code` | A letter, a digit, then a digit or a letter, and after a dot up to four more letters or digits: `I21.9`, `C4A.0`, `S52.521A` |
| `IataAirline` | Two letters, or a letter and a digit |
| `BookingReference` | Six capitals and digits |
| `UnNumber`, for a dangerous good | `UN` and four digits |
| `Mprn`, a UK gas supply's number | 6 to 10 digits |

### Checking a code against its list

Some codes come from a list that its owner licenses, and Jadpo ships none of
those. For these types it checks only the form, so a well-formed code is
accepted even if no list has it:

| Type | What is checked | Not checked |
|---|---|---|
| `IataAirport` | Three capital letters, `LHR` | Whether IATA lists the airport |
| `IcaoAirport` | Four capital letters, `EGLL` | Whether ICAO lists the location |
| `IataAirline` | Two capital letters, or a capital and a digit either way round: `BA`, `U2`, `6E` | Whether IATA has assigned the designator |
| `Icd10Code` | A letter, a digit, a digit or a letter, and after a dot up to four letters or digits: `I21.9`, `C4A.0`, `S52.521A` | Whether the classification holds the code, or needs a seventh character for it |
| `UnLocode` | A current country's ISO 3166-1 code and three letters or digits 2 to 9: `GBLON` | Whether the UN/LOCODE list holds the place |
| `BankAccount.uk` | A six-digit sort code and an eight-digit account number | Whether the number fits its sort code, by Vocalink's modulus check |

Here a clinic reads a diagnosis's code. The last test shows a place code that
is well formed but on no list:

```jadpo check project=form-only-codes
type SentCode = Text {}

type NotADiagnosisCode = Failure {
    kind: FailureKind.invalid_value
}

/// A diagnosis's code as the clinic's system sends it.
function sent_diagnosis(sent: SentCode) fails NotADiagnosisCode -> Icd10Code {
    return attempt text.parse(sent, as: Icd10Code) {
        malformed: NotADiagnosisCode
    }
}

test "a code is taken by its form, whether or not its list holds it" {
    var merkel_cell: Icd10Code = attempt sent_diagnosis("C4A.0")
    assert merkel_cell == "C4A.0"
    assert sent_diagnosis("IA1.9") fails NotADiagnosisCode
    assert sent_diagnosis("i21.9") fails NotADiagnosisCode
    var unlisted_place: UnLocode = "GBZZZ"
    assert text.format(unlisted_place, locale: Locale.en_gb) == "GB ZZZ"
}
```

#### Using a package that has the list

If your app needs to know that a code is on its list, use a package that ships
the list, whose author holds the licence. It is a [library
package](11-integrations.md#kinds-of-package). Its function takes the standard
type and gives it back, or fails. Your fields, routes and stored data keep the
standard type, so changing the package changes one call.

Here a travel app takes a departure airport only when IATA lists it. The
package is in `shared/providers/`, where an app's own packages go, and its list
is cut to three codes:

```jadpo check project=checked-against-a-list file=app.jadpo hidden
application {}
```

`shared/providers/airport_list/v1/package.jadpo`:

```jadpo check project=checked-against-a-list file=shared/providers/airport_list/v1/package.jadpo
/// IATA's airport codes, under the licence this package's author holds.
package AirportList.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

`shared/providers/airport_list/v1/types/listed_airports.jadpo`:

```jadpo check project=checked-against-a-list file=shared/providers/airport_list/v1/types/listed_airports.jadpo
/// The airports IATA lists.
type ListedAirports = Set<IataAirport> {}
```

`shared/providers/airport_list/v1/failures/airport_not_listed.jadpo`:

```jadpo check project=checked-against-a-list file=shared/providers/airport_list/v1/failures/airport_not_listed.jadpo
/// IATA doesn't list an airport with the code.
public type AirportNotListed = Failure {
    kind: FailureKind.invalid_value
}
```

`shared/providers/airport_list/v1/libraries/iata_list.jadpo`:

```jadpo check project=checked-against-a-list file=shared/providers/airport_list/v1/libraries/iata_list.jadpo
/// Checking airport codes against IATA's list.
public library iata_list {
    /// The code, when IATA lists its airport.
    function known_airport(code: IataAirport) fails AirportNotListed -> IataAirport {
        var on_list: ListedAirports = ["CDG", "JFK", "LHR"]
        if (not set.contains(on_list, code)) {
            reject AirportNotListed
        }
        return code
    }
}
```

`domains/travel/actions/departure_from.jadpo`:

```jadpo check project=checked-against-a-list file=domains/travel/actions/departure_from.jadpo
use shared/providers/airport_list

/// The airport a traveller flies from, when IATA lists it.
action departure_from(code: IataAirport) fails AirportList.AirportNotListed -> IataAirport {
    return attempt AirportList.iata_list.known_airport(code)
}
```

`domains/travel/actions/departure_from.test.jadpo`:

```jadpo check project=checked-against-a-list file=domains/travel/actions/departure_from.test.jadpo
use shared/providers/airport_list

test "an airport is taken only when its list holds it" {
    var departing: IataAirport = attempt departure_from("LHR")
    assert departing == "LHR"
    assert departure_from("ZZZ") fails AirportList.AirportNotListed
}
```

A code written out is checked for its form when you compile, and the error says
that the list isn't checked:

```jadpo check project=iata-airport-literal expect=type.invalid_literal
/// The airport the airline's flights leave from.
function home_airport() -> IataAirport {
    return "lhr"
}
```

```text output
error: `"lhr"` isn't a valid `IataAirport`
 --> main.jadpo:3:12
  |
3 |     return "lhr"
  |            ^^^^^ not a valid `IataAirport`
  reason: The value isn't a valid `IataAirport`: its pattern accepts only `IataAirport`'s canonical text, and a literal is checked while compiling. Only its form is checked, not whether it is in IATA's list of airports.
  next: Write a valid `IataAirport` in its canonical text (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

A `SnomedConcept` is its identifier alone. Its term, the words for it, is under
SNOMED International's licence.

### Shown to people

A container number is shown as it is painted, `CSQU 305438 3`, and a UN number
as a transport document writes it, `UN 1203`. The rest are shown as they are.

### The closed lists

Each of these is a built-in enum. Its code is read in any case and stored as
written (`O-`, `FOB`):

| Enum | What it lists |
|---|---|
| `Incoterm` | Incoterms 2020's eleven delivery terms. `DAT`, `DAF`, `DES`, `DEQ` and `DDU`, from earlier editions, are retired |
| `BloodType` | `A+` to `O-`. A variant spells the sign out: `BloodType.o_negative` |
| `Allergen` | The 14 that UK and EU food law name (the Food Information Regulations 2014 and Regulation 1169/2011) |
| `CabinClass` | Economy, premium economy, business and first |
| `CefrLevel` | Language levels `A1` to `C2` |
| `EpcRating` | Energy performance bands `A` to `G`, without a score |
| `Tenure` | Freehold, leasehold and commonhold, as in England and Wales. A share of a freehold is a leasehold with a share |
| `LawfulBasis` | The six lawful bases of GDPR Article 6(1) |

A list whose codes are the same in every language (`FOB`, `B2`, `O-`, `C`) is
shown by its code. The others are shown by their authority's English wording in
every locale: "Premium economy", "Cereals containing gluten", "Legitimate
interests". For another language, use your app's own messages.

None has an order, not even `CefrLevel` and `EpcRating`. If you need one, write
it as a `match`.

### Personal data and test values

| Category | Types |
|---|---|
| `health` | `Icd10Code`, `SnomedConcept`, `BloodType` |
| `identifying` | `Orcid` |
| `contact` | `Mpan`, `Mprn`, since each names a home's supply |

An `Allergen` isn't personal data, because a menu's allergens describe food. If
you store a person's allergy, mark the field.

For your own tests, use values a standard publishes. Each type's page says
whether its example is published or made up to the rules.

## Records and health measures
<!-- topic: records-and-health-measures -->

These types are small records many apps need: a parcel's size and tracking
number, a flight, a clothing size, a vehicle registration, a rating, a barcode.
With them are measures a clinic records: a pulse, a blood pressure, a glucose
level and a dose.

### Books, flights and parcels

Here a library reads old ten-digit ISBNs, a travel desk reads a flight number,
and a courier prints a parcel's size:

```jadpo check project=records
type ScannedText = Text {}

type NotABook = Failure {
    kind: FailureKind.invalid_value
}

type NotAFlight = Failure {
    kind: FailureKind.invalid_value
}

/// A book the old catalogue lists by its ISBN-10, read as its `Isbn`.
function catalogued_book(raw: ScannedText) fails NotABook -> Isbn {
    var book: Isbn = attempt text.parse(raw, as: Isbn, form: CodeForm.isbn10) {
        malformed: NotABook
    }
    return book
}

/// The flight a booking names, as the airline writes it.
function booked_flight(raw: ScannedText) fails NotAFlight -> FlightNumber {
    var ba_flight: FlightNumber = attempt text.parse(raw, as: FlightNumber) {
        malformed: NotAFlight
    }
    return ba_flight
}

/// A parcel's size as its label prints it.
function parcel_size(shipped_box: Dimensions, packer: Locale) -> PresentationText {
    return text.format(shipped_box, locale: packer)
}

/// The same in inches, for a carrier that measures in them.
function parcel_in_inches(shipped_box: Dimensions, packer: Locale) -> PresentationText {
    return text.format(shipped_box, locale: packer, unit: LengthUnit.inch)
}
```

| Line | What it does |
|---|---|
| `var book: Isbn = attempt text.parse(raw, as: Isbn, form: CodeForm.isbn10) {` | Reads a ten-digit ISBN and gives the 13-digit one |
| `var ba_flight: FlightNumber = attempt text.parse(raw, as: FlightNumber) {` | Reads `BA123` into its airline and number |
| `return text.format(shipped_box, locale: packer)` | Shows the size in centimetres |
| `return text.format(shipped_box, locale: packer, unit: LengthUnit.inch)` | Shows the same size in inches |

```jadpo check project=records file=main.test.jadpo
test "an ISBN-10 is read as its 13 digits" {
    var book: Isbn = attempt catalogued_book("0306406152")
    assert book == Isbn("9780306406157")
    var with_x: Isbn = attempt catalogued_book("080442957X")
    assert with_x == Isbn("9780804429573")
    assert catalogued_book("0306406153") fails NotABook
    assert catalogued_book("0-306-40615-2") fails NotABook
}

test "a flight is written one way" {
    var ba_flight: FlightNumber = attempt booked_flight("BA123")
    assert ba_flight.airline == IataAirline("BA")
    assert ba_flight.number == 123
    assert ba_flight.suffix == none
    assert booked_flight("BA0123") fails NotAFlight
    assert booked_flight("BA 123") fails NotAFlight
}

test "a parcel is labelled in the carrier's units" {
    var shipped_box: Dimensions = Dimensions {
        length: 12inch
        width: 9inch
        height: 4inch
    }
    assert parcel_size(shipped_box, Locale.en_gb) == "30.48 × 22.86 × 10.16 cm"
    assert parcel_in_inches(shipped_box, Locale.en_us) == "12 × 9 × 4 in"
    var ups_label: TrackingNumber = TrackingNumber {
        carrier: "UPSN"
        number: "1Z999AA10123456784"
    }
    assert text.from(ups_label) == "UPSN 1Z999AA10123456784"
}

test "the other records are read and shown by their standards" {
    var size: ClothingSize = ClothingSize {
        system: ClothingSizeSystem.uk
        size: "10"
    }
    assert text.from(size) == "UK 10"
    var munich_plate: VehicleRegistration = VehicleRegistration {
        country: Country.de
        plate: "M-AB 1234"
    }
    assert text.from(munich_plate) == "DE M-AB 1234"
    var stars: Rating = Rating {
        value: 4.5
        best: 5.0
        worst: 1.0
    }
    assert text.format(stars, locale: Locale.en_gb) == "4.5/5.0"
    var flour: UnitQuantity = UnitQuantity.mass {
        amount: 2.5kg
    }
    assert text.format(flour, locale: Locale.en_gb) == "2.5 kg"
    var scanned: Barcode = Barcode.ean13 {
        data: "4006381333931"
    }
    assert text.format(scanned, locale: Locale.en_gb) == "4006381333931"
    var boarding_pass: Barcode = Barcode.pdf417 {
        data: "M1DESMARAIS/LUC       EABC123 YULFRAAC 0834 326J001A0025 100"
    }
    assert text.format(
        boarding_pass,
        locale: Locale.en_gb
    ) == "M1DESMARAIS/LUC       EABC123 YULFRAAC 0834 326J001A0025 100"
    var tokyo_shoe: ShoeSize = ShoeSize {
        system: ShoeSizeSystem.jp
        size: "26.5"
    }
    assert text.from(tokyo_shoe) == "JP 26.5"
    var paris_size: ClothingSize = ClothingSize {
        system: ClothingSizeSystem.fr
        size: "38"
    }
    assert text.from(paris_size) == "FR 38"
    var applies_in: Jurisdiction = Jurisdiction.subdivision {
        subdivision: CountrySubdivision.gb_eng
    }
    assert text.format(applies_in, locale: Locale.en_gb) == "England"
}
```

### Readings and prescriptions

Here a clinic reads a pulse and a glucose level, shows each reading as a
clinician expects it, and prints how to take a medicine:

```jadpo check project=health-measures
type MonitorText = Text {}

type MeterReading = Decimal {
    scale: 1
}

type BadPulse = Failure {
    kind: FailureKind.invalid_value
}

type BadGlucose = Failure {
    kind: FailureKind.invalid_value
}

/// A pulse as a monitor sends it, `72 bpm`: no unit, the wrong kind and a
/// pulse past 300 beats a minute each fail.
function monitored_pulse(raw: MonitorText) fails BadPulse -> HeartRate {
    var pulse: HeartRate = attempt text.parse(raw, as: HeartRate) {
        malformed: BadPulse
        unknown_unit: BadPulse
        min: BadPulse
        max: BadPulse
    }
    return pulse
}

/// A glucose level as a UK meter gives it, in millimoles a litre to one
/// place.
function metered_glucose(meter_value: MeterReading) fails BadGlucose -> BloodGlucose {
    var metered_level: BloodGlucose = attempt BloodGlucose(
        units.of(meter_value, ConcentrationUnit.millimole_of_glucose_per_litre)
    ) {
        min: BadGlucose
    }
    return metered_level
}

/// A reading as the chart shows it.
function pressure_shown(chart_reading: BloodPressure, viewer: Locale) -> PresentationText {
    return text.format(chart_reading, locale: viewer)
}

/// A glucose level in millimoles a litre, as a UK meter reads it.
function glucose_shown(glucose_level: BloodGlucose, viewer: Locale) -> PresentationText {
    return text.format(glucose_level, locale: viewer)
}

/// The same in milligrams a decilitre, as a US laboratory reports it.
function glucose_for_us_lab(glucose_level: BloodGlucose, viewer: Locale) -> PresentationText {
    return text.format(
        glucose_level,
        locale: viewer,
        unit: ConcentrationUnit.milligram_per_decilitre
    )
}

/// How to take a medicine, as the label prints it.
function label_line(leaflet_dose: DosageInstruction, viewer: Locale) -> PresentationText {
    return text.format(leaflet_dose, locale: viewer)
}
```

| Line | What it does |
|---|---|
| `var pulse: HeartRate = attempt text.parse(raw, as: HeartRate) {` | Reads a pulse with its unit, `72 bpm` |
| `unknown_unit: BadPulse` | The unit isn't one for a pulse, as in `72 mmHg` |
| `max: BadPulse` | It is over 300 beats a minute |
| `units.of(meter_value, ConcentrationUnit.millimole_of_glucose_per_litre)` | Gives a plain number its unit |
| `return text.format(chart_reading, locale: viewer)` | Shows a blood pressure as `120/80 mmHg` |
| `unit: ConcentrationUnit.milligram_per_decilitre` | Shows the same level in the unit US laboratories use |
| `return text.format(leaflet_dose, locale: viewer)` | Words the instruction from its parts |

```jadpo check project=health-measures file=main.test.jadpo
test "a pulse is read in either unit and shown in beats a minute" {
    var pulse: HeartRate = attempt monitored_pulse("72 bpm")
    var in_hertz: HeartRate = attempt monitored_pulse("1.2 Hz")
    assert pulse == in_hertz
    assert pulse == HeartRate(72bpm)
    assert text.format(pulse, locale: Locale.en_gb) == "72 bpm"
    assert text.from(pulse) == "1.2 Hz"
    assert monitored_pulse("72") fails BadPulse
    assert monitored_pulse("72 mmHg") fails BadPulse
    assert monitored_pulse("400 bpm") fails BadPulse
}

test "a reading is shown as a clinician reads it" {
    var at_rest: BloodPressure = BloodPressure {
        systolic: 120mmHg
        diastolic: 80mmHg
    }
    assert pressure_shown(at_rest, Locale.en_gb) == "120/80 mmHg"
    var in_kilopascals: BloodPressure = BloodPressure {
        systolic: 16kPa
        diastolic: 10.7kPa
    }
    assert pressure_shown(in_kilopascals, Locale.en_gb) == "120/80 mmHg"
    var fasting: BloodGlucose = attempt metered_glucose(5.5)
    assert glucose_shown(fasting, Locale.en_gb) == "5.5 mmol/L"
    assert glucose_for_us_lab(fasting, Locale.en_us) == "99 mg/dL"
    assert metered_glucose(-1.0) fails BadGlucose
}

test "an instruction is kept as its parts" {
    var twice_daily: DosageInstruction = DosageInstruction {
        dose: Dose.mass {
            amount: 500mg
        }
        route: RouteOfAdministration.oral
        times: 2
        per: 24h
        as_needed: false
    }
    assert label_line(twice_daily, Locale.en_gb) == "500 mg, Oral use, 2 times per 1 day"
    var when_needed: DosageInstruction = DosageInstruction {
        dose: Dose.volume {
            amount: 10ml
        }
        route: RouteOfAdministration.oral
        times: 1
        per: 6h
        as_needed: true
    }
    assert label_line(
        when_needed,
        Locale.en_gb
    ) == "10 ml, Oral use, 1 time per 6 hours, when needed"
}
```

A blood pressure written with its two numbers the wrong way round is refused
when you compile. The diastolic, between beats, is always below the systolic:

```jadpo check project=pressure-order expect=type.invalid_literal
/// A reading typed into the chart.
function typed_reading() -> BloodPressure {
    return BloodPressure {
        systolic: 80mmHg
        diastolic: 120mmHg
    }
}
```

```text output
error: This `BloodPressure` breaks its rule `diastolic_below_systolic`
 --> main.jadpo:5:20
  |
5 |         diastolic: 120mmHg
  |                    ^^^^^^^ not below the systolic
  reason: A `BloodPressure`'s `diastolic`, the pressure between beats, is below its `systolic`, the pressure as the heart beats (LOINC 85354-9). A literal is checked while compiling.
  next: Write a `diastolic` below the `systolic`, or swap the two (agent)
  rule: type.invalid_literal
  help: https://jadpo.dev/docs/errors/type.invalid_literal

check failed: 1 error, 1 file
```

### Health measures

Each measure is a quantity, held in its kind's base unit and shown in the
clinician's, whatever unit it was made in. They are a person's `health` data
([Personal data](15-personal-data.md)).

| Type | What it holds | Shown |
|---|---|---|
| `HeartRate` | A `Frequency` from 0 to 300 beats a minute | In whole beats a minute, `72 bpm`. It is held to the millihertz, so 73 bpm is held as 1.217 Hz and shown as 73 again |
| `BloodPressure` | A `systolic` and a `diastolic` `Pressure`, neither below 0, the diastolic below the systolic | In whole millimetres of mercury, `120/80 mmHg` |
| `BloodGlucose` | A `Concentration`, never below 0 | In millimoles of glucose a litre, to one place, or whole milligrams a decilitre with `unit:` |

`text.format` takes `unit:` for each. Four units are there for these measures:

| Unit | Code | Equals | Written in code |
|---|---|---|---|
| `PressureUnit.millimetre_of_mercury` | `mmHg` | 133.322387415 Pa | `120mmHg` |
| `FrequencyUnit.beat_per_minute` | `bpm` | 1/60 Hz | `72bpm` |
| `ConcentrationUnit.milligram_per_decilitre` | `mgdL` | 0.01 g/L | With `units.of` |
| `ConcentrationUnit.millimole_of_glucose_per_litre`, for glucose alone | Its name | 0.1801557 g/L | With `units.of` |

Each unit is read by its code. A quantity's text and JSON are always in its
base unit.

### Doses and instructions

**`Dose`** is an amount by `mass` or by `volume`, at least a microgram or a
microlitre. It is always shown in milligrams or millilitres, exactly, so nobody
takes a microgram dose for a milligram one. For a count of tablets, or units of
insulin, declare your own type.

**`DosageInstruction`** says how to take a medicine: a `dose`, a `route`,
`times` (at least once) `per` a `Duration` above nothing, and `as_needed`. It
is the commonest form of FHIR's `Dosage`, held as parts and never as free text
to read back. It is shown in English: `500 mg, Oral use, 2 times per 1 day`.
For another language, use your app's own messages.

**`RouteOfAdministration`** is how a dose is taken: the 14 routes a leaflet
most often names, from EDQM's Standard Terms. Each variant's code is its own
name, and it is shown in EDQM's words ("Oral use").

A dose and an instruction describe a medicine, so neither is personal data. A
patient's prescription is your app's own record, so mark its fields.

### Sizes

A `ClothingSize` or a `ShoeSize` is a label in a system, not a measurement. It
is written as the label writes it, `UK 10` or `EU 42`, and stored as a column
for each part.

| Type | Systems | Sizes |
|---|---|---|
| `ClothingSize` | `UK`, `EU`, `US`, `FR`, `IT`, `JP`, `AU` | A number of up to three digits, the US's `00`, or `XXS` to `5XL` |
| `ShoeSize` | `UK`, `EU`, `US`, `JP` | A whole or half size. Japan's is the foot's length in centimetres, `JP 26.5` |

- France and Italy number clothes differently from the rest of the continent,
  so labels give each beside `EU`. Australia sizes shoes in the UK's and the
  US's systems.
- Whether a size is on a women's, a men's or a children's scale belongs to the
  product, so keep that beside it.
- Mondopoint, a shoe length in millimetres such as `270`, and China's sizes
  come with a later release.

The systems are the enums `ClothingSizeSystem` and `ShoeSizeSystem`.

### Barcodes, amounts and ratings

**`Barcode`** is a kind of barcode and the data it carries. It is sent tagged,
and shown as its data.

| Variant | What it can carry |
|---|---|
| `ean13`, `upc_a` | The code type of that name, with its check digit |
| `code128` | 1 to 80 printable ASCII characters |
| `code39` | 1 to 80 digits, capitals, spaces and `-.$/+%`, without the `*` that starts and stops it |
| `qr_code` | 1 to 2,953 characters of ISO 8859-1 |
| `data_matrix` | 1 to 1,556 characters of ISO 8859-1 |
| `aztec` | 1 to 1,914 characters of ISO 8859-1 |
| `pdf417`, as on boarding passes and driving licences | 1 to 1,108 printable ASCII characters |

The two-dimensional limits are what the largest symbol of each kind holds.
EAN-8, UPC-E and ITF-14 come with a later release.

**`UnitQuantity`** is a count, `each`, or an amount by `mass`, `volume`,
`length` or `area`, the kinds `UnitPrice` prices by. It is never below 0, and
is shown in its kind's base unit. Trade units, such as boxes and pallets,
aren't there.

**`Rating`** is a `value` on a scale from `worst` to `best`, as in schema.org.
It is held as written, so 4.5 of 5 and 9 of 10 are different values, and shown
`4.5/5`.

**Rules across parts.** A rating has `best_above_worst` and `value_on_scale`,
and a blood pressure `diastolic_below_systolic`. A literal that writes both
parts out is checked when you compile (`type.invalid_literal`). One built from
other values needs `attempt`, unless the compiler can prove the rule. JSON is
checked as it is read.

### Parcels, vehicles and flights

**`Dimensions`** is a `length`, a `width` and a `height`, none below 0. It is
shown in centimetres, or in the unit you give as `unit:`, written once: `30 ×
20 × 10 cm`. It is sent as named fields. Keep a parcel's weight in a `Mass`
field beside it.

**`TrackingNumber`** is a `Carrier` and 6 to 40 capitals and digits. A
carrier's own form and check digit aren't checked.

**`VehicleRegistration`** is a `Country` and a mark: up to four groups of
capitals, digits, or letters of a script with no capitals, joined by a space or
a hyphen. It is kept as written, because the separator is part of some marks.

**`FlightNumber`** is an `IataAirline`, a number from 1 to 9999, and an
optional capital suffix, written with no space or leading zero: `BA123`. For a
flight on a date, keep a `FlightNumber` and a `CalendarDate`.

A tracking number and a registration are written as the code, a space and the
rest. All four are stored as a column for each part. A tracking number and a
registration aren't personal data.

### Jurisdictions and models

**`Jurisdiction`** is where a law or a rule applies: a `country` or a
`subdivision`. It is sent tagged and shown by its name, "England". It has no
single text form.

**`ModelId`** names an AI model: a `provider` and a `name`, written
`meta-llama/Llama-3.1-8B-Instruct`. It is kept as written, and the name may
hold the `:` and `@` of a version tag. It is stored as a column for each.

### Text forms and ISBN-10

To read an old ten-digit ISBN, use `text.parse(raw, as: Isbn, form:
CodeForm.isbn10)`. It takes nine digits and a check character, a digit or `X`
in either case, with no hyphens. It gives the 13-digit ISBN: `978`, the first
nine digits and a new check digit.

A wrong check character is `malformed`. You can't write one back: asking
`text.from` for that form is `type.temporal_option_unused`.

## Logic and bits
<!-- topic: logic-and-bits -->

The logical operators are `and`, `or` and `not` ([Expressions and
operators](03-logic.md#expressions-and-operators)). For exclusive or on `Bool`,
use `!=`. Any other gate is a one-line function:

```jadpo fragment
function nand(a: Bool, b: Bool) -> Bool {
    return not (a and b)
}
```

There are no bitwise operations on `Int` or `Bytes`: no and, or, xor, not or
shifts. Hold flags as a `Set` of an enum. For bit-packed data, such as a
device's payloads, use the provider package that knows the format.

## Geospatial types
<!-- topic: geospatial-types -->

These 17 types hold places and shapes on the Earth: a point, a line, a polygon,
a bounding box, a circle, a map tile. All are in WGS84, the coordinate system
GPS uses. Every coordinate is a named field, so there is no pair of numbers
whose order you have to remember.

This section describes the types. For examples and for working with them, read
[Geospatial](20-geospatial.md): measuring, comparing, reading GeoJSON and WKT,
storing them in PostGIS, and querying by place. Routing and geocoding come from
provider packages.

### Points and coordinates

A **`Point`** is a `latitude`, a `longitude`, and an `altitude` that may
be `none`.

- A `Latitude` runs from -90 to 90 and a `Longitude` from -180 to 180, both
  ends included. So -180 and 180 are both the antimeridian.
- Each is a `Decimal` held as PostGIS stores it, as the shortest decimal of the
  nearest double ([Precision and
  determinism](20-geospatial.md#precision-and-determinism)). Every coordinate
  of up to 15 significant digits is kept unchanged, and `51.50720000001234567`
  is kept as `51.50720000001235`.
- The altitude is a `Length` above the WGS84 ellipsoid, or below it when negative.

A **`Bearing`** is a direction in degrees clockwise from true north, from 0
to 360. Both ends are north but they are different numbers, so if you compare
bearings, write north one way. For wind, it is the direction the wind comes
from.

### Geometries

A **`Geometry`** is any one of six shapes. Each variant holds its shape under
the variant's own name: `Geometry.polygon { polygon: zone }`. A `Point` is
above, and the other five are objects too:

- a `LineString` and a `MultiPoint` are their `points`;
- a `Polygon` is its `outer` ring and its `holes`;
- a `MultiLineString` is its `lines`;
- a `MultiPolygon` is its `polygons`.

### No text form

No geometry has a single text form, a `Point` included. Neither does a
`BoundingBox`, a `Circle`, an `EastingNorthing` or a `MapTile`. Any text for
one depends on the order of its numbers, which is easy to get wrong. So
`text.from` and `text.parse` on one are `type.mismatch`. For WKT, use the two
WKT operations ([GeoJSON and other
formats](20-geospatial.md#geojson-and-other-formats)).

### GeoJSON

A geometry's JSON is GeoJSON (RFC 7946). This is the one place where a position
is written `[longitude, latitude]`, and Jadpo handles the order for you. A
`Geometry` is written as the shape it holds, its `type` saying which, and not
in the tagged form other choices are sent in
([Enums](02-values-and-types.md#enums)).

Reading is strict:

- a latitude or a longitude out of range is refused, as `min` or `max` at
  its place in `coordinates`;
- a position is two or three numbers. A geometry's positions all have an
  altitude or none do (`altitudes_agree`; see [Altitudes are all or
  nothing](20-geospatial.md#altitudes-are-all-or-nothing));
- a line has two points or more, and a ring four or more, closed so that
  its last point is its first. Otherwise it is `min_length` or `format`;
- a multi-geometry has at least one part, and a polygon at least its outer ring;
- the members are `type`, `coordinates` and `bbox`. A `bbox` must be four or
  six numbers, and is otherwise ignored. `crs` and any other member are
  `unknown_field`;
- a `GeometryCollection` is refused. So is a `Feature` or a `FeatureCollection`
  where a geometry goes. Those two are types of their own, `Feature<G, P>` and
  `FeatureCollection<G, P>` ([GeoJSON and other
  formats](20-geospatial.md#geojson-and-other-formats)).

**Ring direction.** A ring may be read in either direction. It is always held
and written with the outer ring counterclockwise and each hole clockwise, as
RFC 7946 asks, a polygon built in code included. A ring with no area is kept as
it is. Whether the holes sit inside the outer ring, and whether rings cross, is
the rule `rings_valid` ([Polygons are valid when
built](20-geospatial.md#polygons-are-valid-when-built)).

**Numbers.** A coordinate is written as a JSON number, and an altitude in
metres with no trailing zeros. A `Latitude`, `Longitude` or `Bearing` on its
own is sent as text, as every `Decimal` is.

### Boxes, circles and other types

- **`BoundingBox`** is its sides by name: `south`, `west`, `north` and `east`.
  It is sent as those named fields, not as GeoJSON's `bbox` list. Its south is
  at or below its north (`south_not_above_north`). A west that is east of its
  east means that the box crosses the antimeridian. It is shown from its
  south-west corner to its north-east one.
- **`Circle`** is a `centre`, a `Point`, and a `radius`, a `Length` never
  below 0. It is sent as named fields, its centre as GeoJSON, and shown `1,000
  m around 51.5072° N, 0.1276° W`.
- **`Crs`** names a coordinate system: `EPSG:` and a code of 1 to 6 digits with
  no leading zero. WGS84 is `EPSG:4326`. URNs and `OGC:CRS84` aren't read.
- **`Geohash`** is 1 to 12 characters of geohash's base 32, in lower case only.
- **`H3Cell`** is a cell of Uber's H3 grid, as 15 lower-case hexadecimal
  digits. It is checked in full, so the index of an edge or a vertex isn't a
  cell.
- **`MapTile`** is a tile in OpenStreetMap's XYZ scheme, its rows counted from
  the north. Its `zoom` is from 0 to 30, and `x` and `y` are each below 2 to
  the power of the zoom (`within_zoom`). It is shown as a tile's URL writes it,
  `10/511/340`.
- **`EastingNorthing`** is a position on a national grid: an `easting` and a
  `northing`, `Decimal`s held as written, and its `Crs`. It is shown `easting
  530,000, northing 180,000 (EPSG:27700)`. It isn't converted to WGS84 ([What
  geospatial leaves out, and what to use
  instead](20-geospatial.md#what-geospatial-leaves-out-and-what-to-use-instead)).

### Shown, stored and matched

**Shown to people:** a latitude or a longitude is in the locale's digits, with
a degree sign and `N`, `S`, `E` or `W`, the same letters in every locale and
none for 0. A point is its latitude, its longitude, then its altitude. A line
or a ring is its points in brackets, joined by `; `, and a geometry made of
others is theirs in brackets, joined by `, `.

**Stored:**

| Type | Columns |
|---|---|
| A geometry | One PostGIS `geography` column, checked to its type ([Storing geometries](20-geospatial.md#storing-geometries)) |
| `BoundingBox`, `Circle` | Named columns ([Storing geometries](20-geospatial.md#storing-geometries)) |
| `Latitude`, `Longitude`, `Bearing` | One `numeric` |
| `Crs`, `Geohash`, `H3Cell` | One `text` |
| `MapTile`, `EastingNorthing` | One for each part, an easting's and a northing's `numeric` |

**Shapes:** `type.standard_exists` matches a type of yours that has a latitude
and a longitude by their common names, each built on `Int` or `Decimal`. A list
of such a type matches both `LineString` and `Polygon`, so the error names both
([Packages use the standard types](#packages-use-the-standard-types)).

**Personal data:** a position isn't personal data by itself, because it is as
often a depot's as a person's. Mark a person's position with the [`location`
category](15-personal-data.md#marking-personal-fields).

[What is built: Geospatial](20-geospatial.md#what-is-built) says which parts
are built.

## AI types
<!-- topic: ai-types -->

The AI types are the values an app passes to and from a model: chat messages,
vectors and embeddings, and token counts.

Here is one message, with no model involved. Save this as `main.jadpo` and run
`jadpo test main.jadpo`:

```jadpo check project=ai-types-first
test "a chat message is its role and its content" {
    var soup_question: ChatMessage = ChatMessage {
        role: ChatRole.user
        content: "Which soups are vegan?"
    }
    assert text.from(soup_question.role) == "user"
    assert soup_question.content == "Which soups are vegan?"
}
```

A message has a role, which says who wrote it, and its content. `ChatMessage`,
`ChatRole` and `text.` are built in, so there is nothing to declare.

This section describes the types. For calling a model, prompts, storing and
searching vectors, budgets, personal data and testing, read [AI](21-ai.md),
starting with [The `ai` capability](21-ai.md#the-ai-capability). The models
themselves come from provider packages ([External
services](11-integrations.md)). Jadpo doesn't train models.

### Messages

- **`ChatRole`** is `system`, `user`, `assistant` or `tool`, written and shown
  by that name in every locale.
- **`ChatMessage`** is its `role` and its `content`, any text. It is sent as
  `{"role": "user", "content": "..."}`, the shape OpenAI's, Anthropic's and
  Gemini's APIs share. It is stored in two `text` columns, and shown after its
  role: `user: Which soups are vegan?`.
- **Other members are refused,** such as a name, a tool call's ID, or content
  in parts (images, tool calls and results).
  [AI](21-ai.md#what-ai-leaves-out-and-what-to-use-instead) says what to use
  instead.
- **A message is `health` personal data,** whatever field holds it ([Personal
  data](15-personal-data.md)). What people write to a model can hold anything,
  medical details included. So it is never cached, and every read is recorded.

### Vectors

An embedding is a list of numbers a model makes from a text. Texts with similar
meanings have nearby numbers, which is how you search by meaning. A `Vector`
holds one.

Here a help article's embedding is three numbers, where a real model's are
1,536 or more:

```jadpo check project=embeddings
type ModelReply = Text {}

type EmbeddingUnreadable = Failure {
    kind: FailureKind.invalid_value
}

/// A help article's embedding, as the support site's model makes it.
type ArticleVector = Vector {
    dimensions: 3
}

/// A help article's embedding from the model's reply: JSON that isn't one
/// at all, or a vector of another length.
function article_vector(model_reply: ModelReply) fails EmbeddingUnreadable -> ArticleVector {
    return attempt json.read(model_reply, as: ArticleVector) {
        malformed: EmbeddingUnreadable
        mismatch: EmbeddingUnreadable
    }
}
```

| Line | What it does |
|---|---|
| `dimensions: 3` | Fixes how many numbers the vector has |
| `return attempt json.read(model_reply, as: ArticleVector) {` | Reads the model's reply |
| `mismatch: EmbeddingUnreadable` | It is JSON, but not a vector of three numbers |

```jadpo check project=embeddings file=main.test.jadpo
test "an embedding has its model's length" {
    var article_meaning: ArticleVector = attempt article_vector("[0.5,-0.25,1]")
    assert article_meaning == ArticleVector([0.5, -0.25, 1.0])
    assert article_vector("[0.5,-0.25]") fails EmbeddingUnreadable
    assert article_vector("[0.5,-0.25,1e39]") fails EmbeddingUnreadable
}
```

**Precision.** Models make single-precision numbers (32-bit floats), and
pgvector stores them that way. So a vector's items are held to that precision,
and storing one loses nothing:

- Building one from `0.123456789` keeps `0.12345679`.
- A number a client wrote with more digits (`-0.006929283495992422`) is read
  back to the float it was (`-0.0069292835`).
- An item closer to 0 than `1e-30` is held as 0. One of `1e38` or more is
  refused, as `max` (or `min` below 0) at its place in the list.

**A vector is a list** of 1 to 16,000 items, the most pgvector allows. In code
it is a `List<Decimal>`, so `list.sum` and the other list operations take it,
and you build one from a list: `Vector([0.5, -0.25])`. `==` compares its items
in order. It has no order of its own.

It is sent as a JSON list of numbers, not as text as other `Decimal`s are,
because every provider sends one that way. It is shown in brackets: `[0.5;
-0.25; 1]`.

**`dimensions:` fixes a vector type's length,** from 1 to 16,000: `type
ArticleVector = Vector { dimensions: 1536 }`. On a type not built on `Vector`
it is `type.constraint_base`.

- A vector of another length breaks the rule `dimensions`, not `min_length` or
  `max_length`.
- You need no `attempt` for a list written out with that many items, or for a
  value of a type with the same `dimensions:`. JSON and `json.read` check it.
  OpenAPI gives it as `minItems` and `maxItems`, and the API record lists it.
- A plain `Vector` has any length. `min_length` and `max_length` narrow it as
  they narrow a list.
- A type built on a vector type repeats its `dimensions:` or leaves it out. A
  different one, or one outside its lengths, is
  `type.constraint_contradiction`.

Two more rules come from how a vector is compared and indexed. One compared by
cosine can't be all zeros (`distance`), and one indexed at half precision has
items within ±65,504 (`min` and `max`). They are under [Storing a
vector](21-ai.md#storing-a-vector) and [The vector
index](21-ai.md#the-vector-index).

**No text form.** `text.from` and `text.parse` on a vector, an embedding, a
usage or a message are `type.mismatch`.

### Embeddings and token counts

- **`Embedding`** is its `model`, a `ModelId`, and its `vector`, a plain
  `Vector`. It is sent as named fields, and shown as its model, then its
  vector.
- **`TokenCount`** is a whole number from 0 to 9,007,199,254,740,991, the
  largest JavaScript holds safely. It is sent as a JSON number, stored in a
  `bigint`, and shown in the locale's digits with no unit. `<` orders it.
- **`TokenUsage`** is a call's `input`, `output` and `cached` tokens. `cached`
  is how many of the input tokens came from the provider's cache, or `none`
  where the provider doesn't say. It is never more than `input`
  (`cached_within_input`).
  - Its total is `input + output`. Work it out where you need it: a `total`
    member is refused.
  - A provider package whose provider counts cached tokens apart, as Anthropic
    does, adds them in.
  - It is sent as named fields, `cached` as `null` when it is `none`, stored in
    a `bigint` column for each, and shown the same in every locale: `input
    1,200, output 350, cached 800`.

Vectors, embeddings and counts aren't personal data on their own. Mark an
embedding of a person's text with that text's category.

### Stored and matched

**Stored:** a vector is one pgvector `vector(n)` column. An embedding is three
columns, two for its model and one for its vector ([Storing a
vector](21-ai.md#storing-a-vector)).

**Shapes:** `type.standard_exists` matches none of these, because `{ role,
content }` and `{ input, output }` are too common.

[What is built: AI](21-ai.md#what-is-built) says which parts of AI work
are built.

## Matter types
<!-- topic: matter-types -->

The Matter types are what a Matter device reports and accepts, as your app's
own kinds of data. A thermostat's setpoint is a `Temperature`, a lamp's
transition a `Duration` and a plug's draw a `Power`. Your code never handles a
raw number in hundredths of a degree. The types are generated from the Matter
specification.

Here a sensor's report is compared with the temperature a room is kept at:

```jadpo check project=matter-room-temperature
type RoomTemperature = Temperature {
    min: 5degC
    max: 30degC
}

/// Whether a sensor reads colder than its room is kept.
type Chilly = Bool {}

function reads_below(
    state: Matter.TemperatureMeasurement.State,
    wanted: RoomTemperature
) -> Chilly {
    return match state.measured_value {
        some(temperature) -> Chilly(temperature < wanted)
        none -> Chilly(false)
    }
}
```

| Line | What it does |
|---|---|
| `state: Matter.TemperatureMeasurement.State` | What a temperature sensor reports |
| `return match state.measured_value {` | The reading, a `Temperature?`. It is `none` while the sensor has none |
| `some(temperature) -> Chilly(temperature < wanted)` | Compares two temperatures |

```jadpo check project=matter-room-temperature file=main.test.jadpo
test "18 °C is too cold for a room kept at 20 °C" {
    var state: Matter.TemperatureMeasurement.State = make.Matter.TemperatureMeasurement.State {
        measured_value: 18degC
    }
    assert reads_below(state, 20degC)
}

test "a sensor with no reading isn't too cold" {
    var state: Matter.TemperatureMeasurement.State = make.Matter.TemperatureMeasurement.State {}
    assert not reads_below(state, 20degC)
}
```

`make.` builds a report in a test. Anything you leave out is the
specification's default, or `none` where it gives no default and the value may
be `none`. `RoomTemperature`, `Chilly` and `reads_below` are the example's own.

So a thermostat made with nothing given has the setpoint and limits a new one has:

```jadpo check project=matter-thermostat-defaults file=main.test.jadpo
test "a thermostat starts at the specification's defaults" {
    var heater: Matter.Thermostat.State = make.Matter.Thermostat.State {}
    assert heater.occupied_heating_setpoint == 20degC
    assert heater.abs_min_heat_setpoint_limit == 7degC
    assert heater.thermostat_running_mode == Matter.Thermostat.ThermostatRunningMode.off
    var dimmer: Matter.LevelControl.State = make.Matter.LevelControl.State {
        current_level: 128
    }
    assert dimmer.max_level == 254
    assert dimmer.on_off_transition_time == 0s
}
```

### How they are named

Every Matter type is under `Matter.`, so names such as `Thermostat` and
`Device` stay free for your app, and a new cluster never clashes with your
code. (A cluster is a group of things a device can do, such as switching on and
off.) `Matter` itself is a name you can't give a type, a domain or a package
(`type.standard_clash`):

```jadpo check project=matter-name-taken expect=type.standard_clash
/// What a household calls its devices.
type Matter = Text {
    max_length: 40
}
```

```text output
error: `Matter` is the name of Jadpo's Matter types
 --> main.jadpo:2:6
  |
2 | type Matter = Text {
  |      ^^^^^^ the Matter types' name
  reason: Every Matter type is written under `Matter.`, as `Matter.Thermostat.State` is, so the application's own type can't be called `Matter`, or `Matter.` would mean two things.
  next: Give this type a name of its own (agent)
  rule: type.standard_clash
  help: https://jadpo.dev/docs/errors/type.standard_clash

check failed: 1 error, 1 file
```

- **The controller's own types** are under `Matter.` directly:
  `Matter.Device`, `Matter.Endpoint`, `Matter.DeviceType`,
  `Matter.Cluster`, `Matter.SetupCode`, `Matter.Status`, and the device
  events ([Matter devices](11-integrations.md#matter-devices)).
- **Each cluster's types** are under its name as the specification writes
  it, in Pascal case: `Matter.OnOff`, `Matter.LevelControl`,
  `Matter.TemperatureMeasurement`, `Matter.Thermostat`. A cluster has:

| Type | Is |
|---|---|
| `Matter.<Cluster>.State` | Every attribute, as a record with a field each, in snake case |
| `Matter.<Cluster>.Attribute` | An enum naming each attribute, for `Changed`'s `changed` |
| `Matter.<Cluster>.Feature` | An enum naming each optional feature, as `Matter.Thermostat.Feature.presets` |
| `Matter.<Cluster>.Changed` | The event a report of the cluster becomes |
| `Matter.<Cluster>.<Command>` | Each command's fields, as `.requests` in a test holds them, with the `endpoint` |
| `Matter.<Cluster>.<Enum>`, `<Bitmap>`, `<Struct>` | Each enum, bitmap and struct the cluster defines, as `Matter.Thermostat.SystemMode` |

The connection's call groups are the clusters' names in snake case,
`home.level_control`, and its calls their commands', `move_to_level`.

### What each value becomes

| In the specification | In Jadpo |
|---|---|
| `bool` | `Bool` |
| An integer with no unit | `Int`, or a type with the attribute's bounds, such as `Matter.LevelControl.Level`, an `Int` from 0 to 254 |
| A temperature, in hundredths of a degree Celsius | `Temperature` |
| A temperature difference, such as a calibration or a dead band, in tenths or hundredths of a degree | `TemperatureDifference` |
| A percentage, whole, in halves or in hundredths, as a battery's charge or a relative humidity | `Percentage` |
| A time in tenths of a second, seconds, minutes or milliseconds | `Duration` |
| A time since the epoch | `Instant` |
| A power in milliwatts, an energy in milliwatt-hours, a voltage in millivolts, a current in milliamperes, a frequency in hertz or millihertz, or a pressure | `Power`, `Energy`, `Voltage`, `Current`, `Frequency`, `Pressure`, `Illuminance`, converted from the unit the specification gives |
| A light level, sent as 10,000 times the base-10 logarithm of its lux, plus 1 | `Illuminance`, in lux to the nearest thousandth. `0lx` is a light too low for the sensor to measure, and `none` no reading |
| A reactive or apparent power or energy, in millivolt-amperes (reactive) or their hours | `Int`, in the specification's unit, which Jadpo has no quantity for |
| An endpoint's number | `Matter.EndpointNumber`, an `Int` from 0 to 65534 |
| A character string | `Text`, with its maximum length |
| An octet string | `Bytes`, or a type of its own when it names something, as `Matter.Thermostat.PresetHandle` |
| An enum | An `Enum`, its values in snake case |
| A bitmap | A `Set` of an enum of its bits |
| A struct | A record type of its fields |
| A list | A `List` |
| A nullable value, or an attribute the endpoint doesn't have | The type with `?` |

Where the specification gives null a meaning, it is a variant instead.
`Matter.OnOff.StartUpOnOff` has `previous` for null, the state the device had
before it lost power.

Each enum also has `other: { value: Int }`, for a value that Jadpo's version of
the specification doesn't name, so a newer device still reports.

### The devices

Jadpo follows Matter 1.6, and knows the lights, plugs, sensors, thermostats and
radiator valves most homes have:

| Device | Device type | Its clusters |
|---|---|---|
| A light | `on_off_light`, `dimmable_light` | `OnOff`, and `LevelControl` for a dimmable one |
| A plug socket | `on_off_plug_in_unit`, `dimmable_plug_in_unit` | `OnOff`, and `LevelControl` for a dimmable one |
| A plug that meters what it powers | `electrical_sensor`, beside the plug's own | `ElectricalPowerMeasurement`, `ElectricalEnergyMeasurement` or both, and `PowerTopology` |
| A thermostat, or a radiator valve | `thermostat` | `Thermostat`, and often `ThermostatUserInterfaceConfiguration` |
| A temperature or humidity sensor | `temperature_sensor`, `humidity_sensor` | `TemperatureMeasurement`, `RelativeHumidityMeasurement` |
| A presence sensor, whether by radar, passive infrared or another way | `occupancy_sensor` | `OccupancySensing`, and often `BooleanStateConfiguration` for its sensitivity |
| A light sensor | `light_sensor` | `IlluminanceMeasurement` |
| Anything on batteries | `power_source` | `PowerSource` |

A device can have several types, each on its own endpoint, a numbered part of
the device. A metering plug is both a plug and an electrical sensor, and a
battery sensor both a sensor and a power source. A device with types Jadpo
doesn't know still pairs, and you can use the clusters Jadpo knows.

**A radiator valve** has no type of its own in Matter, up to 1.6. It is a
`thermostat`, usually with heating and no cooling, so its
`control_sequence_of_operation` is `heating_only`. It usually runs on
batteries, so it has `PowerSource` too, and on Thread.

- To tell a valve from a wall thermostat, use your app's own records or the
  device's product.
- The specification has no attribute for how far a valve is open. Older devices
  report `pi_heating_demand`, the heating demand in percent. It is deprecated
  since 1.5.1, and still read from a device that sends it ([When the
  specification grows](#when-the-specification-grows)).
- Its child lock is `ThermostatUserInterfaceConfiguration`'s `keypad_lockout`.

### The clusters

| Cluster | Attributes | Commands and writes |
|---|---|---|
| `Matter.OnOff` | `on_off`, `global_scene_control`, `on_time`, `off_wait_time`, `start_up_on_off` | `off`, `on`, `toggle`, `off_with_effect`, `on_with_recall_global_scene`, `on_with_timed_off`; writes `on_time`, `off_wait_time` and `start_up_on_off` |
| `Matter.LevelControl` | `current_level`, `remaining_time`, `min_level`, `max_level`, `options`, `on_off_transition_time`, `on_level`, `on_transition_time`, `off_transition_time`, `default_move_rate`, `start_up_current_level` | `move_to_level`, `move`, `step` and `stop`, each with its `_with_on_off` form; writes `options`, `on_level`, the transition times, `default_move_rate` and `start_up_current_level` |
| `Matter.ElectricalPowerMeasurement` | `power_mode`, `number_of_measurement_types`, `accuracy`, `ranges`; `active_power` and `rms_power` as a `Power`, `voltage` and `rms_voltage` as a `Voltage`, `active_current`, `reactive_current`, `apparent_current`, `rms_current` and `neutral_current` as a `Current`, `frequency` as a `Frequency`; `reactive_power` and `apparent_power` as an `Int`; `harmonic_currents`, `harmonic_phases`, `power_factor` | None |
| `Matter.ElectricalEnergyMeasurement` | `accuracy`; `cumulative_energy_imported` and `exported`, `periodic_energy_imported` and `exported`, each an `Energy` with the times it covers; `cumulative_energy_reset` | None |
| `Matter.PowerTopology` | `available_endpoints`, `active_endpoints`: which endpoints a meter measures | None |
| `Matter.Thermostat` | `local_temperature`, `outdoor_temperature`, `occupancy`; the heating and cooling setpoints, occupied and unoccupied, their limits and `min_setpoint_dead_band`; `local_temperature_calibration`, `remote_sensing`, `control_sequence_of_operation`, `system_mode`, `thermostat_running_mode`, `thermostat_running_state`; `temperature_setpoint_hold` and its duration; `setpoint_change_source`, `setpoint_change_amount` and its timestamp; `emergency_heat_delta`; the `ac_` attributes of an air conditioner; with presets, `presets`, `preset_types`, `number_of_presets` and `active_preset_handle`; with schedules, `schedules`, `schedule_types`, their counts and `active_schedule_handle`; `setpoint_hold_expiry_timestamp`; and, deprecated, `pi_cooling_demand`, `pi_heating_demand`, `hvac_system_type_configuration`, `thermostat_programming_operation_mode` and the setbacks | `setpoint_raise_lower`, `set_active_schedule_request`, `set_active_preset_request`; writes the setpoints and their limits, `min_setpoint_dead_band`, `local_temperature_calibration`, `remote_sensing`, `control_sequence_of_operation`, `system_mode`, the hold and its duration, `emergency_heat_delta` and the `ac_` settings |
| `Matter.ThermostatUserInterfaceConfiguration` | `temperature_display_mode`, `keypad_lockout`, `schedule_programming_visibility` | Writes each |
| `Matter.TemperatureMeasurement` | `measured_value`, `min_measured_value`, `max_measured_value` as a `Temperature`, `tolerance` as a `TemperatureDifference` | None |
| `Matter.RelativeHumidityMeasurement` | `measured_value`, `min_measured_value`, `max_measured_value` and `tolerance` as a `Percentage` | None |
| `Matter.IlluminanceMeasurement` | `measured_value`, `min_measured_value`, `max_measured_value` as an `Illuminance`, `tolerance`, `light_sensor_type` | None |
| `Matter.OccupancySensing` | `occupancy`, a `Set` that holds `occupied` while someone is there; `occupancy_sensor_type` and `occupancy_sensor_types`; `hold_time` as a `Duration`, how long the sensor waits after it last senses someone before it says no one is there, and `hold_time_limits`; and the older `pir_`, `ultrasonic_` and `physical_contact_` delays and thresholds | Writes `hold_time`, the delays and the thresholds |
| `Matter.BooleanStateConfiguration` | `current_sensitivity_level`, from 0, the least sensitive, `supported_sensitivity_levels`, how many there are, and `default_sensitivity_level`; `alarms_active`, `alarms_suppressed`, `alarms_enabled`, `alarms_supported`, `sensor_fault` | `suppress_alarm`, `enable_disable_alarm`; writes `current_sensitivity_level` |
| `Matter.PowerSource` | `status`, `order`, `description`, `endpoint_list`; when wired, `wired_present`, the `wired_` voltages, frequency and currents, `wired_current_type` and `active_wired_faults`; on batteries, `bat_percent_remaining` as a `Percentage`, `bat_voltage` as a `Voltage`, `bat_time_remaining`, `bat_charge_level`, `bat_present`, the replacement attributes, the designations and chemistry, `bat_capacity`, `bat_quantity`, the charging attributes and the faults | None |

**A thermostat's presets and schedules** can be read, and you make one active
with `set_active_preset_request` or `set_active_schedule_request`. You can't
change what one holds from Jadpo: a person edits it in the device's own app.
Weekly schedule commands from earlier versions, 1.6's thermostat suggestions
and the cluster's own events can't be used.

**A meter's readings** are quantities, so they go straight into a [time-series
entity](05-data.md#time-series-entities-on-timescaledb).

**Every type has a page in `jadpo help`,** with its attributes' units, limits
and defaults. `jadpo help Matter.Thermostat.State` lists every attribute above,
and `jadpo help Matter.Thermostat.SystemMode` each mode with its number.
An app can't read attributes a maker defines outside the specification.
[`jadpo matter read`](14-tooling.md#jadpo-matter) shows you what a device holds
of them.

### When the specification grows

Each release of Jadpo names the Matter version it follows, now 1.6. A release
that follows a newer one adds clusters, attributes, commands and enum values.
None is removed before a major release.

- **A deprecated attribute,** such as `pi_heating_demand`, stays as an optional
  field. It is read from devices that still send it, and marked deprecated in
  `jadpo help`.
- **A newly named enum value** was `other` before. A `match` that names every
  variant stops compiling until it handles the new one, as when you add a
  variant to your own enum. The release notes list each one.

## Coming from TypeScript
<!-- topic: coming-from-typescript (was how-the-five-languages-compare) -->

If you know TypeScript, a few of the standard library's choices will
differ from what you expect:

- Text length counts code points, as `max_length` does, not UTF-16 units.
- There are no negative positions. To cut from the end, use
  `keep_last(x, 2)`, not `slice(-2)`.
- Rounding is named every time, with `rounding:`, never a hidden default.
- Exact decimals and `Money`, in minor units with a currency, are built
  in.
- `list.sort_by(items, key)` gives a new list, sorted by a key, never in
  place and never comparing as strings by default.
- Hashing, `hash.sha256`, is an ordinary call, not asynchronous, and
  password hashing is `crypto.hash_password`, Argon2id with no choices.

The [design notes](notes/19-standard-library.md#how-the-five-languages-compare)
compare TypeScript, Rust, Go, Elixir and Python on each of these.

## What is built
<!-- topic: standard-library-built -->

| Feature | Status |
|---|---|
| Everything on this page not listed below | Built |
| [Matter types](#matter-types) | Built, for the clusters and device types listed there |
| A swapped type held inside a value stored as JSON, such as a `List<Slot>` | Built ([Swap to the standard type](#swap-to-the-standard-type)) |
| Converting a swapped type held in a column of its own, such as a `type.standard_clash` on a `Text` | Built ([Swap to the standard type](#swap-to-the-standard-type)) |
| A backfill of a new required amount of money | Built ([Storing money](#storing-money)) |
| What [Personal data](15-personal-data.md) does with each standard type's personal data category | Built ([What is built: Personal data](15-personal-data.md#what-is-built)) |
| The rest of geospatial | Built ([What is built: Geospatial](20-geospatial.md#what-is-built)) |
| The rest of AI | Partly built: [What is built: AI](21-ai.md#what-is-built) says which parts |

## Errors

Every error the standard library can produce, with an example that
triggers it and the compiler's real output from `jadpo check`. The
examples are checked as loose files.

- [`type.key_as_value`](../errors/type.key_as_value.md)
- [`type.standard_clash`](../errors/type.standard_clash.md)
- [`type.standard_exists`](../errors/type.standard_exists.md)
- [`semantic.standard_operation_moved`](../errors/semantic.standard_operation_moved.md)
- [`type.argument_negative`](../errors/type.argument_negative.md)
- [`type.argument_empty`](../errors/type.argument_empty.md)
- [`type.money_split`](../errors/type.money_split.md)
- [`type.unit_required`](../errors/type.unit_required.md)
- [`type.unit_unknown`](../errors/type.unit_unknown.md)
- [`syntax.percent_ambiguous`](../errors/syntax.percent_ambiguous.md)
- [`type.temporal_format_part_missing`](../errors/type.temporal_format_part_missing.md)
- [`type.variant_retired`](../errors/type.variant_retired.md)
- [`type.reserved_variant_name`](../errors/type.reserved_variant_name.md)
- [`type.random_context`](../errors/type.random_context.md)
- [`type.password_hash_exposed`](../errors/type.password_hash_exposed.md)
- [`type.secret_exposed`](../errors/type.secret_exposed.md)
- [`type.password_sent_to_provider`](../errors/type.password_sent_to_provider.md)
- [`type.setup_code_sent_to_provider`](../errors/type.setup_code_sent_to_provider.md)
