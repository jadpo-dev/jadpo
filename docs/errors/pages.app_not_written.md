# `pages.app_not_written`

You ran `jadpo pages android`, and writing the app's project into `build/android` failed.

## Why Jadpo refuses it

`jadpo pages android` writes a whole Android project into `build/android`. When the
operating system refuses one of its files, Jadpo stops and says which file and why,
so you don't build an app that is half the old one.

## What it looks like

The folder `build` is read-only:

```jadpo check project=e-pages-app-not-written file=app.jadpo hidden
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

```jadpo check project=e-pages-app-not-written file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome"
}
```

```jadpo check project=e-pages-app-not-written file=domains/shop/pages/welcome.jadpo hidden
/// Where everyone starts.
page Welcome {
    path: /
}
```

```sh run project=e-pages-app-not-written expect=pages.app_not_written
mkdir build
chmod a-w build
jadpo pages android
```

```text output
error: `build/android/app/build.gradle.kts` couldn't be written
  reason: Writing it failed: Permission denied (os error 13).
  next: Check that `build/` can be written and has room, then run `jadpo pages android` again (human)
  rule: pages.app_not_written
  help: https://jadpo.dev/docs/errors/pages.app_not_written
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides who may write in `build/`.

## How to fix it

**If the folder can't be written**, let yourself write to it, then run the command
again:

```sh
chmod u+w build
jadpo pages android
```

The whole project is in `build/android`.

**If the disk is full**, make room. Everything in `build/` can be made again:

```sh
rm -r build
jadpo pages android
```

The project is written afresh.

## Related

- [`jadpo pages android`](../language/14-tooling.md#jadpo-pages-android)
- [An app for Android](../language/22-pages.md#an-app-for-android)
