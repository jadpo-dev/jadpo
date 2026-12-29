# `tools.action_confirmed`

A `tools` declaration lists an action a route confirms with a passkey or holds to a bot check, which an agent's call couldn't pass.

## Why Jadpo refuses it

On a route with `confirm: Confirmation.passkey`, the signed-in person
approves each request with one of their own passkeys, so a stolen
session or token isn't enough to run its action. An agent calls a tool
with its access token alone, and has no passkey. Serving the action as a
tool would let that token do what the route keeps for the person.

The same holds for a route with `bot_check: true`, which runs its action
only for a request carrying a challenge widget's token. An agent has no
widget to answer with.

## What it looks like

```jadpo check project=e-tools-action-confirmed file=config.jadpo hidden
config {
    browser_origin: Url {
        test: "https://payouts.example"
    }
    field_encryption_key: EncryptionKey
    mail_sender: Email
    oauth_issuer: Url {
        test: "https://payouts.example"
    }
    smtp_host: Hostname
}
```

```jadpo check project=e-tools-action-confirmed file=app.jadpo hidden
use payouts/entities { Treasurer }

application {
    display_name: "Payouts"
    field_encryption_key: config.field_encryption_key
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
}

principal {
    user: {
        subject: Treasurer.email
    }
}
```

```jadpo check project=e-tools-action-confirmed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "payouts_session"
        origin: config.browser_origin
    }
    sign_in: {
        magic_link: {
            link: "/sign-in/confirm"
        }
        passkey: {}
    }
    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            payouts: {
                token: "payouts"
                description: "Send payouts for you"
            }
        }
    }
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/entities/treasurer.jadpo hidden
/// Someone who sends payouts.
entity Treasurer {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/entities/payout.jadpo hidden migrate=initial
use payouts/entities { Treasurer }

/// A payout a treasurer sends.
entity Payout {
    id: Uuid
    treasurer_id: Treasurer.id {
        on_delete: OnDelete.restricted
    }
    paid: Bool

    policy: {
        create: [treasurer_id]
        read: [treasurer_id]
        update: [treasurer_id]
    }
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/failures/payout_not_found.jadpo hidden
/// No such payout.
type PayoutNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/actions/draft_payout.jadpo hidden
use payouts/entities { Payout }

/// Starts a payout nobody has sent.
action draft_payout(treasurer: Principal.user) -> Unit {
    var drafted: Payout = Payout.create {
        set: {
            treasurer_id: treasurer.id
            paid: false
        }
    }
    assert not drafted.paid
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/actions/send_payout.jadpo hidden
use payouts/entities { Payout }
use payouts/failures { PayoutNotFound }

/// Sends a payout out.
action send_payout(payout_id: Payout.id) fails PayoutNotFound -> Unit {
    var sent: Payout = attempt Payout.update(payout_id) {
        set: {
            paid: true
        }
    }
    assert sent.paid
}
```

```jadpo check project=e-tools-action-confirmed file=domains/payouts/routes/payouts.jadpo hidden
use payouts/entities { Payout }
use payouts/actions { send_payout }

routes Payouts {
    prefix: /payouts

    POST /{payout_id: Payout.id}/send {
        confirm: Confirmation.passkey
        status: SuccessStatus.no_content
        run: send_payout(payout_id)
    }
}
```

`domains/payouts/routes/payouts.jadpo` confirms `send_payout`:

```jadpo fragment
POST /{payout_id: Payout.id}/send {
    confirm: Confirmation.passkey
    status: SuccessStatus.no_content
    run: send_payout(payout_id)
}
```

`domains/payouts/tools/payout_tools.jadpo`:

```jadpo check project=e-tools-action-confirmed file=domains/payouts/tools/payout_tools.jadpo expect=tools.action_confirmed
use payouts/actions { draft_payout, send_payout }

/// Payouts an agent drafts for the treasurer who signed it in.
tools PayoutTools {
    actions: [draft_payout, send_payout]
}
```

