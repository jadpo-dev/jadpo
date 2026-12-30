//! An expense claim that its sender, their manager and finance all open
//! (area 22, "Who sees what"): what the checker's tests refuse changes of,
//! and what `jadpo-cli`'s draw for each of them.

pub const JOURNEY: &str = "domains/claims/journeys/claim_money.jadpo";
pub const ENGLISH: &str = "domains/claims/translations/en_gb.jadpo";

pub const FILES: [(&str, &str); 17] = [
    (
        "app.jadpo",
        r"use claims/entities { Person }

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
",
    ),
    (
        "authentication.jadpo",
        "authentication {\n    browser_session: {\n        cookie: \"claims_session\"\n    }\n}\n",
    ),
    (
        "policy.jadpo",
        r"use claims/entities { Claim }
use claims/types { FinanceRole }
use claims

policy {
    actions: {
        claims.approve_claim: [Claim.manager_id]
        claims.pay_claim: [FinanceRole.payer]
    }
}
",
    ),
    (
        "domains/claims/types/claim_stage.jadpo",
        "/// How far a claim has got.\ntype ClaimStage = Enum {\n    submitted\n    approved\n    paid\n    withdrawn\n}\n",
    ),
    (
        "domains/claims/types/finance_role.jadpo",
        "/// What someone may do with the company's money.\ntype FinanceRole = Enum {\n    payer\n    auditor\n}\n",
    ),
    (
        "domains/claims/entities/person.jadpo",
        r"/// Someone who works here.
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
",
    ),
    (
        "domains/claims/entities/finance_member.jadpo",
        r"use claims/entities { Person }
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
",
    ),
    (
        "domains/claims/entities/claim.jadpo",
        r"use claims/entities { Person }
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
",
    ),
    (
        "domains/claims/failures/claim_moved_on.jadpo",
        "/// Someone was quicker.\ntype ClaimMovedOn = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/claims/types/claim_view.jadpo",
        "use claims/types { ClaimStage }\n\n/// A claim, as everyone who may read it sees it.\ntype ClaimView = Output {\n    stage: ClaimStage\n}\n",
    ),
    (
        "domains/claims/queries/claim_by_id.jadpo",
        "use claims/entities { Claim, ClaimNotFound }\nuse claims/types { ClaimView }\n\n/// One claim.\nquery claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {\n    from: Claim\n    where: Claim.id == claim_id\n    missing: ClaimNotFound\n}\n",
    ),
    (
        "domains/claims/actions/approve_claim.jadpo",
        "use claims/entities { Claim, ClaimNotFound }\nuse claims/failures { ClaimMovedOn }\n\n/// The manager approves it.\naction approve_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {\n    attempt Claim.approve(claim_id) {\n        conflict: {\n            Claim.approve: ClaimMovedOn\n        }\n    }\n}\n",
    ),
    (
        "domains/claims/actions/pay_claim.jadpo",
        "use claims/entities { Claim, ClaimNotFound }\nuse claims/failures { ClaimMovedOn }\n\n/// Finance pays it.\naction pay_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {\n    attempt Claim.pay(claim_id) {\n        conflict: {\n            Claim.pay: ClaimMovedOn\n        }\n    }\n}\n",
    ),
    (
        "domains/claims/actions/withdraw_claim.jadpo",
        "use claims/entities { Claim, ClaimNotFound }\nuse claims/failures { ClaimMovedOn }\n\n/// Whoever sent it takes it back.\naction withdraw_claim(claim_id: Claim.id) fails ClaimMovedOn, ClaimNotFound {\n    attempt Claim.withdraw(claim_id) {\n        conflict: {\n            Claim.withdraw: ClaimMovedOn\n        }\n    }\n}\n",
    ),
    (
        "domains/claims/routes/api_claims.jadpo",
        r"use claims/entities { Claim }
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
",
    ),
    (
        ENGLISH,
        r#"translations {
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
"#,
    ),
    (JOURNEY, PAGE),
];

pub const PAGE: &str = r"use claims/entities { Claim }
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
";
