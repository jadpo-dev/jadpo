# `theme.value_raw`

An app's `app.css` writes a colour or a fixed size itself, where the app's design has names for them.

## Why Jadpo refuses it

An app looks like one app when its pages share a few colours and sizes. Each
one written out is a small difference nobody chose, and there are soon dozens.
Used by name, a colour changes everywhere at once and has a shade for dark
pages, and a size grows when a reader makes the text larger.

## What it looks like

```jadpo check project=e-theme-value-raw file=app.jadpo hidden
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

```jadpo check project=e-theme-value-raw file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-value-raw file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-value-raw file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-value-raw file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-value-raw file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-value-raw file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-value-raw file=domains/repairs/journeys/book_repair.jadpo hidden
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

```jadpo check project=e-theme-value-raw file=app.css expect=theme.value_raw
h1 {
    padding: 13px;
}
```

```text output
error: `13px` isn't one of the app's sizes
 --> app.css:2:14
  |
2 |     padding: 13px;
  |              ^^^^ a size of its own
  reason: Sizes used by name keep the pages' spacing even, and grow when a reader makes the text larger.
  next: Write `var(--size-12)`, the closest the app has, or name this size under `theme: { sizes: }` in `app.jadpo` (agent)
  rule: theme.value_raw
  help: https://jadpo.dev/docs/errors/theme.value_raw

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the closest one will do**, use its name:

```jadpo check project=e-theme-value-raw-near file=app.jadpo hidden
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

```jadpo check project=e-theme-value-raw-near file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-value-raw-near file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-value-raw-near file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-value-raw-near file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-value-raw-near file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-value-raw-near file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-value-raw-near file=domains/repairs/journeys/book_repair.jadpo hidden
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

```jadpo check project=e-theme-value-raw-near file=app.css
h1 {
    padding: var(--size-12);
}
```

The space around it is now 12 pixels, as it is elsewhere on the page.

**If the app needs this one**, name it in `theme:` in `app.jadpo`, for what it
is used for, and use that name:

```jadpo fragment
theme: {
    colours: {
        sale: {
            light: "#b3261e"
            dark: "#ff9a9a"
        }
    }
    sizes: {
        poster: 320
    }
}
```

```jadpo check project=e-theme-value-raw-named file=app.jadpo hidden
application {
    theme: {
        colours: {
            sale: {
                light: "#b3261e"
                dark: "#ff9a9a"
            }
        }
        sizes: {
            poster: 320
        }
    }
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

```jadpo check project=e-theme-value-raw-named file=domains/repairs/types/repair_stage.jadpo hidden
/// Where a repair is.
type RepairStage = Enum {
    booked
    mended
    cancelled
}
```

```jadpo check project=e-theme-value-raw-named file=domains/repairs/entities/repair.jadpo hidden migrate=initial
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

```jadpo check project=e-theme-value-raw-named file=domains/repairs/types/repair_view.jadpo hidden
use repairs/types { RepairStage }

/// A repair as its owner sees it.
type RepairView = Output {
    stage: RepairStage
}
```

```jadpo check project=e-theme-value-raw-named file=domains/repairs/queries/find_repair.jadpo hidden
use repairs/entities { Repair, RepairNotFound }
use repairs/types { RepairView }

/// One repair.
query find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {
    from: Repair
    where: Repair.id == repair_id
    missing: RepairNotFound
}
```

```jadpo check project=e-theme-value-raw-named file=domains/repairs/routes/api_repairs.jadpo hidden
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

```jadpo check project=e-theme-value-raw-named file=domains/repairs/translations/en_gb.jadpo hidden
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

```jadpo check project=e-theme-value-raw-named file=domains/repairs/journeys/book_repair.jadpo hidden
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

```jadpo check project=e-theme-value-raw-named file=app.css
h1 {
    color: var(--sale);
    max-width: var(--poster);
}
```

Words such as `inherit`, percentages, and lengths that follow the text or the
window, such as `60ch` and `50vw`, need no name. Nor does a line up to `3px`
wide.

## Related

- [Your own CSS](../language/22-pages.md#your-own-css)
- [Your own colours and sizes](../language/22-pages.md#your-own-colours-and-sizes)
