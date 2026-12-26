# `schedule.each_invalid`

A schedule's `each:` isn't an entity of the schedule's own domain that is kept in a store.

## Why Jadpo refuses it

A schedule over records reads its times from the records of an entity,
at every tick, so that people can add, change and delete them while the
app runs. The runtime reads them from the store the entity is kept in,
so `each:` names an entity with one. It reads them as the schedule's own
domain does, so the entity is that domain's. A type that isn't an
entity, such as an object type, has no records for the runtime to read.

## What it looks like

main.jadpo:

```jadpo check project=e-schedule-each expect=schedule.each_invalid
/// When someone wants reminding.
type Reminder = Object {
    time: LocalTime
}

action remind(reminder: Reminder) -> Unit {}

/// Reminds people at their times.
schedule reminders {
    each: Reminder
    at: reminder.time
    zone: Zone.europe_london
    run: remind(reminder)
}
```

```text output
error: `Reminder` isn't an entity
 --> main.jadpo:10:11
   |
10 |     each: Reminder
   |           ^^^^^^^^ an object type
  reason: `each:` names the entity whose records give a schedule its times, which the runtime reads from the entity's store at every tick, so it is an entity of the schedule's own domain kept in a store.
  next: Keep reminders as the records of an entity in this domain, and name it in `each:` (agent)
  rule: schedule.each_invalid
  help: https://jadpo.dev/docs/errors/schedule.each_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If people set the times while the app runs**, keep them as an
entity's records. In `main.jadpo`:

```jadpo fragment
/// When someone wants reminding.
entity Reminder {
    id: Uuid
    time: LocalTime

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=e-schedule-each-fix-1 hidden
/// When someone wants reminding.
entity Reminder {
    id: Uuid
    time: LocalTime

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}

action remind(reminder: Reminder) -> Unit {}

/// Reminds people at their times.
schedule reminders {
    each: Reminder
    at: reminder.time
    zone: Zone.europe_london
    run: remind(reminder)
}
```

`remind` now runs at each `Reminder` record's time, London time, and a
record added or changed takes effect for its next run.

**If the times are the app's own**, write one schedule with `at:` for
each, and no `each:`:

```jadpo check project=e-schedule-each-fix-2
action remind() -> Unit {}

/// Reminds everyone each morning.
schedule morning_reminder {
    at: "08:00"
    zone: Zone.europe_london
    run: remind()
}
```

`remind` now runs at 08:00 London time every day.

## Related

- [At times kept in records](../language/12-jobs-and-events.md#at-times-kept-in-records-each)
- [Schedules](../language/12-jobs-and-events.md#schedules)
