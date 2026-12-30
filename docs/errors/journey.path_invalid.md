# `journey.path_invalid`

A journey's `path:` isn't a path, or one of its placeholders is typed, named twice or shares its segment.

## Why Jadpo refuses it

A page's address is a path with placeholders, each only a name. The route
the page reads already gives each placeholder its type, so a second type here
could only disagree with it.

## What it looks like

```jadpo check project=e-journey-path-invalid file=app.jadpo hidden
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

```jadpo check project=e-journey-path-invalid file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-path-invalid file=domains/repairs/entities/repair.jadpo hidden migrate=initial
use repairs/types { RepairStage }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    stage: RepairStage
    urgent: Bool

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
            cancel: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.cancelled
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-path-invalid file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-path-invalid file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-path-invalid file=domains/repairs/routes/api_repairs.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairView }
use repairs/queries { find_repair }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: find_repair(repair_id)
    }
}
```

```jadpo check project=e-journey-path-invalid file=domains/repairs/translations/en_gb.jadpo hidden
translations {
    book_repair: {
        stages: {
            booked: "We're mending your bicycle"
            mended: "Ready to ride"
            cancelled: "Cancelled"
        }
    }
    repair_not_found: "We can't find that repair."
}
```

`domains/repairs/journeys/book_repair.jadpo`:

```jadpo check project=e-journey-path-invalid file=domains/repairs/journeys/book_repair.jadpo expect=journey.path_invalid
use repairs/entities { Repair }

/// Someone books a repair and collects their bicycle.
journey BookRepair {
    path: /repairs/{repair_id: Repair.id}
    load: GET /api/repairs/{repair_id}

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
        }
        mended: {
            ends: Ending.goal
        }
        cancelled: {
            ends: Ending.stopped
        }
    }
}
```

```text output
error: A page's placeholder is only its name
 --> domains/repairs/journeys/book_repair.jadpo:5:20
  |
5 |     path: /repairs/{repair_id: Repair.id}
  |                    ^^^^^^^^^^^^^^^^^^^^^^ write `{name}` alone between `/`s
  reason: The route the page reads gives the placeholder its type, so it is written once, there.
  next: Write the placeholder as `/{<name>}` (agent)
  rule: journey.path_invalid
  help: https://jadpo.dev/docs/errors/journey.path_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the placeholder has a type**, leave only its name:

```jadpo check project=e-journey-path-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/entities/repair.jadpo hidden migrate=initial
use repairs/types { RepairStage }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    stage: RepairStage
    urgent: Bool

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
            cancel: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.cancelled
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
use repairs/entities { Repair }
use repairs/types { RepairView }
use repairs/queries { find_repair }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: find_repair(repair_id)
    }
}
```

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/translations/en_gb.jadpo hidden
translations {
    book_repair: {
        stages: {
            booked: "We're mending your bicycle"
            mended: "Ready to ride"
            cancelled: "Cancelled"
        }
    }
    repair_not_found: "We can't find that repair."
}
```

`domains/repairs/journeys/book_repair.jadpo`:

```jadpo check project=e-journey-path-invalid-fixed file=domains/repairs/journeys/book_repair.jadpo
use repairs/entities { Repair }

/// Someone books a repair and collects their bicycle.
journey BookRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
        }
        mended: {
            ends: Ending.goal
        }
        cancelled: {
            ends: Ending.stopped
        }
    }
}
```

`{repair_id}` is still checked, as the route's own
`{repair_id: Repair.id}` says.

## Related

- [Journeys](../language/22-pages.md#journeys)
