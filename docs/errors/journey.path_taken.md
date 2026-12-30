# `journey.path_taken`

A journey's page has the address of a route or of another journey.

## Why Jadpo refuses it

One program may serve an app's pages and its routes. An address that means
both would show some people a page and others raw data.

A journey with a `form:` has two addresses. The form is at the page's `path:`
up to its first placeholder, so with `path: /repairs/{repair_id}` it is at
`/repairs`, and nothing else may be there either.

## What it looks like

```jadpo check project=e-journey-path-taken file=app.jadpo hidden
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

```jadpo check project=e-journey-path-taken file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-path-taken file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-path-taken file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-path-taken file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-path-taken file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-path-taken file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-path-taken file=domains/repairs/journeys/book_repair.jadpo expect=journey.path_taken
use repairs/entities { Repair }

/// Someone books a repair and collects their bicycle.
journey BookRepair {
    path: /api/repairs/{repair_id}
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
error: `BookRepair` is at `/api/repairs/{repair_id}`, which `GET /api/repairs/{repair_id}` answers
 --> domains/repairs/journeys/book_repair.jadpo:5:11
  |
5 |     path: /api/repairs/{repair_id}
  |           ^^^^^^^^^^^^^^^^^^^^^^^^ a route's address
  reason: One program may serve an app's pages and its routes, and one address can't be both.
  next: Give the page another `path:`, or the API a `prefix:` under `apis:` in `app.jadpo`, such as `/api`, which its route groups' prefixes start with (agent)
  rule: journey.path_taken
  help: https://jadpo.dev/docs/errors/journey.path_taken

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the API has a prefix**, give the page an address outside it. Here the
API is under `/api`, so the page can have the plain address:

```jadpo check project=e-journey-path-taken-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-path-taken-fixed file=domains/repairs/journeys/book_repair.jadpo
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

The page and the route it reads now have an address each.

## Related

- [Journeys](../language/22-pages.md#journeys)
