# `component.declaration_invalid`

A component's declaration doesn't say what it is given, what a call sends or what a setting is.

## Why Jadpo refuses it

Everything between a page and a component's script is written in the
declaration, so both sides can be checked against it. What it leaves unclear
would only be found out in someone's browser.

A setting is sent to the browser as it is written. It is a whole number, text,
`true` or `false`, and never read from `config`, which may hold a secret.

## What it looks like

```jadpo check project=e-component-declaration-invalid file=app.jadpo hidden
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

```jadpo check project=e-component-declaration-invalid file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-declaration-invalid file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-declaration-invalid file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-declaration-invalid file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-declaration-invalid file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-declaration-invalid file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-declaration-invalid file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-declaration-invalid file=domains/errands/components/piles.js hidden
function start(el, { settings }) {
  el.style.columnCount = settings.piles_on_screen;
}
```

`domains/errands/components/piles.jadpo`:

```jadpo check project=e-component-declaration-invalid file=domains/errands/components/piles.jadpo expect=component.declaration_invalid
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
    settings: {
        piles_on_screen: 2.5
    }
}
```

```text output
error: `piles_on_screen` isn't a whole number, text, `true` or `false`
 --> domains/errands/components/piles.jadpo:7:26
  |
7 |         piles_on_screen: 2.5
  |                          ^^^ can't be set to this
  reason: A setting is sent to the browser as it is written here, so it is never worked out or read from `config`, which may hold a secret.
  next: Write the value itself, such as `piles_on_screen: 3` (agent)
  rule: component.declaration_invalid
  help: https://jadpo.dev/docs/errors/component.declaration_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a setting is refused**, write the value itself, one the script can use as
it is:

```jadpo check project=e-component-declaration-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/components/piles.js hidden
function start(el, { settings }) {
  el.style.columnCount = settings.piles_on_screen;
}
```

`domains/errands/components/piles.jadpo`:

```jadpo check project=e-component-declaration-invalid-fixed file=domains/errands/components/piles.jadpo
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
    settings: {
        piles_on_screen: 3
    }
}
```

The page may give another value of the same kind, and the script reads whichever
it is as `settings.piles_on_screen`.

**For `takes:`**, name the `Output` the page's route returns, in `[ ]` when it
returns a list.

**For `calls:`**, list the names each call sends, once each:
`move: [errand_id, pile_id]`.

## Related

- [An app's own components](../language/22-pages.md#an-apps-own-components)
