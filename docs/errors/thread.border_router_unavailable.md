# `thread.border_router_unavailable`

No border router on the network takes a one-time code now, the one named doesn't, or several do and none was named.

## Why Jadpo refuses it

A border router says it takes a one-time code only while its own app
shows one, for a few minutes, and only on the network it is on. Until
then, `jadpo thread dataset fetch` has nothing to find. When several
take a code, only one of them shows yours. Each takes only a few tries,
and offering your code to the wrong one wastes one, so Jadpo asks you
which.

## What it looks like

With no code shown anywhere:

```text
$ jadpo thread dataset fetch home_thread_dataset
error: No border router on this network takes a one-time code now
  reason: A border router is only there to be found while its own app shows a code, which lasts a few minutes, and only on the network it is on.
  next: Ask for a one-time code in the border router's own app, then run `jadpo thread dataset fetch home_thread_dataset` on the same network while the code is shown (human)
  rule: thread.border_router_unavailable
  help: https://jadpo.dev/docs/errors/thread.border_router_unavailable
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: only
you can open the border router's app.

## How to fix it

**If no code is shown yet**, ask for one in the border router's own app,
and run the command while the code is on screen:

```sh
jadpo thread dataset fetch home_thread_dataset
```

The border router is then found, and you are asked for its code.

**If several take a code**, name the one whose app shows yours, by the name
the error lists:

```sh
jadpo thread dataset fetch home_thread_dataset --border-router "Hall hub"
```

Only that border router is given the code.

**If a code is shown and nothing is found**, check two things. This
machine has to be on the border router's network, not a guest network or
a VPN, and no firewall may drop mDNS, UDP port 5353. Then run it again:

```sh
jadpo thread dataset fetch home_thread_dataset
```

A border router on the same network answers the search within seconds.

**If your border router shows no codes**, copy the active dataset from its
app and paste it at a hidden prompt:

```sh
jadpo config set home_thread_dataset
```

What you paste is checked, then written to `.env.local`.

## Related

- [Through a border router on your network](../language/11-integrations.md#through-a-border-router-on-your-network)
- [`jadpo thread`](../language/14-tooling.md#jadpo-thread)
