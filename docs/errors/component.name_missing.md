# `component.name_missing`

A picture, a question or something to press in a component's template has no words for someone who can't see it.

## Why Jadpo refuses it

A screen reader reads a page aloud. It can only say what the page tells it: a
button that is just an icon is read as "button", and an answer with no label
could be asking for anything. Jadpo names everything it draws itself, and only
you can name what you draw.

## What it looks like

```jadpo check project=e-component-name-missing file=app.jadpo hidden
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

```jadpo check project=e-component-name-missing file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-name-missing file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-name-missing file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-name-missing file=domains/errands/routes/api_piles.jadpo hidden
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

```jadpo check project=e-component-name-missing file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-name-missing file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-name-missing file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-name-missing file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-name-missing file=domains/errands/components/piles.html expect=component.name_missing
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
<button type="button" value="{{ pile.id }}"><i class="cross"></i></button>
{{ /for }}
```

```text output
error: This `<button>` has no words
 --> domains/errands/components/piles.html:3:1
  |
3 | <button type="button" value="{{ pile.id }}"><i class="cross"></i></button>
  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ nothing to read out
  reason: A screen reader would say only that there is something to press. An icon with no words may puzzle everyone else too.
  next: Write what it does inside it, or add `aria-label="{{ words.<name> }}"` (agent)
  rule: component.name_missing
  help: https://jadpo.dev/docs/errors/component.name_missing

check failed: 1 error, 8 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a button or a link has no words**, write what it does inside it. When it has
only an icon, say it in `aria-label`:

```jadpo check project=e-component-name-missing-fixed file=app.jadpo hidden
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

```jadpo check project=e-component-name-missing-fixed file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/routes/api_piles.jadpo hidden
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

```jadpo check project=e-component-name-missing-fixed file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-name-missing-fixed file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-name-missing-fixed file=domains/errands/components/piles.html
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
<button type="button" value="{{ pile.id }}" aria-label="Clear {{ pile.title }}"><i class="cross"></i></button>
{{ /for }}
```

A screen reader now says "Clear" and the pile's name. An app in several
languages writes it as one of the component's words, `{{ words.clear }}`.

**If a picture has no `alt`**, say what it shows in one:

```jadpo check project=e-component-name-missing-picture file=app.jadpo hidden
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

```jadpo check project=e-component-name-missing-picture file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/routes/api_piles.jadpo hidden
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

```jadpo check project=e-component-name-missing-picture file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-name-missing-picture file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-name-missing-picture file=domains/errands/components/piles.html
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
<img src="/photos/{{ pile.id }}" alt="{{ pile.title }}">
{{ /for }}
```

Write `alt=""` when a picture only decorates, and a screen reader passes over it.

**If a question has no label**, put it in a `label` with its words:

```jadpo check project=e-component-name-missing-question file=app.jadpo hidden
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

```jadpo check project=e-component-name-missing-question file=policy.jadpo hidden
use errands

policy {
    actions: {
        errands.see_piles: [Access.public]
    }
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/types/pile_view.jadpo hidden
/// A pile, as the board shows it.
type PileView = Output {
    id: Uuid
    title: Text
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/actions/see_piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
action see_piles() -> List<PileView> {
    return []
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/routes/api_piles.jadpo hidden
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

```jadpo check project=e-component-name-missing-question file=domains/errands/translations/en_gb.jadpo hidden
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/pages/see_board.jadpo hidden
use errands/components { Piles }

/// The board.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/components/piles.jadpo hidden
use errands/types { PileView }

/// The board's piles.
component Piles {
    takes: [PileView]
}
```

```jadpo check project=e-component-name-missing-question file=domains/errands/components/piles.js hidden
function start(el) {
  el.classList.add('ready');
}
```

`domains/errands/components/piles.html`:

```jadpo check project=e-component-name-missing-question file=domains/errands/components/piles.html
{{ for pile in data }}
<h2>{{ pile.title }}</h2>
<label>Find an errand <input type="search" data-pile="{{ pile.id }}"></label>
{{ /for }}
```

The words are read out when someone comes to the box, and pressing them goes to it. A `placeholder` isn't enough, since it goes as they type.

What has `hidden` isn't checked, since your script may name it when it shows it.

## Related

- [Made for everyone](../language/22-pages.md#made-for-everyone)
- [An app's own components](../language/22-pages.md#an-apps-own-components)
