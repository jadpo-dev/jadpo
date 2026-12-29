# `data.time_series_invalid`

A time-series entity's `time_series:` is wrong, or the entity uses what a TimescaleDB hypertable can't keep, such as a reference to it, a unique rule without its time field or a store that isn't PostgreSQL.

## Why Jadpo refuses it

A time-series entity's table is a TimescaleDB hypertable: its rows are
kept in partitions by the time field `time:` names, and a whole partition
is dropped at once. A hypertable can't keep everything a table can, so
each of these is refused where it is written:

- **`time:`** naming no field, a field that can be `none`, a sealed
  field, or one that isn't an `Instant` or a `CalendarDate`. An update,
  or a lifecycle, that would change the time field is refused too, since
  a record's time decides its partition.
- **`partition:`** shorter than `1h` or longer than `365d`.
- **A store that isn't PostgreSQL**. TimescaleDB is a PostgreSQL
  extension.
- **A supplied `id`**, a field that is `unique: true` other than the
  time field, or a unique rule without it. A hypertable's unique indexes
  must hold the time field, so its primary key is `id` and the time
  field together.
- **A reference to it**, from any entity. A foreign key can't point into
  a hypertable.
- **A `File` field, an `audit:` section or a `total:` counting its
  records**. Dropping a partition removes rows without the writes that
  keep those up to date.
- **The entity the principal's `user:` or `service:` names.**
- **Removing `time_series:`**, or **changing `time:`**, once a migration
  has made the hypertable. TimescaleDB can't turn one back into a table
  or partition it by another column.

## What it looks like

A sensor keeps its latest reading by reference:

```jadpo check project=e-time-series-invalid file=app.jadpo hidden
application {}
```

```jadpo check project=e-time-series-invalid file=domains/sensing/entities/measurement.jadpo
use sensing/entities { Sensor }

/// One temperature a sensor reported.
entity Measurement {
    id: Uuid
    sensor_id: Sensor.id {
        on_delete: OnDelete.cascade
    }
    sampled_at: Instant
    temperature: Temperature

    time_series: {
        time: sampled_at
        partition: 1d
    }
}
```

domains/sensing/entities/sensor.jadpo:

```jadpo check project=e-time-series-invalid file=domains/sensing/entities/sensor.jadpo expect=data.time_series_invalid
use sensing/entities { Measurement }

/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    latest_id: Measurement.id? {
        on_delete: OnDelete.cleared
    }
}
```

```text output
error: `Sensor.latest_id` refers to `Measurement`, a time-series entity
 --> domains/sensing/entities/sensor.jadpo:6:5
  |
6 |     latest_id: Measurement.id? {
  |     ^^^^^^^^^ a reference to a time series
  reason: TimescaleDB drops old `Measurement` records a partition at a time, which a reference to one couldn't follow, so nothing may refer to a time-series entity.
  next: Keep what `latest_id` needs of the record on `Sensor` itself, or remove `time_series:` from `Measurement` (agent)
  rule: data.time_series_invalid
  help: https://jadpo.dev/docs/errors/data.time_series_invalid

check failed: 1 error, 3 files
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the sensor needs something of its latest reading**, keep it on the
sensor itself, and find the readings by a query:

```jadpo check project=e-time-series-invalid-fix file=domains/sensing/entities/sensor.jadpo
/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    latest_temperature: Temperature?
}
```

```jadpo check project=e-time-series-invalid-fix file=app.jadpo hidden
application {}
```

```jadpo check project=e-time-series-invalid-fix file=domains/sensing/entities/measurement.jadpo hidden migrate=initial
use sensing/entities { Sensor }

/// One temperature a sensor reported.
entity Measurement {
    id: Uuid
    sensor_id: Sensor.id {
        on_delete: OnDelete.cascade
    }
    sampled_at: Instant
    temperature: Temperature

    time_series: {
        time: sampled_at
        partition: 1d
    }
}
```

The action that records a reading sets `latest_temperature` too. For the
other refusals, the error's `next:` line says what to change.

## Related

- [Time-series entities on TimescaleDB](../language/05-data.md#time-series-entities-on-timescaledb)
- [`migration.extension_missing`](migration.extension_missing.md)
