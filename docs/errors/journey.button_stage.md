# `journey.button_stage`

A page shows a button at a stage its action can't move the record on from.

## Why Jadpo refuses it

A lifecycle says which stage each move starts from. A button whose only moves
start somewhere else would be refused every time it was pressed.

## What it looks like

`hand_over` starts only from `ready`, and the button is at `packing`.

```jadpo check project=e-journey-button-stage file=app.jadpo hidden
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

```jadpo check project=e-journey-button-stage file=domains/shop/types/parcel_stage.jadpo hidden
/// Where a parcel is.
type ParcelStage = Enum {
    packing
    ready
    collected
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/entities/parcel.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-button-stage file=domains/shop/failures/parcel_moved.jadpo hidden
/// Someone has already dealt with it.
type ParcelMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/failures/not_packed.jadpo hidden
/// Something is still to go in.
type NotPacked = Failure {
    kind: FailureKind.rejected
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/types/parcel_view.jadpo hidden
use shop/types { ParcelStage }

/// A parcel as its page shows it.
type ParcelView = Output {
    packed: Bool
    stage: ParcelStage
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/types/hand_over_input.jadpo hidden
/// Who took it.
type HandOverInput = Input {
    taken_by: Text
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/queries/find_parcel.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { ParcelView }

/// One parcel.
query find_parcel(parcel_id: Parcel.id) fails ParcelNotFound -> ParcelView {
    from: Parcel
    where: Parcel.id == parcel_id
    missing: ParcelNotFound
}
```

```jadpo check project=e-journey-button-stage file=domains/shop/actions/mark_ready.jadpo hidden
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

```jadpo check project=e-journey-button-stage file=domains/shop/actions/hand_over.jadpo hidden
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

```jadpo check project=e-journey-button-stage file=domains/shop/routes/api_parcels.jadpo hidden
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

```jadpo check project=e-journey-button-stage file=domains/shop/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-button-stage file=domains/shop/journeys/follow_parcel.jadpo expect=journey.button_stage
use shop/entities { Parcel }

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
                    on_press: POST /api/parcels/{parcel_id}/hand-over
                    fields: [taken_by]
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
error: `ready` can never work at `packing`
 --> domains/shop/journeys/follow_parcel.jadpo:15:31
   |
15 |                     on_press: POST /api/parcels/{parcel_id}/hand-over
   |                               ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ always refused here
  reason: `POST /api/parcels/{parcel_id}/hand-over` makes `Parcel.hand_over`, whose `when:` doesn't hold while the record is at `packing`.
  next: Move `ready` to a stage where it can run, or change the lifecycle's `when:` (agent)
  rule: journey.button_stage
  help: https://jadpo.dev/docs/errors/journey.button_stage

check failed: 1 error, 13 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the button calls the wrong route**, name the one that works at this
stage:

```jadpo check project=e-journey-button-stage-fixed file=app.jadpo hidden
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/types/parcel_stage.jadpo hidden
/// Where a parcel is.
type ParcelStage = Enum {
    packing
    ready
    collected
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/entities/parcel.jadpo hidden migrate=initial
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/failures/parcel_moved.jadpo hidden
/// Someone has already dealt with it.
type ParcelMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/failures/not_packed.jadpo hidden
/// Something is still to go in.
type NotPacked = Failure {
    kind: FailureKind.rejected
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/types/parcel_view.jadpo hidden
use shop/types { ParcelStage }

/// A parcel as its page shows it.
type ParcelView = Output {
    packed: Bool
    stage: ParcelStage
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/types/hand_over_input.jadpo hidden
/// Who took it.
type HandOverInput = Input {
    taken_by: Text
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/queries/find_parcel.jadpo hidden
use shop/entities { Parcel, ParcelNotFound }
use shop/types { ParcelView }

/// One parcel.
query find_parcel(parcel_id: Parcel.id) fails ParcelNotFound -> ParcelView {
    from: Parcel
    where: Parcel.id == parcel_id
    missing: ParcelNotFound
}
```

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/actions/mark_ready.jadpo hidden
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/actions/hand_over.jadpo hidden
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/routes/api_parcels.jadpo hidden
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/translations/en_gb.jadpo hidden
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

```jadpo check project=e-journey-button-stage-fixed file=domains/shop/journeys/follow_parcel.jadpo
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

Each button now makes a move its stage allows. If the move should be allowed
from there, change the transition's `when:` instead.

## Related

- [Buttons](../language/22-pages.md#buttons)
- [Lifecycle](../language/05-data.md#lifecycle)
