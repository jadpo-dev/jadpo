# `cli.matter_arguments`

A `jadpo matter` command names an action it doesn't have, or an option its action doesn't take.

## Why Jadpo refuses it

`jadpo matter` makes a fabric's keys and asks the running app about its
fabric. `fabric new` writes one `Matter.Fabric` setting and one root key
file, and never picks either for you. The setting must be one the
project declares as a fabric. The root key file must be new, since a
root key is never written over. `fabric rotate` needs that same file
again, and refuses another fabric's.

## What it looks like

```jadpo check project=e-cli-matter-arguments file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-cli-matter-arguments file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-cli-matter-arguments file=app.jadpo migrate=initial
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

```sh run project=e-cli-matter-arguments expect=cli.matter_arguments
jadpo matter fabric new home_fabric
```

```text output
error: `jadpo matter fabric new` needs `--root-key`
  reason: The root key signs the fabric's intermediate key and stays off the server, in a file of its own that you keep offline, so it needs to know where.
  next: Run `jadpo matter fabric new home_fabric --root-key <file>` (agent)
  rule: cli.matter_arguments
  help: https://jadpo.dev/docs/errors/cli.matter_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

An action it doesn't have is refused with the ones it does:

```sh run project=e-cli-matter-arguments expect=cli.matter_arguments
jadpo matter fabrics
```

```text output
error: `fabrics` isn't something `jadpo matter` does
  reason: It does `fabric`, `devices`, `pair`, `remove`, `share`, `read`, `log` or `simulate`.
  next: Use `jadpo matter fabric` (agent)
  rule: cli.matter_arguments
  help: https://jadpo.dev/docs/errors/cli.matter_arguments
```

## How to fix it

**If you are making the fabric**, name its setting and a new file for
the root key, somewhere you keep offline:

```sh
jadpo matter fabric new home_fabric --root-key ~/keys/home-fabric-root.pem
```

That writes `HOME_FABRIC` to `.env.local` and the root key to its own
file, readable by you only.

**If you want the running app's fabric**, ask for it:

```sh
jadpo matter fabric show
```

That shows the fabric the running `jadpo dev` holds, and whether it
holds it or waits as a standby.

## Related

- [`jadpo matter`](../language/14-tooling.md#jadpo-matter)
- [Making a fabric](../language/11-integrations.md#making-a-fabric)
