# `policy.invitation_store_unsupported`

An entity with `invitation:` is kept in D1 or Redis, where redeeming it and creating the membership it lets in can't run in one transaction.

## Why Jadpo refuses it

Redeeming an invitation deletes it and gives it back, and the membership
it lets in is created from what it gave back, its tenant and its role, in
the same action. On PostgreSQL both run in the action's transaction. D1
has no interactive transaction: an action's writes go as one batch at its
end, so no write can use what an earlier one gave back. An entity kept in
Redis has no transaction with the database the membership is in.

## What it looks like

`app.jadpo` keeps the app's records in D1:

```jadpo check project=e-invitation-store file=app.jadpo
use team/entities { User }

application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}

principal {
    user: {
        subject: User.handle
    }
}
```

```jadpo check project=e-invitation-store file=policy.jadpo hidden
use team/entities { Team }

policy {
    tenant: Team
}
```

```jadpo check project=e-invitation-store file=domains/team/types/handle.jadpo hidden
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-invitation-store file=domains/team/types/team_role.jadpo hidden
/// What someone may do in a team.
type TeamRole = Enum {
    lead
    player
}
```

```jadpo check project=e-invitation-store file=domains/team/entities/user.jadpo hidden
use team/types { Handle }

/// Someone who signs in.
entity User {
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

```jadpo check project=e-invitation-store file=domains/team/entities/team.jadpo hidden
use team/types { TeamRole }

/// A team: the tenant.
entity Team {
    id: Uuid

    policy: {
        read: [TeamRole.lead, TeamRole.player]
    }
}
```

```jadpo check project=e-invitation-store file=domains/team/entities/team_membership.jadpo hidden
use team/entities { Team, User }
use team/types { TeamRole }

/// Someone's role in a team.
entity TeamMembership {
    id: Uuid
    team_id: Team.id {
        on_delete: OnDelete.cascade
    }
    user_id: User.id {
        on_delete: OnDelete.cascade
    }
    role: TeamRole

    membership: {
        scope: team_id
        member: user_id
        role: role
    }

    policy: {
        create: [TeamRole.lead, user_id]
        read: [TeamRole.lead, user_id]
    }
}
```

domains/team/entities/team_invitation.jadpo:

```jadpo check project=e-invitation-store file=domains/team/entities/team_invitation.jadpo expect=policy.invitation_store_unsupported
use team/entities { Team }
use team/types { TeamRole }

/// An invitation to join a team with a role.
entity TeamInvitation {
    id: Uuid
    team_id: Team.id {
        on_delete: OnDelete.cascade
    }
    token: Hash {
        unique: true
    }
    role: TeamRole
    expires_at: Instant

    invitation: {
        scope: team_id
        token: token
        role: role
        expires: expires_at
    }

    policy: {
        create: [TeamRole.lead]
    }
}
```

```text output
error: No migration creates these entities' tables yet
 --> domains/team/entities/team.jadpo:4:8
  |
4 | entity Team {
  |        ^^^^ no table yet
  reason: `jadpo check` compares the database schema the entities ask for with the migrations in `database/migrations/`, and there are none: new entity `Team`, new entity `TeamInvitation`, new entity `TeamMembership`, new entity `User`, new system table for circuit breakers, and 6 more.
  next: Run `jadpo migrate new initial` (agent)
  rule: migration.out_of_date
  help: https://jadpo.dev/docs/errors/migration.out_of_date

error: `TeamInvitation` is an invitation kept in D1
 --> domains/team/entities/team_invitation.jadpo:16:5
   |
16 |     invitation: {
   |     ^^^^^^^^^^ kept in D1
  reason: Redeeming an invitation deletes it and gives it back, and the membership it lets in is created from what it gave back, in the same transaction. D1 runs an action's writes as one batch sent at its end, so no write can use what an earlier one gave back.
  next: Keep `TeamInvitation` in a PostgreSQL store (agent)
  rule: policy.invitation_store_unsupported
  help: https://jadpo.dev/docs/errors/policy.invitation_store_unsupported

check failed: 2 errors, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the invitation is kept in D1 or Redis**, keep it, and the memberships
it lets in, in a PostgreSQL store:

```jadpo fragment
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}
```

```jadpo check project=e-invitation-store-fix file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}
```

```jadpo check project=e-invitation-store-fix file=config.jadpo hidden
config {
    database_url: PostgresUrl
}
```

`TeamInvitation` is now redeemed in the same transaction as the
membership it lets in.

## Related

- [Joining by an invitation](../language/09-policy.md#joining-by-an-invitation)
- [Actions on D1](../language/05-data.md#actions-on-d1)
