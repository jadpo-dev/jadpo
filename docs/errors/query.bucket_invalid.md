# `query.bucket_invalid`

A `temporal.bucket`'s `every:` isn't a duration written out that divides a day exactly in whole seconds, from `1s` to `1d`.

## Why Jadpo refuses it

`temporal.bucket(F, every:)` puts an instant into a span of `every:`,
and gives the time the span starts. Spans start at whole multiples of
`every:` since midnight UTC. A span that divides a day lines up with
every UTC midnight. A report worked out by the database, and code
working from the records, then give the same starts on every target,
with no time zone database.

Other spans don't work that way. One that doesn't divide a day would
start at a different time of day each day, and one that isn't whole
seconds has starts PostgreSQL and Jadpo's own code don't share. The span
is read while compiling, so it is written at the call, never passed as a
value.

## What it looks like

main.jadpo:

```jadpo check project=e-bucket-invalid expect=query.bucket_invalid
entity Measurement {
    id: Uuid
    sampled_at: Instant
    temperature: Temperature
}

type SpanOfReadings = Output {
    started: Instant
    count: Int
}

query readings_by_span() -> List<SpanOfReadings> {
    from: Measurement
    group: {
        started: temporal.bucket(Measurement.sampled_at, every: 7m)
    }
    aggregate: {
        count: count()
    }
    order: [started desc]
    limit: 48
}
```

```text output
error: `every: 7m` doesn't divide a day
 --> main.jadpo:15:65
   |
15 |         started: temporal.bucket(Measurement.sampled_at, every: 7m)
   |                                                                 ^^ not a span of a day
  reason: `every:` is a duration that divides a day exactly in whole seconds, from `1s` to `1d`, such as `5m`, `15m`, `1h` or `6h`, so the spans of each day line up with its UTC midnight and every target gives the same starts. A day in a zone is a `CalendarDate` field, grouped by itself, and its month or year is `temporal.month` or `temporal.year` of it.
  next: Use a span that divides a day, such as `every: 5m` (agent)
  rule: query.bucket_invalid
  help: https://jadpo.dev/docs/errors/query.bucket_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A call in code is held to the same span, written out:

main.jadpo:

```jadpo check project=e-bucket-invalid-value expect=query.bucket_invalid
test "a reading's quarter of an hour" {
    var at: Instant = "2026-12-24T08:05:00Z"
    var span: Duration = 15m
    assert temporal.bucket(at, every: span) == Instant("2026-12-24T08:00:00Z")
}
```

```text output
error: `temporal.bucket`'s `every:` is a duration written out, not a value
 --> main.jadpo:4:39
  |
4 |     assert temporal.bucket(at, every: span) == Instant("2026-12-24T08:00:00Z")
  |                                       ^^^^ a value
  reason: The spans are read while compiling, so a report and code give the same starts: `every:` is a duration written at the call that divides a day exactly in whole seconds, from `1s` to `1d`, such as `5m`, `15m`, `1h` or `6h`.
  next: Write the span itself, such as `every: 1h` (agent)
  rule: query.bucket_invalid
  help: https://jadpo.dev/docs/errors/query.bucket_invalid

check failed: 1 error, 1 file
```

## How to fix it

**Choose a span that divides a day**, such as `5m`, `10m` or `15m`
for readings taken every few minutes:

```jadpo fragment
    group: {
        started: temporal.bucket(Measurement.sampled_at, every: 5m)
    }
```

```jadpo check project=e-bucket-invalid-fix hidden
entity Measurement {
    id: Uuid
    sampled_at: Instant
    temperature: Temperature
}

type SpanOfReadings = Output {
    started: Instant
    count: Int
}

query readings_by_span() -> List<SpanOfReadings> {
    from: Measurement
    group: {
        started: temporal.bucket(Measurement.sampled_at, every: 5m)
    }
    aggregate: {
        count: count()
    }
    order: [started desc]
    limit: 48
}
```

Each reading is now counted in the five minutes from 00:00, 00:05, and
so on through each day, UTC.

**If the span is a day or a month in a zone**, keep the day as a
`CalendarDate` field. Group by it, or by `temporal.month` or
`temporal.year` of it ([The
groups](../language/06-reads-and-writes.md#the-groups)):

```jadpo check project=e-bucket-invalid-fix-2
entity Measurement {
    id: Uuid
    sampled_at: Instant
    sampled_on: CalendarDate
    temperature: Temperature
}

type DayOfReadings = Output {
    day: CalendarDate
    count: Int
}

query readings_by_day() -> List<DayOfReadings> {
    from: Measurement
    group: {
        day: Measurement.sampled_on
    }
    aggregate: {
        count: count()
    }
    order: [day desc]
    limit: 31
}
```

Each reading is now counted on the day it was kept under, in whichever
zone wrote it, and the database compares the days exactly as code does.

## Related

- [A time bucket of an instant](../language/06-reads-and-writes.md#a-time-bucket-of-an-instant)
- [`query.group_key`](../errors/query.group_key.md)
