# `component.template_invalid`

A component's template isn't whole HTML, or has something the page around it can't hold.

## Why Jadpo refuses it

A template is drawn inside the page's `main`, with values from the page's
route. Every element it opens is closed, and a value only ever goes in text or
in a quoted attribute, so nothing a person typed can become part of the page's
HTML.

## What it looks like

```jadpo check project=e-component-template-invalid file=app.jadpo hidden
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

```jadpo check project=e-component-template-invalid file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/routes/api_piles.jadpo hidden
use errands/types { PileView }
use errands/actions { see_piles }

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

```jadpo check project=e-component-template-invalid file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-template-invalid file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-template-invalid file=domains/errands/components/piles.html expect=component.template_invalid
{{ for pile in data }}
<h2 title={{ pile.title }}>{{ pile.title }}</h2>
{{ /for }}
```

```text output
error: A value can't be here in the HTML
 --> domains/errands/components/piles.html:2:11
  |
2 | <h2 title={{ pile.title }}>{{ pile.title }}</h2>
  |           ^^^^^^^^^^^^^^^^ not in text or in quotes
  reason: A value is text: it never chooses an element or an attribute, and a browser needs quotes to know where it ends.
  next: Write it between tags, or between the quotes of an attribute, such as `data-id="{{ data.id }}"` (agent)
  rule: component.template_invalid
  help: https://jadpo.dev/docs/errors/component.template_invalid

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a value is outside quotes**, put it in them:

```jadpo check project=e-component-template-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-template-invalid-fixed file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/routes/api_piles.jadpo hidden
use errands/types { PileView }
use errands/actions { see_piles }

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

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-template-invalid-fixed file=domains/errands/components/piles.html
{{ for pile in data }}
<h2 title="{{ pile.title }}">{{ pile.title }}</h2>
{{ /for }}
```

Whatever the title holds, it stays the title.

**For an address**, start it with written text, as in
`href="/piles/{{ pile.id }}"`, so a value never chooses the site. Only a `File`'s own link,
`src="{{ pile.photo.url }}"`, starts one.

**For a script, a style or a form**, use the component's `.js` file, `app.css` or
a call.

**Close each element where it was opened**, inside the same `{{ if }}` or
`{{ for }}`.

**For a `tabindex` above 0**, write `tabindex="0"`, and put the element where
someone using a keyboard should come to it.

**For pictures over 1,000 KB together**, add `loading="lazy"` to those lower down
the page, or make them smaller.

## Related

- [Made for everyone](../language/22-pages.md#made-for-everyone)
- [An app's own components](../language/22-pages.md#an-apps-own-components)
