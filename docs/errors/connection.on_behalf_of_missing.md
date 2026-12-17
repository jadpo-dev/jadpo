# `connection.on_behalf_of_missing`

A call through a connection whose credential is an OAuth grant doesn't say whose grant it uses with `on_behalf_of:`.

## Why Jadpo refuses it

A connection whose credential is an OAuth grant holds one grant for each
record of its owner entity that connected, and acts at the provider with
one of them at a time. Nothing else can say which: a schedule or a
subscriber runs with no caller, and an action may act for an organisation,
or for a user other than the one who called it. So every call names the
record whose grant it uses, `on_behalf_of:`, an `id` of the owner's entity.

## What it looks like

```jadpo check project=e-on-behalf-of-missing file=config.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-on-behalf-of-missing file=domains/accounts/entities/user.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/provider.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-on-behalf-of-missing file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing file=app.jadpo migrate=initial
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

The `accounts` domain adds an event to a user's calendar without saying
whose.

domains/accounts/actions/add_event.jadpo:

```jadpo check project=e-on-behalf-of-missing file=domains/accounts/actions/add_event.jadpo expect=connection.on_behalf_of_missing
use app { calendar }
use shared/providers/google_calendar

/// Adds an event to a user's calendar.
action add_event(event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {
    return calendar.events.insert(event)
}
```

```text output
error: `calendar.events.insert` doesn't say whose grant it uses
 --> domains/accounts/actions/add_event.jadpo:6:12
  |
6 |     return calendar.events.insert(event)
  |            ^^^^^^^^^^^^^^^^^^^^^^ no `on_behalf_of:`
  reason: `calendar` acts at the provider with one owner's grant at a time, and nothing else says which: not the caller, since a schedule or a subscriber has none, and an action may act for someone other than who called it.
  next: Name the `User` whose grant the call uses: `calendar.events.insert(..., on_behalf_of: <User.id>)` (agent)
  rule: connection.on_behalf_of_missing
  help: https://jadpo.dev/docs/errors/connection.on_behalf_of_missing

check failed: 1 error, 11 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself: the call has one owner whose grant it uses, which the
action already knows or is given.

## How to fix it

**If the call acts for the signed-in user**, take the caller and pass
their `id`:

```jadpo fragment
action add_event(me: Principal.user, event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {
    return calendar.events.insert(event, on_behalf_of: me.id)
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=domains/accounts/actions/add_event.jadpo hidden
use app { calendar }
use shared/providers/google_calendar

/// Adds an event to the signed-in user's calendar.
action add_event(me: Principal.user, event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {
    return calendar.events.insert(event, on_behalf_of: me.id)
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=config.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-1 file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=domains/accounts/entities/user.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/provider.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-on-behalf-of-missing-fix-1 file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-1 file=app.jadpo hidden migrate=initial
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

The event then goes into the signed-in user's own calendar, through the
grant they connected.

**If it acts for someone else**, such as a booking's organiser, pass that
record's `id` instead:

```jadpo fragment
    return calendar.events.insert(event, on_behalf_of: booking.organiser_id)
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=domains/accounts/actions/add_event.jadpo hidden
use app { calendar }
use accounts/entities { Booking }
use shared/providers/google_calendar

/// Adds an event to a booking organiser's calendar.
action add_event(booking: Booking, event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {
    return calendar.events.insert(event, on_behalf_of: booking.organiser_id)
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=config.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-2 file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=domains/accounts/entities/user.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/provider.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/types/upcoming.jadpo hidden
/// The user's next events.
public type Upcoming = Object {
    summary: Text
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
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

```jadpo check project=e-on-behalf-of-missing-fix-2 file=domains/accounts/entities/booking.jadpo hidden
use accounts/entities { User }

entity Booking {
    id: Uuid
    organiser_id: User.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        create: [Access.system]
        read: [organiser_id]
    }
}
```

```jadpo check project=e-on-behalf-of-missing-fix-2 file=app.jadpo hidden migrate=initial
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

The call then uses the organiser's grant, whoever called the action, which
a schedule or a subscriber can do too.

## Related

- [OAuth grants](../language/11-integrations.md#oauth-grants)
- [Calling with a grant](../language/11-integrations.md#calling-with-a-grant)
- [`connection.scope_not_requested`](connection.scope_not_requested.md)
