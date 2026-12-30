# `journey.only_invalid`

A page's `only:` names something that isn't a role, or people its routes refuse, or is on a page anyone may open.

## Why Jadpo refuses it

`only:` leaves people out of a page. The routes the page uses still decide who
gets in, so naming someone they refuse would open a page that always fails.

## What it looks like

Policy lets nobody read a claim as `FinanceRole.auditor`.

```jadpo check project=e-journey-only-invalid file=app.jadpo hidden
use claims/entities { Person }

application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

principal {
    user: {
        subject: Person.handle
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-journey-only-invalid file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "claims_session"
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/types/claim_stage.jadpo hidden
/// How far a claim has got.
type ClaimStage = Enum {
    submitted
    approved
    paid
    withdrawn
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/types/finance_role.jadpo hidden
/// What someone may do with the company's money.
type FinanceRole = Enum {
    payer
    auditor
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/entities/person.jadpo hidden
/// Someone who works here.
entity Person {
    id: Uuid
    handle: Text {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/entities/finance_member.jadpo hidden
use claims/entities { Person }
use claims/types { FinanceRole }

/// Someone who looks after the company's money.
entity FinanceMember {
    id: Uuid
    person_id: Person.id {
        on_delete: OnDelete.cascade
    }
    role: FinanceRole

    membership: {
        scope: MembershipScope.application
        member: person_id
        role: role
    }

    policy: {
        create: [Access.system]
        read: [person_id]
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/entities/claim.jadpo hidden migrate=initial
use claims/entities { Person }
use claims/types { ClaimStage, FinanceRole }

/// Money someone spent for work and wants back.
entity Claim {
    id: Uuid
    claimant_id: Person.id {
        on_delete: OnDelete.restricted
    }
    manager_id: Person.id {
        on_delete: OnDelete.restricted
    }
    stage: ClaimStage

    lifecycle: {
        initial: {
            stage: ClaimStage.submitted
        }
        transitions: {
            approve: {
                when: stage == ClaimStage.submitted
                set: {
                    stage: ClaimStage.approved
                }
            }
            withdraw: {
                when: stage == ClaimStage.submitted
                set: {
                    stage: ClaimStage.withdrawn
                }
            }
            pay: {
                when: stage == ClaimStage.approved
                set: {
                    stage: ClaimStage.paid
                }
            }
        }
    }

    policy: {
        create: [claimant_id]
        read: [claimant_id, manager_id, FinanceRole.payer]
        update: [claimant_id]
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/failures/claim_moved_on.jadpo hidden
/// Someone was quicker.
type ClaimMovedOn = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/types/claim_view.jadpo hidden
use claims/types { ClaimStage }

/// A claim, as everyone who may read it sees it.
type ClaimView = Output {
    stage: ClaimStage
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/queries/claim_by_id.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/types { ClaimView }

/// One claim.
query claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {
    from: Claim
    where: Claim.id == claim_id
    missing: ClaimNotFound
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/actions/approve_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// The manager approves it.
action approve_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.approve(claim_id) {
        conflict: {
            Claim.approve: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/actions/pay_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// Finance pays it.
action pay_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.pay(claim_id) {
        conflict: {
            Claim.pay: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/actions/withdraw_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// Whoever sent it takes it back.
action withdraw_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.withdraw(claim_id) {
        conflict: {
            Claim.withdraw: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid file=policy.jadpo hidden
use claims/entities { Claim }
use claims/types { FinanceRole }
use claims

policy {
    actions: {
        claims.approve_claim: [Claim.manager_id]
        claims.pay_claim: [FinanceRole.payer]
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/routes/api_claims.jadpo hidden
use claims/entities { Claim }
use claims/types { ClaimView }
use claims/actions { approve_claim, pay_claim, withdraw_claim }
use claims/queries { claim_by_id }

/// Claims, and what happens to them.
routes ApiClaims {
    prefix: /api/claims

    /// One claim.
    GET /{claim_id: Claim.id} {
        output: ClaimView
        run: claim_by_id(claim_id)
    }

    /// Approves it.
    POST /{claim_id: Claim.id}/approve {
        status: SuccessStatus.no_content
        run: approve_claim(claim_id)
    }

    /// Pays it.
    POST /{claim_id: Claim.id}/pay {
        status: SuccessStatus.no_content
        run: pay_claim(claim_id)
    }

    /// Takes it back.
    POST /{claim_id: Claim.id}/withdraw {
        status: SuccessStatus.no_content
        run: withdraw_claim(claim_id)
    }
}
```

