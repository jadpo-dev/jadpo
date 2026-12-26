# `schedule.at_invalid`

A schedule's `at:` isn't a clock time to the minute, or, over records, a `LocalTime` field of the record.

## Why Jadpo refuses it

A schedule with `at:` runs when the clock in its zone shows that time,
and the tick that runs it comes on whole minutes, so the time is hours
and minutes: `"23:00"`. A time with seconds, one past `23:59`, or
something that isn't a time at all has no minute of the day for the
schedule to fall on, so Jadpo refuses it rather than round it to another
time. Over records, `at:` may instead read each record's own time, a
`LocalTime` field such as `timer.time`.

## What it looks like

main.jadpo:

```jadpo check project=e-schedule-at expect=schedule.at_invalid
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00:30"
    zone: Zone.europe_london
    run: tidy()
}
```

```text output
error: `at: "23:00:30"` isn't a time of day to the minute
 --> main.jadpo:5:9
  |
5 |     at: "23:00:30"
  |         ^^^^^^^^^^ not hours and minutes
  reason: `at:` is a clock time to the minute, such as `"23:00"`, read in the schedule's `zone:`; over records it may instead be a `LocalTime` field of the record.
  next: Write a time such as `at: "23:00"` (agent)
  rule: schedule.at_invalid
  help: https://jadpo.dev/docs/errors/schedule.at_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the work runs at a time on the clock**, give `at:` its hours and
minutes. In `main.jadpo`:

```jadpo fragment
/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    ...
}
```

```jadpo check project=e-schedule-at-fix-1 hidden
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    run: tidy()
}
```

`tidy` now runs at 23:00 London time every day, at 22:00 UTC in summer
and 23:00 UTC in winter.

## Related

- [At a time of day](../language/12-jobs-and-events.md#at-a-time-of-day-at-on-and-zone)
- [At times kept in records](../language/12-jobs-and-events.md#at-times-kept-in-records-each)
- [When runs happen](../language/12-jobs-and-events.md#when-runs-happen)
