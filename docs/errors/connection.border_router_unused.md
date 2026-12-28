# `connection.border_router_unused`

A Matter connection says `border_router: true`, and no code the app runs reaches the connection, so nothing would route.

## Why Jadpo refuses it

The deployable that reaches a Matter connection is the one that runs its
radio and routes for its Thread network. A deployable reaches it when:

- a route or a tool it serves, or a subscriber or a schedule it runs,
  calls the connection, itself or through the actions it calls;
- it runs subscribers, and `receiving:` lists events of the connection's.

When none does, no server opens the radio. The app would start with no
error, and nothing would route for the Thread network. An action that
nothing runs doesn't count, since no server ever runs it.

## What it looks like

```jadpo check project=e-border-router-unused file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network the radio is on.
    home_thread_dataset: Matter.ThreadDataset
    /// The radio's serial device.
    thread_radio: FilePath
}
```

```jadpo check project=e-border-router-unused file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-border-router-unused file=app.jadpo hidden migrate=initial
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=e-border-router-unused file=app.jadpo expect=connection.border_router_unused
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
                border_router: true
            }
        }
    }
    events: {
        store: main
    }
}
```

```text output
error: `home` makes Jadpo a border router, and no code the app runs reaches `home`
 --> app.jadpo:13:32
   |
13 |                 border_router: true
   |                                ^^^^ nothing would route
  reason: The deployable that reaches a Matter connection runs its radio, and is its Thread network's border router. A deployable reaches `home` when a route or tool it serves, or a subscriber or schedule it runs, calls it, or when it runs subscribers and `receiving:` lists `home`'s events. None does, so no server would open the radio or route anything.
  next: Call `home` from an action that a route, a subscriber or a schedule runs, list the events you take from it in `receiving:`, or remove `border_router: true` (human)
  rule: connection.border_router_unused
  help: https://jadpo.dev/docs/errors/connection.border_router_unused

check failed: 1 error, 3 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides whether this app routes for your home's network.

## How to fix it

**If the app controls the devices**, write the code that does, and run it
from a route, a subscriber or a schedule. Here a schedule looks over the
devices each night, so the app's server runs the radio and is the border
router:

`domains/lighting/actions/check_devices.jadpo`:

```jadpo check project=e-border-router-unused-fix file=domains/lighting/actions/check_devices.jadpo
use app { home }

/// Looks over the fabric's devices.
action check_devices() -> Unit {
    var page: Page<Matter.Device> = home.devices.list()
    if (list.count(page.items) == 0) {
        return
    }
}
```

`domains/lighting/schedules/nightly_check.jadpo`:

```jadpo check project=e-border-router-unused-fix file=domains/lighting/schedules/nightly_check.jadpo
use lighting/actions { check_devices }

/// Looks over the devices each night.
schedule nightly_check {
    every: 1d
    run: check_devices()
}
```

The schedule runs as the system, so the action's line in `policy.jadpo`
names it:

```jadpo check project=e-border-router-unused-fix file=policy.jadpo
use lighting

policy {
    actions: {
        lighting.check_devices: [Access.system]
    }
}
```

```jadpo check project=e-border-router-unused-fix file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network the radio is on.
    home_thread_dataset: Matter.ThreadDataset
    /// The radio's serial device.
    thread_radio: FilePath
}
```

```jadpo check project=e-border-router-unused-fix file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-border-router-unused-fix file=app.jadpo hidden migrate=initial
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
                border_router: true
            }
        }
    }
    events: {
        store: main
    }
}
```

The deployable that runs the schedule now reaches `home`, so its server opens
the radio and routes for the Thread network.

**If another border router serves the Thread network**, or the code isn't
written yet, remove `border_router: true`:

```jadpo fragment
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
            }
```

```jadpo check project=e-border-router-unused-off file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=e-border-router-unused-off file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network the radio is on.
    home_thread_dataset: Matter.ThreadDataset
    /// The radio's serial device.
    thread_radio: FilePath
}
```

```jadpo check project=e-border-router-unused-off file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

Jadpo then uses its radio only to reach the devices, once code of the app's
calls them, and another border router routes for the network.

## Related

- [Jadpo as a border router](../language/11-integrations.md#jadpo-as-a-border-router)
- [Where it runs](../language/11-integrations.md#where-it-runs-2)