```jadpo check project=e-journey-only-invalid file=domains/claims/translations/en_gb.jadpo hidden
translations {
    claim_money: {
        stages: {
            submitted: "Waiting for your manager" {
                say: "You can take it back until they decide."
                seen_by: {
                    manager_id: "Can you approve this?"
                    others: "Waiting for a manager"
                }
                actions: {
                    approve: "Approve"
                    withdraw: "Take it back"
                }
            }
            approved: "Approved" {
                say: "You'll be paid within five working days."
                seen_by: {
                    payer: "Ready to pay"
                    others: "Finance will pay this next"
                }
                actions: {
                    pay: "Mark as paid"
                }
            }
            paid: "Paid" {
                seen_by: {
                    others: "This claim is finished"
                }
            }
            withdrawn: "Taken back" {
                seen_by: {
                    others: "Whoever sent it changed their mind"
                }
            }
        }
    }
    claim_moved_on: "Someone has already dealt with this claim."
    claim_not_found: "We can't find that claim."
}
```

`domains/claims/journeys/claim_money.jadpo`:

```jadpo check project=e-journey-only-invalid file=domains/claims/journeys/claim_money.jadpo expect=journey.only_invalid
use claims/entities { Claim }
use claims/types { FinanceRole }

/// Someone gets their money back.
journey ClaimMoney {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}
    made_for: Claim.claimant_id
    only: [FinanceRole.auditor]

    stages: Claim.stage {
        submitted: {
            waits_for: {
                Claim.manager_id: 2d
            }
            actions: {
                approve: {
                    on_press: POST /api/claims/{claim_id}/approve
                }
                withdraw: {
                    on_press: POST /api/claims/{claim_id}/withdraw
                    button: Button.secondary
                }
            }
        }
        approved: {
            waits_for: {
                FinanceRole.payer: 5d
            }
            actions: {
                pay: {
                    on_press: POST /api/claims/{claim_id}/pay
                }
            }
        }
        paid: {
            ends: Ending.goal
        }
        withdrawn: {
            ends: Ending.stopped
        }
    }
}
```

```text output
error: `only:` lets in `FinanceRole.auditor`, and `GET /api/claims/{claim_id}` refuses them
 --> domains/claims/journeys/claim_money.jadpo:9:12
  |
9 |     only: [FinanceRole.auditor]
  |            ^^^^^^^^^^^^^^^^^^^ refused by the route
  reason: `only:` keeps a page to people with a role. The routes it uses still decide, so it can leave people out and never let more in.
  next: Remove `FinanceRole.auditor`, or let them in where policy says who may use `GET /api/claims/{claim_id}` (human)
  rule: journey.only_invalid
  help: https://jadpo.dev/docs/errors/journey.only_invalid

check failed: 1 error, 17 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides who can open the page.

## How to fix it

**If everyone the routes let in may open the page**, remove `only:`:

```jadpo check project=e-journey-only-invalid-fixed file=app.jadpo hidden
use claims/entities { Person }

application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

