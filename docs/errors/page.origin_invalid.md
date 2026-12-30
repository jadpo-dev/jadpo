# `page.origin_invalid`

A site's `origin:` doesn't read a `Url` setting, or `browser_session:` says the app's address too.

## Why Jadpo refuses it

`origin:` in `site:` says where the app's pages are, so that what someone shares
can hold a whole address
([What a page is about](../language/22-pages.md#what-a-page-is-about)). That
differs between your machine and each place the app runs, so it comes from a
`Url` setting, never the source.

An app that signs people in with a `browser_session:` has already said where it
is, in that `origin:`. Two could differ, so only one is allowed.

## What it looks like

```jadpo check project=e-page-origin-invalid file=shared/translations/en_gb.jadpo hidden
translations {
    site: "The Recipe Box"
}
```

```jadpo check project=e-page-origin-invalid file=domains/cooking/translations/en_gb.jadpo hidden
translations {
    about: "Who we are" {
        say: "We cook."
    }
}
```

```jadpo check project=e-page-origin-invalid file=domains/cooking/pages/about.jadpo hidden
/// Who we are.
page About {
    path: /about
}
```

app.jadpo:

```jadpo check project=e-page-origin-invalid file=app.jadpo expect=page.origin_invalid
application {
    site: {
        origin: "https://recipes.example"
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```text output
error: The app's address is written in the source
 --> app.jadpo:3:17
  |
3 |         origin: "https://recipes.example"
  |                 ^^^^^^^^^^^^^^^^^^^^^^^^^ written in source
  reason: The address an app's pages are at differs from one deployment to the next, so it is a `Url` setting.
  next: Declare `<name>: Url` in `config.jadpo`, and write `origin: config.<name>` (agent)
  rule: page.origin_invalid
  help: https://jadpo.dev/docs/errors/page.origin_invalid

check failed: 1 error, 4 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it is written in the source, or reads another kind of setting**, declare a
`Url` setting. In `config.jadpo`:

```jadpo check project=e-page-origin-invalid-fixed file=shared/translations/en_gb.jadpo hidden
translations {
    site: "The Recipe Box"
}
```

```jadpo check project=e-page-origin-invalid-fixed file=domains/cooking/translations/en_gb.jadpo hidden
translations {
    about: "Who we are" {
        say: "We cook."
    }
}
```

```jadpo check project=e-page-origin-invalid-fixed file=domains/cooking/pages/about.jadpo hidden
/// Who we are.
page About {
    path: /about
}
```

```jadpo check project=e-page-origin-invalid-fixed file=config.jadpo
config {
    site_address: Url
}
```

And read it in `app.jadpo`:

```jadpo check project=e-page-origin-invalid-fixed file=app.jadpo
application {
    site: {
        origin: config.site_address
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

Each place the app runs now gives its own address, such as
`SITE_ADDRESS=https://recipes.example`.

**If `browser_session:` in `authentication.jadpo` has an `origin:`**, remove the
one in `site:`:

```jadpo check project=e-page-origin-invalid-once file=config.jadpo hidden
config {
    site_address: Url
}
```

```jadpo check project=e-page-origin-invalid-once file=domains/cooking/types/handle.jadpo hidden
/// What a cook is called.
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

```jadpo check project=e-page-origin-invalid-once file=domains/cooking/entities/cook.jadpo hidden
use cooking/types { Handle }

/// Someone who cooks.
entity Cook {
    id: Uuid
    handle: Handle {
        unique: true
    }
    welcome: Bool

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-page-origin-invalid-once file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "recipe_box"
        origin: config.site_address
    }
}
```

```jadpo check project=e-page-origin-invalid-once file=shared/translations/en_gb.jadpo hidden
translations {
    site: "The Recipe Box" {
        header: {
            about: "About"
        }
    }
}
```

```jadpo check project=e-page-origin-invalid-once file=domains/cooking/translations/en_gb.jadpo hidden
translations {
    about: "Who we are" {
        say: "We cook."
    }
}
```

```jadpo check project=e-page-origin-invalid-once file=domains/cooking/pages/about.jadpo hidden
/// Who we are.
page About {
    path: /about
}
```

```jadpo check project=e-page-origin-invalid-once file=app.jadpo migrate=initial
use cooking/entities { Cook }

application {
    site: {
        header: {
            about: /about
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}

principal {
    user: {
        subject: Cook.handle
        active: Cook.welcome == true
    }
}
```

The site's address is now the one people sign in at.

## Related

- [What a page is about](../language/22-pages.md#what-a-page-is-about)
- [`browser_session:`](../language/08-identity.md#browser_session)
- [Values on your machine and in production](../language/10-configuration-and-time.md#values-on-your-machine-and-in-production)
