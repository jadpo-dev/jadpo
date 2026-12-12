# `data.batch_write_order`

An action on D1 reads after a write, uses what an earlier write gave back, or carries on after a write is refused.

## Why Jadpo refuses it

D1 has no transaction an action can hold open. An action that writes a
D1 store runs its reads first, then sends all its writes together at
its end, as one batch that commits whole or not at all
([Actions on D1](../language/05-data.md#actions-on-d1)). Each write is
read before the batch goes, so what it gives back is known as the
action runs. Three things can't wait until the end that way:

- **A read after a write**, which would read the store before the write
  changed it.
- **A write that uses what an earlier write gave back**, such as the
  `id` of a record the action created: the record isn't in the store
  until the batch commits.
- **A write's refusal the action carries on from**, caught with an
  outcome `match` whose failure arm doesn't `reject`: the batch can only
  roll back whole.

A read after a write is put right by moving the read before the first
write, and a refusal carried on from by passing it on with `attempt`, or
a `reject` in each failure arm. An action that writes a PostgreSQL store
is accepted, and a fixture's writes on D1 are sent as they come, since it
only sets up a test.

## What it looks like

A bakery keeps its orders in D1. Taking an order creates it, then a line
for its cake that refers to it.

```jadpo check project=e-batch-write-order file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}
```

```jadpo check project=e-batch-write-order file=domains/bakery/types/customer_name.jadpo hidden
/// The name an order is collected under.
type CustomerName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=e-batch-write-order file=domains/bakery/types/cake_name.jadpo hidden
/// A cake on the menu.
type CakeName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=e-batch-write-order file=domains/bakery/entities/cake_order.jadpo hidden
use bakery/types { CustomerName }

/// A customer's order, collected in the shop.
entity CakeOrder {
    id: Uuid
    customer: CustomerName

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-batch-write-order file=domains/bakery/entities/order_line.jadpo hidden migrate=initial
use bakery/entities { CakeOrder }
use bakery/types { CakeName }

/// One cake in an order.
entity OrderLine {
    id: Uuid
    order_id: CakeOrder.id {
        on_delete: OnDelete.cascade
    }
    cake: CakeName

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

domains/bakery/actions/place_order.jadpo:

```jadpo check project=e-batch-write-order file=domains/bakery/actions/place_order.jadpo expect=data.batch_write_order
use bakery/entities { CakeOrder, OrderLine }
use bakery/types { CakeName, CustomerName }

/// Takes an order for one cake: the order, then its line.
action place_order(customer: CustomerName, cake: CakeName) -> CakeOrder {
    var order: CakeOrder = CakeOrder.create {
        set: {
            customer: customer
        }
    }
    OrderLine.create {
        set: {
            order_id: order.id
            cake: cake
        }
    }
    return order
}
```

```text output
error: `OrderLine.create` uses what `CakeOrder.create` writes, in an action on D1
 --> domains/bakery/actions/place_order.jadpo:11:5
   |
 6 |     var order: CakeOrder = CakeOrder.create {
   |                            ---------------- the write it uses
11 |     OrderLine.create {
   |     ^^^^^^^^^^^^^^^^ uses the earlier write
  reason: D1 has no transaction an action can hold open, so an action on it sends all its writes at its end, after its reads, each worked out from what it read: `OrderLine.create` needs what `CakeOrder.create` gives back.
  next: Work out `OrderLine.create` from what `place_order` read, or move it to an action of its own (agent)
  rule: data.batch_write_order
  help: https://jadpo.dev/docs/errors/data.batch_write_order

check failed: 1 error, 6 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If what the second write keeps belongs to the first record**, keep it
in that record, so the action makes one write:

```jadpo check project=e-batch-write-order-fix file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}
```

```jadpo check project=e-batch-write-order-fix file=domains/bakery/entities/cake_order.jadpo
use bakery/types { CakeName, CustomerName }

/// A customer's order, collected in the shop, with the cakes in it.
entity CakeOrder {
    id: Uuid
    customer: CustomerName
    cakes: List<CakeName>

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-batch-write-order-fix file=domains/bakery/actions/place_order.jadpo
use bakery/entities { CakeOrder }
use bakery/types { CakeName, CustomerName }

/// Takes an order for one cake, kept in the order itself.
action place_order(customer: CustomerName, cake: CakeName) -> CakeOrder {
    return CakeOrder.create {
        set: {
            customer: customer
            cakes: [cake]
        }
    }
}
```

```jadpo check project=e-batch-write-order-fix file=domains/bakery/types/customer_name.jadpo hidden
/// The name an order is collected under.
type CustomerName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=e-batch-write-order-fix file=domains/bakery/types/cake_name.jadpo hidden migrate=initial
/// A cake on the menu.
type CakeName = Text {
    min_length: 1
    max_length: 80
}
```

The order and its cakes are then one record, written by one statement
in the action's batch.

**If the records must be separate**, give the line an action of its own,
which the client calls once the order is placed:

```jadpo check project=e-batch-write-order-separate file=domains/bakery/actions/add_line.jadpo
use bakery/entities { CakeOrder, CakeOrderNotFound, OrderLine }
use bakery/types { CakeName }

/// Adds a cake to an order already placed.
action add_line(order_id: CakeOrder.id, cake: CakeName) fails CakeOrderNotFound -> OrderLine {
    return attempt OrderLine.create {
        set: {
            order_id: order_id
            cake: cake
        }
    }
}
```

```jadpo check project=e-batch-write-order-separate file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}
```

```jadpo check project=e-batch-write-order-separate file=domains/bakery/types/customer_name.jadpo hidden
/// The name an order is collected under.
type CustomerName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=e-batch-write-order-separate file=domains/bakery/types/cake_name.jadpo hidden
/// A cake on the menu.
type CakeName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=e-batch-write-order-separate file=domains/bakery/entities/cake_order.jadpo hidden
use bakery/types { CustomerName }

/// A customer's order, collected in the shop.
entity CakeOrder {
    id: Uuid
    customer: CustomerName

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-batch-write-order-separate file=domains/bakery/entities/order_line.jadpo hidden
use bakery/entities { CakeOrder }
use bakery/types { CakeName }

/// One cake in an order.
entity OrderLine {
    id: Uuid
    order_id: CakeOrder.id {
        on_delete: OnDelete.cascade
    }
    cake: CakeName

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-batch-write-order-separate file=domains/bakery/actions/place_order.jadpo hidden migrate=initial
use bakery/entities { CakeOrder }
use bakery/types { CustomerName }

/// Takes an order.
action place_order(customer: CustomerName) -> CakeOrder {
    return CakeOrder.create {
        set: {
            customer: customer
        }
    }
}
```

Each action then sends its one write in a batch of its own, and the
line's reference is checked against an order already in the database.
Or keep these records in a store with `driver: Driver.postgres`, where an
action's writes run one after another in its transaction.

## Related

- [Actions on D1](../language/05-data.md#actions-on-d1)
- [`data.write_before_call`](data.write_before_call.md)
