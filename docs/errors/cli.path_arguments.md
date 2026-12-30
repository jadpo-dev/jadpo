# `cli.path_arguments`

A `jadpo path` command isn't given a build and a path, or the build isn't this source's, or the path isn't one of the build's.

## Why Jadpo refuses it

`jadpo path` draws the way one request went, from its path's number
alone. The number means something only for the build that recorded it,
because each build has its own routes and its own numbering of the steps
in them. Read against another build, it would draw a way no request
took, so the command refuses it.

## What it looks like

The path was copied with a word in it, so it isn't a number:

```jadpo check project=e-path-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-path-arguments expect=cli.path_arguments
jadpo path dev forty
```

```text output
error: `forty` isn't a path
  reason: A path is a whole number, written in decimal, as `jadpo.path` carries it.
  next: Give the path a request carries, `jadpo path dev <path>` (agent)
  rule: cli.path_arguments
  help: https://jadpo.dev/docs/errors/cli.path_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

The same error reports a build that this source doesn't make, and names
the ones it does. `dev` is the build `jadpo dev` runs, and any other is
a deployable's build id. It also reports a number larger than any path
through the build, or one that names a route the build doesn't have.

## How to fix it

**If the path was copied wrong**, use the build and path from the same
request. Its telemetry has them as `jadpo.build` and `jadpo.path`, and
the event of its failure or fault has them as `build` and `path`. For a
request `jadpo dev` answered, `jadpo trace` shows the path:

```sh
jadpo path dev 37
```

It now draws the way that request went: its route, each frame and each
choice, to where it returned or stopped.

**If the build isn't this source's**, check out the commit it was built
from, which the same event names as `commit`, and draw the path there:

```sh
git checkout 8d113e6
jadpo path b_9a1f03c6d2e4 4177
```

There the build is this source's, so the path draws as the deployed
request went.

## Related

- [Path IDs](../language/16-built-in-services.md#path-ids)
- [`jadpo path`](../language/14-tooling.md#jadpo-path)
