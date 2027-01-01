# `receiving.invalid`

A queue in `receiving:` isn't a connection a queue is read through, or doesn't say where each message's id and type are and which events it may be.

## Why Jadpo refuses it

`receiving:` turns each message on a queue into one of the app's events.
Each entry is named after the connection the queue is read through. That
is one of these, and never a database's connection, which reads no
queue:

- a connection to a package that provides `receiving`, such as Amazon
  SQS
- one with `driver: Driver.cloudflare_queues`, `driver: Driver.kafka` or
  `driver: Driver.websocket`
- one with `driver: Driver.mqtt`, whose `topics:` map each topic filter
  to the events its messages are

The entry then says three things:

- `id_at:` is where each message's id is, so a message delivered twice
  is kept once. A device's socket may leave it out, and each message
  then takes a new id.
- `events:` lists the events its messages may be.
- `type_at:` is where each message's type is, when `events:` lists more
  than one.

Without these, Jadpo can't tell which event a message is or whether it
has seen it before. It never guesses, since a message read wrongly would
be dropped or kept twice.

A broker's filters are written as MQTT writes them, and each `{name}`
level is a field of every event the filter lists. No two filters may
match one topic, so each message belongs to one filter and is kept once
([The MQTT driver](../language/11-integrations.md#the-mqtt-driver)).

A Matter connection's entry lists the events the app takes from its
devices: `Matter.<Cluster>.Changed` for each cluster it hears, and the
device events, such as `Matter.DeviceAdded`. Jadpo already knows how to
read what a device reports, so the entry has no `id_at:` or `type_at:`.
None of the app's own events can come from a device ([What devices
report](../language/11-integrations.md#what-devices-report)).

## What it looks like

app.jadpo:

```jadpo check project=e-receiving-invalid file=app.jadpo expect=receiving.invalid
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
    }
    receiving: {
        main: {
            id_at: "message_id"
            events: []
        }
    }
}
```

```text output
error: `main` isn't a connection a queue is read through
 --> app.jadpo:8:9
  |
8 |         main: {
  |         ^^^^ not a queue's connection
  reason: A queue in `receiving:` is a connection to a package that provides `receiving`, or one with `driver: Driver.cloudflare_queues`, `driver: Driver.kafka` or `driver: Driver.websocket`; it gives `id_at:`, where each message's id is in its body, `events:`, the events its messages may be, and `type_at:`, where each message's type is, unless it lists one event.
  next: Add `main` to `connections:` with the `package:` its queue is read through, `driver: Driver.cloudflare_queues`, `driver: Driver.kafka` or `driver: Driver.websocket`, or name one that is (agent)
  rule: receiving.invalid
  help: https://jadpo.dev/docs/errors/receiving.invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A queue that lists two events and doesn't say where each message's type
is is the same error:

```jadpo check project=e-receiving-invalid-type file=domains/stock/events/order_shipped.jadpo hidden
/// An order left the warehouse.
type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
```

```jadpo check project=e-receiving-invalid-type file=domains/stock/events/stock_low.jadpo hidden
/// A product is running out.
type StockLow = Event {
    wire_name: "stock.low"
    sku: Text {
        max_length: 40
    }
}
```

```jadpo check project=e-receiving-invalid-type file=config.jadpo hidden
config {
    main_url: PostgresUrl
}
```

```jadpo check project=e-receiving-invalid-type file=app.jadpo expect=receiving.invalid
use stock/events { OrderShipped, StockLow }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        warehouse_queue: {
            driver: Driver.cloudflare_queues
            queue: "warehouse-events"
            dead_letter_queue: "warehouse-events-dead"
        }
    }
    receiving: {
        warehouse_queue: {
            id_at: "message_id"
            events: [OrderShipped, StockLow]
        }
    }
}
```

```text output
error: `warehouse_queue` lists 2 events but doesn't say where each message's type is
 --> app.jadpo:16:9
   |
16 |         warehouse_queue: {
   |         ^^^^^^^^^^^^^^^ no `type_at:`
  reason: A queue in `receiving:` is a connection to a package that provides `receiving`, or one with `driver: Driver.cloudflare_queues`, `driver: Driver.kafka` or `driver: Driver.websocket`; it gives `id_at:`, where each message's id is in its body, `events:`, the events its messages may be, and `type_at:`, where each message's type is, unless it lists one event.
  next: Add `type_at:` with the member holding each message's type, such as `type_at: "type"` (agent)
  rule: receiving.invalid
  help: https://jadpo.dev/docs/errors/receiving.invalid

check failed: 1 error, 4 files
```

A Matter connection that lists an event no device sends is the same error:

```jadpo check project=e-receiving-invalid-matter file=domains/lighting/events/lamp_moved.jadpo hidden
/// A lamp was moved to another room.
type LampMoved = Event {
    room: Text {
        max_length: 40
    }
}
```

```jadpo check project=e-receiving-invalid-matter file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-receiving-invalid-matter file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [Matter.OnOff.Changed]
        }
    }
}
```

```jadpo check project=e-receiving-invalid-matter file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-receiving-invalid-matter file=app.jadpo expect=receiving.invalid
use lighting/events { LampMoved }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [Matter.OnOff.Changed, LampMoved]
        }
    }
}
```

```text output
error: `LampMoved` isn't an event a Matter connection receives
 --> app.jadpo:18:44
   |
