# `bot_check.settings_invalid`

An application's `bot_check:`, or a route's, is invalid, or a route asks for a check with no connection to make it.

## Why Jadpo refuses it

On a route with `bot_check: true`, the token from the challenge widget
is checked before the route runs. The check goes through the package
`application { bot_check: }` names, such as Cloudflare Turnstile's. With
no connection named, or one that can't check a token, every request
would get through unchecked while the route looked protected. So Jadpo
stops at the setting instead.

## What it looks like

The demo-request route asks for a check, and `app.jadpo` names no
connection to make it through.

```jadpo check project=e-bot-check-settings-invalid file=app.jadpo hidden
application {}
```

```jadpo check project=e-bot-check-settings-invalid file=policy.jadpo hidden
use sales

policy {
    actions: {
        sales.request_demo: [Access.public]
    }
}
```

```jadpo check project=e-bot-check-settings-invalid file=domains/sales/types/demo_form.jadpo hidden
/// A demo request.
type DemoForm = Input {
    company: Text {
        max_length: 80
    }
}
```

```jadpo check project=e-bot-check-settings-invalid file=domains/sales/types/demo_received.jadpo hidden
/// A demo request taken.
type DemoReceived = Output {
    company: Text {
        max_length: 80
    }
}
```

```jadpo check project=e-bot-check-settings-invalid file=domains/sales/actions/request_demo.jadpo hidden
use sales/types { DemoForm, DemoReceived }

/// Takes a demo request.
action request_demo(enquiry: DemoForm) -> DemoReceived {
    return DemoReceived {
        company: enquiry.company
    }
}
```

`domains/sales/routes/demo_requests.jadpo`:

```jadpo check project=e-bot-check-settings-invalid file=domains/sales/routes/demo_requests.jadpo expect=bot_check.settings_invalid
use sales/types { DemoForm, DemoReceived }
use sales/actions { request_demo }

/// Demo requests, which scripts can't send.
routes DemoRequests {
    prefix: /demo-requests

    POST / {
        authentication: RouteAuthentication.none
        input: DemoForm
        output: DemoReceived
        status: SuccessStatus.created
        run: request_demo(input)
        bot_check: true
    }
}
```

```text output
error: `bot_check: true` has no connection to check through
 --> domains/sales/routes/demo_requests.jadpo:14:20
   |
14 |         bot_check: true
   |                    ^^^^ no `bot_check:` in `app.jadpo`
  reason: A route's token is checked by the package `application { bot_check: { connection: } }` names, such as Cloudflare Turnstile's; with none named, every request would get through unchecked.
  next: Add `bot_check: { connection: <name> }` to `application { }` in `app.jadpo`, naming a connection to a package that provides `bot_check` (agent)
  rule: bot_check.settings_invalid
  help: https://jadpo.dev/docs/errors/bot_check.settings_invalid

check failed: 1 error, 6 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the route should be checked**, connect the package that checks a
token and name it in `bot_check:`. In `app.jadpo`:

```jadpo fragment
application {
    connections: {
        shield: {
            package: AcmeShield.v1
            credential: config.shield_key
            host: config.shield_host
            site_key: config.shield_site
        }
    }
    bot_check: {
        connection: shield
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=app.jadpo hidden
application {
    connections: {
        shield: {
            package: AcmeShield.v1
            credential: config.shield_key
            host: config.shield_host
            site_key: config.shield_site
        }
    }
    bot_check: {
        connection: shield
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=config.jadpo hidden
config {
    shield_host: Url {
        default: "https://shield.example"
    }
    shield_key: Text {
        secret: true
    }
    shield_site: Text
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=policy.jadpo hidden
use sales

policy {
    actions: {
        sales.request_demo: [Access.public]
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=domains/sales/types/demo_form.jadpo hidden
/// A demo request.
type DemoForm = Input {
    company: Text {
        max_length: 80
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=domains/sales/types/demo_received.jadpo hidden
/// A demo request taken.
type DemoReceived = Output {
    company: Text {
        max_length: 80
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=domains/sales/actions/request_demo.jadpo hidden
use sales/types { DemoForm, DemoReceived }

/// Takes a demo request.
action request_demo(enquiry: DemoForm) -> DemoReceived {
    return DemoReceived {
        company: enquiry.company
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=domains/sales/routes/demo_requests.jadpo hidden
use sales/types { DemoForm, DemoReceived }
use sales/actions { request_demo }

/// Demo requests, which scripts can't send.
routes DemoRequests {
    prefix: /demo-requests

    POST / {
        authentication: RouteAuthentication.none
        input: DemoForm
        output: DemoReceived
        status: SuccessStatus.created
        run: request_demo(input)
        bot_check: true
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/package.jadpo hidden
/// Acme Shield.
package AcmeShield.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/provider.jadpo hidden
/// Acme Shield's token check, each request carrying the account's key as
/// a bearer credential.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "code"
    settings: {
        site_key: Text
        score_threshold: Decimal {
            default: 0.5
        }
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/resources/siteverify.jadpo hidden
public resource siteverify {
    verify: {
        method: HttpMethod.post
        path: "/siteverify"
        input: VerifyRequest
        output: TokenVerdict
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/types/verify_request.jadpo hidden
/// A token to check.
public type VerifyRequest = Object {
    response: Text {
        personal: none
    }
    remoteip: Text? {
        personal: PersonalData.online
    }
    sitekey: Text {
        personal: none
    }
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/types/token_verdict.jadpo hidden
/// Whether the token passed, and how likely its sender is a person.
public type TokenVerdict = Object {
    token_valid: Bool
    score: Decimal?
}
```

```jadpo check project=e-bot-check-settings-invalid-fix-1 file=shared/providers/acme_shield/v1/provides/bot_check.jadpo hidden
/// Checks each token with the address it came from; a request scoring
/// under the connection's threshold fails.
provide bot_check {
    check: {
        call: siteverify.verify
        input: {
            response: check.token
            remoteip: check.client_address
            sitekey: settings.site_key
        }
        passed: response.token_valid
        score: response.score
        threshold: settings.score_threshold
    }
}
```

The browser now shows the provider's widget and sends its token in the
`X-Bot-Check` header. A request with no token, or one the provider
doesn't pass, is refused with `bot_check_failed` before the action runs.

A route that needs no check leaves `bot_check:` out. Every public route
already has a rate limit, which slows a script but doesn't stop one.

## Related

- [Bot protection](../language/16-built-in-services.md#bot-protection)
- [How a package checks a token](../language/16-built-in-services.md#how-a-package-checks-a-token)
- [Bot checks in tests](../language/13-testing.md#bot-checks)
