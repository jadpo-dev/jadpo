# `analytics.unavailable`

The app's analytics couldn't be read from its database, because it can't be reached or has no table for them yet.

## Why Jadpo refuses it

`jadpo analytics` shows what people did in your app, from tables in the app's
own database. The tables come with the project's migrations. When the database
can't be reached, or has no such tables, there is nothing to show, so the
command stops.

Jadpo won't apply the migrations for you here or try another address. The
database may be production's, and whether it is the right one only you know.

## What it looks like

A project that keeps analytics in its database `main`:

app.jadpo:

```jadpo check project=e-analytics-unavailable file=app.jadpo
application {
    analytics: true
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}
```

```jadpo check project=e-analytics-unavailable file=config.jadpo hidden
config {
    database_url: PostgresUrl
}
```

```jadpo check project=e-analytics-unavailable file=domains/orders/entities/order.jadpo hidden migrate=initial
/// An order.
entity Order {
    id: Uuid
}
```

`jadpo analytics` with no server running where `DATABASE_URL`, the variable the
connection's setting reads, says there is one:

```sh run project=e-analytics-unavailable expect=analytics.unavailable
DATABASE_URL=postgresql://localhost:5499/app jadpo analytics
```

```text output
error: The database `main` can't be reached
  reason: Connecting to it failed, so no analytics could be read.
  next: Check the database is running and its address is right, then run the command again (human)
  rule: analytics.unavailable
  help: https://jadpo.dev/docs/errors/analytics.unavailable
```

`(human)` at the end of the `next:` line tells your coding agent to stop and
ask you which fix you want, because the choice is yours to make: it decides which
database the command reads.

## How to fix it

**If its server isn't running**, start the server, then run the command again:

```sh
jadpo analytics
```

The command reaches the database and reads it.

**If the database has no table for analytics yet**, and it is this project's,
apply the migrations first:

```sh
jadpo migrate apply
```

The tables are made, and fill as people use the app.

**If the address names another database than the one you meant**, name that one
with `--url`:

```sh
jadpo analytics --url "$PRODUCTION_DATABASE_URL"
```

The command reads that database, and the setting stays as it is.

## Related

- [`jadpo analytics`](../language/14-tooling.md#jadpo-analytics)
- [Analytics](../language/16-built-in-services.md#analytics)
- [`jadpo migrate`](../language/14-tooling.md#jadpo-migrate)
