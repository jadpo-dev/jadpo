# `replay.no_browser`

What a browser reported of a page couldn't be done again, because this machine has no Chrome to open the page in.

## Why Jadpo refuses it

A page that goes wrong in someone's browser is only seen to go wrong in a
browser. `jadpo replay` opens it in Chrome on your machine, and none is in a
place Chrome or Chromium is installed.

The report itself is still shown: what went wrong, what was done, and in what
kind of browser.

## What it looks like

```text
jadpo replay  page TimeWork · req_80f7bb8a0855bcc7

  reported  RangeError in repairs.stopwatch, line 2
  browser   Pacific/Auckland · en-GB · 390 by 700
  done      pressed a button
  build     replayed on the source now

✗ error  The page wasn't opened: this machine has no Chrome
  reason  What a browser reported is done again in Chrome, on this machine,
          and none is in a place it is installed. The report itself is
          above.
  next    Install Chrome or Chromium, or name one with the variable
          `CHROME`, then run the command again (human)
  rule    replay.no_browser
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make.

## How to fix it

**If the machine has no Chrome or Chromium**, install one, then run the command
again:

```sh
jadpo replay production.log
```

The page is opened in it, and does what it did in someone's browser.

**If one is installed somewhere else**, name its program:

```sh
CHROME=/opt/chromium/chrome jadpo replay production.log
```

The page is opened in the one you named.

## Related

- [Replaying what the browser saw](../language/17-debugging-and-review.md#replaying-what-the-browser-saw)
- [`jadpo replay`](../language/14-tooling.md#jadpo-replay)
