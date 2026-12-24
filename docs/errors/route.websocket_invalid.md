# `route.websocket_invalid`

A `WEBSOCKET` route takes no message and hears no channel, takes something other than an `Input`, runs something other than an action, or holds an item a socket doesn't take.

## Why Jadpo refuses it

A WebSocket route stays open for messages both ways. Each message from the
client is the `Input` that `receives:` names, and the action `run:` names
runs for it; what the action returns is the message's reply. A socket has
no request body of its own, no status and no response to describe, so
`input:`, `output:`, `status:` and the other items only a request holds
mean nothing on one, and a route that takes no message and hears no
channel would hold a connection open for nothing.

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
error: `WEBSOCKET /lamps/{lamp}/live` can't hold `input:`
 --> domains/devices/routes/lamps.jadpo:11:9
   |
11 |         input: LampReport
   |         ^^^^^ not a socket's
  reason: Each message from the client is the type `receives:` names; a socket has no request body. A `WEBSOCKET` route holds `receives:`, the `Input` each message from the client is; `run:`, the action each message runs, whose result is the message's reply; `subscribe:`, the channel the client hears; and `authentication:` and `rate_limit:`, as any route does.
  next: Use `receives` instead of `input` (agent)
  fix:
    11 - input: LampReport
    11 + receives: LampReport
  rule: route.websocket_invalid
  help: https://jadpo.dev/docs/errors/route.websocket_invalid

check failed: 1 error, 9 files

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it is each message's type**, write it as `receives:`:

```jadpo fragment
WEBSOCKET /{lamp: Lamp.id}/live {
    receives: LampReport
    run: record_report(lamp, input)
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

```jadpo check project=e-route-websocket-fixed file=domains/devices/routes/lamps.jadpo hidden
use devices/entities { Lamp }
use devices/types { LampReport }
use devices/actions { record_report }

/// Each lamp's live connection.
routes Lamps {
    prefix: /lamps

    /// A lamp reports its state as it changes.
    WEBSOCKET /{lamp: Lamp.id}/live {
        receives: LampReport
        run: record_report(lamp, input)
    }
}
```

Each message the lamp sends is now read as a `LampReport`, and its reply
is the `LampState` that `record_report` returns.

**If the route answers one request**, make it a `POST` or a `GET`, with
`input:` and `output:` as any route has.

## Related

- [WebSockets](../language/07-http.md#websockets)
