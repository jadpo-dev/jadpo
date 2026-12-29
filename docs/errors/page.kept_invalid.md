# `page.kept_invalid`

What `keeps:` has each browser hold between visits can't be made, kept or used as written.

## Why Jadpo refuses it

A browser keeps the `id` of a record it made without anyone signing in. If the
route that makes one asks for something, or nothing takes what is kept, the
first press on a page would fail for everybody.

## What it looks like

```jadpo check project=e-page-kept-invalid file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /api
        }
    }
}
```

`app.jadpo`:

```jadpo check project=e-page-kept-invalid file=domains/picnic/entities/hamper.jadpo hidden
/// What someone is choosing.
entity Hamper {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-page-kept-invalid file=domains/picnic/types/hamper_made.jadpo hidden
use picnic/entities { Hamper }

/// A new hamper.
type HamperMade = Output {
    id: Hamper.id
}
```

```jadpo check project=e-page-kept-invalid file=domains/picnic/actions/start_hamper.jadpo hidden
use picnic/entities { Hamper }
use picnic/types { HamperMade }

/// Makes an empty hamper.
action start_hamper() -> HamperMade {
    return HamperMade {
        id: Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
    }
}
```

```jadpo check project=e-page-kept-invalid file=domains/picnic/actions/clear_hamper.jadpo hidden
use picnic/entities { Hamper }

/// Takes everything out.
action clear_hamper(hamper_id: Hamper.id) -> Unit {}
```

```jadpo check project=e-page-kept-invalid file=policy.jadpo hidden
use picnic

policy {
    actions: {
        picnic.clear_hamper: [Access.public]
        picnic.start_hamper: [Access.public]
    }
}
```

```jadpo check project=e-page-kept-invalid file=domains/picnic/routes/api_hampers.jadpo hidden migrate=initial
use picnic/entities { Hamper }
use picnic/types { HamperMade }
use picnic/actions { clear_hamper, start_hamper }

/// Hampers.
routes ApiHampers {
    prefix: /api/hampers

    /// A new hamper.
    POST / {
        authentication: RouteAuthentication.none
        output: HamperMade
        run: start_hamper()
    }

    /// Takes everything out.
    POST /{hamper_id: Hamper.id}/clear {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: clear_hamper(hamper_id)
    }
}
```

```jadpo check project=e-page-kept-invalid file=app.jadpo expect=page.kept_invalid
application {
    apis: {
        main: {
            prefix: /api
        }
    }
    keeps: {
        hamper: {
            made_by: POST /api/hampers
            lasts: 30d
        }
    }
}
```

```text output
error: No route has `{hamper}` in its path
 --> app.jadpo:8:9
  |
8 |         hamper: {
  |         ^^^^^^ fills nothing
  reason: What is kept fills the placeholder of its name in the routes a page calls.
  next: Call it `hamper_id`, as the routes do (agent)
  rule: page.kept_invalid
  help: https://jadpo.dev/docs/errors/page.kept_invalid

check failed: 1 error, 7 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If no route has the placeholder**, call what is kept what the routes do:

```jadpo check project=e-page-kept-invalid-fixed file=domains/picnic/entities/hamper.jadpo hidden
/// What someone is choosing.
entity Hamper {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-page-kept-invalid-fixed file=domains/picnic/types/hamper_made.jadpo hidden
use picnic/entities { Hamper }

/// A new hamper.
type HamperMade = Output {
    id: Hamper.id
}
```

```jadpo check project=e-page-kept-invalid-fixed file=domains/picnic/actions/start_hamper.jadpo hidden
use picnic/entities { Hamper }
use picnic/types { HamperMade }

/// Makes an empty hamper.
action start_hamper() -> HamperMade {
    return HamperMade {
        id: Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
    }
}
```

```jadpo check project=e-page-kept-invalid-fixed file=domains/picnic/actions/clear_hamper.jadpo hidden
use picnic/entities { Hamper }

/// Takes everything out.
action clear_hamper(hamper_id: Hamper.id) -> Unit {}
```

```jadpo check project=e-page-kept-invalid-fixed file=policy.jadpo hidden
use picnic

policy {
    actions: {
        picnic.clear_hamper: [Access.public]
        picnic.start_hamper: [Access.public]
    }
}
```

```jadpo check project=e-page-kept-invalid-fixed file=domains/picnic/routes/api_hampers.jadpo hidden
use picnic/entities { Hamper }
use picnic/types { HamperMade }
use picnic/actions { clear_hamper, start_hamper }

/// Hampers.
routes ApiHampers {
    prefix: /api/hampers

    /// A new hamper.
    POST / {
        authentication: RouteAuthentication.none
        output: HamperMade
        run: start_hamper()
    }

    /// Takes everything out.
    POST /{hamper_id: Hamper.id}/clear {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: clear_hamper(hamper_id)
    }
}
```

```jadpo check project=e-page-kept-invalid-fixed file=app.jadpo migrate=initial
application {
    apis: {
        main: {
            prefix: /api
        }
    }
    keeps: {
        hamper_id: {
            made_by: POST /api/hampers
            lasts: 30d
        }
    }
}
```

Every page's `{hamper_id}` that its own address doesn't give now comes from
what the browser keeps.

If the route that makes one needs something, name one that takes nothing, or
give each field of its input a `default:`. If it needs someone signed in, the
record doesn't belong in a browser: find it by the person instead, in a route
that has them as its caller.

## Related

- [Kept between visits](../language/22-pages.md#kept-between-visits)
