# `services.unavailable`

The running app couldn't be asked about its services, because it isn't running on this machine, or couldn't do what was asked of one.

## Why Jadpo refuses it

`jadpo services` asks the running app about the containers it runs,
never the container engine. In development that is the project's running
`jadpo dev`. With `--deployable <name>`, it is a native deployable
running on this machine, which looks after its services itself.

The app listens on a socket only its own user can reach, while it runs
services. When nothing answers there, Jadpo won't go to the engine
behind the app's back, since the app would undo what the engine was
told.

A running app can also refuse what it was asked. A service isn't running
to restart while its image waits for a person's acceptance, or while
`jadpo dev --fake` keeps it faked. And a container engine that can't be
reached can't start one.

## What it looks like

A print desk whose own integration runs as a container beside it:

```jadpo check project=e-services-unavailable file=shared/providers/acme_pdf/v1/provider.jadpo hidden
/// Acme's PDF service, run beside the app.
provider {
    protocol: Protocol.json_http
    runs: {
        image: "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b"
        port: 3000
    }
}
```

```jadpo check project=e-services-unavailable file=shared/providers/acme_pdf/v1/package.jadpo hidden
/// Acme's PDF service.
package AcmePdf.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-services-unavailable file=domains/printing/types/line.jadpo hidden
/// A line of text.
type Line = Text {
    max_length: 200
}
```

```jadpo check project=e-services-unavailable file=domains/printing/actions/echo.jadpo hidden
use printing/types { Line }

/// Gives a line back.
action echo(line: Line) -> Line {
    return line
}
```

```jadpo check project=e-services-unavailable file=app.jadpo
application {
    connections: {
        pdfs: {
            package: AcmePdf.v1
            domains: [printing]
        }
    }
}
```

`jadpo services` while no `jadpo dev` runs:

```sh run project=e-services-unavailable expect=services.unavailable
jadpo services
```

```text output
error: No `jadpo dev` is running for this project
  reason: `jadpo services` asks the running app about its services, never the container engine, and in development they run only while `jadpo dev` runs them.
  next: Start `jadpo dev`, then run `jadpo services` again (agent)
  rule: services.unavailable
  help: https://jadpo.dev/docs/errors/services.unavailable
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If you are developing**, start `jadpo dev` and ask again, since its
services run only while it does:

```sh
jadpo dev
jadpo services
```

The second, run in another terminal, lists the services `jadpo dev`
started.

**If the deployable runs in production**, ask on the machine it runs on,
with the `JADPO_SERVICES_SOCKETS` it was started with, if it was given one:

```sh
JADPO_SERVICES_SOCKETS=/run/print-desk jadpo services --deployable app
```

That reaches the running deployable's control socket. A deployable that
logged `services.control_failed` as it started says why it couldn't
listen.

## Related

- [`jadpo services`](../language/14-tooling.md#jadpo-services)
- [How a native deployable runs its services](../language/11-integrations.md#how-a-native-deployable-runs-its-services)
