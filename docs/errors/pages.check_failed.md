# `pages.check_failed`

One of the app's pages is slow to load, or can't be used by everyone.

## Why Jadpo refuses it

A page Jadpo draws is light, fits a phone and can be read by everyone. Your `app.css`, components and scripts can undo that, and someone with poor sight, a keyboard or a small phone is who finds out. `jadpo pages check` holds your pages to [what Jadpo's own are held to](../language/22-pages.md#what-jadpo-draws).

Jadpo won't change your design to put it right: only you know which colour or width you meant.

## What it looks like

An app's `app.css` gives the names in a list a colour from its theme that is too pale on a light page:

```text
Checked
  SeeHuts       /huts

✗ failed  Text is too close in colour to what is behind it
  page      SeeHuts at /huts
  element   <a href="/huts/corrie">corrie</a>, and 3 more like it
  colours   #cccccc on #ffffff, 1.6 to 1, and 4.5 to 1 is needed
  screen    a phone in light
  next      Change one of the two colours, in `app.css` or in `theme:` in
            `app.jadpo`
  check     color-contrast

✗ pages check failed  1 fault · 1 page at 1 address · 1.2 s
```

`screen` says where it was seen. An element seen on several pages, or drawn alike with the same two colours, is told once. With `--json`, each fault is under `data.faults`. `(agent)` at the end of the `next:` line means your coding agent can make the fix itself, and the diagnostic `--json` gives has it.

## How to fix it

**If two colours are too close**, change one of them, in `app.css` or where `theme:` names it:

```css
.rows a {
    color: var(--mark);
}
```

The names have the colour of Jadpo's own links, which can be read in light and dark. The report says how far apart the two have to be: 4.5 to 1 for ordinary text, and 3 to 1 for large text.

**If the page scrolls sideways**, the element named is wider than the screen. Let it be narrower:

```css
.page-about h2 {
    max-width: 100%;
}
```

It is as wide as before where there is room, and fits a phone.

**If something has no name**, a screen reader has nothing to say for it. Put words in it, or an `aria-label` when it shows only a picture:

```html
<button aria-label="Close">×</button>
```

It is read out as "Close, button".

**If a page is too much to send**, show fewer rows at a time, or shorten `app.css`. Then check that page alone:

```sh
jadpo pages check /huts
```

It passes once the page is under 60 KB compressed.

**If the page isn't shown at all**, open it yourself:

```sh
jadpo dev
```

The page, or the error under it, shows why.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
