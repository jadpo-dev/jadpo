# `later.run_invalid`

A later run's `run:` isn't one call of an action in the calling action's own domain, or `later.run` is given no `after:` or no `run:`.

## Why Jadpo refuses it

A later run starts after the action that asked for it has committed and
returned, so what it runs is written as a subscriber's `run:` is: one
call of an action in the same domain, whose arguments are worked out now
and saved with the run. Anything else, such as an action's name without
a call or a function, has no action for the run to call, and without
`after:` there is no time to run it at.

## What it looks like

main.jadpo:

```jadpo check project=e-later-run expect=later.run_invalid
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

/// Boosts for an hour.
action boost() -> HeaterBoost {
    later.run(after: 1h, run: end_boost)
    return HeaterBoost.create {
        set: {}
    }
}
```

```text output
error: `later.run`'s `run:` isn't one call of an action
 --> main.jadpo:18:31
   |
18 |     later.run(after: 1h, run: end_boost)
   |                               ^^^^^^^^^ not a call of an action
  reason: `run:` runs later, after the action asking for it commits: it is one call of an action in this domain, `run: <action>(...)`, whose arguments are worked out now and saved with the run.
  next: Write `run: end_boost()`, calling the action (agent)
  rule: later.run_invalid
  help: https://jadpo.dev/docs/errors/later.run_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the run calls the action**, write the call with its arguments. In
`main.jadpo`:

```jadpo fragment
/// Boosts for an hour.
action boost() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-run-fix-1 hidden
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

/// Boosts for an hour.
action boost() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

`end_boost` now runs an hour after `boost` commits.

**If the work is another domain's**, run an action of this domain that
calls that domain's public action. In `domains/heating/actions/boost.jadpo`,
with `end_boost` beside it in `domains/heating/actions/end_boost.jadpo`:

```jadpo fragment
use heating/entities { HeaterBoost }
use heating/actions { end_boost }

/// Boosts for an hour.
action boost() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-run-fix-2 file=domains/heating/actions/boost.jadpo hidden
use heating/entities { HeaterBoost }
use heating/actions { end_boost }

/// Boosts for an hour.
action boost() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-run-fix-2 file=app.jadpo hidden
application {}
```

```jadpo check project=e-later-run-fix-2 file=domains/billing/actions/close_boost.jadpo hidden
/// Bills the end of a boost.
public action close_boost() -> Unit {}
```

```jadpo check project=e-later-run-fix-2 file=domains/heating/actions/end_boost.jadpo hidden
use billing

/// Ends a boost, billing it.
action end_boost() -> Unit {
    billing.close_boost()
}
```

```jadpo check project=e-later-run-fix-2 file=domains/heating/entities/heater_boost.jadpo hidden migrate=initial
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
```

`end_boost` now runs an hour after `boost` commits, and calls
`billing.close_boost` as its own work.

## Related

- [Running an action later](../language/12-jobs-and-events.md#running-an-action-later-laterrun)
- [What a subscriber holds](../language/12-jobs-and-events.md#what-a-subscriber-holds)
