# `type.redeem_context`

Code outside an action redeems an invitation with `<Entity>.redeem`.

## Why Jadpo refuses it

`<Entity>.redeem(token)` uses an invitation once, for the person signed
in who holds its token, and the membership it lets in is created in the
same action from what it gives back. A function, a query, a test and a
schedule's code have no one signed in to join, and can't create the
membership, so only an action calls it.

## What it looks like

```jadpo check project=e-redeem-context expect=type.redeem_context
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

test "a code joins a team" {
    var invitation: TeamInvitation = attempt TeamInvitation.redeem("K7PQ2M9XRT")
    assert invitation.role == TeamRole.player
}
```

```text output
error: A test can't call `TeamInvitation.redeem`
 --> main.jadpo:87:46
   |
87 |     var invitation: TeamInvitation = attempt TeamInvitation.redeem("K7PQ2M9XRT")
   |                                              ^^^^^^^^^^^^^^^^^^^^^ outside an action
  reason: `TeamInvitation.redeem` uses an invitation once, for the person signed in who holds its token, and the membership it lets in is created in the same action, so only an action calls it, never a function, a query, a test or a schedule's code.
  next: Call `TeamInvitation.redeem` in an action that creates the membership, and call that action from here (agent)
  rule: type.redeem_context
  help: https://jadpo.dev/docs/errors/type.redeem_context

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself: the redeem moves into an action.

## How to fix it

**If a test or a function redeems the invitation**, redeem it in the
action that creates the membership, and call that action:

```jadpo fragment
action join_team(
    code: InvitationCode,
    joiner: Principal.user
) fails TeamInvitationNotFound -> TeamMembership {
    var invitation: TeamInvitation = attempt TeamInvitation.redeem(code)
    return TeamMembership.create {
        set: {
            team_id: invitation.team_id
            user_id: joiner.id
            role: invitation.role
        }
    }
}
```

```jadpo check project=e-redeem-context-fix hidden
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

type InvitationCode = Text {
    max_length: 43
}

/// Joins the team an invitation is for, with its role.
action join_team(
    code: InvitationCode,
    joiner: Principal.user
) fails TeamInvitationNotFound -> TeamMembership {
    var invitation: TeamInvitation = attempt TeamInvitation.redeem(code)
    return TeamMembership.create {
        set: {
            team_id: invitation.team_id
            user_id: joiner.id
            role: invitation.role
        }
    }
}
```

A test or a route now calls `join_team`, which joins the caller to the
invitation's team.

## Related

- [Joining by an invitation](../language/09-policy.md#joining-by-an-invitation)
- [Calls with no caller](../language/13-testing.md#calls-with-no-caller)
