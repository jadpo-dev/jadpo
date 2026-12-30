# `journey.form_file`

A form or a button asks for a file and doesn't name a route that gives it somewhere to go.

## Why Jadpo refuses it

A file is kept in a store, in a place one of your actions gives it: an upload
slot. The route that gives the slot also says who may send a file, and how
often. So the page has to know which route that is, and be able to call it.

## What it looks like

The form asks for a photo and doesn't say where it goes.

```jadpo check project=e-journey-form-file file=app.jadpo hidden
application {
    connections: {
        photos: {
            driver: Driver.disk
            path: "/var/lib/council/photos"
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

```jadpo check project=e-journey-form-file file=domains/streets/types/report_stage.jadpo hidden
/// Where a report is.
type ReportStage = Enum {
    sent
    mended
}
```

```jadpo check project=e-journey-form-file file=domains/streets/entities/pothole.jadpo hidden
use streets/types { ReportStage }

/// A hole in the road that someone pothole.
entity Pothole {
    id: Uuid
    street: Text
    photo: File {
        store: photos
        max_size: 10mb
        types: [FileType.jpeg, FileType.png]
    }
    stage: ReportStage

    lifecycle: {
        initial: {
            stage: ReportStage.sent
        }
        transitions: {
            mend: {
                when: stage == ReportStage.sent
                set: {
                    stage: ReportStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-file file=domains/streets/types/new_pothole.jadpo hidden
/// What someone sends to report a pothole.
type NewPothole = Input {
    street: Text
    photo: FileUpload
}
```

```jadpo check project=e-journey-form-file file=domains/streets/types/pothole_view.jadpo hidden
use streets/entities { Pothole }

/// A reported pothole.
type PotholeView = Output {
    pick: [Pothole.id, Pothole.street, Pothole.photo, Pothole.stage]
}
```

```jadpo check project=e-journey-form-file file=domains/streets/queries/find_pothole.jadpo hidden
use streets/entities { Pothole, PotholeNotFound }
use streets/types { PotholeView }

/// One pothole.
query find_pothole(pothole_id: Pothole.id) fails PotholeNotFound -> PotholeView {
    from: Pothole
    where: Pothole.id == pothole_id
    missing: PotholeNotFound
}
```

```jadpo check project=e-journey-form-file file=domains/streets/actions/photo_slot.jadpo hidden
use streets/entities { Pothole }

/// Where a photo of a pothole goes.
action photo_slot() -> UploadSlot {
    return Pothole.photo_upload()
}
```

```jadpo check project=e-journey-form-file file=domains/streets/actions/report_pothole.jadpo hidden migrate=initial
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }

/// Keeps what someone reports.
action report_pothole(input: NewPothole) -> PotholeView {
    var pothole: Pothole = Pothole.create {
        set: {
            street: input.street
            photo: input.photo
        }
    }
    return PotholeView {
        id: pothole.id
        street: pothole.street
        photo: pothole.photo
        stage: pothole.stage
    }
}
```

```jadpo check project=e-journey-form-file file=domains/streets/routes/api_potholes.jadpo hidden
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }
use streets/actions { photo_slot, report_pothole }
use streets/queries { find_pothole }

/// Potholes.
routes ApiPotholes {
    prefix: /api/potholes

    /// Where a photo goes: ten a minute from one address.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 10
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: photo_slot()
    }

    /// Reports one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewPothole
        output: PotholeView
        run: report_pothole(input)
    }

    /// One of them.
    GET /{pothole_id: Pothole.id} {
        authentication: RouteAuthentication.none
        output: PotholeView
        run: find_pothole(pothole_id)
    }
}
```

```jadpo check project=e-journey-form-file file=domains/streets/translations/en_gb.jadpo hidden
translations {
    mend_road: {
        form: {
            steps: {
                pothole: "Where is it?" {
                    fields: {
                        street: "Street"
                        photo: "A photo of it"
                    }
                }
            }
            check: "Check your report" {
                send: "Send it"
            }
        }
        stages: {
            sent: "We'll mend it"
            mended: "It's mended"
        }
    }
    pothole_not_found: "We can't find that report."
}
```

`domains/streets/journeys/mend_road.jadpo`:

```jadpo check project=e-journey-form-file file=domains/streets/journeys/mend_road.jadpo expect=journey.form_file
use streets/entities { Pothole }

/// Someone reports a pothole and hears when it is mended.
journey MendRoad {
    path: /potholes/{pothole_id}
    load: GET /api/potholes/{pothole_id}

    form: {
        on_submit: POST /api/potholes
        steps: {
            pothole: {
                fields: {
                    street: {}
                    photo: {}
                }
            }
        }
    }

    stages: Pothole.stage {
        sent: {
            waits_for: {
                council: 14d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

```text output
error: Nothing says where `photo` goes
 --> domains/streets/journeys/mend_road.jadpo:14:21
   |
14 |                     photo: {}
   |                     ^^^^^ no route gives it a slot
  reason: A file goes to a slot, which one of the app's own routes gives, so that route says who may send one and how often.
  next: Write `photo: { from: POST /<path> }` in a `fields: { }` block (agent)
  rule: journey.form_file
  help: https://jadpo.dev/docs/errors/journey.form_file

check failed: 1 error, 11 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a route gives a slot**, name it in `from:`:

```jadpo check project=e-journey-form-file-fixed file=app.jadpo hidden
application {
    connections: {
        photos: {
            driver: Driver.disk
            path: "/var/lib/council/photos"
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

```jadpo check project=e-journey-form-file-fixed file=domains/streets/types/report_stage.jadpo hidden
/// Where a report is.
type ReportStage = Enum {
    sent
    mended
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/entities/pothole.jadpo hidden
use streets/types { ReportStage }

/// A hole in the road that someone pothole.
entity Pothole {
    id: Uuid
    street: Text
    photo: File {
        store: photos
        max_size: 10mb
        types: [FileType.jpeg, FileType.png]
    }
    stage: ReportStage

    lifecycle: {
        initial: {
            stage: ReportStage.sent
        }
        transitions: {
            mend: {
                when: stage == ReportStage.sent
                set: {
                    stage: ReportStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/types/new_pothole.jadpo hidden
/// What someone sends to report a pothole.
type NewPothole = Input {
    street: Text
    photo: FileUpload
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/types/pothole_view.jadpo hidden
use streets/entities { Pothole }

/// A reported pothole.
type PotholeView = Output {
    pick: [Pothole.id, Pothole.street, Pothole.photo, Pothole.stage]
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/queries/find_pothole.jadpo hidden
use streets/entities { Pothole, PotholeNotFound }
use streets/types { PotholeView }

/// One pothole.
query find_pothole(pothole_id: Pothole.id) fails PotholeNotFound -> PotholeView {
    from: Pothole
    where: Pothole.id == pothole_id
    missing: PotholeNotFound
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/actions/photo_slot.jadpo hidden
use streets/entities { Pothole }

/// Where a photo of a pothole goes.
action photo_slot() -> UploadSlot {
    return Pothole.photo_upload()
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/actions/report_pothole.jadpo hidden migrate=initial
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }

/// Keeps what someone reports.
action report_pothole(input: NewPothole) -> PotholeView {
    var pothole: Pothole = Pothole.create {
        set: {
            street: input.street
            photo: input.photo
        }
    }
    return PotholeView {
        id: pothole.id
        street: pothole.street
        photo: pothole.photo
        stage: pothole.stage
    }
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/routes/api_potholes.jadpo hidden
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }
use streets/actions { photo_slot, report_pothole }
use streets/queries { find_pothole }

/// Potholes.
routes ApiPotholes {
    prefix: /api/potholes

    /// Where a photo goes: ten a minute from one address.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 10
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: photo_slot()
    }

    /// Reports one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewPothole
        output: PotholeView
        run: report_pothole(input)
    }

    /// One of them.
    GET /{pothole_id: Pothole.id} {
        authentication: RouteAuthentication.none
        output: PotholeView
        run: find_pothole(pothole_id)
    }
}
```

```jadpo check project=e-journey-form-file-fixed file=domains/streets/translations/en_gb.jadpo hidden
translations {
    mend_road: {
        form: {
            steps: {
                pothole: "Where is it?" {
                    fields: {
                        street: "Street"
                        photo: "A photo of it"
                    }
                }
            }
            check: "Check your report" {
                send: "Send it"
            }
        }
        stages: {
            sent: "We'll mend it"
            mended: "It's mended"
        }
    }
    pothole_not_found: "We can't find that report."
}
```

`domains/streets/journeys/mend_road.jadpo`:

```jadpo check project=e-journey-form-file-fixed file=domains/streets/journeys/mend_road.jadpo
use streets/entities { Pothole }

/// Someone reports a pothole and hears when it is mended.
journey MendRoad {
    path: /potholes/{pothole_id}
    load: GET /api/potholes/{pothole_id}

    form: {
        on_submit: POST /api/potholes
        steps: {
            pothole: {
                fields: {
                    street: {}
                    photo: {
                        from: POST /api/potholes/slots
                    }
                }
            }
        }
    }

    stages: Pothole.stage {
        sent: {
            waits_for: {
                council: 14d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

The page now offers a file picker, and sends the photo where that route says.

**If no route does**, write an action that returns the field's slot, and a
`POST` route that runs it, then name the route in `from:` as above:

```jadpo check project=e-journey-form-file-route file=app.jadpo hidden
application {
    connections: {
        photos: {
            driver: Driver.disk
            path: "/var/lib/council/photos"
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

```jadpo check project=e-journey-form-file-route file=domains/streets/types/report_stage.jadpo hidden
/// Where a report is.
type ReportStage = Enum {
    sent
    mended
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/entities/pothole.jadpo hidden
use streets/types { ReportStage }

/// A hole in the road that someone pothole.
entity Pothole {
    id: Uuid
    street: Text
    photo: File {
        store: photos
        max_size: 10mb
        types: [FileType.jpeg, FileType.png]
    }
    stage: ReportStage

    lifecycle: {
        initial: {
            stage: ReportStage.sent
        }
        transitions: {
            mend: {
                when: stage == ReportStage.sent
                set: {
                    stage: ReportStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/types/new_pothole.jadpo hidden
/// What someone sends to report a pothole.
type NewPothole = Input {
    street: Text
    photo: FileUpload
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/types/pothole_view.jadpo hidden
use streets/entities { Pothole }

/// A reported pothole.
type PotholeView = Output {
    pick: [Pothole.id, Pothole.street, Pothole.photo, Pothole.stage]
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/queries/find_pothole.jadpo hidden
use streets/entities { Pothole, PotholeNotFound }
use streets/types { PotholeView }

/// One pothole.
query find_pothole(pothole_id: Pothole.id) fails PotholeNotFound -> PotholeView {
    from: Pothole
    where: Pothole.id == pothole_id
    missing: PotholeNotFound
}
```

`domains/streets/actions/photo_slot.jadpo`:

```jadpo check project=e-journey-form-file-route file=domains/streets/actions/photo_slot.jadpo
use streets/entities { Pothole }

/// Where a photo of a pothole goes.
action photo_slot() -> UploadSlot {
    return Pothole.photo_upload()
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/actions/report_pothole.jadpo hidden migrate=initial
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }

/// Keeps what someone reports.
action report_pothole(input: NewPothole) -> PotholeView {
    var pothole: Pothole = Pothole.create {
        set: {
            street: input.street
            photo: input.photo
        }
    }
    return PotholeView {
        id: pothole.id
        street: pothole.street
        photo: pothole.photo
        stage: pothole.stage
    }
}
```

`domains/streets/routes/api_potholes.jadpo`:

```jadpo check project=e-journey-form-file-route file=domains/streets/routes/api_potholes.jadpo
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }
use streets/actions { photo_slot, report_pothole }
use streets/queries { find_pothole }

/// Potholes.
routes ApiPotholes {
    prefix: /api/potholes

    /// Where a photo goes: ten a minute from one address.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 10
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: photo_slot()
    }

    /// Reports one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewPothole
        output: PotholeView
        run: report_pothole(input)
    }

    /// One of them.
    GET /{pothole_id: Pothole.id} {
        authentication: RouteAuthentication.none
        output: PotholeView
        run: find_pothole(pothole_id)
    }
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/translations/en_gb.jadpo hidden
translations {
    mend_road: {
        form: {
            steps: {
                pothole: "Where is it?" {
                    fields: {
                        street: "Street"
                        photo: "A photo of it"
                    }
                }
            }
            check: "Check your report" {
                send: "Send it"
            }
        }
        stages: {
            sent: "We'll mend it"
            mended: "It's mended"
        }
    }
    pothole_not_found: "We can't find that report."
}
```

```jadpo check project=e-journey-form-file-route file=domains/streets/journeys/mend_road.jadpo hidden
use streets/entities { Pothole }

/// Someone reports a pothole and hears when it is mended.
journey MendRoad {
    path: /potholes/{pothole_id}
    load: GET /api/potholes/{pothole_id}

    form: {
        on_submit: POST /api/potholes
        steps: {
            pothole: {
                fields: {
                    street: {}
                    photo: {
                        from: POST /api/potholes/slots
                    }
                }
            }
        }
    }

    stages: Pothole.stage {
        sent: {
            waits_for: {
                council: 14d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

The route decides who may send a photo and how often. It takes no `input:`, and
needs nothing in its path that the page's address or the browser doesn't hold,
since the page calls it as the file arrives.

**If the field takes files over 100 MB**, lower its `max_size:`. Larger files go
[in parts](../language/16-built-in-services.md#large-uploads-go-in-parts), which
needs a client app of your own:

```jadpo check project=e-journey-form-file-size file=app.jadpo hidden
application {
    connections: {
        photos: {
            driver: Driver.disk
            path: "/var/lib/council/photos"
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

```jadpo check project=e-journey-form-file-size file=domains/streets/types/report_stage.jadpo hidden
/// Where a report is.
type ReportStage = Enum {
    sent
    mended
}
```

`domains/streets/entities/pothole.jadpo`:

```jadpo check project=e-journey-form-file-size file=domains/streets/entities/pothole.jadpo
use streets/types { ReportStage }

/// A hole in the road that someone pothole.
entity Pothole {
    id: Uuid
    street: Text
    photo: File {
        store: photos
        max_size: 10mb
        types: [FileType.jpeg, FileType.png]
    }
    stage: ReportStage

    lifecycle: {
        initial: {
            stage: ReportStage.sent
        }
        transitions: {
            mend: {
                when: stage == ReportStage.sent
                set: {
                    stage: ReportStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/types/new_pothole.jadpo hidden
/// What someone sends to report a pothole.
type NewPothole = Input {
    street: Text
    photo: FileUpload
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/types/pothole_view.jadpo hidden
use streets/entities { Pothole }

/// A reported pothole.
type PotholeView = Output {
    pick: [Pothole.id, Pothole.street, Pothole.photo, Pothole.stage]
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/queries/find_pothole.jadpo hidden
use streets/entities { Pothole, PotholeNotFound }
use streets/types { PotholeView }

/// One pothole.
query find_pothole(pothole_id: Pothole.id) fails PotholeNotFound -> PotholeView {
    from: Pothole
    where: Pothole.id == pothole_id
    missing: PotholeNotFound
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/actions/photo_slot.jadpo hidden
use streets/entities { Pothole }

/// Where a photo of a pothole goes.
action photo_slot() -> UploadSlot {
    return Pothole.photo_upload()
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/actions/report_pothole.jadpo hidden migrate=initial
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }

/// Keeps what someone reports.
action report_pothole(input: NewPothole) -> PotholeView {
    var pothole: Pothole = Pothole.create {
        set: {
            street: input.street
            photo: input.photo
        }
    }
    return PotholeView {
        id: pothole.id
        street: pothole.street
        photo: pothole.photo
        stage: pothole.stage
    }
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/routes/api_potholes.jadpo hidden
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }
use streets/actions { photo_slot, report_pothole }
use streets/queries { find_pothole }

/// Potholes.
routes ApiPotholes {
    prefix: /api/potholes

    /// Where a photo goes: ten a minute from one address.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 10
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: photo_slot()
    }

    /// Reports one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewPothole
        output: PotholeView
        run: report_pothole(input)
    }

    /// One of them.
    GET /{pothole_id: Pothole.id} {
        authentication: RouteAuthentication.none
        output: PotholeView
        run: find_pothole(pothole_id)
    }
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/translations/en_gb.jadpo hidden
translations {
    mend_road: {
        form: {
            steps: {
                pothole: "Where is it?" {
                    fields: {
                        street: "Street"
                        photo: "A photo of it"
                    }
                }
            }
            check: "Check your report" {
                send: "Send it"
            }
        }
        stages: {
            sent: "We'll mend it"
            mended: "It's mended"
        }
    }
    pothole_not_found: "We can't find that report."
}
```

```jadpo check project=e-journey-form-file-size file=domains/streets/journeys/mend_road.jadpo hidden
use streets/entities { Pothole }

/// Someone reports a pothole and hears when it is mended.
journey MendRoad {
    path: /potholes/{pothole_id}
    load: GET /api/potholes/{pothole_id}

    form: {
        on_submit: POST /api/potholes
        steps: {
            pothole: {
                fields: {
                    street: {}
                    photo: {
                        from: POST /api/potholes/slots
                    }
                }
            }
        }
    }

    stages: Pothole.stage {
        sent: {
            waits_for: {
                council: 14d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

The page now says "Up to 10 MB." beside the question, and refuses a larger file.

## Related

- [Sending a file](../language/22-pages.md#sending-a-file)
- [Uploading](../language/16-built-in-services.md#uploading)
