# `journey.form_invalid`

A form leaves out its route or its steps, asks for something twice, or asks for something its route doesn't take.

## Why Jadpo refuses it

A form asks for what one route takes. An answer the route has no field for
would be thrown away, and one asked for twice leaves a question of which
counts.

An answer whose `shown_as:` or `up_to:` doesn't suit its type is refused too, as
the page couldn't draw it.

## What it looks like

The route takes `note`, and the form asks for `noet`.

```jadpo check project=e-journey-form-invalid file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/entities/mechanic.jadpo hidden
/// Someone who mends bicycles.
entity Mechanic {
    id: Uuid
    name: Text

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/entities/repair.jadpo hidden
use repairs/entities { Mechanic }
use repairs/types { RepairStage }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    bicycle: Text
    note: Text?
    mechanic_id: Mechanic.id {
        on_delete: OnDelete.restricted
    }
    stage: RepairStage

    lifecycle: {
        initial: {
            stage: RepairStage.booked
        }
        transitions: {
            finish: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.mended
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        create: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/types/repair_view.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    id: Repair.id
    bicycle: Text
    stage: RepairStage
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/types/mechanic_view.jadpo hidden
use repairs/entities { Mechanic }

/// A mechanic to choose.
type MechanicView = Output {
    id: Mechanic.id
    name: Text
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/queries/list_mechanics.jadpo hidden migrate=initial
use repairs/entities { Mechanic }
use repairs/types { MechanicView }

/// Every mechanic, by name.
query list_mechanics() -> List<MechanicView> {
    from: Mechanic
    order: [Mechanic.name asc]
    limit: 50
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/failures/mechanic_busy.jadpo hidden
/// The mechanic has no room this week.
type MechanicBusy = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/types/book_repair_input.jadpo hidden
use repairs/entities { Mechanic }

/// What someone sends to book a repair.
type BookRepairInput = Input {
    bicycle: Text
    note: Text {
        optional: true
    }
    mechanic_id: Mechanic.id
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/actions/book_repair.jadpo hidden
use repairs/entities { MechanicNotFound, Repair }
use repairs/types { BookRepairInput, RepairView }
use repairs/failures { MechanicBusy }

/// Books a repair.
action book_repair(input: BookRepairInput) fails MechanicBusy, MechanicNotFound -> RepairView {
    if (input.bicycle == "tandem") {
        reject MechanicBusy
    }
    var repair: Repair = attempt Repair.create {
        set: {
            bicycle: input.bicycle
            note: input.note
            mechanic_id: input.mechanic_id
        }
    }
    return RepairView {
        id: repair.id
        bicycle: repair.bicycle
        stage: repair.stage
    }
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/routes/api_repairs.jadpo hidden
use repairs/entities { Repair }
use repairs/types { BookRepairInput, MechanicView, RepairView }
use repairs/actions { book_repair }
use repairs/queries { find_repair, list_mechanics }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// Who can mend it.
    GET /mechanics {
        authentication: RouteAuthentication.none
        output: List<MechanicView>
        run: list_mechanics()
    }

    /// Books one.
    POST / {
        authentication: RouteAuthentication.none
        input: BookRepairInput
        output: RepairView
        run: book_repair(input)
    }

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: find_repair(repair_id)
    }
}
```

```jadpo check project=e-journey-form-invalid file=domains/repairs/translations/en_gb.jadpo hidden
translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs mending?" {
                    say: "Tell us about the bicycle."
                    fields: {
                        bicycle: "Which bicycle is it?"
                        note: "Anything else? (optional)" {
                            hint: "Such as where it rattles."
                        }
                    }
                }
                who: "Who should mend it?" {
                    fields: {
                        mechanic_id: "Mechanic" {
                            none: "Nobody is free this week."
                        }
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending it"
            mended: "Ready to ride"
        }
    }
    mechanic_busy: "That mechanic has no room this week."
    mechanic_not_found: "That mechanic has left."
    repair_not_found: "We can't find that repair."
}
```

`domains/repairs/journeys/follow_repair.jadpo`:

```jadpo check project=e-journey-form-invalid file=domains/repairs/journeys/follow_repair.jadpo expect=journey.form_invalid
use repairs/entities { Repair }
use repairs/types { MechanicView }

/// Someone books a repair and collects their bicycle.
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, noet]
            }
            who: {
                fields: {
                    mechanic_id: {
                        from: GET /api/repairs/mechanics
                        name: MechanicView.name
                    }
                }
            }
        }
        if_refused: {
            MechanicBusy: {
                back_to: mechanic_id
            }
            MechanicNotFound: {
                back_to: mechanic_id
            }
        }
    }

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

```text output
error: `BookRepairInput` has no field `noet`
 --> domains/repairs/journeys/follow_repair.jadpo:13:35
   |
