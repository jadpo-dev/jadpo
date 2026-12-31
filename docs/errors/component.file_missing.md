# `component.file_missing`

A component has no template beside it, or no script when it needs one, or one of those files belongs to no component.

## Why Jadpo refuses it

A component is files with one name: its declaration, its template, and a script
when it does something in the browser. The template is drawn on the server, so
the page can be read before the script runs and without it. `calls:` and
`settings:` are for the script, so a component with either needs one. A file
named after no component is used by nothing.

## What it looks like

`Piles` has a declaration and a script, and no template.

```jadpo check project=e-component-file-missing file=app.jadpo hidden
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

```jadpo check project=e-component-file-missing file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-file-missing file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-file-missing file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-file-missing file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-file-missing file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-file-missing file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-file-missing file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.jadpo`:

```jadpo check project=e-component-file-missing file=domains/errands/components/piles.jadpo expect=component.file_missing
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```text output
error: `Piles` has no template
 --> domains/errands/components/piles.jadpo:4:11
  |
4 | component Piles {
  |           ^^^^^ a file is missing
  reason: The template is drawn on the server, so the page can be read before the script runs and without it.
  next: Create `domains/errands/components/piles.html` (agent)
  rule: component.file_missing
  help: https://jadpo.dev/docs/errors/component.file_missing

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the component has no template yet**, create the file the `next:` line names,
beside the declaration:

```jadpo check project=e-component-file-missing-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-file-missing-fixed file=domains/errands/entities/pile.jadpo hidden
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

```jadpo check project=e-component-file-missing-fixed file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }

/// A pile, as the board shows it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
}
```

```jadpo check project=e-component-file-missing-fixed file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Pile }
use errands/types { PileView }

/// The board's piles, by title.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
}
```

```jadpo check project=e-component-file-missing-fixed file=domains/errands/routes/api_piles.jadpo hidden migrate=initial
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

```jadpo check project=e-component-file-missing-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-file-missing-fixed file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-file-missing-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-file-missing-fixed file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-file-missing-fixed file=domains/errands/components/piles.html
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
{{ /for }}
```

The server draws the page with it, and then the script is given its element. A
component whose script is missing needs one only for its `calls:` and
`settings:`; remove those if it only draws. After renaming a component, rename its script and template too: each file is
the component's name in lower_snake_case.

## Related

- [An app's own components](../language/22-pages.md#an-apps-own-components)
