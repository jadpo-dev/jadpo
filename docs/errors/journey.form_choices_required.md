# `journey.form_choices_required`

A form asks someone to pick another record and doesn't say which route lists them, or what each is called.

## Why Jadpo refuses it

A route's input can hold the id of another record, such as the mechanic a
repair is for. Nobody can type an id, so the page has to offer the records to
choose from, each by a name people know it by.

## What it looks like

The form asks for the mechanic as if someone could type it.

```jadpo check project=e-journey-form-choices-required file=app.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/entities/mechanic.jadpo hidden
/// Someone who mends bicycles.
entity Mechanic {
    id: Uuid
    name: Text

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/entities/repair.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/types/repair_view.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    id: Repair.id
    bicycle: Text
    stage: RepairStage
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/types/mechanic_view.jadpo hidden
use repairs/entities { Mechanic }

/// A mechanic to choose.
type MechanicView = Output {
    id: Mechanic.id
    name: Text
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/queries/list_mechanics.jadpo hidden migrate=initial
use repairs/entities { Mechanic }
use repairs/types { MechanicView }

/// Every mechanic, by name.
query list_mechanics() -> List<MechanicView> {
    from: Mechanic
    order: [Mechanic.name asc]
    limit: 50
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/failures/mechanic_busy.jadpo hidden
/// The mechanic has no room this week.
type MechanicBusy = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-form-choices-required file=domains/repairs/types/book_repair_input.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/actions/book_repair.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required file=domains/repairs/journeys/follow_repair.jadpo expect=journey.form_choices_required
use repairs/entities { Repair }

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
                fields: [mechanic_id]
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
error: Nothing says what `mechanic_id` is chosen from
 --> domains/repairs/journeys/follow_repair.jadpo:15:26
   |
15 |                 fields: [mechanic_id]
   |                          ^^^^^^^^^^^ no choices
  reason: Nobody can type another record's id, so the page offers the ones a route returns.
  next: Write `mechanic_id: { from: GET /<path> name: <Output>.<field> }` in a `fields: { }` block (agent)
  rule: journey.form_choices_required
  help: https://jadpo.dev/docs/errors/journey.form_choices_required

check failed: 1 error, 14 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a route lists the records**, name it in `from:`, and the field to show
in `name:`:

```jadpo check project=e-journey-form-choices-required-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/entities/mechanic.jadpo hidden
/// Someone who mends bicycles.
entity Mechanic {
    id: Uuid
    name: Text

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/entities/repair.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    id: Repair.id
    bicycle: Text
    stage: RepairStage
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/types/mechanic_view.jadpo hidden
use repairs/entities { Mechanic }

/// A mechanic to choose.
type MechanicView = Output {
    id: Mechanic.id
    name: Text
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/queries/list_mechanics.jadpo hidden migrate=initial
use repairs/entities { Mechanic }
use repairs/types { MechanicView }

/// Every mechanic, by name.
query list_mechanics() -> List<MechanicView> {
    from: Mechanic
    order: [Mechanic.name asc]
    limit: 50
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/failures/mechanic_busy.jadpo hidden
/// The mechanic has no room this week.
type MechanicBusy = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/types/book_repair_input.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/actions/book_repair.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-form-choices-required-fixed file=domains/repairs/journeys/follow_repair.jadpo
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

The page now offers each mechanic by name and sends the id of the one chosen.

## Related

- [Forms](../language/22-pages.md#forms)
