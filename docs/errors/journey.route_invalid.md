# `journey.route_invalid`

A page names a route the app doesn't have, one its address can't give what it needs, or one that doesn't return or send what the page needs.

## Why Jadpo refuses it

A page shows what one of the app's `GET` routes returns, so the route's
sign-in, checks and logic always apply to it. The route has to exist, take
what the page's address can give it, and return the stage the page shows.

A page's `refresh_on:` names a `WEBSOCKET` route in the same way. That route
needs a `subscribe:`, since without one nothing is ever sent on it.

## What it looks like

```jadpo check project=e-journey-route-invalid file=app.jadpo hidden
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

```jadpo check project=e-journey-route-invalid file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-route-invalid file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-route-invalid file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-route-invalid file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-route-invalid file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-route-invalid file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-route-invalid file=domains/repairs/journeys/book_repair.jadpo expect=journey.route_invalid
use repairs/entities { Repair }

/// Someone books a repair and collects their bicycle.
journey BookRepair {
    path: /repairs/{repair_id}
    load: GET /repairs/{repair_id}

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
error: The app has no route `GET /repairs/{repair_id}`
 --> domains/repairs/journeys/book_repair.jadpo:6:11
  |
6 |     load: GET /repairs/{repair_id}
  |           ^^^^^^^^^^^^^^^^^^^^^^^^ no such route
  reason: A page shows what one of the app's `GET` routes returns, so the route's sign-in, checks and logic always apply to it.
  next: Name a route as `jadpo routes` lists it, or add it to the domain's `routes/` (agent)
  rule: journey.route_invalid
  help: https://jadpo.dev/docs/errors/journey.route_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the route is there**, write it as `jadpo routes` lists it, with the
API's prefix:

```jadpo check project=e-journey-route-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-route-invalid-fixed file=domains/repairs/journeys/book_repair.jadpo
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

The page now shows what `GET /api/repairs/{repair_id}` returns.

## Related

- [Journeys](../language/22-pages.md#journeys)
