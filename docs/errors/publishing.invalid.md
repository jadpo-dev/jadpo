# `publishing.invalid`

A connection in `publishing:` isn't one events are published through, an entity's `webhooks:` lists an event that names none of its records, or either lists an event that can't leave the app.

## Why Jadpo refuses it

`publishing:` sends chosen events to other systems once the action that
emits them commits. Each entry is named after a connection, and only
some connections can publish:

| Connection | Where its events go |
|---|---|
| `driver: Driver.webhook` | posted to one address, signed |
| `driver: Driver.kafka`, natively | written to a topic |
| `driver: Driver.websocket` | written to a device's socket, as frames |
| `driver: Driver.mqtt` | published to a broker's topics, listed under `topics:` |
| `driver: Driver.cloudflare_queues`, from a Worker | sent to a queue |
| a package's | sent as its `provides/publishing.jadpo` says |

A database's connection posts nothing, and a package that doesn't
provide `publishing` can't publish. A queue the app receives is never
published to, since its messages would come back as the app's own
events.

`events:` lists the events the entry publishes. Each becomes another
system's contract, because a receiver writes code against its fields. So
Jadpo never guesses which events you meant to share. An event leaves
only if a domain offers it as `public`, or if it is the built-in
`AuditEntryRecorded` while an entity keeps an audit trail. Outside, each
is named by its `wire_name:`, or its domain and name, and no two may be
alike through one connection.

An entry for a device's socket or a broker has two more rules. It may
also take a package's public event, a command in the device's own
spelling, which names its type with a text `wire_name:`. It says how
long an event stays worth sending in `expires_after:`, at most 24 hours.
A device that gets a command an hour late, to open a door or start a
heater, can do harm.

A broker's topic has no wildcards, and takes each event under one topic
only. It fills each `{name}` level from a field that every event it
lists has. It is never a topic the same connection receives, since the
app would hear its own events back.

An entity's `webhooks:` lists the events sent to the addresses its
records register, chosen by the same rules. Each event names the record
whose addresses get it, in its one field typed `<Entity>.id`. Without
that field, or with two, Jadpo can't tell which customer an event
belongs to, and it never sends one customer's event to another's
address.

## What it looks like

```jadpo check project=e-publishing-invalid file=config.jadpo hidden
config {
    main_url: PostgresUrl
}
```

```jadpo check project=e-publishing-invalid file=domains/shipping/events/parcel_shipped.jadpo hidden
/// A parcel left the depot.
public type ParcelShipped = Event {
    tracking_code: Text {
        max_length: 20
    }
}
```

`app.jadpo`:

```jadpo check project=e-publishing-invalid file=app.jadpo expect=publishing.invalid
use shipping/events { ParcelShipped }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
    }
    events: {
        store: main
    }
    publishing: {
        main: {
            events: [ParcelShipped]
        }
    }
}
```

```text output
error: `main` isn't a connection events are published through
 --> app.jadpo:14:9
   |
14 |         main: {
   |         ^^^^ not a publishing connection
  reason: `publishing:` names each connection events leave the app through, one with `driver: Driver.webhook`, natively one with `driver: Driver.kafka`, `driver: Driver.websocket` or `driver: Driver.mqtt`, on Workers one with `driver: Driver.cloudflare_queues`, or one to a package that provides `publishing`, and lists, in `events:`, the events it publishes: each a `public` event of one of the app's domains, or `AuditEntryRecorded` while an entity keeps an audit trail; a device's socket or broker may also take a package's public events, and says how long an event stays worth sending, `expires_after:`; a broker lists its events under the topics they are published to, `topics:`. Every event listed becomes an outside system's contract, so only events a domain offers as `public` leave.
  next: Name a connection with `driver: Driver.webhook`, `driver: Driver.kafka`, `driver: Driver.websocket`, `driver: Driver.mqtt`, `driver: Driver.cloudflare_queues` or a `package:` that provides `publishing` (agent)
  rule: publishing.invalid
  help: https://jadpo.dev/docs/errors/publishing.invalid

check failed: 1 error, 3 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

An event that isn't `public` is the same error:

```jadpo check project=e-publishing-invalid-private file=config.jadpo hidden
config {
    main_url: PostgresUrl
    partner_hook_secret: Text {
        secret: true
    }
    partner_hook_url: Url
}
```

```jadpo check project=e-publishing-invalid-private file=domains/shipping/events/parcel_shipped.jadpo hidden
/// A parcel left the depot.
type ParcelShipped = Event {
    tracking_code: Text {
        max_length: 20
    }
}
```

```jadpo check project=e-publishing-invalid-private file=app.jadpo expect=publishing.invalid
use shipping/events { ParcelShipped }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        partner_hooks: {
            driver: Driver.webhook
            url: config.partner_hook_url
            secret: config.partner_hook_secret
        }
    }
    events: {
        store: main
    }
    publishing: {
        partner_hooks: {
            events: [ParcelShipped]
        }
    }
}
```

```text output
error: `ParcelShipped` isn't public
 --> app.jadpo:20:22
   |
