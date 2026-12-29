# `type.matter_endpoint_made`

Code builds a `Matter.Endpoint` from its parts, or reads one from a request, a document, a model's answer or a message, where only Jadpo makes one.

## Why Jadpo refuses it

A `Matter.Endpoint` is the address a command goes to: one part of a
device on the fabric. Jadpo makes one for each part of each device it
pairs, in the device's record and in each event the device sends. So a
command can only reach a device your records name. An endpoint built
from a device id and a number, or read from outside, could point a
command at any device on the fabric, a lock or a heater as easily as a
lamp.

So a type that holds one, however deep, is refused wherever Jadpo reads
a value from outside:

- an `Input` or a route's placeholder
- `json.read` and a token's claims
- `ai.generate`'s `as:`
- an event a queue or a topic carries

A record of yours keeps an endpoint Jadpo gave it, and a request names
that record by its id. Your own records, events and later runs hold
endpoints as they hold any value.

## What it looks like

An action that makes a lamp of a device's first part:

```jadpo check project=e-type-matter-endpoint-made file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-type-matter-endpoint-made file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint
    on: Bool

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

```jadpo check project=e-type-matter-endpoint-made file=app.jadpo hidden migrate=initial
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

```jadpo check project=e-type-matter-endpoint-made file=policy.jadpo hidden
use lighting

policy {
    actions: {
        lighting.add_lamp: [Access.public]
    }
}
```

```jadpo check project=e-type-matter-endpoint-made file=domains/lighting/types/new_lamp.jadpo hidden
/// A lamp to make from a paired device.
type NewLamp = Input {
    /// The device that switches it.
    device_id: Matter.DeviceId
}
```

```jadpo check project=e-type-matter-endpoint-made file=domains/lighting/types/lamp_added.jadpo hidden
use lighting/entities { Lamp }

/// The lamp made.
type LampAdded = Output {
    id: Lamp.id
}
```

```jadpo check project=e-type-matter-endpoint-made file=domains/lighting/routes/lamps.jadpo hidden
use lighting/types { LampAdded, NewLamp }
use lighting/actions { add_lamp }

/// The house's lamps.
routes Lamps {
    prefix: /lamps

    /// Makes a lamp of a paired device.
    POST / {
        authentication: RouteAuthentication.none
        input: NewLamp
        output: LampAdded
        status: SuccessStatus.created
        run: add_lamp(input)
    }
}
```

```jadpo check project=e-type-matter-endpoint-made file=domains/lighting/actions/add_lamp.jadpo expect=type.matter_endpoint_made
use lighting/entities { Lamp }
use lighting/types { LampAdded, NewLamp }

/// Makes a lamp of a device's first part.
action add_lamp(input: NewLamp) -> LampAdded {
    var lamp: Lamp = Lamp.create {
        set: {
            endpoint: Matter.Endpoint {
                device_id: input.device_id
                number: 1
            }
            on: false
        }
    }
    return LampAdded {
        id: lamp.id
    }
}
```

```text output
error: Only Jadpo makes a `Matter.Endpoint`
 --> domains/lighting/actions/add_lamp.jadpo:8:23
  |
8 |             endpoint: Matter.Endpoint {
  |                       ^^^^^^^^^^^^^^^ built from its parts
  reason: A `Matter.Endpoint` is the address a command goes to. Jadpo makes one for each part of a device it paired, in the device's record and in each event the device sends, so a command can only reach a device the app's records name; one built from a device id and a number could point anywhere.
  next: Read the endpoint from the device's record, `device.endpoints`, or from a record of yours that keeps one (agent)
  rule: type.matter_endpoint_made
  help: https://jadpo.dev/docs/errors/type.matter_endpoint_made

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

A type read from outside is refused where it is read. Here a scene someone
sends as text says which light to aim at:

```jadpo check project=e-type-matter-endpoint-read expect=type.matter_endpoint_made
type SceneText = Text {
    max_length: 2000
}

type Scene = Object {
    light: Matter.Endpoint
}

