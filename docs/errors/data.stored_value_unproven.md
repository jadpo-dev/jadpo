# `data.stored_value_unproven`

An update by `id` works out a new value from a stored field, and the value could break its type's rules, or it leaves a field an entity's rule reads as stored, and the database can't check the rule.

## Why Jadpo refuses it

An update by `id`, such as a counter, lets the database work out the new
value from the stored one as it writes. Nothing in Jadpo sees that value
before it is stored, so it is safe in only two cases:

- The declared ranges prove the value always follows its type's rules.
- A block after the construction maps each rule the value can break to a
  failure, and the statement checks those rules.

The database can check the `min` and `max` of a number, an amount or a
duration, and text's lengths. A rule it can't check as Jadpo does, such
as a `pattern`, needs the record loaded first.

Here `stock` is at most 1000, and the stored value plus 1 could be 1001.
Jadpo won't decide for you what happens at the limit: either the action
fails there, or the limit goes.

A rule across the entity's fields may read a field that an update by
`id` leaves as it is. The statement then checks the rule too, against
the stored value ([Rules across an entity's
fields](../language/05-data.md#rules-across-an-entitys-fields)). So the
rule needs a form that PostgreSQL works out as Jadpo does.

## What it looks like

main.jadpo:

```jadpo check project=e-stored-value-unproven expect=data.stored_value_unproven
type Stock = Int {
    min: 0
    max: 1000
}

entity Product {
    id: Uuid
    stock: Stock
}

action restock(product_id: Product.id) fails ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: Stock(Product.stock + 1)
        }
    }
}
```

```text output
error: `Product.update` by `id` could store a value that breaks `max: 1000`
 --> main.jadpo:14:20
   |
14 |             stock: Stock(Product.stock + 1)
   |                    ^^^^^^^^^^^^^^^^^^^^^^^^ worked out by the database
  reason: The database works out a value from `Product`'s stored fields when it writes, so nothing checks it before it is stored: the declared ranges must prove it follows its type's rules, or a block after the construction must map each rule it can break to a failure, which the statement then checks.
  next: Map each rule in a block after the construction, `Stock(...) { max: SomeFailure }`, naming a `conflict` failure, or loosen the type's rules (human)
  rule: data.stored_value_unproven
  help: https://jadpo.dev/docs/errors/data.stored_value_unproven

check failed: 1 error, 1 file
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides what restocking a full product does.

In this example, the update by `id` leaves a field as it is stored, and
a rule across the entity's fields reads that field. The rule is a
`match` on a field that may be `none`:

```jadpo check project=e-stored-value-unproven-rule expect=data.stored_value_unproven
type Nights = Int {
    min: 1
    max: 30
}

type Note = Text {
    max_length: 80
}

type TooLong = Failure {
    kind: FailureKind.conflict
}

entity Stay {
    id: Uuid
    nights: Nights
    note: Note?

    rule short_when_noted: match note {
        none -> true
        some(written) -> nights <= 7
    }
}

action lengthen(stay_id: Stay.id, nights: Nights) fails StayNotFound, TooLong -> Stay {
    return attempt Stay.update(stay_id) {
        set: {
            nights: nights
        }
        conflict: {
            Stay.short_when_noted: TooLong
        }
    }
}
```

```text output
error: `Stay.update` by `id` leaves `note` as stored, and the database can't check `Stay.short_when_noted`
 --> main.jadpo:26:20
   |
26 |     return attempt Stay.update(stay_id) {
   |                    ^^^^^^^^^^^ checked by the database
  reason: A change the database works out from the stored record checks `Stay.short_when_noted` in its statement, against the values stored, and its condition has no SQL form PostgreSQL works out as Jadpo does: it reads a field that may be `none`, one kept as JSON or sealed, or uses a `match`, a call, or an ordering of text.
  next: Load the record and update it, `Stay.update(<record>)`, so the rule is checked before the statement, or give `note` in `set:` (human)
  rule: data.stored_value_unproven
  help: https://jadpo.dev/docs/errors/data.stored_value_unproven

check failed: 1 error, 1 file
```

## How to fix it

The question is whether a product's stock may pass 1000.

**If it may not**, map `max:` to a failure of kind `conflict` in a block
after the construction:

```jadpo fragment
type StockFull = Failure {
    kind: FailureKind.conflict
}

action restock(product_id: Product.id) fails ProductNotFound, StockFull -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: Stock(Product.stock + 1) {
                max: StockFull
            }
        }
    }
}
```

```jadpo check project=e-stored-value-unproven-fix-1 hidden
type Stock = Int {
    min: 0
    max: 1000
}

entity Product {
    id: Uuid
    stock: Stock
}

type StockFull = Failure {
    kind: FailureKind.conflict
}

action restock(product_id: Product.id) fails ProductNotFound, StockFull -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: Stock(Product.stock + 1) {
                max: StockFull
            }
        }
    }
}
```

Restocking a product that holds 1000 now fails with `StockFull`, and the
stock stays as it was.

The statement checks `max:` as it works the value out, so the update is
still one step. The action loads no record and runs at read committed,
so two requests restocking the same product at once don't make each
other run again ([A one-step update that
refuses](../language/06-reads-and-writes.md#a-one-step-update-that-refuses)).

You could also load the product and build the value with `attempt`
before the update. But then a request changing the same product at the
same time makes the action run again.

**If it may**, remove `max:` from `Stock`. A stock of at least 0 plus 1
is always at least 0, so the ranges prove the value. `main.jadpo`
becomes:

```jadpo check project=e-stored-value-unproven-fix-2
type Stock = Int {
    min: 0
}

entity Product {
    id: Uuid
    stock: Stock
}

action restock(product_id: Product.id) fails ProductNotFound -> Product {
    return attempt Product.update(product_id) {
        set: {
            stock: Stock(Product.stock + 1)
        }
    }
}
```

The update stays one statement worked out by the database, and stock has
no upper limit anywhere it is used.

**If the update leaves a field an entity's rule reads as stored**, load the record
first, so the rule is checked against it before the statement is sent:

```jadpo check project=e-stored-value-unproven-rule-fix
type Nights = Int {
    min: 1
    max: 30
}

type Note = Text {
    max_length: 80
}

type TooLong = Failure {
    kind: FailureKind.conflict
}

entity Stay {
    id: Uuid
    nights: Nights
    note: Note?

    rule short_when_noted: match note {
        none -> true
        some(written) -> nights <= 7
    }
}

action lengthen(stay: Stay, nights: Nights) fails TooLong -> Stay {
    return attempt Stay.update(stay) {
        set: {
            nights: nights
        }
        conflict: {
            Stay.short_when_noted: TooLong
        }
    }
}
```

Lengthening a stay with a note past 7 nights now fails with `TooLong`
before anything is sent, checked against the stay as it was loaded.

## Related

- [Rules across an entity's fields](../language/05-data.md#rules-across-an-entitys-fields)
- [Counters and other one-step updates](../language/06-reads-and-writes.md#counters-and-other-one-step-updates)
- [A one-step update that refuses](../language/06-reads-and-writes.md#a-one-step-update-that-refuses)
- [Which isolation level an action runs at](../language/06-reads-and-writes.md#which-isolation-level-an-action-runs-at)
- [Building a value at run time](../language/04-failures.md#building-a-value-at-run-time)
- [When a value can't break its type](../language/04-failures.md#when-a-value-cant-break-its-type)
