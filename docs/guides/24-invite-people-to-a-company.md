# Invite people to a company
<!-- topic: guide-invite-people-to-a-company -->

By the end of this guide a company's owner will be able to invite people to it, with a
link to click or a short code to type. The person invited signs in, uses it once, and joins
with the role the owner chose. An invitation expires, and nobody can use one to choose their
own role or company.

You start from the app in [Keep customers' data apart](21-keep-customers-data-apart.md), with
an action called `register` that stores a new `Member` and `show_company`, which shows a company
to the people in it. Everything else this page uses is shown, starting with the files of that
app it builds on.

```jadpo check project=guide-invitations file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "work_session"
    }
}
```

```jadpo check project=guide-invitations file=domains/work/types/company_card.jadpo hidden
use work/entities { Company }

/// A company as its people see it.
type CompanyCard = Output {
    pick: [Company.id, Company.name]
}
```

```jadpo check project=guide-invitations file=domains/work/types/seat.jadpo hidden
use work/entities { CompanyMembership }

/// Someone's place in a company.
type Seat = Output {
    pick: [CompanyMembership.id, CompanyMembership.company_id, CompanyMembership.role]
}
```

```jadpo check project=guide-invitations file=domains/work/failures/handle_taken.jadpo hidden
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=guide-invitations file=domains/work/actions/register.jadpo hidden
use work/entities { Member }
use work/types { Handle }
use work/failures { HandleTaken }

/// Signs a new member up; anyone may.
action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
```

```jadpo check project=guide-invitations file=domains/work/actions/show_company.jadpo hidden
use work/entities { Company, CompanyNotFound }
use work/types { CompanyCard }

/// A company, to the people in it.
action show_company(company_id: Company.id) fails CompanyNotFound -> CompanyCard {
    var company: Company = attempt Company.get(company_id)
    return CompanyCard {
        id: company.id
        name: company.name
    }
}
```

## Start from a company and its people

These are the files [Keep customers' data apart](21-keep-customers-data-apart.md) writes.
`Company` is the tenant, a membership gives a member a role in one, and founding a company
makes its founder the owner.

`app.jadpo`:

```jadpo check project=guide-invitations file=app.jadpo
use work/entities { Member }

application {}

principal {
    user: {
        subject: Member.handle
    }
}
```

`policy.jadpo`:

```jadpo check project=guide-invitations file=policy.jadpo
use work/entities { Company }
use work

policy {
    tenant: Company
    actions: {
        work.found_company: [Access.authenticated]
    }
}
```

`domains/work/types/handle.jadpo`:

```jadpo check project=guide-invitations file=domains/work/types/handle.jadpo
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

`domains/work/types/label.jadpo`:

```jadpo check project=guide-invitations file=domains/work/types/label.jadpo
type Label = Text {
    min_length: 1
    max_length: 80
}
```

`domains/work/types/company_role.jadpo`:

```jadpo check project=guide-invitations file=domains/work/types/company_role.jadpo
/// What someone may do in a company.
type CompanyRole = Enum {
    owner
    member
}
```

`domains/work/entities/member.jadpo`:

```jadpo check project=guide-invitations file=domains/work/entities/member.jadpo
use work/types { Handle }

/// Someone who signs in.
entity Member {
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

`domains/work/entities/company.jadpo`:

```jadpo check project=guide-invitations file=domains/work/entities/company.jadpo
use work/types { CompanyRole, Label }

/// A customer: the tenant every other record belongs to.
entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [CompanyRole.owner, CompanyRole.member]
    }
}
```

`domains/work/entities/company_membership.jadpo`:

```jadpo check project=guide-invitations file=domains/work/entities/company_membership.jadpo
use work/entities { Company, Member }
use work/types { CompanyRole }

/// Someone's role in a company.
entity CompanyMembership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    role: CompanyRole

    membership: {
        scope: company_id
        member: member_id
        role: role
    }

    policy: {
        create: [CompanyRole.owner, member_id]
        read: [CompanyRole.owner, member_id]
        delete: [CompanyRole.owner, member_id]
    }
}
```

`domains/work/actions/found_company.jadpo`:

```jadpo check project=guide-invitations file=domains/work/actions/found_company.jadpo
use work/entities { Company, CompanyMembership }
use work/types { CompanyRole, Label }

/// Starts a company with its founder as its owner.
action found_company(name: Label, founder: Principal.user) -> Company {
    var company: Company = Company.create {
        set: {
            name: name
        }
    }
    var owner: CompanyMembership = CompanyMembership.create {
        set: {
            company_id: company.id
            member_id: founder.id
            role: CompanyRole.owner
        }
    }
    assert owner.role == CompanyRole.owner
    return company
}
```

## Store the invitation

An invitation is a record of its company.

`domains/work/entities/company_invitation.jadpo`:

```jadpo check project=guide-invitations file=domains/work/entities/company_invitation.jadpo
use work/entities { Company }
use work/types { CompanyRole }

/// An invitation to join a company with a role.
entity CompanyInvitation {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    token: Hash {
        unique: true
    }
    role: CompanyRole
    expires_at: Instant

    invitation: {
        scope: company_id
        token: token
        role: role
        expires: expires_at
    }

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner]
        delete: [CompanyRole.owner]
    }
}
```

| Line | What it does |
|---|---|
| `company_id: Company.id {` | Says which company it's for. |
| `token: Hash {` | Holds a digest of the link's token or the code, which must be unique. The token itself is never stored, so a copy of the database lets no one join. |
| `role: CompanyRole` | Is the role it gives. |
| `expires_at: Instant` | Is when it stops working. |
| `invitation: {` | Tells Jadpo this entity holds invitations, and the four lines in it say which field is which. |
| `create: [CompanyRole.owner]` | Lets only the company's owners make invitations. The lines after it do the same for reading and deleting them. |

`jadpo check` refuses an `invitation:` whose `token` isn't a `Hash` that is `unique: true`, whose
`role` isn't the role a membership of that company holds, or whose `expires` isn't an
`Instant` ([`policy.invitation_invalid`](../errors/policy.invitation_invalid.md)). Keep
invitations in PostgreSQL: on D1 it is
[`policy.invitation_store_unsupported`](../errors/policy.invitation_store_unsupported.md).

## Make a link or a code

The owner picks how the invitation travels.

`domains/work/types/invite_by.jadpo`:

```jadpo check project=guide-invitations file=domains/work/types/invite_by.jadpo
/// How an invitation travels: a link to click, or a code to type.
type InviteBy = Enum {
    link
    code
}
```

`domains/work/types/invitation_secret.jadpo`:

```jadpo check project=guide-invitations file=domains/work/types/invitation_secret.jadpo
/// What an invitation's link carries, or the code someone types.
type InvitationSecret = Text {}
```

Two invitations can't share a digest, so a code made twice is a conflict the action maps to a
failure of its own. With ten characters it is very unlikely.

`domains/work/failures/invitation_code_taken.jadpo`:

```jadpo check project=guide-invitations file=domains/work/failures/invitation_code_taken.jadpo
type InvitationCodeTaken = Failure {
    kind: FailureKind.conflict
    message: "That code was just made for another invitation. Make the invitation again."
}
```

`domains/work/actions/invite.jadpo`:

```jadpo check project=guide-invitations file=domains/work/actions/invite.jadpo
use work/entities { Company, CompanyInvitation, CompanyNotFound }
use work/types { CompanyRole, InvitationSecret, InviteBy }
use work/failures { InvitationCodeTaken }

/// What an owner makes an invitation with.
type NewInvitation = Input {
    role: CompanyRole
    by: InviteBy
}

/// What the owner passes on, shown this once: a link's token, or a code.
type InvitationMade = Output {
    secret: InvitationSecret
    expires_at: CompanyInvitation.expires_at
}

/// Makes an invitation to a company, as a link or a code; only its owners
/// may.
action invite(
    company_id: Company.id,
    input: NewInvitation
) fails CompanyNotFound, InvitationCodeTaken -> InvitationMade {
    var secret: InvitationSecret = match input.by {
        InviteBy.link -> InvitationSecret(random.token())
        InviteBy.code -> InvitationSecret(random.code(10))
    }
    var invitation: CompanyInvitation = attempt CompanyInvitation.create {
        set: {
            company_id: company_id
            token: Hash(hash.sha256(secret))
            role: input.role
            expires_at: clock.now + 7d
        }
        conflict: {
            CompanyInvitation.token: InvitationCodeTaken
        }
    }
    return InvitationMade {
        secret: secret
        expires_at: invitation.expires_at
    }
}
```

| Line | What it does |
|---|---|
| `var secret: InvitationSecret = match input.by {` | Makes the secret, by the way the owner chose. |
| `InviteBy.link -> InvitationSecret(random.token())` | Gives a link 43 characters nobody could guess. |
| `InviteBy.code -> InvitationSecret(random.code(10))` | Gives a code ten characters a person can read out and type, leaving out letters that look like digits. |
| `token: Hash(hash.sha256(secret))` | Keeps only the secret's digest. |
| `expires_at: clock.now + 7d` | Makes the invitation expire in seven days. |
| `CompanyInvitation.token: InvitationCodeTaken` | Fails with `InvitationCodeTaken` when another invitation already has that code. |
| `secret: secret` | Sends the secret back, this once. |

## Join with it

The person invited sends the secret back, and `redeem` turns it into the invitation.

`domains/work/actions/join_company.jadpo`:

```jadpo check project=guide-invitations file=domains/work/actions/join_company.jadpo
use work/entities { CompanyInvitation, CompanyInvitationNotFound, CompanyMembership }
use work/types { InvitationSecret, Seat }

/// The link's token or the code someone was given.
type RedeemInvitation = Input {
    secret: InvitationSecret
}

/// Joins the company an invitation is for, with its role.
action join_company(
    input: RedeemInvitation,
    joiner: Principal.user
) fails CompanyInvitationNotFound -> Seat {
    var invitation: CompanyInvitation = attempt CompanyInvitation.redeem(input.secret)
    var seat: CompanyMembership = CompanyMembership.create {
        set: {
            company_id: invitation.company_id
            member_id: joiner.id
            role: invitation.role
        }
    }
    return Seat {
        id: seat.id
        company_id: seat.company_id
        role: seat.role
    }
}
```

| Line | What it does |
|---|---|
| `var invitation: CompanyInvitation = attempt CompanyInvitation.redeem(input.secret)` | Finds the invitation with that secret's digest, if it hasn't expired, deletes it and gives it back, all in one statement. |
| `company_id: invitation.company_id` | Joins the company the invitation is for. |
| `member_id: joiner.id` | Makes the caller the member. |
| `role: invitation.role` | Gives the role the owner chose. |

A wrong secret, one used already and one past its expiry all fail with the same
`CompanyInvitationNotFound`, so a failed try tells nobody anything about any company.

The membership is allowed because everything in it comes from the invitation. Set the
company or the role from anything else, such as the request's input, and the create is
refused with `403 not_permitted`, as any membership made by someone who doesn't belong is.

`redeem` works only in an action, and only for someone signed in
([`type.redeem_context`](../errors/type.redeem_context.md)). Someone new signs up first, then
follows the link.

`domains/work/routes/companies.jadpo`:

```jadpo check project=guide-invitations file=domains/work/routes/companies.jadpo
use work/entities { Company }
use work/types { CompanyCard, Seat }
use work/actions {
    InvitationMade,
    NewInvitation,
    RedeemInvitation,
    invite,
    join_company,
    show_company
}

/// Companies, and invitations to join them.
routes Companies {
    prefix: /companies

    /// A company, to the people in it.
    GET /{company_id: Company.id} {
        output: CompanyCard
        run: show_company(company_id)
    }

    /// Makes an invitation to a company; only its owners may.
    POST /{company_id: Company.id}/invitations {
        input: NewInvitation
        output: InvitationMade
        status: SuccessStatus.created
        run: invite(company_id, input)
    }

    /// Joins the company an invitation is for.
    POST /join {
        input: RedeemInvitation
        output: Seat
        status: SuccessStatus.created
        run: join_company(input, current_principal.user)
    }
}
```

## Test it

Each test makes requests as each person, so policy decides every answer.

`domains/work/routes/companies.test.jadpo`:

```jadpo check project=guide-invitations file=domains/work/routes/companies.test.jadpo
use work/entities { Company, Member }
use work/types { CompanyRole, InviteBy }
use work/actions {
    InvitationMade,
    NewInvitation,
    RedeemInvitation,
    found_company,
    invite,
    register
}

test "the holder of a link joins as a member" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var made: InvitationMade = attempt invite(
        northwind.id,
        NewInvitation {
            role: CompanyRole.member
            by: InviteBy.link
        }
    )
    var outside: Response = request {
        method: HttpMethod.get
        path: "/companies/{company_id}"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(bob)
    }
    assert outside.status == 404
    var joined: Response = request {
        method: HttpMethod.post
        path: "/companies/join"
        as: Principal.user(bob)
        input: RedeemInvitation {
            secret: made.secret
        }
    }
    assert joined.status == 201
    var inside: Response = request {
        method: HttpMethod.get
        path: "/companies/{company_id}"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(bob)
    }
    assert inside.status == 200
    var onward: Response = request {
        method: HttpMethod.post
        path: "/companies/{company_id}/invitations"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(bob)
        input: NewInvitation {
            role: CompanyRole.owner
            by: InviteBy.link
        }
    }
    assert onward.status == 403
}

test "an invitation is used once" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var eve: Member = attempt register("eve")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var made: InvitationMade = attempt invite(
        northwind.id,
        NewInvitation {
            role: CompanyRole.member
            by: InviteBy.code
        }
    )
    var first: Response = request {
        method: HttpMethod.post
        path: "/companies/join"
        as: Principal.user(bob)
        input: RedeemInvitation {
            secret: made.secret
        }
    }
    assert first.status == 201
    var again: Response = request {
        method: HttpMethod.post
        path: "/companies/join"
        as: Principal.user(eve)
        input: RedeemInvitation {
            secret: made.secret
        }
    }
    assert again.status == 404
    assert again.code == "company_invitation_not_found"
}

test "an expired invitation joins no one" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var made: InvitationMade = attempt invite(
        northwind.id,
        NewInvitation {
            role: CompanyRole.member
            by: InviteBy.link
        }
    )
    clock.advance(8d)
    var late: Response = request {
        method: HttpMethod.post
        path: "/companies/join"
        as: Principal.user(bob)
        input: RedeemInvitation {
            secret: made.secret
        }
    }
    assert late.status == 404
    assert late.code == "company_invitation_not_found"
}

test "an invitation joins only its own company" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var eve: Member = attempt register("eve")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var contoso: Company = found_company("Contoso", Principal.user(eve))
    var forged: Response = request {
        method: HttpMethod.post
        path: "/companies/{company_id}/invitations"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(eve)
        input: NewInvitation {
            role: CompanyRole.owner
            by: InviteBy.link
        }
    }
    assert forged.status == 403
    assert forged.code == "not_permitted"
    var made: InvitationMade = attempt invite(
        contoso.id,
        NewInvitation {
            role: CompanyRole.member
            by: InviteBy.link
        }
    )
    var joined: Response = request {
        method: HttpMethod.post
        path: "/companies/join"
        as: Principal.user(bob)
        input: RedeemInvitation {
            secret: made.secret
        }
    }
    assert joined.status == 201
    var other: Response = request {
        method: HttpMethod.get
        path: "/companies/{company_id}"
        params: {
            company_id: northwind.id
        }
        as: Principal.user(bob)
    }
    assert other.status == 404
}
```

```sh
jadpo test
```

```text
tested: 13 passed, 4 route tests, 9 generated tests
```

- **The holder joins with the role the owner chose.** Bob can't see Northwind until he joins,
  then he can, and as a member he can't invite anyone else.
- **An invitation is used once.** Eve's try with Bob's code is `404`, the same as a wrong
  code.
- **An expired invitation joins no one.** `clock.advance(8d)` moves the test's clock past its
  seven days.
- **An invitation joins only its own company.** Eve owns Contoso, not Northwind, so she can't
  invite anyone into Northwind; her invitation into Contoso gives Bob nothing in Northwind.

## Read more

[Joining by an invitation](../language/09-policy.md#joining-by-an-invitation),
[Founding a tenant](../language/09-policy.md#founding-a-tenant),
[Randomness](../language/19-standard-library.md#randomness) and
[Keep customers' data apart](21-keep-customers-data-apart.md).
