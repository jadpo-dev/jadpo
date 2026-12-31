# `cli.experiments_arguments`

A `jadpo experiments` command names something that isn't an experiment, or asks for something it doesn't do.

## Why Jadpo refuses it

`jadpo experiments` starts and stops giving a flag's versions to visitors, so it
acts only on a flag that says what it is tried for, with `experiment:`. Any other
flag has no goal to count. Changing one is what `jadpo flags` does.

## What it looks like

A project whose flags are no experiments:

```jadpo check project=e-experiments-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-experiments-arguments expect=cli.experiments_arguments
jadpo experiments start checkout_layout
```

```text output
error: `checkout_layout` isn't an experiment
  reason: No flag in `flags.jadpo` has `experiment:`.
  next: Add `experiment: { goal: <domain>.<action> }` to `checkout_layout` in `flags.jadpo`, or name one that has it (agent)
  rule: cli.experiments_arguments
  help: https://jadpo.dev/docs/errors/cli.experiments_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the flag is to be tried on visitors**, give it a goal, an action that a route
runs:

```jadpo fragment
experiment: {
    goal: ordering.place_order
}
```

The app needs `analytics: true` too, which is what counts the visits.

**If you misspelt something**, these are what it takes:

```sh
jadpo experiments
jadpo experiments start checkout_layout
jadpo experiments stop checkout_layout single_column
```

The first shows how each one stands. The second gives each version an even share
of visitors. The third gives everyone the version it names.

## Related

- [`jadpo experiments`](../language/14-tooling.md#jadpo-experiments)
- [Trying versions on visitors](../language/16-built-in-services.md#trying-versions-on-visitors)
