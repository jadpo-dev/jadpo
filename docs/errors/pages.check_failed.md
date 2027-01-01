# `pages.check_failed`

One of the app's pages is slow to load, or can't be used by everyone.

## Why Jadpo refuses it

A page Jadpo draws is light, fits a phone and can be read by everyone. Your `app.css`, components and scripts can undo that, and someone with poor sight, a keyboard or a small phone is who finds out. `jadpo pages check` holds your pages to [what Jadpo's own are held to](../language/22-pages.md#what-jadpo-draws).

Jadpo won't change your design to put it right: only you know which colour or width you meant.

## What it looks like

An app's `app.css` gives the names in a list a colour from its theme that is too pale on a light page:

```text
SAMPLE
```

`screen` says where it was seen. An element seen on several pages, or drawn alike with the same two colours, is told once. With `--json`, each fault is under `data.faults`, and its diagnostic's `next:` ends with `(agent)`, which means your coding agent can make the fix itself.

## How to fix it

**If two colours are too close**, change one of them. `needed` is how far apart they have to be: 4.5 to 1 for ordinary text, and 3 to 1 for large text. A darker colour in `theme:` puts right everywhere it is used.

**If the page scrolls sideways**, the element named is wider than the screen. Give it `max-width: 100%` in place of a fixed width.

**If something has no name**, a screen reader has nothing to say for it. Put words in it, or an `aria-label` when it shows only a picture.

**If a page is too much to send**, show fewer rows at a time, or shorten `app.css`.

**If the page isn't shown at all**, open it under `jadpo dev`, which shows why.

Then run `jadpo pages check` again, with the page's address to check it alone.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
