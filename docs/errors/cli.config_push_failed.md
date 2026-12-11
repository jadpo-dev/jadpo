# `cli.config_push_failed`

`jadpo config push` couldn't run Wrangler, or Wrangler couldn't list the Worker's secrets or store the values typed.

## Why Jadpo refuses it

`jadpo config push` stores a Workers program's values on Cloudflare through
Wrangler, Cloudflare's command line. It first asks Wrangler which secrets
the Worker already holds, and after storing it asks again, to check every
value arrived. When Wrangler can't be found, isn't signed in, or stops
with an error, there is nothing Jadpo can safely carry on with, so it
stops and passes on Wrangler's own reason.

Jadpo won't sign in to Cloudflare for you, or store the values another way.
Signing in is yours to do, and the values are only ever handed to
Wrangler, on its standard input.

## What it looks like

A Worker whose values are pushed from a machine where Wrangler isn't
signed in:

```text
$ jadpo config push --workers web
error: Wrangler couldn't list the Worker's secrets
  reason: `npx wrangler secret list --format json` stopped: In a non-interactive environment, it's necessary to set a CLOUDFLARE_API_TOKEN environment variable for wrangler to work. Nothing was stored.
  next: Sign in with `npx wrangler login`, or set `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`, then run this again (human)
  rule: cli.config_push_failed
  help: https://jadpo.dev/docs/errors/cli.config_push_failed
```

The same rule says when neither `wrangler` nor `npx` is on `PATH`, when
`wrangler secret bulk` stops, and when a value isn't on the Worker after
it ended without an error.

## How to fix it

**If Wrangler isn't signed in**, sign in, then run the command again:

```sh
npx wrangler login
jadpo config push --workers web
```

On a machine with no browser, set `CLOUDFLARE_API_TOKEN` and
`CLOUDFLARE_ACCOUNT_ID` in the environment instead.

**If Wrangler isn't there**, install Node.js, which brings `npx`. Jadpo then
runs the Wrangler release it is tested with through `npx`.

**If storing stopped part way**, fix what Wrangler says and run the command
again. It asks only for what the Worker still lacks, and `jadpo config push
--workers web --dry-run` shows how each setting stands.

## Related

- [Values on Workers: `jadpo config push`](../language/10-configuration-and-time.md#values-on-workers-jadpo-config-push)
- [`jadpo config push`](../language/14-tooling.md#jadpo-config-push)
- [The Wrangler file](../language/14-tooling.md#the-wrangler-file)
