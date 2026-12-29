# `telemetry.settings_invalid`

The application's `telemetry:` section holds something it doesn't take, or a value it can't use.

## Why Jadpo refuses it

`telemetry:` says where your app's traces, metrics and logs go, and how
much of each request. A setting Jadpo doesn't know would otherwise be
dropped without a word. A value it can't use, such as an endpoint
written in the source or a key that isn't secret, could send telemetry
somewhere you didn't mean, or put a credential where anyone reading the
code could see it.

## What it looks like

`send:` gives `logs:` as text, where it takes the lowest `LogLevel` sent:

```jadpo check project=e-telemetry-settings-invalid file=app.jadpo expect=telemetry.settings_invalid
application {
    telemetry: {
        send: {
            logs: "warn"
        }
    }
}
```

```text output
error: `send:`'s `logs:` must be a `LogLevel`
 --> app.jadpo:4:19
  |
4 |             logs: "warn"
  |                   ^^^^^^ not a `LogLevel`
  reason: `telemetry:` sends the app's traces, metrics and logs over OpenTelemetry's protocol: `endpoint:` is a `Url` setting, `credential:` a header's name and a secret setting, `send:` which signals go out and `detail:` how much of each request. Leave `endpoint:` and `credential:` out to read `OTEL_EXPORTER_OTLP_ENDPOINT` and `OTEL_EXPORTER_OTLP_HEADERS`.
  next: Write the level logs are sent from, such as `logs: LogLevel.warn` (agent)
  rule: telemetry.settings_invalid
  help: https://jadpo.dev/docs/errors/telemetry.settings_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

`trusted_callers:` is the old name for `trusted_apps:`. The list names
the apps yours calls and publishes to, as well as its callers. The old
name is refused, with the edit to the new one:

```jadpo check project=e-telemetry-trusted-callers file=app.jadpo expect=telemetry.settings_invalid
application {
    telemetry: {
        trusted_callers: ["invoicing"]
    }
}
```

```text output
error: `trusted_callers:` is now `trusted_apps:`
 --> app.jadpo:3:9
  |
3 |         trusted_callers: ["invoicing"]
  |         ^^^^^^^^^^^^^^^ renamed
  reason: `trusted_apps:` lists the other apps of the same installation: each a service, by its `subject:`, or a connection, by its name. A request a listed service signs in with its key continues the trace its `traceparent` names, and a call or a published event through a listed connection sends `traceparent` for its own span. Any other caller's request starts a trace of its own, linked to the one it named, and any other connection is sent no trace context, since a header anyone can send would otherwise decide which trace a request joins, and a provider has no use for your trace.
  next: Rename `trusted_callers:` to `trusted_apps:` (agent)
  fix:
    3 - trusted_callers: ["invoicing"]
    3 + trusted_apps: ["invoicing"]
  rule: telemetry.settings_invalid
  help: https://jadpo.dev/docs/errors/telemetry.settings_invalid

check failed: 1 error, 1 file

next: jadpo fix  fixes this error for you, then checks again
```

## How to fix it

**If you meant a level of log**, give the `LogLevel` it is, the lowest
level sent:

```jadpo fragment
        send: {
            logs: LogLevel.warn
        }
```

```jadpo check project=e-telemetry-settings-invalid-fix file=app.jadpo hidden
application {
    telemetry: {
        send: {
            logs: LogLevel.warn
        }
    }
}
```

With no `endpoint:`, the runtime sends to the collector
`OTEL_EXPORTER_OTLP_ENDPOINT` names.

**If you wrote `trusted_callers:`**, rename it `trusted_apps:`, or run
`jadpo fix`:

```jadpo fragment
    telemetry: {
        trusted_apps: ["invoicing"]
    }
```

```jadpo check project=e-telemetry-trusted-apps-fix file=app.jadpo hidden
use orders/events { OrderPlaced }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        invoicing: {
            driver: Driver.webhook
            url: config.invoicing_hook_url
            secret: config.invoicing_hook_secret
        }
    }
    events: {
        store: main
    }
    publishing: {
        invoicing: {
            events: [OrderPlaced]
        }
    }
    telemetry: {
        trusted_apps: ["invoicing"]
    }
}
```

```jadpo check project=e-telemetry-trusted-apps-fix file=config.jadpo hidden
config {
    /// What each order is signed with, which the invoicing app holds too.
    invoicing_hook_secret: Text {
        secret: true
    }
    /// Where the invoicing app hears of each order.
    invoicing_hook_url: Url
    main_url: PostgresUrl
}
```

```jadpo check project=e-telemetry-trusted-apps-fix file=domains/orders/events/order_placed.jadpo hidden
/// An order was placed.
public type OrderPlaced = Event {
    placed_at: Instant
}
```

Each name is still another app of the installation: a service by its
`subject:`, or a connection your app calls or publishes to. Here
`invoicing` is one your app publishes to, so each order it publishes
goes with its trace.

## Related

- [Telemetry](../language/16-built-in-services.md#telemetry)
- [Jadpo's own calls to the apps it trusts](../language/16-built-in-services.md#jadpos-own-calls-to-the-apps-it-trusts)
- [Settings: `config.jadpo`](../language/10-configuration-and-time.md#settings-configjadpo)
