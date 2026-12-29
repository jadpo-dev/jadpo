# `cli.why_arguments`

A `jadpo why` command names nothing to explain, an id nothing kept, an entity or schedule the project doesn't declare, a production log that doesn't hold the request, or more than one thing.

## Why Jadpo refuses it

`jadpo why` explains one decision. You name what to explain in one of
these ways:

- a request, an event or a delivery that `jadpo dev` kept, by its id
- a request in a production log, by its id and `--log`
- a record, by its entity and id
- a schedule, by its name

An id or a name it doesn't know could be a typo for another, so the
command names the nearest one it has and explains nothing.

## What it looks like

A project with no schedules:

```jadpo check project=e-why-arguments file=app.jadpo hidden
application {}
```

```sh run project=e-why-arguments expect=cli.why_arguments
jadpo why nightly_digest
```

```text output
error: `nightly_digest` isn't a schedule
  reason: The project declares no schedules.
  next: Declare one in a domain's `schedules/` folder (agent)
  rule: cli.why_arguments
  help: https://jadpo.dev/docs/errors/cli.why_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

A request's id that no timeline `jadpo dev` kept has:

```sh run project=e-why-arguments expect=cli.why_arguments
jadpo why req_0b1e
```

```text output
error: No request `req_0b1e` is kept
  reason: `jadpo dev` keeps the last 500 requests' timelines, and holds none yet.
  next: Run `jadpo dev`, send it a request, and use the id its line shows (agent)
  rule: cli.why_arguments
  help: https://jadpo.dev/docs/errors/cli.why_arguments
```

## How to fix it

**If you meant a request, an event or a delivery**, use an id `jadpo dev` printed, or the nearest the error names. A timeline is kept for the last 500 requests:

```sh
jadpo traces
jadpo why <request id>
```

`jadpo traces` lists the requests kept, each with its id.

**If you meant a request production logged**, give its id and the log text its event is in. The error names the nearest request the text holds:

```sh
jadpo why <request id> --log export.txt
```

It explains the request from the event the log recorded for it.

**If you meant a schedule the project declares**, name it as its declaration does:

```sh
jadpo schedules
jadpo why <schedule>
```

`jadpo schedules` lists each schedule's name.

## Related

- [Commands for debugging, editors and help](../language/14-tooling.md#commands-for-debugging-editors-and-help)
- [Watching schedules](../language/12-jobs-and-events.md#watching-schedules)
