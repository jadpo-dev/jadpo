# `component.use_invalid`

A page doesn't give a component what its declaration asks for, or gives it something else.

## Why Jadpo refuses it

A component's declaration says what it is given, which calls it makes and what
can be set about it. A page that uses it says which of the app's routes each call
is, so Jadpo can check that the route takes what the script sends.

## What it looks like

```jadpo check project=e-component-use-invalid file=app.jadpo hidden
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

```jadpo check project=e-component-use-invalid file=domains/errands/entities/pile.jadpo hidden
/// A pile of the board.
entity Pile {
    id: Uuid
    title: Text

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
use errands/types { PileView }
use errands/queries { see_piles }

/// The board.
routes ApiPiles {
    prefix: /api/piles

    /// Its piles.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PileView>
        run: see_piles()
    }
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
    settings: {
        piles_on_screen: 3
    }
}
```

```jadpo check project=e-component-use-invalid file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-use-invalid file=domains/errands/components/piles.js hidden
function start(el, { settings }) {
  el.style.columnCount = settings.piles_on_screen;
}
```

`domains/errands/pages/see_board.jadpo`:

```jadpo check project=e-component-use-invalid file=domains/errands/pages/see_board.jadpo expect=component.use_invalid
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles {
        settings: {
            piles_on_screen: "two"
        }
    }
}
```

```text output
error: `piles_on_screen` is a whole number
 --> domains/errands/pages/see_board.jadpo:9:30
  |
9 |             piles_on_screen: "two"
  |                              ^^^^^ another kind of value
  reason: The value in the component's declaration says what kind of value the script expects.
  next: Write a whole number (agent)
  rule: component.use_invalid
  help: https://jadpo.dev/docs/errors/component.use_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a setting has another kind of value**, give it the kind its declaration has:

```jadpo check project=e-component-use-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/entities/pile.jadpo hidden
/// A pile of the board.
entity Pile {
    id: Uuid
    title: Text

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
use errands/types { PileView }
use errands/queries { see_piles }

/// The board.
routes ApiPiles {
    prefix: /api/piles

    /// Its piles.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PileView>
        run: see_piles()
    }
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
    settings: {
        piles_on_screen: 3
    }
}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/components/piles.js hidden
function start(el, { settings }) {
  el.style.columnCount = settings.piles_on_screen;
}
```

`domains/errands/pages/see_board.jadpo`:

```jadpo check project=e-component-use-invalid-fixed file=domains/errands/pages/see_board.jadpo
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles {
        settings: {
            piles_on_screen: 2
        }
    }
}
```

The script is given 2 on this page, in place of the 3 in the declaration.

**When the page loads something else**, load a route that returns what the
component's `takes:` names.

**When a call is missing**, add it with its route:
`calls: { move: POST /api/errands/{errand_id}/move }`. The route has to take every
name the component sends, and the component has to send every one the route
needs.

## Related

- [An app's own components](../language/22-pages.md#an-apps-own-components)
