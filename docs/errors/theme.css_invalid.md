# `theme.css_invalid`

An app's `app.css` can't be read as CSS, loads something from elsewhere, or uses a name or a class the app's pages don't have.

## Why Jadpo refuses it

A browser skips CSS it can't read, a class nothing has and a name it doesn't
know, and says nothing. The page then looks as if the rule was never written.
A page also loads nothing from another site, so that nobody else learns who
opened it.

## What it looks like

```jadpo check project=e-theme-css-invalid file=app.jadpo hidden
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

```jadpo check project=e-theme-css-invalid file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-css-invalid file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-css-invalid file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-css-invalid file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-css-invalid file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-css-invalid file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-css-invalid file=domains/repairs/journeys/book_repair.jadpo hidden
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

`app.css`:

```jadpo check project=e-theme-css-invalid file=app.css expect=theme.css_invalid
.primery {
    background: var(--text);
}
```

```text output
error: No page has the class `primery`
 --> app.css:1:1
  |
1 | .primery {
  | ^^^^^^^^ nothing it would style
  reason: Jadpo draws the pages, so their classes are its own, one for each journey, `.page-<journey>`, and those of the app's own components. A rule for any other does nothing.
  next: Write `.primary` (agent)
  rule: theme.css_invalid
  help: https://jadpo.dev/docs/errors/theme.css_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a class or a name is misspelt**, write the one it is close to:

```jadpo check project=e-theme-css-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-fixed file=domains/repairs/journeys/book_repair.jadpo hidden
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

`app.css`:

```jadpo check project=e-theme-css-invalid-fixed file=app.css
.primary {
    background: var(--text);
}
```

The classes are listed under [Your own
CSS](../language/22-pages.md#your-own-css). A page of the journey
`BookRepair` has `.page-book-repair`.

**If it comes from another site**, serve the file from one of the app's own
routes, and give its path:

```jadpo check project=e-theme-css-invalid-own file=app.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-css-invalid-own file=domains/repairs/journeys/book_repair.jadpo hidden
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

`app.css`:

```jadpo check project=e-theme-css-invalid-own file=app.css
main {
    background: url(/api/pictures/crest);
}
```

If a block isn't closed, add its `}`. If the app has no pages, remove `app.css`.

## Related

- [Your own CSS](../language/22-pages.md#your-own-css)
