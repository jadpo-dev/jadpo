# `policy.invitation_invalid`

An `invitation:` leaves out one of its four fields, or names one that isn't what it needs: its tenancy reference, a unique `Hash`, a membership's role or an `Instant`.

## Why Jadpo refuses it

An invitation lets someone who belongs to no tenant join one, and what
it names keeps that safe:

- `scope:` is its tenancy reference, so it joins the tenant it belongs
  to.
- `token:` is a `Hash` field, `unique: true`. Only the digest of the
  link's token or code is kept, and redeeming finds exactly one
  invitation before anyone knows its tenant.
- `role:` is typed with the role enum of the membership held in that
  tenant, so the person joins with the role the invitation names.
- `expires:` is an `Instant` that is never `none`, so every invitation
  stops working.

An invitation's entity also has no `lifecycle:`, record cache or
history, because redeeming it deletes it for good. Its not-found failure
has no fields, because a wrong token names no record.

## What it looks like

Here the token's field isn't `unique: true`:

```jadpo check project=e-invitation-invalid expect=policy.invitation_invalid
type Handle = Text {
    max_length: 40
}

principal {
    user: {
        subject: User.handle
    }
}

policy {
    tenant: Team
}

type TeamRole = Enum {
    lead
    player
}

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

entity Team {
    id: Uuid

    policy: {
        read: [TeamRole.lead, TeamRole.player]
    }
}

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

entity TeamInvitation {
    id: Uuid
    team_id: Team.id {
        on_delete: OnDelete.cascade
    }
    token: Hash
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
error: `token: token` isn't `unique: true`
 --> main.jadpo:74:9
   |
74 |         token: token
   |         ^^^^^ not unique
  reason: Redeeming finds one invitation by its token's digest before anyone knows its tenant, so the digest is unique across the whole application.
  next: Add `unique: true` to `TeamInvitation.token` (agent)
  rule: policy.invitation_invalid
  help: https://jadpo.dev/docs/errors/policy.invitation_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the token's field isn't `unique: true`**, make it unique, so redeeming finds one invitation:

```jadpo fragment
    token: Hash {
        unique: true
    }
```

```jadpo check project=e-invitation-invalid-fix hidden
type Handle = Text {
    max_length: 40
}

principal {
    user: {
        subject: User.handle
    }
}

policy {
    tenant: Team
}

type TeamRole = Enum {
    lead
    player
}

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

entity Team {
    id: Uuid

    policy: {
        read: [TeamRole.lead, TeamRole.player]
    }
}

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

The invitation now names a unique `Hash`, and `TeamInvitation.redeem`
finds the one whose digest is its token's.

## Related

- [Joining by an invitation](../language/09-policy.md#joining-by-an-invitation)
- [A membership role](../language/09-policy.md#a-membership-role)
