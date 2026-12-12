# `api.origin_cookie_only`

An API lists an origin on another site, but its only way in for people is the browser session, whose cookie a browser never sends there.

## Why Jadpo refuses it

The browser session's cookie is `SameSite=Strict`, so a browser sends it
only on a request from the same site as the API
([Calls from another origin](../language/07-http.md#calls-from-another-origin)).
An origin written as text, such as a desktop app's `tauri://localhost`, is
never `http` or `https`, so it is always on another site. A person using
it can't sign in by browser session, and the API accepts no API token or
external token, so the app can call only the routes anyone may call.
Whether that is all it needs is a judgement call, so Jadpo reports it and
lets you decline it with a reason.

## What it looks like

authentication.jadpo:

```jadpo check project=e-api-origin-cookie-only file=authentication.jadpo
authentication {
    browser_session: {
        cookie: "session"
    }
}
```

domains/members/entities/member.jadpo:

```jadpo check project=e-api-origin-cookie-only file=domains/members/entities/member.jadpo migrate=initial
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }
}
```

app.jadpo:

```jadpo check project=e-api-origin-cookie-only file=app.jadpo expect=api.origin_cookie_only
use members/entities { Member }

application {
    apis: {
        main: {
            prefix: /
            allowed_origins: ["tauri://localhost"]
        }
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```text output
error: A page at `tauri://localhost` can't sign in to API `main`
 --> app.jadpo:7:31
  |
7 |             allowed_origins: ["tauri://localhost"]
  |                               ^^^^^^^^^^^^^^^^^^^ on another site
  reason: `tauri://localhost` is on another site than the API, so a browser never sends it the session's cookie, which is `SameSite=Strict`, and API `main` accepts no other way in for people. It can call only the routes anyone may call.
  next: Accept `AuthenticationMethod.api_token` on API `main`, which the page signs in with, or write `decline api.origin_cookie_only: "<why>"` above it if this is deliberate (agent)
  rule: api.origin_cookie_only
  help: https://jadpo.dev/docs/errors/api.origin_cookie_only

error: No migration creates these entities' tables yet
 --> domains/members/entities/member.jadpo:1:8
  |
1 | entity Member {
  |        ^^^^^^ no table yet
  reason: `jadpo check` compares the database schema the entities ask for with the migrations in `database/migrations/`, and there are none: new entity `Member`, new system table for circuit breakers, new system table for deliveries, new system table for handled deliveries, new system table for housekeeping, and 4 more.
  next: Run `jadpo migrate new initial` (agent)
  rule: migration.out_of_date
  help: https://jadpo.dev/docs/errors/migration.out_of_date

check failed: 2 errors, 3 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If people use the app at that origin**, let them sign in with an API
token. Declare it in `authentication.jadpo`:

```jadpo check project=e-api-origin-cookie-only-fix file=authentication.jadpo
authentication {
    browser_session: {
        cookie: "session"
    }
    api_token: {}
}
```

```jadpo check project=e-api-origin-cookie-only-fix file=app.jadpo hidden
use members/entities { Member }

application {
    apis: {
        main: {
            prefix: /
            allowed_origins: ["tauri://localhost"]
        }
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```jadpo check project=e-api-origin-cookie-only-fix file=domains/members/entities/member.jadpo hidden migrate=initial
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }
}
```

The API has no `authentication:` line, so it accepts every way the
application declares. The app signs a person in by an action that issues
the token, and sends it as `Authorization: Bearer`
([API tokens](../language/08-identity.md#api-tokens)).

**If the app calls only routes anyone may call**, decline it with the
reason, above `allowed_origins:`:

```jadpo check project=e-api-origin-cookie-only-decline file=app.jadpo
use members/entities { Member }

application {
    apis: {
        main: {
            prefix: /
            decline api.origin_cookie_only: "The desktop app shows the public timetable and never signs in."
            allowed_origins: ["tauri://localhost"]
        }
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```jadpo check project=e-api-origin-cookie-only-decline file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "session"
    }
}
```

```jadpo check project=e-api-origin-cookie-only-decline file=domains/members/entities/member.jadpo hidden migrate=initial
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }
}
```

## Related

- [Calls from another origin](../language/07-http.md#calls-from-another-origin)
- [`browser_session`](../language/08-identity.md#browser_session)
- [Ways to sign in](../language/08-identity.md#ways-to-sign-in)
