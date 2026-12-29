# `layout.promotion_required`

A declaration is used beyond the file that holds it.

## Why Jadpo refuses it

A declaration used by one file lives in that file, next to what it serves.
Once a second file uses it, it belongs to neither of them, so it moves to a
file of its own in the folder for its kind. Then the `use` line says where
it is, and nothing depends on a file named after something else.

## What it looks like

`snooze_todo.jadpo` declares `SnoozeDays`, and `postpone_all.jadpo` uses it
too.

```jadpo check project=e-promotion file=app.jadpo hidden
application {}
```

`domains/planning/actions/postpone_all.jadpo`:

```jadpo check project=e-promotion file=domains/planning/actions/postpone_all.jadpo
use planning/actions { SnoozeDays }

action postpone_all(days: SnoozeDays) -> Unit {}
```

`domains/planning/actions/snooze_todo.jadpo`:

```jadpo check project=e-promotion file=domains/planning/actions/snooze_todo.jadpo expect=layout.promotion_required
type SnoozeDays = Int {
    min: 1
    max: 30
}

action snooze_todo(days: SnoozeDays) -> Unit {}
```

```text output
error: `SnoozeDays` is used beyond this file
 --> domains/planning/actions/snooze_todo.jadpo:1:6
  |
1 | type SnoozeDays = Int {
  |      ^^^^^^^^^^ used by another file
  reason: A type used by one file lives in it; once another file uses it, it moves to a file of its own in `domains/planning/types/`. `domains/planning/actions/postpone_all.jadpo` uses it too.
  next: Move `SnoozeDays` to `domains/planning/types/snooze_days.jadpo`, or run `jadpo fmt --layout`, which moves it and updates the imports (agent)
  fix:
    domains/planning/types/snooze_days.jadpo
    1 + type SnoozeDays = Int {
    2 +     min: 1
    3 +     max: 30
    4 + }
    1 - type SnoozeDays = Int {
    2 -     min: 1
    3 -     max: 30
    4 - }
    … 1 more line
  rule: layout.promotion_required
  help: https://jadpo.dev/docs/errors/layout.promotion_required

check failed: 1 error, 3 files

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

Moving to the right folder isn't enough when the file holds more than
one declaration. Once another file uses the second one, it needs a file
of its own, so that every name a `use` line brings in is
`<folder>/<name>.jadpo`. The edit makes the move, and
`jadpo fmt --layout` makes it and updates the imports:

```jadpo check project=e-promotion-file file=app.jadpo hidden
application {}
```

`domains/sales/types/basket.jadpo`:

```jadpo check project=e-promotion-file file=domains/sales/types/basket.jadpo expect=layout.promotion_required
type DiscountCode = Text {
    max_length: 12
}

type Basket = Object {
    code: DiscountCode
}
```

```text output
error: `DiscountCode` is used beyond this file
 --> domains/sales/types/basket.jadpo:1:6
  |
