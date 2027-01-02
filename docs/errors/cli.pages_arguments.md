# `cli.pages_arguments`

A `jadpo pages` command names something other than `check` or `android`, an address that isn't one of the app's pages, a user `--as` can't sign in as, or a `--site` no app can be of.

## Why Jadpo refuses it

`jadpo pages check` opens the pages of the project you are in, at the addresses you give. One that no `page` or `journey` answers has nothing to check: an API's route sends data, and a file is no page. `--as` signs in as a user who is in the database, as a route would sign them in.

`jadpo pages android` makes an app of the pages. It needs `phone_apps:` in `app.jadpo`, and its `--site` is where the pages are served: the app sends what signs someone in there, so it has to be an `https://` address.

## What it looks like

A bakery has one page, at `/hours`:

```jadpo check project=e-cli-pages-arguments file=app.jadpo hidden
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-cli-pages-arguments file=domains/bakery/pages/when_we_open.jadpo
/// When the bakery is open.
page WhenWeOpen {
    path: /hours
    sections: [weekdays]
}
```

```jadpo check project=e-cli-pages-arguments file=domains/bakery/translations/en_gb.jadpo hidden
translations {
    when_we_open: "Opening hours" {
        sections: {
            weekdays: "Monday to Friday" {
                say: "7am to 4pm."
            }
        }
    }
}
```

Its address is mistyped:

```sh run project=e-cli-pages-arguments expect=cli.pages_arguments
jadpo pages check /hour
```

```text output
error: `/hour` isn't one of the app's pages
  reason: No `page` or `journey` has a `path:` it fits. A route of an API, a file and a link that signs someone in or out aren't pages to check.
  next: Use `/hours` instead of `/hour` (agent)
  rule: cli.pages_arguments
  help: https://jadpo.dev/docs/errors/cli.pages_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the address is mistyped**, use the page's own, starting with `/`:

```sh
jadpo pages check /hours
```

Only that page is checked.

**If you don't know the address**, leave it out:

```sh
jadpo pages check
```

Jadpo starts at every page whose address has no blank in it and follows their links.

**If `--as` was refused**, give it the `id` of a user in the database:

```sh
jadpo pages check /hours --as 0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7
```

The pages are opened as that user. An app whose `authentication { }` has no `browser_session:` signs nobody in to a page, so leave `--as` out there.

**If there is no app for Android**, say what a phone knows it by, in `app.jadpo`:

```jadpo fragment
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}
```

```jadpo check project=e-cli-pages-arguments-android file=app.jadpo hidden
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

`jadpo pages android` then writes it to `build/android`.

**If `--site` was refused**, give `https://` and the host, with nothing after it:

```sh
jadpo pages android --site https://shop.example.com
```

The app reads its pages from there.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
- [An app for Android](../language/22-pages.md#an-app-for-android)