```text output
error: `send_payout` is a tool, and `POST /payouts/{payout_id}/send` confirms it with a passkey
 --> domains/payouts/tools/payout_tools.jadpo:5:29
  |
5 |     actions: [draft_payout, send_payout]
  |                             ^^^^^^^^^^^ served to agents without it
  reason: `POST /payouts/{payout_id}/send` has the signed-in person confirm each request with one of their own passkeys, so a stolen session or token isn't enough to run `send_payout`. An agent's call carries only its access token, so as a tool it would run without that confirmation.
  next: Remove `send_payout` from `PayoutTools`, or drop the route's `confirm:` (agent)
  rule: tools.action_confirmed
  help: https://jadpo.dev/docs/errors/tools.action_confirmed

check failed: 1 error, 10 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the action must stay confirmed**, take it out of `tools`, so it runs
only over HTTP, where the person confirms it:

```jadpo check project=e-tools-action-confirmed-fixed file=config.jadpo hidden
config {
    browser_origin: Url {
        test: "https://payouts.example"
    }
    field_encryption_key: EncryptionKey
    mail_sender: Email
    oauth_issuer: Url {
        test: "https://payouts.example"
    }
    smtp_host: Hostname
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=app.jadpo hidden
use payouts/entities { Treasurer }

application {
    display_name: "Payouts"
    field_encryption_key: config.field_encryption_key
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
}

principal {
    user: {
        subject: Treasurer.email
    }
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "payouts_session"
        origin: config.browser_origin
    }
    sign_in: {
        magic_link: {
            link: "/sign-in/confirm"
        }
        passkey: {}
    }
    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            payouts: {
                token: "payouts"
                description: "Send payouts for you"
            }
        }
    }
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/entities/treasurer.jadpo hidden
/// Someone who sends payouts.
entity Treasurer {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/entities/payout.jadpo hidden migrate=initial
use payouts/entities { Treasurer }

/// A payout a treasurer sends.
entity Payout {
    id: Uuid
    treasurer_id: Treasurer.id {
        on_delete: OnDelete.restricted
    }
    paid: Bool

    policy: {
        create: [treasurer_id]
        read: [treasurer_id]
        update: [treasurer_id]
    }
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/failures/payout_not_found.jadpo hidden
/// No such payout.
type PayoutNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/actions/draft_payout.jadpo hidden
use payouts/entities { Payout }

/// Starts a payout nobody has sent.
action draft_payout(treasurer: Principal.user) -> Unit {
    var drafted: Payout = Payout.create {
        set: {
            treasurer_id: treasurer.id
            paid: false
        }
    }
    assert not drafted.paid
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/actions/send_payout.jadpo hidden
use payouts/entities { Payout }
use payouts/failures { PayoutNotFound }

/// Sends a payout out.
action send_payout(payout_id: Payout.id) fails PayoutNotFound -> Unit {
    var sent: Payout = attempt Payout.update(payout_id) {
        set: {
            paid: true
        }
    }
    assert sent.paid
}
```

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/routes/payouts.jadpo hidden
use payouts/entities { Payout }
use payouts/actions { send_payout }

routes Payouts {
    prefix: /payouts

    POST /{payout_id: Payout.id}/send {
        confirm: Confirmation.passkey
        status: SuccessStatus.no_content
        run: send_payout(payout_id)
    }
}
```

`domains/payouts/tools/payout_tools.jadpo`:

```jadpo check project=e-tools-action-confirmed-fixed file=domains/payouts/tools/payout_tools.jadpo
use payouts/actions { draft_payout }

/// Payouts an agent drafts for the treasurer who signed it in.
tools PayoutTools {
    actions: [draft_payout]
}
```

An agent drafts payouts, and only the treasurer, with their passkey,
sends one.

Where an access token is enough for the action after all, drop the
route's `confirm:` (or `bot_check:`) instead, and the action can be a
tool as well.

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
- [Confirm one request with a passkey](../language/08-identity.md#confirm-one-request-with-a-passkey-confirm-confirmationpasskey)
