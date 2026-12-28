# `journey.button_invalid`

A page's button doesn't say which route it calls, or what it needs or how it looks isn't something a button has.

## Why Jadpo refuses it

A button calls one of the app's routes. What it waits for has to be something
the page was given, or the page couldn't tell when to let people press it.

## What it looks like

`stage` says where the parcel is, which is no yes or no.

```jadpo check project=e-journey-button-invalid file=app.jadpo hidden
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

```jadpo check project=e-journey-button-invalid file=domains/shop/types/parcel_stage.jadpo hidden
/// Where a parcel is.
type ParcelStage = Enum {
    packing
    ready
    collected
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/entities/parcel.jadpo hidden migrate=initial
use shop/types { ParcelStage }

/// Something to collect.
entity Parcel {
    id: Uuid
    packed: Bool
    note: Text?
    stage: ParcelStage

    lifecycle: {
        initial: {
            stage: ParcelStage.packing
        }
        transitions: {
            finish: {
                when: stage == ParcelStage.packing
                set: {
                    stage: ParcelStage.ready
                }
            }
            hand_over: {
                when: stage == ParcelStage.ready
                set: {
                    stage: ParcelStage.collected
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/failures/parcel_moved.jadpo hidden
/// Someone has already dealt with it.
type ParcelMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/failures/not_packed.jadpo hidden
/// Something is still to go in.
type NotPacked = Failure {
    kind: FailureKind.rejected
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/types/parcel_view.jadpo hidden
use shop/types { ParcelStage }

/// A parcel as its page shows it.
type ParcelView = Output {
    packed: Bool
    stage: ParcelStage
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/types/hand_over_input.jadpo hidden
/// Who took it.
type HandOverInput = Input {
    taken_by: Text
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/queries/find_parcel.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { ParcelView }

/// One parcel.
query find_parcel(parcel_id: Parcel.id) fails ParcelNotFound -> ParcelView {
    from: Parcel
    where: Parcel.id == parcel_id
    missing: ParcelNotFound
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/actions/mark_ready.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/failures { NotPacked, ParcelMoved }

/// Says a parcel can be collected.
action mark_ready(parcel_id: Parcel.id) fails NotPacked, ParcelMoved, ParcelNotFound {
    var parcel: Parcel = attempt Parcel.get(parcel_id)
    if (not parcel.packed) {
        reject NotPacked
    }
    attempt Parcel.finish(parcel) {
        conflict: {
            Parcel.finish: ParcelMoved
        }
    }
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/actions/hand_over.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { HandOverInput }
use shop/failures { ParcelMoved }

/// Gives a parcel to whoever came for it.
action hand_over(parcel_id: Parcel.id, input: HandOverInput) fails ParcelMoved, ParcelNotFound {
    attempt Parcel.update(parcel_id) {
        set: {
            note: input.taken_by
        }
    }
    attempt Parcel.hand_over(parcel_id) {
        conflict: {
            Parcel.hand_over: ParcelMoved
        }
    }
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/routes/api_parcels.jadpo hidden
use shop/entities { Parcel }
use shop/types { HandOverInput, ParcelView }
use shop/actions { hand_over, mark_ready }
use shop/queries { find_parcel }

/// Parcels.
routes ApiParcels {
    prefix: /api/parcels

    /// One parcel.
    GET /{parcel_id: Parcel.id} {
        authentication: RouteAuthentication.none
        output: ParcelView
        run: find_parcel(parcel_id)
    }

    /// Says it can be collected.
    POST /{parcel_id: Parcel.id}/ready {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: mark_ready(parcel_id)
    }

    /// Hands it over.
    POST /{parcel_id: Parcel.id}/hand-over {
        authentication: RouteAuthentication.none
        input: HandOverInput
        status: SuccessStatus.no_content
        run: hand_over(parcel_id, input)
    }
}
```

```jadpo check project=e-journey-button-invalid file=domains/shop/translations/en_gb.jadpo hidden
translations {
    follow_parcel: {
        stages: {
            packing: "Being packed" {
                actions: {
                    ready: "Ready to collect" {
                        needs: "Pack everything first."
                    }
                }
            }
            ready: "Ready to collect" {
                actions: {
                    hand_over: "Hand it over" {
                        fields: {
                            taken_by: "Who took it?"
                        }
                    }
                }
            }
            collected: "Collected"
        }
    }
    not_packed: "Something is still to go in."
    parcel_moved: "Someone has already dealt with this."
    parcel_not_found: "We can't find that parcel."
}
```

`domains/shop/journeys/follow_parcel.jadpo`:

```jadpo check project=e-journey-button-invalid file=domains/shop/journeys/follow_parcel.jadpo expect=journey.button_invalid
use shop/entities { Parcel }
use shop/types { ParcelView }

/// Someone collects a parcel.
journey FollowParcel {
    path: /parcels/{parcel_id}
    load: GET /api/parcels/{parcel_id}

    stages: Parcel.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
            actions: {
                ready: {
                    on_press: POST /api/parcels/{parcel_id}/ready
                    needs: ParcelView.stage
                }
            }
        }
        ready: {
            waits_for: {
                customer: 2d
            }
            actions: {
                hand_over: {
                    on_press: POST /api/parcels/{parcel_id}/hand-over
                    button: Button.secondary
                    fields: [taken_by]
                }
            }
        }
        collected: {
            ends: Ending.goal
        }
    }
}
```

```text output
error: `needs:` isn't something the page can check
 --> domains/shop/journeys/follow_parcel.jadpo:17:28
   |
17 |                     needs: ParcelView.stage
   |                            ^^^^^^^^^^^^^^^^ not a `Bool` the page has
  reason: A button waits for a yes-or-no field that the page's route returns, for the record or for every row of a list.
  next: Use `ParcelView.packed` (agent)
  rule: journey.button_invalid
  help: https://jadpo.dev/docs/errors/journey.button_invalid

check failed: 1 error, 13 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the page's route returns a yes or no that says when**, name it:

```jadpo check project=e-journey-button-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/types/parcel_stage.jadpo hidden
/// Where a parcel is.
type ParcelStage = Enum {
    packing
    ready
    collected
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/entities/parcel.jadpo hidden migrate=initial
use shop/types { ParcelStage }

/// Something to collect.
entity Parcel {
    id: Uuid
    packed: Bool
    note: Text?
    stage: ParcelStage

    lifecycle: {
        initial: {
            stage: ParcelStage.packing
        }
        transitions: {
            finish: {
                when: stage == ParcelStage.packing
                set: {
                    stage: ParcelStage.ready
                }
            }
            hand_over: {
                when: stage == ParcelStage.ready
                set: {
                    stage: ParcelStage.collected
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/failures/parcel_moved.jadpo hidden
/// Someone has already dealt with it.
type ParcelMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/failures/not_packed.jadpo hidden
/// Something is still to go in.
type NotPacked = Failure {
    kind: FailureKind.rejected
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/types/parcel_view.jadpo hidden
use shop/types { ParcelStage }

/// A parcel as its page shows it.
type ParcelView = Output {
    packed: Bool
    stage: ParcelStage
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/types/hand_over_input.jadpo hidden
/// Who took it.
type HandOverInput = Input {
    taken_by: Text
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/queries/find_parcel.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { ParcelView }

/// One parcel.
query find_parcel(parcel_id: Parcel.id) fails ParcelNotFound -> ParcelView {
    from: Parcel
    where: Parcel.id == parcel_id
    missing: ParcelNotFound
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/actions/mark_ready.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/failures { NotPacked, ParcelMoved }

/// Says a parcel can be collected.
action mark_ready(parcel_id: Parcel.id) fails NotPacked, ParcelMoved, ParcelNotFound {
    var parcel: Parcel = attempt Parcel.get(parcel_id)
    if (not parcel.packed) {
        reject NotPacked
    }
    attempt Parcel.finish(parcel) {
        conflict: {
            Parcel.finish: ParcelMoved
        }
    }
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/actions/hand_over.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { HandOverInput }
use shop/failures { ParcelMoved }

/// Gives a parcel to whoever came for it.
action hand_over(parcel_id: Parcel.id, input: HandOverInput) fails ParcelMoved, ParcelNotFound {
    attempt Parcel.update(parcel_id) {
        set: {
            note: input.taken_by
        }
    }
    attempt Parcel.hand_over(parcel_id) {
        conflict: {
            Parcel.hand_over: ParcelMoved
        }
    }
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/routes/api_parcels.jadpo hidden
use shop/entities { Parcel }
use shop/types { HandOverInput, ParcelView }
use shop/actions { hand_over, mark_ready }
use shop/queries { find_parcel }

/// Parcels.
routes ApiParcels {
    prefix: /api/parcels

    /// One parcel.
    GET /{parcel_id: Parcel.id} {
        authentication: RouteAuthentication.none
        output: ParcelView
        run: find_parcel(parcel_id)
    }

    /// Says it can be collected.
    POST /{parcel_id: Parcel.id}/ready {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: mark_ready(parcel_id)
    }

    /// Hands it over.
    POST /{parcel_id: Parcel.id}/hand-over {
        authentication: RouteAuthentication.none
        input: HandOverInput
        status: SuccessStatus.no_content
        run: hand_over(parcel_id, input)
    }
}
```

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/translations/en_gb.jadpo hidden
translations {
    follow_parcel: {
        stages: {
            packing: "Being packed" {
                actions: {
                    ready: "Ready to collect" {
                        needs: "Pack everything first."
                    }
                }
            }
            ready: "Ready to collect" {
                actions: {
                    hand_over: "Hand it over" {
                        fields: {
                            taken_by: "Who took it?"
                        }
                    }
                }
            }
            collected: "Collected"
        }
    }
    not_packed: "Something is still to go in."
    parcel_moved: "Someone has already dealt with this."
    parcel_not_found: "We can't find that parcel."
}
```

`domains/shop/journeys/follow_parcel.jadpo`:

```jadpo check project=e-journey-button-invalid-fixed file=domains/shop/journeys/follow_parcel.jadpo
use shop/entities { Parcel }
use shop/types { ParcelView }

/// Someone collects a parcel.
journey FollowParcel {
    path: /parcels/{parcel_id}
    load: GET /api/parcels/{parcel_id}

    stages: Parcel.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
            actions: {
                ready: {
                    on_press: POST /api/parcels/{parcel_id}/ready
                    needs: ParcelView.packed
                }
            }
        }
        ready: {
            waits_for: {
                customer: 2d
            }
            actions: {
                hand_over: {
                    on_press: POST /api/parcels/{parcel_id}/hand-over
                    button: Button.secondary
                    fields: [taken_by]
                }
            }
        }
        collected: {
            ends: Ending.goal
        }
    }
}
```

The button can be pressed once `packed` is true.

## Related

- [Buttons](../language/22-pages.md#buttons)
