# `console.not_running`

No `jadpo dev` is serving the developer console of this project on this machine.

## Why Jadpo refuses it

The developer console is part of `jadpo dev`, which serves it while it
runs. When none is running for this project, there is no page to open.

## What it looks like

`jadpo console` was run with no `jadpo dev` beside it:

```jadpo check project=e-console-not-running file=app.jadpo hidden
application {}
```

```sh run project=e-console-not-running expect=console.not_running
jadpo console
```

```text output
error: No `jadpo dev` is serving this project's console
  reason: `jadpo dev` serves the console while it runs, and none is running for this project on this machine.
  next: Run `jadpo dev` in another terminal, then `jadpo console` again (agent)
  rule: console.not_running
  help: https://jadpo.dev/docs/errors/console.not_running
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If nothing is running**, start the app in another terminal:

```sh
jadpo dev
```

Its ready screen gives the console's address, and `jadpo console` opens
it.

**If `jadpo dev` is running for another project**, open the console from
that project's folder, since each project has its own:

```sh
cd ../my-app
jadpo console
```

The console that opens is that project's.

**If you only want what a request did**, the last requests are kept after
`jadpo dev` stops. List them, then give one's id to `jadpo trace`:

```sh
jadpo traces
```

It lists them from the files on your machine, with nothing running.

## Related

- [The developer console](../language/17-debugging-and-review.md#the-developer-console-and-the-application-graph)
- [`jadpo console`](../language/14-tooling.md#jadpo-console)
