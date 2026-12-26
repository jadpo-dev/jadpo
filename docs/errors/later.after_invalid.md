# `later.after_invalid`

A later run's `after:` is written as a duration of zero or less.

## Why Jadpo refuses it

`after:` is how long after the asking action commits the run is due. A
run due at once, or before the action commits, is the action's own work:
call the action there, or emit an event for a subscriber. So Jadpo
refuses an `after:` written as zero or less rather than run it at the
next tick as if it had been asked for later.

## What it looks like

main.jadpo:

```jadpo check project=e-later-after expect=later.after_invalid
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

action end_boost() -> Unit {}

/// Boosts, and ends at once.
action boost() -> HeaterBoost {
    later.run(after: 0s, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```text output
error: `after: 0s` isn't a time after the action
 --> main.jadpo:18:22
   |
18 |     later.run(after: 0s, run: end_boost())
   |                      ^^ zero or less
  reason: `after:` is how long after the asking action commits its run is due, a `Duration` above zero such as `30m`.
  next: Give `after:` the delay, such as `after: 30m`, or call `end_boost` now (agent)
  rule: later.after_invalid
  help: https://jadpo.dev/docs/errors/later.after_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the work waits**, give `after:` how long. In `main.jadpo`:

```jadpo fragment
/// Boosts for half an hour.
action boost() -> HeaterBoost {
    later.run(after: 30m, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-after-fix-1 hidden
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

action end_boost() -> Unit {}

/// Boosts for half an hour.
action boost() -> HeaterBoost {
    later.run(after: 30m, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

`end_boost` now runs half an hour after `boost` commits.

**If the work happens now**, call the action in `boost` itself. In
`main.jadpo`:

```jadpo fragment
/// Boosts, and ends at once.
action boost() -> HeaterBoost {
    end_boost()
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-after-fix-2 hidden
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

action end_boost() -> Unit {}

/// Boosts, and ends at once.
action boost() -> HeaterBoost {
    end_boost()
    return HeaterBoost.create {
        set: {}
    }
}
```

`end_boost` now runs inside `boost`, committing with its writes.

## Related

- [Running an action later](../language/12-jobs-and-events.md#running-an-action-later-laterrun)
- [Durations](../language/10-configuration-and-time.md#durations)
