# `connection.matter_repeated`

An app declares more than one Matter connection, when it runs one fabric.

## Why Jadpo refuses it

A Matter connection is the app's fabric: the keys that sign each device
in, and the devices that trust them. Every device the app controls is
paired on that one fabric, held by one server, and a device that another
app controls too holds that app's fabric beside yours. A second Matter
connection would be a second fabric of the same app, whose devices the
first can't see or command. Jadpo won't pick which one to keep, since a
device paired with the other has to be paired again.

## What it looks like

```jadpo check project=e-connection-matter-repeated file=config.jadpo hidden
config {
    /// The keys of the cabin's devices.
    cabin_fabric: Matter.Fabric
    /// The keys of the house's devices, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-connection-matter-repeated file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-connection-matter-repeated file=app.jadpo hidden migrate=initial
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

```jadpo check project=e-connection-matter-repeated file=app.jadpo expect=connection.matter_repeated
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
        cabin: {
            driver: Driver.matter
            fabric: config.cabin_fabric
            domains: [lighting]
        }
    }
    events: {
        store: main
    }
}
```

```text output
error: `cabin` is a second Matter connection, beside `home`
 --> app.jadpo:11:9
   |
 6 |         home: {
   |         ---- the app's Matter connection
11 |         cabin: {
   |         ^^^^^ a second fabric
  reason: An app runs one fabric, the keys that sign each device in, through one Matter connection; every device the app controls is paired on it, and a device holds the fabrics of several apps itself. `cabin` would be a second fabric of the same app.
  next: Remove `cabin`, and pair its devices through `home` (human)
  rule: connection.matter_repeated
  help: https://jadpo.dev/docs/errors/connection.matter_repeated

check failed: 1 error, 3 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides which fabric your devices stay on.

## How to fix it

**If the devices are all yours, in one app**, keep one connection, and
its setting, and pair every device through it, wherever it is:

```jadpo fragment
    connections: {
        ...
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
        }
    }
```

```jadpo check project=e-connection-matter-repeated-fix-1 file=app.jadpo hidden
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

```jadpo check project=e-connection-matter-repeated-fix-1 file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-connection-matter-repeated-fix-1 file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

The cabin's devices join the house's fabric, reached on the network the
app's server runs on.

**If the cabin is a place of its own, with its own server**, make it an
app of its own, whose one Matter connection is the cabin's fabric:

```jadpo fragment
        cabin: {
            driver: Driver.matter
            fabric: config.cabin_fabric
            domains: [lighting]
        }
```

```jadpo check project=e-connection-matter-repeated-fix-2 file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        cabin: {
            driver: Driver.matter
            fabric: config.cabin_fabric
            domains: [lighting]
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=e-connection-matter-repeated-fix-2 file=config.jadpo hidden
config {
    /// The keys of the cabin's devices, which `jadpo matter fabric new` makes.
    cabin_fabric: Matter.Fabric
}
```

```jadpo check project=e-connection-matter-repeated-fix-2 file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

Each app's server holds its own fabric, and a device both reach can be
paired with each, as a device holds several fabrics.

## Related

- [Matter devices](../language/11-integrations.md#matter-devices)
- [Making a fabric](../language/11-integrations.md#making-a-fabric)