13 |                 fields: [bicycle, noet]
   |                                   ^^^^ nothing takes this answer
  reason: A form asks only for what the route it is sent to takes.
  next: Use `note` instead of `noet` (agent)
  fix:
    13 - fields: [bicycle, noet]
    13 + fields: [bicycle, note]
  rule: journey.form_invalid
  help: https://jadpo.dev/docs/errors/journey.form_invalid

check failed: 1 error, 14 files

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the name is misspelt**, write it as the route's input does:

```jadpo check project=e-journey-form-invalid-fixed file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/entities/mechanic.jadpo hidden
/// Someone who mends bicycles.
entity Mechanic {
    id: Uuid
    name: Text

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/entities/repair.jadpo hidden
use repairs/entities { Mechanic }
use repairs/types { RepairStage }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    bicycle: Text
    note: Text?
    mechanic_id: Mechanic.id {
        on_delete: OnDelete.restricted
    }
    stage: RepairStage

    lifecycle: {
        initial: {
            stage: RepairStage.booked
        }
        transitions: {
            finish: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.mended
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        create: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    id: Repair.id
    bicycle: Text
    stage: RepairStage
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/types/mechanic_view.jadpo hidden
use repairs/entities { Mechanic }

/// A mechanic to choose.
type MechanicView = Output {
    id: Mechanic.id
    name: Text
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/queries/list_mechanics.jadpo hidden migrate=initial
use repairs/entities { Mechanic }
use repairs/types { MechanicView }

/// Every mechanic, by name.
query list_mechanics() -> List<MechanicView> {
    from: Mechanic
    order: [Mechanic.name asc]
    limit: 50
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/failures/mechanic_busy.jadpo hidden
/// The mechanic has no room this week.
type MechanicBusy = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/types/book_repair_input.jadpo hidden
use repairs/entities { Mechanic }

/// What someone sends to book a repair.
type BookRepairInput = Input {
    bicycle: Text
    note: Text {
        optional: true
    }
    mechanic_id: Mechanic.id
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/actions/book_repair.jadpo hidden
use repairs/entities { MechanicNotFound, Repair }
use repairs/types { BookRepairInput, RepairView }
use repairs/failures { MechanicBusy }

/// Books a repair.
action book_repair(input: BookRepairInput) fails MechanicBusy, MechanicNotFound -> RepairView {
    if (input.bicycle == "tandem") {
        reject MechanicBusy
    }
    var repair: Repair = attempt Repair.create {
        set: {
            bicycle: input.bicycle
            note: input.note
            mechanic_id: input.mechanic_id
        }
    }
    return RepairView {
        id: repair.id
        bicycle: repair.bicycle
        stage: repair.stage
    }
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
use repairs/entities { Repair }
use repairs/types { BookRepairInput, MechanicView, RepairView }
use repairs/actions { book_repair }
use repairs/queries { find_repair, list_mechanics }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// Who can mend it.
    GET /mechanics {
        authentication: RouteAuthentication.none
        output: List<MechanicView>
        run: list_mechanics()
    }

    /// Books one.
    POST / {
        authentication: RouteAuthentication.none
        input: BookRepairInput
        output: RepairView
        run: book_repair(input)
    }

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: find_repair(repair_id)
    }
}
```

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/translations/en_gb.jadpo hidden
translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs mending?" {
                    say: "Tell us about the bicycle."
                    fields: {
                        bicycle: "Which bicycle is it?"
                        note: "Anything else? (optional)" {
                            hint: "Such as where it rattles."
                        }
                    }
                }
                who: "Who should mend it?" {
                    fields: {
                        mechanic_id: "Mechanic" {
                            none: "Nobody is free this week."
                        }
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending it"
            mended: "Ready to ride"
        }
    }
    mechanic_busy: "That mechanic has no room this week."
    mechanic_not_found: "That mechanic has left."
    repair_not_found: "We can't find that repair."
}
```

`domains/repairs/journeys/follow_repair.jadpo`:

```jadpo check project=e-journey-form-invalid-fixed file=domains/repairs/journeys/follow_repair.jadpo
use repairs/entities { Repair }
use repairs/types { MechanicView }

/// Someone books a repair and collects their bicycle.
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, note]
            }
            who: {
                fields: {
                    mechanic_id: {
                        from: GET /api/repairs/mechanics
                        name: MechanicView.name
                    }
                }
            }
        }
        if_refused: {
            MechanicBusy: {
                back_to: mechanic_id
            }
            MechanicNotFound: {
                back_to: mechanic_id
            }
        }
    }

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

What is typed there now reaches the route.

## Related

- [Forms](../language/22-pages.md#forms)
