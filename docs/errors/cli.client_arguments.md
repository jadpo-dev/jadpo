# `cli.client_arguments`

A `jadpo client` command names no language or one it doesn't write, no app or API to read, or no `--out` folder, or one holding files no client wrote.

## Why Jadpo refuses it

`jadpo client ts` writes a TypeScript client of one app's API into a folder
the frontend commits. It needs to know which app to read and where to write,
and it writes TypeScript only. Writing a client replaces everything in its
folder, so it writes only into a new folder or one a client was written into
before, never over the frontend's own files.

## What it looks like

An app with one route, and a frontend's `web/` folder holding a file of its
own:

```jadpo check project=e-client-arguments file=app.jadpo hidden
application {}
```

```jadpo check project=e-client-arguments file=policy.jadpo hidden
use hello

policy {
    actions: {
        hello.greet: [Access.public]
    }
}
```

```jadpo check project=e-client-arguments file=domains/hello/types/greeting.jadpo hidden
/// What the greeting route sends.
type Greeting = Output {
    message: Text
}
```

```jadpo check project=e-client-arguments file=domains/hello/actions/greet.jadpo hidden
use hello/types { Greeting }

/// Says hello.
action greet() -> Greeting {
    return Greeting {
        message: "Hello"
    }
}
```

```jadpo check project=e-client-arguments file=domains/hello/routes/greetings.jadpo hidden
use hello/types { Greeting }
use hello/actions { greet }

/// Greetings for anyone.
routes Greetings {
    prefix: /greetings

    /// Says hello.
    GET / {
        authentication: RouteAuthentication.none
        output: Greeting
        run: greet()
    }
}
```

```sh run project=e-client-arguments expect=cli.client_arguments
mkdir -p web
echo "# The web app" > web/README.md
jadpo client ts . --out web
```

```text output
error: `web` holds files no client wrote
  reason: Writing a client replaces what its folder holds, so it goes only in a new folder or in one a client was written into before, which has `jadpo-client.json`.
  next: Give `--out` a folder of its own, such as `web/api` (agent)
  rule: cli.client_arguments
  help: https://jadpo.dev/docs/errors/cli.client_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

With no `--out`, it asks for one:

```sh run project=e-client-arguments expect=cli.client_arguments
jadpo client ts .
```

```text output
error: `jadpo client ts` needs `--out`
  reason: The client is written into the folder `--out` names, inside the frontend that commits it.
  next: Run `jadpo client ts . --out <folder>` (agent)
  rule: cli.client_arguments
  help: https://jadpo.dev/docs/errors/cli.client_arguments
```

## How to fix it

**If the folder holds the frontend's own files**, give the client a folder
of its own inside it:

```sh
jadpo client ts . --out web/api
```

It writes the client into `web/api/`, which the frontend imports as
`./api/index.js`, and leaves `web/README.md` alone.

**If you meant another language**, there is only TypeScript, which every
JavaScript runtime and bundler reads:

```sh
jadpo client ts . --out web/api
```

The client is plain JavaScript with its declarations, so a JavaScript
project uses it without TypeScript.

## Related

- [A TypeScript client](../language/07-http.md#a-typescript-client)
- [`jadpo client`](../language/14-tooling.md#jadpo-client)
