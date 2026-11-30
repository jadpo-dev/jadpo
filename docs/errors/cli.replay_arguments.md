# `cli.replay_arguments`

A `jadpo replay` command is given no file of a production log, one that can't be read or holds no recording, or a request the file doesn't hold.

## Why Jadpo refuses it

`jadpo replay` runs one request a deployment recorded, so it needs the
`request.recorded` event the deployment logged for it, and to know which
one when the log holds several. Guessing among them would replay a request
nobody asked about, and replaying nothing would say nothing.

## What it looks like

The log was saved to another name than the one given:

```jadpo check project=e-replay-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-replay-arguments expect=cli.replay_arguments
jadpo replay production.log
```

```text output
error: `production.log` can't be read
  reason: Reading it failed: No such file or directory (os error 2).
  next: Give the file the deployment's log was saved to, such as `jadpo replay recording.log` (agent)
  rule: cli.replay_arguments
  help: https://jadpo.dev/docs/errors/cli.replay_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

The same error says when the command is given no log at all, when the
log holds no `request.recorded` event, when it holds several and
`--request` doesn't name one of them, naming the ids it holds, and when
`--request` names none it holds.

## How to fix it

**If the log was saved elsewhere**, give its file, or pipe it in:

```sh
pbpaste | jadpo replay -
```

The command reads the log as text, one JSON event a line, and finds the
recording in it.

**If the log holds no recording**, the deployment doesn't record its
failing requests: set `JADPO_RECORD_FAILING_REQUESTS=true` in its
environment, and the next failing request is logged as
`request.recorded`.

**If it holds several**, name one by any start of its request id:

```sh
jadpo replay production.log --request req_0b1e
```

## Related

- [Replaying a production request](../language/17-debugging-and-review.md#replaying-a-production-request)
- [`jadpo replay`](../language/14-tooling.md#jadpo-replay)
