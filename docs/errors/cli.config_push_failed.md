# `cli.config_push_failed`

Wrangler couldn't be run for `jadpo config push`, or couldn't list the Worker's secrets or store the values typed.

## Why Jadpo refuses it

`jadpo config push` stores a Workers program's values on Cloudflare
through Wrangler, Cloudflare's command line. It first asks Wrangler
which secrets the Worker already holds. After storing the values it asks
again, to check that every one arrived. When Wrangler can't be found,
isn't signed in or stops with an error, Jadpo can't safely carry on, so
it stops and passes on Wrangler's own reason.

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

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make:
signing in to Cloudflare is yours to do.

The same rule reports three other cases: neither `wrangler` nor `npx` is
on `PATH`, `wrangler secret bulk` stops with an error, or it ends
without one but a value isn't on the Worker.

## How to fix it

**If Wrangler isn't signed in**, sign in, then run the command again:

```sh
npx wrangler login
jadpo config push --workers web
```

On a machine with no browser, set `CLOUDFLARE_API_TOKEN` and
`CLOUDFLARE_ACCOUNT_ID` in the environment instead.

**If Wrangler isn't there**, install Node.js, which brings `npx`, and check
that it runs Wrangler. Jadpo then runs the Wrangler release it is tested
with through `npx`:

```sh
npx wrangler --version
```

Once it prints a version, sign in and run the push again.

**If storing stopped part way**, fix what Wrangler says, see how each
setting stands, and run the command again. It asks only for what the
Worker still lacks:

```sh
jadpo config push --workers web --dry-run
jadpo config push --workers web
```

The dry run lists what is already stored as `set`, so the push asks only
for the rest.

## Related

- [Values on Workers: `jadpo config push`](../language/10-configuration-and-time.md#values-on-workers-jadpo-config-push)
- [`jadpo config push`](../language/14-tooling.md#jadpo-config-push)
- [The Wrangler file](../language/14-tooling.md#the-wrangler-file)
