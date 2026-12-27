# `type.setup_code_sent_to_provider`

A `Matter.SetupCode` goes out on a provider's operation.

## Why Jadpo refuses it

Anyone holding a device's pairing code can pair the device and control it,
a lock as easily as a lamp. An operation's input is written out to a
provider, a system you don't run, along with whatever that system logs or
keeps. So a call whose input holds a `Matter.SetupCode`, however deep, is
refused: the code goes no further than `pair` on your Matter connection.
No `decline` line allows it.

## What it looks like

```jadpo check project=e-setup-code-to-provider file=app.jadpo hidden
application {
    connections: {
        help_desk: {
            package: HelpDesk.v1
            domains: [support]
            credential: config.help_desk_key
            environment: config.help_desk_environment
        }
    }
}
```

```jadpo check project=e-setup-code-to-provider file=config.jadpo hidden
config {
    help_desk_environment: ProviderEnvironment
    help_desk_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-setup-code-to-provider file=shared/providers/help_desk/v1/package.jadpo hidden
/// The help desk the support team uses.
package HelpDesk.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-setup-code-to-provider file=shared/providers/help_desk/v1/provider.jadpo hidden
/// How the help desk is reached.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://help.example"
        sandbox: "https://sandbox.help.example"
    }
    credential: CredentialScheme.bearer
}
```

`shared/providers/help_desk/v1/types/ticket_request.jadpo`:

```jadpo check project=e-setup-code-to-provider file=shared/providers/help_desk/v1/types/ticket_request.jadpo
/// A device someone needs help with.
public type TicketRequest = Object {
    problem: Text {
        personal: PersonalData.identifying
    }
    code: Matter.SetupCode {
        personal: none
    }
}
```

```jadpo check project=e-setup-code-to-provider file=shared/providers/help_desk/v1/types/ticket_opened.jadpo hidden
/// The ticket the help desk opened.
public type TicketOpened = Object {
    ticket_number: Int
}
```

```jadpo check project=e-setup-code-to-provider file=shared/providers/help_desk/v1/resources/tickets.jadpo hidden
public resource tickets {
    create: {
        method: HttpMethod.post
        path: "/v1/tickets"
        input: TicketRequest
        output: TicketOpened
        changes: true
        source: PackageSource.written
    }
}
```

`domains/support/actions/ask_for_help.jadpo`:

```jadpo check project=e-setup-code-to-provider file=domains/support/actions/ask_for_help.jadpo expect=type.setup_code_sent_to_provider
use app { help_desk }
use shared/providers/help_desk

/// Asks the help desk about a device that won't pair.
action ask_for_help(request: HelpDesk.TicketRequest) -> HelpDesk.TicketOpened {
    return help_desk.tickets.create(request)
}
```

```text output
error: `help_desk.tickets.create` sends a `Matter.SetupCode` to a provider
 --> domains/support/actions/ask_for_help.jadpo:6:12
  |
6 |     return help_desk.tickets.create(request)
  |            ^^^^^^^^^^^^^^^^^^^^^^^^ a pairing code, sent out
  reason: `HelpDesk.TicketRequest` holds a `Matter.SetupCode`. Anyone holding a device's pairing code can pair the device and control it, so the code goes no further than `pair`; sent to a provider, it is in the hands of a system you don't run, and of whatever that system logs or keeps.
  next: Leave the code out of what is sent, and pair the device with `pair` on your Matter connection (agent)
  rule: type.setup_code_sent_to_provider
  help: https://jadpo.dev/docs/errors/type.setup_code_sent_to_provider

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the call can do without the code**, leave it out of what is sent:

```jadpo check project=e-setup-code-to-provider-left-out file=app.jadpo hidden
application {
    connections: {
        help_desk: {
            package: HelpDesk.v1
            domains: [support]
            credential: config.help_desk_key
            environment: config.help_desk_environment
        }
    }
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=config.jadpo hidden
config {
    help_desk_environment: ProviderEnvironment
    help_desk_key: Text {
        secret: true
    }
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=shared/providers/help_desk/v1/package.jadpo hidden
/// The help desk the support team uses.
package HelpDesk.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=shared/providers/help_desk/v1/provider.jadpo hidden
/// How the help desk is reached.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://help.example"
        sandbox: "https://sandbox.help.example"
    }
    credential: CredentialScheme.bearer
}
```

`shared/providers/help_desk/v1/types/ticket_request.jadpo`:

```jadpo check project=e-setup-code-to-provider-left-out file=shared/providers/help_desk/v1/types/ticket_request.jadpo
/// A device someone needs help with.
public type TicketRequest = Object {
    problem: Text {
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=shared/providers/help_desk/v1/types/ticket_opened.jadpo hidden
/// The ticket the help desk opened.
public type TicketOpened = Object {
    ticket_number: Int
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=shared/providers/help_desk/v1/resources/tickets.jadpo hidden
public resource tickets {
    create: {
        method: HttpMethod.post
        path: "/v1/tickets"
        input: TicketRequest
        output: TicketOpened
        changes: true
        source: PackageSource.written
    }
}
```

```jadpo check project=e-setup-code-to-provider-left-out file=domains/support/actions/ask_for_help.jadpo hidden
use app { help_desk }
use shared/providers/help_desk

/// Asks the help desk about a device that won't pair.
action ask_for_help(request: HelpDesk.TicketRequest) -> HelpDesk.TicketOpened {
    return help_desk.tickets.create(request)
}
```

The help desk now hears of the problem and never sees the code. To pair
the device, pass the code to `pair` on your Matter connection
([Pairing a device](../language/11-integrations.md#pairing-a-device)).

## Related

- [Where a secret can go](../language/19-standard-library.md#where-a-secret-can-go)
- [Pairing a device](../language/11-integrations.md#pairing-a-device)
- [Calling a provider](../language/11-integrations.md#calling-a-provider)
