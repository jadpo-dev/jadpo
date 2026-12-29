# `schedule.zone_invalid`

A schedule's `zone:` isn't a `Zone`, or, over records, a `Zone` field of the record.

## Why Jadpo refuses it

A schedule with `at:` runs when the clock shows its time in its zone. To
turn that clock time into an instant, Jadpo needs the zone's rules for
when its clocks change. A `Zone` is one of the IANA time zone database's
zones, such as `Zone.europe_london`, so Jadpo knows its rules. Text such
as `"Europe/London"` is only a name, which might be misspelt, so Jadpo
refuses it and names the `Zone` it means. When the schedule runs over
records, `zone:` may instead read each record's own zone, from a `Zone`
field such as `timer.zone`.

## What it looks like

main.jadpo:

```jadpo check project=e-schedule-zone expect=schedule.zone_invalid
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: "Europe/London"
    run: tidy()
}
```

```text output
error: `zone: "Europe/London"` isn't a `Zone`
 --> main.jadpo:6:11
  |
6 |     zone: "Europe/London"
  |           ^^^^^^^^^^^^^^^ not a `Zone`
  reason: `zone:` is the `Zone` the schedule's `at:` and `on:` are read in, such as `Zone.europe_london`; over records it may instead be a `Zone` field of the record.
  next: Use `Zone.europe_london` instead (agent)
  fix:
    6 - zone: "Europe/London"
    6 + zone: Zone.europe_london
  rule: schedule.zone_invalid
  help: https://jadpo.dev/docs/errors/schedule.zone_invalid

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If you meant a zone by its name**, use its `Zone`. In `main.jadpo`:

```jadpo fragment
/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    ...
}
```

```jadpo check project=e-schedule-zone-fix-1 hidden
action tidy() -> Unit {}

/// Tidies up every evening.
schedule tidy_up {
    at: "23:00"
    zone: Zone.europe_london
    run: tidy()
}
```

`tidy` now runs at 23:00 on London's clocks, whichever offset they show.

## Related

- [At a time of day](../language/12-jobs-and-events.md#at-a-time-of-day-at-on-and-zone)
- [Time types](../language/10-configuration-and-time.md#time-types)
