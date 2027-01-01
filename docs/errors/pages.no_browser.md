# `pages.no_browser`

The app's pages couldn't be checked, because this machine has no Chrome to open them in.

## Why Jadpo refuses it

What your CSS and scripts do to a page can only be seen in a browser. `jadpo pages check` opens your pages in Chrome on your machine, and none is in a place Chrome or Chromium is installed, or the variable `CHROME` names a file that isn't there.

No other command that works on your source needs a browser, so nothing else stops.

## What it looks like

`CHROME` names a browser that was moved:

```text
✗ error  The pages weren't checked: this machine has no Chrome
  reason    `CHROME` names `/opt/chromium/chrome`, and there is no such file.
  next      Install Chrome or Chromium, or name one with the variable `CHROME`,
            then run the command again (human)
  rule      pages.no_browser
  help      https://jadpo.dev/docs/errors/pages.no_browser
```

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make: it decides what is installed on your machine.

## How to fix it

**If the machine has no Chrome or Chromium**, install one, then run the command again:

```sh
jadpo pages check
```

The pages are opened in it.

**If one is installed somewhere else**, name its program:

```sh
CHROME=/usr/local/bin/chromium jadpo pages check
```

The pages are opened in the one you named.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
