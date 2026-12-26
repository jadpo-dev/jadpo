# `schedule.item_invalid`

A schedule holds an item it doesn't take or gives one twice, leaves out `run:`, gives both or neither of `every:` and `at:`, or gives `at:` without `zone:`.

## Why Jadpo refuses it

A schedule is two things: when it runs, and the action it runs, `run:`.
When is `every:`, or `at:` with its `zone:` and `on:`, and a schedule
over records adds `each:`. Everything else about how it runs is the same
for every schedule: one run at a time, ticks missed while a run is going
merged into one, and a failed run tried again at its next due time. So
there is nothing else to set, and Jadpo refuses an item it would ignore,
such as `retry:` or `timeout:`, rather than let it look like it changes
something. A schedule without `run:`, or with neither `every:` nor
`at:`, can't run at all, and one with both would run on two timetables.
A clock time means nothing without the zone it is read in, so `at:`
needs `zone:`.

## What it looks like

main.jadpo:

```jadpo check project=e-schedule-item expect=schedule.item_invalid
action tidy() -> Unit {}

/// Tidies up every quarter of an hour.
schedule tidy_up {
    every: 15m
    run: tidy()
    retry: next_schedule
}
```

```text output
error: `retry` isn't something a schedule holds
 --> main.jadpo:7:5
  |
7 |     retry: next_schedule
  |     ^^^^^ not a schedule item
  reason: A schedule says when it runs, with `every:` or with `at:` and its `zone:` and `on:`, over records with `each:`, and the action it runs with `run:`; nothing else, since one run at a time, merged missed ticks and the next due time as the retry are how every schedule runs.
  next: Write `every: <duration>` or `at:` with `zone:`, and `run: <action>()`, once each (agent)
  rule: schedule.item_invalid
  help: https://jadpo.dev/docs/errors/schedule.item_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A schedule that leaves out `run:` is the same error:

```jadpo check project=e-schedule-item-run expect=schedule.item_invalid
/// Tidies up every quarter of an hour.
schedule tidy_up {
    every: 15m
}
```

```text output
error: `tidy_up` has no `run:`
 --> main.jadpo:2:10
  |
2 | schedule tidy_up {
  |          ^^^^^^^ no `run:`
  reason: A schedule says when it runs, with `every:` or with `at:` and its `zone:` and `on:`, over records with `each:`, and the action it runs with `run:`; nothing else, since one run at a time, merged missed ticks and the next due time as the retry are how every schedule runs.
  next: Write `every: <duration>` or `at:` with `zone:`, and `run: <action>()`, once each (agent)
  rule: schedule.item_invalid
  help: https://jadpo.dev/docs/errors/schedule.item_invalid

check failed: 1 error, 1 file
```

A schedule with `at:` and no `zone:` is the same error:

```jadpo check project=e-schedule-item-zone expect=schedule.item_invalid
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    run: tidy()
}
```

```text output
error: `tidy_up` has `at:` but no `zone:`
 --> main.jadpo:4:10
  |
4 | schedule tidy_up {
  |          ^^^^^^^ no `zone:`
  reason: A schedule with `at:` runs when the clock shows that time in its `zone:`, and the same clock time is a different instant in each zone, so it names the zone it means.
  next: Add the zone, such as `zone: Zone.europe_london` (agent)
  rule: schedule.item_invalid
  help: https://jadpo.dev/docs/errors/schedule.item_invalid

check failed: 1 error, 1 file
```

## How to fix it

**If the item was meant to change how the schedule is retried**, remove
it. In `main.jadpo`:

```jadpo fragment
schedule tidy_up {
    every: 15m
    run: tidy()
}
```

```jadpo check project=e-schedule-item-fix-1 hidden
action tidy() -> Unit {}

/// Tidies up every quarter of an hour.
schedule tidy_up {
    every: 15m
    run: tidy()
}
```

`tidy` runs every 15 minutes, and a run that fails is tried again at the
next quarter of an hour, as every schedule's is.

**If the schedule has no `run:`**, add one that calls the action it
runs, with no arguments. In `main.jadpo`:

```jadpo fragment
schedule tidy_up {
    every: 15m
    run: tidy()
}
```

```jadpo check project=e-schedule-item-fix-2 hidden
action tidy() -> Unit {}

/// Tidies up every quarter of an hour.
schedule tidy_up {
    every: 15m
    run: tidy()
}
```

The schedule now runs `tidy` every 15 minutes.

**If the schedule has `at:` and no `zone:`**, add the zone its time is
read in. In `main.jadpo`:

```jadpo fragment
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    run: tidy()
}
```

```jadpo check project=e-schedule-item-fix-3 hidden
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    run: tidy()
}
```

`tidy` now runs at 23:00 London time.

## Related

- [`every:` and `run:`](../language/12-jobs-and-events.md#every-and-run)
- [At a time of day](../language/12-jobs-and-events.md#at-a-time-of-day-at-on-and-zone)
- [When a run fails](../language/12-jobs-and-events.md#when-a-run-fails)
- [Schedules](../language/12-jobs-and-events.md#schedules)
