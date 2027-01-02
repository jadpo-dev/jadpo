# `cli.console_arguments`

A `jadpo console` command is given an argument, which it doesn't take.

## Why Jadpo refuses it

`jadpo console` opens the developer console's first page. A word after it,
such as a request's id, would be dropped without saying so, and you would
get a page you didn't ask for.

## What it looks like

A request's id was given, as `jadpo trace` takes:

```jadpo check project=e-console-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-console-arguments expect=cli.console_arguments
jadpo console req_0b1e
```

```text output
error: `jadpo console` takes no arguments
  reason: It was given `req_0b1e`.
  next: Run `jadpo console` (agent)
  rule: cli.console_arguments
  help: https://jadpo.dev/docs/errors/cli.console_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If you want the console**, leave the argument out, and choose the request
from its list:

```sh
jadpo console
```

The console opens at its list of requests.

**If you want one request**, `jadpo trace` shows it in the terminal:

```sh
jadpo trace req_0b1e
```

It prints that request's timeline, the same as the console's page for it.

## Related

- [The developer console](../language/17-debugging-and-review.md#the-developer-console-and-the-application-graph)
- [`jadpo console`](../language/14-tooling.md#jadpo-console)