1 | type DiscountCode = Text {
  |      ^^^^^^^^^^^^ used by another file
  reason: A declaration another file uses has a file of its own named after it, so its `use` line says where it is; `DiscountCode` is in `basket.jadpo`, named after another declaration, and moves to `domains/sales/types/`. `domains/sales/actions/apply_code.jadpo` uses it too.
  next: Move `DiscountCode` to `domains/sales/types/discount_code.jadpo`, or run `jadpo fmt --layout`, which moves it and updates the imports (agent)
  fix:
    domains/sales/types/discount_code.jadpo
    1 + type DiscountCode = Text {
    2 +     max_length: 12
    3 + }
    1 - type DiscountCode = Text {
    2 -     max_length: 12
    3 - }
    1 + use sales/types { DiscountCode }
  rule: layout.promotion_required
  help: https://jadpo.dev/docs/errors/layout.promotion_required

check failed: 1 error, 3 files

next: jadpo fix  fixes this error for you, then checks again
```

`domains/sales/actions/apply_code.jadpo`:

```jadpo check project=e-promotion-file file=domains/sales/actions/apply_code.jadpo
use sales/types { Basket, DiscountCode }

action apply_code(basket: Basket, code: DiscountCode) -> Unit {}
```

A move whose new file would carry another declaration's name too is left
for you: `ListBooks`'s own file would be `list_books.jadpo`, action
`list_books`'s name, which is `naming.folded_collision`. The error says to
rename the type first, and `jadpo fmt --layout` refuses the move until then:

```jadpo check project=e-promotion-folded file=app.jadpo hidden
application {}
```

`domains/shop/actions/browse_books.jadpo`:

```jadpo check project=e-promotion-folded file=domains/shop/actions/browse_books.jadpo
use shop/actions { ListBooks }

action browse_books(filter: ListBooks) -> Unit {}
```

`domains/shop/actions/list_books.jadpo`:

```jadpo check project=e-promotion-folded file=domains/shop/actions/list_books.jadpo expect=layout.promotion_required
type ListBooks = Input {
    page_size: PageSize {
        default: 25
    }
}

action list_books(filter: ListBooks) -> Unit {}
```

```text output
error: `ListBooks` is used beyond this file
 --> domains/shop/actions/list_books.jadpo:1:6
  |
1 | type ListBooks = Input {
  |      ^^^^^^^^^ used by another file
  reason: A type used by one file lives in it; once another file uses it, it moves to a file of its own in `domains/shop/types/`. `domains/shop/actions/browse_books.jadpo` uses it too. Its own file would be `list_books.jadpo`, the file name of `list_books`, an action in `domains/shop/actions/list_books.jadpo`.
  next: Rename `ListBooks` first, so its file name differs from `list_books`'s, then move it to `domains/shop/types/` (agent)
  rule: layout.promotion_required
  help: https://jadpo.dev/docs/errors/layout.promotion_required

check failed: 1 error, 3 files
```

A message another domain calls moves to `shared/translations/`, with its
wording in every language. `billing` calls `shipping`'s public `Parcels`:

```jadpo check project=e-promotion-message file=app.jadpo hidden
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-promotion-message file=shared/types/parcel_count.jadpo hidden
/// How many parcels.
type ParcelCount = Int {
    min: 0
}
```

```jadpo check project=e-promotion-message file=domains/shipping/translations/en_gb.jadpo hidden
translations {
    parcels: {
        one: "{count} parcel"
        other: "{count} parcels"
    }
}
```

`domains/billing/actions/bill_parcels.jadpo`:

```jadpo check project=e-promotion-message file=domains/billing/actions/bill_parcels.jadpo
use shared/types { ParcelCount }

/// The parcels a bill is for, in the reader's language.
action bill_parcels(count: ParcelCount, reader: Locale) -> PresentationText {
    return translations.shipping.parcels(count: count, locale: reader)
}
```

`domains/shipping/translations/parcels.jadpo`:

```jadpo check project=e-promotion-message file=domains/shipping/translations/parcels.jadpo expect=layout.promotion_required
/// How many parcels an order has.
public type Parcels = Message {
    count: PluralCount
}
```

```text output
error: `Parcels` is used beyond this domain
 --> domains/shipping/translations/parcels.jadpo:2:13
  |
2 | public type Parcels = Message {
  |             ^^^^^^^ used by another domain
  reason: A message used by one domain lives in its `translations/` folder; once another domain calls it, it moves to `shared/translations/` with its wording. `domains/billing/actions/bill_parcels.jadpo` uses it too.
  next: Move `Parcels` and its wording to `shared/translations/`, or run `jadpo fmt --layout`, which moves them and calls it as `translations.shared.parcels` (agent)
  fix:
    shared/translations/parcels.jadpo
    1 + /// How many parcels an order has.
    2 + public type Parcels = Message {
    3 +     count: PluralCount
    4 + }
    1 - /// How many parcels an order has.
    2 - public type Parcels = Message {
    3 -     count: PluralCount
    4 - }
    … 16 more lines
  rule: layout.promotion_required
  help: https://jadpo.dev/docs/errors/layout.promotion_required

check failed: 1 error, 5 files
```

## How to fix it

**If you want Jadpo to make the move**, run the formatter. It moves the
declaration and updates every import:

```sh
jadpo fmt --layout
```

```jadpo check project=e-promotion-fix file=app.jadpo hidden
application {}
```

```jadpo check project=e-promotion-fix file=domains/planning/types/snooze_days.jadpo hidden
type SnoozeDays = Int {
    min: 1
    max: 30
}
```

```jadpo check project=e-promotion-fix file=domains/planning/actions/postpone_all.jadpo hidden
use planning/types { SnoozeDays }

action postpone_all(days: SnoozeDays) -> Unit {}
```

```jadpo check project=e-promotion-fix file=domains/planning/actions/snooze_todo.jadpo hidden
use planning/types { SnoozeDays }

action snooze_todo(days: SnoozeDays) -> Unit {}
```

`SnoozeDays` now has its own file in `domains/planning/types/`, and both
actions import it from there.

**If its new file would take another declaration's name**, rename it first,
as `next:` says. The formatter then makes the move. In
`domains/shop/types/book_filter.jadpo`:

```jadpo check project=e-promotion-rename file=domains/shop/types/book_filter.jadpo
type BookFilter = Input {
    page_size: PageSize {
        default: 25
    }
}
```

```jadpo check project=e-promotion-rename file=app.jadpo hidden
application {}
```

```jadpo check project=e-promotion-rename file=domains/shop/actions/browse_books.jadpo hidden
use shop/types { BookFilter }

action browse_books(filter: BookFilter) -> Unit {}
```

```jadpo check project=e-promotion-rename file=domains/shop/actions/list_books.jadpo hidden
use shop/types { BookFilter }

action list_books(filter: BookFilter) -> Unit {}
```

The type has a file of its own, whose name is no other declaration's, and
both actions use it from there.

**If a message moves**, the formatter takes its wording and its calls with
it: `jadpo fmt --layout` moves `Parcels` to
`shared/translations/parcels.jadpo`, its English wording to
`shared/translations/en_gb.jadpo`, and calls it as
`translations.shared.parcels`. In `domains/billing/actions/bill_parcels.jadpo`:

```jadpo check project=e-promotion-message-fix file=domains/billing/actions/bill_parcels.jadpo
use shared/types { ParcelCount }

/// The parcels a bill is for, in the reader's language.
action bill_parcels(count: ParcelCount, reader: Locale) -> PresentationText {
    return translations.shared.parcels(count: count, locale: reader)
}
```

```jadpo check project=e-promotion-message-fix file=app.jadpo hidden
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-promotion-message-fix file=shared/types/parcel_count.jadpo hidden
/// How many parcels.
type ParcelCount = Int {
    min: 0
}
```

```jadpo check project=e-promotion-message-fix file=shared/translations/parcels.jadpo hidden
/// How many parcels an order has.
public type Parcels = Message {
    count: PluralCount
}
```

```jadpo check project=e-promotion-message-fix file=shared/translations/en_gb.jadpo hidden
translations {
    parcels: {
        one: "{count} parcel"
        other: "{count} parcels"
    }
}
```

`Parcels` and its wording are now shared, so every domain calls the one
message through `translations.shared`.

## Related

- [Sharing and promotion](../language/01-project-layout-and-modules.md#sharing-and-promotion)
- [How a promotion happens](../language/01-project-layout-and-modules.md#how-a-promotion-happens)
- [When two names clash](../language/01-project-layout-and-modules.md#when-two-names-clash)
- [Where translations live](../language/10-configuration-and-time.md#where-translations-live)
