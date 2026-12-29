# `channel.send_invalid`

Something other than an action sends to a channel, or a send, an `assert sent` or a socket's `.received` is written in a way a channel doesn't take.

## Why Jadpo refuses it

A channel's message goes out only once the action that sends it commits,
and never if the action rolls back. So only an action can send: a
function has no transaction for its send to wait on.

The three ways to use a channel each have one form:

- `send` is a channel's only operation, and takes its key and then its
  message.
- `assert sent` names the channel and the key the message went to.
- A test socket's `.received` lists what its route's channel sent it, so
  a route that subscribes to nothing has none.

## What it looks like

```jadpo check project=e-channel-send-invalid file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-send-invalid file=domains/devices/entities/lamp.jadpo hidden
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

```jadpo check project=e-channel-send-invalid file=domains/devices/types/lamp_command.jadpo hidden
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

```jadpo check project=e-channel-send-invalid file=domains/devices/channels/lamp_commands.jadpo hidden migrate=initial
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
```

domains/devices/actions/switch_lamp.jadpo:

```jadpo check project=e-channel-send-invalid file=domains/devices/actions/switch_lamp.jadpo expect=channel.send_invalid
use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand }
use devices/channels { LampCommands }

/// The command, sent to the lamp as well.
function told(lamp_id: Lamp.id, command: LampCommand) -> LampCommand {
    LampCommands.send(lamp_id, command)
    return command
}

/// Turns a lamp on or off, and gives back what the lamp was told.
action switch_lamp(lamp_id: Lamp.id, command: LampCommand) fails LampNotFound -> LampCommand {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            wanted_on: command.on
        }
    }
    return told(lamp.id, command)
}
```

```text output
error: A function can't send to `LampCommands`
 --> domains/devices/actions/switch_lamp.jadpo:7:5
  |
7 |     LampCommands.send(lamp_id, command)
  |     ^^^^^^^^^^^^^^^^^ only actions send
  reason: A message is sent only once the action that sends it commits, and never for one that rolls back, so only an action sends to a channel.
  next: Send from the action that calls this code, or make this an action (agent)
  rule: channel.send_invalid
  help: https://jadpo.dev/docs/errors/channel.send_invalid

check failed: 1 error, 5 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the function is there to send**, send from the action that calls
it, and let the function go:

```jadpo fragment
LampCommands.send(lamp.id, command)
return command
```

```jadpo check project=e-channel-send-fixed file=domains/devices/actions/switch_lamp.jadpo hidden
use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand }
use devices/channels { LampCommands }

/// Turns a lamp on or off, and gives back what the lamp was told.
action switch_lamp(lamp_id: Lamp.id, command: LampCommand) fails LampNotFound -> LampCommand {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            wanted_on: command.on
        }
    }
    LampCommands.send(lamp.id, command)
    return command
}
```

```jadpo check project=e-channel-send-fixed file=app.jadpo hidden
application {}
```

```jadpo check project=e-channel-send-fixed file=domains/devices/entities/lamp.jadpo hidden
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

```jadpo check project=e-channel-send-fixed file=domains/devices/types/lamp_command.jadpo hidden
/// What a lamp is told to do.
type LampCommand = Output {
    on: Bool
}
```

```jadpo check project=e-channel-send-fixed file=domains/devices/channels/lamp_commands.jadpo hidden migrate=initial
use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
```

The command now goes once `switch_lamp`'s change has committed, and not
at all if it rolls back.

## Related

- [Sending to a channel](../language/12-jobs-and-events.md#sending-to-a-channel)
- [Channels in tests](../language/12-jobs-and-events.md#channels-in-tests)
