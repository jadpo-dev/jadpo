# `api.allowed_origins_invalid`

An API's `allowed_origins:` isn't a list of origins, each a `Url` setting or a fixed origin of another scheme written as text.

## Why Jadpo refuses it

`allowed_origins:` lists the origins a browser may call the API from
([Calls from another
origin](../language/07-http.md#calls-from-another-origin)). A web app's
origin differs between deployments, such as `https://app.example.com` in
production and `http://localhost:5173` on your machine. So it comes from
a `Url` setting, which each deployment gives its own value. Only the
origin of a desktop or mobile shell is written as text, because it is
fixed and isn't `http` or `https`.

`"*"` and `"null"` are refused too. `*` would let every site call the
API as the person signed in. `null` is what a sandboxed frame or a local
file sends, and any page can make one of those.

## What it looks like

app.jadpo:

```jadpo check project=e-api-allowed-origins file=app.jadpo expect=api.allowed_origins_invalid
application {
    apis: {
        main: {
            prefix: /
            allowed_origins: ["http://localhost:5173"]
        }
    }
}
```

```text output
error: `"http://localhost:5173"` is written in the source
 --> app.jadpo:5:31
  |
5 |             allowed_origins: ["http://localhost:5173"]
  |                               ^^^^^^^^^^^^^^^^^^^^^^^ written in source
  reason: A web app's origin differs between deployments, so it is a `Url` setting (Configuration), read as `config.<name>`; only a shell's fixed origin of another scheme is written as text.
  next: Read a web app's origin from a `Url` setting, `config.<name>`, and write a desktop or mobile shell's as text, such as `"tauri://localhost"` (agent)
  rule: api.allowed_origins_invalid
  help: https://jadpo.dev/docs/errors/api.allowed_origins_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it is a web app's origin**, declare a `Url` setting for it, and read
it. In `config.jadpo`:

```jadpo check project=e-api-allowed-origins-fix file=config.jadpo
config {
    web_origin: Url
}
```

And in `app.jadpo`:

```jadpo check project=e-api-allowed-origins-fix file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
            allowed_origins: [config.web_origin]
        }
    }
}
```

Set `WEB_ORIGIN=http://localhost:5173` on your machine, and the web app's
own origin in each deployment
([Values on your machine and in production](../language/10-configuration-and-time.md#values-on-your-machine-and-in-production)).

**If it is a desktop or mobile shell's origin**, which is fixed and isn't
`http` or `https`, write it as text, in lower case and with no path:

```jadpo check project=e-api-allowed-origins-shell file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
            allowed_origins: ["tauri://localhost"]
        }
    }
}
```

A page in the shell's webview may then call the API, and no other page
can read its answers.

## Related

- [Calls from another origin](../language/07-http.md#calls-from-another-origin)
- [Settings](../language/10-configuration-and-time.md#settings-configjadpo)
