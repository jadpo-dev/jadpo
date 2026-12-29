# `cli.thread_arguments`

A `jadpo thread` command names an action it doesn't have, a setting that isn't a Thread dataset, or runs where no code can be typed.

## Why Jadpo refuses it

`jadpo thread dataset fetch` writes a Thread network's credentials to
one `Matter.ThreadDataset` setting, and never picks the setting for you.
It asks for a border router's one-time code at a hidden prompt, so it
needs a terminal. It doesn't take the code as an argument, which would
stay in the shell's history, or from a pipe, where the program that
wrote it would hold it too.

`jadpo thread` on its own shows the running app's radio and network. It
takes `--deployable`, which names one of the app's deployables, and none of
`dataset fetch`'s flags.

## What it looks like

```jadpo check project=e-cli-thread-arguments file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The Thread network new devices join.
    home_thread_dataset: Matter.ThreadDataset
}
```

```jadpo check project=e-cli-thread-arguments file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
```

```jadpo check project=e-cli-thread-arguments file=app.jadpo migrate=initial
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
```

```sh run project=e-cli-thread-arguments expect=cli.thread_arguments
jadpo thread dataset fetch home_fabric
```

```text output
error: `home_fabric` isn't a `Matter.ThreadDataset` setting
  reason: `jadpo thread dataset fetch` writes a network's dataset to a setting of type `Matter.ThreadDataset`; `home_fabric` is `Matter.Fabric`.
  next: Name the setting the Matter connection's `thread:` reads its `dataset:` from (agent)
  rule: cli.thread_arguments
  help: https://jadpo.dev/docs/errors/cli.thread_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

Without a terminal it is yours to run, since only you see the code:

```sh run project=e-cli-thread-arguments expect=cli.thread_arguments
jadpo thread dataset fetch home_thread_dataset
```

```text output
error: `jadpo thread dataset fetch` needs a terminal
  reason: The one-time code is typed at a hidden prompt, never given as an argument or piped in, so it can't land in shell history, a log or a chat.
  next: Run `jadpo thread dataset fetch home_thread_dataset` yourself in a terminal (human)
  rule: cli.thread_arguments
  help: https://jadpo.dev/docs/errors/cli.thread_arguments
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: only
you can type the code where nobody else reads it.

## How to fix it

**If the setting is the wrong one**, name the one the connection's
`thread:` reads:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The dataset is written to that setting, and new devices are given it.

**If a coding agent ran it**, run it yourself in a terminal, with the
border router's app at hand:

```sh
jadpo thread dataset fetch home_thread_dataset
```

You type the code at the prompt, and the agent never sees it.

**If you want the dataset somewhere else**, pipe it there, leaving out
`--json`:

```sh
jadpo thread dataset fetch home_thread_dataset --stdout | <your secret manager>
```

The dataset goes straight into it, and `.env.local` isn't written.

**If you want to see the radio and network**, leave the flags out:

```sh
jadpo thread
```

It shows the ones of the `jadpo dev` that is running.

## Related

- [Through a border router on your network](../language/11-integrations.md#through-a-border-router-on-your-network)
- [`jadpo thread`](../language/14-tooling.md#jadpo-thread)