20 |             events: [ParcelShipped]
   |                      ^^^^^^^^^^^^^ not public
  reason: `publishing:` names each connection events leave the app through, one with `driver: Driver.webhook`, natively one with `driver: Driver.kafka`, `driver: Driver.websocket` or `driver: Driver.mqtt`, on Workers one with `driver: Driver.cloudflare_queues`, or one to a package that provides `publishing`, and lists, in `events:`, the events it publishes: each a `public` event of one of the app's domains, or `AuditEntryRecorded` while an entity keeps an audit trail; a device's socket or broker may also take a package's public events, and says how long an event stays worth sending, `expires_after:`; a broker lists its events under the topics they are published to, `topics:`. Every event listed becomes an outside system's contract, so only events a domain offers as `public` leave.
  next: Declare it `public type ParcelShipped = Event { ... }`, offering it to whatever receives it (agent)
  rule: publishing.invalid
  help: https://jadpo.dev/docs/errors/publishing.invalid

check failed: 1 error, 3 files
```

A device's socket that doesn't say how long an event stays worth sending
is the same error:

```jadpo check project=e-publishing-invalid-expires file=config.jadpo hidden
config {
    hall_hub_address: Url
    main_url: PostgresUrl
}
```

```jadpo check project=e-publishing-invalid-expires file=domains/devices/events/light_commanded.jadpo hidden
/// A light is to be switched.
public type LightCommanded = Event {
    wire_name: "light.commanded"
    on: Bool
}
```

```jadpo check project=e-publishing-invalid-expires file=app.jadpo expect=publishing.invalid
use devices/events { LightCommanded }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        hall_hub: {
            driver: Driver.websocket
            address: config.hall_hub_address
            private_network: true
        }
    }
    events: {
        store: main
    }
    publishing: {
        hall_hub: {
            events: [LightCommanded]
        }
    }
}
```

```text output
error: `hall_hub` doesn't say how long an event stays worth sending
 --> app.jadpo:19:9
   |
