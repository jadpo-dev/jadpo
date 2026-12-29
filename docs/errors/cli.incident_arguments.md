# `cli.incident_arguments`

A `jadpo incident` command is given more than one file, one it can't read, or nothing where there is no terminal to give text at.

## Why Jadpo refuses it

`jadpo incident` explains the events in one log text. The text comes
from a file, from standard input (`-`), or, with no argument in a
terminal, from what you give at its prompt. Two files could hold events
from two builds, and with no terminal there is no prompt. In either case
the command says what it takes rather than guess which text you meant.

## What it looks like

A project:

```jadpo check project=e-incident-arguments file=app.jadpo hidden
application {}
```

Two log files are named:

```sh run project=e-incident-arguments expect=cli.incident_arguments
jadpo incident web-1.log web-2.log
```

```text output
error: `jadpo incident` takes one argument
  reason: It was given `web-1.log web-2.log`.
  next: Run `jadpo incident web-1.log` (agent)
  rule: cli.incident_arguments
  help: https://jadpo.dev/docs/errors/cli.incident_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the events are in two files**, put the lines in one, or pipe them together:

```sh
cat web-1.log web-2.log | jadpo incident -
```

Events from either file are found and grouped by request.

**If no terminal is attached**, as in a script or an agent's shell, give the text as a file or on standard input:

```sh
jadpo incident event.json
```

The events in the file are explained as they would be from the prompt.

## Related

- [Production incidents after the code has changed](../language/17-debugging-and-review.md#production-incidents-after-the-code-has-changed)
- [Commands for debugging, editors and help](../language/14-tooling.md#commands-for-debugging-editors-and-help)
