# `pages.axe_unavailable`

The copy of axe-core that `jadpo pages check` checks accessibility with couldn't be fetched or read.

## Why Jadpo refuses it

`jadpo pages check` finds what someone can't see, read or reach with axe-core, which `jadpo` doesn't carry. It fetches one release of it from npm the first time and keeps it in its cache folder, `~/.cache/jadpo/tools/`. It uses only the archive whose SHA-512 it knows, so a changed one is refused. Without axe-core a page could only be half checked, so nothing is.

## What it looks like

The machine has no network, and axe-core was never fetched:

```text
✗ error  axe-core couldn't be fetched
  reason    `jadpo pages check` checks accessibility with axe-core 4.14.1, which
            it fetches once and keeps. Fetching
            https://registry.npmjs.org/axe-core/-/axe-core-4.14.1.tgz failed:
            `registry.npmjs.org` couldn't be found.
  next      Connect to the internet and run it again, or name a copy of
            `axe.min.js` with the variable `AXE` (human)
  rule      pages.axe_unavailable
  help      https://jadpo.dev/docs/errors/pages.axe_unavailable
```

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make: it decides where the copy comes from.

## How to fix it

**If the machine can reach npm**, run the command again. It fetches axe-core once, and says so:

```sh
jadpo pages check
```

The copy is kept, so no later run needs the network.

**If it can't**, copy `axe.min.js` from the `axe-core` package, and name it:

```sh
AXE=tools/axe.min.js jadpo pages check
```

Nothing is fetched while `AXE` is set. A name that can't be read is this error too.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
