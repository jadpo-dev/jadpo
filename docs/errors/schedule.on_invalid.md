# `schedule.on_invalid`

A schedule's `on:` isn't a list of `Weekday`s each given once, or, over records, a `List<Weekday>` or `Set<Weekday>` field of the record.

## Why Jadpo refuses it

`on:` says which days of the week a schedule with `at:` runs on, read in
its zone. Each day is a `Weekday`. A day given twice adds no run, so
Jadpo refuses the repeat rather than let it look as if the schedule ran
twice that day. With an empty list the schedule would never run. To run
every day, leave `on:` out. When the schedule runs over records, `on:`
may instead read each record's own days, from a `List<Weekday>` or
`Set<Weekday>` field such as `timer.days`.

## What it looks like

main.jadpo:

```jadpo check project=e-schedule-on expect=schedule.on_invalid
action tidy() -> Unit {}

/// Tidies up on Monday evenings.
schedule tidy_up {
    at: "23:00"
    on: [Weekday.monday, Weekday.monday]
    zone: Zone.europe_london
    run: tidy()
}
```

```text output
error: `Weekday.monday` is given twice in `on:`
 --> main.jadpo:6:26
  |
6 |     on: [Weekday.monday, Weekday.monday]
  |                          ^^^^^^^^^^^^^^ given again
  reason: `on:` lists the days a schedule runs, each a `Weekday` once, read in its `zone:`, and is left out for every day; over records it may instead be a `List<Weekday>` or `Set<Weekday>` field of the record.
  next: Give each day once, such as `on: [Weekday.monday, Weekday.friday]` (agent)
  rule: schedule.on_invalid
  help: https://jadpo.dev/docs/errors/schedule.on_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the schedule runs on one day**, give that day once. In `main.jadpo`:

```jadpo fragment
/// Tidies up on Monday evenings.
schedule tidy_up {
    at: "23:00"
    on: [Weekday.monday]
    ...
}
```

```jadpo check project=e-schedule-on-fix-1 hidden
action tidy() -> Unit {}

/// Tidies up on Monday evenings.
schedule tidy_up {
    at: "23:00"
    on: [Weekday.monday]
    zone: Zone.europe_london
    run: tidy()
}
```

`tidy` now runs at 23:00 London time on Mondays.

**If it runs every day**, leave `on:` out:

```jadpo check project=e-schedule-on-fix-2
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    run: tidy()
}
```

`tidy` now runs at 23:00 London time every day.

## Related

- [At a time of day](../language/12-jobs-and-events.md#at-a-time-of-day-at-on-and-zone)
- [At times kept in records](../language/12-jobs-and-events.md#at-times-kept-in-records-each)
