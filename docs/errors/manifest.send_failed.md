# `manifest.send_failed`

A build's manifest had nowhere to go, or the endpoint `jadpo manifest send` gives it to couldn't be reached or refused it.

## Why Jadpo refuses it

A monitoring product can decode your app's telemetry only with the
manifest of the build that sent it. `jadpo manifest send` gives it that
manifest as you deploy, through [the manifest
protocol](../language/16-built-in-services.md#the-manifest-protocol).
The manifest goes to the endpoint the app's `telemetry:` section names,
with its credential.

The command exits 1 when there is no section, no variable gives the
endpoint, the product can't be reached or it refuses the manifest. The
deploy then stops before a build goes out that the product can't decode.

Jadpo won't send the manifest anywhere else: where your app's telemetry
goes is yours to decide.

## What it looks like

An app that sends no telemetry:

```jadpo check project=e-manifest-send-failed file=app.jadpo hidden
application {}
```

```sh run project=e-manifest-send-failed expect=manifest.send_failed
jadpo check > /dev/null
jadpo manifest send
```

```text output
error: The app sends no telemetry, so its manifest has nowhere to go
  reason: A build's manifest goes to the endpoint the app's `telemetry:` section names, read with its credential, and `app.jadpo` has no `telemetry:` section.
  next: Add a `telemetry:` section to `application { }`, naming where the app's telemetry goes (human)
  rule: manifest.send_failed
  help: https://jadpo.dev/docs/errors/manifest.send_failed
```

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make: it decides where your app's telemetry goes.

## How to fix it

The question is whether the app should send telemetry at all.

**If it should**, add a `telemetry:` section naming the collector, set
its endpoint as the deployment does, and send again:

```jadpo check project=e-manifest-send-failed-fixed file=app.jadpo
application {
    telemetry: {
        endpoint: config.telemetry_endpoint
    }
}
```

```jadpo check project=e-manifest-send-failed-fixed file=config.jadpo hidden
config {
    telemetry_endpoint: Url
}
```

```sh
TELEMETRY_ENDPOINT=https://collector.example jadpo manifest send
```

Each deployable's manifest is sent, and sending again is safe: the
product keeps the first it was sent.

**If it shouldn't**, leave `jadpo manifest send` out of the deploy, which builds and ships the app without it:

```sh
jadpo build
```

Nothing is sent anywhere.

## Related

- [The manifest protocol](../language/16-built-in-services.md#the-manifest-protocol)
- [Telemetry](../language/16-built-in-services.md#telemetry)
- [`jadpo manifest`](../language/14-tooling.md#jadpo-manifest)
