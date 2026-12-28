# `theme.settings_invalid`

The application's `theme:` gives no colour, one that isn't `#` and six digits, or something `theme:` doesn't have.

## Why Jadpo refuses it

Jadpo works out every shade of your pages from one brand colour. A colour it
can't read, or a misspelt setting, would leave your pages in Jadpo's own green
with nothing to say why.

## What it looks like

`app.jadpo`:

```jadpo check project=e-theme-settings-invalid file=app.jadpo expect=theme.settings_invalid
application {
    theme: {
        brand: "#c35"
    }
}
```

```text output
error: `brand:` isn't a colour
 --> app.jadpo:3:16
  |
3 |         brand: "#c35"
  |                ^^^^^^ not `#` and six digits
  reason: A colour is written as `#` and six hexadecimal digits, two each for red, green and blue, as a design tool shows it.
  next: Write `brand: "#cc3355"` (agent)
  rule: theme.settings_invalid
  help: https://jadpo.dev/docs/errors/theme.settings_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the colour is a name or is cut short**, write its six digits, as a design
tool shows them:

```jadpo check project=e-theme-settings-invalid-fixed file=app.jadpo
application {
    theme: {
        brand: "#cc3355"
    }
}
```

Your pages take that colour, and Jadpo works out the rest from it.

`brand:` is all `theme:` takes for now, so remove anything else in it. To have
Jadpo's green, remove `theme:` as well.

## Related

- [Your brand colour](../language/22-pages.md#your-brand-colour)
