# `cli.path_arguments`

A `jadpo path` command isn't given a build and a path, or the build isn't this source's, or the path isn't one of the build's.

## Why Jadpo refuses it

`jadpo path` draws the way one request went from its path's number
alone, and the number means something only against the build that
recorded it: which routes it has, and how each of its bodies is numbered.
A number read against another build would draw a way no request took, so
it is refused rather than drawn.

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

The same error says when the build isn't one this source makes (`dev` is
`jadpo dev`'s; any other is a deployable's build id), naming the builds it
does make, and when the number is larger than any path through the build
or names a route it doesn't have.

## How to fix it

**If the path was copied wrong**, give the two a request carries. Its
telemetry has the build as `jadpo.build` and the path as `jadpo.path`,
its failure's or fault's event has them as `build` and `path`, and
`jadpo trace` shows the path of a request `jadpo dev` answered:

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
