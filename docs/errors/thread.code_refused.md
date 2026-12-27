# `thread.code_refused`

A border router refused the one-time code, or what was typed can't be one.

## Why Jadpo refuses it

The one-time code opens the secure session a border router gives its
dataset over, and the session only opens when both sides hold the same
code. A border router stops taking a code after a few wrong ones, so Jadpo
tries it once and never again by itself. Most codes are nine digits, the
last worked out from the rest, so many slips are caught before anything is
sent, and cost none of those tries. Either way nothing is written.

## What it looks like

A code with two digits swapped:

```text
$ jadpo thread dataset fetch home_thread_dataset
error: What was typed isn't a one-time code
  reason: The last digit of a code is worked out from the eight before it, and here it doesn't follow from them, so a digit was mistyped. Nothing was sent to the border router, so none of its few tries was used, and nothing was written.
  next: Run `jadpo thread dataset fetch home_thread_dataset` again and type the code as the border router's app shows it (human)
  rule: thread.code_refused
  help: https://jadpo.dev/docs/errors/thread.code_refused
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: only
you see the code.

## How to fix it

**If a digit was mistyped**, run it again while the code is still shown:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The setting is written once the code typed is the one shown.

**If the border router refused it**, check that its app shows the code you
typed, not one from another border router, or ask it for a new one. Then
name the border router whose app shows it:

```sh
jadpo thread dataset fetch home_thread_dataset --border-router "Hall hub"
```

The code goes to that border router and no other.

## Related

- [Through a border router on your network](../language/11-integrations.md#through-a-border-router-on-your-network)
- [`jadpo thread`](../language/14-tooling.md#jadpo-thread)
