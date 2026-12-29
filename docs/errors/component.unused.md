# `component.unused`

No page uses a component.

## Why Jadpo refuses it

A component is a part of its own domain's pages. One no page uses is never seen,
and what it shows and calls is checked against nothing.

## What it looks like

No page of the domain has `component: Piles`:

```jadpo check project=e-component-unused file=app.jadpo hidden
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

```jadpo check project=e-component-unused file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-unused file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-unused file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-unused file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-unused file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        each: "{title}"
        none: "No piles yet."
    }
}
```

```jadpo check project=e-component-unused file=domains/errands/pages/see_board.jadpo hidden
/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    each: {}
}
```

```jadpo check project=e-component-unused file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-unused file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.jadpo`:

```jadpo check project=e-component-unused file=domains/errands/components/piles.jadpo expect=component.unused
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```text output
error: No page uses `Piles`
 --> domains/errands/components/piles.jadpo:4:11
  |
4 | component Piles {
  |           ^^^^^ drawn nowhere
  reason: A component is a part of its own domain's pages, so one no page uses is never seen, and what it shows and calls is checked against nothing.
  next: Add `component: Piles` to a page in `domains/errands/pages/`, or remove its files (agent)
  rule: component.unused
  help: https://jadpo.dev/docs/errors/component.unused

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a page was meant to show it**, use it there, in place of `each:`:

```jadpo check project=e-component-unused-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-unused-fixed file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-unused-fixed file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-unused-fixed file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-unused-fixed file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-unused-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-unused-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-unused-fixed file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

```jadpo check project=e-component-unused-fixed file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/pages/see_board.jadpo`:

```jadpo check project=e-component-unused-fixed file=domains/errands/pages/see_board.jadpo
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

The page draws the component and its script runs there. A component nothing needs
any more is removed with its script and template.

## Related

- [An app's own components](../language/22-pages.md#an-apps-own-components)
