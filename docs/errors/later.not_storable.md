# `later.not_storable`

A value `later.run` saves with its run, an argument of `run:`'s action or its `key:`, has no stored form, such as a request's `Input`.

## Why Jadpo refuses it

A later run starts after the action that asked for it has finished, and
carries on through a crash, a restart or a deploy. So the arguments of
`run:`'s action, and `key:`, are saved with it as their types' JSON, in
the way an entity's field holds a value. A value no entity field could
hold has no saved form for the run to read back. An `Input` is the shape
a request arrives in, so a run can't save one. A record keeps that shape
as an `Object`.

## What it looks like

main.jadpo:

```jadpo check project=e-later-not-storable expect=later.not_storable
type HeaterName = Text {
    max_length: 40
}

type BoostRequest = Input {
    name: HeaterName
}

/// One boost of a heater.
entity HeaterBoost {
    id: Uuid
    started_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.authenticated]
        read: [Access.authenticated]
    }
}

action end_boost(request: BoostRequest) -> Unit {}

/// Boosts the heater the request names for an hour.
action boost(request: BoostRequest) -> HeaterBoost {
    later.run(after: 1h, run: end_boost(request))
    return HeaterBoost.create {
        set: {}
    }
}
```

```text output
error: `later.run` can't save `request`
 --> main.jadpo:26:41
   |
26 |     later.run(after: 1h, run: end_boost(request))
   |                                         ^^^^^^^ `BoostRequest` has no stored form
  reason: What `later.run` passes `end_boost` is worked out now and saved with the run, as its type's JSON, so the run can start after a crash or a deploy; `request` is `BoostRequest`, an `Input`, the shape a request arrives in, where a record keeps an `Object`.
  next: Pass something an entity field could hold instead, such as the `id` that finds `request` (agent)
  rule: later.not_storable
  help: https://jadpo.dev/docs/errors/later.not_storable

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the run needs what the request said**, pass a type an entity field
could hold. In `main.jadpo`:

```jadpo fragment
action end_boost(name: HeaterName) -> Unit {}

/// Boosts the heater the request names for an hour.
action boost(request: BoostRequest) -> HeaterBoost {
    later.run(after: 1h, run: end_boost(request.name))
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-not-storable-fix-1 hidden
type HeaterName = Text {
    max_length: 40
}

type BoostRequest = Input {
    name: HeaterName
}

/// One boost of a heater.
entity HeaterBoost {
    id: Uuid
    started_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.authenticated]
        read: [Access.authenticated]
    }
}

action end_boost(name: HeaterName) -> Unit {}

/// Boosts the heater the request names for an hour.
action boost(request: BoostRequest) -> HeaterBoost {
    later.run(after: 1h, run: end_boost(request.name))
    return HeaterBoost.create {
        set: {}
    }
}
```

`end_boost` now gets the heater's name, saved as text with the run.

## Related

- [Running an action later](../language/12-jobs-and-events.md#running-an-action-later-laterrun)
- [`type.batch_capture_not_storable`](type.batch_capture_not_storable.md)
