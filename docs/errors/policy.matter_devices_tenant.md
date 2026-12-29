# `policy.matter_devices_tenant`

An app with a `tenant:` lists an action that reaches the fabric's devices for someone a tenant's record decides, though the fabric's devices belong to no tenant.

## Why Jadpo refuses it

A Matter connection holds one fabric, and every device paired on it is
on that one fabric, whichever tenant's home it is in. `home.devices.list`
gives every device, `get` any of them, and `pair` and `remove` change the
fabric for everyone. No device belongs to a tenant, so no tenant's record
can say who may reach them.

A line naming a role held in a tenant, or the caller a tenant's record
points at, would let a member of any one tenant list, pair or remove
every tenant's devices. So in an app with a `tenant:`, the line names
only callers that depend on no record, as a listed query's line does.
Those are `Access.authenticated`, a role held across the whole
application, `Access.public` and `Access.system`. This applies to any
action that reaches `home.devices`, itself or through an action it
calls.

Leaving the action out of `actions:` doesn't let anyone in either,
because reaching the devices always needs a line
([`policy.effect_ungranted`](policy.effect_ungranted.md)).

## What it looks like

A home's members count the devices on the fabric:

```jadpo check project=e-policy-matter-devices-tenant file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-policy-matter-devices-tenant file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "homes_session"
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/types/handle.jadpo hidden
/// What someone signs in as.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/types/title.jadpo hidden
/// A home's name.
type Title = Text {
    max_length: 80
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/types/home_role.jadpo hidden
/// What someone is in a home.
type HomeRole = Enum {
    member
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/entities/housemate.jadpo hidden
use homes/types { Handle }

/// Someone who signs in.
entity Housemate {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/entities/home_membership.jadpo hidden
use homes/entities { Household, Housemate }
use homes/types { HomeRole }

/// Who belongs to which home.
entity HomeMembership {
    id: Uuid
    household_id: Household.id {
        on_delete: OnDelete.cascade
    }
    person_id: Housemate.id {
        on_delete: OnDelete.cascade
    }
    role: HomeRole

    membership: {
        scope: household_id
        member: person_id
        role: role
    }

    policy: {
        read: [person_id]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/entities/household.jadpo
use homes/types { HomeRole, Title }

/// A home, and the people who share it.
entity Household {
    id: Uuid
    name: Title
    devices_seen: Int

    policy: {
        read: [HomeRole.member]
        update: [HomeRole.member]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=app.jadpo hidden migrate=initial
use homes/entities { Housemate }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [homes]
        }
    }
    events: {
        store: main
    }
}

principal {
    user: {
        subject: Housemate.handle
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/types/device_count.jadpo hidden
/// How many devices a home's page of them holds.
type DeviceCount = Output {
    devices: Int
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/actions/home_devices.jadpo
use app { home }
use homes/entities { Household, HouseholdNotFound }
use homes/types { DeviceCount }

/// Counts the devices on the fabric, and keeps the count on a home.
action home_devices(household_id: Household.id) fails HouseholdNotFound -> DeviceCount {
    var devices: Page<Matter.Device> = home.devices.list()
    var found: Household = attempt Household.get(household_id)
    var household: Household = Household.update(found) {
        set: {
            devices_seen: list.count(devices.items)
        }
    }
    return DeviceCount {
        devices: household.devices_seen
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=domains/homes/routes/households.jadpo hidden
use homes/entities { Household }
use homes/types { DeviceCount }
use homes/actions { home_devices }

/// The homes people share.
routes Households {
    prefix: /households

    /// Counts the devices a home sees.
    POST /{household_id: Household.id}/devices {
        output: DeviceCount
        run: home_devices(household_id)
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant file=policy.jadpo expect=policy.matter_devices_tenant
use homes/entities { Household }
use homes/types { HomeRole }
use homes

policy {
    tenant: Household
    actions: {
        homes.home_devices: [HomeRole.member]
    }
}
```

