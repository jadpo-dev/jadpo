# `page.platform_invalid`

A page names a platform Jadpo doesn't have, or changes on one what can't differ between them.

## Why Jadpo refuses it

A page is one page on the web, iOS and Android. What it shows and asks may differ
between them. Its address, what it loads and who may open it can't, because a link
someone sends has to open the same thing wherever it is opened. A name Jadpo
doesn't know would otherwise change nothing, and nobody would be told.

## What it looks like

```jadpo check project=e-page-platform-invalid file=app.jadpo hidden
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

```jadpo check project=e-page-platform-invalid file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome" {
        links: {
            hours: "When we're open"
        }
    }
    hours: "When we're open"
}
```

```jadpo check project=e-page-platform-invalid file=domains/shop/pages/hours.jadpo hidden
/// When the shop is open.
page Hours {
    path: /hours
}
```

`domains/shop/pages/welcome.jadpo`:

```jadpo check project=e-page-platform-invalid file=domains/shop/pages/welcome.jadpo expect=page.platform_invalid
/// Where everyone starts.
page Welcome {
    path: /
    links: {
        hours: /hours
    }
    platform_overrides: {
        android: {
            path: /start
        }
    }
}
```

```text output
error: `path` can't differ between platforms
 --> domains/shop/pages/welcome.jadpo:9:13
  |
9 |             path: /start
  |             ^^^^ the same everywhere
  reason: What a page shows, the steps and refusals of its form, its buttons and its links may differ. Its address, what it loads and who may open it are the same everywhere.
  next: Remove it, or write a page of its own for that platform with `supported_platforms:` (agent)
  rule: page.platform_invalid
  help: https://jadpo.dev/docs/errors/page.platform_invalid

check failed: 1 error, 4 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the part can't differ**, change one that can, such as a link, a button or a
step of a form. `none` takes it away:

```jadpo check project=e-page-platform-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-page-platform-invalid-fixed file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome" {
        links: {
            hours: "When we're open"
        }
    }
    hours: "When we're open"
}
```

```jadpo check project=e-page-platform-invalid-fixed file=domains/shop/pages/hours.jadpo hidden
/// When the shop is open.
page Hours {
    path: /hours
}
```

`domains/shop/pages/welcome.jadpo`:

```jadpo check project=e-page-platform-invalid-fixed file=domains/shop/pages/welcome.jadpo
/// Where everyone starts.
page Welcome {
    path: /
    links: {
        hours: /hours
    }
    platform_overrides: {
        android: {
            links: {
                hours: none
            }
        }
    }
}
```

The page on Android now has every part but that link.

**If the page is another page on that platform**, take this one off it and write a
second:

```jadpo check project=e-page-platform-invalid-second file=app.jadpo hidden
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

```jadpo check project=e-page-platform-invalid-second file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome" {
        links: {
            hours: "When we're open"
        }
    }
    hours: "When we're open"
    start: "Hello"
}
```

```jadpo check project=e-page-platform-invalid-second file=domains/shop/pages/hours.jadpo hidden
/// When the shop is open.
page Hours {
    path: /hours
}
```

`domains/shop/pages/welcome.jadpo`:

```jadpo check project=e-page-platform-invalid-second file=domains/shop/pages/welcome.jadpo
/// Where everyone starts.
page Welcome {
    path: /
    links: {
        hours: /hours
    }
    supported_platforms: [Platform.web, Platform.ios]
}
```

`domains/shop/pages/start.jadpo`:

```jadpo check project=e-page-platform-invalid-second file=domains/shop/pages/start.jadpo
/// Where everyone starts on Android.
page Start {
    path: /start
    supported_platforms: [Platform.android]
}
```

On Android the address `/` now has no page, and `/start` opens the new one.

In `supported_platforms:`, which is always a list, the platforms are
`Platform.web`, `Platform.ios` and `Platform.android`. In `platform_overrides:`
they are `web`, `ios` and `android`. Each part there is named as the page nests it,
so a button at a stage is `stages: { placed: { actions: { cancel: none } } }`.

## Related

- [On phones and the web](../language/22-pages.md#on-phones-and-the-web)
