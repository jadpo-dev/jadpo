# `later.context`

Code outside an action calls `later.run` or `later.cancel`.

## Why Jadpo refuses it

A later run is kept in the same transaction as the writes of the action
that asks for it, so it starts only once that action commits, and never
if it rolls back. Replacing or cancelling one commits with the action's
writes in the same way. Code outside an action, such as a function, has
no transaction to keep the run in, so it may not ask for one or cancel
one.

## What it looks like

main.jadpo:

```jadpo check project=e-later-context expect=later.context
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

/// Ends the boost in an hour.
function plan_end() -> Unit {
    later.run(after: 1h, run: end_boost())
}
```

```text output
error: A function can't call `later.run`
 --> main.jadpo:18:5
   |
18 |     later.run(after: 1h, run: end_boost())
   |     ^^^^^^^^^ outside an action
  reason: `later.run` keeps its run in the transaction of the action calling it, to start once that action commits, so only an action calls it.
  next: Call `later.run` in an action (agent)
  rule: later.context
  help: https://jadpo.dev/docs/errors/later.context

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the code asks for work later**, make it an action that writes the
record the run is kept beside. In `main.jadpo`:

```jadpo fragment
/// Ends the boost in an hour.
action plan_end() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

```jadpo check project=e-later-context-fix-1 hidden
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

/// Ends the boost in an hour.
action plan_end() -> HeaterBoost {
    later.run(after: 1h, run: end_boost())
    return HeaterBoost.create {
        set: {}
    }
}
```

`end_boost` now runs an hour after `plan_end` commits, its run kept in
the store `plan_end` writes its `HeaterBoost` to.

## Related

- [Running an action later](../language/12-jobs-and-events.md#running-an-action-later-laterrun)
- [Functions and actions](../language/03-logic.md#functions-and-actions)
