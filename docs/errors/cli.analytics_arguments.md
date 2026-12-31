# `cli.analytics_arguments`

A `jadpo analytics` command names something it can't show, or is run in an app that keeps no analytics.

## Why Jadpo refuses it

`jadpo analytics` shows what people did in your app and what it answered. It can
show only what is kept, split only by release or by client. A word it doesn't
know is refused, so you never read numbers that answer another question.

## What it looks like

A project that doesn't keep analytics:

```jadpo check project=e-analytics-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-analytics-arguments expect=cli.analytics_arguments
jadpo analytics
```

```text output
error: This project keeps no analytics
  reason: Jadpo counts what an app answers only where `application { }` says `analytics: true`.
  next: Add `analytics: true` to `application { }` in `app.jadpo`, then run `jadpo check` (agent)
  rule: cli.analytics_arguments
  help: https://jadpo.dev/docs/errors/cli.analytics_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the app is to count what it answers**, add the line:

```jadpo check project=e-analytics-arguments-fixed file=app.jadpo
application {
    analytics: true
}
```

An app with a database keeps the numbers there from then on. One without keeps
none, and the command says so.

**If you misspelt something**, these are what it takes:

```sh
jadpo analytics --days 30 --by release
jadpo analytics visits --code card_declined
```

The first shows 30 days, each release apart. The second lists the latest visits
that met that refusal.

## Related

- [`jadpo analytics`](../language/14-tooling.md#jadpo-analytics)
- [Analytics](../language/16-built-in-services.md#analytics)
