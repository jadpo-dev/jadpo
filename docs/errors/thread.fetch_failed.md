# `thread.fetch_failed`

A border router didn't give its dataset: it didn't answer, ended the session, or gave something that isn't one.

## Why Jadpo refuses it

Jadpo writes a dataset only when three things have happened. The border
router has shown it holds the same code, it has given the whole dataset,
and the dataset has passed the checks a pasted one does. Anything short
of that ends the session and writes nothing, since devices given half a
network's credentials join no network.

## What it looks like

A code that ran out as it was typed:

```text
$ jadpo thread dataset fetch home_thread_dataset
error: `Hall hub` didn't answer
  reason: It was found on the network, but nothing answered where it says it takes a code. Its code may have just run out, or a firewall between the two may drop UDP.
  next: Ask for a new code in the border router's own app, then run `jadpo thread dataset fetch home_thread_dataset` (human)
  rule: thread.fetch_failed
  help: https://jadpo.dev/docs/errors/thread.fetch_failed
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: only
you can ask the border router for a code.

## How to fix it

**If the code ran out**, or the border router stopped answering, ask its
app for a new code and run the command again:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The new code opens a new session, and the setting is written once the whole
dataset was read.

**If it doesn't answer though its code is new**, a firewall that lets mDNS
through may still drop other UDP. Let UDP through to it, or run the command
on a machine with nothing between the two:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The border router then answers where it was found.

**If it has no Thread network**, set one up in its own app, then fetch that
one's dataset:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The setting then holds the new network's dataset.

**If it won't give its dataset, or gives one that can't be used**, copy the
active dataset from its app or another border router's, and paste it at a
hidden prompt:

```sh
jadpo config set home_thread_dataset
```

What you paste passes the same checks before it is written to `.env.local`.

## Related

- [Through a border router on your network](../language/11-integrations.md#through-a-border-router-on-your-network)
- [`jadpo thread`](../language/14-tooling.md#jadpo-thread)
