# `connection.scope_not_requested`

A call through a connection whose credential is an OAuth grant reaches an operation whose scope the connection's `scopes:` doesn't ask for.

## Why Jadpo refuses it

A connection whose credential is an OAuth grant acts at the provider with
each owner's consent, and an owner consents to the scopes its `scopes:`
lists, which the consent page asks for. Each operation of the provider's
package names the scope it needs, `scope:`. A call to an operation outside
those scopes would be refused by the provider with every grant the
connection holds, so `jadpo check` says so where the call is written.

Jadpo won't add the scope for you. A new scope asks every owner for more
than they agreed to, the next time each connects, so it is your decision.

## What it looks like

```jadpo check project=e-scope-not-requested file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-bookings.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://bookings.example"
    }
}
```

```jadpo check project=e-scope-not-requested file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-scope-not-requested file=domains/accounts/entities/user.jadpo hidden
entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/provider.jadpo hidden
/// Google Calendar's API, which each user connects their own calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-scope-not-requested file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "https://www.googleapis.com/auth/calendar.events"
        source: PackageSource.written
    }
    upcoming: {
        method: HttpMethod.get
        path: "/calendar/v3/calendars/primary/events"
        output: Upcoming
        changes: false
        scope: "https://www.googleapis.com/auth/calendar.readonly"
        source: PackageSource.written
    }
}
```

```jadpo check project=e-scope-not-requested file=app.jadpo migrate=initial
use accounts/entities { User }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: User
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["https://www.googleapis.com/auth/calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

The `accounts` domain reads the user's next events, which need the
`calendar.readonly` scope the connection doesn't ask for.

domains/accounts/actions/next_events.jadpo:

```jadpo check project=e-scope-not-requested file=domains/accounts/actions/next_events.jadpo expect=connection.scope_not_requested
use app { calendar }
use shared/providers/google_calendar

/// The signed-in user's next events.
action next_events(me: Principal.user) -> GoogleCalendar.Upcoming {
    return calendar.events.upcoming(on_behalf_of: me.id)
}
```

```text output
error: `calendar.events.upcoming` needs the scope `https://www.googleapis.com/auth/calendar.readonly`, which `calendar` doesn't ask for
 --> domains/accounts/actions/next_events.jadpo:6:12
  |
6 |     return calendar.events.upcoming(on_behalf_of: me.id)
  |            ^^^^^^^^^^^^^^^^^^^^^^^^ needs `https://www.googleapis.com/auth/calendar.readonly`
  reason: An owner's grant allows only the scopes they consented to, which are the connection's `scopes:`, `https://www.googleapis.com/auth/calendar.events`; the provider would refuse this call with every grant `calendar` holds.
  next: Add `"https://www.googleapis.com/auth/calendar.readonly"` to `calendar`'s `scopes:` in `app.jadpo`, which asks every owner for it when they next connect, or call an operation those scopes allow (human)
  rule: connection.scope_not_requested
  help: https://jadpo.dev/docs/errors/connection.scope_not_requested

check failed: 1 error, 11 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides what every user is asked to allow when they connect.

## How to fix it

**If the app should read users' calendars**, add the scope to the
connection's `scopes:` in `app.jadpo`:

```jadpo fragment
                scopes: [
                    "https://www.googleapis.com/auth/calendar.events",
                    "https://www.googleapis.com/auth/calendar.readonly"
                ]
```

```jadpo check project=e-scope-not-requested-fix-1 file=app.jadpo hidden
use accounts/entities { User }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: User
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: [
                    "https://www.googleapis.com/auth/calendar.events",
                    "https://www.googleapis.com/auth/calendar.readonly"
                ]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-bookings.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://bookings.example"
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=domains/accounts/entities/user.jadpo hidden
entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/provider.jadpo hidden
/// Google Calendar's API, which each user connects their own calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "https://www.googleapis.com/auth/calendar.events"
        source: PackageSource.written
    }
    upcoming: {
        method: HttpMethod.get
        path: "/calendar/v3/calendars/primary/events"
        output: Upcoming
        changes: false
        scope: "https://www.googleapis.com/auth/calendar.readonly"
        source: PackageSource.written
    }
}
```

```jadpo check project=e-scope-not-requested-fix-1 file=domains/accounts/actions/next_events.jadpo hidden migrate=initial
use app { calendar }
use shared/providers/google_calendar

/// The signed-in user's next events.
action next_events(me: Principal.user) -> GoogleCalendar.Upcoming {
    return calendar.events.upcoming(on_behalf_of: me.id)
}
```

The consent page then asks each user for it too. A user who connected
before has a grant without it until they connect again.

**If it shouldn't**, leave the call out of `next_events`, and call only
the operations the connection's scopes already allow, as adding an event
does:

```jadpo fragment
    return calendar.events.insert(event, on_behalf_of: me.id)
```

```jadpo check project=e-scope-not-requested-fix-2 file=domains/accounts/actions/add_event.jadpo hidden
use app { calendar }
use shared/providers/google_calendar

/// Adds an event to the signed-in user's calendar.
action add_event(me: Principal.user, event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {
    return calendar.events.insert(event, on_behalf_of: me.id)
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-bookings.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://bookings.example"
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=domains/accounts/entities/user.jadpo hidden
entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/provider.jadpo hidden
/// Google Calendar's API, which each user connects their own calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "https://www.googleapis.com/auth/calendar.events"
        source: PackageSource.written
    }
    upcoming: {
        method: HttpMethod.get
        path: "/calendar/v3/calendars/primary/events"
        output: Upcoming
        changes: false
        scope: "https://www.googleapis.com/auth/calendar.readonly"
        source: PackageSource.written
    }
}
```

```jadpo check project=e-scope-not-requested-fix-2 file=app.jadpo hidden migrate=initial
use accounts/entities { User }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: User
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["https://www.googleapis.com/auth/calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

The app then asks no user for more than adding events to their calendar.

## Related

- [OAuth grants](../language/11-integrations.md#oauth-grants)
- [Calling with a grant](../language/11-integrations.md#calling-with-a-grant)
- [`connection.on_behalf_of_missing`](connection.on_behalf_of_missing.md)
