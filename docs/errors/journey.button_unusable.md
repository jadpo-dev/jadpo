# `journey.button_unusable`

A page has a button that nobody who may open the page may use.

## Why Jadpo refuses it

A button shows only to people its route lets in. If none of the people who can
open the page are among them, nobody would ever see it.

## What it looks like

`only:` keeps this page to finance, and policy lets only the person who sent a
claim take it back.

```jadpo check project=e-journey-button-unusable file=app.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "claims_session"
    }
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/types/claim_stage.jadpo hidden
/// How far a claim has got.
type ClaimStage = Enum {
    submitted
    approved
    paid
    withdrawn
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/types/finance_role.jadpo hidden
/// What someone may do with the company's money.
type FinanceRole = Enum {
    payer
    auditor
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/entities/person.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/entities/finance_member.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/entities/claim.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-button-unusable file=domains/claims/failures/claim_moved_on.jadpo hidden
/// Someone was quicker.
type ClaimMovedOn = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/types/claim_view.jadpo hidden
use claims/types { ClaimStage }

/// A claim, as everyone who may read it sees it.
type ClaimView = Output {
    stage: ClaimStage
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/queries/claim_by_id.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/types { ClaimView }

/// One claim.
query claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {
    from: Claim
    where: Claim.id == claim_id
    missing: ClaimNotFound
}
```

```jadpo check project=e-journey-button-unusable file=domains/claims/actions/approve_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/actions/pay_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/actions/withdraw_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=policy.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/routes/api_claims.jadpo hidden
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

```jadpo check project=e-journey-button-unusable file=domains/claims/translations/en_gb.jadpo hidden
translations {
    claim_money: {
        stages: {
            submitted: "Waiting for a manager" {
                actions: {
                    withdraw: "Take it back"
                }
            }
            approved: "Ready to pay" {
                actions: {
                    pay: "Mark as paid"
                }
            }
            paid: "Paid"
            withdrawn: "Taken back"
        }
    }
    claim_moved_on: "Someone has already dealt with this claim."
    claim_not_found: "We can't find that claim."
}
```

`domains/claims/journeys/claim_money.jadpo`:

```jadpo check project=e-journey-button-unusable file=domains/claims/journeys/claim_money.jadpo expect=journey.button_unusable
use claims/entities { Claim }
use claims/types { FinanceRole }

/// Someone gets their money back.
journey ClaimMoney {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}
    only: [FinanceRole.payer]

    stages: Claim.stage {
        submitted: {
            waits_for: {
                manager: 2d
            }
            actions: {
                withdraw: {
                    on_press: POST /api/claims/{claim_id}/withdraw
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
error: Nobody who may open this page may use `withdraw`
 --> domains/claims/journeys/claim_money.jadpo:16:17
   |
16 |                 withdraw: {
   |                 ^^^^^^^^ shown to nobody
  reason: A button shows only to people its route lets in, so this one would never be seen.
  next: Remove `withdraw`, or let someone who opens the page use `POST /api/claims/{claim_id}/withdraw` (agent)
  rule: journey.button_unusable
  help: https://jadpo.dev/docs/errors/journey.button_unusable

check failed: 1 error, 17 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the button is for people who use another page**, remove it here:

```jadpo check project=e-journey-button-unusable-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "claims_session"
    }
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/types/claim_stage.jadpo hidden
/// How far a claim has got.
type ClaimStage = Enum {
    submitted
    approved
    paid
    withdrawn
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/types/finance_role.jadpo hidden
/// What someone may do with the company's money.
type FinanceRole = Enum {
    payer
    auditor
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/entities/person.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/entities/finance_member.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/entities/claim.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/failures/claim_moved_on.jadpo hidden
/// Someone was quicker.
type ClaimMovedOn = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/types/claim_view.jadpo hidden
use claims/types { ClaimStage }

/// A claim, as everyone who may read it sees it.
type ClaimView = Output {
    stage: ClaimStage
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/queries/claim_by_id.jadpo hidden
use claims/entities { Claim, ClaimNotFound }
use claims/types { ClaimView }

/// One claim.
query claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {
    from: Claim
    where: Claim.id == claim_id
    missing: ClaimNotFound
}
```

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/actions/approve_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/actions/pay_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/actions/withdraw_claim.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=policy.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/routes/api_claims.jadpo hidden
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

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/translations/en_gb.jadpo hidden
translations {
    claim_money: {
        stages: {
            submitted: "Waiting for a manager"
            approved: "Ready to pay" {
                actions: {
                    pay: "Mark as paid"
                }
            }
            paid: "Paid"
            withdrawn: "Taken back"
        }
    }
    claim_moved_on: "Someone has already dealt with this claim."
    claim_not_found: "We can't find that claim."
}
```

`domains/claims/journeys/claim_money.jadpo`:

```jadpo check project=e-journey-button-unusable-fixed file=domains/claims/journeys/claim_money.jadpo
use claims/entities { Claim }
use claims/types { FinanceRole }

/// Someone gets their money back.
journey ClaimMoney {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}
    only: [FinanceRole.payer]

    stages: Claim.stage {
        submitted: {
            waits_for: {
                manager: 2d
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

The page now holds only what finance can do. If everyone who may read a claim
should use this page, remove `only:` instead, and say whom its words are for
with `made_for:`.

## Related

- [Who sees what](../language/22-pages.md#who-sees-what)
- [Grants](../language/09-policy.md#grants)
