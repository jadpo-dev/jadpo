# `component.script_invalid`

A component's script has no `start`, or uses something its declaration doesn't list or a component can't have.

## Why Jadpo refuses it

A component's script is given an element, data, words, settings and the calls
its declaration lists, and works with those alone. Then a route's sign-in and
checks apply to everything it sends, nothing on the page is read as HTML, and
what it can reach is written in one place.

Jadpo reads the script without running it. This is a check and not a sandbox: a
script written to get round it can, so review one you didn't write.

## What it looks like

```jadpo check project=e-component-script-invalid file=app.jadpo hidden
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

```jadpo check project=e-component-script-invalid file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-script-invalid file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-script-invalid file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-script-invalid file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-script-invalid file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-script-invalid file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-script-invalid file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-script-invalid file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

`domains/errands/components/piles.js`:

```jadpo check project=e-component-script-invalid file=domains/errands/components/piles.js expect=component.script_invalid
function start(el) {
  el.addEventListener('click', () => fetch('/api/piles'));
}
```

```text output
error: A component can't use `fetch`
 --> domains/errands/components/piles.js:2:38
  |
2 |   el.addEventListener('click', () => fetch('/api/piles'));
  |                                      ^^^^^ not for a component
  reason: A component reaches the app only through `call`, so every request is one the page lists, with its sign-in, limits and refusals.
  next: List the call in the component's `calls:` and use `call.<name>({ ... })` (agent)
  rule: component.script_invalid
  help: https://jadpo.dev/docs/errors/component.script_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the script reads what the page already loads**, take it from `data`:

```jadpo check project=e-component-script-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/components/piles.html hidden
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

`domains/errands/components/piles.js`:

```jadpo check project=e-component-script-invalid-fixed file=domains/errands/components/piles.js
function start(el, { data }) {
  el.addEventListener('click', () => { el.title = data[0]?.title ?? ''; });
}
```

Nothing is asked for a second time.

**To change something**, list the call in `calls:` and use `call.<name>`.

**To put text on the page**, use `textContent`, or make an element with
`document.createElement`.

**To take a call, a word or a setting**, write its name where it is used:
`call.move(...)`, never `call` by itself.

## Related

- [An app's own components](../language/22-pages.md#an-apps-own-components)
