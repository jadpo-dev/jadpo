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

On a board, a button with no `at:` is on every card, whatever stage it is at:

```jadpo check project=e-board-button-stage file=app.jadpo hidden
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

```jadpo check project=e-board-button-stage file=domains/cycles/types/overhaul_stage.jadpo hidden
/// Where an overhaul is.
type OverhaulStage = Enum {
    queued
    underway
    mended
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/entities/overhaul.jadpo hidden
use cycles/types { OverhaulStage }

/// A bicycle to put right.
entity Overhaul {
    id: Uuid
    cyclist: Text
    due: CalendarDate
    stage: OverhaulStage

    lifecycle: {
        initial: {
            stage: OverhaulStage.queued
        }
        transitions: {
            begin: {
                when: stage == OverhaulStage.queued
                set: {
                    stage: OverhaulStage.underway
                }
            }
            sign_off: {
                when: stage == OverhaulStage.underway
                set: {
                    stage: OverhaulStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/entities/bike_part.jadpo hidden migrate=initial
use cycles/entities { Overhaul }

/// A part an overhaul needs.
entity BikePart {
    id: Uuid
    overhaul_id: Overhaul.id {
        on_delete: OnDelete.cascade
    }
    label: Text
    fitted: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/types/bike_part_row.jadpo hidden
use cycles/entities { BikePart }

/// A part on a card.
type BikePartRow = Output {
    pick: [BikePart.id, BikePart.label, BikePart.fitted]
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/types/overhaul_row.jadpo hidden
use cycles/entities { Overhaul }
use cycles/types { BikePartRow }

/// An overhaul on the board.
type OverhaulRow = Output {
    pick: [Overhaul.id, Overhaul.cyclist, Overhaul.due, Overhaul.stage]
    bike_parts: List<BikePartRow>
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/queries/overhauls_to_do.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }

/// The overhauls the workshop has, soonest first.
query overhauls_to_do() -> List<OverhaulRow> {
    from: Overhaul
    order: [Overhaul.due asc]
    limit: 200
    include: {
        bike_parts: {
            via: BikePart.overhaul_id
            order: [BikePart.label asc]
            limit: 20
        }
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/failures/overhaul_moved.jadpo hidden
/// Someone else moved it on first.
type OverhaulMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/actions/begin_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Starts an overhaul.
action begin_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.begin(overhaul_id) {
        conflict: {
            Overhaul.begin: OverhaulMoved
        }
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/actions/sign_off_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Says an overhaul is done.
action sign_off_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.sign_off(overhaul_id) {
        conflict: {
            Overhaul.sign_off: OverhaulMoved
        }
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/actions/fit_bike_part.jadpo hidden migrate=initial
use cycles/entities { BikePart, BikePartNotFound }

/// Says a part is on the bicycle.
action fit_bike_part(bike_part_id: BikePart.id) fails BikePartNotFound {
    attempt BikePart.update(bike_part_id) {
        set: {
            fitted: true
        }
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/routes/api_overhauls.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }
use cycles/actions { begin_overhaul, fit_bike_part, sign_off_overhaul }
use cycles/queries { overhauls_to_do }

/// Overhauls.
routes ApiOverhauls {
    prefix: /api/overhauls

    /// What the workshop has to do.
    GET / {
        authentication: RouteAuthentication.none
        output: List<OverhaulRow>
        run: overhauls_to_do()
    }

    /// Starts one.
    POST /{overhaul_id: Overhaul.id}/begin {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: begin_overhaul(overhaul_id)
    }

    /// Says one is done.
    POST /{overhaul_id: Overhaul.id}/sign-off {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: sign_off_overhaul(overhaul_id)
    }

    /// Says a part is on.
    POST /bike_parts/{bike_part_id: BikePart.id}/fit {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: fit_bike_part(bike_part_id)
    }
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/translations/en_gb.jadpo hidden
translations {
    workshop_board: "Workshop" {
        all: "All"
        sort: "Sort by" {
            due: "Due first"
            cyclist: "Name"
        }
        card: "{cyclist}'s bicycle"
        show: {
            stage: "Stage"
            due: "Due"
        }
        each: "{label}" {
            show: {
                fitted: "Fitted"
            }
            actions: {
                fit: "Fit the {label}"
            }
        }
        actions: {
            begin: "Begin"
            sign_off: "Sign off" {
                needs: "Fit every part first."
            }
        }
        none: "Nothing to put right."
    }
    overhaul_stage: {
        queued: "Waiting"
        underway: "On the stand"
        mended: "Ready to collect"
    }
    overhaul_moved: "Someone has already moved this one on."
    overhaul_not_found: "That overhaul is gone."
    bike_part_not_found: "That part is gone."
}
```

```jadpo check project=e-board-button-stage file=domains/cycles/pages/workshop_board.jadpo expect=journey.button_stage
use cycles/types { BikePartRow, OverhaulRow, OverhaulStage }

/// What the workshop has to put right.
board WorkshopBoard {
    path: /workshop
    load: GET /api/overhauls
    count: OverhaulRow.stage
    sort: {
        due: [OverhaulRow.due asc]
        cyclist: [OverhaulRow.cyclist asc]
    }
    show: [stage, due]
    rows: OverhaulRow.bike_parts
    each: {
        show: [fitted]
        actions: {
            fit: {
                on_press: POST /api/overhauls/bike_parts/{bike_part_id}/fit
                at: OverhaulStage.underway
                button: Button.secondary
            }
        }
    }
    actions: {
        begin: {
            on_press: POST /api/overhauls/{overhaul_id}/begin
        }
        sign_off: {
            on_press: POST /api/overhauls/{overhaul_id}/sign-off
            at: OverhaulStage.underway
            needs: BikePartRow.fitted
        }
    }
}
```

```text output
error: `begin` can never work at `underway` and `mended`
 --> domains/cycles/pages/workshop_board.jadpo:26:23
   |
26 |             on_press: POST /api/overhauls/{overhaul_id}/begin
   |                       ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ always refused there
  reason: `POST /api/overhauls/{overhaul_id}/begin` moves the `Overhaul` on, and its lifecycle doesn't let it from there.
  next: Write `at: OverhaulStage.queued` (agent)
  rule: journey.button_stage
  help: https://jadpo.dev/docs/errors/journey.button_stage

check failed: 1 error, 14 files
```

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

**On a board**, name the stage the button is for in `at:`, or a list of them:

```jadpo check project=e-board-button-stage-fixed file=app.jadpo hidden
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

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/types/overhaul_stage.jadpo hidden
/// Where an overhaul is.
type OverhaulStage = Enum {
    queued
    underway
    mended
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/entities/overhaul.jadpo hidden
use cycles/types { OverhaulStage }

/// A bicycle to put right.
entity Overhaul {
    id: Uuid
    cyclist: Text
    due: CalendarDate
    stage: OverhaulStage

    lifecycle: {
        initial: {
            stage: OverhaulStage.queued
        }
        transitions: {
            begin: {
                when: stage == OverhaulStage.queued
                set: {
                    stage: OverhaulStage.underway
                }
            }
            sign_off: {
                when: stage == OverhaulStage.underway
                set: {
                    stage: OverhaulStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/entities/bike_part.jadpo hidden migrate=initial
use cycles/entities { Overhaul }

/// A part an overhaul needs.
entity BikePart {
    id: Uuid
    overhaul_id: Overhaul.id {
        on_delete: OnDelete.cascade
    }
    label: Text
    fitted: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/types/bike_part_row.jadpo hidden
use cycles/entities { BikePart }

/// A part on a card.
type BikePartRow = Output {
    pick: [BikePart.id, BikePart.label, BikePart.fitted]
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/types/overhaul_row.jadpo hidden
use cycles/entities { Overhaul }
use cycles/types { BikePartRow }

/// An overhaul on the board.
type OverhaulRow = Output {
    pick: [Overhaul.id, Overhaul.cyclist, Overhaul.due, Overhaul.stage]
    bike_parts: List<BikePartRow>
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/queries/overhauls_to_do.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }

/// The overhauls the workshop has, soonest first.
query overhauls_to_do() -> List<OverhaulRow> {
    from: Overhaul
    order: [Overhaul.due asc]
    limit: 200
    include: {
        bike_parts: {
            via: BikePart.overhaul_id
            order: [BikePart.label asc]
            limit: 20
        }
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/failures/overhaul_moved.jadpo hidden
/// Someone else moved it on first.
type OverhaulMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/actions/begin_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Starts an overhaul.
action begin_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.begin(overhaul_id) {
        conflict: {
            Overhaul.begin: OverhaulMoved
        }
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/actions/sign_off_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Says an overhaul is done.
action sign_off_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.sign_off(overhaul_id) {
        conflict: {
            Overhaul.sign_off: OverhaulMoved
        }
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/actions/fit_bike_part.jadpo hidden migrate=initial
use cycles/entities { BikePart, BikePartNotFound }

/// Says a part is on the bicycle.
action fit_bike_part(bike_part_id: BikePart.id) fails BikePartNotFound {
    attempt BikePart.update(bike_part_id) {
        set: {
            fitted: true
        }
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/routes/api_overhauls.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }
use cycles/actions { begin_overhaul, fit_bike_part, sign_off_overhaul }
use cycles/queries { overhauls_to_do }

/// Overhauls.
routes ApiOverhauls {
    prefix: /api/overhauls

    /// What the workshop has to do.
    GET / {
        authentication: RouteAuthentication.none
        output: List<OverhaulRow>
        run: overhauls_to_do()
    }

    /// Starts one.
    POST /{overhaul_id: Overhaul.id}/begin {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: begin_overhaul(overhaul_id)
    }

    /// Says one is done.
    POST /{overhaul_id: Overhaul.id}/sign-off {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: sign_off_overhaul(overhaul_id)
    }

    /// Says a part is on.
    POST /bike_parts/{bike_part_id: BikePart.id}/fit {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: fit_bike_part(bike_part_id)
    }
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/translations/en_gb.jadpo hidden
translations {
    workshop_board: "Workshop" {
        all: "All"
        sort: "Sort by" {
            due: "Due first"
            cyclist: "Name"
        }
        card: "{cyclist}'s bicycle"
        show: {
            stage: "Stage"
            due: "Due"
        }
        each: "{label}" {
            show: {
                fitted: "Fitted"
            }
            actions: {
                fit: "Fit the {label}"
            }
        }
        actions: {
            begin: "Begin"
            sign_off: "Sign off" {
                needs: "Fit every part first."
            }
        }
        none: "Nothing to put right."
    }
    overhaul_stage: {
        queued: "Waiting"
        underway: "On the stand"
        mended: "Ready to collect"
    }
    overhaul_moved: "Someone has already moved this one on."
    overhaul_not_found: "That overhaul is gone."
    bike_part_not_found: "That part is gone."
}
```

```jadpo check project=e-board-button-stage-fixed file=domains/cycles/pages/workshop_board.jadpo
use cycles/types { BikePartRow, OverhaulRow, OverhaulStage }

/// What the workshop has to put right.
board WorkshopBoard {
    path: /workshop
    load: GET /api/overhauls
    count: OverhaulRow.stage
    sort: {
        due: [OverhaulRow.due asc]
        cyclist: [OverhaulRow.cyclist asc]
    }
    show: [stage, due]
    rows: OverhaulRow.bike_parts
    each: {
        show: [fitted]
        actions: {
            fit: {
                on_press: POST /api/overhauls/bike_parts/{bike_part_id}/fit
                at: OverhaulStage.underway
                button: Button.secondary
            }
        }
    }
    actions: {
        begin: {
            on_press: POST /api/overhauls/{overhaul_id}/begin
            at: OverhaulStage.queued
        }
        sign_off: {
            on_press: POST /api/overhauls/{overhaul_id}/sign-off
            at: OverhaulStage.underway
            needs: BikePartRow.fitted
        }
    }
}
```

`begin` is now only on the cards that are waiting.

## Related

- [Buttons](../language/22-pages.md#buttons)
- [Boards](../language/22-pages.md#boards)
- [Lifecycle](../language/05-data.md#lifecycle)