principal {
    user: {
        subject: Person.handle
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-journey-only-invalid-fixed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "claims_session"
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/types/claim_stage.jadpo hidden
/// How far a claim has got.
type ClaimStage = Enum {
    submitted
    approved
    paid
    withdrawn
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/types/finance_role.jadpo hidden
/// What someone may do with the company's money.
type FinanceRole = Enum {
    payer
    auditor
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/entities/person.jadpo hidden
/// Someone who works here.
entity Person {
    id: Uuid
    handle: Text {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/entities/finance_member.jadpo hidden
use claims/entities { Person }
use claims/types { FinanceRole }

/// Someone who looks after the company's money.
entity FinanceMember {
    id: Uuid
    person_id: Person.id {
        on_delete: OnDelete.cascade
    }
    role: FinanceRole

    membership: {
        scope: MembershipScope.application
        member: person_id
        role: role
    }

    policy: {
        create: [Access.system]
        read: [person_id]
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/entities/claim.jadpo hidden migrate=initial
use claims/entities { Person }
use claims/types { ClaimStage, FinanceRole }

/// Money someone spent for work and wants back.
entity Claim {
    id: Uuid
    claimant_id: Person.id {
        on_delete: OnDelete.restricted
    }
    manager_id: Person.id {
        on_delete: OnDelete.restricted
    }
    stage: ClaimStage

    lifecycle: {
        initial: {
            stage: ClaimStage.submitted
        }
        transitions: {
            approve: {
                when: stage == ClaimStage.submitted
                set: {
                    stage: ClaimStage.approved
                }
            }
            withdraw: {
                when: stage == ClaimStage.submitted
                set: {
                    stage: ClaimStage.withdrawn
                }
            }
            pay: {
                when: stage == ClaimStage.approved
                set: {
                    stage: ClaimStage.paid
                }
            }
        }
    }

    policy: {
        create: [claimant_id]
        read: [claimant_id, manager_id, FinanceRole.payer]
        update: [claimant_id]
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/failures/claim_moved_on.jadpo hidden
/// Someone was quicker.
type ClaimMovedOn = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/types/claim_view.jadpo hidden
use claims/types { ClaimStage }

/// A claim, as everyone who may read it sees it.
type ClaimView = Output {
    stage: ClaimStage
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/queries/claim_by_id.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/types { ClaimView }

/// One claim.
query claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {
    from: Claim
    where: Claim.id == claim_id
    missing: ClaimNotFound
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/actions/approve_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// The manager approves it.
action approve_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.approve(claim_id) {
        conflict: {
            Claim.approve: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/actions/pay_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// Finance pays it.
action pay_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.pay(claim_id) {
        conflict: {
            Claim.pay: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/actions/withdraw_claim.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/failures { ClaimMovedOn }

/// Whoever sent it takes it back.
action withdraw_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {
    attempt Claim.withdraw(claim_id) {
        conflict: {
            Claim.withdraw: ClaimMovedOn
        }
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=policy.jadpo hidden
use claims/entities { Claim }
use claims/types { FinanceRole }
use claims

policy {
    actions: {
        claims.approve_claim: [Claim.manager_id]
        claims.pay_claim: [FinanceRole.payer]
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/routes/api_claims.jadpo hidden
use claims/entities { Claim }
use claims/types { ClaimView }
use claims/actions { approve_claim, pay_claim, withdraw_claim }
use claims/queries { claim_by_id }

/// Claims, and what happens to them.
routes ApiClaims {
    prefix: /api/claims

    /// One claim.
    GET /{claim_id: Claim.id} {
        output: ClaimView
        run: claim_by_id(claim_id)
    }

    /// Approves it.
    POST /{claim_id: Claim.id}/approve {
        status: SuccessStatus.no_content
        run: approve_claim(claim_id)
    }

    /// Pays it.
    POST /{claim_id: Claim.id}/pay {
        status: SuccessStatus.no_content
        run: pay_claim(claim_id)
    }

    /// Takes it back.
    POST /{claim_id: Claim.id}/withdraw {
        status: SuccessStatus.no_content
        run: withdraw_claim(claim_id)
    }
}
```

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/translations/en_gb.jadpo hidden
translations {
    claim_money: {
        stages: {
            submitted: "Waiting for your manager" {
                say: "You can take it back until they decide."
                seen_by: {
                    manager_id: "Can you approve this?"
                    others: "Waiting for a manager"
                }
                actions: {
                    approve: "Approve"
                    withdraw: "Take it back"
                }
            }
            approved: "Approved" {
                say: "You'll be paid within five working days."
                seen_by: {
                    payer: "Ready to pay"
                    others: "Finance will pay this next"
                }
                actions: {
                    pay: "Mark as paid"
                }
            }
            paid: "Paid" {
                seen_by: {
                    others: "This claim is finished"
                }
            }
            withdrawn: "Taken back" {
                seen_by: {
                    others: "Whoever sent it changed their mind"
                }
            }
        }
    }
    claim_moved_on: "Someone has already dealt with this claim."
    claim_not_found: "We can't find that claim."
}
```

`domains/claims/journeys/claim_money.jadpo`:

```jadpo check project=e-journey-only-invalid-fixed file=domains/claims/journeys/claim_money.jadpo
use claims/entities { Claim }
use claims/types { FinanceRole }

/// Someone gets their money back.
journey ClaimMoney {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}
    made_for: Claim.claimant_id

    stages: Claim.stage {
        submitted: {
            waits_for: {
                Claim.manager_id: 2d
            }
            actions: {
                approve: {
                    on_press: POST /api/claims/{claim_id}/approve
                }
                withdraw: {
                    on_press: POST /api/claims/{claim_id}/withdraw
                    button: Button.secondary
                }
            }
        }
        approved: {
            waits_for: {
                FinanceRole.payer: 5d
            }
            actions: {
                pay: {
                    on_press: POST /api/claims/{claim_id}/pay
                }
            }
        }
        paid: {
            ends: Ending.goal
        }
        withdrawn: {
            ends: Ending.stopped
        }
    }
}
```

Policy alone now says who opens the page. If auditors should read claims, add
`FinanceRole.auditor` to `read:` in the entity's `policy:` instead.

## Related

- [Who sees what](../language/22-pages.md#who-sees-what)
- [Grants](../language/09-policy.md#grants)