type SceneUnreadable = Failure {
    kind: FailureKind.invalid_value
    message: "That scene didn't read."
}

function read_scene(document: SceneText) fails SceneUnreadable -> Scene {
    return attempt json.read(document, as: Scene) {
        invalid: SceneUnreadable
    }
}
```

```text output
error: `json.read` reads `Scene`, which holds a `Matter.Endpoint`, and a document never carries one
 --> main.jadpo:15:44
   |
15 |     return attempt json.read(document, as: Scene) {
   |                                            ^^^^^ a `Matter.Endpoint`
  reason: Only Jadpo makes a `Matter.Endpoint`, for each part of a device it paired, so a command can only reach a device the app's records name; one a document gave could point a command at any device on the fabric.
  next: Take the id of the record that keeps the endpoint, or the device's `Matter.DeviceId`, and read the endpoint from it (agent)
  rule: type.matter_endpoint_made
  help: https://jadpo.dev/docs/errors/type.matter_endpoint_made

check failed: 1 error, 1 file
```

Let the scene name a lamp by its `Lamp.id`, and read the endpoint from
that lamp.

## How to fix it

**If the device is already paired**, read the endpoint from its record:
here the first of its parts that switches on and off, refusing a device
with none.

```jadpo check project=e-type-matter-endpoint-made-fix file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint
    on: Bool

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=app.jadpo hidden migrate=initial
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

```jadpo check project=e-type-matter-endpoint-made-fix file=policy.jadpo hidden
use lighting

policy {
    actions: {
        lighting.add_lamp: [Access.public]
    }
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/types/new_lamp.jadpo hidden
/// A lamp to make from a paired device.
type NewLamp = Input {
    /// The device that switches it.
    device_id: Matter.DeviceId
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/types/lamp_added.jadpo hidden
use lighting/entities { Lamp }

/// The lamp made.
type LampAdded = Output {
    id: Lamp.id
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/routes/lamps.jadpo hidden
use lighting/types { LampAdded, NewLamp }
use lighting/actions { add_lamp }

/// The house's lamps.
routes Lamps {
    prefix: /lamps

    /// Makes a lamp of a paired device.
    POST / {
        authentication: RouteAuthentication.none
        input: NewLamp
        output: LampAdded
        status: SuccessStatus.created
        run: add_lamp(input)
    }
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/failures/device_missing.jadpo hidden
/// The device isn't on the fabric.
type DeviceMissing = Failure {
    kind: FailureKind.not_found
    message: "That device isn't paired."
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/failures/not_a_lamp.jadpo hidden
/// The device has no part that switches on and off.
type NotALamp = Failure {
    kind: FailureKind.rejected
    message: "That device doesn't switch on and off."
}
```

```jadpo check project=e-type-matter-endpoint-made-fix file=domains/lighting/actions/add_lamp.jadpo
use app { home }
use lighting/entities { Lamp }
use lighting/types { LampAdded, NewLamp }
use lighting/failures { DeviceMissing, NotALamp }

/// Makes a lamp of the first part of a device that switches on and off.
action add_lamp(input: NewLamp) fails DeviceMissing, NotALamp -> LampAdded {
    var device: Matter.Device = attempt home.devices.get(input.device_id) {
        device_gone: DeviceMissing
    }
    for part in device.endpoints {
        if (list.contains(part.clusters, Matter.Cluster.on_off)) {
            var lamp: Lamp = Lamp.create {
                set: {
                    endpoint: part.endpoint
                    on: false
                }
            }
            return LampAdded {
                id: lamp.id
            }
        }
    }
    reject NotALamp {}
}
```

The lamp then keeps an endpoint Jadpo made, and a command to it reaches
that device and no other. A subscriber to `Matter.DeviceAdded` can do the
same as each device joins, from `event.device`.

## Related

- [Devices and endpoints](../language/11-integrations.md#devices-and-endpoints)
- [Pairing Matter devices](../language/11-integrations.md#pairing-matter-devices)