19 |         hall_hub: {
   |         ^^^^^^^^ no `expires_after:`
  reason: `publishing:` names each connection events leave the app through, one with `driver: Driver.webhook`, natively one with `driver: Driver.kafka`, `driver: Driver.websocket` or `driver: Driver.mqtt`, on Workers one with `driver: Driver.cloudflare_queues`, or one to a package that provides `publishing`, and lists, in `events:`, the events it publishes: each a `public` event of one of the app's domains, or `AuditEntryRecorded` while an entity keeps an audit trail; a device's socket or broker may also take a package's public events, and says how long an event stays worth sending, `expires_after:`; a broker lists its events under the topics they are published to, `topics:`. Every event listed becomes an outside system's contract, so only events a domain offers as `public` leave.
  next: Add `expires_after:` with how long after it is emitted an event may still reach the device, such as `expires_after: 30s` (agent)
  rule: publishing.invalid
  help: https://jadpo.dev/docs/errors/publishing.invalid

check failed: 1 error, 3 files
```

An event an entity's `webhooks:` lists that doesn't name exactly one of
its records is the same error:

```jadpo check project=e-publishing-invalid-webhooks file=config.jadpo hidden
config {
    field_encryption_key: EncryptionKey
    main_url: PostgresUrl
}
```

```jadpo check project=e-publishing-invalid-webhooks file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=e-publishing-invalid-webhooks file=domains/market/events/order_moved.jadpo hidden
use market/entities { Stall }

/// An order moved to a stall.
public type OrderMoved = Event {
    stall_id: Stall.id
}
```

`domains/market/entities/stall.jadpo`:

```jadpo check project=e-publishing-invalid-webhooks file=domains/market/entities/stall.jadpo migrate=initial
use market/events { OrderMoved }

/// A stall, whose own systems hear of its orders.
public entity Stall {
    id: Uuid

    webhooks: {
        events: [OrderMoved]
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

`domains/market/events/order_moved.jadpo`, its event naming two stalls:

```jadpo check project=e-publishing-invalid-webhooks file=domains/market/events/order_moved.jadpo expect=publishing.invalid
use market/entities { Stall }

/// An order moved from one stall to another.
public type OrderMoved = Event {
    from_id: Stall.id
    to_id: Stall.id
}
```

```text output
error: `OrderMoved` names two `Stall` records, `from_id` and `to_id`
 --> domains/market/entities/stall.jadpo:8:18
  |
8 |         events: [OrderMoved]
  |                  ^^^^^^^^^^ which one's addresses?
  reason: An entity's `webhooks:` lists, in `events:`, the events the addresses its records register receive: each a `public` event of one of the app's domains, since it becomes the contract of each record's receivers, with one field typed `<Entity>.id` naming the record whose addresses it goes to, so an event never reaches another record's address.
  next: Keep one field typed `Stall.id` in `OrderMoved`, naming the record whose addresses receive it (agent)
  rule: publishing.invalid
  help: https://jadpo.dev/docs/errors/publishing.invalid

check failed: 1 error, 4 files
```

## How to fix it

**If the event should reach another system**, make three changes. Give a
connection with `driver: Driver.webhook` the system's address and the
secret each event is signed with, name that connection in `publishing:`,
and make the event `public`. In `app.jadpo`:

```jadpo fragment
    connections: {
        ...
        partner_hooks: {
            driver: Driver.webhook
            url: config.partner_hook_url
            secret: config.partner_hook_secret
        }
    }
    publishing: {
        partner_hooks: {
            events: [ParcelShipped]
        }
    }
```

```jadpo check project=e-publishing-invalid-fix file=app.jadpo hidden
use shipping/events { ParcelShipped }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        partner_hooks: {
            driver: Driver.webhook
            url: config.partner_hook_url
            secret: config.partner_hook_secret
        }
    }
    events: {
        store: main
    }
    publishing: {
        partner_hooks: {
            events: [ParcelShipped]
        }
    }
}
```

```jadpo check project=e-publishing-invalid-fix file=config.jadpo hidden
config {
    main_url: PostgresUrl
    partner_hook_secret: Text {
        secret: true
    }
    partner_hook_url: Url
}
```

And in `domains/shipping/events/parcel_shipped.jadpo`:

```jadpo check project=e-publishing-invalid-fix file=domains/shipping/events/parcel_shipped.jadpo
/// A parcel left the depot.
public type ParcelShipped = Event {
    tracking_code: Text {
        max_length: 20
    }
}
```

Each `ParcelShipped` is now posted to the address in
`config.partner_hook_url` once the action that emits it commits. It is
signed with `config.partner_hook_secret`, and tried again while the
partner's server is down.

**If the event goes to the addresses a customer registers**, keep one
field typed `<Entity>.id`, naming the record whose addresses receive it.
Set it where the event is emitted. In
`domains/market/events/order_moved.jadpo`:

```jadpo fragment
public type OrderMoved = Event {
    stall_id: Stall.id
}
```

```jadpo check project=e-publishing-invalid-webhooks-fix file=domains/market/events/order_moved.jadpo hidden
use market/entities { Stall }

/// An order moved to a stall.
public type OrderMoved = Event {
    stall_id: Stall.id
}
```

```jadpo check project=e-publishing-invalid-webhooks-fix file=config.jadpo hidden
config {
    field_encryption_key: EncryptionKey
    main_url: PostgresUrl
}
```

```jadpo check project=e-publishing-invalid-webhooks-fix file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=e-publishing-invalid-webhooks-fix file=domains/market/entities/stall.jadpo hidden migrate=initial
use market/events { OrderMoved }

/// A stall, whose own systems hear of its orders.
public entity Stall {
    id: Uuid

    webhooks: {
        events: [OrderMoved]
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

Each `OrderMoved` now goes to the addresses of the stall its `stall_id`
names, and to no other stall's.

## Related

- [Publishing events outward](../language/12-jobs-and-events.md#publishing-events-outward)
- [Where events travel](../language/12-jobs-and-events.md#where-events-travel)
- [Outgoing webhooks](../language/16-built-in-services.md#outgoing-webhooks)
