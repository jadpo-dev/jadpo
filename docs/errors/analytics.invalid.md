# `analytics.invalid`

The application's `analytics:` is neither `true` nor `false`.

## Why Jadpo refuses it

`analytics:` says whether Jadpo counts what your app answers. Anything but
`true` or `false` would leave you guessing whether it does.

## What it looks like

`app.jadpo`:

```jadpo check project=e-analytics-invalid file=app.jadpo expect=analytics.invalid
application {
    analytics: "yes"
}
```

```text output
error: `analytics:` is `true` or `false`
 --> app.jadpo:2:5
  |
2 |     analytics: "yes"
  |     ^^^^^^^^^^^^^^^^ neither `true` nor `false`
  reason: `analytics: true` has Jadpo count what your app answers, in your app's own database. There is nothing else to set here.
  next: Write `analytics: true`, or remove the line to keep none (agent)
  rule: analytics.invalid
  help: https://jadpo.dev/docs/errors/analytics.invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If your app is to count what it answers**, write `true`:

```jadpo check project=e-analytics-invalid-fixed file=app.jadpo
application {
    analytics: true
}
```

Jadpo keeps the numbers in your app's own database, and `jadpo analytics` shows
them.

**If it is to count nothing**, leave the line out:

```jadpo check project=e-analytics-invalid-off file=app.jadpo
application {}
```

Jadpo keeps no numbers, and nothing else in the app changes.

## Related

- [Analytics](../language/16-built-in-services.md#analytics)
