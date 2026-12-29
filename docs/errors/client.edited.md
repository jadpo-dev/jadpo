# `client.edited`

A file of a TypeScript client that `jadpo client ts` writes was changed by hand, or is missing.

## Why Jadpo refuses it

A client is generated from its API, and `jadpo-client.json` beside it
keeps a digest of each file. A change made by hand would leave the
client no longer saying what the API does, and the next
`jadpo client ts` would write over it without anyone noticing. So when
you run `jadpo check` in the API's app, it finds every client written
from it in the same repository, and refuses one whose files aren't what
the command wrote.

## What it looks like

An app with one route, and its client in `web/api/`, committed:

```jadpo check project=e-client-edited file=app.jadpo hidden
application {}
```

```jadpo check project=e-client-edited file=policy.jadpo hidden
use hello

policy {
    actions: {
        hello.greet: [Access.public]
    }
}
```

```jadpo check project=e-client-edited file=domains/hello/types/greeting.jadpo hidden
/// What the greeting route sends.
type Greeting = Output {
    message: Text
}
```

```jadpo check project=e-client-edited file=domains/hello/actions/greet.jadpo hidden
use hello/types { Greeting }

/// Says hello.
action greet() -> Greeting {
    return Greeting {
        message: "Hello"
    }
}
```

```jadpo check project=e-client-edited file=domains/hello/routes/greetings.jadpo hidden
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

```sh run project=e-client-edited expect=client.edited
export GIT_AUTHOR_NAME=Ada GIT_AUTHOR_EMAIL=ada@example.com GIT_COMMITTER_NAME=Ada GIT_COMMITTER_EMAIL=ada@example.com
git init -q -b main
jadpo client ts . --out web/api > /dev/null
git add -A
git commit -q -m "feat: the web client"
echo "// Patched by hand." >> web/api/index.js
jadpo check
```

```text output
error: `web/api/index.js` was edited by hand
 --> web/api/index.js
  reason: `jadpo client ts` writes this client from the API, and `web/api/jadpo-client.json` records each file's digest. A change made by hand would be lost the next time it is written, without anyone seeing it go.
  next: Run `jadpo client ts . --api main --out web/api`, which writes it again; make the change in the API or in code beside the client (agent)
  rule: client.edited
  help: https://jadpo.dev/docs/errors/client.edited

  before: none, so acceptances aren't judged: the first commit has nothing before it

check failed: 1 error, 5 files
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

## How to fix it

**If the change belongs in the API**, make it in the app, and write the
client again:

```sh
jadpo client ts . --api main --out web/api
```

The client then says what the API does, the change included, and
`jadpo check` passes.

**If the change is about how the frontend calls the API**, such as
adding a header or logging each call, put it in the frontend's own code,
beside the client:

```sh
git checkout web/api
```

The client is as it was written. A `fetch:` of your own, given to
`createClient`, sees every request it sends.

## Related

- [A TypeScript client](../language/07-http.md#a-typescript-client)
- [`jadpo client`](../language/14-tooling.md#jadpo-client)
- [Checking a record](../language/18-records-and-manifest.md#checking-a-record)