18 |             events: [Matter.OnOff.Changed, LampMoved]
   |                                            ^^^^^^^^^ not one of its events
  reason: A Matter connection's entry in `receiving:` gives `events:`, the connection's own events the app takes: `Matter.<Cluster>.Changed` for each cluster whose reports it wants, which Jadpo subscribes to on every device that has it, and the device events, `Matter.DeviceAdded`, `Matter.PairingFailed`, `Matter.DeviceChanged`, `Matter.DeviceRemoved`, `Matter.ReachabilityChanged` and `Matter.PositionsChanged`. `min_interval:`, 1 second without it, is the least time between a device's reports, and `max_interval:`, 1 minute without it, the longest it goes without one: each a duration written out, at most an hour, the longest no shorter than the least.
  next: List `Matter.<Cluster>.Changed` for a cluster whose reports the app takes, or a device event, such as `Matter.DeviceAdded` (agent)
  rule: receiving.invalid
  help: https://jadpo.dev/docs/errors/receiving.invalid

check failed: 1 error, 4 files
```

## How to fix it

**If the queue is on Cloudflare Queues**, read it through a connection
of its own with `driver: Driver.cloudflare_queues`. Name that connection
in `receiving:`, and list the events its messages are. Each message's
event is kept in the outbox of `main`, the database that holds the app's
records, until its subscribers have it. In `app.jadpo`:

```jadpo fragment
    connections: {
        ...
        warehouse_queue: {
            driver: Driver.cloudflare_queues
            queue: "warehouse-events"
            dead_letter_queue: "warehouse-events-dead"
        }
    }
    receiving: {
        warehouse_queue: {
            id_at: "message_id"
            events: [OrderShipped]
        }
    }
```

```jadpo check project=e-receiving-invalid-fix-1 file=app.jadpo hidden
use stock/events { OrderShipped }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        warehouse_queue: {
            driver: Driver.cloudflare_queues
            queue: "warehouse-events"
            dead_letter_queue: "warehouse-events-dead"
        }
    }
    receiving: {
        warehouse_queue: {
            id_at: "message_id"
            events: [OrderShipped]
        }
    }
}
```

```jadpo check project=e-receiving-invalid-fix-1 file=config.jadpo hidden
config {
    main_url: PostgresUrl
}
```

```jadpo check project=e-receiving-invalid-fix-1 file=domains/stock/events/order_shipped.jadpo hidden
/// An order left the warehouse.
type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
```

```jadpo check project=e-receiving-invalid-fix-1 file=domains/stock/entities/shipment.jadpo hidden migrate=initial
/// An order that has left the warehouse.
entity Shipment {
    id: Uuid
    order: Text {
        max_length: 12
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

Each message on `warehouse-events` is now kept as an `OrderShipped`,
once whatever its `message_id`, and acknowledged once kept. One that
keeps failing reaches `warehouse-events-dead` and is parked for an
operator.

**If the queue carries several kinds of message**, say which member of
each message names its type, with `type_at:`. In `app.jadpo`:

```jadpo fragment
        warehouse_queue: {
            type_at: "type"
            id_at: "message_id"
            events: [OrderShipped, StockLow]
        }
```

```jadpo check project=e-receiving-invalid-fix-2 file=app.jadpo hidden
use stock/events { OrderShipped, StockLow }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        warehouse_queue: {
            driver: Driver.cloudflare_queues
            queue: "warehouse-events"
            dead_letter_queue: "warehouse-events-dead"
        }
    }
    receiving: {
        warehouse_queue: {
            type_at: "type"
            id_at: "message_id"
            events: [OrderShipped, StockLow]
        }
    }
}
```

```jadpo check project=e-receiving-invalid-fix-2 file=config.jadpo hidden
config {
    main_url: PostgresUrl
}
```

```jadpo check project=e-receiving-invalid-fix-2 file=domains/stock/events/order_shipped.jadpo hidden
/// An order left the warehouse.
type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
```

```jadpo check project=e-receiving-invalid-fix-2 file=domains/stock/events/stock_low.jadpo hidden
/// A product is running out.
type StockLow = Event {
    wire_name: "stock.low"
    sku: Text {
        max_length: 40
    }
}
```

```jadpo check project=e-receiving-invalid-fix-2 file=domains/stock/entities/shipment.jadpo hidden migrate=initial
/// An order that has left the warehouse.
entity Shipment {
    id: Uuid
    order: Text {
        max_length: 12
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

A message whose `type` is `order.shipped` is now kept as an
`OrderShipped`, and one whose `type` is `stock.low` as a `StockLow`. A
message of a type the queue doesn't list is parked for an operator.

**If the connection is a Matter one**, list only what its devices send,
and emit your own events from your actions. In `app.jadpo`:

```jadpo fragment
        home: {
            events: [Matter.OnOff.Changed]
        }
```

```jadpo check project=e-receiving-invalid-fix-3 file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [Matter.OnOff.Changed]
        }
    }
}
```

```jadpo check project=e-receiving-invalid-fix-3 file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-receiving-invalid-fix-3 file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
    }
}
```

Each change a device makes to whether it is on is now kept as a
`Matter.OnOff.Changed`.

## Related

- [Queues, through `receiving`](../language/12-jobs-and-events.md#queues-through-receiving)
- [Events from outside](../language/12-jobs-and-events.md#events-from-outside)
- [Queues](../language/11-integrations.md#queues)
- [What devices report](../language/11-integrations.md#what-devices-report)
