# `cli.config_reset_refused`

A `jadpo config push --reset` would replace the key sealed fields are read with while the Worker holds no `_PREVIOUS` key to read them by.

## Why Jadpo refuses it

Encrypted fields are sealed with `field_encryption_key`. A Worker reads
each sealed value with that key, or, while a rotation is under way, with
`FIELD_ENCRYPTION_KEY_PREVIOUS`. Cloudflare never gives a secret back, so
once the key is replaced the old one is gone. With no `_PREVIOUS` holding
it, every value sealed under it would be unreadable, for good, and no
backup brings them back.

Jadpo won't move the old key for you: it can't read it, and only you have
a copy, if anyone does.

## What it looks like

A Worker that holds `FIELD_ENCRYPTION_KEY` and nothing under
`FIELD_ENCRYPTION_KEY_PREVIOUS`:

```text
$ jadpo config push --workers web --reset field_encryption_key
error: `FIELD_ENCRYPTION_KEY` would be replaced with no `FIELD_ENCRYPTION_KEY_PREVIOUS` on `books-web`
  reason: The Worker reads every sealed value with `FIELD_ENCRYPTION_KEY`, or with `FIELD_ENCRYPTION_KEY_PREVIOUS` while a rotation is under way, and Cloudflare never gives a secret back, so replacing it now leaves everything sealed under it unreadable, for good. Nothing was stored.
  next: Store the current key as `FIELD_ENCRYPTION_KEY_PREVIOUS` first, with `npx wrangler secret put FIELD_ENCRYPTION_KEY_PREVIOUS --name books-web`, then run this again (human)
  rule: cli.config_reset_refused
  help: https://jadpo.dev/docs/errors/cli.config_reset_refused
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make:
only you know whether you have the current key.

## How to fix it

**If you have the current key**, store it as the previous one, typing it at
Wrangler's prompt, then reset:

```sh
npx wrangler secret put FIELD_ENCRYPTION_KEY_PREVIOUS --name books-web
jadpo config push --workers web --reset field_encryption_key
```

The push makes the new key. The Worker reads old values with the previous
key, and the hourly `field_encryption.reseal` schedule moves each row to the
new one. Once `jadpo config rotation` says `FIELD_ENCRYPTION_KEY_PREVIOUS can
go`, remove it with `npx wrangler secret delete`.

**If nothing is sealed yet**, or you mean to lose what is, delete the key,
then push, which makes a new one:

```sh
npx wrangler secret delete FIELD_ENCRYPTION_KEY --name books-web
jadpo config push --workers web
```

The Worker then holds a new key, which nobody has seen, and anything
sealed under the old one can't be read.

## Related

- [Rotating the key](../language/15-personal-data.md#rotating-the-key)
- [Values on Workers: `jadpo config push`](../language/10-configuration-and-time.md#values-on-workers-jadpo-config-push)
- [`jadpo config rotation`](../language/14-tooling.md#jadpo-config-set-and-jadpo-config-check)