```text output
error: `homes.home_devices` reaches the fabric's devices for `HomeRole.member`, which a `Household`'s record decides
 --> policy.jadpo:8:9
  |
8 |         homes.home_devices: [HomeRole.member]
  |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ the fabric belongs to no tenant
  reason: `homes.home_devices` pairs, lists, gets or removes the devices of a Matter connection's fabric, which every `Household` shares: no device is any one `Household`'s. `HomeRole.member` is a role held in one `Household`, which would let a member of one `Household` reach every `Household`'s devices.
  next: Name `Access.authenticated` or a role held across the whole application for `homes.home_devices`, and keep which devices are whose in your own records, each with its `Matter.Endpoint` (human)
  rule: policy.matter_devices_tenant
  help: https://jadpo.dev/docs/errors/policy.matter_devices_tenant

check failed: 1 error, 13 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides who may see, pair and remove every device on the fabric.

## How to fix it

Who should reach every device on the fabric?

**If your own staff should**, list the action for a role held across the
whole application, such as the installers who pair a household's
devices. The role comes through a membership whose `scope:` is
`MembershipScope.application`:

```jadpo check project=e-policy-matter-devices-tenant-fixed file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "homes_session"
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/types/handle.jadpo hidden
/// What someone signs in as.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/types/title.jadpo hidden
/// A home's name.
type Title = Text {
    max_length: 80
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/types/home_role.jadpo hidden
/// What someone is in a home.
type HomeRole = Enum {
    member
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/types/staff_role.jadpo hidden
/// What someone on your own staff does.
type StaffRole = Enum {
    installer
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/entities/housemate.jadpo hidden
use homes/types { Handle }

/// Someone who signs in.
entity Housemate {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/entities/home_membership.jadpo hidden
use homes/entities { Household, Housemate }
use homes/types { HomeRole }

/// Who belongs to which home.
entity HomeMembership {
    id: Uuid
    household_id: Household.id {
        on_delete: OnDelete.cascade
    }
    person_id: Housemate.id {
        on_delete: OnDelete.cascade
    }
    role: HomeRole

    membership: {
        scope: household_id
        member: person_id
        role: role
    }

    policy: {
        read: [person_id]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/entities/staff_member.jadpo hidden
use homes/entities { Housemate }
use homes/types { StaffRole }

/// Someone on your own staff, across every home.
entity StaffMember {
    id: Uuid
    person_id: Housemate.id {
        on_delete: OnDelete.cascade
    }
    role: StaffRole

    membership: {
        scope: MembershipScope.application
        member: person_id
        role: role
    }

    policy: {
        read: [person_id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/entities/household.jadpo hidden
use homes/types { HomeRole, Title }

/// A home, and the people who share it.
entity Household {
    id: Uuid
    name: Title
    devices_seen: Int

    policy: {
        read: [HomeRole.member]
        update: [HomeRole.member]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=app.jadpo hidden
use homes/entities { Housemate }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [homes]
        }
    }
    events: {
        store: main
    }
}

principal {
    user: {
        subject: Housemate.handle
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/types/device_count.jadpo hidden
/// How many devices a home's page of them holds.
type DeviceCount = Output {
    devices: Int
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/actions/home_devices.jadpo hidden
use app { home }
use homes/entities { Household, HouseholdNotFound }
use homes/types { DeviceCount }

/// Counts the devices on the fabric, and keeps the count on a home.
action home_devices(household_id: Household.id) fails HouseholdNotFound -> DeviceCount {
    var devices: Page<Matter.Device> = home.devices.list()
    var found: Household = attempt Household.get(household_id)
    var household: Household = Household.update(found) {
        set: {
            devices_seen: list.count(devices.items)
        }
    }
    return DeviceCount {
        devices: household.devices_seen
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/routes/households.jadpo hidden
use homes/entities { Household }
use homes/types { DeviceCount }
use homes/actions { home_devices }

/// The homes people share.
routes Households {
    prefix: /households

    /// Counts the devices a home sees.
    POST /{household_id: Household.id}/devices {
        output: DeviceCount
        run: home_devices(household_id)
    }
}
```

```jadpo fragment
policy {
    tenant: Household
    actions: {
        homes.home_devices: [StaffRole.installer]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=policy.jadpo hidden
use homes/entities { Household }
use homes/types { StaffRole }
use homes

policy {
    tenant: Household
    actions: {
        homes.home_devices: [StaffRole.installer]
    }
}
```

An installer may then count and pair devices for any household, and a
household's members may not.

**If each household's members should reach their own devices**, keep
which devices are a household's in a record that belongs to it, with
each device's `Matter.Endpoint`. Then let the record's grants say who
may switch the device. A command to an endpoint read from a record
counts as an update of that record. So the lamp's `update:` grant lets a
household's members, and nobody else, switch its lamps ([Commands to a
Matter device](../language/09-policy.md#commands-to-a-matter-device)):

```jadpo fragment
entity Lamp {
    id: Uuid
    household_id: Household.id {
        on_delete: OnDelete.cascade
    }
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [HomeRole.member]
        update: [HomeRole.member]
    }
}
```

```jadpo check project=e-policy-matter-devices-tenant-fixed file=domains/homes/entities/lamp.jadpo hidden migrate=initial
use homes/entities { Household }
use homes/types { HomeRole }

/// A lamp in a home, and the plug that switches it.
entity Lamp {
    id: Uuid
    household_id: Household.id {
        on_delete: OnDelete.cascade
    }
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [HomeRole.member]
        update: [HomeRole.member]
    }
}
```

The action that reaches `home.devices` itself, pairing a device and
making its lamp, stays with your staff.

## Related

- [Commands to a Matter device](../language/09-policy.md#commands-to-a-matter-device)
- [Listing a query](../language/09-policy.md#listing-a-query)
- [Controlling Matter devices](../language/11-integrations.md#controlling-matter-devices)
