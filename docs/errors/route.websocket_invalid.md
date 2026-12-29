# `route.websocket_invalid`

A `WEBSOCKET` route takes no message and hears no channel, takes something other than an `Input` or a message with no `output:`, runs something other than an action in `run:`, `opened:` or `closed:`, passes `input` to `opened:` or `closed:` or `close` to `opened:`, or holds an item a socket doesn't take.

## Why Jadpo refuses it

A WebSocket route stays open for messages both ways. Each message from
the client is the `Input` that `input:` names, and the action `run:`
names runs for it. What the action returns is the message's reply, of
the type `output:` names, as on a `POST`. Every message gets a reply, so
a socket that takes messages names the reply's type, which is `Unit` for
a reply with no `data`.

Some settings mean nothing on a socket. It has no status and no response
of its own, so it can't have `status:`, `settle:` or the other items
only a request holds. A route that takes no message and hears no channel
would hold a connection open for nothing.

`opened:` runs as the socket opens, before any message, and `closed:`
once it has ended. So neither has a message to pass as `input`, and
`opened:` has no `close` to pass.

## What it looks like

```jadpo check project=e-route-websocket-invalid file=app.jadpo hidden
use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
```

```jadpo check project=e-route-websocket-invalid file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/types/hub_name.jadpo hidden
/// What a hub is called.
type HubName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/entities/hub.jadpo hidden
use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/entities/lamp.jadpo hidden
use devices/entities { Hub }

/// A lamp, and the state it last reported.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    on: Bool

    policy: {
        create: [hub_id]
        read: [hub_id]
        update: [hub_id]
    }
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/types/lamp_report.jadpo hidden
/// What a lamp reports.
type LampReport = Input {
    on: Bool
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/types/lamp_state.jadpo hidden
/// A lamp's state, as kept.
type LampState = Output {
    on: Bool
}
```

```jadpo check project=e-route-websocket-invalid file=domains/devices/actions/record_report.jadpo hidden migrate=initial
use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport, LampState }

/// Keeps what a lamp reports.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> LampState {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
    return LampState {
        on: lamp.on
    }
}
```

domains/devices/routes/lamps.jadpo:

```jadpo check project=e-route-websocket-invalid file=domains/devices/routes/lamps.jadpo expect=route.websocket_invalid
use devices/entities { Lamp }
use devices/types { LampReport }
use devices/actions { record_report }

/// Each lamp's live connection.
routes Lamps {
    prefix: /lamps

    /// A lamp reports its state as it changes.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        run: record_report(lamp, input)
    }
}
```

```text output
error: `WEBSOCKET /lamps/{lamp}/live` takes a message but names no reply
 --> domains/devices/routes/lamps.jadpo:10:5
   |
10 |     WEBSOCKET /{lamp: Lamp.id}/live {
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ no `output:`
  reason: Each message gets a reply, so a socket that takes messages names the reply's type with `output:`, as a `POST` names its response's, and `Unit` for a reply with no `data`. A `WEBSOCKET` route holds `input:`, the `Input` each message from the client is; `output:`, the type of each message's reply, an `Output` or `Unit`; `run:`, the action each message runs, which returns the reply; `subscribe:`, the channel the client hears; `opened:` and `closed:`, the actions run as it opens and as it ends; and `authentication:` and `rate_limit:`, as any route does.
  next: Add `output: LampState`, what `record_report` returns (agent)
  rule: route.websocket_invalid
  help: https://jadpo.dev/docs/errors/route.websocket_invalid

check failed: 1 error, 9 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the socket takes messages**, name the type of each reply with
`output:`, what the action returns:

```jadpo fragment
WEBSOCKET /{lamp: Lamp.id}/live {
    input: LampReport
    output: LampState
    run: record_report(lamp, input)
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/routes/lamps.jadpo hidden
use devices/entities { Lamp }
use devices/types { LampReport, LampState }
use devices/actions { record_report }

/// Each lamp's live connection.
routes Lamps {
    prefix: /lamps

    /// A lamp reports its state as it changes.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        output: LampState
        run: record_report(lamp, input)
    }
}
```

```jadpo check project=e-route-websocket-fixed file=app.jadpo hidden
use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
```

```jadpo check project=e-route-websocket-fixed file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/types/hub_name.jadpo hidden
/// What a hub is called.
type HubName = Text {
    min_length: 1
    max_length: 60
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/entities/hub.jadpo hidden
use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/entities/lamp.jadpo hidden
use devices/entities { Hub }

/// A lamp, and the state it last reported.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    on: Bool

    policy: {
        create: [hub_id]
        read: [hub_id]
        update: [hub_id]
    }
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/types/lamp_report.jadpo hidden
/// What a lamp reports.
type LampReport = Input {
    on: Bool
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/types/lamp_state.jadpo hidden
/// A lamp's state, as kept.
type LampState = Output {
    on: Bool
}
```

```jadpo check project=e-route-websocket-fixed file=domains/devices/actions/record_report.jadpo hidden migrate=initial
use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport, LampState }

/// Keeps what a lamp reports.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> LampState {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
    return LampState {
        on: lamp.on
    }
}
```

Each message the lamp sends is read as a `LampReport`, and its reply is
the `LampState` that `record_report` returns. For an action that returns
nothing, write `output: Unit`, and each reply is sent with no `data`.

## Related

- [WebSockets](../language/07-http.md#websockets)
