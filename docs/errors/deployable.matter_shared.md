# `deployable.matter_shared`

More than one deployable reaches the Matter connection, whose fabric one server holds.

## Why Jadpo refuses it

A Matter connection's fabric is held by one server at a time, by a lock
in the events store, and that server keeps a session with each device
and runs each pairing. A deployable reaches the connection when a route
it serves, or a subscriber or schedule it runs, calls `home.devices` or
another of the connection's calls. Two deployables that both reached it
would each try to hold the fabric, and one of them would wait as a
standby, so its calls to the devices would never be answered. Jadpo
won't move the routes or the background work for you, since which
server runs them is a choice about where your app runs.

## What it looks like

A house's hub serves the routes, and a second deployable runs its
schedules, one of which looks over the devices each night:

```jadpo check project=e-deployable-matter-shared file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-deployable-matter-shared file=policy.jadpo hidden
use lighting

policy {
    actions: {
        lighting.check_devices: [Access.system]
        lighting.list_devices: [Access.public]
    }
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/types/device_view.jadpo hidden
/// A device, as the app's clients see it.
type DeviceView = Output {
    /// Jadpo's id for it.
    id: Matter.DeviceId
    /// What it is called.
    label: Matter.DeviceLabel?
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/actions/list_devices.jadpo hidden
use app { home }
use lighting/types { DeviceView }

/// The devices on the fabric, newest first.
action list_devices() -> List<DeviceView> {
    var page: Page<Matter.Device> = home.devices.list()
    return list.map(
        page.items,
        device -> DeviceView {
            id: device.id
            label: device.label
        }
    )
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/routes/devices.jadpo hidden
use lighting/types { DeviceView }
use lighting/actions { list_devices }

/// The fabric's devices.
routes Devices {
    prefix: /devices

    /// The devices, newest first.
    GET / {
        authentication: RouteAuthentication.none
        output: List<DeviceView>
        run: list_devices()
    }
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/actions/check_devices.jadpo hidden
use app { home }

/// Looks over the fabric's devices.
action check_devices() -> Unit {
    var page: Page<Matter.Device> = home.devices.list()
    if (list.count(page.items) == 0) {
        return
    }
}
```

```jadpo check project=e-deployable-matter-shared file=domains/lighting/schedules/nightly_check.jadpo hidden
use lighting/actions { check_devices }

/// Looks over the devices each night.
schedule nightly_check {
    every: 1d
    run: check_devices()
}
```

```jadpo check project=e-deployable-matter-shared file=app.jadpo hidden migrate=initial
application {
    apis: {
        main: {
            prefix: /
        }
    }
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

```jadpo check project=e-deployable-matter-shared file=app.jadpo expect=deployable.matter_shared
application {
    apis: {
        main: {
            prefix: /
        }
    }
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
    deployables: {
        hub: {
            serves: [main]
            target: Target.native
        }
        nightly: {
            runs: [Trigger.schedules]
            target: Target.native
        }
    }
}
```

```text output
error: `hub` and `nightly` both reach `home`, whose fabric one deployable holds
 --> app.jadpo:11:9
   |
11 |         home: {
   |         ^^^^ one fabric
21 |         hub: {
   |         --- reaches it
25 |         nightly: {
   |         ------- reaches it
  reason: One server holds a Matter connection's fabric, by a lock in the events store, and keeps each device's session, so only one deployable may reach it: `hub` through `list_devices` and `nightly` through `check_devices`.
  next: Serve the routes that reach `home` and run the subscribers and schedules that do from one deployable (agent)
  rule: deployable.matter_shared
  help: https://jadpo.dev/docs/errors/deployable.matter_shared

check failed: 1 error, 9 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the schedules can run beside the routes**, run them in the
deployable that serves the routes, so one server reaches the connection:

```jadpo fragment
    deployables: {
        hub: {
            serves: [main]
            runs: [Trigger.schedules]
            target: Target.native
        }
    }
```

```jadpo check project=e-deployable-matter-shared-fix file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /
        }
    }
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
    deployables: {
        hub: {
            serves: [main]
            runs: [Trigger.schedules]
            target: Target.native
        }
    }
}
```

```jadpo check project=e-deployable-matter-shared-fix file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-deployable-matter-shared-fix file=policy.jadpo hidden
use lighting

policy {
    actions: {
        lighting.check_devices: [Access.system]
        lighting.list_devices: [Access.public]
    }
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/types/device_view.jadpo hidden
/// A device, as the app's clients see it.
type DeviceView = Output {
    /// Jadpo's id for it.
    id: Matter.DeviceId
    /// What it is called.
    label: Matter.DeviceLabel?
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/actions/list_devices.jadpo hidden
use app { home }
use lighting/types { DeviceView }

/// The devices on the fabric, newest first.
action list_devices() -> List<DeviceView> {
    var page: Page<Matter.Device> = home.devices.list()
    return list.map(
        page.items,
        device -> DeviceView {
            id: device.id
            label: device.label
        }
    )
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/routes/devices.jadpo hidden
use lighting/types { DeviceView }
use lighting/actions { list_devices }

/// The fabric's devices.
routes Devices {
    prefix: /devices

    /// The devices, newest first.
    GET / {
        authentication: RouteAuthentication.none
        output: List<DeviceView>
        run: list_devices()
    }
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/actions/check_devices.jadpo hidden
use app { home }

/// Looks over the fabric's devices.
action check_devices() -> Unit {
    var page: Page<Matter.Device> = home.devices.list()
    if (list.count(page.items) == 0) {
        return
    }
}
```

```jadpo check project=e-deployable-matter-shared-fix file=domains/lighting/schedules/nightly_check.jadpo hidden migrate=initial
use lighting/actions { check_devices }

/// Looks over the devices each night.
schedule nightly_check {
    every: 1d
    run: check_devices()
}
```

`hub` then holds the fabric and runs `nightly_check` too. A schedule or
subscriber that doesn't reach the connection can still run in another
deployable.

## Related

- [Where it runs](../language/11-integrations.md#where-it-runs)
- [Declared deployables](../language/14-tooling.md#declared-deployables)
