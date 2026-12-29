# `channel.settings_invalid`

A channel's `key:`, `message:` or `wire_name:` is missing, or isn't what a channel takes.

## Why Jadpo refuses it

A channel's settings are checked for these reasons:

- `key:` splits the messages so that each socket hears only its own
  part. Whoever may read the record a key names may hear that key, so a
  key is an entity's `id`, never another field.
- `message:` is the `Output` every subscriber is sent.
- `wire_name:` is the `type` each message carries to the client. It
  mustn't be one of the frames Jadpo sends itself, `reply`, `failure` or
  `pong`.

In an app with a `tenant:`, every channel has a key. A request has no
tenant of its own, and a caller may belong to several, so a socket names
the tenant it hears. A channel for a whole tenant is keyed by the
tenant's `id`. Jadpo won't guess which record a key names or what a
message holds.

## What it looks like

```jadpo check project=e-channel-settings-invalid file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-settings-invalid file=domains/devices/entities/lamp.jadpo hidden migrate=initial
/// A lamp, and whether it should be on.
entity Lamp {
    id: Uuid
    wanted_on: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

domains/devices/channels/lamp_commands.jadpo:

```jadpo check project=e-channel-settings-invalid file=domains/devices/channels/lamp_commands.jadpo expect=channel.settings_invalid
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.wanted_on
    message: LampCommand
}
```

```text output
error: `LampCommands` is keyed by `Lamp.wanted_on`, which isn't an entity's `id`
 --> domains/devices/channels/lamp_commands.jadpo:6:10
  |
6 |     key: Lamp.wanted_on
  |          ^^^^^^^^^^^^^^ not an entity's `id`
  reason: A channel's key is the `id` of an entity, so the right to hear a key is the right to read that record. A channel's block holds `message:`, the `Output` each message is; `key:`, the `id` of the entity whose record each socket hears the messages of, `<Entity>.id`, or, in an app without a `tenant:`, nothing for one stream every subscriber hears; and `wire_name:`, the `type` its messages carry to the client.
  next: Key it by an entity's `id`, `key: <Entity>.id`, or leave `key:` out for one stream (agent)
  rule: channel.settings_invalid
  help: https://jadpo.dev/docs/errors/channel.settings_invalid

check failed: 1 error, 4 files
```

```jadpo check project=e-channel-settings-invalid file=domains/devices/types/lamp_command.jadpo hidden
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If each lamp hears its own commands**, key the channel by the lamp's
`id`:

```jadpo fragment
key: Lamp.id
```

```jadpo check project=e-channel-settings-fixed file=domains/devices/channels/lamp_commands.jadpo hidden
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
```

```jadpo check project=e-channel-settings-fixed file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-settings-fixed file=domains/devices/entities/lamp.jadpo hidden
/// A lamp, and whether it should be on.
entity Lamp {
    id: Uuid
    wanted_on: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-channel-settings-fixed file=domains/devices/types/lamp_command.jadpo hidden migrate=initial
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

A socket now hears a lamp's commands when its caller may read that lamp.

**If every subscriber hears every message**, leave `key:` out:

```jadpo fragment
type LampCommands = Channel {
    message: LampCommand
}
```

```jadpo check project=e-channel-settings-keyless file=domains/devices/channels/lamp_commands.jadpo hidden
use devices/types { LampCommand }

/// The commands every lamp hears.
type LampCommands = Channel {
    message: LampCommand
}
```

```jadpo check project=e-channel-settings-keyless file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-settings-keyless file=policy.jadpo hidden
use devices

policy {
    channels: {
        devices.LampCommands: [Access.public]
    }
}
```

```jadpo check project=e-channel-settings-keyless file=domains/devices/types/lamp_command.jadpo hidden
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

Every socket subscribed to it then hears every command, so `policy.jadpo`
says who may subscribe under `channels:`
([`policy.channel_ungranted`](policy.channel_ungranted.md)). An app with a
`tenant:` has no such stream.

**If every member of a tenant hears every message**, key the channel by
the tenant's `id`, and name the tenant in the socket's `subscribe:`.
This app has `tenant: Household`:

```jadpo fragment
type HouseholdAlerts = Channel {
    key: Household.id
    message: LampChanged
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/channels/household_alerts.jadpo hidden
use home/entities { Household }
use home/types { LampChanged }

/// What every panel in one household shows.
type HouseholdAlerts = Channel {
    key: Household.id
    message: LampChanged
}
```

```jadpo check project=e-channel-settings-tenant file=app.jadpo hidden
use home/entities { Member }

application {}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=e-channel-settings-tenant file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "home_session"
    }
}
```

```jadpo check project=e-channel-settings-tenant file=policy.jadpo hidden
use home/entities { Household }

policy {
    tenant: Household
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/types/handle.jadpo hidden
/// What someone signs in as.
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/types/household_role.jadpo hidden
/// What someone may do in a household.
type HouseholdRole = Enum {
    owner
    member
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/types/lamp_changed.jadpo hidden
/// A lamp turned on or off, as a panel shows it.
type LampChanged = Output {
    on: Bool
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/entities/member.jadpo hidden
use home/types { Handle }

/// Someone who signs in.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/entities/household.jadpo hidden
use home/types { HouseholdRole }

/// A home: the tenant.
entity Household {
    id: Uuid

    policy: {
        read: [HouseholdRole.owner, HouseholdRole.member]
    }
}
```

```jadpo check project=e-channel-settings-tenant file=domains/home/entities/household_member.jadpo hidden migrate=initial
use home/entities { Household, Member }
use home/types { HouseholdRole }

/// Someone who lives in a household.
entity HouseholdMember {
    id: Uuid
    household_id: Household.id {
        on_delete: OnDelete.cascade
    }
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    role: HouseholdRole

    membership: {
        scope: household_id
        member: member_id
        role: role
    }

    policy: {
        create: [HouseholdRole.owner]
        read: [HouseholdRole.owner, member_id]
    }
}
```

Whoever may read the household, its members, then hears it, and nobody
from another household does
([A channel for each tenant](../language/12-jobs-and-events.md#a-channel-for-each-tenant)).

## Related

- [Channels](../language/12-jobs-and-events.md#channels)
- [Who may subscribe to a channel](../language/09-policy.md#who-may-subscribe-to-a-channel)
