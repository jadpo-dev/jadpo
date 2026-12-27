# `matter.unavailable`

The running app couldn't be asked about its Matter devices, because it isn't running on this machine, has no Matter connection, or couldn't do what was asked.

## Why Jadpo refuses it

Every `jadpo matter` action but `fabric new` and `fabric rotate`, and
`jadpo thread` on its own, asks the running app, which holds the fabric and
runs its Thread radio, never the devices or the radio themselves: in development the
project's running `jadpo dev`, and with `--deployable <name>` a native
deployable running on this machine. Each listens on a socket only the
app's user can reach. When nothing answers there, there is nothing to
ask, and Jadpo won't reach the devices behind the app's back, since the
app is the fabric's one controller. Nor does it ask through a folder that
belongs to another user, that others can change or that is a link, since
whoever answers there might not be the app and could take a pairing code.

## What it looks like

```jadpo check project=e-matter-unavailable file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-matter-unavailable file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-matter-unavailable file=app.jadpo migrate=initial
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
        }
    }
    events: {
        store: main
    }
}
```

`jadpo matter fabric show` while no `jadpo dev` runs:

```sh run project=e-matter-unavailable expect=matter.unavailable
jadpo matter fabric show
```

```text output
error: No `jadpo dev` is running for this project
  reason: `jadpo matter fabric show` asks the running app, which holds the fabric, never the devices.
  next: Start `jadpo dev`, then run `jadpo matter fabric show` again (agent)
  rule: matter.unavailable
  help: https://jadpo.dev/docs/errors/matter.unavailable
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If you are developing**, start `jadpo dev` and ask again, since it holds
the fabric only while it runs:

```sh
jadpo dev
jadpo matter fabric show
```

The second, run in another terminal, shows the fabric `jadpo dev` holds.

**If the deployable runs in production**, ask on the machine it runs on,
with the `JADPO_MATTER_SOCKETS` it was started with, if it was given one:

```sh
JADPO_MATTER_SOCKETS=/run/house jadpo matter fabric show --deployable app
```

A deployable that logged `matter.control_failed` as it started says why it
couldn't listen.

**If the folder isn't yours alone**, make one that only the user the app
runs as can open, and give it to the app and the command, both run as that
user:

```sh
mkdir -m 700 "$HOME/matter-sockets"
JADPO_MATTER_SOCKETS="$HOME/matter-sockets" jadpo dev
JADPO_MATTER_SOCKETS="$HOME/matter-sockets" jadpo matter fabric show
```

The last is run in another terminal, while the app runs.

**If the app is busy**, answering as many requests as it takes at once, run
the command again in a few seconds:

```sh
jadpo matter fabric show
```

It answers once one of those requests has ended.

**If the device's pairing window is already open**, opened by another app or
the device's own button, wait for it to close, 15 minutes at most, or close it
where it was opened, then share the device again:

```sh
jadpo matter share 4c1e77a0
```

It opens the window again and prints a new code for the other app.

## Related

- [`jadpo matter`](../language/14-tooling.md#jadpo-matter)
- [`jadpo thread`](../language/14-tooling.md#jadpo-thread)
- [Matter devices](../language/11-integrations.md#matter-devices)
